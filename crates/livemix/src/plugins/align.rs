//! A plain time offset, for aligning one source against another.
//!
//! There is no mix and no feedback here: what goes in comes out, later. That is
//! the whole plugin, and it is deliberately not a mode of the echo: an
//! alignment is a correction, set once against a distance and then left alone,
//! and burying it among repeats and damping would make a measurement look like
//! an effect.
//!
//! The delay is the *same* on every channel. A per-channel offset would be a
//! different tool, and one that quietly ruins the stereo image of anything it is
//! put across.

use std::collections::BTreeMap;

use api::{Global, MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::align as param;

use super::delay_line::{Delay, delay_samples, memory_for};
use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting};

pub(super) struct Align {
    lines: [Delay; MAX_CHANNELS],
}

impl Default for Align {
    fn default() -> Self {
        Self {
            lines: std::array::from_fn(|_| Delay::new(memory_for(param::MAX_DELAY_MS))),
        }
    }
}

impl Plugin for Align {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value<Global>>, ctx: &Ctx) {
        let ms = setting(PluginKind::Align, settings, param::DELAY);

        // An offset is the whole of this plugin, so `Delay` holding it is the
        // whole of its parameter handling too: a correction that is moved while
        // signal is flowing crossfades to where it has been put rather than
        // splicing the signal at the block boundary. It is *taken* the first
        // time, so an alignment is exactly the measurement it says from the
        // first sample.
        for line in &mut self.lines {
            let samples = delay_samples(ms, ctx.rate, line.longest());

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

        for channel in 0..channels {
            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            let line = &mut self.lines[channel];

            for sample in block.iter_mut() {
                *sample = line.step(*sample);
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

    use api::{Global, PluginKind, Value};
    use dsp::descriptor::align as param;

    use super::{Align, Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin};

    const RATE: f32 = 48_000.0;

    fn set_delay(align: &mut Align, ms: f32) {
        let descriptor = dsp::descriptor(PluginKind::Align);
        let mut settings: BTreeMap<ConfigKey, Value<Global>> = BTreeMap::new();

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
    fn a_moved_alignment_crossfades_rather_than_splicing() {
        // There is no mix here and no feedback, so a moved offset has nowhere to
        // hide: spliced, the step lands in the middle of the signal itself.
        let mut align = configured(1.0);

        // Slow enough that the signal's own step from one sample to the next is
        // tiny, which is what makes a read jumping to a different part of it
        // unmistakable.
        let wave = |phase: usize, frames: usize| -> Vec<f32> {
            (0..frames)
                .map(|frame| (((phase + frame) as f32) * 0.01).sin() * 0.5)
                .collect()
        };

        let mut worst = 0.0f32;
        let mut previous = 0.0f32;
        let mut phase = 0;

        for block in 0..8 {
            // Two milliseconds further back, part way through: about a radian of
            // phase, so a splice would step by something like a fifth of full
            // scale.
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

        // The signal climbs by 0.005 a sample of its own accord, and spreading
        // the move over the crossfade adds a small fraction of that.
        assert!(worst < 0.01, "the alignment stepped by {worst}");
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
