//! The format the websocket speaks, which the address can ask for.

use e2e::TestDriver;
use e2e::prelude::*;
use tokio::time::{Duration, sleep};

/// The mixer's Edit toggle, and the press that makes a port while it is
/// unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";

/// The name band of a strip, which is what a rename is read back off.
const STRIP_NAMES: &str = "strip[data-target-type='port'] channel > span";

/// The edit window, and the field in it that names a strip.
const CONFIG_NAME: &str = "[data-test='config-name']";

/// What the toolbar says the connection settled on, which is drawn only when
/// it is not the format livemix speaks by default. It reports what the *server*
/// agreed to rather than what was asked for, which is what makes it worth
/// asserting: a query that was refused, misspelled or quietly ignored leaves
/// this absent.
const FORMAT_CHIP: &str = "[data-test='toolbar-format']";
const PROTOCOL_MISMATCH: &str = "[data-test='protocol-mismatch']";
const PROTOCOL_RELOAD: &str = "[data-test='protocol-reload']";

/// The stale page may still hold its rendered controls, but its cleared request
/// channel makes a press a no-op until the person reloads it.
async fn rejected_page_cannot_add_a_port(driver: &TestDriver, session: &Session) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    sleep(Duration::from_millis(250)).await;
    ensure!(
        session.port_count().await? == 0,
        "a rejected page delivered an add-port control"
    );
    Ok(())
}

/// **Everything crosses the wire in JSON, and it all still works.**
#[tracing::instrument(skip_all)]
pub async fn the_address_can_ask_for_json(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.reopen_with("format=json").await?;

    driver.wait_page("page-mix").await?;

    driver.wait_texts(FORMAT_CHIP, ["json"]).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;

    let name = driver.find_one_by(CONFIG_NAME).await?;
    name.clear().await?;
    name.send_keys("over json\u{e007}").await?;
    driver.wait_texts(STRIP_NAMES, ["over json"]).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_texts(STRIP_NAMES, ["over json"]).await?;

    Ok(())
}

/// A format this build cannot speak leaves the default standing rather than
/// costing somebody the application over a typo — and one that cannot carry a
/// configuration value is refused for the same reason, since it would appear to
/// work and quietly drop every name and colour in the opening burst.
#[tracing::instrument(skip_all)]
pub async fn an_unusable_format_leaves_the_default_standing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    for query in ["format=nonsense", "format=wire", "format="] {
        driver.reopen_with(query).await?;
        driver.wait_page("page-mix").await?;

        driver.wait_count(FORMAT_CHIP, 0).await?;
    }

    Ok(())
}

/// A compatible handshake still lets a page reconnect and state the desk.
#[tracing::instrument(skip_all)]
pub async fn a_compatible_protocol_reconnects(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    session.stop_server().await?;
    session.start_server().await?;
    driver.wait_page("page-mix").await?;
    Ok(())
}

/// A newer desk rejects the old page before it can decode the state burst or
/// open controls; after the person reloads against a compatible desk, it starts.
#[tracing::instrument(skip_all)]
pub async fn a_mismatched_protocol_waits_for_a_manual_reload(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    session.stop_server().await?;
    session.set_protocol_version(Some(api::PROTOCOL_VERSION + 1));
    session.start_server().await?;

    driver.wait_count(PROTOCOL_MISMATCH, 1).await?;
    driver.wait_count(PORT_STRIPS, 0).await?;
    rejected_page_cannot_add_a_port(driver, session).await?;

    session.stop_server().await?;
    session.set_protocol_version(Some(api::PROTOCOL_VERSION));
    session.start_server().await?;

    driver.find_one_by(PROTOCOL_RELOAD).await?.click().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(PROTOCOL_MISMATCH, 0).await?;

    Ok(())
}

/// A desk predating the handshake is rejected on its first state packet and
/// remains rejected until the person reloads against a compatible server.
#[tracing::instrument(skip_all)]
pub async fn a_missing_protocol_handshake_waits_for_a_manual_reload(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    session.stop_server().await?;
    session.set_protocol_version(None);
    session.start_server().await?;

    driver.wait_count(PROTOCOL_MISMATCH, 1).await?;
    driver.wait_count(PORT_STRIPS, 0).await?;
    rejected_page_cannot_add_a_port(driver, session).await?;

    session.stop_server().await?;
    session.set_protocol_version(Some(api::PROTOCOL_VERSION));
    session.start_server().await?;

    driver.find_one_by(PROTOCOL_RELOAD).await?.click().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(PROTOCOL_MISMATCH, 0).await?;

    Ok(())
}
