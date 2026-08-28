//! Sending a browser to livemix's web UI.

/// Open `url` in the user's browser, without waiting for it.
pub fn open(url: &str) {
    let url = url.to_owned();

    blocking::spawn("open-browser", move || {
        launch(url.as_ref(), || url.clone());
    });
}

/// Show `path` in whatever the desktop uses to browse files, without waiting for
/// it.
pub fn reveal(path: &std::path::Path) {
    let path = path.to_owned();

    blocking::spawn("open-folder", move || {
        launch(path.as_os_str(), || path.display().to_string());
    });
}

/// Hand one thing to whatever the desktop nominates to open it, and wait for the
/// launcher to exit.
///
/// Waiting is what stops an unbounded leak: a `Child` dropped without being waited
/// on stays a zombie until the spawning process exits, and livemix is meant to run
/// for weeks. It is affordable only because a launcher is not the thing it opens —
/// `xdg-open` resolves the handler, starts it and exits, so the browser is
/// reparented to init and this returns in milliseconds.
///
/// Hence a launcher rather than resolving a browser here, which is what the
/// `webbrowser` crate did: the child was the browser, and it could not be waited
/// on. `explorer` exits non-zero even when it did open the window, which is why no
/// status is read anywhere — what is wanted is that the launcher was found.
fn launch(arg: &std::ffi::OsStr, what: impl Fn() -> String) {
    let command = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };

    // Nothing here reads the launcher's output, and a launcher inheriting the
    // server's streams is a file manager writing over the log.
    let spawned = std::process::Command::new(command)
        .arg(arg)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();

    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            tracing::warn!("Failed to open {}: {error}", what());
            return;
        }
    };

    match child.wait() {
        Ok(_) => tracing::debug!("Opened {}", what()),
        // Reaped by somebody else, or interrupted. The launcher was found and
        // started either way, which is all this reports.
        Err(error) => tracing::debug!("Opened {}, but could not reap: {error}", what()),
    }
}
