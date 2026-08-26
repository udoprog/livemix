//! A dynamics plugin's own picture: the transfer curve, and the meters read
//! against it.
//!
//! **What this is about is where they stand.** A meter is read against the curve
//! beside it, and the run of them used to be spread across the panel by the
//! figures underneath — a bar is a tenth of an inch wide and `-77.6 dB` is six
//! times that, so the reservation under each ruled the spacing rather than the
//! bars did. They are one tight run against the plot now; see
//! `components::plugin_curve`.

use e2e::prelude::*;

const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIP: &str = "strip[data-target-type='port']";

/// The chain rail, the gap an effect is dropped into, and the compressor.
const PLUGINS: &str = "strip[data-target-type='port'] [data-test='plugins']";
const ADD: &str = "[data-test='plugin-add']";
const GAP: &str = ".plugin-chains.adding [data-test='plugin-drop-zone']";
const PICK: &str = "[data-test='plugin-pick'][data-kind='builtin:compressor']";
const SLOT: &str = "[data-test='plugin-slot'][data-kind='builtin:compressor']";

/// The same, for the expander.
const PICK_EXPANDER: &str = "[data-test='plugin-pick'][data-kind='builtin:expander']";
const SLOT_EXPANDER: &str = "[data-test='plugin-slot'][data-kind='builtin:expander']";

/// The ratio row of whichever dynamics plugin is open, found by the control it
/// *is* rather than by what it reads: every parameter row carries its own
/// address, and a key is the tail of one.
const RATIO: &str = ".plugin-param[data-control$='/ratio']";
const RATIO_VALUE: &str = ".plugin-param[data-control$='/ratio'] .plugin-param-value";
const RATIO_SLIDER: &str = ".plugin-param[data-control$='/ratio'] input[type='range']";

/// The press beside that slider, and the row a gate would have had if it were
/// one.
const GATE: &str = "[data-test='plugin-gate']";
const GATE_ROW: &str = ".plugin-param[data-control$='/gate']";

/// How deep the gate goes, which is the other thing about an expander that has
/// an end past which there is no number worth printing.
const RANGE_SLIDER: &str = ".plugin-param[data-control$='/range'] input[type='range']";
const RANGE_VALUE: &str = ".plugin-param[data-control$='/range'] .plugin-param-value";

/// The plot and the run of meters beside it.
const PLOT: &str = ".transfer-plot";
const READOUT: &str = ".transfer-readout";
const BAR: &str = ".transfer-level";
const VALUE: &str = ".transfer-readout-value";
const UNIT: &str = ".transfer-readout-unit";

/// Put a compressor on a fresh input and open its own window, which is what a
/// press on its slot in the rail does.
async fn open_compressor(driver: &TestDriver) -> Result<()> {
    open_dynamics(driver, PICK, SLOT).await
}

/// The same for an expander, which is the same window with a different curve
/// and two more controls in it.
async fn open_expander(driver: &TestDriver) -> Result<()> {
    open_dynamics(driver, PICK_EXPANDER, SLOT_EXPANDER).await
}

async fn open_dynamics(driver: &TestDriver, pick: &str, slot: &str) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.press_nth(PLUGINS, 0).await?;
    driver.find_one_by(ADD).await?.click().await?;
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(pick, 1).await?;
    driver.find_one_by(pick).await?.click().await?;

    driver.wait_count(slot, 1).await?;
    driver.find_one_by(slot).await?.click().await?;
    driver.wait_count(PLOT, 1).await?;

    Ok(())
}

/// **One run of meters, and one unit for the run.**
///
/// Three bars — the reduction and the two levels — in a single group beside the
/// plot rather than two groups a gutter apart, and the readings under them carry
/// no unit of their own: every one of them is decibels, and the unit said four
/// times is three characters of reserved column said four times over. What told
/// the reduction from the levels was that gutter; what tells them apart now is
/// the reduction's own wider bar, which says it where it is actually read.
#[tracing::instrument(skip_all)]
pub async fn a_plugins_meters_stand_together_beside_its_curve(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_compressor(driver).await?;

    // One run, holding every meter: the reduction and the two levels. A second
    // group would be the layout this replaced.
    driver.wait_count(READOUT, 1).await?;
    driver.wait_count(BAR, 3).await?;

    // A reading apiece, and exactly one unit for the lot of them.
    driver.wait_count(VALUE, 3).await?;
    driver.wait_count(UNIT, 1).await?;

    // **No reading carries a unit of its own.** The suite runs livemix without
    // audio, so every meter here reads the dash it shows when there is nothing
    // to say — which is the one state that is stable enough to assert on, and
    // enough to catch the unit coming back into the figures.
    let readings = driver.find_all_texts(VALUE).await?;

    for reading in &readings {
        ensure!(
            !reading.contains("dB"),
            "a reading says {reading:?}, and the unit belongs to the run"
        );
    }

    // **The reduction is not banded.** Its ladder is one colour, so it carries
    // none of the two percentages a banded meter is cut at — those say where
    // *comfortable* becomes *loud*, which is a statement about a level against
    // full scale and not about how far one is being pulled down. Asserted on
    // the element rather than on the paint, because what a browser reports for
    // a masked gradient is not a colour a test can name.
    let banded = driver.find_all(By::Css(BAR)).await?;
    let mut plain = 0;

    for meter in &banded {
        if !meter.attr("style").await?.contains("--meter") {
            plain += 1;
        }
    }

    ensure!(
        plain == 1,
        "{plain} of {} meters are unbanded; only the reduction should be",
        banded.len()
    );

    // The layout this test exists for. `E2E_SHOTS=… cargo test -p e2e --
    // dynamics::` is how it is looked at.
    driver.snapshot("transfer-meters").await?;

    Ok(())
}

/// **An expander's infinite ratio is a press beside the slider, not the top of
/// its travel.**
///
/// An infinite ratio is where an expander stops being one and is a gate, and it
/// is the answer somebody wants outright rather than by aiming at the far end of
/// a control. A slider whose travel had to reach it would spend its whole useful
/// half — 1:1 to 6:1, which is everything anybody dials — inside its first inch.
///
/// So the slope is what the slider sets, and *whether there is a slope at all*
/// is the press: the reading turns to `∞:1`, the slider goes out of play holding
/// the ratio that comes back, and the gate is nowhere in the run of rows, since
/// what it answers is that row and not one of its own.
#[tracing::instrument(skip_all)]
pub async fn an_expanders_gate_is_a_press_beside_its_ratio(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_expander(driver).await?;

    driver.wait_count(RATIO, 1).await?;
    driver.wait_count(GATE, 1).await?;

    // Not a row of its own: it belongs to the ratio, and a line under the ratio
    // would have put the answer to *that control* below the two after it.
    driver.wait_count(GATE_ROW, 0).await?;

    // The expander's own default, and the slider holding it.
    driver.wait_texts(RATIO_VALUE, ["2.0:1"]).await?;

    let held = driver.find_one_by(RATIO_SLIDER).await?.value().await?;

    ensure!(
        driver
            .find_one_by(RATIO_SLIDER)
            .await?
            .prop("disabled")
            .await?
            == "false",
        "the ratio is out of play before anything has been pressed"
    );

    driver.snapshot("expander-ratio").await?;

    driver.find_one_by(GATE).await?.click().await?;

    // The reading is the ratio the curve is now evaluated at, which is the one
    // thing that says the press reached the model rather than only lighting up.
    driver.wait_texts(RATIO_VALUE, ["∞:1"]).await?;

    let slider = driver.find_one_by(RATIO_SLIDER).await?;

    ensure!(
        slider.prop("disabled").await? == "true",
        "the ratio slider still answers the hand while the gate is deciding it"
    );

    // **And it is still holding what it held.** A control that reset itself on
    // the way out would be a ratio nobody could get back to.
    ensure!(
        slider.value().await? == held,
        "the slider moved to {} from {held} on its way out of play",
        slider.value().await?
    );

    ensure!(
        driver.find_one_by(GATE).await?.attr("aria-pressed").await? == "true",
        "the press does not say it is the one deciding the ratio"
    );

    driver.snapshot("expander-gate").await?;

    // Off again, and the ratio comes back to the number it was set to rather
    // than to the default or to the top of the travel.
    driver.find_one_by(GATE).await?.click().await?;
    driver.wait_texts(RATIO_VALUE, ["2.0:1"]).await?;

    ensure!(
        driver
            .find_one_by(RATIO_SLIDER)
            .await?
            .prop("disabled")
            .await?
            == "false",
        "the slider is still out of play with the gate let go"
    );

    // **And the other end that has no number worth printing.** The range reaches
    // the level `from_db` gives exactly zero at, so at the top of its travel the
    // gate shuts rather than leaving a trickle — which is a thing to say in
    // words, since `144.0 dB` invites the question of whether a little more
    // would do it. `End` rather than a drag: what is being asked about is the
    // end of the travel, and that is the gesture that names it.
    driver.wait_texts(RANGE_VALUE, ["40.0 dB"]).await?;
    driver.find_one_by(RANGE_SLIDER).await?.click().await?;
    driver.press_key(Key::End).await?;
    driver.wait_texts(RANGE_VALUE, ["∞ dB"]).await?;

    Ok(())
}
