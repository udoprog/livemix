//! What each builtin plugin has: its inputs, its outputs, and its parameters.

use api::{PluginKind, Value, ValueExt};

use crate::SILENCE_DB;

/// The deepest attenuation an expander offers, which is total: a range at this
/// depth is read and applied as *infinite*.
const MAX_DEPTH_DB: f32 = -SILENCE_DB;

/// The quietest a detector threshold is worth setting.
const MIN_THRESHOLD_DB: f32 = -60.0;

/// The quietest a generated signal is worth asking for.
const MIN_LEVEL_DB: f32 = -60.0;

/// The most gain a makeup control offers.
const MAX_MAKEUP_DB: f32 = 24.0;

/// The ends of an `hz` control's travel. A key filter parked on either is *off*
/// rather than merely gentle, so these are what [`crate::dynamics::KeyBand`]
/// compares against to decide whether to design a section at all.
pub const MIN_HZ: f32 = 20.0;
pub const MAX_HZ: f32 = 20_000.0;

/// **What a plugin input carries**, which is what decides the endpoint routing
/// offers for it: an audio input opens out per channel at the strip's width, and
/// a MIDI one is a single endpoint that carries events and no samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalRole {
    Audio,
    Control,
    Midi,
}

impl SignalRole {
    /// Whether an input in this role carries events rather than samples.
    #[inline]
    pub fn is_midi(self) -> bool {
        matches!(self, SignalRole::Midi)
    }
}

/// Audio a plugin can produce without an upstream audio route. This is static
/// per kind and gated by slot enablement, not gain or mix parameters. Synths are
/// conditional sources: the host must determine whether MIDI reaches them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Nothing of its own: what leaves is what arrived, shaped.
    Nothing,
    /// Audio, out of nothing at all.
    Audio,
    /// Audio, but only out of notes: silence where none reach it.
    Notes,
}

/// One of a plugin's inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputDesc {
    pub name: &'static str,
    pub role: SignalRole,
}

/// The main audio input, which every plugin has as its first input.
pub const INPUT_AUDIO: usize = 0;

/// The input a dynamics plugin's detector reads, which is the one thing a
/// plugin declares that is not audio on its way through.
///
/// **It is the slot after the audio input and not the only thing that can sit
/// there**: a synthesizer's notes input occupies the same index, so what is at
/// this index is a key only where its role says so. See
/// [`PluginDescriptor::takes_key`].
pub const INPUT_KEY: usize = 1;

/// One of a plugin's outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputDesc {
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
    Db,
    Hz,
    Ratio,
    Ms,
    Q,
    Percent,
    Cents,
    Semitones,
    Degrees,
    Metres,
    Bool,
    Choice(&'static [&'static str]),
    Count,
}

impl Unit {
    /// Whether values of this unit are whole numbers, and so are stored as
    /// integers rather than reals.
    #[inline]
    pub const fn is_discrete(self) -> bool {
        matches!(
            self,
            Unit::Bool | Unit::Choice(..) | Unit::Count | Unit::Semitones
        )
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
            Unit::Cents => " cents",
            Unit::Semitones => " st",
            Unit::Degrees => "\u{b0}",
            Unit::Metres => " m",
            Unit::Q | Unit::Bool | Unit::Choice(..) | Unit::Count => "",
        }
    }
}

/// What a parameter's travel is measured in: whole numbers for the units that
/// count something, reals for the ones that measure it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Range {
    Real { min: f32, max: f32, default: f32 },
    Int { min: i64, max: i64, default: i64 },
    Bool { default: bool },
}

impl Range {
    /// The ends and the default as a slider works in them. A control's travel
    /// is a real however the value is denoted, which is the one place a whole
    /// number is still allowed to widen.
    #[inline]
    pub const fn min_f32(self) -> f32 {
        match self {
            Range::Real { min, .. } => min,
            Range::Int { min, .. } => min as f32,
            Range::Bool { .. } => 0.0,
        }
    }

    #[inline]
    pub const fn max_f32(self) -> f32 {
        match self {
            Range::Real { max, .. } => max,
            Range::Int { max, .. } => max as f32,
            Range::Bool { .. } => 1.0,
        }
    }

    #[inline]
    pub const fn default_f32(self) -> f32 {
        match self {
            Range::Real { default, .. } => default,
            Range::Int { default, .. } => default as f32,
            Range::Bool { default } => {
                if default {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// A value on its way to a parameter, as whatever the control that produced it
/// was working in. A switch arrives as a switch rather than as a number that
/// happens to be one or zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Setting {
    Real(f32),
    Int(i64),
    Bool(bool),
}

/// One of a plugin's parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamDesc {
    pub key: &'static str,
    pub range: Range,
    pub unit: Unit,
}

impl ParamDesc {
    const fn new(key: &'static str, min: f32, max: f32, default: f32, unit: Unit) -> Self {
        Self {
            key,
            range: Range::Real { min, max, default },
            unit,
        }
    }

    const fn whole(key: &'static str, min: i64, max: i64, default: i64, unit: Unit) -> Self {
        Self {
            key,
            range: Range::Int { min, max, default },
            unit,
        }
    }

    const fn db(key: &'static str, min: f32, max: f32, default: f32) -> Self {
        Self::new(key, min, max, default, Unit::Db)
    }

    const fn hz(key: &'static str, default: f32) -> Self {
        Self::new(key, MIN_HZ, MAX_HZ, default, Unit::Hz)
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
        Self {
            key,
            range: Range::Bool { default },
            unit: Unit::Bool,
        }
    }

    const fn choice(key: &'static str, names: &'static [&'static str], default: usize) -> Self {
        Self::whole(
            key,
            0,
            (names.len() - 1) as i64,
            default as i64,
            Unit::Choice(names),
        )
    }

    const fn count(key: &'static str, max: usize, default: usize) -> Self {
        Self::whole(key, 0, max as i64, default as i64, Unit::Count)
    }

    /// The ends and the default as a control's travel works in them.
    #[inline]
    pub const fn min_f32(&self) -> f32 {
        self.range.min_f32()
    }

    #[inline]
    pub const fn max_f32(&self) -> f32 {
        self.range.max_f32()
    }

    #[inline]
    pub const fn default_f32(&self) -> f32 {
        self.range.default_f32()
    }

    /// The ends and the default of a parameter that counts, as whole numbers.
    /// A real parameter answers by truncating, which no caller should be
    /// asking for and none does.
    #[inline]
    pub const fn min_i64(&self) -> i64 {
        match self.range {
            Range::Int { min, .. } => min,
            Range::Bool { .. } => 0,
            Range::Real { min, .. } => min as i64,
        }
    }

    #[inline]
    pub const fn max_i64(&self) -> i64 {
        match self.range {
            Range::Int { max, .. } => max,
            Range::Bool { .. } => 1,
            Range::Real { max, .. } => max as i64,
        }
    }

    #[inline]
    pub const fn default_i64(&self) -> i64 {
        match self.range {
            Range::Int { default, .. } => default,
            Range::Bool { default } => default as i64,
            Range::Real { default, .. } => default as i64,
        }
    }

    /// The default as the kind of thing this parameter is.
    #[inline]
    pub const fn default_setting(&self) -> Setting {
        match self.range {
            Range::Real { default, .. } => Setting::Real(default),
            Range::Int { default, .. } => Setting::Int(default),
            Range::Bool { default } => Setting::Bool(default),
        }
    }

    /// The default of a switch.
    #[inline]
    pub const fn default_bool(&self) -> bool {
        match self.range {
            Range::Bool { default } => default,
            Range::Int { default, .. } => default != 0,
            Range::Real { default, .. } => default != 0.0,
        }
    }

    /// A proportion, always over the whole of the range it is a proportion of.
    /// Fixing the range here is what lets a control read as a percentage
    /// without every table having to repeat where nothing and everything are.
    const fn percent(key: &'static str, default: f32) -> Self {
        Self::new(key, 0.0, 100.0, default, Unit::Percent)
    }

    /// A stored value as the number the audio thread works in.
    pub fn decode(&self, value: &Value) -> f32 {
        match self.range {
            Range::Real { min, max, default } => {
                let Some(raw) = value.as_f64() else {
                    return default;
                };

                let raw = raw as f32;

                if !raw.is_finite() {
                    return default;
                }

                raw.clamp(min, max)
            }
            Range::Int { .. } => self.decode_i64(value) as f32,
            Range::Bool { .. } => {
                if self.decode_bool(value) {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }

    /// A stored value as the whole number it counts.
    pub fn decode_i64(&self, value: &Value) -> i64 {
        match self.range {
            Range::Int { min, max, default } => value.to_i64().unwrap_or(default).clamp(min, max),
            Range::Bool { .. } => self.decode_bool(value) as i64,
            Range::Real { .. } => self.decode(value) as i64,
        }
    }

    /// A stored value as the switch it sets. A counted parameter is on when it
    /// is not zero.
    pub fn decode_bool(&self, value: &Value) -> bool {
        match self.range {
            Range::Bool { default } => value.as_bool().unwrap_or(default),
            Range::Int { .. } => self.decode_i64(value) != 0,
            Range::Real { .. } => self.decode(value) != 0.0,
        }
    }

    /// A number as the value to store for it.
    pub fn encode(&self, value: f32) -> Value {
        match self.range {
            Range::Real { min, max, default } => {
                let value = if value.is_finite() {
                    value.clamp(min, max)
                } else {
                    default
                };

                Value::f64(value as f64)
            }
            Range::Int { .. } => {
                if value.is_finite() {
                    self.encode_i64(value.round() as i64)
                } else {
                    self.encoded_default()
                }
            }
            Range::Bool { .. } => Value::bool(value >= 0.5),
        }
    }

    /// A control's answer as the value to store for it, converting only where
    /// the control and the parameter disagree about what it is.
    pub fn encode_setting(&self, value: Setting) -> Value {
        match value {
            Setting::Real(value) => self.encode(value),
            Setting::Int(value) => self.encode_i64(value),
            Setting::Bool(value) => self.encode_bool(value),
        }
    }

    /// A whole number as the value to store for it.
    pub fn encode_i64(&self, value: i64) -> Value {
        match self.range {
            Range::Int { min, max, .. } => Value::i64(value.clamp(min, max)),
            Range::Bool { .. } => Value::bool(value != 0),
            Range::Real { .. } => self.encode(value as f32),
        }
    }

    /// A switch as the value to store for it.
    pub fn encode_bool(&self, value: bool) -> Value {
        match self.range {
            Range::Bool { .. } => Value::bool(value),
            Range::Int { .. } => self.encode_i64(value as i64),
            Range::Real { .. } => self.encode(value as i64 as f32),
        }
    }

    /// The parameter's default, as it would be stored.
    #[inline]
    pub fn encoded_default(&self) -> Value {
        match self.range {
            Range::Real { default, .. } => Value::f64(default as f64),
            Range::Int { default, .. } => Value::i64(default),
            Range::Bool { default } => Value::bool(default),
        }
    }
}

/// Everything about one builtin plugin.
#[derive(Debug, Clone, Copy)]
pub struct PluginDescriptor {
    pub kind: PluginKind,
    pub source: Source,
    pub inputs: &'static [InputDesc],
    pub outputs: &'static [OutputDesc],
    pub params: &'static [ParamDesc],
    /// **How many samples late everything this plugin passes comes out**,
    /// whatever it is set to. A plugin whose delay is a setting, such as the
    /// limiter's lookahead or the alignment delay, declares none here: that
    /// delay is what it was asked for.
    pub latency: usize,
    /// **Whether there is nothing for this plugin to do on fewer than two
    /// channels**, so it is not offered to a strip that has fewer.
    pub stereo_only: bool,
}

impl PluginDescriptor {
    /// **How many samples late this plugin passes everything at `rate`**, with
    /// `value` giving a parameter's value by its index: what it declares, plus
    /// the limiter's lookahead. The alignment delay is left out, since holding
    /// the sound back is what it was asked to do.
    pub fn delay_frames(&self, value: impl Fn(usize) -> f32, rate: f32) -> usize {
        let set = match self.kind {
            PluginKind::Limiter => {
                let ms = value(limiter::LOOKAHEAD).clamp(0.0, limiter::MAX_LOOKAHEAD_MS);
                let frames = (ms * 0.001 * rate).round();

                if frames.is_finite() && frames > 0.0 {
                    frames as usize
                } else {
                    0
                }
            }
            _ => 0,
        };

        self.latency + set
    }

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
        self.params.iter().map(|p| p.default_f32())
    }

    /// Whether this plugin declares the output at `index`.
    #[inline]
    pub fn has_output(&self, index: usize) -> bool {
        index < self.outputs.len()
    }

    /// Whether this plugin has a detector that can be keyed from elsewhere.
    ///
    /// Asked of the input's role and not of how many inputs there are, because
    /// a synthesizer declares an input at [`INPUT_KEY`] that is notes and not a
    /// detector; counting would give it a sidechain it has no detector for.
    #[inline]
    pub fn takes_key(&self) -> bool {
        matches!(self.role(INPUT_KEY), Some(SignalRole::Control))
    }

    /// What the input at `index` carries, or nothing where the plugin declares
    /// no such input.
    #[inline]
    pub fn role(&self, index: usize) -> Option<SignalRole> {
        self.inputs.get(index).map(|input| input.role)
    }

    /// **Which input takes MIDI**, located by role rather than named by a
    /// constant: which slot it is belongs to the plugin, and only a plugin that
    /// declares one can be handed events at all.
    #[inline]
    pub fn notes_input(&self) -> Option<usize> {
        self.inputs.iter().position(|input| input.role.is_midi())
    }

    /// Whether this plugin puts out audio nothing upstream gave it, given
    /// whether notes reach the chain it stands in. See [`Source`], and
    /// `Inserts::produces_audio` in livemix, which is what asks.
    #[inline]
    pub fn produces_audio(&self, notes: bool) -> bool {
        match self.source {
            Source::Nothing => false,
            Source::Audio => true,
            Source::Notes => notes,
        }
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
        PluginKind::Chorus => &CHORUS,
        PluginKind::Phaser => &PHASER,
        PluginKind::Saturation => &SATURATION,
        PluginKind::StereoWidth => &STEREO_WIDTH,
        PluginKind::Position => &POSITION,
        PluginKind::Transient => &TRANSIENT,
        PluginKind::DeEsser => &DE_ESSER,
        PluginKind::Amplifier => &AMPLIFIER,
        PluginKind::Voice => &VOICE,
        PluginKind::Pitch => &PITCH,
        PluginKind::Synth => &SYNTH,
    }
}

/// Inputs for a plugin that only processes what it is given.
static AUDIO_ONLY: &[InputDesc] = &[InputDesc {
    name: "in",
    role: SignalRole::Audio,
}];

/// **Inputs for a plugin that makes its audio out of notes.** The notes input
/// is what routing offers as a MIDI endpoint and what the chain delivers events
/// through; a synthesizer whose audio input alone was declared took notes by
/// standing in the chain, which is not a route anyone could see or unmake.
static AUDIO_AND_NOTES: &[InputDesc] = &[
    InputDesc {
        name: "in",
        role: SignalRole::Audio,
    },
    InputDesc {
        name: "notes",
        role: SignalRole::Midi,
    },
];

/// Inputs for a plugin whose detector can be fed from elsewhere.
static AUDIO_AND_KEY: &[InputDesc] = &[
    InputDesc {
        name: "in",
        role: SignalRole::Audio,
    },
    InputDesc {
        name: "key",
        role: SignalRole::Control,
    },
];

/// Outputs for a plugin that hands back only what it was given.
static MAIN_ONLY: &[OutputDesc] = &[OutputDesc { name: "out" }];

/// Outputs for a plugin that can hand back the two halves of its mix as well.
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
    pub const MAX_BANDS: usize = 16;

    /// How many bands a new equalizer starts with.
    pub const DEFAULT_BANDS: usize = 4;

    /// How far a band or the output moves the signal, in either direction.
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
    pub fn bands(count: i64) -> usize {
        (count.max(0) as usize).min(MAX_BANDS)
    }

    /// How many second-order sections a stored slope means.
    #[inline]
    pub fn stages(slope: i64) -> usize {
        (slope.max(0) as usize).min(MAX_STAGES - 1) + 1
    }

    /// The total number of parameters, which is what the table below must hold.
    pub const PARAMS: usize = BAND_BASE + MAX_BANDS * BAND_STRIDE;
}

/// Build the equalizer's parameter table.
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
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: EQ_PARAMS,
    latency: 0,
    stereo_only: false,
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
    ParamDesc::toggle("stereo-link", true),
];

static COMPRESSOR: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Compressor,
    source: Source::Nothing,
    inputs: AUDIO_AND_KEY,
    outputs: MAIN_ONLY,
    params: COMPRESSOR_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices for the expander.
pub mod expander {
    pub const THRESHOLD: usize = 0;
    pub const RATIO: usize = 1;
    pub const KNEE: usize = 2;
    pub const HYSTERESIS: usize = 3;
    pub const ATTACK: usize = 4;
    pub const RELEASE: usize = 5;
    pub const HOLD: usize = 6;
    pub const RANGE: usize = 7;
    pub const MAKEUP: usize = 8;
    pub const KEY_LOW_CUT: usize = 9;
    pub const KEY_HIGH_CUT: usize = 10;
    pub const DETECTOR: usize = 11;
    pub const STEREO_LINK: usize = 12;
    pub const GATE: usize = 13;

    pub const PARAMS: usize = 14;

    /// The ratio the curve is actually evaluated at, which is [`GATE`]'s answer
    /// where it is on and [`RATIO`]'s where it is not.
    #[inline]
    pub fn ratio_of(ratio: f32, gate: bool) -> f32 {
        if gate { crate::INFINITE_RATIO } else { ratio }
    }

    /// The threshold the curve is evaluated at, which is [`THRESHOLD`] while the
    /// detector is closed and [`HYSTERESIS`] below it while it is open.
    ///
    /// One function rather than a subtraction at each end: the shaper switches
    /// on it, and a plot that drew the open curve would have to agree with the
    /// shaper about which threshold that is.
    #[inline]
    pub fn threshold_of(threshold: f32, hysteresis: f32, open: bool) -> f32 {
        if open {
            threshold - hysteresis.max(0.0)
        } else {
            threshold
        }
    }
}

static EXPANDER_PARAMS: &[ParamDesc] = &[
    ParamDesc::db("threshold", MIN_THRESHOLD_DB, 0.0, -40.0),
    ParamDesc::ratio("ratio", 1.0, 20.0, 2.0),
    ParamDesc::db("knee", 0.0, 24.0, 6.0),
    // How much quieter than the threshold a signal must fall before the detector
    // lets go, which `hold` cannot say: a hold is a time, and a signal sitting
    // *at* the threshold outlasts every time there is. Zero is one threshold both
    // ways, which is what an expander without this control already was.
    ParamDesc::db("hysteresis", 0.0, 24.0, 0.0),
    ParamDesc::ms("attack", 0.1, 100.0, 2.0),
    ParamDesc::ms("release", 5.0, 2000.0, 150.0),
    ParamDesc::ms("hold", 0.0, 1000.0, 20.0),
    // A gate that cannot close all the way is not a gate, so the range reaches
    // as far down as a level can go.
    ParamDesc::db("range", 0.0, MAX_DEPTH_DB, 40.0),
    ParamDesc::db("makeup", 0.0, MAX_MAKEUP_DB, 0.0),
    // The band the *detector* listens through, which is not the band that comes
    // out: what opens a gate on a vocal should be the vocal, not the kick
    // sharing the room with it. Both default to the ends of their travel, where
    // no section is designed and the detector hears exactly what it always did.
    ParamDesc::hz("key-low-cut", MIN_HZ),
    ParamDesc::hz("key-high-cut", MAX_HZ),
    ParamDesc::choice("detector", DETECTORS, 0),
    ParamDesc::toggle("stereo-link", true),
    // A switch beside the ratio rather than the top of its travel: an infinite
    // ratio is where an expander becomes a gate, and a slider reaching it would
    // spend 1:1 to 6:1 inside its first inch. The slider sets the slope and this
    // sets whether there is one; off, the slider's ratio comes back.
    ParamDesc::toggle("gate", false),
];

static EXPANDER: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Expander,
    source: Source::Nothing,
    inputs: AUDIO_AND_KEY,
    outputs: MAIN_ONLY,
    params: EXPANDER_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the reverb.
pub mod reverb {
    /// How many delay lines the reverberator's feedback network has.
    pub const LINES: usize = 8;

    /// How many allpass stages diffuse the input before it reaches the network.
    pub const DIFFUSERS: usize = 4;

    /// The longest a line, or the pre-delay, may be asked to hold.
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

    /// **What is left of the tail after `seconds`**, as a gain, for a decay
    /// that is an RT60 of `decay` seconds: it falls 60 dB over that time. What
    /// each line of the network is fed back by over its own length.
    #[inline]
    pub fn decay_gain(seconds: f32, decay: f32) -> f32 {
        if decay <= 0.0 || seconds <= 0.0 {
            return if seconds <= 0.0 { 1.0 } else { 0.0 };
        }

        10f32.powf(-3.0 * seconds / decay)
    }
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
    ParamDesc::hz("low-cut", 120.0),
    ParamDesc::percent("width", 100.0),
    ParamDesc::percent("mix", 30.0),
];

static REVERB: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Reverb,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_DRY_AND_WET,
    params: REVERB_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the signal generator.
pub mod generator {
    /// What the generator produces.
    pub static WAVEFORMS: &[&str] = &["Sine", "Triangle", "Saw", "Square", "White", "Pink"];

    pub const SINE: usize = 0;
    pub const TRIANGLE: usize = 1;
    pub const SAW: usize = 2;
    pub const SQUARE: usize = 3;
    pub const WHITE: usize = 4;
    pub const PINK: usize = 5;

    /// Whether a waveform is a tone, which is to say whether it has a frequency.
    #[inline]
    pub fn is_tonal(waveform: usize) -> bool {
        waveform <= SQUARE
    }

    /// **A tone at `phase` through its cycle**, from zero up to one, as the
    /// ideal shape: what the oscillator band-limits, and what the editor draws.
    /// Noise has no shape and answers silence.
    #[inline]
    pub fn shape(waveform: usize, phase: f32) -> f32 {
        match waveform {
            SINE => crate::lfo::sine_at(phase),
            TRIANGLE => 4.0 * (phase - (phase + 0.5).floor()).abs() - 1.0,
            SAW => 2.0 * phase - 1.0,
            SQUARE if phase < 0.5 => 1.0,
            SQUARE => -1.0,
            _ => 0.0,
        }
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
    source: Source::Audio,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: GENERATOR_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the voice changer.
pub mod voice {
    /// The voices, each a preset over one signal path rather than a code path
    /// of its own. The order is the order they are offered in.
    pub static VOICES: &[&str] = &[
        "Chipmunk",
        "Giant",
        "Demon",
        "Robot",
        "Radio",
        "Underwater",
        "Alien",
    ];

    pub const CHIPMUNK: usize = 0;
    pub const GIANT: usize = 1;
    pub const DEMON: usize = 2;
    pub const ROBOT: usize = 3;
    pub const RADIO: usize = 4;
    pub const UNDERWATER: usize = 5;
    pub const ALIEN: usize = 6;

    /// Whether a voice is made by shifting pitch, and so wants the window
    /// locked to what is going through it.
    #[inline]
    pub fn shifts(voice: usize) -> bool {
        matches!(voice, CHIPMUNK | GIANT | DEMON)
    }

    pub const VOICE: usize = 0;
    pub const AMOUNT: usize = 1;
    pub const MIX: usize = 2;
    pub const OUTPUT_GAIN: usize = 3;

    pub const PARAMS: usize = 4;
}

// `amount` is one control that every voice reads differently -- the size of the
// shift, the carrier a robot is built on, how hard a radio is driven, how fast a
// sweep moves -- because a voice changer with a page of controls per voice is a
// synthesizer, and this is a thing you turn on to sound different. It runs 0-100
// and each voice maps that onto its own range; the preset is what the middle of
// the range means.
static VOICE_PARAMS: &[ParamDesc] = &[
    ParamDesc::choice("voice", voice::VOICES, voice::CHIPMUNK),
    ParamDesc::percent("amount", 50.0),
    ParamDesc::percent("mix", 100.0),
    ParamDesc::db("output.gain", -24.0, 24.0, 0.0),
];

static VOICE: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Voice,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: VOICE_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the pitch shifter.
pub mod pitch {
    pub static MODES: &[&str] = &["12-TET", "Hertz", "Frequency"];

    pub const TWELVE_TET: usize = 0;
    pub const HERTZ: usize = 1;
    pub const FREQUENCY: usize = 2;

    /// [`TWELVE_TET`] and [`HERTZ`] multiply every partial by one ratio, expressed
    /// as an interval or as detuning from the current fundamental. [`FREQUENCY`]
    /// adds the same hertz to each partial, producing inharmonic output.
    /// Crossing between harmonic and additive paths uses a dip; changes within
    /// the harmonic path do not.
    #[inline]
    pub fn is_harmonic(mode: usize) -> bool {
        matches!(mode, TWELVE_TET | HERTZ)
    }

    /// How far the interval reaches, an octave either way, and the fine control
    /// beside it: a hundred cents is one note, so the two together cover every
    /// interval in the range without either of them being unusable.
    pub const MAX_NOTES: i64 = 12;
    pub const MAX_CENTS: f32 = 100.0;

    /// How far a shift in hertz reaches, either way. Read against a partial in
    /// [`HERTZ`] and against the whole spectrum in [`FREQUENCY`].
    pub const MAX_SHIFT_HZ: f32 = 1000.0;

    /// **The ratio an interval asks for**, which is the one number the shifter
    /// is handed however the two controls above were left.
    #[inline]
    pub fn ratio_of(notes: i64, cents: f32) -> f32 {
        ((notes as f32 + cents / 100.0) / 12.0).exp2()
    }

    /// Ratio moving the fundamental by `hz` while preserving harmonic spacing.
    /// Clamp to [`ratio_of`]'s travel, since both modes share the same shifter.
    /// Without a periodic fundamental, return unity.
    #[inline]
    pub fn ratio_from_hz(hz: f32, fundamental: Option<f32>) -> f32 {
        let Some(fundamental) = fundamental.filter(|f| *f > 0.0) else {
            return 1.0;
        };

        let ratio = (fundamental + hz) / fundamental;

        if !ratio.is_finite() {
            return 1.0;
        }

        ratio.clamp(ratio_of(-MAX_NOTES, 0.0), ratio_of(MAX_NOTES, 0.0))
    }

    pub const MODE: usize = 0;
    pub const NOTES: usize = 1;
    pub const CENTS: usize = 2;
    pub const SHIFT: usize = 3;
    pub const MIX: usize = 4;
    pub const OUTPUT_GAIN: usize = 5;

    pub const PARAMS: usize = 6;
}

// A shift you dial rather than pick. The voice changer next door shifts too,
// but it does so by preset -- a different question asked of the same
// machinery. `notes` and `cents` are read only in `12-TET` and `shift` only in
// the other two, so the editor offers whichever of them the mode reads and
// never all three.
static PITCH_PARAMS: &[ParamDesc] = &[
    ParamDesc::choice("mode", pitch::MODES, pitch::TWELVE_TET),
    ParamDesc::whole(
        "notes",
        -pitch::MAX_NOTES,
        pitch::MAX_NOTES,
        0,
        Unit::Semitones,
    ),
    ParamDesc::new(
        "cents",
        -pitch::MAX_CENTS,
        pitch::MAX_CENTS,
        0.0,
        Unit::Cents,
    ),
    ParamDesc::new(
        "shift",
        -pitch::MAX_SHIFT_HZ,
        pitch::MAX_SHIFT_HZ,
        0.0,
        Unit::Hz,
    ),
    ParamDesc::percent("mix", 100.0),
    ParamDesc::db("output.gain", -24.0, 24.0, 0.0),
];

static PITCH: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Pitch,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: PITCH_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the synthesizer.
pub mod synth {
    /// What a voice is made of. The generator's table, so a waveform is named
    /// the same wherever it is picked and a person who has met one has met
    /// both.
    pub use super::generator::WAVEFORMS;

    /// **How many voices the pool is ever sized to.** It is a hard ceiling and
    /// not a preference: the pool is a fixed array so that a chord cannot make
    /// the audio thread allocate, and this is the length of that array.
    pub const MAX_VOICES: usize = 32;

    /// How many voices a new synthesizer starts with, which is enough for two
    /// hands and a sustain pedal.
    pub const DEFAULT_VOICES: usize = 8;

    /// The furthest the octave control moves a note in either direction.
    pub const MAX_OCTAVES: i64 = 4;

    /// The furthest the detune control moves a note in either direction, which
    /// is a whole semitone each way.
    pub const MAX_CENTS: f32 = 100.0;

    /// The longest a note takes to slide to the one after it.
    pub const MAX_GLIDE_MS: f32 = 2000.0;

    /// The longest an envelope stage may be asked to take.
    pub const MAX_STAGE_MS: f32 = 10_000.0;

    /// The MIDI note the tuning reference sits on, which is A440.
    pub const REFERENCE_NOTE: f32 = 69.0;

    /// What [`REFERENCE_NOTE`] sounds at.
    pub const REFERENCE_HZ: f32 = 440.0;

    /// **The furthest the bend wheel may be told to reach, either way.** Two
    /// octaves is past anything a wheel is marked for and short of the point
    /// where the top of a keyboard bends out of the sample rate on its own.
    pub const MAX_BEND_SEMITONES: i64 = 24;

    /// What the wheel reaches by default, which is the whole tone nearly every
    /// keyboard leaves the factory set to.
    pub const DEFAULT_BEND_SEMITONES: i64 = 2;

    /// **Which channel a synthesizer listens on.** The first place is every
    /// channel at once, which is what a keyboard plugged straight in wants and
    /// what one alone on its bus should keep. The rest are the sixteen MIDI
    /// channels as a player numbers them, from one.
    pub static CHANNELS: &[&str] = &[
        "Omni", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
        "16",
    ];

    pub const WAVEFORM: usize = 0;
    pub const VOICES: usize = 1;
    pub const ATTACK: usize = 2;
    pub const DECAY: usize = 3;
    pub const SUSTAIN: usize = 4;
    pub const RELEASE: usize = 5;
    pub const CUTOFF: usize = 6;
    pub const RESONANCE: usize = 7;
    pub const OCTAVE: usize = 8;
    pub const DETUNE: usize = 9;
    pub const GLIDE: usize = 10;
    pub const LEVEL: usize = 11;
    pub const BEND_RANGE: usize = 12;
    pub const PRESSURE: usize = 13;
    pub const CHANNEL: usize = 14;

    pub const PARAMS: usize = 15;

    /// The MIDI channel a stored [`CHANNEL`] names, or `None` where it names
    /// every one. The stored value is a place in [`CHANNELS`], so it is one
    /// ahead of the channel on the wire; anything outside the table is read as
    /// omni, which is the setting that hears whatever a stored value meant.
    #[inline]
    pub fn channel(choice: i64) -> Option<u8> {
        let channel = u8::try_from(choice.checked_sub(1)?).ok()?;
        (usize::from(channel) < CHANNELS.len() - 1).then_some(channel)
    }

    /// How many voices a stored [`VOICES`] means. Never zero: a synthesizer
    /// with no voices at all is a plugin that can only ever be silent, and a
    /// stored count that says so is a value somebody has to be able to get back
    /// out of.
    #[inline]
    pub fn voices(count: i64) -> usize {
        (count.max(1) as usize).min(MAX_VOICES)
    }

    /// **Where a note's envelope stands `at` milliseconds after it starts**,
    /// between nothing and full, for a key let go after `held` milliseconds.
    /// Every stage is a straight line: the attack rises over its time, the
    /// decay falls to the sustain over its time, and the release falls at the
    /// rate that would take full scale to nothing over its time, so it is
    /// shorter from a lower sustain. A key let go early releases from wherever
    /// the envelope had got to.
    pub fn envelope(
        attack: f32,
        decay: f32,
        sustain: f32,
        release: f32,
        held: f32,
        at: f32,
    ) -> f32 {
        let sustain = sustain.clamp(0.0, 1.0);

        let before = |at: f32| {
            if at < attack {
                at / attack.max(f32::EPSILON)
            } else if at < attack + decay {
                1.0 - (1.0 - sustain) * (at - attack) / decay.max(f32::EPSILON)
            } else {
                sustain
            }
        };

        if at <= held {
            return before(at.max(0.0));
        }

        let from = before(held.max(0.0));
        let fallen = (at - held) / release.max(f32::EPSILON);

        (from - fallen).max(0.0)
    }

    /// What a MIDI note number sounds at, in hertz. Fractional notes are
    /// allowed, because a glide and a detune both land between two keys.
    #[inline]
    pub fn note_hz(note: f32) -> f32 {
        REFERENCE_HZ * ((note - REFERENCE_NOTE) / 12.0).exp2()
    }
}

// **A synthesizer adds rather than mixes, so it has a level and no wet/dry.**
// A generator is inserted to replace what a strip is carrying, which is what
// its `mix` is for; a synthesizer is inserted to play alongside it, so what it
// makes is summed with the strip exactly as a second source routed in would be.
//
// `cutoff` starts wide open and `resonance` at the Butterworth Q, so a
// synthesizer straight out of the picker sounds like the waveform that was
// picked and nothing else.
static SYNTH_PARAMS: &[ParamDesc] = &[
    ParamDesc::choice("waveform", synth::WAVEFORMS, generator::SAW),
    ParamDesc::count("voices", synth::MAX_VOICES, synth::DEFAULT_VOICES),
    ParamDesc::ms("attack", 0.0, synth::MAX_STAGE_MS, 5.0),
    ParamDesc::ms("decay", 0.0, synth::MAX_STAGE_MS, 200.0),
    ParamDesc::percent("sustain", 70.0),
    ParamDesc::ms("release", 0.0, synth::MAX_STAGE_MS, 120.0),
    ParamDesc::hz("cutoff", MAX_HZ),
    ParamDesc::q("resonance", core::f32::consts::FRAC_1_SQRT_2),
    ParamDesc::whole(
        "octave",
        -synth::MAX_OCTAVES,
        synth::MAX_OCTAVES,
        0,
        Unit::Count,
    ),
    ParamDesc::new(
        "detune",
        -synth::MAX_CENTS,
        synth::MAX_CENTS,
        0.0,
        Unit::Cents,
    ),
    ParamDesc::ms("glide", 0.0, synth::MAX_GLIDE_MS, 0.0),
    ParamDesc::db("level", MIN_LEVEL_DB, 0.0, -12.0),
    // **How far the wheel reaches is a setting and never a guess.** A bend is
    // sent as a fraction of full travel and says nothing about how far that is,
    // so a synthesizer that picked its own range would play a different
    // interval from the one under the player's hand.
    ParamDesc::whole(
        "bend-range",
        0,
        synth::MAX_BEND_SEMITONES,
        synth::DEFAULT_BEND_SEMITONES,
        Unit::Semitones,
    ),
    // Pressure only ever adds, so nothing at all is the setting that leaves a
    // keyboard sending aftertouch sounding exactly as one that sends none.
    ParamDesc::percent("pressure", 0.0),
    ParamDesc::choice("midi-channel", synth::CHANNELS, 0),
];

static SYNTH: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Synth,
    source: Source::Notes,
    inputs: AUDIO_AND_NOTES,
    outputs: MAIN_ONLY,
    params: SYNTH_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the peak limiter.
pub mod limiter {
    /// The longest the limiter may be asked to look ahead.
    pub const MAX_LOOKAHEAD_MS: f32 = 10.0;

    pub const CEILING: usize = 0;
    pub const LOOKAHEAD: usize = 1;
    pub const RELEASE: usize = 2;
    pub const STEREO_LINK: usize = 3;

    pub const PARAMS: usize = 4;

    /// **The gain a peak of `level` is brought back to `ceiling` by**, both
    /// linear: unity at or under the ceiling, and the ceiling over the level
    /// above it.
    #[inline]
    pub fn gain(level: f32, ceiling: f32) -> f32 {
        if level > ceiling {
            ceiling / level
        } else {
            1.0
        }
    }

    /// Where a peak of `level` decibels comes out against a ceiling of
    /// `ceiling` decibels, which is the curve the editor draws.
    #[inline]
    pub fn out_db(level: f32, ceiling: f32) -> f32 {
        let gain = gain(crate::from_db(level), crate::from_db(ceiling));
        level + crate::to_db(gain)
    }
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
    ParamDesc::toggle("stereo-link", true),
];

// A limiter declares no key input. Keying one off something else is a ducker's
// job, and a ceiling that is held against a signal other than the one leaving
// is not a ceiling at all.
static LIMITER: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Limiter,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: LIMITER_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the alignment delay.
pub mod align {
    /// The longest offset worth offering, in milliseconds.
    pub const MAX_DELAY_MS: f32 = 500.0;

    pub const DELAY: usize = 0;

    pub const PARAMS: usize = 1;
}

static ALIGN_PARAMS: &[ParamDesc] = &[ParamDesc::ms("delay", 0.0, align::MAX_DELAY_MS, 0.0)];

static ALIGN: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Align,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: ALIGN_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the echo.
pub mod delay {
    /// The longest repeat, in milliseconds.
    pub const MAX_TIME_MS: f32 = 2000.0;

    /// How hard the loop may be driven.
    pub const MAX_FEEDBACK: f32 = 95.0;

    pub const TIME: usize = 0;
    pub const FEEDBACK: usize = 1;
    pub const DAMPING: usize = 2;
    pub const LOW_CUT: usize = 3;
    pub const MIX: usize = 4;

    pub const PARAMS: usize = 5;

    /// **How loud repeat `repeat` is**, counting the first as zero, for a
    /// feedback given as a share: each pass round the loop multiplies by it.
    /// Damping and low cut only take more away.
    #[inline]
    pub fn repeat_gain(feedback: f32, repeat: u32) -> f32 {
        feedback
            .clamp(0.0, MAX_FEEDBACK * 0.01)
            .powi(repeat.min(i32::MAX as u32) as i32)
    }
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
    ParamDesc::hz("low-cut", 150.0),
    ParamDesc::percent("mix", 30.0),
];

static DELAY: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Delay,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_DRY_AND_WET,
    params: DELAY_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the chorus and flanger.
pub mod chorus {
    /// The two sounds one modulated delay makes: a chorus thickens with
    /// detuned copies, a flanger sweeps a comb through the signal by feeding
    /// its copy back.
    pub static EFFECTS: &[&str] = &["Chorus", "Flanger"];

    pub const CHORUS: usize = 0;
    pub const FLANGER: usize = 1;

    /// The slowest and fastest the sweep may be asked to move.
    pub const MIN_RATE_HZ: f32 = 0.05;
    pub const MAX_RATE_HZ: f32 = 10.0;

    /// The shortest and longest centre delay.
    pub const MIN_DELAY_MS: f32 = 0.5;
    pub const MAX_DELAY_MS: f32 = 25.0;

    /// How hard the flanger's loop may be driven, either polarity.
    pub const MAX_FEEDBACK: f32 = 95.0;

    /// How many copies a chorus can read off its line.
    pub const MAX_VOICES: usize = 4;

    /// How far apart the two sides' sweeps can be.
    pub const MAX_PHASE: f32 = 180.0;

    /// The share of the centre delay a full depth swings either side of it.
    /// Short of one, so the read never reaches the sample being written.
    pub const SWEEP: f32 = 0.9;

    pub const EFFECT: usize = 0;
    pub const RATE: usize = 1;
    pub const DEPTH: usize = 2;
    pub const DELAY: usize = 3;
    pub const FEEDBACK: usize = 4;
    pub const VOICES: usize = 5;
    pub const SPREAD: usize = 6;
    pub const PHASE: usize = 7;
    pub const MIX: usize = 8;

    pub const PARAMS: usize = 9;

    /// Whether an effect feeds its copy back, and so reads [`FEEDBACK`].
    #[inline]
    pub fn feeds_back(effect: usize) -> bool {
        effect == FLANGER
    }

    /// The delay one copy reads at, given the centre delay, the depth as a
    /// share, and where the oscillator stands between -1 and 1.
    #[inline]
    pub fn swept(delay: f32, depth: f32, lfo: f32) -> f32 {
        delay * (1.0 + SWEEP * depth.clamp(0.0, 1.0) * lfo.clamp(-1.0, 1.0))
    }

    /// The longest any copy reads at, which is what the line must hold and
    /// what the tail is counted from.
    #[inline]
    pub fn longest(delay: f32, depth: f32) -> f32 {
        swept(delay, depth, 1.0)
    }

    /// Where voice `voice` stands in the cycle relative to the first, given
    /// the spread as a share. Counted against [`MAX_VOICES`] rather than the
    /// voices playing, so a voice added or taken away moves no other voice.
    #[inline]
    pub fn voice_offset(voice: usize, spread: f32) -> f32 {
        spread.clamp(0.0, 1.0) * voice as f32 / MAX_VOICES as f32
    }
}

// One delay line read at copies whose length a slow oscillator sweeps. The
// chorus reads it as it is; the flanger feeds its copy back, which is the one
// control only it reads, so the editor offers `feedback` for a flanger alone.
static CHORUS_PARAMS: &[ParamDesc] = &[
    ParamDesc::choice("effect", chorus::EFFECTS, chorus::CHORUS),
    ParamDesc::new(
        "rate",
        chorus::MIN_RATE_HZ,
        chorus::MAX_RATE_HZ,
        0.8,
        Unit::Hz,
    ),
    ParamDesc::percent("depth", 40.0),
    ParamDesc::ms("delay", chorus::MIN_DELAY_MS, chorus::MAX_DELAY_MS, 12.0),
    ParamDesc::new(
        "feedback",
        -chorus::MAX_FEEDBACK,
        chorus::MAX_FEEDBACK,
        50.0,
        Unit::Percent,
    ),
    ParamDesc::whole("voices", 1, chorus::MAX_VOICES as i64, 2, Unit::Count),
    ParamDesc::percent("spread", 50.0),
    ParamDesc::new("phase", 0.0, chorus::MAX_PHASE, 90.0, Unit::Degrees),
    ParamDesc::percent("mix", 50.0),
];

static CHORUS: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Chorus,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_DRY_AND_WET,
    params: CHORUS_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the phaser.
pub mod phaser {
    /// How many allpass sections the chain can be. Each pair is one notch,
    /// so the choice is offered in pairs.
    pub static STAGES_CHOICES: &[&str] = &["2", "4", "6", "8", "10", "12"];

    /// Where a new phaser starts in [`STAGES_CHOICES`]: four sections, two
    /// notches.
    pub const DEFAULT_STAGES: usize = 1;

    /// The most sections there are.
    pub const MAX_STAGES: usize = 12;

    /// The slowest and fastest the sweep may be asked to move.
    pub const MIN_RATE_HZ: f32 = 0.05;
    pub const MAX_RATE_HZ: f32 = 10.0;

    /// How hard the loop may be driven, either polarity.
    pub const MAX_FEEDBACK: f32 = 95.0;

    /// How far apart the two sides' sweeps can be.
    pub const MAX_PHASE: f32 = 180.0;

    /// How many octaves either side of the centre a full depth sweeps.
    pub const OCTAVES: f32 = 2.0;

    pub const STAGES: usize = 0;
    pub const RATE: usize = 1;
    pub const DEPTH: usize = 2;
    pub const CENTER: usize = 3;
    pub const FEEDBACK: usize = 4;
    pub const PHASE: usize = 5;
    pub const MIX: usize = 6;

    pub const PARAMS: usize = 7;

    /// How many sections a stored [`STAGES`] means.
    #[inline]
    pub fn stages(choice: i64) -> usize {
        (choice.clamp(0, STAGES_CHOICES.len() as i64 - 1) as usize + 1) * 2
    }

    /// The frequency the sections are tuned to, given the centre, the depth as
    /// a share, and where the oscillator stands between -1 and 1. Swept in
    /// octaves, so the sweep sounds as wide above the centre as below it.
    #[inline]
    pub fn swept(center: f32, depth: f32, lfo: f32) -> f32 {
        let octaves = OCTAVES * depth.clamp(0.0, 1.0) * lfo.clamp(-1.0, 1.0);
        (center * octaves.exp2()).clamp(super::MIN_HZ, super::MAX_HZ)
    }
}

static PHASER_PARAMS: &[ParamDesc] = &[
    ParamDesc::choice("stages", phaser::STAGES_CHOICES, phaser::DEFAULT_STAGES),
    ParamDesc::new(
        "rate",
        phaser::MIN_RATE_HZ,
        phaser::MAX_RATE_HZ,
        0.5,
        Unit::Hz,
    ),
    ParamDesc::percent("depth", 70.0),
    ParamDesc::hz("center", 800.0),
    ParamDesc::new(
        "feedback",
        -phaser::MAX_FEEDBACK,
        phaser::MAX_FEEDBACK,
        30.0,
        Unit::Percent,
    ),
    ParamDesc::new("phase", 0.0, phaser::MAX_PHASE, 90.0, Unit::Degrees),
    ParamDesc::percent("mix", 50.0),
];

static PHASER: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Phaser,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_DRY_AND_WET,
    params: PHASER_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the saturator.
pub mod saturation {
    /// The shapes a driven signal can be bent through.
    pub static CURVES: &[&str] = &["Soft clip", "Tape", "Hard clip"];

    pub const SOFT: usize = 0;
    pub const TAPE: usize = 1;
    pub const HARD: usize = 2;

    /// The most a signal can be driven into the curve.
    pub const MAX_DRIVE_DB: f32 = 36.0;

    /// How far the tone tilts the spectrum either way about [`TILT_HZ`].
    pub const MAX_TILT_DB: f32 = 12.0;

    /// The frequency the tone tilts about.
    pub const TILT_HZ: f32 = 1000.0;

    /// **How much sooner the tape curve's lower half bends than its upper**,
    /// which is what gives it the even harmonics a symmetric curve cannot make.
    const TAPE_SKEW: f32 = 1.25;

    pub const CURVE: usize = 0;
    pub const DRIVE: usize = 1;
    pub const TONE: usize = 2;
    pub const OUTPUT_GAIN: usize = 3;
    pub const MIX: usize = 4;

    pub const PARAMS: usize = 5;

    /// **A sample bent through `curve`.** Each passes a quiet signal at the
    /// level it arrived at and never puts out more than full scale, so drive is
    /// the only thing that decides how hard the curve is worked. The tape curve
    /// bends its two halves differently and so leaves an offset behind, which
    /// whatever runs it takes away.
    #[inline]
    pub fn shape(curve: usize, x: f32) -> f32 {
        match curve {
            HARD => x.clamp(-1.0, 1.0),
            TAPE if x < 0.0 => (x * TAPE_SKEW).tanh() / TAPE_SKEW,
            _ => x.tanh(),
        }
    }
}

static SATURATION_PARAMS: &[ParamDesc] = &[
    ParamDesc::choice("curve", saturation::CURVES, saturation::SOFT),
    ParamDesc::db("drive", 0.0, saturation::MAX_DRIVE_DB, 6.0),
    ParamDesc::db(
        "tone",
        -saturation::MAX_TILT_DB,
        saturation::MAX_TILT_DB,
        0.0,
    ),
    ParamDesc::db("output.gain", -24.0, 24.0, 0.0),
    ParamDesc::percent("mix", 100.0),
];

static SATURATION: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Saturation,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: SATURATION_PARAMS,
    latency: crate::oversample::LATENCY,
    stereo_only: false,
};

/// Parameter indices and layout for the stereo imager.
pub mod stereo_width {
    /// The widest the difference between the sides can be made, against the
    /// hundred that leaves it as it is.
    pub const MAX_WIDTH: f32 = 200.0;

    /// How far either half can be turned up or down.
    pub const MAX_GAIN_DB: f32 = 12.0;

    pub const WIDTH: usize = 0;
    pub const MID_GAIN: usize = 1;
    pub const SIDE_GAIN: usize = 2;
    pub const SIDE_LOW_CUT: usize = 3;
    pub const BALANCE: usize = 4;

    pub const PARAMS: usize = 5;

    /// Whether a side low cut at `hz` cuts anything: at the bottom of its
    /// travel it is off.
    #[inline]
    pub fn cuts(hz: f32) -> bool {
        hz > super::MIN_HZ
    }

    /// **The mid and the side gains** for a width given in percent and the two
    /// trims in decibels: the side is scaled by the width as well as its trim.
    #[inline]
    pub fn gains(width: f32, mid_db: f32, side_db: f32) -> (f32, f32) {
        (
            crate::from_db(mid_db),
            width * 0.01 * crate::from_db(side_db),
        )
    }

    /// A pair of sides as their mid and their side.
    #[inline]
    pub fn split(left: f32, right: f32) -> (f32, f32) {
        ((left + right) * 0.5, (left - right) * 0.5)
    }

    /// A mid and a side put back together as the two sides.
    #[inline]
    pub fn join(mid: f32, side: f32) -> (f32, f32) {
        (mid + side, mid - side)
    }

    /// What each side is multiplied by for a balance between -1, the left
    /// alone, and 1, the right alone. The side balanced toward stays at full
    /// level.
    #[inline]
    pub fn balance(balance: f32) -> (f32, f32) {
        let balance = if balance.is_finite() {
            balance.clamp(-1.0, 1.0)
        } else {
            0.0
        };

        ((1.0 - balance).min(1.0), (1.0 + balance).min(1.0))
    }
}

// Width is the difference between the sides as a share of what it was, so a
// hundred is the signal as it came, nothing is mono and two hundred is twice
// as wide. The side low cut starts off, at the bottom of its travel.
static STEREO_WIDTH_PARAMS: &[ParamDesc] = &[
    ParamDesc::new("width", 0.0, stereo_width::MAX_WIDTH, 100.0, Unit::Percent),
    ParamDesc::db(
        "mid.gain",
        -stereo_width::MAX_GAIN_DB,
        stereo_width::MAX_GAIN_DB,
        0.0,
    ),
    ParamDesc::db(
        "side.gain",
        -stereo_width::MAX_GAIN_DB,
        stereo_width::MAX_GAIN_DB,
        0.0,
    ),
    ParamDesc::hz("side.low-cut", MIN_HZ),
    ParamDesc::new("balance", -100.0, 100.0, 0.0, Unit::Percent),
];

static STEREO_WIDTH: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::StereoWidth,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: STEREO_WIDTH_PARAMS,
    latency: 0,
    stereo_only: true,
};

/// **Parameter indices and the head model for the positioner**, which places
/// a source around the listener with a computed head: an arrival-time
/// difference between the ears, a shadow on the far ear, a height and a
/// front/back colouring, and a level falling with distance.
///
/// Coordinates are metres with the listener's head at the origin: forward,
/// left and up are positive. The direction left/right is degrees with left
/// positive, so both modes agree on which way is which.
pub mod position {
    /// The two ways a place is described.
    pub static MODES: &[&str] = &["Position", "Angles"];

    /// Forward, left and up in metres.
    pub const BY_POSITION: i64 = 0;
    /// Direction and height in degrees, and a distance.
    pub const BY_ANGLES: i64 = 1;

    /// The furthest a source can be in any one coordinate, and away in all.
    /// A position further away than this renders at this distance, in its own
    /// direction, so every place one mode can render the other can describe.
    pub const MAX_METRES: f32 = 20.0;

    /// The distance at which the level is unchanged. Closer stays at it.
    pub const UNITY_DISTANCE: f32 = 1.0;

    /// Half the width of an average head, in metres.
    pub const HEAD_RADIUS: f32 = 0.0875;

    /// In metres per second.
    pub const SPEED_OF_SOUND: f32 = 343.0;

    /// Where the far ear's shadow turns over, and how deep it is with the
    /// source straight out to the other side.
    pub const SHADOW_HZ: f32 = 1_500.0;
    pub const SHADOW_DB: f32 = -15.0;

    /// The band overhead sources lift and sources below dip.
    pub const ABOVE_HZ: f32 = 8_000.0;
    pub const ABOVE_Q: f32 = 1.0;
    pub const ABOVE_DB: f32 = 6.0;

    /// Where a source behind is darkened, and by how much straight behind.
    pub const BACK_HZ: f32 = 4_000.0;
    pub const BACK_DB: f32 = -8.0;

    pub const MODE: usize = 0;
    pub const FORWARD: usize = 1;
    pub const LEFT: usize = 2;
    pub const UP: usize = 3;
    pub const DIRECTION: usize = 4;
    pub const HEIGHT: usize = 5;
    pub const DISTANCE: usize = 6;

    pub const PARAMS: usize = 7;

    /// **Where a source is**: a unit direction and a distance in metres.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Place {
        pub forward: f32,
        pub left: f32,
        pub up: f32,
        pub distance: f32,
    }

    impl Place {
        /// Straight ahead at unity distance.
        pub const AHEAD: Place = Place {
            forward: 1.0,
            left: 0.0,
            up: 0.0,
            distance: UNITY_DISTANCE,
        };

        /// A place from metres forward, left and up. A source at the head
        /// itself is taken to be straight ahead.
        pub fn from_position(forward: f32, left: f32, up: f32) -> Place {
            let forward = finite(forward);
            let left = finite(left);
            let up = finite(up);
            let length = (forward * forward + left * left + up * up).sqrt();

            if !length.is_finite() || length <= 1e-6 {
                return Place {
                    distance: 0.0,
                    ..Place::AHEAD
                };
            }

            Place {
                forward: forward / length,
                left: left / length,
                up: up / length,
                distance: length.min(MAX_METRES),
            }
        }

        /// A place from a direction (left positive) and a height in degrees,
        /// and a distance in metres.
        pub fn from_angles(azimuth: f32, elevation: f32, distance: f32) -> Place {
            let azimuth = finite(azimuth).to_radians();
            let elevation = finite(elevation).clamp(-90.0, 90.0).to_radians();
            let level = elevation.cos();

            Place {
                forward: level * azimuth.cos(),
                left: level * azimuth.sin(),
                up: elevation.sin(),
                distance: finite(distance).clamp(0.0, MAX_METRES),
            }
        }

        /// The place as metres forward, left and up.
        pub fn position(&self) -> (f32, f32, f32) {
            (
                self.forward * self.distance,
                self.left * self.distance,
                self.up * self.distance,
            )
        }

        /// The place as direction and height in degrees and a distance. Straight
        /// up or down has no direction, and answers straight ahead.
        pub fn angles(&self) -> (f32, f32, f32) {
            let up = self.up.clamp(-1.0, 1.0);
            let elevation = up.asin().to_degrees();

            let azimuth = if self.forward.abs() < 1e-6 && self.left.abs() < 1e-6 {
                0.0
            } else {
                self.left.atan2(self.forward).to_degrees()
            };

            (azimuth, elevation, self.distance)
        }

        /// What the source is multiplied by for its distance.
        pub fn gain(&self) -> f32 {
            UNITY_DISTANCE / self.distance.max(UNITY_DISTANCE)
        }

        /// **How much later the sound reaches the right ear than the left**, in
        /// seconds, negative when the right ear hears it first. Woodworth's
        /// formula for a sphere, over the angle out of the middle.
        pub fn arrival_difference(&self) -> f32 {
            let lateral = self.left.clamp(-1.0, 1.0).asin();
            HEAD_RADIUS / SPEED_OF_SOUND * (lateral + lateral.sin())
        }

        /// The shadow on each ear, left and right, in decibels. The ear on the
        /// side of the source is not shadowed, and straight ahead neither is.
        pub fn shadow_db(&self) -> (f32, f32) {
            let left = self.left.clamp(-1.0, 1.0);
            (SHADOW_DB * (-left).max(0.0), SHADOW_DB * left.max(0.0))
        }

        /// The lift (above) or dip (below) of the height band, in decibels.
        pub fn height_db(&self) -> f32 {
            ABOVE_DB * self.up.clamp(-1.0, 1.0)
        }

        /// How much a source behind is darkened, in decibels.
        pub fn back_db(&self) -> f32 {
            BACK_DB * (-self.forward).clamp(0.0, 1.0)
        }
    }

    /// The longest arrival difference there can be, in seconds.
    pub fn max_arrival_difference() -> f32 {
        HEAD_RADIUS / SPEED_OF_SOUND * (core::f32::consts::FRAC_PI_2 + 1.0)
    }

    /// **The place a set of parameters describes**, read through `value` in
    /// the mode it names. The one reading of these parameters, shared by the
    /// audio thread and the controls.
    pub fn place(mode: i64, value: impl Fn(usize) -> f32) -> Place {
        if mode == BY_ANGLES {
            Place::from_angles(value(DIRECTION), value(HEIGHT), value(DISTANCE))
        } else {
            Place::from_position(value(FORWARD), value(LEFT), value(UP))
        }
    }

    /// **The parameters `mode` describes `place` with**, as index and value.
    /// What a switch of mode writes, so the source stays where it was.
    pub fn describe(mode: i64, place: &Place) -> [(usize, f32); 3] {
        if mode == BY_ANGLES {
            let (direction, height, distance) = place.angles();
            [
                (DIRECTION, direction),
                (HEIGHT, height),
                (DISTANCE, distance),
            ]
        } else {
            let (forward, left, up) = place.position();
            [(FORWARD, forward), (LEFT, left), (UP, up)]
        }
    }

    /// The mode that is not `mode`.
    pub fn other(mode: i64) -> i64 {
        if mode == BY_ANGLES {
            BY_POSITION
        } else {
            BY_ANGLES
        }
    }

    /// Whether the parameter at `index` is one `mode` reads.
    pub fn reads(mode: i64, index: usize) -> bool {
        match index {
            FORWARD | LEFT | UP => mode != BY_ANGLES,
            DIRECTION | HEIGHT | DISTANCE => mode == BY_ANGLES,
            _ => true,
        }
    }

    fn finite(value: f32) -> f32 {
        if value.is_finite() { value } else { 0.0 }
    }
}

// A source starts a metre straight ahead in both modes, where it is heard at
// the level it came in at.
static POSITION_PARAMS: &[ParamDesc] = &[
    ParamDesc::choice("placement", position::MODES, position::BY_POSITION as usize),
    ParamDesc::new(
        "forward",
        -position::MAX_METRES,
        position::MAX_METRES,
        position::UNITY_DISTANCE,
        Unit::Metres,
    ),
    ParamDesc::new(
        "left",
        -position::MAX_METRES,
        position::MAX_METRES,
        0.0,
        Unit::Metres,
    ),
    ParamDesc::new(
        "up",
        -position::MAX_METRES,
        position::MAX_METRES,
        0.0,
        Unit::Metres,
    ),
    ParamDesc::new("direction", -180.0, 180.0, 0.0, Unit::Degrees),
    ParamDesc::new("height", -90.0, 90.0, 0.0, Unit::Degrees),
    ParamDesc::new(
        "distance",
        0.0,
        position::MAX_METRES,
        position::UNITY_DISTANCE,
        Unit::Metres,
    ),
];

static POSITION: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Position,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: POSITION_PARAMS,
    latency: 0,
    stereo_only: true,
};

/// Parameter indices and layout for the transient shaper.
pub mod transient {
    /// The most a start or a tail is turned up or down, in decibels.
    pub const MAX_GAIN_DB: f32 = 24.0;

    pub const ATTACK: usize = 0;
    pub const SUSTAIN: usize = 1;
    pub const SPEED: usize = 2;
    pub const OUTPUT_GAIN: usize = 3;
    pub const MIX: usize = 4;

    pub const PARAMS: usize = 5;

    /// **The change in level, in decibels**, for a sound starting by `attack`
    /// decibels and dying away by `sustain`, with the two amounts as shares
    /// between -1 and 1. At a full share a start is lifted by as much again as
    /// it stands out, and at minus a full share flattened to what follows it.
    #[inline]
    pub fn gain_db(attack: f32, sustain: f32, attack_share: f32, sustain_share: f32) -> f32 {
        let change = attack * attack_share + sustain * sustain_share;

        if change.is_finite() {
            change.clamp(-MAX_GAIN_DB, MAX_GAIN_DB)
        } else {
            0.0
        }
    }
}

// The amounts are shares either way of what the detector reads, so nothing is
// the signal as it came. Speed is how long a start is judged over, which is
// also how quickly a tail is told from the sound it follows.
static TRANSIENT_PARAMS: &[ParamDesc] = &[
    ParamDesc::new("attack.amount", -100.0, 100.0, 0.0, Unit::Percent),
    ParamDesc::new("sustain.amount", -100.0, 100.0, 0.0, Unit::Percent),
    ParamDesc::ms("speed", 5.0, 200.0, 20.0),
    ParamDesc::db("output.gain", -24.0, 24.0, 0.0),
    ParamDesc::percent("mix", 100.0),
];

static TRANSIENT: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Transient,
    source: Source::Nothing,
    inputs: AUDIO_AND_KEY,
    outputs: MAIN_ONLY,
    params: TRANSIENT_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the de-esser.
pub mod de_esser {
    /// What the reduction is applied to: the band the detector listens to, or
    /// all of the signal.
    pub static BANDS: &[&str] = &["Sibilance only", "Whole signal"];

    pub const SPLIT: usize = 0;
    pub const WIDE: usize = 1;

    /// How steeply sibilance over the threshold is pulled down.
    pub const RATIO: f32 = 4.0;

    /// The most the reduction reaches.
    pub const MAX_RANGE_DB: f32 = 24.0;

    /// How fast the reduction comes in and lets go, in milliseconds.
    pub const ATTACK_MS: f32 = 1.0;
    pub const RELEASE_MS: f32 = 60.0;

    pub const FREQ: usize = 0;
    pub const Q: usize = 1;
    pub const THRESHOLD: usize = 2;
    pub const RANGE: usize = 3;
    pub const BAND: usize = 4;
    pub const LISTEN: usize = 5;

    pub const PARAMS: usize = 6;

    /// **The reduction, in decibels and never above zero**, for a detector
    /// reading `level` decibels: [`RATIO`] above the threshold, and never
    /// deeper than `range`.
    #[inline]
    pub fn reduction_db(level: f32, threshold: f32, range: f32) -> f32 {
        let over = (level - threshold).max(0.0) * (1.0 - 1.0 / RATIO);
        let reduction = -over.min(range.max(0.0));

        if reduction.is_finite() {
            reduction
        } else {
            0.0
        }
    }

    /// Where a detector reading of `level` decibels comes out, which is the
    /// curve the editor draws.
    #[inline]
    pub fn out_db(level: f32, threshold: f32, range: f32) -> f32 {
        level + reduction_db(level, threshold, range)
    }
}

// Sibilance sits between about 4 and 10 kHz depending on the voice, so the
// band starts in the middle of it, about an octave wide.
static DE_ESSER_PARAMS: &[ParamDesc] = &[
    ParamDesc::hz("freq", 6000.0),
    ParamDesc::q("q", 1.5),
    ParamDesc::db("threshold", MIN_THRESHOLD_DB, 0.0, -30.0),
    ParamDesc::db("range", 0.0, de_esser::MAX_RANGE_DB, 12.0),
    ParamDesc::choice("band", de_esser::BANDS, de_esser::SPLIT),
    ParamDesc::toggle("listen", false),
];

static DE_ESSER: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::DeEsser,
    source: Source::Nothing,
    inputs: AUDIO_AND_KEY,
    outputs: MAIN_ONLY,
    params: DE_ESSER_PARAMS,
    latency: 0,
    stereo_only: false,
};

/// Parameter indices and layout for the amplifier.
pub mod amplifier {
    /// The furthest down the amplifier turns a signal, in decibels. Silence
    /// is the strip's mute, not a setting here.
    pub const MIN_GAIN_DB: f32 = -60.0;
    /// The furthest up it turns one, in decibels.
    pub const MAX_GAIN_DB: f32 = 24.0;

    pub const GAIN: usize = 0;

    pub const PARAMS: usize = 1;
}

static AMPLIFIER_PARAMS: &[ParamDesc] = &[ParamDesc::db(
    "gain",
    amplifier::MIN_GAIN_DB,
    amplifier::MAX_GAIN_DB,
    0.0,
)];

static AMPLIFIER: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Amplifier,
    source: Source::Nothing,
    inputs: AUDIO_ONLY,
    outputs: MAIN_ONLY,
    params: AMPLIFIER_PARAMS,
    latency: 0,
    stereo_only: false,
};

#[cfg(test)]
mod tests {
    use api::{MAX_INPUTS, PluginKind, Value};

    use super::{
        INPUT_AUDIO, INPUT_KEY, MAX_MAKEUP_DB, MIN_HZ, MIN_THRESHOLD_DB, Range, SignalRole, Source,
        Unit, align, amplifier, chorus, compressor, de_esser, delay, descriptor, eq, expander,
        generator, limiter, phaser, pitch, position, reverb, saturation, stereo_width, synth,
        transient, voice,
    };

    #[test]
    fn the_limiter_holds_every_level_above_its_ceiling_at_it() {
        assert_eq!(limiter::gain(0.5, 1.0), 1.0);
        assert!((limiter::gain(2.0, 0.5) - 0.25).abs() < 1e-6);

        assert!((limiter::out_db(-20.0, -6.0) + 20.0).abs() < 1e-3);
        assert!((limiter::out_db(0.0, -6.0) + 6.0).abs() < 1e-3);
        assert!((limiter::out_db(12.0, -1.0) + 1.0).abs() < 1e-3);
    }

    #[test]
    fn a_tone_has_the_shape_it_is_named_for() {
        for waveform in [
            generator::SINE,
            generator::TRIANGLE,
            generator::SAW,
            generator::SQUARE,
        ] {
            for step in 0..64 {
                let value = generator::shape(waveform, step as f32 / 64.0);
                assert!((-1.0..=1.0).contains(&value), "{waveform} {value}");
            }
        }

        assert!(generator::shape(generator::SINE, 0.25) > 0.999);
        assert_eq!(generator::shape(generator::TRIANGLE, 0.0), -1.0);
        assert_eq!(generator::shape(generator::TRIANGLE, 0.5), 1.0);
        assert_eq!(generator::shape(generator::SAW, 0.0), -1.0);
        assert_eq!(generator::shape(generator::SQUARE, 0.25), 1.0);
        assert_eq!(generator::shape(generator::SQUARE, 0.75), -1.0);
        assert_eq!(generator::shape(generator::WHITE, 0.3), 0.0);
    }

    #[test]
    fn repeats_and_tails_fall_as_their_settings_say() {
        assert_eq!(delay::repeat_gain(0.5, 0), 1.0);
        assert!((delay::repeat_gain(0.5, 3) - 0.125).abs() < 1e-6);
        assert!(delay::repeat_gain(5.0, 2) <= 0.95 * 0.95 + 1e-6);

        assert_eq!(reverb::decay_gain(0.0, 2.0), 1.0);
        assert!((crate::to_db(reverb::decay_gain(2.0, 2.0)) + 60.0).abs() < 0.01);
        assert!((crate::to_db(reverb::decay_gain(1.0, 2.0)) + 30.0).abs() < 0.01);
    }

    #[test]
    fn mid_and_side_come_apart_and_back_together() {
        let (mid, side) = stereo_width::split(0.75, 0.25);
        assert_eq!((mid, side), (0.5, 0.25));
        assert_eq!(stereo_width::join(mid, side), (0.75, 0.25));

        let (mid, side) = stereo_width::gains(200.0, 0.0, 0.0);
        assert!((mid - 1.0).abs() < 1e-6 && (side - 2.0).abs() < 1e-6);
        assert_eq!(stereo_width::gains(0.0, 0.0, 6.0).1, 0.0);
    }

    #[test]
    fn an_envelope_rises_falls_holds_and_releases_in_straight_lines() {
        let at = |held, ms| synth::envelope(10.0, 20.0, 0.5, 40.0, held, ms);

        assert_eq!(at(100.0, 0.0), 0.0);
        assert!((at(100.0, 5.0) - 0.5).abs() < 1e-6);
        assert!((at(100.0, 10.0) - 1.0).abs() < 1e-6);
        assert!((at(100.0, 20.0) - 0.75).abs() < 1e-6);
        assert!((at(100.0, 60.0) - 0.5).abs() < 1e-6);

        // Released from the sustain, which is half way, in half the release.
        assert!((at(100.0, 110.0) - 0.25).abs() < 1e-6);
        assert_eq!(at(100.0, 120.0), 0.0);

        // Let go mid-attack: released from where it had got to.
        assert!((at(5.0, 15.0) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn a_plugin_delays_by_what_it_declares_and_the_limiter_by_its_lookahead() {
        let lookahead =
            |ms: f32| move |index: usize| if index == limiter::LOOKAHEAD { ms } else { 0.0 };

        assert_eq!(
            descriptor(PluginKind::Saturation).delay_frames(|_| 0.0, 48_000.0),
            crate::oversample::LATENCY
        );
        assert_eq!(
            descriptor(PluginKind::Eq).delay_frames(|_| 0.0, 48_000.0),
            0
        );
        assert_eq!(
            descriptor(PluginKind::Limiter).delay_frames(lookahead(1.0), 48_000.0),
            48
        );
        assert_eq!(
            descriptor(PluginKind::Limiter).delay_frames(lookahead(50.0), 48_000.0),
            480
        );
        assert_eq!(
            descriptor(PluginKind::Align).delay_frames(|_| 5.0, 48_000.0),
            0
        );
    }

    /// **A plugin that makes audio out of notes declares an input to take them
    /// on.** The synthesizer's declaration said `Source::Notes` and listed one
    /// audio input, so the one thing that would have given routing an endpoint
    /// to offer was the one thing missing: notes arrived by the plugin standing
    /// in a bus chain, which is not a route anybody could see or unmake.
    ///
    /// Asked of every kind rather than of the synthesizer, because the pair has
    /// to stay together: a new note-driven plugin that forgets its input is a
    /// plugin nothing can be routed into.
    #[test]
    fn a_plugin_that_lives_on_notes_declares_an_input_for_them() {
        for &kind in PluginKind::ALL {
            let descriptor = descriptor(kind);
            let notes = matches!(descriptor.source, Source::Notes);

            assert_eq!(
                descriptor.notes_input().is_some(),
                notes,
                "{kind:?} disagrees about whether it takes notes in"
            );
        }
    }

    /// **A notes input is not a detector key**, though both sit at
    /// [`INPUT_KEY`]. `takes_key` counted the inputs, so declaring the
    /// synthesizer's notes input gave it a sidechain it has no detector for -
    /// and the chain would have read its events as a keyed audio signal.
    #[test]
    fn the_input_after_the_audio_one_is_a_key_only_where_its_role_says_so() {
        for &kind in PluginKind::ALL {
            let descriptor = descriptor(kind);

            assert_eq!(
                descriptor.takes_key(),
                descriptor.role(INPUT_KEY) == Some(SignalRole::Control),
                "{kind:?} claims a detector its input roles do not describe"
            );

            if let Some(notes) = descriptor.notes_input() {
                assert!(
                    !descriptor.takes_key(),
                    "{kind:?} claims both a detector and a notes input at one index"
                );

                assert_eq!(
                    descriptor.role(notes),
                    Some(SignalRole::Midi),
                    "{kind:?} located a notes input that does not carry MIDI"
                );
            }
        }
    }

    /// **A plugin's audio comes first and its MIDI endpoint last**, which is the
    /// layout a port already has and what lets one rule read both: `Chain`
    /// copies the strip's block into [`INPUT_AUDIO`] without asking, so a MIDI
    /// input that had landed at index zero would be handed samples.
    #[test]
    fn audio_inputs_precede_the_midi_endpoint() {
        for &kind in PluginKind::ALL {
            let inputs = descriptor(kind).inputs;

            assert!(
                inputs.len() <= MAX_INPUTS,
                "{kind:?} declares more inputs than a chain has room to join"
            );

            assert_eq!(
                descriptor(kind).role(INPUT_AUDIO),
                Some(SignalRole::Audio),
                "{kind:?} does not take audio on its first input"
            );

            let audio = inputs.iter().take_while(|input| !input.role.is_midi());

            assert_eq!(
                audio.count(),
                descriptor(kind).notes_input().unwrap_or(inputs.len()),
                "{kind:?} declares an input after its MIDI endpoint"
            );
        }
    }

    /// **The generator is the only builtin that makes audio out of nothing**,
    /// and until it said so its declaration was byte-for-byte an equalizer's.
    /// What reads this decides whether a strip greys, so a new plugin that
    /// forgets to declare itself is a live channel drawn dead.
    #[test]
    fn a_generator_is_the_only_plugin_that_is_a_source() {
        for &kind in PluginKind::ALL {
            assert_eq!(
                descriptor(kind).produces_audio(false),
                kind == PluginKind::Generator,
                "{kind:?} disagrees with what it declares as a source"
            );
        }
    }

    /// **The synthesizer is the only builtin whose answer moves**, and it moves
    /// with the host and never with a knob. A plugin that answered `true` here
    /// unconditionally would keep a bus with nothing but a microphone on it
    /// claiming to be a source it cannot be.
    #[test]
    fn only_a_synthesizer_is_a_source_conditional_on_notes() {
        for &kind in PluginKind::ALL {
            let moved =
                descriptor(kind).produces_audio(true) != descriptor(kind).produces_audio(false);

            assert_eq!(
                moved,
                kind == PluginKind::Synth,
                "{kind:?} disagrees about whether notes decide it"
            );
        }

        assert!(descriptor(PluginKind::Synth).produces_audio(true));
        assert!(!descriptor(PluginKind::Synth).produces_audio(false));
    }

    /// A tuning table has one entry anybody can check by ear, and every other
    /// entry follows from it.
    #[test]
    fn the_tuning_reference_is_a440_and_an_octave_is_a_doubling() {
        assert_eq!(synth::note_hz(69.0), 440.0);
        assert_eq!(synth::note_hz(81.0), 880.0);
        assert_eq!(synth::note_hz(57.0), 220.0);

        assert!((synth::note_hz(60.0) - 261.6256).abs() < 1e-3, "middle C");
    }

    /// **A stored voice count never means no voices.** Zero is what an empty
    /// column decodes to, and a pool of nothing is a synthesizer that can only
    /// be silent with no control that says why.
    #[test]
    fn a_voice_count_is_at_least_one_and_never_past_the_pool() {
        assert_eq!(synth::voices(0), 1);
        assert_eq!(synth::voices(-4), 1);
        assert_eq!(synth::voices(8), 8);
        assert_eq!(synth::voices(1_000), synth::MAX_VOICES);
    }

    /// **Omni is a place in the table and not a channel.** The stored value is
    /// where the picker stands, so it is one ahead of the channel on the wire,
    /// and the first place is every channel at once. A value from outside the
    /// table reads as omni, which is the setting that hears whatever it was
    /// meant to say.
    #[test]
    fn a_stored_channel_is_a_place_in_the_picker_and_not_a_channel() {
        assert_eq!(synth::channel(0), None);
        assert_eq!(synth::channel(1), Some(0));
        assert_eq!(synth::channel(16), Some(15));
        assert_eq!(synth::channel(17), None);
        assert_eq!(synth::channel(-1), None);
        assert_eq!(synth::channel(i64::MAX), None);
        assert_eq!(synth::CHANNELS.len(), 17);
    }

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
        assert_eq!(descriptor(PluginKind::Chorus).params.len(), chorus::PARAMS);
        assert_eq!(descriptor(PluginKind::Phaser).params.len(), phaser::PARAMS);
        assert_eq!(
            descriptor(PluginKind::Saturation).params.len(),
            saturation::PARAMS
        );
        assert_eq!(
            descriptor(PluginKind::StereoWidth).params.len(),
            stereo_width::PARAMS
        );
        assert_eq!(
            descriptor(PluginKind::Position).params.len(),
            position::PARAMS
        );
        assert_eq!(
            descriptor(PluginKind::Transient).params.len(),
            transient::PARAMS
        );
        assert_eq!(
            descriptor(PluginKind::DeEsser).params.len(),
            de_esser::PARAMS
        );
        assert_eq!(
            descriptor(PluginKind::Amplifier).params.len(),
            amplifier::PARAMS
        );
        assert_eq!(descriptor(PluginKind::Voice).params.len(), voice::PARAMS);
        assert_eq!(descriptor(PluginKind::Pitch).params.len(), pitch::PARAMS);
        assert_eq!(descriptor(PluginKind::Synth).params.len(), synth::PARAMS);
    }

    /// **The shift is dialled on the pitch shifter and nowhere else.** It used
    /// to be a voice, and the editor showed or hid `cents` by which voice was
    /// picked -- a second plugin wearing the first one's face. A `cents` back on
    /// the voice changer is that arrangement coming back.
    #[test]
    fn a_shift_in_cents_belongs_to_the_pitch_shifter() {
        let voice = descriptor(PluginKind::Voice);
        assert!(!voice.params.iter().any(|param| param.key == "cents"));
        assert!(!voice::VOICES.contains(&"Pitch"));

        let param = descriptor(PluginKind::Pitch).params[pitch::CENTS];
        assert_eq!(param.key, "cents");
        assert_eq!(param.unit, Unit::Cents);
    }

    /// **An interval is the same interval however it is spelled.** `ratio_of` is
    /// what the audio thread is handed, and the editor's reading has to be the
    /// same call rather than the same arithmetic written out again.
    #[test]
    fn notes_and_cents_are_one_interval() {
        // An octave, a fifth, and an octave down: the three that have exact
        // names, so a rounding that crept in would show here first.
        assert!((pitch::ratio_of(12, 0.0) - 2.0).abs() < 1e-5);
        assert!((pitch::ratio_of(-12, 0.0) - 0.5).abs() < 1e-5);
        assert!((pitch::ratio_of(7, 1.955) - 1.5).abs() < 1e-4);

        // The cents are a hundredth of a note apiece, so a hundred of them is
        // the note above and the two controls do not disagree at the seam.
        assert!((pitch::ratio_of(3, 100.0) - pitch::ratio_of(4, 0.0)).abs() < 1e-6);

        let param = descriptor(PluginKind::Pitch).params[pitch::MODE];
        assert_eq!(param.unit, Unit::Choice(pitch::MODES));
    }

    /// **An interval asked for in hertz is the same interval.** `Hertz` and
    /// `12-TET` hand the shifter one number by two routes, so a shift that put
    /// a note somewhere the interval would not is the two disagreeing.
    #[test]
    fn a_shift_in_hertz_is_the_interval_that_reaches_it() {
        // An octave up on a 220 Hz note is +220 Hz, and an octave down is -110.
        assert!((pitch::ratio_from_hz(220.0, Some(220.0)) - 2.0).abs() < 1e-5);
        assert!((pitch::ratio_from_hz(-110.0, Some(220.0)) - 0.5).abs() < 1e-5);

        // The same hertz is a different interval on a different note, which is
        // the whole reason this is asked against what is playing.
        assert!(pitch::ratio_from_hz(20.0, Some(100.0)) > pitch::ratio_from_hz(20.0, Some(400.0)));

        // Nothing periodic playing is no note to be a distance from.
        assert_eq!(pitch::ratio_from_hz(200.0, None), 1.0);
        assert_eq!(pitch::ratio_from_hz(200.0, Some(0.0)), 1.0);

        // And it cannot ask the delay line for more than the interval can.
        let widest = pitch::ratio_of(pitch::MAX_NOTES, 0.0);
        assert!((pitch::ratio_from_hz(pitch::MAX_SHIFT_HZ, Some(50.0)) - widest).abs() < 1e-5);

        assert!(pitch::is_harmonic(pitch::TWELVE_TET));
        assert!(pitch::is_harmonic(pitch::HERTZ));
        assert!(!pitch::is_harmonic(pitch::FREQUENCY));
    }

    #[test]
    fn a_delay_loop_cannot_be_given_a_gain_of_one() {
        // At unity the echo stops decaying and starts accumulating. The bound is
        // the parameter's rather than something the audio thread clamps, so
        // there is no path by which a stored setting reaches a runaway loop.
        let feedback = descriptor(PluginKind::Delay).params[delay::FEEDBACK];

        assert_eq!(feedback.unit, Unit::Percent);
        assert!(
            feedback.max_f32() < 100.0,
            "feedback runs to {}, which is a gain of one",
            feedback.max_f32()
        );
    }

    /// **A swept read never reaches the sample being written**, at any depth
    /// or centre delay the parameters allow, and never runs past the longest
    /// the line is sized for.
    #[test]
    fn a_chorus_sweep_stays_inside_its_line() {
        let d = descriptor(PluginKind::Chorus);
        let delay = d.params[chorus::DELAY];

        for centre in [delay.min_f32(), delay.max_f32()] {
            for lfo in [-1.0, 0.0, 1.0] {
                let swept = chorus::swept(centre, 1.0, lfo);
                assert!(swept > 0.0, "{centre} ms swept to {swept}");
                assert!(swept <= chorus::longest(chorus::MAX_DELAY_MS, 1.0));
            }
        }

        assert_eq!(chorus::swept(10.0, 0.0, 1.0), 10.0);
        assert_eq!(chorus::voice_offset(0, 1.0), 0.0);
        assert_eq!(chorus::voice_offset(2, 1.0), 0.5);
        assert!(chorus::feeds_back(chorus::FLANGER));
        assert!(!chorus::feeds_back(chorus::CHORUS));
        assert!(d.params[chorus::FEEDBACK].max_f32() < 100.0);
    }

    /// **Every choice of stages is a pair of sections the chain has room
    /// for**, and a stored value from outside the list is the nearest end.
    #[test]
    fn a_phaser_stage_choice_is_a_pair_of_sections() {
        for (index, name) in phaser::STAGES_CHOICES.iter().enumerate() {
            assert_eq!(phaser::stages(index as i64).to_string(), *name);
        }

        assert_eq!(phaser::stages(-3), 2);
        assert_eq!(phaser::stages(100), phaser::MAX_STAGES);

        assert_eq!(phaser::swept(1000.0, 0.0, 1.0), 1000.0);
        assert!((phaser::swept(1000.0, 1.0, 1.0) - 4000.0).abs() < 0.5);
        assert!((phaser::swept(1000.0, 1.0, -1.0) - 250.0).abs() < 0.5);
        assert_eq!(phaser::swept(20_000.0, 1.0, 1.0), super::MAX_HZ);
    }

    /// **Only the saturator declares a latency**, which is its oversampling
    /// filter's: everything else either delays nothing or delays by a setting.
    #[test]
    fn only_the_saturator_declares_a_latency() {
        for &kind in PluginKind::ALL {
            assert_eq!(
                descriptor(kind).latency > 0,
                kind == PluginKind::Saturation,
                "{kind:?} disagrees about its latency"
            );
        }

        assert_eq!(
            descriptor(PluginKind::Saturation).latency,
            crate::oversample::LATENCY
        );
    }

    /// Every curve passes a quiet signal at the level it arrived at, bends a
    /// loud one, and never goes past full scale however hard it is driven.
    #[test]
    fn every_saturation_curve_is_unity_when_quiet_and_bounded_when_loud() {
        for curve in 0..saturation::CURVES.len() {
            let quiet = saturation::shape(curve, 0.001);
            assert!((quiet - 0.001).abs() < 1e-4, "{curve} passed {quiet}");
            assert!(
                saturation::shape(curve, 0.0).abs() < 1e-6,
                "{curve} at zero"
            );

            for x in [2.0f32, -2.0, 100.0, -100.0, 1e9, -1e9] {
                let y = saturation::shape(curve, x);
                assert!(y.abs() <= 1.0 + 1e-6, "{curve} at {x} gave {y}");
                assert!(y.abs() < x.abs(), "{curve} did not bend {x}");
            }
        }

        // The tape curve bends the two halves of a wave differently; the
        // others bend them alike.
        let tape =
            saturation::shape(saturation::TAPE, 0.8) + saturation::shape(saturation::TAPE, -0.8);
        assert!(tape.abs() > 0.01, "{tape}");

        for curve in [saturation::SOFT, saturation::HARD] {
            let sum = saturation::shape(curve, 0.8) + saturation::shape(curve, -0.8);
            assert!(sum.abs() < 1e-6, "{curve} {sum}");
        }
    }

    /// **Only the stereo imager and the positioner are stereo only**:
    /// everything else has something to do to one channel.
    #[test]
    fn only_the_stereo_imager_and_positioner_are_stereo_only() {
        for &kind in PluginKind::ALL {
            assert_eq!(
                descriptor(kind).stereo_only,
                matches!(kind, PluginKind::StereoWidth | PluginKind::Position),
                "{kind:?}"
            );
        }

        assert_eq!(stereo_width::balance(0.0), (1.0, 1.0));
        assert_eq!(stereo_width::balance(0.5), (0.5, 1.0));
        assert_eq!(stereo_width::balance(-1.0), (1.0, 0.0));
        assert_eq!(stereo_width::balance(f32::NAN), (1.0, 1.0));
        assert!(!stereo_width::cuts(MIN_HZ));
        assert!(stereo_width::cuts(100.0));
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// **Both modes start at one place**, a metre straight ahead, where the
    /// level is unchanged and nothing is coloured.
    #[test]
    fn the_positioner_defaults_agree_between_modes() {
        let params = descriptor(PluginKind::Position).params;
        let value = |index: usize| params[index].default_f32();

        let by_position = position::place(position::BY_POSITION, value);
        let by_angles = position::place(position::BY_ANGLES, value);

        assert_eq!(by_position, position::Place::AHEAD);
        assert_eq!(by_angles, position::Place::AHEAD);
        assert_eq!(by_position.gain(), 1.0);
        assert_eq!(by_position.arrival_difference(), 0.0);
        assert_eq!(by_position.shadow_db(), (0.0, 0.0));
        assert_eq!(by_position.height_db(), 0.0);
        assert_eq!(by_position.back_db(), 0.0);

        for p in params {
            assert!(p.key.parse::<api::ConfigKey>().is_ok(), "{}", p.key);
        }
    }

    /// **A position and its angles are the same place**, both ways round.
    #[test]
    fn positions_and_angles_convert_both_ways() {
        let cases = [
            (5.0, 2.0, 2.0),
            (-3.0, -4.0, 0.5),
            (0.0, 0.0, 7.0),
            (0.0, -2.0, 0.0),
            (-1.0, 0.0, -1.0),
        ];

        for (forward, left, up) in cases {
            let place = position::Place::from_position(forward, left, up);
            let (azimuth, elevation, distance) = place.angles();
            let back = position::Place::from_angles(azimuth, elevation, distance);
            let (f, l, u) = back.position();

            assert!(close(f, forward), "{forward} {left} {up}: {f}");
            assert!(close(l, left), "{forward} {left} {up}: {l}");
            assert!(close(u, up), "{forward} {left} {up}: {u}");
        }

        let (azimuth, elevation, distance) = position::Place::from_position(0.0, 3.0, 0.0).angles();
        assert!(close(azimuth, 90.0) && close(elevation, 0.0) && close(distance, 3.0));

        let (azimuth, _, _) = position::Place::from_position(-2.0, 0.0, 0.0).angles();
        assert!(close(azimuth.abs(), 180.0), "{azimuth}");
    }

    /// **Describing a place in the other mode keeps it where it was.**
    #[test]
    fn a_place_described_in_either_mode_reads_back_the_same() {
        let place = position::Place::from_position(-4.0, 3.0, 1.0);
        let values = position::describe(position::BY_ANGLES, &place);
        let value = |index| {
            values
                .iter()
                .find(|(at, _)| *at == index)
                .map_or(0.0, |(_, value)| *value)
        };

        let back = position::place(position::BY_ANGLES, value);
        assert!(close(back.forward, place.forward) && close(back.left, place.left));
        assert!(close(back.up, place.up) && close(back.distance, place.distance));

        assert!(position::reads(position::BY_ANGLES, position::DISTANCE));
        assert!(!position::reads(position::BY_ANGLES, position::LEFT));
        assert!(position::reads(position::BY_POSITION, position::MODE));
        assert_eq!(position::other(position::BY_POSITION), position::BY_ANGLES);
    }

    /// **Further than the travel allows renders at its end**, in its own
    /// direction, so the angles can always say where it is.
    #[test]
    fn a_far_corner_is_held_to_the_furthest_distance() {
        let max = position::MAX_METRES;
        let place = position::Place::from_position(max, max, max);

        assert_eq!(place.distance, max);
        assert!(close(place.forward, place.left) && close(place.left, place.up));

        let (azimuth, elevation, distance) = place.angles();
        assert_eq!(
            position::Place::from_angles(azimuth, elevation, distance).distance,
            max
        );
    }

    /// **The head model points the right way**: a source on the left reaches
    /// the left ear first and shadows the right; behind darkens, above lifts.
    #[test]
    fn the_head_model_follows_the_source() {
        let left = position::Place::from_angles(90.0, 0.0, 1.0);
        assert!(close(
            left.arrival_difference(),
            position::max_arrival_difference()
        ));
        assert_eq!(left.shadow_db(), (0.0, position::SHADOW_DB));

        let right = position::Place::from_angles(-90.0, 0.0, 1.0);
        assert!(right.arrival_difference() < 0.0);
        assert_eq!(right.shadow_db(), (position::SHADOW_DB, 0.0));

        assert!(position::max_arrival_difference() < 0.001);

        let behind = position::Place::from_angles(180.0, 0.0, 1.0);
        assert!(close(behind.back_db(), position::BACK_DB));
        assert!(behind.arrival_difference().abs() < 1e-6);

        let above = position::Place::from_angles(0.0, 90.0, 1.0);
        assert!(close(above.height_db(), position::ABOVE_DB));
        assert!(close(
            position::Place::from_angles(0.0, -90.0, 1.0).height_db(),
            -position::ABOVE_DB
        ));
    }

    /// **Level falls as one over the distance from a metre**, and closer
    /// than that is held at the level it came in at.
    #[test]
    fn level_falls_with_distance() {
        let at = |distance| position::Place::from_angles(30.0, 10.0, distance).gain();

        assert_eq!(at(1.0), 1.0);
        assert_eq!(at(0.25), 1.0);
        assert_eq!(at(0.0), 1.0);
        assert!(close(at(4.0) / at(2.0), 0.5));
        assert!(close(at(20.0), 0.05));
        assert!(
            position::Place::from_position(f32::NAN, f32::INFINITY, 0.0)
                .gain()
                .is_finite()
        );
    }

    /// **The amplifier's one setting clamps to its range** and starts where
    /// it changes nothing.
    #[test]
    fn the_amplifier_gain_clamps_to_its_range() {
        let amplifier = descriptor(PluginKind::Amplifier);
        let gain = amplifier.params[amplifier::GAIN];

        assert_eq!(gain.key, "gain");
        assert_eq!(gain.unit, Unit::Db);
        assert_eq!(gain.default_f32(), 0.0);
        assert_eq!(gain.decode(&gain.encode(-12.0)), -12.0);
        assert_eq!(gain.encode(-200.0), Value::f64(-60.0));
        assert_eq!(gain.decode(&Value::f64(-200.0)), amplifier::MIN_GAIN_DB);
        assert_eq!(gain.decode(&Value::f64(100.0)), amplifier::MAX_GAIN_DB);
        assert!(!amplifier.takes_key());
        assert_eq!(amplifier.latency, 0);
    }

    #[test]
    fn a_transient_change_is_bounded_and_nothing_at_no_amount() {
        assert_eq!(transient::gain_db(30.0, 20.0, 0.0, 0.0), 0.0);
        assert_eq!(transient::gain_db(6.0, 0.0, 1.0, 1.0), 6.0);
        assert_eq!(transient::gain_db(6.0, 3.0, -1.0, 0.5), -4.5);
        assert_eq!(
            transient::gain_db(100.0, 0.0, 1.0, 0.0),
            transient::MAX_GAIN_DB
        );
        assert_eq!(transient::gain_db(f32::NAN, 0.0, 1.0, 0.0), 0.0);
        assert!(descriptor(PluginKind::Transient).takes_key());
    }

    /// Nothing under the threshold is touched, what is over it is pulled down
    /// at the ratio, and never further than the range.
    #[test]
    fn a_de_esser_reduces_over_its_threshold_and_within_its_range() {
        assert_eq!(de_esser::reduction_db(-40.0, -30.0, 12.0), 0.0);
        assert_eq!(de_esser::reduction_db(-22.0, -30.0, 12.0), -6.0);
        assert_eq!(de_esser::reduction_db(0.0, -30.0, 12.0), -12.0);
        assert_eq!(de_esser::reduction_db(0.0, -30.0, 0.0), 0.0);
        assert_eq!(de_esser::reduction_db(f32::NAN, -30.0, 12.0), 0.0);
        assert_eq!(de_esser::out_db(-22.0, -30.0, 12.0), -28.0);
        assert!(descriptor(PluginKind::DeEsser).takes_key());
    }

    #[test]
    fn every_generator_waveform_is_reachable_by_its_index() {
        // The waveform is stored as an index into this table, so a name added
        // out of order, or an index that outgrew it, would silently select the
        // wrong source rather than failing to build.
        let param = descriptor(PluginKind::Generator).params[generator::WAVEFORM];
        assert_eq!(param.unit, Unit::Choice(generator::WAVEFORMS));
        assert_eq!(param.max_i64() as usize, generator::WAVEFORMS.len() - 1);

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
        assert_eq!((mix.min_f32(), mix.max_f32()), (0.0, 100.0));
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

    /// **A parameter is stored as the kind of thing it is.** A switch is a
    /// boolean, a count is a whole number, and only a measurement is a real —
    /// so nothing has to be recognised by rounding it on the way back out.
    #[test]
    fn values_round_trip_and_keep_their_storage_class() {
        for &kind in PluginKind::ALL {
            for param in descriptor(kind).params {
                let stored = param.encoded_default();

                match param.range {
                    Range::Bool { default } => {
                        assert!(stored.is_bool(), "{} stored as {stored:?}", param.key);
                        assert_eq!(param.decode_bool(&stored), default, "{}", param.key);
                    }
                    Range::Int { default, .. } => {
                        assert!(stored.is_i64(), "{} stored as {stored:?}", param.key);
                        assert_eq!(param.decode_i64(&stored), default, "{}", param.key);
                    }
                    Range::Real { default, .. } => {
                        assert!(stored.is_f64(), "{} stored as {stored:?}", param.key);
                        assert_eq!(param.decode(&stored), default, "{}", param.key);
                    }
                }
            }
        }
    }

    /// The unit and the range have to agree about whether a parameter counts,
    /// since the unit is what the browser picks a control from and the range is
    /// what the value is stored as.
    #[test]
    fn a_discrete_unit_carries_a_discrete_range() {
        for &kind in PluginKind::ALL {
            for param in descriptor(kind).params {
                assert_eq!(
                    param.unit.is_discrete(),
                    !matches!(param.range, Range::Real { .. }),
                    "{} is {:?} but ranges as {:?}",
                    param.key,
                    param.unit,
                    param.range
                );
            }
        }
    }

    #[test]
    fn an_unusable_stored_value_decodes_to_the_default() {
        let param = &descriptor(PluginKind::Compressor).params[compressor::THRESHOLD];

        assert_eq!(
            param.decode(&Value::from("nonsense".to_owned())),
            param.default_f32()
        );
        assert_eq!(param.decode(&Value::f64(f64::NAN)), param.default_f32());
        // Out of range is clamped rather than defaulted: the intent is legible.
        assert_eq!(param.decode(&Value::f64(-500.0)), param.min_f32());
        assert_eq!(param.decode(&Value::f64(500.0)), param.max_f32());
    }

    /// The expander's depth is the one control that wants the whole of the way
    /// down to silence: a gate that cannot close all the way is not a gate. It
    /// is a depth below the threshold rather than a level, which is why it is
    /// the range rather than the gain that carries it.
    #[test]
    fn only_the_expander_depth_reaches_silence() {
        let range = &descriptor(PluginKind::Expander).params[expander::RANGE];
        assert_eq!(crate::from_db(-range.max_f32()), 0.0);

        // An equalizer's gains are a boost or a cut about unity, and symmetric,
        // so the curve has the same room either side of flat. They are set
        // against what a signal needs rather than against how far down a number
        // goes, so they stop where they stop being dialled in by ear.
        let symmetric = |index: usize| {
            let param = &descriptor(PluginKind::Eq).params[index];
            assert_eq!(param.unit, Unit::Db, "{} is not a gain", param.key);
            assert_eq!(param.min_f32(), eq::MIN_GAIN_DB, "{} cut", param.key);
            assert_eq!(param.max_f32(), eq::MAX_GAIN_DB, "{} boost", param.key);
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
            assert_eq!(param.min_f32(), MIN_THRESHOLD_DB, "{kind} threshold bottom");
            assert_eq!(param.max_f32(), 0.0, "{kind} threshold rises past unity");
        }

        // Makeup only ever gives back what the detector took away, so it starts
        // at unity: one that could attenuate would be a second fader hidden
        // inside a dynamics processor, wired backwards.
        for (kind, index) in [
            (PluginKind::Compressor, compressor::MAKEUP),
            (PluginKind::Expander, expander::MAKEUP),
        ] {
            let param = &descriptor(kind).params[index];
            assert_eq!(param.min_f32(), 0.0, "{kind} makeup attenuates");
            assert_eq!(param.max_f32(), MAX_MAKEUP_DB, "{kind} makeup top");
        }
    }

    /// **The second edit that is not a compile error.** Every descriptor key is
    /// parsed against `api::ConfigField`, and a parameter whose key is missing
    /// from that closed set does not fail to build -- it panics in `shared.rs`
    /// the first time a plugin of that kind is loaded, on a real database. This
    /// is that panic, moved to where adding a parameter is.
    #[test]
    fn every_parameter_key_is_a_field_a_stored_key_can_carry() {
        for kind in PluginKind::ALL {
            for param in descriptor(*kind).params {
                assert!(
                    param.key.parse::<api::ConfigKey>().is_ok(),
                    "{kind} parameter `{}` is not in api::ConfigField",
                    param.key
                );
            }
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
            assert_eq!(param.min_f32(), 0.0, "{kind} knee starts below zero width");
            assert!(
                param.max_f32() <= 24.0,
                "{kind} knee spans {} dB",
                param.max_f32()
            );
        }
    }

    #[test]
    fn how_many_bands_and_how_steep_a_slope_stay_inside_what_exists() {
        let count = &descriptor(PluginKind::Eq).params[eq::BAND_COUNT];
        assert_eq!(count.unit, Unit::Count);
        assert_eq!(eq::bands(count.default_i64()), eq::DEFAULT_BANDS);
        assert_eq!(eq::bands(count.max_i64()), eq::MAX_BANDS);
        assert_eq!(eq::bands(0), 0);
        // A count out of range names bands whose parameters do not exist, so it
        // is clamped rather than trusted.
        assert_eq!(eq::bands(-4), 0);
        assert_eq!(eq::bands(1000), eq::MAX_BANDS);

        for (index, slope) in eq::SLOPES.iter().enumerate() {
            assert_eq!(
                eq::stages(index as i64),
                index + 1,
                "{slope} asks for the wrong number of sections"
            );
        }

        assert_eq!(eq::stages(-1), 1);
        assert_eq!(eq::stages(100), eq::MAX_STAGES);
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
