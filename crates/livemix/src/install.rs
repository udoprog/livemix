//! Putting livemix into the desktop's own menu, and taking it out again.
//!
//! Two files under the user's data directory: a desktop entry so the launcher
//! lists livemix, and the icon that entry names. Per-user rather than
//! system-wide, because this is a command the user runs as themselves — writing
//! into `/usr/share` would need privileges livemix has no business asking for,
//! and would install it for everyone on the machine on one person's say-so.
//!
//! This is *not* autostart, which is the `autostart` crate: that entry says
//! "launch this with the session" and lives in `autostart/`; this one says "this
//! program exists" and lives in `applications/`. They are the same file format,
//! which is why the escaping for both comes from [`autostart::desktop`] — see
//! there for why a second copy of those rules would be a bug waiting to happen.
//!
//! There is a third thing under the same directory, and it is livemix's tray
//! rather than livemix's entry: the GNOME Shell extension, because stock GNOME
//! hosts no StatusNotifierItem and so draws nothing for the icon `systray`
//! publishes. It is installed here rather than behind a flag of its own for the
//! reason `--install` exists at all — this is the command which puts livemix
//! into the desktop, and on GNOME the extension *is* how it gets there. A
//! machine not running GNOME is left with a directory nothing reads.
//!
//! Everything written is embedded rather than read from the source tree, so an
//! installed binary can be copied anywhere and still install a working entry.
//! The icon is the same drawing as the frontend's favicon, and the extension's
//! icons the same drawing again, one per level; all of them written by `cargo
//! run -p tools -- icons`. See `crates/tools/src/icon.rs`.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use autostart::desktop;

/// What the entry and the icon are called. The icon is named without a path in
/// the entry, so the icon theme finds it by this name in any size it has.
const ID: &str = "livemix";

const NAME: &str = "livemix";
const DESCRIPTION: &str = "Low-latency PipeWire mixer";

/// Menu categories, per the desktop menu specification. `AudioVideo` is the main
/// category a mixer belongs to; `Audio` and `Mixer` narrow it for menus that
/// show subcategories.
const CATEGORIES: &str = "AudioVideo;Audio;Mixer;";

/// The icon itself, as markup. See the module docs for why it is embedded.
const ICON: &str = include_str!("../assets/livemix.svg");

/// What GNOME knows the extension by: the directory it lives in, and the name it
/// goes by in [`KEY`].
const EXTENSION_UUID: &str = "livemix@tedro.se";

/// Where the shell keeps which extensions are on. Reading it is also how this
/// tells a GNOME machine from any other, since the schema is installed with the
/// shell — see [`set_enabled`].
const SCHEMA: &str = "org.gnome.shell";
const KEY: &str = "enabled-extensions";

/// The extension, as the files it is made of.
///
/// Listed rather than walked. `include_str!` needs the names at compile time
/// anyway, and a list is the only thing that makes a file added to the directory
/// and forgotten here into something other than a file which silently does not
/// ship.
const EXTENSION: &[(&str, &str)] = &[
    (
        "metadata.json",
        include_str!("../assets/gnome-extension/metadata.json"),
    ),
    (
        "extension.js",
        include_str!("../assets/gnome-extension/extension.js"),
    ),
    (
        "stylesheet.css",
        include_str!("../assets/gnome-extension/stylesheet.css"),
    ),
    (
        "icons/livemix-unknown.svg",
        include_str!("../assets/gnome-extension/icons/livemix-unknown.svg"),
    ),
    (
        "icons/livemix-clear.svg",
        include_str!("../assets/gnome-extension/icons/livemix-clear.svg"),
    ),
    (
        "icons/livemix-tight.svg",
        include_str!("../assets/gnome-extension/icons/livemix-tight.svg"),
    ),
    (
        "icons/livemix-over.svg",
        include_str!("../assets/gnome-extension/icons/livemix-over.svg"),
    ),
];

/// What an install or an uninstall did.
///
/// The notes are separate from the paths because they are not about the file
/// system: enabling an extension is the shell's own setting, and it can fail or
/// be impossible on a machine where every file was still written correctly.
pub struct Report {
    pub paths: Vec<PathBuf>,
    pub notes: Vec<String>,
}

/// Install the desktop entry, its icon and the GNOME extension, reporting what
/// was written.
pub fn install() -> Result<Report> {
    let data = data_home()?;
    let entry = entry_path(&data);
    let icon = icon_path(&data);
    let extension = extension_path(&data);

    write(&icon, ICON.as_bytes())?;
    write(&entry, desktop_entry()?.as_bytes())?;

    for (name, body) in EXTENSION {
        write(&extension.join(name), body.as_bytes())?;
    }

    // The directory rather than the seven files in it: they are one thing to
    // GNOME, and a caller told about each of them separately is being told the
    // extension's file list rather than what happened.
    let paths = vec![entry, icon, extension];
    let mut notes = Vec::new();

    match set_enabled(true) {
        // Said whether or not the shell acts on it by itself, because which of
        // those happened is not something this can see. A shell already holding
        // the extension enables it now and the panel fills in while this is
        // being read; a shell which was running before the directory existed has
        // just been told to enable something it does not know it has, and will
        // look for it the next time it starts. Hence "if" rather than an
        // instruction to go and do it.
        Enabling::Done => notes.push(String::from(
            "Enabled the GNOME extension. If the indicator is not in the panel, \
             restart GNOME Shell: log out and back in under Wayland, or Alt+F2 \
             then `r` under X11",
        )),
        Enabling::NotGnome => {}
        Enabling::Refused(note) => notes.push(note),
    }

    Ok(Report { paths, notes })
}

/// The icon's theme name, if it is actually installed.
///
/// What an entry needs is the *name*, which a theme resolves; but naming one
/// that was never installed is worse than naming none at all, since a desktop
/// then draws the broken-image placeholder rather than its generic icon. So the
/// question is asked of the file system, at the moment an entry is about to be
/// written rather than once at startup — `livemix --install` may well have been
/// run since, and this is a file anything outside the process can remove.
///
/// Only this module can answer it: the name and the location are its.
pub fn installed_icon() -> Option<String> {
    let installed = data_home().is_ok_and(|data| icon_path(&data).is_file());
    installed.then(|| ID.to_owned())
}

/// Remove everything [`install`] wrote, reporting what was actually there.
///
/// A file that is already gone is not an error: `--uninstall` is a statement
/// about the end state, and running it twice should not be a failure the second
/// time. Disabling the extension is the same statement, so a shell which cannot
/// be asked is not one either — the directory goes regardless, and an extension
/// whose files are gone is not an extension.
pub fn uninstall() -> Result<Report> {
    let data = data_home()?;
    let mut paths = Vec::new();

    _ = set_enabled(false);

    for path in [entry_path(&data), icon_path(&data)] {
        match fs::remove_file(&path) {
            Ok(()) => paths.push(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| anyhow!("Removing {}", path.display()));
            }
        }
    }

    let extension = extension_path(&data);

    match fs::remove_dir_all(&extension) {
        Ok(()) => paths.push(extension),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| anyhow!("Removing {}", extension.display()));
        }
    }

    Ok(Report {
        paths,
        notes: Vec::new(),
    })
}

/// Ask GNOME to enable or disable the extension, answering with what to tell the
/// user when it could not be done.
///
/// An extension which is installed but not enabled draws nothing — which is
/// precisely the silence this whole thing exists to end — so `--install` does
/// both. Whether it is enabled is the shell's own setting rather than a file of
/// ours, which is why it is written through `gsettings`.
///
/// The setting rather than `gnome-extensions enable`, which is the obvious tool
/// and the wrong one: it asks the *running* shell to enable an extension, and a
/// shell only learns a directory holds an extension when it starts. On a first
/// install the directory was written moments ago, so the tool refuses every time
/// — the one case that matters most. The setting has no such opinion. A shell
/// already holding the extension acts on the change immediately, one which has
/// never seen it enables it at next startup, and a machine with no shell running
/// at all still ends up configured.
///
/// Never an error. Failing the install over this would take the desktop entry
/// down with it, and the entry is the half that works on every desktop.
fn set_enabled(enabled: bool) -> Enabling {
    let current = match gsettings(&["get", SCHEMA, KEY]) {
        Ran::Ok(text) => text,
        // No `gsettings`, or no `org.gnome.shell` schema for it to read: either
        // way there is no shell here whose setting this is, and nothing to say
        // about a tray the desktop was never going to draw.
        Ran::Missing | Ran::Failed => return Enabling::NotGnome,
    };

    let Some(list) = with_extension(parse_list(&current), enabled) else {
        return Enabling::Done;
    };

    match gsettings(&["set", SCHEMA, KEY, &format_list(&list)]) {
        Ran::Ok(_) => Enabling::Done,
        // The schema answered a moment ago, so this is something genuinely
        // wrong rather than a machine which is not GNOME.
        Ran::Missing | Ran::Failed => {
            let action = if enabled { "enable" } else { "disable" };

            Enabling::Refused(format!(
                "Could not {action} the GNOME extension. Run \
                 `gnome-extensions {action} {EXTENSION_UUID}`"
            ))
        }
    }
}

/// The list to write, or `None` when it already says what it should.
///
/// Answering `None` rather than the unchanged list keeps `--install` from
/// writing a value equal to the one already there, which the shell would react
/// to by reloading every extension named in it.
fn with_extension(mut list: Vec<String>, enabled: bool) -> Option<Vec<String>> {
    if list.iter().any(|uuid| uuid == EXTENSION_UUID) == enabled {
        return None;
    }

    if enabled {
        list.push(EXTENSION_UUID.to_owned());
    } else {
        list.retain(|uuid| uuid != EXTENSION_UUID);
    }

    Some(list)
}

/// The UUIDs in what `gsettings get` answered for a list-of-strings key.
///
/// Scanned for quoted runs rather than split on commas: the answer is GVariant's
/// textual form — `@as []` for an empty list, `['a', 'b']` otherwise — and the
/// quoting is the only part of that this needs to understand. Everything outside
/// a quoted run is punctuation, including the type annotation.
///
/// Anything unparseable reads as the UUIDs found so far, because the alternative
/// is dropping a list the user's other extensions are named in.
fn parse_list(text: &str) -> Vec<String> {
    let mut list = Vec::new();
    let mut chars = text.chars();

    while let Some(open) = chars.next() {
        if open != '\'' && open != '"' {
            continue;
        }

        let mut uuid = String::new();

        loop {
            match chars.next() {
                // A backslash quotes whatever follows, which is how a UUID
                // holding one survives the round trip.
                Some('\\') => uuid.extend(chars.next()),
                Some(c) if c == open => break,
                Some(c) => uuid.push(c),
                // Unterminated. Half a UUID is not one.
                None => return list,
            }
        }

        list.push(uuid);
    }

    list
}

/// A list of strings as `gsettings set` takes it.
fn format_list(list: &[String]) -> String {
    let mut out = String::from("[");

    for (i, uuid) in list.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }

        out.push('\'');

        for c in uuid.chars() {
            if c == '\'' || c == '\\' {
                out.push('\\');
            }

            out.push(c);
        }

        out.push('\'');
    }

    out.push(']');
    out
}

/// Run `gsettings`, captured rather than inherited: what it prints on a failure
/// is its own wording of something said better among the lines reporting what
/// was written.
fn gsettings(args: &[&str]) -> Ran {
    match Command::new("gsettings").args(args).output() {
        Ok(output) if output.status.success() => {
            Ran::Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
        }
        Ok(_) => Ran::Failed,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ran::Missing,
        Err(_) => Ran::Failed,
    }
}

/// What came of running `gsettings`. A missing binary is told apart from a
/// failure because reading the setting treats them the same and writing it does
/// not.
enum Ran {
    Ok(String),
    Missing,
    Failed,
}

/// What came of asking. Three answers rather than a success flag, because
/// "GNOME said no" and "there is no GNOME here" want opposite things said about
/// them, and one of those things is nothing at all.
enum Enabling {
    Done,
    NotGnome,
    Refused(String),
}

fn entry_path(data: &Path) -> PathBuf {
    data.join("applications").join(format!("{ID}.desktop"))
}

/// Where the icon goes.
///
/// `hicolor` is the fallback theme every other theme inherits from, so an icon
/// here is found whichever theme the user has chosen. `scalable` rather than a
/// pixel size because this is SVG: one file answers every size the desktop asks
/// for.
fn icon_path(data: &Path) -> PathBuf {
    data.join("icons")
        .join("hicolor")
        .join("scalable")
        .join("apps")
        .join(format!("{ID}.svg"))
}

/// Where the extension goes. Per-user, like everything else here, which is also
/// the only place GNOME lets an extension be installed without root.
fn extension_path(data: &Path) -> PathBuf {
    data.join("gnome-shell")
        .join("extensions")
        .join(EXTENSION_UUID)
}

/// The entry itself.
///
/// `Exec` is whatever `current_exe` resolves to, with no arguments: the entry
/// launches livemix exactly as it is installed, and everything else about how it
/// runs is its own defaults. That means an entry written from a build directory
/// points *at that build directory*, which is the honest answer — it is the
/// binary that was asked to install itself.
fn desktop_entry() -> Result<String> {
    let exe = env::current_exe().context("Resolving the executable to launch")?;

    let Some(exe) = exe.to_str() else {
        bail!("Executable path is not valid UTF-8: {}", exe.display());
    };

    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name={name}\n\
         Comment={description}\n\
         Exec={exec}\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories={categories}\n",
        name = desktop::escape(NAME),
        description = desktop::escape(DESCRIPTION),
        exec = desktop::exec([exe]),
        icon = desktop::escape(ID),
        categories = desktop::escape(CATEGORIES),
    ))
}

/// The data directory, per the XDG Base Directory specification.
///
/// A relative `XDG_DATA_HOME` is ignored rather than resolved, for the same
/// reason the autostart backend ignores a relative `XDG_CONFIG_HOME`: the
/// specification says such a value is invalid, and resolving it against the
/// working directory would put the entry somewhere no launcher reads.
fn data_home() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("XDG_DATA_HOME") {
        let dir = PathBuf::from(dir);

        if dir.is_absolute() {
            return Ok(dir);
        }
    }

    let Some(home) = env::var_os("HOME") else {
        bail!("Neither XDG_DATA_HOME nor HOME is set");
    };

    Ok(PathBuf::from(home).join(".local").join("share"))
}

fn write(path: &Path, body: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| anyhow!("Creating {}", parent.display()))?;
    }

    fs::write(path, body).with_context(|| anyhow!("Writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        EXTENSION, EXTENSION_UUID, entry_path, extension_path, format_list, icon_path, parse_list,
        with_extension,
    };

    fn list(uuids: &[&str]) -> Vec<String> {
        uuids.iter().map(|s| (*s).to_owned()).collect()
    }

    /// Both forms `gsettings get` answers with for an empty list. `@as []` is the
    /// one it actually prints, and reading it as a UUID named `@as` would enable
    /// livemix by replacing every other extension with it.
    #[test]
    fn an_empty_setting_holds_no_extensions() {
        assert!(parse_list("@as []").is_empty());
        assert!(parse_list("[]").is_empty());
        assert!(parse_list("").is_empty());
    }

    #[test]
    fn the_setting_is_read_as_the_extensions_it_names() {
        assert_eq!(parse_list("['livemix@tedro.se']"), list(&[EXTENSION_UUID]));
        assert_eq!(
            parse_list("['a@b.c', 'd@e.f']"),
            list(&["a@b.c", "d@e.f"])
        );
    }

    /// Round tripped rather than compared against a literal, because what matters
    /// is that the shell reads back what was meant and not which of the two
    /// quotings was used to write it.
    #[test]
    fn a_written_setting_reads_back_the_same() {
        for case in [
            vec![],
            list(&[EXTENSION_UUID]),
            list(&["a@b.c", EXTENSION_UUID]),
            // Not a UUID GNOME would hand out, and precisely why it is here: the
            // quote and the backslash are what naive formatting corrupts, and
            // corrupting it would disable the user's other extension.
            list(&["it's@odd.example", "back\\slash@odd.example"]),
        ] {
            assert_eq!(parse_list(&format_list(&case)), case);
        }
    }

    /// Enabling adds and disabling removes, and either one already being so is
    /// answered with nothing to write.
    #[test]
    fn enabling_changes_only_livemixs_own_entry() {
        assert_eq!(with_extension(vec![], true), Some(list(&[EXTENSION_UUID])));
        assert_eq!(
            with_extension(list(&["a@b.c"]), true),
            Some(list(&["a@b.c", EXTENSION_UUID]))
        );
        assert_eq!(
            with_extension(list(&["a@b.c", EXTENSION_UUID]), false),
            Some(list(&["a@b.c"]))
        );

        assert_eq!(with_extension(list(&[EXTENSION_UUID]), true), None);
        assert_eq!(with_extension(vec![], false), None);
        assert_eq!(with_extension(list(&["a@b.c"]), false), None);
    }

    /// Both files are named after the same identifier, because the entry finds
    /// its icon by that name through the theme rather than by a path.
    #[test]
    fn the_entry_and_its_icon_go_where_the_desktop_looks() {
        let data = Path::new("/home/me/.local/share");

        assert_eq!(
            entry_path(data),
            Path::new("/home/me/.local/share/applications/livemix.desktop")
        );
        assert_eq!(
            icon_path(data),
            Path::new("/home/me/.local/share/icons/hicolor/scalable/apps/livemix.svg")
        );
        assert_eq!(
            extension_path(data),
            Path::new("/home/me/.local/share/gnome-shell/extensions/livemix@tedro.se")
        );
    }

    /// The two files GNOME insists on, and one icon per level. An extension
    /// missing its metadata is not loaded at all, and a level with no icon is a
    /// panel that goes blank at exactly the moment it is being looked at.
    #[test]
    fn the_extension_ships_what_gnome_needs() {
        for name in ["metadata.json", "extension.js"] {
            assert!(
                EXTENSION.iter().any(|(n, _)| *n == name),
                "the extension does not ship {name}"
            );
        }

        for level in systray::Level::ALL {
            let icon = format!("icons/livemix-{}.svg", level.name());

            assert!(
                EXTENSION.iter().any(|(n, _)| *n == icon),
                "the extension does not ship {icon}"
            );
        }

        assert!(EXTENSION.iter().all(|(_, body)| !body.is_empty()));
    }
}
