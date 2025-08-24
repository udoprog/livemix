mod framework;

use anyhow::Result;
use thirtyfour::prelude::*;

#[tokio::test]
async fn test_rename_bus() -> Result<()> {
    framework::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.navigate_to("page-buses", "Buses").await?;

        let mut names = Vec::new();

        for bus_item in driver.find_all(By::Css(".bus-name")).await? {
            names.push(bus_item.text().await?);
        }

        assert_eq!(names, vec!["main"]);

        let bus_name = driver.find(By::Css(".bus-name")).await?;
        bus_name.click().await?;

        let bus_update_name = driver.find(By::Css(".bus-update-name")).await?;
        let bus_update_save = driver.find(By::Css(".bus-update-save")).await?;

        bus_update_name
            .send_keys(
                Key::Backspace + Key::Backspace + Key::Backspace + Key::Backspace + "not main",
            )
            .await?;
        bus_update_save.click().await?;

        driver.wait_response("on-update-bus").await?;

        let mut names = Vec::new();

        for bus_item in driver.find_all(By::Css(".bus-name")).await? {
            names.push(bus_item.text().await?);
        }

        assert_eq!(names, vec!["not main"]);
        Ok(())
    })
    .await?;

    Ok(())
}
