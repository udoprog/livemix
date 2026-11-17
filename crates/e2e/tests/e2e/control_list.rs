//! The window listing every control on the desk, under what each belongs to.

use e2e::prelude::*;

/// The windows menu row that opens the list, and the list itself.
const ENTRY: &str = "toolbar-controls";
const LIST: &str = "[data-test='control-list']";

/// The bar over the list: the text it is narrowed by, the way back from that,
/// and the picker of which kind of thing it shows.
const SEARCH: &str = "[data-test='control-list-search']";
const SEARCH_RESET: &str = "[data-test='control-list-search-reset']";
const FAMILY: &str = "control-list-family";

/// A run of things of one kind, one thing in it, an effect on that thing, and
/// one control row anywhere.
const GROUP: &str = "[data-test='control-group']";
const ENTITY: &str = "[data-test='control-entity']";
const EFFECT: &str = "[data-test='control-effect']";
const ROW: &str = "[data-test='control-row']";

/// The rows standing straight under a thing rather than under one of its
/// effects.
const OWN_ROW: &str = "[data-test='control-entity'] > [data-test='control-row']";

/// The rows standing under an effect.
const EFFECT_ROW: &str = "[data-test='control-effect'] > [data-test='control-row']";

/// The rows of a bus's sends, standing under the bus they send to.
const SEND_ROW: &str =
    "[data-family='buses'] [data-test='control-send'] > [data-test='control-row']";

/// The rows of the routing's crossings.
const CROSSING_ROW: &str =
    "[data-family='routing'] [data-test='control-entity'] > [data-test='control-row']";

/// The menu a right-click on any control opens.
const MENU: &str = "[data-test='control-menu']";

/// Which kinds of thing the list is showing, in the order it shows them.
async fn families(driver: &TestDriver) -> Result<Vec<String>> {
    let mut out = Vec::new();

    for group in driver.find_all(By::Css(GROUP)).await? {
        out.push(group.attr("data-family").await?);
    }

    Ok(out)
}

/// What every control row in the list is addressed as.
async fn addresses(driver: &TestDriver, rows: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();

    for row in driver.find_all(By::Css(rows)).await? {
        out.push(row.attr("data-control").await?);
    }

    Ok(out)
}

/// Put a reverb on the first port strip, so a strip has an effect to nest.
async fn add_reverb(driver: &TestDriver) -> Result<()> {
    driver
        .press_nth("strip[data-target-type='port'] [data-test='plugins']", 0)
        .await?;
    driver
        .press_nth(
            ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']",
            0,
        )
        .await?;
    driver
        .press_nth("[data-test='plugin-pick'][data-kind='builtin:reverb']", 0)
        .await?;
    driver
        .wait_count("[data-test='plugin-slot'][data-kind='builtin:reverb']", 1)
        .await
}

/// **Every control is listed under what it belongs to.** Strips stand in
/// runs by kind with their effects and sends nested under them, the routing's
/// crossings stand in a run of their own, every row carries the address a
/// right-click acts on, and the list narrows by kind and by text.
#[tracing::instrument(skip_all)]
pub async fn every_control_is_listed_under_what_it_belongs_to(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_reverb(driver).await?;

    driver.open_window(ENTRY).await?;
    driver.wait_count(LIST, 1).await?;

    driver.snapshot("control-list").await?;

    let shown = families(driver).await?;
    ensure!(
        shown.starts_with(&["inputs".into(), "outputs".into(), "buses".into()])
            && shown.ends_with(&["routing".into(), "desk".into()]),
        "the list is grouped as {shown:?}"
    );

    let inputs = driver
        .find_all(By::Css(format!("{GROUP}[data-family='inputs'] {ENTITY}")))
        .await?;
    ensure!(
        inputs.len() == 4,
        "the desk's four inputs are listed as {}",
        inputs.len()
    );

    driver.wait_count(EFFECT, 1).await?;
    let nested = addresses(driver, EFFECT_ROW).await?;
    ensure!(
        nested.len() > 1
            && nested[0].starts_with("fxs:")
            && nested[0].ends_with("/enabled")
            && nested[1].starts_with("fx:")
            && nested[1..]
                .iter()
                .all(|address| address.starts_with("fx:") || address.starts_with("route/")),
        "the reverb's controls are addressed as {nested:?}"
    );

    driver
        .wait_count(
            "[data-family='buses'] [data-test='control-send'][data-name='Ch 1 to main']",
            1,
        )
        .await?;
    let sends = addresses(driver, SEND_ROW).await?;
    ensure!(
        sends.iter().any(|address| address.ends_with("/gain"))
            && sends.iter().all(|address| address.starts_with("send:")),
        "the send's controls are addressed as {sends:?}"
    );

    let crossings = addresses(driver, CROSSING_ROW).await?;
    ensure!(
        crossings
            .iter()
            .any(|address| address.starts_with("route/send:"))
            && crossings
                .iter()
                .all(|address| address.starts_with("route/")),
        "the routing's crossings are addressed as {crossings:?}"
    );

    driver
        .find_first(CROSSING_ROW)
        .await?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.close_menu().await?;

    let rows = driver.find_all(By::Css(ROW)).await?.len();
    let addressed = addresses(driver, ROW).await?;
    ensure!(
        rows > 0 && addressed.len() == rows && addressed.iter().all(|a| a.contains('/')),
        "every row carries an address: {addressed:?}"
    );

    driver.choose(FAMILY, "buses").await?;
    driver
        .wait_until("the list to show only buses", async || {
            Ok(families(driver).await? == ["buses"])
        })
        .await?;
    driver.wait_count(ENTITY, 1).await?;
    driver
        .wait_count(&format!("{ENTITY}[data-name='main']"), 1)
        .await?;

    driver.choose(FAMILY, "all").await?;
    driver
        .wait_until("the list to show everything again", async || {
            Ok(families(driver).await? == shown)
        })
        .await?;

    driver.find_one_by(SEARCH).await?.send_keys("/mute").await?;
    driver
        .wait_until("the list to narrow to mutes", async || {
            let left = addresses(driver, ROW).await?;
            Ok(!left.is_empty() && left.iter().all(|a| a.ends_with("/mute")))
        })
        .await?;

    driver.press_nth(SEARCH_RESET, 0).await?;
    driver
        .find_one_by(SEARCH)
        .await?
        .send_keys("reverb")
        .await?;
    driver
        .wait_until("the list to narrow to the reverb", async || {
            let own = driver.find_all(By::Css(OWN_ROW)).await?.len();
            let effect = addresses(driver, EFFECT_ROW).await?;
            Ok(own == 0 && effect == nested)
        })
        .await?;

    driver.find_first(EFFECT_ROW).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    Ok(())
}
