//! The importance sweep: no declaration is `!important` except the ones that
//! stop motion for someone who asked the system for less of it.
//!
//! An `!important` hover once sat in the shared button and block looks, so
//! every press hovered to the same grey whatever its own rule said - a remove
//! press never turned red, a coloured picker lost its colour - and components
//! answered with `!important`s of their own. It also inverts cascade layers,
//! so one left behind would outrank every layer above its own.

use anyhow::{Result, bail};

use std::path::Path;

use crate::classes::stylesheets;

/// The media query whose block may use `!important`: it has to beat every
/// animation and transition in the stylesheet, wherever it is declared.
const REDUCED_MOTION: &str = "prefers-reduced-motion";

/// What the importance sweep found.
pub struct Importance {
    /// How many `!important`s stand inside a reduced-motion block, which is
    /// where they are allowed.
    pub allowed: usize,
    /// Every other `!important`: the declaration, and the file it is in.
    pub forced: Vec<(String, String)>,
}

impl Importance {
    /// Whether the sweep found nothing to answer for.
    pub fn is_clean(&self) -> bool {
        self.forced.is_empty()
    }
}

/// Sweep the stylesheets in `style_dir` for an `!important` outside a
/// reduced-motion block.
pub fn check_importance(style_dir: &Path) -> Result<Importance> {
    let mut allowed = 0;
    let mut forced = Vec::new();

    for (name, text) in stylesheets(style_dir)? {
        for (declaration, reduced) in important(&text) {
            if reduced {
                allowed += 1;
            } else {
                forced.push((declaration, name.clone()));
            }
        }
    }

    // The reduced-motion block's own `!important`s are the guard: a scanner
    // that has stopped finding them has stopped finding anything.
    if allowed == 0 {
        bail!(
            "the sweep found no !important inside a reduced-motion block, which \
             means it stopped working rather than that the stylesheet stopped \
             stopping motion",
        );
    }

    Ok(Importance { allowed, forced })
}

/// Every `!important` declaration in `text`, and whether it stands inside a
/// reduced-motion block.
fn important(text: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut headers: Vec<String> = Vec::new();
    let mut pending = String::new();

    for c in text.chars() {
        match c {
            '{' => {
                headers.push(std::mem::take(&mut pending));
            }
            '}' => {
                headers.pop();
                pending.clear();
            }
            ';' => {
                let declaration = std::mem::take(&mut pending);

                if declaration.contains("!important") {
                    let reduced = headers.iter().any(|h| h.contains(REDUCED_MOTION));
                    out.push((declaration.trim().to_owned(), reduced));
                }
            }
            c => pending.push(c),
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::important;

    #[test]
    fn only_a_reduced_motion_block_is_allowed() {
        let text = "a { b: c !important; }\n\
                    @media (prefers-reduced-motion: reduce) { * { d: e !important; } }\n\
                    f { &:hover { g: h !important; } }";

        let found = important(text);

        assert_eq!(
            found,
            vec![
                ("b: c !important".to_owned(), false),
                ("d: e !important".to_owned(), true),
                ("g: h !important".to_owned(), false),
            ]
        );
    }
}
