//! A bus is edited from its own strip on the mix surface. There is no buses
//! page any more, so both of these go through the strip's config dialog.

use e2e::prelude::*;

/// The name label on the one bus strip.
const BUS_NAMES: &str = "strip[data-target-type='bus'] channel span";

/// The one bus strip. What it *is* — its name, its colours, whether the desktop
/// is offered it — is behind its own menu, which is where everything about a
/// strip that is set once and left now lives.
const BUS_MENU: &str = "strip[data-target-type='bus'] [data-test='strip-menu']";

/// The name field in the config window. A window rather than a modal now, so it
/// is named rather than reached through the overlay that used to cover the page.
const CONFIG_NAME: &str = "[data-test='config-name']";

/// The switch that offers a strip to the desktop as a volume control, and what
/// says it is on. `aria-pressed` rather than a class, because that is what the
/// switch itself is read by.
const CONFIG_DESKTOP: &str = "[data-test='config-desktop']";
const CONFIG_DESKTOP_ON: &str = "[data-test='config-desktop'][aria-pressed='true']";

/// The switch that stands a port in the graph as a node of its own, read the
/// same way.
const CONFIG_DEVICE: &str = "[data-test='config-device']";
const CONFIG_DEVICE_ON: &str = "[data-test='config-device'][aria-pressed='true']";

/// The edit lock, and the button that makes an input port, both on the mixer.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";

/// A port strip, read the same way.
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";

/// The press that arms a removal, what says it is armed, and the confirmation it
/// puts up. The press carries the arming on `aria-pressed`, so that is what says
/// it, the way the switches above are read.
const CONFIG_REMOVE: &str = "[data-test='config-remove']";
const CONFIG_REMOVE_ARMED: &str = "[data-test='config-remove'][aria-pressed='true']";
const CONFIG_REMOVE_CONFIRM: &str = "[data-test='config-remove-confirm']";

/// Making a bus, and the signal offered on a right-click over the press.
const ADD_BUS: &str = "[data-test='add-bus']";
const ADD_MIDI: &str = "[data-test='add-signal-midi']";

/// Every bus strip, and the one made to carry notes.
const BUS_STRIPS: &str = "strip[data-target-type='bus']";
const MIDI_BUS: &str = "strip[data-target-type='bus'][data-signal='midi']";

/// The tap point and the solo lock in the config window. The tap is the same
/// setting the strip's own menu carries, so it is read the same way there.
const CONFIG_METER: &str = "[data-test='config-meter']";
const CONFIG_SOLO_SAFE: &str = "[data-test='config-solo-safe']";

/// **A bus of notes keeps every control it cannot use, and greys them.**
///
/// A bus is the one end of the matrix that is not a wire: it takes whichever
/// half a source gives it, so a microphone routed into a bus made for notes
/// makes the fader, the chain and the tap point mean something. Taking them
/// away would leave nowhere to set them from and no way to see that the bus
/// had begun to carry samples.
///
/// The tap point is where the user asked the question, and this is the answer:
/// the picker is offered and greyed rather than absent. The meters go the
/// other way - a band for a signal that is not there says something false.
///
/// **The strip's menu and its config window are two doors to the same tap**, so
/// they are greyed on the same reading. The solo lock and the desktop switch
/// stay live in there: a solo answers the event pass as well as the audio one,
/// and what the desktop is offered is a preference set while the bus is quiet
/// and honoured when a route arrives.
#[tracing::instrument(skip_all)]
pub async fn a_bus_of_notes_keeps_the_controls_it_cannot_use(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_BUS).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(BUS_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(MIDI_BUS, 1).await?;
    driver.snapshot("midi-bus-strip").await?;

    for greyed in [
        "[data-control$='/analyze'].unavailable",
        "[data-test='plugins'].unavailable",
        "[data-control$='/gain'][aria-disabled='true']",
    ] {
        driver
            .wait_count(&format!("{MIDI_BUS} {greyed}"), 1)
            .await?;
    }

    driver
        .wait_count(&format!("{MIDI_BUS} .meter.midi"), 1)
        .await?;

    driver
        .wait_count(&format!("{MIDI_BUS} .meter:not(.midi)"), 0)
        .await?;

    let mutes = driver
        .find_all(By::Css(&format!("{BUS_STRIPS} [data-control$='/mute']")))
        .await?;

    let audio = mutes[0].rect().await?;
    let notes = mutes[1].rect().await?;

    assert!(
        (audio.y - notes.y).abs() < 1.0,
        "the mute stands at {} on a bus of samples and {} on one of notes",
        audio.y,
        notes.y
    );

    driver
        .context_press_nth(&format!("{MIDI_BUS} [data-test='strip-menu']"), 0)
        .await?;

    driver
        .wait_count("[data-test='meter-tap']:disabled", 1)
        .await?;

    // The menu is already standing from the tap above, and a second
    // right-click on the same press would shut it rather than open it.
    driver.press_nth("[data-test='config']", 0).await?;

    driver
        .wait_count(&format!("{CONFIG_METER}:disabled"), 1)
        .await?;

    for live in [CONFIG_SOLO_SAFE, CONFIG_DESKTOP] {
        driver.wait_count(live, 1).await?;
        driver
            .wait_count(&format!("{live}[aria-disabled='true']"), 0)
            .await?;
    }

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn rename_bus(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_texts(BUS_NAMES, ["main"]).await?;

    driver.strip_menu(BUS_MENU, 0, "config").await?;

    let input_name = driver.find_one_by(CONFIG_NAME).await?;
    input_name.clear().await?;
    input_name.send_keys("not main\u{e007}").await?;

    driver.wait_texts(BUS_NAMES, ["not main"]).await?;
    Ok(())
}

/// **Whether the desktop offers a strip as a volume control is a keyed setting**
/// on the strip, edited where everything else about what a strip *is* is edited.
#[tracing::instrument(skip_all)]
pub async fn a_strip_is_offered_to_the_desktop_and_taken_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.strip_menu(BUS_MENU, 0, "config").await?;

    driver.wait_count(CONFIG_DESKTOP_ON, 1).await?;

    driver.press_nth(CONFIG_DESKTOP, 0).await?;
    driver.wait_count(CONFIG_DESKTOP_ON, 0).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.strip_menu(BUS_MENU, 0, "config").await?;

    driver.wait_count(CONFIG_DESKTOP, 1).await?;
    driver.wait_count(CONFIG_DESKTOP_ON, 0).await?;

    Ok(())
}

/// **Standing a port in the graph as a node of its own is a port's question and
/// nobody else's**, and it survives a restart on the same terms `desktop` does.
#[tracing::instrument(skip_all)]
pub async fn only_a_port_can_stand_as_its_own_device(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.strip_menu(BUS_MENU, 0, "config").await?;
    driver.wait_count(CONFIG_DESKTOP, 1).await?;
    driver.wait_count(CONFIG_DEVICE, 0).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;

    driver.wait_count(CONFIG_DESKTOP, 1).await?;
    driver.wait_count(CONFIG_DEVICE, 1).await?;
    driver.wait_count(CONFIG_DEVICE_ON, 0).await?;

    driver.press_nth(CONFIG_DEVICE, 0).await?;
    driver.wait_count(CONFIG_DEVICE_ON, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.strip_menu(PORT_MENU, 0, "config").await?;

    driver.wait_count(CONFIG_DEVICE_ON, 1).await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn delete_bus(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_texts(BUS_NAMES, ["main"]).await?;

    driver.strip_menu(BUS_MENU, 0, "config").await?;

    let remove = driver.find_one_by(CONFIG_REMOVE).await?;
    driver.wait_count(CONFIG_REMOVE_ARMED, 0).await?;

    remove.click().await?;
    driver.wait_count(CONFIG_REMOVE_ARMED, 1).await?;

    driver
        .find_one_by(CONFIG_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_texts(BUS_NAMES, []).await?;
    Ok(())
}
