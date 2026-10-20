//! Settings > System tray, and the control menu entry that pins a control to
//! the tray.

use e2e::prelude::*;

use crate::settings::{SETTINGS_ENTRY, SETTINGS_TAB};

pub(crate) const SYSTRAY_PAGE: &str = "systray";
const BUS_MUTE: &str = "strip[data-target-type='bus'] [data-test='mute']";
const MENU_ENTRY: &str = "[data-test='control-systray']";
const PINNED: &str = "[data-test='systray-pinned']";
const NONE: &str = "[data-test='systray-none']";
const ADD: &str = "[data-test='systray-add']";
const DRAFT: &str = "[data-test='systray-draft']";
const FIELD: &str = "[data-test='systray-address']";
const PIN: &str = "[data-test='systray-pin']";
const UP: &str = "[data-test='systray-up']";
const DOWN: &str = "[data-test='systray-down']";
const REMOVE: &str = "[data-test='systray-remove']";
const ADDRESS_OPEN: &str = "[data-test='systray-draft'] [data-test='address-field-open']";
const ADDRESS_OFFER: &str = "[data-test='address-offer']";

/// Right-click the main bus's mute and press the tray entry, which must say
/// `expect` first.
async fn press_menu_entry(driver: &mut TestDriver, expect: &str) -> Result<()> {
    driver.find_one_by(BUS_MUTE).await?.context_click().await?;

    let entry = driver.find_one_by(MENU_ENTRY).await?;
    let text = entry.text().await?;

    ensure!(
        text.trim() == expect,
        "the control menu's tray entry read {text:?}, not {expect:?}"
    );

    driver
        .snapshot(&format!("systray-menu-{}", expect.replace(' ', "-")))
        .await?;

    entry.click().await?;
    driver.wait_count(MENU_ENTRY, 0).await?;
    Ok(())
}

/// The addresses of the pinned rows, in the order the page lists them.
async fn pinned(driver: &TestDriver) -> Result<Vec<String>> {
    let mut out = Vec::new();

    for row in driver.find_all(By::Css(PINNED)).await? {
        out.push(row.attr("data-address").await?);
    }

    Ok(out)
}

/// Open a draft row and pick the main bus's control whose address ends in
/// `control`, then pin it.
async fn pin_from_page(driver: &mut TestDriver, control: &str) -> Result<()> {
    let before = driver.find_all(By::Css(PINNED)).await?.len();

    driver.find_one_by(ADD).await?.click().await?;
    driver.wait_count(DRAFT, 1).await?;

    ensure!(
        !driver.find_one_by(PIN).await?.enabled().await?,
        "an empty draft could be pinned"
    );

    driver.find_one_by(ADDRESS_OPEN).await?.click().await?;

    driver
        .find_one_by(&format!("{ADDRESS_OFFER}[data-address^='bus:']"))
        .await?
        .click()
        .await?;

    driver
        .find_one_by(&format!("{ADDRESS_OFFER}[data-address$='/{control}']"))
        .await?
        .click()
        .await?;

    driver
        .wait_count(&format!("{FIELD}[data-standing='real']"), 1)
        .await?;

    driver.snapshot(&format!("systray-draft-{control}")).await?;

    let pin = driver.find_one_by(PIN).await?;

    driver
        .wait_until("the draft to be ready to pin", async || pin.enabled().await)
        .await?;

    pin.click().await?;
    driver.wait_count(DRAFT, 0).await?;
    driver.wait_count(PINNED, before + 1).await?;
    Ok(())
}

/// **A control is pinned and unpinned from its own menu**, the entry saying
/// which it will do, and the Systray page lists what the menu pinned and
/// takes it off again.
#[tracing::instrument(skip_all)]
pub async fn a_control_is_pinned_to_the_tray_from_its_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    press_menu_entry(driver, "Add to system tray").await?;
    press_menu_entry(driver, "Remove from system tray").await?;
    press_menu_entry(driver, "Add to system tray").await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SYSTRAY_PAGE).await?;
    driver.wait_count(PINNED, 1).await?;

    let address = pinned(driver).await?.concat();

    ensure!(
        address.starts_with("bus:") && address.ends_with("/mute"),
        "the page listed {address:?}, not the bus mute the menu pinned"
    );

    let name = driver
        .find_one_by(&format!("{PINNED} [data-test='systray-name']"))
        .await?
        .text()
        .await?;

    ensure!(
        !name.contains("bus:"),
        "the pinned row is named by its address: {name:?}"
    );

    driver.find_one_by(REMOVE).await?.click().await?;
    driver.wait_count(PINNED, 0).await?;
    driver.wait_count(NONE, 1).await?;
    Ok(())
}

/// **The Systray page adds controls by address, orders them and keeps them
/// across a restart**: the draft only pins a control the desk has, the ends
/// of the list cannot move further, and a moved row stays where it was put.
#[tracing::instrument(skip_all)]
pub async fn the_systray_page_adds_orders_and_keeps_controls(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SYSTRAY_PAGE).await?;
    driver.wait_count(NONE, 1).await?;

    pin_from_page(driver, "mute").await?;
    pin_from_page(driver, "gain").await?;

    let order = pinned(driver).await?;
    ensure!(
        matches!(&order[..], [a, b] if a.ends_with("/mute") && b.ends_with("/gain")),
        "pinned in the wrong order: {order:?}"
    );

    driver.snapshot("systray-page").await?;

    let ups = driver.find_all(By::Css(UP)).await?;
    let downs = driver.find_all(By::Css(DOWN)).await?;
    ensure!(ups.len() == 2 && downs.len() == 2);
    ensure!(!ups[0].enabled().await?, "the top row could move up");
    ensure!(!downs[1].enabled().await?, "the bottom row could move down");

    ups[1].click().await?;

    driver
        .wait_until("the gain to move to the top", async || {
            Ok(pinned(driver)
                .await?
                .first()
                .is_some_and(|first| first.ends_with("/gain")))
        })
        .await?;

    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SYSTRAY_PAGE).await?;
    driver.wait_count(PINNED, 2).await?;

    let order = pinned(driver).await?;
    ensure!(
        matches!(&order[..], [a, b] if a.ends_with("/gain") && b.ends_with("/mute")),
        "the order did not survive a restart: {order:?}"
    );

    driver.press_nth(REMOVE, 0).await?;
    driver.wait_count(PINNED, 1).await?;

    ensure!(
        pinned(driver).await?.concat().ends_with("/mute"),
        "removing the top row took the wrong one"
    );

    Ok(())
}
