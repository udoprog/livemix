//! livemix's system tray icon: what the mixer looks like when no browser is
//! pointed at it.
//!
//! The icon stands for the *DSP* rather than for the server. Only one thing
//! about a running mixer is worth a glance from a corner of the screen: whether
//! it is keeping up with the graph, since a cycle which overruns its deadline is
//! a gap in the audio rather than merely a slow frame. Everything the tray draws
//! is therefore a rendering of [`Status`], and clicking the icon opens the web
//! UI, where the numbers behind it live.
//!
//! # Structure
//!
//! `platform` holds one backend per target and documents what a backend owes
//! the rest of the crate. The status model, opening a browser and asking the
//! application to stop are all decided here, so a new platform is a new module
//! there and no change anywhere else.
//!
//! What the icon *looks like* is deliberately not decided here. A caller hands
//! in a finished picture — [`Pixmap::from_png`] decodes one, and
//! [`Systray::with_icons`] takes a set per [`Level`]. livemix draws its own with
//! `cargo run -p tools -- icons`, which renders the same faders to the
//! frontend's favicon in the same pass; an arrangement that only works because
//! this crate has no opinion about either.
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

use std::sync::Arc;

use tokio::sync::watch;

#[doc(inline)]
pub use self::status::{Graph, Level, Load, Status};
mod status;

#[doc(inline)]
pub use self::icon::{Icons, Pixmap};
mod icon;

mod platform;

/// Why the tray asked the application to stop.
///
/// One signal rather than two, because the two are the same decision: the mixer
/// is ending this run, and all that differs is whether anything takes its place.
/// A caller which only wants to stop can ignore the value; one which can restart
/// reads it and acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shutdown {
    /// Stop the mixer.
    Quit,
    /// Stop the mixer and start it again, reloading the executable.
    ///
    /// What "again" means is the caller's to decide — this crate knows only that
    /// it was asked.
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
            },
        }
    }

    /// The pixmaps to draw with.
    ///
    /// Not part of [`Systray::new`], because a tray with no icons is still a
    /// working menu and a working shutdown signal, and refusing to start one
    /// over a missing picture would be the crate's least useful opinion.
    pub fn with_icons(mut self, icons: Icons) -> Self {
        self.config.icons = icons;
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
    ///
    /// A tray is a nicety. A desktop with nowhere to put an icon, or no session
    /// bus to reach it over, must not stop the mixer from running, so a backend
    /// which cannot start is logged and the returned handle simply goes
    /// unwatched.
    pub fn spawn(self) -> Handle {
        let (sender, mut receiver) = watch::channel(Status::default());
        let shutdown = Arc::new(watch::Sender::new(None));

        let tray = Tray {
            config: self.config,
            shutdown: shutdown.clone(),
        };

        tokio::spawn(async move {
            match platform::run(&tray, &mut receiver).await {
                Ok(()) => tracing::debug!("Systray shut down"),
                Err(error) => tracing::warn!("Systray unavailable: {error}"),
            }
        });

        Handle {
            status: Arc::new(sender),
            shutdown,
        }
    }
}

/// A started tray, through which it is told what to show and asked what the user
/// has done with it.
///
/// Cloning is cheap and every clone talks to the same icon.
#[derive(Clone)]
pub struct Handle {
    status: Arc<watch::Sender<Status>>,
    shutdown: Arc<watch::Sender<Option<Shutdown>>>,
}

impl Handle {
    /// Publish what the DSP is doing.
    ///
    /// Coalescing, and silent when nothing moved: a tray only ever shows the
    /// most recent status, so a caller sampling faster than the desktop can
    /// redraw loses nothing, and a settled mixer costs no redraws at all.
    pub fn set_status(&self, status: Status) {
        self.status.send_if_modified(|current| {
            if *current == status {
                return false;
            }

            *current = status;
            true
        });
    }

    /// Resolves once the tray has been asked to stop, saying which way.
    ///
    /// Intended as an application's shutdown signal, and so a stored value rather
    /// than a broadcast: a choice made before anyone is waiting still has to be
    /// acted on, which is why this waits on what the channel *holds* rather than
    /// on a change to it.
    pub async fn shutdown(&self) -> Shutdown {
        let mut receiver = self.shutdown.subscribe();

        // The sender is owned here, so it outlives the wait and the only way this
        // resolves is with a value.
        match receiver.wait_for(Option::is_some).await.as_deref() {
            Ok(Some(shutdown)) => *shutdown,
            Ok(None) | Err(_) => Shutdown::Quit,
        }
    }
}

/// What a backend is allowed to do besides draw, so that opening a browser and
/// stopping the application are decided once rather than once per platform.
pub(crate) struct Tray {
    pub(crate) config: Config,
    shutdown: Arc<watch::Sender<Option<Shutdown>>>,
}

impl Tray {
    /// The pixmaps configured for `level`, which may be empty if the caller
    /// configured none.
    pub(crate) fn pixmaps(&self, level: Level) -> &[Pixmap] {
        self.config.icons.get(level)
    }

    /// Open the web UI, which is what clicking the icon is for.
    pub(crate) fn open(&self) {
        let url = self.config.url.clone();

        // Opening a browser shells out to a launcher and waits for it, which is
        // far longer than a tray can go without answering the host it is
        // talking to. Nothing joins the task, so a launcher that never returns
        // is a shutdown holding on something nobody is looking at — which is
        // exactly what the name is for.
        blocking::spawn("systray-open-browser", move || {
            match webbrowser::open(&url) {
                Ok(()) => tracing::debug!("Opened {url}"),
                Err(error) => tracing::warn!("Failed to open {url}: {error}"),
            }
        });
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
    ///
    /// A menu whose quit has already been acted on is a menu belonging to a
    /// process on its way out, and a restart arriving behind it must not put
    /// something back in its place.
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
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::sync::watch;

    use super::{Config, Handle, Icons, Shutdown, Status, Tray};

    /// A tray and the handle listening to it, with no platform backend behind
    /// them: the signal between the two is the whole of what is under test, and a
    /// backend would only add a session bus to the list of things which have to
    /// be present for it to run.
    fn pair() -> (Tray, Handle) {
        let shutdown = Arc::new(watch::Sender::new(None));

        let tray = Tray {
            config: Config {
                id: String::from("livemix"),
                title: String::from("livemix"),
                url: String::from("http://localhost:8140"),
                icons: Icons::new(),
            },
            shutdown: shutdown.clone(),
        };

        let handle = Handle {
            status: Arc::new(watch::Sender::new(Status::default())),
            shutdown,
        };

        (tray, handle)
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
