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
const DIRECT_CELL: &str = "[data-test='routing-direct-cell'] .livemix-link-toggle";
const DIRECT_ON: &str = "[data-test='routing-direct-cell'] .livemix-link-toggle.livemix-on";
const DIRECT_OFF: &str = "[data-test='routing-direct-cell'] .livemix-link-toggle.livemix-off";
const SEND_CELL: &str = "[data-test='routing-send-cell'] .livemix-link-toggle";
const DELIVER_CELL: &str = "[data-test='routing-deliver-cell'] .livemix-link-toggle";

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

    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(DIRECT_CELL, 1).await?;
    driver.wait_count(DIRECT_OFF, 1).await?;

    driver.press_nth(DIRECT_CELL, 0).await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    driver.reload().await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    driver.press_nth(DIRECT_CELL, 0).await?;
    driver.wait_count(DIRECT_OFF, 1).await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn a_midi_direct_out_survives_without_audio_channels(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;

    for (index, add) in [ADD_INPUT, ADD_OUTPUT].into_iter().enumerate() {
        driver.find_one_by(add).await?.context_click().await?;
        driver.press_nth("[data-test='add-signal-midi']", 0).await?;
        driver.wait_count(PORT_STRIPS, index + 1).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;
    driver.open_window("toolbar-routing").await?;
    driver.wait_count(DIRECT_OFF, 1).await?;
    driver.press_nth(DIRECT_CELL, 0).await?;
    driver.wait_count(DIRECT_ON, 1).await?;
    driver.reload().await?;
    driver.wait_count(DIRECT_ON, 1).await?;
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

    driver.wait_count(DIRECT_CELL, 1).await?;
    driver.wait_count(DIRECT_OFF, 1).await?;

    driver.press_nth(DIRECT_CELL, 0).await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    driver.reload().await?;
    driver.wait_count(DIRECT_ON, 1).await?;

    driver.press_nth(OPEN_SOURCE_PORT, 0).await?;
    driver.wait_count(DIRECT_CELL, 2).await?;
    driver.wait_count(DIRECT_ON, 2).await?;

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

    driver.wait_count(DIRECT_CELL, 1).await?;

    driver.press_nth(OPEN_SOURCE_PORT, 0).await?;
    driver.press_nth(OPEN_DEST_PORT, 0).await?;
    driver.wait_count(DIRECT_CELL, 4).await?;

    driver.reload().await?;
    driver.wait_count(DIRECT_CELL, 4).await?;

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

    driver.press_nth(OPEN_SOURCE_PORT, 0).await?;
    driver.press_nth(OPEN_DEST_PORT, 0).await?;

    driver.wait_count(DIRECT_CELL, 4).await?;
    driver.wait_count(DIRECT_OFF, 4).await?;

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

    driver.wait_count(SEND_CELL, 1).await?;
    driver.wait_count(DELIVER_CELL, 1).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    driver.wait_count(VOID_CELL, 1).await?;

    driver
        .wait_count(&format!("{VOID_CELL} .livemix-link-toggle"), 0)
        .await?;

    driver.snapshot("routing-matrix").await?;

    driver.press_nth(OPEN, 0).await?;
    driver.wait_count(VOID_CELL, 4).await?;
    driver.wait_count(SEND_CELL, 2).await?;
    driver.wait_count(DELIVER_CELL, 2).await?;

    Ok(())
}

/// The filters on the matrix: one run of icon presses per side, each standing
/// against the first row or column it narrows. An effect is not among them,
/// being a detail of a channel rather than a kind of thing on an axis.
const FROM_INPUTS: &str = "[data-test='routing-from-inputs']";
const FROM_OUTPUTS: &str = "[data-test='routing-from-outputs']";
const FROM_BUSES: &str = "[data-test='routing-from-buses']";
const FROM_CONTROL: &str = "[data-test='routing-from-control']";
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
const DEV_LABEL: &str = "[data-test='routing-filter-bar'] .livemix-matrix-filter-set-name";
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

    driver.wait_count(FROM_DEVICES, 0).await?;
    driver.wait_count(TO_DEVICES, 0).await?;
    driver.wait_count(DEV_LABEL, 2).await?;

    driver.wait_count(TO_AUDIO, 1).await?;

    driver.snapshot("routing-signal-switches").await?;

    Ok(())
}

/// **Pressing a name narrows the window to that thing, on that name's own
/// axis.**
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

    driver.press_nth(SOURCE_PORT_NAME, 0).await?;

    driver.wait_count(SOURCE_PORT, 1).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(TO_LINE, columns).await?;

    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;

    driver.press_nth(FROM_CLEAR, 0).await?;
    driver.wait_count(FROM_LINE, rows).await?;
    driver.wait_count(FROM_CHIP, 0).await?;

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

/// **A run's name is reached by keyboard too, wherever a press on it narrows
/// the window.** Focusing it and pressing Enter narrows the same axis a click
/// on it would.
#[tracing::instrument(skip_all)]
pub async fn pressing_enter_on_a_name_narrows_the_window_same_as_a_click(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    let rows = driver.find_all_texts(FROM_LINE).await?.len();

    ensure!(rows > 1, "{rows} rows, so narrowing to one proves nothing");

    let name = driver.find_first(By::Css(SOURCE_PORT_NAME)).await?;

    ensure!(
        name.attr("tabindex").await? == "0",
        "a narrowable run-name must be focusable"
    );
    ensure!(
        name.attr("role").await? == "button",
        "a narrowable run-name must say what it is"
    );

    name.focus().await?;
    driver.press_key(Key::Enter).await?;

    driver.wait_count(SOURCE_PORT, 1).await?;
    driver.wait_count(FROM_CHIP, 1).await?;

    Ok(())
}

/// Filtering a signal leaves the desk's own lines alone.
#[tracing::instrument(skip_all)]
pub async fn the_signal_filter_leaves_this_desks_own_lines_alone(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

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

    driver.press_nth(FROM_MIDI, 0).await?;
    driver.wait_count(FROM_LINE, rows).await?;

    driver.press_nth(FROM_AUDIO, 0).await?;
    driver.wait_count(FROM_LINE, rows).await?;

    Ok(())
}

/// The menu size, which a choice track's options speak at. See `DESIGN.md`,
/// short sets of choices.
const CHOICE_TEXT: &str = "13px";

/// **The switches stand over the matrix and the words they left stand on it.**
#[tracing::instrument(skip_all)]
pub async fn the_filters_stand_over_the_matrix_and_the_words_stay_on_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(FILTER_BAR, 1).await?;
    driver.wait_count(FILTER_GROUP, 2).await?;
    driver.wait_count(FROM_GROUP, 1).await?;
    driver.wait_count(TO_GROUP, 1).await?;

    driver.wait_count(AUDIO_IN_BAR, 1).await?;

    driver.wait_count(BAR_IN_MATRIX, 0).await?;

    driver.wait_count(AXIS_ON_GRID, 2).await?;
    driver.wait_count(FROM_ON_GRID, 1).await?;
    driver.wait_count(TO_ON_GRID, 1).await?;
    driver.wait_count(AXIS_IN_BAR, 0).await?;

    let bar = driver.find_one_by(FILTER_BAR).await?;
    let bar_font = bar.css("font-size").await?;
    let bar_px = bar_font.trim_end_matches("px").parse::<f64>()?;
    ensure!(
        bar_font == CHOICE_TEXT,
        "the filter bar must speak at a choice track's {CHOICE_TEXT}, not {bar_font}"
    );
    let labels = driver
        .find_all(By::Css(
            "[data-test='routing-filter-bar'] .livemix-matrix-filter-name",
        ))
        .await?;
    ensure!(
        !labels.is_empty(),
        "the filter bar has no labels to measure"
    );
    let bounds = bar.rect().await?;
    for label in labels {
        ensure!(
            label.css("font-size").await? == bar_font,
            "a filter label must inherit the bar's size, not the matrix's or another reduction"
        );
        let rect = label.rect().await?;
        ensure!(
            rect.width > 0.0
                && rect.height + 1.0 >= bar_px
                && rect.x >= bounds.x
                && rect.x + rect.width <= bounds.x + bounds.width
                && rect.y >= bounds.y
                && rect.y + rect.height <= bounds.y + bounds.height,
            "a filter label escapes its bar: {rect:?}, bar {bounds:?}"
        );
    }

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

    driver.wait_count(DIRECT_CELL, 1).await?;
    driver.wait_count(SEND_CELL, 1).await?;
    driver.wait_count(DELIVER_CELL, 1).await?;

    driver.snapshot("routing-filters").await?;

    driver.press_nth(TO_BUSES, 0).await?;
    driver.wait_count(SEND_CELL, 0).await?;
    driver.wait_count(DELIVER_CELL, 1).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    driver.press_nth(FROM_BUSES, 0).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    driver.reload().await?;
    driver.wait_count(SEND_CELL, 0).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    ensure!(
        !driver.find_one_by(TO_OUTPUTS).await?.disabled().await?,
        "the bar refused a side's last kind"
    );

    driver.press_nth(TO_OUTPUTS, 0).await?;

    driver.wait_count(MATRIX, 1).await?;
    driver.wait_count(DIRECT_CELL, 0).await?;
    driver.wait_count(ADD_FROM, 1).await?;
    driver.wait_count(ADD_TO, 1).await?;

    driver.snapshot("routing-empty").await?;

    driver.reload().await?;
    driver.wait_count(MATRIX, 1).await?;
    driver.wait_count(DIRECT_CELL, 0).await?;

    driver.press_nth(TO_OUTPUTS, 0).await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    driver.press_nth(TO_BUSES, 0).await?;
    driver.wait_count(SEND_CELL, 1).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;

    ensure!(
        !driver.find_one_by(FROM_INPUTS).await?.disabled().await?,
        "the bar refused the From side's last kind"
    );

    driver.press_nth(FROM_INPUTS, 0).await?;
    driver.wait_count(MATRIX, 1).await?;
    driver.wait_count(SEND_CELL, 0).await?;

    driver.press_nth(FROM_INPUTS, 0).await?;
    driver.wait_count(SEND_CELL, 1).await?;

    let lines = driver.find_all(By::Css(TO_LINE)).await?.len();

    driver.find_one_by(ADD_TO).await?.click().await?;
    driver.wait_count(ADD_MENU_PORT, 1).await?;
    driver.wait_count(ADD_MENU_MIDI, 1).await?;

    driver.find_one_by(ADD_MENU_PORT).await?.click().await?;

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

    let from = driver.find_all(By::Css(FROM_BUS)).await?.len();
    let to = driver.find_all(By::Css(TO_BUS)).await?.len();
    ensure!(from > 0 && to > 0, "a fresh desk drew no bus at all");

    driver.find_one_by(ADD_FROM).await?.click().await?;
    driver.wait_count(ADD_MENU_BUS, 1).await?;
    driver.find_one_by(ADD_MENU_BUS).await?.click().await?;

    driver.wait_count(ADD_MENU_BUS, 0).await?;
    driver.wait_count(FROM_BUS, from + 1).await?;
    driver.wait_count(TO_BUS, to + 1).await?;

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
const SLOT: &str = "[data-test='routing-line'][data-kind='effect'] run-band.livemix-effect";

/// **A plugin's port is metered like any other port**, along the foot of the
/// band on a row and down its side on a column.
const EFFECT_METER_LINE: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from'] \
     line-meter.livemix-run-meter-line";
const EFFECT_METER_COLUMN: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='to'] \
     .livemix-meter.livemix-run-meter-column";

const KEY_CELL: &str = "[data-test='routing-key-cell'] .livemix-link-toggle";
const KEY_ON: &str = "[data-test='routing-key-cell'] .livemix-link-toggle.livemix-on";
const TAP_CELL: &str = "[data-test='routing-tap-cell'] .livemix-link-toggle";
const TAP_ON: &str = "[data-test='routing-tap-cell'] .livemix-link-toggle.livemix-on";

/// The press on a channel that reveals the effects running on it.
/// The press that reveals the effects on a channel — **only the ones with
/// something to reveal**.
/// The chain of a channel, standing on the axis its effects' ports do not.
const CHAIN_LINE_TO: &str = "[data-test='routing-line'][data-kind='chain'][data-axis='to']";

/// **The chain end is metered like the effect ports standing in it**, and the
/// axis says which of its two signals: a row reads what the strip handed the
/// chain, a column reads what the chain hands on.
const CHAIN_METER_LINE: &str = "[data-test='routing-line'][data-kind='chain'][data-axis='from'] \
     line-meter.livemix-run-meter-line";
const CHAIN_METER_COLUMN: &str = "[data-test='routing-line'][data-kind='chain'][data-axis='to'] \
     .livemix-meter.livemix-run-meter-column";

const SHOW_FX: &str = "[data-test='routing-fx']:not([aria-disabled])";
const SHOW_FX_FROM: &str = "[data-axis='from'] [data-test='routing-fx']:not([aria-disabled])";
/// The same press on the other axis. Kept apart since `Opened::Effects` grew an
/// axis: an effect's outputs are rows and its inputs are columns, so each side
/// is asked for on its own head.
const SHOW_FX_TO: &str = "[data-axis='to'] [data-test='routing-fx']:not([aria-disabled])";

/// Add `kind` to the chain of the `index`th port strip, from that strip's own
/// effects rail. Closes the rail again on the way out, so that two strips
/// worked on in a row never both sit in add mode at once -- which would leave
/// nothing to say whose gap `[data-test='plugin-drop-zone']` matches first.
async fn add_plugin(driver: &TestDriver, index: usize, kind: &str) -> Result<()> {
    add_plugin_at(driver, index, kind, 0).await
}

/// The same, through the gap of the caller's choosing rather than the first
/// one. The rail runs pre-fader gaps, the FADER slot, then post-fader gaps, so
/// the gap decides which side of the fader the effect lands on.
async fn add_plugin_at(driver: &TestDriver, index: usize, kind: &str, gap: usize) -> Result<()> {
    let fx = "strip[data-target-type='port'] [data-test='plugins']";

    driver.press_nth(fx, index).await?;
    driver
        .press_nth(
            ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']",
            gap,
        )
        .await?;
    driver
        .press_nth(&format!("[data-test='plugin-pick'][data-kind='{kind}']"), 0)
        .await?;
    driver.press_nth(fx, index).await?;

    Ok(())
}

/// A slot on the strip's own rail, by the side of the fader it runs on.
const RAIL_PRE: &str = "strip [data-test='plugin-slot'].livemix-pre-fader";
const RAIL_POST: &str = "strip [data-test='plugin-slot'].livemix-post-fader";

/// The same two sides where the matrix draws them, on the row axis alone so
/// that the count does not depend on how many channels the effect opened out
/// across the top.
const SLOT_PRE: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from'] \
     run-band.livemix-effect.livemix-pre-fader";
const SLOT_POST: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from'] \
     run-band.livemix-effect.livemix-post-fader";

/// The one strength the tint is drawn at wherever it is drawn. Read back off
/// the browser's own colour parser, so a `color-mix()` and an `rgba()` are the
/// same measurement.
const TINT: f64 = 0.22;

/// What one of these is wearing: how strong its tint is, and what colour it
/// resolves to.
async fn tint(driver: &TestDriver, selector: &str) -> Result<(f64, String)> {
    let element = driver.find_one_by(selector).await?;

    let alpha = driver.color_alpha(&element, "background-color").await?;
    let color = driver.computed(&element, "", "background-color").await?;

    Ok((alpha, color))
}

/// Both sides carry the same strength, and only their colour tells them apart.
fn tells_the_sides_apart(where_at: &str, pre: (f64, String), post: (f64, String)) -> Result<()> {
    for (side, (alpha, _)) in [("pre-fader", &pre), ("post-fader", &post)] {
        ensure!(
            (alpha - TINT).abs() < 0.01,
            "the {side} tint on the {where_at} is {alpha}, not the {TINT} every other one is drawn at"
        );
    }

    ensure!(
        pre.1 != post.1,
        "the {where_at}'s pre-fader and post-fader sides both resolve to {:?}, so nothing tells them apart",
        pre.1
    );

    Ok(())
}

/// Every tinted slot or gap names its fader side and tint in text.
async fn fader_side_titles(driver: &TestDriver, pre: &str, post: &str) -> Result<()> {
    for (selector, explanation) in [
        (pre, "runs before the fader (red tint)"),
        (post, "runs after the fader (green tint)"),
    ] {
        let titles = driver.find_all_attrs(selector, "title").await?;
        ensure!(!titles.is_empty(), "no tinted elements match {selector}");

        for title in titles {
            ensure!(
                title.contains(explanation),
                "{selector} tooltip {title:?} does not explain {explanation:?}"
            );
        }
    }

    Ok(())
}

/// **Which side of the fader a thing runs on is readable off its tint**, and
/// is one strength wherever it is drawn.
///
/// The two washes had drifted apart -- the rail's slots at 8%, its gaps at 25%,
/// and the matrix at 22% through a rule naming an element the matrix had
/// stopped drawing, so the matrix showed no tint at all. The rail's are one
/// mixin now; the matrix draws an effect in its strip's colour and colours the
/// effect's power glyph by side instead. The matrix's own crossing glyphs say
/// something else entirely and must go on saying it: a link for a made route,
/// a plus for an offered one, a minus for a crossing that cannot be made.
#[tracing::instrument(skip_all)]
pub async fn each_side_of_the_fader_wears_its_own_tint(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    add_plugin(driver, 0, "builtin:compressor").await?;
    add_plugin_at(driver, 0, "builtin:compressor", 2).await?;

    driver.wait_count(RAIL_PRE, 1).await?;
    driver.wait_count(RAIL_POST, 1).await?;

    let pre = tint(driver, RAIL_PRE).await?;
    let post = tint(driver, RAIL_POST).await?;

    driver.snapshot("fader-tint-rail").await?;
    tells_the_sides_apart("strip's rail", pre, post)?;
    fader_side_titles(driver, RAIL_PRE, RAIL_POST).await?;

    // Bypassing an effect changes its action hint, but not its fader side.
    for selector in [RAIL_PRE, RAIL_POST] {
        driver
            .press_nth(&format!("{selector} .livemix-chain-power"), 0)
            .await?;
    }
    driver
        .wait_count("strip [data-test='plugin-slot'].livemix-bypassed", 2)
        .await?;
    fader_side_titles(driver, RAIL_PRE, RAIL_POST).await?;
    for selector in [RAIL_PRE, RAIL_POST] {
        driver
            .press_nth(&format!("{selector} .livemix-chain-power"), 0)
            .await?;
    }
    driver
        .wait_count("strip [data-test='plugin-slot'].livemix-bypassed", 0)
        .await?;

    let fx = "strip[data-target-type='port'] [data-test='plugins']";
    driver.press_nth(fx, 0).await?;
    driver
        .wait_count(
            ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']",
            4,
        )
        .await?;
    fader_side_titles(
        driver,
        ".livemix-chain.livemix-adding chain-drop.livemix-pre-fader",
        ".livemix-chain.livemix-adding chain-drop.livemix-post-fader",
    )
    .await?;
    driver.press_nth(fx, 0).await?;

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX_FROM, 0).await?;

    driver.wait_count(SLOT_PRE, 1).await?;
    driver.wait_count(SLOT_POST, 1).await?;

    // The matrix draws an effect's row in its strip's own colour, so the side
    // is carried by the effect's power glyph rather than by a second wash.
    let glyph = async |selector: &str| -> Result<String> {
        let power = driver
            .find_one_by(&format!("{selector} .livemix-run-effect-power"))
            .await?;
        driver.computed(&power, "", "color").await
    };

    let pre = glyph(SLOT_PRE).await?;
    let post = glyph(SLOT_POST).await?;

    driver.snapshot("fader-tint-matrix").await?;
    ensure!(
        pre != post,
        "the matrix's pre-fader and post-fader power glyphs both read {pre:?}, so nothing tells them apart"
    );
    fader_side_titles(driver, SLOT_PRE, SLOT_POST).await?;

    for selector in [SLOT_PRE, SLOT_POST] {
        driver
            .press_nth(&format!("{selector} [data-test='routing-power']"), 0)
            .await?;
    }
    driver
        .wait_count(&format!("{SLOT}.livemix-bypassed"), 2)
        .await?;
    fader_side_titles(driver, SLOT_PRE, SLOT_POST).await?;
    for selector in [SLOT_PRE, SLOT_POST] {
        driver
            .press_nth(&format!("{selector} [data-test='routing-power']"), 0)
            .await?;
    }
    driver
        .wait_count(&format!("{SLOT}.livemix-bypassed"), 0)
        .await?;

    let off = driver
        .find_all(By::Css(".livemix-link-toggle.livemix-off"))
        .await?
        .len();
    let plus = driver
        .find_all(By::Css(
            ".livemix-link-toggle.livemix-off icon[name='plus']",
        ))
        .await?
        .len();

    ensure!(
        off > 0 && off == plus,
        "{off} crossings are offered but {plus} of them draw the plus that says so"
    );

    let void = driver.find_all(By::Css(VOID_CELL)).await?.len();
    let minus = driver
        .find_all(By::Css(format!("{VOID_CELL} icon[name='minus-small']")))
        .await?
        .len();

    ensure!(
        void == minus,
        "{void} crossings cannot be made but {minus} of them draw the minus that says so"
    );

    for element in driver.find_all(By::Css(".livemix-link-toggle")).await? {
        let image = driver.computed(&element, "", "background-image").await?;

        ensure!(
            image == "none",
            "a crossing carries a background-image {image:?}, when nothing should paint one there"
        );
    }

    driver
        .press_nth(".livemix-link-toggle.livemix-off", 0)
        .await?;

    let on = driver
        .find_all(By::Css(".livemix-link-toggle.livemix-on"))
        .await?
        .len();
    let link = driver
        .find_all(By::Css(".livemix-link-toggle.livemix-on icon[name='link']"))
        .await?
        .len();

    ensure!(
        on > 0 && on == link,
        "{on} crossings are made but {link} of them draw the link that says so"
    );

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

    add_plugin(driver, 0, "builtin:compressor").await?;

    driver.open_window("toolbar-routing").await?;

    driver.wait_count(EFFECT, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 0).await?;
    driver.wait_count(KEY_CELL, 0).await?;
    driver.wait_count(TAP_CELL, 0).await?;

    driver.wait_count(SHOW_FX_FROM, 1).await?;
    driver.press_nth(SHOW_FX_FROM, 0).await?;

    driver.wait_count(EFFECT, 1).await?;

    let columns = driver.find_all(By::Css(EFFECT_COLUMN)).await?.len();

    ensure!(
        columns == 0,
        "pressing the rows drew {columns} effect lines across the top as well"
    );

    driver.press_nth(SHOW_FX_TO, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 2).await?;

    driver.wait_count(SLOT, 3).await?;
    driver
        .wait_count(
            &format!("{SLOT}.livemix-pre-fader, {SLOT}.livemix-post-fader"),
            3,
        )
        .await?;

    driver.wait_count(EFFECT_METER_LINE, 1).await?;
    driver.wait_count(EFFECT_METER_COLUMN, 2).await?;

    driver.wait_count(CHAIN_METER_LINE, 1).await?;
    driver.wait_count(CHAIN_METER_COLUMN, 1).await?;

    driver.wait_count(KEY_CELL, 2).await?;
    driver.wait_count(KEY_ON, 0).await?;

    driver.press_nth(KEY_CELL, 1).await?;
    driver.wait_count(KEY_ON, 1).await?;
    driver.snapshot("routing-effect").await?;

    driver.wait_count(TAP_ON, 0).await?;
    driver.press_nth(TAP_CELL, 0).await?;
    driver.wait_count(TAP_ON, 1).await?;

    driver.reload().await?;
    driver.wait_count(EFFECT, 1).await?;
    driver.wait_count(EFFECT_COLUMN, 2).await?;
    driver.wait_count(KEY_ON, 1).await?;
    driver.wait_count(TAP_ON, 1).await?;

    driver.press_nth(SHOW_FX_FROM, 0).await?;
    driver.wait_count(EFFECT, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 2).await?;

    driver.press_nth(SHOW_FX_TO, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 0).await?;

    Ok(())
}

/// **An effect is drawn beside its channel, never in place of it.**
#[tracing::instrument(skip_all)]
pub async fn an_effects_channel_is_not_drawn_where_it_does_not_stand(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    add_plugin(driver, 0, "builtin:compressor").await?;

    driver.open_window("toolbar-routing").await?;

    driver.wait_count(SHOW_FX, 1).await?;
    driver.wait_count(SHOW_FX_FROM, 1).await?;

    driver.press_nth(SHOW_FX_FROM, 0).await?;

    driver.wait_count(EFFECT, 1).await?;
    driver.wait_count(EFFECT_COLUMN, 0).await?;
    driver.wait_count(KEY_CELL, 0).await?;

    // The channel *does* arrive on the other axis, carrying its chain and
    // nothing else: an output on the rows joins the chain, and the chain is
    // where the effect's ports are not. So there are two switches now, and
    // still no effect port on the columns.
    driver.wait_count(SHOW_FX, 2).await?;
    driver.wait_count(CHAIN_LINE_TO, 1).await?;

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

    driver.press_nth(SHOW_FX_TO, 0).await?;
    driver.wait_count(EFFECT_COLUMN, 2).await?;

    driver.wait_count(IN_CHAIN, 3).await?;
    driver.wait_count(POWER, 3).await?;

    driver.snapshot("routing-effect-slot").await?;

    let carried = format!("{EFFECT} [data-test='routing-in-chain']");

    ensure!(
        driver.find_one_by(&carried).await?.pressed().await?,
        "an effect came up already taken out of the chain it is in"
    );

    driver.press_nth(&carried, 0).await?;

    driver
        .wait_until("the effect to be taken out of its chain", async || {
            Ok(!driver.find_one_by(&carried).await?.pressed().await?)
        })
        .await?;

    driver.press_nth(POWER, 0).await?;

    driver
        .wait_count(
            "[data-test='routing-line'] run-band.livemix-effect.livemix-bypassed",
            3,
        )
        .await?;

    driver.reload().await?;

    driver
        .wait_count(
            "[data-test='routing-line'] run-band.livemix-effect.livemix-bypassed",
            3,
        )
        .await?;

    driver
        .wait_until("the effect to come back out of its chain", async || {
            Ok(!driver.find_one_by(&carried).await?.pressed().await?)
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
    const BAND: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from'] \
                        [data-test='routing-line-menu']";
    const ONLY: &str = "[data-test='routing-only-effect']";
    const CLEAR: &str = "[data-test='clear-filter']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    add_plugin(driver, 0, "builtin:compressor").await?;
    add_plugin(driver, 1, "builtin:reverb").await?;

    driver.open_window("toolbar-routing").await?;

    driver.wait_count(DIRECT_CELL, 2).await?;
    driver.wait_count(SEND_CELL, 2).await?;
    driver.wait_count(SHOW_FX, 2).await?;

    driver.press_nth(SHOW_FX_FROM, 0).await?;
    driver.press_nth(SHOW_FX_FROM, 1).await?;
    driver.wait_count(EFFECT, 4).await?;

    const NAME: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from'] \
                        run-band.livemix-effect > .livemix-name";

    let first = driver.find_first(By::Css(NAME)).await?.text().await?;

    driver.context_press_nth(BAND, 0).await?;
    driver.press_nth(ONLY, 0).await?;

    driver.wait_count(EFFECT, 1).await?;
    driver.wait_count(SEND_CELL, 0).await?;
    driver.wait_count(DELIVER_CELL, 0).await?;
    driver.wait_texts(NAME, [first.as_str()]).await?;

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
    const BAND: &str = "[data-test='routing-line'][data-kind='effect'][data-axis='from'] \
                        [data-test='routing-line-menu']";
    const SETTINGS: &str = "[data-test='routing-line-config']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 0).await?;
    add_plugin(driver, 0, "builtin:compressor").await?;

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX_FROM, 0).await?;
    driver.wait_count(EFFECT, 1).await?;

    driver.context_press_nth(BAND, 0).await?;
    driver.wait_count("menu", 1).await?;

    driver.press_nth(SETTINGS, 0).await?;
    driver.wait_count("[data-test='plugin-editor']", 1).await?;

    Ok(())
}

/// **An effect's band on the matrix is reached by keyboard too.** Focusing it
/// and pressing Enter opens the same plugin's editor a click on that band
/// would.
#[tracing::instrument(skip_all)]
pub async fn pressing_enter_on_an_effects_band_opens_it_same_as_a_click(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const NAME_FIELD: &str = "[data-test='plugin-name']";
    const EDITOR: &str = "[data-test='plugin-editor']";

    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 0).await?;
    add_plugin(driver, 0, "builtin:compressor").await?;
    add_plugin(driver, 1, "builtin:reverb").await?;

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX_FROM, 0).await?;
    driver.press_nth(SHOW_FX_FROM, 1).await?;

    driver
        .wait_until("both effects' bands to be drawn", async || {
            let titles = driver.find_all_attrs(SLOT, "title").await?;
            Ok(titles.iter().any(|t| t.contains("Compressor"))
                && titles.iter().any(|t| t.contains("Reverb")))
        })
        .await?;

    let titles = driver.find_all_attrs(SLOT, "title").await?;
    let compressor_at = titles
        .iter()
        .position(|t| t.contains("Compressor"))
        .context("no compressor band drawn")?;
    let reverb_at = titles
        .iter()
        .position(|t| t.contains("Reverb"))
        .context("no reverb band drawn")?;

    let bands = driver.find_all(By::Css(SLOT)).await?;

    for band in &bands {
        ensure!(
            band.attr("tabindex").await? == "0",
            "an effect's band must be focusable"
        );
        ensure!(
            band.attr("role").await? == "button",
            "an effect's band must say what it is"
        );
    }

    async fn opened_placeholder(driver: &TestDriver) -> Result<String> {
        Ok(driver
            .find_all_attrs(NAME_FIELD, "placeholder")
            .await?
            .into_iter()
            .next()
            .unwrap_or_default())
    }

    bands[compressor_at].click().await?;
    driver.wait_count(EDITOR, 1).await?;
    driver
        .wait_until("the click to open the compressor's editor", async || {
            Ok(opened_placeholder(driver).await? == "Compressor")
        })
        .await?;

    let bands = driver.find_all(By::Css(SLOT)).await?;
    bands[reverb_at].focus().await?;
    driver.press_key(Key::Enter).await?;

    driver.wait_count(EDITOR, 1).await?;
    driver
        .wait_until(
            "Enter to open the reverb's editor, the same one a click on its band opens",
            async || Ok(opened_placeholder(driver).await? == "Reverb"),
        )
        .await?;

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

/// **A bus takes either signal; two wires still do not join.** The two halves of
/// the rule pull opposite ways and both are asserted here. A bus is livemix's
/// own summing point rather than a wire with a negotiated format, so the MIDI
/// row crosses every bus on the desk although every one of them was made as
/// audio. A direct out has no bus in between — two ports, each carrying the one
/// thing its format was negotiated for — so the same row against the audio
/// output port is still drawn and greyed, and says the signal is why.
#[tracing::instrument(skip_all)]
pub async fn a_midi_source_crosses_a_bus_but_not_an_audio_port(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_ports(driver, 0, 1).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    let buses = driver.find_all(By::Css(BUS_STRIPS)).await?.len();
    ensure!(
        buses > 0,
        "the desk drew no buses, so the MIDI row has nothing to cross and this \
         test cannot tell an offered route from a refused one"
    );

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(SEND_CELL, buses).await?;

    driver.wait_count(VOID_SIGNAL, 1).await?;
    driver.wait_count(DIRECT_CELL, 0).await?;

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
///
/// The audio output port is what leaves a square for the signal rule to void
/// now that a bus takes either signal: the MIDI channel crosses `main` like
/// anything else, and it is the direct out into the audio port that is refused.
#[tracing::instrument(skip_all)]
pub async fn a_control_port_is_on_the_matrix_and_carries_no_routes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.find_one_by(ADD_OUTPUT).await?.click().await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;
    driver.wait_count(DELIVER_CELL, 1).await?;

    let signal_voids = driver.find_all(By::Css(VOID_SIGNAL)).await?.len();
    let control_voids = driver.find_all(By::Css(VOID_CONTROL)).await?.len();

    ensure!(
        signal_voids > 0,
        "the plain MIDI channel should still be voided for its signal"
    );

    ensure!(
        control_voids >= signal_voids,
        "the control port crossed the matrix in {control_voids} voided squares \
         and the MIDI channel beside it in {signal_voids}, so the control row \
         has fewer cells than the row it should out-void"
    );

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

    for n in 1..=2 {
        driver.find_one_by(ADD_INPUT).await?.context_click().await?;
        driver.wait_count(ADD_MIDI, 1).await?;
        driver.find_one_by(ADD_MIDI).await?.click().await?;
        driver.wait_count(PORT_STRIPS, n).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;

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
#[tracing::instrument(skip_all)]
pub async fn a_narrowed_matrix_offers_the_way_back_in_its_filter_run(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_ports(driver, 2, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;
    driver.wait_count(SOURCE_PORT, 2).await?;

    driver.wait_count(CLEAR_IN_RUN, 0).await?;

    driver.press_nth(SOURCE_PORT_NAME, 0).await?;

    driver.wait_count(SOURCE_PORT, 1).await?;
    driver.wait_count(CLEAR_IN_RUN, 1).await?;

    driver.press_nth(CLEAR_IN_RUN, 0).await?;

    driver.wait_count(SOURCE_PORT, 2).await?;
    driver.wait_count(CLEAR_IN_RUN, 0).await?;

    Ok(())
}

/// Every line of the matrix, on either axis.
const LINE: &str = "[data-test='routing-line']";
/// The name one line of the matrix is called by, which is what the right button
/// opens that line's menu on.
const LINE_MENU: &str = "[data-test='routing-line'] [data-test='routing-line-menu']";
const LINE_REMOVE_CONFIRM: &str = "[data-test='routing-line-remove-confirm']";
/// The press on that menu that takes the line's end off the desk.
const LINE_REMOVE: &str = "[data-test='routing-line-remove']";
/// The name on a source *port*'s line, which is the one whose removal takes
/// exactly one line with it. A bus stands on both axes, so removing one takes
/// two -- correct, and not what this is counting.
const PORT_LINE_MENU: &str = "[data-test='routing-line'][data-axis='from'][data-kind='port'] \
     [data-test='routing-line-menu']";
/// The name a run is headed by, which opens the same menu the run's first line
/// does.
const HEAD_MENU: &str = "[data-test='routing-head'] [data-test='routing-line-menu']";

/// **Every line of the matrix answers the right button on its own name**, which
/// is the user's rule for the menu: *"if you add a context menu on one, add it
/// to all of them"*. There is no ellipsis standing for it any more, so what is
/// counted is the names rather than a run of presses.
#[tracing::instrument(skip_all)]
pub async fn every_line_of_the_matrix_answers_the_right_button(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_ports(driver, 2, 2).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    let lines = driver.find_all(By::Css(LINE)).await?.len();
    ensure!(lines > 0, "the matrix drew no lines at all");

    let menus = driver.find_all(By::Css(LINE_MENU)).await?.len();
    let heads = driver.find_all(By::Css(HEAD_MENU)).await?.len();

    ensure!(
        menus == lines,
        "{lines} lines drew {menus} names the menu opens on"
    );

    ensure!(heads > 0, "no run's head answered the right button");

    driver.context_press_nth(HEAD_MENU, 0).await?;
    driver.wait_count(LINE_REMOVE, 1).await?;
    driver.snapshot("routing-line-menu").await?;
    driver.close_menu().await?;
    driver.wait_count(LINE_REMOVE, 0).await?;

    driver.context_press_nth(PORT_LINE_MENU, 0).await?;
    driver.wait_count(LINE_REMOVE, 1).await?;
    driver.find_one_by(LINE_REMOVE).await?.click().await?;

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
/// The controllers window, put away so the mixer behind it is drawn again.
const CONTROLLERS_WINDOW: &str = "[data-window='controllers']";
const CONTROLLER_REMOVE_CONFIRM: &str = "[data-test='controller-remove-confirm']";
/// The cog on a row, which opens the window that says what a controller *is*,
/// and the feedback switch in that window, which is the only place it stands.
const CONTROLLER_CONFIG: &str = "[data-test='controller-config']";
const CONFIG_FEEDBACK: &str = "[data-test='config-feedback']";

/// **The two ports that window draws, told apart by the *element***, since a
/// side reads two ways and they wear the same `data-test`: a `Channel` where a
/// device is joined to it, and the `+` ghost where the port is there and
/// nothing is joined yet.
const CONFIG_CONTROL_PORT: &str = "channel[data-test='config-controller-control']";
const CONFIG_FEEDBACK_PORT: &str = "channel[data-test='config-controller-feedback']";

/// The feedback side however it is drawn, so its absence can be asserted: there
/// is no row at all unless the controller is told back.
const CONFIG_FEEDBACK_ROW: &str = "[data-test='config-controller-feedback']";
/// The ghost each side offers where its port is joined to nothing, which is the
/// press that goes and picks the device.
const CONFIG_ADD_CONTROL: &str = "[data-test='config-controller-add-control']";
const CONFIG_ADD_FEEDBACK: &str = "[data-test='config-controller-add-feedback']";

/// Switch the controller at `nth` on the page between telling its hardware
/// back and not, from its settings.
async fn switch_feedback(driver: &TestDriver, nth: usize) -> Result<()> {
    driver.press_nth(CONTROLLER_CONFIG, nth).await?;
    driver.wait_count(CONFIG_FEEDBACK, 1).await?;
    driver.press_nth(CONFIG_FEEDBACK, 0).await?;
    Ok(())
}

/// Go and pick the device for one side of the controller at `nth`, through the
/// `ghost` its settings offer for a side joined to nothing.
async fn wire_side(driver: &TestDriver, nth: usize, ghost: &str) -> Result<()> {
    driver.press_nth(CONTROLLER_CONFIG, nth).await?;
    driver.wait_count(ghost, 1).await?;
    driver.press_nth(ghost, 0).await?;
    Ok(())
}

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

    let mine = before;

    driver.wait_count(CONTROLLER_NAME, before + 1).await?;

    // The row names a controller without offering to rename it, so the name is
    // given where everything else about a controller is set.
    driver.press_nth(CONTROLLER_CONFIG, mine).await?;
    driver.wait_count(CONFIG_NAME, 1).await?;

    let name = driver.find_one_by(By::Css(CONFIG_NAME)).await?;
    name.clear().await?;
    name.send_keys("Minilab\u{e007}").await?;

    switch_feedback(driver, mine).await?;

    driver.close_window(CONTROLLERS_WINDOW).await?;
    driver.wait_page("page-mix").await?;

    driver
        .wait_until(
            "the mixer to settle with no strip for the controller",
            async || Ok(driver.find_all(By::Css(PORT_STRIPS)).await?.len() == before_strips),
        )
        .await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    named(driver, FROM_HEAD, 1, "made").await?;

    driver.open_window("toolbar-controllers").await?;
    switch_feedback(driver, mine).await?;

    driver.close_window(CONTROLLERS_WINDOW).await?;

    driver.open_window("toolbar-routing").await?;
    named(driver, FROM_HEAD, 1, "kept the ear it hears on").await?;

    driver.open_window("toolbar-controllers").await?;
    driver.press_nth(CONTROLLER_REMOVE, mine).await?;

    driver
        .find_one_by(CONTROLLER_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    driver.wait_count(CONTROLLER, before).await?;

    driver.close_window(CONTROLLERS_WINDOW).await?;

    driver.open_window("toolbar-routing").await?;
    named(driver, FROM_HEAD, 0, "was removed").await?;

    Ok(())
}

/// **A new controller is named like any other new thing**: the lowest free
/// number, read in its row, its settings and the ports Routing draws for it.
#[tracing::instrument(skip_all)]
pub async fn a_new_controller_reads_a_numbered_name(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const CONFIG_TITLE: &str = "[data-window='config'] .livemix-window-title-text";

    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-controllers").await?;
    driver.wait_count(CONTROLLER, 0).await?;

    driver.press_nth(CONTROLLER_ADD, 0).await?;
    driver.wait_count(CONTROLLER, 1).await?;
    driver.press_nth(CONTROLLER_ADD, 0).await?;
    driver.wait_count(CONTROLLER, 2).await?;

    driver
        .wait_texts(CONTROLLER_NAME, ["Controller 1", "Controller 2"])
        .await?;

    driver.press_nth(CONTROLLER_CONFIG, 1).await?;
    driver.wait_count(CONFIG_NAME, 1).await?;

    driver
        .wait_until("the settings to name the second controller", async || {
            let field = driver.find_one_by(By::Css(CONFIG_NAME)).await?;
            let title = driver.find_one_by(By::Css(CONFIG_TITLE)).await?;
            Ok(field.prop("value").await? == "Controller 2"
                && title.text().await?.contains("Controller 2"))
        })
        .await?;

    driver.close_window(CONTROLLERS_WINDOW).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    driver
        .wait_until("Routing to name both controllers' ports", async || {
            let names = driver.find_all_texts(By::Css(FROM_HEAD)).await?;
            Ok(["Controller 1", "Controller 2"]
                .iter()
                .all(|want| names.iter().any(|name| name.contains(want))))
        })
        .await?;

    Ok(())
}

/// **Switching a controller's motors on and off makes and unmakes its output
/// port**, which is what the switch *is*: there is no flag anywhere else that
/// could disagree about whether a controller has them. With the switch off
/// there is no feedback row at all, rather than a row saying there is no port.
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

    driver.press_nth(CONTROLLER_CONFIG, before).await?;

    driver.wait_count(CONFIG_FEEDBACK, 1).await?;

    driver.wait_count(CONFIG_ADD_CONTROL, 1).await?;
    driver.wait_count(CONFIG_CONTROL_PORT, 0).await?;
    driver.wait_count(CONFIG_ADD_FEEDBACK, 0).await?;
    driver.wait_count(CONFIG_FEEDBACK_ROW, 0).await?;

    driver.press_nth(CONFIG_FEEDBACK, 0).await?;
    driver.wait_count(CONFIG_ADD_FEEDBACK, 1).await?;
    driver.wait_count(CONFIG_FEEDBACK_PORT, 0).await?;

    driver.press_nth(CONFIG_FEEDBACK, 0).await?;
    driver.wait_count(CONFIG_ADD_FEEDBACK, 0).await?;
    driver.wait_count(CONFIG_FEEDBACK_ROW, 0).await?;
    driver.wait_count(CONFIG_ADD_CONTROL, 1).await?;

    Ok(())
}

/// How many runs of one axis are named after the controller, waited for rather
/// than read: every one of these follows a press that has to reach the desk and
/// come back.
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
#[tracing::instrument(skip_all)]
pub async fn a_column_switch_says_when_the_rows_can_no_longer_reach_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 1, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(DIRECT_CELL, 1).await?;

    ensure!(
        !driver.find_one_by(TO_BUSES).await?.disabled().await?,
        "a column switch was dead before the rows were narrowed"
    );

    ensure!(
        !driver.find_one_by(TO_OUTPUTS).await?.disabled().await?,
        "a column switch was dead before the rows were narrowed"
    );

    driver.press_nth(FROM_INPUTS, 0).await?;
    driver.press_nth(FROM_OUTPUTS, 0).await?;
    driver.press_nth(FROM_BUSES, 0).await?;
    driver.press_nth(FROM_CONTROL, 0).await?;

    ensure!(
        !driver.find_one_by(TO_INPUTS).await?.disabled().await?,
        "the one column a device can reach was refused"
    );

    for empty in [TO_BUSES, TO_OUTPUTS] {
        driver
            .wait_count(format!("{empty}[data-unreachable='true']").as_str(), 1)
            .await?;

        ensure!(
            !driver.find_one_by(empty).await?.disabled().await?,
            "a column the rows cannot reach was left unpressable: {empty}"
        );
    }

    driver.press_nth(FROM_BUSES, 0).await?;

    ensure!(
        !driver.find_one_by(TO_OUTPUTS).await?.disabled().await?,
        "a column stayed dead after the rows could reach it again"
    );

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

    driver.wait_count(FROM_BUS, 1).await?;
    driver.wait_count(TO_BUS, 1).await?;

    driver.press_nth(FROM_BUS_HEAD, 0).await?;

    driver.wait_count(FROM_BUS, 1).await?;
    driver.wait_count(FROM_LINE, 1).await?;
    driver.wait_count(TO_LINE, columns).await?;

    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;

    driver.press_nth(FROM_CLEAR, 0).await?;
    driver.wait_count(FROM_LINE, rows).await?;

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
#[tracing::instrument(skip_all)]
pub async fn each_axis_keeps_its_own_narrowing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_ports(driver, 2, 1).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.press_nth(SOURCE_PORT_NAME, 0).await?;
    driver.wait_count(SOURCE_PORT, 1).await?;

    driver.press_nth(TO_BUS_HEAD, 0).await?;

    driver.wait_count(SOURCE_PORT, 1).await?;
    driver.wait_count(FROM_LINE, 1).await?;
    driver.wait_count(TO_LINE, 1).await?;
    driver.wait_count(TO_BUS, 1).await?;

    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 1).await?;

    driver.press_nth(TO_CLEAR, 0).await?;

    driver.wait_count(TO_CHIP, 0).await?;
    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(FROM_LINE, 1).await?;

    Ok(())
}

/// **A narrowing is part of the window, so it is stored and comes back.**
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

    driver.press_nth(FROM_BUS_HEAD, 0).await?;
    driver.wait_count(FROM_LINE, 1).await?;
    driver.wait_count(FROM_CHIP, 1).await?;

    driver.reload().await?;
    driver.wait_count(MATRIX, 1).await?;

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

    driver
        .wait_until("the machine to stand on both axes", async || {
            let from = driver.find_all(By::Css(FROM_DEVICE_LINE)).await?.len();
            let to = driver.find_all(By::Css(TO_DEVICE_LINE)).await?.len();
            Ok(from > 0 && to > 0)
        })
        .await?;

    let columns = driver.find_all_texts(TO_LINE).await?.len();

    driver.press_nth(FROM_DEVICE_HEAD, 0).await?;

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

/// **The control and feedback presses pin the controller's port and leave the
/// devices standing to pick from.**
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

    switch_feedback(driver, mine).await?;
    driver.wait_count(CONFIG_ADD_FEEDBACK, 1).await?;

    wire_side(driver, mine, CONFIG_ADD_CONTROL).await?;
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

    switch(driver, FROM_MIDI, true).await?;
    switch(driver, FROM_AUDIO, false).await?;
    switch(driver, FROM_BUSES, false).await?;
    switch(driver, TO_CONTROL, true).await?;
    switch(driver, TO_MIDI, false).await?;
    switch(driver, TO_AUDIO, false).await?;

    driver.press_nth(TO_CLEAR, 0).await?;
    driver.open_window("toolbar-controllers").await?;
    wire_side(driver, mine, CONFIG_ADD_FEEDBACK).await?;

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

    switch(driver, FROM_CONTROL, true).await?;
    switch(driver, FROM_MIDI, false).await?;
    switch(driver, FROM_AUDIO, false).await?;
    switch(driver, FROM_BUSES, false).await?;
    switch(driver, TO_MIDI, true).await?;
    switch(driver, TO_AUDIO, false).await?;
    switch(driver, TO_BUSES, false).await?;

    Ok(())
}

/// A crossing where a machine's MIDI device meets one of this desk's ports.
const LINK_CELL: &str = "[data-test='routing-link-cell'] .livemix-link-toggle";
const LINK_ON: &str = "[data-test='routing-link-cell'] .livemix-link-toggle.livemix-on";

/// **A controller's port row names what is joined to it**, and reads as empty
/// until something is. Making the port is not enough, which is why the wiring
/// press in the middle is the whole test.
#[tracing::instrument(skip_all)]
pub async fn a_controllers_port_row_names_what_is_joined_to_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-controllers").await?;

    let before = driver.find_all(By::Css(CONTROLLER)).await?.len();
    driver.press_nth(CONTROLLER_ADD, 0).await?;
    driver.wait_count(CONTROLLER, before + 1).await?;

    let mine = before;

    driver.press_nth(CONTROLLER_CONFIG, mine).await?;
    driver.wait_count(CONFIG_CONTROL_PORT, 0).await?;

    driver.open_window("toolbar-controllers").await?;
    wire_side(driver, mine, CONFIG_ADD_CONTROL).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver
        .wait_until("a crossing to wire the control port to", async || {
            Ok(!driver.find_all(By::Css(LINK_CELL)).await?.is_empty())
        })
        .await?;

    driver.press_nth(LINK_CELL, 0).await?;
    driver.wait_count(LINK_ON, 1).await?;

    driver.open_window("toolbar-controllers").await?;
    driver.press_nth(CONTROLLER_CONFIG, mine).await?;
    driver.wait_count(CONFIG_CONTROL_PORT, 1).await?;

    driver.open_window("toolbar-controllers").await?;
    switch_feedback(driver, mine).await?;
    driver.wait_count(CONFIG_ADD_FEEDBACK, 1).await?;
    driver.wait_count(CONFIG_FEEDBACK_PORT, 0).await?;

    driver.open_window("toolbar-controllers").await?;
    wire_side(driver, mine, CONFIG_ADD_FEEDBACK).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver
        .wait_until("a crossing to wire the mouth to", async || {
            Ok(!driver.find_all(By::Css(LINK_CELL)).await?.is_empty())
        })
        .await?;

    driver.press_nth(LINK_CELL, 0).await?;
    driver.wait_count(LINK_ON, 1).await?;

    driver.open_window("toolbar-controllers").await?;
    driver.press_nth(CONTROLLER_CONFIG, mine).await?;
    driver.wait_count(CONFIG_FEEDBACK_PORT, 1).await?;

    Ok(())
}

/// The controller row's two device-problem badges: the daemon refusing the
/// link outright, and the device it names simply not being in the graph.
const WIRE_CONTROL_FAILED: &str = "[data-test='controller-wire-in-failed']";
const WIRE_CONTROL_ABSENT: &str = "[data-test='controller-wire-in-absent']";

/// **An unplugged device is marked, not merely silent.** Unplugging does not
/// refuse a link -- the device's port simply leaves the graph -- so this is
/// the one case `device_link_failed` cannot catch, and the only way this
/// suite can put a device in that state at all: there is no live hook to
/// remove one graph port from a running session, but dropping the whole
/// `graph` fixture on a restart the desk's own config survives is the same
/// shape of loss from the rule's point of view.
#[tracing::instrument(skip_all)]
pub async fn an_unplugged_controllers_device_is_marked_not_connected(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-controllers").await?;

    let before = driver.find_all(By::Css(CONTROLLER)).await?.len();
    driver.press_nth(CONTROLLER_ADD, 0).await?;
    driver.wait_count(CONTROLLER, before + 1).await?;

    let mine = before;

    wire_side(driver, mine, CONFIG_ADD_CONTROL).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver
        .wait_until("a crossing to wire the control port to", async || {
            Ok(!driver.find_all(By::Css(LINK_CELL)).await?.is_empty())
        })
        .await?;

    driver.press_nth(LINK_CELL, 0).await?;
    driver.wait_count(LINK_ON, 1).await?;

    driver.open_window("toolbar-controllers").await?;
    driver.wait_count(WIRE_CONTROL_FAILED, 0).await?;
    driver.wait_count(WIRE_CONTROL_ABSENT, 0).await?;

    // Everything the `graph` fixture published leaves with the session that
    // seeded it; the controller and the rule it wired are the desk's own and
    // come back from the database exactly as they were.
    session.stop_server().await?;
    session.start_server().await?;
    driver.reload().await?;

    driver.open_window("toolbar-controllers").await?;

    driver.wait_count(WIRE_CONTROL_ABSENT, 1).await?;
    driver.wait_count(WIRE_CONTROL_FAILED, 0).await?;

    driver.snapshot("controller-device-absent").await?;

    Ok(())
}

/// The two rows in a strip's menu that open the matrix. One question per axis:
/// what feeds this end, and what it feeds.
const ROUTES_IN: &str = "routes-in";
const ROUTES_OUT: &str = "routes-out";
const PORT_MENU_BUTTON: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const BUS_MENU_BUTTON: &str = "strip[data-target-type='bus'] [data-test='strip-menu']";

/// The window put away between two presses, so the second press is made on a
/// mixer nothing is standing over.
const ROUTING_WINDOW: &str = "[data-window^='routing']";

/// One of this desk's ports on the axis it is drawn on, which is what tells a
/// side showing the desk from a side showing the machine.
const FROM_PORT_LINE: &str = "[data-test='routing-line'][data-axis='from'][data-kind='port']";
const TO_PORT_LINE: &str = "[data-test='routing-line'][data-axis='to'][data-kind='port']";

/// The MIDI switch on the columns. Its three fellows were already here; this
/// side had never been asked about, the machine having only ever been down the
/// side.
const TO_MIDI: &str = "[data-test='routing-to-midi']";

/// Whether one switch on the bar is on, read off `aria-pressed`.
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

    driver.wait_count(TO_CHIP, 1).await?;
    driver.wait_count(FROM_CHIP, 0).await?;
    driver.wait_count(TO_LINE, 1).await?;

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

    switch(driver, TO_INPUTS, true).await?;
    switch(driver, TO_BUSES, false).await?;
    switch(driver, TO_MIDI, false).await?;
    switch(driver, TO_AUDIO, false).await?;

    driver.snapshot("routing-input-fed-by").await?;

    driver.close_window(ROUTING_WINDOW).await?;
    driver.wait_count(MATRIX, 0).await?;

    driver.strip_menu(PORT_MENU_BUTTON, 0, ROUTES_OUT).await?;
    driver.wait_count(MATRIX, 1).await?;

    driver.wait_count(FROM_CHIP, 1).await?;
    driver.wait_count(TO_CHIP, 0).await?;
    driver.wait_count(FROM_LINE, 1).await?;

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

    driver.close_window(ROUTING_WINDOW).await?;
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

    driver.wait_count(FROM_DEVICE_LINE, 0).await?;
    driver.wait_count(FROM_BUS, 0).await?;
    driver.wait_count(FROM_PORT_LINE, 1).await?;

    switch(driver, FROM_INPUTS, true).await?;
    switch(driver, FROM_BUSES, false).await?;
    switch(driver, FROM_MIDI, false).await?;
    switch(driver, FROM_AUDIO, false).await?;
    switch(driver, TO_BUSES, true).await?;

    driver.close_window(ROUTING_WINDOW).await?;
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
#[tracing::instrument(skip_all)]
pub async fn a_wiring_press_asks_the_machine_for_what_this_end_carries(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_ports(driver, 1, 0).await?;
    add_midi_ports(driver, 1, 0).await?;

    driver.strip_menu(PORT_MENU_BUTTON, 0, ROUTES_IN).await?;
    driver.wait_count(MATRIX, 1).await?;

    switch(driver, FROM_AUDIO, true).await?;
    switch(driver, FROM_MIDI, false).await?;
    driver.wait_count(FROM_LINE, 0).await?;

    driver.close_window(ROUTING_WINDOW).await?;
    driver.wait_count(MATRIX, 0).await?;

    driver.strip_menu(PORT_MENU_BUTTON, 1, ROUTES_IN).await?;
    driver.wait_count(MATRIX, 1).await?;

    switch(driver, FROM_MIDI, true).await?;
    switch(driver, FROM_AUDIO, false).await?;

    driver
        .wait_until("the MIDI machine to be there to pick from", async || {
            Ok(!driver.find_all(By::Css(FROM_DEVICE_LINE)).await?.is_empty())
        })
        .await?;

    Ok(())
}

/// The same two presses in the edit window itself, on its related toolbar,
/// which is the other place a port or a bus is asked where it is wired.
const CONFIG_ROUTES_IN: &str = "[data-test='config-routes-in']";
const CONFIG_ROUTES_OUT: &str = "[data-test='config-routes-out']";

/// **The edit window asks the same two questions the strip's menu does.**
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
    driver.snapshot("config-links-in-out").await?;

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

/// **A controller's settings say it was removed, under a title that says what
/// went.** The window stays where it was put rather than turning into the
/// placeholder for a window that was never aimed at anything.
#[tracing::instrument(skip_all)]
pub async fn a_removed_controllers_settings_say_so(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const CONFIG_GONE: &str = "[data-window='config'] [data-test='config-gone']";
    const CONFIG_TITLE: &str = "[data-window='config'] .livemix-window-title-text";

    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-controllers").await?;

    let before = driver.find_all(By::Css(CONTROLLER)).await?.len();
    driver.press_nth(CONTROLLER_ADD, 0).await?;
    driver.wait_count(CONTROLLER, before + 1).await?;

    driver.press_nth(CONTROLLER_CONFIG, before).await?;
    driver.wait_count(CONFIG_FEEDBACK, 1).await?;
    driver.wait_count(CONFIG_GONE, 0).await?;

    driver.press_nth(CONTROLLER_REMOVE, before).await?;
    driver.press_nth(CONTROLLER_REMOVE_CONFIRM, 0).await?;
    driver.wait_count(CONTROLLER, before).await?;

    driver.wait_count(CONFIG_GONE, 1).await?;
    driver.wait_count(CONFIG_FEEDBACK, 0).await?;
    driver
        .wait_texts(CONFIG_GONE, ["This controller has been removed."])
        .await?;
    driver
        .wait_texts(CONFIG_TITLE, ["Removed controller"])
        .await?;

    Ok(())
}

/// Wait until the window keyed `prefix` is titled `want`, standing alone under
/// its own titlebar or sharing a box as one of its tabs.
pub(crate) async fn wait_window_title(driver: &TestDriver, prefix: &str, want: &str) -> Result<()> {
    let lone = format!("[data-window^='{prefix}'] .livemix-window-title-text");
    let tab = format!(".livemix-window-tabs .livemix-tab[data-tab^='{prefix}']");

    driver
        .wait_until(
            format_args!("the {prefix} window to be titled {want:?}"),
            async || {
                let mut titles = driver.find_all_texts(By::Css(&lone)).await?;
                titles.extend(driver.find_all_attrs(&tab, "title").await?);
                Ok(!titles.is_empty() && titles.iter().all(|title| title.trim() == want))
            },
        )
        .await
}

/// A strip's own removal, from its menu, and the tab the desk stands on.
const STRIP_REMOVE: &str = "[data-test='strip-remove']";
const STRIP_REMOVE_CONFIRM: &str = "[data-test='strip-remove-confirm']";
const DESK_TAB: &str = "mix:";

/// Open Routing on what feeds the first strip `menu` stands on, then take that
/// strip off the desk from the same menu.
async fn remove_under_routing(driver: &TestDriver, menu: &str) -> Result<()> {
    driver.strip_menu(menu, 0, ROUTES_IN).await?;
    driver.wait_count(MATRIX, 1).await?;

    if driver.count(".livemix-window-tabs .livemix-tab").await? > 0 {
        let desk = driver.tab_key(DESK_TAB).await?;
        driver.raise_tab_key(&desk).await?;
    }

    let before = driver.count(menu).await?;

    driver.context_press_nth(menu, 0).await?;
    driver.find_one_by(STRIP_REMOVE).await?.click().await?;
    driver
        .find_one_by(STRIP_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(menu, before - 1).await?;

    Ok(())
}

/// **Routing narrowed to a port that is then removed says so in its title**,
/// rather than naming the port a question mark.
#[tracing::instrument(skip_all)]
pub async fn routing_narrowed_to_a_removed_port_is_titled_so(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    remove_under_routing(driver, PORT_MENU_BUTTON).await?;

    wait_window_title(driver, "routing:", "Removed port").await?;

    Ok(())
}

/// **Routing narrowed to a bus that is then removed says so in its title.**
#[tracing::instrument(skip_all)]
pub async fn routing_narrowed_to_a_removed_bus_is_titled_so(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count(BUS_STRIPS, 1).await?;

    remove_under_routing(driver, BUS_MENU_BUTTON).await?;

    wait_window_title(driver, "routing:", "Removed bus").await?;

    Ok(())
}

/// The switch in a controller's settings that offers it to peers.
const CONFIG_ADVERTISE: &str = "[data-test='config-advertise']";

/// Every press a controller's row may carry: narrowing to it, its mappings, its
/// settings and its removal. What it *is* is set in those settings.
const ROW_PRESSES: [&str; 4] = [
    "controller-config",
    "controller-mappings",
    "controller-name",
    "controller-remove",
];

/// **A controller's row names it and leads elsewhere**: no colour, protocol,
/// device, feedback or sharing press stands on it, and its dot wears the colour
/// the desk seeds for it while none is stored, which is how the `controllers`
/// fixture holds its two (one made here is stored with its seed). Feedback and
/// sharing are switches in its settings, each saying whether it is on.
#[tracing::instrument(skip_all)]
pub async fn a_controllers_row_names_it_and_its_settings_set_it_up(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const DOT: &str = "[data-test='controller'] .livemix-controller-dot";

    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-controllers").await?;
    driver.wait_count(CONTROLLER, 2).await?;

    let row = driver.find_first(By::Css(CONTROLLER)).await?;

    let mut presses = Vec::new();

    for press in row
        .find_all(By::Css(
            "button, toggle, select, input, textarea, [role='button'], [role='switch']",
        ))
        .await?
    {
        presses.push(press.attr("data-test").await?);
    }

    presses.sort();

    ensure!(
        presses == ROW_PRESSES,
        "the row carries the presses {presses:?}, where only {ROW_PRESSES:?} belong on it"
    );

    let protocol = row.find_one_by("[data-test='controller-protocol']").await?;

    let tag = protocol.prop("tagName").await?;

    ensure!(
        tag.eq_ignore_ascii_case("span"),
        "the row's protocol is a {tag} rather than a reading"
    );

    let id: api::ControllerId = row
        .attr("data-controller")
        .await?
        .parse()
        .map_err(|_| anyhow!("the row names no controller"))?;

    let seeded = api::Style::seeded(id.get()).color.to_string();
    let want = hex_rgb(&seeded)?;

    let dot = driver.find_first(By::Css(DOT)).await?;
    let painted = driver.painted(&dot, "background-color").await?;

    ensure!(
        painted.iter().zip(want).all(|(a, b)| (a - b).abs() <= 1.0),
        "the dot is painted {painted:?}, not the seeded {seeded} ({want:?})"
    );

    driver.press_nth(CONTROLLER_CONFIG, 0).await?;

    for switch in [CONFIG_FEEDBACK, CONFIG_ADVERTISE] {
        driver
            .wait_count(
                format!("{switch}.livemix-form-switch[aria-pressed='false']").as_str(),
                1,
            )
            .await?;
        driver.wait_texts(switch, ["Off"]).await?;

        driver.press_nth(switch, 0).await?;

        driver
            .wait_count(
                format!("{switch}.livemix-form-switch[aria-pressed='true']").as_str(),
                1,
            )
            .await?;
        driver.wait_texts(switch, ["On"]).await?;
    }

    Ok(())
}

/// A `#rrggbb` colour as the three channels a painted one is read back as.
fn hex_rgb(hex: &str) -> Result<[f64; 3]> {
    let digits = hex.strip_prefix('#').context("a colour starting with #")?;
    let mut rgb = [0.0; 3];

    for (at, channel) in rgb.iter_mut().enumerate() {
        let pair = digits.get(at * 2..at * 2 + 2).context("two hex digits")?;
        *channel = f64::from(u8::from_str_radix(pair, 16)?);
    }

    Ok(rgb)
}

/// **An empty window reads as a page message and an empty list as a note**,
/// both in one size and colour: the Edit window whose controller went, the
/// Controllers list with nothing in it, and Traffic's sources on a desk with
/// no control port.
#[tracing::instrument(skip_all)]
pub async fn empty_messages_read_as_a_page_or_as_a_note(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PAGE: &str = "[data-window='config'] [data-test='config-gone']";
    const NONE: &str = "[data-test='controllers-none']";
    const SOURCES: &str = "[data-test='midi-devices-none']";

    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-controllers").await?;

    let mut read = vec![read_empty(driver, "list", NONE).await?];

    driver.press_nth(CONTROLLER_ADD, 0).await?;
    driver.wait_count(CONTROLLER, 1).await?;
    driver.press_nth(CONTROLLER_CONFIG, 0).await?;
    driver.wait_count(CONFIG_FEEDBACK, 1).await?;

    driver.press_nth(CONTROLLER_REMOVE, 0).await?;
    driver.press_nth(CONTROLLER_REMOVE_CONFIRM, 0).await?;
    driver.wait_count(CONTROLLER, 0).await?;

    read.push(read_empty(driver, "page", PAGE).await?);

    driver.open_window("toolbar-midi-monitor").await?;
    read.push(read_empty(driver, "sources", SOURCES).await?);

    let (_, color, size, _) = &read[0];

    ensure!(
        read.iter().all(|(_, c, s, _)| c == color && s == size),
        "the empty messages do not share one size and colour: {read:?}"
    );

    let aligned = |name: &str| {
        read.iter()
            .find(|(n, ..)| *n == name)
            .map(|(.., align)| align.clone())
            .unwrap_or_default()
    };

    ensure!(
        aligned("page") == "center",
        "the Edit window's message is not centred as a page: {read:?}"
    );

    for note in ["list", "sources"] {
        ensure!(
            aligned(note) != "center",
            "the {note} note is centred like a page message: {read:?}"
        );
    }

    Ok(())
}

/// What one empty message is drawn in, once it stands: its colour, its size and
/// how it is aligned, under `name`.
async fn read_empty(
    driver: &TestDriver,
    name: &'static str,
    selector: &str,
) -> Result<(&'static str, String, String, String)> {
    driver.wait_count(selector, 1).await?;
    let element = driver.find_one_by(selector).await?;

    Ok((
        name,
        element.css("color").await?,
        element.css("font-size").await?,
        element.css("text-align").await?,
    ))
}
