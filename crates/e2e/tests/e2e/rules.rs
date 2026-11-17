//! What a livemix port *asks* to be wired to, as opposed to what it is wired to
//! now.

use e2e::TestDriver;
use e2e::prelude::*;

/// The mixer's Edit toggle, and the press that makes a port while it is
/// unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const ADD_OUTPUT: &str = "[data-test='add-output']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";

/// The strip's own menu, and the row of it that opens the rules behind its
/// links.
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";

/// The rules window, and the three presses one rule carries: add another,
/// wire it again, and take it away. A channel gets a section of its own, so a
/// stereo port - which is what a channel added to the desk is - draws two of
/// everything a section carries.
const RULES_WINDOW: &str = "[data-window^='rules:']";
const RULES_WINDOW_ALL: &str = "[data-window='rules']";
const RULES_FILTER: &str = "[data-test='rules-filter']";
const RULE_ADD: &str = "[data-test='rule-add']";
const RULE_INPUT: &str = "[data-test='rule-input']";
const RULE_REAPPLY: &str = "[data-test='rule-reapply']";
const RULE_REMOVE: &str = "[data-test='rule-remove']";
const RULE_NO_MATCHES: &str = "[data-test='rule-no-matches']";

/// The press on a rule's line that opens what the rule reaches under it, and
/// that opened detail.
const RULE_DETAIL: &str = "[data-test='rule-detail']";
const RULE_MATCHES: &str = "[data-test='rule-matches']";

/// One device in the tree of what a rule reaches, and the press that folds it
/// open. The tree stands inside a window that is mostly rules, so it arrives
/// folded and says so on the press.
const INSPECTOR_ROW: &str = ".livemix-rules-matches [data-test='inspector-open']";

/// The press beside a narrowed row that widens it back to the whole Inspector,
/// and the window that opens.
const INSPECTOR_WHOLE: &str = ".livemix-rules-matches [data-test='inspector-whole']";
const INSPECTOR_WINDOW: &str = "[data-window='inspector']";
const INSPECTOR_REVEALED: &str =
    "[data-window='inspector'] [data-test='inspector-open'].livemix-revealed";

/// The device run on the source axis of the routing matrix, and the row of its
/// line menu that opens the rules reaching that device.
const FROM_DEVICE_MENU: &str = "[data-test='routing-line'][data-axis='from'][data-kind='device'] \
     [data-test='routing-line-menu']";
const LINE_RULES: &str = "[data-test='routing-line-rules']";

/// The rules window narrowed to one device, and the bar that says so.
const RULES_WINDOW_DEVICE: &str = "[data-window^='rules:device:']";
const RULES_SHOWING_BAR: &str = "[data-test='rules-showing-bar']";
const RULES_SHOWING_CLEAR: &str = "[data-test='rules-showing-clear']";

/// Where a request that was refused would be reported: the toolbar grows a
/// warning beside the connection reading. Nothing else on the page says a press
/// went nowhere, which is exactly what makes it worth asserting on.
const ERRORS: &str = "toolbar icon[name='exclamation-triangle'].livemix-danger";

/// Open the rules of the one input port on the desk, having made it.
async fn open_rules(driver: &TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(PORT_MENU, 0, "rules").await?;
    driver.wait_count(RULES_WINDOW, 1).await?;
    Ok(())
}

/// A rule can be asked for again, which is a press worth having because a link
/// the daemon refused looks exactly like one that was made: livemix asks, hears
/// nothing back, and goes on believing the rule is wired. Nothing else gives up
/// that belief - deleting the rule and writing it out again was the only way to
/// say otherwise, which is what this replaces.
///
/// The second half takes the server down under a press, because the check that
/// no error is showing had never once been able to go red.
#[tracing::instrument(skip_all)]
pub async fn a_rule_can_be_asked_for_again(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_rules(driver).await?;

    driver.wait_count(RULES_FILTER, 2).await?;
    driver.wait_count(RULE_ADD, 2).await?;
    driver.wait_count(RULE_REAPPLY, 0).await?;

    driver.press_nth(RULE_ADD, 0).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    driver.wait_count(RULE_REAPPLY, 1).await?;
    driver.press_nth(RULE_REAPPLY, 0).await?;

    driver.wait_count(RULE_INPUT, 1).await?;
    driver.wait_count(ERRORS, 0).await?;

    session.stop_server().await?;
    driver.press_nth(RULE_REAPPLY, 0).await?;
    driver.wait_count(ERRORS, 1).await?;
    session.start_server().await?;

    driver.press_nth(ERRORS, 0).await?;
    driver.wait_count(ERRORS, 0).await?;

    driver.reload().await?;
    driver.wait_count(RULES_WINDOW, 1).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    driver.press_nth(RULE_REMOVE, 0).await?;
    driver.wait_count(RULE_INPUT, 0).await?;
    Ok(())
}

/// **The Inspector's "show the whole thing" press is reached by keyboard too.**
/// Focusing it and pressing Enter opens the full Inspector on that port, the
/// same window a click on it opens - shown by that port's own row arriving
/// revealed in it.
#[tracing::instrument(skip_all)]
pub async fn pressing_enter_on_inspector_whole_opens_it_same_as_a_click(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_rules(driver).await?;

    driver.wait_count(RULE_ADD, 2).await?;
    driver.press_nth(RULE_ADD, 0).await?;
    driver.wait_count(RULE_INPUT, 1).await?;
    driver.press_nth(RULE_DETAIL, 0).await?;
    driver.wait_count(RULE_NO_MATCHES, 1).await?;

    let input = driver.find_one_by(RULE_INPUT).await?;
    input.click().await?;
    input.clear().await?;
    input.send_keys("true\n").await?;

    driver.wait_count(RULE_NO_MATCHES, 0).await?;

    let whole = driver.find_first(By::Css(INSPECTOR_WHOLE)).await?;

    ensure!(
        whole.attr("tabindex").await? == "0",
        "inspector-whole must be focusable"
    );
    ensure!(
        whole.attr("role").await? == "button",
        "inspector-whole must say what it is"
    );

    whole.focus().await?;
    driver.press_key(Key::Enter).await?;

    driver.wait_count(INSPECTOR_WINDOW, 1).await?;
    driver.wait_count(INSPECTOR_REVEALED, 1).await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn a_dormant_midi_rule_keeps_its_name_when_the_audio_width_changes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MIDI: &str = "[data-test='config-midi-enabled']";
    const MIDI_RULE: &str = ".livemix-rules-page > .livemix-rules-section:last-child";

    open_rules(driver).await?;
    // A right-channel audio rule must be retired on narrowing, not mistaken
    // for the MIDI rule moving into its former channel index.
    driver.press_nth(RULE_ADD, 1).await?;
    driver.wait_count(RULE_INPUT, 1).await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.press_nth(MIDI, 0).await?;
    driver
        .wait_count(&format!("{MIDI}[aria-pressed='true']"), 1)
        .await?;
    driver.windows_run("toolbar-mixers", "mixers-open").await?;
    driver.strip_menu(PORT_MENU, 0, "rules").await?;
    driver.wait_count(RULE_ADD, 3).await?;
    driver.press_nth(RULE_ADD, 2).await?;
    driver.wait_count(RULE_INPUT, 2).await?;
    let input = driver
        .find_all(By::Css(RULE_INPUT))
        .await?
        .pop()
        .context("no MIDI rule")?;
    input.clear().await?;
    input.send_keys("true\n").await?;
    driver
        .wait_until("the MIDI rule to be stored", async || {
            Ok(driver
                .find_one_by(&format!("{MIDI_RULE} {RULE_INPUT}"))
                .await?
                .prop("value")
                .await?
                == "true")
        })
        .await?;
    let label = driver
        .find_one_by(&format!("{MIDI_RULE} {RULES_FILTER}"))
        .await?
        .text()
        .await?;
    ensure!(
        label.ends_with(" MIDI"),
        "the live endpoint is not named MIDI: {label}"
    );

    for (width, enabled, rules) in [
        ("stereo", false, 2),
        ("mono", false, 1),
        ("none", false, 1),
        ("none", true, 1),
        ("stereo", true, 1),
        ("stereo", false, 1),
    ] {
        driver.windows_run("toolbar-mixers", "mixers-open").await?;
        driver.strip_menu(PORT_MENU, 0, "config").await?;
        driver.choose("kind", width).await?;
        if driver.find_one_by(MIDI).await?.pressed().await? != enabled {
            driver.press_nth(MIDI, 0).await?;
        }
        driver
            .wait_count(&format!("{MIDI}[aria-pressed='{enabled}']"), 1)
            .await?;
        driver.windows_run("toolbar-mixers", "mixers-open").await?;
        driver.strip_menu(PORT_MENU, 0, "rules").await?;
        driver.wait_count(RULE_INPUT, rules).await?;
        driver
            .wait_count(
                RULES_FILTER,
                match width {
                    "stereo" => 3,
                    "mono" => 2,
                    _ => 1,
                },
            )
            .await?;
        driver.wait_count(MIDI_RULE, 1).await?;
        ensure!(
            driver
                .find_one_by(&format!("{MIDI_RULE} {RULE_INPUT}"))
                .await?
                .prop("value")
                .await?
                == "true",
            "the MIDI rule was replaced by an audio rule"
        );
        driver
            .wait_texts(&format!("{MIDI_RULE} {RULES_FILTER}"), [label.as_str()])
            .await?;
        driver
            .wait_count(
                &format!("{MIDI_RULE} [data-test='rules-absent']"),
                usize::from(!enabled),
            )
            .await?;
    }
    driver.reload().await?;
    driver.wait_count(RULE_INPUT, 1).await?;
    driver
        .wait_texts(&format!("{MIDI_RULE} {RULES_FILTER}"), [label.as_str()])
        .await?;
    driver
        .wait_count(&format!("{MIDI_RULE} [data-test='rules-absent']"), 1)
        .await?;
    Ok(())
}

/// **Narrowing the window to one port leaves that port's channels and nothing
/// else.** The gesture is the channel head, which makes the same window a
/// routing line's menu and a strip's menu open from outside.
#[tracing::instrument(skip_all)]
pub async fn filtering_narrows_the_list_to_one_port(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window("toolbar-rules").await?;
    driver.wait_count(RULES_WINDOW_ALL, 1).await?;
    driver.wait_count(RULES_FILTER, 4).await?;
    driver.wait_count(RULES_SHOWING_BAR, 0).await?;
    driver.snapshot("rules-window").await?;

    driver.press_nth(RULES_FILTER, 0).await?;
    driver.wait_count(RULES_FILTER, 2).await?;
    driver.wait_count(RULES_SHOWING_BAR, 1).await?;

    driver.press_nth(RULE_ADD, 0).await?;
    driver.wait_count(RULE_INPUT, 1).await?;
    driver.snapshot("rules-window-filtered").await?;
    driver.press_nth(RULE_DETAIL, 0).await?;
    driver.wait_count(RULE_NO_MATCHES, 1).await?;

    let input = driver.find_one_by(RULE_INPUT).await?;
    input.click().await?;
    input.clear().await?;
    input.send_keys("true\n").await?;

    driver.wait_count(RULE_NO_MATCHES, 0).await?;

    let rows = driver.find_all(By::Css(INSPECTOR_ROW)).await?;

    ensure!(
        !rows.is_empty(),
        "the rule reaches nothing, so there is no tree to have folded"
    );

    for row in &rows {
        ensure!(
            row.attr("aria-expanded").await? == "false",
            "a row of the tree arrived open, of the {} it drew",
            rows.len()
        );
    }

    driver.snapshot("rules-window-matches").await?;

    Ok(())
}

/// **A device the machine publishes is a narrowing of its own, and it survives
/// a reload.** The filter reaches the window through the stored layout, which
/// had no room for a device at all: the window opened showing every rule there
/// is, and the menu row read as doing nothing.
#[tracing::instrument(skip_all)]
pub async fn a_device_narrows_the_window_and_stays_narrowed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.press_nth(ADD_OUTPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window("toolbar-routing").await?;
    driver.context_press_nth(FROM_DEVICE_MENU, 0).await?;
    driver.press_nth(LINE_RULES, 0).await?;

    driver.wait_count(RULES_WINDOW_DEVICE, 1).await?;
    driver.wait_count(RULES_SHOWING_BAR, 1).await?;
    driver.snapshot("rules-window-device").await?;

    driver.reload().await?;
    driver.wait_count(RULES_WINDOW_DEVICE, 1).await?;

    driver.press_nth(RULES_SHOWING_CLEAR, 0).await?;
    driver.wait_count(RULES_WINDOW_ALL, 1).await?;
    driver.wait_count(RULES_SHOWING_BAR, 0).await?;

    Ok(())
}

/// The strip's own menu, and the two presses that take a port off the desk.
const PORT_TOOLS: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const STRIP_REMOVE: &str = "[data-test='strip-remove']";
const STRIP_REMOVE_CONFIRM: &str = "[data-test='strip-remove-confirm']";

/// The tabs of one dock, in the order the windows were put there.
const TABS: &str = ".livemix-window-tabs .livemix-tab";

/// The shapes `render.rs` stamps those two tabs with. The rules window's key
/// ends in the minted id of the port, so the test captures the whole key
/// while the window is still the only one of its shape in the box.
const DESK_TAB: &str = "mix:";
const RULES_TAB: &str = "rules:port:";

/// **A narrowing outlives the port it was aimed at.** The window states what it
/// is narrowed to on a line of its own, and that line carries the only way back
/// to every rule. A port taken off the desk while the window is aimed at it
/// used to take the line with it: the window stayed narrowed, said "clear the
/// filter above" and stood no filter above to clear. It now names the narrowing
/// as gone and keeps the way out, under a title that says a port went.
#[tracing::instrument(skip_all)]
pub async fn a_narrowing_outlives_the_port_it_was_aimed_at(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window("toolbar-rules").await?;
    driver.wait_count(RULES_WINDOW_ALL, 1).await?;
    driver.press_nth(RULES_FILTER, 0).await?;
    driver.wait_count(RULES_SHOWING_BAR, 1).await?;

    // The two windows share a dock, and only the front of a stack is drawn, so
    // the desk has to be brought forward before the strip can be reached and
    // the rules window brought back afterwards. Both are raised by the key
    // stamped on the tab. Not by title: a narrowed rules window is titled
    // after the port, which is the thing this test removes. And no longer by
    // place, which raises whatever tab is standing there and says nothing
    // about whether it was the right window.
    driver.wait_count(TABS, 2).await?;

    let desk = driver.tab_key(DESK_TAB).await?;
    let rules = driver.tab_key(RULES_TAB).await?;

    driver.raise_tab_key(&desk).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;

    driver.context_press_nth(PORT_TOOLS, 0).await?;
    driver.find_one_by(STRIP_REMOVE).await?.click().await?;
    driver
        .find_one_by(STRIP_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(PORT_STRIPS, 0).await?;

    driver.raise_tab_key(&rules).await?;
    driver.wait_count(RULES_WINDOW, 1).await?;
    crate::routing::wait_window_title(driver, RULES_TAB, "Removed port").await?;

    driver.wait_count(RULES_SHOWING_BAR, 1).await?;
    driver.wait_count(RULES_SHOWING_CLEAR, 1).await?;
    driver.snapshot("rules-window-narrowing-gone").await?;

    driver
        .find_one_by(RULES_SHOWING_CLEAR)
        .await?
        .click()
        .await?;

    driver.wait_count(RULES_WINDOW_ALL, 1).await?;
    driver.wait_count(RULES_SHOWING_BAR, 0).await?;

    Ok(())
}

/// **What a rule reaches stays folded under it until that rule is opened.**
/// A window of rules used to stand every rule's whole tree of matches open at
/// once, so a handful of rules ran to pages. Now each line says how many ports
/// its rule reaches, and its press opens that one rule's list and nothing
/// else; pressing it again folds it away.
///
/// Drawn wide and at docked width with a realistic set: a rule that reaches
/// ports, one that reaches none, a disabled one, and the window narrowed to one
/// port.
///
/// Each rule is typed and the next added straight after it, without waiting.
/// Rules were drawn in the order of their random ids, so a new rule could land
/// above the one just typed and take the next typing in its place.
#[tracing::instrument(skip_all)]
pub async fn a_rules_matches_stay_folded_until_it_is_opened(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const ENABLED: &str = "[data-test='rule-enabled']";
    const RULES_ANY: &str = "[data-window^='rules']";

    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.press_nth(ADD_OUTPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window("toolbar-rules").await?;
    driver.wait_count(RULES_WINDOW_ALL, 1).await?;
    driver.wait_count(RULE_ADD, 4).await?;

    for (section, index, text) in [
        (0, 0, "true"),
        (0, 1, "node.name = \"Nothing\""),
        (1, 2, "port.name ~ \"^capture_\""),
        (2, 3, "true"),
    ] {
        driver.press_nth(RULE_ADD, section).await?;
        driver.wait_count(RULE_INPUT, index + 1).await?;

        let input = driver.find_nth(RULE_INPUT, index).await?;
        input.click().await?;
        input.clear().await?;
        input.send_keys(text).await?;
        driver.press_key(Key::Enter).await?;
    }

    for (index, text) in [
        (0, "true"),
        (1, "node.name = \"Nothing\""),
        (2, "port.name ~ \"^capture_\""),
        (3, "true"),
    ] {
        driver
            .wait_until("each rule to keep what was typed into it", async || {
                let input = driver.find_nth(RULE_INPUT, index).await?;
                Ok(input.prop("value").await? == text)
            })
            .await?;
    }

    driver.press_nth(ENABLED, 2).await?;
    driver
        .wait_count(&format!("{ENABLED}[aria-pressed='false']"), 1)
        .await?;

    driver.wait_count(RULE_DETAIL, 4).await?;
    driver
        .wait_count(&format!("{RULE_DETAIL}[aria-expanded='false']"), 4)
        .await?;
    driver.wait_count(RULE_MATCHES, 0).await?;
    driver.wait_count(RULE_NO_MATCHES, 0).await?;
    driver.wait_count(INSPECTOR_ROW, 0).await?;

    let reached = driver
        .wait_until(
            "the rule that matches everything to reach ports",
            async || {
                let reached = driver
                    .find_nth(RULE_DETAIL, 0)
                    .await?
                    .attr("data-count")
                    .await?;
                Ok(!reached.is_empty() && reached != "0")
            },
        )
        .await;

    if let Err(error) = reached {
        let mut texts = Vec::new();

        for input in driver.find_all(By::Css(RULE_INPUT)).await? {
            texts.push(input.prop("value").await?);
        }

        bail!("{error}: the rules read {texts:?}");
    }
    driver
        .wait_count(&format!("{RULE_DETAIL}[data-count='0']"), 2)
        .await?;

    driver.snapshot("rules-wide").await?;

    driver.press_nth(RULE_DETAIL, 0).await?;
    driver.wait_count(RULE_MATCHES, 1).await?;
    driver
        .wait_count(&format!("{RULE_DETAIL}[aria-expanded='true']"), 1)
        .await?;
    ensure!(
        !driver.find_all(By::Css(INSPECTOR_ROW)).await?.is_empty(),
        "the opened rule shows nothing it reaches"
    );
    driver.wait_count(RULE_NO_MATCHES, 0).await?;

    driver.press_nth(RULE_DETAIL, 1).await?;
    driver.wait_count(RULE_MATCHES, 2).await?;
    driver.wait_count(RULE_NO_MATCHES, 1).await?;
    driver.find_nth(RULE_INPUT, 0).await?.hover().await?;
    driver.snapshot("rules-wide-open").await?;

    let window = driver.find_one_by(RULES_ANY).await?;
    driver.set_style(&window, "width", "320px").await?;
    driver.snapshot("rules-docked-open").await?;

    driver.press_nth(RULE_DETAIL, 1).await?;
    driver.press_nth(RULE_DETAIL, 0).await?;
    driver.wait_count(RULE_MATCHES, 0).await?;
    driver.wait_count(INSPECTOR_ROW, 0).await?;
    driver.snapshot("rules-docked").await?;

    driver.press_nth(RULES_FILTER, 0).await?;
    driver.wait_count(RULES_SHOWING_BAR, 1).await?;
    driver.wait_count(RULE_MATCHES, 0).await?;
    let window = driver.find_one_by(RULES_ANY).await?;
    driver.set_style(&window, "width", "320px").await?;
    driver.snapshot("rules-docked-narrowed").await?;
    driver.set_style(&window, "width", "auto").await?;
    driver.snapshot("rules-wide-narrowed").await?;

    Ok(())
}

/// A strip's device rules, and what each line of one carries beyond a port
/// rule's: the press that adds one, its layout, the wires its opened detail
/// lists, and what it says when port rules have taken its device over.
const DEVICES: &str = "[data-test='rules-devices']";
const DEVICE_ADD: &str = "[data-test='rules-add-device']";
const DEVICE_INPUT: &str = "[data-test='rules-devices'] [data-test='rule-input']";
const DEVICE_DETAIL: &str = "[data-test='rules-devices'] [data-test='rule-detail']";
const DEVICE_WIRES: &str = "[data-test='rules-devices'] [data-test='rule-wire-text']";
const OVERRIDDEN: &str = "[data-test='rules-devices'] [data-test='rule-overridden']";
const RULE_ENABLED: &str = "[data-test='rule-enabled']";

/// Write a rule into a field and commit it, waiting for what was stored.
async fn write_rule(driver: &TestDriver, field: &str, index: usize, text: &str) -> Result<()> {
    let input = driver
        .find_all(By::Css(field))
        .await?
        .into_iter()
        .nth(index)
        .context("no such rule field")?;
    input.click().await?;
    input.clear().await?;
    input.send_keys(text).await?;
    driver.press_key(Key::Enter).await?;

    driver
        .wait_until("the rule to be stored", async || {
            let fields = driver.find_all(By::Css(field)).await?;
            let Some(field) = fields.get(index) else {
                return Ok(false);
            };
            Ok(field.prop("value").await? == text)
        })
        .await
}

/// **A device rule connects a whole device, and is still there after a
/// reload, layout and all.** The stereo interface lands left on left and
/// right on right; laid out from its second channel, that channel feeds both
/// sides.
#[tracing::instrument(skip_all)]
pub async fn a_device_rule_is_added_and_survives_a_reload(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_rules(driver).await?;

    driver.wait_count(DEVICES, 1).await?;
    driver.wait_count(RULE_INPUT, 0).await?;
    driver.press_nth(DEVICE_ADD, 0).await?;
    driver.wait_count(DEVICE_INPUT, 1).await?;

    let rule = format!("node.name = \"{}\"", Session::INTERFACE);
    write_rule(driver, DEVICE_INPUT, 0, &rule).await?;

    driver.press_nth(DEVICE_DETAIL, 0).await?;
    driver
        .wait_texts(DEVICE_WIRES, ["capture_FL -> L, capture_FR -> R"])
        .await?;
    driver.snapshot("rules-device-rule").await?;

    driver.choose("rule-layout", "from-2").await?;
    driver
        .wait_texts(DEVICE_WIRES, ["capture_FR -> L, capture_FR -> R"])
        .await?;

    driver.reload().await?;
    driver.wait_count(RULES_WINDOW, 1).await?;
    driver.wait_count(DEVICE_INPUT, 1).await?;
    driver.wait_count(RULE_INPUT, 1).await?;
    ensure!(
        driver
            .find_one_by(DEVICE_INPUT)
            .await?
            .prop("value")
            .await?
            == rule,
        "the device rule's expression did not survive"
    );

    driver.press_nth(DEVICE_DETAIL, 0).await?;
    driver
        .wait_texts(DEVICE_WIRES, ["capture_FR -> L, capture_FR -> R"])
        .await?;
    Ok(())
}

/// **A port rule on the strip takes the device over from its device rule**,
/// and gives it back when it is switched off.
#[tracing::instrument(skip_all)]
pub async fn a_port_rule_takes_a_device_over_from_its_device_rule(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_rules(driver).await?;

    driver.press_nth(DEVICE_ADD, 0).await?;
    driver.wait_count(DEVICE_INPUT, 1).await?;
    write_rule(
        driver,
        DEVICE_INPUT,
        0,
        &format!("node.name = \"{}\"", Session::INTERFACE),
    )
    .await?;
    driver.wait_count(OVERRIDDEN, 0).await?;

    driver.press_nth(RULE_ADD, 0).await?;
    driver.wait_count(RULE_INPUT, 2).await?;
    write_rule(driver, RULE_INPUT, 1, "port.name = \"capture_FR\"").await?;

    driver.wait_count(OVERRIDDEN, 1).await?;
    driver.press_nth(DEVICE_DETAIL, 0).await?;
    driver
        .wait_texts(
            DEVICE_WIRES,
            ["Port rules on this strip connect this device instead."],
        )
        .await?;

    driver.press_nth(RULE_ENABLED, 1).await?;
    driver.wait_count(OVERRIDDEN, 0).await?;
    driver
        .wait_texts(DEVICE_WIRES, ["capture_FL -> L, capture_FR -> R"])
        .await?;
    Ok(())
}

/// **A rule says where else what it matches is connected, and what would take
/// it off there**, and a rule made exclusive stays exclusive after a reload.
#[tracing::instrument(skip_all)]
pub async fn a_rule_says_where_else_its_match_is_connected(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const ALSO: &str = "[data-test='rule-also-linked']";
    const EXCLUSIVE: &str = "[data-test='rule-exclusive']";

    open_rules(driver).await?;

    driver.press_nth(DEVICE_ADD, 0).await?;
    driver.wait_count(DEVICE_INPUT, 1).await?;
    write_rule(
        driver,
        DEVICE_INPUT,
        0,
        &format!("node.name = \"{}\"", Session::MIC),
    )
    .await?;

    driver.wait_count(ALSO, 0).await?;
    session.report_also_linked(
        Session::MIC_NODE,
        Session::INTERFACE_NODE,
        Some(api::Unmoved::NotDevice),
    )?;

    driver
        .wait_texts(
            ALSO,
            [
                "e2e-mic is also connected to e2e-interface. Turn on Virtual device in \
              this strip's settings so the app can be moved here.",
            ],
        )
        .await?;
    driver
        .wait_count(&format!("{ALSO}[data-unmoved='not-device']"), 1)
        .await?;
    driver.snapshot("rules-also-linked").await?;

    driver
        .wait_count(&format!("{EXCLUSIVE}[aria-pressed='false']"), 1)
        .await?;
    driver.press_nth(EXCLUSIVE, 0).await?;
    driver
        .wait_count(&format!("{EXCLUSIVE}[aria-pressed='true']"), 1)
        .await?;

    driver.reload().await?;
    driver.wait_count(RULES_WINDOW, 1).await?;
    driver.wait_count(DEVICE_INPUT, 1).await?;
    driver
        .wait_count(&format!("{EXCLUSIVE}[aria-pressed='true']"), 1)
        .await?;

    driver.press_nth(EXCLUSIVE, 0).await?;
    driver
        .wait_count(&format!("{EXCLUSIVE}[aria-pressed='false']"), 1)
        .await?;
    Ok(())
}
