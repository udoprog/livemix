//! A compressor with a soft knee.

use std::collections::BTreeMap;

use api::{PluginKind, Value};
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
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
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
            // the level allows, and one threshold decides both ways.
            hold: 0,
            hysteresis: 0.0,
            makeup: dsp::from_db(get(param::MAKEUP)),
            detector: Detector::from_index(get(param::DETECTOR).round().max(0.0) as u32),
            linked: get(param::STEREO_LINK) >= 0.5,
            // No key filter here yet: a sidechain high pass is as standard on a
            // compressor as on a gate, but it is not what this change is.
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
