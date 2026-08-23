//! Which audio stack livemix runs on.
//!
//! **Every backend livemix knows about is named here, whether or not this build
//! contains it.** That is the point of the list: a machine reports which of these
//! it can actually run, and a setting that names one it cannot is a setting to be
//! shown as wrong rather than one to be quietly replaced. A daemon that is not
//! running today may be running in a minute, and the answer somebody gave should
//! still be there when it is.
//!
//! Defined in `api` rather than in the server because the settings page draws the
//! same list the server dispatches on, and two spellings of one backend's name is
//! two ways for that to come apart.
//!
//! # Adding one
//!
//! A variant here, a `name` that is lowercase and stable — it is written into the
//! config row and typed on the command line, so it is a compatibility surface —
//! and a module behind `livemix::audio_backend::platform`. Nothing else: the
//! command line builds its accepted values from [`AudioBackendKind::ALL`], and so
//! does the settings page.

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};

/// One audio stack livemix can run on.
///
/// Ordered best-first *within a platform*, which is what makes
/// [`AudioBackendKind::ALL`] usable as the search order when nothing has been
/// configured: the first entry a build can actually run is the one it runs.
/// [`AudioBackendKind::Null`] is therefore last, since it is what is left when
/// nothing else answers rather than something to prefer.
/// **The encoded name is spelled out per variant rather than derived.** A
/// `name_all` rule would make `PipeWire` into `pipe-wire`, which is not what
/// [`AudioBackendKind::name`] answers and not what anybody types — and a config
/// row that disagrees with the command line about how a backend is spelled is the
/// one failure this whole type exists to prevent. The two are held together by
/// `the_stored_spelling_is_the_one_that_is_typed` below.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AudioBackendKind {
    /// PipeWire, through a client node in the graph.
    #[musli(Text, name = "pipewire")]
    PipeWire,
    /// WASAPI, through shared-mode endpoints.
    #[musli(Text, name = "wasapi")]
    Wasapi,
    /// A mixer with nowhere to send the result.
    ///
    /// **Not the same as running without audio at all.** `--without-audio` starts
    /// no audio thread, so there is no clock, no cycle, no plugin ever runs and
    /// every meter is dead. This runs the whole desk on a clock of its own and
    /// throws the output away, which is what makes it useful headless — and what
    /// makes "this platform has no audio stack livemix supports" an ordinary
    /// choice rather than a special case.
    #[musli(Text, name = "null")]
    Null,
}

impl AudioBackendKind {
    /// Every backend livemix knows about, best first.
    ///
    /// Not every one of these is in every build; ask the server which are. See
    /// the module documentation for why the unavailable ones are still listed.
    pub const ALL: &'static [Self] = &[Self::PipeWire, Self::Wasapi, Self::Null];

    /// The stable lowercase name.
    ///
    /// **A compatibility surface**: it is what is stored in the config row and
    /// what is typed after `--audio-backend`, so renaming one silently retires
    /// whatever anybody had configured.
    pub const fn name(self) -> &'static str {
        match self {
            Self::PipeWire => "pipewire",
            Self::Wasapi => "wasapi",
            Self::Null => "null",
        }
    }

    /// What to call it in front of a person.
    pub const fn title(self) -> &'static str {
        match self {
            Self::PipeWire => "PipeWire",
            Self::Wasapi => "WASAPI",
            Self::Null => "None",
        }
    }

    /// One line for the settings page, under the name.
    pub const fn description(self) -> &'static str {
        match self {
            Self::PipeWire => "A node in the PipeWire graph, patched from the desk.",
            Self::Wasapi => "Windows audio endpoints, opened in shared mode.",
            Self::Null => "Run the mixer with nowhere to send the sound.",
        }
    }
}

impl fmt::Display for AudioBackendKind {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What a name that is not one of [`AudioBackendKind::ALL`] answers with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownAudioBackend(String);

impl fmt::Display for UnknownAudioBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not an audio backend livemix knows; try ",
            self.0
        )?;

        // Listed rather than named generically, because the whole reason a name
        // is rejected is that the person writing it did not know which are
        // spelled how.
        for (at, kind) in AudioBackendKind::ALL.iter().enumerate() {
            if at > 0 {
                f.write_str(", ")?;
            }

            f.write_str(kind.name())?;
        }

        Ok(())
    }
}

impl core::error::Error for UnknownAudioBackend {}

impl FromStr for AudioBackendKind {
    type Err = UnknownAudioBackend;

    fn from_str(string: &str) -> Result<Self, Self::Err> {
        // Case-insensitive on the way in and lowercase on the way out: `WASAPI`
        // is how the stack spells itself, and refusing it because the stored form
        // is lowercase would be pedantry at the command line.
        Self::ALL
            .iter()
            .copied()
            .find(|kind| kind.name().eq_ignore_ascii_case(string))
            .ok_or_else(|| UnknownAudioBackend(string.to_owned()))
    }
}

/// Whether a backend can be run here, and if not, whether waiting would help.
///
/// **The two failures are not the same failure, and a settings page that drew
/// them alike would be lying about one of them.** A backend missing from the
/// build is missing until somebody ships a different build. A backend that is
/// present and will not start is one whose daemon is down, and starting the
/// daemon fixes it with no configuration change at all — which is exactly the
/// case a stored setting must survive rather than be corrected for.
#[derive(Debug, Encode, Decode, Clone, PartialEq, Eq)]
#[musli(Text, name_all = "kebab-case")]
pub enum Availability {
    /// Present in this build and running, or able to.
    Available,
    /// Present in this build, but it would not start.
    ///
    /// Carries what it said, because "PipeWire is unavailable" is not something
    /// anybody can act on and "could not connect to the daemon socket" is.
    Unavailable { reason: String },
    /// Not in this build at all. Waiting will not help.
    Absent,
}

impl Availability {
    /// Whether livemix could run on this backend right now.
    #[inline]
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }

    /// Whether this is worth trying again later.
    ///
    /// True only for a backend that is in the build, which is what separates a
    /// daemon that is down from a platform that never had one.
    #[inline]
    pub fn may_return(&self) -> bool {
        matches!(self, Self::Unavailable { .. })
    }
}

/// One backend, and what this machine can do with it.
#[derive(Debug, Encode, Decode, Clone, PartialEq, Eq)]
#[musli(Text, name_all = "kebab-case")]
pub struct AudioBackendStatus {
    pub kind: AudioBackendKind,
    pub availability: Availability,
}

#[cfg(test)]
mod tests {
    use super::{AudioBackendKind, Availability};

    /// **The names are a compatibility surface.** They go into a stored config
    /// row and onto the command line, so this test is here to be *broken* by a
    /// rename — at which point the question is whether old rows still read, not
    /// whether the test is wrong.
    #[test]
    fn the_names_are_what_is_written_down() {
        assert_eq!(AudioBackendKind::PipeWire.name(), "pipewire");
        assert_eq!(AudioBackendKind::Wasapi.name(), "wasapi");
        assert_eq!(AudioBackendKind::Null.name(), "null");
    }

    /// **The spelling a backend is stored under is the spelling it is typed
    /// under.** These are two mechanisms — a musli name and a `match` arm — and
    /// nothing but this test holds them together. It caught a real one: a
    /// `name_all = "kebab-case"` rule on the enum encoded `PipeWire` as
    /// `pipe-wire`, so a backend chosen on the settings page would have been
    /// stored under a name the command line could not accept and `FromStr` could
    /// not parse.
    #[test]
    fn the_stored_spelling_is_the_one_that_is_typed() {
        for &kind in AudioBackendKind::ALL {
            let encoded = crate::value_of(&kind).expect("a kind encodes");
            let json = crate::ValueExt::to_json(&encoded).expect("a value is JSON");

            assert_eq!(
                json,
                format!("\"{}\"", kind.name()),
                "{kind} is stored under a different name than it is typed under"
            );
        }
    }

    /// Every kind round-trips through its own name, and no two share one.
    #[test]
    fn every_kind_parses_back_from_its_name() {
        let mut names = Vec::new();

        for &kind in AudioBackendKind::ALL {
            assert_eq!(kind.name().parse(), Ok(kind));
            names.push(kind.name());
        }

        let total = names.len();
        names.sort_unstable();
        names.dedup();

        assert_eq!(names.len(), total, "two backends share a name");
    }

    /// Typed by a person, not read from a row.
    #[test]
    fn a_name_is_taken_however_it_is_capitalised() {
        assert_eq!("WASAPI".parse(), Ok(AudioBackendKind::Wasapi));
        assert_eq!("PipeWire".parse(), Ok(AudioBackendKind::PipeWire));
    }

    /// A name nobody has is refused, and the refusal says what the choices are.
    #[test]
    fn an_unknown_name_lists_the_ones_there_are() {
        let error = "jack".parse::<AudioBackendKind>().unwrap_err();
        let said = error.to_string();

        assert!(said.contains("jack"), "{said}");

        for kind in AudioBackendKind::ALL {
            assert!(said.contains(kind.name()), "{said} omits {kind}");
        }
    }

    /// **Only one of the two failures is worth waiting on**, which is the whole
    /// distinction the settings page draws.
    #[test]
    fn a_daemon_that_is_down_is_told_apart_from_a_build_without_it() {
        let down = Availability::Unavailable {
            reason: "no socket".to_owned(),
        };

        assert!(down.may_return());
        assert!(!down.is_available());

        assert!(!Availability::Absent.may_return());
        assert!(!Availability::Absent.is_available());

        assert!(Availability::Available.is_available());
        assert!(!Availability::Available.may_return());
    }

    /// The null backend is last, so that walking `ALL` for the first thing that
    /// runs never prefers silence to a real stack.
    #[test]
    fn silence_is_the_last_resort() {
        assert_eq!(AudioBackendKind::ALL.last(), Some(&AudioBackendKind::Null));
    }
}
