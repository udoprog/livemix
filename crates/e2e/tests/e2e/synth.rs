//! The synthesizer's own window: the three controls a player's expression
//! arrives on, which are settings rather than anything the keyboard decides.

use e2e::prelude::*;

const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const PORT_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";
const GAP: &str = ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']";
const EDITOR: &str = "[data-test='plugin-editor']";

const PICK: &str = "[data-test='plugin-pick'][data-kind='builtin:synth']";
const SLOT: &str = "[data-test='plugin-slot'][data-kind='builtin:synth']";

/// The three rows this file is about, found by the control each row *is*: every
/// parameter row carries its own address and a key is the tail of one, so a row
/// is named here by the parameter rather than by the word printed on it.
const BEND: &str = ".livemix-plugin-param[data-control$='/bend-range']";
const PRESSURE: &str = ".livemix-plugin-param[data-control$='/pressure']";
const CHANNEL: &str = ".livemix-plugin-param[data-control$='/midi-channel']";

/// What each row reads. A bend range and a pressure print a number, so the
/// reading is a field that opens; a channel is picked off a list, so its reading
/// is the picker's own face.
const BEND_VALUE: &str =
    ".livemix-plugin-param[data-control$='/bend-range'] .livemix-plugin-param-value";
const BEND_SLIDER: &str = ".livemix-plugin-param[data-control$='/bend-range'] slider";
const BEND_FIELD: &str = ".livemix-plugin-param[data-control$='/bend-range'] .livemix-value-field";
const PRESSURE_VALUE: &str =
    ".livemix-plugin-param[data-control$='/pressure'] .livemix-plugin-param-value";
const PRESSURE_FIELD: &str =
    ".livemix-plugin-param[data-control$='/pressure'] .livemix-value-field";
const CHANNEL_PICK: &str =
    ".livemix-plugin-param[data-control$='/midi-channel'] [data-test='midi-channel']";
const CHANNEL_READING: &str = ".livemix-plugin-param[data-control$='/midi-channel'] [data-test='midi-channel'] .sockel-button-label";

async fn add_input(driver: &TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// Put a synthesizer on `input1` and open its own window, which is what a press
/// on its slot in the rail does.
async fn open_synth(driver: &TestDriver) -> Result<()> {
    driver.press_nth(PORT_FX, 0).await?;
    driver.press_nth(GAP, 0).await?;

    driver.wait_count(PICK, 1).await?;
    driver.find_one_by(PICK).await?.click().await?;

    reopen_synth(driver).await
}

/// The same window from a slot that is already in the rail, which is all a
/// reloaded page has to go on.
async fn reopen_synth(driver: &TestDriver) -> Result<()> {
    driver.wait_count(SLOT, 1).await?;
    driver.find_one_by(SLOT).await?.click().await?;
    driver.wait_count(EDITOR, 1).await?;
    Ok(())
}

/// The word printed on one row, which is what a person reads it by.
async fn row_label(driver: &TestDriver, row: &str) -> Result<String> {
    driver
        .find_one_by(&format!("{row} .livemix-plugin-param-name"))
        .await?
        .prop("textContent")
        .await
}

/// **A synthesizer's window carries the three controls expression arrives on**,
/// each named and each opening on the setting a keyboard straight out of the box
/// expects: a whole tone of bend, no pressure at all, and every channel heard.
#[tracing::instrument(skip_all)]
pub async fn the_synths_expression_controls_are_named_in_its_window(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    open_synth(driver).await?;

    driver.wait_count(BEND, 1).await?;
    driver.wait_count(PRESSURE, 1).await?;
    driver.wait_count(CHANNEL, 1).await?;

    for (row, key, name) in [
        (BEND, "bend-range", "Bend range"),
        (PRESSURE, "pressure", "Pressure"),
        (CHANNEL, "midi-channel", "Midi channel"),
    ] {
        let label = row_label(driver, row).await?;

        ensure!(
            label == name,
            "the {key} row is printed {label:?} rather than {name:?}"
        );
    }

    // Bend range now uses Unit::Semitones, including the displayed unit.
    driver.wait_texts(BEND_VALUE, ["2 st"]).await?;
    driver.wait_texts(PRESSURE_VALUE, ["0 %"]).await?;
    driver.wait_texts(CHANNEL_READING, ["Omni"]).await?;

    driver.snapshot("plugin-synth-expression").await?;

    Ok(())
}

/// **Each of the three is set from the window and is what the desk holds**, not
/// what this browser last drew: a reload comes back to the reach, the depth and
/// the channel that were asked for.
#[tracing::instrument(skip_all)]
pub async fn the_synths_expression_settings_are_taken_and_come_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    open_synth(driver).await?;

    // Check the semitone display before editing and after restoration.
    driver.wait_texts(BEND_VALUE, ["2 st"]).await?;

    let held = driver
        .find_one_by(BEND_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?;

    driver.find_one_by(BEND_VALUE).await?.click().await?;
    driver.wait_count(BEND_FIELD, 1).await?;
    driver
        .find_one_by(BEND_FIELD)
        .await?
        .send_keys("12")
        .await?;
    driver.press_key(Key::Enter).await?;

    driver.wait_texts(BEND_VALUE, ["12 st"]).await?;
    driver.wait_count(BEND_FIELD, 0).await?;

    let moved = driver
        .find_one_by(BEND_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?;

    ensure!(
        moved != held,
        "the row reads twelve semitones but the slider never left {held}"
    );

    driver.find_one_by(PRESSURE_VALUE).await?.click().await?;
    driver.wait_count(PRESSURE_FIELD, 1).await?;
    driver
        .find_one_by(PRESSURE_FIELD)
        .await?
        .send_keys("50 %")
        .await?;
    driver.press_key(Key::Enter).await?;

    driver.wait_texts(PRESSURE_VALUE, ["50 %"]).await?;

    // The list is omni and then the sixteen channels as a player numbers them,
    // so the tenth answer is the channel a drum machine is plugged into.
    driver.find_one_by(CHANNEL_PICK).await?.click().await?;
    driver
        .find_one_by_xpath("//*[@data-test='select-option'][.='10']")
        .await?
        .click()
        .await?;

    driver.wait_texts(CHANNEL_READING, ["10"]).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    reopen_synth(driver).await?;

    driver.wait_texts(BEND_VALUE, ["12 st"]).await?;
    driver.wait_texts(PRESSURE_VALUE, ["50 %"]).await?;
    driver.wait_texts(CHANNEL_READING, ["10"]).await?;

    Ok(())
}
