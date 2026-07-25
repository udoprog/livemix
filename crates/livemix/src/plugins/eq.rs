//! A parametric equalizer: a high-pass, a low-pass, and six bells or shelves.
//!
//! Every section exists all the time and is simply set to a bypass response when
//! it is switched off, so the inner loop has no branch per band and engaging a
//! band cannot introduce a discontinuity from a section that was not running.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, PluginValue};
use dsp::descriptor::eq;
use dsp::{Biquad, Coeffs};

use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Plugin, setting};

/// The high-pass, the low-pass, and one section per band.
const SECTIONS: usize = eq::BANDS + 2;

/// Where the high-pass sits among the sections.
const HIGHPASS: usize = 0;

/// Where the low-pass sits.
const LOWPASS: usize = 1;

/// Where the bells begin.
const BANDS: usize = 2;

/// The filter shape a band's `type` parameter selects, matching the order of
/// [`dsp::descriptor::eq::TYPES`].
const BAND_BELL: i32 = 0;
const BAND_LOW_SHELF: i32 = 1;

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

        self.coeffs[HIGHPASS] = if get(eq::HIGHPASS_ENABLED) >= 0.5 {
            Coeffs::high_pass(rate, get(eq::HIGHPASS_FREQ), get(eq::HIGHPASS_Q))
        } else {
            Coeffs::BYPASS
        };

        self.coeffs[LOWPASS] = if get(eq::LOWPASS_ENABLED) >= 0.5 {
            Coeffs::low_pass(rate, get(eq::LOWPASS_FREQ), get(eq::LOWPASS_Q))
        } else {
            Coeffs::BYPASS
        };

        for band in 0..eq::BANDS {
            let field = |field: usize| get(eq::band(band, field));

            self.coeffs[BANDS + band] = if field(eq::BAND_ENABLED) >= 0.5 {
                let (freq, gain, q) = (
                    field(eq::BAND_FREQ),
                    field(eq::BAND_GAIN),
                    field(eq::BAND_Q),
                );

                match field(eq::BAND_TYPE).round() as i32 {
                    BAND_BELL => Coeffs::peaking(rate, freq, q, gain),
                    BAND_LOW_SHELF => Coeffs::low_shelf(rate, freq, q, gain),
                    _ => Coeffs::high_shelf(rate, freq, q, gain),
                }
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
