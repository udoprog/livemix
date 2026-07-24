//! What each builtin plugin has: its inputs, and its parameters.
//!
//! These tables are the single place a plugin's shape is written down. The
//! server resolves a stored setting key to a dense parameter index with them,
//! the audio thread indexes that dense block by the constants below, and the
//! browser builds its controls from the same list. A parameter that is not here
//! does not exist anywhere.

use api::{PluginKind, PluginValue};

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
    /// A toggle. Stored as an integer.
    Bool,
    /// One of a fixed set of choices. Stored as its index.
    Choice(&'static [&'static str]),
}

impl Unit {
    /// Whether values of this unit are whole numbers, and so are stored as
    /// integers rather than reals.
    #[inline]
    pub const fn is_discrete(self) -> bool {
        matches!(self, Unit::Bool | Unit::Choice(..))
    }

    /// The suffix to show after a value, if any.
    #[inline]
    pub const fn suffix(self) -> &'static str {
        match self {
            Unit::Db => " dB",
            Unit::Hz => " Hz",
            Unit::Ratio => ":1",
            Unit::Ms => " ms",
            Unit::Q | Unit::Bool | Unit::Choice(..) => "",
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

    /// A stored value as the number the audio thread works in.
    ///
    /// Anything unusable — missing, the wrong storage class, out of range, not a
    /// number — becomes the default rather than reaching the DSP, so a corrupt
    /// row degrades to a sensible plugin instead of a broken one.
    pub fn decode(&self, value: &PluginValue) -> f32 {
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
    pub fn encode(&self, value: f32) -> PluginValue {
        let value = if value.is_finite() {
            value.clamp(self.min, self.max)
        } else {
            self.default
        };

        if self.unit.is_discrete() {
            PluginValue::Int(value.round() as i64)
        } else {
            PluginValue::Float(value as f64)
        }
    }

    /// The parameter's default, as it would be stored.
    #[inline]
    pub fn encoded_default(&self) -> PluginValue {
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
    /// Its parameters, in index order. This order *is* the dense parameter block
    /// the audio thread reads, so the constants alongside each plugin's table
    /// below must move with it.
    pub params: &'static [ParamDesc],
}

impl PluginDescriptor {
    /// The dense index a stored key refers to.
    #[inline]
    pub fn index_of(&self, key: &str) -> Option<usize> {
        self.params.iter().position(|p| p.key == key)
    }

    /// The parameter at a dense index.
    #[inline]
    pub fn param(&self, index: usize) -> Option<&'static ParamDesc> {
        self.params.get(index)
    }

    /// Every parameter's default, in index order.
    pub fn defaults(&self) -> impl Iterator<Item = f32> + '_ {
        self.params.iter().map(|p| p.default)
    }
}

/// The descriptor for a builtin plugin.
#[inline]
pub fn descriptor(kind: PluginKind) -> &'static PluginDescriptor {
    match kind {
        PluginKind::Eq => &EQ,
        PluginKind::Compressor => &COMPRESSOR,
        PluginKind::Expander => &EXPANDER,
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

/// How a detector measures its signal. Shared by both dynamics plugins.
static DETECTORS: &[&str] = &["Peak", "RMS"];

/// Parameter indices and layout for the parametric equalizer.
pub mod eq {
    /// The filter shape a band takes.
    pub static TYPES: &[&str] = &["Bell", "Low shelf", "High shelf"];

    pub const HIGHPASS_ENABLED: usize = 0;
    pub const HIGHPASS_FREQ: usize = 1;
    pub const HIGHPASS_Q: usize = 2;
    pub const LOWPASS_ENABLED: usize = 3;
    pub const LOWPASS_FREQ: usize = 4;
    pub const LOWPASS_Q: usize = 5;
    pub const OUTPUT_GAIN: usize = 6;

    /// How many bells the equalizer has. Fixed, so an instance's whole state is
    /// an array and nothing about it ever allocates.
    pub const BANDS: usize = 6;

    /// Where the per-band parameters begin.
    pub const BAND_BASE: usize = 7;

    /// How many parameters each band has.
    pub const BAND_STRIDE: usize = 5;

    pub const BAND_ENABLED: usize = 0;
    pub const BAND_TYPE: usize = 1;
    pub const BAND_FREQ: usize = 2;
    pub const BAND_GAIN: usize = 3;
    pub const BAND_Q: usize = 4;

    /// The dense index of one field of one band.
    #[inline]
    pub const fn band(index: usize, field: usize) -> usize {
        BAND_BASE + index * BAND_STRIDE + field
    }

    /// The total number of parameters, which is what the table below must hold.
    pub const PARAMS: usize = BAND_BASE + BANDS * BAND_STRIDE;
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
                ParamDesc::db(concat!("band[", $index, "].gain"), -24.0, 24.0, 0.0),
                ParamDesc::q(concat!("band[", $index, "].q"), 1.0),
            )*
        ]
    };
}

static EQ_PARAMS: &[ParamDesc] = eq_params![
    ParamDesc::toggle("highpass.enabled", false),
    ParamDesc::hz("highpass.freq", 80.0),
    ParamDesc::q("highpass.q", core::f32::consts::FRAC_1_SQRT_2),
    ParamDesc::toggle("lowpass.enabled", false),
    ParamDesc::hz("lowpass.freq", 12_000.0),
    ParamDesc::q("lowpass.q", core::f32::consts::FRAC_1_SQRT_2),
    ParamDesc::db("output.gain", -24.0, 24.0, 0.0),
    ;
    // Spread across the spectrum so a fresh equalizer has a band roughly where
    // you would reach for one.
    0 => 80.0,
    1 => 240.0,
    2 => 800.0,
    3 => 2500.0,
    4 => 6000.0,
    5 => 12000.0,
];

static EQ: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Eq,
    inputs: AUDIO_ONLY,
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

static COMPRESSOR_PARAMS: &[ParamDesc] = &[
    ParamDesc::db("threshold", -60.0, 0.0, -18.0),
    ParamDesc::ratio("ratio", 1.0, 20.0, 3.0),
    ParamDesc::db("knee", 0.0, 24.0, 6.0),
    ParamDesc::ms("attack", 0.1, 200.0, 10.0),
    ParamDesc::ms("release", 5.0, 2000.0, 120.0),
    ParamDesc::db("makeup", -12.0, 24.0, 0.0),
    ParamDesc::choice("detector", DETECTORS, 0),
    ParamDesc::toggle("stereo_link", true),
];

static COMPRESSOR: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Compressor,
    inputs: AUDIO_AND_SIDECHAIN,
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

    pub const PARAMS: usize = 10;
}

static EXPANDER_PARAMS: &[ParamDesc] = &[
    ParamDesc::db("threshold", -80.0, 0.0, -40.0),
    ParamDesc::ratio("ratio", 1.0, 20.0, 2.0),
    ParamDesc::db("knee", 0.0, 24.0, 6.0),
    ParamDesc::ms("attack", 0.1, 100.0, 2.0),
    ParamDesc::ms("release", 5.0, 2000.0, 150.0),
    ParamDesc::ms("hold", 0.0, 1000.0, 20.0),
    ParamDesc::db("range", 0.0, 80.0, 40.0),
    ParamDesc::db("makeup", -12.0, 24.0, 0.0),
    ParamDesc::choice("detector", DETECTORS, 0),
    ParamDesc::toggle("stereo_link", true),
];

static EXPANDER: PluginDescriptor = PluginDescriptor {
    kind: PluginKind::Expander,
    inputs: AUDIO_AND_SIDECHAIN,
    params: EXPANDER_PARAMS,
};

#[cfg(test)]
mod tests {
    use api::{PluginKind, PluginValue};

    use super::{Unit, compressor, descriptor, eq, expander};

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

        for band in 0..eq::BANDS {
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
                    assert!(
                        matches!(stored, PluginValue::Int(..)),
                        "{} stored as {stored:?}",
                        param.key
                    );
                } else {
                    assert!(
                        matches!(stored, PluginValue::Float(..)),
                        "{} stored as {stored:?}",
                        param.key
                    );
                }

                assert_eq!(param.decode(&stored), param.default, "{}", param.key);
            }
        }
    }

    #[test]
    fn an_unusable_stored_value_decodes_to_the_default() {
        let param = &descriptor(PluginKind::Compressor).params[compressor::THRESHOLD];

        assert_eq!(
            param.decode(&PluginValue::Text("nonsense".to_owned())),
            param.default
        );
        assert_eq!(param.decode(&PluginValue::Float(f64::NAN)), param.default);
        // Out of range is clamped rather than defaulted: the intent is legible.
        assert_eq!(param.decode(&PluginValue::Float(-500.0)), param.min);
        assert_eq!(param.decode(&PluginValue::Float(500.0)), param.max);
    }

    #[test]
    fn an_integer_reads_back_for_a_continuous_parameter_too() {
        // A hand-written row, or one from a future where the value was whole.
        let param = &descriptor(PluginKind::Compressor).params[compressor::RATIO];
        assert_eq!(param.decode(&PluginValue::Int(4)), 4.0);
    }
}
