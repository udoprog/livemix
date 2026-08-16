//! The tracks window, and the settings that decide what a take is placed
//! against.
//!
//! Nothing here records anything: `e2e::run` starts livemix `without_audio`, so
//! there is no graph to capture from. What can be asked of it is everything
//! about the ruler, which is drawn from settings rather than from audio.

use e2e::prelude::*;

/// The status bar's tracks button, and the grid button in the window it opens.
const TRACKS_BUTTON: &str = "[data-test='status-tracks']";
const GRID_BUTTON: &str = "[data-test='grid']";

/// The menu that button opens: one row per stop offered, and the field beside
/// them for anything else.
const GRID_STOP: &str = "[data-test='grid-stop']";
const GRID_STOP_ON: &str = "[data-test='grid-stop'].active";
const GRID_CUSTOM: &str = "[data-test='grid-custom']";

/// Replace what a field holds: End, enough backspaces to clear the longest
/// interval, then the text. The same gesture `raw_settings` uses, and for the
/// same reason — `clear()` sets the value behind the page's back, and the next
/// render puts back what the page still believes is there.
fn retype(text: &str) -> String {
    format!("\u{e010}{}{text}", "\u{e003}".repeat(12))
}

/// A grid is any interval in seconds, not only one of the stops the menu offers.
///
/// The stops are the ones worth reaching for; a run of them with no way past it
/// is a setting that only works for the material somebody happened to think of.
///
/// What is asserted is the *stops*, not the field: a number typed into a field
/// that never reaches the setting looks exactly like a field that works, and the
/// stops are lit from the stored grid. So an interval typed here lighting the
/// stop that means the same thing is the round trip through the model, and it is
/// read without the menu having to be closed to ask.
#[tokio::test]
#[tracing::instrument]
async fn a_grid_can_be_any_interval_in_seconds() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.find_one_by(TRACKS_BUTTON).await?.click().await?;

        driver.find_one_by(GRID_BUTTON).await?.click().await?;
        driver.wait_count(GRID_CUSTOM, 1).await?;

        // An interval that *is* one of the stops, typed rather than pressed.
        // The stop lighting up is the model having taken it.
        driver
            .find_one_by(GRID_CUSTOM)
            .await?
            .send_keys(&retype("2"))
            .await?;

        driver.wait_texts(GRID_STOP_ON, ["2s"]).await?;

        // And one that is not. No stop can be lit, because none of them is what
        // is in force — which is exactly the case the field exists for.
        driver
            .find_one_by(GRID_CUSTOM)
            .await?
            .send_keys(&retype("0.75"))
            .await?;

        driver.wait_count(GRID_STOP_ON, 0).await?;

        // The stops are still all there: none of this removed the quick way to
        // the usual answers.
        driver.wait_count(GRID_STOP, 7).await?;

        Ok(())
    })
    .await?;

    Ok(())
}
