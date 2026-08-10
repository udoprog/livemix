//! One livemix per desktop session, and a way for anything to ask for it.
//!
//! Pressing the launcher, running the binary again, or hitting whatever key the
//! desktop has been told to bind should all end the same way: the mixer that is
//! already running shows itself. Not a second mixer — a second one cannot have
//! the audio graph's ports, cannot have the port the first one bound, and would
//! disagree with it about every setting the moment either was touched.
//!
//! So a launch [`acquire`]s the session's name for livemix before it does
//! anything else. Getting it makes this process the mixer; finding it taken
//! means one is already running, and the only useful thing left to do is ask it
//! to show itself and go away — which is what [`Claim::Secondary`] says.
//!
//! # Activation, not just exclusion
//!
//! The name is the one the Desktop Entry specification derives from the desktop
//! entry's own file name, and what is served on it is
//! `org.freedesktop.Application`. That is deliberately not livemix's own
//! protocol: a desktop entry marked `DBusActivatable=true` and a matching D-Bus
//! service file mean the *bus* starts livemix when somebody asks for it and then
//! calls `Activate`, so the not-running case and the already-running case are
//! one gesture with one answer on GNOME, on KDE, and on anything else honouring
//! the specification. livemix does not have to be running for a shortcut to work,
//! and does not have to be started twice for one to be honoured.
//!
//! Nothing here is required for livemix to run. A machine with no session bus,
//! or a platform with no backend, hands back [`Claim::Primary`] and the mixer
//! carries on with nothing claimed: a mixer that refused to start because it
//! could not talk to a bus would be a worse mixer.
//!
//! # Structure
//!
//! [`platform`] holds one backend per target and documents what a backend owes
//! the rest of the crate. What being asked to show yourself *means* — opening
//! the web UI — is decided here, so a new platform is a new module there and no
//! change anywhere else.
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
///
/// Two answers rather than a bool, because they are not two shades of the same
/// outcome: one is a mixer about to start, the other is a process whose entire
/// job is already done.
// One of these is built, matched on and dropped once per launch, so the
// indirection the lint asks for would be an allocation to make a value that
// exists for a few microseconds smaller. What is large is a whole D-Bus
// connection, which is the thing being claimed.
#[allow(clippy::large_enum_variant)]
pub enum Claim {
    /// This process is the mixer.
    ///
    /// Either because it claimed the name, or because there was nothing here to
    /// claim it with — a machine with no session bus has no second instance to
    /// be told apart from, so the honest answer is the one that lets the mixer
    /// run.
    Primary(Primary),
    /// Another instance answered and has been asked to show itself.
    ///
    /// Nothing else is left to do: this process should exit, and exit
    /// *successfully*, since what was asked for has happened.
    Secondary,
}

/// A claim on being the session's livemix, held until this process ends.
///
/// It is handed back before the mixer has a URL to send anyone to, which is the
/// point: the claim is made first so that two launches racing each other cannot
/// both go on to bind a port, and [`Primary::spawn`] is what closes the gap once
/// there is an answer to give.
pub struct Primary {
    imp: platform::Primary,
}

impl Primary {
    /// Start answering activation requests, sending whoever asks to `url`.
    ///
    /// Anything arriving between the claim and this call waits in the bus's own
    /// buffers rather than being lost, so the gap costs a moment of latency and
    /// nothing else. Nothing is returned: the claim is held for as long as the
    /// process runs, and the way to give it up is to exit.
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
///
/// `id` is the application's reverse-DNS identifier — the desktop entry's file
/// name without `.desktop`, which is what the Desktop Entry specification says a
/// D-Bus activated application is called. Everything derived from it, including
/// the object path, is the backend's to work out, so the one name is the only
/// thing that has to agree with what was installed.
///
/// Call this before binding anything. A launch that turns out to be a second
/// instance must not have taken a port, a lock or a database handle on its way
/// to finding out.
pub async fn acquire(id: &str) -> Claim {
    match platform::acquire(id).await {
        Some(imp) => Claim::Primary(Primary { imp }),
        None => Claim::Secondary,
    }
}

/// What came of asking the session bus to notice a service file.
///
/// Three answers rather than a success flag, for the reason installing the GNOME
/// extension has three: "there is no bus here" and "the bus refused" want
/// opposite things said about them, and one of those things is nothing at all.
pub enum Reload {
    /// The bus re-read its service directories, so what was just installed is
    /// activatable now.
    Done,
    /// There is no session bus to tell. An install over SSH, or in a container:
    /// there is nothing to say, and nothing went wrong.
    NoBus,
    /// There is a bus and it would not reload, so the service file is on disk
    /// and will be found at the next login.
    Refused(String),
}

/// Ask the session bus to re-read its service directories.
///
/// A service file that has just been written is not activatable until the bus
/// has seen it, and the bus does not necessarily notice on its own: it watches
/// the directories it *found* when it started, and `~/.local/share/dbus-1/services`
/// is one that a first install creates. There is no watch on a directory that
/// did not exist, so without this livemix is installed, correct, and refused by
/// the desktop until the next login.
///
/// Cheap and safe to call whether or not anything changed — it re-reads
/// configuration and nothing else — so it is called by both `--install` and
/// `--uninstall`, the second so the bus stops offering to start a binary that
/// has been taken away.
pub async fn reload_services() -> Reload {
    platform::reload_services().await
}

/// What being activated means, decided here rather than once per backend.
///
/// livemix has no window of its own to raise: the whole of it is served over
/// HTTP, so the only thing "show yourself" can mean is putting a browser in
/// front of it. A backend that opened something else would be a desktop where
/// pressing the same shortcut did a different thing.
pub(crate) fn activated(url: &str) {
    tracing::debug!("Activated, opening {url}");
    browser::open(url);
}
