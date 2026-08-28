use std::future::Pending;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use async_fuse::Fuse;
use tokio::net::TcpListener;
use tokio::signal::ctrl_c;
use tokio::sync::oneshot;
use tokio::time;

use crate::{
    AudioBackend, Db, GainSampler, Shared, SharedClient, SpectrumSampler, Wake,
    audio_backend_is_compiled, audio_backend_statuses, preferred_audio_backend,
};

/// How often the tray is told what the DSP is doing. The same rate a connected
/// websocket is told at, since the two are read side by side and a tray which
/// lagged the strip beside it would look like a fault of its own.
const SYSTRAY_INTERVAL: Duration = Duration::from_secs(1);

/// How often a batch of changes is written down.
///
/// A rate limit and not a debounce: the deadline is a second after the last
/// *write* rather than a second after the last change, so a fader held for a
/// minute is written once a second throughout, where a deadline the drag kept
/// pushing back would write nothing until the hand stopped and lose all of it to
/// a crash in between.
///
/// Measuring from the last write is also what leaves an isolated change
/// immediate: a mute, a colour, a window closed into an idle mixer finds the
/// deadline already past and goes down at once, exactly as it did before any of
/// this. Only a second change inside the same second waits, which is precisely
/// the case worth waiting on.
const FLUSH_INTERVAL: Duration = Duration::from_secs(1);

/// What the audio thread is called.
///
/// Not just a label: it is what `top -H`, a profiler and the kernel's own
/// accounting all show, and the priority this thread runs at makes it the first
/// one anybody looks for.
const AUDIO_THREAD: &str = "audio-backend";

/// How long the audio thread gets to notice that it has been asked to stop.
///
/// It is a thread of its own and nothing here can cancel it: waiting for it is
/// all there is, and waiting without a deadline is the hang this bounds. Giving
/// up on it costs nothing but the log line below (the process ends every thread
/// it has when `main` returns), where the database flush after it is worth more
/// than a backend that has stopped answering.
const AUDIO_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// **A daemon going away is not livemix going away.**
///
/// `systemctl --user restart pipewire`, a crash, an update replacing the socket:
/// each of these ends the connection the audio backend is built on, and the
/// thread comes back with an error. That used to be the end of the process —
/// which is the wrong answer twice over, because the desk itself is still here
/// (every fader, every route, every take on disk) and because the daemon is
/// usually back within a second or two.
///
/// So a backend that stops is *started again*, on a backoff, and the mixer keeps
/// its state across the gap. It is deliberately not endless: a machine with no
/// PipeWire at all would otherwise sit in a loop forever, saying so once a
/// second, and there is nothing for a mixer to do there.
struct AudioRestart {
    /// How long to wait before the next attempt.
    delay: Duration,
    /// How many are left before livemix gives up and stops.
    left: u32,
    /// When the backend that is running now was started, which is what decides
    /// whether it *worked*; see [`AudioRestart::started`].
    since: time::Instant,
}

impl AudioRestart {
    /// The first wait, short enough that a daemon restart is not noticed as a
    /// pause and long enough not to spin while the socket is still going away.
    const FIRST: Duration = Duration::from_millis(250);
    /// The longest wait between attempts. Past this, waiting longer only makes
    /// the recovery worse for the case the backoff exists to survive.
    const LONGEST: Duration = Duration::from_secs(8);
    /// How many attempts in a row may fail. With the doubling above this is
    /// about half a minute of trying, which covers a daemon being restarted and
    /// does not cover one that is not installed.
    const ATTEMPTS: u32 = 8;
    /// How long a backend has to last to count as having worked.
    ///
    /// **Measured rather than reported**, because the two failures worth telling
    /// apart look identical from here: a backend that ran for an hour and then
    /// lost its daemon is a fresh incident, and one that fell over immediately
    /// eight times is the same incident happening again. A backend that got as
    /// far as running for this long connected, negotiated and processed, so the
    /// next failure starts its own count.
    const SETTLED: Duration = Duration::from_secs(30);

    fn new() -> Self {
        Self {
            delay: Self::FIRST,
            left: Self::ATTEMPTS,
            since: time::Instant::now(),
        }
    }

    /// Note that a backend has just been started.
    fn started(&mut self) {
        self.since = time::Instant::now();
    }

    /// Start the count over, for a backend that was *asked* to stop.
    ///
    /// **Not the same as [`AudioRestart::started`], and deliberately the
    /// opposite of it.** That one says a backend is now running, so the next
    /// failure is judged by how long it lasted; this says the stop about to
    /// happen was not a failure at all. Somebody choosing a different backend
    /// must not be made to wait out a backoff that exists to stop a dead daemon
    /// being hammered, and must not inherit a budget the dead one had spent.
    fn asked_for(&mut self) {
        self.delay = Self::FIRST;
        self.left = Self::ATTEMPTS;
        self.since = time::Instant::now();
    }

    /// Answer how long to wait before trying again, or `None` once there is no
    /// trying left.
    ///
    /// The count is reset first if the backend that just stopped had been
    /// running long enough to have worked.
    fn next(&mut self) -> Option<Duration> {
        if self.since.elapsed() >= Self::SETTLED {
            self.delay = Self::FIRST;
            self.left = Self::ATTEMPTS;
        }

        self.left = self.left.checked_sub(1)?;

        let delay = self.delay;
        self.delay = (self.delay * 2).min(Self::LONGEST);
        Some(delay)
    }
}

/// Whatever became of one audio thread, waited for.
///
/// A named function rather than the `async` block this was, because there are
/// two places that wait now — the first backend and every one after it — and two
/// `async` blocks are two *types*, where the fuse holding them is one.
async fn audio_finished(has_finished: oneshot::Receiver<Result<()>>) -> Result<()> {
    has_finished.await.context("audio thread panicked")?
}

/// How a run of the mixer ended.
///
/// Every way out of [`Application::run`] takes the same road (the audio backend
/// is stopped and the database flushed regardless), so this says only what should
/// happen once that road has been walked, and is answered by whoever owns the
/// process rather than here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// The mixer stopped and should stay stopped.
    Quit,
    /// The mixer stopped and should be started again from the executable on disk.
    Restart,
}

impl From<systray::Shutdown> for Exit {
    #[inline]
    fn from(shutdown: systray::Shutdown) -> Self {
        match shutdown {
            systray::Shutdown::Quit => Exit::Quit,
            systray::Shutdown::Restart => Exit::Restart,
        }
    }
}

/// A way to end this run from inside it, as opposed to from the tray or from a
/// signal.
///
/// It exists for one request, and that request could not be answered any other
/// way: the address livemix listens on is only read at startup, so applying a
/// new one means going away and coming back. A browser asks, and the socket it
/// asked over is one of the things that goes.
///
/// The same shape as the tray's own signal, deliberately, down to the first ask
/// winning: a process already on its way out must not have something put back in
/// its place by a second request landing behind the first.
#[derive(Clone)]
pub(crate) struct Stopping {
    inner: Arc<tokio::sync::watch::Sender<Option<Exit>>>,
}

impl Stopping {
    fn new() -> Self {
        Self {
            inner: Arc::new(tokio::sync::watch::Sender::new(None)),
        }
    }

    /// Ask for this run to end, in the given way.
    pub(crate) fn ask(&self, exit: Exit) {
        self.inner.send_if_modified(|current| {
            if current.is_some() {
                return false;
            }

            *current = Some(exit);
            true
        });
    }

    /// Resolves once somebody has asked, saying which way.
    ///
    /// A stored value rather than a change, for the reason the tray's is: a
    /// request made before the loop got round to this arm still has to be acted
    /// on.
    async fn asked(&self) -> Exit {
        let mut receiver = self.inner.subscribe();

        // The sender is owned here, so it outlives the wait and the only way
        // this resolves is with a value.
        match receiver.wait_for(Option::is_some).await.as_deref() {
            Ok(Some(exit)) => *exit,
            Ok(None) | Err(_) => Exit::Quit,
        }
    }
}

pub struct Application<F = Pending<Exit>> {
    /// The configuration database, opened by whoever is starting the mixer.
    ///
    /// **Not optional and not a path.** It was a path this opened for itself,
    /// which left every caller unable to look at the rows livemix was writing
    /// and left `main` opening the same database twice at startup (the address
    /// to bind has to be read before there is an application to read it). And
    /// it was an `Option`, which said a mixer might have no persistence at all —
    /// something nothing ever asked for, and a branch under every write on the
    /// off-chance.
    db: Db,
    listener: TcpListener,
    without_audio: bool,
    /// What the backend would have said each open device is doing, where there
    /// is no backend to say it. Empty in every run but the browser suite's; see
    /// [`Application::with_device_health`].
    device_health: Vec<api::DeviceHealth>,
    /// What the backend would have found in the graph, on the same terms; see
    /// [`Application::with_graph`].
    graph: (Vec<api::GraphNode>, Vec<api::GraphPort>),
    /// What a controller would have sent, where there is no controller to
    /// send it; see [`Application::with_midi`].
    midi: Vec<(api::PortId, Vec<u8>)>,
    /// The controllers to write down before anything arrives; see
    /// [`Application::with_controllers`].
    controllers: Vec<(api::ControllerId, api::Controller)>,
    midi_mappings: Vec<(api::MidiBindingId, api::MidiMapping)>,
    midi_live: Option<tokio::sync::mpsc::Receiver<(api::PortId, Vec<u8>)>>,
    realtime: bool,
    /// Which audio backend the process was launched with, or `None` for no
    /// opinion — which defers to whatever this build prefers. Only the default:
    /// a stored choice overrules it. See [`Application::with_audio_backend`].
    audio_backend: Option<api::AudioBackendKind>,
    systray: Option<systray::Handle>,
    autostart: Option<Arc<autostart::Autostart>>,
    launched: Option<api::Bind>,
    /// Whether this process started as a satellite; see
    /// [`Application::with_satellite`].
    satellite: bool,
    serve_dir: Option<PathBuf>,
    /// Where takes go, overruling both the setting and the platform. Only ever
    /// set by a test; see [`Application::with_tracks_dir`].
    tracks_dir: Option<PathBuf>,
    /// How takes are kept, when something other than the filesystem is wanted;
    /// see [`Application::with_storage`].
    storage: Option<Arc<dyn crate::Storage>>,
    shutdown: F,
}

impl Application {
    /// Construct a new application listening to the given socket, keeping its
    /// configuration in `db`.
    #[inline]
    pub fn new(listener: TcpListener, db: Db) -> Self {
        Self {
            db,
            listener,
            // A mixer is asked for because low latency is wanted, so this is the
            // default and not turning it on is the choice worth making
            // deliberately. A stored setting may still overrule it either way;
            // this is only what livemix does before anybody has said.
            realtime: true,
            without_audio: false,
            device_health: Vec::new(),
            graph: (Vec::new(), Vec::new()),
            midi: Vec::new(),
            controllers: Vec::new(),
            midi_mappings: Vec::new(),
            midi_live: None,
            audio_backend: None,
            systray: None,
            autostart: None,
            launched: None,
            satellite: false,
            serve_dir: None,
            tracks_dir: None,
            storage: None,
            shutdown: std::future::pending(),
        }
    }

    /// Report what the DSP is doing to a system tray icon.
    #[inline]
    pub fn with_systray(mut self, systray: systray::Handle) -> Self {
        self.systray = Some(systray);
        self
    }

    /// The stored address this server was launched from, where a stored one
    /// overruled `--bind`.
    ///
    /// Handed in rather than read back out of the configuration, because the
    /// socket was already bound by the time this application existed, and
    /// because the *question* it answers is about this process rather than about
    /// the model: is what is stored now the thing that is actually in force, or
    /// is it waiting for a restart. `None` says the command line stood, which
    /// is not the same as any particular address.
    #[inline]
    pub fn with_launched_bind(mut self, bind: Option<api::Bind>) -> Self {
        self.launched = bind;
        self
    }

    /// Whether this process started as a satellite.
    ///
    /// Handed in for the reason the bind is: it was decided before this
    /// application existed, and what it answers is about *this process* rather
    /// than about the model — is what is stored now in force, or is it waiting
    /// for a restart. See `api::ServerConfig::satellite`.
    #[inline]
    pub fn with_satellite(mut self, satellite: bool) -> Self {
        self.satellite = satellite;
        self
    }

    /// Allow clients to install livemix so that it starts with the session.
    ///
    /// Takes a description of how to relaunch *this* server rather than working
    /// one out, since only the caller knows which of its arguments matter.
    /// Without one, clients are told autostart is not something this server can
    /// change.
    #[inline]
    pub fn with_autostart(mut self, autostart: autostart::Autostart) -> Self {
        self.autostart = Some(Arc::new(autostart));
        self
    }

    /// Serve the frontend out of a directory rather than out of the binary.
    ///
    /// Overrules the embedded bundle where both exist, because the reason to
    /// pass one is that what was compiled in is not what is wanted: a browser
    /// test against a frontend built into a directory of its own, or a
    /// stylesheet change that would otherwise mean relinking the server.
    ///
    /// It is a fact about how this process was started rather than a setting.
    /// Nothing stores it and nothing reports it, for the reason `--no-systray`
    /// is not stored either — a mixer that came back from a restart serving a
    /// directory that has since been deleted would be a blank page with no way
    /// to say why.
    #[inline]
    pub fn with_serve_dir(mut self, dir: impl AsRef<Path>) -> Self {
        self.serve_dir = Some(dir.as_ref().to_owned());
        self
    }

    /// Write takes here rather than wherever the setting and the platform
    /// resolve to.
    ///
    /// **For a test, and for the reason [`Self::with_config_path`] exists.**
    /// Left unset, the tracks directory falls back to the data directory the
    /// platform hands out — which for a browser test running on a developer's
    /// machine is their own recordings, written into and left behind. A suite
    /// that puts files in the folder it is meant to be testing against is one
    /// whose results cannot be trusted.
    ///
    /// It overrules the stored setting rather than seeding it, so nothing about
    /// what a session has chosen is changed by running under one.
    #[inline]
    pub fn with_tracks_dir(mut self, dir: impl AsRef<Path>) -> Self {
        self.tracks_dir = Some(dir.as_ref().to_owned());
        self
    }

    /// Keep takes somewhere other than the filesystem.
    ///
    /// The directory above still decides what a take is *called* and what the
    /// browser is shown; this decides where that name means something. Left
    /// unset it is `storage::Disk`, which is the only answer for a mixer
    /// somebody is using.
    ///
    /// `storage::Memory` is the other one, and it is the browser suite's: a
    /// livemix per test that writes takes is a directory made, a directory
    /// removed, and a killed run leaving both behind — none of which is what the
    /// suite is testing. Everything above the four operations in
    /// [`crate::storage`] runs either way, which is the whole point of the API
    /// being that small.
    #[inline]
    pub fn with_storage(mut self, storage: impl crate::Storage) -> Self {
        self.storage = Some(Arc::new(storage));
        self
    }

    /// Disable audio processing.
    #[inline]
    pub fn without_audio(mut self) -> Self {
        self.without_audio = true;
        self
    }

    /// Say what devices the backend has open, for a run that has no backend.
    ///
    /// **The browser suite's, and the only way the DSP panel's device sections
    /// can be reached on a machine that is not running WASAPI.** Those readings
    /// exist only for a backend that opens its own endpoints, and every one of
    /// them is written by the audio thread — so a suite that runs
    /// [`Self::without_audio`] has no way to draw the half of that panel which
    /// is about devices at all.
    ///
    /// Seeded beside a timing history rather than instead of one: on a real desk
    /// both are written on the same one-second tick, and a fixture that had the
    /// history without the live list would be a panel whose charts describe
    /// endpoints it does not list. See `e2e::Session::timings`.
    #[inline]
    pub fn with_device_health(mut self, devices: Vec<api::DeviceHealth>) -> Self {
        self.device_health = devices;
        self
    }

    /// Say what the backend would have found in the graph, for a run that has
    /// no backend.
    ///
    /// **The browser suite's, and on the same terms as [`Self::with_device_health`]:
    /// the graph model is written only by a backend walking a registry, so a
    /// suite running [`Self::without_audio`] has an empty one** — and the
    /// patchbay, the rules window, the inspector and the list of MIDI devices
    /// are each nothing but a reading of it. A fault in any of them is
    /// unreachable from a browser until something has been put there.
    ///
    /// Seeded through the same mutators the backend publishes through
    /// (`SharedState::upsert_graph_node` / `upsert_graph_port`), so what a test
    /// puts in the graph arrives at a client exactly as a real device does,
    /// events and all. Nodes before ports, which is the order the registry
    /// answers in and the order every reader assumes.
    #[inline]
    pub fn with_graph(mut self, nodes: Vec<api::GraphNode>, ports: Vec<api::GraphPort>) -> Self {
        self.graph = (nodes, ports);
        self
    }

    /// Say what the desk's controllers have sent, for a run that has no
    /// controllers.
    ///
    /// **The browser suite's, and the only way the MIDI traffic window can be
    /// reached from a browser at all.** A message arrives on an ear that a
    /// graph backend stands up, and a suite running [`Self::without_audio`] has
    /// none — so the window is a reading of an empty record however wrong it is.
    ///
    /// Delivered through `on_midi_message`, which is the very call the backend
    /// makes for every message it drains: what a test seeds therefore takes the
    /// same path a real knob takes, mappings and monitor and links alike. Which
    /// also means it is not a pure fixture — a seeded message moves whatever
    /// mapping names it, exactly as the real one would.
    #[inline]
    pub fn with_midi(mut self, messages: Vec<(api::PortId, Vec<u8>)>) -> Self {
        self.midi = messages;
        self
    }

    /// Say what has been learned, for a run that cannot learn anything.
    ///
    /// **A mapping is made by arming a control and then touching the knob**, and
    /// the second half of that is a real message through a real transport. A
    /// suite running [`Self::without_audio`] has no transport, so it has never
    /// been able to make one — which left the mapping window testable only in
    /// the state where nothing is mapped, and left everything a mapping *does*
    /// unreachable from a browser: what it listens for, the mode it reads a
    /// message in, the takeover rule, the re-attachment of an orphan.
    ///
    /// Written as config rows through the same door the learn path writes
    /// through, so a seeded mapping is the same row a learned one is. It is not
    /// a second kind of mapping and there is nothing here that a real one does
    /// not have.
    ///
    /// **This is not the whole of what is missing.** It seeds what was learned,
    /// not the *arrival* that learns it: a test that wants the desk to hear
    /// something still has the transport wall in front of it, which is what
    /// `Application::with_midi` steps around by entering after the ear. See the
    /// meter item in `TODO.md` for the other half.
    pub fn with_midi_mappings(
        mut self,
        mappings: Vec<(api::MidiBindingId, api::MidiMapping)>,
    ) -> Self {
        self.midi_mappings = mappings;
        self
    }

    /// The controllers this desk answers to, written before anything
    /// arrives.
    ///
    /// **A message is read by the controllers its port is joined to and by nothing
    /// else**, so a fixture that seeds traffic and no controller seeds traffic
    /// nobody reads — which is correct, and is not what a test of learning or
    /// of a mapping lighting up is about.
    pub fn with_controllers(mut self, controllers: Vec<(api::ControllerId, api::Controller)>) -> Self {
        self.controllers = controllers;
        self
    }

    /// Take MIDI messages while livemix is running, rather than only at the
    /// start of it.
    ///
    /// **[`Self::with_midi`] seeds what has *already* arrived, and a great deal
    /// cannot be reached that way.** Learning is the plain case: a control is
    /// armed by a press in the browser, and the message that completes it has
    /// to arrive *after* that press. Seeded at startup it arrives at a desk
    /// that is not listening for it, so the one gesture the mapping window
    /// exists to serve has never been testable end to end.
    ///
    /// A channel rather than a handle, so nothing internal leaves the crate:
    /// what a caller gets is the ability to say "this device sent these bytes",
    /// which is exactly what a controller can say and nothing more.
    ///
    /// **It enters where [`Self::with_midi`] enters** — `on_midi_message`, past
    /// the transport and the ear — so it moves mappings, fills the monitor and
    /// completes a learn, and does *not* reach a MIDI strip. The strip path is
    /// the audio thread's and is not reachable from here at all; see the meter
    /// item in `TODO.md`.
    pub fn with_live_midi(
        mut self,
        rx: tokio::sync::mpsc::Receiver<(api::PortId, Vec<u8>)>,
    ) -> Self {
        self.midi_live = Some(rx);
        self
    }

    /// Run the audio thread at ordinary priority rather than asking to preempt
    /// the rest of the machine.
    ///
    /// Only the *default*: what is stored overrules it, in either direction, and
    /// the switch can be moved while livemix runs. Worth passing where the audio
    /// is incidental to what the machine is for: a mixer that never has to hold
    /// a deadline gives up nothing by staying out of everything else's way.
    #[inline]
    pub fn without_realtime(mut self) -> Self {
        self.realtime = false;
        self
    }

    /// Run on a named audio backend rather than whichever this build prefers.
    ///
    /// Only the *default*: a stored choice overrules it, in either direction,
    /// and the backend can be changed while livemix runs — the audio thread is
    /// restarted onto the new one, which is a thing livemix already does
    /// whenever a daemon goes away.
    ///
    /// **A backend this build does not have is not corrected here.** It is
    /// reported and left standing, because whether a backend can run is a fact
    /// about the machine this minute and the answer somebody gave should still
    /// be there when it changes.
    #[inline]
    pub fn with_audio_backend(mut self, backend: api::AudioBackendKind) -> Self {
        self.audio_backend = Some(backend);
        self
    }
}

impl<F> Application<F>
where
    F: Future<Output = Exit>,
{
    /// Modify the application with a custom shutdown future.
    ///
    /// Once the future is signaled, the application should shut down, in the way
    /// the future resolved to.
    ///
    /// By default, this future never completes.
    #[inline]
    pub fn with_shutdown<U>(self, shutdown: U) -> Application<U>
    where
        U: Future<Output = Exit>,
    {
        Application {
            db: self.db,
            listener: self.listener,
            without_audio: self.without_audio,
            device_health: self.device_health,
            graph: self.graph,
            midi: self.midi,
            controllers: self.controllers,
            midi_mappings: self.midi_mappings,
            midi_live: self.midi_live,
            realtime: self.realtime,
            audio_backend: self.audio_backend,
            systray: self.systray,
            autostart: self.autostart,
            launched: self.launched,
            satellite: self.satellite,
            serve_dir: self.serve_dir,
            tracks_dir: self.tracks_dir,
            storage: self.storage,
            shutdown,
        }
    }

    pub async fn run(mut self) -> Result<Exit> {
        let systray = self.systray;
        let autostart = self.autostart;

        let db = self.db;

        let config = db
            .load()
            .await
            .context("loading configuration from database")?;

        let shared = Shared::from_config(&config).context("setting up shared state from config")?;

        // Persistence is incremental from here on (see `Db::apply`); the loaded
        // config is only needed to seed the shared state.
        drop(config);

        // The timing history from the last run, if there is one. A diagnostic
        // that started empty on every launch would be blind to exactly the fault
        // worth catching: a graph that stumbles once every twenty minutes.
        //
        // Every failure here is logged and stepped over rather than returned. A
        // cache that cannot be read is a cache to throw away: the format is
        // positional, so an older build's bytes will not decode against a
        // `TimingSample` that has since grown a field, and refusing to start the
        // mixer over that would be absurd.
        {
            match db.load_cache(api::ConfigField::Timings).await {
                Ok(Some(bytes)) => match api::TimingsHistoryEvent::from_storage(&bytes) {
                    Ok(history) => shared
                        .shared()
                        .restore_timings_history(history.first, history.samples),
                    Err(error) => {
                        tracing::warn!("Discarding unreadable timing history: {error}");
                    }
                },
                Ok(None) => {}
                Err(error) => tracing::warn!("Failed to read cached timing history: {error}"),
            }

            // Beside the history and for the same reason: on a real desk the
            // audio thread writes both on one tick, and the browser suite has
            // no audio thread. Empty in every other run, which is what
            // `set_device_health` would have been left holding anyway.
            if !self.device_health.is_empty() {
                shared
                    .shared()
                    .set_device_health(self.device_health.clone());
            }

            // And the graph, which a run with no backend has none of. Through
            // the mutators the backend publishes through, so a seeded device
            // reaches a client exactly as a real one does; see
            // `Application::with_graph`.
            {
                let (nodes, ports) = &self.graph;

                for node in nodes {
                    shared.shared().upsert_graph_node(node.clone());
                }

                for port in ports {
                    shared.shared().upsert_graph_port(port.clone());
                }
            }

            // What has been learned, written as the rows a learned mapping is
            // written as; see `Application::with_midi_mappings`. Before the
            // traffic below, so a seeded message is acted on by a seeded
            // mapping rather than arriving at a desk that has not read them yet.
            // Before the mappings, because a mapping names a controller: a desk
            // that read the mapping first would hold one pointing at nothing
            // for as long as it took to read the next row.
            for (id, held) in &self.controllers {
                // **The ports first, under the identifiers the row names.** A
                // controller owns its ports, so a seeded row naming ports this
                // run has never made is a row the reconcile pass reads as
                // *missing its ears* — it would draw two more and rewrite the
                // row, and the fixture would then be speaking on ports nothing
                // owns. Standing them up here is standing in for the pass.
                for (port, direction) in [
                    (held.control, api::Direction::Input),
                    (held.mouth, api::Direction::Output),
                ] {
                    if let Some(port) = port {
                        shared
                            .shared()
                            .add_port_with_id(port, direction, api::Signal::Midi);
                    }
                }

                if let Some(payload) = held.encode() {
                    shared
                        .shared()
                        .set_config(api::Controller::key(*id), payload);
                }
            }

            // **And the ports every controller owns**, which is the desk's to make
            // and not the row's to carry: a seeded controller names ports that this
            // run has not drawn, and one loaded from the database names ports a
            // *previous* run drew. Both cases are the same question — does this
            // controller have its ears — and this is the one answer to it.
            //
            // Here rather than only on a write, because a desk that has just
            // started has read every controller it holds and had no write at all.
            shared.shared().reconcile_controller_ports();

            for (id, mapping) in &self.midi_mappings {
                if let Some(payload) = mapping.encode() {
                    shared
                        .shared()
                        .set_config(api::MidiMapping::key(*id), payload);
                }
            }

            // And anything a controller sends *while* the run is going, which is
            // the half `with_midi` cannot reach; see
            // `Application::with_live_midi`. Its own task, because it outlives
            // this block and ends when the channel is dropped.
            if let Some(mut rx) = self.midi_live.take() {
                let shared = shared.clone();

                tokio::spawn(async move {
                    while let Some((port, data)) = rx.recv().await {
                        shared.shared().on_midi_message(port, &data);
                    }
                });
            }

            // And whatever a controller would have sent, on the same terms and
            // down the same call the backend makes; see
            // `Application::with_midi`.
            for (port, data) in &self.midi {
                shared.shared().on_midi_message(*port, data);
            }

            // The edit history, on the same terms and for the same reasons. A
            // history that will not decode is discarded rather than fought over:
            // what it costs is the ability to undo edits made before this start,
            // which is exactly what a cache losing its row is meant to cost.
            match db.load_cache(api::ConfigField::History).await {
                Ok(Some(bytes)) => match musli::storage::from_slice(&bytes) {
                    Ok(history) => shared.shared().restore_history(history),
                    Err(error) => {
                        tracing::warn!("Discarding unreadable edit history: {error}");
                    }
                },
                Ok(None) => {}
                Err(error) => tracing::warn!("Failed to read cached edit history: {error}"),
            }
        }

        // Where takes are written, resolved once: the stored setting if there is
        // one, and otherwise whatever data directory this platform hands out.
        // Resolved here rather than by a client for the reason the bound address
        // is reported rather than derived — only the server can ask the platform
        // — and once rather than per take, because moving it while something is
        // recording would leave a take split across two directories.
        {
            let tracks_config = shared
                .shared()
                .config()
                .lock()
                .get(&api::TracksConfig::KEY)
                .and_then(api::TracksConfig::decode)
                .unwrap_or_default();

            // Before the directory is resolved, because resolving it is what
            // decides whether recording is available at all and this is half of
            // the answer.
            if let Some(storage) = self.storage.clone() {
                shared.shared().set_storage(storage);
            }

            // What was asked for outright wins over the setting, which is what
            // makes a test's directory a test's directory whatever the machine
            // it runs on has stored.
            let resolved = self
                .tracks_dir
                .clone()
                .or_else(|| crate::tracks::store::resolve_directory(&tracks_config));

            match resolved {
                Some(directory) => {
                    tracing::info!("Recording into {}", directory.display());
                    shared.shared().set_tracks_directory(directory);
                }
                None => {
                    // Not fatal: a mixer with nowhere to write is a mixer that
                    // cannot record, which is a great deal less than a mixer
                    // that will not start.
                    tracing::warn!("No data directory; recording is unavailable");
                }
            }
        }

        // Asked for by a browser wanting a setting applied that is only read at
        // startup, and answered by the loop below like any other way out.
        let stopping = Stopping::new();

        // What every link carries, and the one thing both the sockets and the
        // audio thread hold: the network's side of the handover is here, and the
        // mixer's side is a port with something to deliver. See
        // `crate::network`.
        let engine = Arc::new(crate::network::Engine::default());

        // **What the links offer a far end, which is what is actually bound
        // rather than what is stored.** Made here, before either the sockets
        // that answer or the task that binds, because both ends of every link
        // read it: one to offer it and one to say it has moved. See
        // `network::taking`.
        let (offer, offered) = tokio::sync::watch::channel(None);

        let mut serve = pin!(crate::web::serve(
            shared.clone(),
            engine.clone(),
            offered.clone(),
            autostart,
            crate::web::Launched {
                bind: self.launched,
                satellite: self.satellite,
            },
            stopping.clone(),
            self.serve_dir,
            self.listener
        ));

        let audio_notify = Arc::new(Wake::new()?);

        let audio_shutdown = Arc::new(Wake::new()?);
        let audio_client = shared.wake_client(audio_notify.clone());

        let mut audio = pin!(Fuse::empty());

        // The audio thread, once it has said what it is called, and what its
        // priority was last set to. Both stay `None` where there is no audio at
        // all: there is nothing to schedule, and nothing to report about it.
        let mut audio_thread = None;
        let mut realtime_applied = None;

        // Which backend the running thread was started on, so a stored choice
        // that changes can be noticed as a *change* rather than re-applied every
        // time anything else in the config row moves.
        let mut running_backend = None;

        // Read out before the loop because `self` is taken apart on the way into
        // it, and because this is only the *default*, which is a different thing
        // from what is wanted: see `sync_realtime`.
        let realtime_default = self.realtime;

        // The same, and for the same reason: `--audio-backend` says what to run
        // before anybody has stored a choice, and the stored one overrules it.
        let backend_default = self.audio_backend;

        // Read out for the same reason `realtime_default` is: `self` does not
        // survive into the loop below.
        let without_audio = self.without_audio;

        // Asked here rather than where a device is made, which is on the audio
        // thread: the answer is a `stat`, and a device names an icon only when
        // livemix has actually installed one — see `install::installed_icon` for
        // why naming one that is not there is worse than naming none. Once per
        // launch, so `--install` run since takes effect on the next one, and once
        // for *every* attempt at a backend rather than per attempt.
        let icon = crate::install::installed_icon();

        // How long to wait before the next attempt at a backend, and how many are
        // left. Both are reset the moment one runs for long enough to have
        // worked; see [`AudioRestart`].
        let mut restarts = AudioRestart::new();
        let mut restart = pin!(Fuse::<time::Sleep>::empty());

        // Starting the audio thread, which is done again each time the daemon
        // takes one away. Everything it needs is cloned per attempt: a thread is
        // the one thing here that cannot be restarted, only replaced.
        let start_audio = {
            let audio_shutdown = audio_shutdown.clone();
            let audio_notify = audio_notify.clone();
            let audio_client = audio_client.clone();
            let engine = engine.clone();
            let icon = icon.clone();

            move |kind: api::AudioBackendKind| -> Result<(
                oneshot::Receiver<realtime::Thread>,
                oneshot::Receiver<Result<()>>,
            )> {
                // Reported in two parts because they are wanted at two different
                // times: what the thread is called is wanted immediately, so that
                // its priority can be set while it is still connecting, and what
                // became of it is wanted at the very end.
                let (started, has_started) = oneshot::channel();
                let (finished, has_finished) = oneshot::channel();

                // A thread of its own rather than a blocking task, which is what
                // this was. A blocking task is a thread the runtime lends out and
                // takes back, and neither half of that suits a mixer: the pool
                // decides how many there are and reuses them for whatever asks
                // next, so it is not something to hand a scheduling policy to: a
                // priority raised on a borrowed thread outlives the borrow.
                // Owning the thread is also what makes the deadline below the
                // only wait there is, since the runtime never has to be shut down
                // around it.
                thread::Builder::new()
                    .name(AUDIO_THREAD.to_owned())
                    .spawn({
                        let audio_shutdown = audio_shutdown.clone();
                        let audio_notify = audio_notify.clone();
                        let audio_client = audio_client.clone();
                        let engine = engine.clone();
                        let icon = icon.clone();

                        move || {
                            // Before anything else this thread does. Only a
                            // thread can name itself to a scheduler, and
                            // everything below it here waits on PipeWire, so a
                            // name sent after the connection would be a mixer
                            // running at ordinary priority for as long as the
                            // daemon took to answer.
                            let _ = started.send(realtime::Thread::current());

                            let result = (|| -> Result<()> {
                                let mut audio_backend = AudioBackend::new(
                                    Some(kind),
                                    &audio_shutdown,
                                    &audio_notify,
                                    &audio_client,
                                    engine,
                                    icon,
                                )?;

                                audio_backend.run()
                            })();

                            // Nobody waiting is a shutdown that gave up on this
                            // thread and has already said so, which is not a
                            // second thing to report.
                            let _ = finished.send(result);
                        }
                    })
                    .context("spawning the audio thread")?;

                Ok((has_started, has_finished))
            }
        };

        if !without_audio {
            // Said once, at the level a fault is looked for at. "livemix will not
            // make a sound" is most often "this build has no backend for that",
            // and this is the line that answers it without anybody having to
            // guess from a compile-time list they cannot see.
            for status in audio_backend_statuses() {
                tracing::debug!(
                    backend = %status.kind,
                    available = status.availability.is_available(),
                    "Audio backend"
                );
            }

            let kind = wanted_backend(&audio_client, backend_default);
            tracing::info!("Audio backend: {kind}");
            let (has_started, has_finished) = start_audio(kind)?;

            audio_thread = Some(
                has_started
                    .await
                    .context("audio thread went away before it started")?,
            );

            running_backend = Some(kind);
            publish_backend(&audio_client, Some(kind), Some(kind));
            audio.set(Fuse::new(audio_finished(has_finished)));
        }

        let client = shared.notify_client();

        // **After the client that writes it down, and that ordering is the whole
        // of what was wrong with doing it earlier.** A setting is announced to
        // every client that exists when it is written, and the one that drains
        // into the database is this one — so a key generated before it was made
        // was a key nothing ever persisted, and every restart made another that
        // nobody had been given.
        //
        // Still before anything can arrive, which is the point of generating it
        // at startup at all: it is what somebody pastes into the *other*
        // machine, so it has to exist before they go looking for it. Written
        // once and never replaced; see `SharedState::ensure_peer_key`.
        if shared.shared().ensure_peer_key() {
            tracing::info!("Generated a key for peers to join with");
        }

        // The socket datagrams arrive on, kept in step with the setting it is
        // opened from for as long as this runs. Started after the key exists,
        // because what may feed it is authorised over `/peer` — and before the
        // links, because a link that negotiated the fast path against a socket
        // that was not up yet would be a link telling the far end to send into
        // nothing.
        //
        // Aborted with the run for the reason the links are: a socket still
        // reading after livemix has decided to stop is a process that will not
        // exit.
        let _fast = AbortOnDrop(tokio::spawn({
            let shared = shared.clone();
            let engine = engine.clone();
            let client = shared.notify_client();

            async move {
                if let Err(error) = crate::network::take(shared, engine, client, offer).await {
                    tracing::warn!(?error, "Taking datagrams stopped");
                }
            }
        }));

        // **A client of its own**, because it has its own queue to drain: a
        // consumer sharing this loop's would take events out from under the
        // database. See `SharedClient`.
        //
        // Aborted with the run: a link is a socket, and one still reconnecting
        // after livemix has decided to stop is a process that will not exit.
        let peers = tokio::spawn({
            let shared = shared.clone();
            let client = shared.notify_client();
            let engine = engine.clone();

            async move {
                if let Err(error) = crate::peer::supervise(shared, engine, client, offered).await {
                    tracing::warn!(?error, "Peer links stopped");
                }
            }
        });

        let _peers = AbortOnDrop(peers);

        // Before the loop, so that a mixer starts as it means to run rather than
        // at ordinary priority until something happens to be changed.
        if let Some(thread) = audio_thread {
            sync_realtime(thread, &client, realtime_default, &mut realtime_applied).await;
        }

        let mut ctrl_f = pin!(ctrl_c());
        let mut shutdown = pin!(self.shutdown);

        let mut resampler = GainSampler::new(shared.clone());
        let mut spectrum_sampler = SpectrumSampler::new(shared.clone());

        // The disk side of recording. An arm of its own rather than something
        // the audio thread wakes: waking is a syscall, and the process callback
        // does not make any. It polls the rings instead, on a clock, which is
        // also what bounds what a crash costs.
        let mut tracks = crate::tracks::Store::new(shared.clone());

        // Recordings nothing names any more, from a run that ended badly enough
        // to leave some. Once, at startup, rather than on a timer: a file is
        // only orphaned by an edit, and an edit is followed by a flush.
        if let Err(error) = tracks.reap().await {
            tracing::warn!("Could not tidy the recordings directory: {error}");
        }

        // Whether the tape was rolling last time this was looked at, which is
        // how the disk side learns that a take should be started. Polled beside
        // the drain rather than driven by the event, because it is the *edge*
        // that matters and the transport reports a state.
        let mut was_recording = false;

        // Polled here rather than off the back of a websocket: the tray is what
        // is watching when nothing is connected, which is exactly when nothing
        // else is sampling the timings.
        let mut systray_tick = time::interval(SYSTRAY_INTERVAL);

        // The write clock. Empty is nothing owed; armed is a batch waiting for
        // its deadline. A `Fuse` rather than an interval because an interval is
        // always armed, and a mixer nobody is touching would then wake once a
        // second for a database it is not writing to.
        let mut flush = pin!(Fuse::<time::Sleep>::empty());
        // When the last batch went down, which is what the next deadline is
        // measured from. `None` until something has been written, so the first
        // change of a run does not wait on a second that never started.
        let mut last_write: Option<time::Instant> = None;

        // What the caller is told this run ended as. Only the shutdown future can
        // ask for anything but a plain stop: a backend that fell over is not a
        // reason to put another one in its place.
        let exit;

        loop {
            tokio::select! {
                _ = ctrl_f.as_mut() => {
                    tracing::info!("Received Ctrl-C, shutting down");
                    exit = Exit::Quit;
                    break;
                }
                signalled = shutdown.as_mut() => {
                    tracing::info!("Received shutdown signal, shutting down");
                    exit = signalled;
                    break;
                }
                asked = stopping.asked() => {
                    tracing::info!("A client asked for this run to end, shutting down");
                    exit = asked;
                    break;
                }
                () = client.notified() => {
                    // Drained now and written later. The queue must not be left
                    // to grow across the deadline: `sync_realtime` below reads
                    // what this took out, and a setting somebody typed must not
                    // wait on a fader's second.
                    if db.drain(&client) && flush.is_empty() {
                        let deadline = last_write
                            .map_or_else(time::Instant::now, |at| at + FLUSH_INTERVAL);

                        flush.set(Fuse::new(time::sleep_until(deadline)));
                    }

                    // Read back rather than picked out of the drain above, which
                    // has already consumed it: the setting is one value, so what
                    // it is *now* is the whole of what was asked for, however many
                    // events went past on the way. `sync_realtime` answers nothing
                    // when nothing moved, which is every other burst.
                    if let Some(thread) = audio_thread {
                        sync_realtime(thread, &client, realtime_default, &mut realtime_applied).await;
                    }

                    // **A backend chosen while livemix runs is applied by
                    // starting the audio thread again on it** — the same path a
                    // daemon going away already takes, which is why there is
                    // nothing here but a stop and a note that it was asked for.
                    if !without_audio {
                        let wanted = wanted_backend(&client, backend_default);

                        match running_backend {
                            // Running the wrong one. Stopping it is enough: the
                            // branch that notices resolves the setting again.
                            Some(current) if current != wanted => {
                                tracing::info!(
                                    "Audio backend changed from {current} to {wanted}"
                                );

                                restarts.asked_for();
                                audio_shutdown.signal()?;
                            }
                            // Nothing running and nothing scheduled, because the
                            // attempts ran out. A new choice is a new reason to
                            // try, and it starts with a fresh budget — the last
                            // one was spent on a different backend.
                            None if restart.is_empty() => {
                                tracing::info!("Trying {wanted} after giving up earlier");

                                restarts.asked_for();
                                restart.set(Fuse::new(time::sleep(AudioRestart::FIRST)));
                            }
                            // Either it is already what was asked for, or an
                            // attempt is already on its way and will resolve the
                            // setting for itself.
                            _ => {}
                        }
                    }
                }
                () = flush.as_mut() => {
                    db.flush(&client).await.context("persisting configuration")?;

                    // Noted after the write rather than before it, so a write
                    // that took its time pushes the next deadline out by what it
                    // cost rather than eating into it. Anything queued while it
                    // was in flight wakes the arm above on the next turn of the
                    // loop and arms a fresh deadline: `Notify::notify_one` holds
                    // a permit, so a wake-up that landed mid-write is not lost.
                    last_write = Some(time::Instant::now());
                }
                // Only the *tick* is selected on. The work it stands for is
                // awaited in the body, exactly as the flush above is, and for a
                // sharper reason than tidiness: `Store::work` carries the lanes
                // out to a blocking thread and back, so a future dropped because
                // another arm won takes the open WAV writer and the ring ends
                // with it — and a ring end is handed out once. Selected on
                // directly, this recorded nothing at all after the first tick,
                // while still creating the take and the file it never wrote to.
                _ = tracks.tick() => {
                    // A take that could not be written is reported and the mixer
                    // carries on: a full disk stops the recording, not the audio.
                    if let Err(error) = tracks.work().await {
                        tracing::error!("Recording: {error}");
                    }

                    // The rising edge of record is what starts a take. Asked
                    // here rather than from the event, because a browser
                    // pressing record and the transport actually rolling are the
                    // same instant only from the transport's side.
                    let recording = shared.shared().transport().load().captures();

                    if recording && !was_recording && let Err(error) = tracks.begin().await {
                        tracing::error!("Could not start recording: {error}");
                    }

                    // Falling edge: whatever the takes named is now what the
                    // lanes hold, so anything left over is a file nobody names.
                    if !recording && was_recording && let Err(error) = tracks.reap().await {
                        tracing::warn!("Could not tidy the recordings directory: {error}");
                    }

                    was_recording = recording;
                }
                _ = resampler.work() => {
                }
                _ = spectrum_sampler.work() => {
                }
                _ = systray_tick.tick(), if systray.is_some() => {
                    if let Some(systray) = &systray {
                        systray.set_status(systray_status(&client));
                        systray.set_controls(systray_controls(&client));
                    }
                }
                // A press on a panel slider, which is one more client moving a
                // fader. Cancel-safe (see `systray::Handle::command`), so it
                // belongs here rather than in a task of its own — and being
                // here is what lets it act on the same shared state everything
                // else in this loop does, with no lock held across an await.
                command = maybe_command(systray.as_ref()) => {
                    systray_command(&client, command);
                }
                result = serve.as_mut() => {
                    tracing::info!("Web frontend shut down");
                    result?;
                    exit = Exit::Quit;
                    break;
                },
                // **The backend going is not the mixer going.** A daemon restart
                // ends the connection every backend is built on, and the thread
                // comes back with whatever the socket said. The desk is all still
                // here — the faders, the routes, the takes on disk — so what
                // happens is another backend, after a wait; see [`AudioRestart`].
                //
                // A clean return is treated the same way. It happens when the
                // backend was *asked* to stop, which is either the shutdown below
                // the loop (not reached from here) or somebody having chosen a
                // different backend — and that one wants exactly this path, since
                // starting another one is the whole point of it.
                result = audio.as_mut() => {
                    match result {
                        Ok(()) => tracing::warn!("{AUDIO_THREAD} stopped"),
                        Err(error) => tracing::error!("{AUDIO_THREAD} stopped: {error:?}"),
                    }

                    // What livemix can see of the graph went with the connection
                    // that could see it. Said now rather than when a new backend
                    // comes up, so a patchbay is not left listing the devices of
                    // a daemon that has gone.
                    shared.shared().clear_graph();

                    // Nothing left to raise or lower until there is a thread
                    // again, and the next one is a different thread: what was
                    // applied to the last one is not something to compare
                    // against.
                    audio_thread = None;
                    realtime_applied = None;
                    running_backend = None;

                    // **Out of attempts is not out of livemix.** This used to end
                    // the process, which is the wrong answer for the case it
                    // happens in: a backend that will not start is usually a
                    // daemon that is not running, and a mixer that exits over that
                    // cannot be there when the daemon comes back — nor can the
                    // web UI that was going to say what was wrong. So the desk
                    // stays up with nothing under it, and choosing a backend from
                    // the settings page is what asks again; see the config branch
                    // above.
                    // **A backend this build does not have is not worth waiting
                    // for.** The backoff exists for a daemon that is coming back;
                    // nothing is coming back here, so trying eight times only
                    // fills the log with the same line. Said once, and then
                    // livemix sits and waits for somebody to choose differently.
                    let wanted = wanted_backend(&client, backend_default);

                    // Nothing running, but what is *wanted* has not changed —
                    // and the two disagreeing is exactly the state a settings
                    // page draws as an error. Clearing both would draw it as an
                    // absence instead, which says nothing is wrong.
                    publish_backend(&client, Some(wanted), None);

                    if !audio_backend_is_compiled(wanted) {
                        tracing::error!(
                            "This build has no {wanted} audio backend, so livemix is running \
                             with no audio. The setting is left as it is; choose a backend \
                             livemix has, or run a build that has this one."
                        );

                        continue;
                    }

                    let Some(delay) = restarts.next() else {
                        tracing::error!(
                            "{AUDIO_THREAD} would not start; livemix is running with no audio. \
                             Choose a backend to try again."
                        );

                        continue;
                    };

                    tracing::info!("Starting {AUDIO_THREAD} again in {delay:?}");
                    restart.set(Fuse::new(time::sleep(delay)));
                },
                // The wait between attempts. An attempt that cannot even spawn a
                // thread is the process being out of them, which is not something
                // waiting fixes.
                () = restart.as_mut() => {
                    // Resolved again here rather than remembered, so an attempt
                    // that was scheduled before somebody changed the setting
                    // comes up on what is wanted now.
                    let kind = wanted_backend(&client, backend_default);
                    let (has_started, has_finished) = start_audio(kind)?;

                    audio_thread = Some(
                        has_started
                            .await
                            .context("audio thread went away before it started")?,
                    );

                    running_backend = Some(kind);
                    publish_backend(&client, Some(kind), Some(kind));
                    restarts.started();

                    audio.set(Fuse::new(audio_finished(has_finished)));

                    // The new thread starts at ordinary priority, whatever the
                    // last one was left at, so this is not an echo of a setting
                    // that has not moved — it is the only thing that raises it.
                    if let Some(thread) = audio_thread {
                        sync_realtime(
                            thread,
                            &client,
                            realtime_default,
                            &mut realtime_applied,
                        ).await;
                    }
                },
            }
        }

        if !audio.is_empty() {
            tracing::info!("Waiting for audio backend to finish");
            audio_shutdown.signal()?;

            match time::timeout(AUDIO_SHUTDOWN_TIMEOUT, audio.as_mut()).await {
                Ok(result) => result.context("waiting for audio backend to finish")?,
                // Not an error to return: the rest of the shutdown, and the
                // database flush below it in particular, is worth more than a
                // backend which has stopped answering. This is the only report
                // there is, unlike a blocking task, which `blocking::shutdown`
                // would name again at the very end, and it is enough, because a
                // thread of our own cannot hold the exit open. Returning from
                // `main` ends every thread the process has.
                Err(_) => tracing::error!(
                    "{AUDIO_THREAD} did not finish within {AUDIO_SHUTDOWN_TIMEOUT:?}, leaving it behind"
                ),
            }
        }

        // After the audio thread has stopped and before the database flush, in
        // that order and for a reason: the thread has finished writing into the
        // rings, so what is in them now is the whole of the take; and the rows
        // saying how long each take is are written by the flush below, so they
        // have to be told first.
        //
        // A take that was running when the mixer stopped is therefore a complete
        // file rather than one missing its last interval — which is what the
        // periodic `flush` bounds, not what it replaces.
        if let Err(error) = tracks.finish_all().await {
            tracing::error!("Could not finish recording: {error}");
        }

        // Flush any events that arrived after the last notification, and
        // whatever the last deadline left owed. Written without waiting for one:
        // the loop is over, so there is no burst left to bound.
        {
            db.drain(&client);

            if let Err(error) = db.flush(&client).await {
                tracing::error!("Failed to persist configuration: {error}");
            }

            // The history goes out with it, as one blob under one key. Written
            // here rather than as it accumulates, because a row rewritten once a
            // second for an hour is a hundred kilobytes of write amplification to
            // save a diagnostic, and a history lost to a crash is a history
            // lost, not a mixer that has forgotten a setting.
            let (first, samples) = client.shared().timings_history();
            let history = api::TimingsHistoryEvent { first, samples };

            match history.to_storage() {
                Ok(bytes) => {
                    if let Err(error) = db.store_cache(api::ConfigField::Timings, bytes).await {
                        tracing::error!("Failed to persist timing history: {error}");
                    }
                }
                Err(error) => tracing::error!("Failed to encode timing history: {error}"),
            }
        }

        // **Before the process goes, and waited for.** The tray runs in a task
        // nobody was holding on to, so a run that simply ended left that task
        // cancelled wherever it happened to be — on Windows inside its message
        // loop, before the line that tells the shell to remove the icon. What was
        // left behind is an icon whose window has gone, which does nothing when
        // it is clicked and which the shell goes on drawing until somebody
        // hovers the notification area.
        if let Some(systray) = &systray {
            systray.stop().await;
        }

        tracing::info!("Shutting down");
        Ok(exit)
    }
}

/// Bring the audio thread's priority to what is being asked of it, and publish
/// what came of that.
///
/// `applied` is what was last asked for, which is what makes this cheap enough to
/// call after every drain: the setting moves about as often as somebody opens the
/// settings window, and everything below the comparison is a syscall or a bus
/// round trip.
///
/// Nothing here fails. Being refused is the ordinary state of a machine that has
/// Say which backend livemix means to run, and which one actually is.
///
/// **Two values rather than one, because their disagreeing is the whole report.**
/// Wanted with nothing running is a setting waiting on something outside livemix;
/// the pair is what lets a client say so instead of drawing an absence.
fn publish_backend(
    client: &SharedClient,
    wanted: Option<api::AudioBackendKind>,
    running: Option<api::AudioBackendKind>,
) {
    client.shared().update_graph_clock(|clock| {
        clock.backend_wanted = wanted;
        clock.backend = running;
    });
}

/// Which backend livemix should be running.
///
/// **Stored overrules launched, and neither is corrected for what this build can
/// actually do.** A row naming a backend this machine cannot run right now is
/// still the answer somebody gave, and it becomes runnable again the moment the
/// daemon is back — so it is reported and left standing rather than replaced.
/// See `AudioBackend::new`, which is where naming an impossible one is refused.
fn wanted_backend(
    client: &SharedClient,
    default: Option<api::AudioBackendKind>,
) -> api::AudioBackendKind {
    client
        .shared()
        .graph_config()
        .backend
        .or(default)
        .unwrap_or_else(preferred_audio_backend)
}

/// not been set up for realtime audio, and a mixer that would not start over it
/// would be useless on most desks, so it is said once, in a log line, and
/// reported to every browser through the same [`api::Realtime`] the settings page
/// draws.
async fn sync_realtime(
    thread: realtime::Thread,
    client: &SharedClient,
    default: bool,
    applied: &mut Option<bool>,
) {
    let wanted = client.shared().graph_config().realtime.unwrap_or(default);

    if *applied == Some(wanted) {
        return;
    }

    *applied = Some(wanted);

    // **Where the audio thread arranges its own, this publishes the question and
    // not the answer.** MMCSS registers whoever calls it, so it cannot be done to
    // a thread from here — and `SetThreadPriority` on a thread MMCSS is already
    // managing overrides the band it assigned, which is a way to hold the whole
    // registration and get less out of it than it was worth. So the resolving
    // stays here, because only this side knows how the process was launched, and
    // the doing is the backend's. It answers `clock.realtime` itself.
    if realtime::SELF_MANAGED {
        client.shared().update_graph_clock(|clock| {
            clock.realtime_wanted = wanted;
        });

        return;
    }

    let granted = if wanted {
        realtime::promote(thread).await
    } else {
        if let Err(error) = realtime::demote(thread) {
            tracing::warn!("Failed to return {AUDIO_THREAD} to ordinary priority: {error}");
        }

        realtime::Granted::Normal
    };

    // An exhaustive match rather than a `From`, so that a route added to the
    // `realtime` crate has to be given a name on the wire before this compiles.
    // The two are deliberately separate types: one is how a platform grants
    // priority, the other is what a browser draws.
    let report = match granted {
        realtime::Granted::Normal => {
            tracing::info!("{AUDIO_THREAD} is running at ordinary priority");
            api::Realtime::Normal
        }
        realtime::Granted::Direct => {
            tracing::info!("{AUDIO_THREAD} is running at realtime priority");
            api::Realtime::Direct
        }
        realtime::Granted::Rtkit => {
            tracing::info!("{AUDIO_THREAD} is running at realtime priority, granted by rtkit");
            api::Realtime::Rtkit
        }
        realtime::Granted::Denied => {
            tracing::warn!(
                "{AUDIO_THREAD} could not be given realtime priority and is running at ordinary \
                 priority; cycles may be late under load. Run with RUST_LOG=debug to see what \
                 refused it"
            );
            api::Realtime::Denied
        }
        // Not reachable from here: it is what a thread that arranges its own
        // scheduling reports, and that path returned above. Named rather than
        // caught by a wildcard so the exhaustiveness above goes on being the
        // thing that makes a new route say its name on the wire.
        realtime::Granted::ProAudio => api::Realtime::ProAudio,
    };

    client.shared().update_graph_clock(|clock| {
        clock.realtime_wanted = wanted;
        clock.realtime = report;
    });
}

/// What the tray is told, read from the same cells the web UI's DSP dialog is
/// served from, so that the two never disagree about how a load should be read.
///
/// That extends to the glitch counters: `get_timings` hands them out relative to
/// the last clear, so pressing "reset counters" in a browser empties the tray's
/// count too. A tray still warning about faults the user has already read and
/// dismissed is one that has to be ignored in order to be used.
///
/// They are summed rather than listed, though: a tray answers whether anything
/// has gone wrong, and opening it answers what.
fn systray_status(client: &SharedClient) -> systray::Status {
    let shared = client.shared();
    let timings = shared.get_timings();

    // The buffer size the graph is running is worth reporting whether or not a
    // cycle has been timed against it yet, so it is built first and the load
    // from it: a load is a reading *about* this graph and cannot outlive one.
    let graph = systray::Graph::new(shared.graph_quantum(), shared.graph_rate());

    systray::Status {
        load: graph.and_then(|graph| systray::Load::new(graph, timings.count, timings.max)),
        graph,
        glitches: timings.health.total(),
    }
}

/// The tray's next command, or a future that never resolves where there is no
/// tray.
///
/// A `select!` arm has to be a future either way, and `if systray.is_some()`
/// only guards arms whose future can be *built* regardless. `pending()` is the
/// honest reading of "this can never happen here", and it costs the loop
/// nothing: a future that never wakes is never polled again.
///
/// **A closed channel becomes `pending()` too, and that is not tidiness.** A
/// tray that could not start drops its sender, so `command` would answer `None`
/// at once — and the loop re-enters this `select!` every turn, so an arm that
/// resolves immediately for ever is a spin at whatever rate the runtime can
/// manage. Which is precisely the case a headless machine is in.
async fn maybe_command(systray: Option<&systray::Handle>) -> systray::Command {
    let Some(systray) = systray else {
        return std::future::pending().await;
    };

    match systray.command().await {
        Some(command) => command,
        None => std::future::pending().await,
    }
}

/// The strips the desktop is offered as volume controls.
///
/// Read whole on the tray's own tick rather than announced on a change, for the
/// reason the status above is: a panel is not a mixing controller, what it wants is
/// where the slider is *now*, and a fader being dragged in a browser moves
/// faster than a panel can be told.
///
/// **The gain becomes a slider position here and nowhere else**
/// (`api::fader::gain_to_slider`), which is what keeps a panel and a strip from
/// showing the same channel in two places: the taper is livemix's, so the
/// conversion is livemix's too.
fn systray_controls(client: &SharedClient) -> Vec<systray::Control> {
    client
        .shared()
        .desktop_controls()
        .into_iter()
        .map(|c| systray::Control {
            id: c.target.to_string(),
            name: c.name,
            volume: api::fader::gain_to_slider(c.state.gain),
            mute: c.state.mute,
            solo: c.state.solo,
        })
        .collect()
}

/// Act on what the desktop asked of a control.
///
/// Every one of the three goes through `update_state`, which is the request a
/// fader on the controller moves through: a panel is one more client, so a slider
/// dragged in it takes exactly the path a slider dragged in a browser does —
/// including the coalescing that keeps a drag to one database write and one
/// re-broadcast per burst.
///
/// The re-broadcast that follows is attributed to *this* client, which is not a
/// browser, so every browser hears it — which is what has to happen: the press
/// was made in the panel and nothing on any screen knows about it yet.
///
/// A name the mixer no longer knows is dropped. It is not a caller doing
/// anything wrong — it is a panel a moment behind a strip that has just been
/// removed — and the next tick puts the panel right.
fn systray_command(client: &SharedClient, command: systray::Command) {
    let Ok(target) = command.id().parse::<api::DesktopTarget>() else {
        tracing::debug!("Tray named a strip that does not parse: {command:?}");
        return;
    };

    client
        .shared()
        .update_state(target.control_target(), |state| match command {
            systray::Command::SetVolume { volume, .. } => {
                state.gain = api::fader::slider_to_gain(volume);
            }
            systray::Command::SetMute { mute, .. } => state.mute = mute,
            systray::Command::SetSolo { solo, .. } => state.solo = solo,
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A daemon restart must not take the mixer with it, and a machine with no
    /// daemon at all must not be tried forever.**
    ///
    /// Both halves are this one policy, which is why it is worth a test on its
    /// own: the half that survives a `systemctl restart pipewire` is the same
    /// code as the half that stops a headless box from logging a failed
    /// connection every second until somebody notices.
    /// Put the running backend's start back by `ran_for`, which is the one thing
    /// these tests cannot wait for.
    ///
    /// Reaching into the field rather than pausing tokio's clock, so this needs
    /// no runtime and no `test-util`: what is being tested is the policy, and how
    /// long a backend lasted is an input to it like any other.
    fn ran_for(restarts: &mut AudioRestart, ran_for: Duration) {
        restarts.since = time::Instant::now() - ran_for;
    }

    #[test]
    fn a_backend_is_tried_again_a_bounded_number_of_times() {
        let mut restarts = AudioRestart::new();

        // The wait doubles, and stops doubling.
        assert_eq!(restarts.next(), Some(AudioRestart::FIRST));
        assert_eq!(restarts.next(), Some(AudioRestart::FIRST * 2));
        assert_eq!(restarts.next(), Some(AudioRestart::FIRST * 4));

        // And there is an end to it. Whatever is left, taking it leaves nothing.
        while restarts.next().is_some() {}

        assert_eq!(
            restarts.next(),
            None,
            "a backend that never comes up is tried a bounded number of times"
        );
    }

    /// **A backend that ran is not the same incident as one that never came up.**
    ///
    /// Read off how long it lasted rather than reported, because the two are
    /// indistinguishable from the outside: both are a thread coming back with an
    /// error. A mixer that ran for an hour and then lost its daemon has to get
    /// the whole allowance again, or a long-lived process would spend it a
    /// failure at a time over a week and then refuse to come back at all.
    #[test]
    fn a_backend_that_worked_gets_the_whole_allowance_again() {
        let mut restarts = AudioRestart::new();

        assert_eq!(restarts.next(), Some(AudioRestart::FIRST));
        assert_eq!(restarts.next(), Some(AudioRestart::FIRST * 2));

        // One that came up and ran.
        ran_for(&mut restarts, AudioRestart::SETTLED);

        assert_eq!(
            restarts.next(),
            Some(AudioRestart::FIRST),
            "a backend that settled starts the count over"
        );

        // And one that did not, which does not.
        ran_for(&mut restarts, AudioRestart::SETTLED / 2);

        assert_eq!(
            restarts.next(),
            Some(AudioRestart::FIRST * 2),
            "a backend that fell over immediately carries on where it left off"
        );
    }
}

/// A task that is stopped when the run that started it ends.
///
/// Livemix exits by returning from `run`, and a socket that is still trying to
/// reconnect at that point is a process that does not exit. Held rather than
/// awaited, because there is nothing to wait for: what these tasks do is
/// entirely for the benefit of a mixer that is still running.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}
