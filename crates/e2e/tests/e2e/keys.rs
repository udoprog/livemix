//! Keying one of a plugin's inputs off another strip, from the effects window
//! and from the matrix.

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

/// One effect's own window, which a press on a slot opens -- separate from the
/// strip's own inline chain rail, which the FX button toggles into add/remove
/// mode directly.
const EDITOR: &str = "[data-test='plugin-editor']";

/// One effect editor's tab. A window behind another is still open; this is the
/// only thing on screen that says so.
const EDITOR_TAB: &str = "[data-tab^='plugin:']";

/// The gaps, once the FX button has put the rail in add mode. `.adding` is the
/// chain's own class for that, which is what tells a revealed gap from a
/// resting one.
const GAP: &str = ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']";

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
/// What an input reads, on the key input's row of the ports panel, and the
/// press choosing where on that source it is taken from.
const KEY_CHIP: &str = "[data-test='plugin-port-key']";
const TAP_PICK: &str = "[data-test='plugin-key-tap']";
const TAP: &str = "[data-test='select-option']";

/// The routing window, where an effect is a line inside its host channel's
/// group, hidden until that channel is asked to show its effects. Its outputs
/// run down the source axis and its detector stands across the destination one.
/// `.on` and `.off` are the toggle's own classes, which is how a made link is
/// told from an offered one.
const SHOW_FX_FROM: &str = "[data-axis='from'] [data-test='routing-fx']:not([aria-disabled])";
const SHOW_FX_TO: &str = "[data-axis='to'] [data-test='routing-fx']:not([aria-disabled])";
const ROUTING_EFFECT: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from']";
const EFFECT_COLUMN: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='to']";
const KEY_CELL: &str = "[data-test='routing-key-cell'] .livemix-link-toggle";
const KEY_ON: &str = "[data-test='routing-key-cell'] .livemix-link-toggle.livemix-on";
const KEY_OFF: &str = "[data-test='routing-key-cell'] .livemix-link-toggle.livemix-off";

/// The lower half of that section: one row per plugin output, one column per
/// destination channel. Free toggles rather than one-hot, because an output is a
/// source like any other and may feed as many destinations as it is pointed at.
const TAP_ON: &str = "[data-test='routing-tap-cell'] .livemix-link-toggle.livemix-on";
const TAP_OFF: &str = "[data-test='routing-tap-cell'] .livemix-link-toggle.livemix-off";

/// One row of the ports panel in an effect's own window, and the switch on it
/// saying whether the strip runs through that port.
const PORT_ROW: &str = "[data-test='plugin-port-row']";
const PORT_CHAIN: &str = "[data-test='plugin-port-chain']";

/// The switch for one named port, which is how a test says *the wet output*
/// rather than *the third row*.
fn port_chain(side: &str, port: u8) -> String {
    format!("{PORT_ROW}[data-side='{side}'][data-port='{port}'] {PORT_CHAIN}")
}

/// Make `count` input ports, leaving the surface locked again afterwards.
async fn add_inputs(driver: &mut TestDriver, count: usize) -> Result<()> {
    add_ports(driver, count, 0).await
}

/// Make `inputs` input ports and `outputs` output ports, leaving the surface
/// locked again afterwards.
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
    driver.press_nth(PORT_FX, 0).await
}

/// Put a compressor on `input1` and open its own window.
async fn open_compressor(driver: &mut TestDriver) -> Result<()> {
    press_effects(driver).await?;
    add_plugin(driver, COMPRESSOR).await?;
    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(EDITOR, 1).await?;
    Ok(())
}

/// Open the matrix at the compressor's key input, which is what a press on
/// that port does: the strip pinned across the top with the plugin's inputs
/// opened out, and every source down the side. Only `input2` may key it -- the
/// strip it runs on is refused -- so the two cells are that port's, and the key
/// input is the second of the plugin's two.
async fn open_key_port(driver: &mut TestDriver) -> Result<()> {
    let port =
        format!("{PORT_ROW}[data-side='input'][data-port='1'] [data-test='plugin-port-open']");

    driver.press_nth(&port, 0).await?;
    driver.wait_count(KEY_CELL, 2).await?;
    Ok(())
}

/// The same, and then make the key.
async fn key_off_input2(driver: &mut TestDriver) -> Result<()> {
    open_key_port(driver).await?;
    driver.press_nth(KEY_OFF, 1).await?;
    driver.wait_count(KEY_ON, 1).await?;
    Ok(())
}

/// Take the first gap the rail's add mode reveals, then pick a kind from the
/// menu. Assumes `press_effects` has already put the rail in add mode.
async fn add_plugin(driver: &mut TestDriver, kind: &str) -> Result<()> {
    let pick = pick(kind);
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(&pick, 1).await?;
    driver.find_one_by(&pick).await?.click().await?;
    Ok(())
}

/// Open one effect's own window, which is what a press on its slot does.
async fn open_plugin(driver: &mut TestDriver, kind: &str) -> Result<()> {
    let slot = slot(kind);
    driver.wait_count(&slot, 1).await?;
    driver.find_one_by(&slot).await?.click().await?;
    Ok(())
}

/// What the key input's row says it is reading, which is the whole of what the
/// link says without opening anything.
async fn key_text(driver: &TestDriver) -> Result<String> {
    driver
        .find_one_by(KEY_CHIP)
        .await?
        .prop("textContent")
        .await
}

/// Only a plugin that declares a key input has one to wire.
#[tracing::instrument(skip_all)]
pub async fn only_a_plugin_with_a_key_input_is_offered_one(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const IN_ROW: &str = "[data-test='plugin-port-row'][data-side='input']";

    driver.wait_page("page-mix").await?;

    add_inputs(driver, 1).await?;
    press_effects(driver).await?;

    add_plugin(driver, EQ).await?;
    open_plugin(driver, EQ).await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(IN_ROW, 1).await?;

    add_plugin(driver, COMPRESSOR).await?;
    open_plugin(driver, COMPRESSOR).await?;

    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(IN_ROW, 2).await?;
    driver.wait_texts(IN_ROW, ["in", "key"]).await?;

    Ok(())
}

/// The matrix refuses a key from the strip the plugin runs on, which would be a
/// signal keying itself.
#[tracing::instrument(skip_all)]
pub async fn a_plugin_is_not_offered_the_strip_it_runs_on(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const VOID_KEY: &str = "[data-test='routing-void'][data-why='routing-void-key']";

    driver.wait_page("page-mix").await?;

    add_inputs(driver, 2).await?;
    open_compressor(driver).await?;
    open_key_port(driver).await?;

    driver.wait_count(VOID_KEY, 2).await?;

    Ok(())
}

/// Making a link says so on the input's own row, which is what the link reads
/// as without opening anything.
#[tracing::instrument(skip_all)]
pub async fn keying_a_compressor_off_another_port_says_so(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_inputs(driver, 2).await?;
    open_compressor(driver).await?;

    driver.wait_count(KEY_CHIP, 0).await?;

    key_off_input2(driver).await?;

    driver
        .wait_until("the input's row to name input2", async || {
            Ok(key_text(driver).await?.contains("input2"))
        })
        .await?;

    Ok(())
}

/// A link carries where on the source it is tapped. The matrix makes the key;
/// the point on the source is a property of the key rather than a crossing, so
/// it is chosen on the input's own row -- and only once there is a key to carry
/// it.
#[tracing::instrument(skip_all)]
pub async fn a_link_carries_where_it_is_tapped(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_inputs(driver, 2).await?;
    open_compressor(driver).await?;

    driver.wait_count(TAP_PICK, 0).await?;

    key_off_input2(driver).await?;

    driver.wait_count(TAP_PICK, 1).await?;
    driver.wait_count(TAP, 0).await?;

    driver.find_one_by(TAP_PICK).await?.click().await?;
    driver.wait_count(TAP, 4).await?;

    let pre = "[data-test='select-option'][data-choice='pre']";
    driver.find_one_by(pre).await?.click().await?;

    driver.wait_count(TAP, 0).await?;

    driver.find_one_by(TAP_PICK).await?.click().await?;

    driver
        .wait_until("the pre-fader tap to be the one chosen", async || {
            driver.find_one_by(pre).await?.pressed().await
        })
        .await?;

    Ok(())
}

/// The matrix window makes and breaks the same links the effects window does.
#[tracing::instrument(skip_all)]
pub async fn the_matrix_makes_and_breaks_a_link(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_inputs(driver, 2).await?;
    open_compressor(driver).await?;

    driver.open_window("toolbar-routing").await?;

    driver.press_nth(SHOW_FX_FROM, 0).await?;
    driver.wait_count(ROUTING_EFFECT, 1).await?;

    driver.press_nth(SHOW_FX_TO, 0).await?;
    driver.wait_count(KEY_CELL, 2).await?;
    driver.wait_count(KEY_ON, 0).await?;

    driver.press_nth(KEY_OFF, 1).await?;
    driver.wait_count(KEY_ON, 1).await?;

    driver
        .wait_until("the effects window to agree", async || {
            Ok(key_text(driver).await?.contains("input2"))
        })
        .await?;

    driver.find_one_by(KEY_ON).await?.click().await?;
    driver.wait_count(KEY_ON, 0).await?;

    driver.wait_count(KEY_CHIP, 0).await?;

    Ok(())
}

/// The tap grid delivers a plugin output to an output port, and is a grid of
/// free toggles rather than a one-hot one.
///
/// **Nine cells, not six**: a reverb's three outputs against two output ports
/// *and* the desk's own `main` bus, which an effect on an input channel may feed
/// the way that channel's own send does.
#[tracing::instrument(skip_all)]
pub async fn the_matrix_taps_a_plugin_output_into_ports(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_ports(driver, 1, 2).await?;
    press_effects(driver).await?;
    add_plugin(driver, REVERB).await?;
    open_plugin(driver, REVERB).await?;
    driver.wait_count(EDITOR, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX_FROM, 0).await?;

    driver.wait_count(TAP_OFF, 9).await?;
    driver.wait_count(TAP_ON, 0).await?;

    driver.press_nth(TAP_OFF, 0).await?;
    driver.wait_count(TAP_ON, 1).await?;

    driver.press_nth(TAP_OFF, 0).await?;
    driver.wait_count(TAP_ON, 2).await?;

    driver.press_nth(TAP_ON, 0).await?;
    driver.wait_count(TAP_ON, 1).await?;

    Ok(())
}

/// **Every port a plugin has is on its own window, and the chain runs through
/// the ones switched into it.** More than one output switched in is a sum, so
/// the switches are free rather than one-hot.
#[tracing::instrument(skip_all)]
pub async fn every_port_of_a_plugin_is_shown_and_switched(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_inputs(driver, 1).await?;
    press_effects(driver).await?;

    add_plugin(driver, COMPRESSOR).await?;
    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(EDITOR, 1).await?;

    driver.wait_count(PORT_ROW, 3).await?;

    add_plugin(driver, REVERB).await?;
    open_plugin(driver, REVERB).await?;

    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(PORT_ROW, 4).await?;
    driver.wait_count(EDITOR_TAB, 2).await?;
    driver.snapshot("plugin-ports").await?;

    let main = port_chain("output", 0);
    let wet = port_chain("output", 2);

    driver
        .wait_until(
            "the main output to be the one the strip carries",
            async || {
                Ok(driver.find_one_by(&main).await?.pressed().await?
                    && !driver.find_one_by(&wet).await?.pressed().await?)
            },
        )
        .await?;

    driver.press_nth(&wet, 0).await?;

    driver
        .wait_until("both outputs to be summed into the strip", async || {
            Ok(driver.find_one_by(&main).await?.pressed().await?
                && driver.find_one_by(&wet).await?.pressed().await?)
        })
        .await?;

    driver.press_nth(&main, 0).await?;

    driver
        .wait_until("the wet output to be the one left carrying", async || {
            Ok(!driver.find_one_by(&main).await?.pressed().await?
                && driver.find_one_by(&wet).await?.pressed().await?)
        })
        .await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    let slot = "[data-test='plugin-slot'][data-kind='builtin:reverb']";
    driver.wait_count(slot, 1).await?;
    driver.find_one_by(slot).await?.click().await?;

    driver
        .wait_until("the stored ports to come back", async || {
            Ok(!driver.find_one_by(&main).await?.pressed().await?
                && driver.find_one_by(&wet).await?.pressed().await?)
        })
        .await?;

    Ok(())
}

/// The routing window follows a switch thrown on the effect's own window.
#[tracing::instrument(skip_all)]
pub async fn the_routing_window_follows_an_effects_own_switch(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const ROUTING_IN_CHAIN: &str = "[data-test='routing-in-chain']";

    driver.wait_page("page-mix").await?;
    add_inputs(driver, 1).await?;
    press_effects(driver).await?;

    add_plugin(driver, COMPRESSOR).await?;
    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(EDITOR, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX_FROM, 0).await?;

    driver
        .wait_until("the matrix to show the effect in its chain", async || {
            driver.find_one_by(ROUTING_IN_CHAIN).await?.pressed().await
        })
        .await?;

    driver.press_nth(&port_chain("output", 0), 0).await?;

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

/// An effect's own window reads its ports and the links standing on them, and a
/// press on an output opens the matrix the other way up from a press on an
/// input: the strip pinned down the *side* with the plugin's outputs opened out,
/// and every destination across the top.
#[tracing::instrument(skip_all)]
pub async fn an_effects_window_reads_its_outputs_and_links(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const OUT_ROW: &str = "[data-test='plugin-port-row'][data-side='output']";
    const IN_ROW: &str = "[data-test='plugin-port-row'][data-side='input']";
    const OUT_TAP: &str = "[data-test='plugin-out-tap']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;
    press_effects(driver).await?;
    add_plugin(driver, REVERB).await?;
    open_plugin(driver, REVERB).await?;
    driver.wait_count(EDITOR, 1).await?;

    driver.wait_count(IN_ROW, 1).await?;
    driver.wait_count(OUT_ROW, 3).await?;
    driver.wait_count(OUT_TAP, 0).await?;

    let out = format!("{OUT_ROW}[data-port='0'] [data-test='plugin-port-open']");
    driver.press_nth(&out, 0).await?;

    driver.wait_count(ROUTING_EFFECT, 3).await?;
    driver.wait_count(EFFECT_COLUMN, 0).await?;

    driver.wait_count(TAP_OFF, 3).await?;
    driver.press_nth(TAP_OFF, 0).await?;
    driver.wait_count(TAP_ON, 1).await?;

    driver.wait_count(OUT_TAP, 1).await?;
    driver.wait_texts(OUT_TAP, ["output1"]).await?;

    // Breaking the link takes the chip with it: a tap that delivers nowhere is
    // not a tap, and a chip is the window's word for one.
    driver.press_nth(TAP_ON, 0).await?;
    driver.wait_count(TAP_OFF, 3).await?;
    driver.wait_count(OUT_TAP, 0).await?;

    Ok(())
}

/// Whether the chain carries on with an effect is on the effect's own window,
/// against the port that carries it — the same switch the routing window
/// offers, saying the same words, because it is the same fact about the same
/// port of the same slot.
#[tracing::instrument(skip_all)]
pub async fn an_effect_is_taken_out_of_its_chain_from_its_own_window(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    let in_chain = port_chain("output", 0);
    let in_chain = in_chain.as_str();

    driver.wait_page("page-mix").await?;
    add_inputs(driver, 1).await?;
    press_effects(driver).await?;

    add_plugin(driver, COMPRESSOR).await?;
    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(EDITOR, 1).await?;

    ensure!(
        driver.find_one_by(in_chain).await?.pressed().await?,
        "an effect came up already taken out of the chain it is in"
    );

    driver.press_nth(in_chain, 0).await?;

    driver
        .wait_until("the effect to be taken out of its chain", async || {
            Ok(!driver.find_one_by(in_chain).await?.pressed().await?)
        })
        .await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    open_plugin(driver, COMPRESSOR).await?;

    driver
        .wait_until("the effect to come back out of its chain", async || {
            Ok(!driver.find_one_by(in_chain).await?.pressed().await?)
        })
        .await?;

    Ok(())
}

/// A link survives the page being reloaded, which is the only way to ask what
/// the *server* holds rather than what this browser last drew. Read back off the
/// matrix rather than the effect's window, because the window the port press
/// opened is the one the layout restores.
#[tracing::instrument(skip_all)]
pub async fn a_link_is_stored_and_comes_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_inputs(driver, 2).await?;
    open_compressor(driver).await?;
    key_off_input2(driver).await?;

    driver
        .wait_until("the link to name input2", async || {
            Ok(key_text(driver).await?.contains("input2"))
        })
        .await?;

    driver.reload().await?;

    driver.wait_count(KEY_ON, 1).await?;

    Ok(())
}

/// **An input keyed off an earlier effect in the same chain.** Only the
/// effects before it are offered, choosing one takes the input off the chain,
/// and the choice is stored and comes back.
#[tracing::instrument(skip_all)]
pub async fn an_input_is_keyed_off_an_earlier_effect(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const KEY_ROW: &str = "[data-test='plugin-port-row'][data-side='input'][data-port='1']";
    const OTHER: &str = "[data-test='select-option']:not([data-choice='none'])";

    let listen = format!("{KEY_ROW} [data-test='plugin-key-plugin']");

    driver.wait_page("page-mix").await?;

    add_inputs(driver, 1).await?;
    press_effects(driver).await?;

    add_plugin(driver, EQ).await?;
    driver.wait_count(GAP, 3).await?;

    driver.press_nth(GAP, 1).await?;
    let compressor = pick(COMPRESSOR);
    driver.wait_count(&compressor, 1).await?;
    driver.find_one_by(&compressor).await?.click().await?;

    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(&listen, 1).await?;

    driver.find_one_by(&listen).await?.click().await?;
    driver.wait_count(TAP, 2).await?;
    driver.find_one_by(OTHER).await?.click().await?;
    driver.wait_count(TAP, 0).await?;

    let reads_eq = async |driver: &TestDriver| -> Result<bool> {
        let text = driver
            .find_one_by(&listen)
            .await?
            .prop("textContent")
            .await?;
        Ok(text.contains("EQ"))
    };

    driver
        .wait_until("the key input to listen to the EQ", async || {
            reads_eq(driver).await
        })
        .await?;

    driver
        .wait_count(&format!("{KEY_ROW} {PORT_CHAIN}[aria-pressed='false']"), 1)
        .await?;

    driver.reload().await?;

    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(EDITOR, 1).await?;

    driver
        .wait_until("the key to come back from storage", async || {
            reads_eq(driver).await
        })
        .await?;

    Ok(())
}

/// **A strip's menu opens the matrix on its own chain alone.** An EQ (one in,
/// one out) and a compressor (in and key, one out) on `input1`, a reverb (one
/// in, three outs) on `input2`: only the first two effects' ports stand on the
/// matrix, two outputs down the side and three inputs across the top.
#[tracing::instrument(skip_all)]
pub async fn a_strips_menu_opens_routing_on_its_own_chain(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const CHAIN_CHIP: &str = "[data-test='routing-filter-chain-chip']";
    const MATRIX: &str = "[data-test='routing-matrix']";

    driver.wait_page("page-mix").await?;

    add_inputs(driver, 2).await?;

    press_effects(driver).await?;
    add_plugin(driver, EQ).await?;
    driver.wait_count(slot(EQ).as_str(), 1).await?;
    add_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(slot(COMPRESSOR).as_str(), 1).await?;
    press_effects(driver).await?;

    driver.press_nth(PORT_FX, 1).await?;
    add_plugin(driver, REVERB).await?;
    driver.wait_count(slot(REVERB).as_str(), 1).await?;
    driver.press_nth(PORT_FX, 1).await?;

    driver.strip_menu(STRIP_MENU, 0, "routes-chain").await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(ROUTING_EFFECT, 2).await?;
    driver.wait_count(EFFECT_COLUMN, 3).await?;
    driver.wait_count(CHAIN_CHIP, 2).await?;

    Ok(())
}

/// **The matrix makes a feed from one effect's output into a later effect's
/// input, and the effect's own window says so.** A reverb (one in; out, dry and
/// wet) before a compressor (in and key; out) on `input1`: the reverb's three
/// outputs against the compressor's two inputs are six feeds on offer, and the
/// six crossings that would run backward or into the effect itself are inert.
#[tracing::instrument(skip_all)]
pub async fn the_matrix_feeds_one_effect_into_a_later_one(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const MATRIX: &str = "[data-test='routing-matrix']";
    const FEED: &str = "[data-test='routing-feed-cell']";
    const FEED_OFF: &str = "[data-test='routing-feed-cell'] .livemix-link-toggle.livemix-off";
    const FEED_ON: &str = "[data-test='routing-feed-cell'] .livemix-link-toggle.livemix-on";
    const BACKWARD: &str = "[data-test='routing-void'][data-why='routing-void-feed-back']";
    const KEY_ROW: &str = "[data-test='plugin-port-row'][data-side='input'][data-port='1']";
    const ROUTING_WINDOW: &str = "[data-window^='routing']";

    let listen = format!("{KEY_ROW} [data-test='plugin-key-plugin']");

    driver.wait_page("page-mix").await?;

    add_inputs(driver, 1).await?;
    press_effects(driver).await?;

    add_plugin(driver, REVERB).await?;
    driver.wait_count(GAP, 3).await?;

    driver.press_nth(GAP, 1).await?;
    let compressor = pick(COMPRESSOR);
    driver.wait_count(&compressor, 1).await?;
    driver.find_one_by(&compressor).await?.click().await?;
    driver.wait_count(slot(COMPRESSOR).as_str(), 1).await?;
    press_effects(driver).await?;

    driver.strip_menu(STRIP_MENU, 0, "routes-chain").await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(FEED_OFF, 6).await?;
    driver.wait_count(BACKWARD, 6).await?;
    driver
        .wait_count(format!("{BACKWARD} .livemix-link-toggle").as_str(), 0)
        .await?;

    driver.snapshot("routing-chain-feeds").await?;

    let wet_into_key = driver.find_all(By::Css(FEED)).await?;
    let control = wet_into_key
        .get(5)
        .context("the sixth feed crossing")?
        .attr("data-control")
        .await?;

    ensure!(
        control.contains(":2:") && control.ends_with(":1:*:*"),
        "the last feed crossing is not wet into key: {control}"
    );

    driver.press_nth(FEED_OFF, 5).await?;
    driver.wait_count(FEED_ON, 1).await?;

    driver.set_window_size(340, 900).await?;
    driver.wait_count(FEED_ON, 1).await?;
    driver.snapshot("routing-chain-feeds-narrow").await?;
    driver.set_window_size(1600, 900).await?;

    driver.close_window(ROUTING_WINDOW).await?;
    driver.wait_count(MATRIX, 0).await?;

    open_plugin(driver, COMPRESSOR).await?;
    driver.wait_count(EDITOR, 1).await?;
    driver.wait_count(&listen, 1).await?;

    driver
        .wait_until(
            "the key input to read the reverb's wet output",
            async || {
                let text = driver
                    .find_one_by(&listen)
                    .await?
                    .prop("textContent")
                    .await?;

                Ok(text.contains("wet"))
            },
        )
        .await?;

    driver
        .wait_count(&format!("{KEY_ROW} {PORT_CHAIN}[aria-pressed='false']"), 1)
        .await?;

    Ok(())
}
