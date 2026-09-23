//! Failure details belong to a readable report, with Activity as its return point.
use e2e::prelude::*;

const REPORT: &str = "[data-test='library-failure-report']";
const LIST: &str = "[data-test='library-failure-list']";
const CLOSE: &str = "[data-test='library-failure-close']";

#[tracing::instrument(skip_all)]
pub async fn failed_uploads_open_a_scrollable_keyboard_report(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-library").await?;
    let mut paths = Vec::new();
    let mut names = Vec::new();
    for n in 0..12 {
        let name = format!("unreadable-{n:02}-{}.wav", "long_filename_".repeat(10));
        let path = session.write_wav(&name, 44_100, 32)?;
        std::fs::write(&path, b"not a wav")?;
        paths.push(path.display().to_string());
        names.push(name);
    }
    driver.library_import(&paths.join("\n")).await?;
    driver
        .wait_count("[data-test='library-pending-problem']", 12)
        .await?;
    driver.open_library_activity().await?;
    driver
        .wait_texts(
            "[data-test='library-import-failures']",
            ["Import failures (12) - View details"],
        )
        .await?;
    driver
        .wait_count("[data-test='library-import-failed-file']", 0)
        .await?;
    driver
        .press_key_on("[data-test='library-import-failures']", "Enter")
        .await?;
    driver.wait_count(REPORT, 1).await?;
    driver
        .wait_texts(
            "[data-test='library-import-failed-file'] strong",
            std::array::from_fn::<_, 12, _>(|n| names[n].as_str()),
        )
        .await?;
    ensure!(driver.focused_test().await?.as_deref() == Some("library-failure-close"));
    driver.press_key_on(CLOSE, "Tab").await?;
    ensure!(driver.focused_test().await?.as_deref() == Some("library-failure-list"));
    driver.press_key_with_shift(LIST, "Tab").await?;
    ensure!(driver.focused_test().await?.as_deref() == Some("library-failure-close"));
    for (width, shot) in [
        (1280, "failure-report-wide"),
        (320, "failure-report-narrow"),
    ] {
        driver.set_window_size(width, 700).await?;
        let panel = driver
            .find_one_by(&format!("{REPORT} .projects-panel"))
            .await?;
        driver
            .set_style(&panel, "max-width", &format!("{}px", width - 28))
            .await?;
        let list = driver.find_one_by(LIST).await?;
        driver
            .wait_until(
                format_args!("report to fit and scroll at {width}"),
                async || {
                    let client = list.prop("clientWidth").await?.parse::<f64>()?;
                    let scroll = list.prop("scrollWidth").await?.parse::<f64>()?;
                    let height = list.prop("clientHeight").await?.parse::<f64>()?;
                    let all = list.prop("scrollHeight").await?.parse::<f64>()?;
                    Ok(client > 0.0
                        && client <= f64::from(width)
                        && scroll <= client + 1.0
                        && all > height)
                },
            )
            .await?;
        driver.snapshot(shot).await?;
    }
    driver.press_key_on(CLOSE, "Escape").await?;
    driver.wait_count(REPORT, 0).await?;
    ensure!(driver.focused_test().await?.as_deref() == Some("library-activity"));
    driver.set_window_size(1600, 1000).await?;
    driver.delay_library_import_responses(3_000).await?;
    driver
        .press_nth("[data-test='library-import-retry']", 0)
        .await?;
    driver.open_library_activity().await?;
    driver
        .wait_texts(
            "[data-test='library-import-failures']",
            ["Import failures (11) - View details"],
        )
        .await?;
    driver
        .press_key_on("[data-test='library-import-failures']", "Enter")
        .await?;
    driver
        .wait_count("[data-test='library-import-failed-file']", 11)
        .await?;
    driver
        .wait_count("[data-test='library-pending-problem']", 12)
        .await?;
    // A later retry result does not join the report that was already selected.
    driver
        .wait_count("[data-test='library-import-failed-file']", 11)
        .await?;
    driver.press_nth(CLOSE, 0).await?;
    for _ in 0..12 {
        driver
            .press_nth("[data-test='library-import-dismiss']", 0)
            .await?;
    }
    driver.open_library_activity().await?;
    driver
        .wait_count("[data-test='library-import-failures']", 0)
        .await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn refresh_problems_open_their_own_report(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-library").await?;
    use livemix::Storage;
    let path = session.put_take("broken-refresh.wav", 44_100, 32)?;
    session.storage().write(&path, b"not a wav")?;
    driver
        .library_file_command("[data-test='library-refresh']")
        .await?;
    driver.open_library_activity().await?;
    driver
        .wait_count("[data-test='library-scan-details']", 1)
        .await?;
    driver
        .wait_count("[data-test='library-scan-skipped-file']", 0)
        .await?;
    driver
        .press_key_on("[data-test='library-scan-details']", "Enter")
        .await?;
    driver.wait_count(REPORT, 1).await?;
    driver
        .wait_texts(
            "[data-test='library-scan-skipped-file'] strong",
            ["broken-refresh.wav"],
        )
        .await?;
    driver
        .wait_texts(
            "[data-test='library-scan-skipped-file'] span",
            ["Not audio livemix can play"],
        )
        .await?;
    driver
        .wait_count("[data-test='library-import-failed-file']", 0)
        .await?;
    driver
        .wait_count("[data-test='library-unmoved-file']", 0)
        .await?;
    driver.press_nth(CLOSE, 0).await?;
    driver.wait_count(REPORT, 0).await?;
    ensure!(driver.focused_test().await?.as_deref() == Some("library-activity"));
    session.storage().remove(&path)?;
    driver
        .library_file_command("[data-test='library-refresh']")
        .await?;
    driver.open_library_activity().await?;
    driver
        .wait_count("[data-test='library-scan-details']", 0)
        .await?;
    Ok(())
}
