//! Which project the desk is on, kept across a restart.

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, ProjectId, Value, ValueExt};

/// Bumped only if the shape changes incompatibly; an unrecognized version reads
/// as no project at all, which is the desk this setting was added to and is
/// always a safe answer.
const VERSION: u32 = 1;

/// JSON envelope for [`CurrentProjectConfig`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    project: ProjectId,
}

/// **Which project the timeline came from**, written down so a restart can go
/// on saying it.
///
/// The identifier and not the name: a project renamed while the desk was down
/// is still the same project, and is named by whatever it is called now. Only
/// the name is remembered -- nothing here reopens the project, so whatever is
/// on the timeline at startup stays exactly where it was left.
///
/// Absent rather than empty when the desk is on nothing, so there is one way to
/// write down having no project rather than two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrentProjectConfig {
    pub project: ProjectId,
}

impl CurrentProjectConfig {
    /// The configuration key this setting is stored under.
    pub const KEY: ConfigKey = ConfigField::Project.key();

    /// Which project is open is a fact about the desk and not about who is
    /// looking at it: two browsers on the same mixer are in the same project,
    /// and the one that opens another moves both.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// Read the setting back, or `None` if the payload is not a version this
    /// build understands.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            project: stored.project,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            project: self.project,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{CurrentProjectConfig, VERSION};
    use crate::{ProjectId, ValueExt};

    /// A stored payload, as the column holds it. Written out as JSON in these
    /// tests because that is what an older livemix left behind and what this has
    /// to go on reading — a `Stored` built in Rust would only ever test this
    /// build against itself.
    fn stored(json: &str) -> crate::Value {
        crate::value_from_json(json).expect("a payload is JSON")
    }

    #[test]
    fn a_project_survives_the_round_trip() {
        let config = CurrentProjectConfig {
            project: ProjectId::new(0x0123456789abcdef),
        };

        let payload = config.encode().expect("a payload");

        assert_eq!(
            payload.to_json().as_deref(),
            Some(r#"{"version":1,"project":"ASNFZ4mrze8"}"#)
        );

        assert_eq!(CurrentProjectConfig::decode(&payload), Some(config));
    }

    /// A payload this build cannot read leaves the desk on nothing rather than
    /// on a project nobody can name.
    #[test]
    fn an_unreadable_setting_is_no_project() {
        assert_eq!(CurrentProjectConfig::decode(&stored("{}")), None);
        assert_eq!(CurrentProjectConfig::decode(&stored("null")), None);
        assert_eq!(
            CurrentProjectConfig::decode(&stored(&format!(r#"{{"version":{VERSION}}}"#))),
            None
        );
        assert_eq!(
            CurrentProjectConfig::decode(&stored(&format!(
                r#"{{"version":{},"project":"ASNFZ4mrze8"}}"#,
                VERSION + 1
            ))),
            None
        );
        assert_eq!(
            CurrentProjectConfig::decode(&stored(r#"{"version":1,"project":"not an identifier"}"#)),
            None
        );
    }
}
