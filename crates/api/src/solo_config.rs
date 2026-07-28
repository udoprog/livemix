//! Where a soloed strip's signal is taken from.
//!
//! Defined here rather than in the web crate for the same reason [`crate::GraphConfig`]
//! is: the server acts on it. The audio backend reads this out of the `solo`
//! config row and taps every soloed strip at the point it names, so the setting
//! is not a preference about how something is drawn.
//!
//! One setting for the whole machine rather than one per strip. Solo is a way of
//! listening to the mixer, and a cue that meant pre-fader on one strip and
//! post-fader on the next would be answering a different question each time it
//! was pressed.

use serde::{Deserialize, Serialize};

use crate::{ConfigScope, Insertion};

/// Bumped only if the shape changes incompatibly; an unrecognized version falls
/// back to the default tap rather than to a half-read setting.
const VERSION: u32 = 1;

/// JSON envelope for [`SoloConfig`].
///
/// The insertion point is stored as the same short string it is written as
/// everywhere else (`pre`, `pre-fx`, `post`, `post-fx`) rather than as the
/// integer the columns use: a config payload is read by people, and a `4` in it
/// says nothing.
#[derive(Debug, Serialize, Deserialize)]
struct Stored {
    version: u32,
    #[serde(default)]
    insertion: Option<String>,
    /// Absent in a payload written before the setting existed, which reads as
    /// the default rather than as `false`: the behaviour it turns off is the one
    /// livemix had when nothing could say otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ignores_mute: Option<bool>,
}

/// How soloing listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoloConfig {
    /// Which of the four points on a soloed strip the monitor hears.
    ///
    /// Pre-fader is the classic PFL: the strip is heard as it arrived,
    /// regardless of where its fader happens to be sitting, which is what makes
    /// solo a way of finding a signal. Post-fader is AFL: the strip is heard as
    /// it is being mixed.
    pub insertion: Insertion,
    /// Whether the cue is heard even when the strip it comes from is muted.
    ///
    /// On by default, because muting a channel and then soloing it to hear what
    /// is on it is the ordinary way to identify one, and a cue that went silent
    /// exactly when it was reached for would have failed at its one job.
    ///
    /// A setting rather than a rule, because consoles genuinely disagree: some
    /// treat mute as final and let it silence the cue too, which is the reading
    /// that a muted channel should be inaudible *everywhere*. Turning this off
    /// is asking for that.
    ///
    /// Only a post-fader tap is affected either way. Mute rides in the fader, so
    /// a pre-fader cue never followed one to begin with.
    pub ignores_mute: bool,
}

impl Default for SoloConfig {
    #[inline]
    fn default() -> Self {
        Self {
            // The finished signal as it leaves the strip, matching every other
            // insertion default in livemix: a solo answers "what does this sound
            // like in the mix" until it is asked to answer something else.
            insertion: Insertion::PostFaderEffects,
            ignores_mute: true,
        }
    }
}

impl SoloConfig {
    /// The configuration key these settings are stored under.
    pub const KEY: &'static str = "solo";

    /// How soloing listens belongs to the machine: the monitor is a physical
    /// output that one person is wearing, so two sessions cannot each have their
    /// own answer for it.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub fn decode(payload: &str) -> Option<Self> {
        let stored: Stored = serde_json::from_str(payload).ok()?;

        if stored.version != VERSION {
            return None;
        }

        // A point this build does not recognize is not a reason to refuse the
        // whole setting: solo still has to work, so it falls back to the
        // default tap exactly as an unwritten value does.
        let insertion = stored
            .insertion
            .as_deref()
            .and_then(|s| s.parse::<Insertion>().ok())
            .unwrap_or_default();

        Some(Self {
            insertion,
            ignores_mute: stored.ignores_mute.unwrap_or(true),
        })
    }

    pub fn encode(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&Stored {
            version: VERSION,
            insertion: Some(self.insertion.short().to_owned()),
            ignores_mute: Some(self.ignores_mute),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{SoloConfig, VERSION};
    use crate::Insertion;

    #[test]
    fn a_tap_point_survives_the_round_trip() {
        for insertion in Insertion::ALL {
            for ignores_mute in [true, false] {
                let config = SoloConfig {
                    insertion,
                    ignores_mute,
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
            SoloConfig::decode(&older),
            Some(SoloConfig {
                insertion: Insertion::PostFader,
                ignores_mute: true,
            })
        );
    }

    #[test]
    fn an_unreadable_setting_becomes_the_default_tap() {
        let ahead = format!(r#"{{"version":{},"insertion":"pre"}}"#, VERSION + 1);
        assert_eq!(SoloConfig::decode(&ahead), None);
        assert_eq!(SoloConfig::decode("null"), None);

        // A payload of the right version naming a point this build has never
        // heard of still yields a working solo.
        let unknown = format!(r#"{{"version":{VERSION},"insertion":"sidechain"}}"#);
        assert_eq!(SoloConfig::decode(&unknown), Some(SoloConfig::default()));

        let missing = format!(r#"{{"version":{VERSION}}}"#);
        assert_eq!(SoloConfig::decode(&missing), Some(SoloConfig::default()));
    }
}
