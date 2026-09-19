//! A way to look at a window's own chrome: the title bar and the window's bar
//! under it, carrying the page's menus where the page has been moved across,
//! and drawn not at all where the page stands none. The windows
//! not moved across yet still stand a second band inside the body, and the
//! question these frames answer is the same for both: whether a band reads as
//! part of the window or as a strip floating inside its content. Only a picture
//! settles it.
//!
//! The window's bar is also asserted rather than only looked at, since what it
//! carries is a menu whose rows come and go with the window they are about.

use crate::settings::APPEARANCE_PAGE;
use anyhow::{Context, Result, bail, ensure};
use e2e::{Session, TestDriver};

/// The size the suite opens the browser at, to go back to after a wide look.
const DOCKED: (u32, u32) = (1600, 1000);

/// A width no window docks at, for the same window seen without its wrap.
const WIDE: (u32, u32) = (2400, 1000);

/// A strip's own settings, the densest window that stands a toolbar. Its
/// page's menus were moved into the window's band, so its File menu stands in
/// the chrome, and the confirm arms from there.
/// The removal it used to stand as a danger square of its own is a row inside
/// that File menu now, so no band in the app draws a danger square.
const CONFIG: &str = "[data-window='config']";

/// The mixer itself, whose band stands directly above the edit bar -- the one
/// place two bars meet, and so the one that says whether the chrome is
/// distinguishable from a run of controls. Its page's menus were moved into
/// the window's band, so what meets the edit bar is now the one band.
const MIX: &str = "[data-window^='mix:']";

/// The rules window, a page that pads itself on top of the window's own
/// padding -- so the band it used to stand sat inset from the window's band
/// directly above it. Its page's menus were moved into that band.
const RULES: &str = "[data-window='rules']";

/// The routing matrix. Its squares come from the window manager's inspecting
/// run, which always yields the inspector, so this is the one window here whose
/// band stands something in a bare session without being narrowed first -- the
/// second band a reader met without doing anything to get it.
const ROUTING: &str = "[data-window^='routing:']";

/// The settings window, where the toolbar does not stand at the window's top at
/// all but inside the page beside the rail of page names.
const SETTINGS: &str = "[data-window='settings']";

/// The bubble a help mark raises, which is portaled out of the window and so
/// is never found inside it.
const BUBBLE: &str = ".form-help-bubble";

/// A control surface, the one window whose page scrolls its own content rather
/// than leaving that to the window body.
const SURFACE: &str = "[data-window^='surface:']";

/// One effect's own window: a page laid out as a grid with a gap of its own,
/// which is a third frame again for the band to sit in.
const PLUGIN: &str = "[data-window^='plugin:']";

/// The session's own settings, reached from the picker rather than the windows
/// menu. It stands the same run of squares a strip's settings does, and is the
/// one window of this card's five whose squares are there in a bare session
/// rather than only when the window is narrowed, so it is the one the tour can
/// actually look at.
const SESSION: &str = "[data-window='session']";

/// The picker the session window is reached through, and the button on the
/// joined session's row that opens it.
const SESSION_SELECT: &str = "[data-test='session-select']";
const SESSION_CONFIGURE: &str = "[data-test='session-configure']";

/// A controllers window, one of the four kinds whose page stands no toolbar of
/// its own in a bare session, and so one that had no bar at all before the
/// window's own bar existed.
const CONTROLLERS: &str = "[data-window='controllers']";

/// The traffic window, whose page bar carries two menus and two switches and
/// wears a name on every one of them -- the one band where nothing stands
/// bare, and so the one that says whether a switch still reads as a switch
/// among menus. The mixer's band and a surface's are the mixed ones, a named
/// menu beside bare glyphs.
const MONITOR: &str = "[data-window='midi-monitor']";

/// The mappings and the raw payload, the other two windows whose band stands a
/// square only while the window is narrowed. Raw is named by the port it is
/// aimed at, since one raw window stands for every target there is.
const MAPPINGS: &str = "[data-window='midi']";
const RAW_PORT: &str = "[data-window^='raw:port:']";

/// The controllers window, the one place all three narrowings are reached from,
/// and the three rows of a controller's menu that reach them.
const CONTROLLER_ROW: &str = "[data-test='controller']";
const MENU_CONTROLLERS: &str = "[data-test='controller-menu-controllers']";
const MENU_MAPPINGS: &str = "[data-test='controller-menu-mappings']";
const MENU_RAW_CONTROL: &str = "[data-test='controller-menu-raw-control']";

/// The line the controllers window stands only while it is narrowed, which is
/// what says a narrowing took before the frame is worth anything.
const CONTROLLERS_FILTER: &str = "[data-test='controllers-filter']";

/// A page's own run of squares, standing inside the window body as a second
/// band under the window's own. A page handed the window's band portals its
/// menus into it and stands none of these at all, so this counts what has not
/// been moved across yet rather than naming a thing every page has.
const PAGE_BAR: &str = ".window-body .related-toolbar";

/// Every band of menus a window wears, on whichever side of the body it
/// stands. A window whose page has been moved across wears exactly one.
const ANY_BAR: &str = ".related-toolbar";

/// The window's own band -- the one the chrome draws -- told from a band a page
/// still stands inside its body by where it hangs rather than by what it
/// carries.
const WINDOW_BAND: &str = ".window-panel > .related-toolbar";

/// The window's frame and the host its page is drawn into. Both insets read off
/// a frame here are read from the frame's own left edge, so the two are
/// comparable whichever side of the screen the window is docked on.
const WINDOW_PANEL: &str = ".window-panel";
const WINDOW_BODY: &str = ".window-body";

const MENU: &str = "menu";
/// A window's titlebar, which a right-click on puts up the window's menu.
const TITLE: &str = ".window-title";

/// The Window button a window's bar used to carry, asked for only to say it
/// is gone.
const BAR_MENU: &str = "[data-test='window-bar-menu']";
const MAXIMIZE: &str = "[data-test='window-menu-maximize']";
const FLOAT: &str = "[data-test='window-menu-float']";
const RESTORE: &str = "[data-test='window-menu-restore']";
const OTHERS: &str = "[data-test='window-menu-close-others']";
const CLOSE: &str = "[data-test='window-menu-close']";
const TABS: &str = ".window-tabs .tab";

/// A tab title no window here carries, for the raise that has to fail rather
/// than raise nothing.
const MISSING_TAB: &str = "Rules";

/// The same, as a key. No window is keyed this: a rules window narrowed to a
/// port is keyed `rules:port:` and the minted id of the port.
const MISSING_KEY: &str = "rules";

const EDIT: &str = "[data-test='mix-edit']";
const PORT_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";
const GAP: &str = ".chain.adding [data-test='plugin-drop-zone']";
const PICK: &str = "[data-test='plugin-pick'][data-kind='builtin:compressor']";
const SLOT: &str = "[data-test='plugin-slot'][data-kind='builtin:compressor']";
const INPUT_PORTS: &str = "strip[data-target-type='port']";

/// The rules window once it is narrowed to one port, and the press on a channel
/// head that narrows it. The whole window is `RULES`; narrowing renames it.
const RULES_NARROWED: &str = "[data-window^='rules:']";
const RULES_FILTER: &str = "[data-test='rules-filter']";

/// The backspace at the end of the line the rules window states its narrowing
/// on, which under the settled rule is that window's one way out.
const RULES_SHOWING_CLEAR: &str = "[data-test='rules-showing-clear']";

/// The chrome's own clear-filter square, wherever the window manager stands it.
/// Counted rather than looked for: the whole point is how many there are.
const CLEAR_SQUARE: &str = "[data-test='clear-filter']";

/// The square that opens the inspector, which rules and routing both stand and
/// which has to survive the clear-filter square leaving rules.
const INSPECTOR_SQUARE: &str = "[data-test='show-inspector']";

/// The inspector's own window, the last page in the app that handed the window
/// nothing to stand in its band.
const INSPECTOR: &str = "[data-window='inspector']";

/// The inspector's View menu, the row in it that turns identifiers on, and the
/// switch in the page that is the same state reached the other way.
const INSPECTOR_VIEW: &str = "[data-test='inspector-view']";
const INSPECTOR_VIEW_ROW: &str = "[data-test='inspector-view-bookkeeping']";
const INSPECTOR_SWITCH: &str = "[data-test='inspector-bookkeeping']";

/// A device's line in the inspector, and one property under an opened one.
const INSPECTOR_OPEN: &str = "[data-test='inspector-open']";
const PROPERTY: &str = ".data-row";

/// One effect on the source axis of the matrix, the menu on its band and the
/// row of that menu which narrows the whole matrix to it.
const EFFECT: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from']";
const EFFECT_MENU: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from'] \
                           [data-test='routing-line-menu']";
const ONLY_EFFECT: &str = "[data-test='routing-only-effect']";
const SHOW_FX_FROM: &str = "[data-axis='from'] [data-test='routing-fx']:not([aria-disabled])";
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
        driver.choose("settings-tab", APPEARANCE_PAGE).await?;
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;
        look(driver, SETTINGS, "settings", theme, true).await?;

        let maximize = format!("{SETTINGS} [data-test='window-maximize']");
        driver.press_nth(&maximize, 0).await?;
        driver.wait_count(".window-maximized", 1).await?;
        driver
            .snapshot(&format!("chrome-settings-standing-{theme}"))
            .await?;
        driver.press_nth(&maximize, 0).await?;
        driver.wait_count(".window-maximized", 0).await?;
        close(driver, SETTINGS).await?;

        look(driver, MIX, "mix", theme, true).await?;

        driver.strip_menu(PORT_MENU, 0, "config").await?;
        driver.wait_count(CONFIG, 1).await?;
        look(driver, CONFIG, "config", theme, true).await?;
        close(driver, CONFIG).await?;

        driver.open_window("toolbar-rules").await?;
        driver.wait_count(RULES, 1).await?;
        look(driver, RULES, "rules", theme, true).await?;
        close(driver, RULES).await?;

        driver.open_window("toolbar-routing").await?;
        driver.wait_count(ROUTING, 1).await?;
        look(driver, ROUTING, "routing", theme, true).await?;
        close(driver, ROUTING).await?;

        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.find_one_by(SESSION_CONFIGURE).await?.click().await?;
        driver.wait_count(SESSION, 1).await?;
        look(driver, SESSION, "session", theme, true).await?;
        close(driver, SESSION).await?;

        driver.open_window("toolbar-midi-monitor").await?;
        driver.wait_count(MONITOR, 1).await?;
        look(driver, MONITOR, "monitor", theme, true).await?;
        close(driver, MONITOR).await?;

        driver.find_one_by(SLOT).await?.click().await?;
        driver.wait_count(PLUGIN, 1).await?;
        look(driver, PLUGIN, "plugin", theme, false).await?;
        close(driver, PLUGIN).await?;

        driver.add_surface().await?;
        driver.wait_count(SURFACE, 1).await?;
        look(driver, SURFACE, "surface", theme, true).await?;
        close(driver, SURFACE).await?;
    }

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(CONFIG, 1).await?;
    let dock = driver.find_one_by(".window-dock-right").await?;
    driver.set_style(&dock, "width", "190px").await?;
    let narrow = driver.find_one_by(CONFIG).await?;
    driver.set_style(&narrow, "width", "190px").await?;
    driver.set_style(&narrow, "flex", "0 0 190px").await?;
    driver.wait_count(&format!("{CONFIG} {ANY_BAR}"), 1).await?;
    driver.snapshot("chrome-config-wrapped").await?;

    driver.open_window("toolbar-midi-monitor").await?;
    driver.wait_count(MONITOR, 1).await?;
    let narrow = driver.find_one_by(MONITOR).await?;
    driver.set_style(&narrow, "width", "320px").await?;
    driver.set_style(&narrow, "flex", "0 0 320px").await?;
    driver
        .wait_count(&format!("{MONITOR} {ANY_BAR}"), 1)
        .await?;
    driver.snapshot("chrome-monitor-wrapped").await?;
    close(driver, MONITOR).await?;

    driver.add_surface().await?;
    driver.wait_count(SURFACE, 1).await?;
    driver
        .press_nth(&format!("{SURFACE} [data-test='window-float']"), 0)
        .await?;
    driver.wait_count(".window-floating", 1).await?;
    driver.snapshot("chrome-surface-floating").await?;

    Ok(())
}

/// **Every window's menu is reached from its titlebar, by the mouse and by
/// the keyboard, and its rows are gone rather than dead where they do not
/// apply.**
///
/// The window's bar used to carry a Window button for this menu. Everything
/// in it but Close others is a titlebar button, and Close others only applies
/// to a row of tabs, so the button went and the right-click stayed. What has
/// to hold is that the menu is still there for somebody without a mouse: the
/// menu key on a focused tab, or on a focused titlebar button, puts it up
/// under whatever held the focus.
#[tracing::instrument(skip_all)]
pub async fn the_window_menu_is_reached_from_the_titlebar(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_count(&format!("{MIX} {BAR_MENU}"), 0).await?;

    driver
        .context_press_nth(&format!("{MIX} {TITLE}"), 0)
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.snapshot("window-menu-titlebar").await?;

    driver.wait_count(MAXIMIZE, 1).await?;
    driver.wait_count(FLOAT, 1).await?;
    driver.wait_count(CLOSE, 1).await?;

    driver.wait_count(RESTORE, 0).await?;
    driver.wait_count(OTHERS, 0).await?;

    driver.press_nth(MAXIMIZE, 0).await?;
    driver.wait_count(".window-maximized", 1).await?;
    driver.wait_count(MENU, 0).await?;

    let maximize = format!("{MIX} [data-test='window-maximize']");

    driver.press_nth(&maximize, 0).await?;
    driver.wait_count(".window-maximized", 0).await?;

    driver.press_key_on(&maximize, "ContextMenu").await?;
    driver.wait_count(MENU, 1).await?;
    menu_hangs_under(driver, &maximize).await?;
    driver.close_menu().await?;

    driver.add_mixer().await?;
    driver.wait_count(TABS, 2).await?;

    let tab = format!("{TABS}:not(.active)");

    driver.press_key_on(&tab, "ContextMenu").await?;
    driver.wait_count(MENU, 1).await?;
    menu_hangs_under(driver, &tab).await?;
    driver.snapshot("window-menu-tab-key").await?;
    driver.wait_count(OTHERS, 1).await?;
    driver.press_nth(OTHERS, 0).await?;
    driver.wait_count(MENU, 0).await?;
    driver.wait_count(TABS, 0).await?;

    Ok(())
}

/// That the one menu that is up hangs below `from`, which is where a menu put
/// up by the keyboard belongs: there is no pointer for it to stand at.
async fn menu_hangs_under(driver: &TestDriver, from: &str) -> Result<()> {
    let anchor = driver.find_one_by(from).await?.rect().await?;
    let menu = driver.find_one_by(MENU).await?.rect().await?;

    ensure!(
        menu.y >= anchor.y + anchor.height - 1.0
            && menu.x < anchor.x + anchor.width
            && menu.x + menu.width > anchor.x,
        "the menu put up by the key on {from} stands at {},{} {}x{}, not under it at {},{} {}x{}",
        menu.x,
        menu.y,
        menu.width,
        menu.height,
        anchor.x,
        anchor.y,
        anchor.width,
        anchor.height
    );

    Ok(())
}

/// **A window whose page stands no menus wears no bar at all**, and one whose
/// page does wears it as before. The tab that is up stands on the bar's colour
/// when there is one, so with none it takes the page's instead.
///
/// Which windows those are is read off the page rather than listed here: a
/// page's menus come and go with what it is showing, and a window added later
/// has to fall on the right side of this without being named. So every window
/// in the box is raised in turn and asked the same question, and the run has
/// to have met both kinds for the answer to mean anything.
#[tracing::instrument(skip_all)]
pub async fn a_window_with_no_menus_wears_no_bar(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-controllers").await?;
    driver.wait_count(CONTROLLERS, 1).await?;

    let narrow = driver.find_one_by(CONTROLLERS).await?;
    driver.set_style(&narrow, "width", "320px").await?;
    driver.set_style(&narrow, "flex", "0 0 320px").await?;

    driver.snapshot("window-bar-docked").await?;

    let mut kinds = (0, 0);

    for key in driver.find_all_attrs(TABS, "data-tab").await? {
        driver.raise_tab_key(&key).await?;

        let window = format!("[data-window='{key}']");
        driver.wait_count(&window, 1).await?;

        if band_is_empty(driver, &window).await? {
            let tab = driver
                .find_one_by(&format!("{window} .window-tabs > .tab.active"))
                .await?
                .css("background-color")
                .await?;
            let page = driver
                .find_one_by(&format!("{window} {WINDOW_PANEL}"))
                .await?
                .css("background-color")
                .await?;

            ensure!(
                tab == page,
                "{window}'s tab that is up stands on {tab}, but with no bar under it the page \
                 it opens onto is {page}, so the tab reads as cut off from its window"
            );

            kinds.0 += 1;
        } else {
            kinds.1 += 1;
        }
    }

    ensure!(
        kinds.0 > 0 && kinds.1 > 0,
        "of the windows open, {} stand no menus and {} do; both kinds are needed for this \
         to say anything, so open a window of the missing kind here",
        kinds.0,
        kinds.1
    );

    Ok(())
}

/// Whether `window`'s page stands no menus in its bar, having checked that the
/// bar is drawn exactly when it does.
async fn band_is_empty(driver: &TestDriver, window: &str) -> Result<bool> {
    let band = format!("{window} {WINDOW_BAND}");
    let menus = driver
        .count(format!("{band} > .window-bar-menus > *").as_str())
        .await?;
    let shown = driver.find_one_by(&band).await?.css("display").await?;

    ensure!(
        (menus == 0) == (shown == "none"),
        "{window}'s bar stands {menus} menus from its page and is drawn as {shown:?}; a bar \
         is drawn exactly when its page stands something in it"
    );

    Ok(menus == 0)
}

/// **A raise that raises nothing says so, and names the tabs it did find.**
/// `raise_tab` used to return quietly when no tab carried the name, so the test
/// went on pressing at whatever window happened to be in front and died several
/// presses later on a selector that said nothing about the tab. A narrowed
/// window is titled after what it is narrowed to, which is how a reasonable
/// name stops matching, so the titles it saw are the whole diagnosis and this
/// asks for them by name.
#[tracing::instrument(skip_all)]
pub async fn raising_a_tab_no_window_carries_names_the_ones_it_found(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.add_mixer().await?;
    driver.wait_count(TABS, 2).await?;

    let titles = driver.find_all_attrs(TABS, "title").await?;

    let Err(error) = driver.raise_tab(MISSING_TAB).await else {
        bail!("raising {MISSING_TAB:?} passed although the box wears {titles:?}");
    };

    let said = error.to_string();

    ensure!(
        said.contains(MISSING_TAB),
        "the failure does not name the tab that was asked for: {said}"
    );

    for title in &titles {
        ensure!(
            said.contains(title.as_str()),
            "the failure does not name the tab {title:?} it found: {said}"
        );
    }

    Ok(())
}

/// **A raise that could mean either window is refused, and says which keys
/// would have told them apart.**
///
/// A title describes a window and several can share one: every unnamed mixer
/// is called *Mixer*, that being what a mix view falls back to, so a box
/// holding two of them answers to the name twice. Taking the first match would
/// be the same coin toss as raising by place -- the test goes on against
/// whichever window happens to be first and passes either way -- so the raise
/// refuses instead, and hands over the keys, which is the thing that does
/// identify one.
///
/// This is the other way `raise_tab` fails loudly; see
/// [`raising_a_tab_no_window_carries_names_the_ones_it_found`] for the case
/// where no tab carries the name at all.
#[tracing::instrument(skip_all)]
pub async fn raising_a_tab_two_windows_answer_to_is_refused(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.add_mixer().await?;
    driver.wait_count(TABS, 2).await?;

    let titles = driver.find_all_attrs(TABS, "title").await?;
    let keys = driver.find_all_attrs(TABS, "data-tab").await?;

    // The setup is only worth asserting on: two tabs reading alike is what
    // makes the raise ambiguous, and two keys unlike is what makes it fixable.
    ensure!(
        titles.len() == 2 && titles[0] == titles[1],
        "two mixers do not read alike, so nothing here is ambiguous: {titles:?}"
    );

    ensure!(
        keys.len() == 2 && keys[0] != keys[1],
        "two mixers share a key, which would leave nothing to tell them apart: {keys:?}"
    );

    let Err(error) = driver.raise_tab(&titles[0]).await else {
        bail!(
            "raising {:?} passed although two tabs answer to it: {titles:?}",
            titles[0]
        );
    };

    let said = error.to_string();

    ensure!(
        said.contains(titles[0].as_str()),
        "the failure does not name the title that was asked for: {said}"
    );

    for key in &keys {
        ensure!(
            said.contains(key.as_str()),
            "the failure does not hand over the key {key:?} that would tell them apart: {said}"
        );
    }

    // Asking by one of those keys is the way through, and it still works.
    driver.raise_tab_key(&keys[1]).await?;

    Ok(())
}

/// **A raise by key says WHICH window it raised; a raise by place does not.**
/// `render.rs` stamps every tab with `data-tab` from the window's key, and
/// that is the only thing about a tab that identifies the window: a title
/// describes it and changes when it is narrowed, renamed or translated, and a
/// place describes the box, so a tab added or reordered quietly raises
/// something else and the test goes on passing.
///
/// Both halves are asserted here, against two windows of the same kind, whose
/// titles read alike and whose keys do not: each key raises the window wearing
/// it, and a key no window carries fails naming the keys that were there.
#[tracing::instrument(skip_all)]
pub async fn a_tab_is_raised_by_its_key_and_says_which_one_it_raised(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.add_mixer().await?;
    driver.wait_count(TABS, 2).await?;

    let keys = driver.find_all_attrs(TABS, "data-tab").await?;

    ensure!(
        keys.len() == 2 && keys[0] != keys[1],
        "the two tabs are not stamped with two different keys: {keys:?}"
    );

    for key in &keys {
        driver.raise_tab_key(key).await?;

        driver
            .wait_count(&format!("{TABS}.active[data-tab='{key}']"), 1)
            .await?;
    }

    let Err(error) = driver.raise_tab_key(MISSING_KEY).await else {
        bail!("raising the key {MISSING_KEY:?} passed although the box wears {keys:?}");
    };

    let said = error.to_string();

    ensure!(
        said.contains(MISSING_KEY),
        "the failure does not name the key that was asked for: {said}"
    );

    for key in &keys {
        ensure!(
            said.contains(key.as_str()),
            "the failure does not name the key {key:?} it found: {said}"
        );
    }

    Ok(())
}

/// Not an assertion either -- the same way of looking, at the three windows the
/// first tour cannot reach. Controllers, the mappings and the raw payload stand
/// nothing at all in their band until they are narrowed to one controller, so
/// looking at them as they open says only that an empty band is empty. Each is
/// narrowed from the controller's own menu first and then looked at the same
/// way, at both widths and in both themes.
#[tracing::instrument(skip_all)]
pub async fn a_narrowed_windows_band_is_the_windows_own_chrome(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    for theme in ["dark", "light"] {
        driver.open_window("toolbar-settings").await?;
        driver.choose("settings-tab", APPEARANCE_PAGE).await?;
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;
        close(driver, SETTINGS).await?;

        narrow(driver, MENU_CONTROLLERS).await?;
        driver.wait_count(CONTROLLERS_FILTER, 1).await?;
        look(driver, CONTROLLERS, "controllers-narrowed", theme, true).await?;
        close(driver, CONTROLLERS).await?;

        narrow(driver, MENU_MAPPINGS).await?;
        driver.wait_count(MAPPINGS, 1).await?;
        look(driver, MAPPINGS, "mappings-narrowed", theme, true).await?;
        close(driver, MAPPINGS).await?;
        close(driver, CONTROLLERS).await?;

        narrow(driver, MENU_RAW_CONTROL).await?;
        driver.wait_count(RAW_PORT, 1).await?;
        close(driver, CONTROLLERS).await?;
        look(driver, RAW_PORT, "raw-narrowed", theme, true).await?;
        close(driver, RAW_PORT).await?;
    }

    Ok(())
}

/// Narrow one of the three by pressing a row of the first controller's menu,
/// which is the only way any of them is narrowed at all. The controllers window
/// is reopened each time, since two of the three take its place at the front of
/// the dock and only the front of a stack is rendered.
async fn narrow(driver: &TestDriver, row: &str) -> Result<()> {
    driver.open_window("toolbar-controllers").await?;
    driver.wait_count(CONTROLLERS, 1).await?;
    driver.wait_count(CONTROLLERS_FILTER, 0).await?;

    driver.context_press_nth(CONTROLLER_ROW, 0).await?;
    driver.wait_count(row, 1).await?;
    driver.find_one_by(row).await?.click().await
}

/// One window, at both widths, once its menus are actually standing. The
/// window's bar is there from the moment the window is.
///
/// `merged` says whether this window's page has been handed the window's own
/// band to portal its menus into. A merged window wears one band and stands
/// nothing inside its body; a window not moved across yet wears the window's
/// band and a second band of its own under it. Which is which is asked here
/// rather than assumed, so the file keeps saying how far the move has got.
async fn look(
    driver: &TestDriver,
    window: &str,
    name: &str,
    theme: &str,
    merged: bool,
) -> Result<()> {
    let bands = if merged { 1 } else { 2 };
    let inside = usize::from(!merged);

    driver
        .wait_count(&format!("{window} {ANY_BAR}"), bands)
        .await?;
    driver
        .wait_count(&format!("{window} {PAGE_BAR}"), inside)
        .await?;
    edges(driver, window, name, theme, "docked").await?;
    driver
        .snapshot(&format!("chrome-{name}-docked-{theme}"))
        .await?;

    driver.set_window_size(WIDE.0, WIDE.1).await?;
    driver
        .wait_count(&format!("{window} {ANY_BAR}"), bands)
        .await?;
    edges(driver, window, name, theme, "wide").await?;
    driver
        .snapshot(&format!("chrome-{name}-wide-{theme}"))
        .await?;
    driver.set_window_size(DOCKED.0, DOCKED.1).await
}

/// Windows whose page stands nothing at its own left edge at all, so there is
/// no page inset on a frame for the band's to be compared with. Named here with
/// the reason rather than passed over quietly: a window that drops out of this
/// check without saying so is a window the check has stopped being about, and
/// nobody finds that out by reading it.
///
/// `routing` is the matrix, which begins with the corner above the row names
/// and left of the column heads. That corner is empty by design, and the
/// matrix's own ink stands five hundred columns in at the first column head.
/// `surface` takes the window body's inset away entirely
/// (`.window-body:has(> .surface)`) and centres a control surface in what is
/// left, so it has no page inset for the band to agree with either.
///
/// Both still have their band read: only the half of the comparison a frame
/// cannot answer for them is dropped.
const NO_PAGE_EDGE: &[&str] = &["routing", "routing-narrowed", "surface"];

/// How many rows are put back to the browser before a column is given up on.
/// One is not enough: a window's rounded corner and its page's own content can
/// begin at the same column, and asking only about the corner would throw that
/// column away.
const WITNESSES: usize = 3;

/// How far two colours stand apart before one is ink drawn on the other. A
/// glyph's anti-aliased edge is a few counts either way; a control's own ground
/// is tens.
const INK: i64 = 12;

/// How far the two insets may stand apart before they are misaligned rather
/// than merely drawn differently. A glyph's left side bearing puts text ink a
/// column inside its own box, and a rounded corner does the same; the inset
/// this guards against is `$padding-lg`, ten times either.
const SLACK: i64 = 2;

/// **A window's band and the page beneath it start at the same column.**
///
/// The band is inset by `.window-panel > .related-toolbar`'s own padding and
/// the page's content by `.window-body`'s, and the two line up only because
/// those rules happen to say the same thing and because no page insets itself
/// on top. That second condition is the one that broke, when `.rules-page`
/// added `$padding-lg` and the band fell ten columns left of the page's first
/// control; nothing but a doc comment stood in the way of it breaking again.
///
/// So it is read off the frame rather than off the stylesheet, which is the
/// only form that catches it however it is done next time: a margin, a first
/// child that insets itself or a grid that puts the content column somewhere
/// else all move the ink, and a rule naming `padding` catches none of them.
///
/// The measurement on one row is the one two cards reproduced the known defect
/// with before it was trusted anywhere: the leftmost column standing ink on
/// that row's own ground. What a test has to add is which row, since it cannot
/// pick the page's first content row by eye -- so it reads every row of the
/// band and every row of the body and takes the leftmost column any of them
/// begins at. That is what makes it hold where one row does not: the config
/// window's band wraps onto two lines, so its middle row runs between them and
/// is blank, and the mixer's first body row crosses a strip's head a hundred
/// columns in while every strip below it starts at the page's own inset.
///
/// A window whose page stands no menus has no band drawn at all, so there is
/// nothing to line up; that is checked instead, by [`band_is_empty`].
///
/// Both insets are counted from the window's own left edge, so the two are
/// comparable and the numbers are small enough to read. An inset of a single
/// column cannot be told from none, since a row's ground is read at the column
/// just inside the frame. The rows running across the window's rounded corners
/// are left out of both: nothing of the window is drawn there, so they begin
/// two or three columns in and would otherwise be the leftmost thing in every
/// window in the tour.
async fn edges(
    driver: &TestDriver,
    window: &str,
    name: &str,
    theme: &str,
    width: &str,
) -> Result<()> {
    if band_is_empty(driver, window).await? {
        tracing::info!(
            window = name,
            theme,
            width,
            "No band drawn, since the page stands no menus in it"
        );

        return Ok(());
    }

    let frame_of = driver
        .find_one_by(&format!("{window} {WINDOW_PANEL}"))
        .await?;

    let panel = frame_of.rect().await?;
    let corner = frame_of.css("border-bottom-left-radius").await?;

    let corner: f64 = corner
        .strip_suffix("px")
        .with_context(|| format!("the {name} window's corner reads {corner}, which is no length"))?
        .parse()
        .with_context(|| format!("the {name} window's corner reads {corner}"))?;

    let band_of = format!("{window} {WINDOW_BAND}");
    let body_of = format!("{window} {WINDOW_BODY}");

    let band = driver.find_one_by(&band_of).await?.rect().await?;
    let body = driver.find_one_by(&body_of).await?.rect().await?;
    let page = driver.find_one_by("html").await?.rect().await?;
    let frame = Frame::read(&driver.screenshot_png().await?)?;

    let scale = frame.width as f64 / page.width;

    ensure!(
        (scale - scale.round()).abs() < 0.01,
        "the frame is {} columns across a page {} wide, which is no whole number of columns \
         to a point -- every offset below would be out by a fraction of one",
        frame.width,
        page.width
    );

    let scale = scale.round().max(1.0);
    let at = |v: f64| (v * scale).round().max(0.0) as usize;

    let left = at(panel.x);
    let right = at(panel.x + panel.width).min(frame.width);

    ensure!(
        left + 2 < right,
        "the {name} window is {} columns across on the frame, too narrow to read an edge off",
        right.saturating_sub(left)
    );

    let square = at(panel.y + corner)..at(panel.y + panel.height - corner).min(frame.height);

    let rows = |top: f64, height: f64| {
        let from = at(top).max(square.start).min(frame.height);
        let to = at(top + height).min(square.end);
        from..to.max(from)
    };

    let band_rows = rows(band.y, band.height);
    let found = inset(driver, &band_of, &frame, band_rows, left, right, scale).await?;

    let Some((band_at, _)) = found else {
        bail!(
            "the {name} window's band stands nothing of its own across any of its rows \
             ({theme}, {width}), so there is no edge of it to compare"
        )
    };

    if NO_PAGE_EDGE.contains(&name) {
        tracing::info!(
            window = name,
            theme,
            width,
            band = band_at,
            "The band's inset, with no page inset on the frame to compare it with"
        );

        return Ok(());
    }

    let body_rows = rows(body.y, body.height);
    let found = inset(driver, &body_of, &frame, body_rows, left, right, scale).await?;

    let Some((page_at, votes)) = found else {
        bail!(
            "the {name} window's page stands nothing at its own left edge on any row of its \
             body ({theme}, {width}), so nothing here can say whether it agrees with the band, \
             which starts {band_at} columns in. If that is right for this window, name it in \
             NO_PAGE_EDGE with the reason -- do not leave it passing by accident"
        )
    };

    tracing::info!(
        window = name,
        theme,
        width,
        band = band_at,
        page = page_at,
        rows = votes,
        "The band's inset and the page's"
    );

    let apart = (band_at as i64 - page_at as i64).abs();

    ensure!(
        apart <= SLACK,
        "THE {name} WINDOW'S BAND AND ITS PAGE NO LONGER START AT THE SAME COLUMN \
         ({theme}, {width}): the band's squares stand {band_at} columns from the window's own \
         left edge and the page's content stands {page_at}, which is {apart} apart. The page's \
         figure is where {votes} of its rows begin.\n\
         The band is the strip of squares the window's chrome draws directly above the page. It \
         is given the window body's inset, which is where every page's content is meant to \
         start, so a page that pads, insets or otherwise moves its own content inline falls out \
         of line with the band above it -- see `WindowManager::window_bar`. Either take that \
         inline inset off the page, leaving its vertical one alone, or, if this window is meant \
         to be different, name it in NO_PAGE_EDGE with the reason."
    );

    Ok(())
}

/// The leftmost column these rows' ink starts at, counted from the window's own
/// left edge, and how many of them start there.
///
/// Leftmost is what the page's first content means: the one thing it draws
/// furthest out. Most often is not, and the plugin window says why -- its page
/// is a grid whose right-hand column runs further down than its left, so more
/// of its rows begin three hundred columns in than begin at the page's own
/// inset.
///
/// A frame says what is drawn somewhere but not what drew it, so every column
/// offered here is put back to the browser: is the thing standing at that point
/// the one being measured? Two sorts of ink fail that and are passed over. A
/// help bubble is portaled out of the window and floats over it, wider than the
/// window itself -- one stood over the settings window's left edge every time
/// the tour looked at it, because the pointer was left resting on the row that
/// opens it, and it is drawn over the page without being any of it. Hit testing
/// answers for what is drawn where; it does not answer for a window's rounded
/// corners, which is why those rows are kept out of the range handed in rather
/// than rejected here.
async fn inset(
    driver: &TestDriver,
    host: &str,
    frame: &Frame,
    rows: std::ops::Range<usize>,
    left: usize,
    right: usize,
    scale: f64,
) -> Result<Option<(usize, usize)>> {
    let mut seen: std::collections::BTreeMap<usize, (usize, Vec<usize>)> =
        std::collections::BTreeMap::new();

    for row in rows {
        if let Some(x) = first_ink(frame, row, left, right) {
            let (count, witness) = seen.entry(x - left).or_default();
            *count += 1;

            if witness.len() < WITNESSES {
                witness.push(row);
            }
        }
    }

    for (offset, (count, witness)) in seen {
        for row in witness {
            let x = (left + offset) as f64 / scale;
            let y = row as f64 / scale;

            if driver.drawn_inside(host, x, y).await? {
                return Ok(Some((offset, count)));
            }
        }
    }

    Ok(None)
}

/// The first column of one row standing ink on that row's own ground, which is
/// read at the column just inside the window's frame. Nothing is a row drawn on
/// its own ground the whole way across.
fn first_ink(frame: &Frame, row: usize, left: usize, right: usize) -> Option<usize> {
    let ground = frame.at(left + 1, row);

    (left + 1..right).find(|&x| differs(frame.at(x, row), ground))
}

/// Whether one colour is ink drawn on another.
fn differs(a: [u8; 3], b: [u8; 3]) -> bool {
    (0..3).any(|at| (i64::from(a[at]) - i64::from(b[at])).abs() > INK)
}

/// One frame's pixels as the browser handed them over, read column by column
/// the way a reader reads an edge off a screenshot.
struct Frame {
    width: usize,
    height: usize,
    row: usize,
    step: usize,
    pixels: Vec<u8>,
}

impl Frame {
    /// Decode one screenshot.
    fn read(bytes: &[u8]) -> Result<Self> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .context("reading the frame's header")?;

        let size = reader
            .output_buffer_size()
            .context("a frame too large to read")?;

        let mut pixels = vec![0; size];
        let info = reader
            .next_frame(&mut pixels)
            .context("reading the frame")?;

        ensure!(
            info.bit_depth == png::BitDepth::Eight,
            "a frame at {:?} rather than eight bits to a channel",
            info.bit_depth
        );

        let step = match info.color_type {
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            other => bail!("a frame in {other:?}, which this cannot read"),
        };

        Ok(Self {
            width: info.width as usize,
            height: info.height as usize,
            row: info.line_size,
            step,
            pixels,
        })
    }

    /// One pixel, without the alpha a screenshot does not use.
    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let at = y * self.row + x * self.step;
        [self.pixels[at], self.pixels[at + 1], self.pixels[at + 2]]
    }
}

/// Shut one window and wait for it to go, so the next one in the tour is the
/// only thing docked.
async fn close(driver: &TestDriver, window: &str) -> Result<()> {
    driver
        .press_nth(&format!("{window} [data-test='window-close']"), 0)
        .await?;
    driver.wait_count(window, 0).await
}

/// **The one way out of a narrowing, in the window the rule was settled for and
/// in the window it exempts.** A window that states what it is narrowed to on a
/// line of its own carries the way back at the end of that line, and is no
/// longer also handed the chrome's square; the routing matrix states its
/// narrowing nowhere else, so the square in its band is its only route and
/// stays. The counts say which window is which. The frames are what settles
/// whether the square that remains still reads as a way out standing in the
/// window's one band, which nothing had ever looked at.
#[tracing::instrument(skip_all)]
pub async fn a_narrowed_window_offers_one_way_out(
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
        driver.choose("settings-tab", APPEARANCE_PAGE).await?;
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;
        close(driver, SETTINGS).await?;

        driver.open_window("toolbar-rules").await?;
        driver.wait_count(RULES, 1).await?;
        driver.press_nth(RULES_FILTER, 0).await?;
        driver.wait_count(RULES_NARROWED, 1).await?;

        count(driver, RULES_NARROWED, RULES_SHOWING_CLEAR, 1).await?;
        count(driver, RULES_NARROWED, INSPECTOR_SQUARE, 1).await?;
        count(driver, RULES_NARROWED, CLEAR_SQUARE, 0).await?;

        look(driver, RULES_NARROWED, "rules-narrowed", theme, true).await?;
        close(driver, RULES_NARROWED).await?;

        driver.open_window("toolbar-routing").await?;
        driver.wait_count(ROUTING, 1).await?;

        // The effects head is a toggle, and the matrix remembers it across the
        // window being closed. Pressing it a second time on the second pass
        // would fold the effects away again rather than open them.
        if driver.count(EFFECT).await? == 0 {
            driver.press_nth(SHOW_FX_FROM, 0).await?;
        }

        driver.wait_count(EFFECT, 1).await?;

        driver.context_press_nth(EFFECT_MENU, 0).await?;
        driver.press_nth(ONLY_EFFECT, 0).await?;

        count(driver, ROUTING, CLEAR_SQUARE, 1).await?;
        count(driver, ROUTING, INSPECTOR_SQUARE, 1).await?;

        look(driver, ROUTING, "routing-narrowed", theme, true).await?;
        close(driver, ROUTING).await?;
    }

    Ok(())
}

/// How many of one thing stand inside one window. Scoped to the window because
/// the question here is always which window is standing the square, never
/// whether the app has one anywhere.
async fn count(driver: &TestDriver, window: &str, what: &str, want: usize) -> Result<()> {
    driver.wait_count(&format!("{window} {what}"), want).await
}

/// **The inspector says where its missing rows went.** Identifiers are dropped
/// out of every open device's property table by a switch, and a table that is
/// simply shorter than it was says nothing about why. The switch keeps its row
/// in the page and now stands in the window's band as well, under View, so the
/// state is both readable without opening anything and findable by name.
///
/// The counts say the two routes are one state: pressing the menu row moves the
/// switch, and pressing the switch moves the menu row. The frames are the
/// actual question -- whether a reader meeting the shorter table can tell what
/// shortened it -- and only a picture answers that.
#[tracing::instrument(skip_all)]
pub async fn the_inspectors_view_menu_stands_beside_its_switch(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    for theme in ["dark", "light"] {
        driver.open_window("toolbar-settings").await?;
        driver.choose("settings-tab", APPEARANCE_PAGE).await?;
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;
        close(driver, SETTINGS).await?;

        driver.open_window("toolbar-inspector").await?;
        driver.wait_count(INSPECTOR, 1).await?;

        count(driver, INSPECTOR, INSPECTOR_VIEW, 1).await?;
        count(driver, INSPECTOR, INSPECTOR_SWITCH, 1).await?;

        open_first_device(driver).await?;

        let plain = driver.count(&scope(INSPECTOR, PROPERTY)).await?;
        look(driver, INSPECTOR, "inspector-plain", theme, true).await?;

        driver
            .press_nth(&scope(INSPECTOR, INSPECTOR_VIEW), 0)
            .await?;
        driver.wait_count(MENU, 1).await?;
        driver
            .snapshot(&format!("chrome-inspector-view-open-{theme}"))
            .await?;

        driver.press_nth(INSPECTOR_VIEW_ROW, 0).await?;
        driver.wait_count(MENU, 0).await?;
        driver
            .wait_count(&scope(INSPECTOR, &pressed(INSPECTOR_SWITCH, true)), 1)
            .await?;

        let identified = driver.count(&scope(INSPECTOR, PROPERTY)).await?;

        anyhow::ensure!(
            identified > plain,
            "turning identifiers on left the same {plain} property rows standing, \
             so these frames cannot say anything about a shorter table"
        );

        look(driver, INSPECTOR, "inspector-identifiers", theme, true).await?;

        driver
            .press_nth(&scope(INSPECTOR, INSPECTOR_SWITCH), 0)
            .await?;
        driver
            .wait_count_from(&scope(INSPECTOR, PROPERTY), identified, plain)
            .await?;

        driver
            .press_nth(&scope(INSPECTOR, INSPECTOR_VIEW), 0)
            .await?;
        driver.wait_count(MENU, 1).await?;
        driver
            .wait_count(&pressed(INSPECTOR_VIEW_ROW, false), 1)
            .await?;
        driver.close_menu().await?;

        close(driver, INSPECTOR).await?;
    }

    Ok(())
}

/// Open the first device in the list, so there is a property table to shorten.
/// The window keeps which devices are open, but it is closed between the two
/// theme passes, so this asks rather than assumes.
async fn open_first_device(driver: &TestDriver) -> Result<()> {
    if driver.count(&scope(INSPECTOR, PROPERTY)).await? > 0 {
        return Ok(());
    }

    driver
        .press_nth(&scope(INSPECTOR, INSPECTOR_OPEN), 0)
        .await?;

    driver
        .wait_until("a device to stand its properties", async || {
            Ok(driver.count(&scope(INSPECTOR, PROPERTY)).await? > 0)
        })
        .await
}

/// One thing inside one window.
fn scope(window: &str, what: &str) -> String {
    format!("{window} {what}")
}

/// The same thing, only while it says it is on or off.
fn pressed(what: &str, on: bool) -> String {
    format!("{what}[aria-pressed='{on}']")
}

/// A help bubble is drawn through a portal into the document body, so that it
/// outranks any window standing in front of the one that raised it. That leaves
/// nothing holding it to that window, and a desk docks its windows edge to
/// edge: a bubble allowed to grow past its own window is drawn over the window
/// beside it and reads as that one's explanation rather than as its own.
///
/// Asked of the rectangles rather than of a point. The bubble takes no pointer
/// events, so `document.elementFromPoint` looks straight through it and reports
/// the window underneath -- which is why nothing caught this for as long as it
/// stood there.
pub async fn a_help_bubble_is_held_inside_the_window_that_raised_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.set_window_size(DOCKED.0, DOCKED.1).await?;

    driver.open_window("toolbar-settings").await?;
    driver.wait_count(SETTINGS, 1).await?;

    let window = driver.find_one_by(SETTINGS).await?.rect().await?;
    let marks = format!("{SETTINGS} .form-help");
    let standing = driver.count(&marks).await?;

    ensure!(
        standing > 0,
        "the settings window stands no help mark to raise a bubble from"
    );

    for index in 0..standing {
        driver.find_nth(&marks, index).await?.hover().await?;
        driver.wait_count(BUBBLE, 1).await?;

        let bubble = driver.find_one_by(BUBBLE).await?.rect().await?;

        ensure!(
            bubble.x >= window.x && bubble.x + bubble.width <= window.x + window.width,
            "the help bubble on mark {index} runs {}..{}, outside the window that \
             raised it at {}..{}",
            bubble.x,
            bubble.x + bubble.width,
            window.x,
            window.x + window.width
        );
    }

    Ok(())
}

/// The button in a strip settings window's band that shows words -- the
/// page's File menu -- and one that shows none.
const SHOWS_WORDS: [&str; 1] = ["config-file"];
const SHOWS_NO_WORDS: &str = "config-related-raw";

/// **A band button is named by the words it shows, and only a bare glyph is
/// named by its tooltip.** The row carries both kinds at once: a menu wears
/// its name because a picture cannot say what is inside one, and a plain press
/// stands bare because its tooltip says the whole of it.
///
/// Naming a button that shows words by its tooltip instead leaves the name a
/// reader can see out of the name a reader is told, which is the name somebody
/// driving this desk by voice has to ask for. A bare glyph has no words to be
/// named by, so there the tooltip is the name and has to stay one.
#[tracing::instrument(skip_all)]
pub async fn a_band_button_is_named_by_the_words_it_shows(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(CONFIG, 1).await?;

    for test in SHOWS_WORDS {
        let button = driver
            .find_one_by(&format!("{CONFIG} [data-test='{test}']"))
            .await?;

        let shown = button.text().await?;
        let named = button.attr("aria-label").await?;

        ensure!(
            !shown.trim().is_empty(),
            "{test} shows no words, so it has nothing to be named by"
        );

        ensure!(
            named.is_empty(),
            "{test} shows {shown:?} but is named {named:?} over the top of it"
        );

        ensure!(
            !button.attr("title").await?.is_empty(),
            "{test} lost the tooltip that says what it opens"
        );
    }

    let bare = driver
        .find_one_by(&format!("{CONFIG} [data-test='{SHOWS_NO_WORDS}']"))
        .await?;

    let tooltip = bare.attr("title").await?;

    ensure!(
        bare.text().await?.trim().is_empty(),
        "{SHOWS_NO_WORDS} has grown words, so this is no longer the bare case"
    );

    ensure!(
        !tooltip.is_empty() && bare.attr("aria-label").await? == tooltip,
        "a bare glyph is not named by its tooltip, which is the only name it has"
    );

    Ok(())
}

/// **Every band button that opens a menu wears a caret after its name, and
/// no other button does.** The traffic monitor is the window asked, because
/// its band stands both kinds of button that show words: menus, and the
/// `Raw MIDI` and `Follow` toggles, which wear their names by judgement and
/// open nothing. A caret on one of those would promise a menu that is not
/// there.
///
/// Asked again at the width a docked window stands at, where the names give
/// way first: the caret has to stay whole inside its button rather than be
/// the part that is clipped.
#[tracing::instrument(skip_all)]
pub async fn a_band_menu_wears_a_caret_and_nothing_else_does(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-midi-monitor").await?;
    driver.wait_count(MONITOR, 1).await?;

    let narrow = driver.find_one_by(MONITOR).await?;
    driver.set_style(&narrow, "width", "320px").await?;
    driver.set_style(&narrow, "flex", "0 0 320px").await?;

    let buttons = format!("{MONITOR} .related-button");
    let menus = driver
        .find_all_attrs(&format!("{buttons}[aria-haspopup='menu']"), "data-test")
        .await?;
    let careted = driver
        .find_all_attrs(&format!("{buttons}:has(> .related-caret)"), "data-test")
        .await?;
    let worded = driver
        .find_all_attrs(&format!("{buttons}:has(> .related-label)"), "data-test")
        .await?;

    ensure!(
        !menus.is_empty(),
        "the traffic monitor's band opens no menu, so there is no caret to ask about"
    );

    ensure!(
        worded.iter().any(|test| !menus.contains(test)),
        "no button in the traffic monitor's band shows words without opening a menu, \
         so this is no longer the case that tells the two apart: {worded:?}"
    );

    ensure!(
        careted == menus,
        "the buttons wearing a caret are {careted:?}, but the ones opening a menu are {menus:?}"
    );

    for test in &menus {
        let button = format!("{MONITOR} [data-test='{test}']");
        let at = driver.find_one_by(&button).await?.rect().await?;
        let caret = driver
            .find_one_by(&format!("{button} > .related-caret"))
            .await?
            .rect()
            .await?;

        ensure!(
            caret.width > 0.0 && caret.x >= at.x && caret.x + caret.width <= at.x + at.width + 0.5,
            "{test}'s caret runs {}..{} against its button's {}..{} at docked width",
            caret.x,
            caret.x + caret.width,
            at.x,
            at.x + at.width
        );
    }

    Ok(())
}

/// **A bubble that is already open follows the window it belongs to.**
///
/// Holding it inside that window when it is placed is not enough on its own,
/// because the desk moves for reasons the reader had nothing to do with: the
/// browser window is resized, a window opens or closes and the dock re-flows
/// edge to edge. A bubble left at the place it was given then stands over the
/// neighbour and reads as the neighbour's, which is the thing being held
/// against here -- arriving a moment later than the placement it was fixed in.
///
/// The bubble is opened by FOCUS rather than by hovering, and that is the
/// point of the test rather than a convenience: re-flowing the desk moves the
/// mark out from under a resting pointer, so a hovered bubble would close on
/// its own. That is correct behaviour and would prove nothing about whether an
/// open bubble follows.
#[tracing::instrument(skip_all)]
pub async fn a_help_bubble_follows_the_window_it_belongs_to(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.set_window_size(DOCKED.0, DOCKED.1).await?;

    driver.open_window("toolbar-settings").await?;
    driver.wait_count(SETTINGS, 1).await?;

    let marks = format!("{SETTINGS} .form-help");

    ensure!(
        driver.count(&marks).await? > 0,
        "the settings window stands no help mark to raise a bubble from"
    );

    driver.find_nth(&marks, 0).await?.focus().await?;
    driver.wait_count(BUBBLE, 1).await?;

    let before = driver.find_one_by(SETTINGS).await?.rect().await?;
    let placed = driver.find_one_by(BUBBLE).await?.rect().await?;

    ensure!(
        placed.x >= before.x && placed.x + placed.width <= before.x + before.width,
        "the bubble was not inside its window before anything moved: {}..{} against {}..{}",
        placed.x,
        placed.x + placed.width,
        before.x,
        before.x + before.width
    );

    driver.set_window_size(WIDE.0, WIDE.1).await?;

    // If the window does not move there is nothing here to hold, so the move
    // is waited for rather than assumed.
    driver
        .wait_until("the window to move under the open bubble", async || {
            let now = driver.find_one_by(SETTINGS).await?.rect().await?;

            Ok((now.x - before.x).abs() > 1.0 || (now.width - before.width).abs() > 1.0)
        })
        .await?;

    driver.wait_count(BUBBLE, 1).await?;

    let after = driver.find_one_by(SETTINGS).await?.rect().await?;

    // Following is a frame late by design, so it is waited for -- but the
    // wait's own words would only name what it wanted. The edges last seen are
    // kept so that a failure says the two runs side by side, which is the form
    // the defect was reported in.
    let seen = std::cell::Cell::new((f64::NAN, f64::NAN));

    let followed = driver
        .wait_until("the bubble to follow its window", async || {
            let now = driver.find_one_by(BUBBLE).await?.rect().await?;

            seen.set((now.x, now.x + now.width));

            Ok(now.x >= after.x && now.x + now.width <= after.x + after.width)
        })
        .await;

    if followed.is_err() {
        let (left, right) = seen.get();

        bail!(
            "the bubble stayed at {left}..{right} while its window moved to {}..{}",
            after.x,
            after.x + after.width
        );
    }

    Ok(())
}

/// The title bar's own squares, the float, maximize and close buttons that
/// every window wears whatever its page is.
const TITLE_BUTTON: &str = ".window-title .window-btn";

/// **A window's title bar and its band stand on one scale, smaller than the
/// page's own controls, and a strip's settings keeps its band on one line at
/// docked width.**
///
/// The two are one row of chrome. They used to speak four spacings between
/// them, and the band's words were larger than the title's, so the band read
/// as the first line of the page under it. What holds that now is a handful
/// of shared variables, and a window that grows its own rule for any of them
/// drifts again without anybody reading a frame. So each window asked here
/// is read for it: every band button as tall as the title's own squares, the
/// band's gap the title's, and the band's words smaller than the page's.
///
/// A strip's settings is the densest band there is, and at the width a
/// docked window stands at it used to wrap its last menu onto a line of
/// its own. It is the one frame where the tighter scale is the difference
/// between one line and two, so that is asked of it by position.
#[tracing::instrument(skip_all)]
pub async fn a_windows_title_and_band_stand_on_one_scale(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(CONFIG, 1).await?;

    driver.open_window("toolbar-midi-monitor").await?;
    driver.wait_count(MONITOR, 1).await?;
    driver.wait_count(CONFIG, 1).await?;

    let narrow = driver.find_one_by(CONFIG).await?;
    driver.set_style(&narrow, "width", "320px").await?;
    driver.set_style(&narrow, "flex", "0 0 320px").await?;

    for window in [MONITOR, CONFIG] {
        let title = driver
            .find_first(&format!("{window} {TITLE_BUTTON}"))
            .await?
            .rect()
            .await?;

        let buttons = driver
            .find_all(e2e::prelude::By::Css(&format!(
                "{window} {WINDOW_BAND} .related-button"
            )))
            .await?;

        ensure!(
            !buttons.is_empty(),
            "the {window} window's band stands no button to measure"
        );

        for button in &buttons {
            let test = button.attr("data-test").await?;
            let at = button.rect().await?;

            ensure!(
                (at.height - title.height).abs() < 0.5,
                "{window}'s {test} is {} tall in the band, but the title bar's own squares are {}",
                at.height,
                title.height
            );
        }

        let title_row = driver
            .find_one_by(&format!("{window} .window-title"))
            .await?;
        let band = driver
            .find_one_by(&format!("{window} {WINDOW_BAND}"))
            .await?;
        let body = driver
            .find_one_by(&format!("{window} {WINDOW_BODY}"))
            .await?;

        let title_gap = title_row.css("column-gap").await?;
        let band_gap = band.css("column-gap").await?;

        ensure!(
            title_gap == band_gap,
            "{window}'s title bar stands its pieces {title_gap} apart, but its band {band_gap}"
        );

        let band_text = px(&band.css("font-size").await?)?;
        let page_text = px(&body.css("font-size").await?)?;

        ensure!(
            band_text < page_text,
            "{window}'s band speaks at {band_text}px, no smaller than the page's {page_text}px, \
             so it reads as the page's first line rather than as chrome"
        );
    }

    let tops = driver
        .find_all(e2e::prelude::By::Css(&format!(
            "{CONFIG} {WINDOW_BAND} .related-button"
        )))
        .await?;

    let mut lines = Vec::new();

    for button in &tops {
        let y = button.rect().await?.y.round() as i64;

        if !lines.contains(&y) {
            lines.push(y);
        }
    }

    ensure!(
        lines.len() == 1,
        "a strip's settings stands its band on {} lines at 320px, at {lines:?}",
        lines.len()
    );

    Ok(())
}

/// A computed length in pixels, which is how the browser reports every one.
fn px(value: &str) -> Result<f64> {
    value
        .strip_suffix("px")
        .with_context(|| format!("{value} is no length in pixels"))?
        .parse()
        .with_context(|| format!("{value} is no length in pixels"))
}

/// The box of windows the test crowds, eight of them taking turns behind one
/// row of tabs.
const STACKED: &str = ".window:has(.window-tabs > [data-tab='tracks'])";

/// **A tab never gives up its glyph, and its name is shown whole or not at
/// all.**
///
/// A row of tabs used to share out whatever room it had, so in a narrow box
/// every tab shrank past its own glyph and the glyphs piled up on each other,
/// and in a wide one every name was cut to a letter and an ellipsis, which
/// names nothing. The row now gives way in steps: every name, then only the
/// name of the window that is up, then glyphs alone, and when even the glyphs
/// do not fit it scrolls sideways, keeping the tab that is up in sight.
///
/// Asked of a box of eight at the width a docked window stands at, and
/// again filling a small browser, where the names no longer all fit.
#[tracing::instrument(skip_all)]
pub async fn a_tab_keeps_its_glyph_and_its_name_whole_or_gone(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    for window in [
        "toolbar-midi-monitor",
        "toolbar-tracks",
        "toolbar-routing",
        "toolbar-rules",
        "toolbar-controllers",
        "toolbar-logs",
    ] {
        driver.open_window(window).await?;
    }

    driver.add_mixer().await?;
    driver.wait_count(TABS, 8).await?;
    driver.wait_count(STACKED, 1).await?;

    let window = driver.find_one_by(STACKED).await?;
    driver.set_style(&window, "width", "242px").await?;
    driver.set_style(&window, "flex", "0 0 242px").await?;

    tabs_hold(driver, "a docked box 242px wide").await?;

    let strip = driver
        .find_one_by(&format!("{STACKED} .window-tabs"))
        .await?;
    let travel: f64 = strip.prop("scrollWidth").await?.parse()?;
    let room: f64 = strip.prop("clientWidth").await?.parse()?;

    ensure!(
        travel > room,
        "eight glyphs fit a docked box 242px wide, {travel}px in {room}px, so nothing here \
         asks the row to scroll"
    );

    driver.set_window_size(640, 900).await?;

    driver
        .find_one_by(&format!("{STACKED} [data-test='window-maximize']"))
        .await?
        .click()
        .await?;

    driver
        .wait_count(&format!("{STACKED}.window-maximized"), 1)
        .await?;

    tabs_hold(driver, "a box filling a browser 640px wide").await?;

    let named = names_shown(driver).await?;

    ensure!(
        named == ["mix:"],
        "filling a browser 640px wide, the names shown are {named:?}, where only the \
         tab that is up, the second mixer, has room for its own"
    );

    driver.set_window_size(DOCKED.0, DOCKED.1).await?;

    tabs_hold(driver, "a box filling the whole browser").await?;

    let named = names_shown(driver).await?;

    ensure!(
        named.len() == 8,
        "filling the whole browser, only {named:?} of eight tabs show their names"
    );

    Ok(())
}

/// The keys of the crowded box's tabs whose names are shown, cut after the
/// colon for the ones a key alone would not name.
async fn names_shown(driver: &TestDriver) -> Result<Vec<String>> {
    let tabs = driver
        .find_all(e2e::prelude::By::Css(&format!(
            "{STACKED} .window-tabs > .tab"
        )))
        .await?;

    let mut named = Vec::new();

    for tab in &tabs {
        let key = tab.attr("data-tab").await?;

        let shown = driver
            .find_one_by(&format!(
                "{STACKED} .window-tabs > .tab[data-tab='{key}'] > .tab-text"
            ))
            .await?
            .rect()
            .await?
            .width;

        if shown > 0.5 {
            let short = match key.split_once(':') {
                Some((kind, _)) => format!("{kind}:"),
                None => key,
            };

            named.push(short);
        }
    }

    Ok(named)
}

/// Wait for the crowded box's tabs to settle into a shape that holds, and say
/// what is wrong with them if they never do.
async fn tabs_hold(driver: &TestDriver, what: &str) -> Result<()> {
    let mut wrong = None;

    let settled = driver
        .wait_until(format!("the tabs of {what} to hold"), async || {
            wrong = tab_trouble(driver).await?;
            Ok(wrong.is_none())
        })
        .await;

    if let Some(wrong) = wrong {
        bail!("in {what}, {wrong}");
    }

    settled
}

/// What is wrong with the crowded box's row of tabs, if anything.
async fn tab_trouble(driver: &TestDriver) -> Result<Option<String>> {
    let strip = driver
        .find_one_by(&format!("{STACKED} .window-tabs"))
        .await?
        .rect()
        .await?;

    let tabs = driver
        .find_all(e2e::prelude::By::Css(&format!(
            "{STACKED} .window-tabs > .tab"
        )))
        .await?;

    let mut before = None::<(String, f64)>;

    for tab in &tabs {
        let key = tab.attr("data-tab").await?;
        let at = tab.rect().await?;
        let tab_of = format!("{STACKED} .window-tabs > .tab[data-tab='{key}']");

        let glyph = driver
            .find_one_by(&format!("{tab_of} > icon"))
            .await?
            .rect()
            .await?;

        if glyph.width + 0.5 < glyph.height {
            return Ok(Some(format!(
                "the {key} tab's glyph is squeezed to {} wide, {} tall",
                glyph.width, glyph.height
            )));
        }

        if glyph.x + 0.5 < at.x || glyph.x + glyph.width > at.x + at.width + 0.5 {
            return Ok(Some(format!(
                "the {key} tab is {} wide, narrower than the glyph standing in it",
                at.width
            )));
        }

        if let Some((left, right)) = &before
            && at.x + 0.5 < *right
        {
            return Ok(Some(format!(
                "the {key} tab starts at {}, inside the {left} tab ending at {right}",
                at.x
            )));
        }

        before = Some((key.clone(), at.x + at.width));

        let text = driver.find_one_by(&format!("{tab_of} > .tab-text")).await?;
        let shown = text.rect().await?.width;

        if shown > 0.5 {
            let whole: f64 = text
                .prop("scrollWidth")
                .await?
                .parse()
                .context("a tab's name has no width of its own")?;

            if shown + 0.5 < whole {
                return Ok(Some(format!(
                    "the {key} tab's name is cut to {shown}px of its {whole}px: {:?}",
                    text.text().await?
                )));
            }
        }
    }

    let up = driver
        .find_one_by(&format!("{STACKED} .window-tabs > .tab.active"))
        .await?
        .rect()
        .await?;

    if up.x + 0.5 < strip.x || up.x + up.width > strip.x + strip.width + 0.5 {
        return Ok(Some(format!(
            "the tab that is up stands at {}..{}, outside the row's {}..{}",
            up.x,
            up.x + up.width,
            strip.x,
            strip.x + strip.width
        )));
    }

    Ok(None)
}

/// **A row of tabs that scrolls fades out at whichever end has tabs past
/// it.**
///
/// Down to glyphs in a narrow box, a row of eight tabs shows three or four
/// and scrolls sideways for the rest, and when the cut fell between two
/// glyphs nothing said there were more. The row now fades at the end tabs
/// are hidden past, and only there, following it as it scrolls.
///
/// Asked of a box of eight at the width a docked window stands at, scrolled
/// to each end, and again filling the whole browser, where every tab fits
/// and neither end fades.
#[tracing::instrument(skip_all)]
pub async fn a_row_of_tabs_fades_where_tabs_are_hidden(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    for window in [
        "toolbar-midi-monitor",
        "toolbar-tracks",
        "toolbar-routing",
        "toolbar-rules",
        "toolbar-controllers",
        "toolbar-logs",
    ] {
        driver.open_window(window).await?;
    }

    driver.add_mixer().await?;
    driver.wait_count(TABS, 8).await?;
    driver.wait_count(STACKED, 1).await?;

    let window = driver.find_one_by(STACKED).await?;
    driver.set_style(&window, "width", "162px").await?;
    driver.set_style(&window, "flex", "0 0 162px").await?;

    tabs_hold(driver, "a docked box 162px wide").await?;

    let strip = driver
        .find_one_by(&format!("{STACKED} .window-tabs"))
        .await?;

    fades_where_hidden(driver, "a docked box 162px wide, as it settled").await?;

    let (start, end) = hidden_sides(driver).await?;

    ensure!(
        start || end,
        "eight glyphs fit a docked box 162px wide, so nothing here hides a tab"
    );

    driver.wheel(&strip, -100000.0).await?;
    fades_where_hidden(driver, "a docked box 162px wide, scrolled to its start").await?;

    ensure!(
        hidden_sides(driver).await? == (false, true),
        "scrolled to its start, the row does not fade at its end alone"
    );

    driver.wheel(&strip, 100000.0).await?;
    fades_where_hidden(driver, "a docked box 162px wide, scrolled to its end").await?;

    ensure!(
        hidden_sides(driver).await? == (true, false),
        "scrolled to its end, the row does not fade at its start alone"
    );

    driver
        .find_one_by(&format!("{STACKED} [data-test='window-maximize']"))
        .await?
        .click()
        .await?;

    driver
        .wait_count(&format!("{STACKED}.window-maximized"), 1)
        .await?;

    tabs_hold(driver, "a box filling the whole browser").await?;
    fades_where_hidden(driver, "a box filling the whole browser").await?;

    ensure!(
        hidden_sides(driver).await? == (false, false),
        "filling the whole browser every tab fits, yet the row fades"
    );

    Ok(())
}

/// Whether the crowded box's row of tabs fades at its start and at its end.
async fn hidden_sides(driver: &TestDriver) -> Result<(bool, bool)> {
    let class = driver
        .find_one_by(&format!("{STACKED} .window-tabs"))
        .await?
        .attr("class")
        .await?;

    let has = |name: &str| class.split_whitespace().any(|c| c == name);
    Ok((has("tabs-hidden-start"), has("tabs-hidden-end")))
}

/// Wait for the crowded box's row of tabs to fade at exactly the ends it has
/// tabs scrolled past, and say how it is wrong if it never does.
async fn fades_where_hidden(driver: &TestDriver, what: &str) -> Result<()> {
    let mut wrong = None;

    let settled = driver
        .wait_until(
            format!("the tabs of {what} to fade where tabs are hidden"),
            async || {
                let strip = driver
                    .find_one_by(&format!("{STACKED} .window-tabs"))
                    .await?;

                let at: f64 = strip.prop("scrollLeft").await?.parse()?;
                let travel: f64 = strip.prop("scrollWidth").await?.parse()?;
                let room: f64 = strip.prop("clientWidth").await?.parse()?;

                let hidden = (at > 0.5, at + room + 0.5 < travel);
                let fades = hidden_sides(driver).await?;

                wrong = (hidden != fades).then(|| {
                    format!(
                        "the row stands at {at} of {travel}px in {room}px, hiding tabs at \
                     (start, end) {hidden:?}, but fades at {fades:?}"
                    )
                });

                Ok(wrong.is_none())
            },
        )
        .await;

    if let Some(wrong) = wrong {
        bail!("in {what}, {wrong}");
    }

    settled
}

/// Every row a menu stands, whatever the menu: a plain action, a picker's
/// answer, the lead of an entity row. Rows holding a typed field are left out,
/// since the field keeps the page's own height to stay easy to aim at.
const MENU_ROW: &str = "menu:not(.page-menu) menu-item:not(.menu-form)";

/// **Every menu speaks at the band's size, on rows as tall as the band's
/// buttons.**
///
/// A menu dropped from a band button used to open at larger words and taller
/// rows than the button that opened it, and pickers and entity rows stood two
/// further row heights of their own. The menus are all one element under one
/// set of rules now, so this opens one of each kind that a mixing session has
/// at hand -- a window's own menu from its titlebar, a strip's right-click menu,
/// and a picker from a page -- and asks every row of each for the band's text
/// and the band button's height.
///
/// The strip's menu also carries a record button, polarity and knobs, which
/// keep the page's control sizes so they stay easy to hit, and that is asked
/// of the record button here too. Its section headings speak at the page's
/// small text, which is smaller than the rows but no smaller than anywhere else.
#[tracing::instrument(skip_all)]
pub async fn every_menu_speaks_at_the_bands_size(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let band = driver.find_one_by(&format!("{MIX} {WINDOW_BAND}")).await?;
    let band_text = band.css("font-size").await?;
    let band_button = driver
        .find_first(&format!("{MIX} {WINDOW_BAND} .related-button"))
        .await?
        .rect()
        .await?
        .height;

    driver
        .context_press_nth(&format!("{MIX} {TITLE}"), 0)
        .await?;
    driver.wait_count(MAXIMIZE, 1).await?;
    menu_rows_stand_on_the_band(driver, "a window's menu", &band_text, band_button).await?;
    driver.close_menu().await?;

    driver.context_press_nth(PORT_MENU, 0).await?;
    driver.wait_count("menu [data-test='config']", 1).await?;
    menu_rows_stand_on_the_band(driver, "a strip's menu", &band_text, band_button).await?;
    menu_labels_speak_small(driver, "a strip's menu").await?;

    let record = driver
        .find_one_by("menu [data-test='strip-arm']")
        .await?
        .rect()
        .await?;

    ensure!(
        record.height > band_button + 4.0 && record.width > band_button + 4.0,
        "a strip's menu stands its record button {}x{}, shrunk to the menu's rows",
        record.width,
        record.height
    );

    driver.press_nth("menu [data-test='config']", 0).await?;
    driver.wait_count(CONFIG, 1).await?;
    driver.close_menu().await?;

    driver
        .press_nth(&format!("{CONFIG} [data-test='config-meter']"), 0)
        .await?;
    driver
        .wait_count("menu [data-test='select-option']", 4)
        .await?;
    menu_rows_stand_on_the_band(driver, "a picker", &band_text, band_button).await?;
    driver.close_menu().await?;

    Ok(())
}

/// The page's small text, which a menu's section headings speak at although
/// the menu's own rows are larger.
const SMALL_TEXT: &str = "12px";

/// Every section heading of whatever menus are up at the page's small text.
async fn menu_labels_speak_small(driver: &TestDriver, what: &str) -> Result<()> {
    let labels = driver
        .find_all(e2e::prelude::By::Css("menu menu-label"))
        .await?;

    ensure!(
        !labels.is_empty(),
        "{what} stands no section heading to measure"
    );

    for label in &labels {
        let text = label.css("font-size").await?;
        let name = label.text().await?;

        ensure!(
            text == SMALL_TEXT,
            "{what}'s {name:?} heading speaks at {text}, not the page's small {SMALL_TEXT}"
        );
    }

    Ok(())
}

/// Every row of whatever menus are up at the band's words and the band
/// button's height.
async fn menu_rows_stand_on_the_band(
    driver: &TestDriver,
    what: &str,
    band_text: &str,
    band_button: f64,
) -> Result<()> {
    let rows = driver.find_all(e2e::prelude::By::Css(MENU_ROW)).await?;

    ensure!(!rows.is_empty(), "{what} stands no row to measure");

    for row in &rows {
        let test = row.attr("data-test").await?;
        let text = row.css("font-size").await?;
        let height = row.rect().await?.height;

        ensure!(
            text == band_text,
            "{what}'s {test:?} row speaks at {text}, but the band at {band_text}"
        );

        ensure!(
            (height - band_button).abs() < 0.5,
            "{what}'s {test:?} row stands {height} tall, but the band's buttons {band_button}"
        );
    }

    Ok(())
}

/// **Every window kind shows its content without scrolling at the size it
/// floats at by default**, with nothing but the one strip, effect and mapping
/// this test adds to fill them. Each window is floated and then held at its
/// kind's default size, since a window floated out of a dock keeps whatever
/// larger size the dock gave it; the default is the least it is ever handed.
/// The sizes are `WindowKind::default_ui`'s, copied, and have to move with it.
/// Writes a frame of each. See `E2E_SHOTS`.
#[tracing::instrument(skip_all)]
pub async fn each_window_fits_its_default_size(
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

    let mut found = Vec::new();

    for (entry, window, size) in [
        ("toolbar-settings", SETTINGS, (768, 672)),
        ("toolbar-dsp-window", "[data-window='dsp']", (480, 640)),
        ("toolbar-routing", ROUTING, (1024, 640)),
        ("toolbar-rules", RULES, (640, 640)),
        ("toolbar-inspector", INSPECTOR, (560, 720)),
        ("toolbar-logs", "[data-window='logs']", (896, 560)),
        ("toolbar-keyboard", "[data-window='keyboard']", (720, 280)),
        ("toolbar-midi-monitor", MONITOR, (896, 640)),
        ("toolbar-controllers", CONTROLLERS, (720, 560)),
        ("toolbar-raw", "[data-window^='raw:']", (672, 720)),
        ("toolbar-tracks", "[data-window='tracks']", (1024, 480)),
        ("toolbar-player", "[data-window='player']", (480, 512)),
        ("toolbar-library", "[data-window='library']", (720, 560)),
    ] {
        driver.open_window(entry).await?;
        driver.wait_count(window, 1).await?;
        fits(driver, window, size, &mut found).await?;
        close(driver, window).await?;
    }

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(CONFIG, 1).await?;
    fits(driver, CONFIG, (520, 640), &mut found).await?;
    close(driver, CONFIG).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.find_one_by(SESSION_CONFIGURE).await?.click().await?;
    driver.wait_count(SESSION, 1).await?;
    fits(driver, SESSION, (480, 560), &mut found).await?;
    close(driver, SESSION).await?;

    driver.find_one_by(SLOT).await?.click().await?;
    driver.wait_count(PLUGIN, 1).await?;
    fits(driver, PLUGIN, (560, 608), &mut found).await?;
    close(driver, PLUGIN).await?;

    driver
        .press_nth("strip[data-target-type='port'] [data-test='analyze']", 0)
        .await?;
    driver.wait_count("[data-window='rta']", 1).await?;
    fits(driver, "[data-window='rta']", (672, 608), &mut found).await?;
    close(driver, "[data-window='rta']").await?;

    driver.open_window("toolbar-midi").await?;
    driver.wait_count(MAPPINGS, 1).await?;
    fits(driver, MAPPINGS, (896, 480), &mut found).await?;
    driver.press_nth("[data-test='midi-add']", 0).await?;
    driver
        .wait_count("[data-window^='midi-mapping:']", 1)
        .await?;
    fits(
        driver,
        "[data-window^='midi-mapping:']",
        (480, 640),
        &mut found,
    )
    .await?;
    close(driver, "[data-window^='midi-mapping:']").await?;
    close(driver, MAPPINGS).await?;

    driver.press_nth("[data-test='mix-settings']", 0).await?;
    driver
        .wait_count("[data-window^='mix-settings:']", 1)
        .await?;
    fits(
        driver,
        "[data-window^='mix-settings:']",
        (480, 400),
        &mut found,
    )
    .await?;
    close(driver, "[data-window^='mix-settings:']").await?;

    driver.add_surface().await?;
    driver.wait_count(SURFACE, 1).await?;
    driver
        .press_nth(&format!("{SURFACE} [data-test='surface-settings']"), 0)
        .await?;
    driver
        .wait_count("[data-window^='surface-settings:']", 1)
        .await?;
    fits(
        driver,
        "[data-window^='surface-settings:']",
        (480, 400),
        &mut found,
    )
    .await?;
    close(driver, "[data-window^='surface-settings:']").await?;
    fits(driver, SURFACE, (720, 560), &mut found).await?;
    close(driver, SURFACE).await?;

    fits(driver, MIX, (1024, 720), &mut found).await?;

    ensure!(
        found.is_empty(),
        "these windows have more to show than their default size holds:\n{}",
        found.join("\n")
    );

    Ok(())
}

/// Windows meant to scroll at their default size, which are still floated
/// and framed. A strip's settings and an effect's editor, with its routing
/// under the controls, are forms longer than any default could hold, and were
/// before the window chrome grew. The log is a list of lines that only grows,
/// and it is the server's, so it is longer for whatever ran before this test.
const SCROLLS_BY_DESIGN: [&str; 3] = ["config", "plugin:", "logs"];

/// Float `window`, hold it at `size`, and note down everything inside it that
/// overflows.
async fn fits(
    driver: &TestDriver,
    window: &str,
    (width, height): (u32, u32),
    found: &mut Vec<String>,
) -> Result<()> {
    let floating = format!("{window}.window-floating");

    if driver.count(&floating).await? == 0 {
        driver
            .press_nth(&format!("{window} [data-test='window-float']"), 0)
            .await?;
        driver.wait_count(&floating, 1).await?;
    }

    let el = driver.find_one_by(&floating).await?;
    driver
        .set_style(&el, "width", &format!("{width}px"))
        .await?;
    driver
        .set_style(&el, "height", &format!("{height}px"))
        .await?;

    driver
        .wait_until("the window to take its default size", async || {
            let rect = driver.find_one_by(&floating).await?.rect().await?;
            Ok(rect.width.round() as u32 == width && rect.height.round() as u32 == height)
        })
        .await?;

    let key = el.attr("data-window").await?;
    driver
        .snapshot(&format!("default-size-{}", key.replace(':', "-")))
        .await?;

    if SCROLLS_BY_DESIGN
        .iter()
        .any(|prefix| key.starts_with(prefix))
    {
        return Ok(());
    }

    for line in driver.overflowing(&el).await? {
        tracing::warn!(window = key, "{line}");
        found.push(format!("{key}: {line}"));
    }

    Ok(())
}
