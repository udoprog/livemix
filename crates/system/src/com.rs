//! Entering a COM apartment, and reading what a COM call answered.
//!
//! **An apartment is a property of a thread, which is what makes it this
//! crate's.** Every COM call a thread makes has to happen inside one, so
//! whichever part of livemix reaches for COM first ends up owning the same
//! question — and there is more than one: the WASAPI backend enters one on the
//! audio thread, and writing a Start menu shortcut enters one wherever
//! `--install` happens to be running. They were two copies of this file.
//!
//! What is *not* here is any interface. Declaring a vtable is a binding
//! technique rather than a system service, it is only worth doing for the
//! handful of interfaces a caller actually reaches, and the declarations belong
//! beside the code that calls them.

use core::fmt;

use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
};
use windows_sys::core::HRESULT;

/// `RPC_E_CHANGED_MODE`: this thread is already in an apartment, and it is not
/// the one that was asked for. Named because it is the one outcome of
/// [`Apartment::enter`] that looks like a failure and is not.
const RPC_E_CHANGED_MODE: HRESULT = 0x80010106_u32 as HRESULT;

/// A failed `HRESULT`, carried as itself.
///
/// Kept as the raw code rather than turned into prose at the throw site: the
/// codes that matter to a caller are ones it *tests for* — an endpoint that went
/// away mid-stream, a format a device will not take — and an error that has
/// already become a sentence cannot be asked which one it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error {
    code: HRESULT,
}

impl Error {
    /// The code itself, for a caller that tests for one.
    #[inline]
    pub fn code(self) -> HRESULT {
        self.code
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HRESULT 0x{:08x}", self.code as u32)
    }
}

impl core::error::Error for Error {}

/// Answer an `HRESULT`, which is the one thing every COM call has in common.
///
/// **Success is the sign bit being clear, not the code being `S_OK`.** That is
/// what `SUCCEEDED` means and what every COM call promises, and the audio stack
/// uses the room: `S_FALSE` is "already so", `AUDCLNT_S_BUFFER_EMPTY` is a
/// capture buffer with nothing in it, `AUDCLNT_S_POSITION_STALLED` and
/// `AUDCLNT_S_THREAD_ALREADY_REGISTERED` are answers and not refusals. Accepting
/// two of them by name and refusing the rest turned the others into errors that
/// nothing recognised — on the audio thread, one of them ended it.
#[inline]
pub fn ok(hr: HRESULT) -> Result<(), Error> {
    if hr >= 0 {
        return Ok(());
    }

    Err(Error { code: hr })
}

/// Which apartment a thread is asking for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Threading {
    /// **Promises to pump window messages**, which is what the shell is written
    /// against and what anything holding a window has to say.
    Single,
    /// Promises nothing of the sort, which is the honest answer from a thread
    /// that will never dispatch a message — an audio thread, for one.
    Multi,
}

/// The COM apartment a thread runs in, left on until it is dropped.
pub struct Apartment {
    /// Whether *this* is what put the thread in an apartment, and so whether it
    /// is this that has to take it back out. A host that had already chosen one
    /// keeps it — see `RPC_E_CHANGED_MODE`, which is not an error but is very
    /// much not ours to undo.
    owned: bool,
}

impl Apartment {
    /// Put the calling thread in an apartment, or note that it is already in
    /// one.
    pub fn enter(threading: Threading) -> Result<Self, Error> {
        let wanted = match threading {
            Threading::Single => COINIT_APARTMENTTHREADED,
            Threading::Multi => COINIT_MULTITHREADED,
        };

        // SAFETY: No reserved pointer is wanted, which is what null means here.
        let hr = unsafe { CoInitializeEx(core::ptr::null(), wanted as u32) };

        if hr == RPC_E_CHANGED_MODE {
            return Ok(Self { owned: false });
        }

        ok(hr)?;
        Ok(Self { owned: true })
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if !self.owned {
            return;
        }

        // SAFETY: Balances exactly one successful `CoInitializeEx` above.
        unsafe {
            CoUninitialize();
        }
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Foundation::{E_FAIL, S_FALSE, S_OK};

    use super::ok;

    /// **Every success code is a success**, and the audio stack has several
    /// past the two everybody knows. Reading `AUDCLNT_S_BUFFER_EMPTY` as a
    /// fault was an error nothing recognised, on the audio thread.
    #[test]
    fn a_code_with_the_sign_bit_clear_is_a_success() {
        assert!(ok(S_OK).is_ok());
        assert!(ok(S_FALSE).is_ok());

        // `AUDCLNT_S_BUFFER_EMPTY`, spelled out because this crate does not
        // pull in the audio surface to name it.
        assert!(ok(0x0889_0001).is_ok());

        // And a failure is still a failure, carried whole.
        let refused = ok(E_FAIL).unwrap_err();
        assert_eq!(refused.code(), E_FAIL);
    }
}
