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
