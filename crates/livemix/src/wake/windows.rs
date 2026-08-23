use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateEventW, ResetEvent, SetEvent, WaitForSingleObject,
};

/// A manual-reset event object.
///
/// **Manual reset rather than automatic**, which is the whole of the design
/// here. An automatic event is cleared by whatever wait it satisfies, and the
/// backend's wait is a `WaitForMultipleObjects` over the audio stack's handles
/// *and* this one — so an automatic event would be taken by that wait, leaving
/// [`Wake::take`] with nothing to report and no way to tell the ring from the
/// silence. Clearing it here instead keeps the two halves of the contract in one
/// place.
///
/// The order [`Wake::take`] clears in is not incidental either: it reports a
/// ring only after clearing it, so a signal that lands mid-take costs an extra
/// wakeup rather than a lost one. Everything that rings this doorbell has
/// already queued what it is ringing about, so the pass that follows sees the
/// work whichever side of the clear the signal fell on.
pub(crate) struct Wake {
    event: HANDLE,
}

// SAFETY: An event handle is not tied to the thread that made it, and every
// operation below is one the kernel already serialises.
unsafe impl Send for Wake {}
// SAFETY: As above; nothing here mutates through `&self` outside the kernel.
unsafe impl Sync for Wake {}

impl Wake {
    pub(crate) fn new() -> io::Result<Self> {
        // SAFETY: Every pointer handed over is either null or unused, which is
        // what a nameless event with default security is.
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };

        if event.is_null() {
            return Err(io::Error::last_os_error());
        }

        Ok(Self { event })
    }

    pub(crate) fn signal(&self) -> io::Result<()> {
        // SAFETY: The handle is ours for as long as this value is alive.
        if unsafe { SetEvent(self.event) } == 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(())
    }

    pub(crate) fn take(&self) -> io::Result<bool> {
        // A zero timeout is a test, not a wait: this is called for every wakeup
        // and most wakeups belong to the audio stack rather than to the door.
        //
        // SAFETY: As above.
        if unsafe { WaitForSingleObject(self.event, 0) } != WAIT_OBJECT_0 {
            return Ok(false);
        }

        // SAFETY: As above.
        if unsafe { ResetEvent(self.event) } == 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(true)
    }

    /// The handle a backend's own wait is built over, which is how the doorbell
    /// ends up inside that wait rather than beside it.
    #[inline]
    pub(crate) fn handle(&self) -> HANDLE {
        self.event
    }
}

impl Drop for Wake {
    fn drop(&mut self) {
        // SAFETY: The handle is ours, and this is the last thing done with it.
        unsafe {
            CloseHandle(self.event);
        }
    }
}
