//! What one raw MIDI 1.0 message says.
//!
//! livemix carries a message without reading it — routing a keyboard into a
//! synth is bytes in and bytes out, and [`crate::Trigger`] reads only the two
//! kinds a mapping can listen for. This is the third reader, and the only one
//! that has to understand *everything*: a monitor exists to say what arrived,
//! and a window that could only name a controller message would be a window
//! that says nothing about the controller somebody is trying to debug.
//!
//! # Why the decoding is here and not in the window that draws it
//!
//! Two things read it, and they must agree. The server folds every message into
//! what each source is *currently* doing (see `livemix`'s `shared::monitor`),
//! and the browser draws each logged message as a line. Written twice, the fold
//! and the line would eventually disagree about what a message was — and the
//! one place that shows up is a monitor, whose whole job is to be believed.
//!
//! # Only MIDI 1.0
//!
//! The same limit `mixer::notes` states and for the same reason: UMP is a
//! different encoding, and a decoder that guessed at it would name messages
//! nobody sent. A packet this cannot read is [`MidiMessage::Unknown`], which is
//! an answer — the monitor prints the bytes, and the bytes are what somebody
//! comparing against a manual actually wants.

use musli::{Decode, Encode};

/// The high nibble of each voice message, which is what says what it is.
const NOTE_OFF: u8 = 0x80;
const NOTE_ON: u8 = 0x90;
const AFTERTOUCH: u8 = 0xa0;
const CONTROLLER: u8 = 0xb0;
const PROGRAM: u8 = 0xc0;
const PRESSURE: u8 = 0xd0;
const BEND: u8 = 0xe0;
/// Everything at or above this is a system message and has no channel in it.
const SYSTEM: u8 = 0xf0;

/// What tells a status byte from a data byte. Every data byte in MIDI 1.0 is
/// `0x00..=0x7f`; anything at or above this is a message starting.
///
/// The same number as [`NOTE_OFF`], which is the lowest status there is, and
/// named separately because the two are asked different questions: one is
/// "which message is this", the other "is this a message at all".
const SYSTEM_MIN: u8 = 0x80;

/// What a pitch bend reads as when it is centred, which is what its two
/// seven-bit halves say at rest.
pub const BEND_CENTRE: i32 = 8192;

/// One control on a controller, as the thing a value belongs to.
///
/// **What makes two messages the same control**, which is the whole of what the
/// live half of a monitor is folded on: turn a knob and the second message
/// replaces the first, press another pad and it is a row of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct MidiControl {
    /// The MIDI channel, 0-15. Counted from one wherever a person reads it,
    /// which every controller's manual does.
    pub channel: u8,
    pub kind: MidiControlKind,
    /// Which controller or which note. Zero for the kinds that are one control
    /// per channel — a bend, a program, a channel pressure — since there is
    /// nothing to number.
    pub number: u8,
}

/// Which kind of control a value belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum MidiControlKind {
    /// A key or a pad, numbered by note.
    Note,
    /// A knob, a fader or a switch, numbered by controller.
    Controller,
    /// How hard one key is being held, after it was struck.
    Aftertouch,
    /// How hard the whole channel is being held.
    Pressure,
    /// The wheel.
    Bend,
    /// Which sound is selected.
    Program,
}

impl MidiControlKind {
    /// The key naming this kind, for a stylesheet and for the browser suite —
    /// the two readers that must not depend on what language a page is in.
    /// [`crate::LogLevel::key`] is the same idea.
    pub fn key(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Controller => "controller",
            Self::Aftertouch => "aftertouch",
            Self::Pressure => "pressure",
            Self::Bend => "bend",
            Self::Program => "program",
        }
    }
}

/// One MIDI 1.0 message, read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiMessage {
    /// A voice message: something on a channel moved, and this is where it is
    /// now.
    Voice {
        control: MidiControl,
        /// Where the control is. `0..=127` for everything but a bend, which is
        /// `0..=16383` around [`BEND_CENTRE`].
        value: i32,
        /// Whether the control is *down*. Only a note is ever held: a knob has
        /// a position and nothing else, so this is what tells a chord being
        /// played from one that has been let go.
        held: bool,
    },
    /// A system message: a clock tick, a start, a sysex dump. Carried as the
    /// status byte it announced itself with, since nothing here acts on one and
    /// a monitor prints the bytes beside it anyway.
    System { status: u8 },
    /// Bytes this build cannot read as MIDI 1.0 at all — a UMP packet, or a
    /// message cut short.
    Unknown,
}

impl MidiMessage {
    /// Read one message.
    ///
    /// **A running status is not resolved here.** A message that arrives with
    /// no status byte belongs to whatever came before it, and what came before
    /// is the *port's* business rather than this function's — livemix is handed
    /// whole messages by the graph, one event each, so there is nothing to
    /// carry between them.
    pub fn read(data: &[u8]) -> MidiMessage {
        let Some(&status) = data.first() else {
            return MidiMessage::Unknown;
        };

        if status < SYSTEM_MIN {
            // A data byte where a status byte should be: running status, or a
            // continuation of something this was not given the start of.
            return MidiMessage::Unknown;
        }

        if status >= SYSTEM {
            return MidiMessage::System { status };
        }

        let channel = status & 0x0f;

        // **A data byte has its high bit clear, and one that does not is the
        // next message rather than this one's.** That is the whole of how MIDI
        // 1.0 says where a message ends, and taking a status byte as a value is
        // reading past the end into somebody else's bytes: a note-on whose
        // velocity is `0xcf` is a note-on that was cut short and a new message
        // beginning, not a key struck at 207.
        //
        // It matters because nothing upstream filters this. The graph hands
        // over whatever arrived — a UMP packet a newer bridge sent, a run cut
        // by a full buffer — and a value out of range is drawn by the monitor,
        // scaled by a mapping, and read as a velocity by a meter. Found by
        // `arbitrary_bytes_are_read_without_panicking_or_lying`, on bytes no
        // working controller sends and any wire can carry.
        let data_byte = |index: usize| data.get(index).copied().filter(|b| *b < SYSTEM_MIN);

        let a = data_byte(1);
        let b = data_byte(2);

        let voice = |kind, number, value, held| MidiMessage::Voice {
            control: MidiControl {
                channel,
                kind,
                number,
            },
            value,
            held,
        };

        match (status & 0xf0, a, b) {
            // A note-on with no velocity is a note-off, which is how a great
            // many controllers release a key — read as an "on" it would leave the
            // monitor showing a chord nobody is holding.
            (NOTE_ON, Some(note), Some(velocity)) => voice(
                MidiControlKind::Note,
                note,
                i32::from(velocity),
                velocity > 0,
            ),
            (NOTE_OFF, Some(note), Some(velocity)) => {
                voice(MidiControlKind::Note, note, i32::from(velocity), false)
            }
            (AFTERTOUCH, Some(note), Some(pressure)) => voice(
                MidiControlKind::Aftertouch,
                note,
                i32::from(pressure),
                false,
            ),
            (CONTROLLER, Some(controller), Some(value)) => voice(
                MidiControlKind::Controller,
                controller,
                i32::from(value),
                false,
            ),
            (BEND, Some(low), Some(high)) => voice(
                MidiControlKind::Bend,
                0,
                i32::from(low) | i32::from(high) << 7,
                false,
            ),
            // The two that carry one byte rather than two.
            (PROGRAM, Some(program), _) => {
                voice(MidiControlKind::Program, 0, i32::from(program), false)
            }
            (PRESSURE, Some(pressure), _) => {
                voice(MidiControlKind::Pressure, 0, i32::from(pressure), false)
            }
            _ => MidiMessage::Unknown,
        }
    }

    /// The control this message moved, where it moved one.
    pub fn control(self) -> Option<MidiControl> {
        match self {
            MidiMessage::Voice { control, .. } => Some(control),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AFTERTOUCH, BEND, BEND_CENTRE, CONTROLLER, MidiControl, MidiControlKind, MidiMessage,
        NOTE_OFF, NOTE_ON, PRESSURE, PROGRAM,
    };

    fn control(channel: u8, kind: MidiControlKind, number: u8) -> MidiControl {
        MidiControl {
            channel,
            kind,
            number,
        }
    }

    /// The four a controller actually sends, on a channel that is not the first —
    /// a message read on channel 0 whatever it said would pass every test
    /// written on channel 0.
    #[test]
    fn what_a_controller_sends_is_read_off_it() {
        assert_eq!(
            MidiMessage::read(&[0xb2, 7, 100]),
            MidiMessage::Voice {
                control: control(2, MidiControlKind::Controller, 7),
                value: 100,
                held: false,
            }
        );

        assert_eq!(
            MidiMessage::read(&[0x92, 60, 96]),
            MidiMessage::Voice {
                control: control(2, MidiControlKind::Note, 60),
                value: 96,
                held: true,
            }
        );

        assert_eq!(
            MidiMessage::read(&[0xc2, 5]),
            MidiMessage::Voice {
                control: control(2, MidiControlKind::Program, 0),
                value: 5,
                held: false,
            }
        );

        // Both halves, and the low one first: a bend read the other way round
        // is one that jumps to an end of its travel for a message that moved it
        // by a hair.
        assert_eq!(
            MidiMessage::read(&[0xe2, 0x00, 0x40]),
            MidiMessage::Voice {
                control: control(2, MidiControlKind::Bend, 0),
                value: BEND_CENTRE,
                held: false,
            }
        );
    }

    /// **A note-on with no velocity is a release**, which is how a great many
    /// keyboards let a key go. Read as an "on", a monitor shows a chord that
    /// nobody is holding and never takes it down.
    #[test]
    fn a_key_is_let_go_two_ways_and_both_are_a_release() {
        for release in [[0x90, 60, 0], [0x80, 60, 64]] {
            let MidiMessage::Voice { held, control, .. } = MidiMessage::read(&release) else {
                panic!("{release:?} did not read as a note");
            };

            assert_eq!(control.kind, MidiControlKind::Note);
            assert!(!held, "{release:?} left the key held");
        }
    }

    /// A clock tick is a message like any other and has no channel in it —
    /// masked as a voice message it would read as one on channel 8.
    #[test]
    fn a_system_message_has_no_channel() {
        assert_eq!(
            MidiMessage::read(&[0xf8]),
            MidiMessage::System { status: 0xf8 }
        );

        assert_eq!(
            MidiMessage::read(&[0xf0, 0x43, 0x12, 0xf7]),
            MidiMessage::System { status: 0xf0 }
        );
    }

    /// What cannot be read says so, rather than being guessed at. A UMP packet
    /// opens with a byte that is not a status byte, and a voice message cut
    /// short is not a value anybody should be shown.
    #[test]
    fn what_cannot_be_read_says_so() {
        assert_eq!(MidiMessage::read(&[]), MidiMessage::Unknown);
        assert_eq!(MidiMessage::read(&[0x20, 0x90, 60]), MidiMessage::Unknown);
        assert_eq!(MidiMessage::read(&[0x90, 60]), MidiMessage::Unknown);
    }
    /// **A seeded generator, because the bytes a controller sends are not the
    /// bytes a parser has to survive.**
    ///
    /// Every message this reads comes off a wire that anything can be plugged
    /// into, and the graph hands over whatever arrived — a UMP packet from a
    /// newer bridge, a run cut in half by a full buffer, a device sending
    /// something its own manual does not document. The four tests above cover
    /// what a controller sends when it is working. This covers the rest, which is
    /// the half that reaches a parser as a crash rather than as a message.
    ///
    /// Not a dependency and not a fuzzer: sixteen thousand cases from an
    /// xorshift seeded by a constant, so a failure is reproducible from the
    /// test name alone and the whole thing runs in the time an ordinary test
    /// takes.
    #[test]
    fn arbitrary_bytes_are_read_without_panicking_or_lying() {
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
            // Every length from nothing to longer than any MIDI 1.0 message,
            // since truncation and overrun are different faults.
            let len = (next() % 9) as usize;
            buffer.clear();
            buffer.extend((0..len).map(|_| (next() & 0xff) as u8));

            let message = MidiMessage::read(&buffer);

            // **The invariant every reader of this leans on.** A monitor draws
            // the value, a mapping scales it, and a meter now reads a velocity
            // off it: a number outside its range is a bar off the end of its
            // scale, drawn from bytes anybody can send.
            if let MidiMessage::Voice {
                control,
                value,
                held,
            } = message
            {
                let top = match control.kind {
                    MidiControlKind::Bend => 16_383,
                    _ => 127,
                };

                assert!(
                    (0..=top).contains(&value),
                    "{buffer:02x?} read as {value} for {:?}, which is outside 0..={top}",
                    control.kind
                );

                assert!(
                    control.channel < 16,
                    "{buffer:02x?} read as channel {}",
                    control.channel
                );
                assert!(
                    control.number < 128,
                    "{buffer:02x?} read as number {}",
                    control.number
                );

                // **Only a note is ever held.** What tells a chord being played
                // from one let go, and a knob reported as held would be a key
                // that never lifts.
                assert!(
                    !held || control.kind == MidiControlKind::Note,
                    "{buffer:02x?} read as a held {:?}",
                    control.kind
                );
            }
        }
    }

    /// **A message cut short is not guessed at.** The same rule the datagram
    /// framing keeps: what is missing is not invented from whatever follows.
    ///
    /// Every voice status, truncated at every boundary below its full length.
    /// The two that carry one data byte are the reason this is a table rather
    /// than a loop over a constant: `PROGRAM` and `PRESSURE` are *complete* at
    /// two bytes, so asserting three would be asserting a bug.
    #[test]
    fn a_message_cut_short_reads_as_unknown() {
        for (status, full) in [
            (NOTE_ON, 3),
            (NOTE_OFF, 3),
            (AFTERTOUCH, 3),
            (CONTROLLER, 3),
            (BEND, 3),
            (PROGRAM, 2),
            (PRESSURE, 2),
        ] {
            let whole = [status | 0x05, 0x40, 0x40];

            for cut in 0..full {
                assert_eq!(
                    MidiMessage::read(&whole[..cut]),
                    MidiMessage::Unknown,
                    "{:02x?} cut to {cut} was read as a message",
                    &whole[..full]
                );
            }

            assert_ne!(
                MidiMessage::read(&whole[..full]),
                MidiMessage::Unknown,
                "{:02x?} is a whole message and was not read as one",
                &whole[..full]
            );
        }
    }
}
