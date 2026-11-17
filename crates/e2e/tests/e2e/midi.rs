//! The window that lists what a control controller moves.

use e2e::prelude::*;

/// The MIDI row of the toolbar's windows menu, and the window it opens.
const MIDI_ENTRY: &str = "toolbar-midi";
const MIDI_WINDOW: &str = "[data-window='midi']";

/// The table, a row of it, and what stands in it when there is nothing to list.
const MIDI_TABLE: &str = "[data-test='midi-table']";
const MIDI_EMPTY: &str = "[data-test='midi-table'] .livemix-entity-empty";
const MIDI_ROW: &str = "[data-test='midi-row']";

/// What a row says its mapping listens for, drawn from the mapping the desk
/// holds rather than from any field it was typed into.
const MIDI_LISTENS: &str = "[data-test='midi-listens']";

/// **The Enter key, spelled the way WebDriver spells it.** A bare `\n` in
/// `send_keys` types the characters before it and then presses nothing: it is
/// not the Enter key, and a test that ends its typing that way is asserting
/// about a key nobody pressed.
const ENTER: char = '\u{E007}';

/// One mapping's own form, and the press on its row that opens it. The window
/// is keyed by the mapping, so it is matched by the prefix rather than whole.
const MIDI_CONFIGURE: &str = "[data-test='midi-configure']";
const MIDI_CONFIG: &str = "[data-test='midi-config']";
const MIDI_CONFIG_WINDOW: &str = "[data-window^='midi-mapping:']";

/// The two rows of the control menu this window is reached from.
const CONTROL_LEARN: &str = "[data-test='control-midi-learn']";
const CONTROL_MAPPINGS: &str = "[data-test='control-midi-mappings']";

/// A control drawn as waiting for a controller to move. By the attribute rather
/// than by the class, for the reason every other test here reaches for one: a
/// class is a stylesheet's business and this is a *state*.
const LEARNING: &str = "[data-learning='true']";

/// The menu a right-click opens, and a mute on an input strip to open it on:
/// a control like any other, and one that is a switch, so nothing has to be
/// measured to know it is there.
const MENU: &str = "[data-test='control-menu']";
const PORT_STRIP: &str = "strip[data-target-type='port']";
const PORT_MUTE: &str = "strip[data-target-type='port'] [data-test='mute']";

/// The pencil that unlocks the mixer, and the button it reveals. One strip is
/// made rather than the shipped desk being asked for, so that "the one input"
/// means something.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";

/// **The window opens and says what it holds**, which on a desk nobody has
/// mapped anything on is that it holds nothing.
#[tracing::instrument(skip_all)]
pub async fn the_mapping_window_says_when_nothing_is_mapped(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_TABLE, 1).await?;
    driver.wait_count(MIDI_EMPTY, 1).await?;

    driver.snapshot("midi-mappings").await?;
    Ok(())
}

/// **Learning, end to end: arm a control, touch a knob, and the mapping is
/// there.**
#[tracing::instrument(skip_all)]
pub async fn a_learned_control_ends_up_mapped(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let before_strips = driver.find_all(By::Css(PORT_STRIP)).await?.len();

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    let mutes = driver.find_all(By::Css(PORT_MUTE)).await?;

    mutes
        .get(before_strips)
        .context("the strip this test made had no mute")?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    session.send_midi(Session::KEYS, &[0xb0, 7, 64]).await?;

    driver.wait_count(LEARNING, 0).await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_EMPTY, 0).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    driver.press_nth(MIDI_CONFIGURE, 0).await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;

    let number = driver.find_one_by(TRIGGER_NUMBER).await?.value().await?;
    ensure!(number == "7", "it learned controller {number:?}");

    Ok(())
}

/// The row that forgets every mapping on a control, and the question it asks
/// before it does.
const CONTROL_CLEAR: &str = "[data-test='control-midi-mapping-clear']";
const CONTROL_CLEAR_CONFIRM: &str = "[data-test='control-midi-clear-confirm']";

/// **A control's mappings are cleared from the control's own menu**, and the
/// press asks first.
#[tracing::instrument(skip_all)]
pub async fn a_controls_mappings_are_cleared_from_its_own_menu(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let before_strips = driver.find_all(By::Css(PORT_STRIP)).await?.len();

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    let aim = async || {
        let mutes = driver.find_all(By::Css(PORT_MUTE)).await?;

        mutes
            .get(before_strips)
            .context("the strip this test made had no mute")?
            .context_click()
            .await?;

        driver.wait_count(MENU, 1).await
    };

    aim().await?;
    driver.wait_count(CONTROL_CLEAR, 0).await?;
    driver.wait_count(CONTROL_MAPPINGS, 0).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    session.send_midi(Session::KEYS, &[0xb0, 7, 64]).await?;
    driver.wait_count(LEARNING, 0).await?;

    driver.close_menu().await?;
    aim().await?;
    driver.wait_count(CONTROL_CLEAR, 1).await?;
    driver.wait_count(CONTROL_MAPPINGS, 1).await?;

    driver.find_one_by(CONTROL_CLEAR).await?.click().await?;
    driver.wait_count(CONTROL_CLEAR_CONFIRM, 1).await?;
    driver
        .find_one_by(CONTROL_CLEAR_CONFIRM)
        .await?
        .click()
        .await?;

    driver.close_menu().await?;
    aim().await?;
    driver.wait_count(CONTROL_CLEAR, 0).await?;
    driver.wait_count(CONTROL_MAPPINGS, 0).await?;

    driver.close_menu().await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ROW, 0).await?;
    driver.wait_count(MIDI_EMPTY, 1).await?;

    Ok(())
}

/// The trim knob on a strip's own menu, which is the rotary this suite can
/// reach, and the round strip its range is drawn as. Named by the control it
/// carries, since a stereo channel's menu holds a balance knob beside it.
const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const MENU_TRIM: &str = "menu .livemix-rotary[data-control$='/trim']";
const RANGE_ROUND: &str = "[data-test='range-strip'].livemix-round";
/// The dial the ring goes around, which is what says whether it is the right
/// size rather than merely the right shape.
const MENU_TRIM_DIAL: &str = "menu .livemix-rotary[data-control$='/trim'] .livemix-rotary-dial";

/// **A knob's range can be edited**, which is what the bug was: the strip was a
/// three-pixel bar drawn *under* a round knob, so anywhere a hand actually went
/// was the knob, and asking to edit the range just turned it.
#[tracing::instrument(skip_all)]
pub async fn a_knobs_range_is_edited_on_a_ring_around_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let before_strips = driver.find_all(By::Css(PORT_STRIP)).await?.len();
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    let open_menu = async || {
        let menus = driver.find_all(By::Css(STRIP_MENU)).await?;

        menus
            .get(before_strips)
            .context("the strip this test made had no menu")?
            .context_click()
            .await?;

        driver.wait_count(MENU_TRIM, 1).await
    };

    open_menu().await?;

    driver.find_one_by(MENU_TRIM).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    session.send_midi(Session::KEYS, &[0xb0, 11, 64]).await?;
    driver.wait_count(LEARNING, 0).await?;

    driver.wait_count(RANGE_ROUND, 0).await?;

    driver.find_one_by(MENU_TRIM).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_RANGE).await?.click().await?;

    driver.wait_count(RANGE_ROUND, 1).await?;
    driver.wait_count(RANGE_EDITING, 1).await?;

    let ring = driver.find_one_by(RANGE_ROUND).await?.rect().await?;

    ensure!(
        ring.width > 1.0 && ring.height > 1.0,
        "the range ring has no box to be round in: {} x {}",
        ring.width,
        ring.height
    );

    ensure!(
        (ring.width - ring.height).abs() <= 1.0,
        "the range ring is an ellipse: {} wide by {} tall",
        ring.width,
        ring.height
    );

    let dial = driver.find_one_by(MENU_TRIM_DIAL).await?.rect().await?;

    ensure!(
        ring.width >= dial.width && ring.width <= dial.width + 24.0,
        "the range ring is {} wide around a dial that is {} -- it should ring the \
         knob, not stand off it",
        ring.width,
        dial.width
    );

    let dial = driver.find_one_by(MENU_TRIM_DIAL).await?;

    let face = driver
        .computed(&dial, "::before", "opacity")
        .await?
        .parse::<f64>()
        .unwrap_or(1.0);

    let whole = driver
        .computed(&dial, "", "opacity")
        .await?
        .parse::<f64>()
        .unwrap_or(0.0);

    ensure!(
        face < 0.99,
        "the knob's face is not fading at all ({face}), so this says nothing about the ring"
    );

    ensure!(
        whole > 0.99,
        "the dial fades as a whole ({whole}), so the ring inside it fades along with the knob"
    );

    let before = driver.find_one_by(MENU_TRIM).await?.attr("title").await?;

    ensure!(
        !before.trim().is_empty(),
        "the knob carries no reading, so this cannot tell whether it moved"
    );

    let dial = driver.find_one_by(MENU_TRIM_DIAL).await?;

    ensure!(
        driver.wheel_consumed(&dial, -120.0).await?,
        "a wheel over the dial with the range open was left to the browser, so \
         the page scrolls and the knob goes out from under the pointer"
    );

    driver.wait_count(RANGE_EDITING, 1).await?;

    let after = driver.find_one_by(MENU_TRIM).await?.attr("title").await?;

    ensure!(
        before == after,
        "the knob moved from {before} to {after} while its range was being edited"
    );

    driver.snapshot("midi-range-knob").await?;

    Ok(())
}

/// The ghost where the next mapping goes, and the field it arrives wanting
/// filled in.
const MIDI_ADD: &str = "[data-test='midi-add']";
const CONFIG_ADDRESS: &str = "[data-test='midi-config-address']";
const CONFIG_ENABLED: &str = "[data-test='midi-config-enabled']";
/// The picker beside the address field, and one thing it offers.
const ADDRESS_OPEN: &str = "[data-test='address-field-open']";
const ADDRESS_OFFER: &str = "[data-test='address-offer']";

/// **A mapping can be built by hand**, which until now it could not: every
/// mapping came from learning, so a control awkward to right-click -- or a knob
/// that is not to hand -- had no way to be bound at all.
#[tracing::instrument(skip_all)]
pub async fn a_mapping_is_built_by_hand_from_the_ghost(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let before_strips = driver.find_all(By::Css(PORT_STRIP)).await?.len();
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;

    driver.wait_count(MIDI_EMPTY, 1).await?;
    driver.wait_count(MIDI_ADD, 1).await?;

    driver.find_one_by(MIDI_ADD).await?.click().await?;

    driver.wait_count(MIDI_ROW, 1).await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;
    driver.snapshot("midi-config-window").await?;

    let enabled = driver
        .find_one_by(CONFIG_ENABLED)
        .await?
        .attr("aria-pressed")
        .await?;

    ensure!(
        enabled == "false",
        "a mapping built by hand arrived live: {enabled:?}"
    );

    let standing = driver
        .find_one_by(CONFIG_ADDRESS)
        .await?
        .attr("data-standing")
        .await?;

    ensure!(
        !standing.is_empty(),
        "the address is not the field that can be typed into"
    );

    driver.find_one_by(ADDRESS_OPEN).await?.click().await?;

    let strips = driver.find_all(By::Css(ADDRESS_OFFER)).await?;
    ensure!(!strips.is_empty(), "the picker offered no strips");

    driver.snapshot("address-field-picker").await?;

    strips.first().context("no strip offered")?.click().await?;

    let half = driver
        .find_one_by(CONFIG_ADDRESS)
        .await?
        .attr("data-standing")
        .await?;

    ensure!(
        half == "unfinished",
        "a strip with no control read as {half}, not as unfinished"
    );

    let controls = driver.find_all(By::Css(ADDRESS_OFFER)).await?;
    ensure!(!controls.is_empty(), "the picker offered no controls");

    controls
        .first()
        .context("no control offered")?
        .click()
        .await?;

    driver
        .wait_count("[data-test='midi-config-address'][data-standing='real']", 1)
        .await?;

    Ok(())
}

/// **A picked strip is shown by its name, not its address**, and so is the
/// control picked on it, while the address itself stays underneath and is
/// what the mapping's row carries in its title.
#[tracing::instrument(skip_all)]
pub async fn a_picked_strip_is_shown_by_its_name(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let before_strips = driver.find_all(By::Css(PORT_STRIP)).await?.len();
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ADD, 1).await?;
    driver.find_one_by(MIDI_ADD).await?.click().await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;

    driver.find_one_by(ADDRESS_OPEN).await?.click().await?;

    let strip = driver
        .find_all(By::Css(ADDRESS_OFFER))
        .await?
        .into_iter()
        .nth(before_strips)
        .context("the picker did not offer the strip this test made")?;

    let name = strip.text().await?.trim().to_owned();
    let raw = strip.attr("data-address").await?;
    strip.click().await?;

    let field = driver.find_one_by(CONFIG_ADDRESS).await?;

    driver
        .wait_until("the field to name the strip", async || {
            Ok(field.value().await?.trim() == format!("{name} /"))
        })
        .await?;

    ensure!(
        field.attr("data-address").await? == raw,
        "the address under the name is not the strip's"
    );

    driver
        .find_one_by(&format!("{ADDRESS_OFFER}[data-address$='/mute']"))
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='midi-config-address'][data-standing='real']", 1)
        .await?;

    let shown = driver.find_one_by(CONFIG_ADDRESS).await?.value().await?;
    ensure!(
        shown == format!("{name} / Mute"),
        "the field shows {shown:?} for the strip's mute"
    );

    let row = driver.find_one_by(MIDI_ADDRESS).await?;
    let detail = row.text().await?;
    let title = row.attr("title").await?;

    ensure!(
        detail == shown && title == format!("{raw}mute"),
        "the row reads {detail:?} over the address {title:?}"
    );

    Ok(())
}

/// **An effect's parameter is picked like any other control**: the strip,
/// then one of its effects under their own heading, then the parameter, and
/// the mapping's row names it by the parameter and the effect it is on.
#[tracing::instrument(skip_all)]
pub async fn an_effect_parameter_is_picked_in_the_address_field(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";
    const GAP: &str = ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']";
    const PICK_EQ: &str = "[data-test='plugin-pick'][data-kind='builtin:eq']";
    const SLOT_EQ: &str = "[data-test='plugin-slot'][data-kind='builtin:eq']";

    driver.wait_page("page-mix").await?;

    let before_strips = driver.find_all(By::Css(PORT_STRIP)).await?.len();
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.press_nth(STRIP_FX, before_strips).await?;
    driver.press_nth(GAP, 0).await?;
    driver.find_one_by(PICK_EQ).await?.click().await?;
    driver.wait_count(SLOT_EQ, 1).await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ADD, 1).await?;
    driver.find_one_by(MIDI_ADD).await?.click().await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;

    driver.find_one_by(ADDRESS_OPEN).await?.click().await?;

    driver
        .find_all(By::Css(ADDRESS_OFFER))
        .await?
        .get(before_strips)
        .context("the picker did not offer the strip this test made")?
        .click()
        .await?;

    let effect = format!("{ADDRESS_OFFER}[data-address^='fx:']");
    driver.wait_count(&effect, 1).await?;

    let named = driver.find_one_by(&effect).await?.text().await?;
    ensure!(
        !named.trim().is_empty() && !named.contains("fx:"),
        "the strip's equalizer was offered as {named:?}"
    );

    driver.find_one_by(&effect).await?.click().await?;

    driver
        .find_one_by(&format!("{ADDRESS_OFFER}[data-address$='/highpass.freq']"))
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='midi-config-address'][data-standing='real']", 1)
        .await?;

    let address = driver
        .find_one_by(CONFIG_ADDRESS)
        .await?
        .attr("data-address")
        .await?;
    ensure!(
        address.starts_with("fx:") && address.ends_with("/highpass.freq"),
        "picking the parameter wrote {address:?}"
    );

    let control = driver.find_one_by(MIDI_CONTROL).await?.text().await?;
    ensure!(
        control.contains("Highpass freq") && control.contains(named.trim()),
        "the mapping's row names the parameter as {control:?}"
    );

    Ok(())
}

/// The Listen press in a mapping's settings, lit and not.
const CONFIG_LEARN: &str = "[data-test='midi-config-learn']";
const CONFIG_LEARN_LIT: &str =
    "[data-test='midi-config-learn'][aria-pressed='true'].livemix-active";
const CONFIG_LEARN_UNLIT: &str = "[data-test='midi-config-learn'][aria-pressed='false']";

/// **Listen lights while it listens, and goes out when pressed again**, saying
/// Waiting while it is lit.
#[tracing::instrument(skip_all)]
pub async fn a_mappings_listen_lights_while_it_listens(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ADD, 1).await?;
    driver.find_one_by(MIDI_ADD).await?.click().await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;

    driver.wait_count(CONFIG_LEARN_UNLIT, 1).await?;
    let idle = driver.find_one_by(CONFIG_LEARN).await?.text().await?;

    driver.find_one_by(CONFIG_LEARN).await?.click().await?;
    driver.wait_count(CONFIG_LEARN_LIT, 1).await?;

    let waiting = driver.find_one_by(CONFIG_LEARN).await?.text().await?;
    ensure!(
        waiting.contains("Waiting") && waiting != idle,
        "the lit press reads {waiting:?}"
    );

    driver.find_one_by(CONFIG_LEARN).await?.click().await?;
    driver.wait_count(CONFIG_LEARN_UNLIT, 1).await?;

    let back = driver.find_one_by(CONFIG_LEARN).await?.text().await?;
    ensure!(back == idle, "the press came back reading {back:?}");

    Ok(())
}

/// **Listen says why it cannot hear anything** on a desk with no controller,
/// and cannot be pressed.
#[tracing::instrument(skip_all)]
pub async fn a_mappings_listen_says_why_it_cannot_hear(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ADD, 1).await?;
    driver.find_one_by(MIDI_ADD).await?.click().await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;

    let press = driver.find_one_by(CONFIG_LEARN).await?;

    ensure!(
        press.attr("aria-disabled").await? == "true",
        "Listen can be pressed on a desk with no controller"
    );

    let why = press.attr("title").await?;
    ensure!(
        why.contains("Add a controller"),
        "Listen does not say why it cannot hear: {why:?}"
    );

    Ok(())
}

/// **A docked window is about 320px wide, and the mapping form must fit it
/// without scrolling sideways.** A hand-built mapping starts in Absolute
/// mode, which draws Takeover, and its longest answer ("Jump to hardware
/// position") is the value most likely to force the form wider than the
/// window around it.
#[tracing::instrument(skip_all)]
pub async fn the_mapping_form_fits_a_docked_window(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ADD, 1).await?;

    driver.find_one_by(MIDI_ADD).await?.click().await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;

    let form = driver.find_one_by(MIDI_CONFIG).await?;
    let scroll_width = form.prop("scrollWidth").await?.parse::<f64>()?;
    let client_width = form.prop("clientWidth").await?.parse::<f64>()?;

    ensure!(
        scroll_width <= client_width + 1.0,
        "the docked form scrolls sideways: scrollWidth {scroll_width} > clientWidth {client_width}"
    );

    Ok(())
}

/// The warning about mappings whose controller has gone, and the heading a
/// run of mappings stands under.
const MIDI_ORPHANS: &str = "[data-test='midi-orphans']";
const MIDI_ORPHAN_TABLE: &str = "[data-test='midi-orphan-table']";
const MIDI_GROUP: &str = "[data-test='midi-group']";

/// The controller a control's menu names on each of its mappings.
const CONTROL_CONTROLLER: &str = "[data-test='control-midi-controller']";

/// **A mapping added on a desk with no controllers is unfinished, not
/// orphaned.** It was never pointed at a controller, so nothing has gone
/// missing, and its heading says so in words rather than with a raw id. Once
/// it is pointed at a strip's mute, the mute's own menu says the same rather
/// than calling the controller removed.
#[tracing::instrument(skip_all)]
pub async fn a_mapping_added_with_no_controllers_is_not_orphaned(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let before_strips = driver.find_all(By::Css(PORT_STRIP)).await?.len();
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_EMPTY, 1).await?;

    driver.find_one_by(MIDI_ADD).await?.click().await?;

    driver.wait_count(MIDI_ROW, 1).await?;
    driver.wait_count(MIDI_GROUP, 1).await?;

    let orphans = driver.count(MIDI_ORPHANS).await? + driver.count(MIDI_ORPHAN_TABLE).await?;

    ensure!(
        orphans == 0,
        "a mapping never pointed at a controller was listed as missing its device"
    );

    let heading = driver.find_one_by(MIDI_GROUP).await?.text().await?;
    let unchosen = api::ControllerId::EMPTY.to_string();

    ensure!(
        !heading.contains(&unchosen),
        "the heading names the unchosen controller by its raw id: {heading:?}"
    );

    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;
    driver.find_one_by(ADDRESS_OPEN).await?.click().await?;

    let strips = driver.find_all(By::Css(ADDRESS_OFFER)).await?;
    strips
        .get(before_strips)
        .context("the picker did not offer the strip this test made")?
        .click()
        .await?;

    driver
        .find_one_by(&format!("{ADDRESS_OFFER}[data-address$='/mute']"))
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='midi-config-address'][data-standing='real']", 1)
        .await?;

    let mixer = driver.tab_key("mix:").await?;
    driver.raise_tab_key(&mixer).await?;
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;

    driver
        .find_all(By::Css(PORT_MUTE))
        .await?
        .get(before_strips)
        .context("the strip this test made had no mute")?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;

    let named = driver.find_one_by(CONTROL_CONTROLLER).await?.text().await?;

    ensure!(
        named.contains("No controller chosen yet") && !named.contains(&unchosen),
        "the mute's menu names the unchosen controller as {named:?}"
    );

    Ok(())
}

/// The pair of meters a controller carries, and the two colours that tell them
/// apart.
const METERS: &str = "[data-test='controller-meters']";
const METER_IN: &str =
    "[data-test='controller-meters'] .livemix-meter.livemix-midi:not(.livemix-outgoing)";
const METER_OUT: &str =
    "[data-test='controller-meters'] .livemix-meter.livemix-midi.livemix-outgoing";
/// The same pair drawn as lines, which is what a row of a table carries: the
/// block meter needs a column of its own and a row has none to give it.
const METER_LINE_IN: &str =
    "[data-test='controller-meters'] line-meter.livemix-midi:not(.livemix-outgoing)";
const METER_LINE_OUT: &str =
    "[data-test='controller-meters'] line-meter.livemix-midi.livemix-outgoing";

/// **A controller carries two meters wherever it is named**, and they are two
/// colours: what it says and what it is told.
#[tracing::instrument(skip_all)]
pub async fn a_controller_carries_two_meters(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(SOURCE, 2).await?;
    driver.wait_count(METERS, 2).await?;
    driver.wait_count(METER_IN, 2).await?;
    driver.wait_count(METER_OUT, 2).await?;

    driver.snapshot("controller-meters").await?;

    driver.open_window("toolbar-controllers").await?;

    let rows = driver.find_all(By::Css(CONTROLLER_ROW)).await?.len();
    ensure!(rows > 0, "no controller was seeded");

    driver.wait_count(METERS, rows).await?;
    driver.wait_count(METER_LINE_IN, rows).await?;
    driver.wait_count(METER_LINE_OUT, rows).await?;

    Ok(())
}

/// The mark on a mapping nothing can ever arrive on, and the controllers page it
/// opens.
const DEAF: &str = "[data-test='midi-deaf']";
const CONTROLLERS_WINDOW: &str = "[data-window='controllers']";
const CONTROLLER_ROW: &str = "[data-test='controller']";
const CONTROLLER_REMOVE: &str = "[data-test='controller-remove']";
const CONTROLLER_REMOVE_CONFIRM: &str = "[data-test='controller-remove-confirm']";

/// **A mapping whose controller can no longer hear says so, and the mark is the
/// way to the controller that did it.**
#[tracing::instrument(skip_all)]
pub async fn a_mapping_that_can_never_fire_says_so(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let before_strips = driver.find_all(By::Css(PORT_STRIP)).await?.len();

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    let mutes = driver.find_all(By::Css(PORT_MUTE)).await?;

    mutes
        .get(before_strips)
        .context("the strip this test made had no mute")?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    session.send_midi(Session::KEYS, &[0xb0, 7, 64]).await?;
    driver.wait_count(LEARNING, 0).await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    driver.wait_count(DEAF, 0).await?;

    driver.open_window("toolbar-controllers").await?;
    driver.wait_count(CONTROLLERS_WINDOW, 1).await?;

    let rows = driver.find_all(By::Css(CONTROLLER_ROW)).await?.len();
    ensure!(rows > 0, "no controller was seeded to remove");

    driver.press_nth(CONTROLLER_REMOVE, 0).await?;

    driver
        .find_one_by(CONTROLLER_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(CONTROLLER_ROW, rows - 1).await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(DEAF, 1).await?;

    driver.snapshot("midi-deaf").await?;

    driver.press_nth(DEAF, 0).await?;
    driver.wait_count(CONTROLLERS_WINDOW, 1).await?;

    Ok(())
}

/// **A mapping can be told what to listen for, without the device in your
/// hands.**
///
/// **What is asserted is the mapping, not the field.** The row a few inches
/// away says what the desk holds - it is drawn from the stored mapping rather
/// than from the input - so reading the number back off the input the number
/// was typed into would assert only that an input holds what was typed into
/// it. A reload afterwards says the desk kept it.
///
/// Both ways of finishing with a field are taken, because they are one act with
/// two beginnings and either failing is the same defect: the channel is
/// answered for with Enter, and the controller number by leaving the field.
#[tracing::instrument(skip_all)]
pub async fn a_mapping_is_told_what_to_listen_for(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;

    driver.wait_count(MIDI_EMPTY, 0).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    let seeded = driver.find_one_by(MIDI_LISTENS).await?.text().await?;
    ensure!(
        seeded == "controller 7 on channel 1",
        "the seeded mapping listens for {seeded:?}"
    );

    driver.press_nth(MIDI_CONFIGURE, 0).await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;
    driver.wait_count(MIDI_CONFIG, 1).await?;

    driver.wait_count(TRIGGER_MODE, 0).await?;
    driver.wait_count(CHANNEL_AND_NUMBER, 1).await?;

    let channel = driver.find_one_by(TRIGGER_CHANNEL).await?;
    let before = channel.value().await?;
    ensure!(before == "1", "the seeded mapping read channel {before:?}");

    channel.clear().await?;
    channel.send_keys(&format!("10{ENTER}")).await?;

    driver
        .wait_until("the mapping to listen on the channel typed", async || {
            let now = driver.find_one_by(MIDI_LISTENS).await?.text().await?;
            Ok(now == "controller 7 on channel 10")
        })
        .await?;

    let number = driver.find_one_by(TRIGGER_NUMBER).await?;
    number.clear().await?;
    number.send_keys("9").await?;
    driver.find_one_by(TRIGGER_CHANNEL).await?.click().await?;

    driver
        .wait_until(
            "the mapping to listen for the controller typed",
            async || {
                let now = driver.find_one_by(MIDI_LISTENS).await?.text().await?;
                Ok(now == "controller 9 on channel 10")
            },
        )
        .await?;

    driver.reload().await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    let kept = driver.find_one_by(MIDI_LISTENS).await?.text().await?;
    ensure!(
        kept == "controller 9 on channel 10",
        "the desk came back listening for {kept:?}"
    );

    Ok(())
}

/// **A row says both what it moves and the address it moves it by.**
#[tracing::instrument(skip_all)]
pub async fn a_row_says_what_it_moves_and_the_address_it_moves(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    driver.wait_count(MIDI_ADDRESS, 1).await?;

    let address = driver.find_one_by(MIDI_ADDRESS).await?.text().await?;
    ensure!(
        address == "global/midi-panic",
        "the row said its address was {address:?}"
    );

    let name = driver.find_one_by(MIDI_CONTROL).await?.text().await?;
    ensure!(!name.is_empty(), "the row named no control at all");
    ensure!(
        name != address,
        "the row said the address where a name goes"
    );

    driver.snapshot("midi-table").await?;

    Ok(())
}

/// **A mapping is switched off without being forgotten.**
#[tracing::instrument(skip_all)]
pub async fn a_mapping_is_silenced_without_being_forgotten(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    driver.wait_count(MIDI_ENABLED_ROW, 1).await?;
    driver.wait_count(MIDI_DISABLED_ROW, 0).await?;

    driver.press_nth(MIDI_ENABLE, 0).await?;

    driver.wait_count(MIDI_ROW, 1).await?;
    driver.wait_count(MIDI_DISABLED_ROW, 1).await?;

    driver.press_nth(MIDI_ENABLE, 0).await?;
    driver.wait_count(MIDI_ENABLED_ROW, 1).await?;

    Ok(())
}

/// **Forgetting a mapping is asked about, and the question names what it
/// costs.**
#[tracing::instrument(skip_all)]
pub async fn forgetting_a_mapping_is_asked_about_first(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    driver.wait_count(MIDI_CLEAR_CONFIRM, 0).await?;
    driver.press_nth(MIDI_CLEAR, 0).await?;
    driver.wait_count(MIDI_CLEAR_CONFIRM, 1).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    driver
        .find_one_by(MIDI_CLEAR_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(MIDI_ROW, 0).await?;
    driver.wait_count(MIDI_EMPTY, 1).await?;

    Ok(())
}

/// The single-mapping window's own File menu, the clear row hung from it, and
/// the question it asks -- distinct ids from the list window's row and
/// `MIDI_CLEAR_CONFIRM` above, guarding against 51867dad's parent card
/// (77c40b87), where both windows once asked the same question under the same
/// id.
const CONFIG_FILE: &str = "[data-test='midi-config-file']";
const CONFIG_CLEAR: &str = "[data-test='midi-config-clear']";
const CONFIG_CLEAR_CONFIRM: &str = "[data-test='midi-config-clear-confirm']";

/// **The list window's clear and a mapping's own window's clear ask separate
/// questions**, with both windows open together. Every menu on the desk
/// dismisses on an outside click, so the two confirms can never stand open at
/// once; this arms each in turn instead and checks it is found only by its
/// own selector, never the other window's -- which is exactly how 77c40b87
/// collided, when both windows marked their Confirm `midi-clear-confirm`.
#[tracing::instrument(skip_all)]
pub async fn each_windows_clear_confirm_is_found_by_its_own_selector(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    driver.press_nth(MIDI_CONFIGURE, 0).await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;

    driver.wait_count(MIDI_CLEAR_CONFIRM, 0).await?;
    driver.press_nth(MIDI_CLEAR, 0).await?;
    driver.wait_count(MIDI_CLEAR_CONFIRM, 1).await?;
    driver.wait_count(CONFIG_CLEAR_CONFIRM, 0).await?;

    driver.press_key(Key::Escape).await?;
    driver.wait_count(MIDI_CLEAR_CONFIRM, 0).await?;

    driver.press_nth(CONFIG_FILE, 0).await?;
    driver.press_nth(CONFIG_CLEAR, 0).await?;
    driver.wait_count(CONFIG_CLEAR_CONFIRM, 1).await?;
    driver.wait_count(MIDI_CLEAR_CONFIRM, 0).await?;

    Ok(())
}

/// The controller picker in a mapping's own form, and the line any picker
/// shows in place of rows when it has none.
const CONFIG_CONTROLLER: &str = "[data-test='midi-config-controller']";
const SELECT_EMPTY: &str = "menu [data-test='select-empty']";
const SELECT_OPTION: &str = "menu [data-test='select-option']";

/// **A picker with nothing to offer says so**, rather than opening onto its
/// title alone. A mapping built by hand on a desk with no controllers is one
/// that really has nothing to pick: its controller picker has no rows at all.
#[tracing::instrument(skip_all)]
pub async fn an_empty_picker_says_there_is_nothing_to_choose(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_EMPTY, 1).await?;

    driver.find_one_by(MIDI_ADD).await?.click().await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;

    driver.find_one_by(CONFIG_CONTROLLER).await?.click().await?;
    driver.wait_count(SELECT_EMPTY, 1).await?;
    driver.wait_count(SELECT_OPTION, 0).await?;

    let line = driver.find_one_by(SELECT_EMPTY).await?.text().await?;
    ensure!(
        line == "Nothing to choose from yet.",
        "the empty picker said {line:?}"
    );

    Ok(())
}

/// **The transport can be learned**, which is the case the whole address
/// vocabulary was widened for: play, stop and the arm are what somebody reaches
/// for without looking, and looking is what a pointer costs.
#[tracing::instrument(skip_all)]
pub async fn a_transport_control_can_be_learned(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_count(TRANSPORT_PLAY, 1).await?;

    driver
        .find_one_by(TRANSPORT_PLAY)
        .await?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    session.send_midi(Session::KEYS, &[0xb0, 12, 64]).await?;
    driver.wait_count(LEARNING, 0).await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;

    let addresses = driver.find_all(By::Css(MIDI_ADDRESS)).await?;
    let mut found = false;

    for address in addresses {
        if address.text().await? == "global/play" {
            found = true;
        }
    }

    ensure!(found, "no row named the play key");

    Ok(())
}

/// The window's own scroller, the widget its range is drawn as, and the two
/// presses that narrow it and give it back.
const CONFIG_BODY: &str = "[data-window^='midi-mapping:'] .livemix-window-body";
const CONFIG_RANGE: &str = "[data-window^='midi-mapping:'] [data-test='midi-range-field']";
const CONFIG_RANGE_BAND: &str = "[data-window^='midi-mapping:'] [data-test='midi-range-band']";
const CONFIG_STRIP: &str = "[data-window^='midi-mapping:'] [data-test='range-strip']";
const CONFIG_WHOLE: &str = "[data-test='midi-range-whole']";
const CONFIG_INVERT: &str = "[data-test='midi-range-invert']";
const CONFIG_HIGH: &str = "[data-test='midi-range-high']";
const CONFIG_LOW: &str = "[data-test='midi-range-low']";
const CONFIG_INVERTED: &str =
    "[data-window^='midi-mapping:'] [data-test='midi-range-field'][data-inverted='true']";

/// **A range is set in the form, not on an overlay parked in it**, and the
/// window stays where it was when the switch is pressed.
///
/// The range used to be drawn here as the overlay a control wears, armed for as
/// long as it was on screen: it wore its editing outline permanently, and it
/// took the focus back on every redraw. Taking focus scrolls what took it into
/// view, and the range sits near the foot of the form - so every press of the
/// switch at the top threw the window to the bottom.
#[tracing::instrument(skip_all)]
pub async fn a_mapping_sets_its_range_in_the_form_and_stays_put(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver
        .find_one_by(PORT_FADER)
        .await?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    session.send_midi(Session::KEYS, &[0xb0, 11, 64]).await?;
    driver.wait_count(LEARNING, 0).await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    driver.press_nth(MIDI_CONFIGURE, 0).await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;
    driver.wait_count(MIDI_CONFIG, 1).await?;

    driver.wait_count(CONFIG_RANGE, 1).await?;
    driver.wait_count(CONFIG_RANGE_BAND, 1).await?;
    driver.wait_count(CONFIG_STRIP, 0).await?;

    // A mapping nobody has narrowed already reaches the whole travel, so there
    // is nothing for the press to give back and nothing turned round.
    driver.wait_count(CONFIG_WHOLE, 0).await?;
    driver.wait_count(CONFIG_INVERTED, 0).await?;

    driver.snapshot("midi-range-field").await?;

    // The band, the switch and the press are one control: turning the range
    // round is a narrowing like any other, and the way back appears with it.
    driver.find_one_by(CONFIG_INVERT).await?.click().await?;

    driver.wait_count(CONFIG_INVERTED, 1).await?;
    driver.wait_count(CONFIG_WHOLE, 1).await?;

    driver.snapshot("midi-range-field-inverted").await?;

    driver.find_one_by(CONFIG_WHOLE).await?.click().await?;

    driver.wait_count(CONFIG_WHOLE, 0).await?;
    driver.wait_count(CONFIG_INVERTED, 0).await?;

    // The numbers narrow it too, and the band is drawn from what they say
    // rather than kept beside them. The press into the field below is what
    // takes the typed number: a field commits when it is left, so a test that
    // reads the value back out of the input it just typed into has asserted
    // nothing about where that number went.
    let whole = driver
        .find_one_by(CONFIG_RANGE_BAND)
        .await?
        .rect()
        .await?
        .width;

    let high = driver.find_one_by(CONFIG_HIGH).await?;
    high.clear().await?;
    high.send_keys("600").await?;

    driver.find_one_by(CONFIG_LOW).await?.click().await?;

    driver.wait_count(CONFIG_WHOLE, 1).await?;

    let narrowed = driver
        .find_one_by(CONFIG_RANGE_BAND)
        .await?
        .rect()
        .await?
        .width;

    ensure!(
        narrowed < whole,
        "the band still read {narrowed} of {whole} after the top was brought down"
    );

    let before = driver
        .find_one_by(CONFIG_BODY)
        .await?
        .prop("scrollTop")
        .await?;

    driver.find_one_by(CONFIG_ENABLED).await?.click().await?;

    driver
        .wait_until("the switch to move", async || {
            let now = driver
                .find_one_by(CONFIG_ENABLED)
                .await?
                .attr("aria-pressed")
                .await?;

            Ok(now == "false")
        })
        .await?;

    let after = driver
        .find_one_by(CONFIG_BODY)
        .await?
        .prop("scrollTop")
        .await?;

    ensure!(
        before == after,
        "the window scrolled from {before} to {after} when the switch was pressed"
    );

    Ok(())
}

/// **A control's blue strip is its mapping's range, and it is only there when
/// there is a mapping.**
#[tracing::instrument(skip_all)]
pub async fn a_ranged_control_carries_a_strip_and_an_unmapped_one_does_not(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(PORT_FADER, 1).await?;
    driver.wait_count(RANGE_STRIP, 0).await?;

    driver
        .find_one_by(PORT_FADER)
        .await?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    session.send_midi(Session::KEYS, &[0xb0, 11, 64]).await?;
    driver.wait_count(LEARNING, 0).await?;

    driver.wait_count(RANGE_STRIP, 0).await?;

    driver
        .find_one_by(PORT_FADER)
        .await?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_RANGE).await?.click().await?;

    driver.wait_count(RANGE_STRIP, 1).await?;
    driver.wait_count(PORT_FADER_STRIP, 1).await?;

    driver.snapshot("midi-range-strip").await?;

    Ok(())
}

/// **Editing a range is a mode, and nothing is drawn outside it.**
#[tracing::instrument(skip_all)]
pub async fn a_range_is_edited_only_when_it_is_asked_for(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver
        .find_one_by(PORT_FADER)
        .await?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(CONTROL_RANGE, 0).await?;

    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;
    session.send_midi(Session::KEYS, &[0xb0, 11, 64]).await?;
    driver.wait_count(LEARNING, 0).await?;

    driver.wait_count(RANGE_STRIP, 0).await?;

    driver
        .find_one_by(PORT_FADER)
        .await?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(CONTROL_RANGE, 1).await?;
    driver.find_one_by(CONTROL_RANGE).await?.click().await?;

    driver.wait_count(RANGE_EDITING, 1).await?;

    driver.snapshot("midi-range-editing").await?;

    driver.find_one_by(PORT_NAME).await?.click().await?;
    driver.wait_count(RANGE_EDITING, 0).await?;

    driver.wait_count(RANGE_STRIP, 0).await?;

    Ok(())
}

/// The menu row that hands the strip over, and a strip that has been handed it.
const CONTROL_RANGE: &str = "[data-test='control-midi-range']";
const RANGE_EDITING: &str = "[data-test='range-strip'][data-editing='true']";

/// The strip's name band, which is the press that ends an edit: the range is
/// drawn *inside* the port strip, so pressing the strip itself lands on the very
/// control being edited.
const PORT_NAME: &str = "strip[data-target-type='port'] [data-test='strip-menu']";

/// The strip a range is drawn as, and the fader it is drawn on.
const RANGE_STRIP: &str = "[data-test='range-strip']";
const PORT_FADER: &str = "strip[data-target-type='port'] fader";
const PORT_FADER_STRIP: &str = "strip[data-target-type='port'] fader [data-test='range-strip']";

/// The play key of the transport bar, which carries its address like every
/// other control that can be put on a surface.
const TRANSPORT_PLAY: &str = "[data-test='play']";

/// What a row says it moves, and the token it moves it by.
const MIDI_CONTROL: &str = "[data-test='midi-row'] [data-test='midi-control']";
const MIDI_ADDRESS: &str = "[data-test='midi-address']";

/// The row's switch, and the two states a row is drawn in.
const MIDI_ENABLE: &str = "[data-test='midi-enabled']";
const MIDI_ENABLED_ROW: &str = "[data-test='midi-row'][data-enabled='true']";
const MIDI_DISABLED_ROW: &str = "[data-test='midi-row'][data-enabled='false']";

/// The trash on a row, and the one button of the question it puts up.
const MIDI_CLEAR: &str = "[data-test='midi-clear']";
const MIDI_CLEAR_CONFIRM: &str = "[data-test='midi-clear-confirm']";

/// **A mapping lights up while the control it listens for is being touched.**
#[tracing::instrument(skip_all)]
pub async fn a_mapping_lights_up_while_its_control_moves(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    driver.wait_count(TOUCHED, 0).await?;

    driver.wait_count(MIDI_HIT, 1).await?;
    assert_eq!(hit_level(driver).await?, 0);

    session.send_midi(Session::KEYS, &[0xb0, 7, 64]).await?;
    driver.wait_count(TOUCHED, 1).await?;

    driver
        .wait_until("the meter to read the velocity", async || {
            Ok((20..80).contains(&hit_level(driver).await?))
        })
        .await?;

    driver
        .wait_until("the light to go out", async || {
            Ok(driver.find_all(By::Css(TOUCHED)).await?.is_empty())
        })
        .await?;

    assert_eq!(hit_level(driver).await?, 0);

    session.send_midi(Session::KEYS, &[0xb0, 9, 64]).await?;

    driver.wait_count(TOUCHED, 0).await?;
    assert_eq!(hit_level(driver).await?, 0);

    Ok(())
}

const TOUCHED: &str = "[data-test='midi-table'] .livemix-entity-row[data-touched='true']";

/// The meter under a mapping's row.
const MIDI_HIT: &str = "[data-test='midi-row'] [data-test='midi-hit'] line-meter";

/// How much of its travel that meter is filling, as the percentage it publishes.
async fn hit_level(driver: &TestDriver) -> Result<i32> {
    let level = driver
        .find_one_by(MIDI_HIT)
        .await?
        .attr("data-level")
        .await?;
    Ok(level.parse()?)
}

const TRIGGER_CHANNEL: &str = "[data-test='midi-trigger-channel']";
const TRIGGER_NUMBER: &str = "[data-test='midi-trigger-number']";
/// The protocol a mapping once picked for itself, which it now takes from its
/// controller, and the one line channel and number share.
const TRIGGER_MODE: &str = "[data-test='midi-trigger-mode']";
const CHANNEL_AND_NUMBER: &str = "[data-test='setting-midi-config-channel-number'] \
     .livemix-number-stepper:has(> [data-test='midi-trigger-channel']) + \
     .livemix-number-stepper > [data-test='midi-trigger-number']";

/// **A control with nothing bound to it offers to learn and nothing else.**
#[tracing::instrument(skip_all)]
pub async fn a_control_with_no_mapping_offers_only_to_learn(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(CONTROL_LEARN, 1).await?;
    driver.wait_count(CONTROL_MAPPINGS, 0).await?;

    Ok(())
}

/// **The control being learned says so, and it is the only one that does.**
#[tracing::instrument(skip_all)]
pub async fn the_control_being_learned_is_the_one_that_is_marked(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(LEARNING, 0).await?;

    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;

    driver.wait_count(LEARNING, 1).await?;
    driver
        .wait_count(&format!("{PORT_MUTE}{LEARNING}")[..], 1)
        .await?;

    driver.snapshot("midi-learning").await?;

    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 0).await?;

    Ok(())
}

/// The traffic window: the toolbar row that opens it, the live table at the top
/// and the log at the bottom.
const TRAFFIC_ENTRY: &str = "toolbar-midi-monitor";
const TRAFFIC_WINDOW: &str = "[data-window='midi-monitor']";
const SOURCE: &str = "[data-test='midi-source']";
const SOURCE_CLEAR: &str = "[data-test='midi-source-clear']";
const SOURCE_ONLY: &str = "[data-test='midi-source-only']";
const CONTROL: &str = "[data-test='midi-monitor-control']";
const LINE: &str = "[data-test='midi-line']";
const FILTER: &str = "[data-test='midi-monitor-filter']";
const FILTER_CLEAR: &str = "[data-test='midi-monitor-filter-clear']";
const LOG_MENU: &str = "[data-test='midi-monitor-log']";
const LOGGING: &str = "[data-test='midi-monitor-logging']";
const CLEAR_FILTER_SQUARE: &str = "[data-window='midi-monitor'] [data-test='clear-filter']";
const CLEAR: &str = "[data-test='midi-monitor-clear']";
const RAW: &str = "[data-test='midi-monitor-raw']";
const VIEW_MENU: &str = "[data-test='midi-monitor-view']";
const VIEW_RAW: &str = "[data-test='midi-monitor-view-raw']";
const VIEW_FOLLOW: &str = "[data-test='midi-monitor-view-follow']";

/// Open one of the traffic window's menus and press a row of it, which is how
/// every command that is not a switch is reached now that the window's bar
/// stands above its content rather than in the middle of it.
async fn monitor_command(driver: &TestDriver, menu: &str, row: &str) -> Result<()> {
    driver.find_one_by(menu).await?.click().await?;
    driver.wait_count(row, 1).await?;
    driver.find_one_by(row).await?.click().await?;
    driver.wait_count(row, 0).await?;
    Ok(())
}

/// What a line and a folded control say they are, which is the reading in a
/// word: a stable one, so this does not turn on what language the page is in.
const LINE_NAMED: &str = "[data-test='midi-line'][data-mcu]";
const SAID: &str = "[data-test='midi-line'] .livemix-midi-said";
const CONTROL_NAME: &str = "[data-test='midi-monitor-control'] .livemix-midi-control-name";
const CONTROL_VALUE: &str = "[data-test='midi-monitor-control'] .livemix-midi-control-value";

/// **A surface that speaks Mackie Control is read in it**, which is the whole
/// of what saying so on the controller buys: nothing in the bytes says a note is
/// the play key, and until this was decoded the window answered "Ch 1, Note 94"
/// for the one message somebody most often opens it about.
#[tracing::instrument(skip_all)]
pub async fn an_mcu_surface_is_read_in_its_own_vocabulary(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;

    driver.wait_count(SOURCE, 1).await?;
    driver.wait_count(LINE, 2).await?;

    driver.wait_count(LINE_NAMED, 2).await?;

    driver
        .wait_texts(SAID, ["Play = 127", "Fader 3 = 7016"])
        .await?;

    driver.wait_texts(CONTROL_NAME, ["Play", "Fader 3"]).await?;

    driver.wait_texts(CONTROL_VALUE, ["127", "7016"]).await?;

    driver.snapshot("midi-traffic-mcu").await?;

    driver.find_one_by(RAW).await?.click().await?;

    driver
        .wait_texts(SAID, ["Ch 1, Note 94 = 127", "Ch 3, Bend = -1176"])
        .await?;

    driver.wait_count(LINE_NAMED, 0).await?;

    driver
        .wait_texts(CONTROL_NAME, ["Ch 1, Note 94", "Ch 3, Bend"])
        .await?;

    Ok(())
}

/// **A desk nobody has told about a device has heard nothing**, and says so
/// rather than drawing an empty table: the window opens on a fresh mixer and
/// the sentence it shows is the one that says what to do about it.
#[tracing::instrument(skip_all)]
pub async fn the_traffic_window_says_when_nothing_has_been_heard(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(TRAFFIC_WINDOW, 1).await?;

    driver.wait_count(SOURCE, 0).await?;
    driver.wait_count(LINE, 0).await?;

    driver.snapshot("midi-traffic-empty").await?;

    Ok(())
}

/// **A message sent while the window is up arrives in it.**
///
/// Every other test of this window is handed a log the desk already had before
/// the window opened, so all of them answer the same question: whether one
/// poll starting from nothing draws what is already there. None of them touches
/// the half a person actually watches - a desk that was quiet, a window opened
/// on it, and a controller moved. That path is the poll cursor advancing, the
/// window's own gate on the answer, and the redraw, and it was reported dead.
#[tracing::instrument(skip_all)]
pub async fn a_message_sent_while_the_window_is_up_arrives_in_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(TRAFFIC_WINDOW, 1).await?;

    driver.wait_count(SOURCE, 0).await?;
    driver.wait_count(LINE, 0).await?;

    session.send_midi(Session::KEYS, &[0xb0, 7, 64]).await?;

    driver.wait_count(LINE, 1).await?;
    driver.wait_count(SOURCE, 1).await?;
    driver.wait_texts(SAID, ["Ch 1, CC 7 = 64"]).await?;

    // A second one, on a cursor that has already moved once: the first line a
    // window draws and every line after it are different arithmetic.
    session.send_midi(Session::PADS, &[0x91, 36, 127]).await?;

    driver.wait_count(LINE, 2).await?;
    driver.wait_count(SOURCE, 2).await?;
    driver
        .wait_texts(SAID, ["Ch 1, CC 7 = 64", "Ch 2, Note 36 = 127"])
        .await?;

    driver.snapshot("midi-traffic-live").await?;

    Ok(())
}

/// **Every message, grouped by the device that sent it, and where each control
/// stands now.**
#[tracing::instrument(skip_all)]
pub async fn traffic_is_grouped_by_the_device_that_sent_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;

    driver.wait_count(SOURCE, 2).await?;

    driver.wait_count(LINE, 6).await?;

    driver
        .wait_texts(
            "[data-test='midi-monitor-control'] .livemix-midi-control-name",
            ["Ch 1, Note 60", "Ch 1, CC 7", "Ch 2, Note 36"],
        )
        .await?;

    driver
        .wait_texts(
            "[data-test='midi-monitor-control'] .livemix-midi-control-value",
            ["0", "100", "127"],
        )
        .await?;

    let mut answers = Vec::new();

    for control in driver.find_all(By::Css(CONTROL)).await? {
        answers.push(control.attr("data-held").await?);
    }

    ensure!(
        answers == ["false", "false", "true"],
        "the table says {answers:?} about what is held"
    );

    driver.snapshot("midi-traffic").await?;

    Ok(())
}

/// **Pressing a source narrows the log to it**, which is the other half of
/// grouping: the table above is per device, and the list below is one stream
/// until somebody asks it not to be.
#[tracing::instrument(skip_all)]
pub async fn the_log_narrows_to_one_source_and_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(LINE, 6).await?;

    driver.press_nth(SOURCE_ONLY, 1).await?;
    driver.wait_count(LINE, 1).await?;
    driver.wait_count(SOURCE, 1).await?;

    driver.press_nth(SOURCE_ONLY, 0).await?;
    driver.wait_count(LINE, 6).await?;
    driver.wait_count(SOURCE, 2).await?;

    driver.press_nth(SOURCE_ONLY, 0).await?;
    driver.wait_count(LINE, 5).await?;
    driver.wait_count(SOURCE, 1).await?;

    driver.wait_count(FILTER, 1).await?;
    driver.snapshot("midi-traffic-filtered").await?;

    driver.find_one_by(FILTER_CLEAR).await?.click().await?;

    driver.wait_count(LINE, 6).await?;
    driver.wait_count(SOURCE, 2).await?;
    driver.wait_count(FILTER, 0).await?;

    Ok(())
}

/// **The one way out of a narrowing is the line that says the window is
/// narrowed.** There used to be three: an Everything button in the window's
/// own bar, the clear-filter square the window chrome injects, and this. All
/// three ended in the same retarget, and two of them stood a page away from
/// the sentence they undid.
///
/// Clearing the narrowing is also not clearing the log: what the desk is
/// holding comes back whole, which is the confusion the two neighbouring
/// commands invited.
#[tracing::instrument(skip_all)]
pub async fn clearing_the_filter_gives_back_the_whole_log(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(LINE, 6).await?;

    driver.wait_count(FILTER, 0).await?;
    driver.wait_count(CLEAR_FILTER_SQUARE, 0).await?;

    driver.press_nth(SOURCE_ONLY, 1).await?;
    driver.wait_count(LINE, 1).await?;
    driver.wait_count(FILTER, 1).await?;

    // The chrome's clear-filter square is not offered to a window that says
    // what it is narrowed to on a line of its own.
    driver.wait_count(CLEAR_FILTER_SQUARE, 0).await?;

    driver.find_one_by(FILTER_CLEAR).await?.click().await?;

    driver.wait_count(FILTER, 0).await?;
    driver.wait_count(LINE, 6).await?;
    driver.wait_count(SOURCE, 2).await?;

    Ok(())
}

/// **The window's commands stand in its bar, above what they act on.** Raw and
/// Follow keep a button as well as a row, because a person has to be able to
/// read them without opening anything; Clear log and Logging are rows only.
#[tracing::instrument(skip_all)]
pub async fn the_traffic_window_stands_its_commands_in_its_bar(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(LINE, 2).await?;

    driver.snapshot("midi-traffic-bar").await?;

    driver.find_one_by(LOG_MENU).await?.click().await?;
    driver.wait_count(CLEAR, 1).await?;
    driver.wait_count(LOGGING, 1).await?;
    driver.snapshot("midi-traffic-log-menu").await?;

    driver.press_key(Key::Escape).await?;
    driver.wait_count(CLEAR, 0).await?;

    driver.find_one_by(VIEW_MENU).await?.click().await?;
    driver.wait_count(VIEW_RAW, 1).await?;
    driver.wait_count(VIEW_FOLLOW, 1).await?;
    driver.snapshot("midi-traffic-view-menu").await?;

    // The row and the button are the same switch: pressing the row lights the
    // button, which is the whole of why the button is kept.
    driver.find_one_by(VIEW_RAW).await?.click().await?;
    driver.wait_count(VIEW_RAW, 0).await?;

    ensure!(
        driver.find_one_by(RAW).await?.pressed().await?,
        "the Raw button does not say it is on after its menu row was pressed"
    );

    driver
        .wait_texts(SAID, ["Ch 1, Note 94 = 127", "Ch 3, Bend = -1176"])
        .await?;

    Ok(())
}

/// **The log can be thrown away, and throwing it away empties the desk rather
/// than the window.**
#[tracing::instrument(skip_all)]
pub async fn the_log_can_be_cleared_and_the_desk_forgets_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;

    driver.wait_count(LINE, 6).await?;
    driver.wait_count(SOURCE, 2).await?;

    monitor_command(driver, LOG_MENU, CLEAR).await?;

    driver.wait_count(LINE, 0).await?;

    driver.wait_count(SOURCE, 2).await?;

    driver.snapshot("midi-traffic-cleared").await?;

    driver.press_nth(SOURCE_CLEAR, 0).await?;
    driver.wait_count(SOURCE, 1).await?;

    driver.press_nth(SOURCE_CLEAR, 0).await?;
    driver.wait_count(SOURCE, 0).await?;

    driver.wait_count(SOURCE, 0).await?;

    Ok(())
}

/// **The traffic window lists what the desk can *hear on*, not only what has
/// spoken.**
#[tracing::instrument(skip_all)]
pub async fn the_traffic_window_lists_the_ports_it_listens_on(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;

    driver.wait_count(SOURCE, 0).await?;

    driver.wait_count(TRAFFIC_ROW, 0).await?;
    driver.wait_count(TRAFFIC_NONE, 1).await?;

    driver.wait_count(TRAFFIC_ADD, 0).await?;

    Ok(())
}

const TRAFFIC_ROW: &str = "[data-test='midi-devices-row'] .livemix-form-label";
/// What stands where the rows would, on a desk with no control port on it.
const TRAFFIC_NONE: &str = "[data-test='midi-devices-none']";
/// The press that used to name a device from this window. Asserted *absent*
/// now; see the test above.
const TRAFFIC_ADD: &str = "[data-test='midi-devices-add']";

/// Naming hardware is a press that opens a menu, on the channel the rule is
/// written on: the trigger opens it and a row in it writes the rule.
const ADD_DEVICE: &str = "[data-test='rule-hardware']";
const OFFERED: &str = "[data-test='rule-hardware-row']";

/// The mixer presses this test drives to get a port and its rules on screen.
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const RULES_WINDOW: &str = "[data-window^='rules:']";
const RULE_INPUT: &str = "[data-test='rule-input']";

/// **A MIDI device is not a node, and the menu has to say the device's name.**
///
/// The hardware button only stands on a channel with its own MIDI endpoint
/// (`rules::Rules::section`'s `midi` check), so this makes a MIDI port rather
/// than pressing `ADD_INPUT` plainly, which is the audio default and would
/// leave the button absent on every channel of it.
#[tracing::instrument(skip_all)]
pub async fn a_bridged_keyboard_is_offered_by_its_own_name(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(PORT_MENU, 0, "rules").await?;
    driver.wait_count(RULES_WINDOW, 1).await?;

    driver.wait_count(RULE_INPUT, 0).await?;

    driver.press_nth(ADD_DEVICE, 0).await?;

    driver
        .wait_texts(
            OFFERED,
            [Session::THROUGH, Session::KEYBOARD, Session::SYNTH],
        )
        .await?;

    driver.press_nth(OFFERED, 1).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    driver.press_nth(ADD_DEVICE, 0).await?;
    driver
        .wait_texts(OFFERED, [Session::THROUGH, Session::SYNTH])
        .await?;

    driver.snapshot("midi-devices").await?;

    Ok(())
}

/// The network page, and what is on it before anybody has joined anything.
const SETTINGS_ENTRY: &str = "toolbar-settings";
const SETTINGS_TAB: &str = "settings-tab";
const NETWORK_PAGE: &str = "network";
const UDP: &str = "[data-test='peers-udp']";
const UDP_PORT: &str = "[data-test='peers-udp-port']";
const UDP_HOST: &str = "[data-test='peers-udp-host']";
const UDP_HOST_MENU: &str = "[data-test='peers-udp-host-menu']";
const UDP_HOST_ROW: &str = "[data-test='peers-udp-host-row']";
const UDP_HOST_CUSTOM: &str = "[data-test='peers-udp-host-custom']";
const UDP_UNBOUND: &str = "[data-test='peers-udp-unbound']";
/// How many blocks a link waits through, which is one button naming the
/// depth it is at with the rest behind it.
const JITTER: &str = "[data-test='peers-jitter']";
const OWN_KEY: &str = "[data-test='peers-own-key']";
const PEER: &str = "[data-test='peer']";
const ADD_ADDRESS: &str = "[data-test='peer-add-address']";
const ADD_KEY: &str = "[data-test='peer-add-key']";
const ADD: &str = "[data-test='peer-add']";
/// The ghost at the foot of the list, which is where a peer is made: the fields
/// are the row it will be and they are not there until it is asked for.
const ADD_OPEN: &str = "[data-test='peer-add-open']";
const REMOVE: &str = "[data-test='peer-remove']";
/// Removing a peer takes an address and a credential off the desk, so the press
/// arms a question rather than doing it.
const REMOVE_CONFIRM: &str = "[data-test='peer-remove-confirm']";

/// **A setting that is not in force yet is greyed rather than gone.**
#[tracing::instrument(skip_all)]
pub async fn udp_settings_are_disabled_rather_than_hidden(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, NETWORK_PAGE).await?;

    let port_off = format!("{UDP_PORT}:disabled");
    let jitter_off = format!("{JITTER}:disabled");
    let host_off = format!("{UDP_HOST}:disabled");

    driver.wait_count(UDP_PORT, 1).await?;
    driver.wait_count(&port_off, 1).await?;
    driver.wait_count(&jitter_off, 1).await?;
    driver.wait_count(&host_off, 1).await?;

    let offered = driver.find_one_by(UDP_PORT).await?.value().await?;
    ensure!(
        offered == "8141",
        "the port that would be taken is not shown while UDP is off: {offered}"
    );

    driver.find_one_by(UDP).await?.click().await?;

    driver.wait_count(&port_off, 0).await?;
    driver.wait_count(&jitter_off, 0).await?;
    driver.wait_count(&host_off, 0).await?;

    driver.wait_count(UDP_HOST_MENU, 0).await?;
    driver.find_one_by(UDP_HOST).await?.click().await?;
    driver.wait_count(UDP_HOST_MENU, 1).await?;

    let rows = driver.find_all_texts(UDP_HOST_ROW).await?;
    ensure!(
        rows.len() >= 2,
        "the address menu offered nothing to pick: {rows:?}"
    );

    let loopback = rows
        .iter()
        .position(|row| row.contains(api::Bind::LOOPBACK))
        .context("the address menu offered no loopback row")?;

    driver.press_nth(UDP_HOST_ROW, loopback).await?;

    driver.wait_count(UDP_HOST_MENU, 0).await?;
    driver.wait_texts(UDP_HOST, [api::Bind::LOOPBACK]).await?;

    driver.snapshot("udp").await?;

    driver.find_one_by(UDP).await?.click().await?;
    driver.wait_count(&port_off, 1).await?;

    Ok(())
}

/// **A UDP address that cannot be opened says so on the page.**
#[tracing::instrument(skip_all)]
pub async fn a_udp_address_that_cannot_be_opened_says_so(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, NETWORK_PAGE).await?;

    driver
        .wait_count(&format!("{UDP_PORT}:disabled"), 1)
        .await?;
    driver.wait_count(UDP_UNBOUND, 0).await?;

    driver.find_one_by(UDP).await?.click().await?;

    pick_host(driver, api::Bind::LOOPBACK).await?;
    driver.wait_count(UDP_UNBOUND, 0).await?;

    pick_host(driver, api::Bind::ANY).await?;
    driver.wait_count(UDP_UNBOUND, 0).await?;

    driver.find_one_by(UDP_HOST).await?.click().await?;
    driver.wait_count(UDP_HOST_MENU, 1).await?;

    driver
        .find_one_by(UDP_HOST_CUSTOM)
        .await?
        .send_keys("192.0.2.1\u{e007}")
        .await?;

    driver.wait_count(UDP_UNBOUND, 1).await?;

    driver.snapshot("udp-unbound").await?;

    pick_host(driver, api::Bind::ANY).await?;
    driver.wait_count(UDP_UNBOUND, 0).await?;

    driver.find_one_by(UDP).await?.click().await?;

    Ok(())
}

/// Pick one of the offered addresses out of the UDP address menu.
async fn pick_host(driver: &TestDriver, address: &str) -> Result<()> {
    driver.find_one_by(UDP_HOST).await?.click().await?;
    driver.wait_count(UDP_HOST_MENU, 1).await?;

    let rows = driver.find_all_texts(UDP_HOST_ROW).await?;

    let row = rows
        .iter()
        .position(|row| row.contains(address))
        .with_context(|| format!("the address menu offered no {address} row"))?;

    driver.press_nth(UDP_HOST_ROW, row).await?;
    driver.wait_count(UDP_HOST_MENU, 0).await?;
    Ok(())
}

/// **A machine has a key before anybody goes looking for it**, and joining one
/// is three fields and a press.
#[tracing::instrument(skip_all)]
pub async fn a_peer_is_joined_with_an_address_and_a_key(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, NETWORK_PAGE).await?;

    let key = driver.find_one_by(OWN_KEY).await?.text().await?;
    ensure!(!key.is_empty(), "the machine has no key to be joined with");

    driver.wait_count(PEER, 0).await?;

    driver.find_one_by(ADD_OPEN).await?.click().await?;

    driver
        .find_one_by(ADD_ADDRESS)
        .await?
        .send_keys("stage-left:8140\u{e007}")
        .await?;

    driver
        .find_one_by(ADD_KEY)
        .await?
        .send_keys("hunter2\u{e007}")
        .await?;

    driver.find_one_by(ADD).await?.click().await?;

    driver.wait_count(PEER, 1).await?;

    driver.wait_count("[data-test='peer-address']", 0).await?;
    driver
        .wait_texts("[data-test='peer-name']", ["stage-left:8140"])
        .await?;

    driver
        .wait_until(
            format_args!("the peer to report where it stands"),
            async || {
                let states = driver.find_all_texts("[data-test='peer-state']").await?;
                Ok(states.len() == 1 && states[0] != "Connecting")
            },
        )
        .await?;

    driver.snapshot("peers").await?;

    driver.find_one_by(REMOVE).await?.click().await?;
    driver.find_one_by(REMOVE_CONFIRM).await?.click().await?;
    driver.wait_count(PEER, 0).await?;

    Ok(())
}

/// **Two mixers join, and the link says so on both counts: up, and then gone.**
#[tracing::instrument(skip_all)]
pub async fn two_mixers_join_and_say_when_one_goes(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let far = session.peer();

    let key = far.peer_key().await?;

    let address = format!("localhost:{}", far.port());

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, NETWORK_PAGE).await?;

    driver.find_one_by(ADD_OPEN).await?.click().await?;

    driver
        .find_one_by(ADD_ADDRESS)
        .await?
        .send_keys(&format!("{address}\u{e007}"))
        .await?;

    driver
        .find_one_by(ADD_KEY)
        .await?
        .send_keys(&format!("{key}\u{e007}"))
        .await?;

    driver.find_one_by(ADD).await?.click().await?;
    driver.wait_count(PEER, 1).await?;

    wait_peer_state(driver, "connected").await?;
    driver.snapshot("peers-connected").await?;

    session.stop_peer().await?;

    wait_peer_state(driver, "down").await?;
    driver.wait_count(PEER, 1).await?;

    session.start_peer().await?;
    wait_peer_state(driver, "connected").await?;

    Ok(())
}

/// Wait until the one configured peer reports the state named.
async fn wait_peer_state(driver: &TestDriver, state: &str) -> Result<()> {
    driver
        .wait_until(format_args!("the link to report {state}"), async || {
            let found = driver.find_all(By::Css("[data-test='peer-state']")).await?;

            let mut states = Vec::new();

            for element in found {
                states.push(element.attr("data-state").await?);
            }

            Ok(states == [state])
        })
        .await
}

/// **A bridge's MIDI ports are each their own row, and the side can be filtered
/// to them.**
#[tracing::instrument(skip_all)]
pub async fn midi_ports_are_their_own_rows_and_can_be_filtered_to(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MATRIX).await?;

    let all = driver.find_all(By::Css(SOURCE_ROW)).await?.len();
    ensure!(all > 1, "the machine drew {all} lines on the row axis");

    driver.find_one_by(SIGNALS_AUDIO).await?.click().await?;

    driver
        .wait_until(
            "a MIDI bridge to survive the audio side going",
            async || Ok(driver.find_all(By::Css(SOURCE_ROW)).await?.len() == all),
        )
        .await?;

    driver.find_one_by(SIGNALS_AUDIO).await?.click().await?;
    driver.find_one_by(SIGNALS_MIDI).await?.click().await?;

    driver
        .wait_until("the axis to drop every MIDI line", async || {
            Ok(driver.find_all(By::Css(SOURCE_ROW)).await?.is_empty())
        })
        .await?;

    driver.wait_count(SIGNALS_MIDI, 1).await?;

    driver.find_one_by(SIGNALS_MIDI).await?.click().await?;

    driver
        .wait_until("every line to come back", async || {
            Ok(driver.find_all(By::Css(SOURCE_ROW)).await?.len() == all)
        })
        .await?;

    Ok(())
}

/// The run at the head of the axis this control narrows. On the row axis, since
/// the merged matrix filters each side on its own and these tests are about what
/// the machine offers *into* this desk.
const SIGNALS_AUDIO: &str = "[data-window^='routing:'] [data-test='routing-from-audio']";
const SIGNALS_MIDI: &str = "[data-window^='routing:'] [data-test='routing-from-midi']";

/// The press that folds a device into the one line it is, and opens it back out.
/// Only the live ones: a device publishing a single port has nothing to fold and
/// carries the press greyed, so an index taken over all of them would as often
/// as not be pressing an inert one.
const NODE_OPEN: &str = "[data-window^='routing:'] \
                         [data-test='routing-actions'][data-axis='from'][data-kind='device'] \
                         [data-test='routing-open']:not([aria-disabled])";

/// Both patchbay directions open the same routing matrix.
const MATRIX: &str = "toolbar-routing";

/// One line of the machine's, which is one port out in the graph. **Scoped by
/// axis, which is what used to be said by which window it was in**: the two
/// patchbays are one matrix, so a device feeding this desk is a row and a device
/// this desk feeds is a column, and a selector naming neither would count both.
const SOURCE_ROW: &str = "[data-window^='routing:'] \
                          [data-test='routing-line'][data-axis='from'][data-kind='device']";
const DESTINATION_ROW: &str = "[data-window^='routing:'] \
                               [data-test='routing-line'][data-axis='to'][data-kind='device']";

/// The press that makes a MIDI channel rather than an audio one: the other kind
/// is a right-click away, on the same button.
const ADD_OUTPUT: &str = "[data-test='add-output']";
const ADD_MIDI: &str = "[data-test='add-signal-midi']";

/// **A bridge's keyboards fold away, and they come back.**
#[tracing::instrument(skip_all)]
pub async fn a_midi_node_folds_away_and_comes_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MATRIX).await?;

    let all = driver.find_all(By::Css(SOURCE_ROW)).await?.len();
    ensure!(all > 1, "the machine drew {all} lines on the row axis");

    driver.press_nth(NODE_OPEN, 0).await?;

    driver
        .wait_until("the node to fold into the one row it is", async || {
            Ok(driver.find_all(By::Css(SOURCE_ROW)).await?.len() < all)
        })
        .await?;

    driver.press_nth(NODE_OPEN, 0).await?;
    driver.wait_count(SOURCE_ROW, all).await?;

    Ok(())
}

/// **What one mixer offers, the other draws — and both directions cross.**
#[tracing::instrument(skip_all)]
pub async fn a_peers_ports_are_drawn_on_both_sides(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let far = session.peer();
    let key = far.peer_key().await?;
    let address = format!("localhost:{}", far.port());

    let near = driver
        .visit(&format!("http://localhost:{}/", far.port()), "page-mix")
        .await?;

    add_midi_channels(driver).await?;

    driver.visit(&near, "page-mix").await?;
    add_midi_channels(driver).await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, NETWORK_PAGE).await?;

    driver.find_one_by(ADD_OPEN).await?.click().await?;

    driver
        .find_one_by(ADD_ADDRESS)
        .await?
        .send_keys(&format!("{address}\u{e007}"))
        .await?;

    driver
        .find_one_by(ADD_KEY)
        .await?
        .send_keys(&format!("{key}\u{e007}"))
        .await?;

    driver.find_one_by(ADD).await?.click().await?;
    wait_peer_state(driver, "connected").await?;

    driver.open_window(MATRIX).await?;

    driver.wait_count(SOURCE_ROW, 1).await?;
    let source = one_row(driver, SOURCE_ROW).await?;

    driver.wait_count(DESTINATION_ROW, 1).await?;
    let destination = one_row(driver, DESTINATION_ROW).await?;

    assert_eq!(source, destination, "the two rows named two peers");
    assert!(!source.is_empty(), "the row named no peer at all");

    driver.snapshot("peer-ports").await?;
    Ok(())
}

/// Make one MIDI input and one MIDI output on whichever desk is on screen.
async fn add_midi_channels(driver: &TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;

    for add in [ADD_INPUT, ADD_OUTPUT] {
        driver.find_one_by(add).await?.context_click().await?;
        driver.find_one_by(ADD_MIDI).await?.click().await?;
    }

    driver.wait_count(PORT_STRIP, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// The node the one row on screen names.
async fn one_row(driver: &TestDriver, by: &str) -> Result<String> {
    let row = driver.find_one_by(by).await?;
    row.attr("data-node").await
}

/// The row in a MIDI channel's own menu that attaches this window to it, and
/// the press in this window that lets go again.
const WATCH_ROW: &str = "[data-test='watch-midi']";
const WATCH_ON: &str = "[data-test='watch-midi'].livemix-active";
const DETACH: &str = "[data-test='midi-devices-detach']";
const WATCHED_ROW: &str = "[data-test='midi-devices-row'][data-held='watch']";
/// A strip's menu while it is up, so a press that closes one is waited for
/// rather than raced.
const STRIP_MENU_OPEN: &str = ".livemix-context-catcher";
/// The traffic window's own close, which has to be used between presses on a
/// strip: the window docks over the mixer.

/// **The traffic window is attached to a MIDI channel from the channel's own
/// menu, and says so.**
#[tracing::instrument(skip_all)]
pub async fn a_midi_channel_is_watched_from_its_own_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;

    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 2).await?;

    driver
        .find_one_by(ADD_OUTPUT)
        .await?
        .context_click()
        .await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 3).await?;

    driver.find_one_by(EDIT).await?.click().await?;

    driver.context_press_nth(PORT_MENU, 0).await?;
    driver.wait_count(STRIP_MENU_OPEN, 1).await?;
    driver.wait_count(WATCH_ROW, 0).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(STRIP_MENU_OPEN, 0).await?;

    driver.context_press_nth(PORT_MENU, 2).await?;
    driver.wait_count(STRIP_MENU_OPEN, 1).await?;
    driver.wait_count(WATCH_ROW, 0).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(STRIP_MENU_OPEN, 0).await?;

    driver.context_press_nth(PORT_MENU, 1).await?;
    driver.wait_count(WATCH_ROW, 1).await?;
    driver.press_nth(WATCH_ROW, 0).await?;

    driver.wait_count(TRAFFIC_WINDOW, 1).await?;

    driver.wait_count(WATCHED_ROW, 1).await?;
    driver.wait_count(TRAFFIC_ROW, 1).await?;
    driver.wait_count(TRAFFIC_NONE, 0).await?;
    driver.wait_count(DETACH, 1).await?;

    driver.close_window(TRAFFIC_WINDOW).await?;

    driver.wait_count(TRAFFIC_WINDOW, 0).await?;

    driver.context_press_nth(PORT_MENU, 1).await?;
    driver.wait_count(WATCH_ON, 1).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(STRIP_MENU_OPEN, 0).await?;

    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(WATCHED_ROW, 1).await?;

    driver.press_nth(DETACH, 0).await?;
    driver.wait_count(WATCHED_ROW, 0).await?;
    driver.wait_count(TRAFFIC_ROW, 0).await?;
    driver.wait_count(DETACH, 0).await?;
    driver.wait_count(TRAFFIC_NONE, 1).await?;

    driver.close_window(TRAFFIC_WINDOW).await?;

    driver.wait_count(TRAFFIC_WINDOW, 0).await?;

    driver.context_press_nth(PORT_MENU, 1).await?;
    driver.wait_count(WATCH_ROW, 1).await?;
    driver.wait_count(WATCH_ON, 0).await?;

    driver.press_nth(WATCH_ROW, 0).await?;
    driver.wait_count(WATCHED_ROW, 1).await?;

    driver.snapshot("midi-watch-a-channel").await?;

    Ok(())
}

/// Making a bus, and the signal offered on a right-click over the press.
const ADD_BUS: &str = "[data-test='add-bus']";

/// The two bus strips this makes: the desk's own, which carries samples, and
/// the one made to carry notes. A strip says `data-signal` only where it
/// carries notes and nothing else, which is what tells the two apart.
const AUDIO_BUS_MENU: &str =
    "strip[data-target-type='bus']:not([data-signal]) [data-test='strip-menu']";
const MIDI_BUS_MENU: &str =
    "strip[data-target-type='bus'][data-signal='midi'] [data-test='strip-menu']";

/// The row the traffic window's device list keeps for a watched bus, and the
/// press on it that lets go.
const WATCHED_BUS: &str = "[data-test='midi-devices-row'][data-held='watch']";
const DETACH_BUS: &str = "[data-test='midi-devices-detach'][data-bus]";

/// **A bus is watched from its own strip and let go of from the traffic
/// window's list.**
///
/// The strip offers the ear on what the bus *carries* rather than on what it
/// was made as, so a bus of samples has no ear to offer and a bus of notes
/// does. That is also why the window keeps a row of its own for a watched bus:
/// the strip's press goes away the moment the bus stops carrying messages, and
/// a watch with nowhere left to press would be one nothing could let go of.
#[tracing::instrument(skip_all)]
pub async fn a_bus_is_watched_from_its_strip_and_let_go_from_the_list(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_BUS).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(MIDI_BUS_MENU, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // A bus of samples carries nothing the window could draw, so it is not
    // offered the ear at all.
    driver.context_press_nth(AUDIO_BUS_MENU, 0).await?;
    driver.wait_count(STRIP_MENU_OPEN, 1).await?;
    driver.wait_count(WATCH_ROW, 0).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(STRIP_MENU_OPEN, 0).await?;

    driver.context_press_nth(MIDI_BUS_MENU, 0).await?;
    driver.wait_count(WATCH_ROW, 1).await?;
    driver.wait_count(WATCH_ON, 0).await?;
    driver.press_nth(WATCH_ROW, 0).await?;

    // Pressing it opens the window and puts the bus in its list, with a press
    // of its own to let go by.
    driver.wait_count(TRAFFIC_WINDOW, 1).await?;
    driver.wait_count(WATCHED_BUS, 1).await?;
    driver.wait_count(DETACH_BUS, 1).await?;
    driver.wait_count(TRAFFIC_NONE, 0).await?;

    driver.snapshot("midi-watch-a-bus").await?;

    // The strip says it is being listened to, read with the window out of the
    // way -- it docks over the mixer.
    driver.close_window(TRAFFIC_WINDOW).await?;

    driver.wait_count(TRAFFIC_WINDOW, 0).await?;
    driver.context_press_nth(MIDI_BUS_MENU, 0).await?;
    driver.wait_count(WATCH_ON, 1).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(STRIP_MENU_OPEN, 0).await?;

    // Letting go from the list is the half the strip cannot do once the bus
    // stops carrying, so it is the half that has to work from here.
    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(WATCHED_BUS, 1).await?;
    driver.press_nth(DETACH_BUS, 0).await?;
    driver.wait_count(WATCHED_BUS, 0).await?;
    driver.wait_count(DETACH_BUS, 0).await?;
    driver.wait_count(TRAFFIC_NONE, 1).await?;

    driver.close_window(TRAFFIC_WINDOW).await?;

    driver.wait_count(TRAFFIC_WINDOW, 0).await?;
    driver.context_press_nth(MIDI_BUS_MENU, 0).await?;
    driver.wait_count(WATCH_ROW, 1).await?;
    driver.wait_count(WATCH_ON, 0).await?;

    Ok(())
}

/// The two crossings this arrangement is made of: the one that hands the
/// instrument to a channel, and the one that sends that channel into the bus.
const INSTRUMENT_LINK: &str = "[data-test='routing-link-cell'] .livemix-link-toggle";
const SEND_CELL: &str = "[data-test='routing-send-cell'] .livemix-link-toggle";
const SEND_ON: &str = "[data-test='routing-send-cell'] .livemix-link-toggle.livemix-on";

/// **A bus that was never laid out for messages is offered the ear once they
/// reach it.**
///
/// MIDI support off says a bus has no message layout of its own, not that it
/// refuses what is sent: nothing in the engine masks a bus's event claim, so
/// such a bus merges whatever is routed into it and hands it to every
/// destination with a message endpoint. The strip used to read the flag, which
/// left that traffic with nothing to listen to it with, so the Watch MIDI row
/// follows the live reading the desk publishes instead (user decision,
/// 2026-09-08). It stands here on the desk's own audio bus.
///
/// **The engine has to be running for there to be a live reading at all.** A
/// browser fixture without audio never recomputes what a bus carries, so a bus
/// there only ever reads back the seed it was made with - which is the flag,
/// and would make this test pass while proving nothing. The virtual instrument
/// is the one source of messages the internal engine has without hardware, so
/// it is what feeds the channel that is sent into the bus.
#[tracing::instrument(skip_all)]
pub async fn a_bus_with_midi_off_is_watched_once_messages_reach_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1600, 1000).await?;
    super::keyboard::enable_instrument(driver).await?;

    driver.press_nth(EDIT, 0).await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.press_nth(ADD_MIDI, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.press_nth(EDIT, 0).await?;

    // Nothing reaches the desk's own bus yet and it was never laid out for
    // messages, so there is nothing on it to listen to.
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.context_press_nth(AUDIO_BUS_MENU, 0).await?;
    driver.wait_count(STRIP_MENU_OPEN, 1).await?;
    driver.wait_count(WATCH_ROW, 0).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(STRIP_MENU_OPEN, 0).await?;

    // Give the channel the instrument, then send the channel into the bus.
    // Neither gesture says anything about MIDI support: the bus is left as it
    // was made.
    driver.open_window("toolbar-routing").await?;
    driver.wait_count(INSTRUMENT_LINK, 1).await?;
    driver.press_nth(INSTRUMENT_LINK, 0).await?;
    driver.wait_count(SEND_CELL, 1).await?;
    driver.press_nth(SEND_CELL, 0).await?;
    driver.wait_count(SEND_ON, 1).await?;

    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.context_press_nth(AUDIO_BUS_MENU, 0).await?;
    driver.wait_count(WATCH_ROW, 1).await?;
    driver.wait_count(WATCH_ON, 0).await?;
    driver.press_nth(WATCH_ROW, 0).await?;

    driver.wait_count(TRAFFIC_WINDOW, 1).await?;
    driver.wait_count(WATCHED_BUS, 1).await?;
    driver.wait_count(DETACH_BUS, 1).await?;
    driver.wait_count(TRAFFIC_NONE, 0).await?;

    driver.snapshot("midi-watch-a-carrying-bus").await?;

    Ok(())
}
