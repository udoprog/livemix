//! The duplicate-rule sweep: no stylesheet declares the same selector in two
//! top-level rules.
//!
//! A second block for a selector already ruled higher up the same file wins
//! wherever the two disagree, so the first reads as live while doing nothing:
//! `.matrix-filter` kept a whole active look that a later block replaced, and
//! two unrelated elements shared `.tracks-editor-take` without either knowing.
//! A selector list counts as one selector, so a list sharing declarations
//! beside a rule of one of its members' own is not a duplicate.

use anyhow::{Result, bail};

use std::collections::BTreeMap;
use std::path::Path;

use crate::classes::stylesheets;

/// What the duplicate-rule sweep found.
pub struct Duplicates {
    /// How many top-level rules the sweep read.
    pub rules: usize,
    /// Every selector declared by more than one top-level rule of a file: the
    /// selector, the file, and how many rules declare it.
    pub repeated: Vec<(String, String, usize)>,
}

impl Duplicates {
    /// Whether the sweep found nothing to answer for.
    pub fn is_clean(&self) -> bool {
        self.repeated.is_empty()
    }
}

/// Sweep the stylesheets in `style_dir` for a selector two top-level rules of
/// one file declare.
pub fn check_duplicates(style_dir: &Path) -> Result<Duplicates> {
    let mut rules = 0;
    let mut repeated = Vec::new();

    for (name, text) in stylesheets(style_dir)? {
        let mut counts = BTreeMap::<String, usize>::new();

        for selector in top_level(&text) {
            rules += 1;
            *counts.entry(selector).or_default() += 1;
        }

        for (selector, count) in counts {
            if count > 1 {
                repeated.push((selector, name.clone(), count));
            }
        }
    }

    // The stylesheets hold a thousand rules; a reading that found a handful
    // has stopped reading rather than found a tidy stylesheet.
    if rules < 500 {
        bail!(
            "the sweep read {rules} top-level rules, which means it stopped \
             working rather than that the stylesheets lost their rules",
        );
    }

    Ok(Duplicates { rules, repeated })
}

/// The selector of every top-level rule in `text`, normalized so that spacing
/// and the order of a selector list do not tell two rules apart. At-rules
/// (`@mixin`, `@media`, ...) are not rules of their own here; a file's
/// `@layer` block is the file's top level.
fn top_level(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut layers = 0usize;
    let mut interpolation = 0usize;
    let mut pending = String::new();
    let mut previous = None;

    for c in text.chars() {
        match c {
            '{' if previous == Some('#') => {
                interpolation += 1;
                pending.push(c);
            }
            '}' if interpolation > 0 => {
                interpolation -= 1;
                pending.push(c);
            }
            '{' => {
                let header = std::mem::take(&mut pending);
                let header = header.trim();

                if depth == layers && header.starts_with("@layer") {
                    layers += 1;
                } else if depth == layers && !header.is_empty() && !header.starts_with('@') {
                    out.push(normalize(header));
                }

                depth += 1;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                layers = layers.min(depth);
                pending.clear();
            }
            ';' => {
                pending.clear();
            }
            c => pending.push(c),
        }

        previous = Some(c);
    }

    out
}

/// One selector list, each member's whitespace collapsed and the members
/// sorted.
fn normalize(header: &str) -> String {
    let mut members = header
        .split(',')
        .map(|member| member.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>();

    members.sort();
    members.join(", ")
}

#[cfg(test)]
mod tests {
    use super::top_level;

    #[test]
    fn only_top_level_rules_are_read() {
        let text = ".a { b: c; &:hover { d: e; } }\n\
                    @media (x) { .a { f: g; } }\n\
                    .b-#{$name}, .a { h: #{$i}; }\n\
                    .a\n{ j: k; }";

        assert_eq!(top_level(text), vec![".a", ".a, .b-#{$name}", ".a"],);
    }

    #[test]
    fn a_layer_block_is_the_top_level() {
        let text = "@layer x {\n.a { &:hover { d: e; } }\n@media (x) { .a { f: g; } }\n.a { h: i; }\n}\n.b { j: k; }";

        assert_eq!(top_level(text), vec![".a", ".a", ".b"]);
    }
}
