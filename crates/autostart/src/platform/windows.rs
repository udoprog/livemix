//! Starting with the session on Windows.
//!
//! **The `Run` key, and not the alternatives.** Windows offers three ways to
//! launch something at login and only one of them suits a mixer:
//!
//! - `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` is a value per program,
//!   written and read with two calls, needing no privilege and no COM. It runs
//!   after the user signs in, which is exactly when a desk that draws a window and
//!   opens the sound card wants to run.
//! - A shortcut in the Startup folder does the same thing with a file instead of a
//!   value, but the file is a `.lnk`, which means `IShellLink`, COM, and a format
//!   this would have to build rather than write.
//! - A scheduled task is the only one that can start *before* login, which livemix
//!   has no use for, and it costs an administrator prompt to install.
//!
//! # The value is the command, quoted
//!
//! What is stored is a command line rather than a path plus arguments, so the
//! executable has to carry its own quotes: a machine where livemix lives under
//! `C:\Program Files\...` is the ordinary case, not the awkward one, and an
//! unquoted path there launches `C:\Program`.

use std::io;

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

use crate::{Autostart, Status};

/// Where a per-user login command goes.
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// A nul-terminated wide string, which is what every call here takes.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// An open registry key, closed when it goes.
struct Key(HKEY);

impl Key {
    /// Open the `Run` key with `access`.
    fn open(access: u32) -> Result<Self> {
        let path = wide(RUN);
        let mut key: HKEY = std::ptr::null_mut();

        // SAFETY: A nul-terminated path that outlives the call, and an output
        // written before success is returned.
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, access, &mut key) };

        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32))
                .context("opening the per-user Run key");
        }

        Ok(Self(key))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: Ours since `open`, and nothing reads it after this.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

/// What livemix's value is called, which is what makes it *livemix's* rather
/// than one of whatever else is in the key.
fn value_name(autostart: &Autostart) -> Vec<u16> {
    wide(autostart.id())
}

/// The command line to store: every argument quoted, since the value is one
/// string that Windows splits again on the way out.
fn command(autostart: &Autostart) -> Result<String> {
    let argv = autostart.command()?;

    Ok(argv
        .iter()
        .map(|arg| format!("\"{}\"", arg.replace('"', "\\\"")))
        .collect::<Vec<_>>()
        .join(" "))
}

pub(crate) async fn status(autostart: &Autostart) -> Result<Status> {
    let key = Key::open(KEY_READ)?;
    let name = value_name(autostart);
    let mut size = 0;

    // Asked for the size alone: whether the value is *there* is the whole
    // question, and reading it back would only invite comparing a command line
    // against one built a different way.
    //
    // SAFETY: A live key and a nul-terminated name; every optional output is
    // null except the size.
    let found = unsafe {
        RegQueryValueExW(
            key.0,
            name.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };

    match found {
        0 => Ok(Status {
            supported: true,
            enabled: true,
        }),
        // Not being there is an answer rather than a failure: it is what "off"
        // looks like, and it is the state livemix ships in.
        status if status == ERROR_FILE_NOT_FOUND => Ok(Status {
            supported: true,
            enabled: false,
        }),
        status => Err(io::Error::from_raw_os_error(status as i32))
            .context("reading whether livemix starts with the session"),
    }
}

pub(crate) async fn set(autostart: &Autostart, enabled: bool) -> Result<()> {
    let key = Key::open(KEY_WRITE)?;
    let name = value_name(autostart);

    if !enabled {
        // SAFETY: A live key opened for writing, and a nul-terminated name.
        let status = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };

        // Already absent is the end state asked for, so it is success. Anything
        // else would make turning a switch off twice an error the second time.
        if status != 0 && status != ERROR_FILE_NOT_FOUND {
            return Err(io::Error::from_raw_os_error(status as i32))
                .context("removing livemix from the Run key");
        }

        return Ok(());
    }

    let command = wide(&command(autostart)?);

    // Written whether or not it is already there, and deliberately: the path in
    // an existing value is wherever livemix was installed from *last* time, and
    // a build run from somewhere else should take the entry over rather than
    // leave one pointing at a binary that may be gone.
    //
    // The length is in bytes and includes the terminator, which is what `REG_SZ`
    // means by the size of a string.
    let bytes = std::mem::size_of_val(command.as_slice());

    // SAFETY: A live key opened for writing, a nul-terminated name, and a
    // buffer described by exactly its own length.
    let status = unsafe {
        RegSetValueExW(
            key.0,
            name.as_ptr(),
            0,
            REG_SZ,
            command.as_ptr().cast::<u8>(),
            bytes as u32,
        )
    };

    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32))
            .context("asking livemix to start with the session");
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{command, wide};
    use crate::Autostart;

    /// **A path with a space in it is the ordinary case, not the awkward one.**
    /// The value is one string that Windows splits again on the way out, so an
    /// unquoted `C:\Program Files\livemix\livemix.exe` launches `C:\Program`.
    #[test]
    fn every_argument_is_quoted() {
        let autostart = Autostart::new("livemix").with_args(["--open", "--no-systray"]);
        let line = command(&autostart).expect("a command line");

        assert!(
            line.contains("\"--open\" \"--no-systray\""),
            "arguments came out unquoted: {line}"
        );

        // And the executable, which is the one most likely to have a space.
        assert!(
            line.starts_with('"'),
            "the executable came out unquoted: {line}"
        );
    }

    /// Every string handed to the registry has to be nul-terminated, and the
    /// size written for one is in bytes rather than characters.
    #[test]
    fn a_wide_string_is_terminated() {
        let text = wide("ab");

        assert_eq!(text, [b'a' as u16, b'b' as u16, 0]);
        assert_eq!(std::mem::size_of_val(text.as_slice()), 6);
    }
}
