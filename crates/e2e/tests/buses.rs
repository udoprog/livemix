//! A bus is edited from its own strip on the mix surface. There is no buses
//! page any more, so both of these go through the strip's config dialog.

use e2e::prelude::*;

/// The name label on the one bus strip.
const BUS_NAMES: &str = "slider[data-target-type='bus'] ports span:not(.icon)";

/// The config button on the one bus strip.
const BUS_CONFIG: &str = "slider[data-target-type='bus'] [data-test='config']";

#[tokio::test]
#[tracing::instrument]
async fn rename_bus() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.wait_texts(BUS_NAMES, ["main"]).await?;

        driver.find_one_by(BUS_CONFIG).await?.click().await?;

        // The name commits on enter as well as on blur, so the newline is what
        // sends it.
        let input_name = driver.find_one_by(".modal input.input-text").await?;
        input_name.clear().await?;
        input_name.send_keys("not main\n").await?;

        driver.wait_texts(BUS_NAMES, ["not main"]).await?;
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

        driver.find_one_by(BUS_CONFIG).await?.click().await?;

        let remove = driver.find_one_by_text("Remove").await?;
        remove.click().await?;

        let confirm = driver.find_one_by(".btn[title='Confirm']").await?;
        confirm.click().await?;

        driver.wait_texts(BUS_NAMES, []).await?;
        Ok(())
    })
    .await?;

    Ok(())
}
