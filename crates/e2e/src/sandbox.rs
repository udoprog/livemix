//! **The directory a run's desks are confined to**, and the check that they
//! left it as they found it.
//!
//! Every desk the suite starts runs in this process, so confining the process
//! once confines all of them: see `livemix::sandbox`. The root is made fresh
//! under the build's own target directory, per process, so two runs in one
//! worktree never share it. The desks keep their takes and their database in
//! memory, so nothing is written under it at all; the one thing put there is
//! the log folder, which the harness makes so the Logs window offers it.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// A run's sandbox, and what was in it before any desk started.
pub(crate) struct Sandbox {
    root: PathBuf,
    before: BTreeSet<PathBuf>,
}

impl Sandbox {
    /// Make the root, confine this process to it, and write down what is there.
    pub(crate) fn enter() -> Result<Self> {
        let root = crate::dist::target_dir()?
            .join("e2e-sandbox")
            .join(std::process::id().to_string());

        if root.exists() {
            fs::remove_dir_all(&root)
                .with_context(|| format!("clearing a stale sandbox at {}", root.display()))?;
        }

        fs::create_dir_all(&root)
            .with_context(|| format!("making the sandbox at {}", root.display()))?;

        let root = root
            .canonicalize()
            .with_context(|| format!("resolving the sandbox at {}", root.display()))?;

        livemix::sandbox::confine(&root)?;

        if let Some(logs) = livemix::logging::directory() {
            fs::create_dir_all(&logs)
                .with_context(|| format!("making the log folder at {}", logs.display()))?;
        }

        let before = entries(&root)?;

        tracing::info!("Desks are confined to {}", root.display());

        Ok(Self { root, before })
    }

    /// **Fail loudly if anything was written into the sandbox**, and remove it
    /// if nothing was. A sandbox with something new in it is kept, so what
    /// wrote there can be read off what it left.
    pub(crate) fn finish(self) -> Result<()> {
        let after = entries(&self.root)?;
        let new = after.difference(&self.before).collect::<Vec<_>>();

        if !new.is_empty() {
            let listed = new
                .iter()
                .map(|path| format!("    {}", path.display()))
                .collect::<Vec<_>>()
                .join("\n");

            bail!(
                "a desk wrote into its sandbox, which a desk on memory never should; \
                 kept at {} for reading:\n{listed}",
                self.root.display()
            );
        }

        fs::remove_dir_all(&self.root)
            .with_context(|| format!("removing the sandbox at {}", self.root.display()))
    }
}

/// Every path under `root`, directories included.
fn entries(root: &Path) -> Result<BTreeSet<PathBuf>> {
    let mut found = BTreeSet::new();
    let mut pending = vec![root.to_owned()];

    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))? {
            let path = entry?.path();

            if path.is_dir() {
                pending.push(path.clone());
            }

            found.insert(path);
        }
    }

    Ok(found)
}

/// Fail the test a desk escaped its sandbox in, naming what it reached for.
///
/// Tests run side by side at `--parallel` above one, and the escapes are one
/// list for the process, so one can land on the sibling of the test that
/// caused it. Either way the run fails and the escape is named.
pub(crate) fn escapes() -> Result<()> {
    let escapes = livemix::sandbox::take_escapes();

    if escapes.is_empty() {
        return Ok(());
    }

    bail!(
        "a desk reached outside its sandbox:\n{}",
        escapes
            .iter()
            .map(|escape| format!("    {escape}"))
            .collect::<Vec<_>>()
            .join("\n")
    )
}
