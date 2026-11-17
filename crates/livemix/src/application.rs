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
use tokio::sync::Notify;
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

/// **Lets a test hold back one connection's own ports and buses**, so a
/// browser scenario can mount against a world that is otherwise fully stated
/// but bare of channels, and prove what happens once the slower sync that
/// fills them in actually lands -- the shape a reconnect over a slow link
/// has, and that nothing else can be made to wait for.
///
/// [`Self::arm`] holds back only the *next* connection this application
/// accepts; every connection before or after it is stated whole, same as
/// ever. A production run never arms this, so it costs nothing there beyond
/// the one always-`None` check at connect.
#[derive(Clone, Default)]
pub struct DeferrableChannels(Arc<parking_lot::Mutex<Option<Arc<Notify>>>>);

impl DeferrableChannels {
    /// Hold back the next connection's ports and buses until
    /// [`ArmedChannels::release`] asks for them.
    pub fn arm(&self) -> ArmedChannels {
        let notify = Arc::new(Notify::new());
        *self.0.lock() = Some(notify.clone());
        ArmedChannels(notify)
    }

    /// Take whatever the next connection was armed with, consuming it -- the
    /// connection after that one is not held back by the same arming.
    pub(crate) fn take(&self) -> Option<Arc<Notify>> {
        self.0.lock().take()
    }
}

/// **A way into a running desk's Library**, for a browser scenario to put
/// recordings in it the way Import would, named and filed. A production run
/// never uses it.
#[derive(Clone, Default)]
pub struct LibraryFixture(Arc<std::sync::OnceLock<Shared>>);

impl LibraryFixture {
    /// Store `bytes` as recording `id`, called `name` and filed under
    /// `folder`, started at `started` in epoch milliseconds. Refused until the
    /// desk has started, or for bytes that are not a take.
    pub fn add(
        &self,
        id: api::RecordingId,
        bytes: &[u8],
        name: &str,
        folder: &str,
        started: u64,
    ) -> anyhow::Result<()> {
        let shared = self.0.get().context("the desk has not started")?;
        let state = shared.shared();
        let imported = crate::tracks::import::store(&state.track_files(), id, bytes)?;
        state.add_library_recording(id, &imported, started);

        if !name.is_empty() {
            state.file_recording(id, folder, name);
        } else {
            let name = state.recording(id).context("the row")?.name;
            state.file_recording(id, folder, &name);
        }

        state.keep_library_folder(state.open_project_id(), folder);
        Ok(())
    }
}

/// **A way to say which devices a running desk's first output is linked
/// to**, as the audio backend would, for a browser scenario run without one.
/// A production run never uses it.
#[derive(Clone)]
pub struct LatencyFixture(Arc<std::sync::OnceLock<Shared>>);

impl LatencyFixture {
    /// Report the output with the lowest order as linked to `devices`, each a
    /// node name and a description. Refused until the desk has started, or
    /// while it has no output.
    pub fn link(&self, devices: &[(&str, &str)]) -> anyhow::Result<()> {
        let shared = self.0.get().context("the desk has not started")?;
        let state = shared.shared();
        let port = state
            .ports()
            .lock()
            .iter()
            .filter(|(_, port)| port.direction == api::Direction::Output)
            .min_by_key(|(_, port)| port.order)
            .map(|(id, _)| *id)
            .context("the desk has no output")?;
        let devices = devices
            .iter()
            .map(|&(name, description)| api::LatencyDevice {
                name: name.to_owned(),
                description: description.to_owned(),
                latency: None,
            })
            .collect();
        state.set_port_latency(vec![api::PortLatency {
            automatic_delay_ms: 0.0,
            automatic_delay_available: false,
            devices,
            port_id: port,
            device: None,
            reported: false,
            stated: None,
        }]);
        Ok(())
    }
}

/// **A way to say what a running desk's rules match is also linked to**, as
/// the audio backend would, for a browser scenario run without one. A
/// production run never uses it.
#[derive(Clone)]
pub struct GraphLinkFixture(Arc<std::sync::OnceLock<Shared>>);

impl GraphLinkFixture {
    /// Report every rule on the desk as matching the graph node `node`, which
    /// is also linked to the node `elsewhere`. Refused until the desk has
    /// started.
    pub fn also_linked(
        &self,
        node: u32,
        elsewhere: u32,
        unmoved: Option<api::Unmoved>,
    ) -> anyhow::Result<()> {
        let shared = self.0.get().context("the desk has not started")?;
        let state = shared.shared();
        let links = state
            .graph_links()
            .lock()
            .keys()
            .copied()
            .collect::<Vec<_>>();

        for link in links {
            state.set_graph_link_also_linked(
                link,
                vec![api::AlsoLinked {
                    node: api::GlobalId::new(node),
                    elsewhere: vec![api::Elsewhere::Node {
                        node: api::GlobalId::new(elsewhere),
                    }],
                    unmoved,
                }],
            );
        }

        Ok(())
    }
}

/// One connection's held-back ports and buses, until this is asked to let
/// them go.
#[derive(Clone)]
pub struct ArmedChannels(Arc<Notify>);

impl ArmedChannels {
    /// Let the connection's ports and buses land now, exactly as if they had
    /// only just been told to the client for the first time.
    pub fn release(&self) {
        self.0.notify_one();
    }
}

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
    internal_audio: bool,
    device_health: Vec<api::DeviceHealth>,
    graph: (Vec<api::GraphNode>, Vec<api::GraphPort>),
    midi: Vec<(api::PortId, Vec<u8>)>,
    controllers: Vec<(api::ControllerId, api::Controller)>,
    controller_ports: Vec<(api::PortId, api::Direction, api::ControllerId)>,
    midi_mappings: Vec<(api::MidiBindingId, api::MidiMapping)>,
    midi_live: Option<tokio::sync::mpsc::Receiver<(api::PortId, Vec<u8>)>>,
    realtime: bool,
    audio_backend: Option<api::AudioBackendKind>,
    unlinked: bool,
    systray: Option<systray::Handle>,
    autostart: Option<Arc<autostart::Autostart>>,
    launched: Option<api::Bind>,
    listen_override: bool,
    pinned_ports: bool,
    satellite: bool,
    interfaces: Option<Vec<system::Interface>>,
    serve_dir: Option<PathBuf>,
    tracks_dir: Option<PathBuf>,
    tracks_override: Option<PathBuf>,
    data_override: Option<PathBuf>,
    peaks_dir: Option<PathBuf>,
    peaks_override: Option<PathBuf>,
    storage: Arc<dyn crate::Storage>,
    logging: Arc<dyn logging::Log>,
    deferrable_channels: DeferrableChannels,
    library_fixture: LibraryFixture,
    protocol_version: Option<u32>,
    protocol_probe: bool,
    handle_ctrl_c: bool,
    shutdown: F,
}

impl Application {
    /// Construct a new application listening to the given socket, keeping its
    /// configuration in `db` and its takes in `storage`. The storage is
    /// required: there is no default, so no service can exist without an
    /// explicit answer to where takes are kept.
    #[inline]
    pub fn new(listener: TcpListener, db: Db, storage: impl crate::Storage) -> Self {
        Self {
            db,
            listener,
            realtime: true,
            without_audio: false,
            internal_audio: false,
            device_health: Vec::new(),
            graph: (Vec::new(), Vec::new()),
            midi: Vec::new(),
            controllers: Vec::new(),
            controller_ports: Vec::new(),
            midi_mappings: Vec::new(),
            midi_live: None,
            audio_backend: None,
            unlinked: false,
            systray: None,
            autostart: None,
            launched: None,
            listen_override: false,
            pinned_ports: false,
            satellite: false,
            interfaces: None,
            serve_dir: None,
            tracks_dir: None,
            tracks_override: None,
            data_override: None,
            peaks_dir: None,
            peaks_override: None,
            storage: Arc::new(storage),
            logging: logging::tracing(crate::log_directory()),
            deferrable_channels: DeferrableChannels::default(),
            library_fixture: LibraryFixture::default(),
            protocol_version: Some(api::PROTOCOL_VERSION),
            protocol_probe: false,
            handle_ctrl_c: true,
            shutdown: std::future::pending(),
        }
    }

    /// Supply the log source this application exposes to its clients.
    pub fn with_logging(mut self, logging: Arc<dyn logging::Log>) -> Self {
        self.logging = logging;
        self
    }

    /// Hold back the *next* connection's own ports and buses, for a browser
    /// scenario to have mount against an otherwise-fully-stated world with no
    /// channels in it, and prove what happens once
    /// [`ArmedChannels::release`] lets the slower sync that fills them in
    /// land. See [`DeferrableChannels`].
    #[inline]
    pub fn deferrable_channels(&self) -> DeferrableChannels {
        self.deferrable_channels.clone()
    }

    /// Put recordings into this desk's Library once it runs. See
    /// [`LibraryFixture`].
    #[inline]
    pub fn library_fixture(&self) -> LibraryFixture {
        self.library_fixture.clone()
    }

    /// Link latency devices to this desk once it runs. See [`LatencyFixture`].
    #[inline]
    pub fn latency_fixture(&self) -> LatencyFixture {
        LatencyFixture(self.library_fixture.0.clone())
    }

    /// Say what this desk's rules match is also linked to once it runs. See
    /// [`GraphLinkFixture`].
    #[inline]
    pub fn graph_link_fixture(&self) -> GraphLinkFixture {
        GraphLinkFixture(self.library_fixture.0.clone())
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

    /// Whether the command line fixed the address, so the stored one is not
    /// followed.
    #[inline]
    pub fn with_listen_override(mut self, listen_override: bool) -> Self {
        self.listen_override = listen_override;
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

    /// Choose the protocol version a test server states in its handshake,
    /// `None` for none.
    #[inline]
    pub(crate) fn with_protocol_version(mut self, version: Option<u32>) -> Self {
        self.protocol_version = version;
        self
    }

    #[inline]
    pub(crate) fn with_protocol_probe(mut self) -> Self {
        self.protocol_probe = true;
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

    /// Read and write takes here whatever the setting says, and show the
    /// setting as locked.
    #[inline]
    pub fn with_tracks_override(mut self, dir: impl AsRef<Path>) -> Self {
        self.tracks_override = Some(dir.as_ref().to_owned());
        self
    }

    /// Keep waveforms under this directory instead of the platform's data
    /// directory. Takes are not moved, since where they go is a setting of its
    /// own; nor are logs, since sharing them with another desk would rotate its
    /// log out from under it.
    #[inline]
    pub fn with_data_override(mut self, dir: impl AsRef<Path>) -> Self {
        self.data_override = Some(dir.as_ref().to_owned());
        self
    }

    /// Keep waveforms here when the setting names no folder, the way
    /// `--data` does. Not public, for the same reason as
    /// [`Self::with_tracks_dir`].
    pub(crate) fn with_peaks_dir(mut self, dir: impl AsRef<Path>) -> Self {
        self.peaks_dir = Some(dir.as_ref().to_owned());
        self
    }

    /// Keep waveforms here whatever the setting says, and show the setting as
    /// locked.
    #[inline]
    pub fn with_peaks_override(mut self, dir: impl AsRef<Path>) -> Self {
        self.peaks_override = Some(dir.as_ref().to_owned());
        self
    }

    /// Disable audio processing.
    #[inline]
    pub fn without_audio(mut self) -> Self {
        self.without_audio = true;
        self.internal_audio = false;
        self
    }

    /// Run the real internal mixer without opening a platform audio device.
    /// Unlike `without_audio`, this advances processing, meters and transport.
    /// Stored settings cannot select a hardware backend in this mode.
    #[inline]
    pub fn with_internal_audio(mut self) -> Self {
        self.without_audio = false;
        self.internal_audio = true;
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

    /// The controllers this desk answers to, written before anything arrives.
    pub fn with_controllers(
        mut self,
        controllers: Vec<(api::ControllerId, api::Controller)>,
    ) -> Self {
        self.controllers = controllers;
        self
    }

    /// **The ports those controllers are reached through**, said separately
    /// because a controller does not name its ports: a port names the
    /// controllers that read it. A desk's own ports come back from the database
    /// already saying so, so only a controller handed in from outside - which is
    /// to say a test - needs its ports made for it here.
    pub fn with_controller_ports(
        mut self,
        ports: Vec<(api::PortId, api::Direction, api::ControllerId)>,
    ) -> Self {
        self.controller_ports = ports;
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
    /// Leave every link to a device or program outside livemix alone.
    #[inline]
    pub fn without_links(mut self) -> Self {
        self.unlinked = true;
        self
    }

    /// Let a hosting test runner own Ctrl-C and finish active scenarios before
    /// asking their desks to shut down through the supplied shutdown future.
    pub(crate) fn without_ctrl_c(mut self) -> Self {
        self.handle_ctrl_c = false;
        self
    }

    /// Keep a test desk off the machine's real ports: a stored server address
    /// is saved but never moved to, and datagrams are taken on a port the
    /// system picks rather than the stored one.
    pub(crate) fn with_pinned_ports(mut self) -> Self {
        self.pinned_ports = true;
        self
    }

    /// Offer these addresses in place of the machine's own interfaces, so a
    /// test desk draws the same address menu on every host.
    pub(crate) fn with_interfaces(mut self, interfaces: Vec<system::Interface>) -> Self {
        self.interfaces = Some(interfaces);
        self
    }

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
            internal_audio: self.internal_audio,
            device_health: self.device_health,
            graph: self.graph,
            midi: self.midi,
            controllers: self.controllers,
            controller_ports: self.controller_ports,
            midi_mappings: self.midi_mappings,
            midi_live: self.midi_live,
            realtime: self.realtime,
            audio_backend: self.audio_backend,
            unlinked: self.unlinked,
            systray: self.systray,
            autostart: self.autostart,
            launched: self.launched,
            listen_override: self.listen_override,
            pinned_ports: self.pinned_ports,
            satellite: self.satellite,
            interfaces: self.interfaces,
            serve_dir: self.serve_dir,
            tracks_dir: self.tracks_dir,
            tracks_override: self.tracks_override,
            data_override: self.data_override,
            peaks_dir: self.peaks_dir,
            peaks_override: self.peaks_override,
            storage: self.storage,
            logging: self.logging,
            deferrable_channels: self.deferrable_channels,
            library_fixture: self.library_fixture,
            protocol_version: self.protocol_version,
            protocol_probe: self.protocol_probe,
            handle_ctrl_c: self.handle_ctrl_c,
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

        let peaks_directory = self
            .peaks_dir
            .clone()
            .or_else(|| Some(self.data_override.as_ref()?.join("peaks")))
            .or_else(crate::tracks::default_peaks_directory)
            .unwrap_or_default();
        let shared = Shared::from_config_with_logging(
            &config,
            self.storage.clone(),
            peaks_directory,
            self.logging.clone(),
        )
        .context("setting up shared state from config")?;

        if let Some(directory) = self.peaks_override.clone() {
            shared.shared().pin_peaks(directory);
        }

        tracing::info!(
            "Keeping waveforms in {}",
            shared.shared().peaks_directory().display()
        );

        shared.set_db(db.clone());
        _ = self.library_fixture.0.set(shared.clone());

        drop(config);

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

            if !self.device_health.is_empty() {
                shared
                    .shared()
                    .set_device_health(self.device_health.clone());
            }

            {
                let (nodes, ports) = &self.graph;

                for node in nodes {
                    shared.shared().upsert_graph_node(node.clone());
                }

                for port in ports {
                    shared.shared().upsert_graph_port(port.clone());
                }
            }

            for (id, held) in &self.controllers {
                if let Some(payload) = held.encode() {
                    shared
                        .shared()
                        .set_config(api::Controller::key(*id), payload);
                }
            }

            for &(port, direction, controller) in &self.controller_ports {
                shared
                    .shared()
                    .add_controller_port(port, direction, controller);
            }

            shared.shared().reconcile_controller_ports();

            for (id, mapping) in &self.midi_mappings {
                if let Some(payload) = mapping.encode() {
                    shared
                        .shared()
                        .set_config(api::MidiMapping::key(*id), payload);
                }
            }

            if let Some(mut rx) = self.midi_live.take() {
                let shared = shared.clone();

                tokio::spawn(async move {
                    while let Some((port, data)) = rx.recv().await {
                        shared.shared().on_midi_message(port, &data);
                    }
                });
            }

            for (port, data) in &self.midi {
                shared.shared().on_midi_message(*port, data);
            }

            match db.load_cache(api::ConfigField::History).await {
                Ok(Some(bytes)) => match shared.shared().restore_history_blob(&bytes) {
                    Ok(()) => {}
                    Err(error) => {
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

        {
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

            if self.tracks_override.is_some() {
                shared.shared().pin_tracks();
            }

            let resolved = self
                .tracks_override
                .clone()
                .or_else(|| self.tracks_dir.clone())
                .or_else(|| crate::tracks::store::resolve_directory(&tracks_config));

            match resolved {
                Some(directory) => {
                    tracing::info!("Recording into {}", directory.display());
                    shared.shared().set_tracks_directory(directory);
                }
                None => {
                    tracing::warn!("No data directory; recording is unavailable");
                }
            }
        }

        let stopping = Stopping::new();

        let engine = Arc::new(crate::network::Engine::default());

        let (offer, offered) = tokio::sync::watch::channel(None);

        let mut serve = pin!(crate::web::serve(
            shared.clone(),
            engine.clone(),
            offered.clone(),
            autostart,
            crate::web::Launched {
                bind: self.launched,
                overridden: self.listen_override,
                pinned: self.pinned_ports,
                satellite: self.satellite,
                interfaces: self.interfaces,
            },
            stopping.clone(),
            self.serve_dir,
            self.listener,
            self.deferrable_channels,
            self.protocol_version,
            self.protocol_probe,
        ));

        let audio_notify = Arc::new(Wake::new()?);

        let audio_shutdown = Arc::new(Wake::new()?);
        let audio_client = shared.wake_client(audio_notify.clone());

        let mut audio = pin!(Fuse::empty());

        let mut audio_thread = None;
        let mut realtime_applied = None;

        let mut running_backend = None;

        let realtime_default = self.realtime;

        let backend_default = self.audio_backend;
        let unlinked = self.unlinked;

        let without_audio = self.without_audio;
        let internal_audio = self.internal_audio;

        let identity = crate::audio::Identity::resolve();

        let mut restarts = AudioRestart::new();
        let mut restart = pin!(Fuse::<time::Sleep>::empty());

        let start_audio = {
            let audio_shutdown = audio_shutdown.clone();
            let audio_notify = audio_notify.clone();
            let audio_client = audio_client.clone();
            let engine = engine.clone();
            let identity = identity.clone();

            move |kind: api::AudioBackendKind| -> Result<(
                oneshot::Receiver<realtime::Thread>,
                oneshot::Receiver<Result<()>>,
            )> {
                let (started, has_started) = oneshot::channel();
                let (finished, has_finished) = oneshot::channel();

                crate::plugins::start_retiring();

                thread::Builder::new()
                    .name(AUDIO_THREAD.to_owned())
                    .spawn({
                        let audio_shutdown = audio_shutdown.clone();
                        let audio_notify = audio_notify.clone();
                        let audio_client = audio_client.clone();
                        let engine = engine.clone();
                        let identity = identity.clone();

                        move || {
                            let _ = started.send(realtime::Thread::current());

                            let result = (|| -> Result<()> {
                                let mut audio_backend = AudioBackend::new(
                                    Some(kind),
                                    &audio_shutdown,
                                    &audio_notify,
                                    &audio_client,
                                    engine,
                                    identity,
                                    unlinked,
                                )?;

                                audio_backend.run()
                            })();

                            let _ = finished.send(result);
                        }
                    })
                    .context("spawning the audio thread")?;

                Ok((has_started, has_finished))
            }
        };

        if !without_audio {
            for status in audio_backend_statuses() {
                tracing::debug!(
                    backend = %status.kind,
                    available = status.availability.is_available(),
                    "Audio backend"
                );
            }

            let kind = wanted_backend(&audio_client, backend_default, internal_audio);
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

        client.shared().migrate_virtual_instrument();

        if shared.shared().ensure_peer_key() {
            tracing::info!("Generated a key for peers to join with");
        }

        let _fast = AbortOnDrop(tokio::spawn({
            let shared = shared.clone();
            let engine = engine.clone();
            let client = shared.notify_client();
            let pinned = self.pinned_ports;

            async move {
                if let Err(error) =
                    crate::network::take(shared, engine, client, offer, pinned).await
                {
                    tracing::warn!(?error, "Taking datagrams stopped");
                }
            }
        }));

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

        if !internal_audio && let Some(thread) = audio_thread {
            sync_realtime(thread, &client, realtime_default, &mut realtime_applied).await;
        }

        let mut ctrl_f = pin!(ctrl_c());
        let mut shutdown = pin!(self.shutdown);

        let mut resampler = GainSampler::new(shared.clone());
        let mut spectrum_sampler = SpectrumSampler::new(shared.clone());

        let mut tracks = crate::tracks::Store::new(shared.clone());

        crate::tracks::migrate::at_startup(&shared).await;
        crate::tracks::owners::at_startup(&shared).await;
        crate::tracks::unfinished::at_startup(&shared).await;

        if let Err(error) = crate::tracks::retired::forget_leftovers(&shared.shared()).await {
            tracing::warn!(?error, "Could not forget recordings whose audio is gone");
        }

        let mut was_recording = false;

        let mut presence = pin!(crate::tracks::presence::watch(shared.clone()));

        let mut systray_tick = time::interval(SYSTRAY_INTERVAL);

        let mut flush = pin!(Fuse::<time::Sleep>::empty());
        let mut last_write: Option<time::Instant> = None;

        let exit;

        loop {
            tokio::select! {
                _ = ctrl_f.as_mut(), if self.handle_ctrl_c => {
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
                    if db.drain(&client) && flush.is_empty() {
                        let deadline = last_write
                            .map_or_else(time::Instant::now, |at| at + FLUSH_INTERVAL);

                        flush.set(Fuse::new(time::sleep_until(deadline)));
                    }

                    if !internal_audio && let Some(thread) = audio_thread {
                        sync_realtime(thread, &client, realtime_default, &mut realtime_applied).await;
                    }

                    if !without_audio {
                        let wanted = wanted_backend(&client, backend_default, internal_audio);

                        match running_backend {
                            Some(current) if current != wanted => {
                                tracing::info!(
                                    "Audio backend changed from {current} to {wanted}"
                                );

                                restarts.asked_for();
                                audio_shutdown.signal()?;
                            }
                            None if restart.is_empty() => {
                                tracing::info!("Trying {wanted} after giving up earlier");

                                restarts.asked_for();
                                restart.set(Fuse::new(time::sleep(AudioRestart::FIRST)));
                            }
                            _ => {}
                        }
                    }
                }
                () = flush.as_mut() => {
                    match db.flush(&client).await {
                        Ok(()) => {
                            let was_failing = client.shared().set_persist_problem(None).is_some();

                            if was_failing {
                                tracing::info!("Persisting configuration recovered");
                            }

                            last_write = Some(time::Instant::now());
                        }
                        Err(error) => {
                            let problem = crate::db::classify_persist_error(&error);
                            let previous = client.shared().set_persist_problem(Some(problem));

                            // Report the start of a problem and a change of
                            // kind, not a retry still failing the same way --
                            // otherwise a disk that stays full logs one line
                            // every `FLUSH_INTERVAL` for as long as it does,
                            // burying the very log the note sends people to.
                            if previous != Some(problem) {
                                tracing::error!(
                                    ?problem,
                                    "Failed to persist configuration: {error}"
                                );
                            }

                            // The batch this attempt owed is still owed --
                            // `Db::flush` only clears it once written. Try
                            // again on the same cadence rather than waiting
                            // on the next unrelated client event, and
                            // without spinning.
                            flush.set(Fuse::new(time::sleep(FLUSH_INTERVAL)));
                        }
                    }
                }
                _ = tracks.tick() => {
                    if let Err(error) = tracks.work().await {
                        tracing::error!("Recording: {error}");
                    }

                    let recording = shared.shared().transport().load().captures();

                    if recording && !was_recording && let Err(error) = tracks.begin().await {
                        tracing::error!("Could not start recording: {error}");
                    }

                    was_recording = recording;
                }
                never = presence.as_mut() => match never {},
                _ = resampler.work() => {
                }
                _ = spectrum_sampler.work() => {
                }
                _ = systray_tick.tick(), if systray.is_some() => {
                    if let Some(systray) = &systray {
                        systray.set_status(systray_status(&client));
                        systray.set_controls(systray_controls(&client));
                        systray.set_devices(systray_devices(&client));
                        systray.set_widgets(systray_widgets(&client));
                    }
                }
                command = maybe_command(systray.as_ref()) => {
                    systray_command(&client, command);
                }
                result = serve.as_mut() => {
                    tracing::info!("Web frontend shut down");
                    result?;
                    exit = Exit::Quit;
                    break;
                },
                result = audio.as_mut() => {
                    match result {
                        Ok(()) => tracing::warn!("{AUDIO_THREAD} stopped"),
                        Err(error) => tracing::error!("{AUDIO_THREAD} stopped: {error:?}"),
                    }

                    if running_backend != Some(api::AudioBackendKind::Null) {
                        shared.shared().clear_graph();
                    }

                    audio_thread = None;
                    realtime_applied = None;
                    running_backend = None;

                    let wanted = wanted_backend(&client, backend_default, internal_audio);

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
                () = restart.as_mut() => {
                    let kind = wanted_backend(&client, backend_default, internal_audio);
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

                    if !internal_audio && let Some(thread) = audio_thread {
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

        stopping.ask(exit);

        if !audio.is_empty() {
            tracing::info!("Waiting for audio backend to finish");
            audio_shutdown.signal()?;

            match time::timeout(AUDIO_SHUTDOWN_TIMEOUT, audio.as_mut()).await {
                Ok(result) => result.context("waiting for audio backend to finish")?,
                Err(_) => tracing::error!(
                    "{AUDIO_THREAD} did not finish within {AUDIO_SHUTDOWN_TIMEOUT:?}, leaving it behind"
                ),
            }
        }

        if let Err(error) = tracks.finish_all().await {
            tracing::error!("Could not finish recording: {error}");
        }

        {
            db.drain(&client);

            if let Err(error) = db.flush(&client).await {
                tracing::error!("Failed to persist configuration: {error}");
            }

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
    internal_only: bool,
) -> api::AudioBackendKind {
    if internal_only {
        return api::AudioBackendKind::Null;
    }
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
            group: match (c.target, c.direction) {
                (api::DesktopTarget::Dca { .. }, _) => systray::Group::Dca,
                (api::DesktopTarget::Bus { .. }, _) => systray::Group::Bus,
                (_, Some(api::Direction::Output)) => systray::Group::Output,
                _ => systray::Group::Input,
            },
            disconnectable: c.disconnectable,
            connected: c.connected,
        })
        .collect()
}

/// The enabled latency devices, each checked where it counts toward
/// compensation: the same state as Settings > Latency.
fn systray_devices(client: &SharedClient) -> Vec<systray::Device> {
    let shared = client.shared();

    shared
        .latency_config()
        .devices(&shared.port_latency())
        .into_iter()
        .filter(|device| device.enabled)
        .map(|device| systray::Device {
            id: device.name,
            name: device.description,
            active: device.active,
        })
        .collect()
}

/// The controls pinned under Settings > Systray, each drawn by what it is. One
/// that names nothing on the desk now is left out until it does again.
fn systray_widgets(client: &SharedClient) -> Vec<systray::Widget> {
    let shared = client.shared();

    let config = shared
        .config()
        .lock()
        .get(&api::SystrayConfig::KEY)
        .and_then(api::SystrayConfig::decode)
        .unwrap_or_default();

    config
        .pinned()
        .iter()
        .filter_map(|&address| systray_widget(&shared, address))
        .collect()
}

fn systray_widget(
    shared: &crate::shared::SharedState<'_>,
    address: api::ControlAddress,
) -> Option<systray::Widget> {
    let (position, (min, max)) = shared.control_position(address)?;
    let name = shared.control_label(address)?;

    let kind = if let Some(choices) = shared.control_choices(address) {
        systray::WidgetKind::Choice { position, choices }
    } else if (min, max) == (0, 1) {
        systray::WidgetKind::Toggle { on: position != 0 }
    } else {
        systray::WidgetKind::Range {
            position,
            min,
            max,
            reading: shared.control_reading(address, position),
        }
    };

    Some(systray::Widget {
        id: address.to_string(),
        name,
        kind,
    })
}

/// Act on what the desktop asked of a control or a latency device.
fn systray_command(client: &SharedClient, command: systray::Command) {
    if let systray::Command::SetWidget { id, position } = &command {
        match id.parse::<api::ControlAddress>() {
            Ok(address) => client.shared().apply_control(address, *position),
            Err(_) => tracing::debug!("Tray named a control that does not parse: {id}"),
        }

        return;
    }

    if let systray::Command::SetDeviceActive { id, active } = &command {
        let shared = client.shared();
        let mut config = shared.latency_config();
        config.set_active(id, *active);

        if let Some(value) = config.encode() {
            shared.set_config(api::LatencyConfig::KEY, value);
        }

        return;
    }

    let Ok(target) = command.id().parse::<api::DesktopTarget>() else {
        tracing::debug!("Tray named a strip that does not parse: {command:?}");
        return;
    };

    if let systray::Command::SetConnected { connected, .. } = command {
        if let api::DesktopTarget::Port { id } = target
            && client
                .shared()
                .ports()
                .lock()
                .get(&id)
                .is_some_and(|p| p.disconnectable)
        {
            client.shared().set_port_config(
                id,
                api::ConfigField::Connected.key(),
                api::Value::from(connected),
            );
        }

        return;
    }

    client
        .shared()
        .update_state(target.control_target(), |state| match command {
            systray::Command::SetVolume { volume, .. } => {
                state.gain = api::fader::slider_to_gain(volume);
            }
            systray::Command::SetMute { mute, .. } => state.mute = mute,
            systray::Command::SetConnected { .. }
            | systray::Command::SetDeviceActive { .. }
            | systray::Command::SetWidget { .. } => {}
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_audio_stays_pinned_despite_stored_backend_changes() {
        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let client = shared.notify_client();
        for backend in api::AudioBackendKind::ALL {
            let config = api::GraphConfig {
                backend: Some(*backend),
                ..Default::default()
            };
            client
                .shared()
                .set_config(api::GraphConfig::KEY, config.encode().unwrap());
            assert_eq!(
                wanted_backend(&client, Some(*backend), true),
                api::AudioBackendKind::Null
            );
            assert_eq!(wanted_backend(&client, None, false), *backend);
        }
    }

    /// **The tray lists inputs before outputs, says which is which, and
    /// connects a strip as the mixer's switch does.** An input and an output may
    /// share a name, as a headset's two strips do, and only their group tells
    /// them apart in a panel.
    #[test]
    fn the_tray_groups_strips_and_switches_connected() {
        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let client = shared.notify_client();
        let state = client.shared();

        let output = state.add_port(api::Direction::Output, api::Kind::Stereo, false);
        let input = state.add_port(api::Direction::Input, api::Kind::Mono, false);

        for port in [output, input] {
            state.set_port_config(
                port,
                api::ConfigField::Name.key(),
                api::Value::from(String::from("bt")),
            );
            state.set_port_config(
                port,
                api::ConfigField::Desktop.key(),
                api::Value::from(true),
            );
        }

        state.set_port_config(
            input,
            api::ConfigField::Disconnectable.key(),
            api::Value::from(true),
        );

        let offered = || {
            systray_controls(&client)
                .into_iter()
                .filter(|c| c.group != systray::Group::Bus)
                .map(|c| (c.name, c.group, c.connected))
                .collect::<Vec<_>>()
        };

        assert_eq!(
            offered(),
            [
                (String::from("bt"), systray::Group::Input, true),
                (String::from("bt"), systray::Group::Output, true),
            ]
        );

        systray_command(
            &client,
            systray::Command::SetConnected {
                id: api::DesktopTarget::Port { id: input }.to_string(),
                connected: false,
            },
        );

        assert!(!state.port_connected(input));
        assert!(state.port_connected(output));

        systray_command(
            &client,
            systray::Command::SetConnected {
                id: api::DesktopTarget::Port { id: output }.to_string(),
                connected: false,
            },
        );
        assert!(
            state.port_connected(output),
            "a strip that does not offer to be disconnected stays connected"
        );
        assert_eq!(
            offered(),
            [
                (String::from("bt"), systray::Group::Input, false),
                (String::from("bt"), systray::Group::Output, true),
            ]
        );
    }

    /// **A pinned control is drawn by what it is, in pinned order, and a press
    /// moves it through the same door a MIDI mapping does.** One naming
    /// nothing on the desk is left out.
    #[test]
    fn the_tray_draws_and_moves_pinned_controls() {
        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let client = shared.notify_client();

        let port = client
            .shared()
            .add_port(api::Direction::Input, api::Kind::Mono, false);
        let name = client
            .shared()
            .control_name(api::ControlTarget::Port { id: port })
            .unwrap();

        let strip = |control| api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control,
        };

        let gone = api::ControlAddress::Track {
            track: api::TrackId::new(404),
            control: api::TrackControl::Arm,
        };

        let mut config = api::SystrayConfig::default();
        config.pin(strip(api::StripControl::Mute));
        config.pin(gone);
        config.pin(strip(api::StripControl::Gain));
        client
            .shared()
            .set_config(api::SystrayConfig::KEY, config.encode().unwrap());

        let widgets = systray_widgets(&client);
        assert_eq!(
            widgets,
            [
                systray::Widget {
                    id: strip(api::StripControl::Mute).to_string(),
                    name: format!("{name} mute"),
                    kind: systray::WidgetKind::Toggle { on: false },
                },
                systray::Widget {
                    id: strip(api::StripControl::Gain).to_string(),
                    name: format!("{name} fader"),
                    kind: systray::WidgetKind::Range {
                        position: api::fader::FADER_UNITY as i32,
                        min: 0,
                        max: api::fader::FADER_MAX as i32,
                        reading: String::from("0.0 dB"),
                    },
                },
            ]
        );

        systray_command(
            &client,
            systray::Command::SetWidget {
                id: widgets[0].id.clone(),
                position: 1,
            },
        );

        assert_eq!(
            systray_widgets(&client)[0].kind,
            systray::WidgetKind::Toggle { on: true }
        );
    }

    /// **The tray offers the enabled latency devices and switches the same
    /// compensation selection Settings does.**
    #[test]
    fn the_tray_switches_enabled_latency_devices() {
        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let client = shared.notify_client();
        let device = |name: &str| api::LatencyDevice {
            name: name.to_owned(),
            description: name.to_uppercase(),
            latency: None,
        };
        client.shared().set_port_latency(vec![api::PortLatency {
            automatic_delay_ms: 0.0,
            automatic_delay_available: false,
            devices: vec![device("hdmi"), device("headset")],
            port_id: api::PortId::new(1),
            device: None,
            reported: true,
            stated: None,
        }]);
        let mut config = api::LatencyConfig::default();
        config.set_enabled("hdmi", false);
        client
            .shared()
            .set_config(api::LatencyConfig::KEY, config.encode().unwrap());

        let offered = || systray_devices(&client);
        assert_eq!(
            offered(),
            [systray::Device {
                id: String::from("headset"),
                name: String::from("HEADSET"),
                active: true,
            }]
        );

        systray_command(
            &client,
            systray::Command::SetDeviceActive {
                id: String::from("headset"),
                active: false,
            },
        );
        let config = client.shared().latency_config();
        assert!(!config.active("headset"));
        assert!(!config.enabled("hdmi"));
        assert!(!offered()[0].active);
    }

    /// **A daemon restart must not take the mixer with it, and a machine with no
    /// daemon at all must not be tried forever.**
    fn ran_for(restarts: &mut AudioRestart, ran_for: Duration) {
        restarts.since = time::Instant::now() - ran_for;
    }

    #[test]
    fn a_backend_is_tried_again_a_bounded_number_of_times() {
        let mut restarts = AudioRestart::new();

        assert_eq!(restarts.next(), Some(AudioRestart::FIRST));
        assert_eq!(restarts.next(), Some(AudioRestart::FIRST * 2));
        assert_eq!(restarts.next(), Some(AudioRestart::FIRST * 4));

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

        ran_for(&mut restarts, AudioRestart::SETTLED);

        assert_eq!(
            restarts.next(),
            Some(AudioRestart::FIRST),
            "a backend that settled starts the count over"
        );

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
