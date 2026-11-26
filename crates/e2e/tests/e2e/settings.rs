//! The settings pages, and the shape the controls on them take.

use api::GraphConfig;
use e2e::prelude::*;
use livemix::testing::LONG_ADDRESS;

/// The settings row of the toolbar's windows menu, and the picker that opens
/// the pages.
pub(crate) const SETTINGS_ENTRY: &str = "toolbar-settings";

/// The page picker: one button naming the page showing, with the rest behind
/// it. Named by what `driver.choose` wants rather than as a selector, since
/// every page below is reached by answering it.
pub(crate) const SETTINGS_TAB: &str = "settings-tab";

/// The picker as a selector, for the one test that reads what it offers rather
/// than answering it. It is the button where the window is narrow and the
/// standing `<menu>` where it is not, so what it counts is "the picker is
/// there" either way.
const TAB_BUTTON: &str = "[data-test='settings-tab']";

/// The analyzer page, its range row, and the field in that row's menu for a
/// depth none of the offered ones is.
pub(crate) const ANALYZER_PAGE: &str = "analyzer";
const ANALYZER_RANGE: &str = "[data-test='analyzer-range']";
const ANALYZER_RANGE_CUSTOM: &str = "[data-test='analyzer-range-custom']";

/// How many depths are offered by name. Written out rather than read from
/// `rta::RANGE_CHOICES`, which is `pub(crate)` to the frontend: what a test
/// asserts is what the page shows, and a count taken from the code under test
/// would agree with it however wrong both were.
const RANGE_CHOICES: usize = 5;
pub(crate) const SOLO_PAGE: &str = "solo";
pub(crate) const APPEARANCE_PAGE: &str = "appearance";
pub(crate) const TRACKS_PAGE: &str = "tracks";
/// Which stack livemix runs on and what its buffers are doing, which is one page
/// because the second is only answerable once the first is. It was two.
pub(crate) const AUDIO_PAGE: &str = "audio";
/// Every strip's latency, and the switch deciding whether apps are told it.
pub(crate) const LATENCY_PAGE: &str = "latency";

/// The pages no test reaches yet. The rest of the rail is named further down,
/// each beside the selectors of its own page, and gathered by the run below.
pub(crate) const STARTUP_PAGE: &str = "startup";
pub(crate) const NETWORK_PAGE: &str = "network";
pub(crate) const STRIP_TEMPLATES_PAGE: &str = "strip-templates";

/// **Every page the rail offers, which is the list the frontend is held to.**
///
/// A page is pressed by this key from eight modules, and none of them can see
/// where the key comes from: the frontend's `SettingsTab::test_name` is
/// private to that crate. So a rename there moves the page out from under all
/// of them at once, and it did -- 01c00cd2 renamed Layout to Appearance and
/// left eleven presses in seven files asking for a page that no longer
/// answered, four failing and seven waiting their turn.
///
/// Written out by hand, and that is the point rather than an omission: a list
/// read from the code under test would agree with it however wrong both were,
/// which is the same reason `RANGE_CHOICES` above is a number rather than an
/// import. This is the one place the suite says which pages it believes in,
/// and [`the_rail_offers_exactly_the_pages_the_suite_presses`] is where the
/// frontend has to agree.
pub(crate) const ALL_PAGES: [&str; 13] = [
    METERS_PAGE,
    ANALYZER_PAGE,
    SOLO_PAGE,
    AUDIO_PAGE,
    LATENCY_PAGE,
    TRACKS_PAGE,
    SERVER_PAGE,
    NETWORK_PAGE,
    STARTUP_PAGE,
    APPEARANCE_PAGE,
    STRIP_TEMPLATES_PAGE,
    SHORTCUTS_PAGE,
    crate::systray::SYSTRAY_PAGE,
];

/// The backend chooser, and the line under the buffer section's heading which
/// says which backend that section is describing.
const CLOCK_BACKEND: &str = "[data-test='setting-clock-backend']";
const CLOCK_SAID: &str = "[data-test='clock-said']";

/// The buffer size as a form row: the button showing what is wanted, the sizes
/// behind it, and the field for one that is not among them.
const CLOCK_SIZE: &str = "[data-test='clock-size']";
const CLOCK_SIZE_CUSTOM: &str = "[data-test='clock-size-custom']";
const CLOCK_OPTIONS: &str = ".livemix-clock-options .sockel-menu-item";
const CLOCK_ENFORCE: &str = "[data-test='clock-enforce']";

/// The sample rate, which is the same shape one row down: the answer, the list
/// behind it, and a field for one the list does not have.
const CLOCK_RATE: &str = "[data-test='clock-wanted-rate']";
const CLOCK_RATE_CUSTOM: &str = "[data-test='clock-wanted-rate-custom']";
const SELECT_OPTION: &str = "[data-test='select-option']";

/// Two of the settings that used to be a pair of buttons apiece.
const EXCLUSIVE: &str = "[data-test='solo-exclusive']";
const RETURN: &str = "[data-test='tracks-return']";

/// A tap point as a form row: the one button that says where the tap is, and
/// the four points behind it. Named on the page rather than in the menu, since
/// the whole claim is that the menu is not on the page until it is asked for.
const SOLO_TAP: &str = "[data-test='solo-tap']";
const CONFIG_METER: &str = "[data-test='config-meter']";

/// The label that row stands under, which says only what is being set: what
/// moving the tap does is behind the mark beside it.
const CONFIG_METER_LABEL: &str = "[data-test='setting-config-meter'] .livemix-form-label";
const TAP_POINTS: &str = ".livemix-menu-choice";
const TAP_POINT_ACTIVE: &str = ".livemix-menu-choice.livemix-active";
const TAP_POINT_OTHER: &str = ".livemix-menu-choice:not(.livemix-active)";

/// The mixer's Edit toggle and what it reveals, for the one test here that
/// needs a strip to open an edit window on.
const MIX_EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIP: &str = "strip[data-target-type='port']";

/// The note shown while this fixture has no output port marked Monitor.
const NO_MONITORS: &str = "[data-test='solo-no-monitors']";

/// The menu a strip's name opens wherever it is named off the mixer.
const STRIP_REF_MENU: &str = "[data-test='strip-ref-menu']";
const NO_MONITORS_MARK: &str = "[data-test='solo-no-monitors'] .livemix-form-help";

#[tracing::instrument(skip_all)]
pub async fn solo_listening_settings_persist_without_retired_modes(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const LEVEL: &str = "[data-test='solo-level']";
    const SUM: &str = "[data-test='solo-sum']";
    const DUCK: &str = "[data-test='solo-duck']";
    open_solo(driver).await?;
    solo_controls(driver).await?;
    driver.wait_count(NO_MONITORS, 1).await?;
    let overview = driver
        .find_one_by("[data-test='solo-overview'] .livemix-form-help")
        .await?
        .attr("aria-label")
        .await?;
    ensure!(overview.contains("Normal processing and recording continue"));
    ensure!(overview.contains("MIDI is unchanged"));

    driver.wait_count(DUCK, 0).await?;
    driver.snapshot("solo-settings").await?;
    driver.find_one_by(SUM).await?.click().await?;
    driver.wait_count(DUCK, 1).await?;
    driver.snapshot("solo-settings-summing").await?;
    driver.find_one_by(SUM).await?.click().await?;
    driver.wait_count(DUCK, 0).await?;

    let before = driver.find_one_by(SOLO_TAP).await?.text().await?;
    driver.find_one_by(SOLO_TAP).await?.click().await?;
    driver.wait_count(TAP_POINT_OTHER, 3).await?;
    driver.press_nth(TAP_POINT_OTHER, 0).await?;
    let tap = driver.find_one_by(SOLO_TAP).await?.text().await?;
    ensure!(tap != before);
    let exclusive = !driver.find_one_by(EXCLUSIVE).await?.checked().await?;
    driver.find_one_by(EXCLUSIVE).await?.click().await?;
    let level = driver.find_one_by(LEVEL).await?;
    level.send_keys("\u{e011}\u{e014}\u{e014}\u{e014}").await?;
    let stored_level = level.prop("value").await?;
    ensure!(stored_level.parse::<i32>()? == level.attr("min").await?.parse::<i32>()? + 3);

    driver.reload().await?;
    open_solo(driver).await?;
    driver
        .wait_until("the server to restate the listening level", async || {
            Ok(driver.find_one_by(LEVEL).await?.prop("value").await? == stored_level)
        })
        .await?;

    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    open_solo(driver).await?;
    solo_controls(driver).await?;
    driver.wait_texts(SOLO_TAP, [&tap]).await?;
    ensure!(driver.find_one_by(EXCLUSIVE).await?.checked().await? == exclusive);
    ensure!(driver.find_one_by(LEVEL).await?.prop("value").await? == stored_level);
    driver.wait_count(NO_MONITORS, 1).await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn solo_explains_whether_it_can_be_heard_as_monitors_change(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const MONITOR: &str = "[data-test='config-monitor']";
    const LISTENING: &str = "[data-test='solo-monitor-listening']";
    driver.wait_page("page-mix").await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;
    open_solo(driver).await?;
    solo_controls(driver).await?;
    driver
        .wait_texts(
            NO_MONITORS,
            ["No audio monitor is configured, so solo will not be heard at all."],
        )
        .await?;
    driver.wait_count("[data-test='solo-monitors']", 0).await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.find_one_by(MONITOR).await?.click().await?;
    close_output_settings(driver).await?;
    open_solo(driver).await?;
    solo_controls(driver).await?;
    driver.wait_count(NO_MONITORS, 0).await?;
    driver
        .wait_texts(
            "[data-test='solo-monitors'] .livemix-member-token",
            ["output1"],
        )
        .await?;
    driver
        .wait_texts(
            LISTENING,
            ["Configured monitors hear solo; other audio outputs keep playing normally."],
        )
        .await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.choose("kind", "none").await?;
    driver
        .find_one_by("[data-test='config-midi-enabled']")
        .await?
        .click()
        .await?;
    ensure!(
        driver.find_one_by(MONITOR).await?.pressed().await?,
        "the dormant monitor setting is retained"
    );
    close_output_settings(driver).await?;
    open_solo(driver).await?;
    solo_controls(driver).await?;
    driver.wait_count(NO_MONITORS, 1).await?;
    driver.wait_count("[data-test='solo-monitors']", 0).await?;
    driver.wait_count(LISTENING, 0).await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.choose("kind", "stereo").await?;
    close_output_settings(driver).await?;
    open_solo(driver).await?;
    driver.wait_count(NO_MONITORS, 0).await?;
    driver.wait_count(LISTENING, 1).await?;
    solo_controls(driver).await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.find_one_by(MONITOR).await?.click().await?;
    close_output_settings(driver).await?;
    open_solo(driver).await?;
    driver.wait_count(NO_MONITORS, 1).await?;
    driver.wait_count(LISTENING, 0).await?;
    solo_controls(driver).await?;
    Ok(())
}

/// **An output named among the solo monitors goes where its strip goes**: a
/// click opens the strip's menu, and its rows land in that output's settings
/// and in Routing.
#[tracing::instrument(skip_all)]
pub async fn a_monitor_named_in_solo_opens_its_strip_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const MONITOR: &str = "[data-test='config-monitor']";
    const NAMED: &str = "[data-test='solo-monitors'] [data-test='solo-monitor']";
    const CONFIG_NAME: &str = "[data-test='config-name']";

    driver.wait_page("page-mix").await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.find_one_by(MONITOR).await?.click().await?;
    close_output_settings(driver).await?;

    open_solo(driver).await?;
    driver.wait_texts(NAMED, ["output1"]).await?;
    driver.wait_count(STRIP_REF_MENU, 0).await?;

    driver.find_one_by(NAMED).await?.click().await?;
    driver.wait_count(STRIP_REF_MENU, 1).await?;

    for row in [
        "config",
        "raw",
        "routes-in",
        "routes-out",
        "routes-chain",
        "rules",
    ] {
        driver
            .wait_count(&format!("{STRIP_REF_MENU} [data-test='{row}']"), 1)
            .await?;
    }

    for absent in ["traffic", "strip-shown", "strip-remove", "watch-midi"] {
        driver
            .wait_count(&format!("{STRIP_REF_MENU} [data-test='{absent}']"), 0)
            .await?;
    }

    driver.snapshot("solo-monitor-strip-menu").await?;

    driver
        .find_one_by(format!("{STRIP_REF_MENU} [data-test='config']").as_str())
        .await?
        .click()
        .await?;
    driver.wait_count(STRIP_REF_MENU, 0).await?;
    driver.wait_count(MONITOR, 1).await?;
    ensure!(
        driver.find_one_by(MONITOR).await?.pressed().await?,
        "the settings opened are not the monitor's"
    );
    ensure!(
        driver.find_one_by(CONFIG_NAME).await?.prop("value").await? == "output1",
        "the settings opened are not output1's"
    );
    close_output_settings(driver).await?;

    open_solo(driver).await?;
    driver.find_one_by(NAMED).await?.context_click().await?;
    driver.wait_count(STRIP_REF_MENU, 1).await?;
    driver
        .find_one_by(format!("{STRIP_REF_MENU} [data-test='routes-in']").as_str())
        .await?
        .click()
        .await?;
    driver.wait_count(STRIP_REF_MENU, 0).await?;
    driver.wait_count("[data-window^='routing']", 1).await?;
    driver
        .wait_texts("[data-test='routing-filter-chip']", ["output1"])
        .await?;
    Ok(())
}

/// **A strip named on the latency page goes where its strip goes**, and an
/// input's menu offers the rules its strip's own menu does.
#[tracing::instrument(skip_all)]
pub async fn a_strip_named_on_the_latency_page_opens_its_strip_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NAMED: &str =
        "[data-test='latency-inputs'] [data-test='latency-name'] .livemix-strip-ref";

    driver.wait_page("page-mix").await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, LATENCY_PAGE).await?;
    driver.wait_texts(NAMED, ["input1"]).await?;

    driver.find_one_by(NAMED).await?.click().await?;
    driver.wait_count(STRIP_REF_MENU, 1).await?;
    ensure!(
        driver
            .find_one_by(NAMED)
            .await?
            .attr("aria-expanded")
            .await?
            == "true",
        "the name does not say its menu is open"
    );

    driver
        .find_one_by(format!("{STRIP_REF_MENU} [data-test='rules']").as_str())
        .await?
        .click()
        .await?;
    driver.wait_count(STRIP_REF_MENU, 0).await?;
    driver.wait_count("[data-window^='rules:port:']", 1).await?;
    Ok(())
}

/// **An output keeps its delay and its latency override across a reload**, and
/// an output that follows the desk says which way the desk's switch is set.
#[tracing::instrument(skip_all)]
pub async fn an_output_keeps_its_delay_and_latency_override(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const DELAY: &str = "[data-test='config-output-delay']";
    const REPORT: &str = "[data-test='config-report-latency']";
    const COMPENSATION: &str = "[data-test='clock-latency-compensation']";

    driver.wait_page("page-mix").await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, LATENCY_PAGE).await?;
    ensure!(
        driver.find_one_by(COMPENSATION).await?.checked().await?,
        "latency compensation is not on by default"
    );
    driver.find_one_by(COMPENSATION).await?.click().await?;
    driver
        .wait_until("the switch to turn off", async || {
            Ok(!driver.find_one_by(COMPENSATION).await?.checked().await?)
        })
        .await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_texts(REPORT, ["Desk setting (off)"]).await?;

    let field = driver.find_one_by(DELAY).await?;
    field.clear().await?;
    field.send_keys("150\u{e007}").await?;
    driver.choose("config-report-latency", "on").await?;
    driver.wait_texts(REPORT, ["Always"]).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.strip_menu(PORT_MENU, 0, "config").await?;

    driver.wait_texts(REPORT, ["Always"]).await?;
    let delay = driver.find_one_by(DELAY).await?.prop("value").await?;
    ensure!(
        delay == "150",
        "the delay did not survive a reload: {delay:?}"
    );

    driver.choose("config-report-latency", "follow").await?;
    driver.wait_texts(REPORT, ["Desk setting (off)"]).await?;
    Ok(())
}

/// **The Latency page lists every strip**: each output with its delay and its
/// override as presses of its own, and each input with what apps playing into
/// it are told. A delay typed on the page is the output's own setting.
#[tracing::instrument(skip_all)]
pub async fn the_latency_page_lists_every_strip_with_its_delay_and_override(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const OUTPUTS: &str = "[data-test='latency-outputs'] [data-test='latency-output']";
    const INPUTS: &str = "[data-test='latency-inputs'] [data-test='latency-input']";
    const DELAY: &str = "[data-test='latency-outputs'] [data-test='latency-delay']";
    const POLICY: &str = "[data-test='latency-outputs'] [data-test='latency-policy']";

    driver.wait_page("page-mix").await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(PORT_STRIP, 2).await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, LATENCY_PAGE).await?;
    driver.wait_count(OUTPUTS, 1).await?;
    driver.wait_count(INPUTS, 1).await?;
    driver.snapshot("latency-page").await?;

    let device = driver
        .find_one_by("[data-test='latency-outputs'] [data-test='latency-device']")
        .await?;
    let told = driver
        .find_one_by("[data-test='latency-outputs'] [data-test='latency-told']")
        .await?;

    ensure!(
        device.css("display").await? == "none",
        "a docked output row still spends its room on the device reading"
    );
    let (shown, needed) = (
        told.prop("clientWidth").await?,
        told.prop("scrollWidth").await?,
    );
    ensure!(
        shown.parse::<u32>()? >= needed.parse::<u32>()?,
        "a docked output row cuts what apps are told to {shown} of {needed}px"
    );

    driver.press_nth(MAXIMIZE, 0).await?;
    driver
        .wait_until("the device reading to return with room", async || {
            Ok(device.css("display").await? != "none")
        })
        .await?;
    driver.snapshot("latency-page-wide").await?;
    driver.press_nth(MAXIMIZE, 0).await?;

    ensure!(
        driver
            .find_one_by(POLICY)
            .await?
            .attr("data-policy")
            .await?
            == "follow",
        "a new output does not follow the desk"
    );

    driver.press_nth(POLICY, 0).await?;
    driver.snapshot("latency-policy-menu").await?;
    driver
        .press_nth("[data-test='latency-policy-off']", 0)
        .await?;
    driver
        .wait_until("the override to read never", async || {
            Ok(driver
                .find_one_by(POLICY)
                .await?
                .attr("data-policy")
                .await?
                == "off")
        })
        .await?;

    let field = driver.find_one_by(DELAY).await?;
    field.clear().await?;
    field.send_keys("40\u{e007}").await?;

    driver
        .press_nth(
            "[data-test='latency-outputs'] [data-test='latency-settings']",
            0,
        )
        .await?;
    driver
        .wait_until("the strip's own delay to read 40", async || {
            Ok(driver
                .find_one_by("[data-test='config-output-delay']")
                .await?
                .prop("value")
                .await?
                == "40")
        })
        .await?;
    driver
        .wait_texts("[data-test='config-report-latency']", ["Never"])
        .await?;
    Ok(())
}

/// **A strip's effect delay is shown where its latency is**: a limiter
/// looking ahead by its default 1 ms reads on the latency page's input row and
/// in the strip's own settings.
#[tracing::instrument(skip_all)]
pub async fn a_strips_effect_delay_is_shown_with_its_latency(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const FX: &str = "strip[data-target-type='port'] [data-test='plugins']";
    const GAP: &str = ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']";
    const LIMITER: &str = "[data-test='plugin-pick'][data-kind='builtin:limiter']";
    const SLOT: &str = "[data-test='plugin-slot'][data-kind='builtin:limiter']";
    const EFFECTS: &str = "[data-test='latency-inputs'] [data-test='latency-effects']";

    driver.wait_page("page-mix").await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;

    driver.press_nth(FX, 0).await?;
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(LIMITER, 1).await?;
    driver.find_one_by(LIMITER).await?.click().await?;
    driver.wait_count(SLOT, 1).await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, LATENCY_PAGE).await?;
    driver.press_nth(MAXIMIZE, 0).await?;
    driver.wait_texts(EFFECTS, ["effects add 1 ms"]).await?;
    driver.snapshot("latency-effects-wide").await?;
    driver.press_nth(MAXIMIZE, 0).await?;

    driver
        .press_nth(
            "[data-test='latency-inputs'] [data-test='latency-settings']",
            0,
        )
        .await?;
    driver
        .wait_texts("[data-test='config-latency-effects']", ["1 ms"])
        .await?;
    driver.snapshot("latency-effects-settings").await?;
    Ok(())
}

pub async fn highest_latency_can_be_toggled_and_survives_restart(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const HIGHEST: &str = "[data-test='latency-highest']";
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, LATENCY_PAGE).await?;
    ensure!(!driver.find_one_by(HIGHEST).await?.checked().await?);
    driver.press_nth(HIGHEST, 0).await?;
    driver
        .wait_until("highest latency enabled", async || {
            driver.find_one_by(HIGHEST).await?.checked().await
        })
        .await?;
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, LATENCY_PAGE).await?;
    ensure!(driver.find_one_by(HIGHEST).await?.checked().await?);
    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, LATENCY_PAGE).await?;
    ensure!(driver.find_one_by(HIGHEST).await?.checked().await?);
    driver.press_nth(HIGHEST, 0).await?;
    driver
        .wait_until("highest latency disabled", async || {
            Ok(!driver.find_one_by(HIGHEST).await?.checked().await?)
        })
        .await?;
    Ok(())
}

/// **A latency device is disabled and enabled again from its power press**:
/// its compensation switch keeps its position but goes out of play, the other
/// device is left alone, and both survive a restart.
pub async fn a_latency_device_is_enabled_from_its_row_and_survives_restart(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const HDMI: &str = "[data-test='latency-external-device'][data-device='e2e-hdmi']";
    const HEADSET: &str = "[data-test='latency-external-device'][data-device='e2e-headset']";
    const DEVICES: &[(&str, &str)] = &[("e2e-hdmi", "HDMI speakers"), ("e2e-headset", "Headset")];

    let enabled = |row: &str| format!("{row} [data-test='latency-device-enabled']");
    let include = |row: &str| format!("{row} [data-test='latency-device-include']");
    let name = |row: &str| format!("{row} .livemix-latency-name");

    driver.wait_page("page-mix").await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;
    session.link_latency_devices(DEVICES)?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, LATENCY_PAGE).await?;
    driver
        .wait_count("[data-test='latency-external-device']", 2)
        .await?;

    for row in [HDMI, HEADSET] {
        ensure!(driver.find_one_by(&enabled(row)).await?.pressed().await?);
        let switch = driver.find_one_by(&include(row)).await?;
        ensure!(switch.checked().await? && switch.enabled().await?);
    }

    driver.press_nth(&enabled(HDMI), 0).await?;
    driver
        .wait_until("the HDMI speakers disabled", async || {
            Ok(!driver.find_one_by(&enabled(HDMI)).await?.pressed().await?)
        })
        .await?;
    let switch = driver.find_one_by(&include(HDMI)).await?;
    ensure!(
        switch.checked().await? && !switch.enabled().await?,
        "a disabled device's switch moved or stayed in play"
    );
    ensure!(
        driver
            .find_one_by(&name(HDMI))
            .await?
            .attr("class")
            .await?
            .contains("livemix-off"),
        "a disabled device's name is not dimmed"
    );
    ensure!(
        driver
            .find_one_by(&enabled(HEADSET))
            .await?
            .pressed()
            .await?,
        "disabling one device disabled another"
    );
    driver.snapshot("latency-device-disabled").await?;
    driver.press_nth(MAXIMIZE, 0).await?;
    driver.snapshot("latency-device-disabled-wide").await?;
    driver.press_nth(MAXIMIZE, 0).await?;

    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    session.link_latency_devices(DEVICES)?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, LATENCY_PAGE).await?;
    driver
        .wait_count("[data-test='latency-external-device']", 2)
        .await?;
    ensure!(
        !driver.find_one_by(&enabled(HDMI)).await?.pressed().await?,
        "a disabled device came back enabled after a restart"
    );
    ensure!(
        driver
            .find_one_by(&enabled(HEADSET))
            .await?
            .pressed()
            .await?
    );

    driver.press_nth(&enabled(HDMI), 0).await?;
    driver
        .wait_until("the HDMI speakers enabled again", async || {
            let switch = driver.find_one_by(&include(HDMI)).await?;
            Ok(driver.find_one_by(&enabled(HDMI)).await?.pressed().await?
                && switch.checked().await?
                && switch.enabled().await?)
        })
        .await?;
    Ok(())
}

pub async fn automatic_output_delay_is_live_and_survives_restart(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const AUTO: &str = "[data-test='latency-outputs'] [data-test='latency-auto-delay']";
    const DELAY: &str = "[data-test='latency-outputs'] [data-test='latency-delay']";
    driver.wait_page("page-mix").await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver.wait_count(PORT_STRIP, 2).await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, LATENCY_PAGE).await?;
    driver.wait_count(AUTO, 2).await?;
    let toggle = driver.find_nth(AUTO, 0).await?;
    ensure!(!toggle.pressed().await?);
    let off_color = toggle.css("color").await?;
    driver.press_nth(AUTO, 0).await?;
    driver
        .wait_until(
            "automatic output delay enabled and highlighted",
            async || Ok(toggle.pressed().await? && toggle.css("color").await? != off_color),
        )
        .await?;
    ensure!(
        !driver.find_nth(AUTO, 1).await?.pressed().await?,
        "another output was changed"
    );
    let field = driver.find_nth(DELAY, 0).await?;
    field.clear().await?;
    field.send_keys("25\u{e007}").await?;
    driver
        .wait_until(
            "manual delay stays editable while automatic is enabled",
            async || Ok(field.prop("value").await? == "25" && toggle.pressed().await?),
        )
        .await?;
    driver
        .snapshot("automatic-output-delay-manual-edit")
        .await?;
    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, LATENCY_PAGE).await?;
    ensure!(driver.find_nth(AUTO, 0).await?.pressed().await?);
    ensure!(!driver.find_nth(AUTO, 1).await?.pressed().await?);
    ensure!(driver.find_nth(DELAY, 0).await?.prop("value").await? == "25");
    driver.press_nth(AUTO, 0).await?;
    driver
        .wait_until("automatic output delay disabled", async || {
            Ok(!driver.find_nth(AUTO, 0).await?.pressed().await?)
        })
        .await?;
    ensure!(driver.find_nth(DELAY, 0).await?.prop("value").await? == "25");

    Ok(())
}

async fn open_solo(driver: &TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SOLO_PAGE).await
}

async fn solo_controls(driver: &TestDriver) -> Result<()> {
    for retained in [SOLO_TAP, EXCLUSIVE, "[data-test='solo-level']"] {
        driver.wait_count(retained, 1).await?;
    }
    for retired in ["solo-mode", "solo-dim", "solo-mute", "solo-mode-in-force"] {
        driver
            .wait_count(&format!("[data-test='{retired}']"), 0)
            .await?;
    }
    driver
        .wait_texts(
            "[data-test='setting-solo-level'] .livemix-form-label",
            ["Listening level"],
        )
        .await?;
    let tap_help = driver
        .find_one_by("[data-test='setting-solo-tap'] .livemix-form-help")
        .await?
        .attr("aria-label")
        .await?;
    ensure!(tap_help.contains("actual signal"));
    ensure!(tap_help.contains("Pre-fader excludes mute"));
    ensure!(tap_help.contains("post-fader includes mute"));
    Ok(())
}

async fn close_output_settings(driver: &TestDriver) -> Result<()> {
    driver
        .close_window(By::XPath(
            "//*[@data-window][.//*[@data-test='config-monitor']]",
        ))
        .await
}

/// **A note says what happened; the paragraph is behind the mark.**
#[tracing::instrument(skip_all)]
pub async fn a_note_keeps_its_paragraph_behind_the_mark(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    /// Roughly a line at the width a settings page is read at. Not a rule about
    /// prose: it is the difference between the sentence this says and the four
    /// it used to.
    const LINE: usize = 90;

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SOLO_PAGE).await?;

    driver.wait_count(NO_MONITORS, 1).await?;

    let text = driver.find_one_by(NO_MONITORS).await?.text().await?;

    ensure!(
        text.len() <= LINE,
        "the note runs to {} characters in the page: {text}",
        text.len()
    );

    driver.wait_count(NO_MONITORS_MARK, 1).await?;

    Ok(())
}

/// A setting that is on or off is **one** control, not a run of two agreeing to
/// disagree, and the one control says which state it is in.
#[tracing::instrument(skip_all)]
pub async fn a_binary_setting_is_one_button_that_says_its_state(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SOLO_PAGE).await?;

    driver.wait_count(EXCLUSIVE, 1).await?;

    let before = driver.find_one_by(EXCLUSIVE).await?.checked().await?;

    driver.press_nth(EXCLUSIVE, 0).await?;

    driver
        .wait_until("the switch to say it has changed state", async || {
            Ok(driver.find_one_by(EXCLUSIVE).await?.checked().await? != before)
        })
        .await?;

    driver.wait_count(EXCLUSIVE, 1).await?;

    Ok(())
}

/// The same shape on another page, because the switch is one control shared by
/// every on/off setting rather than a shape each page happens to have arrived
/// at.
#[tracing::instrument(skip_all)]
pub async fn every_page_draws_the_same_switch(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, TRACKS_PAGE).await?;

    driver.wait_count(RETURN, 1).await?;

    let class = driver.find_one_by(RETURN).await?.attr("class").await?;

    ensure!(
        class.split_whitespace().any(|name| name == "sockel-switch"),
        "the tracks page draws a control of its own rather than the shared \
             switch: {class:?}"
    );

    Ok(())
}

/// **The take format is a desk setting**: WAV until it is changed, and the
/// chosen format is still chosen after a reload and a restart.
#[tracing::instrument(skip_all)]
pub async fn the_take_format_is_chosen_and_kept(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const FORMAT: &str = "[data-test='tracks-take-format']";
    const FLAC: &str = "FLAC, compressed after Stop";

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, TRACKS_PAGE).await?;
    driver.wait_texts(FORMAT, ["WAV"]).await?;

    driver
        .choose("tracks-take-format", "flac-after-stop")
        .await?;
    driver.wait_texts(FORMAT, [FLAC]).await?;

    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, TRACKS_PAGE).await?;
    driver.wait_texts(FORMAT, [FLAC]).await?;

    driver.choose("tracks-take-format", "wav").await?;
    driver.wait_texts(FORMAT, ["WAV"]).await?;
    Ok(())
}

/// **The recordings folder is picked by browsing the desk's own folders**:
/// the picker opens where the field points, shows the folders there and not
/// the files, opens one by its row, and choosing puts its path in the field.
#[tracing::instrument(skip_all)]
pub async fn the_recordings_folder_is_picked_by_browsing(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const FIELD: &str = "[data-test='tracks-directory']";
    const BROWSE: &str = "[data-test='tracks-directory-browse']";
    const PICKER: &str = "[data-test='tracks-directory-picker']";
    const ROW: &str = "[data-test='tracks-directory-picker'] .sockel-pick-row";
    const CHOOSE: &str =
        "[data-test='tracks-directory-picker'] .sockel-dialog-foot .sockel-button.sockel-primary";

    let wav = session.write_wav("not-a-folder.wav", 48_000, 480)?;
    let root = wav.parent().context("the fixtures folder")?.to_owned();
    let picked = root.join("picked");
    std::fs::create_dir(&picked)?;

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, TRACKS_PAGE).await?;

    let field = driver.find_one_by(FIELD).await?;
    field.clear().await?;
    field
        .send_keys(&format!("{}\u{e007}", root.display()))
        .await?;

    driver.find_one_by(BROWSE).await?.click().await?;
    driver.wait_count(PICKER, 1).await?;
    driver.wait_count(ROW, 1).await?;

    let label = driver.find_one_by(ROW).await?.text().await?;
    ensure!(
        label.trim() == "picked",
        "the picker lists {label:?} where the one folder is picked"
    );

    driver.find_one_by(ROW).await?.click().await?;
    driver.wait_count(ROW, 0).await?;

    driver.find_one_by(CHOOSE).await?.click().await?;
    driver.wait_count(PICKER, 0).await?;

    let want = picked.display().to_string();

    driver
        .wait_until("the field to hold the chosen folder", async || {
            Ok(driver.find_one_by(FIELD).await?.value().await? == want)
        })
        .await?;

    ensure!(driver.error_seen().await?.is_none());

    Ok(())
}

/// A buffer size that is not one of the offered ones is **typed**, and typing it
/// both sets it and puts the menu away.
#[tracing::instrument(skip_all)]
pub async fn a_buffer_size_that_is_not_offered_is_typed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, AUDIO_PAGE).await?;

    driver.wait_count(CLOCK_SIZE, 1).await?;
    driver.find_one_by(CLOCK_SIZE).await?.click().await?;

    driver
        .wait_count(CLOCK_OPTIONS, 1 + GraphConfig::CHOICES.len())
        .await?;

    let field = driver.find_one_by(CLOCK_SIZE_CUSTOM).await?;
    field.clear().await?;
    field.send_keys("300\u{e007}").await?;

    driver.wait_count(CLOCK_SIZE_CUSTOM, 0).await?;

    let showing = driver.find_one_by(CLOCK_SIZE).await?.text().await?;

    ensure!(
        showing.contains("300"),
        "the button shows {showing:?} after 300 was typed into the field"
    );

    Ok(())
}

/// **A range is a number, so the one time none of the offered five is right the
/// answer is typed.** It was a closed enum of exactly those five, which is a
/// setting that cannot say -66 — and unlike a scheme or a tap point there is
/// nothing here to choose *between*: the answer is a depth, and every depth
/// between the bounds is a real one.
#[tracing::instrument(skip_all)]
pub async fn an_analyzer_range_that_is_not_offered_is_typed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, ANALYZER_PAGE).await?;

    driver.wait_count(ANALYZER_RANGE, 1).await?;
    driver.find_one_by(ANALYZER_RANGE).await?.click().await?;
    driver.wait_count(SELECT_OPTION, RANGE_CHOICES).await?;

    let field = driver.find_one_by(ANALYZER_RANGE_CUSTOM).await?;
    field.clear().await?;
    field.send_keys("66\u{e007}").await?;

    driver.wait_count(ANALYZER_RANGE_CUSTOM, 0).await?;

    driver
        .wait_until("the button to name the typed range", async || {
            let showing = driver.find_one_by(ANALYZER_RANGE).await?.text().await?;
            Ok(showing.contains("66"))
        })
        .await?;

    Ok(())
}

/// The sample rate is **a setting**, offering both rate families and a field for
/// a rate that is neither.
#[tracing::instrument(skip_all)]
pub async fn the_sample_rate_is_a_setting(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, AUDIO_PAGE).await?;

    driver.wait_count(CLOCK_RATE, 1).await?;
    driver.find_one_by(CLOCK_RATE).await?.click().await?;

    driver
        .wait_count(SELECT_OPTION, 1 + GraphConfig::RATES.len())
        .await?;

    let said = driver
        .find_all_texts(By::Css(SELECT_OPTION))
        .await?
        .join(" ");

    for rate in ["44100", "48000"] {
        ensure!(
            said.contains(rate),
            "the rate menu offers {said:?}, which is missing the {rate} family"
        );
    }

    let field = driver.find_one_by(CLOCK_RATE_CUSTOM).await?;
    field.clear().await?;
    field.send_keys("37800\u{e007}").await?;

    driver.wait_count(CLOCK_RATE_CUSTOM, 0).await?;

    let showing = driver.find_one_by(CLOCK_RATE).await?.text().await?;

    ensure!(
        showing.contains("37800"),
        "the rate button shows {showing:?} after 37800 was typed into the field"
    );

    Ok(())
}

/// The backend and the buffers it decides are **one page**, and the buffer
/// section says which backend it is describing.
#[tracing::instrument(skip_all)]
pub async fn the_backend_and_its_buffers_are_one_page(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;

    driver.wait_count(TAB_BUTTON, 1).await?;
    driver.open_choices(SETTINGS_TAB).await?;

    for gone in [
        "[data-test='select-option'][data-choice='backend']",
        "[data-test='select-option'][data-choice='graph']",
    ] {
        driver.wait_count(gone, 0).await?;
    }

    driver
        .press_nth(
            &format!("[data-test='select-option'][data-choice='{AUDIO_PAGE}']"),
            0,
        )
        .await?;

    driver.wait_count(CLOCK_BACKEND, 1).await?;
    driver.wait_count(CLOCK_SIZE, 1).await?;

    let said = driver.find_one_by(CLOCK_SAID).await?.text().await?;

    ensure!(
        !said.is_empty() && said.contains("backend"),
        "the buffer section opens with {said:?}, which does not say what it is \
         describing"
    );

    ensure!(
        driver.find_one_by(CLOCK_SIZE).await?.enabled().await?,
        "the buffer size is dead while no backend has reported"
    );

    ensure!(
        driver.find_one_by(CLOCK_ENFORCE).await?.enabled().await?,
        "the enforce switch is dead on the page livemix ships expecting"
    );

    Ok(())
}

/// A setting with several named answers is **one** button saying which of them
/// it is, and the rest are behind it.
#[tracing::instrument(skip_all)]
pub async fn a_tap_point_is_one_button_with_the_points_behind_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SOLO_PAGE).await?;

    driver.wait_count(SOLO_TAP, 1).await?;
    driver.wait_count(TAP_POINTS, 0).await?;

    let before = driver.find_one_by(SOLO_TAP).await?.text().await?;

    ensure!(
        !before.is_empty(),
        "the tap button names no point at all: {before:?}"
    );

    driver.find_one_by(SOLO_TAP).await?.click().await?;
    driver.wait_count(TAP_POINTS, 4).await?;
    driver.wait_count(TAP_POINT_ACTIVE, 1).await?;

    driver.press_nth(TAP_POINT_OTHER, 0).await?;
    driver.wait_count(TAP_POINTS, 0).await?;

    driver
        .wait_until("the tap button to name the point just chosen", async || {
            Ok(driver.find_one_by(SOLO_TAP).await?.text().await? != before)
        })
        .await?;

    driver.wait_count(SOLO_TAP, 1).await?;

    Ok(())
}

/// The same widget on the strip's edit window, which is where the meter's own
/// tap is set. One button and one menu, shared, rather than a run of four here
/// and a button on the strip disagreeing about how the question is asked.
#[tracing::instrument(skip_all)]
pub async fn the_edit_window_draws_the_same_tap_button(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(MIX_EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(MIX_EDIT).await?.click().await?;

    driver
        .strip_menu(
            "strip[data-target-type='port'] [data-test='strip-menu']",
            0,
            "config",
        )
        .await?;
    driver.wait_count(CONFIG_METER, 1).await?;
    driver.wait_count(TAP_POINTS, 0).await?;

    driver.wait_texts(CONFIG_METER_LABEL, ["Meter tap"]).await?;

    let before = driver.find_one_by(CONFIG_METER).await?.text().await?;

    driver.find_one_by(CONFIG_METER).await?.click().await?;
    driver.wait_count(TAP_POINTS, 4).await?;
    driver.wait_count(TAP_POINT_ACTIVE, 1).await?;

    driver.press_nth(TAP_POINT_OTHER, 0).await?;
    driver.wait_count(TAP_POINT_ACTIVE, 2).await?;
    driver.close_menu().await?;
    driver.wait_count(TAP_POINTS, 0).await?;

    driver
        .wait_until(
            "the meter's tap button to name the added point",
            async || Ok(driver.find_one_by(CONFIG_METER).await?.text().await? != before),
        )
        .await?;

    const LAYOUT: &str = "[data-test='kind']";

    driver.wait_count(LAYOUT, 1).await?;

    let layout = driver.find_one_by(LAYOUT).await?.text().await?;
    ensure!(!layout.is_empty(), "the layout button names no answer");

    driver.choose("kind", "mono").await?;

    driver
        .wait_until("the layout button to name the new answer", async || {
            Ok(driver.find_one_by(LAYOUT).await?.text().await? != layout)
        })
        .await?;

    Ok(())
}

/// The meters page, and the two runs of answers that say what a level is read
/// against: how much room a mix is worked with under full scale, and where a
/// meter stops drawing anything at all.
pub(crate) const METERS_PAGE: &str = "meters";
/// The one button each of those rows answers with, and the list behind it.
const HEADROOM: &str = "[data-test='meters-headroom']";
const SILENCE: &str = "[data-test='meters-silence']";

/// Every meters row, which is the same widget the tap point above them is.
const METER_CHOOSERS: &str = "[data-test^='setting-meters-'] .sockel-button.livemix-value-select";

/// The answers a chooser puts in the menu it opens, and the one it is at.
const OPTIONS: &str = "[data-test='select-option']";
const OPTION_ACTIVE: &str = "[data-test='select-option'].livemix-active";
const OPTION_OTHER: &str = "[data-test='select-option']:not(.livemix-active)";

/// Any meter on the mixer behind the settings window. What is read off it is the
/// property the stylesheet cuts its ladder at.
const METER: &str = ".livemix-meter";

/// **The levels a meter is read against are settings, and every meter follows
/// them.**
#[tracing::instrument(skip_all)]
pub async fn the_levels_a_meter_is_read_against_are_settings(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver
        .wait_until("a meter to read", async || {
            Ok(!driver.find_all(By::Css(METER)).await?.is_empty())
        })
        .await?;

    let before = warn_stop(driver).await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, METERS_PAGE).await?;

    driver.wait_count(METER_CHOOSERS, 5).await?;
    driver.wait_count(OPTIONS, 0).await?;
    driver.snapshot("meters-page").await?;

    choose(driver, HEADROOM).await?;

    driver
        .wait_until("the meters to be banded at the new headroom", async || {
            Ok(warn_stop(driver).await? != before)
        })
        .await?;

    let banded = warn_stop(driver).await?;
    choose(driver, SILENCE).await?;

    driver
        .wait_until("the meters to be cut off at the new floor", async || {
            Ok(warn_stop(driver).await? != banded)
        })
        .await?;

    Ok(())
}

/// Open one chooser and take an answer that is not the one it is at.
async fn choose(driver: &TestDriver, button: &str) -> Result<()> {
    let before = driver.find_one_by(button).await?.text().await?;

    driver.find_one_by(button).await?.click().await?;

    driver.wait_count(OPTION_ACTIVE, 1).await?;
    driver.snapshot("meters-menu").await?;

    driver.press_nth(OPTION_OTHER, 0).await?;

    driver.wait_count(OPTIONS, 0).await?;

    driver
        .wait_until("the button to name what was just chosen", async || {
            Ok(driver.find_one_by(button).await?.text().await? != before)
        })
        .await
}

/// Where the ladder turns amber, as the meter itself carries it.
async fn warn_stop(driver: &TestDriver) -> Result<String> {
    let Some(meter) = driver.find_all(By::Css(METER)).await?.into_iter().next() else {
        bail!("no meter to read a headroom off");
    };

    meter.attr("style").await
}

/// **A menu answers Escape, and the arrows walk it.**
#[tracing::instrument(skip_all)]
pub async fn a_menu_answers_the_keyboard(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    const MENU: &str = "menu";
    const ROWS: &str = "menu [data-test='select-option']";

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SOLO_PAGE).await?;

    driver.wait_count(MENU, 0).await?;
    driver.press_nth(SOLO_TAP, 0).await?;
    driver.wait_count(MENU, 1).await?;

    let rows = driver.find_all(By::Css(ROWS)).await?;
    ensure!(rows.len() > 1, "a menu with one row cannot be walked");

    let showing = driver.find_all_texts(TAP_POINT_ACTIVE).await?;
    ensure!(showing.len() == 1, "the menu lit {} answers", showing.len());

    driver.press_key(Key::Down).await?;
    let first = driver.focused_choice().await?;

    driver.press_key(Key::Down).await?;
    let second = driver.focused_choice().await?;

    ensure!(
        first.is_some() && first != second,
        "the arrows did not walk the menu: {first:?} then {second:?}"
    );

    driver.press_key(Key::Up).await?;
    ensure!(
        driver.focused_choice().await? == first,
        "up did not undo down"
    );

    driver.press_key(Key::Escape).await?;
    driver.wait_count(MENU, 0).await?;

    driver.press_nth(SOLO_TAP, 0).await?;
    driver.wait_count(MENU, 1).await?;
    driver
        .wait_texts(TAP_POINT_ACTIVE, [showing[0].as_str()])
        .await?;

    Ok(())
}

/// **The desk can be read in daylight, and which desk it is is the session's.**
#[tracing::instrument(skip_all)]
pub async fn the_desk_can_be_read_in_daylight(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const THEME: &str = "[data-test='theme']";
    const DEFAULT: &str = "[data-choice='default']";
    const LIGHT: &str = "[data-choice='light']";
    const DARK: &str = "[data-choice='dark']";

    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-settings").await?;
    driver.choose(SETTINGS_TAB, APPEARANCE_PAGE).await?;

    let root = driver.find_one_by("html").await?;
    ensure!(
        root.attr("data-theme").await.unwrap_or_default().is_empty(),
        "the shipped desk is marked as something"
    );

    driver.press_nth(THEME, 0).await?;
    driver.press_nth(DARK, 0).await?;

    driver
        .wait_until("the root to be marked as the dark desk", async || {
            let root = driver.find_one_by("html").await?;
            Ok(root.attr("data-theme").await.unwrap_or_default() == "dark")
        })
        .await?;

    let dark = driver
        .find_one_by("toolbar")
        .await?
        .css("background-color")
        .await?;

    driver.press_nth(THEME, 0).await?;
    driver.press_nth(LIGHT, 0).await?;

    driver
        .wait_until("the root to be marked as the light desk", async || {
            let root = driver.find_one_by("html").await?;
            Ok(root.attr("data-theme").await.unwrap_or_default() == "light")
        })
        .await?;

    let light = driver
        .find_one_by("toolbar")
        .await?
        .css("background-color")
        .await?;

    ensure!(
        light != dark,
        "the ground did not move: {dark:?} either way"
    );

    driver.snapshot("desk-in-daylight").await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver
        .wait_until("the light desk to come back", async || {
            let root = driver.find_one_by("html").await?;
            Ok(root.attr("data-theme").await.unwrap_or_default() == "light")
        })
        .await?;

    driver.open_window("toolbar-settings").await?;
    driver.choose(SETTINGS_TAB, APPEARANCE_PAGE).await?;
    driver.press_nth(THEME, 0).await?;
    driver.press_nth(DARK, 0).await?;

    driver
        .wait_until("the root to be marked as the dark desk", async || {
            let root = driver.find_one_by("html").await?;
            Ok(root.attr("data-theme").await.unwrap_or_default() == "dark")
        })
        .await?;

    driver.press_nth(THEME, 0).await?;
    driver.press_nth(DEFAULT, 0).await?;

    driver
        .wait_until("the shipped desk to come back unmarked", async || {
            let root = driver.find_one_by("html").await?;
            Ok(root.attr("data-theme").await.unwrap_or_default().is_empty())
        })
        .await?;

    Ok(())
}

/// **Neither desk is one flat sheet.**
#[tracing::instrument(skip_all)]
pub async fn neither_desk_is_one_flat_sheet(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const WORKSPACE: &str = ".livemix-workspace-row";
    const PANEL: &str = ".livemix-window-panel";
    const TITLEBAR: &str = ".livemix-window-title";
    const CONTROL: &str = "strip [data-test='strip-menu']";
    const MENU: &str = "menu";
    const MENU_ROW: &str = "menu block";

    /// The first thing matching, which for a desk full of strips is as good as
    /// any: they are all drawn by the one component.
    async fn ground(driver: &mut TestDriver, name: &'static str) -> Result<String> {
        let all = driver.find_all(By::Css(name.to_owned())).await?;

        let Some(first) = all.first() else {
            bail!("nothing on the desk matches {name}");
        };

        first.css("background-color").await
    }

    async fn stands_clear(
        driver: &mut TestDriver,
        desk: &str,
        on: &'static str,
        it: &'static str,
    ) -> Result<()> {
        let under = ground(driver, on).await?;
        let over = ground(driver, it).await?;

        ensure!(
            under != over,
            "on the {desk} desk {it} is the same ground as the {on} it stands on: {under}"
        );

        Ok(())
    }

    async fn legible(driver: &mut TestDriver, desk: &str) -> Result<()> {
        stands_clear(driver, desk, WORKSPACE, PANEL).await?;
        stands_clear(driver, desk, PANEL, TITLEBAR).await?;
        stands_clear(driver, desk, PANEL, CONTROL).await?;

        driver.context_press_nth(CONTROL, 0).await?;
        driver.wait_count(MENU, 1).await?;

        stands_clear(driver, desk, PANEL, MENU).await?;
        stands_clear(driver, desk, MENU, MENU_ROW).await?;

        driver.close_menu().await?;
        Ok(())
    }

    driver.wait_page("page-mix").await?;

    driver.open_window("toolbar-settings").await?;
    driver.choose(SETTINGS_TAB, APPEARANCE_PAGE).await?;
    driver.choose("theme", "dark").await?;

    driver
        .wait_until("the root to be marked as the dark desk", async || {
            let root = driver.find_one_by("html").await?;
            Ok(root.attr("data-theme").await.unwrap_or_default() == "dark")
        })
        .await?;

    legible(driver, "dark").await?;

    driver.open_window("toolbar-settings").await?;
    driver.choose(SETTINGS_TAB, APPEARANCE_PAGE).await?;
    driver.choose("theme", "light").await?;

    driver
        .wait_until("the root to be marked as the light desk", async || {
            let root = driver.find_one_by("html").await?;
            Ok(root.attr("data-theme").await.unwrap_or_default() == "light")
        })
        .await?;

    legible(driver, "light").await?;

    Ok(())
}

/// The Address page, and the press that makes this machine a satellite.
pub(crate) const SERVER_PAGE: &str = "server";
const SATELLITE: &str = "[data-test='server-satellite']";
const SERVER_APPLY: &str = "[data-test='server-apply']";

/// **A satellite is a setting, and it waits for a restart like the address
/// does.**
#[tracing::instrument(skip_all)]
pub async fn a_satellite_is_stored_and_waits_for_a_restart(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SERVER_PAGE).await?;

    wait_pressed(driver, false).await?;
    driver.wait_count(SERVER_APPLY, 0).await?;

    driver.find_one_by(SATELLITE).await?.click().await?;

    wait_pressed(driver, true).await?;
    driver.wait_count(SERVER_APPLY, 1).await?;

    driver.find_one_by(SATELLITE).await?.click().await?;
    wait_pressed(driver, false).await?;
    driver.wait_count(SERVER_APPLY, 0).await?;

    Ok(())
}

/// Wait until the satellite press reads as pressed, or not.
async fn wait_pressed(driver: &TestDriver, expected: bool) -> Result<()> {
    driver
        .wait_until(
            format_args!("the satellite press to read {expected}"),
            async || {
                let button = driver.find_one_by(SATELLITE).await?;
                Ok(button.attr("aria-checked").await? == expected.to_string())
            },
        )
        .await
}

const HTTP_API: &str = "[data-test='server-http-api']";

/// **The HTTP API answers only while its switch is on**, at once and without
/// a restart, and its help mark opens the manual page that describes it.
#[tracing::instrument(skip_all)]
pub async fn the_http_api_answers_only_while_it_is_on(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SERVER_PAGE).await?;

    wait_http_api(driver, false, 404).await?;

    driver.find_one_by(HTTP_API).await?.click().await?;
    wait_http_api(driver, true, 200).await?;
    driver.wait_count(SERVER_APPLY, 0).await?;
    driver.snapshot("http-api-on").await?;

    driver
        .press_nth(
            "[data-test='setting-server-http-api'] .livemix-form-help-manual",
            0,
        )
        .await?;
    driver
        .wait_texts("[data-test='help-title']", ["Command line and HTTP API"])
        .await?;
    driver.press_nth("[data-test='help-close']", 0).await?;

    driver.find_one_by(HTTP_API).await?.click().await?;
    wait_http_api(driver, false, 404).await?;

    Ok(())
}

/// Wait until the HTTP API switch reads `pressed` and a request below `/api/`
/// made from the page answers `status`.
async fn wait_http_api(driver: &TestDriver, pressed: bool, status: u64) -> Result<()> {
    driver
        .wait_until(
            format_args!("the HTTP API to read {pressed} and answer {status}"),
            async || {
                let button = driver.find_one_by(HTTP_API).await?;

                if button.attr("aria-checked").await? != pressed.to_string() {
                    return Ok(false);
                }

                let answered = driver
                    .webdriver()
                    .execute(
                        "return fetch('/api/entities').then(response => response.status);",
                        Vec::new(),
                    )
                    .await?;

                Ok(answered.json().as_u64() == Some(status))
            },
        )
        .await
}

/// **What the settings pages look like in the dock they actually live in.**
#[tracing::instrument(skip_all)]
pub async fn every_settings_page_is_read_in_a_dock(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    /// The one page here with no test of its own in this file.
    const NETWORK_PAGE: &str = "network";

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;

    for (page, name) in [
        (AUDIO_PAGE, "dock-audio"),
        (NETWORK_PAGE, "dock-network"),
        (TRACKS_PAGE, "dock-tracks"),
        (METERS_PAGE, "dock-meters"),
    ] {
        driver.choose(SETTINGS_TAB, page).await?;
        driver.snapshot(name).await?;
    }

    Ok(())
}

/// The page list in each of its two shapes, and the press that changes which
/// one there is room for. Docked, the settings window is a fifth of the screen
/// and the list is one button; maximized, it stands open down the side.
const TAB_MENU: &str = "menu[data-test='settings-tab']";
const TAB_FOLDED: &str = "button[data-test='settings-tab']";
const MAXIMIZE: &str = "[data-window='settings'] [data-test='window-maximize']";

/// **The page list stands open where there is room for it and folds where there
/// is not**, and turns the page either way. See `DESIGN.md`, Choices.
#[tracing::instrument(skip_all)]
pub async fn the_settings_pages_stand_open_when_there_is_room(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;

    driver.wait_count(TAB_FOLDED, 1).await?;
    driver.wait_count(TAB_MENU, 0).await?;

    driver
        .wait_count("button.livemix-settings-page-select", 1)
        .await?;
    driver
        .wait_count("button.livemix-tab[data-test='settings-tab']", 0)
        .await?;
    let chooser = driver.find_one_by(TAB_FOLDED).await?;
    ensure!(chooser.css("display").await? == "flex");
    ensure!(chooser.css("font-weight").await? == "700");
    ensure!(chooser.attr("aria-haspopup").await? == "menu");
    chooser.send_keys("\u{e007}").await?;
    driver
        .wait_count(
            "button.livemix-settings-page-select.livemix-active[aria-expanded='true']",
            1,
        )
        .await?;
    driver
        .wait_count("[data-test='select-option']", ALL_PAGES.len())
        .await?;
    driver.close_menu().await?;
    driver
        .wait_count(
            "button.livemix-settings-page-select[aria-expanded='false']",
            1,
        )
        .await?;

    driver.press_nth(MAXIMIZE, 0).await?;

    driver.wait_count(TAB_MENU, 1).await?;
    driver.wait_count(TAB_FOLDED, 0).await?;
    driver.snapshot("settings-standing").await?;

    driver.choose(SETTINGS_TAB, TRACKS_PAGE).await?;
    driver
        .wait_count(
            &format!("[data-test='settings-tab'][data-choice='{TRACKS_PAGE}']"),
            1,
        )
        .await?;

    driver.press_nth(MAXIMIZE, 0).await?;

    driver.wait_count(TAB_FOLDED, 1).await?;
    driver.wait_count(TAB_MENU, 0).await?;

    Ok(())
}

/// The two docks a window is allowed to arrive in, and the reset that puts the
/// arrangement back to the one livemix ships.
const CENTER_DOCK: &str = ".livemix-window-dock-center";
const RIGHT_DOCK: &str = ".livemix-window-dock-right";
const LAYOUT_RESET: &str = "[data-test='layout-reset']";
const SETTINGS_FILE: &str = "[data-test='settings-file']";

/// Reset the arrangement the way somebody sitting there does: from File in the
/// band the settings window's chrome draws, which is where the command lives
/// now that it is no longer a button on the layout page.
async fn reset_layout(driver: &TestDriver, shot: Option<&str>) -> Result<()> {
    driver.find_one_by(SETTINGS_FILE).await?.click().await?;
    driver.wait_count(LAYOUT_RESET, 1).await?;

    if let Some(shot) = shot {
        driver.snapshot(shot).await?;
    }

    driver.find_one_by(LAYOUT_RESET).await?.click().await
}

/// **Every window opened from the menu arrives in the centre or on the right**,
/// as a tab of whatever is already there rather than as a box of its own under
/// it. Checked from the shipped arrangement, which is where somebody who has
/// just pressed Reset is.
#[tracing::instrument(skip_all)]
pub async fn an_opened_window_lands_in_the_centre_or_on_the_right(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    reset_layout(driver, None).await?;

    driver.wait_count("[data-window='settings']", 0).await?;

    for entry in [
        SETTINGS_ENTRY,
        "toolbar-inspector",
        "toolbar-logs",
        "toolbar-dsp-window",
        "toolbar-raw",
        "toolbar-routing",
        "toolbar-rules",
        "toolbar-tracks",
        "toolbar-controllers",
        "toolbar-midi",
        "toolbar-midi-monitor",
    ] {
        driver.open_window(entry).await?;
    }

    let center = driver
        .find_all(By::Css(format!("{CENTER_DOCK} > .livemix-window")))
        .await?
        .len();
    let right = driver
        .find_all(By::Css(format!("{RIGHT_DOCK} > .livemix-window")))
        .await?
        .len();
    let left = driver
        .find_all(By::Css(".livemix-window-dock-left > .livemix-window"))
        .await?
        .len();
    let floating = driver
        .find_all(By::Css(".livemix-window-floating"))
        .await?
        .len();

    ensure!(
        left == 0 && floating == 0,
        "{left} windows on the left and {floating} floating, from a shipped arrangement"
    );

    ensure!(
        center == 1 && right == 1,
        "the centre holds {center} boxes and the right {right}, where each should be one          box with the rest tabbed into it"
    );

    driver.snapshot("windows-landed").await?;

    Ok(())
}

/// **A reset gives back the arrangement livemix ships, not the one it was
/// asked to forget.** A window that has been moved says so and is left where it
/// was put ever after - which is right until the whole arrangement is thrown
/// away, and then it is the one thing that survives it.
#[tracing::instrument(skip_all)]
pub async fn a_reset_forgets_where_a_window_was_put(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const FLOAT: &str = "[data-window='settings'] [data-test='window-float']";
    const SETTINGS_WINDOW: &str = "[data-window='settings']";

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;

    driver.press_nth(FLOAT, 0).await?;
    driver.wait_count(".livemix-window-floating", 1).await?;

    reset_layout(driver, Some("settings-file-menu")).await?;
    driver.wait_count(SETTINGS_WINDOW, 0).await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.wait_count(SETTINGS_WINDOW, 1).await?;

    driver.wait_count(".livemix-window-floating", 0).await?;
    driver
        .wait_count(&format!("{RIGHT_DOCK} {SETTINGS_WINDOW}"), 1)
        .await?;

    Ok(())
}

/// The switches on the layout page that take an item off the toolbar, and
/// the two items themselves as the bar draws them.
const ITEM_CLOCK: &str = "[data-test='toolbar-item-clock']";
const ITEM_DSP: &str = "[data-test='toolbar-item-dsp']";
const BAR_CLOCK: &str = "[data-test='toolbar-clock']";
const BAR_DSP: &str = "[data-test='toolbar-dsp']";

/// The windows button, which is never a setting: see `components::Toolbar`.
const BAR_WINDOWS: &str = "[data-test='toolbar-windows']";

/// **What the toolbar shows is a setting, and the bar answers it at once.**
/// The bar is the one row every window is opened from, so an item switched off
/// has to go and the windows button has to stay - a bar that emptied itself of
/// the way back would be unusable rather than tidy.
#[tracing::instrument(skip_all)]
pub async fn the_toolbar_shows_what_the_appearance_page_says(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_count(BAR_CLOCK, 1).await?;
    driver.wait_count(BAR_DSP, 1).await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, APPEARANCE_PAGE).await?;

    driver.press_nth(ITEM_CLOCK, 0).await?;
    driver.wait_count(BAR_CLOCK, 0).await?;
    driver.wait_count(BAR_DSP, 1).await?;

    driver.press_nth(ITEM_DSP, 0).await?;
    driver.wait_count(BAR_DSP, 0).await?;
    driver.wait_count(BAR_WINDOWS, 1).await?;

    driver.snapshot("toolbar-narrowed").await?;

    driver.press_nth(ITEM_CLOCK, 0).await?;
    driver.press_nth(ITEM_DSP, 0).await?;

    driver.wait_count(BAR_CLOCK, 1).await?;
    driver.wait_count(BAR_DSP, 1).await?;

    Ok(())
}

/// A page as narrow as a phone held upright, which is narrower than either
/// browser will open a window, so the page itself is held to it instead.
const PHONE: f64 = 320.0;

/// Everything on the page's own top bar somebody can press or read.
const BAR_CONTROLS: &str = "toolbar button, toolbar input, toolbar toggle, toolbar [data-test]";

/// **At a phone-narrow page every control on the top bar stays on screen.**
/// The bar wraps onto further lines rather than running off the right edge,
/// where the page's own hidden overflow would leave the session and language
/// pickers unreachable.
#[tracing::instrument(skip_all)]
pub async fn the_toolbar_fits_a_phone_narrow_page(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let page = driver.find_one_by("html").await?;
    driver
        .set_style(&page, "width", &format!("{PHONE}px"))
        .await?;

    let body = driver.find_one_by("body").await?;
    let width = body.rect().await?.width;

    ensure!(
        (width - PHONE).abs() < 1.0,
        "the page came out {width}px wide when held to {PHONE}px, so the bar \
         was never actually squeezed"
    );

    let controls = driver.find_all(By::Css(BAR_CONTROLS)).await?;
    let mut seen = 0;

    for control in controls {
        let rect = control.rect().await?;

        if rect.width == 0.0 && rect.height == 0.0 {
            continue;
        }

        seen += 1;
        let test = control.attr("data-test").await?;

        ensure!(
            rect.x >= -0.5 && rect.x + rect.width <= width + 0.5,
            "toolbar control {test:?} runs {}..{} on a {width}px page",
            rect.x,
            rect.x + rect.width
        );
    }

    ensure!(seen > 0, "the toolbar showed no controls to measure");
    Ok(())
}

/// **At a phone-narrow page a window that would dock at the side opens
/// maximized over the mixer instead**, and closing it shows the mixer again.
/// A side dock and a usable mixer cannot both fit that wide, and a docked one
/// used to take the whole page and leave the mixer zero wide.
///
/// The arrangement is left as it was: widening the page puts the window back
/// in its dock, and narrowing it again maximizes it again, which is a phone
/// being turned on its side and back.
///
/// The page is held narrow by the width of `html` rather than of the browser,
/// as for the toolbar above; the workspace is laid out in the page, so it is
/// squeezed exactly as a real phone would squeeze it.
#[tracing::instrument(skip_all)]
pub async fn a_side_window_opens_maximized_on_a_phone_narrow_page(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const WINDOW: &str = "[data-window='settings']";
    const MIX: &str = "[data-window^='mix:']";
    const SIDE_DOCKS: &str = ".livemix-window-dock-left, .livemix-window-dock-right";

    driver.wait_page("page-mix").await?;

    let page = driver.find_one_by("html").await?;
    driver
        .set_style(&page, "width", &format!("{PHONE}px"))
        .await?;

    let width = driver.find_one_by("body").await?.rect().await?.width;

    ensure!(
        (width - PHONE).abs() < 1.0,
        "the page came out {width}px wide when held to {PHONE}px"
    );

    driver.open_window(SETTINGS_ENTRY).await?;
    driver
        .wait_count(&format!("{WINDOW}.livemix-window-maximized"), 1)
        .await?;
    driver.wait_count(SIDE_DOCKS, 0).await?;

    for (what, selector) in [
        ("the window", WINDOW.to_owned()),
        (
            "the close button",
            format!("{WINDOW} [data-test='window-close']"),
        ),
    ] {
        let rect = driver.find_one_by(selector.as_str()).await?.rect().await?;

        ensure!(
            rect.x >= -0.5 && rect.x + rect.width <= width + 0.5,
            "{what} runs {}..{} on a {width}px page",
            rect.x,
            rect.x + rect.width
        );
    }

    driver.set_style(&page, "width", "").await?;
    driver
        .wait_count(&format!("{RIGHT_DOCK} > .livemix-window{WINDOW}"), 1)
        .await?;
    driver.wait_count(".livemix-window-maximized", 0).await?;

    driver
        .set_style(&page, "width", &format!("{PHONE}px"))
        .await?;
    driver
        .wait_count(&format!("{WINDOW}.livemix-window-maximized"), 1)
        .await?;
    driver.wait_count(SIDE_DOCKS, 0).await?;

    driver.close_window(WINDOW).await?;
    driver.wait_count(WINDOW, 0).await?;
    driver.wait_count(".livemix-window-maximized", 0).await?;

    let mix = driver.find_one_by(MIX).await?.rect().await?;

    ensure!(
        mix.width >= width / 2.0,
        "the mixer came back {}px wide on a {width}px page",
        mix.width
    );

    Ok(())
}

/// **On a phone-narrow page a window opened from the menu comes to the
/// front**, even when it lives in the centre under a side window drawn
/// maximized over it: the side window is put away, and choosing it from the
/// menu again brings it back.
#[tracing::instrument(skip_all)]
pub async fn a_centre_window_opened_on_a_phone_narrow_page_comes_to_the_front(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const WINDOW: &str = "[data-window='settings']";
    const TRACKS: &str = "[data-window='tracks']";
    const TRACKS_ENTRY: &str = "toolbar-tracks";

    driver.wait_page("page-mix").await?;

    let page = driver.find_one_by("html").await?;
    driver
        .set_style(&page, "width", &format!("{PHONE}px"))
        .await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver
        .wait_count(&format!("{WINDOW}.livemix-window-maximized"), 1)
        .await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(TRACKS, 1).await?;
    driver
        .wait_count(&format!("{WINDOW}.livemix-window-behind"), 1)
        .await?;

    let tracks = driver.find_one_by(TRACKS).await?.rect().await?;

    ensure!(
        tracks.width > 0.0 && tracks.height > 0.0,
        "the tracks window came out {}x{}",
        tracks.width,
        tracks.height
    );

    driver.open_window(SETTINGS_ENTRY).await?;
    driver
        .wait_count(&format!("{WINDOW}.livemix-window-behind"), 0)
        .await?;
    driver
        .wait_count(&format!("{WINDOW}.livemix-window-maximized"), 1)
        .await?;

    driver.set_style(&page, "width", "").await?;
    Ok(())
}

/// The catalogue of keys and gestures: the whole list, one search field, and
/// the line that stands where nothing matches.
pub(crate) const SHORTCUTS_PAGE: &str = "shortcuts";
const SHORTCUTS_ROW: &str = "[data-test='shortcuts-row']";
const SHORTCUTS_GROUP: &str = "[data-test='shortcuts-group']";
const SHORTCUTS_SEARCH: &str = "[data-test='shortcuts-search']";
const SHORTCUTS_CLEAR: &str = "[data-test='shortcuts-search-clear']";
const SHORTCUTS_NONE: &str = "[data-test='shortcuts-none']";

/// How many groups the catalogue is divided into, and the fewest bindings a
/// page claiming to list every gesture can be showing. Written out rather than
/// read from `shortcuts::BINDINGS`: a count taken from the code under test
/// would agree with it however empty both were.
const SHORTCUTS_GROUPS: usize = 7;
const SHORTCUTS_LEAST: usize = 40;

/// How many bindings are asked for with `alt` held, all of them the piano
/// roll's. The word appears nowhere else on the page, in a reading or in a
/// group name, which is what makes it the search that proves the chords are
/// searched and not only the wording beside them.
const ALT_BINDINGS: usize = 4;

/// **Every gesture is written down in one place, and a search narrows it.**
/// The search crosses what a binding is asked for by as well as what it does:
/// `alt` is spelled in no reading, so a search for it that finds the roll's
/// four gestures found them through their chords.
#[tracing::instrument(skip_all)]
pub async fn every_gesture_is_listed_and_a_search_narrows_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SHORTCUTS_PAGE).await?;

    driver.wait_count(SHORTCUTS_GROUP, SHORTCUTS_GROUPS).await?;
    driver.wait_count(SHORTCUTS_NONE, 0).await?;

    let all = driver.find_all(By::Css(SHORTCUTS_ROW)).await?.len();

    ensure!(
        all >= SHORTCUTS_LEAST,
        "the catalogue lists {all} bindings, which is fewer than the \
         {SHORTCUTS_LEAST} a page claiming to hold every gesture has to show",
    );

    driver.snapshot("shortcuts").await?;

    driver
        .find_one_by(SHORTCUTS_SEARCH)
        .await?
        .send_keys("alt")
        .await?;

    driver.wait_count(SHORTCUTS_ROW, ALT_BINDINGS).await?;
    driver.wait_count(SHORTCUTS_GROUP, 1).await?;
    driver.wait_count(SHORTCUTS_NONE, 0).await?;

    driver.snapshot("shortcuts-narrowed").await?;

    let field = driver.find_one_by(SHORTCUTS_SEARCH).await?;
    field.clear().await?;
    field.send_keys("zzzznotagesturezzzz").await?;

    driver.wait_count(SHORTCUTS_ROW, 0).await?;
    driver.wait_count(SHORTCUTS_GROUP, 0).await?;
    driver.wait_count(SHORTCUTS_NONE, 1).await?;

    driver.press_nth(SHORTCUTS_CLEAR, 0).await?;

    driver.wait_count(SHORTCUTS_ROW, all).await?;
    driver.wait_count(SHORTCUTS_GROUP, SHORTCUTS_GROUPS).await?;

    Ok(())
}

/// The two icon-only presses standing side by side on a connection rule's row:
/// Reapply is a `<button>` and the on/off press is a `<toggle>`, both worn quiet.
/// They are the one place on the desk where the two skins are adjacent and carry
/// the same content, which is what makes them the pair to measure.
const ROW_BUTTON: &str = "[data-test='rule-reapply']";
const ROW_TOGGLE: &str = "[data-test='rule-enabled']";
const RULE_EDIT: &str = "[data-test='mix-edit']";
const RULE_ADD_INPUT: &str = "[data-test='add-input']";
const RULE_PORT_STRIPS: &str = "strip[data-target-type='port']";
const RULE_PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const RULE_WINDOW: &str = "[data-window^='rules:']";
const RULE_ADD: &str = "[data-test='rule-add']";
const CONTROLLERS_ENTRY: &str = "toolbar-controllers";
const CONTROLLER_ROW: &str = "[data-test='controller']";
const CONTROLLER_ADD: &str = "[data-test='controller-add']";

/// **A controller's own settings stand under a heading, as its connections
/// do.** Its name and colour are what every settings page opens with; what
/// follows them is the controller's, and is named as such.
#[tracing::instrument(skip_all)]
pub async fn a_controllers_settings_are_headed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const GEAR: &str = "[data-test='controller'] [data-test='controller-config']";
    const HEADINGS: &str = "[data-window='config'] h3.livemix-form-heading";

    driver.wait_page("page-mix").await?;
    driver.open_window(CONTROLLERS_ENTRY).await?;

    let row = driver.find_all(By::Css(CONTROLLER_ROW)).await?.len();
    driver.press_nth(CONTROLLER_ADD, 0).await?;
    driver.wait_count(CONTROLLER_ROW, row + 1).await?;

    driver.press_nth(GEAR, row).await?;
    driver
        .wait_texts(HEADINGS, ["Controller", "Connections"])
        .await?;

    Ok(())
}

/// **A press and a toggle beside it are the same size, glyph and text alike,
/// and a press holding nothing but a glyph is square.**
///
/// An `<icon>` claims the whole height of what it stands in, so a control's
/// vertical inset is what sizes its glyph - and a control with a stated height
/// and no inset hands its glyph the whole control. That is invisible until two
/// controls sized by different rules stand next to each other, which is why
/// this reads both boxes rather than looking at either alone. A press whose
/// content is one glyph is square for the same reason the glyph is inset: the
/// horizontal padding is what made it a rectangle in the first place.
#[tracing::instrument(skip_all)]
pub async fn a_press_and_a_toggle_beside_it_are_the_same_size(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(RULE_EDIT).await?.click().await?;
    driver.press_nth(RULE_ADD_INPUT, 0).await?;
    driver.wait_count(RULE_PORT_STRIPS, 1).await?;
    driver.find_one_by(RULE_EDIT).await?.click().await?;

    driver.strip_menu(RULE_PORT_MENU, 0, "rules").await?;
    driver.wait_count(RULE_WINDOW, 1).await?;
    driver.press_nth(RULE_ADD, 0).await?;
    driver.wait_count(ROW_BUTTON, 1).await?;

    driver.snapshot("rule-row-presses").await?;

    let button = driver.find_one_by(ROW_BUTTON).await?;
    let toggle = driver.find_one_by(ROW_TOGGLE).await?;

    let button_box = button.rect().await?;
    let toggle_box = toggle.rect().await?;

    let button_glyph = driver
        .find_one_by(By::Css(format!("{ROW_BUTTON} .sockel-button-icon > icon")))
        .await?
        .rect()
        .await?;

    let toggle_glyph = driver
        .find_one_by(By::Css(format!("{ROW_TOGGLE} > icon")))
        .await?
        .rect()
        .await?;

    ensure!(
        (button_glyph.height - toggle_glyph.height).abs() <= 1.0,
        "the button's glyph is {:.1}px against the toggle's {:.1}px, standing in the same row",
        button_glyph.height,
        toggle_glyph.height
    );

    ensure!(
        (button_box.height - toggle_box.height).abs() <= 1.0,
        "the button is {:.1}px tall against the toggle's {:.1}px",
        button_box.height,
        toggle_box.height
    );

    let button_font = driver.computed(&button, "", "font-size").await?;
    let toggle_font = driver.computed(&toggle, "", "font-size").await?;

    ensure!(
        button_font == toggle_font,
        "the button reads at {button_font} against the toggle's {toggle_font}"
    );

    let text = button_font.trim_end_matches("px").parse::<f64>()?;

    for (what, control, glyph) in [
        ("button", button_box, button_glyph),
        ("toggle", toggle_box, toggle_glyph),
    ] {
        ensure!(
            (control.width - control.height).abs() <= 1.0,
            "the {what} holds one glyph and is {:.1}x{:.1}, which is a rectangle",
            control.width,
            control.height
        );

        ensure!(
            (glyph.height - text).abs() <= 1.0,
            "the {what}'s glyph is {:.1}px where its text reads at {text}px -- a glyph \
             sized by the box it stands in rather than by the words beside it is one \
             that stops agreeing with the control next to it",
            glyph.height
        );
    }

    Ok(())
}

/// **A controller's colour is chosen in its settings, and its row wears the
/// answer.** The row's gear opens the settings, whose colour editor rolls a
/// colour onto the controller, and clearing gives back the colour it would
/// have had anyway. A controller carries a band and the colour its name is
/// written in, so the editor stands both up -- which is what tells it apart
/// from a mixer's, where only the band is chosen.
#[tracing::instrument(skip_all)]
pub async fn a_controllers_colour_is_chosen_in_its_settings(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const GEAR: &str = "[data-test='controller'] [data-test='controller-config']";
    const TRIGGER: &str = "[data-window='config'] [data-test='colour-select']";
    const DOT: &str = "[data-test='controller'] .livemix-controller-dot";
    const FIELD: &str = "menu .livemix-segmented input[type='color']";

    driver.wait_page("page-mix").await?;
    driver.open_window(CONTROLLERS_ENTRY).await?;

    // The row this test makes is appended, so it is the one at the end. Every
    // read below is of that row and not of whatever the fixture already had.
    let row = driver.find_all(By::Css(CONTROLLER_ROW)).await?.len();
    driver.press_nth(CONTROLLER_ADD, 0).await?;
    driver.wait_count(CONTROLLER_ROW, row + 1).await?;
    driver.wait_count(DOT, row + 1).await?;

    // What the desk chose for it, which is what clearing has to give back.
    let seeded = driver
        .find_nth(By::Css(DOT), row)
        .await?
        .css("background-color")
        .await?;

    driver.press_nth(GEAR, row).await?;
    driver.wait_count(TRIGGER, 1).await?;
    driver.press_nth(TRIGGER, 0).await?;

    // A controller wears a band and a name, so the editor stands both up.
    driver.wait_count(FIELD, 2).await?;

    driver
        .press_nth("menu [data-test='colour-roll']", 0)
        .await?;

    driver
        .wait_until("the row to leave the colour the desk chose", async || {
            let dot = driver.find_nth(By::Css(DOT), row).await?;
            Ok(dot.css("background-color").await? != seeded)
        })
        .await?;

    driver
        .press_nth("menu [data-test='colour-clear-all']", 0)
        .await?;

    driver
        .wait_until(
            "the row to go back to the colour it would have had",
            async || {
                let dot = driver.find_nth(By::Css(DOT), row).await?;
                Ok(dot.css("background-color").await? == seeded)
            },
        )
        .await?;

    driver.close_menu().await?;

    Ok(())
}

/// **The rail offers exactly the pages the suite believes in, and no others.**
///
/// Eight modules reach a settings page by its key, and a key is a bare string
/// on their side: nothing they can write will fail to compile when the
/// frontend renames one. What broke once was a rename with the suite left
/// behind; what this holds is the other direction too, since an exact set
/// notices a page ARRIVING that no test knows about as readily as one leaving.
///
/// The count is already pinned next door, in
/// [`the_settings_pages_stand_open_when_there_is_room`], which asserts twelve
/// options. Twelve is what stayed true through the rename that broke eleven
/// presses, which is why this asks WHICH rather than how many.
#[tracing::instrument(skip_all)]
pub async fn the_rail_offers_exactly_the_pages_the_suite_presses(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.open_choices(SETTINGS_TAB).await?;

    let mut offered = driver
        .find_all_attrs("[data-test='select-option']", "data-choice")
        .await?;

    let mut believed = ALL_PAGES.map(str::to_owned).to_vec();

    // Compared as sets: the rail's order is a matter of taste and every one of
    // those eight modules presses by key rather than by place, so a reshuffle
    // is not something to fail over. Arriving and leaving are.
    offered.sort();
    believed.sort();

    let missing = believed
        .iter()
        .filter(|page| !offered.contains(page))
        .cloned()
        .collect::<Vec<_>>();

    let unknown = offered
        .iter()
        .filter(|page| !believed.contains(page))
        .cloned()
        .collect::<Vec<_>>();

    ensure!(
        missing.is_empty() && unknown.is_empty(),
        "the rail and the suite disagree about the pages: \
         the suite presses {missing:?}, which the rail does not offer, \
         and the rail offers {unknown:?}, which no test here knows about"
    );

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn server_port_modes_are_distinct_and_keep_bind_semantics(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const AUTO: &str = "[data-test='server-port-auto']";
    const FIXED: &str = "[data-test='server-port-fixed']";
    const VALUE: &str = "[data-test='server-port-value']";
    const DEC: &str = "[data-test='server-port-value-dec']";
    const INC: &str = "[data-test='server-port-value-inc']";
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SERVER_PAGE).await?;
    driver
        .wait_count(&format!("{AUTO}[aria-pressed='true']"), 1)
        .await?;
    ensure!(driver.find_one_by(VALUE).await?.value().await? == "8140");
    driver.wait_count("[data-test='server-unset']", 1).await?;
    let panel = driver.find_one_by(".livemix-window-dock-center:has([data-window='settings']), .livemix-window-dock-right:has([data-window='settings'])").await?;
    for (width, size) in [("704px", "wide"), ("320px", "narrow")] {
        driver
            .set_style(&panel, "flex", &format!("0 0 {width}"))
            .await?;
        driver.set_style(&panel, "width", width).await?;
        for (selected, other, mode) in [(AUTO, FIXED, "auto"), (FIXED, AUTO, "fixed")] {
            driver.press_nth(selected, 0).await?;
            driver
                .wait_count(
                    &format!("{selected}.livemix-active[aria-pressed='true']"),
                    1,
                )
                .await?;
            driver
                .wait_count(
                    &format!("{other}:not(.livemix-active)[aria-pressed='false']"),
                    1,
                )
                .await?;
            driver
                .wait_count(&format!("{selected} icon[name='check']"), 1)
                .await?;
            let button = driver.find_one_by(selected).await?;
            let inactive = driver.find_one_by(other).await?;
            button.scroll_into_view().await?;
            let bounds = panel.rect().await?;
            for selector in [AUTO, FIXED, VALUE, DEC, INC] {
                let rect = driver.find_one_by(selector).await?.rect().await?;
                ensure!(
                    rect.x >= bounds.x && rect.x + rect.width <= bounds.x + bounds.width,
                    "{selector} escapes {size} panel: {}..{} outside {}..{}",
                    rect.x,
                    rect.x + rect.width,
                    bounds.x,
                    bounds.x + bounds.width
                );
            }
            ensure!(
                button.css("background-color").await? != inactive.css("background-color").await?
            );
            button.hover().await?;
            driver
                .snapshot(&format!("server-port-{size}-{mode}-hover"))
                .await?;
            button.focus().await?;
            driver.press_key(Key::Tab).await?;
            button.focus().await?;
            driver
                .wait_count(&format!("{selected}:focus-visible"), 1)
                .await?;
            driver
                .snapshot(&format!("server-port-{size}-{mode}-focus"))
                .await?;
            driver.set_class(&button, "livemix-disabled", true).await?;
            driver
                .snapshot(&format!("server-port-{size}-{mode}-disabled-style"))
                .await?;
            driver.set_class(&button, "livemix-disabled", false).await?;
        }
    }
    driver.press_nth(AUTO, 0).await?;
    driver
        .wait_count(&format!("{AUTO}[aria-pressed='true']"), 1)
        .await?;
    let field = driver.find_one_by(VALUE).await?;
    field.clear().await?;
    field.send_keys("8157\u{e007}").await?;
    ensure!(
        field.value().await? == "8157",
        "typed port value: {}",
        field.value().await?
    );
    let typed = api::Bind {
        port: 8157,
        ..api::Bind::local()
    };
    driver
        .wait_until("the typed port to be saved", async || {
            Ok(saved_bind(session).await? == Some(typed.clone()))
        })
        .await?;
    driver
        .wait_count(&format!("{FIXED}[aria-pressed='true']"), 1)
        .await?;
    driver.wait_count(SERVER_APPLY, 1).await?;
    driver.reload().await?;
    driver
        .wait_count(&format!("{FIXED}[aria-pressed='true']"), 1)
        .await?;
    ensure!(driver.find_one_by(VALUE).await?.value().await? == "8157");
    driver
        .find_one_by(AUTO)
        .await?
        .send_keys("\u{e007}")
        .await?;
    driver
        .wait_count(&format!("{AUTO}[aria-pressed='true']"), 1)
        .await?;
    ensure!(driver.find_one_by(VALUE).await?.value().await? == "8140");
    driver
        .find_one_by("[data-test='setting-server-address'] > label")
        .await?
        .double_click()
        .await?;
    driver.wait_count("[data-test='server-unset']", 1).await?;
    driver.wait_count(SERVER_APPLY, 0).await?;
    driver
        .wait_until("the cleared address to be saved", async || {
            Ok(saved_bind(session).await?.is_none())
        })
        .await?;
    Ok(())
}

/// **A number's presses stop at its range.** Plus is disabled at the top of
/// the range and minus at the bottom, rather than clamping onto the bound;
/// a press inside the range steps by one and is saved at once.
#[tracing::instrument(skip_all)]
pub async fn a_number_press_stops_at_the_range(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const VALUE: &str = "[data-test='server-port-value']";
    const DEC: &str = "[data-test='server-port-value-dec']";
    const INC: &str = "[data-test='server-port-value-inc']";

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, SERVER_PAGE).await?;
    driver.wait_count(VALUE, 1).await?;
    driver.wait_count(&format!("{DEC}:disabled"), 0).await?;
    driver.wait_count(&format!("{INC}:disabled"), 0).await?;

    let field = driver.find_one_by(VALUE).await?;
    field.clear().await?;
    field.send_keys("65535\u{e007}").await?;

    let saved = async |port: u16| -> Result<bool> {
        Ok(saved_bind(session)
            .await?
            .is_some_and(|bind| bind.port == port))
    };

    driver
        .wait_until("the top port to be saved", async || saved(65535).await)
        .await?;
    driver.wait_count(&format!("{INC}:disabled"), 1).await?;
    driver.wait_count(&format!("{DEC}:disabled"), 0).await?;

    driver.press_nth(DEC, 0).await?;
    driver
        .wait_until("the stepped port to be saved", async || saved(65534).await)
        .await?;
    ensure!(driver.find_one_by(VALUE).await?.value().await? == "65534");
    driver.wait_count(&format!("{INC}:disabled"), 0).await?;

    let field = driver.find_one_by(VALUE).await?;
    field.clear().await?;
    field.send_keys("2\u{e007}").await?;
    driver
        .wait_until("the low port to be saved", async || saved(2).await)
        .await?;
    driver.wait_count(&format!("{DEC}:disabled"), 0).await?;

    driver.press_nth(DEC, 0).await?;
    driver
        .wait_until("the bottom port to be saved", async || saved(1).await)
        .await?;
    driver.wait_count(&format!("{DEC}:disabled"), 1).await?;

    let field = driver.find_one_by(VALUE).await?;
    field.send_keys("\u{e013}").await?;
    driver
        .wait_until("the arrow key to step the port", async || saved(2).await)
        .await?;
    ensure!(driver.find_one_by(VALUE).await?.value().await? == "2");

    driver.press_nth(INC, 0).await?;
    driver
        .wait_until("the raised port to be saved", async || saved(3).await)
        .await?;

    let field = driver.find_one_by(VALUE).await?;
    field.clear().await?;
    field.send_keys("70000\u{e007}").await?;
    driver
        .wait_count(&format!("{VALUE}.livemix-invalid"), 1)
        .await?;
    ensure!(saved(3).await?, "a port out of range was saved");

    Ok(())
}

/// The server address the desk has saved, which a test desk never moves to.
async fn saved_bind(session: &Session) -> Result<Option<api::Bind>> {
    Ok(session
        .db()
        .server_config()
        .await?
        .and_then(|config| config.bind))
}

/// **A text field in a form rings while it has focus.** The form's soft field
/// look drops the field's own ring, and once outweighed the focus rule, so a
/// focused field in every settings form looked exactly like an idle one.
#[tracing::instrument(skip_all)]
pub async fn a_focused_form_field_is_ringed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PORT: &str = "[data-test='peers-udp-port']";

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, NETWORK_PAGE).await?;
    driver.press_nth("[data-test='peers-udp']", 0).await?;
    driver.wait_count(&format!("{PORT}:disabled"), 0).await?;

    let field = driver.find_one_by(PORT).await?;
    let idle = driver.computed(&field, "", "box-shadow").await?;

    ensure!(
        idle == "none",
        "an idle form field draws {idle:?}, not no ring"
    );

    field.focus().await?;

    driver
        .wait_until("the focused form field to draw its ring", async || {
            let ring = driver.computed(&field, "", "box-shadow").await?;
            Ok(ring != "none" && ring.contains("inset"))
        })
        .await?;

    Ok(())
}

/// **The network page's fields all reach the same right edge**, docked and
/// wide: the UDP address and port are as wide as the jitter buffer below them.
#[tracing::instrument(skip_all)]
pub async fn the_network_fields_share_a_right_edge(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const FIELDS: [&str; 3] = ["peers-udp-host", "peers-udp-port-inc", "peers-jitter"];

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.choose(SETTINGS_TAB, NETWORK_PAGE).await?;
    driver.press_nth("[data-test='peers-udp']", 0).await?;
    driver
        .wait_count("[data-test='peers-udp-host']:disabled", 0)
        .await?;

    let panel = driver
        .find_one_by(
            ".livemix-window-dock-center:has([data-window='settings']), \
             .livemix-window-dock-right:has([data-window='settings'])",
        )
        .await?;

    for (width, size) in [(None, "docked"), (Some("704px"), "wide")] {
        if let Some(width) = width {
            driver
                .set_style(&panel, "flex", &format!("0 0 {width}"))
                .await?;
            driver.set_style(&panel, "width", width).await?;
        }

        driver.snapshot(&format!("network-fields-{size}")).await?;

        let mut edges = Vec::new();

        for field in FIELDS {
            let rect = driver
                .find_one_by(&format!("[data-test='{field}']"))
                .await?
                .rect()
                .await?;
            edges.push((field, rect.x + rect.width));
        }

        let right = edges.iter().map(|(_, edge)| *edge).fold(f64::MIN, f64::max);

        ensure!(
            edges.iter().all(|(_, edge)| right - edge <= 1.0),
            "the {size} network fields stop at different edges: {edges:?}"
        );
    }

    Ok(())
}

/// Wait for every one of `items` to fit inside `menu`, and say which did not
/// if they never do.
///
/// An open menu is placed again whenever it re-renders after its size
/// changed, which the inline width this test forces on it does, and any server
/// event can be the re-render. A menu that moved while its contents were
/// measured is therefore measured again rather than read against edges it has
/// already left.
async fn menu_holds(
    driver: &TestDriver,
    menu: &TestElement,
    items: &[TestElement],
    what: &str,
) -> Result<()> {
    let mut trouble = None;

    let held = driver
        .wait_until(
            format!("the {what} menu to hold what it offers"),
            async || {
                trouble = menu_trouble(menu, items).await?;
                Ok(trouble.is_none())
            },
        )
        .await;

    if let Some(trouble) = trouble {
        bail!("in the {what} menu, {trouble}");
    }

    held
}

/// What keeps `items` from fitting `menu`, if anything: one that reaches past
/// the menu's edges or has more to show than room for, or the menu moving
/// while they were measured.
async fn menu_trouble(menu: &TestElement, items: &[TestElement]) -> Result<Option<String>> {
    let bounds = menu.rect().await?;

    for item in items {
        let rect = item.rect().await?;
        let visible = item.prop("clientWidth").await?.parse::<f64>()?;
        let content = item.prop("scrollWidth").await?.parse::<f64>()?;

        if rect.x < bounds.x
            || rect.x + rect.width > bounds.x + bounds.width + 1.0
            || content > visible + 1.0
        {
            return Ok(Some(format!(
                "{:?} needs horizontal room outside the menu: {rect:?} \
                 showing {visible} of {content} inside {bounds:?}",
                item.text().await?
            )));
        }
    }

    let after = menu.rect().await?;

    if (after.x, after.width) != (bounds.x, bounds.width) {
        return Ok(Some(format!(
            "the menu moved while measured, from {bounds:?} to {after:?}"
        )));
    }

    Ok(None)
}

#[tracing::instrument(skip_all)]
pub async fn address_choices_keep_selection_separate_from_custom_input(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    let panel = driver.find_one_by(".livemix-window-dock-center:has([data-window='settings']), .livemix-window-dock-right:has([data-window='settings'])").await?;
    for (page, host) in [
        (SERVER_PAGE, "server-host"),
        (NETWORK_PAGE, "peers-udp-host"),
    ] {
        driver.choose(SETTINGS_TAB, page).await?;
        if page == NETWORK_PAGE {
            driver
                .wait_count("[data-test='peers-udp-host']:disabled", 1)
                .await?;
            driver.snapshot("address-udp-disabled-entry").await?;
            driver.press_nth("[data-test='peers-udp']", 0).await?;
        }
        for (width, size) in [("704px", "wide"), ("320px", "narrow")] {
            driver
                .set_style(&panel, "flex", &format!("0 0 {width}"))
                .await?;
            driver.set_style(&panel, "width", width).await?;
            driver
                .press_nth(&format!("[data-test='{host}']"), 0)
                .await?;
            let menu = driver
                .find_one_by(&format!("menu:has([data-test='{host}-menu'])"))
                .await?;
            driver.set_style(&menu, "max-width", width).await?;
            let rows = driver
                .find_all(By::Css(format!("[data-test='{host}-row']")))
                .await?;
            let mut items = Vec::new();
            let mut long = None;
            for row in rows {
                let found = row.find_all(By::Css("span")).await?;
                ensure!(found.len() == 2);
                if found[1].text().await?.replace(char::is_whitespace, "") == LONG_ADDRESS {
                    long = Some(items.len() + 1);
                }
                items.push(row);
                items.extend(found);
            }
            let cells = long
                .and_then(|at| items.get(at..at + 2))
                .with_context(|| format!("the {host} menu offers no {LONG_ADDRESS} row"))?;
            let spill = driver.overflowing(&menu).await?;
            ensure!(spill.is_empty(), "{host} {size} menu overflows: {spill:?}");
            menu_holds(driver, &menu, &items, &format!("{host} {size}")).await?;
            ensure!(!cells[0].text().await?.trim().is_empty());
            let wrapped = cells[1].rect().await?.height > cells[0].rect().await?.height * 1.5;
            ensure!(
                wrapped == (size == "narrow"),
                "long address wraps only when narrow; {host} {size} wrapped: {wrapped}"
            );
            driver
                .snapshot(&format!("{host}-{size}-long-address"))
                .await?;

            let custom = format!("[data-test='{host}-custom-choice']");
            let selected_row = format!("[data-test='{host}-row'][aria-pressed='true']");
            driver.wait_count(&selected_row, 1).await?;
            driver.snapshot(&format!("{host}-{size}-known")).await?;
            let known = driver.find_one_by(&selected_row).await?;
            known.hover().await?;
            known.focus().await?;
            driver.press_key(Key::Tab).await?;
            known.focus().await?;
            driver
                .snapshot(&format!("{host}-{size}-known-focus"))
                .await?;
            driver.set_class(&known, "livemix-disabled", true).await?;
            driver
                .snapshot(&format!("{host}-{size}-known-disabled-style"))
                .await?;
            driver.set_class(&known, "livemix-disabled", false).await?;
            driver.press_nth(&custom, 0).await?;
            driver.wait_count(&selected_row, 0).await?;
            driver
                .wait_count(&format!("{custom}.livemix-active[aria-pressed='true']"), 1)
                .await?;
            let button = driver.find_one_by(&custom).await?;
            let field = driver
                .find_one_by(&format!("[data-test='{host}-custom']"))
                .await?;
            ensure!(button.css("background-color").await? != field.css("background-color").await?);
            button.hover().await?;
            driver
                .snapshot(&format!("{host}-{size}-custom-hover"))
                .await?;
            button.focus().await?;
            driver.press_key(Key::Tab).await?;
            button.focus().await?;
            driver
                .wait_count(&format!("{custom}:focus-visible"), 1)
                .await?;
            driver
                .snapshot(&format!("{host}-{size}-custom-focus"))
                .await?;
            driver.set_class(&button, "livemix-disabled", true).await?;
            driver
                .snapshot(&format!("{host}-{size}-custom-disabled-style"))
                .await?;
            driver.set_class(&button, "livemix-disabled", false).await?;
            menu_holds(driver, &menu, &[button, field], &format!("{host} {size}")).await?;
            let offered = format!("[data-test='{host}-row']");
            driver.find_nth(&offered, 0).await?.focus().await?;
            driver.press_key(Key::Enter).await?;
            driver
                .wait_count(&format!("[data-test='{host}-menu']"), 0)
                .await?;
            ensure!(
                driver
                    .find_one_by(&format!("[data-test='{host}']"))
                    .await?
                    .text()
                    .await?
                    .contains(api::Bind::LOOPBACK)
            );
        }
        if page == SERVER_PAGE {
            driver
                .wait_until("the selected local address to be saved", async || {
                    Ok(saved_bind(session).await? == Some(api::Bind::local()))
                })
                .await?;
        }
    }
    Ok(())
}

/// **Every settings page stands its controls on one edge.** Each page's label
/// column was once as wide as its own longest label, so turning from Audio to
/// Appearance moved every control sideways. The pages are read with room to
/// stand wide, since a narrow form puts its labels above the controls and has
/// no column to compare.
#[tracing::instrument(skip_all)]
pub async fn every_settings_page_shares_one_label_column(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const FORM: &str = ".livemix-settings-page .livemix-form";

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.press_nth(MAXIMIZE, 0).await?;
    driver.wait_count(TAB_MENU, 1).await?;

    let mut columns = Vec::new();

    for page in [METERS_PAGE, AUDIO_PAGE, NETWORK_PAGE, APPEARANCE_PAGE] {
        driver.choose(SETTINGS_TAB, page).await?;
        driver
            .wait_count(
                &format!("[data-test='settings-tab'][data-choice='{page}']"),
                1,
            )
            .await?;

        let form = driver.find_first(By::Css(FORM)).await?;
        let template = driver.computed(&form, "", "grid-template-columns").await?;
        let label = template
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned();
        columns.push((page, label));
    }

    let (first, width) = &columns[0];

    for (page, other) in &columns[1..] {
        ensure!(
            other == width,
            "the {page} page's labels are {other} wide against {first}'s {width}"
        );
    }

    Ok(())
}
