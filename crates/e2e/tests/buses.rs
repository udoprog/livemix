//! A bus is edited from its own strip on the mix surface. There is no buses
//! page any more, so both of these go through the strip's config dialog.

use e2e::prelude::*;

/// The name label on the one bus strip.
const BUS_NAMES: &str = "strip[data-target-type='bus'] channel span:not(.icon)";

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

#[tokio::test]
#[tracing::instrument]
async fn rename_bus() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.wait_texts(BUS_NAMES, ["main"]).await?;

        driver.strip_menu(BUS_MENU, 0, "config").await?;

        // The name commits on enter as well as on blur. `\u{e007}` rather than a
        // newline: WebDriver only reads the pressed key off that code point, and
        // a bare newline arrives as text the field takes and nothing commits.
        let input_name = driver.find_one_by(CONFIG_NAME).await?;
        input_name.clear().await?;
        input_name.send_keys("not main\u{e007}").await?;

        driver.wait_texts(BUS_NAMES, ["not main"]).await?;
        Ok(())
    })
    .await?;

    Ok(())
}

/// **Whether the desktop offers a strip as a volume control is a keyed setting**
/// on the strip, edited where everything else about what a strip *is* is edited.
///
/// The reload is what makes this worth a test: `desktop` is stored in
/// `buses_config` rather than as a column, and off is a written `0` rather than
/// a missing row — so a strip taken back out of the panel has to *stay* out
/// across a restart rather than coming back on the stored `1`.
#[tokio::test]
#[tracing::instrument]
async fn a_strip_is_offered_to_the_desktop_and_taken_back() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.strip_menu(BUS_MENU, 0, "config").await?;

        // livemix ships the main bus offered: a mixer nobody has arranged has
        // exactly one thing a panel could sensibly stand for.
        driver.wait_count(CONFIG_DESKTOP_ON, 1).await?;

        driver.press_nth(CONFIG_DESKTOP, 0).await?;
        driver.wait_count(CONFIG_DESKTOP_ON, 0).await?;

        driver.reload().await?;
        driver.wait_page("page-mix").await?;
        driver.strip_menu(BUS_MENU, 0, "config").await?;

        // Still out. A `desktop` flag that vanished when it was turned off would
        // leave the stored `1` standing and the strip would be back.
        driver.wait_count(CONFIG_DESKTOP, 1).await?;
        driver.wait_count(CONFIG_DESKTOP_ON, 0).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// **Standing a port in the graph as a node of its own is a port's question and
/// nobody else's**, and it survives a restart on the same terms `desktop` does.
///
/// A bus is checked in the same test rather than in one of its own, because what
/// is being asserted is the *pair*: a media class is carried by a node and what a
/// node exposes is ports, so a bus has nothing to stand as — and the way that
/// shows up is the switch being absent there while `desktop`, which every fader
/// answers, is still present beside it. Two tests could each pass while the
/// switch was drawn on both.
#[tokio::test]
#[tracing::instrument]
async fn only_a_port_can_stand_as_its_own_device() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        // The bus is on the surface already: it answers `desktop` and not this.
        driver.strip_menu(BUS_MENU, 0, "config").await?;
        driver.wait_count(CONFIG_DESKTOP, 1).await?;
        driver.wait_count(CONFIG_DEVICE, 0).await?;

        // The surface ships with no ports, so there is one to make. Adding is
        // behind the edit lock, like every other change to the arrangement.
        driver.find_one_by(EDIT).await?.click().await?;
        driver.find_one_by(ADD_INPUT).await?.click().await?;
        driver
            .wait_count("strip[data-target-type='port']", 1)
            .await?;
        driver.find_one_by(EDIT).await?.click().await?;

        driver.strip_menu(PORT_MENU, 0, "config").await?;

        // A port answers both, and starts on the livemix node: a mixer that
        // published a node per channel would fill the desktop's device list with
        // things nobody asked for.
        driver.wait_count(CONFIG_DESKTOP, 1).await?;
        driver.wait_count(CONFIG_DEVICE, 1).await?;
        driver.wait_count(CONFIG_DEVICE_ON, 0).await?;

        driver.press_nth(CONFIG_DEVICE, 0).await?;
        driver.wait_count(CONFIG_DEVICE_ON, 1).await?;

        driver.reload().await?;
        driver.wait_page("page-mix").await?;
        driver.strip_menu(PORT_MENU, 0, "config").await?;

        // Still its own device. The flag is a keyed row in `ports_config` rather
        // than a column, so this is also what says the key survived the round
        // trip under the name both ends spell it with.
        driver.wait_count(CONFIG_DEVICE_ON, 1).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

#[tokio::test]
#[tracing::instrument]
async fn delete_bus() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.wait_texts(BUS_NAMES, ["main"]).await?;

        driver.strip_menu(BUS_MENU, 0, "config").await?;

        // Removing is a titlebar tool on the config window, and it arms a
        // confirmation rather than acting on the first press.
        driver
            .find_one_by("[data-test='config-remove']")
            .await?
            .click()
            .await?;

        driver
            .find_one_by("[data-test='config-remove-confirm']")
            .await?
            .click()
            .await?;

        driver.wait_texts(BUS_NAMES, []).await?;
        Ok(())
    })
    .await?;

    Ok(())
}
