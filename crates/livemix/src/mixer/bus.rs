//! Buses: the mix stage between input ports and output ports.
//!
//! A bus is a *mix*, not a matrix of crosspoints. Its sources are summed at the
//! bus's own channel width, run through one master strip, and the finished
//! signal is then handed to each destination.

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
    /// The api-level identifier of the source port.
    pub(crate) port: ApiPortId,
    /// Whether this source is routed into the bus at all.
    pub(crate) enabled: bool,
    /// Whether an in-place solo leaves this send standing: it is soloed or solo
    /// safe itself, or the port it reads or the bus it feeds is. See
    /// [`InputPort::solo_open`].
    pub(crate) solo_open: bool,
    /// Where this route reads the source signal, relative to the source fader.
    pub(crate) insertion: Insertion,
    /// Which source channels feed which bus channels. Unset means the natural
    /// fold between the two layouts applies.
    pub(crate) channels: ChannelMap,
    pub(crate) dynamics: Dynamics,
    /// How this source sits between the bus channels it is delivered into,
    /// applied alongside its own fader.
    pub(crate) balance: Balance,
    pub(crate) analysis: Analysis,
}

/// The processing state of one destination the bus mix is delivered to.
///
/// The mix has already passed the bus fader and both of its chains, so a
/// destination is nothing but a channel assignment.
#[derive(Default, Clone)]
pub(crate) struct BusOutputMix {
    /// The api-level identifier of the destination port.
    pub(crate) port: ApiPortId,
    /// Whether this slot is a destination of the bus at all, as opposed to a
    /// port that merely shares its index.
    pub(crate) routed: bool,
    /// Which bus channels feed which destination channels. A map that assigns
    /// nothing delivers nothing, which the mix resolves rather than this flag.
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
///
/// Both sides are indexed by port slot, so a route is found without a search and
/// survives a port changing its layout. The two `..._slots` lists are the sparse
/// set of enabled entries, rebuilt on the control plane so the callback never
/// scans a slot that routes nothing.
pub(crate) struct BusData {
    /// The associated bus identifier.
    pub(crate) id: ApiBusId,
    // Every source ever routed into this bus, indexed by input slot.
    pub(crate) inputs: Vec<BusInputMix>,
    // The input slots that are actually enabled.
    pub(crate) input_slots: Vec<usize>,
    // Every destination ever routed out of this bus, indexed by output slot.
    pub(crate) outputs: Vec<BusOutputMix>,
    // The output slots that are actually enabled.
    pub(crate) output_slots: Vec<usize>,
    // The bus mix for this cycle, `kind.channels()` wide.
    pub(crate) scratch: Scratch,
    // The chains around the bus fader. A bus sums its sources into one
    // signal, so there is one chain to run over it however many destinations it
    // is then delivered to.
    pub(crate) inserts: Inserts,
    // State of the bus: the gain applied to the summed signal, plus its
    // mute and solo. Polled from its own lock-free cell exactly like a port
    // fader.
    pub(crate) dynamics: Dynamics,
    // Applied with the bus fader, over the summed signal.
    pub(crate) balance: Balance,
    // Peak metering and analysis of the bus signal.
    pub(crate) analysis: Analysis,
    // The channel layout of the bus, and so the width of its mix. It decides
    // what a link with no channel map of its own folds through: a mono bus sums
    // a stereo source on the way in, a stereo bus keeps both channels apart.
    pub(crate) kind: Kind,
    /// What this bus carries. A MIDI bus is a merge point — everything a bus
    /// already is with the summing taken out — and takes the path in
    /// [`super::Processor::merge_buses`] instead of [`BusData::mix`].
    pub(crate) signal: Signal,
    /// This cycle's merged messages, where the bus carries MIDI. The
    /// counterpart of [`BusData::scratch`], which is the same thing for samples.
    pub(crate) events: Events,
    /// What each destination has been left sounding, indexed by output slot.
    ///
    /// One per *route out of the bus* rather than one for the bus, for the same
    /// reason a direct out has its own: muting the bus closes every path leaving
    /// it, and each destination is holding what it was sent rather than what the
    /// bus merged. See [`super::DirectOutMix::notes`].
    pub(crate) notes: Vec<Notes>,
}

impl BusData {
    /// Recompute the sparse lists of enabled slots on either side of the bus.
    ///
    /// Runs on the control plane whenever a link is enabled or disabled, so the
    /// mix walks only the routes that carry something.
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

    // Every argument is something this cycle is being handed: the ports either
    // side, the analysis, and the three shared scratch areas a chain may reach.
    // A context struct would be the same list with a level of indirection over
    // it, on the one path where that costs something.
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

        // The mix is materialized at the bus's own width, which is what makes
        // the bus a signal in its own right: one chain runs over it, one fader
        // moves it, and every destination is handed the same finished thing.
        scratch.begin(bus_channels, duration);

        for &input_id in input_slots.iter() {
            let (Some(input), Some(link)) = (inputs.get(input_id), links.get_mut(input_id)) else {
                continue;
            };

            if !input.active {
                continue;
            }

            let source_channels = input.channels.len();

            // A soloed send reaches the cue whether or not anything in its path
            // is muted. The cue is how a signal is *found*, so it is deliberately
            // the one thing a mute does not reach, both the source's and this
            // route's own; see [`InputPort::source_cue`]. It is done here, ahead
            // of the mute check below, precisely because a muted source
            // contributes nothing to the mix and would otherwise never be
            // offered to the cue at all.
            //
            // A soloed send is heard as the send, not as the source: the signal
            // where this route reads it, carrying the source fader, and this
            // route's own fader when the cue is taken after one.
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

            // A muted source contributes nothing anywhere, including through
            // its pre-fader routes. One that is still fading into a mute is not
            // muted yet and keeps being mixed, so what the bus hears is the fade
            // rather than a cut.
            if input.dynamics.is_muted() {
                continue;
            }

            let (source_start, source_end) = input.source_ramp(link.insertion);
            let (link_start, link_end) = link.dynamics.ramp();

            // This route's meter and analyzer see the source at the route's
            // insertion point, a level per source channel, with the route's own
            // fader folded in when the meter taps after it (so a muted
            // post-fader route reads zero). Metering the source rather than any
            // folded form of it keeps the meter honest whatever the channel map
            // does with those channels afterwards.
            // A route has no chain for a tap to sit either side of, so its meter
            // and its analyzer share the one point the route itself reads at.
            let at = link.analysis.insertion;
            let scale = source_end.abs() * link.analysis.tap(at, link_end);

            for s in 0..source_channels {
                let Some(block) = input.source_block(link.insertion, s) else {
                    continue;
                };

                link.analysis.feed(at, s, block, scale, spectrum);
            }

            // Premultiply the source and route gains at the block's start and
            // end; the per-sample value is interpolated between them. The bus
            // bus fader is deliberately *not* folded in here; it belongs after
            // the pre-fader chain, on the summed signal.
            let gain_start = source_start * link_start;
            let gain_end = source_end * link_end;

            let delivery = link.channels.resolve(source_channels, bus_channels);

            for d in 0..bus_channels {
                let Some(out) = scratch.channels.get_mut(d) else {
                    continue;
                };

                // The route's balance sets how much of it lands on each side of
                // what it feeds, so it is applied per bus channel, the channels
                // it actually sits between. A mono bus has no sides, so it is
                // left alone.
                let (balance_start, balance_end) = link.balance.ramp(d, bus_channels);

                let start = gain_start * balance_start;
                let end = gain_end * balance_end;

                // Every source channel mapped onto this bus channel is
                // accumulated in turn, each carrying the same ramp.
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

        // The bus's own meter and analyzer see the bus signal at the
        // point they are set to tap it. Like an output port, the bus builds its
        // signal in one place, so the tap is offered each of the four points as
        // the bus strip is walked and reads the one it sits at in place, so no
        // copy of any stage is needed. A stereo bus is metered a channel at a
        // time, like every other target.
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

        // A soloed bus is copied into the cue at the same four points its meter
        // is offered, and read the same way: the mix is materialized here, so
        // whichever point the cue sits at is a block that already exists.
        //
        // The one point that is not, between the fader and the post-fader
        // chain, is not a special case for a bus the way it is for an input:
        // the fader is applied to the summed signal in place rather than folded
        // into each route, so every point is a block by the time it is offered.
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

        // The bus fader sits between the two chains, ramped over the summed
        // signal rather than premultiplied into each route, which is what makes
        // it an insertion point at all.
        let (bus_start, bus_end) = dynamics.ramp();

        for (channel, c) in scratch.channels.iter_mut().take(scratch.len).enumerate() {
            // Balance rides along with the bus fader, exactly as it does on
            // an output port: it is a per-channel trim of the same summed
            // signal, so folding it in costs nothing over applying the fader
            // alone, and a post-fader tap sees it for the same reason it sees
            // the fader.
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

        // As on an output port, mute is exact once its fade has landed: the
        // chain above was handed silence but is not obliged to hand silence
        // back while its filters are still settling. The taps above have
        // already read, so a pre-fader tap still shows a muted bus what it is
        // being fed.
        if dynamics.is_muted() {
            for c in scratch.channels.iter_mut().take(scratch.len) {
                c.fill(0.0);
            }

            // Silence has no contribution to accumulate into any destination.
            return;
        }

        for &output_id in output_slots.iter() {
            let (Some(output), Some(dest)) = (outputs.get_mut(output_id), dests.get(output_id))
            else {
                continue;
            };

            // An output that takes no part in this cycle — its buffer was busy,
            // or nothing can reach it at all — is skipped; the bus has still
            // been mixed and metered, which is what keeps its meter honest when
            // a sink is busy. Being routed into is itself a reason to walk an
            // output, so this is a sink that stalled rather than one nobody
            // linked; see [`OutputPort::ready`].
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
///
/// Capture reads what arrived at a point, and [`play_at`] sums in after it, so a
/// track can never record itself; see [`super::Captures`].
///
/// A bus is the easy one of the three hosts: every point is a block by the time
/// it is offered, because the fader is applied to the summed signal in place
/// rather than folded into each route. So there is no ramp to hand a capture and
/// nothing to materialize for an injection.
///
/// A function rather than a closure because the two of these are interleaved
/// with the writes that move the signal between points: a closure would pin one
/// inferred lifetime across all four calls, and a `fn` is generic over them.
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
