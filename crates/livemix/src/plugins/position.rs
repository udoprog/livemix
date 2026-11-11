//! A positioner: the two sides summed to one point source and placed around
//! the listener through a computed head.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::position as param;
use dsp::{Biquad, Coeffs};

use super::{
    Aux, Blocks, ConfigKey, Ctx, Glide, Levels, Outs, Plugin, Smoothed, approach, lerp, setting,
    setting_i64,
};

/// Delay memory per ear, a power of two longer than the widest arrival
/// difference at any rate the desk runs at.
const RING: usize = 256;

/// The longest delay either ear can be given, in frames.
const LONGEST: f32 = (RING - 2) as f32;

/// How gently the shelves turn over: Butterworth.
const SHELF_Q: f32 = core::f32::consts::FRAC_1_SQRT_2;

/// Everything the per-sample loop glides between.
#[derive(Debug, Clone, Copy, Default)]
struct Config {
    /// What the source is multiplied by for its distance.
    gain: f32,
    /// How many frames late each ear hears it.
    delay_left: f32,
    delay_right: f32,
    /// The colouring each filter applies, in decibels.
    shadow_left: f32,
    shadow_right: f32,
    height: f32,
    back: f32,
}

impl Glide for Config {
    fn glide(&mut self, target: &Config, alpha: f32) {
        approach(&mut self.gain, target.gain, alpha);
        approach(&mut self.delay_left, target.delay_left, alpha);
        approach(&mut self.delay_right, target.delay_right, alpha);
        approach(&mut self.shadow_left, target.shadow_left, alpha);
        approach(&mut self.shadow_right, target.shadow_right, alpha);
        approach(&mut self.height, target.height, alpha);
        approach(&mut self.back, target.back, alpha);
    }
}

/// One ear's delay memory.
struct Ear {
    ring: [f32; RING],
}

impl Ear {
    /// The sample `delay` frames before the newest, at `write`, between whole
    /// samples where it falls between them.
    #[inline]
    fn read(&self, write: usize, delay: f32) -> f32 {
        let delay = if delay.is_finite() {
            delay.clamp(0.0, LONGEST)
        } else {
            0.0
        };

        let whole = delay as usize;
        let t = delay - whole as f32;
        let near = self.ring[write.wrapping_sub(whole) & (RING - 1)];
        let far = self.ring[write.wrapping_sub(whole + 1) & (RING - 1)];
        lerp(near, far, t)
    }
}

pub(super) struct Position {
    config: Smoothed<Config>,
    rate: f32,
    height: Biquad,
    back: Biquad,
    shadow_left: Biquad,
    shadow_right: Biquad,
    left: Ear,
    right: Ear,
    write: usize,
}

impl Default for Position {
    fn default() -> Self {
        Self {
            config: Smoothed::default(),
            rate: 48_000.0,
            height: Biquad::default(),
            back: Biquad::default(),
            shadow_left: Biquad::default(),
            shadow_right: Biquad::default(),
            left: Ear { ring: [0.0; RING] },
            right: Ear { ring: [0.0; RING] },
            write: 0,
        }
    }
}

impl Plugin for Position {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        self.rate = ctx.rate.max(1.0);

        let mode = setting_i64(PluginKind::Position, settings, param::MODE);
        let place = param::place(mode, |index| setting(PluginKind::Position, settings, index));

        let late = (place.arrival_difference() * self.rate).clamp(-LONGEST, LONGEST);
        let (shadow_left, shadow_right) = place.shadow_db();

        self.config.set(Config {
            gain: place.gain(),
            delay_left: (-late).max(0.0),
            delay_right: late.max(0.0),
            shadow_left,
            shadow_right,
            height: place.height_db(),
            back: place.back_db(),
        });
    }

    /// **A signal of one channel is handed straight back**, as the stereo
    /// imager does: the picker offers this only to stereo strips, and an
    /// effect width set to mono can still overrule it.
    fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        _: &Aux<'_>,
        _: &mut Outs<'_>,
        ctx: &Ctx,
        _: &mut Levels,
    ) {
        let Some((left, right)) = audio.pair_mut() else {
            return;
        };

        let frames = ctx.frames.min(left.len()).min(right.len());

        if frames == 0 {
            return;
        }

        let was = self.config.advance(ctx);
        let now = self.config.applied();

        let height = Coeffs::peaking(self.rate, param::ABOVE_HZ, param::ABOVE_Q, now.height);
        let back = Coeffs::high_shelf(self.rate, param::BACK_HZ, SHELF_Q, now.back);
        let shadow_left = Coeffs::high_shelf(self.rate, param::SHADOW_HZ, SHELF_Q, now.shadow_left);
        let shadow_right =
            Coeffs::high_shelf(self.rate, param::SHADOW_HZ, SHELF_Q, now.shadow_right);

        for frame in 0..frames {
            let t = (frame + 1) as f32 / frames as f32;

            let source = (left[frame] + right[frame]) * 0.5;
            let source = self.height.process(&height, source);
            let source = self.back.process(&back, source) * lerp(was.gain, now.gain, t);

            self.write = (self.write + 1) & (RING - 1);
            self.left.ring[self.write] = source;
            self.right.ring[self.write] = source;

            let l = self
                .left
                .read(self.write, lerp(was.delay_left, now.delay_left, t));
            let r = self
                .right
                .read(self.write, lerp(was.delay_right, now.delay_right, t));

            left[frame] = self.shadow_left.process(&shadow_left, l);
            right[frame] = self.shadow_right.process(&shadow_right, r);
        }
    }

    fn reset(&mut self) {
        self.height.reset();
        self.back.reset();
        self.shadow_left.reset();
        self.shadow_right.reset();
        self.left.ring.fill(0.0);
        self.right.ring.fill(0.0);
    }

    /// What is still on its way to the later ear.
    fn tail(&self) -> usize {
        let now = self.config.applied();
        let delay = now.delay_left.max(now.delay_right);

        if delay > 0.0 {
            delay.ceil() as usize + 1
        } else {
            0
        }
    }
}

const _: () = assert!(MAX_CHANNELS >= 2);
const _: () = assert!(RING.is_power_of_two());
const _: () = assert!(
    (param::HEAD_RADIUS / param::SPEED_OF_SOUND * 2.6 * super::delay_line::MAX_RATE) < LONGEST
);

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::position as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, Position};

    const RATE: f32 = 48_000.0;

    fn settings(overrides: &[(usize, f32)]) -> BTreeMap<ConfigKey, Value> {
        let descriptor = dsp::descriptor(PluginKind::Position);
        let mut settings = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default_f32());

            settings.insert(desc.key.parse().unwrap(), desc.encode(value));
        }

        settings
    }

    fn ctx(frames: usize) -> Ctx {
        Ctx { rate: RATE, frames }
    }

    fn configured(overrides: &[(usize, f32)]) -> Position {
        let mut position = Position::default();
        position.reconfigure(&settings(overrides), &ctx(0));
        position
    }

    fn at_position(forward: f32, left: f32, up: f32) -> Position {
        configured(&[
            (param::MODE, param::BY_POSITION as f32),
            (param::FORWARD, forward),
            (param::LEFT, left),
            (param::UP, up),
        ])
    }

    fn at_angles(azimuth: f32, elevation: f32, distance: f32) -> Position {
        configured(&[
            (param::MODE, param::BY_ANGLES as f32),
            (param::DIRECTION, azimuth),
            (param::HEIGHT, elevation),
            (param::DISTANCE, distance),
        ])
    }

    fn run(position: &mut Position, left: &[f32], right: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = left.to_vec();
        let mut r = right.to_vec();
        let mut blocks = Blocks::new([l.as_mut_slice(), r.as_mut_slice()].into_iter());

        position.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &ctx(left.len()),
            &mut Levels::default(),
        );

        (l, r)
    }

    /// A broadband, repeatable signal: white noise from a fixed seed.
    fn noise(len: usize) -> Vec<f32> {
        let mut state = 0x1234_5678u32;

        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state as f32 / u32::MAX as f32) * 2.0 - 1.0
            })
            .map(|s| s * 0.5)
            .collect()
    }

    fn tone(hz: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / RATE).sin() * 0.5)
            .collect()
    }

    fn rms(block: &[f32]) -> f32 {
        (block.iter().map(|s| s * s).sum::<f32>() / block.len() as f32).sqrt()
    }

    fn first_above(block: &[f32], level: f32) -> Option<usize> {
        block.iter().position(|s| s.abs() > level)
    }

    /// **A source on the left arrives earlier and louder on the left.**
    #[test]
    fn a_source_on_the_left_is_earlier_and_louder_on_the_left() {
        let mut position = at_position(0.0, 1.0, 0.0);
        let mut click = vec![0.0f32; 512];
        click[100] = 1.0;

        let (l, r) = run(&mut position, &click, &click);
        let heard_left = first_above(&l, 0.05).unwrap();
        let heard_right = first_above(&r, 0.05).unwrap();

        assert_eq!(heard_left, 100);
        assert!(heard_right > heard_left + 20, "{heard_left} {heard_right}");

        let mut position = at_position(0.0, 1.0, 0.0);
        let source = noise(48_000);
        let (l, r) = run(&mut position, &source, &source);
        let (l, r) = (rms(&l[4_800..]), rms(&r[4_800..]));
        assert!(l > r * 1.5, "{l} {r}");
    }

    /// **Straight ahead is the same on both sides**, and at a metre it is the
    /// source as it came.
    #[test]
    fn straight_ahead_is_equal_on_both_sides() {
        let mut position = configured(&[]);
        let source = noise(4_800);

        let (l, r) = run(&mut position, &source, &source);

        assert_eq!(l, r);

        for (i, (out, input)) in l.iter().zip(&source).enumerate() {
            assert!((out - input).abs() < 1e-5, "{i}: {out} {input}");
        }
    }

    /// **Twice the distance is about 6 dB quieter.**
    #[test]
    fn twice_the_distance_is_six_db_quieter() {
        let source = noise(9_600);
        let (near, _) = run(&mut at_angles(30.0, 0.0, 2.0), &source, &source);
        let (far, _) = run(&mut at_angles(30.0, 0.0, 4.0), &source, &source);

        let db = 20.0 * (rms(&far[4_800..]) / rms(&near[4_800..])).log10();
        assert!((db + 6.02).abs() < 0.1, "{db}");
    }

    /// **Both modes describing one place render the same.**
    #[test]
    fn both_modes_render_one_place_alike() {
        let source = noise(4_800);

        for (forward, left, up) in [(5.0, 2.0, 2.0), (-3.0, -1.0, 0.5), (0.5, 0.0, -2.0)] {
            let (azimuth, elevation, distance) =
                param::Place::from_position(forward, left, up).angles();

            let (pl, pr) = run(&mut at_position(forward, left, up), &source, &source);
            let (al, ar) = run(
                &mut at_angles(azimuth, elevation, distance),
                &source,
                &source,
            );

            for i in 0..source.len() {
                assert!(
                    (pl[i] - al[i]).abs() < 1e-4,
                    "{forward} {left} {up} left {i}"
                );
                assert!(
                    (pr[i] - ar[i]).abs() < 1e-4,
                    "{forward} {left} {up} right {i}"
                );
            }
        }
    }

    /// **Sweeping the source round glides**: a low tone carried all the way
    /// round and over in small blocks never steps further between samples
    /// than the tone itself could.
    #[test]
    fn sweeping_the_position_does_not_click() {
        let mut position = at_angles(-180.0, -60.0, 1.0);
        let block = 64;
        let source = tone(200.0, block * 400);
        let steepest = std::f32::consts::TAU * 200.0 / RATE * 0.5;
        let mut previous = None::<(f32, f32)>;

        for (n, chunk) in source.chunks(block).enumerate() {
            let turn = n as f32 / 400.0;

            position.reconfigure(
                &settings(&[
                    (param::MODE, param::BY_ANGLES as f32),
                    (param::DIRECTION, -180.0 + 360.0 * turn),
                    (param::HEIGHT, -60.0 + 120.0 * turn),
                    (param::DISTANCE, 1.0 + 3.0 * turn),
                ]),
                &ctx(block),
            );

            let (l, r) = run(&mut position, chunk, chunk);

            for (&l, &r) in l.iter().zip(&r) {
                if let Some((pl, pr)) = previous {
                    assert!((l - pl).abs() < steepest * 1.5, "left step at block {n}");
                    assert!((r - pr).abs() < steepest * 1.5, "right step at block {n}");
                }

                previous = Some((l, r));
            }
        }
    }

    #[test]
    fn one_channel_is_handed_straight_back() {
        let mut position = at_position(0.0, 5.0, 3.0);
        let mut block: Vec<f32> = (0..64).map(|i| i as f32 * 0.01).collect();
        let input = block.clone();
        let mut blocks = Blocks::new(std::iter::once(block.as_mut_slice()));

        position.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &ctx(64),
            &mut Levels::default(),
        );

        assert_eq!(block, input);
    }

    /// **The later ear's delay is a tail**, and straight ahead has none.
    #[test]
    fn the_arrival_difference_is_its_tail() {
        assert_eq!(configured(&[]).tail(), 0);
        assert!(at_position(0.0, -1.0, 0.0).tail() > 20);
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        let descriptor = dsp::descriptor(PluginKind::Position);
        let source = noise(256);

        for mode in [param::BY_POSITION, param::BY_ANGLES] {
            for (index, p) in descriptor.params.iter().enumerate() {
                for value in [p.min_f32(), p.default_f32(), p.max_f32()] {
                    let mut position = configured(&[(param::MODE, mode as f32), (index, value)]);

                    for _ in 0..20 {
                        let (l, r) = run(&mut position, &source, &source);

                        assert!(
                            l.iter().chain(&r).all(|s| s.is_finite() && s.abs() < 4.0),
                            "{} at {value} ran away",
                            p.key
                        );
                    }
                }
            }
        }
    }
}
