//! How soloing listens: where a soloed strip is tapped, where the result is
//! heard, and what happens to everything that was not soloed.
//!
//! Defined here rather than in the web crate for the same reason [`crate::GraphConfig`]
//! is: the server acts on it. The audio backend reads this out of the `solo`
//! config row and taps every soloed strip at the point it names, so the setting
//! is not a preference about how something is drawn.
//!
//! One setting for the whole machine rather than one per strip. Solo is a way of
//! listening to the mixer, and a cue that meant pre-fader on one strip and
//! post-fader on the next would be answering a different question each time it
//! was pressed. The one part of solo that *is* per-strip is solo safe, which is
//! a statement about a particular channel rather than about how solo works.

use std::str::FromStr;

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, Insertion, Value, ValueExt, is_default};

/// Bumped only if the shape changes incompatibly; an unrecognized version falls
/// back to the default tap rather than to a half-read setting.
const VERSION: u32 = 1;

/// Where the result of a solo is heard.
///
/// Two answers to one question ("where do I hear it"), and deliberately not
/// both at once: a cue that also silenced the mix would leave nowhere to hear
/// the mix from, and a mixer that did both would be answering a question nobody
/// asked twice over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SoloMode {
    /// Cue where there is somewhere to hear a cue, in place otherwise.
    ///
    /// The default, because it is the only one that works on either setup
    /// without being told. It has one surprise (flagging an output as a monitor
    /// changes what solo does), so anything offering this should say which of
    /// the two is actually in force.
    #[default]
    Auto,
    /// The cue bus: soloed strips are summed and every monitor carries that
    /// instead of its own mix. The mix itself is untouched, which is what makes
    /// solo safe to press on a running mixer, and what makes it silent when
    /// there is no monitor to carry it.
    Cue,
    /// Solo in place: everything that was not soloed drops away, in the mix
    /// itself. The answer for a desk with one pair of speakers and nowhere to
    /// put a monitor, at the cost of being heard by everyone the mix reaches.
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
    ///
    /// Only [`SoloMode::Auto`] consults the argument. Answering with a
    /// [`SoloRouting`] rather than with another [`SoloMode`] is what stops
    /// anything downstream having to wonder whether `Auto` has been resolved
    /// yet: the audio thread is handed a decision, not a question.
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
///
/// A type of its own rather than a `SoloMode` that promises not to be `Auto`:
/// the promise would have to be restated at every point that reads it, and the
/// one place it mattered would be the one that forgot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SoloRouting {
    /// Monitors carry the cue; the mix is untouched.
    #[default]
    Cue,
    /// Un-soloed strips drop away in the mix itself.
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
///
/// The insertion point and the mode are stored as the same short strings they
/// are written as everywhere else (`pre`, `pre-fx`, `post`, `post-fx`; `auto`,
/// `cue`, `in-place`) rather than as integers: a config payload is read by
/// people, and a `4` in it says nothing.
///
/// Every optional field is absent from a payload written before it existed, and
/// reads back as the behaviour livemix already had rather than as `false` or
/// `0.0`; see the tests at the bottom of this file, one per field.
///
/// Kebab-case, like every other key livemix stores, and declared on the type so
/// that a field added later is spelled like the ones beside it. This is the one
/// envelope where renaming keys did *not* come with a version bump: the version
/// is what says a payload cannot be read at all, and these three fields already
/// read as livemix's own behaviour when they are absent, so an older payload
/// gives up its dim, its cue trim and its mute rule and keeps everything else,
/// which is the same thing a payload from before they existed does.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    insertion: Option<String>,
    /// Absent in a payload written before the setting existed, which reads as
    /// the default rather than as `false`: the behaviour it turns off is the one
    /// livemix had when nothing could say otherwise.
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
    /// Which of the four points on a soloed strip the monitor hears.
    ///
    /// Pre-fader is the classic PFL: the strip is heard as it arrived,
    /// regardless of where its fader happens to be sitting, which is what makes
    /// solo a way of finding a signal. Post-fader is AFL: the strip is heard as
    /// it is being mixed.
    pub insertion: Insertion,
    /// Where the result of a solo is heard: on a monitor, or in the mix itself.
    pub mode: SoloMode,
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
    /// How far the material that was *not* soloed drops, in decibels.
    ///
    /// One setting serving both modes, because it is one question: how far down
    /// does everything you did not solo go. In cue mode that is the monitor's
    /// own mix, dropping under the cue it has been handed; in place it is every
    /// strip that is neither soloed nor safe. [`SoloConfig::MIN_DIM_DB`] is all
    /// the way, and is the default because that is what both did before there
    /// was a setting.
    pub dim_db: f32,
    /// Whether pressing solo on one strip clears it everywhere else.
    ///
    /// Off by default: additive is what livemix has always done, and it is the
    /// reading that lets two channels be compared against each other. Turning
    /// this on is asking for the one-at-a-time behaviour, which is quicker for
    /// walking a desk looking for something.
    pub exclusive: bool,
    /// Cue trim, in decibels: how loud the cue is handed to a monitor.
    ///
    /// Nothing to do with [`SoloConfig::dim_db`], which is about everything
    /// else. A cue summed from several soloed strips can sit well above one
    /// summed from a single quiet one, and this is the knob for that; it does
    /// not exist in place, where a strip is heard at the level it is mixed at.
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
    ///
    /// **The fader's floor, named rather than restated.** It is the same
    /// question — where a level stops being one — and it was written out here as
    /// its own `-120.0`, which is how it came to disagree with the fader's own
    /// bottom the moment that moved. `dsp::from_db` yields exactly zero here and
    /// `dsp` asserts as much at compile time, so a dim that promised silence
    /// cannot come to leave an inaudible trickle behind.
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
    ///
    /// Every field here already reads as that default when it is absent (that
    /// is what the whole of `decode` above is), so writing one that has not been
    /// moved says the same thing twice, and a row of six of them is a row
    /// nothing in it was chosen. What is stored is then exactly what somebody
    /// changed, which is what makes the raw settings page readable.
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
