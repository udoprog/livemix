//! Where the mixer is.
//!
//! livemix's default launch is `--bind localhost:0`, a port the operating system
//! picks, so there is nothing to assume and nothing on a disk that knows. What
//! *does* know is the running process, and it already says so: the tray
//! publishes the URL its Open entry goes to (`se.tedro.Livemix.Tray`, `Url`), so
//! that is what is asked.
//!
//! Three answers in order, and each is a different kind of statement:
//!
//! - `--url`, or `LIVEMIX_URL` in the environment, is somebody saying where. It
//!   wins over everything, including a livemix that is running: reaching a
//!   second mixer, or one on another machine, is exactly what it is for.
//! - The tray, which is where a livemix that is running says where it is.
//! - [`DEFAULT_URL`], which is a guess and is treated as one: it is the port the
//!   settings window suggests and the one a development server is started on,
//!   so it is the address most likely to be right when nothing else answers.
//!
//! Deliberately **not** the configuration database. It holds the address that
//! was *stored*, which is only where livemix is if a fixed port was stored at
//! all — and opening it means a connection pool and a schema migration to read
//! one row that is usually not there.

/// Where to look when nothing and nobody says otherwise.
///
/// The port the settings window offers when a fixed one is asked for, which is
/// the same port `trunk serve` proxies to: one number, so a livemix started to
/// be reachable and a tool looking for one agree without being told.
pub(crate) const DEFAULT_URL: &str = "localhost:8140";

#[cfg(target_os = "linux")]
mod imp {
    use anyhow::Result;
    use tokio_dbus::ObjectPath;
    use tokio_dbus_runtime::Connection;

    include!(concat!(env!("OUT_DIR"), "/tray.rs"));

    use self::tray::Tray;

    /// The name the tray takes, and the object it serves it on. Both are
    /// `crates/systray`'s; see there for why this is a name below the
    /// application's own.
    const TRAY_NAME: &str = "se.tedro.Livemix.Tray";
    const TRAY_PATH: &ObjectPath = ObjectPath::new_const(b"/se/tedro/Livemix/Tray");

    /// Ask the tray where livemix is.
    ///
    /// Every way of not getting an answer is one answer here — no session bus,
    /// no tray (`--no-systray`), no livemix running — because they are the same
    /// thing to a caller: nobody said, so fall back. The reason is logged rather
    /// than raised, since a tool that refused to run because a bus was missing
    /// would be refusing over something it has a default for.
    pub(crate) async fn discover() -> Option<String> {
        match ask().await {
            Ok(url) => Some(url),
            Err(error) => {
                tracing::debug!("The tray did not say where livemix is: {error}");
                None
            }
        }
    }

    async fn ask() -> Result<String> {
        let mut conn = Connection::session_bus().await?;
        let tray = Tray::new(TRAY_NAME, TRAY_PATH);
        Ok(tray.url(&mut conn).await?)
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    /// No session bus to ask, so nothing to ask it. The default and `--url` are
    /// the whole of the answer here, which is the same shape the `realtime` and
    /// `systray` crates take for a platform with no backend.
    pub(crate) async fn discover() -> Option<String> {
        None
    }
}

pub(crate) use self::imp::discover;
