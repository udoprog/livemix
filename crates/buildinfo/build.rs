//! Which commit livemix was built from, asked of the local repository.
//!
//! Only the raw facts are emitted here. Composing them into the reading
//! `--version` prints is the library's job, because a build script has no test
//! target and every case of that reading is worth a test.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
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

    watch_git_state();
}

/// Reruns only when something that feeds the two facts above can have
/// changed: HEAD, the ref it names (loose or packed), and the index. A
/// tarball, or a machine with no git, has none of these and gets no
/// `rerun-if-changed` lines at all -- Cargo then falls back to its default
/// of rerunning only when this crate's own files change, which is what kept
/// that case building before this function existed.
///
/// `LIVEMIX_MODIFIED` can lag an unstaged edit to a tracked file until the
/// index is touched (`git add`, a checkout, a commit): closing that gap
/// would mean watching every file in the working tree, which is the
/// rerun-on-every-build cost this function replaces, so the lag is accepted
/// instead.
fn watch_git_state() {
    if let Some(head) = git_path("HEAD") {
        rerun_if_exists(&head);
    }

    // A worktree's HEAD is its own file, but the ref it names, and any
    // packed-refs, live in the repository's shared git dir; `--git-path`
    // resolves both correctly rather than assuming `.git` is a directory.
    if let Some(ref_name) = git(&["symbolic-ref", "--quiet", "HEAD"]) {
        if let Some(loose) = git_path(&ref_name) {
            rerun_if_exists(&loose);
        }
        if let Some(packed) = git_path("packed-refs") {
            rerun_if_exists(&packed);
        }
    }

    if let Some(index) = git_path("index") {
        rerun_if_exists(&index);
    }
}

/// Emits `rerun-if-changed` only for a path that exists: Cargo treats a
/// missing one as perpetually changed, which is the every-build bug this
/// script is fixing, so an absent file (a repository with no packed-refs,
/// say) is left unwatched rather than watched-and-always-stale.
fn rerun_if_exists(path: &Path) {
    if path.exists() {
        println!("cargo::rerun-if-changed={}", path.display());
    }
}

/// Asks git to resolve a path inside its own git dir, correct in a worktree
/// where `.git` is a file rather than a directory.
fn git_path(path: &str) -> Option<PathBuf> {
    git(&["rev-parse", "--git-path", path]).map(PathBuf::from)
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
