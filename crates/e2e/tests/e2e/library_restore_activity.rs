use e2e::prelude::*;
use livemix::Storage;
use std::path::Path;

#[tracing::instrument(skip_all)]
pub async fn every_restore_identity_has_activity_through_reconnect_and_batch_completion(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const ROW: &str = "[data-test='library-removed-row']";
    const ACTIVITY: &str = "[data-test='library-activity-operation']";
    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-library").await?;
    let linked = session.write_wav("linked.wav", 48_000, 64)?;
    driver.library_import(&linked.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    let linked = driver
        .find_one_by("[data-test='library-row']")
        .await?
        .attr("data-file")
        .await?;
    let root = Path::new(livemix::testing::TRACKS);
    let linked_path = root.join("removed").join(&linked);
    session
        .storage()
        .rename(&root.join(&linked), &linked_path)?;
    let valid_stem = format!("20260101T000000-{}.wav", api::RecordingId::random());
    let mut paths = vec![linked_path];
    for file in [&valid_stem, "plain-success.wav", "plain-failure.wav"] {
        paths.push(session.put_take(&format!("removed/{file}"), 48_000, 64)?);
    }
    let gates: Vec<_> = paths
        .iter()
        .map(|path| session.storage().hold_reads(path, 0))
        .collect();
    driver
        .library_file_command("[data-test='library-removed-open']")
        .await?;
    driver.wait_count(ROW, 4).await?;
    driver
        .press_nth("[data-test='library-removed-name']", 0)
        .await?;
    for index in 1..4 {
        driver
            .find_nth("[data-test='library-removed-name']", index)
            .await?
            .extend_click()
            .await?;
    }
    driver.wait_count(&format!("{ROW}.selected"), 4).await?;
    driver
        .press_nth("[data-test='library-removed-restore']", 0)
        .await?;
    driver.open_library_activity().await?;
    driver
        .wait_count(&format!("{ACTIVITY}[aria-busy='true']"), 4)
        .await?;
    driver
        .wait_count(&format!("{ACTIVITY} progress[value]"), 0)
        .await?;
    let labels = driver
        .find_all(By::Css(&format!("{ACTIVITY} .library-activity-text")))
        .await?;
    let mut text = String::new();
    for label in labels {
        text.push_str(&label.text().await?);
    }
    for name in [&valid_stem, "plain-success.wav", "plain-failure.wav"] {
        ensure!(
            text.contains(name),
            "restore activity lost its filename: {text}"
        );
    }
    driver.snapshot("restore-activity-running").await?;
    driver.reload().await?;
    driver.wait_window("library").await?;
    driver.open_library_activity().await?;
    driver
        .wait_count(&format!("{ACTIVITY}[aria-busy='true']"), 4)
        .await?;
    driver
        .wait_count(&format!("{ACTIVITY} progress[value]"), 0)
        .await?;
    gates[3].fail();
    for gate in gates.iter().take(3) {
        gate.allow_through(u64::MAX);
    }
    driver
        .wait_count(&format!("{ACTIVITY}[aria-busy='true']"), 0)
        .await?;
    driver.wait_count(&format!("{ACTIVITY}.danger"), 1).await?;
    ensure!(
        driver
            .find_one_by(ACTIVITY)
            .await?
            .text()
            .await?
            .contains("plain-failure.wav")
    );
    driver.snapshot("restore-activity-failed").await?;
    driver.close_menu().await?;
    driver.wait_count("[data-test='library-row']", 3).await?;
    driver.expand_library_recordings().await?;
    for index in 0..3 {
        driver
            .press_nth("[data-test='library-history-toggle']", index)
            .await?;
    }
    driver
        .wait_count("[data-test='library-history-action']", 3)
        .await?;
    driver
        .wait_texts(
            "[data-test='library-history-action']",
            ["Restored", "Restored", "Restored"],
        )
        .await?;
    Ok(())
}
