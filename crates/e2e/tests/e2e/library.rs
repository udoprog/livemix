//! Looking at the library window next to its siblings.

use e2e::prelude::*;

const LIBRARY_ENTRY: &str = "toolbar-library";
const LIBRARY_WINDOW: &str = "[data-window='library']";
const LIBRARY_FLOAT: &str = "[data-window='library'] [data-test='window-float']";

const MIDI_ENTRY: &str = "toolbar-midi";
const MIDI_WINDOW: &str = "[data-window='midi']";

const LIBRARY_IMPORT: &str = "[data-test='library-import']";
const ROW: &str = "[data-test='library-row']";
const SELECTED: &str = ".livemix-library-card.livemix-selected";

/// **The library stands one band, and every command it used to spread over
/// two toolbars is under File in it.**
///
/// The window carried a row of buttons over the recordings and a second over
/// the projects, and not one press on either acted on the row it stood over.
/// What this asks is that they are gone as rows, that what they held still
/// works from the menu, and that projects are no longer among them -- the
/// tracks editor owns saving and opening them, and two windows with their own
/// idea of a project was the thing worth removing.
#[tracing::instrument(skip_all)]
pub async fn the_library_stands_its_commands_in_one_file_menu(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    // One band, the window's own, with File standing in it.
    driver
        .wait_count(&format!("{LIBRARY_WINDOW} .livemix-related-toolbar"), 1)
        .await?;
    driver
        .wait_count(
            &format!("{LIBRARY_WINDOW} .livemix-window-body .livemix-related-toolbar"),
            0,
        )
        .await?;
    driver
        .wait_count(&format!("{LIBRARY_WINDOW} [data-test='library-file']"), 1)
        .await?;

    // The two rows themselves are gone, and so is the project save that used
    // to stand on one of them.
    driver
        .wait_count("[data-test='library-save-project-form']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-save-project']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-project-field']", 0)
        .await?;

    // The projects are gone from here altogether: they are opened from the
    // tracks editor's Project menu now.
    driver
        .wait_count("[data-test='library-projects']", 0)
        .await?;

    driver
        .wait_count("[data-test='library-removed-open']", 0)
        .await?;
    driver
        .wait_count(".livemix-folder [data-test='library-removed-open']", 0)
        .await?;

    // Everything the rows held is behind the one word.
    driver.open_library_file_menu().await?;
    driver.wait_count("[data-test='library-import']", 1).await?;
    driver
        .wait_count("[data-test='library-new-folder-action']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-projects-refresh']", 0)
        .await?;
    driver
        .wait_texts("[data-test='library-removed-open']", ["Trash"])
        .await?;
    driver.snapshot("library-file-menu").await?;
    driver.close_library_file_menu().await?;
    driver.press_nth(LIBRARY_FLOAT, 0).await?;
    driver
        .wait_count(".livemix-window-floating[data-window='library']", 1)
        .await?;
    let panel = driver.find_one_by(LIBRARY_WINDOW).await?;
    driver.set_style(&panel, "left", "100px").await?;
    for (width, shot) in [
        ("704px", "library-trash-menu-wide"),
        ("320px", "library-trash-menu-narrow"),
    ] {
        driver.set_style(&panel, "width", width).await?;
        driver.open_library_file_menu().await?;
        driver
            .wait_texts("[data-test='library-removed-open']", ["Trash"])
            .await?;
        driver.snapshot(shot).await?;
        driver.close_library_file_menu().await?;
    }
    driver.press_nth(LIBRARY_FLOAT, 0).await?;
    driver
        .wait_count(".livemix-window-floating[data-window='library']", 0)
        .await?;

    // And importing from it actually imports.
    let wav = session.write_wav("menu-import.wav", 44_100, 32)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;

    // The card's own menu, which groups looking at the file apart from
    // rewriting or retiring it. Opened here because this is the first test
    // with a recording to right-click.
    driver
        .find_one_by("[data-test='library-row']")
        .await?
        .context_click()
        .await?;
    driver
        .wait_count("[data-test='library-menu-details']", 1)
        .await?;
    driver.snapshot("library-recording-menu").await?;
    driver.close_menu().await?;
    driver
        .wait_count("[data-test='library-menu-details']", 0)
        .await?;

    // The destination the menu names follows the folder being browsed.
    driver
        .library_file_command("[data-test='library-new-folder-action']")
        .await?;
    driver
        .find_one_by("[data-test='library-new-folder']")
        .await?
        .send_keys("Set two")
        .await?;
    driver
        .find_one_by("[data-test='library-create-folder']")
        .await?
        .click()
        .await?;
    let recording = driver
        .find_first("[data-test='library-recording-playback']")
        .await?;
    let folder = driver.find_one_by("[data-folder='Set two']").await?;
    driver.drag_onto(&recording, &folder).await?;
    driver.wait_count(ROW, 0).await?;
    driver
        .press_nth(
            "[data-folder='Set two'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver
        .wait_count("[data-folder='Set two'] [data-test='library-row']", 1)
        .await?;
    driver.open_library_file_menu().await?;
    driver
        .wait_texts("[data-test='library-import-target']", ["Set two"])
        .await?;
    driver
        .find_one_by("[data-test='library-removed-open']")
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver.wait_count("[data-test='library-import']", 0).await?;
    driver
        .wait_count("[data-test='library-removed-none']", 1)
        .await?;
    driver.snapshot("library-trash-empty").await?;
    driver
        .find_one_by("[data-test='library-removed-back']")
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver
        .wait_count("[data-test='library-removed']", 0)
        .await?;
    driver
        .wait_count("[data-folder='Set two'] [data-test='library-row']", 1)
        .await?;
    driver.open_library_file_menu().await?;
    driver
        .wait_texts("[data-test='library-import-target']", ["Set two"])
        .await?;
    driver.close_library_file_menu().await?;
    driver
        .library_file_command("[data-test='library-removed-open']")
        .await?;
    driver
        .wait_count("[data-test='library-removed-none']", 1)
        .await?;
    driver
        .press_nth("[data-test='library-removed-back']", 0)
        .await?;
    driver
        .wait_count("[data-folder='Set two'] [data-test='library-row']", 1)
        .await?;

    Ok(())
}

pub async fn a_waveform_rebuild_progress_survives_reload_and_reaches_other_clients(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    synchronized_rebuild(driver, session, false).await
}

pub async fn a_failed_waveform_rebuild_settles_in_every_client(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    synchronized_rebuild(driver, session, true).await
}

pub async fn file_history_tracks_check_and_repair_while_they_run(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    let wav = session.write_wav("pending-maintenance.wav", 44_100, 131_072)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;

    // An import builds the waveform, so take it away again: the check has to
    // find something for the repair to have anything to do.
    use livemix::Storage;

    let id: api::RecordingId = driver
        .find_one_by("[data-test='library-row']")
        .await?
        .attr("data-recording-id")
        .await?
        .parse()?;
    session
        .storage()
        .remove(&livemix::testing::peaks_path(id))?;

    driver.show_library_details().await?;
    let file = driver
        .find_one_by("[data-test='library-row']")
        .await?
        .attr("data-file")
        .await?;
    let path = std::path::Path::new(livemix::testing::TRACKS).join(file);
    driver.show_library_details().await?;

    for (button, completed) in [("library-menu-check", 1), ("library-fix", 2)] {
        let gate = session.storage().hold_reads(&path, 0);
        if button == "library-fix" {
            driver.close_menu().await?;
            driver
                .press_nth(&format!("[data-test='{button}']"), 0)
                .await?;
        } else {
            driver.library_menu(0, button).await?;
        }
        driver
            .wait_count(
                "[data-test='library-history-pending'] .livemix-library-spinner",
                1,
            )
            .await?;
        driver
            .wait_count("[data-test='library-history-entry']", completed)
            .await?;
        let key = driver
            .find_one_by("[data-test='library-history-entry'][aria-busy='true']")
            .await?
            .attr("data-history-key")
            .await?;
        driver.in_new_tab("library", async || {
            driver.show_library_details().await?;
            driver.show_library_details().await?;
            driver.wait_count("[data-test='library-history-pending']", 1).await?;
            assert_eq!(driver.find_one_by("[data-test='library-history-entry'][aria-busy='true']").await?.attr("data-history-key").await?, key);
            gate.allow_through(u64::MAX);
            driver.wait_count("[data-test='library-history-pending']", 0).await?;
            driver.wait_count("[data-test='library-history-entry']", completed).await?;
            driver.wait_count(&format!("[data-history-key='{key}'] [data-test='library-history-outcome'].livemix-success"), 1).await?;
            Ok(())
        }).await?;
        driver
            .wait_count("[data-test='library-history-pending']", 0)
            .await?;
        driver
            .wait_count("[data-test='library-history-entry']", completed)
            .await?;
        if button == "library-menu-check" {
            driver.close_menu().await?;
            driver
                .wait_count("[data-test='library-fix']:not([disabled])", 1)
                .await?;
        }
    }
    Ok(())
}

/// Wait for the first recording's `item` menu row to spin, or to have stopped,
/// then put its menu down again.
async fn menu_row_spins(driver: &TestDriver, item: &str, spins: bool) -> Result<()> {
    let row = if spins {
        format!("menu [data-test='{item}'][aria-busy='true'] .livemix-library-spinner")
    } else {
        format!("menu [data-test='{item}']:not([aria-busy='true'])")
    };

    driver
        .wait_until(format_args!("{item} to spin: {spins}"), async || {
            driver.open_library_menu(0).await?;
            Ok(driver.count(&row).await? == 1)
        })
        .await?;

    driver.close_menu().await
}

/// **A rebuild or a check still spins after the Library is opened again**,
/// because what is running is the desk's to say rather than something the
/// window remembers pressing: a new window knows nothing of the press, and
/// asks the desk.
#[tracing::instrument(skip_all)]
pub async fn a_running_rebuild_or_check_still_spins_after_a_reopen(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    let wav = session.write_wav("spin-after-refresh.wav", 44_100, 131_072)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    let file = driver
        .find_one_by("[data-test='library-row']")
        .await?
        .attr("data-file")
        .await?;
    let path = std::path::Path::new(livemix::testing::TRACKS).join(file);
    let length = session.storage().read(&path)?.len() as u64;

    for (item, held) in [
        ("library-menu-rebuild", length / 3),
        ("library-menu-check", 0),
    ] {
        let gate = session.storage().hold_reads(&path, held);

        driver.library_menu(0, item).await?;
        menu_row_spins(driver, item, true).await?;

        driver.close_window("[data-window='library']").await?;
        driver.wait_count(LIBRARY_WINDOW, 0).await?;
        driver.open_window(LIBRARY_ENTRY).await?;
        driver.wait_count("[data-test='library-row']", 1).await?;
        menu_row_spins(driver, item, true).await?;

        // A second client joining while it runs is told so by the desk.
        driver
            .in_new_tab("library", async || {
                driver.wait_count("[data-test='library-row']", 1).await?;
                menu_row_spins(driver, item, true).await
            })
            .await?;

        // And so is this one after the page is loaded again.
        driver.reload().await?;
        driver.wait_window("library").await?;
        driver.wait_count("[data-test='library-row']", 1).await?;
        menu_row_spins(driver, item, true).await?;

        gate.allow_through(u64::MAX);
        menu_row_spins(driver, item, false).await?;
    }

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **The Library's activity area says what file work is under way and what
/// just failed**, in the Activity menu: an import while its file goes up, a rebuild
/// while the desk runs it -- still there after the page is loaded again, the
/// desk being what says so -- and a rebuild that failed, with why, until it
/// is put away.
#[tracing::instrument(skip_all)]
pub async fn the_activity_area_shows_file_work_until_it_is_done(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;

    const IMPORTING: &str = "[data-test='library-activity-import']";
    const RUNNING: &str = "[data-test='library-activity-operation'][aria-busy='true']";
    const FAILED: &str = "[data-test='library-activity-operation']:not([aria-busy])";

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    // An import is there while its file is on its way, and gone once it is in.
    driver.delay_library_import_responses(1_500).await?;
    let wav = session.write_wav("activity.wav", 44_100, 131_072)?;
    driver
        .find_one_by("[data-test='library-import-file']")
        .await?
        .send_keys(&wav.display().to_string())
        .await?;
    driver.open_library_activity().await?;
    driver.wait_count(IMPORTING, 1).await?;
    driver
        .wait_texts(
            &format!("{IMPORTING} .livemix-library-activity-file"),
            ["Importing activity.wav"],
        )
        .await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    driver.wait_count(IMPORTING, 0).await?;
    driver.close_menu().await?;
    driver.delay_library_import_responses(0).await?;

    let file = driver
        .find_one_by("[data-test='library-row']")
        .await?
        .attr("data-file")
        .await?;
    let path = std::path::Path::new(livemix::testing::TRACKS).join(file);
    let length = session.storage().read(&path)?.len() as u64;

    // A rebuild is there while the desk runs it, across a reload.
    let gate = session.storage().hold_reads(&path, length / 3);
    let row = driver
        .find_one_by("[data-test='library-row-heading']")
        .await?
        .rect()
        .await?;
    driver.library_menu(0, "library-menu-rebuild").await?;
    driver.close_menu().await?;
    driver
        .wait_count("[data-test='library-activity'][aria-busy='true']", 1)
        .await?;
    driver.open_library_activity().await?;
    driver.wait_count(RUNNING, 1).await?;

    // A line arriving in the menu leaves the rows where they were: a press
    // aimed at one a moment ago still lands on it.
    let moved = driver
        .find_one_by("[data-test='library-row-heading']")
        .await?
        .rect()
        .await?;
    ensure!(
        moved.y == row.y,
        "the running line moved the row from {} to {}",
        row.y,
        moved.y
    );
    let line = driver
        .find_one_by(&format!("{RUNNING} .livemix-library-activity-file"))
        .await?
        .text()
        .await?;
    ensure!(
        line == "Rebuilding waveform",
        "the running rebuild reads {line:?}"
    );
    driver
        .wait_count(&format!("{RUNNING} .livemix-library-activity-subject"), 1)
        .await?;

    driver.reload().await?;
    driver.wait_window("library").await?;
    driver.open_library_activity().await?;
    driver.wait_count(RUNNING, 1).await?;

    gate.allow_through(u64::MAX);
    driver.wait_count(RUNNING, 0).await?;
    driver.wait_count(FAILED, 0).await?;
    driver.close_menu().await?;

    // A rebuild that fails says so, and why, until it is put away.
    session
        .storage()
        .write(&path, b"RIFF\x04\0\0\0WAVE")
        .context("breaking the recording's file")?;
    let row = driver
        .find_one_by("[data-test='library-row-heading']")
        .await?
        .rect()
        .await?;
    driver.library_menu(0, "library-menu-rebuild").await?;
    driver.close_menu().await?;
    driver
        .wait_count("[data-test='library-activity'].livemix-failing", 1)
        .await?;
    driver.open_library_activity().await?;
    driver.wait_count(FAILED, 1).await?;
    let moved = driver
        .find_one_by("[data-test='library-row-heading']")
        .await?
        .rect()
        .await?;
    ensure!(
        moved.y == row.y,
        "the failed line moved the row from {} to {}",
        row.y,
        moved.y
    );
    ensure!(
        !driver
            .find_one_by(&format!("{FAILED} [data-test='library-activity-reason']"))
            .await?
            .text()
            .await?
            .is_empty(),
        "the failed rebuild gives no reason"
    );
    driver.press_nth(FAILED, 0).await?;
    driver.wait_count(FAILED, 0).await?;
    driver
        .wait_count("[data-test='library-activity'].livemix-failing", 0)
        .await?;

    Ok(())
}

/// **A change the desk has not answered yet turns a spinner**: a renamed
/// recording wears one beside its name, and the folder it is in wears one
/// where its count stands, until the desk's answer is back and the list has
/// been read again.
#[tracing::instrument(skip_all)]
pub async fn a_change_waiting_on_the_desk_shows_a_spinner(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const ROW: &str = "[data-test='library-row']";
    const SETTLING: &str = "[data-test='library-settling']";
    const FOLDER_BUSY: &str = "[data-test='library-folder-busy']";

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    let wav = session.write_wav("settling.wav", 44_100, 32)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count(ROW, 1).await?;
    driver.wait_count(SETTLING, 0).await?;
    driver.wait_count(FOLDER_BUSY, 0).await?;

    driver.delay_websocket_sends(1_500).await?;
    driver.find_one_by(ROW).await?.focus().await?;
    driver.press_key(Key::F2).await?;
    let field = driver
        .find_one_by("[data-test='library-rename-field']")
        .await?;
    field.clear().await?;
    field.send_keys("Settled").await?;
    driver.press_key(Key::Enter).await?;

    driver.wait_count(SETTLING, 1).await?;
    driver
        .wait_texts("[data-test='library-recording-title']", ["Settled"])
        .await?;

    driver.wait_count(SETTLING, 0).await?;
    driver.stop_delaying_websocket_sends().await?;
    driver
        .wait_texts("[data-test='library-recording-title']", ["Settled"])
        .await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A MIDI take is imported into the Library the way audio is**, and is
/// listed beside the audio with the MIDI glyph where audio has its play
/// button.
#[tracing::instrument(skip_all)]
pub async fn a_midi_take_is_imported_into_the_library(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const ROW: &str = "[data-test='library-row']";

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    let accepts = driver
        .find_one_by("[data-test='library-import-file']")
        .await?
        .attr("accept")
        .await?;
    ensure!(
        accepts.split(',').any(|kind| kind == ".lmid"),
        "the Library's import does not offer MIDI takes: {accepts:?}"
    );

    let wav = session.write_wav("beside.wav", 44_100, 32)?;
    let midi = session.write_midi("notes.lmid", 2)?;
    driver
        .library_import(&format!("{}\n{}", wav.display(), midi.display()))
        .await?;
    driver.wait_count(ROW, 2).await?;
    driver
        .wait_count(
            &format!("{ROW}[data-file$='.lmid'] icon[name='musical-note']"),
            1,
        )
        .await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **An import is named after the file it came from and filed where the
/// Library stands**, and a second file of the same name in that folder is
/// numbered rather than refused.
#[tracing::instrument(skip_all)]
pub async fn an_import_is_named_after_its_file(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TITLE: &str = "[data-folder='Set'] [data-test='library-recording-title']";

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    driver
        .library_file_command("[data-test='library-new-folder-action']")
        .await?;
    driver
        .find_one_by("[data-test='library-new-folder']")
        .await?
        .send_keys("Set")
        .await?;
    driver
        .press_nth("[data-test='library-create-folder']", 0)
        .await?;
    driver
        .press_nth("[data-folder='Set'] [data-test='library-select-folder']", 0)
        .await?;
    driver.open_library_file_menu().await?;
    driver
        .wait_texts("[data-test='library-import-target']", ["Set"])
        .await?;
    driver.close_library_file_menu().await?;

    let kick = session.write_wav("Kick & Snare.wav", 44_100, 32)?;
    driver.library_import(&kick.display().to_string()).await?;
    driver.wait_texts(TITLE, ["Kick & Snare"]).await?;

    driver.library_import(&kick.display().to_string()).await?;
    driver
        .wait_count(&format!("[data-folder='Set'] {ROW}"), 2)
        .await?;

    let mut titles = Vec::new();

    for title in driver.find_all(By::Css(TITLE)).await? {
        titles.push(title.text().await?);
    }

    titles.sort();
    ensure!(
        titles == ["Kick & Snare", "Kick & Snare 2"],
        "the two imports read as {titles:?}"
    );

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// Whether the first recording's Rebuild waveform is unavailable on its menu,
/// as it is while a rebuild or check runs. The menu is put down again.
async fn rebuild_disabled(driver: &TestDriver) -> Result<bool> {
    const REBUILD: &str = "menu [data-test='library-menu-rebuild']";

    driver.open_library_menu(0).await?;
    driver.wait_count(REBUILD, 1).await?;
    let disabled = driver.find_one_by(REBUILD).await?.disabled().await?;
    driver.close_menu().await?;
    Ok(disabled)
}

async fn synchronized_rebuild(
    driver: &mut TestDriver,
    session: &mut Session,
    fail: bool,
) -> Result<()> {
    use livemix::Storage;

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    let wav = session.write_wav("rebuild-progress.wav", 44_100, 131_072)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    driver.show_library_details().await?;
    let file = driver
        .find_one_by("[data-test='library-row']")
        .await?
        .attr("data-file")
        .await?;
    let path = std::path::Path::new(livemix::testing::TRACKS).join(file);
    let length = session.storage().read(&path)?.len() as u64;
    let gate = session.storage().hold_reads(&path, length / 3);

    driver.library_menu(0, "library-menu-rebuild").await?;
    let bar =
        "[data-window='library'] .livemix-library-card > [data-test='recording-progress'] progress";
    driver.wait_count(bar, 1).await?;
    driver
        .wait_until("measured rebuild progress", async || {
            let value = driver
                .find_one_by(bar)
                .await?
                .attr("value")
                .await?
                .parse::<f64>()?;
            Ok(value > 0.0 && value < 100.0)
        })
        .await?;
    driver.close_menu().await?;
    assert!(rebuild_disabled(driver).await?);
    let first = driver
        .find_one_by(bar)
        .await?
        .attr("value")
        .await?
        .parse::<f64>()?;
    driver.snapshot("library-rebuild-progress-docked").await?;
    driver.show_library_details().await?;
    driver
        .wait_count("[data-test='library-history-pending']", 1)
        .await?;
    let history_key = driver
        .find_one_by("[data-test='library-history-entry'][aria-busy='true']")
        .await?
        .attr("data-history-key")
        .await?;

    driver.reload().await?;
    driver.wait_window("library").await?;
    driver.wait_count(bar, 1).await?;
    driver.show_library_details().await?;
    driver.show_library_details().await?;
    driver
        .wait_count("[data-test='library-history-pending']", 1)
        .await?;
    assert_eq!(
        driver
            .find_one_by("[data-test='library-history-entry'][aria-busy='true']")
            .await?
            .attr("data-history-key")
            .await?,
        history_key
    );
    let restored = driver
        .find_one_by(bar)
        .await?
        .attr("value")
        .await?
        .parse::<f64>()?;
    assert!(
        restored >= first && restored < 100.0,
        "reload lost the running rebuild"
    );

    driver
        .in_new_tab("library", async || {
            driver.wait_count(bar, 1).await?;
            driver.show_library_details().await?;
            driver
                .wait_count("[data-test='library-history-pending']", 1)
                .await?;
            assert_eq!(
                driver
                    .find_one_by("[data-test='library-history-entry'][aria-busy='true']")
                    .await?
                    .attr("data-history-key")
                    .await?,
                history_key
            );
            assert!(rebuild_disabled(driver).await?);
            gate.allow_through(length * 2 / 3);
            driver
                .wait_until("rebuild advances in another client", async || {
                    let value = driver
                        .find_one_by(bar)
                        .await?
                        .attr("value")
                        .await?
                        .parse::<f64>()?;
                    Ok(value > restored && value < 100.0)
                })
                .await?;
            driver.hide_library_details().await?;
            driver.press_nth(LIBRARY_FLOAT, 0).await?;
            driver.wait_count(".livemix-window-floating", 1).await?;
            // The running job is the desk's, so the history opened again
            // after floating still shows it.
            driver.show_library_details().await?;
            driver
                .wait_count("[data-test='library-history']", 1)
                .await?;
            driver
                .wait_count("[data-test='library-history-pending']", 1)
                .await?;
            assert_eq!(
                driver
                    .find_one_by("[data-test='library-history-entry'][aria-busy='true']")
                    .await?
                    .attr("data-history-key")
                    .await?,
                history_key
            );
            driver.snapshot("library-rebuild-progress-floating").await?;
            if fail {
                gate.fail();
            } else {
                gate.allow_through(u64::MAX);
            }
            driver.wait_count(bar, 0).await?;
            driver
                .wait_count("[data-test='library-history-pending']", 0)
                .await?;
            driver
                .wait_count("[data-test='library-history-entry']", 1)
                .await?;
            assert_eq!(
                driver
                    .find_one_by("[data-test='library-history-entry']")
                    .await?
                    .attr("data-history-key")
                    .await?,
                history_key
            );
            driver
                .wait_texts(
                    "[data-test='library-history-outcome']",
                    [if fail { "Failed" } else { "Succeeded" }],
                )
                .await?;
            driver
                .wait_until("rebuild control settles", async || {
                    Ok(!rebuild_disabled(driver).await?)
                })
                .await?;
            if fail {
                driver
                    .wait_count("[data-test='library-problem']", 1)
                    .await?;
            }
            Ok(())
        })
        .await?;

    driver.wait_count(bar, 0).await?;
    // The other client floated the shared window layout, which this client
    // also applies to its own copy of the same window; its details dialog
    // stays open through that.
    driver
        .wait_count("[data-testid='library-recording-details']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history-pending']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-history-entry']", 1)
        .await?;
    if fail {
        driver
            .wait_count("[data-test='library-problem']", 1)
            .await?;
    }
    Ok(())
}

/// Floating or maximizing a window used to remount its content, dropping
/// whatever the user had open; docked, floating and maximized rendered in
/// structurally separate places Yew's keyed diff could never match across.
/// The window layout a float or dock changes is shared by every client on
/// the session, so the bug crossed clients too: one tab floating a window
/// could remount another tab's own, independently-made selection.
pub async fn floating_a_window_keeps_what_it_had_open(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const SELECTION: &str = "[data-test='library-selection']";

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    let wav = session.write_wav("keeps-open.wav", 44_100, 4_096)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    driver.show_library_details().await?;
    driver.hide_library_details().await?;
    driver.wait_count(SELECTION, 1).await?;

    driver.press_nth(LIBRARY_FLOAT, 0).await?;
    driver.wait_count(".livemix-window-floating", 1).await?;
    driver.wait_count(SELECTION, 1).await?;

    // A second client docks the same window back. The window layout is
    // shared, so this client also goes from floating to docked -- but the
    // selection it holds was never the second client's to touch.
    driver
        .in_new_tab("library", async || {
            driver.wait_count(".livemix-window-floating", 1).await?;
            driver.press_nth(LIBRARY_FLOAT, 0).await?;
            driver.wait_count(".livemix-window-floating", 0).await?;
            Ok(())
        })
        .await?;

    driver.wait_count(".livemix-window-floating", 0).await?;
    driver.wait_count(SELECTION, 1).await?;

    driver
        .press_nth("[data-window='library'] [data-test='window-maximize']", 0)
        .await?;
    driver.wait_count(".livemix-window-maximized", 1).await?;
    driver.wait_count(SELECTION, 1).await?;

    Ok(())
}

/// Not an assertion -- a way to look. Opens the library docked, next to the
/// MIDI mappings window it is meant to read like, then floats it. See
/// `E2E_SHOTS`.
#[tracing::instrument(skip_all)]
pub async fn the_library_reads_like_its_siblings(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.snapshot("midi-mappings-docked").await?;

    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count("[data-test='library-table']", 1).await?;
    driver.snapshot("library-docked").await?;

    driver.press_nth(LIBRARY_FLOAT, 0).await?;
    driver.wait_count(".livemix-window-floating", 1).await?;
    driver.snapshot("library-floating").await?;

    Ok(())
}

/// **The details dialog holds all of a recording's details**, wider than
/// the docked window it was opened from and at 320px, with a check result
/// and the file history showing: each stands inside the dialog rather than
/// spilling past its edge.
#[tracing::instrument(skip_all)]
pub async fn an_open_recording_holds_all_of_its_details(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const PANE: &str = "[data-testid='library-recording-details']";

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;

    for name in ["held-one.wav", "held-two.wav"] {
        let wav = session.write_wav(name, 44_100, 32)?;
        driver.library_import(&wav.display().to_string()).await?;
    }

    driver.wait_count("[data-test='library-row']", 2).await?;
    driver.show_library_details().await?;
    driver.library_menu(0, "library-menu-check").await?;
    driver.close_menu().await?;
    driver
        .wait_count("[data-test='library-check-result']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history-entry']", 1)
        .await?;

    let window = driver.find_one_by(LIBRARY_WINDOW).await?.rect().await?;
    let panel = driver.find_one_by(PANE).await?.rect().await?;
    ensure!(
        panel.width > window.width,
        "the details dialog ({}px) is no wider than the docked library ({}px)",
        panel.width,
        window.width
    );

    for narrow in [false, true] {
        if narrow {
            let panel = driver.find_one_by(PANE).await?;
            driver.set_style(&panel, "width", "320px").await?;
            driver
                .wait_until("the dialog reaches 320px", async || {
                    Ok((panel.rect().await?.width - 320.0).abs() < 1.0)
                })
                .await?;
        }

        for part in [
            "[data-test='library-check-result']",
            "[data-test='library-history']",
        ] {
            driver
                .wait_until(format_args!("the dialog to hold {part}"), async || {
                    let pane = driver.find_one_by(PANE).await?.rect().await?;
                    let held = driver.find_one_by(part).await?.rect().await?;
                    Ok(held.x >= pane.x - 0.5
                        && held.x + held.width <= pane.x + pane.width + 0.5
                        && held.y >= pane.y - 0.5)
                })
                .await?;
        }
    }

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **The Library lists its recordings in the order chosen on its column
/// headings**: newest modified first until a heading is pressed, then by that
/// column, a second press turning it round, with an arrow on the heading in
/// force. Each row shows when it was modified and how long it is, and the
/// order chosen is still in force after a reload.
#[tracing::instrument(skip_all)]
pub async fn the_library_sorts_by_its_column_headings(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TITLES: &str = "[data-test='library-row'] [data-test='library-recording-title']";
    const ACTIVE: &str = "[data-test='library-sort-header'] .livemix-sort-heading.livemix-active";

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;

    for (n, (name, frames)) in [("beta.wav", 300), ("alpha.wav", 100), ("Gamma.wav", 200)]
        .into_iter()
        .enumerate()
    {
        let wav = session.write_wav(name, 44_100, frames)?;
        driver.library_import(&wav.display().to_string()).await?;
        driver.wait_count(ROW, n + 1).await?;
    }

    driver
        .wait_texts(TITLES, ["Gamma", "alpha", "beta"])
        .await?;
    driver
        .wait_count(
            "[data-test='library-sort-modified'].livemix-active[data-direction='descending']",
            1,
        )
        .await?;
    driver.wait_count(ACTIVE, 1).await?;
    driver
        .wait_count("[data-test='library-modified']", 3)
        .await?;
    driver.wait_count("[data-test='library-length']", 3).await?;
    driver.snapshot("library-sort-columns").await?;

    for (heading, direction, expected) in [
        ("name", "ascending", ["alpha", "beta", "Gamma"]),
        ("name", "descending", ["Gamma", "beta", "alpha"]),
        ("modified", "descending", ["Gamma", "alpha", "beta"]),
        ("modified", "ascending", ["beta", "alpha", "Gamma"]),
        ("size", "descending", ["beta", "Gamma", "alpha"]),
        ("size", "ascending", ["alpha", "Gamma", "beta"]),
    ] {
        let heading = format!("[data-test='library-sort-{heading}']");
        driver.find_one_by(&heading).await?.click().await?;
        driver
            .wait_count(
                &format!("{heading}.livemix-active[data-direction='{direction}']"),
                1,
            )
            .await?;
        driver.wait_count(ACTIVE, 1).await?;
        driver.wait_texts(TITLES, expected).await?;
    }

    driver.reload().await?;
    driver.wait_window("library").await?;
    driver
        .wait_texts(TITLES, ["alpha", "Gamma", "beta"])
        .await?;
    driver
        .wait_count(
            "[data-test='library-sort-size'].livemix-active[data-direction='ascending']",
            1,
        )
        .await?;
    Ok(())
}

/// **A recording's details open in a dialog over the desk**, from the
/// Details press in the window's toolbar once one recording is picked, and
/// from Details on the recording's own menu. The dialog's header opens that
/// same menu, since the dialog covers the row. It closes on its close press,
/// on Escape and on a press outside it.
#[tracing::instrument(skip_all)]
pub async fn a_recordings_details_open_in_a_dialog_and_close_again(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const DETAILS: &str = "[data-testid='library-recording-details']";
    const TOOLBAR: &str = "[data-test='library-details']";

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;

    for name in ["dialog-one.wav", "dialog-two.wav"] {
        let wav = session.write_wav(name, 44_100, 32)?;
        driver.library_import(&wav.display().to_string()).await?;
    }

    driver.wait_count(ROW, 2).await?;
    let ids = driver.find_all_attrs(ROW, "data-recording-id").await?;
    let name = |n: usize| {
        format!(
            "[data-recording-id='{}'] [data-test='library-recording-playback']",
            ids[n]
        )
    };
    let shows = |n: usize| {
        format!(
            "{DETAILS} .livemix-library-details[data-recording-id='{}']",
            ids[n]
        )
    };

    driver
        .wait_count(&format!("{TOOLBAR}[aria-disabled='true']"), 1)
        .await?;
    driver.find_one_by(&name(1)).await?.extend_click().await?;
    driver.wait_count(SELECTED, 1).await?;
    driver
        .wait_count(&format!("{TOOLBAR}:not([aria-disabled])"), 1)
        .await?;
    driver.press_nth(TOOLBAR, 0).await?;
    driver.wait_count(&shows(1), 1).await?;
    driver
        .wait_count(&format!("{DETAILS} [data-test='library-history']"), 1)
        .await?;

    driver
        .find_one_by("[data-test='library-details-menu']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("menu [data-test='library-menu-check']", 1)
        .await?;
    driver.close_menu().await?;
    driver.wait_count(&shows(1), 1).await?;

    driver.press_key(Key::Escape).await?;
    driver.wait_count(DETAILS, 0).await?;

    driver.library_menu(0, "library-menu-details").await?;
    driver.wait_count(&shows(0), 1).await?;
    driver.wait_count(SELECTED, 1).await?;
    driver
        .press_nth("[data-testid='library-recording-details-close']", 0)
        .await?;
    driver.wait_count(DETAILS, 0).await?;

    driver.press_nth(TOOLBAR, 0).await?;
    driver.wait_count(&shows(0), 1).await?;
    let scrim = driver.find_one_by(".plinth-dialog-layer").await?;
    let rect = scrim.rect().await?;
    scrim
        .click_by(-(rect.width as i64 / 2) + 4, -(rect.height as i64 / 2) + 4)
        .await?;
    driver.wait_count(DETAILS, 0).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A recording's check and rebuild say what they do** on its own menu,
/// docked, floating wide and floating at 320px, each with its whole label
/// showing inside the menu.
#[tracing::instrument(skip_all)]
pub async fn an_open_recordings_maintenance_buttons_say_what_they_do(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const ROWS: [(&str, &str); 2] = [
        ("library-menu-check", "Check file"),
        ("library-menu-rebuild", "Rebuild waveform"),
    ];

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    let wav = session.write_wav("labelled.wav", 44_100, 32)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count(ROW, 1).await?;

    for (size, width) in [("docked", None), ("wide", Some(704)), ("narrow", Some(320))] {
        driver.close_menu().await?;

        if size == "wide" {
            driver.press_nth(LIBRARY_FLOAT, 0).await?;
            driver.wait_count(".livemix-window-floating", 1).await?;
        }
        if let Some(width) = width {
            let panel = driver.find_one_by(LIBRARY_WINDOW).await?;
            driver.set_style(&panel, "left", "100px").await?;
            driver.set_style(&panel, "min-width", "0").await?;
            driver
                .set_style(&panel, "width", &format!("{width}px"))
                .await?;
            driver
                .wait_until("library reaches the requested width", async || {
                    Ok((panel.rect().await?.width - f64::from(width)).abs() < 1.0)
                })
                .await?;
        }

        driver.open_library_menu(0).await?;

        for (test, label) in ROWS {
            let selector = format!("menu [data-test='{test}']");
            driver.wait_texts(selector.as_str(), [label]).await?;
            driver
                .wait_until(
                    format_args!("{size}: {test} to show its whole label inside the menu"),
                    async || {
                        let menu = driver.find_one_by("menu").await?.rect().await?;
                        let row = driver.find_one_by(selector.as_str()).await?;
                        let rect = row.rect().await?;
                        let scroll: f64 = row.prop("scrollWidth").await?.parse()?;
                        let client: f64 = row.prop("clientWidth").await?.parse()?;
                        Ok(rect.x >= menu.x - 0.5
                            && rect.x + rect.width <= menu.x + menu.width + 0.5
                            && scroll <= client + 0.5)
                    },
                )
                .await?;
        }
        driver
            .snapshot(&format!("library-maintenance-{size}"))
            .await?;
    }

    driver.close_menu().await?;
    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A checked file leaves a visible, localized history entry in its details.**
#[tracing::instrument(skip_all)]
pub async fn a_library_recording_shows_check_history(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    let wav = session.write_wav("history.wav", 44_100, 32)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    driver
        .wait_count("[data-testid='library-recording-details']", 0)
        .await?;

    let row = driver
        .find_nth("[data-test='library-row-heading']", 0)
        .await?;
    driver.delay_websocket_sends(1_500).await?;
    row.context_click().await?;
    driver.wait_count("menu", 1).await?;
    driver
        .find_one_by("[data-test='library-menu-check']")
        .await?
        .click()
        .await?;
    driver.wait_count("[data-test='library-menu-check'][aria-disabled='true'][aria-busy='true'] .livemix-library-spinner", 1).await?;
    driver.snapshot("library-check-pending").await?;
    driver.close_menu().await?;
    driver.show_library_details().await?;
    driver
        .wait_count("[data-test='library-check-result']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history-entry']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history-action']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history-outcome']", 1)
        .await?;
    let action = driver
        .find_one_by("[data-test='library-history-action']")
        .await?
        .text()
        .await?;
    let outcome = driver
        .find_one_by("[data-test='library-history-outcome']")
        .await?
        .text()
        .await?;
    assert_eq!(action, "Checked");
    assert_eq!(outcome, "Succeeded");
    let outcome_class = driver
        .find_one_by("[data-test='library-history-outcome']")
        .await?
        .attr("class")
        .await?;
    ensure!(
        outcome_class
            .split_whitespace()
            .any(|class| class == "livemix-success"),
        "a successful history outcome is not visibly classified"
    );
    // An import builds the recording's waveform, so the check finds nothing
    // wrong, and the history says so rather than standing an empty line.
    let detail = driver
        .find_one_by("[data-test='library-history-detail']")
        .await?
        .text()
        .await?;
    assert_eq!(detail, "No problems found in this recording's audio file.");
    driver.snapshot("library-history").await?;
    for selector in [
        ".livemix-library-history-time",
        "[data-test='library-history-action']",
        "[data-test='library-history-outcome']",
        "[data-test='library-history-detail']",
    ] {
        let text = driver.find_one_by(selector).await?;
        let bounds = text.rect().await?;
        driver.watch_text_selection().await?;
        text.drag_from_by(
            -(bounds.width as i64 / 2) + 2,
            -(bounds.height as i64 / 2) + 8,
            70,
            0,
        )
        .await?;
        driver.drop_held().await?;
        let selected = driver.text_selection().await?;
        let drags = driver.recording_drags().await?;
        ensure!(
            !selected.trim().is_empty(),
            "history text could not be selected: {selector}"
        );
        ensure!(drags == 0, "selecting history started a recording drag");
        driver
            .wait_count("[data-testid='library-recording-details']", 1)
            .await?;
    }
    driver.snapshot("library-history-selection").await?;
    Ok(())
}

/// **Logical folders can be created, assigned, filtered, renamed, and removed**
/// without touching the recording itself or implying a filesystem directory.
/// A recording is filed by carrying its name onto a folder, the top folder / included.
#[tracing::instrument(skip_all)]
pub async fn library_logical_folders_can_be_managed(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    let wav = session.write_wav("folder-management.wav", 44_100, 32)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;

    driver
        .library_file_command("[data-test='library-new-folder-action']")
        .await?;
    let new_folder = driver
        .find_one_by("[data-test='library-new-folder']")
        .await?;
    let create = driver
        .find_one_by("[data-test='library-create-folder']")
        .await?;
    driver.open_library_file_menu().await?;
    ensure!(
        driver
            .find_one_by(LIBRARY_IMPORT)
            .await?
            .attr("aria-disabled")
            .await?
            .is_empty(),
        "Import is withheld while no folder name is typed"
    );
    driver.close_library_file_menu().await?;
    ensure!(
        !create.attr("disabled").await?.is_empty(),
        "Create folder is not natively disabled while empty"
    );
    ensure!(
        create
            .attr("class")
            .await?
            .split_whitespace()
            .any(|class| class == "livemix-disabled"),
        "Create folder is missing its visual disabled class while empty"
    );
    new_folder.send_keys("Session one").await?;
    driver.press_key(Key::Tab).await?;
    driver.open_library_file_menu().await?;
    ensure!(
        driver
            .find_one_by(LIBRARY_IMPORT)
            .await?
            .attr("aria-disabled")
            .await?
            .is_empty(),
        "Import became withheld while creating a folder"
    );
    driver.close_library_file_menu().await?;
    ensure!(
        create.attr("disabled").await?.is_empty(),
        "Create folder stayed natively disabled after typing"
    );
    ensure!(
        !create
            .attr("class")
            .await?
            .split_whitespace()
            .any(|class| class == "livemix-disabled"),
        "Create folder stayed visually disabled after typing"
    );
    driver
        .find_one_by("[data-test='library-create-folder']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='library-folder-item']", 2)
        .await?;

    let recording = driver
        .find_one_by("[data-test='library-recording-playback']")
        .await?;
    let target = driver.find_one_by("[data-folder='Session one']").await?;
    driver.drag_onto(&recording, &target).await?;
    driver
        .press_nth(
            "[data-folder='Session one'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    driver.open_library_file_menu().await?;
    driver
        .wait_texts("[data-test='library-import-target']", ["Session one"])
        .await?;
    driver.close_library_file_menu().await?;
    driver.press_nth("[data-test='library-parent']", 0).await?;
    driver.wait_count("[data-test='library-row']", 0).await?;
    driver
        .context_press_nth(
            "[data-folder='Session one'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver
        .press_nth("[data-test='library-rename-folder']", 0)
        .await?;
    driver
        .wait_count(
            "[data-folder='Session one'] [data-test='library-folder-name']",
            1,
        )
        .await?;
    let folder_name = driver
        .find_one_by("[data-test='library-folder-name']")
        .await?;
    folder_name.send_keys("Session one renamed").await?;
    driver.press_key(Key::Enter).await?;
    driver
        .wait_count("[data-folder='Session one renamed']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-folder-editor']", 0)
        .await?;
    driver
        .context_press_nth(
            "[data-folder='Session one renamed'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver
        .wait_count(
            "[data-test='library-remove-folder']:not([aria-disabled='true'])",
            1,
        )
        .await?;
    driver
        .wait_count("[data-test='library-delete-folder']", 1)
        .await?;
    driver.close_menu().await?;

    driver
        .library_file_command("[data-test='library-new-folder-action']")
        .await?;
    driver
        .find_one_by("[data-test='library-new-folder']")
        .await?
        .send_keys("Emptied")
        .await?;
    driver.press_key(Key::Enter).await?;
    driver
        .wait_count("[data-test='library-folder-item']", 3)
        .await?;
    driver
        .context_press_nth(
            "[data-folder='Emptied'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver
        .press_nth("[data-test='library-remove-folder']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-folder-item']", 3)
        .await?;
    driver
        .press_nth("[data-test='library-remove-folder-confirm']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-folder-item']", 2)
        .await?;
    driver
        .press_nth(
            "[data-folder='Session one renamed'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver.wait_count("[data-test='library-row']", 1).await?;

    Ok(())
}

/// **The Library reads folders as one current location.** A folder made at
/// root remains in root's contents, opening it changes the visible path, and
/// Parent returns to root without turning the list back into a tree.
#[tracing::instrument(skip_all)]
pub async fn library_folders_use_explorer_navigation(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    let wav = session.write_wav("session recording.wav", 44_100, 32)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    driver
        .library_file_command("[data-test='library-new-folder-action']")
        .await?;
    driver
        .find_one_by("[data-test='library-new-folder']")
        .await?
        .send_keys("Session one")
        .await?;
    driver.press_key(Key::Enter).await?;
    driver
        .wait_count("[data-test='library-folder-item']", 2)
        .await?;
    driver
        .wait_count(
            "[data-test='library-select-unfiled'][aria-expanded='true'] > icon[name='folder-open']",
            1,
        )
        .await?;
    driver
        .wait_count(
            "[data-test='library-select-folder'][aria-expanded='false'] > icon[name='folder']",
            1,
        )
        .await?;
    driver
        .wait_count(
            "[data-test='library-folder-item'] .livemix-folder-toggle > icon[name^='chevron-']",
            0,
        )
        .await?;
    driver.press_nth(LIBRARY_FLOAT, 0).await?;
    driver
        .wait_count(".livemix-window-floating[data-window='library']", 1)
        .await?;
    let root = driver.find_one_by(LIBRARY_WINDOW).await?;
    for width in [704, 320] {
        driver
            .set_style(&root, "width", &format!("{width}px"))
            .await?;
        driver
            .snapshot(&format!("library-folder-glyphs-{width}"))
            .await?;
    }
    driver.press_nth(LIBRARY_FLOAT, 0).await?;
    driver
        .wait_count(".livemix-window-floating[data-window='library']", 0)
        .await?;
    let id = driver
        .find_one_by("[data-test='library-row']")
        .await?
        .attr("data-recording-id")
        .await?;
    let recording = driver
        .find_first("[data-test='library-recording-playback']")
        .await?;
    let folder = driver.find_one_by("[data-folder='Session one']").await?;
    driver.drag_onto(&recording, &folder).await?;
    driver.wait_count("[data-test='library-row']", 0).await?;
    driver
        .press_key_on(
            "[data-folder='Session one'] [data-test='library-select-folder']",
            "ArrowRight",
        )
        .await?;
    driver
        .wait_count(
            "[data-test='library-select-folder'][aria-expanded='true'] > icon[name='folder-open']",
            1,
        )
        .await?;
    driver
        .wait_texts("[data-test='library-path-part']", ["/", "Session one"])
        .await?;
    driver
        .find_one_by("[data-test='library-row']")
        .await?
        .focus()
        .await?;
    driver.press_key(Key::F2).await?;
    let field = driver
        .find_one_by("[data-test='library-rename-field']")
        .await?;
    field.clear().await?;
    field.send_keys("Voice").await?;
    driver.press_key(Key::Enter).await?;
    driver
        .wait_texts("[data-test='library-recording-title']", ["Voice"])
        .await?;
    driver.press_nth("[data-test='library-parent']", 0).await?;
    driver
        .wait_texts("[data-test='library-path-part']", ["/"])
        .await?;
    driver
        .find_one_by("[data-test='library-folder-search']")
        .await?
        .send_keys("Session")
        .await?;
    driver
        .wait_count("[data-test='library-folder-match']", 1)
        .await?;
    driver
        .find_one_by("[data-test='library-folder-search-clear']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='library-folder-search']")
        .await?
        .send_keys("Voice")
        .await?;
    driver
        .wait_count("[data-test='library-folder-match']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-content-match']", 1)
        .await?;
    driver
        .find_one_by("[data-test='library-content-match']")
        .await?
        .click()
        .await?;
    driver
        .wait_texts("[data-test='library-path-part']", ["/", "Session one"])
        .await?;
    driver
        .wait_count("[data-test='library-row'][aria-selected='true']", 1)
        .await?;
    driver
        .wait_until("the selected search result to take focus", async || {
            Ok(driver.focused_attr("data-recording-id").await?.as_deref() == Some(&id))
        })
        .await?;
    driver
        .wait_count("[data-test='library-folder-matches']", 0)
        .await?;
    driver
        .find_one_by("[data-test='library-folder-search']")
        .await?
        .focus()
        .await?;
    driver
        .wait_count("[data-test='library-folder-matches']", 1)
        .await?;
    driver
        .find_one_by("[data-test='library-folder-search-clear']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='library-folder-matches']", 0)
        .await?;
    driver
        .find_one_by("[data-test='library-folder-search']")
        .await?
        .send_keys("missing")
        .await?;
    driver
        .wait_count("[data-test='library-search-empty']", 1)
        .await?;
    Ok(())
}

/// **Explorer navigation, folder finding, and the current-folder selection
/// belong to the session.** A second client therefore sees the folder the
/// first one opened, its finder text, and Select All's chosen recordings.
#[tracing::instrument(skip_all)]
pub async fn library_explorer_state_reaches_other_clients(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    for name in ["session-one.wav", "session-two.wav"] {
        let wav = session.write_wav(name, 44_100, 32)?;
        driver.library_import(&wav.display().to_string()).await?;
    }
    driver.wait_count(ROW, 2).await?;
    driver
        .library_file_command("[data-test='library-new-folder-action']")
        .await?;
    driver
        .find_one_by("[data-test='library-new-folder']")
        .await?
        .send_keys("Session")
        .await?;
    driver.press_key(Key::Enter).await?;
    driver.wait_count("[data-folder='Session']", 1).await?;
    driver.press_key_with_ctrl(ROW, "a").await?;
    driver.wait_count(SELECTED, 2).await?;
    let recording = driver
        .find_first("[data-test='library-recording-playback']")
        .await?;
    let folder = driver.find_one_by("[data-folder='Session']").await?;
    driver.drag_onto(&recording, &folder).await?;
    driver.wait_count(ROW, 0).await?;
    driver
        .press_nth(
            "[data-folder='Session'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver.wait_count(ROW, 2).await?;
    driver.press_key_on(ROW, "Escape").await?;
    driver.wait_count(SELECTED, 0).await?;
    driver
        .find_one_by("[data-test='library-folder-search']")
        .await?
        .send_keys("Session")
        .await?;
    driver
        .wait_count("[data-test='library-folder-match']", 1)
        .await?;
    driver.reload().await?;
    driver.wait_window("library").await?;
    driver
        .wait_until("the persisted folder finder", async || {
            Ok(driver
                .find_one_by("[data-test='library-folder-search']")
                .await?
                .prop("value")
                .await?
                == "Session")
        })
        .await?;

    driver
        .in_new_tab("library", async || {
            driver
                .wait_texts("[data-test='library-path-part']", ["/", "Session"])
                .await?;
            driver
                .wait_until("the session folder finder", async || {
                    Ok(driver
                        .find_one_by("[data-test='library-folder-search']")
                        .await?
                        .prop("value")
                        .await?
                        == "Session")
                })
                .await?;
            driver.wait_count(ROW, 2).await?;
            driver.wait_count(SELECTED, 0).await?;
            driver.press_key_with_ctrl(ROW, "a").await?;
            driver.wait_count(SELECTED, 2).await?;
            Ok(())
        })
        .await?;
    driver.wait_count(SELECTED, 2).await?;
    driver
        .find_one_by("[data-test='session-select']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='session-add']")
        .await?
        .click()
        .await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver
        .wait_texts("[data-test='library-path-part']", ["/"])
        .await?;
    assert_eq!(
        driver
            .find_one_by("[data-test='library-folder-search']")
            .await?
            .prop("value")
            .await?,
        ""
    );
    driver.wait_count(SELECTED, 0).await?;
    Ok(())
}

/// **The Library answers the keyboard the way a file manager does**, and the
/// same way the projects window does: the arrow keys walk recordings and
/// folder headings, Right enters a folder onto its first row and Left from a
/// row goes back up onto the folder it left, F2 renames in place and leaves
/// the hand on the recording,
/// the menu key opens its actions, and Delete asks before removing.
#[tracing::instrument(skip_all)]
pub async fn the_library_answers_the_keyboard_like_a_file_manager(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const ROW: &str = "[data-test='library-row']";
    const REMOVE_CONFIRM: &str = "[data-test='library-remove-confirm']";
    const DELETE: &str = "[data-test='library-delete']";
    const DELETE_CONFIRM: &str = "[data-test='library-delete-confirm']";

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    for name in ["keys-one.wav", "keys-two.wav"] {
        let wav = session.write_wav(name, 44_100, 32)?;
        driver.library_import(&wav.display().to_string()).await?;
    }

    driver.wait_count(ROW, 2).await?;
    driver
        .library_file_command("[data-test='library-new-folder-action']")
        .await?;
    driver
        .find_one_by("[data-test='library-new-folder']")
        .await?
        .send_keys("Set two")
        .await?;
    driver.press_key(Key::Enter).await?;
    driver
        .wait_count("[data-test='library-folder-item']", 2)
        .await?;

    let ids = driver.find_all_attrs(ROW, "data-recording-id").await?;
    ensure!(ids.len() == 2, "two recordings to walk: {ids:?}");
    let row = |id: &str| format!("[data-recording-id='{id}']");

    let focused = async |attr: &str, expected: &str| -> Result<()> {
        driver
            .wait_until(
                format_args!("{attr} {expected} to have the keyboard"),
                async || Ok(driver.focused_attr(attr).await?.as_deref() == Some(expected)),
            )
            .await
    };

    driver.find_one_by(&row(&ids[0])).await?.focus().await?;
    driver.press_key(Key::Down).await?;
    focused("data-recording-id", &ids[1]).await?;
    // The folder being shown has no row of its own, so the first thing in
    // the list is the folder inside it.
    driver.press_key(Key::Home).await?;
    focused("data-test", "library-select-folder").await?;
    driver.press_key(Key::Right).await?;
    driver
        .wait_texts("[data-test='library-path-part']", ["/", "Set two"])
        .await?;
    // Inside a folder its heading is not drawn, and an empty one has no row,
    // so the hand lands on the back press beside the path.
    focused("data-test", "library-parent").await?;
    driver.press_nth("[data-test='library-parent']", 0).await?;
    driver
        .wait_texts("[data-test='library-path-part']", ["/"])
        .await?;
    focused("data-test", "library-select-folder").await?;
    driver.find_one_by(&row(&ids[0])).await?.focus().await?;
    driver.press_key(Key::F2).await?;
    driver
        .wait_count("[data-test='library-rename-field']", 1)
        .await?;
    let field = driver
        .find_one_by("[data-test='library-rename-field']")
        .await?;
    field.clear().await?;
    field.send_keys("Kick").await?;
    driver.press_key(Key::Enter).await?;
    driver
        .wait_count("[data-test='library-rename-field']", 0)
        .await?;
    driver
        .wait_texts(
            &format!("{} [data-test='library-recording-title']", row(&ids[0])),
            ["Kick"],
        )
        .await?;
    focused("data-recording-id", &ids[0]).await?;

    driver.press_key_on(&row(&ids[0]), "ContextMenu").await?;
    driver
        .wait_count("[data-test='library-menu-rename']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-move-to']", 0)
        .await?;
    driver.close_menu().await?;
    let recording = driver
        .find_one_by(&format!(
            "{} [data-test='library-recording-playback']",
            row(&ids[0])
        ))
        .await?;
    let folder = driver.find_one_by("[data-folder='Set two']").await?;
    driver.drag_onto(&recording, &folder).await?;
    driver.wait_count(ROW, 1).await?;
    driver
        .wait_texts("[data-folder='Set two'] .livemix-folder-count", ["1"])
        .await?;
    driver
        .press_nth(
            "[data-folder='Set two'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver
        .wait_count(&format!("[data-folder='Set two'] {}", row(&ids[0])), 1)
        .await?;
    focused("data-recording-id", &ids[0]).await?;
    driver.press_key(Key::Left).await?;
    driver
        .wait_texts("[data-test='library-path-part']", ["/"])
        .await?;
    driver.wait_count(&row(&ids[1]), 1).await?;
    focused("data-test", "library-select-folder").await?;
    driver.press_key(Key::Right).await?;
    driver
        .wait_count(&format!("[data-folder='Set two'] {}", row(&ids[0])), 1)
        .await?;
    focused("data-recording-id", &ids[0]).await?;

    driver.find_one_by(&row(&ids[0])).await?.focus().await?;
    driver.press_key(Key::Delete).await?;
    driver.wait_count(REMOVE_CONFIRM, 1).await?;
    driver.find_one_by(REMOVE_CONFIRM).await?.focus().await?;
    focused("data-test", "library-remove-confirm").await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(REMOVE_CONFIRM, 0).await?;
    driver.wait_count(ROW, 1).await?;
    focused("data-recording-id", &ids[0]).await?;
    driver.press_nth("[data-test='library-parent']", 0).await?;

    driver.press_key_on(&row(&ids[1]), "ContextMenu").await?;
    driver.wait_count(DELETE, 1).await?;
    driver.find_one_by(DELETE).await?.focus().await?;
    driver.press_key(Key::Enter).await?;
    driver.wait_count(DELETE_CONFIRM, 1).await?;
    driver.wait_count(DELETE, 0).await?;
    driver.find_one_by(DELETE_CONFIRM).await?.focus().await?;
    focused("data-test", "library-delete-confirm").await?;
    driver.press_key_on(DELETE_CONFIRM, "Escape").await?;
    driver.wait_count(DELETE_CONFIRM, 0).await?;
    driver.wait_count(ROW, 1).await?;
    focused("data-recording-id", &ids[1]).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **Several recordings are picked and acted on at once**, the same way as
/// projects: click, Shift and Ctrl with a click, Shift with an arrow, Ctrl+A
/// and Escape; carrying and Remove act on the whole selection, and
/// Remove asks once, naming how many.
#[tracing::instrument(skip_all)]
pub async fn several_recordings_are_selected_and_acted_on_together(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const ROW: &str = "[data-test='library-row']";
    const SELECTED: &str = "[data-test='library-row'][aria-selected='true']";
    const CONFIRM: &str = "[data-test='library-remove-confirm']";

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    for name in ["pick-one.wav", "pick-two.wav", "pick-three.wav"] {
        let wav = session.write_wav(name, 44_100, 32)?;
        driver.library_import(&wav.display().to_string()).await?;
    }

    driver.wait_count(ROW, 3).await?;
    driver
        .library_file_command("[data-test='library-new-folder-action']")
        .await?;
    driver
        .find_one_by("[data-test='library-new-folder']")
        .await?
        .send_keys("Set two")
        .await?;
    driver.press_key(Key::Enter).await?;
    driver
        .wait_count("[data-test='library-folder-item']", 2)
        .await?;

    let ids = driver.find_all_attrs(ROW, "data-recording-id").await?;
    let row = |n: usize| format!("[data-recording-id='{}']", ids[n]);
    let name = |n: usize| format!("{} [data-test='library-recording-playback']", row(n));

    driver.find_one_by(&name(0)).await?.extend_click().await?;
    driver.wait_count(SELECTED, 1).await?;
    driver
        .wait_count("[data-test='library-row'] .livemix-selection-mark", 0)
        .await?;
    driver.find_one_by(&name(2)).await?.shift_click().await?;
    driver.wait_count(SELECTED, 3).await?;
    driver
        .wait_count(
            "[data-test='library-row'] .livemix-selection-mark.livemix-checked",
            3,
        )
        .await?;
    driver.find_one_by(&name(1)).await?.extend_click().await?;
    driver.wait_count(SELECTED, 2).await?;
    driver
        .wait_count(
            "[data-test='library-row'] .livemix-selection-mark:not(.livemix-checked)",
            1,
        )
        .await?;
    driver
        .wait_count(
            "[data-test='library-row'] .livemix-selection-mark.livemix-checked",
            2,
        )
        .await?;
    driver
        .wait_count("[data-testid='library-recording-details']", 0)
        .await?;

    driver
        .wait_texts("[data-test='library-selection-count']", ["2 selected"])
        .await?;
    driver
        .wait_texts("[data-test='library-remove-selected']", ["Remove"])
        .await?;
    driver
        .wait_texts(
            "[data-test='library-delete-selected']",
            ["Delete from disk"],
        )
        .await?;
    driver.snapshot("library-batch-actions-docked").await?;
    driver.press_nth(LIBRARY_FLOAT, 0).await?;
    driver
        .wait_count(".livemix-window-floating[data-window='library']", 1)
        .await?;
    let panel = driver.find_one_by(LIBRARY_WINDOW).await?;
    driver.set_style(&panel, "left", "100px").await?;
    for (width, shot) in [
        ("704px", "library-batch-actions-wide"),
        ("320px", "library-batch-actions-narrow"),
    ] {
        driver.set_style(&panel, "width", width).await?;
        for selector in [
            "[data-test='library-remove-selected']",
            "[data-test='library-delete-selected']",
        ] {
            let button = driver.find_one_by(selector).await?.rect().await?;
            let label = driver
                .find_one_by(&format!("{selector} span"))
                .await?
                .rect()
                .await?;
            let bar = driver
                .find_one_by("[data-test='library-selection']")
                .await?
                .rect()
                .await?;
            ensure!(
                label.x >= button.x && label.x + label.width <= button.x + button.width,
                "batch action label clipped"
            );
            ensure!(
                button.x >= bar.x && button.x + button.width <= bar.x + bar.width,
                "batch action outside selection bar"
            );
        }
        driver.snapshot(shot).await?;
    }
    driver.press_nth(LIBRARY_FLOAT, 0).await?;
    driver
        .wait_count(".livemix-window-floating[data-window='library']", 0)
        .await?;
    let unselected_name = driver
        .find_one_by(&format!("{} [data-test='library-recording-title']", row(1)))
        .await?
        .text()
        .await?;
    driver.context_press_nth(&row(1), 0).await?;
    driver.press_nth("[data-test='library-remove']", 0).await?;
    driver
        .wait_texts(
            "menu:has([data-test='library-remove-confirm']) .livemix-menu-prompt",
            [format!("Remove {unselected_name} from the library?").as_str()],
        )
        .await?;
    driver.find_one_by(CONFIRM).await?.focus().await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(CONFIRM, 0).await?;
    driver.close_menu().await?;
    driver.wait_count(SELECTED, 2).await?;

    // Escape lets go; the hand is on the row the last press picked.
    driver.press_key(Key::Escape).await?;
    driver.wait_count(SELECTED, 0).await?;
    driver
        .wait_count("[data-test='library-row'] .livemix-selection-mark", 0)
        .await?;

    driver.press_key_with_ctrl(&row(0), "a").await?;
    driver.wait_count(SELECTED, 3).await?;
    driver
        .wait_count(
            "[data-test='library-row'] .livemix-selection-mark.livemix-checked",
            3,
        )
        .await?;

    // Carrying one of them carries all three.
    let recording = driver
        .find_one_by(&format!(
            "{} [data-test='library-recording-playback']",
            row(0)
        ))
        .await?;
    let folder = driver.find_one_by("[data-folder='Set two']").await?;
    driver.drag_onto(&recording, &folder).await?;
    driver.wait_count(ROW, 0).await?;
    driver
        .wait_texts("[data-folder='Set two'] .livemix-folder-count", ["3"])
        .await?;
    driver
        .press_nth(
            "[data-folder='Set two'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver
        .wait_count(&format!("[data-folder='Set two'] {ROW}"), 3)
        .await?;

    driver.press_key(Key::Escape).await?;
    driver.wait_count(SELECTED, 0).await?;
    driver
        .wait_count("[data-test='library-row'] .livemix-selection-mark", 0)
        .await?;
    driver.find_one_by(&name(2)).await?.extend_click().await?;
    driver.wait_count(SELECTED, 1).await?;
    driver
        .wait_count("[data-test='library-row'] .livemix-selection-mark", 0)
        .await?;
    driver.press_key_with_shift(&row(2), "ArrowUp").await?;
    driver.wait_count(SELECTED, 2).await?;
    driver
        .wait_count(
            "[data-test='library-row'] .livemix-selection-mark.livemix-checked",
            2,
        )
        .await?;
    driver.press_key_on(&row(2), "ContextMenu").await?;
    driver
        .wait_texts(".livemix-menu-prompt", ["2 selected"])
        .await?;
    driver
        .wait_count("[data-test='library-move-to']", 0)
        .await?;
    driver.close_menu().await?;
    driver
        .find_one_by("[data-test='library-remove-selected']")
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver.wait_count(CONFIRM, 1).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(CONFIRM, 0).await?;
    driver.wait_count(SELECTED, 2).await?;
    ensure!(driver.focused_test().await?.as_deref() == Some("library-remove-selected"));
    driver
        .find_one_by("[data-test='library-remove-selected']")
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver.wait_count(CONFIRM, 1).await?;
    driver
        .wait_texts(
            ".livemix-menu-prompt",
            ["Remove 2 recordings from the library?"],
        )
        .await?;
    let files = driver.find_all_attrs(ROW, "data-file").await?;
    driver.press_key_with_ctrl(&row(0), "a").await?;
    driver.wait_count(SELECTED, 3).await?;
    driver
        .wait_texts(
            ".livemix-menu-prompt",
            ["Remove 2 recordings from the library?"],
        )
        .await?;
    driver.find_one_by(CONFIRM).await?.click().await?;
    driver.wait_count(ROW, 1).await?;
    for file in files {
        ensure!(
            livemix::Storage::exists(
                session.storage(),
                &std::path::Path::new(livemix::testing::TRACKS).join(file)
            ),
            "Library removal deleted a file"
        );
    }

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **Each selected file appears under its own name while concurrent uploads
/// are still waiting for their responses**, then gives way to the server's
/// authoritative recording rather than briefly disappearing.
#[tracing::instrument(skip_all)]
pub async fn library_imports_are_visible_while_responses_are_delayed(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.delay_library_import_responses(1_500).await?;

    let first = session.write_wav("pending-one.wav", 44_100, 32)?;
    let second = session.write_wav("pending-two.wav", 44_100, 32)?;
    let failed = session.write_wav("pending-broken.wav", 44_100, 32)?;
    std::fs::write(&failed, b"not a wav")?;
    driver
        .library_import(&format!(
            "{}\n{}\n{}",
            first.display(),
            second.display(),
            failed.display()
        ))
        .await?;
    driver.open_library_file_menu().await?;
    driver
        .wait_count(
            "[data-test='library-import'][aria-disabled='true'][aria-busy='true'] .livemix-library-spinner",
            1,
        )
        .await?;
    driver.close_library_file_menu().await?;
    driver
        .wait_count(
            "[data-test='library-import-retry'][disabled][aria-busy='true']",
            3,
        )
        .await?;

    driver
        .wait_texts(
            "[data-test='library-pending-name']",
            ["pending-one.wav", "pending-two.wav", "pending-broken.wav"],
        )
        .await?;
    driver.wait_count("[data-test='library-row']", 0).await?;
    driver
        .wait_texts(
            "[data-test='library-pending-status']",
            ["Importing...", "Importing...", "Importing..."],
        )
        .await?;
    driver.snapshot("library-imports-pending").await?;

    driver
        .wait_count_from("[data-test='library-row']", 0, 2)
        .await?;
    driver
        .wait_texts("[data-test='library-pending-status']", ["Import failed"])
        .await?;
    driver
        .wait_count("[data-test='library-pending-problem']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-import-retry']", 1)
        .await?;
    driver.snapshot("library-import-failed").await?;
    driver
        .find_one_by("[data-test='library-import-dismiss']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='library-pending-import']", 0)
        .await?;
    Ok(())
}

/// **Cards gain columns at wide sizes and expose actions by both pointer and keyboard.**
///
/// The page is too narrow for a side dock at 420px, so the library stands
/// maximized there and goes back into its dock a frame after the page widens.
/// Each size waits for its own placement first, or the menu is asked for with
/// a click aimed where the window was.
#[tracing::instrument(skip_all)]
pub async fn library_cards_are_responsive_and_have_an_accessible_menu(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    for name in ["card-one.wav", "card-two.wav"] {
        let wav = session.write_wav(name, 44_100, 32)?;
        driver.library_import(&wav.display().to_string()).await?;
    }
    driver.wait_count("[data-test='library-row']", 2).await?;
    driver.set_window_size(420, 700).await?;
    driver
        .wait_count("[data-testid='library-recording-details']", 0)
        .await?;
    let maximized = format!("{LIBRARY_WINDOW}.livemix-window-maximized");
    let docked = format!(".livemix-window-dock-right > .livemix-window{LIBRARY_WINDOW}");
    for (width, height, placed, shot) in [
        (420, 700, &maximized, "library-rows-narrow"),
        (1600, 900, &docked, "library-rows-wide"),
    ] {
        driver.set_window_size(width, height).await?;
        driver.wait_count(placed.as_str(), 1).await?;
        let first = driver
            .find_nth("[data-test='library-row']", 0)
            .await?
            .rect()
            .await?;
        let second = driver
            .find_nth("[data-test='library-row']", 1)
            .await?
            .rect()
            .await?;
        ensure!(
            (first.x - second.x).abs() < 1.0 && second.y >= first.y + first.height - 1.0,
            "recordings are not a stable vertical list"
        );
        ensure!(first.height < 80.0, "collapsed recording is not compact");
        driver.snapshot(shot).await?;
    }
    // The details are reached from the keyboard too: the row's own menu
    // key, then its first row, which is Details.
    let first = driver.find_nth(ROW, 0).await?;
    first.focus().await?;
    first.send_keys("\u{e008}\u{e03a}\u{e000}").await?;
    driver
        .wait_count("menu [data-test='library-menu-details']", 1)
        .await?;
    driver.press_key(Key::Down).await?;
    driver.press_key(Key::Enter).await?;
    driver
        .wait_count("[data-testid='library-recording-details']", 1)
        .await?;
    driver.snapshot("library-recording-expanded").await?;
    driver.press_key(Key::Escape).await?;
    driver
        .wait_count("[data-testid='library-recording-details']", 0)
        .await?;

    let row = driver
        .find_nth("[data-test='library-row-heading']", 0)
        .await?;
    row.context_click().await?;
    driver.wait_count("menu", 1).await?;
    let copy = driver
        .find_one_by("[data-test='library-copy-path']")
        .await?;
    assert_eq!(copy.text().await?, "Copy path");
    assert_eq!(
        copy.attr("aria-label").await?,
        "Copy recording path on the server"
    );
    assert_eq!(
        copy.attr("title").await?,
        "Copy recording path on the server"
    );
    driver.press_key(Key::Escape).await?;
    driver.wait_count("menu", 0).await?;
    driver
        .press_key_on("[data-test='library-row']", "ContextMenu")
        .await?;
    driver.wait_count("menu", 1).await?;
    Ok(())
}

/// **A header-length problem offers its destructive repair on the card, and
/// that repair rewrites the WAV rather than only changing library metadata.**
#[tracing::instrument(skip_all)]
pub async fn a_library_check_surfaces_and_repairs_a_wav_header(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    let wav = session.write_wav("repair-header.wav", 44_100, 32)?;
    let mut source = std::fs::read(&wav).context("reading the WAV fixture")?;
    let data_at = source
        .windows(4)
        .position(|bytes| bytes == b"data")
        .context("the WAV fixture has no data chunk")?;
    source[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());
    std::fs::write(&wav, source).context("breaking the WAV fixture's data length")?;

    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;

    driver.show_library_details().await?;
    let file = driver
        .find_one_by("[data-test='library-row']")
        .await?
        .attr("data-file")
        .await?;
    driver.library_menu(0, "library-menu-check").await?;

    driver
        .wait_count("[data-test='library-check-result']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history']", 1)
        .await?;
    let repair = driver
        .find_one_by("button[data-test='library-repair']")
        .await?;
    ensure!(
        repair.attr("title").await?.contains("audio file"),
        "the surfaced repair does not say it changes the audio file"
    );
    ensure!(
        repair
            .attr("class")
            .await?
            .split_whitespace()
            .any(|class| class == "plinth-danger"),
        "the surfaced destructive repair does not use the danger button variant"
    );

    // `busy` folds in a recording-operation snapshot the desk only refreshes
    // on its own 100ms broadcast tick (`crates/livemix/src/web.rs`'s
    // `operation_updates`), which can still read "running" for a moment
    // after the check's own direct response already drew the result read
    // above. Poll past that settling window rather than reading the
    // disabled state once.
    driver
        .wait_until(
            "the repair control to leave its busy state now the check has answered",
            async || {
                Ok(driver
                    .find_one_by("button[data-test='library-repair']")
                    .await?
                    .attr("disabled")
                    .await?
                    .is_empty())
            },
        )
        .await
        .context("the idle repair is disabled")?;

    let repair = driver
        .find_one_by("button[data-test='library-repair']")
        .await?;
    let native_disabled = !repair.attr("disabled").await?.is_empty();
    let visual_disabled = repair
        .attr("class")
        .await?
        .split_whitespace()
        .any(|class| class == "livemix-disabled");
    ensure!(
        native_disabled == visual_disabled,
        "the repair's native and visual disabled states disagree"
    );
    repair.click().await?;
    driver
        .wait_count("[data-test='library-repair-confirm']", 1)
        .await?;
    driver.snapshot("library-repair-confirm-docked").await?;
    driver
        .find_one_by("[data-test='library-repair-confirm']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='library-check-result']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-history-entry']", 2)
        .await?;
    driver
        .find_one_by_xpath("//*[@data-test='library-history-action'][.='Repaired']")
        .await?;

    let stored = session
        .storage()
        .read(&std::path::Path::new(livemix::testing::TRACKS).join(file))
        .context("reading the repaired library WAV")?;
    let data_at = stored
        .windows(4)
        .position(|bytes| bytes == b"data")
        .context("the repaired WAV has no data chunk")?;
    let declared = u32::from_le_bytes(stored[data_at + 4..data_at + 8].try_into()?);
    let actual = u32::try_from(stored.len() - data_at - 8)?;
    assert_eq!(
        declared, actual,
        "repair did not rewrite the WAV data length"
    );
    Ok(())
}

/// **A file whose ordinary repair would lose data instead offers a
/// quantified preview, and an explicit, separately confirmed action carries
/// it out.** The fixture is the same wrapped header as
/// [`a_library_check_surfaces_and_repairs_a_wav_header`], with a `LIST`
/// chunk spliced in ahead of it -- standing in for an imported file's own
/// metadata, which this crate's own writer has nowhere to carry through a
/// rewrite.
pub async fn a_library_check_offers_a_quantified_loss_preview_before_repairing(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    let wav = session.write_wav("repair-loss.wav", 44_100, 32)?;
    let mut source = std::fs::read(&wav).context("reading the WAV fixture")?;

    let data_at = source
        .windows(4)
        .position(|bytes| bytes == b"data")
        .context("the WAV fixture has no data chunk")?;
    source[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());

    let fmt_at = source
        .windows(4)
        .position(|bytes| bytes == b"fmt ")
        .context("the WAV fixture has no fmt chunk")?;
    let mut extra = b"LIST".to_vec();
    extra.extend_from_slice(&4u32.to_le_bytes());
    extra.extend_from_slice(b"INFO");
    source.splice(fmt_at..fmt_at, extra);

    std::fs::write(&wav, source)
        .context("breaking the WAV fixture's data length and adding a LIST chunk")?;

    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;

    driver.show_library_details().await?;
    let file = driver
        .find_one_by("[data-test='library-row']")
        .await?
        .attr("data-file")
        .await?;

    driver.library_menu(0, "library-menu-check").await?;
    driver
        .wait_count("[data-test='library-check-result']", 1)
        .await?;

    let summary = driver
        .find_one_by("[data-test='library-repair-loss-summary']")
        .await?
        .text()
        .await?;
    ensure!(
        summary.contains("12 B"),
        "the loss summary should name the actual discarded byte count: {summary}"
    );

    driver
        .find_one_by("[data-test='library-repair-loss-details'] summary")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='library-repair-loss-details'] li", 1)
        .await?;
    let detail = driver
        .find_one_by("[data-test='library-repair-loss-details'] li")
        .await?
        .text()
        .await?;
    ensure!(
        detail.contains("LIST") && detail.contains("12 B"),
        "the itemized detail should name the chunk and its byte count, not just a total: {detail}"
    );

    let repair = driver
        .find_one_by("[data-test='library-repair-loss']")
        .await?;
    ensure!(
        repair
            .attr("class")
            .await?
            .split_whitespace()
            .any(|class| class == "plinth-danger"),
        "the loss-accepting repair should use the danger button variant"
    );
    repair.click().await?;

    driver
        .wait_count("[data-test='library-repair-loss-confirm']", 1)
        .await?;
    driver
        .snapshot("library-repair-loss-confirm-docked")
        .await?;
    driver
        .find_one_by("[data-test='library-repair-loss-confirm']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='library-check-result']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-history-entry']", 2)
        .await?;
    driver
        .find_one_by_xpath("//*[@data-test='library-history-action'][.='Repaired']")
        .await?;

    let outcome = driver
        .find_one_by_xpath(
            "//*[@data-test='library-history-entry']\
             [.//*[@data-test='library-history-action'][.='Repaired']]\
             //*[@data-test='library-history-detail']",
        )
        .await?
        .text()
        .await?;
    ensure!(
        outcome.contains("12 B"),
        "file history should quantify the loss somewhere it can be read back: {outcome}"
    );

    let stored = session
        .storage()
        .read(&std::path::Path::new(livemix::testing::TRACKS).join(&file))
        .context("reading the repaired library WAV")?;
    ensure!(
        !stored.windows(4).any(|bytes| bytes == b"LIST"),
        "the accepted rewrite should have actually dropped the LIST chunk it previewed"
    );

    let data_at = stored
        .windows(4)
        .position(|bytes| bytes == b"data")
        .context("the repaired WAV has no data chunk")?;
    let declared = u32::from_le_bytes(stored[data_at + 4..data_at + 8].try_into()?);
    let actual = u32::try_from(stored.len() - data_at - 8)?;
    assert_eq!(
        declared, actual,
        "the explicit repair did not rewrite the WAV data length"
    );

    Ok(())
}

/// **A long file history stays a bounded, readable page rather than an
/// unbounded scroll.** Completed entries page ten at a time, newest first;
/// a still-running operation pins above the pages regardless of which one is
/// open, so it is never a page navigation away, and finishing it reconciles
/// into whichever page it belongs on instead of resetting the reader to the
/// newest. Long diagnostic text wraps and is height-capped rather than
/// growing the row, and stays selectable the way d211728c's own history text
/// does, at docked and floating widths.
pub async fn library_history_pages_a_long_log_and_keeps_it_readable(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const PAGE_SIZE: usize = 10;

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    let wav = session.write_wav("paginated-history.wav", 44_100, 32)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    driver.show_library_details().await?;
    let file = driver
        .find_one_by("[data-test='library-row']")
        .await?
        .attr("data-file")
        .await?;
    let path = std::path::Path::new(livemix::testing::TRACKS).join(&file);

    driver.show_library_details().await?;
    driver
        .wait_count("[data-test='library-history']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history-empty']", 1)
        .await?;

    for shown in 1..=PAGE_SIZE + 1 {
        driver.library_menu(0, "library-menu-check").await?;
        driver
            .wait_count("[data-test='library-history-entry']", shown.min(PAGE_SIZE))
            .await?;
        driver
            .wait_library_menu_row("[data-test='library-menu-check']:not([aria-disabled='true'])")
            .await?;
    }

    // 11 completed entries make two pages; the range names them and the
    // reader starts on the newest.
    driver
        .wait_count("[data-test='library-history-pagination']", 1)
        .await?;
    let range = driver
        .find_one_by("[data-test='library-history-range']")
        .await?
        .text()
        .await?;
    ensure!(
        range == "1-10 of 11",
        "unexpected initial page range: {range}"
    );
    driver
        .wait_count("[data-test='library-history-prev'][disabled]", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history-next']:not([disabled])", 1)
        .await?;

    // Page to the oldest entry.
    driver
        .press_nth("[data-test='library-history-next']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-history-entry']", 1)
        .await?;
    let range = driver
        .find_one_by("[data-test='library-history-range']")
        .await?
        .text()
        .await?;
    ensure!(
        range == "11-11 of 11",
        "unexpected range after paging: {range}"
    );
    driver
        .wait_count("[data-test='library-history-next'][disabled]", 1)
        .await?;

    // Start a 12th check with its file read held open, so the operation
    // stays visibly pending while the reader is on the older page.
    let gate = session.storage().hold_reads(&path, 0);
    driver.library_menu(0, "library-menu-check").await?;
    driver
        .wait_count("[data-test='library-history-pending']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history-entry']", 2)
        .await?;
    let range_while_pending = driver
        .find_one_by("[data-test='library-history-range']")
        .await?
        .text()
        .await?;
    ensure!(
        range_while_pending == "11-11 of 11",
        "an unreconciled pending row should not move the page the reader is \
         on: {range_while_pending}"
    );
    driver
        .snapshot("library-history-pending-while-paged")
        .await?;

    gate.allow_through(u64::MAX);
    driver
        .wait_count("[data-test='library-history-pending']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-history-entry']", 2)
        .await?;
    let range_after = driver
        .find_one_by("[data-test='library-history-range']")
        .await?
        .text()
        .await?;
    ensure!(
        range_after == "11-12 of 12",
        "the finished operation should reconcile onto the page it belongs \
         on, not reset the reader to page one: {range_after}"
    );

    for narrow in [false, true] {
        if narrow {
            let panel = driver
                .find_one_by("[data-testid='library-recording-details']")
                .await?;
            driver.set_style(&panel, "width", "320px").await?;
            driver
                .wait_until("the dialog reaches 320px", async || {
                    Ok((panel.rect().await?.width - 320.0).abs() < 1.0)
                })
                .await?;
            driver
                .wait_count("[data-test='library-history-entry']", 2)
                .await?;
        }

        let detail = driver
            .find_first("[data-test='library-history-detail']")
            .await?;
        ensure!(
            driver.computed(&detail, "", "overflow-wrap").await? == "anywhere",
            "long history detail text should wrap rather than overflow the row"
        );

        let bounds = detail.rect().await?;
        driver.watch_text_selection().await?;
        detail
            .drag_from_by(
                -(bounds.width as i64 / 2) + 2,
                -(bounds.height as i64 / 2) + 4,
                60,
                0,
            )
            .await?;
        driver.drop_held().await?;
        let selected = driver.text_selection().await?;
        let drags = driver.recording_drags().await?;
        ensure!(
            !selected.trim().is_empty(),
            "paginated history text could not be selected"
        );
        ensure!(drags == 0, "selecting history started a recording drag");

        // A size no real check outcome produces on its own: force the cap
        // well below the entry's natural height and confirm it actually
        // clips instead of growing the row.
        driver.set_style(&detail, "max-height", "20px").await?;
        let capped = detail.rect().await?;
        ensure!(
            capped.height <= 24.0,
            "a detail forced past its cap should stay clipped rather than \
             grow the row: {}",
            capped.height
        );
        driver.set_style(&detail, "max-height", "").await?;

        driver
            .snapshot(if narrow {
                "library-history-pagination-narrow"
            } else {
                "library-history-pagination-wide"
            })
            .await?;
    }

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn batch_disk_deletion_keeps_its_confirmed_selection(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    for name in ["delete-one.wav", "delete-two.wav", "keep.wav"] {
        let wav = session.write_wav(name, 44_100, 32)?;
        driver.library_import(&wav.display().to_string()).await?;
    }
    driver.wait_count(ROW, 3).await?;
    let ids = driver.find_all_attrs(ROW, "data-recording-id").await?;
    let files = driver.find_all_attrs(ROW, "data-file").await?;
    let row = |n: usize| format!("[data-recording-id='{}']", ids[n]);
    for n in [0, 1] {
        driver
            .find_one_by(&format!(
                "{} [data-test='library-recording-playback']",
                row(n)
            ))
            .await?
            .extend_click()
            .await?;
    }
    driver.wait_count(SELECTED, 2).await?;
    driver
        .find_one_by("[data-test='library-delete-selected']")
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver
        .wait_texts(
            ".livemix-menu-prompt",
            ["Delete 2 recordings from the disk?"],
        )
        .await?;
    driver.press_key(Key::Escape).await?;
    driver
        .wait_count("[data-test='library-delete-confirm']", 0)
        .await?;
    driver.wait_count(SELECTED, 2).await?;
    ensure!(driver.focused_test().await?.as_deref() == Some("library-delete-selected"));
    driver
        .find_one_by("[data-test='library-delete-selected']")
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver
        .wait_count("[data-test='library-delete-confirm']", 1)
        .await?;
    driver.press_key_with_ctrl(&row(2), "a").await?;
    driver.wait_count(SELECTED, 3).await?;
    driver
        .wait_texts(
            ".livemix-menu-prompt",
            ["Delete 2 recordings from the disk?"],
        )
        .await?;
    driver
        .press_nth("[data-test='library-delete-confirm']", 0)
        .await?;
    driver.wait_count(ROW, 1).await?;
    driver.wait_count(&row(2), 1).await?;
    let takes = std::path::Path::new(livemix::testing::TRACKS);
    for (n, file) in files.iter().enumerate() {
        ensure!(
            livemix::Storage::exists(session.storage(), &takes.join(file)) == (n == 2),
            "disk deletion reached the wrong set: {file}"
        );
    }
    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// Opening a missing waveform queues visible work, and its final result reaches
/// the lane even after the normal no-data retry budget has elapsed.
pub async fn a_missing_waveform_rebuilds_in_activity_and_appears_without_another_click(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;
    super::tracks::one_lane(driver).await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    let wav = session.write_wav("automatic-waveform.wav", 48_000, 131_072)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count(ROW, 1).await?;
    let row = driver.find_one_by(ROW).await?;
    let id: api::RecordingId = row.attr("data-recording-id").await?.parse()?;
    let path = std::path::Path::new(livemix::testing::TRACKS).join(row.attr("data-file").await?);
    let summary = livemix::testing::peaks_path(id);
    session.storage().remove(&summary)?;
    let length = session.storage().read(&path)?.len() as u64;
    let gate = session.storage().hold_reads(&path, length / 3);
    let recording = driver
        .find_one_by("[data-test='library-recording-playback']")
        .await?;
    let timeline = driver
        .find_one_by("[data-test='lane'] .livemix-tracks-timeline")
        .await?;
    driver.drag_onto(&recording, &timeline).await?;
    driver.wait_count("[data-test='take']", 1).await?;
    let bar =
        "[data-window='library'] .livemix-library-card > [data-test='recording-progress'] progress";
    driver.wait_count(bar, 1).await?;
    driver
        .wait_until("automatic rebuild reports measured progress", async || {
            let value = driver
                .find_one_by(bar)
                .await?
                .attr("value")
                .await?
                .parse::<f64>()?;
            Ok(value > 0.0 && value < 100.0)
        })
        .await?;
    driver.snapshot("automatic-waveform-progress").await?;
    // Stay pending beyond all five bounded empty retries (7.75 seconds).
    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    ensure!(
        !session.storage().exists(&summary),
        "gated job unexpectedly finished"
    );
    drop(gate);
    let canvas = "[data-test='take'] canvas.livemix-tracks-wave[data-peak-count]";
    driver
        .wait_until("completed automatic waveform appears", async || {
            let Some(canvas) = driver.find_all(By::Css(canvas)).await?.into_iter().next() else {
                return Ok(false);
            };
            Ok(canvas.attr("data-peak-count").await?.parse::<usize>()? > 0)
        })
        .await?;
    ensure!(
        session.storage().exists(&summary),
        "automatic rebuild did not store its ID summary"
    );
    driver.wait_count(bar, 0).await?;
    driver.snapshot("automatic-waveform-complete").await?;
    Ok(())
}

/// **A new waveforms folder is used at once and kept.** Without a restart a
/// take's waveform is rebuilt in the new folder the next time it is drawn,
/// the old folder keeps what it had, and the setting survives a restart.
pub async fn a_moved_waveforms_folder_is_refilled_and_kept(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use super::settings::{SETTINGS_ENTRY, SETTINGS_TAB, TRACKS_PAGE};
    use livemix::Storage;

    const FIELD: &str = "[data-test='peaks-directory']";
    const IN_USE: &str = "[data-test='peaks-directory-in-use']";
    const CANVAS: &str = "[data-test='take'] canvas.livemix-tracks-wave[data-peak-count]";
    const MOVED: &str = "/livemix-moved-peaks";

    async fn drawn(driver: &TestDriver, what: &str) -> Result<()> {
        driver
            .wait_until(what, async || {
                let Some(canvas) = driver.find_all(By::Css(CANVAS)).await?.into_iter().next()
                else {
                    return Ok(false);
                };
                Ok(canvas.attr("data-peak-count").await?.parse::<usize>()? > 0)
            })
            .await
    }

    async fn in_use(driver: &TestDriver, want: &str) -> Result<()> {
        let waited = driver
            .wait_until("the waveforms folder in use", async || {
                Ok(driver.find_one_by(IN_USE).await?.text().await?.trim() == want)
            })
            .await;

        if waited.is_err() {
            let showing = driver.find_one_by(IN_USE).await?.text().await?;
            bail!("the waveforms folder in use reads {showing:?}, not {want:?}");
        }

        Ok(())
    }

    super::tracks::one_lane(driver).await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    let wav = session.write_wav("moved-waveform.wav", 48_000, 48_000)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count(ROW, 1).await?;
    let id: api::RecordingId = driver
        .find_one_by(ROW)
        .await?
        .attr("data-recording-id")
        .await?
        .parse()?;

    let recording = driver
        .find_one_by("[data-test='library-recording-playback']")
        .await?;
    let timeline = driver
        .find_one_by("[data-test='lane'] .livemix-tracks-timeline")
        .await?;
    driver.drag_onto(&recording, &timeline).await?;
    driver.wait_count("[data-test='take']", 1).await?;
    drawn(driver, "the take's waveform from the first folder").await?;

    let old = livemix::testing::peaks_path(id);
    let moved = livemix::testing::peaks_path_in(std::path::Path::new(MOVED), id);
    ensure!(
        session.storage().exists(&old),
        "no summary in the first folder"
    );
    ensure!(
        !session.storage().exists(&moved),
        "a summary before the move"
    );

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, TRACKS_PAGE).await?;
    in_use(driver, livemix::testing::PEAKS).await?;

    let field = driver.find_one_by(FIELD).await?;
    field.clear().await?;
    field.send_keys(&format!("{MOVED}\u{e007}")).await?;
    in_use(driver, MOVED).await?;

    driver.reload().await?;
    driver.wait_window("tracks").await?;
    driver
        .wait_until("the waveform to be rebuilt in the new folder", async || {
            Ok(session.storage().exists(&moved))
        })
        .await?;
    drawn(driver, "the take's waveform after the move").await?;
    ensure!(session.storage().exists(&old), "the old folder was emptied");

    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.wait_window("tracks").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, TRACKS_PAGE).await?;
    in_use(driver, MOVED).await?;
    let kept = driver.find_one_by(FIELD).await?.value().await?;
    ensure!(kept == MOVED, "the field holds {kept:?} after a restart");

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

pub async fn waveform_activity_geometry_stays_stable_through_progress(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    use livemix::Storage;
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    let wav = session.write_wav("geometry.wav", 48_000, 131_072)?;
    driver.library_import(&wav.display().to_string()).await?;
    driver.wait_count(ROW, 1).await?;
    driver.library_rename(0, "A very long waveform recording name that must stay on one truncated line throughout rebuilding").await?;
    let file = driver.find_one_by(ROW).await?.attr("data-file").await?;
    let path = std::path::Path::new(livemix::testing::TRACKS).join(file);
    let length = session.storage().read(&path)?.len() as u64;
    const MENU: &str = "[data-test='library-activity-menu']";
    const TRIGGER: &str = "[data-test='library-activity']";
    const BAR: &str = "[data-test='library-activity-operation'] progress";
    for (size, width) in [("docked", None), ("wide", Some(704)), ("narrow", Some(320))] {
        if size == "wide" {
            driver.press_nth(LIBRARY_FLOAT, 0).await?;
        }
        let panel = driver.find_one_by(LIBRARY_WINDOW).await?;
        if let Some(width) = width {
            driver.set_style(&panel, "left", "100px").await?;
            driver.set_style(&panel, "min-width", "0").await?;
            driver
                .set_style(&panel, "width", &format!("{width}px"))
                .await?;
            driver
                .wait_until("library reaches the requested width", async || {
                    Ok((panel.rect().await?.width - f64::from(width)).abs() < 1.0)
                })
                .await?;
        }
        let bounds = panel.rect().await?;
        let gate = session.storage().hold_reads(&path, 0);
        driver.library_menu(0, "library-menu-rebuild").await?;
        driver.close_menu().await?;
        driver
            .wait_count("[data-test='library-activity'][aria-busy='true']", 1)
            .await?;
        driver.open_library_activity().await?;
        let initial = driver.find_one_by(MENU).await?.rect().await?;
        let anchor = driver.find_one_by(TRIGGER).await?.rect().await?;
        for (phase, fraction) in [("unknown", 0), ("early", 8), ("middle", 50), ("late", 95)] {
            if fraction > 0 {
                gate.allow_through(length * fraction / 100);
                driver
                    .wait_until("progress reaches next measured phase", async || {
                        let values = driver.find_all_attrs(BAR, "value").await?;
                        Ok(values
                            .first()
                            .and_then(|value| value.parse::<f64>().ok())
                            .is_some_and(|v| v > (fraction as f64 - 5.0)))
                    })
                    .await?;
            }
            let menu = driver.find_one_by(MENU).await?.rect().await?;
            let trigger = driver.find_one_by(TRIGGER).await?.rect().await?;
            ensure!(
                (menu.x - initial.x).abs() < 0.5
                    && (menu.y - initial.y).abs() < 0.5
                    && (menu.width - initial.width).abs() < 0.5
                    && (menu.height - initial.height).abs() < 0.5,
                "{size}/{phase}: activity menu moved from {initial:?} to {menu:?}"
            );
            ensure!(
                (trigger.x - anchor.x).abs() < 0.5
                    && (trigger.y - anchor.y).abs() < 0.5
                    && (trigger.width - anchor.width).abs() < 0.5
                    && (trigger.height - anchor.height).abs() < 0.5,
                "{size}/{phase}: activity trigger moved"
            );
            ensure!(
                menu.x >= bounds.x && menu.x + menu.width <= bounds.x + bounds.width,
                "{size}/{phase}: menu {menu:?} escapes Library {bounds:?}"
            );
            let text = driver
                .find_one_by(
                    "[data-test='library-activity-operation'] .livemix-library-activity-file",
                )
                .await?
                .rect()
                .await?;
            let bar = driver.find_one_by(BAR).await?.rect().await?;
            ensure!(
                text.x >= menu.x
                    && text.x + text.width <= menu.x + menu.width
                    && bar.width >= 100.0,
                "{size}/{phase}: filename or progress region does not fit"
            );
            driver
                .snapshot(&format!("waveform-activity-{size}-{phase}"))
                .await?;
        }
        drop(gate);
        driver
            .wait_count("[data-test='library-activity-none']", 1)
            .await?;
        let menu = driver.find_one_by(MENU).await?.rect().await?;
        let trigger = driver.find_one_by(TRIGGER).await?.rect().await?;
        ensure!(
            (menu.x - initial.x).abs() < 0.5
                && (menu.y - initial.y).abs() < 0.5
                && (menu.width - initial.width).abs() < 0.5
                && (menu.height - initial.height).abs() < 0.5,
            "{size}/complete: activity menu moved from {initial:?} to {menu:?}"
        );
        ensure!(
            (trigger.x - anchor.x).abs() < 0.5
                && (trigger.y - anchor.y).abs() < 0.5
                && (trigger.width - anchor.width).abs() < 0.5
                && (trigger.height - anchor.height).abs() < 0.5,
            "{size}/complete: activity trigger moved from {anchor:?} to {trigger:?}"
        );
        driver
            .snapshot(&format!("waveform-activity-{size}-complete"))
            .await?;
        driver.close_menu().await?;
    }
    Ok(())
}

/// **Selecting recordings never moves a row.** Neighbouring selected rows
/// join into one block with a thin divider, and the join and the split
/// leave every row's top and height where they were.
#[tracing::instrument(skip_all)]
pub async fn joining_and_splitting_a_selection_keeps_every_row_in_place(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const SELECTED: &str = "[data-test='library-row'][aria-selected='true']";

    async fn rows(driver: &TestDriver) -> Result<Vec<(f64, f64)>> {
        let mut out = Vec::new();

        for row in driver.find_all(By::Css(ROW)).await? {
            let rect = row.rect().await?;
            out.push((rect.y, rect.height));
        }

        Ok(out)
    }

    async fn unmoved(driver: &TestDriver, before: &[(f64, f64)], step: &str) -> Result<()> {
        let after = rows(driver).await?;
        ensure!(
            after.len() == before.len(),
            "{step}: row count changed from {} to {}",
            before.len(),
            after.len()
        );

        for (n, (a, b)) in before.iter().zip(&after).enumerate() {
            ensure!(
                (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01,
                "{step}: row {n} moved from top {} height {} to top {} height {}",
                a.0,
                a.1,
                b.0,
                b.1
            );
        }

        Ok(())
    }

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    for name in [
        "row-one.wav",
        "row-two.wav",
        "row-three.wav",
        "row-four.wav",
    ] {
        let wav = session.write_wav(name, 44_100, 32)?;
        driver.library_import(&wav.display().to_string()).await?;
    }

    driver.wait_count(ROW, 4).await?;
    let ids = driver.find_all_attrs(ROW, "data-recording-id").await?;
    let row = |n: usize| format!("[data-recording-id='{}']", ids[n]);
    let name = |n: usize| format!("{} [data-test='library-recording-title']", row(n));

    for layout in ["docked", "wide"] {
        if layout == "wide" {
            driver.press_nth(LIBRARY_FLOAT, 0).await?;
            driver
                .wait_count(".livemix-window-floating[data-window='library']", 1)
                .await?;
            let panel = driver.find_one_by(LIBRARY_WINDOW).await?;
            driver.set_style(&panel, "left", "100px").await?;
            driver.set_style(&panel, "width", "704px").await?;
        }

        driver
            .wait_until("the rows to settle", async || {
                let first = rows(driver).await?;
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                Ok(first == rows(driver).await?)
            })
            .await?;
        let before = rows(driver).await?;

        driver.find_one_by(&name(0)).await?.extend_click().await?;
        driver.wait_count(SELECTED, 1).await?;
        unmoved(driver, &before, &format!("{layout} select")).await?;

        driver.find_one_by(&name(1)).await?.extend_click().await?;
        driver.wait_count(SELECTED, 2).await?;
        unmoved(driver, &before, &format!("{layout} join")).await?;

        let divider = driver.find_one_by(&row(1)).await?.css("box-shadow").await?;
        ensure!(
            divider.contains("inset"),
            "{layout}: joined row has no divider: {divider}"
        );
        let corner = driver
            .find_one_by(&row(0))
            .await?
            .css("border-bottom-left-radius")
            .await?;
        ensure!(
            corner == "0px",
            "{layout}: joined row keeps a rounded bottom: {corner}"
        );

        driver.find_one_by(&name(2)).await?.shift_click().await?;
        driver.wait_count(SELECTED, 3).await?;
        unmoved(driver, &before, &format!("{layout} shift-extend")).await?;
        driver
            .snapshot(&format!("library-joined-selection-{layout}"))
            .await?;

        driver.find_one_by(&name(1)).await?.extend_click().await?;
        driver.wait_count(SELECTED, 2).await?;
        unmoved(driver, &before, &format!("{layout} split")).await?;

        driver.press_key_with_ctrl(&row(0), "a").await?;
        driver.wait_count(SELECTED, 4).await?;
        unmoved(driver, &before, &format!("{layout} select all")).await?;

        driver.press_key(Key::Escape).await?;
        driver.wait_count(SELECTED, 0).await?;
        unmoved(driver, &before, &format!("{layout} clear")).await?;
    }

    Ok(())
}
