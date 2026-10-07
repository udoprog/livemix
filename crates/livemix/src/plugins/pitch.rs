//! A pitch shifter, asked three ways.
//!
//! `12-TET` and `Hertz` are one operation and two questions: every partial is
//! multiplied by one ratio, so what goes in comes back out a musical distance
//! away, and the distance is spelled either as an interval or as a number of
//! hertz against whatever is playing. `Frequency` is a different operation --
//! the hertz are *added* to every partial rather than multiplied through, so the
//! partials no longer stand in whole ratios to one another and a voice stops
//! being a voice and starts being a bell. See
//! [`dsp::descriptor::pitch::MODES`].

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::pitch as param;

use super::shift::{Shift, sounding};
use super::{
    Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, lerp, setting, setting_i64, swap_step,
};

/// Everything decoded from the shifter's parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Config {
    mode: usize,
    notes: i64,
    cents: f32,
    shift: f32,
    mix: f32,
    gain: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: param::TWELVE_TET,
            notes: 0,
            cents: 0.0,
            shift: 0.0,
            mix: 1.0,
            gain: 1.0,
        }
    }
}

/// **What the wet path is doing about a mode that changed.** The delay line and
/// the all-pass pair are unrelated signal paths, so crossing between them is a
/// dip rather than a splice: the wet output falls to silence, the paths are
/// cleared and the new mode adopted, and it rises again. The same arrangement
/// the voice changer uses for the same reason.
///
/// Moving between two modes on the *same* path -- `12-TET` and `Hertz`, which
/// are one question asked two ways -- is not a swap at all. Only the ratio the
/// delay line is handed changes, and that is the thing it is built to be handed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Swap {
    Settled,
    Falling(usize),
    Rising,
}

pub(crate) struct Pitch {
    config: Config,
    /// The mode actually being processed, which lags [`Config::mode`] by the
    /// fall of a swap.
    playing: usize,
    swap: Swap,
    fade: f32,
    shift: Shift,
    frequency: [Shifter; MAX_CHANNELS],
    /// The quadrature oscillator a frequency shift is mixed against, shared by
    /// the channels so a stereo signal moves together.
    phase: f32,
    applied_dry: f32,
    applied_wet: f32,
    tail: usize,
}

impl Default for Pitch {
    fn default() -> Self {
        let config = Config::default();

        Self {
            config,
            playing: config.mode,
            swap: Swap::Settled,
            fade: 1.0,
            shift: Shift::default(),
            frequency: std::array::from_fn(|_| Shifter::default()),
            phase: 0.0,
            applied_dry: 0.0,
            applied_wet: 0.0,
            tail: 0,
        }
    }
}

impl Pitch {
    /// **Follow the latest request, mid-dip or not.** A reconfiguration during
    /// either half of a swap is not queued behind it: what is actually audible
    /// right now is [`Pitch::playing`], and the only question is whether the
    /// latest request is on that path.
    ///
    /// **Same path as what's audible**: nothing to cross between, so it is
    /// taken up directly, and a dip already under way toward somewhere else
    /// recovers along however far it got rather than finishing a trip that is
    /// no longer wanted.
    ///
    /// **A different path**: falling toward it is enough, and is where a swap
    /// already headed away from `playing` already is, so only a request for
    /// some other destination redirects it - including back toward `playing`
    /// itself, which is a fall reversed into a rise from wherever the fade
    /// stands rather than a fall run out and refilled, since nothing was ever
    /// actually left.
    fn follow_config(&mut self) {
        let mode = self.config.mode;

        if mode == self.playing {
            if matches!(self.swap, Swap::Falling(target) if target != mode) {
                self.swap = Swap::Rising;
            }

            return;
        }

        if param::is_harmonic(mode) == param::is_harmonic(self.playing) {
            self.playing = mode;

            if matches!(self.swap, Swap::Falling(_)) {
                self.swap = Swap::Rising;
            }

            return;
        }

        match self.swap {
            Swap::Settled | Swap::Rising => self.swap = Swap::Falling(mode),
            Swap::Falling(target) if target != mode => self.swap = Swap::Falling(mode),
            Swap::Falling(_) => {}
        }
    }
}

impl Plugin for Pitch {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Pitch, settings, index);
        let get_i64 = |index| setting_i64(PluginKind::Pitch, settings, index);

        let mode = get_i64(param::MODE).clamp(0, param::MODES.len() as i64 - 1) as usize;

        self.config = Config {
            mode,
            notes: get_i64(param::NOTES),
            cents: get(param::CENTS),
            shift: get(param::SHIFT),
            mix: (get(param::MIX) * 0.01).clamp(0.0, 1.0),
            gain: dsp::from_db(get(param::OUTPUT_GAIN)),
        };

        self.follow_config();

        // Only the harmonic modes read the delay line; a frequency shift is a
        // pair of all-pass chains and keeps nothing worth waiting for. Either
        // side of a swap counts, because the fall happens in `process` and the
        // answer here would otherwise be a block behind the path that holds the
        // audio.
        self.tail = if param::is_harmonic(self.config.mode)
            || param::is_harmonic(self.playing)
            || matches!(self.swap, Swap::Falling(mode) if param::is_harmonic(mode))
        {
            self.shift.tail(ctx.rate)
        } else {
            0
        };
    }

    fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        _: &Aux<'_>,
        _: &mut Outs<'_>,
        ctx: &Ctx,
        levels: &mut Levels,
    ) {
        let channels = audio.channels().min(MAX_CHANNELS);
        let frames = ctx.frames;
        let rate = ctx.rate;

        if channels == 0 || frames == 0 || rate <= 0.0 {
            return;
        }

        // The search is the expensive part, so it runs at most once a block, not
        // once a sample, and only where a path that reads it is running or about
        // to be. Which path that is has to be read *per sample*, though: a swap
        // takes up the other one part-way through a block, and a path latched
        // for the whole of it would splice at the boundary.
        let searching = param::is_harmonic(self.playing)
            || param::is_harmonic(self.config.mode)
            || matches!(self.swap, Swap::Falling(mode) if param::is_harmonic(mode));

        // Read once a block; a constant `true` outside a benchmark.
        let warm = super::warm_unselected();

        // The channel the search reads is the one it is fed, which is the
        // first; a block under the noise floor there can only tell it what the
        // last one already did. See [`sounding`].
        let carrying = audio.get(0).is_some_and(sounding);

        if searching && carrying {
            self.shift.search(rate, frames);
        } else {
            self.shift.skip(frames);
        }

        // Also once a block, and asked before `warm` is applied so the count it
        // keeps advances whatever the benchmark switch is set to: a line whose
        // signal has been gone longer than the line is read over holds silence,
        // and there is nothing to keep current in that.
        // The search reads channel zero, but every channel has a delay line.
        let holding_signal =
            carrying || (1..channels).any(|ch| audio.get(ch).is_some_and(sounding));
        let holding = self.shift.holding(holding_signal, frames, rate) && warm;

        let window = self.shift.window(rate);

        // Both harmonic modes resolve to one ratio, and the one asked for in
        // hertz is read against the note the search just found.
        let fundamental = self.shift.fundamental(rate);

        // A pure frequency shift is a single-sideband mix, so the oscillator
        // runs at the shift itself rather than at some multiple of it.
        let step = self.config.shift / rate;
        let swap = swap_step(rate);

        // Both ratios are fixed for the block; which one applies is read per
        // frame, because a swap may change the playing mode part-way through.
        let hertz_ratio = param::ratio_from_hz(self.config.shift, fundamental);
        let notes_ratio = param::ratio_of(self.config.notes, self.config.cents);

        let dry_start = self.applied_dry;
        let dry_end = 1.0 - self.config.mix;
        let wet_start = self.applied_wet;
        let wet_end = self.config.mix * self.config.gain;

        let mut input_peak = 0.0f32;
        let mut output_peak = 0.0f32;

        for frame in 0..frames {
            let position = frame as f32 / frames as f32;
            let dry_gain = lerp(dry_start, dry_end, position);
            let wet_gain = lerp(wet_start, wet_end, position);

            self.phase += step;

            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }

            if self.phase < 0.0 {
                self.phase += 1.0;
            }

            self.follow_config();
            match self.swap {
                Swap::Settled => {}
                Swap::Falling(mode) => {
                    self.fade -= swap;

                    if self.fade <= 0.0 {
                        self.fade = 0.0;
                        self.playing = mode;
                        self.swap = Swap::Rising;
                    }
                }
                Swap::Rising => {
                    self.fade += swap;

                    if self.fade >= 1.0 {
                        self.fade = 1.0;
                        self.swap = Swap::Settled;
                    }
                }
            }

            // Read here rather than above the loop, because the swap above may
            // have taken up the other mode on this very frame.
            let harmonic = param::is_harmonic(self.playing);

            let ratio = match self.playing {
                param::HERTZ => hertz_ratio,
                _ => notes_ratio,
            };

            let (sin, cos) = if harmonic {
                (0.0, 0.0)
            } else {
                let angle = core::f32::consts::TAU * self.phase;
                (angle.sin(), angle.cos())
            };

            for channel in 0..channels {
                let dry = match audio.get(channel).and_then(|block| block.get(frame)) {
                    Some(sample) => *sample,
                    None => continue,
                };

                input_peak = input_peak.max(dry.abs());

                // Fed whichever path is running, so that taking up the interval
                // again does not start on a period that stopped being looked for
                // when the mode last changed.
                if channel == 0 && (warm || harmonic) {
                    self.shift.feed(dry);
                }

                // The Hilbert pair is kept warm on every frame regardless of
                // which path is heard, the same as the line above: taking up
                // a frequency shift again should not start it from silence
                // the dry signal never was.
                let shifted = if warm || !harmonic {
                    self.frequency
                        .get_mut(channel)
                        .map(|hilbert| hilbert.process(dry))
                } else {
                    None
                };

                let wet = if harmonic {
                    self.shift.process(channel, dry, ratio, window)
                } else {
                    if holding {
                        self.shift.hold(channel, dry);
                    }

                    match shifted {
                        // The analytic signal against a complex exponential:
                        // one sideband survives and the other cancels, which is
                        // what makes this a shift rather than a ring modulator.
                        Some((real, imaginary)) => real * cos + imaginary * sin,
                        None => dry,
                    }
                };

                let out = dry * dry_gain + wet * wet_gain * self.fade;

                output_peak = output_peak.max(out.abs());

                if let Some(slot) = audio
                    .get_mut(channel)
                    .and_then(|block| block.get_mut(frame))
                {
                    *slot = out;
                }
            }
        }

        self.applied_dry = dry_end;
        self.applied_wet = wet_end;

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));
    }

    fn reset(&mut self) {
        self.clear_paths();

        self.phase = 0.0;
        self.fade = 1.0;
        self.swap = Swap::Settled;
        self.playing = self.config.mode;
        self.applied_dry = 0.0;
        self.applied_wet = 0.0;
    }

    fn tail(&self) -> usize {
        self.tail
    }
}

impl Pitch {
    /// Forget both signal paths, which is what a mode change and a reset both
    /// want: whichever one is about to run must not start on the other's memory.
    fn clear_paths(&mut self) {
        self.shift.clear();

        for hilbert in &mut self.frequency {
            hilbert.clear();
        }
    }
}

/// **The two all-pass chains a frequency shift is built on.**
///
/// A frequency shift needs the analytic signal: what arrived, and the same thing
/// turned a quarter cycle at *every* frequency. No filter does that on its own.
/// What does it is a pair of all-pass chains whose outputs differ by a quarter
/// cycle across the band -- neither of them is the input, and that does not
/// matter, because only the angle between the two is used. The second chain
/// reads a sample later than the first, which is what the design is drawn
/// against.
///
/// **What the pair is worth is the whole plugin.** Where the angle is not
/// ninety degrees the unwanted sideband survives, and a frequency shifter
/// leaking its mirror image sounds like a ring modulator. These eight numbers
/// were found by search rather than by hand: they hold the angle to within
/// 0.64 degrees from 30 Hz to 18 kHz, which leaves the wrong sideband about
/// 45 dB down. Nothing here can be checked by reading it, so it is measured
/// instead -- see `the_analytic_pair_is_equal_and_square`.
const DELAYED_COEFFS: [f32; 4] = [0.446_135_4, 0.861_020_3, 0.972_697_1, 0.996_879_6];

const TURNED_COEFFS: [f32; 4] = [0.142_848_9, 0.706_956_9, 0.937_495_5, 0.988_686_7];

/// One second-order all-pass, which is what each stage of a chain above is:
/// `(a - z^-2) / (1 - a z^-2)`, so it passes everything and turns the phase.
#[derive(Default, Clone, Copy)]
struct AllPass2 {
    x2: f32,
    x1: f32,
    y2: f32,
    y1: f32,
}

impl AllPass2 {
    #[inline]
    fn process(&mut self, input: f32, coeff: f32) -> f32 {
        let out = coeff * (input + self.y2) - self.x2;

        self.x2 = self.x1;
        self.x1 = input;
        self.y2 = self.y1;
        self.y1 = out;

        out
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

/// One channel's half of a frequency shifter: the two chains, and the sample of
/// delay that puts them in step.
#[derive(Default)]
struct Shifter {
    delayed: [AllPass2; 4],
    turned: [AllPass2; 4],
    previous: f32,
}

impl Shifter {
    /// One sample in, the analytic pair out.
    #[inline]
    fn process(&mut self, input: f32) -> (f32, f32) {
        let mut real = self.previous;

        for (stage, coeff) in self.delayed.iter_mut().zip(DELAYED_COEFFS) {
            real = stage.process(real, coeff);
        }

        let mut imaginary = input;

        for (stage, coeff) in self.turned.iter_mut().zip(TURNED_COEFFS) {
            imaginary = stage.process(imaginary, coeff);
        }

        self.previous = input;
        (real, imaginary)
    }

    fn clear(&mut self) {
        for stage in &mut self.delayed {
            stage.clear();
        }

        for stage in &mut self.turned {
            stage.clear();
        }

        self.previous = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::pitch as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Pitch, Plugin, Shifter, Swap};

    const RATE: f32 = 48_000.0;

    fn settings(overrides: &[(usize, f32)]) -> BTreeMap<ConfigKey, Value> {
        let descriptor = dsp::descriptor(PluginKind::Pitch);
        let mut settings = BTreeMap::new();

        for (index, p) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(over, _)| *over == index)
                .map(|(_, value)| *value)
                .unwrap_or(p.default_f32());

            settings.insert(p.key.parse::<ConfigKey>().unwrap(), p.encode(value));
        }

        settings
    }

    fn control() -> Ctx {
        Ctx {
            rate: RATE,
            frames: 0,
        }
    }

    fn configured(overrides: &[(usize, f32)]) -> Pitch {
        let mut plugin = Pitch::default();
        plugin.reconfigure(&settings(overrides), &control());
        plugin
    }

    fn run(plugin: &mut Pitch, mono: &mut [f32]) {
        run_at(plugin, mono, RATE);
    }

    fn run_at(plugin: &mut Pitch, mono: &mut [f32], rate: f32) {
        let ctx = Ctx {
            rate,
            frames: mono.len(),
        };

        let mut blocks = Blocks::new([mono].into_iter());

        plugin.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &ctx,
            &mut Levels::default(),
        );
    }

    #[test]
    fn a_right_only_signal_keeps_the_unselected_pitch_shifter_fed() {
        let mut plugin = configured(&[(param::MODE, param::FREQUENCY as f32)]);
        let ctx = Ctx {
            rate: RATE,
            frames: 128,
        };

        for at in (0..RATE as usize / 4).step_by(ctx.frames) {
            let mut left = [0.0; 128];
            let mut right = std::array::from_fn::<_, 128, _>(|i| {
                ((at + i) as f32 * core::f32::consts::TAU * 220.0 / RATE).sin() * 0.5
            });
            plugin.process(
                &mut Blocks::new([left.as_mut_slice(), right.as_mut_slice()].into_iter()),
                &Aux::default(),
                &mut Outs::default(),
                &ctx,
                &mut Levels::default(),
            );
        }

        assert!(
            plugin.shift.channels[1]
                .buffer
                .iter()
                .any(|sample| sample.abs() > 0.1)
        );
    }

    /// A tone at `hz`, long enough to slice into blocks. See `voice.rs` for why
    /// it is sliced rather than regenerated per block.
    fn tone(hz: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| (i as f32 * core::f32::consts::TAU * hz / RATE).sin() * 0.5)
            .collect()
    }

    /// The magnitude of one bin of `block`, over a whole number of cycles so
    /// that a partial landing on a bin does not leak into its neighbours.
    fn bin(block: &[f32], k: usize) -> f32 {
        let n = block.len();
        let (mut re, mut im) = (0.0f64, 0.0f64);

        for (index, sample) in block.iter().enumerate() {
            let angle = core::f64::consts::TAU * k as f64 * index as f64 / n as f64;
            re += *sample as f64 * angle.cos();
            im -= *sample as f64 * angle.sin();
        }

        ((re * re + im * im).sqrt() / n as f64) as f32
    }

    /// The bin carrying the most energy, over the range a shift can reach.
    fn peak(block: &[f32]) -> usize {
        (1..600)
            .max_by(|a, b| bin(block, *a).partial_cmp(&bin(block, *b)).unwrap())
            .unwrap()
    }

    const N: usize = 8192;

    /// Settle the plugin on a tone at `hz` and answer the block it produces once
    /// it is running: the first blocks are the delay line filling and the wet
    /// path fading up, which are not the reading.
    fn settled(plugin: &mut Pitch, hz: f32) -> Vec<f32> {
        let source = tone(hz, N * 14);
        let mut blocks = source.chunks(N);

        for chunk in blocks.by_ref().take(12) {
            let mut warm = chunk.to_vec();
            run(plugin, &mut warm);
        }

        let mut block = blocks.next().unwrap().to_vec();
        run(plugin, &mut block);
        block
    }

    /// **An interval is an interval.** Twelve notes is an octave and seven notes
    /// and a couple of cents is a fifth, and the partial has to land on the bin
    /// that says so rather than merely somewhere higher.
    #[test]
    fn an_interval_lands_where_the_notes_say() {
        // Bin 24 at 48 kHz over 8192 samples. An octave up is bin 48 and a
        // fifth up is bin 36, both whole bins, so neither leaks.
        let hz = RATE * 24.0 / N as f32;

        for (notes, cents, expected) in [(12i64, 0.0f32, 48usize), (7, 1.955, 36), (-12, 0.0, 12)] {
            let mut plugin = configured(&[(param::NOTES, notes as f32), (param::CENTS, cents)]);

            let block = settled(&mut plugin, hz);
            let at = peak(&block);

            assert_eq!(
                at, expected,
                "{notes} notes and {cents:+} cents put the tone on bin {at}, not {expected}"
            );
        }
    }

    /// **An interval asked for in hertz is still an interval.** `Hertz` reads
    /// the note that is playing and shifts by the ratio that puts it that many
    /// hertz higher -- so the partial lands where the hertz say, and the
    /// harmonic above it lands on *its* own ratio rather than the same hertz.
    /// That second half is what tells this from `Frequency`.
    #[test]
    fn a_shift_in_hertz_moves_the_note_by_that_many_hertz() {
        let step = RATE / N as f32;

        // Bin 30 and its octave, and a shift of a whole thirty bins -- so the
        // fundamental doubles and the harmonic has to double with it.
        let (low, high) = (30usize, 60usize);

        let source: Vec<f32> = (0..N * 14)
            .map(|i| {
                let at = i as f32 * core::f32::consts::TAU / RATE;
                ((at * low as f32 * step).sin() + (at * high as f32 * step).sin()) * 0.25
            })
            .collect();

        let mut plugin = configured(&[
            (param::MODE, param::HERTZ as f32),
            (param::SHIFT, low as f32 * step),
        ]);

        let mut blocks = source.chunks(N);

        for chunk in blocks.by_ref().take(12) {
            let mut warm = chunk.to_vec();
            run(&mut plugin, &mut warm);
        }

        let mut block = blocks.next().unwrap().to_vec();
        run(&mut plugin, &mut block);

        assert_eq!(peak(&block), low * 2, "the note did not double");

        // The harmonic doubled too, which is the ratio holding: a frequency
        // shift would have put it thirty bins up, at 90.
        assert!(bin(&block, high * 2) > bin(&block, high + low) * 4.0);
    }

    /// **`Hertz` and `12-TET` are one path, so crossing between them is not a
    /// swap.** The delay line goes on running and is handed a ratio arrived at
    /// another way; dipping the wet output for that would be a mute nobody
    /// asked for.
    #[test]
    fn the_two_harmonic_modes_are_taken_up_without_a_dip() {
        let mut plugin = configured(&[(param::NOTES, 5.0)]);

        assert_eq!(plugin.playing, param::TWELVE_TET);

        plugin.reconfigure(
            &settings(&[(param::MODE, param::HERTZ as f32), (param::SHIFT, 20.0)]),
            &control(),
        );

        assert_eq!(plugin.playing, param::HERTZ, "a dip was taken for nothing");
        assert_eq!(plugin.swap, Swap::Settled);
        assert_eq!(plugin.fade, 1.0);

        // Where the path really does change, it dips.
        plugin.reconfigure(
            &settings(&[(param::MODE, param::FREQUENCY as f32)]),
            &control(),
        );

        assert_eq!(plugin.swap, Swap::Falling(param::FREQUENCY));
    }

    /// **A pure frequency shift adds hertz where an interval multiplies them.**
    /// That is the whole difference between the two modes, so it is measured on
    /// the one signal that can tell them apart: two partials an octave apart. An
    /// interval keeps them an octave apart; a frequency shift does not, and the
    /// upper one moves by exactly what the lower one did.
    #[test]
    fn a_frequency_shift_moves_every_partial_by_the_same_hertz() {
        let step = RATE / N as f32;

        // Bins 30 and 60 -- an octave apart, both whole bins -- and a shift of
        // ten bins, which is a whole number of bins too.
        let (low, high, moved) = (30usize, 60usize, 10usize);

        let source: Vec<f32> = (0..N * 14)
            .map(|i| {
                let at = i as f32 * core::f32::consts::TAU / RATE;
                ((at * low as f32 * step).sin() + (at * high as f32 * step).sin()) * 0.25
            })
            .collect();

        let mut plugin = configured(&[
            (param::MODE, param::FREQUENCY as f32),
            (param::SHIFT, moved as f32 * step),
        ]);

        let mut blocks = source.chunks(N);

        for chunk in blocks.by_ref().take(12) {
            let mut warm = chunk.to_vec();
            run(&mut plugin, &mut warm);
        }

        let mut block = blocks.next().unwrap().to_vec();
        run(&mut plugin, &mut block);

        for (was, expected) in [(low, low + moved), (high, high + moved)] {
            let moved_to = bin(&block, expected);
            let stayed = bin(&block, was);

            assert!(
                moved_to > stayed * 4.0,
                "the partial at bin {was} left {stayed:.4} behind and put only \
                 {moved_to:.4} on bin {expected}"
            );
        }

        // And the partials are no longer an octave apart, which is what makes
        // this inharmonic rather than a transposition.
        assert!(bin(&block, high * 2) < bin(&block, high + moved) * 0.25);
    }

    /// **The unwanted sideband is what the network is for.** A frequency shifter
    /// built on a phase difference that is not ninety degrees leaves the mirror
    /// image of the shift behind, and it is audible long before it is large. So
    /// the two chains are measured rather than trusted: a tone shifted up must
    /// leave almost nothing where a shift *down* would have put it.
    #[test]
    fn the_two_chains_stand_ninety_degrees_apart() {
        let step = RATE / N as f32;

        for at in [20usize, 60, 200, 600] {
            let mut plugin = configured(&[
                (param::MODE, param::FREQUENCY as f32),
                (param::SHIFT, 10.0 * step),
            ]);

            let block = settled(&mut plugin, at as f32 * step);

            let wanted = bin(&block, at + 10);
            let mirror = bin(&block, at - 10);

            assert!(
                mirror < wanted * 0.1,
                "at bin {at} the unwanted sideband was {mirror:.5} against {wanted:.5}"
            );
        }
    }

    /// The pair the network hands back is the same size at every frequency in
    /// the band and a quarter cycle apart, which is the property the shift is
    /// built on. Measured directly, so that a mistyped coefficient is a failure
    /// here rather than a shifter that is quietly a ring modulator.
    #[test]
    fn the_analytic_pair_is_equal_and_square() {
        // The band the pair was designed over. See `DELAYED_COEFFS`.
        for hz in [30.0f32, 200.0, 1000.0, 5000.0, 18000.0] {
            let mut shifter = Shifter::default();
            let source = tone(hz, 1 << 15);

            let (mut real, mut imaginary) = (Vec::new(), Vec::new());

            for sample in &source {
                let (a, b) = shifter.process(*sample);
                real.push(a);
                imaginary.push(b);
            }

            // The tail alone, so the filters' own startup is not the reading.
            let tail = source.len() / 2;
            let energy = |block: &[f32]| -> f32 {
                (block[tail..].iter().map(|s| s * s).sum::<f32>() / (block.len() - tail) as f32)
                    .sqrt()
            };

            let (a, b) = (energy(&real), energy(&imaginary));
            assert!(
                (a / b - 1.0).abs() < 0.05,
                "at {hz} Hz the pair was {a} and {b}"
            );

            // Two signals a quarter cycle apart have no correlation at all;
            // anything else here is a phase error, which is the sideband.
            let dot: f32 = real[tail..]
                .iter()
                .zip(&imaginary[tail..])
                .map(|(a, b)| a * b)
                .sum::<f32>()
                / (real.len() - tail) as f32;

            assert!(
                (dot / (a * b)).abs() < 0.1,
                "at {hz} Hz the pair correlated at {}",
                dot / (a * b)
            );
        }
    }

    /// **Changing the mode is a dip, not a splice.** The two paths are unrelated
    /// signals, so the sample either side of a switch has to be close enough
    /// that nothing clicks.
    #[test]
    fn changing_the_mode_does_not_click() {
        let mut plugin = configured(&[(param::NOTES, 5.0)]);
        let source = tone(220.0, 1024 * 17);
        let mut blocks = source.chunks(1024);

        // The sample the switch happens *after*, so that the first step measured
        // is the one across the switch rather than one against silence.
        let mut last = 0.0f32;

        for chunk in blocks.by_ref().take(8) {
            let mut block = chunk.to_vec();
            run(&mut plugin, &mut block);
            last = block.last().copied().unwrap_or(0.0);
        }

        plugin.reconfigure(
            &settings(&[
                (param::MODE, param::FREQUENCY as f32),
                (param::SHIFT, 200.0),
            ]),
            &control(),
        );

        let mut worst = 0.0f32;

        for chunk in blocks.take(8) {
            let mut block = chunk.to_vec();
            run(&mut plugin, &mut block);

            for sample in &block {
                worst = worst.max((sample - last).abs());
                last = *sample;
            }
        }

        // A 220 Hz tone at this level slopes about 0.015 a sample, so anything
        // an order past that is a splice rather than a signal.
        assert!(
            worst < 0.25,
            "the mode changed with a step of {worst} in it"
        );
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        let descriptor = dsp::descriptor(PluginKind::Pitch);

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min_f32(), p.default_f32(), p.max_f32()] {
                let mut plugin = configured(&[(index, value)]);
                let mut block = vec![0.5f32; 128];
                run(&mut plugin, &mut block);

                assert!(
                    block.iter().all(|s| s.is_finite()),
                    "{} at {value} went non-finite",
                    p.key
                );
            }
        }
    }

    /// The delay lines are provisioned once, because `reconfigure` runs on the
    /// audio thread and a mode change must not allocate. See `reverb.rs`.
    #[test]
    fn shifter_memory_is_provisioned_once() {
        let mut plugin = configured(&[]);

        let before: Vec<_> = plugin
            .shift
            .channels
            .iter()
            .map(|c| (c.buffer.capacity(), c.buffer.as_ptr()))
            .collect();

        for mode in 0..param::MODES.len() {
            plugin.reconfigure(&settings(&[(param::MODE, mode as f32)]), &control());

            for frames in [32, 511, crate::MAX_BLOCK_FRAMES, 7, 2048] {
                let mut block = vec![0.1f32; frames];
                run(&mut plugin, &mut block);
            }
        }

        let after: Vec<_> = plugin
            .shift
            .channels
            .iter()
            .map(|c| (c.buffer.capacity(), c.buffer.as_ptr()))
            .collect();

        assert_eq!(before, after, "a shifter reallocated");
    }

    /// **A shifted bus is still holding audio when its input stops.** The delay
    /// line reads a window behind the write, so a tail of zero cuts the bus at
    /// the moment its route goes and what is left in the line is the click.
    /// Measured against the declaration rather than against a constant: what
    /// actually comes out after the input goes silent has to fall inside what
    /// `tail` promised, and has to be something.
    #[test]
    fn a_harmonic_shift_declares_the_window_it_is_holding() {
        let mut plugin = configured(&[(param::NOTES, 7.0)]);

        let declared = plugin.tail();
        assert!(declared > 0, "the delay line declared no tail");

        settled(&mut plugin, RATE * 24.0 / N as f32);

        // Nothing more goes in, so what comes out is the line emptying.
        let mut silence = vec![0.0f32; declared * 2];
        run(&mut plugin, &mut silence);

        let heard = silence
            .iter()
            .rposition(|sample| sample.abs() > 1e-4)
            .map_or(0, |at| at + 1);

        assert!(heard > 0, "the line put out nothing at all");
        assert!(
            heard <= declared,
            "the line ran {heard} frames past the input, past the {declared} it declared"
        );
    }

    /// **A frequency shift holds nothing.** It is a pair of all-pass chains
    /// rather than a delay line, so the tail belongs to the mode and not to the
    /// plugin -- and a bus kept alive for a window that is not there is a route
    /// that will not let go.
    #[test]
    fn a_frequency_shift_declares_no_tail() {
        let frequency = settings(&[(param::MODE, param::FREQUENCY as f32)]);

        let mut plugin = configured(&[(param::MODE, param::FREQUENCY as f32)]);

        // The crossing is a dip, so the delay line is still holding while the
        // swap falls and the tail stands until it has landed. Both sides of it
        // are checked, because a tail that dropped at the moment the mode was
        // asked for would cut the path that is still running.
        assert_eq!(plugin.swap, Swap::Falling(param::FREQUENCY));
        assert!(plugin.tail() > 0, "the falling path declared nothing");

        let mut block = vec![0.0f32; N];
        run(&mut plugin, &mut block);

        assert_eq!(plugin.swap, Swap::Settled);
        assert_eq!(plugin.playing, param::FREQUENCY);

        plugin.reconfigure(&frequency, &control());

        assert_eq!(plugin.tail(), 0, "an all-pass pair declared a window");
    }

    /// **A cross abandoned part-way for a mode on the side it started from.**
    /// The swap tests either side of this one ask for the mode already playing
    /// or for the one the dip is already headed at; this asks for a third,
    /// which is where `follow_config` has to choose between finishing a trip
    /// nothing wants and reversing out of it.
    ///
    /// [`param::TWELVE_TET`] toward [`param::FREQUENCY`], redirected mid-fall
    /// to [`param::HERTZ`]. The destination is inharmonic and the redirect is
    /// harmonic, so what is asked for is on the side the fall started from:
    /// there is nothing left to cross to, and the dip reverses into a rise from
    /// wherever it got to rather than running out and refilling.
    ///
    /// Only the mode differs between the three settings, so the shifter is
    /// handed the same interval throughout and the reading is the redirect
    /// rather than an interval that moved underneath it.
    ///
    /// **Three plugins take the same tone in step**: the one under test, one
    /// asked for [`param::HERTZ`] at the moment of the redirect and never sent
    /// on the detour at all, and one left in [`param::TWELVE_TET`]. The second
    /// is the sound the redirect has to arrive at and the third is the sound it
    /// has to stop making, so the two of them together say where it landed
    /// rather than only that it moved.
    ///
    /// **Measured, the detour leaves no trace.** The tail is what a plugin
    /// asked for [`param::HERTZ`] straight out of [`param::TWELVE_TET`] puts
    /// out, to a flat zero at every rate: the delay line carries the signal that
    /// arrived rather than anything a mode made of it, and `fade` multiplies the
    /// output rather than feeding back into it. Against a plugin left in [`param::TWELVE_TET`] the two are a
    /// whole amplitude apart, which is what says the comparison has anything to
    /// hold.
    #[test]
    fn a_pitch_swap_redirected_to_a_third_mode_reverses_into_it() {
        const BLOCK: usize = 512;

        for rate in [48_000.0f32, 96_000.0, 192_000.0] {
            let control = Ctx { rate, frames: 0 };

            let mode = |mode: usize| {
                settings(&[
                    (param::MODE, mode as f32),
                    (param::NOTES, 7.0),
                    (param::SHIFT, 220.0),
                ])
            };

            let mut plugins = [Pitch::default(), Pitch::default(), Pitch::default()];

            for plugin in &mut plugins {
                plugin.reconfigure(&mode(param::TWELVE_TET), &control);
            }

            let mut heard = [Vec::new(), Vec::new(), Vec::new()];
            let mut at = 0usize;

            let cycles = |plugins: &mut [Pitch; 3],
                          heard: &mut [Vec<f32>; 3],
                          at: &mut usize,
                          blocks: usize| {
                for _ in 0..blocks {
                    let source: Vec<_> = (*at..*at + BLOCK)
                        .map(|i| (i as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5)
                        .collect();

                    *at += BLOCK;

                    for (plugin, heard) in plugins.iter_mut().zip(heard.iter_mut()) {
                        let mut block = source.clone();
                        run_at(plugin, &mut block, rate);

                        assert!(
                            block.iter().all(|sample| sample.is_finite()),
                            "a swap at {rate} Hz left the numbers behind"
                        );

                        heard.extend_from_slice(&block);
                    }
                }
            };

            cycles(
                &mut plugins,
                &mut heard,
                &mut at,
                (rate * 0.06 / BLOCK as f32) as usize,
            );

            plugins[0].reconfigure(&mode(param::FREQUENCY), &control);

            assert_eq!(
                plugins[0].swap,
                Swap::Falling(param::FREQUENCY),
                "at {rate} Hz asking for a frequency shift did not start a cross"
            );

            cycles(&mut plugins, &mut heard, &mut at, 1);

            let fade = plugins[0].fade;

            assert!(
                matches!(plugins[0].swap, Swap::Falling(_)) && fade > 0.0 && fade < 1.0,
                "at {rate} Hz the cross was not still falling at {fade}"
            );

            let mark = heard[0].len();

            plugins[0].reconfigure(&mode(param::HERTZ), &control);
            plugins[1].reconfigure(&mode(param::HERTZ), &control);

            assert_eq!(
                plugins[0].playing,
                param::HERTZ,
                "at {rate} Hz the third mode was queued behind the cross \
                 instead of taken up"
            );

            assert_eq!(
                plugins[0].swap,
                Swap::Rising,
                "at {rate} Hz the fall did not reverse for a mode on its own side"
            );

            assert_eq!(
                plugins[0].fade, fade,
                "at {rate} Hz the dip restarted rather than recovering from \
                 where it stood"
            );

            cycles(
                &mut plugins,
                &mut heard,
                &mut at,
                (rate * 0.10 / BLOCK as f32) as usize,
            );

            assert_eq!(plugins[0].playing, param::HERTZ);
            assert_eq!(plugins[0].swap, Swap::Settled);

            let tail = heard[0].len() - 4096;

            let drift = heard[0][tail..]
                .iter()
                .zip(&heard[1][tail..])
                .fold(0.0f32, |worst, (a, b)| worst.max((a - b).abs()));

            assert!(
                drift < 1e-6,
                "at {rate} Hz the redirected shifter is {drift} away from one \
                 asked for the same mode without the detour"
            );

            let apart = heard[0][tail..]
                .iter()
                .zip(&heard[2][tail..])
                .fold(0.0f32, |worst, (a, b)| worst.max((a - b).abs()));

            assert!(
                apart > 0.5,
                "at {rate} Hz the redirect is only {apart} away from the mode \
                 it left, so the tail says nothing about where it landed"
            );

            let step = |block: &[f32]| {
                block
                    .windows(2)
                    .fold(0.0f32, |worst, pair| worst.max((pair[1] - pair[0]).abs()))
            };

            let across = step(&heard[0][mark - 256..mark + (rate * 0.05) as usize]);
            let settled = step(&heard[0][tail..]);

            assert!(
                across < settled * 1.05,
                "at {rate} Hz the redirect stepped {across} against the {settled} \
                 the settled shift steps on its own, which is a click"
            );
        }
    }
    /// **A swap onto the delay line does not step once the dip is over.**
    ///
    /// The mirror of the redirect above, and the direction nothing else here
    /// takes. A change between the two harmonic modes never dips at all --
    /// `follow_config` takes the other one up outright, since both read the
    /// same line -- so the only swap this plugin makes is across the boundary
    /// to [`param::FREQUENCY`], and the tests either side of this one land on
    /// the inharmonic side, where the line is not read and a hole in it cannot
    /// be heard. Landing on the harmonic side is what exposes it.
    ///
    /// **Measured before the line was kept warm**, on a 220 Hz tone at 48 kHz:
    /// [`param::FREQUENCY`] to [`param::TWELVE_TET`] stepped 0.208 at 36.27 ms
    /// after the request and to [`param::HERTZ`] 0.183 at 30.17 ms, against the
    /// 0.029 a settled shift slews on its own. The dip is 24 ms, so both are
    /// out in the open. The reverse direction never stepped past 1.3 times the
    /// settled slew, which is why keeping to it hid this.
    #[test]
    fn a_pitch_swap_onto_the_delay_line_does_not_step_once_the_dip_is_over() {
        const BLOCK: usize = 512;
        const SETTLE: f32 = 0.20;
        const AFTER_DIP: f32 = 0.030;

        for rate in [44_100.0f32, 48_000.0, 96_000.0, 192_000.0] {
            for to in [param::TWELVE_TET, param::HERTZ] {
                let control = Ctx { rate, frames: 0 };
                let mode = |mode: usize| {
                    settings(&[
                        (param::MODE, mode as f32),
                        (param::NOTES, 7.0),
                        (param::SHIFT, 220.0),
                    ])
                };

                let mut plugin = Pitch::default();
                let mut reference = Pitch::default();
                plugin.reconfigure(&mode(param::FREQUENCY), &control);
                reference.reconfigure(&mode(to), &control);

                let mut at = 0usize;
                let mut heard = Vec::new();
                let mut settled = Vec::new();

                let cycles = |plugin: &mut Pitch,
                              reference: &mut Pitch,
                              heard: &mut Vec<f32>,
                              settled: &mut Vec<f32>,
                              at: &mut usize,
                              blocks: usize| {
                    for _ in 0..blocks {
                        let source: Vec<_> = (*at..*at + BLOCK)
                            .map(|i| (i as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5)
                            .collect();

                        *at += BLOCK;

                        let mut swapped = source.clone();
                        let mut reference_block = source;
                        run_at(plugin, &mut swapped, rate);
                        run_at(reference, &mut reference_block, rate);

                        assert!(
                            swapped.iter().all(|sample| sample.is_finite()),
                            "a swap onto mode {to} at {rate} Hz left the numbers behind"
                        );

                        heard.extend_from_slice(&swapped);
                        settled.extend_from_slice(&reference_block);
                    }
                };

                let blocks = (rate * SETTLE / BLOCK as f32) as usize;
                cycles(
                    &mut plugin,
                    &mut reference,
                    &mut heard,
                    &mut settled,
                    &mut at,
                    blocks,
                );

                let requested = heard.len();
                plugin.reconfigure(&mode(to), &control);
                cycles(
                    &mut plugin,
                    &mut reference,
                    &mut heard,
                    &mut settled,
                    &mut at,
                    blocks,
                );

                assert_eq!(
                    plugin.playing, to,
                    "at {rate} Hz the swap onto mode {to} never arrived"
                );
                assert_eq!(plugin.swap, Swap::Settled);

                let open = requested + (rate * AFTER_DIP) as usize;

                let step = |block: &[f32]| {
                    block
                        .windows(2)
                        .fold(0.0f32, |worst, pair| worst.max((pair[1] - pair[0]).abs()))
                };

                let across = step(&heard[open..]);
                let alone = step(&settled[open..]);

                assert!(
                    alone > 0.0,
                    "at {rate} Hz a settled mode {to} slews nothing, so there is \
                     nothing to judge the swap against"
                );

                assert!(
                    across < alone * 1.5,
                    "at {rate} Hz the swap onto mode {to} stepped {across} with \
                     the dip long over, against the {alone} that mode slews on \
                     its own"
                );
            }
        }
    }

    #[test]
    fn requests_during_either_half_of_a_pitch_swap_reach_the_requested_sound() {
        for rate in [48_000.0, 96_000.0, 192_000.0] {
            for elapsed in [0.003, 0.015] {
                let control = Ctx { rate, frames: 0 };
                let frequency = settings(&[
                    (param::MODE, param::FREQUENCY as f32),
                    (param::SHIFT, 110.0),
                ]);
                let mut plugin = Pitch::default();
                let mut reference = Pitch::default();
                plugin.reconfigure(&frequency, &control);
                reference.reconfigure(&frequency, &control);
                let mut at = 0;
                let mut process = |plugin: &mut Pitch, reference: &mut Pitch, frames| {
                    let source: Vec<_> = (at..at + frames)
                        .map(|i| (i as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5)
                        .collect();
                    at += frames;
                    let mut actual = source.clone();
                    let mut expected = source;
                    run_at(plugin, &mut actual, rate);
                    run_at(reference, &mut expected, rate);
                    assert!(actual.iter().all(|sample| sample.is_finite()));
                    (actual, expected)
                };
                process(&mut plugin, &mut reference, (rate * 0.06) as usize);
                plugin.reconfigure(
                    &settings(&[(param::MODE, param::HERTZ as f32), (param::SHIFT, 110.0)]),
                    &control,
                );
                process(&mut plugin, &mut reference, (rate * elapsed) as usize);
                assert_eq!(matches!(plugin.swap, Swap::Falling(_)), elapsed < 0.012);
                plugin.reconfigure(&frequency, &control);
                let (actual, expected) =
                    process(&mut plugin, &mut reference, (rate * 0.10) as usize);
                assert_eq!(plugin.playing, param::FREQUENCY);
                assert_eq!(plugin.swap, Swap::Settled);
                let tail = actual.len() - 1024;
                assert!(expected[tail..].iter().any(|sample| sample.abs() > 0.1));
                for (&actual, &expected) in actual[tail..].iter().zip(&expected[tail..]) {
                    assert!(
                        (actual - expected).abs() < 1e-4,
                        "latest mode differs from the running frequency shifter at {rate} Hz after {elapsed}s"
                    );
                }
            }
        }
    }

    #[test]
    fn low_notes_shift_by_the_requested_hertz_at_high_sample_rates() {
        for rate in [48_000.0, 96_000.0, 192_000.0] {
            for hz in [70.0, 110.0] {
                for harmonics in [false, true] {
                    let mut plugin = Pitch::default();
                    plugin.reconfigure(
                        &settings(&[(param::MODE, param::HERTZ as f32), (param::SHIFT, hz)]),
                        &Ctx { rate, frames: 0 },
                    );
                    let chunk = rate as usize / 20;
                    let source: Vec<_> = (0..chunk * 16)
                        .map(|i| {
                            let phase = i as f32 * core::f32::consts::TAU * hz / rate;
                            phase.sin() * 0.3
                                + if harmonics {
                                    (phase * 2.0).sin() * 0.15
                                } else {
                                    0.0
                                }
                        })
                        .collect();
                    for block in source[..chunk * 12].chunks(chunk) {
                        run_at(&mut plugin, &mut block.to_vec(), rate);
                    }
                    let mut output = source[chunk * 12..].to_vec();
                    run_at(&mut plugin, &mut output, rate);
                    assert!(output.iter().all(|sample| sample.is_finite()));
                    let fundamental = plugin.shift.fundamental(rate).unwrap();
                    assert!(
                        (fundamental / hz - 1.0).abs() < 0.02,
                        "{hz} Hz at {rate} read as {fundamental} Hz"
                    );
                    let base = (hz * output.len() as f32 / rate).round() as usize;
                    let wanted = bin(&output, base * 2);
                    assert!(
                        wanted > 0.08,
                        "{hz} Hz at {rate} did not reach its doubled-frequency bin: {wanted}"
                    );
                    for wrong in [base, base * 2 - 1, base * 2 + 1] {
                        assert!(
                            wanted > bin(&output, wrong) * 4.0,
                            "{hz} Hz at {rate} leaked into wrong bin {wrong}"
                        );
                    }
                    if harmonics {
                        assert!(
                            bin(&output, base * 4) > bin(&output, base * 3) * 4.0,
                            "the harmonic must scale with the fundamental, not add the shift"
                        );
                    }
                }
            }
        }
    }
}
