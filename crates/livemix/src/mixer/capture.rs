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
    pub(crate) width: usize,
    pub(crate) fold: api::Fold,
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

        let width = self.width.min(MAX_CHANNELS);
        if width == 0 {
            return true;
        }
        if blocks.len() == width && start == 1.0 && end == 1.0 {
            return ring.write(blocks, frames);
        }

        // Refused audio still advances the recording by a full block of silence.
        faded.begin(width, frames);
        if blocks.len() == width || self.fold == api::Fold::Natural {
            let mapping = ChannelMap::fold(blocks.len(), width);
            #[allow(clippy::needless_range_loop)] // indexes several buffers in step
            for destination in 0..width {
                let out = &mut faded.channels[destination];
                for (source, block) in blocks.iter().enumerate() {
                    if mapping.get(source, destination) {
                        let len = out.len().min(block.len());
                        math::add_ramp(&mut out[..len], &block[..len], start, end);
                    }
                }
            }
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

/// Recording capture copies, configured on the control plane by [`Captures::want`].
/// [`Captures::taps`] avoids preparing audio slices for unarmed points.
///
/// Capture precedes playback injection at each tap, preventing self-recording.
/// It records arrivals; the point's meter also includes playback.
/// The lane arm is authoritative; the strip arm is only a proxy and must not be
/// checked independently. Audio and MIDI capture are selected separately by
/// `api::TrackCapture`, narrowed to the point's capabilities. MIDI events carry
/// transport-frame timestamps in their own ring; a lane can fill both rings.
///
/// A full ring drops and counts the block. The process callback cannot wait or
/// allocate; the disk side reports the loss.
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
                    width: want.width,
                    fold: want.fold,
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
            capture.width = want.width;
            capture.fold = want.fold;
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

    /// Queue a piano-roll press until [`Captures::poll`] assigns its transport
    /// frame and applies the ordinary rolling, recording and lane-arm gates.
    /// [`super::Playbacks::audition`] sounds it independently of those gates.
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
    pub(crate) width: usize,
    pub(crate) fold: api::Fold,
    pub(crate) audio: bool,
    pub(crate) notes: bool,
    pub(crate) control: Arc<AtomicTrack>,
    pub(crate) ring: Option<Producer>,
    pub(crate) events: Option<EventProducer>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_layout_maps_matching_and_mismatched_widths_under_both_policies() {
        for from in [1, 2] {
            for to in [1, 2] {
                for fold in [api::Fold::Refuse, api::Fold::Natural] {
                    for gain in [1.0, 0.5] {
                        let (ring, mut consumer) = crate::tracks::Ring::with_seconds(48_000, to, 1);
                        let mut capture = Capture {
                            id: TrackId::new(1),
                            target: TrackTarget::Bus {
                                id: api::BusId::new(1),
                            },
                            insertion: Insertion::PreFader,
                            channels: ChannelMap::AUTO,
                            width: to,
                            fold,
                            audio: true,
                            notes: false,
                            control: AtomicTrack::shared(crate::shared::TrackState {
                                armed: true,
                                gain: 1.0,
                                muted: false,
                                soloed: false,
                            }),
                            ring: Some(ring),
                            events: None,
                            armed: true,
                            faded: Scratch::preallocated(),
                        };
                        let blocks: [&[f32]; 2] = [&[0.25; 8], &[0.5; 8]];
                        assert!(capture.take(&blocks[..from], 8, gain, gain));
                        let mut samples = vec![0.0; 8 * to];
                        assert_eq!(consumer.drain(&mut samples), samples.len());
                        let expected: Vec<_> = (0..to)
                            .map(|channel| {
                                if from != to && fold == api::Fold::Refuse {
                                    0.0
                                } else if from == 1 {
                                    0.25 * gain
                                } else if to == 1 {
                                    0.75 * gain
                                } else {
                                    blocks[channel][0] * gain
                                }
                            })
                            .collect();
                        for frame in samples.chunks_exact(to) {
                            assert_eq!(frame, expected, "{from}->{to}, {fold:?}, gain {gain}");
                        }
                    }
                }
            }
        }
    }
}
