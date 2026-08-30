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

    // Every page it points at, in the order the prose reaches them — which is
    // also what says a page can carry more than one link without them being
    // told apart by luck.
    driver
        .wait_texts(LINK, ["MIDI", "Port matching", "Effects"])
        .await?;
    driver.press_nth(LINK, 1).await?;
    driver.wait_texts(TITLE, ["Port matching"]).await?;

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

    // Nothing typed is nothing found, and nothing marked.
    driver.wait_count(MARKS, 0).await?;

    // A word the introduction does not use at all, and that several later pages
    // do: landing on it is the search having crossed pages rather than having
    // stayed put, and there being more than one is what makes "the next
    // occurrence" mean anything.
    driver.find_one_by(SEARCH).await?.send_keys("rule").await?;

    driver
        .wait_until("the search to say what it found", async || {
            Ok(driver.find_one_by(HITS).await?.text().await?.contains('/'))
        })
        .await?;

    // The page it landed on is not the one it started on, and the occurrence it
    // was sent to is marked as the current one — exactly one of them is.
    driver.wait_count(CURRENT, 1).await?;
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

    // And the next one moves, which is the whole of "jump to the next".
    driver.find_one_by(FORWARD).await?.click().await?;

    driver
        .wait_until("the reading to move to the next occurrence", async || {
            Ok(driver.find_one_by(HITS).await?.text().await? != reading)
        })
        .await?;

    driver.wait_count(CURRENT, 1).await?;

    // **And a search does not pin the reader to what it found.** The page a hit
    // is on is where being sent to it *moves* them, not where they are held: the
    // rail was dead for as long as a search had a hit in it, because pressing a
    // row set the page and the very next render put the hit's page back over it.
    driver
        .find_one_by("[data-test='help-page'][data-page='mixer']")
        .await?
        .click()
        .await?;

    driver.wait_texts(TITLE, ["The mixer"]).await?;

    // A table in the manual is a table: `display: block` takes one out of the layout
    // that makes a row a row, so the scrolling is the wrapper's. On the page that
    // has them, reached by hand, since which page a hit is on is prose.
    driver
        .find_one_by("[data-test='help-page'][data-page='port-matching']")
        .await?
        .click()
        .await?;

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

    // What was typed is still there, with what it found still counted: the
    // reader left the hit, not the search.
    let standing = driver.find_one_by(HITS).await?.text().await?;
    ensure!(
        standing.contains('/'),
        "walking away from a hit lost the search: {standing}"
    );

    // And the field's own press empties it, which is what puts the manual back
    // to being read rather than searched.
    driver
        .find_one_by("[data-test='help-search-clear']")
        .await?
        .click()
        .await?;

    driver.wait_count(MARKS, 0).await?;

    let cleared = driver.find_one_by(SEARCH).await?.value().await?;
    ensure!(cleared.is_empty(), "the field still reads {cleared:?}");

    // Cleared from a page the reader walked to, and they are still on it.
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

    // The page that has one.
    driver
        .find_one_by("[data-test='help-page'][data-page='mixer']")
        .await?
        .click()
        .await?;

    driver.wait_texts(TITLE, ["The mixer"]).await?;
    driver.wait_count(DEMO, 1).await?;

    // It drew the matrix, on the desk the demo seeded rather than on the empty
    // one behind the panel: the mixer livemix came up with has no ports at all,
    // so a cell here is the demo's own.
    driver
        .wait_until("the demo's own matrix", async || {
            Ok(!driver.find_all(By::Css(DEMO_CELL)).await?.is_empty())
        })
        .await?;

    // And it is a *desk*, not a picture of one: the ports the demo seeded are
    // named on it, and the mixer behind the panel has none at all.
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

    driver
        .find_one_by("[data-test='help-page'][data-page='port-matching']")
        .await?
        .click()
        .await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    // The graph is on the page, named — nodes a reader can look inside, which
    // is where every property a rule uses comes from.
    let graph = driver
        .find_one_by(GRAPH_DEMO)
        .await?
        .prop("textContent")
        .await?;

    ensure!(
        graph.contains("Scarlett 2i2") && graph.contains("Firefox"),
        "the manual's graph has no nodes on it: {graph:?}"
    );

    // No rule until one is added, and the press that adds one lands.
    driver
        .wait_count(&format!("{RULES_DEMO} [data-test='rule-input']"), 0)
        .await?;

    // One per channel of every strip on the demo desk; the first will do.
    driver
        .press_nth(&format!("{RULES_DEMO} [data-test='rule-add']"), 0)
        .await?;

    let field = format!("{RULES_DEMO} [data-test='rule-input']");
    driver.wait_count(&field, 1).await?;

    // A fresh rule matches nothing, which is deliberate: one that matched
    // everything would patch the whole graph into a channel on being pressed.
    driver
        .wait_count(&format!("{RULES_DEMO} [data-test='rule-no-matches']"), 1)
        .await?;

    // And one of the page's own examples, typed in, matches. A rules window is
    // on a livemix *input*, so what it looks for is the graph's outputs: the
    // interface and the applications, not the speakers.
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

    driver
        .find_one_by("[data-test='help-page'][data-page='port-matching']")
        .await?
        .click()
        .await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;
    driver.wait_count(&field, 1).await?;

    // Every node the demo graph publishes, since nothing is narrowing yet.
    let all = driver.find_all(By::Css(&rows)).await?.len();

    ensure!(
        all > 1,
        "the manual's inspector is drawing {all} nodes, so there is nothing here \
         a filter could narrow"
    );

    // One of the page's own examples. A rule reaches a *port*, so what is left
    // is the node owning one that matched and nothing else.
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

    // **A rule half typed holds the list still.** Every keystroke inside a
    // quoted string is a statement that does not parse, and a list that emptied
    // itself at each of them — or flashed the whole graph back — is one nobody
    // can type into. The field says which it is instead.
    input.send_keys("\u{e003}").await?;

    driver.wait_count(&invalid, 1).await?;
    driver.wait_count(&rows, 1).await?;

    // And emptying it is the way back to the whole graph, which is the half a
    // list that hid its own field would have no way to reach. A keystroke each,
    // rather than `clear`: what the list is narrowed by moves on the field's own
    // input event, and a value set from outside the page does not always raise
    // one.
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
    let wired = "[data-test='inspector-wire-side'] .icon.check";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    driver
        .find_one_by("[data-test='help-page'][data-page='port-matching']")
        .await?
        .click()
        .await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;
    driver.wait_count(&wire, 1).await?;

    // **Inert until there is a rule, not absent.** A control that comes and goes
    // as a field is typed into is a row that reflows under the pointer, which is
    // the rule `ColorInput` follows about its own clear button.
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

    // The demo desk: three inputs and two outputs, both runs on the one face,
    // since which of them a rule belongs on is the rule's own answer.
    driver.find_one_by(&wire).await?.click().await?;
    driver.wait_count(strips, 5).await?;

    driver.snapshot("inspector-wire").await?;

    // A stereo strip has a side to ask about, so its row opens the second face
    // rather than writing.
    driver.press_nth(strips, 2).await?;
    driver.wait_count(sides, 2).await?;
    driver.wait_count(wired, 0).await?;

    // And that press writes. What it wrote is a rule on a channel, which shows
    // up in the rules window and on the matrix and nowhere in here — so the
    // row it was pressed on says so, the way the windows menu's does for a mixer
    // handed to another session.
    driver.press_nth(sides, 0).await?;
    driver.wait_count(wired, 1).await?;

    // The menu stays up, and the way back to the strips is the row at the head
    // of the face.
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
    // The inspector is a row of the device's own line menu now, rather than a
    // press of its own on the head. The ellipsis that opens that menu is what is
    // scoped the way `OPEN_NODE` is: both axes draw one, and the four this page
    // is about are the machine's devices down the side. The menu itself is drawn
    // through the portal, so the row inside it is not under the demo at all.
    let ellipsis = format!(
        "{MATRIX_DEMO} [data-test='routing-actions'][data-axis='from'][data-kind='device'] \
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

    driver
        .find_one_by("[data-test='help-page'][data-page='port-matching']")
        .await?
        .click()
        .await?;

    // One menu per device the demo graph publishes into this side, and the
    // first of them is Firefox: the rows are in the order their names read in.
    driver.wait_count(&ellipsis, 4).await?;
    driver.press_nth(&ellipsis, 0).await?;

    driver.wait_count(inspect, 1).await?;
    driver.find_one_by(inspect).await?.click().await?;

    // The window is the application's, so it is behind the manual until the
    // manual is put away. Reading the manual answers nothing, so it carries no
    // Done: the way out is the close it shares with every other panel.
    driver
        .find_one_by("[data-test='help-close']")
        .await?
        .click()
        .await?;

    driver.wait_count(HELP, 0).await?;

    driver.wait_count(filter, 1).await?;

    let written = driver.find_one_by(filter).await?.value().await?;

    // By the device's *name*: a rule naming an id would catch it in this run of
    // the daemon and nothing else ever again, and the press beside this field
    // offers to store what is in it.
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
///
/// **Scoped by side as well as by axis.** The patchbay's columns were livemix's
/// inputs and nothing else, because that was the whole of what that window drew.
/// On the merged matrix the column axis carries this desk's outputs too, so a
/// selector naming only the axis counts both and this page is about neither of
/// them — see `side_name` in `routing.rs`.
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

    driver
        .find_one_by("[data-test='help-page'][data-page='port-matching']")
        .await?
        .click()
        .await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    driver
        .wait_until("the matrix demo's cells", async || {
            Ok(!driver.find_all(By::Css(MATRIX_DEMO)).await?.is_empty())
        })
        .await?;

    // Exactly the one the demo graph is seeded with, and nothing livemix made:
    // the desk the manual is drawn on has no rules on it.
    driver.wait_count(UNADOPTED, 1).await?;
    driver.wait_count(LINKED, 0).await?;

    driver.find_all(By::Css(UNADOPTED)).await?[0]
        .scroll_into_view()
        .await?;

    driver.snapshot("matrix-unadopted").await?;
    driver.press_nth(UNADOPTED, 0).await?;

    // The rule is written, so the cell is a link livemix keeps — and the
    // question is gone, which is what says the press answered it rather than
    // adding a second thing beside it.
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

    driver
        .find_one_by("[data-test='help-page'][data-page='port-matching']")
        .await?
        .click()
        .await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    // Three inputs on the demo desk, so three columns: the stereo one is one
    // column like the two mono ones beside it.
    //
    // **And three heads, one per run, whether or not anything is opened.** A
    // head used to appear when a run was opened out and the name moved into it,
    // so the count here was the number of *opened* runs; every run has one now,
    // and what opening changes is the number of lines under it.
    driver.wait_count(DEMO_COLUMN, 3).await?;
    driver.wait_count(DEMO_COLUMN_HEAD, 3).await?;

    // Every column offers the press and exactly one of them is live: a mono
    // strip has nothing to open and says so greyed, which is what keeps the
    // band a band -- see the same reading of the node presses below.
    driver.wait_count(OPEN_PORT, 3).await?;
    driver.wait_count(OPEN_PORT_LIVE, 1).await?;

    // A press on a collapsed column wires the whole port: one press, and the
    // row it was made on reaches both channels of that strip.
    driver.wait_count(DEMO_ON, 0).await?;
    driver.press_nth(DEMO_TICK, 2).await?;
    driver.wait_count(DEMO_ON, 1).await?;

    driver.find_all(By::Css(OPEN_PORT_LIVE)).await?[0]
        .scroll_into_view()
        .await?;

    driver.press_nth(OPEN_PORT_LIVE, 0).await?;

    // Opened, the port is its two channels under the head it already had — and
    // the one press above shows as what it wrote: a link on each of them. The
    // run count has not moved, so neither has the head count.
    driver.wait_count(DEMO_COLUMN, 4).await?;
    driver.wait_count(DEMO_COLUMN_HEAD, 3).await?;
    driver.wait_count(DEMO_ON, 2).await?;

    driver.snapshot("matrix-opened").await?;

    // Put away again, and the same press takes both links away: a run that came
    // on as one thing goes off as one thing.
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

    driver
        .find_one_by("[data-test='help-page'][data-page='port-matching']")
        .await?
        .click()
        .await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    // Four nodes publish into this side, one row each, nine endpoints between
    // them — and four heads, one per node. It was one, the webcam's, when a head
    // was what an *opened* run grew; every run has one now.
    driver.wait_count(DEMO_ROW, 4).await?;
    driver.wait_count(DEMO_ROW_HEAD, 4).await?;
    driver.wait_count(OPEN_NODE, 4).await?;

    // The stereo strip is one column at this point too, so the first row's third
    // cell is a whole device against a whole strip — the collapsed pairing this
    // is about.
    driver.wait_count(DEMO_ON, 0).await?;
    driver.press_nth(DEMO_TICK, 2).await?;
    driver.wait_count(DEMO_ON, 1).await?;

    // Opened on both axes, the one press reads back as the diagonal: the node's
    // first port on the strip's left, its second on the right, and the two
    // corners it did not make left open. A square would be the device mono'd
    // into both sides.
    driver.press_nth(OPEN_NODE, 0).await?;
    driver.press_nth(OPEN_PORT_LIVE, 0).await?;

    // Still four: opening a node gives it a line per port under the head it
    // already had, rather than a head it did not have.
    driver.wait_count(DEMO_ROW_HEAD, 4).await?;
    driver.wait_count(DEMO_COLUMN, 4).await?;
    driver.wait_count(DEMO_ON, 2).await?;

    let cells = driver.find_all(By::Css(DEMO_TICK)).await?;

    // Four columns now, so the first two rows are the first eight cells: the
    // strip's two channels are the third and fourth of each.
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

    // The demo is well down a long page, so the rows this is about are brought
    // into view before the camera; see the test above.
    driver.find_all(By::Css(DEMO_ROW)).await?[0]
        .scroll_into_view()
        .await?;

    driver.snapshot("matrix-node-opened").await?;

    // Put the node away again, and the row it comes back as is still the one
    // that carries both links.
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

    driver
        .find_one_by("[data-test='help-page'][data-page='port-matching']")
        .await?
        .click()
        .await?;

    driver.wait_texts(TITLE, ["Port matching"]).await?;

    // One per channel on the demo desk; the first will do.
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
    // Scoped to the same heads as `HEAD` below. Unscoped it counted every device
    // name in the demo — both axes — against the heads on one of them, which
    // balanced only while the far axis's run had no head to draw a name in.
    const NODE: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                        [data-test='routing-head'][data-axis='from'][data-kind='device'] \
                        .graph-node";
    // The device heads, not every head on the side: the patchbay's rows were
    // nodes and nothing else, where the merged matrix stands this desk's own
    // runs on the same axis.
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

    driver
        .find_one_by("[data-test='help-page'][data-page='port-matching']")
        .await?
        .click()
        .await?;

    driver
        .wait_until("the matrix demo's nodes", async || {
            Ok(!driver.find_all(By::Css(NODE)).await?.is_empty())
        })
        .await?;

    // The demo is well down a long page, so it is brought into view before the
    // camera: a snapshot of the paragraphs above it says nothing about the thing
    // this is looking at.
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

        // Capped: a name never sets the column's width, whatever it is called.
        // Asserted against the head it stands in rather than against the number
        // in the stylesheet, which is the taste and not the claim.
        ensure!(
            name.width <= head.width + 0.5,
            "a node's name is {}px in a {}px column, so it is what decides how \
             wide the column is",
            name.width,
            head.width
        );
    }

    // **And nothing here asks them all to leave the same.** They used to, on the
    // reading that a name filling its column is what a cap is for -- but a head
    // is sized to its own name under a cap of `$name-max`, and past the cap the
    // name is neither cut nor ellipsed: it drifts out and back on a twelve
    // second cycle so the whole of it can be read. Three names of three lengths
    // are three widths, and the claim above -- that none of them is what decides
    // the column -- is the one that holds.

    // **Where the writing sits is not asked here, because it moves.** A name
    // past the cap drifts out and back on a twelve second cycle -- that is what
    // is drawn instead of cutting it -- and `matrix-drift` translates the very
    // span these measurements would read. So "set against the left" is true only
    // of the moment the animation happens to be at its start, and a test reading
    // a rect off it is timing the animation rather than checking the layout.
    //
    // The claim that survives is the one above: whatever a device is called, its
    // name is not what decides how wide the column is.

    // And one of them is actually on more than one line, or none of this proves the
    // cap does anything: short names sit inside any cap there is.
    //
    // Read with its node **opened**, which is where a name is held to one column
    // rather than to the two a whole device spans: that is the case the cap is
    // for, since the head is then standing beside a run of port names that need
    // the room. Collapsed, the same name has both columns and fits on one line,
    // which is the whole point of the change that put it there.
    driver.press_nth(OPEN_NODE, 1).await?;

    // Four still, one per node: a head is not what an opened run grows, it is
    // what every run has. What opening changes is the lines beneath it.
    driver.wait_count(DEMO_ROW_HEAD, 4).await?;

    // Asked as *taller than the shortest name here* rather than against a line
    // height, which is a number in the stylesheet and would have to be spelled
    // again here to be read.
    let mut heights = Vec::new();

    for name in driver.find_all(By::Css(LABEL)).await? {
        // Nothing is cut, which is the half a cap on its own would fail: a name
        // that overflowed its box would be one the wrap never reached.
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
    // `graph-actions` on the patchbay's own grid; the merged matrix draws the
    // same column as `routing-actions`. The name went with the window in
    // `122e4ac6` and this selector was not carried over.
    //
    // Scoped by axis and kind for the reason `OPEN_NODE` above is: the patchbay
    // was one side of one window, so counting the column was counting the
    // nodes. The merged matrix draws a press column on both axes, so the bare
    // name counts this side's and the other's together.
    const ACTS: &str = "[data-test='help-body'] .help-demo[data-demo='routing'] \
                        [data-test='routing-actions'][data-axis='from'][data-kind='device']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(DONE).await?.click().await?;
    driver.wait_count(HELP, 0).await?;

    driver.find_one_by(WINDOWS).await?.click().await?;
    driver.find_one_by(SHOW_HELP).await?.click().await?;
    driver.wait_count(RAIL, 1).await?;

    driver
        .find_one_by("[data-test='help-page'][data-page='port-matching']")
        .await?
        .click()
        .await?;

    // Four nodes publish into this side, so four rows, four cells in the column
    // of presses, and four presses in them — the last of which publishes one
    // port and has nothing to open. **It is drawn all the same**, inert and
    // saying why, because it is what holds the place: without it the press
    // beside it slides into this column and that row's inspector is somewhere
    // no other row's is.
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

    // One column: every cell at the same place across, and the same width. A
    // press *inside* a name cell passes neither, since what decides where it
    // lands is how much of the cap that name used.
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

    // Beside the block of names rather than in it, and on the side the ticks
    // are: a press is about the run of ticks it stands next to, and this side
    // reads names first, so it comes after the name it opens.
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

    // Each of them beside the middle of the run it opens, which is the half a
    // cell of its own does not settle by itself: a name that wrapped to two
    // lines left the press it stood beside sitting on the last of them.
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

    // The ticks likewise — **grouped by the row each stands on, rather than
    // counted three to a row.**
    //
    // The patchbay drew one axis, so its ticks came a row's worth at a time and
    // an index walked them. The merged matrix crosses this desk's outputs with
    // device *columns* in the same grid, and `Cell::Link` is both of those
    // crossings, so a run of ticks now holds two halves and `row * 3 + column`
    // walks into the other one. What the claim was always about survives the
    // second axis: every device row carries the same number of crossings, and
    // each stands on the middle of its row rather than at the top of one taller
    // than itself.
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

        // A tick on the other half stands on one of this desk's rows and
        // matches none of these, which is what makes grouping safe here.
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
///
/// The difference between the two bars is the whole of what that section says,
/// so a demo that drew one kind twice would teach the opposite of it.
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

    driver
        .find_one_by("[data-test='help-page'][data-page='midi']")
        .await?
        .click()
        .await?;

    driver.wait_texts(TITLE, ["MIDI"]).await?;
    driver.wait_count(MIDI_DEMO, 1).await?;

    // The desk that demo seeds is one audio channel and two MIDI ones, so both
    // kinds are on the page at once and each is there to be read against the
    // other.
    driver.wait_count(MIDI_BAR, 2).await?;

    ensure!(
        !driver.find_all(By::Css(AUDIO_BAR)).await?.is_empty(),
        "the MIDI demo drew no audio meter to read the MIDI ones against"
    );

    // And something is going past on it. A MIDI bar reads zero between notes, so
    // what proves the demo is running is that it *leaves* zero.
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
///
/// That is the whole of what the section says about it, and it is the one thing
/// a picture of a toolbar could not show: the control is not there to be pointed
/// at until a press puts it there.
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

    driver
        .find_one_by("[data-test='help-page'][data-page='mixer']")
        .await?
        .click()
        .await?;

    driver.wait_texts(TITLE, ["The mixer"]).await?;
    driver.wait_count(SOLO_DEMO, 1).await?;

    // Nothing is soloed on the demo desk, so there is nothing for the lamp to
    // warn about and it is not drawn at all.
    driver.wait_count(SOLO_LAMP, 0).await?;

    // One per strip on the demo desk. Named as a run rather than as one press,
    // since soloing *any* of them is what the lamp answers to, and a selector
    // wanting exactly one would break on the demo growing a strip.
    driver.wait_count(SOLO_PRESS, 3).await?;

    let solos = driver.find_all(By::Css(SOLO_PRESS)).await?;
    let solo = solos.first().context("a strip to solo")?;

    solo.scroll_into_view().await?;
    solo.click().await?;

    // The lamp is the demo's own: it reads the desk this demo seeded, not the
    // mixer behind the panel, which has nothing soloed either.
    driver.wait_count(SOLO_LAMP, 1).await?;
    driver.snapshot("help-solo-demo").await?;

    // And it clears what it warned about, which is the only thing it does.
    driver.find_one_by(SOLO_LAMP).await?.click().await?;
    driver.wait_count(SOLO_LAMP, 0).await?;

    Ok(())
}
