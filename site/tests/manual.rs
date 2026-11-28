use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

#[path = "../manual.rs"]
mod manual;

use manual::{DEMO_LANG, Source, link, parse, render, slug};

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_header_then_the_body() {
    let source = parse(
        "id: mixer\ntitle: The mixer\nkind: reference\nversion: 0.0.0\n\n## Strips\n\nid: not a key\n",
    );
    assert_eq!(
        source,
        Some(Source {
            id: "mixer".into(),
            title: "The mixer".into(),
            kind: "reference".into(),
            body: "## Strips\n\nid: not a key\n".into(),
        })
    );

    assert_eq!(
        parse("id: a\ntitle: A\nkind: tutorial\n\nbody"),
        None,
        "no version"
    );
    assert_eq!(
        parse("id: a\ntitle: A\nkind: other\nversion: 1\n\nbody"),
        None
    );
}

#[test]
fn links() {
    let pages = set(&["mixer", "midi"]);
    let images = set(&["routing.png"]);

    assert_eq!(
        link("midi", "mixer", &pages, &images).as_deref(),
        Some("#/manual/mixer")
    );
    assert_eq!(
        link("midi", "mixer#dcas", &pages, &images).as_deref(),
        Some("#/manual/mixer#dcas")
    );
    assert_eq!(
        link("midi", "#x", &pages, &images).as_deref(),
        Some("#/manual/midi#x")
    );
    assert_eq!(
        link("midi", "routing.png", &pages, &images).as_deref(),
        Some("help/routing.png")
    );
    assert_eq!(
        link("midi", "https://example.com/", &pages, &images).as_deref(),
        Some("https://example.com/")
    );
    assert_eq!(link("midi", "nowhere", &pages, &images), None);
}

#[test]
fn slugs() {
    assert_eq!(slug("Sends and outputs"), "sends-and-outputs");
    assert_eq!(slug("Select, draw and resize"), "select-draw-and-resize");
}

#[test]
fn render_keeps_livemix_rules() {
    let pages = set(&["mixer"]);
    let images = set(&["a.png"]);
    let body = format!(
        "## Solo\n\n## Solo\n\n```{DEMO_LANG}\nsolo\n```\n\nSee [the mixer](mixer), ![a](a.png) and [lost](lost).\n\n<b>raw</b>\n"
    );
    let (html, broken) = render("mixer", &body, &pages, &images);

    assert!(html.contains("<h2 id=\"solo\">"), "{html}");
    assert!(html.contains("<h2 id=\"solo-1\">"), "{html}");
    assert!(html.contains("<aside data-demo=\"solo\">"), "{html}");
    assert!(!html.contains("<pre"), "{html}");
    assert!(
        html.contains("<a href=\"#/manual/mixer\">the mixer</a>"),
        "{html}"
    );
    assert!(html.contains("src=\"help/a.png\""), "{html}");
    assert!(html.contains("and lost."), "{html}");
    assert!(html.contains("&lt;b&gt;raw&lt;/b&gt;"), "{html}");
    assert_eq!(broken, ["lost"]);
}

/// Every page livemix ships is on the site, every link between them names a
/// page there is and a heading on it, and every picture is copied.
#[test]
fn the_real_manual_renders() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(manual::SOURCE);
    let mut sources = Vec::new();
    let mut images = BTreeSet::new();

    for entry in fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();

        if name.ends_with(".md") {
            let text = fs::read_to_string(&path).unwrap();
            sources.push(parse(&text).unwrap_or_else(|| panic!("{name} does not parse")));
        } else if path.is_file() {
            images.insert(name);
        }
    }

    assert!(sources.iter().any(|s| s.id == "introduction"));

    let pages = sources
        .iter()
        .map(|s| s.id.clone())
        .collect::<BTreeSet<_>>();
    assert_eq!(pages.len(), sources.len(), "page ids are unique");

    let rendered = sources
        .iter()
        .map(|s| {
            let (html, broken) = render(&s.id, &s.body, &pages, &images);
            assert!(broken.is_empty(), "{}: broken links {broken:?}", s.id);
            (s.id.clone(), html)
        })
        .collect::<Vec<_>>();

    let mut broken = Vec::new();

    for (id, html) in &rendered {
        for href in html.split("href=\"#/manual/").skip(1) {
            let href = href.split('"').next().unwrap();

            let Some((target, anchor)) = href.split_once('#') else {
                continue;
            };

            let (_, found) = rendered.iter().find(|(id, _)| id == target).unwrap();

            if !found.contains(&format!(" id=\"{anchor}\"")) {
                broken.push(format!("{id}: {href}: no such heading"));
            }
        }
    }

    assert!(broken.is_empty(), "broken links:\n{}", broken.join("\n"));
}
