//! The colour audit: no legacy `rgb()` or `rgba()` is handed one of this
//! stylesheet's colours, almost all of which stand for a custom property.
//!
//! The sweep itself is `crates/sweep`, so the same reading answers here and at
//! `cargo run -p tools -- check-classes`. This stays a test because a test is
//! what runs: the tool reports, and reporting is not a gate.

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// **A colour standing for a custom property cannot go through legacy
    /// `rgba()`.** Sass writes the call through untouched, the browser
    /// substitutes, finds the comma form cannot take a hex, and falls back to
    /// the property's initial value — a transparent background or a border
    /// that is simply not there, with nothing said anywhere. `theme.alpha()` is
    /// the form that works.
    #[test]
    fn no_colour_is_handed_to_a_legacy_rgb() {
        let style = Path::new(env!("CARGO_MANIFEST_DIR")).join("style");
        let report = sweep::check_colours(&style).expect("a sweep of the colours");

        let legacy = report
            .legacy
            .iter()
            .map(|(call, at)| format!("{call} ({at})"))
            .collect::<Vec<_>>();

        assert!(
            legacy.is_empty(),
            "legacy colour calls handed a variable that is a custom property: \
             {legacy:?} - use theme.alpha() instead",
        );
    }
}
