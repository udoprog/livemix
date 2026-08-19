//! Takes summed back into the mixer, where they were captured from.
//!
//! The other half of [`super::Captures`], and shaped like it. A track injects at
//! **the same point it taps**, which is what makes a take play back through
//! exactly what it was recorded through: a take captured before an equalizer is
//! heard through that equalizer, and one captured after it is not equalized
//! twice.
//!
//! ## Where the block comes from
//!
//! A ring the disk side keeps topped up from wherever the playhead is,
//! *including while the transport is stopped*. That is why pressing play is
//! immediate rather than a quarter second of silence: the audio is already
//! there. See [`crate::tracks::Store`].
//!
//! ## What a seek does
//!
//! Everything already read ahead is from before it, so none of it is what is
//! wanted. Rather than draining the ring from this end — which would be the
//! audio thread doing the disk side's tidying — each side carries the
//! transport's seek generation, and this one simply refuses to read a ring whose
//! generation is not the one it polled. The disk side notices the same change
//! and starts refilling from the new position. The cost is a cycle or two of
//! silence after a seek, which is what a seek sounds like anyway.
//!
//! ## An underrun is silence, not a repeat
//!
//! A ring that has not been filled in time contributes nothing to the block it
//! was asked for. Nothing is held over and nothing is played twice: a buffer
//! re-read would loop its last block round the strip for as long as the disk was
//! behind, which is the one failure that sounds like a fault rather than like a
//! gap.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use api::{ChannelMap, Insertion, TrackId, TrackTarget};

use crate::audio_math as math;
use crate::gain_smoother::GainSmoother;
use crate::shared::AtomicTrack;
use crate::tracks::Consumer;

use super::buffers::{PortChannel, Scratch};

/// One track's playback, as the audio thread holds it.
pub(crate) struct Playback {
    pub(crate) id: TrackId,
    pub(crate) target: TrackTarget,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    control: Arc<AtomicTrack>,
    /// What the lane plays, as the disk side and this one both read it.
    arrangement: Arc<AtomicU64>,
    /// Where audio to play arrives. `None` until the ring has been claimed.
    ring: Option<Consumer>,
    /// The playback fader.
    ///
    /// A smoother like every other gain here, and mute is its *target* rather
    /// than a branch, so a track fades out rather than stepping at a block
    /// boundary. Nothing about a track's fader is different from a strip's
    /// except what it is applied to.
    gain: GainSmoother,
    /// Whether the smoother has anywhere left to go, settled per cycle.
    playing: bool,
    /// This cycle's block, de-interleaved out of the ring.
    block: Scratch,
    /// Whether `block` holds this cycle's audio. An underrun leaves it false,
    /// and nothing is summed anywhere.
    ready: bool,
    /// How wide the ring's frames are.
    width: usize,
    /// Reused for the interleaved read, so the process path never allocates.
    interleaved: Vec<f32>,
    /// Which seek this track's ring holds audio for.
    generation: u32,
    /// Whether this lane is waiting for the disk after being told that what it
    /// held is no longer wanted.
    ///
    /// A seek and an edit both empty the ring, and the disk refills on its own
    /// clock — so for the cycles in between there is nothing to read, and that
    /// is expected rather than late. Counting it lit the xrun badge every time
    /// the playhead was dragged.
    waiting: bool,
    /// Which arrangement it holds audio for.
    ///
    /// The other reason everything read ahead can stop being what is wanted: a
    /// take moved, cut, resized or restacked changes audio that has already been
    /// read. Compared exactly as `generation` is, and for the same reason — see
    /// `shared::Track::arrangement`.
    played: u64,
}

impl Playback {
    /// The block this track contributes, if it has one.
    #[inline]
    pub(crate) fn blocks(&self) -> Option<&Scratch> {
        self.ready.then_some(&self.block)
    }

    /// The ramp its fader is at across this block.
    #[inline]
    pub(crate) fn ramp(&self) -> (f32, f32) {
        (self.gain.previous(), self.gain.current())
    }

    /// Sum this track's block into a materialized signal.
    ///
    /// What a bus's mix is, and what an input port's post-fader block is once
    /// something has caused it to exist.
    pub(crate) fn inject_scratch(&self, out: &mut Scratch, scale: f32) {
        let to = out.len;

        self.fold(to, scale, |d, input, start, end| {
            let Some(out) = out.channels.get_mut(d) else {
                return;
            };

            let len = out.len().min(input.len());
            math::add_ramp(&mut out[..len], &input[..len], start, end);
        });
    }

    /// Sum this track's block into a port's channels.
    ///
    /// What an input port's own block is, and what an output port's accumulator
    /// is. An inactive channel is skipped rather than written: it takes no part
    /// in the cycle, and writing it would be putting audio somewhere nothing
    /// reads.
    pub(crate) fn inject_channels(&self, out: &mut [PortChannel], scale: f32) {
        let to = out.len();

        self.fold(to, scale, |d, input, start, end| {
            let Some(out) = out.get_mut(d).filter(|c| c.active) else {
                return;
            };

            let len = out.buffer.len().min(input.len());
            math::add_ramp(&mut out.buffer[..len], &input[..len], start, end);
        });
    }

    /// Walk this track's block against `to` destination channels.
    ///
    /// The fold and the ramp are asked once here rather than at each of the two
    /// shapes above, so the two cannot come to disagree about which of a track's
    /// channels reaches which of a strip's.
    ///
    /// Nothing happens when there is no block, which is an underrun, a muted
    /// track that has finished fading, or a lane with nothing under the
    /// playhead — all three of which are silence and none of which is a special
    /// case here.
    fn fold(&self, to: usize, scale: f32, mut write: impl FnMut(usize, &[f32], f32, f32)) {
        let Some(block) = self.blocks() else {
            return;
        };

        let (start, end) = self.ramp();

        if start == 0.0 && end == 0.0 {
            return;
        }

        let from = block.len;
        let delivery = self.channels.resolve(from, to);

        for d in 0..to {
            for s in (0..from).filter(|&s| delivery.get(s, d)) {
                let Some(input) = block.get(s) else {
                    continue;
                };

                write(d, input, start * scale, end * scale);
            }
        }
    }
}

/// Every track playing back, and where each of them injects.
#[derive(Default)]
pub(crate) struct Playbacks {
    tracks: Vec<Playback>,
    /// Blocks that were not ready this cycle, so the track played silence.
    ///
    /// Counted here and folded into the cycle's [`Health`] rather than logged,
    /// because it is an xrun: the same reading, on the same window, beside the
    /// ones the graph causes. Reset by [`Playbacks::poll`], so what is read after
    /// a cycle is that cycle's.
    ///
    /// [`Health`]: crate::shared::Health
    starved: u64,
}

impl Playbacks {
    /// Declare the complete set of tracks that could play.
    ///
    /// Control plane only. See [`super::Captures::want`]; anything already here
    /// keeps its ring and its smoother, so a track that was renamed does not
    /// jump to its own level.
    pub(crate) fn want(&mut self, wanted: impl IntoIterator<Item = WantedPlayback>) {
        let mut kept: Vec<Playback> = Vec::new();

        for want in wanted {
            let existing = self
                .tracks
                .iter()
                .position(|p| p.id == want.id)
                .map(|at| self.tracks.remove(at));

            let mut playback = match existing {
                Some(playback) => playback,
                None => {
                    // A track seen for the first time starts where it belongs
                    // rather than fading up to it, exactly as a strip does: there
                    // is no previous signal for a fade to be continuous with.
                    let gain = GainSmoother::new(want.control.load().gain);

                    Playback {
                        id: want.id,
                        target: want.target,
                        insertion: want.insertion,
                        channels: want.channels,
                        control: want.control.clone(),
                        // Adopted rather than zeroed, so a lane that has just
                        // been built does not clear a ring nothing has written
                        // to yet — and, more to the point, does not report the
                        // first cycle of every track as an arrangement change.
                        played: want.arrangement.load(Ordering::Relaxed),
                        // Nothing has been written to it yet, so the first
                        // cycles are the disk catching up rather than missing.
                        waiting: true,
                        arrangement: want.arrangement.clone(),
                        ring: None,
                        gain,
                        playing: false,
                        block: Scratch::preallocated(),
                        ready: false,
                        width: want.width,
                        interleaved: Vec::with_capacity(
                            crate::MAX_BLOCK_FRAMES * api::MAX_CHANNELS,
                        ),
                        generation: 0,
                    }
                }
            };

            playback.target = want.target;
            playback.insertion = want.insertion;
            playback.channels = want.channels;
            playback.control = want.control;
            playback.arrangement = want.arrangement;
            playback.width = want.width;

            if let Some(ring) = want.ring {
                playback.ring = Some(ring);
            }

            kept.push(playback);
        }

        self.tracks = kept;
    }

    /// Read every control cell, take this cycle's block from each ring, and
    /// advance the faders.
    ///
    /// Once per cycle, before any audio is touched, for the reason
    /// [`super::Captures::poll`] is: what is playing has to be one answer for
    /// the whole cycle.
    pub(crate) fn poll(
        &mut self,
        playing: bool,
        generation: u32,
        duration: usize,
        cycle_nanos: u64,
        alpha: f32,
    ) {
        self.starved = 0;

        // **Soloing a lane is muting the others**, so what a lane's solo means
        // cannot be answered by that lane alone. Decided once for the cycle,
        // before any fader is moved, for the reason the desk's own solo is
        // decided once in `advance_dynamics`: one answer for the whole cycle,
        // never two lanes disagreeing about whether anything is soloed.
        //
        // A second relaxed load per lane per cycle, against a branch inside the
        // loop that would have to be written the other way round anyway.
        let soloing = self.tracks.iter().any(|t| t.control.load().soloed);

        for track in &mut self.tracks {
            let state = track.control.load();

            // **Mute is the fader's target, not a branch**, exactly as it is on
            // a strip: a lane silenced fades out across the block rather than
            // stepping at its boundary. Which is also what makes soloing free —
            // it is the same target, decided by a different question.
            //
            // Mute wins over solo: a lane both muted and soloed is muted, the
            // same way round a strip answers it.
            let audible = !state.muted && (!soloing || state.soloed);

            track
                .gain
                .set_target(if audible { state.gain } else { 0.0 });

            // The shared coefficient the cycle already worked out, like every
            // other fader here: a smoother that recomputed its own would be
            // doing the same exponential once per track per cycle.
            track.gain.advance_with_default_alpha(cycle_nanos, alpha);
            track.playing = playing;
            track.ready = false;

            let Some(ring) = track.ring.as_mut() else {
                continue;
            };

            // Everything read ahead is from before a seek this track has not
            // adopted, so none of it is what is wanted.
            //
            // **Thrown away rather than merely skipped.** Refusing to read for a
            // cycle leaves the stale audio at the front of the ring, so the disk
            // side's refill queues up behind it and every take then plays late
            // by however much had been read ahead — which is up to `READAHEAD`,
            // and is what a seek sounding out of step with the playhead was.
            // Emptying it is the consumer's own work; see [`Consumer::clear`].
            //
            // **Asked before the stopped check below**, because the commonest
            // seek there is happens while stopped: you drag the playhead, then
            // press play. Asked after it, the ring was never emptied on that
            // path at all — the transport was not rolling, so this arm never
            // ran — and pressing play started with the whole read-ahead from
            // wherever the playhead used to be.
            // The same question for the other reason it can be asked: what the
            // lane plays has been edited, so the audio already read ahead is
            // from an arrangement that no longer exists. Answered here rather
            // than anywhere else precisely so that both reasons are one piece
            // of code — a take moved a bar to the left and a playhead dragged a
            // bar to the left leave the ring in exactly the same state.
            let arrangement = track.arrangement.load(Ordering::Relaxed);

            if track.generation != generation || track.played != arrangement {
                track.generation = generation;
                track.played = arrangement;
                track.waiting = true;
                ring.clear();
                continue;
            }

            // A stopped transport reads nothing: the ring is being kept topped
            // up against the playhead, and draining it while stopped would throw
            // away exactly the audio that makes pressing play immediate.
            if !playing {
                continue;
            }

            let width = track.width.clamp(1, api::MAX_CHANNELS);
            let wanted = duration * width;

            track.interleaved.resize(wanted, 0.0);

            if !ring.read(&mut track.interleaved[..wanted]) {
                // Nothing to contribute. Deliberately not the last block again:
                // a buffer re-read would loop round the strip for as long as
                // the disk was behind.
                //
                // **Only a fault if there was supposed to be something.** An
                // xrun is audio that did not arrive in time — and a ring that
                // has just been emptied by a seek or an edit has nothing in it
                // because it was told to have nothing, not because the disk is
                // late. It refills on its own clock, and the cycles until it
                // does are waiting rather than missing. Counted, the badge lit
                // every time the playhead was dragged, which is a fault report
                // nobody can use.
                if !track.waiting {
                    self.starved = self.starved.saturating_add(1);
                }

                continue;
            }

            // Whatever it was waiting for has arrived.
            track.waiting = false;

            track.block.begin_overwrite(width, duration);

            for channel in 0..width {
                let Some(out) = track.block.channels.get_mut(channel) else {
                    continue;
                };

                for (frame, d) in out.iter_mut().take(duration).enumerate() {
                    *d = track.interleaved[frame * width + channel];
                }
            }

            track.ready = true;
        }
    }

    /// Blocks that were not ready this cycle, so a track played silence.
    #[inline]
    pub(crate) fn starved(&self) -> u64 {
        self.starved
    }

    /// Every track injecting into `target` at `at`.
    #[inline]
    pub(crate) fn at(&self, target: TrackTarget, at: Insertion) -> impl Iterator<Item = &Playback> {
        self.tracks.iter().filter(move |p| {
            p.ready && p.target == target && p.insertion.tap_index() == at.tap_index()
        })
    }

    /// Whether anything is injecting into `target` at `at` this cycle.
    ///
    /// What the strip walks ask before materializing a point that would
    /// otherwise never be written. A mixer with nothing playing pays one
    /// comparison per point.
    #[inline]
    pub(crate) fn injects(&self, target: TrackTarget, at: Insertion) -> bool {
        self.tracks
            .iter()
            .any(|p| p.ready && p.target == target && p.insertion.tap_index() == at.tap_index())
    }

    /// Whether anything is playing into `target` at all, wherever on it.
    ///
    /// **A take is a reason to walk a strip.** A strip is otherwise walked only
    /// because the graph delivered something to it, and a livemix port with no
    /// links is a port the graph never delivers to — so a lane pointed at one
    /// was silent, and stayed silent however loud the take was. That is not a
    /// missing signal, it is a strip nobody ran; the difference shows up the
    /// moment a take is dragged from a channel that is patched to one that is
    /// not, which is the ordinary way of parking a recording somewhere.
    ///
    /// Asked once per strip per cycle, against a list that is empty on a mixer
    /// with no tracks.
    #[inline]
    pub(crate) fn plays_into(&self, target: TrackTarget) -> bool {
        self.tracks.iter().any(|p| p.ready && p.target == target)
    }

    /// Whether any lane is *pointed* at `target`, whether or not it has audio to
    /// play this cycle.
    ///
    /// The control-plane question beside [`Playbacks::plays_into`]'s per-cycle
    /// one, and deliberately a different answer: a lane with the transport
    /// stopped, or one whose ring has just been emptied by a seek, is playing
    /// nothing right now and is still a reason to keep the strip it plays into
    /// in the cycle. Asked once per reconcile; see
    /// [`super::Processor::refresh_feeds`].
    #[inline]
    pub(crate) fn points_at(&self, target: TrackTarget) -> bool {
        self.tracks.iter().any(|p| p.target == target)
    }
}

/// One track's playback, as the control plane declares it.
pub(crate) struct WantedPlayback {
    pub(crate) id: TrackId,
    pub(crate) target: TrackTarget,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) control: Arc<AtomicTrack>,
    /// What the lane plays; see `shared::Track::arrangement`.
    pub(crate) arrangement: Arc<AtomicU64>,
    /// How many channels the ring's frames hold.
    pub(crate) width: usize,
    /// The reading end, if it has not been claimed yet.
    pub(crate) ring: Option<Consumer>,
}
