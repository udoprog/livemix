//! The fader: that a move stays put, and that the control is drawn to the room
//! it is given.

use std::time::Duration;

use e2e::prelude::*;
use tokio::time;

/// The fader on the one bus strip.
const BUS_FADER: &str = "strip[data-target-type='bus'] fader";

/// Where a fader says what it is worth.
const POSITION: &str = "aria-valuenow";

/// The bus strip's solo button, and the same button once it is engaged.
const BUS_SOLO: &str = "strip[data-target-type='bus'] [data-test='solo']";
const BUS_SOLO_ACTIVE: &str = "strip[data-target-type='bus'] [data-test='solo'].livemix-active";

/// How long to watch the fader after the press. The revert this guards against
/// arrives with the server's own restate rather than with the press, so the
/// check has to outlast a round trip to mean anything.
const SETTLE: Duration = Duration::from_millis(500);

#[tracing::instrument(skip_all)]
pub async fn input_trim_fills_from_unity_without_changing_unipolar_settings(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const TRIM: &str = "[data-test='config-trim-range']";
    driver.wait_page("page-mix").await?;
    driver
        .strip_menu(
            "strip[data-target-type='port'] [data-test='strip-menu']",
            0,
            "config",
        )
        .await?;
    driver.wait_count(TRIM, 1).await?;
    let trim = driver.find_one_by(TRIM).await?;
    ensure!(trim.prop("value").await? == "0", "trim starts at unity");
    ensure!(
        range_band(driver, &trim).await? == (50.0, 50.0),
        "unity must not paint half a track"
    );

    trim.send_keys("\u{e011}").await?;
    driver
        .wait_until("negative trim to fill left of unity", async || {
            Ok(range_band(driver, &trim).await? == (0.0, 50.0))
        })
        .await?;
    let below = trim.prop("value").await?.parse::<i32>()?;
    ensure!(below < 0, "the left fill accompanies a negative trim");

    trim.send_keys("\u{e010}").await?;
    driver
        .wait_until("positive trim to fill right of unity", async || {
            Ok(range_band(driver, &trim).await? == (50.0, 100.0))
        })
        .await?;
    ensure!(
        trim.prop("value").await?.parse::<i32>()? > 0,
        "the right fill accompanies a positive trim"
    );
    let mut gradient = driver
        .computed(&trim, "::-moz-range-track", "background-image")
        .await?;
    let native_progress = gradient.contains("linear-gradient");
    if !native_progress {
        gradient = driver
            .computed(&trim, "::-webkit-slider-runnable-track", "background-image")
            .await?;
    }
    ensure!(
        gradient.contains("linear-gradient"),
        "the native track must draw the bipolar fill: {gradient}"
    );
    if native_progress {
        ensure!(
            driver
                .computed(&trim, "::-moz-range-progress", "background-color")
                .await?
                == "rgba(0, 0, 0, 0)",
            "native minimum-anchored progress must not cover the bipolar band"
        );
    }
    driver
        .find_one_by(&format!("{TRIM} + button"))
        .await?
        .click()
        .await?;
    driver
        .wait_until("reset to clear the trim fill", async || {
            Ok(range_band(driver, &trim).await? == (50.0, 50.0))
        })
        .await?;

    driver.open_window("toolbar-settings").await?;
    driver.choose("settings-tab", "solo").await?;
    let level = driver.find_one_by("[data-test='solo-level']").await?;
    ensure!(
        !level
            .attr("class")
            .await?
            .split_whitespace()
            .any(|class| class == "livemix-bipolar")
    );
    let from = driver.computed(&level, "", "--range-from").await?;
    ensure!(
        from.is_empty() || from == "0%",
        "a one-sided setting fills from somewhere other than its minimum: {from}"
    );
    if native_progress {
        let progress = driver
            .computed(&level, "::-moz-range-progress", "background-color")
            .await?;
        ensure!(
            !progress.is_empty() && progress != "rgba(0, 0, 0, 0)",
            "listening level retains minimum-anchored progress even with signed dB bounds"
        );
    }
    level.send_keys("\u{e011}").await?;
    driver
        .wait_until(
            "minimum-anchored level to reach its lower bound",
            async || Ok(level.prop("value").await? == level.attr("min").await?),
        )
        .await?;
    level.send_keys("\u{e010}").await?;
    driver
        .wait_until(
            "minimum-anchored level to reach its upper bound",
            async || Ok(level.prop("value").await? == level.attr("max").await?),
        )
        .await?;
    Ok(())
}

/// **An output's calibration is an output-only setting, and the server owns
/// its value.** Page reload drops the browser's optimistic copy; restarting the
/// server also makes the database restate it, so both checks distinguish the
/// request path and persistence writer from a control that only moved locally.
#[tracing::instrument(skip_all)]
pub async fn output_gain_reaches_the_server_and_survives_reload(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const OUTPUT_GAIN: &str = "[data-test='config-output-gain-range']";
    const CONFIG: &str = "[data-window='config']";

    driver.wait_page("page-mix").await?;
    driver.wait_count(PORT_MENU, 5).await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(OUTPUT_GAIN, 0).await?;
    driver.close_window(CONFIG).await?;

    driver.strip_menu(PORT_MENU, 4, "config").await?;
    driver.wait_count(OUTPUT_GAIN, 1).await?;
    let gain = driver.find_one_by(OUTPUT_GAIN).await?;
    gain.send_keys("\u{e010}").await?;
    let stored = gain.prop("value").await?;
    ensure!(stored != "0", "the output gain did not leave unity");

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.strip_menu(PORT_MENU, 4, "config").await?;
    driver
        .wait_until(
            "the server to restate output gain after reload",
            async || Ok(driver.find_one_by(OUTPUT_GAIN).await?.prop("value").await? == stored),
        )
        .await?;

    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.strip_menu(PORT_MENU, 4, "config").await?;
    driver
        .wait_until(
            "the stored output gain to survive server restart",
            async || Ok(driver.find_one_by(OUTPUT_GAIN).await?.prop("value").await? == stored),
        )
        .await?;
    Ok(())
}

async fn range_band(driver: &TestDriver, range: &e2e::TestElement) -> Result<(f64, f64)> {
    let from = driver.computed(range, "", "--range-from").await?;
    let to = driver.computed(range, "", "--range-to").await?;
    Ok((
        from.trim_end_matches('%').parse()?,
        to.trim_end_matches('%').parse()?,
    ))
}

#[tracing::instrument(skip_all)]
pub async fn solo_does_not_move_the_fader(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let fader = driver.find_one_by(BUS_FADER).await?;
    let before = fader.attr(POSITION).await?;

    fader.send_keys(&"\u{e015}".repeat(5)).await?;

    let moved = fader.attr(POSITION).await?;
    ensure!(moved != before, "fader did not move: still {before}");

    driver.find_one_by(BUS_SOLO).await?.click().await?;
    driver.wait_count(BUS_SOLO_ACTIVE, 1).await?;

    let deadline = time::Instant::now() + SETTLE;

    while time::Instant::now() < deadline {
        let now = fader.attr(POSITION).await?;

        ensure!(
            now == moved,
            "solo moved the fader from {moved} to {now} (it was {before} before the move)"
        );

        time::sleep(Duration::from_millis(25)).await;
    }

    Ok(())
}

/// The cap on the fader, and the ladder beside it.
const BUS_THUMB: &str = "strip[data-target-type='bus'] fader-thumb";

/// The ladder is two stroked paths rather than a box per mark, so how many marks
/// were drawn is counted in the drawing: one `M` per mark, which is what a
/// subpath is. The *drawing* is the thing being asked about either way — an
/// attribute counting them for the sake of a test would be scaffolding, and one
/// that could disagree with what is on screen.
const BUS_MARKS: &str = "strip[data-target-type='bus'] .livemix-fader-tick";

/// Two window heights far enough apart that the group has to give something up
/// between them. The mixer's fader asks for four hundred pixels and holds it
/// while there is room; the short case is a panel that has not got it, which is
/// what the whole control was rebuilt for — everything below a fader was cut off
/// by a panel shorter than the artwork it was drawn from.
const TALL: (u32, u32) = (1280, 1100);
const SHORT: (u32, u32) = (1280, 700);

/// **A fader is drawn to the box it is in, and everything on it follows.**
#[tracing::instrument(skip_all)]
pub async fn a_fader_is_drawn_to_the_room_it_is_given(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.set_window_size(TALL.0, TALL.1).await?;
    driver.wait_count(BUS_FADER, 1).await?;

    driver
        .wait_until("the fader to be drawn on", async || {
            let drawn = measure(driver).await?;
            Ok(drawn.thumb > 0.0 && drawn.marks > 0)
        })
        .await?;

    let tall = measure(driver).await?;
    driver.snapshot("fader-tall").await?;

    driver.set_window_size(SHORT.0, SHORT.1).await?;

    driver
        .wait_until(
            "the fader to give up its height and redraw its scale",
            async || {
                let drawn = measure(driver).await?;
                Ok(drawn.height < tall.height && drawn.marks > 0 && drawn.thumb < tall.thumb)
            },
        )
        .await?;

    let short = measure(driver).await?;
    driver.snapshot("fader-short").await?;

    ensure!(
        short.thumb < tall.thumb,
        "the fader lost {:.0}px of height and its thumb kept all {:.0} of its own",
        tall.height - short.height,
        tall.thumb
    );

    ensure!(
        short.marks < tall.marks,
        "the scale drew all {} of its marks into {:.0}px, having wanted {:.0}px for them",
        tall.marks,
        short.height,
        tall.height
    );

    Ok(())
}

/// The two rows a strip's spare height is decided between: the one the fader
/// stands in, and the one the plugin chain fills.
const BUS_FADER_ROW: &str = "strip[data-target-type='bus'] .livemix-strip-row[data-grow='fader']";
const BUS_FILL_ROW: &str = "strip[data-target-type='bus'] .livemix-strip-row[data-grow='fill']";

/// What opens the bus strip's chain for adding, where an effect is dropped in,
/// what one lands as, and the pick that puts it there.
const BUS_FX: &str = "strip[data-target-type='bus'] [data-test='plugins']";
const BUS_GAP: &str =
    "strip[data-target-type='bus'] .livemix-chain.livemix-adding [data-test='plugin-drop-zone']";
const BUS_SLOT: &str = "strip[data-target-type='bus'] [data-test='plugin-slot']";
const EQ_PICK: &str = "[data-test='plugin-pick'][data-kind='builtin:eq']";

/// Two window heights that both leave the fader more room than it asks for, so
/// the only thing either can answer is where the difference between them went.
const ROOMY: (u32, u32) = (1280, 1100);
const ROOMIER: (u32, u32) = (1280, 1500);

/// How many effects to put in the chain: enough that the rail is plainly longer
/// than it was, and few enough that it still asks for less room than the chain
/// has already been given.
const EFFECTS: usize = 3;

/// **The room a strip has over what it needs is the chain's, and what is in the
/// chain does not come out of the fader.** Both halves have been the wrong way
/// round: the fader growing instead leaves an empty chain one slot tall with
/// nowhere to drop an effect, and a chain that takes its height from the fader
/// shortens the fader every time an effect is added to it.
#[tracing::instrument(skip_all)]
pub async fn the_chain_takes_the_spare_height_and_not_the_fader(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.set_window_size(ROOMY.0, ROOMY.1).await?;
    driver.wait_count(BUS_FILL_ROW, 1).await?;

    let roomy = rows(driver).await?;

    driver.set_window_size(ROOMIER.0, ROOMIER.1).await?;

    driver
        .wait_until("the strip to answer the taller window", async || {
            let now = rows(driver).await?;
            Ok(now.fader != roomy.fader || now.fill != roomy.fill)
        })
        .await?;

    let roomier = rows(driver).await?;

    let added = f64::from(ROOMIER.1 - ROOMY.1);
    let to_chain = roomier.fill - roomy.fill;
    let to_fader = roomier.fader - roomy.fader;

    ensure!(
        to_chain > added / 2.0,
        "the chain took {to_chain:.0}px of the {added:.0}px the window grew by"
    );

    ensure!(
        to_fader < to_chain / 4.0,
        "the fader grew by {to_fader:.0}px while the chain grew by {to_chain:.0}px"
    );

    let before = rows(driver).await?;

    driver.find_one_by(BUS_FX).await?.click().await?;

    for placed in 0..EFFECTS {
        driver.wait_count(BUS_GAP, placed + 2).await?;
        driver.press_nth(BUS_GAP, 0).await?;
        driver.wait_count(EQ_PICK, 1).await?;
        driver.find_one_by(EQ_PICK).await?.click().await?;
        driver.wait_count(BUS_SLOT, placed + 1).await?;
    }

    let after = rows(driver).await?;
    driver.snapshot("fader-beside-a-filled-chain").await?;

    ensure!(
        (after.fader - before.fader).abs() < 2.0,
        "{EFFECTS} effects in the chain moved the fader from {:.0}px to {:.0}px",
        before.fader,
        after.fader
    );

    Ok(())
}

/// **A short strip's filled chain stays usable.** While it is arranged the
/// chain grows and the mixer scrolls to its last slot; put away, it scrolls
/// in its own box and leaves the rows below it in line with the other strips.
#[tracing::instrument(skip_all)]
pub async fn short_strips_keep_a_usable_plugin_rail(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    add_rail_strips(driver).await?;

    for height in [TALL.1, SHORT.1] {
        driver.set_window_size(TALL.0, height).await?;
        rail_floors(driver).await?;
        shared_rows_in_line(driver, &format!("at window height {height}")).await?;
    }

    driver.find_one_by(BUS_FX).await?.click().await?;
    driver.wait_count(BUS_GAP, 2).await?;
    driver
        .wait_until(
            "empty rail must offer reachable insertion gaps",
            async || {
                for gap in driver.find_all(By::Css(BUS_GAP)).await? {
                    if gap.rect().await?.height < 14.0 {
                        return Ok(false);
                    }
                }

                Ok(true)
            },
        )
        .await?;
    for placed in 0..8 {
        driver.wait_count(BUS_GAP, placed + 2).await?;
        driver.press_nth(BUS_GAP, 0).await?;
        driver.wait_count(EQ_PICK, 1).await?;
        driver.find_one_by(EQ_PICK).await?.click().await?;
        driver.wait_count(BUS_SLOT, placed + 1).await?;
    }

    let groups = driver.find_one_by(".livemix-groups").await?;
    let slots = driver.find_all(By::Css(BUS_SLOT)).await?;
    let last = slots.last().context("last plugin")?;
    last.scroll_into_view().await?;
    inside_vertically(last, &groups).await?;

    driver.find_one_by(BUS_FX).await?.click().await?;
    driver
        .wait_count(
            "strip[data-target-type='bus'] .livemix-chain.livemix-adding",
            0,
        )
        .await?;

    let rail = driver
        .find_one_by("strip[data-target-type='bus'] .livemix-chain")
        .await?;
    ensure!(
        extent(&rail, "scrollHeight").await? > extent(&rail, "clientHeight").await? + 1.0,
        "the filled short rail must have actual scrollable content"
    );
    shared_rows_in_line(driver, "beside a filled rail at rest").await?;
    let slots = driver.find_all(By::Css(BUS_SLOT)).await?;
    let last = slots.last().context("last plugin")?;
    last.scroll_into_view().await?;
    ensure!(extent(&rail, "scrollTop").await? > 0.0);
    inside_vertically(last, &rail).await?;
    last.click().await?;
    driver.wait_count("[data-test='plugin-editor']", 1).await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn very_short_strips_scroll_to_optional_bottom_controls(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const LAYOUT: &str = "[data-test='config-layout']";
    const TRIM: &str = "strip[data-target-type='port'] rotary";
    add_rail_strips(driver).await?;
    driver.set_window_size(TALL.0, TALL.1).await?;
    driver
        .strip_menu(
            "strip[data-target-type='port'] [data-test='strip-menu']",
            0,
            "config",
        )
        .await?;
    driver
        .wait_count(&format!("{LAYOUT} [data-test='layout-cell']"), 6)
        .await?;
    driver
        .press_nth(&format!("{LAYOUT} [data-test='layout-add-row']"), 0)
        .await?;
    driver
        .wait_count(&format!("{LAYOUT} [data-test='layout-cell']"), 7)
        .await?;
    driver
        .press_nth(&format!("{LAYOUT} [data-test='layout-cell']"), 6)
        .await?;
    driver
        .press_nth("[data-test='select-option'][data-choice='trim']", 0)
        .await?;
    driver.wait_count(TRIM, 1).await?;
    driver
        .close_window(By::XPath(
            "//*[@data-window][.//*[@data-test='config-layout']]",
        ))
        .await?;

    let trim = driver.find_one_by(TRIM).await?;
    let groups = driver.find_one_by(".livemix-groups").await?;
    inside_vertically(&trim, &groups).await?;
    driver.set_window_size(TALL.0, 450).await?;
    driver
        .wait_until("the short mixer to expose vertical scrolling", async || {
            Ok(extent(&groups, "scrollHeight").await?
                > extent(&groups, "clientHeight").await? + 1.0)
        })
        .await?;
    rail_floors(driver).await?;

    trim.scroll_into_view().await?;
    ensure!(extent(&groups, "scrollTop").await? > 0.0);
    inside_vertically(&trim, &groups).await?;
    let before = trim.attr("title").await?;
    trim.drag_by(0, -20).await?;
    driver.drop_held().await?;
    driver
        .wait_until("the reachable trim to answer a pointer drag", async || {
            Ok(trim.attr("title").await? != before)
        })
        .await?;
    Ok(())
}

async fn add_rail_strips(driver: &mut TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver
        .find_one_by("[data-test='mix-edit']")
        .await?
        .click()
        .await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .context_click()
        .await?;
    driver
        .find_one_by("[data-test='add-signal-midi']")
        .await?
        .click()
        .await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver.press_nth("[data-test='add-dca']", 0).await?;
    driver.wait_count("strip", 5).await?;
    driver
        .find_one_by("[data-test='mix-edit']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("strip .livemix-chain.livemix-empty", 1)
        .await?;
    driver
        .wait_count(
            "strip .livemix-chain.livemix-empty [data-test='plugin-drop-zone']",
            0,
        )
        .await?;
    Ok(())
}

/// Fail unless every strip's mute and readouts stand at one height, saying
/// `when`.
async fn shared_rows_in_line(driver: &TestDriver, when: &str) -> Result<()> {
    for selector in ["[data-test='mute']", "[data-test='readouts']"] {
        let elements = driver
            .find_all(By::Css(&format!("strip {selector}")))
            .await?;
        ensure!(elements.len() == 5, "every strip retains {selector}");
        let first = elements[0].rect().await?;
        for element in &elements[1..] {
            let rect = element.rect().await?;
            ensure!(
                (rect.y - first.y).abs() < 2.0,
                "{selector} lost alignment {when}: {} versus {}",
                rect.y,
                first.y
            );
        }
    }
    Ok(())
}

async fn rail_floors(driver: &TestDriver) -> Result<()> {
    let rails = driver.find_all(By::Css("strip .livemix-chain")).await?;
    ensure!(rails.len() == 5);
    for rail in rails {
        ensure!(
            rail.rect().await?.height >= 48.0,
            "every rail retains its usable floor"
        );
    }
    for row in driver
        .find_all(By::Css("strip .livemix-strip-row[data-grow='fill']"))
        .await?
    {
        ensure!(
            row.rect().await?.height >= 80.0,
            "the fill row reserves header and rail height"
        );
    }
    Ok(())
}

async fn extent(element: &e2e::TestElement, property: &str) -> Result<f64> {
    Ok(element.prop(property).await?.parse()?)
}

async fn inside_vertically(element: &e2e::TestElement, viewport: &e2e::TestElement) -> Result<()> {
    let element = element.rect().await?;
    let viewport = viewport.rect().await?;
    ensure!(
        element.y >= viewport.y - 1.0
            && element.y + element.height <= viewport.y + viewport.height + 1.0,
        "the complete control must be reachable inside its scrolling viewport: {element:?} in {viewport:?}"
    );
    Ok(())
}

/// What the two rows are standing at.
#[derive(Debug)]
struct Rows {
    fader: f64,
    fill: f64,
}

async fn rows(driver: &TestDriver) -> Result<Rows> {
    let fader = px(&driver
        .find_one_by(BUS_FADER_ROW)
        .await?
        .css("height")
        .await?);
    let fill = px(&driver
        .find_one_by(BUS_FILL_ROW)
        .await?
        .css("height")
        .await?);
    Ok(Rows { fader, fill })
}

/// The run of meters on the one bus strip, and the bars in it.
const BUS_METERS: &str = "strip[data-target-type='bus'] meters";
const BUS_BARS: &str = "strip[data-target-type='bus'] meters .livemix-meter";

/// A mono run anywhere on the desk, which is what a narrowed strip draws.
const ANY_MONO: &str = "strip meters.livemix-mono";

/// **Every meter stands together on one side of the fader, in one run.**
#[tracing::instrument(skip_all)]
pub async fn a_strips_meters_stand_together_left_of_its_fader(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_count(BUS_METERS, 1).await?;
    driver.wait_count(BUS_BARS, 2).await?;

    driver
        .wait_count("strip[data-target-type='bus'] controls meters ~ fader", 1)
        .await?;

    Ok(())
}

/// **A mono strip's one bar is as wide as a stereo strip's two.**
#[tracing::instrument(skip_all)]
pub async fn a_mono_strip_meter_is_as_wide_as_a_stereo_pair(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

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
        .strip_menu(
            "strip[data-target-type='port'] [data-test='strip-menu']",
            0,
            "config",
        )
        .await?;
    driver.choose("kind", "mono").await?;
    driver.close_menu().await?;

    driver.wait_count(ANY_MONO, 1).await?;

    let mono = driver.find_one_by(ANY_MONO).await?;
    let wide = px(&mono.css("width").await?);

    let stereo = px(&driver.find_one_by(BUS_METERS).await?.css("width").await?);

    ensure!(
        (wide - stereo).abs() < 1.0,
        "a mono run is {wide}px where a stereo run is {stereo}px; they have to \
         be one width or a desk of strips is ragged"
    );

    Ok(())
}

/// What one fader is drawn at.
#[derive(Debug)]
struct Drawn {
    height: f64,
    thumb: f64,
    marks: usize,
}

/// The *computed* heights, not the styles the component wrote: the question is
/// whether the browser arrived where the arithmetic meant it to.
async fn measure(driver: &TestDriver) -> Result<Drawn> {
    let height = px(&driver.find_one_by(BUS_FADER).await?.css("height").await?);
    let thumb = px(&driver.find_one_by(BUS_THUMB).await?.css("height").await?);

    let mut marks = 0;

    for path in driver.find_all(By::Css(BUS_MARKS)).await? {
        let Ok(d) = path.attr("d").await else {
            return Ok(Drawn {
                height,
                thumb,
                marks: 0,
            });
        };

        marks += d.matches('M').count();
    }

    Ok(Drawn {
        height,
        thumb,
        marks,
    })
}

/// A computed length, which is always in pixels and always has the unit on it.
fn px(value: &str) -> f64 {
    value.trim_end_matches("px").parse().unwrap_or_default()
}

/// The gain reading on the one bus strip, as the readout it is and as the field
/// its menu makes of it. Both wear the same mark, because they are the same
/// reading in two states; the element says which state.
const BUS_POSITION: &str = "strip[data-target-type='bus'] readout[data-test='position']";
const BUS_GAIN_FIELD: &str = "strip[data-target-type='bus'] .livemix-value-field";

/// The row the reading's own menu offers, and a row only the strip's own menu
/// has. Which of the two is standing says whose menu the right button opened.
const GAIN_MENU_ROW: &str = "[data-test='value-field-open']";
const STRIP_MENU_ROW: &str = "[data-test='config']";

/// `End` as WebDriver spells it. The top of the travel is where a test can start
/// from and name what it started at, which a press on the track is not.
const END_KEY: &str = "\u{e010}";

/// How long the snap to unity is given, counted from where the press was let
/// go. This is the whole point of the arrangement: the reading used to hold its
/// press back for four tenths of a second in case a second one was coming, so a
/// budget well inside that window is a claim no deferred press can meet.
const SNAP_BUDGET: Duration = Duration::from_millis(150);

/// Open the gain reading as a field through its pointer menu,
/// and the row behind it.
async fn open_gain_field(driver: &TestDriver) -> Result<()> {
    driver
        .find_one_by(BUS_POSITION)
        .await?
        .context_click()
        .await?;
    driver.wait_count(GAIN_MENU_ROW, 1).await?;
    driver.press_nth(GAIN_MENU_ROW, 0).await?;
    driver.wait_count(BUS_GAIN_FIELD, 1).await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn the_gain_readings_keyboard_menu_preserves_its_unity_press(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    for context_key in [false, true] {
        driver
            .find_one_by(BUS_FADER)
            .await?
            .send_keys(END_KEY)
            .await?;
        driver.wait_texts(BUS_POSITION, ["12.0"]).await?;
        let before = driver.find_one_by(BUS_FADER).await?.attr(POSITION).await?;
        if context_key {
            driver.press_key_on(BUS_POSITION, "ContextMenu").await?;
        } else {
            driver
                .find_one_by(BUS_POSITION)
                .await?
                .send_keys("\u{e008}\u{e03a}\u{e000}")
                .await?;
        }
        driver.wait_count(GAIN_MENU_ROW, 1).await?;
        let anchor = driver.find_one_by(BUS_POSITION).await?.rect().await?;
        let menu = driver
            .find_one_by(".livemix-context-catcher > menu")
            .await?
            .rect()
            .await?;
        ensure!(
            (menu.y - (anchor.y + anchor.height)).abs() < 12.0,
            "keyboard menu must open below its reading, not below the delegated event root"
        );
        ensure!(
            driver.find_one_by(BUS_FADER).await?.attr(POSITION).await? == before,
            "opening the keyboard menu must not snap to unity"
        );
        driver.wait_count(STRIP_MENU_ROW, 0).await?;
        driver.press_key(Key::Down).await?;
        driver.press_key(Key::Enter).await?;
        driver.wait_count(BUS_GAIN_FIELD, 1).await?;
        driver
            .find_one_by(BUS_GAIN_FIELD)
            .await?
            .send_keys("-6\u{e007}")
            .await?;
        driver.wait_texts(BUS_POSITION, ["-6.0"]).await?;
        ensure!(
            driver.find_one_by(BUS_FADER).await?.attr(POSITION).await? != before,
            "the typed value reaches the fader"
        );
    }

    for key in ["\u{e007}", " "] {
        driver
            .find_one_by(BUS_FADER)
            .await?
            .send_keys(END_KEY)
            .await?;
        driver.wait_texts(BUS_POSITION, ["12.0"]).await?;
        driver
            .find_one_by(BUS_POSITION)
            .await?
            .send_keys(key)
            .await?;
        let deadline = time::Instant::now() + SNAP_BUDGET;
        let mut reading = driver.find_one_by(BUS_POSITION).await?.text().await?;
        while reading.trim() != "0.0" && time::Instant::now() < deadline {
            time::sleep(Duration::from_millis(5)).await;
            reading = driver.find_one_by(BUS_POSITION).await?.text().await?;
        }
        ensure!(
            reading.trim() == "0.0",
            "{key:?} no longer snaps immediately"
        );
        driver.wait_count(GAIN_MENU_ROW, 0).await?;
        driver.wait_count(BUS_GAIN_FIELD, 0).await?;
    }
    open_gain_field(driver).await?;
    driver
        .find_one_by(BUS_GAIN_FIELD)
        .await?
        .send_keys("\u{e00c}")
        .await?;
    driver.wait_texts(BUS_POSITION, ["0.0"]).await?;
    Ok(())
}

/// **A press on the gain reading returns the fader to unity, now.** This is the
/// fastest thing on the desk to reach for, and it is what the reading is
/// pressable for; a snap that lands four tenths of a second after the finger is
/// a different gesture from the one a hand asked for. Nothing at the moment of a
/// press can say whether a second one is coming, so the only way to keep this
/// promise is for no gesture on this reading to be built on a second press.
#[tracing::instrument(skip_all)]
pub async fn the_gain_reading_snaps_to_unity_under_the_finger(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver
        .find_one_by(BUS_FADER)
        .await?
        .send_keys(END_KEY)
        .await?;

    driver.wait_texts(BUS_POSITION, ["12.0"]).await?;

    let top = driver.find_one_by(BUS_FADER).await?.attr(POSITION).await?;

    driver.find_one_by(BUS_POSITION).await?.click().await?;

    let pressed = time::Instant::now();
    let deadline = pressed + SNAP_BUDGET;
    let mut reading = driver.find_one_by(BUS_POSITION).await?.text().await?;

    while reading.trim() != "0.0" && time::Instant::now() < deadline {
        time::sleep(Duration::from_millis(5)).await;
        reading = driver.find_one_by(BUS_POSITION).await?.text().await?;
    }

    ensure!(
        reading.trim() == "0.0",
        "the reading still said {reading:?} {:?} after the press; a snap this late \
         is a press being held back to see whether a second one is coming",
        pressed.elapsed()
    );

    let moved = driver.find_one_by(BUS_FADER).await?.attr(POSITION).await?;

    ensure!(
        moved != top,
        "the reading says unity but the fader never left {top}"
    );

    ensure!(
        driver.find_all(By::Css(BUS_GAIN_FIELD)).await?.is_empty(),
        "a single press opened the field as well as snapping to unity"
    );

    Ok(())
}

/// **The reading's own menu is the reading's, and the strip's is the strip's.**
/// The gain reading sits inside a strip that has a menu of its own, so a right
/// button that opened both would put the typing row at the bottom of a menu it
/// has nothing to do with — and leave two menus standing over one press.
#[tracing::instrument(skip_all)]
pub async fn the_gain_readings_menu_is_not_the_strips(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver
        .find_one_by(BUS_POSITION)
        .await?
        .context_click()
        .await?;

    driver.wait_count(GAIN_MENU_ROW, 1).await?;

    driver.snapshot("strip-gain-menu").await?;

    ensure!(
        driver.find_all(By::Css(STRIP_MENU_ROW)).await?.is_empty(),
        "the strip's own menu opened under the reading's"
    );

    driver.wait_count(".livemix-context-catcher", 1).await?;

    driver.close_menu().await?;
    driver.wait_count(GAIN_MENU_ROW, 0).await?;

    Ok(())
}

/// **A fader's level can be said outright.** Pointing is only ever as exact as a
/// hand and twelve hundred steps allow; the reading's own menu opens it as a
/// field, and what is typed is read back through the decibels the reading is
/// printed in — bare, or with the unit the column head leaves off.
///
/// **The door is the right button because the press already means something.** A
/// press on this reading returns the fader to unity and goes on doing so, under
/// the finger; opening the field must not move the fader on the way, which would
/// leave a hand typing over a reading of `0.0` on a fader nobody asked to move.
#[tracing::instrument(skip_all)]
pub async fn a_typed_gain_is_the_level_the_fader_takes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver
        .find_one_by(BUS_FADER)
        .await?
        .send_keys(END_KEY)
        .await?;

    driver.wait_texts(BUS_POSITION, ["12.0"]).await?;

    let top = driver.find_one_by(BUS_FADER).await?.attr(POSITION).await?;

    driver.snapshot("strip-gain-readout").await?;

    open_gain_field(driver).await?;

    ensure!(
        driver.find_one_by(BUS_GAIN_FIELD).await?.value().await? == "12.0",
        "the field opened holding {:?} rather than what the readout read",
        driver.find_one_by(BUS_GAIN_FIELD).await?.value().await?
    );

    driver.snapshot("strip-gain-field").await?;

    let now = driver.find_one_by(BUS_FADER).await?.attr(POSITION).await?;

    ensure!(
        now == top,
        "opening the field took the fader from {top} to {now}"
    );

    driver
        .find_one_by(BUS_GAIN_FIELD)
        .await?
        .send_keys("-3.5")
        .await?;

    driver.press_key(Key::Enter).await?;

    driver.wait_count(BUS_GAIN_FIELD, 0).await?;
    driver.wait_texts(BUS_POSITION, ["-3.5"]).await?;

    let moved = driver.find_one_by(BUS_FADER).await?.attr(POSITION).await?;

    ensure!(
        moved != top,
        "the readout says -3.5 but the fader never left {top}"
    );

    // Past the end is the end, exactly as a drag past the travel is, and the
    // unit is taken because a hand types back what it read even where the
    // readout leaves the unit to the scale beside it.
    open_gain_field(driver).await?;

    driver
        .find_one_by(BUS_GAIN_FIELD)
        .await?
        .send_keys("99 dB")
        .await?;

    driver.press_key(Key::Enter).await?;

    driver.wait_texts(BUS_POSITION, ["12.0"]).await?;

    let fader = driver.find_one_by(BUS_FADER).await?;

    ensure!(
        fader.attr(POSITION).await? == fader.attr("aria-valuemax").await?,
        "a level past the top of the travel left the fader short of it"
    );

    // And the press the field never took still means what it always did.
    driver.find_one_by(BUS_POSITION).await?.click().await?;

    driver.wait_texts(BUS_POSITION, ["0.0"]).await?;
    driver.wait_count(BUS_GAIN_FIELD, 0).await?;

    Ok(())
}

/// **A level the fader cannot read at all is marked and not taken**, and leaving
/// it standing puts the reading back. Escape is the other way out, and neither
/// moves the fader.
///
/// **The field holds the keyboard while it is open.** The space in the middle of
/// what is typed here is the transport's play key, and the transport's own
/// listener takes that press away from the page when it answers for it; an open
/// field is a press the page does not get to answer.
#[tracing::instrument(skip_all)]
pub async fn a_gain_the_fader_cannot_read_is_marked_and_refused(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver
        .find_one_by(BUS_FADER)
        .await?
        .send_keys(END_KEY)
        .await?;

    driver.wait_texts(BUS_POSITION, ["12.0"]).await?;

    let top = driver.find_one_by(BUS_FADER).await?.attr(POSITION).await?;

    open_gain_field(driver).await?;

    driver
        .find_one_by(BUS_GAIN_FIELD)
        .await?
        .send_keys("5 ms")
        .await?;

    ensure!(
        driver.find_one_by(BUS_GAIN_FIELD).await?.value().await? == "5 ms",
        "the field holds {:?}; the transport answered for a key typed into it",
        driver.find_one_by(BUS_GAIN_FIELD).await?.value().await?
    );

    driver
        .wait_until(
            "the field to say it cannot read what it holds",
            async || {
                Ok(driver
                    .find_one_by(BUS_GAIN_FIELD)
                    .await?
                    .attr("aria-invalid")
                    .await?
                    == "true")
            },
        )
        .await?;

    ensure!(
        driver
            .find_one_by(BUS_GAIN_FIELD)
            .await?
            .attr("class")
            .await?
            .contains("livemix-invalid"),
        "the field is not wearing the mark every other field in the desk wears"
    );

    driver.snapshot("strip-gain-field-invalid").await?;

    driver.press_key(Key::Enter).await?;
    driver.wait_count(BUS_GAIN_FIELD, 1).await?;

    driver.press_key(Key::Tab).await?;

    driver.wait_count(BUS_GAIN_FIELD, 0).await?;
    driver.wait_texts(BUS_POSITION, ["12.0"]).await?;

    ensure!(
        driver.find_one_by(BUS_FADER).await?.attr(POSITION).await? == top,
        "the fader moved for a level nothing could read"
    );

    // Escape is the way out of a number half typed, and it leaves the fader
    // exactly where the hand found it.
    open_gain_field(driver).await?;

    driver
        .find_one_by(BUS_GAIN_FIELD)
        .await?
        .send_keys("-20.0")
        .await?;

    driver.press_key(Key::Escape).await?;

    driver.wait_count(BUS_GAIN_FIELD, 0).await?;
    driver.wait_texts(BUS_POSITION, ["12.0"]).await?;

    ensure!(
        driver.find_one_by(BUS_FADER).await?.attr(POSITION).await? == top,
        "a level typed and given up on moved the fader anyway"
    );

    Ok(())
}
