//! A way to look at a window's own chrome: the title bar, and the run of
//! squares beneath it standing for the windows most nearly about what is being
//! edited. The question these frames answer is whether that run reads as part
//! of the window or as a strip floating inside its content, and it is a
//! question only a picture settles.

use anyhow::Result;
use e2e::{Session, TestDriver};

/// The size the suite opens the browser at, to go back to after a wide look.
const DOCKED: (u32, u32) = (1600, 1000);

/// A width no window docks at, for the same window seen without its wrap.
const WIDE: (u32, u32) = (2400, 1000);

/// A strip's own settings, the densest window that stands a toolbar and the
/// only one whose toolbar carries the danger square.
const CONFIG: &str = "[data-window='config']";

/// The mixer itself, whose toolbar stands directly above the edit bar -- the
/// one place two bars meet, and so the one that says whether the chrome is
/// distinguishable from a run of controls.
const MIX: &str = "[data-window^='mix:']";

/// The rules window, a page that pads itself on top of the window's own
/// padding.
const RULES: &str = "[data-window='rules']";

/// The settings window, where the toolbar does not stand at the window's top at
/// all but inside the page beside the rail of page names.
const SETTINGS: &str = "[data-window='settings']";

/// A control surface, the one window whose page scrolls its own content rather
/// than leaving that to the window body.
const SURFACE: &str = "[data-window^='surface:']";

/// One effect's own window: a page laid out as a grid with a gap of its own,
/// which is a third frame again for the band to sit in.
const PLUGIN: &str = "[data-window^='plugin:']";

const EDIT: &str = "[data-test='mix-edit']";
const PORT_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";
const GAP: &str = ".chain.adding [data-test='plugin-drop-zone']";
const PICK: &str = "[data-test='plugin-pick'][data-kind='builtin:compressor']";
const SLOT: &str = "[data-test='plugin-slot'][data-kind='builtin:compressor']";
const INPUT_PORTS: &str = "strip[data-target-type='port']";
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";

/// Not an assertion -- a way to look. Walks the windows that stand a
/// related-things toolbar, at the width one docks at and at one no window wraps
/// at, in both themes, writing a frame of each. See `E2E_SHOTS`.
#[tracing::instrument(skip_all)]
pub async fn a_windows_toolbar_is_the_windows_own_chrome(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.press_nth(PORT_FX, 0).await?;
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(PICK, 1).await?;
    driver.find_one_by(PICK).await?.click().await?;
    driver.wait_count(SLOT, 1).await?;

    for theme in ["dark", "light"] {
        driver.open_window("toolbar-settings").await?;
        driver.choose("settings-tab", "layout").await?;
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;
        look(driver, SETTINGS, "settings", theme).await?;

        let maximize = format!("{SETTINGS} [data-test='window-maximize']");
        driver.press_nth(&maximize, 0).await?;
        driver.wait_count(".window-maximized", 1).await?;
        driver
            .snapshot(&format!("chrome-settings-standing-{theme}"))
            .await?;
        driver.press_nth(&maximize, 0).await?;
        driver.wait_count(".window-maximized", 0).await?;
        close(driver, SETTINGS).await?;

        look(driver, MIX, "mix", theme).await?;

        driver.strip_menu(PORT_MENU, 0, "config").await?;
        driver.wait_count(CONFIG, 1).await?;
        look(driver, CONFIG, "config", theme).await?;
        close(driver, CONFIG).await?;

        driver.open_window("toolbar-rules").await?;
        driver.wait_count(RULES, 1).await?;
        look(driver, RULES, "rules", theme).await?;
        close(driver, RULES).await?;

        driver.find_one_by(SLOT).await?.click().await?;
        driver.wait_count(PLUGIN, 1).await?;
        look(driver, PLUGIN, "plugin", theme).await?;
        close(driver, PLUGIN).await?;

        driver.add_surface().await?;
        driver.wait_count(SURFACE, 1).await?;
        look(driver, SURFACE, "surface", theme).await?;
        close(driver, SURFACE).await?;
    }

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(CONFIG, 1).await?;
    let dock = driver.find_one_by(".window-dock-right").await?;
    driver.set_style(&dock, "width", "190px").await?;
    let narrow = driver.find_one_by(CONFIG).await?;
    driver.set_style(&narrow, "width", "190px").await?;
    driver.set_style(&narrow, "flex", "0 0 190px").await?;
    driver
        .wait_count(&format!("{CONFIG} .related-toolbar"), 1)
        .await?;
    driver.snapshot("chrome-config-wrapped").await?;

    driver.add_surface().await?;
    driver.wait_count(SURFACE, 1).await?;
    driver
        .press_nth(&format!("{SURFACE} [data-test='window-float']"), 0)
        .await?;
    driver.wait_count(".window-floating", 1).await?;
    driver.snapshot("chrome-surface-floating").await?;

    Ok(())
}

/// One window, at both widths, once its toolbar is actually standing.
async fn look(driver: &TestDriver, window: &str, name: &str, theme: &str) -> Result<()> {
    driver
        .wait_count(&format!("{window} .related-toolbar"), 1)
        .await?;
    driver
        .snapshot(&format!("chrome-{name}-docked-{theme}"))
        .await?;

    driver.set_window_size(WIDE.0, WIDE.1).await?;
    driver
        .wait_count(&format!("{window} .related-toolbar"), 1)
        .await?;
    driver
        .snapshot(&format!("chrome-{name}-wide-{theme}"))
        .await?;
    driver.set_window_size(DOCKED.0, DOCKED.1).await
}

/// Shut one window and wait for it to go, so the next one in the tour is the
/// only thing docked.
async fn close(driver: &TestDriver, window: &str) -> Result<()> {
    driver
        .press_nth(&format!("{window} [data-test='window-close']"), 0)
        .await?;
    driver.wait_count(window, 0).await
}
