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
