//! The Linux backend, which has two routes to the same scheduling class and
//! tries them in that order.
//!
//! # Directly, then rtkit
//!
//! `sched_setscheduler` is the whole of it where the machine allows it. Most
//! distributions ship a PAM limits drop-in with PipeWire that grants `rtprio` to
//! ordinary users for exactly this reason, and where that is in place the syscall
//! is one call and no round trip.
//!
//! Where it is not, `org.freedesktop.RealtimeKit1` on the system bus will grant
//! realtime on our behalf. It exists because unprivileged realtime used to be
//! impossible, and it is what a sandboxed build or a hardened distribution has
//! left.
//!
//! Direct first, and not the other way round, because rtkit is not always there
//! to ask: a headless mixer, a container, a machine with no session running at
//! all has no rtkit-daemon and a perfectly good `rtprio` limit. Asking rtkit
//! first would mean those wait for a bus timeout before getting what was
//! available immediately. It is also the order PipeWire's own `module-rt` uses,
//! and livemix's audio thread sits in that same graph.
//!
//! # The watchdog
//!
//! What makes handing realtime to an unprivileged process safe is `RLIMIT_RTTIME`:
//! a realtime thread that spins without ever blocking is killed rather than
//! taking the machine with it, since nothing at a lower priority — a shell, a
//! session manager — can preempt it to intervene. rtkit refuses a client that has
//! not bounded itself this way, which means the bound has to be set for that
//! route regardless; it is set for the *direct* route too, so that the cheaper
//! path is not also the unwatched one.
//!
//! The audio thread blocks in `poll` every cycle, which is what resets the
//! counter, so a bound of [`RTTIME_USEC`] is only ever reached by a cycle that has
//! stopped being a cycle.

use anyhow::{Result, anyhow, bail};
use tokio_dbus::ObjectPath;
use tokio_dbus_runtime::Connection;

use crate::Granted;

include!(concat!(env!("OUT_DIR"), "/realtime.rs"));

use self::realtime_kit1::RealtimeKit1;

pub(crate) const SUPPORTED: bool = true;

/// rtkit arbitrates for the whole machine, so it is on the system bus rather
/// than in a login session.
const RTKIT_NAME: &str = "org.freedesktop.RealtimeKit1";
const RTKIT_PATH: &ObjectPath = ObjectPath::new_const(b"/org/freedesktop/RealtimeKit1");

/// How long the thread may hold a CPU without blocking before the kernel steps
/// in, in microseconds.
///
/// Generous by the standards of a cycle — the largest quantum livemix will run is
/// under 200ms of *audio*, let alone of CPU — and deliberately so: this is a
/// backstop against a thread that has stopped making progress, not a budget to
/// mix within. A cycle late enough to trip it has already glitched.
const RTTIME_USEC: u64 = 200_000;

pub(crate) fn current() -> u32 {
    // SAFETY: `gettid` takes no arguments, touches nothing, and cannot fail.
    unsafe { libc::gettid() as u32 }
}

pub(crate) async fn promote(thread: u32, priority: u32) -> Granted {
    // Before either route, and not only for rtkit's sake: whichever one grants
    // it, the thread ends up able to lock out everything below it.
    if let Err(error) = bound_rttime(RTTIME_USEC) {
        tracing::debug!("Could not bound realtime CPU time: {error}");
    }

    match direct(thread, priority) {
        Ok(granted) => {
            tracing::debug!("The kernel granted SCHED_FIFO at priority {granted}");
            return Granted::Direct;
        }
        Err(error) => {
            tracing::debug!("The kernel would not grant realtime directly: {error}");
        }
    }

    match rtkit(thread, priority).await {
        Ok(granted) => {
            tracing::debug!("rtkit granted realtime at priority {granted}");
            Granted::Rtkit
        }
        Err(error) => {
            tracing::debug!("rtkit would not grant realtime either: {error}");
            Granted::Denied
        }
    }
}

pub(crate) fn demote(thread: u32) -> Result<()> {
    // Priority zero, which is the only static priority `SCHED_OTHER` has: what
    // it competes for is a share of the CPU rather than a place in a queue, and
    // that is decided by nice level and by the scheduler's own bookkeeping.
    //
    // Always permitted, however the priority was come by. A thread may give up
    // realtime whatever granted it — including rtkit, which has no call for
    // handing one back and does not need one.
    set_scheduler(thread, libc::SCHED_OTHER, 0)
        .map_err(|error| anyhow!("Returning thread {thread} to ordinary scheduling: {error}"))
}

/// Ask the kernel outright, at the highest priority it will actually agree to.
///
/// Clamped rather than tried and retried, because `sched_setscheduler` refuses a
/// priority over the line instead of meeting it: asking for [`crate::PRIORITY`] on
/// a machine whose limit is 20 fails, where asking for 20 succeeds and is the
/// whole of what was wanted. Answers the priority granted.
fn direct(thread: u32, priority: u32) -> Result<u32> {
    // SAFETY: A pure query of a policy constant, with no arguments to get wrong.
    let kernel = unsafe { libc::sched_get_priority_max(libc::SCHED_FIFO) };

    if kernel <= 0 {
        bail!("SCHED_FIFO has no usable priority range on this kernel");
    }

    let mut ceiling = priority.min(kernel as u32);

    // `RLIMIT_RTPRIO` is a ceiling on the static priority an unprivileged thread
    // may set, expressed in the same numbers as `sched_priority`. A soft limit of
    // zero means realtime is not on offer at all, which is worth answering here
    // rather than as an `EPERM` further down: this is the ordinary state of a
    // machine that has never been set up for audio, and it is the case the rtkit
    // fallback exists for.
    match rtprio_limit()? {
        None => {}
        Some(0) => bail!("RLIMIT_RTPRIO is zero, so realtime cannot be set directly"),
        Some(limit) => ceiling = ceiling.min(limit.min(u32::MAX as u64) as u32),
    }

    set_scheduler(thread, libc::SCHED_FIFO, ceiling as i32)?;
    Ok(ceiling)
}

/// Ask rtkit to grant it on our behalf, clamped to what it is willing to hand
/// out. Answers the priority granted.
async fn rtkit(thread: u32, priority: u32) -> Result<u32> {
    let mut conn = Connection::system_bus().await?;
    let rtkit = RealtimeKit1::new(RTKIT_NAME, RTKIT_PATH);

    // Read before asking, because rtkit refuses a request over its ceiling
    // rather than clamping it, exactly as the kernel does.
    let max = rtkit.max_realtime_priority(&mut conn).await?;

    if max <= 0 {
        bail!("rtkit is not willing to grant any realtime priority");
    }

    // Its own bound, which it will check we are inside before granting anything.
    // Read rather than assumed: a distribution is free to configure it, and a
    // client bounded more loosely than the daemon allows is refused with nothing
    // said about why.
    let rttime = rtkit.rt_time_u_sec_max(&mut conn).await?;

    if rttime > 0 {
        bound_rttime(RTTIME_USEC.min(rttime as u64))?;
    }

    let granted = priority.min(max as u32);

    // The `WithPID` form, so this can be asked from the control plane rather than
    // from the audio thread: what is being raised is a thread, but which process
    // owns it is something rtkit checks rather than infers.
    rtkit
        .make_thread_realtime_with_pid(
            &mut conn,
            u64::from(std::process::id()),
            u64::from(thread),
            granted,
        )
        .await?;

    Ok(granted)
}

/// Bound how long a realtime thread of this process may run without blocking.
///
/// Process-wide, because that is what `setrlimit` is — but it only ever applies
/// to a thread actually running under a realtime policy, and the audio thread is
/// the only one livemix promotes.
///
/// The hard limit is brought down with the soft one, since that is what rtkit
/// inspects, and it is only ever lowered: a hard limit already below what is
/// asked for is left where it is rather than being raised, which is both what
/// `setrlimit` would refuse to do and the stricter of the two answers.
fn bound_rttime(usec: u64) -> Result<()> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };

    // SAFETY: `limit` is a live, initialized `rlimit` for the whole call, and
    // `RLIMIT_RTTIME` is a resource this platform defines.
    if unsafe { libc::getrlimit(libc::RLIMIT_RTTIME, &mut limit) } < 0 {
        let error = std::io::Error::last_os_error();
        return Err(anyhow!("Reading the realtime CPU time limit: {error}"));
    }

    let bound = if limit.rlim_max == libc::RLIM_INFINITY {
        usec
    } else {
        usec.min(limit.rlim_max)
    };

    let limit = libc::rlimit {
        rlim_cur: bound,
        rlim_max: bound,
    };

    // SAFETY: As above, with a limit whose soft value does not exceed its hard
    // one and whose hard value does not exceed the one already in force.
    if unsafe { libc::setrlimit(libc::RLIMIT_RTTIME, &limit) } < 0 {
        let error = std::io::Error::last_os_error();
        return Err(anyhow!("Bounding realtime CPU time to {bound}us: {error}"));
    }

    Ok(())
}

/// The soft `RLIMIT_RTPRIO`, or `None` where it is unlimited.
///
/// Unlimited is `None` rather than `u64::MAX` so that a caller comparing against
/// it cannot accidentally treat "no ceiling" as an enormous one — which is the
/// same number and the opposite meaning.
///
/// The resource is named inside rather than passed in, because the type of a
/// resource is not the same on every libc that runs on this platform and there is
/// only ever one asked about here.
fn rtprio_limit() -> Result<Option<u64>> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };

    // SAFETY: `limit` is a live, initialized `rlimit` for the whole call.
    if unsafe { libc::getrlimit(libc::RLIMIT_RTPRIO, &mut limit) } < 0 {
        let error = std::io::Error::last_os_error();
        return Err(anyhow!("Reading the realtime priority limit: {error}"));
    }

    if limit.rlim_cur == libc::RLIM_INFINITY {
        return Ok(None);
    }

    Ok(Some(limit.rlim_cur))
}

/// Put one thread on one scheduling policy at one static priority.
///
/// The thread is named rather than assumed to be this one (`0`), which is the
/// entire reason the control plane can own this: the audio thread reports what it
/// is called once and never thinks about scheduling again.
fn set_scheduler(thread: u32, policy: libc::c_int, priority: libc::c_int) -> std::io::Result<()> {
    // Zeroed rather than written as a struct literal, because `sched_param` is not
    // the same shape on every libc that runs here — musl carries the sporadic
    // server fields glibc leaves out — and every field but the priority is meant
    // to be left at nothing anyway.
    //
    // SAFETY: `sched_param` is plain integers and timespecs, for which all-zero
    // is a valid value.
    let mut param: libc::sched_param = unsafe { std::mem::zeroed() };
    param.sched_priority = priority;

    // SAFETY: `param` is a live, fully initialized `sched_param` for the whole
    // call, and the policy is one this platform defines.
    if unsafe { libc::sched_setscheduler(thread as libc::pid_t, policy, &param) } < 0 {
        return Err(std::io::Error::last_os_error());
    }

    Ok(())
}
