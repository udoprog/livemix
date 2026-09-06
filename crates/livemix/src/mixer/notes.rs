//! What a route has left sounding, and how to finish it.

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

        if *status < 0x80 {
            return;
        }

        let channel = usize::from(status & 0x0f);
        let Some(sounding) = self.sounding.get_mut(channel) else {
            return;
        };

        match (status & 0xf0, rest) {
            (0x90, [note, velocity, ..]) if *velocity > 0 => {
                *sounding |= 1u128 << (note & 0x7f);
            }
            (0x90, [note, ..]) | (0x80, [note, ..]) => {
                *sounding &= !(1u128 << (note & 0x7f));
            }
            (0xb0, [controller, value, ..]) => match *controller {
                SUSTAIN if *value >= 64 => self.sustained |= 1 << channel,
                SUSTAIN => self.sustained &= !(1 << channel),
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

    pub(crate) fn take(&mut self, source: &Self) -> Self {
        let mut taken = Self::default();
        for ((held, wanted), out) in self
            .sounding
            .iter_mut()
            .zip(source.sounding)
            .zip(&mut taken.sounding)
        {
            *out = *held & wanted;
            *held &= !wanted;
        }
        taken.sustained = self.sustained & source.sustained;
        self.sustained &= !source.sustained;
        taken
    }

    pub(crate) fn extend(&mut self, source: Self) {
        for (held, source) in self.sounding.iter_mut().zip(source.sounding) {
            *held |= source;
        }
        self.sustained |= source.sustained;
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
        notes.observe(MIDI_1_0, &[0x93, 48, 100]);
        notes.observe(MIDI_1_0, &[0xb0, SUSTAIN, 127]);

        let sent = released(&mut notes);

        assert_eq!(
            sent,
            [
                vec![0x80, 60, 0],
                vec![0x80, 64, 0],
                vec![0x83, 48, 0],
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

        notes.observe(UMP, &[0x20, 0x90, 0x3c, 0x64]);
        assert!(notes.is_empty());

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

        assert_eq!(sent[0], vec![0xb0, SUSTAIN, 0]);
        assert_eq!(sent[3], vec![0xb0, ALL_SOUND_OFF, 0]);
        assert_eq!(sent[CHANNELS * 4 - 1], vec![0xbf, ALL_SOUND_OFF, 0]);
    }
}
