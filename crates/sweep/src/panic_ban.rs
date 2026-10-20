use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use proc_macro2::{LineColumn, Span, TokenStream, TokenTree};
use syn::{Attribute, Meta, Token, punctuated::Punctuated, spanned::Spanned, visit::Visit};

use crate::sources;

// Unknown non-test conditions remain possible: `any(test, feature = "bench")`
// must still be scanned, while `all(test, feature = "bench")` cannot ship.
fn possible_without_test(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) if path.is_ident("test") => false,
        Meta::List(list) if list.path.is_ident("all") || list.path.is_ident("any") => {
            let Ok(parts) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            else {
                return true;
            };
            if list.path.is_ident("all") {
                parts.iter().all(possible_without_test)
            } else {
                parts.iter().any(possible_without_test)
            }
        }
        _ => true,
    }
}

fn test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<Meta>()
                .is_ok_and(|meta| !possible_without_test(&meta))
    })
}

#[derive(Default)]
struct Exclusions {
    spans: Vec<(LineColumn, LineColumn)>,
    modules: Vec<PathBuf>,
    directory: PathBuf,
    gated: bool,
}

macro_rules! gated_visitors {
    ($($method:ident: $ty:ident),* $(,)?) => {
        $(fn $method(&mut self, node: &'ast syn::$ty) {
            if test_only(&node.attrs) {
                self.spans.push((node.span().start(), node.span().end()));
            } else {
                syn::visit::$method(self, node);
            }
        })*
    };
}

impl<'ast> Visit<'ast> for Exclusions {
    gated_visitors! {
        visit_item_const: ItemConst, visit_item_enum: ItemEnum,
        visit_item_extern_crate: ItemExternCrate, visit_item_fn: ItemFn,
        visit_item_foreign_mod: ItemForeignMod, visit_item_impl: ItemImpl,
        visit_item_macro: ItemMacro, visit_item_static: ItemStatic,
        visit_item_struct: ItemStruct, visit_item_trait: ItemTrait,
        visit_item_trait_alias: ItemTraitAlias, visit_item_type: ItemType,
        visit_item_union: ItemUnion, visit_item_use: ItemUse,
        visit_impl_item_const: ImplItemConst, visit_impl_item_fn: ImplItemFn,
        visit_impl_item_type: ImplItemType, visit_impl_item_macro: ImplItemMacro,
        visit_trait_item_const: TraitItemConst, visit_trait_item_fn: TraitItemFn,
        visit_trait_item_type: TraitItemType, visit_trait_item_macro: TraitItemMacro,
        visit_foreign_item_fn: ForeignItemFn, visit_foreign_item_static: ForeignItemStatic,
        visit_foreign_item_type: ForeignItemType, visit_foreign_item_macro: ForeignItemMacro,
        visit_local: Local,
    }

    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        let gated = self.gated || test_only(&node.attrs);
        if gated {
            self.spans.push((node.span().start(), node.span().end()));
        }
        let directory = self.directory.join(node.ident.to_string());
        if let Some((_, items)) = &node.content {
            let previous = std::mem::replace(&mut self.directory, directory);
            let previous_gated = std::mem::replace(&mut self.gated, gated);
            for item in items {
                self.visit_item(item);
            }
            self.directory = previous;
            self.gated = previous_gated;
        } else if gated {
            let explicit = node.attrs.iter().find_map(|attr| {
                if attr.path().is_ident("path")
                    && let Meta::NameValue(value) = &attr.meta
                    && let syn::Expr::Lit(value) = &value.value
                    && let syn::Lit::Str(value) = &value.lit
                {
                    return Some(self.directory.join(value.value()));
                }
                None
            });
            if let Some(path) = explicit {
                self.modules.push(path);
            } else {
                self.modules.push(directory.with_extension("rs"));
                self.modules.push(directory);
            }
        }
    }
}

fn panics(tokens: TokenStream, excluded: &Exclusions, hits: &mut Vec<Span>) {
    let tokens: Vec<_> = tokens.into_iter().collect();
    for (index, token) in tokens.iter().enumerate() {
        let span = token.span();
        if excluded
            .spans
            .iter()
            .any(|(start, end)| *start <= span.start() && span.end() <= *end)
        {
            continue;
        }
        if let TokenTree::Group(group) = token {
            panics(group.stream(), excluded, hits);
        }
        let TokenTree::Ident(ident) = token else {
            continue;
        };
        let name = ident.to_string();
        let method = matches!(name.as_str(), "unwrap" | "expect")
            && matches!(index.checked_sub(1).and_then(|i| tokens.get(i)), Some(TokenTree::Punct(p)) if p.as_char() == '.')
            && matches!(tokens.get(index + 1), Some(TokenTree::Group(g)) if g.delimiter() == proc_macro2::Delimiter::Parenthesis);
        let mac = matches!(
            name.as_str(),
            "panic" | "unreachable" | "todo" | "unimplemented"
        ) && matches!(tokens.get(index + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!');
        if method || mac {
            hits.push(span);
        }
    }
}

/// Scan all Rust sources, excluding only items and modules that require tests.
/// Allowlist entries are exact source lines with a written justification.
pub fn check_panics(root: &Path, allowed: &[(&str, &str, &str)]) -> Result<()> {
    check_panics_at_least(root, 51, allowed)
}

/// [`check_panics`] for a crate of `at_least` source files, which is the guard
/// against scanning the wrong directory and passing on nothing.
pub fn check_panics_at_least(
    root: &Path,
    at_least: usize,
    allowed: &[(&str, &str, &str)],
) -> Result<()> {
    let files = sources::files(root, "rs", true)?;
    if files.len() < at_least {
        bail!("panic scan found only {} source files", files.len());
    }
    check_source_files(root, &files, allowed)
}

fn check_source_files(
    root: &Path,
    files: &[(PathBuf, String)],
    allowed: &[(&str, &str, &str)],
) -> Result<()> {
    let mut parsed = Vec::new();
    let mut modules = Vec::new();
    for (path, source) in files {
        let ast = syn::parse_file(source).with_context(|| format!("Parsing {}", path.display()))?;
        let directory = if matches!(
            path.file_stem().and_then(|s| s.to_str()),
            Some("lib" | "main" | "mod")
        ) {
            path.parent().unwrap_or(root).to_owned()
        } else {
            path.with_extension("")
        };
        let mut excluded = Exclusions {
            directory,
            ..Exclusions::default()
        };
        if test_only(&ast.attrs) {
            modules.push(path.clone());
        }
        excluded.visit_file(&ast);
        modules.extend(excluded.modules.iter().cloned());
        parsed.push(excluded);
    }
    let mut hits = Vec::new();
    for ((path, source), excluded) in files.iter().zip(parsed) {
        if modules
            .iter()
            .any(|module| path == module || path.starts_with(module))
        {
            continue;
        }
        let tokens = source
            .parse::<TokenStream>()
            .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
        let mut spans = Vec::new();
        panics(tokens, &excluded, &mut spans);
        let rel = path
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        let lines: Vec<_> = source.lines().collect();
        for span in spans {
            hits.push((
                rel.clone(),
                span.start().line,
                lines[span.start().line - 1].trim().to_owned(),
            ));
        }
    }
    let mut errors = Vec::new();
    for (file, line, text) in &hits {
        if !allowed
            .iter()
            .any(|(f, t, reason)| file == f && text == t && !reason.trim().is_empty())
        {
            errors.push(format!("{file}:{line}: {text}"));
        }
    }
    for (file, text, _) in allowed {
        if !hits.iter().any(|(f, _, t)| f == file && t == text) {
            errors.push(format!("stale panic allowance: {file}: {text}"));
        }
    }
    if !errors.is_empty() {
        bail!(
            "Panicking operations outside tests (or stale allowances):\n{}",
            errors.join("\n")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(source: &str) -> (usize, Exclusions) {
        let ast = syn::parse_file(source).unwrap();
        let mut excluded = Exclusions::default();
        excluded.visit_file(&ast);
        let mut hits = Vec::new();
        panics(source.parse().unwrap(), &excluded, &mut hits);
        (hits.len(), excluded)
    }

    #[test]
    fn resumes_after_each_gated_item() {
        for gated in [
            "#[cfg(test)] mod tests { fn test() { panic!(); } }",
            "#[cfg(test)] use std::fs::File;",
            "#[cfg(test)] #[allow(dead_code)] fn test() { panic!(); }",
            "impl Foo { #[cfg(test)] fn test() { panic!(); } fn shipped() { } }",
        ] {
            assert_eq!(
                scan(&format!("{gated} fn shipped() {{ value.unwrap(); }}")).0,
                1,
                "{gated}"
            );
        }
        assert_eq!(
            scan("impl Foo { #[cfg(test)] fn test() { panic!(); } fn shipped() { panic!(); } }").0,
            1
        );
    }

    #[test]
    fn respects_test_gates_and_module_attributes() {
        assert_eq!(
            scan("#[cfg(any(test, feature = \"bench\"))] fn f() { panic!(); }").0,
            1
        );
        assert_eq!(
            scan("#[cfg(all(test, feature = \"bench\"))] fn f() { panic!(); }").0,
            0
        );
        let (_, excluded) = scan(
            "mod outer { #[cfg(test)] #[allow(dead_code)] mod tests; } #[cfg(test)] mod nested { mod child; }",
        );
        assert!(excluded.modules.contains(&PathBuf::from("outer/tests.rs")));
        assert!(excluded.modules.contains(&PathBuf::from("nested/child.rs")));
    }

    #[test]
    fn external_test_modules_and_allowance_liveness() {
        let files = [
            ("src/lib.rs", "#[cfg(test)] #[allow(dead_code)] mod tests; #[cfg(any(test, feature = \"bench\"))] mod bench;"),
            ("src/tests.rs", "mod child; fn test() { panic!(); }"),
            ("src/tests/child.rs", "fn test() { panic!(); }"),
            ("src/bench.rs", "fn shipped() { panic!(); }"),
        ].map(|(path, source)| (PathBuf::from(path), source.to_owned()));
        let root = Path::new("src");
        let error = check_source_files(root, &files, &[])
            .unwrap_err()
            .to_string();
        assert!(error.contains("bench.rs:1:"));
        assert!(!error.contains("tests.rs:"));
        assert!(!error.contains("child.rs:"));
        let allowed = [("bench.rs", "fn shipped() { panic!(); }", "fixture")];
        check_source_files(root, &files, &allowed).unwrap();
        let mut changed = files.clone();
        changed[3].1 = "#[cfg(test)] fn shipped() { panic!(); }".to_owned();
        assert!(
            check_source_files(root, &changed, &allowed)
                .unwrap_err()
                .to_string()
                .contains("stale panic allowance")
        );
    }

    #[test]
    fn tokens_ignore_comments_and_strings_and_accept_spacing() {
        assert_eq!(scan("fn f() { /* panic!() */ let s = r#\"unwrap() }\"#; value . unwrap (); panic /*x*/ !(); }").0, 2);
    }
}
