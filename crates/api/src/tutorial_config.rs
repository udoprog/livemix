//! How much of livemix's own introduction has been read.
//!
//! **What has been read is one number, not a list.** Every tutorial section
//! names the version of livemix it arrived with, and what is stored is a
//! *cutoff*: the highest version anybody has said they are done with. Everything
//! above it is still owed. A list of dismissed sections would go stale the
//! moment one was renamed, and would say nothing at all about a section written
//! after it was stored — which is the case this exists to answer, since the same
//! row is what introduces a new feature to somebody who has been using livemix
//! for a year.
//!
//! An absent row is somebody who has never been told anything, and is not the
//! same as a cutoff of `0.0.0`, which is somebody who has read the introduction.
//! That is why [`TutorialConfig::cutoff`] is an `Option` rather than a version
//! starting at zero.
//!
//! The *sections* live in the web crate, beside the markdown they are: what is
//! shipped to read is a fact about the frontend, and only this — the answer —
//! is stored. It is here rather than there because the server writes one itself:
//! see `livemix::Db::without_tutorial`, which is how the browser suite starts a
//! livemix with nothing left to read.

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, Global, Value, is_default};

/// Bumped only if the shape changes incompatibly; an unrecognized version falls
/// back to the defaults, which for this setting means the introduction is
/// offered again rather than a cutoff nobody wrote being honoured.
const VERSION: u32 = 1;

/// JSON envelope for [`TutorialConfig`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    /// The highest section version that has been read, as text, so a row can be
    /// read by eye on the raw settings page. Absent is nobody having said so.
    #[musli(default, skip_encoding_if = is_default)]
    cutoff: Option<String>,
}

/// How much of the introduction has been read.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TutorialConfig {
    /// The highest version anybody has finished with, or `None` for never.
    pub cutoff: Option<Version>,
}

impl TutorialConfig {
    /// The configuration key these settings are stored under.
    pub const KEY: ConfigKey = ConfigField::Tutorial.key();

    /// What somebody has been told is a fact about them rather than about which
    /// mixer they are looking at, so it is the machine's and not a session's: a
    /// new session must not introduce livemix all over again.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// Nothing left to read, whatever is shipped now or later.
    ///
    /// A real cutoff and not a flag beside one, so there is one question here
    /// and not two. What writes it is the browser suite, which needs a livemix
    /// with no introduction over it and cannot know which versions this build
    /// happens to ship.
    pub const READ_EVERYTHING: Self = Self {
        cutoff: Some(Version::MAX),
    };

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub fn decode(value: &Value<Global>) -> Option<Self> {
        let stored: Stored = crate::value_to(value)?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            // A cutoff that does not parse is read as no cutoff at all, which
            // offers the introduction again. The other way round — reading it as
            // the highest there is — would silently swallow every section a
            // later build ships.
            cutoff: stored.cutoff.as_deref().and_then(|v| v.parse().ok()),
        })
    }

    pub fn encode(&self) -> Option<Value<Global>> {
        crate::value_of(&Stored {
            version: VERSION,
            cutoff: self.cutoff.map(|v| v.to_string()),
        })
    }
}

/// A release of livemix, as a tutorial section names it.
///
/// Three numbers and no pre-release or build metadata: this is only ever
/// compared against versions written in this repository, so the parts of
/// semantic versioning that exist for a registry are parts nothing here would
/// ever read.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    major: u32,
    minor: u32,
    patch: u32,
}

impl Version {
    /// Higher than any version livemix will be given.
    pub const MAX: Self = Self::new(u32::MAX, u32::MAX, u32::MAX);

    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }
}

/// A string that is not three numbers separated by dots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseVersionError;

impl fmt::Display for ParseVersionError {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a version")
    }
}

impl core::error::Error for ParseVersionError {}

impl FromStr for Version {
    type Err = ParseVersionError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let mut parts = input.split('.');

        let mut next = || {
            parts
                .next()
                .ok_or(ParseVersionError)?
                .parse::<u32>()
                .map_err(|_| ParseVersionError)
        };

        let version = Self {
            major: next()?,
            minor: next()?,
            patch: next()?,
        };

        // A fourth part is a version this is not, rather than one to read the
        // first three of: whatever wrote it meant something else by it.
        if parts.next().is_some() {
            return Err(ParseVersionError);
        }

        Ok(version)
    }
}

impl fmt::Display for Version {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    /// A stored payload, as the column holds it. Written out as JSON in these
    /// tests because that is what an older livemix left behind and what this has
    /// to go on reading — a `Stored` built in Rust would only ever test this
    /// build against itself.
    fn stored(json: &str) -> crate::Value<crate::Global> {
        crate::value_from_json(json).expect("a payload is JSON")
    }

    use super::{TutorialConfig, VERSION, Version};

    #[test]
    fn versions_read_and_order_as_numbers() {
        assert_eq!("1.2.3".parse(), Ok(Version::new(1, 2, 3)));
        assert_eq!(Version::new(1, 2, 3).to_string(), "1.2.3");

        assert!(Version::new(0, 10, 0) > Version::new(0, 9, 9));
        assert!(Version::new(2, 0, 0) > Version::new(1, 99, 99));
        assert!(Version::MAX > Version::new(9999, 0, 0));

        assert!("1.2".parse::<Version>().is_err());
        assert!("1.2.3.4".parse::<Version>().is_err());
        assert!("1.2.x".parse::<Version>().is_err());
    }

    #[test]
    fn a_cutoff_survives_the_round_trip() {
        for config in [
            TutorialConfig::default(),
            TutorialConfig::READ_EVERYTHING,
            TutorialConfig {
                cutoff: Some(Version::new(1, 2, 3)),
            },
        ] {
            let payload = config.encode().unwrap();
            assert_eq!(TutorialConfig::decode(&payload), Some(config));
        }
    }

    /// **An absent cutoff is not a cutoff of `0.0.0`.** One is somebody who has
    /// never been told anything; the other is somebody who has read the
    /// introduction and said so.
    #[test]
    fn never_asked_is_not_the_same_as_done_with_the_first_one() {
        assert_eq!(TutorialConfig::default().cutoff, None);

        let read = TutorialConfig {
            cutoff: Some(Version::default()),
        };

        assert_ne!(TutorialConfig::default(), read);
        assert_eq!(TutorialConfig::decode(&read.encode().unwrap()), Some(read));
    }

    /// A payload this build cannot read leaves the introduction owed rather than
    /// swallowed: the safe answer to "how much have they read" is none of it.
    #[test]
    fn an_unreadable_setting_owes_everything() {
        assert_eq!(TutorialConfig::decode(&stored("{}")), None);
        assert_eq!(TutorialConfig::decode(&stored("null")), None);
        assert_eq!(
            TutorialConfig::decode(&stored(&format!(r#"{{"version":{}}}"#, VERSION + 1))),
            None
        );

        // A cutoff that is not a version, inside a payload this build otherwise
        // understands: the envelope reads, and the answer it carries does not.
        let bad = format!(r#"{{"version":{VERSION},"cutoff":"tomorrow"}}"#);

        assert_eq!(
            TutorialConfig::decode(&stored(&bad)),
            Some(TutorialConfig { cutoff: None })
        );
    }
}
