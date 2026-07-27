//! Livemix ports, and the mapping between them and the PipeWire ports that
//! back their individual channels.

use api::{Insertion, PortId as ApiPortId};

use crate::plugins::Inserts;

use super::{Analysis, Balance, Dynamics, PortChannel, PortIndex, Scratch, Trim};

/// The processing state of one livemix input port.
#[derive(Default)]
pub(crate) struct InputPort {
    /// The api-level identifier of the port.
    pub(crate) id: ApiPortId,
    /// The port's channels, in channel order. The first channel's local port id
    /// is the slot this port lives at, so it never moves as the port's layout
    /// changes and the routing matrices stay keyed on it.
    pub(crate) channels: Vec<PortChannel>,
    /// Whether any channel is usable this cycle. An inactive port (no matching
    /// format on any channel) stays silent and routes nothing.
    pub(crate) active: bool,
    pub(crate) dynamics: Dynamics,
    /// The head of the channel strip: applied to the block as it is read, so
    /// everything downstream sees the trimmed signal.
    pub(crate) trim: Trim,
    /// Applied with the trim, so the port's meter and every route it feeds see
    /// the balanced signal.
    pub(crate) balance: Balance,
    pub(crate) analysis: Analysis,
    /// This port's plugin chains, around its fader.
    pub(crate) inserts: Inserts,
    /// The signal as it arrived, before the pre-fader chain shaped it,
    /// materialized only when there is a pre-fader chain at all.
    ///
    /// A chain processes the block in place, so this is the only point in the
    /// strip that would otherwise be lost. Both this port's own tap and every
    /// route that injects ahead of its inserts read it, and a copy is a rounding
    /// error beside the chain that is about to run over the same samples.
    pub(crate) dry: Scratch,
    /// Whether `dry` holds this cycle's signal from ahead of the pre-fader chain.
    pub(crate) dry_ready: bool,
    /// The post-fader signal, materialized only when there is a post-fader chain
    /// to run over it.
    ///
    /// The input fader is otherwise never written into a block. It is folded
    /// into each route's gain in [`Processor::mix_buses`], so a post-fader
    /// insert has nothing to process until one exists. Pre-fader routes keep
    /// reading the untouched block either way.
    pub(crate) post: Scratch,
    /// Whether `post` holds this cycle's post-fader signal.
    pub(crate) post_ready: bool,
}

impl InputPort {
    /// The source-fader gain a route still has to apply, given where it taps.
    ///
    /// A post-fader route normally folds the fader into its own gain, because
    /// the faded signal is never written anywhere. When a post-fader chain has
    /// materialized it, the fader is already in the block and there is nothing
    /// left to fold, but only for a tap that sits after that chain; one that
    /// sits between the fader and the chain still reads the unfaded block.
    ///
    /// The fader carries mute, so a post-fader route fades out with one and a
    /// pre-fader route is untouched by it, which is what taking the signal
    /// from ahead of the fader means.
    #[inline]
    pub(crate) fn source_ramp(&self, insertion: Insertion) -> (f32, f32) {
        if !insertion.is_post_fader() || (insertion.has_effects() && self.post_ready) {
            return (1.0, 1.0);
        }

        self.dynamics.ramp()
    }

    /// The block a route reads for one source channel.
    ///
    /// Three of the four points are already materialized: `dry` ahead of the
    /// pre-fader chain, the port's own block between the chains, and `post`
    /// after the post-fader chain. The fourth, after the fader but ahead of the
    /// post-fader chain, is the port's block with the fader still to be folded
    /// in, which [`InputPort::source_ramp`] hands back for the caller to ramp.
    #[inline]
    pub(crate) fn source_block(&self, insertion: Insertion, channel: usize) -> Option<&[f32]> {
        if insertion.taps_dry() && self.dry_ready {
            return self.dry.get(channel);
        }

        if insertion.is_post_fader() && insertion.has_effects() && self.post_ready {
            return self.post.get(channel);
        }

        Some(self.channels.get(channel)?.buffer.as_slice())
    }

    pub(crate) fn clear(&mut self) {
        self.id = ApiPortId::EMPTY;
        self.channels.clear();
        self.active = false;
        self.dynamics = Dynamics::default();
        self.trim = Trim::default();
        self.balance = Balance::default();
        self.analysis.clear();
        self.inserts.clear();
        self.dry_ready = false;
        self.post_ready = false;
    }
}

/// The processing state of one livemix output port.
#[derive(Default)]
pub(crate) struct OutputPort {
    /// The api-level identifier of the port.
    pub(crate) id: ApiPortId,
    /// The port's channels, in channel order; see [`InputPort::channels`]. Bus
    /// mixes sum into each channel's accumulator, which is then faded, metered
    /// and copied into the PipeWire buffer acquired for this cycle.
    pub(crate) channels: Vec<PortChannel>,
    /// Whether any channel acquired a PipeWire buffer for this cycle. An output
    /// that was not instantly ready takes no part in the cycle.
    pub(crate) ready: bool,
    /// Whether this port is somewhere the solo cue is heard. While anything is
    /// soloed, this port carries the cue instead of whatever was mixed into it.
    pub(crate) monitor: bool,
    pub(crate) dynamics: Dynamics,
    /// Applied with the output fader, over the finished mix.
    pub(crate) balance: Balance,
    pub(crate) analysis: Analysis,
    /// This port's plugin chains, around its fader.
    pub(crate) inserts: Inserts,
}

impl OutputPort {
    pub(crate) fn clear(&mut self) {
        self.id = ApiPortId::EMPTY;
        self.channels.clear();
        self.ready = false;
        self.monitor = false;
        self.dynamics = Dynamics::default();
        self.analysis.clear();
        self.inserts.clear();
    }
}

/// Resolve a transport port back to the livemix port channel it backs.
///
/// A flat table indexed by the transport's own port index, so the process path
/// does no hashing. The forward mapping, which transport ports back a livemix
/// port, is control-plane data and lives with the transport that assigns it.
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
