//! A parametric equalizer: a high-pass, a low-pass, and as many bells or
//! shelves as have been asked for.
//!
//! Every section exists all the time and is simply set to a bypass response when
//! it is switched off, so the inner loop has no branch per band and engaging a
//! band cannot introduce a discontinuity from a section that was not running.
//! That is also what makes the band count and the slopes free to move: adding a
//! band or steepening a filter only changes what a section already running is
//! set to.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, PluginValue};
use dsp::descriptor::eq;
use dsp::{BandShape, Biquad, Coeffs, Pass};

use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Plugin, setting};

/// Where the high-pass's sections sit.
const HIGHPASS: usize = 0;

/// Where the low-pass's sit.
const LOWPASS: usize = HIGHPASS + eq::MAX_STAGES;

/// Where the bands begin.
const BANDS: usize = LOWPASS + eq::MAX_STAGES;

/// Both pass filters at their steepest, and one section per band the equalizer
/// could be given.
const SECTIONS: usize = BANDS + eq::MAX_BANDS;

pub(super) struct Eq {
    /// Delay memory, one section per channel.
    filters: [[Biquad; MAX_CHANNELS]; SECTIONS],
    /// Coefficients, recomputed only when a parameter moves.
    coeffs: [Coeffs; SECTIONS],
    /// The gain applied after the sections, as a linear amplitude.
    output_gain: f32,
}

impl Default for Eq {
    fn default() -> Self {
        Self {
            filters: [[Biquad::default(); MAX_CHANNELS]; SECTIONS],
            coeffs: [Coeffs::BYPASS; SECTIONS],
            output_gain: 1.0,
        }
    }
}

impl Plugin for Eq {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, PluginValue>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Eq, settings, index);
        let rate = ctx.rate.max(1.0);

        // A pass filter is designed across its whole window, so the sections a
        // shallower slope leaves over are neutralized in the same pass. A
        // filter that is switched off asks for no sections at all.
        let stages = |enabled, slope| {
            if get(enabled) >= 0.5 {
                eq::stages(get(slope))
            } else {
                0
            }
        };

        dsp::cascade(
            Pass::High,
            rate,
            get(eq::HIGHPASS_FREQ),
            get(eq::HIGHPASS_Q),
            stages(eq::HIGHPASS_ENABLED, eq::HIGHPASS_SLOPE),
            &mut self.coeffs[HIGHPASS..HIGHPASS + eq::MAX_STAGES],
        );

        dsp::cascade(
            Pass::Low,
            rate,
            get(eq::LOWPASS_FREQ),
            get(eq::LOWPASS_Q),
            stages(eq::LOWPASS_ENABLED, eq::LOWPASS_SLOPE),
            &mut self.coeffs[LOWPASS..LOWPASS + eq::MAX_STAGES],
        );

        let bands = eq::bands(get(eq::BAND_COUNT));

        for band in 0..eq::MAX_BANDS {
            let field = |field: usize| get(eq::band(band, field));

            // A band beyond the count does not exist yet. Its settings are kept
            // rather than cleared, so a band that is removed and added again
            // comes back as it was, but nothing it says reaches the signal.
            self.coeffs[BANDS + band] = if band < bands && field(eq::BAND_ENABLED) >= 0.5 {
                Coeffs::band(
                    BandShape::from_index(field(eq::BAND_TYPE)),
                    rate,
                    field(eq::BAND_FREQ),
                    field(eq::BAND_Q),
                    field(eq::BAND_GAIN),
                )
            } else {
                Coeffs::BYPASS
            };
        }

        self.output_gain = dsp::from_db(get(eq::OUTPUT_GAIN));
    }

    fn process(&mut self, audio: &mut Blocks<'_>, _: &Aux<'_>, _: &Ctx, _: &mut Levels) {
        let channels = audio.channels().min(MAX_CHANNELS);
        let output_gain = self.output_gain;

        for channel in 0..channels {
            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            for (section, coeffs) in self.coeffs.iter().enumerate() {
                // A bypassed section still runs, so its memory stays in step
                // with the signal and switching it in is silent. It is five
                // multiplies that cancel, which is cheaper than the alternative
                // of resetting a filter mid-signal.
                self.filters[section][channel].process_block(coeffs, block);
            }

            if output_gain != 1.0 {
                for s in block.iter_mut() {
                    *s *= output_gain;
                }
            }
        }
    }

    fn reset(&mut self) {
        for section in &mut self.filters {
            for filter in section {
                filter.reset();
            }
        }
    }
}
