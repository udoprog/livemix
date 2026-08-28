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
//! and a module behind `livemix::audio::platform`. Nothing else: the
//! command line builds its accepted values from [`AudioBackendKind::ALL`], and so
//! does the settings page.

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};

/// One audio stack livemix can run on.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AudioBackendKind {
    #[musli(Text, name = "pipewire")]
    PipeWire,
    #[musli(Text, name = "wasapi")]
    Wasapi,
    #[musli(Text, name = "null")]
    Null,
}

impl AudioBackendKind {
    /// Every backend livemix knows about, best first.
    pub const ALL: &'static [Self] = &[Self::PipeWire, Self::Wasapi, Self::Null];

    /// The stable lowercase name.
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

    /// What this backend can do, so a client can say what it cannot.
    pub const fn capabilities(self) -> BackendCapabilities {
        match self {
            Self::PipeWire => BackendCapabilities {
                quantum: QuantumControl::Negotiated,
                publishes_devices: true,
            },
            // Endpoints livemix opens itself, and nothing else on the machine
            // takes part in any of it.
            Self::Wasapi => BackendCapabilities {
                quantum: QuantumControl::PerStream,
                publishes_devices: false,
            },
            // Nowhere for the sound to go is nowhere for any of this to happen
            // either.
            Self::Null => BackendCapabilities {
                quantum: QuantumControl::Fixed,
                publishes_devices: false,
            },
        }
    }
}

/// How a backend arrives at the number of frames it runs per cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum QuantumControl {
    Negotiated,
    PerStream,
    Fixed,
}

impl QuantumControl {
    /// Whether the size belongs to the whole machine rather than to livemix
    /// alone.
    #[inline]
    pub const fn is_shared(self) -> bool {
        matches!(self, Self::Negotiated)
    }

    /// Whether a size can be asked for at all, however it is then arrived at.
    #[inline]
    pub const fn is_settable(self) -> bool {
        !matches!(self, Self::Fixed)
    }
}

/// What one audio backend is able to do, as far as a client has to care.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct BackendCapabilities {
    pub quantum: QuantumControl,
    pub publishes_devices: bool,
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
#[derive(Debug, Encode, Decode, Clone, PartialEq, Eq)]
#[musli(Text, name_all = "kebab-case")]
pub enum Availability {
    Available,
    Unavailable { reason: String },
    Absent,
}

impl Availability {
    /// Whether livemix could run on this backend right now.
    #[inline]
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }

    /// Whether this is worth trying again later.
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

    /// **A backend that opens its own devices shares nothing**, and both
    /// capabilities are ways of saying that. Written out per backend rather than
    /// derived from one flag because they are two separate questions that happen
    /// to agree today: a backend could gain the ability to publish a device
    /// without ever gaining a shared quantum.
    #[test]
    fn only_a_graph_shares_anything() {
        let pipewire = AudioBackendKind::PipeWire.capabilities();

        assert!(pipewire.quantum.is_shared());
        assert!(pipewire.publishes_devices);

        for kind in [AudioBackendKind::Wasapi, AudioBackendKind::Null] {
            let can = kind.capabilities();

            assert!(
                !can.quantum.is_shared(),
                "{kind} has no graph to share a quantum"
            );
            assert!(!can.publishes_devices, "{kind} publishes no devices");
        }
    }

    /// **Shared and settable are two questions, and WASAPI is what separates
    /// them.** It shares nothing and is still livemix's to pick, which a single
    /// flag could not say — the whole reason [`QuantumControl`] is an enum. A
    /// backend with no device to ask is the only one where the control is dead.
    #[test]
    fn a_size_nobody_shares_is_still_a_size_to_pick() {
        use super::QuantumControl;

        for (kind, expected) in [
            (AudioBackendKind::PipeWire, QuantumControl::Negotiated),
            (AudioBackendKind::Wasapi, QuantumControl::PerStream),
            (AudioBackendKind::Null, QuantumControl::Fixed),
        ] {
            assert_eq!(kind.capabilities().quantum, expected, "{kind}");
        }

        assert!(QuantumControl::PerStream.is_settable());
        assert!(!QuantumControl::PerStream.is_shared());

        assert!(QuantumControl::Negotiated.is_settable());
        assert!(!QuantumControl::Fixed.is_settable());
    }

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
