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

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use tracing_subscriber::fmt::writer::{BoxMakeWriter, MakeWriterExt};

/// The file the run in progress writes to.
const CURRENT: &str = "livemix.log";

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
    let installed = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(writer)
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

    use super::{CURRENT, KEEP, previous, rotate};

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
