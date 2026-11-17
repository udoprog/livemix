//! Every setting of one thing exactly as it is stored, and editable there.

use e2e::prelude::*;

/// The session picker, the button in it that opens one session's window, and the
/// button on that window's own related toolbar that shows what the session has
/// stored.
const SESSION_SELECT: &str = "[data-test='session-select']";
const SESSION_CONFIGURE: &str = "[data-test='session-configure']";
const SHOW_RAW: &str = "[data-test='session-related-raw']";

/// The rows: a key and an editable payload each.
const RAW_TABLE: &str = "[data-test='raw-table']";
const RAW_KEY: &str = "[data-test='raw-key']";
const RAW_REMOVE: &str = "[data-test='raw-remove']";
const RAW_REMOVE_CONFIRM: &str = "[data-test='raw-remove-confirm']";
const INVALID: &str = ".livemix-raw-field.livemix-invalid";

/// The value of the row keyed `layout`, which is written the moment anything is
/// arranged: opening this very window is enough.
const LAYOUT_VALUE: &str = "//div[@data-test='raw-row'][.//*[@data-test='raw-key'][text()='layout']]\
     //input[@data-test='raw-value']";

const LAYOUT_REMOVE: &str = "//div[@data-test='raw-row'][.//*[@data-test='raw-key'][text()='layout']]\
     //*[@data-test='raw-remove']";

/// Storing is a press, or Enter in the field; see `Raw::row`.
const LAYOUT_SAVE: &str = "//div[@data-test='raw-row'][.//*[@data-test='raw-key'][text()='layout']]\
     //*[@data-test='raw-save']";

/// The same three, for a strip's own `gain`. A number rather than a document,
/// which is what most of a keyed row is.
const GAIN_VALUE: &str = "//div[@data-test='raw-row'][.//*[@data-test='raw-key'][text()='gain']]\
     //input[@data-test='raw-value']";

const GAIN_SAVE: &str = "//div[@data-test='raw-row'][.//*[@data-test='raw-key'][text()='gain']]\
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

#[tracing::instrument(skip_all)]
pub async fn a_plugins_structural_rows_offer_save_and_survive_reload(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const WINDOW: &str = "raw:plugin:";
    const SLOT: &str = "[data-test='plugin-slot'][data-kind='builtin:eq']";
    driver.wait_page("page-mix").await?;
    driver
        .press_nth("strip[data-target-type='port'] [data-test='plugins']", 0)
        .await?;
    driver
        .press_nth(
            ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']",
            0,
        )
        .await?;
    driver
        .find_one_by("[data-test='plugin-pick'][data-kind='builtin:eq']")
        .await?
        .click()
        .await?;
    driver.wait_count(SLOT, 1).await?;
    driver.find_one_by(SLOT).await?.click().await?;
    driver.wait_count("[data-test='plugin-editor']", 1).await?;
    driver
        .find_one_by("[data-test='plugin-name']")
        .await?
        .send_keys(&format!("Raw EQ{ENTER}"))
        .await?;
    driver
        .wait_until("the effect to take its name", async || {
            Ok(driver
                .find_one_by("[data-test='plugin-slot'] .livemix-chain-name")
                .await?
                .text()
                .await?
                == "Raw EQ")
        })
        .await?;
    driver
        .find_one_by_xpath(
            "//*[@data-window][.//*[@data-test='plugin-editor']]//*[@data-test='plugin-related-raw']",
        )
        .await?
        .click()
        .await?;
    driver
        .wait_count(By::XPath(&raw_row(WINDOW, "name", "raw-key")), 1)
        .await?;

    for field in api::ConfigField::PLUGIN_ROW {
        let key = field.key().to_string();
        as_text(driver, WINDOW, &key).await?;
        let value = driver
            .find_one_by_xpath(&raw_row(WINDOW, &key, "raw-value"))
            .await?;
        ensure!(
            value.attr("readonly").await?.is_empty(),
            "{key} is readonly"
        );
        driver
            .wait_count(By::XPath(&raw_row(WINDOW, &key, "raw-save")), 1)
            .await?;
    }

    let mut written = vec![
        ("name", "\"Raw EQ\"".to_owned()),
        ("plugin-width", "1".to_owned()),
        ("insertion", "3".to_owned()),
        ("enabled", "false".to_owned()),
        ("chain-in", "0".to_owned()),
        ("chain-out", "0".to_owned()),
    ];
    for key in ["chain-in-channels", "chain-out-channels"] {
        let bits: i64 = driver
            .find_one_by_xpath(&raw_row(WINDOW, key, "raw-value"))
            .await?
            .value()
            .await?
            .parse()?;
        written.push((
            key,
            ((bits & !0xffff) | i64::from(api::ChannelMap::NONE.to_bits())).to_string(),
        ));
    }
    for (key, payload) in &written {
        driver
            .find_one_by_xpath(&raw_row(WINDOW, key, "raw-value"))
            .await?
            .send_keys(&rewrite(payload))
            .await?;
        driver
            .find_one_by_xpath(&raw_row(WINDOW, key, "raw-save"))
            .await?
            .click()
            .await?;
        driver
            .wait_until(format!("{key} to finish saving"), async || {
                Ok(!driver
                    .find_one_by_xpath(&raw_row(WINDOW, key, "raw-save"))
                    .await?
                    .enabled()
                    .await?)
            })
            .await?;
    }
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver
        .wait_count(By::XPath(&raw_row(WINDOW, "name", "raw-key")), 1)
        .await?;
    for (key, payload) in written {
        as_text(driver, WINDOW, key).await?;
        driver
            .wait_until(format!("stored {key} to survive reload"), async || {
                Ok(driver
                    .find_one_by_xpath(&raw_row(WINDOW, key, "raw-value"))
                    .await?
                    .value()
                    .await?
                    == payload)
            })
            .await?;
    }
    driver
        .wait_count(
            "[data-test='plugin-slot'].livemix-post-fader.livemix-bypassed",
            1,
        )
        .await?;
    ensure!(
        driver
            .find_one_by("[data-test='plugin-slot'] .livemix-chain-name")
            .await?
            .text()
            .await?
            == "Raw EQ"
    );
    Ok(())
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
    const NAME: &str = "//div[@data-test='raw-row'][.//*[@data-test='raw-key'][text()='name']]//input[@data-test='raw-value']";
    const EXPAND_LAYOUT: &str = "//div[@data-test='raw-row'][.//*[@data-test='raw-key'][text()='layout']]//*[@data-test='raw-expand']";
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
    as_text(driver, RAW_WINDOW, "name").await?;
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
    as_text(driver, RAW_WINDOW, "name").await?;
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
            "[data-test='raw-table'] .livemix-raw-field, [data-test='raw-table'] .livemix-raw-press",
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
        .find_one_by(RAW_REMOVE_CONFIRM)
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

    as_text(driver, RAW_WINDOW, "gain").await?;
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

/// The coloured band of the first port strip and of the second. What is read
/// off each is the `style` attribute, where `--port-color` is written.
const FIRST_BAND: &str = "(//strip[@data-target-type='port']//channel)[1]";
const SECOND_BAND: &str = "(//strip[@data-target-type='port']//channel)[2]";

/// Whether the band at `band` is drawn in a colour of its own.
async fn coloured(driver: &TestDriver, band: &str) -> Result<bool> {
    let style = driver.find_one_by_xpath(band).await?.attr("style").await?;
    Ok(style.contains("--port-color"))
}

/// **A strip's colour is deleted from its stored rows, after asking.** The
/// question can be turned down and nothing goes; once it is answered the row
/// goes, the strip is drawn without a colour of its own, and a reload finds it
/// still without one.
#[tracing::instrument(skip_all)]
pub async fn a_strips_colour_is_deleted_from_its_stored_rows_after_asking(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const COLOR: &str = "color";

    driver.wait_page("page-mix").await?;
    open_strip_row(driver, PORT_STRIP_MENU, 0, PORT_WINDOW, COLOR).await?;
    ensure!(
        coloured(driver, FIRST_BAND).await?,
        "the strip starts coloured"
    );

    let remove = raw_row(PORT_WINDOW, COLOR, "raw-remove");

    driver.find_one_by_xpath(&remove).await?.click().await?;
    driver.wait_count(RAW_REMOVE_CONFIRM, 1).await?;
    driver.snapshot("raw-remove-confirm").await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(RAW_REMOVE_CONFIRM, 0).await?;

    driver
        .wait_count(By::XPath(&raw_row(PORT_WINDOW, COLOR, "raw-value")), 1)
        .await?;
    ensure!(
        coloured(driver, FIRST_BAND).await?,
        "turning the question down took the colour anyway"
    );

    driver.find_one_by_xpath(&remove).await?.click().await?;
    driver
        .find_one_by(RAW_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver
        .wait_count(By::XPath(&raw_row(PORT_WINDOW, COLOR, "raw-value")), 0)
        .await?;
    driver
        .wait_until("the strip to lose its colour", async || {
            Ok(!coloured(driver, FIRST_BAND).await?)
        })
        .await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver
        .wait_until("the desk's colours to arrive again", async || {
            Ok(coloured(driver, SECOND_BAND).await?)
        })
        .await?;
    ensure!(
        !coloured(driver, FIRST_BAND).await?,
        "the colour came back after a reload"
    );

    Ok(())
}

/// Every strip's own MIDI flag, keyed the way both a port and a bus keep it.
const MIDI_KEY: &str = "midi-enabled";

/// A port strip's menu and a bus strip's, on the desk this test is given.
const PORT_STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const BUS_STRIP_MENU: &str = "strip[data-target-type='bus'] [data-test='strip-menu']";

/// The MIDI band a strip draws, which is one of the two things the flag decides.
const PORT_MIDI_METER: &str = "strip[data-target-type='port'] .livemix-meter.livemix-midi";
const BUS_MIDI_METER: &str = "strip[data-target-type='bus'] .livemix-meter.livemix-midi";

/// What a raw window's `data-window` starts with, per thing it is about. Two
/// strips are visited here and each has a window of its own.
const PORT_WINDOW: &str = "raw:port:";
const BUS_WINDOW: &str = "raw:bus:";

/// One part of the row keyed `key` inside the raw window aimed at `window`.
fn raw_row(window: &str, key: &str, part: &str) -> String {
    format!(
        "//*[@data-window[starts-with(., '{window}')]]\
         //div[@data-test='raw-row'][.//*[@data-test='raw-key'][text()='{key}']]\
         //*[@data-test='{part}']"
    )
}

/// What every raw window's `data-window` starts with.
const RAW_WINDOW: &str = "raw:";

/// Show the row keyed `key` in the raw window aimed at `window` as raw JSON,
/// where it is drawn with a typed control.
async fn as_text(driver: &TestDriver, window: &str, key: &str) -> Result<()> {
    let mode = raw_row(window, key, "raw-mode");

    for press in driver.find_all(By::XPath(&mode)).await? {
        if press.attr("aria-pressed").await? != "true" {
            press.click().await?;
        }
    }

    driver
        .wait_count(By::XPath(&raw_row(window, key, "raw-value")), 1)
        .await
}

/// The same for the row every strip keeps its MIDI flag in.
fn midi_row(window: &str, part: &str) -> String {
    raw_row(window, MIDI_KEY, part)
}

/// Open one strip's stored rows from its own menu, waiting for the row keyed
/// `key` to be listed in the window they open in.
async fn open_strip_row(
    driver: &TestDriver,
    menu: &str,
    index: usize,
    window: &str,
    key: &str,
) -> Result<()> {
    driver.strip_menu(menu, index, STRIP_RAW).await?;
    driver
        .wait_count(By::XPath(&raw_row(window, key, "raw-key")), 1)
        .await?;
    as_text(driver, window, key).await
}

/// Open the first strip's stored rows, which is where the MIDI flag is read.
async fn open_strip_raw(driver: &TestDriver, menu: &str, window: &str) -> Result<()> {
    open_strip_row(driver, menu, 0, window, MIDI_KEY).await
}

/// Shut the raw window aimed at `window`, so the next strip's menu is not
/// standing under one.
async fn close_raw(driver: &TestDriver, window: &str) -> Result<()> {
    let raw = format!("[data-window^='{window}']");
    driver.close_window(&raw).await?;
    driver.wait_count(&raw, 0).await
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
        field.value().await? == "false",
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

    store_midi_flag(driver, PORT_STRIP_MENU, PORT_WINDOW, "true").await?;
    driver.wait_count(PORT_MIDI_METER, 1).await?;

    store_midi_flag(driver, BUS_STRIP_MENU, BUS_WINDOW, "true").await?;
    driver.wait_count(BUS_MIDI_METER, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver.wait_count(PORT_MIDI_METER, 1).await?;
    driver.wait_count(BUS_MIDI_METER, 1).await?;

    ensure!(read_midi_flag(driver, PORT_STRIP_MENU, PORT_WINDOW).await? == "true");
    ensure!(read_midi_flag(driver, BUS_STRIP_MENU, BUS_WINDOW).await? == "true");

    Ok(())
}

/// The stored keys a strip keeps its width, its place and its arrangement in.
const WIDTH_KEY: &str = "width";
const ORD_KEY: &str = "ord";
const LAYOUT_KEY: &str = "strip-layout";

/// The name band of every port strip and of every bus strip, in the order the
/// mixer draws them — which is the order the stored `ord` decides.
const PORT_STRIP_NAMES: &str = "strip[data-target-type='port'] > channel > span";
const BUS_STRIP_NAMES: &str = "strip[data-target-type='bus'] > channel > span";

/// The mute of every port strip, which the arrangement written below leaves off
/// one of them.
const PORT_STRIP_MUTES: &str = "strip[data-target-type='port'] [data-control$='/mute']";

/// The edit lock, the press behind it that makes a bus, and every bus strip. A
/// second bus is what gives the first one somewhere to be moved to.
const MIX_EDIT: &str = "[data-test='mix-edit']";
const ADD_BUS: &str = "[data-test='add-bus']";
const BUS_STRIPS: &str = "strip[data-target-type='bus']";

/// The strip's own arrangement editor, reached from its menu, the press in it
/// that gives the strip a row of its own — which is the whole of what puts a
/// `strip-layout` row on the strip at all — and the window it stands in.
const STRIP_CONFIG: &str = "config";
const LAYOUT_EDITOR: &str = "[data-test='config-layout']";
const LAYOUT_WINDOW: &str = "//*[@data-window][.//*[@data-test='config-layout']]";

/// An arrangement of one row holding one part, written the way the strip itself
/// writes one. Unlike anything the editor leaves behind, so the strip obeying it
/// proves the write.
const ONE_ROW: &str = "{\"version\":1,\"rows\":[{\"cells\":[\"fader\"]}]}";

/// Replace what a field holds, however long what is in it already is: the
/// arrangement above stands in a field holding a whole document.
fn rewrite(text: &str) -> String {
    format!("\u{e010}{}{text}", "\u{e003}".repeat(400))
}

/// Put `payload` in one strip's row keyed `key` and store it, leaving the
/// window shut behind it.
async fn store_row(
    driver: &TestDriver,
    menu: &str,
    index: usize,
    window: &str,
    key: &str,
    payload: &str,
) -> Result<()> {
    open_strip_row(driver, menu, index, window, key).await?;

    driver
        .find_one_by_xpath(&raw_row(window, key, "raw-value"))
        .await?
        .send_keys(&rewrite(payload))
        .await?;

    driver.wait_count(INVALID, 0).await?;

    driver
        .find_one_by_xpath(&raw_row(window, key, "raw-save"))
        .await?
        .click()
        .await?;

    close_raw(driver, window).await
}

/// What one strip's row keyed `key` reads as, asked for again from the server.
async fn read_row(
    driver: &TestDriver,
    menu: &str,
    index: usize,
    window: &str,
    key: &str,
) -> Result<String> {
    open_strip_row(driver, menu, index, window, key).await?;

    let value = raw_row(window, key, "raw-value");
    let mut reading = String::new();

    driver
        .wait_until(format!("the stored {key} to be listed"), async || {
            reading = driver.find_one_by_xpath(&value).await?.value().await?;
            Ok(!reading.is_empty())
        })
        .await?;

    close_raw(driver, window).await?;
    Ok(reading)
}

/// Wait until the strips matching `selector` are named in `expected` order.
async fn wait_order(driver: &TestDriver, selector: &str, expected: &[String]) -> Result<()> {
    let seen = std::cell::RefCell::new(Vec::new());

    let result = driver
        .wait_until(format!("{selector} to read {expected:?}"), async || {
            let names = driver.find_all_texts(selector).await?;
            let matched = names == expected;
            *seen.borrow_mut() = names;
            Ok(matched)
        })
        .await;

    match result {
        Ok(()) => Ok(()),
        Err(error) => Err(error.context(format!("last read {:?}", seen.into_inner()))),
    }
}

/// The names of the strips matching `selector`, once `least` of them have
/// arrived under a name each. A strip whose name has not landed yet is drawn
/// under an empty band, and a run read then is not the run.
async fn named(driver: &TestDriver, selector: &str, least: usize) -> Result<Vec<String>> {
    let mut names = Vec::new();

    driver
        .wait_until(format!("{least} of {selector} to be named"), async || {
            names = driver.find_all_texts(selector).await?;
            Ok(names.len() >= least && names.iter().all(|name| !name.is_empty()))
        })
        .await?;

    Ok(names)
}

/// The same run with the strip standing at `from` carried to `to`.
fn carried(names: &[String], from: usize, to: usize) -> Vec<String> {
    let mut names = names.to_vec();
    let moved = names.remove(from);
    names.insert(to, moved);
    names
}

/// **A strip's width and its place on the desk are written from its stored
/// rows, on a bus exactly as on a port.** Both are listed in either window, so
/// a window drawing them and refusing the write draws a row that is not one.
///
/// A width is a keyed setting like any other and goes the way the name and the
/// colours go. A place is not: the desk moves a strip by a distance and
/// renumbers everything the move steps over, so a row naming an order has to
/// become that move, and the neighbours have to end up where a drag would have
/// left them. That is why the whole run is read back rather than the one strip.
///
/// What was stored is then read back from the server rather than from the page
/// that wrote it, by throwing the page away and asking again.
#[tracing::instrument(skip_all)]
pub async fn the_width_and_place_of_a_strip_are_stored_from_a_port_row_and_from_a_bus_row(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.find_one_by(ADD_BUS).await?.click().await?;
    driver.wait_count(BUS_STRIPS, 2).await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;

    let ports = named(driver, PORT_STRIP_NAMES, 4).await?;
    let buses = named(driver, BUS_STRIP_NAMES, 2).await?;

    ensure!(
        buses.len() == 2,
        "the second bus to be the last of them: {buses:?}"
    );

    store_row(driver, PORT_STRIP_MENU, 0, PORT_WINDOW, WIDTH_KEY, "4").await?;

    driver
        .wait_count("strip[data-target-type='port'][data-units='4']", 1)
        .await?;

    store_row(driver, PORT_STRIP_MENU, 0, PORT_WINDOW, ORD_KEY, "2").await?;

    let ports = carried(&ports, 0, 2);
    wait_order(driver, PORT_STRIP_NAMES, &ports).await?;

    store_row(driver, BUS_STRIP_MENU, 1, BUS_WINDOW, WIDTH_KEY, "3").await?;

    driver
        .wait_count("strip[data-target-type='bus'][data-units='3']", 1)
        .await?;

    store_row(driver, BUS_STRIP_MENU, 1, BUS_WINDOW, ORD_KEY, "0").await?;

    let buses = carried(&buses, 1, 0);
    wait_order(driver, BUS_STRIP_NAMES, &buses).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    wait_order(driver, PORT_STRIP_NAMES, &ports).await?;
    wait_order(driver, BUS_STRIP_NAMES, &buses).await?;

    driver
        .wait_count("strip[data-target-type='port'][data-units='4']", 1)
        .await?;
    driver
        .wait_count("strip[data-target-type='bus'][data-units='3']", 1)
        .await?;

    ensure!(read_row(driver, PORT_STRIP_MENU, 2, PORT_WINDOW, WIDTH_KEY).await? == "4");
    ensure!(read_row(driver, PORT_STRIP_MENU, 2, PORT_WINDOW, ORD_KEY).await? == "2");
    ensure!(read_row(driver, BUS_STRIP_MENU, 0, BUS_WINDOW, WIDTH_KEY).await? == "3");
    ensure!(read_row(driver, BUS_STRIP_MENU, 0, BUS_WINDOW, ORD_KEY).await? == "0");

    Ok(())
}

/// **A strip's arrangement is written from its stored row.** The row is only
/// there once the strip says an arrangement of its own, so one is said from the
/// editor first and then written over from the stored row, which is the door
/// this is about.
///
/// What is written holds one row and one part, so the strip stops drawing
/// everything else it was drawing. That is what somebody writing the row is
/// after, so it is asserted rather than assumed, and read back from the server
/// after the page that wrote it is thrown away.
#[tracing::instrument(skip_all)]
pub async fn the_arrangement_of_a_strip_is_stored_from_its_own_row(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let mutes = driver.find_all(By::Css(PORT_STRIP_MUTES)).await?.len();
    ensure!(mutes > 1, "strips drawing a mute to take one off: {mutes}");

    driver.strip_menu(PORT_STRIP_MENU, 0, STRIP_CONFIG).await?;

    let cells = format!("{LAYOUT_EDITOR} [data-test='layout-cell']");
    let before = driver.find_all(By::Css(cells.as_str())).await?.len();

    driver
        .press_nth(&format!("{LAYOUT_EDITOR} [data-test='layout-add-row']"), 0)
        .await?;

    driver.wait_count(cells.as_str(), before + 1).await?;
    driver.close_window(By::XPath(LAYOUT_WINDOW)).await?;

    store_row(driver, PORT_STRIP_MENU, 0, PORT_WINDOW, LAYOUT_KEY, ONE_ROW).await?;

    driver.wait_count(PORT_STRIP_MUTES, mutes - 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(PORT_STRIP_MUTES, mutes - 1).await?;

    ensure!(read_row(driver, PORT_STRIP_MENU, 0, PORT_WINDOW, LAYOUT_KEY).await? == ONE_ROW);

    Ok(())
}

/// The press that makes a DCA, every DCA strip, and the parts of one this test
/// reads. The desk this suite is given has no DCA on it, so the pair that gives
/// one somewhere to be moved to is made here.
const ADD_DCA: &str = "[data-test='add-dca']";
const DCA_STRIPS: &str = "strip[data-target-type='dca']";
const DCA_STRIP_MENU: &str = "strip[data-target-type='dca'] [data-test='strip-menu']";
const DCA_STRIP_NAMES: &str = "strip[data-target-type='dca'] > channel > span";
const DCA_STRIP_MUTES: &str = "strip[data-target-type='dca'] [data-control$='/mute']";
const DCA_WINDOW: &str = "raw:dca:";

/// **A DCA's width, its place and its arrangement are written from its stored
/// rows.** A DCA carries no signal, but it is drawn as a strip and keeps all
/// three the way a port and a bus do, so its window lists all three — and a
/// window listing a row and refusing the write draws a row that is not one.
///
/// The width and the arrangement are keyed settings and go the way the name and
/// the colours go. A place is not: the desk moves a DCA by a distance and
/// renumbers everything the move steps over, so a row naming an order has to
/// become that move, and the other DCA has to end up where a drag would have
/// left it. That is why the whole run is read back rather than the one strip.
///
/// What was stored is then read back from the server rather than from the page
/// that wrote it, by throwing the page away and asking again.
#[tracing::instrument(skip_all)]
pub async fn the_width_place_and_arrangement_of_a_dca_are_stored_from_its_own_rows(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.press_nth(ADD_DCA, 0).await?;
    driver.press_nth(ADD_DCA, 0).await?;
    driver.wait_count(DCA_STRIPS, 2).await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;

    let dcas = named(driver, DCA_STRIP_NAMES, 2).await?;

    let mutes = driver.find_all(By::Css(DCA_STRIP_MUTES)).await?.len();
    ensure!(mutes > 1, "DCAs drawing a mute to take one off: {mutes}");

    driver.strip_menu(DCA_STRIP_MENU, 0, STRIP_CONFIG).await?;

    let cells = format!("{LAYOUT_EDITOR} [data-test='layout-cell']");
    let before = driver.find_all(By::Css(cells.as_str())).await?.len();

    driver
        .press_nth(&format!("{LAYOUT_EDITOR} [data-test='layout-add-row']"), 0)
        .await?;

    driver.wait_count(cells.as_str(), before + 1).await?;
    driver.close_window(By::XPath(LAYOUT_WINDOW)).await?;

    store_row(driver, DCA_STRIP_MENU, 0, DCA_WINDOW, LAYOUT_KEY, ONE_ROW).await?;
    driver.wait_count(DCA_STRIP_MUTES, mutes - 1).await?;

    store_row(driver, DCA_STRIP_MENU, 0, DCA_WINDOW, WIDTH_KEY, "4").await?;

    driver
        .wait_count("strip[data-target-type='dca'][data-units='4']", 1)
        .await?;

    store_row(driver, DCA_STRIP_MENU, 0, DCA_WINDOW, ORD_KEY, "1").await?;

    let dcas = carried(&dcas, 0, 1);
    wait_order(driver, DCA_STRIP_NAMES, &dcas).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    wait_order(driver, DCA_STRIP_NAMES, &dcas).await?;
    driver.wait_count(DCA_STRIP_MUTES, mutes - 1).await?;
    driver
        .wait_count("strip[data-target-type='dca'][data-units='4']", 1)
        .await?;

    ensure!(read_row(driver, DCA_STRIP_MENU, 1, DCA_WINDOW, LAYOUT_KEY).await? == ONE_ROW);
    ensure!(read_row(driver, DCA_STRIP_MENU, 1, DCA_WINDOW, WIDTH_KEY).await? == "4");
    ensure!(read_row(driver, DCA_STRIP_MENU, 1, DCA_WINDOW, ORD_KEY).await? == "1");

    Ok(())
}

/// The controllers window, one controller in it, the cog that opens its
/// settings, and the switch there that gives a controller its feedback port.
/// The settings offer a ghost to wire that port only where it exists, so the
/// ghost is what says the desk has made one.
const CONTROLLERS_ENTRY: &str = "toolbar-controllers";
const CONTROLLER_ROW: &str = "[data-test='controller']";
const CONTROLLER_CONFIG: &str = "[data-test='controller-config']";
const CONFIG_FEEDBACK: &str = "[data-test='config-feedback']";
const CONFIG_ADD_FEEDBACK: &str = "[data-test='config-controller-add-feedback']";

/// The two rows of a controller's menu that open one of its ports, and the
/// window either lands in - one raw window stands for every target, so which
/// port it is aimed at is read off it rather than assumed.
const MENU_RAW_CONTROL: &str = "[data-test='controller-menu-raw-control']";
const MENU_RAW_FEEDBACK: &str = "[data-test='controller-menu-raw-feedback']";
const RAW_PORT_WINDOW: &str = "[data-window^='raw:port:']";

#[tracing::instrument(skip_all)]
pub async fn an_open_controller_menu_follows_feedback_port_changes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver
        .wait_page("page-mix")
        .await
        .context("opening the menu window")?;
    driver.open_window(CONTROLLERS_ENTRY).await?;
    feedback_menu_follows_port_changes(driver).await
}

pub async fn an_open_controller_menu_follows_feedback_port_changes_in_a_second_tab(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(CONTROLLERS_ENTRY).await?;
    driver
        .in_new_tab("controllers", async || {
            feedback_menu_follows_port_changes(driver).await
        })
        .await
}

pub async fn an_open_controller_menu_follows_feedback_port_changes_in_a_second_window(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(CONTROLLERS_ENTRY).await?;
    driver
        .in_new_window("controllers", async || {
            feedback_menu_follows_port_changes(driver).await
        })
        .await
}

async fn feedback_menu_follows_port_changes(driver: &TestDriver) -> Result<()> {
    driver.press_nth(CONTROLLER_CONFIG, 0).await?;
    driver.wait_count(CONFIG_FEEDBACK, 1).await?;

    driver.context_press_nth(CONTROLLER_ROW, 0).await?;
    driver.wait_count(MENU_RAW_CONTROL, 1).await?;
    driver.wait_count(MENU_RAW_FEEDBACK, 0).await?;

    for expected in [1, 0, 1] {
        // Keyboard activation changes the setting without the outside
        // pointer-down that dismisses the menu.
        let feedback = driver.find_first(By::Css(CONFIG_FEEDBACK)).await?;
        feedback.focus().await?;
        feedback.send_keys(" ").await?;
        driver.wait_count(CONFIG_ADD_FEEDBACK, expected).await?;
        driver.wait_count(MENU_RAW_CONTROL, 1).await?;
        driver.wait_count(MENU_RAW_FEEDBACK, expected).await?;
    }

    driver.find_one_by(MENU_RAW_FEEDBACK).await?.click().await?;
    driver.wait_count(RAW_PORT_WINDOW, 1).await?;
    Ok(())
}

/// The row a port keeps its controllers in, which only a controller's port has
/// and which is the whole reason either menu row is here.
const CONTROLLER_KEY: &str = "controller";

/// **A controller's ports are reached from the controller.** Every other port on
/// the desk has a strip and opens its stored rows from that strip's menu; a
/// controller's ports are kept out of the mixer, so without these two rows the
/// `controller` row itself is stored, drawn, writable and reachable from
/// nowhere.
///
/// The two rows have to land on two different ports, which is asserted from the
/// window each opens rather than from the row pressed: a feedback row aimed at
/// the control port would otherwise look exactly like a working one.
#[tracing::instrument(skip_all)]
pub async fn a_controllers_ports_are_reached_from_its_own_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    let listed = raw_row(PORT_WINDOW, CONTROLLER_KEY, "raw-key");

    driver.wait_page("page-mix").await?;
    driver.open_window(CONTROLLERS_ENTRY).await?;

    driver.context_press_nth(CONTROLLER_ROW, 0).await?;
    driver.wait_count(MENU_RAW_CONTROL, 1).await?;
    driver.wait_count(MENU_RAW_FEEDBACK, 0).await?;
    driver.snapshot("controller-menu").await?;
    driver.find_one_by(MENU_RAW_CONTROL).await?.click().await?;

    driver.wait_count(By::XPath(&listed), 1).await?;
    let control = driver.find_one_by(RAW_PORT_WINDOW).await?;
    let control = control.attr("data-window").await?;

    driver.snapshot("controller-port-raw").await?;
    close_raw(driver, PORT_WINDOW).await?;

    driver.open_window(CONTROLLERS_ENTRY).await?;
    driver.press_nth(CONTROLLER_CONFIG, 0).await?;
    driver.press_nth(CONFIG_FEEDBACK, 0).await?;
    driver.wait_count(CONFIG_ADD_FEEDBACK, 1).await?;

    driver.context_press_nth(CONTROLLER_ROW, 0).await?;
    driver.wait_count(MENU_RAW_FEEDBACK, 1).await?;
    driver.find_one_by(MENU_RAW_FEEDBACK).await?.click().await?;

    driver.wait_count(By::XPath(&listed), 1).await?;
    let feedback = driver.find_one_by(RAW_PORT_WINDOW).await?;
    let feedback = feedback.attr("data-window").await?;

    ensure!(
        control != feedback,
        "both rows opened {control}, so one of the two ports is still unreachable"
    );

    Ok(())
}

/// The two rows of a controller's menu that narrow a window to it rather than
/// open a port, and the two windows they land in. Controllers and the mappings
/// each stand for every controller until one of these narrows them.
const MENU_CONTROLLERS: &str = "[data-test='controller-menu-controllers']";
const MENU_MAPPINGS: &str = "[data-test='controller-menu-mappings']";
const CONTROLLERS_WINDOW: &str = "[data-window='controllers']";
const MIDI_WINDOW: &str = "[data-window='midi']";
const MIDI_ROW: &str = "[data-test='midi-row']";

/// The line a narrowed window stands to say what it is narrowed to, and the
/// backspace at the end of that line which is the way out of it.
const CONTROLLERS_FILTER: &str = "[data-test='controllers-filter']";
const CONTROLLERS_FILTER_CLEAR: &str = "[data-test='controllers-filter-clear']";
const MIDI_FILTER: &str = "[data-test='midi-filter']";
const MIDI_FILTER_CLEAR: &str = "[data-test='midi-filter-clear']";

/// Raw stands no such line, so its way out is the square the window chrome
/// injects, and the window it goes back to is the whole of what is stored.
const RAW_GLOBAL_WINDOW: &str = "[data-window='raw:global']";
const RAW_CLEAR_SQUARE: &str = "[data-window^='raw:'] [data-test='clear-filter']";

/// **A window narrowed to one controller can be given back whole**, for the
/// three windows a controller's menu narrows and nothing else does.
///
/// Each is narrowed the only way a person can narrow it, from the controller's
/// own menu, and widened again the way that window offers one: Controllers and
/// the mappings stand a filter bar and end it with a backspace, Raw stands no
/// bar at all and keeps the square the window chrome injects.
///
/// What says a narrowing happened is the count of what the window lists, not
/// the presence of the line saying so -- a line that says "Pads" over the same
/// rows as before is the failure this is here to catch. Narrowing the mappings
/// to Pads rather than Keys is deliberate for the same reason: Pads has no
/// mapping, so the table empties, where Keys would leave standing the one row
/// the unnarrowed window already shows.
#[tracing::instrument(skip_all)]
pub async fn a_controllers_windows_narrow_from_its_menu_and_come_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    let keys = format!(
        "{CONTROLLER_ROW}[data-controller='{}']",
        Session::CONTROLLER
    );
    let pads = format!(
        "{CONTROLLER_ROW}[data-controller='{}']",
        Session::PAD_CONTROLLER
    );
    let rows = format!("{CONTROLLERS_WINDOW} {CONTROLLER_ROW}");

    driver.wait_page("page-mix").await?;

    driver.open_window(CONTROLLERS_ENTRY).await?;
    driver.wait_count(&rows, 2).await?;
    driver.wait_count(CONTROLLERS_FILTER, 0).await?;

    driver.context_press_nth(&keys, 0).await?;
    driver.wait_count(MENU_CONTROLLERS, 1).await?;
    driver.find_one_by(MENU_CONTROLLERS).await?.click().await?;

    driver.wait_count(CONTROLLERS_WINDOW, 1).await?;
    driver.wait_count(&rows, 1).await?;
    driver.wait_count(&keys, 1).await?;
    driver.wait_count(CONTROLLERS_FILTER, 1).await?;
    driver.snapshot("controllers-narrowed").await?;

    driver
        .find_one_by(CONTROLLERS_FILTER_CLEAR)
        .await?
        .click()
        .await?;

    driver.wait_count(CONTROLLERS_FILTER, 0).await?;
    driver.wait_count(&rows, 2).await?;

    driver.context_press_nth(&pads, 0).await?;
    driver.wait_count(MENU_MAPPINGS, 1).await?;
    driver.find_one_by(MENU_MAPPINGS).await?.click().await?;

    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_FILTER, 1).await?;
    driver.wait_count(MIDI_ROW, 0).await?;
    driver.snapshot("mappings-narrowed").await?;

    driver.find_one_by(MIDI_FILTER_CLEAR).await?.click().await?;

    driver.wait_count(MIDI_FILTER, 0).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    // The mappings dock where the controllers do, so the window the menu is
    // reached from is behind them by now and has to be raised again.
    driver.open_window(CONTROLLERS_ENTRY).await?;
    driver.wait_count(&rows, 2).await?;

    driver.context_press_nth(&keys, 0).await?;
    driver.wait_count(MENU_RAW_CONTROL, 1).await?;
    driver.find_one_by(MENU_RAW_CONTROL).await?.click().await?;

    driver.wait_count(RAW_PORT_WINDOW, 1).await?;
    driver.wait_count(RAW_GLOBAL_WINDOW, 0).await?;
    driver.wait_count(RAW_CLEAR_SQUARE, 1).await?;
    driver.snapshot("raw-narrowed").await?;

    driver.find_one_by(RAW_CLEAR_SQUARE).await?.click().await?;

    driver.wait_count(RAW_GLOBAL_WINDOW, 1).await?;
    driver.wait_count(RAW_PORT_WINDOW, 0).await?;
    driver.wait_count(RAW_CLEAR_SQUARE, 0).await?;

    Ok(())
}

/// **A stored row that holds a control can have its address copied.** The
/// key of a strip's `gain` row is that control, so a right-click on it opens
/// the control's own menu, and its copy hands over the same address the
/// strip's fader is known by. A row that is no control, such as the name,
/// offers none.
#[tracing::instrument(skip_all)]
pub async fn a_stored_controls_address_is_copied_from_its_row(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MENU: &str = "[data-test='control-menu']";
    const COPY: &str = "[data-test='control-copy-address']";

    driver.wait_page("page-mix").await?;
    open_strip_row(driver, PORT_STRIP_MENU, 0, PORT_WINDOW, "gain").await?;

    let name = format!("{}[@data-control]", raw_row(PORT_WINDOW, "name", "raw-key"));
    driver.wait_count(By::XPath(&name), 0).await?;

    let key = driver
        .find_one_by_xpath(&raw_row(PORT_WINDOW, "gain", "raw-key"))
        .await?;
    let address = key.attr("data-control").await?;

    ensure!(
        (address.starts_with("in:") || address.starts_with("out:")) && address.ends_with("/gain"),
        "the gain row is addressed as {address:?}"
    );

    let fader = format!("strip[data-target-type='port'] [data-control='{address}']");
    driver.wait_count(&fader, 1).await?;

    key.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    driver.capture_clipboard().await?;
    driver.press_nth(COPY, 0).await?;
    driver.wait_copied(&address).await?;
    Ok(())
}

/// **A name stored as an empty string is not stored at all.** Saving `""` in a
/// strip's `name` row takes the row away, and with it the press that would
/// reset it to its default, since there is nothing left to reset; a reload
/// reads it the same way.
#[tracing::instrument(skip_all)]
pub async fn an_empty_name_is_not_kept_as_a_stored_setting(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NAME: &str = "name";

    driver.wait_page("page-mix").await?;
    open_strip_row(driver, PORT_STRIP_MENU, 0, PORT_WINDOW, NAME).await?;

    driver
        .wait_count(By::XPath(&raw_row(PORT_WINDOW, NAME, "raw-remove")), 1)
        .await?;

    driver
        .find_one_by_xpath(&raw_row(PORT_WINDOW, NAME, "raw-value"))
        .await?
        .send_keys(&retype("\"\""))
        .await?;
    driver
        .find_one_by_xpath(&raw_row(PORT_WINDOW, NAME, "raw-save"))
        .await?
        .click()
        .await?;

    driver
        .wait_count(By::XPath(&raw_row(PORT_WINDOW, NAME, "raw-value")), 0)
        .await?;
    driver
        .wait_count(By::XPath(&raw_row(PORT_WINDOW, NAME, "raw-remove")), 0)
        .await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver
        .wait_count(By::XPath(&raw_row(PORT_WINDOW, MIDI_KEY, "raw-key")), 1)
        .await?;
    driver
        .wait_count(By::XPath(&raw_row(PORT_WINDOW, NAME, "raw-key")), 0)
        .await?;
    Ok(())
}

/// The stored row a strip keeps its meter's tap point in, an enum stored as a
/// number.
const METER_KEY: &str = "meter";

/// **A stored flag and a stored choice are set from their typed controls.** The
/// MIDI flag is a switch and the meter's tap point a list of its stored names;
/// each is saved the way a typed payload is, the strip obeys the flag, and what
/// reads back after a reload is the number the chosen name is stored as.
#[tracing::instrument(skip_all)]
pub async fn a_stored_flag_and_choice_are_set_from_typed_controls(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    let switch = raw_row(PORT_WINDOW, MIDI_KEY, "raw-switch");
    let choice = raw_row(PORT_WINDOW, METER_KEY, "raw-choice");

    driver.wait_page("page-mix").await?;
    driver.wait_count(PORT_MIDI_METER, 0).await?;
    driver.strip_menu(PORT_STRIP_MENU, 0, STRIP_RAW).await?;
    driver.wait_count(By::XPath(&switch), 1).await?;
    driver.wait_count(By::XPath(&choice), 1).await?;
    driver.snapshot("raw-typed").await?;

    let press = driver.find_one_by_xpath(&switch).await?;
    ensure!(
        press.attr("aria-pressed").await? == "false",
        "the flag starts off, so what reads back proves the write"
    );
    press.click().await?;
    driver
        .wait_until("the switch to read on", async || {
            Ok(driver
                .find_one_by_xpath(&switch)
                .await?
                .attr("aria-pressed")
                .await?
                == "true")
        })
        .await?;
    driver
        .find_one_by_xpath(&midi_row(PORT_WINDOW, "raw-save"))
        .await?
        .click()
        .await?;
    driver.wait_count(PORT_MIDI_METER, 1).await?;

    driver.find_one_by_xpath(&choice).await?.click().await?;
    driver
        .find_one_by("[data-test='select-option'][data-choice='pre']")
        .await?
        .click()
        .await?;
    driver
        .wait_until("the choice to read pre", async || {
            Ok(driver.find_one_by_xpath(&choice).await?.text().await? == "pre")
        })
        .await?;
    driver
        .find_one_by_xpath(&raw_row(PORT_WINDOW, METER_KEY, "raw-save"))
        .await?
        .click()
        .await?;
    driver
        .wait_until("the meter row to be saved", async || {
            Ok(!driver
                .find_one_by_xpath(&raw_row(PORT_WINDOW, METER_KEY, "raw-save"))
                .await?
                .enabled()
                .await?)
        })
        .await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(PORT_MIDI_METER, 1).await?;
    driver.wait_count(By::XPath(&switch), 1).await?;
    ensure!(
        driver
            .find_one_by_xpath(&switch)
            .await?
            .attr("aria-pressed")
            .await?
            == "true"
    );

    as_text(driver, PORT_WINDOW, METER_KEY).await?;
    let stored = driver
        .find_one_by_xpath(&raw_row(PORT_WINDOW, METER_KEY, "raw-value"))
        .await?
        .value()
        .await?;
    ensure!(stored == "1", "pre is stored as 1, read {stored:?}");

    Ok(())
}

/// **A row with a typed control is switched to raw JSON and back.** A strip's
/// gain is a number field until its mode press shows the payload as text, an
/// edit saved there is what the field shows once it is switched back, and the
/// press says which of the two the row is in.
#[tracing::instrument(skip_all)]
pub async fn a_typed_row_is_switched_to_text_and_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const GAIN: &str = "gain";

    let number = raw_row(PORT_WINDOW, GAIN, "raw-number");
    let value = raw_row(PORT_WINDOW, GAIN, "raw-value");
    let mode = raw_row(PORT_WINDOW, GAIN, "raw-mode");

    driver.wait_page("page-mix").await?;
    driver.strip_menu(PORT_STRIP_MENU, 0, STRIP_RAW).await?;
    driver.wait_count(By::XPath(&number), 1).await?;
    driver.wait_count(By::XPath(&value), 0).await?;
    ensure!(
        driver
            .find_one_by_xpath(&mode)
            .await?
            .attr("aria-pressed")
            .await?
            == "false"
    );

    driver.find_one_by_xpath(&mode).await?.click().await?;
    driver.wait_count(By::XPath(&value), 1).await?;
    driver.wait_count(By::XPath(&number), 0).await?;
    ensure!(
        driver
            .find_one_by_xpath(&mode)
            .await?
            .attr("aria-pressed")
            .await?
            == "true"
    );

    driver
        .find_one_by_xpath(&value)
        .await?
        .send_keys(&retype("0.5"))
        .await?;
    driver
        .find_one_by_xpath(&raw_row(PORT_WINDOW, GAIN, "raw-save"))
        .await?
        .click()
        .await?;
    driver
        .wait_until("the saved gain to come back", async || {
            Ok(driver.find_one_by_xpath(&value).await?.value().await? == "0.5")
        })
        .await?;

    driver.find_one_by_xpath(&mode).await?.click().await?;
    driver.wait_count(By::XPath(&value), 0).await?;
    driver
        .wait_until("the number field to show the saved gain", async || {
            Ok(driver.find_one_by_xpath(&number).await?.value().await? == "0.5")
        })
        .await?;

    Ok(())
}

/// One part of the port's graph-link row, inside the form member at `path`.
fn link_part(path: &str, part: &str) -> String {
    format!(
        "//*[@data-window[starts-with(., '{PORT_WINDOW}')]]\
         //div[@data-test='raw-row'][.//*[@data-test='raw-key'][starts-with(text(), 'graph-link')]]\
         //*[@data-path='{path}']//*[@data-test='{part}']"
    )
}

/// The same row's own part, outside its form.
fn link_row(part: &str) -> String {
    format!(
        "//*[@data-window[starts-with(., '{PORT_WINDOW}')]]\
         //div[@data-test='raw-row'][.//*[@data-test='raw-key'][starts-with(text(), 'graph-link')]]\
         //*[@data-test='{part}']"
    )
}

/// Pick `variant` from the variant list of the union at `path`.
async fn pick_variant(driver: &TestDriver, path: &str, variant: &str) -> Result<()> {
    driver
        .find_one_by_xpath(&link_part(path, "raw-variant"))
        .await?
        .click()
        .await?;
    driver
        .find_one_by(&format!(
            "[data-test='select-option'][data-choice='{variant}']"
        ))
        .await?
        .click()
        .await?;
    driver
        .wait_until(format!("{path} to read {variant}"), async || {
            Ok(driver
                .find_one_by_xpath(&link_part(path, "raw-variant"))
                .await?
                .text()
                .await?
                == variant)
        })
        .await
}

/// **A nested field of a graph link is edited in its form and stored.** The
/// rule a strip is wired by is a tagged union inside the link: its text is a
/// field of the form, switching the rule to another kind keeps the property it
/// shares and gives back what the first kind held when switched back, and
/// what is stored after a reload is the new kind alone.
#[tracing::instrument(skip_all)]
pub async fn a_graph_links_rule_is_edited_in_its_form(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const RULE_ADD: &str = "[data-test='rule-add']";
    const RULE_INPUT: &str = "[data-test='rule-input']";

    let value = link_part("rule.value", "raw-text");
    let property = link_part("rule.property", "raw-text");
    let pattern = link_part("rule.pattern", "raw-text");

    driver.wait_page("page-mix").await?;
    driver.strip_menu(PORT_STRIP_MENU, 0, "rules").await?;
    driver.press_nth(RULE_ADD, 0).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    let input = driver.find_one_by(RULE_INPUT).await?;
    input.click().await?;
    input.clear().await?;
    input.send_keys("node.name = \"Kick\"").await?;
    driver.press_key(Key::Enter).await?;
    close_raw(driver, "rules:").await?;

    driver.strip_menu(PORT_STRIP_MENU, 0, STRIP_RAW).await?;
    driver
        .wait_until("the rule's value to show in its form", async || {
            let fields = driver.find_all(By::XPath(&value)).await?;
            Ok(match fields.first() {
                Some(field) => field.value().await? == "Kick",
                None => false,
            })
        })
        .await?;

    driver
        .find_one_by_xpath(&value)
        .await?
        .send_keys(&retype("Snare"))
        .await?;

    pick_variant(driver, "rule.type", "match").await?;
    driver.wait_count(By::XPath(&value), 0).await?;
    driver.wait_count(By::XPath(&pattern), 1).await?;
    ensure!(
        driver.find_one_by_xpath(&property).await?.value().await? == "node.name",
        "the property both kinds hold is kept"
    );
    driver
        .find_one_by_xpath(&pattern)
        .await?
        .send_keys(&retype("Sn*"))
        .await?;
    driver.snapshot("raw-union-form").await?;

    pick_variant(driver, "rule.type", "eq").await?;
    ensure!(
        driver.find_one_by_xpath(&value).await?.value().await? == "Snare",
        "switching back gives the value back before it is saved"
    );
    pick_variant(driver, "rule.type", "match").await?;

    driver
        .find_one_by_xpath(&link_row("raw-save"))
        .await?
        .click()
        .await?;
    driver
        .wait_until("the link to be saved", async || {
            Ok(!driver
                .find_one_by_xpath(&link_row("raw-save"))
                .await?
                .enabled()
                .await?)
        })
        .await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(By::XPath(&pattern), 1).await?;
    ensure!(driver.find_one_by_xpath(&pattern).await?.value().await? == "Sn*");

    let key = driver
        .find_one_by_xpath(&link_row("raw-key"))
        .await?
        .text()
        .await?;
    as_text(driver, PORT_WINDOW, &key).await?;
    let stored = driver
        .find_one_by_xpath(&raw_row(PORT_WINDOW, &key, "raw-value"))
        .await?
        .value()
        .await?;
    ensure!(
        stored.contains(r#""type":"match""#)
            && stored.contains(r#""pattern":"Sn*""#)
            && stored.contains(r#""property":"node.name""#),
        "the rule is stored as the new kind: {stored}"
    );
    ensure!(
        !stored.contains("Snare") && !stored.contains("Kick"),
        "what only the first kind held is dropped on save: {stored}"
    );

    Ok(())
}
