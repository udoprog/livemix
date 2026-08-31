use std::collections::{BTreeMap, BTreeSet};

use api::{
    BusId, ChainHost, Channel, ChannelMap, ConfigField, ConfigKey, DcaId, DcaTarget, Direction,
    GraphLinkId, Insertion, Kind, MidiMeter, PluginId, PluginKind, PluginTap, Polarity, PortId,
    RecordingId, Rule, SessionId, Sidechain, Signal, SnippetId, Style, TrackId, TrackTarget, Value,
    ValueExt,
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
}

/// How many channels a fresh livemix ships with.
const CHANNELS: u64 = 4;

impl Config {
    /// The least a configuration can be: the session that always exists, and the
    /// `main` bus everything is eventually mixed into.
    pub(crate) fn new() -> Self {
        let mut config = Self {
            config: BTreeMap::new(),
            sessions: BTreeMap::from([(SessionId::DEFAULT, Session::default_session())]),
            // Nothing, which is what "never arranged" is: the surface a session
            // comes up with is the one livemix ships, and it is the client that
            // knows what that is. A seeded `layout` row would say the opposite:
            // arranged, into an empty workspace.
            session_config: BTreeMap::new(),
            ports: Vec::new(),
            buses: BTreeMap::new(),
            dcas: BTreeMap::new(),
            graph_links: Vec::new(),
            plugins: BTreeMap::new(),
            // Nothing. A mixer that has recorded nothing has no tracks, and a
            // seeded one would be a lane on screen that nobody asked for and
            // that names a strip this default configuration does not have.
            tracks: BTreeMap::new(),
            recordings: BTreeMap::new(),
        };

        let main_bus_id = BusId::random();

        let main = Bus {
            id: main_bus_id,
            name: String::from("main"),
            style: Style::default(),
            order: 0,
            kind: Kind::Stereo,
            // The desk livemix ships with is an audio desk; see the main output
            // port beside this.
            signal: Signal::Audio,
            gain: 1.0,
            balance: 0.0,
            mute: false,
            solo: false,
            solo_safe: false,
            meter: Insertion::PostFaderEffects,
            analyze: false,
            // **The main bus is the one thing livemix ships offered to the
            // desktop.** A mixer nobody has arranged is a mixer whose main
            // output is the only thing a panel could sensibly stand for, and
            // a volume widget that starts empty is one nothing tells you how
            // to fill.
            desktop: true,
            midi: MidiMeter::Auto,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
        };

        config.buses.insert(main_bus_id, main);
        config
    }

    /// The desk a freshly initialised livemix comes up with: four mono input
    /// channels, each in a colour of its own, summed into the `main` bus and
    /// delivered from there to a stereo `main` output.
    pub(crate) fn default_desk() -> Self {
        let mut config = Self::new();

        // The bus [`Config::new`] just put there, taken by reference so that
        // what the desk is wired into stays the one bus rather than a second
        // one named the same.
        let main = config
            .buses
            .values_mut()
            .next()
            .expect("`Config::new` puts the main bus there");

        // The one place the mix leaves for. Stereo, because that is what the
        // main bus is and a narrower destination would fold the mix on the way
        // out of a desk nobody has configured yet.
        let main_out_id = PortId::random();

        let mut ports = vec![Port {
            direction: Direction::Output,
            id: main_out_id,
            order: 0,
            channel: Channel::Mono,
            kind: Kind::Stereo,
            // The desk livemix ships with is an audio desk. A MIDI channel is
            // something you add, not something you find already there.
            signal: Signal::Audio,
            style: Style::default(),
            name: String::from("main"),
            gain: 1.0,
            trim: 1.0,
            polarity: Polarity::FLAT,
            balance: 0.0,
            mute: false,
            solo: false,
            solo_safe: false,
            analyze: false,
            meter: Insertion::PostFaderEffects,
            monitor: false,
            desktop: false,
            device: false,
            midi: MidiMeter::Auto,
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
                // **Stereo, like the bus they feed and the output it leaves
                // by.** They were mono, which made the shipped desk one that
                // folds: a stereo source patched into `Ch 1` arrived summed,
                // and the first thing anybody had to learn was how to widen a
                // channel. Nothing on a modern desktop is mono by default —
                // a browser, a player, a game are all two channels — so the
                // width that costs nothing to narrow is the better default,
                // and narrowing is one press on the strip's own layout.
                kind: Kind::Stereo,
                signal: Signal::Audio,
                style,
                name: format!("Ch {}", i + 1),
                gain: 1.0,
                trim: 1.0,
                polarity: Polarity::FLAT,
                balance: 0.0,
                mute: false,
                solo: false,
                solo_safe: false,
                analyze: false,
                meter: Insertion::PostFaderEffects,
                monitor: false,
                desktop: false,
                device: false,
                midi: MidiMeter::Auto,
                // Wired through the bus rather than straight to the output: a
                // direct out has no fader of its own and no place in the mix,
                // which is the opposite of what a channel strip is for.
                outputs: BTreeMap::new(),
            });

            // `ChannelMap::AUTO` on both sides of the bus, so a channel widened
            // later follows the layout instead of keeping a map that was drawn
            // for the width it used to have.
            main.inputs.insert(
                id,
                BusInput {
                    enabled: true,
                    gain: 1.0,
                    balance: 0.0,
                    mute: false,
                    solo: false,
                    solo_safe: false,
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
                if let Some(name) = value.as_string() {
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
    pub(crate) signal: Signal,
    pub(crate) style: Style,
    pub(crate) name: String,
    pub(crate) gain: f32,
    pub(crate) trim: f32,
    pub(crate) polarity: Polarity,
    pub(crate) balance: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
    pub(crate) solo_safe: bool,
    pub(crate) analyze: bool,
    pub(crate) meter: Insertion,
    pub(crate) monitor: bool,
    pub(crate) desktop: bool,
    pub(crate) device: bool,
    pub(crate) midi: MidiMeter,
    pub(crate) outputs: BTreeMap<PortId, shared::PortOutput>,
}

impl Port {
    /// Apply one stored configuration value.
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::Name => {
                if let Some(name) = value.as_string() {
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
            // Stored as an integer the way every other small enum here is,
            // and a value of the wrong shape leaves `Auto` standing rather
            // than turning a meter off nobody asked to turn off.
            ConfigField::Midi => {
                if let Some(midi) = value.as_i64() {
                    self.midi = MidiMeter::from_stored(midi);
                }
            }
            // Read as off on anything that is not a MIDI input, for the
            // reason a monitor is read as off on an input: a row carrying the
            // flag anyway is kept and ignored rather than making a control port
            // out of something with no messages to carry.
            // Read the way a monitor on an input is, and for the same reason: a
            // device node describes itself to the desktop as a sink or a source,
            // which a MIDI port is neither of. A row carrying the flag anyway
            // stays stored and is read as off. See `shared::Port::set_config`,
            // which refuses to *set* it for the same reason.
            ConfigField::Device => {
                if let Some(device) = value.as_bool()
                    && !self.signal.is_midi()
                {
                    self.device = device;
                }
            }
            // Everything that used to be a column, read back the same way: a
            // value of the wrong shape leaves the default standing, which is
            // what makes a database written by a newer build readable and a
            // hand-edited row survivable.
            ConfigField::Ord => {
                if let Some(ord) = value.as_i64() {
                    self.order = ord as u32;
                }
            }
            ConfigField::Kind => {
                if let Some(kind) = value.as_i64() {
                    self.kind = Kind::from_stored(kind);
                }
            }
            ConfigField::Trim => {
                if let Some(trim) = value.as_f64() {
                    self.trim = api::clamp_trim(trim as f32);
                }
            }
            // Only an input port has anything ahead of its fader for a polarity
            // to sit at, so a row carrying one on an output is read as flat —
            // the same reading `monitor` gets on the other side.
            ConfigField::Polarity => {
                if let Some(bits) = value.as_i64()
                    && self.direction == Direction::Input
                {
                    // A value that does not fit is a corrupt row rather than a
                    // reason to fail the load; it reads as inverting nothing.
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
            ConfigField::SoloSafe => {
                if let Some(solo_safe) = value.as_bool() {
                    self.solo_safe = solo_safe;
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
            ConfigField::Meter => {
                if let Some(meter) = value.as_i64() {
                    self.meter = Insertion::from_stored(meter);
                }
            }
            // A monitor is somewhere a signal leaves for, so the flag means
            // nothing on an input port; a row that carries one anyway is read as
            // off rather than becoming a monitor nothing can hear.
            ConfigField::Monitor => {
                if let Some(monitor) = value.as_bool()
                    && self.direction == Direction::Output
                {
                    self.monitor = monitor;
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
            self.signal,
            self.style,
            shared::State {
                gain: self.gain,
                mute: self.mute,
                solo: self.solo,
                solo_safe: self.solo_safe,
            },
            self.trim,
            self.polarity,
            self.balance,
            self.analyze,
            self.meter,
            self.monitor,
        );

        // Carried across rather than passed in: `from_state` takes what a port
        // is *mixed* as, and none of these is that — a direct out is a row in a
        // table of its own, and the two flags are how the port meets the
        // desktop rather than how it is mixed.
        port.outputs = self.outputs.iter().map(|(&to, &o)| (to, o)).collect();
        port.desktop = self.desktop;
        port.device = self.device;
        port.midi = self.midi;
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
    pub(crate) solo_safe: bool,
    pub(crate) desktop: bool,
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
                if let Some(name) = value.as_string() {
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
            // A DCA carries no signal, so it has neither a width nor anything to
            // meter, analyze or balance: what is left is a fader and a name.
            ConfigField::Ord => {
                if let Some(ord) = value.as_i64() {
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
            ConfigField::SoloSafe => {
                if let Some(solo_safe) = value.as_bool() {
                    self.solo_safe = solo_safe;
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
                solo_safe: self.solo_safe,
            },
            self.targets.clone(),
        );

        // Keyed rather than columned; see `Port::to_shared`.
        dca.desktop = self.desktop;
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
    pub(crate) solo_safe: bool,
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
            solo_safe: false,
            analyze: false,
            meter: Insertion::Unknown,
            insertion: Insertion::Unknown,
            // **`AUTO`, not `NONE`.** Zero is the never-written sentinel here,
            // and it means "unset" rather than "assigns nothing" — a route
            // nobody has mapped folds naturally, where `NONE` is a route
            // somebody has explicitly silenced.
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
            ConfigField::SoloSafe => {
                if let Some(solo_safe) = value.as_bool() {
                    self.solo_safe = solo_safe;
                }
            }
            ConfigField::Analyze => {
                if let Some(analyze) = value.as_bool() {
                    self.analyze = analyze;
                }
            }
            ConfigField::Meter => {
                if let Some(meter) = value.as_i64() {
                    self.meter = Insertion::from_stored(meter);
                }
            }
            ConfigField::Insertion => {
                if let Some(insertion) = value.as_i64() {
                    self.insertion = Insertion::from_stored(insertion);
                }
            }
            ConfigField::Channels => {
                if let Some(bits) = value.as_i64() {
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
                solo_safe: self.solo_safe,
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
    pub(crate) signal: Signal,
    pub(crate) gain: f32,
    pub(crate) balance: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
    pub(crate) solo_safe: bool,
    pub(crate) meter: Insertion,
    pub(crate) analyze: bool,
    pub(crate) desktop: bool,
    pub(crate) midi: MidiMeter,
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
                if let Some(name) = value.as_string() {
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
            // Stored as an integer the way every other small enum here is,
            // and a value of the wrong shape leaves `Auto` standing rather
            // than turning a meter off nobody asked to turn off.
            ConfigField::Midi => {
                if let Some(midi) = value.as_i64() {
                    self.midi = MidiMeter::from_stored(midi);
                }
            }
            // A bus is a mix rather than a place in the graph, so it has no
            // channel, no trim, no polarity and no monitor: everything else a
            // port keeps, it keeps.
            ConfigField::Ord => {
                if let Some(ord) = value.as_i64() {
                    self.order = ord as u32;
                }
            }
            ConfigField::Kind => {
                if let Some(kind) = value.as_i64() {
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
            ConfigField::SoloSafe => {
                if let Some(solo_safe) = value.as_bool() {
                    self.solo_safe = solo_safe;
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
            ConfigField::Meter => {
                if let Some(meter) = value.as_i64() {
                    self.meter = Insertion::from_stored(meter);
                }
            }
            _ => {}
        }
    }

    /// This bus as the running model holds it, without its links.
    pub(crate) fn to_shared(&self) -> shared::Bus {
        let mut bus = shared::Bus::from_state(
            self.id,
            self.order,
            self.name.clone(),
            self.kind,
            self.signal,
            self.style,
            shared::State {
                gain: self.gain,
                mute: self.mute,
                solo: self.solo,
                solo_safe: self.solo_safe,
            },
            self.balance,
            self.meter,
            self.analyze,
        );

        bus.desktop = self.desktop;
        bus.midi = self.midi;
        bus
    }
}

/// One instantiated plugin as it was stored.
#[derive(Debug, Clone)]
pub(crate) struct Plugin {
    pub(crate) id: PluginId,
    pub(crate) kind: PluginKind,
    pub(crate) insertion: Insertion,
    pub(crate) order: u32,
    pub(crate) enabled: bool,
    pub(crate) settings: BTreeMap<ConfigKey, Value>,
    pub(crate) sidechain: Sidechain,
    pub(crate) output: u8,
    pub(crate) in_chain: bool,
    pub(crate) taps: Vec<PluginTap>,
}

impl Plugin {
    #[inline]
    pub(crate) fn to_shared(&self) -> shared::Plugin {
        shared::Plugin::from_state(
            self.id,
            self.kind,
            self.insertion,
            self.order,
            self.enabled,
            self.settings.clone(),
            self.sidechain,
            self.output,
            self.in_chain,
            self.taps.clone(),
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
    pub(crate) channels: ChannelMap,
    pub(crate) feed: Option<api::TrackFeed>,
    pub(crate) fold: api::Fold,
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
                if let Some(name) = value.as_string() {
                    self.name = name;
                }
            }
            ConfigField::Color | ConfigField::TextColor => {
                self.style.set_config(field, value);
            }
            ConfigField::Height => {
                if let Some(height) = value.as_i64() {
                    self.height = height.clamp(0, i64::from(u32::MAX)) as u32;
                }
            }
            // Everything that used to be a column, read back the same way a
            // strip's is: a value of the wrong shape leaves the default
            // standing rather than failing the load.
            ConfigField::Ord => {
                if let Some(ord) = value.as_i64() {
                    self.order = ord as u32;
                }
            }
            ConfigField::Insertion => {
                if let Some(insertion) = value.as_i64() {
                    self.insertion = Insertion::from_stored(insertion);
                }
            }
            ConfigField::Channels => {
                if let Some(bits) = value.as_i64() {
                    // A value that does not fit is a corrupt row rather than a
                    // reason to fail the load; it reads as the natural fold,
                    // which is what an unset map means everywhere else.
                    self.channels = ChannelMap::from_bits(u16::try_from(bits).unwrap_or(0));
                }
            }
            // The feed's own tap point, which is keyed while the feed's *target*
            // stays columned; see the `tracks` table. A row that arrives for a
            // lane with no feed has nothing to sit on, which is the same reading
            // a feed whose strip has gone already gets.
            ConfigField::FeedInsertion => {
                if let Some(insertion) = value.as_i64()
                    && let Some(feed) = &mut self.feed
                {
                    feed.insertion = Insertion::from_stored(insertion);
                }
            }
            ConfigField::Fold => {
                if let Some(fold) = value.as_i64() {
                    self.fold = api::Fold::from_stored(fold);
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
            // The lane's own mute and solo, not the tapped strip's; see
            // `api::SetTrackStateRequest`.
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
            self.channels,
            self.feed,
            self.fold,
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

/// The most parts one take is read as having. A take is one part or a handful;
/// this is only here so that a row naming `part[4000000000]` cannot ask for a
/// table that size.
const MAX_PARTS: usize = 64;

/// One part of a take as it was stored, under `part[0].offset` and its
/// fellows. See [`shared::Part`].
#[derive(Clone, Debug, Default)]
pub(crate) struct Part {
    pub(crate) recording_id: Option<RecordingId>,
    pub(crate) start: u64,
    pub(crate) offset: u64,
    pub(crate) len: u64,
    pub(crate) fade_in: u64,
    pub(crate) fade_out: u64,
    pub(crate) shape: api::FadeShape,
    pub(crate) fade_shape: api::FadeShape,
}

/// One take as it was stored.
///
/// **The old shape is still read.** A take written before a take could play
/// more than one recording has its stretch in `offset` and `len` and its
/// recording in the `snippets` row, and no `part[..]` rows at all -- so that is
/// what it comes back as: one part, playing what it always played. Dropping
/// those rows would be dropping somebody's takes, which is not the same kind of
/// thing as dropping a stored setting.
#[derive(Clone, Debug)]
pub(crate) struct Snippet {
    pub(crate) id: SnippetId,
    pub(crate) recording_id: RecordingId,
    pub(crate) at: u64,
    pub(crate) offset: u64,
    pub(crate) len: u64,
    pub(crate) ord: u32,
    pub(crate) muted: bool,
    /// What it plays, where the rows say so. Empty for a take of the older
    /// shape, which `to_shared` reads as the one part it is.
    pub(crate) parts: Vec<Part>,
}

/// One recording as it was stored.
#[derive(Clone, Debug)]
pub(crate) struct Recording {
    pub(crate) id: RecordingId,
    pub(crate) file: String,
    pub(crate) rate: u32,
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    pub(crate) frames: u64,
    pub(crate) started: u64,
}

impl Recording {
    /// Apply one stored configuration value. See [`Port::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::File => {
                if let Some(file) = value.as_string() {
                    self.file = file;
                }
            }
            ConfigField::Rate => {
                if let Some(rate) = value.as_i64() {
                    self.rate = rate.clamp(0, i64::from(u32::MAX)) as u32;
                }
            }
            ConfigField::Channels => {
                if let Some(channels) = value.as_i64() {
                    self.channels = channels.clamp(0, i64::from(u8::MAX)) as u8;
                }
            }
            ConfigField::Format => {
                if let Some(format) = value.as_i64() {
                    self.format = api::SampleFormat::from_stored(format);
                }
            }
            ConfigField::Frames => {
                if let Some(frames) = value.as_i64() {
                    self.frames = frames.max(0) as u64;
                }
            }
            ConfigField::Started => {
                if let Some(started) = value.as_i64() {
                    self.started = started.max(0) as u64;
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
            channels: self.channels,
            format: self.format,
            frames: self.frames,
            started: self.started,
        }
    }
}

impl Snippet {
    /// Apply one stored configuration value. See [`Port::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
        // **What the take plays, a part at a time**: `part[0].offset` and its
        // fellows. Taken before the fields below, which are the older shape of
        // the same facts and are still read for a take written then.
        if let [
            api::ConfigSegment::Field(ConfigField::Part),
            api::ConfigSegment::Index(at),
            api::ConfigSegment::Field(field),
        ] = key.as_slice()
        {
            self.set_part(*at, *field, value);
            return;
        }

        let Some(field) = ConfigField::from_key(&key) else {
            return;
        };

        match field {
            ConfigField::At => {
                if let Some(at) = value.as_i64() {
                    self.at = at.max(0) as u64;
                }
            }
            ConfigField::Offset => {
                if let Some(offset) = value.as_i64() {
                    self.offset = offset.max(0) as u64;
                }
            }
            ConfigField::Len => {
                if let Some(len) = value.as_i64() {
                    self.len = len.max(0) as u64;
                }
            }
            ConfigField::Ord => {
                if let Some(ord) = value.as_i64() {
                    self.ord = ord.clamp(0, i64::from(u32::MAX)) as u32;
                }
            }
            ConfigField::Mute => {
                if let Some(muted) = value.as_bool() {
                    self.muted = muted;
                }
            }
            _ => {}
        }
    }

    /// One field of one part, grown to fit: the rows arrive in whatever order
    /// the query hands them over, so a part is made where it is first named
    /// rather than in a pass of its own.
    fn set_part(&mut self, at: usize, field: ConfigField, value: &Value) {
        // A ceiling, so a row naming a part far out of range cannot make a
        // table of millions of empty ones.
        if at >= MAX_PARTS {
            return;
        }

        if self.parts.len() <= at {
            self.parts.resize_with(at + 1, Part::default);
        }

        let Some(part) = self.parts.get_mut(at) else {
            return;
        };

        match field {
            ConfigField::Recording => {
                part.recording_id = value.as_string().and_then(|id| id.parse().ok());
            }
            ConfigField::Start => {
                if let Some(start) = value.as_i64() {
                    part.start = start.max(0) as u64;
                }
            }
            ConfigField::Offset => {
                if let Some(offset) = value.as_i64() {
                    part.offset = offset.max(0) as u64;
                }
            }
            ConfigField::Len => {
                if let Some(len) = value.as_i64() {
                    part.len = len.max(0) as u64;
                }
            }
            ConfigField::FadeIn => {
                if let Some(frames) = value.as_i64() {
                    part.fade_in = frames.max(0) as u64;
                }
            }
            ConfigField::FadeOut => {
                if let Some(frames) = value.as_i64() {
                    part.fade_out = frames.max(0) as u64;
                }
            }
            // **A part written before the fades had a curve of their own reads
            // forward.** One `shape` governed both the seam into a part and that
            // part's end fades, so the fade curve starts as whatever the seam
            // says and is overwritten below where a stored value exists. Without
            // this every take on every desk would quietly change how its ends
            // travel the first time it was loaded.
            ConfigField::Shape => {
                if let Some(shape) = value
                    .as_string()
                    .as_deref()
                    .and_then(api::FadeShape::of_key)
                {
                    part.shape = shape;
                    part.fade_shape = shape;
                }
            }
            ConfigField::FadeShape => {
                if let Some(shape) = value
                    .as_string()
                    .as_deref()
                    .and_then(api::FadeShape::of_key)
                {
                    part.fade_shape = shape;
                }
            }
            _ => {}
        }
    }

    pub(crate) fn to_shared(&self) -> shared::Snippet {
        // Every part that named a recording, in the order the rows numbered
        // them. A part naming none is a row this build could not read, and is
        // dropped rather than played as silence.
        let mut parts = self
            .parts
            .iter()
            .filter_map(|part| {
                Some(shared::Part {
                    recording_id: part.recording_id?,
                    start: part.start,
                    offset: part.offset,
                    len: part.len,
                    fade_in: part.fade_in,
                    fade_out: part.fade_out,
                    shape: part.shape,
                    fade_shape: part.fade_shape,
                })
            })
            .collect::<Vec<_>>();

        // A take of the older shape, which is every take written before one
        // could play more than one recording: what it plays is the row itself.
        if parts.is_empty() {
            parts.push(api::parts::whole(self.recording_id, self.offset, self.len));
        }

        shared::Snippet {
            id: self.id,
            at: self.at,
            ord: self.ord,
            muted: self.muted,
            // Nothing loaded from the database is still being written: a take
            // that was in progress when the mixer stopped was finalized on the
            // way out, or was cut short by a crash and is whatever reached the
            // disk. Either way it has stopped growing.
            recording: false,
            parts,
        }
    }
}

/// A persistent link between a livemix port and an external PipeWire port.
#[derive(Clone, Debug)]
pub(crate) struct GraphLink {
    pub(crate) id: GraphLinkId,
    pub(crate) port: PortId,
    pub(crate) channel: u32,
    pub(crate) direction: Direction,
    pub(crate) rule: Rule,
    pub(crate) enabled: bool,
}

impl GraphLink {
    #[inline]
    pub(crate) fn to_shared(&self) -> shared::GraphLink {
        shared::GraphLink {
            port: self.port,
            channel: self.channel,
            direction: self.direction,
            rule: self.rule.clone(),
            enabled: self.enabled,
        }
    }
}

#[cfg(test)]
mod tests {
    use api::{ConfigField, ConfigKey, RecordingId, SnippetId, Value};

    use super::Snippet;

    /// A stored take with nothing said about it, which is what the `snippets`
    /// row alone leaves standing.
    fn stored(recording_id: RecordingId) -> Snippet {
        Snippet {
            id: SnippetId::new(1),
            recording_id,
            at: 0,
            offset: 0,
            len: 0,
            ord: 0,
            muted: false,
            parts: Vec::new(),
        }
    }

    /// **A take written before a take could play more than one recording still
    /// comes back playing it.**
    ///
    /// Its stretch is in `offset` and `len` and its recording is the `snippets`
    /// row; there are no `part[..]` rows at all. Read as nothing, that is
    /// somebody's takes gone -- which is not the same kind of thing as a stored
    /// setting this build cannot read.
    #[test]
    fn a_take_of_the_older_shape_is_read_as_the_one_part_it_is() {
        let recording_id = RecordingId::new(7);
        let mut snippet = stored(recording_id);

        snippet.set_config(ConfigField::At.key(), &Value::i64(1_000));
        snippet.set_config(ConfigField::Offset.key(), &Value::i64(64));
        snippet.set_config(ConfigField::Len.key(), &Value::i64(4_096));

        let shared = snippet.to_shared();

        assert_eq!(shared.at, 1_000);
        assert_eq!(shared.len(), 4_096);

        let [part] = &shared.parts[..] else {
            panic!("expected one part, got {}", shared.parts.len());
        };

        assert_eq!(part.recording_id, recording_id);
        assert_eq!(part.start, 0);
        assert_eq!(part.offset, 64);
        assert_eq!(part.len, 4_096);
    }

    /// **And a take that plays two comes back playing two**, in the order the
    /// rows number them and with the overlap that is its crossfade.
    ///
    /// The rows are applied out of order here on purpose: they arrive however
    /// the query hands them over, so a part is made where it is first named
    /// rather than in a pass of its own.
    #[test]
    fn a_take_of_two_parts_keeps_its_overlap() {
        let first = RecordingId::new(7);
        let second = RecordingId::new(9);

        let mut snippet = stored(first);

        let key = |at: usize, field| {
            ConfigKey::field(ConfigField::Part)
                .with_index(at)
                .with_field(field)
        };

        // The second part first, which is what makes this about the order.
        snippet.set_config(
            key(1, ConfigField::Recording),
            &Value::from(second.to_string()),
        );
        snippet.set_config(key(1, ConfigField::Start), &Value::i64(3_000));
        snippet.set_config(key(1, ConfigField::Len), &Value::i64(5_000));
        snippet.set_config(
            key(1, ConfigField::Shape),
            &Value::from("linear".to_owned()),
        );

        snippet.set_config(
            key(0, ConfigField::Recording),
            &Value::from(first.to_string()),
        );
        snippet.set_config(key(0, ConfigField::Len), &Value::i64(4_000));

        let shared = snippet.to_shared();

        let [a, b] = &shared.parts[..] else {
            panic!("expected two parts, got {}", shared.parts.len());
        };

        assert_eq!(a.recording_id, first);
        assert_eq!(b.recording_id, second);
        assert_eq!(b.shape, api::FadeShape::Linear);

        // The take reaches as far as its longest part, and the two overlap by
        // 1000 frames -- which is the crossfade, and is not stored anywhere.
        assert_eq!(shared.len(), 8_000);
        assert_eq!(a.end().saturating_sub(b.start), 1_000);
    }
}
