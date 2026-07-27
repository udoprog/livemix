//! A control group is assigned from the strip's config window, which is where
//! everything that is set once and then left alone lives. There is no buses page
//! any more and no navigation to reach one by, so the bus is found on the mix
//! surface and opened from its own cog.

use e2e::prelude::*;

/// The config button on the one bus strip.
const BUS_CONFIG: &str = "slider[data-target-type='bus'] [data-test='config']";

/// One row of the group editor: a group that exists, and whether this target is
/// in it.
const GROUP_ITEM: &str = "[data-test='control-group-menu'] [data-test='control-group-item']";

/// A row is marked with a check exactly while the target is in that group, which
/// is the assertion: the surface that made the edit has to show it without
/// waiting for a report the server stamps with this channel and this client
/// drops.
const GROUP_ASSIGNED: &str = "[data-test='control-group-menu'] .group.active";

#[tokio::test]
#[tracing::instrument]
async fn bus_control_groups() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.find_one_by(BUS_CONFIG).await?.click().await?;

        // Nothing has been grouped yet, so the editor offers the button and no
        // rows.
        driver.wait_count(GROUP_ITEM, 0).await?;

        driver
            .find_one_by("[data-test='control-group-new']")
            .await?
            .click()
            .await?;

        // The group livemix just named comes back unattributed, and the bus is
        // in it.
        driver.wait_count(GROUP_ITEM, 1).await?;
        driver.wait_count(GROUP_ASSIGNED, 1).await?;

        // Pressing the row it is in takes it back out. This is the half that is
        // attributed: the client applies it and announces it itself, so a row
        // that unticks here is the local write working.
        driver.find_one_by(GROUP_ITEM).await?.click().await?;

        driver.wait_count(GROUP_ASSIGNED, 0).await?;
        Ok(())
    })
    .await?;

    Ok(())
}
