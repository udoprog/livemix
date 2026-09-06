//! Signal processing primitives shared by the audio backend and the browser.

pub mod biquad;
pub mod descriptor;
pub mod dynamics;

pub use self::biquad::{BandShape, Biquad, Coeffs, Pass, cascade};
pub use self::descriptor::{
    INPUT_AUDIO, INPUT_KEY, InputDesc, OUTPUT_DRY, OUTPUT_MAIN, OUTPUT_WET, OutputDesc, ParamDesc,
    PluginDescriptor, Range, Setting, SignalRole, Source, Unit, align, compressor, delay,
    descriptor, eq, expander, generator, limiter, pitch, reverb, synth, voice,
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

// The solo dim reaches "all the way down" by naming this floor, and the fader
// reaches it by being drawn to it. Both live in `api`, which this crate is built
// on and so cannot name from there. Asserted rather than commented, so moving
// either is a compile error rather than a dim that leaves an inaudible trickle
// where it promised silence — or a fader whose bottom inch is already zero.
const _: () = assert!(
    api::SoloConfig::MIN_DIM_DB == SILENCE_DB,
    "api::SoloConfig::MIN_DIM_DB must be the level from_db yields exactly zero at"
);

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

#[cfg(test)]
mod tests {
    use super::{SILENCE_DB, from_db, to_db};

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
