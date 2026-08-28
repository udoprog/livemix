//! Every field name a [`ConfigKey`](crate::ConfigKey) segment can carry.

use core::fmt;
use core::str::FromStr;

use crate::{ConfigKey, ConfigSegment};

macro_rules! fields {
    ($($variant:ident = $text:literal),* $(,)?) => {
        /// One field name in a configuration path.
        ///
        /// A closed set rather than a string, so a [`ConfigKey`] is `Copy` and
        /// two keys compare as a handful of integers rather than as text. It
        /// spans everything that stores settings by key: a plugin's parameters,
        /// and a port's or a bus's own configuration.
        ///
        /// Adding a plugin parameter therefore means adding a variant here. A
        /// name that is not one of these does not parse, so a stored setting
        /// this build has no field for is skipped at load rather than carried
        /// around as something nothing can read.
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
    // Whether the desktop offers this strip as a volume control: a slider in the
    // panel with the mute and the solo beside it. See `api::DesktopTarget`.
    //
    // Keyed rather than a column on each of the three tables, which is what the
    // keyed tables are *for*: it is a fact about what the strip is rather than
    // about how it is mixed, nothing on the audio path reads it, and the one
    // thing it costs a `port_config` row is a row.
    Desktop = "desktop",

    // Whether this port stands in the graph as a **node of its own** rather than
    // as a pair of ports on the one big livemix node.
    //
    // The two are not the same thing said differently. A port on the livemix
    // node is something another application can be *patched* to, by livemix's
    // own patchbay or by a tool like `qpwgraph`; a node of its own is something
    // the desktop can pick from a list — an application's output device, or the
    // system's default microphone — because a media class is carried by a node
    // and there is nowhere on a port to put one. Neither replaces the other: the
    // dedicated node still has ports and is still patchable.
    //
    // A port and not a bus or a DCA, because only a port has anything in the
    // graph to expose. See [`ConfigField::Desktop`], which is the other question
    // about how a strip meets the desktop and is deliberately separate: one is
    // about being *mixed* from the panel, this one about being *selected* as a
    // device.
    Device = "device",

    // Whether this strip draws a MIDI meter beside its audio one: `auto`, `on`
    // or `off`. See [`MidiMeter`](crate::MidiMeter), which carries the reason
    // this is a setting and not a deduction -- signals do not cross in the
    // routing matrix, so nothing that is *routed* can answer the question.
    Midi = "midi",

    // Whether this MIDI port is a **control port**: what a surface is patched
    // into, and what its messages are read as. See [`ConfigField::Midi`] above
    // for the other MIDI-shaped setting, which is about a meter and unrelated.
    //
    // The user's words: *"when a midi port is marked as a control device, it
    // should be connected to a special port called Control which is used for
    // midi mappings"*, and *"the special control midi port should be visible in
    // input routing"*. A port rather than a variant standing in for one, which
    // is the decision `d739bfd3` got backwards.
    //
    // **Either direction, and the two are different things with different
    // names.** On an input this is a *control port*: where a surface is heard.
    // On an output it is a **feedback port**: where a motorised surface is told
    // where its controls are, which is what `EarPort::mouth` used to be before
    // feedback became a port somebody can see and patch.
    //
    // Two names rather than "the control port's other direction", because to a
    // reader they are not one thing said twice: one is listened to and one is
    // spoken on, and calling both "control" made the difference sound
    // incidental. The two are paired by naming the same hardware — see
    // `shared::SharedState::control_mouth`.
    Control = "control",

    // One control surface: its name, its colour, its place in the user's own
    // order, whether it is shared, and every port joined to it. See
    // [`Controller`](crate::Controller).
    Controller = "controller",

    // Whether any machine on the far end of any link may listen to this control
    // port.
    //
    // **Not a wire, and the difference is the whole reason both exist.** Wiring
    // a MIDI port to a peer is a push to one named destination, and what
    // arrives is a *signal* — the events, and nothing about where they came
    // from. This says instead that whoever wants it may subscribe, and what
    // arrives is a *surface*: the events with the identity still on them, which
    // is the only form a mapping can be learned against. See
    // [`Subscription`](crate::Subscription).
    //
    // Only a control port has anything to offer this way, for that reason: an
    // instrument crossing a link is what a wire is for, and one shared this way
    // would arrive with an identity and nowhere to be.
    Advertise = "advertise",

    // **Everything else a strip is, which used to be a column each.**
    //
    // A `ports` row is now an identifier and a direction, a `buses` row and a
    // `dcas` row are an identifier, and all of this lives in the keyed table
    // beside the name and the colours — which is what those tables were made
    // for and what the schema already said about them: "keyed rather than
    // columned so a setting can be added without a schema change".
    //
    // What made that worth doing is the flush. Persistence coalesces by *key*
    // and writes on a clock, so a column and a keyed row cost the same
    // transaction; what a column costs extra is a schema change every time the
    // model grows a field, and a widening `UpsertPort` statement that every
    // layer has to be kept in step with. A `Key::PortConfig(id, field)` also
    // coalesces per *field*, so a fader drag settles into one `gain` row rather
    // than restating the whole strip.
    //
    // `gain` and `solo` are not among them because they are already here — the
    // equalizer's band gain, and the key the global solo settings are stored
    // under. One word is one field: what a name means is decided by what it is a
    // key *into*, so `solo` in `config` is how solo behaves and `solo` in
    // `port_config` is whether this port is in one.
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

    // **And everything a lane is, apart from its two targets**, which stay
    // columned because a target is a discriminant and two foreign keys rather
    // than a value — see the `tracks` table.
    //
    // `insertion` rather than `meter`, because they are not the same question
    // said twice: a strip's `meter` is where its *reading* is taken, and a
    // lane's `insertion` is where it records from and plays back into. A lane
    // has no meter of its own.
    //
    // `ord`, `gain` and `kind` are shared with the strips above, which is the
    // point of a closed set of names: `ord` is a position in a run wherever it
    // appears.
    Insertion = "insertion",
    Channels = "channels",
    FeedInsertion = "feed-insertion",
    Fold = "fold",
    Armed = "armed",

    // **And everything a take is, apart from the lane it is on and the
    // recording it plays**, which stay columned because they are foreign keys:
    // a take whose keyed rows failed to read is a take in the wrong place, and
    // one whose recording failed to read is a take pointed at no audio at all.
    //
    // These are numbers a hand moves — a drag writes `at`, a resize writes
    // `offset` and `len` — so they are exactly what the keyed treatment is for:
    // the flush coalesces them by key and no schema change is needed to give a
    // take another one. `ord` and `mute` are shared with the strips above,
    // which is the point of a closed set of names.
    At = "at",
    Offset = "offset",
    Len = "len",

    // **And everything a recording is, which is everything about the file it
    // names.** A `recordings` row is an identifier, and the identifier is the
    // whole of what a take references — so there is nothing here a half-load
    // could put in the wrong place, only a recording that reads as unplayable
    // and is skipped, which is what an unreadable row already did.
    //
    // `channels` is shared with a lane's, which is the point of a closed set of
    // names: what one means is decided by what it is a key *into*. A lane's is
    // a `ChannelMap`; a recording's is how many channels the file holds.
    File = "file",
    Rate = "rate",
    Format = "format",
    Frames = "frames",
    Started = "started",

    // One rule wiring a channel of this port to the wider graph, addressed by
    // its identifier: `graph-link[0x1f]`.
    //
    // A row on the port rather than a table of its own, for the reason a window
    // is a row on the session rather than a list inside `layout`: a link belongs
    // to exactly one port, it is found by asking that port, and editing one
    // writes one small row rather than restating every link the port has.
    //
    // What it holds is a whole `crate::GraphLinkConfig` rather than a scalar,
    // which is what a keyed value being JSON buys: the rule is a tree, and it
    // stays one in the column instead of being flattened into text nothing but
    // livemix could read.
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

    // Generator. `freq` and `mix` are the equalizer's and the reverb's, which is
    // the point of a shared field name: the same word means the same thing.
    Waveform = "waveform",
    Level = "level",
    Stereo = "stereo",

    // Limiter and the delays. `threshold`, `release`, `damping`, `low_cut` and
    // `mix` are shared with the dynamics plugins and the reverb.
    Lookahead = "lookahead",
    Delay = "delay",
    Time = "time",
    Feedback = "feedback",

    // What the `cache` table holds. Not a setting anybody edits: a cache key is
    // a name for something livemix worked out and would rather not work out
    // again, and it is a `ConfigField` for the same reason every other key here
    // is, so the key is a closed set that compares as integers and a stored row
    // this build has no name for is skipped at load rather than carried around.
    Timings = "timings",
    // The history of take edits: a run of steps and where the cursor is. A cache
    // rather than configuration, and it fits that definition exactly — nobody
    // chose it, and losing the row costs a restart its undo and nothing else.
    // Here rather than in a table of its own because it is written *whole*: what
    // moves is as often the cursor as the list, so rows would be one thing
    // stored as two that can be written apart.
    History = "history",

    // The application-level settings, one row of `config` or `session_config`
    // each. These are keys rather than fields *within* a key: what livemix
    // stores against one of them is a JSON payload the component that owns it
    // decodes, and this is the name it is stored under.
    // `mix` is not among them: it is already here as the reverb's dry/wet, and
    // one word is one field, exactly as `freq` is the equalizer's and the
    // generator's. What a name means is decided by what it is a key *into*.
    Meters = "meters",
    // How the analyzer is *read*: how far down its plot reaches, and the ramp
    // its levels are coloured on. A key of its own beside the meters rather
    // than a field inside them, because what it answers is a different
    // question about a different picture — a meter is a ladder read by height
    // and the analyzer is a field read by colour — and the one thing they do
    // share, the headroom, stays where every meter on the desk reads it from.
    // `analyzer` and not `analyze`: that word is already a port's own, and
    // means whether the mixer is measuring it at all.
    Analyzer = "analyzer",
    Graph = "graph",
    // What one device is asked to run at, keyed by the name it is published
    // under: a whole `DevicePeriods` in one row.
    //
    // Beside `graph` rather than inside it, because it is a different setting
    // about a different thing. `graph` is one envelope for the *desk* — the
    // cycle length, the rate, whether to hold them — and there is exactly one
    // of each however many devices are open. This is a map as long as the
    // machine's device count, and every entry is optional, so packing it into
    // the desk's envelope would mean rewriting the desk's settings to change
    // one device's.
    //
    // Global for the reason `server` and `tracks` are: a device belongs to the
    // machine, and two people looking at one livemix are looking at one set of
    // sound cards.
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
    // One MIDI device this desk has been told about, addressed by its
    // identifier: `midi-device[0x1f]`. A row per device for the reason a window
    // has one — naming a second control surface is not a reason to restate the
    // first — and global rather than session-scoped, because which hardware the
    // mixer listens to is a fact about the machine rather than about who is
    // looking at it.
    MidiDevice = "midi-device",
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
    // machine sharing it and that machine's own identifier for it:
    // `shared[0x1f][0x2c]`. Two identifiers because neither is enough on its own
    // — a device's number is the sharing machine's, and two machines number
    // theirs separately.
    //
    // **Stored on the subscriber's side and nowhere else.** The sharing end
    // offers and forgets, so a subscriber that goes away takes its subscription
    // with it and there is nothing over there to clean up. Global, because which
    // hardware the mixer listens to is a fact about the machine whichever machine
    // the hardware is plugged into.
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
    ///
    /// A cache row is `key TEXT, value ANY`, so what a row *is* depends on its
    /// key and on nothing else: [`ConfigField::Timings`] is a blob, and a key
    /// added later says here what it is. Listing them is what lets a load skip a
    /// row whose key this build does not know rather than guessing at its type.
    pub const CACHE: [ConfigField; 2] = [ConfigField::Timings, ConfigField::History];

    /// The configuration a port carries, in the order a dialog lays it out.
    ///
    /// **What is *announced* as a configuration value**, which is a shorter list
    /// than what is *stored* as one; see [`ConfigField::PORT_ROW`]. Gain, mute
    /// and solo are stored keyed and travel on the coalescing state flag
    /// instead: a config event per fader move is exactly the traffic that flag
    /// exists to avoid.
    pub const PORT: [ConfigField; 9] = [
        ConfigField::Name,
        ConfigField::Channel,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Device,
        ConfigField::Midi,
        ConfigField::Control,
        ConfigField::Advertise,
    ];

    /// Everything one port keeps in `port_config`, which is everything about it
    /// except which side of the graph it is on.
    ///
    /// A `ports` row is an identifier and a direction. Direction stays a column
    /// because it is the one thing with no safe default: a port whose keyed row
    /// failed to load would become an input by accident, and an input is not
    /// merely a differently-configured output — it is on the other side of the
    /// machine.
    pub const PORT_ROW: [ConfigField; 21] = [
        ConfigField::Ord,
        ConfigField::Kind,
        ConfigField::Name,
        ConfigField::Channel,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Desktop,
        ConfigField::Device,
        ConfigField::Midi,
        ConfigField::Control,
        ConfigField::Advertise,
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
    ///
    /// The dirty flag names nothing — it is a bool and an origin, written by
    /// every fader, mute, solo, trim and balance alike — so what it *can* mean
    /// is this list and nothing else. Writing the whole strip for it would put
    /// a port's name and its colours through the same transaction as a fader
    /// drag, which is the write amplification moving these into keyed rows was
    /// supposed to remove rather than invent.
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
    ///
    /// No channel, for the reason a bus has none: a track's width is the width
    /// of whatever it taps, so it is read off the strip rather than set here.
    pub const TRACK: [ConfigField; 4] = [
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
        ConfigField::Height,
    ];

    /// Everything a **send** keeps in `bus_input_link_config`, which is
    /// everything about it except the two strips it joins.
    ///
    /// A send is the one link here with a strip's worth of settings on it — a
    /// fader, a mute, a solo, a tap point — because a send *is* a fader. Keyed,
    /// a drag on one settles into a `gain` row rather than restating the whole
    /// link, which is the same thing the strips gained.
    ///
    /// `enabled` is among them and is what makes a send a send rather than a row
    /// that happens to be there: a missing key reads as `0`, which is a link
    /// that carries nothing.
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
    ///
    /// An absent map is `ChannelMap::NONE`, which is a row that delivers
    /// nothing — and that is how the last tick of a route unticks it rather than
    /// removing the row.
    pub const BUS_OUTPUT_ROW: [ConfigField; 1] = [ConfigField::Channels];

    /// Everything a **direct out** keeps in `port_output_link_config`: the map,
    /// and the point on the source strip it is taken from.
    ///
    /// It has a tap where a bus's destination has none, because it is taken off
    /// a strip rather than off a finished mix. `0` is the never-written sentinel
    /// and means [`crate::DIRECT_OUT_INSERTION`]; resolve it with
    /// `Insertion::direct_out` rather than by hand.
    pub const DIRECT_OUT_ROW: [ConfigField; 2] = [ConfigField::Channels, ConfigField::Insertion];

    /// Where a plugin stands in its chain, which is everything its row used to
    /// carry apart from its kind.
    ///
    /// These share a table with the plugin's *parameters* and are told apart by
    /// being in this list. That is safe rather than merely tidy: no descriptor
    /// names a bare `insertion`, `ord`, `enabled`, `output` or `in_chain` — the
    /// equalizer's `output.gain` is a different key — and a plugin refuses a setting its
    /// descriptor does not name, so a request naming one of these is already
    /// refused and the structure has one door into it.
    ///
    /// `kind` is not here, for the reason `direction` is not in
    /// [`ConfigField::PORT_ROW`]: it decides which plugin is instantiated at
    /// all, so it is the one value with no safe default.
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
    ///
    /// `feed-insertion` is here without the feed target it belongs to, and that
    /// is deliberate rather than an oversight: an insertion has a safe default
    /// and a foreign key does not, so the one that can be read back wrongly is
    /// the one that stays where the schema can cascade it.
    /// `mute` and `solo` are the *lane's own*, not the tapped strip's: a lane
    /// is a thing you silence and audition against the other lanes, which is a
    /// different question from silencing the channel it plays into. See
    /// [`crate::SetTrackStateRequest`].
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
    ///
    /// Those stay columned for the reason a lane's targets do: they are foreign
    /// keys, where a half-load is a take on the wrong lane or a take pointed at
    /// no audio rather than a value that quietly took its default. Everything
    /// here has a safe one — a take at nothing, of no length, at the bottom of
    /// the stack, playing.
    pub const SNIPPET_ROW: [ConfigField; 5] = [
        ConfigField::At,
        ConfigField::Offset,
        ConfigField::Len,
        ConfigField::Ord,
        ConfigField::Mute,
    ];

    /// Everything one recording keeps in `recording_config`, which is
    /// everything about it: a `recordings` row is an identifier and no more.
    ///
    /// **Nothing here is a foreign key and nothing is queried by**, which is
    /// what leaves the row empty where a take's keeps two columns. A recording
    /// is referenced *by* takes, and the reference is to its identifier.
    ///
    /// `file` is among them even though a recording with no file is unplayable:
    /// a missing key reads as an empty name, and an empty name is exactly what
    /// the loader already skipped a row for. Keyed or columned, an unreadable
    /// recording is dropped with a line in the log rather than carried around.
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
///
/// One place rather than one per caller: the client writes it, the server keys a
/// row by it and every other client reads it back, and a key spelled twice is
/// two rows for one window the first time the two spellings drift.
#[inline]
pub fn window_key(id: crate::WindowId) -> ConfigKey {
    ConfigKey::field(ConfigField::Window).with_id(id.into())
}

/// Which window a key names, if it names one at all.
///
/// The inverse of [`window_key`], and the only way anything reads one back:
/// a key of some other shape is not a window's, which is what lets every
/// session-scoped key arrive by one door and be sorted here.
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
///
/// `side` is [`ConfigField::Left`] or [`ConfigField::Right`]; the centre has no
/// share of its own, being what the two of them leave over, so there is no key
/// for it to have.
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
///
/// A key per view rather than one holding all of them, for the reason a window
/// has a key: turning a page or hiding a strip in one mixer used to rewrite
/// every mixer the session had, and hand all of them to every other screen.
///
/// By identifier rather than by position, for the reason [`ConfigSegment::Id`]
/// exists: a mixer outlives the run of tabs it happens to be in, and a position
/// is only a name for as long as nothing before it is closed.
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
///
/// By identifier and one row each, for the two reasons [`mix_key`] gives: a
/// surface outlives the run of tabs it happens to be in, and moving one cell on
/// one surface is not a reason to hand every other surface to every other
/// screen.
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
