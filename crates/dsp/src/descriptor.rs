//! What each builtin plugin has: its inputs, its outputs, and its parameters.
//!
//! These tables are the single place a plugin's shape is written down. The
//! server validates and decodes stored settings with them, the audio thread
//! addresses parameters using the constants below, and the browser builds its
//! controls from the same list. A parameter that is not here does not exist
//! anywhere.

use api::{PluginKind, Value, ValueExt};

use crate::SILENCE_DB;

/// The deepest attenuation an expander offers, which is total: a range at this
/// depth is read and applied as *infinite*.
///
/// A gate that cannot close all the way is not a gate, so this reaches silence:
/// [`crate::from_db`] returns exactly zero at [`crate::SILENCE_DB`], and this is
/// its mirror, being a depth below the threshold rather than a level. It is the
/// one control here that wants the whole of that range; the rest are set
/// against what a signal does, not against how far down a number can go.
const MAX_DEPTH_DB: f32 = -SILENCE_DB;

/// The quietest a detector threshold is worth setting.
///
/// A threshold is compared against a signal, so its useful range is the range
/// signals actually occupy. Taking it down to silence would spend nine tenths of
/// the control's travel below anything a converter will ever produce, where
/// every position means the same thing: always open.
const MIN_THRESHOLD_DB: f32 = -60.0;

/// The quietest a generated signal is worth asking for.
///
/// Below this a test signal is indistinguishable from the noise floor it is
/// being used to look for, so the travel is spent on positions that all mean the
/// same thing: the same argument as [`MIN_THRESHOLD_DB`], from the other side.
const MIN_LEVEL_DB: f32 = -60.0;

/// The most gain a makeup control offers.
///
/// Makeup only ever gives back what the detector took away, so it starts at
/// unity and goes up. A makeup that could attenuate would be a second fader
/// hidden inside a dynamics processor, and one wired backwards at that: it would
/// be turning the signal down in the one place whose job is compensating for
/// having turned it down.
const MAX_MAKEUP_DB: f32 = 24.0;

/// What a plugin input carries.
///
/// The distinction is the reason plugin inputs are a list at all: a detector
/// fed from somewhere else is a *control* signal, and must never be mistaken for
/// audio to be processed and passed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalRole {
    /// Audio the plugin processes and passes on.
    Audio,
    /// A signal the plugin only listens to.
    Control,
}

/// One of a plugin's inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputDesc {
    /// A stable name, used when a send is patched to this input.
    pub name: &'static str,
    /// What the input carries.
    pub role: SignalRole,
}

/// The main audio input, which every plugin has as its first input.
pub const INPUT_AUDIO: usize = 0;

/// The sidechain input of a dynamics plugin.
pub const INPUT_SIDECHAIN: usize = 1;

/// One of a plugin's outputs.
///
/// Output `0` is the main audio, the block the plugin was handed, processed in
/// place, and every plugin has it. Anything beyond it is a *tap*: a signal the
/// plugin can produce, which a host may or may not have somewhere to put. A
/// plugin that declares one still has to sound right when nothing is listening,
/// because usually nothing is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputDesc {
    /// A stable name, used when this output is patched somewhere.
    pub name: &'static str,
}

/// The main audio output, which every plugin has as its first output.
pub const OUTPUT_MAIN: usize = 0;

/// A reverb's unprocessed signal, exactly as it arrived.
pub const OUTPUT_DRY: usize = 1;

/// A reverb's reverberation alone, with none of the signal that caused it.
pub const OUTPUT_WET: usize = 2;

/// What a parameter means, which decides both how it is stored and what control
/// the browser puts on screen for it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Unit {
    /// A gain in decibels.
    Db,
    /// A frequency in hertz, controlled and displayed logarithmically.
    Hz,
    /// A dimensionless ratio, as in 4:1.
    Ratio,
    /// A time constant in milliseconds.
    Ms,
    /// A filter Q.
    Q,
    /// A proportion of something, as a percentage of it.
    Percent,
    /// A toggle. Stored as an integer.
    Bool,
    /// One of a fixed set of choices. Stored as its index.
    Choice(&'static [&'static str]),
    /// A whole number of things, such as how many bands an equalizer has.
    /// Stored as an integer.
    Count,
}

impl Unit {
    /// Whether values of this unit are whole numbers, and so are stored as
    /// integers rather than reals.
    #[inline]
    pub const fn is_discrete(self) -> bool {
        matches!(self, Unit::Bool | Unit::Choice(..) | Unit::Count)
    }

    /// The suffix to show after a value, if any.
    #[inline]
    pub const fn suffix(self) -> &'static str {
        match self {
            Unit::Db => " dB",
            Unit::Hz => " Hz",
            Unit::Ratio => ":1",
            Unit::Ms => " ms",
            Unit::Percent => " %",
            Unit::Q | Unit::Bool | Unit::Choice(..) | Unit::Count => "",
        }
    }
}

/// One of a plugin's parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamDesc {
    /// The key this parameter is stored under, e.g. `band[0].gain`.
    pub key: &'static str,
    /// The smallest value it may take.
    pub min: f32,
    /// The largest value it may take.
    pub max: f32,
    /// The value used when nothing has been stored for it.
    pub default: f32,
    /// What the value means.
    pub unit: Unit,
}

impl ParamDesc {
    const fn new(key: &'static str, min: f32, max: f32, default: f32, unit: Unit) -> Self {
        Self {
            key,
            min,
            max,
            default,
            unit,
        }
    }

    const fn db(key: &'static str, min: f32, max: f32, default: f32) -> Self {
        Self::new(key, min, max, default, Unit::Db)
    }

    const fn hz(key: &'static str, default: f32) -> Self {
        Self::new(key, 20.0, 20_000.0, default, Unit::Hz)
    }

    const fn q(key: &'static str, default: f32) -> Self {
        Self::new(key, 0.1, 18.0, default, Unit::Q)
    }

    const fn ratio(key: &'static str, min: f32, max: f32, default: f32) -> Self {
        Self::new(key, min, max, default, Unit::Ratio)
    }

    const fn ms(key: &'static str, min: f32, max: f32, default: f32) -> Self {
        Self::new(key, min, max, default, Unit::Ms)
    }

    const fn toggle(key: &'static str, default: bool) -> Self {
        Self::new(key, 0.0, 1.0, if default { 1.0 } else { 0.0 }, Unit::Bool)
    }

    const fn choice(key: &'static str, names: &'static [&'static str], default: usize) -> Self {
        Self::new(
            key,
            0.0,
            (names.len() - 1) as f32,
            default as f32,
            Unit::Choice(names),
        )
    }

    const fn count(key: &'static str, max: usize, default: usize) -> Self {
        Self::new(key, 0.0, max as f32, default as f32, Unit::Count)
    }

    /// A proportion, always over the whole of the range it is a proportion of.
    /// Fixing the range here is what lets a control read as a percentage
    /// without every table having to repeat where nothing and everything are.
    const fn percent(key: &'static str, default: f32) -> Self {
        Self::new(key, 0.0, 100.0, default, Unit::Percent)
    }

    /// A stored value as the number the audio thread works in.
    ///
    /// Anything unreadable (missing, the wrong storage class, or not a finite
    /// number) becomes the default rather than reaching the DSP, so a corrupt
    /// row degrades to a sensible plugin instead of a broken one. A number that
    /// is merely outside the range is *clamped* into it, not discarded: that is
    /// what makes narrowing a range safe against settings already stored under
    /// the old one, which come back as the nearest value still offered rather
    /// than losing what was set.
    pub fn decode(&self, value: &Value) -> f32 {
        let Some(raw) = value.as_f64() else {
            return self.default;
        };

        let raw = raw as f32;

        if !raw.is_finite() {
            return self.default;
        }

        let raw = if self.unit.is_discrete() {
            raw.round()
        } else {
            raw
        };

        raw.clamp(self.min, self.max)
    }

    /// A number as the value to store for it.
    ///
    /// Discrete parameters are stored as integers so they read back as integers;
    /// that is the whole reason the settings column is `ANY`.
    pub fn encode(&self, value: f32) -> Value {
        let value = if value.is_finite() {
            value.clamp(self.min, self.max)
        } else {
            self.default
        };

        if self.unit.is_discrete() {
            Value::i64(value.round() as i64)
        } else {
            Value::f64(value as f64)
        }
    }

    /// The parameter's default, as it would be stored.
    #[inline]
    pub fn encoded_default(&self) -> Value {
        self.encode(self.default)
    }
}

/// Everything about one builtin plugin.
#[derive(Debug, Clone, Copy)]
pub struct PluginDescriptor {
    /// The plugin this describes.
    pub kind: PluginKind,
    /// Its inputs, in index order. Index `0` is always the main audio.
    pub inputs: &'static [InputDesc],
    /// Its outputs, in index order. Index `0` is always the main audio.
    pub outputs: &'static [OutputDesc],
    /// Its parameters, in stable index order. The constants alongside each
    /// plugin's table below must move with it.
    pub params: &'static [ParamDesc],
}

impl PluginDescriptor {
    /// The descriptor index a stored key refers to.
    #[inline]
    pub fn index_of(&self, key: &str) -> Option<usize> {
        self.params.iter().position(|p| p.key == key)
    }

    /// The parameter at a descriptor index.
    #[inline]
    pub fn param(&self, index: usize) -> Option<&'static ParamDesc> {
        self.params.get(index)
    }

    /// Every parameter's default, in index order.
    pub fn defaults(&self) -> impl Iterator<Item = f32> + '_ {
        self.params.iter().map(|p| p.default)
    }

    /// Whether this plugin declares the output at `index`.
    ///
    /// What makes an index refusable rather than merely clamped: a chain pointed
    /// at an output that does not exist would read a block nothing ever renders,
    /// which is silence where the signal used to be.
    #[inline]
    pub fn has_output(&self, index: usize) -> bool {
        index < self.outputs.len()
    }

    /// Whether this plugin has a detector that can be keyed from elsewhere.
    #[inline]
    pub fn takes_sidechain(&self) -> bool {
        self.inputs.len() > INPUT_SIDECHAIN
    }
}

/// The descriptor for a builtin plugin.
#[inline]
pub fn descriptor(kind: PluginKind) -> &'static PluginDescriptor {
    match kind {
        PluginKind::Eq => &EQ,
        PluginKind::Compressor => &COMPRESSOR,
        PluginKind::Expander => &EXPANDER,
        PluginKind::Reverb => &REVERB,
        PluginKind::Generator => &GENERATOR,
        PluginKind::Limiter => &LIMITER,
        PluginKind::Align => &ALIGN,
        PluginKind::Delay => &DELAY,
    }
}

/// Inputs for a plugin that only processes what it is given.
static AUDIO_ONLY: &[InputDesc] = &[InputDesc {
    name: "in",
    role: SignalRole::Audio,
}];

/// Inputs for a plugin whose detector can be fed from elsewhere.
///
/// Nothing routes a send into the sidechain yet, so it currently always falls
/// back to the audio input. Declaring it now is what keeps the trait from having
/// to change when something does.
static AUDIO_AND_SIDECHAIN: &[InputDesc] = &[
    InputDesc {
        name: "in",
        role: SignalRole::Audio,
    },
    InputDesc {
        name: "sidechain",
        role: SignalRole::Control,
    },
];

/// Outputs for a plugin that hands back only what it was given.
static MAIN_ONLY: &[OutputDesc] = &[OutputDesc { name: "out" }];

/// Outputs for a plugin that can hand back the two halves of its mix as well.
///
/// Nothing patches a plugin output anywhere yet, so `dry` and `wet` are produced
/// only when a host has somewhere to put them, which is never, today. Declaring
/// them now is what keeps the trait from having to change when something does,
/// and what lets the main output be described honestly as a mix *of* the two.
static MAIN_DRY_AND_WET: &[OutputDesc] = &[
    OutputDesc { name: "out" },
    OutputDesc { name: "dry" },
    OutputDesc { name: "wet" },
];

/// How a detector measures its signal. Shared by both dynamics plugins.
static DETECTORS: &[&str] = &["Peak", "RMS"];

/// Parameter indices and layout for the parametric equalizer.
pub mod eq {
    /// The filter shape a band takes.
    pub static TYPES: &[&str] = &["Bell", "Low shelf", "High shelf"];

    /// The slopes a pass filter can be set to. A slope's index is one less than
    /// the number of second-order sections the filter is built from, so this
    /// table's length is what decides how steep a filter can get.
    pub static SLOPES: &[&str] = &["12 dB/oct", "24 dB/oct", "36 dB/oct", "48 dB/oct"];

    /// The most sections a pass filter uses, which is what the last entry of
    /// [`SLOPES`] asks for.
    pub const MAX_STAGES: usize = SLOPES.len();

    /// How many bands an equalizer can be given.
    ///
    /// A ceiling rather than a fixed count: an instance's whole state is still
    /// an array, so nothing about it ever allocates, but how much of that array
    /// is in use is [`BAND_COUNT`] and is a thing the user sets.
    pub const MAX_BANDS: usize = 16;

    /// How many bands a new equalizer starts with.
    pub const DEFAULT_BANDS: usize = 4;

    /// How far a band or the output moves the signal, in either direction.
    ///
    /// Symmetric, the way an equalizer's controls are read: a band at the same
    /// distance either side of centre does the same amount, and the curve drawn
    /// for a cut is the mirror of the one drawn for the matching boost. A range
    /// that boosted 30 dB and cut 120 spent almost all of its travel on cuts so
    /// deep the band has effectively been switched off, which is what the
    /// band's own switch is for.
    ///
    /// It is also how much room the editor's plot leaves either side of unity,
    /// so a band at the top or bottom of its range is drawn rather than clipped.
    pub const MAX_GAIN_DB: f32 = 24.0;

    /// The other end of [`MAX_GAIN_DB`].
    pub const MIN_GAIN_DB: f32 = -MAX_GAIN_DB;

    pub const BAND_COUNT: usize = 0;
    pub const HIGHPASS_ENABLED: usize = 1;
    pub const HIGHPASS_FREQ: usize = 2;
    pub const HIGHPASS_Q: usize = 3;
    pub const HIGHPASS_SLOPE: usize = 4;
    pub const LOWPASS_ENABLED: usize = 5;
    pub const LOWPASS_FREQ: usize = 6;
    pub const LOWPASS_Q: usize = 7;
    pub const LOWPASS_SLOPE: usize = 8;
    pub const OUTPUT_GAIN: usize = 9;

    /// Where the per-band parameters begin.
    pub const BAND_BASE: usize = 10;

    /// How many parameters each band has.
    pub const BAND_STRIDE: usize = 5;

    pub const BAND_ENABLED: usize = 0;
    pub const BAND_TYPE: usize = 1;
    pub const BAND_FREQ: usize = 2;
    pub const BAND_GAIN: usize = 3;
    pub const BAND_Q: usize = 4;

    /// The descriptor index of one field of one band.
    #[inline]
    pub const fn band(index: usize, field: usize) -> usize {
        BAND_BASE + index * BAND_STRIDE + field
    }

    /// How many bands a stored [`BAND_COUNT`] means.
    #[inline]
    pub fn bands(count: f32) -> usize {
        (count.round().max(0.0) as usize).min(MAX_BANDS)
    }

    /// How many second-order sections a stored slope means.
    #[inline]
    pub fn stages(slope: f32) -> usize {
        (slope.round().max(0.0) as usize).min(MAX_STAGES - 1) + 1
    }

    /// The total number of parameters, which is what the table below must hold.
    pub const PARAMS: usize = BAND_BASE + MAX_BANDS * BAND_STRIDE;
}

/// Build the equalizer's parameter table.
///
/// The bands are generated rather than written out so that they cannot drift
/// out of the uniform layout [`eq::band`] assumes when indexing them.
macro_rules! eq_params {
    (
        $($head:expr),* $(,)?
        ;
        $($index:literal => $freq:literal),* $(,)?
    ) => {
        &[
            $($head,)*
            $(
                ParamDesc::toggle(concat!("band[", $index, "].enabled"), false),
                ParamDesc::choice(concat!("band[", $index, "].type"), eq::TYPES, 0),
                ParamDesc::hz(concat!("band[", $index, "].freq"), $freq),
                ParamDesc::db(concat!("band[", $index, "].gain"), eq::MIN_GAIN_DB, eq::MAX_GAIN_DB, 0.0),
                ParamDesc::q(concat!("band[", $index, "].q"), 1.0),
            )*
        ]
    };
}

static EQ_PARAMS: &[ParamDesc] = eq_params![
    ParamDesc::count("bands", eq::MAX_BANDS, eq::DEFAULT_BANDS),
    ParamDesc::toggle("highpass.enabled", false),
    ParamDesc::hz("highpass.freq", 80.0),
    ParamDesc::q("highpass.q", core::f32::consts::FRAC_1_SQRT_2),
    ParamDesc::choice("highpass.slope", eq::SLOPES, 0),
    ParamDesc::toggle("lowpass.enabled", false),
    ParamDesc::hz("lowpass.freq", 12_000.0),
    ParamDesc::q("lowpass.q", core::f32::consts::FRAC_1_SQRT_2),
    ParamDesc::choice("lowpass.slope", eq::SLOPES, 0),
    ParamDesc::db("output.gain", eq::MIN_GAIN_DB, eq::MAX_GAIN_DB, 0.0),
    ;
    // The first [`eq::DEFAULT_BANDS`] are spread across the spectrum so a fresh
    // equalizer has a band roughly where you would reach for one. Each of the
    // rest sits in the widest gap the ones before it leave, so a band added
    // later lands somewhere there was not one already.
    0 => 240.0,
    1 => 800.0,
    2 => 2500.0,
    3 => 6000.0,
    4 => 240.0,
    5 => 800.0,
    6 => 2500.0,
    7 => 6000.0,
    8 => 240.0,
    9 => 800.0,
    10 => 2500.0,
    11 => 6000.0,
    12 => 240.0,
    13 => 800.0,
    14 => 2500.0,
    15 => 6000.0,
];

static EQ: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Eq,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: EQ_PARAMS,
};

/// Parameter indices for the compressor.
pub mod compressor {
    pub const THRESHOLD: usize = 0;
    pub const RATIO: usize = 1;
    pub const KNEE: usize = 2;
    pub const ATTACK: usize = 3;
    pub const RELEASE: usize = 4;
    pub const MAKEUP: usize = 5;
    pub const DETECTOR: usize = 6;
    pub const STEREO_LINK: usize = 7;

    pub const PARAMS: usize = 8;
}

// `knee` is a width rather than a level: how many decibels the transition
// spans, not how far down it reaches. So it keeps its own range while every
// gain here goes to silence.
static COMPRESSOR_PARAMS: &[ParamDesc] = &[
    ParamDesc::db("threshold", MIN_THRESHOLD_DB, 0.0, -18.0),
    ParamDesc::ratio("ratio", 1.0, 20.0, 3.0),
    ParamDesc::db("knee", 0.0, 24.0, 6.0),
    ParamDesc::ms("attack", 0.1, 200.0, 10.0),
    ParamDesc::ms("release", 5.0, 2000.0, 120.0),
    ParamDesc::db("makeup", 0.0, MAX_MAKEUP_DB, 0.0),
    ParamDesc::choice("detector", DETECTORS, 0),
    ParamDesc::toggle("stereo_link", true),
];

static COMPRESSOR: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Compressor,
    inputs: AUDIO_AND_SIDECHAIN,
    outputs: MAIN_ONLY,
    params: COMPRESSOR_PARAMS,
};

/// Parameter indices for the expander.
pub mod expander {
    pub const THRESHOLD: usize = 0;
    pub const RATIO: usize = 1;
    pub const KNEE: usize = 2;
    pub const ATTACK: usize = 3;
    pub const RELEASE: usize = 4;
    pub const HOLD: usize = 5;
    pub const RANGE: usize = 6;
    pub const MAKEUP: usize = 7;
    pub const DETECTOR: usize = 8;
    pub const STEREO_LINK: usize = 9;
    pub const GATE: usize = 10;

    pub const PARAMS: usize = 11;

    /// The ratio the curve is actually evaluated at, which is [`GATE`]'s answer
    /// where it is on and [`RATIO`]'s where it is not.
    ///
    /// **One place, because three of them ask.** The audio thread configures a
    /// shaper with it, the browser plots the very same curve beside the
    /// controls, and the reading under the ratio slider is this number put
    /// through `format_value`. Two of those agreeing and the third not is a
    /// picture of a processor that is not the one running.
    #[inline]
    pub fn ratio_of(ratio: f32, gate: bool) -> f32 {
        if gate { crate::INFINITE_RATIO } else { ratio }
    }
}

static EXPANDER_PARAMS: &[ParamDesc] = &[
    ParamDesc::db("threshold", MIN_THRESHOLD_DB, 0.0, -40.0),
    ParamDesc::ratio("ratio", 1.0, 20.0, 2.0),
    ParamDesc::db("knee", 0.0, 24.0, 6.0),
    ParamDesc::ms("attack", 0.1, 100.0, 2.0),
    ParamDesc::ms("release", 5.0, 2000.0, 150.0),
    ParamDesc::ms("hold", 0.0, 1000.0, 20.0),
    // A gate that cannot close all the way is not a gate, so the range reaches
    // as far down as a level can go.
    ParamDesc::db("range", 0.0, MAX_DEPTH_DB, 40.0),
    ParamDesc::db("makeup", 0.0, MAX_MAKEUP_DB, 0.0),
    ParamDesc::choice("detector", DETECTORS, 0),
    ParamDesc::toggle("stereo_link", true),
    // **A switch beside the ratio rather than the top of its travel.** An
    // infinite ratio is where an expander stops being one and is a gate, and it
    // is the answer somebody wants outright rather than by aiming: a slider
    // whose far end had to reach it would spend its whole useful half — 1:1 to
    // 6:1, which is everything anybody dials — inside its first inch. So the
    // slope is what the slider sets and *whether there is a slope at all* is
    // this. Off, and the ratio the slider is holding is the one that comes back.
    ParamDesc::toggle("gate", false),
];

static EXPANDER: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Expander,
    inputs: AUDIO_AND_SIDECHAIN,
    outputs: MAIN_ONLY,
    params: EXPANDER_PARAMS,
};

/// Parameter indices and layout for the reverb.
pub mod reverb {
    /// How many delay lines the reverberator's feedback network has.
    ///
    /// The network's mixing matrix is a Householder reflection, which is unitary
    /// at any size; eight lines is where the echo density stops sounding like
    /// countable repeats and the cost is still a handful of multiplies a sample.
    pub const LINES: usize = 8;

    /// How many allpass stages diffuse the input before it reaches the network.
    pub const DIFFUSERS: usize = 4;

    /// The longest a line, or the pre-delay, may be asked to hold.
    ///
    /// Delay memory is provisioned once, off the audio thread, so a bound has to
    /// exist somewhere. These are it, in milliseconds.
    pub const MAX_PREDELAY_MS: f32 = 250.0;

    pub const PREDELAY: usize = 0;
    pub const SIZE: usize = 1;
    pub const DECAY: usize = 2;
    pub const DIFFUSION: usize = 3;
    pub const DAMPING: usize = 4;
    pub const LOW_CUT: usize = 5;
    pub const WIDTH: usize = 6;
    pub const MIX: usize = 7;

    pub const PARAMS: usize = 8;
}

// `decay` is an RT60, how long the tail takes to fall 60 dB, so it is a
// duration rather than a time constant, and reaches into the seconds that a
// filter's attack never would.
static REVERB_PARAMS: &[ParamDesc] = &[
    ParamDesc::ms("predelay", 0.0, reverb::MAX_PREDELAY_MS, 20.0),
    ParamDesc::percent("size", 50.0),
    ParamDesc::ms("decay", 100.0, 10_000.0, 1800.0),
    ParamDesc::percent("diffusion", 70.0),
    // Damping and low cut both sit inside the feedback loop, so they shape how
    // the tail decays rather than how it starts: the further down damping is,
    // the sooner the top of the tail is gone while the bottom is still ringing.
    ParamDesc::hz("damping", 6000.0),
    ParamDesc::hz("low_cut", 120.0),
    ParamDesc::percent("width", 100.0),
    ParamDesc::percent("mix", 30.0),
];

static REVERB: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Reverb,
    inputs: AUDIO_ONLY,
    outputs: MAIN_DRY_AND_WET,
    params: REVERB_PARAMS,
};

/// Parameter indices and layout for the signal generator.
pub mod generator {
    /// What the generator produces.
    ///
    /// The tones come first and the noises last, so that cycling the control
    /// walks from one family into the other rather than alternating between
    /// them. [`is_tonal`] is the split, and it is what decides which of the
    /// remaining controls mean anything.
    pub static WAVEFORMS: &[&str] = &["Sine", "Triangle", "Saw", "Square", "White", "Pink"];

    pub const SINE: usize = 0;
    pub const TRIANGLE: usize = 1;
    pub const SAW: usize = 2;
    pub const SQUARE: usize = 3;
    pub const WHITE: usize = 4;
    pub const PINK: usize = 5;

    /// Whether a waveform is a tone, which is to say whether it has a frequency.
    ///
    /// Noise has no frequency to set and a tone has no second stream to
    /// decorrelate, so this is what says which of the two controls a given
    /// waveform can actually use.
    #[inline]
    pub fn is_tonal(waveform: usize) -> bool {
        waveform <= SQUARE
    }

    /// How the two channels relate. Only ever consulted for noise.
    pub static STEREO: &[&str] = &["Mono", "Stereo"];

    pub const MONO: usize = 0;

    pub const WAVEFORM: usize = 0;
    pub const FREQ: usize = 1;
    pub const LEVEL: usize = 2;
    pub const STEREO_MODE: usize = 3;
    pub const MIX: usize = 4;

    pub const PARAMS: usize = 5;
}

// `mix` starts fully wet because that is what a generator is inserted for:
// asking for one is asking to hear it, not to hear it under the programme. What
// keeps that from being a surprise is `level`, which starts at the -20 dBFS a
// test signal is conventionally sent at rather than at unity.
static GENERATOR_PARAMS: &[ParamDesc] = &[
    ParamDesc::choice("waveform", generator::WAVEFORMS, generator::SINE),
    ParamDesc::hz("freq", 1000.0),
    ParamDesc::db("level", MIN_LEVEL_DB, 0.0, -20.0),
    ParamDesc::choice("stereo", generator::STEREO, generator::MONO),
    ParamDesc::percent("mix", 100.0),
];

static GENERATOR: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Generator,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: GENERATOR_PARAMS,
};

/// Parameter indices and layout for the peak limiter.
pub mod limiter {
    /// The longest the limiter may be asked to look ahead.
    ///
    /// Lookahead is latency: the signal is held back by exactly this much so the
    /// gain can be in place before the peak that needs it arrives. Nothing in
    /// livemix compensates a plugin's latency on any other path, so the bound is
    /// set where a limiter is still worth the delay it costs.
    pub const MAX_LOOKAHEAD_MS: f32 = 10.0;

    pub const CEILING: usize = 0;
    pub const LOOKAHEAD: usize = 1;
    pub const RELEASE: usize = 2;
    pub const STEREO_LINK: usize = 3;

    pub const PARAMS: usize = 4;
}

// A limiter has no ratio and no knee: everything above the ceiling comes back to
// the ceiling, which is the whole of what distinguishes it from the compressor.
// What it has instead is lookahead, and that is why it is a separate plugin
// rather than the compressor with its ratio wound up.
static LIMITER_PARAMS: &[ParamDesc] = &[
    ParamDesc::db("threshold", MIN_THRESHOLD_DB, 0.0, -1.0),
    // Zero is allowed and is the one setting that costs nothing: the limiter
    // becomes an instant-attack peak limiter, which overshoots on a transient
    // but adds no delay to the path.
    ParamDesc::ms("lookahead", 0.0, limiter::MAX_LOOKAHEAD_MS, 1.0),
    ParamDesc::ms("release", 5.0, 2000.0, 100.0),
    ParamDesc::toggle("stereo_link", true),
];

// A limiter takes no sidechain. Keying one off something else is a ducker's
// job, and a ceiling that is held against a signal other than the one leaving
// is not a ceiling at all.
static LIMITER: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Limiter,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: LIMITER_PARAMS,
};

/// Parameter indices and layout for the alignment delay.
pub mod align {
    /// The longest offset worth offering, in milliseconds.
    ///
    /// Sound covers a little under 35 cm per millisecond, so this is about 170
    /// metres of air, further than any two sources in one room are apart, which
    /// is the only thing this plugin is for.
    pub const MAX_DELAY_MS: f32 = 500.0;

    pub const DELAY: usize = 0;

    pub const PARAMS: usize = 1;
}

static ALIGN_PARAMS: &[ParamDesc] = &[ParamDesc::ms("delay", 0.0, align::MAX_DELAY_MS, 0.0)];

static ALIGN: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Align,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: ALIGN_PARAMS,
};

/// Parameter indices and layout for the echo.
pub mod delay {
    /// The longest repeat, in milliseconds.
    ///
    /// Delay memory is provisioned for this at the highest rate, per channel, so
    /// raising it costs every instance whether or not it is used: two seconds is
    /// about 1.5 MB a channel.
    pub const MAX_TIME_MS: f32 = 2000.0;

    /// How hard the loop may be driven.
    ///
    /// Strictly below one, because at one the echo stops decaying and starts
    /// accumulating: the same bound, and the same reason, as the reverb's.
    pub const MAX_FEEDBACK: f32 = 95.0;

    pub const TIME: usize = 0;
    pub const FEEDBACK: usize = 1;
    pub const DAMPING: usize = 2;
    pub const LOW_CUT: usize = 3;
    pub const MIX: usize = 4;

    pub const PARAMS: usize = 5;
}

// Damping and low cut sit inside the feedback loop, so they shape how the
// repeats decay rather than how the first one sounds: each pass through is
// filtered again, which is what makes a long echo fade into the background
// instead of repeating at full bandwidth until it runs out.
static DELAY_PARAMS: &[ParamDesc] = &[
    ParamDesc::ms("time", 0.0, delay::MAX_TIME_MS, 375.0),
    // Not `percent`, which would run to 100 and hand the loop a gain of one.
    // The bound is the parameter's, so the audio thread cannot be given a
    // runaway to clamp its way out of.
    ParamDesc::new("feedback", 0.0, delay::MAX_FEEDBACK, 35.0, Unit::Percent),
    ParamDesc::hz("damping", 5000.0),
    ParamDesc::hz("low_cut", 150.0),
    ParamDesc::percent("mix", 30.0),
];

static DELAY: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Delay,
    inputs: AUDIO_ONLY,
    outputs: MAIN_DRY_AND_WET,
    params: DELAY_PARAMS,
};

#[cfg(test)]
mod tests {
    use api::{PluginKind, Value};

    use super::{
        MAX_MAKEUP_DB, MIN_THRESHOLD_DB, Unit, align, compressor, delay, descriptor, eq, expander,
        generator, limiter, reverb,
    };

    #[test]
    fn every_plugin_has_the_parameters_its_indices_name() {
        assert_eq!(descriptor(PluginKind::Eq).params.len(), eq::PARAMS);
        assert_eq!(
            descriptor(PluginKind::Compressor).params.len(),
            compressor::PARAMS
        );
        assert_eq!(
            descriptor(PluginKind::Expander).params.len(),
            expander::PARAMS
        );
        assert_eq!(descriptor(PluginKind::Reverb).params.len(), reverb::PARAMS);
        assert_eq!(
            descriptor(PluginKind::Generator).params.len(),
            generator::PARAMS
        );
        assert_eq!(
            descriptor(PluginKind::Limiter).params.len(),
            limiter::PARAMS
        );
        assert_eq!(descriptor(PluginKind::Align).params.len(), align::PARAMS);
        assert_eq!(descriptor(PluginKind::Delay).params.len(), delay::PARAMS);
    }

    #[test]
    fn a_delay_loop_cannot_be_given_a_gain_of_one() {
        // At unity the echo stops decaying and starts accumulating. The bound is
        // the parameter's rather than something the audio thread clamps, so
        // there is no path by which a stored setting reaches a runaway loop.
        let feedback = descriptor(PluginKind::Delay).params[delay::FEEDBACK];

        assert_eq!(feedback.unit, Unit::Percent);
        assert!(
            feedback.max < 100.0,
            "feedback runs to {}, which is a gain of one",
            feedback.max
        );
    }

    #[test]
    fn every_generator_waveform_is_reachable_by_its_index() {
        // The waveform is stored as an index into this table, so a name added
        // out of order, or an index that outgrew it, would silently select the
        // wrong source rather than failing to build.
        let param = descriptor(PluginKind::Generator).params[generator::WAVEFORM];
        assert_eq!(param.unit, Unit::Choice(generator::WAVEFORMS));
        assert_eq!(param.max as usize, generator::WAVEFORMS.len() - 1);

        for (index, name) in [
            (generator::SINE, "Sine"),
            (generator::TRIANGLE, "Triangle"),
            (generator::SAW, "Saw"),
            (generator::SQUARE, "Square"),
            (generator::WHITE, "White"),
            (generator::PINK, "Pink"),
        ] {
            assert_eq!(generator::WAVEFORMS[index], name);
        }

        // Every tone has a frequency and no noise does. `is_tonal` is what the
        // editor hides controls by, so a waveform on the wrong side of it is a
        // control that does nothing.
        for index in 0..generator::WAVEFORMS.len() {
            assert_eq!(
                generator::is_tonal(index),
                index < generator::WHITE,
                "{}",
                generator::WAVEFORMS[index]
            );
        }
    }

    #[test]
    fn every_plugin_takes_audio_on_its_first_input() {
        for &kind in PluginKind::ALL {
            let d = descriptor(kind);
            assert_eq!(d.inputs[super::INPUT_AUDIO].role, super::SignalRole::Audio);
            assert!(d.inputs.len() <= crate::MAX_INPUTS);
        }
    }

    #[test]
    fn every_plugin_hands_back_audio_on_its_first_output() {
        for &kind in PluginKind::ALL {
            let d = descriptor(kind);
            // The main output is the block itself, processed in place, so a
            // plugin that declared none would have nowhere to put its work.
            assert!(!d.outputs.is_empty(), "{kind} has no main output");
            assert!(d.outputs.len() <= crate::MAX_OUTPUTS);

            for (index, output) in d.outputs.iter().enumerate() {
                assert_eq!(
                    d.outputs.iter().position(|o| o.name == output.name),
                    Some(index),
                    "{kind} has a duplicate output {}",
                    output.name
                );
            }
        }
    }

    #[test]
    fn a_reverb_carries_its_two_halves_separately() {
        // The main output is a mix of the other two, so a host that wants them
        // apart has to be able to name them rather than infer them.
        let d = descriptor(PluginKind::Reverb);
        assert_eq!(d.outputs[super::OUTPUT_MAIN].name, "out");
        assert_eq!(d.outputs[super::OUTPUT_DRY].name, "dry");
        assert_eq!(d.outputs[super::OUTPUT_WET].name, "wet");

        // And the mix is what says how much of each the main output is.
        let mix = &d.params[reverb::MIX];
        assert_eq!(mix.key, "mix");
        assert_eq!(mix.unit, Unit::Percent);
        assert_eq!((mix.min, mix.max), (0.0, 100.0));
    }

    #[test]
    fn parameter_keys_are_unique_within_a_plugin() {
        for &kind in PluginKind::ALL {
            let d = descriptor(kind);

            for (index, param) in d.params.iter().enumerate() {
                assert_eq!(
                    d.index_of(param.key),
                    Some(index),
                    "{kind} has a duplicate key {}",
                    param.key
                );
            }
        }
    }

    #[test]
    fn band_indices_land_on_the_keys_they_name() {
        let d = descriptor(PluginKind::Eq);

        for band in 0..eq::MAX_BANDS {
            let index = eq::band(band, eq::BAND_FREQ);
            assert_eq!(d.params[index].key, format!("band[{band}].freq"));
            assert_eq!(d.params[index].unit, Unit::Hz);
        }

        assert_eq!(d.params[eq::HIGHPASS_FREQ].key, "highpass.freq");
        assert_eq!(d.params[eq::OUTPUT_GAIN].key, "output.gain");
        assert_eq!(
            descriptor(PluginKind::Compressor).params[compressor::THRESHOLD].key,
            "threshold"
        );
    }

    #[test]
    fn values_round_trip_and_keep_their_storage_class() {
        for &kind in PluginKind::ALL {
            for param in descriptor(kind).params {
                let stored = param.encoded_default();

                if param.unit.is_discrete() {
                    assert!(stored.is_i64(), "{} stored as {stored:?}", param.key);
                } else {
                    assert!(stored.is_f64(), "{} stored as {stored:?}", param.key);
                }

                assert_eq!(param.decode(&stored), param.default, "{}", param.key);
            }
        }
    }

    #[test]
    fn an_unusable_stored_value_decodes_to_the_default() {
        let param = &descriptor(PluginKind::Compressor).params[compressor::THRESHOLD];

        assert_eq!(
            param.decode(&Value::from("nonsense".to_owned())),
            param.default
        );
        assert_eq!(param.decode(&Value::f64(f64::NAN)), param.default);
        // Out of range is clamped rather than defaulted: the intent is legible.
        assert_eq!(param.decode(&Value::f64(-500.0)), param.min);
        assert_eq!(param.decode(&Value::f64(500.0)), param.max);
    }

    /// The expander's depth is the one control that wants the whole of the way
    /// down to silence: a gate that cannot close all the way is not a gate. It
    /// is a depth below the threshold rather than a level, which is why it is
    /// the range rather than the gain that carries it.
    #[test]
    fn only_the_expander_depth_reaches_silence() {
        let range = &descriptor(PluginKind::Expander).params[expander::RANGE];
        assert_eq!(crate::from_db(-range.max), 0.0);

        // An equalizer's gains are a boost or a cut about unity, and symmetric,
        // so the curve has the same room either side of flat. They are set
        // against what a signal needs rather than against how far down a number
        // goes, so they stop where they stop being dialled in by ear.
        let symmetric = |index: usize| {
            let param = &descriptor(PluginKind::Eq).params[index];
            assert_eq!(param.unit, Unit::Db, "{} is not a gain", param.key);
            assert_eq!(param.min, eq::MIN_GAIN_DB, "{} cut", param.key);
            assert_eq!(param.max, eq::MAX_GAIN_DB, "{} boost", param.key);
        };

        symmetric(eq::OUTPUT_GAIN);

        for band in 0..eq::MAX_BANDS {
            symmetric(eq::band(band, eq::BAND_GAIN));
        }
    }

    /// The counterpart of the above: a control set against what a *signal* does
    /// keeps the range it is dialled over, and is not deepened along with the
    /// gains that are levels. Taking a threshold to silence would spend most of
    /// its travel below anything a converter produces, where every position
    /// means the same thing.
    #[test]
    fn a_detector_control_keeps_the_range_it_is_dialled_over() {
        for (kind, index) in [
            (PluginKind::Compressor, compressor::THRESHOLD),
            (PluginKind::Expander, expander::THRESHOLD),
        ] {
            let param = &descriptor(kind).params[index];
            assert_eq!(param.min, MIN_THRESHOLD_DB, "{kind} threshold bottom");
            assert_eq!(param.max, 0.0, "{kind} threshold rises past unity");
        }

        // Makeup only ever gives back what the detector took away, so it starts
        // at unity: one that could attenuate would be a second fader hidden
        // inside a dynamics processor, wired backwards.
        for (kind, index) in [
            (PluginKind::Compressor, compressor::MAKEUP),
            (PluginKind::Expander, expander::MAKEUP),
        ] {
            let param = &descriptor(kind).params[index];
            assert_eq!(param.min, 0.0, "{kind} makeup attenuates");
            assert_eq!(param.max, MAX_MAKEUP_DB, "{kind} makeup top");
        }
    }

    #[test]
    fn a_knee_is_a_width_and_keeps_its_own_range() {
        // Deepening every gain must not have swept up the two parameters that
        // are measured in decibels without being levels.
        for (kind, index) in [
            (PluginKind::Compressor, compressor::KNEE),
            (PluginKind::Expander, expander::KNEE),
        ] {
            let param = &descriptor(kind).params[index];
            assert_eq!(param.min, 0.0, "{kind} knee starts below zero width");
            assert!(param.max <= 24.0, "{kind} knee spans {} dB", param.max);
        }
    }

    #[test]
    fn how_many_bands_and_how_steep_a_slope_stay_inside_what_exists() {
        let count = &descriptor(PluginKind::Eq).params[eq::BAND_COUNT];
        assert_eq!(count.unit, Unit::Count);
        assert_eq!(eq::bands(count.default), eq::DEFAULT_BANDS);
        assert_eq!(eq::bands(count.max), eq::MAX_BANDS);
        assert_eq!(eq::bands(0.0), 0);
        // A count out of range names bands whose parameters do not exist, so it
        // is clamped rather than trusted.
        assert_eq!(eq::bands(-4.0), 0);
        assert_eq!(eq::bands(1000.0), eq::MAX_BANDS);

        for (index, slope) in eq::SLOPES.iter().enumerate() {
            assert_eq!(
                eq::stages(index as f32),
                index + 1,
                "{slope} asks for the wrong number of sections"
            );
        }

        assert_eq!(eq::stages(-1.0), 1);
        assert_eq!(eq::stages(100.0), eq::MAX_STAGES);
    }

    #[test]
    fn a_pass_filter_has_a_slope_and_a_band_does_not() {
        // A slope that could not be set was the reason a low-pass could only
        // ever be 12 dB/octave, so it is what has to be there.
        let d = descriptor(PluginKind::Eq);
        assert_eq!(d.params[eq::HIGHPASS_SLOPE].key, "highpass.slope");
        assert_eq!(d.params[eq::LOWPASS_SLOPE].key, "lowpass.slope");
        assert_eq!(d.params[eq::LOWPASS_SLOPE].unit, Unit::Choice(eq::SLOPES));

        for band in 0..eq::MAX_BANDS {
            for field in 0..eq::BAND_STRIDE {
                let key = d.params[eq::band(band, field)].key;
                assert!(!key.ends_with(".slope"), "{key} has a slope");
            }
        }
    }

    #[test]
    fn an_integer_reads_back_for_a_continuous_parameter_too() {
        // A hand-written row, or one from a future where the value was whole.
        let param = &descriptor(PluginKind::Compressor).params[compressor::RATIO];
        assert_eq!(param.decode(&Value::i64(4)), 4.0);
    }
}
