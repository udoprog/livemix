//! The introduction livemix puts up the first time it is opened.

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
const WINDOWS: &str = "[data-test='toolbar-windows']";
const SHOW_HELP: &str = "[data-test='toolbar-help']";

/// **A livemix nobody has answered introduces itself**, and the introduction is
/// prose with a picture in it rather than a paragraph of chrome.
#[tracing::instrument(skip_all)]
pub async fn the_introduction_is_shown_over_the_workspace(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_count(HELP, 1).await?;
    driver.wait_texts(TITLE, ["Welcome to livemix"]).await?;

    driver.wait_count(&format!("{BODY} h2"), 3).await?;
    driver.wait_count(&format!("{BODY} img"), 1).await?;

    let base = driver.find_one_by("body").await?.css("font-size").await?;
    let base = base.trim_end_matches("px").parse::<f64>()?;
    // The rewritten introduction has several paragraphs; sample its prose scale.
    let paragraph = driver
        .find_one_by(&format!("{BODY} > p:first-of-type"))
        .await?;
    let prose = paragraph.css("font-size").await?;
    let prose = prose.trim_end_matches("px").parse::<f64>()?;
    ensure!(
        (prose / base - 0.8).abs() < 0.01,
        "help prose is {prose}px against a {base}px base; expected the 0.8 detail scale"
    );

    let pane = driver.find_one_by(BODY).await?.rect().await?;
    for (tag, marker) in [("ol", "decimal"), ("ul", "disc")] {
        let list = driver.find_one_by(&format!("{BODY} > {tag}")).await?;
        let item = driver
            .find_one_by(&format!("{BODY} > {tag} > li:first-child"))
            .await?;
        let font = item.css("font-size").await?;
        let font = font.trim_end_matches("px").parse::<f64>()?;
        let padding = list.css("padding-left").await?;
        let padding = padding.trim_end_matches("px").parse::<f64>()?;
        let item = item.rect().await?;
        ensure!(
            padding >= 1.5 * font - 0.1,
            "help {tag} marker gutter is {padding}px at {font}px; expected at least 1.5em"
        );
        ensure!(
            item.x - padding >= pane.x - 0.1,
            "help {tag} marker gutter starts at {}px, left of pane {}px",
            item.x - padding,
            pane.x
        );
        let style = list.css("list-style-type").await?;
        ensure!(
            style == marker,
            "help {tag} marker is {style}, expected {marker}"
        );
    }

    let src = driver
        .find_one_by(&format!("{BODY} img"))
        .await?
        .attr("src")
        .await?;

    assert!(
        src.starts_with("data:image/svg+xml;base64,"),
        "the picture is bundled rather than fetched: {src}"
    );

    driver.wait_count(EDIT, 1).await?;
    let blocked = driver.find_one_by(EDIT).await?.click().await;
    assert!(blocked.is_err(), "the sheet takes the press");

    Ok(())
}

/// **Closing it is for now; answering it is for good.**
#[tracing::instrument(skip_all)]
pub async fn closing_is_for_now_and_answering_is_for_good(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count(HELP, 1).await?;

    driver.find_one_by(LATER).await?.click().await?;
    driver.wait_count(HELP, 0).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(HELP, 1).await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(HELP, 0).await?;

    Ok(())
}

/// **Answered is not gone**: the windows menu asks for the introduction back.
#[tracing::instrument(skip_all)]
pub async fn the_introduction_can_be_asked_for_again(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;

    driver.wait_count(HELP, 1).await?;
    driver.wait_texts(TITLE, ["Welcome to livemix"]).await?;

    driver.find_one_by(LATER).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(HELP, 1).await?;

    Ok(())
}

/// A page as narrow as a phone held upright, which is narrower than either
/// browser will open a window.
const PHONE: f64 = 320.0;

/// **At a phone-narrow page both answers to the introduction stay on screen,
/// with nothing cut off either label.**
/// The page is held to the width, and so is the overlay, since a fixed overlay
/// spans the window rather than the page.
#[tracing::instrument(skip_all)]
pub async fn the_introductions_answers_fit_a_phone_narrow_page(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count(HELP, 1).await?;

    let page = driver.find_one_by("html").await?;
    driver
        .set_style(&page, "width", &format!("{PHONE}px"))
        .await?;

    let overlay = driver.find_one_by(HELP).await?;
    driver
        .set_style(&overlay, "width", &format!("{PHONE}px"))
        .await?;

    let width = overlay.rect().await?.width;

    ensure!(
        (width - PHONE).abs() < 1.0,
        "the overlay came out {width}px wide when held to {PHONE}px"
    );

    for answer in [DONE, LATER] {
        let button = driver.find_one_by(answer).await?;
        let rect = button.rect().await?;

        ensure!(
            rect.x >= -0.5 && rect.x + rect.width <= width + 0.5,
            "{answer} runs {}..{} on a {width}px page",
            rect.x,
            rect.x + rect.width
        );

        let whole = button.prop("scrollWidth").await?.parse::<f64>()?;
        let shown = button.prop("clientWidth").await?.parse::<f64>()?;

        ensure!(
            whole <= shown,
            "{answer} shows {shown}px of a {whole}px label on a {width}px page"
        );
    }

    Ok(())
}

/// The rail down the side of the manual: a standing `<menu>` of pages where the
/// panel is wide enough for one, and one button with the pages behind it where
/// it is not. Either way there is exactly one of it, so a count says the manual
/// is open; a count of the *pages* opens the rail first, since a folded one
/// keeps them until it is asked.
const RAIL: &str = "[data-test='help-rail']";
const PAGES: &str = "[data-test='select-option']";
const PAGE: &str = "[data-test='select-option'][data-choice='port-matching']";

/// Turn the manual to one page: open the rail, and press that page's answer.
async fn turn_to(driver: &TestDriver, page: &str) -> Result<()> {
    driver.choose("help-rail", page).await
}

/// A link written from one page of the manual to another.
const LINK: &str = "[data-test='help-body'] a.help-link";

/// **Asked for, help is the manual: a rail of pages, and links between them.**
#[tracing::instrument(skip_all)]
pub async fn the_manual_is_a_rail_of_pages_that_link_to_each_other(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_count(HELP, 1).await?;
    driver.wait_count(RAIL, 0).await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;

    driver.wait_count(RAIL, 1).await?;
    driver.wait_texts(TITLE, ["Welcome to livemix"]).await?;

    driver.open_choices("help-rail").await?;

    driver
        .wait_until("the rail to open on its pages", async || {
            Ok(!driver.find_all(By::Css(PAGES)).await?.is_empty())
        })
        .await?;

    let pages = driver.find_all(By::Css(PAGES)).await?;
    ensure!(
        pages.len() > 1,
        "the manual is one page: {} behind the rail",
        pages.len()
    );

    driver.press_nth(PAGE, 0).await?;
    driver.wait_texts(TITLE, ["Port matching"]).await?;

    turn_to(driver, "mixer").await?;
    driver.wait_texts(TITLE, ["The mixer"]).await?;

    let body = driver.find_one_by(BODY).await?;
    let prose = body.css("font-size").await?;
    let prose = prose.trim_end_matches("px").parse::<f64>()?;
    let mut top_margins = Vec::new();

    for (tag, scale) in [("h2", 1.25), ("h3", 1.1)] {
        // A manual page has multiple sections; sample each heading level's style.
        let heading = driver
            .find_one_by(&format!("{BODY} > {tag}:first-of-type"))
            .await?;
        let size = heading.css("font-size").await?;
        let size = size.trim_end_matches("px").parse::<f64>()?;
        ensure!(
            (size / prose - scale).abs() < 0.01,
            "help {tag} is {size}px at {prose}px prose; expected {scale}em"
        );
        let margin = heading.css("margin-top").await?;
        top_margins.push(margin.trim_end_matches("px").parse::<f64>()?);
    }

    ensure!(
        top_margins[1] < top_margins[0],
        "help h3 needs less top spacing than h2: h2={}px, h3={}px",
        top_margins[0],
        top_margins[1]
    );

    driver.snapshot("help-manual").await?;

    driver
        .wait_texts(
            LINK,
            ["MIDI", "Port matching", "Effects", "Control surfaces"],
        )
        .await?;
    driver.press_nth(LINK, 1).await?;
    driver.wait_texts(TITLE, ["Port matching"]).await?;

    turn_to(driver, "peers").await?;
    driver.wait_texts(TITLE, ["Networking"]).await?;
    let networking = driver.find_one_by(BODY).await?.text().await?;
    ensure!(networking.contains("Use a MIDI controller connected to one machine"));
    ensure!(networking.contains("Shared by other machines"));
    ensure!(networking.contains("the key and signal travel in clear text"));
    driver.wait_texts(LINK, ["MIDI"]).await?;
    driver.press_nth(LINK, 0).await?;
    driver.wait_texts(TITLE, ["MIDI"]).await?;
    driver
        .wait_texts(LINK, ["Networking", "Port matching"])
        .await?;
    driver.press_nth(LINK, 0).await?;
    driver.wait_texts(TITLE, ["Networking"]).await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn control_surface_help_is_reached_from_the_rail_links_and_search(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;
    driver.open_window("toolbar-help").await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "control-surfaces").await?;
    driver.wait_texts(TITLE, ["Control surfaces"]).await?;
    let body = driver.find_one_by(BODY).await?.text().await?;
    ensure!(body.contains("on-screen grid") && body.contains("live reference"));
    ensure!(body.contains("Closing the window keeps the surface"));
    driver.wait_texts(LINK, ["the mixer", "MIDI"]).await?;
    driver.press_nth(LINK, 0).await?;
    driver.wait_texts(TITLE, ["The mixer"]).await?;
    driver.press_nth(LINK, 3).await?;
    driver.wait_texts(TITLE, ["Control surfaces"]).await?;
    driver.press_nth(LINK, 1).await?;
    driver.wait_texts(TITLE, ["MIDI"]).await?;

    driver
        .find_one_by(SEARCH)
        .await?
        .send_keys("live reference")
        .await?;
    driver.wait_texts(TITLE, ["Control surfaces"]).await?;
    driver.wait_count(CURRENT, 1).await?;
    ensure!(
        driver
            .find_one_by(CURRENT)
            .await?
            .text()
            .await?
            .to_lowercase()
            .contains("live reference")
    );
    driver.find_one_by(SEARCH).await?.clear().await?;
    driver
        .find_one_by(SEARCH)
        .await?
        .send_keys("zzzznotasurfacewordzzzz")
        .await?;
    driver.wait_count(MARKS, 0).await?;
    driver.wait_count(CURRENT, 0).await?;
    Ok(())
}

/// The search field, what it says it found, and the press that walks it.
const SEARCH: &str = "[data-test='help-search']";
const HITS: &str = "[data-test='help-hits']";
const FORWARD: &str = "[data-test='help-forward']";

/// A heading cell of a table in the manual. `Port matching` has them: what each
/// comparison means, and what each way of writing one is written back as.
const TABLE_HEAD: &str = "[data-test='help-body'] .help-table th";
const TABLE: &str = "[data-test='help-body'] .help-table table";

/// Every occurrence on the page being read, and the one the reader was sent to.
const MARKS: &str = "[data-test='help-body'] mark.help-hit";
const CURRENT: &str = "[data-test='help-body'] mark.help-hit-current";

/// **A search runs over the whole manual and sends the reader to what it
/// found.**
#[tracing::instrument(skip_all)]
pub async fn a_search_crosses_the_manual_and_marks_what_it_found(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    driver.wait_count(MARKS, 0).await?;

    driver.find_one_by(SEARCH).await?.send_keys("rule").await?;

    driver
        .wait_until("the search to say what it found", async || {
            Ok(driver.find_one_by(HITS).await?.text().await?.contains('/'))
        })
        .await?;

    driver.wait_count(CURRENT, 1).await?;

    let marks = driver.find_all(By::Css(MARKS)).await?;
    ensure!(
        !marks.is_empty(),
        "the current occurrence is marked but none of them are"
    );

    driver.snapshot("help-search").await?;

    let landed = driver.find_one_by(TITLE).await?.text().await?;
    ensure!(
        landed != "Welcome to livemix",
        "the search stayed on the page it started on"
    );

    let reading = driver.find_one_by(HITS).await?.text().await?;
    ensure!(
        reading.starts_with("1/"),
        "a fresh search starts at its first occurrence: {reading}"
    );

    driver.find_one_by(FORWARD).await?.click().await?;

    driver
        .wait_until("the reading to move to the next occurrence", async || {
            Ok(driver.find_one_by(HITS).await?.text().await? != reading)
        })
        .await?;

    driver.wait_count(CURRENT, 1).await?;

    turn_to(driver, "mixer").await?;

    driver.wait_texts(TITLE, ["The mixer"]).await?;

    turn_to(driver, "port-matching").await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    let tables = driver.find_all(By::Css(TABLE)).await?;
    ensure!(!tables.is_empty(), "the page that has tables has none");

    for table in tables {
        let display = table.css("display").await?;
        ensure!(
            display == "table",
            "a table in the manual is laid out as {display}"
        );
    }

    let heads = driver.find_all(By::Css(TABLE_HEAD)).await?;
    ensure!(heads.len() >= 2, "a table with one heading is not a table");

    for cell in heads {
        let display = cell.css("display").await?;
        ensure!(display == "table-cell", "a heading cell is {display}");
    }

    let standing = driver.find_one_by(HITS).await?.text().await?;
    ensure!(
        standing.contains('/'),
        "walking away from a hit lost the search: {standing}"
    );

    driver
        .find_one_by("[data-test='help-search-clear']")
        .await?
        .click()
        .await?;

    driver.wait_count(MARKS, 0).await?;

    let cleared = driver.find_one_by(SEARCH).await?.value().await?;
    ensure!(cleared.is_empty(), "the field still reads {cleared:?}");

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    Ok(())
}

/// A demo set into a page of the manual, and the routing matrix inside it.
const DEMO: &str = "[data-test='help-body'] .help-demo[data-demo='routing']";
const DEMO_CELL: &str = "[data-test='help-body'] .help-demo [data-test='routing-direct-cell']";

/// **A demo in the manual is the real control, on a desk that is not.**
#[tracing::instrument(skip_all)]
pub async fn a_demo_in_the_manual_is_the_real_control(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "mixer").await?;

    driver.wait_texts(TITLE, ["The mixer"]).await?;
    driver.wait_count(DEMO, 1).await?;

    driver
        .wait_until("the demo's own matrix", async || {
            Ok(!driver.find_all(By::Css(DEMO_CELL)).await?.is_empty())
        })
        .await?;

    let named = driver.find_one_by(DEMO).await?.prop("textContent").await?;

    ensure!(
        named.contains("Vocal") && named.contains("Main L/R"),
        "the demo drew a matrix over nothing: {named:?}"
    );

    driver.find_one_by(DEMO).await?.scroll_into_view().await?;
    driver.snapshot("help-demo").await?;

    Ok(())
}

/// The rules demo, and the graph it is written against.
const RULES_DEMO: &str = "[data-test='help-body'] .help-demo[data-demo='rules']";
const GRAPH_DEMO: &str = "[data-test='help-body'] .help-demo[data-demo='inspector']";

/// **A rule can be written in the manual, and it matches a real graph.**
#[tracing::instrument(skip_all)]
pub async fn a_rule_can_be_written_in_the_manual(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "port-matching").await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    let graph = driver
        .find_one_by(GRAPH_DEMO)
        .await?
        .prop("textContent")
        .await?;

    ensure!(
        graph.contains("Scarlett 2i2") && graph.contains("Firefox"),
        "the manual's graph has no nodes on it: {graph:?}"
    );

    driver
        .wait_count(&format!("{RULES_DEMO} [data-test='rule-input']"), 0)
        .await?;

    driver
        .press_nth(&format!("{RULES_DEMO} [data-test='rule-add']"), 0)
        .await?;

    let field = format!("{RULES_DEMO} [data-test='rule-input']");
    driver.wait_count(&field, 1).await?;

    driver
        .wait_count(&format!("{RULES_DEMO} [data-test='rule-no-matches']"), 1)
        .await?;

    let input = driver.find_one_by(&field).await?;
    input.clear().await?;
    input.send_keys("application.name = \"Firefox\"").await?;

    driver
        .wait_count(&format!("{RULES_DEMO} [data-test='rule-no-matches']"), 0)
        .await?;

    let matched = driver
        .find_one_by(RULES_DEMO)
        .await?
        .prop("textContent")
        .await?;

    ensure!(
        matched.contains("Firefox"),
        "a rule out of the manual's own examples matched nothing: {matched:?}"
    );

    driver
        .find_one_by(RULES_DEMO)
        .await?
        .scroll_into_view()
        .await?;
    driver.snapshot("help-rules").await?;

    Ok(())
}

/// **The inspector is narrowed by a rule, not by a search over its text.**
#[tracing::instrument(skip_all)]
pub async fn the_inspector_is_narrowed_by_a_rule(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    let field = format!("{GRAPH_DEMO} [data-test='inspector-filter']");
    let rows = format!("{GRAPH_DEMO} [data-test='inspector-open']");
    let invalid = format!("{GRAPH_DEMO} [data-test='inspector-filter'].invalid");

    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "port-matching").await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;
    driver.wait_count(&field, 1).await?;

    let all = driver.find_all(By::Css(&rows)).await?.len();

    ensure!(
        all > 1,
        "the manual's inspector is drawing {all} nodes, so there is nothing here \
         a filter could narrow"
    );

    let input = driver.find_one_by(&field).await?;
    input.clear().await?;
    input.send_keys("application.name = \"Firefox\"").await?;

    driver.wait_count(&rows, 1).await?;

    let left = driver
        .find_one_by(GRAPH_DEMO)
        .await?
        .prop("textContent")
        .await?;

    ensure!(
        left.contains("Firefox") && !left.contains("Scarlett"),
        "the filter left {left:?}, which is not the one node the rule catches"
    );

    driver
        .find_one_by(GRAPH_DEMO)
        .await?
        .scroll_into_view()
        .await?;
    driver.snapshot("inspector-filter").await?;

    input.send_keys("\u{e003}").await?;

    driver.wait_count(&invalid, 1).await?;
    driver.wait_count(&rows, 1).await?;

    input.send_keys(&"\u{e003}".repeat(40)).await?;

    driver.wait_count(&rows, all).await?;
    driver.wait_count(&invalid, 0).await?;

    Ok(())
}

/// **A rule tried out in the inspector is given to a channel from there.**
#[tracing::instrument(skip_all)]
pub async fn a_rule_tried_in_the_inspector_is_given_to_a_channel(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    let field = format!("{GRAPH_DEMO} [data-test='inspector-filter']");
    let wire = format!("{GRAPH_DEMO} [data-test='inspector-wire']");
    let strips = "[data-test='inspector-wire-strip']";
    let sides = "[data-test='inspector-wire-side']";
    let back = "[data-test='inspector-wire-back']";
    let wired = "[data-test='inspector-wire-side'] icon[name='check']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "port-matching").await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;
    driver.wait_count(&wire, 1).await?;

    ensure!(
        !driver.find_one_by(&wire).await?.enabled().await?,
        "the press that gives a rule to a channel is live with no rule to give"
    );

    let input = driver.find_one_by(&field).await?;
    input.clear().await?;
    input.send_keys("application.name = \"Firefox\"").await?;

    driver
        .wait_until("the wiring press to come alive", async || {
            driver.find_one_by(&wire).await?.enabled().await
        })
        .await?;

    driver.find_one_by(&wire).await?.click().await?;
    driver.wait_count(strips, 5).await?;

    driver.snapshot("inspector-wire").await?;

    driver.press_nth(strips, 2).await?;
    driver.wait_count(sides, 2).await?;
    driver.wait_count(wired, 0).await?;

    driver.press_nth(sides, 0).await?;
    driver.wait_count(wired, 1).await?;

    driver.press_nth(back, 0).await?;
    driver.wait_count(strips, 5).await?;

    Ok(())
}

/// **A row of the matrix reaches what the device behind it publishes.**
#[tracing::instrument(skip_all)]
pub async fn the_matrix_reaches_the_inspector_by_a_rule(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    let name = format!(
        "{MATRIX_DEMO} [data-test='routing-head'][data-axis='from'][data-kind='device'] \
         [data-test='routing-line-menu']"
    );

    let inspect = "[data-test='routing-inspect']";
    let filter = "[data-test='inspector-filter']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "port-matching").await?;

    driver.wait_count(&name, 4).await?;
    driver.context_press_nth(&name, 0).await?;

    driver.wait_count(inspect, 1).await?;
    driver.find_one_by(inspect).await?.click().await?;

    driver
        .find_one_by("[data-test='help-close']")
        .await?
        .click()
        .await?;

    driver.wait_count(HELP, 0).await?;

    driver.wait_count(filter, 1).await?;

    let written = driver.find_one_by(filter).await?.value().await?;

    ensure!(
        written == "node.name = \"Firefox\"",
        "the matrix handed the inspector {written:?} rather than a rule naming \
         the device the press was on"
    );

    Ok(())
}

/// The matrix demo on this page, and the two states of a cell this test is
/// about.
const MATRIX_DEMO: &str = "[data-test='help-body'] .help-demo[data-demo='routing']";

/// Its two axes, and what each of them is read by: livemix's own inputs across
/// the top, one column apiece until a column is opened into its channels; the
/// machine's devices down the side, one row apiece until a row is opened into
/// the ports that device publishes. A head appears exactly where a run does.
const DEMO_COLUMN: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                           [data-test='routing-line'][data-axis='to'][data-side='input']";
const DEMO_COLUMN_HEAD: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                                [data-test='routing-head'][data-axis='to'][data-kind='port']\
                                [data-side='input']";
const DEMO_ROW: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                        [data-test='routing-line'][data-axis='from'][data-kind='device']";
const DEMO_ROW_HEAD: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                             [data-test='routing-head'][data-axis='from'][data-kind='device']";

/// The press that opens one of them out. It is the same control on both axes, so
/// what tells two of them apart is the band it stands in — the run's own axis
/// and what kind of thing that run is.
const OPEN_PORT: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                         [data-test='routing-actions'][data-axis='to'][data-side='input'] \
                         [data-test='routing-open']";
const OPEN_NODE: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                         [data-test='routing-actions'][data-axis='from'][data-kind='device'] \
                         [data-test='routing-open']";

/// And the one that has something to open, which is not every one of them: both
/// axes draw the press on every run and grey the ones with nothing behind them,
/// so an index taken over all of them would as often as not press an inert one.
const OPEN_PORT_LIVE: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                              [data-test='routing-actions'][data-axis='to'][data-side='input'] \
                              [data-test='routing-open']:not([aria-disabled])";

/// The crosspoints, and the ones that are a link livemix keeps. **Only the
/// crossings with the machine**, which is what this page is about: the merged
/// matrix draws this desk's own routes in the same grid, and an unscoped
/// `.link-toggle` would count those too and index into one of them.
const DEMO_TICK: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                         [data-test='routing-link-cell'] .link-toggle";
const DEMO_ON: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                       [data-test='routing-link-cell'] .link-toggle.on";

/// **A link somebody else made is a third state, and pressing it adopts it.**
#[tracing::instrument(skip_all)]
pub async fn the_matrix_offers_to_adopt_a_link_somebody_else_made(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const UNADOPTED: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                             [data-test='routing-link-cell'] .link-toggle.unadopted";
    const LINKED: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                          [data-test='routing-link-cell'] .link-toggle.on";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "port-matching").await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    driver
        .wait_until("the matrix demo's cells", async || {
            Ok(!driver.find_all(By::Css(MATRIX_DEMO)).await?.is_empty())
        })
        .await?;

    driver.wait_count(UNADOPTED, 1).await?;
    driver.wait_count(LINKED, 0).await?;

    driver.find_all(By::Css(UNADOPTED)).await?[0]
        .scroll_into_view()
        .await?;

    driver.snapshot("matrix-unadopted").await?;
    driver.press_nth(UNADOPTED, 0).await?;

    driver.wait_count(LINKED, 1).await?;
    driver.wait_count(UNADOPTED, 0).await?;

    Ok(())
}

/// **A port is one column of the matrix until it is opened out.**
#[tracing::instrument(skip_all)]
pub async fn a_port_is_one_column_of_the_matrix_until_it_is_opened(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "port-matching").await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    driver.wait_count(DEMO_COLUMN, 3).await?;
    driver.wait_count(DEMO_COLUMN_HEAD, 3).await?;

    driver.wait_count(OPEN_PORT, 3).await?;
    driver.wait_count(OPEN_PORT_LIVE, 1).await?;

    driver.wait_count(DEMO_ON, 0).await?;
    driver.press_nth(DEMO_TICK, 2).await?;
    driver.wait_count(DEMO_ON, 1).await?;

    driver.find_all(By::Css(OPEN_PORT_LIVE)).await?[0]
        .scroll_into_view()
        .await?;

    driver.press_nth(OPEN_PORT_LIVE, 0).await?;

    driver.wait_count(DEMO_COLUMN, 4).await?;
    driver.wait_count(DEMO_COLUMN_HEAD, 3).await?;
    driver.wait_count(DEMO_ON, 2).await?;

    driver.snapshot("matrix-opened").await?;

    driver.press_nth(OPEN_PORT_LIVE, 0).await?;
    driver.wait_count(DEMO_COLUMN, 3).await?;
    driver.wait_count(DEMO_ON, 1).await?;

    driver.press_nth(DEMO_TICK, 2).await?;
    driver.wait_count(DEMO_ON, 0).await?;

    Ok(())
}

/// **And a node out in the graph is one row until it is opened**, with the
/// pairing a press on a collapsed crosspoint writes being the natural fold.
#[tracing::instrument(skip_all)]
pub async fn a_node_is_one_row_of_the_matrix_until_it_is_opened(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "port-matching").await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    driver.wait_count(DEMO_ROW, 4).await?;
    driver.wait_count(DEMO_ROW_HEAD, 4).await?;
    driver.wait_count(OPEN_NODE, 4).await?;

    driver.wait_count(DEMO_ON, 0).await?;
    driver.press_nth(DEMO_TICK, 2).await?;
    driver.wait_count(DEMO_ON, 1).await?;

    driver.press_nth(OPEN_NODE, 0).await?;
    driver.press_nth(OPEN_PORT_LIVE, 0).await?;

    driver.wait_count(DEMO_ROW_HEAD, 4).await?;
    driver.wait_count(DEMO_COLUMN, 4).await?;
    driver.wait_count(DEMO_ON, 2).await?;

    let cells = driver.find_all(By::Css(DEMO_TICK)).await?;

    ensure!(
        cells.len() >= 8,
        "the matrix lost its rows: {}",
        cells.len()
    );

    for (at, on) in [(2, true), (3, false), (6, false), (7, true)] {
        let class = cells[at].attr("class").await?;
        let linked = class.split_whitespace().any(|class| class == "on");

        ensure!(
            linked == on,
            "the fold wrote a square rather than a diagonal: cell {at} is {class:?}"
        );
    }

    driver.find_all(By::Css(DEMO_ROW)).await?[0]
        .scroll_into_view()
        .await?;

    driver.snapshot("matrix-node-opened").await?;

    driver.press_nth(OPEN_NODE, 0).await?;
    driver.wait_count(DEMO_ROW, 4).await?;
    driver.wait_count(DEMO_ROW_HEAD, 4).await?;
    driver.wait_count(DEMO_ON, 2).await?;

    Ok(())
}

/// The bar of the first meter on a demo, which is drawn as what it *covers*.
const DEMO_METER: &str = "[data-test='help-body'] .help-demo line-meter .cover";

/// **A demo has something going through it.**
#[tracing::instrument(skip_all)]
pub async fn a_demo_has_something_going_through_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "port-matching").await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    async fn bar(driver: &TestDriver) -> Result<String> {
        let found = driver.find_all(By::Css(DEMO_METER)).await?;
        let first = found.first().context("the demo drew no meter at all")?;
        first.attr("style").await
    }

    let first = bar(driver).await?;
    ensure!(!first.is_empty(), "a meter on the demo draws no bar");

    driver
        .wait_until("the demo's meter to move", async || {
            Ok(bar(driver).await? != first)
        })
        .await?;

    Ok(())
}

/// **A node's name fills the column, is set against the left of it, and what is
/// past the cap wraps rather than being cut.**
#[tracing::instrument(skip_all)]
pub async fn a_nodes_name_wraps_inside_the_cap_on_its_column(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NODE: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                        [data-test='routing-head'][data-axis='from'][data-kind='device'] \
                        .graph-node";
    const HEAD: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                        [data-test='routing-head'][data-axis='from'][data-kind='device']";
    const LABEL: &str =
        "[data-test='help-body'] .help-demo[data-demo='routing'] .graph-node > span";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "port-matching").await?;

    driver
        .wait_until("the matrix demo's nodes", async || {
            Ok(!driver.find_all(By::Css(NODE)).await?.is_empty())
        })
        .await?;

    driver.find_all(By::Css(NODE)).await?[0]
        .scroll_into_view()
        .await?;
    driver.snapshot("matrix-names").await?;

    let names = driver.find_all(By::Css(NODE)).await?;
    let heads = driver.find_all(By::Css(HEAD)).await?;

    ensure!(
        names.len() == heads.len() && !names.is_empty(),
        "the demo drew {} names in {} heads",
        names.len(),
        heads.len()
    );

    for (name, head) in names.iter().zip(&heads) {
        let name = name.rect().await?;
        let head = head.rect().await?;

        ensure!(
            name.width <= head.width + 0.5,
            "a node's name is {}px in a {}px column, so it is what decides how \
             wide the column is",
            name.width,
            head.width
        );
    }

    driver.press_nth(OPEN_NODE, 1).await?;

    driver.wait_count(DEMO_ROW_HEAD, 4).await?;

    let mut heights = Vec::new();

    for name in driver.find_all(By::Css(LABEL)).await? {
        let drawn = name.prop("clientWidth").await?.parse::<f64>()?;
        let whole = name.prop("scrollWidth").await?.parse::<f64>()?;

        ensure!(
            whole <= drawn + 1.0,
            "a node's name is {whole}px of writing in a {drawn}px box, so the \
             end of it is being cut rather than wrapped"
        );

        heights.push(name.rect().await?.height);
    }

    let short = heights.iter().copied().fold(f64::INFINITY, f64::min);
    let tall = heights.iter().copied().fold(0.0f64, f64::max);

    ensure!(
        tall > short + 1.0,
        "every name on the matrix is {short}px tall, so none of them is \
         wrapping and the cap is not doing anything"
    );

    Ok(())
}

/// **The press that opens a run stands in a column of its own, and everything
/// on a row stands in the middle of it.**
#[tracing::instrument(skip_all)]
pub async fn the_presses_that_open_a_run_stand_in_a_column_of_their_own(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const ACTS: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                        [data-test='routing-actions'][data-axis='from'][data-kind='device']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "port-matching").await?;

    driver.wait_count(DEMO_ROW, 4).await?;
    driver.wait_count(ACTS, 4).await?;
    driver.wait_count(OPEN_NODE, 4).await?;
    driver
        .wait_count(&format!("{OPEN_NODE}[aria-disabled='true']"), 1)
        .await?;

    driver.find_all(By::Css(DEMO_ROW)).await?[0]
        .scroll_into_view()
        .await?;
    driver.snapshot("matrix-openers").await?;

    let acts = driver.find_all(By::Css(ACTS)).await?;
    let names = driver.find_all(By::Css(DEMO_ROW)).await?;
    let presses = driver.find_all(By::Css(OPEN_NODE)).await?;

    let first = acts[0].rect().await?;

    for cell in &acts {
        let rect = cell.rect().await?;

        ensure!(
            (rect.x - first.x).abs() <= 1.0 && (rect.width - first.width).abs() <= 1.0,
            "a press stands at {}px in a {}px cell where the first stands at \
             {}px in a {}px one, so they are not one column",
            rect.x,
            rect.width,
            first.x,
            first.width
        );
    }

    for (cell, name) in acts.iter().zip(&names) {
        let cell = cell.rect().await?;
        let name = name.rect().await?;

        ensure!(
            name.x + name.width <= cell.x + 1.0,
            "the names reach {}px and the press column begins at {}px, so the \
             presses are inside the names rather than beside them",
            name.x + name.width,
            cell.x
        );
    }

    for (press, name) in presses.iter().zip(&names) {
        let press = press.rect().await?;
        let name = name.rect().await?;

        let (press, name) = (press.y + press.height / 2.0, name.y + name.height / 2.0);

        ensure!(
            (press - name).abs() <= 1.0,
            "a press is centred at {press}px beside a name centred at {name}px, \
             so it is not standing beside the middle of its row"
        );
    }

    let ticks = driver.find_all(By::Css(DEMO_TICK)).await?;

    let mut middles = Vec::new();

    for name in &names {
        let rect = name.rect().await?;
        middles.push(rect.y + rect.height / 2.0);
    }

    let mut per_row = vec![0usize; middles.len()];

    for tick in &ticks {
        let rect = tick.rect().await?;
        let centre = rect.y + rect.height / 2.0;

        if let Some(row) = middles.iter().position(|m| (centre - m).abs() <= 1.0) {
            per_row[row] += 1;
        }
    }

    ensure!(
        per_row.iter().all(|&n| n > 0),
        "a device row carries no tick centred on it: {per_row:?} over {} ticks, \
         so they are standing at the top of rows taller than themselves",
        ticks.len()
    );

    ensure!(
        per_row.iter().all(|&n| n == per_row[0]),
        "the device rows carry {per_row:?} ticks, so they are not one grid"
    );

    Ok(())
}

/// The MIDI page's demo, and the two kinds of meter standing in it.
const MIDI_DEMO: &str = "[data-test='help-body'] .help-demo[data-demo='midi']";
const MIDI_BAR: &str = "[data-test='help-body'] .help-demo[data-demo='midi'] \
                        .meter[data-midi='true']";
const AUDIO_BAR: &str = "[data-test='help-body'] .help-demo[data-demo='midi'] \
                         .meter[data-midi='false']";

/// **A MIDI channel in the manual is metered as MIDI**, standing beside an audio
/// one that is not.
#[tracing::instrument(skip_all)]
pub async fn a_midi_channel_in_the_manual_is_metered_as_midi(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "midi").await?;

    driver.wait_texts(TITLE, ["MIDI"]).await?;
    driver.wait_count(MIDI_DEMO, 1).await?;

    driver.wait_count(MIDI_BAR, 2).await?;

    ensure!(
        !driver.find_all(By::Css(AUDIO_BAR)).await?.is_empty(),
        "the MIDI demo drew no audio meter to read the MIDI ones against"
    );

    driver
        .wait_until("a note to arrive on a MIDI meter", async || {
            for bar in driver.find_all(By::Css(MIDI_BAR)).await? {
                if bar.attr("data-level").await? != "0" {
                    return Ok(true);
                }
            }

            Ok(false)
        })
        .await?;

    driver
        .find_one_by(MIDI_DEMO)
        .await?
        .scroll_into_view()
        .await?;

    driver.snapshot("help-midi-demo").await?;

    Ok(())
}

/// The solo demo, the press inside it, and the lamp that answers.
const SOLO_DEMO: &str = "[data-test='help-body'] .help-demo[data-demo='solo']";
const SOLO_PRESS: &str = "[data-test='help-body'] .help-demo[data-demo='solo'] \
                          [data-test='solo']";
const SOLO_LAMP: &str = "[data-test='help-body'] .help-demo[data-demo='solo'] \
                         [data-test='clear-solo']";

/// **The clear-solo lamp is drawn only while something is soloed.**
#[tracing::instrument(skip_all)]
pub async fn the_solo_lamp_arrives_on_a_press_and_leaves_on_one(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "mixer").await?;

    driver.wait_texts(TITLE, ["The mixer"]).await?;
    driver.wait_count(SOLO_DEMO, 1).await?;

    let manual = driver.find_one_by(BODY).await?.text().await?;
    for current in [
        "recording continue, and MIDI is unchanged",
        "MIDI-only sources contribute no audio themselves",
        "solo the bus or strip where the synth produces audio",
        "all normal audio outputs",
        "actual muted signal",
        "fader, mute and effects are not applied to the solo sum again",
        "Listening level",
    ] {
        ensure!(
            manual.contains(current),
            "the solo manual must explain {current:?}"
        );
    }
    for retired in [
        "In place",
        "Cue",
        "Auto, the default",
        "ignores source mute",
    ] {
        ensure!(
            !manual.contains(retired),
            "the solo manual must retire {retired:?}"
        );
    }

    driver.wait_count(SOLO_LAMP, 0).await?;

    driver.wait_count(SOLO_PRESS, 3).await?;

    let solos = driver.find_all(By::Css(SOLO_PRESS)).await?;
    let solo = solos.first().context("a strip to solo")?;

    solo.scroll_into_view().await?;
    solo.click().await?;

    driver.wait_count(SOLO_LAMP, 1).await?;
    driver.snapshot("help-solo-demo").await?;

    driver.find_one_by(SOLO_LAMP).await?.click().await?;
    driver.wait_count(SOLO_LAMP, 0).await?;

    Ok(())
}

/// The related-things toolbar demo, and the line under it that answers.
const RELATED_DEMO: &str = "[data-test='help-body'] .help-demo[data-demo='related-toolbar']";
const RELATED_BUTTON: &str =
    "[data-test='help-body'] .help-demo[data-demo='related-toolbar'] .related-button";
const RELATED_SQUARE: &str = "[data-test='help-body'] .help-demo[data-demo='related-toolbar'] \
     .related-button:not(.related-labelled)";
const RELATED_PRESSED: &str = "[data-test='help-body'] .help-demo[data-demo='related-toolbar'] \
     [data-test='demo-related-pressed']";

/// **The related-things toolbar is the real component, standing as a real
/// settings window's band does, and a press answers with what the button is
/// for.** The band opens with the File menu and ends with the Window menu,
/// each wearing its name and a caret, with three squares between them; each
/// carries the same words a real window's button carries, and pressing one
/// says them back.
#[tracing::instrument(skip_all)]
pub async fn a_settings_windows_toolbar_stands_in_the_manual(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    turn_to(driver, "mixer").await?;

    driver.wait_texts(TITLE, ["The mixer"]).await?;
    driver.wait_count(RELATED_DEMO, 1).await?;
    driver.wait_count(RELATED_BUTTON, 5).await?;
    driver.wait_count(RELATED_SQUARE, 3).await?;

    // A real band begins with the page's own menu and ends with the window's,
    // and every menu in it wears a caret, so the picture does too.
    let order = driver.find_all_attrs(RELATED_BUTTON, "data-test").await?;
    let menus = driver
        .find_all_attrs(
            &format!("{RELATED_BUTTON}[aria-haspopup='menu']"),
            "data-test",
        )
        .await?;
    let careted = driver
        .find_all_attrs(
            &format!("{RELATED_BUTTON}:has(> .related-caret)"),
            "data-test",
        )
        .await?;

    ensure!(
        order.first().map(String::as_str) == Some("demo-related-file")
            && order.last().map(String::as_str) == Some("demo-related-window"),
        "the manual's band does not run from the File menu to the Window menu: {order:?}"
    );
    ensure!(
        menus == ["demo-related-file", "demo-related-window"],
        "the manual's band opens menus from {menus:?}, not from File and Window"
    );
    ensure!(
        careted == menus,
        "the buttons wearing a caret are {careted:?}, but the ones opening a menu are {menus:?}"
    );

    // Every button says something whole on hover: a message missing its
    // subject shows its placeholder instead, which a reader would see.
    let tooltips = driver.find_all_attrs(RELATED_BUTTON, "title").await?;
    ensure!(
        tooltips
            .iter()
            .all(|tip| !tip.is_empty() && !tip.contains('{')),
        "a button in the manual's band says something unfinished on hover: {tooltips:?}"
    );

    // A square is square: as wide as it is tall, whatever the glyph inside.
    // The first of the three stands for all of them; asking for "the one"
    // related square would refuse, since three is what the row has.
    let button = driver.find_first(By::Css(RELATED_SQUARE)).await?;
    let drawn = button.rect().await?;
    ensure!(
        (drawn.width - drawn.height).abs() <= 1.0,
        "a related button is not square: {} x {}",
        drawn.width,
        drawn.height
    );

    // The tooltip names the window: the same words a press answers with.
    let tooltip = button.attr("title").await?;
    ensure!(
        !tooltip.is_empty(),
        "a related button says nothing of where it goes"
    );

    button.scroll_into_view().await?;
    button.click().await?;
    driver.wait_count(RELATED_PRESSED, 1).await?;

    let answer = driver.find_one_by(RELATED_PRESSED).await?.text().await?;
    ensure!(
        answer == tooltip,
        "a press answered with something else: {answer:?} against {tooltip:?}"
    );

    driver.snapshot("help-related-toolbar").await?;

    Ok(())
}

/// The settings window the related squares stand in. One window retargeted
/// onto whatever is being edited rather than one window per subject, so this
/// selector is the window whichever subject that is.
const CONFIG_WINDOW: &str = "[data-window='config']";

/// What the window says it is editing, which is how a test tells a retarget
/// that happened from one that quietly did not.
const CONFIG_TITLE: &str = "[data-window='config'] .window-title-text";

/// The menu button of a port strip, and of the send strip that stands in a
/// mixer given over to a port's sends. The send is only reachable once the
/// give-over has happened, and the port's is only used before it, so neither
/// needs scoping away from the other.
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const SEND_MENU: &str = "strip[data-target-type='bus-input'] [data-test='strip-menu']";

/// The send strip itself, waited on so the give-over is complete before its
/// menu is asked for.
const SEND_STRIP: &str = "strip[data-target-type='bus-input']";

/// Every square a port window stands, and the words each one hovers with. An
/// input port is asked what feeds it and carries the rules, which is why this
/// is the five and not the bus's.
const ON_A_PORT: [(&str, &str); 5] = [
    (
        "config-related-feeds",
        "Open a mixer of the strips that feed this one",
    ),
    ("config-routes-in", "Open a matrix of what feeds this port"),
    (
        "config-routes-out",
        "Open a matrix of where this port sends",
    ),
    (
        "config-related-rules",
        "Open the connection rules about this port",
    ),
    ("config-related-raw", "Inspect this port's stored settings"),
];

/// The two edit squares a send window stands, which is the pair this is about.
const OPENS_THE_BUS: &str = "Open this bus's own settings";
const OPENS_THE_SOURCE: &str = "Open this port's own settings";

/// The stored-settings square on that same window. It opens the send's own
/// payload, which is a third thing again: neither the bus nor the source port
/// either edit square opens.
const OPENS_THE_SENDS_PAYLOAD: &str = "Inspect this send's stored settings";

/// What one square in the open settings window says on hover.
async fn hint_of(driver: &TestDriver, test: &str) -> Result<String> {
    driver
        .find_one_by(By::Css(format!("{CONFIG_WINDOW} [data-test='{test}']")))
        .await?
        .attr("title")
        .await
}

/// **Every square in a settings window's related row names the thing its own
/// press opens.** The row is a run of squares told apart by a glyph and a
/// hover, so two squares saying one sentence is two presses a reader cannot
/// choose between.
///
/// A send is the case that catches a noun taken from the wrong place. Every
/// other window is about something with a name, and a square that borrows the
/// window's own noun reads correctly there by accident; a send window is about
/// a route rather than a thing, has no identity to take a noun from, and its
/// two edit squares open a bus and a port respectively. Both once fell back to
/// the same word, so the square opening the bus offered to open a port's
/// settings.
///
/// Its stored-settings square is the same fallback one square along: it opens
/// the send's own payload, and said "port" for as long as it took its word
/// from the window instead.
#[tracing::instrument(skip_all)]
pub async fn each_related_square_names_what_its_own_press_opens(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(CONFIG_WINDOW, 1).await?;
    driver.wait_texts(CONFIG_TITLE, ["Edit: Ch 1"]).await?;

    for (test, said) in ON_A_PORT {
        let reads = hint_of(driver, test).await?;

        ensure!(
            reads == said,
            "on a port window {test} says {reads:?} rather than {said:?}"
        );
    }

    driver.strip_menu(PORT_MENU, 0, "sends").await?;
    driver.wait_count(SEND_STRIP, 1).await?;

    driver.strip_menu(SEND_MENU, 0, "config").await?;
    driver
        .wait_texts(CONFIG_TITLE, ["Edit: Ch 1 to main"])
        .await?;

    let bus = hint_of(driver, "config-related-bus").await?;
    let source = hint_of(driver, "config-related-source").await?;

    ensure!(
        bus == OPENS_THE_BUS,
        "the square opening the bus says {bus:?} rather than {OPENS_THE_BUS:?}"
    );

    ensure!(
        source == OPENS_THE_SOURCE,
        "the square opening the source says {source:?} rather than {OPENS_THE_SOURCE:?}"
    );

    ensure!(
        bus != source,
        "a send's two edit squares share one hint: both say {bus:?}"
    );

    let stored = hint_of(driver, "config-related-raw").await?;

    ensure!(
        stored == OPENS_THE_SENDS_PAYLOAD,
        "the square opening the send's payload says {stored:?} \
         rather than {OPENS_THE_SENDS_PAYLOAD:?}"
    );

    Ok(())
}

/// The cog on a row of the controllers window, which opens the window saying
/// what that controller is.
const CONTROLLER_CONFIG: &str = "[data-test='controller-config']";

/// Every square a controller window stands, and what each hovers with. The
/// last two are the pair this is really about: two stored-settings squares
/// side by side, one onto the controller's own row and one onto the row of the
/// port it is heard on.
const ON_A_CONTROLLER: [(&str, &str); 5] = [
    (
        "config-related-wiring-in",
        "Open a matrix of what feeds this controller",
    ),
    (
        "config-related-mappings",
        "Open the mappings of this controller",
    ),
    (
        "config-related-monitor",
        "Show this controller's MIDI messages in Traffic",
    ),
    (
        "config-related-raw-port",
        "Inspect the stored settings of this controller's control port",
    ),
    (
        "config-related-raw",
        "Inspect this controller's stored settings",
    ),
];

/// The two stored-settings squares, named apart from the run above so the pair
/// can be held against each other as well as against their own sentences.
const STORED_CONTROLLER: &str = "config-related-raw";
const STORED_PORT: &str = "config-related-raw-port";

/// **A controller window's squares call a controller a controller, and call
/// its port a port.** Three of the five are about the controller itself; the
/// other two are the stored rows a controller has within reach, and they are
/// two different rows. One holds what the controller is -- its name, its
/// colour, the protocol it is read in. The other holds what the desk knows
/// about the socket it is heard on.
///
/// Both squares open the same kind of window, so a sentence that differs from
/// its neighbour by one word in the middle is two presses a reader cannot
/// choose between. Each one therefore ends on the thing it opens, and the
/// glyphs differ too -- which this cannot see, but which is the other half of
/// the same rule.
///
/// The MIDI square is the one that read wrongly before. It shares a sentence
/// with the strip menu's watch row, whose subject is a channel, and a
/// controller is not one.
#[tracing::instrument(skip_all)]
pub async fn a_controller_windows_squares_name_the_controller_and_its_port(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-controllers").await?;
    driver.press_nth(CONTROLLER_CONFIG, 0).await?;

    driver.wait_count(CONFIG_WINDOW, 1).await?;
    driver.wait_texts(CONFIG_TITLE, ["Edit: Keys"]).await?;

    for (test, said) in ON_A_CONTROLLER {
        let reads = hint_of(driver, test).await?;

        ensure!(
            reads == said,
            "on a controller window {test} says {reads:?} rather than {said:?}"
        );
    }

    let own = hint_of(driver, STORED_CONTROLLER).await?;
    let port = hint_of(driver, STORED_PORT).await?;

    ensure!(
        own != port,
        "a controller's two stored-settings squares share one hint: both say {own:?}"
    );

    Ok(())
}

/// A bus that carries messages, made from the mixer's add-bus press.
const ADD_BUS: &str = "[data-test='add-bus']";
const ADD_MIDI: &str = "[data-test='add-signal-midi']";
const MIDI_BUS_MENU: &str =
    "strip[data-target-type='bus'][data-signal='midi'] [data-test='strip-menu']";

/// The watch row of a strip's menu and the watch square of a settings window.
const WATCH_ROW: &str = "[data-test='watch-midi']";
const WATCH_SQUARE: &str = "config-related-watch";

/// What the watch says on a bus, and what it says on a channel.
const WATCHES_THE_BUS: &str = "Show this bus's MIDI messages in Traffic";

/// **A bus's watch press calls the bus a bus**, in the strip's menu and on the
/// bus's own settings window alike. The sentence was shared with a channel's
/// and said "this channel" on a bus too, which is not what a bus is called
/// anywhere else.
#[tracing::instrument(skip_all)]
pub async fn a_buss_watch_press_calls_it_a_bus(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_BUS).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(MIDI_BUS_MENU, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.context_press_nth(MIDI_BUS_MENU, 0).await?;
    driver.wait_count(WATCH_ROW, 1).await?;

    let row = driver.find_one_by(WATCH_ROW).await?.attr("title").await?;

    ensure!(
        row == WATCHES_THE_BUS,
        "a bus's menu watch row says {row:?} rather than {WATCHES_THE_BUS:?}"
    );

    driver.press_key(Key::Escape).await?;
    driver.strip_menu(MIDI_BUS_MENU, 0, "config").await?;
    driver.wait_count(CONFIG_WINDOW, 1).await?;

    let square = hint_of(driver, WATCH_SQUARE).await?;

    ensure!(
        square == WATCHES_THE_BUS,
        "a bus window's watch square says {square:?} rather than {WATCHES_THE_BUS:?}"
    );

    Ok(())
}

/// The File button in a settings window's band, which is a menu rather than a
/// press, and what its two menus say.
const FILE: &str = "config-file";
const HOLDS_THE_REMOVAL: &str = "Remove this port";
const HOLDS_BOTH: &str = "Import audio into this track, or remove it.";

/// The presses that put a lane on the timeline and open its settings: a track
/// is the one subject whose settings window offers an import, so it is the one
/// window where the File menu holds two rows.
const ADD_TRACK: &str = "[data-test='add-track']";
const TRACK_PICK: &str = "[data-test='track-pick']";
const LANE_HEAD: &str = "[data-test='lane-head']";
const LANE_SETTINGS: &str = "[data-test='lane-menu-settings']";

/// **A settings window's File menu names the rows it holds, and not the rows
/// another window's would hold.** Only a track can be imported into, so on a
/// port the menu is the removal alone -- and it used to offer to import audio
/// into a track there, naming both a row that was absent and a thing the
/// window was not about.
///
/// The removal's own row is where that sentence comes from now, which is why
/// the port reads exactly as the row inside it does.
#[tracing::instrument(skip_all)]
pub async fn a_file_menu_names_only_the_rows_it_holds(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(CONFIG_WINDOW, 1).await?;
    driver.wait_texts(CONFIG_TITLE, ["Edit: Ch 1"]).await?;

    let reads = hint_of(driver, FILE).await?;

    ensure!(
        reads == HOLDS_THE_REMOVAL,
        "a port window's File menu says {reads:?} rather than {HOLDS_THE_REMOVAL:?}"
    );

    driver.open_window("toolbar-tracks").await?;
    driver.press_nth(ADD_TRACK, 0).await?;
    driver.press_nth(TRACK_PICK, 0).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    driver.context_press_nth(LANE_HEAD, 0).await?;
    driver.press_nth(LANE_SETTINGS, 0).await?;

    driver
        .wait_until(
            "the settings window to retarget onto the track",
            async || Ok(hint_of(driver, FILE).await? == HOLDS_BOTH),
        )
        .await?;

    Ok(())
}
