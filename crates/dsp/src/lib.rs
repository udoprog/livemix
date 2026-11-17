//! Signal processing primitives shared by the audio backend and the browser.

pub mod allpass;
pub mod biquad;
pub mod descriptor;
pub mod dynamics;
pub mod lfo;
pub mod oversample;
pub mod transients;
pub mod travel;

pub use self::biquad::{BandShape, Biquad, Coeffs, Pass, cascade};
pub use self::descriptor::{
    INPUT_AUDIO, INPUT_KEY, InputDesc, OUTPUT_DRY, OUTPUT_MAIN, OUTPUT_WET, OutputDesc, ParamDesc,
    PluginDescriptor, Range, Setting, SignalRole, Source, Unit, align, amplifier, chorus,
    compressor, de_esser, delay, descriptor, eq, expander, generator, limiter, phaser, pitch,
    position, reverb, saturation, stereo_width, synth, transient, voice,
};
pub use self::dynamics::{
    Detector, EnvelopeFollower, KeyBand, KeyState, compressor_out_db, expander_knee,
    expander_out_db,
};

/// The number of channels a signal can carry, and the most ports a plugin may
/// declare on each side. All three are `api`'s, because the shapes that count
/// them — `ChannelMap`, `ChainPorts` — are.
pub use api::{MAX_CHANNELS, MAX_INPUTS, MAX_OUTPUTS};

// `Aux::keyed` in `plugins/mod.rs` indexes `[Control; MAX_INPUTS]` with
// `INPUT_KEY` raw. Asserted rather than commented, so the two constants
// moving apart is a compile error rather than that index landing one past a
// plugin's own inputs.
const _: () = assert!(
    INPUT_KEY < MAX_INPUTS,
    "INPUT_KEY must be a valid index into [Control; MAX_INPUTS]"
);

/// The level, in decibels, at which a signal is treated as silence.
pub const SILENCE_DB: f32 = -144.0;

// The fader floor lives in `api`, which cannot depend on this crate. Keep
// its bottom at exact silence rather than an inaudible trickle.
const _: () = assert!(
    api::fader::FADER_SILENCE_DB == SILENCE_DB,
    "api::fader::FADER_SILENCE_DB must be the level from_db yields exactly zero at"
);

/// The level below which a gain is no longer being adjusted but switched off.
pub const DEEP_CUT_DB: f32 = -30.0;

/// The ratio at which a dynamics curve stops being a slope and is a step, which
/// is what an expander at the top of its travel is: a gate.
pub const INFINITE_RATIO: f32 = 144.0;

/// `20 / log2(10)`, for expressing a base-10 decibel conversion in base 2.
const DB_PER_LOG2: f32 = 6.020_6;

/// The inverse: `log2(10) / 20`.
const LOG2_PER_DB: f32 = 0.166_096_4;

/// A linear amplitude as decibels, floored at [`SILENCE_DB`].
#[inline]
pub fn to_db(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        return SILENCE_DB;
    }

    (DB_PER_LOG2 * amplitude.log2()).max(SILENCE_DB)
}

/// Decibels as a linear amplitude. The inverse of [`to_db`] above the floor.
#[inline]
pub fn from_db(db: f32) -> f32 {
    if db <= SILENCE_DB {
        return 0.0;
    }

    (db * LOG2_PER_DB).exp2()
}

/// [`to_db`] by a polynomial rather than the library logarithm, within about
/// 4e-6 dB of it: for gain computers, which take one per sample.
#[inline]
pub fn to_db_approx(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        return SILENCE_DB;
    }

    (DB_PER_LOG2 * log2_approx(amplitude)).max(SILENCE_DB)
}

/// [`from_db`] by a polynomial rather than the library power, within about
/// 2e-6 dB of it.
#[inline]
pub fn from_db_approx(db: f32) -> f32 {
    if db <= SILENCE_DB {
        return 0.0;
    }

    exp2_approx(db * LOG2_PER_DB)
}

/// `log2` of a positive, finite value, to within about 6e-7. Splits off the
/// exponent so the mantissa lands in `[sqrt(1/2), sqrt(2))`, without a branch,
/// and takes `log2(1 + t)` there as `t` times a minimax polynomial.
#[inline]
fn log2_approx(value: f32) -> f32 {
    const P: [f32; 7] = [
        1.442_696_5,
        -0.721_363_5,
        0.480_627_2,
        -0.359_375_48,
        0.295_695_63,
        -0.269_280_94,
        0.171_589_54,
    ];

    const SQRT_HALF_BITS: i32 = 0x3f35_04f3;

    let bits = value.to_bits() as i32;
    let exponent = (bits - SQRT_HALF_BITS) >> 23;
    let mantissa = f32::from_bits((bits - (exponent << 23)) as u32);
    let t = mantissa - 1.0;

    let p = P[0] + t * (P[1] + t * (P[2] + t * (P[3] + t * (P[4] + t * (P[5] + t * P[6])))));

    exponent as f32 + t * p
}

/// `2^x` to within a relative 2e-7, saturating at the ends of the normal
/// range. Rounds off the whole part, which becomes the exponent, and takes the
/// remainder in `[-1/2, 1/2]` as `1 + f` times a minimax polynomial, so that
/// `2^0` is exactly one.
#[inline]
fn exp2_approx(x: f32) -> f32 {
    #[allow(clippy::approx_constant, reason = "a fitted coefficient, not LN_2")]
    const Q: [f32; 5] = [
        0.693_147,
        0.240_222_42,
        0.055_507_336,
        0.009_671_451,
        0.001_326_452_5,
    ];

    const ROUND: f32 = 12_582_912.0;

    let x = x.clamp(-126.0, 127.0);
    let rounded = x + ROUND;
    let f = x - (rounded - ROUND);
    let whole = rounded.to_bits() as i32 - ROUND.to_bits() as i32;
    let scale = f32::from_bits(((whole + 127) as u32) << 23);
    let q = Q[0] + f * (Q[1] + f * (Q[2] + f * (Q[3] + f * Q[4])));

    (1.0 + f * q) * scale
}

#[cfg(test)]
mod tests {
    use super::{SILENCE_DB, from_db, from_db_approx, to_db, to_db_approx};

    /// The polynomial conversions stay within a hair of the library ones over
    /// everything a gain computer feeds them, edges included.
    #[test]
    fn approximate_decibels_track_the_exact_ones() {
        let mut worst_to = 0.0f32;
        let mut worst_from = 0.0f32;

        for step in 0..200_000 {
            let db = SILENCE_DB + 1e-3 + step as f32 * 0.00085;
            let amplitude = from_db(db);

            worst_to = worst_to.max((to_db_approx(amplitude) - to_db(amplitude)).abs());

            let exact = from_db(db);
            let approx = from_db_approx(db);
            worst_from = worst_from.max((approx / exact).log2().abs() * 6.0206);
        }

        for bits in (0x3f00_0000u32..0x4000_0000).step_by(97) {
            let amplitude = f32::from_bits(bits);
            worst_to = worst_to.max((to_db_approx(amplitude) - to_db(amplitude)).abs());
        }

        assert!(worst_to < 1e-5, "to_db_approx is out by {worst_to} dB");
        assert!(
            worst_from < 1e-5,
            "from_db_approx is out by {worst_from} dB"
        );

        assert_eq!(to_db_approx(0.0), SILENCE_DB);
        assert_eq!(to_db_approx(-1.0), SILENCE_DB);
        assert_eq!(to_db_approx(1e-30), SILENCE_DB);
        assert_eq!(to_db_approx(1.0), 0.0);
        assert_eq!(from_db_approx(SILENCE_DB), 0.0);
        assert_eq!(from_db_approx(0.0), 1.0);
        assert!(from_db_approx(1_000.0).is_finite());
    }

    /// The base-2 formulation has to agree with the base-10 one it replaced.
    #[test]
    fn decibel_conversion_matches_the_base_ten_reference() {
        for step in 0..2_000 {
            // Across the whole useful range, from well below silence to above
            // unity.
            let db = -140.0 + step as f32 * 0.1;
            let reference = if db <= SILENCE_DB {
                0.0
            } else {
                10f32.powf(db / 20.0)
            };
            let actual = from_db(db);

            assert!(
                (actual - reference).abs() <= reference.abs() * 1e-5 + f32::MIN_POSITIVE,
                "from_db({db}): {actual} vs {reference}"
            );
        }

        for step in 1..2_000 {
            let amplitude = step as f32 * 0.001;
            let reference = (20.0 * amplitude.log10()).max(SILENCE_DB);
            let actual = to_db(amplitude);

            assert!(
                (actual - reference).abs() <= 1e-3,
                "to_db({amplitude}): {actual} vs {reference}"
            );
        }
    }

    /// Round-tripping must land back where it started, which is what a fader
    /// that is dragged and released depends on.
    #[test]
    fn decibels_round_trip() {
        for step in 0..1_000 {
            let db = -120.0 + step as f32 * 0.12;
            let round_tripped = to_db(from_db(db));

            assert!(
                (round_tripped - db).abs() <= 1e-2,
                "round trip of {db} gave {round_tripped}"
            );
        }
    }

    #[test]
    fn silence_is_exact_in_both_directions() {
        assert_eq!(from_db(SILENCE_DB), 0.0);
        assert_eq!(from_db(SILENCE_DB - 1.0), 0.0);
        assert_eq!(to_db(0.0), SILENCE_DB);
        assert_eq!(to_db(-1.0), SILENCE_DB);
        assert_eq!(from_db(0.0), 1.0);
    }
}
