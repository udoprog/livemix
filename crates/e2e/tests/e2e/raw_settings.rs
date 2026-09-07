//! Every setting of one thing exactly as it is stored, and editable there.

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
const NOTED: &str = "{\"note\":1,\"version\":6}";

/// The same, for the row Enter stores. A different value so the two tests cannot
/// pass on each other's leavings.
const ENTERED: &str = "{\"note\":2,\"version\":6}";

/// Replace what a field holds.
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

    driver.snapshot("raw-page").await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn long_raw_keys_leave_room_to_read_and_edit_values(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NAME: &str = "//div[@class='entity-row'][.//*[@data-test='raw-key'][text()='name']]//input[@data-test='raw-value']";
    const EXPAND_LAYOUT: &str = "//div[@class='entity-row'][.//*[@data-test='raw-key'][text()='layout']]//*[@data-test='raw-expand']";
    driver.set_window_size(1600, 1000).await?;
    open_raw(driver).await?;
    driver
        .wait_until("a long window key to be listed", async || {
            Ok(driver
                .find_all_texts(RAW_KEY)
                .await?
                .iter()
                .any(|key| key.starts_with("window[") && key.len() >= 24))
        })
        .await?;
    let table = driver.find_one_by(RAW_TABLE).await?;
    let narrow = table.rect().await?;
    ensure!(
        narrow.width >= 280.0 && narrow.width <= 320.0,
        "exercise the 320px dock, got {narrow:?}"
    );
    raw_columns_fit(driver).await?;

    let key = driver
        .find_one_by_xpath(
            "(//*[@data-test='raw-key'][starts-with(text(),'window[')][string-length(text()) >= 24])[1]",
        )
        .await?;
    let key_box = key.rect().await?;
    let simple_key = driver
        .find_one_by_xpath("//*[@data-test='raw-key'][text()='name']")
        .await?
        .rect()
        .await?;
    ensure!(
        key_box.height > simple_key.height + 1.0,
        "long keys wrap instead of starving values"
    );
    ensure!(key.prop("scrollWidth").await?.parse::<f64>()? <= key_box.width + 1.0);
    ensure!(key_box.width <= narrow.width * 0.35 + 1.0);

    let name = driver.find_one_by_xpath(NAME).await?;
    let original = name.value().await?;
    let draft = format!("\"{}\"", "long-payload-".repeat(12));
    name.send_keys(&retype(&draft)).await?;
    ensure!(name.value().await? == draft);
    raw_columns_fit(driver).await?;
    name.send_keys("\u{e00c}").await?;
    driver
        .wait_until("Escape to restore the raw value", async || {
            Ok(name.value().await? == original)
        })
        .await?;

    driver
        .find_one_by_xpath(EXPAND_LAYOUT)
        .await?
        .click()
        .await?;
    driver
        .wait_count("textarea[data-test='raw-value']", 1)
        .await?;
    raw_columns_fit(driver).await?;
    ensure!(
        driver
            .find_one_by("textarea[data-test='raw-value']")
            .await?
            .rect()
            .await?
            .height
            > 40.0
    );
    driver
        .find_one_by_xpath(EXPAND_LAYOUT)
        .await?
        .click()
        .await?;

    driver
        .find_one_by_xpath(
            "//*[@data-window][.//*[@data-test='raw-table']]//*[@data-test='window-maximize']",
        )
        .await?
        .click()
        .await?;

    // Maximizing moves the window from the floating fragment to the maximized
    // one (`crates/web/src/ui/window/mod.rs`'s `view`), which are separate
    // sibling lists rather than one reordered list - the whole window
    // subtree is torn down and rebuilt, so every handle taken before this
    // point (the table, the long key) is stale and must be re-queried.
    driver
        .wait_until("the raw table to use the wider window", async || {
            Ok(driver.find_one_by(RAW_TABLE).await?.rect().await?.width > 800.0)
        })
        .await?;
    raw_columns_fit(driver).await?;
    let table = driver.find_one_by(RAW_TABLE).await?;
    let key = driver
        .find_one_by_xpath(
            "(//*[@data-test='raw-key'][starts-with(text(),'window[')][string-length(text()) >= 24])[1]",
        )
        .await?;
    let wide_key = key.rect().await?;
    let simple_key = driver
        .find_one_by_xpath("//*[@data-test='raw-key'][text()='name']")
        .await?
        .rect()
        .await?;
    ensure!(
        (wide_key.height - simple_key.height).abs() < 1.0,
        "normal keys retain one line when there is room"
    );
    ensure!(
        wide_key.width < table.rect().await?.width * 0.35,
        "the key column retains intrinsic width on a wide table"
    );
    Ok(())
}

async fn raw_columns_fit(driver: &TestDriver) -> Result<()> {
    let table = driver.find_one_by(RAW_TABLE).await?;
    let bounds = table.rect().await?;
    ensure!(
        table.prop("scrollWidth").await?.parse::<f64>()?
            <= table.prop("clientWidth").await?.parse::<f64>()? + 1.0,
        "raw rows must not cause horizontal overflow"
    );
    let values = driver
        .find_all(By::Css("[data-test='raw-table'] [data-test='raw-value']"))
        .await?;
    ensure!(values.len() >= 5);
    for value in values {
        let rect = value.rect().await?;
        ensure!(
            rect.width >= bounds.width * 0.35,
            "the raw value needs useful width: {rect:?} in {bounds:?}"
        );
    }
    for element in driver
        .find_all(By::Css(
            "[data-test='raw-table'] .entity-input, [data-test='raw-table'] .entity-action",
        ))
        .await?
    {
        let rect = element.rect().await?;
        ensure!(rect.width > 0.0 && rect.height > 0.0);
        ensure!(
            rect.x >= bounds.x - 1.0 && rect.x + rect.width <= bounds.x + bounds.width + 1.0,
            "raw fields and actions remain inside the table"
        );
    }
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

    driver.wait_count(INVALID, 0).await?;

    let field = driver.find_one_by_xpath(LAYOUT_VALUE).await?;
    field.send_keys(&retype("{\"version\"")).await?;
    driver.wait_count(INVALID, 1).await?;

    let field = driver.find_one_by_xpath(LAYOUT_VALUE).await?;
    field.send_keys(&retype(NOTED)).await?;
    driver.wait_count(INVALID, 0).await?;
    driver.find_one_by_xpath(LAYOUT_SAVE).await?.click().await?;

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

    ensure!(
        !driver.find_all(By::Css(RAW_REMOVE)).await?.is_empty(),
        "the table went with the row"
    );

    Ok(())
}

/// A strip's own row is reached from the strip, which is where somebody looking
/// at a fader that disagrees with what livemix is doing already is.
#[tracing::instrument(skip_all)]
pub async fn a_strips_stored_settings_are_reached_from_its_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.strip_menu(STRIP_MENU, 0, STRIP_RAW).await?;
    driver.wait_count(RAW_TABLE, 1).await?;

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

    driver
        .wait_until("the fader to read back as what was stored", async || {
            let field = driver.find_one_by_xpath(GAIN_VALUE).await?;
            Ok(field.value().await? == "0.25")
        })
        .await?;

    Ok(())
}

/// Every strip's own MIDI flag, keyed the way both a port and a bus keep it.
const MIDI_KEY: &str = "midi-enabled";

/// A port strip's menu and a bus strip's, on the desk this test is given.
const PORT_STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const BUS_STRIP_MENU: &str = "strip[data-target-type='bus'] [data-test='strip-menu']";

/// The MIDI band a strip draws, which is one of the two things the flag decides.
const PORT_MIDI_METER: &str = "strip[data-target-type='port'] .meter.midi";
const BUS_MIDI_METER: &str = "strip[data-target-type='bus'] .meter.midi";

/// What a raw window's `data-window` starts with, per thing it is about. Two
/// strips are visited here and each has a window of its own.
const PORT_WINDOW: &str = "raw:port:";
const BUS_WINDOW: &str = "raw:bus:";

/// One part of the `midi-enabled` row inside the raw window aimed at `window`.
fn midi_row(window: &str, part: &str) -> String {
    format!(
        "//*[@data-window[starts-with(., '{window}')]]\
         //div[@class='entity-row'][.//*[@data-test='raw-key'][text()='{MIDI_KEY}']]\
         //*[@data-test='{part}']"
    )
}

/// Open one strip's stored row from its own menu.
async fn open_strip_raw(driver: &TestDriver, menu: &str, window: &str) -> Result<()> {
    driver.strip_menu(menu, 0, STRIP_RAW).await?;
    driver
        .wait_count(By::XPath(&midi_row(window, "raw-value")), 1)
        .await
}

/// Shut the raw window aimed at `window`, so the next strip's menu is not
/// standing under one.
async fn close_raw(driver: &TestDriver, window: &str) -> Result<()> {
    let close = format!("[data-window^='{window}'] [data-test='window-close']");
    driver.find_one_by(&close).await?.click().await?;
    driver.wait_count(&close, 0).await
}

/// Put `payload` in one strip's MIDI flag and store it, leaving the window shut.
async fn store_midi_flag(
    driver: &TestDriver,
    menu: &str,
    window: &str,
    payload: &str,
) -> Result<()> {
    open_strip_raw(driver, menu, window).await?;

    let field = driver
        .find_one_by_xpath(&midi_row(window, "raw-value"))
        .await?;

    ensure!(
        field.value().await? == "0",
        "the flag starts off, so what reads back proves the write"
    );

    field.send_keys(&retype(payload)).await?;
    driver.wait_count(INVALID, 0).await?;

    driver
        .find_one_by_xpath(&midi_row(window, "raw-save"))
        .await?
        .click()
        .await?;

    close_raw(driver, window).await
}

/// What one strip's MIDI flag reads as, asked for again from the server.
async fn read_midi_flag(driver: &TestDriver, menu: &str, window: &str) -> Result<String> {
    open_strip_raw(driver, menu, window).await?;

    let value = midi_row(window, "raw-value");
    let mut reading = String::new();

    driver
        .wait_until("the stored MIDI flag to be listed", async || {
            reading = driver.find_one_by_xpath(&value).await?.value().await?;
            Ok(!reading.is_empty())
        })
        .await?;

    close_raw(driver, window).await?;
    Ok(reading)
}

/// **A strip's MIDI flag is written from its stored row, on a bus exactly as on
/// a port.** Both keep it under the same key, so a window offering the row on
/// one and refusing it on the other offers half a setting.
///
/// The flag is one half of what a channel is configured to carry — the layout is
/// the other — so this is not a row that only reads back: `Carries::configured`
/// takes the pair, and the strip draws a MIDI band it was not drawing before.
/// That band is what somebody writing the row is actually after, so it is
/// asserted here rather than assumed.
///
/// What was stored is then read back from the server rather than from the page
/// that wrote it, by throwing the page away and asking again.
#[tracing::instrument(skip_all)]
pub async fn the_midi_flag_is_stored_from_a_port_row_and_from_a_bus_row(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_count(PORT_MIDI_METER, 0).await?;
    driver.wait_count(BUS_MIDI_METER, 0).await?;

    store_midi_flag(driver, PORT_STRIP_MENU, PORT_WINDOW, "1").await?;
    driver.wait_count(PORT_MIDI_METER, 1).await?;

    store_midi_flag(driver, BUS_STRIP_MENU, BUS_WINDOW, "1").await?;
    driver.wait_count(BUS_MIDI_METER, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver.wait_count(PORT_MIDI_METER, 1).await?;
    driver.wait_count(BUS_MIDI_METER, 1).await?;

    ensure!(read_midi_flag(driver, PORT_STRIP_MENU, PORT_WINDOW).await? == "1");
    ensure!(read_midi_flag(driver, BUS_STRIP_MENU, BUS_WINDOW).await? == "1");

    Ok(())
}
