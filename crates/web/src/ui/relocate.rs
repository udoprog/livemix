//! Following livemix to a new address after it has been restarted onto one.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::WebSocket;

/// How long between attempts. Short enough not to be noticed on top of the
/// restart itself, long enough not to be a busy loop against a port nothing has
/// bound yet.
const RETRY_MS: i32 = 250;

/// How many attempts before it is somebody's problem rather than ours.
const MAX_TRIES: u32 = 40;

/// How long to wait before the first attempt.
const START_MS: i32 = 750;

/// Wait for livemix to answer at `origin`, then go there.
pub(crate) fn follow(origin: String) {
    schedule(origin, 0, START_MS);
}

fn attempt(origin: String, tries: u32) {
    if tries >= MAX_TRIES {
        tracing::warn!("{origin} did not come back, staying put");
        return;
    }

    let Some(socket) = probe(&origin) else {
        schedule(origin, tries + 1, RETRY_MS);
        return;
    };

    let arrived = origin.clone();

    // Answered, so there is something to go to. The socket is left to be
    // collected with the page: closing it politely is work on behalf of a
    // document that is on its way out.
    let onopen = Closure::<dyn FnMut()>::new(move || {
        if let Some(window) = web_sys::window()
            && let Err(error) = window.location().assign(&arrived)
        {
            tracing::error!("Could not follow livemix to {arrived}: {error:?}");
        }
    });

    socket.set_onopen(Some(onopen.as_ref().unchecked_ref()));
    onopen.forget();

    // Refused, which is the ordinary state of a port between the old process
    // letting go of it and the new one taking it. Only `onerror` is watched:
    // a failed connection raises it and then closes, so watching both would
    // schedule two attempts for one failure.
    let onerror = Closure::<dyn FnMut()>::new(move || {
        schedule(origin.clone(), tries + 1, RETRY_MS);
    });

    socket.set_onerror(Some(onerror.as_ref().unchecked_ref()));
    onerror.forget();
}

/// A socket at the address livemix serves its own clients on.
fn probe(origin: &str) -> Option<WebSocket> {
    // The scheme has to move with it: a `wss` page cannot open a `ws` socket,
    // and this is derived from the origin rather than assumed for that reason.
    let ws = match origin.strip_prefix("https://") {
        Some(rest) => format!("wss://{rest}/ws"),
        None => format!("ws://{}/ws", origin.strip_prefix("http://")?),
    };

    WebSocket::new(&ws).ok()
}

fn schedule(origin: String, tries: u32, delay: i32) {
    let Some(window) = web_sys::window() else {
        return;
    };

    let again = Closure::<dyn FnMut()>::new(move || attempt(origin.clone(), tries));

    if window
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            again.as_ref().unchecked_ref(),
            delay,
        )
        .is_err()
    {
        tracing::warn!("Could not schedule another attempt");
    }

    again.forget();
}

/// The host this page reached livemix through.
pub(crate) fn current_host() -> Option<String> {
    web_sys::window()?.location().hostname().ok()
}

/// The scheme this page is being served over, as an origin's prefix.
pub(crate) fn current_scheme() -> String {
    match web_sys::window().and_then(|w| w.location().protocol().ok()) {
        Some(protocol) if protocol == "https:" => String::from("https://"),
        _ => String::from("http://"),
    }
}
