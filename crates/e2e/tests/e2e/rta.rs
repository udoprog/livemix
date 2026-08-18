//! The analyzer, and the one press that puts it on screen.
//!
//! **The analyzer is the one window nothing opens.** It has no row in the status
//! bar's menu: it is on screen exactly while something is being analyzed, which
//! is decided by the button on a strip. That makes the button and the window one
//! gesture, and a gesture with two halves is a gesture that can come apart —
//! which is what this is here to catch.

use e2e::prelude::*;

/// The mixer's Edit toggle and the press that makes an input port while the
/// surface is unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";

/// The strip, and the analyzer toggle on it.
const PORT_STRIP: &str = "strip[data-target-type='port']";
const PORT_ANALYZE: &str = "strip[data-target-type='port'] [data-test='analyze']";
const BUS_ANALYZE: &str = "strip[data-target-type='bus'] [data-test='analyze']";

/// The analyzer's own window, and the panel inside it.
///
/// The panel and not the plot: the suite runs livemix `without_audio`, so no
/// spectrum ever arrives and the analyzer stands at "waiting for audio" for the
/// whole of a test. That is the analyzer being *on screen*, which is the
/// question here — what it draws once frames arrive is not something a browser
/// with no soundcard can be asked.
const RTA_WINDOW: &str = "[data-window='rta']";
const RTA_PANEL: &str = "[data-window='rta'] .rta";

/// The analyzer's own close button, named through the window it is in: every
/// panel on screen has one.
const RTA_CLOSE: &str = "//*[@data-window='rta']//*[@data-test='window-close']";

/// **Pressing the analyzer on a strip opens the analyzer.**
///
/// Not two things that happen to agree: the window has no other way in — no row
/// in the status bar's menu, no press of its own — so a button that turned the
/// analysis on without bringing the panel up is a button that reads as doing
/// nothing at all. That is exactly what it did: presence is derived from
/// `rta_open`, and `present_windows` can only show a window there is a *record*
/// of, which nothing was making.
///
/// Both kinds of strip that carry the toggle, and twice over, because the record
/// exists the second time and the placement path is the half that differs.
#[tracing::instrument(skip_all)]
pub async fn the_analyzer_opens_when_a_strip_is_analyzed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // Nothing is being analyzed, so there is no analyzer.
    driver.wait_count(RTA_WINDOW, 0).await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;

    driver.wait_count(RTA_WINDOW, 1).await?;
    driver.wait_count(RTA_PANEL, 1).await?;
    assert!(driver.find_one_by(PORT_ANALYZE).await?.pressed().await?);

    // **Closing the panel is turning its sources off**, which is what makes the
    // toggle on the strip and the window one gesture rather than two states to
    // keep in step.
    driver.find_one_by_xpath(RTA_CLOSE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 0).await?;

    driver
        .wait_until("the strip's analyzer to go back off", async || {
            Ok(!driver.find_one_by(PORT_ANALYZE).await?.pressed().await?)
        })
        .await?;

    // And it comes back. The record is there now, so this is the path that
    // *finds* one rather than the path that makes it — a different half, and the
    // one a fix aimed only at first use would leave broken.
    driver.find_one_by(BUS_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;
    driver.wait_count(RTA_PANEL, 1).await?;

    Ok(())
}
