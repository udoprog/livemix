//! `AGENTS.md`'s "Panicking is banned" is a rule nothing checked before this:
//! `clippy::unwrap_used` would say nothing, since `cargo clippy` runs
//! nowhere in this tree, and `cargo test` is what actually runs here.

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    /// Modules whose *parent* gates them `#[cfg(test)]` (or
    /// `#[cfg(any(test, ...))]`) on the `mod` line, so the file itself never
    /// carries the marker that would exempt it from a per-file scan, and
    /// [`gated_declaration`]'s one-line lookahead does not see it either --
    /// `mixer/testing.rs` is gated behind an extra `#[allow(dead_code)]`
    /// between the `cfg` and the `mod` line, so nothing short of a person
    /// reading it would catch that it is test-only.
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

    /// The name of the `mod <name>;` that the out-of-line `#[cfg(test)]` (or
    /// `#[cfg(any(test, ...))]`) attribute at `lines[index]` gates, or `None`
    /// if that attribute opens inline test code right there instead of
    /// gating a declaration.
    fn gated_declaration<'a>(lines: &[&'a str], index: usize) -> Option<&'a str> {
        let next = lines[index + 1..]
            .iter()
            .map(|line| line.trim())
            .find(|line| !line.is_empty())?;

        if !next.ends_with(';') {
            return None;
        }

        let name = next.split("mod ").nth(1)?.trim_end_matches(';').trim();

        (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')).then_some(name)
    }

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

            if gated_declaration(lines, index).is_some() {
                continue;
            }

            return index;
        }

        lines.len()
    }

    /// `path`, relative to `root`, with `/` separators regardless of platform.
    fn relative(root: &Path, path: &Path) -> String {
        path.strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// The directory a `mod x;` inside the file at `rel` resolves `x` under:
    /// beside `rel` itself for `mod.rs`/`lib.rs`/`main.rs`, or in a directory
    /// named after `rel`'s own stem otherwise -- `web.rs`'s `mod x;` reaches
    /// `web/x.rs`, exactly like `web/mod.rs`'s would reach `web/x.rs` too.
    fn module_dir(rel: &str) -> String {
        let (dir, file) = rel.rsplit_once('/').unwrap_or(("", rel));
        let stem = file.strip_suffix(".rs").unwrap_or(file);

        if matches!(stem, "mod" | "lib" | "main") {
            dir.to_owned()
        } else {
            join(dir, stem)
        }
    }

    fn join(base: &str, suffix: &str) -> String {
        if base.is_empty() {
            suffix.to_owned()
        } else {
            format!("{base}/{suffix}")
        }
    }

    /// Every `.rs` file under `dir`, walked recursively.
    fn all_source_files(dir: &Path, into: &mut Vec<PathBuf>) {
        let entries = std::fs::read_dir(dir).expect("the crate's own sources");

        for entry in entries.flatten() {
            let path = entry.path();

            if path.is_dir() {
                all_source_files(&path, into);
                continue;
            }

            if path.extension().is_some_and(|e| e == "rs") {
                into.push(path);
            }
        }
    }

    /// Relative paths, and relative directory prefixes, that an out-of-line
    /// `#[cfg(test)] mod x;` somewhere in `files` marks as test-only -- the
    /// declared file (`x.rs`) or, for the `mod.rs` form, everything under
    /// `x/`. A file resolved this way never carries a `#[cfg(test)]` marker
    /// of its own, so nothing short of knowing who declares it would tell a
    /// per-file scan it is test code: `tracks/player/buffered.rs`'s
    /// `#[cfg(test)] mod tests;` is what makes
    /// `tracks/player/buffered/tests.rs` read, alone, as though it shipped.
    fn out_of_line_test_modules(
        root: &Path,
        files: &[PathBuf],
    ) -> (HashSet<String>, HashSet<String>) {
        let mut exempt_files = HashSet::new();
        let mut exempt_dirs = HashSet::new();

        for path in files {
            let rel = relative(root, path);
            let source = std::fs::read_to_string(path).expect("a source file");
            let lines = source.lines().collect::<Vec<_>>();

            for (index, line) in lines.iter().enumerate() {
                let trimmed = line.trim();

                if !trimmed.starts_with("#[cfg(test)]") && !trimmed.starts_with("#[cfg(any(test") {
                    continue;
                }

                let Some(name) = gated_declaration(&lines, index) else {
                    continue;
                };

                let dir = module_dir(&rel);
                exempt_files.insert(join(&dir, &format!("{name}.rs")));
                exempt_dirs.insert(join(&dir, &format!("{name}/")));
            }
        }

        (exempt_files, exempt_dirs)
    }

    /// **What ships does not panic**, checked rather than promised.
    #[test]
    fn no_panicking_operations_outside_tests() {
        let root = PathBuf::from("src");
        let mut files = Vec::new();
        all_source_files(&root, &mut files);

        let (out_of_line_files, out_of_line_dirs) = out_of_line_test_modules(&root, &files);

        let mut scanned = 0;
        let mut hits = Vec::new();

        for path in &files {
            scanned += 1;

            let rel = relative(&root, path);

            if EXEMPT_FILES.contains(&rel.as_str()) {
                continue;
            }

            if out_of_line_files.contains(&rel)
                || out_of_line_dirs
                    .iter()
                    .any(|dir| rel.starts_with(dir.as_str()))
            {
                continue;
            }

            let source = std::fs::read_to_string(path).expect("a source file");
            let lines = source.lines().collect::<Vec<_>>();
            let cut = test_code_starts_at(&lines);

            for (index, line) in lines[..cut].iter().enumerate() {
                let trimmed = line.trim();

                if trimmed.starts_with("//") {
                    continue;
                }

                if OPERATIONS.iter().any(|op| line.contains(op)) {
                    hits.push((rel.clone(), index + 1, trimmed.to_owned()));
                }
            }
        }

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
