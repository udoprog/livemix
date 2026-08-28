//! The control surface: a grid of live references to controls living elsewhere.

use e2e::TestDriver;
use e2e::prelude::*;

/// The mixer's Edit toggle and the press that makes an input port while the
/// surface is unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";

/// One input port's strip, and the mute on it. The mute is what most of these
/// press: it is a switch, so what it is worth can be read without measuring
/// anything.
const PORT_STRIP: &str = "strip[data-target-type='port']";
const PORT_MUTE: &str = "strip[data-target-type='port'] [data-test='mute']";

/// The window a surface appears in. What makes one is `TestDriver::add_surface`,
/// which is three presses now: the windows menu, its run of surfaces, and the
/// row that makes another.
const SURFACE_WINDOW: &str = "[data-window^='surface:']";
const SURFACE: &str = "[data-test='surface']";

/// A cell on the surface, and the control drawn in it.
const CELL: &str = "[data-test='surface-cell']";
const CONTROL: &str = "[data-test='control']";

/// Every square no cell covers, drawn only while the surface is unlocked, and
/// the button that says how many rows there are. It is a `NumberSelect`: the
/// offered heights are behind it and a field for one that is not on the list is
/// under those. `ROW_CHOICES` leads with the shortest surface, so the first row
/// of the menu is asking for two.
const EMPTY: &str = "[data-test='surface-empty']";
const ROWS: &str = "[data-test='surface-rows']";
const ROWS_CUSTOM: &str = "[data-test='surface-rows-custom']";
const OPTION: &str = "[data-test='select-option']";

/// The switch a cell draws for a control that switches. The cell around it is
/// what a right-click is aimed at (every cell carries its address, whatever it
/// is drawn as); this is the part that is actually pressed and read.
const CONTROL_TOGGLE: &str = "[data-test='control-toggle']";

/// The menu a right-click opens, and the rows in it.
const MENU: &str = "[data-test='control-menu']";
const ADD_TO_NEW: &str = "[data-test='control-add-new']";
const ADD_TO: &str = "[data-test='control-add']";
const REMOVE_FROM: &str = "[data-test='control-remove']";
const WIDGET: &str = "[data-test='control-widget']";

/// The pencil that unlocks a surface, in the surface window's own titlebar.
const SURFACE_EDIT: &str =
    "//*[@data-window[starts-with(., 'surface:')]]//*[@data-test='surface-edit']";

/// The tabs that raise the mixer and the surface.
const MIX_TAB: &str = "[data-tab^='mix:']";
const SURFACE_TAB: &str = "[data-tab^='surface:']";

/// Bring one window to the front of the box it shares, if it is sharing one.
async fn raise(driver: &mut TestDriver, tab: &str) -> Result<()> {
    for tab in driver.find_all(By::Css(tab)).await? {
        tab.click().await?;
    }

    Ok(())
}

/// Make one input port, which is what there is to take a control from.
async fn add_input(driver: &mut TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// Right-click the input's mute and put it on a surface of its own.
async fn mute_onto_a_new_surface(driver: &mut TestDriver) -> Result<()> {
    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    driver.wait_count(CELL, 1).await?;
    Ok(())
}

/// Whether the mute on the strip is pressed. Read from the strip rather than
/// from the cell, since the whole point is that the two are one control.
async fn strip_muted(driver: &mut TestDriver) -> Result<bool> {
    raise(driver, MIX_TAB).await?;
    driver.find_one_by(PORT_MUTE).await?.pressed().await
}

/// A right-click over a control offers it, and taking the offer opens a surface
/// with that one control on it.
#[tracing::instrument(skip_all)]
pub async fn a_right_click_puts_a_control_on_a_surface(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    // Nothing is on offer until something is right-clicked.
    driver.wait_count(MENU, 0).await?;
    driver.wait_count(SURFACE_WINDOW, 0).await?;

    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    driver.find_one_by(ADD_TO_NEW).await?.click().await?;

    // The surface is made and shown in one gesture, with the control on it.
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    driver.wait_count(SURFACE, 1).await?;
    driver.wait_count(CELL, 1).await?;
    driver.wait_count(CONTROL, 1).await?;

    // And the menu is gone: it answered.
    driver.wait_count(MENU, 0).await?;
    Ok(())
}

/// The second right-click is the browser's.
#[tracing::instrument(skip_all)]
pub async fn a_second_right_click_is_the_browsers(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 0).await?;
    Ok(())
}

/// A right-click over something that is no control at all leaves everything
/// alone, which is what keeps the gesture from being taken over wholesale.
#[tracing::instrument(skip_all)]
pub async fn a_right_click_over_nothing_offers_nothing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.find_one_by("toolbar").await?.context_click().await?;
    driver.wait_count(MENU, 0).await?;
    Ok(())
}

/// A cell is the control, not a picture of it: pressing it on the surface moves
/// the strip, and pressing the strip moves the cell.
#[tracing::instrument(skip_all)]
pub async fn a_cell_and_the_control_it_names_are_one_control(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    mute_onto_a_new_surface(driver).await?;

    ensure!(!strip_muted(driver).await?, "the mute starts out off");

    // Pressed on the surface, read on the strip.
    raise(driver, SURFACE_TAB).await?;
    driver.find_one_by(CONTROL_TOGGLE).await?.click().await?;

    raise(driver, MIX_TAB).await?;
    driver
        .wait_until("the strip to be muted from the surface", async || {
            driver.find_one_by(PORT_MUTE).await?.pressed().await
        })
        .await?;

    // Pressed on the strip, read on the surface. The cell has to have
    // *subscribed* to the part of the model it draws from: nothing tells it
    // otherwise, since the server never reports a change back to the client
    // that made it.
    driver.find_one_by(PORT_MUTE).await?.click().await?;

    raise(driver, SURFACE_TAB).await?;
    driver
        .wait_until("the cell to follow the strip back", async || {
            Ok(!driver.find_one_by(CONTROL_TOGGLE).await?.pressed().await?)
        })
        .await?;

    Ok(())
}

/// What a cell is drawn as can be changed, and only to something the control can
/// honestly wear.
#[tracing::instrument(skip_all)]
pub async fn a_cell_is_drawn_as_the_control_allows(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    mute_onto_a_new_surface(driver).await?;

    // A switch by default, which is what a mute is.
    raise(driver, SURFACE_TAB).await?;
    driver
        .wait_count("[data-test='control'][data-widget='toggle']", 1)
        .await?;

    driver.find_one_by(CONTROL).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    // Every widget offered is one a switch can be. A fader has no travel to
    // sweep here, so it is not among them.
    let offered = driver.find_all(By::Css(WIDGET)).await?;
    ensure!(!offered.is_empty(), "a cell is offered no widget at all");
    driver
        .wait_count("[data-test='control-widget'][data-widget='fader']", 0)
        .await?;

    driver
        .find_one_by("[data-test='control-widget'][data-widget='readout']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='control'][data-widget='readout']", 1)
        .await?;
    Ok(())
}

/// A control already on a surface is offered the way back off it, and taking
/// that leaves the surface empty rather than leaving a cell drawing nothing.
#[tracing::instrument(skip_all)]
pub async fn a_control_can_be_taken_back_off_a_surface(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    mute_onto_a_new_surface(driver).await?;

    // The same control right-clicked again is offered removal rather than a
    // second copy of itself: two cells for one fader is a surface saying one
    // thing twice. Asked of the strip, so this is also the menu knowing what
    // is on a surface it is not being opened over.
    raise(driver, MIX_TAB).await?;
    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(REMOVE_FROM, 1).await?;
    driver.wait_count(ADD_TO, 0).await?;

    driver.find_one_by(REMOVE_FROM).await?.click().await?;

    // The surface is still there; it is simply empty.
    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(CELL, 0).await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    Ok(())
}

/// A surface is stored against the session, so it comes back with everything
/// on it: the cell, and what that cell is drawn as.
#[tracing::instrument(skip_all)]
pub async fn a_surface_comes_back_with_what_was_put_on_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    mute_onto_a_new_surface(driver).await?;

    // Drawn as something other than its default, so what comes back proves
    // the cell was stored rather than rebuilt from the control's own answer.
    raise(driver, SURFACE_TAB).await?;
    driver.find_one_by(CONTROL).await?.context_click().await?;
    driver
        .find_one_by("[data-test='control-widget'][data-widget='readout']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='control'][data-widget='readout']", 1)
        .await?;

    driver.reload().await?;

    // Waited for by the surface rather than by `data-page`: that is written
    // by the *mixer*, and the surface comes back in front of it in the box
    // they share, so the mixer does not render and never writes it. What is
    // being waited for here is what is being asserted anyway.
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    driver.wait_count(CELL, 1).await?;
    driver
        .wait_count("[data-test='control'][data-widget='readout']", 1)
        .await?;
    Ok(())
}

/// What a surface *is* — its name, how wide it reads, and the squares a control
/// can be moved into — appears only while it is unlocked.
#[tracing::instrument(skip_all)]
pub async fn a_surface_is_arranged_only_while_it_is_unlocked(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    mute_onto_a_new_surface(driver).await?;

    // Locked, a surface is controls and nothing else.
    raise(driver, SURFACE_TAB).await?;
    driver.wait_count("[data-test='surface-name']", 0).await?;
    driver.wait_count("[data-test='surface-empty']", 0).await?;
    driver.wait_count("[data-test='surface-remove']", 0).await?;

    driver
        .find_one_by_xpath(SURFACE_EDIT)
        .await?
        .click()
        .await?;

    driver.wait_count("[data-test='surface-name']", 1).await?;
    driver.wait_count("[data-test='surface-remove']", 1).await?;

    // Every square nothing covers is somewhere a control could go, and the
    // one cell on the surface covers exactly one of them.
    let empties = driver
        .find_all(By::Css("[data-test='surface-empty']"))
        .await?
        .len();
    ensure!(empties > 0, "an unlocked surface offers nowhere to drop");

    driver
        .find_one_by_xpath(SURFACE_EDIT)
        .await?
        .click()
        .await?;
    driver.wait_count("[data-test='surface-name']", 0).await?;
    driver.wait_count("[data-test='surface-empty']", 0).await?;
    Ok(())
}

/// A surface can be made empty from the toolbar, and a control put on *that*
/// one rather than on a new one.
#[tracing::instrument(skip_all)]
pub async fn a_control_can_be_added_to_a_surface_that_already_exists(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.add_surface().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    driver.wait_count(CELL, 0).await?;

    // With one already there, the menu offers it by name beside the offer of
    // a new one.
    raise(driver, MIX_TAB).await?;
    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(ADD_TO, 1).await?;

    // The camera for the menu's own shape: a row per surface, each carrying the
    // colour that tells it from the next. Left in — what this test is about is
    // the offer being legible, and that is a question about a picture.
    driver.snapshot("control-menu").await?;
    driver.find_one_by(ADD_TO).await?.click().await?;

    // On the surface that was already open, not a second one.
    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(CELL, 1).await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    Ok(())
}

/// How many rows a surface reads in is a choice, and it is the session's.
#[tracing::instrument(skip_all)]
pub async fn a_surface_reads_in_the_rows_it_is_given(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    mute_onto_a_new_surface(driver).await?;

    raise(driver, SURFACE_TAB).await?;
    driver
        .find_one_by_xpath(SURFACE_EDIT)
        .await?
        .click()
        .await?;

    // Eight columns by four rows to begin with, one square of which the
    // mute is standing on.
    driver.wait_count(EMPTY, 8 * 4 - 1).await?;

    driver.press_nth(ROWS, 0).await?;
    driver.snapshot("surface-grid-menu").await?;
    driver.press_nth(OPTION, 0).await?;
    driver.wait_count(EMPTY, 8 * 2 - 1).await?;

    // And a height none of them offers is typed into the field beside them,
    // which is the whole reason the list is a menu rather than a run of
    // buttons: five heights is what anybody reaches for and not what anybody
    // may have.
    driver.press_nth(ROWS, 0).await?;
    let field = driver.find_one_by(ROWS_CUSTOM).await?;
    field.clear().await?;
    field.send_keys("5\u{e007}").await?;
    driver.wait_count(EMPTY, 8 * 5 - 1).await?;

    // Committing what was typed puts the menu away, exactly as picking does.
    driver.wait_count(OPTION, 0).await?;

    driver.press_nth(ROWS, 0).await?;
    driver.press_nth(OPTION, 0).await?;
    driver.wait_count(EMPTY, 8 * 2 - 1).await?;

    // And it is the surface's rather than this browser's: it comes back.
    // The lock deliberately does not — a mode that outlived the session it
    // was needed in is a mode nobody remembers turning on — so the pencil is
    // pressed again to see the squares at all.
    driver.reload().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    raise(driver, SURFACE_TAB).await?;
    driver.press_nth(By::XPath(SURFACE_EDIT), 0).await?;
    driver.wait_count(EMPTY, 8 * 2 - 1).await?;
    Ok(())
}

/// A cell is still addressable while the surface it sits on is being arranged.
#[tracing::instrument(skip_all)]
pub async fn a_cell_is_addressable_while_the_surface_is_unlocked(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    mute_onto_a_new_surface(driver).await?;

    raise(driver, SURFACE_TAB).await?;
    driver
        .find_one_by_xpath(SURFACE_EDIT)
        .await?
        .click()
        .await?;
    driver.wait_count("[data-test='surface-name']", 1).await?;

    driver.find_one_by(CONTROL).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    // And what it offers answers, which is the half that says the menu is
    // the real one rather than something merely on screen.
    driver
        .find_one_by("[data-test='control-widget'][data-widget='readout']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='control'][data-widget='readout']", 1)
        .await?;
    Ok(())
}

/// The bin on a cell takes that control off the surface.
#[tracing::instrument(skip_all)]
pub async fn the_bin_takes_a_control_off_the_surface(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    mute_onto_a_new_surface(driver).await?;

    raise(driver, SURFACE_TAB).await?;
    driver
        .find_one_by_xpath(SURFACE_EDIT)
        .await?
        .click()
        .await?;

    driver
        .find_one_by("[data-test='surface-remove']")
        .await?
        .click()
        .await?;

    driver.wait_count(CELL, 0).await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    Ok(())
}

/// A plugin's parameter is addressable exactly as a strip's control is, which is
/// the whole claim the addressing makes: one name for any control anywhere.
#[tracing::instrument(skip_all)]
pub async fn a_plugin_parameter_carries_an_address(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    // Open the strip's chain, add an effect, and open its controls.
    driver
        .find_one_by("strip[data-target-type='port'] [data-test='plugins']")
        .await?
        .click()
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
        .find_one_by("[data-test='plugin-pick'][data-kind='builtin:reverb']")
        .await?
        .click()
        .await?;

    driver
        .find_one_by("[data-test='plugin-slot'][data-kind='builtin:reverb']")
        .await?
        .click()
        .await?;

    // Every parameter row says which control it is. The address is on the
    // *row* rather than on the slider inside it, so a right-click landing on
    // the name or the reading resolves the same way.
    const PARAM: &str = "[data-test='plugin-editor'] .plugin-param";
    const ADDRESSED: &str = "[data-test='plugin-editor'] .plugin-param[data-control]";

    let rows = driver.find_all(By::Css(PARAM)).await?.len();
    ensure!(rows > 0, "the reverb draws no parameters");
    driver.wait_count(ADDRESSED, rows).await?;

    // And it is a *parameter's* address: named by the chain it is in, the
    // effect, and the key, which is what `fx:` leads.
    for row in driver.find_all(By::Css(ADDRESSED)).await? {
        let address = row.attr("data-control").await?;

        ensure!(
            address.starts_with("fx:") && address.contains('/'),
            "a parameter row is addressed as {address:?}"
        );
    }

    Ok(())
}

/// **A control in a menu is still a control.**
#[tracing::instrument(skip_all)]
pub async fn a_control_inside_the_strips_menu_can_still_be_taken(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    /// The strip's menu button, and the trim knob that is now behind it.
    const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const TRIM: &str = ".rotary[data-control]";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    // Not on the strip, which is the whole point of the move.
    driver.wait_count(TRIM, 0).await?;

    driver.press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(TRIM, 1).await?;

    // And it says which control it is, wherever it is drawn.
    let address = driver.find_one_by(TRIM).await?.attr("data-control").await?;

    ensure!(
        address.ends_with("/trim"),
        "the trim in a strip's menu is addressed as {address:?}"
    );

    // The gesture itself: a right-click over it offers it, through the
    // backdrop the menu put over the page.
    driver.find_one_by(TRIM).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    // And the menu the control lives in is still up under it. It used to go
    // down on the way past, so what was being aimed at was gone by the time the
    // offer arrived, and the next control was the whole walk again.
    driver.wait_count(TRIM, 1).await?;

    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    driver.wait_count(CELL, 1).await?;
    driver.wait_count(TRIM, 1).await?;

    // What landed is the trim and not something else that happened to be
    // under the pointer.
    let taken = driver
        .find_one_by(CONTROL)
        .await?
        .attr("data-control")
        .await?;

    ensure!(
        taken == address,
        "the surface took {taken:?}, not {address:?}"
    );

    Ok(())
}

/// A right-click inside a menu that is *not* over a control leaves everything
/// alone: the menu stands and nothing of ours opens in front of it.
#[tracing::instrument(skip_all)]
pub async fn a_right_click_inside_a_menu_leaves_it_standing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const TRIM: &str = ".rotary[data-control]";
    const HEADER: &str = ".context-menu .context-menu-header";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(TRIM, 1).await?;

    driver.find_one_by(HEADER).await?.context_click().await?;
    driver.wait_count(TRIM, 1).await?;
    driver.wait_count(MENU, 0).await?;

    // The backdrop still answers for what it covers, which is everything else.
    driver
        .find_one_by(".context-catcher")
        .await?
        .context_click()
        .await?;
    driver.wait_count(TRIM, 0).await?;

    Ok(())
}

/// **A borrowed knob says what it is, in the mixer's own words.**
#[tracing::instrument(skip_all)]
pub async fn a_knob_on_a_surface_says_what_it_is(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const KNOBS: &str = ".rotary[data-control]";
    const CAPTION: &str = ".rotary[data-control] .rotary-label";
    const CELL_CAPTION: &str = "[data-test='surface-cell'] .rotary-label";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    // Stereo, so the strip carries a balance beside its trim. One knob would
    // not show the thing this is about: two of them borrowed from one channel.
    driver.strip_menu(STRIP_MENU, 0, "config").await?;
    driver.choose("kind", "stereo").await?;
    driver.close_menu().await?;
    raise(driver, MIX_TAB).await?;

    // What the strip prints under each dial, which is what a surface has to
    // print too — read rather than spelled out here, so this asserts the two
    // agree rather than asserting a pair of strings twice.
    driver.press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(KNOBS, 2).await?;
    let on_strip = driver.find_all_texts(CAPTION).await?;

    ensure!(
        on_strip.len() == 2 && on_strip.iter().all(|c| !c.is_empty()),
        "a stereo input's menu should hold a trim and a balance, both captioned: {on_strip:?}"
    );

    // The first onto a surface of its own, the second onto that one. The menu
    // goes down with the press, so the strip's menu is opened again between.
    driver.find_all(By::Css(KNOBS)).await?[0]
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;

    driver.close_menu().await?;
    raise(driver, MIX_TAB).await?;
    driver.press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(KNOBS, 2).await?;
    driver.find_all(By::Css(KNOBS)).await?[1]
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(ADD_TO).await?.click().await?;

    driver.close_menu().await?;
    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(CELL, 2).await?;

    let expected: [&str; 2] = [&on_strip[0], &on_strip[1]];
    driver.wait_texts(CELL_CAPTION, expected).await?;
    driver.snapshot("knobs-on-a-surface").await?;

    Ok(())
}

/// **The menu names the control it was opened over, and says what it does.**
#[tracing::instrument(skip_all)]
pub async fn the_menu_names_the_control_it_was_opened_over(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const TRIM: &str = ".rotary[data-control]";
    // Scoped to *this* menu. A control inside a strip's menu is still a control,
    // so right-clicking one leaves two popovers stacked and a bare
    // `.context-menu-header` finds both.
    const HEADER: &str = ".context-menu.control-menu .context-menu-header";
    const HELP: &str = ".context-menu.control-menu .context-menu-header .form-help";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    // The mute first. Whatever the heading reads, it has to hold both the
    // control and the strip, and the mark carrying the sentence has to be there.
    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(HELP, 1).await?;

    let over_mute = driver.find_one_by(HEADER).await?.text().await?;
    ensure!(
        over_mute.contains("input1"),
        "the menu should name the strip: {over_mute:?}"
    );

    driver.close_menu().await?;
    driver.wait_count(MENU, 0).await?;

    // And the trim on the same strip, which must not read the same.
    driver.press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(TRIM, 1).await?;
    driver.find_one_by(TRIM).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    let over_trim = driver.find_one_by(HEADER).await?.text().await?;
    ensure!(
        over_trim.contains("input1"),
        "the menu should name the strip: {over_trim:?}"
    );
    ensure!(
        over_trim != over_mute,
        "two controls on one strip opened menus headed the same: {over_trim:?}"
    );

    driver.snapshot("control-menu-named").await?;
    Ok(())
}

/// **A knob is drawn to the box it is given, and only a surface gives it one.**
#[tracing::instrument(skip_all)]
pub async fn a_knob_is_drawn_to_the_box_it_is_given(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const TRIM: &str = ".rotary[data-control]";
    const DIAL: &str = ".rotary-dial";
    const FILLED: &str = ".rotary-fill .rotary-dial";

    // Room enough that a cell is bigger than a knob, or there is nothing here to
    // tell apart; see `TestDriver::set_window_size`.
    driver.set_window_size(1400, 1000).await?;
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    // Read where it lives first: adding it to a surface takes the menu holding
    // it down with the press.
    driver.press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(TRIM, 1).await?;
    let on_strip = px(&driver.find_one_by(DIAL).await?.css("width").await?);

    driver.find_one_by(TRIM).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;

    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(FILLED, 1).await?;

    // The cell it landed in, and the dial that had to fit inside it.
    let cell = driver.find_one_by(CELL).await?;
    let (room, tall) = (
        px(&cell.css("width").await?),
        px(&cell.css("height").await?),
    );

    let in_cell = px(&driver.find_one_by(FILLED).await?.css("width").await?);
    driver.snapshot("knob-in-a-cell").await?;

    ensure!(
        in_cell > on_strip,
        "a knob in a {room:.0}x{tall:.0} cell came out {in_cell:.0}px, \
         the {on_strip:.0}px it is drawn at on a strip"
    );

    // And it is still a knob in a cell rather than a circle painted over one:
    // fitted to the *smaller* side, whichever that is.
    ensure!(
        in_cell <= room && in_cell <= tall,
        "a {in_cell:.0}px dial does not fit a {room:.0}x{tall:.0} cell"
    );

    // Squeezing the window squeezes the cell, and the knob follows it down —
    // which is the half of "flexible" a fixed size could never do.
    driver.set_window_size(700, 560).await?;

    driver
        .wait_until("the knob to give up its room", async || {
            Ok(px(&driver.find_one_by(FILLED).await?.css("width").await?) < in_cell)
        })
        .await?;

    Ok(())
}

/// A computed length, which is always in pixels and always has the unit on it.
fn px(value: &str) -> f64 {
    value.trim_end_matches("px").parse().unwrap_or_default()
}

/// **A surface outlives the window it is drawn in.**
#[tracing::instrument(skip_all)]
pub async fn a_closed_surface_is_kept_and_reopened_from_the_windows_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const RUN: &str = "toolbar-surfaces";
    const OPEN: &str = "[data-test='surfaces-open']";
    const FORGET: &str = "[data-test='surfaces-forget']";
    const FORGET_CONFIRM: &str = "[data-test='surfaces-forget-confirm']";
    const CLOSE: &str =
        "//*[@data-window[starts-with(., 'surface:')]]//*[@data-test='window-close']";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    mute_onto_a_new_surface(driver).await?;

    // Closed, and the surface with the mute on it is still a surface.
    driver.press_nth(By::XPath(CLOSE), 0).await?;
    driver.wait_count(SURFACE_WINDOW, 0).await?;

    driver.open_windows_run(RUN).await?;
    driver.wait_count(OPEN, 1).await?;

    // The camera for the run. Left in: it is a list of made things inside a
    // popover, which is a layout question — a name longer than the menu has to
    // be cut rather than widen it, since a popover has nowhere to wrap to.
    driver.snapshot("surfaces-menu").await?;

    // Pressing its name is how it comes back, with what was put on it.
    driver.press_nth(OPEN, 0).await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(CELL, 1).await?;

    // And unmaking it is a decision of its own, asked about like every other
    // removal. The window goes with it: a panel drawing a surface that is not
    // there is what the removal has to take away.
    driver.open_windows_run(RUN).await?;
    driver.press_nth(FORGET, 0).await?;
    driver.press_nth(FORGET_CONFIRM, 0).await?;

    driver.wait_count(SURFACE_WINDOW, 0).await?;

    // The menu stays up behind the question, so the run is still on screen with
    // the surface gone from it — which is the point of asking there rather than
    // putting the menu away first.
    driver.wait_count(OPEN, 0).await?;

    Ok(())
}

/// **Two surfaces nobody has named are still two surfaces.**
#[tracing::instrument(skip_all)]
pub async fn two_untitled_surfaces_are_told_apart_by_colour(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SWATCH: &str = "[data-test='swatch']";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    // Two, made from the windows menu rather than from a control, so neither has
    // been named and neither has anything on it: the plainest version of the
    // case.
    driver.add_surface().await?;
    driver.add_surface().await?;

    raise(driver, MIX_TAB).await?;
    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    // Both offered, and both named the same thing — which is the premise.
    driver.wait_count(ADD_TO, 2).await?;

    let names = driver.find_all_texts(ADD_TO).await?;

    ensure!(
        names.len() == 2 && names[0] == names[1],
        "the two surfaces are not both untitled: {names:?}"
    );

    // And told apart all the same.
    let swatches = driver
        .find_all(By::Css(format!("{ADD_TO} {SWATCH}")))
        .await?;

    ensure!(swatches.len() == 2, "a row is missing its colour");

    let first = swatches[0].css("background-color").await?;
    let second = swatches[1].css("background-color").await?;

    ensure!(
        first != second,
        "both untitled surfaces are drawn in {first}, so the menu offers the \
         same row twice"
    );

    Ok(())
}
