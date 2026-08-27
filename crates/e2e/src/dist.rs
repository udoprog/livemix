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

    // Run outside cargo, so there is no manifest dir to work back from. Find
    // the root by what is in it instead: the workspace manifest beside the
    // crates it names. `Trunk.toml` sits here too, but it is the weaker marker
    // — a tree can be checked out without it having ever been built.
    let from = std::env::current_dir().context("locating the current directory")?;

    for candidate in from.ancestors() {
        if candidate.join("Cargo.toml").is_file() && candidate.join("crates").is_dir() {
            return Ok(candidate.to_owned());
        }
    }

    bail!(
        "locating the workspace root from {} — run under cargo, or from inside the workspace",
        from.display()
    )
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
