//! The equalizer's plot, and the gesture that sets what the plot cannot show.
//!
//! A handle is dragged across frequency and up and down gain, which is both axes
//! there are. How sharp the band is — its Q — is the third dimension of a bell,
//! and it had to be dialled in the panel underneath: the one value being worked
//! on that the picture had no way to take.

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
///
/// That one rather than any of the six, because a wheel over a handle also
/// *selects* it — so scrolling one of the others would change which Q the panel
/// underneath is printing, and a reading that changed because it became a
/// different parameter would pass this test without the wheel doing anything.
const HANDLE: &str = ".eq-handle.selected";

/// How far the wheel is turned. Well past the threshold under which a trackpad's
/// fractional deltas are a scroll passing over the control rather than a notch
/// aimed at it, so what this asserts is the answer and not the threshold.
const SPIN: f64 = 120.0;

/// The row, among the controls of whichever section is being worked on, that
/// says how sharp it is.
///
/// Found by the control it *is* rather than by what it reads: every parameter
/// row carries its own address, and an equalizer's resonances are the only keys
/// ending in `.q` — a highpass's, a lowpass's, or the selected band's. The
/// reading beside it is the value.
const Q_ROW: &str = ".plugin-param[data-control$='.q']";
const Q_VALUE: &str = ".plugin-param[data-control$='.q'] .plugin-param-value";

/// **A handle is scrolled to set how sharp its band is.**
///
/// Worth a browser test because nothing about it is visible: the handle draws
/// the same either way, and a wheel that went unanswered would scroll the panel
/// behind it instead — which reads as a plot that slid away rather than as a
/// control that did nothing.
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
///
/// Each step is waited for rather than assumed: the gaps appear on the render
/// after Add, and the menu is placed only once it has been measured.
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
///
/// Read off the panel rather than out of the plot, because that is where the
/// value is *said*: a test that watched the curve would be asserting that
/// something moved rather than that the parameter did.
async fn q_reading(driver: &TestDriver) -> Result<String> {
    driver.find_one_by(Q_VALUE).await?.text().await
}
