//! Persistent attention cues, sampled at known animation phases rather than
//! whichever point a WebDriver round trip happens to reach.

use e2e::prelude::*;

const LEARN: &str = "[data-test='control-midi-learn']";
const LEARNING: &str = "[data-learning='true']";
const SOLO: &str = "[data-test='clear-solo']";
const RECORD: &str = ".livemix-toolbar-transport [data-test='record']";

#[tracing::instrument(skip_all)]
pub async fn learning_stays_visible_until_cancelled(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    let reduced = driver.reduced_motion().await?;
    for selector in [
        "strip[data-target-type='bus'] [data-test='mute']",
        "strip[data-target-type='bus'] fader",
    ] {
        let control = driver.find_one_by(selector).await?;
        ensure!(
            driver
                .color_alpha(&control, "--missing-attention-color")
                .await?
                == 0.0
        );
        ensure!(control.css("animation-name").await? == "none");
        let focused_ring = if selector.ends_with(" fader") {
            driver.press_key(Key::Tab).await?;
            control.focus().await?;
            Some(control.css("box-shadow").await?)
        } else {
            None
        };
        control.context_click().await?;
        driver.find_one_by(LEARN).await?.click().await?;
        driver.wait_count(LEARNING, 1).await?;
        if let Some(focused_ring) = focused_ring {
            driver.press_key(Key::Tab).await?;
            control.focus().await?;
            ensure!(focused_ring != "none");
            ensure!(control.css("box-shadow").await? == focused_ring);
        }
        ensure!(control.attr("data-learning").await? == "true");
        ensure!(control.css("outline-style").await? == "solid");
        let width: f64 = control
            .css("outline-width")
            .await?
            .strip_suffix("px")
            .context("the learning outline width is not a length")?
            .parse()
            .context("the learning outline width is not a number")?;
        ensure!(width > 0.0, "the learning outline has no visible width");
        pulse(driver, &control, "control-learning", true, reduced).await?;

        control.context_click().await?;
        driver.find_one_by(LEARN).await?.click().await?;
        driver.wait_count(LEARNING, 0).await?;
        ensure!(control.css("animation-name").await? == "none");
        ensure!(control.css("outline-style").await? == "none");
    }
    Ok(())
}

/// Solo and a capturing record button pulse on one cadence. A record button
/// that is also unavailable stops pulsing and stays greyed, since a pulse
/// would override the greying and read as live while refusing the press.
#[tracing::instrument(skip_all)]
pub async fn recording_and_solo_share_a_readable_attention_cadence(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    let reduced = driver.reduced_motion().await?;
    driver.wait_count(SOLO, 0).await?;
    driver
        .find_one_by("strip[data-target-type='bus'] [data-test='solo']")
        .await?
        .click()
        .await?;
    driver.wait_count(SOLO, 1).await?;
    let solo = driver.find_one_by(SOLO).await?;
    let label = solo.text().await?;
    ensure!(!label.trim().is_empty());
    let background = solo.css("background-color").await?;
    let foreground = solo.css("color").await?;
    pulse(driver, &solo, "toolbar-solo-pulse", false, reduced).await?;
    ensure!(solo.css("background-color").await? == background);
    ensure!(solo.css("color").await? == foreground);
    ensure!(solo.css("opacity").await? == "1");
    ensure!(driver.color_alpha(&solo, "color").await? == 1.0);
    ensure!(driver.color_alpha(&solo, "background-color").await? == 1.0);
    ensure!(solo.text().await? == label);

    ensure!(solo.css("outline-style").await? == "none");
    ensure!(solo.css("height").await? == "24px");

    solo.hover().await?;
    ensure!(solo.css("background-color").await? != background);
    ensure!(solo.css("animation-name").await? == "none");
    ensure!(solo.css("opacity").await? == "1");
    driver
        .find_one_by("strip[data-target-type='bus'] fader")
        .await?
        .hover()
        .await?;
    driver.press_key(Key::Tab).await?;
    solo.focus().await?;
    ensure!(solo.css("animation-name").await? == "none");
    ensure!(solo.css("opacity").await? == "1");
    solo.click().await?;
    driver.wait_count(SOLO, 0).await?;

    let record = driver.find_one_by(RECORD).await?;
    ensure!(record.css("animation-name").await? == "none");
    record.click().await?;
    driver
        .wait_count(&format!("{RECORD}.livemix-active"), 1)
        .await?;
    // Armed, the press breathes slowly on its tint; only capturing pulses it.
    let armed = if reduced { "none" } else { "record-armed" };
    ensure!(
        record.css("animation-name").await? == armed,
        "an armed record press does not breathe as armed"
    );
    driver
        .find_one_by(".livemix-toolbar-transport [data-test='play']")
        .await?
        .click()
        .await?;
    driver
        .wait_count(&format!("{RECORD}.livemix-capturing"), 1)
        .await?;
    pulse(driver, &record, "record-pulse", false, reduced).await?;
    driver
        .set_class(&record, "livemix-unavailable", true)
        .await?;
    ensure!(
        record.css("animation-name").await? == "none",
        "an unavailable record button still pulses, so it reads as live while refusing the press"
    );
    ensure!(record.css("opacity").await? == "0.5");
    driver
        .set_class(&record, "livemix-unavailable", false)
        .await?;
    ensure!(
        record.css("animation-name").await? == if reduced { "none" } else { "record-pulse" },
        "a record button made available again does not take its pulse back up"
    );
    driver
        .find_one_by(".livemix-toolbar-transport [data-test='stop']")
        .await?
        .click()
        .await?;
    driver
        .wait_count(&format!("{RECORD}.livemix-capturing"), 0)
        .await?;
    ensure!(record.css("animation-name").await? == armed);
    driver
        .wait_until(
            "the record button's opacity to return after capture",
            async || Ok(record.css("opacity").await? == "1"),
        )
        .await?;
    ensure!(record.css("opacity").await? == "1");
    record.click().await?;
    driver
        .wait_count(&format!("{RECORD}.livemix-active"), 0)
        .await?;
    ensure!(record.css("animation-name").await? == "none");
    Ok(())
}

async fn pulse(
    driver: &TestDriver,
    control: &e2e::TestElement,
    animation: &str,
    outline: bool,
    reduced: bool,
) -> Result<()> {
    if reduced {
        ensure!(control.css("animation-name").await? == "none");
        ensure!(visibility(driver, control, outline).await? == 1.0);
        return Ok(());
    }

    ensure!(control.css("animation-name").await? == animation);
    ensure!(control.css("animation-duration").await? == "1.4s");
    ensure!(control.css("animation-timing-function").await? == "ease-in-out");
    ensure!(control.css("animation-iteration-count").await? == "infinite");
    let foreground = control.css("color").await?;
    let background = control.css("background-color").await?;
    for (millis, expected) in [
        (0.0, 1.0),
        (350.0, 0.825),
        (700.0, 0.65),
        (1050.0, 0.825),
        (1400.0, 1.0),
    ] {
        driver.animation_time(control, animation, millis).await?;
        let visible = visibility(driver, control, outline).await?;
        ensure!(
            (visible - expected).abs() < 0.015,
            "{animation} at {millis}ms: visibility {visible}, expected {expected}"
        );
        if outline {
            ensure!(
                control.css("opacity").await? == "1",
                "only the outline may pulse"
            );
            ensure!(control.css("color").await? == foreground);
            ensure!(control.css("background-color").await? == background);
        }
    }
    Ok(())
}

async fn visibility(driver: &TestDriver, control: &e2e::TestElement, outline: bool) -> Result<f64> {
    if outline {
        driver.color_alpha(control, "outline-color").await
    } else {
        Ok(control.css("opacity").await?.parse()?)
    }
}
