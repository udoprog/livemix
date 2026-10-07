//! The signals plugins produce beside the one they pass on, and where they go.

use api::{ChainHost, ChannelMap, PluginId, TapTarget};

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

/// One rendered output and where it is delivered.
pub(crate) struct TapRoute {
    key: TapKey,
    index: usize,
    to: TapTarget,
    channels: ChannelMap,
}

impl TapRoute {
    /// A route delivering `output` of one plugin into `to`.
    #[inline]
    pub(crate) fn new(
        host: ChainHost,
        plugin: PluginId,
        output: u8,
        to: TapTarget,
        channels: ChannelMap,
    ) -> Self {
        Self {
            key: TapKey {
                host,
                plugin,
                output,
            },
            index: 0,
            to,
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

        self.filled.clear();
        self.filled.resize(self.wanted.len(), false);
    }

    /// Every output port a tap is aimed at.
    pub(crate) fn destinations(&self) -> impl Iterator<Item = api::PortId> + '_ {
        self.routes.iter().filter_map(|route| route.to.port())
    }

    /// Whether any tap is aimed at one bus, which is a reason for that bus to be
    /// mixed even where nothing audio is routed into it.
    #[inline]
    pub(crate) fn feeds_bus(&self, bus: api::BusId) -> bool {
        self.routes.iter().any(|route| route.to.bus() == Some(bus))
    }

    /// **The blocks one plugin's outputs render into, and what earlier plugins
    /// in its chain rendered this cycle for it to hear.** One borrow for both,
    /// so a feed off another plugin's output is read where it was rendered
    /// rather than copied out first. A heard output is `None` where its source
    /// has not rendered it this cycle, which is a source that is switched out.
    pub(crate) fn outs_hearing<const N: usize>(
        &mut self,
        host: ChainHost,
        plugin: PluginId,
        channels: usize,
        duration: usize,
        hearing: [Option<(PluginId, u8)>; N],
    ) -> (Outs<'_>, [Option<&Scratch>; N]) {
        let mut outs = Outs::default();
        let mut heard = [None; N];

        let wanted = self.wanted.iter();
        let scratch = self.scratch.iter_mut();
        let filled = self.filled.iter_mut();

        for ((key, scratch), filled) in wanted.zip(scratch).zip(filled) {
            if key.host != host {
                continue;
            }

            if key.plugin == plugin {
                scratch.begin(channels, duration);
                *filled = true;
                outs.set(key.output as usize, scratch.blocks());
                continue;
            }

            if !*filled {
                continue;
            }

            let scratch = &*scratch;

            for (want, heard) in hearing.iter().zip(heard.iter_mut()) {
                if *want == Some((key.plugin, key.output)) {
                    *heard = Some(scratch);
                }
            }
        }

        (outs, heard)
    }

    /// **Sum everything aimed at one bus into the block its sources are summing
    /// into.** Called from `Bus::mix`, which is where that block is — and which
    /// is why a tap can only reach a bus from an *input* port's chain: that is
    /// the one chain that has already run by the time a bus takes its sources.
    pub(crate) fn deliver_bus(&self, bus: api::BusId, channels: &mut [Vec<f32>], width: usize) {
        for route in &self.routes {
            if route.to.bus() != Some(bus) {
                continue;
            }

            if !self.filled.get(route.index).copied().unwrap_or(false) {
                continue;
            }

            let Some(scratch) = self.scratch.get(route.index) else {
                continue;
            };

            let from = scratch.len;
            let delivery = route.channels.resolve(from, width);

            for d in 0..width {
                let Some(out) = channels.get_mut(d) else {
                    continue;
                };

                for s in (0..from).filter(|&s| delivery.get(s, d)) {
                    let Some(block) = scratch.get(s) else {
                        continue;
                    };

                    math::add(out, block);
                }
            }
        }
    }

    /// Sum everything rendered since the last delivery into the ports it is
    /// aimed at, and forget that it was rendered.
    pub(crate) fn deliver(&mut self, outputs: &mut [OutputPort]) {
        for route in &self.routes {
            let Some(port) = route.to.port() else {
                continue;
            };

            if !self.filled.get(route.index).copied().unwrap_or(false) {
                continue;
            }

            let Some(scratch) = self.scratch.get(route.index) else {
                continue;
            };

            let Some(output) = outputs
                .iter_mut()
                .find(|d| d.id == port && !d.retiring && d.ready && !d.channels.is_empty())
            else {
                continue;
            };

            let from = scratch.len;
            let to = output.audio_channels();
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

        self.filled.fill(false);
    }
}
