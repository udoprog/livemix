//! How soloing listens: where a soloed strip is tapped, where the result is
//! heard, and what happens to everything that was not soloed.

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, Insertion, Value, ValueExt, is_default};

/// Bumped only if the shape changes incompatibly; an unrecognized version falls
/// back to the default tap rather than to a half-read setting.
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
}

/// How soloing listens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoloConfig {
    pub insertion: Insertion,
    pub exclusive: bool,
    pub level_db: f32,
}

impl Default for SoloConfig {
    #[inline]
    fn default() -> Self {
        Self {
            insertion: Insertion::PostFaderEffects,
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

        let insertion = stored
            .insertion
            .as_deref()
            .and_then(|s| s.parse::<Insertion>().ok())
            .unwrap_or_default();

        Some(Self {
            insertion,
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
            exclusive: (self.exclusive != defaults.exclusive).then_some(self.exclusive),
            level_db: (self.level_db != defaults.level_db).then_some(self.level_db),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{SoloConfig, VERSION};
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
            let config = SoloConfig {
                exclusive,
                level_db: -6.0,
                ..SoloConfig::default()
            };
            let payload = config.encode().unwrap();
            assert_eq!(SoloConfig::decode(&payload), Some(config));
        }
    }

    #[test]
    fn a_tap_payload_defaults_the_remaining_settings() {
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

        assert!(!read.exclusive);
        assert_eq!(read.level_db, 0.0);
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
    fn the_retired_mode_envelope_is_rejected() {
        assert!(
            SoloConfig::decode(&stored(r#"{"version":1,"mode":"in-place","dim-db":-20}"#))
                .is_none()
        );
    }
}
