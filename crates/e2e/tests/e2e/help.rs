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
const WINDOWS: &str = "[data-test='toolbar-windows']";
const SHOW_HELP: &str = "[data-test='toolbar-help']";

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

    // Both of the pages it points at, in the order the prose reaches them —
    // which is also what says a page can carry more than one link without the
    // two being told apart by luck.
    driver.wait_texts(LINK, ["MIDI", "Port matching"]).await?;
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
///
/// The claim worth holding is that it crosses *pages*: a field that only marked
/// the page already open would be a find-in-page, and what a manual needs is the
/// page the answer is on. So this searches for something the introduction does
/// not contain, and asserts the panel moved to a page that does.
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

    // A table in the manual is a table: `display: block` on one takes it out of
    // the layout that makes a row a row, so the scrolling is the wrapper's.
    // Nothing shipped a table until the manual did.
    //
    // On the page that has them, which is reached by hand: what page a *hit* is
    // on is a fact about the manual's prose and not something to assert against.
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
///
/// The claim worth holding is that it is *live*: a page about routing can say
/// what a matrix is, and what it cannot do in prose is let somebody press a cell
/// and see the tick appear. It works because of a rule the frontend already
/// follows — a mutator applies to the local model first and sends second — so a
/// `Global` with no channel behind it is not an inert one.
///
/// And that it is a desk of its own: the mixer behind the panel is untouched by
/// anything pressed here.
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
///
/// Two things had to be true for that, and neither was. Adding is the one edit a
/// browser does *not* apply itself — the server names the new thing — so the
/// press did nothing at all on a model with no server behind it, and there was
/// no graph to match against even if it had. So the demo names its own
/// (`Global::detached`) and the desk carries the very nodes the page's examples
/// name, which is what makes an example on that page something a reader can try
/// rather than something they have to believe.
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
///
/// It is the reference a rule is written against, so the way to ask which of
/// these a rule would catch is to write the rule — matched by the same
/// `Rule::is_match` the server matches with, against the same properties listed
/// underneath. A substring search would answer a different question: the rule
/// finds one device, the word finds every port of it and every stream that
/// mentions it.
///
/// Read on the manual's own inspector, for the reason every other graph test
/// here is: `e2e::run` starts livemix `without_audio`, so the demo's is the only
/// graph in the suite.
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
///
/// Which is the whole reason the field is in this window: a rule tried against
/// every node on the machine at once and found to catch the right ones is one
/// somebody wants to keep, and keeping a rule means putting it on a channel. It
/// used to mean opening the rules window, aiming it at a port picked before the
/// rule was written, and typing the rule out again.
///
/// The menu is two faces because the desk is: a strip, and then which side of
/// it, only where there is a side to ask about.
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
    // up in the rules window and on the patchbay and nowhere in here — so the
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

/// **A row of the patchbay reaches what the device behind it publishes.**
///
/// A patchbay draws conclusions — a name and a run of ticks — and the inspector
/// draws the reasons. Getting from one to the other meant opening the inspector
/// by hand and finding the same device again in a list of everything on the
/// machine, then reading a property off it and writing a rule out somewhere
/// else again. The press carries the rule: the window opens narrowed to that
/// device, by the very rule a link to it would be made of.
///
/// The press is in the manual's patchbay, which is the only graph this suite
/// has; the window it opens is the application's own, since a demo replaces the
/// model and nothing else.
#[tracing::instrument(skip_all)]
pub async fn the_patchbay_reaches_the_inspector_by_a_rule(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    let inspect = format!("{PATCHBAY_DEMO} [data-test='graph-inspect']");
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

    // One press per device the demo graph publishes into this side, and the
    // first of them is Firefox: the rows are in the order their names read in.
    driver.wait_count(&inspect, 4).await?;
    driver.press_nth(&inspect, 0).await?;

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
        "the patchbay handed the inspector {written:?} rather than a rule naming \
         the device the press was on"
    );

    Ok(())
}

/// The patchbay demo, and the two states of a cell this test is about.
const PATCHBAY_DEMO: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay']";

/// Its two axes, and what each of them is read by: livemix's own ports across
/// the top, one column apiece until a column is opened into its channels; the
/// graph's nodes down the side, one row apiece until a row is opened into the
/// ports that node publishes. A head appears exactly where a run does.
const DEMO_COLUMN: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] \
                           [data-test='graph-column']";
const DEMO_COLUMN_HEAD: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] \
                                [data-test='graph-head']";
const DEMO_ROW: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] \
                        [data-test='graph-row']";
const DEMO_ROW_HEAD: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] \
                             [data-test='graph-node-head']";

/// The press that opens one of them out. It is the same control on both axes,
/// so which axis it stands on is the only thing that tells two of them apart.
const OPEN_PORT: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] \
                         [data-test='routing-open'][data-axis='port']";
const OPEN_NODE: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] \
                         [data-test='routing-open'][data-axis='node']";

/// The crosspoints, and the ones that are a link livemix keeps.
const DEMO_TICK: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] .link-toggle";
const DEMO_ON: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] .link-toggle.on";

/// **A link somebody else made is a third state, and pressing it adopts it.**
///
/// The case this is about is the common one: a desktop, a patchbay or `pw-link`
/// has wired something into a livemix port, so the signal really is travelling
/// and livemix has no rule saying it should be. Drawn as an empty cell that
/// would be a lie — the port would read as unwired while audio went through it
/// — and drawn as a tick it would be a promise livemix does not keep, since
/// nothing puts that link back once the device goes.
///
/// The press writes the exact rule, which is the same press an empty cell
/// carries; the server's own reconciler is what then takes the hand-made link
/// down as it makes the rule's. Only the first half of that is visible here: a
/// demo has no server, and `e2e::run` starts livemix `without_audio`, so the
/// real window has no graph to wire. What is asserted is the state and the
/// gesture, which is the whole of what a browser decides.
#[tracing::instrument(skip_all)]
pub async fn the_patchbay_offers_to_adopt_a_link_somebody_else_made(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const UNADOPTED: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] \
                             .link-toggle.unadopted";
    const LINKED: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] .link-toggle.on";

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
        .wait_until("the patchbay demo's cells", async || {
            Ok(!driver.find_all(By::Css(PATCHBAY_DEMO)).await?.is_empty())
        })
        .await?;

    // Exactly the one the demo graph is seeded with, and nothing livemix made:
    // the desk the manual is drawn on has no rules on it.
    driver.wait_count(UNADOPTED, 1).await?;
    driver.wait_count(LINKED, 0).await?;

    driver.find_all(By::Css(UNADOPTED)).await?[0]
        .scroll_into_view()
        .await?;

    driver.snapshot("patchbay-unadopted").await?;
    driver.press_nth(UNADOPTED, 0).await?;

    // The rule is written, so the cell is a link livemix keeps — and the
    // question is gone, which is what says the press answered it rather than
    // adding a second thing beside it.
    driver.wait_count(LINKED, 1).await?;
    driver.wait_count(UNADOPTED, 0).await?;

    Ok(())
}

/// **A port is one column of the patchbay until it is opened out.**
///
/// The links windows drew a column per *channel*, so a desk of stereo ports was
/// a matrix with twice as many columns as it had strips — the very fault the
/// routing matrix was taken apart to fix, in the window beside it. A port is one
/// column now, with the same press on the cell carrying its name, and a tick on
/// a collapsed column patches every channel under it: wiring a device into a
/// stereo strip is one press, and both sides of it go to the same place.
///
/// Read on the manual's own patchbay, for the reason the tests around it are:
/// `e2e::run` starts livemix `without_audio`, so the real window has no graph to
/// wire and no rows to draw. The demo is the same component on a made-up
/// machine, and the desk it is played on has one stereo input for exactly this.
#[tracing::instrument(skip_all)]
pub async fn a_port_is_one_column_of_the_patchbay_until_it_is_opened(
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
    // column like the two mono ones beside it, and nothing is headed, since a
    // head is what names a run of channels.
    driver.wait_count(DEMO_COLUMN, 3).await?;
    driver.wait_count(DEMO_COLUMN_HEAD, 0).await?;

    // And exactly one of them offers the press, because only one of them has
    // anything to open.
    driver.wait_count(OPEN_PORT, 1).await?;

    // A press on a collapsed column wires the whole port: one press, and the
    // row it was made on reaches both channels of that strip.
    driver.wait_count(DEMO_ON, 0).await?;
    driver.press_nth(DEMO_TICK, 2).await?;
    driver.wait_count(DEMO_ON, 1).await?;

    driver.find_all(By::Css(OPEN_PORT)).await?[0]
        .scroll_into_view()
        .await?;

    driver.press_nth(OPEN_PORT, 0).await?;

    // Opened, the port is its two channels under one head — and the one press
    // above shows as what it wrote: a link on each of them.
    driver.wait_count(DEMO_COLUMN, 4).await?;
    driver.wait_count(DEMO_COLUMN_HEAD, 1).await?;
    driver.wait_count(DEMO_ON, 2).await?;

    driver.snapshot("patchbay-opened").await?;

    // Put away again, and the same press takes both links away: a run that came
    // on as one thing goes off as one thing.
    driver.press_nth(OPEN_PORT, 0).await?;
    driver.wait_count(DEMO_COLUMN, 3).await?;
    driver.wait_count(DEMO_ON, 1).await?;

    driver.press_nth(DEMO_TICK, 2).await?;
    driver.wait_count(DEMO_ON, 0).await?;

    Ok(())
}

/// **And a node out in the graph is one row until it is opened**, with the
/// pairing a press on a collapsed crosspoint writes being the natural fold.
///
/// The rows were one per *port* a node publishes, which is the longer axis of
/// the two: a machine of stereo devices was a matrix as deep as it had
/// endpoints, and patching a device into a strip was two presses in two rows
/// that are only ever pressed together. The press is the one the columns carry,
/// on the name that already heads the run.
///
/// **The fold is what makes one press on a collapsed pairing honest**: a stereo
/// device into a stereo strip lands FL on L and FR on R, so opening either side
/// afterwards reads back a diagonal and not a square. That is `ChannelMap::fold`'s
/// own rule — the one the mixer applies before a map is set on a link — said
/// over ports and channels instead of two channel layouts.
#[tracing::instrument(skip_all)]
pub async fn a_node_is_one_row_of_the_patchbay_until_it_is_opened(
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

    // Four nodes on the demo graph publish into this side, and each is one row:
    // nine endpoints between them, none of which is a row of its own yet. One
    // head, and it is the webcam's: a node publishing a single port is drawn a
    // port at a time whatever the set says, since a row calling one port a whole
    // device would say less than the port's own name does. The three with
    // something to collapse have none.
    driver.wait_count(DEMO_ROW, 4).await?;
    driver.wait_count(DEMO_ROW_HEAD, 1).await?;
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
    driver.press_nth(OPEN_PORT, 0).await?;

    driver.wait_count(DEMO_ROW_HEAD, 2).await?;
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

    driver.snapshot("patchbay-node-opened").await?;

    // Put the node away again, and the row it comes back as is still the one
    // that carries both links.
    driver.press_nth(OPEN_NODE, 0).await?;
    driver.wait_count(DEMO_ROW, 4).await?;
    driver.wait_count(DEMO_ROW_HEAD, 1).await?;
    driver.wait_count(DEMO_ON, 2).await?;

    Ok(())
}

/// The bar of the first meter on a demo, which is drawn as what it *covers*.
const DEMO_METER: &str = "[data-test='help-body'] .help-demo line-meter .cover";

/// **A demo has something going through it.**
///
/// A meter reading nothing beside the paragraph explaining what a meter is reads
/// as a mixer that is not working, which is the wrong lesson for a manual to be
/// teaching in passing. Everything else about a demo is the real component on a
/// model that happens to be made up; the levels are the one part of that model
/// that is not stored anywhere but *arrives*, so the demo states them itself.
///
/// Asserted as movement rather than as a number: what is drawn at any one moment
/// is the meter's own ballistics, and what has to be true is that it is being
/// given something to follow.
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

/// **A node's name fills the column, is set against the right of it, and what is
/// past the cap wraps rather than being cut.**
///
/// A node is named by whatever published it, and what the graph publishes is a
/// device description — *Built-in Audio Analog Stereo* — so the patchbay's name
/// column was as wide as the longest name on the machine and the ticks the
/// matrix is *for* were pushed off the side of the panel.
///
/// The cap alone was not the answer: ellipsed, a machine with two of anything
/// showed a column of identical stubs, since what tells one device from another
/// is usually the end of its name. A group head stands beside a whole run of
/// ports, so it has room to grow down that a single-line head does not.
///
/// **And the cap is on the column, not on the name in it.** A row that is a
/// whole device spans *both* columns of names — there is no port to name beside
/// it — so a name held to the width of one of them wrapped with the other
/// standing empty next to it. What is capped is how wide the column may get;
/// what the name then takes is the column.
///
/// Read on the manual's own patchbay, because that is the only place in this
/// suite where there is a graph to draw: `e2e::run` starts livemix
/// `without_audio`, so the real window has no nodes in it. The demo's are the
/// same component drawing the same markup against a made-up machine, and one of
/// them is deliberately long enough to need a second line.
#[tracing::instrument(skip_all)]
pub async fn a_nodes_name_wraps_inside_the_cap_on_its_column(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NODE: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] .graph-node";
    const HEAD: &str =
        "[data-test='help-body'] .help-demo[data-demo='patchbay'] .matrix-group-side";
    const LABEL: &str =
        "[data-test='help-body'] .help-demo[data-demo='patchbay'] .graph-node > span";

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
        .wait_until("the patchbay demo's nodes", async || {
            Ok(!driver.find_all(By::Css(NODE)).await?.is_empty())
        })
        .await?;

    // The demo is well down a long page, so it is brought into view before the
    // camera: a snapshot of the paragraphs above it says nothing about the thing
    // this is looking at.
    driver.find_all(By::Css(NODE)).await?[0]
        .scroll_into_view()
        .await?;
    driver.snapshot("patchbay-names").await?;

    let names = driver.find_all(By::Css(NODE)).await?;
    let heads = driver.find_all(By::Css(HEAD)).await?;

    ensure!(
        names.len() == heads.len() && !names.is_empty(),
        "the demo drew {} names in {} heads",
        names.len(),
        heads.len()
    );

    // What each name leaves of the cell it stands in, and what the writing
    // inside it leaves on the right. The first says the box fills its column,
    // the second that the words are set against one edge — two different
    // measurements now that the box is the column, where one used to answer
    // both.
    let mut insets = Vec::new();
    let mut gaps = Vec::new();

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

        insets.push(head.width - name.width);
    }

    // **Every one of them leaves the same, which is what says they fill.** A box
    // as wide as its own name leaves whatever that name did not use, so names of
    // three lengths leave three different amounts; a box that has taken its
    // column leaves the cell's own padding and nothing else, whatever it says.
    // The padding is not spelled here — what is asserted is that it is the same
    // for all of them, which is the claim.
    let nearest = insets.iter().copied().fold(f64::INFINITY, f64::min);
    let furthest = insets.iter().copied().fold(0.0f64, f64::max);

    ensure!(
        furthest - nearest <= 1.0,
        "the names on the patchbay leave between {nearest}px and {furthest}px of \
         their columns, so they are sized to themselves rather than filling"
    );

    // And the writing inside is set against the right of it: this is the one
    // head in the application that runs to several lines, and what makes a
    // column of names readable is one edge to scan down.
    for (label, head) in driver.find_all(By::Css(LABEL)).await?.iter().zip(&heads) {
        let label = label.rect().await?;
        let head = head.rect().await?;

        let before = label.x - head.x;
        let after = (head.x + head.width) - (label.x + label.width);

        ensure!(
            after <= before + 1.0,
            "a node's name stands {before}px from the left of its column and \
             {after}px from the right, so it is not set against the right"
        );

        gaps.push(after);
    }

    let nearest = gaps.iter().copied().fold(f64::INFINITY, f64::min);
    let furthest = gaps.iter().copied().fold(0.0f64, f64::max);

    ensure!(
        furthest - nearest <= 1.0,
        "the names on the patchbay stand between {nearest}px and {furthest}px \
         from the right of their column, so they are not set against one edge"
    );

    // **And one of them is actually on more than one line**, or none of this
    // proves the cap does anything: short names sit inside any cap there is, and
    // a test that only asked whether they fitted would pass with the cap taken
    // off. The demo's interface is named the way a real one is, at a line's
    // length.
    //
    // Read with its node **opened**, which is where a name is held to one column
    // rather than to the two a whole device spans: that is the case the cap is
    // for, since the head is then standing beside a run of port names that need
    // the room. Collapsed, the same name has both columns and fits on one line,
    // which is the whole point of the change that put it there.
    driver.press_nth(OPEN_NODE, 1).await?;
    driver.wait_count(DEMO_ROW_HEAD, 2).await?;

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
        "every name on the patchbay is {short}px tall, so none of them is \
         wrapping and the cap is not doing anything"
    );

    Ok(())
}

/// **The press that opens a run stands in a column of its own, and everything
/// on a row stands in the middle of it.**
///
/// The two go together because they are the same fault: a name here is capped
/// and wraps, so a row is as tall as whatever its device is called and as wide
/// as however much of the cap that name used. A press drawn inside the name
/// cell was therefore at a different place on every row — a run of devices was
/// a run of presses scattered across the column, and the one thing a column of
/// controls is read by is being able to run a finger down it. A tick left at the
/// top of a row two lines tall came loose from the name it answers to in the
/// same way.
///
/// Read on the manual's own patchbay, for the reason the test above is: the
/// suite's livemix runs `without_audio`, so this is the only graph there is to
/// draw, and one of its devices is deliberately named at a line's length.
#[tracing::instrument(skip_all)]
pub async fn the_presses_that_open_a_run_stand_in_a_column_of_their_own(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const ACTS: &str = "[data-test='help-body'] .help-demo[data-demo='patchbay'] \
                        [data-test='graph-actions']";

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
    driver.snapshot("patchbay-openers").await?;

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

    // The ticks likewise. Three columns while every port is collapsed, so the
    // ticks come three to a row in the order the rows are drawn in.
    let ticks = driver.find_all(By::Css(DEMO_TICK)).await?;

    ensure!(
        ticks.len() == names.len() * 3,
        "the matrix drew {} ticks over {} rows, so they are not three to a row",
        ticks.len(),
        names.len()
    );

    for (row, name) in names.iter().enumerate() {
        let name = name.rect().await?;
        let middle = name.y + name.height / 2.0;

        for column in 0..3 {
            let tick = ticks[row * 3 + column].rect().await?;
            let tick = tick.y + tick.height / 2.0;

            ensure!(
                (tick - middle).abs() <= 1.0,
                "a tick is centred at {tick}px on a row centred at {middle}px, \
                 so it is standing at the top of a row taller than itself"
            );
        }
    }

    Ok(())
}
