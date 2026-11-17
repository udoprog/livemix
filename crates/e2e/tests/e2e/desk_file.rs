//! The desk written out to a file from the settings window, and read back in.

use std::collections::BTreeSet;

use e2e::prelude::*;

const SETTINGS_ENTRY: &str = "toolbar-settings";
const SETTINGS_FILE: &str = "[data-test='settings-file']";
const EXPORT: &str = "[data-test='settings-desk-export']";
const IMPORT: &str = "[data-test='settings-desk-import']";

const EXPORT_DIALOG: &str = "[data-testid='desk-export']";
const EXPORT_SETTINGS: &str = "[data-test='desk-export-settings']";
const EXPORT_SAVE: &str = "[data-test='desk-export-save']";

const IMPORT_FILE: &str = "[data-test='desk-import-file']";
const IMPORT_DIALOG: &str = "[data-testid='desk-import']";
const IMPORT_STRIPS: &str = "[data-test='desk-import-strips']";
const IMPORT_BUSES: &str = "[data-test='desk-import-buses']";
const IMPORT_PLUGINS: &str = "[data-test='desk-import-plugins']";
const IMPORT_SETTINGS: &str = "[data-test='desk-import-settings']";
const IMPORT_MIXERS: &str = "[data-test='desk-import-mixers']";
const IMPORT_ADD: &str = "[data-test='desk-import-add']";
const IMPORT_REPLACE: &str = "[data-test='desk-import-replace']";
const IMPORT_ERROR: &str = "[data-test='desk-import-error']";
const IMPORT_AGAIN: &str = "[data-test='desk-import-error-action']";
const IMPORT_UNDO: &str = "[data-test='desk-import-undo']";
const IMPORT_FINISH: &str = "[data-test='desk-import-finish']";

const PORT_NAMES: &str = "strip[data-target-type='port'] channel > span";
const BUS_NAMES: &str = "strip[data-target-type='bus'] channel > span";

/// Press one row of the settings window's File menu.
async fn file_command(driver: &TestDriver, row: &str) -> Result<()> {
    driver.find_one_by(SETTINGS_FILE).await?.click().await?;
    driver.wait_count(row, 1).await?;
    driver.find_one_by(row).await?.click().await?;
    driver.wait_count(row, 0).await?;
    Ok(())
}

/// Choose `path` as the desk file to import, and wait for its dialog.
async fn choose(driver: &TestDriver, path: &std::path::Path) -> Result<()> {
    file_command(driver, IMPORT).await?;
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&path.display().to_string())
        .await?;
    driver.wait_count(IMPORT_DIALOG, 1).await?;
    Ok(())
}

/// Wait for the strips of a kind to be named exactly `names`, in any order.
async fn wait_names(driver: &TestDriver, by: &str, names: &[&str]) -> Result<()> {
    let want = names
        .iter()
        .map(|name| name.to_string())
        .collect::<Vec<_>>();

    driver
        .wait_until(format!("{by} to be named {names:?}"), async || {
            let mut seen = driver.find_all_texts(by).await?;
            seen.sort();
            let mut want = want.clone();
            want.sort();
            Ok(seen == want)
        })
        .await
}

/// **The desk goes out as a file and comes back in, added or replacing.**
///
/// Export from the settings window's File menu offers a switch per part of the
/// desk, all on, and saves the chosen parts as `desk.json`. Importing that file
/// offers only the parts it holds. Add makes a second desk beside the first,
/// every clashing name numbered; Replace with the same file puts the desk back
/// to what it was. After either, Undo puts back the desk as it stood just
/// before, and Done leaves it. A newer file and one that is not a desk file are each
/// refused with a one-line card, and change nothing.
#[tracing::instrument(skip_all)]
pub async fn the_desk_round_trips_through_a_json_file(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PORTS: [&str; 5] = ["Ch 1", "Ch 2", "Ch 3", "Ch 4", "main"];

    driver.wait_page("page-mix").await?;
    wait_names(driver, PORT_NAMES, &PORTS).await?;
    wait_names(driver, BUS_NAMES, &["main"]).await?;

    driver.open_window(SETTINGS_ENTRY).await?;

    file_command(driver, EXPORT).await?;
    driver.wait_count(EXPORT_DIALOG, 1).await?;
    ensure!(
        driver.find_one_by(EXPORT_SETTINGS).await?.pressed().await?,
        "every part starts chosen"
    );
    driver.find_one_by(EXPORT_SETTINGS).await?.click().await?;
    driver.snapshot("desk-export").await?;
    driver.find_one_by(EXPORT_SAVE).await?.click().await?;
    driver.wait_count(EXPORT_DIALOG, 0).await?;

    let saved = driver.downloads().join("desk.json");
    driver
        .wait_until("the desk file to be saved", async || {
            Ok(saved.is_file() && std::fs::metadata(&saved)?.len() > 0)
        })
        .await?;

    let exported: serde_json::Value = serde_json::from_slice(&std::fs::read(&saved)?)?;
    ensure!(
        exported["format"] == "livemix-desk" && exported["version"] == api::DESK_FILE_VERSION,
        "the file does not say what it is: {exported}"
    );
    ensure!(
        exported.get("settings").is_none(),
        "a part switched off was written: {exported}"
    );
    ensure!(
        exported.get("plugins").is_none(),
        "empty plugins were exported: {exported}"
    );
    let ports = exported["strips"]["ports"]
        .as_array()
        .context("the strips")?;
    ensure!(ports.len() == PORTS.len(), "{exported}");

    let dir = tempfile::tempdir()?;
    let file = dir.path().join("desk.json");
    std::fs::write(&file, serde_json::to_vec(&exported)?)?;

    choose(driver, &file).await?;
    driver.wait_count(IMPORT_STRIPS, 1).await?;
    driver.wait_count(IMPORT_BUSES, 1).await?;
    driver.wait_count(IMPORT_SETTINGS, 0).await?;
    driver.snapshot("desk-import").await?;
    driver.find_one_by(IMPORT_ADD).await?.click().await?;
    driver.wait_count(IMPORT_UNDO, 1).await?;

    const DOUBLED: [&str; 10] = [
        "Ch 1", "Ch 2", "Ch 3", "Ch 4", "main", "Ch 1 2", "Ch 2 2", "Ch 3 2", "Ch 4 2", "main 2",
    ];

    wait_names(driver, PORT_NAMES, &DOUBLED).await?;
    wait_names(driver, BUS_NAMES, &["main", "main 2"]).await?;
    driver.snapshot("desk-import-done").await?;
    driver.find_one_by(IMPORT_FINISH).await?.click().await?;
    driver.wait_count(IMPORT_DIALOG, 0).await?;

    choose(driver, &file).await?;
    driver.find_one_by(IMPORT_PLUGINS).await?.click().await?;
    driver.find_one_by(IMPORT_REPLACE).await?.click().await?;
    driver.wait_count(IMPORT_UNDO, 1).await?;

    wait_names(driver, PORT_NAMES, &PORTS).await?;
    wait_names(driver, BUS_NAMES, &["main"]).await?;

    driver.find_one_by(IMPORT_UNDO).await?.click().await?;
    driver.wait_count(IMPORT_DIALOG, 0).await?;

    wait_names(driver, PORT_NAMES, &DOUBLED).await?;
    wait_names(driver, BUS_NAMES, &["main", "main 2"]).await?;

    choose(driver, &file).await?;
    driver.find_one_by(IMPORT_REPLACE).await?.click().await?;
    driver.wait_count(IMPORT_UNDO, 1).await?;
    driver.find_one_by(IMPORT_FINISH).await?.click().await?;
    driver.wait_count(IMPORT_DIALOG, 0).await?;

    wait_names(driver, PORT_NAMES, &PORTS).await?;
    wait_names(driver, BUS_NAMES, &["main"]).await?;

    let mut newer = exported.clone();
    newer["version"] = serde_json::json!(99);
    let newer_file = dir.path().join("from the future.json");
    std::fs::write(&newer_file, serde_json::to_vec(&newer)?)?;

    choose(driver, &newer_file).await?;
    driver.wait_count(IMPORT_ERROR, 1).await?;
    let said = driver.find_one_by(IMPORT_ERROR).await?.text().await?;
    ensure!(said.contains("newer livemix"), "{said:?}");
    driver.wait_count(IMPORT_ADD, 0).await?;
    driver.snapshot("desk-import-newer").await?;

    let malformed = dir.path().join("notes.json");
    std::fs::write(&malformed, "not a desk at all")?;
    driver.find_one_by(IMPORT_AGAIN).await?.click().await?;
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&malformed.display().to_string())
        .await?;
    driver
        .wait_until("the malformed file to be refused", async || {
            let texts = driver.find_all_texts(IMPORT_ERROR).await?;
            Ok(texts.iter().any(|text| text.contains("not a desk file")))
        })
        .await?;

    let names = driver
        .find_all_texts(PORT_NAMES)
        .await?
        .into_iter()
        .collect::<BTreeSet<_>>();
    ensure!(
        names == PORTS.iter().map(|name| name.to_string()).collect(),
        "a refused file changed the desk: {names:?}"
    );

    ensure!(driver.error_seen().await?.is_none());

    Ok(())
}

/// A mixer's window and the File menu on it.
const MIX_WINDOW: &str = "[data-window^='mix:']";
const MIX_FILE: &str = "[data-test='mix-file']";
const MIX_EXPORT: &str = "[data-test='mix-export']";
const MIX_SETTINGS: &str = "[data-test='mix-settings']";
const MIX_NAME: &str = "[data-test='mix-name']";
const MIX_TITLE: &str = "[data-window^='mix:'] .livemix-window-title-text";

/// The export dialog's row for one mixer, its name and its switch.
const EXPORT_MIXER: &str = "[data-test='desk-export-mixer']";
const EXPORT_MIXER_NAME: &str =
    "[data-test='desk-export-mixer'] [data-test='desk-export-mixer-name']";
const EXPORT_MIXER_SWITCH: &str = "[data-test='desk-export-mixer-switch']";

/// The windows menu's run of mixers.
const MIXERS_RUN: &str = "toolbar-mixers";
const MIXERS_OPEN: &str = "[data-test='mixers-open']";
const MIXERS_FORGET: &str = "[data-test='mixers-forget']";
const MIXERS_FORGET_CONFIRM: &str = "[data-test='mixers-forget-confirm']";

/// The names of every mixer the windows menu lists, sorted.
async fn mixer_names(driver: &TestDriver) -> Result<Vec<String>> {
    driver.open_windows_run(MIXERS_RUN).await?;
    let mut names = driver.find_all_texts(MIXERS_OPEN).await?;
    driver.close_menu().await?;
    names.sort();
    Ok(names)
}

/// **A mixer's File menu exports that mixer and the rest of the desk.**
///
/// The export opens with every part of the desk chosen and, of the mixers,
/// only the one it was opened from. The file holds that mixer alone and says it
/// is only some of them; importing it with Replace after that mixer is removed
/// brings it back and keeps the mixer the file left out.
#[tracing::instrument(skip_all)]
pub async fn a_mixer_exports_itself_from_its_file_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count(MIX_WINDOW, 1).await?;
    driver.close_window(MIX_WINDOW).await?;
    driver.wait_count(MIX_WINDOW, 0).await?;
    driver.add_mixer().await?;
    driver.wait_count(MIX_WINDOW, 1).await?;

    driver.press_nth(MIX_SETTINGS, 0).await?;
    driver
        .find_one_by(MIX_NAME)
        .await?
        .send_keys("Band")
        .await?;
    driver.wait_texts(MIX_TITLE, ["Band"]).await?;

    driver.press_nth(MIX_FILE, 0).await?;
    driver.press_nth(MIX_EXPORT, 0).await?;
    driver.wait_count(EXPORT_DIALOG, 1).await?;
    driver.wait_count(EXPORT_MIXER, 2).await?;

    for section in [
        "strips",
        "buses",
        "plugins",
        "controllers",
        "layouts",
        "mixers",
        "settings",
    ] {
        let switch = format!("[data-test='desk-export-{section}']");
        ensure!(
            driver.find_one_by(&switch).await?.pressed().await?,
            "{section} does not start chosen"
        );
    }

    let names = driver.find_all_texts(EXPORT_MIXER_NAME).await?;
    let ids = driver.find_all_attrs(EXPORT_MIXER, "data-mixer").await?;
    let mut chosen = Vec::new();

    for (index, switch) in driver
        .find_all(By::Css(EXPORT_MIXER_SWITCH))
        .await?
        .iter()
        .enumerate()
    {
        chosen.push((names[index].clone(), switch.pressed().await?));
    }

    chosen.sort();
    ensure!(
        chosen == [("Band".to_owned(), true), ("Mixer".to_owned(), false)],
        "only the mixer it was opened from starts chosen: {chosen:?}"
    );

    let band = names
        .iter()
        .position(|name| name == "Band")
        .map(|index| ids[index].clone())
        .context("the mixer it was opened from")?;

    driver.snapshot("mix-export").await?;
    driver.find_one_by(EXPORT_SAVE).await?.click().await?;
    driver.wait_count(EXPORT_DIALOG, 0).await?;

    let saved = driver.downloads().join("desk.json");
    driver
        .wait_until("the desk file to be saved", async || {
            Ok(saved.is_file() && std::fs::metadata(&saved)?.len() > 0)
        })
        .await?;

    let exported: serde_json::Value = serde_json::from_slice(&std::fs::read(&saved)?)?;
    ensure!(
        exported["sections"]
            == serde_json::json!([
                "strips",
                "buses",
                "plugins",
                "controllers",
                "layouts",
                "mixers",
                "settings"
            ]),
        "every part of the desk is in the file: {exported}"
    );
    ensure!(
        exported["mixers"]["partial"] == true,
        "the file does not say it holds only some mixers: {exported}"
    );
    let held = exported["mixers"]["mixers"]
        .as_object()
        .context("the mixers")?;
    ensure!(
        held.keys().collect::<Vec<_>>() == [&band],
        "the file holds other mixers than {band}: {exported}"
    );
    ensure!(held[&band]["name"] == "Band", "{exported}");

    driver.open_windows_run(MIXERS_RUN).await?;
    let rows = driver.find_all_texts(MIXERS_OPEN).await?;
    let row = rows
        .iter()
        .position(|name| name == "Band")
        .context("Band in the windows menu")?;
    driver.press_nth(MIXERS_FORGET, row).await?;
    driver.press_nth(MIXERS_FORGET_CONFIRM, 0).await?;
    driver.wait_count(MIX_WINDOW, 0).await?;
    driver.close_menu().await?;
    driver
        .wait_until("Band to be removed", async || {
            Ok(mixer_names(driver).await? == ["Mixer"])
        })
        .await?;

    let dir = tempfile::tempdir()?;
    let file = dir.path().join("desk.json");
    std::fs::write(&file, serde_json::to_vec(&exported)?)?;

    driver.open_window(SETTINGS_ENTRY).await?;
    choose(driver, &file).await?;
    driver.wait_count(IMPORT_MIXERS, 1).await?;
    driver.find_one_by(IMPORT_REPLACE).await?.click().await?;
    driver.wait_count(IMPORT_UNDO, 1).await?;
    driver.find_one_by(IMPORT_FINISH).await?.click().await?;
    driver.wait_count(IMPORT_DIALOG, 0).await?;

    driver
        .wait_until("Band to be back beside the other mixer", async || {
            Ok(mixer_names(driver).await? == ["Band", "Mixer"])
        })
        .await?;

    ensure!(driver.error_seen().await?.is_none());

    Ok(())
}

const MIX_IMPORT: &str = "[data-test='mix-import']";
const MIX_IMPORT_FILE: &str = "[data-test='mix-import-file']";

/// Replace standing last in the import footer as its main press.
const IMPORT_REPLACE_MAIN: &str = "[data-test='desk-file-footer'] > [data-test='desk-import-replace'].livemix-desk-file-go:last-child";

/// **A mixer's File menu imports a saved mixer in place of that one.**
///
/// Exporting a mixer, renaming it, then importing the file from its own File
/// menu offers Replace as the main press; replacing puts the saved name back on
/// the same window and leaves the other mixer as it was.
#[tracing::instrument(skip_all)]
pub async fn a_mixer_imports_itself_back_from_its_file_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count(MIX_WINDOW, 1).await?;
    driver.close_window(MIX_WINDOW).await?;
    driver.wait_count(MIX_WINDOW, 0).await?;
    driver.add_mixer().await?;
    driver.wait_count(MIX_WINDOW, 1).await?;

    let window = driver
        .find_all_attrs(MIX_WINDOW, "data-window")
        .await?
        .pop()
        .context("the mixer's window")?;

    driver.press_nth(MIX_SETTINGS, 0).await?;
    driver
        .find_one_by(MIX_NAME)
        .await?
        .send_keys("Band")
        .await?;
    driver.wait_texts(MIX_TITLE, ["Band"]).await?;

    driver.press_nth(MIX_FILE, 0).await?;
    driver.press_nth(MIX_EXPORT, 0).await?;
    driver.wait_count(EXPORT_DIALOG, 1).await?;
    driver.find_one_by(EXPORT_SAVE).await?.click().await?;
    driver.wait_count(EXPORT_DIALOG, 0).await?;

    let saved = driver.downloads().join("desk.json");
    driver
        .wait_until("the desk file to be saved", async || {
            Ok(saved.is_file() && std::fs::metadata(&saved)?.len() > 0)
        })
        .await?;

    let dir = tempfile::tempdir()?;
    let file = dir.path().join("band.json");
    std::fs::copy(&saved, &file)?;

    let name = driver.find_one_by(MIX_NAME).await?;
    name.clear().await?;
    name.send_keys("Changed").await?;
    driver.wait_texts(MIX_TITLE, ["Changed"]).await?;
    driver
        .wait_until("the rename to be stored", async || {
            Ok(mixer_names(driver).await? == ["Changed", "Mixer"])
        })
        .await?;

    driver.press_nth(MIX_FILE, 0).await?;
    driver.press_nth(MIX_IMPORT, 0).await?;
    driver.wait_count(MIX_IMPORT, 0).await?;
    driver
        .find_one_by(MIX_IMPORT_FILE)
        .await?
        .send_keys(&file.display().to_string())
        .await?;
    driver.wait_count(IMPORT_DIALOG, 1).await?;
    driver.wait_count(IMPORT_MIXERS, 1).await?;
    driver.wait_count(IMPORT_ADD, 1).await?;
    driver.wait_count(IMPORT_REPLACE_MAIN, 1).await?;

    driver.find_one_by(IMPORT_REPLACE).await?.click().await?;
    driver.wait_count(IMPORT_UNDO, 1).await?;
    driver.find_one_by(IMPORT_FINISH).await?.click().await?;
    driver.wait_count(IMPORT_DIALOG, 0).await?;

    driver.wait_texts(MIX_TITLE, ["Band"]).await?;
    ensure!(
        driver.find_all_attrs(MIX_WINDOW, "data-window").await? == [window.clone()],
        "the import stood in another window than {window}"
    );
    driver
        .wait_until("Band back and the other mixer as it was", async || {
            Ok(mixer_names(driver).await? == ["Band", "Mixer"])
        })
        .await?;

    ensure!(driver.error_seen().await?.is_none());

    Ok(())
}
