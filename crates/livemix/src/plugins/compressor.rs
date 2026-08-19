//! A compressor with a soft knee.
//!
//! All the behaviour is in [`super::dynamics`]; what is here is the translation
//! from this plugin's parameters into that behaviour.

use std::collections::BTreeMap;

use api::{Global, PluginKind, Value};
use dsp::Detector;
use dsp::descriptor::compressor as param;

use super::dynamics::{Config, Curve, Shaper, time_coeff};
use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting};

#[derive(Default)]
pub(super) struct Compressor {
    config: Config,
    shaper: Shaper,
}

impl Plugin for Compressor {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value<Global>>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Compressor, settings, index);

        self.config = Config {
            curve: Curve::Compressor {
                threshold: get(param::THRESHOLD),
                ratio: get(param::RATIO),
                knee: get(param::KNEE),
            },
            attack: time_coeff(get(param::ATTACK), ctx),
            release: time_coeff(get(param::RELEASE), ctx),
            // A compressor holds nothing: it is always free to let go as soon as
            // the level allows.
            hold: 0,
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
