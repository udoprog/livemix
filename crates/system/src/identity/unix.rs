//! `getpwuid_r` and `gethostname`, which have no answer in `std`.

use std::borrow::ToOwned;
use std::env;
use std::ffi::CStr;
use std::mem::MaybeUninit;
use std::ptr;
use std::string::String;
use std::vec;

/// How large a buffer the user database is first given, when it does not say.
const PASSWD_BUFFER: usize = 1024;

/// How large a buffer the user database may grow to before giving up.
const PASSWD_BUFFER_MAX: usize = 64 * 1024;

/// The login name of the user running this process: the user database first,
/// then `USER` and `LOGNAME`, the same order libpipewire asks in.
pub fn user_name() -> Option<String> {
    passwd_name()
        .or_else(|| env::var("USER").ok())
        .or_else(|| env::var("LOGNAME").ok())
        .filter(|name| !name.is_empty())
}

fn passwd_name() -> Option<String> {
    // SAFETY: `sysconf` and `getuid` have no preconditions.
    let (hint, uid) = unsafe { (libc::sysconf(libc::_SC_GETPW_R_SIZE_MAX), libc::getuid()) };

    let mut size = usize::try_from(hint)
        .ok()
        .filter(|&n| n > 0)
        .unwrap_or(PASSWD_BUFFER);

    loop {
        let mut buffer = vec![0u8; size];
        let mut entry = MaybeUninit::<libc::passwd>::uninit();
        let mut found = ptr::null_mut();

        // SAFETY: every pointer names storage of the size given, and `found`
        // is only read as pointing into `entry` when the call succeeded.
        let error = unsafe {
            libc::getpwuid_r(
                uid,
                entry.as_mut_ptr(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut found,
            )
        };

        if error == libc::ERANGE && size < PASSWD_BUFFER_MAX {
            size *= 2;
            continue;
        }

        if error != 0 || found.is_null() {
            return None;
        }

        // SAFETY: on success `found` points at `entry`, whose strings point
        // into `buffer`, which is still alive.
        let name = unsafe { (*found).pw_name };

        if name.is_null() {
            return None;
        }

        // SAFETY: `pw_name` is a NUL-terminated string inside `buffer`.
        let name = unsafe { CStr::from_ptr(name) };
        return name.to_str().ok().map(ToOwned::to_owned);
    }
}

/// This machine's host name.
pub fn host_name() -> Option<String> {
    let mut buffer = [0u8; 256];

    // SAFETY: the buffer is as long as the length given.
    let error = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };

    if error != 0 {
        return None;
    }

    let name = CStr::from_bytes_until_nul(&buffer).ok()?;
    let name = name.to_str().ok()?;

    if name.is_empty() {
        return None;
    }

    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_and_host_have_names() {
        assert!(user_name().is_some_and(|name| !name.is_empty()));
        assert!(host_name().is_some_and(|name| !name.is_empty()));
    }
}
