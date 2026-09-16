//! Looking at the library window next to its siblings.

use e2e::prelude::*;

const LIBRARY_ENTRY: &str = "toolbar-library";
const LIBRARY_WINDOW: &str = "[data-window='library']";
const LIBRARY_FLOAT: &str = "[data-window='library'] [data-test='window-float']";

const MIDI_ENTRY: &str = "toolbar-midi";
const MIDI_WINDOW: &str = "[data-window='midi']";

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
    driver.wait_count("[data-test='library-table'] .library-browser", 1).await?;
    driver.wait_count("[data-test='library-folders']", 1).await?;
    driver.snapshot("library-docked").await?;

    driver.press_nth(LIBRARY_FLOAT, 0).await?;
    driver.wait_count(".window-floating", 1).await?;
    driver.snapshot("library-floating").await?;

    Ok(())
}

/// **A checked file leaves a visible, localized history entry on its own row.**
#[tracing::instrument(skip_all)]
pub async fn a_library_recording_shows_check_history(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;
    let wav = session.write_wav("history.wav", 44_100, 32)?;
    driver
        .find_one_by("[data-test='library-import']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='library-import-file']")
        .await?
        .send_keys(&wav.display().to_string())
        .await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    driver.wait_count("[data-test='library-recording-details']", 1).await?;
    driver
        .find_one_by("[data-test='library-recording-details'] summary")
        .await?
        .click()
        .await?;
    driver.wait_count("[data-test='library-recording-details'][open]", 1).await?;

    let row = driver.find_nth("[data-test='library-row']", 0).await?;
    row.context_click().await?;
    driver.wait_count("menu", 1).await?;
    driver
        .find_one_by("[data-test='library-check']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='library-history']", 1)
        .await?;
    driver
        .find_one_by("[data-test='library-history'] summary")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='library-history'][open]", 1)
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
            .any(|class| class == "success"),
        "a successful history outcome is not visibly classified"
    );
    let detail = driver
        .find_one_by("[data-test='library-history-detail']")
        .await?
        .text()
        .await?;
    assert_eq!(
        detail,
        "The waveform preview for this recording is missing or incomplete."
    );
    driver.snapshot("library-history-docked").await?;
    Ok(())
}

/// **Logical folders can be created, assigned, filtered, renamed, and removed**
/// without touching the recording itself or implying a filesystem directory.
#[tracing::instrument(skip_all)]
pub async fn library_logical_folders_can_be_managed(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(LIBRARY_ENTRY).await?;
    driver.wait_count(LIBRARY_WINDOW, 1).await?;

    let wav = session.write_wav("folder-management.wav", 44_100, 32)?;
    driver
        .find_one_by("[data-test='library-import']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='library-import-file']")
        .await?
        .send_keys(&wav.display().to_string())
        .await?;
    driver.wait_count("[data-test='library-row']", 1).await?;

    driver
        .find_one_by("[data-test='library-new-folder-action']")
        .await?
        .click()
        .await?;
    let new_folder = driver
        .find_one_by("[data-test='library-new-folder']")
        .await?;
    let import = driver.find_one_by("[data-test='library-import']").await?;
    let create = driver
        .find_one_by("[data-test='library-create-folder']")
        .await?;
    ensure!(
        import.attr("disabled").await?.is_empty(),
        "Import is disabled while no folder name is typed"
    );
    ensure!(
        !create.attr("disabled").await?.is_empty(),
        "Create folder is not natively disabled while empty"
    );
    ensure!(
        create
            .attr("class")
            .await?
            .split_whitespace()
            .any(|class| class == "disabled"),
        "Create folder is missing its visual disabled class while empty"
    );
    new_folder.send_keys("Session one").await?;
    driver.press_key(Key::Tab).await?;
    ensure!(
        import.attr("disabled").await?.is_empty(),
        "Import became disabled while creating a folder"
    );
    ensure!(
        create.attr("disabled").await?.is_empty(),
        "Create folder stayed natively disabled after typing"
    );
    ensure!(
        !create
            .attr("class")
            .await?
            .split_whitespace()
            .any(|class| class == "disabled"),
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

    let assignment = driver.find_one_by("[data-test='library-folder']").await?;
    assignment.send_keys("Session one").await?;
    driver.press_key(Key::Tab).await?;
    driver
        .find_one_by("[data-test='library-select-folder']")
        .await?
        .click()
        .await?;
    driver.wait_count("[data-test='library-row']", 1).await?;
    driver.wait_count("[data-test='library-folder-item']", 2).await?;
    ensure!(
        driver
            .find_one_by("[data-test='library-import-target']")
            .await?
            .text()
            .await?
            .contains("Session one"),
        "selecting a folder did not update the active import target"
    );
    driver
        .find_one_by("[data-test='library-all-folders']")
        .await?
        .click()
        .await?;
    driver.wait_count("[data-test='library-folder-item']", 2).await?;
    ensure!(
        driver
            .find_one_by("[data-test='library-import-target']")
            .await?
            .text()
            .await?
            .contains("Unfiled"),
        "All folders did not restore the unfiled import target"
    );

    let folder_name = driver
        .find_one_by("[data-test='library-folder-name']")
        .await?;
    folder_name.send_keys(" renamed").await?;
    driver.press_key(Key::Tab).await?;
    driver
        .wait_until("the folder rename", async || {
            Ok(driver
                .find_one_by("[data-test='library-folder-name']")
                .await?
                .value()
                .await?
                == "Session one renamed")
        })
        .await?;

    let window = driver.find_one_by(LIBRARY_WINDOW).await?.rect().await?;
    let right = window.x + window.width;
    for selector in [
        "[data-test='library-folder-item']",
        "[data-test='library-folder-name']",
        "[data-test='library-select-folder']",
        "[data-test='library-remove-folder']",
    ] {
        let rect = driver.find_one_by(selector).await?.rect().await?;
        ensure!(
            rect.x >= window.x && rect.x + rect.width <= right,
            "{selector} overflows the library window horizontally"
        );
    }

    // Capture the useful managed state before removal: the renamed label,
    // its count, and its assignment are what the visual review is meant to see.
    driver.snapshot("library-folders-docked").await?;
    driver
        .find_one_by("[data-window='library'] [data-test='window-float']")
        .await?
        .click()
        .await?;
    driver.wait_count(".window-floating", 1).await?;
    driver.snapshot("library-folders-wide").await?;

    driver
        .find_one_by("[data-test='library-remove-folder']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("[data-test='library-folder-item']", 0)
        .await?;
    ensure!(
        driver
            .find_one_by("[data-test='library-folder']")
            .await?
            .value()
            .await?
            .is_empty(),
        "removing a logical folder did not clear the recording assignment"
    );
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
    for wav in [&first, &second, &failed] {
        driver
            .find_one_by("[data-test='library-import']")
            .await?
            .click()
            .await?;
        driver
            .find_one_by("[data-test='library-import-file']")
            .await?
            .send_keys(&wav.display().to_string())
            .await?;
    }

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

    driver.wait_count("[data-test='library-row']", 2).await?;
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
        driver
            .find_one_by("[data-test='library-import']")
            .await?
            .click()
            .await?;
        driver
            .find_one_by("[data-test='library-import-file']")
            .await?
            .send_keys(&wav.display().to_string())
            .await?;
    }
    driver.wait_count("[data-test='library-row']", 2).await?;
    driver.set_window_size(420, 700).await?;
    let grid = driver.find_one_by("[data-test='library-table']").await?;
    let narrow = grid.css("grid-template-columns").await?;
    let narrow_card = driver
        .find_nth("[data-test='library-row']", 0)
        .await?
        .rect()
        .await?;
    let narrow_card_2 = driver
        .find_nth("[data-test='library-row']", 1)
        .await?
        .rect()
        .await?;
    driver.snapshot("library-cards-docked").await?;
    driver.set_window_size(1600, 900).await?;
    let wide = grid.css("grid-template-columns").await?;
    let wide_card = driver
        .find_nth("[data-test='library-row']", 0)
        .await?
        .rect()
        .await?;
    let wide_card_2 = driver
        .find_nth("[data-test='library-row']", 1)
        .await?
        .rect()
        .await?;
    ensure!(
        narrow != wide,
        "the card grid did not gain columns at a wider window"
    );
    ensure!(
        (narrow_card.x - narrow_card_2.x).abs() < 1.0,
        "docked cards are not stacked in one column"
    );
    ensure!(
        (wide_card.x - wide_card_2.x).abs() > 1.0,
        "wide layout did not add a card column"
    );
    ensure!(
        wide_card.width < 1600.0,
        "wide cards stretched across the full window"
    );
    driver.snapshot("library-cards-wide").await?;

    let row = driver.find_nth("[data-test='library-row']", 0).await?;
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

    driver
        .find_one_by("[data-test='library-import']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='library-import-file']")
        .await?
        .send_keys(&wav.display().to_string())
        .await?;
    driver.wait_count("[data-test='library-row']", 1).await?;

    let file = driver
        .find_one_by("[data-test='library-name']")
        .await?
        .attr("placeholder")
        .await?;
    driver
        .find_one_by("[data-test='library-row']")
        .await?
        .context_click()
        .await?;
    driver.wait_count("menu", 1).await?;
    driver
        .find_one_by("[data-test='library-check']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='library-check-result']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-history'][open]", 1)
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
            .any(|class| class == "btn-danger"),
        "the surfaced destructive repair does not use the danger button variant"
    );
    let native_disabled = !repair.attr("disabled").await?.is_empty();
    let visual_disabled = repair
        .attr("class")
        .await?
        .split_whitespace()
        .any(|class| class == "disabled");
    ensure!(
        native_disabled == visual_disabled,
        "the repair's native and visual disabled states disagree"
    );
    ensure!(!native_disabled, "the idle repair is disabled");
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
