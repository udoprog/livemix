//! Looking at the library window next to its siblings.

use e2e::prelude::*;

const LIBRARY_ENTRY: &str = "toolbar-library";
const LIBRARY_WINDOW: &str = "[data-window='library']";
const LIBRARY_FLOAT: &str = "[data-window='library'] [data-test='window-float']";

const MIDI_ENTRY: &str = "toolbar-midi";
const MIDI_WINDOW: &str = "[data-window='midi']";

/// Not an assertion -- a way to look. Opens the library docked, next to the
/// MIDI mappings window it is meant to read like, then floats it. See
/// `E2E_SHOTS`.
#[tracing::instrument(skip_all)]
pub async fn the_library_reads_like_its_siblings(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.snapshot("midi-mappings-docked").await?;

    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.snapshot("library-docked").await?;

    driver.press_nth(LIBRARY_FLOAT, 0).await?;
    driver.wait_count(".window-floating", 1).await?;
    driver.snapshot("library-floating").await?;

    Ok(())
}

/// **A checked file leaves a visible, localized history entry on its own row.**
#[tracing::instrument(skip_all)]
pub async fn a_library_recording_shows_check_history(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    let wav = session.write_wav("history.wav", 44_100, 32)?;
    driver
        .find_one_by("[data-test='library-import']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='library-import-file']")
        .await?
        .send_keys(&wav.display().to_string())
        .await?;
    driver.wait_count("[data-test='library-row']", 1).await?;

    let row = driver.find_nth("[data-test='library-row']", 0).await?;
    row.find_one_by("[data-test='library-check']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='library-history']", 1)
        .await?;
    driver
        .find_one_by("[data-test='library-history'] summary")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='library-history'][open]", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history-entry']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history-action']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history-outcome']", 1)
        .await?;
    let action = driver
        .find_one_by("[data-test='library-history-action']")
        .await?
        .text()
        .await?;
    let outcome = driver
        .find_one_by("[data-test='library-history-outcome']")
        .await?
        .text()
        .await?;
    assert_eq!(action, "Checked");
    assert_eq!(outcome, "Succeeded");
    let detail = driver
        .find_one_by("[data-test='library-history-detail']")
        .await?
        .text()
        .await?;
    assert_eq!(
        detail,
        "The waveform preview for this recording is missing or incomplete."
    );
    Ok(())
}
