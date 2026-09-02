//! A compressor with a soft knee.

use std::collections::BTreeMap;

use api::{PluginKind, Value};
use dsp::Detector;
use dsp::descriptor::compressor as param;

use super::dynamics::{Config, Curve, Shaper, time_coeff};
use super::{
    Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting, setting_bool, setting_i64,
};

#[derive(Default)]
pub(super) struct Compressor {
    config: Config,
    shaper: Shaper,
}

impl Plugin for Compressor {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Compressor, settings, index);
        let get_i64 = |index| setting_i64(PluginKind::Compressor, settings, index);
        let get_bool = |index| setting_bool(PluginKind::Compressor, settings, index);

        self.config = Config {
            curve: Curve::Compressor {
                threshold: get(param::THRESHOLD),
                ratio: get(param::RATIO),
                knee: get(param::KNEE),
            },
            attack: time_coeff(get(param::ATTACK), ctx),
            release: time_coeff(get(param::RELEASE), ctx),
            hold: 0,
            hysteresis: 0.0,
            makeup: dsp::from_db(get(param::MAKEUP)),
            detector: Detector::from_index(get_i64(param::DETECTOR).max(0) as u32),
            linked: get_bool(param::STEREO_LINK),
            key: dsp::KeyBand::default(),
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
