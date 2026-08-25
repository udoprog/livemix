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

/// The plot and the run of meters beside it.
const PLOT: &str = ".transfer-plot";
const READOUT: &str = ".transfer-readout";
const BAR: &str = ".transfer-level";
const VALUE: &str = ".transfer-readout-value";
const UNIT: &str = ".transfer-readout-unit";

/// Put a compressor on a fresh input and open its own window, which is what a
/// press on its slot in the rail does.
async fn open_compressor(driver: &TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.press_nth(PLUGINS, 0).await?;
    driver.find_one_by(ADD).await?.click().await?;
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(PICK, 1).await?;
    driver.find_one_by(PICK).await?.click().await?;

    driver.wait_count(SLOT, 1).await?;
    driver.find_one_by(SLOT).await?.click().await?;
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
