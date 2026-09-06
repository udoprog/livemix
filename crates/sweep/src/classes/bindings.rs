use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, anyhow};
use proc_macro2::{Delimiter, TokenStream, TokenTree};

type Words = BTreeSet<String>;
type Values = Vec<Words>;
type Bindings = BTreeMap<String, Values>;

/// Token groups keep UI text out of code and each local in its lexical owner.
pub(super) fn read(source: &str) -> Result<Words> {
    let tokens = source
        .parse::<TokenStream>()
        .map_err(|error| anyhow!("{error}"))?;
    let mut found = Words::new();
    walk(tokens, Bindings::new(), false, &mut found);
    Ok(found)
}

fn ident(token: Option<&TokenTree>, name: &str) -> bool {
    matches!(token, Some(TokenTree::Ident(value)) if value == name)
}

fn punct(token: Option<&TokenTree>, ch: char) -> bool {
    matches!(token, Some(TokenTree::Punct(value)) if value.as_char() == ch)
}

fn walk(stream: TokenStream, mut bindings: Bindings, html: bool, found: &mut Words) {
    let tokens = stream.into_iter().collect::<Vec<_>>();
    let mut tag = false;

    for (index, token) in tokens.iter().enumerate() {
        let rest = tokens.get(index + 1..).unwrap_or_default();

        if ident(Some(token), "let") {
            bind(rest, &mut bindings);
        }

        if html && punct(Some(token), '<') {
            tag = true;
        } else if html && punct(Some(token), '>') {
            tag = false;
        }

        if html && tag && ident(Some(token), "class") && punct(rest.first(), '=') {
            if let Some(value) = rest.get(1) {
                found.extend(
                    value_of(std::slice::from_ref(value), &bindings)
                        .into_iter()
                        .flatten(),
                );
            }
        }

        let TokenTree::Group(group) = token else {
            continue;
        };
        let before = tokens.get(..index).unwrap_or_default();
        let name = before.iter().rev().nth(1);
        let is_macro = punct(before.last(), '!');
        let is_html = is_macro && (ident(name, "html") || ident(name, "html_nested"));

        if is_macro && ident(name, "classes") {
            found.extend(
                value_of(&group.stream().into_iter().collect::<Vec<_>>(), &bindings)
                    .into_iter()
                    .flatten(),
            );
        }

        let caller = before.iter().rev().collect::<Vec<_>>();
        let extra = ident(caller.first().copied(), "extra") && punct(caller.get(1).copied(), '.');
        let block = ident(caller.first().copied(), "new")
            && punct(caller.get(1).copied(), ':')
            && punct(caller.get(2).copied(), ':')
            && ident(caller.get(3).copied(), "Block");

        if group.delimiter() == Delimiter::Parenthesis && (extra || block) {
            let args = group.stream().into_iter().collect::<Vec<_>>();
            let body = if block {
                split(&args, ',').first().copied().unwrap_or_default()
            } else {
                &args
            };
            found.extend(value_of(body, &bindings).into_iter().flatten());
        }

        if html && tag && group.delimiter() == Delimiter::Brace {
            let content = group.stream().into_iter().collect::<Vec<_>>();
            if content.len() == 1 && ident(content.first(), "class") {
                found.extend(
                    bindings
                        .get("class")
                        .into_iter()
                        .flatten()
                        .flatten()
                        .cloned(),
                );
            }
        }

        walk(group.stream(), bindings.clone(), is_html, found);
    }
}

fn bind(tokens: &[TokenTree], bindings: &mut Bindings) {
    let end = tokens
        .iter()
        .position(|token| punct(Some(token), ';'))
        .unwrap_or(tokens.len());
    let tokens = tokens.get(..end).unwrap_or_default();
    let Some(equal) = tokens.iter().position(|token| punct(Some(token), '=')) else {
        return;
    };
    let pattern = tokens.get(..equal).unwrap_or_default();
    let value = value_of(tokens.get(equal + 1..).unwrap_or_default(), bindings);
    let pattern = if ident(pattern.first(), "mut") {
        pattern.get(1..).unwrap_or_default()
    } else {
        pattern
    };

    match pattern.first() {
        Some(TokenTree::Ident(name)) => {
            bindings.insert(name.to_string(), value);
        }
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis => {
            let fields = group.stream().into_iter().collect::<Vec<_>>();
            for (index, field) in split(&fields, ',').into_iter().enumerate() {
                if let Some(TokenTree::Ident(name)) = field.first() {
                    bindings.insert(
                        name.to_string(),
                        vec![value.get(index).cloned().unwrap_or_default()],
                    );
                }
            }
        }
        _ => {}
    }
}

fn split(tokens: &[TokenTree], ch: char) -> Vec<&[TokenTree]> {
    tokens
        .split(|token| punct(Some(token), ch))
        .filter(|part| !part.is_empty())
        .collect()
}

fn merge(into: &mut Values, values: Values) {
    into.resize_with(into.len().max(values.len()), Words::new);
    for (into, values) in into.iter_mut().zip(values) {
        into.extend(values);
    }
}

/// Resolve returned values, not conditions or the other fields of a tuple.
fn value_of(tokens: &[TokenTree], bindings: &Bindings) -> Values {
    if tokens.len() == 1 {
        match tokens.first() {
            Some(TokenTree::Literal(literal)) => {
                let mut words = BTreeMap::new();
                for literal in super::literals(&literal.to_string()) {
                    super::keep_class(&literal, "", &mut words);
                }
                return vec![words.into_keys().collect()];
            }
            Some(TokenTree::Ident(name)) => {
                return bindings.get(&name.to_string()).cloned().unwrap_or_default();
            }
            Some(TokenTree::Group(group)) => {
                let tokens = group.stream().into_iter().collect::<Vec<_>>();
                if group.delimiter() == Delimiter::Parenthesis && split(&tokens, ',').len() > 1 {
                    return split(&tokens, ',')
                        .into_iter()
                        .map(|part| value_of(part, bindings).into_iter().flatten().collect())
                        .collect();
                }
                let tail = tokens
                    .rsplit(|token| punct(Some(token), ';'))
                    .next()
                    .unwrap_or_default();
                return value_of(tail, bindings);
            }
            _ => return Values::new(),
        }
    }

    let mut values = Values::new();

    if ident(tokens.first(), "match") {
        if let Some(TokenTree::Group(group)) = tokens.last() {
            let arms = group.stream().into_iter().collect::<Vec<_>>();
            for arm in split(&arms, ',') {
                if let Some(arrow) = arm
                    .windows(2)
                    .position(|pair| punct(pair.first(), '=') && punct(pair.get(1), '>'))
                {
                    merge(
                        &mut values,
                        value_of(arm.get(arrow + 2..).unwrap_or_default(), bindings),
                    );
                }
            }
        }
    } else if ident(tokens.first(), "if") {
        for token in tokens {
            if let TokenTree::Group(group) = token {
                if group.delimiter() == Delimiter::Brace {
                    merge(&mut values, value_of(std::slice::from_ref(token), bindings));
                }
            }
        }
    } else if split(tokens, ',').len() > 1 {
        for part in split(tokens, ',') {
            merge(&mut values, value_of(part, bindings));
        }
    } else if tokens.len() >= 3 && punct(tokens.get(1), '.') {
        if ident(tokens.get(2), "clone")
            || ident(tokens.get(2), "to_owned")
            || ident(tokens.get(2), "into")
        {
            return value_of(tokens.get(..1).unwrap_or_default(), bindings);
        }
        if ident(tokens.get(2), "then_some") {
            if let Some(TokenTree::Group(arguments)) = tokens.last() {
                return value_of(
                    &arguments.stream().into_iter().collect::<Vec<_>>(),
                    bindings,
                );
            }
        }
    }

    values
}
