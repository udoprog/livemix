use e2e::prelude::*;

#[tokio::test]
async fn rename_bus() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.navigate_to("page-buses", "Buses").await?;

        let names = driver.find_all_texts(".bus-name").await?;
        assert_eq!(names, ["main"]);

        let bus_name = driver.find_one_by(".bus-name").await?;
        bus_name.click().await?;

        let input_name = driver.find_one_by(".bus-update input[type=text]").await?;
        let save = driver.find_one_by(".bus-update-save").await?;

        input_name.clear().await?;
        input_name.send_keys("not main").await?;
        save.click().await?;

        driver.wait_trigger("UpdateBus").await?;

        let names = driver.find_all_texts(".bus-name").await?;
        assert_eq!(names, ["not main"]);
        Ok(())
    })
    .await?;

    Ok(())
}

#[tokio::test]
async fn delete_bus() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.navigate_to("page-buses", "Buses").await?;

        let names = driver.find_all_texts(".bus-name").await?;
        assert_eq!(names, ["main"]);

        let bus_name = driver.find_one_by(".bus-name").await?;
        bus_name.click().await?;

        let input_name = driver.find_one_by(".bus-update input[type=text]").await?;
        let save = driver.find_one_by(".bus-update-save").await?;

        input_name.clear().await?;
        input_name.send_keys("not main").await?;
        save.click().await?;

        driver.wait_trigger("UpdateBus").await?;

        let names = driver.find_all_texts(".bus-name").await?;
        assert_eq!(names, ["not main"]);
        Ok(())
    })
    .await?;

    Ok(())
}
