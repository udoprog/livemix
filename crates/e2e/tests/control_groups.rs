use e2e::prelude::*;

#[tokio::test]
#[tracing::instrument]
async fn bus_control_groups() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.navigate_to("page-buses", "Buses").await?;

        let create_bus = driver.find_one_by_text("+bus").await?;
        create_bus.click().await?;

        let name = driver.find_one_by_xpath("//input[@type='text']").await?;
        let save = driver.find_one_by_xpath("//span[text()='Save']").await?;

        name.clear().await?;
        name.send_keys("stream").await?;
        save.click().await?;

        driver.wait_trigger("AddBus").await?;

        let names = driver.find_all_texts(".bus-name").await?;
        assert_eq!(names, ["main", "bus1stream"]);
        Ok(())
    })
    .await?;

    Ok(())
}
