//! The Mackie Control vocabulary: which named control a raw MIDI message is.
//!
//! A fixed, positional language, which is why this can exist: nothing about an MCU
//! message says what it is for, but the assignment is part of the protocol rather
//! than something a device chooses — strip 3's fader is pitch bend on channel 3.
//! So a message on a connection somebody said was MCU can be decoded into the
//! control it names, where the same bytes on a raw connection can only be matched.
//!
//! A mapping cannot be written by hand for these: a fader is 14-bit pitch bend,
//! where `api`'s `Trigger` names a note or controller and reads seven bits; and the
//! numbering is the protocol's, so a hand-written `note 0x1a` is an assignment
//! somebody looked up, with nothing on the row saying which control they meant.
//!
//! # The whole table, not the strips
//!
//! This began as the eight controls a strip has, which is what a mapping needs
//! and all a mapping needs: a desk is driven by faders and buttons over strips.
//! It is not what a *monitor* needs. A controller's transport row, its modifiers and
//! its jog wheel are the messages somebody is most likely to be staring at when
//! they open the traffic window, because they are the ones that did not do what
//! was expected — and a vocabulary that had only the strips answered "note 94"
//! for the play key, which is the question restated rather than answered.
//!
//! So the table here is the protocol's own, in full: notes `0x00..=0x70`, the
//! two continuous controllers, and the nine faders. Every entry is checked
//! against every other by `tests::no_two_controls_claim_the_same_note`, which is
//! what makes a table this long safe to read off a manual.
//!
//! # What is not here
//!
//! **The lamps.** Notes `0x71..=0x76` are the SMPTE and beats LEDs, the rude
//! solo light and the relay click: a controller is *told* those and never sends
//! them, so decoding one would name a control nobody can press.
//!
//! **The displays.** The timecode readout, the scribble strips and the meters
//! are sysex and are a different conversation, one about what the desk says
//! rather than what the controller did.

use musli::{Decode, Encode};

use crate::message::{BEND_CENTRE, MidiControl, MidiControlKind};

/// How many strips one MCU unit has. The ninth fader is the master, which is
/// why [`McuControl::MASTER`] is `8` rather than a kind of its own: it is a
/// fader like the eight beside it and is addressed as one.
pub const STRIPS: u8 = 8;

/// Where the run of V-pot controllers starts.
const VPOT_CC: u8 = 0x10;

/// The jog wheel, which is the one controller that is not a V-pot. Its value is
/// a step and not a position, exactly as a V-pot's is.
const JOG_CC: u8 = 0x3c;

/// Which named control on an MCU controller a message belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct McuControl {
    pub kind: McuKind,
    pub strip: u8,
}

impl McuControl {
    /// The ninth fader, which is the master and has no strip of its own.
    pub const MASTER: u8 = 8;

    /// Which control one raw MIDI 1.0 message names, and what it says.
    pub fn decode(data: &[u8]) -> Option<(McuControl, i32)> {
        let [status, a, b, ..] = data else {
            return None;
        };

        // **A data byte has its high bit clear, and one that does not is the
        // next message rather than this one's.** `crate::message` makes the
        // whole argument; what it buys here is that a fader cannot be decoded
        // past what its message can carry from bytes any wire holds, which
        // `tests::arbitrary_bytes_decode_into_the_vocabulary_or_into_nothing`
        // is the guard for. Note that is `carries` and not `span`: a bend holds
        // more than a controller's fader ever sends, and the mixer clamps the
        // difference. See `McuControl::span`.
        if *a >= 0x80 || *b >= 0x80 {
            return None;
        }

        let channel = status & 0x0f;

        match status & 0xf0 {
            // **A fader, and the master is the ninth channel.** Low seven bits
            // first, which is what pitch bend is: `a` is the fine half.
            0xe0 if channel <= Self::MASTER => {
                let value = i32::from(*a) | (i32::from(*b) << 7);

                Some((
                    McuControl {
                        kind: McuKind::Fader,
                        strip: channel,
                    },
                    value,
                ))
            }
            // The two continuous controllers, whose value is a *step* rather
            // than a position -- both turn for ever -- and that is the reading
            // `MidiMode::Relative` already gives a controller, so it is passed
            // on as it arrived.
            0xb0 => Some((McuKind::of_controller(*a)?, i32::from(*b))),
            // Everything else is a button, and a button is a note. A note-off
            // is the release and reads as zero, exactly as a raw pad's does.
            0x90 | 0x80 => {
                let control = McuKind::of_note(*a)?;

                let value = match status & 0xf0 {
                    0x90 => i32::from(*b),
                    _ => 0,
                };

                Some((control, value))
            }
            _ => None,
        }
    }

    /// Which control a message that has *already* been read names.
    ///
    /// **The same table [`McuControl::decode`] reads, entered from the other
    /// side**, and it exists because the desk folds traffic into where each
    /// control is now (`livemix`'s `shared::monitor`) and folds it as the raw
    /// control, which is all a raw connection has. A window drawing that fold
    /// for an MCU controller would otherwise have to keep the bytes as well as
    /// the reading, or name the strip a second time from a second table.
    pub fn of_control(control: MidiControl) -> Option<McuControl> {
        match control.kind {
            MidiControlKind::Bend if control.channel <= Self::MASTER => Some(McuControl {
                kind: McuKind::Fader,
                strip: control.channel,
            }),
            MidiControlKind::Controller => McuKind::of_controller(control.number),
            MidiControlKind::Note => McuKind::of_note(control.number),
            _ => None,
        }
    }

    /// Whether one raw MIDI 1.0 message is this control, and what it says.
    pub fn matches(&self, data: &[u8]) -> Option<i32> {
        let (control, value) = Self::decode(data)?;
        (control == *self).then_some(value)
    }

    /// Where the value a message carries sits, as a span the mixer's own
    /// arithmetic is measured against.
    ///
    /// **A fader's top is `127 << 7`, not the top of a pitch bend.** A controller
    /// sweeps the coarse byte and leaves the fine one at zero, so the highest
    /// value one actually sends is `0x3F80` and not `0x3FFF` -- and dividing by
    /// the wider number left the last 0.78% of every mapped travel unreachable.
    /// Measured: a fader pushed to its stop stopped at +9.7 dBFS on a control
    /// whose top is +10, which is `16256 * 1000 / 16383 = 992` of a thousand-step
    /// travel, exactly.
    ///
    /// A controller that does send both halves is not harmed: `apply_wide` clamps
    /// the value to this, so its last fraction of an inch lands on the top
    /// instead of past it.
    pub fn span(&self) -> i32 {
        match self.kind {
            McuKind::Fader => 127 << 7,
            _ => 127,
        }
    }

    /// **The widest value this control's message can carry**, which is not the
    /// same question as [`McuControl::span`].
    ///
    /// Only feedback asks it. A motorised fader is told where to stand in the
    /// full fourteen bits a pitch bend has, so clamping what livemix *sends* to
    /// what a controller *sends* would park it a fraction below the top of its own
    /// travel.
    pub fn carries(&self) -> i32 {
        match self.kind {
            McuKind::Fader => BEND_CENTRE * 2 - 1,
            _ => 127,
        }
    }

    /// The raw control this appears as, which is how a folded monitor names it.
    pub fn control(&self) -> MidiControl {
        match self.kind {
            // A fader is pitch bend on the strip's own channel, and a bend is
            // one control per channel, so there is nothing to number.
            McuKind::Fader => MidiControl {
                channel: self.strip,
                kind: MidiControlKind::Bend,
                number: 0,
            },
            McuKind::VPot => MidiControl {
                channel: 0,
                kind: MidiControlKind::Controller,
                number: VPOT_CC + self.strip,
            },
            McuKind::Jog => MidiControl {
                channel: 0,
                kind: MidiControlKind::Controller,
                number: JOG_CC,
            },
            // Every other kind is a note, which is what `note` answers for.
            // The fallback is unreachable and is written rather than unwrapped
            // because a panic here is a panic in a browser;
            // `tests::a_control_names_the_message_it_was_decoded_from` is what
            // says it stays unreachable.
            kind => MidiControl {
                channel: 0,
                kind: MidiControlKind::Note,
                number: kind.note().unwrap_or(0) + self.strip,
            },
        }
    }

    /// The message that tells a controller where this control is, if it can be
    /// told at all.
    pub fn feedback(&self, value: i32) -> Option<[u8; 3]> {
        let raw = self.control();

        match raw.kind {
            // Both seven-bit halves, low first, which is what a pitch bend is.
            MidiControlKind::Bend => {
                let value = value.clamp(0, self.carries());

                Some([
                    0xe0 | (raw.channel & 0x0f),
                    (value & 0x7f) as u8,
                    ((value >> 7) & 0x7f) as u8,
                ])
            }
            // A lamp, lit by the note the button sends. Full or nothing: an MCU
            // lamp is on, off, or flashing, and a velocity in between is one
            // more state to invent.
            MidiControlKind::Note => {
                let lit = if value > 0 { 0x7f } else { 0x00 };
                Some([0x90, raw.number, lit])
            }
            // The two encoders, which are the case with nothing to say; see
            // above.
            _ => None,
        }
    }

    /// Whether this control is one of a run, and so has a strip worth naming.
    /// A transport key is one key and "Play 1" is a strip somebody will go
    /// looking for.
    pub fn numbered(&self) -> bool {
        self.kind.count() > 1
    }

    /// Whether this is the ninth of a run of nine, which is the master and is
    /// named rather than numbered.
    pub fn is_master(&self) -> bool {
        self.kind.count() == STRIPS + 1 && self.strip == Self::MASTER
    }

    /// The key naming this control, for a stylesheet and for the browser suite
    /// — the two readers that must not depend on what language a page is in.
    /// [`crate::message::MidiControlKind::key`] is the same idea.
    pub fn key(&self) -> &'static str {
        self.kind.key()
    }
}

impl core::fmt::Display for McuControl {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.is_master() {
            return write!(f, "master-{}", self.kind.key());
        }

        if !self.numbered() {
            return write!(f, "{}", self.kind.key());
        }

        // Counted from one, which is how every controller's manual numbers its
        // strips and how the person holding it will read this back.
        write!(f, "{}-{}", self.kind.key(), self.strip + 1)
    }
}

/// Which kind of MCU control, which is either a run of them across the strips
/// or one key of the controller's own.
///
/// **The names are the manual's**, not a tidier set: somebody reading this
/// window has the controller in front of them, and a key called something livemix
/// invented is one they cannot find.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum McuKind {
    // The three that are not notes.
    Fader,
    VPot,
    Jog,
    // The runs across the strips.
    RecArm,
    Solo,
    Mute,
    Select,
    VPotPress,
    // What the V-pots are showing.
    AssignTrack,
    AssignSend,
    AssignPan,
    AssignPlugin,
    AssignEq,
    AssignInstrument,
    // Which eight strips the controller is looking at.
    BankLeft,
    BankRight,
    ChannelLeft,
    ChannelRight,
    // What the controller is showing.
    Flip,
    GlobalView,
    NameValue,
    SmpteBeats,
    // The function keys, which are a run of eight of their own.
    Function,
    // What global view is showing, which is a key each.
    ViewMidi,
    ViewInputs,
    ViewAudio,
    ViewInstrument,
    ViewAux,
    ViewBusses,
    ViewOutputs,
    ViewUser,
    // The four modifiers, which are held rather than pressed.
    Shift,
    Option,
    Control,
    Alt,
    // Automation, and the group key beside it.
    ReadOff,
    Write,
    Trim,
    Touch,
    Latch,
    Group,
    // The four utilities.
    Save,
    Undo,
    Cancel,
    Enter,
    // The row above the transport.
    Marker,
    Nudge,
    Cycle,
    Drop,
    Replace,
    Click,
    SoloAll,
    // The transport itself.
    Rewind,
    FastForward,
    Stop,
    Play,
    Record,
    // Where the cursor goes, and what the jog wheel does.
    Up,
    Down,
    Left,
    Right,
    Zoom,
    Scrub,
    // The two foot switches.
    UserSwitchA,
    UserSwitchB,
    // Last because it is the top of the note table, at `0x68`.
    FaderTouch,
}

impl McuKind {
    /// Every kind, in the order the protocol lays them out, which is the order
    /// a list of them is offered in.
    pub const ALL: [McuKind; 66] = [
        McuKind::Fader,
        McuKind::VPot,
        McuKind::Jog,
        McuKind::RecArm,
        McuKind::Solo,
        McuKind::Mute,
        McuKind::Select,
        McuKind::VPotPress,
        McuKind::AssignTrack,
        McuKind::AssignSend,
        McuKind::AssignPan,
        McuKind::AssignPlugin,
        McuKind::AssignEq,
        McuKind::AssignInstrument,
        McuKind::BankLeft,
        McuKind::BankRight,
        McuKind::ChannelLeft,
        McuKind::ChannelRight,
        McuKind::Flip,
        McuKind::GlobalView,
        McuKind::NameValue,
        McuKind::SmpteBeats,
        McuKind::Function,
        McuKind::ViewMidi,
        McuKind::ViewInputs,
        McuKind::ViewAudio,
        McuKind::ViewInstrument,
        McuKind::ViewAux,
        McuKind::ViewBusses,
        McuKind::ViewOutputs,
        McuKind::ViewUser,
        McuKind::Shift,
        McuKind::Option,
        McuKind::Control,
        McuKind::Alt,
        McuKind::ReadOff,
        McuKind::Write,
        McuKind::Trim,
        McuKind::Touch,
        McuKind::Latch,
        McuKind::Group,
        McuKind::Save,
        McuKind::Undo,
        McuKind::Cancel,
        McuKind::Enter,
        McuKind::Marker,
        McuKind::Nudge,
        McuKind::Cycle,
        McuKind::Drop,
        McuKind::Replace,
        McuKind::Click,
        McuKind::SoloAll,
        McuKind::Rewind,
        McuKind::FastForward,
        McuKind::Stop,
        McuKind::Play,
        McuKind::Record,
        McuKind::Up,
        McuKind::Down,
        McuKind::Left,
        McuKind::Right,
        McuKind::Zoom,
        McuKind::Scrub,
        McuKind::UserSwitchA,
        McuKind::UserSwitchB,
        McuKind::FaderTouch,
    ];

    /// How many of this control the controller has: nine for the faders, because
    /// the ninth is the master; eight for a run across the strips; and one for
    /// a key that is simply a key.
    pub fn count(self) -> u8 {
        match self {
            McuKind::Fader | McuKind::FaderTouch => STRIPS + 1,
            McuKind::VPot
            | McuKind::VPotPress
            | McuKind::RecArm
            | McuKind::Solo
            | McuKind::Mute
            | McuKind::Select
            | McuKind::Function => STRIPS,
            _ => 1,
        }
    }

    /// **The protocol's own note table**, which is the whole of what this
    /// module knows that a raw connection does not. The first note of a run,
    /// or the only note of a key; `None` for the three controls that are not
    /// notes at all.
    fn note(self) -> Option<u8> {
        let note = match self {
            McuKind::Fader | McuKind::VPot | McuKind::Jog => return None,
            McuKind::RecArm => 0x00,
            McuKind::Solo => 0x08,
            McuKind::Mute => 0x10,
            McuKind::Select => 0x18,
            McuKind::VPotPress => 0x20,
            McuKind::AssignTrack => 0x28,
            McuKind::AssignSend => 0x29,
            McuKind::AssignPan => 0x2a,
            McuKind::AssignPlugin => 0x2b,
            McuKind::AssignEq => 0x2c,
            McuKind::AssignInstrument => 0x2d,
            McuKind::BankLeft => 0x2e,
            McuKind::BankRight => 0x2f,
            McuKind::ChannelLeft => 0x30,
            McuKind::ChannelRight => 0x31,
            McuKind::Flip => 0x32,
            McuKind::GlobalView => 0x33,
            McuKind::NameValue => 0x34,
            McuKind::SmpteBeats => 0x35,
            McuKind::Function => 0x36,
            McuKind::ViewMidi => 0x3e,
            McuKind::ViewInputs => 0x3f,
            McuKind::ViewAudio => 0x40,
            McuKind::ViewInstrument => 0x41,
            McuKind::ViewAux => 0x42,
            McuKind::ViewBusses => 0x43,
            McuKind::ViewOutputs => 0x44,
            McuKind::ViewUser => 0x45,
            McuKind::Shift => 0x46,
            McuKind::Option => 0x47,
            McuKind::Control => 0x48,
            McuKind::Alt => 0x49,
            McuKind::ReadOff => 0x4a,
            McuKind::Write => 0x4b,
            McuKind::Trim => 0x4c,
            McuKind::Touch => 0x4d,
            McuKind::Latch => 0x4e,
            McuKind::Group => 0x4f,
            McuKind::Save => 0x50,
            McuKind::Undo => 0x51,
            McuKind::Cancel => 0x52,
            McuKind::Enter => 0x53,
            McuKind::Marker => 0x54,
            McuKind::Nudge => 0x55,
            McuKind::Cycle => 0x56,
            McuKind::Drop => 0x57,
            McuKind::Replace => 0x58,
            McuKind::Click => 0x59,
            McuKind::SoloAll => 0x5a,
            McuKind::Rewind => 0x5b,
            McuKind::FastForward => 0x5c,
            McuKind::Stop => 0x5d,
            McuKind::Play => 0x5e,
            McuKind::Record => 0x5f,
            McuKind::Up => 0x60,
            McuKind::Down => 0x61,
            McuKind::Left => 0x62,
            McuKind::Right => 0x63,
            McuKind::Zoom => 0x64,
            McuKind::Scrub => 0x65,
            McuKind::UserSwitchA => 0x66,
            McuKind::UserSwitchB => 0x67,
            McuKind::FaderTouch => 0x68,
        };

        Some(note)
    }

    /// Which button one note number is, where it is one at all.
    ///
    /// Read off [`McuKind::note`] rather than out of a second table, which is
    /// what keeps a table this long honest: a key moved in one place and not
    /// the other would be a control that decodes as one thing and is told as
    /// another.
    fn of_note(note: u8) -> Option<McuControl> {
        for kind in McuKind::ALL {
            // The three that are not notes at all, which are skipped rather
            // than answered for: a `?` here would stop the scan at the first
            // of them and lose the whole table behind it.
            let Some(base) = kind.note() else {
                continue;
            };

            if (base..base.saturating_add(kind.count())).contains(&note) {
                return Some(McuControl {
                    kind,
                    strip: note - base,
                });
            }
        }

        None
    }

    /// Which encoder one controller number is. Only two of them: a controller's
    /// LED rings are the same numbers going the other way and are not
    /// something anybody presses.
    fn of_controller(number: u8) -> Option<McuControl> {
        if (VPOT_CC..VPOT_CC + STRIPS).contains(&number) {
            return Some(McuControl {
                kind: McuKind::VPot,
                strip: number - VPOT_CC,
            });
        }

        (number == JOG_CC).then_some(McuControl {
            kind: McuKind::Jog,
            strip: 0,
        })
    }

    /// Which part of the controller this control is on, which is how a list of
    /// sixty-six is offered as a list somebody can read. See [`McuGroup`].
    pub fn group(self) -> McuGroup {
        match self {
            McuKind::Fader
            | McuKind::VPot
            | McuKind::VPotPress
            | McuKind::RecArm
            | McuKind::Solo
            | McuKind::Mute
            | McuKind::Select
            | McuKind::FaderTouch => McuGroup::Strip,
            McuKind::AssignTrack
            | McuKind::AssignSend
            | McuKind::AssignPan
            | McuKind::AssignPlugin
            | McuKind::AssignEq
            | McuKind::AssignInstrument => McuGroup::Assign,
            McuKind::BankLeft
            | McuKind::BankRight
            | McuKind::ChannelLeft
            | McuKind::ChannelRight => McuGroup::Bank,
            McuKind::GlobalView
            | McuKind::ViewMidi
            | McuKind::ViewInputs
            | McuKind::ViewAudio
            | McuKind::ViewInstrument
            | McuKind::ViewAux
            | McuKind::ViewBusses
            | McuKind::ViewOutputs
            | McuKind::ViewUser => McuGroup::View,
            McuKind::Flip | McuKind::NameValue | McuKind::SmpteBeats => McuGroup::Display,
            McuKind::Function | McuKind::UserSwitchA | McuKind::UserSwitchB => McuGroup::Function,
            McuKind::Shift | McuKind::Option | McuKind::Control | McuKind::Alt => {
                McuGroup::Modifier
            }
            McuKind::ReadOff
            | McuKind::Write
            | McuKind::Trim
            | McuKind::Touch
            | McuKind::Latch
            | McuKind::Group => McuGroup::Automation,
            McuKind::Save | McuKind::Undo | McuKind::Cancel | McuKind::Enter => McuGroup::Utility,
            McuKind::Marker
            | McuKind::Nudge
            | McuKind::Cycle
            | McuKind::Drop
            | McuKind::Replace
            | McuKind::Click
            | McuKind::SoloAll
            | McuKind::Rewind
            | McuKind::FastForward
            | McuKind::Stop
            | McuKind::Play
            | McuKind::Record => McuGroup::Transport,
            McuKind::Up
            | McuKind::Down
            | McuKind::Left
            | McuKind::Right
            | McuKind::Zoom
            | McuKind::Scrub
            | McuKind::Jog => McuGroup::Navigation,
        }
    }

    /// The key naming this kind; see [`McuControl::key`].
    pub fn key(self) -> &'static str {
        match self {
            McuKind::Fader => "fader",
            McuKind::VPot => "vpot",
            McuKind::Jog => "jog",
            McuKind::RecArm => "rec-arm",
            McuKind::Solo => "solo",
            McuKind::Mute => "mute",
            McuKind::Select => "select",
            McuKind::VPotPress => "vpot-press",
            McuKind::AssignTrack => "assign-track",
            McuKind::AssignSend => "assign-send",
            McuKind::AssignPan => "assign-pan",
            McuKind::AssignPlugin => "assign-plugin",
            McuKind::AssignEq => "assign-eq",
            McuKind::AssignInstrument => "assign-instrument",
            McuKind::BankLeft => "bank-left",
            McuKind::BankRight => "bank-right",
            McuKind::ChannelLeft => "channel-left",
            McuKind::ChannelRight => "channel-right",
            McuKind::Flip => "flip",
            McuKind::GlobalView => "global-view",
            McuKind::NameValue => "name-value",
            McuKind::SmpteBeats => "smpte-beats",
            McuKind::Function => "function",
            McuKind::ViewMidi => "view-midi",
            McuKind::ViewInputs => "view-inputs",
            McuKind::ViewAudio => "view-audio",
            McuKind::ViewInstrument => "view-instrument",
            McuKind::ViewAux => "view-aux",
            McuKind::ViewBusses => "view-busses",
            McuKind::ViewOutputs => "view-outputs",
            McuKind::ViewUser => "view-user",
            McuKind::Shift => "shift",
            McuKind::Option => "option",
            McuKind::Control => "control",
            McuKind::Alt => "alt",
            McuKind::ReadOff => "read-off",
            McuKind::Write => "write",
            McuKind::Trim => "trim",
            McuKind::Touch => "touch",
            McuKind::Latch => "latch",
            McuKind::Group => "group",
            McuKind::Save => "save",
            McuKind::Undo => "undo",
            McuKind::Cancel => "cancel",
            McuKind::Enter => "enter",
            McuKind::Marker => "marker",
            McuKind::Nudge => "nudge",
            McuKind::Cycle => "cycle",
            McuKind::Drop => "drop",
            McuKind::Replace => "replace",
            McuKind::Click => "click",
            McuKind::SoloAll => "solo-all",
            McuKind::Rewind => "rewind",
            McuKind::FastForward => "fast-forward",
            McuKind::Stop => "stop",
            McuKind::Play => "play",
            McuKind::Record => "record",
            McuKind::Up => "up",
            McuKind::Down => "down",
            McuKind::Left => "left",
            McuKind::Right => "right",
            McuKind::Zoom => "zoom",
            McuKind::Scrub => "scrub",
            McuKind::UserSwitchA => "user-switch-a",
            McuKind::UserSwitchB => "user-switch-b",
            McuKind::FaderTouch => "fader-touch",
        }
    }
}

/// Which part of the controller a control is on.
///
/// **A list of sixty-six answers is not a list**, which is what
/// `web`'s `Select` says of itself: what is behind the button is something
/// somebody reads, so a handful is a menu and a hundred is a search field. The
/// controller is already divided into blocks and the manual already names them, so
/// this is the division the hardware has rather than one invented to shorten a
/// menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum McuGroup {
    Strip,
    Assign,
    Bank,
    View,
    Display,
    Function,
    Modifier,
    Automation,
    Utility,
    Transport,
    Navigation,
}

impl McuGroup {
    /// Every group, in the order the controller reads top to bottom.
    pub const ALL: [McuGroup; 11] = [
        McuGroup::Strip,
        McuGroup::Assign,
        McuGroup::Bank,
        McuGroup::View,
        McuGroup::Display,
        McuGroup::Function,
        McuGroup::Modifier,
        McuGroup::Automation,
        McuGroup::Utility,
        McuGroup::Transport,
        McuGroup::Navigation,
    ];

    /// What is in this group, in the protocol's own order.
    pub fn kinds(self) -> impl Iterator<Item = McuKind> {
        McuKind::ALL
            .into_iter()
            .filter(move |kind| kind.group() == self)
    }

    /// The key naming this group; see [`McuControl::key`].
    pub fn key(self) -> &'static str {
        match self {
            McuGroup::Strip => "strip",
            McuGroup::Assign => "assign",
            McuGroup::Bank => "bank",
            McuGroup::View => "view",
            McuGroup::Display => "display",
            McuGroup::Function => "function",
            McuGroup::Modifier => "modifier",
            McuGroup::Automation => "automation",
            McuGroup::Utility => "utility",
            McuGroup::Transport => "transport",
            McuGroup::Navigation => "navigation",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MidiMessage;

    /// **The two readings of one message agree, whatever channel it came on.**
    ///
    /// The log decodes from the wire and the live table folds from a
    /// [`MidiControl`], and they are two halves of one window: a message the
    /// log calls "V-pot press 5" and the table calls "Ch 2, Note 36" is a
    /// window arguing with itself.
    ///
    /// The channel is the part that had it wrong. [`McuControl::decode`]
    /// matches on the status nibble alone, so a button on channel two decodes;
    /// folding insisted on channel one, so the same message named itself two
    /// ways depending on which half of the window was asked.
    #[test]
    fn a_message_folds_the_way_it_decodes() {
        // A button, a V-pot and a fader, each on a channel that is not the
        // first -- which is the case the two readings used to differ on.
        for data in [
            [0x91, 0x24, 0x7f],
            [0x82, 0x1a, 0x00],
            [0xb3, 0x13, 0x41],
            [0xe3, 0x00, 0x40],
        ] {
            let Some((decoded, _)) = McuControl::decode(&data) else {
                continue;
            };

            let MidiMessage::Voice { control, .. } = MidiMessage::read(&data) else {
                panic!("{data:02x?} is not a voice message, so nothing folds it");
            };

            assert_eq!(
                McuControl::of_control(control),
                Some(decoded),
                "{data:02x?} decodes as {decoded:?} and folds as something else"
            );
        }
    }

    /// **A fader is fourteen bits, which is the whole reason this module
    /// exists.** A trigger reads the second data byte and calls it the value;
    /// doing that to a pitch bend loses the fine half and reads a fader at the
    /// top of its travel as `127` out of `127` — the same number it reads at
    /// every position in the top hundredth of an inch.
    #[test]
    fn a_fader_is_read_at_full_resolution() {
        // Channel 3, low half `0x40`, high half `0x51`.
        let (control, value) = McuControl::decode(&[0xe3, 0x40, 0x51]).unwrap();

        assert_eq!(
            control,
            McuControl {
                kind: McuKind::Fader,
                strip: 3,
            }
        );

        assert_eq!(value, 0x40 | (0x51 << 7));
        // What a fader sends, which is the coarse byte alone; its feedback
        // still uses the whole of a bend. See `McuControl::span`.
        assert_eq!(control.span(), 127 << 7);
        assert_eq!(control.carries(), BEND_CENTRE * 2 - 1);
    }

    /// The ninth fader is the master, and is a fader rather than a kind of its
    /// own: the protocol addresses it as one.
    #[test]
    fn the_ninth_fader_is_the_master() {
        let (control, _) = McuControl::decode(&[0xe8, 0x00, 0x40]).unwrap();

        assert_eq!(control.kind, McuKind::Fader);
        assert_eq!(control.strip, McuControl::MASTER);
        assert!(control.is_master());
        assert_eq!(control.to_string(), "master-fader");
    }

    /// The three assignments the item was written from, which are the ones a
    /// reader can check against a manual.
    #[test]
    fn the_positional_assignments_are_the_protocols_own() {
        let (vpot, value) = McuControl::decode(&[0xb0, 0x13, 0x41]).unwrap();

        assert_eq!(
            vpot,
            McuControl {
                kind: McuKind::VPot,
                strip: 3,
            }
        );

        assert_eq!(value, 0x41);

        let (select, value) = McuControl::decode(&[0x90, 0x1a, 0x7f]).unwrap();

        assert_eq!(
            select,
            McuControl {
                kind: McuKind::Select,
                strip: 2,
            }
        );

        assert_eq!(value, 0x7f);

        // And the release of that same button reads as zero, which is what a
        // raw pad's note-off already reads as.
        let (released, value) = McuControl::decode(&[0x80, 0x1a, 0x40]).unwrap();

        assert_eq!(released, select);
        assert_eq!(value, 0);
    }

    /// **The keys this module was widened for.** The transport row is the one a
    /// person opens the traffic window about, and until these were in the table
    /// the window answered "note 94" for the play key. Read straight off the
    /// protocol's note table, so a reader can check them against a manual.
    #[test]
    fn the_transport_row_is_the_protocols_own() {
        let expected = [
            (0x5b, McuKind::Rewind),
            (0x5c, McuKind::FastForward),
            (0x5d, McuKind::Stop),
            (0x5e, McuKind::Play),
            (0x5f, McuKind::Record),
        ];

        for (note, kind) in expected {
            let (control, value) = McuControl::decode(&[0x90, note, 0x7f])
                .unwrap_or_else(|| panic!("note {note:#04x} is not in the vocabulary"));

            assert_eq!(control, McuControl { kind, strip: 0 });
            assert_eq!(value, 0x7f);

            // A key of the controller's own is one key, so it is named rather than
            // numbered: "Play 1" is a strip somebody would go looking for.
            assert!(!control.numbered());
            assert_eq!(control.to_string(), kind.key());
        }
    }

    /// The jog wheel is the one controller that is not a V-pot, and it turns
    /// for ever: its value is a step, which is what the V-pot beside it already
    /// reads as.
    #[test]
    fn the_jog_wheel_is_a_controller_of_its_own() {
        let (jog, value) = McuControl::decode(&[0xb0, 0x3c, 0x01]).unwrap();

        assert_eq!(
            jog,
            McuControl {
                kind: McuKind::Jog,
                strip: 0,
            }
        );

        assert_eq!(value, 1);
        assert_eq!(jog.span(), 127);
        assert_eq!(jog.feedback(1), None, "the jog wheel was told a position");
    }

    /// **Not everything on the wire is a control**, and the ones that are not
    /// must decode to nothing rather than to the nearest thing: an MCU controller
    /// is sent a clock, and a note outside every run is a button this
    /// vocabulary does not have.
    #[test]
    fn what_is_not_in_the_vocabulary_is_not_guessed_at() {
        assert_eq!(McuControl::decode(&[0xf8]), None);
        assert_eq!(McuControl::decode(&[]), None);
        // The controller a keyboard's volume knob sends, which is not one of
        // the two encoders an MCU has.
        assert_eq!(McuControl::decode(&[0xb0, 0x07, 0x40]), None);
        // **The lamps, which are the reason the table stops at `0x70`.** A
        // controller is told its SMPTE LED and never sends it, so a note here is
        // a control nobody can press.
        for lamp in [0x71, 0x72, 0x73, 0x76, 0x7f] {
            assert_eq!(
                McuControl::decode(&[0x90, lamp, 0x7f]),
                None,
                "note {lamp:#04x} decoded as a control somebody could press"
            );
        }
    }

    /// **Decoding and naming are one table read two ways**, so a message
    /// decoded into a control and that control named back must be the same
    /// message. A second table would drift, quietly, on one button.
    #[test]
    fn a_control_names_the_message_it_was_decoded_from() {
        for kind in McuKind::ALL {
            for strip in 0..kind.count() {
                let control = McuControl { kind, strip };
                let raw = control.control();

                let data = match raw.kind {
                    MidiControlKind::Bend => vec![0xe0 | raw.channel, 0x00, 0x40],
                    MidiControlKind::Controller => vec![0xb0, raw.number, 0x41],
                    _ => vec![0x90, raw.number, 0x7f],
                };

                let (decoded, _) = McuControl::decode(&data)
                    .unwrap_or_else(|| panic!("{control} named a message nothing decodes"));

                assert_eq!(decoded, control);

                // And the same read from the *other* side, which is what a
                // folded monitor has: the raw control and no bytes at all.
                assert_eq!(
                    McuControl::of_control(raw),
                    Some(control),
                    "{control} did not read back off the control it appears as"
                );
            }
        }
    }

    /// **Sixty-six entries written off a manual, checked against each other.**
    /// Two kinds claiming one note is the fault a table this long actually has,
    /// and it does not show up as a compile error or as a wrong reading on the
    /// key that was mistyped: it shows up as the *other* key, the one whose run
    /// was overlapped, quietly answering to somebody else's note.
    #[test]
    fn no_two_controls_claim_the_same_note() {
        let mut claimed = [None; 128];

        for kind in McuKind::ALL {
            let Some(base) = kind.note() else {
                continue;
            };

            for strip in 0..kind.count() {
                let note = base + strip;

                assert!(
                    note < 0x71,
                    "{kind:?} claims note {note:#04x}, which is a lamp"
                );

                let held: &mut Option<McuKind> = &mut claimed[usize::from(note)];

                assert!(
                    held.is_none(),
                    "{kind:?} and {:?} both claim note {note:#04x}",
                    held.unwrap()
                );

                *held = Some(kind);
            }
        }

        // And what claims a note is what is found there, which is the half of
        // it `of_note` decides.
        for (note, kind) in claimed.iter().enumerate() {
            let found = McuKind::of_note(note as u8).map(|control| control.kind);
            assert_eq!(found, *kind, "note {note:#04x} was found as {found:?}");
        }
    }

    /// A name is what a stylesheet and the browser suite read, so two controls
    /// answering to one name is two controls nothing can tell apart.
    #[test]
    fn every_kind_has_a_name_of_its_own() {
        let mut seen = Vec::new();

        for kind in McuKind::ALL {
            let key = kind.key();

            assert!(
                !seen.contains(&key),
                "{kind:?} answers to {key}, which is taken"
            );
            seen.push(key);
        }

        assert_eq!(seen.len(), McuKind::ALL.len());

        // Every kind is in exactly one group, and every group has something in
        // it: a group nothing is in is a menu entry that opens onto nothing.
        for group in McuGroup::ALL {
            assert!(group.kinds().next().is_some(), "{group:?} is empty");
        }

        let grouped = McuGroup::ALL
            .into_iter()
            .map(|group| group.kinds().count())
            .sum::<usize>();

        assert_eq!(grouped, McuKind::ALL.len());
    }

    /// **A fader is told with the same message it sends**, which is the whole
    /// of what makes a motorised controller work: what goes out has to be
    /// something the controller would have sent, or the two ends are speaking
    /// different languages about the same fader.
    #[test]
    fn a_fader_is_told_with_the_message_it_sends() {
        let fader = McuControl {
            kind: McuKind::Fader,
            strip: 3,
        };

        let told = fader.feedback(0x40 | (0x51 << 7)).unwrap();

        assert_eq!(told, [0xe3, 0x40, 0x51]);
        assert_eq!(McuControl::decode(&told), Some((fader, 0x40 | (0x51 << 7))));

        // And a button is lit by its own note, full or nothing.
        let select = McuControl {
            kind: McuKind::Select,
            strip: 2,
        };

        assert_eq!(select.feedback(1), Some([0x90, 0x1a, 0x7f]));
        assert_eq!(select.feedback(0), Some([0x90, 0x1a, 0x00]));

        // A V-pot has no position to be told; a fader's touch is a sensor and
        // is lit like the button it is.
        let vpot = McuControl {
            kind: McuKind::VPot,
            strip: 0,
        };

        assert_eq!(vpot.feedback(64), None, "a V-pot was told a position");
    }

    /// Every message a controller can be told is one it could have sent, which is
    /// what stops a motorised fader and the desk disagreeing about where it is.
    #[test]
    fn what_a_controller_is_told_is_what_it_would_have_sent() {
        for kind in McuKind::ALL {
            for strip in 0..kind.count() {
                let control = McuControl { kind, strip };

                let Some(told) = control.feedback(control.span()) else {
                    continue;
                };

                let (decoded, _) = McuControl::decode(&told).unwrap_or_else(|| {
                    panic!("{control} is told {told:02x?}, which decodes as nothing")
                });

                assert_eq!(decoded, control);
            }
        }
    }

    /// A control matches its own message and nothing else's, which is what a
    /// mapping is read with.
    #[test]
    fn a_control_matches_only_itself() {
        let fader = McuControl {
            kind: McuKind::Fader,
            strip: 3,
        };

        assert_eq!(fader.matches(&[0xe3, 0x00, 0x40]), Some(0x40 << 7));
        assert_eq!(fader.matches(&[0xe4, 0x00, 0x40]), None);
        assert_eq!(fader.matches(&[0xb0, 0x13, 0x41]), None);

        // And a transport key answers to its own note and not to the one beside
        // it, which is the fault a run of five keys written by hand would have.
        let play = McuControl {
            kind: McuKind::Play,
            strip: 0,
        };

        assert_eq!(play.matches(&[0x90, 0x5e, 0x7f]), Some(0x7f));
        assert_eq!(play.matches(&[0x90, 0x5d, 0x7f]), None);
    }

    /// **A seeded generator, because the bytes a controller sends are not the
    /// bytes a decoder has to survive.** `crate::message` makes the argument in
    /// full; what it means here is that a value out of range is a fader drawn
    /// off the end of its own scale, from bytes any wire can carry.
    #[test]
    fn arbitrary_bytes_decode_into_the_vocabulary_or_into_nothing() {
        // xorshift64*, so the sequence is fixed and a failure repeats.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            state = state.wrapping_mul(0x2545_f491_4f6c_dd1d);
            state
        };

        let mut buffer = Vec::new();

        for _ in 0..16_000 {
            let len = (next() % 9) as usize;
            buffer.clear();
            buffer.extend((0..len).map(|_| (next() & 0xff) as u8));

            let Some((control, value)) = McuControl::decode(&buffer) else {
                continue;
            };

            assert!(
                (0..=control.carries()).contains(&value),
                "{buffer:02x?} read as {value} for {control}, which is more than its message carries"
            );

            assert!(
                control.strip < control.kind.count(),
                "{buffer:02x?} read as {control}, which is a strip the controller has not got"
            );

            // And what was decoded is what the same bytes match, which is the
            // reading a mapping acts on.
            assert_eq!(control.matches(&buffer), Some(value));
        }
    }

    /// **A fader pushed to its stop reaches the top of the travel it drives.**
    ///
    /// Reported: a mapped gain stopped at +9.7 dBFS where its top is +10. A
    /// controller sweeps the coarse byte and leaves the fine one at zero, so the
    /// highest it sends is `0x3F80`; measured against the whole of a pitch bend
    /// that is `16256 * 1000 / 16383 = 992` of a thousand-step travel, and 992
    /// on a fader's top segment is 9.67 dB.
    ///
    /// Through `apply_wide` rather than against `span` alone, because the
    /// shortfall was in the arithmetic that *uses* it and a test of the constant
    /// would have passed with the constant wrong.
    #[test]
    fn a_fader_at_its_stop_reaches_the_top_of_the_travel() {
        use crate::binding::{Grip, MidiMode, Takeover, apply_wide};

        let fader = McuControl {
            kind: McuKind::Fader,
            strip: 0,
        };

        // The most a controller actually sends: coarse 127, fine 0.
        let value = fader.matches(&[0xe0, 0x00, 0x7f]).expect("not a fader");
        assert_eq!(value, 127 << 7);

        // A strip's own travel, which is what a gain mapping drives.
        let travel = (0, 1000);

        let outcome = apply_wide(
            MidiMode::Absolute,
            Takeover::default(),
            Grip::default(),
            value,
            fader.span(),
            0,
            travel,
        );

        assert_eq!(
            outcome.position,
            Some(1000),
            "the fader fell short of the top"
        );

        // And a controller that does send both halves lands on the top rather than
        // past it, since the value is clamped to the span.
        let full = fader.matches(&[0xe0, 0x7f, 0x7f]).expect("not a fader");

        let outcome = apply_wide(
            MidiMode::Absolute,
            Takeover::default(),
            Grip::default(),
            full,
            fader.span(),
            0,
            travel,
        );

        assert_eq!(
            outcome.position,
            Some(1000),
            "a full-resolution fader overshot"
        );
    }
}
