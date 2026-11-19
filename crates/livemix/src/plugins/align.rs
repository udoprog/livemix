//! A plain time offset, for aligning one source against another.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::align as param;

use super::delay_line::{Delay, delay_samples, memory_for};
use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, fresh_as, setting};

pub(super) struct Align {
    lines: [Delay; MAX_CHANNELS],
    tail: usize,
}

impl Default for Align {
    fn default() -> Self {
        Self {
            lines: std::array::from_fn(|_| Delay::new(memory_for(param::MAX_DELAY_MS))),
            tail: 0,
        }
    }
}

impl Plugin for Align {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let ms = setting(PluginKind::Align, settings, param::DELAY);

        self.tail = 0;

        for line in &mut self.lines {
            let samples = delay_samples(ms, ctx.rate, line.longest());

            self.tail = self.tail.max(samples);
            line.retarget(samples, ctx.rate);
        }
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

        #[allow(clippy::needless_range_loop)] // indexes several buffers in step
        for channel in 0..channels {
            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            self.lines[channel].process_block(block);
        }
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
    }

    fn reset_from(&mut self, fresh: &mut dyn Plugin) {
        let mut spares = fresh_as::<Self>(fresh).map(|fresh| fresh.lines.iter_mut());

        for line in &mut self.lines {
            line.clear_from(spares.as_mut().and_then(Iterator::next));
        }
    }

    fn tail(&self) -> usize {
        self.tail
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::align as param;

    use super::{Align, Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin};

    const RATE: f32 = 48_000.0;

    fn set_delay(align: &mut Align, ms: f32) {
        let descriptor = dsp::descriptor(PluginKind::Align);
        let mut settings: BTreeMap<ConfigKey, Value> = BTreeMap::new();

        settings.insert(
            descriptor.params[param::DELAY].key.parse().unwrap(),
            descriptor.params[param::DELAY].encode(ms),
        );

        align.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );
    }

    fn configured(ms: f32) -> Align {
        let mut align = Align::default();
        set_delay(&mut align, ms);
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
        let mut align = configured(0.0);
        let input: Vec<f32> = (0..64).map(|i| i as f32).collect();

        assert_eq!(run(&mut align, &input), input);
    }

    #[test]
    fn a_delay_moves_the_signal_by_exactly_that_many_samples() {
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
    fn a_moved_alignment_crossfades_rather_than_splicing() {
        let mut align = configured(1.0);

        let wave = |phase: usize, frames: usize| -> Vec<f32> {
            (0..frames)
                .map(|frame| (((phase + frame) as f32) * 0.01).sin() * 0.5)
                .collect()
        };

        let mut worst = 0.0f32;
        let mut previous = 0.0f32;
        let mut phase = 0;

        for block in 0..8 {
            if block == 2 {
                set_delay(&mut align, 3.0);
            }

            let out = run(&mut align, &wave(phase, 1024));
            phase += 1024;

            for sample in &out {
                if block > 0 {
                    worst = worst.max((sample - previous).abs());
                }

                previous = *sample;
            }
        }

        assert!(worst < 0.01, "the alignment stepped by {worst}");
    }

    #[test]
    fn the_delay_carries_across_block_boundaries() {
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
