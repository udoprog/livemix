//! Which session this browser is looking through.

use api::SessionId;

/// localStorage key under which the chosen session is remembered.
const STORAGE_KEY: &str = "session";

/// The session to ask for on connect: a previous choice if there is one,
/// otherwise the default.
pub(crate) fn load() -> SessionId {
    let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return SessionId::DEFAULT;
    };

    let Ok(Some(id)) = storage.get_item(STORAGE_KEY) else {
        return SessionId::DEFAULT;
    };

    id.parse().unwrap_or(SessionId::DEFAULT)
}

/// Remember this choice so it survives a reload.
pub(crate) fn store(session_id: SessionId) {
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = storage.set_item(STORAGE_KEY, &session_id.to_string());
    }
}
