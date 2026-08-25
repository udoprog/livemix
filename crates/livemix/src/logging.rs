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

use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;

use anyhow::{Context, Result};
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::writer::{BoxMakeWriter, MakeWriterExt};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The file the run in progress writes to.
const CURRENT: &str = "livemix.log";

/// The environment variable that says what to log.
const FILTER: &str = "RUST_LOG";

/// What is logged when nothing says otherwise.
const DEFAULT: LevelFilter = LevelFilter::INFO;

/// How many previous runs are kept beside it.
///
/// Enough that "it happened a couple of restarts ago" is still answerable, and
/// few enough that the directory stays something a person can look at. A run's
/// log is a few tens of kilobytes at the default level.
const KEEP: usize = 5;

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
    // quieter.
    let installed = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(writer)
        .with_max_level(LevelFilter::TRACE)
        .finish()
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

/// What this run logs, from [`FILTER`] where it says and [`DEFAULT`] otherwise.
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
fn filter() -> Targets {
    parse(env::var(FILTER).ok().as_deref())
}

/// [`filter`] with the variable handed to it, which is what the tests can ask.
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

    use super::{CURRENT, KEEP, parse, previous, rotate};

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
}
