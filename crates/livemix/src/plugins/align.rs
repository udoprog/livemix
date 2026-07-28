//! A plain time offset, for aligning one source against another.
//!
//! There is no mix and no feedback here: what goes in comes out, later. That is
//! the whole plugin, and it is deliberately not a mode of the echo — an
//! alignment is a correction, set once against a distance and then left alone,
//! and burying it among repeats and damping would make a measurement look like
//! an effect.
//!
//! The delay is the *same* on every channel. A per-channel offset would be a
//! different tool, and one that quietly ruins the stereo image of anything it is
//! put across.

use std::collections::BTreeMap;

use api::{ConfigValue, MAX_CHANNELS, PluginKind};
use dsp::descriptor::align as param;

use super::delay_line::{Delay, delay_samples, memory_for};
use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting};

pub(super) struct Align {
    /// How far back to read, in samples.
    delay: usize,
    lines: [Delay; MAX_CHANNELS],
}

impl Default for Align {
    fn default() -> Self {
        Self {
            delay: 0,
            lines: std::array::from_fn(|_| Delay::new(memory_for(param::MAX_DELAY_MS))),
        }
    }
}

impl Plugin for Align {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, ConfigValue>, ctx: &Ctx) {
        let ms = setting(PluginKind::Align, settings, param::DELAY);

        self.delay = delay_samples(ms, ctx.rate, self.lines[0].longest());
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
        let delay = self.delay;

        for channel in 0..channels {
            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            let line = &mut self.lines[channel];

            for sample in block.iter_mut() {
                *sample = line.step(*sample, delay);
            }
        }
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{ConfigValue, PluginKind};
    use dsp::descriptor::align as param;

    use super::{Align, Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin};

    const RATE: f32 = 48_000.0;

    fn configured(ms: f32) -> Align {
        let descriptor = dsp::descriptor(PluginKind::Align);
        let mut settings: BTreeMap<ConfigKey, ConfigValue> = BTreeMap::new();

        settings.insert(
            descriptor.params[param::DELAY].key.parse().unwrap(),
            descriptor.params[param::DELAY].encode(ms),
        );

        let mut align = Align::default();
        align.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );
        align
    }

    fn run(align: &mut Align, input: &[f32]) -> Vec<f32> {
        let mut buffer = input.to_vec();
        let mut blocks = Blocks::new(std::iter::once(buffer.as_mut_slice()));

        align.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &Ctx {
                rate: RATE,
                frames: input.len(),
            },
            &mut Levels::default(),
        );

        buffer
    }

    #[test]
    fn no_delay_is_the_signal_itself() {
        // Not "close to": an alignment set to nothing is a slot that costs
        // neither a sample of latency nor a multiply.
        let mut align = configured(0.0);
        let input: Vec<f32> = (0..64).map(|i| i as f32).collect();

        assert_eq!(run(&mut align, &input), input);
    }

    #[test]
    fn a_delay_moves_the_signal_by_exactly_that_many_samples() {
        // 1 ms at 48 kHz is 48 samples, and the point of an alignment delay is
        // that it is exactly the number asked for rather than approximately it.
        let mut align = configured(1.0);

        let mut input = vec![0.0f32; 128];
        input[0] = 1.0;

        let out = run(&mut align, &input);

        assert_eq!(out[48], 1.0, "impulse did not land 48 samples late");

        for (index, sample) in out.iter().enumerate() {
            if index != 48 {
                assert_eq!(*sample, 0.0, "stray energy at {index}");
            }
        }
    }

    #[test]
    fn the_delay_carries_across_block_boundaries() {
        // The line is the plugin's memory, so a signal that entered near the end
        // of one block has to come back out in the next one.
        let mut align = configured(1.0);

        let mut first = vec![0.0f32; 32];
        first[0] = 1.0;

        let out = run(&mut align, &first);
        assert!(out.iter().all(|s| *s == 0.0), "impulse arrived too early");

        let second = vec![0.0f32; 32];
        let out = run(&mut align, &second);
        assert_eq!(out[16], 1.0, "impulse was lost between blocks");
    }
}
