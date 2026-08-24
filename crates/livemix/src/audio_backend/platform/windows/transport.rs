//! A [`Transport`] over WASAPI endpoint buffers.
//!
//! **The whole job here is squaring two things that do not line up.** The mixer
//! wants a fixed block: every cycle is `duration` frames, every buffer in it is
//! exactly that long, and one cycle in is one cycle out. WASAPI wants nothing of
//! the sort — a capture endpoint hands over whatever packets it has when it has
//! them, and a render endpoint takes however much room it happens to have. So
//! between the two sits a FIFO per endpoint, and a cycle runs when the input
//! side has a whole block to give.
//!
//! # Two clocks, and no pretending otherwise
//!
//! A *rate* that disagrees is already handled, and not here: [`Stream::open`]
//! asks the engine to convert, so every endpoint reaching this file is nominally
//! at the same rate. What is left is **drift**, which is a different problem with
//! the same symptom — a capture endpoint and a render endpoint are separate
//! devices with separate crystals, and two cards nominally at 48k are not at the
//! same 48k. Over minutes one side delivers more frames than the other consumes,
//! and the FIFO between them either grows without end or runs dry.
//!
//! That loop is closed here, and without a shared clock to close it against. The
//! FIFO between the two sides *is* the measurement: it grows when the input side
//! is faster and shrinks when it is slower, so holding it near a target fill is
//! the same thing as matching the rates. [`Drift`] turns that fill into a read
//! ratio and [`Fifo::take_resampled`] reads at it, interpolating — a correction
//! of parts per million, applied continuously, instead of a whole frame dropped
//! when the error finally accumulates into one.
//!
//! [`Fifo::LIMIT`] is still there behind it, and still counted through
//! [`Endpoints::drift`]. It is no longer the mechanism, though: it is the guard
//! for whatever the loop cannot absorb — a device that stopped, a wake that never
//! came — and reaching it now means something other than drift is wrong.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;

use anyhow::Result;
use windows_sys::Win32::Foundation::HANDLE;

use crate::mixer::{Acquire, Acquired, Clock, Deliveries, Delivery, PortIndex, Transport};

use super::stream::Stream;

/// Interleaved frames waiting on one side of an endpoint.
///
/// A plain deque rather than a ring of its own: it is touched a handful of times
/// per cycle with a block at a time, never per sample, and it is allocated to its
/// bound up front so the cycle itself never asks for memory.
struct Fifo {
    samples: VecDeque<f32>,
    channels: usize,
    /// Where the next output frame is read from, in input frames, carried
    /// between cycles so a fractional position is not lost at a block boundary.
    position: f64,
    /// Frames thrown away because the far clock was slower than this one.
    dropped: u64,
    /// Frames invented because the far clock was faster.
    starved: u64,
}

impl Fifo {
    /// How many blocks either side may fall behind before frames are dropped.
    ///
    /// Four is enough to absorb a scheduler that missed a wake, and small enough
    /// that the latency it can hide stays inaudible.
    const LIMIT: usize = 4;

    fn new(channels: usize, duration: usize) -> Self {
        Self {
            samples: VecDeque::with_capacity(channels * duration * (Self::LIMIT + 1)),
            channels,
            position: 0.0,
            dropped: 0,
            starved: 0,
        }
    }

    /// How many whole frames are waiting.
    fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }

    /// Trim to the bound, dropping the *oldest* frames.
    ///
    /// Deliberate, and the same choice on both sides: what a listener wants after
    /// a stall is the present, not a faithful replay of the past.
    fn trim(&mut self, limit: usize) {
        let cap = limit * self.channels;

        if self.samples.len() > cap {
            let excess = self.samples.len() - cap;
            self.samples.drain(..excess);
            self.dropped += (excess / self.channels.max(1)) as u64;
        }
    }

    /// Take interleaved frames on at the tail.
    fn push(&mut self, samples: &[f32], limit: usize) {
        self.samples.extend(samples.iter().copied());
        self.trim(limit);
    }

    /// One channel of one frame, with the ends held rather than read past.
    ///
    /// Holding the last sample is what an interpolator wants at a boundary:
    /// reading zero there is a step to silence and back, which is a click, where
    /// holding is at worst a moment of flatness.
    fn at(&self, frame: usize, channel: usize) -> f32 {
        let last = self.frames().saturating_sub(1);
        let frame = frame.min(last);

        self.samples
            .get(frame * self.channels + channel)
            .copied()
            .unwrap_or(0.0)
    }

    /// Read `frames` output frames, consuming `ratio` input frames for each.
    ///
    /// **A ratio of exactly 1.0 is not a special case here, and does not need to
    /// be.** The interpolator below is Catmull-Rom, which returns the sample
    /// itself when the fractional position is zero, so a stream that is not
    /// drifting passes through bit-exact and only pays a few multiplies for the
    /// privilege. See [`Drift`] for where the ratio comes from.
    fn take_resampled(&mut self, frames: usize, ratio: f64, blocks: &mut [Vec<f32>]) {
        let have = self.frames();

        // **Every channel starts from the same place**, which is why the start
        // and the end are two variables rather than one. Advancing a single
        // position across the channel loop would leave the second channel
        // beginning where the first one finished — a stereo pair whose right
        // side is a block ahead of its left, which is not stereo at all.
        let start = self.position;
        let mut end = start;

        for (channel, block) in blocks.iter_mut().enumerate() {
            block.clear();
            block.resize(frames, 0.0);

            let mut at = start;

            for slot in block.iter_mut() {
                let base = at.floor().max(0.0) as usize;
                let t = (at - at.floor()) as f32;

                *slot = hermite(
                    self.at(base.saturating_sub(1), channel),
                    self.at(base, channel),
                    self.at(base + 1, channel),
                    self.at(base + 2, channel),
                    t,
                );

                at += ratio;
            }

            // They all walk the same path, so they all end in the same place.
            end = at;
        }

        // Everything the read went past is what was consumed, less one frame kept
        // as the interpolator's left-hand tap.
        let reached = end.floor().max(0.0) as usize;
        let consumed = reached.saturating_sub(1).min(have);

        if reached > have {
            // Read past the end and held the last sample to get there, which is
            // the same shortfall a 1:1 read would have counted.
            self.starved += (reached - have) as u64;
        }

        self.samples.drain(..consumed * self.channels);
        self.position = end - consumed as f64;
    }

    /// Interleave one block per channel onto the tail.
    fn put_from(&mut self, frames: usize, blocks: &[Vec<f32>], limit: usize) {
        for frame in 0..frames {
            for block in blocks {
                self.samples
                    .push_back(block.get(frame).copied().unwrap_or(0.0));
            }
        }

        self.trim(limit);
    }

    /// Fill `out` with `frames` frames, padding with silence if short.
    fn drain_into(&mut self, frames: usize, out: &mut [f32]) {
        let want = (frames * self.channels).min(out.len());
        let have = self.samples.len().min(want);

        for (at, slot) in out.iter_mut().enumerate().take(want) {
            *slot = if at < have { self.samples[at] } else { 0.0 };
        }

        if have < want {
            self.starved += ((want - have) / self.channels.max(1)) as u64;
        }

        self.samples.drain(..have);
    }
}

/// Catmull-Rom between `b` and `c`, with `a` and `d` as the shoulders.
///
/// **Chosen because `t == 0` returns `b` exactly**, which is what makes an
/// undrifting stream pass through untouched. Linear interpolation would do the
/// same but is a fractional delay whose response varies with `t`, so a slowly
/// walking position turns into a slowly moving low-pass — a wandering dullness on
/// exactly the material that shows it, which is worse than the drift it fixes.
#[inline]
fn hermite(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    let c0 = b;
    let c1 = 0.5 * (c - a);
    let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let c3 = 0.5 * (d - a) + 1.5 * (b - c);

    ((c3 * t + c2) * t + c1) * t + c0
}

/// What holds a FIFO near a target fill by nudging how fast it is read.
///
/// **The measurement is the fill itself, not a clock comparison.** Two endpoints
/// cannot be timed against each other directly — there is no shared clock to time
/// them with — but the FIFO between them integrates the difference for free: it
/// grows when the input side is faster and shrinks when it is slower, so holding
/// it steady *is* matching the rates.
///
/// Proportional and deliberately slow. The error being corrected is parts per
/// million, so the loop has all the time in the world, and a fast one would turn
/// ordinary jitter into audible pitch movement.
struct Drift {
    ratio: f64,
    target: f64,
}

impl Drift {
    /// How far the ratio may be pushed from 1.0, as a fraction.
    ///
    /// Half a percent is far more than any crystal is out by — real drift is a
    /// few parts per million — so this is a guard against a runaway loop rather
    /// than a working range. Reaching it means something other than drift is
    /// wrong, and the FIFO bound is what catches that.
    const RANGE: f64 = 0.005;

    /// How hard to correct. Small: the loop is fed once per cycle, so even this
    /// converges in a second or two, and anything brisker is pitch modulation.
    const GAIN: f64 = 0.02;

    fn new(target: usize) -> Self {
        Self {
            ratio: 1.0,
            target: target as f64,
        }
    }

    /// Note the fill this cycle began with and answer the ratio to read at.
    fn ratio(&mut self, fill: usize) -> f64 {
        if self.target <= 0.0 {
            return 1.0;
        }

        // Positive when the FIFO is fuller than wanted, which means the input
        // side is running fast and should be read faster to match.
        let error = (fill as f64 - self.target) / self.target;

        self.ratio = (1.0 + error * Self::GAIN).clamp(1.0 - Self::RANGE, 1.0 + Self::RANGE);
        self.ratio
    }
}

/// One capture endpoint, and the block each of its channels holds for the cycle
/// being run.
struct Input {
    stream: Stream,
    /// What this stream was opened for, so a repatch can recognise it and carry
    /// it across rather than stopping the device and opening it again.
    endpoint: String,
    channels: usize,
    fifo: Fifo,
    /// The loop holding this endpoint`s FIFO against the render clock.
    drift: Drift,
    blocks: Vec<Vec<f32>>,
    /// The transport port index this endpoint's first channel sits at.
    base: usize,
}

/// One render endpoint, and the block each of its channels is being given.
struct Output {
    stream: Stream,
    /// As [`Input::endpoint`].
    endpoint: String,
    channels: usize,
    fifo: Fifo,
    blocks: Vec<Vec<f32>>,
    base: usize,
}

/// The mixer's view of however many endpoints are open.
///
/// Port indices are handed out densely per direction and per channel — an
/// endpoint's channels are contiguous from its `base` — which is the shape
/// PipeWire ends up assigning and what [`crate::mixer::ChannelIndex`] expects.
pub(super) struct Endpoints {
    inputs: Vec<Input>,
    outputs: Vec<Output>,
    rate: u32,
    duration: usize,
    cycle: u32,
    /// What each handle [`Transport::acquire`] gave out refers to, as an index
    /// into `outputs` and a channel within it.
    acquired: Vec<(usize, usize)>,
}

impl Endpoints {
    pub(super) fn new(rate: u32, duration: usize) -> Self {
        Self {
            inputs: Vec::new(),
            outputs: Vec::new(),
            rate,
            duration,
            cycle: 1,
            acquired: Vec::new(),
        }
    }

    /// The cycle length every buffer here is measured in.
    pub(super) fn duration(&self) -> usize {
        self.duration
    }

    /// The rate every endpoint here was opened at.
    pub(super) fn rate(&self) -> u32 {
        self.rate
    }

    /// Take on a capture endpoint, answering the port indices its channels got.
    pub(super) fn add_input(&mut self, endpoint: String, stream: Stream) -> Range<usize> {
        let channels = usize::from(stream.layout().channels).max(1);
        let base = self.inputs.iter().map(|i| i.channels).sum();

        self.inputs.push(Input {
            stream,
            endpoint,
            channels,
            fifo: Fifo::new(channels, self.duration),
            // Half the bound: room to absorb a late wake in either direction,
            // which is what the FIFO is for once the rates are matched.
            drift: Drift::new(self.duration * Fifo::LIMIT / 2),
            blocks: vec![vec![0.0; self.duration]; channels],
            base,
        });

        base..base + channels
    }

    /// Take on a render endpoint, answering the port indices its channels got.
    pub(super) fn add_output(&mut self, endpoint: String, stream: Stream) -> Range<usize> {
        let channels = usize::from(stream.layout().channels).max(1);
        let base = self.outputs.iter().map(|o| o.channels).sum();

        self.outputs.push(Output {
            stream,
            endpoint,
            channels,
            fifo: Fifo::new(channels, self.duration),
            blocks: vec![vec![0.0; self.duration]; channels],
            base,
        });

        base..base + channels
    }

    /// Give back every open stream, by what it was opened for.
    ///
    /// **What survives a repatch.** Changing one link rebuilds the whole set —
    /// the transport indices are positional, so a stream that stays has to be
    /// put back in the new order rather than left where it was — but rebuilding
    /// the *set* need not mean reopening the *devices*. A stream handed back
    /// here has never stopped, so a strip that nobody touched does not hear the
    /// gap that stopping and starting its endpoint would leave.
    ///
    /// What the caller does not take is dropped, which closes it. That is how an
    /// endpoint nothing is patched to any more goes away.
    pub(super) fn into_streams(self) -> HashMap<(String, api::Direction), Stream> {
        let inputs = self
            .inputs
            .into_iter()
            .map(|i| ((i.endpoint, api::Direction::Input), i.stream));

        let outputs = self
            .outputs
            .into_iter()
            .map(|o| ((o.endpoint, api::Direction::Output), o.stream));

        inputs.chain(outputs).collect()
    }

    /// Start every endpoint. Nothing signals until this, which is why the wait is
    /// built first.
    pub(super) fn start(&mut self) -> Result<()> {
        for input in &mut self.inputs {
            input.stream.start()?;
        }

        for output in &mut self.outputs {
            output.stream.start()?;
        }

        Ok(())
    }

    /// Every handle the wait is built over, in the order it will report them.
    pub(super) fn events(&self) -> impl Iterator<Item = HANDLE> + '_ {
        self.inputs
            .iter()
            .map(|i| i.stream.event())
            .chain(self.outputs.iter().map(|o| o.stream.event()))
    }

    /// Take whatever the capture endpoints have ready.
    pub(super) fn pump_in(&mut self) -> Result<()> {
        let limit = self.duration * Fifo::LIMIT;

        for input in &mut self.inputs {
            let fifo = &mut input.fifo;
            let mut quiet = Vec::new();

            input.stream.capture(|samples, silent| {
                if silent {
                    // The memory behind a silent packet is undefined rather than
                    // quiet, so what is pushed is the silence it stands for and
                    // not what happens to be there.
                    quiet.clear();
                    quiet.resize(samples.len(), 0.0);
                    fifo.push(&quiet, limit);
                } else {
                    fifo.push(samples, limit);
                }
            })?;
        }

        Ok(())
    }

    /// Give the render endpoints whatever they have room for.
    pub(super) fn pump_out(&mut self) -> Result<()> {
        for output in &mut self.outputs {
            let space = output.stream.space()?;

            if space == 0 {
                continue;
            }

            let waiting = output.fifo.frames();

            // Only what is actually held: padding the rest with silence would buy
            // nothing and would push real audio further behind the device.
            let frames = space.min(waiting as u32);

            if frames == 0 {
                continue;
            }

            let fifo = &mut output.fifo;

            output.stream.render(frames, |out| {
                fifo.drain_into(frames as usize, out);
            })?;
        }

        Ok(())
    }

    /// Whether a cycle has both something to consume and somewhere to put what
    /// it produces.
    ///
    /// **Both halves, and the second one is not optional.** A desk with no
    /// capture endpoint has input to spare — vacuously, since there is none to
    /// wait for — so a condition that asked only about the input side would be
    /// permanently true, and the loop that runs `while ready()` would never stop
    /// running cycles. Asking whether the output FIFO has room is what turns that
    /// into back-pressure: cycles run until the render side is a full FIFO ahead,
    /// then stop until [`Endpoints::pump_out`] has given some of it to the
    /// device.
    pub(super) fn ready(&self) -> bool {
        ready_for(
            self.duration,
            self.inputs.iter().map(|i| i.fifo.frames()),
            self.outputs.iter().map(|o| o.fifo.frames()),
        )
    }

    /// What the FIFOs have had to throw away and invent, as (dropped, starved)
    /// frames — the two numbers that say the clocks have drifted.
    pub(super) fn drift(&self) -> (u64, u64) {
        let dropped = self
            .inputs
            .iter()
            .map(|i| i.fifo.dropped)
            .chain(self.outputs.iter().map(|o| o.fifo.dropped))
            .sum();

        let starved = self
            .inputs
            .iter()
            .map(|i| i.fifo.starved)
            .chain(self.outputs.iter().map(|o| o.fifo.starved))
            .sum();

        (dropped, starved)
    }
}

/// Whether a cycle has both something to consume and somewhere to put what it
/// produces, given how many frames each side is holding.
///
/// Separated from [`Endpoints::ready`] because it is a rule about numbers rather
/// than about devices, and the case that matters most — a desk with no capture
/// endpoint at all — is one no machine can be relied on to reproduce.
fn ready_for(
    duration: usize,
    inputs: impl Iterator<Item = usize>,
    outputs: impl Iterator<Item = usize>,
) -> bool {
    let bound = duration * Fifo::LIMIT;

    inputs.into_iter().all(|frames| frames >= duration)
        && outputs.into_iter().all(|frames| frames + duration <= bound)
}

/// The sources feeding one input port, which on an endpoint is exactly one.
///
/// A WASAPI capture endpoint is a device, not a graph: there is one thing
/// feeding it and no summing to do on the way in.
struct One<'a>(Option<&'a [f32]>);

impl Deliveries for One<'_> {
    fn next(&mut self) -> Option<Delivery<'_>> {
        Some(Delivery::Block(self.0.take()?))
    }
}

impl Transport for Endpoints {
    fn clock(&self) -> Option<Clock> {
        Some(Clock {
            rate: self.rate,
            duration: self.duration,
            cycle: self.cycle,
            nanos: Some(
                (self.duration as u64)
                    .saturating_mul(1_000_000_000)
                    .checked_div(u64::from(self.rate))
                    .unwrap_or(0),
            ),
        })
    }

    fn start_cycle(&mut self) -> Result<bool> {
        Ok(true)
    }

    fn end_cycle(&mut self) -> Result<Option<u64>> {
        let limit = self.duration * Fifo::LIMIT;
        let duration = self.duration;

        // Whatever the cycle wrote into each output's blocks becomes interleaved
        // frames the device can be given as room appears.
        for output in &mut self.outputs {
            output.fifo.put_from(duration, &output.blocks, limit);

            for block in &mut output.blocks {
                block.clear();
                block.resize(duration, 0.0);
            }
        }

        self.acquired.clear();
        self.cycle = self.cycle.wrapping_add(1);
        Ok(None)
    }

    fn inputs(
        &mut self,
        _: u32,
        visit: &mut dyn FnMut(PortIndex, &mut dyn Deliveries),
    ) -> Result<()> {
        let duration = self.duration;

        // Deinterleaved for every endpoint first, because `visit` borrows the
        // blocks and nothing may still be writing them by then.
        for input in &mut self.inputs {
            // Measured before the read, since reading is what changes it.
            let ratio = input.drift.ratio(input.fifo.frames());
            input
                .fifo
                .take_resampled(duration, ratio, &mut input.blocks);
        }

        for input in &self.inputs {
            for (channel, block) in input.blocks.iter().enumerate() {
                let mut one = One(Some(block.as_slice()));
                visit(PortIndex::new((input.base + channel) as u32), &mut one);
            }
        }

        Ok(())
    }

    fn output_ports(&self, visit: &mut dyn FnMut(PortIndex)) {
        for output in &self.outputs {
            for channel in 0..output.channels {
                visit(PortIndex::new((output.base + channel) as u32));
            }
        }
    }

    fn has_peers(&self, _: PortIndex) -> bool {
        // The endpoint is always reading. There is no graph here for a port to be
        // unlinked in, so a port with nothing listening is not a state this
        // backend can be in.
        true
    }

    fn acquire(&mut self, port: PortIndex, _: u32) -> Result<(Acquired, usize), Acquire> {
        let index = port.index();

        let Some((at, output)) = self
            .outputs
            .iter()
            .enumerate()
            .find(|(_, o)| index >= o.base && index < o.base + o.channels)
        else {
            return Err(Acquire::Unnegotiated);
        };

        // The device is further behind than the FIFO may hold, so this block has
        // nowhere to go. An xrun, and the right one: a buffer was not free.
        if output.fifo.frames() >= self.duration * Fifo::LIMIT {
            return Err(Acquire::Busy);
        }

        let channel = index - output.base;
        let handle = Acquired::new(self.acquired.len() as u32);
        self.acquired.push((at, channel));

        Ok((handle, self.duration))
    }

    fn publish(&mut self, acquired: Acquired, samples: &[f32]) -> u32 {
        let Some(&(at, channel)) = self.acquired.get(acquired.index()) else {
            return 0;
        };

        let Some(output) = self.outputs.get_mut(at) else {
            return 0;
        };

        let Some(block) = output.blocks.get_mut(channel) else {
            return 0;
        };

        block.clear();
        block.extend_from_slice(samples);
        block.resize(self.duration, 0.0);

        // Nothing here is a peer that can fall behind: the device either took the
        // last block or the FIFO is holding it, and the FIFO is what `acquire`
        // already answers for.
        0
    }
}

#[cfg(test)]
mod tests {
    use std::iter::empty;

    use super::{Drift, Endpoints, Fifo, Stream, Transport, hermite, ready_for};

    /// **Interleaving is where a stereo desk silently becomes a mono one.** Round
    /// tripping a known pattern is what says the two halves agree with each
    /// other, and it needs no sound card to answer.
    #[test]
    fn a_block_survives_being_deinterleaved_and_put_back() {
        let mut fifo = Fifo::new(2, 4);

        // Left ascending, right descending, so a swap of the two is a different
        // answer rather than the same one twice.
        let frames = [1.0, -1.0, 2.0, -2.0, 3.0, -3.0, 4.0, -4.0];
        fifo.push(&frames, 16);

        let mut blocks = vec![vec![0.0; 4], vec![0.0; 4]];
        fifo.take_resampled(4, 1.0, &mut blocks);

        // **Exactly, not nearly.** A stream that is not drifting reads at a ratio
        // of one, every position lands on a whole sample, and Catmull-Rom at a
        // fractional position of zero is the sample itself — so the common case
        // costs a few multiplies and changes nothing.
        assert_eq!(blocks[0], [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(blocks[1], [-1.0, -2.0, -3.0, -4.0]);

        // One frame is held back as the interpolator's left-hand tap, which is
        // what lets the next block start where this one left off rather than
        // guessing at what came before it.
        assert_eq!(fifo.frames(), 1);

        let mut back = Fifo::new(2, 4);
        back.put_from(4, &blocks, 16);

        let mut out = vec![0.0; 8];
        back.drain_into(4, &mut out);
        assert_eq!(out, frames);
    }

    /// A cycle that asks for more than is held still gets a whole block, and the
    /// shortfall is counted.
    ///
    /// **The tail holds the last sample rather than dropping to silence.** The
    /// mixer is entitled to exactly `duration` frames every cycle and must never
    /// be handed a buffer that quietly ends early; between the two ways of
    /// filling the rest, a step to zero and back is a click, and a moment of
    /// flatness is not.
    #[test]
    fn a_short_fifo_holds_rather_than_shortens() {
        let mut fifo = Fifo::new(1, 4);
        fifo.push(&[1.0, 2.0], 16);

        let mut blocks = vec![vec![0.0; 4]];
        fifo.take_resampled(4, 1.0, &mut blocks);

        assert_eq!(blocks[0], [1.0, 2.0, 2.0, 2.0]);
        assert!(fifo.starved > 0, "a short read went uncounted");
    }

    /// **Reading faster consumes faster, which is the whole mechanism.** A ratio
    /// above one is how a FIFO that is filling up is brought back down, and the
    /// proof is that the same block of output leaves less behind.
    #[test]
    fn a_higher_ratio_consumes_more_than_it_produces() {
        let input = (0..64).map(|n| n as f32).collect::<Vec<_>>();

        let mut slow = Fifo::new(1, 8);
        slow.push(&input, 256);
        let mut blocks = vec![vec![0.0; 8]];
        slow.take_resampled(8, 1.0, &mut blocks);

        let mut fast = Fifo::new(1, 8);
        fast.push(&input, 256);
        let mut blocks = vec![vec![0.0; 8]];
        fast.take_resampled(8, 1.5, &mut blocks);

        assert!(
            fast.frames() < slow.frames(),
            "reading at 1.5 left {} frames, reading at 1.0 left {}",
            fast.frames(),
            slow.frames()
        );
    }

    /// The interpolator is transparent on a whole sample and stays between its
    /// neighbours in between — which is what says it is interpolating rather than
    /// ringing.
    #[test]
    fn the_interpolator_passes_whole_samples_through() {
        assert_eq!(hermite(0.0, 1.0, 2.0, 3.0, 0.0), 1.0);
        assert_eq!(hermite(-1.0, 5.0, 7.0, 9.0, 0.0), 5.0);

        let middle = hermite(0.0, 1.0, 2.0, 3.0, 0.5);
        assert!(
            (1.0..=2.0).contains(&middle),
            "halfway between 1 and 2 came out at {middle}"
        );
    }

    /// **The loop pushes the ratio the way that closes the gap**, and never
    /// further than its guard allows.
    #[test]
    fn the_drift_loop_corrects_towards_the_target() {
        let mut drift = Drift::new(1000);

        // At the target, nothing to do.
        assert_eq!(drift.ratio(1000), 1.0);

        // Too full means the input side is fast, so read faster to catch up.
        assert!(drift.ratio(1500) > 1.0);

        // Too empty means the opposite.
        assert!(drift.ratio(500) < 1.0);

        // And an absurd reading cannot turn into an audible pitch shift: the
        // guard holds, and the FIFO bound is what deals with whatever caused it.
        let extreme = drift.ratio(1_000_000);
        assert!(
            extreme <= 1.0 + Drift::RANGE,
            "the ratio ran to {extreme}, past its guard"
        );

        let empty = drift.ratio(0);
        assert!(
            empty >= 1.0 - Drift::RANGE,
            "the ratio ran to {empty}, past its guard"
        );
    }

    /// Past the bound the *oldest* frames go, and the newest survive. A FIFO that
    /// dropped the newest would answer a stall by playing the past on a delay
    /// that never closes.
    #[test]
    fn the_bound_is_held_by_dropping_the_oldest() {
        let mut fifo = Fifo::new(1, 2);

        fifo.push(&[1.0, 2.0, 3.0, 4.0], 4);
        assert_eq!(fifo.frames(), 4);
        assert_eq!(fifo.dropped, 0);

        fifo.push(&[5.0, 6.0], 4);

        assert_eq!(fifo.frames(), 4);
        assert_eq!(fifo.dropped, 2);

        let mut out = vec![0.0; 4];
        fifo.drain_into(4, &mut out);
        assert_eq!(out, [3.0, 4.0, 5.0, 6.0]);
    }

    /// **A desk with no capture endpoint must still stop running cycles.**
    ///
    /// `all` over an empty iterator is `true`, so a readiness rule that asked
    /// only about the input side would be permanently satisfied on a machine with
    /// no microphone — and the backend runs `while ready()`. That is a spin, not
    /// a mixer, and this is the regression test for it.
    #[test]
    fn nothing_to_capture_is_not_a_reason_to_run_forever() {
        let duration = 480;
        let bound = duration * Fifo::LIMIT;

        // Empty input side, output side holding nothing: a cycle should run.
        assert!(ready_for(duration, empty(), [0].into_iter()));

        // Output side a full FIFO ahead: it should not.
        assert!(!ready_for(duration, empty(), [bound].into_iter()));

        // The boundary either side of the last block that fits.
        assert!(ready_for(duration, empty(), [bound - duration].into_iter()));
        assert!(!ready_for(
            duration,
            empty(),
            [bound - duration + 1].into_iter()
        ));
    }

    /// An input side that has not been fed a whole block holds the cycle back,
    /// however much room the output side has. The mixer is owed exactly
    /// `duration` frames, and running early would hand it silence it would count
    /// as an xrun.
    #[test]
    fn a_half_filled_input_holds_the_cycle_back() {
        let duration = 480;

        assert!(!ready_for(duration, [479].into_iter(), [0].into_iter()));
        assert!(ready_for(duration, [480].into_iter(), [0].into_iter()));

        // And every input has to have one, not just some of them.
        assert!(!ready_for(duration, [480, 12].into_iter(), [0].into_iter()));
    }

    /// **The whole loop, against whatever hardware is actually here.**
    ///
    /// The unit tests above answer for the arithmetic; nothing but a real device
    /// answers for the rest — that the engine signals the event, that a packet
    /// arrives when it does, that `GetBuffer`/`ReleaseBuffer` are called in the
    /// order WASAPI wants, and that a stream survives being started and stopped.
    /// A mistake in any of those is silence at runtime and nothing at all at
    /// compile time.
    ///
    /// Silence is what gets published, deliberately. Looping the microphone back
    /// to the speakers would test the same paths and fill the room with feedback.
    ///
    /// Skipped rather than failed where there is no default render endpoint. A
    /// build server with no sound card is a real thing.
    #[test]
    fn frames_move_through_real_endpoints() {
        use std::time::{Duration, Instant};

        use windows_sys::Win32::System::Threading::WaitForMultipleObjects;

        use super::super::com::{Apartment, Threading};
        use super::super::device::{Devices, Flow};

        let _apartment = Apartment::enter(Threading::Multi).expect("a multithreaded apartment");
        let devices = Devices::new().expect("a device enumerator");

        let Ok(endpoint) = devices.default(Flow::Render) else {
            return;
        };

        let render = Stream::open(&endpoint, None).expect("the default render endpoint");
        let rate = render.layout().rate;
        let duration = render.period().expect("a device period") as usize;

        let mut endpoints = Endpoints::new(rate, duration);

        // Taken only if it agrees with the render clock, exactly as the backend
        // does — a capture endpoint at another rate is a different problem.
        let captures = match devices
            .default(Flow::Capture)
            .and_then(|e| Stream::open(&e, Some(rate)))
        {
            Ok(capture) if capture.layout().rate == rate => {
                endpoints.add_input(String::from("capture"), capture);
                true
            }
            _ => false,
        };

        endpoints.add_output(String::from("render"), render);

        let handles = endpoints.events().collect::<Vec<_>>();
        endpoints.start().expect("starting the endpoints");

        let mut cycles = 0;
        let deadline = Instant::now() + Duration::from_secs(2);

        while Instant::now() < deadline && cycles < Fifo::LIMIT {
            // SAFETY: Handles owned by `endpoints`, which outlives this wait.
            unsafe {
                WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, 500);
            }

            endpoints.pump_in().expect("reading the endpoints");

            while endpoints.ready() && cycles < Fifo::LIMIT {
                silent_cycle(&mut endpoints, duration);
                cycles += 1;
            }

            endpoints.pump_out().expect("writing the endpoints");
        }

        assert!(
            cycles > 0,
            "two seconds passed without one cycle becoming runnable"
        );

        // A capture endpoint that never delivered would leave the input side
        // starved for every frame of every cycle, which is the one way this can
        // pass while moving no audio at all.
        if captures {
            let (_, starved) = endpoints.drift();

            assert!(
                starved < (cycles * duration) as u64,
                "every frame of every cycle was invented: the capture endpoint delivered nothing"
            );
        }
    }

    /// One cycle's worth of transport traffic with no mixer behind it: read the
    /// inputs, take a buffer for every output port, publish silence into it.
    fn silent_cycle(endpoints: &mut Endpoints, duration: usize) {
        endpoints
            .inputs(0, &mut |_, deliveries| while deliveries.next().is_some() {})
            .expect("reading the inputs");

        let mut ports = Vec::new();
        endpoints.output_ports(&mut |port| ports.push(port));

        let silence = vec![0.0; duration];

        for port in ports {
            if let Ok((acquired, _)) = endpoints.acquire(port, 0) {
                endpoints.publish(acquired, &silence);
            }
        }

        endpoints.end_cycle().expect("ending the cycle");
    }
}
