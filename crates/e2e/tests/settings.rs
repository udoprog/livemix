//! The settings pages, and the shape the controls on them take.
//!
//! Nothing here asserts what a setting *does* — that is the mixer's business and
//! is tested where the mix is. What is worth holding is the shape: a setting
//! that is on or off is one button, and it says which of the two it is.

use e2e::prelude::*;

/// The status bar's settings button, and the tabs that open two of the pages.
const SETTINGS_BUTTON: &str = "[data-test='status-settings']";
const SOLO_TAB: &str = "[data-test='settings-tab-solo']";
const TRACKS_TAB: &str = "[data-test='settings-tab-tracks']";

/// Two of the settings that used to be a pair of buttons apiece.
const EXCLUSIVE: &str = "[data-test='solo-exclusive']";
const RETURN: &str = "[data-test='tracks-return']";

/// A setting that is on or off is **one** control, not a run of two agreeing to
/// disagree, and the one control says which state it is in.
///
/// Worth a test because the failure is silent in the way this frontend's are: a
/// switch that draws the same whichever way it is set still looks like a
/// settings page, and there is nothing on screen that says the press did
/// anything. The state read back is `aria-pressed`, which is what an assistive
/// technology reads as well — a control whose state is only a colour is one
/// neither this nor a screen reader can ask about.
#[tokio::test]
#[tracing::instrument]
async fn a_binary_setting_is_one_button_that_says_its_state() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.find_one_by(SETTINGS_BUTTON).await?.click().await?;
        driver.find_one_by(SOLO_TAB).await?.click().await?;

        // One control for the setting, not two.
        driver.wait_count(EXCLUSIVE, 1).await?;

        let before = driver.find_one_by(EXCLUSIVE).await?.pressed().await?;

        driver.press_nth(EXCLUSIVE, 0).await?;

        // The state, read off the very control that was pressed. This is the
        // assertion worth making here rather than anywhere else: the server
        // never reports a change back to the browser that made it, so the local
        // write is the only record this switch has of where it was left.
        driver
            .wait_until("the switch to say it has changed state", async || {
                Ok(driver.find_one_by(EXCLUSIVE).await?.pressed().await? != before)
            })
            .await?;

        // And it is still the one control afterwards.
        driver.wait_count(EXCLUSIVE, 1).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// The same shape on another page, because the switch is one control shared by
/// every on/off setting rather than a shape each page happens to have arrived
/// at.
#[tokio::test]
#[tracing::instrument]
async fn every_page_draws_the_same_switch() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.find_one_by(SETTINGS_BUTTON).await?.click().await?;
        driver.find_one_by(TRACKS_TAB).await?.click().await?;

        driver.wait_count(RETURN, 1).await?;

        let class = driver.find_one_by(RETURN).await?.attr("class").await?;

        ensure!(
            class.split_whitespace().any(|name| name == "form-switch"),
            "the tracks page draws a control of its own rather than the shared \
             switch: {class:?}"
        );

        Ok(())
    })
    .await?;

    Ok(())
}
