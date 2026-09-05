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

/// Turn the instrument on and leave the keyboard window up.
async fn open_keyboard(driver: &TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, AUDIO_PAGE).await?;
    driver.wait_count(ENABLED, 1).await?;

    if !driver.find_one_by(ENABLED).await?.pressed().await? {
        driver.press_nth(ENABLED, 0).await?;
    }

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
