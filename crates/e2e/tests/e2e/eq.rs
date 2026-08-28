//! The equalizer's plot, and the gesture that sets what the plot cannot show.

use e2e::prelude::*;

/// Unlocking the surface, and the button that adds an input port to it.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";

/// The first input port's FX button, which opens its chain rail.
const PORT_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";

/// Adding a builtin is three presses: Add, the gap to put it in, then the kind.
const ADD: &str = "[data-test='plugin-add']";
const GAP: &str = ".plugin-chains.adding [data-test='plugin-drop-zone']";
const EQ: &str = "builtin:eq";

/// The handle of the section being worked on.
const HANDLE: &str = ".eq-handle.selected";

/// How far the wheel is turned. Well past the threshold under which a trackpad's
/// fractional deltas are a scroll passing over the control rather than a notch
/// aimed at it, so what this asserts is the answer and not the threshold.
const SPIN: f64 = 120.0;

/// The row, among the controls of whichever section is being worked on, that
/// says how sharp it is.
const Q_ROW: &str = ".plugin-param[data-control$='.q']";
const Q_VALUE: &str = ".plugin-param[data-control$='.q'] .plugin-param-value";

/// **A handle is scrolled to set how sharp its band is.**
#[tracing::instrument(skip_all)]
pub async fn a_band_is_sharpened_by_scrolling_its_handle(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.press_nth(PORT_FX, 0).await?;
    add_eq(driver).await?;

    // Every section is a handle, so there is one to aim at whichever the
    // equalizer came up with.
    driver
        .wait_until("the equalizer's handles", async || {
            Ok(!driver.find_all(By::Css(HANDLE)).await?.is_empty())
        })
        .await?;

    driver.wait_count(Q_ROW, 1).await?;
    let before = q_reading(driver).await?;

    // Up is more, which is the way every wheel in the application goes.
    let handle = driver.find_one_by(HANDLE).await?;
    driver.wheel(&handle, -SPIN).await?;

    driver
        .wait_until("the Q to follow the wheel", async || {
            Ok(q_reading(driver).await? != before)
        })
        .await?;

    let sharper = q_reading(driver).await?;

    // And back the other way, so this is a control rather than a ratchet.
    let handle = driver.find_one_by(HANDLE).await?;
    driver.wheel(&handle, SPIN).await?;

    driver
        .wait_until("the Q to come back down", async || {
            Ok(q_reading(driver).await? != sharper)
        })
        .await?;

    Ok(())
}

/// Make one input port, leaving the surface locked again afterwards.
async fn add_input(driver: &mut TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// Press Add, take the first gap it reveals, then pick the equalizer.
async fn add_eq(driver: &mut TestDriver) -> Result<()> {
    let pick = format!("[data-test='plugin-pick'][data-kind='{EQ}']");

    driver.find_one_by(ADD).await?.click().await?;
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(&pick, 1).await?;
    driver.find_one_by(&pick).await?.click().await?;

    let slot = format!("[data-test='plugin-slot'][data-kind='{EQ}']");
    driver.wait_count(&slot, 1).await?;
    driver.find_one_by(&slot).await?.click().await?;
    Ok(())
}

/// What the selected section's Q reads, as the panel under the plot prints it.
async fn q_reading(driver: &TestDriver) -> Result<String> {
    driver.find_one_by(Q_VALUE).await?.text().await
}
