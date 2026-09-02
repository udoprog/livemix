//! Takes summed back into the mixer, where they were captured from.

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
    arrangement: Arc<AtomicU64>,
    ring: Option<Consumer>,
    gain: GainSmoother,
    playing: bool,
    block: Scratch,
    ready: bool,
    width: usize,
    interleaved: Vec<f32>,
    generation: u32,
    waiting: bool,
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
    starved: u64,
}

impl Playbacks {
    /// Declare the complete set of tracks that could play.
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
                    let gain = GainSmoother::new(want.control.load().gain);

                    Playback {
                        id: want.id,
                        target: want.target,
                        insertion: want.insertion,
                        channels: want.channels,
                        control: want.control.clone(),
                        played: want.arrangement.load(Ordering::Relaxed),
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
    pub(crate) fn poll(
        &mut self,
        playing: bool,
        generation: u32,
        duration: usize,
        cycle_nanos: u64,
        alpha: f32,
    ) {
        self.starved = 0;

        let soloing = self.tracks.iter().any(|t| t.control.load().soloed);

        for track in &mut self.tracks {
            let state = track.control.load();

            let audible = !state.muted && (!soloing || state.soloed);

            track
                .gain
                .set_target(if audible { state.gain } else { 0.0 });

            track.gain.advance_with_default_alpha(cycle_nanos, alpha);
            track.playing = playing;
            track.ready = false;

            let Some(ring) = track.ring.as_mut() else {
                continue;
            };

            let arrangement = track.arrangement.load(Ordering::Relaxed);

            if track.generation != generation || track.played != arrangement {
                track.generation = generation;
                track.played = arrangement;
                track.waiting = true;
                ring.clear();
                continue;
            }

            if !playing {
                continue;
            }

            let width = track.width.clamp(1, api::MAX_CHANNELS);
            let wanted = duration * width;

            track.interleaved.resize(wanted, 0.0);

            if !ring.read(&mut track.interleaved[..wanted]) {
                if !track.waiting {
                    self.starved = self.starved.saturating_add(1);
                }

                continue;
            }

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
    #[inline]
    pub(crate) fn injects(&self, target: TrackTarget, at: Insertion) -> bool {
        self.tracks
            .iter()
            .any(|p| p.ready && p.target == target && p.insertion.tap_index() == at.tap_index())
    }

    /// Whether anything is playing into `target` at all, wherever on it.
    #[inline]
    pub(crate) fn plays_into(&self, target: TrackTarget) -> bool {
        self.tracks.iter().any(|p| p.ready && p.target == target)
    }

    /// Whether any lane is *pointed* at `target`, whether or not it has audio to
    /// play this cycle.
    #[inline]
    pub(crate) fn points_at(&self, target: TrackTarget) -> bool {
        self.tracks.iter().any(|p| p.target == target)
    }

    /// Sum every track playing into a port at one point.
    pub(crate) fn play_channels(
        &self,
        track: TrackTarget,
        channels: &mut [PortChannel],
        at: Insertion,
        scale: f32,
    ) {
        for playback in self.at(track, at) {
            playback.inject_channels(channels, scale);
        }
    }

    /// Sum every track playing into the bus at one point.
    pub(crate) fn play_at(&self, track: TrackTarget, scratch: &mut Scratch, at: Insertion) {
        for playback in self.at(track, at) {
            playback.inject_scratch(scratch, 1.0);
        }
    }
}

/// One track's playback, as the control plane declares it.
pub(crate) struct WantedPlayback {
    pub(crate) id: TrackId,
    pub(crate) target: TrackTarget,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) control: Arc<AtomicTrack>,
    pub(crate) arrangement: Arc<AtomicU64>,
    pub(crate) width: usize,
    pub(crate) ring: Option<Consumer>,
}
