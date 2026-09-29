//! `sandbox.rs` is the one place a directory is derived from the platform, and
//! a confined process is only as confined as that is true. This holds the rest
//! of the crate to it: a new `directories_next` call, or a new read of `HOME`
//! or an `XDG_` variable, anywhere else is a path a test desk would resolve
//! straight to the user's own files.

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// What deriving a directory from the platform looks like in source.
    const REACHES: [&str; 5] = [
        "directories_next",
        "\"HOME\"",
        "\"XDG_",
        "home_dir(",
        "BaseDirs",
    ];

    /// `XDG_` variables that name no directory.
    const NOT_DIRECTORIES: [&str; 1] = ["\"XDG_CURRENT_DESKTOP\""];

    /// The files allowed to say them: the one that resolves, and this one.
    const OWNERS: [&str; 2] = ["sandbox.rs", "sandbox_ban.rs"];

    fn sources(dir: &Path, into: &mut Vec<PathBuf>) {
        let entries = std::fs::read_dir(dir).expect("the crate's own sources");

        for entry in entries.flatten() {
            let path = entry.path();

            if path.is_dir() {
                sources(&path, into);
            } else if path.extension().is_some_and(|e| e == "rs") {
                into.push(path);
            }
        }
    }

    /// **Nothing outside `sandbox.rs` finds a directory for itself.**
    #[test]
    fn only_the_sandbox_resolves_platform_directories() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");

        let mut files = Vec::new();
        sources(&root, &mut files);

        let mut found = Vec::new();

        for path in files {
            let relative = path.strip_prefix(&root).expect("under src");

            if OWNERS.iter().any(|owner| relative == Path::new(owner)) {
                continue;
            }

            let source = std::fs::read_to_string(&path).expect("a source file");

            for (index, line) in source.lines().enumerate() {
                let line_without = NOT_DIRECTORIES
                    .iter()
                    .fold(line.to_owned(), |line, name| line.replace(name, ""));

                if REACHES.iter().any(|reach| line_without.contains(reach)) {
                    found.push(format!(
                        "{}:{}: {}",
                        relative.display(),
                        index + 1,
                        line.trim()
                    ));
                }
            }
        }

        assert!(
            found.is_empty(),
            "resolve these through crate::sandbox instead:\n{}",
            found.join("\n")
        );
    }
}
