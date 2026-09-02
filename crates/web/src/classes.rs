//! The class audit: D4's check, kept. Nothing the markup writes statically
//! goes unaccounted for - each class literal resolves to a stylesheet rule, a
//! generated name list, or a hook on the allowance list with a written reason.
//! The failure it exists for is silent by nature: a selector stops matching
//! and nothing goes red.

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    /// The stylesheets, each as `(file name, text with comments stripped)`.
    fn stylesheets() -> Vec<(String, String)> {
        fn read(dir: &std::path::Path, into: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(dir)
                .expect("the crate's own styles")
                .flatten()
            {
                let path = entry.path();

                if path.is_dir() || path.extension().is_none_or(|e| e != "scss") {
                    continue;
                }

                let name = path
                    .file_name()
                    .expect("a file name")
                    .to_string_lossy()
                    .into_owned();
                let text = std::fs::read_to_string(&path).expect("a stylesheet");
                into.push((name, strip_comments(&text)));
            }
        }

        let mut all = Vec::new();
        read(std::path::Path::new("style"), &mut all);
        assert!(all.len() > 20, "the styles stopped being read");
        all
    }

    fn strip_comments(style: &str) -> String {
        let mut out = String::with_capacity(style.len());
        let mut rest = style;

        loop {
            let line = rest.find("//");
            let block = rest.find("/*");

            let at = match (line, block) {
                (None, None) => {
                    out.push_str(rest);
                    return out;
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
                let end = rest.find("*/").expect("a closed block comment") + 2;
                rest = &rest[end..];
            }
        }
    }

    /// Every `.rs` under `src` but this one, as one string.
    fn sources() -> String {
        fn read(dir: &std::path::Path, into: &mut String) {
            for entry in std::fs::read_dir(dir)
                .expect("the crate's own sources")
                .flatten()
            {
                let path = entry.path();

                if path.is_dir() {
                    read(&path, into);
                    continue;
                }

                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }

                if path.file_name().is_some_and(|f| f == "classes.rs") {
                    continue;
                }

                into.push_str(&std::fs::read_to_string(&path).expect("a source file"));
                into.push('\n');
            }
        }

        let mut all = String::new();
        read(std::path::Path::new("src"), &mut all);
        all
    }

    /// The names behind `@each $name in icons.$names`, `taps.$names` and
    /// `flags.$names`, which produce sibling classes the markup writes beside
    /// `icon`, `tap` and `flag`.
    fn generated(stylesheets: &[(String, String)]) -> BTreeSet<String> {
        let mut out = BTreeSet::new();

        for (file, text) in stylesheets {
            if !file.ends_with("_generated.scss") {
                continue;
            }

            let list = text.split("$names: (").nth(1).unwrap_or_else(|| {
                panic!("{file} carries no $names list");
            });
            let list = list.split(')').next().expect("a closed list");

            out.extend(
                list.split(',')
                    .map(|name| name.trim().trim_matches('\'').trim_matches('"').to_owned()),
            );
        }

        assert!(out.len() > 100, "the generated names stopped being read");
        out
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

    /// A `#{$var}` an `@each` binds, once it can no longer be mistaken for a
    /// brace.
    const VAR: char = '\u{1}';

    /// Any other `#{...}` - `#{&}`, an expression - which nothing here can
    /// resolve, so a selector carrying one is left unread.
    const OPAQUE: char = '\u{2}';

    /// `text` with every `#{...}` replaced by a single marker character. The
    /// braces of an interpolation are not the braces of a rule, and reading
    /// them as one tears the selector around them in half.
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

    /// The classes the stylesheet accounts for, read straight off the
    /// selectors: literal `.name` tokens, `&` compounds expanded against their
    /// parent, and `#{$var}` expanded against the keys of the maps the same
    /// file defines. A parent keeps its leading dot so that a nested `&-part`
    /// resolves to `.stem-part` rather than to a bare word nothing reads.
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

    /// What the markup writes statically: the `class="..."` literals and the
    /// string arguments of `classes!(...)`. Anything built at runtime -
    /// `format!("window-resize-{edge}")`, a `family.key()` - is invisible
    /// here by construction and so is not this test's business.
    fn written(sources: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();

        let mut keep = |text: &str| {
            for token in text.split_whitespace() {
                let token = token.trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
                let plausible = !token.is_empty()
                    && token.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                    && token
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');

                if plausible {
                    out.insert(token.to_owned());
                }
            }
        };

        let mut rest = sources;
        while let Some(i) = rest.find("class=\"") {
            rest = &rest[i + 7..];
            let end = rest.find('"').expect("a closed class attribute");
            keep(&rest[..end]);
        }

        let mut rest = sources;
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
                .map(|(i, _)| i)
                .expect("a closed classes! invocation");

            for piece in rest[..end].split(',') {
                let piece = piece.trim();
                if let Some(name) = piece.strip_prefix('"').and_then(|p| p.strip_suffix('"')) {
                    keep(name);
                }
            }

            rest = &rest[end..];
        }

        out
    }

    /// **Every class the markup writes is styled, generated, or on the list.**
    #[test]
    fn every_written_class_is_styled_or_accounted_for() {
        let sources = sources();
        let written = written(&sources);
        let stylesheets = stylesheets();

        assert!(
            written.len() > 400,
            "the scan found {} classes, which means it stopped working rather \
             than that the application stopped writing any",
            written.len(),
        );

        let styled = styled(&stylesheets);
        let generated = generated(&stylesheets);

        // The colour variants `block-variants` and `color-variants` hang under
        // whatever they are included in, as `&-#{$name}`: `<a styled
        // stem>-<variant>` is styled whenever the stem is.
        const VARIANTS: [&str; 4] = ["success", "danger", "warning", "primary"];

        // A class nothing styles is either a hook the suite or the runtime
        // reads by name, or the only class its element carries, where removing
        // the name leaves the element with no identity at all. Each entry says
        // which, and why.
        const ALLOWED: &[(&str, &str)] = &[
            (
                "dsp-health-bar",
                "a test hook: the suite reads it, and the runtime builds its \
                 family beside it",
            ),
            (
                "control-menu",
                "a test hook: `menu.control-menu` is how the surface reaches \
                 its own menu",
            ),
            (
                "error-box",
                "a test hook: D8's dismissal step reads `.error-box .btn`",
            ),
            (
                "form-actions",
                "the only class on its element (`settings.rs`), so the name is \
                 the element's identity rather than a spare word",
            ),
            (
                "demo-band",
                "the only class on its element (`demo.rs`); `.demo-bands` lays \
                 the children out from the container",
            ),
        ];

        let unaccounted: Vec<&String> = written
            .iter()
            .filter(|class| {
                let is_styled = styled.contains(*class)
                    || generated.contains(*class)
                    || VARIANTS.iter().any(|variant| {
                        class
                            .strip_suffix(variant)
                            .and_then(|stem| stem.strip_suffix('-'))
                            .is_some_and(|stem| styled.contains(stem))
                    });
                let allowed = ALLOWED.iter().any(|(name, _)| name == *class);

                !is_styled && !allowed
            })
            .collect();

        assert!(
            unaccounted.is_empty(),
            "classes nothing accounts for: {unaccounted:?} - give one a rule, \
             an entry on the allowance list with a reason, or delete it",
        );
    }
}
