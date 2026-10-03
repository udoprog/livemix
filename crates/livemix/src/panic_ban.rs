//! Enforce the project ban on panicking operations outside tests.

#[cfg(test)]
mod tests {
    const ALLOWED: &[(&str, &str, &str)] = &[
        (
            "shared/shared/state/tracks.rs",
            "Undo::Batch(_) => unreachable!(\"batches are split by apply_undo\"),",
            "The sole caller returns from its Batch arm before calling apply_single_undo.",
        ),
        (
            "mixer/testing.rs",
            "key.parse::<ConfigKey>().expect(\"descriptor key\"),",
            "Test/benchmark fixture keys must be valid ConfigKeys; invalid fixtures must fail loudly.",
        ),
        (
            "mixer/testing.rs",
            ".expect(\"descriptor key\")",
            "Benchmark keys are constructed as band[index].enabled or band[index].gain.",
        ),
        (
            "mixer/testing.rs",
            "Feed::Events(_) if !self.told => panic!(",
            "Test/benchmark transport assertion: consuming MIDI without declaring its format must fail the rig.",
        ),
        (
            "mixer/testing.rs",
            "panic!(\"nothing has been attached to engage or bypass\");",
            "Test/benchmark rig requires an attached plugin before changing its enabled state.",
        ),
        (
            "mixer/testing.rs",
            "panic!(\"nothing has been attached to watch\");",
            "Test/benchmark rig requires an attached plugin before watching it.",
        ),
        (
            "mixer/testing.rs",
            "panic!(\"nothing has been attached to meter\");",
            "Test/benchmark rig requires an attached plugin before reading its meter.",
        ),
    ];

    #[test]
    fn no_panicking_operations_outside_tests() {
        sweep::check_panics(std::path::Path::new("src"), ALLOWED).unwrap();
    }
}
