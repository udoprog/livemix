use super::*;

/// The lane menu's own way into the settings page, and what used to be there
/// directly.
const SETTINGS: &str = "[data-test='lane-menu-settings']";
const CONFIG_WINDOW: &str = "[data-window='config']";
const CONFIG_NAME: &str = "[data-window='config'] [data-test='config-name']";
const MOVE_UP: &str = "[data-window='config'] [data-test='config-track-move-up']";
const MOVE_DOWN: &str = "[data-window='config'] [data-test='config-track-move-down']";

async fn names(driver: &TestDriver) -> Result<Vec<String>> {
    let mut names = Vec::new();

    for field in driver.find_all(By::Css("[data-test='lane-name']")).await? {
        names.push(field.text().await?);
    }

    Ok(names)
}

/// **Most of the lane's context menu moved to its own settings page**, leaving
/// a single row there to reach it.
#[tracing::instrument(skip_all)]
pub async fn most_of_the_lane_menu_moved_to_its_settings_page(
    driver: &mut TestDriver,
    _session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;

    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.wait_count(SETTINGS, 1).await?;

    for gone in [
        "[data-test='lane-menu-name']",
        "[data-test='lane-menu-colour']",
        "[data-test='lane-menu-up']",
        "[data-test='lane-menu-down']",
        "[data-test='lane-menu-remove']",
    ] {
        driver.wait_count(gone, 0).await?;
    }

    driver.snapshot("lane-menu-thinned").await?;

    driver.find_one_by(SETTINGS).await?.click().await?;
    driver.wait_count(CONFIG_WINDOW, 1).await?;
    driver.wait_count(CONFIG_NAME, 1).await?;

    driver.snapshot("track-settings-page").await?;

    Ok(())
}

/// **A track is renamed and put in order from its own settings page.**
#[tracing::instrument(skip_all)]
pub async fn a_track_is_renamed_and_reordered_from_its_settings(
    driver: &mut TestDriver,
    _session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;

    driver
        .find_one_by("[data-test='add-track']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='track-pick-none']")
        .await?
        .click()
        .await?;
    driver.wait_count(LANE_HEAD, 2).await?;

    let before = names(driver).await?;

    driver
        .find_all(By::Css(LANE_HEAD))
        .await?
        .into_iter()
        .next()
        .context("no lane head to open settings on")?
        .context_click()
        .await?;
    driver.find_one_by(SETTINGS).await?.click().await?;
    driver.wait_count(CONFIG_WINDOW, 1).await?;

    let field = driver.find_one_by(CONFIG_NAME).await?;
    field.clear().await?;
    field.send_keys("Kick\u{e007}").await?;

    driver
        .wait_until("the renamed lane's head to read the new name", async || {
            Ok(names(driver).await?.first().map(String::as_str) == Some("Kick"))
        })
        .await?;

    driver.press_nth(MOVE_DOWN, 0).await?;
    driver
        .wait_until("the renamed lane to move second", async || {
            Ok(names(driver).await?.get(1).map(String::as_str) == Some("Kick"))
        })
        .await?;

    driver.press_nth(MOVE_UP, 0).await?;
    driver
        .wait_until("the renamed lane to move back first", async || {
            Ok(names(driver).await?.first().map(String::as_str) == Some("Kick"))
        })
        .await?;

    driver.close_menu().await?;
    driver.reload().await?;
    driver.wait_window("tracks").await?;
    driver.wait_count(LANE_HEAD, 2).await?;

    let restored = names(driver).await?;
    ensure!(
        restored.first().map(String::as_str) == Some("Kick") && restored.get(1) == before.get(1),
        "the rename or the order did not reach the desk: {restored:?}"
    );

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn track_audio_layout_is_changeable_and_survives_reload(
    driver: &mut TestDriver,
    _session: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;
    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.find_one_by(SETTINGS).await?.click().await?;
    const LAYOUT: &str = "[data-test='config-track-audio-layout']";
    driver.wait_texts(LAYOUT, ["Stereo"]).await?;
    for (choice, label) in [("mono", "Mono"), ("none", "None"), ("stereo", "Stereo")] {
        driver.choose("config-track-audio-layout", choice).await?;
        driver.wait_texts(LAYOUT, [label]).await?;
        driver.reload().await?;
        driver.wait_count(CONFIG_WINDOW, 1).await?;
        driver.wait_texts(LAYOUT, [label]).await?;
    }
    let dock = driver.find_one_by(".window-dock-right").await?;
    driver.set_style(&dock, "flex", "0 0 560px").await?;
    driver.set_style(&dock, "width", "560px").await?;
    driver.snapshot("track-audio-layout-wide").await?;
    driver.set_style(&dock, "flex", "0 0 320px").await?;
    driver.set_style(&dock, "width", "320px").await?;
    driver.choose("config-track-audio-layout", "mono").await?;
    driver.wait_texts(LAYOUT, ["Mono"]).await?;
    driver.snapshot("track-audio-layout-narrow").await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn one_mismatch_policy_follows_takes_taps_and_feeds(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const POLICY: &str = "[data-test='track-mismatch-policy']";
    const ACTIVE: &str = "[data-test='track-mismatch-policy'] block.active";
    import_take(driver, session).await?;
    set_kind(driver, "mono", "Mono").await?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.wait_count(POLICY, 2).await?;
    driver
        .wait_texts(ACTIVE, ["Don't play", "Don't play"])
        .await?;
    driver
        .wait_texts("[data-test='tap-fold']", ["Spread across"])
        .await?;
    driver
        .wait_texts("[data-test='feed-fold']", ["Sum down"])
        .await?;
    let format = driver
        .find_all_texts(&format!("{CONFIG_TRACK_FORMAT_AUDIO} .form-value"))
        .await?;
    ensure!(
        format.get(1).map(String::as_str) == Some("2"),
        "capture reading must show track stereo width: {format:?}"
    );
    let dock = driver.find_one_by(".window-dock-right").await?;
    for (width, shot) in [
        ("560px", "track-mismatch-settings-wide"),
        ("320px", "track-mismatch-settings-narrow"),
    ] {
        driver
            .set_style(&dock, "flex", &format!("0 0 {width}"))
            .await?;
        driver.set_style(&dock, "width", width).await?;
        driver
            .wait_until("track settings to finish resizing", async || {
                let window = driver.find_one_by(CONFIG_WINDOW).await?.rect().await?;
                let picker = driver
                    .find_one_by("[data-test='config-track-audio-layout']")
                    .await?
                    .rect()
                    .await?;
                Ok(picker.x >= window.x && picker.x + picker.width <= window.x + window.width)
            })
            .await?;
        driver
            .find_one_by("[data-test='feed-fold']")
            .await?
            .scroll_into_view()
            .await?;
        driver.snapshot(shot).await?;
    }
    driver
        .press_key_on("[data-test='tap-fold']", "Enter")
        .await?;
    driver
        .wait_texts(ACTIVE, ["Spread across", "Sum down"])
        .await?;
    driver
        .press_key_on("[data-test='feed-refuse']", "Enter")
        .await?;
    driver
        .wait_texts(ACTIVE, ["Don't play", "Don't play"])
        .await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(POLICY, 3).await?;
    driver
        .wait_texts("[data-test='take-fold']", ["Spread across"])
        .await?;
    driver.snapshot("track-mismatch-take-menu").await?;
    driver.press_nth("[data-test='take-fold']", 0).await?;
    driver.wait_count(POLICY, 2).await?;
    driver
        .wait_texts(ACTIVE, ["Spread across", "Sum down"])
        .await?;
    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.wait_count(POLICY, 4).await?;
    driver
        .wait_count(&format!("{ACTIVE}[data-test='tap-fold']"), 2)
        .await?;
    driver.snapshot("track-mismatch-header-menu").await?;
    driver.press_nth("menu [data-test='tap-refuse']", 0).await?;
    driver
        .wait_texts(
            ACTIVE,
            ["Don't play", "Don't play", "Don't play", "Don't play"],
        )
        .await?;
    driver.press_nth("menu [data-test='feed-fold']", 0).await?;
    driver
        .wait_count(&format!("{ACTIVE}[data-test='feed-fold']"), 2)
        .await?;
    driver.close_menu().await?;
    driver.reload().await?;
    driver.wait_count(POLICY, 2).await?;
    driver
        .wait_texts(ACTIVE, ["Spread across", "Sum down"])
        .await?;
    driver.choose("config-track-audio-layout", "mono").await?;
    driver.wait_count(POLICY, 0).await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count("[data-test='take-fold']", 0).await?;
    driver.close_menu().await?;
    driver.choose("config-track-audio-layout", "none").await?;
    driver.wait_count(POLICY, 0).await?;
    driver.wait_count(CONFIG_TRACK_FORMAT_AUDIO, 0).await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count("[data-test='take-fold']", 0).await?;
    driver.close_menu().await?;
    driver.choose("config-track-audio-layout", "stereo").await?;
    driver.wait_count(POLICY, 2).await?;
    set_kind(driver, "none", "None").await?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.wait_count(POLICY, 0).await?;
    Ok(())
}
