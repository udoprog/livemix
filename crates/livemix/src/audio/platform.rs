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
//! `new` is allowed to talk to the audio stack and is expected to: it runs before
//! the thread has been given its scheduling policy. What it must not do is fail
//! for a reason that will pass — a stack that is not up yet is something `run`
//! reconnects to.
//!
//! `run` returns only when [`Wake::take`] on `shutdown` says so, or when it cannot
//! go on. In between it waits however its stack wants, drives
//! [`Processor::process`] once per cycle through a [`Transport`] of its own, and
//! answers `notify` by draining [`SharedClient::next`]. Both doorbells have to be
//! inside that wait rather than beside it, which is what [`crate::wake`] exists
//! for: a backend that only checks them when the graph knocks is a desk that
//! ignores its own faders while nothing is playing.
//!
//! `icon` is the theme name a device publishes, resolved by the caller because it
//! is a question for the file system and this is the thread that must not ask one.
//!
//! Not a backend's to decide: what a cycle does, what a fader means, what the
//! plugins are, where a track records to.
//!
//! ## Where the seam is
//!
//! Draining `SharedClient::next` into the mixer is not a question about an audio
//! stack. It lived inside the PipeWire backend until a second one was real,
//! deliberately — the shape of that seam is guessable from one implementation and
//! knowable from two. It is [`crate::audio::control::Reconcile`]: a backend keeps
//! the loop, offers each event to the pass, answers the handful that are its own,
//! and closes with the tail the pass provides. The seam is the transport index,
//! and everything downstream of it is shared.
//!
//! [`Processor::process`]: crate::mixer::Processor::process
//! [`SharedClient::next`]: crate::SharedClient::next
//! [`Transport`]: crate::mixer::Transport
//! [`Wake::take`]: crate::Wake::take

mod null;

#[cfg(unix)]
#[path = "platform/pipewire/mod.rs"]
mod pipewire;

#[cfg(windows)]
#[path = "platform/windows/mod.rs"]
mod windows;

use std::sync::Arc;

use anyhow::Result;
use api::{AudioBackendKind, AudioBackendStatus, Availability};

use crate::{SharedClient, Wake};

/// Which backends this build contains at all.
pub(crate) const COMPILED: &[AudioBackendKind] = &[
    #[cfg(unix)]
    AudioBackendKind::PipeWire,
    #[cfg(windows)]
    AudioBackendKind::Wasapi,
    // Always. See `null`, and the note about the dispatcher never being empty.
    AudioBackendKind::Null,
];

/// Whether this build contains `kind` at all.
pub(crate) fn is_compiled(kind: AudioBackendKind) -> bool {
    COMPILED.contains(&kind)
}

/// What livemix would run with nothing configured.
pub(crate) fn preferred() -> AudioBackendKind {
    match COMPILED.first() {
        Some(&kind) => kind,
        // Unreachable while `null` is unconditional, and written as a value
        // rather than a panic because there is nothing here worth dying over.
        None => AudioBackendKind::Null,
    }
}

/// Every backend livemix knows, and what this build can do with each.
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
pub(crate) enum AudioBackend<'a> {
    Null(null::AudioBackend<'a>),
    #[cfg(unix)]
    PipeWire(pipewire::AudioBackend<'a>),
    #[cfg(windows)]
    Wasapi(windows::AudioBackend<'a>),
}

impl<'a> AudioBackend<'a> {
    /// Start `kind`, or the preferred backend where none was named.
    pub(crate) fn new(
        kind: Option<AudioBackendKind>,
        shutdown: &'a Wake,
        notify: &'a Wake,
        client: &'a SharedClient,
        engine: Arc<crate::network::Engine>,
        icon: Option<String>,
    ) -> Result<Self> {
        let kind = kind.unwrap_or_else(preferred);

        // Dropped where this build has no backend that wires anything. Named
        // rather than `_engine`, so the day a second backend grows a graph the
        // compiler is the one that says so.
        #[cfg(not(unix))]
        drop(engine);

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
            #[cfg(unix)]
            AudioBackendKind::PipeWire => Self::PipeWire(pipewire::AudioBackend::new(
                shutdown, notify, client, engine, icon,
            )?),
            #[cfg(windows)]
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

    pub(crate) fn run(&mut self) -> Result<()> {
        match self {
            Self::Null(backend) => backend.run(),
            #[cfg(unix)]
            Self::PipeWire(backend) => backend.run(),
            #[cfg(windows)]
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
