//! Scheduling on Windows.

use std::io;

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, OpenThread, SetThreadPriority, THREAD_PRIORITY_NORMAL,
    THREAD_PRIORITY_TIME_CRITICAL, THREAD_QUERY_INFORMATION, THREAD_SET_INFORMATION,
};

use crate::Granted;

pub(crate) const SUPPORTED: bool = true;

pub(crate) fn current() -> u32 {
    // SAFETY: No arguments, no failure mode, and the answer is this thread's.
    unsafe { GetCurrentThreadId() }
}

/// A thread handle, closed when it goes.
struct Thread(HANDLE);

impl Thread {
    /// Open `id` for the two rights setting a priority needs.
    fn open(id: u32) -> Result<Self> {
        // SAFETY: A plain call; the handle is checked before it is used.
        let handle =
            unsafe { OpenThread(THREAD_SET_INFORMATION | THREAD_QUERY_INFORMATION, 0, id) };

        if handle.is_null() {
            return Err(io::Error::last_os_error()).context("opening the audio thread");
        }

        Ok(Self(handle))
    }

    fn set(&self, priority: i32) -> Result<()> {
        // SAFETY: A handle opened with `THREAD_SET_INFORMATION`, ours until drop.
        if unsafe { SetThreadPriority(self.0, priority) } == 0 {
            return Err(io::Error::last_os_error()).context("setting the audio thread's priority");
        }

        Ok(())
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: Ours since `open`, and nothing reads it after this.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Raise `thread` to the highest priority a process gets without asking for a
/// privilege.
pub(crate) async fn promote(thread: u32, _: u32) -> Granted {
    let thread = match Thread::open(thread) {
        Ok(thread) => thread,
        Err(error) => {
            tracing::debug!("Could not open the audio thread to raise it: {error:#}");
            return Granted::Denied;
        }
    };

    match thread.set(THREAD_PRIORITY_TIME_CRITICAL) {
        Ok(()) => Granted::Direct,
        Err(error) => {
            // Refused rather than broken: a job object or a policy may cap what
            // a process can ask for, and a mixer at ordinary priority is still a
            // mixer. Logged at debug for the same reason the Linux backend does.
            tracing::debug!("Windows refused a time-critical audio thread: {error:#}");
            Granted::Denied
        }
    }
}

pub(crate) fn demote(thread: u32) -> Result<()> {
    Thread::open(thread)?.set(THREAD_PRIORITY_NORMAL)
}
