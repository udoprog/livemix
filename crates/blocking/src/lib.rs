//! A named `spawn_blocking`, and a runtime shutdown that cannot hang on one.
//!
//! A blocking task cannot be cancelled. Tokio hands it a thread, and the only
//! thing that ends it is the closure returning — so dropping a runtime waits for
//! every task still running, with no deadline at all. One task that never
//! returns is therefore a Ctrl-C that never comes back, and tokio has nothing to
//! say about which task that is: by the time the runtime is waiting, a blocking
//! task is just a thread.
//!
//! So each one is named where it is spawned and recorded here while it runs.
//! [`shutdown`] then gives them a deadline instead of forever and, when the
//! deadline passes, says which ones it walked away from. That report is the
//! whole point: a hang nobody can name is a hang nobody can fix.
//!
//! Names are `&'static str` because a name here is a place in the source rather
//! than a description of the work. That costs nothing to keep, and it is what
//! has to be looked up afterwards.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::runtime::Runtime;
use tokio::task::JoinHandle;

/// What is running, and what to call the next one.
///
/// One lock rather than one per field: it is only ever taken twice per task, at
/// each end of something already long enough to be worth a thread.
static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    tasks: BTreeMap::new(),
    next: 0,
});

struct Registry {
    tasks: BTreeMap<u64, Task>,
    next: u64,
}

struct Task {
    name: &'static str,
    started: Instant,
}

/// One blocking task that has not returned yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Running {
    /// The name it was spawned under.
    pub name: &'static str,
    /// How long it has been running.
    pub elapsed: Duration,
}

/// Spawn a blocking task under a name.
///
/// Otherwise exactly [`tokio::task::spawn_blocking`]: same bounds, same
/// [`JoinHandle`], and the same rule that nothing here can cancel it once it has
/// started.
pub fn spawn<F, R>(name: &'static str, task: F) -> JoinHandle<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        // Recorded here, on the blocking thread, rather than at the call. The
        // register is meant to hold what is *running*: a task still queued when
        // the runtime goes down is dropped along with the queue, and was never
        // something a shutdown had to wait for.
        let _guard = Guard::enter(name);
        task()
    })
}

/// Every blocking task currently running, longest-running first.
///
/// Ordered that way because the one holding a shutdown open is nearly always the
/// one that has been there longest.
pub fn running() -> Vec<Running> {
    let now = Instant::now();

    let mut out = {
        let registry = lock();

        registry
            .tasks
            .values()
            .map(|task| Running {
                name: task.name,
                // Saturating because a reading taken before the task recorded
                // its start is a zero rather than a panic. Nothing is worth
                // aborting a shutdown report over.
                elapsed: now.saturating_duration_since(task.started),
            })
            .collect::<Vec<_>>()
    };

    out.sort_by_key(|running| Reverse(running.elapsed));
    out
}

/// Shut `runtime` down, giving its blocking tasks `timeout` to finish rather
/// than forever.
///
/// Returns `true` when they all did. When they did not, the ones still running
/// are logged by name and their threads are left exactly where they are: the
/// process is on its way out, and a hang at the very end of shutting down is
/// worse than a task that never got to write its last line. Returning from
/// `main` afterwards ends the process without waiting for them.
pub fn shutdown(runtime: Runtime, timeout: Duration) -> bool {
    runtime.shutdown_timeout(timeout);

    // Sampled after the wait rather than during it. A task that finished while
    // the deadline was running is a task that finished, and this is the moment
    // that difference is settled.
    let abandoned = running();

    if abandoned.is_empty() {
        return true;
    }

    tracing::error!(
        "{} blocking task(s) did not finish within {timeout:?}, exiting without them",
        abandoned.len()
    );

    for Running { name, elapsed } in abandoned {
        tracing::error!("Blocking task {name} has been running for {elapsed:?}");
    }

    false
}

/// Takes a task out of the register however it leaves, including by panicking:
/// a task that unwound is not one that is still running, and reporting it as
/// stuck would send someone looking for the wrong thing.
struct Guard {
    id: u64,
}

impl Guard {
    fn enter(name: &'static str) -> Self {
        let mut registry = lock();

        let id = registry.next;
        registry.next = registry.next.wrapping_add(1);

        registry.tasks.insert(
            id,
            Task {
                name,
                started: Instant::now(),
            },
        );

        Self { id }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        lock().tasks.remove(&self.id);
    }
}

/// Nothing here panics while holding the lock — a task's own panic happens with
/// it released — so poisoning is not expected. If it happens anyway the register
/// is still perfectly good, since it holds no invariant a panic could have left
/// half-built, and refusing to report a hang on account of a poisoned lock would
/// be by far the worse failure.
fn lock() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use tokio::runtime::{Builder, Runtime};

    use super::{running, spawn};

    fn runtime() -> Runtime {
        Builder::new_multi_thread()
            .build()
            .expect("building a runtime")
    }

    /// The register is global and these tests run alongside each other, so each
    /// one asks only about the name it spawned.
    fn is_running(name: &str) -> bool {
        running().iter().any(|task| task.name == name)
    }

    /// A task that returned has to leave the register, or every report a
    /// shutdown makes is a false one.
    #[test]
    fn a_finished_task_leaves_the_register() {
        runtime().block_on(async {
            spawn("finished", || ()).await.expect("task panicked");
        });

        assert!(!is_running("finished"));
    }

    /// And so does one that unwound: reporting a panicked task as stuck would
    /// send someone looking for the wrong thing entirely.
    #[test]
    fn a_panicking_task_leaves_the_register() {
        runtime().block_on(async {
            assert!(spawn("panicking", || panic!("deliberate")).await.is_err());
        });

        assert!(!is_running("panicking"));
    }

    /// The case the whole crate exists for: a task that has not returned is
    /// named, so a shutdown walking away from one can say what it left behind.
    #[test]
    fn a_running_task_is_named() {
        let runtime = runtime();

        let (entered, has_entered) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();

        let handle = {
            let _enter = runtime.enter();

            spawn("stuck", move || {
                entered.send(()).expect("nobody waiting");
                released.recv().expect("never released");
            })
        };

        has_entered.recv().expect("task never started");
        assert!(is_running("stuck"));

        release.send(()).expect("task went away early");
        runtime.block_on(handle).expect("task panicked");

        assert!(!is_running("stuck"));
    }
}
