//! The D-Bus backend, which is what "one instance" means on a Linux desktop.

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
const ACTIVATE_TIMEOUT: Duration = Duration::from_secs(5);

/// A claim which has been made, and the connection holding it.
pub(crate) struct Primary {
    conn: Option<Connection>,
    path: ObjectPathBuf,
}

pub(crate) async fn acquire(id: &str) -> Option<Primary> {
    let Some(path) = object_path(id) else {
        tracing::warn!("{id} is not a name an object path can be derived from");
        return Some(Primary {
            conn: None,
            path: ObjectPath::ROOT.to_owned(),
        });
    };

    let mut conn = match Connection::session_bus().await {
        Ok(conn) => conn,
        Err(error) => {
            tracing::debug!("No session bus, so nothing to claim ({error})");
            return Some(Primary { conn: None, path });
        }
    };

    conn.set_default_timeout(Some(ACTIVATE_TIMEOUT));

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
        Err(error) if error.is_timeout() => {
            tracing::error!(
                "livemix is already running as {id} but did not answer within                  {ACTIVATE_TIMEOUT:?}, so this one is stopping rather than starting beside                  it ({error})"
            );
            return None;
        }
        Err(error) => tracing::debug!("{id} did not accept the handover ({error})"),
    }

    match conn.acquire_name(id, NameFlag::DO_NOT_QUEUE).await {
        Ok(()) => {
            tracing::debug!("Holding {id} as {}", conn.unique_name());
            Some(Primary {
                conn: Some(conn),
                path,
            })
        }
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
async fn activate(conn: &mut Connection, id: &str, path: &ObjectPath) -> Result<()> {
    let app = application::Application::new(id, path);

    let data = HashMap::new();

    app.activate(conn, &data).await
}

/// The object path an application identifier is served at, as the Desktop Entry
/// specification derives it: the name with each `.` turned into a `/`, each `-`
/// into a `_`, and a `/` in front.
fn object_path(id: &str) -> Option<ObjectPathBuf> {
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
