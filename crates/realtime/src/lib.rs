//! Raising livemix's audio thread out of ordinary scheduling.
//!
//! A mixer cycle has a deadline: the graph hands over a block and wants the next
//! one before the current one has finished playing. Ordinary scheduling makes no
//! such promise — a browser laying out a page is as entitled to the CPU as the
//! thread with a microsecond budget — so the audio thread asks to preempt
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

/// The priority livemix asks for.
///
/// PipeWire runs its own graph driver above this and its clients at about it, and
/// that ordering is the right way round: livemix is a node in somebody else's
/// graph, and a follower that outranks the driver feeding it has gained nothing
/// but a way to starve it.
///
/// It is a ceiling rather than a demand. Both routes clamp — the direct one to
/// whatever `RLIMIT_RTPRIO` allows, rtkit to whatever it is willing to hand out —
/// because a request one over the line is refused outright rather than met
/// half-way, and priority *near* the top is what is actually wanted.
pub const PRIORITY: u32 = 83;

/// One thread, named the way the kernel names it rather than the way Rust does.
///
/// A [`std::thread::JoinHandle`] is no use here: what a scheduler acts on is a
/// kernel thread, and the handle for that is something only the thread itself can
/// ask for — see [`Thread::current`]. Carrying it as a value is what lets the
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
}

impl Granted {
    /// Whether the thread is actually running at realtime priority, however it
    /// came to be.
    #[inline]
    pub fn is_realtime(self) -> bool {
        matches!(self, Self::Direct | Self::Rtkit)
    }
}

/// Ask for `thread` to be scheduled at [`PRIORITY`].
///
/// Never fails, because being refused is an ordinary outcome rather than an
/// error: a machine that has not been set up for realtime audio is the common
/// case, not a broken one. Which route was tried and why it was refused is logged
/// at debug — that detail belongs in a log rather than in a return type, since
/// nothing can act on it.
///
/// Setting what is already set is not an error either, so a caller which is not
/// sure may simply ask again.
pub async fn promote(thread: Thread) -> Granted {
    platform::promote(thread.id, PRIORITY).await
}

/// Put `thread` back to ordinary scheduling.
///
/// This is the one direction that cannot be refused — a thread may always give
/// up priority it holds — so unlike [`promote`] a failure here is genuinely
/// unexpected and is reported as such.
pub fn demote(thread: Thread) -> anyhow::Result<()> {
    platform::demote(thread.id)
}
