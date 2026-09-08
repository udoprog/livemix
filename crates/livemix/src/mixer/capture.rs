//! Copies of the signal a recording track is capturing.
//!
//! Shaped like [`super::Keys`], and for the same reasons: the set is
//! established on the control plane by [`Captures::want`] as tracks are
//! attached, so the process callback walks that set rather than discovering
//! routes. The audio copy helpers ask [`Captures::taps`] before preparing channel
//! slices, so a point with no armed audio capture does not materialize a copy.
//!
//! ## The rule this exists to hold
//!
//! At every tap point, in signal order:
//!
//! ```text
//! tap(analysis, at)    the meter and the spectrum
//! capture(at)          what arrived here      <- this module
//! inject(at)           what a track plays in  <- super::Playback
//! ```
//!
//! Capture reads before injection, so a track can never record itself: the overdub
//! rule made structural rather than checked. It also means this and the meter
//! beside it read different signals — the meter shows what the point carries,
//! playback included, and a recorder shows what reached it.
//!
//! ## Whether a track is capturing
//!
//! The track's own arm and nothing else: a lane is where a take comes from. The
//! button on a strip is a proxy for the lanes tapping it, derived from exactly what
//! is read here, so anding the two asks one question twice — and since they are
//! separate cells they can be made to disagree, which would answer "no" while both
//! controls say yes.
//!
//! ## What a lane takes, which is not one kind
//!
//! A lane says which kinds it takes off its point (`api::TrackCapture`,
//! narrowed by what the point offers), and the two answers are `audio` and
//! `notes` here. Messages go into a ring of their own
//! ([`Capture::take_events`]), each stamped with the transport frame it fell on
//! so the disk side has nothing to infer. Everything else is the same, the rule
//! above included: capture reads before injection, on both halves.
//!
//! **A lane can take both**, which is a lane tapping a bus: a bus is livemix's
//! own summing point and holds samples and messages side by side, where a port
//! carries the one kind its format was negotiated as. Such a lane fills two
//! rings in one cycle and the disk side writes a take of each.
//!
//! ## A block that does not fit is lost, and counted
//!
//! The ring holds a couple of seconds; past that the block is dropped and the ring
//! counts it, reported by the disk side because that is the end allowed to log.
//! Waiting is not available in the process callback and neither is growing.

use std::sync::Arc;

use api::{ChannelMap, Insertion, MAX_CHANNELS, TrackId, TrackTarget};

use crate::audio_math as math;
use crate::shared::AtomicTrack;
use crate::tracks::{EventProducer, Producer};

use super::buffers::{PortChannel, Scratch};
use super::events::Events;
use super::notes::MIDI_1_0;

/// One track's capture, as the audio thread holds it.
pub(crate) struct Capture {
    pub(crate) id: TrackId,
    pub(crate) target: TrackTarget,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) audio: bool,
    pub(crate) notes: bool,
    control: Arc<AtomicTrack>,
    ring: Option<Producer>,
    events: Option<EventProducer>,
    armed: bool,
    faded: Scratch,
}

impl Capture {
    /// Take one block of `channels` channels, at the ramp the tap implies.
    pub(crate) fn take(&mut self, blocks: &[&[f32]], frames: usize, start: f32, end: f32) -> bool {
        if !self.armed || !self.audio {
            return true;
        }

        let Self { ring, faded, .. } = self;

        let Some(ring) = ring.as_mut() else {
            return true;
        };

        if start == 1.0 && end == 1.0 {
            return ring.write(blocks, frames);
        }

        faded.begin_overwrite(blocks.len(), frames);

        for (channel, block) in blocks.iter().enumerate() {
            let Some(out) = faded.channels.get_mut(channel) else {
                continue;
            };

            let len = out.len().min(block.len());
            math::copy_ramp(&mut out[..len], &block[..len], start, end);
        }

        let out: [&[f32]; MAX_CHANNELS] =
            std::array::from_fn(|c| faded.channels.get(c).map(Vec::as_slice).unwrap_or_default());

        ring.write(&out[..faded.len], frames)
    }

    /// Take one cycle's messages, stamped where the transport says they fell.
    /// Answers how many were dropped, which is what a ring the disk side has not
    /// emptied does with them.
    pub(crate) fn take_events(&mut self, events: &Events, position: u64) -> u64 {
        if !self.armed || !self.notes {
            return 0;
        }

        let Some(ring) = self.events.as_mut() else {
            return 0;
        };

        let mut dropped = 0;

        for event in events.iter() {
            let frame = position.saturating_add(u64::from(event.offset));

            if !ring.write(frame, event.kind, event.data) {
                dropped += 1;
            }
        }

        dropped
    }

    /// Take one pressed pitch, stamped at the head of the cycle. Held to the
    /// same arm as [`Capture::take_events`], which is what makes a press and a
    /// message off the wire the same thing to a take.
    pub(crate) fn take_audition(&mut self, data: &[u8], frame: u64) -> bool {
        if !self.armed || !self.notes {
            return true;
        }

        let Some(ring) = self.events.as_mut() else {
            return true;
        };

        ring.write(frame, MIDI_1_0, data)
    }
}

/// **How many pressed pitches are held for the next cycle to stamp.** The queue
/// behind this is emptied into it once a cycle and it is emptied again inside
/// the same cycle, so reaching this means no cycle is running at all -- and a
/// press no cycle will stamp is a press nothing can record.
const AUDITIONED: usize = 64;

/// Every track capturing, and where each of them taps.
#[derive(Default)]
pub(crate) struct Captures {
    tracks: Vec<Capture>,
    dropped: u64,
    position: u64,
    /// Pitches the piano roll has played into a lane, waiting for a cycle to
    /// say what frame they fell on. See [`Captures::audition`].
    auditioned: Vec<(TrackId, [u8; 3])>,
}

impl Captures {
    /// Declare the complete set of tracks that could capture.
    pub(crate) fn want(&mut self, wanted: impl IntoIterator<Item = WantedCapture>) {
        let mut kept: Vec<Capture> = Vec::new();

        for want in wanted {
            let existing = self
                .tracks
                .iter()
                .position(|c| c.id == want.id)
                .map(|at| self.tracks.remove(at));

            let mut capture = match existing {
                Some(capture) => capture,
                None => Capture {
                    id: want.id,
                    target: want.target,
                    insertion: want.insertion,
                    channels: want.channels,
                    audio: want.audio,
                    notes: want.notes,
                    control: want.control.clone(),
                    ring: None,
                    events: None,
                    armed: false,
                    faded: Scratch::preallocated(),
                },
            };

            capture.target = want.target;
            capture.insertion = want.insertion;
            capture.channels = want.channels;
            capture.audio = want.audio;
            capture.notes = want.notes;
            capture.control = want.control;

            if let Some(ring) = want.ring {
                capture.ring = Some(ring);
            }

            if let Some(events) = want.events {
                capture.events = Some(events);
            }

            kept.push(capture);
        }

        self.tracks = kept;
    }

    /// Read every control cell and settle which tracks are capturing.
    ///
    /// `position` is where the playhead stands at the head of this cycle, which
    /// is what a message is stamped against: a MIDI take carries the transport
    /// frame each message fell on, so the disk side has nothing to infer from
    /// how far behind it happens to be.
    pub(crate) fn poll(&mut self, capturing: bool, position: u64) {
        self.dropped = 0;
        self.position = position;

        for capture in &mut self.tracks {
            let state = capture.control.load();

            capture.armed = capturing && state.armed;
        }

        let Captures {
            tracks,
            auditioned,
            dropped,
            ..
        } = self;

        // After the arms and not before them, so a press is answered by the arm
        // this cycle actually has rather than the one the cycle before it had.
        for (track, data) in auditioned.drain(..) {
            let Some(capture) = tracks.iter_mut().find(|c| c.id == track) else {
                continue;
            };

            if !capture.take_audition(&data, position) {
                *dropped = dropped.saturating_add(1);
            }
        }
    }

    /// **One pitch the piano roll played into a lane**, kept for a cycle to
    /// stamp rather than written where it arrives.
    ///
    /// A press lands between cycles, where neither the frame it falls on nor
    /// whether the lane is capturing is settled yet: [`Captures::poll`] is what
    /// reads the arm and the transport, and for this cycle it has not run. So
    /// the message waits, and the poll that decides the lane is capturing is
    /// the one that stamps it.
    ///
    /// **That is the whole of the gate.** A press is recorded on exactly the
    /// terms a message off the wire is -- the transport rolling and recording,
    /// and the lane armed -- because it is written through the same arm rather
    /// than through a second copy of the question. A press that misses any of
    /// them still sounds: [`super::Playbacks::audition`] is a different path
    /// and does not read this one.
    pub(crate) fn audition(&mut self, track: TrackId, note: u8, velocity: u8) {
        if self.auditioned.len() >= AUDITIONED {
            return;
        }

        let note = note & 0x7f;

        let data = match velocity {
            0 => [0x80, note, 0],
            velocity => [0x90, note, velocity.min(127)],
        };

        self.auditioned.push((track, data));
    }

    /// Blocks dropped this cycle because the disk did not keep up.
    #[inline]
    pub(crate) fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Hand one block to every track tapping `target` at `at`.
    pub(crate) fn feed(
        &mut self,
        target: TrackTarget,
        at: Insertion,
        blocks: &[&[f32]],
        frames: usize,
        start: f32,
        end: f32,
    ) {
        let mut dropped = 0;

        for capture in self.tracks.iter_mut().filter(|c| {
            c.armed && c.audio && c.target == target && c.insertion.tap_index() == at.tap_index()
        }) {
            if !capture.take(blocks, frames, start, end) {
                dropped += 1;
            }
        }

        self.dropped = self.dropped.saturating_add(dropped);
    }

    /// Whether anything armed is recording samples off `target`, wherever on it
    /// it taps. A bus with nothing but messages routed into it still owes such a
    /// lane its silence, which is a run of zeroes rather than a gap.
    #[inline]
    pub(crate) fn records_audio(&self, target: TrackTarget) -> bool {
        self.tracks
            .iter()
            .any(|c| c.armed && c.audio && c.target == target)
    }

    /// Whether anything armed is recording samples off `target` at `at`.
    #[inline]
    pub(crate) fn taps(&self, target: TrackTarget, at: Insertion) -> bool {
        self.tracks.iter().any(|c| {
            c.armed && c.audio && c.target == target && c.insertion.tap_index() == at.tap_index()
        })
    }

    /// **Hand one cycle's messages to every MIDI lane tapping `target`**,
    /// wherever on it the lane taps.
    ///
    /// The tap point is what tells two *audio* captures apart, because a fader
    /// and a chain stand between them. Nothing stands between two points of a
    /// MIDI strip: trim, polarity, balance and the fader are arithmetic on
    /// samples and a message is not one, so all four taps carry the same run of
    /// messages and asking which of them a lane named would be four answers to
    /// one question.
    pub(crate) fn capture_events(&mut self, target: TrackTarget, events: &Events) {
        if events.is_empty() {
            return;
        }

        let position = self.position;
        let mut dropped = 0;

        for capture in self
            .tracks
            .iter_mut()
            .filter(|c| c.armed && c.notes && c.target == target)
        {
            dropped += capture.take_events(events, position);
        }

        self.dropped = self.dropped.saturating_add(dropped);
    }

    /// Take a copy of a port's channels at one point, for every track recording it.
    pub(crate) fn capture_channels(
        &mut self,
        track: TrackTarget,
        channels: &[PortChannel],
        duration: usize,
        at: Insertion,
    ) {
        self.capture_faded(track, channels, duration, at, 1.0, 1.0);
    }

    /// The same, with a gain still to be folded in as it is copied.
    pub(crate) fn capture_faded(
        &mut self,
        track: TrackTarget,
        channels: &[PortChannel],
        duration: usize,
        at: Insertion,
        start: f32,
        end: f32,
    ) {
        if !self.taps(track, at) {
            return;
        }

        let count = channels.len().min(MAX_CHANNELS);

        let blocks: [&[f32]; MAX_CHANNELS] = std::array::from_fn(|c| {
            channels
                .get(c)
                .map(|c| c.buffer.as_slice())
                .unwrap_or_default()
        });

        self.feed(track, at, &blocks[..count], duration, start, end);
    }

    /// The same, out of a materialized signal.
    pub(crate) fn capture_scratch(
        &mut self,
        track: TrackTarget,
        scratch: &Scratch,
        duration: usize,
        at: Insertion,
    ) {
        if !self.taps(track, at) {
            return;
        }

        let blocks: [&[f32]; MAX_CHANNELS] =
            std::array::from_fn(|c| scratch.get(c).unwrap_or_default());

        self.feed(track, at, &blocks[..scratch.len], duration, 1.0, 1.0);
    }
}

/// One track's capture, as the control plane declares it.
pub(crate) struct WantedCapture {
    pub(crate) id: TrackId,
    pub(crate) target: TrackTarget,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) audio: bool,
    pub(crate) notes: bool,
    pub(crate) control: Arc<AtomicTrack>,
    pub(crate) ring: Option<Producer>,
    pub(crate) events: Option<EventProducer>,
}
