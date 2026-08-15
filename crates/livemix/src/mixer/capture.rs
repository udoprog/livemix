//! Copies of the signal a recording track is capturing.
//!
//! Shaped like [`super::Sidechains`], and for the same reasons: the set is
//! established on the control plane by [`Captures::want`] as tracks are
//! attached, so the process callback only ever walks tracks that exist; nothing
//! costs anything when nothing is armed; and the whole thing is skipped outright
//! by [`Captures::is_empty`] in the overwhelmingly common case.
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
//! **Capture reads before injection**, so a track can never record itself. That
//! is the overdub rule made structural rather than checked: the only way to
//! reintroduce a feedback path is to swap two adjacent lines, and there is
//! nowhere else it could come from.
//!
//! It also means this and the meter beside it are deliberately reading
//! *different* signals. The meter shows what the point carries, playback
//! included, because that is what the strip is doing. A recorder shows what
//! reached it, because that is what a take is. Two questions, so two reads.
//!
//! ## Whether a track is capturing
//!
//! **The track's own arm, and nothing else.** A lane is where a take actually
//! comes from, so a lane that says it is armed is one that records.
//!
//! The button on a strip is a *proxy* for the lanes tapping it — pressing it
//! arms all of them and makes one if there are none, and it is lit while any of
//! them is armed (`SharedState::set_strip_record`,
//! `SharedState::sync_strip_record`). So it is derived from exactly what is
//! read here, and anding the two was asking one question twice.
//!
//! That is not merely redundant. The two are separate cells and separate
//! columns, so they can be made to disagree — a database holding a lane armed
//! on a strip that is not, which nothing reconciles at load — and the and then
//! answers "no" while both surfaces say yes. A take that does not happen, with
//! nothing anywhere saying why. One reading of one flag cannot do that.
//!
//! ## A block that does not fit is lost, and counted
//!
//! The ring holds a couple of seconds. If the disk side has not run in that
//! long, the block is dropped and the ring counts it — and the *disk* side is
//! what reports it, because it is the end that runs on a thread allowed to log.
//! Waiting is not available here (this is the process callback) and neither is
//! growing. A count that is not zero is a fault worth reporting; a cycle that
//! stalled would be a fault worth hearing.

use std::sync::Arc;

use api::{ChannelMap, Insertion, MAX_CHANNELS, TrackId, TrackTarget};

use crate::audio_math as math;
use crate::shared::AtomicTrack;
use crate::tracks::Producer;

use super::buffers::Scratch;

/// One track's capture, as the audio thread holds it.
pub(crate) struct Capture {
    pub(crate) id: TrackId,
    /// The strip it taps, and where on it.
    pub(crate) target: TrackTarget,
    pub(crate) insertion: Insertion,
    /// Which of the strip's channels reach which of the track's.
    pub(crate) channels: ChannelMap,
    /// Arm, gain and mute, as the control plane publishes them. Only the arm
    /// is read here — see the note at the top on what decides capture.
    control: Arc<AtomicTrack>,
    /// Where captured audio goes. `None` until the ring has been claimed, which
    /// is a take that starts one cycle late and nothing worse.
    ring: Option<Producer>,
    /// Whether this track is capturing this cycle, settled in
    /// [`Captures::poll`] before any audio is touched.
    armed: bool,
    /// Materialized only for the one point that is never written anywhere: an
    /// input port's signal after its fader with no post-fader chain to have
    /// written it. Everywhere else the block is read in place.
    faded: Scratch,
}

impl Capture {
    /// Take one block of `channels` channels, at the ramp the tap implies.
    ///
    /// `blocks` is the signal at the point this track taps, one slice per
    /// channel. `start` and `end` are the gain still to be folded in, which is
    /// unity everywhere except the one input-port point that is never
    /// materialized — there the fader has to be applied as it is copied, and it
    /// is applied as a *ramp* rather than as the block's end value, because a
    /// recording is not a peak and a fader move quantized to the block boundary
    /// is an audible step.
    /// Answers whether the block was taken. `false` is a block **dropped**,
    /// which is what a disk that has not kept up costs: the ring holds a couple
    /// of seconds, and waiting for room is not something this side may do. The
    /// caller counts it as an xrun; see [`Captures::dropped`].
    pub(crate) fn take(&mut self, blocks: &[&[f32]], frames: usize, start: f32, end: f32) -> bool {
        if !self.armed {
            return true;
        }

        // Taken apart because the fade below writes the scratch and then hands
        // it to the ring, and the two are fields of the same value.
        let Self { ring, faded, .. } = self;

        // No ring yet is a take that starts a cycle late, not a block lost: the
        // audio was never anybody's to keep.
        let Some(ring) = ring.as_mut() else {
            return true;
        };

        if start == 1.0 && end == 1.0 {
            return ring.write(blocks, frames);
        }

        // The one case that has to be materialized: an input port's signal past
        // its fader, which nothing writes down. `Scratch` is provisioned on the
        // control plane, so this resize cannot allocate.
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
}

/// Every track capturing, and where each of them taps.
#[derive(Default)]
pub(crate) struct Captures {
    tracks: Vec<Capture>,
    /// Blocks dropped this cycle because a ring was full.
    ///
    /// Counted here and folded into the cycle's [`Health`] rather than logged,
    /// because it is an xrun: the same reading, on the same window, beside the
    /// ones the graph causes. Reset by [`Captures::poll`], so what is read after
    /// a cycle is that cycle's.
    ///
    /// [`Health`]: crate::shared::Health
    dropped: u64,
}

impl Captures {
    /// Declare the complete set of tracks that could capture.
    ///
    /// Control plane only: this allocates, and it is where the per-cycle cost of
    /// the whole feature is bounded to the tracks that actually exist. Anything
    /// already here keeps its ring, so a track that was only renamed does not
    /// lose the take it is in the middle of.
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
                    control: want.control.clone(),
                    ring: None,
                    armed: false,
                    faded: Scratch::preallocated(),
                },
            };

            capture.target = want.target;
            capture.insertion = want.insertion;
            capture.channels = want.channels;
            capture.control = want.control;

            if let Some(ring) = want.ring {
                capture.ring = Some(ring);
            }

            kept.push(capture);
        }

        self.tracks = kept;
    }

    /// Read every control cell and settle which tracks are capturing.
    ///
    /// Once per cycle, before any audio is touched, for the reason
    /// `advance_dynamics` settles solo before the mix: what is capturing has to
    /// be one answer for the whole cycle, or a strip walked early and one walked
    /// late would disagree about whether the tape was rolling.
    pub(crate) fn poll(&mut self, capturing: bool) {
        self.dropped = 0;

        for capture in &mut self.tracks {
            let state = capture.control.load();

            capture.armed = capturing && state.armed;
        }
    }

    /// Blocks dropped this cycle because the disk did not keep up.
    #[inline]
    pub(crate) fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Hand one block to every track tapping `target` at `at`.
    ///
    /// The counting is here rather than at each of the three walks, so a walk
    /// added later cannot quietly drop blocks without saying so.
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

        for capture in self
            .tracks
            .iter_mut()
            .filter(|c| c.armed && c.target == target && c.insertion.tap_index() == at.tap_index())
        {
            if !capture.take(blocks, frames, start, end) {
                dropped += 1;
            }
        }

        self.dropped = self.dropped.saturating_add(dropped);
    }

    /// Whether anything armed taps `target` at `at`.
    ///
    /// The gate the strip walks ask before materializing anything, which is what
    /// keeps a mixer that is not recording paying nothing for this.
    #[inline]
    pub(crate) fn taps(&self, target: TrackTarget, at: Insertion) -> bool {
        self.tracks
            .iter()
            .any(|c| c.armed && c.target == target && c.insertion.tap_index() == at.tap_index())
    }
}

/// One track's capture, as the control plane declares it.
pub(crate) struct WantedCapture {
    pub(crate) id: TrackId,
    pub(crate) target: TrackTarget,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) control: Arc<AtomicTrack>,
    /// The writing end, if it has not been claimed yet.
    pub(crate) ring: Option<Producer>,
}
