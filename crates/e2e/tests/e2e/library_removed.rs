//! The Library's Removed view: restoring removed recordings, and deleting
//! them from the disk, where Settings used to do it.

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
        .press_removed_action("library-removed-copy-path", 0)
        .await?;
    driver.wait_copied(&path).await?;

    driver
        .press_removed_action("library-removed-restore", 0)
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

/// **Trash lists what was removed in the order chosen on its column
/// headings**: most recently removed first until a heading is pressed, then
/// by name or by size either way. Each row says when it was removed and how
/// big its file is.
#[tracing::instrument(skip_all)]
pub async fn trash_sorts_by_its_column_headings(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const NAMES: &str = "[data-test='library-removed-name'] .livemix-library-recording-name";

    let ids = [
        session.add_take("one.wav", 44_100, 2_205)?,
        session.add_take("two.wav", 44_100, 4_410)?,
        session.add_take("three.wav", 44_100, 441)?,
    ];

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_ROW, 3).await?;

    for id in ids {
        driver
            .context_press_nth(&format!("{LIBRARY_ROW}[data-recording-id='{id}']"), 0)
            .await?;
        driver.press_nth("[data-test='library-remove']", 0).await?;
        driver
            .press_nth("[data-test='library-remove-confirm']", 0)
            .await?;
    }

    driver.wait_count(LIBRARY_ROW, 0).await?;
    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_ROW, 3).await?;
    driver
        .wait_count(
            "[data-test='library-removed-sort-modified'].livemix-active[data-direction='descending']",
            1,
        )
        .await?;
    driver
        .wait_count("[data-test='library-removed-at']", 3)
        .await?;
    driver
        .wait_count("[data-test='library-removed-size']", 3)
        .await?;
    driver.snapshot("library-removed-sort-columns").await?;

    for (heading, direction, expected) in [
        ("size", "descending", ["two", "one", "three"]),
        ("size", "ascending", ["three", "one", "two"]),
        ("name", "ascending", ["one", "three", "two"]),
        ("name", "descending", ["two", "three", "one"]),
    ] {
        let heading = format!("[data-test='library-removed-sort-{heading}']");
        driver.find_one_by(&heading).await?.click().await?;
        driver
            .wait_count(
                &format!("{heading}.livemix-active[data-direction='{direction}']"),
                1,
            )
            .await?;
        driver.wait_texts(NAMES, expected).await?;
    }

    Ok(())
}

/// **A folder with recordings in it is removed from its menu, and deleted
/// from the disk**, each warning naming exactly what goes: Remove sends what
/// it holds to Trash, audio kept, and Delete from disk deletes the audio.
#[tracing::instrument(skip_all)]
pub async fn a_folder_with_recordings_is_removed_or_deleted_from_its_menu(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const FOLDER_MENU: &str = "[data-test='library-select-folder']";
    const COST: &str = "[data-test='confirm-cost']";

    let one = session.add_take("Gig/one.wav", 44_100, 441)?;
    let two = session.add_take("Gig/Set/two.wav", 44_100, 441)?;
    let old = session.add_take("Old/three.wav", 44_100, 441)?;
    session.add_take("kept.wav", 44_100, 441)?;

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count("[data-folder='Gig']", 1).await?;

    driver
        .context_press_nth(&format!("[data-folder='Gig'] {FOLDER_MENU}"), 0)
        .await?;
    driver
        .press_nth("[data-test='library-remove-folder']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-remove-folder-confirm']", 1)
        .await?;
    let cost = driver.find_one_by(COST).await?.text().await?;
    ensure!(
        cost.starts_with("Also removed: 1 folder and 2 recordings: one, two.")
            && cost.contains("go to Trash"),
        "the folder's warning said {cost:?}"
    );
    driver
        .press_nth("[data-test='library-remove-folder-confirm']", 0)
        .await?;
    driver.wait_count("[data-folder='Gig']", 0).await?;
    ensure!(
        session.storage().exists(&session.take_path(one))
            && session.storage().exists(&session.take_path(two)),
        "removing a folder took its audio off the disk"
    );

    driver
        .context_press_nth(&format!("[data-folder='Old'] {FOLDER_MENU}"), 0)
        .await?;
    driver
        .press_nth("[data-test='library-delete-folder']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-delete-folder-confirm']", 1)
        .await?;
    let cost = driver.find_one_by(COST).await?.text().await?;
    ensure!(
        cost.starts_with("Also deleted: 1 recording: three.") && cost.contains("for good"),
        "the folder's delete warning said {cost:?}"
    );
    driver
        .press_nth("[data-test='library-delete-folder-confirm']", 0)
        .await?;
    driver.wait_count("[data-folder='Old']", 0).await?;
    driver
        .wait_until("the folder's audio to be deleted", async || {
            Ok(!session.storage().exists(&session.take_path(old)))
        })
        .await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;

    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_ROW, 2).await?;

    Ok(())
}

/// **Folders are selected beside recordings and removed together**: Ctrl
/// with a click picks a folder, the selection counts it, and one warning
/// names everything the folders hold before it all goes to Trash.
#[tracing::instrument(skip_all)]
pub async fn selected_folders_are_removed_together_with_what_they_hold(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const HEADING: &str = "[data-test='library-select-folder']";

    let one = session.add_take("Gig/one.wav", 44_100, 441)?;
    let two = session.add_take("Gig/Set/two.wav", 44_100, 441)?;
    let old = session.add_take("Old/three.wav", 44_100, 441)?;
    session.add_take("kept.wav", 44_100, 441)?;

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count("[data-folder='Gig']", 1).await?;
    driver.wait_count("[data-folder='Old']", 1).await?;

    driver
        .find_one_by(&format!("[data-folder='Gig'] {HEADING}"))
        .await?
        .extend_click()
        .await?;
    driver
        .wait_texts("[data-test='library-selection-count']", ["1 selected"])
        .await?;
    driver
        .find_one_by(&format!("[data-folder='Old'] {HEADING}"))
        .await?
        .extend_click()
        .await?;
    driver
        .wait_texts("[data-test='library-selection-count']", ["2 selected"])
        .await?;
    driver
        .wait_count("[data-test='library-folder-mark'].livemix-checked", 2)
        .await?;

    driver
        .press_nth("[data-test='library-remove-selected']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-remove-confirm']", 1)
        .await?;
    let cost = driver
        .find_one_by("[data-test='confirm-cost']")
        .await?
        .text()
        .await?;
    ensure!(
        cost.starts_with("Also removed: 1 folder and 3 recordings: one, three, two.")
            && cost.contains("go to Trash"),
        "the selection's warning said {cost:?}"
    );
    driver
        .press_nth("[data-test='library-remove-confirm']", 0)
        .await?;

    driver.wait_count("[data-folder='Gig']", 0).await?;
    driver.wait_count("[data-folder='Old']", 0).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    ensure!(
        session.storage().exists(&session.take_path(one))
            && session.storage().exists(&session.take_path(two))
            && session.storage().exists(&session.take_path(old)),
        "removing folders took their audio off the disk"
    );

    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_ROW, 3).await?;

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
    let [one, two, three] = [
        session.add_take("one.wav", 44_100, 441)?,
        session.add_take("two.wav", 44_100, 441)?,
        session.add_take("three.wav", 44_100, 441)?,
    ];

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count(LIBRARY_ROW, 3).await?;

    let row = |id: api::RecordingId| format!("{LIBRARY_ROW}[data-recording-id='{id}']");

    driver.context_press_nth(&row(one), 0).await?;
    driver.press_nth("[data-test='library-delete']", 0).await?;
    driver
        .press_nth("[data-test='library-delete-confirm']", 0)
        .await?;
    driver.wait_count(LIBRARY_ROW, 2).await?;
    driver
        .wait_until("the first file to be deleted", async || {
            Ok(!session.storage().exists(&session.take_path(one)))
        })
        .await?;

    for id in [two, three] {
        driver.context_press_nth(&row(id), 0).await?;
        driver.press_nth("[data-test='library-remove']", 0).await?;
        driver
            .press_nth("[data-test='library-remove-confirm']", 0)
            .await?;
    }

    driver.wait_count(LIBRARY_ROW, 0).await?;
    ensure!(
        session.storage().exists(&session.take_path(two)),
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
        .wait_count(&format!("{REMOVED_ROW}.livemix-selected"), 2)
        .await?;

    driver
        .press_removed_action("library-removed-delete", 0)
        .await?;
    driver.wait_count(CONFIRM, 1).await?;
    driver.press_nth(CONFIRM, 0).await?;

    driver.wait_count(REMOVED_ROW, 0).await?;
    driver
        .wait_until("both removed files to be deleted", async || {
            let disk = session.storage();
            Ok(!disk.exists(&session.take_path(two)) && !disk.exists(&session.take_path(three)))
        })
        .await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn trash_from_file_keeps_single_delete_and_empty_actions(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let [single, empty] = [
        session.add_take("single.wav", 44_100, 441)?,
        session.add_take("empty.wav", 44_100, 441)?,
    ];
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_ROW, 2).await?;
    for _ in 0..2 {
        driver
            .context_press_nth("[data-test='library-row']", 0)
            .await?;
        driver.press_nth("[data-test='library-remove']", 0).await?;
        driver
            .press_nth("[data-test='library-remove-confirm']", 0)
            .await?;
    }
    driver.wait_count(LIBRARY_ROW, 0).await?;
    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_ROW, 2).await?;
    driver
        .find_one_by(&format!(
            "[data-file='{}'] [data-test='library-removed-delete']",
            livemix::testing::take_file(single)
        ))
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
    for id in [single, empty] {
        ensure!(!session.storage().exists(&session.take_path(id)));
    }
    driver
        .press_nth("[data-test='library-removed-back']", 0)
        .await?;
    driver.wait_count("[data-test='library-none']", 1).await?;
    driver.wait_count(REMOVED_OPEN, 0).await?;
    Ok(())
}

/// Row and selection deletion stay by their initiating control after scrolling;
/// cancellation and a concurrent restore do not leave a stale confirmation.
#[tracing::instrument(skip_all)]
pub async fn trash_confirmation_follows_its_trigger(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    for n in 0..12 {
        session.add_take(&format!("anchor-{n:02}.wav"), 44_100, 441)?;
    }
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_ROW, 12).await?;
    driver.press_key_with_ctrl(LIBRARY_ROW, "a").await?;
    driver
        .press_nth("[data-test='library-remove-selected']", 0)
        .await?;
    driver
        .press_nth("[data-test='library-remove-confirm']", 0)
        .await?;
    driver.wait_count(LIBRARY_ROW, 0).await?;
    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_ROW, 12).await?;
    driver
        .press_nth("[data-window='library'] [data-test='window-float']", 0)
        .await?;
    let panel = driver.find_one_by(LIBRARY_WINDOW).await?;
    driver.set_style(&panel, "left", "100px").await?;
    driver.set_style(&panel, "top", "100px").await?;
    driver.set_style(&panel, "height", "440px").await?;
    driver.set_style(&panel, "min-width", "0").await?;
    let mut files = Vec::new();
    for listed in driver.find_all(By::Css(REMOVED_ROW)).await? {
        files.push(listed.attr("data-file").await?);
    }
    let row = |n: usize| format!("{REMOVED_ROW}[data-file='{}']", files[n]);
    let delete = |n| format!("{} [data-test='library-removed-delete']", row(n));
    let menu = "menu:has([data-test='library-removed-confirm'])";
    for (width, label) in [("704px", "wide"), ("320px", "narrow")] {
        driver.set_style(&panel, "width", width).await?;
        for selected in [false, true] {
            driver
                .press_nth(
                    &format!("{} [data-test='library-removed-name']", row(10)),
                    0,
                )
                .await?;
            if selected {
                driver
                    .find_one_by(&format!("{} [data-test='library-removed-name']", row(11)))
                    .await?
                    .extend_click()
                    .await?;
            }
            let trigger = driver.find_one_by(&delete(11)).await?;
            trigger.scroll_into_view().await?;
            driver.find_one_by(&row(11)).await?.hover().await?;
            trigger.click().await?;
            driver.wait_count(CONFIRM, 1).await?;
            let button = trigger.rect().await?;
            let popup = driver.find_one_by(menu).await?.rect().await?;
            ensure!(
                (popup.y - button.y - button.height - 4.0).abs() < 3.0
                    || (button.y - popup.y - popup.height - 4.0).abs() < 3.0,
                "confirmation is not beside its row: button={button:?}, popup={popup:?}"
            );
            driver
                .snapshot(&format!(
                    "trash-anchor-{label}-{}",
                    if selected { "selection" } else { "single" }
                ))
                .await?;
            driver.press_key(Key::Escape).await?;
            driver
                .wait_count(CONFIRM, 0)
                .await
                .context("after row cancellation")?;
            driver
                .wait_until("focus to return to the triggering row", async || {
                    Ok(driver.focused_attr("data-file").await?.as_deref()
                        == Some(files[11].as_str()))
                })
                .await?;
        }
    }
    driver.find_one_by(&row(11)).await?.hover().await?;
    driver.press_nth(&delete(11), 0).await?;
    driver.wait_count(CONFIRM, 1).await?;
    driver
        .in_new_tab("library", async || {
            driver.library_file_command(REMOVED_OPEN).await?;
            driver.wait_count(REMOVED_ROW, 12).await?;
            driver.find_one_by(&row(11)).await?.hover().await?;
            driver
                .press_nth(
                    &format!("{} [data-test='library-removed-restore']", row(11)),
                    0,
                )
                .await?;
            driver.wait_count(REMOVED_ROW, 11).await?;
            Ok(())
        })
        .await?;
    driver.wait_count(REMOVED_ROW, 11).await?;
    driver
        .wait_count(CONFIRM, 0)
        .await
        .context("after concurrent restore")?;
    // The remaining keyed row gets its own anchor after the list changes.
    driver.find_one_by(&row(10)).await?.hover().await?;
    driver.press_nth(&delete(10), 0).await?;
    driver.wait_count(CONFIRM, 1).await?;
    let button = driver.find_one_by(&delete(10)).await?.rect().await?;
    let popup = driver.find_one_by(menu).await?.rect().await?;
    ensure!(
        (popup.y - button.y - button.height - 4.0).abs() < 3.0,
        "refreshed row reused a stale anchor"
    );
    driver.press_key_on(CONFIRM, "Escape").await?;
    driver
        .wait_count(CONFIRM, 0)
        .await
        .context("after reopening remaining row")?;
    let empty = "[data-test='library-removed-empty']";
    driver.find_one_by(empty).await?.scroll_into_view().await?;
    driver.press_nth(empty, 0).await?;
    driver.wait_count(CONFIRM, 1).await?;
    let button = driver.find_one_by(empty).await?.rect().await?;
    let popup = driver.find_one_by(menu).await?.rect().await?;
    ensure!(
        (popup.y - button.y - button.height - 4.0).abs() < 3.0,
        "Empty Trash lost its toolbar anchor"
    );
    driver.snapshot("trash-anchor-empty-narrow").await?;
    driver.press_key(Key::Escape).await?;
    driver
        .wait_until("focus to return to Empty Trash", async || {
            Ok(driver.focused_test().await?.as_deref() == Some("library-removed-empty"))
        })
        .await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn trash_tracks_remote_removal_after_local_restore(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    for name in ["restore-one.wav", "restore-two.wav"] {
        session.add_take(name, 44_100, 441)?;
    }
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_ROW, 2).await?;
    driver.press_key_with_ctrl(LIBRARY_ROW, "a").await?;
    driver
        .press_nth("[data-test='library-remove-selected']", 0)
        .await?;
    driver
        .press_nth("[data-test='library-remove-confirm']", 0)
        .await?;
    driver.wait_count(LIBRARY_ROW, 0).await?;
    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_ROW, 2).await?;
    driver
        .press_nth("[data-test='library-removed-name']", 0)
        .await?;
    driver
        .find_nth("[data-test='library-removed-name']", 1)
        .await?
        .extend_click()
        .await?;
    driver
        .press_removed_action("library-removed-restore", 1)
        .await?;
    driver.wait_count(REMOVED_ROW, 0).await?;
    driver
        .in_new_tab("library", async || {
            driver.wait_count(LIBRARY_ROW, 2).await?;
            driver.press_key_on(LIBRARY_ROW, "Escape").await?;
            driver
                .context_press_nth("[data-test='library-row']", 0)
                .await?;
            driver.press_nth("[data-test='library-remove']", 0).await?;
            driver
                .press_nth("[data-test='library-remove-confirm']", 0)
                .await?;
            driver.wait_count(LIBRARY_ROW, 1).await?;
            Ok(())
        })
        .await?;
    driver.wait_count(REMOVED_ROW, 1).await?;
    Ok(())
}

/// **A recording removed after its audio went missing is in Trash**, says
/// its audio is missing, and comes back to the Library from there.
#[tracing::instrument(skip_all)]
pub async fn a_recording_removed_without_its_audio_is_in_trash(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let gone = session.add_take("gone.wav", 44_100, 441)?;
    let path = session.take_path(gone);
    let removed = format!(
        "[data-test='library-removed-row'][data-file='{}']",
        livemix::testing::take_file(gone)
    );
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;

    session.storage().remove(&path)?;

    driver
        .context_press_nth("[data-test='library-row']", 0)
        .await?;
    driver.press_nth("[data-test='library-remove']", 0).await?;
    driver
        .press_nth("[data-test='library-remove-confirm']", 0)
        .await?;
    driver.wait_count(LIBRARY_ROW, 0).await?;

    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(&removed, 1).await?;
    driver
        .wait_count(
            &format!("{removed} [data-test='library-removed-missing']"),
            1,
        )
        .await?;

    driver
        .press_removed_action("library-removed-restore", 0)
        .await?;
    driver.wait_count(REMOVED_NONE, 1).await?;
    driver
        .press_nth("[data-test='library-removed-back']", 0)
        .await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;

    Ok(())
}

/// **Trash calls a recording what the Library did**: one the desk named
/// reads as its strip and when it was started, not as its file's stamp, and
/// one renamed in the Library keeps its new name there.
#[tracing::instrument(skip_all)]
pub async fn trash_names_a_recording_as_the_library_does(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TITLE: &str = "[data-test='library-recording-title']";
    const REMOVED_NAME: &str = "[data-test='library-removed-name'] .livemix-library-recording-name";

    let vocals = api::RecordingId::random();
    let bass = api::RecordingId::random();
    session.add_take_as(
        vocals,
        &format!("20260921T052646-{vocals}-Vocals"),
        "",
        1_789_968_406_000,
        44_100,
        441,
    )?;
    session.add_take_as(
        bass,
        &format!("20260922T163901-{bass}-Bass"),
        "",
        1_790_095_141_000,
        44_100,
        441,
    )?;

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count(LIBRARY_ROW, 2).await?;

    let row = |id: api::RecordingId| format!("{LIBRARY_ROW}[data-recording-id='{id}']");
    let vocals_name = driver
        .find_one_by(&format!("{} {TITLE}", row(vocals)))
        .await?
        .text()
        .await?;
    ensure!(
        vocals_name.starts_with("Vocals - "),
        "the Library does not read the recording as its strip: {vocals_name:?}"
    );

    let mut index = None;
    driver
        .wait_until("the recording to rename to read as its strip", async || {
            index = driver
                .rendered_texts(TITLE)
                .await?
                .iter()
                .position(|title| title.starts_with("Bass - "));
            Ok(index.is_some())
        })
        .await?;
    let index = index.context("the recording to rename")?;
    driver.library_rename(index, "Chorus").await?;

    for id in [vocals, bass] {
        driver.context_press_nth(&row(id), 0).await?;
        driver.press_nth("[data-test='library-remove']", 0).await?;
        driver
            .press_nth("[data-test='library-remove-confirm']", 0)
            .await?;
    }
    driver.wait_count(LIBRARY_ROW, 0).await?;

    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_ROW, 2).await?;

    let mut names = driver.rendered_texts(REMOVED_NAME).await?;
    names.sort();
    let mut expected = vec![vocals_name, String::from("Chorus")];
    expected.sort();
    ensure!(
        names == expected,
        "Trash does not name the recordings as the Library did: {names:?}"
    );

    Ok(())
}

/// **Convert to FLAC replaces a recording's WAV with a FLAC**: the recording
/// stays in the Library, now kept as FLAC, its WAV goes to Trash, and
/// restoring that WAV brings it back as a second recording beside it.
#[tracing::instrument(skip_all)]
pub async fn a_recording_is_converted_to_flac_and_its_wav_goes_to_trash(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const CONVERT: &str = "[data-test='library-menu-convert']";

    let id = session.add_take("one.wav", 44_100, 4_410)?;
    let wav = session.take_path(id);
    let flac = wav.with_extension("flac");
    let row = format!("{LIBRARY_ROW}[data-recording-id='{id}']");

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;

    driver.context_press_nth(&row, 0).await?;
    driver.wait_count(CONVERT, 1).await?;
    driver.press_nth(CONVERT, 0).await?;

    driver
        .wait_until("the recording to be kept as FLAC", async || {
            Ok(session.storage().exists(&flac))
        })
        .await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    ensure!(
        session.storage().exists(&wav),
        "the WAV is set aside in Trash, not deleted"
    );

    driver.context_press_nth(&row, 0).await?;
    driver
        .wait_count("[data-test='library-menu-details']", 1)
        .await?;
    driver.wait_count(CONVERT, 0).await?;
    driver.close_menu().await?;

    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_ROW, 1).await?;
    driver
        .press_removed_action("library-removed-restore", 0)
        .await?;
    driver.wait_count(REMOVED_ROW, 0).await?;
    driver
        .press_nth("[data-test='library-removed-back']", 0)
        .await?;
    driver.wait_count(LIBRARY_ROW, 2).await?;
    ensure!(
        session.storage().exists(&flac),
        "restoring the WAV leaves the FLAC recording as it is"
    );

    Ok(())
}

/// **A take too loud for a FLAC says so**: converting it is refused, it
/// stays a WAV with nothing put in Trash, and its details carry a note
/// saying why, which is still there after a reload.
#[tracing::instrument(skip_all)]
pub async fn a_take_too_loud_for_flac_is_kept_as_wav_with_a_note(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const NOTE: &str = "[data-test='library-too-loud']";

    let id = session.add_loud_take("Loud.wav", 44_100, 4_410)?;
    let wav = session.take_path(id);

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;

    driver.library_menu(0, "library-menu-details").await?;
    driver.wait_count(NOTE, 0).await?;

    driver.library_menu(0, "library-menu-convert").await?;
    driver.wait_count(NOTE, 1).await?;
    ensure!(session.storage().exists(&wav), "the loud take stays a WAV");
    ensure!(
        !session.storage().exists(&wav.with_extension("flac")),
        "no FLAC is left behind"
    );

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.library_menu(0, "library-menu-details").await?;
    driver.wait_count(NOTE, 1).await?;

    driver.library_file_command(REMOVED_OPEN).await?;
    driver.wait_count(REMOVED_NONE, 1).await?;
    Ok(())
}
