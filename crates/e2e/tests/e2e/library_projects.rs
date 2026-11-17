//! The Library lists the open project's recordings, and importing draws on
//! another project's.

use e2e::prelude::*;

const LIBRARY_ENTRY: &str = "toolbar-library";
const LIBRARY_WINDOW: &str = "[data-window='library']";
const ROW: &str = "[data-test='library-row']";
const TITLE: &str = "[data-test='library-recording-title']";
const SCOPE: &str = "[data-test='library-scope']";
const SCOPE_TITLE: &str = "[data-test='library-scope-title']";

const TRACKS_ENTRY: &str = "toolbar-tracks";
const PROJECT_BAR: &str = "[data-test='tracks-project']";
const PROJECT_BAR_OPEN: &str = "[data-test='tracks-project-open']";
const PROJECT_BAR_CLOSE: &str = "[data-test='tracks-project-close']";
const PROJECT_CLOSE_CONFIRM: &str = "[data-test='tracks-project-close-confirm']";
const PROJECT_BAR_SAVE_COPY: &str = "[data-test='tracks-project-save-copy']";
const PROJECT_COPY_FIELD: &str = "[data-test='tracks-project-copy-field']";
const PROJECT_COPY_SAVE: &str = "[data-test='tracks-project-copy-save']";
const PROJECT_BAR_NAME: &str = "[data-test='tracks-project-label']";
const PROJECTS: &str = "[data-testid='projects']";
const PROJECT_NAME: &str = "[data-test='project-name']";
const PROJECT_OPEN: &str = "[data-test='project-open']";
const PROJECT_OPEN_CONFIRM: &str = "[data-test='project-open-confirm']";

const IMPORT_FROM: &str = "[data-test='library-import-from-view']";
const IMPORT_FROM_MENU: &str = "[data-test='library-import-from']";
const IMPORT_FROM_BACK: &str = "[data-test='library-import-from-back']";
const IMPORT_PROJECT: &str = "[data-test='library-import-project']";
const IMPORT_UNOWNED: &str = "[data-test='library-import-project-unowned']";
const IMPORT_RECORDING: &str = "[data-test='library-import-recording']";

async fn open_windows(driver: &mut TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    Ok(())
}

async fn bar_command(driver: &TestDriver, row: &str) -> Result<()> {
    driver.find_one_by(PROJECT_BAR).await?.click().await?;
    driver.wait_count(row, 1).await?;
    driver.find_one_by(row).await?.click().await?;
    Ok(())
}

async fn wait_bar(driver: &TestDriver, name: &str) -> Result<()> {
    driver
        .wait_until(
            &format!("the editor's bar to say it is on {name:?}"),
            async || Ok(driver.find_one_by(PROJECT_BAR_NAME).await?.text().await? == name),
        )
        .await
}

async fn save_as(driver: &TestDriver, name: &str) -> Result<()> {
    bar_command(driver, PROJECT_BAR_SAVE_COPY).await?;
    driver.wait_count(PROJECT_COPY_FIELD, 1).await?;
    driver
        .find_one_by(PROJECT_COPY_FIELD)
        .await?
        .send_keys(name)
        .await?;
    driver.find_one_by(PROJECT_COPY_SAVE).await?.click().await?;
    driver.wait_count(PROJECT_COPY_FIELD, 0).await?;
    wait_bar(driver, name).await
}

async fn open_project(driver: &TestDriver, name: &str) -> Result<()> {
    bar_command(driver, PROJECT_BAR_OPEN).await?;
    driver.wait_count(PROJECTS, 1).await?;
    let names = driver.find_all_texts(PROJECT_NAME).await?;
    let index = names
        .iter()
        .position(|n| n == name)
        .ok_or_else(|| anyhow!("no project called {name:?} among {names:?}"))?;
    driver.press_nth(PROJECT_OPEN, index).await?;
    driver.wait_count(PROJECT_OPEN_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_OPEN_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(PROJECTS, 0).await?;
    wait_bar(driver, name).await
}

async fn close_project(driver: &TestDriver) -> Result<()> {
    bar_command(driver, PROJECT_BAR_CLOSE).await?;
    driver.wait_count(PROJECT_CLOSE_CONFIRM, 1).await?;
    driver
        .find_one_by(PROJECT_CLOSE_CONFIRM)
        .await?
        .click()
        .await?;
    wait_bar(driver, "No project").await
}

async fn import_wav(driver: &TestDriver, session: &Session, name: &str) -> Result<()> {
    let wav = session.write_wav(name, 44_100, 64)?;
    driver.library_import(&wav.display().to_string()).await
}

async fn titles(driver: &TestDriver, expected: &[&str]) -> Result<()> {
    driver.wait_count(ROW, expected.len()).await?;
    let mut shown = driver.find_all_texts(TITLE).await?;
    shown.sort();
    let mut expected = expected.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    expected.sort();
    ensure!(
        shown == expected,
        "the Library shows {shown:?}, not {expected:?}"
    );
    Ok(())
}

async fn scope(driver: &TestDriver, project: Option<&str>) -> Result<()> {
    driver
        .wait_until("the Library to say whose it is", async || {
            let head = driver.find_one_by(SCOPE).await?;
            let named = head.attr("data-project").await.ok();
            Ok(named.filter(|n| !n.is_empty()).as_deref() == project
                && driver
                    .find_one_by(SCOPE_TITLE)
                    .await?
                    .text()
                    .await?
                    .contains(project.unwrap_or("outside any project")))
        })
        .await
}

/// **A project's Library holds the recordings made in it and no others**:
/// what is imported while a project is open stays with that project, and
/// opening another one shows its own.
#[tracing::instrument(skip_all)]
pub async fn recordings_made_in_one_project_are_not_shown_in_another(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_windows(driver).await?;

    save_as(driver, "Alpha").await?;
    scope(driver, Some("Alpha")).await?;
    titles(driver, &[]).await?;
    import_wav(driver, session, "alpha-take.wav").await?;
    titles(driver, &["alpha-take"]).await?;

    save_as(driver, "Beta").await?;
    scope(driver, Some("Beta")).await?;
    titles(driver, &[]).await?;
    import_wav(driver, session, "beta-take.wav").await?;
    titles(driver, &["beta-take"]).await?;
    driver.snapshot("library-of-a-project").await?;

    open_project(driver, "Alpha").await?;
    scope(driver, Some("Alpha")).await?;
    titles(driver, &["alpha-take"]).await?;

    open_project(driver, "Beta").await?;
    titles(driver, &["beta-take"]).await?;

    Ok(())
}

/// **With no project open the Library shows only the recordings that belong
/// to none**, and closing a project is how to get there.
#[tracing::instrument(skip_all)]
pub async fn no_project_open_shows_only_unowned_recordings(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_windows(driver).await?;

    scope(driver, None).await?;
    import_wav(driver, session, "loose.wav").await?;
    titles(driver, &["loose"]).await?;
    driver.snapshot("library-of-no-project").await?;

    save_as(driver, "Alpha").await?;
    titles(driver, &[]).await?;
    import_wav(driver, session, "owned.wav").await?;
    titles(driver, &["owned"]).await?;

    close_project(driver).await?;
    scope(driver, None).await?;
    titles(driver, &["loose"]).await?;

    // Importing from another project needs one to import into.
    driver.hide_library_details().await?;
    driver
        .find_one_by("[data-test='library-file']")
        .await?
        .click()
        .await?;
    driver.wait_count(IMPORT_FROM_MENU, 1).await?;
    ensure!(
        driver
            .find_one_by(IMPORT_FROM_MENU)
            .await?
            .attr("aria-disabled")
            .await?
            == "true",
        "Import from project is open with no project to import into"
    );
    driver.close_menu().await?;

    Ok(())
}

/// **Import from project picks the project first, then one of its
/// recordings**, and the open project gets its own copy while the source
/// keeps its recording.
#[tracing::instrument(skip_all)]
pub async fn a_recording_is_imported_from_another_project(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_windows(driver).await?;

    import_wav(driver, session, "loose.wav").await?;
    titles(driver, &["loose"]).await?;

    save_as(driver, "Alpha").await?;
    import_wav(driver, session, "alpha-take.wav").await?;
    titles(driver, &["alpha-take"]).await?;

    save_as(driver, "Beta").await?;
    titles(driver, &[]).await?;

    driver.library_file_command(IMPORT_FROM_MENU).await?;
    driver.wait_count(IMPORT_FROM, 1).await?;

    // The open project is not offered to import from, and the recordings
    // that belong to none are.
    driver.wait_count(IMPORT_UNOWNED, 1).await?;
    driver.wait_texts(IMPORT_PROJECT, ["Alpha"]).await?;
    driver.snapshot("library-import-pick-project").await?;

    driver.find_one_by(IMPORT_PROJECT).await?.click().await?;
    driver.wait_count(IMPORT_RECORDING, 1).await?;
    driver.snapshot("library-import-pick-recording").await?;

    driver.find_one_by(IMPORT_FROM_BACK).await?.click().await?;
    driver.wait_count(IMPORT_PROJECT, 1).await?;
    driver.find_one_by(IMPORT_UNOWNED).await?.click().await?;
    driver.wait_count(IMPORT_RECORDING, 1).await?;
    driver.find_one_by(IMPORT_FROM_BACK).await?.click().await?;
    driver.find_one_by(IMPORT_PROJECT).await?.click().await?;
    driver.wait_count(IMPORT_RECORDING, 1).await?;
    driver.find_one_by(IMPORT_RECORDING).await?.click().await?;

    driver.wait_count(IMPORT_FROM, 0).await?;
    titles(driver, &["alpha-take"]).await?;

    open_project(driver, "Alpha").await?;
    titles(driver, &["alpha-take"]).await?;

    Ok(())
}
