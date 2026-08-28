//! The window that lists what a control controller moves.
//!
//! **What is not here is a mapping.** Making one takes a message from a device
//! in the Controller role, and a suite that drives a real livemix has no MIDI
//! hardware to send one — see `livemix::audio::control::deliver_controllers`, which
//! is where that arc is tested with both ends held at once. What the browser can
//! be asked is everything up to the mapping: that the window opens, that it says
//! plainly when there is nothing in it, and that a control with nothing bound to
//! it does not pretend otherwise.

use e2e::prelude::*;

/// The MIDI row of the toolbar's windows menu, and the window it opens.
const MIDI_ENTRY: &str = "toolbar-midi";
const MIDI_WINDOW: &str = "[data-window='midi']";

/// The table, and what stands in it when there is nothing to list.
const MIDI_TABLE: &str = "[data-test='midi-table']";
const MIDI_EMPTY: &str = "[data-test='midi-table'] .entity-empty";

/// The two rows of the control menu this window is reached from.
const CONTROL_LEARN: &str = "[data-test='control-midi-learn']";
const CONTROL_MAPPINGS: &str = "[data-test='control-midi-mappings']";

/// A control drawn as waiting for a controller to move. By the attribute rather
/// than by the class, for the reason every other test here reaches for one: a
/// class is a stylesheet's business and this is a *state*.
const LEARNING: &str = "[data-learning='true']";

/// The menu a right-click opens, and a mute on an input strip to open it on:
/// a control like any other, and one that is a switch, so nothing has to be
/// measured to know it is there.
const MENU: &str = "[data-test='control-menu']";
const PORT_STRIP: &str = "strip[data-target-type='port']";
const PORT_MUTE: &str = "strip[data-target-type='port'] [data-test='mute']";

/// The pencil that unlocks the mixer, and the button it reveals. One strip is
/// made rather than the shipped desk being asked for, so that "the one input"
/// means something.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";

/// **The window opens and says what it holds**, which on a desk nobody has
/// mapped anything on is that it holds nothing.
///
/// The empty state is worth a test of its own here rather than being the
/// uninteresting half of another one: it is the state every desk starts in, and
/// it is the one place that says how to leave it.
#[tracing::instrument(skip_all)]
pub async fn the_mapping_window_says_when_nothing_is_mapped(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_TABLE, 1).await?;
    driver.wait_count(MIDI_EMPTY, 1).await?;

    driver.snapshot("midi-mappings").await?;
    Ok(())
}

/// **Learning, end to end: arm a control, touch a knob, and the mapping is
/// there.**
///
/// The one gesture the mapping window exists to serve, and the one that could
/// never be tested. Arming has been covered since the beginning; what happens
/// *next* has not, because the next thing is a real message through a real
/// transport and a session here runs `without_audio`.
///
/// `Session::send_midi` is what closes that: it enters where the backend enters,
/// so the desk hears it exactly as it would hear a knob, and it arrives **after**
/// the press that armed the control -- which is the whole reason seeding it at
/// startup could not do this.
///
/// **The assertion is that the mapping exists, not that the window redrew.** A
/// learn that armed and never wrote is the failure this guards, and it looks
/// identical from the control that was armed: the mark comes off either way.
#[tracing::instrument(skip_all)]
pub async fn a_learned_control_ends_up_mapped(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let before_strips = driver.find_all(By::Css(PORT_STRIP)).await?.len();

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    // **A delta, not a total.** This session asked for controllers, and a
    // controller owns a MIDI input: the desk already has theirs before this
    // adds one of its own.
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // **The strip this test made, not the first one on the desk.** This session
    // asked for controllers, and a controller owns a MIDI input: there are
    // strips here that belong to them, and the one being mapped is the one
    // added above.
    let mutes = driver.find_all(By::Css(PORT_MUTE)).await?;

    mutes
        .get(before_strips)
        .context("the strip this test made had no mute")?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    // A controller moved, from a device that has never been named. **That is
    // deliberate**: learning is how a controller becomes useful before anybody has
    // been to the settings page, and a mapping against an unnamed device is
    // exactly what a first-run desk produces.
    session.send_midi(Session::KEYS, &[0xb0, 7, 64]).await?;

    // Nothing is armed any more, because the message that arrived was taken.
    driver.wait_count(LEARNING, 0).await?;

    // And the mapping is in the window, which is the half arming alone cannot
    // show.
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(MIDI_EMPTY, 0).await?;
    driver.wait_count(TRIGGER_CHANNEL, 1).await?;

    // What it listens for is what was sent: controller 7 on channel 1.
    let number = driver.find_one_by(TRIGGER_NUMBER).await?.value().await?;
    ensure!(number == "7", "it learned controller {number:?}");

    Ok(())
}

/// The pair of meters a controller carries, and the two colours that tell them
/// apart.
const METERS: &str = "[data-test='controller-meters']";
const METER_IN: &str = "[data-test='controller-meters'] .meter.midi:not(.outgoing)";
const METER_OUT: &str = "[data-test='controller-meters'] .meter.midi.outgoing";

/// **A controller carries two meters wherever it is named**, and they are two
/// colours: what it says and what it is told.
///
/// A controller that is talking and one that is only being talked to look the same
/// in every table of numbers on the desk, and the question somebody has when a
/// fader is not moving is exactly which of those it is. So the pair is drawn
/// beside the name, in the two windows a controller is named in.
///
/// **Both bands, even where a side has no ports.** The fixture's controllers are
/// heard on one port each and told on none, so the outgoing band reads silence
/// -- which is the honest answer and is also what keeps the pair the same shape
/// wherever it appears: a meter that came and went would put every row after it
/// out of step.
#[tracing::instrument(skip_all)]
pub async fn a_controller_carries_two_meters(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // On the traffic window, where a row is a controller.
    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(SOURCE, 2).await?;
    driver.wait_count(METERS, 2).await?;
    driver.wait_count(METER_IN, 2).await?;
    driver.wait_count(METER_OUT, 2).await?;

    driver.snapshot("controller-meters").await?;

    // And on the controllers page, which is where a controller is made and named.
    driver.open_window("toolbar-controllers").await?;

    let rows = driver.find_all(By::Css(CONTROLLER_ROW)).await?.len();
    ensure!(rows > 0, "no controller was seeded");

    driver.wait_count(METERS, rows).await?;
    driver.wait_count(METER_IN, rows).await?;
    driver.wait_count(METER_OUT, rows).await?;

    Ok(())
}

/// The mark on a mapping nothing can ever arrive on, and the controllers page it
/// opens.
const DEAF: &str = "[data-test='midi-deaf']";
const CONTROLLERS_WINDOW: &str = "[data-window='controllers']";
const CONTROLLER_ROW: &str = "[data-test='controller']";
const CONTROLLER_REMOVE: &str = "[data-test='controller-remove']";
const CONTROLLER_REMOVE_CONFIRM: &str = "[data-test='controller-remove-confirm']";

/// **A mapping whose controller can no longer hear says so, and the mark is the
/// way to the controller that did it.**
///
/// A mapping is a row that looks perfectly correct whatever has happened to the
/// controller underneath it: the control is named, the trigger is filled in, and
/// nothing on it moves when the knob is turned because nothing is arriving at
/// all. There is no way to tell that from a wrong number by reading.
///
/// **One mark with one meaning.** The controller removed, the controller joined to
/// nothing, and the controller with no connection left in this mapping's protocol
/// are three reasons and one answer -- *nothing will ever arrive here* -- and
/// what somebody does about all three is the same: go to the controller. So the
/// mark is a press that goes there.
#[tracing::instrument(skip_all)]
pub async fn a_mapping_that_can_never_fire_says_so(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let before_strips = driver.find_all(By::Css(PORT_STRIP)).await?.len();

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    // **A delta, not a total.** This session asked for controllers, and a
    // controller owns a MIDI input: the desk already has theirs before this
    // adds one of its own.
    driver.wait_count(PORT_STRIP, before_strips + 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // **The strip this test made, not the first one on the desk.** This session
    // asked for controllers, and a controller owns a MIDI input: there are
    // strips here that belong to them, and the one being mapped is the one
    // added above.
    let mutes = driver.find_all(By::Css(PORT_MUTE)).await?;

    mutes
        .get(before_strips)
        .context("the strip this test made had no mute")?
        .context_click()
        .await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 1).await?;

    session.send_midi(Session::KEYS, &[0xb0, 7, 64]).await?;
    driver.wait_count(LEARNING, 0).await?;

    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(TRIGGER_CHANNEL, 1).await?;

    // **Unmarked while the controller can still hear it**, which is what makes the
    // count below mean something: a mark that were always there would say
    // nothing at all.
    driver.wait_count(DEAF, 0).await?;

    // **The controller taken away**, which is the strongest of the three reasons
    // and the one this session can drive. The fixture's controller names the two
    // ports `Session::send_midi` speaks on, and those are not ports of the desk
    // -- so it has no connection chips to press, and removing the row is how it
    // stops being able to hear.
    driver.open_window("toolbar-controllers").await?;
    driver.wait_count(CONTROLLERS_WINDOW, 1).await?;

    let rows = driver.find_all(By::Css(CONTROLLER_ROW)).await?.len();
    ensure!(rows > 0, "no controller was seeded to remove");

    driver.press_nth(CONTROLLER_REMOVE, 0).await?;

    // Asked about before it happens: a controller takes its ports with it and
    // orphans every mapping learned against it, which is what the prompt says.
    driver
        .find_one_by(CONTROLLER_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(CONTROLLER_ROW, rows - 1).await?;

    // And the row says so. Back through the toolbar, since the controllers window
    // is docked over it.
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;
    driver.wait_count(DEAF, 1).await?;

    driver.snapshot("midi-deaf").await?;

    // Pressing the mark goes to the controller, which is where every reason a row
    // is dead is put right.
    driver.press_nth(DEAF, 0).await?;
    driver.wait_count(CONTROLLERS_WINDOW, 1).await?;

    Ok(())
}

/// **A mapping can be told what to listen for, without the device in your
/// hands.**
///
/// Learning needs the knob: arm a control, touch it, and the desk writes down
/// what arrived. Somebody reading a controller's manual has no knob to touch, and
/// somebody fixing a mapping that answers to the wrong thing would have to make
/// it again. So the three fields are on the row.
///
/// **This is the first test of a mapping that exists at all**, and it needed a
/// fixture to be one: a mapping is made by a real message through a real
/// transport, which a session running `without_audio` has none of. Until
/// `Setup::mapped` the window could only be tested in the state where nothing
/// is mapped.
#[tracing::instrument(skip_all)]
pub async fn a_mapping_is_told_what_to_listen_for(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(MIDI_WINDOW, 1).await?;

    // There is one, which is the fixture doing its job: every other test of this
    // window has only ever seen the empty state.
    driver.wait_count(MIDI_EMPTY, 0).await?;
    driver.wait_count(TRIGGER_CHANNEL, 1).await?;

    // Seeded on channel 1, counted from one the way a manual counts it and from
    // zero on the wire.
    let channel = driver.find_one_by(TRIGGER_CHANNEL).await?;
    let before = channel.value().await?;
    ensure!(before == "1", "the seeded mapping read channel {before:?}");

    // Moved to a channel it was not on, which is the assertion: the row commits
    // what was typed rather than redrawing what it already said.
    channel.clear().await?;
    channel.send_keys("10\n").await?;

    driver
        .wait_until("the channel to take", async || {
            let now = driver.find_one_by(TRIGGER_CHANNEL).await?.value().await?;
            Ok(now == "10")
        })
        .await?;

    // And the number beside it is untouched, because a trigger is three fields
    // and setting one must say what the other two still are.
    let number = driver.find_one_by(TRIGGER_NUMBER).await?.value().await?;
    ensure!(number == "7", "the controller number moved to {number:?}");

    Ok(())
}

/// **A mapping lights up while the control it listens for is being touched.**
///
/// Mapping a controller by hand is reading a manual and typing numbers, and until
/// now the only way to find out whether they were the right numbers was to try
/// the knob and watch for something else to move. A row that answers is what
/// lets somebody sweep a controller and map it out.
///
/// **Matched on the trigger rather than on the mapping firing**, which is the
/// distinction that makes it useful while the numbers are still wrong: a mapping
/// off by a channel is not firing, and what a person needs to see is that the
/// desk heard the knob and *this* row is not the one that answers to it.
#[tracing::instrument(skip_all)]
pub async fn a_mapping_lights_up_while_its_control_moves(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(MIDI_ENTRY).await?;
    driver.wait_count(TRIGGER_CHANNEL, 1).await?;

    // Dark to begin with, which is what makes the wait below mean something.
    driver.wait_count(TOUCHED, 0).await?;

    // The very control it listens for: controller 7 on channel 1, from the
    // device the fixture mapped.
    session.send_midi(Session::KEYS, &[0xb0, 7, 64]).await?;
    driver.wait_count(TOUCHED, 1).await?;

    // And a different controller on the same device leaves it dark again, which
    // is the half that says the row is reading its *own* trigger rather than
    // lighting for any traffic at all.
    driver
        .wait_until("the light to go out", async || {
            Ok(driver.find_all(By::Css(TOUCHED)).await?.is_empty())
        })
        .await?;

    session.send_midi(Session::KEYS, &[0xb0, 9, 64]).await?;

    // Still dark: nothing listens for controller 9.
    driver.wait_count(TOUCHED, 0).await?;

    Ok(())
}

const TOUCHED: &str = "[data-test='midi-table'] .entity-row[data-touched='true']";

const TRIGGER_CHANNEL: &str = "[data-test='midi-trigger-channel']";
const TRIGGER_NUMBER: &str = "[data-test='midi-trigger-number']";

/// **A control with nothing bound to it offers to learn and nothing else.**
///
/// The mappings row is offered by a count, so a control that answers to nothing
/// must not draw one: a row leading to a window that would be empty of anything
/// about *this* control is a row that answers a question it cannot answer.
#[tracing::instrument(skip_all)]
pub async fn a_control_with_no_mapping_offers_only_to_learn(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.wait_count(CONTROL_LEARN, 1).await?;
    driver.wait_count(CONTROL_MAPPINGS, 0).await?;

    Ok(())
}

/// **The control being learned says so, and it is the only one that does.**
///
/// Arming is a mode the *server* is in — the browser asks, and an event says
/// what is armed — so this is also the whole of that round trip: a mark that
/// appeared without one would be the browser drawing its own hope.
///
/// On a strip rather than on a surface cell, which is the ordinary gesture and
/// the one that was silent: the pulse was put on the surface cell alone, so
/// right-clicking a mute on the mixer armed the desk and showed nothing.
#[tracing::instrument(skip_all)]
pub async fn the_control_being_learned_is_the_one_that_is_marked(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // Nothing is armed to begin with, which is what makes the count below mean
    // something.
    driver.wait_count(LEARNING, 0).await?;

    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;

    // Exactly one: the mute, and not the solo beside it or the fader under it.
    driver.wait_count(LEARNING, 1).await?;
    driver
        .wait_count(&format!("{PORT_MUTE}{LEARNING}")[..], 1)
        .await?;

    driver.snapshot("midi-learning").await?;

    // And the menu, reopened on it, offers the way out rather than the way in
    // again — which is the same state read back from the same place.
    driver.find_one_by(PORT_MUTE).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.find_one_by(CONTROL_LEARN).await?.click().await?;
    driver.wait_count(LEARNING, 0).await?;

    Ok(())
}

/// The traffic window: the toolbar row that opens it, the live table at the top
/// and the log at the bottom.
const TRAFFIC_ENTRY: &str = "toolbar-midi-monitor";
const TRAFFIC_WINDOW: &str = "[data-window='midi-monitor']";
const SOURCE: &str = "[data-test='midi-source']";
const SOURCE_CLEAR: &str = "[data-test='midi-source-clear']";
const SOURCE_ONLY: &str = "[data-test='midi-source-only']";
const CONTROL: &str = "[data-test='midi-control']";
const LINE: &str = "[data-test='midi-line']";
const SILENT: &str = "[data-test='midi-monitor-silent']";
const ALL: &str = "[data-test='midi-monitor-all']";
const CLEAR: &str = "[data-test='midi-monitor-clear']";

/// **A desk nobody has told about a device has heard nothing**, and says so
/// rather than drawing an empty table: the window opens on a fresh mixer and
/// the sentence it shows is the one that says what to do about it.
#[tracing::instrument(skip_all)]
pub async fn the_traffic_window_says_when_nothing_has_been_heard(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(TRAFFIC_WINDOW, 1).await?;

    driver.wait_count(SILENT, 1).await?;
    driver.wait_count(SOURCE, 0).await?;
    driver.wait_count(LINE, 0).await?;

    driver.snapshot("midi-traffic-empty").await?;

    Ok(())
}

/// **Every message, grouped by the device that sent it, and where each control
/// stands now.**
///
/// The whole of what the window is for, in the one arrangement that can prove
/// it: two controllers, so a window that filed everything under one source would
/// fail here where it would look right with one. The traffic is seeded
/// (`harness::Setup::midi`) because a message arrives on an ear a graph backend
/// stands up, and this suite runs without one.
#[tracing::instrument(skip_all)]
pub async fn traffic_is_grouped_by_the_device_that_sent_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;

    // Two controllers sent something, so there are two groups — and never the one
    // group a window that ignored the source would draw.
    driver.wait_count(SOURCE, 2).await?;

    // Every message is in the log, in the order it arrived.
    driver.wait_count(LINE, 6).await?;

    // And the live table is the *fold* of them: six messages, three controls.
    // The knob was swept three times and is one row, at where it ended up.
    //
    // **In control order and not in the order they were touched** — channel,
    // then kind, then number — which is what keeps a table readable while
    // somebody is playing: rows that sorted by recency would shuffle under the
    // eye of the person reading a value off one. So the key comes before the
    // knob here although it was turned first.
    driver
        .wait_texts(
            "[data-test='midi-control'] .midi-control-name",
            ["Ch 1, Note 60", "Ch 1, CC 7", "Ch 2, Note 36"],
        )
        .await?;

    driver
        .wait_texts(
            "[data-test='midi-control'] .midi-control-value",
            ["0", "100", "127"],
        )
        .await?;

    // A key that is down says so, and one that was let go does not. Both are in
    // the fixture, so this is the difference and not the default.
    let mut answers = Vec::new();

    for control in driver.find_all(By::Css(CONTROL)).await? {
        answers.push(control.attr("data-held").await?);
    }

    ensure!(
        answers == ["false", "false", "true"],
        "the table says {answers:?} about what is held"
    );

    driver.snapshot("midi-traffic").await?;

    Ok(())
}

/// **Pressing a source narrows the log to it**, which is the other half of
/// grouping: the table above is per device, and the list below is one stream
/// until somebody asks it not to be.
///
/// One log rather than a log per source, because the question a log answers is
/// usually about order — and two lists side by side is exactly where order
/// between devices is invisible.
#[tracing::instrument(skip_all)]
pub async fn the_log_narrows_to_one_source_and_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;
    driver.wait_count(LINE, 6).await?;

    // Both halves are narrowed, which is the point of narrowing: the whole
    // window becomes about one controller. The pads sent one message of the six,
    // and sources are drawn in name order -- Keys, then Pads.
    driver.press_nth(SOURCE_ONLY, 1).await?;
    driver.wait_count(LINE, 1).await?;
    driver.wait_count(SOURCE, 1).await?;

    // The press is a toggle, and the bar says the same thing a second way: a
    // narrowing whose only way off is the row that set it is one somebody has
    // to go back up for.
    driver.press_nth(SOURCE_ONLY, 0).await?;
    driver.wait_count(LINE, 6).await?;
    driver.wait_count(SOURCE, 2).await?;

    driver.press_nth(SOURCE_ONLY, 0).await?;
    driver.wait_count(LINE, 5).await?;
    driver.wait_count(SOURCE, 1).await?;

    driver.find_one_by(ALL).await?.click().await?;
    driver.wait_count(LINE, 6).await?;

    Ok(())
}

/// **The log can be thrown away, and throwing it away empties the desk rather
/// than the window.**
///
/// A clear already existed and nothing offered it: the restart guard empties
/// the ring when the desk's sequence goes backwards. So what is proved here is
/// the press and the wire under it -- and that what comes back is the *empty*
/// answer rather than the same six messages on the next poll, which is what a
/// window that cleared only itself would show.
///
/// **And it is the log alone**, which is the change. The two halves answer
/// different questions -- the log is the tail of what arrived, the table is
/// where every control is *now* -- and one press used to wipe both, so somebody
/// who wanted a controller's stale rows gone had to throw away the evidence of how
/// they got there. Each controller has a press of its own for the other half.
#[tracing::instrument(skip_all)]
pub async fn the_log_can_be_cleared_and_the_desk_forgets_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;

    // What the fixture sent, so that emptiness afterwards is a change and not
    // the state it started in.
    driver.wait_count(LINE, 6).await?;
    driver.wait_count(SOURCE, 2).await?;

    driver.find_one_by(CLEAR).await?.click().await?;

    // The window polls, so this is the desk's answer arriving rather than a
    // list emptied locally: a clear that had not reached the desk would be
    // refilled by the very next poll and this would flake rather than fail.
    driver.wait_count(LINE, 0).await?;

    // **And the controllers are still there, where they were.** Where a control
    // is was never something the log was holding, so clearing the log must not
    // take it -- that was one press answering two questions, and somebody who
    // wanted a controller's stale rows gone had to throw away the evidence of how
    // they got there.
    driver.wait_count(SOURCE, 2).await?;

    driver.snapshot("midi-traffic-cleared").await?;

    // The other half, per controller: forgetting where one controller's controls are
    // leaves the other alone.
    driver.press_nth(SOURCE_CLEAR, 0).await?;
    driver.wait_count(SOURCE, 1).await?;

    driver.press_nth(SOURCE_CLEAR, 0).await?;
    driver.wait_count(SOURCE, 0).await?;

    // And now it says so in the words for a desk that has heard nothing, which
    // is true again.
    driver.wait_count(SILENT, 1).await?;

    Ok(())
}

/// **The traffic window lists what the desk can *hear on*, not only what has
/// spoken.**
///
/// An empty window has several readings and no way to tell them apart: no
/// control port at all, one whose rule names hardware that is not plugged in,
/// one fed over a link and waiting, or one that is patched and simply silent.
/// Only the last is a fault. The log says what has *arrived*; the list says
/// what is *there*, and it is the second that makes the first legible.
///
/// **It lists control ports, where it used to list devices**, and the change is
/// the item: what this window shows is what arrives on a control port, so what
/// it has to list is the control ports. It leaned on the device *role* to say
/// which rows it would never show, and there is no role — every row it drew
/// would have read "never appears here".
///
/// **And there is no add press on it any more, which is the other half.** A
/// control port is a port of the desk: it is made where ports are made, which
/// is the routing matrix and the strip rail. An offer to conjure one from this
/// window would be a second door onto the same thing, free to disagree with the
/// first. The empty state says where the door is instead.
#[tracing::instrument(skip_all)]
pub async fn the_traffic_window_lists_the_ports_it_listens_on(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRAFFIC_ENTRY).await?;

    // Nothing has arrived, so the log half says so. That used to be the whole
    // window, and it is the blank this list exists to explain.
    driver.find_one_by(SILENT).await?;

    // And the list half says *why*: this desk has no control port, so there is
    // nothing for a controller to be patched into. A row here would be the window
    // claiming to listen on something.
    driver.wait_count(TRAFFIC_ROW, 0).await?;
    driver.wait_count(TRAFFIC_NONE, 1).await?;

    // No press to make one from here, which is the point: it is made where
    // ports are made.
    driver.wait_count(TRAFFIC_ADD, 0).await?;

    Ok(())
}

const TRAFFIC_ROW: &str = "[data-test='midi-devices-row'] .form-label";
/// What stands where the rows would, on a desk with no control port on it.
const TRAFFIC_NONE: &str = "[data-test='midi-devices-none']";
/// The press that used to name a device from this window. Asserted *absent*
/// now; see the test above.
const TRAFFIC_ADD: &str = "[data-test='midi-devices-add']";

/// Naming hardware is a press that opens a menu, on the channel the rule is
/// written on: the trigger opens it and a row in it writes the rule.
const ADD_DEVICE: &str = "[data-test='rule-hardware']";
const OFFERED: &str = "[data-test='rule-hardware-row']";

/// The mixer presses this test drives to get a port and its rules on screen.
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const RULES_WINDOW: &str = "[data-window^='rules:']";
const RULE_INPUT: &str = "[data-test='rule-input']";

/// **A MIDI device is not a node, and the menu has to say the device's name.**
///
/// PipeWire's ALSA sequencer bridge publishes one node — `Midi-Bridge` — and
/// hangs every MIDI device on the machine off it as port pairs. A list built by
/// node offered a single row called *Midi-Bridge*, which is not a device
/// anybody has: the keyboard could not be named, and the rule that row stored
/// named every other keyboard with it.
///
/// **What a press writes is a rule on a port**, which is the change since this
/// was first written: naming a device used to store a `midi-device` row that
/// nothing on the server read. Hardware is reached by a rule on a port of the
/// desk, so that is what the menu writes, in the window where every other rule
/// is written and editable by hand afterwards.
///
/// The graph is seeded (`harness::Setup::graph`) because a session here runs
/// without a backend and a graph is written by nothing else.
#[tracing::instrument(skip_all)]
pub async fn a_bridged_keyboard_is_offered_by_its_own_name(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(PORT_MENU, 0, "rules").await?;
    driver.wait_count(RULES_WINDOW, 1).await?;

    // Nothing is named yet, which is what makes the count below mean something.
    driver.wait_count(RULE_INPUT, 0).await?;

    driver.press_nth(ADD_DEVICE, 0).await?;

    // Each device on the bridge, by the name it goes by — and the bridge
    // itself is not one of them.
    driver
        .wait_texts(OFFERED, [Session::THROUGH, Session::KEYBOARD])
        .await?;

    // The keyboard is the second row, and the press on it writes a rule naming
    // that device and not the bridge.
    driver.press_nth(OFFERED, 1).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    // Asked again, because picking closes the menu: what is still on offer is
    // the one that was not pressed, since the rule just written claims the
    // other.
    driver.press_nth(ADD_DEVICE, 0).await?;
    driver.wait_texts(OFFERED, [Session::THROUGH]).await?;

    driver.snapshot("midi-devices").await?;

    Ok(())
}

/// The network tab, and what is on it before anybody has joined anything.
const SETTINGS_ENTRY: &str = "toolbar-settings";
const NETWORK_TAB: &str = "[data-test='settings-tab-network']";
const UDP: &str = "[data-test='peers-udp']";
const UDP_PORT: &str = "[data-test='peers-udp-port']";
const UDP_HOST: &str = "[data-test='peers-udp-host']";
const UDP_HOST_MENU: &str = "[data-test='peers-udp-host-menu']";
const UDP_HOST_ROW: &str = "[data-test='peers-udp-host-row']";
const UDP_HOST_CUSTOM: &str = "[data-test='peers-udp-host-custom']";
const UDP_UNBOUND: &str = "[data-test='peers-udp-unbound']";
const JITTER_NONE: &str = "[data-test='peers-jitter-0']";
const OWN_KEY: &str = "[data-test='peers-own-key']";
const PEER: &str = "[data-test='peer']";
const ADD_ADDRESS: &str = "[data-test='peer-add-address']";
const ADD_KEY: &str = "[data-test='peer-add-key']";
const ADD: &str = "[data-test='peer-add']";
/// The ghost at the foot of the list, which is where a peer is made: the fields
/// are the row it will be and they are not there until it is asked for.
const ADD_OPEN: &str = "[data-test='peer-add-open']";
const REMOVE: &str = "[data-test='peer-remove']";
/// Removing a peer takes an address and a credential off the desk, so the press
/// arms a question rather than doing it.
const REMOVE_CONFIRM: &str = "[data-test='peer-remove-confirm']";

/// **A setting that is not in force yet is greyed rather than gone.**
///
/// The port and the jitter depth used to appear only once UDP was on, which
/// made switching it on grow rows underneath the switch: a page that rearranges
/// itself as it is used, and two settings nobody knew were coming. So what this
/// asserts is that they are on the page while it is off, disabled, and that the
/// switch is what releases them.
///
/// The address is asserted through the menu rather than by reading the button,
/// because the menu is the half that is shared with the Address page: a press
/// opens it, a row picks, and the setting says what was picked. A test that only
/// read the button would pass against a menu that never opened.
#[tracing::instrument(skip_all)]
pub async fn udp_settings_are_disabled_rather_than_hidden(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(NETWORK_TAB).await?.click().await?;

    // Named once and asked twice, because the whole assertion is that the same
    // three controls read one way before the switch and the other way after.
    let port_off = format!("{UDP_PORT}:disabled");
    let jitter_off = format!("{JITTER_NONE}:disabled");
    let host_off = format!("{UDP_HOST}:disabled");

    // Off is where a machine starts, and the two settings it governs are on the
    // page all the same. Counted as *disabled* rather than merely present: the
    // whole point is that they can be read and not touched.
    driver.wait_count(UDP_PORT, 1).await?;
    driver.wait_count(&port_off, 1).await?;
    driver.wait_count(&jitter_off, 1).await?;
    driver.wait_count(&host_off, 1).await?;

    // And the port says what would be opened while it is still shut, which is
    // the number somebody checks a firewall against before deciding to.
    // What the field *holds*, not what the markup said: a control's value is a
    // DOM property, and the attribute is only ever what it started as.
    let offered = driver.find_one_by(UDP_PORT).await?.value().await?;
    ensure!(
        offered == "8141",
        "the port that would be taken is not shown while UDP is off: {offered}"
    );

    driver.find_one_by(UDP).await?.click().await?;

    // The switch releases all three.
    driver.wait_count(&port_off, 0).await?;
    driver.wait_count(&jitter_off, 0).await?;
    driver.wait_count(&host_off, 0).await?;

    // The address is picked from a menu, and the menu is not up until it is
    // asked for.
    driver.wait_count(UDP_HOST_MENU, 0).await?;
    driver.find_one_by(UDP_HOST).await?.click().await?;
    driver.wait_count(UDP_HOST_MENU, 1).await?;

    // Two named choices at least, before whatever interfaces this machine has:
    // every interface, and this machine only.
    let rows = driver.find_all_texts(UDP_HOST_ROW).await?;
    ensure!(
        rows.len() >= 2,
        "the address menu offered nothing to pick: {rows:?}"
    );

    // Picking closes it and the setting says what was picked. The loopback row,
    // because it is the one choice every machine running this suite certainly
    // has — and it is spelled `localhost`, a name rather than a number, which is
    // the case an implementation that parsed the stored address would refuse.
    let loopback = rows
        .iter()
        .position(|row| row.contains(api::Bind::LOOPBACK))
        .context("the address menu offered no loopback row")?;

    driver.press_nth(UDP_HOST_ROW, loopback).await?;

    driver.wait_count(UDP_HOST_MENU, 0).await?;
    driver.wait_texts(UDP_HOST, [api::Bind::LOOPBACK]).await?;

    driver.snapshot("udp").await?;

    // And putting it back the way it was found leaves the page for the next
    // test: this suite drives one server, so a switch left on is a switch the
    // test after this one starts with.
    driver.find_one_by(UDP).await?.click().await?;
    driver.wait_count(&port_off, 1).await?;

    Ok(())
}

/// **A UDP address that cannot be opened says so on the page.**
///
/// This is a gap the live rebind opened rather than one it inherited. The socket
/// used to be bound once as livemix started, so a bad address cost nothing until
/// the next restart; now that it is opened when the setting is, a machine can
/// sit with UDP switched on and nothing listening at all. Without this banner
/// that machine looks exactly like one that is working — the failure is silent
/// by construction, because signal simply carries on over the control socket.
///
/// `192.0.2.1` is TEST-NET-1 from RFC 5737, reserved for documentation and
/// guaranteed not to be an address this or any machine actually has. A made-up
/// private address would work until the day the suite ran on a machine that had
/// it.
///
/// The recovery half is asserted too, and it is the half that would rot: the
/// banner going away needs the *server* to have rebound and said so, where the
/// banner appearing only needs it to have failed.
#[tracing::instrument(skip_all)]
pub async fn a_udp_address_that_cannot_be_opened_says_so(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(NETWORK_TAB).await?.click().await?;

    // Nothing to say while UDP is off, which is what makes the count below mean
    // something.
    driver.wait_count(UDP_UNBOUND, 0).await?;

    driver.find_one_by(UDP).await?.click().await?;

    // **Pin an address, then go back to every interface on the same port.**
    //
    // This is here because it did not work. The socket is replaced by binding
    // the new one before letting the old one go, so that nothing in flight is
    // lost — and two sockets cannot hold one port, with a wildcard address
    // conflicting with a specific one on it exactly as two specifics would. So
    // `0.0.0.0:8141` could not be bound while `127.0.0.1:8141` was still up, it
    // failed closed, and going back to every interface after pinning one
    // stopped datagrams instead of restoring them.
    //
    // It is asserted before the failure case below rather than after, because it
    // is the case somebody reaches by *undoing* — and an undo that breaks the
    // thing it was meant to restore is worse than the mistake it was undoing.
    pick_host(driver, api::Bind::LOOPBACK).await?;
    driver.wait_count(UDP_UNBOUND, 0).await?;

    pick_host(driver, api::Bind::ANY).await?;
    driver.wait_count(UDP_UNBOUND, 0).await?;

    driver.find_one_by(UDP_HOST).await?.click().await?;
    driver.wait_count(UDP_HOST_MENU, 1).await?;

    // Enter commits, which is what `onchange` answers to: a field still being
    // typed into has not been decided.
    driver
        .find_one_by(UDP_HOST_CUSTOM)
        .await?
        .send_keys("192.0.2.1\u{e007}")
        .await?;

    // Said, and not at once: the server reports what is bound on a clock, so
    // this is waiting for livemix to have tried and failed rather than for the
    // page to have redrawn.
    driver.wait_count(UDP_UNBOUND, 1).await?;

    driver.snapshot("udp-unbound").await?;

    // And it goes when the address is one this machine has. The server has to
    // rebind and say so for this to pass, so it asserts the recovery rather than
    // just the complaint.
    pick_host(driver, api::Bind::ANY).await?;
    driver.wait_count(UDP_UNBOUND, 0).await?;

    // Left as it was found, since this suite drives one server.
    driver.find_one_by(UDP).await?.click().await?;

    Ok(())
}

/// Pick one of the offered addresses out of the UDP address menu.
///
/// By the address it stores rather than by the row's position, because the rows
/// between the two named ones are whatever interfaces the machine running the
/// suite happens to have.
async fn pick_host(driver: &TestDriver, address: &str) -> Result<()> {
    driver.find_one_by(UDP_HOST).await?.click().await?;
    driver.wait_count(UDP_HOST_MENU, 1).await?;

    let rows = driver.find_all_texts(UDP_HOST_ROW).await?;

    let row = rows
        .iter()
        .position(|row| row.contains(address))
        .with_context(|| format!("the address menu offered no {address} row"))?;

    driver.press_nth(UDP_HOST_ROW, row).await?;
    driver.wait_count(UDP_HOST_MENU, 0).await?;
    Ok(())
}

/// **A machine has a key before anybody goes looking for it**, and joining one
/// is three fields and a press.
///
/// The key is the half people get wrong: it is generated by the *server* at
/// startup, because it is what somebody copies and pastes into the other
/// machine — a page that offered to make one would be a step nobody could be
/// expected to guess at. So what this asserts first is that it is simply there.
///
/// Only this end of the link, because that is the whole of what a browser can
/// see: whether the far end answers is the connection's business, and it has
/// nowhere to answer from in a suite that drives one server.
#[tracing::instrument(skip_all)]
pub async fn a_peer_is_joined_with_an_address_and_a_key(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(NETWORK_TAB).await?.click().await?;

    let key = driver.find_one_by(OWN_KEY).await?.text().await?;
    ensure!(!key.is_empty(), "the machine has no key to be joined with");

    // Nothing is joined yet, which is what makes the count below mean
    // something.
    driver.wait_count(PEER, 0).await?;

    // An address alone is not a peer: a knock with no credential is one that
    // will be refused, so the press that would store it is not offered.
    // Enter commits each field, which is what `onchange` answers to: a field
    // still being typed into has not been decided, and a form that stored every
    // keystroke would be one that wrote a peer for every prefix of an address.
    driver.find_one_by(ADD_OPEN).await?.click().await?;

    driver
        .find_one_by(ADD_ADDRESS)
        .await?
        .send_keys("stage-left:8140\u{e007}")
        .await?;

    driver
        .find_one_by(ADD_KEY)
        .await?
        .send_keys("hunter2\u{e007}")
        .await?;

    driver.find_one_by(ADD).await?.click().await?;

    driver.wait_count(PEER, 1).await?;

    // Unnamed, so the row is *headed* by the address rather than drawing it
    // twice: what a name and a reading that were both the address looked like
    // is a row saying one thing in two columns.
    driver.wait_count("[data-test='peer-address']", 0).await?;
    driver
        .wait_texts("[data-test='peer'] .entity-name", ["stage-left:8140"])
        .await?;

    // And it says where it stands from the moment it exists. **Not reachable**
    // rather than nothing: `stage-left` is not a machine, so this is livemix
    // having tried and failed, which is a state and not an absence.
    driver
        .wait_until(
            format_args!("the peer to report where it stands"),
            async || {
                let states = driver.find_all_texts("[data-test='peer-state']").await?;
                Ok(states.len() == 1 && states[0] != "Connecting")
            },
        )
        .await?;

    driver.snapshot("peers").await?;

    // And it is this machine's own instruction rather than a relationship, so
    // taking it away is a press on this end and nothing else.
    driver.find_one_by(REMOVE).await?.click().await?;
    driver.find_one_by(REMOVE_CONFIRM).await?.click().await?;
    driver.wait_count(PEER, 0).await?;

    Ok(())
}

/// **Two mixers join, and the link says so on both counts: up, and then gone.**
///
/// The whole of what this phase is for. Nothing carries signal yet, and that is
/// the point — a link that comes up, stays up, and tells the truth about which
/// of those it is doing is worth having before anything depends on it being
/// fast, and it is what makes every phase after this debuggable.
///
/// Driven from one browser against two servers, because that is how a link is
/// actually made: somebody reads one machine's key and types it into the other.
/// The far end is a whole livemix rather than a stub, since what is being
/// checked is two of them agreeing — a stub would be this suite's own idea of
/// what livemix answers, which is the one thing a test of a protocol must not
/// be written against.
#[tracing::instrument(skip_all)]
pub async fn two_mixers_join_and_say_when_one_goes(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let far = session.peer();

    let key = far.peer_key().await?;

    let address = format!("localhost:{}", far.port());

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(NETWORK_TAB).await?.click().await?;

    driver.find_one_by(ADD_OPEN).await?.click().await?;

    driver
        .find_one_by(ADD_ADDRESS)
        .await?
        .send_keys(&format!("{address}\u{e007}"))
        .await?;

    driver
        .find_one_by(ADD_KEY)
        .await?
        .send_keys(&format!("{key}\u{e007}"))
        .await?;

    driver.find_one_by(ADD).await?.click().await?;
    driver.wait_count(PEER, 1).await?;

    wait_peer_state(driver, "connected").await?;
    driver.snapshot("peers-connected").await?;

    // And the far end going takes the link with it — reported rather than
    // pruned: the row stays, because what is stored is the name and not the
    // connection.
    session.stop_peer().await?;

    wait_peer_state(driver, "down").await?;
    driver.wait_count(PEER, 1).await?;

    // **And it comes back on its own.** The same machine — the same address and
    // the same key — and nothing here is re-configured: the row was never
    // removed, because what is stored is the name and not the connection.
    session.start_peer().await?;
    wait_peer_state(driver, "connected").await?;

    Ok(())
}

/// Wait until the one configured peer reports the state named.
///
/// By the attribute rather than the words, which are the reader's language: what
/// is being asserted is where the link stands, not what English calls it.
async fn wait_peer_state(driver: &TestDriver, state: &str) -> Result<()> {
    driver
        .wait_until(format_args!("the link to report {state}"), async || {
            let found = driver.find_all(By::Css("[data-test='peer-state']")).await?;

            let mut states = Vec::new();

            for element in found {
                states.push(element.attr("data-state").await?);
            }

            Ok(states == [state])
        })
        .await
}

/// **A bridge's MIDI ports are each their own row, and the side can be filtered
/// to them.**
///
/// Two halves of one argument. Collapsing a node's ports into the node is right
/// for audio -- eight channels of an interface is one device said eight times,
/// and nobody wires them one at a time. It is wrong for MIDI, because **every
/// MIDI device on a Linux machine arrives as ports *on* a node**: the sequencer
/// bridge publishes one `Midi-Bridge` and hangs every keyboard off it, so the
/// node is not a device and the ports are. Collapsed, the row stands for
/// something nobody owns.
///
/// And uncollapsed, the side grows a row per endpoint per device -- so the
/// filter is what keeps it worth reading for somebody wiring audio.
#[tracing::instrument(skip_all)]
pub async fn midi_ports_are_their_own_rows_and_can_be_filtered_to(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(GRAPH_INPUTS).await?;

    // The bridge publishes several devices, and each of their ports is a row of
    // its own rather than one row saying `Midi-Bridge`.
    let all = driver.find_all(By::Css(SOURCE_ROW)).await?.len();
    ensure!(all > 1, "the graph side drew {all} rows");

    // Narrowed to MIDI, and there is still something there: the fixture is a
    // bridge, so every row on this side is one of its endpoints.
    driver.find_one_by(SIGNALS_MIDI).await?.click().await?;
    let midi = driver.find_all(By::Css(SOURCE_ROW)).await?.len();
    ensure!(midi > 0, "narrowed to MIDI the side drew nothing");

    // And narrowed to audio it is *fewer*, which is the assertion: the filter
    // reads the port rather than passing everything through.
    driver.find_one_by(SIGNALS_AUDIO).await?.click().await?;

    driver
        .wait_until("the audio side to drop the MIDI rows", async || {
            let audio = driver.find_all(By::Css(SOURCE_ROW)).await?.len();
            Ok(audio < all)
        })
        .await?;

    // Put back, so the corner control is a filter and not a one-way door.
    driver.find_one_by(SIGNALS_ALL).await?.click().await?;

    driver
        .wait_until("every row to come back", async || {
            Ok(driver.find_all(By::Css(SOURCE_ROW)).await?.len() == all)
        })
        .await?;

    Ok(())
}

/// The corner of the matrix, which belongs to neither axis and so is where a
/// control about the whole of one side stands.
const SIGNALS_ALL: &str = "[data-window^='graph:in'] [data-test='graph-signals-all']";
const SIGNALS_AUDIO: &str = "[data-window^='graph:in'] [data-test='graph-signals-audio']";
const SIGNALS_MIDI: &str = "[data-window^='graph:in'] [data-test='graph-signals-midi']";

/// The two windows a graph port is wired from, one per side of the desk.
const GRAPH_INPUTS: &str = "toolbar-graph-inputs";
const GRAPH_OUTPUTS: &str = "toolbar-graph-outputs";

/// One row of either, which is one port out in the graph. Scoped to its own
/// window, because both are open at once by the end of the test and a row read
/// off the document would be either of them.
const SOURCE_ROW: &str = "[data-window^='graph:in'] [data-test='graph-row']";
const DESTINATION_ROW: &str = "[data-window^='graph:out'] [data-test='graph-row']";

/// The press that makes a MIDI channel rather than an audio one: the other kind
/// is a right-click away, on the same button.
const ADD_OUTPUT: &str = "[data-test='add-output']";
const ADD_MIDI: &str = "[data-test='add-signal-midi']";

/// **What one mixer offers, the other draws — and both directions cross.**
///
/// The whole of phase 4 as far as a browser can see it. Two real livemixes over
/// a real socket: one says what its MIDI ports are, the other draws them as a
/// box in its patchbay, and each of the two ends up in the window for its own
/// direction. What this end takes in is somewhere the far end can send to, so it
/// arrives as a *destination*; what it sends arrives as a *source*. Read the
/// wrong way round, both would land in one window and the other would be empty,
/// which is the one failure nothing else here would notice.
///
/// **Signal itself is not asserted, and cannot be**: this suite runs its servers
/// without audio, so no cycle runs and there is nothing to put into a port. That
/// half is held at both ends in `livemix::network::engine`, where a run put in
/// one side comes out the other, and in `peer::offering`, where the numbering
/// that keeps two pipes apart is decided.
#[tracing::instrument(skip_all)]
pub async fn a_peers_ports_are_drawn_on_both_sides(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    let far = session.peer();
    let key = far.peer_key().await?;
    let address = format!("localhost:{}", far.port());

    // The far machine first, because a mixer with nothing on it offers nothing:
    // an offer is one of the offering desk's own ports, so a desk with no MIDI
    // on it has nothing to say and says nothing.
    let near = driver
        .visit(&format!("http://localhost:{}/", far.port()))
        .await?;

    add_midi_channels(driver).await?;

    // And back to the machine this test is about, which needs ports of its own:
    // the patchbay's columns are this desk's, and a window with no columns draws
    // no rows to put ticks against.
    driver.visit(&near).await?;
    add_midi_channels(driver).await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(NETWORK_TAB).await?.click().await?;

    driver.find_one_by(ADD_OPEN).await?.click().await?;

    driver
        .find_one_by(ADD_ADDRESS)
        .await?
        .send_keys(&format!("{address}\u{e007}"))
        .await?;

    driver
        .find_one_by(ADD_KEY)
        .await?
        .send_keys(&format!("{key}\u{e007}"))
        .await?;

    driver.find_one_by(ADD).await?.click().await?;
    wait_peer_state(driver, "connected").await?;

    // What the far end sends, which is one of its outputs: drawn on the side
    // that takes signal in.
    driver.open_window(GRAPH_INPUTS).await?;
    driver.wait_count(SOURCE_ROW, 1).await?;
    let source = one_row(driver, SOURCE_ROW).await?;

    // And what it accepts, which is one of its inputs: drawn on the side that
    // sends signal out.
    driver.open_window(GRAPH_OUTPUTS).await?;
    driver.wait_count(DESTINATION_ROW, 1).await?;
    let destination = one_row(driver, DESTINATION_ROW).await?;

    // One box, not two: a peer is one node in the patchbay, exactly as an
    // interface is — and it stands on *both* sides, which is what says the two
    // directions of what it offers were read the right way round.
    assert_eq!(source, destination, "the two rows named two peers");
    assert!(!source.is_empty(), "the row named no peer at all");

    driver.snapshot("peer-ports").await?;
    Ok(())
}

/// Make one MIDI input and one MIDI output on whichever desk is on screen.
async fn add_midi_channels(driver: &TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;

    for add in [ADD_INPUT, ADD_OUTPUT] {
        driver.find_one_by(add).await?.context_click().await?;
        driver.find_one_by(ADD_MIDI).await?.click().await?;
    }

    driver.wait_count(PORT_STRIP, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// The node the one row on screen names.
///
/// The *node* rather than the port on it, because a row collapsed is the whole
/// device and names no one port of it — which is how the patchbay draws anything
/// nobody has opened out. Which port is which is asserted where it is decided,
/// in `network::remote`.
async fn one_row(driver: &TestDriver, by: &str) -> Result<String> {
    let row = driver.find_one_by(by).await?;
    row.attr("data-node").await
}
