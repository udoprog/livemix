//! **What each builtin plugin, and a representative chain, costs alone.** Every
//! arm runs the DSP over blocks of its own through `livemix::bench::Dsp`, with
//! no mixer around it, so the whole-cycle benches in `cycle.rs` are what to
//! read for routing and chain overhead.
//!
//! Each plugin is priced at typical settings and at the settings that cost it
//! most, mono and stereo, at four periods. The counter is frame-channels per
//! block, so divan's throughput inverts to nanoseconds per frame-channel and
//! periods compare directly.
//!
//! Adding, removing, re-enabling and reconfiguring a plugin are priced too, per
//! builtin: what each costs to build, drop or clear, and what the thread that
//! runs the cycle pays for it now that the building and dropping happen
//! elsewhere (`adopt`).
//!
//! Narrow a run by module: `cargo bench -p livemix --features bench --bench
//! plugins -- reverb`.

use api::{PluginKind, Value};
use divan::Bencher;
use divan::counter::ItemsCount;
use livemix::bench::{Adoption, Dsp, Instance};

fn main() {
    divan::main();
}

const RATE: u32 = 48_000;

const PERIODS: [usize; 4] = [64, 128, 256, 1024];

/// Samples per arm. A block is microseconds, so divan times one per sample,
/// and its default of a hundred leaves the median noisy.
const SAMPLES: u32 = 1000;

/// Seconds of signal to run before measuring, so smoothed parameters, envelopes
/// and the pitch search have settled.
const WARM_SECONDS: usize = 1;

/// Which settings an arm runs at, and how many channels wide.
#[derive(Clone, Copy)]
struct Case {
    name: &'static str,
    channels: usize,
}

impl Case {
    const fn mono(name: &'static str) -> Self {
        Self { name, channels: 1 }
    }

    const fn stereo(name: &'static str) -> Self {
        Self { name, channels: 2 }
    }
}

impl core::fmt::Display for Case {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let width = if self.channels == 1 { "mono" } else { "stereo" };
        write!(f, "{}/{width}", self.name)
    }
}

/// A second of something voice-like: a 220 Hz fundamental with its first eight
/// harmonics, swelling between about -14 and -4 dBFS three times a second, so
/// dynamics cross their thresholds and the pitch search has a period to find.
fn singing() -> Vec<f32> {
    (0..RATE as usize)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let tone: f32 = (1..=8)
                .map(|k| (core::f32::consts::TAU * 220.0 * k as f32 * t).sin() / k as f32)
                .sum();
            let swell = 0.35 + 0.25 * (core::f32::consts::TAU * 3.0 * t).sin();
            tone * swell * 0.5
        })
        .collect()
}

/// A key a ducker would hear: a 100 Hz tone pulsing on and off twice a second.
fn pulse() -> Vec<f32> {
    (0..RATE as usize)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let on = if (t * 2.0).fract() < 0.5 { 0.7 } else { 0.0 };
            (core::f32::consts::TAU * 100.0 * t).sin() * on
        })
        .collect()
}

fn real(key: &'static str, value: f64) -> (&'static str, Value) {
    (key, Value::f64(value))
}

fn whole(key: &'static str, value: i64) -> (&'static str, Value) {
    (key, Value::i64(value))
}

fn toggle(key: &'static str, value: bool) -> (&'static str, Value) {
    (key, Value::bool(value))
}

/// Settle `dsp` and measure one block at a time on the same instance, so state
/// carries across iterations as it does on the audio thread.
fn run(bencher: Bencher, frames: usize, channels: usize, mut dsp: Dsp) {
    for _ in 0..(WARM_SECONDS * RATE as usize).div_ceil(frames) {
        dsp.process();
    }

    bencher
        .counter(ItemsCount::new(frames * channels))
        .bench_local(|| {
            dsp.process();
            divan::black_box(dsp.output(0).first().copied());
        });
}

fn fed(frames: usize, channels: usize) -> Dsp {
    let mut dsp = Dsp::new(RATE, frames, channels);
    dsp.feed(&singing());
    dsp
}

/// An equalizer with `bands` bells engaged, alternating cut and boost, and the
/// high and low passes at `slope` where given.
fn bells(bands: usize, slope: Option<i64>) -> Vec<(&'static str, Value)> {
    const BANDS: [(&str, &str); 16] = [
        ("band[0].enabled", "band[0].gain"),
        ("band[1].enabled", "band[1].gain"),
        ("band[2].enabled", "band[2].gain"),
        ("band[3].enabled", "band[3].gain"),
        ("band[4].enabled", "band[4].gain"),
        ("band[5].enabled", "band[5].gain"),
        ("band[6].enabled", "band[6].gain"),
        ("band[7].enabled", "band[7].gain"),
        ("band[8].enabled", "band[8].gain"),
        ("band[9].enabled", "band[9].gain"),
        ("band[10].enabled", "band[10].gain"),
        ("band[11].enabled", "band[11].gain"),
        ("band[12].enabled", "band[12].gain"),
        ("band[13].enabled", "band[13].gain"),
        ("band[14].enabled", "band[14].gain"),
        ("band[15].enabled", "band[15].gain"),
    ];

    let mut settings = vec![whole("bands", bands as i64)];

    for (index, (enabled, gain)) in BANDS.iter().take(bands).enumerate() {
        settings.push(toggle(enabled, true));
        settings.push(real(gain, if index % 2 == 0 { -4.0 } else { 3.0 }));
    }

    settings.push(toggle("highpass.enabled", true));

    if let Some(slope) = slope {
        settings.push(whole("highpass.slope", slope));
        settings.push(toggle("lowpass.enabled", true));
        settings.push(whole("lowpass.slope", slope));
    }

    settings
}

/// The harness alone, restoring the fed signal with no plugin after it: the
/// floor every other arm sits on.
mod floor {
    use super::*;

    #[divan::bench(consts = PERIODS, sample_count = SAMPLES, args = [
        Case::mono("none"),
        Case::stereo("none"),
    ])]
    fn floor<const FRAMES: usize>(bencher: Bencher, case: Case) {
        run(bencher, FRAMES, case.channels, fed(FRAMES, case.channels));
    }
}

/// One arm per case: `$settings` picks the settings for a case's name.
macro_rules! plugin {
    ($module:ident, $kind:expr, $($name:literal => $settings:expr),+ $(,)?) => {
        mod $module {
            use super::*;

            #[divan::bench(consts = PERIODS, sample_count = SAMPLES, args = [$(Case::mono($name), Case::stereo($name)),+])]
            fn $module<const FRAMES: usize>(bencher: Bencher, case: Case) {
                let settings: Vec<(&str, Value)> = match case.name {
                    $($name => $settings,)+
                    _ => Vec::new(),
                };

                run(
                    bencher,
                    FRAMES,
                    case.channels,
                    fed(FRAMES, case.channels).plugin($kind, &settings),
                );
            }
        }
    };
}

plugin!(eq, PluginKind::Eq,
    "typical" => bells(4, None),
    "heaviest" => bells(16, Some(3)),
);

plugin!(compressor, PluginKind::Compressor,
    "typical" => Vec::new(),
    "heaviest" => vec![
        whole("detector", 1),
        real("knee", 24.0),
        real("attack", 0.1),
        real("release", 5.0),
        toggle("stereo-link", false),
    ],
);

plugin!(expander, PluginKind::Expander,
    "typical" => Vec::new(),
    "heaviest" => vec![
        whole("detector", 1),
        real("threshold", -12.0),
        real("hysteresis", 6.0),
        real("key-low-cut", 200.0),
        real("key-high-cut", 6000.0),
        toggle("stereo-link", false),
        toggle("gate", true),
    ],
);

plugin!(reverb, PluginKind::Reverb,
    "typical" => Vec::new(),
    "heaviest" => vec![
        real("predelay", 10_000.0),
        real("size", 100.0),
        real("decay", 10_000.0),
        real("diffusion", 100.0),
        real("mix", 100.0),
    ],
);

plugin!(generator, PluginKind::Generator,
    "sine" => Vec::new(),
    "pink-stereo" => vec![whole("waveform", 5), whole("stereo", 1)],
);

plugin!(limiter, PluginKind::Limiter,
    "typical" => Vec::new(),
    "heaviest" => vec![
        real("threshold", -12.0),
        real("lookahead", 10.0),
        real("release", 5.0),
        toggle("stereo-link", false),
    ],
);

plugin!(align, PluginKind::Align,
    "typical" => vec![real("delay", 5.0)],
    "heaviest" => vec![real("delay", 100_000.0)],
);

plugin!(delay, PluginKind::Delay,
    "typical" => Vec::new(),
    "heaviest" => vec![
        real("time", 100_000.0),
        real("feedback", 100.0),
        real("mix", 100.0),
    ],
);

plugin!(chorus, PluginKind::Chorus,
    "chorus" => Vec::new(),
    "heaviest" => vec![
        whole("voices", 4),
        real("depth", 100.0),
        real("delay", 25.0),
        real("mix", 100.0),
    ],
    "flanger" => vec![whole("effect", 1), real("delay", 2.0), real("feedback", 70.0)],
);

plugin!(phaser, PluginKind::Phaser,
    "typical" => Vec::new(),
    "heaviest" => vec![whole("stages", 5), real("feedback", 90.0), real("mix", 100.0)],
);

plugin!(saturation, PluginKind::Saturation,
    "typical" => Vec::new(),
    "heaviest" => vec![
        whole("curve", 1),
        real("drive", 36.0),
        real("tone", 6.0),
        real("mix", 50.0),
    ],
);

plugin!(stereo_width, PluginKind::StereoWidth,
    "typical" => vec![real("width", 140.0)],
    "heaviest" => vec![real("width", 180.0), real("side.low-cut", 200.0), real("balance", 20.0)],
);

plugin!(position, PluginKind::Position,
    "typical" => vec![real("forward", 2.0), real("left", 1.5)],
    "heaviest" => vec![whole("placement", 1), real("direction", -120.0), real("height", 40.0), real("distance", 6.0)],
);

plugin!(transient, PluginKind::Transient,
    "typical" => vec![real("attack.amount", 40.0), real("sustain.amount", -20.0)],
    "heaviest" => vec![real("attack.amount", 100.0), real("sustain.amount", 100.0), real("mix", 50.0)],
);

plugin!(amplifier, PluginKind::Amplifier,
    "typical" => vec![real("gain", -6.0)],
    "heaviest" => vec![real("gain", 24.0)],
);

plugin!(de_esser, PluginKind::DeEsser,
    "typical" => Vec::new(),
    "heaviest" => vec![real("threshold", -60.0), real("range", 24.0), whole("band", 1)],
);

plugin!(voice, PluginKind::Voice,
    "chipmunk" => vec![whole("voice", 0)],
    "giant" => vec![whole("voice", 1)],
    "demon" => vec![whole("voice", 2)],
    "robot" => vec![whole("voice", 3)],
    "radio" => vec![whole("voice", 4)],
    "underwater" => vec![whole("voice", 5)],
    "alien" => vec![whole("voice", 6)],
);

plugin!(pitch, PluginKind::Pitch,
    "notes" => vec![whole("mode", 0), whole("notes", 3)],
    "hertz" => vec![whole("mode", 1), real("shift", 110.0)],
    "frequency" => vec![whole("mode", 2), real("shift", 110.0)],
);

/// Every builtin by name, for the arms that take one of each.
const KINDS: [&str; 11] = [
    "eq",
    "compressor",
    "expander",
    "reverb",
    "generator",
    "limiter",
    "align",
    "delay",
    "voice",
    "pitch",
    "synth",
];

/// A builtin by name, at the settings that store the most where those differ
/// from its defaults.
fn kind(name: &str) -> (PluginKind, Vec<(&'static str, Value)>) {
    match name {
        "eq" => (PluginKind::Eq, bells(16, Some(3))),
        "compressor" => (PluginKind::Compressor, Vec::new()),
        "expander" => (PluginKind::Expander, Vec::new()),
        "reverb" => (PluginKind::Reverb, Vec::new()),
        "generator" => (PluginKind::Generator, Vec::new()),
        "limiter" => (PluginKind::Limiter, Vec::new()),
        "align" => (PluginKind::Align, Vec::new()),
        "delay" => (PluginKind::Delay, Vec::new()),
        "voice" => (PluginKind::Voice, Vec::new()),
        "pitch" => (PluginKind::Pitch, Vec::new()),
        _ => (PluginKind::Synth, Vec::new()),
    }
}

/// What reconfiguring each builtin costs, at the settings that store the most:
/// one setting change on the desk is one of these on the audio thread.
mod reconfigure {
    use super::*;

    #[divan::bench(sample_count = SAMPLES, args = KINDS)]
    fn reconfigure(bencher: Bencher, name: &str) {
        let (kind, settings) = kind(name);
        let mut dsp = Dsp::new(RATE, 128, 2).plugin(kind, &settings);

        bencher.bench_local(|| dsp.reconfigure());
    }
}

/// What building each builtin costs: its instantiation, with every buffer it
/// will ever need, and its first configuration. Staging a chain pays it on the
/// control plane, with a cold reset to write every page; the thread that runs
/// the cycle pays it only for a plugin nothing was staged for in time.
mod instantiate {
    use super::*;

    #[divan::bench(sample_count = SAMPLES, args = KINDS)]
    fn instantiate(bencher: Bencher, name: &str) {
        let (kind, settings) = kind(name);

        bencher.bench_local(|| Instance::new(kind, RATE, 64, &settings));
    }
}

/// What dropping each builtin costs, buffers and all, which the retiring thread
/// pays for every plugin removed. Fresh has never written its buffers; used has
/// written every page of them, as one that has run long enough to lap its delay
/// lines has.
mod drop {
    use super::*;

    #[divan::bench(sample_count = SAMPLES, args = KINDS)]
    fn fresh(bencher: Bencher, name: &str) {
        let (kind, settings) = kind(name);

        bencher
            .with_inputs(|| Instance::new(kind, RATE, 64, &settings))
            .bench_local_values(core::mem::drop);
    }

    #[divan::bench(sample_count = SAMPLES, args = KINDS)]
    fn used(bencher: Bencher, name: &str) {
        let (kind, settings) = kind(name);

        bencher
            .with_inputs(|| {
                let mut instance = Instance::new(kind, RATE, 64, &settings);
                instance.reset();
                instance
            })
            .bench_local_values(core::mem::drop);
    }
}

/// What clearing each builtin costs: a reset, which writes every buffer it
/// holds. Re-enabling a bypassed plugin pays it on the thread that runs the
/// cycle only where nothing was staged in time. Cold is its first, on an
/// instance whose pages have never been written; warm is any after that.
mod reset {
    use super::*;

    #[divan::bench(sample_count = SAMPLES, args = KINDS)]
    fn cold(bencher: Bencher, name: &str) {
        let (kind, settings) = kind(name);

        bencher
            .with_inputs(|| Instance::new(kind, RATE, 64, &settings))
            .bench_local_refs(Instance::reset);
    }

    #[divan::bench(sample_count = SAMPLES, args = KINDS)]
    fn warm(bencher: Bencher, name: &str) {
        let (kind, settings) = kind(name);
        let mut instance = Instance::new(kind, RATE, 64, &settings);
        instance.reset();

        bencher.bench_local(|| instance.reset());
    }
}

/// **What adding, removing and re-enabling each builtin costs the thread that
/// runs the cycle**: adopting the chain, with what the control plane staged for
/// it built outside the measurement. Add moves a prepared plugin in; remove
/// hands the slot to the retiring thread; re-enable takes a fresh instance's
/// silent buffers in exchange for its own. The `instantiate`, `drop` and
/// `reset` arms above are what the control plane and the retiring thread now
/// pay instead.
mod adopt {
    use super::*;

    #[divan::bench(sample_count = SAMPLES, args = KINDS)]
    fn add(bencher: Bencher, name: &str) {
        let (kind, settings) = kind(name);

        bencher
            .with_inputs(|| Adoption::adding(kind, RATE, 64, &settings))
            .bench_local_refs(Adoption::attach);
    }

    #[divan::bench(sample_count = SAMPLES, args = KINDS)]
    fn remove(bencher: Bencher, name: &str) {
        let (kind, settings) = kind(name);

        bencher
            .with_inputs(|| Adoption::removing(kind, RATE, 64, &settings))
            .bench_local_refs(Adoption::attach);
    }

    #[divan::bench(sample_count = SAMPLES, args = KINDS)]
    fn re_enable(bencher: Bencher, name: &str) {
        let (kind, settings) = kind(name);

        bencher
            .with_inputs(|| Adoption::re_enabling(kind, RATE, 64, &settings))
            .bench_local_refs(Adoption::attach);
    }
}

/// The synthesizer, priced by how many voices are sounding: a held chord on
/// the default pool, and every voice of the largest pool held through a
/// resonant filter.
mod synth {
    use super::*;

    #[divan::bench(consts = PERIODS, sample_count = SAMPLES, args = [
        Case::mono("typical"),
        Case::stereo("typical"),
        Case::mono("heaviest"),
        Case::stereo("heaviest"),
    ])]
    fn synth<const FRAMES: usize>(bencher: Bencher, case: Case) {
        let (settings, held) = match case.name {
            "heaviest" => (
                vec![
                    whole("voices", 32),
                    real("cutoff", 800.0),
                    real("resonance", 8.0),
                ],
                32,
            ),
            _ => (Vec::new(), 4),
        };

        let ons: Vec<[u8; 3]> = (0..held).map(|n| [0x90, 48 + n as u8, 100]).collect();
        let messages: Vec<(u32, &[u8])> = ons.iter().map(|on| (0, on.as_slice())).collect();

        let mut dsp = Dsp::new(RATE, FRAMES, case.channels).plugin(PluginKind::Synth, &settings);
        dsp.notes(&messages);

        run(bencher, FRAMES, case.channels, dsp);
    }
}

/// A channel strip, equalizer into compressor into limiter, and the same strip
/// with the compressor ducking off a key.
mod chain {
    use super::*;

    #[divan::bench(consts = PERIODS, sample_count = SAMPLES, args = [
        Case::mono("strip"),
        Case::stereo("strip"),
        Case::mono("keyed"),
        Case::stereo("keyed"),
    ])]
    fn chain<const FRAMES: usize>(bencher: Bencher, case: Case) {
        let dsp = fed(FRAMES, case.channels).plugin(PluginKind::Eq, &bells(4, None));

        let mut dsp = match case.name {
            "keyed" => dsp.keyed(PluginKind::Compressor, &[real("threshold", -30.0)]),
            _ => dsp.plugin(PluginKind::Compressor, &[]),
        }
        .plugin(PluginKind::Limiter, &[]);

        dsp.key(&pulse());

        run(bencher, FRAMES, case.channels, dsp);
    }
}
