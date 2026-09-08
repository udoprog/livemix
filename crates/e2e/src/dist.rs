//! The frontend the suite serves, built by the suite rather than by hand.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use tokio::process::Command;

static DIST: OnceLock<PathBuf> = OnceLock::new();

/// The stack rustc needs to compile `web` for wasm. Rustc's own overflow hint
/// asks for less than this and is not enough: a cold build died at 16MiB and
/// the hint in that crash asked for 32MiB, 64MiB got one cold build through
/// and a later one died there too, 128MiB then died in its turn, and this is
/// the value that got through.
const MIN_STACK: usize = 268435456;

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

    let dist = target_dir()?.join("e2e-dist");

    println!("building the frontend into {}", dist.display());

    let stack = min_stack(std::env::var("RUST_MIN_STACK").ok().as_deref());

    let status = Command::new("trunk")
        .current_dir(&root)
        .env("RUST_MIN_STACK", stack.to_string())
        .arg("build")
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

/// The stack to build under: what the environment asked for, but never less
/// than the build is known to need. Trunk's own `cargo build` inherits it.
fn min_stack(asked: Option<&str>) -> usize {
    asked
        .and_then(|asked| asked.trim().parse::<usize>().ok())
        .unwrap_or(0)
        .max(MIN_STACK)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::{MIN_STACK, is_root, min_stack, search};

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

        let manifest_only = at.join("manifest-only");
        fs::create_dir_all(&manifest_only).expect("making a directory");
        fs::write(manifest_only.join("Cargo.toml"), "[package]").expect("writing a manifest");
        assert!(!is_root(&manifest_only));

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

    /// **A cold build gets the stack it needs without being asked for it**,
    /// which is the whole of what this is for: the value rustc suggests when it
    /// overflows is smaller than what this build takes, so a run that trusted
    /// the hint — or set nothing at all — would die in the same place again.
    /// The rung below the floor is derived from it rather than written down, so
    /// raising the floor keeps asking about the value it just left behind.
    #[test]
    fn a_build_that_was_asked_for_nothing_useful_gets_the_floor() {
        assert_eq!(min_stack(None), MIN_STACK);
        assert_eq!(min_stack(Some("16777216")), MIN_STACK);
        assert_eq!(min_stack(Some("67108864")), MIN_STACK);
        assert_eq!(min_stack(Some("134217728")), MIN_STACK);
        assert_eq!(min_stack(Some(&(MIN_STACK / 2).to_string())), MIN_STACK);
        assert_eq!(min_stack(Some("")), MIN_STACK);
        assert_eq!(min_stack(Some("plenty")), MIN_STACK);
    }

    /// A value above the floor is somebody answering a crash of their own, and
    /// lowering it back to the floor would take that answer away. The value is
    /// derived because a literal one goes hollow the day the floor is raised to
    /// meet it: the assertion stays green while asserting nothing the name
    /// promises, since every value is left where it was put once it is the floor.
    #[test]
    fn a_larger_request_is_left_where_it_was_put() {
        let above = MIN_STACK * 2;

        assert_eq!(min_stack(Some(&above.to_string())), above);
        assert_eq!(min_stack(Some(&format!(" {above} "))), above);
    }
}
