//! The class sweep, both directions at once: every class the markup writes
//! resolves to a stylesheet rule, a generated name list, or a hook on the
//! allowance list with a written reason - and every rule that names a class
//! resolves to something that writes it. Half of a rename leaves a finding on
//! one side and none on the other, which is why both are read by one pass.
//!
//! The failure each side exists for is silent by nature: a selector stops
//! matching, or a selector stops being reachable, and nothing goes red either
//! way.
//!
//! The SCSS is read by walking it a character at a time rather than by pattern.
//! Two traps are the reason, and both were found the hard way. A parent has to
//! keep its leading dot, or `&-floating` expanded against `window` yields a bare
//! word no reader looking for `.name` will ever see. And the braces of `#{...}`
//! are not the braces of a rule - counting them as such tears
//! `.window-drag-catcher.window-resizing-#{$edge}` in half at the `{` inside the
//! interpolation, and both halves are nonsense.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

use crate::sources;

mod bindings;

/// Classes with no rule of their own, each standing for a reason written here.
/// It is useful only while it stays short: adding to it is the last resort,
/// after a rule and after deletion. Note the kind that bites - a class with no
/// rule can still be doing work as a selector, so ask whether a test reads it
/// and not only whether a rule styles it.
const ALLOWED: &[(&str, &str)] = &[
    (
        "panic",
        "`transport.rs`'s MIDI panic block, whose purpose `Block::new` writes as \
         its class; it takes the plain look of its `band-part` row, so no \
         rule names it",
    ),
    (
        "dsp-health-bar",
        "a test hook: the suite reads it, and the runtime builds its family \
         beside it",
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
    (
        "ok",
        "the rotary's level at rest: `heat` names all three bands and only \
         `warn` and `hot` are painted, so the quiet one has no rule to find",
    ),
];

/// Rules naming a class no source under `crates/web/src` ever writes, kept
/// live for a reason written here rather than by a rule of their own. Useful
/// only while it stays short: the class sweep's `written` half already covers
/// `classes!(…)`, a `class` prop and a `format!`, so a real entry here is set
/// from JS, drawn by a vendored set's own generated stylesheet, or read only by
/// `crates/e2e` as a selector.
const STYLED_ONLY: &[(&str, &str)] = &[
    (
        "plinth-button",
        "plinth's button class: the markup writes it through \
         `plinth::class::BUTTON`, a constant the sweep does not resolve",
    ),
    (
        "plinth-danger",
        "plinth's danger variant, written through `plinth::class::DANGER`",
    ),
    (
        "plinth-quiet",
        "plinth's quiet variant, written through `plinth::class::QUIET`",
    ),
    (
        "plinth-menu",
        "plinth's menu list, written through `plinth::menu(..)`, a function \
         the sweep does not resolve",
    ),
    (
        "turned",
        "`routing.rs`'s `axis_word` binds it from a bare `Some(\"turned\")` in \
         a match arm; the binding reader only unwraps `.then_some(...)`, never \
         a bare `Some(...)` constructor",
    ),
    (
        "connected",
        "`settings.rs` writes it through `state.short()`, and \
         `api::PeerState::short` lives in `crates/api/src/protocol.rs`, \
         outside `crates/web/src` - the only tree the sweep reads",
    ),
    (
        "refused",
        "the same `state.short()` as `connected` above, and the same reason \
         the sweep cannot see it",
    ),
    (
        "monitor",
        "`control.rs`'s `face()` returns `Face { class: \"monitor\", .. }` for \
         `StripControl::Monitor`'s glyph, read back as `Block::new(face.class, \
         ...)` - a struct field, not one of the literal shapes the sweep \
         resolves",
    ),
    (
        "strip-press",
        "`strip.rs`'s `StripPress { purpose: \"strip-press\", .. }`, read back \
         as `Block::new(self.purpose, ...)` in `StripPress::block` - the same \
         struct-field indirection as `monitor` above",
    ),
    (
        "strip-eye",
        "the strip's own show/hide press, the same `StripPress` \
         struct-field indirection as `strip-press` above",
    ),
    (
        "source-tap",
        "`strip.rs` passes it as `TapSelect`'s `purpose` prop; `tap_select.rs` \
         reads it back as `Block::new(purpose, purpose, ...)` from the prop, \
         not a literal the sweep can trace across the two files",
    ),
    (
        "meter-tap",
        "the same `TapSelect` `purpose`-prop indirection as `source-tap` \
         above, from `strip.rs`'s own meter tap; also written by `control.rs`'s \
         `Face { class: \"meter-tap\", .. }` for `StripControl::Tap`'s glyph, \
         the same struct-field indirection as `monitor`",
    ),
    (
        "remove",
        "`strip.rs`'s `StripPress { purpose: \"remove\", .. }`, the same \
         struct-field indirection as `strip-press` above",
    ),
    (
        "under",
        "`meter.rs`'s `peak_band` returns a bare `Some(\"under\")`, the same \
         constructor the binding reader does not unwrap as `turned` above",
    ),
];

/// Suffixes a mixin paints onto a stem it does not otherwise name, so that
/// `.btn-danger` is accounted for by the rule for `.btn`.
const VARIANTS: [&str; 4] = ["success", "danger", "warning", "primary"];

/// Where a class may be written as a literal, each with the delimiter its
/// body is closed by and whether only its first argument can hold one:
/// `classes!(...)` is the general case, every argument a class; `Block::new(purpose,
/// test, title)` and `.extra(extra)` are `components::block::Block`'s two
/// builder calls, named specifically rather than matched structurally
/// because a class-shaped argument to some unrelated call is not one of
/// these - `Block::new`'s second and third arguments are a test id and a
/// title, and reading them the same way `purpose` is read would take
/// `"control-toggle"` for a class as readily as it takes `"mute"`; and a bare
/// `class={...}` prop is what `kind.class()` and `band.map(Band::fill)` are
/// written inside of, with no `classes!` wrapping them at all.
///
/// The last four are wrappers, each forwarding its own first argument
/// straight into one of the sinks above with nothing else in between:
/// `row_with`/`col_with` (`components/layout.rs`) pass `class` on into a bare
/// `{class}` prop, and `menu_block`/`menu_item` (`components/tracks.rs`) pass
/// `purpose` on into `Block::new`. A literal at one of their call sites is
/// therefore a literal at the sink, one function away - which is exactly what
/// made `"reorder"` and `"dsp-legend center wrap"` read as orphans before
/// these were added. Each is `first_only` for the reason `Block::new` is:
/// `menu_block`/`menu_item`'s later arguments are a test id, a title and a
/// label, not a class, and `row_with`/`col_with`'s second is the children.
///
/// The last two are the DOM's own writers, for elements built outside `html!`:
/// the markdown renderer's `add_attribute("class", ...)` and the window
/// manager's `set_class_name(...)`.
const ANCHORS: [(&str, char, char, bool); 10] = [
    ("classes!(", '(', ')', false),
    ("Block::new(", '(', ')', true),
    (".extra(", '(', ')', false),
    ("class={", '{', '}', false),
    ("row_with(", '(', ')', true),
    ("col_with(", '(', ')', true),
    ("menu_block(", '(', ')', true),
    ("menu_item(", '(', ')', true),
    ("add_attribute(\"class\",", '(', ')', false),
    ("set_class_name(", '(', ')', true),
];

/// What the class sweep found, both directions.
pub struct Classes {
    /// How many distinct classes the markup writes.
    pub written: usize,
    /// How many names the stylesheets account for, rules and generated lists
    /// together.
    pub styled: usize,
    /// The classes nothing accounts for, each with a file that writes it.
    pub unaccounted: Vec<(String, String)>,
    /// The rules nothing accounts for: a selector naming a class no written
    /// class, generated list or allowance answers for, each with the file it
    /// is in. A compound or descendant selector can name more than one class,
    /// so this is the selector as compiled, not a bare name - `.card` and
    /// `.card.armed` both name "card", and the second is a finding of its own
    /// because deleting the block that opens with the first is what actually
    /// takes it out.
    pub dead: Vec<(String, String)>,
    /// The allowances nothing needs: an entry on the allowance list naming a
    /// class no markup writes. An allowance only ever answers for a written
    /// class, so once the last writer goes the entry and its reason are all
    /// that is left, and nothing else would say so.
    pub unneeded: Vec<String>,
    /// The STYLED_ONLY entries nothing needs: an entry naming a class no
    /// stylesheet rule names any more. `dead()` only ever consults STYLED_ONLY
    /// for a class some rule still names, so once the last rule goes the
    /// entry and its reason are all that is left - the mirror of `unneeded`
    /// for this list.
    pub unstyled: Vec<String>,
    /// The STYLED_ONLY entries the ordinary `written` reading has learned to
    /// see for itself: an entry whose class an ANCHORS literal now writes
    /// directly, so the carve-out is no longer what keeps the rule
    /// accounted for.
    pub now_written: Vec<String>,
    /// Classes a rule names that only an e2e selector accounts for: nothing
    /// under `crates/web/src` writes them in a shape the sweep reads.
    pub e2e_only: Vec<String>,
}

impl Classes {
    /// Whether the sweep found nothing to answer for, in either direction.
    pub fn is_clean(&self) -> bool {
        self.unaccounted.is_empty()
            && self.dead.is_empty()
            && self.unneeded.is_empty()
            && self.unstyled.is_empty()
            && self.now_written.is_empty()
    }
}

/// Sweep the classes `src_dir` writes against the stylesheets in `style_dir`,
/// both ways.
///
/// The reverse direction also reads `crates/e2e`, found beside `src_dir`'s own
/// crate rather than taken as a third parameter - every real caller starts
/// from a workspace, and a class only e2e names as a selector should not need
/// each caller to remember to pass its directory for the check to see it.
pub fn check_classes(style_dir: &Path, src_dir: &Path) -> Result<Classes> {
    let stylesheets = stylesheets(style_dir)?;
    let (written, templates) = written(src_dir)?;

    if written.len() <= 400 {
        bail!(
            "the sweep found {} classes, which means it stopped working rather \
             than that the application stopped writing any",
            written.len(),
        );
    }

    let e2e_dir = src_dir
        .parent()
        .and_then(Path::parent)
        .map(|crates_dir| crates_dir.join("e2e"))
        .ok_or_else(|| {
            anyhow!(
                "{} does not look like crates/<name>/src, so crates/e2e cannot be found beside it",
                src_dir.display()
            )
        })?;
    let e2e = e2e_selectors(&e2e_dir)?;

    let sites = sites(&stylesheets);

    if sites.len() <= 400 {
        bail!(
            "the sweep read {} rules naming a class, which means it stopped \
             working rather than that the stylesheets stopped having any",
            sites.len(),
        );
    }

    let styled: BTreeSet<String> = sites
        .iter()
        .flat_map(|site| site.classes.iter().cloned())
        .collect();
    let generated = generated(&stylesheets)?;
    let count = written.len();

    let bound = bound_classes(src_dir)?;
    let dead = dead(&sites, &written, &bound, &templates, &generated, &e2e);
    let e2e_only = styled
        .iter()
        .filter(|class| {
            e2e.contains(*class)
                && !accounted_without_e2e(class, &written, &bound, &templates, &generated)
        })
        .cloned()
        .collect::<Vec<_>>();

    let unneeded = ALLOWED
        .iter()
        .filter(|(class, _)| !written.contains_key(*class))
        .map(|(class, _)| (*class).to_owned())
        .collect::<Vec<_>>();

    let unstyled = STYLED_ONLY
        .iter()
        .filter(|(class, _)| !styled.contains(*class))
        .map(|(class, _)| (*class).to_owned())
        .collect::<Vec<_>>();

    let now_written = STYLED_ONLY
        .iter()
        .filter(|(class, _)| written.contains_key(*class))
        .map(|(class, _)| (*class).to_owned())
        .collect::<Vec<_>>();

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
        dead,
        unneeded,
        unstyled,
        now_written,
        e2e_only,
    })
}

/// The stylesheets, each as `(file name, text with comments stripped)`.
pub(crate) fn stylesheets(dir: &Path) -> Result<Vec<(String, String)>> {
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

/// Every class named as a literal `.name` inside a Rust string in
/// `crates/e2e`: a selector `find_one_by`, `wait_count` or `By::Css` reads.
/// e2e never writes markup, so a class only it names is either a `written`
/// blind spot - assembled with `format!` in a way the markup reader does not
/// follow - or a class the runtime sets from outside `crates/web/src`
/// entirely. Either way deleting the rule breaks the suite, so the reverse
/// sweep counts it as accounted for.
fn e2e_selectors(e2e_dir: &Path) -> Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();

    for (_, text) in sources::files(e2e_dir, "rs", true)? {
        let mut rest = text.as_str();

        while let Some(open) = rest.find('"') {
            rest = &rest[open + 1..];

            let Some(close) = rest.find('"') else {
                break;
            };

            out.extend(classes_in(&rest[..close]));
            rest = &rest[close + 1..];
        }
    }

    if out.len() <= 20 {
        bail!(
            "the sweep read {} classes named as e2e selectors, which means it \
             stopped working rather than that e2e stopped naming any",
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

/// One resolved selector: the compound-with-combinators text as compiled -
/// parents substituted, `&` expanded, `#{$var}` resolved against the file's
/// own maps - together with the file it came from and the classes it names.
/// Nesting means two of these can share a class and still be different rules:
/// `.card` and `.card.armed` both name "card", and deleting the block that
/// opens with the first is what actually takes the second out.
struct Site {
    file: String,
    selector: String,
    classes: BTreeSet<String>,
}

/// `text` split on its own top-level commas - the ones a selector list reads
/// as "or" - and not one used as an argument separator inside a pseudo-class
/// function's parens. `:not(.a, .b)` needs its comma to stay put; a blind
/// split tears it out from under it, leaving `.a` a selector fragment of its
/// own and `:not(` unclosed - which is how `icon:where(:not(.primary,
/// .success, .danger, .warning))` once came out as four garbled findings
/// instead of the one whole selector it is.
fn split_selector_list(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;

    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&text[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }

    out.push(&text[start..]);
    out
}

/// Every resolved selector across the stylesheets that names at least one
/// class, each attributed to the file it is in. [`styled`] is the flat
/// projection of this: the set of names alone, with the rule each came from
/// thrown away, which is enough to answer "is this name styled anywhere" but
/// not "which rule would I delete."
fn sites(stylesheets: &[(String, String)]) -> Vec<Site> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();

    for (file, text) in stylesheets {
        let keys = maps(text);
        let text = mask(text);
        let mut parents: Vec<String> = Vec::new();
        let mut compound = String::new();

        for c in text.chars() {
            match c {
                '{' => {
                    let group = compound.clone();
                    compound.clear();

                    // An at-rule's header is not a selector, so it does not
                    // start one either: `@mixin port-colour` and `@each
                    // $edge, $cursor in $resize-cursors` both carry the
                    // enclosing selector straight through unchanged, rather
                    // than push their own header text - "port-colour",
                    // "$resize-cursors" - as if it named the element nested
                    // rules are scoped under.
                    if group.trim_start().starts_with('@') {
                        parents.push(parents.last().cloned().unwrap_or_default());
                        continue;
                    }

                    let mut expanded = String::new();
                    for part in split_selector_list(&group) {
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

                            let classes = classes_in(&candidate);

                            if !classes.is_empty() {
                                let selector = if part.contains('&') || !selector_like(&parent) {
                                    candidate
                                } else {
                                    format!("{parent} {candidate}")
                                };

                                if seen.insert((file.clone(), selector.clone())) {
                                    out.push(Site {
                                        file: file.clone(),
                                        selector,
                                        classes,
                                    });
                                }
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

    out
}

/// Whether `text` reads as a compiled selector fragment - letters, digits,
/// `-` and `.` only - rather than a stray remnant of an at-rule header.
/// `@each $edge, $cursor in $resize-cursors {` is not a selector, but its
/// comma still splits it into "parts" the same walk a real selector list
/// takes; `$resize-cursors` is what is left on the parent stack afterwards.
/// Nothing built from that is fit to prefix a display selector with, even
/// though it is harmless where [`sites`] only ever uses a parent to resolve
/// `&` (a no-op without one).
fn selector_like(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '.')
}

/// The class tokens named in one resolved selector: literal `.name` runs,
/// wherever they sit among combinators, attribute brackets and pseudo-classes
/// - `.btn:has(> .fill)` names both "btn" and "fill", and needs both to ever
/// match.
fn classes_in(candidate: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = candidate;

    while let Some(i) = rest.find('.') {
        rest = &rest[i + 1..];
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '-')
            .collect();

        if !name.is_empty() {
            out.insert(name.clone());
        }

        rest = &rest[name.len()..];
    }

    out
}

/// The classes the stylesheets account for, read straight off the selectors:
/// literal `.name` tokens, `&` compounds expanded against their parent, and
/// `#{$var}` expanded against the keys of the maps the same file defines. A
/// parent keeps its leading dot so that a nested `&-part` resolves to
/// `.stem-part` rather than to a bare word nothing reads.
///
/// [`check_classes`] builds this same set straight off [`sites`] instead of
/// calling here, so as not to walk the stylesheets twice; this stays for
/// tests that want the flat projection without a rule attached.
#[cfg(test)]
fn styled(stylesheets: &[(String, String)]) -> BTreeSet<String> {
    sites(stylesheets)
        .into_iter()
        .flat_map(|site| site.classes)
        .collect()
}

/// The rules nothing accounts for: a selector naming a class that no written
/// class, `format!` template, generated list, e2e selector or allowance
/// answers for. A selector needs every class it names present on the element
/// (or, through a combinator, on the element it reaches), so one dead name
/// condemns the whole selector - a `.card > .btn > .fill` naming a dead
/// "card" is reported even though "btn" and "fill" are both very much alive
/// elsewhere.
fn dead(
    sites: &[Site],
    written: &BTreeMap<String, String>,
    bound: &BTreeSet<String>,
    templates: &BTreeSet<(String, String)>,
    generated: &BTreeSet<String>,
    e2e: &BTreeSet<String>,
) -> Vec<(String, String)> {
    let accounted = |class: &str| {
        e2e.contains(class) || accounted_without_e2e(class, written, bound, templates, generated)
    };

    let mut found = sites
        .iter()
        .filter(|site| site.classes.iter().any(|class| !accounted(class)))
        .map(|site| (site.selector.clone(), site.file.clone()))
        .collect::<Vec<_>>();

    found.sort();
    found.dedup();
    found
}

fn accounted_without_e2e(
    class: &str,
    written: &BTreeMap<String, String>,
    bound: &BTreeSet<String>,
    templates: &BTreeSet<(String, String)>,
    generated: &BTreeSet<String>,
) -> bool {
    written.contains_key(class)
        || bound.contains(class)
        || generated.contains(class)
        || templates.iter().any(|(prefix, suffix)| {
            class.len() >= prefix.len() + suffix.len()
                && class.starts_with(prefix.as_str())
                && class.ends_with(suffix.as_str())
        })
        || VARIANTS.contains(&class)
        || STYLED_ONLY.iter().any(|(name, _)| *name == class)
}

/// Follow local values used in class positions, not unrelated UI strings.
fn bound_classes(dir: &Path) -> Result<BTreeSet<String>> {
    let files = sources::files(dir, "rs", true)?;
    let mut out = BTreeSet::new();

    for (_, text) in &files {
        out.extend(bindings::read(text)?);
    }

    Ok(out)
}

/// Every double-quoted literal in `text`, comments passed over so a quoted word
/// in prose is not read as one.
fn literals(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = '\0';

                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }

                    last = c;
                }
            }
            '"' => {
                let mut literal = String::new();

                while let Some(c) = chars.next() {
                    match c {
                        '\\' => {
                            chars.next();
                            literal.push(' ');
                        }
                        '"' => break,
                        c => literal.push(c),
                    }
                }

                out.push(literal);
            }
            _ => {}
        }
    }

    out
}

/// Every class the markup writes statically, with a file that writes it.
/// Reading only whole-literal arguments would miss `x.then_some("name")`, so
/// every string literal in an [`ANCHORS`] body is taken and [`keep_class`]
/// throws out what cannot be a class. What is built at runtime is invisible
/// here by construction, with two carve-outs: a `format!` with one
/// placeholder and the rest literal, which [`template`] reads well enough for
/// the reverse sweep to recognise its output; and a bare function or method
/// passed where a class goes instead of a literal - `band.map(Band::fill)`,
/// `kind.class()` - which [`referenced_in`] takes as a name (with the
/// directory it was seen in) and [`class_methods`] looks up as a definition,
/// in a second pass over every file because the function that names a class
/// and the call that reaches for it are often in different files, though
/// - `DockSide::class` is defined in `geometry.rs` and read in `mod.rs`,
/// both under `ui/window/` - usually still the same directory. That match is
/// required, not just a nicety: a name is not a type, and a crate this size
/// has more than one `fn key(self) -> &'static str` - `Family::key` in
/// `components/dsp.rs` really does name a class, `Message::key` in `error.rs`
/// names an l10n key, `Theme::key` in `theme.rs` names a value a browser test
/// presses by, and all three merely share a word. Only the one whose
/// directory a class-position call to `key` actually turned up in gets read.
fn written(dir: &Path) -> Result<(BTreeMap<String, String>, BTreeSet<(String, String)>)> {
    let files = sources::files(dir, "rs", true)?;

    let mut out = BTreeMap::new();
    let mut templates = BTreeSet::new();
    let mut referenced = BTreeSet::new();

    for (path, text) in &files {
        let at = sources::at(path, dir);
        let file_dir = path.parent().unwrap_or(path);

        written_in(
            text,
            &at,
            file_dir,
            &mut out,
            &mut templates,
            &mut referenced,
        )
        .with_context(|| anyhow!("Reading the classes {} writes", path.display()))?;
    }

    for (path, text) in &files {
        let at = sources::at(path, dir);
        let file_dir = path.parent().unwrap_or(path);

        class_methods(text, &at, file_dir, &referenced, &mut out)
            .with_context(|| anyhow!("Reading the class methods {} defines", path.display()))?;
    }

    Ok((out, templates))
}

/// The static text around a `format!`'s one placeholder, if `literal` is
/// simple enough to have one: `"window-resize-{edge}"` gives `("window-resize-",
/// "")`, `"{}-bubble"` gives `("", "-bubble")`. A class matches if it starts
/// with the first half and ends with the second, which is as far as reading
/// text gets without evaluating the expression inside the braces.
fn template(literal: &str) -> Option<(String, String)> {
    let open = literal.find('{')?;
    let close = open + literal[open..].find('}')?;

    let prefix = &literal[..open];
    let suffix = &literal[close + 1..];

    let plausible = |text: &str| {
        text.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };

    (!(prefix.is_empty() && suffix.is_empty()) && plausible(prefix) && plausible(suffix))
        .then(|| (prefix.to_owned(), suffix.to_owned()))
}

/// A plausible class token out of `text`, kept against `out` under `at` - the
/// same reading a `class="..."` literal and an [`ANCHORS`] body both get, and
/// what [`class_methods`] uses on a function body in its own, later pass.
fn keep_class(text: &str, at: &str, out: &mut BTreeMap<String, String>) {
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
}

/// The index in `text`, past the delimiter already open at depth one, where
/// `close` brings it back to zero - `(` and `)`, or `{` and `}`.
fn matching(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 1usize;

    text.char_indices()
        .find(|(_, c)| {
            if *c == open {
                depth += 1;
                false
            } else if *c == close {
                depth -= 1;
                depth == 0
            } else {
                false
            }
        })
        .map(|(i, _)| i)
}

/// `body` up to its first top-level comma - `Block::new`'s own argument list
/// with `test` and `title` cut away, leaving only `purpose`. A comma nested
/// inside a call the first argument itself makes does not count, the same
/// way [`matching`] already has to look past one to find the argument list's
/// own close.
fn first_arg(body: &str) -> &str {
    let mut depth = 0i32;

    for (i, c) in body.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => return &body[..i],
            _ => {}
        }
    }

    body
}

/// Every name `body` calls or names as a bare path, minus what sits inside a
/// quoted string, each paired with `dir` - the directory of the file `body`
/// was found in, which [`class_methods`] later requires a matching
/// definition to share, since a name alone is not a type. `band.map(Band::fill)`
/// gives "map" (called) and "fill" (named after `::`, the shape a function
/// passed by reference rather than invoked takes) - not "band" or "Band",
/// which are a receiver and a type and never a function [`class_methods`]
/// could find a matching definition for anyway, but common enough words that
/// some unrelated one out of a whole crate's worth of `-> &'static str`
/// functions was always going to share a name with one. Requiring the call
/// shape or the `::` is what tells "band" apart from "map" or "fill" without
/// knowing either's type.
fn referenced_in(body: &str, dir: &Path, out: &mut BTreeSet<(String, PathBuf)>) {
    let unquoted = unquoted(body);
    let mut preceding: Option<char> = None;
    let mut rest = unquoted.as_str();

    while let Some(c) = rest.chars().next() {
        if !(c.is_alphabetic() || c == '_') {
            preceding = Some(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }

        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let word = &rest[..end];
        let called = rest[end..].starts_with('(');
        let path_value = preceding == Some(':');

        if called || path_value {
            out.insert((word.to_owned(), dir.to_owned()));
        }

        preceding = None;
        rest = &rest[end..];
    }
}

fn unquoted(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;

    loop {
        let Some(open) = rest.find('"') else {
            out.push_str(rest);
            break;
        };

        out.push_str(&rest[..open]);
        rest = &rest[open + 1..];

        match rest.find('"') {
            Some(close) => rest = &rest[close + 1..],
            None => break,
        }
    }

    out
}

fn written_in(
    source: &str,
    at: &str,
    dir: &Path,
    out: &mut BTreeMap<String, String>,
    templates: &mut BTreeSet<(String, String)>,
    referenced: &mut BTreeSet<(String, PathBuf)>,
) -> Result<()> {
    let mut rest = source;
    while let Some(i) = rest.find("class=\"") {
        rest = &rest[i + 7..];

        let Some(end) = rest.find('"') else {
            bail!("a class attribute is opened and never closed");
        };

        keep_class(&rest[..end], at, out);
    }

    for (anchor, open, close, first_only) in ANCHORS {
        let mut rest = source;

        while let Some(i) = rest.find(anchor) {
            rest = &rest[i + anchor.len()..];

            let Some(end) = matching(rest, open, close) else {
                bail!("a `{anchor}` is opened and never closed");
            };

            let scanned = if first_only {
                first_arg(&rest[..end])
            } else {
                &rest[..end]
            };

            let mut body = scanned;

            while let Some(open) = body.find('"') {
                body = &body[open + 1..];

                let Some(close) = body.find('"') else {
                    break;
                };

                keep_class(&body[..close], at, out);
                templates.extend(template(&body[..close]));
                body = &body[close + 1..];
            }

            referenced_in(scanned, dir, referenced);

            rest = &rest[end..];
        }
    }

    Ok(())
}

/// A `match` returning `&'static str` from a name [`written_in`] saw
/// referenced where a class goes, in `dir` - `fn class(self) -> &'static
/// str`, `const fn fill(self) -> &'static str` - read for the classes it
/// names. Requiring the signature to say `&'static str` is what keeps this
/// from also reading `fn icon(self) -> &'static str` right beside `fn class`:
/// `icon` is never called from an [`ANCHORS`] body at all.
///
/// Requiring `dir` to match is what a name alone could not do. A crate this
/// size has more than one `fn key(self) -> &'static str` - `Family::key` in
/// `components/dsp.rs` really does name a class, `Message::key` in `error.rs`
/// names an l10n key, `Theme::key` in `theme.rs` names a value a browser test
/// presses by - and all three merely share a word. `key` was seen referenced
/// only from `components/`, so only the definition living there is read;
/// `error.rs` and `theme.rs` name their own `key` in a directory the word was
/// never reached from in a class position, and are left alone.
fn class_methods(
    source: &str,
    at: &str,
    dir: &Path,
    referenced: &BTreeSet<(String, PathBuf)>,
    out: &mut BTreeMap<String, String>,
) -> Result<()> {
    let mut rest = source;

    while let Some(i) = rest.find("fn ") {
        let after = &rest[i + 3..];

        let name_end = after
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        let name = &after[..name_end];

        rest = &after[name_end..];

        let Some(brace) = rest.find('{') else {
            continue;
        };

        let known = referenced.contains(&(name.to_owned(), dir.to_owned()));

        if !known || !rest[..brace].contains("&'static str") {
            continue;
        }

        let body = &rest[brace + 1..];

        let Some(end) = matching(body, '{', '}') else {
            bail!("a function named `{name}` is opened and never closed");
        };

        let mut inner = &body[..end];

        while let Some(open) = inner.find('"') {
            inner = &inner[open + 1..];

            let Some(close) = inner.find('"') else {
                break;
            };

            keep_class(&inner[..close], at, out);
            inner = &inner[close + 1..];
        }

        rest = &body[end..];
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use super::bindings::read as bound_classes_in;
    use super::{
        class_methods, dead, maps, mask, sites, split_selector_list, strip_comments, styled,
        written_in,
    };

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
        let mut templates = BTreeSet::new();
        let mut referenced = BTreeSet::new();

        written_in(
            "html! { <div class=\"strip strip-wide\">\n\
             <span class={classes!(\"meter\", tall.then_some(\"meter-tall\"))} />\n\
             </div> }",
            "src/demo.rs",
            Path::new("src"),
            &mut out,
            &mut templates,
            &mut referenced,
        )
        .expect("a reading");

        let names = out.keys().map(String::as_str).collect::<Vec<_>>();

        assert_eq!(names, ["meter", "meter-tall", "strip", "strip-wide"]);
        assert_eq!(
            out.get("meter-tall").map(String::as_str),
            Some("src/demo.rs")
        );
    }

    /// **`Block`'s two builder calls are read the same way `classes!` is**,
    /// since `Block::render` writes `purpose` and `extra` as variables and
    /// only each call site still has the literal.
    #[test]
    fn a_block_builder_class_is_read_at_its_call_site() {
        let mut out = BTreeMap::new();
        let mut templates = BTreeSet::new();
        let mut referenced = BTreeSet::new();

        written_in(
            "let block = Block::new(\"mute\", \"mute\", title).extra(\"lane-item\");",
            "src/strip.rs",
            Path::new("src"),
            &mut out,
            &mut templates,
            &mut referenced,
        )
        .expect("a reading");

        let names = out.keys().map(String::as_str).collect::<Vec<_>>();

        assert_eq!(names, ["lane-item", "mute"]);
    }

    /// **A wrapper that forwards its own first argument into one of the other
    /// sinks is read at its own call site**, since `row_with` and `menu_block`
    /// hold the literal that a real `classes!`/`Block::new` anchor never sees -
    /// `"reorder"` and `"dsp-legend center wrap"` once read as orphans for
    /// exactly this reason. `menu_block`'s later arguments - a test id and a
    /// title, here `"raise"` and `"Move up"` - are not classes, the same way
    /// `Block::new`'s are not.
    #[test]
    fn a_wrapper_forwarded_class_is_read_at_its_call_site() {
        let mut out = BTreeMap::new();
        let mut templates = BTreeSet::new();
        let mut referenced = BTreeSet::new();

        written_in(
            "row_with(\"dsp-legend center wrap\", legend);\n\
             menu_block(\"reorder\", \"raise\", \"Move up\".into(), label, glyph, None, onclick);",
            "src/tracks/takes.rs",
            Path::new("src/tracks"),
            &mut out,
            &mut templates,
            &mut referenced,
        )
        .expect("a reading");

        let names = out.keys().map(String::as_str).collect::<Vec<_>>();

        assert_eq!(names, ["center", "dsp-legend", "reorder", "wrap"]);
    }

    /// **A `format!` inside `classes!` is read for its static shape**, since a
    /// literal like `format!("window-resize-{edge}")` writes a real class the
    /// plain `keep` reading cannot spell out in advance.
    #[test]
    fn a_format_class_is_read_by_its_static_shape() {
        let mut out = BTreeMap::new();
        let mut templates = BTreeSet::new();
        let mut referenced = BTreeSet::new();

        written_in(
            "class={classes!(\"window-drag-catcher\", format!(\"window-resizing-{edge}\"))}",
            "src/window.rs",
            Path::new("src"),
            &mut out,
            &mut templates,
            &mut referenced,
        )
        .expect("a reading");

        assert_eq!(
            templates,
            BTreeSet::from([("window-resizing-".to_owned(), String::new())])
        );
    }

    /// **A `match` returning `&'static str` from a name referenced where a
    /// class goes is read for its literals**, since `class={kind.class()}`
    /// writes a class no `classes!` call ever names - but `fn icon`, sitting
    /// right beside `fn class` and shaped exactly like it, is not read: it is
    /// `.icon()` nobody ever calls from a class position.
    #[test]
    fn a_static_str_class_method_is_read_for_its_literals() {
        let mut out = BTreeMap::new();
        let mut templates = BTreeSet::new();
        let mut referenced = BTreeSet::new();

        written_in(
            "html! { <span class={kind.class()} /> }",
            "src/help.rs",
            Path::new("src"),
            &mut out,
            &mut templates,
            &mut referenced,
        )
        .expect("a reading");

        class_methods(
            "impl Kind {\n\
             fn class(self) -> &'static str {\n\
             match self {\n\
             Kind::Help => \"form-help\",\n\
             Kind::Conflict => \"form-conflict\",\n\
             }\n\
             }\n\
             fn icon(self) -> &'static str {\n\
             match self {\n\
             Kind::Help => \"question-mark-circle\",\n\
             Kind::Conflict => \"exclamation-circle\",\n\
             }\n\
             }\n\
             }",
            "src/help.rs",
            Path::new("src"),
            &referenced,
            &mut out,
        )
        .expect("a reading");

        let names = out.keys().map(String::as_str).collect::<Vec<_>>();

        assert_eq!(names, ["form-conflict", "form-help"]);
    }

    /// **A same-named method living in a different directory is not read**,
    /// since a name alone is not a type - a crate this size has more than one
    /// `fn key(self) -> &'static str`, and reading whichever one merely
    /// shares the word with a real reference would just trade one blind spot
    /// for a different false one.
    #[test]
    fn a_same_named_method_in_another_directory_is_not_read() {
        let mut out = BTreeMap::new();
        let mut templates = BTreeSet::new();
        let mut referenced = BTreeSet::new();

        written_in(
            "html! { <span class={family.key()} /> }",
            "src/components/dsp.rs",
            Path::new("src/components"),
            &mut out,
            &mut templates,
            &mut referenced,
        )
        .expect("a reading");

        class_methods(
            "fn key(self) -> &'static str {\n\
             match self {\n\
             Message::Foo => \"err-foo\",\n\
             }\n\
             }",
            "src/error.rs",
            Path::new("src"),
            &referenced,
            &mut out,
        )
        .expect("a reading");

        assert!(out.is_empty(), "{out:?}");
    }

    /// **A rule is named by its compiled selector, not by the bare class**,
    /// because a nested `&.armed` and a top-level `.card` both name "card" and
    /// a reader has to be able to tell them apart.
    #[test]
    fn a_nested_rule_is_named_by_its_compiled_selector() {
        let sheet = [(
            "_input.scss".to_owned(),
            ".card { color: red; &.armed { color: blue; } > .btn > .fill { color: green; } }"
                .to_owned(),
        )];

        let found = sites(&sheet);
        let selectors = found
            .iter()
            .map(|site| site.selector.as_str())
            .collect::<Vec<_>>();

        assert!(selectors.contains(&".card"));
        assert!(selectors.contains(&".card.armed"));
        assert!(selectors.contains(&".card > .btn > .fill"));
    }

    /// **A pseudo-class function's own comma is not a selector list's, and
    /// an `@mixin`'s name is not a selector at all.** `:not(.a, .b)` needs
    /// both classes read off one selector, not split into two fragments
    /// neither of which is valid CSS on its own; and nothing nested under
    /// `@mixin port-colour` is scoped by an element or class named
    /// "port-colour" - both are exactly what real growth in `_mixins.scss`'s
    /// `port-colour` mixin once got wrong, turning `icon:where(:not(.primary,
    /// .success, .danger, .warning))` into four garbled findings, one of
    /// them "port-colour .success" - a selector that does not exist.
    #[test]
    fn a_pseudo_class_functions_comma_does_not_split_the_selector() {
        assert_eq!(
            split_selector_list("icon:where(:not(.a, .b)), .c"),
            ["icon:where(:not(.a, .b))", " .c"]
        );

        let sheet = [(
            "_mixins.scss".to_owned(),
            "@mixin port-colour {\n\
             icon:where(:not(.a, .b)),\n\
             .c {\n\
             color: red;\n\
             }\n\
             }"
            .to_owned(),
        )];

        let found = sites(&sheet);
        let selectors = found
            .iter()
            .map(|site| site.selector.as_str())
            .collect::<Vec<_>>();

        assert!(selectors.contains(&"icon:where(:not(.a, .b))"));
        assert!(selectors.contains(&".c"));
        assert!(
            !selectors
                .iter()
                .any(|selector| selector.contains("port-colour"))
        );
    }

    /// **An at-rule header's own comma is not a selector list's.** `@each
    /// $edge, $side in $sides` splits at the comma the same walk a real
    /// selector list takes, and "$sides" is what a naive reading would leave
    /// on the parent stack afterwards - real growth in `_window.scss` that
    /// once leaked "$resize-cursors" into a reported selector.
    #[test]
    fn an_each_headers_comma_does_not_leak_into_a_display_selector() {
        let sheet = [(
            "_window.scss".to_owned(),
            "$sides: (top, left);\n\
             @each $edge, $side in $sides {\n\
                 .window-resize-#{$edge} { color: red; }\n\
             }"
            .to_owned(),
        )];

        let found = sites(&sheet);
        let selectors = found
            .iter()
            .map(|site| site.selector.as_str())
            .collect::<Vec<_>>();

        assert!(selectors.contains(&".window-resize-top"));
        assert!(!selectors.iter().any(|selector| selector.contains('$')));
    }

    /// **A `&` compound carries its parent's dead class with it**, since `&`
    /// is textually replaced by the parent - `.card` and `.card.armed` are
    /// both reported, and both are in fact unreachable.
    #[test]
    fn a_dead_class_reaches_a_compound_nested_through_ampersand() {
        let sheet = [(
            "_input.scss".to_owned(),
            ".card { color: red; &.armed { color: blue; } }".to_owned(),
        )];

        let found = dead(
            &sites(&sheet),
            &BTreeMap::new(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
        );

        assert_eq!(
            found,
            [
                (".card".to_owned(), "_input.scss".to_owned()),
                (".card.armed".to_owned(), "_input.scss".to_owned()),
            ]
        );
    }

    /// **A descendant selector is judged by its own classes, not its
    /// ancestor's** - `.card` is reported once, and deleting the block it
    /// names takes `> .btn > .fill` out with it without a second finding
    /// naming classes that are, on their own, perfectly alive.
    #[test]
    fn a_dead_ancestor_does_not_double_report_a_live_descendant() {
        let sheet = [(
            "_input.scss".to_owned(),
            ".card { color: red; > .btn > .fill { color: green; } }".to_owned(),
        )];

        let written = BTreeMap::from([
            ("btn".to_owned(), "src/a.rs".to_owned()),
            ("fill".to_owned(), "src/a.rs".to_owned()),
        ]);

        let found = dead(
            &sites(&sheet),
            &written,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
        );

        assert_eq!(found, [(".card".to_owned(), "_input.scss".to_owned())]);
    }

    /// **A live class stays clean even beside a dead sibling rule.**
    #[test]
    fn a_rule_naming_only_written_classes_is_not_dead() {
        let sheet = [(
            "_input.scss".to_owned(),
            ".chip { color: red; &-dashed { color: blue; } }".to_owned(),
        )];

        let written = BTreeMap::from([("chip".to_owned(), "src/a.rs".to_owned())]);

        let found = dead(
            &sites(&sheet),
            &written,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
        );

        assert_eq!(
            found,
            [(".chip-dashed".to_owned(), "_input.scss".to_owned())]
        );
    }

    /// **A class only e2e names as a selector is accounted for**, since e2e
    /// never writes markup and a dead rule would take a passing suite with it
    /// rather than announce itself as unwritten.
    #[test]
    fn a_class_only_e2e_selects_is_not_dead() {
        let sheet = [(
            "_input.scss".to_owned(),
            ".workspace-row { display: flex; }".to_owned(),
        )];

        let e2e = BTreeSet::from(["workspace-row".to_owned()]);

        let found = dead(
            &sites(&sheet),
            &BTreeMap::new(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &e2e,
        );

        assert_eq!(found, []);
    }

    #[test]
    fn bound_class_values_are_followed_from_their_markup_use() {
        let sheet = [(
            "_matrix.scss".to_owned(),
            ".matrix-shade-column { color: red; } .plugin-eq-bypassed { color: blue; }".to_owned(),
        )];

        let bound = bound_classes_in(
            "let (along, across) = match axis {\n\
             RoutingAxis::From => (\"matrix-shade-column\", \"matrix-shade-row\"),\n\
             };\n\
             let class = if enabled { \"plugin-eq\" } else { \"plugin-eq plugin-eq-bypassed\" };\n\
             html! { <div {class}><span class={classes!(along, across)} /></div> }",
        )
        .expect("class bindings");

        assert!(bound.contains("matrix-shade-column"));
        assert!(bound.contains("matrix-shade-row"));
        assert!(bound.contains("plugin-eq-bypassed"));

        let found = dead(
            &sites(&sheet),
            &BTreeMap::new(),
            &bound,
            &Default::default(),
            &Default::default(),
            &Default::default(),
        );

        assert_eq!(found, []);
    }

    #[test]
    fn unrelated_ui_prose_and_unused_bindings_do_not_keep_rules_alive() {
        let source = r#"
            let title = "click to cycle";
            let class = "card";
            let test = "midi-filter";
            html! { <button class="btn" {title} data-test={test}> {"card"} </button> }
        "#;
        let bound = bound_classes_in(source).expect("class bindings");
        assert_eq!(bound, BTreeSet::from(["btn".to_owned()]));
        let mut written = BTreeMap::new();
        written_in(
            source,
            "src/demo.rs",
            Path::new("src"),
            &mut written,
            &mut BTreeSet::new(),
            &mut BTreeSet::new(),
        )
        .expect("class positions");
        assert_eq!(
            written.keys().map(String::as_str).collect::<Vec<_>>(),
            ["btn"]
        );
        let sheet = [(
            "_input.scss".to_owned(),
            ".btn {} .cycle {} .card {} .midi-filter {}".to_owned(),
        )];
        let found = dead(
            &sites(&sheet),
            &written,
            &bound,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &BTreeSet::new(),
        );
        assert_eq!(
            found
                .iter()
                .map(|(selector, _)| selector.as_str())
                .collect::<Vec<_>>(),
            [".card", ".cycle", ".midi-filter"]
        );
    }

    #[test]
    fn class_bindings_follow_aliases_but_not_quoted_identifiers() {
        let bound = bound_classes_in(
            r#"
            let source = "plugin-eq plugin-eq-bypassed";
            let class = source;
            let title = "cycle";
            html! { <div class={classes!(class, "title")} /> }
        "#,
        )
        .expect("class aliases");
        assert_eq!(
            bound,
            BTreeSet::from([
                "plugin-eq".to_owned(),
                "plugin-eq-bypassed".to_owned(),
                "title".to_owned()
            ])
        );
    }

    #[test]
    fn prose_and_comments_do_not_supply_a_shorthand_class_position() {
        let bound = bound_classes_in(
            r###"
            let class = "cycle";
            let title = "Click \"{class}\" to cycle";
            let raw = r#"<div {class}>"#;
            // html! { <div {class} /> }
            /* html! { <div class={class} /> } */
            html! { <button title={title}>{raw}</button> }
        "###,
        )
        .expect("lexical class positions");
        assert!(bound.is_empty(), "{bound:?}");
    }

    #[test]
    fn class_bindings_belong_to_their_scope_and_tuple_position() {
        let bound = bound_classes_in(
            r#"
            fn unused() { let class = "card"; }
            fn view() {
                let (class, title) = ("btn", "cycle");
                { let class = "midi-filter"; }
                html! { <div {class} title={title} /> }
                { let class = "nested"; html! { <span {class} /> } }
                let class = "shadowed";
                html! { <span {class} /> }
            }
        "#,
        )
        .expect("lexical class bindings");
        assert_eq!(
            bound,
            BTreeSet::from(["btn".to_owned(), "nested".to_owned(), "shadowed".to_owned()])
        );
    }

    #[test]
    fn a_builder_only_reads_its_class_arguments() {
        let bound = bound_classes_in(
            r#"
            let purpose = "mute";
            let extra = "lane-item";
            let test = "cycle";
            let title = "card";
            Block::new(purpose, test, title).extra(extra);
        "#,
        )
        .expect("builder class arguments");
        assert_eq!(
            bound,
            BTreeSet::from(["mute".to_owned(), "lane-item".to_owned()])
        );
    }

    #[test]
    fn generated_classes_templates_and_selectors_remain_accounted_for() {
        let sheet = [(
            "_dynamic.scss".to_owned(),
            ".generated-flag {} .resize-left {} .test-only {} .orphan {}".to_owned(),
        )];
        let found = dead(
            &sites(&sheet),
            &BTreeMap::new(),
            &BTreeSet::new(),
            &BTreeSet::from([("resize-".to_owned(), String::new())]),
            &BTreeSet::from(["generated-flag".to_owned()]),
            &BTreeSet::from(["test-only".to_owned()]),
        );
        assert_eq!(found, [(".orphan".to_owned(), "_dynamic.scss".to_owned())]);
    }
}
