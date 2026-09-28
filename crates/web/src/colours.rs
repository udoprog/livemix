//! The colour audit: no legacy `rgb()` or `rgba()` is handed one of this
//! stylesheet's colours, almost all of which stand for a custom property - and
//! no declaration is `!important` outside the reduced-motion block.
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

    /// **Nothing is `!important` but the reduced-motion block.** An important
    /// hover in the shared press looks turned every press the same grey,
    /// whatever its own rule said, and it outranks any cascade layer above it.
    #[test]
    fn nothing_is_important_but_reduced_motion() {
        let style = Path::new(env!("CARGO_MANIFEST_DIR")).join("style");
        let report = sweep::check_importance(&style).expect("a sweep of !important");

        let forced = report
            .forced
            .iter()
            .map(|(declaration, at)| format!("{declaration} ({at})"))
            .collect::<Vec<_>>();

        assert!(
            forced.is_empty(),
            "!important outside the reduced-motion block: {forced:?} - give the \
             rule the weight it needs instead",
        );
    }
}
