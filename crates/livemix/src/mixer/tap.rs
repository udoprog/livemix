//! The signals plugins produce beside the one they pass on, and where they go.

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
pub(crate) struct TapRoute {
    key: TapKey,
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
    wanted: Vec<TapKey>,
    scratch: Vec<Scratch>,
    filled: Vec<bool>,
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
    pub(crate) fn destinations(&self) -> impl Iterator<Item = ApiPortId> + '_ {
        self.routes.iter().map(|route| route.port)
    }

    /// The blocks one plugin's outputs render into this cycle.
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
