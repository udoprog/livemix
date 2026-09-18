//! The test id audit: no `data-test` literal is written by two different files
//! unless the allowance list says why. The failure it exists for is silent by
//! nature: a bare selector catches whichever of the two is on screen, and
//! nothing goes red until a test has both open at once.
//!
//! The sweep itself is `crates/sweep`, so that the same reading answers here and
//! at `cargo run -p tools -- check-test-ids`. This stays a test because a test
//! is what runs: the tool reports, and reporting is not a gate.

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sweep::TestIds;

    fn test_ids() -> TestIds {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        sweep::check_test_ids(&src).expect("a sweep of the test ids")
    }

    /// **No test id is written by two files the allowance list does not
    /// name.** A component repeating its own id once per row is not a finding;
    /// two components choosing the same word are.
    #[test]
    fn no_test_id_is_written_by_two_files() {
        let report = test_ids();

        let shared = report
            .shared
            .iter()
            .map(|(id, files)| format!("{id} ({})", files.join(", ")))
            .collect::<Vec<_>>();

        assert!(
            shared.is_empty(),
            "test ids more than one file writes: {shared:?} - rename one side, \
             or give the id an entry on the allowance list with a reason",
        );
    }

    /// **And every allowance answers for an id two files still write.** The
    /// list is consulted only for a shared id, so an entry whose sharing ended
    /// never fails anything by itself - it just sits there with a reason
    /// nobody checks.
    #[test]
    fn every_allowance_is_for_a_shared_test_id() {
        let report = test_ids();

        assert!(
            report.unneeded.is_empty(),
            "allowances nothing needs: {:?} - no two files write the id any \
             more, so take the entry off the allowance list",
            report.unneeded,
        );
    }
}
