//! What the Library calls a recording.

use e2e::prelude::*;

const LIBRARY_ENTRY: &str = "toolbar-library";
const LIBRARY_WINDOW: &str = "[data-window='library']";
const LIBRARY_ROW: &str = "[data-test='library-row']";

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

    let vocals = api::RecordingId::random();
    let discord = api::RecordingId::random();
    session.add_take_as(
        vocals,
        &format!("20260921T052646-{vocals}-Vocals"),
        "",
        1_789_968_406_000,
        44_100,
        4_410,
    )?;
    session.add_take_as(
        discord,
        &format!("20260922T163901-{discord}-to discord at Post-fader + FX"),
        "",
        1_790_095_141_000,
        44_100,
        4_410,
    )?;
    let path = session.take_path(vocals);

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count(LIBRARY_ROW, 2).await?;

    // Both moments are in September 2026 in every zone, and a zone moves the
    // clock by whole minutes, so the year and the seconds are the epoch's own.
    let when = async |epoch_ms: u64| -> Result<String> {
        let [month, day, hour, minute] = driver.local_clock(epoch_ms).await?;
        let second = epoch_ms / 1000 % 60;
        Ok(format!(
            "2026-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
        ))
    };
    let vocals_name = format!("Vocals - {}", when(1_789_968_406_000).await?);
    let discord_name = format!(
        "to discord - Post-fader + FX - {}",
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
            "[data-test='library-content-match'] .livemix-explorer-match-name",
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
            "[data-test='library-activity-operation'] .livemix-library-activity-subject",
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
    driver.wait_count(LIBRARY_ROW, 2).await?;
    driver.wait_texts(&row(discord), ["Chorus"]).await?;

    Ok(())
}
