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

/// What stands where the grid would be when an axis has nothing on it: a route
/// is a pairing, so a side emptied by the bar has no crosspoints to offer.
const EMPTY: &str = "[data-test='routing-empty']";

/// The press on a run's name that opens it out into its channels. Scoped by axis
/// and kind, since one thing is one press wherever it stands and a bus stands on
/// both axes.
const OPEN: &str = "[data-test='routing-open']";
const OPEN_SOURCE_PORT: &str = "[data-axis='from'][data-kind='port'] [data-test='routing-open']";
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

/// **How far a matrix has been unfolded is the session's, not the page's.**
///
/// It was the component's alone, which is two things wrong at once: a stereo bus
/// opened on one screen stayed collapsed on the screen beside it, and closing
/// the window forgot the lot. It is on the window's own row now, beside the
/// kinds the bar decides, so a reload — the only way to ask what the *server*
/// holds — brings the window back opened exactly as far as it was left.
#[tracing::instrument(skip_all)]
pub async fn what_the_matrix_has_opened_out_is_the_sessions(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;
    make_stereo(driver, 2).await?;

    driver.open_window("toolbar-routing").await?;

    // One row against one column until either end is opened out.
    driver.wait_count(DIRECT_CELL, 1).await?;

    driver.press_nth(OPEN_SOURCE_PORT, 0).await?;
    driver.press_nth(OPEN_DEST_PORT, 0).await?;
    driver.wait_count(DIRECT_CELL, 4).await?;

    driver.reload().await?;
    driver.wait_count(DIRECT_CELL, 4).await?;

    // And putting them back is stored too: a window that only ever remembered
    // being opened would be one that could not be tidied.
    driver.press_nth(OPEN_SOURCE_PORT, 0).await?;
    driver.press_nth(OPEN_DEST_PORT, 0).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    driver.reload().await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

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

    // **The surfaces off both axes first**, because this test counts voids
    // exactly and every session seeds a surface: a surface's line is voided
    // against everything but a MIDI port, so leaving it on would add squares
    // that have nothing to do with the rule being measured here.
    driver.press_nth(FROM_CONTROL, 0).await?;
    driver.press_nth(TO_CONTROL, 0).await?;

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

/// The bar over the matrix: one run of toggles per side. Two kinds each, since
/// an effect is not a kind of thing on an axis but a detail of a channel.
const FROM_PORTS: &str = "[data-test='routing-from-ports']";
const FROM_BUSES: &str = "[data-test='routing-from-buses']";
const TO_PORTS: &str = "[data-test='routing-to-ports']";
const TO_BUSES: &str = "[data-test='routing-to-buses']";
/// The third kind: the surfaces and the ports they are joined to. Every session
/// seeds a surface, so this is on and standing on both axes unless a test says
/// otherwise; see `a_surface_is_made_empty_and_given_its_ports`.
const FROM_CONTROL: &str = "[data-test='routing-from-control']";
const TO_CONTROL: &str = "[data-test='routing-to-control']";

/// **Each side of the matrix answers on its own, and every press answers.**
///
/// Every route in the mixer in one matrix is the whole of what the window is
/// for, and it is also the reason it can be more than a screenful: a hand
/// looking at where the inputs go has to read past every bus to find them. The
/// bar was one set of kinds answering for *both* ends of every matrix in a
/// stack, so with exactly two showing neither of them could be turned off and
/// every button was either on and disabled or off. It is two runs now, one per
/// axis — and a bus can be a source without being a destination, which the
/// single answer could not say at all.
///
/// A side may be emptied outright: a route is a pairing, so an axis with nothing
/// on it has no crosspoints to offer, and what the window draws there is a note
/// saying so. The press that emptied it is the way back.
#[tracing::instrument(skip_all)]
pub async fn each_side_of_the_matrix_is_filtered_on_its_own(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;

    // **The surfaces off both axes first**, because this test is about the
    // ports and the buses and about a side being emptied: every session seeds a
    // surface, which stands on both axes under a third kind, so a side would
    // never come out empty however many of the other two were given up.
    driver.press_nth(FROM_CONTROL, 0).await?;
    driver.press_nth(TO_CONTROL, 0).await?;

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

    // A side down to its last kind gives that one up like any other. Nothing is
    // refused, and every button on the bar goes on saying what it says.
    ensure!(
        driver.find_one_by(TO_PORTS).await?.enabled().await?,
        "the bar refused a side's last kind"
    );

    driver.press_nth(TO_PORTS, 0).await?;

    // What an axis with nothing on it draws is a sentence, not a grid: there are
    // no crosspoints to offer, and the press that emptied it is right above the
    // note.
    driver.wait_count(EMPTY, 1).await?;
    driver.wait_count(MATRIX, 0).await?;
    driver.wait_count(DIRECT_CELL, 0).await?;

    driver.snapshot("routing-empty").await?;

    // It is the window's, like every other thing the bar decides: the note is
    // what comes back.
    driver.reload().await?;
    driver.wait_count(EMPTY, 1).await?;

    // And the same press fills it again, which is the whole of the way back.
    driver.press_nth(TO_PORTS, 0).await?;
    driver.wait_count(EMPTY, 0).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    // Putting a kind back on a side is the other end of it, and neither side
    // reaches across the bar: the From side is still down to its ports.
    driver.press_nth(TO_BUSES, 0).await?;
    driver.wait_count(SEND_CELL, 1).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;

    // **And the From side empties the same way**, which is the half of "each
    // side answers on its own" that was asserted for one side only: `FROM_PORTS`
    // was the one button of the four this test never pressed, and it sat unused
    // beside three that were. A rule proved on one axis and assumed on the other
    // is how an axis comes to behave differently from its opposite.
    ensure!(
        driver.find_one_by(FROM_PORTS).await?.enabled().await?,
        "the bar refused the From side's last kind"
    );

    driver.press_nth(FROM_PORTS, 0).await?;
    driver.wait_count(EMPTY, 1).await?;
    driver.wait_count(MATRIX, 0).await?;

    driver.press_nth(FROM_PORTS, 0).await?;
    driver.wait_count(EMPTY, 0).await?;
    driver.wait_count(SEND_CELL, 1).await?;

    Ok(())
}

/// An effect on the axes of the matrix, and the two kinds of tick it brings.
///
/// It is a line *inside its host channel's group*, drawn as the strip's own
/// effects rail draws a slot — the same `chain-slot`, the same power button, the
/// same pre-fader tint. Its outputs run down the source axis and its detector
/// stands across the destination one, so `EFFECT` counts the rows.
const EFFECT: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from']";
const EFFECT_COLUMN: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='to']";
const SLOT: &str = "[data-test='routing-line'][data-kind='effect'] chain-slot";
const KEY_CELL: &str = "[data-test='routing-key-cell'] .link-toggle";
const KEY_ON: &str = "[data-test='routing-key-cell'] .link-toggle.on";
const TAP_CELL: &str = "[data-test='routing-tap-cell'] .link-toggle";
const TAP_ON: &str = "[data-test='routing-tap-cell'] .link-toggle.on";

/// The press on a channel that reveals the effects running on it.
///
/// One press, both axes: a channel showing its effects grows a *group* on the
/// far side too — an input port has no destination line of its own, but its
/// detectors are destinations — and that group offers the same press. So a test
/// pressing more than one of these has to say which side it is reading, or the
/// second press lands on the far half of the first channel.
const SHOW_FX: &str = "[data-test='routing-fx']";
const SHOW_FX_FROM: &str = "[data-axis='from'] [data-test='routing-fx']";

/// Add `kind` to the chain of the `index`th port strip, from that strip's own
/// effects rail.
async fn add_plugin(driver: &TestDriver, index: usize, kind: &str) -> Result<()> {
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

    Ok(())
}

/// **An effect belongs to the channel it runs on, and is hidden until asked
/// for.**
///
/// It was a top-level run named "Compressor on input1", standing wherever the
/// effects happened to fall in the order — the one thing on an axis that was not
/// a channel, named after a channel already three rows above it. It is a line
/// inside that channel's group now, revealed by a press on the channel, and the
/// press shows it on **both** axes at once: its outputs down the source side,
/// its detector across the destination one. Which is what makes keying a
/// compressor that lives on an input strip possible at all, since an input port
/// has no column of its own to hang a detector from.
#[tracing::instrument(skip_all)]
pub async fn an_effect_is_shown_on_the_channel_it_runs_on(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    // A compressor on the first input, which is the one effect here with a
    // detector to key.
    add_plugin(driver, 0, "builtin:compressor").await?;

    driver.open_window("toolbar-routing").await?;

    // Nothing of it on screen until it is asked for, on either axis.
    driver.wait_count(EFFECT, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 0).await?;
    driver.wait_count(KEY_CELL, 0).await?;
    driver.wait_count(TAP_CELL, 0).await?;

    // And exactly one channel offers the press: the one hosting it.
    driver.wait_count(SHOW_FX, 1).await?;
    driver.press_nth(SHOW_FX, 0).await?;

    // One press, both sides: an output row and a detector column.
    driver.wait_count(EFFECT, 1).await?;
    driver.wait_count(EFFECT_COLUMN, 1).await?;

    // Drawn as the strip's own rail draws a slot, so it is recognisable as the
    // thing the effects rail shows without being read — down to the mark saying
    // which side of the fader it sits on.
    driver.wait_count(SLOT, 2).await?;
    driver
        .wait_count(&format!("{SLOT}.pre-fader, {SLOT}.post-fader"), 2)
        .await?;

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

    // All three are the server's: the two routes, and that this channel's
    // effects are on show at all. The layout is the session's, so the window
    // comes back unfolded exactly as far as it was left rather than put away.
    driver.reload().await?;
    driver.wait_count(EFFECT, 1).await?;
    driver.wait_count(EFFECT_COLUMN, 1).await?;
    driver.wait_count(KEY_ON, 1).await?;
    driver.wait_count(TAP_ON, 1).await?;

    // Putting it away takes it off both axes again.
    driver.press_nth(SHOW_FX, 0).await?;
    driver.wait_count(EFFECT, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 0).await?;

    Ok(())
}

/// **The slot carries what the rail's does, and what only the matrix can say.**
///
/// The power button is the rail's own, and it is the same fact: a bypassed
/// effect keeps its place in the order. Beside it is the one thing about an
/// effect here that is not a routing — whether the strip carries on with what it
/// produced — and the `⋯` holding what is set once and left.
#[tracing::instrument(skip_all)]
pub async fn an_effects_slot_carries_the_rails_own_controls(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const IN_CHAIN: &str = "[data-test='routing-in-chain']";
    const POWER: &str = "[data-test='routing-power']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;
    add_plugin(driver, 0, "builtin:compressor").await?;

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX, 0).await?;
    driver.wait_count(EFFECT, 1).await?;

    // The controls are on the *output* line, which every effect has: a detector
    // is a column, and a column is turned and has no row to put them in.
    driver.wait_count(IN_CHAIN, 1).await?;
    driver.wait_count(POWER, 2).await?;

    // Engaged, and on until somebody says otherwise, which is what a plugin in
    // a chain means.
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

    // The power button is the rail's own, and bypassing marks the slot rather
    // than taking it out of the order.
    driver.press_nth(POWER, 0).await?;

    driver
        .wait_count("[data-test='routing-line'] chain-slot.bypassed", 2)
        .await?;

    // And all of it is the server's: a reload is the only way to ask what was
    // stored rather than what this browser last drew, and the slot is still
    // there to be read because the showing is stored too.
    driver.reload().await?;

    driver
        .wait_count("[data-test='routing-line'] chain-slot.bypassed", 2)
        .await?;

    driver
        .wait_until("the effect to come back out of its chain", async || {
            Ok(!driver.find_one_by(IN_CHAIN).await?.pressed().await?)
        })
        .await?;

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
    add_plugin(driver, 0, "builtin:compressor").await?;
    add_plugin(driver, 1, "builtin:reverb").await?;

    driver.open_window("toolbar-routing").await?;

    // Everything: the direct crosspoints, both sides of the bus, and both
    // channels offering their effects.
    driver.wait_count(DIRECT_CELL, 2).await?;
    driver.wait_count(SEND_CELL, 2).await?;
    driver.wait_count(SHOW_FX, 2).await?;

    // Both effects out where they can be reached, pressed on the source side so
    // the second press is the second *channel* and not the far half of the
    // first. The reverb has three outputs, so it is three lines: an output is a
    // thing rather than a channel of one.
    driver.press_nth(SHOW_FX_FROM, 0).await?;
    driver.press_nth(SHOW_FX_FROM, 1).await?;
    driver.wait_count(EFFECT, 4).await?;

    // Which effect the first slot is about, read before narrowing: the order
    // the strips come up in is the model's business, not this test's.
    const NAME: &str =
        "[data-test='routing-line'][data-kind='effect'][data-axis='from'] .chain-name";

    let first = driver
        .find_all(By::Css(NAME))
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
    driver.wait_texts(NAME, [first.as_str()]).await?;

    // And the titlebar's clear widens it back to the whole graph, with both
    // channels still showing what they were asked to show.
    driver.press_nth(CLEAR, 0).await?;
    driver.wait_count(SEND_CELL, 2).await?;
    driver.wait_count(EFFECT, 4).await?;

    Ok(())
}

/// **What an effect is wired to is the matrix; what it *does* is its own
/// window.**
///
/// The way to that window is a **press on the slot**, which is what a press on a
/// slot does on the strip's own rail too — the same object, the same gesture.
/// What is left behind the `⋯` is what only the matrix can say: where on the
/// source strip a key is taken from, which is the third thing a key carries and
/// the one a cell in the grid has nowhere to say.
#[tracing::instrument(skip_all)]
pub async fn an_effects_own_window_and_settings_are_one_press_away(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MENU: &str = "[data-test='routing-effect-menu']";
    const TAP: &str = "[data-test='routing-key-tap']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 0).await?;
    add_plugin(driver, 0, "builtin:compressor").await?;

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX, 0).await?;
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
    driver.press_key(Key::Escape).await?;
    driver.wait_count(".context-menu", 0).await?;

    // And a press on the slot itself opens the effect's own window, which is
    // where what it does is set. The same gesture the strip's rail answers to.
    driver.press_nth(&format!("{SLOT} .chain-name"), 0).await?;
    driver.wait_count("[data-test='plugin-editor']", 1).await?;

    Ok(())
}

/// The right-click on Add that offers a signal, and the MIDI one on it. A plain
/// press takes audio without asking, so this is the only way a browser reaches
/// a MIDI channel at all.
const ADD_MIDI: &str = "[data-test='add-signal-midi']";

/// The bus strips on the mixer behind the window, which is how many destinations
/// a source row crosses.
const BUS_STRIPS: &str = "strip[data-target-type='bus']";

/// A void drawn by one named rule rather than by any of them: every void answers
/// `routing-void`, so the reason is what tells this rectangle from the single
/// squares elsewhere in the matrix.
const VOID_SIGNAL: &str = "[data-test='routing-void'][data-why='routing-void-signal']";

/// **Samples and messages do not join**, and the matrix says so on every square
/// where they would have to.
///
/// Worth a test of its own because of what it rules *out*, not what it allows.
/// A rule that lit a MIDI meter on a bus a MIDI port had been routed into reads
/// as the obvious thing to write and is dead the moment it is written: a send
/// from a MIDI port to an audio bus is not a route that gets refused when it is
/// pressed, it is not a route, so `bus.inputs` can never hold a port carrying
/// the other signal. `components::strip` reads a *setting* instead
/// (`api::MidiMeter`) because of this, and a reader who does not know it will
/// grow the routing rule back.
///
/// One audio input and one MIDI input against the shipped desk, which is audio.
/// The count is taken against the buses rather than written down: one send per
/// destination is the audio row's whole share of the matrix, and the MIDI row
/// adds none.
#[tracing::instrument(skip_all)]
pub async fn a_midi_source_and_an_audio_bus_do_not_join(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // The audio one through the shared helper, so this test and the rest of the
    // file are making the same thing when they say "an input".
    add_ports(driver, 1, 0).await?;

    // And a MIDI one beside it, which is the right-click rather than the press.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // Counted from the mixer, before the window is over it: how many
    // destinations each of the two source rows crosses.
    let buses = driver.find_all(By::Css(BUS_STRIPS)).await?.len();
    ensure!(
        buses > 0,
        "the desk drew no buses, so neither row has anything to cross and this \
         test cannot tell a missing route from a refused one"
    );

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    // **One row's worth, not two.** Both sources cross every bus; only the audio
    // one is offered a route into any of them.
    driver.wait_count(SEND_CELL, buses).await?;

    // Drawn rather than left out, which is the other half of the rule: the
    // squares the MIDI row crosses are there, and they say why.
    let voided = driver.find_all(By::Css(VOID_SIGNAL)).await?.len();
    ensure!(
        voided >= buses,
        "the MIDI row crossed {buses} buses and only {voided} squares were \
         voided for the signal"
    );

    Ok(())
}

/// The strip's own menu, and the toggle in the dialog behind it.
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
/// A field the strip dialog always has, used only to know that it is open.
const CONFIG_NAME: &str = "[data-test='config-name']";

/// The voids drawn by the control rule, told from every other void by the
/// reason on the cell.
const VOID_CONTROL: &str = "[data-test='routing-void'][data-why='routing-void-control']";

/// **A control port is on the matrix and carries no routes**, which is both
/// halves of what was asked for and they pull opposite ways.
///
/// *"The special control midi port should be visible in input routing"* -- so it
/// is a port of the desk, drawn where ports are drawn, rather than an endpoint
/// the backend holds where nothing can see it. And what arrives on one moves
/// mappings rather than being mixed, so it has no route to offer: every
/// crosspoint against it is voided, for the reason the signal rule voids its
/// own. Not a route that is refused when pressed. Not a route.
///
/// **The row has to still be there**, which is why this counts the voids rather
/// than only the sends: a control port that vanished from the matrix would pass
/// a test that checked only that it had no crosspoints, and would be exactly the
/// invisibility this is undoing.
#[tracing::instrument(skip_all)]
pub async fn a_control_port_is_on_the_matrix_and_carries_no_routes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // **Two MIDI inputs, and only one of them joined to a surface.** One page
    // state gives both readings, which is what makes the two rules comparable:
    // the routing window covers the mixer, so a test that measured one rule,
    // went back for the other and measured it would be closing and reopening a
    // window to compare two numbers.
    driver.find_one_by(EDIT).await?.click().await?;

    for n in 1..=2 {
        driver.find_one_by(ADD_INPUT).await?.context_click().await?;
        driver.wait_count(ADD_MIDI, 1).await?;
        driver.find_one_by(ADD_MIDI).await?.click().await?;
        driver.wait_count(PORT_STRIPS, n).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;

    // **One of them becomes a control port by being joined to a surface**,
    // which is the only thing that makes a port one: there is no flag, so this
    // is made where surfaces are made.
    driver.open_window("toolbar-controllers").await?;

    // Counted before, for the reason
    // `a_surface_is_made_empty_and_given_its_ports` counts: every session
    // seeds a surface of its own so that the fixture's traffic is read.
    let before = driver.find_all(By::Css(CONTROLLER)).await?.len();
    driver.find_one_by(CONTROLLER_ADD).await?.click().await?;
    driver.wait_count(CONTROLLER, before + 1).await?;

    driver.press_nth(CONTROLLER_JOIN_CONTROL, before).await?;
    driver.press_nth(SELECT_OPTION, 0).await?;

    driver
        .wait_count(
            By::Css(format!("{CONTROLLER_CONTROLS} {CONTROLLER_CONNECTION}")),
            1,
        )
        .await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    // **Both rows are on the matrix, and each is voided for its own reason.**
    // The plain MIDI channel is refused the audio buses for its signal; the
    // control port is refused everything for what it is. Told apart by the
    // reason on the cell, which is what `data-why` is for -- a count of
    // `routing-void` alone could not see the difference.
    let signal_voids = driver.find_all(By::Css(VOID_SIGNAL)).await?.len();
    let control_voids = driver.find_all(By::Css(VOID_CONTROL)).await?.len();

    ensure!(
        signal_voids > 0,
        "the plain MIDI channel should still be voided for its signal"
    );

    // **At least as many**, and not equal: the control port is refused *every*
    // pairing, where the MIDI channel beside it is only refused the audio ones.
    // A control port that had quietly left the matrix would read zero here,
    // which is the invisibility this whole item is undoing.
    ensure!(
        control_voids >= signal_voids,
        "the control port crossed the matrix in {control_voids} voided squares \
         and the MIDI channel beside it in {signal_voids}, so the control row \
         has fewer cells than the row it should out-void"
    );

    // And it is the port's, not the page's: a keyed setting has to come back.
    //
    // **Waited for on the matrix rather than on `page-mix`**, and that is not a
    // shortcut. `data-page` is written by the mixer and by nothing else (see
    // `web::e2e`), so a reload that restores the routing window over it never
    // publishes a page at all -- the window is what renders. Every test that
    // reloads with this window open has the same shape for the same reason; see
    // `each_side_of_the_matrix_is_filtered_on_its_own`, which reloads and goes
    // straight to counting cells.
    driver.reload().await?;
    driver.wait_count(MATRIX, 1).await?;
    driver.wait_count(VOID_CONTROL, control_voids).await?;

    Ok(())
}

/// **A MIDI port, and a control port, have to survive a reload**, which is the
/// one thing nothing ever asked them to do.
///
/// A MIDI channel is only reachable through the right-click on Add, and every
/// test that had ever made one went on to press something rather than to come
/// back to the page later. So a desk with a MIDI channel on it was never loaded
/// from storage by a browser in this suite.
///
/// **It waits on `page-mix`, so it must not leave the routing window open**, and
/// that is a fact about `data-page` rather than about MIDI: the mixer is the
/// only thing that writes it (`web::e2e`), so a reload that restores a window
/// over the mixer publishes no page and this would wait for one for ever. Every
/// test that reloads with a window up waits on that window's own contents
/// instead.
#[tracing::instrument(skip_all)]
pub async fn a_midi_port_survives_a_reload(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;

    // **Two, and the count is the point.** One MIDI port comes back from
    // storage perfectly well; it is the second that does not.
    for n in 1..=2 {
        driver.find_one_by(ADD_INPUT).await?.context_click().await?;
        driver.wait_count(ADD_MIDI, 1).await?;
        driver.find_one_by(ADD_MIDI).await?.click().await?;
        driver.wait_count(PORT_STRIPS, n).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;

    // The strip's own dialog open over it, which is the one thing the failing
    // case had that this did not.
    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(CONFIG_NAME, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(PORT_STRIPS, 2).await?;

    Ok(())
}

/// Every line of the matrix, on either axis.
const LINE: &str = "[data-test='routing-line']";
/// The ellipsis one line of the matrix carries.
const LINE_MENU: &str = "[data-test='routing-line-menu']";
/// The press on that menu that takes the line's end off the desk.
const LINE_REMOVE: &str = "[data-test='routing-line-remove']";
/// The ellipsis on a source *port*'s line, which is the one whose removal takes
/// exactly one line with it. A bus stands on both axes, so removing one takes
/// two -- correct, and not what this is counting.
const PORT_LINE_MENU: &str =
    "[data-axis='from'][data-kind='port'] [data-test='routing-line-menu']";
/// The ones that have something to hold, told apart from the ones drawn inert.
const LINE_MENU_LIVE: &str = "[data-test='routing-line-menu'][data-live='true']";

/// **The ellipsis is on every line of the matrix**, which is the user's rule
/// for it: *"if you add a context menu on one, add it to all of them"*.
///
/// A row where some cells carry a control and others do not is a row whose
/// columns stop lining up, and a matrix is read by running the eye along a
/// line. So the count of presses is the count of lines, and the test is a
/// count rather than a look at one row.
///
/// **And it removes**, which is the other half of the press that adds: a matrix
/// that can make a port and not unmake one sends somebody to another window to
/// finish what they started.
#[tracing::instrument(skip_all)]
pub async fn every_line_of_the_matrix_carries_an_ellipsis(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Two on each side, so a removal below leaves a matrix rather than an empty
    // axis -- an axis with nothing on it draws a sentence instead of a grid,
    // and this would then be counting the wrong absence.
    add_ports(driver, 2, 2).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    // One press per line, and every one of them live: a port and a bus both
    // have settings and both can be taken off the desk.
    let lines = driver.find_all(By::Css(LINE)).await?.len();
    ensure!(lines > 0, "the matrix drew no lines at all");

    let menus = driver.find_all(By::Css(LINE_MENU)).await?.len();
    let live = driver.find_all(By::Css(LINE_MENU_LIVE)).await?.len();

    ensure!(
        menus == lines && live == lines,
        "{lines} lines drew {menus} presses, {live} of them live"
    );

    // **Removing from the menu takes the line with it**, and it is a source
    // port that is removed rather than whatever happens to be drawn first: a
    // bus stands on both axes, so removing one takes two lines. That is right
    // and it is not what this counts.
    driver.press_nth(PORT_LINE_MENU, 0).await?;
    driver.wait_count(LINE_REMOVE, 1).await?;
    driver.find_one_by(LINE_REMOVE).await?.click().await?;

    driver.wait_count(LINE_MENU, lines - 1).await?;

    Ok(())
}

/// Every press the controllers page carries.
const CONTROLLER: &str = "[data-test='controller']";
const CONTROLLER_ADD: &str = "[data-test='controller-add']";
const CONTROLLER_NAME: &str = "[data-test='controller-name']";
const CONTROLLER_REMOVE: &str = "[data-test='controller-remove']";
const CONTROLLER_CONTROLS: &str = "[data-test='controller-controls']";
const CONTROLLER_FEEDBACKS: &str = "[data-test='controller-feedbacks']";
const CONTROLLER_JOIN_CONTROL: &str = "[data-test='controller-join-control']";
const CONTROLLER_JOIN_FEEDBACK: &str = "[data-test='controller-join-feedback']";
const CONTROLLER_CONNECTION: &str = "[data-test='controller-connection']";
/// One answer in an open `Select`, which is how every "choose one of these" on
/// this desk is pressed.
const SELECT_OPTION: &str = "[data-test='select-option']";

/// **A surface is made empty and given its ports afterwards**, which is the
/// gesture the page is built around: a controller can be named before its
/// hardware is plugged in, because it is named rather than found.
///
/// The two sides are joined independently and each connection carries its own
/// protocol, so this joins one port as plain MIDI and reads the mark back.
///
/// **And detaching leaves the port on the desk**, which is the half that is
/// easy to get wrong in the obvious direction: a page that removed the port
/// with the connection would pass a test that only counted the connections.
#[tracing::instrument(skip_all)]
pub async fn a_surface_is_made_empty_and_given_its_ports(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // A MIDI input and a MIDI output to join, made where ports are made. An
    // audio port on each side first, in the order
    // `the_control_toggle_is_offered_only_on_a_midi_port` uses: a side with
    // nothing on it draws its run differently, and this test is not about that.
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;

    driver.find_one_by(ADD_OUTPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 2).await?;

    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 3).await?;

    driver.find_one_by(ADD_OUTPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;

    let strips = driver.find_all(By::Css(PORT_STRIPS)).await?.len();
    ensure!(strips == 4, "after four adds there were {strips} strips");

    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window("toolbar-controllers").await?;

    // **Counted before, because the fixture speaks as a surface of its own.**
    // Every session seeds one so that `Session::send_midi` has something that
    // reads it, so this counts the one it adds rather than assuming the page
    // starts empty.
    let before = driver.find_all(By::Css(CONTROLLER)).await?.len();
    driver.find_one_by(CONTROLLER_ADD).await?.click().await?;
    driver.wait_count(CONTROLLER, before + 1).await?;

    // The new one is last: rows are in the user's own order and one just made
    // goes after everything already there.
    let mine = before;

    // It has a name field, drawn by its identifier until somebody types one.
    driver.wait_count(CONTROLLER_NAME, before + 1).await?;

    // **Joined on each side independently.** The offer lists every free MIDI
    // port on that side once per protocol, so picking one is picking both the
    // port and how it is read.
    driver.press_nth(CONTROLLER_JOIN_CONTROL, mine).await?;
    driver.press_nth(SELECT_OPTION, 0).await?;

    driver
        .wait_count(
            By::Css(format!("{CONTROLLER_CONTROLS} {CONTROLLER_CONNECTION}")),
            1,
        )
        .await?;

    driver.press_nth(CONTROLLER_JOIN_FEEDBACK, mine).await?;
    driver.press_nth(SELECT_OPTION, 0).await?;

    driver
        .wait_count(
            By::Css(format!("{CONTROLLER_FEEDBACKS} {CONTROLLER_CONNECTION}")),
            1,
        )
        .await?;

    // **Detaching leaves the port.** Two strips before, two strips after: a
    // connection is a statement that a port is this surface's, and unsaying it
    // does not unmake the port.
    driver
        .press_nth(
            By::Css(format!("{CONTROLLER_CONTROLS} {CONTROLLER_CONNECTION}")),
            0,
        )
        .await?;

    driver
        .wait_count(
            By::Css(format!("{CONTROLLER_CONTROLS} {CONTROLLER_CONNECTION}")),
            0,
        )
        .await?;

    // **And the port is still there to join again**, which is how "detaching
    // leaves the port on the desk" is read from this window. Counting strips
    // would be the obvious way and is not available: the mixer is not mounted
    // while a window is docked over it, which is the same fact `data-page`
    // makes about reloads — see `web::e2e`.
    driver.press_nth(CONTROLLER_JOIN_CONTROL, 0).await?;
    let offered = driver.find_all(By::Css(SELECT_OPTION)).await?.len();
    ensure!(offered > 0, "the port was not offered again after detaching");
    driver.press_nth(SELECT_OPTION, 0).await?;

    // And removing the surface unsays every connection at once.
    driver.press_nth(CONTROLLER_REMOVE, mine).await?;
    driver.wait_count(CONTROLLER, before).await?;

    Ok(())
}

/// Every press a crosspoint between a port and a surface carries.
const CONNECTION_CELL: &str = "[data-test='routing-connection']";
const CONNECTION_JOINED: &str = "[data-test='routing-connection'].active";
const CONNECTION_PROTOCOL: &str = "[data-test='routing-connection-protocol']";
const CONNECTION_DETACH: &str = "[data-test='routing-connection-detach']";
const ADD_CONTROLLER: &str = "[data-test='routing-add-controller']";

/// **A surface is patched from the matrix, which is where everything else on
/// this desk is patched.**
///
/// The controllers page can do this too and is where a surface is *named*. What
/// the matrix adds is the reading: a surface on both axes, so which ports it
/// hears and which it is told through is read off the same rectangle as every
/// other connection on the desk rather than out of a list in another window.
///
/// **A menu and not a tick**, which is the whole shape of the cell. A
/// connection is raw MIDI, or MCU, or absent — three answers, where a checkbox
/// has two — so the press opens the protocols and the cell then wears the one
/// it was given. Changing to the other is the same press again, and so is
/// taking it away.
#[tracing::instrument(skip_all)]
pub async fn a_surface_is_patched_from_the_matrix(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // A MIDI input for it to hear on, made the way the matrix makes one.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    // Counted before, because every session seeds a surface of its own so that
    // the fixture's traffic is read by something; see
    // `a_surface_is_made_empty_and_given_its_ports`.
    let before = driver.find_all(By::Css(CONNECTION_CELL)).await?.len();

    // **The surface is made from the matrix**, which is the press beside the
    // one that makes a port: a matrix that could patch a surface but not make
    // one would send somebody to another window to start what they finish here.
    driver.press_nth(ADD_CONTROLLER, 0).await?;

    // A new surface is a new line on *both* axes, so the rectangle grows by
    // more than one cell. What matters is that it grew.
    let after = driver.find_all(By::Css(CONNECTION_CELL)).await?.len();
    ensure!(
        after > before,
        "adding a surface put no crosspoints on the matrix: {before} then {after}"
    );

    // Nothing is joined yet, which is what makes the counts below mean
    // something.
    driver.wait_count(CONNECTION_JOINED, 0).await?;

    // **Joined, by picking a protocol.** The menu is where the answer is given;
    // the cell is where it is read back.
    driver.press_nth(CONNECTION_CELL, 0).await?;
    driver.press_nth(CONNECTION_PROTOCOL, 0).await?;
    driver.wait_count(CONNECTION_JOINED, 1).await?;

    let raw = driver
        .find_one_by(CONNECTION_JOINED)
        .await?
        .attr("data-protocol")
        .await?;

    // **Changed to the other**, which is the same press again: a connection is
    // not remade to be read differently.
    driver.press_nth(CONNECTION_JOINED, 0).await?;
    driver.press_nth(CONNECTION_PROTOCOL, 1).await?;
    driver.wait_count(CONNECTION_JOINED, 1).await?;

    let mcu = driver
        .find_one_by(CONNECTION_JOINED)
        .await?
        .attr("data-protocol")
        .await?;

    ensure!(
        raw != mcu,
        "the cell read {raw:?} for both protocols, so it is not saying which one it is"
    );

    // And detached from the same menu, since taking the mark away is the third
    // thing that one question answers.
    driver.press_nth(CONNECTION_JOINED, 0).await?;
    driver.press_nth(CONNECTION_DETACH, 0).await?;
    driver.wait_count(CONNECTION_JOINED, 0).await?;

    // The crosspoint is still there to join again: detaching unsays the
    // connection and leaves the port and the surface where they were.
    driver.wait_count(CONNECTION_CELL, after).await?;

    Ok(())
}
