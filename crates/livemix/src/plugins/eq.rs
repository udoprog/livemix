//! A parametric equalizer: a high-pass, a low-pass, and as many bells or
//! shelves as have been asked for.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::eq;
use dsp::{BandShape, Biquad, Coeffs, Pass};

use super::{
    Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting, setting_bool, setting_i64,
};

/// Where the high-pass's sections sit.
const HIGHPASS: usize = 0;

/// Where the low-pass's sit.
const LOWPASS: usize = HIGHPASS + eq::MAX_STAGES;

/// Where the bands begin.
const BANDS: usize = LOWPASS + eq::MAX_STAGES;

/// How many frames each section runs before handing on to the next. Each
/// section is a serial recurrence, so running one over a whole block leaves the
/// sections after it idle; short runs let them overlap.
const CHUNK: usize = 16;

/// Both pass filters at their steepest, and one section per band the equalizer
/// could be given.
const SECTIONS: usize = BANDS + eq::MAX_BANDS;

pub(super) struct Eq {
    filters: [[Biquad; MAX_CHANNELS]; SECTIONS],
    coeffs: [Coeffs; SECTIONS],
    active_sections: [usize; SECTIONS],
    active_len: usize,
    output_gain: f32,
}

impl Default for Eq {
    fn default() -> Self {
        Self {
            filters: [[Biquad::default(); MAX_CHANNELS]; SECTIONS],
            coeffs: [Coeffs::BYPASS; SECTIONS],
            active_sections: [0; SECTIONS],
            active_len: 0,
            output_gain: 1.0,
        }
    }
}

impl Plugin for Eq {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let previously_active = self.coeffs.map(|coeffs| coeffs != Coeffs::BYPASS);
        let get = |index| setting(PluginKind::Eq, settings, index);
        let get_i64 = |index| setting_i64(PluginKind::Eq, settings, index);
        let get_bool = |index| setting_bool(PluginKind::Eq, settings, index);
        let rate = ctx.rate.max(1.0);

        let stages = |enabled, slope| {
            if get_bool(enabled) {
                eq::stages(get_i64(slope))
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

        let bands = eq::bands(get_i64(eq::BAND_COUNT));

        for band in 0..eq::MAX_BANDS {
            let field = |field: usize| get(eq::band(band, field));
            let field_i64 = |field: usize| get_i64(eq::band(band, field));
            let field_bool = |field: usize| get_bool(eq::band(band, field));

            self.coeffs[BANDS + band] = if band < bands && field_bool(eq::BAND_ENABLED) {
                Coeffs::band(
                    BandShape::from_index(field_i64(eq::BAND_TYPE)),
                    rate,
                    field(eq::BAND_FREQ),
                    field(eq::BAND_Q),
                    field(eq::BAND_GAIN),
                )
            } else {
                Coeffs::BYPASS
            };
        }

        self.active_len = 0;

        for (section, &was_active) in previously_active.iter().enumerate() {
            if self.coeffs[section] != Coeffs::BYPASS {
                self.active_sections[self.active_len] = section;
                self.active_len += 1;
            } else if was_active {
                for filter in &mut self.filters[section] {
                    filter.reset();
                }
            }
        }

        self.output_gain = dsp::from_db(get(eq::OUTPUT_GAIN));
    }

    fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        _: &Aux<'_>,
        _: &mut Outs<'_>,
        _: &Ctx,
        _: &mut Levels,
    ) {
        let channels = audio.channels().min(MAX_CHANNELS);
        let output_gain = self.output_gain;

        if channels == 2
            && let Some((left, right)) = audio.pair_mut()
        {
            for (left, right) in left.chunks_mut(CHUNK).zip(right.chunks_mut(CHUNK)) {
                for &section in &self.active_sections[..self.active_len] {
                    Biquad::process_block_pair(
                        &mut self.filters[section],
                        &self.coeffs[section],
                        left,
                        right,
                    );
                }
            }

            if output_gain != 1.0 {
                for (a, b) in left.iter_mut().zip(right) {
                    *a *= output_gain;
                    *b *= output_gain;
                }
            }

            return;
        }

        for channel in 0..channels {
            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            for chunk in block.chunks_mut(CHUNK) {
                for &section in &self.active_sections[..self.active_len] {
                    self.filters[section][channel].process_block(&self.coeffs[section], chunk);
                }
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::eq as param;
    use dsp::{Coeffs, descriptor};

    use super::{Aux, BANDS, Blocks, ConfigKey, Ctx, Eq, Levels, Outs, Plugin, SECTIONS};

    const RATE: f32 = 48_000.0;

    fn set(settings: &mut BTreeMap<ConfigKey, Value>, index: usize, value: f32) {
        let descriptor = descriptor(PluginKind::Eq)
            .param(index)
            .expect("valid EQ parameter index");
        settings.insert(
            descriptor.key.parse().expect("canonical descriptor key"),
            descriptor.encode(value),
        );
    }

    fn enabled_band() -> BTreeMap<ConfigKey, Value> {
        let mut settings = BTreeMap::new();
        set(&mut settings, param::band(0, param::BAND_ENABLED), 1.0);
        set(&mut settings, param::band(0, param::BAND_GAIN), 12.0);
        settings
    }

    fn configure(eq: &mut Eq, settings: &BTreeMap<ConfigKey, Value>, frames: usize) {
        eq.reconfigure(settings, &Ctx { rate: RATE, frames });
    }

    fn process(eq: &mut Eq, left: &mut [f32], right: &mut [f32]) {
        assert_eq!(left.len(), right.len());

        let ctx = Ctx {
            rate: RATE,
            frames: left.len(),
        };
        let mut blocks = Blocks::new([left, right].into_iter());
        eq.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &ctx,
            &mut Levels::default(),
        );
    }

    #[test]
    fn all_bypassed_sections_are_exact_identity() {
        let mut eq = Eq::default();
        let mut left = vec![-1.0, -0.25, 0.0, 0.5, 1.0];
        let mut right = vec![0.75, -0.5, 0.25, 0.0, -1.0];
        let expected_left = left.clone();
        let expected_right = right.clone();

        configure(&mut eq, &BTreeMap::new(), left.len());
        assert_eq!(eq.active_len, 0);

        process(&mut eq, &mut left, &mut right);

        assert_eq!(left, expected_left);
        assert_eq!(right, expected_right);
    }

    #[test]
    fn inactive_sections_are_not_evaluated() {
        let mut eq = Eq::default();
        configure(&mut eq, &BTreeMap::new(), 4);
        assert_eq!(eq.active_len, 0);

        let inactive = SECTIONS - 1;
        let poison = Coeffs::low_pass(RATE, 1_000.0, 1.0);
        eq.filters[inactive][0].process(&poison, 1.0);

        let mut probe = eq.filters[inactive][0];
        assert_ne!(probe.process(&Coeffs::BYPASS, 0.0), 0.0);

        let mut left = vec![0.0; 4];
        let mut right = vec![0.0; 4];
        process(&mut eq, &mut left, &mut right);

        assert_eq!(left, vec![0.0; 4]);
        assert_eq!(right, vec![0.0; 4]);
    }

    #[test]
    fn output_gain_scales_every_channel_without_active_sections() {
        let mut settings = BTreeMap::new();
        set(&mut settings, param::OUTPUT_GAIN, 6.0);

        let mut eq = Eq::default();
        let mut left = vec![-0.5, 0.25, 1.0];
        let mut right = vec![0.125, -0.75, 0.5];
        let gain = dsp::from_db(6.0);
        let expected_left: Vec<_> = left.iter().map(|sample| sample * gain).collect();
        let expected_right: Vec<_> = right.iter().map(|sample| sample * gain).collect();

        configure(&mut eq, &settings, left.len());
        assert_eq!(eq.active_len, 0);

        process(&mut eq, &mut left, &mut right);

        assert_eq!(left, expected_left);
        assert_eq!(right, expected_right);
    }

    #[test]
    fn filter_state_is_isolated_per_channel() {
        let settings = enabled_band();
        let mut eq = Eq::default();
        let mut left = vec![0.0; 64];
        let mut right = vec![0.0; 64];
        left[0] = 1.0;

        configure(&mut eq, &settings, left.len());
        assert_eq!(eq.active_sections[..eq.active_len], [BANDS]);

        process(&mut eq, &mut left, &mut right);
        assert!(left.iter().any(|&sample| sample != 0.0));
        assert!(right.iter().all(|&sample| sample == 0.0));

        left.fill(0.0);
        process(&mut eq, &mut left, &mut right);
        assert!(left.iter().any(|&sample| sample != 0.0));
        assert!(right.iter().all(|&sample| sample == 0.0));
    }

    #[test]
    fn disabling_a_section_resets_it_before_reenable() {
        let mut settings = enabled_band();
        let mut eq = Eq::default();
        let mut left = vec![0.0; 64];
        let mut right = vec![0.0; 64];
        left[0] = 1.0;
        right[0] = -0.5;

        configure(&mut eq, &settings, left.len());
        process(&mut eq, &mut left, &mut right);

        set(&mut settings, param::band(0, param::BAND_ENABLED), 0.0);
        configure(&mut eq, &settings, left.len());
        assert_eq!(eq.active_len, 0);

        set(&mut settings, param::band(0, param::BAND_ENABLED), 1.0);
        configure(&mut eq, &settings, left.len());

        left.fill(0.0);
        right.fill(0.0);
        process(&mut eq, &mut left, &mut right);

        assert!(left.iter().all(|&sample| sample == 0.0));
        assert!(right.iter().all(|&sample| sample == 0.0));
    }
}
