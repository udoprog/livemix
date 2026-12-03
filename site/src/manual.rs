use yew::prelude::*;

use sockel::{Card, CardGrid, Gap, GridSize, NavItem, NavList, PageHead, SectionHead, Stack};

use crate::{GITHUB, class};

pub struct Page {
    pub id: &'static str,
    pub title: &'static str,
    /// `tutorial`, `reference` or `hint`, as the page's header says.
    pub kind: &'static str,
    /// The page's file under `crates/web/assets/help`.
    pub file: &'static str,
    pub html: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/manual.rs"));

pub fn find(id: &str) -> Option<&'static Page> {
    PAGES.iter().find(|page| page.id == id)
}

fn href(id: &str) -> String {
    format!("#/manual/{id}")
}

/// The pages of each kind, in the order livemix lists them, under the
/// heading the navigation gives the kind.
fn groups() -> impl Iterator<Item = (&'static str, Vec<&'static Page>)> {
    KINDS.iter().filter_map(|(kind, heading)| {
        let pages = PAGES
            .iter()
            .filter(|page| page.kind == *kind)
            .collect::<Vec<_>>();
        (!pages.is_empty()).then_some((*heading, pages))
    })
}

#[derive(Properties, PartialEq)]
pub struct ManualProps {
    pub route: AttrValue,
}

#[function_component]
pub fn Manual(props: &ManualProps) -> Html {
    let article = if props.route.is_empty() {
        contents()
    } else {
        match find(&props.route) {
            Some(page) => html! {
                <>
                    <PageHead title={html! { page.title }} />
                    <div class={class::MARKDOWN}>
                        { Html::from_html_unchecked(AttrValue::Static(page.html)) }
                    </div>
                    <a href={source_href(page)} class={class::MUTED}>
                        { "View this page on GitHub" }
                    </a>
                </>
            },
            None => html! {
                <>
                    <PageHead title={html! { "Page not found" }} />
                    <p>
                        { "That page does not exist in the manual. Start from " }
                        <a href={href("")}>{ "its contents" }</a>
                        { "." }
                    </p>
                </>
            },
        }
    };

    html! {
        <div class={class::MANUAL}>
            <aside class={class::MANUAL_NAV}>
                <Stack gap={Gap::Loose}>
                    <NavList label="The manual" value={props.route.clone()}
                        items={vec![NavItem::new("", "Contents").href(href(""))]} />
                    { for groups().map(|(heading, pages)| html! {
                        <Stack gap={Gap::Snug}>
                            <SectionHead title={html! { heading }} class={sockel::class::LABEL} />
                            <NavList label={heading} value={props.route.clone()}
                                items={pages.iter().map(|page| NavItem::new(page.id, page.title).href(href(page.id))).collect::<Vec<_>>()} />
                        </Stack>
                    }) }
                </Stack>
            </aside>
            <main class={class::MANUAL_PAGE}>
                <Stack gap={Gap::Loose}>{ article }</Stack>
            </main>
        </div>
    }
}

/// The manual's own text lives in livemix, where Help shows the same pages.
fn source_href(page: &Page) -> String {
    format!("{GITHUB}/blob/main/crates/web/assets/help/{}", page.file)
}

fn contents() -> Html {
    html! {
        <>
            <PageHead title={html! { "The livemix manual" }} />
            <p>
                { "These are the same pages built into livemix under " }<strong>{ "Help" }</strong>
                { ", available here to read before installing or while away from your mixer. \
                   Start with " }
                <a href={href("introduction")}>{ "Welcome to livemix" }</a>
                { " if you are new, or browse the topics below. The source lives in " }
                <a href={format!("{GITHUB}/tree/main/crates/web/assets/help")}>{ "the repository" }</a>
                { "." }
            </p>
            { for groups().map(|(heading, pages)| html! {
                <Stack gap={Gap::Snug}>
                    <SectionHead title={html! { heading }} />
                    <CardGrid size={GridSize::Wide}>
                        { for pages.iter().map(|page| html! {
                            <Card tag="li" gap={Gap::Snug}>
                                <a href={href(page.id)}><strong>{ page.title }</strong></a>
                            </Card>
                        }) }
                    </CardGrid>
                </Stack>
            }) }
        </>
    }
}
