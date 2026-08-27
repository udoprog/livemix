//! Per-channel sample storage reused across cycles.
//!
//! Every buffer here is provisioned to the advertised quantum limit on the
//! control plane, so resizing one for the current cycle cannot allocate from
//! the process callback.

use api::MAX_CHANNELS;

use crate::plugins::Blocks;

use super::{Events, Format};

/// One channel of a livemix port, backed by a single transport port.
///
/// A mono port has one of these; a stereo port has two, sharing the fader,
/// mute/solo and analysis of the port they belong to.
pub(crate) struct PortChannel {
    /// The format negotiated for the transport port backing this channel.
    /// `None` until one has been, which is what keeps the channel out of the
    /// cycle.
    pub(crate) format: Option<Format>,
    /// This cycle's block of exactly `duration` samples: for an input, summed
    /// from every mix that delivered; for an output, the mix accumulator.
    pub(crate) buffer: Vec<f32>,
    /// This cycle's messages, where the channel carries MIDI rather than
    /// samples: for an input, everything its sources handed over; for an
    /// output, the merge accumulator.
    ///
    /// **Beside the block rather than instead of it**, though a channel is only
    /// ever one of the two. What decides which is the negotiated format, and
    /// that arrives from the control plane *after* the channel exists — so a
    /// choice here would be a channel that has to be rebuilt when its format
    /// lands, on a path that must not allocate. Both are provisioned once and
    /// the empty one costs its capacity and nothing else.
    pub(crate) events: Events,
    /// How hard the hardest message that reached this channel this cycle was
    /// played, which is what its meter reads where it carries MIDI. Zero where
    /// nothing arrived. See `Analysis::mark_event` and `strip::event_velocity`.
    ///
    /// Taken as messages arrive rather than by asking `events` afterwards,
    /// because what a meter reads is what *arrived* — and by the time the strip
    /// is metered, a destination's run has been published and cleared, while a
    /// run that was carried is still sitting there having already been counted
    /// once.
    ///
    /// A reading rather than the flag this was: `event_velocity` never answers
    /// zero, so "greater than zero" is still exactly "something arrived" and
    /// the two questions stay one field.
    pub(crate) event_peak: f32,
    /// Whether this channel takes part in the cycle, which for both directions
    /// is the same thing: that the block above is this cycle's and can be read
    /// or summed into.
    ///
    /// For an output it is deliberately *not* whether a PipeWire buffer was
    /// acquired. That is the cycle's `acquired` list, and it is all an unlinked
    /// port lacks — the accumulator here is livemix's own memory, so a port with
    /// nowhere to publish still mixes, meters and runs its chains.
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
    ///
    /// The caller takes on zeroing whatever it does not write, see
    /// [`PortChannel::silence_from`]. Growing still initializes new elements as
    /// `Vec` requires; the steady state does not clear a block only to overwrite
    /// every sample of it a moment later.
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
///
/// Used where a signal has to be materialized to be processed: the post-fader
/// tap of an input port, and a bus's contribution to one destination.
pub(crate) struct Scratch {
    pub(crate) channels: [Vec<f32>; MAX_CHANNELS],
    /// How many leading channels are live this cycle.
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
    ///
    /// Storage is provisioned to the advertised quantum limit when the scratch
    /// is created on the control plane, so normal resizing cannot allocate.
    #[inline]
    pub(crate) fn begin(&mut self, channels: usize, duration: usize) {
        self.prepare(channels, duration, true);
    }

    /// Size scratch that is about to be completely overwritten.
    ///
    /// Growing still initializes new `Vec` elements as Rust requires, but the
    /// common steady-state path avoids clearing a block only to copy over every
    /// sample immediately afterwards.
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
