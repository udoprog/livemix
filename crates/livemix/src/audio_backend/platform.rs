//! The platform layer.
//!
//! # Adding a platform
//!
//! A backend is one module exposing exactly one type and two items:
//!
//! ```ignore
//! pub(crate) struct AudioBackend<'a>;
//!
//! impl<'a> AudioBackend<'a> {
//!     pub(crate) fn new(
//!         shutdown: &'a Wake,
//!         notify: &'a Wake,
//!         client: &'a SharedClient,
//!         icon: Option<String>,
//!     ) -> anyhow::Result<Self>;
//!
//!     pub(crate) fn run(&mut self) -> anyhow::Result<()>;
//! }
//! ```
//!
//! `new` is allowed to talk to the audio stack, and is expected to: it runs
//! before the thread has been given its scheduling policy, which is exactly when
//! a connection that takes a while to answer should be waited for. What it must
//! not do is *fail* for a reason that will pass — a stack that is not up yet is
//! something `run` reconnects to, not something that ends the mixer.
//!
//! `run` returns only when [`Wake::take`] on `shutdown` says so, or when it
//! cannot go on. Everything in between is its own: it waits however its stack
//! wants to be waited on, drives [`Processor::process`] once per cycle through a
//! [`Transport`] of its own, and answers `notify` by draining
//! [`SharedClient::next`] between cycles. **Both doorbells have to be inside that
//! wait rather than beside it**, which is what [`crate::wake`] exists to make
//! possible; a backend that only checks them when the graph happens to knock is a
//! desk that ignores its own faders while nothing is playing.
//!
//! `icon` is the theme name a device publishes, or `None` where livemix has not
//! installed one. Resolved by the caller because the answer is a question for the
//! file system and this is the thread that must not ask one — a backend whose
//! platform has no notion of a device icon simply ignores it.
//!
//! **What is *not* a backend's to decide**: what a cycle does, what a fader
//! means, what the plugins are, where a track records to. All of that is the
//! mixer's, and reaching it is the whole of the interface above.
//!
//! ## What is still to be shared
//!
//! One thing above is a promise this layer does not yet keep. Draining
//! `SharedClient::next` into the mixer — some two thousand lines of reconciling
//! strips, buses, plugins, DCAs and tracks — is not a PipeWire question, and it
//! currently lives inside the PipeWire backend because that is the only place it
//! has ever been asked. Only a handful of points in that pass touch the graph at
//! all.
//!
//! It is left there deliberately until a second backend is real. The shape of the
//! seam between "reconcile the mixer" and "tell the graph" is guessable from one
//! implementation and knowable from two, and a wrong guess is worse than the
//! duplication it was meant to prevent. See `pipewire::Bridge::update_from_client`,
//! which is what a second backend should be pulling *out* of, not copying.
//!
//! [`Processor::process`]: crate::mixer::Processor::process
//! [`SharedClient::next`]: crate::SharedClient::next
//! [`Transport`]: crate::mixer::Transport
//! [`Wake::take`]: crate::Wake::take

mod null;

#[cfg(target_os = "linux")]
#[path = "platform/pipewire/mod.rs"]
mod pipewire;

#[cfg(target_os = "windows")]
#[path = "platform/windows/mod.rs"]
mod windows;

use anyhow::Result;
use api::{AudioBackendKind, AudioBackendStatus, Availability};

use crate::{SharedClient, Wake};

/// Which backends this build contains at all.
///
/// **A fact about the build, and the coarser of the two questions.** A backend
/// missing from here is missing until somebody ships a different binary — the
/// PipeWire backend cannot even compile on Windows, since its dependencies are
/// Linux-only. That is different from a backend which is present and will not
/// start, which is a daemon being down and fixes itself; see
/// [`api::Availability`], which the two are reported through.
///
/// Ordered as [`AudioBackendKind::ALL`] is, best first, so the first entry is
/// what an unconfigured livemix runs.
pub(crate) const COMPILED: &[AudioBackendKind] = &[
    #[cfg(target_os = "linux")]
    AudioBackendKind::PipeWire,
    #[cfg(target_os = "windows")]
    AudioBackendKind::Wasapi,
    // Always. See `null`, and the note about the dispatcher never being empty.
    AudioBackendKind::Null,
];

/// Whether this build contains `kind` at all.
///
/// **The question the restart loop has to ask before waiting.** A backend that is
/// not compiled in will not start however many times it is tried, so retrying one
/// is a backoff that can only ever run out — where a backend whose daemon is down
/// is worth exactly that wait.
pub(crate) fn is_compiled(kind: AudioBackendKind) -> bool {
    COMPILED.contains(&kind)
}

/// What livemix would run with nothing configured.
///
/// Never `None`: the null backend is compiled everywhere, so there is always an
/// answer, and "this platform has no audio stack" is an ordinary choice rather
/// than a failure to start.
pub(crate) fn preferred() -> AudioBackendKind {
    match COMPILED.first() {
        Some(&kind) => kind,
        // Unreachable while `null` is unconditional, and written as a value
        // rather than a panic because there is nothing here worth dying over.
        None => AudioBackendKind::Null,
    }
}

/// Every backend livemix knows, and what this build can do with each.
///
/// Reports only the build-level answer — [`Availability::Available`] means the
/// backend is *present*, not that its daemon answered. Whether it actually starts
/// is known only by trying, which is what the audio thread does; the finer state
/// is written back over this once it has.
pub(crate) fn statuses() -> Vec<AudioBackendStatus> {
    AudioBackendKind::ALL
        .iter()
        .map(|&kind| AudioBackendStatus {
            kind,
            availability: if COMPILED.contains(&kind) {
                Availability::Available
            } else {
                Availability::Absent
            },
        })
        .collect()
}

/// Whichever backend was chosen, behind one type.
///
/// **Never empty**, because [`null`] is compiled on every target — which is what
/// lets `run` be an ordinary match rather than a fight with an uninhabited enum
/// on some target nobody has.
pub(crate) enum AudioBackend<'a> {
    Null(null::AudioBackend<'a>),
    #[cfg(target_os = "linux")]
    PipeWire(pipewire::AudioBackend<'a>),
    #[cfg(target_os = "windows")]
    Wasapi(windows::AudioBackend<'a>),
}

impl<'a> AudioBackend<'a> {
    /// Start `kind`, or the preferred backend where none was named.
    ///
    /// **A kind this build does not contain is refused rather than substituted.**
    /// Running something other than what was asked for is worse than not running:
    /// the setting stays as it is, the caller reports it, and the day the build
    /// or the machine can satisfy it, it is satisfied. See the note on
    /// [`api::Availability`].
    pub(crate) fn new(
        kind: Option<AudioBackendKind>,
        shutdown: &'a Wake,
        notify: &'a Wake,
        client: &'a SharedClient,
        icon: Option<String>,
    ) -> Result<Self> {
        let kind = kind.unwrap_or_else(preferred);

        if !COMPILED.contains(&kind) {
            anyhow::bail!(
                "this build has no {kind} audio backend; it has {}",
                COMPILED
                    .iter()
                    .map(|kind| kind.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }

        Ok(match kind {
            AudioBackendKind::Null => {
                Self::Null(null::AudioBackend::new(shutdown, notify, client, icon)?)
            }
            #[cfg(target_os = "linux")]
            AudioBackendKind::PipeWire => {
                Self::PipeWire(pipewire::AudioBackend::new(shutdown, notify, client, icon)?)
            }
            #[cfg(target_os = "windows")]
            AudioBackendKind::Wasapi => {
                Self::Wasapi(windows::AudioBackend::new(shutdown, notify, client, icon)?)
            }
            // Everything `COMPILED` does not contain was refused above, so this
            // is only the arms that this target does not build.
            // `allow` rather than `expect`: on a target that compiled every
            // backend this arm really would be unreachable, and on the targets
            // that exist it is not, so an expectation would be unfulfilled on
            // exactly the builds anybody has.
            #[allow(unreachable_patterns, reason = "one arm per target, not per kind")]
            kind => anyhow::bail!("this build has no {kind} audio backend"),
        })
    }

    /// Which one this is.
    pub(crate) fn kind(&self) -> AudioBackendKind {
        match self {
            Self::Null(..) => AudioBackendKind::Null,
            #[cfg(target_os = "linux")]
            Self::PipeWire(..) => AudioBackendKind::PipeWire,
            #[cfg(target_os = "windows")]
            Self::Wasapi(..) => AudioBackendKind::Wasapi,
        }
    }

    pub(crate) fn run(&mut self) -> Result<()> {
        match self {
            Self::Null(backend) => backend.run(),
            #[cfg(target_os = "linux")]
            Self::PipeWire(backend) => backend.run(),
            #[cfg(target_os = "windows")]
            Self::Wasapi(backend) => backend.run(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{COMPILED, preferred, statuses};
    use api::{AudioBackendKind, Availability};

    /// **There is always something to run.** The null backend is compiled on
    /// every target for exactly this reason, and a build where that stopped being
    /// true would have an `AudioBackend` with no variants.
    #[test]
    fn every_build_can_run_something() {
        assert!(COMPILED.contains(&AudioBackendKind::Null));
        assert!(!COMPILED.is_empty());
    }

    /// Silence is the last resort, never the preference. On a target with a real
    /// audio stack, an unconfigured livemix must not choose to be silent.
    #[test]
    fn a_real_backend_is_preferred_to_silence() {
        if COMPILED.len() > 1 {
            assert_ne!(preferred(), AudioBackendKind::Null);
        }

        // And whatever it is, it is one this build actually has.
        assert!(COMPILED.contains(&preferred()));
    }

    /// Every kind livemix knows is reported, including the ones this build has
    /// no code for — that is what makes the list mean the same thing on every
    /// machine, and what lets a settings page say "not in this build" rather than
    /// quietly omitting a row.
    #[test]
    fn the_report_covers_every_kind_there_is() {
        let statuses = statuses();

        assert_eq!(statuses.len(), AudioBackendKind::ALL.len());

        for status in &statuses {
            let compiled = COMPILED.contains(&status.kind);

            assert_eq!(
                status.availability == Availability::Available,
                compiled,
                "{} is reported as {:?} but compiled is {compiled}",
                status.kind,
                status.availability
            );
        }
    }
}
