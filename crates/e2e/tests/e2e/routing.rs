//! The routing window: **one matrix**, every source down the side against every
//! destination across the top, and the pairings the model has no route for drawn
//! and greyed rather than left out.

use e2e::TestDriver;
use e2e::prelude::*;

/// The mixer's Edit toggle, and the presses that make ports while it is
/// unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const ADD_OUTPUT: &str = "[data-test='add-output']";

/// Every port strip, whichever side it is on: what a press of either button
/// above is waited for.
const PORT_STRIPS: &str = "strip[data-target-type='port']";

/// The matrix, and the crosspoints in it **by the kind of route each would
/// make** — the sections are gone, so what tells a send from a direct out is the
/// two ends the cell joins. `.on` and `.off` are the toggle's own classes, which
/// is how a made route is told from an offered one.
const MATRIX: &str = "[data-test='routing-matrix']";
/// The ghosts where the next line on either axis goes, which is where a port is
/// made now that the bar has no add buttons on it.
const ADD_FROM: &str = "[data-test='routing-add-from']";
const ADD_TO: &str = "[data-test='routing-add-to']";
/// What the ghost offers: one press and a menu, rather than a button per kind
/// standing in a bar over the grid.
const ADD_MENU_PORT: &str = "[data-test='routing-add-port']";
const ADD_MENU_MIDI: &str = "[data-test='routing-add-midi']";
/// And the middle of a route, which the same menu makes: a bus is one of the
/// things a line on either axis stands for.
const ADD_MENU_BUS: &str = "[data-test='routing-add-bus']";

/// One bus, on each of the axes it stands on.
const FROM_BUS: &str = "[data-test='routing-line'][data-kind='bus'][data-axis='from']";
const TO_BUS: &str = "[data-test='routing-line'][data-kind='bus'][data-axis='to']";
/// One destination line, which is what a column of the matrix is: what a port
/// made from the ghost is counted by.
const TO_LINE: &str = "[data-test='routing-line'][data-axis='to']";
const DIRECT_CELL: &str = "[data-test='routing-direct-cell'] .link-toggle";
const DIRECT_ON: &str = "[data-test='routing-direct-cell'] .link-toggle.on";
const DIRECT_OFF: &str = "[data-test='routing-direct-cell'] .link-toggle.off";
const SEND_CELL: &str = "[data-test='routing-send-cell'] .link-toggle";
const DELIVER_CELL: &str = "[data-test='routing-deliver-cell'] .link-toggle";

/// A pairing the model has no route for, which is most of the rectangle: a bus
/// into a bus, an effect's output into a detector.
const VOID_CELL: &str = "[data-test='routing-void']";

/// The press on a run's name that opens it out into its channels. Scoped by axis
/// and kind, since one thing is one press wherever it stands and a bus stands on
/// both axes.
const OPEN: &str = "[data-test='routing-open']";
const OPEN_SOURCE_PORT: &str = "[data-axis='from'][data-kind='port'] [data-test='routing-open']";
const OPEN_DEST_PORT: &str = "[data-axis='to'][data-kind='port'] [data-test='routing-open']";

/// Make `inputs` input ports and `outputs` output ports, leaving the controller
/// locked again afterwards.
async fn add_ports(driver: &TestDriver, inputs: usize, outputs: usize) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;

    for n in 1..=inputs {
        driver.find_one_by(ADD_INPUT).await?.click().await?;
        driver.wait_count(PORT_STRIPS, n).await?;
    }

    for n in 1..=outputs {
        driver.find_one_by(ADD_OUTPUT).await?.click().await?;
        driver.wait_count(PORT_STRIPS, inputs + n).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// One mono input against one mono output is one crosspoint of the matrix, and
/// pressing it is the whole of making a direct out.
#[tracing::instrument(skip_all)]
pub async fn a_direct_out_is_one_tick_between_two_ports(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;

    // And all of it is one grid: the rows are `display: contents`, so every tick
    // in the window stands in a column that begins at the same place.
    driver.wait_count(MATRIX, 1).await?;

    // One source channel against one destination channel, and nothing
    // routed until it is pressed.
    driver.wait_count(DIRECT_CELL, 1).await?;
    driver.wait_count(DIRECT_OFF, 1).await?;

    driver.press_nth(DIRECT_CELL, 0).await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    // And it is the server's, not the page's: a reload is the only way to ask what
    // was stored. Waited for by the matrix rather than `data-page`, which is
    // written by the mixer — the routing window comes back in front of it.
    driver.reload().await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    // Unticking the last cell is how a direct out is broken, exactly as it
    // is for a bus's own destination — there is no separate switch.
    driver.press_nth(DIRECT_CELL, 0).await?;
    driver.wait_count(DIRECT_OFF, 1).await?;

    Ok(())
}

/// Make the first `count` port strips stereo, from the edit window each strip's
/// menu opens.
async fn make_stereo(driver: &TestDriver, count: usize) -> Result<()> {
    for index in 0..count {
        driver
            .strip_menu(
                &format!("{PORT_STRIPS} [data-test='strip-menu']"),
                index,
                "config",
            )
            .await?;
        driver.choose("kind", "stereo").await?;
    }

    Ok(())
}

/// **A stereo thing is one line until it is opened, and a tick on it routes the
/// obvious way.**
#[tracing::instrument(skip_all)]
pub async fn a_stereo_thing_is_one_row_until_it_is_opened(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;
    make_stereo(driver, 2).await?;

    driver.open_window("toolbar-routing").await?;

    // One row against one column, whatever either of them is carrying.
    driver.wait_count(DIRECT_CELL, 1).await?;
    driver.wait_count(DIRECT_OFF, 1).await?;

    driver.press_nth(DIRECT_CELL, 0).await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    // And it is the server's, not the page's.
    driver.reload().await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    // Opened on the source alone, the one press reads as both of its channels
    // going somewhere: the fold sends left to left and right to right.
    driver.press_nth(OPEN_SOURCE_PORT, 0).await?;
    driver.wait_count(DIRECT_CELL, 2).await?;
    driver.wait_count(DIRECT_ON, 2).await?;

    // Opened on both, it is the diagonal it always was, and the two corners it
    // does not make are there to be pressed.
    driver.press_nth(OPEN_DEST_PORT, 0).await?;
    driver.wait_count(DIRECT_CELL, 4).await?;
    driver.wait_count(DIRECT_ON, 2).await?;
    driver.wait_count(DIRECT_OFF, 2).await?;

    driver.snapshot("routing-opened").await?;

    Ok(())
}

/// **How far a matrix has been unfolded is the session's, not the page's.**
#[tracing::instrument(skip_all)]
pub async fn what_the_matrix_has_opened_out_is_the_sessions(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;
    make_stereo(driver, 2).await?;

    driver.open_window("toolbar-routing").await?;

    // One row against one column until either end is opened out.
    driver.wait_count(DIRECT_CELL, 1).await?;

    driver.press_nth(OPEN_SOURCE_PORT, 0).await?;
    driver.press_nth(OPEN_DEST_PORT, 0).await?;
    driver.wait_count(DIRECT_CELL, 4).await?;

    driver.reload().await?;
    driver.wait_count(DIRECT_CELL, 4).await?;

    // And putting them back is stored too: a window that only ever remembered
    // being opened would be one that could not be tidied.
    driver.press_nth(OPEN_SOURCE_PORT, 0).await?;
    driver.press_nth(OPEN_DEST_PORT, 0).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    driver.reload().await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    Ok(())
}

/// A stereo port opened out is routed a channel at a time on both axes, so two
/// stereo ports meet in four crosspoints and each is its own decision.
#[tracing::instrument(skip_all)]
pub async fn a_direct_out_is_routed_a_channel_at_a_time(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;
    make_stereo(driver, 2).await?;

    driver.open_window("toolbar-routing").await?;

    // Both ends opened out, which is what makes the four crosspoints exist.
    driver.press_nth(OPEN_SOURCE_PORT, 0).await?;
    driver.press_nth(OPEN_DEST_PORT, 0).await?;

    // Two by two.
    driver.wait_count(DIRECT_CELL, 4).await?;
    driver.wait_count(DIRECT_OFF, 4).await?;

    // Left in to right out, and nothing else. A pairing the natural fold does
    // not make is exactly a hard pan, which is half of what this matrix is for.
    driver.press_nth(DIRECT_CELL, 1).await?;
    driver.wait_count(DIRECT_ON, 1).await?;
    driver.wait_count(DIRECT_OFF, 3).await?;

    Ok(())
}

/// **What cannot be joined is drawn and greyed, not left out.**
#[tracing::instrument(skip_all)]
pub async fn a_pairing_with_no_route_is_drawn_and_greyed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;

    // The input feeds the bus, the bus delivers to the output, and the input
    // reaches the output on its own.
    driver.wait_count(SEND_CELL, 1).await?;
    driver.wait_count(DELIVER_CELL, 1).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    // And the bus against itself is a cell that is not a decision.
    driver.wait_count(VOID_CELL, 1).await?;

    // Which is not a toggle at all: there is nothing in one to press.
    driver
        .wait_count(&format!("{VOID_CELL} .link-toggle"), 0)
        .await?;

    driver.snapshot("routing-matrix").await?;

    // The bus is stereo, and one press opens it on **both** axes: what is opened
    // is the thing, not the row. So the square it meets itself in grows with it.
    driver.press_nth(OPEN, 0).await?;
    driver.wait_count(VOID_CELL, 4).await?;
    driver.wait_count(SEND_CELL, 2).await?;
    driver.wait_count(DELIVER_CELL, 2).await?;

    Ok(())
}

/// The filters on the matrix: one run of icon presses per side, each standing
/// against the first row or column it narrows. An effect is not among them,
/// being a detail of a channel rather than a kind of thing on an axis.
///
/// A port is named by the direction it runs in rather than by the side it is
/// on, since both directions stand on both axes: the two below are each axis's
/// own side — what the rows route from, and what the columns route into.
const FROM_INPUTS: &str = "[data-test='routing-from-inputs']";
const FROM_OUTPUTS: &str = "[data-test='routing-from-outputs']";
const FROM_BUSES: &str = "[data-test='routing-from-buses']";
const FROM_CONTROL: &str = "[data-test='routing-from-control']";
const FROM_FEEDBACK: &str = "[data-test='routing-from-feedback']";
const TO_INPUTS: &str = "[data-test='routing-to-inputs']";
const TO_OUTPUTS: &str = "[data-test='routing-to-outputs']";
const TO_BUSES: &str = "[data-test='routing-to-buses']";
const TO_CONTROL: &str = "[data-test='routing-to-control']";
const TO_DEVICES: &str = "[data-test='routing-to-devices']";

/// The `Filters` section over the matrix, and the two groups in it: one per
/// axis, told apart by the axis each narrows the way every other line of the
/// window is.
const FILTER_BAR: &str = "[data-test='routing-filter-bar']";
const FILTER_GROUP: &str = "[data-test='routing-filters']";
const FROM_GROUP: &str = "[data-test='routing-filters'][data-axis='from']";
const TO_GROUP: &str = "[data-test='routing-filters'][data-axis='to']";

/// The word at the head of an axis, on the grid. Scoped to the matrix, since
/// what is being claimed is which of the two the word stands in.
const AXIS_ON_GRID: &str = "[data-test='routing-matrix'] [data-test='routing-axis']";
const FROM_ON_GRID: &str =
    "[data-test='routing-matrix'] [data-test='routing-axis'][data-axis='from']";
const TO_ON_GRID: &str = "[data-test='routing-matrix'] [data-test='routing-axis'][data-axis='to']";

/// The two ways the move could be undone without a switch noticing: the section
/// back inside the grid, or a word carried up out of it.
const BAR_IN_MATRIX: &str = "[data-test='routing-matrix'] [data-test='routing-filter-bar']";
const AXIS_IN_BAR: &str = "[data-test='routing-filter-bar'] [data-test='routing-axis']";
const DEV_LABEL: &str = "[data-test='routing-filter-bar'] .matrix-filter-set-name";
const AUDIO_IN_BAR: &str = "[data-test='routing-filter-bar'] [data-test='routing-from-audio']";

/// The devices switch on each axis, and the two signal switches that now ride
/// with it. Scoped to their own group where the claim is about grouping, bare
/// where it is about presence.
/// `TO_DEVICES` is not here: it is declared with the kind switches above, which
/// is the run it belongs to.
const FROM_DEVICES: &str = "[data-test='routing-from-devices']";
const FROM_AUDIO: &str = "[data-test='routing-from-audio']";
/// The way out of a narrowing, in the group for the axis it lets go of: one per
/// axis, since a press on a head narrows that head's axis alone.
const CLEAR_FILTER: &str = "[data-test='routing-clear-filter']";
const FROM_CLEAR: &str = "[data-test='routing-clear-filter'][data-axis='from']";
const TO_CLEAR: &str = "[data-test='routing-clear-filter'][data-axis='to']";
const FROM_MIDI: &str = "[data-test='routing-from-midi']";
const TO_AUDIO: &str = "[data-test='routing-to-audio']";

/// The signal switches inside the group for their own axis, which is where the
/// request puts them: beside the devices switch rather than at the end of a run.
const FROM_AUDIO_IN_GROUP: &str =
    "[data-test='routing-filters'][data-axis='from'] [data-test='routing-from-audio']";
const FROM_MIDI_IN_GROUP: &str =
    "[data-test='routing-filters'][data-axis='from'] [data-test='routing-from-midi']";

/// The signal switches are always on the bar.
///
/// They were hidden with the devices switch for a while, on the grounds that
/// what they narrow is what a device carries. That read as the pair going
/// missing rather than as them belonging to it, so they stay put and the
/// devices switch decides only devices.
#[tracing::instrument(skip_all)]
pub async fn the_signal_switches_stay_on_the_bar(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(FROM_AUDIO, 1).await?;
    driver.wait_count(FROM_MIDI, 1).await?;
    driver.wait_count(FROM_AUDIO_IN_GROUP, 1).await?;
    driver.wait_count(FROM_MIDI_IN_GROUP, 1).await?;

    // **And there is no devices switch at all.** Selecting a signal without
    // selecting devices made no sense, and turning devices off said the same
    // thing as turning both signals off, so the word stayed and the switch went.
    // This is the assertion that fails if anyone puts it back.
    driver.wait_count(FROM_DEVICES, 0).await?;
    driver.wait_count(TO_DEVICES, 0).await?;
    driver.wait_count(DEV_LABEL, 2).await?;

    driver.wait_count(TO_AUDIO, 1).await?;

    driver.snapshot("routing-signal-switches").await?;

    Ok(())
}

/// **Pressing a name narrows the window to that thing, on that name's own
/// axis.**
///
/// The press is on the name, the filter it writes is part of the window's
/// identity, and `OpenWindows::show` retargets a routing window already open
/// rather than putting a second one up. Three moving parts and no assertion on
/// any of them until now.
///
/// **And one axis at a time.** A head is drawn once per axis: a row head asks
/// what this delivers and a column head asks what feeds it, so a press on one
/// leaves the other side of the grid exactly as it found it. A narrowing that
/// answered both emptied the matrix down to a single crossing from a press
/// meant for a single row.
#[tracing::instrument(skip_all)]
pub async fn pressing_a_name_narrows_the_window_to_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    let rows = driver.find_all_texts(FROM_LINE).await?.len();
    let columns = driver.find_all_texts(TO_LINE).await?.len();

    ensure!(rows > 1, "{rows} rows, so narrowing to one proves nothing");
    ensure!(
        columns > 1,
        "{columns} columns, so leaving them alone proves nothing"
    );

    // A *port*, pressed where its name is drawn. Not whatever is first: a
    // device leads the rows and carries no filter, since there is no window
    // narrowed to one device.
    driver.press_nth(SOURCE_PORT_NAME, 0).await?;

    // One source left, and still one window: a second matrix would mean the
    // press opened a window rather than narrowing this one.
    driver.wait_count(SOURCE_PORT, 1).await?;
    driver.wait_count(MATRIX, 1).await?;

    // **And the columns are where they were.** The press was on a row.
    driver.wait_count(TO_LINE, columns).await?;

    // Said on the bar as well, in the group for the axis it narrowed and not
    // the other: a chip under `From` is a row narrowing.
    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;

    // And the way back is on the bar, in that same group.
    driver.press_nth(FROM_CLEAR, 0).await?;
    driver.wait_count(FROM_LINE, rows).await?;
    driver.wait_count(FROM_CHIP, 0).await?;

    // **The same press across the top, and the mirror of the same claim.**
    driver.press_nth(DEST_PORT_NAME, 0).await?;

    driver.wait_count(DEST_PORT, 1).await?;
    driver.wait_count(FROM_LINE, rows).await?;
    driver.wait_count(TO_CHIP, 1).await?;
    driver.wait_count(FROM_CHIP, 0).await?;

    driver.press_nth(TO_CLEAR, 0).await?;
    driver.wait_count(TO_LINE, columns).await?;
    driver.wait_count(CLEAR_FILTER, 0).await?;

    Ok(())
}

/// Filtering a signal leaves the desk's own lines alone.
///
/// The switches sit with the devices switch, so what they narrow is what a
/// device carries. livemix's own ports and buses are the desk being wired
/// rather than part of the machine, and they stay whichever signal is showing.
/// They used to go with it, which left a matrix showing nothing but devices.
#[tracing::instrument(skip_all)]
pub async fn the_signal_filter_leaves_this_desks_own_lines_alone(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    // What the desk puts up on its own, before anything is narrowed. These are
    // audio ports and buses, so turning audio off is what used to remove them.
    let rows = driver.find_all_texts(FROM_LINE).await?.len();
    let columns = driver.find_all_texts(TO_LINE).await?.len();

    ensure!(
        rows > 0 && columns > 0,
        "the desk drew no lines of its own to filter"
    );

    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.wait_count(FROM_LINE, rows).await?;

    driver.press_nth(TO_AUDIO, 0).await?;
    driver.wait_count(TO_LINE, columns).await?;

    // MIDI too, so this is about the filter and not about which switch was hit.
    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(FROM_LINE, rows).await?;

    // And back on changes nothing either, since they were never being decided.
    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.wait_count(FROM_LINE, rows).await?;

    Ok(())
}

/// **The switches stand over the matrix and the words they left stand on it.**
///
/// Every other filter test presses a switch and reads what the grid does, which
/// is a claim about the switch and says nothing about where it is: the whole run
/// would answer exactly the same way back in the corner of the grid it came out
/// of. So this one presses nothing. What it pins is the arrangement — a section
/// of its own, a group per axis, and the two words still at the head of the axes
/// they name rather than carried up with the switches — which is the half of the
/// request that is pure layout and the half a refactor can drop in silence.
#[tracing::instrument(skip_all)]
pub async fn the_filters_stand_over_the_matrix_and_the_words_stay_on_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    // One section, holding one group per axis and no more: the two questions are
    // asked separately, which is what grouping them by side means.
    driver.wait_count(FILTER_BAR, 1).await?;
    driver.wait_count(FILTER_GROUP, 2).await?;
    driver.wait_count(FROM_GROUP, 1).await?;
    driver.wait_count(TO_GROUP, 1).await?;

    // The switches are in it. *Which* switches, and what each of them narrows,
    // is `matrix::each_filter_narrows_its_own_axis_and_stands_the_way_back`;
    // one of them is enough here, since what is claimed is only where they live.
    driver.wait_count(AUDIO_IN_BAR, 1).await?;

    // **Over the matrix, and outside it.** The grid is one element and the
    // section is not in it, which is the difference between this arrangement and
    // the corner it replaced -- and the one thing no press could ever tell
    // apart.
    driver.wait_count(BAR_IN_MATRIX, 0).await?;

    // And the words did not travel with the switches. One on the grid per axis,
    // each naming its own side, and neither of them up in the section.
    driver.wait_count(AXIS_ON_GRID, 2).await?;
    driver.wait_count(FROM_ON_GRID, 1).await?;
    driver.wait_count(TO_ON_GRID, 1).await?;
    driver.wait_count(AXIS_IN_BAR, 0).await?;

    driver.snapshot("routing-filter-bar").await?;

    Ok(())
}

/// **Each side of the matrix answers on its own, and every press answers.**
#[tracing::instrument(skip_all)]
pub async fn each_side_of_the_matrix_is_filtered_on_its_own(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;

    // Everything, which is what a window that has never been told otherwise
    // shows: the direct crosspoint, and both sides of the one bus a fresh
    // livemix has.
    driver.wait_count(DIRECT_CELL, 1).await?;
    driver.wait_count(SEND_CELL, 1).await?;
    driver.wait_count(DELIVER_CELL, 1).await?;

    driver.snapshot("routing-filters").await?;

    // **The bus taken off the destinations alone.** Nothing is sent into it any
    // more and it still delivers, which is the answer one set of kinds had
    // nowhere to put.
    driver.press_nth(TO_BUSES, 0).await?;
    driver.wait_count(SEND_CELL, 0).await?;
    driver.wait_count(DELIVER_CELL, 1).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    // And off the sources too, which leaves the shortest path there is.
    driver.press_nth(FROM_BUSES, 0).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    // It is the window's, not the page's: it comes back with the window.
    driver.reload().await?;
    driver.wait_count(SEND_CELL, 0).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    // A side down to its last kind gives that one up like any other. Nothing is
    // refused, and every button on the bar goes on saying what it says.
    ensure!(
        driver.find_one_by(TO_OUTPUTS).await?.enabled().await?,
        "the bar refused a side's last kind"
    );

    driver.press_nth(TO_OUTPUTS, 0).await?;

    // What an axis with nothing on it draws is the grid, with no crosspoints in
    // it: there are none to offer, and the press that emptied it is still at the
    // head of the axis it narrowed. The grid stays because the ghosts are in it,
    // and an empty desk with nowhere to press would be one nobody could fill.
    driver.wait_count(MATRIX, 1).await?;
    driver.wait_count(DIRECT_CELL, 0).await?;
    driver.wait_count(ADD_FROM, 1).await?;
    driver.wait_count(ADD_TO, 1).await?;

    driver.snapshot("routing-empty").await?;

    // It is the window's, like every other thing the bar decides: the emptied
    // side is what comes back.
    driver.reload().await?;
    driver.wait_count(MATRIX, 1).await?;
    driver.wait_count(DIRECT_CELL, 0).await?;

    // And the same press fills it again, which is the whole of the way back.
    driver.press_nth(TO_OUTPUTS, 0).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    // Putting a kind back on a side is the other end of it, and neither side
    // reaches across the bar: the From side is still down to its ports.
    driver.press_nth(TO_BUSES, 0).await?;
    driver.wait_count(SEND_CELL, 1).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;

    // **And the From side empties the same way**, which is the half of "each
    // side answers on its own" that was asserted for one side only: `FROM_INPUTS`
    // was the one button of the four this test never pressed, and it sat unused
    // beside three that were. A rule proved on one axis and assumed on the other
    // is how an axis comes to behave differently from its opposite.
    ensure!(
        driver.find_one_by(FROM_INPUTS).await?.enabled().await?,
        "the bar refused the From side's last kind"
    );

    driver.press_nth(FROM_INPUTS, 0).await?;
    driver.wait_count(MATRIX, 1).await?;
    driver.wait_count(SEND_CELL, 0).await?;

    driver.press_nth(FROM_INPUTS, 0).await?;
    driver.wait_count(SEND_CELL, 1).await?;

    // **And the way a line is made is the ghost at the end of its own axis.**
    // The bar has no add buttons on it any more: the press is where the line
    // will be, and which kind goes there is the menu it opens rather than a
    // button per kind to read first.
    let lines = driver.find_all(By::Css(TO_LINE)).await?.len();

    driver.find_one_by(ADD_TO).await?.click().await?;
    driver.wait_count(ADD_MENU_PORT, 1).await?;
    driver.wait_count(ADD_MENU_MIDI, 1).await?;

    driver.find_one_by(ADD_MENU_PORT).await?.click().await?;

    // The menu goes with the press, and the axis is one line longer.
    driver.wait_count(ADD_MENU_PORT, 0).await?;
    driver.wait_count(TO_LINE, lines + 1).await?;

    Ok(())
}

/// **The middle of a route is made where its two ends are.** Both axes of this
/// matrix are mixed — a route runs out of an input, through a bus and into an
/// output — and the ghost could make the two ends and not the middle, so anybody
/// wanting a bus went to the mixer to make it and came back here to patch it.
#[tracing::instrument(skip_all)]
pub async fn a_bus_is_made_from_the_matrix(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;

    // What a fresh desk already has, which is one bus standing on both axes.
    let from = driver.find_all(By::Css(FROM_BUS)).await?.len();
    let to = driver.find_all(By::Css(TO_BUS)).await?.len();
    ensure!(from > 0 && to > 0, "a fresh desk drew no bus at all");

    // Made from the source ghost, though the axis it was pressed on decides
    // nothing: one bus is one thing, and it arrives on both sides at once.
    driver.find_one_by(ADD_FROM).await?.click().await?;
    driver.wait_count(ADD_MENU_BUS, 1).await?;
    driver.find_one_by(ADD_MENU_BUS).await?.click().await?;

    driver.wait_count(ADD_MENU_BUS, 0).await?;
    driver.wait_count(FROM_BUS, from + 1).await?;
    driver.wait_count(TO_BUS, to + 1).await?;

    // **And a filtered side shows it rather than swallowing it.** Buses off on
    // both axes is a matrix with nowhere for a new one to appear, which reads
    // exactly like an add that did nothing.
    driver.press_nth(FROM_BUSES, 0).await?;
    driver.press_nth(TO_BUSES, 0).await?;
    driver.wait_count(FROM_BUS, 0).await?;
    driver.wait_count(TO_BUS, 0).await?;

    driver.find_one_by(ADD_FROM).await?.click().await?;
    driver.find_one_by(ADD_MENU_BUS).await?.click().await?;

    driver.wait_count(FROM_BUS, from + 2).await?;
    driver.wait_count(TO_BUS, to + 2).await?;

    Ok(())
}

/// An effect on the axes of the matrix, and the two kinds of tick it brings.
const EFFECT: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from']";
const EFFECT_COLUMN: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='to']";
/// **An effect's band, which is a band with presses on it.** It was the mixer's
/// own `chain-slot` for a while; the matrix draws a `run-band` like every other
/// line now, so an effect is told from a port by the `.effect` class rather than
/// by being a different element. See `Routing::slot`.
const SLOT: &str = "[data-test='routing-line'][data-kind='effect'] run-band.effect";

/// An effect's band on the column axis, and the press that opens its menu.
/// Measured against each other: a turned band's press stands at its *foot*, the
/// edge against the ticks, which is where a row's stands too.
const EFFECT_COLUMN_BAND: &str =
    "[data-test='routing-line'][data-kind='effect'][data-axis='to'] run-band.effect";
const EFFECT_COLUMN_MENU: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='to'] \
     [data-test='routing-line-menu']";

const KEY_CELL: &str = "[data-test='routing-key-cell'] .link-toggle";
const KEY_ON: &str = "[data-test='routing-key-cell'] .link-toggle.on";
const TAP_CELL: &str = "[data-test='routing-tap-cell'] .link-toggle";
const TAP_ON: &str = "[data-test='routing-tap-cell'] .link-toggle.on";

/// The press on a channel that reveals the effects running on it.
/// The press that reveals the effects on a channel — **only the ones with
/// something to reveal**.
///
/// Every run draws this press and greys the ones with no effects on them, which
/// `299cf926` made true of both axes and this file was never told. Two things
/// went wrong at once and they look identical from the outside: a count of all
/// of them is a count of channels rather than of channels *hosting* something,
/// and `press_nth(.., 0)` presses whichever comes first in the document — which
/// is a column, because the band above the ticks is drawn before the rows. So
/// the press that timed these tests out was an inert one on a strip with no
/// effects, waiting for a slot that was never going to appear.
///
/// The same scoping `NODE_OPEN` and `OPEN_PORT_LIVE` already use, for the same
/// reason.
const SHOW_FX: &str = "[data-test='routing-fx']:not([aria-disabled])";
const SHOW_FX_FROM: &str = "[data-axis='from'] [data-test='routing-fx']:not([aria-disabled])";
/// The same press on the other axis. Kept apart since `Opened::Effects` grew an
/// axis: an effect's outputs are rows and its detector is a column, so each side
/// is asked for on its own head.
const SHOW_FX_TO: &str = "[data-axis='to'] [data-test='routing-fx']:not([aria-disabled])";

/// Add `kind` to the chain of the `index`th port strip, from that strip's own
/// effects rail.
async fn add_plugin(driver: &TestDriver, index: usize, kind: &str) -> Result<()> {
    driver
        .press_nth(
            "strip[data-target-type='port'] [data-test='plugins']",
            index,
        )
        .await?;
    driver
        .find_one_by("[data-test='plugin-add']")
        .await?
        .click()
        .await?;
    driver
        .press_nth(".plugin-chains.adding [data-test='plugin-drop-zone']", 0)
        .await?;
    driver
        .press_nth(&format!("[data-test='plugin-pick'][data-kind='{kind}']"), 0)
        .await?;

    Ok(())
}

/// **An effect belongs to the channel it runs on, and is hidden until asked
/// for.**
#[tracing::instrument(skip_all)]
pub async fn an_effect_is_shown_on_the_channel_it_runs_on(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    // A compressor on the first input, which is the one effect here with a
    // detector to key.
    add_plugin(driver, 0, "builtin:compressor").await?;

    driver.open_window("toolbar-routing").await?;

    // Nothing of it on screen until it is asked for, on either axis.
    driver.wait_count(EFFECT, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 0).await?;
    driver.wait_count(KEY_CELL, 0).await?;
    driver.wait_count(TAP_CELL, 0).await?;

    // And exactly one channel offers the press on the rows: the one hosting it.
    // Scoped by axis now that the test stands a machine up — the host has a
    // far-side line across the top as well, so it carries the press on both.
    driver.wait_count(SHOW_FX_FROM, 1).await?;
    driver.press_nth(SHOW_FX_FROM, 0).await?;

    // The rows, and the rows alone: revealing an effect's outputs is not asking
    // after its detector, and each head answers for its own axis. See
    // `Opened::Effects`.
    driver.wait_count(EFFECT, 1).await?;

    let columns = driver.find_all(By::Css(EFFECT_COLUMN)).await?.len();

    ensure!(
        columns == 0,
        "pressing the rows drew {columns} effect lines across the top as well"
    );

    // The columns are the second press, on the head that stands over them.
    driver.press_nth(SHOW_FX_TO, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 1).await?;

    // Drawn as the strip's own rail draws a slot, so it is recognisable as the
    // thing the effects rail shows without being read — down to the mark saying
    // which side of the fader it sits on.
    driver.wait_count(SLOT, 2).await?;
    driver
        .wait_count(&format!("{SLOT}.pre-fader, {SLOT}.post-fader"), 2)
        .await?;

    // **And the column's press stands under the ports, not over them.** A turned
    // cell's inline axis runs bottom to top, so the press — last in the markup —
    // was drawn at the top of the cell, above the effect it belongs to, where
    // the same press on a row sits at the end nearest the ticks.
    //
    // Measured rather than read off a computed style: what went wrong is where
    // it ended up, and the rule that was supposed to prevent it was present and
    // matching nothing.
    let band = driver.find_one_by(EFFECT_COLUMN_BAND).await?.rect().await?;
    let menu = driver.find_one_by(EFFECT_COLUMN_MENU).await?.rect().await?;

    ensure!(
        menu.y + menu.height / 2.0 > band.y + band.height / 2.0,
        "an effect's menu stands above its band on the column axis: \
         menu at {} high {}, band at {} high {}",
        menu.y,
        menu.height,
        band.y,
        band.height,
    );

    // Two inputs down the side, and the row for the strip the effect runs on is
    // not a decision: a detector reading the signal it is placed in is what it
    // reads when it is not keyed at all.
    driver.wait_count(KEY_CELL, 1).await?;
    driver.wait_count(KEY_ON, 0).await?;

    driver.press_nth(KEY_CELL, 0).await?;
    driver.wait_count(KEY_ON, 1).await?;
    driver.snapshot("routing-effect").await?;

    // And where its outputs go, which is the other kind of tick it brings.
    driver.wait_count(TAP_ON, 0).await?;
    driver.press_nth(TAP_CELL, 0).await?;
    driver.wait_count(TAP_ON, 1).await?;

    // All three are the server's: the two routes, and that this channel's
    // effects are on show at all. The layout is the session's, so the window
    // comes back unfolded exactly as far as it was left rather than put away.
    driver.reload().await?;
    driver.wait_count(EFFECT, 1).await?;
    driver.wait_count(EFFECT_COLUMN, 1).await?;
    driver.wait_count(KEY_ON, 1).await?;
    driver.wait_count(TAP_ON, 1).await?;

    // **And each side is put away on its own**, as it was opened: the press that
    // closes the rows leaves the columns exactly as they were.
    driver.press_nth(SHOW_FX_FROM, 0).await?;
    driver.wait_count(EFFECT, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 1).await?;

    driver.press_nth(SHOW_FX_TO, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 0).await?;

    Ok(())
}

/// **An effect is drawn beside its channel, never in place of it.**
///
/// A run used to be built out of effect lines alone, which put the channel on an
/// axis it does not stand on: with no machine to meet, an input has no line
/// across the top at all, and expanding its effects drew it a head there — a
/// node that existed only because it had been asked to appear. The press that
/// expands them is on that head, so the matrix grew a column out of a press that
/// was nowhere near it.
///
/// No `graph`, which is the whole point: this is the desk with nothing to meet.
#[tracing::instrument(skip_all)]
pub async fn an_effects_channel_is_not_drawn_where_it_does_not_stand(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    add_plugin(driver, 0, "builtin:compressor").await?;

    driver.open_window("toolbar-routing").await?;

    // One press, and it is on the rows: the host stands there and nowhere else.
    driver.wait_count(SHOW_FX, 1).await?;
    driver.wait_count(SHOW_FX_FROM, 1).await?;

    driver.press_nth(SHOW_FX_FROM, 0).await?;

    // Its outputs are rows, and they are all of it. The detector belongs on the
    // columns, where its channel has no line — so there is no run for it to be a
    // line of, and none is conjured.
    driver.wait_count(EFFECT, 1).await?;
    driver.wait_count(EFFECT_COLUMN, 0).await?;
    driver.wait_count(KEY_CELL, 0).await?;

    // And the press stays the one press: revealing the effects did not grow a
    // second one across the top for the head that used to appear with them.
    driver.wait_count(SHOW_FX, 1).await?;

    Ok(())
}

/// **The slot carries what the rail's does, and what only the matrix can say.**
#[tracing::instrument(skip_all)]
pub async fn an_effects_slot_carries_the_rails_own_controls(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const IN_CHAIN: &str = "[data-test='routing-in-chain']";
    const POWER: &str = "[data-test='routing-power']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;
    add_plugin(driver, 0, "builtin:compressor").await?;

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX_FROM, 0).await?;
    driver.wait_count(EFFECT, 1).await?;

    // Both sides, since the two presses are two questions now and the power is
    // on each of the effect's lines.
    driver.press_nth(SHOW_FX_TO, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 1).await?;

    // The controls are on the *output* line, which every effect has: a detector
    // is a column, and a column is turned and has no row to put them in.
    driver.wait_count(IN_CHAIN, 1).await?;
    driver.wait_count(POWER, 2).await?;

    // The slot on a coloured line is what the background and the ellipsis
    // alignment are judged by, and neither is a thing an assertion can see.
    driver.snapshot("routing-effect-slot").await?;

    // Engaged, and on until somebody says otherwise, which is what a plugin in
    // a chain means.
    ensure!(
        driver.find_one_by(IN_CHAIN).await?.pressed().await?,
        "an effect came up already taken out of the chain it is in"
    );

    driver.press_nth(IN_CHAIN, 0).await?;

    driver
        .wait_until("the effect to be taken out of its chain", async || {
            Ok(!driver.find_one_by(IN_CHAIN).await?.pressed().await?)
        })
        .await?;

    // The power button is the rail's own, and bypassing marks the slot rather
    // than taking it out of the order.
    driver.press_nth(POWER, 0).await?;

    driver
        .wait_count("[data-test='routing-line'] run-band.effect.bypassed", 2)
        .await?;

    // And all of it is the server's: a reload is the only way to ask what was
    // stored rather than what this browser last drew, and the slot is still
    // there to be read because the showing is stored too.
    driver.reload().await?;

    driver
        .wait_count("[data-test='routing-line'] run-band.effect.bypassed", 2)
        .await?;

    driver
        .wait_until("the effect to come back out of its chain", async || {
            Ok(!driver.find_one_by(IN_CHAIN).await?.pressed().await?)
        })
        .await?;

    Ok(())
}

/// **A routing window narrowed to one effect shows that effect and nothing
/// else.**
#[tracing::instrument(skip_all)]
pub async fn a_routing_window_narrows_to_one_effect(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    // **The line's own ellipsis**, which is the menu an effect carries now: it
    // had a press of its own for a while, and an effect is a line of the matrix
    // like any other, so it asks its questions where every other line does.
    const MENU: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from'] \
                        [data-test='routing-line-menu']";
    const ONLY: &str = "[data-test='routing-only-effect']";
    const CLEAR: &str = "[data-test='clear-filter']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    // Two effects on two strips, so narrowing has something to leave out.
    add_plugin(driver, 0, "builtin:compressor").await?;
    add_plugin(driver, 1, "builtin:reverb").await?;

    driver.open_window("toolbar-routing").await?;

    // Everything: the direct crosspoints, both sides of the bus, and both
    // channels offering their effects.
    driver.wait_count(DIRECT_CELL, 2).await?;
    driver.wait_count(SEND_CELL, 2).await?;
    driver.wait_count(SHOW_FX, 2).await?;

    // Both effects out where they can be reached, pressed on the source side so
    // the second press is the second *channel* and not the far half of the
    // first. The reverb has three outputs, so it is three lines: an output is a
    // thing rather than a channel of one.
    driver.press_nth(SHOW_FX_FROM, 0).await?;
    driver.press_nth(SHOW_FX_FROM, 1).await?;
    driver.wait_count(EFFECT, 4).await?;

    // Which effect the first slot is about, read before narrowing: the order
    // the strips come up in is the model's business, not this test's.
    const NAME: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from'] \
                        run-band.effect > .name";

    let first = driver
        .find_all(By::Css(NAME))
        .await?
        .first()
        .ok_or_else(|| anyhow!("no effect to narrow to"))?
        .text()
        .await?;

    // Narrowed to that effect, the other one and both sides of the bus leave
    // the window with it.
    driver.press_nth(MENU, 0).await?;
    driver.press_nth(ONLY, 0).await?;

    driver.wait_count(EFFECT, 1).await?;
    driver.wait_count(SEND_CELL, 0).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;
    driver.wait_texts(NAME, [first.as_str()]).await?;

    // And the titlebar's clear widens it back to the whole graph, with both
    // channels still showing what they were asked to show.
    driver.press_nth(CLEAR, 0).await?;
    driver.wait_count(SEND_CELL, 2).await?;
    driver.wait_count(EFFECT, 4).await?;

    Ok(())
}

/// **What an effect is wired to is the matrix; what it *does* is its own
/// window.**
#[tracing::instrument(skip_all)]
pub async fn an_effects_own_window_and_settings_are_one_press_away(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MENU: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from'] \
                        [data-test='routing-line-menu']";
    const SETTINGS: &str = "[data-test='routing-line-config']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 0).await?;
    add_plugin(driver, 0, "builtin:compressor").await?;

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX_FROM, 0).await?;
    driver.wait_count(EFFECT, 1).await?;

    // **The line carries a menu, as every line of the matrix does.** It was the
    // one line drawing the room for a press and never the press, which left the
    // plugin the only thing on the grid that could be pointed at and not asked
    // about.
    driver.press_nth(MENU, 0).await?;
    driver.wait_count("menu", 1).await?;

    // And what it offers is the effect's own window, which is where what an
    // effect *does* is set — the matrix says only where it is wired.
    driver.press_nth(SETTINGS, 0).await?;
    driver.wait_count("[data-test='plugin-editor']", 1).await?;

    Ok(())
}

/// The right-click on Add that offers a signal, and the MIDI one on it. A plain
/// press takes audio without asking, so this is the only way a browser reaches
/// a MIDI channel at all.
const ADD_MIDI: &str = "[data-test='add-signal-midi']";

/// The bus strips on the mixer behind the window, which is how many destinations
/// a source row crosses.
const BUS_STRIPS: &str = "strip[data-target-type='bus']";

/// A void drawn by one named rule rather than by any of them: every void answers
/// `routing-void`, so the reason is what tells this rectangle from the single
/// squares elsewhere in the matrix.
const VOID_SIGNAL: &str = "[data-test='routing-void'][data-why='routing-void-signal']";

/// **Samples and messages do not join**, and the matrix says so on every square
/// where they would have to.
#[tracing::instrument(skip_all)]
pub async fn a_midi_source_and_an_audio_bus_do_not_join(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // The audio one through the shared helper, so this test and the rest of the
    // file are making the same thing when they say "an input".
    add_ports(driver, 1, 0).await?;

    // And a MIDI one beside it, which is the right-click rather than the press.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // Counted from the mixer, before the window is over it: how many
    // destinations each of the two source rows crosses.
    let buses = driver.find_all(By::Css(BUS_STRIPS)).await?.len();
    ensure!(
        buses > 0,
        "the desk drew no buses, so neither row has anything to cross and this \
         test cannot tell a missing route from a refused one"
    );

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    // **One row's worth, not two.** Both sources cross every bus; only the audio
    // one is offered a route into any of them.
    driver.wait_count(SEND_CELL, buses).await?;

    // Drawn rather than left out, which is the other half of the rule: the
    // squares the MIDI row crosses are there, and they say why.
    let voided = driver.find_all(By::Css(VOID_SIGNAL)).await?.len();
    ensure!(
        voided >= buses,
        "the MIDI row crossed {buses} buses and only {voided} squares were \
         voided for the signal"
    );

    Ok(())
}

/// The strip's own menu, and the toggle in the dialog behind it.
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
/// A field the strip dialog always has, used only to know that it is open.
const CONFIG_NAME: &str = "[data-test='config-name']";

/// The voids drawn by the control rule, told from every other void by the
/// reason on the cell.
const VOID_CONTROL: &str = "[data-test='routing-void'][data-why='routing-void-control']";

/// **A control port is on the matrix and carries no routes**, which is both
/// halves of what was asked for and they pull opposite ways.
#[tracing::instrument(skip_all)]
pub async fn a_control_port_is_on_the_matrix_and_carries_no_routes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // A plain MIDI channel beside the controllers this session was given, so one
    // page state gives both readings and the two rules are comparable. The control
    // ports are the controllers' own: making a controller makes its port.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    // **Both rows are on the matrix, and each is voided for its own reason.**
    // The plain MIDI channel is refused the audio buses for its signal; the
    // control port is refused everything for what it is. Told apart by the
    // reason on the cell, which is what `data-why` is for -- a count of
    // `routing-void` alone could not see the difference.
    let signal_voids = driver.find_all(By::Css(VOID_SIGNAL)).await?.len();
    let control_voids = driver.find_all(By::Css(VOID_CONTROL)).await?.len();

    ensure!(
        signal_voids > 0,
        "the plain MIDI channel should still be voided for its signal"
    );

    // **At least as many**, and not equal: the control port is refused *every*
    // pairing, where the MIDI channel beside it is only refused the audio ones.
    // A control port that had quietly left the matrix would read zero here,
    // which is the invisibility this whole item is undoing.
    ensure!(
        control_voids >= signal_voids,
        "the control port crossed the matrix in {control_voids} voided squares \
         and the MIDI channel beside it in {signal_voids}, so the control row \
         has fewer cells than the row it should out-void"
    );

    // And it is the port's, not the page's: a keyed setting has to come back. Waited
    // for on the matrix rather than `page-mix`, which only the mixer writes (see
    // `web::e2e`), so a reload restoring this window publishes no page at all.
    driver.reload().await?;
    driver.wait_count(MATRIX, 1).await?;
    driver.wait_count(VOID_CONTROL, control_voids).await?;

    Ok(())
}

/// **A MIDI port, and a control port, have to survive a reload**, which is the
/// one thing nothing ever asked them to do.
#[tracing::instrument(skip_all)]
pub async fn a_midi_port_survives_a_reload(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;

    // **Two, and the count is the point.** One MIDI port comes back from
    // storage perfectly well; it is the second that does not.
    for n in 1..=2 {
        driver.find_one_by(ADD_INPUT).await?.context_click().await?;
        driver.wait_count(ADD_MIDI, 1).await?;
        driver.find_one_by(ADD_MIDI).await?.click().await?;
        driver.wait_count(PORT_STRIPS, n).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;

    // The strip's own dialog open over it, which is the one thing the failing
    // case had that this did not.
    driver.strip_menu(PORT_MENU, 0, "config").await?;
    driver.wait_count(CONFIG_NAME, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(PORT_STRIPS, 2).await?;

    Ok(())
}

/// The press in the filter run that widens a narrowed matrix back out. Not the
/// titlebar's `clear-filter`, which is a different control with a different id:
/// this one stands at the head of the axis the narrowing emptied, among the
/// toggles that answer the same question it does.
const CLEAR_IN_RUN: &str = "[data-test='routing-clear-filter']";

/// One source line, and the press on its name that narrows the window to it.
///
/// **The name is on the run's head, not on its line.** A run is a head and the
/// lines under it, and the head is where the name — and so the press that
/// narrows to it — has stood since every run was given one.
const SOURCE_PORT: &str = "[data-test='routing-line'][data-axis='from'][data-kind='port']";
const SOURCE_PORT_NAME: &str =
    "[data-test='routing-head'][data-axis='from'][data-kind='port'] run-name";
/// The same, across the top: the head a column is read under.
const DEST_PORT: &str = "[data-test='routing-line'][data-axis='to'][data-kind='port']";
const DEST_PORT_NAME: &str =
    "[data-test='routing-head'][data-axis='to'][data-kind='port'] run-name";
/// What one axis is narrowed to, named in that axis's own group of the bar.
const FROM_CHIP: &str = "[data-test='routing-filter-chip'][data-axis='from']";
const TO_CHIP: &str = "[data-test='routing-filter-chip'][data-axis='to']";

/// **The way out of a narrowing stands with the filters, and only while there is
/// one to undo.**
///
/// A matrix is narrowed by a press on a name *in the grid*, and the only control
/// that undid it used to be in the titlebar among the window's own buttons — so
/// the doing and the undoing were in two different vocabularies. This is the
/// claim `patchbay.rs` carried for the window that became this one; it is
/// re-made here rather than deleted with that file.
#[tracing::instrument(skip_all)]
pub async fn a_narrowed_matrix_offers_the_way_back_in_its_filter_run(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Two sources, so narrowing to one is a difference this can count, and a
    // destination so the matrix is a grid rather than the note an emptied axis
    // draws.
    add_ports(driver, 2, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;
    driver.wait_count(SOURCE_PORT, 2).await?;

    // **Nothing to clear while the window is whole.** A press that widens a
    // window already showing everything is a control that can say nothing, and
    // one drawn there anyway is one more thing to read past.
    driver.wait_count(CLEAR_IN_RUN, 0).await?;

    // Narrowed by the gesture that narrows it: a press on a source's own name.
    driver.press_nth(SOURCE_PORT_NAME, 0).await?;

    driver.wait_count(SOURCE_PORT, 1).await?;
    driver.wait_count(CLEAR_IN_RUN, 1).await?;

    // And that press is the way back, which is what makes it a filter rather
    // than a one-way door.
    driver.press_nth(CLEAR_IN_RUN, 0).await?;

    driver.wait_count(SOURCE_PORT, 2).await?;
    driver.wait_count(CLEAR_IN_RUN, 0).await?;

    Ok(())
}

/// Every line of the matrix, on either axis.
const LINE: &str = "[data-test='routing-line']";
/// The ellipsis one line of the matrix carries.
const LINE_MENU: &str = "[data-test='routing-line-menu']";
const LINE_REMOVE_CONFIRM: &str = "[data-test='routing-line-remove-confirm']";
/// The press on that menu that takes the line's end off the desk.
const LINE_REMOVE: &str = "[data-test='routing-line-remove']";
/// The ellipsis on a source *port*'s line, which is the one whose removal takes
/// exactly one line with it. A bus stands on both axes, so removing one takes
/// two -- correct, and not what this is counting.
const PORT_LINE_MENU: &str = "[data-axis='from'][data-kind='port'] [data-test='routing-line-menu']";
/// The ones that have something to hold, told apart from the ones drawn inert.
const LINE_MENU_LIVE: &str = "[data-test='routing-line-menu'][data-live='true']";

/// **The ellipsis is on every line of the matrix**, which is the user's rule
/// for it: *"if you add a context menu on one, add it to all of them"*.
#[tracing::instrument(skip_all)]
pub async fn every_line_of_the_matrix_carries_an_ellipsis(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Two on each side, so a removal below leaves a matrix rather than an empty
    // axis -- an axis with nothing on it draws a sentence instead of a grid,
    // and this would then be counting the wrong absence.
    add_ports(driver, 2, 2).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    // One press per line here, and every one of them live: a port and a bus
    // both have settings and both can be taken off the desk.
    //
    // Per *line* only because nothing in this fixture is opened out. A menu is
    // drawn once per distinct end, so an opened stereo port is two lines and one
    // menu. Open something here and this count is the first thing to fix, not
    // the ellipsis.
    let lines = driver.find_all(By::Css(LINE)).await?.len();
    ensure!(lines > 0, "the matrix drew no lines at all");

    let menus = driver.find_all(By::Css(LINE_MENU)).await?.len();
    let live = driver.find_all(By::Css(LINE_MENU_LIVE)).await?.len();

    ensure!(
        menus == lines && live == lines,
        "{lines} lines drew {menus} presses, {live} of them live"
    );

    // **Removing from the menu takes the line with it**, and it is a source
    // port that is removed rather than whatever happens to be drawn first: a
    // bus stands on both axes, so removing one takes two lines. That is right
    // and it is not what this counts.
    driver.press_nth(PORT_LINE_MENU, 0).await?;
    driver.wait_count(LINE_REMOVE, 1).await?;
    driver.find_one_by(LINE_REMOVE).await?.click().await?;

    // Which arms the question rather than answering it: a line is unmade for
    // good, so the press asks first.
    driver.wait_count(LINE_REMOVE_CONFIRM, 1).await?;
    driver
        .find_one_by(LINE_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(LINE_MENU, lines - 1).await?;

    Ok(())
}

/// Every press the controllers page carries.
const CONTROLLER: &str = "[data-test='controller']";
const CONTROLLER_ADD: &str = "[data-test='controller-add']";
const CONTROLLER_NAME: &str = "[data-test='controller-name']";
const CONTROLLER_REMOVE: &str = "[data-test='controller-remove']";
const CONTROLLER_FEEDBACK: &str = "[data-test='controller-feedback']";
/// The press that puts the controllers window away, so the mixer behind it is
/// drawn again.
const CONTROLLERS_CLOSE: &str = "//*[@data-window='controllers']//*[@data-test='window-close']";
const CONTROLLER_REMOVE_CONFIRM: &str = "[data-test='controller-remove-confirm']";
/// The cog on a row, which opens the window that says what a controller *is*,
/// and the feedback switch as that window spells it. The row carries a switch of
/// its own under another name; this is the one standing beside the reading it
/// changes.
const CONTROLLER_CONFIG: &str = "[data-test='controller-config']";
const CONFIG_FEEDBACK: &str = "[data-test='config-feedback']";

/// **The two ports that window draws, told apart by the *element***, since a
/// side reads three ways and they wear the same `data-test`: a `Channel` where
/// a device is joined to it, the `+` ghost where the port is there and nothing
/// is joined yet, and words where the port itself has not been made.
const CONFIG_CONTROL_PORT: &str = "channel[data-test='config-controller-control']";
const CONFIG_FEEDBACK_PORT: &str = "channel[data-test='config-controller-feedback']";
const CONFIG_FEEDBACK_NONE: &str = "span[data-test='config-controller-feedback']";
/// The ghost each side offers where its port is joined to nothing, which is the
/// press that goes and picks the device.
const CONFIG_ADD_CONTROL: &str = "[data-test='config-controller-add-control']";
const CONFIG_ADD_FEEDBACK: &str = "[data-test='config-controller-add-feedback']";

/// A source line of the matrix, which is where an input port stands. The
/// destination half is `TO_LINE`, above.
const FROM_LINE: &str = "[data-test='routing-line'][data-axis='from']";
/// The head over one, which is where the run's name is.
const FROM_HEAD: &str = "[data-test='routing-head'][data-axis='from']";

/// What the controller made below is called, which is what its ports are drawn
/// under once it owns them.
const CONTROLLER_NAMED: &str = "Minilab";

/// **A controller is not a strip, and its ports are named after it.**
#[tracing::instrument(skip_all)]
pub async fn a_controller_is_made_empty_and_given_its_ports(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    let before_strips = driver.find_all(By::Css(PORT_STRIPS)).await?.len();

    driver.open_window("toolbar-controllers").await?;

    let before = driver.find_all(By::Css(CONTROLLER)).await?.len();
    driver.press_nth(CONTROLLER_ADD, 0).await?;
    driver.wait_count(CONTROLLER, before + 1).await?;

    // The new one is last: rows are in the user's own order and one just made
    // goes after everything already there.
    let mine = before;

    // Named, because the name is what its ports are drawn under and an unnamed
    // controller is drawn by an identifier that would tell this nothing.
    driver.wait_count(CONTROLLER_NAME, before + 1).await?;

    driver
        .find_all(By::Css(CONTROLLER_NAME))
        .await?
        .get(mine)
        .context("the controller just made had no name field")?
        .send_keys("Minilab\u{e007}")
        .await?;

    // Feedback switched on gives it an output too, which is what makes a
    // controller an output port as well as an input one.
    driver.press_nth(CONTROLLER_FEEDBACK, mine).await?;

    driver
        .find_one_by(By::XPath(CONTROLLERS_CLOSE))
        .await?
        .click()
        .await?;
    driver.wait_page("page-mix").await?;

    // **Two ports made, and not one strip.** Waited on rather than read once, so
    // this is not measuring a redraw that has not happened yet.
    driver
        .wait_until(
            "the mixer to settle with no strip for the controller",
            async || Ok(driver.find_all(By::Css(PORT_STRIPS)).await?.len() == before_strips),
        )
        .await?;

    // And it is on the matrix, **under the controller's own name rather than the
    // port's** -- which is the other half of this: the desk draws the port, so
    // the desk names it, and a line reading "Input 5" is a controller nobody can
    // find.
    //
    // **The columns half of that count was dropped deliberately**, on the user's
    // decision of 2026-08-29 to leave a kind nothing could reach off the `To`
    // bar and stop drawing it there: a controller voids every crossing it takes
    // part in, so it no longer stands on the columns at all. A count there would
    // now be asserting that absence rather than the naming, which is not what
    // this test is for. The naming claim is carried whole by the rows.
    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    named(driver, FROM_HEAD, 1, "made").await?;

    // Switched off again, the feedback port goes with it. There is no flag
    // anywhere else that could disagree about whether it has motors.
    //
    // **What that can still be held to here is the rows alone.** The feedback
    // port is an output, and an output a controller owns now stands on neither
    // axis — off the columns by the decision above, and off the rows' far side
    // unless there is a device for it to meet, which this desk has none of. So
    // what is asserted after the press is that it leaves the ear alone. That the
    // port itself comes and goes with the switch is not observable from the
    // matrix at all, and is held instead by
    // `a_controllers_told_port_comes_and_goes_with_its_motors`, which reads it
    // off the controller's own window.
    driver.open_window("toolbar-controllers").await?;
    driver.press_nth(CONTROLLER_FEEDBACK, mine).await?;

    driver
        .find_one_by(By::XPath(CONTROLLERS_CLOSE))
        .await?
        .click()
        .await?;

    driver.open_window("toolbar-routing").await?;
    named(driver, FROM_HEAD, 1, "kept the ear it hears on").await?;

    // **Removing it takes its ports with it**, which is the other half: they
    // were made for it and nothing else ever read them, so a port left behind
    // would be one nobody made and nothing can reach.
    driver.open_window("toolbar-controllers").await?;
    driver.press_nth(CONTROLLER_REMOVE, mine).await?;

    // Asked about first, because it cannot be pressed again to undo it.
    driver
        .find_one_by(CONTROLLER_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(CONTROLLER, before).await?;

    driver
        .find_one_by(By::XPath(CONTROLLERS_CLOSE))
        .await?
        .click()
        .await?;

    driver.open_window("toolbar-routing").await?;
    named(driver, FROM_HEAD, 0, "was removed").await?;

    Ok(())
}

/// **Switching a controller's motors on and off makes and unmakes its output
/// port**, which is what the switch *is*: there is no flag anywhere else that
/// could disagree about whether a controller has them.
///
/// Asserted from the controller's own window rather than from the matrix. The
/// test above used to carry this in two `TO_LINE` counts and cannot any more: an
/// output a controller owns stands on neither axis unless there is a device for
/// it to meet, so holding it there would mean a graph fixture for a fact that
/// has nothing to do with the graph. The window draws the port in its own right,
/// so a bare desk is enough.
#[tracing::instrument(skip_all)]
pub async fn a_controllers_told_port_comes_and_goes_with_its_motors(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-controllers").await?;

    let before = driver.find_all(By::Css(CONTROLLER)).await?.len();
    driver.press_nth(CONTROLLER_ADD, 0).await?;
    driver.wait_count(CONTROLLER, before + 1).await?;

    // The new one is last, for the reason it is in the test above: rows are in
    // the user's own order and one just made goes after everything there.
    driver.press_nth(CONTROLLER_CONFIG, before).await?;

    // Waited for before anything is counted *absent*, since a window that has
    // not drawn yet holds none of everything and would answer both counts below
    // without the desk having said a word.
    driver.wait_count(CONFIG_FEEDBACK, 1).await?;

    // **Made with the control port and no feedback port**: the control port is
    // made whatever the row says, and the feedback one waits for the motors.
    //
    // Nothing out in the machine is joined to either on a bare desk, so the
    // side that *has* a port offers the ghost that goes and finds one, and the
    // side that has none stays words. Which is the whole of the distinction:
    // one of them is waiting for a device, the other for a switch.
    driver.wait_count(CONFIG_ADD_CONTROL, 1).await?;
    driver.wait_count(CONFIG_CONTROL_PORT, 0).await?;
    driver.wait_count(CONFIG_ADD_FEEDBACK, 0).await?;
    driver.wait_count(CONFIG_FEEDBACK_NONE, 1).await?;

    // **Switched on, the port is made and the row offers to wire it.** Both
    // halves are counted: a ghost that appeared while the words stayed would be
    // a row saying the port is there and is not.
    driver.press_nth(CONFIG_FEEDBACK, 0).await?;
    driver.wait_count(CONFIG_ADD_FEEDBACK, 1).await?;
    driver.wait_count(CONFIG_FEEDBACK_NONE, 0).await?;
    driver.wait_count(CONFIG_FEEDBACK_PORT, 0).await?;

    // And off again unmakes it. The control side is counted once more, because
    // a reconcile that took both ports would pass the two counts above.
    driver.press_nth(CONFIG_FEEDBACK, 0).await?;
    driver.wait_count(CONFIG_ADD_FEEDBACK, 0).await?;
    driver.wait_count(CONFIG_FEEDBACK_NONE, 1).await?;
    driver.wait_count(CONFIG_ADD_CONTROL, 1).await?;

    Ok(())
}

/// How many runs of one axis are named after the controller, waited for rather
/// than read: every one of these follows a press that has to reach the desk and
/// come back.
///
/// **Read off the heads, not the lines.** Every run has a head and the head is
/// where the name is; a collapsed run's one line names a channel and not the
/// thing, since the head above it has already said what the thing is.
async fn named(driver: &TestDriver, line: &str, want: usize, after: &str) -> Result<()> {
    driver
        .wait_until(
            &format!("{want} lines named after the controller, once it {after}"),
            async || {
                let names = driver.find_all_texts(By::Css(line)).await?;
                let named = names
                    .iter()
                    .filter(|name| name.contains(CONTROLLER_NAMED))
                    .count();

                Ok(named == want)
            },
        )
        .await
}

/// **A column switch says what the rows have left it.** The columns are derived
/// from the rows — narrow the rows to the machine and the only crossing left is
/// a device meeting a livemix port on its input side — so every other column
/// switch stands over a rectangle the model has already voided.
///
/// What is asserted here is the *conditional* case, and deliberately only that:
/// a switch a different selection would bring back has to say so where it
/// stands rather than by going. Nothing here presses or reads the control
/// switch, whose permanent case is still a question about the model rather than
/// about the bar.
#[tracing::instrument(skip_all)]
pub async fn a_column_switch_says_when_the_rows_can_no_longer_reach_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    // A bar nobody has narrowed reaches the desk's own kinds, or everything
    // below would be passing on a bar that was dead to begin with.
    ensure!(
        driver.find_one_by(TO_BUSES).await?.enabled().await?,
        "a column switch was dead before the rows were narrowed"
    );

    ensure!(
        driver.find_one_by(TO_OUTPUTS).await?.enabled().await?,
        "a column switch was dead before the rows were narrowed"
    );

    // The rows down to the machine alone.
    driver.press_nth(FROM_INPUTS, 0).await?;
    driver.press_nth(FROM_OUTPUTS, 0).await?;
    driver.press_nth(FROM_BUSES, 0).await?;
    driver.press_nth(FROM_CONTROL, 0).await?;
    driver.press_nth(FROM_FEEDBACK, 0).await?;

    // What a device can meet, and the whole of it: a livemix port standing on
    // the side it shows the machine.
    ensure!(
        driver.find_one_by(TO_INPUTS).await?.enabled().await?,
        "the one column a device can reach was refused"
    );

    // And what it cannot. A device against a bus, against another device, or
    // against a port on the wrong side is voided outright, so each of these
    // stands over a column with no crossing in it.
    // Said in an attribute rather than by refusing the press: a switch that is
    // on and unpressable cannot be turned off, which is worse than one that says
    // it will do nothing. See `Routing::filters`.
    for empty in [TO_BUSES, TO_OUTPUTS] {
        driver
            .wait_count(format!("{empty}[data-unreachable='true']").as_str(), 1)
            .await?;

        ensure!(
            driver.find_one_by(empty).await?.enabled().await?,
            "a column the rows cannot reach was left unpressable: {empty}"
        );
    }

    // **And the way back is the press that did it.** A switch disabled by the
    // other axis is not one that has been spent: put a kind back on the rows and
    // the columns it reaches answer again.
    driver.press_nth(FROM_BUSES, 0).await?;

    ensure!(
        driver.find_one_by(TO_OUTPUTS).await?.enabled().await?,
        "a column stayed dead after the rows could reach it again"
    );

    // A bus delivers into an output and into nothing else on this desk, so the
    // switch beside it is still standing over voids. Said in the attribute, as
    // above: nothing here is refused a press.
    driver
        .wait_count(format!("{TO_BUSES}[data-unreachable='true']").as_str(), 1)
        .await?;

    Ok(())
}

/// The head over a run of each kind, on each axis. A head is where a run's name
/// is drawn and so where the press that narrows to it lives.
const FROM_BUS_HEAD: &str =
    "[data-test='routing-head'][data-axis='from'][data-kind='bus'] run-name";
const TO_BUS_HEAD: &str = "[data-test='routing-head'][data-axis='to'][data-kind='bus'] run-name";
const FROM_DEVICE_HEAD: &str =
    "[data-test='routing-head'][data-axis='from'][data-kind='device'] run-name";
/// A device's own lines, which are what the *other* axis leaves standing when
/// one of them is narrowed to a port.
const FROM_DEVICE_LINE: &str = "[data-test='routing-line'][data-axis='from'][data-kind='device']";
const TO_DEVICE_LINE: &str = "[data-test='routing-line'][data-axis='to'][data-kind='device']";

/// **A bus stands on both axes, and a press on one of its heads is about that
/// axis alone.**
///
/// The narrowing was a single field for a while, so pressing a bus anywhere took
/// both sides of the grid with it — and what a bus is *fed by* and what it
/// *delivers to* are two questions, each with its own head to ask it from.
#[tracing::instrument(skip_all)]
pub async fn a_bus_head_narrows_only_the_axis_it_stands_on(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    let rows = driver.find_all_texts(FROM_LINE).await?.len();
    let columns = driver.find_all_texts(TO_LINE).await?.len();

    // The bus is on both axes before anything is pressed, which is what makes
    // "only one of them" a claim worth making.
    driver.wait_count(FROM_BUS, 1).await?;
    driver.wait_count(TO_BUS, 1).await?;

    // Narrowed from the row head: the rows are the bus alone and the columns
    // have not moved.
    driver.press_nth(FROM_BUS_HEAD, 0).await?;

    driver.wait_count(FROM_BUS, 1).await?;
    driver.wait_count(FROM_LINE, 1).await?;
    driver.wait_count(TO_LINE, columns).await?;

    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;

    driver.press_nth(FROM_CLEAR, 0).await?;
    driver.wait_count(FROM_LINE, rows).await?;

    // And the mirror from the column head.
    driver.press_nth(TO_BUS_HEAD, 0).await?;

    driver.wait_count(TO_BUS, 1).await?;
    driver.wait_count(TO_LINE, 1).await?;
    driver.wait_count(FROM_LINE, rows).await?;

    driver.wait_count(TO_CHIP, 1).await?;
    driver.wait_count(FROM_CHIP, 0).await?;

    Ok(())
}

/// **Each axis keeps a narrowing of its own, and they do not overwrite each
/// other.**
///
/// The press composes against what the window already holds, so narrowing the
/// columns after the rows leaves the rows where they were. A press that wrote a
/// whole filter instead would widen the axis it was not about.
#[tracing::instrument(skip_all)]
pub async fn each_axis_keeps_its_own_narrowing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    // A port down the side, then a bus across the top: two narrowings of two
    // different kinds, so neither could be mistaken for the other's.
    driver.press_nth(SOURCE_PORT_NAME, 0).await?;
    driver.wait_count(SOURCE_PORT, 1).await?;

    driver.press_nth(TO_BUS_HEAD, 0).await?;

    // Both hold at once, and each is named in its own group of the bar.
    driver.wait_count(SOURCE_PORT, 1).await?;
    driver.wait_count(FROM_LINE, 1).await?;
    driver.wait_count(TO_LINE, 1).await?;
    driver.wait_count(TO_BUS, 1).await?;

    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 1).await?;

    // **And the way back is per axis too.** Letting the columns go leaves the
    // rows narrowed, which is the same claim from the other end.
    driver.press_nth(TO_CLEAR, 0).await?;

    driver.wait_count(TO_CHIP, 0).await?;
    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(FROM_LINE, 1).await?;

    Ok(())
}

/// **A narrowing is part of the window, so it is stored and comes back.**
///
/// The filter is written into the window's own row on every change to it, and a
/// reload is the only way to ask what the desk kept rather than what this
/// browser last drew.
#[tracing::instrument(skip_all)]
pub async fn a_narrowing_is_stored_and_comes_back_on_a_reload(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    let rows = driver.find_all_texts(FROM_LINE).await?.len();
    ensure!(rows > 1, "{rows} rows, so narrowing to one proves nothing");

    // A bus rather than a port, because a bus is the kind that had no home in
    // what was stored: it was one field for both axes, and the axis it came
    // back on was decided by nothing.
    driver.press_nth(FROM_BUS_HEAD, 0).await?;
    driver.wait_count(FROM_LINE, 1).await?;
    driver.wait_count(FROM_CHIP, 1).await?;

    driver.reload().await?;
    driver.wait_count(MATRIX, 1).await?;

    // Still the rows alone, and still named on the rows' own group: an axis is
    // stored with its narrowing, so a bus does not come back on both.
    driver.wait_count(FROM_LINE, 1).await?;
    driver.wait_count(FROM_BUS, 1).await?;
    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;

    Ok(())
}

/// **A device is narrowed to like anything else with a name, on its own axis.**
#[tracing::instrument(skip_all)]
pub async fn a_device_head_narrows_only_its_own_axis(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    // The machine is on both axes before anything is pressed.
    driver
        .wait_until("the machine to stand on both axes", async || {
            let from = driver.find_all(By::Css(FROM_DEVICE_LINE)).await?.len();
            let to = driver.find_all(By::Css(TO_DEVICE_LINE)).await?.len();
            Ok(from > 0 && to > 0)
        })
        .await?;

    let columns = driver.find_all_texts(TO_LINE).await?.len();

    driver.press_nth(FROM_DEVICE_HEAD, 0).await?;

    // The rows are that device and the columns are untouched — the machine
    // included, which is the half a filter answering for both axes took away.
    driver.wait_count(TO_LINE, columns).await?;
    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;

    driver
        .wait_until("the rows to be the one device", async || {
            let rows = driver.find_all(By::Css(FROM_LINE)).await?.len();
            let device = driver.find_all(By::Css(FROM_DEVICE_LINE)).await?.len();
            Ok(rows > 0 && rows == device)
        })
        .await?;

    Ok(())
}

/// The controller made below, and the two presses on its row that go and find
/// the hardware for each half of it.
const WIRE_CONTROL: &str = "[data-test='controller-wire-in']";
const WIRE_FEEDBACK: &str = "[data-test='controller-wire-out']";

/// **The control and feedback presses pin the controller's port and leave the
/// devices standing to pick from.**
///
/// Which is the whole of what they are for, and what they could not do: a port a
/// controller owns has a line on the axis it does *not* route from only where
/// there is a device out there to meet — and that reading was taken from the
/// device runs the axis had drawn, which a narrowing to a port had just emptied.
/// So each press pinned its port on an axis that then refused to draw it, and
/// both opened a matrix with one side blank.
#[tracing::instrument(skip_all)]
pub async fn the_control_and_feedback_presses_pin_the_controllers_port(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-controllers").await?;

    let before = driver.find_all(By::Css(CONTROLLER)).await?.len();
    driver.press_nth(CONTROLLER_ADD, 0).await?;
    driver.wait_count(CONTROLLER, before + 1).await?;

    let mine = before;

    // Feedback on, so the controller owns both halves and both presses are
    // there to make.
    driver.press_nth(CONTROLLER_FEEDBACK, mine).await?;
    driver
        .wait_until("the controller to be given both of its ports", async || {
            Ok(driver.find_all(By::Css(WIRE_FEEDBACK)).await?.len() == before + 1)
        })
        .await?;

    // **Set control device.** The control port is one of livemix's inputs, so
    // what feeds it is a device *output* — and those are rows. The port is
    // pinned across the top and the machine is left down the side to choose
    // from.
    driver.press_nth(WIRE_CONTROL, mine).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(TO_CHIP, 1).await?;
    driver.wait_count(FROM_CHIP, 0).await?;

    driver
        .wait_until(
            "the pinned port across the top, devices down the side",
            async || {
                let columns = driver.find_all(By::Css(TO_LINE)).await?.len();
                let devices = driver.find_all(By::Css(FROM_DEVICE_LINE)).await?.len();
                Ok(columns == 1 && devices > 0)
            },
        )
        .await?;

    // **And the bar says the same thing the grid does.** The MIDI half of the
    // machine is what a controller is wired from, and it is asked for on the
    // axis the machine stands on. The pinned axis is asked about the control
    // port instead: it draws no devices at all, so a signal switch on over it
    // named a filter the window was not applying.
    switch(driver, FROM_MIDI, true).await?;
    switch(driver, FROM_AUDIO, false).await?;
    switch(driver, FROM_BUSES, false).await?;
    switch(driver, TO_CONTROL, true).await?;
    switch(driver, TO_MIDI, false).await?;
    switch(driver, TO_AUDIO, false).await?;

    // **Set feedback device**, which is the mirror: livemix's output pinned
    // down the side, the machine's inputs across the top.
    driver.press_nth(TO_CLEAR, 0).await?;
    driver.open_window("toolbar-controllers").await?;
    driver.press_nth(WIRE_FEEDBACK, mine).await?;

    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;

    driver
        .wait_until(
            "the pinned port down the side, devices across the top",
            async || {
                let rows = driver.find_all(By::Css(FROM_LINE)).await?.len();
                let devices = driver.find_all(By::Css(TO_DEVICE_LINE)).await?.len();
                Ok(rows == 1 && devices > 0)
            },
        )
        .await?;

    // The mirror of the pair above, and the case the bar got wrong: the rows
    // are the controller's feedback port, so the feedback switch is what is on
    // down that side and neither signal is.
    switch(driver, FROM_FEEDBACK, true).await?;
    switch(driver, FROM_MIDI, false).await?;
    switch(driver, FROM_AUDIO, false).await?;
    switch(driver, FROM_BUSES, false).await?;
    switch(driver, TO_MIDI, true).await?;
    switch(driver, TO_AUDIO, false).await?;
    switch(driver, TO_BUSES, false).await?;

    Ok(())
}

/// The two rows in a strip's menu that open the matrix. One question per axis:
/// what feeds this end, and what it feeds.
const ROUTES_IN: &str = "routes-in";
const ROUTES_OUT: &str = "routes-out";
const PORT_MENU_BUTTON: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const BUS_MENU_BUTTON: &str = "strip[data-target-type='bus'] [data-test='strip-menu']";

/// The way to put the window away between two presses, so the second press is
/// made on a mixer nothing is standing over.
///
/// Matched on the front of the key rather than the whole of it: a routing
/// window is keyed by what it is narrowed to (`routing:<from>:<to>`), so the
/// bare word names only the window nobody has narrowed.
const ROUTING_CLOSE: &str = "[data-window^='routing'] [data-test='window-close']";

/// One of this desk's ports on the axis it is drawn on, which is what tells a
/// side showing the desk from a side showing the machine.
const FROM_PORT_LINE: &str = "[data-test='routing-line'][data-axis='from'][data-kind='port']";
const TO_PORT_LINE: &str = "[data-test='routing-line'][data-axis='to'][data-kind='port']";

/// The MIDI switch on the columns. Its three fellows were already here; this
/// side had never been asked about, the machine having only ever been down the
/// side.
const TO_MIDI: &str = "[data-test='routing-to-midi']";

/// Whether one switch on the bar is on, read off `aria-pressed`.
///
/// The grid cannot answer this on its own. An axis narrowed to one line draws
/// that line whatever else the axis is showing, so a seed that threw a switch it
/// was never asked to throw is invisible until somebody clears the narrowing -
/// which is exactly the bug this pair of presses had.
async fn switch(driver: &TestDriver, test: &str, on: bool) -> Result<()> {
    driver
        .wait_count(format!("{test}[aria-pressed='{on}']").as_str(), 1)
        .await
}

/// Make MIDI ports, a side at a time. The right-click on Add is the only way to
/// a MIDI channel, and everything the `graph` fixture publishes is MIDI, so an
/// audio port has no device out there to be wired to.
async fn add_midi_ports(driver: &TestDriver, inputs: usize, outputs: usize) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;

    let mut made = driver.find_all(By::Css(PORT_STRIPS)).await?.len();

    for (add, count) in [(ADD_INPUT, inputs), (ADD_OUTPUT, outputs)] {
        for _ in 0..count {
            driver.find_one_by(add).await?.context_click().await?;
            driver.wait_count(ADD_MIDI, 1).await?;
            driver.find_one_by(ADD_MIDI).await?.click().await?;

            made += 1;
            driver.wait_count(PORT_STRIPS, made).await?;
        }
    }

    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// **An input port's two presses ask two different questions**, and each is
/// answered on the axis it belongs to.
///
/// What feeds an input is out in the graph, so that press pins the port across
/// the top and leaves the machine down the side to pick from. What an input
/// feeds is inside the desk, so the mirror press pins it down the side and
/// leaves the buses and the outputs across the top - with the machine off that
/// axis entirely, since an input feeds nothing out there.
///
/// One press did both jobs badly before this: it pinned the port on whichever
/// axis it happened to stand on and left the other side showing everything.
#[tracing::instrument(skip_all)]
pub async fn an_inputs_two_presses_ask_the_machine_then_the_desk(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_midi_ports(driver, 1, 1).await?;

    let buses = driver.find_all(By::Css(BUS_STRIPS)).await?.len();

    ensure!(
        buses > 0,
        "the desk drew no buses, so the outward press has nothing to show"
    );

    driver.strip_menu(PORT_MENU_BUTTON, 0, ROUTES_IN).await?;
    driver.wait_count(MATRIX, 1).await?;

    // The port across the top, on its own.
    driver.wait_count(TO_CHIP, 1).await?;
    driver.wait_count(FROM_CHIP, 0).await?;
    driver.wait_count(TO_LINE, 1).await?;

    // And the machine down the side, with nothing of this desk beside it.
    driver
        .wait_until("the machine to be all there is to pick from", async || {
            let rows = driver.find_all(By::Css(FROM_LINE)).await?.len();
            let devices = driver.find_all(By::Css(FROM_DEVICE_LINE)).await?.len();
            Ok(devices > 0 && rows == devices)
        })
        .await?;

    switch(driver, FROM_MIDI, true).await?;
    switch(driver, FROM_AUDIO, false).await?;
    switch(driver, FROM_BUSES, false).await?;
    switch(driver, FROM_INPUTS, false).await?;

    // The pinned side draws the port by its own switch and says nothing about
    // devices, which is what both signals being off means there.
    switch(driver, TO_INPUTS, true).await?;
    switch(driver, TO_BUSES, false).await?;
    switch(driver, TO_MIDI, false).await?;
    switch(driver, TO_AUDIO, false).await?;

    driver.snapshot("routing-input-fed-by").await?;

    driver.press_nth(ROUTING_CLOSE, 0).await?;
    driver.wait_count(MATRIX, 0).await?;

    // And the other way round, which is the same port asking the other
    // question.
    driver.strip_menu(PORT_MENU_BUTTON, 0, ROUTES_OUT).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;
    driver.wait_count(FROM_LINE, 1).await?;

    // The buses and the outputs, and no device: what an input feeds is all
    // inside this desk.
    driver.wait_count(TO_DEVICE_LINE, 0).await?;
    driver.wait_count(TO_BUS, buses).await?;
    driver.wait_count(TO_PORT_LINE, 1).await?;

    switch(driver, TO_BUSES, true).await?;
    switch(driver, TO_OUTPUTS, true).await?;
    switch(driver, TO_INPUTS, false).await?;
    switch(driver, TO_MIDI, false).await?;
    switch(driver, TO_AUDIO, false).await?;
    switch(driver, FROM_INPUTS, true).await?;

    Ok(())
}

/// **An output port's two presses are the mirror of an input's.**
///
/// What feeds an output is this desk - the inputs that reach it directly and the
/// buses that deliver into it - and what an output feeds is the machine. So the
/// axis each press pins is the same one, and what stands opposite it is the
/// other half of the flow.
#[tracing::instrument(skip_all)]
pub async fn an_outputs_two_presses_are_the_mirror_of_an_inputs(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_midi_ports(driver, 1, 1).await?;

    let buses = driver.find_all(By::Css(BUS_STRIPS)).await?.len();

    ensure!(
        buses > 0,
        "the desk drew no buses, so the inward press has nothing to show"
    );

    // The second port strip is the output: they are made inputs first and the
    // mixer draws them in that order.
    driver.strip_menu(PORT_MENU_BUTTON, 1, ROUTES_IN).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(TO_CHIP, 1).await?;
    driver.wait_count(FROM_CHIP, 0).await?;
    driver.wait_count(TO_LINE, 1).await?;

    driver.wait_count(FROM_DEVICE_LINE, 0).await?;
    driver.wait_count(FROM_BUS, buses).await?;
    driver.wait_count(FROM_PORT_LINE, 1).await?;

    switch(driver, FROM_INPUTS, true).await?;
    switch(driver, FROM_BUSES, true).await?;
    switch(driver, FROM_MIDI, false).await?;
    switch(driver, FROM_AUDIO, false).await?;
    switch(driver, TO_OUTPUTS, true).await?;

    driver.press_nth(ROUTING_CLOSE, 0).await?;
    driver.wait_count(MATRIX, 0).await?;

    driver.strip_menu(PORT_MENU_BUTTON, 1, ROUTES_OUT).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;
    driver.wait_count(FROM_LINE, 1).await?;

    driver
        .wait_until("the machine to be all there is to feed", async || {
            let columns = driver.find_all(By::Css(TO_LINE)).await?.len();
            let devices = driver.find_all(By::Css(TO_DEVICE_LINE)).await?.len();
            Ok(devices > 0 && columns == devices)
        })
        .await?;

    switch(driver, TO_MIDI, true).await?;
    switch(driver, TO_AUDIO, false).await?;
    switch(driver, TO_BUSES, false).await?;
    switch(driver, FROM_OUTPUTS, true).await?;
    switch(driver, FROM_MIDI, false).await?;
    switch(driver, FROM_AUDIO, false).await?;

    driver.snapshot("routing-output-feeds").await?;

    Ok(())
}

/// **A bus is fed by the inputs and feeds the outputs**, and neither of its two
/// presses puts the machine on the grid: a bus is a mix inside this desk and has
/// no end out in the graph at all.
#[tracing::instrument(skip_all)]
pub async fn a_buss_two_presses_stay_inside_the_desk(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_midi_ports(driver, 1, 1).await?;

    driver.strip_menu(BUS_MENU_BUTTON, 0, ROUTES_IN).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(TO_CHIP, 1).await?;
    driver.wait_count(FROM_CHIP, 0).await?;
    driver.wait_count(TO_LINE, 1).await?;

    // The inputs alone: a bus is not fed by another bus, and the machine reaches
    // an input rather than a mix.
    driver.wait_count(FROM_DEVICE_LINE, 0).await?;
    driver.wait_count(FROM_BUS, 0).await?;
    driver.wait_count(FROM_PORT_LINE, 1).await?;

    switch(driver, FROM_INPUTS, true).await?;
    switch(driver, FROM_BUSES, false).await?;
    switch(driver, FROM_MIDI, false).await?;
    switch(driver, FROM_AUDIO, false).await?;
    switch(driver, TO_BUSES, true).await?;

    driver.press_nth(ROUTING_CLOSE, 0).await?;
    driver.wait_count(MATRIX, 0).await?;

    driver.strip_menu(BUS_MENU_BUTTON, 0, ROUTES_OUT).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;
    driver.wait_count(FROM_LINE, 1).await?;

    driver.wait_count(TO_DEVICE_LINE, 0).await?;
    driver.wait_count(TO_BUS, 0).await?;
    driver.wait_count(TO_PORT_LINE, 1).await?;

    switch(driver, TO_OUTPUTS, true).await?;
    switch(driver, TO_BUSES, false).await?;
    switch(driver, TO_MIDI, false).await?;
    switch(driver, TO_AUDIO, false).await?;
    switch(driver, FROM_BUSES, true).await?;

    driver.snapshot("routing-bus-feeds").await?;

    Ok(())
}

/// **The machine is narrowed to the half the end could carry**, which is the
/// port's own signal and not a constant.
///
/// Everything the `graph` fixture publishes is MIDI, so an audio input asking
/// what feeds it is asking about a machine none of whose lines it could take -
/// and the answer is an empty side with the audio switch on, rather than the
/// MIDI devices offered to a port that cannot join them.
#[tracing::instrument(skip_all)]
pub async fn a_wiring_press_asks_the_machine_for_what_this_end_carries(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // An audio input first, then a MIDI one, so the two presses below are the
    // same press made on two ports that differ in one thing.
    add_ports(driver, 1, 0).await?;
    add_midi_ports(driver, 1, 0).await?;

    driver.strip_menu(PORT_MENU_BUTTON, 0, ROUTES_IN).await?;
    driver.wait_count(MATRIX, 1).await?;

    switch(driver, FROM_AUDIO, true).await?;
    switch(driver, FROM_MIDI, false).await?;
    driver.wait_count(FROM_LINE, 0).await?;

    driver.press_nth(ROUTING_CLOSE, 0).await?;
    driver.wait_count(MATRIX, 0).await?;

    driver.strip_menu(PORT_MENU_BUTTON, 1, ROUTES_IN).await?;
    driver.wait_count(MATRIX, 1).await?;

    switch(driver, FROM_MIDI, true).await?;
    switch(driver, FROM_AUDIO, false).await?;

    driver
        .wait_until("the MIDI machine to be there to pick from", async || {
            Ok(driver.find_all(By::Css(FROM_DEVICE_LINE)).await?.len() > 0)
        })
        .await?;

    Ok(())
}

/// The same two presses in the edit window's titlebar, which is the other place
/// a port or a bus is asked where it is wired.
const CONFIG_ROUTES_IN: &str = "[data-test='config-routes-in']";
const CONFIG_ROUTES_OUT: &str = "[data-test='config-routes-out']";

/// **The edit window asks the same two questions the strip's menu does.**
///
/// It carried one press, which opened the port pinned on whichever axis its
/// direction put it on. Two now, and they are the strip's own: the edit window
/// is aimed at the same end and has no third reading of the question.
///
/// The second press is made with the matrix already up, so this is also the one
/// test that watches a seed land on a window being retargeted rather than
/// opened.
#[tracing::instrument(skip_all)]
pub async fn the_edit_window_asks_the_same_two_questions(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_midi_ports(driver, 1, 1).await?;

    driver.strip_menu(PORT_MENU_BUTTON, 0, "config").await?;

    driver.wait_count(CONFIG_ROUTES_IN, 1).await?;
    driver.wait_count(CONFIG_ROUTES_OUT, 1).await?;

    driver.press_nth(CONFIG_ROUTES_IN, 0).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(TO_CHIP, 1).await?;
    driver.wait_count(FROM_CHIP, 0).await?;

    driver
        .wait_until("the machine to be all there is to pick from", async || {
            let rows = driver.find_all(By::Css(FROM_LINE)).await?.len();
            let devices = driver.find_all(By::Css(FROM_DEVICE_LINE)).await?.len();
            Ok(devices > 0 && rows == devices)
        })
        .await?;

    switch(driver, FROM_MIDI, true).await?;
    switch(driver, TO_INPUTS, true).await?;

    // And the other way, onto the window that is already up.
    driver.press_nth(CONFIG_ROUTES_OUT, 0).await?;

    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;
    driver.wait_count(TO_DEVICE_LINE, 0).await?;

    switch(driver, TO_BUSES, true).await?;
    switch(driver, TO_OUTPUTS, true).await?;
    switch(driver, TO_MIDI, false).await?;
    switch(driver, FROM_INPUTS, true).await?;

    Ok(())
}
