//! The pitch shifter: one slot asked two ways.

use e2e::TestDriver;
use e2e::prelude::*;

const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const PORT_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";
const GAP: &str = ".chain.adding [data-test='plugin-drop-zone']";
const EDITOR: &str = "[data-test='plugin-editor']";

const PITCH: &str = "builtin:pitch";

/// The mode picker, and one row of the menu it opens.
const PICK_MODE: &str = "[data-test='mode']";
const OPTION: &str = "[data-test='select-option']";

/// The controls each mode reads. A parameter row is found by the key on its
/// `title` rather than by a test id, because which rows are *there* is the thing
/// under test.
const NOTES: &str = ".plugin-param[title^='notes']";
const CENTS: &str = ".plugin-param[title^='cents']";
const SHIFT: &str = ".plugin-param[title^='shift']";

async fn add_input(driver: &mut TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// Put a pitch shifter on `input1` and open its window.
async fn open_pitch(driver: &mut TestDriver) -> Result<()> {
    driver.press_nth(PORT_FX, 0).await?;
    driver.press_nth(GAP, 0).await?;

    let pick = format!("[data-test='plugin-pick'][data-kind='{PITCH}']");
    driver.wait_count(&pick, 1).await?;
    driver.find_one_by(&pick).await?.click().await?;

    open_editor(driver).await
}

async fn open_editor(driver: &mut TestDriver) -> Result<()> {
    let slot = format!("[data-test='plugin-slot'][data-kind='{PITCH}']");
    driver.wait_count(&slot, 1).await?;
    driver.find_one_by(&slot).await?.click().await?;
    driver.wait_count(EDITOR, 1).await?;
    Ok(())
}

async fn pick_mode(driver: &mut TestDriver, name: &str) -> Result<()> {
    driver.find_one_by(PICK_MODE).await?.click().await?;
    driver
        .find_one_by_xpath(&format!("//*[@data-test='select-option'][.='{name}']"))
        .await?
        .click()
        .await?;
    Ok(())
}

/// **The three modes ask two different questions**, so the shifter offers
/// whichever controls the mode reads and never all of them: notes and cents in
/// `12-TET`, a size in hertz in the other two.
#[tracing::instrument(skip_all)]
pub async fn a_mode_offers_the_controls_it_reads(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    open_pitch(driver).await?;

    driver.wait_count(PICK_MODE, 1).await?;

    // A fresh shifter opens on the musical answer, which is dialled as an
    // interval.
    driver.wait_count(NOTES, 1).await?;
    driver.wait_count(CENTS, 1).await?;
    driver.wait_count(SHIFT, 0).await?;

    driver.find_one_by(PICK_MODE).await?.click().await?;
    driver.wait_count(OPTION, 3).await?;
    driver
        .find_one_by_xpath("//*[@data-test='select-option'][.='Frequency']")
        .await?
        .click()
        .await?;

    driver.wait_count(SHIFT, 1).await?;
    driver.wait_count(NOTES, 0).await?;
    driver.wait_count(CENTS, 0).await?;

    // Hertz asks the same question `12-TET` does and spells it the way
    // `Frequency` does, so it reads the one control and not the pair.
    pick_mode(driver, "Hertz").await?;

    driver.wait_count(SHIFT, 1).await?;
    driver.wait_count(NOTES, 0).await?;

    driver.snapshot("plugin-pitch").await?;

    Ok(())
}

/// The chosen mode is what the server holds, not what this browser last drew.
#[tracing::instrument(skip_all)]
pub async fn a_chosen_mode_is_stored_and_comes_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    open_pitch(driver).await?;

    pick_mode(driver, "Frequency").await?;
    driver.wait_count(SHIFT, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    open_editor(driver).await?;

    driver.wait_count(SHIFT, 1).await?;
    driver.wait_count(NOTES, 0).await?;

    Ok(())
}
