//! Which commit livemix was built from, asked of the local repository.
//!
//! Only the raw facts are emitted here. Composing them into the reading
//! `--version` prints is the library's job, because a build script has no test
//! target and every case of that reading is worth a test.

use std::path::Path;
use std::process::Command;

/// A path this crate does not contain. Cargo counts a `rerun-if-changed` path
/// that does not exist as changed, which is how this script comes to run on
/// every build -- and it has to, because `LIVEMIX_MODIFIED` describes the whole
/// working tree and no set of watched paths can name every file whose edit
/// would change it. Running every build is cheap: two git commands, and Cargo
/// compares what is emitted below, so nothing recompiles until one of them
/// actually differs.
const EVERY_BUILD: &str = "every-build";

fn main() {
    // Its existence would silently freeze the reading, which is the one way
    // this can go quietly wrong, so it says so rather than going quiet.
    if Path::new(EVERY_BUILD).exists() {
        println!(
            "cargo::warning=crates/buildinfo/{EVERY_BUILD} exists, so --version \
             will report the commit this was first built at and then stop \
             moving; delete it"
        );
    }

    println!("cargo::rerun-if-changed={EVERY_BUILD}");

    // Both are local reads. Nothing here contacts a remote.
    let commit = git(&["rev-parse", "--short=12", "HEAD"]).unwrap_or_default();

    // A tree with no commit cannot differ from one, and asking anyway would
    // report the emptiness of `git status` in a directory that is not a
    // repository as a clean build.
    let modified = !commit.is_empty()
        && git(&["status", "--porcelain", "--untracked-files=no"])
            .is_some_and(|status| !status.is_empty());

    println!("cargo::rustc-env=LIVEMIX_COMMIT={commit}");
    println!("cargo::rustc-env=LIVEMIX_MODIFIED={}", u8::from(modified));
}

/// Ask the repository this crate sits in. `None` where there is nothing to ask
/// -- a build from a tarball has no repository, and a machine building one need
/// not have git installed at all -- which is a reading livemix does without,
/// never a build that fails.
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;

    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
