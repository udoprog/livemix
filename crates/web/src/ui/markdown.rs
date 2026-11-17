//! Markdown, rendered into the virtual DOM rather than into a string of HTML.

use crate::class;
use std::cell::Cell;
use std::rc::Rc;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use yew::html::onclick;
use yew::prelude::*;
use yew::virtual_dom::{VList, VNode, VTag, VText};

/// What is being built, innermost last.
enum Frame {
    Tag(VTag),
    Image { src: Option<AttrValue>, alt: String },
    Demo { name: String },
}

/// Everything being built, with the finished nodes so far beneath it.
struct Builder<'a> {
    root: VList,
    stack: Vec<Frame>,
    heading_row: bool,
    links: &'a Links<'a>,
    highlight: Option<&'a Highlight<'a>>,
    run: usize,
}

/// What a search has found on the page being drawn, and which of those the
/// reader has been sent to.
pub(crate) struct Highlight<'a> {
    pub(crate) needle: &'a str,
    pub(crate) at: usize,
    pub(crate) anchor: &'a NodeRef,
    pub(crate) seen: &'a Cell<usize>,
}

/// What a document is allowed to reach for, and what each of those resolves to.
pub(crate) struct Links<'a> {
    pub(crate) image: &'a dyn Fn(&str) -> Option<AttrValue>,
    pub(crate) go: &'a dyn Fn(&str) -> Option<Callback<MouseEvent>>,
    pub(crate) demo: &'a dyn Fn(&str) -> Option<Html>,
}

/// The fence a demo is written in; see [`Links::demo`].
const DEMO_LANG: &str = "livemix";

impl Builder<'_> {
    /// Add a finished node to whatever is being built, or to the document when
    /// nothing is.
    fn push(&mut self, node: VNode) {
        match self.stack.last_mut() {
            Some(Frame::Tag(tag)) => tag.add_child(node),
            Some(Frame::Image { .. }) => {}
            Some(Frame::Demo { .. }) => {}
            None => self.root.push(node),
        }
    }

    /// Add text, which is the one thing an image collects rather than nests.
    fn text(&mut self, text: &str) {
        match self.stack.last_mut() {
            Some(Frame::Image { alt, .. }) => {
                alt.push_str(text);
                return;
            }
            Some(Frame::Demo { name }) => {
                name.push_str(text);
                return;
            }
            _ => {}
        }

        self.run += 1;

        let Some(highlight) = self.highlight.filter(|h| !h.needle.is_empty()) else {
            self.push(VNode::VText(VText::new(text.to_owned())));
            return;
        };

        let haystack = text.to_lowercase();
        let needle = highlight.needle.to_lowercase();
        let mut rest = 0usize;

        while let Some(found) = haystack[rest..].find(&needle) {
            let start = rest + found;
            let end = start + needle.len();

            if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                break;
            }

            if start > rest {
                self.push(VNode::VText(VText::new(text[rest..start].to_owned())));
            }

            let nth = highlight.seen.get();
            highlight.seen.set(nth + 1);

            let mut mark = VTag::new("mark");
            mark.add_attribute("class", class::HELP_HIT);
            mark.add_child(VNode::VText(VText::new(text[start..end].to_owned())));

            if nth == highlight.at {
                mark.add_attribute("class", "livemix-help-hit livemix-help-hit-current");
                mark.node_ref = highlight.anchor.clone();
            }

            self.push(VNode::VTag(Rc::new(mark)));
            rest = end;
        }

        if rest < text.len() {
            self.push(VNode::VText(VText::new(text[rest..].to_owned())));
        }
    }

    fn open(&mut self, tag: &'static str) -> &mut VTag {
        self.stack.push(Frame::Tag(VTag::new(tag)));

        // Exempt from the panic ban: proven, not assumed - the line above just
        // pushed exactly this variant onto `self.stack` and nothing runs
        // between the two that could touch the stack.
        let Some(Frame::Tag(tag)) = self.stack.last_mut() else {
            unreachable!("just pushed a tag")
        };

        tag
    }

    /// Finish whatever is on top and hand it to its parent.
    fn close(&mut self) {
        let Some(frame) = self.stack.pop() else {
            return;
        };

        match frame {
            Frame::Tag(tag) => self.push(VNode::VTag(Rc::new(tag))),
            Frame::Image { src, alt } => {
                let Some(src) = src else {
                    return;
                };

                let mut img = VTag::new("img");
                img.add_attribute("src", src);
                img.add_attribute("alt", alt);
                self.push(VNode::VTag(Rc::new(img)));
            }
            Frame::Demo { name } => {
                let name = name.trim();

                let Some(demo) = (self.links.demo)(name) else {
                    let mut code = VTag::new("code");
                    code.add_child(VNode::VText(VText::new(name.to_owned())));

                    let mut pre = VTag::new("pre");
                    pre.add_child(VNode::VTag(Rc::new(code)));
                    self.push(VNode::VTag(Rc::new(pre)));
                    return;
                };

                let mut wrapper = VTag::new("div");
                wrapper.add_attribute("class", class::HELP_DEMO);
                wrapper.add_attribute("data-demo", name.to_owned());
                wrapper.add_child(demo);
                self.push(VNode::VTag(Rc::new(wrapper)));
            }
        }
    }
}

/// The one heading element each markdown level is drawn as.
fn heading(level: HeadingLevel) -> &'static str {
    match level {
        HeadingLevel::H1 => "h1",
        HeadingLevel::H2 => "h2",
        HeadingLevel::H3 => "h3",
        HeadingLevel::H4 => "h4",
        HeadingLevel::H5 => "h5",
        HeadingLevel::H6 => "h6",
    }
}

/// Render `source` as markdown.
fn parser(source: &str) -> Parser<'_> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);

    Parser::new_ext(source, options)
}

/// Every run of text a document renders, in the order it is drawn.
pub(crate) fn runs(source: &str) -> Vec<String> {
    parser(source)
        .filter_map(|event| match event {
            Event::Text(text) | Event::Code(text) => Some(text.into_string()),
            _ => None,
        })
        .collect()
}

pub(crate) fn render(source: &str, links: &Links<'_>, highlight: Option<&Highlight<'_>>) -> Html {
    let mut b = Builder {
        root: VList::default(),
        stack: Vec::new(),
        heading_row: false,
        links,
        highlight,
        run: 0,
    };

    for event in parser(source) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    b.open("p");
                }
                Tag::Heading { level, .. } => {
                    b.open(heading(level));
                }
                Tag::BlockQuote(_) => {
                    b.open("blockquote");
                }
                Tag::CodeBlock(kind) => {
                    if matches!(&kind, CodeBlockKind::Fenced(lang) if lang.as_ref() == DEMO_LANG) {
                        b.stack.push(Frame::Demo {
                            name: String::new(),
                        });
                        continue;
                    }

                    b.open("pre");
                    let code = b.open("code");

                    if let CodeBlockKind::Fenced(lang) = kind
                        && !lang.is_empty()
                    {
                        code.add_attribute("class", format!("language-{lang}"));
                    }
                }
                Tag::List(Some(start)) => {
                    let list = b.open("ol");

                    if start != 1 {
                        list.add_attribute("start", start.to_string());
                    }
                }
                Tag::List(None) => {
                    b.open("ul");
                }
                Tag::Item => {
                    b.open("li");
                }
                Tag::Emphasis => {
                    b.open("em");
                }
                Tag::Strong => {
                    b.open("strong");
                }
                Tag::Strikethrough => {
                    b.open("del");
                }
                Tag::Link { dest_url, .. } => match (b.links.go)(&dest_url) {
                    Some(onclick) => {
                        let link = b.open("a");
                        link.add_attribute("class", class::HELP_LINK);
                        link.add_attribute("role", "link");
                        link.add_attribute("tabindex", "0");
                        link.add_listener(Rc::new(onclick::Wrapper::new(onclick)));
                    }
                    None => {
                        let link = b.open("a");
                        link.add_attribute("href", dest_url.into_string());
                        link.add_attribute("target", "_blank");
                        link.add_attribute("rel", "noopener noreferrer");
                    }
                },
                Tag::Image { dest_url, .. } => {
                    let src = (b.links.image)(&dest_url);
                    b.stack.push(Frame::Image {
                        src,
                        alt: String::new(),
                    });
                }
                Tag::Table(_) => {
                    let wrapper = b.open("div");
                    wrapper.add_attribute("class", class::HELP_TABLE);

                    b.open("table");
                }
                Tag::TableHead => {
                    b.open("thead");
                    b.open("tr");
                    b.heading_row = true;
                }
                Tag::TableRow => {
                    b.open("tr");
                }
                Tag::TableCell => {
                    b.open(if b.heading_row { "th" } else { "td" });
                }
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::TableHead => {
                    b.heading_row = false;
                    b.close();
                    b.close();
                }
                TagEnd::CodeBlock => {
                    if matches!(b.stack.last(), Some(Frame::Demo { .. })) {
                        b.close();
                        continue;
                    }

                    b.close();
                    b.close();
                }
                TagEnd::Table => {
                    b.close();
                    b.close();
                }
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::BlockQuote(_)
                | TagEnd::List(_)
                | TagEnd::Item
                | TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image
                | TagEnd::TableRow
                | TagEnd::TableCell => b.close(),
                _ => {}
            },
            Event::Text(text) => b.text(&text),
            Event::Code(text) => {
                b.open("code");
                b.text(&text);
                b.close();
            }
            Event::SoftBreak => b.text("\n"),
            Event::HardBreak => {
                b.open("br");
                b.close();
            }
            Event::Rule => {
                b.open("hr");
                b.close();
            }
            _ => {}
        }
    }

    while !b.stack.is_empty() {
        b.close();
    }

    VNode::VList(Rc::new(b.root))
}

#[cfg(test)]
mod tests {
    use yew::virtual_dom::{VNode, VText};
    use yew::{AttrValue, Html};

    use super::{Links, render};

    /// Nothing resolves, which is what an image reference to a name nobody
    /// declared meets.
    /// A caller that answers for nothing: no pictures, and no destination it
    /// knows, which is what leaves every link an ordinary one.
    fn nowhere() -> Links<'static> {
        Links {
            image: &|_| None,
            go: &|_| None,
            demo: &|_| None,
        }
    }

    /// Walk the tree, in the order it is drawn, calling `f` for every element
    /// with its name and its attributes.
    fn walk(node: &VNode, f: &mut impl FnMut(&str, Vec<(String, String)>)) {
        match node {
            VNode::VTag(tag) => {
                f(
                    tag.tag(),
                    tag.attributes
                        .iter()
                        .map(|(k, v)| (k.to_owned(), v.to_owned()))
                        .collect(),
                );

                if let Some(children) = tag.children() {
                    walk(children, f);
                }
            }
            VNode::VList(list) => {
                for child in list.iter() {
                    walk(child, f);
                }
            }
            _ => {}
        }
    }

    /// Every piece of text in the tree, concatenated.
    fn text(node: &VNode, into: &mut String) {
        match node {
            VNode::VText(t) => into.push_str(&t.text),
            VNode::VTag(tag) => {
                if let Some(children) = tag.children() {
                    text(children, into);
                }
            }
            VNode::VList(list) => {
                for child in list.iter() {
                    text(child, into);
                }
            }
            _ => {}
        }
    }

    fn elements(source: &str) -> Vec<String> {
        let mut found = Vec::new();
        walk(&render(source, &nowhere(), None), &mut |tag, _| {
            found.push(tag.to_owned())
        });
        found
    }

    #[test]
    fn the_ordinary_shapes_become_the_elements_they_are() {
        assert_eq!(
            elements("# Head\n\nA *word* and a **stronger** one.\n\n- one\n- two\n"),
            ["h1", "p", "em", "strong", "ul", "li", "li"]
        );

        assert_eq!(elements("```rust\nfn main() {}\n```\n"), ["pre", "code"]);
        assert_eq!(elements("> quoted\n"), ["blockquote", "p"]);
        assert_eq!(elements("a\n\n---\n\nb\n"), ["p", "hr", "p"]);
    }

    /// A table is a heading row inside a `thead`, which pulldown does not state
    /// as a row at all.
    #[test]
    fn a_table_gets_the_row_its_heading_is_missing() {
        assert_eq!(
            elements("| a | b |\n| - | - |\n| 1 | 2 |\n"),
            ["div", "table", "thead", "tr", "th", "th", "tr", "td", "td"]
        );
    }

    /// **Raw HTML is text at most, never markup.** The whole reason this renders
    /// into the virtual DOM rather than into a string.
    #[test]
    fn html_in_the_source_is_not_html_on_the_page() {
        let source = "<script>alert(1)</script>\n\nplain <b>inline</b> too\n";
        let rendered = elements(source);

        assert!(
            !rendered.iter().any(|tag| tag == "script" || tag == "b"),
            "{rendered:?}"
        );
    }

    /// An image is drawn only for a name the caller answers for, and its alt
    /// text is the span pulldown puts inside it.
    #[test]
    fn an_image_is_drawn_only_for_a_name_that_resolves() {
        fn only_known(name: &str) -> Option<AttrValue> {
            (name == "known").then(|| AttrValue::from("data:,x"))
        }

        let links = Links {
            image: &only_known,
            go: &|_| None,
            demo: &|_| None,
        };

        let known = render("![a picture](known)", &links, None);

        let mut img = None;
        let mut found = Vec::new();

        walk(&known, &mut |tag, attrs| {
            found.push(tag.to_owned());

            if tag == "img" {
                img = Some(attrs);
            }
        });

        assert_eq!(found, ["p", "img"]);

        let img = img.expect("the image was drawn");
        let attr = |name: &str| img.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());

        assert_eq!(attr("src"), Some("data:,x"));
        assert_eq!(attr("alt"), Some("a picture"));

        assert_eq!(elements("![a picture](missing)"), ["p"]);
    }

    /// The text survives whatever the markup around it did.
    /// **A demo is a fenced block the caller draws**, and a fence nobody answers
    /// for is drawn as the block it was written as.
    #[test]
    fn a_demo_is_a_fence_the_caller_draws() {
        let source = "```livemix\nrouting\n```\n";

        let drawn = Links {
            image: &|_| None,
            go: &|_| None,
            demo: &|name| (name == "routing").then(|| Html::from(VNode::VText(VText::new("!")))),
        };

        let mut tags = Vec::new();
        walk(&render(source, &drawn, None), &mut |tag, _| {
            tags.push(tag.to_owned())
        });

        assert_eq!(
            tags,
            ["div"],
            "a drawn demo is the caller's node in a wrapper"
        );

        let mut tags = Vec::new();
        walk(&render(source, &nowhere(), None), &mut |tag, _| {
            tags.push(tag.to_owned())
        });

        assert_eq!(tags, ["pre", "code"]);

        let mut tags = Vec::new();
        walk(&render("```sh\nls\n```\n", &drawn, None), &mut |tag, _| {
            tags.push(tag.to_owned())
        });

        assert_eq!(tags, ["pre", "code"]);
    }

    #[test]
    fn nothing_is_lost_between_the_events_and_the_nodes() {
        let mut got = String::new();
        text(&render("A **bold** claim.\n", &nowhere(), None), &mut got);
        assert_eq!(got, "A bold claim.");
    }
}
