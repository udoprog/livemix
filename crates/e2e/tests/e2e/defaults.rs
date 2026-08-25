//! What a livemix that has never been run before comes up with.
//!
//! Every other test in the suite starts from the bare default — one session, one
//! bus — because a test asks what livemix is holding and four channels it did
//! not make are four strips every selector has to be written around. This module
//! is the one that asks for the shipped desk (`desk` in the `harness!` list), and
//! it is the only place the fixture in `Config::default_desk` is read back
//! through the browser rather than out of the database.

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

/// The menu button on a port strip of the desk, and on the bus. Scoped away from
/// a routes window for the reason `mixer.rs` scopes them: such a window draws the
/// strip it is about at the head of its own run, so once one is up every plain
/// strip selector matches in two places at once.
const PORT_MENUS: &str = "//*[@data-window][not(.//*[@data-test='sends-title'])]\
     //strip[@data-target-type='port']//*[@data-test='strip-menu']";

const BUS_MENU: &str = "//*[@data-window][not(.//*[@data-test='sends-title'])]\
     //strip[@data-target-type='bus']//*[@data-test='strip-menu']";

/// The heading of the routes window, and what every strip in it is called.
const SENDS_TITLE: &str = "[data-test='sends-title']";

const ROUTE_NAMES: &str = "//*[@data-window][.//*[@data-test='sends-title']]\
     //strip/channel/span[not(@class)]";

/// **A mixer with nothing in it cannot be learned from**, so a livemix that has
/// just been initialised comes up as a desk: four stereo channels, each in a
/// colour of its own, summed into `main` and delivered from there to a stereo
/// `main` output.
///
/// Stereo the whole way through, because nothing on a desktop is mono by
/// default — a browser, a player, a game are two channels each — and a channel
/// that arrives summed is a fold nobody asked for. Narrowing one is a press on
/// its own layout; widening it after the fact is a thing you first have to know
/// is possible.
///
/// The routing is asserted with the surface **locked**, which is what makes it
/// worth asserting: locked, a route run holds what is actually wired, where
/// unlocked it holds everything that could be. A send drawn here is a send that
/// exists.
#[tracing::instrument(skip_all)]
pub async fn a_fresh_livemix_comes_up_as_a_desk(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Four channels and the one place the mix leaves for, in that order: the
    // surface draws the input run, then the buses, then the outputs.
    driver
        .wait_texts(PORT_NAMES, ["Ch 1", "Ch 2", "Ch 3", "Ch 4", "main"])
        .await?;

    driver.wait_texts(BUS_NAMES, ["main"]).await?;

    // **Stereo the whole way through**, which is what a meter run of two bars
    // says: four channels, the bus they feed and the output they leave by, and
    // not one of them mono. A channel that arrived summed would be a fold nobody
    // asked for, on a desk whose whole job is to be learned from.
    //
    // Counted off the meters rather than out of a strip's layout menu, because
    // that is where a fold would actually show: a mono strip draws one bar, and
    // one wide bar is exactly what says so.
    driver.wait_count("strip meters .meter", 12).await?;
    driver.wait_count("strip meters.mono", 0).await?;

    // **Each channel is drawn in a colour of its own.** Which colour is not the
    // assertion — that is a palette and it may be repicked — but that no two
    // channels share one is the whole reason they are stated at all.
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

    // What the first channel sends to. The window draws the strip it is about at
    // the head of the run, so the send into the bus is the second name in it.
    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;

    driver.wait_texts(SENDS_TITLE, ["What Ch 1 feeds"]).await?;
    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["Ch 1", "main"])
        .await?;

    driver
        .wait_count("strip[data-target-type='bus-input']", 1)
        .await?;

    // And the far end of the desk: the bus is delivered to the output port. The
    // routes window is a singleton and is re-aimed rather than replaced, so this
    // is the same panel asked a second question — asked of the bus on the desk,
    // which the routes panel opened as a tab in front of.
    driver.raise_tab("Mixer").await?;
    driver.strip_menu(By::XPath(BUS_MENU), 0, "sends").await?;

    driver.wait_texts(SENDS_TITLE, ["What main feeds"]).await?;
    driver
        .wait_count("strip[data-target-type='bus-output']", 1)
        .await?;

    Ok(())
}
