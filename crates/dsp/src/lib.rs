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
    ParamDesc, PluginDescriptor, SignalRole, Unit, compressor, descriptor, eq, expander, reverb,
};
pub use self::dynamics::{Detector, EnvelopeFollower, compressor_out_db, expander_out_db};

/// The number of channels a signal can carry, matching the mixer's own limit.
pub use api::MAX_CHANNELS;

/// The most inputs any plugin declares.
///
/// A plugin's main audio is input `0`; anything beyond that is a send. Today
/// that is only the dynamics plugins' sidechain, so two is enough — raising it
/// is a matter of widening the array, not of changing any signature.
pub const MAX_INPUTS: usize = 2;

/// The most outputs any plugin declares.
///
/// A plugin's main audio is output `0` — the block it was handed, processed in
/// place; anything beyond that is a tap a host may patch elsewhere. Today that is
/// only the reverb's dry and wet, so three is enough — raising it is a matter of
/// widening the array, not of changing any signature.
pub const MAX_OUTPUTS: usize = 3;

/// The level, in decibels, at which a signal is treated as silence.
///
/// Amplitudes are converted to decibels all over this crate, and the conversion
/// has no answer at zero. Clamping there keeps a detector's output finite and
/// keeps a curve drawable at its left edge.
pub const SILENCE_DB: f32 = -120.0;

/// The level below which a gain is no longer being adjusted but switched off.
///
/// A gain parameter that reaches all the way down to [`SILENCE_DB`] spends most
/// of its range on cuts nobody dials in by ear. The browser gives everything
/// below this line a small, fixed share of a slider's travel, so deepening a
/// range costs the useful region none of the resolution it had.
pub const DEEP_CUT_DB: f32 = -30.0;

/// A linear amplitude as decibels, floored at [`SILENCE_DB`].
#[inline]
pub fn to_db(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        return SILENCE_DB;
    }

    (20.0 * amplitude.log10()).max(SILENCE_DB)
}

/// Decibels as a linear amplitude. The inverse of [`to_db`] above the floor.
#[inline]
pub fn from_db(db: f32) -> f32 {
    if db <= SILENCE_DB {
        return 0.0;
    }

    10f32.powf(db / 20.0)
}
