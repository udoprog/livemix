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
//! A backend that names its owner to the stack in more detail takes the whole
//! [`Identity`], resolved there for the same reason.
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
mod null_control;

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

/// Who livemix is, as an audio stack is told it: the icon a device names and
/// the process, user and host that own it. Resolved off the audio thread.
#[derive(Debug, Clone, Default)]
#[cfg_attr(
    not(unix),
    allow(dead_code, reason = "only PipeWire names its process")
)]
pub(crate) struct Identity {
    pub(crate) icon: Option<String>,
    pub(crate) binary: Option<String>,
    pub(crate) user: Option<String>,
    pub(crate) host: Option<String>,
}

impl Identity {
    /// Ask the file system and the user database. Not for the audio thread.
    pub(crate) fn resolve() -> Self {
        let binary = std::env::current_exe().ok().and_then(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
        });

        Self {
            icon: crate::install::installed_icon(),
            binary,
            user: system::identity::user_name(),
            host: system::identity::host_name(),
        }
    }
}

/// Whichever backend was chosen, behind one type.
#[allow(clippy::large_enum_variant)] // one value per process, built once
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
        identity: Identity,
        unlinked: bool,
    ) -> Result<Self> {
        let kind = kind.unwrap_or_else(preferred);

        #[cfg(not(unix))]
        let _ = unlinked;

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
            AudioBackendKind::Null => Self::Null(null::AudioBackend::new(
                shutdown,
                notify,
                client,
                identity.icon,
            )?),
            #[cfg(unix)]
            AudioBackendKind::PipeWire => Self::PipeWire(pipewire::AudioBackend::new(
                shutdown, notify, client, engine, identity, unlinked,
            )?),
            #[cfg(windows)]
            AudioBackendKind::Wasapi => Self::Wasapi(windows::AudioBackend::new(
                shutdown,
                notify,
                client,
                identity.icon,
            )?),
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
