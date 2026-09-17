//! A way to look at a window's own chrome: the title bar, and the run of
//! squares beneath it that stands for the windows most nearly about what is
//! being edited. The question these frames answer is whether that run reads as
//! part of the window or as a strip floating inside its content, and it is a
//! question only a picture settles.

use anyhow::Result;
use e2e::{Session, TestDriver};

/// The windows whose content begins with a related-things toolbar, named by the
/// button that opens them and by what they are called in the page. Between them
/// they cover every frame the toolbar has to sit in: a plain form grid, a page
/// that pads itself, a full-height column, and the settings window, where the
/// toolbar stands beside a rail of pages rather than at the window's top.
const TOURED: &[(&str, &str)] = &[
    ("toolbar-midi", "midi"),
    ("toolbar-midi-monitor", "midi-monitor"),
    ("toolbar-rules", "rules"),
    ("toolbar-routing", "routing"),
    ("toolbar-controllers", "controllers"),
    ("toolbar-settings", "settings"),
];

/// Not an assertion -- a way to look. Walks every window that stands a
/// related-things toolbar, docked and then maximized, in both themes, writing a
/// frame of each. See `E2E_SHOTS`.
#[tracing::instrument(skip_all)]
pub async fn a_windows_toolbar_is_the_windows_own_chrome(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    for theme in ["dark", "light"] {
        driver.open_window("toolbar-settings").await?;
        driver.choose("settings-tab", "layout").await?;
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;
        close(driver, "settings").await?;

        for (entry, window) in TOURED {
            driver.open_window(entry).await?;
            driver
                .wait_count(&format!("[data-window='{window}']"), 1)
                .await?;
            driver
                .wait_count(&format!("[data-window='{window}'] .related-toolbar"), 1)
                .await?;
            driver
                .snapshot(&format!("chrome-{window}-docked-{theme}"))
                .await?;

            let maximize = format!("[data-window='{window}'] [data-test='window-maximize']");
            driver.press_nth(&maximize, 0).await?;
            driver.wait_count(".window-maximized", 1).await?;
            driver
                .snapshot(&format!("chrome-{window}-wide-{theme}"))
                .await?;
            driver.press_nth(&maximize, 0).await?;
            driver.wait_count(".window-maximized", 0).await?;

            close(driver, window).await?;
        }
    }

    Ok(())
}

/// Shut one window by name and wait for it to go, so the next one in the tour
/// is the only thing docked.
async fn close(driver: &TestDriver, window: &str) -> Result<()> {
    driver
        .press_nth(
            &format!("[data-window='{window}'] [data-test='window-close']"),
            0,
        )
        .await?;
    driver
        .wait_count(&format!("[data-window='{window}']"), 0)
        .await
}
