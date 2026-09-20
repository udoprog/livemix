//! The format the websocket speaks, which the address can ask for.

use e2e::TestDriver;
use e2e::prelude::*;
use musli_web::api::Format;
use musli_web::tungstenite029::prelude::*;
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
const TOOLBAR_ERROR: &str = "[data-test='toolbar-error']";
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

/// **Everything crosses the wire in JSON, including tagged state and meter
/// payloads through the browser and a second negotiated socket.**
#[tracing::instrument(skip_all)]
pub async fn the_address_can_ask_for_json(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.reopen_with("format=json").await?;

    driver.wait_page("page-mix").await?;

    driver.wait_texts(FORMAT_CHIP, ["json"]).await?;

    let mut service = ws::connect(format!("ws://127.0.0.1:{}/ws", session.port()))
        .format(Format::Json)
        .reconnect(false)
        .build();
    let handle = service.handle().clone();
    let mut states = handle.on_broadcast::<api::State>();
    let mut samples = handle.on_broadcast::<api::Samples>();
    let mut running = tokio::spawn(async move {
        let _ = service.run().await;
    });

    let result = async {
        tokio::time::timeout(Duration::from_secs(5), handle.wait_until_open())
            .await
            .context("waiting for JSON websocket to open")?
            .map_err(|error| anyhow::anyhow!("JSON websocket did not open: {error}"))?;

        driver.find_one_by(EDIT).await?.click().await?;
        driver.press_nth(ADD_INPUT, 0).await?;
        driver.wait_count(PORT_STRIPS, 1).await?;
        driver.find_one_by(EDIT).await?.click().await?;

        let (port, realtime) = tokio::time::timeout(Duration::from_secs(5), async {
            let mut port = None;
            let mut realtime = None;

            while port.is_none() || realtime.is_none() {
                let packet = states
                    .recv()
                    .await
                    .context("JSON state stream closed")?
                    .map_err(|error| anyhow::anyhow!("JSON state decoding failed: {error}"))?;

                match packet
                    .decode_event()
                    .map_err(|error| anyhow::anyhow!("JSON state body decoding failed: {error}"))?
                {
                    api::StateEvent::PortUpdated(event) => port = Some(event.port_id),
                    api::StateEvent::GraphClockUpdated(event) => realtime = Some(event.realtime),
                    _ => {}
                }
            }

            Ok::<_, anyhow::Error>((
                port.context("JSON port update")?,
                realtime.context("JSON realtime state")?,
            ))
        })
        .await
        .context("waiting for tagged JSON state")??;

        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let packet = samples
                    .recv()
                    .await
                    .context("JSON samples stream closed")?
                    .map_err(|error| anyhow::anyhow!("JSON samples decoding failed: {error}"))?;
                let frame = packet.decode_event().map_err(|error| {
                    anyhow::anyhow!("JSON samples body decoding failed: {error}")
                })?;

                if frame
                    .samples
                    .iter()
                    .any(|(target, _)| *target == api::SampleTarget::Port { id: port })
                {
                    return Ok::<_, anyhow::Error>(());
                }
            }
        })
        .await
        .with_context(|| {
            format!("waiting for JSON meter samples from {port:?}; realtime={realtime:?}")
        })??;

        sleep(Duration::from_millis(250)).await;
        driver.wait_count(TOOLBAR_ERROR, 0).await?;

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
    .await;

    handle.close();
    if tokio::time::timeout(Duration::from_secs(5), &mut running)
        .await
        .is_err()
    {
        running.abort();
        let _ = running.await;
    }

    result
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
