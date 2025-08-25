use e2e::prelude::*;

#[tokio::test]
async fn bus_control_groups() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.navigate_to("page-buses", "Buses").await?;

        let create_bus = driver.find_one_by_text("+bus").await?;
        create_bus.click().await?;

        let bus_name = driver.find_one_by(".bus-update input[type='text']").await?;
        let bus_save = driver.find_one_by(".bus-update-save").await?;

        bus_name.clear().await?;
        bus_name.send_keys("TEST BUS 1").await?;
        bus_save.click().await?;

        driver.wait_trigger("on-add-bus").await?;
        Ok(())
    })
    .await?;

    Ok(())
}
