//! Following livemix to a new address after it has been restarted onto one.
//!
//! The only place in the frontend that deliberately navigates. Everything else
//! livemix does happens inside one page — there is no router, and a window is
//! not an address — but moving the server means the page is no longer talking to
//! anything, and the one useful thing left is to go where it went.
//!
//! Waiting is the whole of the difficulty. A restart is an `exec`, so there is a
//! second or two with nothing listening anywhere, and navigating into that gap
//! puts the browser's own connection-refused page in front of somebody who did
//! nothing wrong. So the new address is *probed* until it answers and only then
//! opened.
//!
//! The probe is a websocket to `/ws` rather than a fetch, because a fetch to
//! another port is a cross-origin request and livemix answers it with whatever
//! CORS says rather than with the truth about whether it is up. A websocket is
//! not subject to that, and `/ws` is the one route livemix is certain to serve —
//! a build without `bundle` serves nothing else at all.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::WebSocket;

/// How long between attempts. Short enough not to be noticed on top of the
/// restart itself, long enough not to be a busy loop against a port nothing has
/// bound yet.
const RETRY_MS: i32 = 250;

/// How many attempts before it is somebody's problem rather than ours.
///
/// Ten seconds. A restart that has not finished by then has not failed to bind —
/// it has failed to start, and going somewhere that will never answer is worse
/// than staying here with the link on screen and saying so.
const MAX_TRIES: u32 = 40;

/// How long to wait before the first attempt.
///
/// Longer than the retries, and for a reason they do not have: the restart has
/// only just been *asked for*, so the old server may still be listening — and if
/// the move is from a wildcard to one of this machine's own addresses, it is
/// listening at the address being probed. Answering that one would send the page
/// somewhere that is about to go down, which is exactly what this is meant to
/// avoid. The shutdown ahead of the `exec` takes longer than this.
const START_MS: i32 = 750;

/// Wait for livemix to answer at `origin`, then go there.
///
/// `origin` is a whole origin — `http://host:port` — because that is what the
/// page has to be sent to, and the probe's address is derived from it here so
/// the two cannot be pointed at different servers.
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
///
/// What a wildcard address resolves to: `0.0.0.0` is not somewhere a browser can
/// be sent, and a server listening on every interface is still listening on the
/// one this page arrived over.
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
