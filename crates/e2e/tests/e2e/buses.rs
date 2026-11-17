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

/// The window's File menu, the press inside it that arms a removal, and the
/// confirmation that press puts up. Arming is read from the prompt appearing
/// rather than from the press: the press goes away with the menu it was made
/// in, and the prompt is what stands in its place.
const CONFIG_FILE: &str = "[data-test='config-file']";
const CONFIG_REMOVE: &str = "[data-test='config-remove']";
const CONFIG_REMOVE_CONFIRM: &str = "[data-test='config-remove-confirm']";

/// Making a bus, and the signal offered on a right-click over the press.
const ADD_BUS: &str = "[data-test='add-bus']";
const ADD_MIDI: &str = "[data-test='add-signal-midi']";

/// Every bus strip, and the one made to carry notes.
const BUS_STRIPS: &str = "strip[data-target-type='bus']";
const MIDI_BUS: &str = "strip[data-target-type='bus'][data-signal='midi']";

/// The tap point in the config window. The tap is the same
/// setting the strip's own menu carries, so it is read the same way there.
const CONFIG_METER: &str = "[data-test='config-meter']";

/// **A bus of notes is a bus with a layout of its own and a MIDI flag of its
/// own, and it keeps every control live.**
///
/// A bus answers the two questions a port answers, and a strip greys only where
/// the channel is set up to carry nothing at all. A bus of notes carries
/// something, so the fader, the chain and the tap point are all live with
/// nothing routed into it - which is the point, because setting a bus up is
/// what you do before the route exists. The bands go the other way: an audio
/// band for a bus with no audio layout would say something false, and the MIDI
/// band is drawn because the flag is on and not because anything is playing.
///
/// **The strip's menu and its config window are two doors to the same tap**, so
/// they answer alike; and the two settings the bus now has are both offered in
/// there, `none` among the layouts included.
///
/// Then the bus is told to carry nothing, and it greys - allowed rather than
/// refused, so there is somewhere to switch one of the two back on from.
#[tracing::instrument(skip_all)]
pub async fn a_bus_of_notes_is_configurable_and_greys_only_carrying_nothing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MIDI_ENABLED: &str = "[data-test='config-midi-enabled']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_BUS).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(BUS_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(MIDI_BUS, 1).await?;
    driver.snapshot("midi-bus-strip").await?;

    for live in [
        "[data-control$='/analyze']:not(.livemix-unavailable)",
        "[data-control$='/gain']:not([aria-disabled='true'])",
        "[data-test='plugins']:not(.livemix-unavailable)",
    ] {
        driver.wait_count(&format!("{MIDI_BUS} {live}"), 1).await?;
    }

    driver
        .wait_count(&format!("{MIDI_BUS} .livemix-meter.livemix-midi"), 1)
        .await?;

    driver
        .wait_count(&format!("{MIDI_BUS} .livemix-meter:not(.livemix-midi)"), 0)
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
        .wait_count("[data-test='meter-tap']:disabled", 0)
        .await?;

    // The menu is already standing from the tap above, and a second
    // right-click on the same press would shut it rather than open it.
    driver.press_nth("[data-test='config']", 0).await?;

    driver
        .wait_count(&format!("{CONFIG_METER}:disabled"), 0)
        .await?;

    driver
        .wait_count("[data-test='config-solo-safe']", 0)
        .await?;
    for live in [CONFIG_DESKTOP] {
        driver.wait_count(live, 1).await?;
        driver
            .wait_count(&format!("{live}[aria-disabled='true']"), 0)
            .await?;
    }

    // A bus is offered the same two settings a port is, `none` among the
    // layouts: this is a bus of notes because it was given no audio layout and
    // MIDI support, not because it was made as one thing rather than another.
    driver.wait_count(MIDI_ENABLED, 1).await?;
    driver
        .wait_count(&format!("{MIDI_ENABLED}[aria-pressed='true']"), 1)
        .await?;

    driver.open_choices("kind").await?;
    driver
        .wait_count("[data-test='select-option'][data-choice='none']", 1)
        .await?;
    driver.choose("kind", "none").await?;

    // Take the one thing it carries away, and the greying arrives.
    driver.press_nth(MIDI_ENABLED, 0).await?;
    driver
        .wait_count(&format!("{MIDI_ENABLED}[aria-pressed='false']"), 1)
        .await?;

    driver.wait_count(MIDI_BUS, 0).await?;

    const GREYED: &str = "strip:has([data-control$='/analyze'].livemix-unavailable)";

    driver.wait_count(GREYED, 1).await?;
    driver.snapshot("bus-carrying-nothing").await?;

    driver
        .wait_count(
            &format!("{GREYED} [data-control$='/gain'][aria-disabled='true']"),
            1,
        )
        .await?;

    driver
        .wait_count(&format!("{GREYED} .livemix-meter"), 0)
        .await?;

    driver
        .wait_count(&format!("{CONFIG_METER}:disabled"), 1)
        .await?;

    // What greys is drawn rather than taken away, here as everywhere.
    driver
        .wait_count(&format!("{GREYED} [data-control$='/mute']"), 1)
        .await?;

    driver
        .wait_count(&format!("{GREYED} [data-control$='/solo']"), 1)
        .await?;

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
    driver.wait_count(CONFIG_DEVICE_ON, 1).await?;

    driver.press_nth(CONFIG_DEVICE, 0).await?;
    driver.wait_count(CONFIG_DEVICE_ON, 0).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.strip_menu(PORT_MENU, 0, "config").await?;

    driver.wait_count(CONFIG_DEVICE, 1).await?;
    driver.wait_count(CONFIG_DEVICE_ON, 0).await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn delete_bus(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_texts(BUS_NAMES, ["main"]).await?;

    driver.strip_menu(BUS_MENU, 0, "config").await?;

    driver.wait_count(CONFIG_REMOVE, 0).await?;
    driver.find_one_by(CONFIG_FILE).await?.click().await?;

    let remove = driver.find_one_by(CONFIG_REMOVE).await?;
    driver.wait_count(CONFIG_REMOVE_CONFIRM, 0).await?;

    remove.click().await?;
    driver.wait_count(CONFIG_REMOVE_CONFIRM, 1).await?;
    driver.wait_texts(BUS_NAMES, ["main"]).await?;

    driver
        .find_one_by(CONFIG_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_texts(BUS_NAMES, []).await?;
    Ok(())
}
