//! The routing window: **one matrix**, every source down the side against every
//! destination across the top, and the pairings the model has no route for drawn
//! and greyed rather than left out.
//!
//! Driven the way a hand drives it — unlock the surface, make the ports, open
//! the routing window and tick the crosspoint — because that is the whole of
//! what the feature is on screen. What it asserts beyond the tick is the reload:
//! everything a browser shows after an edit is its own local copy, so a test that
//! never reloads cannot tell a stored route from one that only ever existed on
//! that page.

use e2e::TestDriver;
use e2e::prelude::*;

/// The mixer's Edit toggle, and the presses that make ports while it is
/// unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const ADD_OUTPUT: &str = "[data-test='add-output']";

/// Every port strip, whichever side it is on: what a press of either button
/// above is waited for.
const PORT_STRIPS: &str = "strip[data-target-type='port']";

/// The matrix, and the crosspoints in it **by the kind of route each would
/// make** — the sections are gone, so what tells a send from a direct out is the
/// two ends the cell joins. `.on` and `.off` are the toggle's own classes, which
/// is how a made route is told from an offered one.
const MATRIX: &str = "[data-test='routing-matrix']";
const DIRECT_CELL: &str = "[data-test='routing-direct-cell'] .link-toggle";
const DIRECT_ON: &str = "[data-test='routing-direct-cell'] .link-toggle.on";
const DIRECT_OFF: &str = "[data-test='routing-direct-cell'] .link-toggle.off";
const SEND_CELL: &str = "[data-test='routing-send-cell'] .link-toggle";
const DELIVER_CELL: &str = "[data-test='routing-deliver-cell'] .link-toggle";

/// A pairing the model has no route for, which is most of the rectangle: a bus
/// into a bus, an effect's output into a detector.
const VOID_CELL: &str = "[data-test='routing-void']";

/// The press on a run's name that opens it out into its channels. Scoped by axis
/// and kind, since one thing is one press wherever it stands and a bus stands on
/// both axes.
const OPEN: &str = "[data-test='routing-open']";
const OPEN_SOURCE_PORT: &str =
    "[data-axis='from'][data-kind='port'] [data-test='routing-open']";
const OPEN_DEST_PORT: &str = "[data-axis='to'][data-kind='port'] [data-test='routing-open']";

/// Make `inputs` input ports and `outputs` output ports, leaving the surface
/// locked again afterwards.
async fn add_ports(driver: &TestDriver, inputs: usize, outputs: usize) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;

    for n in 1..=inputs {
        driver.find_one_by(ADD_INPUT).await?.click().await?;
        driver.wait_count(PORT_STRIPS, n).await?;
    }

    for n in 1..=outputs {
        driver.find_one_by(ADD_OUTPUT).await?.click().await?;
        driver.wait_count(PORT_STRIPS, inputs + n).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// One mono input against one mono output is one crosspoint of the matrix, and
/// pressing it is the whole of making a direct out.
///
/// The count is asserted as well as the state, because a direct out is now a
/// *kind* of cell rather than a matrix of its own: exactly one pairing in the
/// window joins an input port to an output port, so a rectangle that had quietly
/// started offering the same route twice would still pass an "it turned on"
/// check.
#[tracing::instrument(skip_all)]
pub async fn a_direct_out_is_one_tick_between_two_ports(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;

    // And all of it is one grid: the rows are `display: contents`, so every tick
    // in the window stands in a column that begins at the same place.
    driver.wait_count(MATRIX, 1).await?;

    // One source channel against one destination channel, and nothing
    // routed until it is pressed.
    driver.wait_count(DIRECT_CELL, 1).await?;
    driver.wait_count(DIRECT_OFF, 1).await?;

    driver.press_nth(DIRECT_CELL, 0).await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    // **And it is the server's, not the page's.** A reload is the only way
    // to ask what was actually stored; the browser that made the edit is
    // showing its own local copy until then.
    //
    // Waited for by the matrix rather than by `data-page`: that is written
    // by the *mixer*, and the routing window docks centre, so it comes back
    // in front of the mixer in the box they share and the mixer never
    // renders. The thing waited for is the thing asserted either way.
    driver.reload().await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    // Unticking the last cell is how a direct out is broken, exactly as it
    // is for a bus's own destination — there is no separate switch.
    driver.press_nth(DIRECT_CELL, 0).await?;
    driver.wait_count(DIRECT_OFF, 1).await?;

    Ok(())
}

/// Make the first `count` port strips stereo, from the edit window each strip's
/// menu opens.
async fn make_stereo(driver: &TestDriver, count: usize) -> Result<()> {
    for index in 0..count {
        driver
            .strip_menu(
                &format!("{PORT_STRIPS} [data-test='strip-menu']"),
                index,
                "config",
            )
            .await?;
        driver.choose("kind", "stereo").await?;
    }

    Ok(())
}

/// **A stereo thing is one line until it is opened, and a tick on it routes the
/// obvious way.**
///
/// Both axes were expanded a channel at a time, so a desk of stereo channels was
/// a matrix with twice as many rows and columns as it had things in it, and the
/// commonest routing there is — join these two — was four presses in a quadrant.
/// It is one press now, and what it writes is `ChannelMap::AUTO`: the natural
/// fold, which for two stereo ports is the diagonal. Opening the run afterwards
/// is how that is read back.
#[tracing::instrument(skip_all)]
pub async fn a_stereo_thing_is_one_row_until_it_is_opened(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;
    make_stereo(driver, 2).await?;

    driver.open_window("toolbar-routing").await?;

    // One row against one column, whatever either of them is carrying.
    driver.wait_count(DIRECT_CELL, 1).await?;
    driver.wait_count(DIRECT_OFF, 1).await?;

    driver.press_nth(DIRECT_CELL, 0).await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    // And it is the server's, not the page's.
    driver.reload().await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    // Opened on the source alone, the one press reads as both of its channels
    // going somewhere: the fold sends left to left and right to right.
    driver.press_nth(OPEN_SOURCE_PORT, 0).await?;
    driver.wait_count(DIRECT_CELL, 2).await?;
    driver.wait_count(DIRECT_ON, 2).await?;

    // Opened on both, it is the diagonal it always was, and the two corners it
    // does not make are there to be pressed.
    driver.press_nth(OPEN_DEST_PORT, 0).await?;
    driver.wait_count(DIRECT_CELL, 4).await?;
    driver.wait_count(DIRECT_ON, 2).await?;
    driver.wait_count(DIRECT_OFF, 2).await?;

    driver.snapshot("routing-opened").await?;

    Ok(())
}

/// A stereo port opened out is routed a channel at a time on both axes, so two
/// stereo ports meet in four crosspoints and each is its own decision.
///
/// This is what makes a direct out a *routing* rather than a connection: a left
/// input can be sent to a right output without touching the other three.
#[tracing::instrument(skip_all)]
pub async fn a_direct_out_is_routed_a_channel_at_a_time(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;
    make_stereo(driver, 2).await?;

    driver.open_window("toolbar-routing").await?;

    // Both ends opened out, which is what makes the four crosspoints exist.
    driver.press_nth(OPEN_SOURCE_PORT, 0).await?;
    driver.press_nth(OPEN_DEST_PORT, 0).await?;

    // Two by two.
    driver.wait_count(DIRECT_CELL, 4).await?;
    driver.wait_count(DIRECT_OFF, 4).await?;

    // Left in to right out, and nothing else. A pairing the natural fold does
    // not make is exactly a hard pan, which is half of what this matrix is for.
    driver.press_nth(DIRECT_CELL, 1).await?;
    driver.wait_count(DIRECT_ON, 1).await?;
    driver.wait_count(DIRECT_OFF, 3).await?;

    Ok(())
}

/// **What cannot be joined is drawn and greyed, not left out.**
///
/// A window holding one input, one output and the bus a fresh livemix comes up
/// with is two rows against two columns: the bus is a source *and* a
/// destination, and the cell where it meets itself is a pairing the model has no
/// route for. A hole there would be read as a place the eye has lost its column;
/// a greyed cell is an answer, and it carries the reason on its own `title`.
#[tracing::instrument(skip_all)]
pub async fn a_pairing_with_no_route_is_drawn_and_greyed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;

    // The input feeds the bus, the bus delivers to the output, and the input
    // reaches the output on its own.
    driver.wait_count(SEND_CELL, 1).await?;
    driver.wait_count(DELIVER_CELL, 1).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    // And the bus against itself is a cell that is not a decision.
    driver.wait_count(VOID_CELL, 1).await?;

    // Which is not a toggle at all: there is nothing in one to press.
    driver
        .wait_count(&format!("{VOID_CELL} .link-toggle"), 0)
        .await?;

    driver.snapshot("routing-matrix").await?;

    // The bus is stereo, and one press opens it on **both** axes: what is opened
    // is the thing, not the row. So the square it meets itself in grows with it.
    driver.press_nth(OPEN, 0).await?;
    driver.wait_count(VOID_CELL, 4).await?;
    driver.wait_count(SEND_CELL, 2).await?;
    driver.wait_count(DELIVER_CELL, 2).await?;

    Ok(())
}

/// The bar over the matrix: one run of toggles per side.
const FROM_PORTS: &str = "[data-test='routing-from-ports']";
const FROM_BUSES: &str = "[data-test='routing-from-buses']";
const FROM_EFFECTS: &str = "[data-test='routing-from-effects']";
const TO_PORTS: &str = "[data-test='routing-to-ports']";
const TO_BUSES: &str = "[data-test='routing-to-buses']";
const TO_EFFECTS: &str = "[data-test='routing-to-effects']";

/// **Each side of the matrix answers on its own.**
///
/// Every route in the mixer in one matrix is the whole of what the window is
/// for, and it is also the reason it can be more than a screenful: a hand
/// looking at where the inputs go has to read past every bus to find them. The
/// bar was one set of kinds answering for *both* ends of every matrix in a
/// stack, so with exactly two showing neither of them could be turned off and
/// every button was either on and disabled or off. It is two runs now, one per
/// axis, each refusing only to give up its own last kind — and a bus can be a
/// source without being a destination, which the single answer could not say at
/// all.
#[tracing::instrument(skip_all)]
pub async fn each_side_of_the_matrix_is_filtered_on_its_own(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;

    // Everything, which is what a window that has never been told otherwise
    // shows: the direct crosspoint, and both sides of the one bus a fresh
    // livemix has.
    driver.wait_count(DIRECT_CELL, 1).await?;
    driver.wait_count(SEND_CELL, 1).await?;
    driver.wait_count(DELIVER_CELL, 1).await?;

    driver.snapshot("routing-filters").await?;

    // **The bus taken off the destinations alone.** Nothing is sent into it any
    // more and it still delivers, which is the answer one set of kinds had
    // nowhere to put.
    driver.press_nth(TO_BUSES, 0).await?;
    driver.wait_count(SEND_CELL, 0).await?;
    driver.wait_count(DELIVER_CELL, 1).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    // And off the sources too, which leaves the shortest path there is.
    driver.press_nth(FROM_BUSES, 0).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    // It is the window's, not the page's: it comes back with the window.
    driver.reload().await?;
    driver.wait_count(SEND_CELL, 0).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    // A side down to its last kind refuses to give that one up: a matrix with
    // one axis is a column of names, and the way back would be this bar.
    driver.press_nth(TO_EFFECTS, 0).await?;

    driver
        .wait_until("the bar to refuse the last kind on a side", async || {
            Ok(!driver.find_one_by(TO_PORTS).await?.enabled().await?)
        })
        .await?;

    // The other side is still its own answer, and still has two to give up.
    ensure!(
        driver.find_one_by(FROM_PORTS).await?.enabled().await?,
        "one side's last kind disabled the other side's"
    );

    ensure!(
        driver.find_one_by(FROM_EFFECTS).await?.enabled().await?,
        "a side with two kinds left refused to give one up"
    );

    // And putting a kind back on the narrowed side frees its last one again.
    driver.press_nth(TO_BUSES, 0).await?;
    driver.wait_count(SEND_CELL, 1).await?;

    driver
        .wait_until("the bar to offer the kind back", async || {
            driver.find_one_by(TO_PORTS).await?.enabled().await
        })
        .await?;

    Ok(())
}

/// An effect on the axes of the matrix, and the two kinds of tick it brings.
///
/// The head over its *outputs* is what names it: every plugin has outputs, where
/// only some have a detector to be a column of.
const EFFECT: &str = "[data-test='routing-head'][data-kind='effect'][data-axis='from']";
const KEY_CELL: &str = "[data-test='routing-key-cell'] .link-toggle";
const KEY_ON: &str = "[data-test='routing-key-cell'] .link-toggle.on";
const TAP_CELL: &str = "[data-test='routing-tap-cell'] .link-toggle";
const TAP_ON: &str = "[data-test='routing-tap-cell'] .link-toggle.on";

/// **An effect is routed in the routing map, like everything else in the mixer.**
///
/// It was two grids in a window of their own — one of them keys, the other taps
/// — and neither of them routed a *channel*: a stereo strip could key a mono
/// detector and there was nowhere to say how, which is the whole of what "you
/// cannot downmix a sidechain" was. An effect stands on both axes of the one
/// matrix now: its detector is a column, and each of its outputs is a row.
#[tracing::instrument(skip_all)]
pub async fn an_effect_is_routed_in_the_matrix(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    // A compressor on the first input, which is the one effect here with a
    // detector to key.
    driver
        .press_nth("strip[data-target-type='port'] [data-test='plugins']", 0)
        .await?;
    driver
        .find_one_by("[data-test='plugin-add']")
        .await?
        .click()
        .await?;
    driver
        .press_nth(".plugin-chains.adding [data-test='plugin-drop-zone']", 0)
        .await?;
    driver
        .press_nth(
            "[data-test='plugin-pick'][data-kind='builtin:compressor']",
            0,
        )
        .await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(EFFECT, 1).await?;

    // Two inputs down the side, and the row for the strip the effect runs on is
    // not a decision: a detector reading the signal it is placed in is what it
    // reads when it is not keyed at all.
    driver.wait_count(KEY_CELL, 1).await?;
    driver.wait_count(KEY_ON, 0).await?;

    driver.press_nth(KEY_CELL, 0).await?;
    driver.wait_count(KEY_ON, 1).await?;
    driver.snapshot("routing-effect").await?;

    // And where its outputs go, which is the other kind of tick it brings.
    driver.wait_count(TAP_ON, 0).await?;
    driver.press_nth(TAP_CELL, 0).await?;
    driver.wait_count(TAP_ON, 1).await?;

    // Both are the server's, not the page's.
    driver.reload().await?;
    driver.wait_count(KEY_ON, 1).await?;
    driver.wait_count(TAP_ON, 1).await?;

    // Whether the strip carries on with what the effect produced, which is the
    // one thing about an effect here that is not a routing: it decides what the
    // *chain* reads, where the ticks are about what feeds it and what leaves
    // it. On the head beside its name, and on until somebody says otherwise.
    const IN_CHAIN: &str = "[data-test='routing-in-chain']";

    ensure!(
        driver.find_one_by(IN_CHAIN).await?.pressed().await?,
        "an effect came up already taken out of the chain it is in"
    );

    driver.press_nth(IN_CHAIN, 0).await?;

    driver
        .wait_until("the effect to be taken out of its chain", async || {
            Ok(!driver.find_one_by(IN_CHAIN).await?.pressed().await?)
        })
        .await?;

    // And it is the server's: a reload is the only way to ask what was stored.
    driver.reload().await?;

    driver
        .wait_until("the effect to come back out of its chain", async || {
            Ok(!driver.find_one_by(IN_CHAIN).await?.pressed().await?)
        })
        .await?;

    // And the bar takes it off one axis at a time, like every other kind: off
    // the sources, its outputs go and its detector stays.
    driver.press_nth(FROM_EFFECTS, 0).await?;
    driver.wait_count(EFFECT, 0).await?;
    driver.wait_count(TAP_CELL, 0).await?;
    driver.wait_count(KEY_CELL, 1).await?;

    // Which leaves the detector's column as the only place the effect is named,
    // so that is where its own controls are: they follow the one head there is.
    driver.wait_count(IN_CHAIN, 1).await?;

    driver.press_nth(TO_EFFECTS, 0).await?;
    driver.wait_count(KEY_CELL, 0).await?;
    driver.wait_count(IN_CHAIN, 0).await?;

    Ok(())
}

/// **A routing window narrowed to one effect shows that effect and nothing
/// else.**
///
/// The filter is what every press that opens the routing *through* an effect
/// asks for — the effect window's own button, a destination chip in its
/// outputs panel, the row in its matrix menu — so it is also the default view
/// arrived at from one. The way back is the titlebar's own clear, exactly as
/// for a window narrowed to a port or a bus.
///
/// What it narrows is the **axes**: the input ports stay, because they are what
/// can key it, and so do the output ports, because that is where its taps go.
/// The buses have no end in it at all and leave.
#[tracing::instrument(skip_all)]
pub async fn a_routing_window_narrows_to_one_effect(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MENU: &str = "[data-test='routing-effect-menu']";
    const ONLY: &str = "[data-test='routing-only-effect']";
    const CLEAR: &str = "[data-test='clear-filter']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    // Two effects on two strips, so narrowing has something to leave out.
    for (index, kind) in [(0, "builtin:compressor"), (1, "builtin:reverb")] {
        driver
            .press_nth(
                "strip[data-target-type='port'] [data-test='plugins']",
                index,
            )
            .await?;
        driver
            .find_one_by("[data-test='plugin-add']")
            .await?
            .click()
            .await?;
        driver
            .press_nth(".plugin-chains.adding [data-test='plugin-drop-zone']", 0)
            .await?;
        driver
            .press_nth(&format!("[data-test='plugin-pick'][data-kind='{kind}']"), 0)
            .await?;
    }

    driver.open_window("toolbar-routing").await?;

    // Everything: the direct crosspoints, both sides of the bus, and both
    // effects.
    driver.wait_count(DIRECT_CELL, 2).await?;
    driver.wait_count(SEND_CELL, 2).await?;
    driver.wait_count(EFFECT, 2).await?;

    // Which effect the first head is about, read before narrowing: the order
    // the runs come up in is the model's business, not this test's.
    const TITLE: &str = "[data-test='routing-head'][data-kind='effect'][data-axis='from'] channel";

    let first = driver
        .find_all(By::Css(TITLE))
        .await?
        .first()
        .ok_or_else(|| anyhow!("no effect to narrow to"))?
        .text()
        .await?;

    // Narrowed to that effect, the other one and both sides of the bus leave
    // the window with it.
    driver.press_nth(MENU, 0).await?;
    driver.press_nth(ONLY, 0).await?;

    driver.wait_count(EFFECT, 1).await?;
    driver.wait_count(SEND_CELL, 0).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;
    driver.wait_texts(TITLE, [first.as_str()]).await?;

    // And the titlebar's clear widens it back to the whole graph.
    driver.press_nth(CLEAR, 0).await?;
    driver.wait_count(EFFECT, 2).await?;
    driver.wait_count(SEND_CELL, 2).await?;

    Ok(())
}

/// **What an effect is wired to is the matrix; what it *does* is its own
/// window.**
///
/// One matrix has no section titles to hang a name from, so the way to that
/// window is a row of the menu behind the `⋯` on the effect's own head — the
/// same place a strip keeps everything about it that is set once and left. There
/// is one such setting: where on the source strip a key is taken from, which is
/// the third thing a key carries and the one a cell in the grid has nowhere to
/// say.
#[tracing::instrument(skip_all)]
pub async fn an_effects_own_window_and_settings_are_one_press_away(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MENU: &str = "[data-test='routing-effect-menu']";
    const TAP: &str = "[data-test='routing-key-tap']";
    const OPEN: &str = "[data-test='routing-open-effect']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 0).await?;

    driver
        .press_nth("strip[data-target-type='port'] [data-test='plugins']", 0)
        .await?;
    driver
        .find_one_by("[data-test='plugin-add']")
        .await?
        .click()
        .await?;
    driver
        .press_nth(".plugin-chains.adding [data-test='plugin-drop-zone']", 0)
        .await?;
    driver
        .press_nth(
            "[data-test='plugin-pick'][data-kind='builtin:compressor']",
            0,
        )
        .await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(EFFECT, 1).await?;

    // Unkeyed, so there is no point on a source strip to take a key from: the
    // menu says only what there is to say.
    driver.press_nth(MENU, 0).await?;
    driver.wait_count(".context-menu", 1).await?;
    driver.wait_count(TAP, 0).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(".context-menu", 0).await?;

    // Keyed off the other strip, and now there is.
    driver.press_nth(KEY_CELL, 0).await?;
    driver.wait_count(KEY_ON, 1).await?;

    driver.press_nth(MENU, 0).await?;
    driver.wait_count(TAP, 1).await?;

    // And the first row of that menu opens the effect's own window, which is
    // where what it does is set.
    driver.press_nth(OPEN, 0).await?;
    driver.wait_count("[data-test='plugin-editor']", 1).await?;

    Ok(())
}
