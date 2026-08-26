//! Livemix ports, and the mapping between them and the PipeWire ports that
//! back their individual channels.

use api::{ChannelMap, Insertion, PortId as ApiPortId};

use crate::plugins::Inserts;

use super::{Analysis, Balance, Dynamics, Notes, Polarity, PortChannel, PortIndex, Scratch, Trim};

/// One direct out leaving an input port: its signal delivered straight to an
/// output port, with no bus in between.
///
/// Shaped almost exactly like [`super::BusOutputMix`], because it is the same
/// thing with the bus taken out, and indexed by *output slot* for the same
/// reason both sides of a bus are: a route is then found without a search and
/// survives the destination changing its channel layout.
#[derive(Default, Clone)]
pub(crate) struct DirectOutMix {
    /// The api-level identifier of the destination port.
    pub(crate) port: ApiPortId,
    /// Whether this slot is a destination at all, as opposed to a port that
    /// merely shares its index.
    pub(crate) routed: bool,
    /// Which source channels feed which destination channels. A map that
    /// assigns nothing delivers nothing, which the mix resolves rather than
    /// this flag.
    pub(crate) channels: ChannelMap,
    /// Where on the source strip the signal is taken — the one thing a bus's
    /// own destination has not got, because that one takes a finished mix while
    /// this is taken off a strip with four points on it.
    ///
    /// Already resolved: the control plane turns the never-written sentinel into
    /// `api::DIRECT_OUT_INSERTION` on the way in, so the cycle reads a point
    /// rather than deciding what one means.
    pub(crate) insertion: Insertion,
    /// What this route has left sounding, where it carries MIDI.
    ///
    /// **On the route rather than on either end of it**, which is where the
    /// answer actually differs: one keyboard feeding two synths holds different
    /// notes on each the moment one of them is muted mid-chord, and a table on
    /// the source could not tell them apart while a table on the destination
    /// could not tell whose they were. See [`Notes`].
    ///
    /// Costs a quarter of a kilobyte on every direct out, MIDI or not. Carried
    /// unconditionally for the reason [`super::PortChannel::events`] is: what a
    /// route carries is decided by a format that arrives after the route does.
    pub(crate) notes: Notes,
}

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
    /// Whether an in-place solo leaves this port standing: something on one of
    /// the paths through it is soloed or solo safe.
    ///
    /// Recomputed every cycle in [`super::Processor::advance_dynamics`], because
    /// it is a fact about the *graph* rather than about this port: a send out of
    /// it being soloed is what keeps it up, and so is the bus that send feeds.
    /// Meaningless unless an in-place solo is engaged.
    pub(crate) solo_open: bool,
    pub(crate) dynamics: Dynamics,
    /// The head of the channel strip: applied to the block as it is read, so
    /// everything downstream sees the trimmed signal.
    pub(crate) trim: Trim,
    /// Applied with the trim, and for the same reason it is applied there: what
    /// a flip corrects is how this port sums with another, so it has to be in
    /// the signal before anything routes it anywhere.
    pub(crate) polarity: Polarity,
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
    /// The earliest point `post` is a faithful answer for.
    ///
    /// There are two post-fader points and only one scratch, so which of them
    /// `post` stands for depends on what was written into it. With a post-fader
    /// chain, or a track playing in after one, it is the later point and a route
    /// tapping between the fader and the chain must go on reading the block with
    /// the fader folded in. With neither — a track playing in at `PostFader` and
    /// nothing after it — the two points are the same signal, and that route has
    /// to read `post` or it never hears the take at all.
    ///
    /// [`Insertion::tap_index`] is signal order, so this is one comparison
    /// rather than a rule restated at each of the three readers below.
    pub(crate) post_at: Insertion,
    /// Every output port this one has ever been routed to directly, indexed by
    /// output slot; see [`DirectOutMix`].
    pub(crate) outputs: Vec<DirectOutMix>,
    /// The output slots that actually carry one, rebuilt on the control plane so
    /// the cycle never walks a slot that routes nothing. The sparse counterpart
    /// of `outputs`, exactly as `BusData::output_slots` is of its own.
    pub(crate) output_slots: Vec<usize>,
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
        if !insertion.is_post_fader() || self.post_serves(insertion) {
            return (1.0, 1.0);
        }

        self.dynamics.ramp()
    }

    /// Whether `post` is what a reader tapping at `insertion` should read.
    ///
    /// See [`InputPort::post_at`]: the scratch holds the signal from one of the
    /// two post-fader points, and a reader ahead of that point would be hearing
    /// something taken after itself.
    #[inline]
    fn post_serves(&self, insertion: Insertion) -> bool {
        self.post_ready && insertion.tap_index() >= self.post_at.tap_index()
    }

    /// The block the solo cue reads for one channel, and the ramp to apply.
    ///
    /// The cue is a way of *finding* a signal, so it does not follow a mute: a
    /// muted channel put on solo is heard, which is the whole point of being
    /// able to do it. Where a route would read the fader in, the cue reads the
    /// same point with [`Dynamics::cue_ramp`] instead: the fader's position,
    /// without the mute folded into it.
    ///
    /// One point is the exception and cannot be un-muted: after the post-fader
    /// chain the block has already been *materialized* with the fader in it, so
    /// on a muted strip there is no un-muted copy of it anywhere to read. The
    /// cue falls back to the same signal at the fader's position without that
    /// chain, which is the nearest thing that exists; silence would be the
    /// alternative, and a cue that goes quiet is a cue that has failed at its
    /// one job.
    pub(crate) fn source_cue(
        &self,
        insertion: Insertion,
        channel: usize,
        ignores_mute: bool,
    ) -> Option<(&[f32], f32, f32)> {
        // A pre-fader point never had a fader in it to begin with, so it hears
        // through a mute either way and the setting cannot reach it.
        if !insertion.is_post_fader() {
            return Some((self.source_block(insertion, channel)?, 1.0, 1.0));
        }

        // Told to follow the mute, the cue is simply a route: the same block a
        // destination would read, at the same gain.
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

        if insertion.is_post_fader() && self.post_serves(insertion) {
            return self.post.get(channel);
        }

        Some(self.channels.get(channel)?.buffer.as_slice())
    }

    pub(crate) fn clear(&mut self) {
        self.id = ApiPortId::EMPTY;
        self.channels.clear();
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
    /// The api-level identifier of the port.
    pub(crate) id: ApiPortId,
    /// The port's channels, in channel order; see [`InputPort::channels`]. Bus
    /// mixes sum into each channel's accumulator, which is then faded, metered
    /// and copied into the PipeWire buffer acquired for this cycle.
    pub(crate) channels: Vec<PortChannel>,
    /// Whether this port takes part in the cycle: its accumulators exist, every
    /// route and tap aimed at it sums into them, and its strip is walked.
    ///
    /// **Not the same question as whether there is a buffer to publish.** That
    /// is the `acquired` list `write_outputs` hands back to PipeWire, and it is
    /// the only thing an unlinked port is missing. Gating the walk on it too
    /// meant a port nothing outside had linked was never mixed into, never
    /// metered and never ran its chains — so an output routed and working read
    /// as an output receiving nothing, and an effect could not be set up on one
    /// before it was patched. See [`OutputPort::fed`] for what still keeps a
    /// port out.
    pub(crate) ready: bool,
    /// Whether anything can reach this port at all: a bus is routed into it, a
    /// plugin tap is aimed at it, or a lane plays into it.
    ///
    /// The one thing that is *provably* silent is a port with none of those and
    /// nobody outside reading it, and that is the only port left out of the
    /// cycle. Control plane only; see [`super::Processor::refresh_feeds`].
    pub(crate) fed: bool,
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
        self.fed = false;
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
