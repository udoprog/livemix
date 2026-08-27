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
//!
//! # And the level is shared too, which is why one test owns it
//!
//! The level is not a window's filter any more but
//! `api::ServerConfig::level`, which `livemix::logging::set_level` puts into the
//! process's one subscriber — the same subscriber every worker in this run is
//! logging through. **So moving it moves it for the whole suite**, and two
//! tests moving it at once would each be reading the other's answer.
//!
//! Two rules fall out of that, and
//! [`the_level_reaches_the_server_and_is_remembered`] is written to keep both:
//!
//! - **One test touches it.** Everything about the level is asserted there
//!   rather than spread over several that could be scheduled together.
//! - **It never goes below `Info`.** Raising the floor is additive — every other
//!   worker's lines still get written, there are simply more of them — where
//!   lowering it past the default would drop the `tracing::info!` markers the
//!   rest of this file is waiting on and fail whatever happened to be running.
//!   That is also why the "at least this serious" claim is asserted downwards
//!   from `Debug` rather than upwards from `Warn`, which is what it used to do
//!   back when the picker only ever hid lines.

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

/// The rows of the level menu these tests reach for, and the note that appears
/// under it once the level is one the audio thread pays for.
const LEVEL_INFO: &str = "[data-choice='info']";
const LEVEL_DEBUG: &str = "[data-choice='debug']";
const LEVEL_COST: &str = "[data-test='logs-level-cost']";

/// The way out of the window, for the half of the level test that is about
/// whether anything is remembered.
const LOGS_CLOSE: &str = "//*[@data-window='logs']//*[@data-test='window-close']";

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

/// Choose one level in the picker, opening the menu first.
async fn choose_level(driver: &TestDriver, choice: &str) -> Result<()> {
    driver.find_one_by(LOGS_LEVEL).await?.click().await?;
    driver.find_one_by(choice).await?.click().await?;
    Ok(())
}

/// Wait until some line on show holds `needle`.
///
/// The "at least one" counterpart of [`wait_lines`], for the claims that cannot
/// count: a level is stored by a request going to the server and applied when it
/// gets there, so a line written the instant after the press may be written
/// before the press has landed. What that costs is writing it again, which is
/// what this does — and therefore how many lines end up in the ring is not a
/// thing to assert on.
async fn wait_for_line(
    driver: &TestDriver,
    needle: &str,
    each: impl AsyncFn() -> Result<()>,
) -> Result<()> {
    driver
        .wait_until(format_args!("a line holding {needle:?}"), async || {
            each().await?;

            let shown = driver.find_all_texts(LOG_MESSAGE).await?;
            Ok(shown.iter().any(|line| line.contains(needle)))
        })
        .await
}

/// **Turning the level up makes the server write more, and it is remembered.**
///
/// The bug this is here for: the picker filtered lines already in hand, and the
/// server writes at `info` unless `RUST_LOG` said otherwise — so asking for
/// `debug` filtered a ring with no `debug` in it and nothing happened at all.
/// The one direction anybody moves a log level in was the one that did nothing,
/// and closing the window forgot the answer besides.
///
/// Asserted at a target of this test's own, because a target is the one thing a
/// stored level does *not* overrule: a line at `e2e` would be let through by
/// whatever the suite was told on the command line, and would prove nothing
/// about the floor having moved.
///
/// **This is the only test that moves the level**, and it never moves it below
/// `Info`; see this module's own documentation for why both of those matter.
#[tracing::instrument(skip_all)]
pub async fn the_level_reaches_the_server_and_is_remembered(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MARKER: &str = "e2e-log-level";

    // A target of this test's own, and one that is not in `logging::QUIET`.
    const TARGET: &str = "livemix::e2e_log_level";

    open_logs(driver, MARKER).await?;

    // Written before anything is asked for and never seen, because at the level
    // the server starts at this line is not written at all. That is the whole
    // complaint stated as an assertion: the window is empty, and turning the
    // picker up is what has to change it.
    tracing::debug!(target: TARGET, "{MARKER} beneath the floor");
    driver.wait_count(LOGS_EMPTY, 1).await?;

    choose_level(driver, LEVEL_DEBUG).await?;

    // And now the same line arrives — which it can only do if the picker reached
    // the server's own filter rather than this window's view of what the server
    // had already said. Written on every look rather than once; see
    // [`wait_for_line`].
    wait_for_line(driver, "over the floor", async || {
        tracing::debug!(target: TARGET, "{MARKER} over the floor");
        Ok(())
    })
    .await?;

    // What it costs is said where it is being paid.
    driver.wait_count(LEVEL_COST, 1).await?;

    // **A level shows everything at least that serious**, rather than that level
    // alone: somebody watching at `debug` has not asked to stop being told what
    // went wrong. Written once each, because `info` and `warn` are over the
    // floor either way and so cannot race the press above.
    tracing::info!("{MARKER} ordinary");
    tracing::warn!("{MARKER} trouble");

    wait_for_line(driver, "ordinary", async || Ok(())).await?;
    wait_for_line(driver, "trouble", async || Ok(())).await?;

    // Closed and opened again, which is the whole of what "it does not persist"
    // meant: the answer was the window's, so the window forgot it.
    driver
        .find_one_by(By::XPath(LOGS_CLOSE))
        .await?
        .click()
        .await?;
    driver.wait_count(LOGS_WINDOW, 0).await?;

    open_logs(driver, MARKER).await?;
    driver.wait_texts(LOGS_LEVEL, ["Debug"]).await?;

    // And the lines are still there to be shown, because the ring is the
    // server's and outlives any window reading it.
    wait_for_line(driver, "over the floor", async || Ok(())).await?;

    // Put back, which is also the last claim worth making: **turning it down
    // does not unsay what is already written.** Those lines stay in the ring and
    // stop being drawn, so every debug line goes and the two above it do not.
    choose_level(driver, LEVEL_INFO).await?;

    driver.wait_count(DEBUG_LINE, 0).await?;
    driver.wait_count(INFO_LINE, 1).await?;
    driver.wait_count(WARN_LINE, 1).await?;

    // And the note about what it costs goes with it.
    driver.wait_count(LEVEL_COST, 0).await?;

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
