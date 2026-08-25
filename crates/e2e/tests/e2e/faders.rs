//! The fader: that a move stays put, and that the control is drawn to the room
//! it is given.
//!
//! `UpdateState` carries gain, mute and solo together, and the surface reads the
//! two it is not changing out of its own copy of the model. So a move that never
//! reached that copy left the next press of mute or solo restating the gain from
//! before it: the server was told to put the fader back, and did. Pressing S
//! moved the fader, which is the one thing solo is not allowed to do.

use std::time::Duration;

use e2e::prelude::*;
use tokio::time;

/// The fader on the one bus strip.
const BUS_FADER: &str = "strip[data-target-type='bus'] fader";

/// Where a fader says what it is worth.
///
/// It is a `role="slider"` rather than an `<input type="range">` now, so its
/// position is an ARIA attribute and not a DOM value — and that is the one
/// spelling there is, which is the point: what the browser suite reads is what a
/// screen reader reads.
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

    // Down a few steps from wherever it starts. Down rather than up because
    // a fader at the top of its travel has nowhere to go and the move would
    // not be a move at all.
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
///
/// The short one is chosen so the *strip* still fits: squeezed further, what
/// gives is no longer the fader but the rows above it, which stand at control
/// height and cannot be squeezed at all. That case is a `strips` that wants to
/// scroll, and is not a question about this control.
const TALL: (u32, u32) = (1280, 1100);
const SHORT: (u32, u32) = (1280, 700);

/// **A fader is drawn to the box it is in, and everything on it follows.**
///
/// It was an `<input type="range">` whose thumb was a fixed 56×28 and whose
/// scale was `notches.svg` scaled to a group pinned at exactly the height that
/// drawing was cut for. Nothing about that could answer a smaller box: the group
/// overflowed the panel and the strip's rows below it went off the bottom.
///
/// Three readings, because a fader that shrank while its thumb did not would
/// pass a check on the group alone: the box, the cap standing on it, and how
/// many marks of the scale there was room to draw.
#[tracing::instrument(skip_all)]
pub async fn a_fader_is_drawn_to_the_room_it_is_given(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.set_window_size(TALL.0, TALL.1).await?;
    driver.wait_count(BUS_FADER, 1).await?;

    // Nothing on a fader is drawn until the observer it holds has measured the
    // box, which is a frame or two after the element is there — so this is
    // waited for rather than looked at, exactly as the resize below is. The
    // element existing was the snapshot of a page still moving.
    driver
        .wait_until("the fader to be drawn on", async || {
            let drawn = measure(driver).await?;
            Ok(drawn.thumb > 0.0 && drawn.marks > 0)
        })
        .await?;

    let tall = measure(driver).await?;
    driver.snapshot("fader-tall").await?;

    driver.set_window_size(SHORT.0, SHORT.1).await?;

    // The group is laid out by the browser and re-laid by an observer the fader
    // holds, so what is waited for is the second of those having happened.
    //
    // **The thumb is among them, because the thumb is what is asserted.** The
    // height is the browser's own and lands at once; the thumb is the observer's
    // and lands a frame later (`ui::SizeWatch` reports on a frame so that a
    // component writing what it measured cannot send the observer round again).
    // Waiting on the first and asserting on the second is the race the suite
    // warns about, and it was one before that frame existed — it simply took a
    // deferred report to make it show.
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

/// The run of meters on the one bus strip, and the bars in it.
const BUS_METERS: &str = "strip[data-target-type='bus'] meters";
const BUS_BARS: &str = "strip[data-target-type='bus'] meters .meter";

/// A mono run anywhere on the desk, which is what a narrowed strip draws.
const ANY_MONO: &str = "strip meters.mono";

/// **Every meter stands together on one side of the fader, in one run.**
///
/// A stereo strip put one either side, which made the pair a frame around the
/// fader rather than a reading: two channels are read *against each other* — is
/// the left louder, has one of them died — and two bars with a fader between
/// them cannot be compared at a glance. Which side the run takes is a layout
/// decision and has moved once; that they are *together* is the rule.
///
/// Asserted as document order rather than as pixels, because that is what the
/// claim actually is: the run comes first and the fader follows it. Positions
/// would be the same claim measured through a layout engine, which is a slower
/// way to be told the same thing and a flakier one.
#[tracing::instrument(skip_all)]
pub async fn a_strips_meters_stand_together_left_of_its_fader(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // One run, holding every bar the strip has. The shipped bus is stereo, so
    // that is two.
    driver.wait_count(BUS_METERS, 1).await?;
    driver.wait_count(BUS_BARS, 2).await?;

    // And the fader is after them. `~` is the sibling combinator, so this
    // matches only where a fader follows the run inside the same group.
    driver
        .wait_count("strip[data-target-type='bus'] controls meters ~ fader", 1)
        .await?;

    Ok(())
}

/// **A mono strip's one bar is as wide as a stereo strip's two.**
///
/// With every meter on one side, a mono strip would otherwise leave the room its
/// second bar would have taken — which reads as a channel that is *missing*
/// rather than as a strip that has one. One wide bar says mono at a glance, and
/// a run of strips keeps one width whatever each of them is, so the faders
/// beside them still line up.
///
/// Measured rather than read off a class, because the width is the claim: the
/// class is how it is done and could be there while the rule that acts on it was
/// not.
#[tracing::instrument(skip_all)]
pub async fn a_mono_strip_meter_is_as_wide_as_a_stereo_pair(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // A mono port beside the shipped stereo bus, so both widths are on screen at
    // once and the comparison is between two strips of one desk.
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
    driver.wait_count(ANY_MONO, 1).await?;
    driver
        .find_one_by("[data-test='mix-edit']")
        .await?
        .click()
        .await?;

    let mono = driver.find_one_by(ANY_MONO).await?;
    let wide = px(&mono.css("width").await?);

    // The stereo run beside it: two bars and the gutter between them, which is
    // exactly what the wide one replaces.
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
        // A fader that has just settled on a different drawing replaces its
        // ladder, and a handle taken before that is stale — which is not a
        // fader with no marks on it, it is a look taken while the page was
        // still moving. Answering none puts it back through the wait that
        // asked, which is where every reading here is taken from.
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
