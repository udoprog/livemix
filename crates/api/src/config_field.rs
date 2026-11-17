//! Every field name a [`ConfigKey`](crate::ConfigKey) segment can carry.

use core::fmt;
use core::str::FromStr;

use crate::{ConfigKey, ConfigSegment};

macro_rules! fields {
    ($($variant:ident = $text:literal),* $(,)?) => {
        /// One field name in a configuration path.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum ConfigField {
            $($variant),*
        }

        impl ConfigField {
    /// The one side of the graph a port setting applies to, where it is not
    /// both: a trim and a polarity act on what arrives, the output gain and
    /// delay, the latency report and the monitor on what leaves for a device.
    /// A port on the other side has no such setting, and its setter does
    /// nothing there.
    pub fn port_side(self) -> Option<crate::Direction> {
        match self {
            Self::Trim | Self::Polarity => Some(crate::Direction::Input),
            Self::OutputGain
            | Self::OutputDelay
            | Self::AutoOutputDelay
            | Self::ReportLatency
            | Self::Monitor => Some(crate::Direction::Output),
            _ => None,
        }
    }

            /// Every field there is, in declaration order.
            pub const ALL: &'static [ConfigField] = &[$(ConfigField::$variant),*];

            /// The canonical text of this field.
            #[inline]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(ConfigField::$variant => $text),*
                }
            }
        }

        impl FromStr for ConfigField {
            type Err = UnknownConfigField;

            #[inline]
            fn from_str(input: &str) -> Result<Self, Self::Err> {
                match input {
                    $($text => Ok(ConfigField::$variant),)*
                    _ => Err(UnknownConfigField),
                }
            }
        }
    };
}

fields! {
    Name = "name",
    Channel = "channel",
    Color = "color",
    TextColor = "text-color",
    Desktop = "desktop",
    Virtual = "virtual",
    StripLayout = "strip-layout",
    StripTemplate = "strip-template",
    Device = "device",
    AppHold = "app-hold",
    MidiEnabled = "midi-enabled",
    Controller = "controller",
    ControllerManaged = "controller-managed",
    Node = "node",
    Ord = "ord",
    Kind = "kind",
    Trim = "trim",
    OutputGain = "output-gain",
    OutputDelay = "output-delay",
    AutoOutputDelay = "auto-output-delay",
    ReportLatency = "report-latency",
    Connected = "connected",
    Disconnectable = "disconnectable",
    Polarity = "polarity",
    Mute = "mute",
    Balance = "balance",
    Analyze = "analyze",
    Meter = "meter",
    Monitor = "monitor",
    Insertion = "insertion",
    Channels = "channels",
    FeedInsertion = "feed-insertion",
    PlaybackInsertion = "playback-insertion",
    AudioLayout = "audio-layout",
    Fold = "fold",
    Capture = "capture",
    Armed = "armed",
    At = "at",
    Offset = "offset",
    Len = "len",
    File = "file",
    Rate = "rate",
    Signal = "signal",
    Format = "format",
    Frames = "frames",
    Started = "started",
    Folder = "folder",
    Removed = "removed",
    NotesEdited = "notes-edited",
    Unfinished = "unfinished",
    GraphLink = "graph-link",
    Attack = "attack",
    Release = "release",
    Threshold = "threshold",
    Ratio = "ratio",
    Knee = "knee",
    Makeup = "makeup",
    Detector = "detector",
    StereoLink = "stereo-link",
    Hold = "hold",
    Range = "range",
    LowCut = "low-cut",
    Hysteresis = "hysteresis",
    KeyLowCut = "key-low-cut",
    KeyHighCut = "key-high-cut",
    Gate = "gate",
    Bands = "bands",
    Band = "band",
    Enabled = "enabled",
    Type = "type",
    Freq = "freq",
    Gain = "gain",
    Q = "q",
    Slope = "slope",
    Highpass = "highpass",
    Lowpass = "lowpass",
    Output = "output",
    ChainIn = "chain-in",
    ChainOut = "chain-out",
    ChainInChannels = "chain-in-channels",
    ChainOutChannels = "chain-out-channels",
    PluginWidth = "plugin-width",
    Damping = "damping",
    Decay = "decay",
    Diffusion = "diffusion",
    Mix = "mix",
    Voice = "voice",
    Cents = "cents",
    Mode = "mode",
    Notes = "notes",
    Shift = "shift",
    Amount = "amount",
    Predelay = "predelay",
    Size = "size",
    Width = "width",
    Waveform = "waveform",
    Level = "level",
    Stereo = "stereo",
    Lookahead = "lookahead",
    Delay = "delay",
    Time = "time",
    Feedback = "feedback",
    Effect = "effect",
    Depth = "depth",
    Spread = "spread",
    Phase = "phase",
    Stages = "stages",
    Center = "center",
    Curve = "curve",
    Drive = "drive",
    Tone = "tone",
    Mid = "mid",
    Side = "side",
    Forward = "forward",
    Up = "up",
    Direction = "direction",
    Placement = "placement",
    Distance = "distance",
    Speed = "speed",
    Listen = "listen",
    Timings = "timings",
    History = "history",
    Meters = "meters",
    Analyzer = "analyzer",
    Graph = "graph",
    Periods = "periods",
    Latency = "latency",
    Solo = "solo",
    Layout = "layout",
    Theme = "theme",
    StatusBar = "status-bar",
    Server = "server",
    Dock = "dock",
    Left = "left",
    Right = "right",
    Window = "window",
    Surface = "surface",
    MidiBinding = "midi-binding",
    MidiLog = "midi-log",
    Peer = "peer",
    Peers = "peers",
    Shared = "shared",
    Tracks = "tracks",
    Height = "height",
    Tutorial = "tutorial",
    MidiWatch = "midi-watch",
    Bus = "bus",
    Parts = "parts",
    Voices = "voices",
    Sustain = "sustain",
    Cutoff = "cutoff",
    Resonance = "resonance",
    Octave = "octave",
    Detune = "detune",
    Glide = "glide",
    BendRange = "bend-range",
    Pressure = "pressure",
    MidiChannel = "midi-channel",
    Project = "project",
    Explorer = "explorer",
    Library = "library",
    Saved = "saved",
    Systray = "systray",
    KeepLayout = "keep-layout",
}

/// A field name no [`ConfigField`] answers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownConfigField;

impl fmt::Display for UnknownConfigField {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a configuration field")
    }
}

impl core::error::Error for UnknownConfigField {}

impl ConfigField {
    /// Everything the `cache` table may hold, and the type each one's value
    /// takes.
    pub const CACHE: [ConfigField; 2] = [ConfigField::Timings, ConfigField::History];

    /// What the server broadcasts about a port one key at a time, rather than
    /// as a field of [`PortUpdatedEvent`](crate::PortUpdatedEvent) — sent when
    /// the port is created and again in the restate a newly-dirty client asks
    /// for. **It is not a dialog's field list**, and nothing lays a dialog out
    /// from it.
    ///
    /// **A field taken out of here is one a browser only ever learns by
    /// watching it change**, because creation and restate send what this list
    /// names and nothing else. `PortConfigChanged` is not filtered by the
    /// list, so a later edit still arrives; what is lost is the value a client
    /// starts from, and the strip draws its default in place of it.
    pub const PORT: [ConfigField; 12] = [
        ConfigField::Controller,
        ConfigField::Name,
        ConfigField::Channel,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Device,
        ConfigField::AppHold,
        ConfigField::Width,
        ConfigField::StripLayout,
        ConfigField::Connected,
        ConfigField::Disconnectable,
    ];

    /// Everything one port keeps in `port_config`, which is everything about it
    /// except which side of the graph it is on.
    pub const PORT_ROW: [ConfigField; 29] = [
        ConfigField::Width,
        ConfigField::StripLayout,
        ConfigField::Controller,
        ConfigField::ControllerManaged,
        ConfigField::MidiEnabled,
        ConfigField::Ord,
        ConfigField::Kind,
        ConfigField::Name,
        ConfigField::Channel,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Device,
        ConfigField::AppHold,
        ConfigField::Trim,
        ConfigField::OutputGain,
        ConfigField::Polarity,
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
        ConfigField::Balance,
        ConfigField::Analyze,
        ConfigField::Meter,
        ConfigField::Monitor,
        ConfigField::OutputDelay,
        ConfigField::AutoOutputDelay,
        ConfigField::ReportLatency,
        ConfigField::Connected,
        ConfigField::Disconnectable,
    ];

    /// Everything one bus keeps in `bus_config`. A bus is a mix rather than a
    /// place in the graph, so it has no channel and no direction — which leaves
    /// its row as nothing but an identifier.
    ///
    /// **A bus keeps `MidiEnabled` here exactly as a port does**, because a bus
    /// answers the same two questions a port does: an audio [`Kind`] that may be
    /// `None`, and a MIDI flag beside it. The `signal` column on the `buses` row
    /// is what an older desk wrote in place of the pair, and it is read once, to
    /// seed them, where no `MidiEnabled` row is there to say otherwise.
    ///
    /// [`Kind`]: crate::Kind
    pub const BUS_ROW: [ConfigField; 15] = [
        ConfigField::Width,
        ConfigField::StripLayout,
        ConfigField::Ord,
        ConfigField::Kind,
        ConfigField::MidiEnabled,
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
        ConfigField::Balance,
        ConfigField::Analyze,
        ConfigField::Meter,
    ];

    /// Everything one DCA keeps in `dca_config`. A DCA carries no signal, so
    /// there is no meter, no analyzer and no balance: it is a fader, a name and
    /// a pair of colours. It is still drawn as a strip, so it keeps the width,
    /// the arrangement and the place one is drawn with.
    pub const DCA_ROW: [ConfigField; 10] = [
        ConfigField::Width,
        ConfigField::StripLayout,
        ConfigField::Ord,
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
    ];

    /// The keys a knob-rate burst can have moved, and the only ones
    /// `restate_mixer` writes.
    pub const KNOB_ROW: [ConfigField; 6] = [
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
        ConfigField::Trim,
        ConfigField::OutputGain,
        ConfigField::Balance,
    ];

    /// The configuration a bus carries. A bus is a mix rather than a place in
    /// the graph, so it has no channel.
    pub const BUS: [ConfigField; 6] = [
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Width,
        ConfigField::StripLayout,
    ];

    /// The configuration a session carries: what it is called, and the colours
    /// it is picked out in, the same pair a mixer strip carries.
    pub const SESSION: [ConfigField; 3] = [
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
    ];

    /// The configuration a DCA carries. A DCA carries no signal at all, so it
    /// has neither a channel nor a layout: it is a name, a colour pair, and a
    /// fader.
    pub const DCA: [ConfigField; 6] = [
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Width,
        ConfigField::StripLayout,
    ];

    /// The configuration a recording track carries: what it is called, and the
    /// colours its lane is drawn in.
    pub const TRACK: [ConfigField; 4] = [
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Height,
    ];

    /// Everything a **send** keeps in `bus_input_link_config`, which is
    /// everything about it except the two strips it joins.
    pub const SEND_ROW: [ConfigField; 9] = [
        ConfigField::Enabled,
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
        ConfigField::Balance,
        ConfigField::Analyze,
        ConfigField::Meter,
        ConfigField::Insertion,
        ConfigField::Channels,
    ];

    /// Everything a **bus's destination** keeps in `bus_output_link_config`,
    /// which is the map and nothing else: what is delivered there is a finished
    /// mix, so there is no fader and nowhere earlier to read it from.
    pub const BUS_OUTPUT_ROW: [ConfigField; 1] = [ConfigField::Channels];

    /// Everything a **direct out** keeps in `port_output_link_config`: the map,
    /// and the point on the source strip it is taken from.
    pub const DIRECT_OUT_ROW: [ConfigField; 2] = [ConfigField::Channels, ConfigField::Insertion];

    /// Where a plugin stands in its chain, what it is called, and how wide it
    /// runs -- which is everything its row used to carry apart from its kind.
    /// The two `*Channels` fields each hold one side's maps packed together, one
    /// port per sixteen bits: see [`crate::ChainPorts::channel_bits`].
    pub const PLUGIN_ROW: [ConfigField; 9] = [
        ConfigField::Insertion,
        ConfigField::Ord,
        ConfigField::Enabled,
        ConfigField::Name,
        ConfigField::PluginWidth,
        ConfigField::ChainIn,
        ConfigField::ChainOut,
        ConfigField::ChainInChannels,
        ConfigField::ChainOutChannels,
    ];

    /// Everything one lane keeps in `track_config`, which is everything about
    /// it except the two targets — the tap and the feed — that stay columned
    /// because each is a discriminant and a foreign key rather than a value.
    pub const TRACK_ROW: [ConfigField; 16] = [
        ConfigField::Ord,
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Height,
        ConfigField::Insertion,
        ConfigField::Channels,
        ConfigField::FeedInsertion,
        ConfigField::PlaybackInsertion,
        ConfigField::AudioLayout,
        ConfigField::Fold,
        ConfigField::Capture,
        ConfigField::Armed,
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
    ];

    /// A take's settings, including its complete versioned parts collection.
    /// Its lane and first recording remain in the identity row.
    pub const SNIPPET_ROW: [ConfigField; 5] = [
        ConfigField::At,
        ConfigField::Parts,
        ConfigField::Ord,
        ConfigField::Mute,
        ConfigField::Name,
    ];

    /// What a project is, as opposed to what it holds: the name it was saved
    /// under, the wall clock it was last saved at, and the folder it is filed
    /// in. The arrangement itself is rows of its own, keyed by
    /// [`Self::TRACK_ROW`] and [`Self::SNIPPET_ROW`] exactly as the live tables
    /// are. A missing folder is the unfiled one.
    pub const PROJECT_ROW: [ConfigField; 3] =
        [ConfigField::Name, ConfigField::Saved, ConfigField::Folder];

    /// Everything one recording keeps in `recording_config`, which is
    /// everything about it: a `recordings` row is an identifier and no more.
    /// A missing `Project` is a recording no project owns.
    pub const RECORDING_ROW: [ConfigField; 13] = [
        ConfigField::File,
        ConfigField::Rate,
        ConfigField::Signal,
        ConfigField::Channels,
        ConfigField::Format,
        ConfigField::Frames,
        ConfigField::Started,
        ConfigField::Name,
        ConfigField::Folder,
        ConfigField::Removed,
        ConfigField::NotesEdited,
        ConfigField::Unfinished,
        ConfigField::Project,
    ];

    /// This field on its own, as a key.
    #[inline]
    pub const fn key(self) -> ConfigKey {
        ConfigKey::field(self)
    }

    /// Which field a key names, when the key is one field and nothing else.
    #[inline]
    pub fn from_key(key: &ConfigKey) -> Option<Self> {
        match key.as_slice() {
            [ConfigSegment::Field(field)] => Some(*field),
            _ => None,
        }
    }
}

/// The key one window's state is stored under.
#[inline]
pub fn window_key(id: crate::WindowId) -> ConfigKey {
    ConfigKey::field(ConfigField::Window).with_id(id.into())
}

/// Which window a key names, if it names one at all.
#[inline]
pub fn window_of(key: &ConfigKey) -> Option<crate::WindowId> {
    match key.as_slice() {
        [
            ConfigSegment::Field(ConfigField::Window),
            ConfigSegment::Id(id),
        ] => Some((*id).into()),
        _ => None,
    }
}

/// The key one graph link is stored under, on the port it belongs to.
#[inline]
pub fn graph_link_key(id: crate::GraphLinkId) -> ConfigKey {
    ConfigKey::field(ConfigField::GraphLink).with_id(id.into())
}

/// Which graph link a key names, if it names one at all. The inverse of
/// [`graph_link_key`], and the only way anything reads one back — which is what
/// lets every keyed value a port has arrive by one door and be sorted here.
#[inline]
pub fn graph_link_of(key: &ConfigKey) -> Option<crate::GraphLinkId> {
    match key.as_slice() {
        [
            ConfigSegment::Field(ConfigField::GraphLink),
            ConfigSegment::Id(id),
        ] => Some((*id).into()),
        _ => None,
    }
}

/// The key one side dock's share of the viewport is stored under.
#[inline]
pub const fn dock_key(side: ConfigField) -> ConfigKey {
    ConfigKey::field(ConfigField::Dock).with_field(side)
}

/// Which dock a key names, if it names one at all. The inverse of [`dock_key`].
#[inline]
pub fn dock_of(key: &ConfigKey) -> Option<ConfigField> {
    match key.as_slice() {
        [
            ConfigSegment::Field(ConfigField::Dock),
            ConfigSegment::Field(side @ (ConfigField::Left | ConfigField::Right)),
        ] => Some(*side),
        _ => None,
    }
}

/// The key one mixer view's settings are stored under: `mix[0x1f]`.
#[inline]
pub fn mix_key(view: crate::MixId) -> ConfigKey {
    ConfigKey::field(ConfigField::Mix).with_id(view.into())
}

/// Which mixer view a key names, if it names one at all. The inverse of
/// [`mix_key`].
#[inline]
pub fn mix_of(key: &ConfigKey) -> Option<crate::MixId> {
    match key.as_slice() {
        [
            ConfigSegment::Field(ConfigField::Mix),
            ConfigSegment::Id(id),
        ] => Some((*id).into()),
        _ => None,
    }
}

/// The key one control surface's arrangement is stored under: `surface[0x1f]`.
#[inline]
pub fn surface_key(surface: crate::SurfaceId) -> ConfigKey {
    ConfigKey::field(ConfigField::Surface).with_id(surface.into())
}

/// Which control surface a key names, if it names one at all. The inverse of
/// [`surface_key`].
#[inline]
pub fn surface_of(key: &ConfigKey) -> Option<crate::SurfaceId> {
    match key.as_slice() {
        [
            ConfigSegment::Field(ConfigField::Surface),
            ConfigSegment::Id(id),
        ] => Some((*id).into()),
        _ => None,
    }
}

/// The key one strip template is stored under: `strip-template[0x1f]`. Global
/// rather than per session, because the strip that names one is: a layout is
/// written on the port's own row, and a template only reachable from the
/// session that made it would leave that row naming nothing.
#[inline]
pub fn strip_template_key(template: crate::StripTemplateId) -> ConfigKey {
    ConfigKey::field(ConfigField::StripTemplate).with_id(template.into())
}

/// Which strip template a key names, if it names one at all. The inverse of
/// [`strip_template_key`].
#[inline]
pub fn strip_template_of(key: &ConfigKey) -> Option<crate::StripTemplateId> {
    match key.as_slice() {
        [
            ConfigSegment::Field(ConfigField::StripTemplate),
            ConfigSegment::Id(id),
        ] => Some((*id).into()),
        _ => None,
    }
}

impl fmt::Display for ConfigField {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::{ConfigField, UnknownConfigField, surface_key, surface_of, window_key, window_of};
    use crate::{ConfigKey, SurfaceId, WindowId};

    /// **A bus keeps its MIDI flag the same way a port does.** The retired
    /// `midi` key was the three-way meter setting, and nothing answers to it any
    /// more: a stored row naming it is read as a field this desk does not have,
    /// which is how it is meant to be ignored.
    #[test]
    fn midi_support_is_a_channel_setting_ports_and_buses_both_keep() {
        assert_eq!("midi-enabled".parse(), Ok(ConfigField::MidiEnabled));
        assert_eq!(ConfigField::MidiEnabled.as_str(), "midi-enabled");
        assert!(ConfigField::PORT_ROW.contains(&ConfigField::MidiEnabled));
        assert!(ConfigField::BUS_ROW.contains(&ConfigField::MidiEnabled));
        assert!(!ConfigField::DCA_ROW.contains(&ConfigField::MidiEnabled));

        assert_eq!("midi".parse::<ConfigField>(), Err(UnknownConfigField));
    }

    /// One window's key, and the only way it is read back. A second spelling
    /// anywhere is two rows for one window the first time the two drift.
    #[test]
    fn a_window_key_round_trips_through_its_text() {
        let id = WindowId::new(0x1f);
        let key = window_key(id);

        assert_eq!(key.to_string(), "window[0x1f]");
        assert_eq!(key.to_string().parse::<ConfigKey>(), Ok(key));
        assert_eq!(window_of(&key), Some(id));
    }

    /// Every session-scoped setting arrives by one door, so what tells a
    /// window's key from the rest is that it answers here and they do not.
    #[test]
    fn only_a_window_key_names_a_window() {
        for key in [
            ConfigField::Layout.key(),
            ConfigField::Window.key(),
            "band[0x1f]".parse().unwrap(),
            "window[0]".parse().unwrap(),
            "window[0x1f].gain".parse().unwrap(),
        ] {
            assert_eq!(window_of(&key), None, "{key}");
        }
    }

    /// One surface's key, read back the one way, for the reason the window key
    /// above is: a second spelling is two rows for one surface the moment the
    /// two drift.
    #[test]
    fn a_surface_key_round_trips_through_its_text() {
        let id = SurfaceId::new(0x1f);
        let key = surface_key(id);

        assert_eq!(key.to_string(), "surface[0x1f]");
        assert_eq!(key.to_string().parse::<ConfigKey>(), Ok(key));
        assert_eq!(surface_of(&key), Some(id));
    }

    /// A surface's rows arrive by the same door every other session-scoped
    /// setting does, so what tells one apart is that it answers here.
    #[test]
    fn only_a_surface_key_names_a_surface() {
        for key in [
            ConfigField::Layout.key(),
            ConfigField::Surface.key(),
            window_key(WindowId::new(0x1f)),
            "surface[0]".parse().unwrap(),
            "surface[0x1f].gain".parse().unwrap(),
        ] {
            assert_eq!(surface_of(&key), None, "{key}");
        }
    }

    #[test]
    fn every_field_round_trips_through_its_text() {
        for field in [
            ConfigField::Name,
            ConfigField::Channel,
            ConfigField::Color,
            ConfigField::TextColor,
            ConfigField::StereoLink,
            ConfigField::LowCut,
            ConfigField::Band,
            ConfigField::Bands,
            ConfigField::Width,
        ] {
            assert_eq!(field.as_str().parse(), Ok(field));
        }

        assert_eq!("nonesuch".parse::<ConfigField>(), Err(UnknownConfigField));
    }

    #[test]
    fn solo_safe_is_not_a_configuration_key() {
        assert_eq!("solo-safe".parse::<ConfigField>(), Err(UnknownConfigField));
        assert!("solo-safe".parse::<ConfigKey>().is_err());
    }
}
