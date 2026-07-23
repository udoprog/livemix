use e2e::prelude::*;

#[tokio::test]
#[tracing::instrument]
async fn rename_bus() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.navigate_to("page-buses", "Buses").await?;

        let names = driver.find_all_texts("span.bus-name").await?;
        assert_eq!(names, ["main"]);

        let bus_name = driver.find_one_by("span.bus-name").await?;
        bus_name.click().await?;

        let input_name = driver.find_one_by_xpath("//input[@type='text']").await?;
        let save = driver.find_one_by_xpath("//span[text() = 'Save']").await?;

        input_name.clear().await?;
        input_name.send_keys("not main").await?;
        save.click().await?;

        driver.wait_trigger("UpdateBus").await?;

        let names = driver.find_all_texts("span.bus-name").await?;
        assert_eq!(names, ["mainnot main"]);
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
        driver.navigate_to("page-buses", "Buses").await?;

        let names = driver.find_all_texts("span.bus-name").await?;
        assert_eq!(names, ["main"]);

        let remove = driver.find_one_by_text("Remove").await?;
        remove.click().await?;

        let confirm = driver.find_one_by(".btn[title='Confirm']").await?;
        confirm.click().await?;

        driver.wait_trigger("RemoveBus").await?;

        let names = driver.find_all_texts("span.bus-name").await?;
        assert!(names.is_empty());
        Ok(())
    })
    .await?;

    Ok(())
}
