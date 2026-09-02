//! What a livemix that has never been run before comes up with.

use std::collections::BTreeSet;

use e2e::prelude::*;

/// Every port strip's name, in the order the surface draws them: the input run
/// first, then the buses, then the outputs. The band holds a glyph and a name
/// and only the second is a bare `span`.
const PORT_NAMES: &str = "strip[data-target-type='port'] channel > span:not(.icon)";

/// The same for the one bus.
const BUS_NAMES: &str = "strip[data-target-type='bus'] channel > span:not(.icon)";

/// The coloured band on each port strip. What is read off it is the `style`
/// attribute, which is where [`api::Style::port_style`] puts `--port-color` —
/// the computed value of a custom property is not something WebDriver will
/// answer for.
const PORT_BANDS: &str = "strip[data-target-type='port'] channel";

/// The menu button on a port strip of the desk, and on the bus. Scoped away
/// from a mixer whose inputs section has been given over to routes, for the
/// reason `mixer.rs` scopes them: such a section draws the strip it is about
/// at the head of its own run, so once one is up every plain strip selector
/// matches in two places at once.
const PORT_MENUS: &str = "//*[@data-window][not(.//*[@data-test='sends-title'])]\
     //strip[@data-target-type='port']//*[@data-test='strip-menu']";

const BUS_MENU: &str = "//*[@data-window][not(.//*[@data-test='sends-title'])]\
     //strip[@data-target-type='bus']//*[@data-test='strip-menu']";

/// The heading of a mixer's inputs section once given over to routes, and
/// what every strip in that section is called.
const SENDS_TITLE: &str = "[data-test='sends-title']";

const ROUTE_NAMES: &str = "//*[@data-window][.//*[@data-test='sends-title']]\
     //strip/channel/span[not(@class)]";

/// **A mixer with nothing in it cannot be learned from**, so a livemix that has
/// just been initialised comes up as a desk: four stereo channels, each in a
/// colour of its own, summed into `main` and delivered from there to a stereo
/// `main` output.
#[tracing::instrument(skip_all)]
pub async fn a_fresh_livemix_comes_up_as_a_desk(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver
        .wait_texts(PORT_NAMES, ["Ch 1", "Ch 2", "Ch 3", "Ch 4", "main"])
        .await?;

    driver.wait_texts(BUS_NAMES, ["main"]).await?;

    driver.wait_count("strip meters .meter", 12).await?;
    driver.wait_count("strip meters.mono", 0).await?;

    let mut bands = Vec::new();

    for band in driver.find_all(By::Css(PORT_BANDS)).await? {
        bands.push(band.attr("style").await?);
    }

    let channels = &bands[..4];

    assert!(
        channels.iter().all(|style| style.contains("--port-color")),
        "every channel carries a colour: {channels:?}"
    );

    assert_eq!(
        channels.iter().collect::<BTreeSet<_>>().len(),
        4,
        "no two channels are drawn the same: {channels:?}"
    );

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;

    driver
        .wait_texts(SENDS_TITLE, ["What Ch 1 sends to"])
        .await?;
    // Two "main" on the far side, and both belong there: a port sends to the
    // main bus or straight out of the main output, and showing every route
    // rather than only the live ones is what the filter defaults to.
    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["Ch 1", "main", "main"])
        .await?;

    driver
        .wait_count("strip[data-target-type='bus-input']", 1)
        .await?;

    driver
        .find_one_by("[data-test='mix-showing-clear']")
        .await?
        .click()
        .await?;
    driver.wait_count(SENDS_TITLE, 0).await?;

    driver.strip_menu(By::XPath(BUS_MENU), 0, "sends").await?;

    driver
        .wait_texts(SENDS_TITLE, ["What main sends to"])
        .await?;
    driver
        .wait_count("strip[data-target-type='bus-output']", 1)
        .await?;

    Ok(())
}
