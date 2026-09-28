//! Livemix ports, and the mapping between them and the PipeWire ports that
//! back their individual channels.

use api::{Carries, ChannelMap, Insertion, PortId as ApiPortId};

use crate::plugins::Inserts;
use crate::plugins::delay_line::{self, Delay};

use super::{
    Analysis, Balance, Dynamics, Notes, Polarity, PortChannel, PortIndex, Scratch, Trim,
    carries_events,
};

/// One direct out leaving an input port: its signal delivered straight to an
/// output port, with no bus in between.
#[derive(Clone)]
pub(crate) struct DirectOutMix {
    pub(crate) port: ApiPortId,
    pub(crate) routed: bool,
    pub(crate) channels: ChannelMap,
    pub(crate) insertion: Insertion,
    pub(crate) notes: Notes,
}

/// An unrouted slot, reading where a direct out reads until somebody moves it.
/// Named rather than inherited from [`Insertion`]'s own default, which is the
/// never-written sentinel and would read a tap short of the chain.
impl Default for DirectOutMix {
    #[inline]
    fn default() -> Self {
        Self {
            port: ApiPortId::default(),
            routed: false,
            channels: ChannelMap::default(),
            insertion: api::DIRECT_OUT_INSERTION,
            notes: Notes::default(),
        }
    }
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

    /// Connections and generators are sources; a configured endpoint alone is
    /// not. A note-driven plugin counts as one wherever this port has a MIDI
    /// endpoint to bring it notes, linked or not, because the endpoint is what
    /// a strike, a lane or the virtual instrument arrives on.
    #[inline]
    pub(crate) fn read_carries(&self) -> Carries {
        let notes = self.carries_events();

        Carries {
            audio: self.carries_audio()
                && (self.connected.audio || self.inserts.produces_audio(notes)),
            events: notes && self.connected.events,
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
    /// The trim applied on the way to the device, after everything else this
    /// strip does. See [`super::Processor::write_outputs`], which is the only
    /// thing that reads it.
    pub(crate) output_gain: Trim,
    /// What the device feed is held back by, after the output gain.
    pub(crate) delay: OutputDelay,
    /// Whether this port hands its device's latency back upstream, where it
    /// overrides the desk's latency compensation.
    pub(crate) report_latency: Option<bool>,
    pub(crate) auto_output_delay: bool,
    pub(crate) balance: Balance,
    pub(crate) analysis: Analysis,
    pub(crate) inserts: Inserts,
    pub(crate) panic: super::notes::Panic,
    pub(crate) retiring: bool,
    pub(crate) take_player: Option<crate::tracks::player::Playback>,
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
        self.output_gain = Trim::default();
        self.delay = OutputDelay::default();
        self.report_latency = None;
        self.auto_output_delay = false;
        self.balance = Balance::default();
        self.analysis.clear();
        self.inserts.clear();
        self.panic = Default::default();
        self.retiring = false;
        self.take_player = None;
    }
}

/// The delay an output port holds its device feed back by.
///
/// Memory for the longest delay is provisioned by [`OutputDelay::configure`] on
/// the control plane, so a change of length on the audio thread only moves a
/// read offset and crossfades across it. A port that has never been delayed
/// holds no memory; one that goes back to no delay keeps its lines so the
/// return is faded rather than cut.
#[derive(Default)]
pub(crate) struct OutputDelay {
    ms: u32,
    automatic_ms: f32,
    lines: Vec<Delay>,
}

impl OutputDelay {
    /// Take a new length for a port of `channels` audio channels.
    pub(crate) fn configure(&mut self, ms: u32, channels: usize) {
        self.ms = ms;

        if ms == 0 && self.automatic_ms == 0.0 && self.lines.is_empty() {
            return;
        }

        let len = delay_line::memory_for(api::MAX_OUTPUT_DELAY_MS as f32);
        self.lines.truncate(channels);

        while self.lines.len() < channels {
            self.lines.push(Delay::new(len));
        }
    }

    pub(crate) fn set_automatic(&mut self, ms: f32, channels: usize) {
        self.automatic_ms = if ms.is_finite() {
            ms.clamp(0.0, api::MAX_OUTPUT_DELAY_MS as f32 - self.ms as f32)
        } else {
            0.0
        };
        self.configure(self.ms, channels);
    }

    pub(crate) fn automatic_ms(&self) -> f32 {
        self.automatic_ms
    }

    pub(crate) fn total_ms(&self) -> f32 {
        self.ms as f32 + self.automatic_ms
    }

    /// How long the feed is held back manually, in milliseconds.
    #[inline]
    pub(crate) fn ms(&self) -> u32 {
        self.ms
    }

    /// Whether anything is held back at all.
    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        !self.lines.is_empty()
    }

    /// Hold one channel's block back.
    pub(crate) fn apply(&mut self, channel: usize, block: &mut [f32], rate: f32) {
        let total_ms = self.total_ms();
        let Some(line) = self.lines.get_mut(channel) else {
            return;
        };

        let samples = delay_line::delay_samples(total_ms, rate, line.longest());
        line.retarget(samples, rate);

        for sample in block {
            *sample = line.step(*sample);
        }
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
