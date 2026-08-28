//! Per-channel sample storage reused across cycles.

use api::MAX_CHANNELS;

use crate::plugins::Blocks;

use super::{Events, Format};

/// One channel of a livemix port, backed by a single transport port.
pub(crate) struct PortChannel {
    pub(crate) format: Option<Format>,
    pub(crate) buffer: Vec<f32>,
    pub(crate) events: Events,
    pub(crate) event_peak: f32,
    pub(crate) active: bool,
}

impl Default for PortChannel {
    fn default() -> Self {
        Self {
            format: None,
            // Port layout changes happen on the control plane, so provisioning
            // the advertised maximum here keeps first use and quantum growth
            // out of the realtime allocator.
            buffer: Vec::with_capacity(crate::MAX_BLOCK_FRAMES),
            events: Events::default(),
            event_peak: 0.0,
            active: false,
        }
    }
}

impl PortChannel {
    /// Start a fresh cycle: an inactive channel contributes silence rather than
    /// stale audio.
    #[inline]
    pub(crate) fn begin(&mut self, duration: usize) {
        self.buffer.resize(duration, 0.0);
        self.buffer.fill(0.0);
        self.events.begin();
        self.event_peak = 0.0;
        self.active = false;
    }

    /// Start a cycle for a channel whose block is about to be written outright.
    #[inline]
    pub(crate) fn begin_overwrite(&mut self, duration: usize) {
        // Not `begin_overwrite`d: there is no such thing as overwriting a run of
        // messages, since what arrives this cycle is however many happened
        // rather than a fixed block somebody is about to fill in.
        self.events.begin();
        self.event_peak = 0.0;
        self.buffer.resize(duration, 0.0);
        self.active = false;
    }

    /// Zero the tail a delivery did not reach.
    #[inline]
    pub(crate) fn silence_from(&mut self, delivered: usize) {
        if let Some(tail) = self.buffer.get_mut(delivered..) {
            tail.fill(0.0);
        }
    }
}

/// A `duration`-long scratch buffer per channel, reused across cycles.
pub(crate) struct Scratch {
    pub(crate) channels: [Vec<f32>; MAX_CHANNELS],
    pub(crate) len: usize,
}

impl Default for Scratch {
    fn default() -> Self {
        Self {
            channels: std::array::from_fn(|_| Vec::new()),
            len: 0,
        }
    }
}

impl Scratch {
    /// Provision every channel on the control plane before this scratch can be
    /// reached by the process callback.
    pub(crate) fn reserve_limit(&mut self) {
        for channel in &mut self.channels {
            if channel.capacity() < crate::MAX_BLOCK_FRAMES {
                channel.reserve_exact(crate::MAX_BLOCK_FRAMES.saturating_sub(channel.len()));
            }
        }
    }

    pub(crate) fn preallocated() -> Self {
        let mut scratch = Self::default();
        scratch.reserve_limit();
        scratch
    }

    /// Size the scratch for `channels` channels of `duration` samples, zeroed.
    #[inline]
    pub(crate) fn begin(&mut self, channels: usize, duration: usize) {
        self.prepare(channels, duration, true);
    }

    /// Size scratch that is about to be completely overwritten.
    #[inline]
    pub(crate) fn begin_overwrite(&mut self, channels: usize, duration: usize) {
        self.prepare(channels, duration, false);
    }

    #[inline]
    pub(crate) fn prepare(&mut self, channels: usize, duration: usize, zero: bool) {
        self.len = channels.min(MAX_CHANNELS);

        for c in self.channels.iter_mut().take(self.len) {
            c.resize(duration, 0.0);

            if zero {
                c.fill(0.0);
            }
        }
    }

    /// The live channels, for processing in place.
    #[inline]
    pub(crate) fn blocks(&mut self) -> Blocks<'_> {
        Blocks::new(
            self.channels
                .iter_mut()
                .take(self.len)
                .map(Vec::as_mut_slice),
        )
    }

    /// One channel, for reading.
    #[inline]
    pub(crate) fn get(&self, channel: usize) -> Option<&[f32]> {
        if channel >= self.len {
            return None;
        }

        self.channels.get(channel).map(Vec::as_slice)
    }
}
