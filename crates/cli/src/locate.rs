//! Where the mixer is.

/// Where to look when nothing and nobody says otherwise.
pub(crate) const DEFAULT_URL: &str = "localhost:8140";

#[cfg(unix)]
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

#[cfg(not(unix))]
mod imp {
    /// No session bus to ask, so nothing to ask it. The default and `--url` are
    /// the whole of the answer here, which is the same shape the `realtime` and
    /// `systray` crates take for a platform with no backend.
    pub(crate) async fn discover() -> Option<String> {
        None
    }
}

pub(crate) use self::imp::discover;
