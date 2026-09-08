//! **What a port that is making no sound still costs.** `Processor::read_inputs`
//! wakes an input port whose chain can make audio out of nothing, whether or not
//! anything is actually playing: a generator always can, and a synthesizer can
//! wherever the port carries a MIDI endpoint to hand it notes. A bus has
//! `BusData::tail` to put it back to sleep once its chain has rung out; a port
//! has no equivalent.
//!
//! **That clause is not what decides, though, and the two `chain` arms are here
//! to show it.** A port is marked active the moment the transport visits it with
//! a format that matches the graph, before its chain is consulted at all, and
//! `PipeWire::inputs` visits every input port the node owns on every cycle
//! whether or not anything is producing into it. So `delivered` decides for a
//! negotiated port and the chain clause only ever decides for one the transport
//! passes over. `chain_delivered` is what a running rig actually pays;
//! `chain_undelivered` unplugs the same ports from the transport so the chain
//! clause is the term in play, which is the ceiling any port-level gate could
//! reclaim.
//!
//! The `warm_paths` and `cold_paths` pair prices the other half of the question:
//! the pitch shifter and the voice changer keep the path they are not playing
//! fed on every sample so that taking it up again does not start from a hole,
//! and that warmth is what a sleeping port would stop paying. The voice
//! changer keeps two such paths, and the three `Voice` arms are arranged so
//! each is read alone: the flanger's loop under `voice-shifting`, the
//! shifter's feed under `voice-alien`, and both under `voice-plain`.

use std::sync::atomic::Ordering;

use api::{Insertion, Kind, PluginKind, Value};
use livemix::bench::{Rig, Target, WARM_UNSELECTED};

fn main() {
    divan::main();
}

/// The quantum most graphs settle on, at the usual rate.
const DURATION: usize = 128;
const RATE: u32 = 48_000;

/// How many input strips each arm carries.
const PORTS: usize = 8;

/// Cycles of silence to run before measuring a quiet arm, on top of
/// `WARM_CYCLES`: half a second, against a longest window of forty
/// milliseconds and delay lines twice that.
const QUIET_CYCLES: usize = 200;

/// Cycles to run before measuring, so ramps and filters are settled.
const WARM_CYCLES: usize = 8;

/// What sits in each idle input port's chain, and whether the port carries a
/// MIDI endpoint beside its audio.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Idle {
    /// Nothing at all: the floor, and what a gated port would cost.
    Bare,
    /// The same port with a MIDI endpoint on it, still with no chain. The floor
    /// the synthesizer arms are read against, so the endpoint itself is not
    /// counted as the plugin's cost.
    BareMidi,
    /// A chain that only shapes what it is handed. `Source::Nothing`, so it
    /// cannot wake a port on its own.
    Shaping,
    /// A generator: `Source::Audio`, so it wakes a port whatever is or is not
    /// routed into it.
    Generator,
    /// A synthesizer on a port with no MIDI endpoint. `Source::Notes` asked with
    /// `false`, so it cannot wake the port: nothing would hand it a note.
    SynthNoNotes,
    /// A synthesizer on a port that carries MIDI. Wakes the port on every cycle,
    /// with no note down and nothing to render.
    SynthOnMidi,
}

impl Idle {
    fn midi(self) -> bool {
        matches!(self, Idle::BareMidi | Idle::SynthOnMidi)
    }

    /// Whether this arm's chain wakes a port the transport is passing over.
    fn wakes(self) -> bool {
        matches!(self, Idle::Generator | Idle::SynthOnMidi)
    }

    fn plugin(self) -> Option<PluginKind> {
        match self {
            Idle::Bare | Idle::BareMidi => None,
            Idle::Shaping => Some(PluginKind::Eq),
            Idle::Generator => Some(PluginKind::Generator),
            Idle::SynthNoNotes | Idle::SynthOnMidi => Some(PluginKind::Synth),
        }
    }
}

/// `ports` input strips feeding four stereo buses, each delivered to four stereo
/// outputs, with `idle`'s chain on every strip and no signal anywhere.
///
/// `visited` says whether the transport offers the ports to the mixer at all. A
/// rig hands every port a silent block by default, which is a port that is being
/// delivered to; unplugging them is the only way to reach the state where the
/// chain decides. Either way the assertion below states which it is, so a
/// reading cannot be attributed to the wrong term.
fn idle_rig(ports: usize, idle: Idle, visited: bool) -> Rig {
    let mut builder = Rig::builder().rate(RATE).duration(DURATION);

    for _ in 0..ports {
        builder = match idle.midi() {
            true => builder.mixed_input(Kind::Stereo),
            false => builder.input(Kind::Stereo),
        };
    }

    for _ in 0..4 {
        builder = builder.bus(Kind::Stereo);
    }

    for _ in 0..4 {
        builder = builder.output(Kind::Stereo);
    }

    for input in 0..ports {
        for bus in 0..4 {
            builder = builder.route(input, bus);
        }
    }

    for bus in 0..4 {
        for output in 0..4 {
            builder = builder.send(bus, output);
        }
    }

    if let Some(kind) = idle.plugin() {
        for input in 0..ports {
            builder = builder.builtin(Target::Input(input), Insertion::PostFader, kind);
        }
    }

    let mut rig = builder.build();

    if !visited {
        for input in 0..ports {
            rig.unplug(input);
        }
    }

    let rig = settle(rig);
    let awake = visited || idle.wakes();

    for input in 0..ports {
        assert_eq!(rig.input_walked(input), awake, "{idle} port {input}");
    }

    rig
}

fn settle(mut rig: Rig) -> Rig {
    for _ in 0..WARM_CYCLES {
        rig.cycle().expect("cycle");
    }

    rig
}

/// **What an idle chain costs on a port the transport is delivering to**, which
/// is every negotiated input port on a running graph. Every arm here is awake
/// for the delivery rather than for its chain, so the spread is the plugin's own
/// per-cycle cost with nothing to play.
#[divan::bench(args = [
    Idle::Bare,
    Idle::BareMidi,
    Idle::Shaping,
    Idle::Generator,
    Idle::SynthNoNotes,
    Idle::SynthOnMidi,
])]
fn chain_delivered(bencher: divan::Bencher, idle: Idle) {
    let mut rig = idle_rig(PORTS, idle, true);
    bencher.bench_local(move || rig.cycle().expect("cycle"));
}

/// **The same chains on ports the transport passes over**, where the chain
/// clause is what decides. `Bare`, `Shaping` and `SynthNoNotes` are skipped
/// entirely; `Generator` and `SynthOnMidi` run a whole strip. The difference is
/// what a port-level gate has to reclaim.
#[divan::bench(args = [
    Idle::Bare,
    Idle::BareMidi,
    Idle::Shaping,
    Idle::Generator,
    Idle::SynthNoNotes,
    Idle::SynthOnMidi,
])]
fn chain_undelivered(bencher: divan::Bencher, idle: Idle) {
    let mut rig = idle_rig(PORTS, idle, false);
    bencher.bench_local(move || rig.cycle().expect("cycle"));
}

/// **How the woken cost scales with the number of strips**, which is the term a
/// gate would divide down: unvisited ports carrying a generator.
#[divan::bench(args = [4, 8, 16, 32])]
fn scale(bencher: divan::Bencher, ports: usize) {
    let mut rig = idle_rig(ports, Idle::Generator, false);
    bencher.bench_local(move || rig.cycle().expect("cycle"));
}

/// The same scaling with the ports asleep, as the floor to subtract.
#[divan::bench(args = [4, 8, 16, 32])]
fn scale_gated(bencher: divan::Bencher, ports: usize) {
    let mut rig = idle_rig(ports, Idle::Bare, false);
    bencher.bench_local(move || rig.cycle().expect("cycle"));
}

/// Which path of a two-path plugin is playing, and therefore which one is being
/// kept warm behind it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Path {
    /// The shifter's delay line is heard; the all-pass pair is warm.
    PitchHarmonic,
    /// The all-pass pair is heard; the delay line is warm.
    PitchFrequency,
    /// A voice that shifts, so the delay line behind it is the one it is using
    /// and only the flanger's loop is warm. What the flanger costs, alone.
    VoiceShifting,
    /// A voice that neither shifts nor flanges, so the delay line and the
    /// flanger's loop are both warm behind it. What a voice changer pays at
    /// most for a path it is not playing.
    VoicePlain,
    /// The one voice the flanger's loop is heard through, so only the delay
    /// line is warm. What the shifter's feed costs on this plugin, alone, and
    /// the arm that says the loop is not paid for twice when it is the voice.
    VoiceAlien,
}

impl Path {
    fn plugin(self) -> PluginKind {
        match self {
            Path::PitchHarmonic | Path::PitchFrequency => PluginKind::Pitch,
            Path::VoiceShifting | Path::VoicePlain | Path::VoiceAlien => PluginKind::Voice,
        }
    }

    fn setting(self) -> (&'static str, i64) {
        match self {
            Path::PitchHarmonic => ("mode", dsp::descriptor::pitch::TWELVE_TET as i64),
            Path::PitchFrequency => ("mode", dsp::descriptor::pitch::FREQUENCY as i64),
            Path::VoiceShifting => ("voice", dsp::descriptor::voice::CHIPMUNK as i64),
            Path::VoicePlain => ("voice", dsp::descriptor::voice::ROBOT as i64),
            Path::VoiceAlien => ("voice", dsp::descriptor::voice::ALIEN as i64),
        }
    }
}

/// What the strips are carrying while they are measured, once they have all
/// settled the same way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Signal {
    /// A tone, so the period search has something to lock to and runs in full.
    Tone,
    /// Nothing, after settling on the same tone: a strip between takes, which
    /// is the block the search has no reason to run on.
    Quiet,
}

/// A rig of strips each carrying one two-path plugin, settled on a tone so the
/// period search has something to lock to, and then left carrying `signal`.
fn warm_rig(path: Path, signal: Signal) -> Rig {
    let mut builder = Rig::builder().rate(RATE).duration(DURATION);

    for _ in 0..PORTS {
        builder = builder.input(Kind::Stereo);
    }

    builder = builder.bus(Kind::Stereo).output(Kind::Stereo);

    let (key, value) = path.setting();

    for input in 0..PORTS {
        builder = builder.route(input, 0).configured_builtin(
            Target::Input(input),
            Insertion::PostFader,
            path.plugin(),
            &[(key, Value::i64(value))],
        );
    }

    let mut rig = builder.send(0, 0).build();

    let tone: Vec<f32> = (0..DURATION)
        .map(|i| {
            let phase = 220.0 * i as f32 / RATE as f32;
            (core::f32::consts::TAU * phase).sin() * 0.5
        })
        .collect();

    for input in 0..PORTS {
        rig.feed(input, &tone);
    }

    let mut rig = settle(rig);

    if signal == Signal::Quiet {
        let quiet = vec![0.0; DURATION];

        for input in 0..PORTS {
            rig.feed(input, &quiet);
        }

        // Long enough for the longest window and the delay lines behind it to
        // have rung all the way out, so the arm reads a strip that is over
        // rather than one that is still fading.
        for _ in 0..QUIET_CYCLES {
            rig.cycle().expect("cycle");
        }
    }

    settle(rig)
}

/// **What keeping the unheard path warm costs**, as the shipped behaviour. Read
/// against `cold_paths`: the pair brackets what a port put to sleep would stop
/// paying, and what it could not stop paying without a transient the next time
/// the path is taken up.
#[divan::bench(args = [
    Path::PitchHarmonic,
    Path::PitchFrequency,
    Path::VoiceShifting,
    Path::VoicePlain,
    Path::VoiceAlien,
])]
fn warm_paths(bencher: divan::Bencher, path: Path) {
    WARM_UNSELECTED.store(true, Ordering::Relaxed);
    let mut rig = warm_rig(path, Signal::Tone);
    bencher.bench_local(move || rig.cycle().expect("cycle"));
}

/// The same arms with the warm feed switched off, which is the shipped
/// behaviour minus exactly the work that has no audible output this cycle.
#[divan::bench(args = [
    Path::PitchHarmonic,
    Path::PitchFrequency,
    Path::VoiceShifting,
    Path::VoicePlain,
    Path::VoiceAlien,
])]
fn cold_paths(bencher: divan::Bencher, path: Path) {
    WARM_UNSELECTED.store(false, Ordering::Relaxed);
    let mut rig = warm_rig(path, Signal::Tone);
    bencher.bench_local(move || rig.cycle().expect("cycle"));
}

/// **The same arms with nothing going through them**, which is every strip on a
/// desk but the one being played. The lock and the delay lines are the ones the
/// tone left. What these arms do not pay is the period search, which a block
/// under the noise floor cannot tell anything the last one did not -- nor,
/// since `Voice::flanging`, the flanger's loop, which a strip whose signal has
/// been gone longer than the loop takes to decay is not keeping anything warm
/// by running.
///
/// **Read against `warm_paths` for what the search costs, not for what gating
/// it saves.** By the time a strip has settled this far its *history* is empty
/// too, and the search's own `QUIET` test already turns it away; the block-level
/// gate is what covers the several blocks between a strip stopping and its
/// history draining. The spread against `warm_paths` is therefore the whole
/// search on a strip that is playing, which is the term a rig actually pays.
///
/// Compare with `quiet_cold_paths` to detect regressions in the flanger and
/// shifter delay-line gates. Their writes stop after retained signal drains.
/// The pitch-search history still updates under an unselected shifter, so a
/// plain voice can retain a gap without either delay-line gate regressing.
#[divan::bench(args = [
    Path::PitchHarmonic,
    Path::PitchFrequency,
    Path::VoiceShifting,
    Path::VoicePlain,
    Path::VoiceAlien,
])]
fn quiet_paths(bencher: divan::Bencher, path: Path) {
    WARM_UNSELECTED.store(true, Ordering::Relaxed);
    let mut rig = warm_rig(path, Signal::Quiet);
    bencher.bench_local(move || rig.cycle().expect("cycle"));
}

/// **The idle arms with the warm feed switched off**, which is the floor a
/// strip carrying one of these plugins could ever idle at.
///
/// The pair with `quiet_paths` is what priced `Voice::flanging` and is what
/// says it still works: before the gate the flanger's loop stood +27.8 us a
/// cycle above this on `voice-shifting`, about half of what an idle voice
/// changer cost at all, and after it the two are within a microsecond. What is
/// was left between them on `voice-plain` included the shifter's delay-line
/// feed. Its idle gate removes those writes; pitch-search history still updates.
/// Retain this arm to detect either delay-line gate regressing.
#[divan::bench(args = [
    Path::PitchHarmonic,
    Path::PitchFrequency,
    Path::VoiceShifting,
    Path::VoicePlain,
    Path::VoiceAlien,
])]
fn quiet_cold_paths(bencher: divan::Bencher, path: Path) {
    WARM_UNSELECTED.store(false, Ordering::Relaxed);
    let mut rig = warm_rig(path, Signal::Quiet);
    bencher.bench_local(move || rig.cycle().expect("cycle"));
}

impl core::fmt::Display for Idle {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Idle::Bare => "bare",
            Idle::BareMidi => "bare+midi",
            Idle::Shaping => "shaping",
            Idle::Generator => "generator",
            Idle::SynthNoNotes => "synth-no-notes",
            Idle::SynthOnMidi => "synth+midi",
        })
    }
}

impl core::fmt::Display for Path {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Path::PitchHarmonic => "pitch-harmonic",
            Path::PitchFrequency => "pitch-frequency",
            Path::VoiceShifting => "voice-shifting",
            Path::VoicePlain => "voice-plain",
            Path::VoiceAlien => "voice-alien",
        })
    }
}
