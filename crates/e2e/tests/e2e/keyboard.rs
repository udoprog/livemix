//! The virtual instrument's keyboard: the window, and what a held key does.

use e2e::prelude::*;

/// The keyboard's row of the toolbar's windows menu, and the window it opens.
const KEYBOARD_ENTRY: &str = "toolbar-keyboard";
const KEYBOARD_WINDOW: &str = "[data-window='keyboard']";

/// The keys themselves, and the note under the bar where there are none. Which
/// pitch a key is is in its own `data-test`, so a test can name one rather
/// than counting along a row.
const KEYS: &str = "[data-test='keyboard-keys']";
const WHITE_KEYS: &str = ".livemix-keyboard-white";
const BLACK_KEYS: &str = ".livemix-keyboard-black";
const HELD_KEYS: &str = ".livemix-keyboard-key.livemix-held";
const MIDDLE_C: &str = "[data-test='keyboard-key-60']";
const BOTTOM_C: &str = "[data-test='keyboard-key-48']";
const TOP_B: &str = "[data-test='keyboard-key-83']";
const OCTAVE: &str = "[data-test='keyboard-octave']";
const OFF: &str = "[data-test='keyboard-off']";
const RAISE: &str = "[data-test='keyboard-raise']";

/// The channel the keys send on, and the press that shuts the window.
const CHANNEL: &str = "[data-test='keyboard-channel']";

/// The settings row that mints the device, reached the way every other setting
/// is.
const SETTINGS_ENTRY: &str = "toolbar-settings";
const SETTINGS_TAB: &str = "settings-tab";
const AUDIO_PAGE: &str = "audio";
const ENABLED: &str = "[data-test='virtual-instrument-enabled']";

/// Making a MIDI input channel and naming a device on it, which is the whole of
/// what a person does with the instrument once it is offered.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const ADD_MIDI: &str = "[data-test='add-signal-midi']";
const MIDI_STRIPS: &str = "strip[data-target-type='port'][data-signal='midi']";
const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const RULES_WINDOW: &str = "[data-window^='rules:']";
const RULE_INPUT: &str = "[data-test='rule-input']";
const ADD_DEVICE: &str = "[data-test='rule-hardware']";
const OFFERED: &str = "[data-test='rule-hardware-row']";

/// The headings the picker separates its entries under, which stand only where
/// there is something on both sides of the line.
const HEADING: &str = "[data-test='rule-hardware-menu'] menu-label";

/// What one strip says it last heard, which is the pair of readouts a strip
/// carrying notes and no audio draws in place of a level and a peak. It is the
/// desk's own reading rather than the browser's - the audio pass latches the
/// last message into the meter cell it publishes every frame - so it is what a
/// page arriving after a reload is told, and the only place a note off nobody
/// on screen asked for can be seen.
const MIDI_EVENT: &str = "strip[data-target-type='port'] [data-test='midi-event']";
const MIDI_AMOUNT: &str = "strip[data-target-type='port'] [data-test='midi-amount']";

/// One channel strip as the mixer draws it, and the MIDI meter on it. A strip
/// carrying notes and no audio draws that meter in place of a level.
const PORT_STRIP: &str = "strip[data-target-type='port']";
const MIDI_METER: &str = "strip[data-target-type='port'] meters .livemix-meter[data-midi='true']";

const MIDI_ENABLED: &str = "[data-test='config-midi-enabled']";
const INPUT_AUDIO: &str = "[data-test='routing-line'][data-axis='to'][data-kind='port'][data-side='input'][data-signal='audio']";
const INPUT_MIDI: &str = "[data-test='routing-line'][data-axis='to'][data-kind='port'][data-side='input'][data-signal='midi']";
const INSTRUMENT_LINK: &str = "[data-test='routing-link-cell'] .livemix-link-toggle";

async fn channel_menu(driver: &TestDriver, item: &str) -> Result<()> {
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.strip_menu(STRIP_MENU, 0, item).await
}

/// **What the strip says it last heard**, and whether its meter agrees.
///
/// The readouts are the desk's own reading rather than the browser's, so this
/// is also what a page arriving after a reload is told.
///
/// **Silence is a slow thing to wait for and is given its own deadline.** The
/// MIDI meter is a peak meter with a 300ms release, and its travel is a dB
/// scale floored at silence, so it reads zero only once the level has fallen
/// the whole way there: from velocity 100 that is `0.3 * ln((100/128) / 6.31e-8)`,
/// which is 4.9s. Measured at 4.5s to 5.0s, against a default observation cap of
/// 5s -- so every one of these was passing with a couple of percent to spare and
/// would have gone red under any load that slowed it. The two waits for it are
/// most of what these tests cost.
async fn reading(driver: &TestDriver, note: &str, amount: &str, playing: bool) -> Result<()> {
    driver.wait_texts(MIDI_EVENT, [note]).await?;
    driver.wait_texts(MIDI_AMOUNT, [amount]).await?;
    driver
        .wait_until_within(
            SILENCE_WAIT,
            format!(
                "the visible input MIDI meter to be {}",
                if playing { "active" } else { "silent" }
            ),
            async || {
                let meter = driver.find_one_by(MIDI_METER).await?;
                let level = meter.attr("data-level").await?.parse::<u32>()?;
                Ok(meter.visible().await? && if playing { level > 0 } else { level == 0 })
            },
        )
        .await
}

include!("keyboard_timing.rs");

/// **Make the channel both of these tests play through**: an ordinary input
/// with the audio taken off it, MIDI turned on, and the instrument linked to it
/// from Routing.
///
/// The input is made as an audio one and then has its audio taken away rather
/// than being minted as MIDI outright, because what a *regular* input starts as
/// is one of the things being asserted. The link is read back as the stored
/// rule instead of by assuming a hardware graph link exists.
async fn a_regular_input_playing_the_instrument(driver: &TestDriver) -> Result<()> {
    driver.set_window_size(1600, 1000).await?;
    enable_instrument(driver).await?;
    driver.wait_count(PORT_STRIP, 0).await?;
    driver.press_nth(EDIT, 0).await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.press_nth(EDIT, 0).await?;

    channel_menu(driver, "config").await?;
    driver.choose("kind", "none").await?;
    ensure!(
        !driver.find_one_by(MIDI_ENABLED).await?.pressed().await?,
        "a regular input starts with MIDI off"
    );
    driver.press_nth(MIDI_ENABLED, 0).await?;
    driver
        .wait_count(&format!("{MIDI_ENABLED}[aria-pressed='true']"), 1)
        .await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(INPUT_AUDIO, 0).await?;
    driver
        .wait_count(&format!("{INPUT_MIDI}[data-channel='0']"), 1)
        .await?;
    driver.wait_count("[data-test='routing-line'][data-axis='from'][data-kind='device'][data-node='Virtual Instrument'][data-signal='midi']", 1).await?;
    driver.wait_count(INSTRUMENT_LINK, 1).await?;
    driver.press_nth(INSTRUMENT_LINK, 0).await?;

    channel_menu(driver, "rules").await?;
    driver.wait_count(RULE_INPUT, 1).await?;
    Ok(())
}

/// **One note played with the mouse and one typed**, and which readings each
/// should produce.
///
/// The two tests play different pitches so that neither can be read as the
/// other: what a strip says it last heard survives a reload, and a test that
/// reused the pitches would be agreeing with a reading it did not cause.
struct Played {
    mouse: u32,
    mouse_name: &'static str,
    letter: char,
    typed: u32,
    typed_name: &'static str,
}

/// **Play the channel both ways the keyboard offers**, holding a key with the
/// mouse and then typing one, and read each back off the strip.
///
/// The strip is asked for a silent reading first: a note that was never played
/// cannot be what the meter is showing.
async fn plays_both_ways(driver: &TestDriver, played: Played) -> Result<()> {
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.wait_count("[data-test='plugin-slot']", 0).await?;
    driver.open_window(KEYBOARD_ENTRY).await?;
    driver.wait_count(KEYS, 1).await?;
    driver.wait_count(MIDI_METER, 1).await?;
    reading(driver, "-", "-", false).await?;

    let Played {
        mouse,
        mouse_name,
        letter,
        typed,
        typed_name,
    } = played;

    let key = format!("[data-test='keyboard-key-{mouse}']");
    driver.find_one_by(&key).await?.drag_by(0, 0).await?;
    let heard = reading(driver, mouse_name, "100", true).await;
    driver.drop_held().await?;
    heard?;
    driver.wait_count(HELD_KEYS, 0).await?;
    reading(driver, mouse_name, "off", false).await?;

    driver.find_one_by(KEYS).await?.focus().await?;
    driver.hold_key(letter).await?;
    let heard = async {
        driver
            .wait_count(
                &format!("[data-test='keyboard-key-{typed}'].livemix-held"),
                1,
            )
            .await?;
        reading(driver, typed_name, "100", true).await
    }
    .await;
    driver.release_key(letter).await?;
    heard?;
    driver.wait_count(HELD_KEYS, 0).await?;
    reading(driver, typed_name, "off", false).await
}

/// The mix view as a window, and the press that shuts it. What `data-page`
/// stands for is this window being open, so a test about the marker closes
/// exactly this.
const MIX_WINDOW: &str = "[data-window^='mix:']";
const PAGE_MIX: &str = "body[data-page='page-mix']";

/// **The page marker stands for a mix view being open, and goes with the last
/// one.** It is read by every test in the suite as "the surface is up", so it
/// has to mean a view is showing rather than that one showed once: it used to
/// be set on render and never cleared, which left it agreeing with a page whose
/// last mix view had been closed.
///
/// Closing the window is the plain way to ask. Reading a channel's rules shuts
/// the mix view too, which is how the marker's dishonesty was found and why
/// [`the_instruments_channel_outlives_a_restart_and_still_plays`] opens the
/// mixers before it reloads.
#[tracing::instrument(skip_all)]
pub async fn the_page_marker_goes_when_the_last_mix_view_does(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count(MIX_WINDOW, 1).await?;
    driver.wait_count(PAGE_MIX, 1).await?;

    driver.close_window(MIX_WINDOW).await?;

    driver.wait_count(MIX_WINDOW, 0).await?;
    driver
        .wait_until("the page marker to go with the view", async || {
            Ok(driver.find_all(By::Css(PAGE_MIX)).await?.is_empty())
        })
        .await?;

    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.wait_count(MIX_WINDOW, 1).await?;
    driver.wait_page("page-mix").await?;

    Ok(())
}

/// **A key reaches a regular input with no hardware anywhere.** No device,
/// output or synthesizer drives this reading: both gestures travel through the
/// virtual graph source and the production internal mixer, and what comes back
/// is the desk's own meter rather than anything the page arranged.
#[tracing::instrument(skip_all)]
pub async fn virtual_instrument_reaches_a_regular_input_without_hardware(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    a_regular_input_playing_the_instrument(driver).await?;

    plays_both_ways(
        driver,
        Played {
            mouse: 60,
            mouse_name: "C4",
            letter: 'a',
            typed: 48,
            typed_name: "C3",
        },
    )
    .await
}

/// **The channel and its rule outlive a restart, and the keyboard still plays
/// through them.** Neither the device, nor the channel, nor the rule joining
/// them is recreated by the restart: the rule is read back before a note is
/// played, and then the same two gestures are asked for again, which is what
/// says the processing loop came back rather than only the arrangement.
///
/// [`virtual_instrument_reaches_a_regular_input_without_hardware`] is the same
/// arrangement without the restart. The two were one test until they were not:
/// together they ran to 26.2s on a quiet machine against a cap of 30, and were
/// dropped for it about one run in eight.
///
/// **The page goes back to the mixers before it is reloaded**, which is where
/// the one test always was when it restarted, and is a precondition rather than
/// a tidy-up: `page-mix` is published by a mix view rendering and by nothing
/// else, and reading the channel's rules leaves the rules and config windows
/// open with no mix view behind them. The reload below would then restore
/// exactly that and wait out the whole page-load timeout for a marker nothing
/// was going to publish. It reads as a page that failed to mount and is not
/// one.
#[tracing::instrument(skip_all)]
pub async fn the_instruments_channel_outlives_a_restart_and_still_plays(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    a_regular_input_playing_the_instrument(driver).await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;

    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    channel_menu(driver, "rules").await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    plays_both_ways(
        driver,
        Played {
            mouse: 62,
            mouse_name: "D4",
            letter: 's',
            typed: 50,
            typed_name: "D3",
        },
    )
    .await
}

#[tracing::instrument(skip_all)]
pub async fn an_existing_audio_channel_can_take_the_virtual_instrument(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    enable_instrument(driver).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(STRIP_MENU, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    channel_menu(driver, "config").await?;
    driver.choose("kind", "stereo").await?;
    driver.wait_count(MIDI_ENABLED, 1).await?;
    ensure!(!driver.find_one_by(MIDI_ENABLED).await?.pressed().await?);
    driver.press_nth(MIDI_ENABLED, 0).await?;
    driver
        .wait_count(&format!("{MIDI_ENABLED}[aria-pressed='true']"), 1)
        .await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(INPUT_AUDIO, 1).await?;
    driver.wait_count(INPUT_MIDI, 1).await?;
    driver
        .wait_count(&format!("{INPUT_MIDI}[data-channel='2']"), 1)
        .await?;
    driver.wait_count(INSTRUMENT_LINK, 1).await?;
    driver.press_nth(INSTRUMENT_LINK, 0).await?;

    channel_menu(driver, "rules").await?;
    driver.wait_count(RULE_INPUT, 1).await?;
    driver.wait_count(ADD_DEVICE, 1).await?;
    channel_menu(driver, "config").await?;
    driver.choose("kind", "none").await?;
    driver
        .wait_count(&format!("{MIDI_ENABLED}[aria-pressed='true']"), 1)
        .await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(INPUT_AUDIO, 0).await?;
    driver
        .wait_count(&format!("{INPUT_MIDI}[data-channel='0']"), 1)
        .await?;
    driver.wait_count(INSTRUMENT_LINK, 1).await?;

    driver.reload().await?;
    driver.wait_count(INPUT_AUDIO, 0).await?;
    driver
        .wait_count(&format!("{INPUT_MIDI}[data-channel='0']"), 1)
        .await?;
    channel_menu(driver, "rules").await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    channel_menu(driver, "config").await?;
    driver.choose("kind", "mono").await?;
    driver.press_nth(MIDI_ENABLED, 0).await?;
    driver
        .wait_count(&format!("{MIDI_ENABLED}[aria-pressed='false']"), 1)
        .await?;
    driver.open_window("toolbar-routing").await?;
    driver.wait_count(INPUT_AUDIO, 1).await?;
    driver.wait_count(INPUT_MIDI, 0).await?;
    driver.wait_count(INSTRUMENT_LINK, 0).await?;

    channel_menu(driver, "config").await?;
    driver.press_nth(MIDI_ENABLED, 0).await?;
    driver.open_window("toolbar-routing").await?;
    driver
        .wait_count(&format!("{INPUT_MIDI}[data-channel='1']"), 1)
        .await?;
    driver.wait_count(INPUT_AUDIO, 1).await?;
    driver.wait_count(INSTRUMENT_LINK, 1).await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn a_channel_can_gain_audio_channels_before_a_synthesizer_is_added(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.press_nth(ADD_MIDI, 0).await?;
    driver.wait_count(MIDI_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(STRIP_MENU, 0, "config").await?;
    driver
        .wait_count(&format!("{MIDI_ENABLED}[aria-pressed='true']"), 1)
        .await?;
    driver.choose("kind", "stereo").await?;
    driver
        .wait_count(&format!("{MIDI_ENABLED}[aria-pressed='true']"), 1)
        .await?;

    const FX: &str =
        "strip[data-target-type='port'] [data-test='plugins']:not(.livemix-unavailable)";
    driver.wait_count(FX, 1).await?;
    driver.press_nth(FX, 0).await?;
    driver
        .wait_count(
            ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']",
            2,
        )
        .await?;
    driver
        .press_nth(
            ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']",
            0,
        )
        .await?;
    driver
        .press_nth("[data-test='plugin-pick'][data-kind='builtin:synth']", 0)
        .await?;
    driver
        .wait_count("[data-test='plugin-slot'][data-kind='builtin:synth']", 1)
        .await?;

    Ok(())
}

/// Turn the instrument on, from the settings page that owns the switch.
pub(crate) async fn enable_instrument(driver: &TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, AUDIO_PAGE).await?;
    driver.wait_count(ENABLED, 1).await?;

    if !driver.find_one_by(ENABLED).await?.checked().await? {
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

/// **The channel is chosen here, it lets go of what is held on the way, and it
/// is still there the next time the window opens.**
///
/// Three claims and one test, because they are one behaviour. A release names a
/// pitch and a velocity of zero and goes out on whatever channel the keyboard
/// is set to, so a key left down across a change would be released somewhere it
/// was never struck and sound until the desk went away - the window lets go of
/// everything first, and the key coming up is that happening. And the channel is
/// what the instrument sends as rather than how this window is being played, so
/// unlike the octave and the velocity beside it, it does not start again.
#[tracing::instrument(skip_all)]
pub async fn the_channel_drops_what_is_held_and_is_still_there_next_time(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_keyboard(driver).await?;

    driver.wait_texts(CHANNEL, ["1"]).await?;

    driver.find_one_by(MIDDLE_C).await?.drag_by(0, 0).await?;
    driver.wait_count(HELD_KEYS, 1).await?;

    driver.choose("keyboard-channel", "10").await?;

    driver.wait_texts(CHANNEL, ["10"]).await?;
    driver.wait_count(HELD_KEYS, 0).await?;

    driver.drop_held().await?;

    driver.close_window(KEYBOARD_WINDOW).await?;
    driver.wait_count(KEYBOARD_WINDOW, 0).await?;

    driver.open_window(KEYBOARD_ENTRY).await?;
    driver.wait_count(KEYBOARD_WINDOW, 1).await?;
    driver.wait_count(KEYS, 1).await?;

    driver.wait_texts(CHANNEL, ["10"]).await?;

    // The two beside it are how the window is being played, and a fresh window
    // is being played from the top.
    driver.wait_texts(OCTAVE, ["C3"]).await?;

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

/// **The instrument is named on a channel, exactly as hardware is.** The whole
/// of what replaced a minted port: enabling offers a device and nothing else,
/// the person makes the input channel themselves, and the picker that names a
/// keyboard on it names this one the same way. A device the picker did not offer
/// would be one nothing could ever be routed from - and it is the press here,
/// not the switch, that makes a sound possible.
///
/// The reload is the other half. A rule that is offered has to be one the server
/// takes and gives back, since an offer nothing stores would be a worse answer
/// than no offer at all.
#[tracing::instrument(skip_all)]
pub async fn the_instrument_is_named_on_a_channel_like_hardware(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    enable_instrument(driver).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(MIDI_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(STRIP_MENU, 0, "rules").await?;
    driver.wait_count(RULES_WINDOW, 1).await?;
    driver.wait_count(RULE_INPUT, 0).await?;

    driver.press_nth(ADD_DEVICE, 0).await?;
    driver.wait_texts(OFFERED, ["Virtual Instrument"]).await?;

    driver.snapshot("virtual-instrument-offered").await?;

    let offered = driver.find_one_by(OFFERED).await?;
    let group = driver
        .find_one_by("[data-test='rule-hardware-menu'] menu-group")
        .await?;
    let columns = offered.css("grid-template-columns").await?;

    ensure!(
        offered.css("display").await? == "grid" && columns.starts_with("subgrid"),
        "an offer stands on {columns:?} rather than the columns of its group"
    );

    driver
        .wait_count(&format!("{OFFERED} > .livemix-menu-lead"), 1)
        .await?;

    let (row, all) = (offered.rect().await?, group.rect().await?);

    ensure!(
        (row.width - all.width).abs() < 1.0,
        "an offer is {} wide in a group {} wide, so it spans fewer columns",
        row.width,
        all.width
    );

    driver.press_nth(OFFERED, 0).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    // The rules window is a tab and comes back as the open one, so there is no
    // mixer to wait for on the way in.
    driver.reload().await?;
    driver.wait_count(RULES_WINDOW, 1).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    Ok(())
}

/// **The picker separates rather than filters**, which is the difference between
/// choosing a device and narrowing a list: there is no switch on this menu, and
/// what livemix supplies stands under its own heading above the hardware. With
/// nothing but hardware to offer there is no line to draw and no heading is
/// written, which `the_instrument_is_named_on_a_channel_like_hardware` covers
/// from the other side.
#[tracing::instrument(skip_all)]
pub async fn the_picker_separates_what_livemix_supplies_from_the_hardware(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    enable_instrument(driver).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(MIDI_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(STRIP_MENU, 0, "rules").await?;
    driver.wait_count(RULES_WINDOW, 1).await?;

    driver.press_nth(ADD_DEVICE, 0).await?;
    driver.wait_count(HEADING, 2).await?;

    let headings = driver.find_all_texts(HEADING).await?;

    ensure!(
        headings == ["Provided by livemix", "Hardware"],
        "the picker read {headings:?}"
    );

    let offered = driver.find_all_texts(OFFERED).await?;

    ensure!(
        offered
            .first()
            .is_some_and(|first| first == "Virtual Instrument"),
        "what livemix supplies is not what the picker leads with: {offered:?}"
    );

    ensure!(
        offered.len() > 1,
        "the picker offered only {offered:?}, so there was no hardware to separate it from"
    );

    driver.snapshot("virtual-instrument-grouped").await?;

    Ok(())
}

/// **Enabling mints no strip.** A device is not a channel, so switching one on
/// puts nothing in any mixer: the eye that used to have to bring the
/// instrument's strip in has nothing to bring, because there is no strip until
/// somebody makes one. A pass that drew one would be back to a destination the
/// person did not ask for.
#[tracing::instrument(skip_all)]
pub async fn enabling_the_instrument_adds_no_strip(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    enable_instrument(driver).await?;

    driver.wait_count(MIDI_STRIPS, 0).await?;

    driver.find_one_by(EDIT).await?.click().await?;

    // Edit mode is where a strip would have to be brought in from, so that it
    // offers none is half of what this states. The unlock has to be waited for:
    // the count below was already true of the locked mixer, so on its own it is
    // answered whether or not the press landed.
    driver.wait_count(ADD_INPUT, 1).await?;

    driver.wait_count(MIDI_STRIPS, 0).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.snapshot("virtual-instrument-mixer").await?;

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

/// **The instrument playing into a channel that carries notes and nothing
/// else**, which is where a key can be read: a strip with no audio draws the
/// pair of readouts saying what it last heard in place of a level and a peak.
///
/// The same arrangement
/// [`virtual_instrument_reaches_a_regular_input_without_hardware`] builds and
/// asserts every step of, reached in fewer gestures: the add button's own menu
/// mints a MIDI input outright, where that test makes an audio one and takes
/// the audio off it so it can assert what a regular input starts as.
async fn instrument_on_a_midi_input(driver: &TestDriver) -> Result<()> {
    enable_instrument(driver).await?;

    driver.press_nth(EDIT, 0).await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.press_nth(ADD_MIDI, 0).await?;
    driver.wait_count(MIDI_STRIPS, 1).await?;
    driver.press_nth(EDIT, 0).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(INSTRUMENT_LINK, 1).await?;
    driver.press_nth(INSTRUMENT_LINK, 0).await?;

    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.wait_count(MIDI_STRIPS, 1).await
}

/// **A browser that goes holding a key leaves nothing sounding.**
///
/// The release is the one message a browser cannot send for itself: a page
/// closed, reloaded or dropped by the network sends nothing at all, and the
/// desk-side sweeps that answer a device moving out from under a key - switched
/// off, unrouted - are none of them what happened. So the desk writes the
/// note off when the connection goes, and on a desk left alone that is the only
/// thing that ever will.
///
/// **The reload is the gesture.** It is what a lost browser actually looks like
/// from the desk, a socket closing with a key still down, rather than a release
/// asked for by another name - and it is also the only way to ask what the
/// *server* holds, which is the whole of what is being asserted here. The
/// reading is the desk's own: the audio pass latches the last message it saw
/// into the meter cell it publishes every frame, so the page that arrives after
/// the reload is told what the desk heard while no page was there at all.
///
/// The reading is empty before the key goes down, which is what makes the off
/// at the end an answer rather than a default.
#[tracing::instrument(skip_all)]
pub async fn a_lost_browser_releases_the_key_it_was_holding(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1600, 1000).await?;
    instrument_on_a_midi_input(driver).await?;

    driver.wait_texts(MIDI_EVENT, ["-"]).await?;
    driver.wait_texts(MIDI_AMOUNT, ["-"]).await?;

    driver.open_window(KEYBOARD_ENTRY).await?;
    driver.wait_count(KEYS, 1).await?;
    driver.wait_count(MIDDLE_C, 1).await?;

    driver.find_one_by(MIDDLE_C).await?.drag_by(0, 0).await?;
    driver.wait_count(HELD_KEYS, 1).await?;

    driver.wait_texts(MIDI_EVENT, ["C4"]).await?;
    driver.wait_texts(MIDI_AMOUNT, ["100"]).await?;

    // The socket goes with the page, and the key is down when it does. The
    // pointer is still held through all of this: nothing on the new page is
    // holding the key, and nothing on it asks for the release being asserted.
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.wait_count(MIDI_STRIPS, 1).await?;

    driver.wait_texts(MIDI_EVENT, ["C4"]).await?;
    driver.wait_texts(MIDI_AMOUNT, ["off"]).await?;

    driver.drop_held().await?;

    Ok(())
}
