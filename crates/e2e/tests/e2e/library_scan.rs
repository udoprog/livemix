//! The Library finding recordings in the takes folder that it has no record of.

use e2e::prelude::*;

const LIBRARY_ENTRY: &str = "toolbar-library";
const LIBRARY_WINDOW: &str = "[data-window='library']";
const LIBRARY_ROW: &str = "[data-test='library-row']";
const SCAN: &str = "[data-test='library-scan']";
const SCAN_RUNNING: &str = "[data-test='library-scan'][aria-busy='true']";

/// **A file dropped into the takes folder by hand is found on Refresh**, and
/// the look is seen going while it runs: the read of the file is held, so the
/// count stands at none of one until it is let through, and then the file is
/// a row of the Library and the activity area says what was found.
#[tracing::instrument(skip_all)]
pub async fn a_recording_dropped_into_the_takes_folder_is_found_on_refresh(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count("[data-test='library-none']", 1).await?;
    driver.wait_count(SCAN, 0).await?;

    let path = session.put_take("dropped in.wav", 44_100, 4_410)?;
    let gate = session.storage().hold_reads(&path, 0);

    driver.open_library_file_menu().await?;
    driver.press_nth("[data-test='library-refresh']", 0).await?;

    driver.open_library_activity().await?;
    driver.wait_count(SCAN_RUNNING, 1).await?;
    driver
        .wait_until(format_args!("the look to count the file"), async || {
            let text = driver.find_one_by(SCAN).await?.text().await?;
            Ok(text.contains("0 of 1"))
        })
        .await?;
    driver.wait_count(LIBRARY_ROW, 0).await?;

    gate.allow_through(u64::MAX);
    drop(gate);

    driver.wait_count(SCAN_RUNNING, 0).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;

    let said = driver.find_one_by(SCAN).await?.text().await?;
    ensure!(
        said.contains("Found one recording"),
        "the activity area does not say what the look found: {said:?}"
    );

    let row = driver.find_one_by(LIBRARY_ROW).await?.text().await?;
    ensure!(
        row.contains("dropped in"),
        "the row is not named for the file it was found as: {row:?}"
    );

    driver
        .press_nth("[data-test='library-activity-dismiss']", 0)
        .await?;
    driver.wait_count(SCAN, 0).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;

    Ok(())
}

/// **A recording the desk wrote reads as its strip and when it was started**:
/// its row, its search result and its line in the Activity menu name the strip
/// and a readable date, never the file's stamp and identifier; an older file
/// with its tap in the name reads with the tap; and one somebody renamed keeps
/// the name it was given.
#[tracing::instrument(skip_all)]
pub async fn an_unnamed_recording_reads_as_its_strip_and_start(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TITLE: &str = "[data-test='library-recording-title']";
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];

    let vocals = api::RecordingId::random();
    let discord = api::RecordingId::random();
    let path = session.put_take(
        &format!("20260921T052646-{vocals}-Vocals.wav"),
        44_100,
        4_410,
    )?;
    session.put_take(
        &format!("20260922T163901-{discord}-to discord at Post-fader + FX.wav"),
        44_100,
        4_410,
    )?;

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver
        .library_file_command("[data-test='library-refresh']")
        .await?;
    driver.wait_count(LIBRARY_ROW, 2).await?;

    let when = async |epoch_ms: u64| -> Result<String> {
        let [month, day, hour, minute] = driver.local_clock(epoch_ms).await?;
        let month = MONTHS[month as usize - 1];
        Ok(format!("{month} {day} {hour:02}:{minute:02}"))
    };
    let vocals_name = format!("Vocals, {}", when(1_789_968_406_000).await?);
    let discord_name = format!(
        "to discord, Post-fader + FX, {}",
        when(1_790_095_141_000).await?
    );

    let row = |id: api::RecordingId| format!("[data-recording-id='{id}'] {TITLE}");
    driver
        .wait_texts(&row(vocals), [vocals_name.as_str()])
        .await?;
    driver
        .wait_texts(&row(discord), [discord_name.as_str()])
        .await?;

    driver
        .find_one_by("[data-test='library-folder-search']")
        .await?
        .send_keys("Vocals")
        .await?;
    driver
        .wait_texts(
            "[data-test='library-content-match'] .explorer-match-name",
            [vocals_name.as_str()],
        )
        .await?;
    driver
        .find_one_by("[data-test='library-folder-search-clear']")
        .await?
        .click()
        .await?;

    let gate = session.storage().hold_reads(&path, 0);
    driver
        .find_one_by(&format!(
            "[data-test='library-row'][data-recording-id='{vocals}']"
        ))
        .await?
        .context_click()
        .await?;
    driver
        .press_nth("menu [data-test='library-menu-check']", 0)
        .await?;
    driver.close_menu().await?;
    driver.open_library_activity().await?;
    driver
        .wait_texts(
            "[data-test='library-activity-operation'] .library-activity-subject",
            [vocals_name.as_str()],
        )
        .await?;
    gate.allow_through(u64::MAX);
    drop(gate);
    driver
        .wait_count("[data-test='library-activity-operation']", 0)
        .await?;
    driver.close_menu().await?;

    // The check syncs the recording again, and that sync carries no name.
    driver
        .wait_texts(&row(vocals), [vocals_name.as_str()])
        .await?;

    let index = driver
        .rendered_texts(TITLE)
        .await?
        .iter()
        .position(|title| *title == discord_name)
        .context("the older recording's row")?;
    driver.library_rename(index, "Chorus").await?;
    driver
        .library_file_command("[data-test='library-refresh']")
        .await?;
    driver.wait_count(LIBRARY_ROW, 2).await?;
    driver.wait_texts(&row(discord), ["Chorus"]).await?;

    Ok(())
}
