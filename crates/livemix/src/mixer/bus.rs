//! Buses: the mix stage between input ports and output ports.

use api::{
    BusId as ApiBusId, ChainHost, ChannelMap, Insertion, Kind, MAX_CHANNELS, PortId as ApiPortId,
    Signal, TrackTarget,
};

use crate::audio_math as math;
use crate::plugins::{Bypass, Ctx, Inserts};
use crate::spectrum::SpectrumConfig;

use super::{
    Analysis, Balance, Captures, Dynamics, Events, InputPort, Notes, OutputPort, Playbacks,
    Scratch, Sidechains, SoloBus, Taps,
};

/// The processing state of one source feeding a bus.
#[derive(Default, Clone)]
pub(crate) struct BusInputMix {
    pub(crate) port: ApiPortId,
    pub(crate) enabled: bool,
    pub(crate) solo_open: bool,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) dynamics: Dynamics,
    pub(crate) balance: Balance,
    pub(crate) analysis: Analysis,
}

/// The processing state of one destination the bus mix is delivered to.
#[derive(Default, Clone)]
pub(crate) struct BusOutputMix {
    pub(crate) port: ApiPortId,
    pub(crate) routed: bool,
    pub(crate) channels: ChannelMap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct BusId(pub(crate) usize);

impl BusId {
    /// Get the index of the bus identifier.
    #[inline]
    pub(crate) fn index(&self) -> usize {
        self.0
    }
}

/// A bus: one mix, as wide as its own channel layout, summed from the sources
/// routed into it and delivered to the ports routed out of it.
pub(crate) struct BusData {
    pub(crate) id: ApiBusId,
    pub(crate) inputs: Vec<BusInputMix>,
    pub(crate) input_slots: Vec<usize>,
    pub(crate) outputs: Vec<BusOutputMix>,
    pub(crate) output_slots: Vec<usize>,
    pub(crate) scratch: Scratch,
    pub(crate) inserts: Inserts,
    pub(crate) dynamics: Dynamics,
    pub(crate) balance: Balance,
    pub(crate) analysis: Analysis,
    pub(crate) kind: Kind,
    pub(crate) signal: Signal,
    pub(crate) events: Events,
    pub(crate) notes: Vec<Notes>,
}

impl BusData {
    /// Recompute the sparse lists of enabled slots on either side of the bus.
    pub(crate) fn rebuild_routes(&mut self) {
        self.input_slots.clear();
        self.input_slots.extend(
            self.inputs
                .iter()
                .enumerate()
                .filter(|(_, i)| i.enabled)
                .map(|(slot, _)| slot),
        );

        self.output_slots.clear();
        self.output_slots.extend(
            self.outputs
                .iter()
                .enumerate()
                .filter(|(_, o)| o.routed)
                .map(|(slot, _)| slot),
        );
    }

    #[allow(clippy::too_many_arguments)]
    /// Sum every enabled source into the bus mix, run the chains around the
    /// bus fader, and deliver the result to every enabled destination.
    pub(crate) fn mix(
        &mut self,
        inputs: &[InputPort],
        outputs: &mut [OutputPort],
        duration: usize,
        spectrum: &SpectrumConfig,
        bypass: &mut Bypass,
        solo: &mut SoloBus,
        sidechains: &Sidechains,
        taps: &mut Taps,
        captures: &mut Captures,
        playbacks: &Playbacks,
    ) {
        let host = ChainHost::Bus { id: self.id };
        let track = TrackTarget::Bus { id: self.id };

        let BusData {
            inputs: links,
            input_slots,
            outputs: dests,
            output_slots,
            scratch,
            inserts,
            dynamics,
            balance,
            analysis,
            kind,
            ..
        } = self;

        let bus_channels = kind.channels();

        scratch.begin(bus_channels, duration);

        for &input_id in input_slots.iter() {
            let (Some(input), Some(link)) = (inputs.get(input_id), links.get_mut(input_id)) else {
                continue;
            };

            if !input.active {
                continue;
            }

            let source_channels = input.channels.len();

            if link.dynamics.cued() && solo.cues() {
                let (link_start, link_end) = if solo.ignores_mute {
                    link.dynamics.cue_ramp()
                } else {
                    link.dynamics.ramp()
                };

                for s in 0..source_channels {
                    let Some((block, source_start, source_end)) =
                        input.source_cue(link.insertion, s, solo.ignores_mute)
                    else {
                        continue;
                    };

                    let cue_start = source_start * solo.tap(link_start);
                    let cue_end = source_end * solo.tap(link_end);

                    solo.feed(s, source_channels, block, cue_start, cue_end);
                }
            }

            if input.dynamics.is_muted() {
                continue;
            }

            let (source_start, source_end) = input.source_ramp(link.insertion);
            let (link_start, link_end) = link.dynamics.ramp();

            let at = link.analysis.insertion;
            let scale = source_end.abs() * link.analysis.tap(at, link_end);

            for s in 0..source_channels {
                let Some(block) = input.source_block(link.insertion, s) else {
                    continue;
                };

                link.analysis.feed(at, s, block, scale, spectrum);
            }

            let gain_start = source_start * link_start;
            let gain_end = source_end * link_end;

            let delivery = link.channels.resolve(source_channels, bus_channels);

            for d in 0..bus_channels {
                let Some(out) = scratch.channels.get_mut(d) else {
                    continue;
                };

                let (balance_start, balance_end) = link.balance.ramp(d, bus_channels);

                let start = gain_start * balance_start;
                let end = gain_end * balance_end;

                for s in (0..source_channels).filter(|&s| delivery.get(s, d)) {
                    let Some(block) = input.source_block(link.insertion, s) else {
                        continue;
                    };

                    math::add_ramp(out, block, start, end);
                }
            }
        }

        let ctx = Ctx {
            rate: spectrum.rate as f32,
            frames: duration,
        };

        let tap = |analysis: &mut Analysis, scratch: &Scratch, at| {
            if !analysis.taps(at) {
                return;
            }

            for channel in 0..scratch.len {
                let Some(block) = scratch.get(channel) else {
                    continue;
                };

                analysis.feed(at, channel, block, 1.0, spectrum);
            }
        };

        let soloed = dynamics.cued() && solo.cues();

        let cue = |solo: &mut SoloBus, scratch: &Scratch, at| {
            if !soloed || !solo.taps(at) {
                return;
            }

            for channel in 0..scratch.len {
                let Some(block) = scratch.get(channel) else {
                    continue;
                };

                solo.feed(channel, scratch.len, block, 1.0, 1.0);
            }
        };

        tap(analysis, scratch, Insertion::PreFader);
        cue(solo, scratch, Insertion::PreFader);
        capture_at(captures, track, scratch, duration, Insertion::PreFader);
        play_at(playbacks, track, scratch, Insertion::PreFader);

        if inserts.pre.is_active() {
            inserts.pre.process(
                host,
                &mut scratch.blocks(),
                sidechains,
                taps,
                &ctx,
                bypass,
                spectrum,
            );
        }

        tap(analysis, scratch, Insertion::PreFaderEffects);
        cue(solo, scratch, Insertion::PreFaderEffects);
        capture_at(
            captures,
            track,
            scratch,
            duration,
            Insertion::PreFaderEffects,
        );
        play_at(playbacks, track, scratch, Insertion::PreFaderEffects);

        let (bus_start, bus_end) = dynamics.ramp();

        for (channel, c) in scratch.channels.iter_mut().take(scratch.len).enumerate() {
            let (balance_start, balance_end) = balance.ramp(channel, bus_channels);

            math::scale_ramp(c, bus_start * balance_start, bus_end * balance_end);
        }

        tap(analysis, scratch, Insertion::PostFader);
        cue(solo, scratch, Insertion::PostFader);
        capture_at(captures, track, scratch, duration, Insertion::PostFader);
        play_at(playbacks, track, scratch, Insertion::PostFader);

        if inserts.post.is_active() {
            inserts.post.process(
                host,
                &mut scratch.blocks(),
                sidechains,
                taps,
                &ctx,
                bypass,
                spectrum,
            );
        }

        tap(analysis, scratch, Insertion::PostFaderEffects);
        cue(solo, scratch, Insertion::PostFaderEffects);
        capture_at(
            captures,
            track,
            scratch,
            duration,
            Insertion::PostFaderEffects,
        );
        play_at(playbacks, track, scratch, Insertion::PostFaderEffects);

        if dynamics.is_muted() {
            for c in scratch.channels.iter_mut().take(scratch.len) {
                c.fill(0.0);
            }

            return;
        }

        for &output_id in output_slots.iter() {
            let (Some(output), Some(dest)) = (outputs.get_mut(output_id), dests.get(output_id))
            else {
                continue;
            };

            if !output.ready {
                continue;
            }

            let output_channels = output.channels.len();
            let delivery = dest.channels.resolve(bus_channels, output_channels);

            for d in 0..output_channels {
                let Some(out) = output.channels.get_mut(d) else {
                    continue;
                };

                if !out.active {
                    continue;
                }

                for b in (0..bus_channels).filter(|&b| delivery.get(b, d)) {
                    let Some(block) = scratch.get(b) else {
                        continue;
                    };

                    math::add(&mut out.buffer, block);
                }
            }
        }
    }
}

/// Take a copy of the bus mix at one point, for every track recording it.
fn capture_at(
    captures: &mut Captures,
    track: TrackTarget,
    scratch: &Scratch,
    duration: usize,
    at: Insertion,
) {
    if !captures.taps(track, at) {
        return;
    }

    let blocks: [&[f32]; MAX_CHANNELS] =
        std::array::from_fn(|c| scratch.get(c).unwrap_or_default());

    captures.feed(track, at, &blocks[..scratch.len], duration, 1.0, 1.0);
}

/// Sum every track playing into the bus at one point.
fn play_at(playbacks: &Playbacks, track: TrackTarget, scratch: &mut Scratch, at: Insertion) {
    for playback in playbacks.at(track, at) {
        playback.inject_scratch(scratch, 1.0);
    }
}
