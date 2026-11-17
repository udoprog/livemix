//! The class audit: D4's check, kept, and its reverse. Nothing the markup
//! writes statically goes unaccounted for - each class literal resolves to a
//! stylesheet rule, a generated name list, or a hook on the allowance list
//! with a written reason - and nothing a rule styles goes unwritten either: a
//! selector names a class the markup writes, a generated list, an e2e
//! selector, or a hook on its own allowance list. The failure each side
//! exists for is silent by nature: a selector stops matching, or a selector
//! stops being reachable, and nothing goes red either way.
//!
//! The sweep itself is `crates/sweep`, so that the same reading answers here and
//! at `cargo run -p tools -- check-classes`. This stays a test because a test is
//! what runs: the tool reports, and reporting is not a gate.

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use sweep::Classes;

    /// This crate's own directory, taken at compile time rather than from the
    /// working directory: the same sweep is started from the workspace root by
    /// `tools`, and a relative `src` means two different places.
    fn web(part: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(part)
    }

    /// The sweep both directions come from, run once per test rather than
    /// shared: it reads the crate's sources and `crates/e2e` in about the
    /// time an assertion takes, and a shared one would make each test's
    /// failure the other's.
    fn classes() -> Classes {
        sweep::check_classes(&web("style"), &web("src")).expect("a sweep of the classes")
    }

    /// **Every class the markup writes is styled, generated, or on the list.**
    #[test]
    fn every_written_class_is_styled_or_accounted_for() {
        let report = classes();

        let unaccounted = report
            .unaccounted
            .iter()
            .map(|(class, at)| format!("{class} ({at})"))
            .collect::<Vec<_>>();

        assert!(
            unaccounted.is_empty(),
            "classes nothing accounts for: {unaccounted:?} - give one a rule, \
             an entry on the allowance list with a reason, or delete it",
        );
    }

    /// **And every rule that names a class is one the markup writes, a
    /// generated list, e2e, or the list accounts for.** A rule whose last
    /// writer disappeared does not stop matching loudly - it just sits there,
    /// which is exactly how `.midi-filter` and `.card` went unnoticed until a
    /// reading caught both by accident.
    #[test]
    fn every_styled_rule_is_written_or_accounted_for() {
        let report = classes();

        let dead = report
            .dead
            .iter()
            .map(|(selector, at)| format!("{selector} ({at})"))
            .collect::<Vec<_>>();

        assert!(
            dead.is_empty(),
            "rules nothing writes: {dead:?} - give the class a writer, an \
             entry on the allowance list with a reason, or delete the rule",
        );
    }

    /// **And every class a rule names has a writer in this crate.** An e2e
    /// selector keeps a rule from reading as dead, but only markup makes it
    /// match; prints the counts so a handoff can quote them.
    #[test]
    fn every_styled_class_is_written_by_the_markup() {
        let report = classes();

        println!(
            "classes: {} written by the markup, {} styled",
            report.written, report.styled,
        );

        assert!(
            report.e2e_only.is_empty(),
            "classes only an e2e selector keeps: {:?} - give the class a \
             writer the sweep reads, or move the selector to a data-test id",
            report.e2e_only,
        );
    }

    /// **And every allowance answers for a class the markup still writes.**
    /// The list is consulted only for a written class, so an entry whose class
    /// lost its last writer never fails anything by itself - it just sits
    /// there with a reason nobody checks.
    #[test]
    fn every_allowance_is_for_a_written_class() {
        let report = classes();

        assert!(
            report.unneeded.is_empty(),
            "allowances nothing needs: {:?} - nothing writes the class any \
             more, so take the entry off the allowance list",
            report.unneeded,
        );
    }

    /// **And every STYLED_ONLY entry answers for a class a rule still
    /// names.** The list is consulted only inside `dead()` for a class some
    /// rule names, so an entry whose class lost its last rule never fails
    /// anything by itself - it just sits there with a reason nobody checks.
    #[test]
    fn every_styled_only_entry_is_for_a_styled_class() {
        let report = classes();

        assert!(
            report.unstyled.is_empty(),
            "STYLED_ONLY entries nothing styles: {:?} - no rule names the \
             class any more, so take the entry off the STYLED_ONLY list",
            report.unstyled,
        );
    }

    /// **And every STYLED_ONLY entry is still the only reason its class is
    /// accounted for.** An entry whose class the ordinary `written` reading
    /// now reaches directly no longer needs the carve-out.
    #[test]
    fn every_styled_only_entry_is_still_invisible_to_written() {
        let report = classes();

        assert!(
            report.now_written.is_empty(),
            "STYLED_ONLY entries the sweep now sees written: {:?} - the \
             carve-out is redundant, so take the entry off the STYLED_ONLY \
             list",
            report.now_written,
        );
    }
}
