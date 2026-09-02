//! A downward expander, which at high ratios is a noise gate.

use std::collections::BTreeMap;

use api::{PluginKind, Value};
use dsp::descriptor::expander as param;
use dsp::{Detector, KeyBand};

use super::dynamics::{Config, Curve, Shaper, time_coeff, time_samples};
use super::{
    Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting, setting_bool, setting_i64,
};

#[derive(Default)]
pub(super) struct Expander {
    config: Config,
    shaper: Shaper,
}

impl Plugin for Expander {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Expander, settings, index);
        let get_i64 = |index| setting_i64(PluginKind::Expander, settings, index);
        let get_bool = |index| setting_bool(PluginKind::Expander, settings, index);

        self.config = Config {
            curve: Curve::Expander {
                threshold: get(param::THRESHOLD),
                ratio: param::ratio_of(get(param::RATIO), get_bool(param::GATE)),
                knee: get(param::KNEE),
                range: get(param::RANGE),
            },
            attack: time_coeff(get(param::ATTACK), ctx),
            release: time_coeff(get(param::RELEASE), ctx),
            hold: time_samples(get(param::HOLD), ctx),
            hysteresis: get(param::HYSTERESIS),
            makeup: dsp::from_db(get(param::MAKEUP)),
            detector: Detector::from_index(get_i64(param::DETECTOR).max(0) as u32),
            linked: get_bool(param::STEREO_LINK),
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
