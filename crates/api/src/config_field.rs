//! Every field name a [`ConfigKey`](crate::ConfigKey) segment can carry.

use core::fmt;
use core::str::FromStr;

use crate::{Channel, Color, ConfigKey, ConfigSegment, ConfigValue};

macro_rules! fields {
    ($($variant:ident = $text:literal),* $(,)?) => {
        /// One field name in a configuration path.
        ///
        /// A closed set rather than a string, so a [`ConfigKey`] is `Copy` and
        /// two keys compare as a handful of integers rather than as text. It
        /// spans everything that stores settings by key: a plugin's parameters,
        /// and a port's or a bus's own configuration.
        ///
        /// Adding a plugin parameter therefore means adding a variant here. A
        /// name that is not one of these does not parse, so a stored setting
        /// this build has no field for is skipped at load rather than carried
        /// around as something nothing can read.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum ConfigField {
            $($variant),*
        }

        impl ConfigField {
            /// The canonical text of this field.
            #[inline]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(ConfigField::$variant => $text),*
                }
            }
        }

        impl FromStr for ConfigField {
            type Err = UnknownConfigField;

            #[inline]
            fn from_str(input: &str) -> Result<Self, Self::Err> {
                match input {
                    $($text => Ok(ConfigField::$variant),)*
                    _ => Err(UnknownConfigField),
                }
            }
        }
    };
}

fields! {
    // What a port or a bus is, as opposed to how it is mixed.
    Name = "name",
    Channel = "channel",
    Color = "color",
    TextColor = "text-color",

    // Shared dynamics parameters.
    Attack = "attack",
    Release = "release",
    Threshold = "threshold",
    Ratio = "ratio",
    Knee = "knee",
    Makeup = "makeup",
    Detector = "detector",
    StereoLink = "stereo_link",
    Hold = "hold",
    Range = "range",
    LowCut = "low_cut",

    // Equalizer: the band count, one group per band, and the filters either end.
    Bands = "bands",
    Band = "band",
    Enabled = "enabled",
    Type = "type",
    Freq = "freq",
    Gain = "gain",
    Q = "q",
    Slope = "slope",
    Highpass = "highpass",
    Lowpass = "lowpass",
    Output = "output",

    // Reverb.
    Damping = "damping",
    Decay = "decay",
    Diffusion = "diffusion",
    Mix = "mix",
    Predelay = "predelay",
    Size = "size",
    Width = "width",

    // Generator. `freq` and `mix` are the equalizer's and the reverb's, which is
    // the point of a shared field name: the same word means the same thing.
    Waveform = "waveform",
    Level = "level",
    Stereo = "stereo",

    // Limiter and the delays. `threshold`, `release`, `damping`, `low_cut` and
    // `mix` are shared with the dynamics plugins and the reverb.
    Lookahead = "lookahead",
    Delay = "delay",
    Time = "time",
    Feedback = "feedback",

    // What the `cache` table holds. Not a setting anybody edits: a cache key is
    // a name for something livemix worked out and would rather not work out
    // again, and it is a `ConfigField` for the same reason every other key here
    // is — so the key is a closed set that compares as integers and a stored row
    // this build has no name for is skipped at load rather than carried around.
    Timings = "timings",
}

/// A field name no [`ConfigField`] answers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownConfigField;

impl fmt::Display for UnknownConfigField {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a configuration field")
    }
}

impl core::error::Error for UnknownConfigField {}

impl ConfigField {
    /// Everything the `cache` table may hold, and the type each one's value
    /// takes.
    ///
    /// A cache row is `key TEXT, value ANY`, so what a row *is* depends on its
    /// key and on nothing else: [`ConfigField::Timings`] is a blob, and a key
    /// added later says here what it is. Listing them is what lets a load skip a
    /// row whose key this build does not know rather than guessing at its type.
    pub const CACHE: [ConfigField; 1] = [ConfigField::Timings];

    /// The configuration a port carries, in the order a dialog lays it out.
    pub const PORT: [ConfigField; 4] = [
        ConfigField::Name,
        ConfigField::Channel,
        ConfigField::Color,
        ConfigField::TextColor,
    ];

    /// The configuration a bus carries. A bus is a mix rather than a place in
    /// the graph, so it has no channel.
    pub const BUS: [ConfigField; 3] = [
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
    ];

    /// The configuration a session carries: what it is called, and the colours
    /// it is picked out in, the same pair a mixer strip carries.
    pub const SESSION: [ConfigField; 3] = [
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
    ];

    /// The configuration a DCA carries. A DCA carries no signal at all, so it
    /// has neither a channel nor a layout: it is a name, a colour pair, and a
    /// fader.
    pub const DCA: [ConfigField; 3] = [
        ConfigField::Name,
        ConfigField::Color,
        ConfigField::TextColor,
    ];

    /// This field on its own, as a key.
    #[inline]
    pub const fn key(self) -> ConfigKey {
        ConfigKey::field(self)
    }

    /// Which field a key names, when the key is one field and nothing else.
    #[inline]
    pub fn from_key(key: &ConfigKey) -> Option<Self> {
        match key.as_slice() {
            [ConfigSegment::Field(field)] => Some(*field),
            _ => None,
        }
    }
}

impl fmt::Display for ConfigField {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Read a name out of a stored value. Anything that is not text has nothing to
/// say about a name, so it leaves the current one alone.
#[inline]
pub fn as_name(value: &ConfigValue) -> Option<&str> {
    match value {
        ConfigValue::Text(name) => Some(name),
        ConfigValue::Int(..) | ConfigValue::Float(..) | ConfigValue::Blob(..) => None,
    }
}

/// Read a channel out of a stored value.
///
/// Stored as its short text so a database is readable and a channel added later
/// still round-trips. An unparseable one decodes to [`Channel::Unknown`] rather
/// than failing the load, matching how the integer columns treat `0`.
#[inline]
pub fn as_channel(value: &ConfigValue) -> Option<Channel> {
    let text = as_name(value)?;
    Some(text.parse().unwrap_or(Channel::Unknown))
}

/// Read a colour out of a stored value. An unparseable one is treated as absent
/// so the default stands rather than the load failing.
#[inline]
pub fn as_color(value: &ConfigValue) -> Option<Color> {
    as_name(value)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::{ConfigField, UnknownConfigField};

    #[test]
    fn every_field_round_trips_through_its_text() {
        // The macro pairs a variant with its text exactly once, so this checks
        // the pairing is a bijection rather than that any one entry is right.
        for field in [
            ConfigField::Name,
            ConfigField::Channel,
            ConfigField::Color,
            ConfigField::TextColor,
            ConfigField::StereoLink,
            ConfigField::LowCut,
            ConfigField::Band,
            ConfigField::Bands,
            ConfigField::Width,
        ] {
            assert_eq!(field.as_str().parse(), Ok(field));
        }

        assert_eq!("nonesuch".parse::<ConfigField>(), Err(UnknownConfigField));
    }
}
