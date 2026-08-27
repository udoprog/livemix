//! Where livemix's log goes, and how to find it afterwards.
//!
//! **A log that only exists in a terminal is a log a desktop launch does not
//! have.** livemix is normally started by the session rather than from a prompt,
//! and on Windows a GUI build has no console attached at all — so stderr, which
//! was the only place any of this went, is nowhere. What is left when something
//! goes wrong is a mixer that misbehaved and nothing at all to read about it.
//!
//! So every run writes a file, on every platform, whether or not there is also a
//! terminal to print to. The terminal is the addition: where there is one it
//! still gets the same lines, so running livemix from a prompt is unchanged.
//!
//! # One file per run, and the last few kept
//!
//! The interesting run is almost always the one that just ended — livemix
//! crashed, or the audio dropped out, and it has since been started again to ask
//! about it. A single file appended to forever would have the answer buried
//! under everything since; a file per run named by the clock would be a
//! directory nobody ever cleans out. So the current run is always
//! [`CURRENT`], and starting a run pushes the previous one down to `livemix.1.log`
//! and so on, dropping whatever falls off the end. See [`rotate`].
//!
//! # And the tail of it, without a filesystem
//!
//! A file is only readable by somebody who can reach the machine's filesystem,
//! which on Windows means going and finding it, and over the network means not
//! at all. So the last [`KEEP_LINES`] lines are also kept in memory
//! ([`RECENT`]), where the websocket can hand them to a page — see
//! [`api::LogsRequest`] for why they are asked for rather than pushed.
//!
//! **The ring is the file's tail and not a second log.** It is filled from the
//! same events, past the same filter, so a line that is not in the file is not
//! here either; what it cannot do is go back further than the run's last few
//! hundred lines, which is exactly what [`api::LogsResponse::missed`] says out
//! loud.
//!
//! # And the filter moves, because the run being asked about is already going
//!
//! [`FILTER`] is read once, before there is a database to read anything else
//! from, so for a long time it was the *only* answer: a mixer that had started
//! misbehaving could be turned up to `debug` by stopping it, setting a variable
//! and starting it again — which throws away the run the question was about.
//! The log window's level picker looked like the way to do it and was not: it
//! filtered lines out of a ring nothing had put `debug` into, so turning it *up*
//! showed nothing and turning it down was the only direction that did anything.
//!
//! So the filter is installed behind a [`reload::Layer`], and
//! [`set_level`] swaps it — from `api::ServerConfig::level`, which is
//! where the answer is stored and therefore what a restart reads back. One
//! filter still, in one place, gating the file, the terminal and the ring
//! together; what changed is that it is no longer decided once.
//!
//! **A level set here is a floor and not a replacement.** Whatever `RUST_LOG`
//! named per target it still names: somebody who launched with
//! `livemix::audio=trace` and then asks the window for `warn` gets a quiet log
//! with the backend still in it, which is what both of those instructions meant.
//! See [`targets`].
//!
//! And it is a floor for livemix rather than for everything livemix is built
//! out of: [`QUIET`] holds a handful of dependencies where they were, so that
//! turning the mixer up does not answer with somebody else's connection pool.
//!
//! **It reaches the audio thread, and that is the price of it.** See
//! [`Collector`].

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
///
/// **Turning livemix up must not mean turning the transport up.** These crates
/// answer at `debug` in volumes that have nothing to do with the mixer — a line
/// per pooled HTTP connection, a line per websocket frame — and a run at `debug`
/// without this is nine parts plumbing to one part livemix. The [`KEEP_LINES`]
/// ring is the sharp end of it: the answer somebody turned the level up to read
/// rolls out of it while they are reading, buried under traffic about the socket
/// carrying the page they are reading it on.
///
/// `musli_web` is the one that is livemix's own wire rather than somebody's
/// library, and it is here for the same reason and a worse case: it writes a
/// line per broadcast, so an idle mixer with one browser open fills the whole
/// ring in half a minute without anything having happened.
///
/// It is a floor for these targets and not a ceiling, and it is applied *under*
/// [`FILTER`]: `RUST_LOG=musli_web=trace` still means exactly what it says.
/// Somebody debugging the transport is asking for this on purpose, and asking
/// for it names it.
const QUIET: [&str; 6] = [
    "hyper",
    "hyper_util",
    "h2",
    "tungstenite",
    "thirtyfour",
    "musli_web",
];

/// How many previous runs are kept beside it.
///
/// Enough that "it happened a couple of restarts ago" is still answerable, and
/// few enough that the directory stays something a person can look at. A run's
/// log is a few tens of kilobytes at the default level.
const KEEP: usize = 5;

/// How many lines of the run in progress are kept in memory for a page to read.
///
/// Bounded because everything livemix holds is; see the root `AGENTS.md`. A line
/// is a couple of hundred bytes with its target and its message, so this is
/// about half a megabyte at worst and rather less in practice — the price of a
/// mixer that can be asked what it has been saying without anybody finding a
/// filesystem.
///
/// Enough to cover a start-up and whatever went wrong after it. A reader who
/// needs further back than this has the file, and the page says so.
const KEEP_LINES: usize = 2000;

/// The tail of this run, as the pages read it.
///
/// One ring for the process because there is one subscriber for the process:
/// this is the subscriber's storage, not a mixer's, and a `livemix` linked into
/// something that runs several (the browser suite does) still logs through one
/// `tracing` install.
static RECENT: Recent = Recent::new();

/// How to put a new filter in force, with the subscriber it belongs to erased.
///
/// A `reload::Handle` carries the whole subscriber type as a parameter — here
/// `Layered<Targets, Layered<Collector, FmtSubscriber<…>>>`, and something else
/// again in the browser suite, which builds its own. Neither is a type a static
/// can name, and naming one of them would tie this to the shape of that
/// subscriber besides. A closure that has swallowed the handle is the same
/// operation with the parameter gone.
///
/// `OnceLock` and therefore **first one wins**, which is the right way round:
/// there is one subscriber per process, and the process that has already
/// installed one (the browser suite) is the one whose filter is live. A
/// [`init`] arriving afterwards fails `try_init` and would otherwise leave a
/// handle here pointing at a layer nothing is asking.
static RELOAD: OnceLock<Box<dyn Fn(Targets) + Send + Sync>> = OnceLock::new();

/// Where livemix writes its logs, or `None` where this user has no data
/// directory to write them in.
///
/// A directory rather than a file, because that is what is offered to the tray
/// menu and the settings page: what is wanted there is the *previous* runs as
/// much as this one, and those are siblings.
pub fn directory() -> Option<PathBuf> {
    let dirs = directories_next::ProjectDirs::from("se", "tedro", "livemix")?;
    Some(dirs.data_local_dir().join("logs"))
}

/// Start logging, and say where the file went.
///
/// `None` means there is no file — no data directory, or one that could not be
/// written — in which case the terminal is all there is and livemix runs anyway.
/// **Never an error**: a mixer that refused to start because it could not open a
/// log file would be trading the whole feature for the diagnostics about it.
pub fn init() -> Option<PathBuf> {
    let writer = match file_writer() {
        Ok(Some((dir, file))) => {
            let file = Mutex::new(file);

            // Teed rather than chosen between. A build with a console still
            // wants its output there, and one without simply writes into a
            // handle nothing is reading — which costs a failed write per line
            // and no correctness at all.
            Some((dir, BoxMakeWriter::new(file.and(std::io::stderr))))
        }
        Ok(None) => None,
        Err(error) => {
            // Reported through the subscriber that is about to be installed, so
            // this lands in the terminal where there is one. Where there is not,
            // it is genuinely lost — which is the situation being reported.
            eprintln!("Could not open a log file: {error:#}");
            None
        }
    };

    let (dir, writer) = match writer {
        Some((dir, writer)) => (Some(dir), writer),
        None => (None, BoxMakeWriter::new(std::io::stderr)),
    };

    // ANSI off unconditionally, rather than only for the file: the two writers
    // share one formatter, so colour would either be absent from the terminal or
    // present in the file as escape sequences a reader has to look past.
    //
    // `TRACE` here is not the level anything is logged at — `filter` below is
    // that. It is the formatter being told to stop deciding, so that what the
    // filter lets through is what gets written; left at its default the
    // formatter clamps at `INFO` first and `RUST_LOG` can only ever make a run
    // quieter. That clamp is fixed at startup, which is the other reason it has
    // to be off: a filter that can be turned up later cannot be sitting under a
    // formatter that decided months ago it would never print `debug`.
    //
    // The ring goes *under* the filter and beside the formatter, so the tail a
    // page reads is the tail of the file rather than a second answer: one
    // `RUST_LOG`, one set of events, two places they land.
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
        // Something else got there first, which in practice is a test harness.
        // Not worth failing over, and not worth claiming a file for either.
        return None;
    }

    if let Some(dir) = &dir {
        tracing::info!("Logging to {}", dir.join(CURRENT).display());
    }

    dir
}

/// The layer that keeps the tail, for a subscriber somebody else is building.
///
/// The browser suite is the caller: it installs a subscriber of its own, and
/// without this the pages it drives would be looking at a log nothing had
/// written to. Handed out rather than installed here because there is one
/// subscriber per process and the suite already owns it.
pub fn collector<S>() -> impl Layer<S>
where
    S: Subscriber,
{
    Collector
}

/// The layer that decides what is written at all, and the one thing here that
/// can be changed while the mixer runs.
///
/// Handed out for the reason [`collector`] is — the browser suite builds its own
/// subscriber and has to be able to put this in it, or the window under test
/// would be looking at a filter nothing could move. **Both callers want it in
/// the same place**: outermost, so that one answer gates the file, the terminal
/// and the ring together rather than each of them separately.
///
/// Registers the handle [`set_level`] swaps through; see [`RELOAD`] for why that
/// is a closure and why the first caller is the one that keeps it.
pub fn filter<S>() -> impl Layer<S>
where
    S: Subscriber + 'static,
{
    // Nothing stored is what this starts as, and it has to be: the database the
    // stored level lives in is opened well after the subscriber, and a start-up
    // that could not log until it had read a setting about logging would have
    // nowhere to report a database it could not open.
    let (layer, handle) = reload::Layer::new(targets(None));

    _ = RELOAD.set(Box::new(move |next| {
        // The one failure worth naming is the subscriber having been dropped,
        // which cannot happen to an installed one. Reported to nobody because
        // there is nobody to report to: this *is* the logging.
        _ = handle.reload(next);
    }));

    layer
}

/// Put a stored level in force, now, for the file, the terminal and the ring.
///
/// `None` is nobody having said, which hands the run back to [`FILTER`] and
/// [`DEFAULT`] — the same three-state answer `api::ServerConfig::level` holds,
/// and the reason it is an `Option` there.
///
/// Called twice by a normal run and neither time is redundant: once by `main`
/// as soon as the database has been read, so that a mixer starts at the level it
/// was left at, and again by `shared::Shared::set_config` whenever a browser
/// writes the row. The second is the point of the whole thing — **the run being
/// asked about is the run already going**, and a level that waited for a restart
/// would be answered by throwing the question away.
///
/// Silently nothing before a subscriber exists, which is a test that never
/// installed one rather than a mixer: there is no filter to move, and refusing
/// would only mean a caller having to know that.
pub fn set_level(level: Option<api::LogLevel>) {
    let Some(reload) = RELOAD.get() else {
        return;
    };

    reload(targets(level));
}

/// Every kept line after `after`, and what is no longer there to be kept.
///
/// `after` is a sequence rather than a time; see [`api::LogEntry::seq`].
pub fn since(after: u64) -> api::LogsResponse {
    RECENT.since(after)
}

/// See [`RECENT`]. A ring of the last [`KEEP_LINES`] lines, and the count that
/// numbers them.
struct Recent {
    inner: SyncMutex<Ring>,
}

struct Ring {
    lines: VecDeque<api::LogEntry>,
    /// The sequence the next line will take, counting from one — so `0` is a
    /// sequence no line has and what "everything you have" is asked with.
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

    fn push(&self, at: u64, level: api::LogLevel, target: &str, message: String) {
        let mut ring = self.inner.lock();

        let seq = ring.next;
        ring.next = seq.wrapping_add(1);

        // Before the push rather than after, so the deque never holds more than
        // it is allowed to and never grows past the capacity it settles at.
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
    }

    fn since(&self, after: u64) -> api::LogsResponse {
        let ring = self.inner.lock();

        // The oldest line still kept. `next` counts from one and `lines` is a
        // contiguous run ending just before it, so this is arithmetic rather
        // than a look.
        let oldest = ring.next.saturating_sub(ring.lines.len() as u64);

        api::LogsResponse {
            entries: ring
                .lines
                .iter()
                .filter(|entry| entry.seq > after)
                .cloned()
                .collect(),
            // Every sequence after the one asked about that is older than the
            // oldest line left — which for `after = 0` is everything this run
            // has already rotated out.
            missed: oldest.saturating_sub(after.saturating_add(1)),
            next: ring.next,
        }
    }
}

/// The [`Layer`] that puts an event in [`RECENT`].
///
/// It allocates and takes a lock, which is everything the audio thread may not
/// do — and the audio thread does log, at `debug`, when a cycle goes wrong. At
/// [`DEFAULT`] the filter above this layer refuses those events before either of
/// us is reached, which is why a plain run never pays for this at all.
///
/// **Below `info` it is reached, and that is a real cost rather than an
/// oversight.** It was always reachable — `RUST_LOG=debug` has always meant an
/// audio thread writing to a file through a `Mutex` — and what [`set_level`]
/// changed is who can do it and how easily: a picker in a window rather than a
/// variable set before start-up. That is the whole point of the feature (the run
/// worth turning up is the one already going) and it is not free, so the window
/// offering it says so rather than letting somebody discover it as an xrun. The
/// alternative was a level picker that only ever went quieter, which is what was
/// there and what nobody could use.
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

        RECENT.push(
            now_ms(),
            level_of(*metadata.level()),
            metadata.target(),
            line.finish(),
        );
    }
}

/// What one event *said*, gathered the way the formatter writes it: the message
/// first, and whatever fields came with it after.
///
/// Fields rather than the message alone because half of what livemix logs
/// carries its subject in one — a port, an endpoint, a period — and a tail
/// showing "Refused" with no field is a line that answers nothing.
#[derive(Default)]
struct Line {
    message: String,
    fields: String,
}

impl Line {
    /// One field, however it arrived. The two `Visit` methods below differ only
    /// in how they render a value, so the rule about *where it goes* is written
    /// once — which is also what makes it something a test can call.
    ///
    /// `message` is the field a `tracing::info!("…")` writes its text into, and
    /// it is the only one not written as `name=value`.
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
///
/// The two sets are the same five words; what differs is that
/// [`api::LogLevel`] orders them by severity. See it for why.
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
///
/// A clock that reports itself as before the epoch answers zero rather than
/// refusing the line: the line is the point, and a timestamp is what is beside
/// it.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

/// What this run logs: [`FILTER`] where it says, [`DEFAULT`] otherwise, and
/// `level` over the top of both where somebody has stored one.
///
/// **A stored level replaces the floor and leaves the rest of the variable
/// standing.** `RUST_LOG=livemix::audio=trace` names two things — turn the
/// backend right up, leave everything else alone — and only the second of them
/// is what a picker in a window is answering. Overwriting the whole filter would
/// mean a browser asking for `warn` silently switching the backend off, which is
/// not what either instruction said. It is the same rule the variable's own
/// reading already follows, said from the other side; see below.
///
/// Three answers in one, then, and they are applied in the order of how
/// deliberately they were given: the floor, then [`QUIET`] over it, then
/// whatever [`FILTER`] named explicitly over both.
///

/// **Nothing read the variable before this.** `fmt().try_init()` on the
/// *builder* installs the formatter's own level and stops there — it is the
/// free `fmt::try_init()` that consults the environment, and livemix has to
/// build its own subscriber to tee the file and the terminal. So every
/// `tracing::debug!` in the tree, the seventeen in the WASAPI backend among
/// them, was unreachable by any means: no flag, no setting, no variable.
///
/// [`Targets`] rather than `EnvFilter`, which would be a feature to turn on and
/// a pile of dependencies to go with it. It parses the same
/// `target=level` list, which is what anybody reaching for this types; what it
/// does not do is filter on span fields, and nothing here has ever asked to.
///
/// **A target named without a level of its own leaves the rest at [`DEFAULT`]
/// rather than silencing it**, which is the one place this departs from the
/// usual reading of the variable, and deliberately. Asking for the audio
/// backend in more detail is asking for an addition; the alternative is that
/// `RUST_LOG=livemix::audio=debug` writes a log with the backend in it and no
/// record of what the rest of the mixer was doing at the time, which is not what
/// anybody typing it wanted. Say `off` — or any bare level — to set the floor
/// deliberately, and that is taken as given.
fn targets(level: Option<api::LogLevel>) -> Targets {
    over(env::var(FILTER).ok().as_deref(), level)
}

/// [`targets`] with the variable handed to it, which is what the tests can ask.
///
/// A seam rather than a convenience: this is where the two instructions meet,
/// and it is the one part of the arrangement that has an answer worth asserting
/// on without a subscriber, an environment or a running mixer.
fn over(value: Option<&str>, level: Option<api::LogLevel>) -> Targets {
    let named = parse(value);

    // The floor: what was stored if anything was, and otherwise whatever the
    // variable settled on — which `parse` has already defaulted for us.
    let default = match level {
        Some(level) => floor(level),
        None => named.default_level().unwrap_or(DEFAULT),
    };

    let mut targets = Targets::new().with_default(default);

    // **Never louder than the floor already is.** A floor of `warn` is somebody
    // asking for quiet, and a pin that read `info` would answer it by making
    // these five targets the noisiest thing in the log. `min` is in verbosity,
    // which is the order `LevelFilter` has.
    for target in QUIET {
        targets = targets.with_target(target, default.min(DEFAULT));
    }

    // Last, so it wins over both: a target somebody named on the command line is
    // a target somebody named, and that includes naming one of the five above.
    targets.with_targets(named.iter())
}

/// One wire level as the floor a [`Targets`] is built with.
///
/// The inverse of [`level_of`], and between them the only two places the five
/// words are matched up: everywhere else a level travels as itself.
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
///
/// `None` is the variable being unset, and an unreadable one — a value that is
/// not UTF-8 — is the same answer for the same reason: nothing was said that can
/// be acted on.
fn parse(value: Option<&str>) -> Targets {
    let Some(value) = value else {
        return Targets::new().with_default(DEFAULT);
    };

    let targets = match Targets::from_str(value) {
        Ok(targets) => targets,
        Err(error) => {
            // Before the subscriber exists, so this cannot go through it. A run
            // that logs at the default is better than one that refuses to start
            // over a typo in a diagnostic.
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
///
/// `Ok(None)` is the one case that is not a failure: a user with no data
/// directory at all.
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
///
/// Walked from the back so that each rename lands on a name that has just been
/// vacated; going forwards would overwrite `livemix.2.log` with `livemix.1.log`
/// and then find nothing left to move.
///
/// Nothing here is checked. A rename that fails leaves an older run where it was
/// and costs a name at the bottom of the pile, which is not a reason to refuse to
/// log the run that is starting.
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

        // The line the "Clock ahead" report is read from lives a module below
        // the one that was named, and prefixes are how targets nest.
        assert!(filter.would_enable("livemix::audio::platform::windows", &Level::DEBUG));

        // Everything else, still there and still at the default.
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

        // And it composes with a target, which is the shape somebody debugging
        // one thing and wanting nothing else types.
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

        // And it goes the other way too, which is the direction that already
        // half worked — by hiding lines rather than by not writing them.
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

        // The floor moved, which is what was asked for.
        assert!(filter.would_enable("livemix::web", &Level::WARN));
        assert!(!filter.would_enable("livemix::web", &Level::INFO));

        // And the target named on the command line is still named.
        assert!(filter.would_enable("livemix::audio", &Level::TRACE));

        // The same the other way round: a floor raised past a target's own level
        // does not pull that target up with it, because the target has an answer
        // of its own and it was given deliberately.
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

        // What was asked for.
        assert!(filter.would_enable("livemix::audio", &Level::TRACE));

        // And what was not.
        assert!(!filter.would_enable("hyper_util::client::legacy::pool", &Level::DEBUG));
        assert!(!filter.would_enable("tungstenite::protocol", &Level::DEBUG));

        // The worst of them: a line per broadcast, which an idle mixer with one
        // browser open writes often enough to empty the ring on its own.
        assert!(!filter.would_enable("musli_web::ws", &Level::DEBUG));

        // Still heard from when they have something serious to say, which is the
        // difference between holding a target down and switching it off.
        assert!(filter.would_enable("hyper_util::client::legacy::pool", &Level::INFO));

        // **Naming one of them is asking for it**, and that has to win: it is
        // the whole way to debug the transport.
        let asked = over(Some("tungstenite=trace"), Some(api::LogLevel::Debug));
        assert!(asked.would_enable("tungstenite::protocol", &Level::TRACE));

        // And a floor set quieter than the pin is not loudened by it: somebody
        // who asked for warnings only is not asking for these at `info`.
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

        // The one that fell off the end is gone rather than left behind under a
        // name nothing will ever move again.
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

        // A second in which nothing was logged, which is most of them.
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

        // A client that fell behind is told how far, rather than being handed a
        // run of lines that does not continue the one it holds.
        assert_eq!(recent.since(1).missed, over - 1);

        // And one that did not is told nothing was lost, even though the ring
        // has rolled plenty.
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

        // An event with no message at all is its fields, rather than an empty
        // row with a timestamp on it.
        let mut bare = Line::default();
        bare.record("port", format_args!("{}", 7));
        bare.record("channel", format_args!("{}", 1));

        assert_eq!(bare.finish(), "port=7 channel=1");
    }
}
