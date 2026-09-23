//! MIDI 1.0 decoding shared by the server's live-state fold and the browser's
//! message log so both interpret the same bytes. Only MIDI 1.0 is supported;
//! unrecognized packets are [`MidiMessage::Unknown`], displayed as raw bytes.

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
const SYSTEM_MIN: u8 = 0x80;

/// What a pitch bend reads as when it is centred, which is what its two
/// seven-bit halves say at rest.
pub const BEND_CENTRE: i32 = 8192;

/// One control on a controller, as the thing a value belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct MidiControl {
    pub channel: u8,
    pub kind: MidiControlKind,
    pub number: u8,
}

/// Which kind of control a value belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum MidiControlKind {
    Note,
    Controller,
    Aftertouch,
    Pressure,
    Bend,
    Program,
}

impl MidiControlKind {
    /// The key naming this kind, for a stylesheet and for the browser suite —
    /// the two readers that must not depend on what language a page is in.
    /// `api`'s `LogLevel::key` is the same idea.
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
    Voice {
        control: MidiControl,
        value: i32,
        held: bool,
    },
    System {
        status: u8,
    },
    Unknown,
}

impl MidiMessage {
    /// Read one complete MIDI 1.0 message; running status is unsupported.
    /// Data bytes must have their high bit clear: a status byte in a data position
    /// starts another message, not an out-of-range value.
    pub fn read(data: &[u8]) -> MidiMessage {
        let Some(&status) = data.first() else {
            return MidiMessage::Unknown;
        };

        if status < SYSTEM_MIN {
            return MidiMessage::Unknown;
        }

        if status >= SYSTEM {
            return MidiMessage::System { status };
        }

        let channel = status & 0x0f;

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

/// Pitch name with sharps and octave: `60` is `C4`, `0` is `C-1`. Some hardware
/// uses `C3` for `60`; this follows the MIDI specification's octave convention.
pub fn note_name(note: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];

    let note = note & 0x7f;
    let octave = i32::from(note / 12) - 1;

    format!("{}{octave}", NAMES[usize::from(note % 12)])
}

#[cfg(test)]
mod note_name_tests {
    use super::note_name;

    /// **The three a reader checks a table against**, and the ends, which are
    /// where an octave that is counted from minus one goes wrong.
    #[test]
    fn a_note_is_named_by_its_pitch_and_octave() {
        assert_eq!(note_name(0), "C-1");
        assert_eq!(note_name(60), "C4");
        assert_eq!(note_name(69), "A4");
        assert_eq!(note_name(127), "G9");

        // Every number names something, and the vocabulary is twelve long.
        for note in 0..=127u8 {
            let name = note_name(note);
            assert!(!name.is_empty(), "{note} is called nothing");
        }
    }
}
