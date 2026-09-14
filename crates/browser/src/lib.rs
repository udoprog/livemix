//! Sending a browser to livemix's web UI.

/// Open `url` in the user's browser, without waiting for it.
pub fn open(url: &str) {
    let url = url.to_owned();

    blocking::spawn("open-browser", move || {
        let _ = launch(url.as_ref(), || url.clone());
    });
}

/// Show `path` in whatever the desktop uses to browse files, without waiting for
/// it.
pub fn reveal(path: &std::path::Path) -> blocking::TaskHandle<Result<(), LaunchError>> {
    let path = path.to_owned();

    blocking::spawn("open-folder", move || {
        launch(path.as_os_str(), || path.display().to_string())
    })
}

#[derive(Debug)]
pub enum LaunchError {
    Spawn(std::io::Error),
    Exit(std::process::ExitStatus),
}

/// Hand one thing to whatever the desktop nominates to open it, and wait for the
/// launcher to exit.
fn launch(arg: &std::ffi::OsStr, what: impl Fn() -> String) -> Result<(), LaunchError> {
    let command = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };

    launch_command(command, arg, what)
}

fn launch_command(
    command: &str,
    arg: &std::ffi::OsStr,
    what: impl Fn() -> String,
) -> Result<(), LaunchError> {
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
            return Err(LaunchError::Spawn(error));
        }
    };

    match child.wait() {
        Ok(status) if status.success() => {
            tracing::debug!("Opened {}", what());
            Ok(())
        }
        Ok(status) => Err(LaunchError::Exit(status)),
        Err(error) => Err(LaunchError::Spawn(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::{LaunchError, launch_command};
    #[cfg(unix)]
    #[test]
    fn launch_reports_spawn_and_nonzero_exit() {
        assert!(matches!(
            launch_command("/no/such/opener", "x".as_ref(), || "x".into()),
            Err(LaunchError::Spawn(_))
        ));
        assert!(matches!(
            launch_command("false", "x".as_ref(), || "x".into()),
            Err(LaunchError::Exit(_))
        ));
    }
}
