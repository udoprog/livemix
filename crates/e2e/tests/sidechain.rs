//! Keying a detector off another strip, from the effects window.
//!
//! A sidechain is the one thing in that window which is not built from a
//! parameter descriptor — it is a *link*, naming a source, the point on that
//! source it is tapped at, and the channels it folds — so it is also the one
//! nothing else in the panel covers. These press what a hand would press: unlock
//! the surface, make the ports, open a strip's effects, and wire the detector.

use e2e::TestDriver;
use e2e::prelude::*;

/// The mixer's Edit toggle, and the press that makes an input port while the
/// surface is unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";

/// Every input port strip, and the FX button each carries.
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const PORT_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";

/// The window a strip's FX button opens.
const EDITOR: &str = "[data-test='plugin-editor']";

/// Adding a builtin is three presses: Add, which shows the chain where an
/// effect could go; the gap to put it in; then the kind. Nothing is listed
/// beside the chain any more, so there is nothing to click until each press has
/// produced the next thing.
const ADD: &str = "[data-test='plugin-add']";

/// The gaps, once Add has revealed them. `.adding` is the chain's own class for
/// being in add mode, which is what tells a revealed gap from a resting one.
const GAP: &str = ".plugin-chains.adding [data-test='plugin-drop-zone']";
const PICK_COMPRESSOR: &str = "[data-test='plugin-pick'][data-kind='builtin:compressor']";
const PICK_EQ: &str = "[data-test='plugin-pick'][data-kind='builtin:eq']";
const COMPRESSOR_SLOT: &str = "[data-test='plugin-slot'][data-kind='builtin:compressor']";

/// The press that opens the link, the sources it offers, and the points on a
/// source a key can be taken from.
const SIDECHAIN: &str = "[data-test='plugin-sidechain']";
const SOURCE: &str = "[data-test='plugin-source']";
const TAP: &str = "[data-test='plugin-source-tap']";

/// The matrix window: one column per detector, one row per input port, and a
/// cell where they meet. `.on` and `.off` are the toggle's own classes, which is
/// how a made link is told from an offered one.
const SIDECHAIN_COLUMN: &str = "[data-test='sidechain-column']";
const SIDECHAIN_OWN: &str = ".sidechain-own";
const SIDECHAIN_ON: &str = "[data-test='sidechain-cell'] .link-toggle.on";
const SIDECHAIN_OFF: &str = "[data-test='sidechain-cell'] .link-toggle.off";
const SIDECHAIN_DETAIL: &str = "[data-test='sidechain-detail']";

/// Make `count` input ports, leaving the surface locked again afterwards.
///
/// Ports are livemix's to name, so they come back `input1`, `input2`, and so on
/// in the order they were asked for.
async fn add_inputs(driver: &mut TestDriver, count: usize) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;

    for n in 1..=count {
        driver.find_one_by(ADD_INPUT).await?.click().await?;
        driver.wait_count(PORT_STRIPS, n).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// Press the FX button of the first input port, which is `input1`: ports are
/// ordered as they were created, so the first strip is the first one made.
async fn press_effects(driver: &mut TestDriver) -> Result<()> {
    // Retried rather than found-then-clicked: this is pressed straight after a
    // reload, where the surface is still arriving and can replace the button
    // between the two. See [`TestDriver::press_nth`].
    driver.press_nth(PORT_FX, 0).await
}

/// Put a compressor on `input1` and open the link it offers.
async fn open_link(driver: &mut TestDriver) -> Result<()> {
    press_effects(driver).await?;
    add_plugin(driver, PICK_COMPRESSOR).await?;
    driver.wait_count(SIDECHAIN, 1).await?;
    driver.find_one_by(SIDECHAIN).await?.click().await?;
    driver.wait_count(SOURCE, 2).await?;
    Ok(())
}

/// Press Add, take the first gap it reveals, then pick a kind from the menu.
///
/// The first gap is the head of the pre-fader chain, which always exists — an
/// empty chain still has the one gap either side of its fader. Which gap it is
/// does not matter to these tests; that it is *a* gap, and that the effect
/// lands, is what they are about.
///
/// Each step is waited for rather than assumed: the gaps appear on the render
/// after Add, and the menu is placed only once it has been measured.
async fn add_plugin(driver: &mut TestDriver, pick: &str) -> Result<()> {
    driver.find_one_by(ADD).await?.click().await?;
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(pick, 1).await?;
    driver.find_one_by(pick).await?.click().await?;
    Ok(())
}

/// What the press reads, which is the whole of what the link says without
/// opening anything.
async fn link_text(driver: &TestDriver) -> Result<String> {
    driver
        .find_one_by(SIDECHAIN)
        .await?
        .prop("textContent")
        .await
}

/// Only a plugin that declares a sidechain input is offered one.
///
/// The descriptor decides this, so the equalizer half is not a formality: it is
/// what catches the link being drawn for every plugin the moment the check moves
/// or the descriptor changes shape.
#[tokio::test]
#[tracing::instrument]
async fn only_a_detector_is_offered_a_sidechain() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        add_inputs(driver, 1).await?;
        press_effects(driver).await?;

        // An equalizer has no detector, so there is nothing to key.
        add_plugin(driver, PICK_EQ).await?;
        driver.wait_count(EDITOR, 1).await?;
        driver.wait_count(SIDECHAIN, 0).await?;

        // A compressor does. Adding it does not select it — the editor stays on
        // whatever is first in the chain — so the slot is pressed the way a hand
        // would press it.
        add_plugin(driver, PICK_COMPRESSOR).await?;
        driver.find_one_by(COMPRESSOR_SLOT).await?.click().await?;

        driver.wait_count(SIDECHAIN, 1).await?;
        Ok(())
    })
    .await?;

    Ok(())
}

/// The menu offers every other input port, and never the strip it is on.
///
/// Keying a plugin off the port it is running on is the same thing as not keying
/// it at all, and the server answers such a request with "none", so offering it
/// would be a control whose every use silently undid itself.
#[tokio::test]
#[tracing::instrument]
async fn a_plugin_is_not_offered_the_strip_it_runs_on() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        add_inputs(driver, 2).await?;
        open_link(driver).await?;

        let names = driver.find_all_texts(SOURCE).await?;

        // Its own input stands for "not keyed", and comes first because it is
        // the absence of a source rather than one of them.
        ensure!(
            names.first().is_some_and(|first| first == "Its own input"),
            "the unkeyed default is not offered first: {names:?}"
        );

        ensure!(
            names.iter().any(|n| n == "input2"),
            "the other port is not offered as a source: {names:?}"
        );

        ensure!(
            !names.iter().any(|n| n == "input1"),
            "the strip the plugin runs on is offered as its own source: {names:?}"
        );

        Ok(())
    })
    .await?;

    Ok(())
}

/// Making a link says so on the press, and the press is what the link reads as.
///
/// The server never reports a change back to the client that made it, so this is
/// also the assertion that the local model was updated by the same press that
/// sent the request — the bug this frontend produces over and over, where an
/// edit reaches every other browser and not the surface that made it.
#[tokio::test]
#[tracing::instrument]
async fn keying_a_compressor_off_another_port_says_so() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        add_inputs(driver, 2).await?;
        open_link(driver).await?;

        // Unkeyed to start with, and the menu closes on the press that answers
        // it.
        ensure!(
            link_text(driver).await?.contains("Its own input"),
            "a fresh compressor is already keyed"
        );

        driver
            .find_one_by_xpath(&format!("//*[@data-test='plugin-source'][.='input2']"))
            .await?
            .click()
            .await?;

        driver.wait_count(SOURCE, 0).await?;

        driver
            .wait_until("the link to name input2", async || {
                Ok(link_text(driver).await?.contains("input2"))
            })
            .await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// A link carries where on the source it is tapped, and the two move
/// independently.
///
/// Which strip is only half of a link: a key taken ahead of that strip's fader
/// follows what the source is, and one taken after it follows what the source is
/// contributing. Re-picking the source must not quietly reset that.
#[tokio::test]
#[tracing::instrument]
async fn a_link_carries_where_it_is_tapped() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        add_inputs(driver, 2).await?;
        open_link(driver).await?;

        // Nothing is keyed, so there is no point on a source to speak of.
        driver.wait_count(TAP, 0).await?;

        driver
            .find_one_by_xpath("//*[@data-test='plugin-source'][.='input2']")
            .await?
            .click()
            .await?;

        // Reopen, now that there is a link, and the tap points are there.
        driver.find_one_by(SIDECHAIN).await?.click().await?;
        driver.wait_count(TAP, 4).await?;

        let pre = "[data-test='plugin-source-tap'][data-insertion='pre']";
        driver.find_one_by(pre).await?.click().await?;

        driver
            .wait_until("the pre-fader tap to be the one chosen", async || {
                driver.find_one_by(pre).await?.pressed().await
            })
            .await?;

        // Moving the tap does not dismiss the menu: it is a second decision
        // about the link that was just made, read against the source it names.
        driver.wait_count(TAP, 4).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// The matrix window makes and breaks the same links the effects window does.
///
/// A column there is one-hot, because a plugin has one detector: ticking a cell
/// moves the link rather than adding one, and ticking the one already on breaks
/// it. That is the whole of what separates this grid from the routing matrix it
/// is drawn like, so it is what the test presses.
#[tokio::test]
#[tracing::instrument]
async fn the_matrix_makes_and_breaks_a_link() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        // A detector to key, made from the strip that owns it.
        add_inputs(driver, 2).await?;
        press_effects(driver).await?;
        add_plugin(driver, PICK_COMPRESSOR).await?;
        driver.wait_count(SIDECHAIN, 1).await?;

        driver
            .find_one_by("[data-test='status-sidechains']")
            .await?
            .click()
            .await?;

        // One column for the one detector, and a row per input port. The cell
        // where the compressor meets the strip it runs on is not offered.
        driver.wait_count(SIDECHAIN_COLUMN, 1).await?;
        driver.wait_count(SIDECHAIN_OWN, 1).await?;

        // Nothing is keyed, so nothing is ticked and there is no link to detail.
        driver.wait_count(SIDECHAIN_ON, 0).await?;
        driver.wait_count(SIDECHAIN_DETAIL, 0).await?;

        // The one cell that can be ticked is input2 against the compressor.
        driver.find_one_by(SIDECHAIN_OFF).await?.click().await?;

        driver.wait_count(SIDECHAIN_ON, 1).await?;
        driver.wait_count(SIDECHAIN_DETAIL, 1).await?;

        // The effects window is looking at the same link, so it says so too.
        driver
            .wait_until("the effects window to agree", async || {
                Ok(link_text(driver).await?.contains("input2"))
            })
            .await?;

        // Ticking the one that is on is how a link is broken.
        driver.find_one_by(SIDECHAIN_ON).await?.click().await?;

        driver.wait_count(SIDECHAIN_ON, 0).await?;
        driver.wait_count(SIDECHAIN_DETAIL, 0).await?;

        driver
            .wait_until("the effects window to agree it is unkeyed", async || {
                Ok(link_text(driver).await?.contains("Its own input"))
            })
            .await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// A link survives the page being reloaded, which is the only way to ask what
/// the *server* holds rather than what this browser last drew.
#[tokio::test]
#[tracing::instrument]
async fn a_link_is_stored_and_comes_back() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        add_inputs(driver, 2).await?;
        open_link(driver).await?;

        driver
            .find_one_by_xpath("//*[@data-test='plugin-source'][.='input2']")
            .await?
            .click()
            .await?;

        driver
            .wait_until("the link to name input2", async || {
                Ok(link_text(driver).await?.contains("input2"))
            })
            .await?;

        // Give the write time to reach the server, then throw away everything
        // this browser knows.
        driver.reload().await?;
        driver.wait_page("page-mix").await?;
        press_effects(driver).await?;

        driver
            .wait_until("the stored link to come back naming input2", async || {
                Ok(link_text(driver).await?.contains("input2"))
            })
            .await?;

        Ok(())
    })
    .await?;

    Ok(())
}
