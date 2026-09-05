//! The voice changer: one slot whose character is a preset.

use e2e::TestDriver;
use e2e::prelude::*;

const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const PORT_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";
const GAP: &str = ".chain.adding [data-test='plugin-drop-zone']";
const EDITOR: &str = "[data-test='plugin-editor']";

const VOICE: &str = "builtin:voice";

/// The voice picker, and one row of the menu it opens.
const PICK_VOICE: &str = "[data-test='voice']";
const OPTION: &str = "[data-test='select-option']";

/// The one control every voice reads differently. A parameter row is found by
/// the key on its `title` rather than by a test id, because the *word* on it is
/// the thing under test and cannot also be the handle.
const AMOUNT: &str = ".plugin-param[title^='amount']";

/// The shift the one dialled voice takes instead of that control.
const CENTS: &str = ".plugin-param[title^='cents']";

async fn add_input(driver: &mut TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// Put a voice changer on `input1` and open its window.
async fn open_voice(driver: &mut TestDriver) -> Result<()> {
    driver.press_nth(PORT_FX, 0).await?;
    driver.press_nth(GAP, 0).await?;

    let pick = format!("[data-test='plugin-pick'][data-kind='{VOICE}']");
    driver.wait_count(&pick, 1).await?;
    driver.find_one_by(&pick).await?.click().await?;

    let slot = format!("[data-test='plugin-slot'][data-kind='{VOICE}']");
    driver.wait_count(&slot, 1).await?;
    driver.find_one_by(&slot).await?.click().await?;
    driver.wait_count(EDITOR, 1).await?;
    Ok(())
}

/// The word on the `amount` control, which is the voice's own word for it.
async fn amount_label(driver: &TestDriver) -> Result<String> {
    driver
        .find_one_by(&format!("{AMOUNT} .plugin-param-name"))
        .await?
        .prop("textContent")
        .await
}

/// **A voice changer is one slot you toggle between voices**, and the control
/// beside the picker is renamed by the voice rather than being one more slider
/// that means nothing.
#[tracing::instrument(skip_all)]
pub async fn a_voice_is_chosen_and_renames_its_control(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    open_voice(driver).await?;

    driver.wait_count(PICK_VOICE, 1).await?;
    driver.wait_count(AMOUNT, 1).await?;

    ensure!(
        amount_label(driver).await?.contains("Shift"),
        "a fresh voice changer opens on a pitched voice, whose amount is a shift"
    );

    driver.find_one_by(PICK_VOICE).await?.click().await?;
    driver.wait_count(OPTION, 8).await?;

    driver
        .find_one_by_xpath("//*[@data-test='select-option'][.='Radio']")
        .await?
        .click()
        .await?;

    driver
        .wait_until("the amount to be renamed by the voice", async || {
            Ok(amount_label(driver).await?.contains("Drive"))
        })
        .await?;



    // Pitch is the one voice you dial rather than pick, so it trades the
    // character control for a shift in cents.
    driver.find_one_by(PICK_VOICE).await?.click().await?;
    driver
        .find_one_by_xpath("//*[@data-test='select-option'][.='Pitch']")
        .await?
        .click()
        .await?;

    driver.wait_count(CENTS, 1).await?;
    driver.wait_count(AMOUNT, 0).await?;
    driver.snapshot("plugin-voice").await?;

    Ok(())
}

/// The chosen voice is what the server holds, not what this browser last drew.
#[tracing::instrument(skip_all)]
pub async fn a_chosen_voice_is_stored_and_comes_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    open_voice(driver).await?;

    driver.find_one_by(PICK_VOICE).await?.click().await?;
    driver
        .find_one_by_xpath("//*[@data-test='select-option'][.='Underwater']")
        .await?
        .click()
        .await?;

    driver
        .wait_until("the voice to be taken up", async || {
            Ok(amount_label(driver).await?.contains("Sweep"))
        })
        .await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    let slot = format!("[data-test='plugin-slot'][data-kind='{VOICE}']");
    driver.wait_count(&slot, 1).await?;
    driver.find_one_by(&slot).await?.click().await?;
    driver.wait_count(EDITOR, 1).await?;

    driver
        .wait_until("the stored voice to come back", async || {
            Ok(amount_label(driver).await?.contains("Sweep"))
        })
        .await?;

    Ok(())
}
