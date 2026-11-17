//! The machine's own devices, in the one matrix.

use e2e::TestDriver;
use e2e::prelude::*;

/// The mixer's Edit toggle and the presses behind it. A device has to have
/// something on this desk to cross against, and a fresh mixer has no ports.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const ADD_OUTPUT: &str = "[data-test='add-output']";
const ADD_MIDI: &str = "[data-test='add-signal-midi']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";

/// The ghost where the next row goes, and the one thing this asks it for.
const ADD_FROM: &str = "[data-test='routing-add-from']";
const ADD_MENU_MIDI_BUS: &str = "[data-test='routing-add-midi-bus']";

/// A device's run on each axis: the head that names the device, and a line per
/// endpoint under it. **By the axis and not by the window**, which is the whole
/// difference the merge makes — there used to be one window per direction, so a
/// source was told from a destination by which window it was in.
const FROM_HEAD: &str = "[data-test='routing-head'][data-axis='from'][data-kind='device']";
const TO_HEAD: &str = "[data-test='routing-head'][data-axis='to'][data-kind='device']";
const FROM_LINE: &str = "[data-test='routing-line'][data-axis='from'][data-kind='device']";
const TO_LINE: &str = "[data-test='routing-line'][data-axis='to'][data-kind='device']";

/// The crossing that makes a graph link, and the state a made one wears. `.on`
/// is the toggle's own class and covers a link adopted by a rule as well as a
/// bare one, which is the difference this does not care about.
const LINK_CELL: &str = "[data-test='routing-link-cell'] .livemix-link-toggle";
const LINK_ON: &str = "[data-test='routing-link-cell'] .livemix-link-toggle.livemix-on";

/// The press that folds a device's endpoints away, on the side they are read
/// down. **Only the live ones**: a device publishing a single endpoint has
/// nothing to fold and carries the press greyed, so an index taken over all of
/// them would as often as not press an inert one.
const FROM_OPEN: &str =
    "[data-axis='from'][data-kind='device'] [data-test='routing-open']:not([aria-disabled])";

/// And the greyed one, which is the same press on a run with nothing in it to
/// open.
const FROM_OPEN_INERT: &str =
    "[data-axis='from'][data-kind='device'] [data-test='routing-open'][aria-disabled='true']";

/// **Every void answers one selector**, so each carries the reason that made it.
/// A count of `routing-void` alone cannot tell the rule that voided a square
/// from the rule that voided the rectangle around it, which is the whole reason
/// `data-why` is on the cell.
const VOID_DEVICES: &str = "[data-test='routing-void'][data-why='routing-void-devices']";
const VOID_DEVICE: &str = "[data-test='routing-void'][data-why='routing-void-device']";
const VOID_CAPTURE: &str = "[data-test='routing-void'][data-why='routing-void-capture']";
const VOID_PLAYBACK: &str = "[data-test='routing-void'][data-why='routing-void-playback']";

/// The two filter runs, per axis.
const FROM_MIDI: &str = "[data-test='routing-from-midi']";
const FROM_AUDIO: &str = "[data-test='routing-from-audio']";
const TO_MIDI: &str = "[data-test='routing-to-midi']";
const TO_AUDIO: &str = "[data-test='routing-to-audio']";

/// And the third: who made the thing an end stands for.
const FROM_INTERNAL: &str = "[data-test='routing-from-internal']";
const FROM_EXTERNAL: &str = "[data-test='routing-from-external']";

/// What the device livemix supplies is called on the graph, which is what its
/// head on the matrix reads.
const INSTRUMENT: &str = "Virtual Instrument";

/// A kind switch left on with nothing to draw, which is how the bar says that
/// the origin run above it has emptied the kinds below.
const FROM_HIDDEN: &str = "[data-test='routing-filters'][data-axis='from'] .livemix-matrix-filter[data-unreachable='true']";

/// One MIDI input and one MIDI output on this desk, which is the least that
/// puts a MIDI device on both sides of a real crossing. The signal is chosen
/// from the add button's own menu, which is where the other kind lives.
async fn add_midi_ports(driver: &TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;

    for (n, add) in [ADD_INPUT, ADD_OUTPUT].into_iter().enumerate() {
        driver.find_one_by(add).await?.context_click().await?;
        driver.find_one_by(ADD_MIDI).await?.click().await?;
        driver.wait_count(PORT_STRIPS, n + 1).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// The switches on one axis, and the lines each of them answers for. `FROM_HEAD`
/// above counts device *heads*; these count lines, which is the half a bar can
/// empty without a head ever moving.
const FROM_INPUTS: &str = "[data-test='routing-from-inputs']";
const FROM_BUSES: &str = "[data-test='routing-from-buses']";
const IN_LINES: &str =
    "[data-test='routing-line'][data-axis='from'][data-kind='port'][data-side='input']";
const BUS_LINES: &str = "[data-test='routing-line'][data-axis='from'][data-kind='bus']";
const DEVICE_LINES: &str = "[data-test='routing-line'][data-axis='from'][data-kind='device']";

/// **The one thing that tells the instrument livemix supplies from the keyboard
/// beside it.** The device run holds both and nothing else on the bar separates
/// them: they are the same kind of thing and this one carries the same signal a
/// hardware keyboard does.
///
/// And what the run does to the rest of the side is the half worth pinning.
/// Every end that is not a device is livemix's own, so hiding what livemix
/// supplies empties the desk as well - which is a state the kind switches could
/// have reached on their own, and is left overlapping rather than reconciled.
/// The kind switches keep their answers and say they have nothing to draw; see
/// `routing-origin-hidden`.
#[tracing::instrument(skip_all)]
pub async fn the_instrument_livemix_supplies_is_told_from_the_hardware(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_audio_ports(driver).await?;
    super::keyboard::enable_instrument(driver).await?;

    driver.open_window("toolbar-routing").await?;

    let heads = driver.find_all_texts(FROM_HEAD).await?;

    ensure!(
        heads.iter().any(|head| head.contains(INSTRUMENT)),
        "the device livemix supplies is not on the rows: {heads:?}"
    );

    ensure!(
        heads.len() > 1,
        "only {} device on the rows, so telling one from another proves nothing",
        heads.len()
    );

    let ins = driver.find_all(By::Css(IN_LINES)).await?.len();
    let buses = driver.find_all(By::Css(BUS_LINES)).await?.len();

    ensure!(
        ins > 0 && buses > 0,
        "the desk drew {ins} inputs and {buses} buses, so hiding them proves nothing"
    );

    driver.press_nth(FROM_EXTERNAL, 0).await?;
    driver.wait_count(FROM_HEAD, 1).await?;

    let left = driver.find_all_texts(FROM_HEAD).await?;

    ensure!(
        left.iter().all(|head| head.contains(INSTRUMENT)),
        "hiding the hardware left {left:?} standing"
    );

    driver.wait_count(IN_LINES, ins).await?;
    driver.wait_count(BUS_LINES, buses).await?;
    driver.wait_count(FROM_HIDDEN, 0).await?;

    driver.press_nth(FROM_EXTERNAL, 0).await?;
    driver.wait_count(FROM_HEAD, heads.len()).await?;

    driver.press_nth(FROM_INTERNAL, 0).await?;
    driver.wait_count(FROM_HEAD, heads.len() - 1).await?;

    let left = driver.find_all_texts(FROM_HEAD).await?;

    ensure!(
        !left.iter().any(|head| head.contains(INSTRUMENT)),
        "the device livemix supplies stayed on the rows: {left:?}"
    );

    driver.wait_count(IN_LINES, 0).await?;
    driver.wait_count(BUS_LINES, 0).await?;
    driver.wait_count(FROM_HIDDEN, 4).await?;

    driver.press_nth(FROM_INTERNAL, 0).await?;
    driver.wait_count(FROM_HEAD, heads.len()).await?;
    driver.wait_count(IN_LINES, ins).await?;
    driver.wait_count(BUS_LINES, buses).await?;
    driver.wait_count(FROM_HIDDEN, 0).await?;

    driver.snapshot("routing-origin-filter").await?;

    Ok(())
}

/// **Each switch answers for its own kind, with the others left on.**
#[tracing::instrument(skip_all)]
pub async fn each_kind_survives_the_others_being_on(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_audio_ports(driver).await?;

    driver.open_window("toolbar-routing").await?;

    let ins = driver.find_all(By::Css(IN_LINES)).await?.len();
    let buses = driver.find_all(By::Css(BUS_LINES)).await?.len();
    let devices = driver.find_all(By::Css(DEVICE_LINES)).await?.len();

    ensure!(
        ins > 0 && buses > 0 && devices > 0,
        "the rows drew {ins} inputs, {buses} buses and {devices} devices with every switch on"
    );

    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(DEVICE_LINES, 0).await?;
    driver.wait_count(IN_LINES, ins).await?;
    driver.wait_count(BUS_LINES, buses).await?;

    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(DEVICE_LINES, devices).await?;

    driver.press_nth(FROM_INPUTS, 0).await?;
    driver.wait_count(IN_LINES, 0).await?;
    driver.wait_count(DEVICE_LINES, devices).await?;
    driver.wait_count(BUS_LINES, buses).await?;

    driver.press_nth(FROM_INPUTS, 0).await?;
    driver.wait_count(IN_LINES, ins).await?;

    driver.press_nth(FROM_BUSES, 0).await?;
    driver.wait_count(BUS_LINES, 0).await?;
    driver.wait_count(IN_LINES, ins).await?;
    driver.wait_count(DEVICE_LINES, devices).await?;

    driver.press_nth(FROM_BUSES, 0).await?;
    driver.wait_count(BUS_LINES, buses).await?;

    Ok(())
}

/// One audio input and one audio output on this desk, which is what the add
/// button makes when nothing is chosen from its menu.
async fn add_audio_ports(driver: &TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;

    for (n, add) in [ADD_INPUT, ADD_OUTPUT].into_iter().enumerate() {
        driver.find_one_by(add).await?.click().await?;
        driver.wait_count(PORT_STRIPS, n + 1).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// **Every combination of the row switches, and what each leaves standing.**
#[tracing::instrument(skip_all)]
pub async fn every_combination_of_the_row_switches(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_audio_ports(driver).await?;

    driver.open_window("toolbar-routing").await?;

    let ins = driver.find_all(By::Css(IN_LINES)).await?.len();
    let buses = driver.find_all(By::Css(BUS_LINES)).await?.len();
    let devices = driver.find_all(By::Css(DEVICE_LINES)).await?.len();

    ensure!(
        ins > 0 && buses > 0 && devices > 0,
        "the rows drew {ins} inputs, {buses} buses and {devices} devices with every switch on"
    );

    let mut state = [true, true, true];

    for wanted in [
        [true, true, true],
        [true, true, false],
        [true, false, true],
        [true, false, false],
        [false, true, true],
        [false, true, false],
        [false, false, true],
        [false, false, false],
    ] {
        for (index, presses) in [
            [FROM_AUDIO, FROM_MIDI].as_slice(),
            [FROM_INPUTS].as_slice(),
            [FROM_BUSES].as_slice(),
        ]
        .into_iter()
        .enumerate()
        {
            if state[index] != wanted[index] {
                for press in presses {
                    driver.press_nth(*press, 0).await?;
                }

                state[index] = wanted[index];
            }
        }

        driver
            .wait_count(DEVICE_LINES, if wanted[0] { devices } else { 0 })
            .await?;
        driver
            .wait_count(IN_LINES, if wanted[1] { ins } else { 0 })
            .await?;
        driver
            .wait_count(BUS_LINES, if wanted[2] { buses } else { 0 })
            .await?;
    }

    Ok(())
}

/// **A device is offered to this desk from the matrix**, which is the
/// patchbay's whole job done in the window that was already drawing everything
/// else.
#[tracing::instrument(skip_all)]
pub async fn a_device_is_wired_to_this_desk_from_the_matrix(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_midi_ports(driver).await?;

    driver.open_window("toolbar-routing").await?;

    driver
        .wait_until("the machine to stand on both axes", async || {
            let from = driver.find_all(By::Css(FROM_HEAD)).await?.len();
            let to = driver.find_all(By::Css(TO_HEAD)).await?.len();
            Ok(from > 0 && to > 0)
        })
        .await?;

    let from_lines = driver.find_all(By::Css(FROM_LINE)).await?.len();
    let to_lines = driver.find_all(By::Css(TO_LINE)).await?.len();

    ensure!(
        from_lines > 0 && to_lines > 0,
        "the machine drew {from_lines} row(s) and {to_lines} column(s), so one \
         arm of the edge is missing before anything is counted"
    );

    driver.wait_count(LINK_CELL, from_lines + to_lines).await?;

    driver.wait_count(LINK_ON, 0).await?;

    driver.snapshot("matrix-device-link").await?;

    driver.press_nth(LINK_CELL, 0).await?;
    driver.wait_count(LINK_ON, 1).await?;

    driver.press_nth(LINK_CELL, 0).await?;
    driver.wait_count(LINK_ON, 0).await?;

    Ok(())
}

/// The name a device run is headed by, which is what the right button opens the
/// run's menu on, and the ear that menu offers once the device is wired to
/// something on this desk.
const DEVICE_LINE_MENU: &str = "[data-test='routing-head'][data-axis='from'][data-kind='device'] \
     [data-test='routing-line-menu']";
const WATCH: &str = "[data-test='routing-watch-midi']";
const WATCH_ON: &str = "[data-test='routing-watch-midi'][aria-pressed='true']";
/// The window the ear opens, and the press that puts it away again -- it stands
/// over the matrix, and the line menu has to be reachable underneath it.
const MONITOR: &str = "[data-window='midi-monitor']";

/// **Which device runs offer the ear**, by their place on the axis.
async fn ears(driver: &TestDriver) -> Result<Vec<usize>> {
    let menus = driver.find_all(By::Css(DEVICE_LINE_MENU)).await?.len();
    let mut found = Vec::new();

    for index in 0..menus {
        driver.close_menu().await?;
        driver.context_press_nth(DEVICE_LINE_MENU, index).await?;

        driver
            .wait_until("the line's menu to open", async || {
                Ok(!driver
                    .find_all(By::Css(".livemix-context-catcher"))
                    .await?
                    .is_empty())
            })
            .await?;

        if !driver.find_all(By::Css(WATCH)).await?.is_empty() {
            found.push(index);
        }
    }

    driver.close_menu().await?;
    Ok(found)
}

/// **The traffic window is attached to a device from the device's own line**,
/// and only where the device is wired to something this desk can hear it on.
#[tracing::instrument(skip_all)]
pub async fn a_device_is_watched_from_its_own_line(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_midi_ports(driver).await?;

    driver.open_window("toolbar-routing").await?;
    driver
        .wait_until("the machine to stand on the rows", async || {
            Ok(!driver.find_all(By::Css(FROM_LINE)).await?.is_empty())
        })
        .await?;

    driver.wait_count(LINK_ON, 0).await?;

    let before = ears(driver).await?;
    ensure!(
        before.is_empty(),
        "{} device line(s) offered an ear before anything was wired",
        before.len()
    );

    let cells = driver.find_all(By::Css(LINK_CELL)).await?.len();
    ensure!(cells > 0, "the matrix drew no crossings to wire");

    for index in 0..cells {
        driver.press_nth(LINK_CELL, index).await?;
    }

    driver
        .wait_until("the crossings to carry their links", async || {
            Ok(!driver.find_all(By::Css(LINK_ON)).await?.is_empty())
        })
        .await?;

    let after = ears(driver).await?;

    let Some(&line) = after.first() else {
        bail!("a device wired to this desk offered no ear");
    };

    driver.context_press_nth(DEVICE_LINE_MENU, line).await?;
    driver
        .wait_until("the ear on the line that offered it", async || {
            Ok(!driver.find_all(By::Css(WATCH)).await?.is_empty())
        })
        .await?;

    driver.find_one_by(WATCH).await?.click().await?;
    driver.wait_count(MONITOR, 1).await?;

    driver.close_window(MONITOR).await?;
    driver.wait_count(MONITOR, 0).await?;

    driver.close_menu().await?;
    driver.context_press_nth(DEVICE_LINE_MENU, line).await?;
    driver
        .wait_until("the row to read as attached", async || {
            Ok(!driver.find_all(By::Css(WATCH_ON)).await?.is_empty())
        })
        .await?;

    driver.snapshot("matrix-device-watch").await?;

    Ok(())
}

/// **The pairings the machine takes no part in are drawn, greyed, and say
/// why.**
#[tracing::instrument(skip_all)]
pub async fn the_crossings_the_machine_takes_no_part_in_say_why(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_midi_ports(driver).await?;

    driver.open_window("toolbar-routing").await?;

    driver.find_one_by(ADD_FROM).await?.click().await?;
    driver.wait_count(ADD_MENU_MIDI_BUS, 1).await?;
    driver.find_one_by(ADD_MENU_MIDI_BUS).await?.click().await?;
    driver.wait_count(ADD_MENU_MIDI_BUS, 0).await?;

    for (why, what) in [
        (VOID_DEVICES, "a device against a device"),
        (VOID_DEVICE, "a device against this desk's own"),
        (VOID_CAPTURE, "a device against an output on the way in"),
        (VOID_PLAYBACK, "an input against a device on the way out"),
    ] {
        driver
            .wait_until(what, async || {
                Ok(!driver.find_all(By::Css(why)).await?.is_empty())
            })
            .await?;
    }

    driver.snapshot("matrix-device-voids").await?;

    Ok(())
}

/// **A bridge's endpoints arrive opened, and fold away when somebody says so.**
#[tracing::instrument(skip_all)]
pub async fn a_bridges_endpoints_fold_away_and_come_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-routing").await?;

    let opened = driver.find_all(By::Css(FROM_LINE)).await?.len();

    ensure!(
        opened > 1,
        "the bridge arrived as {opened} line(s), so its endpoints are not \
         separately wirable"
    );

    driver.wait_count(FROM_OPEN_INERT, 1).await?;

    driver
        .wait_until(
            "the one-endpoint device to carry its own head",
            async || {
                let heads = driver.find_all(By::Css(FROM_HEAD)).await?;
                Ok(heads.len() > 1)
            },
        )
        .await?;

    driver.press_nth(FROM_OPEN, 0).await?;

    driver
        .wait_until("the bridge to fold into fewer lines", async || {
            Ok(driver.find_all(By::Css(FROM_LINE)).await?.len() < opened)
        })
        .await?;

    driver.press_nth(FROM_OPEN, 0).await?;
    driver.wait_count(FROM_LINE, opened).await?;

    Ok(())
}

/// **Each axis is narrowed on its own, and the press that narrowed it is the
/// way back.**
#[tracing::instrument(skip_all)]
pub async fn each_filter_narrows_its_own_axis_and_stands_the_way_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-routing").await?;

    let from = driver.find_all(By::Css(FROM_HEAD)).await?.len();
    let to = driver.find_all(By::Css(TO_HEAD)).await?.len();

    ensure!(
        from > 0 && to > 0,
        "the machine is on neither axis, so there is no narrowing to test"
    );

    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(FROM_HEAD, 0).await?;
    driver.wait_count(TO_HEAD, to).await?;

    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(FROM_HEAD, from).await?;

    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(FROM_HEAD, 0).await?;
    driver.wait_count(TO_HEAD, to).await?;

    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(FROM_HEAD, from).await?;

    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.wait_count(FROM_HEAD, from).await?;
    driver.press_nth(FROM_AUDIO, 0).await?;

    driver.press_nth(TO_AUDIO, 0).await?;
    driver.press_nth(TO_MIDI, 0).await?;
    driver.wait_count(TO_HEAD, 0).await?;
    driver.wait_count(FROM_HEAD, from).await?;

    driver.press_nth(TO_AUDIO, 0).await?;
    driver.press_nth(TO_MIDI, 0).await?;
    driver.wait_count(TO_HEAD, to).await?;

    driver.snapshot("matrix-device-filters").await?;

    Ok(())
}

/// The crossing of one line of the machine with the one input strip, by the
/// line's own address: `gn` for a whole device, `gp` for one of its ports.
fn crossing(end: &str, id: u32) -> String {
    format!(
        "[data-test='routing-link-cell'][data-control*='link:{end}:{id}:'] .livemix-link-toggle"
    )
}

fn crossing_on(end: &str, id: u32) -> String {
    format!("{}.livemix-on", crossing(end, id))
}

/// Every rule written, every device rule among them, and what the first one
/// says.
const RULE_INPUT: &str = "[data-test='rule-input']";
const DEVICE_RULE_INPUT: &str = "[data-test='rules-devices'] [data-test='rule-input']";

/// One stereo input on the desk and the matrix open on it.
async fn interface_against_one_input(driver: &TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window("toolbar-routing").await?;
    driver
        .wait_count(&crossing("gn", Session::INTERFACE_NODE), 1)
        .await?;
    Ok(())
}

/// **A press where a whole stereo device meets a whole strip writes one device
/// rule**, which wires left to left and right to right, and a second press on
/// the same crossing takes it away again.
#[tracing::instrument(skip_all)]
pub async fn a_stereo_device_is_wired_by_one_device_rule(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    interface_against_one_input(driver).await?;

    let whole = crossing("gn", Session::INTERFACE_NODE);
    driver.press_nth(&whole, 0).await?;
    driver
        .wait_count(&crossing_on("gn", Session::INTERFACE_NODE), 1)
        .await?;

    driver.press_nth(FROM_OPEN, 0).await?;
    driver
        .wait_count(&crossing_on("gp", Session::INTERFACE_LEFT), 1)
        .await?;
    driver
        .wait_count(&crossing_on("gp", Session::INTERFACE_RIGHT), 1)
        .await?;
    driver.press_nth(FROM_OPEN, 0).await?;
    driver
        .wait_count(&crossing_on("gn", Session::INTERFACE_NODE), 1)
        .await?;

    driver.open_window("toolbar-rules").await?;
    driver.wait_count(DEVICE_RULE_INPUT, 1).await?;
    driver.wait_count(RULE_INPUT, 1).await?;
    ensure!(
        driver
            .find_one_by(DEVICE_RULE_INPUT)
            .await?
            .prop("value")
            .await?
            == format!("node.name = \"{}\"", Session::INTERFACE),
        "the press did not write one rule naming the device"
    );

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(&whole, 0).await?;
    driver
        .wait_count(&crossing_on("gn", Session::INTERFACE_NODE), 0)
        .await?;

    driver.open_window("toolbar-rules").await?;
    driver.wait_count(RULE_INPUT, 0).await?;
    Ok(())
}

/// **Pressing one channel a device rule wired turns the rule into port rules
/// and switches that channel off**, in one press, leaving the other channel
/// wired as it was.
#[tracing::instrument(skip_all)]
pub async fn pressing_one_channel_turns_a_device_rule_into_port_rules(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    interface_against_one_input(driver).await?;

    driver
        .press_nth(&crossing("gn", Session::INTERFACE_NODE), 0)
        .await?;
    driver
        .wait_count(&crossing_on("gn", Session::INTERFACE_NODE), 1)
        .await?;

    driver.press_nth(FROM_OPEN, 0).await?;
    driver
        .wait_count(&crossing_on("gp", Session::INTERFACE_RIGHT), 1)
        .await?;

    driver
        .press_nth(&crossing("gp", Session::INTERFACE_RIGHT), 0)
        .await?;
    driver
        .wait_count(&crossing_on("gp", Session::INTERFACE_RIGHT), 0)
        .await?;
    driver
        .wait_count(&crossing_on("gp", Session::INTERFACE_LEFT), 1)
        .await?;

    driver.open_window("toolbar-rules").await?;
    driver.wait_count(RULE_INPUT, 1).await?;
    driver.wait_count(DEVICE_RULE_INPUT, 0).await?;
    ensure!(
        driver.find_one_by(RULE_INPUT).await?.prop("value").await?
            == format!(
                "node.name = \"{}\" and port.name = \"capture_FL\"",
                Session::INTERFACE
            ),
        "the left channel was not kept as a port rule"
    );
    Ok(())
}

/// A crossing's own menu and the one row it carries, the rules window that row
/// opens, and what that window says when no rule lands on the crossing.
const CELL_RULES: &str = "[data-test='routing-cell-rules']";
const RULES_CROSSING: &str = "[data-window^='rules:crossing:']";
const RULES_LINK: &str = "[data-window^='rules:link:']";
const RULES_PORT: &str = "[data-window^='rules:port:']";
const RULES_DEVICE: &str = "[data-window^='rules:device:']";
const RULES_SHOWING: &str = "[data-test='rules-showing-bar']";
const RULES_NONE: &str = "[data-test='rules-none']";
const RULE_ADD: &str = "[data-test='rule-add']";
const RULE_ENABLED: &str = "[data-test='rule-enabled']";
const CROSSING_OFF: &str = "[data-test='rule-crossing-off']";

/// The microphone's one port, the line a device of one channel is drawn on.
const MIC_PORT: u32 = 85;

/// The menu of the one input strip's line on the destination axis, and the row
/// on it or on a device's that opens Rules.
const PORT_LINE_MENU: &str = "[data-test='routing-line'][data-axis='to'][data-kind='port'] \
     [data-test='routing-line-menu']";
const LINE_RULES: &str = "[data-test='routing-line-rules']";

/// Open the rules a crossing names from its own menu.
async fn crossing_rules(driver: &TestDriver, end: &str, id: u32) -> Result<()> {
    driver.context_press_nth(&crossing(end, id), 0).await?;
    driver.press_nth(CELL_RULES, 0).await?;
    driver.wait_count(RULES_CROSSING, 1).await?;
    driver.wait_count(RULES_SHOWING, 1).await?;
    Ok(())
}

/// Every rule text in the open rules window, in order.
async fn rule_texts(driver: &TestDriver, field: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();

    for input in driver.find_all(By::Css(field)).await? {
        out.push(input.prop("value").await?);
    }

    Ok(out)
}

/// **The menu on a lit crossing a device rule made shows that rule**, and only
/// it: a device rule on the microphone stands beside it and is left out. Once
/// switched off the rule is still shown, marked as no longer making it.
#[tracing::instrument(skip_all)]
pub async fn a_crossing_a_device_rule_made_shows_that_rule(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    interface_against_one_input(driver).await?;

    driver
        .press_nth(&crossing("gn", Session::INTERFACE_NODE), 0)
        .await?;
    driver
        .wait_count(&crossing_on("gn", Session::INTERFACE_NODE), 1)
        .await?;
    driver.press_nth(&crossing("gp", MIC_PORT), 0).await?;
    driver.wait_count(&crossing_on("gp", MIC_PORT), 1).await?;

    crossing_rules(driver, "gn", Session::INTERFACE_NODE).await?;
    driver.wait_count(DEVICE_RULE_INPUT, 1).await?;
    driver.wait_count(RULE_INPUT, 1).await?;
    ensure!(
        rule_texts(driver, DEVICE_RULE_INPUT).await?
            == [format!("node.name = \"{}\"", Session::INTERFACE)],
        "the crossing did not show the device rule that made it"
    );
    driver.wait_count(CROSSING_OFF, 0).await?;
    driver.snapshot("rules-window-crossing").await?;

    driver.press_nth(RULE_ENABLED, 0).await?;
    driver.wait_count(CROSSING_OFF, 1).await?;
    driver.wait_count(DEVICE_RULE_INPUT, 1).await?;
    Ok(())
}

/// **The menu on a crossing a port rule made shows that port rule**, and not
/// the port rules the other channel of the same device carries.
#[tracing::instrument(skip_all)]
pub async fn a_crossing_a_port_rule_made_shows_that_port_rule(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    interface_against_one_input(driver).await?;

    driver.press_nth(FROM_OPEN, 0).await?;
    let left = crossing("gp", Session::INTERFACE_LEFT);
    let right = crossing("gp", Session::INTERFACE_RIGHT);
    driver.wait_count(&left, 1).await?;

    driver.press_nth(&left, 0).await?;
    driver
        .wait_count(&crossing_on("gp", Session::INTERFACE_LEFT), 1)
        .await?;
    driver.press_nth(&right, 0).await?;
    driver
        .wait_count(&crossing_on("gp", Session::INTERFACE_RIGHT), 1)
        .await?;

    crossing_rules(driver, "gp", Session::INTERFACE_LEFT).await?;
    driver.wait_count(DEVICE_RULE_INPUT, 0).await?;
    driver
        .wait_until("only the left port's rules", async || {
            let texts = rule_texts(driver, RULE_INPUT).await?;
            Ok(!texts.is_empty()
                && texts.iter().all(|text| {
                    *text
                        == format!(
                            "node.name = \"{}\" and port.name = \"capture_FL\"",
                            Session::INTERFACE
                        )
                }))
        })
        .await?;
    Ok(())
}

/// **An unlit crossing still has its menu, and opens an empty narrowed view**
/// rather than every rule there is, though the desk has one.
#[tracing::instrument(skip_all)]
pub async fn an_unlit_crossing_opens_an_empty_narrowed_view(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    interface_against_one_input(driver).await?;

    driver
        .press_nth(&crossing("gn", Session::INTERFACE_NODE), 0)
        .await?;
    driver
        .wait_count(&crossing_on("gn", Session::INTERFACE_NODE), 1)
        .await?;

    crossing_rules(driver, "gp", MIC_PORT).await?;
    driver.wait_count(RULES_NONE, 1).await?;
    driver.wait_count(RULE_INPUT, 0).await?;
    Ok(())
}

/// **A press on a crossing a broader rule holds opens that rule in Rules**,
/// since taking the crossing away would take every other connection the rule
/// makes with it.
#[tracing::instrument(skip_all)]
pub async fn pressing_a_crossing_a_broader_rule_holds_opens_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    interface_against_one_input(driver).await?;

    driver.open_window("toolbar-rules").await?;
    driver.press_nth(RULE_ADD, 0).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    let input = driver.find_one_by(RULE_INPUT).await?;
    let text = format!("node.name = \"{}\"", Session::INTERFACE);
    input.click().await?;
    input.clear().await?;
    input.send_keys(&text).await?;
    driver.press_key(Key::Enter).await?;
    driver
        .wait_until("the rule to be stored", async || {
            Ok(driver.find_one_by(RULE_INPUT).await?.prop("value").await? == text)
        })
        .await?;

    driver.open_window("toolbar-routing").await?;
    driver
        .wait_count(
            &format!("{}.by-rule", crossing("gn", Session::INTERFACE_NODE)),
            1,
        )
        .await?;
    driver.wait_count(RULES_LINK, 0).await?;
    driver
        .press_nth(&crossing("gn", Session::INTERFACE_NODE), 0)
        .await?;
    driver.wait_count(RULES_LINK, 1).await?;
    Ok(())
}

/// **The head menus open the rules of their own line**: a strip's narrows
/// Rules to that strip, a device's to the rules reaching that device.
#[tracing::instrument(skip_all)]
pub async fn the_head_menus_show_the_rules_of_their_line(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    interface_against_one_input(driver).await?;

    driver.context_press_nth(PORT_LINE_MENU, 0).await?;
    driver.press_nth(LINE_RULES, 0).await?;
    driver.wait_count(RULES_PORT, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.context_press_nth(DEVICE_LINE_MENU, 0).await?;
    driver.press_nth(LINE_RULES, 0).await?;
    driver.wait_count(RULES_DEVICE, 1).await?;
    Ok(())
}
