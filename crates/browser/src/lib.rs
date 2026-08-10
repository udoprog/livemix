//! Sending a browser to livemix's web UI.
//!
//! One function, and it is here rather than in either of the two crates that
//! call it because both of them are answering the *same* request: "show me the
//! mixer". The tray icon asks it when it is clicked, and `instance` asks it when
//! another launch of livemix hands its activation over to the one already
//! running. Two copies of the rule below would be two ways for that one answer
//! to come out differently.
//!
//! What makes it a rule rather than a call is the blocking task. Opening a
//! browser shells out to whatever the desktop nominates as a launcher and waits
//! for it, which is far longer than a D-Bus method call may take to be
//! answered, and long enough that it must not be on the path of a tray
//! redrawing itself.
//! So it is spawned, and spawned *named*: nothing joins it, so a launcher that
//! never returns is a shutdown hanging on a task nobody is looking at, and the
//! name is what `blocking::shutdown` reports it by.

/// Open `url` in the user's browser, without waiting for it.
///
/// Fire and forget in both directions: the caller is not told when the browser
/// appeared, and a desktop with no launcher at all is a warning in the log
/// rather than a failure: there is nothing the caller could do about it, and
/// the mixer is running either way.
pub fn open(url: &str) {
    let url = url.to_owned();

    blocking::spawn("open-browser", move || match webbrowser::open(&url) {
        Ok(()) => tracing::debug!("Opened {url}"),
        Err(error) => tracing::warn!("Failed to open {url}: {error}"),
    });
}
