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
//! ## Why not a temporary directory
//!
//! Because there is no such thing as "this run" to hang one off. Cargo compiles
//! `tests/*.rs` into one binary each — eight of them here — so a directory made
//! by a `static` in this file is per *process*, and eight of them are made. Worse,
//! a `static` is never dropped, so the guard that would remove one never runs:
//! it is 28 MB of `/tmp` per test file per run, accumulating until the machine is
//! rebooted.
//!
//! So it is one directory beside the build it came from, rewritten in place. It
//! is still distinct from `crates/web/dist`, which was the thing that mattered —
//! nothing the suite serves is anything a hand put there.
//!
//! ## Once per binary
//!
//! Tests within one binary share a process and run concurrently, so the build is
//! behind a [`OnceCell`]: the first session to ask runs `trunk`, and the rest
//! wait on that same build rather than starting a second into the same
//! directory. It is an async cell because the wait is on a subprocess, and
//! blocking a runtime thread for a wasm build would stall every other test's
//! server.
//!
//! Cargo runs the test *binaries* one after another, so the eight builds do not
//! overlap. Each is a no-op `cargo build` plus a copy, since the expensive part
//! lives in the shared target directory and is incremental. A runner that runs
//! binaries concurrently (`cargo nextest`) would have them writing one directory
//! at once; set `E2E_DIST` there.
//!
//! Setting `E2E_DIST` to a directory skips the build entirely and serves that
//! instead, which is also how to iterate on one failing test against a frontend
//! already built.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use tokio::process::Command;
use tokio::sync::OnceCell;

static DIST: OnceCell<PathBuf> = OnceCell::const_new();

/// Where this suite's frontend is, building it if nothing has yet.
pub(crate) async fn dist() -> Result<&'static Path> {
    let dist = DIST.get_or_try_init(build).await?;
    Ok(dist.as_path())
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
fn workspace_root() -> Result<PathBuf> {
    Ok(Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .context("locating the workspace root")?
        .to_owned())
}

async fn build() -> Result<PathBuf> {
    if let Some(given) = std::env::var_os("E2E_DIST") {
        let given = PathBuf::from(given);

        if !given.join("index.html").is_file() {
            bail!(
                "E2E_DIST is set to {}, which holds no index.html",
                given.display()
            );
        }

        tracing::debug!(dist = %given.display(), "serving the frontend named by E2E_DIST");
        return Ok(given);
    }

    let root = workspace_root()?;

    // Beside everything else built here, so it is `cargo clean`'s to remove and
    // nobody has to know it exists.
    let dist = target_dir()?.join("e2e-dist");

    tracing::debug!(dist = %dist.display(), "building the frontend");

    let status = Command::new("trunk")
        .current_dir(&root)
        .arg("build")
        .arg("--dist")
        .arg(&dist)
        .status()
        .await
        .context("running `trunk build` — is trunk installed?")?;

    if !status.success() {
        bail!("`trunk build` failed: {status}");
    }

    Ok(dist)
}
