//! The test id sweep: no `data-test` literal is written by two different files,
//! unless the allowance list says why. A component repeating its own id once per
//! row is how a list is found and is never a finding; two components that happen
//! to pick the same word are, because a bare `[data-test='...']` selector then
//! catches whichever of the two is open, and nothing goes red until a test is
//! written that has both on screen.
//!
//! The sources are read as tokens rather than as text, so a comment naming an id
//! is not a write of it and a `#[cfg(test)]` module's fixtures are not either.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};

use crate::sources;

/// Ids that more than one file writes on purpose, each with exactly the files
/// allowed to write it and the reason. It is useful only while it stays short:
/// renaming one side is the first answer, and this is the last.
const SHARED: &[(&str, &[&str], &str)] = &[
    (
        "select-option",
        &[
            "src/components/choice_bar.rs",
            "src/components/select.rs",
            "src/components/tap_select.rs",
        ],
        "a ChoiceBar is a Select with its answers standing on the row, and each \
         answer stays a select-option carrying its Choice::key so that a test \
         presses one exactly as it presses the other (see ChoiceBar's own doc); \
         a TapSetSelect's ticks are the same tap picker's answers, ticked rather \
         than picked",
    ),
    (
        "mute",
        &["src/components/strip.rs", "src/components/tracks/lane.rs"],
        "the same switch on a mixer strip and on a track's lane head, named for \
         what it does wherever it stands; every selector scopes it by the strip, \
         lane head or note editor it sits in",
    ),
    (
        "solo",
        &["src/components/strip.rs", "src/components/tracks/lane.rs"],
        "the same switch on a mixer strip and on a track's lane head, like mute",
    ),
];

/// Calls whose second argument is a test id: `Block::new(purpose, test, title)`
/// and the two `components/tracks.rs` wrappers that forward it unchanged.
const CALLS: [&str; 2] = ["menu_item", "menu_block"];

/// What the test id sweep found.
pub struct TestIds {
    /// How many distinct ids the sources write.
    pub written: usize,
    /// How many places write one, the same id counted once per place.
    pub writes: usize,
    /// Ids more than one file writes that the allowance list does not answer
    /// for, each with every file that writes it. An allowed id written by a
    /// set of files other than the one its entry names is here too.
    pub shared: Vec<(String, Vec<String>)>,
    /// Allowances nothing needs: an entry whose id fewer than two files still
    /// write. The list is consulted only for a shared id, so once the sharing
    /// ends the entry and its reason are all that is left, and nothing else
    /// would say so.
    pub unneeded: Vec<String>,
}

impl TestIds {
    /// Whether the sweep found nothing to answer for.
    pub fn is_clean(&self) -> bool {
        self.shared.is_empty() && self.unneeded.is_empty()
    }
}

/// Sweep every test id the sources under `src_dir` write for one written by
/// more than one file.
pub fn check_test_ids(src_dir: &Path) -> Result<TestIds> {
    let mut by_id = BTreeMap::<String, BTreeSet<String>>::new();
    let mut writes = 0;

    for (path, text) in sources::files(src_dir, "rs", true)? {
        let at = sources::at(&path, src_dir);
        let ids = ids_in(&text).map_err(|error| anyhow!("Reading {at}: {error}"))?;
        writes += ids.len();

        for id in ids {
            by_id.entry(id).or_default().insert(at.clone());
        }
    }

    if by_id.len() <= 400 {
        bail!(
            "the sweep found {} test ids, which means it stopped working rather \
             than that the application stopped writing any",
            by_id.len(),
        );
    }

    let shared = by_id
        .iter()
        .filter(|(id, files)| {
            if files.len() < 2 {
                return false;
            }

            !SHARED.iter().any(|(name, allowed, _)| {
                name == id
                    && files
                        .iter()
                        .eq(allowed.iter().copied().collect::<BTreeSet<_>>())
            })
        })
        .map(|(id, files)| (id.clone(), files.iter().cloned().collect()))
        .collect();

    let unneeded = SHARED
        .iter()
        .filter(|(id, _, _)| by_id.get(*id).is_none_or(|files| files.len() < 2))
        .map(|(id, _, _)| (*id).to_owned())
        .collect();

    Ok(TestIds {
        written: by_id.len(),
        writes,
        shared,
        unneeded,
    })
}

/// Every test id `source` writes as a literal, once per place: a `data-test`
/// attribute, a `test` or `*_test` prop or field, a sockel `testid` or
/// `*_testid` prop, a `let test` binding, and the second argument of
/// `Block::new` and its wrappers in [`CALLS`].
fn ids_in(source: &str) -> Result<Vec<String>> {
    let tokens = source
        .parse::<TokenStream>()
        .map_err(|error| anyhow!("{error}"))?;
    let mut out = Vec::new();
    walk(tokens, &mut out);
    Ok(out)
}

fn walk(stream: TokenStream, out: &mut Vec<String>) {
    let tokens = stream.into_iter().collect::<Vec<_>>();
    let mut index = 0;

    while index < tokens.len() {
        if is_cfg_test(&tokens[index..]) {
            index += 2;

            while index < tokens.len() {
                let end = matches!(&tokens[index], TokenTree::Group(g) if g.delimiter() == Delimiter::Brace)
                    || punct(tokens.get(index), ';');
                index += 1;

                if end {
                    break;
                }
            }

            continue;
        }

        let token = &tokens[index];
        let rest = tokens.get(index + 1..).unwrap_or_default();

        if let TokenTree::Ident(name) = token {
            let name = name.to_string();
            let is_test = name == "test"
                || name.ends_with("_test")
                || name == "testid"
                || name.ends_with("_testid");
            let after_dash = punct(index.checked_sub(1).and_then(|i| tokens.get(i)), '-');
            let data_dash = after_dash
                && matches!(index.checked_sub(2).and_then(|i| tokens.get(i)), Some(TokenTree::Ident(d)) if d == "data");

            if is_test && (!after_dash || data_dash) {
                value(rest, out);
            }
        }

        if let TokenTree::Group(group) = token {
            let before = &tokens[..index];

            if group.delimiter() == Delimiter::Parenthesis && is_test_call(before) {
                let args = group.stream().into_iter().collect::<Vec<_>>();
                let mut split = args.split(|t| punct(Some(t), ','));

                if let Some([TokenTree::Literal(literal)]) = split.nth(1) {
                    out.extend(id(&literal.to_string()));
                }
            }

            walk(group.stream(), out);
        }

        index += 1;
    }
}

/// The value after a `test` name, if it is assigned or given as a field: one
/// literal, or every id-shaped literal inside the braces or expression that
/// computes it. `==` is a comparison and `::` a path, and neither is a write;
/// a field or parameter is read only when it is handed a literal outright,
/// because what follows a parameter's `:` is its type and then the body.
fn value(rest: &[TokenTree], out: &mut Vec<String>) {
    let Some(TokenTree::Punct(p)) = rest.first() else {
        return;
    };

    if !matches!(p.as_char(), '=' | ':') || p.spacing() == Spacing::Joint {
        return;
    }

    let rest = &rest[1..];

    let span = match rest {
        [TokenTree::Literal(_), ..] => &rest[..1],
        [TokenTree::Ident(some), TokenTree::Group(_), ..] if some == "Some" => &rest[..2],
        [TokenTree::Group(g), ..] if p.as_char() == '=' && g.delimiter() == Delimiter::Brace => {
            &rest[..1]
        }
        _ if p.as_char() == ':' => return,
        _ => {
            let end = rest
                .iter()
                .position(|t| punct(Some(t), ',') || punct(Some(t), ';'))
                .unwrap_or(rest.len());
            &rest[..end]
        }
    };

    literals(span, out);
}

fn literals(tokens: &[TokenTree], out: &mut Vec<String>) {
    for token in tokens {
        match token {
            TokenTree::Literal(literal) => out.extend(id(&literal.to_string())),
            TokenTree::Group(group) => {
                literals(&group.stream().into_iter().collect::<Vec<_>>(), out)
            }
            _ => {}
        }
    }
}

/// A string literal's body, if it is shaped like a test id rather than a
/// format string, a sentence or nothing at all.
fn id(literal: &str) -> Option<String> {
    let body = literal.strip_prefix('"')?.strip_suffix('"')?;
    let shaped = !body.is_empty()
        && body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    shaped.then(|| body.to_owned())
}

/// Whether the tokens just before a parenthesised group name `Block::new` or
/// one of [`CALLS`].
fn is_test_call(before: &[TokenTree]) -> bool {
    let caller = before.iter().rev().collect::<Vec<_>>();
    let named =
        |at: usize, name: &str| matches!(caller.get(at), Some(TokenTree::Ident(i)) if i == name);

    if named(0, "new")
        && punct(caller.get(1).copied(), ':')
        && punct(caller.get(2).copied(), ':')
        && named(3, "Block")
    {
        return true;
    }

    CALLS.iter().any(|call| named(0, call)) && !named(1, "fn")
}

/// Whether `tokens` open with `#[cfg(test)]`.
fn is_cfg_test(tokens: &[TokenTree]) -> bool {
    let [TokenTree::Punct(hash), TokenTree::Group(attr), ..] = tokens else {
        return false;
    };

    if hash.as_char() != '#' || attr.delimiter() != Delimiter::Bracket {
        return false;
    }

    let inner = attr.stream().into_iter().collect::<Vec<_>>();

    match inner.as_slice() {
        [TokenTree::Ident(cfg), TokenTree::Group(args)] if cfg == "cfg" => {
            let args = args.stream().into_iter().collect::<Vec<_>>();
            matches!(args.as_slice(), [TokenTree::Ident(t)] if t == "test")
        }
        _ => false,
    }
}

fn punct(token: Option<&TokenTree>, ch: char) -> bool {
    matches!(token, Some(TokenTree::Punct(value)) if value.as_char() == ch)
}

#[cfg(test)]
mod tests {
    use super::ids_in;

    #[test]
    fn every_way_of_writing_an_id_is_read() {
        let source = r#"
            fn view() -> Html {
                let test = "bound";
                html! {
                    <div data-test="attribute" class="not-an-id">
                        <Field test="prop" clear_test="suffixed" />
                        <sockel::Dialog testid="dialog" close_testid="dialog-close" />
                        <span data-test={if on { "on" } else { "off" }} />
                        <span data-test={format!("row-{index}")} />
                    </div>
                }
            }

            const TAB: Tab = Tab { test: "field", title: "Not an id" };

            fn menu() -> Html {
                Block::new("purpose", "block", title);
                menu_item("purpose", "menu", title, label)
            }
        "#;

        assert_eq!(
            ids_in(source).unwrap(),
            [
                "bound",
                "attribute",
                "prop",
                "suffixed",
                "dialog",
                "dialog-close",
                "on",
                "off",
                "field",
                "block",
                "menu",
            ],
        );
    }

    #[test]
    fn a_comment_a_comparison_and_a_test_module_write_nothing() {
        let source = r#"
            /// Each answer is a `data-test="documented"`.
            fn check(test: &str) -> bool {
                // data-test="commented"
                test == "compared"
            }

            fn menu_item(purpose: &str, test: &str) {}

            let step = |to: i32, test: &'static str| {
                html! { <icon aria-hidden="true" /> }
            };

            #[cfg(test)]
            mod tests {
                fn fixture() {
                    Block::new("rewind", "rewind", "title");
                }
            }
        "#;

        assert!(ids_in(source).unwrap().is_empty());
    }
}
