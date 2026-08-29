//! A [`Transport`] over WASAPI endpoint buffers.
//!
//! The mixer wants a fixed block and WASAPI wants nothing of the sort, so a FIFO
//! sits per endpoint and a cycle runs when the input side has a whole block.
//!
//! # Two clocks
//!
//! A disagreeing *rate* is handled by [`Stream::open`], which asks the engine to
//! convert. What is left is drift between separate crystals, and the FIFO is the
//! measurement: holding it near a target fill is the same as matching the rates.
//! [`Drift`] turns the fill into a read ratio and [`Fifo::take_resampled`] reads
//! at it. The render endpoint the cycle is clocked by is exempt; a *second*
//! render device gets the same loop on the way out (see
//! [`Fifo::drain_resampled`]). [`Fifo::LIMIT`] remains as the guard for what the
//! loop cannot absorb, so reaching it means something other than drift is wrong.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use anyhow::Result;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::INFINITE;

use crate::audio::pacing;
use crate::mixer::{
    Acquire, Acquired, Clock, Deliveries, Delivery, Events, PortIndex, Published, Transport,
};

use super::com;
use super::stream::{Granted, Stream};

/// Interleaved frames waiting on one side of an endpoint.
struct Fifo {
    samples: VecDeque<f32>,
    channels: usize,
    position: f64,
}

impl Fifo {
    /// How many blocks either side may fall behind before frames are dropped.
    const LIMIT: usize = pacing::FIFO_LIMIT;

    /// **A width of at least one is an invariant, not a check.** Every read here
    /// divides or multiplies by it, and a zero-width FIFO is not a state any
    /// endpoint can be in — `add_input` and `add_output` already clamp what the
    /// stream reports. Settled once, so the innermost loops carry no `max`.
    fn new(channels: usize, duration: usize) -> Self {
        let channels = channels.max(1);

        Self {
            samples: VecDeque::with_capacity(channels * duration * (Self::LIMIT + 1)),
            channels,
            position: 0.0,
        }
    }

    /// How many whole frames are waiting.
    fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    /// How many output frames a resampled read at `ratio` can take before it
    /// runs off the end.
    fn available_at(&self, ratio: f64) -> usize {
        let past = self.position.max(0.0);
        let left = (self.frames() as f64 - past) / ratio.max(f64::EPSILON);
        left.floor().max(0.0) as usize
    }

    /// Put `frames` frames of silence in front of whatever arrives first.
    fn prime(&mut self, frames: usize) {
        self.samples
            .extend(std::iter::repeat_n(0.0, frames * self.channels));
    }

    /// Trim to the bound, dropping the *oldest* frames, and answer how many
    /// went.
    fn trim(&mut self, limit: usize) -> u64 {
        let cap = limit * self.channels;

        if self.samples.len() > cap {
            let excess = self.samples.len() - cap;
            self.samples.drain(..excess);
            return (excess / self.channels) as u64;
        }

        0
    }

    /// Take interleaved frames on at the tail, answering how many frames the
    /// bound then threw away.
    fn push(&mut self, samples: &[f32], limit: usize) -> u64 {
        self.samples.extend(samples.iter().copied());
        self.trim(limit)
    }

    /// Take `frames` frames of silence on at the tail, answering as
    /// [`Fifo::push`] does.
    fn push_silence(&mut self, frames: usize, limit: usize) -> u64 {
        self.samples
            .extend(std::iter::repeat_n(0.0, frames * self.channels));
        self.trim(limit)
    }

    /// Read `frames` output frames, consuming `ratio` input frames for each, and
    /// answer how many frames had to be invented because the ring ran out.
    fn take_resampled(&mut self, frames: usize, ratio: f64, blocks: &mut [Vec<f32>]) -> u64 {
        let channels = self.channels;
        let have = self.frames();

        // Every channel starts from the same place, which is why the start and the
        // end are two variables: a single advancing position would leave the right
        // side a block ahead of the left.
        let start = self.position;
        let mut end = start;

        {
            // Resolved once for the whole read, this being the innermost thing the
            // backend does: four `VecDeque` lookups per output sample each recompute
            // a frame count, which is a division by a channel count the compiler
            // cannot know. Hoisted out, a tap is a multiply, a compare and an index.
            let (front, back) = self.samples.as_slices();
            let last = have.saturating_sub(1);

            for (channel, block) in blocks.iter_mut().enumerate() {
                // Sized rather than cleared: every slot is written below, so zeroing
                // is a memset per channel per cycle that nothing reads.
                block.resize(frames, 0.0);

                let mut at = start;

                for slot in block.iter_mut() {
                    let base = at.floor().max(0.0) as usize;
                    let t = (at - at.floor()) as f32;

                    *slot = hermite(
                        tap(front, back, channels, last, base.saturating_sub(1), channel),
                        tap(front, back, channels, last, base, channel),
                        tap(front, back, channels, last, base + 1, channel),
                        tap(front, back, channels, last, base + 2, channel),
                        t,
                    );

                    at += ratio;
                }

                // They all walk the same path, so they all end in the same place.
                end = at;
            }
        }

        // Everything the read went past is what was consumed, less one frame kept
        // as the interpolator's left-hand tap.
        let reached = end.floor().max(0.0) as usize;
        let consumed = reached.saturating_sub(1).min(have);

        // Read past the end and held the last sample to get there, which is the
        // same shortfall a 1:1 read would have counted.
        let starved = reached.saturating_sub(have) as u64;

        self.samples.drain(..consumed * self.channels);
        self.position = end - consumed as f64;
        starved
    }

    /// Fill `out` with `frames` frames, padding with silence if short, and
    /// answer how many frames the padding stood in for.
    fn drain_into(&mut self, frames: usize, out: &mut [f32]) -> u64 {
        let want = (frames * self.channels).min(out.len());
        let have = self.samples.len().min(want);

        {
            // Two copies rather than a sample at a time: the ring is at most two
            // runs of memory however it is wrapped.
            let (front, back) = self.samples.as_slices();
            let head = front.len().min(have);

            out[..head].copy_from_slice(&front[..head]);
            out[head..have].copy_from_slice(&back[..have - head]);
        }

        // Only as far as was asked for: past `want` belongs to whoever handed the
        // buffer over.
        out[have..want].fill(0.0);

        let starved = ((want - have) / self.channels) as u64;

        self.samples.drain(..have);
        starved
    }

    /// Fill `out` with `frames` frames, consuming `ratio` input frames for each,
    /// and answer how many frames had to be invented.
    fn drain_resampled(&mut self, frames: usize, ratio: f64, out: &mut [f32]) -> u64 {
        let channels = self.channels;
        let want = (frames * channels).min(out.len());
        let have = self.frames();

        // Carried between calls so a fractional position is not lost at a block
        // boundary, the same as the read side.
        let mut at = self.position;

        {
            // Resolved once for the whole drain; see [`Fifo::take_resampled`],
            // which says why.
            let (front, back) = self.samples.as_slices();
            let last = have.saturating_sub(1);

            for frame in out[..want].chunks_mut(channels) {
                let base = at.floor().max(0.0) as usize;
                let t = (at - at.floor()) as f32;

                for (channel, slot) in frame.iter_mut().enumerate() {
                    *slot = hermite(
                        tap(front, back, channels, last, base.saturating_sub(1), channel),
                        tap(front, back, channels, last, base, channel),
                        tap(front, back, channels, last, base + 1, channel),
                        tap(front, back, channels, last, base + 2, channel),
                        t,
                    );
                }

                at += ratio;
            }
        }

        // Everything the drain went past is what was consumed, less one frame
        // kept as the interpolator's left-hand tap.
        let reached = at.floor().max(0.0) as usize;
        let consumed = reached.saturating_sub(1).min(have);
        let starved = reached.saturating_sub(have) as u64;

        self.samples.drain(..consumed * channels);
        self.position = at - consumed as f64;
        starved
    }
}

/// One channel of one frame out of a ring's two halves, with the ends held
/// rather than read past.
#[inline]
fn tap(
    front: &[f32],
    back: &[f32],
    channels: usize,
    last: usize,
    frame: usize,
    channel: usize,
) -> f32 {
    let at = frame.min(last) * channels + channel;

    match front.get(at) {
        Some(&sample) => sample,
        // Past the first run, so that far into the second. A ring that has not
        // wrapped has an empty second run and never reaches this.
        None => back.get(at - front.len()).copied().unwrap_or(0.0),
    }
}

/// Catmull-Rom between `b` and `c`, with `a` and `d` as the shoulders.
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
/// The measurement is the fill itself: there is no shared clock to time two
/// endpoints against, but the FIFO integrates the difference for free.
/// Proportional and deliberately slow, since the error is parts per million and a
/// fast loop would turn jitter into audible pitch movement.
///
/// # Filtering
///
/// The fill moves by a whole packet whenever a wake carries two, which is noise
/// rather than drift. So it is filtered first: [`Drift::SMOOTHING`] sets the
/// window and [`Drift::GAIN`] is the value that leaves the loop critically damped
/// at it.
struct Drift {
    ratio: f64,
    target: f64,
    average: f64,
}

impl Drift {
    /// How far the ratio may be pushed from 1.0, as a fraction.
    const RANGE: f64 = 0.005;

    /// How much of each reading the filtered fill takes on.
    const SMOOTHING: f64 = 0.002;

    /// How hard to correct, against the *filtered* fill.
    const GAIN: f64 = 0.00075;

    fn new(target: usize) -> Self {
        Self {
            ratio: 1.0,
            target: target as f64,
            average: target as f64,
        }
    }

    /// Note the fill this cycle began with and answer the ratio to read at.
    fn ratio(&mut self, fill: usize) -> f64 {
        if self.target <= 0.0 {
            return 1.0;
        }

        let fill = fill as f64;
        let average = self.average + (fill - self.average) * Self::SMOOTHING;
        self.average = average;

        // Positive when the FIFO is fuller than wanted, which means the input
        // side is running fast and should be read faster to match.
        let error = (average - self.target) / self.target;

        self.ratio = (1.0 + error * Self::GAIN).clamp(1.0 - Self::RANGE, 1.0 + Self::RANGE);
        self.ratio
    }

    /// The ratio the last reading settled on, for a question asked between
    /// readings.
    fn current(&self) -> f64 {
        self.ratio
    }
}

/// What paces a desk that has no endpoint to take a clock from.
struct Pace {
    block: Duration,
    due: Instant,
}

impl Pace {
    /// How far behind the deadline may fall before it is moved rather than
    /// caught up to.
    const SLIP: u32 = 4;

    fn new(rate: u32, duration: usize, now: Instant) -> Self {
        // Nanoseconds rather than seconds as a float, so a period that divides
        // evenly stays even.
        let nanos = (duration as u64)
            .saturating_mul(1_000_000_000)
            .checked_div(u64::from(rate))
            .unwrap_or(0);

        Self {
            // Never zero: a block of no time at all is the same spin this type
            // exists to stop.
            block: Duration::from_nanos(nanos.max(1)),
            due: now,
        }
    }

    /// Start counting from `now`, which is the moment the endpoints were
    /// started rather than the moment they were opened.
    fn reset(&mut self, now: Instant) {
        self.due = now;
    }

    /// Whether a cycle has come due, taking it if it has.
    fn ready(&mut self, now: Instant) -> bool {
        if now < self.due {
            return false;
        }

        self.due = match now.saturating_duration_since(self.due) > self.block * Self::SLIP {
            true => now + self.block,
            false => self.due + self.block,
        };

        true
    }

    /// How long a wait may block before this says another cycle is due, in
    /// milliseconds.
    fn timeout(&self) -> u32 {
        u32::try_from(self.block.as_millis())
            .unwrap_or(u32::MAX)
            .max(1)
    }
}

/// What one endpoint has been through since its stream was opened, as running
/// totals.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Trouble {
    pub(super) short: u64,
    pub(super) late: u64,
    pub(super) discontinuities: u64,
    pub(super) missed: u64,
    pub(super) slack: Option<u32>,
    pub(super) dropped: u64,
    pub(super) starved: u64,
}

impl Trouble {
    /// Note that this endpoint had `frames` in hand when it was served.
    fn had(&mut self, frames: u32) {
        self.slack = Some(match self.slack {
            Some(slack) => slack.min(frames),
            None => frames,
        });
    }

    /// What climbed since `said`, which is one reading's worth of trouble.
    fn since(self, said: Trouble) -> Trouble {
        Trouble {
            short: self.short.saturating_sub(said.short),
            late: self.late.saturating_sub(said.late),
            discontinuities: self.discontinuities.saturating_sub(said.discontinuities),
            missed: self.missed.saturating_sub(said.missed),
            slack: self.slack,
            dropped: self.dropped.saturating_sub(said.dropped),
            starved: self.starved.saturating_sub(said.starved),
        }
    }

    /// Fold another endpoint's reading into this one.
    fn add(&mut self, other: Trouble) {
        self.short = self.short.saturating_add(other.short);
        self.late = self.late.saturating_add(other.late);
        self.discontinuities = self.discontinuities.saturating_add(other.discontinuities);
        self.missed = self.missed.saturating_add(other.missed);
        self.dropped = self.dropped.saturating_add(other.dropped);
        self.starved = self.starved.saturating_add(other.starved);

        self.slack = match (self.slack, other.slack) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }

    /// Whether every counter is zero, which is a reading with nothing to say.
    fn is_quiet(self) -> bool {
        let Trouble {
            short,
            late,
            discontinuities,
            missed,
            slack: _,
            dropped,
            starved,
        } = self;

        (short | late | discontinuities | missed | dropped | starved) == 0
    }

    /// This record as the settings and DSP pages read it, beside the sizes it
    /// is about.
    fn health(
        self,
        device: &str,
        role: api::Role,
        period: usize,
        buffer: u32,
    ) -> api::DeviceHealth {
        api::DeviceHealth {
            device: device.to_owned(),
            role,
            period: u32::try_from(period).unwrap_or(u32::MAX),
            buffer,
            short: self.short,
            late: self.late,
            discontinuities: self.discontinuities,
            missed: self.missed,
            dropped: self.dropped,
            starved: self.starved,
            slack: self.slack,
        }
    }
}

/// What one side of the desk has been through since it was last asked. See
/// [`Endpoints::drain_trouble`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Drained {
    pub(super) inputs: Trouble,
    pub(super) outputs: Trouble,
}

/// One capture endpoint, and the block each of its channels holds for the cycle
/// being run.
struct Input {
    stream: Stream,
    endpoint: String,
    channels: usize,
    packet: usize,
    fifo: Fifo,
    drift: Drift,
    blocks: Vec<Vec<f32>>,
    loopback: bool,
    short: bool,
    trouble: Trouble,
    reported: Trouble,
    lost: bool,
}

/// One render endpoint, and the block each of its channels is being given.
struct Output {
    stream: Stream,
    endpoint: String,
    channels: usize,
    packet: usize,
    fifo: Fifo,
    drift: Option<Drift>,
    blocks: Vec<Vec<f32>>,
    trouble: Trouble,
    reported: Trouble,
    lost: bool,
}

/// Everything standing in front of one stream that is not the stream: the
/// FIFO, the loop holding it, and the record of what it has been through.
struct Buffering {
    fifo: Fifo,
    drift: Option<Drift>,
    trouble: Trouble,
    reported: Trouble,
}

/// One endpoint as it crosses a repatch: the stream, and the buffering that was
/// standing in front of it.
pub(super) struct Carried {
    pub(super) stream: Stream,
    buffering: Option<Buffering>,
}

impl Carried {
    /// A stream that has only just been opened.
    pub(super) fn opened(stream: Stream) -> Self {
        Self {
            stream,
            buffering: None,
        }
    }
}

/// Which endpoint channel each transport port index names, per direction.
#[derive(Default)]
struct Ports {
    inputs: Vec<(usize, usize)>,
    outputs: Vec<(usize, usize)>,
}

impl Ports {
    /// One direction's table.
    fn side(&mut self, direction: api::Direction) -> &mut Vec<(usize, usize)> {
        match direction {
            api::Direction::Input => &mut self.inputs,
            api::Direction::Output => &mut self.outputs,
        }
    }

    /// Hand out a port naming channel `channel` of the endpoint at `at`.
    fn allocate(&mut self, direction: api::Direction, at: usize, channel: usize) -> PortIndex {
        let ports = self.side(direction);
        let index = PortIndex::new(ports.len() as u32);
        ports.push((at, channel));
        index
    }
}

/// The mixer's view of however many endpoints are open.
pub(super) struct Endpoints {
    inputs: Vec<Input>,
    outputs: Vec<Output>,
    ports: Ports,
    rate: u32,
    duration: usize,
    cycle: u32,
    acquired: Vec<(usize, usize)>,
    started: Option<Instant>,
    pace: Pace,
    interleaved: Vec<f32>,
}

impl Endpoints {
    pub(super) fn new(rate: u32, duration: usize) -> Self {
        Self {
            inputs: Vec::new(),
            outputs: Vec::new(),
            ports: Ports::default(),
            rate,
            duration,
            cycle: 1,
            acquired: Vec::new(),
            started: None,
            pace: Pace::new(rate, duration, Instant::now()),
            interleaved: Vec::new(),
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

    /// What each endpoint here was actually granted, keyed by the name it is
    /// published under.
    pub(super) fn running(&self) -> impl Iterator<Item = (&str, Granted)> {
        let inputs = self.inputs.iter().map(|i| (&i.endpoint, &i.stream, i.lost));
        let outputs = self
            .outputs
            .iter()
            .map(|o| (&o.endpoint, &o.stream, o.lost));

        inputs
            .chain(outputs)
            .filter(|&(_, _, lost)| !lost)
            .filter_map(|(endpoint, stream, _)| Some((endpoint.as_str(), stream.granted().ok()?)))
    }

    /// Take on a capture endpoint, answering where it sits.
    pub(super) fn add_input(&mut self, endpoint: String, carried: Carried) -> usize {
        let Carried { stream, buffering } = carried;

        let channels = usize::from(stream.layout().channels).max(1);
        let loopback = stream.loopback();
        let at = self.inputs.len();

        // What this endpoint delivers at a time, which is not what the cycle takes:
        // every endpoint resolves its own period, and both the fill this FIFO is
        // aimed at and the bound it is trimmed at are measured in it. Falls back to
        // the cycle where the endpoint will not say. See `audio::pacing`.
        let packet = packet_of(&stream, self.duration);

        let target = pacing::target(self.duration, packet);

        // Whatever was standing in front of the stream, still standing: the frames
        // waiting are still the next ones due and the loop is still where it
        // converged. A stream only just opened starts the record from nothing and
        // its FIFO from the fill the loop would hold it at anyway. See
        // [`Fifo::prime`].
        let Buffering {
            fifo,
            drift,
            trouble,
            reported,
        } = buffering
            .filter(|buffering| fits(&buffering.fifo, channels))
            .unwrap_or_else(|| {
                let mut fifo = Fifo::new(channels, self.duration.max(packet));
                fifo.prime(target);

                Buffering {
                    fifo,
                    drift: None,
                    trouble: Trouble::default(),
                    reported: Trouble::default(),
                }
            });

        self.inputs.push(Input {
            stream,
            endpoint,
            channels,
            packet,
            fifo,
            drift: drift.unwrap_or_else(|| Drift::new(target)),
            blocks: vec![vec![0.0; self.duration]; channels],
            loopback,
            short: false,
            trouble,
            reported,
            lost: false,
        });

        at
    }

    /// Take on a render endpoint, answering where it sits.
    pub(super) fn add_output(&mut self, endpoint: String, carried: Carried, clock: bool) -> usize {
        let Carried { stream, buffering } = carried;

        let channels = usize::from(stream.layout().channels).max(1);
        let at = self.outputs.len();

        // As on the way in: what this device takes at a time, which the cycle
        // need not agree with even on the endpoint the clock is taken from.
        let packet = packet_of(&stream, self.duration);

        let target = pacing::target(self.duration, packet);

        // As on the way in: what has been mixed is still owed to the device. A
        // fresh FIFO is primed only where a loop will hold it — the clock endpoint
        // is written 1:1 and gated by `ready`, so silence would only be latency.
        let Buffering {
            fifo,
            drift,
            trouble,
            reported,
        } = buffering
            .filter(|buffering| fits(&buffering.fifo, channels))
            .unwrap_or_else(|| {
                let mut fifo = Fifo::new(channels, self.duration.max(packet));

                if !clock {
                    fifo.prime(target);
                }

                Buffering {
                    fifo,
                    drift: None,
                    trouble: Trouble::default(),
                    reported: Trouble::default(),
                }
            });

        self.outputs.push(Output {
            stream,
            endpoint,
            channels,
            packet,
            fifo,
            drift: match clock {
                true => None,
                // Carried over where there was one, so an endpoint nobody
                // touched keeps the correction it had converged to.
                false => Some(drift.unwrap_or_else(|| Drift::new(target))),
            },
            blocks: vec![vec![0.0; self.duration]; channels],
            trouble,
            reported,
            lost: false,
        });

        at
    }

    /// Hand out a transport port on one channel of one open endpoint.
    pub(super) fn port_for(
        &mut self,
        direction: api::Direction,
        at: usize,
        channel: usize,
    ) -> Option<PortIndex> {
        let channels = match direction {
            api::Direction::Input => self.inputs.get(at)?.channels,
            api::Direction::Output => self.outputs.get(at)?.channels,
        };

        if channel >= channels {
            return None;
        }

        Some(self.ports.allocate(direction, at, channel))
    }

    /// Whether an endpoint is open here and still answering, by what it was
    /// opened for.
    pub(super) fn has(&self, endpoint: &str, direction: api::Direction) -> bool {
        match direction {
            api::Direction::Input => self
                .inputs
                .iter()
                .any(|i| !i.lost && i.endpoint == endpoint),
            api::Direction::Output => self
                .outputs
                .iter()
                .any(|o| !o.lost && o.endpoint == endpoint),
        }
    }

    /// Give back every open stream, by what it was opened for.
    pub(super) fn into_carried(self) -> HashMap<(String, api::Direction), Carried> {
        let inputs = self.inputs.into_iter().filter(|i| !i.lost).map(|i| {
            (
                (i.endpoint, api::Direction::Input),
                Carried {
                    stream: i.stream,
                    buffering: Some(Buffering {
                        fifo: i.fifo,
                        drift: Some(i.drift),
                        trouble: i.trouble,
                        reported: i.reported,
                    }),
                },
            )
        });

        let outputs = self.outputs.into_iter().filter(|o| !o.lost).map(|o| {
            (
                (o.endpoint, api::Direction::Output),
                Carried {
                    stream: o.stream,
                    buffering: Some(Buffering {
                        fifo: o.fifo,
                        drift: o.drift,
                        trouble: o.trouble,
                        reported: o.reported,
                    }),
                },
            )
        });

        inputs.chain(outputs).collect()
    }

    /// Start every endpoint. Nothing signals until this, which is why the wait is
    /// built first.
    pub(super) fn start(&mut self) -> Result<()> {
        for input in &mut self.inputs {
            if let Err(error) = input.stream.start() {
                if !com::invalidated(&error) {
                    return Err(error);
                }

                tracing::warn!(
                    endpoint = %input.endpoint,
                    "Capture endpoint went away before it could be started: {error:#}"
                );

                input.lost = true;
            }
        }

        for output in &mut self.outputs {
            if let Err(error) = output.stream.start() {
                if !com::invalidated(&error) {
                    return Err(error);
                }

                tracing::warn!(
                    endpoint = %output.endpoint,
                    "Render endpoint went away before it could be started: {error:#}"
                );

                output.lost = true;
            }
        }

        // Counted from here rather than when this set was built: opening a handful
        // of endpoints takes long enough that such a deadline is already behind.
        self.pace.reset(Instant::now());

        Ok(())
    }

    /// Every handle the wait is built over, in the order it will report them.
    /// Only the streams that signal one. A loopback is read off whatever else
    /// woke the thread and announces nothing, so a handle for it would be one
    /// the wait blocked on and never heard from.
    pub(super) fn events(&self) -> impl Iterator<Item = HANDLE> + '_ {
        self.inputs
            .iter()
            .filter_map(|i| i.stream.event())
            .chain(self.outputs.iter().filter_map(|o| o.stream.event()))
    }

    /// Take whatever the capture endpoints have ready.
    pub(super) fn pump_in(&mut self) -> Result<()> {
        let duration = self.duration;

        for input in &mut self.inputs {
            let channels = input.channels;

            // Per endpoint, because the packet is: one bound measured in the cycle
            // sits below this one's own sawtooth wherever its period is longer, and
            // the frames dropped were counted as clock drift.
            let limit = pacing::bound(duration, input.packet);
            let fifo = &mut input.fifo;
            let trouble = &mut input.trouble;

            let read = input.stream.capture(|samples, silent| {
                trouble.dropped += if silent {
                    // The memory behind a silent packet is undefined rather than
                    // quiet, so the silence it stands for is written straight onto
                    // the tail.
                    fifo.push_silence(samples.len() / channels, limit)
                } else {
                    fifo.push(samples, limit)
                };
            });

            match read {
                // What the engine overwrote before livemix read it, which nothing
                // else here can see: the FIFO is handed a shorter run and cannot
                // know a longer one was due. See [`Stream::capture`].
                Ok(discontinuities) => input.trouble.discontinuities += discontinuities,
                Err(error) => {
                    if !com::invalidated(&error) {
                        return Err(error);
                    }

                    tracing::warn!(
                        endpoint = %input.endpoint,
                        "Capture endpoint is no longer there: {error:#}"
                    );

                    input.lost = true;
                }
            }
        }

        Ok(())
    }

    /// Give the render endpoints whatever they have room for.
    pub(super) fn pump_out(&mut self) -> Result<()> {
        for output in &mut self.outputs {
            let room = match output.stream.room() {
                Ok(room) => room,
                Err(error) => {
                    if !com::invalidated(&error) {
                        return Err(error);
                    }

                    tracing::warn!(
                        endpoint = %output.endpoint,
                        "Render endpoint is no longer there: {error:#}"
                    );

                    output.lost = true;
                    continue;
                }
            };

            // Counted before anything is written, being about what happened before
            // this thread ran: an endpoint holding nothing played whatever the
            // engine left in the buffer, whatever is waiting in the FIFO behind it.
            // This is the fault a device buffer set too small produces.
            if room.dry() {
                output.trouble.late += 1;
            }

            // How much it still had to play when livemix arrived, which is the
            // margin the next late wake has to fit inside.
            output.trouble.had(room.padding);

            if room.space == 0 {
                continue;
            }

            let waiting = output.fifo.frames();

            // Nothing to correct on the endpoint the clock came from, hence `None`:
            // the mixer runs a cycle when that device asks for one. Every other
            // render endpoint is read out at whatever ratio holds its FIFO steady.
            // See [`Output::drift`].
            let ratio = output.drift.as_mut().map(|drift| drift.ratio(waiting));

            // How many frames the FIFO can actually supply, which is not what it
            // holds: the interpolator keeps a frame to its left and reaches further
            // than it writes at any ratio but one.
            let available = output.fifo.available_at(ratio.unwrap_or(1.0));

            // Only what is actually held: padding with silence would push real audio
            // further behind the device.
            let frames = room.space.min(u32::try_from(available).unwrap_or(u32::MAX));

            output.trouble.short += shortfall(room.padding, frames, output.packet);

            if frames == 0 {
                continue;
            }

            let fifo = &mut output.fifo;
            let trouble = &mut output.trouble;

            let written = output.stream.render(frames, |out| {
                trouble.starved += match ratio {
                    Some(ratio) => fifo.drain_resampled(frames as usize, ratio, out),
                    None => fifo.drain_into(frames as usize, out),
                };
            });

            if let Err(error) = written {
                if !com::invalidated(&error) {
                    return Err(error);
                }

                tracing::warn!(
                    endpoint = %output.endpoint,
                    "Render endpoint is no longer there: {error:#}"
                );

                output.lost = true;
            }
        }

        Ok(())
    }

    /// Whether any endpoint here has said it is not there any more.
    pub(super) fn retired(&self) -> bool {
        self.inputs.iter().any(|i| i.lost) || self.outputs.iter().any(|o| o.lost)
    }

    /// Whether a cycle has both something to consume and somewhere to put what
    /// it produces.
    pub(super) fn ready(&mut self) -> bool {
        // Nothing here keeps time, so the wall clock does: both halves below are
        // `all()` and vacuously true with nothing to iterate. See [`Pace`].
        if !self.paced() {
            return self.pace.ready(Instant::now());
        }

        // A capture endpoint gates the cycle only where it keeps the time. With a
        // render endpoint clocking the desk, a short capture is a source that
        // missed its handover: the cycle runs, that device contributes silence and
        // takes the xrun, so one jittery microphone cannot hold up the desk. With
        // no render endpoint they go on pacing it, which is also right for a desk
        // that is only recording. A loopback never gates either way — it has
        // frames only while something is playing, and `inputs` delivers silence.
        // See [`Endpoints::inputs`].
        let clocked = self.outputs.iter().any(|o| o.drift.is_none());

        // Asked as the read will ask it, at the ratio the loop last settled on; see
        // `Fifo::available_at`.
        let gating = self
            .inputs
            .iter()
            .filter(|i| !i.loopback && !clocked)
            .map(|i| i.fifo.available_at(i.drift.current()));

        // And nor does a render endpoint that is not the clock: back-pressure only
        // works against the device the cycle is paced by, or two render devices
        // leave the mixer at the slower one's rate. See [`Output::drift`].
        ready_for(
            self.duration,
            gating,
            self.outputs
                .iter()
                .filter(|o| o.drift.is_none())
                .map(|o| (o.fifo.frames(), o.packet)),
        )
    }

    /// Whether any endpoint here keeps time for the cycle.
    fn paced(&self) -> bool {
        self.outputs.iter().any(|o| o.drift.is_none()) || self.inputs.iter().any(|i| !i.loopback)
    }

    /// How long the wait may block before a cycle is due.
    pub(super) fn timeout(&self) -> u32 {
        match self.paced() {
            true => INFINITE,
            false => self.pace.timeout(),
        }
    }

    /// What each open endpoint has had to put up with, and put the desk through,
    /// as the settings and DSP pages read it.
    pub(super) fn device_health(&self) -> Vec<api::DeviceHealth> {
        // What the device is: an input of the desk is fed by a source, an output
        // plays into a sink. See `api::Role`.
        let inputs = self.inputs.iter().filter(|i| !i.lost).map(|i| {
            i.trouble
                .health(&i.endpoint, api::Role::Source, i.packet, i.stream.frames())
        });

        let outputs = self.outputs.iter().filter(|o| !o.lost).map(|o| {
            o.trouble
                .health(&o.endpoint, api::Role::Sink, o.packet, o.stream.frames())
        });

        inputs.chain(outputs).collect()
    }

    /// What every endpoint has been through since this was last asked, summed
    /// per side, and noted as reported.
    pub(super) fn drain_trouble(&mut self) -> Drained {
        let mut drained = Drained::default();

        for input in &mut self.inputs {
            let climbed = input.trouble.since(input.reported);
            input.reported = input.trouble;

            if !climbed.is_quiet() {
                tracing::warn!(
                    endpoint = %input.endpoint,
                    ?climbed,
                    "Capture endpoint has been in trouble"
                );
            }

            drained.inputs.add(climbed);
        }

        for output in &mut self.outputs {
            let climbed = output.trouble.since(output.reported);
            output.reported = output.trouble;

            if !climbed.is_quiet() {
                tracing::warn!(
                    endpoint = %output.endpoint,
                    ?climbed,
                    "Render endpoint has been in trouble"
                );
            }

            drained.outputs.add(climbed);
        }

        drained
    }
}

/// How many frames one endpoint moves at a time, falling back to the cycle's own
/// size where it will not say.
fn packet_of(stream: &Stream, duration: usize) -> usize {
    stream
        .period()
        .ok()
        .map_or(duration, |frames| (frames as usize).max(1))
}

/// Whether a cycle has both something to consume and somewhere to put what it
/// produces, given how many frames each side is holding.
fn ready_for(
    duration: usize,
    inputs: impl Iterator<Item = usize>,
    outputs: impl Iterator<Item = (usize, usize)>,
) -> bool {
    inputs.into_iter().all(|frames| frames >= duration)
        && outputs
            .into_iter()
            .all(|(frames, packet)| has_room(frames, duration, packet))
}

/// What one capture endpoint hands the cycle: the block that was deinterleaved
/// for it, or a miss where it had not got a whole one.
fn delivered(block: &[f32], short: bool, loopback: bool) -> Handed<'_> {
    match short && !loopback {
        true => Handed::Missed,
        false => Handed::Block(block),
    }
}

/// How many frames a render endpoint will be missing by the time it next wakes,
/// given what it was still holding, what it has just been written, and the
/// period it consumes between wakes.
fn shortfall(padding: u32, written: u32, packet: usize) -> u64 {
    let held = padding.saturating_add(written);
    let owed = u32::try_from(packet).unwrap_or(u32::MAX);
    u64::from(owed.saturating_sub(held))
}

/// Whether a render FIFO already holding `frames` has room for another block.
fn has_room(frames: usize, duration: usize, packet: usize) -> bool {
    frames + duration <= pacing::lead(duration, packet)
}

/// Whether buffering carried over from the last pass still fits the endpoint it
/// is about to be carried onto.
fn fits(fifo: &Fifo, channels: usize) -> bool {
    fifo.channels == channels
}

/// Gather one block per channel into the interleaved frames a device reads.
fn interleave(out: &mut Vec<f32>, frames: usize, blocks: &[Vec<f32>], channels: usize) {
    // Sized once and written through below, so the gather itself never stops to
    // grow the buffer and carries no bounds check per sample.
    out.clear();
    out.resize(frames * channels, 0.0);

    for (channel, block) in blocks.iter().enumerate().take(channels) {
        let have = block.len().min(frames);

        for (slot, sample) in out[channel..]
            .iter_mut()
            .step_by(channels)
            .zip(&block[..have])
        {
            *slot = *sample;
        }
    }
}

/// Sum one published block into what an endpoint channel is carrying.
fn mix_into(block: &mut [f32], samples: &[f32]) {
    let len = block.len().min(samples.len());

    for (block, sample) in block[..len].iter_mut().zip(&samples[..len]) {
        *block += *sample;
    }
}

/// The sources feeding one input port, which on an endpoint is exactly one.
enum Handed<'a> {
    Block(&'a [f32]),
    Missed,
}

struct One<'a>(Option<Handed<'a>>);

impl Deliveries for One<'_> {
    fn next(&mut self) -> Option<Delivery<'_>> {
        Some(match self.0.take()? {
            Handed::Block(samples) => Delivery::Block(samples),
            Handed::Missed => Delivery::Missed,
        })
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
        // Every cycle reaching here is ours to run: livemix drives these endpoints
        // itself.
        self.started = Some(Instant::now());
        Ok(true)
    }

    fn end_cycle(&mut self) -> Result<Option<u64>> {
        // Read before the interleaving below, so the cycle's own work is measured
        // against its own budget.
        let elapsed = self
            .started
            .take()
            .map(|started| u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX));

        let duration = self.duration;
        let interleaved = &mut self.interleaved;

        // Whatever the cycle wrote into each output's blocks becomes interleaved
        // frames the device can be given as room appears.
        for output in &mut self.outputs {
            // Per endpoint, as on the way in: the clock endpoint answers with the
            // cycle, and a second render device with whatever it takes at a time.
            let limit = pacing::bound(duration, output.packet);

            interleave(interleaved, duration, &output.blocks, output.channels);
            output.trouble.dropped += output.fifo.push(interleaved, limit);

            // Left silent rather than emptied and regrown: `mix_into` sums onto what
            // is there, so the first publisher must be adding onto silence.
            for block in &mut output.blocks {
                block.fill(0.0);
            }
        }

        self.acquired.clear();
        self.cycle = self.cycle.wrapping_add(1);
        Ok(elapsed)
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
            // A device that has not got a whole block does not get read: reading
            // anyway would hold the interpolator's last sample across the gap and
            // empty the FIFO of the frames that did arrive. The fill is measured
            // before anything is read, at the ratio the read will reach at; see
            // `Fifo::available_at`.
            let ratio = input.drift.ratio(input.fifo.frames());
            let available = input.fifo.available_at(ratio);
            input.short = available < duration;

            if input.short {
                for block in &mut input.blocks {
                    block.fill(0.0);
                }

                // An idle loopback is silence, not a fault: nothing played to a
                // device means nothing to read from it.
                if !input.loopback {
                    input.trouble.missed += 1;
                }

                continue;
            }

            // What it had over and above the block it owed: at zero the next cycle
            // is the one it misses. Not the raw fill, which is a different number
            // on every desk.
            input
                .trouble
                .had(u32::try_from(available - duration).unwrap_or(u32::MAX));

            input.trouble.starved += input
                .fifo
                .take_resampled(duration, ratio, &mut input.blocks);
        }

        // One visit per port, not per endpoint channel: a channel two strips are
        // patched to is handed to both, as PipeWire copies a twice-linked port.
        for (index, &(at, channel)) in self.ports.inputs.iter().enumerate() {
            let Some(input) = self.inputs.get(at) else {
                continue;
            };

            let Some(block) = input.blocks.get(channel) else {
                continue;
            };

            let mut one = One(Some(delivered(block, input.short, input.loopback)));
            visit(PortIndex::new(index as u32), &mut one);
        }

        Ok(())
    }

    fn output_ports(&self, visit: &mut dyn FnMut(PortIndex)) {
        for index in 0..self.ports.outputs.len() {
            visit(PortIndex::new(index as u32));
        }
    }

    fn has_peers(&self, _: PortIndex) -> bool {
        // The endpoint is always reading: there is no graph here for a port to be
        // unlinked in.
        true
    }

    fn acquire(&mut self, port: PortIndex, _: u32) -> Result<(Acquired, usize), Acquire> {
        let Some(&(at, channel)) = self.ports.outputs.get(port.index()) else {
            return Err(Acquire::Unnegotiated);
        };

        let Some(output) = self.outputs.get(at) else {
            return Err(Acquire::Unnegotiated);
        };

        // The device is further behind than there is room for this block, so it has
        // nowhere to go: an xrun, and the right one. Which bound that is depends on
        // what paces the endpoint — the clock endpoint is gated on the same rule
        // the cycle is, and a second render device is held near its own target by
        // the loop in front of it.
        let free = match output.drift {
            Some(_) => output.fifo.frames() < pacing::bound(self.duration, output.packet),
            None => has_room(output.fifo.frames(), self.duration, output.packet),
        };

        if !free {
            return Err(Acquire::Busy);
        }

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

        mix_into(block, samples);

        // Nothing here is a peer that can fall behind: the device took the last
        // block or the FIFO is holding it, which `acquire` already answers for.
        0
    }

    fn publish_events(&mut self, _: Acquired, _: &Events) -> Published {
        // WASAPI has nowhere to put a MIDI message, so this backend never stands a
        // MIDI strip up. Unreachable rather than unimplemented, and zero loses
        // nothing if it is reached. See `api::Signal`.
        //
        // **Not `unsendable`**: that would have the mixer throw a message away
        // on a backend that simply never carries one.
        Published::default()
    }

    fn release(&mut self, _: Acquired) {
        // There is no pool to give anything back to: `acquire` reserves nothing
        // here, it only answers whether the FIFO has room, and a block that is
        // never mixed in is a block the device never sees. Unreachable anyway,
        // for the reason `publish_events` gives.
    }
}

#[cfg(test)]
mod tests {
    use std::iter::empty;

    use super::{
        Carried, Drift, Endpoints, Fifo, Handed, Pace, Ports, Stream, Transport, delivered, fits,
        has_room, hermite, interleave, mix_into, pacing, ready_for, shortfall, tap,
    };
    use crate::audio::pacing::RENDER_LEAD;
    use crate::audio::platform::windows::stream::{Rate, Room};

    /// **A capture device that had nothing ready says so, and the desk runs
    /// anyway.** It used to hold the cycle back instead, which on a desk clocked
    /// by a render endpoint meant one slow microphone stopped the speakers being
    /// fed — silently, since a cycle that does not run counts nothing anywhere.
    #[test]
    fn a_capture_device_with_no_block_is_a_miss_rather_than_a_stall() {
        let block = [0.0f32; 4];

        assert!(
            matches!(delivered(&block, true, false), Handed::Missed),
            "a short capture endpoint has to be reported as one"
        );

        assert!(matches!(delivered(&block, false, false), Handed::Block(_)));
    }

    /// An idle loopback is not a device falling behind: it has frames only while
    /// something is playing, so a quiet machine hands over empty blocks by
    /// construction.
    #[test]
    fn a_quiet_loopback_is_silence_and_not_a_fault() {
        let block = [0.0f32; 4];

        assert!(
            matches!(delivered(&block, true, true), Handed::Block(_)),
            "a loopback with nothing to read was reported as a fault"
        );
    }

    /// **What gates the cycle is what keeps the time.** With a render endpoint
    /// clocking the desk the capture endpoints are not asked, so a device that
    /// is short no longer stops a cycle that has somewhere to put its output —
    /// which is the whole of the change, seen at the rule it is made of.
    #[test]
    fn a_clocked_desk_does_not_wait_for_its_capture_devices() {
        // A render endpoint with room, and a capture endpoint holding less than
        // a block. Asked about both, this is not ready; asked about the render
        // side alone, it is.
        let outputs = || [(0usize, 480usize)].into_iter();

        assert!(!ready_for(480, [300].into_iter(), outputs()));
        assert!(ready_for(480, empty(), outputs()));

        // And the back-pressure the render side provides is untouched: a full
        // FIFO still stops cycles, which is what stops the mixer running away
        // from the device it is clocked by.
        assert!(!ready_for(480, empty(), [(960, 480)].into_iter()));
    }

    /// A device with room going spare is not a device in trouble: the mixer is held
    /// to `pacing::lead` frames ahead, so an endpoint whose buffer is larger than
    /// the lead has room left on every wake. Measured against what it consumes
    /// before livemix is next due.
    #[test]
    fn room_going_spare_is_not_a_shortfall() {
        // A 480-frame period in a buffer that holds four of them, served while
        // it still had two: 960 frames of room, and the mixer allowed to be two
        // 128-frame blocks ahead. Nothing here is wrong.
        assert_eq!(shortfall(960, 256, 480), 0);

        // Exactly enough to reach the next wake is not a fault either. It is the
        // edge, and the edge is where a device that is keeping up sits.
        assert_eq!(shortfall(0, 480, 480), 0);
    }

    /// **And a device that will not last until the next wake is.** Whatever it
    /// is holding after being served has to cover one period, since a period is
    /// what it plays before livemix is due back — so this is the glitch seen the
    /// wake *before* it is heard.
    #[test]
    fn a_device_that_will_not_reach_its_next_wake_is_short() {
        // Held nothing, given a third of what it will play. The other two
        // thirds are whatever the engine left in the buffer, which is the
        // distortion a device buffer set too small produces.
        assert_eq!(shortfall(0, 160, 480), 320);

        // And the same shortfall arrived at from the other side: it was holding
        // some, and what it was given still does not carry it over.
        assert_eq!(shortfall(100, 60, 480), 320);
    }

    /// An endpoint holding nothing has already glitched, whatever is in the FIFO
    /// behind it: it played whatever was left in the buffer before this thread was
    /// scheduled. A different fault from being handed too little.
    #[test]
    fn an_endpoint_that_has_run_out_says_so() {
        assert!(
            Room {
                space: 480,
                padding: 0
            }
            .dry()
        );

        assert!(
            !Room {
                space: 479,
                padding: 1
            }
            .dry()
        );
    }

    /// **A desk with nothing to pace it runs on the wall clock, not flat out.**
    #[test]
    fn a_desk_nothing_paces_runs_on_the_wall_clock() {
        use std::time::{Duration, Instant};

        let start = Instant::now();
        let mut pace = Pace::new(48_000, 480, start);

        // The first cycle is due immediately, and the second is not: that
        // second answer is the whole of the fix.
        assert!(pace.ready(start));
        assert!(!pace.ready(start));
        assert!(!pace.ready(start + Duration::from_millis(9)));

        // A block later, one more — and only one.
        assert!(pace.ready(start + Duration::from_millis(10)));
        assert!(!pace.ready(start + Duration::from_millis(10)));

        // A wake that carried two blocks runs the two that were owed.
        let late = start + Duration::from_millis(30);
        assert!(pace.ready(late));
        assert!(pace.ready(late));
        assert!(!pace.ready(late));

        // **And a machine that was asleep does not owe an hour of cycles.**
        // Past the slip the deadline is moved to now rather than caught up to,
        // so what follows is one block's worth of work and not a burst of it.
        let woke = start + Duration::from_secs(60);
        assert!(pace.ready(woke));
        assert!(!pace.ready(woke));
    }

    /// **An unpaced desk has to be woken by something, and there is only the
    /// timeout.** Every handle in the wait past the two doorbells belongs to an
    /// endpoint that signals; with none of them, a wait with no timeout sits on
    /// the doorbells for ever and the cycles above never come due at all.
    #[test]
    fn nothing_to_signal_means_the_wait_has_to_time_out() {
        use windows_sys::Win32::System::Threading::INFINITE;

        // A desk with no endpoint whatever, which is the machine with no
        // playback device that `FALLBACK_DURATION` is for.
        let endpoints = Endpoints::new(48_000, 480);

        assert!(!endpoints.paced());
        assert_eq!(
            endpoints.timeout(),
            10,
            "a block at 48k is ten milliseconds"
        );
        assert_ne!(endpoints.timeout(), INFINITE);

        // And a period short enough to round to nothing still waits, since a
        // timeout of zero is a wait that does not wait.
        let brisk = Endpoints::new(48_000, 32);
        assert_eq!(brisk.timeout(), 1);
    }

    /// **One endpoint channel, two strips, a port each.**
    #[test]
    fn a_channel_may_be_bound_more_than_once() {
        let mut ports = Ports::default();

        let first = ports.allocate(api::Direction::Input, 0, 1);
        let second = ports.allocate(api::Direction::Input, 0, 1);

        assert_ne!(first, second, "the second patch took the first one's port");

        // And both name the channel they were bound to, so the block reaches
        // each of them.
        assert_eq!(ports.inputs[first.index()], (0, 1));
        assert_eq!(ports.inputs[second.index()], (0, 1));
    }

    /// **A loopback with nothing behind it must not stop the desk.**
    #[test]
    fn an_input_with_nothing_in_it_would_hold_every_cycle() {
        let duration = 480;

        // What a loopback of an idle device looks like beside a capture endpoint
        // that is delivering normally.
        assert!(!ready_for(
            duration,
            [duration, 0].into_iter(),
            [(0, duration)].into_iter()
        ));

        // And with it left out, which is what `ready` actually asks, the cycle
        // runs on what the other endpoint brought.
        assert!(ready_for(
            duration,
            [duration].into_iter(),
            [(0, duration)].into_iter()
        ));
    }

    /// **A silent packet is a run of zeroes, and the same run either way.**
    #[test]
    fn silence_pushed_straight_on_is_the_silence_it_stands_for() {
        let mut written = Fifo::new(2, 4);
        written.push(&[0.0; 6], 16);

        let mut expanded = Fifo::new(2, 4);
        expanded.push_silence(3, 16);

        assert_eq!(expanded.frames(), written.frames());
        assert_eq!(expanded.samples, written.samples);

        // And it goes on the tail, behind whatever was already waiting.
        let mut fifo = Fifo::new(1, 4);
        fifo.push(&[1.0, 2.0], 16);
        fifo.push_silence(2, 16);

        let mut out = vec![0.0; 4];
        fifo.drain_into(4, &mut out);
        assert_eq!(out, [1.0, 2.0, 0.0, 0.0]);
    }

    /// **A second render endpoint must not pace the mixer.**
    #[test]
    fn a_second_render_endpoint_does_not_pace_the_mixer() {
        let duration = 480;
        let lead = duration * RENDER_LEAD;

        // Where the loop in front of a second render endpoint holds it, which is
        // already too full for the rule below to let another cycle run.
        let held = pacing::target(duration, duration);
        assert!(held + duration > lead);

        assert!(!ready_for(
            duration,
            empty(),
            [(0, duration), (held, duration)].into_iter()
        ));

        // With it left out, which is what `ready` actually asks, the cycle runs
        // on the endpoint the clock came from.
        assert!(ready_for(duration, empty(), [(0, duration)].into_iter()));
    }

    /// **The way out of a second render endpoint is the way in from a capture
    /// one.** At a ratio of one it is the drain it stands beside, sample for
    /// sample; at anything else it consumes at that rate, which is what holds
    /// the FIFO steady against a crystal nothing is pacing the mixer to.
    #[test]
    fn a_render_endpoint_that_is_not_the_clock_is_resampled_out() {
        let frames = (0..12)
            .map(|n| match n % 2 {
                0 => n as f32 + 1.0,
                _ => -(n as f32 + 1.0),
            })
            .collect::<Vec<_>>();

        let mut plain = Fifo::new(2, 4);
        plain.push(&frames, 64);
        let mut flat = vec![0.0; 8];
        plain.drain_into(4, &mut flat);

        let mut steady = Fifo::new(2, 4);
        steady.push(&frames, 64);
        let mut out = vec![0.0; 8];
        steady.drain_resampled(4, 1.0, &mut out);

        assert_eq!(out, flat, "a steady stream did not pass through untouched");

        // One frame is held back as the interpolator's left-hand tap, which is
        // what lets the next block start where this one left off.
        assert_eq!(steady.frames(), plain.frames() + 1);

        // And reading faster consumes faster, which is the whole mechanism.
        let mut fast = Fifo::new(2, 4);
        fast.push(&frames, 64);
        let mut out = vec![0.0; 8];
        fast.drain_resampled(4, 1.5, &mut out);

        assert!(
            fast.frames() < steady.frames(),
            "reading at 1.5 left {} frames, reading at 1.0 left {}",
            fast.frames(),
            steady.frames()
        );
    }

    /// **Buffering carried across a repatch has to fit what it is carried onto.**
    #[test]
    fn buffering_is_only_carried_onto_an_endpoint_it_fits() {
        let stereo = Fifo::new(2, 4);

        assert!(fits(&stereo, 2));
        assert!(!fits(&stereo, 1), "a stereo FIFO is not a mono one");
        assert!(!fits(&stereo, 6), "nor a surround one");
    }

    /// A read needs the frame the interpolator holds, and the gate has to know it:
    /// a read of a block reaches a block and one, so the count alone starves a FIFO
    /// holding exactly a block.
    #[test]
    fn a_read_needs_the_frame_the_interpolator_holds() {
        let duration = 4;
        let mut fifo = Fifo::new(1, duration);
        let mut blocks = vec![vec![0.0; duration]];

        // Fresh, nothing is held, so the count is the answer.
        fifo.push(&[1.0, 2.0, 3.0, 4.0], 16);
        assert_eq!(fifo.available_at(1.0), 4);
        assert_eq!(fifo.take_resampled(duration, 1.0, &mut blocks), 0);

        // One frame is kept as the left-hand tap and is not available again.
        assert_eq!(fifo.frames(), 1);
        assert_eq!(fifo.available_at(1.0), 0);

        // Three more is a count of four and a block short by one: the read
        // that the count alone would have allowed is the one that starves.
        fifo.push(&[5.0, 6.0, 7.0], 16);
        assert_eq!(fifo.frames(), duration);
        assert_eq!(fifo.available_at(1.0), 3);

        // With the fourth it is a whole block, and reading it invents nothing.
        fifo.push(&[8.0], 16);
        assert_eq!(fifo.available_at(1.0), 4);
        assert_eq!(fifo.take_resampled(duration, 1.0, &mut blocks), 0);
        assert_eq!(blocks[0], [5.0, 6.0, 7.0, 8.0]);

        // And a faster read reaches further, so fewer are available at it.
        fifo.push(&[9.0, 10.0, 11.0, 12.0], 16);
        assert!(fifo.available_at(1.5) < fifo.available_at(1.0));
    }

    /// **A fresh FIFO starts at the fill the loop is going to hold it at.**
    #[test]
    fn a_fresh_fifo_is_primed_to_its_target() {
        let duration = 480;
        let target = pacing::target(duration, duration);

        let mut fifo = Fifo::new(2, duration);
        fifo.prime(target);
        assert_eq!(fifo.frames(), target);

        // Ready on the rule a cycle starts on before a single packet has
        // arrived, which is the whole of the point.
        assert!(ready_for(duration, [fifo.frames()].into_iter(), empty()));

        // What is in it is silence and not whatever the allocator left.
        let mut blocks = vec![vec![1.0; duration]; 2];
        fifo.take_resampled(duration, 1.0, &mut blocks);
        assert!(blocks.iter().flatten().all(|&sample| sample == 0.0));

        // And the loop starts where the fill is, so it has nothing to correct
        // until a crystal gives it something.
        let mut drift = Drift::new(target);
        assert_eq!(drift.ratio(target), 1.0);
    }

    /// **A repatch must not empty the buffering it did not touch.**
    #[test]
    fn the_buffering_carried_over_is_the_buffering_that_was_running() {
        let mut fifo = Fifo::new(2, 4);
        fifo.push(&[1.0, -1.0, 2.0, -2.0], 16);

        let mut drift = Drift::new(8);

        // A fill above the target pushes the ratio past one, which is the loop
        // having converged somewhere other than where it started.
        let converged = drift.ratio(16);
        assert!(converged > 1.0, "the loop should be correcting");

        assert_eq!(fifo.frames(), 2);
        assert_eq!(drift.ratio, converged);
    }

    /// **The two directions are separate spaces.** `Endpoints` counts inputs and
    /// outputs from zero apiece, so the first capture port and the first render
    /// port are both index zero and are not the same thing at all.
    #[test]
    fn the_two_directions_count_from_zero_apiece() {
        let mut ports = Ports::default();

        let capture = ports.allocate(api::Direction::Input, 0, 0);
        let render = ports.allocate(api::Direction::Output, 0, 0);

        assert_eq!(capture, render);
        assert_eq!(ports.inputs.len(), 1);
        assert_eq!(ports.outputs.len(), 1);
    }

    /// **Two strips into one speaker channel are heard together**, which is what
    /// the device port does on PipeWire when two links land on it. Written rather
    /// than summed, the second publisher of a cycle would replace the first.
    #[test]
    fn publishing_twice_into_one_channel_sums() {
        // As `end_cycle` leaves it: `duration` long and silent.
        let mut block = vec![0.0f32; 4];

        mix_into(&mut block, &[1.0, 1.0, 1.0, 1.0]);
        mix_into(&mut block, &[0.25, 0.25, 0.25, 0.25]);

        assert_eq!(block, [1.25, 1.25, 1.25, 1.25]);

        // A block shorter than the cycle leaves the rest of it as it was, which
        // for the first publisher is the silence it started from.
        let mut short = vec![0.0f32; 4];
        mix_into(&mut short, &[2.0, 2.0]);
        assert_eq!(short, [2.0, 2.0, 0.0, 0.0]);
    }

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

        let mut interleaved = Vec::new();
        interleave(&mut interleaved, 4, &blocks, 2);

        let mut back = Fifo::new(2, 4);
        back.push(&interleaved, 16);

        let mut out = vec![0.0; 8];
        back.drain_into(4, &mut out);
        assert_eq!(out, frames);
    }

    /// **A channel the cycle wrote nothing for is silence, not the frame next to
    /// it.** The gather walks each block with a stride of the channel count, so
    /// a block that is short — or missing altogether — has to leave its own
    /// slots alone rather than shifting everything after it by one.
    #[test]
    fn a_channel_with_nothing_in_it_interleaves_as_silence() {
        let mut out = Vec::new();

        // Two channels, the second of them short.
        interleave(&mut out, 3, &[vec![1.0, 2.0, 3.0], vec![-1.0]], 2);
        assert_eq!(out, [1.0, -1.0, 2.0, 0.0, 3.0, 0.0]);

        // And a FIFO wider than the blocks the cycle filled.
        interleave(&mut out, 2, &[vec![1.0, 2.0]], 2);
        assert_eq!(out, [1.0, 0.0, 2.0, 0.0]);

        // Filled again, so nothing of the last gather is left behind.
        interleave(&mut out, 2, &[vec![7.0, 8.0], vec![9.0, 10.0]], 2);
        assert_eq!(out, [7.0, 9.0, 8.0, 10.0]);
    }

    /// **A ring that has wrapped reads the same as one that has not.**
    #[test]
    fn a_wrapped_ring_reads_the_same_as_a_flat_one() {
        let duration = 8;

        // Left ascending, right descending, so reading one channel where the
        // other was meant is a different answer rather than the same one twice.
        let frames = (0..duration * 2)
            .map(|n| match n % 2 {
                0 => n as f32 + 1.0,
                _ => -(n as f32 + 1.0),
            })
            .collect::<Vec<_>>();

        let mut flat = Fifo::new(2, duration);
        flat.push(&frames, duration * 4);

        let mut wrapped = Fifo::new(2, duration);
        let capacity = wrapped.samples.capacity();

        assert!(
            capacity > frames.len(),
            "the FIFO under test is too small to wrap a block around"
        );

        // Far enough that the block below runs off the end, and an even number so
        // the interleaving stays frame aligned. The length never exceeds one, so
        // nothing here can reallocate and move the head back.
        let advance = (capacity - frames.len() / 2) & !1;

        for _ in 0..advance {
            wrapped.samples.push_back(0.0);
            wrapped.samples.pop_front();
        }

        wrapped.push(&frames, duration * 4);

        assert!(
            !wrapped.samples.as_slices().1.is_empty(),
            "the ring under test did not actually wrap"
        );

        // The interpolator reads four taps around each position, so a ratio that
        // is not one is what actually exercises the far side of the split.
        let mut from_flat = vec![vec![0.0; duration]; 2];
        flat.take_resampled(duration, 1.1, &mut from_flat);

        let mut from_wrapped = vec![vec![0.0; duration]; 2];
        wrapped.take_resampled(duration, 1.1, &mut from_wrapped);

        assert_eq!(
            from_wrapped, from_flat,
            "a wrapped ring resampled differently"
        );
        assert_eq!(wrapped.frames(), flat.frames());

        // And the drain, which is the other reader of the split.
        let mut flat_out = vec![0.0; 4];
        let mut wrapped_out = vec![0.0; 4];

        flat.drain_into(2, &mut flat_out);
        wrapped.drain_into(2, &mut wrapped_out);

        assert_eq!(wrapped_out, flat_out, "a wrapped ring drained differently");
    }

    /// **The tap reads across the split, and holds at the end rather than past
    /// it.**
    #[test]
    fn a_tap_reads_either_half_and_holds_at_the_end() {
        // Three stereo frames, split after the first: what a ring holding
        // (1,-1) (2,-2) (3,-3) looks like once it has wrapped.
        let front = [1.0f32, -1.0];
        let back = [2.0f32, -2.0, 3.0, -3.0];
        let last = 2;

        // The first frame is in the front run, the rest in the back one.
        assert_eq!(tap(&front, &back, 2, last, 0, 0), 1.0);
        assert_eq!(tap(&front, &back, 2, last, 0, 1), -1.0);
        assert_eq!(tap(&front, &back, 2, last, 1, 0), 2.0);
        assert_eq!(tap(&front, &back, 2, last, 2, 1), -3.0);

        // Past the end holds the last frame rather than reading on, on both
        // channels — which is what keeps the tail of a short block flat instead
        // of stepping to silence.
        assert_eq!(tap(&front, &back, 2, last, 3, 0), 3.0);
        assert_eq!(tap(&front, &back, 2, last, 99, 1), -3.0);

        // And an unwrapped ring is the same reading with nothing in the second
        // run, which is the ordinary case.
        let whole = [1.0f32, -1.0, 2.0, -2.0, 3.0, -3.0];

        for frame in 0..4 {
            for channel in 0..2 {
                assert_eq!(
                    tap(&whole, &[], 2, last, frame, channel),
                    tap(&front, &back, 2, last, frame, channel),
                    "frame {frame} channel {channel} read differently once split"
                );
            }
        }
    }

    /// A cycle that asks for more than is held still gets a whole block, and the
    /// shortfall is counted.
    #[test]
    fn a_short_fifo_holds_rather_than_shortens() {
        let mut fifo = Fifo::new(1, 4);
        fifo.push(&[1.0, 2.0], 16);

        let mut blocks = vec![vec![0.0; 4]];
        let starved = fifo.take_resampled(4, 1.0, &mut blocks);

        assert_eq!(blocks[0], [1.0, 2.0, 2.0, 2.0]);
        assert!(starved > 0, "a short read went uncounted");
    }

    /// A reading is what climbed since the last one, and a record survives the set
    /// being rebuilt: the record and its note of what was last reported travel
    /// together, and the difference is taken per endpoint.
    #[test]
    fn a_reading_is_only_what_climbed_since_the_last_one() {
        use super::Trouble;

        let mut trouble = Trouble::default();
        trouble.dropped = 40;
        trouble.missed = 3;
        trouble.had(12);

        let mut reported = Trouble::default();

        // The first reading is everything so far.
        let first = trouble.since(reported);
        assert_eq!(first.dropped, 40);
        assert_eq!(first.missed, 3);
        assert_eq!(first.slack, Some(12));
        reported = trouble;

        // Nothing moved, so there is nothing to say — not the history again.
        assert!(trouble.since(reported).is_quiet());

        // And only the climb is reported once something does move; the slack
        // is a state, so it is carried rather than differenced.
        trouble.dropped += 5;
        trouble.had(4);

        let next = trouble.since(reported);
        assert_eq!(next.dropped, 5);
        assert_eq!(next.missed, 0);
        assert_eq!(next.slack, Some(4));
        assert!(!next.is_quiet());

        // Summing two endpoints adds the counts and keeps the worse slack.
        let mut side = Trouble::default();
        side.add(first);
        side.add(next);
        assert_eq!(side.dropped, 45);
        assert_eq!(side.missed, 3);
        assert_eq!(side.slack, Some(4));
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

    /// **The fill the loop holds to has to sit above the edge a cycle runs at,
    /// and below the bound frames are dropped at.** Under the first, a wake that
    /// came a little short stalls the whole desk; over the second, the guard
    /// throws away what the loop is trying to hold.
    #[test]
    fn the_drift_target_sits_between_the_stall_and_the_bound() {
        for duration in [32, 48, 128, 480, 1024] {
            // Both the matched case and an endpoint delivering in lumps several
            // cycles long, which is what a machine with two devices on it has.
            for packet in [duration, duration * 3, duration / 2] {
                let packet = packet.max(1);
                let target = pacing::target(duration, packet);

                assert!(
                    ready_for(duration, [target].into_iter(), empty()),
                    "a FIFO at its target would not run a cycle at {duration} \
                     with a packet of {packet}"
                );

                assert!(
                    target < pacing::bound(duration, packet),
                    "the target at {duration} with a packet of {packet} is at or \
                     past the bound frames are dropped at"
                );
            }
        }
    }

    /// **Ordinary scheduler jitter must not become a pitch shift.**
    #[test]
    fn ordinary_jitter_does_not_move_the_pitch() {
        let duration = 480;
        let held = pacing::target(duration, duration);
        let mut drift = Drift::new(held);

        // A whole block either side of the target, alternating: what two packets
        // arriving on one wake look like, over and over.
        let mut worst = 0.0f64;

        for cycle in 0..8_000 {
            let fill = match cycle % 2 {
                0 => held + duration,
                _ => held - duration,
            };

            let ratio = drift.ratio(fill);

            // Past the window the average is taken over, so what is left is the
            // jitter rather than the loop finding its feet.
            if cycle > 4_000 {
                worst = worst.max((ratio - 1.0).abs());
            }
        }

        assert!(
            worst < 20e-6,
            "a block of jitter moved the ratio by {} parts per million",
            worst * 1e6
        );
    }

    /// **And it is still a loop.** Filtering the reading must not stop a fill
    /// that is genuinely off target from being corrected — the standing error a
    /// gentle loop leaves is the price, and it is paid in a millisecond of fill
    /// rather than in pitch.
    #[test]
    fn a_fill_that_is_really_off_target_is_still_corrected() {
        let duration = 480;
        let held = pacing::target(duration, duration);

        // The same jitter as above, about a mean a quarter of a block high.
        let bias = duration / 4;
        let mut drift = Drift::new(held);
        let mut ratio = 1.0;

        for cycle in 0..8_000 {
            let fill = match cycle % 2 {
                0 => held + bias + duration,
                _ => held + bias - duration,
            };

            ratio = drift.ratio(fill);
        }

        assert!(ratio > 1.0, "a FIFO above target was not read faster");

        // Proportional, so where it settles says what the standing error is: the
        // mean fill is a quarter of a block high and the ratio answers for it.
        // Within what is left of the jitter after the filter, which is under a
        // hundredth of the correction itself.
        let expect = 1.0 + (bias as f64 / held as f64) * Drift::GAIN;
        assert!(
            (ratio - expect).abs() < 1e-6,
            "the loop settled at {ratio}, not {expect}"
        );

        // Below target it goes the other way, from the same start.
        let mut drift = Drift::new(held);
        let mut ratio = 1.0;

        for _ in 0..8_000 {
            ratio = drift.ratio(held - bias);
        }

        assert!(ratio < 1.0, "a FIFO below target was not read slower");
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

        assert_eq!(fifo.push(&[1.0, 2.0, 3.0, 4.0], 4), 0);
        assert_eq!(fifo.frames(), 4);

        assert_eq!(fifo.push(&[5.0, 6.0], 4), 2, "two frames should have gone");
        assert_eq!(fifo.frames(), 4);

        let mut out = vec![0.0; 4];
        fifo.drain_into(4, &mut out);
        assert_eq!(out, [3.0, 4.0, 5.0, 6.0]);
    }

    /// **A desk with no capture endpoint must still stop running cycles.**
    #[test]
    fn nothing_to_capture_is_not_a_reason_to_run_forever() {
        let duration = 480;
        let lead = duration * RENDER_LEAD;

        // Empty input side, output side holding nothing: a cycle should run.
        assert!(ready_for(duration, empty(), [(0, duration)].into_iter()));

        // Output side as far ahead as it is allowed to get: it should not.
        assert!(!ready_for(
            duration,
            empty(),
            [(lead, duration)].into_iter()
        ));

        // The boundary either side of the last block that fits.
        assert!(ready_for(
            duration,
            empty(),
            [(lead - duration, duration)].into_iter()
        ));
        assert!(!ready_for(
            duration,
            empty(),
            [(lead - duration + 1, duration)].into_iter()
        ));
    }

    /// **A deck smaller than the device it plays through must not throttle the
    /// desk.**
    #[test]
    fn a_deck_under_its_playback_device_still_fills_a_whole_period() {
        let (duration, packet) = (32, 512);

        // Every cycle that fits in one of the device's periods runs before the
        // FIFO is full, which is the whole of what makes the wake answerable.
        for cycle in 0..packet / duration {
            assert!(
                ready_for(duration, empty(), [(cycle * duration, packet)].into_iter()),
                "the desk stopped after {cycle} cycles of {duration}, which is \
                 {} frames of the {packet} the device asked for",
                cycle * duration
            );
        }

        // And what is then waiting covers a whole packet, so `pump_out` hands
        // the device what it asked for rather than a fraction of it.
        assert!(pacing::lead(duration, packet) >= packet);

        // The old rule, stated so the regression cannot come back quietly.
        assert!(
            duration * RENDER_LEAD < packet,
            "a lead of {} would not fill one {packet}-frame period",
            duration * RENDER_LEAD
        );
    }

    /// **How far ahead the mixer may work is not the same question as when
    /// frames are thrown away**, and answering both with [`Fifo::LIMIT`] made
    /// every render endpoint carry the drop bound as latency.
    #[test]
    fn the_mixer_stops_well_short_of_the_bound_frames_are_dropped_at() {
        for duration in [32, 48, 128, 480, 1024] {
            let dropping = duration * Fifo::LIMIT;

            // A render FIFO holding one whole block less than the drop bound is
            // already too far ahead to run another cycle, which is what says the
            // mixer never fills it up to that bound in the first place.
            assert!(
                !ready_for(
                    duration,
                    empty(),
                    [(dropping - duration, duration)].into_iter()
                ),
                "at {duration} the mixer would still work its way up to the drop bound"
            );

            // And it does not stall on an empty one either, which is the other
            // way to get this wrong.
            assert!(ready_for(duration, empty(), [(0, duration)].into_iter()));
        }
    }

    /// **What refuses a buffer has to be what refuses a cycle.**
    #[test]
    fn a_buffer_is_refused_on_the_same_bound_the_cycle_is() {
        for duration in [32, 48, 128, 480, 1024] {
            // Both the matched case and a device asking in lumps several cycles
            // long, since the lead is measured in the packet on both sides of
            // this and the two answers have to move together.
            for packet in [duration, duration * 3] {
                let lead = pacing::lead(duration, packet);

                for held in [0, duration, lead, packet * Fifo::LIMIT] {
                    assert_eq!(
                        has_room(held, duration, packet),
                        ready_for(duration, empty(), [(held, packet)].into_iter()),
                        "at {duration} with a packet of {packet} a FIFO holding \
                         {held} answered two ways"
                    );
                }

                // And the refusal is reachable, which is the whole complaint: the
                // last block that fits is taken and the one after it is not.
                assert!(has_room(lead - duration, duration, packet));
                assert!(!has_room(lead - duration + 1, duration, packet));
            }
        }
    }

    /// An input side that has not been fed a whole block holds the cycle back,
    /// however much room the output side has. The mixer is owed exactly
    /// `duration` frames, and running early would hand it silence it would count
    /// as an xrun.
    #[test]
    fn a_half_filled_input_holds_the_cycle_back() {
        let duration = 480;

        assert!(!ready_for(
            duration,
            [479].into_iter(),
            [(0, duration)].into_iter()
        ));
        assert!(ready_for(
            duration,
            [480].into_iter(),
            [(0, duration)].into_iter()
        ));

        // And every input has to have one, not just some of them.
        assert!(!ready_for(
            duration,
            [480, 12].into_iter(),
            [(0, duration)].into_iter()
        ));
    }

    /// **The whole loop, against whatever hardware is actually here.**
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

        let render = Stream::open(&endpoint, Rate::Engine, None, false)
            .expect("the default render endpoint");
        let rate = render.layout().rate;
        let duration = render.period().expect("a device period") as usize;

        let mut endpoints = Endpoints::new(rate, duration);

        // Taken only if it agrees with the render clock, exactly as the backend
        // does — a capture endpoint at another rate is a different problem.
        let captures = match devices
            .default(Flow::Capture)
            .and_then(|e| Stream::open(&e, Rate::Require(rate), None, false))
        {
            Ok(capture) if capture.layout().rate == rate => {
                endpoints.add_input(String::from("capture"), Carried::opened(capture));
                true
            }
            _ => false,
        };

        endpoints.add_output(String::from("render"), Carried::opened(render), true);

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
            let starved = endpoints.drain_trouble().inputs.starved;

            assert!(
                starved < (cycles * duration) as u64,
                "every frame of every cycle was invented: the capture endpoint delivered nothing"
            );
        }
    }

    /// One cycle's worth of transport traffic with no mixer behind it: read the
    /// inputs, take a buffer for every output port, publish silence into it.
    fn silent_cycle(endpoints: &mut Endpoints, duration: usize) {
        assert!(endpoints.start_cycle().expect("starting the cycle"));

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

    /// **A cycle says how long it took, and that is what carries DSP health.**
    #[test]
    fn a_cycle_reports_how_long_it_took() {
        let mut endpoints = Endpoints::new(48_000, 480);

        assert!(endpoints.start_cycle().expect("starting the cycle"));

        assert!(
            endpoints.end_cycle().expect("ending the cycle").is_some(),
            "a cycle that was opened must report its time"
        );

        // And only for a cycle that was opened, so a stray close reports nothing
        // rather than however long it has been since the last one.
        assert!(endpoints.end_cycle().expect("ending the cycle").is_none());
    }
}
