//! The Library's Removed view: restoring removed recordings, and deleting
//! them from the disk, where Settings used to do it.

use std::path::Path;

use e2e::prelude::*;
use livemix::Storage;

const LIBRARY_ENTRY: &str = "toolbar-library";
const LIBRARY_WINDOW: &str = "[data-window='library']";
const LIBRARY_ROW: &str = "[data-test='library-row']";
const REMOVED_OPEN: &str = "[data-test='library-removed-open']";
const REMOVED_ROW: &str = "[data-test='library-removed-row']";
const REMOVED_NONE: &str = "[data-test='library-removed-none']";
const CONFIRM: &str = "[data-test='library-removed-confirm']";

/// A set-aside take returns to the Library without changing the timeline.
#[tracing::instrument(skip_all)]
pub async fn a_set_aside_take_returns_to_the_library_without_adding_a_lane(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_ROW, 1).await?;
    driver.snapshot("library-trash-populated").await?;

    let name = driver
        .find_one_by("[data-test='library-removed-name']")
        .await?;
    let path = name.attr("title").await?;
    ensure!(
        path.starts_with('/') && path.ends_with(&format!("/removed/{}", Session::RETIRED)),
        "the row does not say where the file is: {path:?}"
    );

    driver.capture_clipboard().await?;
    driver
        .press_nth("[data-test='library-removed-copy-path']", 0)
        .await?;
    driver.wait_copied(&path).await?;

    driver
        .press_nth("[data-test='library-removed-restore']", 0)
        .await?;
    driver.wait_count(REMOVED_ROW, 0).await?;
    driver.wait_count(REMOVED_NONE, 1).await?;

    driver
        .press_nth("[data-test='library-removed-back']", 0)
        .await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.open_window("toolbar-tracks").await?;
    driver.wait_count("[data-test='lane-head']", 0).await?;
    driver.wait_count("[data-test='take']", 0).await?;
    driver.reload().await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.wait_count("[data-test='lane-head']", 0).await?;
    driver.wait_count("[data-test='take']", 0).await?;

    Ok(())
}

/// **Delete from disk works from a recording's own menu and from Removed**:
/// a recording goes straight from the Library to deleted once confirmed, and
/// removed ones picked together are deleted together, their files gone from
/// the takes folder.
#[tracing::instrument(skip_all)]
pub async fn recordings_are_deleted_from_the_disk_from_the_library(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let takes = Path::new(livemix::testing::TRACKS);

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    for name in ["one.wav", "two.wav", "three.wav"] {
        session.put_take(name, 44_100, 441)?;
    }

    driver.open_library_file_menu().await?;
    driver.press_nth("[data-test='library-refresh']", 0).await?;
    driver.wait_count(LIBRARY_ROW, 3).await?;

    let row = |name: &str| format!("{LIBRARY_ROW}[data-file='{name}']");

    driver
        .press_nth(&format!("{} [data-test='library-menu']", row("one.wav")), 0)
        .await?;
    driver.press_nth("[data-test='library-delete']", 0).await?;
    driver
        .press_nth("[data-test='library-delete-confirm']", 0)
        .await?;
    driver.wait_count(LIBRARY_ROW, 2).await?;
    driver
        .wait_until("the first file to be deleted", async || {
            Ok(!session.storage().exists(&takes.join("one.wav")))
        })
        .await?;

    for name in ["two.wav", "three.wav"] {
        driver
            .press_nth(&format!("{} [data-test='library-menu']", row(name)), 0)
            .await?;
        driver.press_nth("[data-test='library-remove']", 0).await?;
        driver
            .press_nth("[data-test='library-remove-confirm']", 0)
            .await?;
    }

    driver.wait_count(LIBRARY_ROW, 0).await?;
    ensure!(
        session.storage().exists(&takes.join("two.wav")),
        "removing a recording took its file off the disk"
    );

    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_ROW, 2).await?;

    driver
        .press_nth("[data-test='library-removed-name']", 0)
        .await?;
    let second = driver
        .find_nth("[data-test='library-removed-name']", 1)
        .await?;
    second.extend_click().await?;
    driver
        .wait_count(&format!("{REMOVED_ROW}.selected"), 2)
        .await?;

    driver
        .press_nth("[data-test='library-removed-delete']", 0)
        .await?;
    driver.wait_count(CONFIRM, 1).await?;
    driver.press_nth(CONFIRM, 0).await?;

    driver.wait_count(REMOVED_ROW, 0).await?;
    driver
        .wait_until("both removed files to be deleted", async || {
            let disk = session.storage();
            Ok(!disk.exists(&takes.join("two.wav")) && !disk.exists(&takes.join("three.wav")))
        })
        .await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn trash_from_file_keeps_single_delete_and_empty_actions(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    for name in ["single.wav", "empty.wav"] {
        session.put_take(name, 44_100, 441)?;
    }
    driver
        .library_file_command("[data-test='library-refresh']")
        .await?;
    driver.wait_count(LIBRARY_ROW, 2).await?;
    for _ in 0..2 {
        driver.press_nth("[data-test='library-menu']", 0).await?;
        driver.press_nth("[data-test='library-remove']", 0).await?;
        driver
            .press_nth("[data-test='library-remove-confirm']", 0)
            .await?;
    }
    driver.wait_count(LIBRARY_ROW, 0).await?;
    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_ROW, 2).await?;
    driver
        .find_one_by("[data-file='single.wav'] [data-test='library-removed-delete']")
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver.wait_count(CONFIRM, 1).await?;
    driver
        .find_one_by(CONFIRM)
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver.wait_count(REMOVED_ROW, 1).await?;
    driver
        .press_nth("[data-test='library-removed-empty']", 0)
        .await?;
    driver.wait_count(CONFIRM, 1).await?;
    driver.press_key_on(CONFIRM, "Escape").await?;
    driver.wait_count(CONFIRM, 0).await?;
    driver.wait_count(REMOVED_ROW, 1).await?;
    driver
        .find_one_by("[data-test='library-removed-empty']")
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver.wait_count(CONFIRM, 1).await?;
    driver.press_nth(CONFIRM, 0).await?;
    driver.wait_count(REMOVED_NONE, 1).await?;
    for name in ["single.wav", "empty.wav"] {
        ensure!(
            !session
                .storage()
                .exists(&Path::new(livemix::testing::TRACKS).join(name))
        );
    }
    driver
        .press_nth("[data-test='library-removed-back']", 0)
        .await?;
    driver.wait_count("[data-test='library-none']", 1).await?;
    driver.wait_count(REMOVED_OPEN, 0).await?;
    Ok(())
}
