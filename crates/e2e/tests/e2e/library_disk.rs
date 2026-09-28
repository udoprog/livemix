//! The Library's folders and names being rows, while a recording's audio
//! stays where the desk keeps it.

use std::path::Path;

use e2e::prelude::*;
use livemix::Storage;

const LIBRARY_ENTRY: &str = "toolbar-library";
const LIBRARY_WINDOW: &str = "[data-window='library']";
const LIBRARY_ROW: &str = "[data-test='library-row']";
const TITLE: &str = "[data-test='library-recording-title']";
const RENAME_FIELD: &str = "[data-test='library-rename-field']";
const RENAME_PROBLEM: &str = "[data-test='library-rename-editor-problem']";

/// Wait until `what` is true of the desk's takes folder.
async fn wait_disk(
    driver: &TestDriver,
    session: &Session,
    what: &str,
    check: impl Fn(&livemix::storage::Memory) -> bool,
) -> Result<()> {
    driver
        .wait_until(format_args!("{what}"), async || {
            Ok(check(session.storage()))
        })
        .await
}

/// Rename recording `id` from its menu, typing `name` over what the field
/// holds.
async fn rename(driver: &TestDriver, id: api::RecordingId, name: &str) -> Result<()> {
    driver
        .context_press_nth(
            &format!("[data-test='library-row'][data-recording-id='{id}']"),
            0,
        )
        .await?;
    driver
        .press_nth("[data-test='library-menu-rename']", 0)
        .await?;
    driver
        .find_one_by(RENAME_FIELD)
        .await?
        .send_keys(&format!("{name}\u{e007}"))
        .await
}

/// **Making a folder, filing a recording into it and renaming it change the
/// Library and never the disk**: the audio stays where the desk keeps it and
/// no folder is made beside it. A name another recording in that folder has
/// is refused by the desk and the reason is shown in the field; a name that
/// cannot be one is caught before it is sent, and shown the same way.
#[tracing::instrument(skip_all)]
pub async fn library_folders_and_names_leave_the_audio_where_it_is(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let takes = Path::new(livemix::testing::TRACKS);
    let dropped = session.add_take("dropped.wav", 44_100, 441)?;
    let audio = session.take_path(dropped);
    let untouched =
        |disk: &livemix::storage::Memory| disk.exists(&audio) && !disk.is_dir(&takes.join("Drums"));

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.wait_texts(TITLE, ["dropped"]).await?;

    driver
        .library_file_command("[data-test='library-new-folder-action']")
        .await?;
    driver
        .find_one_by("[data-test='library-new-folder']")
        .await?
        .send_keys("Drums/Kit")
        .await?;
    driver
        .press_nth("[data-test='library-create-folder']", 0)
        .await?;
    driver.wait_count("[data-folder='Drums']", 1).await?;

    let recording = driver
        .find_one_by("[data-test='library-recording-playback']")
        .await?;
    let folder = driver.find_one_by("[data-folder='Drums']").await?;
    driver.drag_onto(&recording, &folder).await?;
    driver.wait_count(LIBRARY_ROW, 0).await?;
    driver
        .press_nth(
            "[data-folder='Drums'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    let recording = driver
        .find_one_by("[data-test='library-recording-playback']")
        .await?;
    let folder = driver.find_one_by("[data-folder='Drums/Kit']").await?;
    driver.drag_onto(&recording, &folder).await?;
    driver.wait_count(LIBRARY_ROW, 0).await?;
    driver
        .find_one_by("[data-test='library-folder-search']")
        .await?
        .send_keys("Drums/Kit")
        .await?;
    driver
        .press_nth("[data-test='library-folder-match']", 0)
        .await?;
    driver
        .wait_count("[data-folder='Drums/Kit'] [data-test='library-row']", 1)
        .await?;

    rename(driver, dropped, "Kick").await?;
    driver.wait_texts(TITLE, ["Kick"]).await?;
    wait_disk(driver, session, "the audio to stay where it is", untouched).await?;

    session.add_take("Drums/Kit/Snare.wav", 44_100, 441)?;
    driver
        .wait_count("[data-folder='Drums/Kit'] [data-test='library-row']", 2)
        .await?;

    rename(driver, dropped, "Snare").await?;
    driver.wait_count(RENAME_PROBLEM, 1).await?;
    let said = driver.find_one_by(RENAME_PROBLEM).await?.text().await?;
    ensure!(
        said.contains("already in this folder"),
        "the field does not say the name is taken: {said:?}"
    );

    driver
        .find_one_by(RENAME_FIELD)
        .await?
        .send_keys("?\u{e007}")
        .await?;
    driver
        .wait_until(
            format_args!("the field to say the name cannot be a file's"),
            async || {
                let said = driver.find_one_by(RENAME_PROBLEM).await?.text().await?;
                Ok(said.contains("cannot start with a dot"))
            },
        )
        .await?;

    driver.press_key(Key::Escape).await?;
    driver.wait_count(RENAME_FIELD, 0).await?;
    driver
        .wait_texts(
            &format!("[data-recording-id='{dropped}'] {TITLE}"),
            ["Kick"],
        )
        .await?;
    wait_disk(driver, session, "the audio to stay where it is", untouched).await?;

    Ok(())
}

/// Make a folder with the +folder on `inside`, naming it `name` in place.
async fn add_folder(driver: &TestDriver, inside: &str, name: &str) -> Result<()> {
    let folder = format!("[data-folder='{inside}']");

    driver
        .press_nth(
            &format!("{folder} > .folder-heading [data-test='library-folder-add']"),
            0,
        )
        .await?;
    driver
        .find_one_by(&format!("{folder} [data-test='library-new-folder']"))
        .await?
        .send_keys(name)
        .await?;
    driver
        .press_nth(&format!("{folder} [data-test='library-create-folder']"), 0)
        .await
}

/// **A folder's own +folder makes a folder inside it**, named where it will
/// stand, and the new one is drawn inside its parent. The folder being shown
/// draws no heading of its own, so the top one is made from File's new
/// folder instead.
#[tracing::instrument(skip_all)]
pub async fn a_folder_is_made_inside_a_folder_from_its_own_button(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    session.add_take("dropped.wav", 44_100, 441)?;

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;

    driver
        .library_file_command("[data-test='library-new-folder-action']")
        .await?;
    driver
        .find_one_by("[data-test='library-new-folder']")
        .await?
        .send_keys("Drums")
        .await?;
    driver.press_key(Key::Enter).await?;
    driver.wait_count("[data-folder='Drums']", 1).await?;
    driver
        .wait_count("[data-folder=''] [data-folder='Drums']", 1)
        .await?;

    add_folder(driver, "Drums", "Kit").await?;
    driver.wait_count("[data-folder='Drums/Kit']", 0).await?;
    driver
        .press_nth(
            "[data-folder='Drums'] [data-test='library-select-folder']",
            0,
        )
        .await?;
    driver
        .wait_count("[data-folder='Drums'] [data-folder='Drums/Kit']", 1)
        .await?;
    driver
        .wait_texts(
            "[data-folder='Drums/Kit'] > .folder-heading .folder-label",
            ["Kit"],
        )
        .await?;

    Ok(())
}
