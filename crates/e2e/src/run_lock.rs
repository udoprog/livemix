//! One browser run per Git project, including its frontend build and cleanup.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

fn path(root: &Path) -> Result<PathBuf> {
    let output = Command::new("git")
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .context("locating the shared Git directory for the e2e run lock")?;
    ensure!(
        output.status.success(),
        "cannot locate the e2e project's shared Git directory: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let directory = std::str::from_utf8(&output.stdout)
        .context("the shared Git directory is not UTF-8")?
        .trim_end_matches(['\r', '\n']);
    ensure!(
        !directory.is_empty(),
        "Git returned an empty shared directory"
    );
    Ok(Path::new(directory).join("livemix-e2e.lock"))
}

/// Keep the file open until every browser has closed and the report is saved.
/// Never unlink it: a waiter already holds this inode, and replacing it would
/// let a later runner lock a different file. The OS releases ownership even
/// when the runner dies, so the file's continued existence is not a stale lock.
pub(crate) fn acquire(root: &Path) -> Result<File> {
    let path = path(root)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .with_context(|| format!("opening the e2e run lock at {}", path.display()))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            eprintln!(
                "waiting for another e2e runner in this project ({})",
                path.display()
            );
            file.lock()
                .with_context(|| format!("waiting for the e2e run lock at {}", path.display()))?;
        }
        Err(TryLockError::Error(error)) => {
            return Err(error).context("locking the e2e project");
        }
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Stdio};
    use std::time::{Duration, Instant};

    fn git(root: &Path, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    struct Runner(Child);

    impl Drop for Runner {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn child_runner() {
        let Some(root) = std::env::var_os("LIVEMIX_LOCK_TEST_ROOT") else {
            return;
        };
        let _lock = acquire(Path::new(&root)).unwrap();
        std::fs::write(
            std::env::var_os("LIVEMIX_LOCK_TEST_READY").unwrap(),
            "ready",
        )
        .unwrap();
        std::thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn worktrees_share_ownership_and_a_killed_runner_releases_it() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        let linked = temp.path().join("worktree");
        let other = temp.path().join("other");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&other).unwrap();
        git(&root, &["init", "--quiet"]);
        git(
            &root,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "fixture",
            ],
        );
        git(
            &root,
            &[
                "worktree",
                "add",
                "--quiet",
                "--detach",
                linked.to_str().unwrap(),
            ],
        );
        git(&other, &["init", "--quiet"]);
        assert_eq!(path(&root).unwrap(), path(&linked).unwrap());
        assert_ne!(path(&root).unwrap(), path(&other).unwrap());

        let ready = temp.path().join("ready");
        let mut runner = Runner(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "run_lock::tests::child_runner", "--nocapture"])
                .env("LIVEMIX_LOCK_TEST_ROOT", &linked)
                .env("LIVEMIX_LOCK_TEST_READY", &ready)
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready.exists() {
            assert!(
                runner.0.try_wait().unwrap().is_none(),
                "child exited before locking"
            );
            assert!(Instant::now() < deadline, "child never acquired the lock");
            std::thread::sleep(Duration::from_millis(10));
        }

        let probe = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path(&root).unwrap())
            .unwrap();
        assert!(matches!(probe.try_lock(), Err(TryLockError::WouldBlock)));
        let _independent = acquire(&other).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let waiting = std::thread::spawn(move || {
            tx.send(acquire(&root)).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        runner.0.kill().unwrap();
        runner.0.wait().unwrap();
        let lock = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        waiting.join().unwrap();
        assert!(matches!(probe.try_lock(), Err(TryLockError::WouldBlock)));
        drop(lock);
        probe.try_lock().unwrap();
    }
}
