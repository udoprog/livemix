//! A **direct out**: an input port delivered straight to an output port, with no
//! bus in between.
//!
//! Driven the way a hand drives it — unlock the surface, make the ports, open
//! the routing window and tick the crosspoint — because that is the whole of
//! what the feature is on screen. What it asserts beyond the tick is the reload:
//! everything a browser shows after an edit is its own local copy, so a test that
//! never reloads cannot tell a stored route from one that only ever existed on
//! that page.

use e2e::TestDriver;
use e2e::prelude::*;

/// The mixer's Edit toggle, and the presses that make ports while it is
/// unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const ADD_OUTPUT: &str = "[data-test='add-output']";

/// Every port strip, whichever side it is on: what a press of either button
/// above is waited for.
const PORT_STRIPS: &str = "strip[data-target-type='port']";

/// The direct matrix, and the crosspoints in it. `.on` and `.off` are the
/// toggle's own classes, which is how a made route is told from an offered one.
const DIRECT: &str = "[data-test='routing-direct']";
const DIRECT_CELL: &str = "[data-test='routing-direct-cell'] .link-toggle";
const DIRECT_ON: &str = "[data-test='routing-direct-cell'] .link-toggle.on";
const DIRECT_OFF: &str = "[data-test='routing-direct-cell'] .link-toggle.off";

/// Make `inputs` input ports and `outputs` output ports, leaving the surface
/// locked again afterwards.
async fn add_ports(driver: &TestDriver, inputs: usize, outputs: usize) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;

    for n in 1..=inputs {
        driver.find_one_by(ADD_INPUT).await?.click().await?;
        driver.wait_count(PORT_STRIPS, n).await?;
    }

    for n in 1..=outputs {
        driver.find_one_by(ADD_OUTPUT).await?.click().await?;
        driver.wait_count(PORT_STRIPS, inputs + n).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// One mono input against one mono output is a matrix of exactly one tick, and
/// pressing it is the whole of making a direct out.
///
/// The count is asserted as well as the state, because the direct matrix is the
/// one grid here whose two axes are both ports: a matrix that had quietly grown
/// the buses' own rows would still pass an "it turned on" check.
#[tokio::test]
#[tracing::instrument]
async fn a_direct_out_is_one_tick_between_two_ports() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        add_ports(driver, 1, 1).await?;

        driver.open_window("status-routing").await?;
        driver.wait_count(DIRECT, 1).await?;

        // One source channel against one destination channel, and nothing
        // routed until it is pressed.
        driver.wait_count(DIRECT_CELL, 1).await?;
        driver.wait_count(DIRECT_OFF, 1).await?;

        driver.press_nth(DIRECT_CELL, 0).await?;
        driver.wait_count(DIRECT_ON, 1).await?;

        // **And it is the server's, not the page's.** A reload is the only way
        // to ask what was actually stored; the browser that made the edit is
        // showing its own local copy until then.
        //
        // Waited for by the matrix rather than by `data-page`: that is written
        // by the *mixer*, and the routing window docks centre, so it comes back
        // in front of the mixer in the box they share and the mixer never
        // renders. The thing waited for is the thing asserted either way.
        driver.reload().await?;
        driver.wait_count(DIRECT_ON, 1).await?;

        // Unticking the last cell is how a direct out is broken, exactly as it
        // is for a bus's own destination — there is no separate switch.
        driver.press_nth(DIRECT_CELL, 0).await?;
        driver.wait_count(DIRECT_OFF, 1).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// A stereo port is routed a channel at a time on both axes, so two stereo ports
/// meet in four crosspoints and each is its own decision.
///
/// This is what makes a direct out a *routing* rather than a connection: a left
/// input can be sent to a right output without touching the other three.
#[tokio::test]
#[tracing::instrument]
async fn a_direct_out_is_routed_a_channel_at_a_time() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        add_ports(driver, 1, 1).await?;

        // Both ports made stereo, from the edit window each strip's menu opens.
        for index in 0..2 {
            driver
                .strip_menu(
                    &format!("{PORT_STRIPS} [data-test='strip-menu']"),
                    index,
                    "config",
                )
                .await?;
            driver.press_nth("[data-test='kind-stereo']", 0).await?;
        }

        driver.open_window("status-routing").await?;

        // Two by two.
        driver.wait_count(DIRECT_CELL, 4).await?;
        driver.wait_count(DIRECT_OFF, 4).await?;

        // Left in to right out, and nothing else.
        driver.press_nth(DIRECT_CELL, 1).await?;
        driver.wait_count(DIRECT_ON, 1).await?;
        driver.wait_count(DIRECT_OFF, 3).await?;

        Ok(())
    })
    .await?;

    Ok(())
}
