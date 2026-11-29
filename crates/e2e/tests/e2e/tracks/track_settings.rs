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
    ] {
        driver.wait_count(gone, 0).await?;
    }
    driver
        .wait_count("[data-test='lane-menu-remove']", 1)
        .await?;

    driver.snapshot("lane-menu-thinned").await?;

    driver.find_one_by(SETTINGS).await?.click().await?;
    driver.wait_count(CONFIG_WINDOW, 1).await?;
    driver.wait_count(CONFIG_NAME, 1).await?;

    driver.snapshot("track-settings-page").await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn lane_menu_removal_confirms_and_keeps_library_recordings(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const REMOVE: &str = "[data-test='lane-menu-remove']";
    const CONFIRM: &str = "[data-test='lane-remove-confirm']";
    import_take(driver, session).await?;
    driver.close_window("[data-window='config']").await?;
    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.press_nth(REMOVE, 0).await?;
    driver.wait_count(CONFIRM, 1).await?;
    ensure!(
        driver
            .find_one_by("[data-test='confirm-cost']")
            .await?
            .text()
            .await?
            .contains("removes its take.")
    );
    driver.snapshot("lane-remove-confirm").await?;
    let panel = driver.find_one_by("[data-window='tracks']").await?;
    driver.set_style(&panel, "min-width", "0").await?;
    driver.set_style(&panel, "width", "320px").await?;
    driver
        .wait_until("tracks panel reaches narrow width", async || {
            Ok((panel.rect().await?.width - 320.0).abs() < 1.0)
        })
        .await?;
    driver.snapshot("lane-remove-confirm-narrow").await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(CONFIRM, 0).await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    driver.wait_count(TAKE, 1).await?;
    ensure!(driver.focused_test().await?.as_deref() == Some("lane-head"));
    driver.press_key_on(LANE_HEAD, "ContextMenu").await?;
    driver
        .find_one_by(REMOVE)
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver.wait_count(CONFIRM, 1).await?;
    driver
        .find_one_by(CONFIRM)
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver.wait_count(LANE_HEAD, 0).await?;
    driver.wait_count(TAKE, 0).await?;
    driver.open_window("toolbar-library").await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn lane_menu_removal_is_refused_if_recording_starts_after_confirmation(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const REMOVE: &str = "[data-test='lane-menu-remove']";
    const CONFIRM: &str = "[data-test='lane-remove-confirm']";
    one_lane(driver).await?;
    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.press_nth(REMOVE, 0).await?;
    driver.wait_count(CONFIRM, 1).await?;
    driver
        .in_new_tab("tracks", async || {
            driver.find_one_by(TRANSPORT_RECORD).await?.click().await?;
            driver.find_one_by(TRANSPORT_PLAY).await?.click().await?;
            driver
                .wait_count(&format!("{TAKE}.livemix-recording"), 1)
                .await?;
            Ok(())
        })
        .await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 1)
        .await?;
    driver.press_nth(CONFIRM, 0).await?;
    driver.wait_count("[data-test='toolbar-error']", 1).await?;
    ensure!(
        driver
            .find_one_by("[data-test='toolbar-error']")
            .await?
            .attr("title")
            .await?
            .contains("Stop its recording")
    );
    driver.wait_count(LANE_HEAD, 1).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 1)
        .await?;
    driver.snapshot("lane-remove-recording-refusal").await?;
    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver
        .wait_count("[data-test='lane-remove-recording']", 1)
        .await?;
    ensure!(
        driver
            .find_one_by(REMOVE)
            .await?
            .attr("aria-disabled")
            .await?
            == "true"
    );
    Ok(())
}

/// Rename in settings, then drag the lane; both changes survive a reload.
#[tracing::instrument(skip_all)]
pub async fn a_track_is_renamed_in_settings_and_reordered_by_dragging(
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

    driver.wait_count(MOVE_UP, 0).await?;
    driver.wait_count(MOVE_DOWN, 0).await?;
    for (width, label) in [("704px", "wide"), ("320px", "narrow")] {
        let panel = driver.find_one_by(CONFIG_WINDOW).await?;
        driver.set_style(&panel, "width", width).await?;
        driver
            .wait_count(
                "[data-window='config'] .livemix-form.livemix-narrow",
                usize::from(label == "narrow"),
            )
            .await?;
        driver
            .snapshot(&format!("track-settings-no-order-{label}"))
            .await?;
    }
    driver.close_window("[data-window='config']").await?;
    driver.wait_count(CONFIG_WINDOW, 0).await?;
    let lane_names = driver.find_all(By::Css(LANE_NAME)).await?;
    driver.drag_onto(&lane_names[0], &lane_names[1]).await?;
    driver
        .wait_until("the renamed lane to move second", async || {
            Ok(names(driver).await?.get(1).map(String::as_str) == Some("Kick"))
        })
        .await?;

    driver.reload().await?;
    driver.wait_window("tracks").await?;
    driver.wait_count(LANE_HEAD, 2).await?;

    let restored = names(driver).await?;
    ensure!(
        restored.get(1).map(String::as_str) == Some("Kick") && restored.first() == before.get(1),
        "the rename or the order did not reach the desk: {restored:?}"
    );

    Ok(())
}

/// **A track's audio layout starts as its strip's, and a switch away from it
/// sums down and spreads across rather than going silent.**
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
    driver.choose("config-track-audio-layout", "mono").await?;
    driver
        .wait_texts(
            "[data-test='track-mismatch-policy'] .livemix-active",
            ["Sum down", "Spread across"],
        )
        .await?;
    for (choice, label) in [("mono", "Mono"), ("none", "None"), ("stereo", "Stereo")] {
        driver.choose("config-track-audio-layout", choice).await?;
        driver.wait_texts(LAYOUT, [label]).await?;
        driver.reload().await?;
        driver.wait_count(CONFIG_WINDOW, 1).await?;
        driver.wait_texts(LAYOUT, [label]).await?;
    }
    let dock = driver.find_one_by(".livemix-window-dock-right").await?;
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

/// **A lane fits a mismatch until told not to, and only then warns that it
/// records nothing and greys its arm.**
#[tracing::instrument(skip_all)]
pub async fn one_mismatch_policy_follows_takes_taps_and_feeds(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const POLICY: &str = "[data-test='track-mismatch-policy']";
    const ACTIVE: &str = "[data-test='track-mismatch-policy'] .livemix-active";
    const SILENT: &str = "[data-test='lane-silent']";
    const ARM_DEAF: &str = "[data-test='arm'][aria-disabled='true']";
    import_take(driver, session).await?;
    set_kind(driver, "mono", "Mono").await?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.wait_count(POLICY, 2).await?;
    driver
        .wait_texts(ACTIVE, ["Spread across", "Sum down"])
        .await?;
    driver.wait_count("[data-test='arm']", 1).await?;
    driver.wait_count(SILENT, 0).await?;
    driver.wait_count(ARM_DEAF, 0).await?;
    driver
        .press_key_on("[data-test='feed-refuse']", "Enter")
        .await?;
    driver
        .wait_texts(ACTIVE, ["Don't record", "Don't play"])
        .await?;
    driver.wait_count(SILENT, 1).await?;
    driver.wait_count(ARM_DEAF, 1).await?;
    driver
        .wait_texts("[data-test='tap-fold']", ["Spread across"])
        .await?;
    driver
        .wait_texts("[data-test='feed-fold']", ["Sum down"])
        .await?;
    let format = driver
        .find_all_texts(&format!("{CONFIG_TRACK_FORMAT_AUDIO} .livemix-form-value"))
        .await?;
    ensure!(
        format.get(1).map(String::as_str) == Some("2"),
        "capture reading must show track stereo width: {format:?}"
    );
    let dock = driver.find_one_by(".livemix-window-dock-right").await?;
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
        .wait_texts(ACTIVE, ["Don't record", "Don't play"])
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
    driver
        .wait_count("menu [data-test='lane-source']", 1)
        .await?;
    driver
        .wait_count("menu [data-test='track-mismatch-policy']", 0)
        .await?;
    driver.close_menu().await?;
    driver
        .press_key_on("[data-test='tap-refuse']", "Enter")
        .await?;
    driver
        .wait_texts(ACTIVE, ["Don't record", "Don't play"])
        .await?;
    driver
        .press_key_on("[data-test='feed-fold']", "Enter")
        .await?;
    driver
        .wait_count(&format!("{ACTIVE}[data-test='feed-fold']"), 1)
        .await?;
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

/// Open the first lane's menu, where its routes are picked, putting down any
/// menu already standing.
async fn lane_menu(driver: &TestDriver) -> Result<()> {
    driver.close_menu().await?;
    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.wait_count(MENU_SOURCE, 1).await
}

/// **A lane's routes read the same in its menu and in its settings**: a
/// change to where it records from or plays back, and at which point, made
/// in either place shows in the other and outlives a reload. The lane head
/// keeps only its own presses, which still fit a head dragged to its
/// narrowest, and a lane is still reordered by dragging its name.
#[tracing::instrument(skip_all)]
pub async fn a_lanes_menu_routes_and_settings_agree(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const DEST: &str = "menu [data-test='track-playback-target']";
    const POINT: &str = "menu [data-test='track-playback-point']";
    const SOURCE: &str = "menu [data-test='lane-source']";
    const SOURCE_POINT: &str = "menu [data-test='lane-source-point']";

    one_lane(driver).await?;

    lane_menu(driver).await?;
    let source = driver.find_one_by(SOURCE).await?.text().await?;
    ensure!(
        driver
            .find_one_by(SOURCE)
            .await?
            .attr("aria-label")
            .await?
            .starts_with("Recording source:")
    );
    ensure!(
        driver
            .find_one_by(DEST)
            .await?
            .attr("aria-label")
            .await?
            .starts_with("Playback destination:")
    );
    driver.close_menu().await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;

    lane_menu(driver).await?;
    driver.choose("track-playback-point", "pre-fx").await?;
    driver.close_menu().await?;
    driver
        .wait_count(
            &format!("{CONFIG_TRACK_FEED_POINT}[data-point='pre-fx']"),
            1,
        )
        .await?;
    driver
        .wait_texts(CONFIG_TRACK_FEED, ["Recording source"])
        .await?;

    driver.choose("config-track-feed-point", "post").await?;
    lane_menu(driver).await?;
    driver
        .wait_count(&format!("{POINT}[data-point='post']"), 1)
        .await?;
    driver.choose("track-playback-target", "main").await?;
    driver.close_menu().await?;
    driver.wait_texts(CONFIG_TRACK_FEED, ["main"]).await?;

    driver.choose("config-track-feed", "tap").await?;
    lane_menu(driver).await?;
    driver.wait_texts(DEST, ["Recording source"]).await?;
    driver.wait_texts(SOURCE, [&source]).await?;
    driver.close_menu().await?;
    driver
        .wait_count(&format!("{CONFIG_TRACK_TAP}[data-point='pre']"), 1)
        .await?;

    driver.choose("config-track-tap", "pre-fx").await?;
    lane_menu(driver).await?;
    driver
        .wait_count(&format!("{SOURCE_POINT}[data-point='pre-fx']"), 1)
        .await?;
    driver.choose("lane-source-point", "post").await?;
    driver.close_menu().await?;
    driver
        .wait_count(&format!("{CONFIG_TRACK_TAP}[data-point='post']"), 1)
        .await?;

    driver.reload().await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    lane_menu(driver).await?;
    driver
        .wait_count(&format!("{SOURCE_POINT}[data-point='post']"), 1)
        .await?;
    driver.close_menu().await?;
    driver.close_window("[data-window='config']").await?;

    driver
        .find_one_by(HEAD_GRIP)
        .await?
        .drag_by(-200, 0)
        .await?;
    driver.drop_held().await?;
    driver
        .wait_until("minimum head width", async || {
            Ok((head_width(driver).await? - 160.0).abs() < 1.0)
        })
        .await?;
    let head = driver.find_one_by(LANE_HEAD).await?.rect().await?;
    let arm = driver
        .find_one_by("[data-test='lane-head'] [data-test='arm']")
        .await?
        .rect()
        .await?;
    ensure!(
        arm.x >= head.x
            && arm.x + arm.width <= head.x + head.width + 1.0
            && arm.y >= head.y
            && arm.y + arm.height <= head.y + head.height + 1.0,
        "the arm press overflows a head at its narrowest: {arm:?} in {head:?}"
    );
    driver.snapshot("header-minimum-width").await?;

    driver.press_nth("[data-test='add-track']", 0).await?;
    driver.press_nth("[data-test='track-pick-none']", 0).await?;
    driver.wait_count(LANE_HEAD, 2).await?;
    let before = names(driver).await?;
    let heads = driver.find_all(By::Css(LANE_HEAD)).await?;
    let handle = driver.find_nth("[data-test='lane-name']", 0).await?;
    let landing = driver.find_nth("[data-test='lane-name']", 1).await?;
    driver.native_drag_over(&handle, &landing).await?;
    driver
        .wait_count("[data-test='lane-head'].livemix-dragging", 1)
        .await?;
    driver
        .wait_count("[data-test='lane-head'].livemix-drop-target", 1)
        .await?;
    // geckodriver carries a native drag but emits no drop or dragend on
    // release. Verify its native start/target above, then exercise the drop.
    if e2e::harness::engine() == e2e::Engine::Firefox {
        driver.release_all_input().await?;
        driver.drag_onto(&heads[0], &heads[1]).await?;
    } else {
        driver.native_release().await?;
    }
    driver
        .wait_count("[data-test='lane-head'].livemix-dragging", 0)
        .await?;
    driver
        .wait_until("normal lane drag to reorder", async || {
            Ok(names(driver).await? == vec![before[1].clone(), before[0].clone()])
        })
        .await?;
    Ok(())
}

/// **A lane's recording source is picked in its settings the way its playback
/// destination is**, and the lane menu carries the same picker whatever the
/// lane is called: a pick on either shows on both, and only strips are offered,
/// never a fallback.
#[tracing::instrument(skip_all)]
pub async fn a_lanes_source_is_picked_alike_in_settings_and_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SOURCE: &str = "menu [data-test='lane-source']";

    async fn source(driver: &TestDriver) -> Result<String> {
        lane_menu(driver).await?;
        let text = driver.find_one_by(SOURCE).await?.text().await?;
        driver.close_menu().await?;
        Ok(text)
    }
    const CONFIG_SOURCE: &str = "[data-test='config-track-source']";
    const OFFERED: &str = "menu [data-test='select-option']";

    one_lane(driver).await?;
    let first = source(driver).await?;
    driver.wait_texts(LANE_NAME, [&first]).await?;

    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver
        .wait_count("[data-window='config'] .livemix-route-picker", 2)
        .await?;
    lane_menu(driver).await?;
    driver.wait_count("menu .livemix-route-picker", 2).await?;
    driver.close_menu().await?;
    driver.wait_texts(CONFIG_SOURCE, [&first]).await?;

    driver.press_nth(CONFIG_SOURCE, 0).await?;
    driver
        .wait_until("the source picker to open", async || {
            Ok(!driver.find_all(By::Css(OFFERED)).await?.is_empty())
        })
        .await?;
    let offered = driver.find_all_attrs(OFFERED, "data-choice").await?;
    ensure!(
        offered.contains(&first) && !offered.iter().any(|choice| choice == "tap"),
        "the source picker offers {offered:?}"
    );
    let Some(second) = offered
        .iter()
        .find(|choice| **choice != first && choice.as_str() != "main")
        .cloned()
    else {
        bail!("no second input among {offered:?}");
    };
    driver.press_key(Key::Escape).await?;

    driver.choose("config-track-source", &second).await?;
    driver.wait_texts(LANE_NAME, [&second]).await?;
    ensure!(source(driver).await? == second);

    let field = driver.find_one_by(CONFIG_NAME).await?;
    field.clear().await?;
    field.send_keys("Kick\u{e007}").await?;
    driver.wait_texts(LANE_NAME, ["Kick"]).await?;
    lane_menu(driver).await?;
    driver.wait_texts(SOURCE, [&second]).await?;
    ensure!(
        driver
            .find_one_by(SOURCE)
            .await?
            .attr("aria-label")
            .await?
            .starts_with("Recording source:")
    );

    driver.choose("lane-source", &first).await?;
    driver.close_menu().await?;
    driver.wait_texts(CONFIG_SOURCE, [&first]).await?;

    driver.reload().await?;
    driver.wait_count(LANE_HEAD, 1).await?;
    lane_menu(driver).await?;
    driver.wait_texts(SOURCE, [&first]).await?;
    Ok(())
}

/// Everything a lane head draws that has to be seen whole to be read or used.
const HEAD_PARTS: &str =
    "[data-test='lane-head'] :is(.livemix-tracks-title, button, block, rotary)";

/// **A lane head only draws what fits in it (compact heights).** Every height
/// either side of where the head changes what it shows across the compact
/// boundaries, at the narrowest head there is, keeps its controls inside the
/// head rather than clipped by its bottom edge, survives a reload, and keeps
/// what the head puts away in the lane menu.
#[tracing::instrument(skip_all)]
pub async fn compact_lane_controls_fit_across_height_boundaries(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    assert_lane_controls_fit_at_heights(driver, &[48, 67, 68, 83, 84, 87, 88]).await?;

    driver.reload().await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    ensure!(
        (lane_height(driver).await? - 88.0).abs() < 1.0,
        "the lane height did not survive a reload"
    );

    driver.wait_count("[data-test='lane-source']", 0).await?;
    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.wait_count(MENU_SOURCE, 1).await?;

    Ok(())
}

/// **A lane head only draws what fits in it (taller height boundaries).**
/// Companion to [`compact_lane_controls_fit_across_height_boundaries`] covering
/// the upper height thresholds so neither test approaches the per-test timeout.
#[tracing::instrument(skip_all)]
pub async fn tall_lane_controls_fit_across_height_boundaries(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    assert_lane_controls_fit_at_heights(driver, &[89, 107, 108, 109, 143, 144, 145]).await
}

async fn assert_lane_controls_fit_at_heights(
    driver: &mut TestDriver,
    heights: &[i64],
) -> Result<()> {
    one_lane(driver).await?;

    driver
        .find_one_by(HEAD_GRIP)
        .await?
        .drag_by(-200, 0)
        .await?;
    driver.drop_held().await?;

    let mut clipped = Vec::new();

    for &height in heights {
        set_lane_height(driver, height).await?;

        let head = driver.find_one_by(LANE_HEAD).await?.rect().await?;

        for part in driver.find_all(By::Css(HEAD_PARTS)).await? {
            let rect = part.rect().await?;

            if rect.x < head.x - 0.5
                || rect.y < head.y - 0.5
                || rect.x + rect.width > head.x + head.width + 0.5
                || rect.y + rect.height > head.y + head.height + 0.5
            {
                let name = match part.attr("data-test").await? {
                    name if name.is_empty() => part.attr("class").await?,
                    name => name,
                };
                clipped.push(format!(
                    "{height}px: {name} ends at {:.2}x{:.2}, head at {:.2}x{:.2}",
                    rect.x + rect.width - head.x,
                    rect.y + rect.height - head.y,
                    head.width,
                    head.height,
                ));
            }
        }
    }

    ensure!(clipped.is_empty(), "clipped by the lane head: {clipped:#?}");
    Ok(())
}

/// Drag the lane's grip directly from its current height to `height`.
async fn set_lane_height(driver: &TestDriver, height: i64) -> Result<()> {
    let current = lane_height(driver).await?.round() as i64;
    let delta = height - current;

    if delta != 0 {
        driver
            .find_one_by(LANE_GRIP)
            .await?
            .drag_by(0, delta)
            .await?;
        driver.drop_held().await?;
    }

    driver
        .wait_until("the lane to reach the height asked for", async || {
            Ok((lane_height(driver).await? - height as f64).abs() < 1.0)
        })
        .await
}
