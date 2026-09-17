//! How soloing listens: where a soloed strip is tapped, where the result is
//! heard, and what happens to everything that was not soloed.

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, Insertion, Value, ValueExt, is_default};

/// Bumped only if the shape changes incompatibly; an unrecognized version falls
/// back to the default tap rather than to a half-read setting. Adding a new
/// optional field is not that: `sum` and `duck_db` decode to their defaults on
/// a payload that predates them, and every setting stored before them survives
/// unlike a version bump would leave it.
const VERSION: u32 = 2;

/// JSON envelope for [`SoloConfig`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    insertion: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    exclusive: Option<bool>,
    #[musli(default, skip_encoding_if = is_default)]
    level_db: Option<f32>,
    #[musli(default, skip_encoding_if = is_default)]
    sum: Option<bool>,
    #[musli(default, skip_encoding_if = is_default)]
    duck_db: Option<f32>,
}

/// How soloing listens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoloConfig {
    pub insertion: Insertion,
    pub exclusive: bool,
    pub level_db: f32,
    /// Whether the cue is summed into the monitor's own mix rather than
    /// replacing it outright.
    pub sum: bool,
    /// How far the monitor's own mix ducks under the cue while summing.
    /// Meaningless, and never applied, while `sum` is `false`.
    pub duck_db: f32,
}

impl Default for SoloConfig {
    #[inline]
    fn default() -> Self {
        Self {
            insertion: Insertion::PostFaderEffects,
            exclusive: false,
            level_db: 0.0,
            sum: false,
            duck_db: 0.0,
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

    /// How far down the cue can be trimmed.
    pub const MIN_LEVEL_DB: f32 = -24.0;

    /// How far up the cue can be trimmed. Symmetric around unity, like a trim
    /// and unlike a fader: this corrects a cue that sits wrong beside the mix,
    /// it is not a second monitor fader.
    pub const MAX_LEVEL_DB: f32 = 24.0;

    /// How far the un-soloed mix can duck while summed with the cue: silent,
    /// the same floor a fader reaches. A duck is not a trim, and unlike
    /// `level_db` has no reason to be symmetric around unity -- the mix only
    /// ever gets out of the cue's way, never louder than it already was.
    pub const MIN_DUCK_DB: f32 = crate::fader::FADER_SILENCE_DB;

    /// How little the un-soloed mix can duck: not at all, so summing adds the
    /// cue on top of an unchanged mix.
    pub const MAX_DUCK_DB: f32 = 0.0;

    /// Read the settings back, or `None` if the stored value is not a version
    /// this build understands.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        let defaults = Self::default();

        let insertion = stored
            .insertion
            .as_deref()
            .and_then(|s| s.parse::<Insertion>().ok())
            .unwrap_or(defaults.insertion);

        Some(Self {
            insertion,
            exclusive: stored.exclusive.unwrap_or(defaults.exclusive),
            level_db: stored
                .level_db
                .unwrap_or(defaults.level_db)
                .clamp(Self::MIN_LEVEL_DB, Self::MAX_LEVEL_DB),
            sum: stored.sum.unwrap_or(defaults.sum),
            duck_db: stored
                .duck_db
                .unwrap_or(defaults.duck_db)
                .clamp(Self::MIN_DUCK_DB, Self::MAX_DUCK_DB),
        })
    }

    /// A setting that is livemix's own is left out rather than written.
    pub fn encode(&self) -> Option<Value> {
        let defaults = Self::default();

        crate::value_of(&Stored {
            version: VERSION,
            insertion: (self.insertion != defaults.insertion)
                .then(|| self.insertion.short().to_owned()),
            exclusive: (self.exclusive != defaults.exclusive).then_some(self.exclusive),
            level_db: (self.level_db != defaults.level_db).then_some(self.level_db),
            sum: (self.sum != defaults.sum).then_some(self.sum),
            duck_db: (self.duck_db != defaults.duck_db).then_some(self.duck_db),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{SoloConfig, VERSION};
    use crate::{Insertion, Value};

    /// Literal column payloads catch decoder changes a paired encoder can hide.
    fn stored(json: &str) -> Value {
        crate::value_from_json(json).expect("a payload is JSON")
    }

    #[test]
    fn a_tap_point_survives_the_round_trip() {
        for insertion in Insertion::ALL {
            let config = SoloConfig {
                insertion,
                ..SoloConfig::default()
            };
            let payload = config.encode().unwrap();
            assert_eq!(SoloConfig::decode(&payload), Some(config));
        }
    }

    #[test]
    fn every_setting_survives_the_round_trip() {
        for exclusive in [true, false] {
            for sum in [true, false] {
                let config = SoloConfig {
                    exclusive,
                    level_db: -6.0,
                    sum,
                    duck_db: -12.0,
                    ..SoloConfig::default()
                };
                let payload = config.encode().unwrap();
                assert_eq!(SoloConfig::decode(&payload), Some(config));
            }
        }
    }

    #[test]
    fn a_tap_payload_defaults_the_remaining_settings() {
        let payload = format!(r#"{{"version":{VERSION},"insertion":"post"}}"#);

        assert_eq!(
            SoloConfig::decode(&stored(&payload)),
            Some(SoloConfig {
                insertion: Insertion::PostFader,
                ..SoloConfig::default()
            })
        );
    }

    #[test]
    fn absent_settings_use_listening_defaults() {
        let payload = format!(r#"{{"version":{VERSION},"insertion":"post"}}"#);
        let read = SoloConfig::decode(&stored(&payload)).unwrap();

        assert!(!read.exclusive);
        assert_eq!(read.level_db, 0.0);
        assert!(!read.sum);
        assert_eq!(read.duck_db, 0.0);
    }

    /// `sum` and `duck_db` were added after `VERSION` last moved, and the
    /// payload shape they extend was already in the wild. A setting stored
    /// before they existed has to keep reading exactly as it did -- if it
    /// stopped, every stored insertion, exclusive and level would have been
    /// silently wiped back to the defaults along with it.
    #[test]
    fn a_payload_from_before_summing_and_ducking_still_reads_its_other_settings() {
        let payload = format!(
            r#"{{"version":{VERSION},"insertion":"pre","exclusive":true,"level-db":-6.0}}"#
        );

        assert_eq!(
            SoloConfig::decode(&stored(&payload)),
            Some(SoloConfig {
                insertion: Insertion::PreFader,
                exclusive: true,
                level_db: -6.0,
                sum: false,
                duck_db: 0.0,
            })
        );
    }

    #[test]
    fn an_unreadable_setting_becomes_the_default_tap() {
        let ahead = format!(r#"{{"version":{},"insertion":"pre"}}"#, VERSION + 1);
        assert_eq!(SoloConfig::decode(&stored(&ahead)), None);
        assert_eq!(SoloConfig::decode(&stored("null")), None);

        let unknown = format!(r#"{{"version":{VERSION},"insertion":"elsewhere"}}"#);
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

    #[test]
    fn a_setting_outside_the_range_is_clamped() {
        let wild = format!(r#"{{"version":{VERSION},"level-db":-400.0}}"#);
        let read = SoloConfig::decode(&stored(&wild)).unwrap();

        assert_eq!(read.level_db, SoloConfig::MIN_LEVEL_DB);
    }

    #[test]
    fn a_duck_outside_the_range_is_clamped() {
        let quiet = format!(r#"{{"version":{VERSION},"duck-db":-400.0}}"#);
        assert_eq!(
            SoloConfig::decode(&stored(&quiet)).unwrap().duck_db,
            SoloConfig::MIN_DUCK_DB
        );

        let loud = format!(r#"{{"version":{VERSION},"duck-db":400.0}}"#);
        assert_eq!(
            SoloConfig::decode(&stored(&loud)).unwrap().duck_db,
            SoloConfig::MAX_DUCK_DB
        );
    }

    #[test]
    fn the_retired_mode_envelope_is_rejected() {
        assert!(
            SoloConfig::decode(&stored(r#"{"version":1,"mode":"in-place","dim-db":-20}"#))
                .is_none()
        );
    }
}
