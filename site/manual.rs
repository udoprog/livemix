// Renders livemix's in-app manual (`crates/web/assets/help`) into the site's
// pages. Shared by build.rs and tests/manual.rs.

use std::collections::{BTreeSet, HashMap};

use pulldown_cmark::{CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};

/// The manual's directory, relative to the site crate.
pub const SOURCE: &str = "../crates/web/assets/help";

/// Where the manual's directory is copied into the site (index.html's
/// `copy-dir`), so the pictures its pages name are served beside them.
pub const IMAGES: &str = "help/";

/// The fence language naming one of livemix's interactive examples.
pub const DEMO_LANG: &str = "livemix";

/// The kinds of page, in the order the navigation lists them, with the
/// heading each is listed under.
pub const KINDS: &[(&str, &str)] = &[
    ("tutorial", "Getting started"),
    ("reference", "Reference"),
    ("hint", "What's new"),
];

/// One page as livemix ships it: its header, then its markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub body: String,
}

/// Takes a page apart the way `crates/web/src/help.rs` does: `key: value`
/// lines up to the first blank one, then the body.
pub fn parse(source: &str) -> Option<Source> {
    let mut id = None;
    let mut title = None;
    let mut kind = None;
    let mut version = false;
    let mut rest = source;

    loop {
        let (line, after) = match rest.split_once('\n') {
            Some((line, after)) => (line.trim_end_matches('\r'), after),
            None => (rest, ""),
        };

        rest = after;

        if line.trim().is_empty() {
            break;
        }

        let (key, value) = line.split_once(':')?;
        let value = value.trim();

        match key.trim() {
            "id" => id = Some(value),
            "title" => title = Some(value),
            "kind" => kind = KINDS.iter().any(|(k, _)| *k == value).then_some(value),
            "version" => version = true,
            _ => {}
        }

        if after.is_empty() {
            break;
        }
    }

    if !version {
        return None;
    }

    Some(Source {
        id: id?.to_owned(),
        title: title?.to_owned(),
        kind: kind?.to_owned(),
        body: rest.to_owned(),
    })
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH
}

/// The site address of a link on the page `page`: a page id (optionally
/// with an `#anchor`), an anchor on this page, a picture in the manual's
/// directory, or a URL. `None` for anything else.
pub fn link(
    page: &str,
    dest: &str,
    pages: &BTreeSet<String>,
    images: &BTreeSet<String>,
) -> Option<String> {
    if dest.contains("://") || dest.starts_with("mailto:") {
        return Some(dest.to_owned());
    }

    let (path, fragment) = match dest.split_once('#') {
        Some((path, fragment)) => (path, Some(fragment)),
        None => (dest, None),
    };

    let fragment = fragment.map(|f| format!("#{f}")).unwrap_or_default();

    if path.is_empty() {
        return Some(format!("#/manual/{page}{fragment}"));
    }

    if pages.contains(path) {
        return Some(format!("#/manual/{path}{fragment}"));
    }

    if images.contains(path) {
        return Some(format!("{IMAGES}{path}"));
    }

    None
}

/// GitHub's anchor for a heading's text.
pub fn slug(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// A page's markdown as HTML: headings carry anchors, links point into the
/// site, pictures at the copied manual directory, HTML in the source stays
/// text (as it does in livemix), and each interactive example becomes an
/// `<aside>` pointing at livemix's own Help, where it can be played with.
/// Links that resolve to nothing are kept as their text and returned.
pub fn render(
    page: &str,
    body: &str,
    pages: &BTreeSet<String>,
    images: &BTreeSet<String>,
) -> (String, Vec<String>) {
    let mut out = Vec::new();
    let mut broken = Vec::new();
    let mut seen = HashMap::<String, usize>::new();
    let mut demo = None::<String>;
    let mut dropped = Vec::<bool>::new();

    let events: Vec<Event> = Parser::new_ext(body, options()).collect();

    for (at, event) in events.iter().enumerate() {
        if let Some(name) = &mut demo {
            match event {
                Event::Text(text) => name.push_str(text),
                Event::End(TagEnd::CodeBlock) => {
                    let name = std::mem::take(name);
                    demo = None;
                    out.push(Event::Html(CowStr::from(demo_html(name.trim()))));
                }
                _ => {}
            }

            continue;
        }

        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                if lang.as_ref() == DEMO_LANG =>
            {
                demo = Some(String::new());
            }
            Event::Start(Tag::Heading {
                level,
                classes,
                attrs,
                ..
            }) => {
                let base = slug(&text_until_end(events.get(at + 1..).unwrap_or_default()));
                let count = seen.entry(base.clone()).or_default();

                let id = match *count {
                    0 => base,
                    n => format!("{base}-{n}"),
                };

                *count += 1;

                out.push(Event::Start(Tag::Heading {
                    level: *level,
                    id: Some(CowStr::from(id)),
                    classes: classes.clone(),
                    attrs: attrs.clone(),
                }));
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => match link(page, dest_url, pages, images) {
                Some(dest) => {
                    dropped.push(false);
                    out.push(Event::Start(Tag::Link {
                        link_type: *link_type,
                        dest_url: CowStr::from(dest),
                        title: title.clone(),
                        id: id.clone(),
                    }));
                }
                None => {
                    dropped.push(true);
                    broken.push(dest_url.to_string());
                }
            },
            Event::End(TagEnd::Link) => {
                if !dropped.pop().unwrap_or(false) {
                    out.push(event.clone());
                }
            }
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let dest = match link(page, dest_url, pages, images) {
                    Some(dest) => dest,
                    None => {
                        broken.push(dest_url.to_string());
                        dest_url.to_string()
                    }
                };

                out.push(Event::Start(Tag::Image {
                    link_type: *link_type,
                    dest_url: CowStr::from(dest),
                    title: title.clone(),
                    id: id.clone(),
                }));
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                out.push(Event::Text(html.clone()));
            }
            event => out.push(event.clone()),
        }
    }

    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, out.into_iter());
    (html, broken)
}

fn demo_html(name: &str) -> String {
    let escaped = name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>();

    format!(
        "<aside data-demo=\"{escaped}\"><strong>Try it in livemix</strong>\
         <span>This section includes an interactive example in the app. Open <b>Help</b> in \
         livemix to try it.</span></aside>\n"
    )
}

fn text_until_end(events: &[Event]) -> String {
    let mut text = String::new();

    for event in events {
        match event {
            Event::End(TagEnd::Heading(..)) => break,
            Event::Text(t) | Event::Code(t) => text.push_str(t),
            _ => {}
        }
    }

    text
}
