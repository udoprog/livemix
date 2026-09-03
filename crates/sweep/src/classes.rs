//! The class sweep: nothing the markup writes statically goes unaccounted for -
//! each class literal resolves to a stylesheet rule, a generated name list, or a
//! hook on the allowance list with a written reason. The failure it exists for
//! is silent by nature: a selector stops matching and nothing goes red.
//!
//! The SCSS is read by walking it a character at a time rather than by pattern.
//! Two traps are the reason, and both were found the hard way. A parent has to
//! keep its leading dot, or `&-floating` expanded against `window` yields a bare
//! word no reader looking for `.name` will ever see. And the braces of `#{...}`
//! are not the braces of a rule - counting them as such tears
//! `.window-drag-catcher.window-resizing-#{$edge}` in half at the `{` inside the
//! interpolation, and both halves are nonsense.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};

use crate::sources;

/// Classes with no rule of their own, each standing for a reason written here.
/// It is useful only while it stays short: adding to it is the last resort,
/// after a rule and after deletion. Note the kind that bites - a class with no
/// rule can still be doing work as a selector, so ask whether a test reads it
/// and not only whether a rule styles it.
const ALLOWED: &[(&str, &str)] = &[
    (
        "dsp-health-bar",
        "a test hook: the suite reads it, and the runtime builds its family \
         beside it",
    ),
    (
        "control-menu",
        "a test hook: `menu.control-menu` is how the surface reaches its own \
         menu",
    ),
    (
        "error-box",
        "a test hook: D8's dismissal step reads `.error-box .btn`",
    ),
    (
        "form-actions",
        "the only class on its element (`settings.rs`), so the name is the \
         element's identity rather than a spare word",
    ),
    (
        "demo-band",
        "the only class on its element (`demo.rs`); `.demo-bands` lays the \
         children out from the container",
    ),
    (
        "open",
        "a test hook: `dsp.rs` counts `.expander.open` at 0, 1 and 2",
    ),
    (
        "transfer-level",
        "a test hook: `dynamics.rs`'s BAR reads it, which is why `36a199a4` put \
         it back",
    ),
];

/// Suffixes a mixin paints onto a stem it does not otherwise name, so that
/// `.btn-danger` is accounted for by the rule for `.btn`.
const VARIANTS: [&str; 4] = ["success", "danger", "warning", "primary"];

/// What the class sweep found.
pub struct Classes {
    /// How many distinct classes the markup writes.
    pub written: usize,
    /// How many names the stylesheets account for, rules and generated lists
    /// together.
    pub styled: usize,
    /// The classes nothing accounts for, each with a file that writes it.
    pub unaccounted: Vec<(String, String)>,
}

impl Classes {
    /// Whether the sweep found nothing to answer for.
    pub fn is_clean(&self) -> bool {
        self.unaccounted.is_empty()
    }
}

/// Sweep the classes `src_dir` writes against the stylesheets in `style_dir`.
pub fn check_classes(style_dir: &Path, src_dir: &Path) -> Result<Classes> {
    let stylesheets = stylesheets(style_dir)?;
    let written = written(src_dir)?;

    if written.len() <= 400 {
        bail!(
            "the sweep found {} classes, which means it stopped working rather \
             than that the application stopped writing any",
            written.len(),
        );
    }

    let styled = styled(&stylesheets);
    let generated = generated(&stylesheets)?;
    let count = written.len();

    let unaccounted = written
        .into_iter()
        .filter(|(class, _)| {
            let is_styled = styled.contains(class)
                || generated.contains(class)
                || VARIANTS.iter().any(|variant| {
                    class
                        .strip_suffix(variant)
                        .and_then(|stem| stem.strip_suffix('-'))
                        .is_some_and(|stem| styled.contains(stem))
                });
            let allowed = ALLOWED.iter().any(|(name, _)| name == class);

            !is_styled && !allowed
        })
        .collect::<Vec<_>>();

    Ok(Classes {
        written: count,
        styled: styled.len() + generated.len(),
        unaccounted,
    })
}

/// The stylesheets, each as `(file name, text with comments stripped)`.
fn stylesheets(dir: &Path) -> Result<Vec<(String, String)>> {
    let mut all = Vec::new();

    for (path, text) in sources::files(dir, "scss", false)? {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();

        let text = strip_comments(&text)
            .with_context(|| anyhow!("Reading the selectors in {}", path.display()))?;

        all.push((name, text));
    }

    if all.len() <= 20 {
        bail!(
            "the sweep read {} stylesheets, which means it stopped working \
             rather than that the application stopped having any",
            all.len(),
        );
    }

    Ok(all)
}

fn strip_comments(style: &str) -> Result<String> {
    let mut out = String::with_capacity(style.len());
    let mut rest = style;

    loop {
        let line = rest.find("//");
        let block = rest.find("/*");

        let at = match (line, block) {
            (None, None) => {
                out.push_str(rest);
                return Ok(out);
            }
            (Some(i), None) => i,
            (None, Some(i)) => i,
            (Some(a), Some(b)) => a.min(b),
        };

        out.push_str(&rest[..at]);
        rest = &rest[at..];

        if rest.starts_with("//") {
            let end = rest.find('\n').unwrap_or(rest.len());
            rest = &rest[end..];
        } else {
            let Some(end) = rest.find("*/") else {
                bail!("a block comment is opened and never closed");
            };

            rest = &rest[end + 2..];
        }
    }
}

/// The names behind `@each $name in icons.$names`, `taps.$names` and
/// `flags.$names`, which produce sibling classes the markup writes beside
/// `icon`, `tap` and `flag`.
fn generated(stylesheets: &[(String, String)]) -> Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();

    for (file, text) in stylesheets {
        if !file.ends_with("_generated.scss") {
            continue;
        }

        let Some(list) = text.split("$names: (").nth(1) else {
            bail!("{file} carries no $names list");
        };

        let Some(list) = list.split(')').next() else {
            bail!("{file} leaves its $names list open");
        };

        out.extend(
            list.split(',')
                .map(|name| name.trim().trim_matches('\'').trim_matches('"').to_owned()),
        );
    }

    if out.len() <= 100 {
        bail!(
            "the sweep read {} generated names, which means it stopped working \
             rather than that the application stopped generating any",
            out.len(),
        );
    }

    Ok(out)
}

/// Every `$name: (...)` map or list a stylesheet defines, as its keys. An
/// `@each` walks one of these, so its keys are what `#{$var}` stands for.
fn maps(text: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut rest = text;

    while let Some(i) = rest.find(": (") {
        rest = &rest[i + 3..];
        let Some(end) = rest.find(')') else {
            break;
        };

        for item in rest[..end].split(',') {
            let item = item.split(':').next().unwrap_or_default().trim();
            let item = item.trim_matches('\'').trim_matches('"');

            if !item.is_empty() {
                keys.push(item.to_owned());
            }
        }

        rest = &rest[end..];
    }

    keys
}

/// A `#{$var}` an `@each` binds, masked so it is not read as a brace.
const VAR: char = '\u{1}';

/// Any other `#{...}`, which nothing here resolves; its selector is unread.
const OPAQUE: char = '\u{2}';

/// `text` with every `#{...}` masked to one character. Interpolation braces are
/// not rule braces, and counting them as such tears selectors in half.
fn mask(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(i) = rest.find("#{") {
        out.push_str(&rest[..i]);
        rest = &rest[i + 2..];

        let Some(end) = rest.find('}') else {
            break;
        };

        out.push(if rest[..end].starts_with('$') {
            VAR
        } else {
            OPAQUE
        });
        rest = &rest[end + 1..];
    }

    out.push_str(rest);
    out
}

/// `selector` with every masked `#{$var}` replaced by one key.
fn substitute(selector: &str, key: &str) -> String {
    selector.replace(VAR, key)
}

/// The classes the stylesheet accounts for, read straight off the selectors:
/// literal `.name` tokens, `&` compounds expanded against their parent, and
/// `#{$var}` expanded against the keys of the maps the same file defines. A
/// parent keeps its leading dot so that a nested `&-part` resolves to
/// `.stem-part` rather than to a bare word nothing reads.
fn styled(stylesheets: &[(String, String)]) -> BTreeSet<String> {
    let mut known = BTreeSet::new();

    for (_, text) in stylesheets {
        let keys = maps(text);
        let text = mask(text);
        let mut parents: Vec<String> = Vec::new();
        let mut compound = String::new();

        for c in text.chars() {
            match c {
                '{' => {
                    let group = compound.clone();
                    compound.clear();

                    let mut expanded = String::new();
                    for part in group.split(',') {
                        let part = part.trim();
                        if part.is_empty() {
                            continue;
                        }

                        let parent = parents.last().cloned().unwrap_or_default();
                        let resolved = if part.contains('&') {
                            part.replace('&', &parent)
                        } else {
                            part.to_owned()
                        };

                        let candidates: Vec<String> = if resolved.contains(VAR) {
                            keys.iter().map(|key| substitute(&resolved, key)).collect()
                        } else {
                            vec![resolved.clone()]
                        };

                        for candidate in candidates {
                            if candidate.contains(OPAQUE) {
                                continue;
                            }

                            let mut rest = candidate.as_str();
                            while let Some(i) = rest.find('.') {
                                rest = &rest[i + 1..];
                                let name: String = rest
                                    .chars()
                                    .take_while(|c| c.is_alphanumeric() || *c == '-')
                                    .collect();
                                if !name.is_empty() {
                                    known.insert(name.clone());
                                }
                                rest = &rest[name.len()..];
                            }
                        }

                        if !resolved.contains(OPAQUE) && !resolved.contains(VAR) {
                            expanded = resolved
                                .rsplit(|c: char| c == ' ' || c == '>' || c == '+' || c == '~')
                                .next()
                                .unwrap_or_default()
                                .to_owned();
                        }
                    }

                    parents.push(expanded);
                }
                '}' => {
                    parents.pop();
                    compound.clear();
                }
                ';' => compound.clear(),
                _ => compound.push(c),
            }
        }
    }

    known
}

/// Every class the markup writes statically, with a file that writes it.
/// Reading only whole-literal arguments would miss `x.then_some("name")`, so
/// every string literal in a `classes!` is taken and `keep` throws out what
/// cannot be a class. What is built at runtime is invisible here by
/// construction.
fn written(dir: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();

    for (path, text) in sources::files(dir, "rs", true)? {
        let at = sources::at(&path, dir);

        written_in(&text, &at, &mut out)
            .with_context(|| anyhow!("Reading the classes {} writes", path.display()))?;
    }

    Ok(out)
}

fn written_in(source: &str, at: &str, out: &mut BTreeMap<String, String>) -> Result<()> {
    let mut keep = |text: &str| {
        for token in text.split_whitespace() {
            let token = token.trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
            let plausible = !token.is_empty()
                && token.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && token
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');

            if plausible {
                out.entry(token.to_owned()).or_insert_with(|| at.to_owned());
            }
        }
    };

    let mut rest = source;
    while let Some(i) = rest.find("class=\"") {
        rest = &rest[i + 7..];

        let Some(end) = rest.find('"') else {
            bail!("a class attribute is opened and never closed");
        };

        keep(&rest[..end]);
    }

    let mut rest = source;
    while let Some(i) = rest.find("classes!(") {
        rest = &rest[i + 9..];

        let mut depth = 1usize;
        let end = rest
            .char_indices()
            .find(|(_, c)| match c {
                '(' => {
                    depth += 1;
                    false
                }
                ')' => {
                    depth -= 1;
                    depth == 0
                }
                _ => false,
            })
            .map(|(i, _)| i);

        let Some(end) = end else {
            bail!("a `classes!` invocation is opened and never closed");
        };

        let mut body = &rest[..end];

        while let Some(open) = body.find('"') {
            body = &body[open + 1..];

            let Some(close) = body.find('"') else {
                break;
            };

            keep(&body[..close]);
            body = &body[close + 1..];
        }

        rest = &rest[end..];
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{maps, mask, strip_comments, styled, written_in};

    #[test]
    fn a_nested_selector_keeps_its_parents_dot() {
        let sheet = [(
            "_window.scss".to_owned(),
            ".window { &-floating { color: red; } }".to_owned(),
        )];

        let known = styled(&sheet);

        assert!(known.contains("window"));
        assert!(known.contains("window-floating"));
    }

    /// **An interpolation's braces are not a rule's.** A walk that counts them
    /// tears the selector in half and both halves are nonsense.
    #[test]
    fn an_interpolated_selector_is_expanded_not_split() {
        let sheet = [(
            "_window.scss".to_owned(),
            "$edges: (top, left);\n\
             .window-resizing-#{$edge} { color: red; }"
                .to_owned(),
        )];

        let known = styled(&sheet);

        assert!(known.contains("window-resizing-top"));
        assert!(known.contains("window-resizing-left"));
        assert!(!known.contains("window-resizing-"));
    }

    #[test]
    fn a_map_gives_up_its_keys() {
        assert_eq!(maps("$sizes: (small: 1, large: 2);"), ["small", "large"]);
    }

    #[test]
    fn an_interpolation_is_one_character_wide() {
        assert_eq!(mask(".a-#{$b}-c").chars().count(), ".a--c".len() + 1);
    }

    #[test]
    fn comments_are_taken_out_whole() {
        let stripped = strip_comments(".a { /* .b */ color: red; } // .c\n").expect("a stripping");

        assert!(!stripped.contains(".b"));
        assert!(!stripped.contains(".c"));
        assert!(stripped.contains(".a"));
    }

    /// **An unclosed comment is an error, not a panic**, since this crate is
    /// read by a binary with somewhere to print one.
    #[test]
    fn an_unclosed_comment_is_reported() {
        assert!(strip_comments(".a { /* never closed").is_err());
    }

    #[test]
    fn a_conditional_class_is_read_as_well_as_a_written_one() {
        let mut out = BTreeMap::new();

        written_in(
            "html! { <div class=\"strip strip-wide\">\n\
             <span class={classes!(\"meter\", tall.then_some(\"meter-tall\"))} />\n\
             </div> }",
            "src/demo.rs",
            &mut out,
        )
        .expect("a reading");

        let names = out.keys().map(String::as_str).collect::<Vec<_>>();

        assert_eq!(names, ["meter", "meter-tall", "strip", "strip-wide"]);
        assert_eq!(
            out.get("meter-tall").map(String::as_str),
            Some("src/demo.rs")
        );
    }
}
