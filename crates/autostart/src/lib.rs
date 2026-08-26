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

pub mod desktop;
mod platform;

/// What autostart looks like right now.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// Whether this platform has a mechanism livemix can use at all. False
    /// means the toggle should not be offered rather than that it is off.
    pub supported: bool,
    /// Whether livemix is currently set to start with the session.
    pub enabled: bool,
}

/// A description of how livemix should be relaunched at login, and the handle
/// through which that installation is read and written.
///
/// Cheap to build and holds no platform resources: it is a description, and
/// every question asked of it goes to the platform at the time it is asked.
pub struct Autostart {
    id: String,
    name: String,
    description: String,
    icon: Option<fn() -> Option<String>>,
    args: Vec<String>,
}

impl Autostart {
    /// An entry called `id`, relaunching this executable with no arguments.
    ///
    /// `id` names the installed entry, so it has to be stable across releases:
    /// it is what [`status`][Self::status] looks for later, and on a desktop
    /// which lists startup applications it is what livemix is filed under.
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
    ///
    /// A function rather than a name, and it may answer `None`. Whether an icon
    /// is installed is a fact about the file system, and this crate holds no
    /// such facts: every question it is asked goes to the platform at the time
    /// it is asked, and this is one of them. Resolved once at construction
    /// instead, an entry written later would name an icon that had since been
    /// removed, or miss one installed since.
    ///
    /// Naming one that is not there is worse than naming none: a desktop listing
    /// startup applications draws the broken-image placeholder rather than its
    /// own generic icon.
    pub fn with_icon(mut self, icon: fn() -> Option<String>) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The arguments to relaunch livemix with.
    ///
    /// Worth passing whatever was given on the command line that changes where
    /// livemix lives (the address it binds and the database it opens), since an
    /// entry installed without them starts a *different* mixer at login than the
    /// one the user was looking at when they asked for it.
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
    ///
    /// Setting what is already set is not an error: a backend is expected to
    /// make the platform match, not to report on what it had to do.
    pub async fn set(&self, enabled: bool) -> Result<()> {
        platform::set(self, enabled).await
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    /// The rest of what a backend may want to say about the entry.
    ///
    /// **Which of these a backend reads is its own business**, and a platform
    /// where none of them is read is not a mistake: a desktop entry is a name, a
    /// comment and an icon, where the Windows registry value is a command filed
    /// under an id and has nowhere to put any of the three. So they are
    /// `allow(dead_code)` rather than `cfg`ed to the platforms that happen to
    /// want them today — the vocabulary a backend is written against is the same
    /// on every target, which is what lets `platform.rs` say a backend is two
    /// functions and nothing else.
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
    ///
    /// Resolved here rather than at construction so that a caller which only
    /// ever *reads* the status never has to be able to name its own executable.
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
