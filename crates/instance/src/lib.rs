//! One livemix per desktop session, and a way for anything to ask for it.
//!
//! Pressing the launcher, running the binary again, or hitting a bound key should
//! all end with the mixer that is already running showing itself. Not a second
//! mixer: one cannot have the audio graph's ports or the port the first bound, and
//! would disagree about every setting the moment either was touched.
//!
//! So a launch [`acquire`]s the session's name before anything else. Getting it
//! makes this process the mixer; finding it taken means asking the running one to
//! show itself and going away, which is [`Claim::Secondary`].
//!
//! Activation, not just exclusion: the name is the one the Desktop Entry
//! specification derives from the entry's file name, and what is served on it is
//! `org.freedesktop.Application`. With `DBusActivatable=true` and a service file
//! the bus starts livemix and calls `Activate`, so the not-running and
//! already-running cases are one gesture with one answer.
//!
//! Nothing here is required for livemix to run: a machine with no session bus
//! hands back [`Claim::Primary`] and the mixer carries on with nothing claimed.
//!
//! [`platform`] holds one backend per target; what being asked to show yourself
//! means is decided here, so a new platform is a new module there.
//!
//! # Example
//!
//! ```no_run
//! # async fn example() -> anyhow::Result<()> {
//! // Before the port is bound: losing the race must not cost a port, and the
//! // instance that wins is the one that should have it.
//! let claim = match instance::acquire("se.tedro.Livemix").await {
//!     instance::Claim::Primary(claim) => claim,
//!     // The mixer already running has been asked to open its UI.
//!     instance::Claim::Secondary => return Ok(()),
//! };
//!
//! let url = String::from("http://localhost:8140");
//!
//! // Where to send whoever asks, known only once the port is bound.
//! claim.spawn(&url);
//! # Ok(())
//! # }
//! ```

mod platform;

/// What came of asking to be the session's livemix.
// One of these is built, matched on and dropped once per launch, so the
// indirection the lint asks for would be an allocation to make a value that
// exists for a few microseconds smaller. What is large is a whole D-Bus
// connection, which is the thing being claimed.
#[allow(clippy::large_enum_variant)]
pub enum Claim {
    Primary(Primary),
    Secondary,
}

/// A claim on being the session's livemix, held until this process ends.
pub struct Primary {
    imp: platform::Primary,
}

impl Primary {
    /// Start answering activation requests, sending whoever asks to `url`.
    pub fn spawn(self, url: impl Into<String>) {
        let url = url.into();

        tokio::spawn(async move {
            match platform::serve(self.imp, url).await {
                Ok(()) => tracing::debug!("Activation service shut down"),
                Err(error) => tracing::warn!("Activation service unavailable: {error}"),
            }
        });
    }
}

/// Ask to be the only livemix in this desktop session.
pub async fn acquire(id: &str) -> Claim {
    match platform::acquire(id).await {
        Some(imp) => Claim::Primary(Primary { imp }),
        None => Claim::Secondary,
    }
}

/// What came of asking the session bus to notice a service file.
pub enum Reload {
    Done,
    NoBus,
    Refused(String),
}

/// Ask the session bus to re-read its service directories.
pub async fn reload_services() -> Reload {
    platform::reload_services().await
}

/// What being activated means, decided here rather than once per backend.
pub(crate) fn activated(url: &str) {
    tracing::debug!("Activated, opening {url}");
    browser::open(url);
}
