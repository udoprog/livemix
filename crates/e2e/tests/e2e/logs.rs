//! The window that shows what the server has been logging.
//!
//! Entries are explicit fixtures in this desk's injected log source. These
//! tests cover the browser and server log contract, independently of diagnostic
//! tracing capture, which has its own logging-module tests.

use e2e::prelude::*;

/// The log row of the toolbar's windows menu, and the window it opens.
const LOGS_ENTRY: &str = "toolbar-logs";
const LOGS_WINDOW: &str = "[data-window='logs']";

/// One line, and the levels these tests write at. `data-level` rather than the
/// word beside it: the word is the reader's language and the attribute is not.
const LOG_MESSAGE: &str = ".log-message";
const INFO_LINE: &str = ".log-line[data-level='info']";
const WARN_LINE: &str = ".log-line[data-level='warn']";
const DEBUG_LINE: &str = ".log-line[data-level='debug']";

/// The bar over the list: what is searched for, the way back from it, and which
/// levels are shown.
const LOGS_SEARCH: &str = "[data-test='logs-search']";
const LOGS_SEARCH_RESET: &str = "[data-test='logs-search-reset']";
const LOGS_LEVEL: &str = "[data-test='logs-level']";
const LOGS_EMPTY: &str = "[data-test='logs-empty']";
const LOGS_FOLDER: &str = "[data-test='logs-folder']";
const LOGS_FOLLOW: &str = "[data-test='logs-follow']";

/// The list itself, for weighing what it can show against what it is holding.
const LOGS_LIST: &str = "[data-test='logs-list']";

/// The rows of the level menu these tests reach for, and the note that appears
/// under it once the level is one the audio thread pays for.
const LEVEL_INFO: &str = "[data-test='logs-level-info']";
const LEVEL_DEBUG: &str = "[data-test='logs-level-debug']";
const LEVEL_COST: &str = "[data-test='logs-level-cost']";

/// The way out of the window, for the half of the level test that is about
/// whether anything is remembered.
const LOGS_CLOSE: &str = "//*[@data-window='logs']//*[@data-test='window-close']";

/// The toolbar's error mark, and the row a jump lands on and highlights.
const ERROR_MARK: &str = "[data-test='toolbar-error']";
const TARGET_LINE: &str = "[data-test='logs-target']";

/// Open the window and narrow it to one test's own lines.
async fn open_logs(driver: &TestDriver, marker: &str) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LOGS_ENTRY).await?;
    driver.wait_count(LOGS_WINDOW, 1).await?;

    driver
        .find_one_by(LOGS_SEARCH)
        .await?
        .send_keys(marker)
        .await?;

    Ok(())
}

/// Wait until the lines on show are exactly the ones named, in order.
async fn wait_lines(driver: &TestDriver, expected: &[&str]) -> Result<()> {
    driver
        .wait_until(
            format_args!("the log to be showing {expected:?}"),
            async || {
                let shown = driver.rendered_texts(LOG_MESSAGE).await?;
                Ok(shown.len() == expected.len()
                    && shown
                        .iter()
                        .zip(expected)
                        .all(|(line, want)| line.contains(want)))
            },
        )
        .await
}

/// **A line written while the window is up arrives in it**, which is the whole
/// claim: the log is asked for on a clock rather than pushed, so a window that
/// only ever showed what was there when it opened would look identical until
/// something happened.
#[tracing::instrument(skip_all)]
pub async fn a_line_logged_while_the_window_is_open_arrives_in_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const MARKER: &str = "e2e-log-arrives";

    open_logs(driver, MARKER).await?;

    driver.wait_count(LOGS_EMPTY, 1).await?;

    _ = session.logs().record(
        api::LogLevel::Info,
        "e2e::logs",
        &format!("{MARKER} a line the window has not seen yet"),
    );

    wait_lines(driver, &[MARKER]).await?;

    driver.wait_count(INFO_LINE, 1).await?;
    driver.wait_count(WARN_LINE, 0).await?;

    let folder = driver.find_one_by(LOGS_FOLDER).await?;

    ensure!(
        folder.prop("textContent").await?.trim().is_empty(),
        "the folder press still carries a visible label, not just its icon"
    );

    driver.snapshot("logs-window").await?;

    Ok(())
}

/// Choose one level in the picker, opening the menu first.
async fn choose_level(driver: &TestDriver, choice: &str) -> Result<()> {
    driver.find_one_by(LOGS_LEVEL).await?.click().await?;
    driver.find_one_by(choice).await?.click().await?;
    Ok(())
}

/// Wait until some line on show holds `needle`.
async fn wait_for_line(
    driver: &TestDriver,
    needle: &str,
    each: impl AsyncFn() -> Result<()>,
) -> Result<()> {
    driver
        .wait_until(format_args!("a line holding {needle:?}"), async || {
            each().await?;

            let shown = driver.rendered_texts(LOG_MESSAGE).await?;
            Ok(shown.iter().any(|line| line.contains(needle)))
        })
        .await
}

/// **Turning the level up makes the server write more, and it is remembered.**
#[tracing::instrument(skip_all)]
pub async fn the_level_reaches_the_server_and_is_remembered(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const MARKER: &str = "e2e-log-level";

    const TARGET: &str = "livemix::e2e_log_level";

    open_logs(driver, MARKER).await?;

    _ = session.logs().record(
        api::LogLevel::Debug,
        TARGET,
        &format!("{MARKER} beneath the floor"),
    );
    driver.wait_count(LOGS_EMPTY, 1).await?;

    choose_level(driver, LEVEL_DEBUG).await?;

    wait_for_line(driver, "over the floor", async || {
        _ = session.logs().record(
            api::LogLevel::Debug,
            TARGET,
            &format!("{MARKER} over the floor"),
        );
        Ok(())
    })
    .await?;

    driver.wait_count(LEVEL_COST, 1).await?;

    _ = session
        .logs()
        .record(api::LogLevel::Info, TARGET, &format!("{MARKER} ordinary"));
    _ = session
        .logs()
        .record(api::LogLevel::Warn, TARGET, &format!("{MARKER} trouble"));

    wait_for_line(driver, "ordinary", async || Ok(())).await?;
    wait_for_line(driver, "trouble", async || Ok(())).await?;

    driver
        .find_one_by(By::XPath(LOGS_CLOSE))
        .await?
        .click()
        .await?;
    driver.wait_count(LOGS_WINDOW, 0).await?;

    open_logs(driver, MARKER).await?;
    driver.wait_texts(LOGS_LEVEL, ["Debug"]).await?;

    wait_for_line(driver, "over the floor", async || Ok(())).await?;

    let debug_lines = driver.find_all(By::Css(DEBUG_LINE)).await?;
    ensure!(
        !debug_lines.is_empty(),
        "the line just waited for has a message but not the level it was \
         logged at"
    );

    choose_level(driver, LEVEL_INFO).await?;

    driver.wait_count(DEBUG_LINE, 0).await?;
    driver.wait_count(INFO_LINE, 1).await?;
    driver.wait_count(WARN_LINE, 1).await?;

    driver.wait_count(LEVEL_COST, 0).await?;

    Ok(())
}

/// The way back from a search is a press, not a field to be emptied by hand —
/// the same button every other text field in the application is joined to.
#[tracing::instrument(skip_all)]
pub async fn a_search_is_taken_back_by_the_button_beside_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const MARKER: &str = "e2e-log-search";

    _ = session.logs().record(
        api::LogLevel::Info,
        "e2e::logs",
        &format!("{MARKER} the one line this test is about"),
    );

    open_logs(driver, MARKER).await?;
    wait_lines(driver, &[MARKER]).await?;

    driver
        .find_one_by(LOGS_SEARCH)
        .await?
        .send_keys("-and-nothing-else")
        .await?;

    driver.wait_count(LOGS_EMPTY, 1).await?;

    driver.find_one_by(LOGS_SEARCH_RESET).await?.click().await?;

    driver
        .wait_until("the log to be whole again", async || {
            let shown = driver.rendered_texts(LOG_MESSAGE).await?;
            Ok(shown.iter().any(|line| line.contains(MARKER)))
        })
        .await?;

    Ok(())
}

/// A message with nowhere near enough room left for it on the row, written by a
/// part whose name is long enough to leave it none: the two together are what a
/// narrow window actually gets, and either alone lets the row off lightly.
const LONG_MESSAGE: &str = "a line long enough that no window this narrow can \
     hold it on one row, ending in /a/single/unbroken/path/with/nowhere/\
     obvious/to/break/it";
const LONG_TARGET: &str = "livemix::e2e_log_wrap::a_part_with_a_long_name";

/// **A line too long for the width it is given wraps onto the next row**, which
/// is the only way a narrow window can show one whole: the timestamp, the level
/// and the part that wrote it each have a width of their own to keep, and what
/// is left over is the message's.
#[tracing::instrument(skip_all)]
pub async fn a_long_line_wraps_rather_than_running_off_the_side(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const MARKER: &str = "e2e-log-wrap";

    const NARROW: (u32, u32) = (400, 700);

    driver.set_window_size(NARROW.0, NARROW.1).await?;

    open_logs(driver, MARKER).await?;
    driver.wait_count(LOGS_EMPTY, 1).await?;

    _ = session
        .logs()
        .record(api::LogLevel::Info, "e2e::logs", &format!("{MARKER} short"));
    wait_lines(driver, &["short"]).await?;

    let lines = driver.find_all(By::Css(INFO_LINE)).await?;
    let short = lines[0].prop("offsetHeight").await?.parse::<f64>()?;

    _ = session.logs().record(
        api::LogLevel::Info,
        LONG_TARGET,
        &format!("{MARKER} {LONG_MESSAGE}"),
    );
    wait_lines(driver, &["short", "unbroken"]).await?;

    driver.snapshot("logs-long-line").await?;

    let lines = driver.find_all(By::Css(INFO_LINE)).await?;
    let long = lines[1].prop("offsetHeight").await?.parse::<f64>()?;

    ensure!(
        long > short,
        "the long line is {long}px and the short one {short}px, so it is being \
         cut off rather than wrapped"
    );

    let list = driver.find_one_by(LOGS_LIST).await?;
    let drawn = list.prop("clientWidth").await?.parse::<f64>()?;
    let whole = list.prop("scrollWidth").await?.parse::<f64>()?;

    ensure!(
        whole <= drawn + 1.0,
        "the list is {drawn}px wide and holds {whole}px of line, so the long \
         one is running off the side instead of wrapping"
    );

    Ok(())
}

/// **An editor error appears in the log, and the toolbar mark opens it at that
/// row.** The refusal itself is the same one `rules::a_rule_can_be_asked_for_
/// again` raises -- a request the connection drops out from under, which is a
/// genuine editor error rather than anything written straight into the ring --
/// but here it is the log entry and the mark's own press that are under test,
/// not the request that failed. `LOST` is how that error's own message reads,
/// the words the editor writes in front of whatever the socket said.
#[tracing::instrument(skip_all)]
pub async fn an_editor_error_opens_the_log_at_its_row(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const LOST: &str = "Connection lost; reconnecting";

    driver.wait_page("page-mix").await?;

    driver.open_window(LOGS_ENTRY).await?;
    driver.wait_count(LOGS_WINDOW, 1).await?;

    session.stop_server().await?;
    driver.find_one_by(LOGS_FOLDER).await?.click().await?;

    driver.wait_count(ERROR_MARK, 1).await?;

    session.start_server().await?;

    wait_for_line(driver, LOST, async || Ok(())).await?;

    driver
        .find_one_by(By::XPath(LOGS_CLOSE))
        .await?
        .click()
        .await?;
    driver.wait_count(LOGS_WINDOW, 0).await?;

    driver.find_one_by(ERROR_MARK).await?.click().await?;

    driver.wait_count(LOGS_WINDOW, 1).await?;
    driver.wait_count(TARGET_LINE, 1).await?;
    driver.wait_count(ERROR_MARK, 0).await?;

    let target = driver.find_one_by(TARGET_LINE).await?;

    ensure!(
        target.prop("textContent").await?.contains(LOST),
        "the highlighted row is not the error the mark stood for"
    );

    ensure!(
        target.attr("data-level").await? == "error",
        "the highlighted row was not written as an error"
    );

    driver.snapshot("logs-jump").await?;

    Ok(())
}

/// Whether the list stands at its foot, where a followed log is kept.
async fn at_foot(driver: &TestDriver) -> Result<bool> {
    let list = driver.find_one_by(LOGS_LIST).await?;
    let top = list.prop("scrollTop").await?.parse::<f64>()?;
    let seen = list.prop("clientHeight").await?.parse::<f64>()?;
    let whole = list.prop("scrollHeight").await?.parse::<f64>()?;
    Ok(top + seen >= whole - 2.0)
}

/// **Follow is a press in the window's toolbar that says whether it is held
/// down.** Scrolling up lets it go, and pressing it again takes the list back
/// to its newest line.
#[tracing::instrument(skip_all)]
pub async fn follow_is_a_pressed_toolbar_item_scrolling_up_lets_go(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const MARKER: &str = "e2e-log-follow";
    const LINES: usize = 80;

    open_logs(driver, MARKER).await?;

    for n in 0..LINES {
        _ = session.logs().record(
            api::LogLevel::Info,
            "e2e::logs",
            &format!("{MARKER} line {n}"),
        );
    }

    driver
        .wait_until("every line to arrive", async || {
            Ok(driver.rendered_texts(LOG_MESSAGE).await?.len() == LINES)
        })
        .await?;

    let pressed = |on: bool| format!("[data-window='logs'] {LOGS_FOLLOW}[aria-pressed='{on}']");

    driver.wait_count(pressed(true).as_str(), 1).await?;
    driver
        .wait_until("the followed list to stand at its foot", async || {
            at_foot(driver).await
        })
        .await?;

    let list = driver.find_one_by(LOGS_LIST).await?;
    driver.scroll_top(&list, 0).await?;

    driver.wait_count(pressed(false).as_str(), 1).await?;

    driver.press_nth(LOGS_FOLLOW, 0).await?;

    driver.wait_count(pressed(true).as_str(), 1).await?;
    driver
        .wait_until("the list to go back to its foot", async || {
            at_foot(driver).await
        })
        .await?;

    Ok(())
}
