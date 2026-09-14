//! Starting with the session on Windows.

use std::io;

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

use crate::{Autostart, SetError, SetFailure, Status};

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
        status if status == ERROR_FILE_NOT_FOUND => Ok(Status {
            supported: true,
            enabled: false,
        }),
        status => Err(io::Error::from_raw_os_error(status as i32))
            .context("reading whether livemix starts with the session"),
    }
}

pub(crate) async fn set(autostart: &Autostart, enabled: bool) -> Result<(), SetError> {
    let key = Key::open(KEY_WRITE).map_err(|error| SetError::new(SetFailure::Failed, error))?;
    let name = value_name(autostart);

    if !enabled {
        let status = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };

        if status != 0 && status != ERROR_FILE_NOT_FOUND {
            return Err(SetError::new(
                SetFailure::RemovingEntry,
                io::Error::from_raw_os_error(status as i32).into(),
            ));
        }

        return Ok(());
    }

    let command = wide(
        &command(autostart)
            .map_err(|error| SetError::new(SetFailure::ResolvingExecutable, error))?,
    );

    let bytes = std::mem::size_of_val(command.as_slice());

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
        return Err(SetError::new(
            SetFailure::WritingEntry,
            io::Error::from_raw_os_error(status as i32).into(),
        ));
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
