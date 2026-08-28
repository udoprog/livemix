//! What a route has left sounding, and how to finish it.
//!
//! Audio carries no state: stop feeding a channel and it goes quiet by itself.
//! MIDI is the opposite — a note-on is a latch, and the thing that clears it is
//! a note-off somebody has to send. A path that closes between the two leaves a
//! note sounding on the far synth until a person finds it and turns it off by
//! hand, which on a stage is the worst kind of fault: loud, continuous, and
//! nowhere near whoever caused it.
//!
//! So every route keeps a note of what it has started, and finishes it when the
//! path closes.
//!
//! # What can and cannot be tracked
//!
//! Only raw MIDI 1.0 is read here. livemix carries a message's kind through
//! without interpreting it (see [`super::Event::kind`]), and that is right for
//! *routing* — but a tracker has to know a note-on when it sees one, and a UMP
//! packet is a different encoding that this does not decode. A route carrying
//! UMP therefore tracks nothing and is left to the panic, which is exactly what
//! the panic is for.
//!
//! Said plainly rather than papered over: a tracker that guessed at an encoding
//! it does not know would emit note-offs for notes that were never on, which is
//! its own kind of stuck note.

use super::{Event, Events};

/// `SPA_CONTROL_Midi`: raw MIDI 1.0 bytes, the one encoding this reads.
pub(crate) const MIDI_1_0: u32 = 2;

/// How many MIDI channels a message can name.
const CHANNELS: usize = 16;

/// The controller number the sustain pedal sends on.
const SUSTAIN: u8 = 64;
/// "All sound off", which stops even what the pedal is holding.
const ALL_SOUND_OFF: u8 = 120;
/// "Reset all controllers", which releases the pedal among other things.
const RESET_CONTROLLERS: u8 = 121;
/// "All notes off", which is what a receiver is asked politely.
const ALL_NOTES_OFF: u8 = 123;

/// What one route has left sounding.
#[derive(Default, Clone)]
pub(crate) struct Notes {
    sounding: [u128; CHANNELS],
    sustained: u16,
}

impl Notes {
    /// Note what one message does to this route, if it is a message this can
    /// read.
    pub(crate) fn observe(&mut self, kind: u32, data: &[u8]) {
        if kind != MIDI_1_0 {
            return;
        }

        let [status, rest @ ..] = data else {
            return;
        };

        // A byte without the high bit is running status — a message continuing
        // the previous one's type, with no type of its own. A sequence hands
        // over whole messages, each with its own status, so one arriving here is
        // a producer livemix cannot follow rather than something to reconstruct.
        if *status < 0x80 {
            return;
        }

        let channel = usize::from(status & 0x0f);
        let Some(sounding) = self.sounding.get_mut(channel) else {
            return;
        };

        match (status & 0xf0, rest) {
            // A note-on of zero velocity *is* a note-off, and always has been:
            // it is what lets a run of notes share one status byte. Reading it
            // as an on is the single most common way a tracker comes to believe
            // a note is sounding forever.
            (0x90, [note, velocity, ..]) if *velocity > 0 => {
                *sounding |= 1u128 << (note & 0x7f);
            }
            (0x90, [note, ..]) | (0x80, [note, ..]) => {
                *sounding &= !(1u128 << (note & 0x7f));
            }
            (0xb0, [controller, value, ..]) => match *controller {
                SUSTAIN if *value >= 64 => self.sustained |= 1 << channel,
                SUSTAIN => self.sustained &= !(1 << channel),
                // The receiver has been told to clear this channel, so what it
                // is holding is no longer this route's to finish.
                ALL_SOUND_OFF | ALL_NOTES_OFF => {
                    *sounding = 0;
                    self.sustained &= !(1 << channel);
                }
                RESET_CONTROLLERS => self.sustained &= !(1 << channel),
                _ => {}
            },
            _ => {}
        }
    }

    /// Whether this route has anything outstanding.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.sustained == 0 && self.sounding.iter().all(|c| *c == 0)
    }

    /// Forget everything, sending nothing.
    #[inline]
    pub(crate) fn forget(&mut self) {
        self.sounding = [0; CHANNELS];
        self.sustained = 0;
    }

    /// Finish everything this route started, into `into`, and forget it.
    pub(crate) fn release(&mut self, into: &mut Events) {
        for (channel, sounding) in self.sounding.iter().enumerate() {
            let mut sounding = *sounding;

            while sounding != 0 {
                let note = sounding.trailing_zeros() as u8;
                sounding &= sounding - 1;

                into.push(Event {
                    offset: 0,
                    kind: MIDI_1_0,
                    data: &[0x80 | channel as u8, note, 0],
                });
            }
        }

        for channel in 0..CHANNELS {
            if self.sustained & (1 << channel) != 0 {
                into.push(Event {
                    offset: 0,
                    kind: MIDI_1_0,
                    data: &[0xb0 | channel as u8, SUSTAIN, 0],
                });
            }
        }

        self.forget();
    }
}

/// Say everything a receiver understands as *stop*, on every channel, whatever
/// anybody believes is playing.
pub(crate) fn panic_into(into: &mut Events) {
    for channel in 0..CHANNELS as u8 {
        for (controller, value) in [
            (SUSTAIN, 0),
            (RESET_CONTROLLERS, 0),
            (ALL_NOTES_OFF, 0),
            (ALL_SOUND_OFF, 0),
        ] {
            into.push(Event {
                offset: 0,
                kind: MIDI_1_0,
                data: &[0xb0 | channel, controller, value],
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn released(notes: &mut Notes) -> Vec<Vec<u8>> {
        let mut events = Events::default();
        notes.release(&mut events);
        events.iter().map(|e| e.data.to_vec()).collect()
    }

    /// **A note-on of zero velocity is a note-off.** The single most common way
    /// a tracker comes to believe a note is sounding forever: it is how a run of
    /// notes shares one status byte, and read as an "on" it latches a bit that
    /// nothing will ever clear.
    #[test]
    fn a_note_on_of_zero_velocity_is_a_note_off() {
        let mut notes = Notes::default();

        notes.observe(MIDI_1_0, &[0x90, 60, 100]);
        assert!(!notes.is_empty());

        notes.observe(MIDI_1_0, &[0x90, 60, 0]);
        assert!(notes.is_empty(), "a zero-velocity on left the note latched");

        // And the ordinary spelling does the same.
        notes.observe(MIDI_1_0, &[0x90, 60, 100]);
        notes.observe(MIDI_1_0, &[0x80, 60, 64]);
        assert!(notes.is_empty());
    }

    /// What was started is what is finished, and the pedal with it.
    #[test]
    fn releasing_finishes_every_note_and_the_pedal() {
        let mut notes = Notes::default();

        notes.observe(MIDI_1_0, &[0x90, 60, 100]);
        notes.observe(MIDI_1_0, &[0x90, 64, 100]);
        // A second channel, to prove the channel is carried rather than assumed.
        notes.observe(MIDI_1_0, &[0x93, 48, 100]);
        notes.observe(MIDI_1_0, &[0xb0, SUSTAIN, 127]);

        let sent = released(&mut notes);

        assert_eq!(
            sent,
            [
                vec![0x80, 60, 0],
                vec![0x80, 64, 0],
                vec![0x83, 48, 0],
                // After the notes: a note-off under a held pedal is held, so the
                // release has to follow.
                vec![0xb0, SUSTAIN, 0],
            ]
        );

        assert!(notes.is_empty(), "releasing forgets what it finished");
        assert!(released(&mut notes).is_empty(), "and says it only once");
    }

    /// A channel the receiver was already told to clear is no longer this
    /// route's to finish, so nothing is sent for it.
    #[test]
    fn a_channel_already_told_to_stop_is_not_finished_again() {
        let mut notes = Notes::default();

        notes.observe(MIDI_1_0, &[0x90, 60, 100]);
        notes.observe(MIDI_1_0, &[0xb0, SUSTAIN, 127]);
        notes.observe(MIDI_1_0, &[0xb0, ALL_NOTES_OFF, 0]);

        assert!(notes.is_empty());
        assert!(released(&mut notes).is_empty());
    }

    /// **An encoding this does not read tracks nothing**, rather than guessing.
    #[test]
    fn an_encoding_this_cannot_read_tracks_nothing() {
        const UMP: u32 = 4;

        let mut notes = Notes::default();

        // A UMP note-on, which is a MIDI 1.0 channel-voice packet in group 0.
        notes.observe(UMP, &[0x20, 0x90, 0x3c, 0x64]);
        assert!(notes.is_empty());

        // And a message too short to be what its status claims.
        notes.observe(MIDI_1_0, &[0x90]);
        notes.observe(MIDI_1_0, &[]);
        assert!(notes.is_empty());
    }

    /// **A panic says stop on every channel whatever anybody believes**, which
    /// is the whole reason it exists: it is reached for exactly when the tracker
    /// is wrong, and releasing "what is sounding" would then send nothing.
    #[test]
    fn a_panic_says_stop_on_every_channel_regardless() {
        let mut events = Events::default();
        panic_into(&mut events);

        let sent = events.iter().map(|e| e.data.to_vec()).collect::<Vec<_>>();

        assert_eq!(sent.len(), CHANNELS * 4, "every channel, four messages");

        // The pedal first and `all sound off` last, which is the order that
        // silences a receiver holding a note under the pedal.
        assert_eq!(sent[0], vec![0xb0, SUSTAIN, 0]);
        assert_eq!(sent[3], vec![0xb0, ALL_SOUND_OFF, 0]);
        // And the last channel is addressed, not just the first.
        assert_eq!(sent[CHANNELS * 4 - 1], vec![0xbf, ALL_SOUND_OFF, 0]);
    }
}
