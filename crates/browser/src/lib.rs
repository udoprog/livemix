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

/// Show `path` in whatever the desktop uses to browse files, without waiting for
/// it.
///
/// **Here rather than beside the caller for the reason [`open`] is**: the tray
/// menu and the settings page both offer to show livemix's log directory, and
/// two copies of "how a desktop is handed a folder" would be two ways for that
/// one answer to come out differently. It is also the same blocking-task rule —
/// a file manager is launched exactly as a browser is, and takes exactly as long
/// to come back.
///
/// A launcher rather than [`webbrowser`]: that one is written for URLs, and a
/// path turned into a `file:` URL is a second thing to get wrong on a platform
/// where the answer is one command.
pub fn reveal(path: &std::path::Path) {
    let path = path.to_owned();

    blocking::spawn("open-folder", move || {
        // `explorer` exits non-zero even when it did open the window, which is
        // documented behaviour and why the status is not read on any platform:
        // what is wanted is that the launcher was found, and that is the only
        // thing `spawn` can actually fail on.
        let command = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };

        match std::process::Command::new(command).arg(&path).spawn() {
            Ok(_) => tracing::debug!("Opened {}", path.display()),
            Err(error) => tracing::warn!("Failed to open {}: {error}", path.display()),
        }
    });
}
