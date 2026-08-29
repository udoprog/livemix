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
    // What a port or a bus is, as opposed to how it is mixed.
    Name = "name",
    Channel = "channel",
    Color = "color",
    TextColor = "text-color",
    // Whether the desktop offers this strip as a volume control. Keyed rather than
    // columned on all three tables: nothing on the audio path reads it. See
    // `api::DesktopTarget`.
    Desktop = "desktop",

    // Whether this port stands in the graph as a node of its own rather than as a
    // pair of ports on the livemix node. A port is something to be patched to; a
    // node is something the desktop can pick from a list, a media class being
    // carried by a node. Neither replaces the other. A port only, since only a
    // port has anything to expose. See [`ConfigField::Desktop`], which is about
    // being mixed from the panel rather than selected as a device.
    Device = "device",

    // Whether this strip draws a MIDI meter beside its audio one: `auto`, `on`
    // or `off`. See [`MidiMeter`](crate::MidiMeter), which carries the reason
    // this is a setting and not a deduction -- signals do not cross in the
    // routing matrix, so nothing that is *routed* can answer the question.
    Midi = "midi",

    // One control surface: its name, colour, order, whether it is shared, and every
    // port joined to it. See [`Controller`](crate::Controller). A port carries no
    // mark of its own — a connection naming it is one fact in one place.
    Controller = "controller",

    // One device out in the graph, as this desk holds it: a display name and a
    // colour for something livemix did not make and does not own. Keyed by a
    // minted identifier and matched back to a device by the `node.name` in the
    // row; see [`Node`](crate::Node) for why that way round.
    Node = "node",

    // Everything else a strip is, which used to be a column each. Persistence
    // coalesces by key and writes on a clock, so a column and a keyed row cost the
    // same transaction; what a column costs extra is a schema change every time the
    // model grows a field. `Key::PortConfig(id, field)` also coalesces per field,
    // so a fader drag settles into one `gain` row. `gain` and `solo` are already
    // here under other keys — what a name means is decided by what it keys into.
    Ord = "ord",
    Kind = "kind",
    Trim = "trim",
    Polarity = "polarity",
    Mute = "mute",
    SoloSafe = "solo-safe",
    Balance = "balance",
    Analyze = "analyze",
    Meter = "meter",
    Monitor = "monitor",

    // And everything a lane is apart from its two targets, which stay columned
    // because a target is a discriminant and two foreign keys. `insertion` rather
    // than `meter`: a strip's meter is where its reading is taken, a lane's
    // insertion is where it records from and plays into. `ord`, `gain` and `kind`
    // are shared with the strips above.
    Insertion = "insertion",
    Channels = "channels",
    FeedInsertion = "feed-insertion",
    Fold = "fold",
    Armed = "armed",

    // And everything a take is apart from the lane it is on and the recording it
    // plays, which stay columned as foreign keys. These are numbers a hand moves,
    // so the flush coalesces them by key. `ord` and `mute` are shared with the
    // strips above.
    At = "at",
    Offset = "offset",
    Len = "len",

    // And everything a recording is, which is everything about the file it names. A
    // `recordings` row is an identifier, so a half-load leaves a recording that
    // reads as unplayable and is skipped. `channels` is a lane's `ChannelMap` there
    // and a count of the file's channels here.
    File = "file",
    Rate = "rate",
    Format = "format",
    Frames = "frames",
    Started = "started",

    // One rule wiring a channel of this port to the wider graph, addressed by
    // its identifier: `graph-link[0x1f]`.
    //
    // A row on the port rather than a table of its own: a link belongs to one port,
    // is found by asking it, and editing one writes one small row. It holds a whole
    // `crate::GraphLinkConfig` rather than a scalar, so the rule stays a tree in
    // the column.
    GraphLink = "graph-link",

    // Shared dynamics parameters.
    Attack = "attack",
    Release = "release",
    Threshold = "threshold",
    Ratio = "ratio",
    Knee = "knee",
    Makeup = "makeup",
    Detector = "detector",
    StereoLink = "stereo_link",
    Hold = "hold",
    Range = "range",
    LowCut = "low_cut",
    // How far under the threshold a detector has to fall before it lets go. A
    // hold is a time and this is a level, so neither stands in for the other:
    // a signal parked at the threshold outlasts every hold there is.
    Hysteresis = "hysteresis",
    // The band the detector listens through, which is not the band that comes
    // out. Named apart from `low_cut` for that reason -- one is a key filter,
    // the other is on the signal itself.
    KeyLowCut = "key_low_cut",
    KeyHighCut = "key_high_cut",
    // Whether an expander has a slope at all, which is what a ratio of its own
    // cannot say: the top of that control's travel is 20:1, and the answer this
    // holds is the one past every ratio there is.
    Gate = "gate",

    // Equalizer: the band count, one group per band, and the filters either end.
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
    InChain = "in_chain",

    // Reverb.
    Damping = "damping",
    Decay = "decay",
    Diffusion = "diffusion",
    Mix = "mix",
    Predelay = "predelay",
    Size = "size",
    Width = "width",

    // Generator. `freq` and `mix` are shared with the equalizer and the reverb.
    Waveform = "waveform",
    Level = "level",
    Stereo = "stereo",

    // Limiter and the delays. `threshold`, `release`, `damping`, `low_cut` and
    // `mix` are shared with the dynamics plugins and the reverb.
    Lookahead = "lookahead",
    Delay = "delay",
    Time = "time",
    Feedback = "feedback",

    // What the `cache` table holds. Not a setting anybody edits, but a
    // `ConfigField` for the reason every key here is: a closed set that compares as
    // integers, so an unknown row is skipped at load.
    Timings = "timings",
    // The history of take edits: a run of steps and where the cursor is. Written
    // whole rather than as a table, since the cursor moves as often as the list.
    History = "history",

    // The application-level settings, one row of `config` or `session_config` each.
    // Keys rather than fields within a key: what is stored against one is a JSON
    // payload the component that owns it decodes.
    Meters = "meters",
    // How the analyzer is read: how far its plot reaches, and the ramp its levels
    // are coloured on. Its own key beside the meters, the headroom staying where
    // every meter reads it from. `analyzer` and not `analyze`, which is a port's.
    Analyzer = "analyzer",
    Graph = "graph",
    // What one device is asked to run at, keyed by the name it is published under.
    // Beside `graph` rather than inside it: `graph` is one envelope for the desk,
    // where this is a map as long as the machine's device count, and packing it in
    // would mean rewriting the desk's settings to change one device's. Global, a
    // device belonging to the machine.
    Periods = "periods",
    Solo = "solo",
    Layout = "layout",
    // Whether the desk is read in daylight. Session-scoped like the layout
    // beside it and for the same reason: two people on one livemix are looking
    // at one mixer from two screens, and which of them is in a dark room is not
    // a fact about the mixer.
    Theme = "theme",
    // Where livemix listens. Global rather than session-scoped, and the one
    // setting that cannot take effect until the next start; see `ServerConfig`.
    Server = "server",
    // One side dock's share of the viewport: `dock.left`. A key each rather
    // than a pair inside `layout`, because a resize is a *drag*: it writes as
    // fast as the pointer moves, and what moves is one side. Packed together,
    // every frame of it restated the other side as well and announced both to
    // every other screen.
    Dock = "dock",
    Left = "left",
    Right = "right",
    // One window of the workspace, addressed by its identifier:
    // `window[0x1f]`. A row per window rather than a list inside `layout`, so
    // moving one window writes one small row and tells the other screens about
    // that window rather than about the whole arrangement.
    Window = "window",
    // One control surface, addressed by its identifier: `surface[0x1f]`. A row
    // per surface for the reason a mixer has one — arranging one surface is not
    // a reason to restate every other surface the session has. A new word rather
    // than a reuse: nothing else here means a grid of borrowed controls.
    Surface = "surface",
    // One mapping from a message to a control, addressed by its identifier:
    // `midi-binding[0x1f]`. A row each, global, and beside the devices for the
    // reason they are keyed at all — both halves of what this desk does with
    // MIDI in one place, read and written the same way.
    MidiBinding = "midi-binding",
    // What this machine calls itself to another livemix, and the key another one
    // has to present to be let in: `peer`. One row, global, and separate from
    // `server` because that row is *where livemix listens* and this is *who is
    // allowed to arrive* — one is applied at startup and never again, and the
    // other is checked on every connection.
    Peer = "peer",
    // One livemix instance this one is joined to, addressed by its identifier:
    // `peer[0x1f]`. A row each, for the reason a MIDI device has one, and global
    // because a link is a fact about the machine rather than about who is
    // looking at it.
    Peers = "peers",
    // One device on another machine that this one listens to, addressed by the
    // sharing machine and that machine's own identifier for it. Two identifiers,
    // since machines number their devices separately. Stored on the subscriber's
    // side only: the sharing end offers and forgets. Global.
    Shared = "shared",
    // Where recorded audio is kept. Global rather than session-scoped: every
    // session is looking at the same tape, and where it is written is the
    // machine's business. Plural because it names the whole store rather than
    // one track, which is what keeps it apart from the `name`/`color` rows a
    // single track carries in `track_config`.
    Tracks = "tracks",
    // How tall a lane is drawn, in pixels. A track's own rather than a session's
    // for the reason every other row in `track_config` is: the tape is shared,
    // so a lane made tall enough to read is tall for whoever is looking at it.
    Height = "height",
    // How much of the introduction has been read: one version, and everything
    // above it is still owed. Global rather than session-scoped, because what
    // somebody has been shown is a fact about *them* and not about which mixer
    // they happen to be looking at; a session each would tell them again every
    // time they made one.
    Tutorial = "tutorial",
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

    /// The configuration a port carries, in the order a dialog lays it out.
    pub const PORT: [ConfigField; 7] = [
        ConfigField::Name,
        ConfigField::Channel,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Device,
        ConfigField::Midi,
    ];

    /// Everything one port keeps in `port_config`, which is everything about it
    /// except which side of the graph it is on.
    pub const PORT_ROW: [ConfigField; 19] = [
        ConfigField::Ord,
        ConfigField::Kind,
        ConfigField::Name,
        ConfigField::Channel,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Device,
        ConfigField::Midi,
        ConfigField::Trim,
        ConfigField::Polarity,
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
        ConfigField::SoloSafe,
        ConfigField::Balance,
        ConfigField::Analyze,
        ConfigField::Meter,
        ConfigField::Monitor,
    ];

    /// Everything one bus keeps in `bus_config`. A bus is a mix rather than a
    /// place in the graph, so it has no channel and no direction — which leaves
    /// its row as nothing but an identifier.
    pub const BUS_ROW: [ConfigField; 14] = [
        ConfigField::Ord,
        ConfigField::Kind,
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Midi,
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
        ConfigField::SoloSafe,
        ConfigField::Balance,
        ConfigField::Analyze,
        ConfigField::Meter,
    ];

    /// Everything one DCA keeps in `dca_config`. A DCA carries no signal, so
    /// there is no width, no meter, no analyzer and no balance: it is a fader,
    /// a name and a pair of colours.
    pub const DCA_ROW: [ConfigField; 9] = [
        ConfigField::Ord,
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
        ConfigField::SoloSafe,
    ];

    /// The keys a knob-rate burst can have moved, and the only ones
    /// `restate_mixer` writes.
    pub const KNOB_ROW: [ConfigField; 6] = [
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
        ConfigField::SoloSafe,
        ConfigField::Trim,
        ConfigField::Balance,
    ];

    /// The configuration a bus carries. A bus is a mix rather than a place in
    /// the graph, so it has no channel.
    pub const BUS: [ConfigField; 5] = [
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Midi,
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
    pub const DCA: [ConfigField; 4] = [
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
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
    pub const SEND_ROW: [ConfigField; 10] = [
        ConfigField::Enabled,
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
        ConfigField::SoloSafe,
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

    /// Where a plugin stands in its chain, which is everything its row used to
    /// carry apart from its kind.
    pub const PLUGIN_ROW: [ConfigField; 5] = [
        ConfigField::Insertion,
        ConfigField::Ord,
        ConfigField::Enabled,
        ConfigField::Output,
        ConfigField::InChain,
    ];

    /// Everything one lane keeps in `track_config`, which is everything about
    /// it except the two targets — the tap and the feed — that stay columned
    /// because each is a discriminant and a foreign key rather than a value.
    pub const TRACK_ROW: [ConfigField; 13] = [
        ConfigField::Ord,
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Height,
        ConfigField::Insertion,
        ConfigField::Channels,
        ConfigField::FeedInsertion,
        ConfigField::Fold,
        ConfigField::Armed,
        ConfigField::Gain,
        ConfigField::Mute,
        ConfigField::Solo,
    ];

    /// Everything one take keeps in `snippet_config`, which is everything
    /// about it except the two rows it names — its lane and its recording.
    pub const SNIPPET_ROW: [ConfigField; 5] = [
        ConfigField::At,
        ConfigField::Offset,
        ConfigField::Len,
        ConfigField::Ord,
        ConfigField::Mute,
    ];

    /// Everything one recording keeps in `recording_config`, which is
    /// everything about it: a `recordings` row is an identifier and no more.
    pub const RECORDING_ROW: [ConfigField; 6] = [
        ConfigField::File,
        ConfigField::Rate,
        ConfigField::Channels,
        ConfigField::Format,
        ConfigField::Frames,
        ConfigField::Started,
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
        // The macro pairs a variant with its text exactly once, so this checks
        // the pairing is a bijection rather than that any one entry is right.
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
}
