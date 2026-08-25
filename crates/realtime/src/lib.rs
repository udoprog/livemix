//! Raising livemix's audio thread out of ordinary scheduling.
//!
//! A mixer cycle has a deadline: the graph hands over a block and wants the next
//! one before the current one has finished playing. Ordinary scheduling makes no
//! such promise (a browser laying out a page is as entitled to the CPU as the
//! thread with a microsecond budget), so the audio thread asks to preempt
//! instead, which is what realtime scheduling is.
//!
//! It is a thing to ask for and be refused, not a thing to configure. An
//! unprivileged process gets it only where the machine has been set up to allow
//! it, which is why [`promote`] answers [`Granted`] rather than succeeding or
//! failing: a mixer running at ordinary priority is still a mixer, and the one
//! outcome that would be unforgivable is refusing to start over this.
//!
//! # Structure
//!
//! [`platform`] holds one backend per target and documents what a backend owes
//! the rest of the crate. Everything decided *here* is what the two routes have
//! in common, so a new platform is a new module there and no change anywhere
//! else.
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
///
/// False is worth *hiding* a switch rather than disabling one, exactly as
/// `autostart::Status::supported` is: a control that cannot work is a question
/// nobody should have to ask.
pub const SUPPORTED: bool = platform::SUPPORTED;

/// Whether the audio thread arranges its own scheduling rather than having it
/// arranged for it.
///
/// **True where the mechanism only works on the calling thread.** On Windows the
/// answer for an audio thread is MMCSS, which is registered by whoever calls it
/// and cannot be done to somebody else — so [`promote`] and [`demote`], which are
/// things the control plane does *to* a thread by id, are the wrong shape there
/// and would be a second scheduler fighting the first. `SetThreadPriority` on an
/// MMCSS-managed thread overrides the band MMCSS assigned it, which is a way to
/// hold the whole registration and get less out of it than it was worth.
///
/// So on such a platform the control plane resolves the *setting* — which is its
/// business, since only it knows how the process was launched — publishes it as
/// `realtime_wanted`, and leaves the doing to the backend. See
/// [`ProAudio::join`], and `AudioBackend::run`, which follows it.
pub const SELF_MANAGED: bool = cfg!(target_os = "windows");

/// The priority livemix asks for.
///
/// PipeWire runs its own graph driver above this and its clients at about it, and
/// that ordering is the right way round: livemix is a node in somebody else's
/// graph, and a follower that outranks the driver feeding it has gained nothing
/// but a way to starve it.
///
/// It is a ceiling rather than a demand. Both routes clamp (the direct one to
/// whatever `RLIMIT_RTPRIO` allows, rtkit to whatever it is willing to hand
/// out), because a request one over the line is refused outright rather than
/// met half-way, and priority *near* the top is what is actually wanted.
pub const PRIORITY: u32 = 83;

/// One thread, named the way the kernel names it rather than the way Rust does.
///
/// A [`std::thread::JoinHandle`] is no use here: what a scheduler acts on is a
/// kernel thread, and the handle for that is something only the thread itself can
/// ask for; see [`Thread::current`]. Carrying it as a value is what lets the
/// control plane hold the audio thread's priority without the audio thread having
/// to know anything about buses or configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Thread {
    /// Zero on a platform with no such notion, where nothing reads it.
    id: u32,
}

impl Thread {
    /// The calling thread.
    ///
    /// Must be called *on* the thread being named. There is deliberately no way
    /// to name another one: a handle obtained anywhere else would be a handle to
    /// whichever thread happened to run the code that asked.
    #[inline]
    pub fn current() -> Self {
        Self {
            id: platform::current(),
        }
    }
}

/// How a thread came by the priority it is running at.
///
/// The two grants are told apart because they are not the same fact about the
/// machine: one says the kernel was willing, the other says it was not and
/// something else vouched for us. Which it was is the first thing wanted when a
/// cycle is late on one desk and not another.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Granted {
    /// Ordinary scheduling, because nothing asked for anything else. This is
    /// what [`demote`] leaves behind, and what a mixer launched without realtime
    /// runs as.
    #[default]
    Normal,
    /// The kernel granted it outright, which is what a machine with `rtprio` in
    /// its limits does.
    Direct,
    /// rtkit granted it on livemix's behalf, which is the route left when the
    /// syscall is refused.
    Rtkit,
    /// It was asked for and nothing would grant it, so the thread is running at
    /// ordinary priority after all.
    ///
    /// Deliberately not [`Normal`][Self::Normal]: the two look identical from
    /// the outside and are opposite answers to "is this how it was meant to be".
    Denied,
    /// MMCSS took the thread into its `Pro Audio` task at the critical band.
    ///
    /// **Not a priority number, which is why it is its own answer.** The other
    /// two grants say the kernel put a thread at the front of a queue; this says
    /// the scheduler has undertaken to *serve* that queue — a guaranteed share of
    /// each period rather than a place in line for it. Reported apart because the
    /// question a late cycle raises is which of those livemix actually has.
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
///
/// Never fails, because being refused is an ordinary outcome rather than an
/// error: a machine that has not been set up for realtime audio is the common
/// case, not a broken one. Which route was tried and why it was refused is logged
/// at debug: that detail belongs in a log rather than in a return type, since
/// nothing can act on it.
///
/// Setting what is already set is not an error either, so a caller which is not
/// sure may simply ask again.
pub async fn promote(thread: Thread) -> Granted {
    platform::promote(thread.id, PRIORITY).await
}

/// Put `thread` back to ordinary scheduling.
///
/// This is the one direction that cannot be refused (a thread may always give
/// up priority it holds), so unlike [`promote`] a failure here is genuinely
/// unexpected and is reported as such.
pub fn demote(thread: Thread) -> anyhow::Result<()> {
    platform::demote(thread.id)
}

/// The audio thread asking, on its own behalf, to be scheduled as audio.
///
/// **Separate from [`promote`] because it is a different kind of request.**
/// `promote` is something done *to* a thread, from wherever the configuration is
/// being watched; this is something a thread can only do *for itself*, so it is
/// the backend's to call and not the control plane's. Held for as long as the
/// thread is mixing, and given back when it stops.
///
/// On Windows this is MMCSS — the `Pro Audio` task — and it buys what priority
/// alone does not: a guaranteed share of each scheduling period, so a thread that
/// is ready to run is actually run rather than merely being at the front of a
/// queue that is not being served. Everywhere else it does nothing, successfully:
/// a platform whose scheduling is fully expressed by [`promote`] has nothing left
/// to ask for here, and a backend should not have to know which kind it is on.
///
/// Refusal is not an error. A machine with the service disabled runs the mixer at
/// whatever [`promote`] managed, which is the same trade every other part of this
/// crate makes.
#[must_use = "dropping this immediately gives the scheduling straight back"]
pub struct ProAudio {
    #[cfg(target_os = "windows")]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl ProAudio {
    /// Register the *calling* thread as an audio thread.
    ///
    /// Answers `None` where the platform has no such notion, or where it refused
    /// — the two are the same to a caller, which has nothing to do differently.
    #[cfg(target_os = "windows")]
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
    #[cfg(not(target_os = "windows"))]
    pub fn join() -> Option<Self> {
        None
    }
}

#[cfg(target_os = "windows")]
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
