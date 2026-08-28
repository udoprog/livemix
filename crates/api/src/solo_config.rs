//! How soloing listens: where a soloed strip is tapped, where the result is
//! heard, and what happens to everything that was not soloed.

use std::str::FromStr;

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, Insertion, Value, ValueExt, is_default};

/// Bumped only if the shape changes incompatibly; an unrecognized version falls
/// back to the default tap rather than to a half-read setting.
const VERSION: u32 = 1;

/// Where the result of a solo is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SoloMode {
    #[default]
    Auto,
    Cue,
    InPlace,
}

impl SoloMode {
    /// Every mode, in the order a picker offers them.
    pub const ALL: [SoloMode; 3] = [SoloMode::Auto, SoloMode::Cue, SoloMode::InPlace];

    /// The stable string this mode is stored as.
    #[inline]
    pub fn short(self) -> &'static str {
        match self {
            SoloMode::Auto => "auto",
            SoloMode::Cue => "cue",
            SoloMode::InPlace => "in-place",
        }
    }

    /// Which of the two things this mode actually does, given whether there is
    /// anywhere to hear a cue.
    #[inline]
    pub fn resolve(self, has_monitor: bool) -> SoloRouting {
        match self {
            SoloMode::Auto if has_monitor => SoloRouting::Cue,
            SoloMode::Auto => SoloRouting::InPlace,
            SoloMode::Cue => SoloRouting::Cue,
            SoloMode::InPlace => SoloRouting::InPlace,
        }
    }
}

impl FromStr for SoloMode {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "auto" => Ok(SoloMode::Auto),
            "cue" => Ok(SoloMode::Cue),
            "in-place" => Ok(SoloMode::InPlace),
            _ => Err(()),
        }
    }
}

/// What a solo does, once [`SoloMode::Auto`] has been settled against the
/// machine it is running on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SoloRouting {
    #[default]
    Cue,
    InPlace,
}

impl SoloRouting {
    /// Whether this is solo in place.
    #[inline]
    pub fn is_in_place(self) -> bool {
        matches!(self, SoloRouting::InPlace)
    }
}

/// JSON envelope for [`SoloConfig`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    insertion: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    ignores_mute: Option<bool>,
    #[musli(default, skip_encoding_if = is_default)]
    mode: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    dim_db: Option<f32>,
    #[musli(default, skip_encoding_if = is_default)]
    exclusive: Option<bool>,
    #[musli(default, skip_encoding_if = is_default)]
    level_db: Option<f32>,
}

/// How soloing listens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoloConfig {
    pub insertion: Insertion,
    pub mode: SoloMode,
    pub ignores_mute: bool,
    pub dim_db: f32,
    pub exclusive: bool,
    pub level_db: f32,
}

impl Default for SoloConfig {
    #[inline]
    fn default() -> Self {
        Self {
            // The finished signal as it leaves the strip, matching every other
            // insertion default in livemix: a solo answers "what does this sound
            // like in the mix" until it is asked to answer something else.
            insertion: Insertion::PostFaderEffects,
            mode: SoloMode::Auto,
            ignores_mute: true,
            // Full silence: what a monitor did to its own mix, and what an
            // un-soloed strip did to itself, before either could be told
            // otherwise.
            dim_db: Self::MIN_DIM_DB,
            exclusive: false,
            level_db: 0.0,
        }
    }
}

impl SoloConfig {
    /// The configuration key these settings are stored under.
    pub const KEY: ConfigKey = ConfigField::Solo.key();

    /// How soloing listens belongs to the machine: the monitor is a physical
    /// output that one person is wearing, so two sessions cannot each have their
    /// own answer for it.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The quietest the un-soloed material can be dimmed to: all the way down,
    /// which is what a bare solo has always done.
    pub const MIN_DIM_DB: f32 = crate::fader::FADER_SILENCE_DB;

    /// The loudest the un-soloed material can be left at, which is not dimming
    /// it at all: a solo that only adds the cue on top.
    pub const MAX_DIM_DB: f32 = 0.0;

    /// How far down the cue can be trimmed.
    pub const MIN_LEVEL_DB: f32 = -24.0;

    /// How far up the cue can be trimmed. Symmetric around unity, like a trim
    /// and unlike a fader: this corrects a cue that sits wrong beside the mix,
    /// it is not a second monitor fader.
    pub const MAX_LEVEL_DB: f32 = 24.0;

    /// Read the settings back, or `None` if the stored value is not a version
    /// this build understands.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        let defaults = Self::default();

        // A point this build does not recognize is not a reason to refuse the
        // whole setting: solo still has to work, so it falls back to the
        // default tap exactly as an unwritten value does. The mode is read the
        // same way, and for the same reason.
        let insertion = stored
            .insertion
            .as_deref()
            .and_then(|s| s.parse::<Insertion>().ok())
            .unwrap_or_default();

        let mode = stored
            .mode
            .as_deref()
            .and_then(|s| s.parse::<SoloMode>().ok())
            .unwrap_or(defaults.mode);

        Some(Self {
            insertion,
            mode,
            ignores_mute: stored.ignores_mute.unwrap_or(defaults.ignores_mute),
            dim_db: stored
                .dim_db
                .unwrap_or(defaults.dim_db)
                .clamp(Self::MIN_DIM_DB, Self::MAX_DIM_DB),
            exclusive: stored.exclusive.unwrap_or(defaults.exclusive),
            level_db: stored
                .level_db
                .unwrap_or(defaults.level_db)
                .clamp(Self::MIN_LEVEL_DB, Self::MAX_LEVEL_DB),
        })
    }

    /// A setting that is livemix's own is left out rather than written.
    pub fn encode(&self) -> Option<Value> {
        let defaults = Self::default();

        crate::value_of(&Stored {
            version: VERSION,
            insertion: (self.insertion != defaults.insertion)
                .then(|| self.insertion.short().to_owned()),
            ignores_mute: (self.ignores_mute != defaults.ignores_mute).then_some(self.ignores_mute),
            mode: (self.mode != defaults.mode).then(|| self.mode.short().to_owned()),
            dim_db: (self.dim_db != defaults.dim_db).then_some(self.dim_db),
            exclusive: (self.exclusive != defaults.exclusive).then_some(self.exclusive),
            level_db: (self.level_db != defaults.level_db).then_some(self.level_db),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{SoloConfig, SoloMode, SoloRouting, VERSION};
    use crate::{Insertion, Value};

    /// A stored payload, as the column holds it. Written out as JSON here
    /// because that is what an older livemix left behind and what this has to
    /// go on reading — a `Stored` built in Rust would only ever test this build
    /// against itself.
    fn stored(json: &str) -> Value {
        crate::value_from_json(json).expect("a payload is JSON")
    }

    #[test]
    fn a_tap_point_survives_the_round_trip() {
        for insertion in Insertion::ALL {
            for ignores_mute in [true, false] {
                let config = SoloConfig {
                    insertion,
                    ignores_mute,
                    ..SoloConfig::default()
                };
                let payload = config.encode().unwrap();
                assert_eq!(SoloConfig::decode(&payload), Some(config));
            }
        }
    }

    #[test]
    fn every_setting_survives_the_round_trip() {
        for mode in SoloMode::ALL {
            for exclusive in [true, false] {
                let config = SoloConfig {
                    mode,
                    exclusive,
                    dim_db: -20.0,
                    level_db: -6.0,
                    ..SoloConfig::default()
                };
                let payload = config.encode().unwrap();
                assert_eq!(SoloConfig::decode(&payload), Some(config));
            }
        }
    }

    /// A setting written before the cue could be told to follow a mute reads as
    /// the behaviour livemix has, not as the one it never had.
    #[test]
    fn a_payload_without_the_mute_setting_still_ignores_mute() {
        let older = format!(r#"{{"version":{VERSION},"insertion":"post"}}"#);

        assert_eq!(
            SoloConfig::decode(&stored(&older)),
            Some(SoloConfig {
                insertion: Insertion::PostFader,
                ..SoloConfig::default()
            })
        );
    }

    /// The same, one test per field added since: a payload that says nothing
    /// about a setting is a payload from before it existed, and reads as what
    /// livemix did then.
    #[test]
    fn a_payload_without_the_new_settings_reads_as_the_old_behaviour() {
        let older = format!(r#"{{"version":{VERSION},"insertion":"post"}}"#);
        let read = SoloConfig::decode(&stored(&older)).unwrap();

        // Solo worked out of the box or not at all, depending on whether
        // anything was a monitor; `Auto` is that, decided rather than suffered.
        assert_eq!(read.mode, SoloMode::Auto);
        // A monitor replaced its mix outright, so the un-soloed material was
        // all the way down.
        assert_eq!(read.dim_db, SoloConfig::MIN_DIM_DB);
        // Solos summed.
        assert!(!read.exclusive);
        // The cue was handed over untrimmed.
        assert_eq!(read.level_db, 0.0);
    }

    #[test]
    fn an_unreadable_setting_becomes_the_default_tap() {
        let ahead = format!(r#"{{"version":{},"insertion":"pre"}}"#, VERSION + 1);
        assert_eq!(SoloConfig::decode(&stored(&ahead)), None);
        assert_eq!(SoloConfig::decode(&stored("null")), None);

        // A payload of the right version naming a point this build has never
        // heard of still yields a working solo.
        let unknown = format!(r#"{{"version":{VERSION},"insertion":"sidechain"}}"#);
        assert_eq!(
            SoloConfig::decode(&stored(&unknown)),
            Some(SoloConfig::default())
        );

        // And the same for a mode: a build that gains one has to be readable by
        // a build that has not, or a downgrade silences solo outright.
        let unknown = format!(r#"{{"version":{VERSION},"insertion":"post-fx","mode":"afl"}}"#);
        assert_eq!(
            SoloConfig::decode(&stored(&unknown)),
            Some(SoloConfig::default())
        );

        let missing = format!(r#"{{"version":{VERSION}}}"#);
        assert_eq!(
            SoloConfig::decode(&stored(&missing)),
            Some(SoloConfig::default())
        );
    }

    /// A dim written by a build with a wider range is brought back inside this
    /// one's rather than handing the audio path a gain above unity, which would
    /// make the un-soloed material *louder* for being un-soloed.
    #[test]
    fn a_setting_outside_the_range_is_clamped() {
        let wild =
            format!(r#"{{"version":{VERSION},"dim-db":36.0,"level-db":-400.0,"mode":"cue"}}"#);
        let read = SoloConfig::decode(&stored(&wild)).unwrap();

        assert_eq!(read.dim_db, SoloConfig::MAX_DIM_DB);
        assert_eq!(read.level_db, SoloConfig::MIN_LEVEL_DB);
    }

    /// `Auto` is the only mode that asks about the machine it is running on.
    #[test]
    fn auto_follows_whether_anything_is_a_monitor() {
        assert_eq!(SoloMode::Auto.resolve(true), SoloRouting::Cue);
        assert_eq!(SoloMode::Auto.resolve(false), SoloRouting::InPlace);

        for has_monitor in [true, false] {
            assert_eq!(SoloMode::Cue.resolve(has_monitor), SoloRouting::Cue);
            assert_eq!(SoloMode::InPlace.resolve(has_monitor), SoloRouting::InPlace);
        }
    }
}
