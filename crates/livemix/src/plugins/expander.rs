//! A downward expander, which at high ratios is a noise gate.

use std::collections::BTreeMap;

use api::{PluginKind, Value};
use dsp::descriptor::expander as param;
use dsp::{Detector, KeyBand};

use super::dynamics::{Config, Curve, Shaper, time_coeff, time_samples};
use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting};

#[derive(Default)]
pub(super) struct Expander {
    config: Config,
    shaper: Shaper,
}

impl Plugin for Expander {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Expander, settings, index);

        self.config = Config {
            curve: Curve::Expander {
                threshold: get(param::THRESHOLD),
                // The switch beside the slider, resolved where both ends
                // resolve it: what the shaper is handed is a ratio, not a
                // ratio and a question about it.
                ratio: param::ratio_of(get(param::RATIO), get(param::GATE) >= 0.5),
                knee: get(param::KNEE),
                range: get(param::RANGE),
            },
            attack: time_coeff(get(param::ATTACK), ctx),
            release: time_coeff(get(param::RELEASE), ctx),
            // Hold is what keeps a gate from chattering on a signal sitting at
            // its threshold, and is why an expander needs it where a compressor
            // does not.
            hold: time_samples(get(param::HOLD), ctx),
            // Hysteresis is the other half of the same answer, and the half a
            // hold cannot give: a level parked on the threshold outlasts any
            // time, and only a second, lower threshold gets it back off.
            hysteresis: get(param::HYSTERESIS),
            makeup: dsp::from_db(get(param::MAKEUP)),
            detector: Detector::from_index(get(param::DETECTOR).round().max(0.0) as u32),
            linked: get(param::STEREO_LINK) >= 0.5,
            // Two controls resolving to one thing the audio thread is handed,
            // decided here where the rate is known rather than per sample.
            key: KeyBand::new(ctx.rate, get(param::KEY_LOW_CUT), get(param::KEY_HIGH_CUT)),
        };
    }

    fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        aux: &Aux<'_>,
        _: &mut Outs<'_>,
        ctx: &Ctx,
        levels: &mut Levels,
    ) {
        self.shaper.process(&self.config, audio, aux, ctx, levels);
    }

    fn reset(&mut self) {
        self.shaper.reset();
    }
}
