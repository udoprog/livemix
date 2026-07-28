//! What one mixer shows is the mixer's own, and it is said while the surface is
//! unlocked.
//!
//! Both of these go through the edit lock, because that is where every decision
//! about the arrangement now lives: which strips a view holds, and which inputs
//! feed a bus. Locked, the surface is faders and nothing else.

use e2e::prelude::*;

/// The mixer's Edit toggle, in its titlebar.
const EDIT: &str = "[data-test='mix-edit']";

/// The row that says what this view shows. Only up while unlocked.
const EDIT_BAR: &str = "mix-edit-bar";

/// The eye on each strip, which is the same rule: only while unlocked.
const STRIP_SHOWN: &str = "[data-test='strip-shown']";

/// The one bus strip, its sources button, and the heading of the section its
/// sends take over.
const BUS_SOURCES: &str = "slider[data-target-type='bus'] [data-test='sources']";
const SENDS_TITLE: &str = "[data-test='sends-title']";

/// Every input strip, and the link button each carries while sends are being
/// wired up.
const INPUT_STRIPS: &str = "slider[data-target-type='bus-input']";
const STRIP_LINK: &str = "[data-test='strip-link']";

/// Locked, a mixer is faders. Everything that says what it *shows* — the name,
/// the group toggles, the page size, and the eye on each strip — belongs to the
/// arrangement rather than to the mix, so it appears with the edit lock and goes
/// with it.
#[tokio::test]
#[tracing::instrument]
async fn what_a_view_shows_is_said_only_while_unlocked() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.wait_count(EDIT_BAR, 0).await?;
        driver.wait_count(STRIP_SHOWN, 0).await?;

        driver.find_one_by(EDIT).await?.click().await?;

        driver.wait_count(EDIT_BAR, 1).await?;
        // One eye per strip on the surface, so at least the bus has one.
        ensure!(
            !driver.find_all(By::Css(STRIP_SHOWN)).await?.is_empty(),
            "no strip offered to be hidden"
        );

        driver.find_one_by(EDIT).await?.click().await?;

        driver.wait_count(EDIT_BAR, 0).await?;
        driver.wait_count(STRIP_SHOWN, 0).await?;
        Ok(())
    })
    .await?;

    Ok(())
}

/// Send to fader: the sends take the inputs' place and say whose they are.
/// Unlocked, every input is there whether or not it is routed, each with the
/// button that makes the route.
#[tokio::test]
#[tracing::instrument]
async fn sends_replace_the_inputs_and_are_wired_from_there() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        // The surface ships with one bus and no ports, so there is an input to
        // make before there is a send to make.
        driver.find_one_by(EDIT).await?.click().await?;
        driver
            .find_one_by("[data-test='add-input']")
            .await?
            .click()
            .await?;

        driver
            .wait_count("slider[data-target-type='port']", 1)
            .await?;
        driver.find_one_by(EDIT).await?.click().await?;

        // Nothing is sending yet, so the section is the inputs and has no title
        // naming a bus.
        driver.wait_count(SENDS_TITLE, 0).await?;

        driver.find_one_by(BUS_SOURCES).await?.click().await?;

        // The section is now the bus's, and says so.
        driver.wait_count(SENDS_TITLE, 1).await?;

        let title = driver
            .find_one_by(SENDS_TITLE)
            .await?
            .prop("textContent")
            .await?;
        ensure!(
            title.contains("main"),
            "sends are not titled by the bus: {title}"
        );

        // Locked there is nothing routed, so nothing to ride. Unlocking puts
        // every input there with the button that would route it.
        driver.wait_count(INPUT_STRIPS, 0).await?;
        driver.find_one_by(EDIT).await?.click().await?;

        // The input is offered even though nothing routes it yet, carrying the
        // button that would.
        driver.wait_count(INPUT_STRIPS, 1).await?;
        driver.wait_count(STRIP_LINK, 1).await?;

        // Pressing it routes the send, and the button says so at once.
        driver.find_one_by(STRIP_LINK).await?.click().await?;
        driver
            .wait_count("[data-test='strip-link'].active", 1)
            .await?;

        // Routed, so it survives the surface being locked.
        driver.find_one_by(EDIT).await?.click().await?;
        driver.wait_count(INPUT_STRIPS, 1).await?;
        driver.find_one_by(EDIT).await?.click().await?;

        // And pressing it again takes the route back out, which is the half
        // that was missing: the button has to work both ways.
        driver.find_one_by(STRIP_LINK).await?.click().await?;
        driver
            .wait_count("[data-test='strip-link'].active", 0)
            .await?;

        driver.find_one_by(EDIT).await?.click().await?;
        driver.wait_count(INPUT_STRIPS, 0).await?;
        driver.find_one_by(EDIT).await?.click().await?;

        // Pressing the bus again gives the inputs their section back.
        driver.find_one_by(BUS_SOURCES).await?.click().await?;
        driver.wait_count(SENDS_TITLE, 0).await?;
        Ok(())
    })
    .await?;

    Ok(())
}

/// Hiding a strip has to show on the surface that asked for it, immediately.
/// This is the local-update rule: a change this client made is never reported
/// back to it, so a mutator that does not apply it here is a button that does
/// nothing.
#[tokio::test]
#[tracing::instrument]
async fn hiding_a_strip_shows_on_the_surface_that_asked() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.find_one_by(EDIT).await?.click().await?;

        driver.wait_count(STRIP_SHOWN, 1).await?;
        driver
            .wait_count("[data-test='strip-shown'].hidden", 0)
            .await?;

        driver.find_one_by(STRIP_SHOWN).await?.click().await?;

        // Marked here and now, without waiting for a report that is never coming.
        driver
            .wait_count("[data-test='strip-shown'].hidden", 1)
            .await?;
        Ok(())
    })
    .await?;

    Ok(())
}

/// A strip drawn in the sends section is still a strip: it stands beside the
/// bus strips in the group next to it, so it has to be the same height as them.
/// What makes that true is the chain rail, which every strip keeps and which
/// expands to take up whatever controls that strip does not have.
#[tokio::test]
#[tracing::instrument]
async fn a_send_strip_is_the_same_height_as_the_strips_beside_it() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        // One input to send from, then the sends section showing it.
        driver.find_one_by(EDIT).await?.click().await?;
        driver
            .find_one_by("[data-test='add-input']")
            .await?
            .click()
            .await?;

        driver
            .wait_count("slider[data-target-type='port']", 1)
            .await?;
        driver.find_one_by(BUS_SOURCES).await?.click().await?;
        driver.wait_count(INPUT_STRIPS, 1).await?;

        let send = driver
            .find_one_by(INPUT_STRIPS)
            .await?
            .prop("offsetHeight")
            .await?;

        let bus = driver
            .find_one_by("slider[data-target-type='bus']")
            .await?
            .prop("offsetHeight")
            .await?;

        ensure!(
            send == bus && !send.is_empty(),
            "a send strip is {send}px beside a bus strip of {bus}px"
        );

        Ok(())
    })
    .await?;

    Ok(())
}

/// The sends section *is* the inputs section, so a strip in it is still an
/// input strip: it can be hidden from this view and taken off the surface, just
/// as it can in the column it replaced. Losing those made the same port
/// removable in one section and not in the other, which is the section lying
/// about what it is showing.
#[tokio::test]
#[tracing::instrument]
async fn a_send_strip_keeps_the_controls_an_input_strip_has() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.find_one_by(EDIT).await?.click().await?;
        driver
            .find_one_by("[data-test='add-input']")
            .await?
            .click()
            .await?;

        driver
            .wait_count("slider[data-target-type='port']", 1)
            .await?;

        // What the input strip offers while unlocked, on one row.
        driver
            .wait_count("slider[data-target-type='port'] strip-tools", 1)
            .await?;
        driver
            .wait_count(
                "slider[data-target-type='port'] [data-test='strip-remove']",
                1,
            )
            .await?;

        driver.find_one_by(BUS_SOURCES).await?.click().await?;
        driver.wait_count(INPUT_STRIPS, 1).await?;

        // And the same strip in the sends section offers exactly the same.
        driver
            .wait_count("slider[data-target-type='bus-input'] strip-tools", 1)
            .await?;
        driver
            .wait_count(
                "slider[data-target-type='bus-input'] [data-test='strip-shown']",
                1,
            )
            .await?;
        driver
            .wait_count(
                "slider[data-target-type='bus-input'] [data-test='strip-remove']",
                1,
            )
            .await?;

        Ok(())
    })
    .await?;

    Ok(())
}
