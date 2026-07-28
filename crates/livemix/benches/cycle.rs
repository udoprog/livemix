//! Whole-cycle benchmarks: `Processor::process` driven over the synthetic
//! transport, with no PipeWire graph involved.
//!
//! This is the number that decides whether an optimization stays. The kernel
//! microbenchmarks explain a result; this one measures the thing the mixer
//! actually does per quantum.
//!
//! Build with the same profile as the binary. The workspace sets
//! `lto = "thin"` and `codegen-units = 1` precisely so the livemix/dsp/api
//! kernels inline together, and a bench built any other way measures a
//! different program.

use api::{Insertion, Kind, PluginKind};
use livemix::bench::{Rig, Target};

fn main() {
    divan::main();
}

/// What, beyond the mix itself, each target carries.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    /// Just the mix: faders, routing, meters.
    Bare,
    /// Every target's filter bank running, as an open analyzer view does.
    Analyzers,
    /// A transparent plugin either side of every fader, so the chains are
    /// active and the signals around them are materialized.
    Plugins,
    /// Both.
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

    // Something other than silence, so nothing is short-circuited as idle.
    let block: Vec<f32> = (0..duration)
        .map(|i| ((i as f32) / duration as f32) - 0.5)
        .collect();

    for input in 0..inputs {
        rig.feed(input, &block);
    }

    rig
}

/// Cycles to run before measuring.
///
/// The first cycle through a fresh rig is not representative: it designs every
/// plugin's filters, builds the analyzer's coefficient bank and clears its
/// state, and grows each channel accumulator to the quantum. All of that is
/// once-per-configuration work the control plane pays, and measuring it instead
/// of the steady state overstates a loaded cycle by an order of magnitude.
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
///
/// This is the shape a real desk tends to have, and the one that exposes work
/// proportional to the *size* of the routing matrix rather than to the number of
/// routes actually carrying signal.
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
///
/// The `plugins` case above measures the chain machinery with a transparent
/// plugin; this measures the biquad cascade itself, which is what a loaded desk
/// really pays. The argument is engaged bands per equalizer.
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
///
/// Their defaults all engage on the benchmark signal, so this measures each
/// plugin's real work rather than a bypassed slot.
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

/// The trivial path, as a floor: one source, one bus, one destination.
#[divan::bench]
fn minimal(bencher: divan::Bencher) {
    bencher
        .with_inputs(|| warm(rig(1, 1, 1, 128)))
        .bench_local_refs(|rig| rig.cycle().expect("cycle"));
}

/// What the analyzers and the plugin chains each cost on top of the bare mix.
///
/// The bare figure is the floor; anything the optimization work does to the
/// filter bank or to a chain shows up as the gap between these.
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
