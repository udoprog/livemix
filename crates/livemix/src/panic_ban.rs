//! `AGENTS.md`'s "Panicking is banned" is a rule nothing checked before this:
//! `clippy::unwrap_used` would say nothing, since `cargo clippy` runs
//! nowhere in this tree, and `cargo test` is what actually runs here.

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// Modules whose *parent* gates them `#[cfg(test)]` (or
    /// `#[cfg(any(test, ...))]`) on the `mod` line, so the file itself never
    /// carries the marker that would exempt it from a per-file scan.
    /// `probe.rs` is the one this bites: read alone it looks like a live
    /// `expect()`, and is not - the whole module only compiles under test.
    const EXEMPT_FILES: &[&str] = &[
        "audio/platform/pipewire/probe.rs",
        "mixer/testing.rs",
        "mixer/tests.rs",
        "peer/testing.rs",
        "network/seeded.rs",
    ];

    /// A panicking-shaped line that stands with a written reason, not a
    /// guess. None yet: A2 cleared the audio path.
    const ALLOWED: &[(&str, &str)] = &[];

    const OPERATIONS: [&str; 6] = [
        ".unwrap()",
        ".expect(",
        "panic!",
        "unreachable!",
        "todo!",
        "unimplemented!",
    ];

    /// Where a file's own test code starts, as a line index: its first
    /// `#[cfg(test)]` (or `#[cfg(any(test, ...))]`) that opens test code
    /// rather than gating a `mod name;` declaration. The difference is a whole
    /// file: `lib.rs` declares `panic_ban` that way near the top, and stopping
    /// there would leave everything below it unread.
    fn test_code_starts_at(lines: &[&str]) -> usize {
        for (index, line) in lines.iter().enumerate() {
            let trimmed = line.trim();

            if !trimmed.starts_with("#[cfg(test)]") && !trimmed.starts_with("#[cfg(any(test") {
                continue;
            }

            let gates_a_declaration = lines[index + 1..]
                .iter()
                .map(|line| line.trim())
                .find(|line| !line.is_empty())
                .is_some_and(|line| line.contains("mod ") && line.ends_with(';'));

            if !gates_a_declaration {
                return index;
            }
        }

        lines.len()
    }

    /// Every panicking-shaped line under `src`, skipping test code: a whole
    /// file on [`EXEMPT_FILES`], or anything from where
    /// [`test_code_starts_at`] says the file's own test code begins.
    fn scan(root: &Path, dir: &Path, scanned: &mut usize, into: &mut Vec<(String, usize, String)>) {
        let entries = std::fs::read_dir(dir).expect("the crate's own sources");

        for entry in entries.flatten() {
            let path = entry.path();

            if path.is_dir() {
                scan(root, &path, scanned, into);
                continue;
            }

            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }

            *scanned += 1;

            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");

            if EXEMPT_FILES.contains(&rel.as_str()) {
                continue;
            }

            let source = std::fs::read_to_string(&path).expect("a source file");
            let lines = source.lines().collect::<Vec<_>>();
            let cut = test_code_starts_at(&lines);

            for (index, line) in lines[..cut].iter().enumerate() {
                let trimmed = line.trim();

                if trimmed.starts_with("//") {
                    continue;
                }

                if OPERATIONS.iter().any(|op| line.contains(op)) {
                    into.push((rel.clone(), index + 1, trimmed.to_owned()));
                }
            }
        }
    }

    /// **What ships does not panic**, checked rather than promised.
    #[test]
    fn no_panicking_operations_outside_tests() {
        let root = PathBuf::from("src");
        let mut scanned = 0;
        let mut hits = Vec::new();
        scan(&root, &root, &mut scanned, &mut hits);

        assert!(
            scanned > 50,
            "the scan found {scanned} source files, which means it stopped \
             working rather than that the crate stopped having any",
        );

        for (file, line, text) in &hits {
            let allowed = ALLOWED.iter().any(|(allowed_file, allowed_text)| {
                *allowed_file == file.as_str() && *allowed_text == text.as_str()
            });

            assert!(
                allowed,
                "{file}:{line} looks like a panic: `{text}`\n\
                 AGENTS.md bans this outside tests. If it is genuinely \
                 unreachable, write the proof beside the call (see \
                 ui/markdown.rs in crates/web) and add it to ALLOWED here \
                 with the same reason.",
            );
        }

        for (allowed_file, allowed_text) in ALLOWED {
            let still_there = hits.iter().any(|(file, _, text)| {
                file.as_str() == *allowed_file && text.as_str() == *allowed_text
            });

            assert!(
                still_there,
                "{allowed_file} no longer shows `{allowed_text}` to the scan, \
                 so its ALLOWED entry stands for nothing. Either the line went \
                 away and the entry should go with it, or the scan stopped \
                 reaching the line, which is the worse of the two and reads \
                 exactly like a pass.",
            );
        }
    }
}
