//! Every setting of one thing exactly as it is stored, and editable there.
//!
//! Every other window shows livemix as it is *using* something. This one shows
//! the row it wrote down, which is what makes it the window to reach for when
//! the two appear to disagree — and it is aimed, so the thing can be the
//! machine, the session, or one strip on the desk.
//!
//! What a session holds is written by arranging the surface, so it is there
//! whatever the server was started with, which is also the half that changes and
//! the half worth asserting on. A strip's row needs a strip, so those tests ask
//! for the default desk.

use e2e::prelude::*;

/// The session picker, the button in it that opens one session's window, and the
/// button in that window's titlebar that shows what the session has stored.
const SESSION_SELECT: &str = "[data-test='session-select']";
const SESSION_CONFIGURE: &str = "[data-test='session-configure']";
const SHOW_RAW: &str = "[data-test='show-raw']";

/// The rows: a key and an editable payload each.
const RAW_TABLE: &str = "[data-test='raw-table']";
const RAW_KEY: &str = "[data-test='raw-key']";
const RAW_REMOVE: &str = "[data-test='raw-remove']";
const INVALID: &str = ".entity-input.invalid";

/// The value of the row keyed `layout`, which is written the moment anything is
/// arranged: opening this very window is enough.
const LAYOUT_VALUE: &str = "//div[@class='entity-row'][.//*[@data-test='raw-key'][text()='layout']]\
     //input[@data-test='raw-value']";

const LAYOUT_REMOVE: &str = "//div[@class='entity-row'][.//*[@data-test='raw-key'][text()='layout']]\
     //*[@data-test='raw-remove']";

/// Storing is a press, or Enter in the field; see `Raw::row`.
const LAYOUT_SAVE: &str = "//div[@class='entity-row'][.//*[@data-test='raw-key'][text()='layout']]\
     //*[@data-test='raw-save']";

/// The same three, for a strip's own `gain`. A number rather than a document,
/// which is what most of a keyed row is.
const GAIN_VALUE: &str = "//div[@class='entity-row'][.//*[@data-test='raw-key'][text()='gain']]\
     //input[@data-test='raw-value']";

const GAIN_SAVE: &str = "//div[@class='entity-row'][.//*[@data-test='raw-key'][text()='gain']]\
     //*[@data-test='raw-save']";

/// The menu button of one strip on the desk, and the row of it that opens what
/// that strip has stored.
const STRIP_MENU: &str = "strip [data-test='strip-menu']";
const STRIP_RAW: &str = "raw";

/// Enter, as the driver spells it.
const ENTER: &str = "\u{e007}";

/// A layout payload with something in it that livemix itself would never write,
/// so what comes back proves the write rather than the value having always been
/// that.
///
/// **Written with its keys in the order they are stored in**, which is sorted: a
/// payload goes to the server as a value and comes back re-encoded, and nothing
/// promises that a JSON object keeps the order it was typed in.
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
/// deliberately not redrawn (see `Msg::Edit`), which is what makes the
/// difference matter.
///
/// Nothing is committed by typing: what is stored is what is pressed, and
/// [`LAYOUT_SAVE`] is the press.
fn retype(text: &str) -> String {
    format!("\u{e010}{}{text}", "\u{e003}".repeat(40))
}

/// Open the window on what this session has stored, which is reached from the
/// session's own window: a client reads and writes the settings of the session
/// it has joined and of no other, so that is the one window that can offer it.
async fn open_raw(driver: &e2e::TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.find_one_by(SESSION_CONFIGURE).await?.click().await?;
    driver.find_one_by(SHOW_RAW).await?.click().await?;
    driver.wait_count(RAW_TABLE, 1).await?;
    Ok(())
}

/// The keys are the ones actually stored, spelled as they are stored: `layout`
/// for the workspace, and a `window[0x…]` for each window in it.
#[tracing::instrument(skip_all)]
pub async fn the_raw_page_lists_the_stored_keys(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_raw(driver).await?;

    driver
        .wait_until("the session's own rows to be listed", async || {
            let keys = driver.find_all_texts(RAW_KEY).await?;

            Ok(keys.iter().any(|key| key == "layout")
                && keys.iter().any(|key| key.starts_with("window[0x")))
        })
        .await?;

    Ok(())
}

/// A payload typed here is written the way the control that owns the setting
/// writes it, so it reaches the model and the server alike, and a value that is
/// not JSON is refused where there is somewhere to say so, rather than being
/// dropped by the server without a word.
#[tracing::instrument(skip_all)]
pub async fn a_stored_payload_can_be_edited_and_saved(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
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
    // Nothing is pressed on the way back. The window was open on this row when
    // the reload happened, so it comes back open on it, and pressing to get here
    // would arrange the workspace, which writes the very row being checked. That
    // is not the window misbehaving: `layout` is the window manager's, and a
    // value typed into it stands until the manager next has something to say
    // about the workspace.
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
}

/// Enter in the field stores it, which is what submitting a one-line field is.
/// The same write the button makes, so it is asked of the server the same way:
/// by throwing the page away and reading back what comes.
#[tracing::instrument(skip_all)]
pub async fn enter_stores_the_payload_being_edited(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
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
}

/// An application setting can be forgotten outright, which is what a key nothing
/// can reach any more needs.
///
/// **Only the two application scopes offer it.** Everywhere else off is a
/// written `0` and a missing key is the default, so forgetting a row is not an
/// edit that means anything; the next flush writes it back.
#[tracing::instrument(skip_all)]
pub async fn a_stored_setting_can_be_forgotten(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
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
}

/// A strip's own row is reached from the strip, which is where somebody looking
/// at a fader that disagrees with what livemix is doing already is.
///
/// And what is typed into it goes through the *control's* own request rather
/// than through a second door: a gain carries the exclusive-solo rule and the
/// lock-free mirror the audio thread reads, so what proves the write is that the
/// server answers with it afterwards.
#[tracing::instrument(skip_all)]
pub async fn a_strips_stored_settings_are_reached_from_its_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.strip_menu(STRIP_MENU, 0, STRIP_RAW).await?;
    driver.wait_count(RAW_TABLE, 1).await?;

    // A strip stores everything about itself keyed, so its own row is what is
    // listed: the name it is called and the fader it is left at, among the rest.
    driver
        .wait_until("the strip's own keys to be listed", async || {
            let keys = driver.find_all_texts(RAW_KEY).await?;
            Ok(keys.iter().any(|key| key == "gain") && keys.iter().any(|key| key == "name"))
        })
        .await?;

    let field = driver.find_one_by_xpath(GAIN_VALUE).await?;
    field.send_keys(&retype("0.25")).await?;
    driver.wait_count(INVALID, 0).await?;
    driver.find_one_by_xpath(GAIN_SAVE).await?.click().await?;

    // Read back from the server rather than from what this browser drew: the
    // window asks again after every save, so the row is showing the answer.
    driver
        .wait_until("the fader to read back as what was stored", async || {
            let field = driver.find_one_by_xpath(GAIN_VALUE).await?;
            Ok(field.value().await? == "0.25")
        })
        .await?;

    Ok(())
}
