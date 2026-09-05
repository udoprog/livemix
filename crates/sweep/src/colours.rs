//! The colour sweep: no legacy `rgb()` or `rgba()` is handed a colour that
//! stands for a custom property.
//!
//! **The failure is silent, and it is silent twice over.** Almost every
//! `$*-color` in this stylesheet is `var(--the-same-name)`, so Sass writes
//! `rgba(var(--primary-color), 0.35)` straight through without complaint - it
//! has no idea what the custom property will turn out to hold. The browser then
//! substitutes, finds that the legacy comma form of `rgba()` cannot take a hex,
//! and drops the declaration back to the property's initial value. A background
//! goes transparent, a dotted border disappears, and nothing anywhere says so.
//!
//! `theme.alpha()` is the form that works, and it is the form this points at.
//! Fifteen of these were found by hand on 2026-09-04, `::selection` among them -
//! which is why a selection could be made and not seen.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Result, bail};

use crate::classes::stylesheets;

/// What the colour sweep found.
pub struct Colours {
    /// How many `$*` variables were found to stand for a custom property, which
    /// is the set a legacy call must not be handed.
    pub var_backed: usize,
    /// Every legacy call handed one of them: the call as written, and the file
    /// it is in.
    pub legacy: Vec<(String, String)>,
}

impl Colours {
    /// Whether the sweep found nothing to answer for.
    pub fn is_clean(&self) -> bool {
        self.legacy.is_empty()
    }
}

/// Sweep the stylesheets in `style_dir` for a legacy `rgb()`/`rgba()` handed a
/// variable that is a custom property.
pub fn check_colours(style_dir: &Path) -> Result<Colours> {
    let stylesheets = stylesheets(style_dir)?;
    let vars = var_backed(&stylesheets);

    // The guard is here rather than in the caller: a scanner that has quietly
    // stopped scanning finds nothing wrong, which reads exactly like a pass.
    if vars.len() <= 10 {
        bail!(
            "the sweep found {} variables standing for a custom property, which \
             means it stopped working rather than that the stylesheets stopped \
             having any",
            vars.len(),
        );
    }

    let mut legacy = Vec::new();

    for (name, text) in &stylesheets {
        for call in calls(text) {
            if vars.iter().any(|var| mentions(&call, var)) {
                legacy.push((call, name.clone()));
            }
        }
    }

    Ok(Colours {
        var_backed: vars.len(),
        legacy,
    })
}

/// Every `$name` declared as `var(...)`, which is every one a legacy call
/// cannot take.
fn var_backed(stylesheets: &[(String, String)]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();

    for (_, text) in stylesheets {
        let bytes = text.as_bytes();
        let mut at = 0;

        while let Some(start) = text[at..].find('$') {
            let start = at + start;
            let mut end = start + 1;

            while end < bytes.len() && is_name(bytes[end]) {
                end += 1;
            }

            at = end;

            let name = &text[start + 1..end];

            if name.is_empty() {
                continue;
            }

            // A declaration, not a use: the name, a colon, and `var(` for what
            // it stands for.
            let rest = text[end..].trim_start();

            let Some(rest) = rest.strip_prefix(':') else {
                continue;
            };

            if rest.trim_start().starts_with("var(") {
                found.insert(name.to_owned());
            }
        }
    }

    found
}

/// Every legacy `rgb()`/`rgba()` call in one stylesheet, as written.
fn calls(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;

    while at < bytes.len() {
        let Some(next) = text[at..].find("rgb") else {
            break;
        };

        let start = at + next;
        at = start + 3;

        // `to-rgba(` and `$rgb-mix` are not this function being called.
        if start > 0 && is_name(bytes[start - 1]) {
            continue;
        }

        let open = match text[at..].strip_prefix("a(") {
            Some(_) => at + 2,
            None => match text[at..].strip_prefix('(') {
                Some(_) => at + 1,
                None => continue,
            },
        };

        let Some(close) = balanced(text, open) else {
            continue;
        };

        found.push(text[start..close].to_owned());
        at = close;
    }

    found
}

/// Where the argument list opened at `from` closes, counting the parentheses
/// inside it: `rgba(mix($a, $b), 0.5)` is one call and not two.
fn balanced(text: &str, from: usize) -> Option<usize> {
    let mut depth = 1usize;

    for (offset, c) in text[from..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;

                if depth == 0 {
                    return Some(from + offset + 1);
                }
            }
            _ => {}
        }
    }

    None
}

/// Whether `call` names the variable `var`, as a whole name rather than as the
/// start of a longer one: `$primary-color` is not `$primary-color-dim`.
fn mentions(call: &str, var: &str) -> bool {
    let needle = format!("${var}");
    let bytes = call.as_bytes();
    let mut at = 0;

    while let Some(next) = call[at..].find(&needle) {
        let start = at + next;
        let end = start + needle.len();
        at = end;

        if end == bytes.len() || !is_name(bytes[end]) {
            return true;
        }
    }

    false
}

/// Whether a byte can stand inside a Sass name.
fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

#[cfg(test)]
mod tests {
    use super::{calls, mentions, var_backed};

    fn sheet(text: &str) -> Vec<(String, String)> {
        vec![("_test.scss".to_owned(), text.to_owned())]
    }

    /// **A declaration is told from a use.** `$primary-color: var(--primary)`
    /// declares one; `color: $primary-color` merely reads it, and reading a
    /// name is not what makes it var-backed.
    #[test]
    fn only_a_declaration_naming_var_is_collected() {
        let found = var_backed(&sheet(
            "$primary-color: var(--primary-color);\n\
             $light-color: #ffffff;\n\
             .a { color: $primary-color; }\n\
             $spaced-color : var(--spaced);\n",
        ));

        assert!(found.contains("primary-color"));
        assert!(found.contains("spaced-color"));
        assert!(!found.contains("light-color"));
        assert_eq!(found.len(), 2);
    }

    /// **A call is read to its own closing bracket.** A nested call inside the
    /// arguments closes a bracket that is not this one, and a reader counting
    /// the first `)` would cut the call in half and miss what came after.
    #[test]
    fn a_call_is_read_past_the_brackets_inside_it() {
        let found = calls("a { color: rgba(mix($a, $b), 0.5); background: rgb($c); }");

        assert_eq!(found, ["rgba(mix($a, $b), 0.5)", "rgb($c)"]);
    }

    /// A name that merely begins another name is not that name, and a function
    /// whose own name ends in `rgb` is not this one.
    #[test]
    fn a_longer_name_is_a_different_name() {
        assert!(mentions("rgba($primary-color, 0.5)", "primary-color"));
        assert!(!mentions("rgba($primary-color-dim, 0.5)", "primary-color"));
        assert!(calls("a { color: to-rgba($x); }").is_empty());
    }
}
