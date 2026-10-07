//! Whole-cycle benchmarks: `Processor::process` driven over the synthetic
//! transport, with no PipeWire graph involved.

use std::collections::BTreeMap;

use api::{ChainPorts, ChannelMap, Direction, Insertion, Kind, PluginId, PluginKey, PluginKind};
use livemix::bench::{Rig, Target};

fn main() {
    divan::main();
}

/// What, beyond the mix itself, each target carries.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Bare,
    Analyzers,
    Plugins,
    Both,
}

/// Build `inputs` stereo sources feeding `buses` stereo buses, each delivered to
/// every one of `outputs` stereo ports.
fn rig(inputs: usize, buses: usize, outputs: usize, duration: usize) -> Rig {
    build(inputs, buses, outputs, duration, Load::Bare)
}

fn build(inputs: usize, buses: usize, outputs: usize, duration: usize, load: Load) -> Rig {
    let mut builder = Rig::builder().duration(duration);

    for _ in 0..inputs {
        builder = builder.input(Kind::Stereo);
    }

    for _ in 0..buses {
        builder = builder.bus(Kind::Stereo);
    }

    for _ in 0..outputs {
        builder = builder.output(Kind::Stereo);
    }

    for input in 0..inputs {
        for bus in 0..buses {
            builder = builder.route(input, bus);
        }
    }

    for bus in 0..buses {
        for output in 0..outputs {
            builder = builder.send(bus, output);
        }
    }

    if matches!(load, Load::Analyzers | Load::Both) {
        for input in 0..inputs {
            builder = builder.analyze(Target::Input(input));
        }

        for bus in 0..buses {
            builder = builder.analyze(Target::Bus(bus));
        }

        for output in 0..outputs {
            builder = builder.analyze(Target::Output(output));
        }
    }

    if matches!(load, Load::Plugins | Load::Both) {
        for input in 0..inputs {
            builder = builder
                .plugin(Target::Input(input), Insertion::PreFader)
                .plugin(Target::Input(input), Insertion::PostFader);
        }

        for bus in 0..buses {
            builder = builder.plugin(Target::Bus(bus), Insertion::PostFader);
        }

        for output in 0..outputs {
            builder = builder.plugin(Target::Output(output), Insertion::PostFader);
        }
    }

    let mut rig = builder.build();

    let block: Vec<f32> = (0..duration)
        .map(|i| ((i as f32) / duration as f32) - 0.5)
        .collect();

    for input in 0..inputs {
        rig.feed(input, &block);
    }

    rig
}

/// Cycles to run before measuring.
const WARM: usize = 8;

fn warm(mut rig: Rig) -> Rig {
    for _ in 0..WARM {
        rig.cycle().expect("cycle");
    }

    rig
}

/// The shape of a modest live rig, at the quantum most graphs settle on.
#[divan::bench(args = [64, 128, 256, 512])]
fn quantum(bencher: divan::Bencher, duration: usize) {
    bencher
        .with_inputs(|| warm(rig(8, 4, 4, duration)))
        .bench_local_refs(|rig| rig.cycle().expect("cycle"));
}

/// How the cycle scales with the number of sources, which is the term that
/// multiplies through the route loop.
#[divan::bench(args = [1, 4, 8, 16, 32])]
fn inputs(bencher: divan::Bencher, inputs: usize) {
    bencher
        .with_inputs(|| warm(rig(inputs, 4, 4, 128)))
        .bench_local_refs(|rig| rig.cycle().expect("cycle"));
}

/// How it scales with buses, each of which is a separate mix and strip.
#[divan::bench(args = [1, 2, 4, 8, 16])]
fn buses(bencher: divan::Bencher, buses: usize) {
    bencher
        .with_inputs(|| warm(rig(8, buses, 4, 128)))
        .bench_local_refs(|rig| rig.cycle().expect("cycle"));
}

/// A wide but sparsely routed rig: many sources, each feeding one bus rather
/// than all of them.
#[divan::bench(args = [8, 16, 32, 64])]
fn sparse(bencher: divan::Bencher, inputs: usize) {
    bencher
        .with_inputs(|| {
            let mut builder = Rig::builder().duration(128);

            for _ in 0..inputs {
                builder = builder.input(Kind::Stereo);
            }

            for _ in 0..4 {
                builder = builder.bus(Kind::Stereo);
            }

            for _ in 0..4 {
                builder = builder.output(Kind::Stereo);
            }

            for input in 0..inputs {
                builder = builder.route(input, input % 4);
            }

            for bus in 0..4 {
                builder = builder.send(bus, bus);
            }

            let mut rig = builder.build();
            let block: Vec<f32> = (0..128).map(|i| (i as f32 / 128.0) - 0.5).collect();

            for input in 0..inputs {
                rig.feed(input, &block);
            }

            warm(rig)
        })
        .bench_local_refs(|rig| rig.cycle().expect("cycle"));
}

/// What a channel strip costs once its equalizer is actually filtering.
#[divan::bench(args = [1, 2, 4, 8])]
fn eq(bencher: divan::Bencher, bands: usize) {
    bencher
        .with_inputs(|| {
            let mut builder = Rig::builder().duration(128);

            for _ in 0..8 {
                builder = builder.input(Kind::Stereo);
            }

            for _ in 0..4 {
                builder = builder.bus(Kind::Stereo);
            }

            for _ in 0..4 {
                builder = builder.output(Kind::Stereo);
            }

            for input in 0..8 {
                for bus in 0..4 {
                    builder = builder.route(input, bus);
                }

                builder = builder.active_eq(Target::Input(input), Insertion::PostFader, bands);
            }

            for bus in 0..4 {
                for output in 0..4 {
                    builder = builder.send(bus, output);
                }
            }

            let mut rig = builder.build();
            let block: Vec<f32> = (0..128).map(|i| (i as f32 / 128.0) - 0.5).collect();

            for input in 0..8 {
                rig.feed(input, &block);
            }

            warm(rig)
        })
        .bench_local_refs(|rig| rig.cycle().expect("cycle"));
}

/// What a builtin plugin costs on every one of eight inputs.
#[divan::bench(args = [
    PluginKind::Compressor,
    PluginKind::Expander,
    PluginKind::Reverb,
    PluginKind::Generator,
    PluginKind::Limiter,
    PluginKind::Align,
    PluginKind::Delay,
])]
fn builtin(bencher: divan::Bencher, kind: PluginKind) {
    bencher
        .with_inputs(|| {
            let mut builder = Rig::builder().duration(128);

            for _ in 0..8 {
                builder = builder.input(Kind::Stereo);
            }

            for _ in 0..4 {
                builder = builder.bus(Kind::Stereo);
            }

            for _ in 0..4 {
                builder = builder.output(Kind::Stereo);
            }

            for input in 0..8 {
                for bus in 0..4 {
                    builder = builder.route(input, bus);
                }

                builder = builder.builtin(Target::Input(input), Insertion::PostFader, kind);
            }

            for bus in 0..4 {
                for output in 0..4 {
                    builder = builder.send(bus, output);
                }
            }

            let mut rig = builder.build();
            let block: Vec<f32> = (0..128).map(|i| (i as f32 / 128.0) - 0.5).collect();

            for input in 0..8 {
                rig.feed(input, &block);
            }

            warm(rig)
        })
        .bench_local_refs(|rig| rig.cycle().expect("cycle"));
}

/// **A compressor keyed off the reverb before it**, on every one of eight
/// inputs: unkeyed as the floor, off what leaves the reverb, and fed its main
/// or its wet output.
#[divan::bench(args = ["unkeyed", "leaves", "out", "wet"])]
fn keyed_chain(bencher: divan::Bencher, source: &str) {
    let key = match source {
        "leaves" => Some(PluginKey::from_plugin(
            dsp::INPUT_KEY as u8,
            PluginId::new(9_000),
            ChannelMap::AUTO,
        )),
        "out" => Some(PluginKey::from_output(
            dsp::INPUT_KEY as u8,
            PluginId::new(9_000),
            dsp::OUTPUT_MAIN as u8,
            ChannelMap::AUTO,
        )),
        "wet" => Some(PluginKey::from_output(
            dsp::INPUT_KEY as u8,
            PluginId::new(9_000),
            dsp::OUTPUT_WET as u8,
            ChannelMap::AUTO,
        )),
        _ => None,
    };

    bencher
        .with_inputs(|| {
            let mut builder = Rig::builder().duration(128);

            for input in 0..8 {
                builder = builder.input(Kind::Stereo).output(Kind::Stereo);
                builder = builder.direct(input, input);
            }

            let mut rig = builder.build();
            let block: Vec<f32> = (0..128).map(|i| (i as f32 / 128.0) - 0.5).collect();

            for input in 0..8 {
                let keyed = match key {
                    Some(..) => ChainPorts::DEFAULT.join(Direction::Input, dsp::INPUT_KEY, false),
                    None => ChainPorts::DEFAULT,
                };

                rig.attach_chain(
                    Target::Input(input),
                    vec![
                        (
                            PluginKind::Reverb,
                            BTreeMap::new(),
                            Vec::new(),
                            ChainPorts::DEFAULT,
                            true,
                        ),
                        (
                            PluginKind::Compressor,
                            BTreeMap::new(),
                            key.into_iter().collect(),
                            keyed,
                            true,
                        ),
                    ],
                );

                rig.feed(input, &block);
            }

            warm(rig)
        })
        .bench_local_refs(|rig| rig.cycle().expect("cycle"));
}

/// The trivial path, as a floor: one source, one bus, one destination.
#[divan::bench]
fn minimal(bencher: divan::Bencher) {
    bencher
        .with_inputs(|| warm(rig(1, 1, 1, 128)))
        .bench_local_refs(|rig| rig.cycle().expect("cycle"));
}

/// What the analyzers and the plugin chains each cost on top of the bare mix.
#[divan::bench(args = [Load::Bare, Load::Analyzers, Load::Plugins, Load::Both])]
fn load(bencher: divan::Bencher, load: Load) {
    bencher
        .with_inputs(|| warm(build(8, 4, 4, 128, load)))
        .bench_local_refs(|rig| rig.cycle().expect("cycle"));
}

impl core::fmt::Display for Load {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Load::Bare => "bare",
            Load::Analyzers => "analyzers",
            Load::Plugins => "plugins",
            Load::Both => "both",
        })
    }
}
