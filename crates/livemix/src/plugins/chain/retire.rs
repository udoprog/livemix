use std::sync::OnceLock;
use std::sync::mpsc::{self, SyncSender, TryRecvError};
use std::time::Duration;

use super::{Prepared, Slot};

/// How many retirements may wait on the retiring thread before the audio
/// thread drops one itself.
const DEPTH: usize = 512;

/// How often the retiring thread looks for something to drop.
const POLL: Duration = Duration::from_millis(10);

/// **Something the audio thread has let go of**, dropped elsewhere because
/// dropping it frees memory.
#[expect(dead_code, reason = "held only to be dropped where it is received")]
#[allow(clippy::large_enum_variant)] // boxing would allocate on the audio thread
pub(super) enum Retired {
    Slot(Slot),
    Prepared(Prepared),
}

static QUEUE: OnceLock<SyncSender<Retired>> = OnceLock::new();

/// **Start the thread that drops what the audio thread retires**, once per
/// process. Call it from a thread that may allocate; until it has run,
/// [`retire`] drops in place.
///
/// It polls rather than blocking on the queue, so that handing it something
/// never wakes it: a wake is a system call, and a lock shared with a thread
/// at ordinary priority, on the audio thread.
pub(crate) fn start() {
    QUEUE.get_or_init(|| {
        let (sender, receiver) = mpsc::sync_channel::<Retired>(DEPTH);

        let spawned = std::thread::Builder::new()
            .name("plugin-retire".into())
            .spawn(move || {
                loop {
                    match receiver.try_recv() {
                        Ok(retired) => drop(retired),
                        Err(TryRecvError::Empty) => std::thread::sleep(POLL),
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
            });

        if let Err(error) = spawned {
            tracing::warn!("Plugins will be dropped on the audio thread: {error}");
        }

        sender
    });
}

/// Hand `retired` to the retiring thread, or drop it here where none is
/// running or it has fallen `DEPTH` behind.
pub(super) fn retire(retired: Retired) {
    if let Some(queue) = QUEUE.get() {
        drop(queue.try_send(retired));
    }
}
