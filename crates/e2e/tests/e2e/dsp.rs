//! The DSP window: two charts on one set of columns, and everything else folded
//! away until it is asked for.
//!
//! **These tests need a history, and a history is the one thing pressing cannot
//! make.** Every window on the chart is written by the audio thread and a
//! session here runs `without_audio`, so each test names `timings` and is
//! started with an hour already measured — seeded through the very cache row the
//! last run's history comes back in through. See `Session::timings`, which is
//! also where the shape of what is seeded is written down.

use e2e::prelude::*;

/// **The toolbar's own indicator**, which is what opens this window — the DSP
/// panel is not in the windows menu, because the reading that says whether to
/// look at it is already on the bar. It toggles rather than shows: it stands for
/// the window rather than naming something to look at.
const DSP_INDICATOR: &str = "[data-test='toolbar-dsp']";
const DSP_WINDOW: &str = "[data-window='dsp']";

/// The two charts. The second is what these tests are about; the first is here
/// so that "both are drawn" is one assertion rather than an assumption.
const CYCLE_CHART: &str = ".dsp-chart";
const HEALTH_CHART: &str = ".dsp-health-plot";

/// One lane of the expanded chart. A bar is always named by its family below:
/// what a test can say about the condensed stack without knowing the language is
/// which kind of trouble each band is.
const HEALTH_LANE: &str = ".dsp-health-lane";

/// The two families the seeded history puts on the chart, as the stylesheet
/// bands them — which is what a test can name without knowing the language.
const MIX_BAR: &str = ".dsp-health-bar.dsp-family-mix";
const DISK_BAR: &str = ".dsp-health-bar.dsp-family-disk";
const CLOCK_BAR: &str = ".dsp-health-bar.dsp-family-clock";

/// A section's head and the press that opens it.
const HEALTH_SECTION: &str = "[data-test='dsp-section-health']";
const HEALTH_TOGGLE: &str = "[data-test='dsp-section-health-toggle']";
const CYCLES_TOGGLE: &str = "[data-test='dsp-section-cycles-toggle']";

/// What a section says while it is shut.
const SUMMARY: &str = ".expander-summary";

/// The two glyphs a section is opened and closed by. Not chevrons: see
/// `components::Expander`.
const OPENS: &str = "[data-test='dsp-section-health-toggle'] .icon.ellipsis-horizontal";
const CLOSES: &str = "[data-test='dsp-section-health-toggle'] .icon.x-mark";

/// The two devices the fixture opens, and the press beside one of them.
const PLAYBACK_SECTION: &str = "[data-test='dsp-section-device-e2e-playback']";
const CAPTURE_SECTION: &str = "[data-test='dsp-section-device-e2e-capture']";
const CONFIGURE: &str = "[data-test='dsp-section-device-e2e-playback'] \
     [data-test='dsp-device-configure']";

/// Where that press lands: the settings window, on its audio page.
const SETTINGS_WINDOW: &str = "[data-window='settings']";
const AUDIO_TAB: &str = "[data-test='settings-tab-audio'].active";

async fn open_dsp(driver: &TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.press_nth(DSP_INDICATOR, 0).await?;
    driver.wait_count(DSP_WINDOW, 1).await?;
    Ok(())
}

/// **The health counters are a chart, drawn on the columns the cycle plot is
/// drawn on.** That is the claim the whole panel rests on: the two stand one
/// above the other so that reading straight down a column is reading one stretch
/// of time, and a second fold of the same history would be two charts that can
/// disagree about which second is which.
///
/// And the stack is banded by *what kind* of trouble it was. The seeded history
/// holds one fault in the mix family and one on the disk, in different windows,
/// so both colours have to be on the chart and the third must not be.
#[tracing::instrument(skip_all)]
pub async fn the_health_counters_are_a_chart_beside_the_cycle_times(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_dsp(driver).await?;

    driver.wait_count(CYCLE_CHART, 1).await?;
    driver.wait_count(HEALTH_CHART, 1).await?;

    // One band of each family that is actually in the history, and none of the
    // one that is not: a chart that drew every family whatever happened would
    // pass an assertion that only counted bars.
    driver.wait_count(MIX_BAR, 1).await?;
    driver.wait_count(DISK_BAR, 1).await?;
    driver.wait_count(CLOCK_BAR, 0).await?;

    Ok(())
}

/// **Condensed by default, and the detail is a press away.** The panel this
/// replaced printed every counter it had, so the reading somebody came for was
/// the fourteenth line of forty and all but one of them were zero.
///
/// What opening adds is a lane per counter — the same columns again, one series
/// at a time — which is the question "which counter moved, and when" that the
/// stack cannot answer.
#[tracing::instrument(skip_all)]
pub async fn the_health_chart_opens_into_a_lane_per_counter(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_dsp(driver).await?;

    // Shut: the chart is there, its lanes are not, and the head says what is
    // behind it rather than nothing at all.
    driver.wait_count(HEALTH_CHART, 1).await?;
    driver.wait_count(HEALTH_LANE, 0).await?;
    driver.wait_count(OPENS, 1).await?;

    driver
        .wait_until("the shut section to say what it holds", async || {
            let said = driver.find_all_texts(SUMMARY).await?;
            Ok(said.iter().any(|line| !line.trim().is_empty()))
        })
        .await?;

    driver.find_one_by(HEALTH_TOGGLE).await?.click().await?;

    // Open: a lane for every counter `api::HealthEvent` has, including the ones
    // that never moved — what opening this is *for* is completeness, and a list
    // that quietly left out its zeroes would be one where a counter reading zero
    // and a counter that is not reported look the same.
    driver.wait_count(HEALTH_LANE, 13).await?;

    // And the way back is an x-mark rather than the same glyph turned round.
    driver.wait_count(CLOSES, 1).await?;
    driver.wait_count(OPENS, 0).await?;

    driver.find_one_by(HEALTH_TOGGLE).await?.click().await?;
    driver.wait_count(HEALTH_LANE, 0).await?;
    driver.wait_count(OPENS, 1).await?;

    Ok(())
}

/// Every section starts shut, which is what "condensed by default" means. A
/// panel that remembered what somebody once opened would come back as verbose as
/// the one this replaced, which is why what is open is the component's and not
/// the layout's.
#[tracing::instrument(skip_all)]
pub async fn every_section_starts_shut(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    open_dsp(driver).await?;

    driver.wait_count(HEALTH_SECTION, 1).await?;
    driver.wait_count(CYCLES_TOGGLE, 1).await?;

    // Nothing anywhere on the panel is unfolded.
    driver.wait_count(".expander.open", 0).await?;

    // Opening one leaves the others alone: these are groups, not a rail of tabs.
    driver.find_one_by(CYCLES_TOGGLE).await?.click().await?;
    driver.wait_count(".expander.open", 1).await?;

    driver.find_one_by(HEALTH_TOGGLE).await?.click().await?;
    driver.wait_count(".expander.open", 2).await?;

    Ok(())
}

/// **A device is a section like any other, and it has its own chart.** The
/// desk-wide counters say the machine glitched; these say which endpoint, and
/// until the readings were bucketed per window there was nothing to draw against
/// time at all — a total only ever climbs, so every column would have been at
/// least as tall as the one before it.
#[tracing::instrument(skip_all)]
pub async fn each_device_is_a_section_with_a_chart_of_its_own(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_dsp(driver).await?;

    // Both endpoints the fixture opens, each summarized to its own head.
    driver.wait_count(PLAYBACK_SECTION, 1).await?;
    driver.wait_count(CAPTURE_SECTION, 1).await?;

    let before = driver.find_all_texts(HEALTH_LANE).await?.len();

    driver
        .find_one_by(&format!("{PLAYBACK_SECTION} .expander-toggle"))
        .await?
        .click()
        .await?;

    // **Four lanes, not six.** A device keeps six counters and its row shows
    // only the ones its direction can produce: a capture endpoint cannot be
    // short or late, and a render one has no discontinuities or missed cycles.
    // Shown for both, half of every device's row would be zeroes that can never
    // be anything else. See `components::dsp::device_counters`.
    driver.wait_count(HEALTH_LANE, before + 4).await?;

    // The layout this panel exists to fix: a run of sections each saying its own
    // headline, with one of them opened onto its chart. `E2E_SHOTS=… cargo test
    // -p e2e -- dsp::` is how it is looked at.
    driver.snapshot("dsp-devices").await?;

    Ok(())
}

/// **A reading that names a fault and no way to act on it is half an answer.**
/// Every counter under a device says the same thing in the end — this
/// endpoint's buffer is the wrong size — and the press beside it goes to the one
/// page that can change that, with the device already picked.
///
/// It has to turn the settings window to the audio page as well as aim it: a
/// window that opened on whichever page it was left on, holding an aim it is not
/// showing, is a press that appeared to do nothing. That is what is held here.
///
/// **What the picker then reads is not asserted, and cannot be**: the audio page
/// builds its device list out of the *graph*, and a session here has no PipeWire
/// to publish one. So the aim's last inch — `Settings`' own `changed` adopting
/// it — is left to the unit level, and what this covers is the part that was
/// missing rather than merely unobservable.
#[tracing::instrument(skip_all)]
pub async fn a_device_leads_to_the_page_that_configures_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_dsp(driver).await?;

    driver.wait_count(SETTINGS_WINDOW, 0).await?;
    driver.find_one_by(CONFIGURE).await?.click().await?;

    driver.wait_count(SETTINGS_WINDOW, 1).await?;
    driver.wait_count(AUDIO_TAB, 1).await?;

    Ok(())
}
