mod framework;

use anyhow::{Result, bail};
use thirtyfour::prelude::*;

#[tokio::test]
async fn test_default_bus() -> Result<()> {
    framework::run(async |driver, _| {
        driver.wait_for_ready("page-mix").await?;

        let nav_items = driver.find_all(By::Css(".nav-item")).await?;

        let item = 'item: {
            for nav_item in nav_items {
                if nav_item.text().await? == "Buses" {
                    break 'item nav_item;
                }
            }

            bail!("Missing navigation")
        };

        item.click().await?;
        driver.wait_for_ready("page-buses").await?;

        let bus_items = driver.find_all(By::Css(".bus-name")).await?;

        let mut names = Vec::new();

        for bus_item in bus_items {
            names.push(bus_item.text().await?);
        }

        assert_eq!(names, vec!["main"]);
        Ok(())
    })
    .await?;

    Ok(())
}
