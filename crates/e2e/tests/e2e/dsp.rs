//! The DSP window: two charts on one set of columns, and everything else folded
//! away until it is asked for.

use std::time::Duration;

use crate::settings::APPEARANCE_PAGE;
use e2e::prelude::*;
use tokio::time;

/// **The toolbar's own indicator**, which is one way into this window: it
/// toggles rather than shows, standing for the window rather than naming
/// something to look at. It is also an item the toolbar can be told to stop
/// showing, which is why the windows menu names the panel as well.
const DSP_INDICATOR: &str = "[data-test='toolbar-dsp']";
const DSP_ENTRY: &str = "toolbar-dsp-window";
const DSP_WINDOW: &str = "[data-window='dsp']";
const TOOLBAR_WINDOWS: &str = "[data-test='toolbar-windows']";

/// The two charts. The second is what these tests are about; the first is here
/// so that "both are drawn" is one assertion rather than an assumption.
const CYCLE_CHART: &str = ".livemix-dsp-chart";
const HEALTH_CHART: &str = ".livemix-dsp-health-plot";

/// One lane of the expanded chart. A bar is always named by its family below:
/// what a test can say about the condensed stack without knowing the language is
/// which kind of trouble each band is.
const HEALTH_LANE: &str = ".livemix-dsp-health-lane";

/// The three families the seeded history puts on the chart, as the stylesheet
/// bands them — which is what a test can name without knowing the language.
const MIX_BAR: &str = ".dsp-health-bar.livemix-dsp-family-mix";
const DISK_BAR: &str = ".dsp-health-bar.livemix-dsp-family-disk";
const CLOCK_BAR: &str = ".dsp-health-bar.livemix-dsp-family-clock";

/// A section's head and the press that opens it.
const HEALTH_SECTION: &str = "[data-test='dsp-section-health']";
const HEALTH_TOGGLE: &str = "[data-test='dsp-section-health-toggle']";
const CYCLES_TOGGLE: &str = "[data-test='dsp-section-cycles-toggle']";

/// What a section says while it is shut.
const SUMMARY: &str = "[data-test='section-head-detail']";

/// The two glyphs a section is opened and closed by: see `components::Expander`.
const OPENS: &str = "[data-test='dsp-section-health-toggle'] icon[name='chevron-right']";
const CLOSES: &str = "[data-test='dsp-section-health-toggle'] icon[name='chevron-down']";

/// The two devices the fixture opens, and the press beside one of them.
const PLAYBACK_SECTION: &str = "[data-test='dsp-section-device-e2e-playback']";
const CAPTURE_SECTION: &str = "[data-test='dsp-section-device-e2e-capture']";
const CONFIGURE: &str = "[data-test='dsp-section-device-e2e-playback'] \
     [data-test='dsp-device-configure']";

/// Where that press lands: the settings window, on its audio page. The page
/// picker names the page it is at, which is how a test says which one opened.
const SETTINGS_WINDOW: &str = "[data-window='settings']";
const AUDIO_PAGE: &str = "[data-test='settings-tab'][data-choice='audio']";

/// **The health panel is named in the windows menu, like every other window.**
/// The bar's indicator is a reading that can be switched off, so it is not on
/// its own a way in; a window nothing lists is a window that stops existing the
/// moment its one shortcut is taken away.
#[tracing::instrument(skip_all)]
pub async fn the_windows_menu_names_the_health_panel(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count(DSP_WINDOW, 0).await?;

    driver.open_window(DSP_ENTRY).await?;
    driver.wait_count(DSP_WINDOW, 1).await?;

    Ok(())
}

/// **An item on the toolbar is a glyph on the bar's own ground, not a control
/// in a box.** The form skin every `<toggle>` wears is a filled press with an
/// edge, and the bar undoes it so its items read as one row rather than as a
/// run of buttons. The undoing is the part that rots: the edge stopped being a
/// border and became an inset ring, and a `border` reset takes a ring off
/// nothing. Reading the two properties the browser settled on is what says the
/// undoing still reaches whatever the edge is drawn with today.
#[tracing::instrument(skip_all)]
pub async fn a_toolbar_item_wears_no_box_of_its_own(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let item = driver.find_one_by(DSP_INDICATOR).await?;

    driver.snapshot("toolbar-dsp-item").await?;

    let edge = driver.computed(&item, "", "box-shadow").await?;
    let ground = driver.computed(&item, "", "background-color").await?;

    ensure!(
        edge == "none",
        "the DSP item is edged with {edge:?} where nothing else on the bar is"
    );

    ensure!(
        ground == "rgba(0, 0, 0, 0)",
        "the DSP item is filled with {ground:?} where the bar's own ground should show through"
    );

    Ok(())
}

/// **Wearing no box does not mean giving no answer.** The item clears the
/// ground every other press lifts under the pointer, so the lift has to be its
/// own or the pointer goes unanswered.
#[tracing::instrument(skip_all)]
pub async fn a_toolbar_item_lifts_under_the_pointer(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let item = driver.find_one_by(DSP_INDICATOR).await?;
    item.hover().await?;

    driver
        .wait_until("the hovered DSP item to lift its ground", async || {
            Ok(driver.color_alpha(&item, "background-color").await? > 0.0)
        })
        .await?;

    Ok(())
}

/// **A held press shows whatever the press has cleared.** The held look is a
/// wash laid over the ground, and an item that clears its ground must not clear
/// the wash with it.
#[tracing::instrument(skip_all)]
pub async fn a_toolbar_item_shows_it_is_held(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let item = driver.find_one_by(DSP_INDICATOR).await?;
    item.drag_by(0, 0).await?;
    let held = driver.computed(&item, "", "background-image").await?;
    driver.drop_held().await?;

    ensure!(
        held != "none",
        "the held DSP item shows no press where every other press does"
    );

    Ok(())
}

/// **An item whose window is open says so.** Once the pointer has gone, the
/// pressed item still stands on a ground of its own rather than the bar's bare
/// one. The ground is read after it stops moving, so the fade of a hover that
/// is just leaving cannot pass for it.
#[tracing::instrument(skip_all)]
pub async fn a_pressed_toolbar_item_keeps_a_ground(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_dsp(driver).await?;
    driver.find_one_by(DSP_WINDOW).await?.hover().await?;
    driver
        .wait_count(&format!("{DSP_INDICATOR}[aria-pressed='true']"), 1)
        .await?;

    let item = driver.find_one_by(DSP_INDICATOR).await?;
    let mut ground = String::new();

    driver
        .wait_until("the pressed DSP item's ground to settle", async || {
            let before = driver.computed(&item, "", "background-color").await?;
            time::sleep(Duration::from_millis(200)).await;
            ground = driver.computed(&item, "", "background-color").await?;
            Ok(before == ground)
        })
        .await?;

    ensure!(
        driver.color_alpha(&item, "background-color").await? > 0.0,
        "the pressed DSP item stands on the bar's bare ground ({ground:?}), so nothing says its window is open"
    );

    Ok(())
}

/// **The item's colour is the desk's health, and pressing it does not change
/// the desk's health.** The item itself is plain text on the bar and takes the
/// pressed look every press takes, so the health colour belongs to its glyph,
/// where it reads the same with the window shut or open.
#[tracing::instrument(skip_all)]
pub async fn a_pressed_toolbar_item_keeps_its_health_colour(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let glyph = driver
        .find_one_by(&format!("{DSP_INDICATOR} > icon"))
        .await?;
    let health = driver.computed(&glyph, "", "color").await?;
    let bar = driver.find_one_by("toolbar").await?;
    let plain = driver.computed(&bar, "", "color").await?;

    ensure!(
        health != plain,
        "the DSP item's glyph is the bar's plain {plain:?} rather than a health colour"
    );

    open_dsp(driver).await?;
    driver.find_one_by(DSP_WINDOW).await?.hover().await?;
    driver
        .wait_count(&format!("{DSP_INDICATOR}[aria-pressed='true']"), 1)
        .await?;

    let glyph = driver
        .find_one_by(&format!("{DSP_INDICATOR} > icon"))
        .await?;
    let pressed = driver.computed(&glyph, "", "color").await?;

    ensure!(
        pressed == health,
        "the pressed DSP item's glyph turned {pressed:?} from its health colour {health:?}"
    );

    Ok(())
}

/// **A glyph on the toolbar is a press like any other.** Held at full strength
/// so it reads on the bar, it cannot answer the pointer by brightening, so it
/// lifts a ground instead.
#[tracing::instrument(skip_all)]
pub async fn a_toolbar_glyph_lifts_under_the_pointer(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let glyph = driver.find_one_by(TOOLBAR_WINDOWS).await?;
    glyph.hover().await?;

    driver
        .wait_until("the hovered windows glyph to lift its ground", async || {
            Ok(driver.color_alpha(&glyph, "background-color").await? > 0.0)
        })
        .await?;

    Ok(())
}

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
#[tracing::instrument(skip_all)]
pub async fn the_health_counters_are_a_chart_beside_the_cycle_times(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_dsp(driver).await?;

    driver.wait_count(CYCLE_CHART, 1).await?;
    driver.wait_count(HEALTH_CHART, 1).await?;

    driver.wait_count(MIX_BAR, 1).await?;
    driver.wait_count(DISK_BAR, 1).await?;
    driver.wait_count(CLOCK_BAR, 1).await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn signal_legend_squares_follow_text_without_resizing_entity_swatches(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_dsp(driver).await?;
    driver.wait_count(".livemix-dsp-legend-swatch", 3).await?;
    assert_swatch_size(driver, ".livemix-dsp-legend-swatch", 0.75, "1px").await?;

    driver
        .find_one_by("[data-test='mix-edit']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver
        .find_one_by("[data-test='mix-edit']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("strip[data-target-type='port'] [data-test='analyze']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-window='rta'] .livemix-rta-swatch", 1)
        .await?;
    assert_swatch_size(
        driver,
        "[data-window='rta'] .livemix-rta-swatch",
        0.75,
        "1px",
    )
    .await?;

    driver.open_windows_run("toolbar-mixers").await?;
    driver
        .wait_count("[data-test='mixers-open'] .livemix-swatch", 1)
        .await?;
    assert_swatch_size(
        driver,
        "[data-test='mixers-open'] .livemix-swatch",
        0.85,
        "50%",
    )
    .await?;
    driver
        .wait_count(
            ".livemix-swatch.livemix-dsp-legend-swatch, .livemix-swatch.livemix-rta-swatch",
            0,
        )
        .await?;
    Ok(())
}

async fn assert_swatch_size(
    driver: &TestDriver,
    selector: &str,
    em: f64,
    radius: &str,
) -> Result<()> {
    let swatches = driver.find_all(By::Css(selector)).await?;
    ensure!(
        !swatches.is_empty(),
        "{selector} must be visible for the size check"
    );
    for swatch in swatches {
        let font = swatch.css("font-size").await?;
        let font = font.trim_end_matches("px").parse::<f64>()?;
        let rect = swatch.rect().await?;
        ensure!(
            (rect.width - font * em).abs() < 0.1,
            "{selector}: width {} is not {em}em at {font}px",
            rect.width
        );
        ensure!(
            (rect.height - font * em).abs() < 0.1,
            "{selector}: height {} is not {em}em at {font}px",
            rect.height
        );
        ensure!(swatch.css("border-top-left-radius").await? == radius);
    }
    Ok(())
}

/// **Condensed by default, and the detail is a press away.** The panel this
/// replaced printed every counter it had, so the reading somebody came for was
/// the fourteenth line of forty and all but one of them were zero.
#[tracing::instrument(skip_all)]
pub async fn the_health_chart_opens_into_a_lane_per_counter(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_dsp(driver).await?;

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

    driver.wait_count(HEALTH_LANE, 13).await?;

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

    driver.wait_count(".livemix-expander.open", 0).await?;

    driver.find_one_by(CYCLES_TOGGLE).await?.click().await?;
    driver.wait_count(".livemix-expander.open", 1).await?;

    driver.find_one_by(HEALTH_TOGGLE).await?.click().await?;
    driver.wait_count(".livemix-expander.open", 2).await?;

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

    driver.wait_count(PLAYBACK_SECTION, 1).await?;
    driver.wait_count(CAPTURE_SECTION, 1).await?;

    let before = driver.find_all_texts(HEALTH_LANE).await?.len();

    driver
        .find_one_by(&format!("{PLAYBACK_SECTION} .livemix-expander-toggle"))
        .await?
        .click()
        .await?;

    driver.wait_count(HEALTH_LANE, before + 4).await?;

    driver.snapshot("dsp-devices").await?;

    Ok(())
}

/// **A reading that names a fault and no way to act on it is half an answer.**
/// Every counter under a device says the same thing in the end — this
/// endpoint's buffer is the wrong size — and the press beside it goes to the one
/// page that can change that, with the device already picked.
#[tracing::instrument(skip_all)]
pub async fn a_device_leads_to_the_page_that_configures_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_dsp(driver).await?;

    driver.wait_count(SETTINGS_WINDOW, 0).await?;
    driver.find_one_by(CONFIGURE).await?.click().await?;

    driver.wait_count(SETTINGS_WINDOW, 1).await?;
    driver.wait_count(AUDIO_PAGE, 1).await?;

    Ok(())
}

/// **A narrow panel's values stay inside it.** The right dock's default share
/// is a percentage of the viewport, and nothing clamps that percentage at
/// layout time the way a live resize is clamped against `MIN_DOCK_WIDTH` -- so
/// a viewport under about 1600px alone is enough to dock the DSP panel
/// narrower than a drag could ever produce, with no assertion anywhere to
/// catch what that does to the values in it.
///
/// Show that the panel is cramped before asserting overflow behavior. The DSP
/// panel's own values are read-only text of varying length ("Not known yet"
/// beside a bare "0"), which is exactly the shape that wraps normally right up
/// until a container this narrow makes wrapping insufficient and a word gets
/// cut instead.
#[tracing::instrument(skip_all)]
/// **The chart's own corner readings stay inside the chart.** They are absolutely
/// positioned against `.dsp-chart-wrap` and anchored by `right:`, with no width
/// of their own, so they cannot escape it by the mechanism a `.form-value`
/// escapes its column - which is why the wrap fix that stopped values being cut
/// says nothing about these. Measured rather than looked at: a screenshot cannot
/// tell a label touching the edge from one losing a pixel to it. Left at the
/// default window size on purpose - the chart is not drawn at all in a dock as
/// narrow as the one D12's own check uses, so a resize here would prove nothing.
#[tracing::instrument(skip_all)]
pub async fn a_charts_corner_readings_stay_inside_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_dsp(driver).await?;

    driver.wait_count(CYCLE_CHART, 1).await?;

    let wrap = driver.find_one_by(".livemix-dsp-chart-wrap").await?;
    let wrap_rect = wrap.rect().await?;

    let labels = driver.find_all(By::Css(".livemix-dsp-chart-label")).await?;

    ensure!(
        !labels.is_empty(),
        "no chart labels on screen -- this check would pass by finding nothing"
    );

    for label in labels {
        let rect = label.rect().await?;
        let right = rect.x + rect.width;
        let edge = wrap_rect.x + wrap_rect.width;

        ensure!(
            right <= edge + 1.0,
            "{:?} reaches {right}px where its chart ends at {edge}px",
            label.text().await?
        );
    }

    Ok(())
}

pub async fn a_narrow_panels_values_stay_inside_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1400, 1000).await?;
    open_dsp(driver).await?;

    let headroom = driver.find_one_by(".livemix-dsp-headroom-value").await?;
    let single_line = driver
        .computed(&headroom, "", "line-height")
        .await?
        .trim_end_matches("px")
        .parse::<f64>()?;
    let wrapped_height = headroom.rect().await?.height;

    ensure!(
        wrapped_height > single_line * 1.5,
        "the headroom reading is {wrapped_height}px tall against a {single_line}px line -- \
         this panel is not narrow enough to prove the check below means anything"
    );

    for value in driver
        .find_all(By::Css("[data-window='dsp'] .livemix-form-value"))
        .await?
    {
        let scroll = value.prop("scrollWidth").await?.parse::<f64>()?;
        let client = value.prop("clientWidth").await?.parse::<f64>()?;

        ensure!(
            scroll <= client + 1.0,
            "{:?} is {scroll}px of content in a {client}px box -- a word is being cut \
             rather than wrapped",
            value.text().await?
        );
    }

    Ok(())
}

/// The average series, and the ground it is drawn on. The bands either side of
/// it are themed through `--dsp-band-color`; the line over them has to move
/// with the same ground.
const AVERAGE: &str =
    "[data-window='dsp'] .livemix-dsp-chart-column:first-of-type .livemix-dsp-chart-average";
const CHART: &str = "[data-window='dsp'] .livemix-dsp-chart";

/// The tab titles, as `raise_tab` matches them - exactly, and it fails with the
/// titles it did find when nothing matches, so a wrong name here is a named
/// failure rather than a test that silently reads the wrong window.
const DSP_TITLE: &str = "DSP health";
const SETTINGS_TITLE: &str = "Settings";

/// **The average is drawn for the desk it stands on, which is the opposite of
/// what the analyzer's readout wants.** The readout sits on `--scrim-color`, a
/// fixed 80% black, so its ink is pinned and must *not* move
/// (`rta::the_plots_readout_is_drawn_for_its_scrim_and_not_for_the_desk`). This
/// chart has no scrim: its ground is `--sunken-deep-color`, which is `#17181b`
/// in the dark and `#dae0e9` in daylight. A pinned white was 17.75 against the
/// first and 1.33 against the second, so the line the panel exists to show was
/// not there at all on the light desk while the bands under it stayed readable.
///
/// So the assertion is the inverse of the readout's: this ink has to differ
/// between the two desks, because its ground does.
#[tracing::instrument(skip_all)]
pub async fn the_charts_average_is_drawn_for_the_desk_it_stands_on(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_dsp(driver).await?;

    driver.wait_count(CHART, 1).await?;
    driver.wait_count(AVERAGE, 1).await?;

    driver.open_window("toolbar-settings").await?;
    driver.choose("settings-tab", APPEARANCE_PAGE).await?;

    let mut inks = Vec::new();

    for theme in ["light", "dark"] {
        // The panel and the settings share the dock, so reading the chart puts
        // the picker behind it and the next answer has to bring it back.
        driver.raise_tab(SETTINGS_TITLE).await?;
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;

        driver.raise_tab(DSP_TITLE).await?;

        let average = driver.find_one_by(AVERAGE).await?;
        inks.push((theme, average.css("fill").await?));
    }

    let [(first, light), (second, dark)] = inks.as_slice() else {
        bail!("the average was read in {} themes, not two", inks.len());
    };

    ensure!(
        light != dark,
        "the average is {light} on both the {first} and {second} desks, so it is \
         pinned to something rather than following the ground it is drawn on"
    );

    Ok(())
}

/// **The toolbar's buffer size and dropout count hold their width while their
/// digits change**, so the presses after them stay where the pointer left
/// them when 512 becomes 1024 or 6 becomes 12.
#[tracing::instrument(skip_all)]
pub async fn the_toolbars_counters_keep_their_width_as_their_digits_change(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    for (counter, readings) in [
        (".livemix-toolbar-quantum", ["64", "512", "1024"]),
        (".livemix-toolbar-count", ["6", "12", "999"]),
    ] {
        driver.wait_count(counter, 1).await?;

        let mut seen = Vec::new();

        for reading in readings {
            let element = driver.find_one_by(counter).await?;
            driver.set_text(&element, reading).await?;

            let width = element.rect().await?.width;
            let after = driver.find_one_by(TOOLBAR_WINDOWS).await?.rect().await?.x;
            seen.push((reading, width, after));
        }

        let (_, width, after) = seen[0];

        ensure!(
            seen.iter()
                .all(|&(_, w, a)| (w - width).abs() < 0.5 && (a - after).abs() < 0.5),
            "{counter} moves the bar as its digits change: {seen:?}"
        );
    }

    Ok(())
}
