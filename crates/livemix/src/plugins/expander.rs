//! A downward expander, which at high ratios is a noise gate.
//!
//! Shares everything but its curve and its hold time with the compressor; see
//! [`super::dynamics`].

use std::collections::BTreeMap;

use api::{Global, PluginKind, Value};
use dsp::Detector;
use dsp::descriptor::expander as param;

use super::dynamics::{Config, Curve, Shaper, time_coeff, time_samples};
use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting};

#[derive(Default)]
pub(super) struct Expander {
    config: Config,
    shaper: Shaper,
}

impl Plugin for Expander {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value<Global>>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Expander, settings, index);

        self.config = Config {
            curve: Curve::Expander {
                threshold: get(param::THRESHOLD),
                ratio: get(param::RATIO),
                knee: get(param::KNEE),
                range: get(param::RANGE),
            },
            attack: time_coeff(get(param::ATTACK), ctx),
            release: time_coeff(get(param::RELEASE), ctx),
            // Hold is what keeps a gate from chattering on a signal sitting at
            // its threshold, and is why an expander needs it where a compressor
            // does not.
            hold: time_samples(get(param::HOLD), ctx),
            makeup: dsp::from_db(get(param::MAKEUP)),
            detector: Detector::from_index(get(param::DETECTOR).round().max(0.0) as u32),
            linked: get(param::STEREO_LINK) >= 0.5,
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
