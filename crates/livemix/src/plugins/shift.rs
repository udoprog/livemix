//! Shifting the pitch of a signal, which two plugins are built on: the pitch
//! shifter, where the shift is the whole plugin and is dialled in cents, and the
//! voice changer, where it is one of the things a preset is made of.

use api::MAX_CHANNELS;

use super::delay_line::{MAX_RATE, memory_for, wrap};

/// The window a pitch shifter aims for. Long enough that a voice keeps its
/// body, short enough that the doubling it makes reads as character rather than
/// as an echo -- and only ever *aimed* for, because what the window is actually
/// set to is the nearest whole number of periods to it. See [`Pitch`].
const WINDOW_MS: f32 = 40.0;

/// How fast the shifter's window glides to a new lock, per sample. The reference
/// uses the same figure; it covers most of a move in about ten milliseconds,
/// which is quick enough to follow a voice and slow enough not to splice.
const WINDOW_GLIDE: f32 = 0.002;

/// How far the pitch search is decimated before it correlates. A period is
/// hundreds of samples where a lag search is quadratic in the range, and no
/// voice has a fundamental anywhere near the eighth of the rate this leaves.
const DECIMATE: usize = 8;

/// Capacity for two 70 Hz periods at the delay line's highest provisioned rate.
/// The search reads only the rate-sized suffix, preserving its 48 kHz cost.
const HISTORY: usize = 1024;

/// The slowest and fastest a voice is looked for.
const MIN_HZ: f32 = 70.0;
const MAX_HZ: f32 = 1000.0;

/// Below this the input is taken as silence and the last period kept, because a
/// window that falls back to a fixed length is the artefact this exists to
/// avoid.
const QUIET: f32 = 1e-4;

/// The peak below which a block is taken as carrying nothing.
///
/// Read off [`QUIET`] rather than off the desk's own [`super::SILENT`]: a
/// history of nothing but samples this size sums to `HISTORY * FLOOR * FLOOR`,
/// which is an order under the energy the search wants before it will look at a
/// window at all. So the block gate can only ever turn away work the energy
/// test was going to turn away anyway -- which is what
/// `the_block_gate_sits_under_every_level_the_search_still_reads` holds it to.
/// Well under anything audible either way, at -80 dBFS.
const FLOOR: f32 = 1e-4;

/// How close to the best correlation a shorter lag has to come before it is
/// taken instead. High enough that only a real period displaces the winner, low
/// enough that the small loss a true fundamental takes against its own octave --
/// which is what the noise in a held note costs it -- does not hide it.
const OCTAVE_MARGIN: f32 = 0.9;

/// The full-rate history the refinement reads, which has to hold the longest
/// period it looks for and the support it correlates over on top.
const FULL: usize = 4096;

/// How many samples each full-rate correlation runs over. Fixed for every lag,
/// because a support that shrank with the lag would tilt the parabola drawn
/// through the answer -- which is the whole point of the refinement.
const SUPPORT: usize = 512;

/// The fewest frames between two searches, about 5 ms at 48 kHz. A period this
/// long or longer searches every block; a shorter one searches every few, so
/// the lock moves no less often than it does at this period.
const SEARCH_EVERY: usize = 256;

/// Keep the existing search span at ordinary rates, and enough periods at the
/// higher rates the delay lines already support. Capacity is fixed off-thread.
fn history_len(rate: f32) -> usize {
    ((rate / MAX_RATE * HISTORY as f32).ceil() as usize).clamp(256, HISTORY)
}

/// Prefer the first near-best peak, not the rising slope leading up to it.
/// Both boundary lags still have neighbours; a flat DC correlation has no peak.
fn shortest_peak(scores: &[f32], min: usize, max: usize) -> Option<usize> {
    let best = scores[min..=max].iter().copied().fold(f32::MIN, f32::max);
    if best < 0.5 {
        return None;
    }
    (min..=max).find(|&lag| {
        let (left, value, right) = (scores[lag - 1], scores[lag], scores[lag + 1]);
        value >= best * OCTAVE_MARGIN
            && value >= left
            && value >= right
            && (value > left || value > right)
    })
}

/// **The dot product of two runs of the same length**, which is what every
/// correlation in the search comes down to once the normalising terms are taken
/// out of the loop.
///
/// **Summed in lanes rather than into one running total**, which is where the
/// time actually goes. A single total is a chain of additions each of which has
/// to wait for the one before it, and that wait -- not the multiplying -- is
/// what the correlation spent itself on: the three totals it used to keep ran
/// alongside each other for free, which is why dropping two of them bought
/// nothing on its own. Independent lanes are what let the processor use its
/// width, and are worth around two and a half times the whole search.
///
/// The lanes add in a different order than one total would. Nothing here reads
/// the sum for its own sake -- it is divided by a normaliser and compared
/// against its neighbours -- and the shift-accuracy tests are what hold that to
/// a real answer.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    const LANES: usize = 8;

    debug_assert_eq!(a.len(), b.len(), "a correlation reads two equal runs");

    let mut lanes = [0.0f32; LANES];
    let (left, left_rest) = a.as_chunks::<LANES>();
    let (right, right_rest) = b.as_chunks::<LANES>();

    for (a, b) in left.iter().zip(right) {
        for ((lane, a), b) in lanes.iter_mut().zip(a).zip(b) {
            *lane += a * b;
        }
    }

    let mut sum = lanes.iter().sum::<f32>();

    for (a, b) in left_rest.iter().zip(right_rest) {
        sum += a * b;
    }

    sum
}

/// Whether this processor has AVX2 and FMA, detected once for the process.
fn fast_dot() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        static FAST: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
            std::arch::is_x86_feature_detected!("avx2")
                && std::arch::is_x86_feature_detected!("fma")
        });

        *FAST
    }

    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// [`dot`], through the AVX2 and FMA kernel where `fast` says the processor
/// has them. `fast` is read once per search from [`fast_dot`]. The fused
/// multiply-adds round once where [`dot`] rounds twice, so the two agree to
/// float tolerance rather than bit for bit.
#[inline]
fn dot_with(fast: bool, a: &[f32], b: &[f32]) -> f32 {
    #[cfg(target_arch = "x86_64")]
    if fast {
        // SAFETY: `fast` is only true when `fast_dot` detected avx2 and fma.
        return unsafe { x86_dot::dot_avx2_fma(a, b) };
    }

    let _ = fast;
    dot(a, b)
}

#[cfg(target_arch = "x86_64")]
mod x86_dot {
    use core::arch::x86_64 as simd;

    /// Four eight-lane accumulators, so four independent fused chains overlap
    /// where one would wait on its own latency.
    ///
    /// # Safety
    ///
    /// The processor must support avx2 and fma.
    #[target_feature(enable = "avx2,fma")]
    pub(super) unsafe fn dot_avx2_fma(a: &[f32], b: &[f32]) -> f32 {
        debug_assert_eq!(a.len(), b.len(), "a correlation reads two equal runs");

        let (left, left_rest) = a.as_chunks::<32>();
        let (right, right_rest) = b.as_chunks::<32>();

        let mut lanes = [simd::_mm256_setzero_ps(); 4];

        for (a, b) in left.iter().zip(right) {
            for (lane, at) in lanes.iter_mut().zip((0..32).step_by(8)) {
                // SAFETY: `a` and `b` are `[f32; 32]`, so the eight floats from
                // `at`, which is at most 24, are in bounds; `loadu` needs no
                // alignment.
                let (x, y) = unsafe {
                    (
                        simd::_mm256_loadu_ps(a.as_ptr().add(at)),
                        simd::_mm256_loadu_ps(b.as_ptr().add(at)),
                    )
                };
                *lane = simd::_mm256_fmadd_ps(x, y, *lane);
            }
        }

        let [l0, l1, l2, l3] = lanes;
        let sum = simd::_mm256_add_ps(simd::_mm256_add_ps(l0, l1), simd::_mm256_add_ps(l2, l3));
        let mut floats = [0.0f32; 8];
        // SAFETY: `floats` holds eight floats; `storeu` needs no alignment.
        unsafe { simd::_mm256_storeu_ps(floats.as_mut_ptr(), sum) };

        floats.iter().sum::<f32>() + super::dot(left_rest, right_rest)
    }
}

/// **Whether a block has anything in it for the search to read.**
///
/// The search has its own silence test in [`QUIET`], but that one reads the
/// *history*, which holds tens of milliseconds and so stays above the floor for
/// a good many blocks after a strip has stopped. Every one of those blocks pays
/// the coarse correlation to be told what the block before it was told. This
/// asks the block instead, so a strip that has stopped stops paying at once.
///
/// The threshold is [`FLOOR`], which is set from [`QUIET`] so that a block
/// failing this could not have moved the lock however long it went on for. It
/// short-circuits, so a block that is playing pays one comparison.
pub(crate) fn sounding(block: &[f32]) -> bool {
    block.iter().any(|sample| sample.abs() > FLOOR)
}

/// **The period the shifter locks its window to.**
///
/// A two-tap shifter crossfades between reads half a window apart, and those two
/// reads only line up where the window is a whole number of periods of what is
/// going through it. Anywhere else they comb, and the comb sweeps -- which is
/// heard as the shift being dirty rather than as a filter. Measured on a 234 Hz
/// tone shifted by 1.6: a fixed 40 ms window buries the answer under five times
/// its own energy in sidebands, and a window of whole periods leaves none at
/// all.
///
/// **It does not need to find the fundamental**, only *a* period: twice the
/// period is still a whole number of them, so the octave errors autocorrelation
/// is prone to cost nothing here. What it does need is to be right to about half
/// a percent, which is what the parabola through the peak buys.
struct Pitch {
    history: [f32; HISTORY],
    write: usize,
    full: [f32; FULL],
    full_write: usize,
    low: f32,
    countdown: usize,
    /// The period in samples at the full rate, or zero until one is found.
    period: f32,
    /// Scratch the search writes before it reads, held here so a search pays
    /// for the prefix it uses rather than for zeroing all of it.
    window: [f32; HISTORY],
    squares: [f64; HISTORY + 1],
    scores: [f32; HISTORY],
}

impl Pitch {
    fn new() -> Self {
        Self {
            history: [0.0; HISTORY],
            write: 0,
            full: [0.0; FULL],
            full_write: 0,
            low: 0.0,
            countdown: 0,
            period: 0.0,
            window: [0.0; HISTORY],
            squares: [0.0; HISTORY + 1],
            scores: [0.0; HISTORY],
        }
    }

    fn clear(&mut self) {
        self.history = [0.0; HISTORY];
        self.write = 0;
        self.full = [0.0; FULL];
        self.full_write = 0;
        self.low = 0.0;
        self.countdown = 0;
        self.period = 0.0;
    }

    /// Take one sample in at the full rate, keeping every `DECIMATE`th under a
    /// one-pole that stands in for the anti-alias filter a decimation wants.
    #[inline]
    fn feed(&mut self, sample: f32) {
        self.full[self.full_write] = sample;
        self.full_write = (self.full_write + 1) % FULL;

        self.low += (sample - self.low) * 0.35;

        if self.countdown > 0 {
            self.countdown -= 1;
            return;
        }

        self.countdown = DECIMATE - 1;
        self.history[self.write] = self.low;
        self.write = (self.write + 1) % HISTORY;
    }

    /// Search the history for the period, and keep it where nothing is found.
    /// Run once a block rather than once a sample: a voice does not change pitch
    /// within a buffer, and the search is the expensive part of this plugin.
    fn search(&mut self, rate: f32) {
        if !rate.is_finite() || rate <= 0.0 {
            return;
        }

        // Oldest first, so that a lag is a plain offset.
        let len = history_len(rate);
        let window = &mut self.window[..len];

        for (index, slot) in window.iter_mut().enumerate() {
            *slot = self.history[(self.write + HISTORY - len + index) % HISTORY];
        }

        // Squares summed from the oldest sample on, so the energy of any run of
        // the window is one subtraction. Both terms that normalise a lag are
        // runs, which is what leaves the correlation below with one multiply per
        // sample where it had three. Carried at double width because `there` is
        // a difference of two sums, and a lag whose half of the window has
        // almost nothing in it divides by it.
        let squares = &mut self.squares[..=len];
        squares[0] = 0.0;

        for (index, sample) in window.iter().enumerate() {
            squares[index + 1] = squares[index] + (sample * sample) as f64;
        }

        let (window, squares) = (&*window, &*squares);

        if (squares[len] as f32) < QUIET {
            return;
        }

        let decimated = rate / DECIMATE as f32;
        let min_lag = ((decimated / MAX_HZ).ceil() as usize).max(2);

        // Rounded *up*, so that the slowest pitch the range names is inside it.
        // A lag floored here is shorter than the period at `MIN_HZ`, which put
        // the bottom of the range a few percent sharp of what was playing.
        let max_lag = ((decimated / MIN_HZ).ceil() as usize).min(len / 2 - 2);

        if min_lag >= max_lag {
            return;
        }

        let fast = fast_dot();

        let correlate = |lag: usize| -> f32 {
            // The oldest `len - lag` samples against the newest, each read off
            // the running sum rather than walked a second time.
            let here = squares[len - lag];
            let there = squares[len] - squares[lag];
            let norm = (here * there).sqrt() as f32;

            if norm <= 0.0 {
                return 0.0;
            }

            dot_with(fast, &window[..len - lag], &window[lag..]) / norm
        };

        // Only the lags written here are read, one either side of the range.
        let scores = &mut self.scores;
        #[allow(clippy::needless_range_loop)] // indexes several buffers in step
        for lag in min_lag - 1..=max_lag + 1 {
            scores[lag] = correlate(lag);
        }

        if let Some(best) = shortest_peak(scores, min_lag, max_lag) {
            self.refine(best * DECIMATE, fast);
        }
    }

    /// **Turn a coarse lag into one worth locking a window to.** The decimated
    /// search says roughly where the period is; a whole-lag answer there is
    /// eight samples wide, which on a voice is several percent and well past
    /// what the window can absorb. So the neighbourhood is walked again at the
    /// full rate, over a support that does not change with the lag, and a
    /// parabola drawn through the best three.
    fn refine(&mut self, coarse: usize, fast: bool) {
        let base = FULL - SUPPORT;

        // **Wider than one decimated step**, because the coarse search is not
        // reliably within one of the answer: at the slow end of the range its
        // history holds barely two periods, and the peak it picks can sit two or
        // three steps short. A refinement that could not reach past one step
        // left the bottom of the range a few percent sharp -- which the window
        // does not care about and a shift asked for in hertz does.
        const REACH: usize = DECIMATE * 3;

        let low = coarse.saturating_sub(REACH).max(1);
        let high = (coarse + REACH).min(base - 1);

        if low >= high {
            return;
        }

        // A lag either side of the swept range, so the parabola is drawn
        // through scores this already holds rather than through three more
        // correlations. Both stay in range: `low` is at least one, and `high`
        // stops one short of the longest lag the history can carry.
        let (first, last) = (low - 1, high + 1);
        let reach = last - first;

        // Oldest first, so a lag is a plain offset back from the write head
        // rather than a wrap to reason about twice. Both runs are copied out
        // flat once, because the correlation reads them in lanes and a read
        // that wraps mid-lane cannot be.
        let head = self.full_write + base;

        let mut recent = [0.0f32; SUPPORT];

        for (index, slot) in recent.iter_mut().enumerate() {
            *slot = self.full[(head + index) % FULL];
        }

        // Everything the sweep reaches back into, which is the support again
        // plus the one sample per lag that the range moves it by.
        let mut behind = [0.0f32; SUPPORT + 2 * REACH + 2];
        let behind = &mut behind[..SUPPORT + reach];

        for (index, slot) in behind.iter_mut().enumerate() {
            *slot = self.full[(head + FULL - last + index) % FULL];
        }

        let square = |sample: f32| (sample * sample) as f64;

        // The support does not move with the lag, so it normalises every lag by
        // the same figure and is summed once for all of them. It scales every
        // score alike, which is why the parabola through them is untouched by
        // where it is summed.
        let here: f64 = recent.iter().copied().map(square).sum();

        // What a lag reads *does* move, by exactly one sample per lag, so each
        // step is the sample it takes on less the one it drops.
        let mut there: f64 = behind[reach..].iter().copied().map(square).sum();

        let mut scores = [0.0f32; 2 * REACH + 3];

        for lag in first..=last {
            // A lag counts back from the newest sample, so the further back it
            // reaches the earlier its run starts in `behind`.
            let offset = last - lag;

            if lag > 0 {
                let norm = (here * there).sqrt() as f32;

                if norm > 0.0 {
                    scores[lag - first] =
                        dot_with(fast, &recent, &behind[offset..offset + SUPPORT]) / norm;
                }
            }

            if offset > 0 {
                there += square(behind[offset - 1]) - square(behind[offset + SUPPORT - 1]);
            }
        }

        let mut best = low;
        let mut best_score = f32::MIN;

        for lag in low..=high {
            let score = scores[lag - first];

            if score > best_score {
                best_score = score;
                best = lag;
            }
        }

        if best <= 1 || best + 1 > base {
            return;
        }

        let (before, after) = (scores[best - 1 - first], scores[best + 1 - first]);
        let divisor = before - 2.0 * best_score + after;

        let offset = if divisor.abs() > 1e-9 {
            (0.5 * (before - after) / divisor).clamp(-0.5, 0.5)
        } else {
            0.0
        };

        self.period = best as f32 + offset;
    }
}

/// **A pitch shifter, as a delay line read at a phase that moves.** Two taps a
/// half-window apart, each under a triangle envelope, so that the read wrapping
/// past the write is crossfaded rather than heard. The artefacts are the
/// well-known ones for this construction and are part of the character.
pub(crate) struct Shifter {
    pub(super) buffer: Vec<f32>,
    write: usize,
    phase: f32,
    /// The window in use, which glides toward what the lock asks for rather
    /// than stepping to it: a window that jumped would splice the two reads.
    window: f32,
}

impl Shifter {
    fn new() -> Self {
        Self {
            buffer: vec![0.0; memory_for(WINDOW_MS) * 2],
            write: 0,
            phase: 0.0,
            window: 0.0,
        }
    }

    fn clear(&mut self) {
        self.hush();
        self.write = 0;
        self.phase = 0.0;
        self.window = 0.0;
    }

    /// Zero the line while preserving the write head, phase and window.
    fn hush(&mut self) {
        self.buffer.fill(0.0);
    }

    /// **Take one sample into the line without reading it**, which is what a
    /// plugin whose other path is being heard owes the shifter.
    ///
    /// The line holds the signal that arrived, not anything a path made of it,
    /// so what is in it is the same whichever path is running and there is
    /// never a reason to throw it away. A line left to go stale instead --
    /// written only while the shifter was heard -- is read as a splice when the
    /// shifter is taken up again, and one cleared to make room is read as
    /// silence until the write head laps the second tap, which is half a window
    /// later and long after any crossfade covering the change has finished.
    fn hold(&mut self, input: f32) {
        let len = self.buffer.len();

        if len == 0 {
            return;
        }

        if let Some(slot) = self.buffer.get_mut(self.write) {
            *slot = input;
        }

        self.write = wrap(self.write + 1, len);
    }

    /// One sample in, one out, at `ratio` times the pitch. `wanted` is the
    /// window the lock asks for, in samples; it never exceeds half the buffer,
    /// which is what keeps the read behind the write.
    fn process(&mut self, input: f32, ratio: f32, wanted: f32) -> f32 {
        let len = self.buffer.len();

        if len == 0 || wanted < 1.0 {
            self.hold(input);
            return input;
        }

        if self.window <= 0.0 {
            self.window = wanted;
        } else {
            self.window += (wanted - self.window) * WINDOW_GLIDE;
        }

        let window = self.window;

        if let Some(slot) = self.buffer.get_mut(self.write) {
            *slot = input;
        }

        self.phase += 1.0 - ratio;

        if self.phase >= window {
            self.phase -= window;
        }

        if self.phase < 0.0 {
            self.phase += window;
        }

        let first = self.phase;
        let mut second = self.phase + window * 0.5;

        if second >= window {
            second -= window;
        }

        let out = self.read(first) * envelope(first, window)
            + self.read(second) * envelope(second, window);

        self.write = wrap(self.write + 1, len);
        out
    }

    /// The sample `delay` behind the write head, interpolated between the two
    /// it falls between.
    fn read(&self, delay: f32) -> f32 {
        let len = self.buffer.len();

        if len == 0 {
            return 0.0;
        }

        let mut at = self.write as f32 - delay;
        let span = len as f32;

        while at < 0.0 {
            at += span;
        }

        while at >= span {
            at -= span;
        }

        let index = at.floor() as usize;
        let fraction = at - index as f32;

        let first = self.buffer.get(index).copied().unwrap_or(0.0);
        let second = self
            .buffer
            .get(wrap(index + 1, len))
            .copied()
            .unwrap_or(0.0);

        first + fraction * (second - first)
    }
}

/// The triangle one tap fades under, so that two taps a half-window apart sum
/// to unity wherever they are read.
#[inline]
fn envelope(phase: f32, window: f32) -> f32 {
    let half = window * 0.5;

    if half <= 0.0 {
        return 0.0;
    }

    if phase < half {
        phase / half
    } else {
        1.0 - (phase - half) / half
    }
}

/// **A pitch shifter across the channels of one signal.** One period for the
/// whole of it -- what is going through is one voice, and the side it arrives on
/// does not change its pitch -- and one delay line per channel, since two
/// channels cannot share a read head.
pub(crate) struct Shift {
    pitch: Pitch,
    pub(super) channels: [Shifter; MAX_CHANNELS],
    /// How many frames the input has been under [`sounding`] for, saturating.
    /// What the lines are kept current by; see [`Shift::holding`].
    quiet_for: usize,
    /// Whether the lines have been zeroed for the quiet stretch they are in, so
    /// that stopping costs one pass over them rather than one a block.
    hushed: bool,
    /// Frames since the last search, saturating, counting blocks that did not
    /// ask for one. Starts due, so the first block that asks searches.
    unsearched: usize,
}

impl Default for Shift {
    fn default() -> Self {
        Self {
            pitch: Pitch::new(),
            channels: std::array::from_fn(|_| Shifter::new()),
            quiet_for: 0,
            hushed: false,
            unsearched: SEARCH_EVERY,
        }
    }
}

impl Shift {
    /// Forget the history and the delay lines, which is what a plugin handed a
    /// different signal wants. A plugin that only took up a different path over
    /// the same signal wants neither: see [`Shift::hold`].
    pub(crate) fn clear(&mut self) {
        self.pitch.clear();
        self.quiet_for = 0;
        self.hushed = false;
        self.unsearched = SEARCH_EVERY;

        for channel in &mut self.channels {
            channel.clear();
        }
    }

    /// Keep unselected delay lines fed until their readable history has drained,
    /// then zero them once and stop writing. Unlike a feedback loop, these lines
    /// retain only input samples, so the wait is the maximum read delay.
    ///
    /// Use the quiet duration at the start of the block: a block can exceed the
    /// entire delay, and clearing at its end time would erase audio that the
    /// same block still needs to render if it switches to the shifter.
    pub(crate) fn holding(&mut self, sounding: bool, frames: usize, rate: f32) -> bool {
        if sounding {
            self.quiet_for = 0;
            self.hushed = false;
            return true;
        }

        let was = self.quiet_for;
        self.quiet_for = was.saturating_add(frames);

        if was <= self.tail(rate) {
            return true;
        }

        if !self.hushed {
            for channel in &mut self.channels {
                channel.hush();
            }

            self.hushed = true;
        }

        false
    }

    /// Take one sample of the signal whose pitch is being searched for, which is
    /// its first channel.
    #[inline]
    pub(crate) fn feed(&mut self, sample: f32) {
        self.pitch.feed(sample);
    }

    /// **Look for the period**, at most once every [`SEARCH_EVERY`] frames.
    /// Called once a block, before its `frames` are walked: this is the
    /// expensive part, and a signal does not change pitch inside one buffer. A
    /// plugin whose shifter cannot run this block calls [`Shift::skip`]
    /// instead, and [`Shift::window`] then answers from whatever was last
    /// found.
    #[inline]
    pub(crate) fn search(&mut self, rate: f32, frames: usize) {
        self.unsearched = self.unsearched.saturating_add(frames);

        if self.unsearched < SEARCH_EVERY {
            return;
        }

        self.unsearched = 0;
        self.pitch.search(rate);
    }

    /// Count a block that does not search, so the next one that asks is not
    /// held back by a search long past.
    #[inline]
    pub(crate) fn skip(&mut self, frames: usize) {
        self.unsearched = self.unsearched.saturating_add(frames);
    }

    /// **What is going through, in hertz**, or nothing where nothing periodic
    /// has been found. The same lock the window is taken from, which is why the
    /// search takes the shortest period rather than the best-correlating one:
    /// see `OCTAVE_MARGIN`.
    #[inline]
    pub(crate) fn fundamental(&self, rate: f32) -> Option<f32> {
        if rate <= 0.0 || self.pitch.period < 1.0 {
            return None;
        }

        Some(rate / self.pitch.period)
    }

    /// **The window to lock the two reads to**, in samples.
    ///
    /// **An even number of periods, never an odd one.** The two reads sit half a
    /// window apart, so the half has to be a whole number of periods too or they
    /// land antiphase and cancel. Measured on a 234 Hz tone shifted by 1.6: two,
    /// four, eight and ten periods leave no sidebands at all, where three, five,
    /// nine and eleven bury the answer under between nine and sixty thousand
    /// times its own energy.
    ///
    /// It also makes the octave errors autocorrelation is prone to harmless: an
    /// even count of a period that is really three of them is still even.
    pub(crate) fn window(&self, rate: f32) -> f32 {
        let aim = (rate * (WINDOW_MS / 1000.0)).max(1.0);

        let longest = self
            .channels
            .first()
            .map_or(aim, |c| (c.buffer.len() as f32 * 0.5) - 1.0)
            .max(1.0);

        match self.pitch.period {
            period if period >= 1.0 => {
                let pairs = (aim / (period * 2.0)).round().max(1.0);
                (period * 2.0 * pairs).min(longest)
            }
            _ => aim,
        }
    }

    /// **How long a read can still sit behind the write**, in samples, which is
    /// the widest window [`Shift::window`] can return at this rate: the two taps
    /// are offsets into the window and neither reaches further back than it. The
    /// lock is not known until the search has run, so this answers for the worst
    /// case rather than for the window in use -- the aim, plus the most the
    /// rounding to whole periods can add to it, which is one period of the
    /// slowest voice looked for, and never past what the lines hold.
    pub(crate) fn tail(&self, rate: f32) -> usize {
        if !rate.is_finite() || rate <= 0.0 {
            return 0;
        }

        let widest = rate * (WINDOW_MS / 1000.0) + rate / MIN_HZ;

        let longest = self
            .channels
            .first()
            .map_or(widest, |c| (c.buffer.len() as f32 * 0.5) - 1.0);

        let frames = widest.min(longest);

        if !frames.is_finite() || frames <= 0.0 {
            return 0;
        }

        frames as usize
    }

    /// One sample of one channel, shifted to `ratio` times its pitch.
    #[inline]
    pub(crate) fn process(&mut self, channel: usize, input: f32, ratio: f32, window: f32) -> f32 {
        match self.channels.get_mut(channel) {
            Some(shifter) => shifter.process(input, ratio, window),
            None => input,
        }
    }

    /// **Keep one channel's line current while the shifter is not being heard**,
    /// so that taking it up again reads the signal's own recent history rather
    /// than a hole. See [`Shifter::hold`] for what a hole costs.
    #[inline]
    pub(crate) fn hold(&mut self, channel: usize, input: f32) {
        if let Some(shifter) = self.channels.get_mut(channel) {
            shifter.hold(input);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DECIMATE, FLOOR, FULL, HISTORY, MAX_HZ, MAX_RATE, MIN_HZ, QUIET, SEARCH_EVERY, SUPPORT,
        Shift, dot, dot_with, fast_dot, history_len, shortest_peak, sounding,
    };

    const RATE: f32 = 48_000.0;

    /// Switching to the shifter during its read window must retain the recent
    /// signal. After a longer idle gap it must agree with a continuously fed
    /// line, including when one block exceeds the entire read window.
    #[test]
    fn a_shifter_keeps_recent_audio_across_short_and_long_idle_gaps() {
        for rate in [44_100.0, RATE, 96_000.0, MAX_RATE] {
            let tail = Shift::default().tail(rate);

            for quiet in [0, 64, tail / 2, tail + 512, tail * 2] {
                for block in [128, tail * 2] {
                    let mut gated = Shift::default();
                    let mut reference = Shift::default();
                    let window = gated.window(rate);

                    for at in 0..tail * 2 {
                        let input = (at as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5;
                        gated.hold(0, input);
                        reference.hold(0, input);
                    }

                    let mut remaining = quiet;
                    while remaining > 0 {
                        let frames = remaining.min(block);
                        let holding = gated.holding(false, frames, rate);
                        for _ in 0..frames {
                            if holding {
                                gated.hold(0, 0.0);
                            }
                            reference.hold(0, 0.0);
                        }
                        remaining -= frames;
                    }

                    let mut difference = 0.0f32;
                    let mut heard = 0.0f32;
                    for _ in 0..tail {
                        let actual = gated.process(0, 0.0, 1.6, window);
                        let expected = reference.process(0, 0.0, 1.6, window);
                        difference = difference.max((actual - expected).abs());
                        heard = heard.max(expected.abs());
                    }

                    if quiet <= tail / 2 {
                        assert!(
                            heard > 0.01,
                            "the reference must still contain audible history"
                        );
                    }
                    assert!(
                        difference < 1e-6,
                        "at {rate} Hz after {quiet} quiet frames in {block}-frame blocks, \
                         switching to the shifter differs by {difference} from continuous feeding"
                    );
                }
            }
        }
    }

    /// **The search finds the note, not one of its octaves.** Every whole
    /// multiple of a period correlates about as well as the period, so the
    /// winner used to be whichever noise favoured -- which the window is
    /// indifferent to and a shift asked for in hertz is not. A reading an octave
    /// out here is a shift of twice or half what was asked for.
    ///
    /// The top tested note is 880 Hz rather than `MAX_HZ`, because the decimated
    /// grid does not reach `MAX_HZ` at every rate: the shortest lag the search
    /// may take is `ceil(rate / DECIMATE / MAX_HZ)`, which at 44.1 kHz is 6 and
    /// puts the highest note it can read at 919 Hz. The test below pins that
    /// ceiling so it is a stated limit rather than a surprise.
    #[test]
    fn the_lock_reads_the_note_that_is_playing() {
        for rate in [44_100.0, RATE, 96_000.0, MAX_RATE] {
            for hz in [70.0f32, 110.0, 220.0, 440.0, 700.0, 880.0] {
                for harmonics in [false, true] {
                    let mut shift = Shift::default();
                    for index in 0..(rate as usize / 4) {
                        let at = index as f32 * core::f32::consts::TAU * hz / rate;
                        let upper = if harmonics {
                            (at * 2.0).sin() * 0.5 + (at * 3.0).sin() * 0.3
                        } else {
                            0.0
                        };
                        shift.feed((at.sin() + upper) * 0.3);
                    }
                    shift.search(rate, SEARCH_EVERY);
                    let found = shift.fundamental(rate).expect("a tone has a period");
                    assert!(
                        (found / hz - 1.0).abs() < 0.02,
                        "a {hz} Hz tone (harmonics={harmonics}) at {rate} read as {found} Hz"
                    );
                }
            }
        }
    }

    #[test]
    fn the_search_span_preserves_ordinary_work_and_covers_the_highest_rate() {
        assert_eq!(history_len(44_100.0), 256);
        assert_eq!(history_len(48_000.0), 256);
        assert_eq!(history_len(96_000.0), 512);
        assert_eq!(history_len(MAX_RATE), HISTORY);
        assert_eq!(history_len(MAX_RATE * 2.0), HISTORY);
        let longest = (MAX_RATE / MIN_HZ).ceil() as usize;
        assert!(HISTORY / 2 - 2 >= longest.div_ceil(DECIMATE));
        assert!(FULL > longest + SUPPORT);
    }

    /// **`MAX_HZ` is the range the search looks over, not the range it can read
    /// at every rate.** The decimated grid puts lags on whole samples, so the
    /// top of the range is only reachable where `rate / DECIMATE` divides by a
    /// whole lag at `MAX_HZ`. It does at 48 kHz and its multiples and does not
    /// at 44.1 kHz, where a 1 kHz tone has no lag to sit on and reads an octave
    /// low. Nothing depends on it above 880 Hz today; a shifter that has to
    /// track a note that high at 44.1 kHz needs a coarser `DECIMATE`.
    #[test]
    fn the_grid_reaches_the_top_of_the_range_only_where_the_rate_divides_it() {
        let top = |rate: f32| {
            let decimated = rate / DECIMATE as f32;
            decimated / (decimated / MAX_HZ).ceil()
        };

        for rate in [48_000.0, 96_000.0, MAX_RATE] {
            assert_eq!(top(rate), MAX_HZ, "{rate} should reach the top note");
        }

        assert!(top(44_100.0) < MAX_HZ);
        assert!(top(44_100.0) > 880.0, "the tested top note stays reachable");
    }

    #[test]
    fn the_shortest_near_best_peak_includes_boundaries_and_plateaus() {
        assert_eq!(shortest_peak(&[0.8, 0.95, 0.94, 0.8], 1, 2), Some(1));
        assert_eq!(shortest_peak(&[0.8, 0.94, 0.95, 0.8], 1, 2), Some(2));
        assert_eq!(shortest_peak(&[0.8, 0.95, 0.95, 0.8], 1, 2), Some(1));
        assert_eq!(shortest_peak(&[0.8, 0.95, 0.8, 1.0, 0.8], 1, 3), Some(1));
        assert_eq!(shortest_peak(&[1.0, 0.95, 0.94, 0.8], 1, 2), None);
        assert_eq!(shortest_peak(&[0.8, 0.94, 0.95, 1.0], 1, 2), None);
        assert_eq!(shortest_peak(&[1.0; 4], 1, 2), None);
        assert_eq!(shortest_peak(&[0.1, 0.2, 0.1, 0.0], 1, 2), None);
    }

    /// **The gate never skips a block the search would have read.** It stands
    /// in front of the search's own energy test, so every level that still
    /// moves the lock has to get past it first. The bound above it is stated
    /// first, and the sweep below is what holds the two to it in practice.
    #[test]
    fn the_block_gate_sits_under_every_level_the_search_still_reads() {
        assert!(HISTORY as f32 * FLOOR * FLOOR < QUIET);

        for step in 0..14 {
            let amplitude = 0.5 / (1u32 << step) as f32;
            let mut shift = Shift::default();
            let mut block = [0.0f32; 256];

            for (index, slot) in block.iter_mut().enumerate() {
                *slot = (index as f32 * core::f32::consts::TAU * 220.0 / RATE).sin() * amplitude;
            }

            for index in 0..(RATE as usize / 4) {
                let at = index as f32 * core::f32::consts::TAU * 220.0 / RATE;
                shift.feed(at.sin() * amplitude);
            }

            shift.search(RATE, SEARCH_EVERY);

            if shift.fundamental(RATE).is_some() {
                assert!(
                    sounding(&block),
                    "a {amplitude} tone still locks but reads as silent"
                );
            }
        }
    }

    /// **A block with nothing in it has nothing to say about the period**,
    /// which is what makes skipping the search on one safe: the search already
    /// keeps the lock it has through silence rather than falling back to a
    /// window of its own.
    #[test]
    fn silence_leaves_the_lock_where_the_tone_left_it() {
        let mut shift = Shift::default();

        for index in 0..(RATE as usize / 4) {
            let at = index as f32 * core::f32::consts::TAU * 220.0 / RATE;
            shift.feed(at.sin() * 0.3);
        }

        shift.search(RATE, SEARCH_EVERY);
        let locked = shift.fundamental(RATE).expect("a tone has a period");

        for _ in 0..(RATE as usize / 4) {
            shift.feed(0.0);
        }

        shift.search(RATE, SEARCH_EVERY);

        assert_eq!(shift.fundamental(RATE), Some(locked));
    }

    /// Small periods search every few blocks rather than every one, counting
    /// blocks that skipped the search toward the next.
    #[test]
    fn small_periods_search_once_every_search_every_frames() {
        let feed = |shift: &mut Shift, hz: f32| {
            for index in 0..(RATE as usize / 4) {
                let at = index as f32 * core::f32::consts::TAU * hz / RATE;
                shift.feed(at.sin() * 0.3);
            }
        };
        let reads = |shift: &Shift, hz: f32| {
            let found = shift.fundamental(RATE).expect("a tone has a period");
            (found / hz - 1.0).abs() < 0.02
        };

        let block = 64;
        let mut shift = Shift::default();
        feed(&mut shift, 220.0);
        shift.search(RATE, block);
        assert!(reads(&shift, 220.0), "the first block that asks searches");

        feed(&mut shift, 440.0);
        for _ in 1..SEARCH_EVERY / block {
            shift.search(RATE, block);
            assert!(reads(&shift, 220.0), "searched before it was due");
        }
        shift.search(RATE, block);
        assert!(reads(&shift, 440.0), "did not search once due");

        feed(&mut shift, 220.0);
        shift.skip(SEARCH_EVERY - block);
        shift.search(RATE, block);
        assert!(reads(&shift, 220.0), "skipped blocks did not count");

        feed(&mut shift, 440.0);
        shift.search(RATE, SEARCH_EVERY);
        assert!(reads(&shift, 440.0), "a long period searches every block");
    }

    /// The AVX2 and FMA dot product agrees with the baseline one to float
    /// tolerance at every length the search reads, including the tails that
    /// do not fill a whole chunk. Only runs where the processor has them.
    #[test]
    fn the_fast_dot_agrees_with_the_baseline() {
        if !fast_dot() {
            return;
        }

        let mut state = 0x2545_f491u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as f32 / u32::MAX as f32 - 0.5
        };

        let a: Vec<f32> = (0..FULL).map(|_| next()).collect();
        let b: Vec<f32> = (0..FULL).map(|_| next()).collect();

        for len in (0..=40).chain([127, 128, 255, 256, 511, SUPPORT, 1000, FULL]) {
            let (a, b) = (&a[..len], &b[..len]);
            let scale: f32 = a.iter().zip(b).map(|(a, b)| (a * b).abs()).sum();
            let difference = (dot_with(true, a, b) - dot(a, b)).abs();

            assert!(
                difference <= scale * 1e-5 + 1e-7,
                "at {len} the paths differ by {difference} of {scale}"
            );
            assert_eq!(dot_with(false, a, b), dot(a, b));
        }
    }

    /// Silence has no note in it, and nothing is what that reads as.
    #[test]
    fn silence_has_no_note_in_it() {
        let shift = Shift::default();
        assert_eq!(shift.fundamental(RATE), None);
        assert_eq!(shift.fundamental(0.0), None);
    }
}
