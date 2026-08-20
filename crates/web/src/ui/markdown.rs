//! Markdown, rendered into the virtual DOM rather than into a string of HTML.
//!
//! **Nothing here produces markup for the browser to parse.** Yew can be handed
//! raw HTML, and that would have been three lines against `pulldown_cmark::html`
//! — but then every document livemix draws would be a document livemix executes,
//! and the difference between prose it ships and prose it merely read from
//! somewhere would come down to nobody having made a mistake yet. Events go
//! straight to [`VTag`]s, so a tag with no arm here simply does not appear.
//!
//! That is also why `Event::Html` and `Event::InlineHtml` are dropped rather
//! than passed through: a `<script>` in a markdown file has to be a no-op, not
//! a decision made at the far end.
//!
//! Images are **not** fetched. A document names one and the caller says what
//! that name resolves to (see [`Links`]); a name it does not answer for draws
//! nothing at all, so a document cannot reach off the page for a picture. A
//! *link* is the same arrangement: a destination the caller claims is drawn as a
//! press that goes there, and everything else as a link that leaves.

use std::cell::Cell;
use std::rc::Rc;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use yew::html::onclick;
use yew::prelude::*;
use yew::virtual_dom::{VList, VNode, VTag, VText};

/// What is being built, innermost last.
///
/// An image is not a tag under construction: pulldown states one as a *span*
/// whose text is the alt text, so what arrives between its ends is a caption
/// rather than children, and it is collected as a string.
enum Frame {
    Tag(VTag),
    Image {
        src: Option<AttrValue>,
        alt: String,
    },
    /// A fenced block the caller draws rather than the renderer: what arrives
    /// between its ends is the *name* of what to draw, collected as a string for
    /// the reason an image's alt text is.
    Demo {
        name: String,
    },
}

/// Everything being built, with the finished nodes so far beneath it.
struct Builder<'a> {
    root: VList,
    stack: Vec<Frame>,
    /// Whether the row being built is the table's heading row, which is the one
    /// thing a cell cannot tell from its own event.
    heading_row: bool,
    links: &'a Links<'a>,
    highlight: Option<&'a Highlight<'a>>,
    /// How many runs have been drawn, which is what tells one occurrence from
    /// the next; see [`Highlight`].
    run: usize,
}

/// What a search has found on the page being drawn, and which of those the
/// reader has been sent to.
///
/// The `needle` is matched inside one run at a time — the unit [`runs`]
/// answers in, so what is counted and what is marked cannot disagree.
pub(crate) struct Highlight<'a> {
    pub(crate) needle: &'a str,
    /// Which occurrence *on this page* is the one being jumped to, counted in
    /// the order they are drawn.
    pub(crate) at: usize,
    /// Where that one is, so the page can be scrolled to it.
    pub(crate) anchor: &'a NodeRef,
    /// How many occurrences have been drawn so far. Held by the caller because
    /// a run is drawn from `&self`, and the count has to survive the whole
    /// document rather than one run of it.
    pub(crate) seen: &'a Cell<usize>,
}

/// What a document is allowed to reach for, and what each of those resolves to.
///
/// A parameter rather than a lookup in here because *what exists* is the
/// caller's business; this only knows that a document may ask.
pub(crate) struct Links<'a> {
    /// What a name in an image reference stands for — a `src` attribute,
    /// whatever form it takes — and `None` for a name it does not know.
    pub(crate) image: &'a dyn Fn(&str) -> Option<AttrValue>,
    /// What a link destination means *inside the application*, if anything.
    ///
    /// A destination this answers is drawn as a press rather than as an address:
    /// see [`Tag::Link`]'s arm for why nothing here ever navigates.
    pub(crate) go: &'a dyn Fn(&str) -> Option<Callback<MouseEvent>>,
    /// What a ```` ```livemix ```` block names, if the caller draws it.
    ///
    /// **A demo is a fenced code block on purpose.** Everything that reads
    /// markdown understands one, so a page that names a demo still reads
    /// everywhere else as a short block saying what would have been there — and
    /// a name this does not answer for is drawn as exactly that, rather than
    /// vanishing.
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
            // An image's children are its alt text and nothing else; a node
            // inside one is a nested image or a link, neither of which an `alt`
            // can carry.
            Some(Frame::Image { .. }) => {}
            // A demo's body is its name and nothing else, exactly as an image's
            // is its alt text.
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

        // Matched case-insensitively over the lowercased copy, and *sliced* out
        // of the original: what is drawn is what the document says, however it
        // was typed into the field.
        let haystack = text.to_lowercase();
        let needle = highlight.needle.to_lowercase();
        let mut rest = 0usize;

        while let Some(found) = haystack[rest..].find(&needle) {
            let start = rest + found;
            let end = start + needle.len();

            // A lowercasing that changed a string's length would put the two out
            // of step, and slicing on a boundary that is not one panics. Rare
            // (the Turkish dotless i, the German sharp s), and the honest answer
            // is to stop marking rather than to mark the wrong characters.
            if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                break;
            }

            if start > rest {
                self.push(VNode::VText(VText::new(text[rest..start].to_owned())));
            }

            let nth = highlight.seen.get();
            highlight.seen.set(nth + 1);

            let mut mark = VTag::new("mark");
            mark.add_attribute("class", "help-hit");
            mark.add_child(VNode::VText(VText::new(text[start..end].to_owned())));

            // The one the reader was sent to says so, and carries the reference
            // the page is scrolled by.
            if nth == highlight.at {
                mark.add_attribute("class", "help-hit help-hit-current");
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
                // A name the caller does not answer for draws nothing. Not a
                // broken-image placeholder: the document is livemix's own, so a
                // missing picture is a mistake in the build rather than
                // something a reader can do anything about.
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

                // A name the caller does not answer for is drawn as the block it
                // was written as, so a page naming a demo this build has none of
                // says so rather than showing a hole.
                let Some(demo) = (self.links.demo)(name) else {
                    let mut code = VTag::new("code");
                    code.add_child(VNode::VText(VText::new(name.to_owned())));

                    let mut pre = VTag::new("pre");
                    pre.add_child(VNode::VTag(Rc::new(code)));
                    self.push(VNode::VTag(Rc::new(pre)));
                    return;
                };

                let mut wrapper = VTag::new("div");
                wrapper.add_attribute("class", "help-demo");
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
///
/// What the document may reach for is [`Links`], which is the caller's business
/// rather than this module's.
/// How a document is read, said once.
///
/// Shared by [`render`] and [`runs`] rather than written twice, because the two
/// have to agree about what a document contains: a search that found a phrase
/// the renderer never draws is a search that jumps to nothing.
fn parser(source: &str) -> Parser<'_> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);

    Parser::new_ext(source, options)
}

/// Every run of text a document renders, in the order it is drawn.
///
/// **The unit a search works in.** A run is one text node, which is what the
/// renderer draws and therefore what it can mark: a phrase straddling two of
/// them — half inside `**bold**` — is not found, and that is the honest cost of
/// the count and the highlighting being the same answer rather than two.
///
/// The markup itself is not searchable, which is the point: a reader looking for
/// "mixer" means the word, not the `](mixer)` that links to the page.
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
                // `<pre>` holding a `<code>`, which is what every stylesheet in
                // the world expects a code block to be. The language, when the
                // fence names one, rides as a class so a highlighter added later
                // has somewhere to look; nothing reads it today.
                Tag::CodeBlock(kind) => {
                    // A demo is a fence of its own, and what is inside it is the
                    // name of what to draw; see [`Links::demo`].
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

                    // Only when it is not the one a browser would assume, so an
                    // ordinary list stays an ordinary element.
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
                // Opened in another tab and told not to carry the page it left
                // with it. livemix is a mixer somebody is *using*: a link that
                // navigated away would take a running desk off the screen.
                // **A link that goes somewhere in the application is a press,
                // not an address.** One that leaves is an ordinary link opened
                // in a tab of its own; see the arm's own note.
                Tag::Link { dest_url, .. } => match (b.links.go)(&dest_url) {
                    Some(onclick) => {
                        let link = b.open("a");
                        link.add_attribute("class", "help-link");
                        // A real `href` would navigate on the press this is
                        // already answering, and an anchor without one is not
                        // something a keyboard reaches. `role` and `tabindex`
                        // are what make it a control rather than decoration.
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
                // Wrapped, because a wide table scrolls *inside* the document
                // rather than widening it — and the scrolling has to be the
                // wrapper's: `display: block` on a `<table>` takes it out of the
                // layout that makes a row a row. See `.help-table`.
                Tag::Table(_) => {
                    let wrapper = b.open("div");
                    wrapper.add_attribute("class", "help-table");

                    // **Not `.data-table`**, which it wore and which is not a
                    // table at all: that class is a two-column *grid* over
                    // `display: contents` rows, the shape the inspector's
                    // properties take. Given to a real `<table>` it lays out the
                    // `<thead>` and the `<tbody>` as its two cells, which is
                    // every heading running into the one beside it. A document's
                    // table is a table, and is styled as one.
                    b.open("table");
                }
                // A heading row is stated as a `thead` holding cells, with no
                // row of its own, so the row is opened here and closed with it.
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
                // Everything an option this build does not turn on would
                // produce: footnotes, definition lists, maths, metadata blocks,
                // and raw HTML blocks. Opening nothing means whatever is inside
                // still arrives, so the text of one is kept and its markup is
                // not.
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::TableHead => {
                    b.heading_row = false;
                    // The row, then the `thead` around it.
                    b.close();
                    b.close();
                }
                TagEnd::CodeBlock => {
                    // A demo is one frame; a code block is the `code` and the
                    // `pre` around it.
                    if matches!(b.stack.last(), Some(Frame::Demo { .. })) {
                        b.close();
                        continue;
                    }

                    b.close();
                    b.close();
                }
                TagEnd::Table => {
                    // The `table`, then the wrapper it scrolls in.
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
            // A break inside a line, which HTML collapses to a space; the source
            // wrapping at eighty columns is not something a reader should see.
            Event::SoftBreak => b.text("\n"),
            Event::HardBreak => {
                b.open("br");
                b.close();
            }
            Event::Rule => {
                b.open("hr");
                b.close();
            }
            // Raw HTML, and everything the disabled options would emit. Dropped
            // rather than rendered; see this module's own documentation.
            _ => {}
        }
    }

    // A document that ends inside something is a parser bug rather than a
    // reason to lose the text: close whatever is still open, innermost first.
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
            // The wrapper first: a wide table scrolls inside the document
            // rather than widening it, and the scrolling has to be something
            // other than the table. See `.help-table`.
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

        // A name nobody answers for leaves the paragraph and nothing in it.
        assert_eq!(elements("![a picture](missing)"), ["p"]);
    }

    /// The text survives whatever the markup around it did.
    /// **A demo is a fenced block the caller draws**, and a fence nobody answers
    /// for is drawn as the block it was written as.
    ///
    /// The fallback is the point: a page naming a demo this build has none of
    /// says so, where a hole would leave a paragraph pointing at nothing. It is
    /// also what makes the same page readable in anything else that renders
    /// markdown.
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

        // And unanswered, the block it was written as.
        let mut tags = Vec::new();
        walk(&render(source, &nowhere(), None), &mut |tag, _| {
            tags.push(tag.to_owned())
        });

        assert_eq!(tags, ["pre", "code"]);

        // An ordinary fence is still an ordinary fence.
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
