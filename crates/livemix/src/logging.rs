//! Where livemix's log goes, and how to find it afterwards.

use std::cell::Cell;
use std::collections::VecDeque;
use std::env;
use std::fmt::{self, Write};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use parking_lot::Mutex as SyncMutex;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::writer::{BoxMakeWriter, MakeWriterExt};
use tracing_subscriber::layer::{Context as LayerContext, Layer, SubscriberExt};
use tracing_subscriber::reload;
use tracing_subscriber::util::SubscriberInitExt;

/// The file the run in progress writes to.
const CURRENT: &str = "livemix.log";

/// The environment variable that says what to log.
const FILTER: &str = "RUST_LOG";

/// What is logged when nothing says otherwise.
const DEFAULT: LevelFilter = LevelFilter::INFO;

/// Dependencies held at [`DEFAULT`] when the floor goes below it.
const QUIET: [&str; 6] = [
    "hyper",
    "hyper_util",
    "h2",
    "tungstenite",
    "thirtyfour",
    "musli_web",
];

/// How many previous runs are kept beside it.
const KEEP: usize = 5;

/// How many lines of the run in progress are kept in memory for a page to read.
const KEEP_LINES: usize = 2000;

/// The tail of this run, as the pages read it.
static RECENT: Recent = Recent::new();

/// How to put a new filter in force, with the subscriber it belongs to erased.
static RELOAD: OnceLock<Box<dyn Fn(Targets) + Send + Sync>> = OnceLock::new();

/// Where livemix writes its logs, or `None` where this user has no data
/// directory to write them in.
pub fn directory() -> Option<PathBuf> {
    Some(crate::sandbox::project()?.data_local.join("logs"))
}

/// Start logging, and say where the file went.
pub fn init() -> Option<PathBuf> {
    let writer = match file_writer() {
        Ok(Some((dir, file))) => {
            let file = Mutex::new(file);

            Some((dir, BoxMakeWriter::new(file.and(std::io::stderr))))
        }
        Ok(None) => None,
        Err(error) => {
            eprintln!("Could not open a log file: {error:#}");
            None
        }
    };

    let (dir, writer) = match writer {
        Some((dir, writer)) => (Some(dir), writer),
        None => (None, BoxMakeWriter::new(std::io::stderr)),
    };

    let installed = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(writer)
        .with_max_level(LevelFilter::TRACE)
        .finish()
        .with(Collector)
        .with(filter())
        .try_init()
        .is_ok();

    if !installed {
        return None;
    }

    if let Some(dir) = &dir {
        tracing::info!("Logging to {}", dir.join(CURRENT).display());
    }

    dir
}

/// The layer that keeps the tail, for a subscriber somebody else is building.
pub fn collector<S>() -> impl Layer<S>
where
    S: Subscriber,
{
    Collector
}

/// The layer that decides what is written at all, and the one thing here that
/// can be changed while the mixer runs.
pub fn filter<S>() -> impl Layer<S>
where
    S: Subscriber + 'static,
{
    let (layer, handle) = reload::Layer::new(targets(None));

    _ = RELOAD.set(Box::new(move |next| {
        _ = handle.reload(next);
    }));

    layer
}

/// Put a stored level in force, now, for the file, the terminal and the ring.
pub fn set_level(level: Option<api::LogLevel>) {
    let Some(reload) = RELOAD.get() else {
        return;
    };

    reload(targets(level));
}

/// Every kept line after `after`, and what is no longer there to be kept.
pub fn since(after: u64) -> api::LogsResponse {
    RECENT.since(after)
}

thread_local! {
    /// The sequence [`Collector::on_event`] last assigned, on this thread. Read
    /// immediately after firing the event that put it there -- see
    /// [`client_error`].
    static LAST_SEQ: Cell<u64> = const { Cell::new(0) };
}

/// Put one error the browser could not handle itself in the same ring and
/// file the server's own lines go through, and say which row it landed on.
///
/// Goes by way of `tracing::error!` rather than [`Recent::push`] directly, so
/// this is one log with one ordering rather than a second path into the ring:
/// the assigned sequence is recovered from [`LAST_SEQ`], which
/// [`Collector::on_event`] sets on the same thread just before this call
/// returns.
pub fn client_error(message: &str) -> u64 {
    tracing::error!(target: "web", "{message}");
    LAST_SEQ.with(Cell::get)
}

/// See [`RECENT`]. A ring of the last [`KEEP_LINES`] lines, and the count that
/// numbers them.
struct Recent {
    inner: SyncMutex<Ring>,
}

struct Ring {
    lines: VecDeque<api::LogEntry>,
    next: u64,
}

impl Recent {
    const fn new() -> Self {
        Self {
            inner: SyncMutex::new(Ring {
                lines: VecDeque::new(),
                next: 1,
            }),
        }
    }

    fn push(&self, at: u64, level: api::LogLevel, target: &str, message: String) -> u64 {
        let mut ring = self.inner.lock();

        let seq = ring.next;
        ring.next = seq.wrapping_add(1);

        while ring.lines.len() >= KEEP_LINES {
            ring.lines.pop_front();
        }

        ring.lines.push_back(api::LogEntry {
            seq,
            at,
            level,
            target: target.to_owned(),
            message,
        });

        seq
    }

    fn since(&self, after: u64) -> api::LogsResponse {
        let ring = self.inner.lock();

        let oldest = ring.next.saturating_sub(ring.lines.len() as u64);

        api::LogsResponse {
            entries: ring
                .lines
                .iter()
                .filter(|entry| entry.seq > after)
                .cloned()
                .collect(),
            missed: oldest.saturating_sub(after.saturating_add(1)),
            next: ring.next,
        }
    }
}

/// The [`Layer`] that puts an event in [`RECENT`].
#[derive(Clone, Copy)]
struct Collector;

impl<S> Layer<S> for Collector
where
    S: Subscriber,
{
    fn on_event(&self, event: &Event<'_>, _: LayerContext<'_, S>) {
        let metadata = event.metadata();

        let mut line = Line::default();
        event.record(&mut line);

        let at = now_ms();
        let level = level_of(*metadata.level());
        let message = line.finish();

        #[cfg(test)]
        let tapped = message.clone();

        let seq = RECENT.push(at, level, metadata.target(), message);

        #[cfg(test)]
        offer(api::LogEntry {
            seq,
            at,
            level,
            target: metadata.target().to_owned(),
            message: tapped,
        });

        LAST_SEQ.with(|cell| cell.set(seq));
    }
}

/// What one event *said*, gathered the way the formatter writes it: the message
/// first, and whatever fields came with it after.
#[derive(Default)]
struct Line {
    message: String,
    fields: String,
}

impl Line {
    /// One field, however it arrived. The two `Visit` methods below differ only
    /// in how they render a value, so the rule about *where it goes* is written
    /// once — which is also what makes it something a test can call.
    fn record(&mut self, name: &str, value: fmt::Arguments<'_>) {
        if name == "message" {
            _ = write!(self.message, "{value}");
            return;
        }

        if !self.fields.is_empty() {
            self.fields.push(' ');
        }

        _ = write!(self.fields, "{name}={value}");
    }

    /// The message with its fields behind it, which is what a row shows.
    fn finish(self) -> String {
        let Line {
            mut message,
            fields,
        } = self;

        if !fields.is_empty() {
            if !message.is_empty() {
                message.push(' ');
            }

            message.push_str(&fields);
        }

        message
    }
}

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.record(field.name(), format_args!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.record(field.name(), format_args!("{value}"));
    }
}

/// A `tracing` level as the wire says it.
fn level_of(level: Level) -> api::LogLevel {
    match level {
        Level::ERROR => api::LogLevel::Error,
        Level::WARN => api::LogLevel::Warn,
        Level::INFO => api::LogLevel::Info,
        Level::DEBUG => api::LogLevel::Debug,
        _ => api::LogLevel::Trace,
    }
}

/// Now, in milliseconds since the Unix epoch.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

/// What this run logs: [`FILTER`] where it says, [`DEFAULT`] otherwise, and
/// `level` over the top of both where somebody has stored one.

/// **Nothing read the variable before this.** `fmt().try_init()` on the
/// *builder* installs the formatter's own level and stops there — it is the
/// free `fmt::try_init()` that consults the environment, and livemix has to
/// build its own subscriber to tee the file and the terminal. So every
/// `tracing::debug!` in the tree, the seventeen in the WASAPI backend among
/// them, was unreachable by any means: no flag, no setting, no variable.
fn targets(level: Option<api::LogLevel>) -> Targets {
    over(env::var(FILTER).ok().as_deref(), level)
}

/// [`targets`] with the variable handed to it, which is what the tests can ask.
fn over(value: Option<&str>, level: Option<api::LogLevel>) -> Targets {
    let named = parse(value);

    let default = match level {
        Some(level) => floor(level),
        None => named.default_level().unwrap_or(DEFAULT),
    };

    let mut targets = Targets::new().with_default(default);

    for target in QUIET {
        targets = targets.with_target(target, default.min(DEFAULT));
    }

    targets.with_targets(named.iter())
}

/// One wire level as the floor a [`Targets`] is built with.
fn floor(level: api::LogLevel) -> LevelFilter {
    match level {
        api::LogLevel::Error => LevelFilter::ERROR,
        api::LogLevel::Warn => LevelFilter::WARN,
        api::LogLevel::Info => LevelFilter::INFO,
        api::LogLevel::Debug => LevelFilter::DEBUG,
        api::LogLevel::Trace => LevelFilter::TRACE,
    }
}

/// [`targets`] with the variable handed to it, which is what the tests can ask.
fn parse(value: Option<&str>) -> Targets {
    let Some(value) = value else {
        return Targets::new().with_default(DEFAULT);
    };

    let targets = match Targets::from_str(value) {
        Ok(targets) => targets,
        Err(error) => {
            eprintln!("Ignoring {FILTER}={value:?}: {error}");
            return Targets::new().with_default(DEFAULT);
        }
    };

    match targets.default_level() {
        Some(_) => targets,
        None => targets.with_default(DEFAULT),
    }
}

/// Make the log directory, rotate what is in it, and open this run's file.
fn file_writer() -> Result<Option<(PathBuf, File)>> {
    let Some(dir) = directory() else {
        return Ok(None);
    };

    fs::create_dir_all(&dir).with_context(|| format!("Creating {}", dir.display()))?;
    rotate(&dir);

    let path = dir.join(CURRENT);

    let file = File::create(&path).with_context(|| format!("Creating {}", path.display()))?;

    Ok(Some((dir, file)))
}

/// Push every kept run one place down, and drop the oldest.
fn rotate(dir: &Path) {
    for index in (1..KEEP).rev() {
        _ = fs::rename(dir.join(previous(index)), dir.join(previous(index + 1)));
    }

    _ = fs::rename(dir.join(CURRENT), dir.join(previous(1)));
}

/// What the run `index` starts ago is called.
fn previous(index: usize) -> String {
    format!("livemix.{index}.log")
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
///
/// It sits at the foot of the file because the panic ban stops reading one
/// where its test code starts, and everything above here is production code it
/// still has to see.
#[cfg(test)]
fn collecting() {
    static ONCE: std::sync::Once = std::sync::Once::new();

    ONCE.call_once(|| {
        _ = tracing::subscriber::set_global_default(
            tracing_subscriber::registry().with(collector()),
        );
    });
}

/// Every line [`Collector`] puts in the ring while a test holds this, kept
/// for that test alone.
///
/// The ring is shared by every test in the binary and only holds
/// [`KEEP_LINES`]; tests running beside one another log thousands of lines in
/// a few milliseconds, so reading a window of it back with [`since`] can find
/// its own lines already gone.
#[cfg(test)]
pub(crate) struct Tap {
    lines: std::sync::Arc<SyncMutex<Vec<api::LogEntry>>>,
}

#[cfg(test)]
static TAPS: SyncMutex<Vec<std::sync::Weak<SyncMutex<Vec<api::LogEntry>>>>> =
    SyncMutex::new(Vec::new());

#[cfg(test)]
impl Tap {
    /// Everything put in the ring since this tap was opened, oldest first.
    pub(crate) fn entries(&self) -> Vec<api::LogEntry> {
        self.lines.lock().clone()
    }
}

#[cfg(test)]
impl Drop for Tap {
    fn drop(&mut self) {
        TAPS.lock().retain(|tap| tap.strong_count() > 0);
    }
}

/// Install the collector and start keeping what it puts in the ring from here.
#[cfg(test)]
pub(crate) fn tap() -> Tap {
    collecting();
    let lines = std::sync::Arc::new(SyncMutex::new(Vec::new()));
    TAPS.lock().push(std::sync::Arc::downgrade(&lines));
    Tap { lines }
}

#[cfg(test)]
fn offer(entry: api::LogEntry) {
    for tap in TAPS.lock().iter().filter_map(std::sync::Weak::upgrade) {
        tap.lock().push(entry.clone());
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tracing::Level;

    use super::{CURRENT, KEEP, KEEP_LINES, Line, Recent, over, parse, previous, rotate};

    /// **Nothing said means what livemix has always logged.** The variable is
    /// new; the level a plain run writes at is not, and every existing log has
    /// to keep reading the way it did.
    #[test]
    fn saying_nothing_logs_what_it_always_did() {
        let filter = parse(None);

        assert!(filter.would_enable("livemix::audio", &Level::INFO));
        assert!(filter.would_enable("livemix::web", &Level::WARN));
        assert!(!filter.would_enable("livemix::audio", &Level::DEBUG));
    }

    /// **One target asked for in detail is an addition, not a replacement.**
    /// The reason the variable was wanted at all — `livemix::audio=debug` to
    /// read what the WASAPI backend opened its endpoints at — and the log has to
    /// still say what the rest of the mixer was doing while it did.
    #[test]
    fn one_target_in_detail_leaves_the_rest_alone() {
        let filter = parse(Some("livemix::audio=debug"));

        assert!(filter.would_enable("livemix::audio", &Level::DEBUG));

        assert!(filter.would_enable("livemix::audio::platform::windows", &Level::DEBUG));

        assert!(filter.would_enable("livemix::web", &Level::INFO));
        assert!(!filter.would_enable("livemix::web", &Level::DEBUG));
    }

    /// **A bare level is somebody setting the floor, and it is taken as given.**
    /// Which is the whole of how to say something quieter than the default,
    /// including silence.
    #[test]
    fn a_bare_level_sets_the_floor() {
        let quiet = parse(Some("warn"));

        assert!(quiet.would_enable("livemix::audio", &Level::WARN));
        assert!(!quiet.would_enable("livemix::audio", &Level::INFO));

        let narrow = parse(Some("warn,livemix::audio=trace"));

        assert!(narrow.would_enable("livemix::audio", &Level::TRACE));
        assert!(!narrow.would_enable("livemix::web", &Level::INFO));

        assert!(!parse(Some("off")).would_enable("livemix", &Level::ERROR));
    }

    /// **A value that does not parse is not a reason to start a mixer with no
    /// log.** It is a typo in a diagnostic, and the run it was typed for is the
    /// run that then has nothing to read.
    #[test]
    fn a_value_that_makes_no_sense_falls_back() {
        let filter = parse(Some("livemix::audio=louder"));

        assert!(filter.would_enable("livemix::audio", &Level::INFO));
        assert!(!filter.would_enable("livemix::audio", &Level::DEBUG));
    }

    /// **A stored level is what the log window's picker is for, and turning it
    /// up has to actually reach the events.** This is the whole bug: the picker
    /// filtered a ring that nothing had written `debug` into, so the one
    /// direction anybody moves it in did nothing at all.
    #[test]
    fn a_stored_level_turns_the_run_up() {
        let filter = over(None, Some(api::LogLevel::Debug));

        assert!(filter.would_enable("livemix::audio", &Level::DEBUG));
        assert!(filter.would_enable("livemix::web", &Level::INFO));

        let quiet = over(None, Some(api::LogLevel::Warn));

        assert!(quiet.would_enable("livemix::audio", &Level::WARN));
        assert!(!quiet.would_enable("livemix::audio", &Level::INFO));
    }

    /// **Nobody having stored one is not the same as somebody having stored
    /// `Info`.** A run launched with `RUST_LOG` set has to keep writing what it
    /// was told to until a browser says otherwise, or the variable would be
    /// silently undone by the first mixer to start with no row in its database.
    #[test]
    fn no_stored_level_leaves_the_variable_exactly_as_it_was() {
        let filter = over(Some("debug"), None);

        assert!(filter.would_enable("livemix::audio", &Level::DEBUG));
    }

    /// **A stored level moves the floor and leaves the rest of the variable
    /// standing.** `RUST_LOG=livemix::audio=trace` says two things, and a picker
    /// in a window is answering only one of them; overwriting the whole filter
    /// would mean asking for a quiet log and silently switching the backend off.
    #[test]
    fn a_stored_level_replaces_the_floor_and_not_the_targets() {
        let filter = over(Some("livemix::audio=trace"), Some(api::LogLevel::Warn));

        assert!(filter.would_enable("livemix::web", &Level::WARN));
        assert!(!filter.would_enable("livemix::web", &Level::INFO));

        assert!(filter.would_enable("livemix::audio", &Level::TRACE));

        let loud = over(Some("livemix::web=warn"), Some(api::LogLevel::Debug));

        assert!(loud.would_enable("livemix::audio", &Level::DEBUG));
        assert!(!loud.would_enable("livemix::web", &Level::INFO));
    }

    /// **Turning livemix up must not turn its dependencies up with it.** The
    /// ring keeps a few hundred lines, and at `debug` these five crates write
    /// enough about sockets and connection pools to roll the answer somebody
    /// turned the level up to read straight back out of it.
    #[test]
    fn the_noisy_dependencies_stay_where_they_were() {
        let filter = over(None, Some(api::LogLevel::Trace));

        assert!(filter.would_enable("livemix::audio", &Level::TRACE));

        assert!(!filter.would_enable("hyper_util::client::legacy::pool", &Level::DEBUG));
        assert!(!filter.would_enable("tungstenite::protocol", &Level::DEBUG));

        assert!(!filter.would_enable("musli_web::ws", &Level::DEBUG));

        assert!(filter.would_enable("hyper_util::client::legacy::pool", &Level::INFO));

        let asked = over(Some("tungstenite=trace"), Some(api::LogLevel::Debug));
        assert!(asked.would_enable("tungstenite::protocol", &Level::TRACE));

        let quiet = over(None, Some(api::LogLevel::Warn));
        assert!(!quiet.would_enable("hyper_util::client::legacy::pool", &Level::INFO));
        assert!(quiet.would_enable("hyper_util::client::legacy::pool", &Level::WARN));
    }

    /// **Rotation moves every kept run down one and drops the oldest**, rather
    /// than overwriting the pile with the newest file — which is what walking
    /// the names forwards does, and what would leave one run's log in every
    /// slot.
    #[test]
    fn rotation_pushes_each_run_down_and_drops_the_oldest() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let at = dir.path();

        fs::write(at.join(CURRENT), "now").expect("writing the current log");

        for index in 1..=KEEP {
            fs::write(at.join(previous(index)), format!("{index} ago")).expect("writing a log");
        }

        rotate(at);

        assert_eq!(
            fs::read_to_string(at.join(previous(1))).expect("the last run"),
            "now",
            "the run that just ended must become the most recent kept one"
        );

        for index in 2..=KEEP {
            assert_eq!(
                fs::read_to_string(at.join(previous(index))).expect("a kept run"),
                format!("{} ago", index - 1),
                "run {index} back must be what was {} back before",
                index - 1
            );
        }

        assert!(!at.join(previous(KEEP + 1)).exists());
    }

    /// A directory with nothing in it rotates to a directory with nothing in it,
    /// which is what a first run does.
    #[test]
    fn rotating_an_empty_directory_makes_nothing() {
        let dir = tempfile::tempdir().expect("a temporary directory");

        rotate(dir.path());

        assert_eq!(fs::read_dir(dir.path()).expect("reading it").count(), 0);
    }

    /// Write `count` lines into a ring of its own, so that a test is not reading
    /// whatever the rest of the suite happened to log.
    fn ring(count: u64) -> Recent {
        let recent = Recent::new();

        for line in 1..=count {
            recent.push(
                line,
                api::LogLevel::Info,
                "livemix::tests",
                line.to_string(),
            );
        }

        recent
    }

    /// **A page asks after what it already holds**, and is answered with the
    /// rest in the order they were written. This is the whole of how a tail
    /// follows a running mixer: one request per second carrying one number, and
    /// a quiet second costs an empty list.
    #[test]
    fn the_tail_answers_whatever_is_newer_than_the_sequence_asked_after() {
        let recent = ring(3);

        let all = recent.since(0);

        assert_eq!(
            all.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [1, 2, 3],
            "asking from nothing must answer with everything kept, oldest first"
        );
        assert_eq!(all.missed, 0);
        assert_eq!(all.next, 4, "the run has reached one past its newest line");

        let rest = recent.since(2);
        assert_eq!(rest.entries.iter().map(|e| e.seq).collect::<Vec<_>>(), [3]);

        assert!(recent.since(3).entries.is_empty());
        assert_eq!(recent.since(3).next, 4);
    }

    /// **What rolled out of the ring is counted, not silently skipped.** The
    /// ring is the file's tail; a page that began mid-sentence without saying so
    /// would read as a run that started there.
    #[test]
    fn a_ring_that_has_rolled_says_how_many_lines_went_with_it() {
        let over = 5;
        let recent = ring(KEEP_LINES as u64 + over);

        let all = recent.since(0);

        assert_eq!(all.entries.len(), KEEP_LINES);
        assert_eq!(
            all.missed, over,
            "asking from nothing must count everything this run has already rotated out"
        );
        assert_eq!(
            all.entries.first().map(|e| e.seq),
            Some(over + 1),
            "the oldest line kept must be the first one that did not roll out"
        );

        assert_eq!(recent.since(1).missed, over - 1);

        assert_eq!(recent.since(KEEP_LINES as u64).missed, 0);
    }

    /// **A line is its message *and* what it carried.** Half of what livemix
    /// logs names its subject in a field, and a tail showing the sentence
    /// without it is a line that answers nothing.
    #[test]
    fn a_line_keeps_the_fields_that_came_with_it() {
        let mut line = Line::default();

        line.record("message", format_args!("Refused a period"));
        line.record("frames", format_args!("{}", 480));

        assert_eq!(line.finish(), "Refused a period frames=480");

        let mut bare = Line::default();
        bare.record("port", format_args!("{}", 7));
        bare.record("channel", format_args!("{}", 1));

        assert_eq!(bare.finish(), "port=7 channel=1");
    }
}

/// The log one application exposes to its clients. Production feeds this from
/// tracing; a confined desk may instead own an in-memory source.
pub trait Log: Send + Sync {
    fn directory(&self) -> Option<PathBuf>;
    fn set_level(&self, level: Option<api::LogLevel>);
    fn since(&self, after: u64) -> api::LogsResponse;
    fn client_error(&self, message: &str) -> u64;
}

/// The process tracing collector, kept behind [`Log`] for the ordinary app.
struct Tracing;

impl Log for Tracing {
    fn directory(&self) -> Option<PathBuf> {
        directory().filter(|dir| dir.is_dir())
    }
    fn set_level(&self, level: Option<api::LogLevel>) {
        set_level(level)
    }
    fn since(&self, after: u64) -> api::LogsResponse {
        since(after)
    }
    fn client_error(&self, message: &str) -> u64 {
        client_error(message)
    }
}

/// The production source, which continues to write through the installed
/// tracing subscriber and its file/terminal sinks.
pub fn tracing() -> std::sync::Arc<dyn Log> {
    std::sync::Arc::new(Tracing)
}

/// An application-owned log source for a confined desk.
pub struct Memory {
    ring: Recent,
    level: SyncMutex<api::LogLevel>,
    directory: PathBuf,
}

impl Memory {
    /// Start an isolated source at the ordinary INFO threshold.
    pub fn new() -> Self {
        Self {
            ring: Recent::new(),
            level: SyncMutex::new(api::LogLevel::Info),
            directory: PathBuf::from("/livemix-logs"),
        }
    }

    /// Put one deterministic fixture line in this source. Filtered lines have
    /// no sequence because they never reached the client-visible ring.
    pub fn record(&self, level: api::LogLevel, target: &str, message: &str) -> Option<u64> {
        if level > *self.level.lock() {
            return None;
        }
        Some(self.ring.push(now_ms(), level, target, message.to_owned()))
    }
}

impl Default for Memory {
    fn default() -> Self {
        Self::new()
    }
}

impl Log for Memory {
    fn directory(&self) -> Option<PathBuf> {
        Some(self.directory.clone())
    }
    fn set_level(&self, level: Option<api::LogLevel>) {
        *self.level.lock() = level.unwrap_or(api::LogLevel::Info);
    }
    fn since(&self, after: u64) -> api::LogsResponse {
        self.ring.since(after)
    }
    fn client_error(&self, message: &str) -> u64 {
        self.record(api::LogLevel::Error, "web", message)
            .expect("errors pass every log level")
    }
}

#[cfg(test)]
mod memory_tests {
    use super::{Log, Memory};

    #[test]
    fn memories_keep_their_lines_levels_and_error_sequences_apart() {
        let left = Memory::new();
        let right = Memory::new();
        assert_eq!(left.record(api::LogLevel::Info, "left", "one"), Some(1));
        assert!(right.since(0).entries.is_empty());

        left.set_level(Some(api::LogLevel::Warn));
        assert_eq!(left.record(api::LogLevel::Info, "left", "quiet"), None);
        assert_eq!(right.record(api::LogLevel::Info, "right", "two"), Some(1));
        assert_eq!(left.client_error("broken"), 2);
        assert_eq!(right.since(0).entries[0].target, "right");
        assert_eq!(left.since(0).entries[1].message, "broken");
    }
}
