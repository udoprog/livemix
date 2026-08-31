//! The window that lists what a control controller moves.

use e2e::prelude::*;

/// The MIDI row of the toolbar's windows menu, and the window it opens.
const MIDI_ENTRY: &str = "toolbar-midi";
const MIDI_WINDOW: &str = "[data-window='midi']";

/// The table, a row of it, and what stands in it when there is nothing to list.
const MIDI_TABLE: &str = "[data-test='midi-table']";
const MIDI_EMPTY: &str = "[data-test='midi-table'] .entity-empty";
const MIDI_ROW: &str = "[data-test='midi-row']";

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
    // **A delta, not a total.** What a fresh desk ships with is not this test's
    // to state, and the one strip that matters here is the one added above.
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // **The strip this test made, not the first one on the desk**, which is the
    // one at the end of the run the desk already had.
    let mutes = driver.find_all(By::Css(PORT_MUTE)).await?;

    mutes
        .get(before_strips)
        .context("the strip this test made had no mute")?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    // A controller moved, from a device that has never been named. **That is
    // deliberate**: learning is how a controller becomes useful before anybody has
    // been to the settings page, and a mapping against an unnamed device is
    // exactly what a first-run desk produces.
    session.send_midi(Session::KEYS, &[0xb0, 7, 64]).await?;

    // Nothing is armed any more, because the message that arrived was taken.
    driver.wait_count(LEARNING, 0).await?;

    // And the mapping is in the window, which is the half arming alone cannot
    // show.
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_EMPTY, 0).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    // What it listens for is what was sent: controller 7 on channel 1. The row
    // says which control it moves and whether it is on; what *message* it
    // answers to is a form, and the form is a press away.
    driver.press_nth(MIDI_CONFIGURE, 0).await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;

    let number = driver.find_one_by(TRIGGER_NUMBER).await?.value().await?;
    ensure!(number == "7", "it learned controller {number:?}");

    Ok(())
}

/// The row that forgets every mapping on a control, and the question it asks
/// before it does.
const CONTROL_CLEAR: &str = "[data-test='control-midi-clear']";
const CONTROL_CLEAR_CONFIRM: &str = "[data-test='control-midi-clear-confirm']";

/// **A control's mappings are cleared from the control's own menu**, and the
/// press asks first.
///
/// The clear existed only in the mappings window, which had to be found before
/// a mapping could be undone -- and it clears one mapping at a time, where this
/// takes every mapping on the control at one press. That is the reason it asks:
/// a control can answer to more than one knob.
///
/// **The rows are counted before and after rather than just at the end.** A
/// clear that never ran and a clear that ran against nothing both leave an empty
/// table, and only the count before tells them apart.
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

    // **Looked up again each time rather than held.** Opening a window and
    // closing a menu both redraw the mixer under them, and an element handle
    // taken before that is stale by the time it is pressed -- which is what this
    // test failed on first, with `Element is stale` and nothing about which
    // press.
    let aim = async || {
        let mutes = driver.find_all(By::Css(PORT_MUTE)).await?;

        mutes
            .get(before_strips)
            .context("the strip this test made had no mute")?
            .context_click()
            .await?;

        driver.wait_count(MENU, 1).await
    };

    // Learned first, because there is nothing to clear otherwise -- and the row
    // is not offered at all until something is mapped.
    aim().await?;
    driver.wait_count(CONTROL_CLEAR, 0).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    session.send_midi(Session::KEYS, &[0xb0, 7, 64]).await?;
    driver.wait_count(LEARNING, 0).await?;

    // **The menu is the evidence, not the mappings window.** Opening that window
    // puts it over the mixer and the strips go with it, so a test that opened it
    // here could not find its own mute again afterwards -- which is how this
    // failed on its second run. The row is offered only where something is
    // mapped, so its presence says the learn landed.
    driver.close_menu().await?;
    aim().await?;
    driver.wait_count(CONTROL_CLEAR, 1).await?;

    // Which asks rather than answering: the press arms the question.
    driver.find_one_by(CONTROL_CLEAR).await?.click().await?;
    driver.wait_count(CONTROL_CLEAR_CONFIRM, 1).await?;
    driver
        .find_one_by(CONTROL_CLEAR_CONFIRM)
        .await?
        .click()
        .await?;

    // **The control stops offering the row**, which is the same test that said
    // the mapping was there -- so the two readings are the same question asked
    // twice, once with an answer and once without.
    driver.close_menu().await?;
    aim().await?;
    driver.wait_count(CONTROL_CLEAR, 0).await?;

    // And it is gone from the window that lists them, which is the half the menu
    // cannot show: the table says it holds nothing rather than merely drawing no
    // rows. Left until last because this window covers the mixer.
    driver.close_menu().await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_ROW, 0).await?;
    driver.wait_count(MIDI_EMPTY, 1).await?;

    Ok(())
}

/// The trim knob on a strip's own menu, which is the rotary this suite can
/// reach, and the round strip its range is drawn as.
const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const MENU_TRIM: &str = "menu .rotary";
const RANGE_ROUND: &str = "[data-test='range-strip'].round";
/// The dial the ring goes around, which is what says whether it is the right
/// size rather than merely the right shape.
const MENU_TRIM_DIAL: &str = "menu .rotary .rotary-dial";

/// **A knob's range can be edited**, which is what the bug was: the strip was a
/// three-pixel bar drawn *under* a round knob, so anywhere a hand actually went
/// was the knob, and asking to edit the range just turned it.
///
/// Two things fix it and both are asserted. The strip is drawn round, around the
/// dial, so it is a target the size of the control. And editing is a mode: while
/// it is on the knob does not turn, which is what lets the range have the whole
/// gesture instead of sharing it.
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

    // The trim knob lives on the strip's menu, which is where this suite can
    // reach a rotary at all.
    let open_menu = async || {
        let menus = driver.find_all(By::Css(STRIP_MENU)).await?;

        menus
            .get(before_strips)
            .context("the strip this test made had no menu")?
            .click()
            .await?;

        driver.wait_count(MENU_TRIM, 1).await
    };

    open_menu().await?;

    // Learn a mapping onto it, since a range only exists where something is
    // mapped.
    driver.find_one_by(MENU_TRIM).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    session.send_midi(Session::KEYS, &[0xb0, 11, 64]).await?;
    driver.wait_count(LEARNING, 0).await?;

    // Nothing drawn until it is asked for, on a knob as on a fader.
    driver.wait_count(RANGE_ROUND, 0).await?;

    driver.find_one_by(MENU_TRIM).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_RANGE).await?.click().await?;

    // **Round, and armed.** A bar under the knob is what could not be hit.
    driver.wait_count(RANGE_ROUND, 1).await?;
    driver.wait_count(RANGE_EDITING, 1).await?;

    // **And round means round.** Twice now the ring has come out an ellipse --
    // once drawn against the whole rotary, which is a column holding the dial and
    // its label, and once against a box with a height it could not shed. Both
    // passed every gate there is, because nothing gates what a stylesheet means:
    // the class was applied, the element was there, and it was the wrong shape.
    //
    // A box, measured. `border-radius: 50%` is an ellipse on anything that is not
    // square, so the shape is the box and the box is checkable.
    let ring = driver.find_one_by(RANGE_ROUND).await?.rect().await?;

    ensure!(
        ring.width > 1.0 && ring.height > 1.0,
        "the range ring has no box to be round in: {} x {}",
        ring.width,
        ring.height
    );

    // A pixel of slack, since a browser lays out in fractions.
    ensure!(
        (ring.width - ring.height).abs() <= 1.0,
        "the range ring is an ellipse: {} wide by {} tall",
        ring.width,
        ring.height
    );

    // **And it rings the dial rather than merely being round.** Square proves
    // the shape and nothing about the size, which is how a ring sized off the
    // dial's *asked-for* width passed this while being drawn far outside a dial
    // that `max-width: 100%` had clamped. It should be the knob plus the reach
    // either side, so anything near the dial's own size is right and twice it is
    // not.
    let dial = driver.find_one_by(MENU_TRIM_DIAL).await?.rect().await?;

    ensure!(
        ring.width >= dial.width && ring.width <= dial.width + 24.0,
        "the range ring is {} wide around a dial that is {} -- it should ring the \
         knob, not stand off it",
        ring.width,
        dial.width
    );

    // **And the ring does not fade with the knob.**
    //
    // The dial's face fades toward its detent, and the ring is mounted inside the
    // dial -- which is what keeps it square, and is why it cannot simply be moved
    // out. An `opacity` below 1 makes a compositing group, so everything inside
    // fades with it: a knob at rest drew its ring, and the yellow that says a
    // range is being edited, at 45%. Blue there is the desk saying something, and
    // it should not dim because a knob happens to be near its detent.
    //
    // So the fade moved onto `.rotary-dial::before` instead. Asked of the *dial*,
    // because opacity does not inherit -- the ring's own value is 1 either way,
    // and asking it would pass against the bug. Two facts, since the second alone
    // is also green if somebody deletes the fade outright: the face still fades,
    // and the dial as a whole does not.
    let dial = driver.find_one_by(MENU_TRIM_DIAL).await?;

    // Defaults chosen so that a value which will not parse fails its check
    // rather than sailing through it.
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

    // **And the wheel over the dial edits the range rather than escaping.**
    //
    // This is the fault the shape hid. The knob went *inert* while a range was
    // open -- it returned before `Notch::steps`, which is the only thing that
    // calls `preventDefault` -- so a turn over the middle of the knob was handed
    // straight back to the browser. The page scrolled, the knob went out from
    // under the pointer, and what that reads as is the edit ending and some
    // other control moving, because by the second turn the pointer is over one.
    //
    // Asked of the *dial*, which is where a hand goes: the ring is an annulus
    // and the middle of it is the knob. A synthetic event answers this exactly
    // -- `dispatchEvent` is false when something called `preventDefault`.
    // **The knob's own hint, which carries the reading.** `<rotary>` has no
    // `aria-valuenow`, and the bubble that prints the value is hidden until the
    // knob is under the pointer -- so its rendered text is empty and comparing
    // it would be a check that cannot fail. The title is there either way.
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

    // Still editing: the mode is what the turn was for.
    driver.wait_count(RANGE_EDITING, 1).await?;

    // And the knob itself did not move, which is the other half of the report.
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
///
/// It arrives naming nothing and switched off, because a half-built mapping that
/// was live would answer the first message that happened to match its empty
/// trigger. The address field is where it is told what to move, and it offers
/// what the desk actually holds.
#[tracing::instrument(skip_all)]
pub async fn a_mapping_is_built_by_hand_from_the_ghost(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // One strip, so there is a control for the field to find.
    let before_strips = driver.find_all(By::Css(PORT_STRIP)).await?.len();
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;

    // Nothing is mapped, and the ghost stands where the first row would.
    driver.wait_count(MIDI_EMPTY, 1).await?;
    driver.wait_count(MIDI_ADD, 1).await?;

    driver.find_one_by(MIDI_ADD).await?.click().await?;

    // A row exists, and its form is open on it.
    driver.wait_count(MIDI_ROW, 1).await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;

    // **Switched off**, which is the half that keeps a half-built mapping from
    // acting. Read off the switch's own state rather than a class.
    let enabled = driver
        .find_one_by(CONFIG_ENABLED)
        .await?
        .attr("aria-pressed")
        .await?;

    ensure!(
        enabled == "false",
        "a mapping built by hand arrived live: {enabled:?}"
    );

    // **And the address is the completing field rather than the read-only box
    // it used to be**, which is what makes the mapping buildable at all.
    // `data-standing` is the field's own -- and `readonly` cannot be asked,
    // since an absent attribute and a present boolean one both read as empty.
    let standing = driver
        .find_one_by(CONFIG_ADDRESS)
        .await?
        .attr("data-standing")
        .await?;

    ensure!(
        !standing.is_empty(),
        "the address is not the field that can be typed into"
    );

    // **And it is picked a component at a time.** It offered a flat list of whole
    // addresses through a `datalist`, which filters on the machine address rather
    // than the name beside it and groups nothing -- so what a person saw was a
    // column of `in:...` tokens belonging to nothing.
    //
    // An address is a strip and a control. The first press offers the strips by
    // the names somebody knows them by; picking one appends it and the menu moves
    // on to the controls that strip carries.
    driver.find_one_by(ADDRESS_OPEN).await?.click().await?;

    let strips = driver.find_all(By::Css(ADDRESS_OFFER)).await?;
    ensure!(!strips.is_empty(), "the picker offered no strips");

    strips.first().context("no strip offered")?.click().await?;

    // Half an address is not a mistake, which is what `unfinished` says: the
    // strip is chosen and the control is not.
    let half = driver
        .find_one_by(CONFIG_ADDRESS)
        .await?
        .attr("data-standing")
        .await?;

    ensure!(
        half == "unfinished",
        "a strip with no control read as {half}, not as unfinished"
    );

    // The second step, which is now the controls that strip has rather than
    // every control that can be spelled.
    let controls = driver.find_all(By::Css(ADDRESS_OFFER)).await?;
    ensure!(!controls.is_empty(), "the picker offered no controls");

    controls
        .first()
        .context("no control offered")?
        .click()
        .await?;

    // **And what it wrote names something.** `real` is the field's own reading:
    // it parses and the desk has it.
    driver
        .wait_count("[data-test='midi-config-address'][data-standing='real']", 1)
        .await?;

    Ok(())
}

/// The pair of meters a controller carries, and the two colours that tell them
/// apart.
const METERS: &str = "[data-test='controller-meters']";
const METER_IN: &str = "[data-test='controller-meters'] .meter.midi:not(.outgoing)";
const METER_OUT: &str = "[data-test='controller-meters'] .meter.midi.outgoing";

/// **A controller carries two meters wherever it is named**, and they are two
/// colours: what it says and what it is told.
#[tracing::instrument(skip_all)]
pub async fn a_controller_carries_two_meters(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // On the traffic window, where a row is a controller.
    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(SOURCE, 2).await?;
    driver.wait_count(METERS, 2).await?;
    driver.wait_count(METER_IN, 2).await?;
    driver.wait_count(METER_OUT, 2).await?;

    driver.snapshot("controller-meters").await?;

    // And on the controllers page, which is where a controller is made and named.
    driver.open_window("toolbar-controllers").await?;

    let rows = driver.find_all(By::Css(CONTROLLER_ROW)).await?.len();
    ensure!(rows > 0, "no controller was seeded");

    driver.wait_count(METERS, rows).await?;
    driver.wait_count(METER_IN, rows).await?;
    driver.wait_count(METER_OUT, rows).await?;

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
    // **A delta, not a total.** What a fresh desk ships with is not this test's
    // to state, and the one strip that matters here is the one added above.
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // **The strip this test made, not the first one on the desk**, which is the
    // one at the end of the run the desk already had.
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

    // **Unmarked while the controller can still hear it**, which is what makes the
    // count below mean something: a mark that were always there would say
    // nothing at all.
    driver.wait_count(DEAF, 0).await?;

    // **The controller taken away**, which is the strongest of the three reasons
    // and the one this session can drive. The fixture's controller names the two
    // ports `Session::send_midi` speaks on, and those are not ports of the desk
    // -- so it has no connection chips to press, and removing the row is how it
    // stops being able to hear.
    driver.open_window("toolbar-controllers").await?;
    driver.wait_count(CONTROLLERS_WINDOW, 1).await?;

    let rows = driver.find_all(By::Css(CONTROLLER_ROW)).await?.len();
    ensure!(rows > 0, "no controller was seeded to remove");

    driver.press_nth(CONTROLLER_REMOVE, 0).await?;

    // Asked about before it happens: a controller takes its ports with it and
    // orphans every mapping learned against it, which is what the prompt says.
    driver
        .find_one_by(CONTROLLER_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(CONTROLLER_ROW, rows - 1).await?;

    // And the row says so. Back through the toolbar, since the controllers window
    // is docked over it.
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(DEAF, 1).await?;

    driver.snapshot("midi-deaf").await?;

    // Pressing the mark goes to the controller, which is where every reason a row
    // is dead is put right.
    driver.press_nth(DEAF, 0).await?;
    driver.wait_count(CONTROLLERS_WINDOW, 1).await?;

    Ok(())
}

/// **A mapping can be told what to listen for, without the device in your
/// hands.**
#[tracing::instrument(skip_all)]
pub async fn a_mapping_is_told_what_to_listen_for(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;

    // There is one, which is the fixture doing its job: every other test of this
    // window has only ever seen the empty state.
    driver.wait_count(MIDI_EMPTY, 0).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    // The fields are in the mapping's own window, which is what the row's
    // configure press opens.
    driver.press_nth(MIDI_CONFIGURE, 0).await?;
    driver.wait_count(MIDI_CONFIG_WINDOW, 1).await?;
    driver.wait_count(MIDI_CONFIG, 1).await?;

    // Seeded on channel 1, counted from one the way a manual counts it and from
    // zero on the wire.
    let channel = driver.find_one_by(TRIGGER_CHANNEL).await?;
    let before = channel.value().await?;
    ensure!(before == "1", "the seeded mapping read channel {before:?}");

    // Moved to a channel it was not on, which is the assertion: the form commits
    // what was typed rather than redrawing what it already said.
    channel.clear().await?;
    channel.send_keys("10\n").await?;

    driver
        .wait_until("the channel to take", async || {
            let now = driver.find_one_by(TRIGGER_CHANNEL).await?.value().await?;
            Ok(now == "10")
        })
        .await?;

    // And the number beside it is untouched, because a trigger is three fields
    // and setting one must say what the other two still are.
    let number = driver.find_one_by(TRIGGER_NUMBER).await?.value().await?;
    ensure!(number == "7", "the controller number moved to {number:?}");

    Ok(())
}

/// **A row says both what it moves and the address it moves it by.**
///
/// The name says which control on which strip; the address is the token that is
/// compared against a cell, a log line or another mapping when two of them
/// disagree. A row carrying only the name is a list that cannot settle an
/// argument about what a knob is actually bound to, which is the argument this
/// window exists to settle.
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

    // The fixture maps the panic, which is the one control whose address is the
    // same on every desk -- so this can assert the text rather than merely that
    // there is some.
    let address = driver.find_one_by(MIDI_ADDRESS).await?.text().await?;
    ensure!(
        address == "global/midi-panic",
        "the row said its address was {address:?}"
    );

    // And the name beside it is a name rather than the address said twice.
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
///
/// The row stays, dimmed, because it is kept precisely so it can be switched
/// back on: a row that vanished when it was silenced would be indistinguishable
/// from one that had been deleted, which is the thing the prompt beside it
/// exists to make hard.
#[tracing::instrument(skip_all)]
pub async fn a_mapping_is_silenced_without_being_forgotten(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    // On to begin with, which is what makes the count below mean something.
    driver.wait_count(MIDI_ENABLED_ROW, 1).await?;
    driver.wait_count(MIDI_DISABLED_ROW, 0).await?;

    driver.press_nth(MIDI_ENABLE, 0).await?;

    // Still a row, and now a silent one.
    driver.wait_count(MIDI_ROW, 1).await?;
    driver.wait_count(MIDI_DISABLED_ROW, 1).await?;

    // And back, from the same switch: this is a state rather than a way out.
    driver.press_nth(MIDI_ENABLE, 0).await?;
    driver.wait_count(MIDI_ENABLED_ROW, 1).await?;

    Ok(())
}

/// **Forgetting a mapping is asked about, and the question names what it
/// costs.**
///
/// A learned mapping is a manual read and numbers typed, or a knob swept with
/// the window armed; there is nothing to press to get one back. So the trash is
/// armed and answered rather than acted on, which is the rule every irreversible
/// press on this desk follows.
#[tracing::instrument(skip_all)]
pub async fn forgetting_a_mapping_is_asked_about_first(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    // Nothing is up to begin with, and the press alone does not remove the row.
    driver.wait_count(MIDI_CLEAR_CONFIRM, 0).await?;
    driver.press_nth(MIDI_CLEAR, 0).await?;
    driver.wait_count(MIDI_CLEAR_CONFIRM, 1).await?;
    driver.wait_count(MIDI_ROW, 1).await?;

    // Answered, and only then is it gone.
    driver
        .find_one_by(MIDI_CLEAR_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(MIDI_ROW, 0).await?;
    driver.wait_count(MIDI_EMPTY, 1).await?;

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

    // Every transport button says which control it is, which is the whole of
    // what puts one under the menu; the play key is the one asserted on.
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

    // And it is in the window, naming the transport rather than a strip.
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

/// **A control's blue strip is its mapping's range, and it is only there when
/// there is a mapping.**
///
/// The strip is available on every mappable control, which is only affordable
/// because a control nothing is mapped to draws nothing at all. Both halves are
/// asserted, because the cheap half is the one that silently stops being true.
///
/// **Mapped is necessary and no longer sufficient.** The strip is drawn while
/// its range is being *edited* and not otherwise -- a mixer used to wear a blue
/// mark on every mapped control all the time, and the one moment they say
/// anything is the moment somebody is moving them.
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

    // Nothing is mapped, so nothing draws a strip. This is the half that pays
    // for the strip being on every control there is.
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

    // Learned -- and still nothing drawn, because nothing is being edited. The
    // range is read in the mapping window; the strip is for moving it.
    driver.wait_count(RANGE_STRIP, 0).await?;

    // Asked for, it appears on the fader that was mapped.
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
///
/// It is asked for from the control's own menu and given back by looking
/// anywhere else. Three halves are asserted: the offer is not made on a control
/// with nothing mapped to it, the strip is absent until it is taken up, and it
/// goes away again when it is let go of.
///
/// **The strip used to stay**, as a permanent reading on every mapped control,
/// and to be inert rather than absent. That is the behaviour this replaces.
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

    // Nothing is mapped, so there is no range to offer: the row is absent
    // rather than present and inert.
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

    // Mapped now, and still nothing drawn: being mapped is not being edited.
    driver.wait_count(RANGE_STRIP, 0).await?;

    // And the offer is there, because a fader has a travel to narrow.
    driver
        .find_one_by(PORT_FADER)
        .await?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(CONTROL_RANGE, 1).await?;
    driver.find_one_by(CONTROL_RANGE).await?.click().await?;

    // Taken up: exactly one strip on the desk is editing, and it is this one.
    driver.wait_count(RANGE_EDITING, 1).await?;

    driver.snapshot("midi-range-editing").await?;

    // Given back by looking anywhere else, which is what the press that starts
    // whatever comes next already does.
    driver.find_one_by(PORT_STRIP).await?.click().await?;
    driver.wait_count(RANGE_EDITING, 0).await?;

    // And it goes with the mode rather than staying behind as a mark nobody is
    // reading.
    driver.wait_count(RANGE_STRIP, 0).await?;

    Ok(())
}

/// The menu row that hands the strip over, and a strip that has been handed it.
const CONTROL_RANGE: &str = "[data-test='control-midi-range']";
const RANGE_EDITING: &str = "[data-test='range-strip'][data-editing='true']";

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

    // Dark to begin with, which is what makes the wait below mean something.
    driver.wait_count(TOUCHED, 0).await?;

    // And the meter under the row is there, empty, before anything arrives: it
    // is drawn whether or not the row is lit, or the table would change height
    // under a surface being swept.
    driver.wait_count(MIDI_HIT, 1).await?;
    assert_eq!(hit_level(driver).await?, 0);

    // The very control it listens for: controller 7 on channel 1, from the
    // device the fixture mapped.
    session.send_midi(Session::KEYS, &[0xb0, 7, 64]).await?;
    driver.wait_count(TOUCHED, 1).await?;

    // Half travel on the knob is about half a meter, and the point is that it
    // is neither nothing nor pinned at the end: that is the reading the row
    // used to throw away.
    driver
        .wait_until("the meter to read the velocity", async || {
            Ok((20..80).contains(&hit_level(driver).await?))
        })
        .await?;

    // And a different controller on the same device leaves it dark again, which
    // is the half that says the row is reading its *own* trigger rather than
    // lighting for any traffic at all.
    driver
        .wait_until("the light to go out", async || {
            Ok(driver.find_all(By::Css(TOUCHED)).await?.is_empty())
        })
        .await?;

    // All the way back down, which is the half a ballistic fall would have got
    // wrong: this window redraws only while something is lit, so a meter that
    // fell over frames would stop wherever the last redraw left it.
    assert_eq!(hit_level(driver).await?, 0);

    session.send_midi(Session::KEYS, &[0xb0, 9, 64]).await?;

    // Still dark: nothing listens for controller 9.
    driver.wait_count(TOUCHED, 0).await?;
    assert_eq!(hit_level(driver).await?, 0);

    Ok(())
}

const TOUCHED: &str = "[data-test='midi-table'] .entity-row[data-touched='true']";

/// The meter under a mapping's row.
const MIDI_HIT: &str = "[data-test='midi-row'] [data-test='midi-hit'] line-meter";

/// How much of its travel that meter is filling, as the percentage it publishes.
async fn hit_level(driver: &TestDriver) -> Result<i32> {
    let level = driver.find_one_by(MIDI_HIT).await?.attr("data-level").await?;
    Ok(level.parse()?)
}

const TRIGGER_CHANNEL: &str = "[data-test='midi-trigger-channel']";
const TRIGGER_NUMBER: &str = "[data-test='midi-trigger-number']";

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

    // Nothing is armed to begin with, which is what makes the count below mean
    // something.
    driver.wait_count(LEARNING, 0).await?;

    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;

    // Exactly one: the mute, and not the solo beside it or the fader under it.
    driver.wait_count(LEARNING, 1).await?;
    driver
        .wait_count(&format!("{PORT_MUTE}{LEARNING}")[..], 1)
        .await?;

    driver.snapshot("midi-learning").await?;

    // And the menu, reopened on it, offers the way out rather than the way in
    // again — which is the same state read back from the same place.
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
const CONTROL: &str = "[data-test='midi-control']";
const LINE: &str = "[data-test='midi-line']";
const ALL: &str = "[data-test='midi-monitor-all']";
const CLEAR: &str = "[data-test='midi-monitor-clear']";
const RAW: &str = "[data-test='midi-monitor-raw']";

/// What a line and a folded control say they are, which is the reading in a
/// word: a stable one, so this does not turn on what language the page is in.
const LINE_NAMED: &str = "[data-test='midi-line'][data-mcu]";
const SAID: &str = "[data-test='midi-line'] .midi-said";
const CONTROL_NAME: &str = "[data-test='midi-control'] .midi-control-name";
const CONTROL_VALUE: &str = "[data-test='midi-control'] .midi-control-value";

/// **A surface that speaks Mackie Control is read in it**, which is the whole
/// of what saying so on the controller buys: nothing in the bytes says a note is
/// the play key, and until this was decoded the window answered "Ch 1, Note 94"
/// for the one message somebody most often opens it about.
///
/// Both halves, because they are two readings and were two tables: the log says
/// what arrived, and the fold above it says where each control stands now. The
/// fold has no bytes to read at all -- the desk folds by the raw control -- so a
/// window that only decoded the log would name one half of itself in a language
/// the other half does not speak.
#[tracing::instrument(skip_all)]
pub async fn an_mcu_surface_is_read_in_its_own_vocabulary(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;

    driver.wait_count(SOURCE, 1).await?;
    driver.wait_count(LINE, 2).await?;

    // **Both lines were read as a named control**, which is the assertion that
    // cannot be satisfied by a window that draws bytes: the attribute is only
    // written where something decoded.
    driver.wait_count(LINE_NAMED, 2).await?;

    // The play key by name, and the fader at the number it sent. Fourteen bits
    // of it: a reading that took the second data byte would say 54, and one
    // that centred it the way a keyboard's wheel is centred would say -1176.
    driver
        .wait_texts(SAID, ["Play = 127", "Fader 3 = 7016"])
        .await?;

    // And the fold, which is the same two controls in control order: the note
    // is on channel 1 and the bend on channel 3.
    driver.wait_texts(CONTROL_NAME, ["Play", "Fader 3"]).await?;

    driver.wait_texts(CONTROL_VALUE, ["127", "7016"]).await?;

    driver.snapshot("midi-traffic-mcu").await?;

    // **And the wire is still there to be read.** The case this answers is the
    // one where the decoding is what is doubted, so what it has to show is the
    // reading this window would give a controller nobody had said anything
    // about -- the bytes unchanged, and named as MIDI 1.0 names them.
    driver.find_one_by(RAW).await?.click().await?;

    driver
        .wait_texts(SAID, ["Ch 1, Note 94 = 127", "Ch 3, Bend = -1176"])
        .await?;

    driver.wait_count(LINE_NAMED, 0).await?;

    // The fold goes back with it, or the two halves would disagree about one
    // control while somebody is holding them against each other.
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

    // Nothing has been heard, and the window says so by being empty. There was a
    // paragraph here explaining what the window listens to; it stood where the
    // rows go, so it was read once and in the way ever after.
    driver.wait_count(SOURCE, 0).await?;
    driver.wait_count(LINE, 0).await?;

    driver.snapshot("midi-traffic-empty").await?;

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

    // Two controllers sent something, so there are two groups — and never the one
    // group a window that ignored the source would draw.
    driver.wait_count(SOURCE, 2).await?;

    // Every message is in the log, in the order it arrived.
    driver.wait_count(LINE, 6).await?;

    // And the live table is the fold of them: six messages, three controls. In
    // control order — channel, then kind, then number — rather than by recency,
    // which would shuffle rows under the eye of whoever is reading one.
    driver
        .wait_texts(
            "[data-test='midi-control'] .midi-control-name",
            ["Ch 1, Note 60", "Ch 1, CC 7", "Ch 2, Note 36"],
        )
        .await?;

    driver
        .wait_texts(
            "[data-test='midi-control'] .midi-control-value",
            ["0", "100", "127"],
        )
        .await?;

    // A key that is down says so, and one that was let go does not. Both are in
    // the fixture, so this is the difference and not the default.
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

    // Both halves are narrowed, which is the point of narrowing: the whole
    // window becomes about one controller. The pads sent one message of the six,
    // and sources are drawn in name order -- Keys, then Pads.
    driver.press_nth(SOURCE_ONLY, 1).await?;
    driver.wait_count(LINE, 1).await?;
    driver.wait_count(SOURCE, 1).await?;

    // The press is a toggle, and the bar says the same thing a second way: a
    // narrowing whose only way off is the row that set it is one somebody has
    // to go back up for.
    driver.press_nth(SOURCE_ONLY, 0).await?;
    driver.wait_count(LINE, 6).await?;
    driver.wait_count(SOURCE, 2).await?;

    driver.press_nth(SOURCE_ONLY, 0).await?;
    driver.wait_count(LINE, 5).await?;
    driver.wait_count(SOURCE, 1).await?;

    driver.find_one_by(ALL).await?.click().await?;
    driver.wait_count(LINE, 6).await?;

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

    // What the fixture sent, so that emptiness afterwards is a change and not
    // the state it started in.
    driver.wait_count(LINE, 6).await?;
    driver.wait_count(SOURCE, 2).await?;

    driver.find_one_by(CLEAR).await?.click().await?;

    // The window polls, so this is the desk's answer arriving rather than a
    // list emptied locally: a clear that had not reached the desk would be
    // refilled by the very next poll and this would flake rather than fail.
    driver.wait_count(LINE, 0).await?;

    // **And the controllers are still there, where they were.** Where a control
    // is was never something the log was holding, so clearing the log must not
    // take it -- that was one press answering two questions, and somebody who
    // wanted a controller's stale rows gone had to throw away the evidence of how
    // they got there.
    driver.wait_count(SOURCE, 2).await?;

    driver.snapshot("midi-traffic-cleared").await?;

    // The other half, per controller: forgetting where one controller's controls are
    // leaves the other alone.
    driver.press_nth(SOURCE_CLEAR, 0).await?;
    driver.wait_count(SOURCE, 1).await?;

    driver.press_nth(SOURCE_CLEAR, 0).await?;
    driver.wait_count(SOURCE, 0).await?;

    // And the window is empty again, which is a desk that has heard nothing.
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

    // Nothing has arrived, so the log half is empty. That blank used to carry a
    // paragraph explaining itself, and it is the blank this list exists to
    // explain properly -- by naming what the desk can hear on.
    driver.wait_count(SOURCE, 0).await?;

    // And the list half says *why*: this desk has no control port, so there is
    // nothing for a controller to be patched into. A row here would be the window
    // claiming to listen on something.
    driver.wait_count(TRAFFIC_ROW, 0).await?;
    driver.wait_count(TRAFFIC_NONE, 1).await?;

    // No press to make one from here, which is the point: it is made where
    // ports are made.
    driver.wait_count(TRAFFIC_ADD, 0).await?;

    Ok(())
}

const TRAFFIC_ROW: &str = "[data-test='midi-devices-row'] .form-label";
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
#[tracing::instrument(skip_all)]
pub async fn a_bridged_keyboard_is_offered_by_its_own_name(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(PORT_MENU, 0, "rules").await?;
    driver.wait_count(RULES_WINDOW, 1).await?;

    // Nothing is named yet, which is what makes the count below mean something.
    driver.wait_count(RULE_INPUT, 0).await?;

    driver.press_nth(ADD_DEVICE, 0).await?;

    // Every device the machine publishes, by the name it goes by — the two on
    // the bridge and the synth on a node of its own — and the bridge itself is
    // not one of them. What is offered is a *device*, so a node carrying two of
    // them offers two and a node carrying one offers one.
    driver
        .wait_texts(
            OFFERED,
            [Session::THROUGH, Session::KEYBOARD, Session::SYNTH],
        )
        .await?;

    // The keyboard is the second row, and the press on it writes a rule naming
    // that device and not the bridge.
    driver.press_nth(OFFERED, 1).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    // Asked again, because picking closes the menu: what is still on offer is
    // the one that was not pressed, since the rule just written claims the
    // other.
    driver.press_nth(ADD_DEVICE, 0).await?;
    driver
        .wait_texts(OFFERED, [Session::THROUGH, Session::SYNTH])
        .await?;

    driver.snapshot("midi-devices").await?;

    Ok(())
}

/// The network tab, and what is on it before anybody has joined anything.
const SETTINGS_ENTRY: &str = "toolbar-settings";
const NETWORK_TAB: &str = "[data-test='settings-tab-network']";
const UDP: &str = "[data-test='peers-udp']";
const UDP_PORT: &str = "[data-test='peers-udp-port']";
const UDP_HOST: &str = "[data-test='peers-udp-host']";
const UDP_HOST_MENU: &str = "[data-test='peers-udp-host-menu']";
const UDP_HOST_ROW: &str = "[data-test='peers-udp-host-row']";
const UDP_HOST_CUSTOM: &str = "[data-test='peers-udp-host-custom']";
const UDP_UNBOUND: &str = "[data-test='peers-udp-unbound']";
const JITTER_NONE: &str = "[data-test='peers-jitter-0']";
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
    driver.find_one_by(NETWORK_TAB).await?.click().await?;

    // Named once and asked twice, because the whole assertion is that the same
    // three controls read one way before the switch and the other way after.
    let port_off = format!("{UDP_PORT}:disabled");
    let jitter_off = format!("{JITTER_NONE}:disabled");
    let host_off = format!("{UDP_HOST}:disabled");

    // Off is where a machine starts, and the two settings it governs are on the
    // page all the same. Counted as *disabled* rather than merely present: the
    // whole point is that they can be read and not touched.
    driver.wait_count(UDP_PORT, 1).await?;
    driver.wait_count(&port_off, 1).await?;
    driver.wait_count(&jitter_off, 1).await?;
    driver.wait_count(&host_off, 1).await?;

    // And the port says what would be opened while it is still shut, which is
    // the number somebody checks a firewall against before deciding to.
    // What the field *holds*, not what the markup said: a control's value is a
    // DOM property, and the attribute is only ever what it started as.
    let offered = driver.find_one_by(UDP_PORT).await?.value().await?;
    ensure!(
        offered == "8141",
        "the port that would be taken is not shown while UDP is off: {offered}"
    );

    driver.find_one_by(UDP).await?.click().await?;

    // The switch releases all three.
    driver.wait_count(&port_off, 0).await?;
    driver.wait_count(&jitter_off, 0).await?;
    driver.wait_count(&host_off, 0).await?;

    // The address is picked from a menu, and the menu is not up until it is
    // asked for.
    driver.wait_count(UDP_HOST_MENU, 0).await?;
    driver.find_one_by(UDP_HOST).await?.click().await?;
    driver.wait_count(UDP_HOST_MENU, 1).await?;

    // Two named choices at least, before whatever interfaces this machine has:
    // every interface, and this machine only.
    let rows = driver.find_all_texts(UDP_HOST_ROW).await?;
    ensure!(
        rows.len() >= 2,
        "the address menu offered nothing to pick: {rows:?}"
    );

    // Picking closes it and the setting says what was picked. The loopback row,
    // because it is the one choice every machine running this suite certainly
    // has — and it is spelled `localhost`, a name rather than a number, which is
    // the case an implementation that parsed the stored address would refuse.
    let loopback = rows
        .iter()
        .position(|row| row.contains(api::Bind::LOOPBACK))
        .context("the address menu offered no loopback row")?;

    driver.press_nth(UDP_HOST_ROW, loopback).await?;

    driver.wait_count(UDP_HOST_MENU, 0).await?;
    driver.wait_texts(UDP_HOST, [api::Bind::LOOPBACK]).await?;

    driver.snapshot("udp").await?;

    // And putting it back the way it was found leaves the page for the next
    // test: this suite drives one server, so a switch left on is a switch the
    // test after this one starts with.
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
    driver.find_one_by(NETWORK_TAB).await?.click().await?;

    // Nothing to say while UDP is off, which is what makes the count below mean
    // something.
    driver.wait_count(UDP_UNBOUND, 0).await?;

    driver.find_one_by(UDP).await?.click().await?;

    // Pin an address, then go back to every interface on the same port. The socket
    // is replaced by binding the new one before letting the old go, and a wildcard
    // conflicts with a specific on the same port exactly as two specifics would —
    // so this failed closed and stopped datagrams instead of restoring them.
    // Asserted before the failure case below, being the case reached by undoing.
    pick_host(driver, api::Bind::LOOPBACK).await?;
    driver.wait_count(UDP_UNBOUND, 0).await?;

    pick_host(driver, api::Bind::ANY).await?;
    driver.wait_count(UDP_UNBOUND, 0).await?;

    driver.find_one_by(UDP_HOST).await?.click().await?;
    driver.wait_count(UDP_HOST_MENU, 1).await?;

    // Enter commits, which is what `onchange` answers to: a field still being
    // typed into has not been decided.
    driver
        .find_one_by(UDP_HOST_CUSTOM)
        .await?
        .send_keys("192.0.2.1\u{e007}")
        .await?;

    // Said, and not at once: the server reports what is bound on a clock, so
    // this is waiting for livemix to have tried and failed rather than for the
    // page to have redrawn.
    driver.wait_count(UDP_UNBOUND, 1).await?;

    driver.snapshot("udp-unbound").await?;

    // And it goes when the address is one this machine has. The server has to
    // rebind and say so for this to pass, so it asserts the recovery rather than
    // just the complaint.
    pick_host(driver, api::Bind::ANY).await?;
    driver.wait_count(UDP_UNBOUND, 0).await?;

    // Left as it was found, since this suite drives one server.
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
    driver.find_one_by(NETWORK_TAB).await?.click().await?;

    let key = driver.find_one_by(OWN_KEY).await?.text().await?;
    ensure!(!key.is_empty(), "the machine has no key to be joined with");

    // Nothing is joined yet, which is what makes the count below mean
    // something.
    driver.wait_count(PEER, 0).await?;

    // An address alone is not a peer: a knock with no credential is one that
    // will be refused, so the press that would store it is not offered.
    // Enter commits each field, which is what `onchange` answers to: a field
    // still being typed into has not been decided, and a form that stored every
    // keystroke would be one that wrote a peer for every prefix of an address.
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

    // Unnamed, so the row is *headed* by the address rather than drawing it
    // twice: what a name and a reading that were both the address looked like
    // is a row saying one thing in two columns.
    driver.wait_count("[data-test='peer-address']", 0).await?;
    driver
        .wait_texts("[data-test='peer'] .entity-name", ["stage-left:8140"])
        .await?;

    // And it says where it stands from the moment it exists. **Not reachable**
    // rather than nothing: `stage-left` is not a machine, so this is livemix
    // having tried and failed, which is a state and not an absence.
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

    // And it is this machine's own instruction rather than a relationship, so
    // taking it away is a press on this end and nothing else.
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
    driver.find_one_by(NETWORK_TAB).await?.click().await?;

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

    // And the far end going takes the link with it — reported rather than
    // pruned: the row stays, because what is stored is the name and not the
    // connection.
    session.stop_peer().await?;

    wait_peer_state(driver, "down").await?;
    driver.wait_count(PEER, 1).await?;

    // **And it comes back on its own.** The same machine — the same address and
    // the same key — and nothing here is re-configured: the row was never
    // removed, because what is stored is the name and not the connection.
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

    // The bridge publishes several devices, and each of their ports is a line of
    // its own rather than one line saying `Midi-Bridge`.
    let all = driver.find_all(By::Css(SOURCE_ROW)).await?.len();
    ensure!(all > 1, "the machine drew {all} lines on the row axis");

    // **Two toggles and not a three-way choice**, so both are on to begin with
    // and narrowing is switching the *other* one off.
    //
    // **And the counts are the fixture's, not a guess.** `Session::graph` is one
    // bridge whose every port is `8 bit raw midi`, so every line this counts is
    // a MIDI line: switching audio off keeps all of them and switching MIDI off
    // empties the axis outright. It used to assert *fewer* here, which was
    // already wrong of the same fixture and only passed while the count also
    // included rows this no longer counts — see `SOURCE_ROW`, which is scoped to
    // what the machine publishes now that livemix's own ports stand on both
    // axes too.
    //
    // Equal and empty are the stronger pair anyway: they say the filter reads
    // the port rather than passing everything through, where *fewer* only says
    // it read something.
    driver.find_one_by(SIGNALS_AUDIO).await?.click().await?;

    driver
        .wait_until(
            "a MIDI bridge to survive the audio side going",
            async || Ok(driver.find_all(By::Css(SOURCE_ROW)).await?.len() == all),
        )
        .await?;

    // Audio back on and MIDI off, which takes every one of them: the filter
    // reads the port, and the two answer independently.
    driver.find_one_by(SIGNALS_AUDIO).await?.click().await?;
    driver.find_one_by(SIGNALS_MIDI).await?.click().await?;

    driver
        .wait_until("the axis to drop every MIDI line", async || {
            Ok(driver.find_all(By::Css(SOURCE_ROW)).await?.is_empty())
        })
        .await?;

    // **And the run that emptied it is still on the grid.** A filter that can
    // empty a view has to survive emptying it, or the control that undoes the
    // narrowing is the one the narrowing hid.
    driver.wait_count(SIGNALS_MIDI, 1).await?;

    // Put back, so each toggle is a filter and not a one-way door.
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
///
/// Found by the band it stands in rather than by the press: the merged matrix
/// draws the same `routing-open` on every run of both axes, so what tells a
/// device's from a strip's is the run it belongs to.
const NODE_OPEN: &str = "[data-window^='routing:'] \
                         [data-test='routing-actions'][data-axis='from'][data-kind='device'] \
                         [data-test='routing-open']:not([aria-disabled])";

/// The one window a graph port is wired from. It was two — the desk's two sides
/// were two patchbays — and both open the same matrix now; see `TODO.md` item
/// 30.
const MATRIX: &str = "toolbar-routing";

/// One line of the machine's, which is one port out in the graph. **Scoped by
/// axis, which is what used to be said by which window it was in**: the two
/// patchbays are one matrix, so a device feeding this desk is a row and a device
/// this desk feeds is a column, and a selector naming neither would count both.
///
/// And scoped to `device`, so these stay counts of what the *machine* publishes.
/// livemix's own ports stand on both axes too now, and the signal filter narrows
/// the whole of an axis rather than the external half of it — so an unscoped
/// count would move for reasons that have nothing to do with the bridge.
const SOURCE_ROW: &str = "[data-window^='routing:'] \
                          [data-test='routing-line'][data-axis='from'][data-kind='device']";
const DESTINATION_ROW: &str = "[data-window^='routing:'] \
                               [data-test='routing-line'][data-axis='to'][data-kind='device']";

/// The press that makes a MIDI channel rather than an audio one: the other kind
/// is a right-click away, on the same button.
const ADD_OUTPUT: &str = "[data-test='add-output']";
const ADD_MIDI: &str = "[data-test='add-signal-midi']";

/// **A bridge's keyboards fold away, and they come back.**
///
/// A node's MIDI ports were never collapsed — the press was drawn, it was live,
/// it wrote the node into the set of opened things, and the rows stayed out
/// either way: a control that answered nothing. Which way a node *arrives* is
/// the part that was right, and is what this asserts on both sides of the
/// press: opened as it comes, because one bridge publishes every keyboard hung
/// off it, and folded only when somebody says so.
#[tracing::instrument(skip_all)]
pub async fn a_midi_node_folds_away_and_comes_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MATRIX).await?;

    // Opened as it comes: a node with ports to fold is drawn as a row per port.
    let all = driver.find_all(By::Css(SOURCE_ROW)).await?.len();
    ensure!(all > 1, "the machine drew {all} lines on the row axis");

    driver.press_nth(NODE_OPEN, 0).await?;

    driver
        .wait_until("the node to fold into the one row it is", async || {
            Ok(driver.find_all(By::Css(SOURCE_ROW)).await?.len() < all)
        })
        .await?;

    // And the same press is the way back, so it is a fold rather than a
    // one-way door.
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

    // The far machine first, because a mixer with nothing on it offers nothing:
    // an offer is one of the offering desk's own ports, so a desk with no MIDI
    // on it has nothing to say and says nothing.
    let near = driver
        .visit(&format!("http://localhost:{}/", far.port()))
        .await?;

    add_midi_channels(driver).await?;

    // And back to the machine this test is about, which needs ports of its own:
    // the patchbay's columns are this desk's, and a window with no columns draws
    // no rows to put ticks against.
    driver.visit(&near).await?;
    add_midi_channels(driver).await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(NETWORK_TAB).await?.click().await?;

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

    // **One window now, and the two sides are its two axes.** This used to open
    // a patchbay per side, which is what told a source row from a destination
    // one; the claim is the same and it is read off `data-axis` instead. Both
    // are asserted against the one matrix, so a peer drawn on only one axis
    // fails here exactly as it did when that meant an empty window.
    driver.open_window(MATRIX).await?;

    // What the far end sends, which is one of its outputs: drawn on the axis
    // that takes signal in.
    driver.wait_count(SOURCE_ROW, 1).await?;
    let source = one_row(driver, SOURCE_ROW).await?;

    // And what it accepts, which is one of its inputs: drawn on the axis that
    // sends signal out.
    driver.wait_count(DESTINATION_ROW, 1).await?;
    let destination = one_row(driver, DESTINATION_ROW).await?;

    // One box, not two: a peer is one device on the matrix, exactly as an
    // interface is — and it stands on *both* axes, which is what says the two
    // directions of what it offers were read the right way round.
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
const WATCH_ON: &str = "[data-test='watch-midi'].active";
const DETACH: &str = "[data-test='midi-devices-detach']";
const WATCHED_ROW: &str = "[data-test='midi-devices-row'][data-held='watch']";
/// A strip's menu while it is up, so a press that closes one is waited for
/// rather than raced.
const STRIP_MENU_OPEN: &str = ".context-catcher";
/// The traffic window's own close, which has to be used between presses on a
/// strip: the window docks over the mixer.
const TRAFFIC_CLOSE: &str = "//*[@data-window='midi-monitor']//*[@data-test='window-close']";

/// **The traffic window is attached to a MIDI channel from the channel's own
/// menu, and says so.**
///
/// The window could only ever show a control port. The mixer's ears are made to
/// match the ports controllers own, so an ordinary MIDI channel was mixed on the
/// audio thread and its traffic passed nothing that could write it down - the
/// window stayed empty for a strip that was working perfectly. A watch is the
/// other thing that opens an ear.
///
/// What it must *not* offer is a watch on something there is nothing to hear on:
/// an output carries what this desk is sending, and an audio channel carries no
/// messages at all.
#[tracing::instrument(skip_all)]
pub async fn a_midi_channel_is_watched_from_its_own_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // An audio input, which must not be offered a watch, and a MIDI one, which
    // must.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;

    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 2).await?;

    // And a MIDI output, which carries what this desk sends and so has nothing
    // arriving to listen to.
    driver
        .find_one_by(ADD_OUTPUT)
        .await?
        .context_click()
        .await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 3).await?;

    driver.find_one_by(EDIT).await?.click().await?;

    // The audio input's menu offers nothing, which is the half that says the row
    // is drawn from what can be heard rather than on every strip. Escape closes
    // it: a menu lays a catcher over the page, so the press that opened it
    // cannot be the press that closes it.
    driver.press_nth(PORT_MENU, 0).await?;
    driver.wait_count(STRIP_MENU_OPEN, 1).await?;
    driver.wait_count(WATCH_ROW, 0).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(STRIP_MENU_OPEN, 0).await?;

    // Nor does the MIDI output's.
    driver.press_nth(PORT_MENU, 2).await?;
    driver.wait_count(STRIP_MENU_OPEN, 1).await?;
    driver.wait_count(WATCH_ROW, 0).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(STRIP_MENU_OPEN, 0).await?;

    // The MIDI input's does, and pressing it opens the window it attaches.
    driver.press_nth(PORT_MENU, 1).await?;
    driver.wait_count(WATCH_ROW, 1).await?;
    driver.press_nth(WATCH_ROW, 0).await?;

    driver.wait_count(TRAFFIC_WINDOW, 1).await?;

    // **And the window says what it is holding**, in the same list a control
    // port is named in, marked as the kind of hold it is.
    driver.wait_count(WATCHED_ROW, 1).await?;
    driver.wait_count(TRAFFIC_NONE, 0).await?;
    driver.wait_count(DETACH, 1).await?;

    // **The menu row says so too**, lit the way every other sticky state on this
    // desk is. The window is put away first: it docks over the mixer, so the
    // strip it was attached from is behind it.
    driver
        .find_one_by(By::XPath(TRAFFIC_CLOSE))
        .await?
        .click()
        .await?;

    driver.wait_count(TRAFFIC_WINDOW, 0).await?;

    driver.press_nth(PORT_MENU, 1).await?;
    driver.wait_count(WATCH_ON, 1).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(STRIP_MENU_OPEN, 0).await?;

    // **And it is let go of from the row that says it is held.**
    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(WATCHED_ROW, 1).await?;

    driver.press_nth(DETACH, 0).await?;
    driver.wait_count(WATCHED_ROW, 0).await?;
    driver.wait_count(DETACH, 0).await?;
    driver.wait_count(TRAFFIC_NONE, 1).await?;

    // Which the menu agrees with, so the two cannot drift.
    driver
        .find_one_by(By::XPath(TRAFFIC_CLOSE))
        .await?
        .click()
        .await?;

    driver.wait_count(TRAFFIC_WINDOW, 0).await?;

    driver.press_nth(PORT_MENU, 1).await?;
    driver.wait_count(WATCH_ROW, 1).await?;
    driver.wait_count(WATCH_ON, 0).await?;

    // And the same row attaches it again: one press meaning both ways round.
    driver.press_nth(WATCH_ROW, 0).await?;
    driver.wait_count(WATCHED_ROW, 1).await?;

    driver.snapshot("midi-watch-a-channel").await?;

    Ok(())
}
