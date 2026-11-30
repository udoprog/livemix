//! The analyzer, and the one press that puts it on screen.

use crate::settings::APPEARANCE_PAGE;
use e2e::prelude::*;

/// The mixer's Edit toggle and the press that makes an input port while the
/// surface is unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";

/// The strip, and the analyzer toggle on it.
const PORT_STRIP: &str = "strip[data-target-type='port']";
const PORT_ANALYZE: &str = "strip[data-target-type='port'] [data-test='analyze']";
const BUS_ANALYZE: &str = "strip[data-target-type='bus'] [data-test='analyze']";

/// The analyzer's own window, and the panel inside it.
const RTA_WINDOW: &str = "[data-window='rta']";
const RTA_PANEL: &str = "[data-window='rta'] .livemix-rta";

/// **Pressing the analyzer on a strip opens the analyzer.**
#[tracing::instrument(skip_all)]
pub async fn the_analyzer_opens_when_a_strip_is_analyzed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    ensure!(
        !driver.find_one_by(PORT_ANALYZE).await?.pressed().await?,
        "a new strip's analyzer press is already on"
    );
    driver.wait_count(RTA_WINDOW, 0).await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;

    driver.wait_count(RTA_WINDOW, 1).await?;
    driver.wait_count(RTA_PANEL, 1).await?;
    assert!(driver.find_one_by(PORT_ANALYZE).await?.pressed().await?);

    driver.close_window(RTA_WINDOW).await?;
    driver.wait_count(RTA_WINDOW, 0).await?;

    driver
        .wait_until("the strip's analyzer to go back off", async || {
            Ok(!driver.find_one_by(PORT_ANALYZE).await?.pressed().await?)
        })
        .await?;

    driver.find_one_by(BUS_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;
    driver.wait_count(RTA_PANEL, 1).await?;

    Ok(())
}

/// One source row, and the press on it that stops analyzing that source.
const RTA_SOURCE: &str = "[data-window='rta'] [data-test='rta-source']";
const RTA_SOURCE_NAME: &str = "[data-window='rta'] .livemix-rta-source-name";
const RTA_SOURCE_REMOVE: &str = "[data-window='rta'] [data-test='rta-source-remove']";

/// The plot's box standing empty, which is what the panel looks like on the
/// default fixture: no audio processing runs, so no spectrum arrives. A
/// test registered `(internal_audio)` runs processing without a soundcard -
/// see `the_plots_readout_is_drawn_for_its_scrim_and_not_for_the_desk`.
const RTA_WAITING: &str = "[data-window='rta'] .livemix-rta-empty";

/// **What is being analyzed is listed whether or not anything is arriving.**
#[tracing::instrument(skip_all)]
pub async fn the_analyzer_lists_its_sources_while_the_plot_waits(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;

    driver.wait_count(RTA_WAITING, 1).await?;
    driver.wait_texts(RTA_SOURCE_NAME, ["input1"]).await?;

    driver.find_one_by(BUS_ANALYZE).await?.click().await?;
    driver
        .wait_texts(RTA_SOURCE_NAME, ["input1", "main"])
        .await?;

    driver.press_nth(RTA_SOURCE_REMOVE, 0).await?;
    driver.wait_texts(RTA_SOURCE_NAME, ["main"]).await?;
    driver.wait_count(RTA_SOURCE, 1).await?;

    driver
        .wait_until("the strip's analyzer to go back off", async || {
            Ok(!driver.find_one_by(PORT_ANALYZE).await?.pressed().await?)
        })
        .await?;

    driver.wait_count(RTA_WINDOW, 1).await?;
    driver.wait_count(RTA_WAITING, 1).await?;

    Ok(())
}

/// A source row's own press — the swatch and the name — and what it says about
/// itself. `aria-pressed` rather than a class: it is the attribute an assistive
/// technology reads, so a state only a colour carries is one neither this nor a
/// screen reader can ask about.
const RTA_SOURCE_FILTER: &str = "[data-window='rta'] [data-test='rta-source-filter']";
const RTA_SOURCE_SHOWN: &str =
    "[data-window='rta'] [data-test='rta-source-filter'][aria-pressed='true']";
const RTA_SOURCE_FILTERED: &str =
    "[data-window='rta'] [data-test='rta-source-filter'][aria-pressed='false']";
const RTA_FILTERED_NAME: &str =
    "[data-window='rta'] .livemix-rta-source-name.livemix-rta-source-hidden";

/// **Filtering a source out of the plot is not turning its analyzer off.**
#[tracing::instrument(skip_all)]
pub async fn a_source_is_filtered_out_of_the_plot_without_being_turned_off(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;
    driver.find_one_by(BUS_ANALYZE).await?.click().await?;

    driver.wait_count(RTA_SOURCE_FILTER, 2).await?;
    driver.wait_count(RTA_SOURCE_SHOWN, 2).await?;

    driver.press_nth(RTA_SOURCE_FILTER, 0).await?;

    driver.wait_count(RTA_SOURCE_SHOWN, 1).await?;
    driver.wait_texts(RTA_FILTERED_NAME, ["input1"]).await?;

    driver.wait_count(RTA_SOURCE_FILTER, 2).await?;
    assert!(driver.find_one_by(PORT_ANALYZE).await?.pressed().await?);

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver.wait_count(RTA_SOURCE_FILTER, 2).await?;
    driver.wait_texts(RTA_FILTERED_NAME, ["input1"]).await?;
    assert!(driver.find_one_by(PORT_ANALYZE).await?.pressed().await?);

    driver.press_nth(RTA_SOURCE_FILTERED, 0).await?;
    driver.wait_count(RTA_SOURCE_SHOWN, 2).await?;
    driver.wait_count(RTA_FILTERED_NAME, 0).await?;

    Ok(())
}

/// The View button on the analyzer's own toolbar, and the menu it puts up. The
/// menu is drawn outside the window it was opened from, so neither it nor
/// anything standing in it is reached through the analyzer's own.
const VIEW: &str = "[data-test='rta-view']";
const MENU: &str = "menu";

/// Which readings the panel is drawing. Behind the View button, which stands
/// whether or not anything is arriving - so these are the half of the
/// spectrogram a test on the default fixture can reach, with no audio
/// processing to fill its plot. What it *draws*, and the seam that divides the
/// two readings when both are up, are inside a plot that stands empty unless
/// the test asks for `(internal_audio)`; those are checked in `rta.rs`'s own
/// unit tests.
const RTA_VIEW_BARS: &str = "[data-test='rta-view-bars']";
const RTA_VIEW_SPECTROGRAM: &str = "[data-test='rta-view-spectrogram']";

/// Put the analyzer's View menu up, unless it already is. Asked rather than
/// assumed, the way [`TestDriver::choose`] asks: a press aimed at the button
/// while the menu stands lands on the menu's own catcher and shuts it instead.
async fn open_view(driver: &TestDriver) -> Result<()> {
    if driver.find_all(By::Css(MENU)).await?.is_empty() {
        driver.press_nth(VIEW, 0).await?;
    }

    driver.wait_count(MENU, 1).await
}

/// **Which readings are showing is the window's, and it is remembered.**
#[tracing::instrument(skip_all)]
pub async fn the_analyzer_remembers_which_reading_is_showing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;

    open_view(driver).await?;

    assert!(driver.find_one_by(RTA_VIEW_BARS).await?.pressed().await?);
    assert!(
        !driver
            .find_one_by(RTA_VIEW_SPECTROGRAM)
            .await?
            .pressed()
            .await?
    );

    assert!(driver.find_one_by(RTA_VIEW_BARS).await?.disabled().await?);

    driver
        .find_one_by(RTA_VIEW_SPECTROGRAM)
        .await?
        .click()
        .await?;

    driver
        .wait_until("both readings to be showing", async || {
            Ok(driver.find_one_by(RTA_VIEW_BARS).await?.pressed().await?
                && driver
                    .find_one_by(RTA_VIEW_SPECTROGRAM)
                    .await?
                    .pressed()
                    .await?)
        })
        .await?;

    assert!(!driver.find_one_by(RTA_VIEW_BARS).await?.disabled().await?);
    assert!(
        !driver
            .find_one_by(RTA_VIEW_SPECTROGRAM)
            .await?
            .disabled()
            .await?
    );

    // Still up, having been asked for one reading and then the other: two
    // answers to one question, and a menu that shut on the first of them would
    // make the second a menu of its own.
    driver.wait_count(MENU, 1).await?;
    driver.close_menu().await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    open_view(driver).await?;

    driver
        .wait_until("both readings to have survived the reload", async || {
            Ok(driver.find_one_by(RTA_VIEW_BARS).await?.pressed().await?
                && driver
                    .find_one_by(RTA_VIEW_SPECTROGRAM)
                    .await?
                    .pressed()
                    .await?)
        })
        .await?;

    driver.find_one_by(RTA_VIEW_BARS).await?.click().await?;

    driver
        .wait_until("the waterfall to be the one reading showing", async || {
            Ok(driver
                .find_one_by(RTA_VIEW_SPECTROGRAM)
                .await?
                .pressed()
                .await?
                && !driver.find_one_by(RTA_VIEW_BARS).await?.pressed().await?
                && driver
                    .find_one_by(RTA_VIEW_SPECTROGRAM)
                    .await?
                    .disabled()
                    .await?)
        })
        .await?;

    driver.close_menu().await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    open_view(driver).await?;

    driver
        .wait_until(
            "the waterfall to still be the reading showing",
            async || {
                driver
                    .find_one_by(RTA_VIEW_SPECTROGRAM)
                    .await?
                    .pressed()
                    .await
            },
        )
        .await?;

    Ok(())
}

/// How far down this analyzer reads, answered from its View menu: the button
/// says the depth in force, and the field behind the button takes a depth none
/// of the offered ones is. Both stand in a menu, which is drawn outside the
/// window it was opened from, so neither is reached through the analyzer's own.
const RANGE_PICK: &str = "[data-test='analyzer-range']";
const RANGE_CUSTOM: &str = "[data-test='analyzer-range-custom']";

/// And the same row on the page, which has to agree with it.
const PAGE_RANGE: &str = "[data-window='settings'] [data-test='setting-analyzer-range']";

/// The settings window, its analyzer page, and the two windows this test takes
/// turns between: both dock right, so only one of them is drawn at a time and
/// every selector above finds nothing while the other is in front.
const SETTINGS_ENTRY: &str = "toolbar-settings";
const SETTINGS_TAB: &str = "settings-tab";
const ANALYZER_PAGE: &str = "analyzer";
const RTA_TITLE: &str = "RTA";
const SETTINGS_TITLE: &str = "Settings";

/// **The analyzer's settings are set from the analyzer, and they are the same
/// settings the page holds.**
#[tracing::instrument(skip_all)]
pub async fn the_analyzer_is_configured_from_the_analyzer(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;

    driver.wait_count(RANGE_PICK, 0).await?;
    open_view(driver).await?;
    driver.wait_count(RANGE_PICK, 1).await?;

    driver.snapshot("rta-settings").await?;

    driver
        .wait_until("the plot to be read at the shipped range", async || {
            let said = driver.find_all_texts(RANGE_PICK).await?.join(" ");
            Ok(said.contains("54"))
        })
        .await?;

    driver.choose("analyzer-range", "120").await?;

    driver
        .wait_until("the plot to be read down to -120 dB", async || {
            let said = driver.find_all_texts(RANGE_PICK).await?.join(" ");
            Ok(said.contains("120"))
        })
        .await?;

    // Down before the page is asked the same question: the analyzer's menu is
    // drawn outside its window rather than inside it, so a menu left standing
    // would put a second answer to that question on screen beside the page's.
    driver.close_menu().await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, ANALYZER_PAGE).await?;

    driver
        .wait_until("the page to hold what the analyzer set", async || {
            let said = driver.find_all_texts(PAGE_RANGE).await?.join(" ");
            Ok(said.contains("120"))
        })
        .await?;

    driver.choose("analyzer-range", "36").await?;
    driver.raise_tab(RTA_TITLE).await?;

    open_view(driver).await?;

    driver
        .wait_until("the analyzer to follow the page", async || {
            let said = driver.find_all_texts(RANGE_PICK).await?.join(" ");
            Ok(said.contains("36"))
        })
        .await?;

    driver.find_one_by(RANGE_PICK).await?.click().await?;

    let field = driver.find_one_by(RANGE_CUSTOM).await?;
    field.clear().await?;
    field.send_keys("66\u{e007}").await?;

    driver
        .wait_until("the analyzer to be read at the typed depth", async || {
            let said = driver.find_all_texts(RANGE_PICK).await?.join(" ");
            Ok(said.contains("66"))
        })
        .await?;

    Ok(())
}

/// The readout in the corner of a hovered plot, and the box it is drawn in. It
/// sits on `--scrim-color`, which is the one ground on this desk that does not move
/// with the theme.
const RTA_READOUT: &str = "[data-window='rta'] .livemix-rta-readout";

/// What the plot says while nothing is hovered, which stands on the plot itself
/// rather than in a box, and the plot a pointer hovers to bring the readout up.
const RTA_HINT: &str = "[data-window='rta'] [data-test='rta-hint']";
const RTA_PLOT: &str = "[data-window='rta'] svg.livemix-rta-plot";

/// Somewhere off the plot to park the pointer, so that stepping back onto the
/// plot is a move the plot hears.
const RTA_SOURCES: &str = "[data-window='rta'] .livemix-rta-sources";

/// **The readout is drawn for the scrim it stands on rather than for the desk
/// around it.** Its ground is a fixed 80% black in both themes, so ink that
/// follows the theme turns black-on-black in daylight; the frequency beside it
/// and the ring around it were already pinned to the scrim, and the body of the
/// readout has to be pinned the same way.
#[tracing::instrument(skip_all)]
pub async fn the_plots_readout_is_drawn_for_its_scrim_and_not_for_the_desk(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;
    driver.wait_count(RTA_PANEL, 1).await?;

    let hint = driver.find_one_by(RTA_HINT).await?;
    driver.wait_count(RTA_READOUT, 0).await?;

    for (property, bare) in [
        ("background-color", "rgba(0, 0, 0, 0)"),
        ("box-shadow", "none"),
    ] {
        let drawn = hint.css(property).await?;
        ensure!(
            drawn == bare,
            "the hint over an idle plot is boxed: its {property} is {drawn}"
        );
    }

    // Snapshot once the readout is up rather than while the plot is still
    // waiting: the corner it is drawn in is the whole point of the frame.
    driver.find_one_by(RTA_PLOT).await?.hover().await?;
    driver.wait_count(RTA_READOUT, 1).await?;

    driver.snapshot("rta-panel").await?;

    driver.open_window("toolbar-settings").await?;
    driver.choose("settings-tab", APPEARANCE_PAGE).await?;

    let mut inks = Vec::new();

    for theme in ["light", "dark"] {
        // The analyzer and the settings share the dock, so reading the plot
        // puts the picker behind it and the next answer has to bring it back.
        driver.raise_tab(SETTINGS_TITLE).await?;
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;

        driver.raise_tab(RTA_TITLE).await?;
        driver.find_one_by(RTA_SOURCES).await?.hover().await?;
        driver.find_one_by(RTA_PLOT).await?.hover().await?;
        driver.wait_count(RTA_READOUT, 1).await?;

        let readout = driver.find_one_by(RTA_READOUT).await?;
        inks.push((theme, readout.css("color").await?));
    }

    let [(first, light), (second, dark)] = inks.as_slice() else {
        bail!("the readout was read in {} themes, not two", inks.len());
    };

    ensure!(
        light == dark,
        "the readout is {light} on the {first} desk and {dark} on the {second} \
         one, so it is following the theme rather than the scrim it is drawn on"
    );

    Ok(())
}

/// The plot itself, and the window's own float button. A docked analyzer holds
/// its plot at a fixed height, so the room the bands around it take only shows
/// once the window is floating and the plot is the part that stretches.
const RTA_PLOT_WRAP: &str = "[data-window='rta'] .livemix-rta-plot-wrap";
const RTA_FLOAT: &str = "[data-window='rta'] [data-test='window-float']";
const RTA_MAXIMIZE: &str = "[data-window='rta'] [data-test='window-maximize']";

/// Not an assertion -- a way to look. Puts the analyzer up, floats it and fills
/// the screen with it, and writes a frame saying how tall the plot came out at.
/// The question the frame answers is how much of the window the plot gets once
/// the readings and the analyzer settings are no longer standing in bands
/// around it, and the plot is what an analyzer is for. See `E2E_SHOTS`.
#[tracing::instrument(skip_all)]
pub async fn the_analyzer_gives_its_height_to_its_plot(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;
    driver.wait_count(RTA_PANEL, 1).await?;

    let docked = driver.find_one_by(RTA_PLOT_WRAP).await?.rect().await?;

    tracing::info!(
        height = docked.height,
        "the height the plot came out at while docked"
    );

    driver.snapshot("rta-height-docked").await?;

    driver.press_nth(RTA_FLOAT, 0).await?;
    driver.press_nth(RTA_MAXIMIZE, 0).await?;

    driver
        .wait_until("the plot to have taken the floating window", async || {
            Ok(driver
                .find_one_by(RTA_PLOT_WRAP)
                .await?
                .rect()
                .await?
                .height
                > docked.height)
        })
        .await?;

    let floating = driver.find_one_by(RTA_PLOT_WRAP).await?.rect().await?;

    tracing::info!(
        height = floating.height,
        "the height the plot came out at while floating"
    );

    driver.snapshot("rta-height-floating").await?;

    // And the menu that now holds both bands, over the plot it was opened from:
    // attack and release are answered while the plot is watched responding, so
    // what the menu covers while it stands is part of the question.
    open_view(driver).await?;
    driver.snapshot("rta-view-menu").await?;
    driver.close_menu().await?;

    Ok(())
}

/// The plot's frequency labels.
const RTA_FREQUENCY_LABEL: &str = "[data-window='rta'] .livemix-rta-frequency-label";

/// The texts and horizontal extents of the frequency labels, left to right.
async fn frequency_labels(driver: &TestDriver) -> Result<Vec<(String, f64, f64)>> {
    let script = r#"
        return Array.from(document.querySelectorAll(arguments[0])).map(el => {
            const rect = el.getBoundingClientRect();
            return [el.textContent.trim(), rect.x, rect.x + rect.width];
        });
    "#;

    let value = driver
        .webdriver()
        .execute(script, vec![serde_json::json!(RTA_FREQUENCY_LABEL)])
        .await?;

    let mut labels: Vec<(String, f64, f64)> = serde_json::from_value(value.json().clone())?;
    labels.sort_by(|a, b| a.1.total_cmp(&b.1));
    Ok(labels)
}

/// Fails when any two neighbouring frequency labels share a pixel.
fn labels_apart(labels: &[(String, f64, f64)], at: &str) -> Result<()> {
    for pair in labels.windows(2) {
        let [(left, _, left_end), (right, right_start, _)] = pair else {
            continue;
        };

        ensure!(
            left_end <= right_start,
            "'{left}' runs to {left_end} over '{right}' from {right_start} on the {at} plot"
        );
    }

    Ok(())
}

/// **The frequency labels never draw over each other.** The top two marks sit
/// about a tenth of the plot apart, so a docked plot has room for only one of
/// their labels while a wide one shows them all.
#[tracing::instrument(skip_all)]
pub async fn the_frequency_labels_stand_apart_docked_and_wide(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;
    driver.wait_count(RTA_PLOT, 1).await?;

    let docked = driver.find_one_by(RTA_PLOT).await?.rect().await?;

    ensure!(
        docked.width < 400.0,
        "the docked plot is {}px wide, too wide to crowd its labels",
        docked.width
    );

    driver
        .wait_until("the docked frequency labels", async || {
            let count = frequency_labels(driver).await?.len();
            Ok(count > 0 && count < 4)
        })
        .await?;

    driver.snapshot("rta-frequency-labels-docked").await?;
    labels_apart(&frequency_labels(driver).await?, "docked")?;

    driver.press_nth(RTA_FLOAT, 0).await?;
    driver.press_nth(RTA_MAXIMIZE, 0).await?;

    driver
        .wait_until("every frequency label on the wide plot", async || {
            Ok(frequency_labels(driver).await?.len() == 4)
        })
        .await?;

    driver.snapshot("rta-frequency-labels-wide").await?;
    labels_apart(&frequency_labels(driver).await?, "wide")?;

    Ok(())
}
