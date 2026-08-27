//! The frontend the suite serves, built by the suite rather than by hand.
//!
//! ## Why not the embedded bundle
//!
//! livemix's `bundle` feature embeds `crates/web/dist` through `rust-embed`,
//! which names that path in an attribute — so it is fixed at compile time and
//! shared by everything. Two consequences, both of which this exists to end: a
//! release build serves whatever happened to be in that directory when the
//! server was linked, so seeing a frontend change meant rebuilding livemix as
//! well as running `trunk build`; and every run read the developer's own working
//! `dist`, so a test could pass against a frontend nobody had built from the
//! code under test. The server takes `--serve <dir>`
//! ([`livemix::Application::with_serve_dir`]) now, so the suite builds its own
//! and points every session at it.
//!
//! ## Once, before anything runs
//!
//! [`build`] is called once by the runner, ahead of the first test, and every
//! session is then handed [`dist`]. It used to be lazy — behind a `OnceCell` the
//! first session to ask would trip — which was the only way to do it while cargo
//! was compiling a binary per test file, and is one more thing to reason about
//! now that the suite is one binary with one entrypoint. A build somebody is
//! waiting on is also a build worth seeing happen, rather than one that appears
//! to be the first test being slow.
//!
//! ## In release
//!
//! Not to be thorough about what is shipped, but because it is **what the tests
//! wait for**: a debug wasm build is several times slower to instantiate and
//! several times slower to run, and every test here begins by waiting for a page
//! to come up and then repeats an observation until it agrees. The build itself
//! is the expensive half of the trade and it is paid once, into a directory
//! cargo already caches.
//!
//! ## Why not a temporary directory
//!
//! Because the point is to be *distinct from* `crates/web/dist` — nothing the
//! suite serves should be anything a hand put there — not to be gone afterwards.
//! One directory beside the build it came from, rewritten in place, is cached
//! between runs and is `cargo clean`'s to remove.
//!
//! Setting `E2E_DIST` to a directory skips the build entirely and serves that
//! instead, which is how to iterate on one failing test against a frontend
//! already built.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use tokio::process::Command;

static DIST: OnceLock<PathBuf> = OnceLock::new();

/// Where this suite's frontend is.
///
/// Panics if [`build`] has not run, which is a runner that has been rearranged
/// without reading this: the build is not something to discover halfway through
/// a test.
pub(crate) fn dist() -> Result<&'static Path> {
    let dist = DIST
        .get()
        .context("the frontend has not been built; see `dist::build`")?;

    Ok(dist.as_path())
}

/// Build the frontend, once, for the whole run.
pub(crate) async fn build() -> Result<()> {
    if DIST.get().is_some() {
        return Ok(());
    }

    let dist = resolve().await?;
    let _ = DIST.set(dist);
    Ok(())
}

/// The build's own target directory, which is where everything the suite leaves
/// behind goes.
///
/// Asked of cargo rather than resolved from the current directory: a test
/// binary's is the *crate* it belongs to, not the workspace, so `./target` from
/// here is a second target directory beside the real one that nothing cleans.
pub(crate) fn target_dir() -> Result<PathBuf> {
    if let Some(target) = std::env::var_os("CARGO_TARGET_DIR") {
        return Ok(PathBuf::from(target));
    }

    Ok(workspace_root()?.join("target"))
}

/// The workspace root, which is where `Trunk.toml` is and what trunk resolves
/// every path in it against.
///
/// Two levels up from this crate, and taken from cargo rather than from the
/// current directory, which is the crate under test for `cargo test -p e2e` and
/// the root for `cargo test --workspace`.
///
/// **Read at runtime rather than baked in with `env!`.** A compiled-in path is
/// the path this crate had when the test binary was last *built*, and cargo
/// does not rebuild one whose sources have not changed — so after a worktree is
/// renamed, a cached binary looks for the built frontend in a tree that no
/// longer exists. Taking it from cargo is still right; taking it from the
/// cargo that *built* this rather than the cargo that *ran* it is not.
///
/// Here rather than beside each caller because [`crate::fetch`] wants the same
/// answer for the cached driver, and two copies of this would be two places to
/// remember when the fallback changes.
pub(crate) fn workspace_root() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
        if let Some(root) = Path::new(&dir).parent().and_then(Path::parent) {
            return Ok(root.to_owned());
        }
    }

    // Run outside cargo, so there is no manifest dir to work back from.
    let from = std::env::current_dir().context("locating the current directory")?;

    search(&from).with_context(|| {
        format!(
            "locating the workspace root from {} — run under cargo, or from inside the workspace",
            from.display()
        )
    })
}

/// The fallback itself: the nearest enclosing directory that looks like the
/// root, starting at `from` and walking upwards.
///
/// **Split out from [`workspace_root`] so that it can be tested at all.** What
/// is left up there is two lines of environment; everything with an answer worth
/// checking is here, and here it takes its starting point as an argument. The
/// alternative — a test that removes `CARGO_MANIFEST_DIR` and calls the whole
/// thing — mutates process-wide state in a runner that is threaded, which makes
/// it a test that must be the only one of its kind and silently wrong the day
/// somebody adds a second. See `crates/e2e/tests/e2e/logs.rs` for what living
/// with that constraint actually costs.
///
/// `from` itself counts, since [`Path::ancestors`] begins there: a tool run from
/// the root is at the root.
fn search(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|dir| is_root(dir))
        .map(Path::to_owned)
}

/// Whether this directory is the workspace root.
///
/// The workspace manifest *beside the crates it names*, rather than either
/// alone: a `Cargo.toml` on its own is every crate in the tree, and a `crates`
/// directory on its own is a name common enough to meet by accident on the way
/// up.
///
/// `Trunk.toml` sits here too and is the weaker marker — a tree can be checked
/// out without it having ever been built.
fn is_root(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file() && dir.join("crates").is_dir()
}

async fn resolve() -> Result<PathBuf> {
    if let Some(given) = std::env::var_os("E2E_DIST") {
        let given = PathBuf::from(given);

        if !given.join("index.html").is_file() {
            bail!(
                "E2E_DIST is set to {}, which holds no index.html",
                given.display()
            );
        }

        println!("serving the frontend from {}", given.display());
        return Ok(given);
    }

    let root = workspace_root()?;

    // Beside everything else built here, so it is `cargo clean`'s to remove and
    // nobody has to know it exists.
    let dist = target_dir()?.join("e2e-dist");

    println!("building the frontend into {}", dist.display());

    let status = Command::new("trunk")
        .current_dir(&root)
        .arg("build")
        // See this module's own documentation: this is what the tests spend
        // their time waiting for, not what they are checking.
        .arg("--release")
        .arg("--dist")
        .arg(&dist)
        .status()
        .await
        .context("running `trunk build`, is trunk installed?")?;

    if !status.success() {
        bail!("`trunk build` failed: {status}");
    }

    Ok(dist)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::{is_root, search};

    /// A tree shaped like the workspace: the manifest beside the crates it
    /// names, and a crate nested under them.
    fn workspace(at: &Path) {
        fs::write(at.join("Cargo.toml"), "[workspace]").expect("writing the manifest");
        fs::create_dir_all(at.join("crates/e2e/src")).expect("making the crates");
    }

    /// **The fallback finds the root from inside a crate**, which is the whole
    /// of what it is for: a binary run outside cargo has no manifest dir to work
    /// back from, and the directory it was started in is the only clue left.
    #[test]
    fn the_root_is_found_from_somewhere_under_it() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let at = dir.path();

        workspace(at);

        assert_eq!(search(&at.join("crates/e2e/src")).as_deref(), Some(at));

        // **A crate deeper than two levels finds it too.** That is the case the
        // `CARGO_MANIFEST_DIR` shortcut above gets wrong by construction — it
        // goes up exactly twice — and it is right about every member today only
        // because every member sits at `crates/<name>`. The walk does not have
        // to know that.
        let deep = at.join("crates/pod/macros/src");
        fs::create_dir_all(&deep).expect("making a nested crate");
        assert_eq!(search(&deep).as_deref(), Some(at));
    }

    /// The root is its own answer, since a walk begins where it is standing. A
    /// tool run from the top of the tree has not failed to find it.
    #[test]
    fn the_root_is_found_from_the_root() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let at = dir.path();

        workspace(at);

        assert_eq!(search(at).as_deref(), Some(at));
    }

    /// **Nothing found is an answer rather than a panic**, because the caller
    /// has a sentence to say about it — the one naming the directory it started
    /// from and what to do instead. A walk that reached the filesystem root and
    /// unwrapped would take that sentence away.
    #[test]
    fn somewhere_outside_a_workspace_finds_nothing() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let at = dir.path();

        fs::create_dir_all(at.join("elsewhere")).expect("making a directory");

        assert_eq!(search(&at.join("elsewhere")), None);
    }

    /// **Both halves of the marker are required.** Either alone is something a
    /// walk meets on the way up by accident: every crate in the tree has a
    /// `Cargo.toml`, so a crate directory would answer for the workspace, and
    /// `crates` is a common enough name to belong to somebody else entirely.
    #[test]
    fn one_half_of_the_marker_is_not_the_root() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let at = dir.path();

        // A crate: a manifest, and no `crates` beside it.
        let manifest_only = at.join("manifest-only");
        fs::create_dir_all(&manifest_only).expect("making a directory");
        fs::write(manifest_only.join("Cargo.toml"), "[package]").expect("writing a manifest");
        assert!(!is_root(&manifest_only));

        // And the other way about.
        let crates_only = at.join("crates-only");
        fs::create_dir_all(crates_only.join("crates")).expect("making a directory");
        assert!(!is_root(&crates_only));
    }

    /// A `Cargo.toml` that is a *directory* is not a manifest, and a `crates`
    /// that is a file is not the crates. Cheap to get wrong with an `exists`
    /// call, and the sort of tree a half-finished checkout leaves behind.
    #[test]
    fn the_marker_is_a_file_beside_a_directory_and_not_either_reversed() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let at = dir.path();

        fs::create_dir_all(at.join("Cargo.toml")).expect("making a directory");
        fs::write(at.join("crates"), "not a directory").expect("writing a file");

        assert!(!is_root(at));
    }
}
