//! Every setting as it is actually stored, and editable there.
//!
//! The pages beside this one each set one thing and explain it. This one is the
//! rows themselves (the key a setting is keyed by and the payload kept against
//! it), which is what makes it the page to reach for when what livemix has
//! stored and what it is doing appear to disagree.
//!
//! Nothing here touches the machine's own settings, and not by choice: those are
//! seeded by the schema, and these tests run against a server with no database
//! at all (`without_audio`, no config path). What a session holds is written by
//! arranging the surface, so it is there either way, which is also the half
//! that changes, and the half worth asserting on.

use e2e::prelude::*;

/// The status bar's settings button, and the tab that opens this page.
const SETTINGS_BUTTON: &str = "[data-test='status-settings']";
const RAW_TAB: &str = "[data-test='settings-tab-raw']";

/// The rows: one table per scope that has anything in it, a key and an editable
/// payload each.
const RAW_TABLE: &str = "[data-test='raw-table']";
const RAW_KEY: &str = "[data-test='raw-key']";
const RAW_REMOVE: &str = "[data-test='raw-remove']";
const INVALID: &str = ".data-input.invalid";

/// The value of the row keyed `layout`, which is written the moment anything is
/// arranged: opening this very window is enough.
const LAYOUT_VALUE: &str = "//div[@class='data-row'][.//*[@data-test='raw-key'][text()='layout']]\
     //input[@data-test='raw-value']";

const LAYOUT_REMOVE: &str = "//div[@class='data-row'][.//*[@data-test='raw-key'][text()='layout']]\
     //*[@data-test='raw-remove']";

/// Storing is a press, or Enter in the field; see `Settings::raw_row`.
const LAYOUT_SAVE: &str = "//div[@class='data-row'][.//*[@data-test='raw-key'][text()='layout']]\
     //*[@data-test='raw-save']";

/// Enter, as the driver spells it.
const ENTER: &str = "\u{e007}";

/// A layout payload with something in it that livemix itself would never write,
/// so what comes back proves the write rather than the value having always been
/// that.
///
/// **Written with its keys in the order they are stored in**, which is sorted:
/// a payload goes to the server as text and comes back re-serialized, and
/// nothing promises that a JSON object keeps the order it was typed in. Spelling
/// these the canonical way is what makes the comparison about the round trip
/// rather than about how `serde_json` happens to order a map.
const NOTED: &str = "{\"note\":1,\"version\":6}";

/// The same, for the row Enter stores. A different value so the two tests cannot
/// pass on each other's leavings.
const ENTERED: &str = "{\"note\":2,\"version\":6}";

/// Replace what a field holds.
///
/// End, then enough backspaces to empty the longest payload here, then the
/// text. Every one of those is a key event, so each fires an `input` the page
/// hears, where `clear()` sets the value behind its back, and the next render
/// puts back what the page still believes is there. A field being typed in is
/// deliberately not redrawn (see `Msg::RawEdit`), which is what makes the
/// difference matter.
///
/// Nothing is committed by typing: what is stored is what is pressed, and
/// [`LAYOUT_SAVE`] is the press.
fn retype(text: &str) -> String {
    format!("\u{e010}{}{text}", "\u{e003}".repeat(40))
}

/// Open the settings window on the raw page, with the surface arranged enough
/// for the session to hold something.
async fn open_raw(driver: &e2e::TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(SETTINGS_BUTTON).await?.click().await?;
    driver.find_one_by(RAW_TAB).await?.click().await?;
    driver.wait_count(RAW_TABLE, 1).await?;
    Ok(())
}

/// The keys are the ones actually stored, spelled as they are stored: `layout`
/// for the workspace, and a `window[0x…]` for each window in it.
#[tokio::test]
#[tracing::instrument]
async fn the_raw_page_lists_the_stored_keys() -> Result<()> {
    e2e::run(async |driver, _| {
        open_raw(driver).await?;

        let keys = driver.find_all_texts(RAW_KEY).await?;

        ensure!(
            keys.iter().any(|key| key == "layout"),
            "the workspace is not listed: {keys:?}"
        );

        ensure!(
            keys.iter().any(|key| key.starts_with("window[0x")),
            "a window is stored under a key of its own, and none is listed: {keys:?}"
        );

        Ok(())
    })
    .await?;

    Ok(())
}

/// A payload typed here is written the way the pages beside this one write, so
/// it reaches the model and the server alike, and a value that is not JSON is
/// refused where there is somewhere to say so, rather than being dropped by the
/// server without a word.
#[tokio::test]
#[tracing::instrument]
async fn a_stored_payload_can_be_edited_and_saved() -> Result<()> {
    e2e::run(async |driver, _| {
        open_raw(driver).await?;

        // Nothing has been refused, so nothing is marked.
        driver.wait_count(INVALID, 0).await?;

        // Half-typed JSON is refused where there is somewhere to say so, rather
        // than being dropped by the server without a word. The draft stays: it
        // is what somebody is in the middle of typing.
        let field = driver.find_one_by_xpath(LAYOUT_VALUE).await?;
        field.send_keys(&retype("{\"version\"")).await?;
        driver.wait_count(INVALID, 1).await?;

        // Something other than what is stored, so that what comes back proves
        // the write rather than the value having always been that. Typing does
        // not store it; the press does.
        let field = driver.find_one_by_xpath(LAYOUT_VALUE).await?;
        field.send_keys(&retype(NOTED)).await?;
        driver.wait_count(INVALID, 0).await?;
        driver.find_one_by_xpath(LAYOUT_SAVE).await?.click().await?;

        // And it survives the page being thrown away, which is the only way to
        // ask what the *server* holds rather than what this browser drew.
        //
        // Nothing is pressed on the way back. The window was open on this page
        // when the reload happened, so it comes back open on it, and pressing
        // to get here would arrange the workspace, which writes the very row
        // being checked. That is not the page misbehaving: `layout` is the
        // window manager's, and a value typed into it stands until the manager
        // next has something to say about the workspace.
        driver.reload().await?;
        driver.wait_page("page-mix").await?;
        driver.wait_count(RAW_TABLE, 1).await?;

        driver
            .wait_until("the stored payload to be what was saved", async || {
                let field = driver.find_one_by_xpath(LAYOUT_VALUE).await?;
                Ok(field.value().await? == NOTED)
            })
            .await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// Enter in the field stores it, which is what submitting a one-line field is.
/// The same write the button makes, so it is asked of the server the same way:
/// by throwing the page away and reading back what comes.
#[tokio::test]
#[tracing::instrument]
async fn enter_stores_the_payload_being_edited() -> Result<()> {
    e2e::run(async |driver, _| {
        open_raw(driver).await?;

        let field = driver.find_one_by_xpath(LAYOUT_VALUE).await?;
        field
            .send_keys(&format!("{}{ENTER}", retype(ENTERED)))
            .await?;

        driver.reload().await?;
        driver.wait_page("page-mix").await?;
        driver.wait_count(RAW_TABLE, 1).await?;

        driver
            .wait_until("the stored payload to be what Enter stored", async || {
                let field = driver.find_one_by_xpath(LAYOUT_VALUE).await?;
                Ok(field.value().await? == ENTERED)
            })
            .await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// A setting can be forgotten outright, which is what a key nothing can reach
/// any more needs, and it is gone from the browser that asked, not only from
/// everybody else's. That is the local-update rule: a change this client made is
/// never reported back to it.
#[tokio::test]
#[tracing::instrument]
async fn a_stored_setting_can_be_forgotten() -> Result<()> {
    e2e::run(async |driver, _| {
        open_raw(driver).await?;

        let before = driver.find_all_texts(RAW_KEY).await?;

        ensure!(
            before.iter().any(|key| key == "layout"),
            "nothing to forget: {before:?}"
        );

        driver
            .find_one_by_xpath(LAYOUT_REMOVE)
            .await?
            .click()
            .await?;

        driver
            .wait_until("the row to go from the table that removed it", async || {
                let keys = driver.find_all_texts(RAW_KEY).await?;
                Ok(!keys.iter().any(|key| key == "layout"))
            })
            .await?;

        // The row went, not the table: the windows are still listed.
        ensure!(
            !driver.find_all(By::Css(RAW_REMOVE)).await?.is_empty(),
            "the table went with the row"
        );

        Ok(())
    })
    .await?;

    Ok(())
}
