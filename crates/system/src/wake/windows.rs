use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateEventW, ResetEvent, SetEvent, WaitForSingleObject,
};

/// A manual-reset event object.
pub struct Wake {
    event: HANDLE,
}

// SAFETY: An event handle is not tied to the thread that made it, and every
// operation below is one the kernel already serialises.
unsafe impl Send for Wake {}
// SAFETY: As above; nothing here mutates through `&self` outside the kernel.
unsafe impl Sync for Wake {}

impl Wake {
    pub fn new() -> io::Result<Self> {
        // SAFETY: Every pointer handed over is either null or unused, which is
        // what a nameless event with default security is.
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };

        if event.is_null() {
            return Err(io::Error::last_os_error());
        }

        Ok(Self { event })
    }

    pub fn signal(&self) -> io::Result<()> {
        // SAFETY: The handle is ours for as long as this value is alive.
        if unsafe { SetEvent(self.event) } == 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(())
    }

    pub fn take(&self) -> io::Result<bool> {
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
    pub fn handle(&self) -> HANDLE {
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
