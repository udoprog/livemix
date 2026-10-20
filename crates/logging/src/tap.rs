//! Reading back the lines one test caused, while others log beside it.

use std::sync::{Arc, Once, Weak};

use parking_lot::Mutex;
use tracing_subscriber::layer::SubscriberExt;

/// Every line the collector puts in the ring while a test holds this, kept
/// for that test alone.
///
/// The ring is shared by every test in the binary and only holds a couple of
/// thousand lines; tests running beside one another log thousands of lines in
/// a few milliseconds, so reading a window of it back with [`crate::since`]
/// can find its own lines already gone.
pub struct Tap {
    lines: Arc<Mutex<Vec<api::LogEntry>>>,
}

static TAPS: Mutex<Vec<Weak<Mutex<Vec<api::LogEntry>>>>> = Mutex::new(Vec::new());

impl Tap {
    /// Everything put in the ring since this tap was opened, oldest first.
    pub fn entries(&self) -> Vec<api::LogEntry> {
        self.lines.lock().clone()
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        TAPS.lock().retain(|tap| tap.strong_count() > 0);
    }
}

/// Install the collector and start keeping what it puts in the ring from here.
pub fn tap() -> Tap {
    collecting();
    let lines = Arc::new(Mutex::new(Vec::new()));
    TAPS.lock().push(Arc::downgrade(&lines));
    Tap { lines }
}

/// Hand one line to every open tap.
pub(crate) fn offer(entry: api::LogEntry) {
    for tap in TAPS.lock().iter().filter_map(Weak::upgrade) {
        tap.lock().push(entry.clone());
    }
}

/// **Whether a `warn!` is emitted at all is one answer for the whole binary.**
/// It is worked out the first time any thread reaches that line and then kept
/// for everybody, so a thread that gets there with no subscriber of its own has
/// "never" written down for every later thread, whatever subscriber that one is
/// running under. A collector installed for one test's thread therefore only
/// works while that test is the first to arrive: run beside
/// `failed_note_publication_never_replaces_the_original_take`, which fails the
/// same history press and reaches the same line,
/// `partial_and_failed_history_results_reach_the_log_reader` lost its events
/// every time and passed alone every time.
///
/// So the collector goes in for the binary rather than for the thread. It is
/// then the default everywhere, which is also what that answer is worked out
/// against however late it is set. Other tests putting their own lines in the
/// ring is what [`tap`] is for.
fn collecting() {
    static ONCE: Once = Once::new();

    ONCE.call_once(|| {
        _ = tracing::subscriber::set_global_default(
            tracing_subscriber::registry().with(crate::collector()),
        );
    });
}
