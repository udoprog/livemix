//! Keying a detector off another strip, from the effects window.
//!
//! A sidechain is the one thing in that window which is not built from a
//! parameter descriptor (it is a *link*, naming a source, the point on that
//! source it is tapped at, and the channels it folds), so it is also the one
//! nothing else in the panel covers. These press what a hand would press: unlock
//! the surface, make the ports, open a strip's effects, and wire the detector.

use e2e::TestDriver;
use e2e::prelude::*;

/// The mixer's Edit toggle, and the press that makes an input port while the
/// surface is unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const ADD_OUTPUT: &str = "[data-test='add-output']";

/// Every input port strip, and the FX button each carries.
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const PORT_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";

/// One effect's own window, which a press on a slot opens. Not what a strip's
/// FX button opens: that is the rail, and the two are separate windows so that
/// a chain nobody is reading is not taking a column beside the controls.
const EDITOR: &str = "[data-test='plugin-editor']";

/// Adding a builtin is three presses: Add, which shows the chain where an
/// effect could go; the gap to put it in; then the kind. Nothing is listed
/// beside the chain any more, so there is nothing to click until each press has
/// produced the next thing.
const ADD: &str = "[data-test='plugin-add']";

/// The tab that raises the chain rail, named the way every window is named on
/// its own chrome. A prefix match because the rail's key carries the host it
/// belongs to, which the test has no reason to know.
const CHAIN_TAB: &str = "[data-tab^='plugins:']";

/// One effect editor's tab. A window behind another is still open; this is the
/// only thing on screen that says so.
const EDITOR_TAB: &str = "[data-tab^='plugin:']";

/// The gaps, once Add has revealed them. `.adding` is the chain's own class for
/// being in add mode, which is what tells a revealed gap from a resting one.
const GAP: &str = ".plugin-chains.adding [data-test='plugin-drop-zone']";

/// The kinds these tests reach for, as the stable strings a slot and a menu
/// entry are both marked with. One name each rather than a selector each: what
/// is pressed to *add* an effect and what is pressed to *open* it are two
/// elements now, and they would otherwise be two constants agreeing by hand.
const COMPRESSOR: &str = "builtin:compressor";
const EQ: &str = "builtin:eq";
const REVERB: &str = "builtin:reverb";

fn pick(kind: &str) -> String {
    format!("[data-test='plugin-pick'][data-kind='{kind}']")
}

fn slot(kind: &str) -> String {
    format!("[data-test='plugin-slot'][data-kind='{kind}']")
}

/// The press that opens the link, the sources it offers, and the tap point
/// under them.
///
/// The point is a `TapSelect` like every other tap point in the application, so
/// it is one button in the link's menu with the four points behind *it* — which
/// is why `TAP_PICK` and `TAP` are two selectors rather than one.
const SIDECHAIN: &str = "[data-test='plugin-sidechain']";
const SOURCE: &str = "[data-test='plugin-source']";
const TAP_PICK: &str = "[data-test='plugin-sidechain-tap']";
const TAP: &str = "[data-test='select-option']";

/// The routing window, where an effect is a line inside its host channel's
/// group, hidden until that channel is asked to show its effects. Its outputs
/// run down the source axis and its detector stands across the destination one.
/// `.on` and `.off` are the toggle's own classes, which is how a made link is
/// told from an offered one.
const SHOW_FX: &str = "[data-test='routing-fx']";
const ROUTING_EFFECT: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from']";
const KEY_CELL: &str = "[data-test='routing-key-cell'] .link-toggle";
const KEY_ON: &str = "[data-test='routing-key-cell'] .link-toggle.on";
const KEY_OFF: &str = "[data-test='routing-key-cell'] .link-toggle.off";

/// The lower half of that section: one row per plugin output, one column per
/// destination channel. Free toggles rather than one-hot, because an output is a
/// source like any other and may feed as many destinations as it is pointed at.
const TAP_ON: &str = "[data-test='routing-tap-cell'] .link-toggle.on";
const TAP_OFF: &str = "[data-test='routing-tap-cell'] .link-toggle.off";

/// The control in the effects window that says which output the rest of the
/// strip reads.
const PLUGIN_OUTPUT: &str = "[data-test='plugin-output']";

/// Make `count` input ports, leaving the surface locked again afterwards.
///
/// Ports are livemix's to name, so they come back `input1`, `input2`, and so on
/// in the order they were asked for.
async fn add_inputs(driver: &mut TestDriver, count: usize) -> Result<()> {
    add_ports(driver, count, 0).await
}

/// Make `inputs` input ports and `outputs` output ports, leaving the surface
/// locked again afterwards.
///
/// Ports are livemix's to name, so they come back `input1`, `output1`, and so on
/// in the order they were asked for.
async fn add_ports(driver: &mut TestDriver, inputs: usize, outputs: usize) -> Result<()> {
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

/// Press the FX button of the first input port, which is `input1`: ports are
/// ordered as they were created, so the first strip is the first one made.
async fn press_effects(driver: &mut TestDriver) -> Result<()> {
    // Retried rather than found-then-clicked: this is pressed straight after a
    // reload, where the surface is still arriving and can replace the button
    // between the two. See [`TestDriver::press_nth`].
    driver.press_nth(PORT_FX, 0).await
}

/// Put a compressor on `input1` and open the link it offers.
async fn open_link(driver: &mut TestDriver) -> Result<()> {
    press_effects(driver).await?;
    add_plugin(driver, COMPRESSOR).await?;
    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(SIDECHAIN, 1).await?;
    driver.find_one_by(SIDECHAIN).await?.click().await?;
    driver.wait_count(SOURCE, 2).await?;
    Ok(())
}

/// Press Add, take the first gap it reveals, then pick a kind from the menu.
///
/// The first gap is the head of the pre-fader chain, which always exists: an
/// empty chain still has the one gap either side of its fader. Which gap it is
/// does not matter to these tests; that it is *a* gap, and that the effect
/// lands, is what they are about.
///
/// Each step is waited for rather than assumed: the gaps appear on the render
/// after Add, and the menu is placed only once it has been measured.
async fn add_plugin(driver: &mut TestDriver, kind: &str) -> Result<()> {
    let pick = pick(kind);
    raise_chain(driver).await?;
    driver.find_one_by(ADD).await?.click().await?;
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(&pick, 1).await?;
    driver.find_one_by(&pick).await?.click().await?;
    Ok(())
}

/// Bring the chain rail back to the front of the box it is in.
///
/// The rail and an effect's own window are two windows on purpose, and a window
/// opened into a side dock joins the box already there — so opening an effect
/// puts the rail behind it as a tab, and the rail's Add button leaves the page
/// with it. Pressing that tab is what a hand would do, and it is what has to
/// happen before there is a gap to aim at.
///
/// Silent when there is no tab strip yet: one window in a box has nothing to
/// take turns with, which is the state the first effect is added from.
async fn raise_chain(driver: &mut TestDriver) -> Result<()> {
    for tab in driver.find_all(By::Css(CHAIN_TAB)).await? {
        tab.click().await?;
    }

    Ok(())
}

/// Open one effect's own window, which is what a press on its slot does.
///
/// Adding an effect no longer puts its controls on screen: the rail says where
/// it went, and the controls are a window of their own that is asked for.
async fn open_plugin(driver: &mut TestDriver, kind: &str) -> Result<()> {
    let slot = slot(kind);
    driver.wait_count(&slot, 1).await?;
    driver.find_one_by(&slot).await?.click().await?;
    Ok(())
}

/// What the press reads, which is the whole of what the link says without
/// opening anything.
async fn link_text(driver: &TestDriver) -> Result<String> {
    driver
        .find_one_by(SIDECHAIN)
        .await?
        .prop("textContent")
        .await
}

/// Only a plugin that declares a sidechain input is offered one.
///
/// The descriptor decides this, so the equalizer half is not a formality: it is
/// what catches the link being drawn for every plugin the moment the check moves
/// or the descriptor changes shape.
#[tracing::instrument(skip_all)]
pub async fn only_a_detector_is_offered_a_sidechain(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_inputs(driver, 1).await?;
    press_effects(driver).await?;

    // An equalizer has no detector, so there is nothing to key.
    add_plugin(driver, EQ).await?;
    open_plugin(driver, EQ).await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(SIDECHAIN, 0).await?;

    // A compressor does. Adding it opens nothing (the rail says where it
    // went), so the slot is pressed the way a hand would press it, which is
    // what opens its controls.
    add_plugin(driver, COMPRESSOR).await?;
    open_plugin(driver, COMPRESSOR).await?;

    driver.wait_count(SIDECHAIN, 1).await?;
    Ok(())
}

/// The menu offers every other input port, and never the strip it is on.
///
/// Keying a plugin off the port it is running on is the same thing as not keying
/// it at all, and the server answers such a request with "none", so offering it
/// would be a control whose every use silently undid itself.
#[tracing::instrument(skip_all)]
pub async fn a_plugin_is_not_offered_the_strip_it_runs_on(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_inputs(driver, 2).await?;
    open_link(driver).await?;

    let names = driver.find_all_texts(SOURCE).await?;

    // Its own input stands for "not keyed", and comes first because it is
    // the absence of a source rather than one of them.
    ensure!(
        names.first().is_some_and(|first| first == "Its own input"),
        "the unkeyed default is not offered first: {names:?}"
    );

    ensure!(
        names.iter().any(|n| n == "input2"),
        "the other port is not offered as a source: {names:?}"
    );

    ensure!(
        !names.iter().any(|n| n == "input1"),
        "the strip the plugin runs on is offered as its own source: {names:?}"
    );

    Ok(())
}

/// Making a link says so on the press, and the press is what the link reads as.
///
/// The server never reports a change back to the client that made it, so this is
/// also the assertion that the local model was updated by the same press that
/// sent the request: the bug this frontend produces over and over, where an
/// edit reaches every other browser and not the surface that made it.
#[tracing::instrument(skip_all)]
pub async fn keying_a_compressor_off_another_port_says_so(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_inputs(driver, 2).await?;
    open_link(driver).await?;

    // Unkeyed to start with, and the menu closes on the press that answers
    // it.
    ensure!(
        link_text(driver).await?.contains("Its own input"),
        "a fresh compressor is already keyed"
    );

    driver
        .find_one_by_xpath("//*[@data-test='plugin-source'][.='input2']")
        .await?
        .click()
        .await?;

    driver.wait_count(SOURCE, 0).await?;

    driver
        .wait_until("the link to name input2", async || {
            Ok(link_text(driver).await?.contains("input2"))
        })
        .await?;

    Ok(())
}

/// A link carries where on the source it is tapped, and the two move
/// independently.
///
/// Which strip is only half of a link: a key taken ahead of that strip's fader
/// follows what the source is, and one taken after it follows what the source is
/// contributing. Re-picking the source must not quietly reset that.
#[tracing::instrument(skip_all)]
pub async fn a_link_carries_where_it_is_tapped(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_inputs(driver, 2).await?;
    open_link(driver).await?;

    // Nothing is keyed, so there is no point on a source to speak of.
    driver.wait_count(TAP_PICK, 0).await?;

    driver
        .find_one_by_xpath("//*[@data-test='plugin-source'][.='input2']")
        .await?
        .click()
        .await?;

    // Reopen, now that there is a link, and the point it is tapped at is there
    // to be set — as one button, with the four points behind it.
    driver.find_one_by(SIDECHAIN).await?.click().await?;
    driver.wait_count(TAP_PICK, 1).await?;
    driver.wait_count(TAP, 0).await?;

    driver.find_one_by(TAP_PICK).await?.click().await?;
    driver.wait_count(TAP, 4).await?;

    let pre = "[data-test='select-option'][data-choice='pre']";
    driver.find_one_by(pre).await?.click().await?;

    // Choosing puts the four points down and leaves the *link's* menu standing:
    // where the key is taken is a second decision about the link that was just
    // made, read against the source it names.
    driver.wait_count(TAP, 0).await?;
    driver.wait_count(SOURCE, 2).await?;

    // And what it took is what is lit when the points are asked for again.
    driver.find_one_by(TAP_PICK).await?.click().await?;

    driver
        .wait_until("the pre-fader tap to be the one chosen", async || {
            driver.find_one_by(pre).await?.pressed().await
        })
        .await?;

    Ok(())
}

/// The matrix window makes and breaks the same links the effects window does.
///
/// A column there is one-hot, because a plugin has one detector: ticking a cell
/// moves the link rather than adding one, and ticking the one already on breaks
/// it. That is the whole of what separates this grid from the routing matrix it
/// is drawn like, so it is what the test presses.
#[tracing::instrument(skip_all)]
pub async fn the_matrix_makes_and_breaks_a_link(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // A detector to key, made from the strip that owns it.
    add_inputs(driver, 2).await?;
    press_effects(driver).await?;
    add_plugin(driver, COMPRESSOR).await?;
    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(SIDECHAIN, 1).await?;

    driver.open_window("toolbar-routing").await?;

    // One line for the one effect, inside the group of the channel it runs on,
    // and a row per input port — except the strip it runs on, whose row carries
    // no cell at all: a detector reading the signal it is placed in is what it
    // reads when it is not keyed.
    driver.press_nth(SHOW_FX, 0).await?;
    driver.wait_count(ROUTING_EFFECT, 1).await?;
    driver.wait_count(KEY_CELL, 1).await?;
    driver.wait_count(KEY_ON, 0).await?;

    driver.find_one_by(KEY_OFF).await?.click().await?;
    driver.wait_count(KEY_ON, 1).await?;

    // The effects window is looking at the same link, so it says so too. **This
    // is the point of the test**: the matrix and the control on the effect are
    // one link and not two pictures of one.
    driver
        .wait_until("the effects window to agree", async || {
            Ok(link_text(driver).await?.contains("input2"))
        })
        .await?;

    // Ticking the one that is on is how a link is broken.
    driver.find_one_by(KEY_ON).await?.click().await?;
    driver.wait_count(KEY_ON, 0).await?;

    driver
        .wait_until("the effects window to agree it is unkeyed", async || {
            Ok(link_text(driver).await?.contains("Its own input"))
        })
        .await?;

    Ok(())
}

/// The tap grid delivers a plugin output to an output port, and is a grid of
/// free toggles rather than a one-hot one.
///
/// That contrast is the whole of what separates the two grids in this window: a
/// detector has one input, so its column moves; an output is a source like any
/// other here, so it may feed as many destinations as it is pointed at. Pressing
/// a second cell in the same row and finding the first still on is what says the
/// difference is real rather than a heading.
#[tracing::instrument(skip_all)]
pub async fn the_matrix_taps_a_plugin_output_into_ports(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // A reverb, which is the plugin that has outputs worth routing: a main,
    // a dry and a wet.
    add_ports(driver, 1, 2).await?;
    press_effects(driver).await?;
    add_plugin(driver, REVERB).await?;
    open_plugin(driver, REVERB).await?;
    driver.wait_count(EDITOR, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX, 0).await?;

    // Three outputs against two destinations, and nothing routed yet.
    driver.wait_count(TAP_OFF, 6).await?;
    driver.wait_count(TAP_ON, 0).await?;

    driver.press_nth(TAP_OFF, 0).await?;
    driver.wait_count(TAP_ON, 1).await?;

    // A second destination for the same output. A one-hot column would have
    // moved the first tick here; this half keeps both.
    driver.press_nth(TAP_OFF, 0).await?;
    driver.wait_count(TAP_ON, 2).await?;

    // And pressing one that is on breaks that tap alone.
    driver.press_nth(TAP_ON, 0).await?;
    driver.wait_count(TAP_ON, 1).await?;

    Ok(())
}

/// Only a plugin with more than one output is asked which one the chain carries.
///
/// A control offering a single choice is a question with one answer, so a
/// compressor does not get one: the same rule that keeps the key off an
/// equalizer, from the other end of the plugin.
#[tracing::instrument(skip_all)]
pub async fn only_a_plugin_with_several_outputs_chooses_one(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_inputs(driver, 1).await?;
    press_effects(driver).await?;

    add_plugin(driver, COMPRESSOR).await?;
    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(PLUGIN_OUTPUT, 0).await?;

    // A reverb has three, and its own window opened by its own slot. The
    // compressor's editor is still open, but the two share a box and take
    // turns in it, so what is on screen is the one just opened — which is
    // also what makes the count of three below the reverb's alone.
    add_plugin(driver, REVERB).await?;
    open_plugin(driver, REVERB).await?;

    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(PLUGIN_OUTPUT, 3).await?;

    // Both are open all the same: two effects, two editors, two tabs.
    driver.wait_count(EDITOR_TAB, 2).await?;

    // The main output is what a plugin carries until it is told otherwise.
    let main = "[data-test='plugin-output'][data-output='0']";
    let wet = "[data-test='plugin-output'][data-output='2']";

    driver
        .wait_until("the main output to be the one chosen", async || {
            driver.find_one_by(main).await?.pressed().await
        })
        .await?;

    driver.find_one_by(wet).await?.click().await?;

    // The server never reports a change back to the client that made it, so
    // this is also the assertion that the local model was updated by the
    // same press that sent the request.
    driver
        .wait_until("the wet output to be the one chosen", async || {
            driver.find_one_by(wet).await?.pressed().await
        })
        .await?;

    // And it is the server's answer, not this browser's: a reload throws
    // away everything drawn here.
    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    // The arrangement comes back with it, so the rail is already open —
    // behind the editor that was in front when the page was left. It is
    // raised rather than asked for again: the strip's FX button opens the
    // *editor* once there are effects to edit, which is not what holds the
    // slots.
    raise_chain(driver).await?;
    driver
        .find_one_by("[data-test='plugin-slot'][data-kind='builtin:reverb']")
        .await?
        .click()
        .await?;

    driver
        .wait_until("the stored output to come back", async || {
            driver.find_one_by(wet).await?.pressed().await
        })
        .await?;

    Ok(())
}

/// The routing window follows a switch thrown on the effect's own window.
///
/// The in-chain switch is one fact drawn in two rooms, and the matrix redraws
/// for a plugin change made anywhere — the effect's editor, another browser —
/// not only for one made in the matrix itself. It sat showing the old answer
/// until something else happened to redraw it, because the one window drawn
/// from three stores was listening to two of them.
#[tracing::instrument(skip_all)]
pub async fn the_routing_window_follows_an_effects_own_switch(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const EDITOR_IN_CHAIN: &str = "[data-test='plugin-in-chain']";
    const ROUTING_IN_CHAIN: &str = "[data-test='routing-in-chain']";

    driver.wait_page("page-mix").await?;
    add_inputs(driver, 1).await?;
    press_effects(driver).await?;

    add_plugin(driver, COMPRESSOR).await?;
    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(EDITOR, 1).await?;

    // The editor stands in a side dock and the routing window in the centre,
    // so both switches are on screen at once.
    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX, 0).await?;

    driver
        .wait_until("the matrix to show the effect in its chain", async || {
            driver.find_one_by(ROUTING_IN_CHAIN).await?.pressed().await
        })
        .await?;

    // Thrown on the effect, read in the matrix.
    driver.press_nth(EDITOR_IN_CHAIN, 0).await?;

    driver
        .wait_until("the matrix to follow the effect's own switch", async || {
            Ok(!driver
                .find_one_by(ROUTING_IN_CHAIN)
                .await?
                .pressed()
                .await?)
        })
        .await?;

    Ok(())
}

/// An effect's own window reads its outputs and the links standing on them.
///
/// Below the parameters: what each output is producing, whether the chain
/// carries on with it, and every port a tap delivers it to. The links are made
/// in the routing window; what this asserts is that making one shows up where
/// the effect is being worked, without that window having to be open.
#[tracing::instrument(skip_all)]
pub async fn an_effects_window_reads_its_outputs_and_links(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const OUT_ROW: &str = "[data-test='plugin-out-row']";
    const OUT_CHAIN: &str = "[data-test='plugin-out-chain']";
    const OUT_TAP: &str = "[data-test='plugin-out-tap']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;
    press_effects(driver).await?;
    add_plugin(driver, REVERB).await?;
    open_plugin(driver, REVERB).await?;
    driver.wait_count(EDITOR, 1).await?;

    // Three outputs, each a row of the panel; the chain carries the main one,
    // and nothing is tapped anywhere yet.
    driver.wait_count(OUT_ROW, 3).await?;
    driver.wait_count(OUT_CHAIN, 1).await?;
    driver.wait_count(OUT_TAP, 0).await?;

    // Tap the main output into the one destination, from the window links are
    // made in. Three outputs against one port is three cells, main first.
    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX, 0).await?;
    driver.wait_count(TAP_OFF, 3).await?;
    driver.press_nth(TAP_OFF, 0).await?;
    driver.wait_count(TAP_ON, 1).await?;

    // And the effect's own window says so, naming the destination.
    driver.wait_count(OUT_TAP, 1).await?;
    driver.wait_texts(OUT_TAP, ["output1"]).await?;

    Ok(())
}

/// Whether the chain carries on with an effect is on the effect's own window,
/// beside which output it carries — the same switch the routing window offers,
/// saying the same words, because it is the same fact about the same slot.
///
/// On the plugin because that is where somebody working the effect is: taking a
/// reverb out of its chain is how it becomes a send, and having to open the
/// routing window to say so is a second window for a fact about the one already
/// open.
#[tracing::instrument(skip_all)]
pub async fn an_effect_is_taken_out_of_its_chain_from_its_own_window(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const IN_CHAIN: &str = "[data-test='plugin-in-chain']";

    driver.wait_page("page-mix").await?;
    add_inputs(driver, 1).await?;
    press_effects(driver).await?;

    add_plugin(driver, COMPRESSOR).await?;
    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(EDITOR, 1).await?;

    // On until somebody says otherwise, which is what a plugin in a chain
    // means.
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

    // And it is the server's: a reload is the only way to ask what was stored
    // rather than what this browser last drew.
    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    // The arrangement comes back with the page, so the rail is already open;
    // raising it and pressing the slot is what puts the editor back in front.
    raise_chain(driver).await?;
    open_plugin(driver, COMPRESSOR).await?;

    driver
        .wait_until("the effect to come back out of its chain", async || {
            Ok(!driver.find_one_by(IN_CHAIN).await?.pressed().await?)
        })
        .await?;

    Ok(())
}

/// A link survives the page being reloaded, which is the only way to ask what
/// the *server* holds rather than what this browser last drew.
#[tracing::instrument(skip_all)]
pub async fn a_link_is_stored_and_comes_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_inputs(driver, 2).await?;
    open_link(driver).await?;

    driver
        .find_one_by_xpath("//*[@data-test='plugin-source'][.='input2']")
        .await?
        .click()
        .await?;

    driver
        .wait_until("the link to name input2", async || {
            Ok(link_text(driver).await?.contains("input2"))
        })
        .await?;

    // Give the write time to reach the server, then throw away everything
    // this browser knows.
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    press_effects(driver).await?;

    driver
        .wait_until("the stored link to come back naming input2", async || {
            Ok(link_text(driver).await?.contains("input2"))
        })
        .await?;

    Ok(())
}
