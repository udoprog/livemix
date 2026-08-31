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
const FLUSH_INTERVAL: Duration = Duration::from_secs(1);

/// What the audio thread is called.
const AUDIO_THREAD: &str = "audio-backend";

/// How long the audio thread gets to notice that it has been asked to stop.
const AUDIO_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// **A daemon going away is not livemix going away.**
struct AudioRestart {
    delay: Duration,
    left: u32,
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
    fn asked_for(&mut self) {
        self.delay = Self::FIRST;
        self.left = Self::ATTEMPTS;
        self.since = time::Instant::now();
    }

    /// Answer how long to wait before trying again, or `None` once there is no
    /// trying left.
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
async fn audio_finished(has_finished: oneshot::Receiver<Result<()>>) -> Result<()> {
    has_finished.await.context("audio thread panicked")?
}

/// How a run of the mixer ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Quit,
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
    pub(crate) async fn asked(&self) -> Exit {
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
    db: Db,
    listener: TcpListener,
    without_audio: bool,
    device_health: Vec<api::DeviceHealth>,
    graph: (Vec<api::GraphNode>, Vec<api::GraphPort>),
    midi: Vec<(api::PortId, Vec<u8>)>,
    controllers: Vec<(api::ControllerId, api::Controller)>,
    midi_mappings: Vec<(api::MidiBindingId, api::MidiMapping)>,
    midi_live: Option<tokio::sync::mpsc::Receiver<(api::PortId, Vec<u8>)>>,
    realtime: bool,
    audio_backend: Option<api::AudioBackendKind>,
    systray: Option<systray::Handle>,
    autostart: Option<Arc<autostart::Autostart>>,
    launched: Option<api::Bind>,
    satellite: bool,
    serve_dir: Option<PathBuf>,
    tracks_dir: Option<PathBuf>,
    storage: Option<Arc<dyn crate::Storage>>,
    shutdown: F,
}

impl Application {
    /// Construct a new application listening to the given socket, keeping its
    /// configuration in `db`.
    ///
    /// **A test must not call this.** A run built here keeps its takes wherever
    /// the setting and the platform resolve to, which on a developer's machine
    /// is their own tracks directory, and the startup pass sets aside
    /// everything in it that the run's database does not name. Tests start a
    /// livemix through [`crate::testing::application`] instead.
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
    #[inline]
    pub fn with_launched_bind(mut self, bind: Option<api::Bind>) -> Self {
        self.launched = bind;
        self
    }

    /// Whether this process started as a satellite.
    #[inline]
    pub fn with_satellite(mut self, satellite: bool) -> Self {
        self.satellite = satellite;
        self
    }

    /// Allow clients to install livemix so that it starts with the session.
    #[inline]
    pub fn with_autostart(mut self, autostart: autostart::Autostart) -> Self {
        self.autostart = Some(Arc::new(autostart));
        self
    }

    /// Serve the frontend out of a directory rather than out of the binary.
    #[inline]
    pub fn with_serve_dir(mut self, dir: impl AsRef<Path>) -> Self {
        self.serve_dir = Some(dir.as_ref().to_owned());
        self
    }

    /// Write takes here rather than wherever the setting and the platform
    /// resolve to. Not public: reaching this is what [`crate::testing`] is for,
    /// so that a suite cannot half-isolate itself.
    #[inline]
    pub(crate) fn with_tracks_dir(mut self, dir: impl AsRef<Path>) -> Self {
        self.tracks_dir = Some(dir.as_ref().to_owned());
        self
    }

    /// Keep takes somewhere other than the filesystem. Not public, for the
    /// reason [`Application::with_tracks_dir`] is not.
    #[inline]
    pub(crate) fn with_storage(mut self, storage: impl crate::Storage) -> Self {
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
    #[inline]
    pub fn with_device_health(mut self, devices: Vec<api::DeviceHealth>) -> Self {
        self.device_health = devices;
        self
    }

    /// Say what the backend would have found in the graph, for a run that has
    /// no backend.
    #[inline]
    pub fn with_graph(mut self, nodes: Vec<api::GraphNode>, ports: Vec<api::GraphPort>) -> Self {
        self.graph = (nodes, ports);
        self
    }

    /// Say what the desk's controllers have sent, for a run that has no
    /// controllers.
    #[inline]
    pub fn with_midi(mut self, messages: Vec<(api::PortId, Vec<u8>)>) -> Self {
        self.midi = messages;
        self
    }

    /// Say what has been learned, for a run that cannot learn anything.
    pub fn with_midi_mappings(
        mut self,
        mappings: Vec<(api::MidiBindingId, api::MidiMapping)>,
    ) -> Self {
        self.midi_mappings = mappings;
        self
    }

    /// The controllers this desk answers to, written before anything
    /// arrives.
    pub fn with_controllers(
        mut self,
        controllers: Vec<(api::ControllerId, api::Controller)>,
    ) -> Self {
        self.controllers = controllers;
        self
    }

    /// Take MIDI messages while livemix is running, rather than only at the
    /// start of it.
    pub fn with_live_midi(
        mut self,
        rx: tokio::sync::mpsc::Receiver<(api::PortId, Vec<u8>)>,
    ) -> Self {
        self.midi_live = Some(rx);
        self
    }

    /// Run the audio thread at ordinary priority rather than asking to preempt
    /// the rest of the machine.
    #[inline]
    pub fn without_realtime(mut self) -> Self {
        self.realtime = false;
        self
    }

    /// Run on a named audio backend rather than whichever this build prefers.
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

        // The timing history from the last run, if there is one: a diagnostic that
        // started empty every launch would be blind to a graph that stumbles once
        // every twenty minutes. Every failure is logged and stepped over — the
        // format is positional, so an older build's bytes will not decode.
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

            // What has been learned, as the rows a learned mapping is written as; see
            // `Application::with_midi_mappings`. Before the traffic, so a seeded
            // message meets a seeded mapping, and before the mappings, since a
            // mapping names a controller.
            for (id, held) in &self.controllers {
                // The ports first, under the identifiers the row names: a controller
                // owns its ports, so the reconcile pass would otherwise read the row
                // as missing its ears and draw two more.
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

            // And the ports every controller owns, which is the desk's to make: a
            // seeded controller names ports this run has not drawn, and a loaded one
            // names ports a previous run drew. Here rather than only on a write,
            // since a desk that has just started has had none.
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
                        // **What this costs is named, because it is not only
                        // undo.** A removed take is named by the undo step that
                        // could restore it and by nothing else, so a history
                        // that will not decode takes the only name some audio
                        // has -- and the startup pass runs immediately after,
                        // which is what turns "no undo" into "a file nothing
                        // refers to". `Snippet` is musli-encoded, so any change
                        // to its shape between builds does this.
                        tracing::error!(
                            "Discarding unreadable edit history: {error}. \
                             Edits made before this start cannot be undone, and \
                             any take that only the history named is now \
                             unreferenced -- the startup pass will set its audio \
                             aside rather than delete it; see the removed takes."
                        );
                    }
                },
                Ok(None) => {}
                Err(error) => tracing::warn!("Failed to read cached edit history: {error}"),
            }
        }

        // Where takes are written: the stored setting, or whatever data directory
        // this platform hands out. Resolved here because only the server can ask the
        // platform, and once rather than per take, since moving it mid-recording
        // would split a take across two directories.
        {
            // **Told apart from having no setting at all**, which the `Option`
            // this used to collapse into could not say. `TracksConfig::decode`
            // answers `None` both for a row that is not there and for one this
            // build cannot read, and taking the default for the second silently
            // moves where takes are *written* -- so a desk with a directory set
            // starts recording somewhere else and every take looks lost without
            // a file having been touched.
            //
            // The setting still falls back, because refusing to start is worse
            // than recording in the ordinary place. What changes is that it says
            // so, loudly, which is the difference between a fault and a mystery.
            let tracks_config = {
                let shared = shared.shared();
                let config = shared.config();
                let config = config.lock();

                match config.get(&api::TracksConfig::KEY) {
                    Some(value) => api::TracksConfig::decode(value).unwrap_or_else(|| {
                        tracing::error!(
                            "The stored tracks settings are not a version this build reads. \
                             Falling back to the defaults, which means recording into the \
                             platform's own directory rather than any that was set -- takes \
                             written before this are where they always were, and are not lost."
                        );

                        api::TracksConfig::default()
                    }),
                    None => api::TracksConfig::default(),
                }
            };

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

        // Asked here rather than on the audio thread, where a device is made: the
        // answer is a `stat`, and a device names an icon only when one is actually
        // installed; see `install::installed_icon`. Once per launch, so `--install`
        // takes effect on the next one.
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

                // A thread of its own rather than a blocking task: the pool lends its
                // threads out and reuses them, so a priority raised on a borrowed one
                // outlives the borrow. Owning the thread also makes the deadline
                // below the only wait there is.
                thread::Builder::new()
                    .name(AUDIO_THREAD.to_owned())
                    .spawn({
                        let audio_shutdown = audio_shutdown.clone();
                        let audio_notify = audio_notify.clone();
                        let audio_client = audio_client.clone();
                        let engine = engine.clone();
                        let icon = icon.clone();

                        move || {
                            // Before anything else this thread does: only a thread can
                            // name itself to a scheduler, and everything below waits
                            // on PipeWire.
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

        // After the client that writes it down: a setting is announced to every
        // client that exists when it is written, so a key generated before that one
        // was made would never be persisted. Still before anything can arrive, since
        // it is what somebody pastes into the other machine. Written once; see
        // `SharedState::ensure_peer_key`.
        if shared.shared().ensure_peer_key() {
            tracing::info!("Generated a key for peers to join with");
        }

        // The socket datagrams arrive on, kept in step with the setting it is opened
        // from. After the key exists, since what feeds it is authorised over
        // `/peer`, and before the links, or one would negotiate the fast path
        // against a socket that is not up. Aborted with the run.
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

        // A client of its own, having its own queue to drain: a consumer sharing this
        // loop's would take events out from under the database. See `SharedClient`.
        // Aborted with the run, or a reconnecting link holds the process open.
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
        //
        // Nothing is deleted; see `tracks::retired`. A pass here that collects
        // a whole directory at once is the desk having come up naming nothing,
        // which is a fault rather than a tidy-up, and the takes are kept so
        // that it can be told apart from one afterwards.
        if let Err(error) = tracks.reap(api::RetiredPass::Startup).await {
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

                    // Noted after the write, so one that took its time pushes the next
                    // deadline out rather than eating into it.
                    // `Notify::notify_one` holds a permit, so a wake-up that landed
                    // mid-write is not lost.
                    last_write = Some(time::Instant::now());
                }
                // Only the tick is selected on; the work is awaited in the body.
                // `Store::work` carries the lanes out to a blocking thread and back,
                // so a future dropped because another arm won takes the open WAV
                // writer and the ring end with it, and a ring end is handed out once.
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
                    if !recording
                        && was_recording
                        && let Err(error) = tracks.reap(api::RetiredPass::AfterRecording).await
                    {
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
                // The backend going is not the mixer going: a daemon restart ends the
                // connection, and the desk is all still here, so another backend
                // starts after a wait; see [`AudioRestart`]. A clean return is treated
                // the same way, since it means somebody chose a different backend.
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

                    // Out of attempts is not out of livemix: a backend that will not
                    // start is usually a daemon that is not running, and a mixer that
                    // exited could not be there when it came back. The desk stays up
                    // with nothing under it, and the settings page is what asks again.
                    // A backend this build does not have is not worth the backoff at
                    // all, so it is said once.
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

        // **Whatever ended the loop, say so through `Stopping`.**
        //
        // Only one of the three arms above came through it, so anything waiting
        // on it was waiting on the client asking - and on every other path,
        // including the one every test takes, it was waiting for ever. That made
        // `Stopping` mean "a client asked" rather than what it is named for,
        // which is this run ending, and it left an open websocket with no way to
        // learn the desk was going; see `web::handler`.
        //
        // Idempotent: the arm that got here by being asked has already set it,
        // and `ask` keeps the first answer.
        stopping.ask(exit);

        if !audio.is_empty() {
            tracing::info!("Waiting for audio backend to finish");
            audio_shutdown.signal()?;

            match time::timeout(AUDIO_SHUTDOWN_TIMEOUT, audio.as_mut()).await {
                Ok(result) => result.context("waiting for audio backend to finish")?,
                // Not an error to return: the database flush below is worth more than
                // a backend that has stopped answering. This is the only report there
                // is, and it is enough — a thread of our own cannot hold the exit
                // open.
                Err(_) => tracing::error!(
                    "{AUDIO_THREAD} did not finish within {AUDIO_SHUTDOWN_TIMEOUT:?}, leaving it behind"
                ),
            }
        }

        // After the audio thread has stopped and before the database flush: the
        // thread has finished writing into the rings, and the rows saying how long
        // each take is are written by the flush. So a take running when the mixer
        // stopped is a complete file.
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

        // Before the process goes, and waited for: the tray task cancelled wherever
        // it happened to be leaves an icon whose window has gone, which the shell
        // goes on drawing until somebody hovers the notification area.
        if let Some(systray) = &systray {
            systray.stop().await;
        }

        tracing::info!("Shutting down");
        Ok(exit)
    }
}

/// Bring the audio thread's priority to what is being asked of it, and publish
/// what came of that.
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

    // This publishes the question and not the answer: MMCSS registers whoever calls
    // it, so it cannot be done to a thread from here, and `SetThreadPriority` on a
    // thread it manages overrides the band it assigned. Only this side knows how
    // the process was launched, so the resolving stays here and the doing is the
    // backend's.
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
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}
