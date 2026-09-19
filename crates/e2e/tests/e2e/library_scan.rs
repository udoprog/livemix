//! The Library finding recordings in the takes folder that it has no record of.

use e2e::prelude::*;

const LIBRARY_ENTRY: &str = "toolbar-library";
const LIBRARY_WINDOW: &str = "[data-window='library']";
const LIBRARY_ROW: &str = "[data-test='library-row']";
const SCAN: &str = "[data-test='library-scan']";
const SCAN_RUNNING: &str = "[data-test='library-scan'][aria-busy='true']";

/// **A file dropped into the takes folder by hand is found on Refresh**, and
/// the look is seen going while it runs: the read of the file is held, so the
/// count stands at none of one until it is let through, and then the file is
/// a row of the Library and the activity area says what was found.
#[tracing::instrument(skip_all)]
pub async fn a_recording_dropped_into_the_takes_folder_is_found_on_refresh(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count("[data-test='library-none']", 1).await?;
    driver.wait_count(SCAN, 0).await?;

    let path = session.put_take("dropped in.wav", 44_100, 4_410)?;
    let gate = session.storage().hold_reads(&path, 0);

    driver.open_library_file_menu().await?;
    driver.press_nth("[data-test='library-refresh']", 0).await?;

    driver.open_library_activity().await?;
    driver.wait_count(SCAN_RUNNING, 1).await?;
    driver
        .wait_until(format_args!("the look to count the file"), async || {
            let text = driver.find_one_by(SCAN).await?.text().await?;
            Ok(text.contains("0 of 1"))
        })
        .await?;
    driver.wait_count(LIBRARY_ROW, 0).await?;

    gate.allow_through(u64::MAX);
    drop(gate);

    driver.wait_count(SCAN_RUNNING, 0).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;

    let said = driver.find_one_by(SCAN).await?.text().await?;
    ensure!(
        said.contains("Found one recording"),
        "the activity area does not say what the look found: {said:?}"
    );

    let row = driver.find_one_by(LIBRARY_ROW).await?.text().await?;
    ensure!(
        row.contains("dropped in"),
        "the row is not named for the file it was found as: {row:?}"
    );

    driver
        .press_nth("[data-test='library-activity-dismiss']", 0)
        .await?;
    driver.wait_count(SCAN, 0).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;

    Ok(())
}
