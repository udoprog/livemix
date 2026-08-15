//! The signals plugins produce beside the one they pass on, and where they go.
//!
//! A plugin's main output is the block it was handed, processed in place, and
//! that is the whole of what most plugins produce. A few declare more (a
//! reverb's dry and its wet, either of which is what a send is actually made
//! of), and those are *taps*: signals the plugin can render, which a host may
//! or may not have somewhere to put.
//!
//! This is the somewhere. It holds one scratch buffer per output anything
//! actually asks for, hands them to the chain as it runs each slot, and
//! afterwards delivers whatever was rendered into the output ports the taps
//! name. Nothing is allocated unless something is tapped, which is the usual
//! case, and the set is established on the control plane by [`Taps::want`] as
//! chains are attached, so the audio thread only ever walks outputs it already
//! knows it needs.
//!
//! Two things ask for an output to be rendered, and they are not the same
//! question:
//!
//! - A **tap** delivers it to an output port. That is [`TapRoute`], and it is
//!   what "sidechain routing, on the output side" means.
//! - The **chain** may be pointed at it, so that the next slot reads it instead
//!   of the main output. That renders the same block and delivers it nowhere,
//!   which is why a wanted output is not the same list as a routed one.
//!
//! ## When a tap is delivered, and what that costs
//!
//! Every destination is an output port, and an output port's accumulator is
//! zeroed in `acquire_outputs` and finished in `write_outputs`. So delivery
//! happens once per cycle, between the bus mix and the output pass: the only
//! window in which the accumulators both exist and have not yet been read. That
//! settles the order for two of the three kinds of host and not for the third:
//!
//! - An **input port** chain and a **bus** chain both run before that window, so
//!   what they render this cycle is delivered this cycle.
//! - An **output port** chain runs after it, so what it renders is delivered on
//!   the *next* cycle, one block late.
//!
//! That last case is a real cost and is stated rather than hidden. It is one
//! block, deterministically: 1.3 ms at 64 frames, 21 ms at 1024. The alternative
//! is ordering the output pass by who taps whom, which stops working the moment
//! two ports tap each other: the same argument that settles it for
//! [`super::Sidechains`], from the other end of the cycle.
//!
//! A plugin may not tap into the port it is running on, and that rule is the
//! control plane's (`shared::tappable`). Here it would be a feedback path with a
//! block of delay in it and no gain anywhere to hold it down.
//!
//! ## An output that is not rendered delivers nothing
//!
//! Which is not the same as delivering silence, and the difference is why each
//! scratch carries a flag rather than being cleared per cycle. A slot that is
//! fully bypassed, or that sits on a port with no format this cycle, is not run
//! at all: it sets no flag, so nothing is delivered and its last block is never
//! handed out a second time. The flag is cleared by the delivery that reads it,
//! which is also what lets an output port's chain render into one cycle and be
//! read out of the next.

use api::{ChainHost, ChannelMap, PluginId, PortId as ApiPortId};

use crate::audio_math as math;
use crate::plugins::Outs;

use super::buffers::Scratch;
use super::port::OutputPort;

/// One of a plugin's outputs, named the way everything names a plugin: by its
/// host and its identifier, because an identifier is only unique within its
/// host's own table.
#[derive(Clone, Copy, PartialEq, Eq)]
struct TapKey {
    host: ChainHost,
    plugin: PluginId,
    output: u8,
}

/// One rendered output and the port it is delivered to.
///
/// The destination is held as a port identifier rather than as the slot it lives
/// at, and resolved by a scan when it is delivered. A slot is cheaper to read
/// and would have to be re-resolved every time a port appeared, went away or was
/// re-slotted: three more places that have to remember this exists, to save a
/// handful of integer comparisons on a list that is almost always empty.
pub(crate) struct TapRoute {
    key: TapKey,
    /// Which scratch this route reads, resolved by [`Taps::want`] rather than by
    /// the caller: the caller names an output, and which buffer that turns out
    /// to be is this type's business.
    index: usize,
    port: ApiPortId,
    channels: ChannelMap,
}

impl TapRoute {
    /// A route delivering `output` of one plugin into `port`.
    #[inline]
    pub(crate) fn new(
        host: ChainHost,
        plugin: PluginId,
        output: u8,
        port: ApiPortId,
        channels: ChannelMap,
    ) -> Self {
        Self {
            key: TapKey {
                host,
                plugin,
                output,
            },
            index: 0,
            port,
            channels,
        }
    }
}

/// Every plugin output anything asks for, the most recent block of each, and
/// where each one goes.
#[derive(Default)]
pub(crate) struct Taps {
    /// Which output each scratch holds. Parallel to `scratch` and `filled`.
    wanted: Vec<TapKey>,
    scratch: Vec<Scratch>,
    /// Whether the scratch at the same index holds audio rendered since it was
    /// last delivered. See this module's header.
    filled: Vec<bool>,
    /// Where rendered outputs go. An output with no route here is rendered for
    /// the chain's sake alone.
    routes: Vec<TapRoute>,
}

impl Taps {
    /// Whether anything at all is tapped, which is what lets every plugin in the
    /// mixer skip this outright in the overwhelmingly common case.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.wanted.is_empty()
    }

    /// Declare the complete set of outputs anything asks to have rendered, and
    /// where each of them is delivered.
    ///
    /// `rendered` is what the chains themselves need: an output a chain is
    /// pointed at is rendered whether or not it goes anywhere else. Every route
    /// implies its own output, so a caller does not have to state it twice.
    ///
    /// Control plane only: this allocates, and it is where the per-cycle cost of
    /// the whole feature is decided.
    pub(crate) fn want(
        &mut self,
        rendered: impl IntoIterator<Item = (ChainHost, PluginId, u8)>,
        routes: impl IntoIterator<Item = TapRoute>,
    ) {
        self.wanted.clear();
        self.routes.clear();

        for mut route in routes {
            route.index = match self.wanted.iter().position(|key| *key == route.key) {
                Some(index) => index,
                None => {
                    self.wanted.push(route.key);
                    self.wanted.len() - 1
                }
            };

            self.routes.push(route);
        }

        for (host, plugin, output) in rendered {
            let key = TapKey {
                host,
                plugin,
                output,
            };

            if !self.wanted.contains(&key) {
                self.wanted.push(key);
            }
        }

        while self.scratch.len() < self.wanted.len() {
            self.scratch.push(Scratch::preallocated());
        }

        // Indices have moved, so a flag left standing would name a different
        // output's buffer. One block of a tap is lost by a control-plane edit
        // that has just rebuilt the chain it came from anyway.
        self.filled.clear();
        self.filled.resize(self.wanted.len(), false);
    }

    /// Every output port a tap is aimed at.
    ///
    /// Control plane only, and asked for one reason: a tap is a way for audio to
    /// reach a port that nothing is routed into, so it is one of the answers to
    /// whether that port has to be walked at all. See
    /// [`super::Processor::refresh_feeds`].
    pub(crate) fn destinations(&self) -> impl Iterator<Item = ApiPortId> + '_ {
        self.routes.iter().map(|route| route.port)
    }

    /// The blocks one plugin's outputs render into this cycle.
    ///
    /// Every buffer handed out is zeroed and marked as holding this cycle's
    /// audio, so a plugin that declines to render one delivers silence rather
    /// than whatever was in it last time. A plugin that is not run at all is
    /// never asked, which is the case that delivers nothing; see the header.
    ///
    /// Output `0` is deliberately included: tapping the main output is a direct
    /// out, and it renders into scratch of its own rather than aliasing the
    /// block travelling down the chain, which the plugin is processing in place.
    pub(crate) fn outs(
        &mut self,
        host: ChainHost,
        plugin: PluginId,
        channels: usize,
        duration: usize,
    ) -> Outs<'_> {
        let mut outs = Outs::default();

        let wanted = self.wanted.iter();
        let scratch = self.scratch.iter_mut();
        let filled = self.filled.iter_mut();

        for ((key, scratch), filled) in wanted.zip(scratch).zip(filled) {
            if key.host != host || key.plugin != plugin {
                continue;
            }

            scratch.begin(channels, duration);
            *filled = true;
            outs.set(key.output as usize, scratch.blocks());
        }

        outs
    }

    /// Sum everything rendered since the last delivery into the ports it is
    /// aimed at, and forget that it was rendered.
    ///
    /// A tap carries no fader of its own and does not follow the host strip's:
    /// it left the chain where the plugin is, which is inside the strip rather
    /// than at the end of it. What it does pass through is the destination's own
    /// strip, exactly as a bus mix delivered to the same port does: the tap
    /// lands in the accumulator, and the output fader, its chains and its mute
    /// are all still ahead of it.
    pub(crate) fn deliver(&mut self, outputs: &mut [OutputPort]) {
        for route in &self.routes {
            if !self.filled.get(route.index).copied().unwrap_or(false) {
                continue;
            }

            let Some(scratch) = self.scratch.get(route.index) else {
                continue;
            };

            let Some(output) = outputs
                .iter_mut()
                .find(|d| d.id == route.port && d.ready && !d.channels.is_empty())
            else {
                continue;
            };

            let from = scratch.len;
            let to = output.channels.len();
            let delivery = route.channels.resolve(from, to);

            for d in 0..to {
                let Some(out) = output.channels.get_mut(d) else {
                    continue;
                };

                if !out.active {
                    continue;
                }

                for s in (0..from).filter(|&s| delivery.get(s, d)) {
                    let Some(block) = scratch.get(s) else {
                        continue;
                    };

                    math::add(&mut out.buffer, block);
                }
            }
        }

        // Read once. A plugin that stops being run stops delivering, rather than
        // repeating its last block for as long as the routing stands.
        self.filled.fill(false);
    }
}
