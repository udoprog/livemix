use std::collections::{BTreeMap, BTreeSet};

use api::{
    BusId, ChainHost, ChainPorts, Channel, ChannelMap, ConfigField, ConfigKey, DcaId, DcaTarget,
    Direction, GraphLinkId, Insertion, Kind, MeterTaps, PluginId, PluginKey, PluginKind, PluginTap,
    Polarity, PortId, ProjectId, RecordingId, Rule, SessionId, Signal, SnippetId, Style, TrackId,
    TrackTarget, Value, ValueExt,
};

use crate::shared;

/// The in-memory configuration model.
#[derive(Debug)]
pub(crate) struct Config {
    pub(crate) config: BTreeMap<ConfigKey, Value>,
    pub(crate) sessions: BTreeMap<SessionId, Session>,
    pub(crate) session_config: BTreeMap<SessionId, BTreeMap<ConfigKey, Value>>,
    pub(crate) ports: Vec<Port>,
    pub(crate) buses: BTreeMap<BusId, Bus>,
    pub(crate) dcas: BTreeMap<DcaId, Dca>,
    pub(crate) graph_links: Vec<GraphLink>,
    pub(crate) plugins: BTreeMap<ChainHost, Vec<Plugin>>,
    pub(crate) tracks: BTreeMap<TrackId, Track>,
    pub(crate) recordings: BTreeMap<RecordingId, Recording>,
    pub(crate) projects: BTreeMap<ProjectId, Project>,
    /// Every folder projects are filed under, the empty ones included. A
    /// folder is kept in its own right, so this is not read back off
    /// `projects`.
    pub(crate) project_folders: BTreeSet<String>,
    pub(crate) library_folders: BTreeSet<(Option<ProjectId>, String)>,
}

/// How many channels a fresh livemix ships with.
const CHANNELS: u64 = 4;

impl Config {
    /// The least a configuration can be: the session that always exists, and the
    /// `main` bus everything is eventually mixed into.
    pub(crate) fn new() -> Self {
        let mut config = Self::empty();
        let main = Self::main_bus();
        config.buses.insert(main.id, main);
        config
    }

    /// A configuration with no bus of any kind, not even `main`.
    fn empty() -> Self {
        Self {
            config: BTreeMap::new(),
            sessions: BTreeMap::from([(SessionId::DEFAULT, Session::default_session())]),
            session_config: BTreeMap::new(),
            ports: Vec::new(),
            buses: BTreeMap::new(),
            dcas: BTreeMap::new(),
            graph_links: Vec::new(),
            plugins: BTreeMap::new(),
            tracks: BTreeMap::new(),
            recordings: BTreeMap::new(),
            projects: BTreeMap::new(),
            project_folders: BTreeSet::new(),
            library_folders: BTreeSet::new(),
        }
    }

    /// The bus everything is eventually mixed into, freshly made and not yet
    /// inserted anywhere.
    fn main_bus() -> Bus {
        let id = BusId::random();

        Bus {
            id,
            name: String::from("main"),
            style: Style::seeded(id.get()),
            order: 0,
            kind: Kind::Stereo,
            signal: Signal::Audio,
            midi_enabled: Some(false),
            gain: 1.0,
            balance: 0.0,
            mute: false,
            solo: false,
            meter: MeterTaps::DEFAULT,
            analyze: false,
            desktop: true,
            width: api::STRIP_UNITS,
            layout: None,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
        }
    }

    /// The desk a freshly initialised livemix comes up with: four stereo input
    /// channels, each in a colour of its own, summed into the `main` bus and
    /// delivered from there to a stereo `main` output. The bus and the output
    /// are coloured the same way everything else on the desk is, from their own
    /// identifiers.
    pub(crate) fn default_desk() -> Self {
        let mut config = Self::empty();
        let mut main = Self::main_bus();
        let main_bus_id = main.id;

        let main_out_id = PortId::random();

        let mut ports = vec![Port {
            direction: Direction::Output,
            id: main_out_id,
            order: 0,
            channel: Channel::Mono,
            kind: Kind::Stereo,
            style: Style::seeded(main_out_id.get()),
            midi_enabled: false,
            controllers: Vec::new(),
            controller_managed: false,
            name: String::from("main"),
            gain: 1.0,
            trim: 1.0,
            output_gain: api::DEFAULT_OUTPUT_GAIN,
            output_delay: 0,
            report_latency: None,
            auto_output_delay: false,
            polarity: Polarity::FLAT,
            balance: 0.0,
            mute: false,
            solo: false,
            analyze: false,
            meter: MeterTaps::DEFAULT,
            monitor: false,
            connected: true,
            disconnectable: false,
            desktop: false,
            device: true,
            app_hold: api::AppHold::Suggest,
            virtual_instrument: false,
            width: api::STRIP_UNITS,
            layout: None,
            outputs: BTreeMap::new(),
        }];

        for i in 0..CHANNELS {
            let style = Style::seeded(i);
            let id = PortId::random();

            ports.push(Port {
                direction: Direction::Input,
                id,
                order: i as u32,
                channel: Channel::Mono,
                kind: Kind::Stereo,
                midi_enabled: false,
                style,
                controllers: Vec::new(),
                controller_managed: false,
                name: format!("Ch {}", i + 1),
                gain: 1.0,
                trim: 1.0,
                output_gain: api::DEFAULT_OUTPUT_GAIN,
                output_delay: 0,
                report_latency: None,
                auto_output_delay: false,
                polarity: Polarity::FLAT,
                balance: 0.0,
                mute: false,
                solo: false,
                analyze: false,
                meter: MeterTaps::DEFAULT,
                monitor: false,
                connected: true,
                disconnectable: false,
                desktop: false,
                device: true,
                app_hold: api::AppHold::Suggest,
                virtual_instrument: false,
                width: api::STRIP_UNITS,
                layout: None,
                outputs: BTreeMap::new(),
            });

            main.inputs.insert(
                id,
                BusInput {
                    enabled: true,
                    gain: 1.0,
                    balance: 0.0,
                    mute: false,
                    solo: false,
                    analyze: false,
                    meter: Insertion::PostFaderEffects,
                    insertion: Insertion::PostFaderEffects,
                    channels: ChannelMap::AUTO,
                },
            );
        }

        main.outputs.insert(
            main_out_id,
            BusOutput {
                channels: ChannelMap::AUTO,
            },
        );

        config.buses.insert(main_bus_id, main);
        config.ports = ports;
        config
    }
}

/// One saved way of looking at the mixer, as it was stored.
#[derive(Debug, Clone)]
pub(crate) struct Session {
    pub(crate) id: SessionId,
    pub(crate) name: String,
    pub(crate) style: Style,
}

impl Session {
    /// The default session as it ships: named, uncoloured, and never absent.
    pub(crate) fn default_session() -> Self {
        Self {
            id: SessionId::DEFAULT,
            name: String::from("default"),
            style: Style::default(),
        }
    }

    /// Apply one stored configuration value. See [`Port::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::Name => {
                if let Some(name) = value.as_str().map(String::from) {
                    self.name = name;
                }
            }
            ConfigField::Color | ConfigField::TextColor => {
                self.style.set_config(field, value);
            }
            _ => {}
        }
    }

    #[inline]
    pub(crate) fn to_shared(&self) -> shared::Session {
        shared::Session {
            name: self.name.clone(),
            style: self.style,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Port {
    pub(crate) direction: Direction,
    pub(crate) id: PortId,
    pub(crate) order: u32,
    pub(crate) channel: Channel,
    pub(crate) kind: Kind,
    pub(crate) midi_enabled: bool,
    pub(crate) style: Style,
    pub(crate) controllers: Vec<api::ControllerId>,
    pub(crate) controller_managed: bool,
    pub(crate) name: String,
    pub(crate) gain: f32,
    pub(crate) trim: f32,
    /// What an output port trims by on the way to its device, after its
    /// effects. Unity where no row says otherwise; an input port keeps it at
    /// unity and nothing reads it.
    pub(crate) output_gain: f32,
    /// Milliseconds an output port holds its signal back on the way to its
    /// device. Nothing where no row says otherwise.
    pub(crate) output_delay: u32,
    /// Whether an output port hands its device's latency back upstream, where
    /// a row overrides the desk's latency compensation.
    pub(crate) report_latency: Option<bool>,
    pub(crate) auto_output_delay: bool,
    pub(crate) polarity: Polarity,
    pub(crate) balance: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
    pub(crate) analyze: bool,
    /// The taps the strip meters at; a missing row is [`MeterTaps::DEFAULT`].
    pub(crate) meter: MeterTaps,
    pub(crate) monitor: bool,
    /// Whether the strip's rules make links; a missing row is connected.
    pub(crate) connected: bool,
    /// Whether the strip offers to be disconnected; a missing row does not.
    pub(crate) disconnectable: bool,
    pub(crate) desktop: bool,
    /// Whether the strip is a virtual device; a missing row is.
    pub(crate) device: bool,
    pub(crate) app_hold: api::AppHold,
    pub(crate) virtual_instrument: bool,
    pub(crate) width: u32,
    pub(crate) layout: Option<Value>,
    pub(crate) outputs: BTreeMap<PortId, shared::PortOutput>,
}

/// A stored width, coerced to a count of units a strip is usable at.
fn strip_units(width: i64) -> u32 {
    api::clamp_strip_units(u32::try_from(width).unwrap_or(api::STRIP_UNITS))
}

impl Port {
    /// Apply one stored configuration value.
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::Name => {
                if let Some(name) = value.as_str().map(String::from) {
                    self.name = name;
                }
            }
            ConfigField::Channel => {
                if let Some(channel) = value.decode::<Channel>() {
                    self.channel = channel;
                }
            }
            ConfigField::Color | ConfigField::TextColor => {
                self.style.set_config(field, value);
            }
            ConfigField::Desktop => {
                if let Some(desktop) = value.as_bool() {
                    self.desktop = desktop;
                }
            }
            ConfigField::MidiEnabled => {
                if let Some(enabled) = value.as_bool() {
                    self.midi_enabled = enabled;
                }
            }
            ConfigField::ControllerManaged => {
                self.controller_managed = value.as_bool().unwrap_or(false);
            }
            ConfigField::Controller => {
                self.controllers = value
                    .decode::<Vec<String>>()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|id| id.parse().ok())
                    .collect();
            }
            ConfigField::Device => {
                if let Some(device) = value.as_bool() {
                    self.device = device;
                }
            }
            ConfigField::AppHold => {
                if let Some(hold) = api::AppHold::from_value(value) {
                    self.app_hold = hold;
                }
            }
            ConfigField::Virtual => {
                if let Some(virtual_instrument) = value.as_bool() {
                    self.virtual_instrument = virtual_instrument;
                }
            }
            ConfigField::Width => {
                if let Some(width) = value.to_i64() {
                    self.width = strip_units(width);
                }
            }
            ConfigField::StripLayout => {
                self.layout = Some(value.clone());
            }
            ConfigField::Ord => {
                if let Some(ord) = value.to_i64() {
                    self.order = ord as u32;
                }
            }
            ConfigField::Kind => {
                if let Some(kind) = value.to_i64() {
                    self.kind = Kind::from_stored(kind);
                }
            }
            ConfigField::Trim => {
                if let Some(trim) = value.as_f64() {
                    self.trim = api::clamp_trim(trim as f32);
                }
            }
            ConfigField::OutputGain => {
                if let Some(gain) = value.as_f64()
                    && self.direction == Direction::Output
                {
                    self.output_gain = api::clamp_output_gain(gain as f32);
                }
            }
            ConfigField::OutputDelay => {
                if let Some(ms) = value.to_i64()
                    && self.direction == Direction::Output
                {
                    self.output_delay = api::clamp_output_delay(u32::try_from(ms).unwrap_or(0));
                }
            }
            ConfigField::AutoOutputDelay => {
                if self.direction == Direction::Output {
                    self.auto_output_delay = value.as_bool().unwrap_or(false);
                }
            }
            ConfigField::ReportLatency => {
                if let Some(report) = value.as_bool()
                    && self.direction == Direction::Output
                {
                    self.report_latency = Some(report);
                }
            }
            ConfigField::Polarity => {
                if let Some(bits) = value.to_i64()
                    && self.direction == Direction::Input
                {
                    self.polarity = Polarity::from_bits(u32::try_from(bits).unwrap_or(0));
                }
            }
            ConfigField::Gain => {
                if let Some(gain) = value.as_f64() {
                    self.gain = gain as f32;
                }
            }
            ConfigField::Mute => {
                if let Some(mute) = value.as_bool() {
                    self.mute = mute;
                }
            }
            ConfigField::Solo => {
                if let Some(solo) = value.as_bool() {
                    self.solo = solo;
                }
            }
            ConfigField::Balance => {
                if let Some(balance) = value.as_f64() {
                    self.balance = api::clamp_balance(balance as f32);
                }
            }
            ConfigField::Analyze => {
                if let Some(analyze) = value.as_bool() {
                    self.analyze = analyze;
                }
            }
            ConfigField::Meter => match MeterTaps::from_value(value) {
                Some(meter) => self.meter = meter,
                None => tracing::warn!(
                    port = %self.id,
                    "Dropping a meter setting in a format this desk no longer reads, metering post-effects"
                ),
            },
            ConfigField::Monitor => {
                if let Some(monitor) = value.as_bool()
                    && self.direction == Direction::Output
                {
                    self.monitor = monitor;
                }
            }
            ConfigField::Connected => {
                if let Some(connected) = value.as_bool() {
                    self.connected = connected;
                }
            }
            ConfigField::Disconnectable => {
                if let Some(disconnectable) = value.as_bool() {
                    self.disconnectable = disconnectable;
                }
            }
            _ => {}
        }
    }

    pub(crate) fn to_shared(&self) -> shared::Port {
        let mut port = shared::Port::from_state(
            self.direction,
            self.id,
            self.order,
            self.name.clone(),
            self.channel,
            self.kind,
            self.midi_enabled,
            self.style,
            shared::State {
                gain: self.gain,
                mute: self.mute,
                solo: self.solo,
            },
            self.trim,
            self.output_gain,
            self.polarity,
            self.balance,
            self.analyze,
            self.meter,
            self.monitor,
        );

        port.outputs = self.outputs.iter().map(|(&to, &o)| (to, o)).collect();
        port.output_delay = self.output_delay;
        port.report_latency = self.report_latency;
        port.auto_output_delay = self.auto_output_delay;
        port.connected = self.connected;
        port.disconnectable = self.disconnectable;
        port.controllers = self.controllers.clone();
        port.controller_managed = self.controller_managed;
        port.desktop = self.desktop;
        port.device = self.device;
        port.app_hold = self.app_hold;
        port.virtual_instrument = self.virtual_instrument;
        port.width = self.width;
        port.layout = self.layout.clone();
        port
    }
}

/// A DCA as it was stored: a fader, a name, and the strips it rides.
#[derive(Clone, Debug)]
pub(crate) struct Dca {
    pub(crate) id: DcaId,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) order: u32,
    pub(crate) gain: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
    pub(crate) desktop: bool,
    pub(crate) width: u32,
    pub(crate) layout: Option<Value>,
    pub(crate) targets: BTreeSet<DcaTarget>,
}

impl Dca {
    /// Apply one stored configuration value. See [`Port::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::Name => {
                if let Some(name) = value.as_str().map(String::from) {
                    self.name = name;
                }
            }
            ConfigField::Color | ConfigField::TextColor => {
                self.style.set_config(field, value);
            }
            ConfigField::Desktop => {
                if let Some(desktop) = value.as_bool() {
                    self.desktop = desktop;
                }
            }
            ConfigField::Width => {
                if let Some(width) = value.to_i64() {
                    self.width = strip_units(width);
                }
            }
            ConfigField::StripLayout => {
                self.layout = Some(value.clone());
            }
            ConfigField::Ord => {
                if let Some(ord) = value.to_i64() {
                    self.order = ord as u32;
                }
            }
            ConfigField::Gain => {
                if let Some(gain) = value.as_f64() {
                    self.gain = gain as f32;
                }
            }
            ConfigField::Mute => {
                if let Some(mute) = value.as_bool() {
                    self.mute = mute;
                }
            }
            ConfigField::Solo => {
                if let Some(solo) = value.as_bool() {
                    self.solo = solo;
                }
            }
            _ => {}
        }
    }

    #[inline]
    pub(crate) fn to_shared(&self) -> shared::Dca {
        let mut dca = shared::Dca::from_state(
            self.id,
            self.order,
            self.name.clone(),
            self.style,
            shared::State {
                gain: self.gain,
                mute: self.mute,
                solo: self.solo,
            },
            self.targets.clone(),
        );

        dca.desktop = self.desktop;
        dca.width = self.width;
        dca.layout = self.layout.clone();
        dca
    }
}

/// One source feeding a bus: a fader with a channel assignment onto the bus.
#[derive(Clone, Debug)]
pub(crate) struct BusInput {
    pub(crate) enabled: bool,
    pub(crate) gain: f32,
    pub(crate) balance: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
    pub(crate) analyze: bool,
    pub(crate) meter: Insertion,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
}

impl Default for BusInput {
    /// A link nobody has written anything about: there, and carrying nothing.
    #[inline]
    fn default() -> Self {
        Self {
            enabled: false,
            gain: 1.0,
            balance: 0.0,
            mute: false,
            solo: false,
            analyze: false,
            meter: Insertion::Unknown,
            insertion: Insertion::Unknown,
            channels: ChannelMap::AUTO,
        }
    }
}

impl BusInput {
    /// Apply one stored configuration value. See [`Port::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::Enabled => {
                if let Some(enabled) = value.as_bool() {
                    self.enabled = enabled;
                }
            }
            ConfigField::Gain => {
                if let Some(gain) = value.as_f64() {
                    self.gain = gain as f32;
                }
            }
            ConfigField::Balance => {
                if let Some(balance) = value.as_f64() {
                    self.balance = api::clamp_balance(balance as f32);
                }
            }
            ConfigField::Mute => {
                if let Some(mute) = value.as_bool() {
                    self.mute = mute;
                }
            }
            ConfigField::Solo => {
                if let Some(solo) = value.as_bool() {
                    self.solo = solo;
                }
            }
            ConfigField::Analyze => {
                if let Some(analyze) = value.as_bool() {
                    self.analyze = analyze;
                }
            }
            ConfigField::Meter => {
                if let Some(meter) = value.to_i64() {
                    self.meter = Insertion::from_stored(meter);
                }
            }
            ConfigField::Insertion => {
                if let Some(insertion) = value.to_i64() {
                    self.insertion = Insertion::from_stored(insertion);
                }
            }
            ConfigField::Channels => {
                if let Some(bits) = value.to_i64() {
                    self.channels = ChannelMap::from_bits(u16::try_from(bits).unwrap_or(0));
                }
            }
            _ => {}
        }
    }
}

impl BusInput {
    #[inline]
    pub(crate) fn to_shared(&self) -> shared::BusInput {
        shared::BusInput::new(
            self.enabled,
            shared::State {
                gain: self.gain,
                mute: self.mute,
                solo: self.solo,
            },
            self.balance,
            self.analyze,
            self.meter,
            self.insertion,
            self.channels,
        )
    }
}

/// One destination the bus mix is delivered to.
#[derive(Default, Clone, Debug)]
pub(crate) struct BusOutput {
    pub(crate) channels: ChannelMap,
}

impl BusOutput {
    #[inline]
    pub(crate) fn to_shared(&self) -> shared::BusOutput {
        shared::BusOutput {
            channels: self.channels,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Bus {
    pub(crate) id: BusId,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) order: u32,
    pub(crate) kind: Kind,
    /// **What an older desk wrote instead of a layout and a MIDI flag**, and the
    /// only thing the `buses` row itself holds. It is read once, by
    /// [`Bus::to_shared`], where `midi_enabled` is `None` because no
    /// `MidiEnabled` row was stored to say otherwise.
    pub(crate) signal: Signal,
    /// Whether this bus takes messages. `None` where nothing was ever stored,
    /// which is how a bus written before a bus had this field is told apart from
    /// one that was deliberately given `false`.
    pub(crate) midi_enabled: Option<bool>,
    pub(crate) gain: f32,
    pub(crate) balance: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
    /// The taps the bus meters at; a missing row is [`MeterTaps::DEFAULT`].
    pub(crate) meter: MeterTaps,
    pub(crate) analyze: bool,
    pub(crate) desktop: bool,
    pub(crate) width: u32,
    pub(crate) layout: Option<Value>,
    pub(crate) inputs: BTreeMap<PortId, BusInput>,
    pub(crate) outputs: BTreeMap<PortId, BusOutput>,
}

impl Bus {
    /// Apply one stored configuration value. See [`Port::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::Name => {
                if let Some(name) = value.as_str().map(String::from) {
                    self.name = name;
                }
            }
            ConfigField::Color | ConfigField::TextColor => {
                self.style.set_config(field, value);
            }
            ConfigField::Desktop => {
                if let Some(desktop) = value.as_bool() {
                    self.desktop = desktop;
                }
            }
            ConfigField::MidiEnabled => {
                if let Some(enabled) = value.as_bool() {
                    self.midi_enabled = Some(enabled);
                }
            }
            ConfigField::Width => {
                if let Some(width) = value.to_i64() {
                    self.width = strip_units(width);
                }
            }
            ConfigField::StripLayout => {
                self.layout = Some(value.clone());
            }
            ConfigField::Ord => {
                if let Some(ord) = value.to_i64() {
                    self.order = ord as u32;
                }
            }
            ConfigField::Kind => {
                if let Some(kind) = value.to_i64() {
                    self.kind = Kind::from_stored(kind);
                }
            }
            ConfigField::Gain => {
                if let Some(gain) = value.as_f64() {
                    self.gain = gain as f32;
                }
            }
            ConfigField::Mute => {
                if let Some(mute) = value.as_bool() {
                    self.mute = mute;
                }
            }
            ConfigField::Solo => {
                if let Some(solo) = value.as_bool() {
                    self.solo = solo;
                }
            }
            ConfigField::Balance => {
                if let Some(balance) = value.as_f64() {
                    self.balance = api::clamp_balance(balance as f32);
                }
            }
            ConfigField::Analyze => {
                if let Some(analyze) = value.as_bool() {
                    self.analyze = analyze;
                }
            }
            ConfigField::Meter => match MeterTaps::from_value(value) {
                Some(meter) => self.meter = meter,
                None => tracing::warn!(
                    bus = %self.id,
                    "Dropping a meter setting in a format this desk no longer reads, metering post-effects"
                ),
            },
            _ => {}
        }
    }

    /// This bus as the running model holds it, without its links.
    ///
    /// **A bus stored before it had a layout and a MIDI flag is read through
    /// its `signal`, once, and means what it meant.** A bus of notes was made
    /// with `Kind::Mono` forced on it and carried messages and nothing else, so
    /// it comes back as no audio layout with MIDI on; an audio bus comes back
    /// as the layout it was stored with and MIDI off. A bus that stored the flag
    /// is simply read, and its layout is its own.
    pub(crate) fn to_shared(&self) -> shared::Bus {
        let (kind, midi_enabled) = match self.midi_enabled {
            Some(midi_enabled) => (self.kind, midi_enabled),
            None if self.signal.is_midi() => (Kind::None, true),
            None => (self.kind, false),
        };

        let mut bus = shared::Bus::from_state(
            self.id,
            self.order,
            self.name.clone(),
            kind,
            midi_enabled,
            self.style,
            shared::State {
                gain: self.gain,
                mute: self.mute,
                solo: self.solo,
            },
            self.balance,
            self.meter,
            self.analyze,
        );

        bus.desktop = self.desktop;
        bus.width = self.width;
        bus.layout = self.layout.clone();
        bus
    }
}

/// One instantiated plugin as it was stored.
#[derive(Debug, Clone)]
pub(crate) struct Plugin {
    pub(crate) id: PluginId,
    pub(crate) kind: PluginKind,
    pub(crate) name: String,
    pub(crate) insertion: Insertion,
    pub(crate) order: u32,
    pub(crate) enabled: bool,
    pub(crate) width: api::PluginWidth,
    pub(crate) settings: BTreeMap<ConfigKey, Value>,
    pub(crate) keys: Vec<PluginKey>,
    pub(crate) ports: ChainPorts,
    pub(crate) taps: Vec<PluginTap>,
}

/// The same chain rules as the live plugin, so a stored chain can be asked where
/// a key's source stands before anything is running.
impl api::ChainPlugin for Plugin {
    #[inline]
    fn plugin_id(&self) -> PluginId {
        self.id
    }

    #[inline]
    fn insertion(&self) -> Insertion {
        self.insertion
    }

    #[inline]
    fn set_insertion(&mut self, insertion: Insertion) {
        self.insertion = insertion;
    }

    #[inline]
    fn set_order(&mut self, order: u32) {
        self.order = order;
    }
}

impl Plugin {
    #[inline]
    pub(crate) fn to_shared(&self) -> shared::Plugin {
        shared::Plugin::from_state(
            self.id,
            self.kind,
            shared::StoredPlugin {
                name: self.name.clone(),
                insertion: self.insertion,
                order: self.order,
                enabled: self.enabled,
                width: self.width,
                settings: self.settings.clone(),
                keys: self.keys.clone(),
                ports: self.ports,
                taps: self.taps.clone(),
            },
        )
    }
}

/// A recording track as it was stored, and the takes on it.
#[derive(Clone, Debug)]
pub(crate) struct Track {
    pub(crate) id: TrackId,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) order: u32,
    pub(crate) target: Option<TrackTarget>,
    pub(crate) insertion: Insertion,
    pub(crate) playback_insertion: Insertion,
    pub(crate) audio_layout: api::TrackAudioLayout,
    pub(crate) channels: ChannelMap,
    pub(crate) feed: Option<api::TrackFeed>,
    pub(crate) fold: api::Fold,
    pub(crate) capture: api::TrackCapture,
    pub(crate) armed: bool,
    pub(crate) gain: f32,
    pub(crate) muted: bool,
    pub(crate) soloed: bool,
    pub(crate) height: u32,
    pub(crate) snippets: BTreeMap<SnippetId, Snippet>,
}

impl Track {
    /// Apply one stored configuration value. See [`Port::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::Name => {
                if let Some(name) = value.as_str().map(String::from) {
                    self.name = name;
                }
            }
            ConfigField::Color | ConfigField::TextColor => {
                self.style.set_config(field, value);
            }
            ConfigField::Height => {
                if let Some(height) = value.to_i64() {
                    self.height = height.clamp(0, i64::from(u32::MAX)) as u32;
                }
            }
            ConfigField::Ord => {
                if let Some(ord) = value.to_i64() {
                    self.order = ord as u32;
                }
            }
            ConfigField::Insertion => {
                if let Some(insertion) = value.to_i64() {
                    self.insertion = Insertion::from_stored(insertion);
                }
            }
            ConfigField::AudioLayout => {
                if let Some(layout) = value.to_i64().and_then(api::TrackAudioLayout::from_stored) {
                    self.audio_layout = layout;
                }
            }
            ConfigField::PlaybackInsertion => {
                if let Some(insertion) = value.to_i64() {
                    self.playback_insertion = Insertion::from_stored(insertion);
                }
            }
            ConfigField::Channels => {
                if let Some(bits) = value.to_i64() {
                    self.channels = ChannelMap::from_bits(u16::try_from(bits).unwrap_or(0));
                }
            }
            ConfigField::FeedInsertion => {
                if let Some(insertion) = value.to_i64()
                    && let Some(feed) = &mut self.feed
                {
                    feed.insertion = Insertion::from_stored(insertion);
                }
            }
            ConfigField::Fold => {
                if let Some(fold) = value.to_i64() {
                    self.fold = api::Fold::from_stored(fold);
                }
            }
            ConfigField::Capture => {
                if let Some(capture) = value.to_i64() {
                    self.capture = api::TrackCapture::from_stored(capture);
                }
            }
            ConfigField::Armed => {
                if let Some(armed) = value.as_bool() {
                    self.armed = armed;
                }
            }
            ConfigField::Gain => {
                if let Some(gain) = value.as_f64() {
                    self.gain = gain as f32;
                }
            }
            ConfigField::Mute => {
                if let Some(muted) = value.as_bool() {
                    self.muted = muted;
                }
            }
            ConfigField::Solo => {
                if let Some(soloed) = value.as_bool() {
                    self.soloed = soloed;
                }
            }
            _ => {}
        }
    }

    #[inline]
    pub(crate) fn to_shared(&self) -> shared::Track {
        shared::Track::from_state(
            self.id,
            self.order,
            self.name.clone(),
            self.style,
            self.target,
            self.insertion,
            self.playback_insertion,
            self.audio_layout,
            self.channels,
            self.feed,
            self.fold,
            self.capture,
            shared::TrackState {
                armed: self.armed,
                gain: self.gain,
                muted: self.muted,
                soloed: self.soloed,
            },
            self.height,
            self.snippets
                .iter()
                .map(|(&id, s)| (id, s.to_shared()))
                .collect(),
        )
    }
}

/// One take as it was stored.
#[derive(Clone, Debug)]
pub(crate) struct Snippet {
    pub(crate) id: SnippetId,
    pub(crate) at: u64,
    pub(crate) ord: u32,
    pub(crate) muted: bool,
    pub(crate) name: String,
    /// None means the collection was missing or rejected; the load drops the take.
    pub(crate) parts: Option<Vec<shared::Part>>,
}

/// A project as it was stored: what it is called, when it was saved, the folder
/// it is filed in, and the whole tracks state it holds.
///
/// Its lanes are the same [`Track`] a live lane is loaded through, because a
/// project is a copy of the live tables and reading it back is the same reading.
#[derive(Clone, Debug)]
pub(crate) struct Project {
    pub(crate) id: ProjectId,
    pub(crate) name: String,
    pub(crate) saved: u64,
    pub(crate) folder: String,
    pub(crate) tracks: BTreeMap<TrackId, Track>,
}

impl Project {
    /// Apply one stored configuration value. See [`Port::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::Name => {
                if let Some(name) = value.as_str().map(String::from) {
                    self.name = name;
                }
            }
            ConfigField::Saved => {
                if let Some(saved) = value.to_i64() {
                    self.saved = saved.max(0) as u64;
                }
            }
            ConfigField::Folder => {
                if let Some(folder) = value.as_str().map(String::from) {
                    self.folder = folder;
                }
            }
            _ => {}
        }
    }

    #[inline]
    pub(crate) fn to_shared(&self) -> shared::Project {
        let mut tracks = self.tracks.values().collect::<Vec<_>>();
        tracks.sort_by_key(|track| (track.order, track.id));
        shared::Project::of(
            self.id,
            self.name.clone(),
            self.saved,
            self.folder.clone(),
            tracks
                .into_iter()
                .map(|t| shared::StoredTrack::of(&t.to_shared()))
                .collect(),
        )
    }
}

/// One recording as it was stored.
#[derive(Clone, Debug)]
pub(crate) struct Recording {
    pub(crate) id: RecordingId,
    pub(crate) file: String,
    pub(crate) rate: u32,
    pub(crate) signal: api::Signal,
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    pub(crate) frames: u64,
    pub(crate) started: u64,
    pub(crate) name: String,
    pub(crate) folder: String,
    pub(crate) project: Option<ProjectId>,
    pub(crate) removed: bool,
    pub(crate) notes_edited: u64,
    pub(crate) unfinished: bool,
    pub(crate) history: Vec<api::RecordingHistoryEntry>,
}

impl Recording {
    /// Apply one stored configuration value. See [`Port::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::File => {
                if let Some(file) = value.as_str().map(String::from) {
                    self.file = file;
                }
            }
            ConfigField::Rate => {
                if let Some(rate) = value.to_i64() {
                    self.rate = rate.clamp(0, i64::from(u32::MAX)) as u32;
                }
            }
            ConfigField::Signal => {
                if let Some(signal) = value.to_i64() {
                    self.signal = api::Signal::from_stored(signal);
                }
            }
            ConfigField::Channels => {
                if let Some(channels) = value.to_i64() {
                    self.channels = channels.clamp(0, i64::from(u8::MAX)) as u8;
                }
            }
            ConfigField::Format => {
                if let Some(format) = value.to_i64() {
                    self.format = api::SampleFormat::from_stored(format);
                }
            }
            ConfigField::Frames => {
                if let Some(frames) = value.to_i64() {
                    self.frames = frames.max(0) as u64;
                }
            }
            ConfigField::Started => {
                if let Some(started) = value.to_i64() {
                    self.started = started.max(0) as u64;
                }
            }
            ConfigField::Name => {
                if let Some(name) = value.as_str().map(String::from) {
                    self.name = name;
                }
            }
            ConfigField::Folder => {
                if let Some(folder) = value.as_str().map(String::from) {
                    self.folder = folder;
                }
            }
            ConfigField::Project => {
                if let Some(project) = value.as_str().and_then(|p| p.parse().ok()) {
                    self.project = Some(project);
                }
            }
            ConfigField::Removed => {
                if let Some(removed) = value.as_bool() {
                    self.removed = removed;
                }
            }
            ConfigField::NotesEdited => {
                if let Some(at) = value.to_i64() {
                    self.notes_edited = at.max(0) as u64;
                }
            }
            ConfigField::Unfinished => {
                if let Some(unfinished) = value.as_bool() {
                    self.unfinished = unfinished;
                }
            }
            _ => {}
        }
    }

    #[inline]
    pub(crate) fn to_shared(&self) -> shared::Recording {
        shared::Recording {
            id: self.id,
            file: self.file.clone(),
            rate: self.rate,
            signal: self.signal,
            channels: self.channels,
            format: self.format,
            frames: self.frames,
            started: self.started,
            revision: 0,
            name: self.name.clone(),
            folder: self.folder.clone(),
            project: self.project,
            removed: self.removed,
            notes_edited: self.notes_edited,
            unfinished: self.unfinished,
            history: self.history.clone(),
        }
    }
}

impl Snippet {
    /// Apply one stored configuration value. See [`Port::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::At => {
                if let Some(at) = value.to_i64() {
                    self.at = at.max(0) as u64;
                }
            }
            ConfigField::Parts => self.parts = api::parts::decode(value),
            ConfigField::Ord => {
                if let Some(ord) = value.to_i64() {
                    self.ord = ord.clamp(0, i64::from(u32::MAX)) as u32;
                }
            }
            ConfigField::Mute => {
                if let Some(muted) = value.as_bool() {
                    self.muted = muted;
                }
            }
            ConfigField::Name => {
                if let Some(name) = value.as_str().map(String::from) {
                    self.name = name;
                }
            }
            _ => {}
        }
    }

    pub(crate) fn to_shared(&self) -> shared::Snippet {
        shared::Snippet {
            id: self.id,
            at: self.at,
            ord: self.ord,
            muted: self.muted,
            recording: false,
            parts: self.parts.clone().unwrap_or_default(),
            name: self.name.clone(),
        }
    }
}

/// A persistent link between a livemix port and an external PipeWire port.
#[derive(Clone, Debug)]
pub(crate) struct GraphLink {
    pub(crate) id: GraphLinkId,
    pub(crate) port: PortId,
    pub(crate) target: api::LinkTarget,
    pub(crate) direction: Direction,
    pub(crate) rule: Rule,
    pub(crate) enabled: bool,
    pub(crate) exclusive: bool,
}

impl GraphLink {
    #[inline]
    pub(crate) fn to_shared(&self) -> shared::GraphLink {
        shared::GraphLink {
            port: self.port,
            target: self.target,
            direction: self.direction,
            rule: self.rule.clone(),
            enabled: self.enabled,
            exclusive: self.exclusive,
            failed: false,
            links_itself: false,
            also_linked: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{
        BusId, Carries, Color, ConfigField, Kind, MeterTaps, RecordingId, Signal, SnippetId, Style,
        Value,
    };

    use super::{Bus, Config, Snippet};

    /// A stored bus with nothing said about it, which is what the `buses` row
    /// alone leaves standing.
    fn stored_bus(signal: Signal) -> Bus {
        Bus {
            id: BusId::new(3),
            signal,
            midi_enabled: None,
            name: String::new(),
            style: Style::default(),
            order: 0,
            kind: Kind::Unknown,
            gain: 1.0,
            balance: 0.0,
            mute: false,
            solo: false,
            meter: MeterTaps::DEFAULT,
            analyze: false,
            desktop: false,
            width: api::STRIP_UNITS,
            layout: None,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
        }
    }

    /// **A bus stored before it had a layout and a MIDI flag still carries what
    /// it carried.** A bus of notes was made with `Kind::Mono` forced on it and
    /// carried messages and nothing else, so it has to come back with no audio
    /// layout rather than claiming the audio channel that forcing left behind -
    /// otherwise its strip would grow an audio band it never had. An audio bus
    /// keeps the layout it stored, with MIDI off.
    #[test]
    fn a_bus_of_the_older_shape_carries_what_its_signal_meant() {
        let kind = |kind: Kind| Value::i64(kind.to_stored());

        let mut notes = stored_bus(Signal::Midi);
        notes.set_config(ConfigField::Kind.key(), &kind(Kind::Mono));
        let notes = notes.to_shared();

        assert_eq!(notes.kind, Kind::None);
        assert!(notes.midi_enabled);
        assert_eq!(
            notes.carries,
            Carries {
                audio: false,
                events: true
            }
        );

        let mut samples = stored_bus(Signal::Audio);
        samples.set_config(ConfigField::Kind.key(), &kind(Kind::Stereo));
        let samples = samples.to_shared();

        assert_eq!(samples.kind, Kind::Stereo);
        assert!(!samples.midi_enabled);
        assert_eq!(
            samples.carries,
            Carries {
                audio: true,
                events: false
            }
        );
    }

    /// **A bus that stored the pair is read as it stands**, and the retired
    /// column is not consulted at all - so the two answers are independent in
    /// both directions: a stereo bus may take notes as well, and a bus may be
    /// left carrying nothing, which is allowed and greys rather than refused.
    #[test]
    fn a_stored_midi_flag_answers_for_a_bus_over_its_signal() {
        let kind = |kind: Kind| Value::i64(kind.to_stored());

        let mut both = stored_bus(Signal::Audio);
        both.set_config(ConfigField::Kind.key(), &kind(Kind::Stereo));
        both.set_config(ConfigField::MidiEnabled.key(), &Value::from(true));
        let both = both.to_shared();

        assert_eq!(both.kind, Kind::Stereo);
        assert!(both.midi_enabled);
        assert_eq!(
            both.carries,
            Carries {
                audio: true,
                events: true
            }
        );

        let mut neither = stored_bus(Signal::Midi);
        neither.set_config(ConfigField::Kind.key(), &kind(Kind::None));
        neither.set_config(ConfigField::MidiEnabled.key(), &Value::from(false));
        let neither = neither.to_shared();

        assert_eq!(neither.kind, Kind::None);
        assert!(!neither.midi_enabled);
        assert!(neither.carries.is_empty());
    }

    /// A stored take with nothing said about it, which is what the `snippets`
    /// row alone leaves standing.
    fn stored() -> Snippet {
        Snippet {
            id: SnippetId::new(1),
            at: 0,
            ord: 0,
            muted: false,
            name: String::new(),
            parts: None,
        }
    }

    /// Scalar fields alone do not supply a supported parts collection.
    #[test]
    fn a_take_without_a_parts_envelope_is_not_reconstructed() {
        let mut snippet = stored();

        snippet.set_config(ConfigField::At.key(), &Value::i64(1_000));
        snippet.set_config(ConfigField::Offset.key(), &Value::i64(64));
        snippet.set_config(ConfigField::Len.key(), &Value::i64(4_096));

        assert!(snippet.parts.is_none());
    }

    /// The whole collection preserves order, overlap and independent fade shapes.
    #[test]
    fn a_take_of_two_parts_keeps_its_overlap() {
        let first = RecordingId::new(7);
        let second = RecordingId::new(9);

        let mut snippet = stored();
        let mut parts = vec![
            api::parts::whole(first, 64, 4_000),
            api::parts::whole(second, 128, 5_000),
        ];
        parts[1].start = 3_000;
        parts[1].shape = api::FadeShape::Linear;
        let value = api::parts::encode(&parts).unwrap();
        snippet.set_config(ConfigField::Parts.key(), &value);

        let shared = snippet.to_shared();
        assert_eq!(shared.parts, parts);

        let [a, b] = &shared.parts[..] else {
            panic!("expected two parts, got {}", shared.parts.len());
        };

        assert_eq!(a.recording_id, first);
        assert_eq!(b.recording_id, second);
        assert_eq!(b.shape, api::FadeShape::Linear);

        assert_eq!(shared.len(), 8_000);
        assert_eq!(a.end().saturating_sub(b.start), 1_000);
    }

    /// **Everything the shipped desk comes up with wears a colour of its own**,
    /// the main bus and the main output included, and they are coloured the
    /// same way a strip added later is.
    #[test]
    fn the_shipped_desk_colours_every_strip_on_it() {
        let config = Config::default_desk();

        for port in &config.ports {
            assert_ne!(
                port.style.color,
                Color::EMPTY,
                "port {} has no colour",
                port.name
            );
        }

        for bus in config.buses.values() {
            assert_ne!(
                bus.style.color,
                Color::EMPTY,
                "bus {} has no colour",
                bus.name
            );
        }
    }
}
