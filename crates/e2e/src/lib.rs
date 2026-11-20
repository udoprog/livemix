//! The livemix browser suite: a [`Session`] is one livemix started for one
//! test, and [`DriverExt`] is what the livemix frontend asks of a browser
//! beyond what [`yew_e2e`] offers every application.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, bail};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{self, Duration};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use yew_e2e::{Config, Fixture, Frontend};

mod ext;

pub use self::ext::{DriverExt, ElementExt};
pub use yew_e2e::{CanvasSize, Engine, IntoBy, TestDriver, TestElement};

#[doc(hidden)]
pub use yew_e2e;

pub mod prelude {
    pub use yew_e2e::prelude::*;

    /// The two things every test is handed, and the livemix gestures on the
    /// first, so a test's signature can be written without a `use` per file
    /// saying so.
    pub use crate::{DriverExt, ElementExt, Session, TestDriver};
}

pub mod harness {
    pub use yew_e2e::harness::engine;
}

/// Declare the suite and the entrypoint that runs it, every test being handed
/// a [`Session`]. A test needing something other than the bare server names it
/// in parentheses, each word being a field of [`Setup`].
///
/// ```ignore
/// e2e::harness! {
///     mixer::{a_thing, another_thing},
///     buses::{and_a_third},
///     defaults::{what_livemix_ships_with(desk)},
/// }
/// ```
#[macro_export]
macro_rules! harness {
    ($($tests:tt)*) => {
        $crate::yew_e2e::harness! {
            $crate::Session;
            $($tests)*
        }
    };
}

/// What one test wants of the livemix started for it.
#[derive(Default, Clone, Copy)]
pub struct Setup {
    /// Real internal processing without platform audio or external devices.
    pub internal_audio: bool,
    pub desk: bool,
    pub tutorial: bool,
    pub timings: bool,
    pub graph: bool,
    /// A stereo audio interface and a mono microphone out in the graph; see
    /// [`Session::audio_graph`].
    pub audio_graph: bool,
    pub controllers: bool,
    pub midi: bool,
    pub mcu: bool,
    pub mapped: bool,
    pub peer: bool,
    pub retired: bool,
}

impl Fixture for Session {
    type Setup = Setup;

    fn config() -> Config {
        Config::default()
            .about("The livemix browser suite.")
            .frontend(Frontend::Trug(PathBuf::new()))
            .lock_name("livemix-e2e.lock")
    }

    fn init_tracing() {
        _ = tracing_subscriber::fmt()
            .with_max_level(LevelFilter::TRACE)
            .finish()
            .with(logging::filter())
            .try_init();
    }

    async fn start(setup: Setup) -> Result<Self> {
        Session::new(setup).await
    }

    fn url(&self) -> String {
        Session::url(self)
    }

    async fn quit(self) -> Result<()> {
        Session::quit(self).await
    }
}

/// An isolated server with platform audio disabled. The internal engine is
/// opt-in; synthetic UI fixtures otherwise keep their seeded readings.
pub struct Session {
    tx: oneshot::Sender<()>,
    midi: tokio::sync::mpsc::Sender<(api::PortId, Vec<u8>)>,
    app: JoinHandle<Result<livemix::Exit>>,
    port: u16,
    db: livemix::Db,
    /// The desk's own take storage, kept in memory -- the same handle
    /// `Application` was built on, not a copy. A test can write to it before
    /// the session starts (through `seeded`'s callback) or reach in and write
    /// or overwrite a take's bytes after the desk is already running, e.g. to
    /// corrupt a take that was imported cleanly and prove what plays or
    /// rebuilds against a file that fails to read.
    storage: std::sync::Arc<livemix::storage::Memory>,
    logs: std::sync::Arc<logging::Memory>,
    internal_audio: bool,
    fixtures: std::sync::OnceLock<tempfile::TempDir>,
    peer: Option<Box<Session>>,
    stopped_peer: Option<(u16, livemix::Db, bool, std::sync::Arc<logging::Memory>)>,
    /// Lets a scenario hold back the *next* connection's own ports and buses
    /// -- see [`Self::defer_next_channels`].
    channels: livemix::DeferrableChannels,
    /// Puts recordings into the desk's Library; see [`Self::add_take`].
    library: livemix::LibraryFixture,
    /// Links latency devices to the desk; see [`Self::link_latency_devices`].
    latency: livemix::LatencyFixture,
    /// Says what a rule's matches are also linked to; see
    /// [`Self::report_also_linked`].
    links: livemix::GraphLinkFixture,
    protocol_version: Option<u32>,
    protocol_probe: bool,
}

impl Session {
    /// Start a livemix, serving the suite's own frontend.
    pub(crate) async fn new(setup: crate::Setup) -> Result<Self> {
        let peer = match setup.peer {
            true => Some(Box::pin(Session::new(crate::Setup::default())).await?),
            false => None,
        };

        let listener = TcpListener::bind("127.0.0.1:0").await?;

        let port = listener.local_addr()?.port();

        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut db = livemix::Db::open(format!("file:e2e-{id}-{port}?mode=memory&cache=shared"))
            .context("opening this session's database")?;

        if !setup.desk {
            db = db.without_default_desk();
        }

        if !setup.tutorial {
            db = db.without_tutorial();
        }

        if setup.timings {
            db.store_cache(api::ConfigField::Timings, Self::timings()?)
                .await
                .context("seeding a timing history")?;
        }

        let protocol_version = Some(api::PROTOCOL_VERSION);
        let protocol_probe = false;
        let logs = std::sync::Arc::new(logging::Memory::new());
        let (tx, app, midi, storage, (channels, library, latency, links)) = Self::spawn(
            listener,
            db.clone(),
            setup,
            protocol_version,
            protocol_probe,
            logs.clone(),
        );

        Ok(Self {
            tx,
            midi,
            app,
            port,
            db,
            storage,
            logs,
            internal_audio: setup.internal_audio,
            fixtures: std::sync::OnceLock::new(),
            peer: peer.map(Box::new),
            stopped_peer: None,
            channels,
            library,
            latency,
            links,
            protocol_version,
            protocol_probe,
        })
    }

    /// Start one livemix on an already-bound socket and an already-open
    /// database.
    #[allow(clippy::type_complexity)] // a one-off tuple of the handles a test holds
    fn spawn(
        listener: TcpListener,
        db: livemix::Db,
        setup: crate::Setup,
        protocol_version: Option<u32>,
        protocol_probe: bool,
        logs: std::sync::Arc<logging::Memory>,
    ) -> (
        oneshot::Sender<()>,
        JoinHandle<Result<livemix::Exit>>,
        tokio::sync::mpsc::Sender<(api::PortId, Vec<u8>)>,
        std::sync::Arc<livemix::storage::Memory>,
        (
            livemix::DeferrableChannels,
            livemix::LibraryFixture,
            livemix::LatencyFixture,
            livemix::GraphLinkFixture,
        ),
    ) {
        let (tx, rx) = oneshot::channel::<()>();

        let (mut nodes, mut ports) = match setup.graph {
            true => Self::graph(),
            false => (Vec::new(), Vec::new()),
        };

        if setup.audio_graph {
            let (audio_nodes, audio_ports) = Self::audio_graph();
            nodes.extend(audio_nodes);
            ports.extend(audio_ports);
        }

        let (midi_tx, midi_rx) = tokio::sync::mpsc::channel(16);

        let (app, storage) = livemix::testing::seeded(listener, db, |storage| {
            if setup.retired {
                let _ = storage.write(
                    &livemix::testing::retired_path(Self::RETIRED),
                    &Self::wav(44_100, 4_410),
                );
            }
        });
        let app = app.with_logging(logs);
        let app = if setup.internal_audio {
            app.with_internal_audio()
        } else {
            app.without_audio()
        };
        let app = app
            .with_device_health(if setup.timings {
                Self::devices()
            } else {
                Vec::new()
            })
            .with_graph(nodes, ports)
            .with_midi(match (setup.midi, setup.mcu) {
                (true, _) => Self::midi(),
                (_, true) => Self::mcu_midi(),
                _ => Vec::new(),
            })
            .with_midi_mappings(match setup.mapped {
                true => Self::mappings(),
                false => Vec::new(),
            })
            .with_controllers(
                match (setup.mcu, setup.controllers || setup.midi || setup.mapped) {
                    (true, _) => Self::mcu_controllers(),
                    (_, true) => Self::controllers(),
                    _ => Vec::new(),
                },
            )
            .with_controller_ports(
                match (setup.mcu, setup.controllers || setup.midi || setup.mapped) {
                    (true, _) => Self::mcu_controller_ports(),
                    (_, true) => Self::controller_ports(),
                    _ => Vec::new(),
                },
            )
            .with_live_midi(midi_rx)
            .with_serve_dir(yew_e2e::dist().expect("the frontend was built once for this run"));
        let app = livemix::testing::with_protocol_handshake(app, protocol_version, protocol_probe);

        let channels = app.deferrable_channels();
        let library = app.library_fixture();
        let latency = app.latency_fixture();
        let links = app.graph_link_fixture();

        let app = app.with_shutdown(async move {
            let _ = rx.await;
            livemix::Exit::Quit
        });

        (
            tx,
            tokio::spawn(async move { app.run().await }),
            midi_tx,
            storage,
            (channels, library, latency, links),
        )
    }

    /// A run of DSP windows with something in it worth charting.
    fn timings() -> Result<Vec<u8>> {
        const WINDOWS: u64 = 120;

        const FAULT_AT: u64 = WINDOWS - 20;
        const DISK_FAULT_AT: u64 = WINDOWS - 10;
        const CLOCK_FAULT_AT: u64 = WINDOWS - 30;

        let device = |name: &str, role, at: u64| api::DeviceWindow {
            device: name.to_owned(),
            role,
            period: 480,
            buffer: 960,
            slack: Some(320 - (at.min(200) as u32)),
            short: u64::from(role == api::Role::Sink && at == FAULT_AT),
            late: 0,
            discontinuities: 0,
            missed: 0,
            dropped: 0,
            starved: 0,
        };

        let samples = (0..WINDOWS)
            .map(|at| api::TimingSample {
                sum: 400_000 + at * 1_000,
                sum_squares: (400_000 + at * 1_000) * (400_000 + at * 1_000),
                count: 1,
                min: 400_000 + at * 1_000,
                max: 400_000 + at * 1_000,
                health: api::HealthEvent {
                    output_xruns: u64::from(at == FAULT_AT),
                    track_overruns: u64::from(at == DISK_FAULT_AT),
                    drift_dropped: u64::from(at == CLOCK_FAULT_AT),
                    ..api::HealthEvent::default()
                },
                devices: vec![
                    device(Self::PLAYBACK, api::Role::Sink, at),
                    device(Self::CAPTURE, api::Role::Source, at),
                ],
            })
            .collect::<Vec<_>>();

        api::TimingsHistoryEvent { first: 0, samples }
            .to_storage()
            .context("encoding the seeded timing history")
    }

    /// The two endpoints the seeded history is about, named the way a real one
    /// is: what a *link* calls it, which on Windows is a GUID and here is a
    /// string nobody would mistake for a label a person chose.
    pub const PLAYBACK: &'static str = "e2e-playback";
    pub const CAPTURE: &'static str = "e2e-capture";

    /// What the backend would say those two are doing, as totals since they were
    /// opened.
    fn devices() -> Vec<api::DeviceHealth> {
        let device = |device: &str, role| api::DeviceHealth {
            device: device.to_owned(),
            role,
            period: 480,
            buffer: 960,
            short: u64::from(role == api::Role::Sink),
            late: 0,
            discontinuities: 0,
            missed: 0,
            dropped: 0,
            starved: 0,
            slack: Some(120),
        };

        vec![
            device(Self::PLAYBACK, api::Role::Sink),
            device(Self::CAPTURE, api::Role::Source),
        ]
    }

    /// What the bridge on a Linux machine calls itself, and the two devices
    /// hanging off it in [`Session::graph`].
    pub const BRIDGE: &'static str = "Midi-Bridge";
    pub const KEYBOARD: &'static str = "Minilab3";
    pub const THROUGH: &'static str = "Midi Through";

    /// A device on a node of its own, publishing one endpoint: the run with
    /// nothing to open. See [`Session::graph`].
    pub const SYNTH: &'static str = "Pro-800";

    /// The audio devices in [`Session::audio_graph`], by `node.name`, and the
    /// global ids a test addresses their matrix lines by.
    pub const INTERFACE: &'static str = "e2e-interface";
    pub const INTERFACE_NODE: u32 = 81;
    pub const INTERFACE_LEFT: u32 = 82;
    pub const INTERFACE_RIGHT: u32 = 83;
    pub const MIC: &'static str = "e2e-mic";
    pub const MIC_NODE: u32 = 84;

    /// A stereo capture interface and a mono microphone, each publishing its
    /// audio the way a sound card does: one port per channel, carrying its
    /// speaker position.
    fn audio_graph() -> (Vec<api::GraphNode>, Vec<api::GraphPort>) {
        let node = |id: u32, name: &str| api::GraphNode {
            id: api::GlobalId::new(id),
            props: [("node.name", name), ("media.class", "Audio/Source")]
                .into_iter()
                .collect(),
        };

        let port = |id: u32, node: u32, name: &str, position: &str| api::GraphPort {
            id: api::GlobalId::new(id),
            node: api::GlobalId::new(node),
            direction: api::Direction::Output,
            props: [
                ("port.name", name),
                ("audio.channel", position),
                ("format.dsp", "32 bit float mono audio"),
            ]
            .into_iter()
            .collect(),
        };

        (
            vec![
                node(Self::INTERFACE_NODE, Self::INTERFACE),
                node(Self::MIC_NODE, Self::MIC),
            ],
            vec![
                port(
                    Self::INTERFACE_RIGHT,
                    Self::INTERFACE_NODE,
                    "capture_FR",
                    "FR",
                ),
                port(
                    Self::INTERFACE_LEFT,
                    Self::INTERFACE_NODE,
                    "capture_FL",
                    "FL",
                ),
                port(85, Self::MIC_NODE, "capture_MONO", "MONO"),
            ],
        )
    }

    /// A graph with a MIDI keyboard in it, as `pw-dump` reports one.
    fn graph() -> (Vec<api::GraphNode>, Vec<api::GraphPort>) {
        let node = api::GraphNode {
            id: api::GlobalId::new(51),
            props: [
                ("node.name", Self::BRIDGE),
                ("object.serial", "1051"),
                ("factory.id", "18"),
                ("client.id", "36"),
            ]
            .into_iter()
            .collect(),
        };

        let solo = api::GraphNode {
            id: api::GlobalId::new(61),
            props: [
                ("node.name", Self::SYNTH),
                ("object.serial", "1061"),
                ("factory.id", "18"),
                ("client.id", "42"),
            ]
            .into_iter()
            .collect(),
        };

        let mut ports = Vec::new();

        let mut port =
            |id: u32, node: api::GlobalId, direction, group: &str, name: String, alias: String| {
                ports.push(api::GraphPort {
                    id: api::GlobalId::new(id),
                    node,
                    direction,
                    props: [
                        ("format.dsp".to_owned(), "8 bit raw midi".to_owned()),
                        ("port.group".to_owned(), group.to_owned()),
                        ("port.name".to_owned(), name),
                        ("port.alias".to_owned(), alias),
                        ("object.serial".to_owned(), format!("{}", 1000 + id)),
                        ("port.id".to_owned(), format!("{}", id - 51)),
                    ]
                    .into_iter()
                    .collect(),
                });
            };

        let mut at = 52;

        for (host, group, device, endpoints) in [
            (node.id, "client_14", Self::THROUGH, &["Port-0"][..]),
            (
                node.id,
                "client_28",
                Self::KEYBOARD,
                &["MIDI", "MCU/HUI"][..],
            ),
            (solo.id, "client_31", Self::SYNTH, &["MIDI"][..]),
        ] {
            for endpoint in endpoints {
                for (direction, side) in [
                    (api::Direction::Input, "playback"),
                    (api::Direction::Output, "capture"),
                ] {
                    port(
                        at,
                        host,
                        direction,
                        group,
                        format!("{device}: {endpoint} ({side})"),
                        format!("{device}:{device} {endpoint}"),
                    );

                    at += 1;
                }
            }
        }

        (vec![node, solo], ports)
    }

    /// The two control ports [`Session::midi`] speaks on.
    /// The take a `retired` run finds already set aside. There is no way to
    /// make one through the browser: retiring follows recording.
    pub const RETIRED: &'static str = "20260101T000000-e2e.wav";

    pub const KEYS: api::PortId = api::PortId::new(0x11);
    pub const PADS: api::PortId = api::PortId::new(0x22);

    /// The controller the seeded traffic arrives on, and what
    /// [`Session::mappings`] binds against.
    pub const CONTROLLER: api::ControllerId = api::ControllerId::new(0x33);

    /// A second controller, so that grouping is provable rather than assumed.
    pub const PAD_CONTROLLER: api::ControllerId = api::ControllerId::new(0x44);

    /// What two controllers would have sent, in the order they sent it.
    fn midi() -> Vec<(api::PortId, Vec<u8>)> {
        let mut out = Vec::new();

        for value in [10, 40, 100] {
            out.push((Self::KEYS, vec![0xb0, 7, value]));
        }

        out.push((Self::KEYS, vec![0x90, 60, 96]));
        out.push((Self::KEYS, vec![0x80, 60, 0]));

        out.push((Self::PADS, vec![0x91, 36, 127]));
        out
    }

    /// The control port a Mackie Control surface speaks on, and the controller
    /// that reads it.
    pub const SURFACE: api::PortId = api::PortId::new(0x55);
    pub const SURFACE_CONTROLLER: api::ControllerId = api::ControllerId::new(0x66);

    /// **What a surface sends, in the two shapes that used to read as bytes.**
    fn mcu_midi() -> Vec<(api::PortId, Vec<u8>)> {
        vec![
            (Self::SURFACE, vec![0x90, 0x5e, 0x7f]),
            (Self::SURFACE, vec![0xe2, 0x68, 0x36]),
        ]
    }

    /// The one controller [`Session::mcu_midi`] arrives on, read in the surface's
    /// own protocol. That setting is the whole of what the decoding hangs on:
    /// nothing in the bytes says a note is the play key.
    fn mcu_controllers() -> Vec<(api::ControllerId, api::Controller)> {
        vec![(
            Self::SURFACE_CONTROLLER,
            api::Controller {
                name: Some("Surface".to_owned()),
                protocol: api::MidiProtocol::Mcu,
                ..api::Controller::default()
            },
        )]
    }

    /// The controllers the seeded traffic arrives on: one per seeded port.
    fn controllers() -> Vec<(api::ControllerId, api::Controller)> {
        let named = |name: &str| api::Controller {
            name: Some(name.to_owned()),
            protocol: api::MidiProtocol::Raw,
            ..api::Controller::default()
        };

        vec![
            (Self::CONTROLLER, named("Keys")),
            (Self::PAD_CONTROLLER, named("Pads")),
        ]
    }

    /// **The ports those controllers are heard on.** A controller does not name
    /// its ports; a port names the controllers that read it, so the two lists
    /// are given separately and the desk joins them.
    fn mcu_controller_ports() -> Vec<(api::PortId, api::Direction, api::ControllerId)> {
        vec![(
            Self::SURFACE,
            api::Direction::Input,
            Self::SURFACE_CONTROLLER,
        )]
    }

    /// The same for the two raw controllers the seeded traffic arrives on.
    fn controller_ports() -> Vec<(api::PortId, api::Direction, api::ControllerId)> {
        vec![
            (Self::KEYS, api::Direction::Input, Self::CONTROLLER),
            (Self::PADS, api::Direction::Input, Self::PAD_CONTROLLER),
        ]
    }

    /// A control already mapped to a knob; see `Setup::mapped`.
    fn mappings() -> Vec<(api::MidiBindingId, api::MidiMapping)> {
        vec![(
            api::MidiBindingId::new(0x51),
            api::MidiMapping {
                controller: Self::CONTROLLER,
                control: api::ControlAddress::Global {
                    control: api::GlobalControl::MidiPanic,
                },
                trigger: api::Trigger {
                    channel: 0,
                    controller: 7,
                    note: false,
                    mcu: None,
                    raw: false,
                },
                mode: api::MidiMode::Absolute,
                takeover: api::Takeover::default(),
                range: None,
                enabled: true,
            },
        )]
    }

    /// Say that a device sent these bytes, now.
    pub async fn send_midi(&self, device: api::PortId, data: &[u8]) -> Result<()> {
        self.midi
            .send((device, data.to_vec()))
            .await
            .map_err(|_| anyhow::anyhow!("livemix stopped before it could be sent to"))
    }

    /// Where the browser is pointed for this session.
    pub(crate) fn url(&self) -> String {
        format!("http://localhost:{}", self.port)
    }

    /// Quit the session, and the peer beside it if there is one.
    pub(crate) async fn quit(self) -> Result<()> {
        let _ = self.tx.send(());
        self.app.await??;

        if let Some(peer) = self.peer {
            Box::pin(peer.quit()).await?;
        }

        Ok(())
    }

    /// Where this session is listening, which is what a *peer* is told: the far
    /// end of a link is reached by address rather than by URL.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The second livemix, for a test that asked for one.
    pub fn peer(&self) -> &Session {
        self.peer.as_deref().expect("this test asked for no peer")
    }

    /// The key another livemix has to present to join this one.
    pub async fn peer_key(&self) -> Result<String> {
        let deadline = time::Instant::now() + Duration::from_secs(5);

        loop {
            if let Some(key) = self.db.peer_config().await?.and_then(|config| config.key) {
                return Ok(key);
            }

            if time::Instant::now() >= deadline {
                bail!("the server generated no key to be joined with");
            }

            time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Stop the peer, leaving this session running.
    pub async fn stop_peer(&mut self) -> Result<()> {
        let Some(peer) = self.peer.take() else {
            return Ok(());
        };

        self.stopped_peer = Some((
            peer.port,
            peer.db.clone(),
            peer.internal_audio,
            peer.logs.clone(),
        ));
        Box::pin(peer.quit()).await
    }

    /// Cut this session's own server without ending the test, so a request in
    /// flight when it happens is genuinely refused rather than merely slow.
    /// `crate::web::serve` runs every connection inline in the same future as
    /// the rest of `Application::run`, so dropping it this way — the same
    /// shutdown signal `quit` sends — takes the browser's live connection down
    /// with it rather than just closing the listener to new ones.
    pub async fn stop_server(&mut self) -> Result<()> {
        let (placeholder_tx, _placeholder_rx) = oneshot::channel::<()>();
        let old_tx = std::mem::replace(&mut self.tx, placeholder_tx);
        let _ = old_tx.send(());

        let old_app = std::mem::replace(
            &mut self.app,
            tokio::spawn(async { Ok(livemix::Exit::Quit) }),
        );

        old_app.await??;
        Ok(())
    }

    /// Pick the protocol version the next server instance states in its
    /// handshake. `None` states none, which a page does not check.
    pub fn set_protocol_version(&mut self, version: Option<u32>) {
        self.protocol_version = version;
        self.protocol_probe = version != Some(api::PROTOCOL_VERSION);
    }

    /// How many input and output ports the desk has persisted.
    pub async fn port_count(&self) -> Result<usize> {
        livemix::testing::port_count(&self.db).await
    }

    /// Start this session's server again, on the address and the database it
    /// had — the browser's own reconnect logic picks the channel back up.
    pub async fn start_server(&mut self) -> Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", self.port))
            .await
            .context("binding this session's own address again")?;

        // Only the runtime mode survives; one-shot graph/device fixtures must
        // not be replayed over the state this session has since changed.
        let (tx, app, midi, storage, (channels, library, latency, links)) = Self::spawn(
            listener,
            self.db.clone(),
            crate::Setup {
                internal_audio: self.internal_audio,
                ..Default::default()
            },
            self.protocol_version,
            self.protocol_probe,
            self.logs.clone(),
        );

        self.tx = tx;
        self.app = app;
        self.midi = midi;
        self.storage = storage;
        self.channels = channels;
        self.library = library;
        self.latency = latency;
        self.links = links;

        Ok(())
    }

    /// Start the peer again, on the address and the database it had.
    pub async fn start_peer(&mut self) -> Result<()> {
        let (port, db, internal_audio, logs) = self
            .stopped_peer
            .take()
            .context("no peer has been stopped to start again")?;

        let listener = TcpListener::bind(("127.0.0.1", port))
            .await
            .context("binding the peer's own address again")?;

        let (tx, app, midi, storage, (channels, library, latency, links)) = Self::spawn(
            listener,
            db.clone(),
            crate::Setup {
                internal_audio,
                ..Default::default()
            },
            Some(api::PROTOCOL_VERSION),
            false,
            logs.clone(),
        );

        self.peer = Some(Box::new(Session {
            tx,
            midi,
            app,
            port,
            db,
            storage,
            logs,
            internal_audio,
            fixtures: std::sync::OnceLock::new(),
            peer: None,
            stopped_peer: None,
            channels,
            library,
            latency,
            links,
            protocol_version: Some(api::PROTOCOL_VERSION),
            protocol_probe: false,
        }));

        Ok(())
    }

    /// This session's configuration database.
    pub fn db(&self) -> &livemix::Db {
        &self.db
    }

    /// The desk's own take storage. Write to it before the session starts
    /// (through the setup used to build it) or reach in and write or
    /// overwrite a take's bytes once the desk is already running -- e.g. to
    /// corrupt a take that imported cleanly and prove what plays or rebuilds
    /// against a file that fails to read, something the import picker itself
    /// refuses to let onto a lane in the first place.
    pub fn storage(&self) -> &livemix::storage::Memory {
        &self.storage
    }

    /// The desk's own log source, retained across a server restart. Fixtures
    /// write known entries directly, independently of diagnostic tracing.
    pub fn logs(&self) -> &logging::Memory {
        &self.logs
    }

    /// **Hold back the next connection's own ports and buses**, so a page
    /// that has not yet been navigated to -- or a [`TestDriver::reload`] that
    /// has not yet been asked for -- mounts against a world that is otherwise
    /// fully stated but bare of channels, exactly as a slow reconnect would
    /// leave it. Call [`livemix::ArmedChannels::release`] on the handle once
    /// whatever was asked to mount against that empty world has been
    /// observed, to let its slower sync land the way it eventually would on
    /// its own.
    ///
    /// Holds only the very next connection: an unrelated navigation made
    /// beforehand syncs immediately, and nothing later is held back unless
    /// this is called again.
    pub fn defer_next_channels(&self) -> livemix::ArmedChannels {
        self.channels.arm()
    }

    /// Write a 16-bit mono WAV of `frames` frames somewhere the *browser* can
    /// **One second of 16-bit mono, as bytes.** A take a test can hand to livemix
    /// has to be a readable WAV: what is set aside is a recording, and putting
    /// one back reads it.
    fn wav(rate: u32, frames: u32) -> Vec<u8> {
        let bytes = 2 * frames;

        let mut wav = Vec::with_capacity(44 + bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&bytes.to_le_bytes());

        for n in 0..frames {
            let sample = ((n % 2_000) as i32 * 16 - 16_000) as i16;
            wav.extend_from_slice(&sample.to_le_bytes());
        }

        wav
    }

    /// open it, and answer where it landed.
    pub fn write_wav(&self, name: &str, rate: u32, frames: u32) -> Result<std::path::PathBuf> {
        let wav = Self::wav(rate, frames);

        if self.fixtures.get().is_none() {
            let _ = self.fixtures.set(tempfile::tempdir()?);
        }

        let dir = self
            .fixtures
            .get()
            .context("making somewhere to put a fixture")?;

        let path = dir.path().join(name);
        std::fs::write(&path, &wav)?;
        Ok(path)
    }

    /// **Bring a WAV into the desk's Library**, as Import would, and answer
    /// the recording it became. `name` is where it is filed and what it is
    /// called: `Drums/Kick.wav` is `Kick` in the folder `Drums`.
    pub fn add_take(&self, name: &str, rate: u32, frames: u32) -> Result<api::RecordingId> {
        let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as u64;
        self.add_take_as(
            api::RecordingId::random(),
            stem,
            folder,
            started,
            rate,
            frames,
        )
    }

    /// **A 32-bit float take that goes louder than full scale**, brought into
    /// the Library as `name`: one a FLAC cannot hold.
    pub fn add_loud_take(&self, name: &str, rate: u32, frames: u32) -> Result<api::RecordingId> {
        let bytes = 4 * frames;

        let mut wav = Vec::with_capacity(44 + bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&3u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * 4).to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&32u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&bytes.to_le_bytes());

        for n in 0..frames {
            let sample = if n == frames / 2 { 1.5f32 } else { 0.25 };
            wav.extend_from_slice(&sample.to_le_bytes());
        }

        let id = api::RecordingId::random();
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as u64;
        self.library.add(id, &wav, name, "", started)?;
        Ok(id)
    }

    /// The same, as the recording `id`, called `name` in `folder` and started
    /// at `started` in epoch milliseconds.
    pub fn add_take_as(
        &self,
        id: api::RecordingId,
        name: &str,
        folder: &str,
        started: u64,
        rate: u32,
        frames: u32,
    ) -> Result<api::RecordingId> {
        self.library
            .add(id, &Self::wav(rate, frames), name, folder, started)?;
        Ok(id)
    }

    /// **Report the desk's first output as linked to `devices`**, each a
    /// node name and a description, the way the audio backend would. The
    /// report lasts until the server stops.
    pub fn link_latency_devices(&self, devices: &[(&str, &str)]) -> Result<()> {
        self.latency.link(devices)
    }

    /// **Report every rule on the desk as matching `node`, also linked to
    /// `elsewhere`**, as the audio backend would, with why it was not moved.
    pub fn report_also_linked(
        &self,
        node: u32,
        elsewhere: u32,
        unmoved: Option<api::Unmoved>,
    ) -> Result<()> {
        self.links.also_linked(node, elsewhere, unmoved)
    }

    /// **Put a WAV straight into the desk's takes folder** at `name`, which
    /// no recording names, and answer where it is: how a take an earlier desk
    /// set aside is laid out.
    pub fn put_take(&self, name: &str, rate: u32, frames: u32) -> Result<std::path::PathBuf> {
        use livemix::Storage;

        let path = std::path::Path::new(livemix::testing::TRACKS).join(name);
        self.storage.write(&path, &Self::wav(rate, frames))?;
        Ok(path)
    }

    /// Where recording `id`'s audio is kept in the desk's storage.
    pub fn take_path(&self, id: api::RecordingId) -> std::path::PathBuf {
        livemix::testing::take_path(id)
    }

    /// **A MIDI take of `notes` notes, five seconds apart**, written where the
    /// import picker can reach it. Struck harder as they climb, so a test can
    /// tell which note it is looking at from its velocity as well as from its
    /// pitch.
    ///
    /// Five seconds because a note has to be worth aiming a pointer at: the
    /// timeline opens on a minute, and a take a second long is twenty pixels of
    /// lane with five notes inside it.
    pub fn write_midi(&self, name: &str, notes: u8) -> Result<std::path::PathBuf> {
        const RATE: u32 = 48_000;
        const STEP: u64 = MIDI_STEP_SECONDS * RATE as u64;

        let mut messages = Vec::new();

        for step in 0..notes {
            let at = u64::from(step) * STEP;
            let pitch = MIDI_LOW + step;

            messages.push((at, [0x90, pitch, 40 + step * 10], 3usize));
            messages.push((at + STEP / 2, [0x80, pitch, 0], 3));
        }

        let messages = messages
            .iter()
            .map(|(at, data, len)| (*at, livemix::testing::MIDI_1_0, &data[..*len]))
            .collect::<Vec<_>>();

        let take = livemix::testing::midi_take(RATE, &messages)?;

        if self.fixtures.get().is_none() {
            let _ = self.fixtures.set(tempfile::tempdir()?);
        }

        let dir = self
            .fixtures
            .get()
            .context("making somewhere to put a fixture")?;

        let path = dir.path().join(name);
        std::fs::write(&path, &take)?;
        Ok(path)
    }
}

/// The lowest note a seeded MIDI take carries, which is middle C.
pub const MIDI_LOW: u8 = 60;

/// **How many seconds apart a seeded take's notes are struck**, each sounding
/// for half of that. It is what lets a test read the timeline's own scale off
/// the drawing instead of assuming a rate or a window width.
pub const MIDI_STEP_SECONDS: u64 = 5;
