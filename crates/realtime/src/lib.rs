//! Raising livemix's audio thread out of ordinary scheduling.
//!
//! A mixer cycle has a deadline: the graph hands over a block and wants the next
//! before the current one has finished playing. Ordinary scheduling makes no such
//! promise, so the audio thread asks to preempt instead.
//!
//! It is a thing to ask for and be refused rather than to configure — an
//! unprivileged process gets it only where the machine allows it — which is why
//! [`promote`] answers [`Granted`] rather than succeeding or failing. A mixer at
//! ordinary priority is still a mixer.
//!
//! [`platform`] holds one backend per target and documents what a backend owes the
//! rest of the crate, so a new platform is a new module there.
//!
//! # Example
//!
//! ```no_run
//! # async fn example() {
//! // On the thread being raised: it is the only one that can name itself.
//! let thread = realtime::Thread::current();
//!
//! match realtime::promote(thread).await {
//!     realtime::Granted::Denied => tracing::warn!("Running at ordinary priority"),
//!     granted => tracing::info!("Realtime, {granted:?}"),
//! }
//! # }
//! ```

mod platform;

/// Whether this platform has any way to raise a thread's priority at all.
pub const SUPPORTED: bool = platform::SUPPORTED;

/// Whether the audio thread arranges its own scheduling rather than having it
/// arranged for it.
pub const SELF_MANAGED: bool = cfg!(windows);

/// The priority livemix asks for.
pub const PRIORITY: u32 = 83;

/// One thread, named the way the kernel names it rather than the way Rust does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Thread {
    id: u32,
}

impl Thread {
    /// The calling thread.
    #[inline]
    pub fn current() -> Self {
        Self {
            id: platform::current(),
        }
    }
}

/// How a thread came by the priority it is running at.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Granted {
    #[default]
    Normal,
    Direct,
    Rtkit,
    Denied,
    ProAudio,
}

impl Granted {
    /// Whether the thread is actually running at realtime priority, however it
    /// came to be.
    #[inline]
    pub fn is_realtime(self) -> bool {
        matches!(self, Self::Direct | Self::Rtkit | Self::ProAudio)
    }
}

/// Ask for `thread` to be scheduled at [`PRIORITY`].
pub async fn promote(thread: Thread) -> Granted {
    platform::promote(thread.id, PRIORITY).await
}

/// Put `thread` back to ordinary scheduling.
pub fn demote(thread: Thread) -> anyhow::Result<()> {
    platform::demote(thread.id)
}

/// The audio thread asking, on its own behalf, to be scheduled as audio.
#[must_use = "dropping this immediately gives the scheduling straight back"]
pub struct ProAudio {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl ProAudio {
    /// Register the *calling* thread as an audio thread.
    #[cfg(windows)]
    pub fn join() -> Option<Self> {
        use windows_sys::Win32::System::Threading::{
            AVRT_PRIORITY_CRITICAL, AvSetMmThreadCharacteristicsW, AvSetMmThreadPriority,
        };

        // `Pro Audio` rather than `Audio`: the latter is for playback, and it is
        // the former that a machine's MMCSS configuration gives the largest
        // guaranteed share to.
        const TASK: &[u16] = &[
            b'P' as u16,
            b'r' as u16,
            b'o' as u16,
            b' ' as u16,
            b'A' as u16,
            b'u' as u16,
            b'd' as u16,
            b'i' as u16,
            b'o' as u16,
            0,
        ];

        let mut index = 0;

        // SAFETY: A static, nul-terminated wide string, and an output written
        // before a non-null handle is returned.
        let handle = unsafe { AvSetMmThreadCharacteristicsW(TASK.as_ptr(), &mut index) };

        if handle.is_null() {
            tracing::debug!(
                "MMCSS would not take this thread as Pro Audio: {}",
                std::io::Error::last_os_error()
            );

            return None;
        }

        // **Joining the task is not the whole of the request.** A thread that has
        // only registered sits at `AVRT_PRIORITY_NORMAL` *within* `Pro Audio`,
        // which is the band a task's ordinary workers run in; the mixer is the
        // one thread in this process with a deadline, and critical is the band
        // for a thread that must finish before the next period. Every pro-audio
        // client asks for it, and livemix was leaving it on the table.
        //
        // Asked here rather than beside `promote`, and for the reason the join
        // itself is: this is the mechanism that only works on the calling thread.
        //
        // SAFETY: A handle `AvSetMmThreadCharacteristicsW` just returned, on the
        // thread it was returned to.
        if unsafe { AvSetMmThreadPriority(handle, AVRT_PRIORITY_CRITICAL) } == 0 {
            // Refused is an outcome, not an error — as everywhere else here. The
            // registration stands, so what is lost is the band and not the
            // guaranteed share, and there is nothing a caller would do
            // differently.
            tracing::debug!(
                "MMCSS would not raise this thread to critical: {}",
                std::io::Error::last_os_error()
            );
        }

        tracing::debug!(index, "Registered with MMCSS as Pro Audio");
        Some(Self { handle })
    }

    /// Nothing to join, and that is not a failure; see the type documentation.
    #[cfg(not(windows))]
    pub fn join() -> Option<Self> {
        None
    }
}

#[cfg(windows)]
impl Drop for ProAudio {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Threading::AvRevertMmThreadCharacteristics;

        // **Reverted on the thread that joined**, which is what makes this a
        // guard rather than a pair of calls: the handle is only meaningful to
        // that thread, and a `ProAudio` cannot be sent to another one because it
        // is not `Send`.
        //
        // SAFETY: Ours since `join`, and nothing uses it after this.
        if unsafe { AvRevertMmThreadCharacteristics(self.handle) } == 0 {
            tracing::debug!(
                "MMCSS would not release this thread: {}",
                std::io::Error::last_os_error()
            );
        }
    }
}
