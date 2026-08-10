//! The D-Bus backend, which is what "one instance" means on a Linux desktop.
//!
//! The session bus already arbitrates exactly this: a well-known name has one
//! owner, and asking for one that is taken fails immediately rather than
//! queueing. So the claim is a name request, and the loser of the race is told
//! by the bus itself — no lock file, no pid to check for staleness, and nothing
//! left behind by a mixer that was killed rather than asked to stop.
//!
//! The name and the interface are both the Desktop Entry specification's, which
//! is what makes this activation rather than merely exclusion. `--install`
//! writes a desktop entry called `se.tedro.Livemix.desktop` with
//! `DBusActivatable=true` and a D-Bus service file naming the same binary, so a
//! launcher, a shortcut or `gapplication launch se.tedro.Livemix` all reach
//! livemix whether or not it is running: the bus starts it if it has to, waits
//! for the name to appear, and then calls `Activate`. GNOME and KDE both honour
//! that, as does anything else built on GIO or KService.
//!
//! Which is why the name is claimed as early as it possibly can be — before the
//! port, before the database. The bus is *waiting* for it to appear in order to
//! call the method that opens the UI, and everything done before claiming it is
//! time the desktop spends looking like nothing happened.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result as AnyResult;
use tokio_dbus::org_freedesktop_dbus::{self, NameFlag};
use tokio_dbus::{ObjectPath, ObjectPathBuf};
use tokio_dbus_runtime::{Arguments, Connection, Incoming, Result, Value};

use crate::Reload;

include!(concat!(env!("OUT_DIR"), "/instance.rs"));

use self::application::ApplicationServer;

/// How long the copy already running gets to accept the handover.
///
/// Shorter than [`Connection::DEFAULT_TIMEOUT`], which is the 25 seconds every
/// D-Bus implementation waits: this is a call that does nothing but spawn a
/// task, and it is on the path of a command somebody typed. Waiting the better
/// part of a minute at a prompt to be told that the mixer already running is
/// wedged is worse than being told sooner.
const ACTIVATE_TIMEOUT: Duration = Duration::from_secs(5);

/// A claim which has been made, and the connection holding it.
pub(crate) struct Primary {
    /// The connection the name was claimed on, or `None` where there was no bus
    /// to claim it on. Held rather than dropped because dropping it is what
    /// gives the name back, which is also why nothing else in this crate keeps
    /// a copy: the claim ends exactly when the process does.
    conn: Option<Connection>,
    path: ObjectPathBuf,
}

pub(crate) async fn acquire(id: &str) -> Option<Primary> {
    let Some(path) = object_path(id) else {
        // The identifier is not one an object path can be derived from, so
        // nothing installed under it could have been activated either. Said out
        // loud, because it is a mistake in the caller rather than a fact about
        // the machine.
        tracing::warn!("{id} is not a name an object path can be derived from");
        return Some(Primary {
            conn: None,
            path: ObjectPath::ROOT.to_owned(),
        });
    };

    let mut conn = match Connection::session_bus().await {
        Ok(conn) => conn,
        // A headless machine, a container, a cron job: no session bus means
        // nothing to be the second instance *of*, so this one is the mixer.
        Err(error) => {
            tracing::debug!("No session bus, so nothing to claim ({error})");
            return Some(Primary { conn: None, path });
        }
    };

    // Applies to every call below, which is what makes it worth setting here
    // rather than around the one call that matters: acquiring a name is a call
    // to the bus as well, and a launch stuck on *that* is no better than one
    // stuck on the handover.
    conn.set_default_timeout(Some(ACTIVATE_TIMEOUT));

    // `DO_NOT_QUEUE` is the whole mechanism: without it a second livemix would
    // sit in the queue and silently become the mixer the moment the first one
    // exited, which is a process that has been doing nothing for an hour
    // suddenly taking over the audio.
    match conn.acquire_name(id, NameFlag::DO_NOT_QUEUE).await {
        Ok(()) => {
            tracing::debug!("Holding {id} as {}", conn.unique_name());
            return Some(Primary {
                conn: Some(conn),
                path,
            });
        }
        Err(error) => tracing::debug!("{id} is already owned ({error})"),
    }

    match activate(&mut conn, id, &path).await {
        Ok(()) => {
            tracing::info!("livemix is already running, asked it to open its UI");
            return None;
        }
        // The owner is there and is not reading its socket. Asking for the name
        // again would only be asking the same wedged process to give it up, so
        // this stops here — see the refusal at the bottom for why starting
        // anyway is the wrong answer.
        Err(error) if error.is_timeout() => {
            tracing::error!(
                "livemix is already running as {id} but did not answer within                  {ACTIVATE_TIMEOUT:?}, so this one is stopping rather than starting beside                  it ({error})"
            );
            return None;
        }
        Err(error) => tracing::debug!("{id} did not accept the handover ({error})"),
    }

    // Almost always a restart: this process is the replacement, and the copy it
    // replaced closed its connection moments ago but the bus has not finished
    // reaping the name. That is why the timeout above is handled separately —
    // a name whose owner has *gone* is one worth asking for again, and a name
    // whose owner is merely silent is not.
    match conn.acquire_name(id, NameFlag::DO_NOT_QUEUE).await {
        Ok(()) => {
            tracing::debug!("Holding {id} as {}", conn.unique_name());
            Some(Primary {
                conn: Some(conn),
                path,
            })
        }
        // Somebody has the name and will not answer. Starting anyway is the
        // tempting thing and the wrong one: the port livemix binds is chosen by
        // the operating system unless it was configured, so a second mixer does
        // not collide with the first — it quietly runs beside it, on an address
        // nothing knows, mixing the same graph.
        Err(error) => {
            tracing::error!(
                "livemix is already running as {id} but is not answering, so this one is \
                 stopping rather than starting beside it ({error})"
            );
            None
        }
    }
}

pub(crate) async fn serve(primary: Primary, url: String) -> AnyResult<()> {
    let Some(mut conn) = primary.conn else {
        return Ok(());
    };

    let mut app = App {
        path: primary.path,
        url,
    };

    loop {
        let Incoming::Call(call) = conn.next().await? else {
            continue;
        };

        let handled = if call.path() == &*app.path {
            application::dispatch(&mut app, &mut conn, &call).await?
        } else {
            false
        };

        if !handled {
            // Told rather than left waiting for a reply that never comes. A
            // launcher that has activated us is holding a call open until one
            // arrives.
            conn.reply_unknown_method(&call)?;
        }
    }
}

pub(crate) async fn reload_services() -> Reload {
    let mut conn = match Connection::session_bus().await {
        Ok(conn) => conn,
        Err(error) => {
            tracing::debug!("No session bus to tell about the service file ({error})");
            return Reload::NoBus;
        }
    };

    // `ReloadConfig` re-reads the bus configuration, which is what re-scans the
    // service directories with it. It is the same call `systemctl --user reload
    // dbus` makes, it disturbs nothing already connected, and it is answered by
    // dbus-daemon and dbus-broker alike.
    let result = conn
        .call(
            org_freedesktop_dbus::DESTINATION,
            org_freedesktop_dbus::PATH,
            org_freedesktop_dbus::INTERFACE,
            "ReloadConfig",
            &Arguments::empty(),
        )
        .await;

    match result {
        Ok(_) => Reload::Done,
        Err(error) => Reload::Refused(error.to_string()),
    }
}

/// Hand the launch over to whoever holds the name.
///
/// The deadline is the connection's, set once in [`acquire`], so a wedged owner
/// comes back here as an error [`Error::is_timeout`] answers for rather than as
/// a call that never returns.
///
/// [`Error::is_timeout`]: tokio_dbus_runtime::Error::is_timeout
async fn activate(conn: &mut Connection, id: &str, path: &ObjectPath) -> Result<()> {
    let app = application::Application::new(id, path);

    // Empty platform data. What a launcher puts in it is how a desktop hands a
    // window an activation token, and livemix has no window to raise — the
    // browser it opens is somebody else's, with its own idea of what should come
    // to the front.
    let data = HashMap::new();

    app.activate(conn, &data).await
}

/// The object path an application identifier is served at, as the Desktop Entry
/// specification derives it: the name with each `.` turned into a `/`, each `-`
/// into a `_`, and a `/` in front.
///
/// Derived rather than configured, so the path and the name cannot come to
/// disagree — a launcher works the same thing out from the desktop entry's file
/// name, and it is not something either end gets to have an opinion about.
fn object_path(id: &str) -> Option<ObjectPathBuf> {
    // Refused separately, because the derivation would otherwise answer the
    // *root* path for it — a valid path, served by convention by the bus itself,
    // and the one wrong answer that would not look like an error.
    if id.is_empty() {
        return None;
    }

    let mut path = String::with_capacity(id.len() + 1);
    path.push('/');

    for c in id.chars() {
        match c {
            '.' => path.push('/'),
            '-' => path.push('_'),
            c => path.push(c),
        }
    }

    ObjectPathBuf::try_from(path).ok()
}

/// What is published on the name: the URL, and the one thing anybody does with
/// it.
struct App {
    path: ObjectPathBuf,
    url: String,
}

impl ApplicationServer for App {
    async fn activate(&mut self, _platform_data: HashMap<String, Value>) -> Result<()> {
        crate::activated(&self.url);
        Ok(())
    }

    /// livemix has no notion of a document, so the URIs are dropped and the
    /// launch is treated as a plain activation.
    ///
    /// Answering an error instead would be more literal and less useful: the
    /// caller asked to see livemix and named some files while doing so, and a
    /// mixer that refuses to appear because of the second half of that has
    /// answered neither question. Nothing routes here today — the desktop entry
    /// carries no `%u` — so this is what happens when something calls it anyway.
    async fn open(
        &mut self,
        uris: Vec<String>,
        _platform_data: HashMap<String, Value>,
    ) -> Result<()> {
        if !uris.is_empty() {
            tracing::debug!("Ignoring {} URI(s) livemix has no use for", uris.len());
        }

        crate::activated(&self.url);
        Ok(())
    }

    /// livemix's desktop entry declares no actions, so there is no name this can
    /// be called with that means anything. Reported and answered successfully:
    /// the specification has no error for "no such action", and a launcher that
    /// invented an action is not something to fail a launch over.
    async fn activate_action(
        &mut self,
        action_name: String,
        _parameter: Vec<Value>,
        _platform_data: HashMap<String, Value>,
    ) -> Result<()> {
        tracing::debug!("Ignoring unknown desktop action {action_name}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::object_path;

    fn path_of(id: &str) -> Option<String> {
        object_path(id).as_deref().map(|path| path.to_string())
    }

    /// The rule a launcher applies to the desktop entry's file name in order to
    /// know where to call. Getting it wrong is an activation that starts livemix
    /// and then cannot find it.
    #[test]
    fn a_path_is_derived_from_the_name_the_way_the_desktop_derives_it() {
        assert_eq!(
            path_of("se.tedro.Livemix"),
            Some(String::from("/se/tedro/Livemix"))
        );

        // A hyphen is legal in a bus name and not in an object path, which is
        // exactly why the specification says what to replace it with rather
        // than leaving each end to guess.
        assert_eq!(
            path_of("org.example.some-app"),
            Some(String::from("/org/example/some_app"))
        );
    }

    /// Nothing installs livemix under one of these; they are here because the
    /// answer has to be "no path" rather than a panic from deep inside the bus
    /// bindings.
    #[test]
    fn a_name_no_path_can_be_derived_from_is_refused() {
        for id in ["", ".", "se.tedro.", "se..tedro", "se.tedro.Live mix"] {
            assert!(object_path(id).is_none(), "{id}");
        }
    }
}
