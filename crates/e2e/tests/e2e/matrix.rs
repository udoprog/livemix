//! The machine's own devices, in the one matrix.
//!
//! **What the Inputs and Outputs patchbays drew, done from the grid that wires
//! everything else.** A device against a livemix input is a graph link and used
//! to be a window of its own; the reason it can be a crossing here is that the
//! cut between the two drawings was in the middle of a signal path, and there
//! was never anything at that cut but the edge of the flow.
//!
//! These are aimed at the routing window alone. The patchbay windows are gone,
//! so a test that named one would have gone with them.
//!
//! # Everything here is MIDI, and that is not incidental
//!
//! Every port the `graph` fixture publishes is `8 bit raw midi`, so the ports
//! and the bus these tests make are MIDI too. Crossed against an audio port a
//! MIDI device answers `routing-void-signal` — the signal rule is read before
//! the machine's own pairings — and a test wired with the default audio ports
//! finds no link crossing at all, which is how the first draft of this file
//! failed. Same signal on both ends, or there is nothing here to test.
//!
//! # Two nodes, and a run is drawn per node
//!
//! The fixture publishes a bridge carrying two devices, and a synth on a node
//! of its own carrying one. That is not decoration: a run is drawn per *node*,
//! so the bridge is one run of several lines however many keyboards hang off
//! it, and until the synth existed there was no run in the suite with **nothing
//! to open** — which is the state the fold press has to be drawn greyed in
//! rather than left out.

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
const LINK_CELL: &str = "[data-test='routing-link-cell'] .link-toggle";
const LINK_ON: &str = "[data-test='routing-link-cell'] .link-toggle.on";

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

/// **Each switch answers for its own kind, with the others left on.**
///
/// The filter test above presses one switch at a time and counts device heads,
/// so it can only see what `Dev` does. It cannot see a kind going missing while
/// a *different* switch is on, which is what a bar of five independent toggles
/// is mostly made of, and it is where the desk's own lines were lost: with
/// devices drawn, this desk's inputs stopped being drawn beside them.
///
/// Counted per kind and per side rather than in total, because a total is the
/// one number that cannot say which kind went.
#[tracing::instrument(skip_all)]
pub async fn each_kind_survives_the_others_being_on(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_audio_ports(driver).await?;

    driver.open_window("toolbar-routing").await?;

    // Everything on, which is what an unnarrowed window is. All three kinds
    // stand on the rows together, and that is the state every press below
    // returns to.
    let ins = driver.find_all(By::Css(IN_LINES)).await?.len();
    let buses = driver.find_all(By::Css(BUS_LINES)).await?.len();
    let devices = driver.find_all(By::Css(DEVICE_LINES)).await?.len();

    ensure!(
        ins > 0 && buses > 0 && devices > 0,
        "the rows drew {ins} inputs, {buses} buses and {devices} devices with every switch on"
    );

    // Both signals off leaves the desk's own alone. The reverse of the failure
    // this was written for, and the cheaper direction to be wrong in.
    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(DEVICE_LINES, 0).await?;
    driver.wait_count(IN_LINES, ins).await?;
    driver.wait_count(BUS_LINES, buses).await?;

    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(DEVICE_LINES, devices).await?;

    // **And the desk's own go without taking the machine with them.** `In` off
    // drops the inputs and nothing else; on again brings back exactly what it
    // took, while devices stayed drawn throughout.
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
///
/// Walked as the product rather than one press at a time: a kind lost to a
/// *pair* of settings is invisible to a test that only ever moves one switch,
/// and that is the shape of the report this was written for.
///
/// Each kind is counted against its own switch, so a failure names the kind that
/// went rather than a total that dropped.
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

    // The three switches start on, so the state we are in is (true, true, true).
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
        // Devices take both signals, not one: the fixture publishes MIDI, so
        // audio alone leaves every device standing.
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
///
/// The crossings are counted rather than pressed, and that is a limit of the
/// rig rather than a choice: a link is a link in the *graph*, every browser
/// test runs `.without_audio()` with a synthetic dump, and nothing can make one
/// come into existence — so a made link never reads back and `.on` never
/// arrives. The patchbay never asserted it either, for the same reason. What is
/// worth asserting is the arithmetic, which is the whole edge: every endpoint
/// the machine publishes crosses this desk's input, this desk's output crosses
/// every endpoint the machine listens on, and nothing else on the grid is a
/// link. A build that wired up one arm and not the other fails here.
#[tracing::instrument(skip_all)]
pub async fn a_device_is_wired_to_this_desk_from_the_matrix(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_midi_ports(driver).await?;

    driver.open_window("toolbar-routing").await?;

    // The machine is on both axes before anything is pressed, which is what
    // makes the crossings below exist at all.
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

    // **Both arms, and they are two arms rather than one mirrored.** What the
    // machine publishes reaches a livemix *input*; a livemix *output* reaches
    // what the machine is listening on. With one MIDI port each way, the sum is
    // every device line on both axes — and a build answering only one arm gives
    // half this number.
    driver.wait_count(LINK_CELL, from_lines + to_lines).await?;

    // Nothing is joined on a desk nobody has wired. This is what says the count
    // above is a grid of *offers*, which is the state the patchbay opened in.
    driver.wait_count(LINK_ON, 0).await?;

    driver.snapshot("matrix-device-link").await?;

    Ok(())
}

/// The ellipsis a device run carries, and the ear it offers once the device is
/// wired to something on this desk.
///
/// **On the run's actions and not on its lines.** An ordinary line draws a void
/// where an effect's line draws this press, so the menu is one per run and
/// opens on the run's first line -- and a selector aimed at `routing-line`
/// finds nothing at all under it, silently.
const DEVICE_LINE_MENU: &str = "[data-test='routing-actions'][data-axis='from'][data-kind='device'] \
     [data-test='routing-line-menu']";
const WATCH: &str = "[data-test='routing-watch-midi']";
const WATCH_ON: &str = "[data-test='routing-watch-midi'][aria-pressed='true']";
/// The window the ear opens, and the press that puts it away again -- it stands
/// over the matrix, and the line menu has to be reachable underneath it.
const MONITOR: &str = "[data-window='midi-monitor']";
const MONITOR_CLOSE: &str = "//*[@data-window='midi-monitor']//*[@data-test='window-close']";

/// **Which device runs offer the ear**, by their place on the axis.
///
/// One run at a time, because the menu is drawn once for whichever ellipsis was
/// pressed last -- and it is put down between presses rather than pressed
/// through: a menu that is up covers the page with a catcher, so the press
/// meant for the next ellipsis would be swallowed closing this one. That is
/// worth stating because the failure is silent: every run after the first
/// would answer "no ear" without ever having been asked.
async fn ears(driver: &TestDriver) -> Result<Vec<usize>> {
    let menus = driver.find_all(By::Css(DEVICE_LINE_MENU)).await?.len();
    let mut found = Vec::new();

    for index in 0..menus {
        driver.close_menu().await?;
        driver.press_nth(DEVICE_LINE_MENU, index).await?;

        // The catcher is what says a menu is up, so this is the wait that makes
        // the question below a real one.
        driver
            .wait_until("the line's menu to open", async || {
                Ok(!driver
                    .find_all(By::Css(".context-catcher"))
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
///
/// livemix hears a device through the port it arrives at, so the ear a device
/// line opens is an ear on that port -- and *which* port is read off the links
/// the graph holds, which is the same question this matrix answers when it
/// draws a tick on the row. That is the whole point of the pairing below: the
/// row is offered exactly where a tick is, so the two can never disagree.
///
/// **This is the half that was written and taken back out once**, unverified,
/// because it decided which port a line reached by matching the device against
/// the *rules* stored for it. A rule says what should be wired and outlives the
/// device it names, so it answered for lines with nothing behind them and --
/// where the stored rule was not the one the offer had built -- for no line at
/// all. Hence the count before the wiring as well as after it: a build that
/// offers the ear everywhere passes the second check and fails the first.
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

    // **Nothing to listen to on a desk nobody has wired.** Every device is
    // published and every crossing is drawn, and not one of them is carrying
    // anything yet -- so not one line has a port its traffic arrives on.
    driver.wait_count(LINK_ON, 0).await?;

    let before = ears(driver).await?;
    ensure!(
        before.is_empty(),
        "{} device line(s) offered an ear before anything was wired",
        before.len()
    );

    // **Every crossing, rather than the first one.** Both axes carry this
    // desk's own ports as well as the machine's devices, so a link cell is as
    // likely to be an output of ours reaching a device as it is a device
    // reaching an input -- and only the second gives a device line a port its
    // traffic arrives on. Wiring the lot means the one that matters is in
    // there without this test having to know the grid's order.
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

    // And the press does what it says: it writes the watch and shows the
    // answer.
    driver.press_nth(DEVICE_LINE_MENU, line).await?;
    driver
        .wait_until("the ear on the line that offered it", async || {
            Ok(!driver.find_all(By::Css(WATCH)).await?.is_empty())
        })
        .await?;

    driver.find_one_by(WATCH).await?.click().await?;
    driver.wait_count(MONITOR, 1).await?;

    // Put the window away before asking the line again: it stands over the
    // matrix, and the ellipsis underneath it is not something a hand could
    // reach either.
    driver
        .find_one_by_xpath(MONITOR_CLOSE)
        .await?
        .click()
        .await?;
    driver.wait_count(MONITOR, 0).await?;

    // The row now offers to let go, which is the sticky state every other one
    // on this desk wears.
    driver.close_menu().await?;
    driver.press_nth(DEVICE_LINE_MENU, line).await?;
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
///
/// Four rules put a void on this grid and they are worth telling apart: a
/// device against a device, a device against anything of the desk's own, and
/// the two that are the *edge read backwards* — a device against an output on
/// the way in, and an input against a device on the way out. Read as one
/// selector they are a number; read by their reason they are the model saying
/// which rule answered.
#[tracing::instrument(skip_all)]
pub async fn the_crossings_the_machine_takes_no_part_in_say_why(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_midi_ports(driver).await?;

    driver.open_window("toolbar-routing").await?;

    // **A MIDI bus, because the signal rule answers before the machine's.** A
    // device against the audio bus a fresh desk ships is voided for carrying
    // the wrong thing and never reaches the rule being tested here, so without
    // this the "against this desk's own" void is unreachable.
    driver.find_one_by(ADD_FROM).await?.click().await?;
    driver.wait_count(ADD_MENU_MIDI_BUS, 1).await?;
    driver.find_one_by(ADD_MENU_MIDI_BUS).await?.click().await?;
    driver.wait_count(ADD_MENU_MIDI_BUS, 0).await?;

    // Each of the four, by name. Waited for one at a time rather than counted
    // together, so a failure says which rule stopped answering.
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
///
/// One bridge publishes every keyboard hung off it, so the way it *arrives* is
/// the part that matters: a row per endpoint, because a single line saying
/// `Midi-Bridge` is a device nobody can wire one keyboard of. The fold is the
/// answer for a bridge with thirty of them.
///
/// Both directions of the press, which is not ceremony: the patchbay drew this
/// press live for a while with nothing behind it, and a test that only pressed
/// once would have passed against exactly that.
///
/// **And the run with nothing to open carries the press anyway, greyed.** The
/// fixture publishes a synth on a node of its own with one endpoint, which is
/// what that case needs — before it existed every device here hung off the one
/// bridge, and a band that simply left the press out on such a run would read
/// as correct while the row below it sat a column out of line. It is also the
/// case that caught a one-port device losing its name entirely.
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

    // **Drawn and greyed, not left out.** One press per run whatever the run
    // holds, so the band is a column rather than a ragged edge.
    driver.wait_count(FROM_OPEN_INERT, 1).await?;

    // And the synth keeps its name: a run drawn a port at a time still says
    // whose port it is.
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
///
/// The two runs answer different questions — what kind of thing, and what it
/// carries — and both had to survive the merge: a MIDI desk being wired has no
/// use for the audio half of either end, and that is a row per endpoint per
/// device once a bridge is plugged in.
///
/// The half worth guarding is that a narrowing empties a *side* rather than the
/// window. A filter reaching across both axes would take away the thing the
/// reader was holding the other axis against.
///
/// **Not covered here:** `routing-clear-filter`, which is the way out of a
/// narrowing made *in the grid* — a run's own name, or a line menu's "only
/// this" — and does not answer for these toggles. It reads `filter_from`, which
/// is a port, where these write `kinds`. Each toggle is its own way back, which
/// is what this asserts instead.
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

    // The kind, on one axis. The far axis is what says this narrowed a side
    // rather than the window.
    // Both signals off is what takes the machine off an axis now: there is no
    // devices switch, the word beside these two is a label.
    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(FROM_HEAD, 0).await?;
    driver.wait_count(TO_HEAD, to).await?;

    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(FROM_HEAD, from).await?;

    // And what it carries, which narrows the whole axis now rather than the
    // machine's end of it. Everything this fixture publishes is MIDI, so it is
    // the MIDI half that empties the side and the audio half that changes
    // nothing — and a run where both presses did the same thing would be one
    // press wearing two names.
    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(FROM_HEAD, 0).await?;
    driver.wait_count(TO_HEAD, to).await?;

    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(FROM_HEAD, from).await?;

    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.wait_count(FROM_HEAD, from).await?;
    driver.press_nth(FROM_AUDIO, 0).await?;

    // The far axis has a pair of its own, and the near one must not have moved
    // it: two runs sharing a state would look right until somebody narrowed
    // both.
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
