//! The virtual instrument's keyboard: the window, and what a held key does.

use e2e::prelude::*;

/// The keyboard's row of the toolbar's windows menu, and the window it opens.
const KEYBOARD_ENTRY: &str = "toolbar-keyboard";
const KEYBOARD_WINDOW: &str = "[data-window='keyboard']";

/// The keys themselves, and the note under the bar where there are none. Which
/// pitch a key is is in its own `data-test`, so a test can name one rather
/// than counting along a row.
const KEYS: &str = "[data-test='keyboard-keys']";
const WHITE_KEYS: &str = ".keyboard-white";
const BLACK_KEYS: &str = ".keyboard-black";
const HELD_KEYS: &str = ".keyboard-key.held";
const MIDDLE_C: &str = "[data-test='keyboard-key-60']";
const BOTTOM_C: &str = "[data-test='keyboard-key-48']";
const TOP_B: &str = "[data-test='keyboard-key-83']";
const OCTAVE: &str = "[data-test='keyboard-octave']";
const OFF: &str = "[data-test='keyboard-off']";
const RAISE: &str = "[data-test='keyboard-raise']";

/// The settings row that mints the device, reached the way every other setting
/// is.
const SETTINGS_ENTRY: &str = "toolbar-settings";
const SETTINGS_TAB: &str = "settings-tab";
const AUDIO_PAGE: &str = "audio";
const ENABLED: &str = "[data-test='virtual-instrument-enabled']";

/// The routing window, the ghost that mints a destination, and the two kinds of
/// crossing an input port can stand at. Named here rather than shared with
/// `routing.rs` because what is asked of them is the instrument's, not the
/// matrix's.
const ROUTING_ENTRY: &str = "toolbar-routing";
const MATRIX: &str = "[data-test='routing-matrix']";
const ADD_TO: &str = "[data-test='routing-add-to']";
const ADD_MENU_MIDI: &str = "[data-test='routing-add-midi']";
const ADD_MENU_MIDI_BUS: &str = "[data-test='routing-add-midi-bus']";
const DIRECT_CELL: &str = "[data-test='routing-direct-cell'] .link-toggle";
const DIRECT_ON: &str = "[data-test='routing-direct-cell'] .link-toggle.on";
const SEND_CELL: &str = "[data-test='routing-send-cell'] .link-toggle";
const SEND_ON: &str = "[data-test='routing-send-cell'] .link-toggle.on";
const FROM_PORT_HEAD: &str =
    "[data-test='routing-head'][data-axis='from'][data-kind='port'] run-name";

/// Turn the instrument on, from the settings page that owns the switch.
async fn enable_instrument(driver: &TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, AUDIO_PAGE).await?;
    driver.wait_count(ENABLED, 1).await?;

    if !driver.find_one_by(ENABLED).await?.pressed().await? {
        driver.press_nth(ENABLED, 0).await?;
    }

    Ok(())
}

/// Turn the instrument on and leave the keyboard window up.
async fn open_keyboard(driver: &TestDriver) -> Result<()> {
    enable_instrument(driver).await?;

    driver.open_window(KEYBOARD_ENTRY).await?;
    driver.wait_count(KEYBOARD_WINDOW, 1).await?;
    driver.wait_count(KEYS, 1).await?;

    Ok(())
}

/// **The keyboard is two octaves, and the black keys are drawn over the white
/// ones rather than between them.** The count is the claim: fourteen white and
/// ten black is two octaves exactly, and a keyboard that drew its black keys as
/// ordinary children of the row would have twenty-four of one kind and none of
/// the other.
#[tracing::instrument(skip_all)]
pub async fn the_keyboard_is_two_octaves_of_keys(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_keyboard(driver).await?;

    driver.wait_count(WHITE_KEYS, 14).await?;
    driver.wait_count(BLACK_KEYS, 10).await?;

    driver.snapshot("keyboard-two-octaves").await?;

    Ok(())
}

/// **A held note is drawn held, and letting go lets go.** The whole of what
/// this surface promises a hand: the key stays down for as long as the pointer
/// is on it, because that is exactly as long as the note is sounding.
#[tracing::instrument(skip_all)]
pub async fn a_key_reads_held_for_as_long_as_it_is_held(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_keyboard(driver).await?;

    driver.wait_count(MIDDLE_C, 1).await?;
    driver.wait_count(HELD_KEYS, 0).await?;

    driver.find_one_by(MIDDLE_C).await?.drag_by(0, 0).await?;

    driver.wait_count(HELD_KEYS, 1).await?;

    driver.drop_held().await?;

    driver.wait_count(HELD_KEYS, 0).await?;

    Ok(())
}

/// **Moving the octave moves the keys, and drops what was held with them.** A
/// note struck on one octave has no key to be released on the next, so the
/// keyboard lets go of everything before it moves - the alternative is a note
/// left sounding with nothing on screen to lift.
#[tracing::instrument(skip_all)]
pub async fn raising_the_octave_moves_the_keys_and_drops_what_was_held(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_keyboard(driver).await?;

    driver.wait_texts(OCTAVE, ["C3"]).await?;
    driver.wait_count(BOTTOM_C, 1).await?;
    driver.wait_count(TOP_B, 0).await?;

    driver.find_one_by(MIDDLE_C).await?.drag_by(0, 0).await?;
    driver.wait_count(HELD_KEYS, 1).await?;

    driver.press_nth(RAISE, 0).await?;

    driver.wait_texts(OCTAVE, ["C4"]).await?;
    driver.wait_count(HELD_KEYS, 0).await?;
    driver.wait_count(BOTTOM_C, 0).await?;
    driver.wait_count(TOP_B, 1).await?;

    driver.drop_held().await?;

    Ok(())
}

/// **The letters reach the keys, which is the whole of playing it by typing.**
/// Asserted through the octave rather than through a note: `X` moves the
/// keyboard up one and the move is drawn, where a struck note is down and up
/// again inside one `send_keys` and leaves nothing on screen to read. If the
/// window did not hold the keyboard, or the keys were never focused, the press
/// would go to the document and the octave would not move.
#[tracing::instrument(skip_all)]
pub async fn a_typed_letter_reaches_the_keys(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_keyboard(driver).await?;

    driver.wait_texts(OCTAVE, ["C3"]).await?;

    driver.find_one_by(KEYS).await?.send_keys("x").await?;

    driver.wait_texts(OCTAVE, ["C4"]).await?;

    Ok(())
}

/// **The instrument's port is an ordinary MIDI input on the matrix**, and both
/// of the crossings an input port stands at are offered on it: straight into a
/// MIDI output port, and as a send into a MIDI bus. The device is a port, so
/// nothing about the routing model knows it is a fake one - and a matrix that
/// drew the instrument and offered it nothing would be a device the desk could
/// not use.
///
/// The two destinations are made here rather than assumed, because a MIDI output
/// port is the one crossing the signal rule still has an answer for: a direct
/// out joins two wires and there is no bus in between to hold both kinds. The
/// desk's own `main` is already crossed before either is made, which is
/// `routing::the_instrument_crosses_the_audio_main_bus`.
#[tracing::instrument(skip_all)]
pub async fn the_instrument_crosses_a_midi_bus_and_a_midi_output(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    enable_instrument(driver).await?;

    driver.open_window(ROUTING_ENTRY).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver
        .wait_texts(FROM_PORT_HEAD, ["Virtual Instrument"])
        .await?;

    driver.wait_count(DIRECT_CELL, 0).await?;
    driver.wait_count(SEND_CELL, 1).await?;

    driver.find_one_by(ADD_TO).await?.click().await?;
    driver.wait_count(ADD_MENU_MIDI, 1).await?;
    driver.find_one_by(ADD_MENU_MIDI).await?.click().await?;
    driver.wait_count(ADD_MENU_MIDI, 0).await?;

    driver.wait_count(DIRECT_CELL, 1).await?;

    driver.find_one_by(ADD_TO).await?.click().await?;
    driver.wait_count(ADD_MENU_MIDI_BUS, 1).await?;
    driver.find_one_by(ADD_MENU_MIDI_BUS).await?.click().await?;
    driver.wait_count(ADD_MENU_MIDI_BUS, 0).await?;

    driver.wait_count(SEND_CELL, 2).await?;

    driver.press_nth(DIRECT_CELL, 0).await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    driver.press_nth(SEND_CELL, 0).await?;
    driver.wait_count(SEND_ON, 1).await?;

    driver.press_nth(SEND_CELL, 1).await?;
    driver.wait_count(SEND_ON, 2).await?;

    Ok(())
}

/// **With the instrument off there are no keys, and the window says why.** The
/// port is the device, so a keyboard drawn over a desk that has no such port
/// would be a surface whose presses went nowhere.
#[tracing::instrument(skip_all)]
pub async fn the_keyboard_says_so_when_the_instrument_is_off(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window(KEYBOARD_ENTRY).await?;
    driver.wait_count(KEYBOARD_WINDOW, 1).await?;

    driver.wait_count(KEYS, 0).await?;
    driver.wait_count(WHITE_KEYS, 0).await?;
    driver.wait_count(OFF, 1).await?;

    Ok(())
}

/// **The instrument's strip is offered rather than imposed.** Switching the
/// device on is not a request for a strip in every mixer on the desk, so a
/// mixer that has never been told either way leaves it out - and the eye that
/// every other strip is hidden with is the same eye that brings this one in.
/// Once a view has been told, it stays told, which is the whole difference
/// between a default and a rule.
#[tracing::instrument(skip_all)]
pub async fn the_instruments_strip_is_offered_rather_than_shown(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const EDIT: &str = "[data-test='mix-edit']";
    const STRIP: &str = "strip[data-target-type='port'][data-signal='midi']";
    const SHOWN: &str = "strip[data-signal='midi'] [data-test='strip-edit-shown']";

    enable_instrument(driver).await?;

    driver.snapshot("virtual-instrument-mixer").await?;

    driver.wait_count(STRIP, 0).await?;

    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(STRIP, 1).await?;
    driver.find_one_by(SHOWN).await?.click().await?;

    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(STRIP, 1).await?;

    driver.snapshot("virtual-instrument-shown").await?;

    Ok(())
}

/// **The instrument's settings are the ones it has.** A port carrying notes has
/// no samples to trim, no point on it to meter at, no channel to stand on and
/// no width to fold; and one the desk synthesises has no device to publish. So
/// the dialog is a name, a colour and the strip's own shape, and every field
/// that describes a signal or a node that is not there is simply not drawn.
#[tracing::instrument(skip_all)]
pub async fn the_instruments_settings_are_the_ones_it_has(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const EDIT: &str = "[data-test='mix-edit']";
    const MENU: &str = "strip[data-signal='midi'] [data-test='strip-menu']";
    const WINDOW: &str = "[data-window='config']";

    enable_instrument(driver).await?;

    driver.find_one_by(EDIT).await?.click().await?;

    driver.context_press_nth(MENU, 0).await?;
    driver.press_nth("menu [data-test='config']", 0).await?;

    driver.wait_count(WINDOW, 1).await?;

    driver.snapshot("virtual-instrument-config").await?;

    for present in [
        "setting-config-name",
        "setting-config-colour",
        "setting-config-width",
    ] {
        driver
            .wait_count(&format!("{WINDOW} [data-test='{present}']"), 1)
            .await?;
    }

    for absent in [
        "setting-config-trim",
        "setting-config-meter",
        "setting-config-channel",
        "setting-config-desktop",
        "setting-config-solo-safe",
        "setting-config-device",
        "setting-config-layout",
    ] {
        driver
            .wait_count(&format!("{WINDOW} [data-test='{absent}']"), 0)
            .await?;
    }

    Ok(())
}
