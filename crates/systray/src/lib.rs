//! livemix's system tray icon: what the mixer looks like when no browser is
//! pointed at it.
//!
//! The icon stands for the DSP rather than the server: the one thing worth a
//! glance from a corner of the screen is whether the mixer is keeping up with the
//! graph, since a cycle that overruns its deadline is a gap in the audio.
//! Everything the tray draws is a rendering of [`Status`], and clicking it opens
//! the web UI.
//!
//! `platform` holds one backend per target and documents what a backend owes the
//! rest of the crate, so a new platform is a new module there and no change
//! anywhere else. What the icon looks like is not decided here: a caller hands in
//! a finished picture through [`Systray::with_icons`], and livemix draws its own
//! with `cargo run -p tools -- icons`.
//!
//! # Example
//!
//! ```no_run
//! # async fn example() -> anyhow::Result<()> {
//! # const CLEAR_22: &[u8] = &[];
//! use systray::{Icons, Level, Pixmap};
//!
//! // In livemix this is `livemix::tray_icons::icons()`, which `tools` draws.
//! let icons = Icons::new().with(Level::Clear, [Pixmap::from_png(CLEAR_22)?]);
//!
//! let systray = systray::Systray::new("http://localhost:8140")
//!     .with_icons(icons)
//!     .spawn();
//!
//! let graph = systray::Graph::new(256, 48000);
//!
//! systray.set_status(systray::Status {
//!     load: graph.and_then(|graph| systray::Load::new(graph, 1000, 2_000_000)),
//!     graph,
//!     glitches: 0,
//! });
//!
//! // Resolves once the tray's "Quit" or "Restart" has been chosen, saying which.
//! match systray.shutdown().await {
//!     systray::Shutdown::Quit => {}
//!     systray::Shutdown::Restart => {}
//! }
//! # Ok(())
//! # }
//! ```

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::{mpsc, watch};

#[doc(inline)]
pub use self::status::{Graph, Level, Load, Status};
mod status;

#[doc(inline)]
pub use self::icon::{Icons, Pixmap};
mod icon;

#[doc(inline)]
pub use self::control::{Command, Control};
mod control;

mod platform;

/// How many commands are held for a caller that is not draining them.
const COMMAND_QUEUE: usize = 64;

/// How long [`Handle::stop`] waits for the tray to actually be gone.
const STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Why the tray asked the application to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shutdown {
    Quit,
    Restart,
}

/// A tray icon which has not been started yet.
pub struct Systray {
    config: Config,
}

impl Systray {
    /// A tray for the livemix instance served at `url`, which is where the icon
    /// sends a browser when it is clicked.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            config: Config {
                id: String::from("livemix"),
                title: String::from("livemix"),
                url: url.into(),
                icons: Icons::new(),
                logs: None,
            },
        }
    }

    /// The pixmaps to draw with.
    pub fn with_icons(mut self, icons: Icons) -> Self {
        self.config.icons = icons;
        self
    }

    /// Offer the directory the caller writes its logs to, so the menu can open
    /// it in the desktop's file browser.
    pub fn with_logs(mut self, logs: impl Into<PathBuf>) -> Self {
        self.config.logs = Some(logs.into());
        self
    }

    /// The name the desktop shows for the icon, defaulting to `livemix`.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.config.title = title.into();
        self
    }

    /// The identifier the desktop keys its own settings for this icon by, such
    /// as where the user has chosen to pin it. Defaults to `livemix`; a second
    /// instance wanting to be remembered separately needs its own.
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.config.id = id.into();
        self
    }

    /// Start the tray on the current runtime.
    pub fn spawn(self) -> Handle {
        let (sender, mut receiver) = watch::channel(Status::default());
        let (controls, mut controls_rx) = watch::channel(Vec::new());
        let (commands, commands_rx) = mpsc::channel(COMMAND_QUEUE);
        let shutdown = Arc::new(watch::Sender::new(None));

        // **Not the same signal as `shutdown` above, and the difference matters.**
        // That one is the *user* asking, through the tray, for livemix to stop;
        // this one is livemix telling the tray that it is stopping. The first is
        // a reason to shut down and the second is part of shutting down.
        let (closing, closing_rx) = watch::channel(false);

        let tray = Tray {
            config: self.config,
            shutdown: shutdown.clone(),
            commands,
        };

        let task = tokio::spawn(async move {
            let mut closing = closing_rx;

            match platform::run(&tray, &mut receiver, &mut controls_rx, &mut closing).await {
                Ok(()) => tracing::debug!("Systray shut down"),
                Err(error) => tracing::warn!("Systray unavailable: {error}"),
            }
        });

        Handle {
            status: Arc::new(sender),
            controls: Arc::new(controls),
            commands: Arc::new(tokio::sync::Mutex::new(commands_rx)),
            shutdown,
            closing: Arc::new(closing),
            task: Arc::new(tokio::sync::Mutex::new(Some(task))),
        }
    }
}

/// A started tray, through which it is told what to show and asked what the user
/// has done with it.
#[derive(Clone)]
pub struct Handle {
    status: Arc<watch::Sender<Status>>,
    controls: Arc<watch::Sender<Vec<Control>>>,
    commands: Arc<tokio::sync::Mutex<mpsc::Receiver<Command>>>,
    shutdown: Arc<watch::Sender<Option<Shutdown>>>,
    closing: Arc<watch::Sender<bool>>,
    task: Arc<tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>>,
}

impl Handle {
    /// Publish what the DSP is doing.
    pub fn set_status(&self, status: Status) {
        self.status.send_if_modified(|current| {
            if *current == status {
                return false;
            }

            *current = status;
            true
        });
    }

    /// Publish which strips the desktop is offered, and where their faders are.
    pub fn set_controls(&self, controls: Vec<Control>) {
        self.controls.send_if_modified(|current| {
            if *current == controls {
                return false;
            }

            *current = controls;
            true
        });
    }

    /// The next thing the desktop has asked of a control.
    pub async fn command(&self) -> Option<Command> {
        self.commands.lock().await.recv().await
    }

    /// Resolves once the tray has been asked to stop, saying which way.
    pub async fn shutdown(&self) -> Shutdown {
        let mut receiver = self.shutdown.subscribe();

        // The sender is owned here, so it outlives the wait and the only way this
        // resolves is with a value.
        match receiver.wait_for(Option::is_some).await.as_deref() {
            Ok(Some(shutdown)) => *shutdown,
            Ok(None) | Err(_) => Shutdown::Quit,
        }
    }

    /// Take the icon down, and **wait until it is actually gone**.
    pub async fn stop(&self) {
        // `send_replace` rather than `send`, which refuses — and leaves the value
        // as it was — once the last receiver has gone. A tray that has already
        // stopped is the ordinary case here, and it is not one where the ask
        // should quietly fail to be recorded.
        self.closing.send_replace(true);

        let task = self.task.lock().await.take();

        let Some(task) = task else {
            return;
        };

        // **Bounded, because this is a shutdown path.** The Windows backend joins
        // its message-loop thread on the way out, and a thread that is wedged —
        // a menu still tracking, a shell that has stopped answering — would
        // otherwise be a mixer that never exits. Leaving an icon behind is the
        // thing being fixed here; refusing to quit would be worse than it.
        //
        // A tray that panicked is a tray that is not drawing anything, which is
        // what was wanted; it is reported because a panic nobody mentions is one
        // nobody fixes.
        match tokio::time::timeout(STOP_TIMEOUT, task).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!("The tray did not stop cleanly: {error}"),
            Err(_) => tracing::warn!(
                "The tray did not stop within {STOP_TIMEOUT:?}; \
                 the icon may be left behind"
            ),
        }
    }
}

/// What a backend is allowed to do besides draw, so that opening a browser and
/// stopping the application are decided once rather than once per platform.
pub(crate) struct Tray {
    pub(crate) config: Config,
    shutdown: Arc<watch::Sender<Option<Shutdown>>>,
    #[cfg_attr(windows, allow(unused))]
    commands: mpsc::Sender<Command>,
}

impl Tray {
    /// The pixmaps configured for `level`, which may be empty if the caller
    /// configured none.
    pub(crate) fn pixmaps(&self, level: Level) -> &[Pixmap] {
        self.config.icons.get(level)
    }

    /// Open the web UI, which is what clicking the icon is for.
    pub(crate) fn open(&self) {
        browser::open(&self.config.url);
    }

    /// Show the log directory in the desktop's file browser.
    pub(crate) fn open_logs(&self) {
        let Some(logs) = &self.config.logs else {
            return;
        };

        browser::reveal(logs);
    }

    /// Pass on what the desktop has asked of a control.
    #[cfg_attr(windows, allow(unused))]
    pub(crate) fn command(&self, command: Command) {
        use tokio::sync::mpsc::error::TrySendError;

        match self.commands.try_send(command) {
            Ok(()) => {}
            Err(TrySendError::Full(command)) => {
                tracing::debug!("Tray command queue is full, dropping {command:?}");
            }
            // Nobody is listening, which is an application on its way out.
            Err(TrySendError::Closed(_)) => {}
        }
    }

    /// Ask the application to shut down.
    pub(crate) fn quit(&self) {
        self.signal(Shutdown::Quit);
    }

    /// Ask the application to shut down and start again.
    pub(crate) fn restart(&self) {
        self.signal(Shutdown::Restart);
    }

    /// The first choice wins.
    fn signal(&self, shutdown: Shutdown) {
        self.shutdown.send_if_modified(|current| {
            if current.is_some() {
                return false;
            }

            *current = Some(shutdown);
            true
        });
    }
}

pub(crate) struct Config {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) url: String,
    pub(crate) icons: Icons,
    pub(crate) logs: Option<PathBuf>,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::sync::watch;

    use super::{Command, Config, Handle, Icons, Shutdown, Status, Tray};

    /// A tray and the handle listening to it, with no platform backend behind
    /// them: the signal between the two is the whole of what is under test, and a
    /// backend would only add a session bus to the list of things which have to
    /// be present for it to run.
    fn pair() -> (Tray, Handle) {
        let shutdown = Arc::new(watch::Sender::new(None));
        let (commands, commands_rx) = tokio::sync::mpsc::channel(super::COMMAND_QUEUE);

        let tray = Tray {
            config: Config {
                id: String::from("livemix"),
                title: String::from("livemix"),
                url: String::from("http://localhost:8140"),
                icons: Icons::new(),
                logs: None,
            },
            shutdown: shutdown.clone(),
            commands,
        };

        let handle = Handle {
            status: Arc::new(watch::Sender::new(Status::default())),
            controls: Arc::new(watch::Sender::new(Vec::new())),
            commands: Arc::new(tokio::sync::Mutex::new(commands_rx)),
            shutdown,
            closing: Arc::new(watch::Sender::new(false)),
            // No task, since no backend is running: `stop` then finds nothing to
            // wait for, which is exactly what it does on a platform whose tray
            // never started.
            task: Arc::new(tokio::sync::Mutex::new(None)),
        };

        (tray, handle)
    }

    /// **Stopping asks once and then waits**, and it is called on a shutdown path
    /// where anything that blocks forever is a mixer that will not exit.
    #[tokio::test]
    async fn stopping_is_safe_with_nothing_to_stop_and_safe_to_repeat() {
        let (_tray, handle) = pair();

        handle.stop().await;

        // And the ask itself is recorded, so a backend that was running would
        // have been told even though nothing here was listening.
        assert!(*handle.closing.borrow());

        // A clone is the same tray, so this is the second caller rather than a
        // second tray.
        handle.clone().stop().await;
    }

    /// The whole of what a panel press has to survive: it is made in one task
    /// and read in another, and what the mixer is handed is the strip's own
    /// identifier untouched.
    #[tokio::test]
    async fn a_press_on_a_control_reaches_whoever_is_draining() {
        let (tray, handle) = pair();

        tray.command(Command::SetVolume {
            id: String::from("bus:1"),
            volume: 0.25,
        });

        tray.command(Command::SetMute {
            id: String::from("dca:2"),
            mute: true,
        });

        assert_eq!(
            handle.command().await,
            Some(Command::SetVolume {
                id: String::from("bus:1"),
                volume: 0.25
            })
        );

        assert_eq!(
            handle.command().await,
            Some(Command::SetMute {
                id: String::from("dca:2"),
                mute: true
            })
        );
    }

    /// **A queue nobody is draining must not grow**, and what it drops is a
    /// slider position that has already been superseded.
    #[tokio::test]
    async fn a_full_queue_drops_rather_than_waiting() {
        let (tray, handle) = pair();

        for n in 0..super::COMMAND_QUEUE * 2 {
            tray.command(Command::SetVolume {
                id: n.to_string(),
                volume: 0.5,
            });
        }

        // The oldest are the ones that are there: what is refused is the press
        // that arrived at a full queue, which is the newest. Either end is a
        // defensible choice; what is not is blocking the task that draws the
        // tray, and this asserts it did not.
        let mut drained = 0;

        while let Ok(Some(_)) =
            tokio::time::timeout(std::time::Duration::from_millis(10), handle.command()).await
        {
            drained += 1;
        }

        assert_eq!(drained, super::COMMAND_QUEUE);
    }

    /// The case the stored value exists for: a menu is clicked well before the
    /// application gets around to asking what happened.
    #[tokio::test]
    async fn a_choice_made_before_anyone_waited_is_still_answered() {
        let (tray, handle) = pair();

        tray.restart();

        assert_eq!(handle.shutdown().await, Shutdown::Restart);
        assert_eq!(handle.shutdown().await, Shutdown::Restart);
    }

    #[tokio::test]
    async fn a_choice_made_while_waiting_is_answered() {
        let (tray, handle) = pair();

        let waiting = tokio::spawn(async move { handle.shutdown().await });

        // Whichever way this races, the answer is the same: a waiter which has
        // not started yet reads the value on arrival, and one which has is woken
        // by it.
        tokio::task::yield_now().await;
        tray.quit();

        assert_eq!(waiting.await.unwrap(), Shutdown::Quit);
    }

    /// A process already on its way out must not have something put back in its
    /// place by a second click landing behind the first.
    #[tokio::test]
    async fn the_first_choice_wins() {
        let (tray, handle) = pair();

        tray.quit();
        tray.restart();

        assert_eq!(handle.shutdown().await, Shutdown::Quit);

        let (tray, handle) = pair();

        tray.restart();
        tray.quit();

        assert_eq!(handle.shutdown().await, Shutdown::Restart);
    }
}
