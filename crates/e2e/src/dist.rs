//! The frontend the suite serves, built by the suite rather than by hand.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use tokio::process::Command;

static DIST: OnceLock<PathBuf> = OnceLock::new();

/// Where this suite's frontend is.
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
pub(crate) fn target_dir() -> Result<PathBuf> {
    if let Some(target) = std::env::var_os("CARGO_TARGET_DIR") {
        return Ok(PathBuf::from(target));
    }

    Ok(workspace_root()?.join("target"))
}

/// The workspace root, which is where `Trunk.toml` is and what trunk resolves
/// every path in it against.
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
fn search(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|dir| is_root(dir))
        .map(Path::to_owned)
}

/// Whether this directory is the workspace root.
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
