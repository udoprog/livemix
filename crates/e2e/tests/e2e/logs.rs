//! The window that shows what the server has been logging.
//!
//! **The suite is the thing doing the logging.** A test drives one livemix in
//! this very process, and there is one `tracing` subscriber per process, so a
//! line written here goes through the same ring the window reads — which is what
//! makes "a line arrives while the window is open" something that can be asked
//! for rather than waited on. See `harness::Runner`, which installs
//! `livemix::logging::collector` beside the suite's own formatter.
//!
//! That ring is shared with every other worker's livemix, so **nothing here
//! counts rows**: each test narrows the window to a marker of its own and
//! asserts on what is left. A count of everything on screen would be a count of
//! whatever the rest of the suite happened to be doing.

use e2e::prelude::*;

/// The log row of the toolbar's windows menu, and the window it opens.
const LOGS_ENTRY: &str = "toolbar-logs";
const LOGS_WINDOW: &str = "[data-window='logs']";

/// One line, and the two levels these tests write at. `data-level` rather than
/// the word beside it: the word is the reader's language and the attribute is
/// not.
const LOG_MESSAGE: &str = ".log-message";
const INFO_LINE: &str = ".log-line[data-level='info']";
const WARN_LINE: &str = ".log-line[data-level='warn']";

/// The bar over the list: what is searched for, the way back from it, and which
/// levels are shown.
const LOGS_SEARCH: &str = "[data-test='logs-search']";
const LOGS_SEARCH_RESET: &str = "[data-test='logs-search-reset']";
const LOGS_LEVEL: &str = "[data-test='logs-level']";
const LOGS_EMPTY: &str = "[data-test='logs-empty']";

/// The row of the level menu that narrows the list to warnings and worse.
const LEVEL_WARN: &str = "[data-choice='warn']";

/// Open the window and narrow it to one test's own lines.
///
/// Narrowed *before* anything is asserted, because the ring is the whole
/// process's: every other worker's livemix is writing into it while this runs.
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
                let shown = driver.find_all_texts(LOG_MESSAGE).await?;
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
    _: &mut Session,
) -> Result<()> {
    const MARKER: &str = "e2e-log-arrives";

    open_logs(driver, MARKER).await?;

    // Nothing holds it yet, and the window says so rather than drawing an empty
    // list — which is the difference between a filter that found nothing and a
    // server that has said nothing.
    driver.wait_count(LOGS_EMPTY, 1).await?;

    tracing::info!("{MARKER} a line the window has not seen yet");

    wait_lines(driver, &[MARKER]).await?;

    // And it is drawn as what it is. The level is the one part of a line that is
    // coloured, so getting it wrong is a warning that reads as an ordinary line.
    driver.wait_count(INFO_LINE, 1).await?;
    driver.wait_count(WARN_LINE, 0).await?;

    Ok(())
}

/// **A level shows everything at least that serious**, rather than that level
/// alone: somebody who narrows to warnings is asking what went wrong, and an
/// error hidden under that filter is the one line they came for.
#[tracing::instrument(skip_all)]
pub async fn a_level_shows_everything_at_least_that_serious(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MARKER: &str = "e2e-log-level";

    tracing::info!("{MARKER} ordinary");
    tracing::warn!("{MARKER} trouble");

    open_logs(driver, MARKER).await?;

    // Info is what the window opens at, and both lines are at least that
    // serious. In the order they were written, which is what a log is.
    wait_lines(driver, &[MARKER, MARKER]).await?;
    driver.wait_count(INFO_LINE, 1).await?;
    driver.wait_count(WARN_LINE, 1).await?;

    driver.find_one_by(LOGS_LEVEL).await?.click().await?;
    driver.find_one_by(LEVEL_WARN).await?.click().await?;

    driver.wait_count(INFO_LINE, 0).await?;
    driver.wait_count(WARN_LINE, 1).await?;

    Ok(())
}

/// The way back from a search is a press, not a field to be emptied by hand —
/// the same button every other text field in the application is joined to.
#[tracing::instrument(skip_all)]
pub async fn a_search_is_taken_back_by_the_button_beside_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MARKER: &str = "e2e-log-search";

    tracing::info!("{MARKER} the one line this test is about");

    open_logs(driver, MARKER).await?;
    wait_lines(driver, &[MARKER]).await?;

    // Something no line holds, which is the state the button undoes.
    driver
        .find_one_by(LOGS_SEARCH)
        .await?
        .send_keys("-and-nothing-else")
        .await?;

    driver.wait_count(LOGS_EMPTY, 1).await?;

    driver.find_one_by(LOGS_SEARCH_RESET).await?.click().await?;

    // Back to the whole log, which is more than this test's own line: what is
    // asserted is that the marker is among them again, since everything else on
    // screen belongs to whatever else the suite is running.
    driver
        .wait_until("the log to be whole again", async || {
            let shown = driver.find_all_texts(LOG_MESSAGE).await?;
            Ok(shown.iter().any(|line| line.contains(MARKER)))
        })
        .await?;

    Ok(())
}
