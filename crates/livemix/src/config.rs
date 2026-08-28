use std::collections::{BTreeMap, BTreeSet};

use api::{
    BusId, ChainHost, Channel, ChannelMap, Color, ConfigField, ConfigKey, DcaId, DcaTarget,
    Direction, GraphLinkId, Insertion, Kind, MidiMeter, PluginId, PluginKind, PluginTap, Polarity,
    PortId, RecordingId, Rule, SessionId, Sidechain, Signal, SnippetId, Style, TrackId,
    TrackTarget, Value, ValueExt,
};

use crate::shared;

/// The in-memory configuration model.
///
/// This is produced when loading from the database ([`crate::Db::load`]) and
/// consumed to build the shared state at startup. Runtime changes are persisted
/// incrementally to the database as events arrive, so this value is not mutated
/// after the shared state has been constructed.
#[derive(Debug)]
pub(crate) struct Config {
    /// Application-level JSON configuration values.
    pub(crate) config: BTreeMap<ConfigKey, Value>,
    /// The saved ways of looking at the mixer. Always holds at least
    /// [`SessionId::DEFAULT`].
    pub(crate) sessions: BTreeMap<SessionId, Session>,
    /// The application-level JSON configuration each session keeps to itself,
    /// keyed the same way [`Config::config`] is.
    pub(crate) session_config: BTreeMap<SessionId, BTreeMap<ConfigKey, Value>>,
    /// Ports.
    pub(crate) ports: Vec<Port>,
    /// Buses.
    pub(crate) buses: BTreeMap<BusId, Bus>,
    /// DCAs.
    pub(crate) dcas: BTreeMap<DcaId, Dca>,
    /// Control groups.
    /// Persistent links to external PipeWire ports.
    pub(crate) graph_links: Vec<GraphLink>,
    /// Plugin chains, keyed by what they are attached to. Each host's plugins
    /// are in chain order, pre-fader chain and post-fader chain interleaved;
    /// the insertion point on each is what separates them.
    pub(crate) plugins: BTreeMap<ChainHost, Vec<Plugin>>,
    /// Recording tracks, each holding the takes on it.
    pub(crate) tracks: BTreeMap<TrackId, Track>,
    /// The recordings the takes play stretches of.
    ///
    /// Beside the tracks rather than inside them, because a recording belongs to
    /// no lane in particular: after a cut two takes name one, and after a copy
    /// those two may be on different lanes.
    pub(crate) recordings: BTreeMap<RecordingId, Recording>,
}

/// The colours the four channels a fresh livemix ships with are drawn in, band
/// and name together.
///
/// Stated rather than derived, because what these are for is telling four strips
/// apart at a glance: a hash over the name would be arbitrary where four
/// well-separated hues are not, and a fifth channel the user adds gets no colour
/// at all rather than one that happens to collide. The hues are the analyzer's
/// (`components/rta.rs`), so a desk and its traces read as one palette.
const CHANNEL_STYLES: [Style; 4] = [
    Style::new(Color::new(0x4f, 0xc3, 0xf7, 0xff), CHANNEL_TEXT),
    Style::new(Color::new(0xff, 0x8a, 0x65, 0xff), CHANNEL_TEXT),
    Style::new(Color::new(0x81, 0xc7, 0x84, 0xff), CHANNEL_TEXT),
    Style::new(Color::new(0xba, 0x68, 0xc8, 0xff), CHANNEL_TEXT),
];

/// The name on a seeded channel's band. One colour for all four: the bands are
/// light enough that the name has to be dark on every one of them, and a text
/// colour that follows the band would be four values saying the same thing.
const CHANNEL_TEXT: Color = Color::new(0x10, 0x14, 0x18, 0xff);

impl Config {
    /// The least a configuration can be: the session that always exists, and the
    /// `main` bus everything is eventually mixed into.
    ///
    /// What a livemix that has just been initialised actually comes up with is
    /// [`Config::default_desk`]; this is the same configuration with nothing
    /// arranged on it, which is what the browser suite starts each test from.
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
    ///
    /// **A mixer with nothing in it cannot be learned from.** What somebody
    /// opening livemix for the first time needs to see is signal arriving
    /// somewhere and leaving somewhere else — and a send, a bus and an output
    /// are each a thing they would otherwise have to know the name of before
    /// they could make it.
    ///
    /// Written whole by [`crate::Db::persist_initial`], so anything added here
    /// has to be something that path states; the routing on either side of the
    /// bus is why it states bus links at all.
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
            control_port: false,
            advertise: false,
            outputs: BTreeMap::new(),
        }];

        for (i, style) in CHANNEL_STYLES.into_iter().enumerate() {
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
                control_port: false,
                advertise: false,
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
///
/// A session owns no audio state at all: what it is called and how it is drawn
/// live here, and what it is *showing* lives in [`Config::session_config`],
/// keyed exactly as the machine's own settings are.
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
    /// The direction of the port.
    pub(crate) direction: Direction,
    /// The port identifier.
    pub(crate) id: PortId,
    /// Explicit ordering of the port.
    ///
    /// If two order values are equal, the ports are ordered by their id.
    pub(crate) order: u32,
    /// The channel the port is assigned to.
    pub(crate) channel: Channel,
    /// The channel layout of the port.
    pub(crate) kind: Kind,
    /// What the port carries. A column beside the direction rather than a keyed
    /// field, and fixed for the port's life; see [`api::Signal`].
    pub(crate) signal: Signal,
    /// The colours the port is drawn with.
    pub(crate) style: Style,
    /// The name of the output port.
    pub(crate) name: String,
    /// The volume of the port.
    pub(crate) gain: f32,
    /// The input trim of the port, as a linear gain. Only meaningful for an
    /// input port; an output port leaves it at unity.
    pub(crate) trim: f32,
    /// Which of the port's channels are inverted. Only meaningful for an input
    /// port, where it sits at the head of the strip beside the trim.
    pub(crate) polarity: Polarity,
    /// How the port's signal sits between its channels, from -1 (fully left)
    /// through 0 (centred) to +1 (fully right). Only meaningful for a stereo
    /// port; a mono port leaves it centred.
    pub(crate) balance: f32,
    /// If the port is muted.
    pub(crate) mute: bool,
    /// If the port is soloed.
    pub(crate) solo: bool,
    /// Whether the port is exempt from an in-place solo, and in the cue whenever
    /// anything is soloed.
    pub(crate) solo_safe: bool,
    /// Whether frequency-domain analysis is enabled for the port.
    pub(crate) analyze: bool,
    /// Where the port's meter (and analyzer) taps its signal.
    pub(crate) meter: Insertion,
    /// Whether this port is somewhere the solo cue is heard. Only meaningful for
    /// an output port; an input port leaves it off.
    pub(crate) monitor: bool,
    /// Whether the desktop offers this strip as a volume control.
    pub(crate) desktop: bool,
    /// Whether this port stands in the graph as a node of its own. See
    /// [`api::ConfigField::Device`].
    pub(crate) device: bool,
    /// Whether this strip draws a MIDI meter beside its audio one. See
    /// [`api::MidiMeter`].
    pub(crate) midi: MidiMeter,
    /// Whether this MIDI port is a control port. See
    /// [`api::ConfigField::Control`].
    pub(crate) control_port: bool,
    /// Whether a machine on the far end of a link may listen to this control
    /// port. See [`api::ConfigField::Advertise`].
    pub(crate) advertise: bool,
    /// The output ports this one is delivered to directly, with no bus in
    /// between, each with the channel assignment and the tap that are what such
    /// a link is. Only meaningful for an input port.
    pub(crate) outputs: BTreeMap<PortId, shared::PortOutput>,
}

impl Port {
    /// Apply one stored configuration value.
    ///
    /// A key this build has no field for, or a value of the wrong shape for the
    /// field it names, leaves the default standing, so a database written by a
    /// newer build stays readable.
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
            ConfigField::Control => {
                if let Some(control) = value.as_bool()
                    && self.signal.is_midi()
                {
                    self.control_port = control;
                }
            }
            // Read as off on anything that is not a MIDI input, for the reason
            // the flag above is read as off on an audio port: what this offers
            // a subscriber is a *surface*, which is something heard.
            //
            // **Not guarded on `control_port` here, deliberately**, though only
            // a control port advertises anything. Two keyed fields are applied
            // in whatever order the rows come back, so a guard reading the
            // other one would answer differently depending on which was read
            // first — which is a setting that comes back after a restart
            // roughly half the time. The pairing is enforced where it is
            // *read* instead; see `SharedState::advertised_ports`.
            ConfigField::Advertise => {
                if let Some(advertise) = value.as_bool()
                    && self.signal.is_midi()
                    && self.direction == Direction::Input
                {
                    self.advertise = advertise;
                }
            }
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
        port.control_port = self.control_port;
        port.advertise = self.advertise;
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
    /// Whether the DCA is solo safe, which exempts every strip under it.
    pub(crate) solo_safe: bool,
    /// Whether the desktop offers this strip as a volume control.
    pub(crate) desktop: bool,
    /// The strips under it. A set rather than a list: a strip is either under a
    /// DCA or it is not, and being under it twice would double its gain.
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
    /// Whether the link is enabled or not. Enabled is whether or not it's
    /// checked in the matrix and determines whether the link is in use.
    pub(crate) enabled: bool,
    /// The volume of the port.
    pub(crate) gain: f32,
    /// How the source sits between the bus channels it is delivered into, from
    /// -1 (fully left) through 0 (centred) to +1 (fully right).
    pub(crate) balance: f32,
    /// If the port is muted.
    pub(crate) mute: bool,
    /// If the port is soloed.
    pub(crate) solo: bool,
    /// Whether the send is exempt from an in-place solo, and in the cue whenever
    /// anything is soloed.
    pub(crate) solo_safe: bool,
    /// Whether frequency-domain analysis is enabled for this link.
    pub(crate) analyze: bool,
    /// Where the link's meter (and analyzer) taps its signal.
    pub(crate) meter: Insertion,
    /// Where this route reads the source signal, relative to the source fader.
    pub(crate) insertion: Insertion,
    /// Which source channels feed which channels of the bus.
    pub(crate) channels: ChannelMap,
}

impl Default for BusInput {
    /// A link nobody has written anything about: there, and carrying nothing.
    ///
    /// **`enabled` is the one that matters.** A `bus_input_links` row with no
    /// keyed rows beside it is a send that exists and is not in use, which is
    /// what an unticked cell in the matrix is; the rest are the defaults every
    /// fader has.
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
///
/// Everything a bus does to its signal has already happened by the time it gets
/// here, so a destination is nothing but a channel assignment.
#[derive(Default, Clone, Debug)]
pub(crate) struct BusOutput {
    /// Which bus channels feed which channels of the destination.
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
    /// The unique id of the bus.
    pub(crate) id: BusId,
    /// The name of the bus.
    pub(crate) name: String,
    /// The colours the bus is drawn with.
    pub(crate) style: Style,
    /// Explicit ordering of the bus.
    pub(crate) order: u32,
    /// The channel layout of the bus: how wide its mix is, and the default
    /// routing the links on either side of it take. A link with an explicit
    /// channel map overrides it.
    pub(crate) kind: Kind,
    /// What the bus carries. A column beside the identifier rather than a keyed
    /// field, and fixed for its life; see [`api::Signal`].
    pub(crate) signal: Signal,
    /// Gain on the bus.
    pub(crate) gain: f32,
    /// How the finished mix sits between the bus's channels, from -1 (fully
    /// left) through 0 (centred) to +1 (fully right). Only meaningful for a
    /// stereo bus; a mono bus leaves it centred.
    pub(crate) balance: f32,
    /// If the bus is muted.
    pub(crate) mute: bool,
    /// If the bus is soloed.
    pub(crate) solo: bool,
    /// Whether the bus is exempt from an in-place solo, and in the cue whenever
    /// anything is soloed. A reverb return is a bus.
    pub(crate) solo_safe: bool,
    /// Where the bus's meter (and analyzer) taps its signal.
    pub(crate) meter: Insertion,
    /// Whether frequency-domain analysis is enabled for the bus's links.
    pub(crate) analyze: bool,
    /// Whether the desktop offers this strip as a volume control.
    pub(crate) desktop: bool,
    /// Whether this strip draws a MIDI meter beside its audio one. See
    /// [`api::MidiMeter`].
    pub(crate) midi: MidiMeter,
    /// The sources feeding the bus, keyed by input port.
    pub(crate) inputs: BTreeMap<PortId, BusInput>,
    /// The destinations the bus mix is delivered to, keyed by output port.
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
    ///
    /// The links are added by whoever has the ports to hand — they name one, and
    /// a bus knows nothing about which of them survived the load. See
    /// [`shared::Shared::from_config`], which is the one caller that has both.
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
    /// The plugin identifier, unique within its host's own table.
    pub(crate) id: PluginId,
    /// Which builtin plugin this is.
    pub(crate) kind: PluginKind,
    /// Which of the host's two chains it sits in.
    pub(crate) insertion: Insertion,
    /// Its position within that chain.
    pub(crate) order: u32,
    /// Whether it processes, as opposed to being bypassed in place.
    pub(crate) enabled: bool,
    /// Every setting stored for it. A parameter that has never been written is
    /// simply absent, and falls back to its descriptor's default.
    pub(crate) settings: BTreeMap<ConfigKey, Value>,
    /// Where its detector reads instead of its own input, or
    /// [`Sidechain::NONE`] for the ordinary case.
    pub(crate) sidechain: Sidechain,
    /// Which of its outputs carries on down the chain. `0`, the main output, is
    /// the ordinary case.
    pub(crate) output: u8,
    /// Whether the chain carries on with what it produced at all. True is what
    /// a plugin in a chain means; false is an effect whose result leaves only
    /// where it is tapped.
    pub(crate) in_chain: bool,
    /// Every output of it that is delivered to a port. Usually empty.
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
///
/// The takes are held here rather than in a list of their own on [`Config`] for
/// the reason a bus's routes are held on the bus: nothing ever wants a snippet
/// without wanting to know which lane it is in, and a flat list would be joined
/// back up at every reader.
#[derive(Clone, Debug)]
pub(crate) struct Track {
    pub(crate) id: TrackId,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) order: u32,
    /// The strip it taps, or `None` for a detached lane; see
    /// `shared::Track::target`.
    pub(crate) target: Option<TrackTarget>,
    /// Where on that strip.
    pub(crate) insertion: Insertion,
    /// Which of the strip's channels reach which of the track's.
    pub(crate) channels: ChannelMap,
    /// Where it plays back, or `None` for its own tap; see `api::TrackFeed`.
    pub(crate) feed: Option<api::TrackFeed>,
    /// What it does with a take that does not fit where it feeds.
    pub(crate) fold: api::Fold,
    /// Whether this track is armed, which is the whole of what decides whether
    /// a take is captured.
    pub(crate) armed: bool,
    /// A trim on playback, and the only level a lane carries.
    pub(crate) gain: f32,
    /// Whether this lane's playback is silenced, and whether it is the lane
    /// being listened to. The lane's own, not the tapped strip's; see
    /// `api::SetTrackStateRequest`.
    pub(crate) muted: bool,
    pub(crate) soloed: bool,
    /// How tall the lane is drawn, in pixels. Zero is "never set".
    pub(crate) height: u32,
    /// The takes on it, in identifier order. Which comes *first on the
    /// timeline* is `at`, and is not this order: a take recorded later can be
    /// dragged in front of an earlier one, so the two orders are different
    /// questions and only one of them is stored.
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

/// One take as it was stored.
#[derive(Clone, Debug)]
pub(crate) struct Snippet {
    pub(crate) id: SnippetId,
    /// The recording it plays a stretch of; see the `snippets` table.
    pub(crate) recording_id: RecordingId,
    /// Where it begins on the transport, in frames.
    pub(crate) at: u64,
    /// The stretch of the recording it plays, in frames.
    pub(crate) offset: u64,
    pub(crate) len: u64,
    /// Where it sits in its lane's stack; see the `snippets` table.
    pub(crate) ord: u32,
    /// Whether it is silenced; see the `snippets` table.
    pub(crate) muted: bool,
}

/// One recording as it was stored.
#[derive(Clone, Debug)]
pub(crate) struct Recording {
    pub(crate) id: RecordingId,
    /// The name within the tracks directory. Never a path: see the `recordings`
    /// table.
    pub(crate) file: String,
    /// What the file holds, so a take can be placed, drawn and refused without
    /// opening it.
    pub(crate) rate: u32,
    pub(crate) channels: u8,
    /// What its samples are; see [`api::SampleFormat`]. Float for everything
    /// livemix recorded itself, which before imports existed was all of them.
    pub(crate) format: api::SampleFormat,
    /// How long it is, in frames. What a resize is bounded by.
    pub(crate) frames: u64,
    /// When it began, in milliseconds since the epoch.
    pub(crate) started: u64,
}

impl Recording {
    /// Apply one stored configuration value. See [`Port::set_config`].
    ///
    /// A negative number is a row written by something other than livemix and
    /// reads as zero rather than wrapping round the unsigned end of the model.
    /// An absent `file` leaves the empty name the load drops the recording for,
    /// which is what an unreadable row has always been given.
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
    ///
    /// **Everything here has a safe default**, which is what let it out of the
    /// row in the first place: a value of the wrong shape leaves a take at
    /// nothing, of no length, at the bottom of the stack, playing. A negative
    /// one is a row written by something other than livemix and reads as zero
    /// rather than wrapping round the unsigned end of the model.
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) {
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

    #[inline]
    pub(crate) fn to_shared(&self) -> shared::Snippet {
        shared::Snippet {
            id: self.id,
            recording_id: self.recording_id,
            at: self.at,
            offset: self.offset,
            len: self.len,
            ord: self.ord,
            muted: self.muted,
            // Nothing loaded from the database is still being written: a take
            // that was in progress when the mixer stopped was finalized on the
            // way out, or was cut short by a crash and is whatever reached the
            // disk. Either way it has stopped growing.
            recording: false,
        }
    }
}

/// A persistent link between a livemix port and an external PipeWire port.
#[derive(Clone, Debug)]
pub(crate) struct GraphLink {
    /// The unique id of the graph link.
    pub(crate) id: GraphLinkId,
    /// The livemix port this link is attached to.
    pub(crate) port: PortId,
    /// Which channel of that port the link is attached to; `0` for a mono port.
    pub(crate) channel: u32,
    /// The direction of the livemix port.
    pub(crate) direction: Direction,
    /// What this link is looking for, over the properties of a graph port and
    /// the node that owns it.
    pub(crate) rule: Rule,
    /// Whether the link is active.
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
