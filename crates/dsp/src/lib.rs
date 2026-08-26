//! Signal processing primitives shared by the audio backend and the browser.
//!
//! Everything a plugin's *visualization* needs to be truthful lives here rather
//! than in the audio engine: the filter coefficients, the magnitude response
//! they imply, and the static gain curves the dynamics plugins follow. The UI
//! draws an equalizer curve by asking the same [`biquad::Coeffs`] the audio
//! thread is running what it does at a frequency, so a curve cannot drift from
//! the sound.
//!
//! The parameter [`descriptor`] tables live here for the same reason: the
//! server validates and decodes stored settings with them, and the browser
//! builds its controls from them, so neither can invent a parameter the other
//! does not have.

pub mod biquad;
pub mod descriptor;
pub mod dynamics;

pub use self::biquad::{BandShape, Biquad, Coeffs, Pass, cascade};
pub use self::descriptor::{
    INPUT_AUDIO, INPUT_SIDECHAIN, InputDesc, OUTPUT_DRY, OUTPUT_MAIN, OUTPUT_WET, OutputDesc,
    ParamDesc, PluginDescriptor, SignalRole, Unit, align, compressor, delay, descriptor, eq,
    expander, generator, limiter, reverb,
};
pub use self::dynamics::{Detector, EnvelopeFollower, compressor_out_db, expander_out_db};

/// The number of channels a signal can carry, matching the mixer's own limit.
pub use api::MAX_CHANNELS;

/// The most inputs any plugin declares.
///
/// A plugin's main audio is input `0`; anything beyond that is a send. Today
/// that is only the dynamics plugins' sidechain, so two is enough. Raising it
/// is a matter of widening the array, not of changing any signature.
pub const MAX_INPUTS: usize = 2;

/// The most outputs any plugin declares.
///
/// A plugin's main audio is output `0`, the block it was handed, processed in
/// place; anything beyond that is a tap a host may patch elsewhere. Today that
/// is only the reverb's dry and wet, so three is enough. Raising it is a matter
/// of widening the array, not of changing any signature.
pub const MAX_OUTPUTS: usize = 3;

/// The level, in decibels, at which a signal is treated as silence.
///
/// Amplitudes are converted to decibels all over this crate, and the conversion
/// has no answer at zero. Clamping there keeps a detector's output finite and
/// keeps a curve drawable at its left edge.
///
/// **The same floor the fader bottoms out at** (`api::fader::FADER_SILENCE_DB`),
/// and it has to be: a fader whose travel reached below the level this treats as
/// zero would be a fader with a stretch at the bottom that sets one gain and
/// reports another. It is written as a literal because `api` is what this crate
/// is built on and cannot be read the other way round; the assert below is what
/// makes the pair one number rather than two that agree today.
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
///
/// A gain parameter that reaches all the way down to [`SILENCE_DB`] spends most
/// of its range on cuts nobody dials in by ear. The browser gives everything
/// below this line a small, fixed share of a slider's travel, so deepening a
/// range costs the useful region none of the resolution it had.
pub const DEEP_CUT_DB: f32 = -30.0;

/// The ratio at which a dynamics curve stops being a slope and is a step, which
/// is what an expander at the top of its travel is: a gate.
///
/// **A finite number, because a parameter is stored as one** —
/// `ParamDesc::decode` answers the default for anything that is not finite, and
/// a slider has to be able to land on it. It does not need to be an infinity to
/// behave as one: at a thousand to one, a signal a seventh of a decibel under
/// the threshold is already at the floor [`SILENCE_DB`] puts under everything,
/// and every position of the control below this one is a real ratio. What
/// naming it buys is that the curve and the *reading* say so — a step rather
/// than a slope too steep to draw, and `∞:1` rather than a number nobody chose.
///
/// A ratio control is laid out in *slope* (`1 / ratio`), which is what puts this
/// at the end of the travel rather than filling nine tenths of it; see
/// `web::param::to_slider`.
pub const INFINITE_RATIO: f32 = 1000.0;

/// `20 / log2(10)`, for expressing a base-10 decibel conversion in base 2.
const DB_PER_LOG2: f32 = 6.020_6;
/// The inverse: `log2(10) / 20`.
const LOG2_PER_DB: f32 = 0.166_096_4;

/// A linear amplitude as decibels, floored at [`SILENCE_DB`].
///
/// Expressed in base 2 rather than base 10. A dynamics processor converts to
/// decibels and back for *every sample* that its curve actually acts on, and
/// `log2`/`exp2` are what the hardware and the libm are built around. `powf`
/// in particular has to handle arbitrary bases and their edge cases, which is
/// work this conversion never needs.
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
    ///
    /// Not bit for bit: scaling by `log2(10)/20` in single precision rounds, and
    /// `exp2` then amplifies that by `ln 2`, so the two differ by a few parts in
    /// ten million at the extremes of the range. That is about `1e-5` dB, five
    /// orders of magnitude below the resolution any meter displays, and far
    /// below the least significant bit of any sample format, so the bound here
    /// is set to what the arithmetic actually delivers rather than pretending it
    /// is exact.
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
