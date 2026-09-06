//! Livemix ports, and the mapping between them and the PipeWire ports that
//! back their individual channels.

use api::{Carries, ChannelMap, Insertion, PortId as ApiPortId};

use crate::plugins::Inserts;

use super::{
    Analysis, Balance, Dynamics, Notes, Polarity, PortChannel, PortIndex, Scratch, Trim,
    carries_events,
};

/// One direct out leaving an input port: its signal delivered straight to an
/// output port, with no bus in between.
#[derive(Default, Clone)]
pub(crate) struct DirectOutMix {
    pub(crate) port: ApiPortId,
    pub(crate) routed: bool,
    pub(crate) channels: ChannelMap,
    pub(crate) insertion: Insertion,
    pub(crate) notes: Notes,
}

/// The processing state of one livemix input port.
#[derive(Default)]
pub(crate) struct InputPort {
    pub(crate) id: ApiPortId,
    pub(crate) channels: Vec<PortChannel>,
    pub(crate) connected: Carries,
    /// What this port carries, as `refresh_feeds` last worked it out. Held so
    /// only a departure is reported to the surface.
    pub(crate) carries: Carries,
    pub(crate) active: bool,
    pub(crate) solo_open: bool,
    pub(crate) dynamics: Dynamics,
    pub(crate) trim: Trim,
    pub(crate) polarity: Polarity,
    pub(crate) balance: Balance,
    pub(crate) analysis: Analysis,
    pub(crate) inserts: Inserts,
    pub(crate) dry: Scratch,
    pub(crate) dry_ready: bool,
    pub(crate) post: Scratch,
    pub(crate) post_ready: bool,
    pub(crate) post_at: Insertion,
    pub(crate) outputs: Vec<DirectOutMix>,
    pub(crate) output_slots: Vec<usize>,
}

impl InputPort {
    #[inline]
    pub(crate) fn carries_events(&self) -> bool {
        self.channels.iter().any(|c| carries_events(c.format))
    }

    pub(crate) fn audio_channels(&self) -> usize {
        audio_channels(&self.channels)
    }

    /// Audio width remains configured while its endpoints are negotiating.
    #[inline]
    pub(crate) fn carries_audio(&self) -> bool {
        self.channels.iter().any(|c| !carries_events(c.format))
    }

    /// Connections and generators are sources; a configured endpoint alone is not.
    #[inline]
    pub(crate) fn read_carries(&self) -> Carries {
        Carries {
            audio: self.carries_audio()
                && (self.connected.audio || self.inserts.produces_audio(false)),
            events: self.carries_events() && self.connected.events,
        }
    }

    /// The source-fader gain a route still has to apply, given where it taps.
    #[inline]
    pub(crate) fn source_ramp(&self, insertion: Insertion) -> (f32, f32) {
        if !insertion.is_post_fader() || self.post_serves(insertion) {
            return (1.0, 1.0);
        }

        self.dynamics.ramp()
    }

    /// Whether `post` is what a reader tapping at `insertion` should read.
    #[inline]
    fn post_serves(&self, insertion: Insertion) -> bool {
        self.post_ready && insertion.tap_index() >= self.post_at.tap_index()
    }

    /// The block the solo cue reads for one channel, and the ramp to apply.
    /// Like [`InputPort::source_block`], this answers nothing for a channel
    /// that carries events.
    pub(crate) fn source_cue(
        &self,
        insertion: Insertion,
        channel: usize,
        ignores_mute: bool,
    ) -> Option<(&[f32], f32, f32)> {
        if carries_events(self.channels.get(channel)?.format) {
            return None;
        }

        if !insertion.is_post_fader() {
            return Some((self.source_block(insertion, channel)?, 1.0, 1.0));
        }

        if !ignores_mute {
            let (start, end) = self.source_ramp(insertion);
            return Some((self.source_block(insertion, channel)?, start, end));
        }

        if self.post_serves(insertion) && !self.dynamics.mute {
            return Some((self.post.get(channel)?, 1.0, 1.0));
        }

        let (start, end) = self.dynamics.cue_ramp();
        Some((self.channels.get(channel)?.buffer.as_slice(), start, end))
    }

    /// The block a route reads for one source channel. A channel that
    /// carries events has no samples to give, whatever reads it.
    #[inline]
    pub(crate) fn source_block(&self, insertion: Insertion, channel: usize) -> Option<&[f32]> {
        if carries_events(self.channels.get(channel)?.format) {
            return None;
        }

        if insertion.taps_dry() && self.dry_ready {
            return self.dry.get(channel);
        }

        if insertion.is_post_fader() && self.post_serves(insertion) {
            return self.post.get(channel);
        }

        Some(self.channels.get(channel)?.buffer.as_slice())
    }

    pub(crate) fn clear(&mut self) {
        self.id = ApiPortId::EMPTY;
        self.channels.clear();
        self.connected = Carries {
            audio: false,
            events: false,
        };
        self.carries = Carries::default();
        self.active = false;
        self.solo_open = false;
        self.dynamics = Dynamics::default();
        self.trim = Trim::default();
        self.polarity = Polarity::default();
        self.balance = Balance::default();
        self.analysis.clear();
        self.inserts.clear();
        self.dry_ready = false;
        self.post_ready = false;
        self.outputs.clear();
        self.output_slots.clear();
    }

    /// Recompute the sparse list of destinations this port is routed to
    /// directly. See [`super::BusData::rebuild_routes`], which this is the port
    /// side of.
    pub(crate) fn rebuild_direct(&mut self) {
        self.output_slots.clear();
        self.output_slots.extend(
            self.outputs
                .iter()
                .enumerate()
                .filter(|(_, o)| o.routed)
                .map(|(slot, _)| slot),
        );
    }
}

/// The processing state of one livemix output port.
#[derive(Default)]
pub(crate) struct OutputPort {
    pub(crate) id: ApiPortId,
    pub(crate) channels: Vec<PortChannel>,
    pub(crate) carries: Carries,
    pub(crate) ready: bool,
    pub(crate) fed: bool,
    pub(crate) monitor: bool,
    pub(crate) dynamics: Dynamics,
    pub(crate) balance: Balance,
    pub(crate) analysis: Analysis,
    pub(crate) inserts: Inserts,
    pub(crate) panic: super::notes::Panic,
    pub(crate) retiring: bool,
}

impl OutputPort {
    pub(crate) fn audio_channels(&self) -> usize {
        audio_channels(&self.channels)
    }
    #[inline]
    pub(crate) fn capabilities(&self) -> Carries {
        Carries {
            audio: self.channels.iter().any(|c| !carries_events(c.format)),
            events: self.channels.iter().any(|c| carries_events(c.format)),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.id = ApiPortId::EMPTY;
        self.channels.clear();
        self.carries = Carries::default();
        self.ready = false;
        self.fed = false;
        self.monitor = false;
        self.dynamics = Dynamics::default();
        self.analysis.clear();
        self.inserts.clear();
        self.panic = Default::default();
        self.retiring = false;
    }
}

/// Audio channels precede the optional event endpoint, so a DSP block never
/// includes its event buffer or counts it in a channel map.
pub(crate) fn audio_channels(channels: &[PortChannel]) -> usize {
    channels
        .iter()
        .take_while(|c| !carries_events(c.format))
        .count()
}

/// Resolve a transport port back to the livemix port channel it backs.
#[derive(Default)]
pub(crate) struct ChannelIndex {
    pub(crate) slots: Vec<Option<(usize, usize)>>,
}

impl ChannelIndex {
    /// Record that `local` backs channel `channel` of the port at `slot`.
    pub(crate) fn insert(&mut self, local: PortIndex, slot: usize, channel: usize) {
        let index = local.index();

        if self.slots.len() <= index {
            self.slots.resize(index + 1, None);
        }

        self.slots[index] = Some((slot, channel));
    }

    /// Forget a port that no longer exists.
    pub(crate) fn remove(&mut self, local: PortIndex) {
        if let Some(entry) = self.slots.get_mut(local.index()) {
            *entry = None;
        }
    }

    /// The (slot, channel) `local` backs, if any.
    #[inline]
    pub(crate) fn get(&self, local: PortIndex) -> Option<(usize, usize)> {
        *self.slots.get(local.index())?
    }
}
