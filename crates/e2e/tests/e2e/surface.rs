//! The control surface: a grid of live references to controls living elsewhere.

use crate::settings::APPEARANCE_PAGE;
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
/// the button that says how many rows there are. It stands in the surface's
/// View menu, which is where the shape of the whole surface is asked for. It is
/// a `NumberSelect`: the offered heights are behind it and a field for one that
/// is not on the list is under those. `ROW_CHOICES` leads with the shortest
/// surface, so the first row of the menu is asking for two.
const EMPTY: &str = "[data-test='surface-empty']";
const VIEW: &str = "[data-test='surface-view']";
const ROWS: &str = "[data-test='surface-rows']";
const ROWS_CUSTOM: &str = "[data-test='surface-rows-custom']";
const OPTION: &str = "[data-test='select-option']";

/// What each open menu is headed by. The offered heights are bare numbers, so
/// this is what says they are a count of rows and not of columns; the View menu
/// standing behind them is headed too, which is why two are read here.
const MENU_PROMPT: &str = "menu-header .livemix-menu-prompt";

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

/// The strip's gain, which is the control that brings meters with it onto a
/// surface, and the bars those draw once it is there. A `Widget::Fader` is what
/// a gain is offered as, and it and `Widget::Meter` are the two that draw any.
const PORT_GAIN: &str = "strip[data-target-type='port'] [data-control$='/gain']";
const SURFACE_MIDI_BARS: &str = "[data-test='surface'] meters .livemix-meter[data-midi='true']";
const SURFACE_AUDIO_BARS: &str = "[data-test='surface'] meters .livemix-meter[data-midi='false']";

/// The strip's own menu and the meter preference in the dialog behind it, named
/// exactly as `meters.rs` names them.
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const CONFIG_MIDI_ENABLED: &str = "[data-test='config-midi-enabled']";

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

    driver.wait_count(MENU, 0).await?;
    driver.wait_count(SURFACE_WINDOW, 0).await?;

    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    driver.find_one_by(ADD_TO_NEW).await?.click().await?;

    driver.wait_count(SURFACE_WINDOW, 1).await?;
    driver.wait_count(SURFACE, 1).await?;
    driver.wait_count(CELL, 1).await?;
    driver.wait_count(CONTROL, 1).await?;

    driver.wait_count(MENU, 0).await?;
    Ok(())
}

/// **A borrowed control draws the bands its channel is set up to carry.** A
/// surface is a second place the same control is shown, so switching MIDI
/// support on for the channel puts a MIDI band here as well - with nothing
/// playing into it, because a band follows how the channel is set up and not
/// what is arriving. Switching it on says nothing about the channel's audio, so
/// the two audio bars stay exactly as they were.
#[tracing::instrument(skip_all)]
pub async fn a_borrowed_control_draws_the_bands_its_channel_carries(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.find_one_by(PORT_GAIN).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE, 1).await?;

    driver.wait_count(SURFACE_AUDIO_BARS, 2).await?;
    driver.wait_count(SURFACE_MIDI_BARS, 0).await?;

    raise(driver, MIX_TAB).await?;
    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(CONFIG_MIDI_ENABLED, 1).await?;
    driver.press_nth(CONFIG_MIDI_ENABLED, 0).await?;
    driver
        .wait_count(&format!("{CONFIG_MIDI_ENABLED}[aria-pressed='true']"), 1)
        .await?;

    raise(driver, SURFACE_TAB).await?;

    driver.wait_count(SURFACE_MIDI_BARS, 1).await?;
    driver.wait_count(SURFACE_AUDIO_BARS, 2).await?;

    Ok(())
}

/// **A DCA's band on a surface is what its targets carry**, the same sum its
/// own strip greys on. A DCA holds no signal of its own, so a surface that drew
/// it a band regardless would say one thing here and the opposite three inches
/// away on the strip.
#[tracing::instrument(skip_all)]
pub async fn a_dcas_band_on_a_surface_is_what_it_rides(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const ADD_DCA: &str = "[data-test='add-dca']";
    const DCA_STRIP: &str = "strip[data-target-type='dca']";
    const DCA_GAIN: &str = "strip[data-target-type='dca'] [data-control$='/gain']";
    const CONFIG: &str = "[data-window='config']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(ADD_DCA).await?.click().await?;
    driver.wait_count(DCA_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(CONFIG, 1).await?;
    driver
        .press_nth(&format!("{CONFIG} [data-test='dca-add']"), 0)
        .await?;
    driver.press_nth("menu [data-test='dca-item']", 0).await?;
    driver
        .wait_count(&format!("{CONFIG} [data-test='dca-assigned']"), 1)
        .await?;

    driver.find_one_by(DCA_GAIN).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE, 1).await?;

    // The DCA is one fader over whatever it rides, so one bar and not the
    // port's pair.
    driver.wait_count(SURFACE_AUDIO_BARS, 1).await?;
    driver.wait_count(SURFACE_MIDI_BARS, 0).await?;

    raise(driver, MIX_TAB).await?;

    driver
        .press_nth(&format!("{CONFIG} [data-test='dca-unlink']"), 0)
        .await?;

    driver
        .wait_count(&format!("{CONFIG} [data-test='dca-assigned']"), 0)
        .await?;

    raise(driver, SURFACE_TAB).await?;

    driver.wait_count(SURFACE_AUDIO_BARS, 0).await?;
    driver.wait_count(SURFACE_MIDI_BARS, 0).await?;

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

    raise(driver, SURFACE_TAB).await?;
    driver.find_one_by(CONTROL_TOGGLE).await?.click().await?;

    raise(driver, MIX_TAB).await?;
    driver
        .wait_until("the strip to be muted from the surface", async || {
            driver.find_one_by(PORT_MUTE).await?.pressed().await
        })
        .await?;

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

    raise(driver, SURFACE_TAB).await?;
    driver
        .wait_count("[data-test='control'][data-widget='toggle']", 1)
        .await?;

    driver.find_one_by(CONTROL).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    let offered = driver.find_all(By::Css(WIDGET)).await?;
    ensure!(!offered.is_empty(), "a cell is offered no widget at all");
    driver
        .wait_count("[data-test='control-widget'][data-choice='fader']", 0)
        .await?;

    driver
        .find_one_by("[data-test='control-widget'][data-choice='readout']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='control'][data-widget='readout']", 1)
        .await?;
    Ok(())
}

/// **A choice with more places than a press is worth opens as a menu.** A
/// button cycles, so the last of the seventeen MIDI channels a synthesizer
/// listens on costs sixteen presses to reach; the menu reaches it in one. The
/// parameter itself has to move and not only the cell drawing it, so the
/// plugin's own row is read back afterwards.
#[tracing::instrument(skip_all)]
pub async fn a_long_choice_is_picked_from_a_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PORT_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";
    const GAP: &str = ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']";
    const SYNTH_PICK: &str = "[data-test='plugin-pick'][data-kind='builtin:synth']";
    const SYNTH_SLOT: &str = "[data-test='plugin-slot'][data-kind='builtin:synth']";

    /// The channel row in the plugin's own editor, its name and the picker on
    /// it. A synthesizer's channel is the one choice long enough to be worth a
    /// menu, and the editor has always drawn it as one: the row's value span is
    /// left empty for a choice, so what it stands at is read off the picker.
    ///
    /// The row itself is `display: contents` and so has no box to press. What
    /// carries the address is still the row, which is what the menu walks up to
    /// find, so the right-click is aimed at the name in it.
    const CHANNEL_ROW: &str =
        "[data-test='plugin-editor'] .livemix-plugin-param[data-control$='/midi-channel']";
    const CHANNEL_NAME: &str = "[data-test='plugin-editor'] \
        .livemix-plugin-param[data-control$='/midi-channel'] .livemix-plugin-param-name";
    const CHANNEL_PICK: &str = "[data-test='plugin-editor'] [data-test='midi-channel']";

    /// The cell the channel lands in, the button it draws, and the last of the
    /// channels behind that button.
    const MENU_CELL: &str = "[data-test='control'][data-widget='menu']";
    const SELECT: &str = "[data-test='control-select']";
    const CHANNEL_16: &str = "[data-test='select-option'][data-choice='16']";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.press_nth(PORT_FX, 0).await?;
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(SYNTH_PICK, 1).await?;
    driver.press_nth(SYNTH_PICK, 0).await?;
    driver.wait_count(SYNTH_SLOT, 1).await?;
    driver.press_nth(SYNTH_SLOT, 0).await?;

    driver.wait_count(CHANNEL_ROW, 1).await?;
    driver.wait_texts(CHANNEL_PICK, ["Omni"]).await?;

    driver.context_press_nth(CHANNEL_NAME, 0).await?;
    driver.wait_count(MENU, 1).await?;
    driver.press_nth(ADD_TO_NEW, 0).await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    driver.wait_count(CELL, 1).await?;

    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(MENU_CELL, 1).await?;
    driver.wait_texts(SELECT, ["Omni"]).await?;

    driver.press_nth(SELECT, 0).await?;
    driver.wait_count(OPTION, 17).await?;

    driver.press_nth(CHANNEL_16, 0).await?;
    driver.wait_count(OPTION, 0).await?;
    driver.wait_texts(SELECT, ["16"]).await?;

    raise(driver, MIX_TAB).await?;
    driver.wait_texts(CHANNEL_PICK, ["16"]).await?;
    Ok(())
}

/// **How a control is drawn belongs to the surface it is drawn on.** One
/// control can sit on any number of surfaces, so the choice cannot be the
/// control's: dressing the mute as a readout on one surface has to leave every
/// other surface holding it exactly as it was. And a right-click made away from
/// a surface — on the strip, where the same control also lives — has no surface
/// in hand to answer for, so it is not asked the question at all.
#[tracing::instrument(skip_all)]
pub async fn a_widget_is_the_surfaces_own(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.add_surface().await?;
    driver.add_surface().await?;

    raise(driver, MIX_TAB).await?;
    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(ADD_TO, 2).await?;
    driver.press_nth(ADD_TO, 0).await?;

    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(ADD_TO, 1).await?;
    driver.press_nth(ADD_TO, 0).await?;

    let mut tabs = Vec::new();

    for tab in driver.find_all(By::Css(SURFACE_TAB)).await? {
        tabs.push(format!("[data-tab='{}']", tab.attr("data-tab").await?));
    }

    ensure!(
        tabs.len() == 2 && tabs[0] != tabs[1],
        "two surfaces were not made: {tabs:?}"
    );

    raise(driver, &tabs[1]).await?;
    driver.wait_count(CELL, 1).await?;
    driver.find_one_by(CONTROL).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver
        .find_one_by("[data-test='control-widget'][data-choice='readout']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='control'][data-widget='readout']", 1)
        .await?;
    driver.snapshot("surface-widget-is-its-own").await?;

    raise(driver, &tabs[0]).await?;
    driver.wait_count(CELL, 1).await?;
    driver
        .wait_count("[data-test='control'][data-widget='toggle']", 1)
        .await?;
    driver
        .wait_count("[data-test='control'][data-widget='readout']", 0)
        .await?;

    raise(driver, MIX_TAB).await?;
    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(WIDGET, 0).await?;
    driver
        .wait_count("[data-test='control-widget-default']", 0)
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

    raise(driver, MIX_TAB).await?;
    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(REMOVE_FROM, 1).await?;
    driver.wait_count(ADD_TO, 0).await?;

    driver.find_one_by(REMOVE_FROM).await?.click().await?;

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

    raise(driver, SURFACE_TAB).await?;
    driver.find_one_by(CONTROL).await?.context_click().await?;
    driver
        .find_one_by("[data-test='control-widget'][data-choice='readout']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='control'][data-widget='readout']", 1)
        .await?;

    driver.reload().await?;

    driver.wait_count(SURFACE_WINDOW, 1).await?;
    driver.wait_count(CELL, 1).await?;
    driver
        .wait_count("[data-test='control'][data-widget='readout']", 1)
        .await?;
    Ok(())
}

/// What a surface is *arranged* by — the squares a control can be moved into,
/// and the bin and grip on every cell — appears only while it is unlocked. The
/// name and colour are not part of it: they are settings, and they live in the
/// settings window the cog opens, whatever the lock says.
#[tracing::instrument(skip_all)]
pub async fn a_surface_is_arranged_only_while_it_is_unlocked(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    mute_onto_a_new_surface(driver).await?;

    raise(driver, SURFACE_TAB).await?;
    driver.wait_count("[data-test='surface-empty']", 0).await?;
    driver.wait_count("[data-test='surface-remove']", 0).await?;

    driver
        .find_one_by_xpath(SURFACE_EDIT)
        .await?
        .click()
        .await?;

    driver.wait_count("[data-test='surface-remove']", 1).await?;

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

    raise(driver, MIX_TAB).await?;
    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(ADD_TO, 1).await?;

    driver.snapshot("control-menu").await?;
    driver.find_one_by(ADD_TO).await?.click().await?;

    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(CELL, 1).await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    Ok(())
}

/// Put the surface's View menu up, where the shape of the whole surface is
/// asked for, unless it is already standing.
async fn open_view(driver: &TestDriver) -> Result<()> {
    if driver.find_all(By::Css(ROWS)).await?.is_empty() {
        driver.press_nth(VIEW, 0).await?;
    }

    driver.wait_count(ROWS, 1).await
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

    driver.wait_count(EMPTY, 8 * 4 - 1).await?;

    open_view(driver).await?;
    driver.press_nth(ROWS, 0).await?;
    driver.wait_texts(MENU_PROMPT, ["View", "Rows"]).await?;
    driver.snapshot("surface-grid-menu").await?;
    driver.press_nth(OPTION, 0).await?;
    driver.wait_count(EMPTY, 8 * 2 - 1).await?;

    open_view(driver).await?;
    driver.press_nth(ROWS, 0).await?;
    let field = driver.find_one_by(ROWS_CUSTOM).await?;
    field.clear().await?;
    field.send_keys("5\u{e007}").await?;
    driver.wait_count(EMPTY, 8 * 5 - 1).await?;

    driver.wait_count(OPTION, 0).await?;

    open_view(driver).await?;
    driver.press_nth(ROWS, 0).await?;
    driver.press_nth(OPTION, 0).await?;
    driver.wait_count(EMPTY, 8 * 2 - 1).await?;
    driver.close_menu().await?;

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
    driver.wait_count("[data-test='surface-remove']", 1).await?;

    driver.find_one_by(CONTROL).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    driver
        .find_one_by("[data-test='control-widget'][data-choice='readout']")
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

    driver
        .find_one_by("strip[data-target-type='port'] [data-test='plugins']")
        .await?
        .click()
        .await?;

    driver
        .press_nth(
            ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']",
            0,
        )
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

    const PARAM: &str = "[data-test='plugin-editor'] .livemix-plugin-param";
    const ADDRESSED: &str = "[data-test='plugin-editor'] .livemix-plugin-param[data-control]";

    let rows = driver.find_all(By::Css(PARAM)).await?.len();
    ensure!(rows > 0, "the reverb draws no parameters");
    driver.wait_count(ADDRESSED, rows).await?;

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
    /// The strip's menu button, and the trim knob that is now behind it. Named
    /// by the control it carries: a stereo channel's menu holds a balance knob
    /// beside it, and either would answer to `.rotary` alone.
    const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const TRIM: &str = ".livemix-rotary[data-control$='/trim']";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.wait_count(TRIM, 0).await?;

    driver.context_press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(TRIM, 1).await?;

    let address = driver.find_one_by(TRIM).await?.attr("data-control").await?;

    ensure!(
        address.ends_with("/trim"),
        "the trim in a strip's menu is addressed as {address:?}"
    );

    driver.find_one_by(TRIM).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    driver.wait_count(TRIM, 1).await?;

    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    driver.wait_count(CELL, 1).await?;
    driver.wait_count(TRIM, 1).await?;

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

/// **A knob is a slider that is drawn round.** It says so on the element -- the
/// role, the ends of its travel, where it stands between them and what that
/// reads as -- so what reads the desk aloud has the same knob to describe that
/// the eye has. It takes the keyboard from the press that turns it, the pointer
/// down having refused the default action that would otherwise have handed it
/// over. And it answers the fader's own keys, so a knob reached by the keyboard
/// is not a third control to learn.
///
/// How far a page key goes is the control's own notch, which this test has no
/// business restating; that it goes further than an arrow does is the claim.
///
/// The bubble is read as text content rather than as displayed text: it is
/// drawn only while the knob is being turned, and a reading nobody can see is
/// exactly why the element has to say it.
#[tracing::instrument(skip_all)]
pub async fn a_knob_is_a_slider_that_is_drawn_round(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const TRIM: &str = ".livemix-rotary[data-control$='/trim']";
    const BUBBLE: &str = ".livemix-rotary[data-control$='/trim'] .livemix-rotary-bubble";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.context_press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(TRIM, 1).await?;

    let trim = driver.find_one_by(TRIM).await?;

    let role = trim.attr("role").await?;
    ensure!(role == "slider", "a knob calls itself {role:?}");

    let tabindex = trim.attr("tabindex").await?;
    ensure!(tabindex == "0", "a live knob is at tabindex {tabindex:?}");

    ensure!(
        trim.attr("aria-disabled").await?.is_empty(),
        "a live knob says it is out of play"
    );

    let min: i32 = trim.attr("aria-valuemin").await?.parse()?;
    let max: i32 = trim.attr("aria-valuemax").await?.parse()?;
    let at: i32 = trim.attr("aria-valuenow").await?.parse()?;

    ensure!(
        min < at && at < max,
        "the trim starts at {at}, which is an end of {min}..{max} and not a middle"
    );

    let reading = driver
        .find_one_by(BUBBLE)
        .await?
        .prop("textContent")
        .await?;

    let said = trim.attr("aria-valuetext").await?;

    ensure!(
        said == reading,
        "the knob shows {reading:?} and says {said:?}"
    );

    trim.click().await?;

    let address = trim.attr("data-control").await?;
    let holding = driver.focused_control().await?;

    ensure!(
        holding.as_deref() == Some(address.as_str()),
        "a press on the knob left the keyboard on {holding:?}"
    );

    driver.press_key(Key::Up).await?;

    driver
        .wait_count(&format!("{TRIM}[aria-valuenow='{}']", at + 1), 1)
        .await?;

    driver.press_key(Key::Home).await?;
    driver
        .wait_count(&format!("{TRIM}[aria-valuenow='{min}']"), 1)
        .await?;

    driver.press_key(Key::End).await?;
    driver
        .wait_count(&format!("{TRIM}[aria-valuenow='{max}']"), 1)
        .await?;

    driver.press_key(Key::PageDown).await?;

    driver
        .wait_until(
            "a page key to move the knob further than an arrow",
            async || {
                let now = driver
                    .find_one_by(TRIM)
                    .await?
                    .attr("aria-valuenow")
                    .await?;
                Ok(max - now.parse::<i32>()? > 1)
            },
        )
        .await?;

    Ok(())
}

/// **A control is put back to its detent from the keyboard.** A double-click
/// was the only way back, so a fader or a knob reached by tabbing to it could
/// be moved and never returned. Delete and Backspace both do it, on both
/// controls, and each is pressed here on one of them so that neither binding
/// rests on the other's test.
///
/// Every reading is taken from the element rather than from what this test
/// thinks a trim or a gain rests at: the key is pressed once before anything is
/// measured, so what a control comes back to is what it said it rests at and
/// not a number written down here.
#[tracing::instrument(skip_all)]
pub async fn a_control_is_put_back_to_its_detent_by_the_keyboard(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const TRIM: &str = ".livemix-rotary[data-control$='/trim']";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.wait_count(PORT_GAIN, 1).await?;
    driver.press_key_on(PORT_GAIN, "Delete").await?;

    let rest = driver
        .find_one_by(PORT_GAIN)
        .await?
        .attr("aria-valuenow")
        .await?;

    driver.press_key_on(PORT_GAIN, "PageDown").await?;

    driver
        .wait_until("a page key to take the fader off its detent", async || {
            let now = driver
                .find_one_by(PORT_GAIN)
                .await?
                .attr("aria-valuenow")
                .await?;
            Ok(now != rest)
        })
        .await?;

    driver.press_key_on(PORT_GAIN, "Delete").await?;

    driver
        .wait_count(&format!("{PORT_GAIN}[aria-valuenow='{rest}']"), 1)
        .await?;

    driver.context_press_nth(PORT_MENU, 0).await?;
    driver.wait_count(TRIM, 1).await?;

    driver.press_key_on(TRIM, "Backspace").await?;

    let detent = driver
        .find_one_by(TRIM)
        .await?
        .attr("aria-valuenow")
        .await?;

    driver.press_key_on(TRIM, "End").await?;

    driver
        .wait_until("the end key to take the knob off its detent", async || {
            let now = driver
                .find_one_by(TRIM)
                .await?
                .attr("aria-valuenow")
                .await?;
            Ok(now != detent)
        })
        .await?;

    driver.press_key_on(TRIM, "Backspace").await?;

    driver
        .wait_count(&format!("{TRIM}[aria-valuenow='{detent}']"), 1)
        .await?;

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
    const TRIM: &str = ".livemix-rotary[data-control$='/trim']";
    const HEADER: &str = "menu menu-header";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.context_press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(TRIM, 1).await?;

    driver.find_one_by(HEADER).await?.context_click().await?;
    driver.wait_count(TRIM, 1).await?;
    driver.wait_count(MENU, 0).await?;

    driver
        .find_one_by(".livemix-context-catcher")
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
    const KNOBS: &str = ".livemix-rotary[data-control]";
    const CAPTION: &str = ".livemix-rotary[data-control] .livemix-rotary-label";
    const CELL_CAPTION: &str = "[data-test='surface-cell'] .livemix-rotary-label";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.strip_menu(STRIP_MENU, 0, "config").await?;
    driver.choose("kind", "stereo").await?;
    driver.close_menu().await?;
    raise(driver, MIX_TAB).await?;

    driver.context_press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(KNOBS, 2).await?;
    let on_strip = driver.find_all_texts(CAPTION).await?;

    ensure!(
        on_strip.len() == 2 && on_strip.iter().all(|c| !c.is_empty()),
        "a stereo input's menu should hold a trim and a balance, both captioned: {on_strip:?}"
    );

    driver.find_all(By::Css(KNOBS)).await?[0]
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;

    driver.close_menu().await?;
    raise(driver, MIX_TAB).await?;
    driver.context_press_nth(STRIP_MENU, 0).await?;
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
    const TRIM: &str = ".livemix-rotary[data-control$='/trim']";
    const HEADER: &str = "[data-test='control-menu'] menu-header";
    const HELP: &str = "[data-test='control-menu'] menu-header .livemix-form-help";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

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

    driver.context_press_nth(STRIP_MENU, 0).await?;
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
    const TRIM: &str = ".livemix-rotary[data-control$='/trim']";
    const DIAL: &str = ".livemix-rotary[data-control$='/trim'] .livemix-rotary-dial";
    const FILLED: &str = ".livemix-rotary-fill .livemix-rotary-dial";

    driver.set_window_size(1400, 1000).await?;
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.context_press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(TRIM, 1).await?;
    let on_strip = px(&driver.find_one_by(DIAL).await?.css("width").await?);

    driver.find_one_by(TRIM).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;

    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(FILLED, 1).await?;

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

    ensure!(
        in_cell <= room && in_cell <= tall,
        "a {in_cell:.0}px dial does not fit a {room:.0}x{tall:.0} cell"
    );

    driver.set_window_size(700, 560).await?;

    driver
        .wait_until("the knob to give up its room", async || {
            Ok(px(&driver.find_one_by(FILLED).await?.css("width").await?) < in_cell)
        })
        .await?;

    Ok(())
}

/// **A range can be drawn as a slider.** Anything with a travel is offered the
/// horizontal control beside the vertical one, and a cell told to wear it takes
/// the width the travel is read along rather than the box the widget before it
/// asked for.
#[tracing::instrument(skip_all)]
pub async fn a_range_can_be_drawn_as_a_slider(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const TRIM: &str = ".livemix-rotary[data-control$='/trim']";
    const SLID: &str = "[data-test='control'][data-widget='slider']";
    const SLIDER: &str = "[data-test='control'][data-widget='slider'] slider";
    const CHOOSE: &str = "[data-test='control-widget'][data-choice='slider']";

    driver.set_window_size(1400, 1000).await?;
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.context_press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(TRIM, 1).await?;

    driver.find_one_by(TRIM).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;

    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(CELL, 1).await?;
    driver.snapshot("surface-before-the-slider").await?;

    driver.find_one_by(CONTROL).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(CHOOSE, 1).await?;
    driver.find_one_by(CHOOSE).await?.click().await?;

    driver.wait_count(SLIDER, 1).await?;
    driver
        .wait_count(&format!("{SLIDER} slider-knob"), 1)
        .await?;
    driver.snapshot("surface-with-a-slider").await?;

    let cell = driver.find_one_by(CELL).await?;
    let square = px(&cell.css("width").await?) / 2.0;

    let drawn = driver.find_one_by(SLIDER).await?;
    let wide = px(&drawn.css("width").await?);
    let tall = px(&drawn.css("height").await?);

    ensure!(
        wide > tall,
        "a slider drawn {wide:.0}x{tall:.0} is not a travel read across"
    );

    ensure!(
        wide > square,
        "a slider came out {wide:.0}px in a cell whose squares are {square:.0}px, \
         so it did not take the two it asks for"
    );

    ensure!(
        driver.find_one_by(SLID).await?.attr("data-control").await? != String::new(),
        "a cell drawn as a slider stopped carrying its address"
    );

    Ok(())
}

/// **A bipolar control draws from its detent, on the knob and on the slider
/// alike.** Trim's zero is the middle of its range, so a knob at zero is a bare
/// track and a slider at zero is a bare travel; either side of it the band
/// grows the other way out of the same anchor. Both controls are asked the same
/// question here because one rule draws them, and a fix to one that left the
/// other behind is what this is here to catch.
#[tracing::instrument(skip_all)]
pub async fn a_bipolar_control_draws_from_its_detent_and_not_from_the_end(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const TRIM: &str = ".livemix-rotary[data-control$='/trim']";
    const DIAL: &str =
        "[data-test='surface'] .livemix-rotary[data-control$='/trim'] .livemix-rotary-dial";
    const SLIDER: &str = "[data-test='control'][data-widget='slider'] slider";
    const TRAVEL: &str = "[data-test='control'][data-widget='slider'] slider-travel";
    const CHOOSE: &str = "[data-test='control-widget'][data-choice='slider']";

    driver.set_window_size(1400, 1000).await?;
    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver.context_press_nth(STRIP_MENU, 0).await?;
    driver.wait_count(TRIM, 1).await?;

    driver.find_one_by(TRIM).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;

    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(DIAL, 1).await?;

    let rest = ring(driver, DIAL).await?;
    driver.snapshot("detent-knob-at-zero").await?;

    ensure!(
        rest.0 == rest.1,
        "a trim knob sitting on its zero swept {:.1}deg to {:.1}deg, so it drew \
         a ring for a correction nobody asked for",
        rest.0,
        rest.1
    );

    driver.find_one_by(DIAL).await?.drag_by(0, -45).await?;

    driver
        .wait_until("the knob's ring to open upward", async || {
            Ok(ring(driver, DIAL).await? != rest)
        })
        .await?;

    let up = ring(driver, DIAL).await?;
    driver.snapshot("detent-knob-above-zero").await?;

    driver.find_one_by(DIAL).await?.double_click().await?;

    driver
        .wait_until("the knob to come back to its zero", async || {
            Ok(ring(driver, DIAL).await? == rest)
        })
        .await?;

    driver.find_one_by(DIAL).await?.drag_by(0, 45).await?;

    driver
        .wait_until("the knob's ring to open downward", async || {
            Ok(ring(driver, DIAL).await? != rest)
        })
        .await?;

    let down = ring(driver, DIAL).await?;
    driver.snapshot("detent-knob-below-zero").await?;

    ensure!(
        up.0 == rest.0 && up.1 > rest.1,
        "a trim above zero swept {:.1}..{:.1}, rather than out of the {:.1} its \
         zero stands at",
        up.0,
        up.1,
        rest.0
    );

    ensure!(
        down.1 == rest.1 && down.0 < rest.0,
        "a trim below zero swept {:.1}..{:.1}, rather than out of the {:.1} its \
         zero stands at",
        down.0,
        down.1,
        rest.0
    );

    driver.find_one_by(DIAL).await?.double_click().await?;

    driver.find_one_by(CONTROL).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(CHOOSE, 1).await?;
    driver.find_one_by(CHOOSE).await?.click().await?;
    driver.wait_count(SLIDER, 1).await?;

    let drawn = driver.find_one_by(SLIDER).await?;
    let reach = (px(&drawn.css("width").await?) / 4.0) as i64;
    drawn.click().await?;

    let flat = fill(driver, TRAVEL).await?;
    driver.snapshot("detent-slider-at-zero").await?;

    ensure!(
        flat.1 <= 1.0,
        "a trim slider pressed on its own middle filled {:.1}px of its travel",
        flat.1
    );

    driver.find_one_by(SLIDER).await?.click_by(reach, 0).await?;

    driver
        .wait_until("the slider to fill to the right of zero", async || {
            Ok(fill(driver, TRAVEL).await?.1 > 1.0)
        })
        .await?;

    let right = fill(driver, TRAVEL).await?;
    driver.snapshot("detent-slider-above-zero").await?;

    driver
        .find_one_by(SLIDER)
        .await?
        .click_by(-reach, 0)
        .await?;

    driver
        .wait_until("the slider to fill to the left of zero", async || {
            Ok(fill(driver, TRAVEL).await?.0 < right.0 - 1.0)
        })
        .await?;

    let left = fill(driver, TRAVEL).await?;
    driver.snapshot("detent-slider-below-zero").await?;

    ensure!(
        (right.0 - flat.0).abs() <= 1.0,
        "a trim above zero started its fill at {:.1}px, not at the {:.1}px its \
         zero stands at",
        right.0,
        flat.0
    );

    ensure!(
        ((left.0 + left.1) - flat.0).abs() <= 1.0,
        "a trim below zero ended its fill at {:.1}px, not at the {:.1}px its \
         zero stands at",
        left.0 + left.1,
        flat.0
    );

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn a_rotary_keeps_unfilled_travel_visible_in_both_themes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const TRIM: &str = ".livemix-rotary[data-control$='/trim']";
    const DIAL: &str = "[data-test='surface'] .livemix-rotary-dial";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    driver.context_press_nth(PORT_MENU, 0).await?;
    driver.find_one_by(TRIM).await?.context_click().await?;
    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(DIAL, 1).await?;
    let at_zero = ring(driver, DIAL).await?;
    ensure!(at_zero.0 == at_zero.1, "the neutral knob has no filled arc");

    driver.open_window("toolbar-settings").await?;
    driver.choose("settings-tab", APPEARANCE_PAGE).await?;
    for theme in ["light", "dark"] {
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;
        let dial = driver.find_one_by(DIAL).await?;
        let track = driver.computed(&dial, "", "--rotary-track").await?;
        let cap = driver.computed(&dial, "", "--raised-high-color").await?;
        let filled = driver.computed(&dial, "", "--rotary-color").await?;
        ensure!(
            color_contrast(&track, &cap)? >= 1.8,
            "{theme}: track {track} disappears against cap {cap}"
        );
        ensure!(
            color_contrast(&track, &filled)? >= 2.0,
            "{theme}: filled and unfilled arcs merge"
        );
        ensure!(
            driver
                .computed(&dial, "::before", "background-image")
                .await?
                .contains("conic-gradient"),
            "the ring must actually be drawn"
        );
        if theme == "dark" {
            ensure!(
                track == "#17181b",
                "the existing dark track changed: {track}"
            );
        }
        ensure!(
            ring(driver, DIAL).await? == at_zero,
            "theme selection changed the trim"
        );
    }
    Ok(())
}

fn color_contrast(a: &str, b: &str) -> Result<f64> {
    fn luminance(hex: &str) -> Result<f64> {
        let color = u32::from_str_radix(hex.trim_start_matches('#'), 16)?;
        let mut luminance = 0.0;
        for (shift, weight) in [(16, 0.2126), (8, 0.7152), (0, 0.0722)] {
            let component = f64::from((color >> shift) & 255) / 255.0;
            let linear = if component <= 0.04045 {
                component / 12.92
            } else {
                ((component + 0.055) / 1.055).powf(2.4)
            };
            luminance += weight * linear;
        }
        Ok(luminance)
    }
    let a = luminance(a)?;
    let b = luminance(b)?;
    Ok((a.max(b) + 0.05) / (a.min(b) + 0.05))
}

/// A token's `#rrggbb` in the spelling a computed `background-color` comes back
/// in, so the two can be compared without parsing what the browser said.
fn to_rgb(hex: &str) -> Result<String> {
    let color = u32::from_str_radix(hex.trim_start_matches('#'), 16)?;

    Ok(format!(
        "rgb({}, {}, {})",
        (color >> 16) & 255,
        (color >> 8) & 255,
        color & 255
    ))
}

/// Where a knob's ring starts and stops, in the degrees its face is drawn in.
async fn ring(driver: &TestDriver, selector: &str) -> Result<(f64, f64)> {
    let dial = driver.find_one_by(selector).await?;

    let from = driver.computed(&dial, "", "--rotary-from").await?;
    let to = driver.computed(&dial, "", "--rotary-to").await?;

    Ok((deg(&from), deg(&to)))
}

/// Where a slider's fill starts and how far it runs, as the browser drew it.
async fn fill(driver: &TestDriver, selector: &str) -> Result<(f64, f64)> {
    let travel = driver.find_one_by(selector).await?;

    let left = driver.computed(&travel, "::before", "left").await?;
    let width = driver.computed(&travel, "::before", "width").await?;

    Ok((px(&left), px(&width)))
}

/// An angle a custom property carries, which always has the unit on it.
fn deg(value: &str) -> f64 {
    value
        .trim()
        .trim_end_matches("deg")
        .parse()
        .unwrap_or_default()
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

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;
    mute_onto_a_new_surface(driver).await?;

    driver.close_window(SURFACE_WINDOW).await?;
    driver.wait_count(SURFACE_WINDOW, 0).await?;

    driver.open_windows_run(RUN).await?;
    driver.wait_count(OPEN, 1).await?;

    driver.snapshot("surfaces-menu").await?;

    driver.press_nth(OPEN, 0).await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    raise(driver, SURFACE_TAB).await?;
    driver.wait_count(CELL, 1).await?;

    driver.open_windows_run(RUN).await?;
    driver.press_nth(FORGET, 0).await?;
    driver.press_nth(FORGET_CONFIRM, 0).await?;

    driver.wait_count(SURFACE_WINDOW, 0).await?;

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

    driver.add_surface().await?;
    driver.add_surface().await?;

    raise(driver, MIX_TAB).await?;
    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    driver.wait_count(ADD_TO, 2).await?;

    let names = driver.find_all_texts(ADD_TO).await?;

    ensure!(
        names.len() == 2 && names[0] == names[1],
        "the two surfaces are not both untitled: {names:?}"
    );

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

/// A surface's name and colour are settings, not part of the grid: the cog in
/// the surface window's titlebar opens the window that holds them, and naming
/// one there is what its titlebar and its row in the windows menu then say.
#[tracing::instrument(skip_all)]
pub async fn a_surfaces_settings_are_behind_its_cog(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const COG: &str = "[data-test='surface-settings']";
    const WINDOW: &str = "[data-window^='surface-settings:']";
    const NAME: &str = "[data-test='surface-name']";
    const TAB: &str = "[data-tab^='surface:'] .livemix-tab-text";
    const ROW: &str = "[data-test='surfaces-open']";

    driver.wait_page("page-mix").await?;
    driver.add_surface().await?;

    // The grid no longer carries the name field, whatever the lock says.
    driver.wait_count(NAME, 0).await?;

    driver.press_nth(COG, 0).await?;
    driver.wait_count(WINDOW, 1).await?;

    driver
        .find_one_by(NAME)
        .await?
        .send_keys("Studio\u{e007}")
        .await?;

    // The surface shares its box with the mixer, so its name reads on its tab.
    driver.wait_texts(TAB, ["Studio"]).await?;

    driver.open_windows_run("toolbar-surfaces").await?;
    driver.wait_texts(ROW, ["Studio"]).await?;

    Ok(())
}

/// The bin on an unlocked cell, and the glyph inside it. The glyph is what
/// changes colour under the pointer; the button is what the pointer has to be
/// on for it to.
const SURFACE_REMOVE: &str = "[data-test='surface-remove']";
const SURFACE_REMOVE_GLYPH: &str = "[data-test='surface-remove'] .livemix-surface-remove-glyph";

/// **The bin's glyph reads against the ground it is standing on once the
/// pointer is on it.** Hovering the bin fills it with `--danger-color`, so the
/// glyph has to wear the ink meant for an accent rather than the theme's
/// emphasis text: those are near enough the same colour in the dark and
/// opposite ones in daylight, so taking the wrong one leaves a near-black
/// glyph on a dark red bin.
#[tracing::instrument(skip_all)]
pub async fn the_bins_glyph_reads_against_the_bin_under_the_pointer(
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
    driver.wait_count(SURFACE_REMOVE, 1).await?;

    driver.open_window("toolbar-settings").await?;
    driver.choose("settings-tab", APPEARANCE_PAGE).await?;

    for theme in ["light", "dark"] {
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;

        raise(driver, SURFACE_TAB).await?;

        // Answering the picker rebuilt the surface under a pointer that never
        // moved, and a browser does not hand `:hover` to a fresh element until
        // it does. Park it on the grid first so the step onto the bin is a real
        // one; without this the second desk reads the bin's resting ink.
        driver.find_one_by(SURFACE).await?.hover().await?;
        driver.find_one_by(SURFACE_REMOVE).await?.hover().await?;

        driver
            .wait_until("the bin to take the pointer", async || {
                let bin = driver.find_one_by(SURFACE_REMOVE).await?;
                let danger = driver.computed(&bin, "", "--danger-color").await?;
                Ok(bin.css("background-color").await? == to_rgb(&danger)?)
            })
            .await?;

        let glyph = driver.find_one_by(SURFACE_REMOVE_GLYPH).await?;
        let ink = driver.computed(&glyph, "", "--icon-color").await?;
        let accent = driver.computed(&glyph, "", "--dark-text-color").await?;
        let bin = driver.computed(&glyph, "", "--danger-color").await?;

        // Which token was taken, so a regression says that rather than only
        // that a ratio dropped.
        ensure!(
            ink == accent,
            "{theme}: the hovered bin draws its glyph in {ink}, and the ink for \
             an accent ground is {accent}"
        );

        // And why that is the token: the ratio is what the wrong one costs.
        ensure!(
            color_contrast(&ink, &bin)? >= 4.5,
            "{theme}: glyph {ink} on the hovered bin {bin} is too faint to read"
        );
    }

    Ok(())
}

/// **Every effect's switch can be put on a surface and worked from there.**
/// The switch stands at the top of the effect's window, carrying the effect's
/// own address, so a right-click on it puts it on a surface; pressing it
/// there bypasses the effect, and pressing it again brings it back.
#[tracing::instrument(skip_all)]
pub async fn an_effects_switch_is_worked_from_a_surface(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const ENABLED_ROW: &str = "[data-test='plugin-editor'] [data-test='plugin-enabled-row']";
    const ENABLED: &str = "[data-test='plugin-editor'] [data-test='plugin-enabled']";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver
        .press_nth("strip[data-target-type='port'] [data-test='plugins']", 0)
        .await?;
    driver
        .press_nth(
            ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']",
            0,
        )
        .await?;
    driver
        .press_nth("[data-test='plugin-pick'][data-kind='builtin:reverb']", 0)
        .await?;
    driver
        .press_nth("[data-test='plugin-slot'][data-kind='builtin:reverb']", 0)
        .await?;

    driver.wait_count(ENABLED_ROW, 1).await?;
    let row = driver.find_one_by(ENABLED_ROW).await?;
    let address = row.attr("data-control").await?;

    ensure!(
        address.starts_with("fxs:") && address.ends_with("/enabled"),
        "the effect's switch is addressed as {address:?}"
    );
    ensure!(
        driver.find_one_by(ENABLED).await?.pressed().await?,
        "a new effect starts working"
    );

    driver.find_one_by(ENABLED).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(ADD_TO_NEW).await?.click().await?;
    driver.wait_count(SURFACE_WINDOW, 1).await?;
    driver
        .wait_count(&format!("{CELL} {CONTROL}[data-control='{address}']"), 1)
        .await?;

    for on in [false, true] {
        raise(driver, SURFACE_TAB).await?;
        driver.find_one_by(CONTROL_TOGGLE).await?.click().await?;

        driver
            .wait_until("the effect to follow the surface", async || {
                Ok(driver.find_one_by(ENABLED).await?.pressed().await? == on)
            })
            .await?;
    }

    Ok(())
}
