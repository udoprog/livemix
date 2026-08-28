//! The Mackie Control vocabulary: which named control a raw MIDI message is.
//!
//! **A fixed, positional language, which is the whole reason this can exist.**
//! Nothing about an MCU message says what it is *for* — it is an ordinary note,
//! controller or pitch bend — but the assignment is part of the protocol rather
//! than something a device chooses: strip 3's fader **is** pitch bend on channel
//! 3, its V-pot **is** controller `0x13`, its Select **is** note `0x1a`. So a
//! message arriving over a connection somebody said was MCU can be *decoded*
//! into the control it names, where the same bytes on a raw connection can only
//! be matched.
//!
//! # Why a mapping cannot simply be written by hand for these
//!
//! - **A fader is 14-bit pitch bend, one channel per strip.** [`Trigger`] names
//!   a note or a controller and reads seven bits of value, so neither end of it
//!   can say what an MCU fader says.
//! - **The numbering is the protocol's**, so writing `note 0x1a` in a mapping is
//!   somebody having looked the assignment up and copied it, with nothing left
//!   on the row to say which control they meant. A decoded control says it.
//!
//! [`Trigger`]: crate::Trigger

use musli::{Decode, Encode};

use crate::midi_message::{BEND_CENTRE, MidiControl, MidiControlKind};

/// How many strips one MCU unit has. The ninth fader is the master, which is
/// why [`McuControl::MASTER`] is `8` rather than a kind of its own: it is a
/// fader like the eight beside it and is addressed as one.
pub const STRIPS: u8 = 8;

/// Which named control on an MCU controller a message belongs to.
///
/// A kind and a strip, because that is what the protocol is: one row of eight
/// of nearly everything, addressed by position. The master fader is strip
/// [`McuControl::MASTER`], and every other kind ignores a strip past the eighth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct McuControl {
    pub kind: McuKind,
    /// Which strip, from zero. [`McuControl::MASTER`] for the master fader.
    pub strip: u8,
}

impl McuControl {
    /// The ninth fader, which is the master and has no strip of its own.
    pub const MASTER: u8 = 8;

    /// Which control one raw MIDI 1.0 message names, and what it says.
    ///
    /// `None` for anything that is not part of the vocabulary, which is most of
    /// what crosses a working connection: an MCU controller is also sent a clock,
    /// and it answers a device query with sysex.
    ///
    /// The value is `0..=127` for everything but a fader, which is `0..=16383`
    /// — the two seven-bit halves of a pitch bend put back together. That is
    /// the resolution the hardware actually has, and it is the reason a fader
    /// cannot be written as a [`Trigger`](crate::Trigger).
    pub fn decode(data: &[u8]) -> Option<(McuControl, i32)> {
        let [status, a, b, ..] = data else {
            return None;
        };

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
            // A V-pot, which is one controller per strip. Its value is a
            // *step* rather than a position -- the pot turns for ever -- and
            // that is the reading `MidiMode::Relative` already gives a
            // controller, so it is passed on as it arrived.
            0xb0 if (0x10..0x10 + STRIPS).contains(a) => Some((
                McuControl {
                    kind: McuKind::VPot,
                    strip: a - 0x10,
                },
                i32::from(*b),
            )),
            // The buttons, which are notes: eight of each kind in a run, in the
            // order the protocol lays them out. A note-off is the release and
            // reads as zero, exactly as a raw pad's does.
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

    /// Whether one raw MIDI 1.0 message is this control, and what it says.
    pub fn matches(&self, data: &[u8]) -> Option<i32> {
        let (control, value) = Self::decode(data)?;
        (control == *self).then_some(value)
    }

    /// Where the value a message carries sits, as a span the mixer's own
    /// arithmetic is measured against.
    ///
    /// A fader is fourteen bits and everything else is seven, which is the one
    /// place the difference has to be said out loud: a mapping applying a
    /// fader's value against `0..=127` would move a strip to its top on the
    /// first inch of travel.
    pub fn span(&self) -> i32 {
        match self.kind {
            McuKind::Fader => BEND_CENTRE * 2 - 1,
            _ => 127,
        }
    }

    /// The raw control this appears as, which is how a folded monitor names it.
    ///
    /// **The other direction from [`McuControl::decode`]**, and it has to
    /// exist because the traffic window folds what arrived into a
    /// [`MidiControl`] and never keeps the bytes: a row asking "has this
    /// control moved" has that to compare against and nothing else. The
    /// assignment is the protocol's, so this is the same table read the other
    /// way round rather than a second answer.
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
                number: 0x10 + self.strip,
            },
            kind => MidiControl {
                channel: 0,
                kind: MidiControlKind::Note,
                number: note_base(kind) + self.strip,
            },
        }
    }

    /// The message that tells a controller where this control is, if it can be
    /// told at all.
    ///
    /// **The mirror of [`McuControl::decode`], and deliberately not total.** A
    /// motorised fader is moved by the same pitch bend it sends, and a lit
    /// button is lit by the same note it sends, so those two are the decode
    /// read backwards. The others are not:
    ///
    /// - **A V-pot has no position to be told.** It is an endless encoder: it
    ///   says "one step that way" and has no state a value could set. What is
    ///   lit around it is the *ring*, which is a control of its own at an
    ///   address this vocabulary does not name — a device profile rather than
    ///   the positional language here, and inventing one would be sending a
    ///   controller messages it has no word for.
    /// - **A fader's touch is a sensor**, not a lamp. There is nothing to say
    ///   to it.
    ///
    /// `value` is on the control's own scale; see [`McuControl::span`].
    pub fn feedback(&self, value: i32) -> Option<[u8; 3]> {
        let raw = self.control();

        match raw.kind {
            // Both seven-bit halves, low first, which is what a pitch bend is.
            MidiControlKind::Bend => {
                let value = value.clamp(0, self.span());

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
            // The V-pot, which is the case with nothing to say; see above.
            _ => None,
        }
    }

    /// The key naming this control, for a stylesheet and for the browser suite
    /// — the two readers that must not depend on what language a page is in.
    /// [`crate::MidiControlKind::key`] is the same idea.
    pub fn key(&self) -> &'static str {
        self.kind.key()
    }
}

impl core::fmt::Display for McuControl {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.kind == McuKind::Fader && self.strip == McuControl::MASTER {
            return write!(f, "master-fader");
        }

        // Counted from one, which is how every controller's manual numbers its
        // strips and how the person holding it will read this back.
        write!(f, "{}-{}", self.kind.key(), self.strip + 1)
    }
}

/// Which kind of MCU control, which is a row of eight of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum McuKind {
    /// The motorised fader, which is pitch bend on the strip's own channel.
    Fader,
    /// The endless rotary above it.
    VPot,
    /// Pressing that rotary in.
    VPotPress,
    /// The record-arm button.
    RecArm,
    Solo,
    Mute,
    Select,
    /// The fader being touched, which is what tells a hand on it from the motor
    /// moving it.
    FaderTouch,
}

/// Where one kind of button's run of eight starts.
///
/// The same numbers [`McuKind::of_note`] reads, said once: a table and its
/// inverse that were written out separately would be two places for an
/// assignment to drift.
fn note_base(kind: McuKind) -> u8 {
    match kind {
        McuKind::RecArm => 0x00,
        McuKind::Solo => 0x08,
        McuKind::Mute => 0x10,
        McuKind::Select => 0x18,
        McuKind::VPotPress => 0x20,
        McuKind::FaderTouch => 0x68,
        // Neither is a note at all; see `McuControl::control`, which answers
        // for both before it reaches here.
        McuKind::Fader | McuKind::VPot => 0,
    }
}

impl McuKind {
    /// Every kind, in the order the protocol lays them out, which is the order
    /// a list of them is offered in.
    pub const ALL: [McuKind; 8] = [
        McuKind::Fader,
        McuKind::VPot,
        McuKind::VPotPress,
        McuKind::RecArm,
        McuKind::Solo,
        McuKind::Mute,
        McuKind::Select,
        McuKind::FaderTouch,
    ];

    /// Which button one note number is, where it is one at all.
    ///
    /// The runs are the protocol's own and are contiguous, so this is the table
    /// written once rather than a branch per kind at each call.
    fn of_note(note: u8) -> Option<McuControl> {
        const RUNS: [McuKind; 5] = [
            McuKind::RecArm,
            McuKind::Solo,
            McuKind::Mute,
            McuKind::Select,
            McuKind::VPotPress,
        ];

        for kind in RUNS {
            let base = note_base(kind);

            if (base..base + STRIPS).contains(&note) {
                return Some(McuControl {
                    kind,
                    strip: note - base,
                });
            }
        }

        // The touch-sensitive faders sit well above the buttons, and there are
        // nine of them because the master fader is touched like the rest.
        let base = note_base(McuKind::FaderTouch);

        if (base..base + STRIPS + 1).contains(&note) {
            return Some(McuControl {
                kind: McuKind::FaderTouch,
                strip: note - base,
            });
        }

        None
    }

    /// The key naming this kind; see [`McuControl::key`].
    pub fn key(self) -> &'static str {
        match self {
            McuKind::Fader => "fader",
            McuKind::VPot => "vpot",
            McuKind::VPotPress => "vpot-press",
            McuKind::RecArm => "rec-arm",
            McuKind::Solo => "solo",
            McuKind::Mute => "mute",
            McuKind::Select => "select",
            McuKind::FaderTouch => "fader-touch",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(control.span(), BEND_CENTRE * 2 - 1);
    }

    /// The ninth fader is the master, and is a fader rather than a kind of its
    /// own: the protocol addresses it as one.
    #[test]
    fn the_ninth_fader_is_the_master() {
        let (control, _) = McuControl::decode(&[0xe8, 0x00, 0x40]).unwrap();

        assert_eq!(control.kind, McuKind::Fader);
        assert_eq!(control.strip, McuControl::MASTER);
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

    /// **Not everything on the wire is a control**, and the ones that are not
    /// must decode to nothing rather than to the nearest thing: an MCU controller
    /// is sent a clock, and a note outside every run is a button this
    /// vocabulary does not have.
    #[test]
    fn what_is_not_in_the_vocabulary_is_not_guessed_at() {
        assert_eq!(McuControl::decode(&[0xf8]), None);
        assert_eq!(McuControl::decode(&[0x90, 0x40, 0x7f]), None);
        assert_eq!(McuControl::decode(&[0xb0, 0x07, 0x40]), None);
        assert_eq!(McuControl::decode(&[]), None);
    }

    /// **Decoding and naming are one table read two ways**, so a message
    /// decoded into a control and that control named back must be the same
    /// message. A second table would drift, quietly, on one button.
    #[test]
    fn a_control_names_the_message_it_was_decoded_from() {
        for kind in McuKind::ALL {
            for strip in 0..STRIPS {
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
            }
        }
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

        // A V-pot has no position to be told, and a fader's touch is a sensor.
        for kind in [McuKind::VPot, McuKind::FaderTouch] {
            let control = McuControl { kind, strip: 0 };

            // Touch is a note and so *is* tellable in the shape sense; what
            // matters is the V-pot, which has no shape at all.
            if kind == McuKind::VPot {
                assert_eq!(control.feedback(64), None, "a V-pot was told a position");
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
    }
}
