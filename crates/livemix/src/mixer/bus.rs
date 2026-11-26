//! Buses: the mix stage between input ports and output ports.

use api::{
    BusId as ApiBusId, Carries, ChainHost, ChannelMap, Insertion, Kind, PortId as ApiPortId,
    TrackTarget,
};

use crate::audio_math as math;
use crate::plugins::{Bypass, Ctx, Inserts, Messages};
use crate::spectrum::SpectrumConfig;

use super::{
    Analysis, Balance, Captures, Dynamics, Events, InputPort, Keys, Notes, OutputPort, Playbacks,
    Scratch, SoloBus, Taps, carries_events, event_message, event_velocity,
};

/// The processing state of one source feeding a bus.
#[derive(Clone)]
pub(crate) struct BusInputMix {
    pub(crate) port: ApiPortId,
    pub(crate) enabled: bool,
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

/// A disabled link, reading where a source feeds a bus until somebody moves it.
/// Named rather than inherited from [`Insertion`]'s own default, which is the
/// never-written sentinel and would read a tap short of the chain.
impl Default for BusInputMix {
    #[inline]
    fn default() -> Self {
        Self {
            port: ApiPortId::default(),
            enabled: false,
            insertion: Insertion::PostFaderEffects,
            channels: ChannelMap::default(),
            dynamics: Dynamics::default(),
            balance: Balance::default(),
            analysis: Analysis::default(),
            notes: Notes::default(),
        }
    }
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

/// A bus: one mix, as wide as its own channel layout, summed from the audio
/// sources routed into it and delivered to the ports routed out of it, and one
/// merge of the messages of every event source routed into it, delivered to the
/// same. The two are separate accumulators filled by separate passes; see
/// [`Carries`].
pub(crate) struct BusData {
    pub(crate) take_player: Option<crate::tracks::player::Playback>,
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
    pub(crate) carries: Carries,
    pub(crate) events: Events,
    pub(crate) released: Notes,
    pub(crate) notes: Vec<Notes>,
    /// Whether any destination is holding a note this bus started. A bus that
    /// stops carrying events has to be visited once more to finish them, or the
    /// last thing a route ever did is leave a synth sounding.
    pub(crate) sounding: bool,
    /// Frames of chain tail still owed, counted down by [`Processor::mix_buses`]
    /// and armed by `refresh_feeds` where the bus stops carrying audio. A bus
    /// with a reverb or a delay on it goes on being mixed for exactly as long
    /// as that chain has something left to emit, because unrouting the last
    /// source is asking for the tail to ring out and not for it to be cut.
    ///
    /// [`Processor::mix_buses`]: super::Processor::mix_buses
    pub(crate) tail: usize,
    /// The same answer for the source side, carried between the two halves of
    /// the event pass because they no longer run back to back: see
    /// [`BusData::merge_sources`].
    pub(crate) holding: bool,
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
        playbacks: &mut Playbacks,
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
            events,
            ..
        } = self;

        // **What a synthesizer in this chain plays.** The merge was settled
        // before this pass ran, so a note struck this cycle is a sample this
        // cycle; see `BusData::merge_sources`.
        let notes = Messages::new(events);

        let bus_channels = kind.channels();

        scratch.begin(bus_channels, duration);

        for &input_id in input_slots.iter() {
            let (Some(input), Some(link)) = (inputs.get(input_id), links.get_mut(input_id)) else {
                continue;
            };

            if !input.active || !link.enabled {
                continue;
            }

            let source_channels = input.audio_channels();

            if input.dynamics.is_muted() {
                continue;
            }

            let (source_start, source_end) = input.source_ramp(link.insertion);
            let (link_start, link_end) = link.dynamics.ramp();

            let at = link.analysis.meter.primary();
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
                let cue_start = source_start * solo.tap(link_start * balance_start);
                let cue_end = source_end * solo.tap(link_end * balance_end);

                for s in (0..source_channels).filter(|&s| delivery.get(s, d)) {
                    let Some(block) = input.source_block(link.insertion, s) else {
                        continue;
                    };

                    math::add_ramp(out, block, start, end);
                    if link.dynamics.cued() {
                        solo.feed(d, bus_channels, block, cue_start, cue_end);
                    }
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

        let take_at = |player: &Option<crate::tracks::player::Playback>, at| {
            player
                .as_ref()
                .is_some_and(|player| player.player.insertion() == at)
        };

        for channel in 0..scratch.len {
            if let Some(block) = scratch.get(channel) {
                analysis.feed_arriving(channel, block);
            }
        }

        tap(analysis, scratch, Insertion::PreFader);
        cue(solo, scratch, Insertion::PreFader);
        captures.capture_scratch(track, scratch, duration, Insertion::PreFader);
        playbacks.play_at(track, scratch, Insertion::PreFader);
        if take_at(&self.take_player, Insertion::PreFader)
            && let Some(player) = &mut self.take_player
        {
            player.inject_scratch(scratch, spectrum.rate, duration);
        }

        if inserts.pre.is_active() {
            inserts.pre.process(
                host,
                &mut scratch.blocks(),
                notes,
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
        if take_at(&self.take_player, Insertion::PreFaderEffects)
            && let Some(player) = &mut self.take_player
        {
            player.inject_scratch(scratch, spectrum.rate, duration);
        }

        let (bus_start, bus_end) = dynamics.ramp();

        for (channel, c) in scratch.channels.iter_mut().take(scratch.len).enumerate() {
            let (balance_start, balance_end) = balance.ramp(channel, bus_channels);

            math::scale_ramp(c, bus_start * balance_start, bus_end * balance_end);
        }

        tap(analysis, scratch, Insertion::PostFader);
        cue(solo, scratch, Insertion::PostFader);
        captures.capture_scratch(track, scratch, duration, Insertion::PostFader);
        playbacks.play_at(track, scratch, Insertion::PostFader);
        if take_at(&self.take_player, Insertion::PostFader)
            && let Some(player) = &mut self.take_player
        {
            player.inject_scratch(scratch, spectrum.rate, duration);
        }

        if inserts.post.is_active() {
            inserts.post.process(
                host,
                &mut scratch.blocks(),
                notes,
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
        if take_at(&self.take_player, Insertion::PostFaderEffects)
            && let Some(player) = &mut self.take_player
        {
            player.inject_scratch(scratch, spectrum.rate, duration);
        }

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

            if output.retiring || !output.ready {
                continue;
            }

            let output_channels = output.audio_channels();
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

    /// Merge every event source routed into the bus, and publish the result as
    /// the bus's messages for this cycle.
    ///
    /// **This is the other half of [`BusData::mix`] and shares nothing with
    /// it.** Merging is an interleave by offset and never an addition, so the
    /// two passes touch different accumulators, run at different points of the
    /// cycle and are timed apart; a note is never a sample and a sample is never
    /// a note. A bus routed both ways is walked by both, once each.
    ///
    /// **It runs before [`BusData::mix`] so a synthesizer can read it.** A
    /// plugin that turns notes into samples is fed from this accumulator, so
    /// the merge has to be settled before the audio pass consumes it - which is
    /// why the event pass is split here and finished in
    /// [`BusData::deliver_events`], and why the halves keep their answers apart
    /// rather than sharing one flag.
    pub(crate) fn merge_sources(
        &mut self,
        inputs: &[InputPort],
        captures: &mut Captures,
        playbacks: &mut Playbacks,
    ) {
        self.events.begin();
        self.released.release(&mut self.events);

        let muted = self.dynamics.mute;
        let mut sounding = !self.released.is_empty();
        let was_holding = self.holding;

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

                let source = inputs
                    .get(slot)
                    .filter(|i| i.active && i.carries.events && !i.dynamics.mute);

                let carrying = !muted && link.enabled && source.is_some();

                if !carrying {
                    if muted {
                        link.notes.forget();
                    } else if !link.notes.is_empty() {
                        link.notes.release(events);
                    }

                    sounding |= !link.notes.is_empty();
                    continue;
                }

                let src = source
                    .and_then(|i| i.channels.iter().find(|c| carries_events(c.format)))
                    .filter(|c| carries_events(c.format));

                let Some(src) = src else {
                    if !link.notes.is_empty() {
                        link.notes.release(events);
                    }

                    sounding |= !link.notes.is_empty();
                    continue;
                };

                link.notes.flush(events);
                for event in src.events.iter() {
                    link.notes.forward(event, events);
                }

                sounding |= !link.notes.is_empty();
            }

            // **A link that has just been unrouted is already gone from
            // `input_slots`**, because that list is rebuilt from `enabled` on
            // the control plane and the loop above can only walk what is still
            // in it. So what it was holding is found here instead and
            // released, rather than left sounding on whatever is downstream --
            // a far synthesizer, or one in this bus's own chain.
            //
            // Only while something was held last cycle, so a desk with nothing
            // down never walks this. `enabled` is what puts a link in
            // `input_slots`, so skipping the enabled ones is exactly skipping
            // the ones already dealt with.
            if was_holding && !muted {
                for link in links.iter_mut() {
                    if link.enabled || link.notes.is_empty() {
                        continue;
                    }

                    link.notes.release(events);
                    sounding |= !link.notes.is_empty();
                }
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

        self.holding = sounding;
    }

    /// Hand this cycle's merge to every destination that carries messages, and
    /// settle whether anything downstream is still holding a note. The second
    /// half of [`BusData::merge_sources`], run after the audio pass so that a
    /// destination's own messages keep the order they had before a synthesizer
    /// stood between the two.
    ///
    /// **A destination with no tracker is a destination nothing attached**, and
    /// is passed over rather than grown a tracker here: `notes` is provisioned
    /// by `audio::control::attach_bus_output`, because this runs on the audio
    /// thread and the audio thread does not allocate.
    pub(crate) fn deliver_events(&mut self, outputs: &mut [OutputPort]) {
        let muted = self.dynamics.mute;
        let mut sounding = self.holding;

        for &slot in self.output_slots.iter() {
            let Some(output) = outputs.get_mut(slot) else {
                continue;
            };

            let Some(out) = output
                .channels
                .iter_mut()
                .find(|c| carries_events(c.format))
            else {
                continue;
            };

            if output.retiring || !carries_events(out.format) || !output.ready || !out.active {
                continue;
            }

            let delivering = self
                .outputs
                .get(slot)
                .is_some_and(|o| o.routed && o.channels.resolve(1, 1).get(0, 0));

            let Some(notes) = self.notes.get_mut(slot) else {
                continue;
            };

            if muted || !delivering {
                if !notes.is_empty() {
                    notes.release(&mut out.events);
                }

                continue;
            }

            notes.flush(&mut out.events);
            for event in self.events.iter() {
                if !notes.forward(event, &mut out.events) {
                    continue;
                }
                out.event_peak = out.event_peak.max(event_velocity(event.kind, event.data));
                out.event_last = out
                    .event_last
                    .followed_by(event_message(event.kind, event.data));
            }

            sounding |= !notes.is_empty();
        }

        self.sounding = sounding || self.notes.iter().any(|notes| !notes.is_empty());
    }
}
