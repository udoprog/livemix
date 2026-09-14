//! Installing livemix so that it starts with the desktop session.
//!
//! Autostart is the one setting livemix offers which it does not own. It is a
//! desktop entry, a launch agent, a registry value: something outside the
//! process that anything else may change, and that outlives the process which
//! wrote it. Nothing here is therefore cached or stored: [`Autostart::status`]
//! asks the platform every time, so that a user who turns livemix off in their
//! desktop's own settings sees it off here too.
//!
//! # Structure
//!
//! [`platform`] holds one backend per target and documents what a backend owes
//! the rest of the crate. Which executable and arguments get installed is
//! decided here, once, so a new platform is a new module there and no change
//! anywhere else.
//!
//! # Example
//!
//! ```no_run
//! # async fn example() -> anyhow::Result<()> {
//! let autostart = autostart::Autostart::new("livemix")
//!     .with_description("Low-latency PipeWire mixer")
//!     .with_args(["--bind", "localhost:8140"]);
//!
//! if autostart.status().await?.supported {
//!     autostart.set(true).await?;
//! }
//! # Ok(()) }
//! ```

use std::path::PathBuf;

use anyhow::{Context, Result};
use std::fmt;

pub mod desktop;
mod platform;

/// What autostart looks like right now.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub supported: bool,
    pub enabled: bool,
}

/// A description of how livemix should be relaunched at login, and the handle
/// through which that installation is read and written.
pub struct Autostart {
    id: String,
    name: String,
    description: String,
    icon: Option<fn() -> Option<String>>,
    args: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetFailure {
    ResolvingExecutable,
    CreatingDirectory,
    WritingEntry,
    RemovingEntry,
    Failed,
}

#[derive(Debug)]
pub struct SetError {
    kind: SetFailure,
    source: anyhow::Error,
}

impl SetError {
    pub fn kind(&self) -> SetFailure {
        self.kind
    }
}
impl fmt::Display for SetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.source.fmt(f)
    }
}
impl std::error::Error for SetError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.source()
    }
}

impl Autostart {
    /// An entry called `id`, relaunching this executable with no arguments.
    pub fn new(id: impl Into<String>) -> Self {
        let id = id.into();

        Self {
            name: id.clone(),
            id,
            description: String::new(),
            icon: None,
            args: Vec::new(),
        }
    }

    /// The name a desktop shows for the entry. Defaults to the id.
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// A one-line description, shown by desktops which have room for one.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Where to get the icon the entry names, by theme name rather than by path.
    pub fn with_icon(mut self, icon: fn() -> Option<String>) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The arguments to relaunch livemix with.
    pub fn with_args<I>(mut self, args: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    /// Whether livemix is set to start with the session, asked of the platform.
    pub async fn status(&self) -> Result<Status> {
        platform::status(self).await
    }

    /// Install or remove the autostart entry.
    pub async fn set(&self, enabled: bool) -> Result<(), SetError> {
        platform::set(self, enabled).await.map_err(|source| {
            let kind = source
                .chain()
                .map(ToString::to_string)
                .find_map(|cause| {
                    if cause.starts_with("Resolving the executable") {
                        Some(SetFailure::ResolvingExecutable)
                    } else if cause.starts_with("Creating ") {
                        Some(SetFailure::CreatingDirectory)
                    } else if cause.starts_with("Writing ") {
                        Some(SetFailure::WritingEntry)
                    } else if cause.starts_with("Removing ") {
                        Some(SetFailure::RemovingEntry)
                    } else {
                        None
                    }
                })
                .unwrap_or(SetFailure::Failed);
            SetError { kind, source }
        })
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    /// The rest of what a backend may want to say about the entry.
    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// See [`Self::name`].
    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) fn description(&self) -> &str {
        &self.description
    }

    /// The icon to name, asked for now. See [`Self::with_icon`] and
    /// [`Self::name`].
    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) fn icon(&self) -> Option<String> {
        self.icon?()
    }

    /// The full argv to install, which is this executable followed by the
    /// arguments asked for.
    pub(crate) fn command(&self) -> Result<Vec<String>> {
        let exe: PathBuf =
            std::env::current_exe().context("Resolving the executable to relaunch")?;

        let Some(exe) = exe.to_str() else {
            anyhow::bail!("Executable path is not valid UTF-8: {}", exe.display());
        };

        let mut argv = Vec::with_capacity(self.args.len() + 1);
        argv.push(exe.to_owned());
        argv.extend(self.args.iter().cloned());
        Ok(argv)
    }
}
