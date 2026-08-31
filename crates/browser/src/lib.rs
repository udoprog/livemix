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
fn launch(arg: &std::ffi::OsStr, what: impl Fn() -> String) {
    let command = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };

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
        Err(error) => tracing::debug!("Opened {}, but could not reap: {error}", what()),
    }
}
