//! The class audit: D4's check, kept. Nothing the markup writes statically goes
//! unaccounted for - each class literal resolves to a stylesheet rule, a
//! generated name list, or a hook on the allowance list with a written reason.
//! The failure it exists for is silent by nature: a selector stops matching and
//! nothing goes red.
//!
//! The sweep itself is `crates/sweep`, so that the same reading answers here and
//! at `cargo run -p tools -- check-classes`. This stays a test because a test is
//! what runs: the tool reports, and reporting is not a gate.

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// This crate's own directory, taken at compile time rather than from the
    /// working directory: the same sweep is started from the workspace root by
    /// `tools`, and a relative `src` means two different places.
    fn web(part: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(part)
    }

    /// **Every class the markup writes is styled, generated, or on the list.**
    #[test]
    fn every_written_class_is_styled_or_accounted_for() {
        let report =
            sweep::check_classes(&web("style"), &web("src")).expect("a sweep of the classes");

        let unaccounted = report
            .unaccounted
            .iter()
            .map(|(class, at)| format!("{class} ({at})"))
            .collect::<Vec<_>>();

        assert!(
            report.is_clean(),
            "classes nothing accounts for: {unaccounted:?} - give one a rule, \
             an entry on the allowance list with a reason, or delete it",
        );
    }
}
