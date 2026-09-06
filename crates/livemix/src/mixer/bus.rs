//! Buses: the mix stage between input ports and output ports.

use api::{
    BusId as ApiBusId, ChainHost, ChannelMap, Insertion, Kind, PortId as ApiPortId, Signal,
    TrackTarget,
};

use crate::audio_math as math;
use crate::plugins::{Bypass, Ctx, Inserts};
use crate::spectrum::SpectrumConfig;

use super::{
    Analysis, Balance, Captures, Dynamics, Events, InputPort, Keys, Notes, OutputPort, Playbacks,
    Scratch, SoloBus, Taps, carries_events, entry, event_message, event_velocity,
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
    /// What this source has put into the merge and not yet taken back. A bus
    /// tracks its destinations too, but that tracker cannot say which source
    /// started a note, so a source that stops carrying would either leave its
    /// own chord sounding or cut somebody else's.
    pub(crate) notes: Notes,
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

/// **What reaches a bus, by kind.** A bus is not one kind or the other. It
/// holds two accumulators — [`BusData::scratch`] for samples and
/// [`BusData::events`] for messages — and one is filled by the audio pass and
/// the other by the event pass, which never see each other's data. This says
/// which of the two passes has anything to do, so a bus with a microphone and a
/// keyboard routed into it is visited by both, separately.
///
/// [`BusData::signal`] is what the bus was *made* as, and answers only for a
/// bus nothing reaches at all: an idle bus costs each pass exactly what it did
/// when the pass asked what kind the bus was.
///
/// Recomputed on the control plane by `Processor::refresh_feeds`, because what
/// reaches a bus is a question about routes and negotiated formats and the
/// audio thread may not go asking.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Carries {
    pub(crate) audio: bool,
    pub(crate) events: bool,
}

/// A bus: one mix, as wide as its own channel layout, summed from the audio
/// sources routed into it and delivered to the ports routed out of it, and one
/// merge of the messages of every event source routed into it, delivered to the
/// same. The two are separate accumulators filled by separate passes; see
/// [`Carries`].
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
    pub(crate) carries: Carries,
    pub(crate) events: Events,
    pub(crate) notes: Vec<Notes>,
    /// Whether any destination is holding a note this bus started. A bus that
    /// stops carrying events has to be visited once more to finish them, or the
    /// last thing a route ever did is leave a synth sounding.
    pub(crate) sounding: bool,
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
        keys: &Keys,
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

        // **Every plugin output aimed at this bus, summed with its sources.** A
        // tap reaches a bus only from an input port's chain, which has already
        // run by now -- see `Taps::deliver_bus`.
        taps.deliver_bus(self.id, &mut scratch.channels, bus_channels);

        tap(analysis, scratch, Insertion::PreFader);
        cue(solo, scratch, Insertion::PreFader);
        captures.capture_scratch(track, scratch, duration, Insertion::PreFader);
        playbacks.play_at(track, scratch, Insertion::PreFader);

        if inserts.pre.is_active() {
            inserts.pre.process(
                host,
                &mut scratch.blocks(),
                keys,
                taps,
                &ctx,
                bypass,
                spectrum,
            );
        }

        tap(analysis, scratch, Insertion::PreFaderEffects);
        cue(solo, scratch, Insertion::PreFaderEffects);
        captures.capture_scratch(track, scratch, duration, Insertion::PreFaderEffects);
        playbacks.play_at(track, scratch, Insertion::PreFaderEffects);

        let (bus_start, bus_end) = dynamics.ramp();

        for (channel, c) in scratch.channels.iter_mut().take(scratch.len).enumerate() {
            let (balance_start, balance_end) = balance.ramp(channel, bus_channels);

            math::scale_ramp(c, bus_start * balance_start, bus_end * balance_end);
        }

        tap(analysis, scratch, Insertion::PostFader);
        cue(solo, scratch, Insertion::PostFader);
        captures.capture_scratch(track, scratch, duration, Insertion::PostFader);
        playbacks.play_at(track, scratch, Insertion::PostFader);

        if inserts.post.is_active() {
            inserts.post.process(
                host,
                &mut scratch.blocks(),
                keys,
                taps,
                &ctx,
                bypass,
                spectrum,
            );
        }

        tap(analysis, scratch, Insertion::PostFaderEffects);
        cue(solo, scratch, Insertion::PostFaderEffects);
        captures.capture_scratch(track, scratch, duration, Insertion::PostFaderEffects);
        playbacks.play_at(track, scratch, Insertion::PostFaderEffects);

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

                if !out.active || carries_events(out.format) {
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

    /// Merge every event source routed into the bus, and hand the result to
    /// every destination that carries messages.
    ///
    /// **This is the other half of [`BusData::mix`] and shares nothing with
    /// it.** Merging is an interleave by offset and never an addition, so the
    /// two passes touch different accumulators, run at different points of the
    /// cycle and are timed apart; a note is never a sample and a sample is never
    /// a note. A bus routed both ways is walked by both, once each.
    ///
    /// **`soloing` is the whole of what the two passes share.** A note has no
    /// cue and no dim, so the event pass answers a solo the only way a stream
    /// of messages can be answered: a path that is not open carries nothing,
    /// and what it was holding is finished rather than cut off.
    pub(crate) fn merge(
        &mut self,
        inputs: &[InputPort],
        outputs: &mut [OutputPort],
        captures: &mut Captures,
        playbacks: &Playbacks,
        soloing: bool,
    ) {
        self.events.begin();

        let muted = self.dynamics.mute;
        let mut sounding = false;

        {
            let BusData {
                inputs: links,
                input_slots,
                events,
                ..
            } = self;

            for &slot in input_slots.iter() {
                let Some(link) = links.get_mut(slot) else {
                    continue;
                };

                let source = inputs.get(slot).filter(|i| i.active && !i.dynamics.mute);

                let carrying =
                    !muted && link.enabled && (!soloing || link.solo_open) && source.is_some();

                if !carrying {
                    if muted {
                        link.notes.forget();
                    } else if !link.notes.is_empty() {
                        link.notes.release(events);
                    }

                    continue;
                }

                let Some(src) = source.and_then(|i| i.channels.first()) else {
                    continue;
                };

                for event in src.events.iter() {
                    link.notes.observe(event.kind, event.data);
                    events.push(event);
                }

                sounding |= !link.notes.is_empty();
            }
        }

        let track = TrackTarget::Bus { id: self.id };

        captures.capture_events(track, &self.events);
        playbacks.play_events(track, &mut self.events);

        let velocity = self
            .events
            .iter()
            .fold(0.0f32, |peak, e| peak.max(event_velocity(e.kind, e.data)));

        if velocity > 0.0 {
            self.analysis.mark_event(velocity);
        }

        for event in self.events.iter() {
            self.analysis
                .mark_message(event_message(event.kind, event.data));
        }

        for &slot in self.output_slots.iter() {
            let Some(output) = outputs.get_mut(slot) else {
                continue;
            };

            let Some(out) = output.channels.first_mut() else {
                continue;
            };

            if !carries_events(out.format) || !output.ready || !out.active {
                continue;
            }

            let delivering = self
                .outputs
                .get(slot)
                .is_some_and(|o| o.routed && o.channels.resolve(1, 1).get(0, 0));

            let notes = entry(&mut self.notes, slot);

            if muted || !delivering {
                if !notes.is_empty() {
                    notes.release(&mut out.events);
                }

                continue;
            }

            for event in self.events.iter() {
                notes.observe(event.kind, event.data);
                out.event_peak = out.event_peak.max(event_velocity(event.kind, event.data));
                out.event_last = out
                    .event_last
                    .followed_by(event_message(event.kind, event.data));
                out.events.push(event);
            }

            sounding |= !notes.is_empty();
        }

        self.sounding = sounding;
    }
}
