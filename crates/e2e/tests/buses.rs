//! A bus is edited from its own strip on the mix surface. There is no buses
//! page any more, so both of these go through the strip's config dialog.

use e2e::prelude::*;

/// The name label on the one bus strip.
const BUS_NAMES: &str = "strip[data-target-type='bus'] channel span:not(.icon)";

/// The config button on the one bus strip.
const BUS_CONFIG: &str = "strip[data-target-type='bus'] [data-test='config']";

/// The name field in the config window. A window rather than a modal now, so it
/// is named rather than reached through the overlay that used to cover the page.
const CONFIG_NAME: &str = "[data-test='config-name']";

#[tokio::test]
#[tracing::instrument]
async fn rename_bus() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.wait_texts(BUS_NAMES, ["main"]).await?;

        driver.find_one_by(BUS_CONFIG).await?.click().await?;

        // The name commits on enter as well as on blur. `\u{e007}` rather than a
        // newline: WebDriver only reads the pressed key off that code point, and
        // a bare newline arrives as text the field takes and nothing commits.
        let input_name = driver.find_one_by(CONFIG_NAME).await?;
        input_name.clear().await?;
        input_name.send_keys("not main\u{e007}").await?;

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

        // Removing is a titlebar tool on the config window, and it arms a
        // confirmation rather than acting on the first press.
        driver
            .find_one_by("[data-test='config-remove']")
            .await?
            .click()
            .await?;

        driver
            .find_one_by("[data-test='config-remove-confirm']")
            .await?
            .click()
            .await?;

        driver.wait_texts(BUS_NAMES, []).await?;
        Ok(())
    })
    .await?;

    Ok(())
}
