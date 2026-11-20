//! What one mixer shows is the mixer's own, and it is said while the mixer is
//! unlocked.

use crate::settings::APPEARANCE_PAGE;
use e2e::prelude::*;

/// The mixer's Edit toggle, in its titlebar.
const EDIT: &str = "[data-test='mix-edit']";

/// The size the suite opens the browser at, and a width no window wraps at, for
/// the pair of frames a look at the mixer's height is read from.
const DOCKED: (u32, u32) = (1600, 1000);
const WIDE: (u32, u32) = (2400, 1000);

/// The app's own settings window, which is where the theme is chosen, as
/// against the mixer's settings in [`SETTINGS_WINDOW`].
const APP_SETTINGS: &str = "[data-window='settings']";

/// The mixer's cog, in its titlebar, and the settings window it opens. The
/// name and colour live there, not in the filter bar.
const SETTINGS_COG: &str = "[data-test='mix-settings']";
const SETTINGS_WINDOW: &str = "[data-window^='mix-settings:']";

/// The row that backs out of either of the windows menu's two runs.
const WINDOWS_BACK: &str = "[data-test='toolbar-windows-back']";

/// The mixer's View button and the menu it opens: what this view shows stands
/// behind a press on the mixer's own toolbar rather than on a band above the
/// strips, where it cost them the height it stood in.
const VIEW: &str = "[data-test='mix-view']";
const MENU: &str = "menu";

/// One group's row in that menu, and the empty slot that says the mixer is
/// unlocked -- which is what the bar used to be asked for.
const GROUP_BUSES: &str = "menu [data-test='mix-group-buses']";
const ADD_INPUT: &str = "[data-test='add-input']";

/// The eye on each strip, which is the same rule: only while unlocked.
const STRIP_SHOWN: &str = "[data-test='strip-shown']";

/// The one bus strip, its own menu button — which is where both directions a
/// strip is looked along now live — and the heading of the section those strips
/// take over.
const BUS_STRIPS: &str = "strip[data-target-type='bus']";
const BUS_MENU: &str = "strip[data-target-type='bus'] [data-test='strip-menu']";
/// The chip naming the strip a mixer has been given over to. It stands in the
/// showing bar, and is what tells a given-over mixer from an ordinary one.
const SENDS_TITLE: &str = "[data-test='mix-showing-chip']";

/// The Edit toggle of the mixer showing a bus's sends, named through the
/// section it stands over rather than through a window's identity - there is
/// only ever the one mixer these tests give its inputs section over to.
const SENDS_EDIT: &str =
    "//*[@data-window][.//*[@data-test='mix-showing-chip']]//*[@data-test='mix-edit']";

/// The Edit toggle while the inputs section has been given over to what
/// *feeds* a strip, told from that state by its heading rather than by
/// asserting the direction some other way - the same mixer takes on either
/// direction in turn, never both at once.
const RECEIVES_EDIT: &str = "//*[@data-window][.//*[@data-test='mix-showing-text']\
     [starts-with(text(),'Feeds for')]]//*[@data-test='mix-edit']";

/// The bus strip on the desk, and its menu button, in the mixer that is *not*
/// showing a bus's sends.
const MAIN_BUS_MENU: &str = "//*[@data-window][not(.//*[@data-test='mix-showing-chip'])]\
     //strip[@data-target-type='bus']//*[@data-test='strip-menu']";

/// The bus strip inside the sends mixer, which is the one a send strip is read
/// *beside*. Strips line up within the run they are in; two mixers are two
/// windows of whatever height each has been given, so across them there is
/// nothing to line up with.
const SENDS_BUS: &str =
    "//*[@data-window][.//*[@data-test='mix-showing-chip']]//strip[@data-target-type='bus']";

/// Every input strip, and the link button each carries while sends are being
/// wired up.
const INPUT_STRIPS: &str = "strip[data-target-type='bus-input']";
const STRIP_LINK: &str = "[data-test='strip-link']";

/// The other two kinds of route strip a link press reaches: the direct route
/// from one port to another, and the bus output delivering onto a port.
const DIRECT_STRIPS: &str = "strip[data-target-type='direct']";
const BUS_OUT_STRIPS: &str = "strip[data-target-type='bus-output']";

/// One of the two blocks a strip carries only while the mixer is unlocked,
/// counted to say the lock is still on while a route is being patched.
const STRIP_EDIT_SHOWN: &str = "[data-test='strip-edit-shown']";

/// The input strips themselves, as opposed to the sends standing in their place.
const INPUT_PORTS: &str = "strip[data-target-type='port']";

/// Every strip's name band, and the ones the browser will pick up.
const STRIP_BANDS: &str = "strip > channel";
const STRIP_HANDLES: &str = "strip > channel[draggable='true']";

/// The same two counted inside the mixer showing a strip's routes, where the
/// answer differs: the strip the run is about carries a handle and the routes
/// beside it do not. Scoped by window for the reason [`MAIN_BUS_MENU`] is.
const SENDS_BANDS: &str = "//*[@data-window][.//*[@data-test='mix-showing-chip']]//strip/channel";
const SENDS_HANDLES: &str =
    "//*[@data-window][.//*[@data-test='mix-showing-chip']]//strip/channel[@draggable='true']";

/// The menu button on a port strip **of the desk**, which is where both
/// directions a strip is looked along now live.
const PORT_MENUS: &str = "//*[@data-window][not(.//*[@data-test='mix-showing-chip'])]\
     //strip[@data-target-type='port']//*[@data-test='strip-menu']";

/// What every strip in a route section calls itself, in draw order. Scoped to the
/// routes window, the desk being still on screen behind it. Only the name is a
/// bare `span`; the band also holds a glyph.
const ROUTE_NAMES: &str = "//*[@data-window][.//*[@data-test='mix-showing-chip']]\
     //strip/channel/span[not(@class)]";

/// Every tab standing for a mixer. A box holding one window draws no tab strip
/// at all, so none of these is one mixer and two of them is two.
const MIX_TABS: &str = "[data-tab^='mix:']";

/// Where a route is taken from the strip it leaves, and the four points its menu
/// offers. The button draws the point it is at, so the class on the glyph is the
/// answer without opening anything — and it stands on the route's own rail, so
/// every route on screen has one.
const SOURCE_TAP: &str = "[data-test='source-tap']";
const TAP_POINTS: &str = ".livemix-menu-choice";

/// The menu button on the one kind of route strip with no such tap: what a bus
/// delivers is the finished mix, so there is nothing before it left to read.
const BUS_OUT_MENU: &str = "strip[data-target-type='bus-output'] [data-test='strip-menu']";

/// One group's pages, and the one it is turned to. They stand at the head of the
/// run they page rather than in its heading.
const PAGE: &str = "[data-test='mix-page']";
const PAGE_ACTIVE: &str = "[data-test='mix-page'].livemix-active";

/// The menu button on an input strip, and on a send strip.
const PORT_TOOLS: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const SEND_TOOLS: &str = "strip[data-target-type='bus-input'] [data-test='strip-menu']";

/// Put the mixer's View menu up, unless it already is. Asked rather than
/// assumed, the way [`TestDriver::choose`] asks: a press aimed at the button
/// while the menu stands lands on the menu's own catcher and shuts it instead.
async fn open_view(driver: &TestDriver) -> Result<()> {
    if driver.find_all(By::Css(MENU)).await?.is_empty() {
        driver.press_nth(VIEW, 0).await?;
    }

    driver.wait_count(MENU, 1).await
}

/// Ask, from that menu, for a page to hold `size` strips.
async fn page_size(driver: &TestDriver, size: &str) -> Result<()> {
    open_view(driver).await?;
    driver.choose("mix-page-size", size).await?;
    driver.close_menu().await
}

/// **A group switched off stays off across a reload.** What a view shows is
/// stored against the session rather than held in the browser, so a mixer with
/// a group switched off has to come back with it off; that is the whole reason
/// these switches are worth a menu rather than a fresh answer every time the
/// page is opened.
///
/// It also says the menu stays up while it is being used. Four groups is four
/// answers to one question, and a menu that shut on the first of them would
/// make the other three a menu each.
#[tracing::instrument(skip_all)]
pub async fn a_group_switched_off_stays_off_across_a_reload(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    let off = format!("{GROUP_BUSES}[aria-pressed='false']");
    let on = format!("{GROUP_BUSES}[aria-pressed='true']");

    driver.wait_page("page-mix").await?;
    driver.wait_count(BUS_STRIPS, 1).await?;

    open_view(driver).await?;
    driver.wait_count(&on, 1).await?;
    driver.snapshot("mix-view-menu").await?;

    driver.press_nth(GROUP_BUSES, 0).await?;
    driver.wait_count(BUS_STRIPS, 0).await?;

    // Still up, and now saying the group is off.
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(&off, 1).await?;
    driver.snapshot("mix-view-menu-off").await?;
    driver.close_menu().await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(BUS_STRIPS, 0).await?;

    open_view(driver).await?;
    driver.wait_count(&off, 1).await?;

    driver.press_nth(GROUP_BUSES, 0).await?;
    driver.wait_count(BUS_STRIPS, 1).await?;
    driver.close_menu().await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(BUS_STRIPS, 1).await?;
    Ok(())
}

/// **The configuration strip switches a latency device the way Settings
/// does**, and back from Settings; a disabled device leaves it, and hiding the
/// strip from the View menu is remembered across a reload.
#[tracing::instrument(skip_all)]
pub async fn the_configuration_strip_switches_latency_devices_with_settings(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const STRIP: &str = "[data-test='config-strip']";
    const SWITCH: &str = "[data-test='config-strip-latency-device']";
    const GROUP_CONFIG: &str = "menu [data-test='mix-group-config']";
    const HEADSET_INCLUDE: &str = "[data-test='latency-external-device'][data-device='e2e-headset'] \
         [data-test='latency-device-include']";
    const HDMI_ENABLED: &str = "[data-test='latency-external-device'][data-device='e2e-hdmi'] \
         [data-test='latency-device-enabled']";

    let switch = |name: &str| {
        format!(
            "//*[@data-test='config-strip-latency-device']\
             [.//*[contains(@class, 'config-strip-name')][text()='{name}']]"
        )
    };
    let pressed = async |selector: &str| -> Result<bool> {
        driver
            .find_one_by(By::XPath(selector))
            .await?
            .pressed()
            .await
    };

    driver.wait_page("page-mix").await?;
    session.link_latency_devices(&[("e2e-hdmi", "HDMI speakers"), ("e2e-headset", "Headset")])?;
    driver.wait_count(SWITCH, 2).await?;
    ensure!(pressed(&switch("HDMI speakers")).await? && pressed(&switch("Headset")).await?);

    driver
        .find_one_by(By::XPath(switch("Headset")))
        .await?
        .click()
        .await?;
    driver
        .wait_until("the headset switched off in the strip", async || {
            Ok(!pressed(&switch("Headset")).await?)
        })
        .await?;
    ensure!(
        pressed(&switch("HDMI speakers")).await?,
        "the other device moved"
    );

    driver.snapshot("config-strip-wide").await?;

    driver.open_window(crate::settings::SETTINGS_ENTRY).await?;
    driver
        .choose(crate::settings::SETTINGS_TAB, crate::settings::LATENCY_PAGE)
        .await?;
    ensure!(
        !driver.find_one_by(HEADSET_INCLUDE).await?.checked().await?,
        "Settings does not show the headset switched off"
    );
    driver.set_window_size(660, 900).await?;
    driver.snapshot("config-strip-narrow").await?;
    driver.set_window_size(DOCKED.0, DOCKED.1).await?;
    driver.press_nth(HEADSET_INCLUDE, 0).await?;
    driver
        .wait_until("the headset back on in the strip", async || {
            pressed(&switch("Headset")).await
        })
        .await?;

    driver.press_nth(HDMI_ENABLED, 0).await?;
    driver.wait_count(SWITCH, 1).await?;
    driver
        .wait_count(By::XPath(switch("HDMI speakers")), 0)
        .await?;
    driver.close_window(APP_SETTINGS).await?;

    open_view(driver).await?;
    driver.press_nth(GROUP_CONFIG, 0).await?;
    driver.wait_count(STRIP, 0).await?;
    driver.close_menu().await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    open_view(driver).await?;
    driver
        .wait_count(&format!("{GROUP_CONFIG}[aria-pressed='false']"), 1)
        .await?;
    ensure!(
        driver.find_all(By::Css(STRIP)).await?.is_empty(),
        "a hidden configuration strip came back after a reload"
    );
    driver.press_nth(GROUP_CONFIG, 0).await?;
    driver.wait_count(STRIP, 1).await?;
    driver.close_menu().await
}

/// **Putting two channels the right way round is not a decision that wants a
/// mode.** A strip is dragged into place on a locked mixer, like every other
/// mixer there is.
#[tracing::instrument(skip_all)]
pub async fn a_strip_is_dragged_into_place_without_unlocking(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_count(STRIP_BANDS, 6).await?;
    driver.wait_count(STRIP_HANDLES, 6).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(ADD_INPUT, 1).await?;
    driver.wait_count(STRIP_HANDLES, 6).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(ADD_INPUT, 0).await?;

    driver
        .strip_menu(By::XPath(MAIN_BUS_MENU), 0, "sends")
        .await?;
    driver.wait_texts(SENDS_TITLE, ["main"]).await?;

    driver.wait_count(By::XPath(SENDS_BANDS), 2).await?;
    driver.wait_count(By::XPath(SENDS_HANDLES), 1).await?;

    Ok(())
}

/// Send to fader: pressing a bus's sources button gives that mixer's own
/// inputs section over to the sends feeding it, in place, and says whose they
/// are. Unlocked, every input is there whether or not it is routed, each with
/// the button that makes the route. Clearing the bar is the way back.
#[tracing::instrument(skip_all)]
pub async fn receives_give_the_inputs_section_over_and_are_wired_up_in_place(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(SENDS_TITLE, 0).await?;

    driver.strip_menu(BUS_MENU, 0, "receives").await?;

    driver.wait_count(SENDS_TITLE, 1).await?;

    let title = driver
        .find_one_by(SENDS_TITLE)
        .await?
        .prop("textContent")
        .await?;
    ensure!(
        title.contains("main"),
        "sends are not titled by the bus: {title}"
    );

    // Visible while locked too: the routes view shows every strip on the far
    // side by default, and they can be wired there as well. Edit is still
    // pressed here because the rest of this test is about what it governs.
    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver.wait_count(STRIP_LINK, 1).await?;

    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["input1", "main"])
        .await?;

    driver.find_one_by(STRIP_LINK).await?.click().await?;
    driver
        .wait_count("[data-test='strip-link'].livemix-active", 1)
        .await?;

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    driver.find_one_by(STRIP_LINK).await?.click().await?;
    driver
        .wait_count("[data-test='strip-link'].livemix-active", 0)
        .await?;

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    // Clearing the bar's own way back is the only way back, now that there is
    // no second window to close instead: it gives the inputs section back to
    // the desk, in the one window there was ever going to be.
    driver
        .find_one_by("[data-test='mix-showing-clear']")
        .await?
        .click()
        .await?;
    driver.wait_count(SENDS_TITLE, 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    Ok(())
}

/// **Every channel is between two sets of strips, and both are on offer.**
#[tracing::instrument(skip_all)]
pub async fn every_channel_shows_what_it_sends_to_and_what_feeds_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 2)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    for (menu, index, empty) in [
        (INPUT_PORTS, 0, "receives"),
        (INPUT_PORTS, 1, "sends"),
        (BUS_STRIPS, 0, ""),
    ] {
        driver
            .context_press_nth(&format!("{menu} [data-test='strip-menu']"), index)
            .await?;

        driver.wait_count("[data-test='sends']", 1).await?;
        driver.wait_count("[data-test='receives']", 1).await?;
        driver
            .wait_count(
                "[data-test='sends'][aria-disabled='true']",
                usize::from(empty == "sends"),
            )
            .await?;
        driver
            .wait_count(
                "[data-test='receives'][aria-disabled='true']",
                usize::from(empty == "receives"),
            )
            .await?;

        driver.close_menu().await?;
    }

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;

    driver.wait_count(SENDS_TITLE, 1).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver
        .wait_count("strip[data-target-type='direct']", 1)
        .await?;

    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["input1", "main", "output1"])
        .await?;

    driver
        .wait_count("strip[data-target-type='direct'] fader", 1)
        .await?;
    driver
        .wait_count("strip[data-target-type='direct'] [data-test='mute']", 1)
        .await?;
    driver
        .wait_count("strip[data-target-type='direct'] [data-test='solo']", 1)
        .await?;

    let control = driver
        .find_one_by("strip[data-target-type='direct'] fader")
        .await?
        .attr("data-control")
        .await?;

    ensure!(
        control.starts_with("out:") && control.ends_with("/gain"),
        "a direct out read from the source's side rides the destination \
             port's own fader, and says so: {control}"
    );

    driver
        .press_nth(
            "strip[data-target-type='direct'] [data-test='strip-link']",
            0,
        )
        .await?;

    driver
        .wait_count(
            "strip[data-target-type='direct'] [data-test='strip-link'].livemix-active",
            1,
        )
        .await?;

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    // The bar's own way back, now that there is one window rather than two:
    // it has to be given back before another strip can be given it instead.
    driver
        .find_one_by("[data-test='mix-showing-clear']")
        .await?
        .click()
        .await?;
    driver.wait_count(SENDS_TITLE, 0).await?;

    driver
        .strip_menu(By::XPath(PORT_MENUS), 1, "receives")
        .await?;

    driver.wait_texts(SENDS_TITLE, ["output1"]).await?;

    driver
        .wait_count("strip[data-target-type='direct']", 1)
        .await?;

    // Visible while locked too, the same as every other far side: showing
    // every candidate rather than only the live ones is the filter's default.
    driver
        .wait_count("strip[data-target-type='bus-output']", 1)
        .await?;

    driver.press_nth(By::XPath(RECEIVES_EDIT), 0).await?;
    driver
        .wait_count("strip[data-target-type='bus-output']", 1)
        .await?;

    driver
        .press_nth(
            "strip[data-target-type='bus-output'] [data-test='strip-link']",
            0,
        )
        .await?;

    driver
        .wait_count(
            "strip[data-target-type='bus-output'] [data-test='strip-link'].livemix-active",
            1,
        )
        .await?;

    driver.press_nth(By::XPath(RECEIVES_EDIT), 0).await?;

    driver
        .find_one_by("[data-test='mix-showing-clear']")
        .await?
        .click()
        .await?;
    driver.wait_count(SENDS_TITLE, 0).await?;

    driver.strip_menu(BUS_MENU, 0, "sends").await?;

    driver.wait_texts(SENDS_TITLE, ["main"]).await?;
    driver
        .wait_count("strip[data-target-type='bus-output']", 1)
        .await?;

    Ok(())
}

/// Route menus switch the filtered mixer to the strip named on the clicked row.
#[tracing::instrument(skip_all)]
pub async fn a_route_strips_menu_watches_another_strips_routes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 2)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    const DIRECT_MENU: &str = "strip[data-target-type='direct'] [data-test='strip-menu']";
    const TITLE: &str = ".livemix-window-title-text";

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;
    driver.wait_texts(TITLE, ["Sends: input1"]).await?;
    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["input1", "main", "output1"])
        .await?;

    // Repeat the cross-strip navigation without clearing the filter in between.
    for _ in 0..2 {
        driver.context_press_nth(DIRECT_MENU, 0).await?;
        for action in ["config", "raw", "routes-in", "routes-out", "receives"] {
            driver
                .wait_count(&format!("menu [data-test='{action}']"), 1)
                .await?;
            driver
                .wait_count(
                    &format!("menu [data-test='{action}'][aria-disabled='true']"),
                    0,
                )
                .await?;
        }
        driver
            .wait_count("menu [data-test='sends'][aria-disabled='true']", 1)
            .await?;
        driver
            .wait_count("menu [data-test='strip-remove']", 0)
            .await?;
        driver.press_nth("menu [data-test='receives']", 0).await?;
        driver.wait_texts(TITLE, ["Feeds: output1"]).await?;
        driver
            .wait_texts(By::XPath(ROUTE_NAMES), ["main", "input1", "output1"])
            .await?;

        driver.strip_menu(BUS_OUT_MENU, 0, "sends").await?;
        driver.wait_texts(TITLE, ["Sends: main"]).await?;
        driver
            .wait_texts(By::XPath(ROUTE_NAMES), ["main", "output1"])
            .await?;

        // Both actions on the current anchor still work in the filtered mixer.
        driver.strip_menu(BUS_MENU, 0, "receives").await?;
        driver.wait_texts(TITLE, ["Feeds: main"]).await?;
        driver
            .wait_texts(By::XPath(ROUTE_NAMES), ["input1", "main"])
            .await?;
        driver.strip_menu(BUS_MENU, 0, "sends").await?;
        driver.wait_texts(TITLE, ["Sends: main"]).await?;

        driver.strip_menu(BUS_OUT_MENU, 0, "receives").await?;
        driver.wait_texts(TITLE, ["Feeds: output1"]).await?;
        driver.strip_menu(DIRECT_MENU, 0, "sends").await?;
        driver.wait_texts(TITLE, ["Sends: input1"]).await?;
    }

    driver.strip_menu(DIRECT_MENU, 0, "config").await?;
    driver.wait_count("[data-window='config']", 1).await?;
    ensure!(
        driver
            .find_one_by("[data-test='config-name']")
            .await?
            .value()
            .await?
            == "output1",
        "the direct route's configuration must target the displayed output"
    );
    driver.close_window("[data-window='config']").await?;
    driver.wait_page("page-mix").await?;
    // An unconnected candidate has no stored route for the raw window to read.
    driver.press_nth(EDIT, 0).await?;
    driver
        .press_nth(
            "strip[data-target-type='direct'] [data-test='strip-link']",
            0,
        )
        .await?;
    driver
        .wait_count(
            "strip[data-target-type='direct'] [data-test='strip-link'].livemix-active",
            1,
        )
        .await?;
    driver.press_nth(EDIT, 0).await?;
    driver.strip_menu(DIRECT_MENU, 0, "raw").await?;
    driver
        .wait_count("[data-window^='raw:direct:'] [data-test='raw-table']", 1)
        .await?;
    driver.close_window("[data-window^='raw:direct:']").await?;
    driver.wait_page("page-mix").await?;

    driver
        .find_one_by("[data-test='mix-showing-clear']")
        .await?
        .click()
        .await?;
    driver.wait_count(SENDS_TITLE, 0).await?;

    // Main-mixer actions must resolve to the same target and route contents.
    driver
        .strip_menu(By::XPath(PORT_MENUS), 1, "receives")
        .await?;
    driver.wait_texts(TITLE, ["Feeds: output1"]).await?;
    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["main", "input1", "output1"])
        .await?;
    driver
        .press_nth("[data-test='mix-showing-clear']", 0)
        .await?;
    driver.strip_menu(BUS_MENU, 0, "sends").await?;
    driver.wait_texts(TITLE, ["Sends: main"]).await?;
    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["main", "output1"])
        .await?;

    Ok(())
}

async fn watch_bus_from_input_sends(driver: &TestDriver, action: &str, title: &str) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.press_nth(EDIT, 0).await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver.wait_count(INPUT_PORTS, 2).await?;
    driver.press_nth(EDIT, 0).await?;
    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;
    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["input1", "main", "output1"])
        .await?;

    driver
        .context_press_nth(
            "strip[data-target-type='bus-input'] [data-test='strip-menu']",
            0,
        )
        .await?;
    driver.snapshot(&format!("send-menu-{action}")).await?;
    ensure!(
        driver
            .find_all(By::Css(format!(
                "menu [data-test='{action}'][aria-disabled='true']"
            )))
            .await?
            .is_empty(),
        "the send row named main must offer {action} for that bus"
    );
    driver
        .press_nth(&format!("menu [data-test='{action}']"), 0)
        .await?;
    driver
        .wait_texts(".livemix-window-title-text", [title])
        .await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn a_route_strips_menu_watches_the_named_bus_sends(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    watch_bus_from_input_sends(driver, "sends", "Sends: main").await
}

#[tracing::instrument(skip_all)]
pub async fn a_route_strips_menu_watches_the_named_bus_feeds(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    watch_bus_from_input_sends(driver, "receives", "Feeds: main").await
}

/// **A route that is wired survives the mixer being locked, read from either
/// end.** The bus's own side of that is asserted above; this is the same link
/// seen from the input port feeding it, which is the reading with no test until
/// now.
#[tracing::instrument(skip_all)]
pub async fn an_input_ports_sends_survive_the_lock(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;

    driver.wait_count(SENDS_TITLE, 1).await?;

    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;

    driver.press_nth(STRIP_LINK, 0).await?;
    driver
        .wait_count("[data-test='strip-link'].livemix-active", 1)
        .await?;

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["input1", "main"])
        .await?;
    Ok(())
}

/// Walk one kind of route strip's link press with the mixer locked: the press
/// is there, it links, it unlinks again, and the blocks Edit holds back never
/// appear while it is being used. `strips` selects the kind.
async fn link_and_unlink(driver: &TestDriver, strips: &str) -> Result<()> {
    let link = format!("{strips} {STRIP_LINK}");
    let active = format!("{strips} {STRIP_LINK}.livemix-active");

    driver.wait_count(&link, 1).await?;
    driver.wait_count(STRIP_EDIT_SHOWN, 0).await?;

    // Said before the press so that the press below is known to be what turned
    // it on, rather than reading a route that was already joined up.
    driver.wait_count(&active, 0).await?;

    driver
        .wait_count(&format!("{link} icon[name='plus']"), 1)
        .await?;

    driver.press_nth(&link, 0).await?;
    driver.wait_count(&active, 1).await?;

    // Assigned, it wears the group glyph: the link glyph is the connected
    // switch's.
    driver
        .wait_count(&format!("{active} icon[name='rectangle-group']"), 1)
        .await?;

    driver.press_nth(&link, 0).await?;
    driver.wait_count(&active, 0).await?;

    driver.wait_count(STRIP_EDIT_SHOWN, 0).await
}

/// **A route is patched with the mixer locked.** Linking and unlinking a route
/// is ordinary mixing rather than arranging the desk, so the link press on a
/// route strip answers without Edit being turned on first. All three kinds of
/// route strip are walked - the send onto a bus, the direct route to another
/// port, and the bus output delivering onto one - because the gate came off the
/// three of them together, and a gate put back on any one alone would otherwise
/// be held by nothing. What Edit still holds back is asserted throughout: the
/// hide block the subject strip carries stays away until the mixer is unlocked.
#[tracing::instrument(skip_all)]
pub async fn a_route_is_linked_without_unlocking_the_mixer(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 2)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // The input port's sends hold two of the three at once: the send onto the
    // bus, and the direct route to the output port added beside it.
    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;

    driver.wait_count(SENDS_TITLE, 1).await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver.wait_count(DIRECT_STRIPS, 1).await?;

    link_and_unlink(driver, INPUT_STRIPS).await?;
    link_and_unlink(driver, DIRECT_STRIPS).await?;

    driver
        .find_one_by("[data-test='mix-showing-clear']")
        .await?
        .click()
        .await?;
    driver.wait_count(SENDS_TITLE, 0).await?;

    // The third stands on the other side of the desk: what feeds the output
    // port, which is the bus delivering onto it.
    driver
        .strip_menu(By::XPath(PORT_MENUS), 1, "receives")
        .await?;

    driver.wait_count(SENDS_TITLE, 1).await?;
    driver.wait_count(BUS_OUT_STRIPS, 1).await?;

    link_and_unlink(driver, BUS_OUT_STRIPS).await?;
    Ok(())
}

/// **One mixer, whichever routes it is aimed at.** Asking a different strip
/// for its routes re-aims the same mixer in place, and its title follows -
/// there is never a second one to open instead.
#[tracing::instrument(skip_all)]
pub async fn one_mixer_shows_whichever_routes_were_asked_for(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    // Solo, a window carries its own title rather than a tab's: [`MIX_TABS`]
    // stays 0 throughout, since re-aiming the one mixer never opens another.
    const TITLE: &str = ".livemix-window-title-text";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(MIX_TABS, 0).await?;

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;
    driver.wait_texts(TITLE, ["Sends: input1"]).await?;
    driver.wait_count(MIX_TABS, 0).await?;

    driver
        .find_one_by("[data-test='mix-showing-clear']")
        .await?
        .click()
        .await?;

    driver.strip_menu(By::XPath(PORT_MENUS), 1, "sends").await?;
    driver.wait_texts(TITLE, ["Sends: input2"]).await?;

    driver
        .find_one_by("[data-test='mix-showing-clear']")
        .await?
        .click()
        .await?;

    driver.strip_menu(BUS_MENU, 0, "receives").await?;
    driver.wait_texts(TITLE, ["Feeds: main"]).await?;
    Ok(())
}

/// **Where a route is taken from is the route's own, and it is set where the
/// route is drawn.**
#[tracing::instrument(skip_all)]
pub async fn a_route_says_where_it_is_taken_from(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver.wait_count(INPUT_PORTS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;
    driver.wait_count(SENDS_TITLE, 1).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    for kind in ["bus-input", "direct"] {
        driver
            .wait_count(&format!("strip[data-target-type='{kind}'] {SOURCE_TAP}"), 1)
            .await?;
    }

    driver
        .wait_count(
            "strip[data-target-type='bus-input'] [data-test='meter-tap']",
            1,
        )
        .await?;

    driver
        .wait_count(
            "strip[data-target-type='direct'] [data-test='meter-tap']",
            0,
        )
        .await?;

    driver
        .press_nth(
            "strip[data-target-type='direct'] [data-test='strip-link']",
            0,
        )
        .await?;

    driver
        .wait_count(
            "strip[data-target-type='direct'] [data-test='strip-link'].livemix-active",
            1,
        )
        .await?;

    const DIRECT_SOURCE: &str = "strip[data-target-type='direct'] [data-test='source-tap']";

    driver.press_nth(DIRECT_SOURCE, 0).await?;

    driver.wait_count(TAP_POINTS, 4).await?;
    driver.press_nth(TAP_POINTS, 0).await?;

    driver
        .wait_count(&format!("{DIRECT_SOURCE} .livemix-tap.livemix-pre"), 1)
        .await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver
        .wait_count(&format!("{DIRECT_SOURCE} .livemix-tap.livemix-pre"), 1)
        .await?;

    driver
        .find_one_by("[data-test='mix-showing-clear']")
        .await?
        .click()
        .await?;
    driver.wait_count(SENDS_TITLE, 0).await?;

    driver.strip_menu(BUS_MENU, 0, "sends").await?;
    driver.wait_texts(SENDS_TITLE, ["main"]).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    driver
        .wait_count("strip[data-target-type='bus-output']", 1)
        .await?;

    driver
        .wait_count(
            &format!("strip[data-target-type='bus-output'] {SOURCE_TAP}"),
            0,
        )
        .await?;

    driver.context_press_nth(BUS_OUT_MENU, 0).await?;
    driver.wait_count(SOURCE_TAP, 0).await?;
    Ok(())
}

/// Hiding a strip has to show on the mixer that asked for it, immediately.
/// This is the local-update rule: a change this client made is never reported
/// back to it, so a mutator that does not apply it here is a button that does
/// nothing.
#[tracing::instrument(skip_all)]
pub async fn hiding_a_strip_shows_on_the_mixer_that_asked(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.context_press_nth(BUS_MENU, 0).await?;

    driver.wait_count(STRIP_SHOWN, 1).await?;
    driver
        .wait_count("[data-test='strip-shown']:not(.livemix-active)", 0)
        .await?;
    driver.wait_count("strip.livemix-hidden", 0).await?;
    driver.find_one_by(STRIP_SHOWN).await?.click().await?;

    driver
        .wait_count("[data-test='strip-shown']:not(.livemix-active)", 1)
        .await?;

    driver.wait_count("strip.livemix-hidden", 1).await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn strip_visibility_is_saved_per_view_and_session_and_editing_can_restore_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count(BUS_STRIPS, 1).await?;
    let first = driver
        .find_one_by("[data-window^='mix:']")
        .await?
        .attr("data-window")
        .await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.context_press_nth(BUS_MENU, 0).await?;
    driver.find_one_by(STRIP_SHOWN).await?.click().await?;
    driver.wait_count("strip.livemix-hidden", 1).await?;
    driver.close_menu().await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(BUS_STRIPS, 0).await?;

    driver.add_mixer().await?;
    driver.wait_count(BUS_STRIPS, 1).await?;
    driver
        .find_one_by(&format!("[data-tab='{first}']"))
        .await?
        .click()
        .await?;
    driver.wait_count(BUS_STRIPS, 0).await?;
    driver.reload().await?;
    driver
        .wait_count(&format!("[data-window='{first}']"), 1)
        .await?;
    driver.wait_count(BUS_STRIPS, 0).await?;

    // The same strips belong to the desk, but hiding one belongs to this
    // session's view. A new session must not inherit that hidden exception.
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
    driver.wait_count("[data-window='session']", 1).await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.wait_count(BUS_STRIPS, 1).await?;
    driver
        .find_one_by("[data-test='session-select']")
        .await?
        .click()
        .await?;
    driver
        .find_one_by(".livemix-session-join:not(.livemix-active)")
        .await?
        .click()
        .await?;
    driver
        .wait_count(&format!("[data-window='{first}']"), 1)
        .await?;
    driver.wait_count(BUS_STRIPS, 0).await?;

    // Editing exposes the hidden strip without clearing its stored choice;
    // the eye restores it, and that restoration also survives a reload.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count("strip.livemix-hidden", 1).await?;
    driver.context_press_nth(BUS_MENU, 0).await?;
    driver
        .wait_count("[data-test='strip-shown']:not(.livemix-active)", 1)
        .await?;
    driver.find_one_by(STRIP_SHOWN).await?.click().await?;
    driver.wait_count("strip.livemix-hidden", 0).await?;
    driver.close_menu().await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(BUS_STRIPS, 1).await?;
    driver.reload().await?;
    driver
        .wait_count(&format!("[data-window='{first}']"), 1)
        .await?;
    driver.wait_count(BUS_STRIPS, 1).await?;
    Ok(())
}

/// **The two questions a strip is read for, a row each**: where the fader has
/// been pushed, and how loud that came out.
#[tracing::instrument(skip_all)]
pub async fn a_fader_reads_out_its_position_and_its_peak(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    const READOUTS: &str = "strip[data-target-type='port'] [data-test='readouts']";

    driver.wait_count(READOUTS, 1).await?;
    driver
        .wait_texts(&format!("{READOUTS} > *"), ["0.0", "-∞"])
        .await?;

    driver
        .wait_count(
            &format!("{READOUTS} [data-test='peak'].livemix-clickable"),
            1,
        )
        .await?;

    for reset in [false, true] {
        let peak = driver
            .find_one_by(&format!("{READOUTS} [data-test='peak']"))
            .await?;
        if reset {
            // A pointer click leaves the cursor resting on the button, which
            // would paint it with its own `:hover` shade rather than the plain
            // background the assertion below checks for; a keyboard press
            // reaches the same handler without moving the pointer there.
            peak.send_keys("\u{e007}").await?;
        }

        driver
            .wait_texts(&format!("{READOUTS} > *"), ["0.0", "-∞"])
            .await?;
        for band in ["under", "warn", "over"] {
            driver
                .wait_count(&format!("{READOUTS} [data-test='peak'].{band}"), 0)
                .await?;
        }
        let position = driver
            .find_one_by(&format!("{READOUTS} [data-test='position']"))
            .await?;
        ensure!(
            peak.css("background-color").await? == position.css("background-color").await?,
            "a silent peak must use the neutral plate before and after reset"
        );
    }

    for selector in [
        format!("{READOUTS} > [data-test='position']"),
        format!("{READOUTS} > [data-test='peak']"),
    ] {
        let ground = driver
            .find_one_by(&selector)
            .await?
            .css("background-color")
            .await?;

        ensure!(
            !ground.contains("rgba(0, 0, 0, 0)"),
            "{selector} has no ground: {ground:?}"
        );
    }

    Ok(())
}

/// **A row of tabs is part of the titlebar, and says which window is up.**
#[tracing::instrument(skip_all)]
pub async fn a_tab_row_is_part_of_the_titlebar(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "rules").await?;
    driver
        .wait_count(".livemix-window-tabs .livemix-tab", 2)
        .await?;

    driver
        .wait_count(".livemix-window-title > .livemix-window-tabs", 1)
        .await?;

    async fn ground(driver: &TestDriver, selector: &str) -> Result<String> {
        driver
            .find_one_by(selector)
            .await?
            .css("background-color")
            .await
    }

    let resting = ground(
        driver,
        ".livemix-window-tabs .livemix-tab:not(.livemix-active)",
    )
    .await?;

    ensure!(
        resting.contains("rgba(0, 0, 0, 0)"),
        "a tab that is not showing has a ground of its own rather than melting \
         into the titlebar: {resting:?}"
    );

    // The tab that is up is marked by a line along its foot, and only that tab.
    let marked = async |selector: &str| -> Result<bool> {
        let shadow = driver
            .find_one_by(selector)
            .await?
            .css("box-shadow")
            .await?;
        Ok(shadow.contains("inset") && !shadow.contains("rgba(0, 0, 0, 0)"))
    };

    ensure!(
        marked(".livemix-window-tabs .livemix-tab.livemix-active").await?,
        "the tab that is up carries no mark along its foot"
    );

    ensure!(
        !marked(".livemix-window-tabs .livemix-tab:not(.livemix-active)").await?,
        "a tab that is not up carries the mark of the one that is"
    );

    async fn measured(driver: &TestDriver, selector: &str, property: &str) -> Result<f64> {
        let found = driver.find_all(By::Css(selector)).await?;

        let first = found
            .first()
            .with_context(|| format!("{selector}: nothing to measure"))?;

        let length = first.css(property).await?;

        length
            .trim_end_matches("px")
            .parse()
            .with_context(|| format!("{selector}: {length:?} is not a {property}"))
    }

    async fn tall(driver: &TestDriver, selector: &str) -> Result<f64> {
        measured(driver, selector, "height").await
    }

    const BAR: &str = ".livemix-window-title:has(.livemix-window-tabs)";

    let tab = tall(driver, ".livemix-window-tabs .livemix-tab.livemix-active").await?;
    let btn = tall(driver, &format!("{BAR} .livemix-window-btn")).await?;

    ensure!(
        tab > btn,
        "a tab is no taller than a control, so it reads as one more menu: tab {tab}, button {btn}"
    );

    let named = driver
        .find_one_by(".livemix-window-tabs .livemix-tab.livemix-active")
        .await?
        .attr("title")
        .await?;

    ensure!(!named.is_empty(), "a tab carries no name to hover for");

    const CLOSE: &str = ".livemix-window-tabs .livemix-tab.livemix-active .livemix-tab-close";

    let down = tall(driver, CLOSE).await?;
    let across = measured(driver, CLOSE, "width").await?;

    ensure!(
        (across - down).abs() < 1.0,
        "the cross that closes a tab is not square: {across} by {down}"
    );

    driver.find_one_by(CLOSE).await?.hover().await?;
    driver.snapshot("window-tabs").await?;

    driver.set_window_size(560, 700).await?;

    driver
        .wait_until("the names to give way before the tabs do", async || {
            let tabs = driver
                .find_all(By::Css(".livemix-window-tabs .livemix-tab"))
                .await?;
            Ok(tabs.len() == 2)
        })
        .await?;

    driver.snapshot("window-tabs-narrow").await?;

    Ok(())
}

/// **A channel's rules are one press from its strip**, on the row under the one
/// that shows its links.
#[tracing::instrument(skip_all)]
pub async fn a_strips_menu_opens_its_own_rules(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count("[data-window^='rules:']", 0).await?;

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "rules").await?;

    driver.wait_count("[data-window^='rules:']", 1).await?;
    driver
        .wait_texts(
            ".livemix-window-tabs .livemix-tab.livemix-active .livemix-tab-text",
            ["Rules: input1"],
        )
        .await?;

    driver.raise_tab("Mixer").await?;
    driver.context_press_nth(BUS_MENU, 0).await?;
    driver.wait_count("[data-test='rules']", 0).await?;
    Ok(())
}

/// **A strip is disconnected from its switch and connected again from its
/// menu.** A disconnected strip is dimmed and marked whatever its layout, the
/// switch says so, and it is still disconnected after a reload.
#[tracing::instrument(skip_all)]
pub async fn a_strip_is_disconnected_and_connected_again(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SWITCH: &str = "strip[data-target-type='port'] [data-test='strip-connected']";
    const MARK: &str = "strip[data-target-type='port'] [data-test='strip-disconnected']";
    const OFFERED: &str = "[data-test='config-disconnectable']";
    const CONNECTED: &str = "[data-test='config-connected']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(SWITCH, 0).await?;
    driver
        .strip_menu(By::XPath(PORT_MENUS), 0, "config")
        .await?;
    driver
        .wait_count(&format!("{OFFERED}[aria-pressed='false']"), 1)
        .await?;
    driver.wait_count(CONNECTED, 0).await?;

    driver.press_nth(OFFERED, 0).await?;
    driver
        .wait_count(&format!("{CONNECTED}[aria-pressed='true']"), 1)
        .await?;

    driver
        .press_nth(
            "[data-test='setting-config-disconnectable'] .livemix-form-help-manual",
            0,
        )
        .await?;
    driver
        .wait_texts("[data-test='help-title']", ["Port matching"])
        .await?;
    driver.press_nth("[data-test='help-close']", 0).await?;

    driver
        .press_nth(
            "[data-test='setting-config-device'] .livemix-form-help-manual",
            0,
        )
        .await?;
    driver
        .wait_texts("[data-test='help-title']", ["livemix and PipeWire"])
        .await?;
    driver.press_nth("[data-test='help-close']", 0).await?;

    let first = driver
        .find_first("[data-test^='setting-']")
        .await?
        .attr("data-test")
        .await?;
    ensure!(
        first == "setting-strip-connected",
        "the connected switch is not the first setting: {first}"
    );

    driver.press_nth(CONNECTED, 0).await?;
    driver.wait_count("strip.livemix-disconnected", 1).await?;
    driver.wait_count(MARK, 1).await?;

    driver.reload().await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.wait_count("strip.livemix-disconnected", 1).await?;
    driver.wait_count(MARK, 1).await?;

    driver
        .strip_menu(By::XPath(PORT_MENUS), 0, "config")
        .await?;
    driver
        .wait_count(&format!("{OFFERED}[aria-pressed='true']"), 1)
        .await?;
    driver.press_nth(OFFERED, 0).await?;

    driver.wait_count("strip.livemix-disconnected", 0).await?;
    driver.wait_count(MARK, 0).await?;
    driver.wait_count(CONNECTED, 0).await?;
    Ok(())
}

/// **A DCA's own strip stands at the head of what it connects to, so the
/// column is never narrower than a strip even when nothing is connected yet —
/// and an output port or a bus can be connected exactly as a port can.**
#[tracing::instrument(skip_all)]
pub async fn a_dcas_connect_view_pins_itself_and_reaches_outputs_and_buses(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const DCA_MENU: &str = "strip[data-target-type='dca'] [data-test='strip-menu']";

    const CONNECT_DCA: &str =
        "//*[@data-window][.//*[@data-test='mix-showing-chip']]//strip[@data-target-type='dca']";
    const CONNECT_BUS: &str =
        "//*[@data-window][.//*[@data-test='mix-showing-chip']]//strip[@data-target-type='bus']";
    const CONNECT_PORT: &str =
        "//*[@data-window][.//*[@data-test='mix-showing-chip']]//strip[@data-target-type='port']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.press_nth("[data-test='add-bus']", 0).await?;
    driver.wait_count(BUS_STRIPS, 2).await?;
    driver.press_nth("[data-test='add-dca']", 0).await?;
    driver
        .wait_count("strip[data-target-type='dca']", 1)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(DCA_MENU, 0, "receives").await?;
    driver.wait_count(SENDS_TITLE, 1).await?;

    // Nothing is connected yet, and the pinned strip is there anyway.
    driver.wait_count(By::XPath(CONNECT_DCA), 1).await?;
    driver.wait_count(By::XPath(CONNECT_BUS), 0).await?;
    driver.wait_count(By::XPath(CONNECT_PORT), 0).await?;

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    // Editing shows every bus, the pre-existing main one included.
    driver.wait_count(By::XPath(CONNECT_BUS), 2).await?;
    driver.wait_count(By::XPath(CONNECT_PORT), 1).await?;

    // Index 1: the main bus is first, the one just added is second.
    driver
        .press_nth(
            By::XPath(format!("{CONNECT_BUS}//*[@data-test='strip-link']")),
            1,
        )
        .await?;

    driver
        .find_one_by_xpath(&format!("{CONNECT_PORT}//*[@data-test='strip-link']"))
        .await?
        .click()
        .await?;

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    // Locked again, and both connections survived leaving editing.
    driver.wait_count(By::XPath(CONNECT_DCA), 1).await?;
    driver.wait_count(By::XPath(CONNECT_BUS), 1).await?;
    driver.wait_count(By::XPath(CONNECT_PORT), 1).await?;

    driver.snapshot("dca-connect-view").await?;

    Ok(())
}

/// **A strip is put under a DCA from its own settings, and taken back out
/// there.** The section lists what the strip already rides, one row each; the
/// ghost at its foot offers what is left, and the cross on a row takes the
/// strip back out. What was taken out is gone from the DCA's own connect list
/// as well, which is the same assignment read from the other end.
#[tracing::instrument(skip_all)]
pub async fn a_strip_rides_a_dca_and_is_taken_back_out_from_its_settings(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const DCA_MENUS: &str = "strip[data-target-type='dca'] [data-test='strip-menu']";
    const DCA_STRIPS: &str = "strip[data-target-type='dca']";
    const WINDOW: &str = "[data-window='config']";

    let scoped = |test: &str| format!("{WINDOW} [data-test='{test}']");

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.context_press_nth(PORT_TOOLS, 0).await?;
    driver.press_nth("menu [data-test='config']", 0).await?;
    driver.wait_count(WINDOW, 1).await?;

    // A desk with no DCAs at all says so, and offers nothing to press.
    driver.wait_count(&scoped("dca-none"), 1).await?;
    driver.wait_count(&scoped("dca-assigned"), 0).await?;
    driver.wait_count(&scoped("dca-add"), 0).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-dca']", 0).await?;
    driver.press_nth("[data-test='add-dca']", 0).await?;
    driver.wait_count(DCA_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // There are DCAs now and this strip is under none of them, which is a
    // different line and a ghost to press.
    driver.wait_count(&scoped("dca-unassigned"), 1).await?;
    driver.wait_count(&scoped("dca-none"), 0).await?;
    driver.wait_count(&scoped("dca-assigned"), 0).await?;

    driver.snapshot("config-dcas-none").await?;

    for expected in [1, 2] {
        driver.press_nth(&scoped("dca-add"), 0).await?;
        driver.press_nth("menu [data-test='dca-item']", 0).await?;
        driver.wait_count(&scoped("dca-assigned"), expected).await?;
    }

    // Both are ridden, so there is nothing left for the ghost to offer.
    driver.wait_count(&scoped("dca-unassigned"), 0).await?;
    driver.wait_count(&scoped("dca-add"), 0).await?;

    driver.snapshot("config-dcas").await?;

    driver
        .wait_count(".livemix-form.livemix-narrow [data-test='dca-table']", 1)
        .await?;
    let table = driver.find_one_by(&scoped("dca-table")).await?;
    let tokens = driver
        .find_all(By::Css(format!(
            "{} .livemix-dca-cell",
            scoped("dca-assigned")
        )))
        .await?;
    let buttons = driver.find_all(By::Css(scoped("dca-unlink"))).await?;
    ensure!(tokens.len() == 2 && buttons.len() == 2);
    let bounds = table.rect().await?;
    for (token, button) in tokens.iter().zip(&buttons) {
        let token = token.rect().await?;
        let button = button.rect().await?;
        ensure!(
            token.x + token.width <= button.x + 1.0
                && button.x + button.width <= bounds.x + bounds.width + 1.0,
            "the DCA's cell and its unlink press share one line inside the list"
        );
        ensure!(
            (token.y + token.height / 2.0 - button.y - button.height / 2.0).abs() < 1.0,
            "an unlink button must not drop below a short DCA name"
        );
    }

    driver.press_nth(&scoped("dca-unlink"), 0).await?;
    driver.wait_count(&scoped("dca-assigned"), 1).await?;
    driver.wait_count(&scoped("dca-add"), 1).await?;

    // The first DCA has lost the strip and the second still has it, read from
    // the DCAs' own settings rather than from the strip's.
    driver.context_press_nth(DCA_MENUS, 0).await?;
    driver.press_nth("menu [data-test='config']", 0).await?;
    driver.wait_count(&scoped("dca-connect-none"), 1).await?;

    driver.context_press_nth(DCA_MENUS, 1).await?;
    driver.press_nth("menu [data-test='config']", 0).await?;
    driver.wait_count(&scoped("dca-connect-item"), 1).await?;

    driver.open_window("toolbar-settings").await?;
    driver.choose("settings-tab", "strip-templates").await?;
    driver
        .press_nth("[data-test='strip-template-add']", 0)
        .await?;
    driver
        .wait_count(
            ".livemix-form.livemix-narrow [data-test='strip-templates-table']",
            1,
        )
        .await?;
    let field = driver
        .find_one_by("[data-test='strip-template-row'] [data-test='strip-template-name']")
        .await?
        .rect()
        .await?;
    let remove = driver
        .find_one_by("[data-test='strip-template-row'] [data-test='strip-template-remove']")
        .await?
        .rect()
        .await?;
    ensure!(
        field.x + field.width <= remove.x + 1.0
            && (field.y + field.height / 2.0 - remove.y - remove.height / 2.0).abs() < 1.0,
        "a layout's name and its presses share one line in a narrow form"
    );

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn dca_lists_use_the_chosen_colors_and_keep_the_unchosen_fallback(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const DCA_MENU: &str = "strip[data-target-type='dca'] [data-test='strip-menu']";
    const COLOUR: &str = "[data-test='setting-config-name']";
    const OFFER: &str = "[data-test='dca-item'] .livemix-dca-token";
    const ASSIGNED: &str = "[data-test='dca-assigned'] .livemix-dca-cell";

    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.press_nth("[data-test='add-dca']", 0).await?;
    driver
        .wait_count("strip[data-target-type='dca']", 1)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(DCA_MENU, 0, "config").await?;
    driver
        .find_one_by(&format!("{COLOUR} [data-test='colour-select']"))
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='colour-clear-all']")
        .await?
        .click()
        .await?;
    driver.close_menu().await?;
    driver.strip_menu(PORT_TOOLS, 0, "config").await?;
    driver.press_nth("[data-test='dca-add']", 0).await?;
    let token = driver.find_one_by(OFFER).await?;
    ensure!(!token.text().await?.is_empty());
    let fallback = token.css("background-color").await?;
    ensure!(
        fallback != "rgba(0, 0, 0, 0)",
        "an uncolored DCA still has its token skin"
    );
    driver.close_menu().await?;

    driver.strip_menu(DCA_MENU, 0, "config").await?;
    driver
        .find_one_by(&format!("{COLOUR} [data-test='colour-select']"))
        .await?
        .click()
        .await?;
    driver
        .press_nth("menu [data-test='colour-roll']", 0)
        .await?;
    let background = css_rgb(
        &driver
            .find_one_by("menu .livemix-segmented:nth-of-type(1) input[type='color']")
            .await?
            .value()
            .await?,
    )?;
    let foreground = css_rgb(
        &driver
            .find_one_by("menu .livemix-segmented:nth-of-type(2) input[type='color']")
            .await?
            .value()
            .await?,
    )?;
    driver.close_menu().await?;

    driver.strip_menu(PORT_TOOLS, 0, "config").await?;
    driver.press_nth("[data-test='dca-add']", 0).await?;
    let offered = driver.find_one_by(OFFER).await?;
    ensure!(
        offered.css("background-color").await? == background,
        "the chooser uses the DCA's chosen color"
    );
    ensure!(
        offered.css("color").await? == foreground,
        "the chooser uses the DCA's chosen text color"
    );
    ensure!(
        background != fallback,
        "the chosen color must exercise a non-default skin"
    );
    driver.press_nth("[data-test='dca-item']", 0).await?;
    driver.wait_count(ASSIGNED, 1).await?;
    let washed = driver
        .find_one_by(ASSIGNED)
        .await?
        .css("background-color")
        .await?;

    driver.strip_menu(DCA_MENU, 0, "config").await?;
    driver
        .find_one_by(&format!("{COLOUR} [data-test='colour-select']"))
        .await?
        .click()
        .await?;
    driver
        .find_one_by("[data-test='colour-clear-all']")
        .await?
        .click()
        .await?;
    driver.close_menu().await?;
    driver.strip_menu(PORT_TOOLS, 0, "config").await?;
    let plain = driver
        .find_one_by(ASSIGNED)
        .await?
        .css("background-color")
        .await?;
    ensure!(
        plain != washed && plain != "rgba(0, 0, 0, 0)",
        "the assigned row is washed in the chosen color, and in the DCA \
         fallback once it is cleared: {washed} then {plain}"
    );
    driver.press_nth("[data-test='dca-unlink']", 0).await?;
    driver.press_nth("[data-test='dca-add']", 0).await?;
    ensure!(
        driver
            .find_one_by(OFFER)
            .await?
            .css("background-color")
            .await?
            == fallback
    );
    Ok(())
}

fn css_rgb(hex: &str) -> Result<String> {
    let color = u32::from_str_radix(hex.trim_start_matches('#'), 16)?;
    Ok(format!(
        "rgb({}, {}, {})",
        (color >> 16) & 255,
        (color >> 8) & 255,
        color & 255
    ))
}

/// **A channel of notes is connected to a DCA like any other.** A DCA is a
/// shared fader, which is nothing to a channel with no fader, but it carries a
/// shared mute and a shared solo as well and grouping those across MIDI
/// channels is the point. So the connect view offers the channel, the
/// connection survives locking the view again, and the strip keeps the two
/// switches the DCA rides.
#[tracing::instrument(skip_all)]
pub async fn a_midi_channel_is_connected_to_a_dca_like_any_other(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const DCA_MENU: &str = "strip[data-target-type='dca'] [data-test='strip-menu']";

    const CONNECT_MIDI: &str = "//*[@data-window][.//*[@data-test='mix-showing-chip']]\
                                //strip[@data-target-type='port'][@data-signal='midi']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;

    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .context_click()
        .await?;

    driver
        .wait_count("[data-test='add-signal-midi']", 1)
        .await?;

    driver
        .find_one_by("[data-test='add-signal-midi']")
        .await?
        .click()
        .await?;

    driver.wait_count(INPUT_PORTS, 1).await?;

    driver.press_nth("[data-test='add-dca']", 0).await?;
    driver
        .wait_count("strip[data-target-type='dca']", 1)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(DCA_MENU, 0, "receives").await?;
    driver.wait_count(SENDS_TITLE, 1).await?;

    driver.wait_count(By::XPath(CONNECT_MIDI), 0).await?;

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    driver.wait_count(By::XPath(CONNECT_MIDI), 1).await?;

    driver
        .find_one_by_xpath(&format!("{CONNECT_MIDI}//*[@data-test='strip-link']"))
        .await?
        .click()
        .await?;

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    driver.wait_count(By::XPath(CONNECT_MIDI), 1).await?;

    for switch in ["mute", "solo"] {
        driver
            .wait_count(
                By::XPath(format!("{CONNECT_MIDI}//*[@data-test='{switch}']")),
                1,
            )
            .await?;
    }

    driver
        .wait_count(
            By::XPath(format!("{CONNECT_MIDI}//*[@data-test='position']")),
            0,
        )
        .await?;

    driver.snapshot("dca-connect-midi").await?;

    const CONNECT_DCA: &str =
        "//*[@data-window][.//*[@data-test='mix-showing-chip']]//strip[@data-target-type='dca']";
    let dca_readouts = format!("{CONNECT_DCA}//*[@data-test='readouts']");
    let midi_readouts = format!("{CONNECT_MIDI}//*[@data-test='readouts']");
    driver.wait_count(By::XPath(&dca_readouts), 1).await?;
    // The level is a setting of this DCA's own fader and stays live: a DCA
    // never greys, because what it rides can change at any moment. The peak is
    // a measurement, and a DCA has no signal of its own to measure.
    driver
        .wait_count(
            By::XPath(format!(
                "{CONNECT_DCA}//*[@data-test='position'][contains(@class, 'unavailable')]"
            )),
            0,
        )
        .await?;
    driver
        .wait_count(
            By::XPath(format!(
                "{CONNECT_DCA}//*[@data-test='peak'][contains(@class, 'unavailable')]"
            )),
            1,
        )
        .await?;
    driver
        .wait_count(
            By::XPath(format!(
                "{CONNECT_DCA}//*[@data-test='midi-event' or @data-test='midi-amount']"
            )),
            0,
        )
        .await?;
    driver
        .wait_count(
            By::XPath(format!("{CONNECT_MIDI}//*[@data-test='midi-event']")),
            1,
        )
        .await?;
    driver
        .wait_count(
            By::XPath(format!("{CONNECT_MIDI}//*[@data-test='midi-amount']")),
            1,
        )
        .await?;
    let group = driver
        .find_one_by_xpath(&dca_readouts)
        .await?
        .rect()
        .await?;
    let notes = driver
        .find_one_by_xpath(&midi_readouts)
        .await?
        .rect()
        .await?;
    ensure!(
        (group.height - notes.height).abs() < 1.0,
        "DCA neutral rows preserve MIDI strip alignment"
    );
    ensure!(
        (group.y - notes.y).abs() < 1.0,
        "the two readout columns start together"
    );

    Ok(())
}

/// **Removing a strip is asked about, from inside the menu that armed it.**
#[tracing::instrument(skip_all)]
pub async fn removing_a_strip_is_asked_about_from_its_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver.context_press_nth(PORT_TOOLS, 0).await?;
    driver
        .find_one_by("[data-test='strip-remove']")
        .await?
        .click()
        .await?;

    driver.wait_count("[data-test='confirm-cost']", 1).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver
        .find_one_by("[data-test='strip-remove-confirm']")
        .await?
        .click()
        .await?;

    driver.wait_count(INPUT_PORTS, 0).await?;
    Ok(())
}

/// **Escape over a strip's remove confirm closes the confirm, then the menu.**
#[tracing::instrument(skip_all)]
pub async fn escape_over_a_strips_remove_confirm_closes_it_first(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const COST: &str = "[data-test='confirm-cost']";
    const REMOVE: &str = "[data-test='strip-remove']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver.context_press_nth(PORT_TOOLS, 0).await?;
    driver.find_one_by(REMOVE).await?.click().await?;
    driver.wait_count(COST, 1).await?;

    driver.press_key(Key::Escape).await?;
    driver.wait_count(COST, 0).await?;
    driver.wait_count(REMOVE, 1).await?;

    driver.press_key(Key::Escape).await?;
    driver.wait_count(REMOVE, 0).await?;
    driver.wait_count(".livemix-context-catcher", 0).await?;

    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 2).await?;

    Ok(())
}

/// A paged group says which strips are on each page and is turned by pressing
/// one, beside the strips rather than in the heading above them. The buttons are
/// a way *between* pages rather than part of the arrangement, so they stay once
/// the mixer is locked again - unlike the size they page at, which is asked for
/// in the View menu, where every size stands at once with the one in force lit.
#[tracing::instrument(skip_all)]
pub async fn a_paged_group_names_its_pages_beside_the_strips(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;

    for expected in 1..=5 {
        driver
            .find_one_by("[data-test='add-input']")
            .await?
            .click()
            .await?;

        driver.wait_count(INPUT_PORTS, expected).await?;
    }

    driver.wait_count(PAGE, 0).await?;

    page_size(driver, "4").await?;

    driver.wait_texts(PAGE, ["1-4", "5"]).await?;

    driver.wait_count(INPUT_PORTS, 4).await?;
    driver.wait_count(PAGE_ACTIVE, 1).await?;

    driver.find_all(By::Css(PAGE)).await?[1].click().await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(ADD_INPUT, 0).await?;
    driver.wait_count(PAGE, 2).await?;

    driver.find_all(By::Css(PAGE)).await?[0].click().await?;
    driver.wait_count(INPUT_PORTS, 4).await?;

    let target = driver.find_all(By::Css(PAGE)).await?.remove(1);
    driver.set_class(&target, "livemix-target", true).await?;
    driver.snapshot("mix-pages-wide").await?;
    let workspace = driver.find_one_by(".livemix-workspace").await?;
    driver.set_style(&workspace, "width", "320px").await?;
    driver.snapshot("mix-pages-320").await?;
    driver.set_style(&workspace, "width", "").await?;
    driver.set_class(&target, "livemix-target", false).await?;

    open_view(driver).await?;
    driver
        .wait_count("[data-test='mix-page-size'] [data-test='select-option']", 6)
        .await?;
    driver
        .wait_count(
            "[data-test='mix-page-size'] [data-choice='4'][aria-pressed='true']",
            1,
        )
        .await?;
    driver.snapshot("mix-page-size-menu").await?;
    driver.close_menu().await?;
    Ok(())
}

/// Which page a run is turned to is part of what the view shows, so it is
/// stored with the rest of it: a session is one arrangement looked at from
/// however many screens are on it, and a page turned on one of them is not a
/// fact about that browser.
#[tracing::instrument(skip_all)]
pub async fn a_turned_page_is_remembered_across_a_reload(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;

    for expected in 1..=5 {
        driver
            .find_one_by("[data-test='add-input']")
            .await?
            .click()
            .await?;

        driver.wait_count(INPUT_PORTS, expected).await?;
    }

    page_size(driver, "4").await?;

    driver.wait_texts(PAGE, ["1-4", "5"]).await?;
    driver.find_all(By::Css(PAGE)).await?[1].click().await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver.wait_texts(PAGE, ["1-4", "5"]).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver.find_all(By::Css(PAGE)).await?[0].click().await?;
    driver.wait_count(INPUT_PORTS, 4).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(INPUT_PORTS, 4).await?;

    Ok(())
}

/// What a mixer's inputs section has been given over to is part of what that
/// view *shows*, so it is stored with the rest of it rather than held as
/// interaction state beside the lock: a mixer given over to a bus's sends is
/// being used that way for as long as that bus is being worked on, and a mixer
/// that came back showing its inputs is a mixer that forgot what it was set
/// to.
#[tracing::instrument(skip_all)]
pub async fn send_to_fader_is_remembered_across_a_reload(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .click()
        .await?;

    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(SENDS_TITLE, 0).await?;
    driver.strip_menu(BUS_MENU, 0, "receives").await?;
    driver.wait_count(SENDS_TITLE, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver.wait_count(SENDS_TITLE, 1).await?;

    driver
        .find_one_by("[data-test='mix-showing-clear']")
        .await?
        .click()
        .await?;
    driver.wait_count(SENDS_TITLE, 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver.wait_count(SENDS_TITLE, 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    Ok(())
}

/// A strip drawn in the sends section is still a strip: it stands beside the
/// bus strips in the group next to it, so it has to be the same height as them.
/// What makes that true is the chain rail, which every strip keeps and which
/// expands to take up whatever controls that strip does not have.
#[tracing::instrument(skip_all)]
pub async fn a_send_strip_is_the_same_height_as_the_strips_beside_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.strip_menu(BUS_MENU, 0, "receives").await?;

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;

    let send = driver
        .find_one_by(INPUT_STRIPS)
        .await?
        .prop("offsetHeight")
        .await?;

    let bus = driver
        .find_one_by_xpath(SENDS_BUS)
        .await?
        .prop("offsetHeight")
        .await?;

    ensure!(
        send == bus && !send.is_empty(),
        "a send strip is {send}px beside a bus strip of {bus}px"
    );

    Ok(())
}

/// A send strip has no chain of its own, and the chain rail is what fills the
/// height a strip is given, so its controls stopped partway down the window and
/// left the rest of the strip blank. It gets an empty rail in the chain's place
/// instead, which fills the same way. The height of the strip element cannot see
/// this - strips stretch to the run they stand in whatever is drawn inside them -
/// so this reads how far down the last row reaches.
#[tracing::instrument(skip_all)]
pub async fn a_send_strip_fills_the_height_it_is_given(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 1400).await?;
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .click()
        .await?;

    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.strip_menu(BUS_MENU, 0, "receives").await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;

    driver.snapshot("send-strip-filled").await?;

    let strip = driver.find_one_by(INPUT_STRIPS).await?.rect().await?;

    let last = format!("{INPUT_STRIPS} > .livemix-strip-row:last-of-type");
    driver.wait_count(&last, 1).await?;
    let last = driver.find_one_by(&last).await?.rect().await?;

    ensure!(strip.height > 0.0, "the send strip has no height at all");

    let filled = last.y + last.height - strip.y;

    ensure!(
        filled / strip.height > 0.9,
        "a send strip's rows come to {filled}px in a {strip}px strip, so what it \
         draws stops short of the height it was given",
        strip = strip.height
    );

    Ok(())
}

/// A channel made from the desk is stereo, which is what the channels a fresh
/// desk ships with are. It was made mono, so the one strip somebody added by
/// hand was the only mono thing on the desk and had to be set over by hand.
#[tracing::instrument(skip_all)]
pub async fn a_channel_added_to_the_desk_is_stereo(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .click()
        .await?;

    driver.wait_count(INPUT_PORTS, 1).await?;

    let meters = format!("{INPUT_PORTS} meters");
    driver.wait_count(&meters, 1).await?;
    driver
        .wait_count(&format!("{meters}.livemix-mono"), 0)
        .await?;

    Ok(())
}

/// A send strip is the input port's own strip, so it is still an input strip: it
/// can be hidden from the view and taken off the desk, just as it can in the
/// inputs column. Losing those made the same port removable in one mixer and not
/// in the other, which is a mixer lying about what it is showing.
#[tracing::instrument(skip_all)]
pub async fn a_send_strip_keeps_the_controls_an_input_strip_has(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;

    driver.context_press_nth(PORT_TOOLS, 0).await?;
    driver.wait_count(STRIP_SHOWN, 1).await?;
    driver.wait_count("[data-test='strip-remove']", 1).await?;
    driver.close_menu().await?;

    driver.strip_menu(BUS_MENU, 0, "receives").await?;

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;

    driver.context_press_nth(SEND_TOOLS, 0).await?;
    driver.wait_count(STRIP_SHOWN, 1).await?;
    driver.wait_count("[data-test='strip-remove']", 1).await?;

    Ok(())
}

/// No mixer is special: another is opened from the toolbar, which is the
/// only thing that can work once the workspace is empty, and two of them share
/// the centre as tabs.
#[tracing::instrument(skip_all)]
pub async fn the_toolbar_opens_another_mixer(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver
        .wait_count(".livemix-window-tabs .livemix-tab", 0)
        .await?;

    driver
        .wait_count("[data-window^='mix:'] .livemix-window-title-text", 1)
        .await?;

    driver.add_mixer().await?;

    driver
        .wait_count(".livemix-window-tabs .livemix-tab", 2)
        .await?;

    driver
        .wait_count("[data-window^='mix:'] .livemix-window-title-text", 0)
        .await?;
    driver
        .wait_count("[data-window^='mix:'] .livemix-window-title", 1)
        .await?;

    let background = driver
        .find_one_by(".livemix-window-tabs .livemix-tab:not(.livemix-active) .livemix-tab-text")
        .await?;
    let name = background.text().await?;
    background.click().await?;

    driver
        .wait_texts(
            ".livemix-window-tabs .livemix-tab.livemix-active .livemix-tab-text",
            [name.as_str()],
        )
        .await?;

    driver
        .find_one_by(".livemix-window-tabs .livemix-tab.livemix-active")
        .await?
        .click()
        .await?;

    Ok(())
}

/// Every window the toolbar can open is a **named row of one menu**, grouped
/// by what it is about, and a row says in words what its picture opens.
#[tracing::instrument(skip_all)]
pub async fn the_toolbar_opens_every_window_from_one_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver
        .wait_count("[data-test='toolbar-windows']", 1)
        .await?;
    driver.wait_count("menu", 0).await?;

    driver.press_nth("[data-test='toolbar-windows']", 0).await?;

    driver
        .wait_texts(
            "menu menu-label",
            ["Mixing", "Routing", "Controllers", "Diagnostics", "livemix"],
        )
        .await?;

    driver
        .wait_texts(
            "menu .sockel-menu-item",
            [
                "Mixer",
                "Surface",
                "Tracks",
                "Player",
                "Library",
                "Input levels",
                "Routing",
                "Rules",
                "All controls",
                "Controllers",
                "Mappings",
                "Traffic",
                "Keyboard",
                "DSP health",
                "Inspector",
                "Stored settings",
                "Log",
                "Settings",
                "Help",
            ],
        )
        .await?;

    driver
        .wait_count("menu .sockel-menu-item.livemix-active", 0)
        .await?;

    driver.press_nth("[data-test='toolbar-routing']", 0).await?;

    driver.wait_count("[data-window^='routing:']", 1).await?;
    driver.wait_count("menu", 0).await?;

    driver.press_nth("[data-test='toolbar-windows']", 0).await?;
    driver
        .wait_texts("menu .sockel-menu-item.livemix-active", ["Routing"])
        .await?;

    driver.press_nth("[data-test='toolbar-player']", 0).await?;

    driver.wait_count("[data-window='player']", 1).await?;
    driver.wait_count("menu", 0).await?;

    driver.press_nth("[data-test='toolbar-windows']", 0).await?;
    driver
        .wait_texts(
            "menu .sockel-menu-item.livemix-active",
            ["Player", "Routing"],
        )
        .await?;

    driver.press_nth("[data-test='toolbar-library']", 0).await?;

    driver.wait_count("[data-window='library']", 1).await?;
    driver.wait_count("menu", 0).await?;

    driver.press_nth("[data-test='toolbar-windows']", 0).await?;
    driver
        .wait_texts(
            "menu .sockel-menu-item.livemix-active",
            ["Player", "Library", "Routing"],
        )
        .await?;

    Ok(())
}

/// **The windows menu marks each open window's row with a dot, and only
/// those.** Bold text alone did not read as open.
#[tracing::instrument(skip_all)]
pub async fn the_windows_menu_marks_only_the_open_windows(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MARKED: &str = "menu .sockel-menu-item:has(.livemix-menu-open-mark)";
    const MARK: &str = "menu .livemix-menu-open-mark";

    driver.wait_page("page-mix").await?;

    driver.press_nth("[data-test='toolbar-windows']", 0).await?;
    driver
        .wait_count("menu [data-test='toolbar-logs']", 1)
        .await?;
    driver.wait_count(MARK, 0).await?;
    driver.close_menu().await?;

    for (open, marked) in [
        ("toolbar-logs", &["Log"][..]),
        ("toolbar-routing", &["Routing", "Log"][..]),
    ] {
        driver.open_window(open).await?;
        driver.wait_count("menu", 0).await?;

        driver.press_nth("[data-test='toolbar-windows']", 0).await?;
        driver.wait_count(MARK, marked.len()).await?;

        let rows = driver.find_all_texts(By::Css(MARKED)).await?;

        ensure!(
            rows.iter().map(|row| row.trim()).eq(marked.iter().copied()),
            "the marked rows are {rows:?}, where {marked:?} are open"
        );

        for mark in driver.find_all(By::Css(MARK)).await? {
            let rect = mark.rect().await?;

            ensure!(
                rect.width > 0.0 && rect.height > 0.0,
                "a mark is drawn {}x{}, which is not seen",
                rect.width,
                rect.height
            );
        }

        driver.close_menu().await?;
    }

    Ok(())
}

/// A fader's travel is the whole point of a mixer, so a strip takes the height
/// of the window it is in rather than the height of its own controls.
#[tracing::instrument(skip_all)]
pub async fn strips_fill_the_height_of_the_window_they_are_in(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 1400).await?;
    driver.wait_page("page-mix").await?;

    let inner = driver
        .find_one_by(".livemix-workspace")
        .await?
        .prop("clientHeight")
        .await?
        .parse::<f64>()?;

    let groups = driver
        .find_one_by(".livemix-groups")
        .await?
        .prop("offsetHeight")
        .await?
        .parse::<f64>()?;

    ensure!(inner > 0.0, "the workspace has no height at all");

    ensure!(
        groups / inner > 0.9,
        "the strips come to {groups}px in a {inner}px workspace, so they are \
             sized by their own controls rather than by the window"
    );

    Ok(())
}

/// Every mixer closes, the last one included. It was unconditionally present
/// for a while, so the close button took it out of the open set and the render
/// put it straight back: a button that did nothing.
#[tracing::instrument(skip_all)]
pub async fn the_last_mixer_can_be_closed(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count(".livemix-workspace", 1).await?;

    driver
        .find_one_by(".livemix-window .livemix-window-btn[title='Close']")
        .await?
        .click()
        .await?;

    driver.wait_count(".livemix-workspace", 0).await?;

    driver.add_mixer().await?;

    driver.wait_count(".livemix-workspace", 1).await?;
    Ok(())
}

/// A maximized window is drawn over the whole workspace, so nothing else in it
/// can be seen.
#[tracing::instrument(skip_all)]
pub async fn a_maximized_window_covers_the_workspace(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-settings").await?;

    driver.wait_count("[data-window='settings']", 1).await?;

    let row = driver.find_one_by(".livemix-workspace-row").await?;
    let width = row.prop("clientWidth").await?.parse::<f64>()?;
    let height = row.prop("clientHeight").await?.parse::<f64>()?;

    ensure!(width > 0.0 && height > 0.0, "the workspace has no size");

    driver.add_mixer().await?;

    driver
        .wait_count(".livemix-window-tabs .livemix-tab", 2)
        .await?;

    driver
        .press_nth("[data-window^='mix:'] [data-test='window-maximize']", 0)
        .await?;

    driver.wait_count(".livemix-window-maximized", 1).await?;

    let box_ = driver.find_one_by(".livemix-window-maximized").await?;
    let covered_w = box_.prop("offsetWidth").await?.parse::<f64>()?;
    let covered_h = box_.prop("offsetHeight").await?.parse::<f64>()?;

    ensure!(
        covered_w >= width && covered_h >= height,
        "a maximized window is {covered_w}x{covered_h} in a {width}x{height} \
             workspace, so what is behind it is still on screen"
    );

    let ground = box_.css("background-color").await?;

    ensure!(
        !ground.contains("rgba(0, 0, 0, 0)") && ground != "transparent",
        "a maximized window has no ground of its own ({ground}), so what is \
             behind its tab strip shows through it"
    );

    Ok(())
}

/// The tabs of a box, and the ghost of where a dragged one would land.
const TABS: &str = ".livemix-window-tabs .livemix-tab";
const TAB_GHOST: &str = ".livemix-window-tabs .livemix-tab-ghost";
const TAB_TEXT: &str =
    ".livemix-window-tabs .livemix-tab:not(.livemix-tab-ghost) .livemix-tab-text";
const FIRST_TAB: &str = ".livemix-window-tabs .livemix-tab:first-child";

/// **A tab being dragged along its own row gives its place to its own ghost.**
#[tracing::instrument(skip_all)]
pub async fn a_tab_dragged_along_its_row_is_replaced_by_its_ghost(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.add_mixer().await?;

    driver.wait_count(TABS, 2).await?;

    let names = driver.find_all_texts(TAB_TEXT).await?;
    ensure!(names.len() == 2, "expected two tabs: {names:?}");

    driver.wait_count(TAB_GHOST, 0).await?;

    let width = driver
        .find_one_by(FIRST_TAB)
        .await?
        .prop("offsetWidth")
        .await?
        .parse::<f64>()?;

    driver
        .find_one_by(FIRST_TAB)
        .await?
        .drag_by(width as i64 + 8, 0)
        .await?;

    driver.wait_count(TAB_GHOST, 1).await?;
    driver.wait_count(TABS, 2).await?;

    let showing = driver.find_all_texts(TAB_TEXT).await?;

    ensure!(
        showing.len() == 1 && showing[0] == names[1],
        "the tab being dragged is still in the row: {showing:?}"
    );

    driver.drop_held().await?;

    driver.wait_count(TAB_GHOST, 0).await?;
    driver
        .wait_texts(TAB_TEXT, [names[1].as_str(), names[0].as_str()])
        .await?;

    Ok(())
}

/// **A window's titlebar is the drop region, not the window — and what it offers
/// is the tab it would make.**
#[tracing::instrument(skip_all)]
pub async fn a_titlebar_is_the_drop_region_and_the_body_is_not(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const JOINING: &str = ".livemix-window-joining";
    const SETTINGS: &str = "[data-window='settings']";

    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-settings").await?;
    driver.wait_count(SETTINGS, 1).await?;

    let bar = driver
        .find_one_by(&format!("{SETTINGS} .livemix-window-title"))
        .await?
        .rect()
        .await?;

    let body = driver
        .find_one_by(&format!("{SETTINGS} .livemix-window-panel"))
        .await?
        .rect()
        .await?;

    let carried = driver
        .find_one_by("[data-window^='mix:'] .livemix-window-title")
        .await?;
    let from = carried.rect().await?.icenter();

    let into = (
        (body.x + body.width / 2.0) as i64,
        (body.y + body.height / 2.0) as i64,
    );

    carried.drag_by(into.0 - from.0, into.1 - from.1).await?;

    driver.wait_count(JOINING, 0).await?;
    driver.wait_count(TAB_GHOST, 0).await?;

    let onto = ((bar.x + bar.width / 2.0) as i64, bar.icenter().1);

    driver.move_held(onto.0 - into.0, onto.1 - into.1).await?;

    driver
        .wait_count(&format!("{SETTINGS} {TAB_GHOST}"), 1)
        .await?;

    driver
        .wait_count(&format!("{SETTINGS} .livemix-window-title{JOINING}"), 1)
        .await?;

    driver.snapshot("tab-drop-offer").await?;

    driver
        .wait_count(&format!(".livemix-window-panel{JOINING}"), 0)
        .await?;

    driver.drop_held().await?;
    driver.wait_count(JOINING, 0).await?;
    driver.wait_count(TAB_GHOST, 0).await?;
    driver.wait_count(TABS, 2).await?;

    Ok(())
}

/// **A window opened while one is maximized joins it as a tab.**
#[tracing::instrument(skip_all)]
pub async fn a_window_opened_over_a_maximized_one_joins_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver
        .wait_count(".livemix-window-tabs .livemix-tab", 0)
        .await?;
    driver
        .press_nth("[data-window^='mix:'] [data-test='window-maximize']", 0)
        .await?;
    driver.wait_count(".livemix-window-maximized", 1).await?;

    driver.open_window("toolbar-settings").await?;

    driver.wait_count("[data-window='settings']", 1).await?;

    driver
        .wait_count(
            ".livemix-window-maximized .livemix-window-tabs .livemix-tab",
            2,
        )
        .await?;

    driver.wait_count(".livemix-window-maximized", 1).await?;

    Ok(())
}

/// **A titlebar answers a drop over the whole of itself, tabs or no tabs.**
///
/// The row of tabs stretches to the window's buttons, so what is left of the
/// titlebar past the last tab is the empty end of that row.
#[tracing::instrument(skip_all)]
pub async fn a_titlebar_past_its_tabs_still_offers_a_tab(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const CENTER_BAR: &str = ".livemix-workspace-center .livemix-window-title";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-tracks").await?;
    driver
        .wait_count(&format!("{CENTER_BAR} {TABS}"), 2)
        .await?;

    driver.open_window("toolbar-settings").await?;
    driver.wait_count("[data-window='settings']", 1).await?;

    let row = driver
        .find_one_by(&format!("{CENTER_BAR} .livemix-window-tabs"))
        .await?
        .rect()
        .await?;

    let last = driver
        .find_all(By::Css(format!("{CENTER_BAR} {TABS}")))
        .await?
        .pop()
        .context("the centre has no tabs")?
        .rect()
        .await?;

    let tabs_end = last.x + last.width;
    let gap = row.x + row.width - tabs_end;

    ensure!(
        gap > 16.0,
        "the centre's tabs fill their row, so there is no empty titlebar past \
         them to aim at: tabs end at {tabs_end}, the row at {}",
        row.x + row.width
    );

    let bare = (
        (tabs_end + gap / 2.0) as i64,
        (row.y + row.height / 2.0) as i64,
    );

    let carried = driver
        .find_one_by("[data-window='settings'] .livemix-window-title-text")
        .await?;

    let from = carried.rect().await?.icenter();
    carried.drag_by(bare.0 - from.0, bare.1 - from.1).await?;

    driver
        .wait_count(&format!("{CENTER_BAR} {TAB_GHOST}"), 1)
        .await?;

    driver.wait_count(DROP_REGION, 0).await?;

    driver.snapshot("titlebar-past-tabs-offer").await?;

    driver.drop_held().await?;
    driver
        .wait_count(&format!("{CENTER_BAR} {TABS}"), 3)
        .await?;

    Ok(())
}

/// **The transport stands once, in the toolbar.** The tracks window keeps its
/// own bar for how the timeline is read, but playing, stopping and recording
/// are pressed where they are pressed from every other window, and the
/// playhead there is set in a reading weight rather than as prose.
#[tracing::instrument(skip_all)]
pub async fn the_transport_stands_only_in_the_toolbar(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const CLOCK: &str = "[data-test='transport-clock']";

    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-tracks").await?;
    driver
        .wait_count("[data-test='tracks-timeline-bar']", 1)
        .await?;

    for part in ["play", "stop", "record", "transport-clock"] {
        let everywhere = format!("[data-test='{part}']");
        let toolbar = format!(".livemix-toolbar-transport [data-test='{part}']");

        driver.wait_count(&toolbar, 1).await?;
        driver.wait_count(&everywhere, 1).await?;
    }

    let weight = driver.find_one_by(CLOCK).await?.css("font-weight").await?;

    ensure!(
        weight.parse::<u32>().is_ok_and(|weight| weight > 400),
        "the playhead is set in the body weight, so it reads as prose: {weight:?}"
    );

    Ok(())
}

/// **The space bar presses a focused button and does nothing else.** Adding a
/// controller from the keyboard is a space bar on the add button, and the same
/// press used to start playback as well. With nothing pressable focused, the
/// space bar still plays and stops.
#[tracing::instrument(skip_all)]
pub async fn the_space_bar_on_a_focused_button_leaves_the_transport_alone(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const ROW: &str = "[data-test='controller']";
    const ADD: &str = "[data-test='controller-add']";
    const PLAY: &str = ".livemix-toolbar-transport [data-test='play']";

    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-controllers").await?;

    let before = driver.find_all(By::Css(ROW)).await?.len();

    let add = driver.find_one_by(ADD).await?;
    add.focus().await?;
    add.send_keys(" ").await?;
    driver.wait_count(ROW, before + 1).await?;

    let played = driver
        .wait_until_within(
            std::time::Duration::from_secs(1),
            "the transport to stay stopped",
            async || driver.find_one_by(PLAY).await?.pressed().await,
        )
        .await;

    ensure!(
        played.is_err(),
        "pressing the add button with the space bar started playback"
    );

    driver.blur().await?;
    driver.press_key(Key::Space).await?;
    driver
        .wait_until("the space bar to play", async || {
            driver.find_one_by(PLAY).await?.pressed().await
        })
        .await?;

    driver.press_key(Key::Space).await?;
    driver
        .wait_until("the space bar to stop", async || {
            Ok(!driver.find_one_by(PLAY).await?.pressed().await?)
        })
        .await?;

    Ok(())
}

/// **A strip is what a hand reaches for while a mix is running, and nothing
/// else.**
#[tracing::instrument(skip_all)]
pub async fn a_strips_settings_are_behind_its_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    /// Everything that moved, by the `data-test` each carries wherever it is
    /// drawn. Two of them come per channel rather than per strip - the balance
    /// is a `rotary` beside the trim, and polarity is a switch for each leg -
    /// so a stereo input draws two of those and one of everything else. The
    /// arm joined them: three of these are put back on the strip one at a time
    /// from the strip's own settings, and all three start off it.
    const MOVED: [&str; 8] = [
        "config",
        "routes-in",
        "routes-out",
        "receives",
        "sends",
        "polarity",
        "rotary",
        "strip-arm",
    ];

    /// The tap point, which is drawn as the settings widget in a menu rather
    /// than as the bare glyph a strip's rail has room for.
    const METER_TAP: &str = "meter-tap";

    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(PORT_MENU, 1).await?;

    driver
        .wait_count(
            "strip[data-target-type='port'] \
             block-row:has([data-test='mute']):has([data-test='solo'])",
            1,
        )
        .await?;

    for test in MOVED.into_iter().chain([METER_TAP]) {
        driver
            .wait_count(&format!("strip [data-test='{test}']"), 0)
            .await?;
    }

    driver.context_press_nth(PORT_MENU, 0).await?;

    for test in MOVED.into_iter().chain([METER_TAP]) {
        let expected = usize::from(matches!(test, "rotary" | "polarity")) + 1;

        driver
            .wait_count(&format!("menu [data-test='{test}']"), expected)
            .await?;
    }

    every_block_is_a_button(driver).await?;

    driver.snapshot("strip-menu").await?;

    let switches = driver
        .find_all(By::Css("menu [data-test='polarity']"))
        .await?;

    let Some(first) = switches.first() else {
        bail!("the menu holds no polarity switch");
    };

    let first = first.rect().await?;

    let glyphs = driver
        .find_all(By::Css(
            "menu menu-group:not(.livemix-segmented) .sockel-menu-item .livemix-menu-glyph",
        ))
        .await?;

    let Some(glyph) = glyphs.first() else {
        bail!("the menu holds no list row to line the switches up with");
    };

    let glyph = glyph.rect().await?;

    ensure!(
        (first.x - glyph.x).abs() < 2.0,
        "the polarity switches do not start where the rows' glyphs do: \
         {} against {}",
        first.x,
        glyph.x
    );

    driver
        .wait_texts(
            "menu menu-label",
            ["Wiring", "Mixers", "Polarity", "Levels", "Meter tap"],
        )
        .await?;

    driver.wait_count("menu separator", 0).await?;

    Ok(())
}

/// A strip's mute, solo, and record controls share one compact segment.
#[tracing::instrument(skip_all)]
pub async fn strip_settings_transport_controls_share_one_size(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const DCA_MENU: &str = "strip[data-target-type='dca'] [data-test='strip-menu']";
    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const BUTTONS: [&str; 3] = [
        "[data-test='config-mute']",
        "[data-test='config-solo']",
        "[data-test='config-record']",
    ];

    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.strip_menu(PORT_MENU, 0, "config").await?;

    driver
        .wait_count(
            "[data-test='config-transport-switches'] > block[data-test='config-mute']",
            1,
        )
        .await?;
    driver
        .wait_count(
            "[data-test='config-transport-switches'] > block[data-test='config-solo']",
            1,
        )
        .await?;
    driver
        .wait_count(
            "[data-test='config-transport-buttons'] > button[data-test='config-record']",
            0,
        )
        .await?;
    driver
        .wait_count(
            "[data-test='config-transport-switches'] > block[data-test='config-record']",
            1,
        )
        .await?;

    driver.wait_texts(BUTTONS[0], ["M"]).await?;
    driver.wait_texts(BUTTONS[1], ["S"]).await?;
    driver
        .wait_count(&format!("{} > icon[name='record-circle']", BUTTONS[2]), 1)
        .await?;

    let size = driver.find_one_by(BUTTONS[0]).await?.rect().await?;
    for selector in BUTTONS {
        let button = driver.find_one_by(selector).await?;
        let box_ = button.rect().await?;
        ensure!(
            (box_.width - size.width).abs() <= 1.0 && (box_.height - size.height).abs() <= 1.0,
            "strip-settings control {selector} is {:.1}x{:.1}, not {:.1}x{:.1}",
            box_.width,
            box_.height,
            size.width,
            size.height
        );
        ensure!(
            !button.attr("title").await?.is_empty()
                && button.attr("title").await? == button.attr("aria-label").await?,
            "strip-settings control {selector} lost its tooltip or label"
        );

        driver.set_style(&button, "transition", "none").await?;
        let name = driver.find_one_by("[data-test='config-name']").await?;
        name.hover().await?;
        let unpressed = button.css("background-color").await?;
        button.hover().await?;
        ensure!(
            button.css("background-color").await? != unpressed,
            "unpressed hover feedback disappeared for {selector}"
        );
        let before = button.pressed().await?;
        button.click().await?;
        driver
            .wait_until("the transport press to change its state", async || {
                Ok(driver.find_one_by(selector).await?.pressed().await? != before)
            })
            .await?;
        name.hover().await?;
        let selected_background = button.css("background-color").await?;
        let selected_ink = button.css("color").await?;
        button.hover().await?;
        ensure!(
            button.css("background-color").await? == selected_background,
            "pressed hover lost its selected background for {selector}"
        );
        ensure!(
            button.css("color").await? == selected_ink,
            "pressed hover changed its contrasting ink for {selector}"
        );
        driver.press_key(Key::Tab).await?;
        button.focus().await?;
        ensure!(
            button.css("outline-style").await? != "none",
            "keyboard focus ring disappeared for {selector}"
        );
        ensure!(
            button.css("background-color").await? == selected_background,
            "pressed focus lost its selected background for {selector}"
        );
        if selector == BUTTONS[2] {
            ensure!(
                driver
                    .find_one_by(&format!("{selector} > icon"))
                    .await?
                    .css("background-color")
                    .await?
                    == selected_ink,
                "record icon does not follow the contrasting button ink"
            );
        }
    }

    let panel = driver.find_one_by("[data-window='config']").await?;
    driver.set_style(&panel, "width", "320px").await?;
    driver
        .wait_count("[data-window='config'] .livemix-form.livemix-narrow", 1)
        .await?;
    let buttons = driver
        .find_all(By::Css("[data-test='config-transport-switches'] > block"))
        .await?;
    ensure!(buttons.len() == 3);
    for (index, button) in buttons.iter().enumerate() {
        ensure!(
            button.attr("data-test").await?
                == ["config-mute", "config-solo", "config-record"][index]
        );
        if index > 0 {
            let previous = buttons[index - 1].rect().await?;
            let current = button.rect().await?;
            ensure!((current.x - previous.x - previous.width).abs() <= 3.0);
        }
    }
    driver.snapshot("strip-settings-transport-docked").await?;
    driver
        .press_nth("[data-window='config'] [data-test='window-float']", 0)
        .await?;
    driver
        .wait_count(".livemix-window-floating[data-window='config']", 1)
        .await?;
    let panel = driver.find_one_by("[data-window='config']").await?;
    driver.set_style(&panel, "left", "100px").await?;
    driver.set_style(&panel, "width", "704px").await?;
    driver
        .wait_count("[data-window='config'] .livemix-form.livemix-narrow", 0)
        .await?;

    let first = driver.find_one_by(BUTTONS[0]).await?.rect().await?;
    for selector in BUTTONS {
        let box_ = driver.find_one_by(selector).await?.rect().await?;
        ensure!(
            (box_.width - first.width).abs() <= 1.0 && (box_.height - first.height).abs() <= 1.0,
            "wide strip-settings control {selector} is {:.1}x{:.1}, not {:.1}x{:.1}",
            box_.width,
            box_.height,
            first.width,
            first.height
        );
    }

    driver.snapshot("strip-settings-transport-wide").await?;
    driver.close_window("[data-window='config']").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-dca']", 0).await?;
    driver
        .wait_count("strip[data-target-type='dca']", 1)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.strip_menu(DCA_MENU, 0, "config").await?;
    driver
        .wait_count("[data-test='config-transport-switches'] > block", 2)
        .await?;
    driver.wait_count("[data-test='config-record']", 0).await?;

    Ok(())
}

/// **A strip's audio and MIDI capabilities share one clear heading**, so each
/// row says what it carries without repeating the kind in a separate section.
#[tracing::instrument(skip_all)]
pub async fn a_strips_capabilities_have_one_clear_heading(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const CARRIES: &str = "[data-test='config-carries']";
    const AUDIO_LABEL: &str = "[data-test='setting-config-layout'] .livemix-form-label";
    const MIDI_LABEL: &str = "[data-test='setting-config-midi-enabled'] .livemix-form-label";
    const MIDI_SWITCH: &str = "[data-test='config-midi-enabled']";

    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.snapshot("strip-capabilities-open").await?;

    driver.wait_count(CARRIES, 1).await?;
    driver.wait_texts(CARRIES, ["Carries"]).await?;
    driver.wait_texts(AUDIO_LABEL, ["Audio"]).await?;
    driver.wait_texts(MIDI_LABEL, ["MIDI"]).await?;
    driver
        .wait_texts(&format!("{MIDI_SWITCH} span"), ["Off"])
        .await?;
    driver.find_one_by(MIDI_SWITCH).await?.click().await?;
    driver
        .wait_texts(&format!("{MIDI_SWITCH} span"), ["On"])
        .await?;
    driver.snapshot("strip-capabilities").await?;

    Ok(())
}

/// **Every block in the open menu is drawn as a button.**
async fn every_block_is_a_button(driver: &TestDriver) -> Result<()> {
    let rows = driver.find_all(By::Css("menu .sockel-menu-item")).await?;
    ensure!(!rows.is_empty(), "the menu is not open");

    let blocks = driver.find_all(By::Css("menu block")).await?;

    for block in blocks {
        let ground = block.css("background-color").await?;

        ensure!(
            !ground.is_empty() && !ground.contains("rgba(0, 0, 0, 0)"),
            "a block in the menu has no ground: {ground:?} on {:?}",
            block.attr("data-test").await?,
        );
    }

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn group_headings_use_room_without_stretching_strips(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NAME: &str = ".livemix-group-name";
    const DCA_MENU: &str = "strip[data-target-type='dca'] [data-test='strip-menu']";
    const CONNECT_HEADING: &str =
        "//*[@data-window][.//*[@data-test='mix-showing-chip']]//*[@class='livemix-group-title']";
    const CONNECT_STRIP: &str = "//*[@data-window][.//*[@data-test='mix-showing-chip']]//strip";
    driver.wait_page("page-mix").await?;
    driver.wait_count(BUS_STRIPS, 1).await?;
    driver.wait_texts(NAME, ["Buses"]).await?;
    let strip = driver.find_one_by(BUS_STRIPS).await?;
    let original_width = strip.rect().await?.width;

    for width in [1600, 900] {
        driver.set_window_size(width, 1000).await?;
        let name = driver.find_one_by(NAME).await?;
        ensure!(
            name.prop("scrollWidth").await?.parse::<f64>()?
                <= name.prop("clientWidth").await?.parse::<f64>()? + 1.0,
            "Buses must not be ellipsized when there is room beside its strip"
        );
        ensure!(
            (strip.rect().await?.width - original_width).abs() < 1.0,
            "a wider heading must not widen the fader strip"
        );
    }
    let icon_width = driver
        .find_one_by(".livemix-group-title > icon")
        .await?
        .rect()
        .await?
        .width;
    ensure!(icon_width > 0.0);

    driver.find_one_by(EDIT).await?.click().await?;
    for count in 2..=6 {
        driver.press_nth("[data-test='add-bus']", 0).await?;
        driver.wait_count(BUS_STRIPS, count).await?;
    }
    driver.find_one_by(EDIT).await?.click().await?;
    for strip in driver.find_all(By::Css(BUS_STRIPS)).await? {
        ensure!((strip.rect().await?.width - original_width).abs() < 1.0);
    }

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-dca']", 0).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.strip_menu(DCA_MENU, 0, "config").await?;
    let field = driver.find_one_by("[data-test='config-name']").await?;
    let long = "LongUnbrokenGroupName".repeat(8);
    field.clear().await?;
    field.send_keys(&format!("{long}\u{e007}")).await?;
    driver
        .wait_texts("strip[data-target-type='dca'] channel > span", [&long])
        .await?;
    driver
        .close_window(By::XPath(
            "//*[@data-window][.//*[@data-test='config-name']]",
        ))
        .await?;
    driver.strip_menu(DCA_MENU, 0, "receives").await?;
    driver.wait_count(SENDS_TITLE, 1).await?;
    driver.wait_count(By::XPath(CONNECT_STRIP), 1).await?;

    let heading = driver.find_one_by_xpath(CONNECT_HEADING).await?;
    let name = driver
        .find_one_by_xpath(&format!("{CONNECT_HEADING}/*[@class='livemix-group-name']"))
        .await?;
    ensure!(name.text().await?.contains(&long));
    let heading_box = heading.rect().await?;
    ensure!(
        heading_box.width <= 192.0 + 1.0,
        "a long token must not widen the single-strip group without bound"
    );
    ensure!(heading.prop("scrollWidth").await?.parse::<f64>()? <= heading_box.width + 1.0);
    ensure!(
        name.prop("scrollWidth").await?.parse::<f64>()?
            > name.prop("clientWidth").await?.parse::<f64>()?,
        "the long name exercises the ellipsis bound"
    );
    ensure!(name.css("text-overflow").await? == "ellipsis");
    let icon = driver
        .find_one_by_xpath(&format!("{CONNECT_HEADING}/icon"))
        .await?
        .rect()
        .await?;
    ensure!(
        (icon.width - icon_width).abs() < 1.0,
        "a long heading must not squeeze its icon"
    );
    let strip = driver
        .find_one_by_xpath(CONNECT_STRIP)
        .await?
        .rect()
        .await?;
    ensure!((strip.width - original_width).abs() < 1.0);
    Ok(())
}

/// **A name too long for the band drifts across it, whole and at its own
/// size.** The band is too narrow for most names to fit, and shrinking one until
/// it did made it unreadable long before it fitted; drifting shows every
/// letter at the size every other name is set at.
#[tracing::instrument(skip_all)]
pub async fn a_long_name_drifts_across_the_strip(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    /// The bus strip's name, and the field that renames it.
    const BUS_NAME: &str = "strip[data-target-type='bus'] channel > span";
    const CONFIG_NAME: &str = "[data-test='config-name']";

    /// Long enough to be past any reasonable fit, and a name somebody might
    /// really give a bus.
    const LONG: &str = "drums bus with everything on it";

    driver.wait_page("page-mix").await?;
    driver.wait_texts(BUS_NAME, ["main"]).await?;

    let short = driver.find_one_by(BUS_NAME).await?.css("font-size").await?;

    driver.strip_menu(BUS_MENU, 0, "config").await?;

    let field = driver.find_one_by(CONFIG_NAME).await?;
    field.clear().await?;
    field.send_keys(&format!("{LONG}\u{e007}")).await?;

    driver.wait_texts(BUS_NAME, [LONG]).await?;

    let name = driver.find_one_by(BUS_NAME).await?;
    let long = name.css("font-size").await?;

    ensure!(
        long == short,
        "a long name is set at {long} where a name that fits is set at {short}"
    );

    let animation = name.css("animation-name").await?;

    ensure!(
        animation == "name-drift",
        "a name too long for its band stands still ({animation:?}), so its end is cut off"
    );

    Ok(())
}

/// **A block is a control a hand can reach without a pointer.**
#[tracing::instrument(skip_all)]
pub async fn a_strips_controls_can_be_reached_by_keyboard(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const MENU: &str = "menu";
    const MUTE: &str = "strip[data-target-type='port'] block[data-test='mute']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    let mute = driver.find_one_by(MUTE).await?;

    ensure!(
        mute.attr("role").await? == "button" && mute.attr("tabindex").await? == "0",
        "a strip's mute is not a control anything but a pointer can find"
    );

    let before = mute.pressed().await?;

    mute.focus().await?;
    driver.press_key(Key::Return).await?;

    driver
        .wait_until("the mute to answer a key", async || {
            Ok(driver.find_one_by(MUTE).await?.pressed().await? != before)
        })
        .await?;

    driver.context_press_nth(PORT_MENU, 0).await?;
    driver.wait_count(MENU, 1).await?;

    driver.press_key(Key::Down).await?;
    let first = driver.focused_test().await?;

    driver.press_key(Key::Down).await?;
    let second = driver.focused_test().await?;

    ensure!(
        first.is_some() && first != second,
        "the arrows did not walk a strip's menu: {first:?} then {second:?}"
    );

    driver.press_key(Key::Escape).await?;
    driver.wait_count(MENU, 0).await?;

    Ok(())
}

/// **The arrows walk a menu by its rows, not by every button in one.**
#[tracing::instrument(skip_all)]
pub async fn the_arrows_walk_a_menu_by_rows_not_by_buttons(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MENU: &str = "menu";
    const OPEN: &str = "mixers-open";
    const SEND: &str = "mixers-send";
    const FORGET: &str = "mixers-forget";

    driver.wait_page("page-mix").await?;

    driver.open_windows_run("toolbar-mixers").await?;
    driver.wait_count(MENU, 1).await?;
    driver
        .wait_count(&format!("[data-test='{OPEN}']"), 1)
        .await?;

    let mut stops = Vec::new();

    for _ in 0..8 {
        driver.press_key(Key::Down).await?;
        stops.push(driver.focused_test().await?);
    }

    ensure!(
        stops.iter().any(|stop| stop.as_deref() == Some(OPEN)),
        "the arrows never reached a mixer's own row: {stops:?}"
    );

    ensure!(
        !stops
            .iter()
            .any(|stop| matches!(stop.as_deref(), Some(SEND) | Some(FORGET))),
        "the arrows stopped on a row's trailing controls rather than passing \
         the row: {stops:?}"
    );

    driver.press_key(Key::Escape).await?;
    driver.wait_count(MENU, 0).await?;

    Ok(())
}

/// A strip, its own menu, the rows it is built out of, and one part a layout can
/// put on it that the shipped arrangement leaves off.
const A_STRIP: &str = "strip[data-target-type='port']";
const STRIP_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const STRIP_ROWS: &str = "strip[data-target-type='port'] .livemix-strip-row";
const ON_STRIP_ARM: &str = "strip[data-target-type='port'] block[data-test='strip-arm']";
const ON_STRIP_POLARITY: &str = "strip[data-target-type='port'] block[data-test='polarity']";
const ON_STRIP_ROTARY: &str = "strip[data-target-type='port'] [data-test='rotary']";
const STRIP_WIDTH: &str = "[data-test='config-width']";

/// The two editors that say what stands where: the strip's own, and the one on
/// the page a template is made on. Two of them can be on screen at once, so
/// every selector below says which.
const STRIP_LAYOUT: &str = "[data-test='config-layout']";
const TEMPLATE_LAYOUT: &str = "[data-test='strip-template-layout']";

/// How many rows the arrangement livemix ships puts in a layout: the group
/// assignment, the tap points, the effects, the mute and solo, the fader, and
/// the analyzer. Written out rather than read from `StripLayout`, which is the
/// frontend's: a test asserts what the page draws.
const SHIPPED_ROWS: usize = 6;

/// And how many cells: one to a row.
const SHIPPED_CELLS: usize = SHIPPED_ROWS;

/// One row of an editor, one cell of one, and the two ghosts that grow it.
fn rows_of(editor: &str) -> String {
    format!("{editor} [data-test='layout-row']")
}

fn cells_of(editor: &str) -> String {
    format!("{editor} [data-test='layout-cell']")
}

fn add_row_of(editor: &str) -> String {
    format!("{editor} [data-test='layout-add-row']")
}

fn add_column_of(editor: &str) -> String {
    format!("{editor} [data-test='layout-add-column']")
}

/// Answering one cell of an editor, which every cell is a picker of.
async fn put_in_cell(driver: &TestDriver, editor: &str, cell: usize, widget: &str) -> Result<()> {
    driver.press_nth(&cells_of(editor), cell).await?;

    let answer = format!("[data-test='select-option'][data-choice='{widget}']");
    driver.press_nth(&answer, 0).await
}

/// **A strip is built out of the rows its layout says**, and a row is split into
/// columns by the ghost at its end. The arm is off the arrangement livemix
/// ships, so putting it on is a press in the editor and a part arriving on the
/// strip; the trim then joins its row rather than opening one of its own.
#[tracing::instrument(skip_all)]
pub async fn a_strip_is_built_out_of_the_rows_its_layout_says(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(ON_STRIP_ARM, 0).await?;

    // A strip draws only the rows it has something for, so how many that is is
    // read rather than counted: an input port has no group assignment to show
    // and no source tap to pick.
    let drawn = driver.find_all(By::Css(STRIP_ROWS)).await?.len();

    driver.strip_menu(STRIP_MENU, 0, "config").await?;

    driver
        .wait_count(&rows_of(STRIP_LAYOUT), SHIPPED_ROWS)
        .await?;
    driver
        .wait_count(&cells_of(STRIP_LAYOUT), SHIPPED_CELLS)
        .await?;

    driver.press_nth(&add_row_of(STRIP_LAYOUT), 0).await?;

    driver
        .wait_count(&cells_of(STRIP_LAYOUT), SHIPPED_CELLS + 1)
        .await?;

    put_in_cell(driver, STRIP_LAYOUT, SHIPPED_CELLS, "arm").await?;

    driver.wait_count(ON_STRIP_ARM, 1).await?;
    driver.wait_count(STRIP_ROWS, drawn + 1).await?;

    driver
        .press_nth(&add_column_of(STRIP_LAYOUT), SHIPPED_ROWS)
        .await?;

    driver
        .wait_count(&cells_of(STRIP_LAYOUT), SHIPPED_CELLS + 2)
        .await?;

    put_in_cell(driver, STRIP_LAYOUT, SHIPPED_CELLS + 1, "trim").await?;

    driver.wait_count(ON_STRIP_ROTARY, 1).await?;
    driver.wait_count(STRIP_ROWS, drawn + 1).await?;

    driver.snapshot("strip-layout-columns").await?;

    Ok(())
}

/// The rows of an editor, the handles they are pulled by, and the two states a
/// carry puts on them.
fn handles_of(editor: &str) -> String {
    format!("{editor} [data-test='layout-row-menu']")
}

fn carried_row_of(editor: &str) -> String {
    format!("{editor} [data-test='layout-row'].livemix-dragging")
}

fn landing_row_of(editor: &str) -> String {
    format!("{editor} [data-test='layout-row'].livemix-drop-target")
}

/// What stands in an editor, top to bottom. One cell to a row in the shipped
/// arrangement but the last, so this reads as the order of the rows
/// themselves.
async fn widgets_of(driver: &TestDriver, editor: &str) -> Result<Vec<String>> {
    let mut widgets = Vec::new();

    for cell in driver.find_all(By::Css(cells_of(editor))).await? {
        widgets.push(cell.attr("data-widget").await?);
    }

    Ok(widgets)
}

/// Which of a strip's drawn rows is the one holding the fader. The fader is the
/// one row the stylesheet is told about by name, so it is the row a strip can be
/// asked about without the layout naming itself in the markup.
async fn fader_row(driver: &TestDriver) -> Result<usize> {
    for (index, row) in driver
        .find_all(By::Css(STRIP_ROWS))
        .await?
        .iter()
        .enumerate()
    {
        if row.attr("data-grow").await? == "fader" {
            return Ok(index);
        }
    }

    bail!("the strip drew no fader row")
}

/// **A row of a layout is put in order by dragging its handle**, not only by the
/// two arrows behind that handle. What is carried and where it would land are
/// both drawn while the pointer is still down, and nothing moves until it is let
/// go: the same bargain the mixer makes when a strip is dragged. The fader is
/// carried to the top, so the strip itself is the proof it landed.
#[tracing::instrument(skip_all)]
pub async fn a_layout_row_is_dragged_into_place(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    ensure!(
        fader_row(driver).await? > 0,
        "the fader was already the top row, so carrying it there proves nothing"
    );

    driver.strip_menu(STRIP_MENU, 0, "config").await?;

    driver
        .wait_count(&rows_of(STRIP_LAYOUT), SHIPPED_ROWS)
        .await?;

    let shipped = widgets_of(driver, STRIP_LAYOUT).await?;

    let carried = shipped
        .iter()
        .position(|widget| widget == "fader")
        .context("the shipped arrangement put no fader on a row of its own")?;

    let handles = driver.find_all(By::Css(handles_of(STRIP_LAYOUT))).await?;
    let rows = driver.find_all(By::Css(rows_of(STRIP_LAYOUT))).await?;

    driver.drag_over(&handles[carried], &rows[0]).await?;

    driver.wait_count(&carried_row_of(STRIP_LAYOUT), 1).await?;
    driver.wait_count(&landing_row_of(STRIP_LAYOUT), 1).await?;

    ensure!(
        widgets_of(driver, STRIP_LAYOUT).await? == shipped,
        "the carry moved a row before it was let go"
    );

    // Carried back off, the offer goes with it: what is still being held says
    // so, and no row is left claiming it would take the drop.
    driver.drag_off(&rows[0]).await?;

    driver.wait_count(&landing_row_of(STRIP_LAYOUT), 0).await?;
    driver.wait_count(&carried_row_of(STRIP_LAYOUT), 1).await?;

    let rows = driver.find_all(By::Css(rows_of(STRIP_LAYOUT))).await?;
    let handles = driver.find_all(By::Css(handles_of(STRIP_LAYOUT))).await?;

    driver.drag_over(&handles[carried], &rows[0]).await?;
    driver.wait_count(&landing_row_of(STRIP_LAYOUT), 1).await?;

    driver
        .find_one_by(STRIP_LAYOUT)
        .await?
        .scroll_into_view()
        .await?;

    driver.snapshot("layout-row-carry").await?;

    let handles = driver.find_all(By::Css(handles_of(STRIP_LAYOUT))).await?;
    let rows = driver.find_all(By::Css(rows_of(STRIP_LAYOUT))).await?;

    driver.drag_onto(&handles[carried], &rows[0]).await?;

    // The row is taken out and put back at the top, which slides every row it
    // passed down one place rather than trading places with the one it landed
    // on.
    let moved = {
        let mut moved = shipped.clone();
        let fader = moved.remove(carried);
        moved.insert(0, fader);
        moved
    };

    driver
        .wait_until("the dragged row to land where it was dropped", async || {
            Ok(widgets_of(driver, STRIP_LAYOUT).await? == moved)
        })
        .await?;

    driver.wait_count(&carried_row_of(STRIP_LAYOUT), 0).await?;
    driver.wait_count(&landing_row_of(STRIP_LAYOUT), 0).await?;

    driver
        .wait_until("the strip to draw its fader at the top", async || {
            Ok(fader_row(driver).await? == 0)
        })
        .await?;

    driver
        .find_one_by(STRIP_LAYOUT)
        .await?
        .scroll_into_view()
        .await?;

    driver.snapshot("layout-row-dragged").await?;

    Ok(())
}

/// **A row dropped on itself is not a move**, and a carry let go of over nothing
/// puts the rows back. Both are the ways out of a drag somebody changed their
/// mind about.
#[tracing::instrument(skip_all)]
pub async fn a_layout_row_dropped_on_itself_stays_put(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(STRIP_MENU, 0, "config").await?;

    driver
        .wait_count(&rows_of(STRIP_LAYOUT), SHIPPED_ROWS)
        .await?;

    let shipped = widgets_of(driver, STRIP_LAYOUT).await?;

    let handles = driver.find_all(By::Css(handles_of(STRIP_LAYOUT))).await?;
    let rows = driver.find_all(By::Css(rows_of(STRIP_LAYOUT))).await?;

    driver.drag_over(&handles[1], &rows[1]).await?;

    driver.wait_count(&carried_row_of(STRIP_LAYOUT), 1).await?;

    ensure!(
        driver
            .find_all(By::Css(landing_row_of(STRIP_LAYOUT)))
            .await?
            .is_empty(),
        "a row offered itself as somewhere to land"
    );

    let handles = driver.find_all(By::Css(handles_of(STRIP_LAYOUT))).await?;
    let rows = driver.find_all(By::Css(rows_of(STRIP_LAYOUT))).await?;

    driver.drag_onto(&handles[1], &rows[1]).await?;

    driver
        .wait_until("the carry to be given up", async || {
            Ok(driver
                .find_all(By::Css(carried_row_of(STRIP_LAYOUT)))
                .await?
                .is_empty())
        })
        .await?;

    ensure!(
        widgets_of(driver, STRIP_LAYOUT).await? == shipped,
        "dropping a row on itself rearranged the layout"
    );

    Ok(())
}

/// **What a layout leaves off the strip is still in the strip's own menu.** The
/// arm, the polarity switches and the two knobs are not on the arrangement
/// livemix ships, and this is what makes leaving them off harmless: the menu
/// reaches all of them whatever the layout says. The polarity is the one whose
/// press has a state of its own to read back - a strip's arm is a proxy for the
/// lanes tapping it, and there are none here.
#[tracing::instrument(skip_all)]
pub async fn a_part_left_off_the_strip_is_still_in_its_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const IN_MENU_ARM: &str = "menu block[data-test='strip-arm']";
    const IN_MENU_POLARITY: &str = "menu block[data-test='polarity']";
    const IN_MENU_ROTARY: &str = "menu [data-test='rotary']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    for off in [ON_STRIP_ARM, ON_STRIP_POLARITY, ON_STRIP_ROTARY] {
        driver.wait_count(off, 0).await?;
    }

    driver.context_press_nth(STRIP_MENU, 0).await?;

    driver.wait_count(IN_MENU_ARM, 1).await?;

    let knobs = driver.find_all(By::Css(IN_MENU_ROTARY)).await?;

    ensure!(
        !knobs.is_empty(),
        "the strip's menu held no trim and no balance"
    );

    let switches = driver.find_all(By::Css(IN_MENU_POLARITY)).await?;

    ensure!(
        !switches.is_empty(),
        "the strip's menu held no polarity switch"
    );

    let before = switches[0].pressed().await?;

    driver.press_nth(IN_MENU_POLARITY, 0).await?;

    driver
        .wait_until("the polarity to invert from the menu", async || {
            let switches = driver.find_all(By::Css(IN_MENU_POLARITY)).await?;
            let Some(first) = switches.first() else {
                return Ok(false);
            };

            Ok(first.pressed().await? != before)
        })
        .await?;

    Ok(())
}

/// **A layout can be made once and borrowed by a strip**, which is what a
/// template is: the same editor on a page of the settings, and a strip pointed
/// at it draws its rows instead of its own.
#[tracing::instrument(skip_all)]
pub async fn a_strip_can_borrow_a_layout_made_once(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(ON_STRIP_ARM, 0).await?;

    driver.open_window("toolbar-settings").await?;
    driver.choose("settings-tab", "strip-templates").await?;

    driver
        .wait_count("[data-test='strip-templates-none']", 1)
        .await?;

    driver
        .press_nth("[data-test='strip-template-add']", 0)
        .await?;
    driver
        .wait_count("[data-test='strip-template-row']", 1)
        .await?;

    driver
        .wait_count(&cells_of(TEMPLATE_LAYOUT), SHIPPED_CELLS)
        .await?;

    driver.press_nth(&add_row_of(TEMPLATE_LAYOUT), 0).await?;

    driver
        .wait_count(&cells_of(TEMPLATE_LAYOUT), SHIPPED_CELLS + 1)
        .await?;

    put_in_cell(driver, TEMPLATE_LAYOUT, SHIPPED_CELLS, "arm").await?;

    driver.strip_menu(STRIP_MENU, 0, "config").await?;

    driver
        .wait_count(&rows_of(STRIP_LAYOUT), SHIPPED_ROWS)
        .await?;

    driver.open_choices("config-layout-source").await?;

    let borrowed = driver
        .find_all(By::Css(
            "menu [data-test='select-option']:not([data-choice='own'])",
        ))
        .await?;

    ensure!(
        borrowed.len() == 1,
        "the strip was offered {} layouts to borrow, not the one that was made",
        borrowed.len()
    );

    borrowed[0].click().await?;

    driver.wait_count(ON_STRIP_ARM, 1).await?;
    driver.wait_count(&rows_of(STRIP_LAYOUT), 0).await?;

    driver.snapshot("strip-layout-template").await?;

    Ok(())
}

/// **A layout is found, named, opened and thrown away on the page it is listed
/// on.** Making one and pointing a strip at it is not enough on its own: a
/// layout nobody can name is one nobody can pick out of the strip's own list of
/// them afterwards.
#[tracing::instrument(skip_all)]
pub async fn a_layout_is_named_and_removed_from_its_page(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NONE: &str = "[data-test='strip-templates-none']";
    const ROW: &str = "[data-test='strip-template-row']";
    const NAME: &str = "[data-test='strip-template-name']";
    const OPEN: &str = "[data-test='strip-template-open']";
    const REMOVE: &str = "[data-test='strip-template-remove']";
    const CONFIRM: &str = "[data-test='strip-template-remove-confirm']";

    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-settings").await?;
    driver.choose("settings-tab", "strip-templates").await?;

    driver.wait_count(NONE, 1).await?;

    driver
        .press_nth("[data-test='strip-template-add']", 0)
        .await?;
    driver.wait_count(ROW, 1).await?;
    driver.wait_count(NONE, 0).await?;

    // A layout nobody has named yet is offered the word for one rather than
    // standing nameless, so the placeholder is what carries it until it is
    // typed over.
    let field = driver.find_one_by(NAME).await?;

    ensure!(
        field.value().await?.is_empty() && !field.attr("placeholder").await?.is_empty(),
        "a fresh layout came up already named"
    );

    field.send_keys("Narrow\u{e007}").await?;

    driver
        .wait_until("the layout to take the name it was given", async || {
            Ok(driver.find_one_by(NAME).await?.value().await? == "Narrow")
        })
        .await?;

    // Adding one opens it, so the toggle is read closed first and open second.
    driver.wait_count(TEMPLATE_LAYOUT, 1).await?;
    driver.press_nth(OPEN, 0).await?;
    driver.wait_count(TEMPLATE_LAYOUT, 0).await?;
    driver.press_nth(OPEN, 0).await?;
    driver.wait_count(TEMPLATE_LAYOUT, 1).await?;

    driver
        .find_one_by(TEMPLATE_LAYOUT)
        .await?
        .scroll_into_view()
        .await?;

    driver.snapshot("strip-template-listed").await?;

    driver.press_nth(REMOVE, 0).await?;
    driver.wait_count(CONFIRM, 1).await?;

    // What it costs is named before it is done: every strip borrowing this
    // layout goes back to its own rows.
    let cost = driver.find_one_by("[data-test='confirm-cost']").await?;

    ensure!(
        cost.text().await?.contains("Narrow"),
        "the confirmation did not say which layout was going"
    );

    driver.press_nth(CONFIRM, 0).await?;

    driver.wait_count(ROW, 0).await?;
    driver.wait_count(NONE, 1).await?;
    driver.wait_count(TEMPLATE_LAYOUT, 0).await?;

    Ok(())
}

/// **A strip is as many units wide as it is told**, and the width is set from
/// its own settings as well as pulled at its edge.
#[tracing::instrument(skip_all)]
pub async fn a_strip_is_as_wide_as_its_units_say(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    let narrow = driver.find_one_by(A_STRIP).await?.rect().await?.width;

    driver.strip_menu(STRIP_MENU, 0, "config").await?;

    let field = driver.find_one_by(STRIP_WIDTH).await?;
    field.clear().await?;
    field.send_keys("4\u{e007}").await?;

    driver
        .wait_until("the strip to stand wider", async || {
            Ok(driver.find_one_by(A_STRIP).await?.rect().await?.width > narrow + 1.0)
        })
        .await?;

    let wide = driver.find_one_by(A_STRIP).await?.rect().await?.width;

    ensure!(
        (wide - narrow * 2.0).abs() < 2.0,
        "two units drew {narrow}px and four drew {wide}px, which is not twice it"
    );

    driver.snapshot("strip-wide").await?;

    Ok(())
}

/// **A strip is pulled wider by its edge while the mixer is being edited**, and
/// the grip is not there when it is not.
#[tracing::instrument(skip_all)]
pub async fn a_strip_is_resized_by_its_edge_while_editing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const GRIP: &str = "strip[data-target-type='port'] [data-test='strip-resize']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver.wait_count(GRIP, 1).await?;

    let before = driver.find_one_by(A_STRIP).await?.rect().await?.width;

    driver.find_one_by(GRIP).await?.drag_by(64, 0).await?;

    driver
        .wait_until("the strip to follow the pull", async || {
            Ok(driver.find_one_by(A_STRIP).await?.rect().await?.width > before + 1.0)
        })
        .await?;

    driver.drop_held().await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count("[data-test='add-input']", 0).await?;
    driver.wait_count(GRIP, 0).await?;

    Ok(())
}

/// The workspace, and the pieces of it a drop is aimed at.
const WORKSPACE: &str = ".livemix-workspace-row";
const WORKSPACE_CENTER: &str = ".livemix-workspace-center";
const LEFT_DOCK: &str = ".livemix-window-dock-left";
const RIGHT_DOCK: &str = ".livemix-window-dock-right";

/// Where a drop would land, standing in the column as the box it would become.
const DROP_REGION: &str = ".livemix-window-dock-drop-region";

/// **A drop is previewed by the room it takes, not by an outline around a dock.**
#[tracing::instrument(skip_all)]
pub async fn a_drop_region_stands_where_the_window_would_land(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver.wait_count(DROP_REGION, 0).await?;

    let row = driver.find_one_by(WORKSPACE).await?.rect().await?;
    let before = driver.find_one_by(WORKSPACE_CENTER).await?.rect().await?;

    let carried = driver
        .find_one_by("[data-window^='mix:'] .livemix-window-title")
        .await?;

    let from = carried.rect().await?.icenter();

    let middle = (
        (row.x + row.width / 2.0) as i64,
        (row.y + row.height / 2.0) as i64,
    );

    carried
        .drag_by(middle.0 - from.0, middle.1 - from.1)
        .await?;

    driver.wait_count(DROP_REGION, 0).await?;

    let edge = ((row.x + 12.0) as i64, middle.1);

    driver
        .move_held(edge.0 - middle.0, edge.1 - middle.1)
        .await?;

    driver
        .wait_count(&format!("{LEFT_DOCK} {DROP_REGION}"), 1)
        .await?;

    driver
        .wait_until("the centre to give the new dock its room", async || {
            let now = driver.find_one_by(WORKSPACE_CENTER).await?.rect().await?;
            Ok(now.width < before.width - 1.0)
        })
        .await?;

    driver.snapshot("window-drop-region-empty-dock").await?;

    let region = driver
        .find_one_by(&format!("{LEFT_DOCK} {DROP_REGION}"))
        .await?
        .rect()
        .await?;

    let inside = (
        (region.x + region.width - 8.0) as i64,
        (region.y + region.height / 2.0) as i64,
    );

    driver
        .move_held(inside.0 - edge.0, inside.1 - edge.1)
        .await?;
    driver
        .wait_count(&format!("{LEFT_DOCK} {DROP_REGION}"), 1)
        .await?;

    driver.drop_held().await?;
    driver.wait_count(DROP_REGION, 0).await?;
    driver
        .wait_count(&format!("{LEFT_DOCK} > .livemix-window"), 1)
        .await?;

    Ok(())
}

/// **A drop that puts a window back where it already is does nothing.**
#[tracing::instrument(skip_all)]
pub async fn a_drop_where_the_window_already_is_offers_nothing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    let row = driver.find_one_by(WORKSPACE).await?.rect().await?;

    let carried = driver
        .find_one_by("[data-window^='mix:'] .livemix-window-title")
        .await?;

    let from = carried.rect().await?.icenter();

    let under = (
        (row.x + row.width / 2.0) as i64,
        (row.y + row.height - 8.0) as i64,
    );

    carried.drag_by(under.0 - from.0, under.1 - from.1).await?;

    driver.wait_count(DROP_REGION, 0).await?;
    driver.wait_count(".livemix-window-joining", 0).await?;

    let over = (under.0, (row.y + 8.0) as i64);
    driver.move_held(over.0 - under.0, over.1 - under.1).await?;

    driver.wait_count(DROP_REGION, 0).await?;

    driver.drop_held().await?;
    driver.wait_count(".livemix-window-floating", 0).await?;
    driver
        .wait_count(".livemix-window-dock-center > .livemix-window", 1)
        .await?;

    Ok(())
}

/// **A dock already holding a window is divided by a drop below it.**
#[tracing::instrument(skip_all)]
pub async fn a_drop_below_a_docked_window_divides_the_dock(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-settings").await?;
    driver
        .wait_count(&format!("{RIGHT_DOCK} > .livemix-window"), 1)
        .await?;

    let panel = driver
        .find_one_by(&format!("{RIGHT_DOCK} > .livemix-window"))
        .await?
        .rect()
        .await?;

    let carried = driver
        .find_one_by("[data-window^='mix:'] .livemix-window-title")
        .await?;

    let from = carried.rect().await?.icenter();

    let under = (
        (panel.x + panel.width / 2.0) as i64,
        (panel.y + panel.height * 0.8) as i64,
    );

    carried.drag_by(under.0 - from.0, under.1 - from.1).await?;

    driver
        .wait_count(&format!("{RIGHT_DOCK} > {DROP_REGION}:last-child"), 1)
        .await?;
    driver.wait_count(".livemix-window-joining", 0).await?;

    driver
        .wait_until("the docked box to give the region its share", async || {
            let now = driver
                .find_one_by(&format!("{RIGHT_DOCK} > .livemix-window"))
                .await?
                .rect()
                .await?;

            Ok(now.height < panel.height * 0.75)
        })
        .await?;

    driver.snapshot("window-drop-region-divided-dock").await?;

    driver.drop_held().await?;
    driver.wait_count(DROP_REGION, 0).await?;
    driver
        .wait_count(&format!("{RIGHT_DOCK} > .livemix-window"), 2)
        .await?;
    driver.wait_count(TABS, 0).await?;

    Ok(())
}

/// **The middle button closes a window from its titlebar, tabs or no tabs.**
#[tracing::instrument(skip_all)]
pub async fn the_middle_button_closes_a_window_from_its_titlebar(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SETTINGS: &str = "[data-window='settings']";

    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-settings").await?;
    driver.wait_count(SETTINGS, 1).await?;
    driver.wait_count(TABS, 0).await?;

    let bar = driver
        .find_one_by(&format!("{SETTINGS} .livemix-window-title"))
        .await?;

    driver.middle_click(&bar).await?;
    driver.wait_count(SETTINGS, 0).await?;

    driver.open_window("toolbar-settings").await?;
    driver.wait_count(SETTINGS, 1).await?;

    let maximize = driver
        .find_one_by(&format!("{SETTINGS} [data-test='window-maximize']"))
        .await?;

    driver.middle_click(&maximize).await?;
    driver.wait_count(SETTINGS, 1).await?;

    Ok(())
}

/// **A titlebar maximizes on a second click, and a drag restores it.**
#[tracing::instrument(skip_all)]
pub async fn a_titlebar_maximizes_on_a_second_click_and_a_drag_restores_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MAXIMIZED: &str = ".livemix-window-maximized";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    let bar = "[data-window^='mix:'] .livemix-window-title";

    driver.wait_count(MAXIMIZED, 0).await?;
    driver.find_one_by(bar).await?.double_click().await?;
    driver.wait_count(MAXIMIZED, 1).await?;

    let cut = driver
        .find_one_by(&format!("{MAXIMIZED} > .livemix-window-panel"))
        .await?
        .css("border-top-left-radius")
        .await?;

    ensure!(
        cut == "0px",
        "a maximized window is cut to a corner it does not have: {cut:?}"
    );

    driver.snapshot("window-maximized").await?;

    driver.find_one_by(bar).await?.double_click().await?;
    driver.wait_count(MAXIMIZED, 0).await?;

    driver.find_one_by(bar).await?.double_click().await?;
    driver.wait_count(MAXIMIZED, 1).await?;

    let row = driver.find_one_by(WORKSPACE).await?.rect().await?;
    let carried = driver.find_one_by(bar).await?;
    let from = carried.rect().await?.icenter();

    let edge = ((row.x + 12.0) as i64, (row.y + row.height / 2.0) as i64);
    carried.drag_by(edge.0 - from.0, edge.1 - from.1).await?;

    driver
        .wait_count(&format!("{LEFT_DOCK} {DROP_REGION}"), 1)
        .await?;

    driver.drop_held().await?;

    driver.wait_count(MAXIMIZED, 0).await?;
    driver
        .wait_count(&format!("{LEFT_DOCK} > .livemix-window"), 1)
        .await?;

    Ok(())
}

/// **A divider evens up on a second press.**
#[tracing::instrument(skip_all)]
pub async fn a_divider_evens_up_on_a_second_press(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SEAM: &str = ".livemix-window-dock-seam-right";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-settings").await?;
    driver
        .wait_count(&format!("{RIGHT_DOCK} > .livemix-window"), 1)
        .await?;

    let width =
        async || -> Result<f64> { Ok(driver.find_one_by(RIGHT_DOCK).await?.rect().await?.width) };

    let before = width().await?;

    let seam = driver.find_one_by(SEAM).await?;
    seam.drag_by(-260, 0).await?;
    driver.drop_held().await?;

    driver
        .wait_until("the dock to take the room it was dragged", async || {
            Ok(width().await? > before + 100.0)
        })
        .await?;

    driver.find_one_by(SEAM).await?.double_click().await?;

    driver
        .wait_until("the dock to be evened up again", async || {
            Ok((width().await? - before).abs() < 2.0)
        })
        .await?;

    Ok(())
}

/// **A side dock keeps its floor at layout and on the seam.** A fresh dock is
/// shipped at a 20% share, which at a 1280px viewport is 256px - under
/// `MIN_DOCK_WIDTH`, and the drag path's own floor was capped at that same
/// default share, so nothing anywhere held the 320px. The render now writes
/// the floor into the dock's style and the drag clamps to it too.
#[tracing::instrument(skip_all)]
pub async fn a_side_dock_keeps_its_floor_at_layout_and_on_the_seam(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SEAM: &str = ".livemix-window-dock-seam-right";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-settings").await?;
    driver
        .wait_count(&format!("{RIGHT_DOCK} > .livemix-window"), 1)
        .await?;

    let width =
        async || -> Result<f64> { Ok(driver.find_one_by(RIGHT_DOCK).await?.rect().await?.width) };

    // The shipped 20% share is 256px here; the floor carries it to 320.
    ensure!(
        width().await? >= 319.0,
        "the dock sat below MIN_DOCK_WIDTH before anybody touched it"
    );

    // Out well past the floor, to prove the seam moves at all...
    driver.find_one_by(SEAM).await?.drag_by(-500, 0).await?;
    driver.drop_held().await?;

    let grown = width().await?;
    ensure!(grown >= 700.0, "the seam did not widen the dock");

    // ...and then hard back in, where the floor is what answers.
    driver.find_one_by(SEAM).await?.drag_by(700, 0).await?;
    driver.drop_held().await?;

    driver
        .wait_until("the dock to settle on its floor", async || {
            Ok(width().await? <= 330.0)
        })
        .await?;
    ensure!(
        width().await? >= 319.0,
        "the seam dragged the dock below MIN_DOCK_WIDTH"
    );

    Ok(())
}

/// **A tab closes from the tab.**
#[tracing::instrument(skip_all)]
pub async fn a_tab_closes_from_the_tab(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    const CLOSE: &str = ".livemix-window-tabs [data-test='tab-close']";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver.add_mixer().await?;
    driver.wait_count(TABS, 2).await?;

    let names = driver.find_all_texts(TAB_TEXT).await?;

    driver.wait_count(CLOSE, 2).await?;

    const BACKGROUND: &str = ".livemix-window-tabs .livemix-tab:not(.livemix-active)";

    driver.find_one_by(BACKGROUND).await?.hover().await?;
    driver
        .press_nth(&format!("{BACKGROUND} [data-test='tab-close']"), 0)
        .await?;

    driver.wait_count(TABS, 0).await?;
    driver
        .wait_texts(
            "[data-window^='mix:'] .livemix-window-title-text",
            [names[1].as_str()],
        )
        .await?;

    Ok(())
}

/// **The titlebar's close takes the whole window, every tab in it**, where a
/// tab's own close takes that tab alone.
#[tracing::instrument(skip_all)]
pub async fn a_windows_close_takes_every_tab_with_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MIXERS: &str = "[data-window^='mix:']";
    const WINDOW_CLOSE: &str = "[data-window^='mix:'] [data-test='window-close']";
    const TAB_CLOSE: &str =
        ".livemix-window-tabs .livemix-tab:not(.livemix-active) [data-test='tab-close']";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver.add_mixer().await?;
    driver.add_mixer().await?;
    driver.wait_count(TABS, 3).await?;

    driver
        .find_first(".livemix-window-tabs .livemix-tab:not(.livemix-active)")
        .await?
        .hover()
        .await?;
    driver.press_nth(TAB_CLOSE, 0).await?;
    driver.wait_count(TABS, 2).await?;
    driver.wait_count(MIXERS, 1).await?;

    driver.press_nth(WINDOW_CLOSE, 0).await?;
    driver.wait_count(MIXERS, 0).await?;
    driver.wait_count(TABS, 0).await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A right-click on a titlebar or a tab opens the window's own menu.**
#[tracing::instrument(skip_all)]
pub async fn a_right_click_opens_the_windows_own_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MENU: &str = "menu";
    const MAXIMIZE: &str = "[data-test='window-menu-maximize']";
    const OTHERS: &str = "[data-test='window-menu-close-others']";

    /// The titlebar's own maximize press, and what says it is on: `aria-pressed`
    /// rather than a class, because the press carries the state itself.
    const BUTTON: &str = "[data-test='window-maximize']";
    const BUTTON_ON: &str = "[data-test='window-maximize'][aria-pressed='true']";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    let bar = "[data-window^='mix:'] .livemix-window-title";

    driver.find_one_by(bar).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.snapshot("window-menu").await?;

    driver.wait_count(OTHERS, 0).await?;

    driver.press_nth(MAXIMIZE, 0).await?;
    driver.wait_count(".livemix-window-maximized", 1).await?;

    driver.wait_count(MENU, 0).await?;
    driver.wait_count(BUTTON_ON, 1).await?;

    driver.press_nth(BUTTON, 0).await?;
    driver.wait_count(".livemix-window-maximized", 0).await?;
    driver.wait_count(BUTTON_ON, 0).await?;

    driver.add_mixer().await?;
    driver.wait_count(TABS, 2).await?;

    let names = driver.find_all_texts(TAB_TEXT).await?;

    driver
        .find_one_by(".livemix-window-tabs .livemix-tab:not(.livemix-active)")
        .await?
        .context_click()
        .await?;

    driver.wait_count(MENU, 1).await?;
    driver.press_nth(OTHERS, 0).await?;

    driver.wait_count(TABS, 0).await?;
    driver.wait_count(MENU, 0).await?;
    driver
        .wait_texts(
            "[data-window^='mix:'] .livemix-window-title-text",
            [names[0].as_str()],
        )
        .await?;

    Ok(())
}

/// **A desk too wide for its dock keeps its inset at the far end too.**
#[tracing::instrument(skip_all)]
pub async fn a_scrolled_mixer_keeps_its_inset(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP: &str = "[data-window^='mix:'] strip";
    const PANEL: &str = "[data-window^='mix:'] .livemix-window-panel";

    driver.set_window_size(560, 700).await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(STRIP, 6).await?;

    driver.find_one_by(EDIT).await?.click().await?;

    for _ in 0..4 {
        driver.press_nth("[data-test='add-input']", 0).await?;
    }

    driver.wait_count(STRIP, 10).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    let panel = driver.find_one_by(PANEL).await?.rect().await?;

    let strips = driver.find_all(By::Css(STRIP)).await?;

    let last = strips
        .last()
        .context("the desk has no strips to scroll to")?;

    driver.scroll_to_far_end(last).await?;

    let end = last.rect().await?;
    let inset = (panel.x + panel.width) - (end.x + end.width);

    ensure!(
        inset >= 4.0,
        "the far end of a scrolled mixer is against the panel: {inset}px"
    );

    driver.snapshot("mixer-scrolled").await?;

    Ok(())
}

/// **A titlebar carries the box and everything taking turns in it; a tab carries
/// one window out of it.**
#[tracing::instrument(skip_all)]
pub async fn a_box_dragged_by_its_titlebar_carries_every_tab_in_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    driver.add_mixer().await?;
    driver.wait_count(TABS, 2).await?;
    driver.wait_count(".livemix-window", 1).await?;

    let title = driver
        .find_one_by("[data-window^='mix:'] .livemix-window-title")
        .await?;

    let from = title.rect().await?.icenter();
    title.drag_by(120 - from.0, 500 - from.1).await?;
    driver.drop_held().await?;

    driver.wait_count(".livemix-window", 1).await?;
    driver.wait_count(".livemix-window-floating", 1).await?;
    driver.wait_count(TABS, 2).await?;

    let tab = driver
        .find_one_by(".livemix-window-tabs .livemix-tab:not(.livemix-active)")
        .await?;
    let from = tab.rect().await?.icenter();
    tab.drag_by(900 - from.0, 700 - from.1).await?;
    driver.drop_held().await?;

    driver.wait_count(".livemix-window", 2).await?;
    driver.wait_count(TABS, 0).await?;

    Ok(())
}

/// **A mixer outlives the window it is drawn in.**
#[tracing::instrument(skip_all)]
pub async fn a_closed_mixer_is_kept_and_reopened_from_the_windows_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const RUN: &str = "toolbar-mixers";
    const OPEN: &str = "[data-test='mixers-open']";
    const FORGET: &str = "[data-test='mixers-forget']";
    const FORGET_CONFIRM: &str = "[data-test='mixers-forget-confirm']";
    const MIX_WINDOW: &str = "[data-window^='mix:']";

    driver.wait_page("page-mix").await?;
    driver.wait_count(MIX_WINDOW, 1).await?;

    driver.open_windows_run(RUN).await?;
    driver.wait_count(OPEN, 1).await?;

    driver.press_nth(WINDOWS_BACK, 0).await?;
    driver.wait_count("[data-test='toolbar-tracks']", 1).await?;
    driver.close_menu().await?;

    driver.close_window(MIX_WINDOW).await?;
    driver.wait_count(MIX_WINDOW, 0).await?;

    driver.open_windows_run(RUN).await?;
    driver.wait_count(OPEN, 1).await?;

    driver.snapshot("mixers-menu").await?;

    driver.press_nth(OPEN, 0).await?;
    driver.wait_count(MIX_WINDOW, 1).await?;

    driver.open_windows_run(RUN).await?;
    driver.press_nth(FORGET, 0).await?;
    driver.press_nth(FORGET_CONFIRM, 0).await?;

    driver.wait_count(MIX_WINDOW, 0).await?;

    driver.wait_count(OPEN, 0).await?;

    Ok(())
}

/// **A menu carrying a sentence is not as wide as the sentence.**
#[tracing::instrument(skip_all)]
pub async fn a_menu_carrying_a_sentence_is_not_as_wide_as_the_sentence(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const RUN: &str = "toolbar-mixers";
    const FORGET: &str = "[data-test='mixers-forget']";

    /// The menu holding the cost line, which is the confirmation's own and not
    /// the run it was armed from: the two are siblings, since a question opened
    /// over the row it is about cannot be laid out by it.
    const COST_MENU: &str = "//menu[.//*[@data-test='confirm-cost']]";

    /// 28rem at a 16px root, and a couple of pixels for the ring around it.
    const CAP: f64 = 28.0 * 16.0 + 4.0;

    driver.wait_page("page-mix").await?;

    driver.open_windows_run(RUN).await?;
    driver.press_nth(FORGET, 0).await?;
    driver.wait_count("[data-test='confirm-cost']", 1).await?;

    let menu = driver.find_one_by_xpath(COST_MENU).await?;
    let rect = menu.rect().await?;

    ensure!(
        rect.width <= CAP,
        "the confirmation menu is {} wide, past the {CAP} it is capped at",
        rect.width
    );

    Ok(())
}

/// **What tells two mixers apart in a menu that lists both.**
#[tracing::instrument(skip_all)]
pub async fn a_mixer_is_named_and_coloured_and_the_menu_says_so(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const RUN: &str = "toolbar-mixers";
    const OPEN: &str = "[data-test='mixers-open']";
    const SWATCH: &str = "[data-test='mixers-open'] [data-test='swatch']";
    const NAME: &str = "[data-test='mix-name']";

    driver.wait_page("page-mix").await?;

    driver.add_mixer().await?;
    driver.open_windows_run(RUN).await?;
    driver.wait_texts(OPEN, ["Mixer", "Mixer"]).await?;

    let swatches = driver.find_all(By::Css(SWATCH)).await?;

    ensure!(swatches.len() == 2, "a row is missing its colour");

    let first = swatches[0].css("background-color").await?;
    let second = swatches[1].css("background-color").await?;

    ensure!(
        first != second,
        "both unnamed mixers are drawn in {first}, so the menu offers the same \
         row twice"
    );

    driver.close_menu().await?;

    driver.press_nth(SETTINGS_COG, 0).await?;
    driver.wait_count(SETTINGS_WINDOW, 1).await?;

    let field = driver.find_one_by(NAME).await?;
    field.clear().await?;
    field.send_keys("Broadcast\u{e007}").await?;

    driver.open_windows_run(RUN).await?;
    driver.wait_texts(OPEN, ["Mixer", "Broadcast"]).await?;

    Ok(())
}

/// **The mixer's settings are behind its cog, not in its filter bar.** Unlocked,
/// the bar is up and still carries no name field: what it carries filters the
/// desk, and the cog - in the mixer window, and on each row of the mixers run -
/// opens the window that holds the rest.
#[tracing::instrument(skip_all)]
pub async fn a_mixers_settings_are_behind_its_cog(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const ROW_COG: &str = "[data-test='mixers-configure']";
    const NAME: &str = "[data-test='mix-name']";

    driver.wait_page("page-mix").await?;
    driver.wait_count(SETTINGS_WINDOW, 0).await?;

    driver.press_nth(EDIT, 0).await?;
    driver.wait_count(ADD_INPUT, 1).await?;
    driver.wait_count(NAME, 0).await?;

    driver.press_nth(SETTINGS_COG, 0).await?;
    driver.wait_count(SETTINGS_WINDOW, 1).await?;
    driver.wait_count(NAME, 1).await?;

    // Shut it again before asking the row's cog for it. Left open, the count
    // below is the count already on screen and the row cog -- half of what this
    // states -- is never actually asked to open anything.
    driver.close_window(SETTINGS_WINDOW).await?;
    driver.wait_count(SETTINGS_WINDOW, 0).await?;

    driver.open_windows_run("toolbar-mixers").await?;
    driver.press_nth(ROW_COG, 0).await?;
    driver.wait_count(SETTINGS_WINDOW, 1).await?;

    Ok(())
}

/// **A run of blocks is one control, so the hairline goes round the run.**
#[tracing::instrument(skip_all)]
pub async fn a_run_of_buttons_carries_one_edge_around_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    /// The horizontal offset of each shadow in a computed `box-shadow`, which is
    /// the first length in each — so a hairline down a *side* is one whose
    /// offset is not zero, and one along the top or bottom is one whose is.
    fn sides_drawn(shadow: &str) -> usize {
        let lengths = shadow
            .split_whitespace()
            .filter(|word| word.ends_with("px"))
            .collect::<Vec<_>>();

        lengths
            .chunks(4)
            .filter(|shadow| match shadow {
                [x, _, _, spread] => *spread != "0px" || *x != "0px",
                _ => false,
            })
            .count()
    }

    const BUTTONS: [&str; 5] = ["rewind", "play", "stop", "record", "return-on-stop"];

    driver.wait_page("page-mix").await?;

    let mut boxes = Vec::new();
    let mut shadows = Vec::new();

    for test in BUTTONS {
        let el = driver
            .find_one_by(&format!(".livemix-toolbar-transport [data-test='{test}']"))
            .await?;

        let rect = el.rect().await?;
        boxes.push((rect.width.round(), rect.height.round()));
        shadows.push(el.css("box-shadow").await?);
    }

    ensure!(
        boxes.windows(2).all(|w| w[0] == w[1]),
        "the transport's buttons are not one size: {boxes:?}"
    );

    for (test, shadow) in BUTTONS.iter().zip(&shadows) {
        let sides = sides_drawn(shadow);
        let expected = usize::from(*test == "rewind" || *test == "return-on-stop");

        ensure!(
            sides == expected,
            "{test} paints {sides} side edges where the run wants {expected}: {shadow}"
        );
    }

    Ok(())
}

/// **The lamp that says something is soloed stands at the far end of the bar,
/// and its appearing moves nothing.**
#[tracing::instrument(skip_all)]
pub async fn the_solo_lamp_stands_at_the_end_of_the_bar(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const BUS_SOLO: &str = "strip[data-target-type='bus'] [data-test='solo']";
    const LAMP: &str = "[data-test='clear-solo']";
    const WINDOWS: &str = "[data-test='toolbar-windows']";
    const SESSION: &str = "[data-test='session-select']";

    driver.wait_page("page-mix").await?;

    driver.wait_count(LAMP, 0).await?;

    let before = driver.find_one_by(WINDOWS).await?.rect().await?;

    driver.find_one_by(BUS_SOLO).await?.click().await?;
    driver.wait_count(LAMP, 1).await?;

    let after = driver.find_one_by(WINDOWS).await?.rect().await?;

    ensure!(
        before.x.round() == after.x.round(),
        "the windows button moved from {} to {} when the solo lamp appeared",
        before.x,
        after.x
    );

    let lamp = driver.find_one_by(LAMP).await?.rect().await?;
    let session = driver.find_one_by(SESSION).await?.rect().await?;

    let gap = session.x - (lamp.x + lamp.width);

    ensure!(
        (0.0..=16.0).contains(&gap),
        "the solo lamp ends at {} and the session picker begins at {}, which is \
         {gap} apart: it is not standing in the bar's right-hand group",
        lamp.x + lamp.width,
        session.x
    );

    Ok(())
}

/// **The way out of the readout, for somebody who typed nothing.**
#[tracing::instrument(skip_all)]
pub async fn the_readout_closes_when_it_is_left_alone(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const READOUT: &str = "[data-test='transport-clock']";
    const FIELD: &str = "[data-test='transport-clock-field']";

    driver.wait_page("page-mix").await?;

    driver.press_nth(READOUT, 0).await?;
    driver.wait_count(FIELD, 1).await?;

    driver
        .find_one_by(".livemix-workspace")
        .await?
        .click()
        .await?;

    driver.wait_count(FIELD, 0).await?;
    driver.wait_count(READOUT, 1).await?;

    driver.press_nth(READOUT, 0).await?;
    driver.wait_count(FIELD, 1).await?;
    driver.press_key(Key::Escape).await?;

    driver.wait_count(FIELD, 0).await?;
    driver.wait_count(READOUT, 1).await?;

    Ok(())
}

/// **A block is a button to the keyboard as well as the pointer.** Every
/// pressable block carries `tabindex` and takes Enter, which is the half of a
/// button an element of the page's own vocabulary does not come with - and
/// nothing tested it until now.
#[tracing::instrument(skip_all)]
pub async fn a_block_is_pressed_by_the_keyboard(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PLAY: &str = "[data-test='play']";

    driver.wait_page("page-mix").await?;

    let play = driver.find_one_by(PLAY).await?;

    ensure!(
        !play.pressed().await?,
        "the transport is already rolling, so a press proves nothing"
    );

    play.focus().await?;
    play.send_keys("\u{e007}").await?;

    driver
        .wait_until("the transport to be rolling", async || {
            driver.find_one_by(PLAY).await?.pressed().await
        })
        .await?;

    driver
        .find_one_by("[data-test='stop']")
        .await?
        .click()
        .await?;

    driver
        .wait_until("the transport to be standing still again", async || {
            Ok(!driver.find_one_by(PLAY).await?.pressed().await?)
        })
        .await?;

    Ok(())
}

/// **The readout opens holding what it read.** The reading is worked out when
/// the press lands rather than captured when the readout was drawn, so what the
/// field comes up with is the thing that says the two still agree.
#[tracing::instrument(skip_all)]
pub async fn the_readout_opens_holding_what_it_read(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const READOUT: &str = "[data-test='transport-clock']";
    const FIELD: &str = "[data-test='transport-clock-field']";

    driver.wait_page("page-mix").await?;

    let said = driver.find_one_by(READOUT).await?.text().await?;

    driver.press_nth(READOUT, 0).await?;
    driver.wait_count(FIELD, 1).await?;

    let held = driver.find_one_by(FIELD).await?.prop("value").await?;

    ensure!(
        held == said,
        "the readout said {said:?} and the field opened holding {held:?}"
    );

    Ok(())
}

/// **A MIDI channel is made, drawn as one, and stays configurable with nothing
/// routed to it.**
///
/// A strip greys only where the channel is set up to carry nothing at all - no
/// audio channels and MIDI support off - because setting a channel up is what
/// you do before anything reaches it. Nothing is routed to this one, so the
/// fader, the trim, the arm and the analyzer are all live, and they stay live
/// however the routing moves afterwards.
///
/// What is not drawn is the audio band: a band for something the channel does
/// not carry says something false rather than nothing. The MIDI band *is*
/// drawn, with nothing playing into it, because a band follows the MIDI support
/// flag and not what is arriving - and the gain and peak readings give their
/// place to a reading of what was last played.
///
/// Then the channel is told to carry nothing, and the greying arrives: still
/// per control, and still drawn rather than taken away, because a strip that
/// drops a row drops it out of the middle and stands its mute and its solo out
/// of line with its neighbours'.
///
/// A greyed fader refuses the wheel and the double-click as well as the
/// pointer. Both handlers stay on the element whatever the fader is worth, so
/// the only way to see the refusal is to make the gestures and read the
/// position back, which is why that pair is asserted by a reading taken before
/// and after rather than by anything on the element.
#[tracing::instrument(skip_all)]
pub async fn a_midi_channel_stays_configurable_and_greys_only_carrying_nothing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MIDI_ENABLED: &str = "[data-test='config-midi-enabled']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(ADD_INPUT, 1).await?;

    let inputs_before = driver.find_all(By::Css(INPUT_PORTS)).await?.len();

    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .context_click()
        .await?;

    driver.wait_count("[data-test='add-signal']", 1).await?;
    driver.snapshot("midi-add-menu").await?;

    driver
        .find_one_by("[data-test='add-signal-midi']")
        .await?
        .click()
        .await?;

    driver.wait_count(INPUT_PORTS, inputs_before + 1).await?;

    const MIDI_STRIP: &str = "strip[data-signal='midi']";

    driver.wait_count(MIDI_STRIP, 1).await?;
    driver.snapshot("midi-strip").await?;

    // Nothing has been routed to it, and nothing greys for want of a route.
    for live in [
        "[data-control$='/analyze']:not(.livemix-unavailable)",
        "[data-control$='/gain']:not([aria-disabled='true'])",
    ] {
        driver
            .wait_count(&format!("{MIDI_STRIP} {live}"), 1)
            .await?;
    }

    // The plugin rail is the one exception, and it is not about routing: a
    // port's chain renders into that port's audio width, and a channel of notes
    // has none, so there is nothing there for a chain to run on. A bus of notes
    // always has the endpoint its merge gives it, and keeps its rail.
    driver
        .wait_count(
            &format!("{MIDI_STRIP} [data-test='plugins'].livemix-unavailable"),
            1,
        )
        .await?;

    driver
        .wait_count(&format!("{MIDI_STRIP} [data-test='position']"), 0)
        .await?;

    driver
        .wait_count(&format!("{MIDI_STRIP} .livemix-meter.livemix-midi"), 1)
        .await?;

    driver
        .wait_count(
            &format!("{MIDI_STRIP} .livemix-meter:not(.livemix-midi)"),
            0,
        )
        .await?;

    // The trim, the arm and the polarity are not on the shipped arrangement of
    // rows; they are behind the strip's own menu, and live there too.
    driver
        .context_press_nth(&format!("{MIDI_STRIP} [data-test='strip-menu']"), 0)
        .await?;

    for greyed in [
        "[data-control$='/trim'].livemix-unavailable",
        "[data-control$='/record'].livemix-unavailable",
    ] {
        driver.wait_count(greyed, 0).await?;
    }

    driver.wait_count("[data-control*='/polarity:']", 0).await?;

    driver
        .wait_count(&format!("{MIDI_STRIP} [data-control$='/mute']"), 1)
        .await?;

    driver
        .wait_count(&format!("{MIDI_STRIP} [data-control$='/solo']"), 1)
        .await?;

    // Now take the one thing it carries away. Its audio layout is already none,
    // so switching MIDI support off leaves it carrying nothing at all.
    // The menu is already open from the greying checks above, so this is the
    // settings row on it rather than another press of the menu itself.
    driver.press_nth("[data-test='config']", 0).await?;
    driver.wait_count(MIDI_ENABLED, 1).await?;
    driver.press_nth(MIDI_ENABLED, 0).await?;
    driver
        .wait_count(&format!("{MIDI_ENABLED}[aria-pressed='false']"), 1)
        .await?;

    driver.wait_count(MIDI_STRIP, 0).await?;

    // The strip that greyed, named by the greying rather than by an identifier
    // this test would have to carry: it is the only one on the desk that is set
    // up to carry nothing.
    const GREYED: &str = "strip:has([data-control$='/analyze'].livemix-unavailable)";

    driver.wait_count(GREYED, 1).await?;
    driver.snapshot("strip-carrying-nothing").await?;

    for greyed in [
        "[data-test='plugins'].livemix-unavailable",
        "[data-control$='/gain'][aria-disabled='true']",
    ] {
        driver.wait_count(&format!("{GREYED} {greyed}"), 1).await?;
    }

    driver
        .wait_count(&format!("{GREYED} .livemix-meter"), 0)
        .await?;

    const GREYED_FADER: &str = "[data-control$='/gain']";

    let fader = driver
        .find_one_by(&format!("{GREYED} {GREYED_FADER}"))
        .await?;

    let stood = fader.attr("aria-valuenow").await?;

    driver.wheel(&fader, -120.0).await?;
    fader.double_click().await?;

    let after = driver
        .find_one_by(&format!("{GREYED} {GREYED_FADER}"))
        .await?
        .attr("aria-valuenow")
        .await?;

    ensure!(
        after == stood,
        "a greyed fader went from {stood:?} to {after:?} under a wheel and a double-click"
    );

    // The trim and the arm are behind the strip's own menu, and greyed there
    // too: what greys is drawn rather than taken away, wherever it is drawn.
    driver
        .context_press_nth(&format!("{GREYED} [data-test='strip-menu']"), 0)
        .await?;

    for greyed in [
        "[data-control$='/trim'].livemix-unavailable",
        "[data-control$='/record'].livemix-unavailable",
    ] {
        driver.wait_count(greyed, 1).await?;
    }

    driver
        .wait_count(
            "[data-control$='/trim'][aria-disabled='true']:not([tabindex])",
            1,
        )
        .await?;

    let why = driver
        .find_one_by(&format!("{GREYED} [data-control$='/analyze']"))
        .await?
        .attr("title")
        .await?;

    ensure!(
        why.contains("not set up to carry"),
        "a greyed analyze press said {why:?} rather than why it is greyed"
    );

    // The mute and the solo are still there, and so is everything else: what
    // greys is drawn rather than taken away.
    driver
        .wait_count(&format!("{GREYED} [data-control$='/mute']"), 1)
        .await?;

    driver
        .wait_count(&format!("{GREYED} [data-control$='/solo']"), 1)
        .await?;

    Ok(())
}

/// **The two presses a strip is edited with stand on the strip itself while
/// the mixer is unlocked.** They are the same presses the menu carries - the
/// eye and the bin - and they are what a hand reaches for while it is
/// arranging a desk, which is the only time either of them means anything.
/// Glyphs rather than words, because a strip is two units wide by default and
/// words do not go in it. The settings cog stands in the menu alone - see
/// [`double_clicking_a_strips_title_opens_its_settings`] for its route off
/// the strip.
#[tracing::instrument(skip_all)]
pub async fn the_edit_presses_stand_on_the_strip_while_unlocked(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PRESSES: [&str; 2] = ["strip-edit-shown", "strip-edit-remove"];

    driver.wait_page("page-mix").await?;

    for press in PRESSES {
        driver
            .wait_count(&format!("strip [data-test='{press}']"), 0)
            .await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver.snapshot("strip-edit-presses").await?;

    for press in PRESSES {
        driver
            .wait_count(&format!("{INPUT_PORTS} [data-test='{press}']"), 1)
            .await?;
    }

    driver
        .wait_count(&format!("{INPUT_PORTS} [data-test='strip-edit-config']"), 0)
        .await?;

    driver.find_one_by(EDIT).await?.click().await?;

    for press in PRESSES {
        driver
            .wait_count(&format!("strip [data-test='{press}']"), 0)
            .await?;
    }

    Ok(())
}

/// **The four presses every strip's menu offers are glyphs standing together.**
/// Settings, the eye, the bin and the stored payload are one bar at the top of
/// the menu rather than four labelled rows scattered down it; what each one is
/// is said on hover. The rows below keep their words, which is what makes the
/// bar read as a bar. A hidden strip's eye is not a warning either - being
/// hidden is a state somebody chose.
#[tracing::instrument(skip_all)]
pub async fn the_menus_common_presses_are_a_bar_of_glyphs(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.context_press_nth(PORT_TOOLS, 0).await?;
    driver.wait_count("menu [data-test='config']", 1).await?;

    driver.snapshot("strip-menu-glyph-bar").await?;

    for test in ["config", "strip-shown", "strip-remove", "raw"] {
        driver
            .wait_texts(&format!("menu [data-test='{test}']"), [""])
            .await?;

        driver
            .wait_count(
                &format!("menu-group.livemix-segmented [data-test='{test}']"),
                1,
            )
            .await?;
    }

    driver
        .wait_count("menu [data-test='strip-shown'] .livemix-warning", 0)
        .await?;

    Ok(())
}

/// **Double-clicking a strip's title opens the same settings its menu's cog
/// does.** The cog left the strip's own row for the menu alone (see
/// [`the_edit_presses_stand_on_the_strip_while_unlocked`]), so the title is
/// what a hand reaches for instead - in one motion, without opening the menu
/// first, and whether or not the mixer is unlocked.
#[tracing::instrument(skip_all)]
pub async fn double_clicking_a_strips_title_opens_its_settings(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const WINDOW: &str = "[data-window='config']";

    driver.wait_page("page-mix").await?;
    driver.wait_count(WINDOW, 0).await?;

    driver.find_one_by(BUS_MENU).await?.double_click().await?;

    driver.wait_count(WINDOW, 1).await?;

    Ok(())
}

/// **The glyph bar's presses share its width evenly, and wrap onto a second
/// row rather than being squeezed past a pressable size.** At the header's own
/// width the four stand in one row, each the same size as its neighbours; a
/// window too narrow for that keeps every glyph at its floor and sends the
/// rest below instead of thinning them out.
#[tracing::instrument(skip_all)]
pub async fn the_glyph_bars_presses_share_width_and_wrap_when_narrow(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PRESSES: [&str; 4] = ["config", "strip-shown", "strip-remove", "raw"];

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.context_press_nth(PORT_TOOLS, 0).await?;
    driver.wait_count("menu [data-test='config']", 1).await?;

    let mut rects = Vec::new();

    for test in PRESSES {
        rects.push(
            driver
                .find_one_by(&format!("menu [data-test='{test}']"))
                .await?
                .rect()
                .await?,
        );
    }

    let widths = rects.iter().map(|rect| rect.width).collect::<Vec<_>>();

    ensure!(
        widths.iter().all(|&width| (width - widths[0]).abs() < 1.0),
        "the glyph bar's presses should share its width evenly, got {widths:?}"
    );

    ensure!(
        rects.iter().all(|rect| (rect.y - rects[0].y).abs() < 1.0),
        "four presses fit one row at the header's own width, got {rects:?}"
    );

    driver.close_menu().await?;
    driver.set_window_size(220, 700).await?;

    driver.context_press_nth(PORT_TOOLS, 0).await?;
    driver.wait_count("menu [data-test='config']", 1).await?;

    driver.snapshot("strip-menu-glyph-bar-narrow").await?;

    // No window this suite's driver will actually grant is narrow enough on
    // its own to squeeze the header below the bar's own minimum content
    // width, so the bar is pinned directly to a width nothing on a real
    // desktop would leave it - a docked panel, or a menu opened near an edge.
    let bar = driver.find_one_by("menu-group.livemix-segmented").await?;
    driver.set_style(&bar, "max-width", "80px").await?;

    driver.snapshot("strip-menu-glyph-bar-wrapped").await?;

    let mut narrow = Vec::new();

    for test in PRESSES {
        narrow.push(
            driver
                .find_one_by(&format!("menu [data-test='{test}']"))
                .await?
                .rect()
                .await?,
        );
    }

    let narrowest = narrow
        .iter()
        .map(|rect| rect.width)
        .fold(f64::INFINITY, f64::min);

    ensure!(
        narrowest >= 34.0,
        "a press should keep its minimum size rather than being squeezed \
         thinner, got {narrow:?}"
    );

    ensure!(
        narrow.iter().any(|rect| (rect.y - narrow[0].y).abs() > 1.0),
        "a bar too narrow for every press should wrap onto a second row \
         instead of squeezing them, got {narrow:?}"
    );

    Ok(())
}

/// **A DCA nothing rides is still a DCA, and draws its band once something does
/// ride it.**
///
/// A DCA never greys. What it rides can change at any moment, and setting one
/// up before anything is assigned to it is the point - so its fader and its
/// level reading stay live with nothing under it at all.
///
/// The band is the half that follows: a DCA holds no configuration of its own,
/// so what it is drawn with is the union of what its targets are set up to
/// carry, and a group nothing rides has nothing to draw a band for. A meter is
/// the one thing simply not drawn, because a band for something that is not
/// there says something false rather than nothing.
#[tracing::instrument(skip_all)]
pub async fn a_dca_never_greys_and_gains_its_band_once_something_rides_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const DCA: &str = "strip[data-target-type='dca']";
    const WINDOW: &str = "[data-window='config']";

    let on_dca = |what: &str| format!("{DCA} {what}");

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.press_nth("[data-test='add-dca']", 0).await?;
    driver.wait_count(DCA, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver
        .wait_count(&on_dca("[data-control$='/gain'][aria-disabled='true']"), 0)
        .await?;
    driver.wait_count(&on_dca(".livemix-meter"), 0).await?;

    driver
        .wait_count(&on_dca("[data-test='position'].livemix-unavailable"), 0)
        .await?;
    driver
        .wait_count(&on_dca("[data-test='midi-event']"), 0)
        .await?;
    driver
        .wait_count(&on_dca("[data-test='midi-amount']"), 0)
        .await?;

    driver.snapshot("dca-nothing-rides").await?;

    driver.context_press_nth(PORT_TOOLS, 0).await?;
    driver.press_nth("menu [data-test='config']", 0).await?;
    driver.wait_count(WINDOW, 1).await?;

    driver
        .press_nth(&format!("{WINDOW} [data-test='dca-add']"), 0)
        .await?;
    driver.press_nth("menu [data-test='dca-item']", 0).await?;
    driver
        .wait_count(&format!("{WINDOW} [data-test='dca-assigned']"), 1)
        .await?;

    // One channel riding it is enough for the group to have a band, which is
    // what says the band followed the assignment rather than the DCA itself.
    driver
        .wait_count(&on_dca("[data-control$='/gain'][aria-disabled='true']"), 0)
        .await?;
    driver.wait_count(&on_dca(".livemix-meter"), 1).await?;
    driver
        .wait_count(&on_dca("[data-test='position'].livemix-unavailable"), 0)
        .await?;

    driver.snapshot("dca-ridden").await?;

    Ok(())
}

/// Not an assertion -- a way to look. Stands a mixer with a few strips in it
/// and writes a frame of it at the width it docks at and at one nothing wraps
/// at, in both themes, saying how tall one strip came out at each. The
/// question the frames answer is what height is left for the strips once the
/// switches for what the whole window shows are no longer standing on top of
/// them, and a strip's height is what a mixer is for. See `E2E_SHOTS`.
#[tracing::instrument(skip_all)]
pub async fn a_mixer_gives_its_height_to_its_strips(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;

    for expected in 1..=3 {
        driver
            .find_one_by("[data-test='add-input']")
            .await?
            .click()
            .await?;

        driver.wait_count(INPUT_PORTS, expected).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;

    for theme in ["dark", "light"] {
        driver.open_window("toolbar-settings").await?;
        driver.choose("settings-tab", APPEARANCE_PAGE).await?;
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;
        driver.close_window(APP_SETTINGS).await?;
        driver.wait_count(APP_SETTINGS, 0).await?;

        for (width, (w, h)) in [("docked", DOCKED), ("wide", WIDE)] {
            driver.set_window_size(w, h).await?;
            driver.wait_count(INPUT_PORTS, 3).await?;

            let strips = driver.find_all(By::Css(INPUT_PORTS)).await?;
            let rect = strips[0].rect().await?;

            tracing::info!(
                theme,
                width,
                height = rect.height,
                "the height one strip came out at"
            );

            driver
                .snapshot(&format!("mix-height-{width}-{theme}"))
                .await?;

            open_view(driver).await?;
            driver
                .snapshot(&format!("mix-view-{width}-{theme}"))
                .await?;
            driver.close_menu().await?;
        }
    }

    driver.set_window_size(DOCKED.0, DOCKED.1).await
}
