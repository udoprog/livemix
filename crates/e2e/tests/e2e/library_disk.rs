//! The Library's folders and names being the takes folder's own directories
//! and files.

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

/// Rename the one recording from its menu, typing `name` over what the field
/// holds.
async fn rename(driver: &TestDriver, name: &str) -> Result<()> {
    driver
        .context_press_nth("[data-test='library-row']", 0)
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

/// **A folder made in the Library is a folder on the disk, filing a
/// recording moves its file there, and renaming it renames the file** --
/// keeping its ending. A name the disk already has is refused by the desk
/// and the reason is shown in the field; a name no file can have is caught
/// before it is sent, and shown the same way.
#[tracing::instrument(skip_all)]
pub async fn library_folders_and_names_are_the_takes_folders_own(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let takes = Path::new(livemix::testing::TRACKS);

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    session.put_take("dropped.wav", 44_100, 441)?;
    driver.open_library_file_menu().await?;
    driver.press_nth("[data-test='library-refresh']", 0).await?;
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
    wait_disk(
        driver,
        session,
        "the folder to be made on the disk",
        |disk| disk.is_dir(&takes.join("Drums/Kit")),
    )
    .await?;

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
    wait_disk(
        driver,
        session,
        "the file to move into the folder",
        |disk| {
            disk.exists(&takes.join("Drums/Kit/dropped.wav"))
                && !disk.exists(&takes.join("dropped.wav"))
        },
    )
    .await?;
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

    rename(driver, "Kick").await?;
    wait_disk(driver, session, "the file to be renamed", |disk| {
        disk.exists(&takes.join("Drums/Kit/Kick.wav"))
    })
    .await?;
    driver.wait_texts(TITLE, ["Kick"]).await?;

    session.put_take("Drums/Kit/Snare.wav", 44_100, 441)?;

    rename(driver, "Snare").await?;
    driver.wait_count(RENAME_PROBLEM, 1).await?;
    let said = driver.find_one_by(RENAME_PROBLEM).await?.text().await?;
    ensure!(
        said.contains("already in this folder"),
        "the field does not say the name is taken: {said:?}"
    );
    ensure!(
        session.storage().exists(&takes.join("Drums/Kit/Kick.wav")),
        "a refused rename moved the file"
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
    driver.wait_texts(TITLE, ["Kick"]).await?;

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
/// stand, and the new one is drawn inside its parent and made inside its
/// directory. The folder being shown draws no heading of its own, so the top
/// one is made from File's new folder instead.
#[tracing::instrument(skip_all)]
pub async fn a_folder_is_made_inside_a_folder_from_its_own_button(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let takes = Path::new(livemix::testing::TRACKS);

    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    session.put_take("dropped.wav", 44_100, 441)?;
    driver.open_library_file_menu().await?;
    driver.press_nth("[data-test='library-refresh']", 0).await?;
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
    wait_disk(driver, session, "the top folder's new folder", |disk| {
        disk.is_dir(&takes.join("Drums"))
    })
    .await?;
    driver.wait_count("[data-folder='Drums']", 1).await?;
    driver
        .wait_count("[data-folder=''] [data-folder='Drums']", 1)
        .await?;

    add_folder(driver, "Drums", "Kit").await?;
    wait_disk(driver, session, "the folder made inside Drums", |disk| {
        disk.is_dir(&takes.join("Drums/Kit"))
    })
    .await?;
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
