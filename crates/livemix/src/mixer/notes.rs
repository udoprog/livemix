//! What a route has left sounding, and how to finish it.

use super::{Accumulator, Event};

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
    releasing: [u128; CHANNELS],
    releasing_sustain: u16,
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
                self.releasing[channel] &= !(1u128 << (note & 0x7f));
            }
            (0xb0, [controller, value, ..]) => match *controller {
                SUSTAIN if *value >= 64 => self.sustained |= 1 << channel,
                SUSTAIN => {
                    self.sustained &= !(1 << channel);
                    self.releasing_sustain &= !(1 << channel);
                }
                ALL_SOUND_OFF | ALL_NOTES_OFF => {
                    *sounding = 0;
                    self.sustained &= !(1 << channel);
                    self.releasing[channel] = 0;
                    self.releasing_sustain &= !(1 << channel);
                }
                RESET_CONTROLLERS => {
                    self.sustained &= !(1 << channel);
                    self.releasing_sustain &= !(1 << channel);
                }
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
        *self = Self::default();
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
        for (channel, wanted) in taken.sounding.iter().enumerate() {
            taken.releasing[channel] = self.releasing[channel] & wanted;
            self.releasing[channel] &= !wanted;
        }
        taken.releasing_sustain = self.releasing_sustain & taken.sustained;
        self.releasing_sustain &= !taken.sustained;
        taken
    }

    pub(crate) fn extend(&mut self, source: Self) {
        for (held, source) in self.sounding.iter_mut().zip(source.sounding) {
            *held |= source;
        }
        self.sustained |= source.sustained;
        for (pending, source) in self.releasing.iter_mut().zip(source.releasing) {
            *pending |= source;
        }
        self.releasing_sustain |= source.releasing_sustain;
    }

    pub(crate) fn pending(&self) -> bool {
        self.releasing_sustain != 0 || self.releasing.iter().any(|c| *c != 0)
    }

    pub(crate) fn queue_release(&mut self) {
        self.releasing = self.sounding;
        self.releasing_sustain = self.sustained;
    }

    /// Finish what fits, retaining the rest for the next cycle.
    pub(crate) fn release(&mut self, into: &mut impl Accumulator) {
        self.queue_release();
        self.flush(into);
    }

    /// Old releases precede new strikes, even if the route was reopened while
    /// its destination was full. These fixed bitmaps never allocate on retry.
    pub(crate) fn flush(&mut self, into: &mut impl Accumulator) {
        for channel in 0..CHANNELS {
            let mut sounding = self.releasing[channel];

            while sounding != 0 {
                let note = sounding.trailing_zeros() as u8;
                sounding &= sounding - 1;

                if !into.try_push(Event {
                    offset: 0,
                    kind: MIDI_1_0,
                    data: &[0x80 | channel as u8, note, 0],
                }) {
                    return;
                }
                self.releasing[channel] &= !(1u128 << note);
                self.sounding[channel] &= !(1u128 << note);
            }
        }

        for channel in 0..CHANNELS {
            if self.releasing_sustain & (1 << channel) != 0 {
                if !into.try_push(Event {
                    offset: 0,
                    kind: MIDI_1_0,
                    data: &[0xb0 | channel as u8, SUSTAIN, 0],
                }) {
                    return;
                }
                self.releasing_sustain &= !(1 << channel);
                self.sustained &= !(1 << channel);
            }
        }
    }

    /// Track only messages admitted by the next accumulator. A rejected off
    /// becomes this route's debt; a rejected strike never becomes a held note.
    pub(crate) fn forward(&mut self, event: Event<'_>, into: &mut impl Accumulator) -> bool {
        self.flush(into);
        if !self.pending() && into.try_push(event) {
            self.observe(event.kind, event.data);
            return true;
        }

        if event.kind == MIDI_1_0 {
            if let [status, key, value, ..] = event.data {
                let channel = usize::from(status & 0x0f);
                match status & 0xf0 {
                    0x80 | 0x90 if status & 0xf0 == 0x80 || *value == 0 => {
                        let held = self.sounding[channel] & (1u128 << (key & 0x7f));
                        self.releasing[channel] |= held;
                        if held != 0 {
                            return false;
                        }
                    }
                    0xb0 => match *key {
                        ALL_NOTES_OFF | ALL_SOUND_OFF => {
                            self.releasing[channel] |= self.sounding[channel];
                            self.releasing_sustain |= self.sustained & (1 << channel);
                            if self.sounding[channel] != 0 || self.sustained & (1 << channel) != 0 {
                                return false;
                            }
                        }
                        RESET_CONTROLLERS | SUSTAIN if *key != SUSTAIN || *value < 64 => {
                            self.releasing_sustain |= self.sustained & (1 << channel);
                            if self.sustained & (1 << channel) != 0 {
                                return false;
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
        into.discard(1);
        false
    }
}

/// Explicit channel-wide stop, unlike a route's source-local note releases.
/// Repeated requests coalesce while admission is pending; restarting a partly
/// admitted sequence could starve its later channels. A new endpoint owes none.
#[derive(Default)]
pub(crate) struct Panic {
    port: api::PortId,
    remaining: u8,
}

impl Panic {
    pub(crate) fn pending(&self) -> bool {
        self.remaining != 0
    }

    pub(crate) fn arm(&mut self, port: api::PortId) {
        if self.remaining == 0 || self.port != port {
            self.port = port;
            self.remaining = 64;
        }
    }

    pub(crate) fn flush(&mut self, port: api::PortId, into: &mut impl Accumulator) {
        if self.port != port {
            *self = Self::default();
            return;
        }
        while self.remaining != 0 {
            let message = 64u8.saturating_sub(self.remaining);
            let controller = match message % 4 {
                0 => SUSTAIN,
                1 => RESET_CONTROLLERS,
                2 => ALL_NOTES_OFF,
                _ => ALL_SOUND_OFF,
            };
            if !into.try_push(Event {
                offset: 0,
                kind: MIDI_1_0,
                data: &[0xb0 | (message / 4), controller, 0],
            }) {
                return;
            }
            self.remaining = self.remaining.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::Events;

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

    #[test]
    fn releases_keep_their_debt_until_all_2064_messages_are_accepted() {
        let mut notes = Notes::default();
        for channel in 0..16 {
            for note in 0..128 {
                notes.observe(MIDI_1_0, &[0x90 | channel, note, 100]);
            }
            notes.observe(MIDI_1_0, &[0xb0 | channel, SUSTAIN, 127]);
        }
        let mut events = Events::default();
        // Start partly full, then keep a transport-sized carry between retries.
        for _ in 0..900 {
            events.push(Event {
                offset: 0,
                kind: MIDI_1_0,
                data: &[0xf8],
            });
        }
        let mut sent = std::collections::BTreeSet::new();
        for _ in 0..30 {
            notes.release(&mut events);
            for event in events.iter().take(127).filter(|e| e.data.len() == 3) {
                assert!(sent.insert(event.data.to_vec()), "a release was repeated");
            }
            events.commit(127);
            events.begin();
        }
        assert!(notes.is_empty());
        assert!(events.is_empty());
        assert_eq!(sent.len(), 2064);
        assert_eq!(events.take_dropped(), 0);
    }

    #[test]
    fn a_deferred_off_precedes_a_later_accepted_retrigger() {
        let mut notes = Notes::default();
        let mut events = Events::default();
        let on = Event {
            offset: 4,
            kind: MIDI_1_0,
            data: &[0x90, 60, 100],
        };
        assert!(notes.forward(on, &mut events));
        events.begin();
        for _ in 0..super::super::events::EVENT_COUNT {
            events.push(Event {
                offset: 0,
                kind: MIDI_1_0,
                data: &[0xf8],
            });
        }
        assert!(!notes.forward(
            Event {
                data: &[0x80, 60, 0],
                ..on
            },
            &mut events
        ));
        assert!(notes.pending());
        assert_eq!(events.take_dropped(), 0);
        assert!(!notes.forward(on, &mut events));
        assert_eq!(
            events.take_dropped(),
            1,
            "the rejected retrigger was dropped"
        );
        events.begin();
        assert!(notes.forward(on, &mut events));
        assert_eq!(
            events.iter().map(|e| e.data.to_vec()).collect::<Vec<_>>(),
            [vec![0x80, 60, 0], vec![0x90, 60, 100]]
        );
        events.begin();
        notes.flush(&mut events);
        assert!(
            events.is_empty(),
            "an old off cannot cut the accepted retrigger"
        );
        notes.release(&mut events);
        assert_eq!(events.iter().count(), 1, "the new strike is still held");
    }

    #[test]
    fn transferring_a_sources_notes_also_transfers_its_release_debt() {
        let mut route = Notes::default();
        route.observe(MIDI_1_0, &[0x90, 60, 100]);
        route.observe(MIDI_1_0, &[0x90, 64, 100]);
        route.queue_release();
        let mut source = Notes::default();
        source.observe(MIDI_1_0, &[0x90, 60, 100]);
        let mut retired = Notes::default();
        retired.extend(route.take(&source));
        assert_eq!(released(&mut route), [vec![0x80, 64, 0]]);
        assert_eq!(released(&mut retired), [vec![0x80, 60, 0]]);
        assert!(!route.pending());
        assert!(!retired.pending());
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
        let mut panic = Panic::default();
        let port = api::PortId::new(1);
        panic.arm(port);
        panic.flush(port, &mut events);

        let sent = events.iter().map(|e| e.data.to_vec()).collect::<Vec<_>>();

        assert_eq!(sent.len(), CHANNELS * 4, "every channel, four messages");

        assert_eq!(sent[0], vec![0xb0, SUSTAIN, 0]);
        assert_eq!(sent[3], vec![0xb0, ALL_SOUND_OFF, 0]);
        assert_eq!(sent[CHANNELS * 4 - 1], vec![0xbf, ALL_SOUND_OFF, 0]);
    }
}
