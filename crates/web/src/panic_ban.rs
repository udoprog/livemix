//! Enforce the project ban on panicking operations outside tests.

#[cfg(test)]
mod tests {
    const ALLOWED: &[(&str, &str, &str)] = &[
        (
            "main.rs",
            "panic!(\"Failed to set logger: {error:?}\");",
            "runs once before `App` mounts, so there is no live signal or \
             gesture to lose - see the comment above the call",
        ),
        (
            "ui/markdown.rs",
            "unreachable!(\"just pushed a tag\")",
            "proven, not assumed: the line above just pushed exactly this \
             variant and nothing runs between the two - see the comment \
             above the call",
        ),
        (
            "components/eq.rs",
            ".expect(\"equalizer parameter index must name a parameter\")",
            "every index reaching here is bounded by MAX_BANDS, proven not \
             assumed - see the comment above the call",
        ),
        (
            "ui/window/mod.rs",
            ".expect(\"a document\")",
            "WindowManager is mounted in a browser document before either host is requested.",
        ),
        (
            "ui/window/mod.rs",
            ".expect(\"a div element\");",
            "The literal div is a valid HTML element name in the mounted browser document.",
        ),
    ];

    #[test]
    fn no_panicking_operations_outside_tests() {
        sweep::check_panics(std::path::Path::new("src"), ALLOWED).unwrap();
    }
}
