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
const BUS_SOLO_ACTIVE: &str = "strip[data-target-type='bus'] [data-test='solo'].active";

/// How long to watch the fader after the press. The revert this guards against
/// arrives with the server's own restate rather than with the press, so the
/// check has to outlast a round trip to mean anything.
const SETTLE: Duration = Duration::from_millis(500);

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
const BUS_MARKS: &str = "strip[data-target-type='bus'] .fader-tick";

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
const BUS_FADER_ROW: &str = "strip[data-target-type='bus'] .strip-row[data-grow='fader']";
const BUS_FILL_ROW: &str = "strip[data-target-type='bus'] .strip-row[data-grow='fill']";

/// What opens the bus strip's chain for adding, where an effect is dropped in,
/// what one lands as, and the pick that puts it there.
const BUS_FX: &str = "strip[data-target-type='bus'] [data-test='plugins']";
const BUS_GAP: &str = "strip[data-target-type='bus'] .chain.adding [data-test='plugin-drop-zone']";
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
const BUS_BARS: &str = "strip[data-target-type='bus'] meters .meter";

/// A mono run anywhere on the desk, which is what a narrowed strip draws.
const ANY_MONO: &str = "strip meters.mono";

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
