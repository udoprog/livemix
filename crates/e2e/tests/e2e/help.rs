//! The introduction livemix puts up the first time it is opened.
//!
//! **Every other test in the suite starts with it answered** — it is drawn over
//! the workspace, so nothing underneath it can be pressed. These are the two
//! that ask for it (`tutorial` in the `harness!` list), and between them they
//! cover the only two ways it goes away: for now, and for good.

use e2e::prelude::*;

/// The panel, and the parts of it that say what is being read.
const HELP: &str = "[data-test='help']";
const TITLE: &str = "[data-test='help-title']";
const BODY: &str = "[data-test='help-body']";

/// The two answers: away until the next time this page is opened, and away for
/// good.
const LATER: &str = "[data-test='help-later']";
const DONE: &str = "[data-test='help-done']";

/// The mixer's Edit toggle, which is a press *underneath* the sheet: what makes
/// an overlay an overlay is that this cannot be reached while it is up.
const EDIT: &str = "[data-test='mix-edit']";

/// The windows menu, and the row in it that asks for the introduction back.
const WINDOWS: &str = "[data-test='status-windows']";
const SHOW_HELP: &str = "[data-test='status-help']";

/// **A livemix nobody has answered introduces itself**, and the introduction is
/// prose with a picture in it rather than a paragraph of chrome.
///
/// The picture is the half worth asserting on: it is bundled with the frontend
/// and named from the markdown, so an image element on the page is the whole of
/// that path working — the list, the reference, and the `data:` URL between
/// them. A name nothing answers for draws no element at all.
#[tracing::instrument(skip_all)]
pub async fn the_introduction_is_shown_over_the_workspace(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_count(HELP, 1).await?;
    driver.wait_texts(TITLE, ["Welcome to livemix"]).await?;

    // Markdown, rendered: the headings the source writes, and the picture it
    // names.
    driver.wait_count(&format!("{BODY} h2"), 3).await?;
    driver.wait_count(&format!("{BODY} img"), 1).await?;

    let src = driver
        .find_one_by(&format!("{BODY} img"))
        .await?
        .attr("src")
        .await?;

    assert!(
        src.starts_with("data:image/svg+xml;base64,"),
        "the picture is bundled rather than fetched: {src}"
    );

    // And it is over the workspace: the mixer is behind it, and the pencil in
    // its titlebar is not something a hand can reach.
    driver.wait_count(EDIT, 1).await?;
    let blocked = driver.find_one_by(EDIT).await?.click().await;
    assert!(blocked.is_err(), "the sheet takes the press");

    Ok(())
}

/// **Closing it is for now; answering it is for good.**
///
/// The two are one gesture apart on screen and are the whole of what the stored
/// cutoff is for, so they are asserted the only way that tells them apart: by
/// reloading the page, which is a new browser window as far as the server is
/// concerned.
#[tracing::instrument(skip_all)]
pub async fn closing_is_for_now_and_answering_is_for_good(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count(HELP, 1).await?;

    // Put away, and the workspace is reachable again.
    driver.find_one_by(LATER).await?.click().await?;
    driver.wait_count(HELP, 0).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // But nothing was stored, so the next window is told all over again.
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(HELP, 1).await?;

    // Answered, and it stays answered — the cutoff is a row in the database,
    // which is what makes this a fact about the reader rather than about the
    // page they happened to be looking at.
    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(HELP, 0).await?;

    Ok(())
}

/// **Answered is not gone**: the windows menu asks for the introduction back.
///
/// It is the one row in that menu that does not stand for a window, and it shows
/// the introduction *whole* — a reader who has answered it is owed nothing, so a
/// press that only offered what was outstanding would offer nothing at all,
/// which is exactly the reader most likely to press it.
#[tracing::instrument(skip_all)]
pub async fn the_introduction_can_be_asked_for_again(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Answered, so nothing is owed and nothing is drawn.
    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;

    driver.wait_count(HELP, 1).await?;
    driver.wait_texts(TITLE, ["Welcome to livemix"]).await?;

    // And the press wears off with the sheet: closing it leaves it closed rather
    // than putting it straight back on the next render.
    driver.find_one_by(LATER).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    // Twice, because asking is a flag and a flag that was not cleared is one
    // that answers only once.
    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(HELP, 1).await?;

    Ok(())
}

/// The rail down the side of the manual, and one page in it.
const RAIL: &str = "[data-test='help-rail']";
const PAGES: &str = "[data-test='help-page']";
const PAGE: &str = "[data-test='help-page'][data-page='port-matching']";

/// A link written from one page of the manual to another.
const LINK: &str = "[data-test='help-body'] a.help-link";

/// **Asked for, help is the manual: a rail of pages, and links between them.**
///
/// Two claims that only hold together. The rail is what makes the manual
/// something to read rather than a page somebody was handed, and it is drawn
/// *only* when help was asked for — what is owed is paged through instead, for
/// the reason the module header gives. And a link from one page to another goes
/// there rather than navigating: livemix is a mixer somebody is using, and a
/// link that left would take a running desk off the screen.
#[tracing::instrument(skip_all)]
pub async fn the_manual_is_a_rail_of_pages_that_link_to_each_other(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // What is owed is the introduction alone, and it has no rail.
    driver.wait_count(HELP, 1).await?;
    driver.wait_count(RAIL, 0).await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    // Asked for, it is the whole manual.
    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;

    driver.wait_count(RAIL, 1).await?;

    let pages = driver.find_all(By::Css(PAGES)).await?;
    ensure!(
        pages.len() > 1,
        "the manual is one page: {} in the rail",
        pages.len()
    );

    // The introduction is still the first of them, which is what makes the
    // listed order the manual's own.
    driver.wait_texts(TITLE, ["Welcome to livemix"]).await?;

    // A page is gone to by pressing its row.
    driver.find_one_by(PAGE).await?.click().await?;
    driver.wait_texts(TITLE, ["Port matching"]).await?;

    // And gone to from another page's prose. `The mixer` links to it, so going
    // there and pressing the link lands back where the rail just did.
    driver
        .find_one_by("[data-test='help-page'][data-page='mixer']")
        .await?
        .click()
        .await?;
    driver.wait_texts(TITLE, ["The mixer"]).await?;

    driver.snapshot("help-manual").await?;
    driver.wait_count(LINK, 1).await?;
    driver.find_one_by(LINK).await?.click().await?;
    driver.wait_texts(TITLE, ["Port matching"]).await?;

    Ok(())
}
