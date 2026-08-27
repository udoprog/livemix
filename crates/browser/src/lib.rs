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

    blocking::spawn("open-browser", move || {
        launch(url.as_ref(), || url.clone());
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
/// The same launcher [`open`] uses, and for the same reason: the desktop is the
/// thing that knows what opens a folder, and a path turned into a `file:` URL
/// would be a second thing to get wrong on a platform where the answer is one
/// command.
pub fn reveal(path: &std::path::Path) {
    let path = path.to_owned();

    blocking::spawn("open-folder", move || {
        launch(path.as_os_str(), || path.display().to_string());
    });
}

/// Hand one thing to whatever the desktop nominates to open it, and **wait for
/// the launcher to exit**.
///
/// # Waiting is the whole point, and it is what stops an unbounded leak
///
/// A `Child` that is dropped without being waited on stays a zombie until the
/// process that spawned it exits: a pid slot and an exit status that nothing
/// will ever read. livemix is meant to run for weeks, and every tray click and
/// every folder opened from the log window went through here, so the leak was
/// one pid per press for the lifetime of the server. Found on a running
/// instance: nineteen defunct children under one livemix up three days.
///
/// **Waiting is affordable only because a launcher is not the thing it opens.**
/// `xdg-open` resolves the handler, starts it, and exits; the browser it
/// started is reparented to init and is not this process's child at all. So
/// this returns in milliseconds and leaves nothing behind. Waiting on the
/// *browser* would be a blocking task held for the length of somebody's
/// session, which is exactly why the crate this replaced did not wait.
///
/// # A launcher rather than resolving a browser here
///
/// This used the `webbrowser` crate, which reads the XDG desktop entry itself
/// and runs the browser binary **directly** — so the child was the browser, it
/// could not be waited on, and `run_command` dropped it. `xdg-open` is the same
/// answer the desktop would give, arrived at by asking the desktop rather than
/// by reimplementing it, and it hands back a process that ends.
///
/// `explorer` exits non-zero even when it did open the window, which is
/// documented behaviour and why no status is read on any platform: what is
/// wanted is that the launcher was *found*, and that is the only thing `spawn`
/// can fail on.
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
