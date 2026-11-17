//! The builtin effects that are a list of parameters: each is added to a
//! strip, set from its own window, and comes back as it was set.

use e2e::prelude::*;

const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const PORT_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";
const GAP: &str = ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']";
const EDITOR: &str = "[data-test='plugin-editor']";

async fn add_input(driver: &TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// Put an effect of `kind` on `input1` and open its window.
async fn add_effect(driver: &TestDriver, kind: &str) -> Result<()> {
    driver.press_nth(PORT_FX, 0).await?;
    driver.press_nth(GAP, 0).await?;

    let pick = format!("[data-test='plugin-pick'][data-kind='{kind}']");
    driver.wait_count(&pick, 1).await?;
    driver.find_one_by(&pick).await?.click().await?;

    open_effect(driver, kind).await
}

/// The window of an effect already in the chain, which is all a reloaded page
/// has to go on.
async fn open_effect(driver: &TestDriver, kind: &str) -> Result<()> {
    let slot = format!("[data-test='plugin-slot'][data-kind='{kind}']");
    driver.wait_count(&slot, 1).await?;
    driver.find_one_by(&slot).await?.click().await?;
    driver.wait_count(EDITOR, 1).await?;
    Ok(())
}

/// One parameter's row, found by the key its control address ends in.
fn row(key: &str) -> String {
    format!(".livemix-plugin-param[data-control$='/{key}']")
}

/// What one numeric row reads.
fn reading(key: &str) -> String {
    format!("{} .livemix-plugin-param-value", row(key))
}

/// What one choice row reads.
fn choice(key: &str) -> String {
    format!("{} [data-test='{key}'] .livemix-fill", row(key))
}

/// Type `typed` into a numeric row and wait for it to read `expect`.
async fn type_value(driver: &TestDriver, key: &str, typed: &str, expect: &str) -> Result<()> {
    let field = format!("{} .livemix-value-field", row(key));

    driver.find_one_by(&reading(key)).await?.click().await?;
    driver.wait_count(&field, 1).await?;
    driver.find_one_by(&field).await?.send_keys(typed).await?;
    driver.press_key(Key::Enter).await?;

    driver.wait_texts(&reading(key), [expect]).await?;
    driver.wait_count(&field, 0).await?;
    Ok(())
}

/// Pick `name` off a choice row.
async fn pick(driver: &TestDriver, key: &str, name: &str) -> Result<()> {
    driver
        .find_one_by(&format!("{} [data-test='{key}']", row(key)))
        .await?
        .click()
        .await?;
    driver
        .find_one_by_xpath(&format!("//*[@data-test='select-option'][.='{name}']"))
        .await?
        .click()
        .await?;
    driver.wait_texts(&choice(key), [name]).await?;
    Ok(())
}

/// Reload the page and open the same effect's window again.
async fn reload_effect(driver: &mut TestDriver, kind: &str) -> Result<()> {
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    open_effect(driver, kind).await
}

/// **A chorus offers feedback only once it is a flanger**, and the flanger it
/// was turned into, with the sweep and loop it was given, is what the desk
/// holds after a reload.
#[tracing::instrument(skip_all)]
pub async fn a_chorus_becomes_a_flanger_and_comes_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const CHORUS: &str = "builtin:chorus";

    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    add_effect(driver, CHORUS).await?;

    driver.wait_texts(&choice("effect"), ["Chorus"]).await?;
    driver.wait_count(&row("rate"), 1).await?;
    driver.wait_count(&row("feedback"), 0).await?;

    pick(driver, "effect", "Flanger").await?;
    driver.wait_count(&row("feedback"), 1).await?;

    type_value(driver, "feedback", "-40", "-40 %").await?;
    type_value(driver, "rate", "2.5 Hz", "2.50 Hz").await?;
    type_value(driver, "phase", "180", "180\u{b0}").await?;

    driver.snapshot("plugin-chorus").await?;

    reload_effect(driver, CHORUS).await?;

    driver.wait_texts(&choice("effect"), ["Flanger"]).await?;
    driver.wait_texts(&reading("feedback"), ["-40 %"]).await?;
    driver.wait_texts(&reading("rate"), ["2.50 Hz"]).await?;
    driver.wait_texts(&reading("phase"), ["180\u{b0}"]).await?;

    Ok(())
}

/// **A phaser's stages and centre are set from its window** and are what the
/// desk holds after a reload.
#[tracing::instrument(skip_all)]
pub async fn a_phasers_stages_and_centre_come_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PHASER: &str = "builtin:phaser";

    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    add_effect(driver, PHASER).await?;

    driver.wait_texts(&choice("stages"), ["4"]).await?;
    driver.wait_texts(&reading("center"), ["800 Hz"]).await?;

    pick(driver, "stages", "8").await?;
    type_value(driver, "center", "2.5 kHz", "2.50 kHz").await?;
    type_value(driver, "feedback", "-60", "-60 %").await?;

    driver.snapshot("plugin-phaser").await?;

    reload_effect(driver, PHASER).await?;

    driver.wait_texts(&choice("stages"), ["8"]).await?;
    driver.wait_texts(&reading("center"), ["2.50 kHz"]).await?;
    driver.wait_texts(&reading("feedback"), ["-60 %"]).await?;

    Ok(())
}

/// **A saturator's curve and drive are set from its window** and are what the
/// desk holds after a reload.
#[tracing::instrument(skip_all)]
pub async fn a_saturators_curve_and_drive_come_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SATURATION: &str = "builtin:saturation";

    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    add_effect(driver, SATURATION).await?;

    driver.wait_texts(&choice("curve"), ["Soft clip"]).await?;
    driver.wait_texts(&reading("drive"), ["6.0 dB"]).await?;

    pick(driver, "curve", "Tape").await?;
    type_value(driver, "drive", "18", "18.0 dB").await?;
    type_value(driver, "tone", "-3 dB", "-3.0 dB").await?;

    driver.snapshot("plugin-saturation").await?;

    reload_effect(driver, SATURATION).await?;

    driver.wait_texts(&choice("curve"), ["Tape"]).await?;
    driver.wait_texts(&reading("drive"), ["18.0 dB"]).await?;
    driver.wait_texts(&reading("tone"), ["-3.0 dB"]).await?;

    Ok(())
}

/// **A stereo imager's width and side low cut are set from its window** and
/// are what the desk holds after a reload. An added input is stereo, so it is
/// offered the imager.
#[tracing::instrument(skip_all)]
pub async fn a_stereo_imagers_width_comes_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const WIDTH: &str = "builtin:stereo-width";

    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    add_effect(driver, WIDTH).await?;

    driver.wait_texts(&reading("width"), ["100 %"]).await?;

    type_value(driver, "width", "150", "150 %").await?;
    type_value(driver, "side.low-cut", "150 Hz", "150 Hz").await?;
    type_value(driver, "balance", "-20", "-20 %").await?;

    driver.snapshot("plugin-stereo-width").await?;

    reload_effect(driver, WIDTH).await?;

    driver.wait_texts(&reading("width"), ["150 %"]).await?;
    driver
        .wait_texts(&reading("side.low-cut"), ["150 Hz"])
        .await?;
    driver.wait_texts(&reading("balance"), ["-20 %"]).await?;

    Ok(())
}

/// **A transient shaper's amounts and speed are set from its window** and are
/// what the desk holds after a reload.
#[tracing::instrument(skip_all)]
pub async fn a_transient_shapers_amounts_come_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const TRANSIENT: &str = "builtin:transient";

    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    add_effect(driver, TRANSIENT).await?;

    driver
        .wait_texts(&reading("attack.amount"), ["0 %"])
        .await?;

    type_value(driver, "attack.amount", "60", "60 %").await?;
    type_value(driver, "sustain.amount", "-35 %", "-35 %").await?;
    type_value(driver, "speed", "45", "45 ms").await?;

    driver.snapshot("plugin-transient").await?;

    reload_effect(driver, TRANSIENT).await?;

    driver
        .wait_texts(&reading("attack.amount"), ["60 %"])
        .await?;
    driver
        .wait_texts(&reading("sustain.amount"), ["-35 %"])
        .await?;
    driver.wait_texts(&reading("speed"), ["45 ms"]).await?;

    Ok(())
}

/// **A de-esser's band, threshold and listen switch are set from its window**
/// and are what the desk holds after a reload. It draws its curve like the
/// other dynamics.
#[tracing::instrument(skip_all)]
pub async fn a_de_essers_band_and_threshold_come_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const DE_ESSER: &str = "builtin:de-esser";
    const PLOT: &str = "[data-test='plugin-editor'] .livemix-transfer-plot";
    const LISTEN_ON: &str =
        ".livemix-plugin-param[data-control$='/listen'] [data-test='listen'][aria-pressed='true']";

    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    add_effect(driver, DE_ESSER).await?;

    driver.wait_count(PLOT, 1).await?;
    driver.wait_texts(&reading("freq"), ["6.00 kHz"]).await?;

    type_value(driver, "freq", "7.5 kHz", "7.50 kHz").await?;
    type_value(driver, "threshold", "-24", "-24.0 dB").await?;
    pick(driver, "band", "Whole signal").await?;

    driver
        .find_one_by(&format!("{} [data-test='listen']", row("listen")))
        .await?
        .click()
        .await?;
    driver.wait_count(LISTEN_ON, 1).await?;

    driver.snapshot("plugin-de-esser").await?;

    reload_effect(driver, DE_ESSER).await?;

    driver.wait_texts(&reading("freq"), ["7.50 kHz"]).await?;
    driver
        .wait_texts(&reading("threshold"), ["-24.0 dB"])
        .await?;
    driver.wait_texts(&choice("band"), ["Whole signal"]).await?;
    driver.wait_count(LISTEN_ON, 1).await?;

    Ok(())
}

/// **An amplifier's gain is set below zero from its window** and is what the
/// desk holds after a reload.
#[tracing::instrument(skip_all)]
pub async fn an_amplifiers_negative_gain_comes_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const AMPLIFIER: &str = "builtin:amplifier";

    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    add_effect(driver, AMPLIFIER).await?;

    driver.wait_texts(&reading("gain"), ["0.0 dB"]).await?;

    type_value(driver, "gain", "-18", "-18.0 dB").await?;

    driver.snapshot("plugin-amplifier").await?;

    reload_effect(driver, AMPLIFIER).await?;

    driver.wait_texts(&reading("gain"), ["-18.0 dB"]).await?;

    Ok(())
}

/// **A positioner keeps its source where it is when its placement is
/// switched**: a place set in metres reads as the same place in angles, a
/// distance changed there reads back in metres, and the desk holds it after
/// a reload. Each placement shows only the settings it reads.
#[tracing::instrument(skip_all)]
pub async fn a_positioners_place_survives_switching_placement(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const POSITION: &str = "builtin:position";

    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    add_effect(driver, POSITION).await?;

    driver
        .wait_texts(&choice("placement"), ["Position"])
        .await?;
    driver.wait_texts(&reading("forward"), ["1.0 m"]).await?;
    driver.wait_count(&row("direction"), 0).await?;

    type_value(driver, "forward", "2", "2.0 m").await?;
    type_value(driver, "left", "2", "2.0 m").await?;

    pick(driver, "placement", "Angles").await?;
    driver.wait_count(&row("forward"), 0).await?;
    driver
        .wait_texts(&reading("direction"), ["45\u{b0}"])
        .await?;
    driver.wait_texts(&reading("height"), ["0\u{b0}"]).await?;
    driver.wait_texts(&reading("distance"), ["2.8 m"]).await?;

    type_value(driver, "distance", "4", "4.0 m").await?;
    type_value(driver, "height", "30", "30\u{b0}").await?;

    driver.snapshot("plugin-position").await?;

    pick(driver, "placement", "Position").await?;
    driver.wait_count(&row("distance"), 0).await?;
    driver.wait_texts(&reading("forward"), ["2.4 m"]).await?;
    driver.wait_texts(&reading("left"), ["2.4 m"]).await?;
    driver.wait_texts(&reading("up"), ["2.0 m"]).await?;

    reload_effect(driver, POSITION).await?;

    driver
        .wait_texts(&choice("placement"), ["Position"])
        .await?;
    driver.wait_texts(&reading("forward"), ["2.4 m"]).await?;
    driver.wait_texts(&reading("up"), ["2.0 m"]).await?;

    pick(driver, "placement", "Angles").await?;
    driver
        .wait_texts(&reading("direction"), ["45\u{b0}"])
        .await?;
    driver.wait_texts(&reading("height"), ["30\u{b0}"]).await?;
    driver.wait_texts(&reading("distance"), ["4.0 m"]).await?;

    Ok(())
}
