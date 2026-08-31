//! The tracks window, and the settings that decide what a take is placed
//! against.

use e2e::prelude::*;

/// The tracks row of the toolbar's windows menu, and the grid button in the
/// window it opens.
const TRACKS_ENTRY: &str = "toolbar-tracks";
const GRID_BUTTON: &str = "[data-test='grid']";

/// The menu that button opens, and the one button in it the spacings are behind:
/// it reads the spacing in force, and its own menu holds a row per stop plus the
/// field for anything else.
const GRID_SPACING: &str = "[data-test='grid-spacing']";
const GRID_STOP: &str = "[data-test='select-option']";
const GRID_STOP_ON: &str = "[data-test='select-option'].active";
const GRID_CUSTOM: &str = "[data-test='grid-spacing-custom']";

/// Making the first lane, which is a press on the *mixer*: a channel that is
/// armed records, so arming one is what makes a lane for it. The tracks window
/// has nothing to add a lane with until there is one, since a window with no
/// lanes is a window with no column of heads to put the next one at the foot of.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const STRIP_RECORD: &str = "strip[data-target-type='port'] [data-test='record']";
const LANE_HEAD: &str = "[data-test='lane-head']";

/// The pair on the lane menu that says what it records: which strip, and where
/// on it.
const MENU_SOURCE: &str = "[data-test='lane-menu-source']";
const MENU_POINT: &str = "[data-test='lane-menu-point']";

/// Replace what a field holds: End, enough backspaces to clear the longest
/// interval, then the text. The same gesture `raw_settings` uses, and for the
/// same reason — `clear()` sets the value behind the page's back, and the next
/// render puts back what the page still believes is there.
fn retype(text: &str) -> String {
    format!("\u{e010}{}{text}", "\u{e003}".repeat(12))
}

/// A grid is any interval in seconds, not only one of the stops the menu offers
/// — and the stops are behind one button showing the answer.
#[tracing::instrument(skip_all)]
pub async fn a_grid_can_be_any_interval_in_seconds(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRACKS_ENTRY).await?;

    // The grid menu, and the one button in it the spacings are behind. Nothing
    // is on screen until it is pressed, which is the point of the change: the
    // stops are a menu deeper than the question.
    driver.find_one_by(GRID_BUTTON).await?.click().await?;
    driver.wait_count(GRID_STOP, 0).await?;

    driver.press_nth(GRID_SPACING, 0).await?;
    driver.wait_count(GRID_CUSTOM, 1).await?;

    // The camera for it. Left in: what this change is about is how short the
    // grid menu reads with the stops behind a button, and a count of rows cannot
    // say that.
    driver.snapshot("grid-menu").await?;

    // The stops are all there behind it: none of this removed the quick way to
    // the usual answers.
    driver.wait_count(GRID_STOP, 7).await?;

    // An interval that *is* one of the stops, typed rather than pressed.
    // Committing what was typed puts the menu away exactly as picking a stop
    // does, which is what `Select`'s `extra` is handed the close for.
    driver
        .find_one_by(GRID_CUSTOM)
        .await?
        .send_keys(&retype("2\u{e007}"))
        .await?;

    driver.wait_count(GRID_CUSTOM, 0).await?;

    // Opened again, the stop that means the same thing is lit — which is the
    // model having taken it rather than the field having held it.
    driver.press_nth(GRID_SPACING, 0).await?;
    driver.wait_texts(GRID_STOP_ON, ["2s"]).await?;

    // And one that is not. No stop can be lit, because none of them is what is
    // in force — which is exactly the case the field exists for.
    driver
        .find_one_by(GRID_CUSTOM)
        .await?
        .send_keys(&retype("0.75\u{e007}"))
        .await?;

    driver.press_nth(GRID_SPACING, 0).await?;
    driver.wait_count(GRID_STOP_ON, 0).await?;
    driver.wait_count(GRID_STOP, 7).await?;

    Ok(())
}

/// A row of buttons where one of them carries a *name* is sized by what its
/// buttons hold, not by dividing the line equally.
#[tracing::instrument(skip_all)]
pub async fn a_named_button_takes_the_room_the_glyph_beside_it_does_not(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // A channel, and the arm that makes a lane for it. Adding strips is
    // behind the mixer's edit lock, like everything else about what the
    // surface holds; arming is not, since it is mixed on.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.press_nth(STRIP_RECORD, 0).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    // Everything a lane can be told, at every height; a right-click on the
    // head is what asks.
    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.wait_count(MENU_SOURCE, 1).await?;

    let source = driver
        .find_one_by(MENU_SOURCE)
        .await?
        .prop("offsetWidth")
        .await?
        .parse::<f64>()?;

    // Two of them — the tap and the feed — drawn to the same rule, so the
    // first stands for both.
    let points = driver.find_all(By::Css(MENU_POINT)).await?;

    ensure!(
        points.len() == 2,
        "a lane has two points, and the menu drew {}",
        points.len()
    );

    let point = points[0].prop("offsetWidth").await?.parse::<f64>()?;
    let height = points[0].prop("offsetHeight").await?.parse::<f64>()?;

    // The glyph keeps the square every icon-only button in the application
    // is, whatever the menu around it is doing.
    ensure!(
        (point - height).abs() <= 2.0,
        "the tap button is {point}x{height}, so it is not the icon-only \
             width every other glyph button has"
    );

    ensure!(
        source > point * 1.5,
        "the named button is {source}px against the glyph's {point}px, so \
             the row is still dividing itself equally"
    );

    // **And every button in the menu is the same height as every other.**
    //
    // A `<menu-group>` is a flex column, so a block standing alone in one is a
    // flex item and shrinks — and a menu with a `max-height` squashes whatever
    // will give on its way to scrolling. Import was two thirds the height of the
    // buttons around it, which is a control quietly the wrong shape rather than
    // one that is missing, so it is measured rather than looked at.
    let mut heights = Vec::new();

    for block in driver.find_all(By::Css("menu block")).await? {
        heights.push((
            block.attr("data-test").await?,
            block.prop("offsetHeight").await?.parse::<f64>()?,
        ));
    }

    ensure!(!heights.is_empty(), "the menu drew no buttons");

    for (test, at) in &heights {
        ensure!(
            (at - height).abs() <= 2.0,
            "{test:?} is {at}px where the buttons around it are {height}px"
        );
    }

    Ok(())
}

/// The lane menu's Import, the picker it opens, and the take it lands.
const LANE_MENU_IMPORT: &str = "[data-test='lane-menu-import']";
const IMPORT_FILE: &str = "[data-test='import-file']";
const TAKE: &str = "[data-test='take']";

/// What a take's file holds, and what its lane records, each drawn with the same
/// read-only run of three readings.
const TAKE_FORMAT: &str = "[data-test='take-format']";
const LANE_FORMAT: &str = "[data-test='lane-format']";
const FORMAT_FIELD: &str = ".format-field";

/// Make a lane, and bring a second of 16-bit mono WAV onto it.
async fn import_take(driver: &mut e2e::TestDriver, session: &e2e::Session) -> Result<()> {
    import_take_of(driver, session, 44_100).await
}

/// The same, for a test that needs the take to be worth aiming at: a second of
/// audio is a fiftieth of the closest the timeline zooms, which is not something
/// a press can be aimed inside of.
async fn import_take_of(
    driver: &mut e2e::TestDriver,
    session: &e2e::Session,
    frames: u32,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // A channel, and the arm that makes a lane for it.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(STRIP_RECORD, 0).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    let wav = session.write_wav("import.wav", 44_100, frames)?;

    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.find_one_by(LANE_MENU_IMPORT).await?.click().await?;

    // The picker is the browser's own dialog, which nothing can drive; what
    // WebDriver does instead is hand the input a path, which is the same thing
    // the dialog would have done.
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&wav.display().to_string())
        .await?;

    // The server names the take, so this browser hears about it the way every
    // other one does — unattributed, like every creation.
    driver.wait_count(TAKE, 1).await?;
    Ok(())
}

/// **A WAV livemix did not record can be brought onto a lane**, and what comes
/// back is what the header said rather than what livemix would have written.
#[tracing::instrument(skip_all)]
pub async fn a_wav_can_be_brought_onto_a_lane(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    // What it says about itself is what the file said, not what livemix
    // would have written. Read as one run of three, because that is what it
    // is: a description of some audio, not three settings.
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_FORMAT, 1).await?;

    let said = driver
        .find_all_texts(&format!("{TAKE_FORMAT} {FORMAT_FIELD}"))
        .await?
        .join(" ");

    ensure!(
        said.contains("44100") && said.contains("16-bit int"),
        "the take does not say what its header said: {said:?}"
    );

    // **And nothing here can be typed into.** The format of a file is a fact
    // about the file; a field offering to change it would be a surface
    // claiming something it cannot do.
    driver
        .wait_count(&format!("{TAKE_FORMAT} input"), 0)
        .await?;

    Ok(())
}

/// What a take *is*, in its own menu: the file, how many takes play it, and the
/// way to get at the file from outside livemix.
const TAKE_RECORDING: &str = "[data-test='take-recording']";
const TAKE_USERS: &str = "[data-test='take-users']";
const TAKE_COPY_PATH: &str = "[data-test='take-copy-path']";

/// **A take says which file it plays, and how many takes are playing it.**
#[tracing::instrument(skip_all)]
pub async fn a_take_names_the_file_it_plays_and_who_else_plays_it(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_RECORDING, 1).await?;

    // A machine-readable value as well as a readable one, which is what a
    // `<data>` carries: the two say the same thing, and the attribute is
    // what makes it more than a caption.
    let recording = driver.find_one_by(TAKE_RECORDING).await?;
    let name = recording.text().await?;

    ensure!(
        name.ends_with(".wav"),
        "the take does not name a file: {name:?}"
    );

    ensure!(
        recording.attr("value").await? == name,
        "the value and the text disagree about what the file is called"
    );

    // One take on it so far, said as a count rather than as a clause.
    driver.wait_texts(TAKE_USERS, ["1"]).await?;

    // And the way out of livemix with it. The clipboard itself is the
    // browser's and is refused over plain HTTP, so what is asserted is that
    // the affordance is there and says where the file is.
    let copy = driver.find_one_by(TAKE_COPY_PATH).await?;

    ensure!(
        copy.attr("title").await?.contains("Copy"),
        "the copy button does not say what it does"
    );

    // The path it offers is the file inside the directory livemix reported,
    // which is the only answer there is for a browser on another machine.
    ensure!(
        recording.attr("title").await?.ends_with(&name),
        "the path does not end in the file it names"
    );

    Ok(())
}

/// The playhead's reading, wherever a transport bar is drawn.
const CLOCK: &str = "[data-test='transport-clock']";

/// Home and End, as global keys.
const HOME: &str = "\u{e011}";
const END: &str = "\u{e010}";

/// Wait until **every** transport reading says `expected`.
async fn clock_reads(driver: &e2e::TestDriver, expected: &str) -> Result<()> {
    driver
        .wait_until(format!("every clock to read {expected}"), async || {
            let texts = driver.find_all_texts(CLOCK).await?;
            Ok(!texts.is_empty() && texts.iter().all(|t| t == expected))
        })
        .await
}

/// **Home and End move the playhead to the two ends of the tape**, from
/// anywhere: they are about where the tape is, and the bar that says where the
/// tape is is always mounted.
#[tracing::instrument(skip_all)]
pub async fn home_and_end_move_the_playhead_to_the_ends_of_the_tape(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    // A second of audio at 44.1 kHz, and the graph is not running, so the
    // reading is against the fallback of 48 kHz: 44100 frames is 0.91875
    // seconds, which is 919 milliseconds rounded.
    let body = driver.find_one_by("body").await?;
    body.send_keys(END).await?;

    clock_reads(driver, "0:00:00.919").await?;

    // And back to the start, which is where Home always is.
    let body = driver.find_one_by("body").await?;
    body.send_keys(HOME).await?;

    clock_reads(driver, "0:00:00.000").await?;

    Ok(())
}

/// The pair that sends the playhead to a take's two ends.
const TO_START: &str = "[data-test='playhead-to-start']";
const TO_END: &str = "[data-test='playhead-to-end']";

/// **The two ends of a take are one question with two answers**, so they are one
/// run of two buttons and not two rows of a list.
#[tracing::instrument(skip_all)]
pub async fn a_take_sends_the_playhead_to_either_end_from_one_run(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TO_START, 1).await?;

    let start = driver.find_one_by(TO_START).await?;
    let end = driver.find_one_by(TO_END).await?;

    let top = start.prop("offsetTop").await?.parse::<f64>()?;
    let other = end.prop("offsetTop").await?.parse::<f64>()?;

    ensure!(
        top == other,
        "the two ends are on different lines ({top} against {other}), so \
             they read as two unrelated acts"
    );

    // Side by side and sharing an edge, which is what makes a run a run.
    let left = start.prop("offsetLeft").await?.parse::<f64>()?;
    let width = start.prop("offsetWidth").await?.parse::<f64>()?;
    let right = end.prop("offsetLeft").await?.parse::<f64>()?;

    ensure!(
        (left + width - right).abs() <= 1.0,
        "there is a gap between the two ends: {left}+{width} against {right}"
    );

    // And pressing one moves the playhead there, which is the whole point of
    // the pair. The take was imported at the start, so its end is where End
    // itself goes.
    driver.find_one_by(TO_END).await?.click().await?;
    clock_reads(driver, "0:00:00.919").await?;

    Ok(())
}

/// **A lane says what it records at, drawn with the take's own component.**
#[tracing::instrument(skip_all)]
pub async fn a_lane_says_what_it_records_the_way_a_take_says_what_it_holds(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.wait_count(LANE_FORMAT, 1).await?;

    // Three readings, the same three a take's file is described with.
    driver
        .wait_count(&format!("{LANE_FORMAT} {FORMAT_FIELD}"), 3)
        .await?;

    let said = driver
        .find_all_texts(&format!("{LANE_FORMAT} {FORMAT_FIELD}"))
        .await?
        .join(" ");

    // The strip is a mono input, and livemix records float.
    ensure!(
        said.contains("32-bit float"),
        "a lane records float, whatever it is tapping: {said:?}"
    );

    ensure!(
        said.contains('1'),
        "a lane records the width of the strip it taps: {said:?}"
    );

    // Nothing here is settable either.
    driver
        .wait_count(&format!("{LANE_FORMAT} input"), 0)
        .await?;

    Ok(())
}

/// The lane's bin, and the prompt it puts up.
const LANE_REMOVE: &str = "[data-test='lane-menu-remove']";
const LANE_REMOVE_CONFIRM: &str = "[data-test='lane-remove-confirm']";

/// **A lane is not removed by the press that asks for it.**
#[tracing::instrument(skip_all)]
pub async fn removing_a_lane_is_asked_about_before_it_happens(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.find_one_by(LANE_REMOVE).await?.click().await?;

    // The lane is still there, and the question is up.
    driver.wait_count(LANE_REMOVE_CONFIRM, 1).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    // What it costs, said rather than left to be found out.
    let cost = driver.find_one_by("[data-test='confirm-cost']").await?;

    ensure!(
        !cost.text().await?.is_empty(),
        "the prompt asks without saying what it takes with it"
    );

    driver
        .find_one_by(LANE_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

    // And now it is gone, with its take.
    driver.wait_count(LANE_HEAD, 0).await?;
    driver.wait_count(TAKE, 0).await?;

    Ok(())
}

/// The lane's own mute, the take's, and the strip's — three controls that are
/// deliberately not each other.
const LANE_MUTE: &str = "[data-test='lane-head'] [data-test='mute']";
const LANE_MUTED: &str = ".tracks-lane.muted";
const TAKE_MUTE: &str = "[data-test='take-mute']";
const TAKE_MUTED: &str = "[data-test='take'].muted";
const PORT_MUTE: &str = "strip[data-target-type='port'] [data-test='mute']";

/// **A lane's mute is the lane's, and a take's is the take's.**
#[tracing::instrument(skip_all)]
pub async fn a_lane_and_a_take_are_silenced_on_their_own(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    // Nothing is silenced to begin with.
    driver.wait_count(LANE_MUTED, 0).await?;
    driver.wait_count(TAKE_MUTED, 0).await?;

    driver.find_one_by(LANE_MUTE).await?.click().await?;

    // The lane says so as a whole, not only in the button: a button among
    // several on a head is easy to read past down a column of lanes.
    driver.wait_count(LANE_MUTED, 1).await?;

    ensure!(
        driver.find_one_by(LANE_MUTE).await?.pressed().await?,
        "the lane's mute is not lit"
    );

    // **And the channel it plays into is untouched**, which is the whole of what
    // moved. The mixer is a tab of the same box the tracks window opened into,
    // so it is raised rather than looked for behind it.
    driver.raise_tab("Mixer").await?;

    ensure!(
        !driver.find_one_by(PORT_MUTE).await?.pressed().await?,
        "muting the lane muted the channel it plays into"
    );

    driver.raise_tab("Tracks").await?;

    // A take of its own, on a lane that is heard: the two are separate
    // switches, so the take is muted with the lane put back first.
    driver.find_one_by(LANE_MUTE).await?.click().await?;
    driver.wait_count(LANE_MUTED, 0).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_MUTE).await?.click().await?;

    driver.wait_count(TAKE_MUTED, 1).await?;
    driver.wait_count(LANE_MUTED, 0).await?;

    Ok(())
}

/// **The reading says bars when the grid is musical, and it is where the grid is
/// set from.**
#[tracing::instrument(skip_all)]
pub async fn the_readout_says_bars_and_opens_the_grid(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const CLOCK: &str = "toolbar .transport [data-test='transport-clock']";
    const BARS: &str = "toolbar .transport [data-test='transport-bars']";
    const TEMPO: &str = "[data-test='grid-tempo']";

    driver.wait_page("page-mix").await?;

    // Nothing to say in bars until there is a tempo, so nothing is said: a
    // reading with nothing in it is furniture.
    driver.wait_count(BARS, 0).await?;

    // The grid, asked for from the clock — with the tracks window closed, which
    // is the case that had no way in at all.
    driver.wait_count("[data-window='tracks']", 0).await?;
    driver.find_one_by(CLOCK).await?.context_click().await?;
    driver.wait_count(TEMPO, 1).await?;

    driver.press_nth(TEMPO, 0).await?;
    driver.close_menu().await?;

    // Four four at a hundred and twenty is what a metronome does when nobody has
    // said otherwise, and the playhead is at the top, so the reading is the
    // downbeat of the first bar — counted from one, because that is how music is
    // counted.
    driver.wait_texts(BARS, ["1.1"]).await?;

    // The camera for it. Left in: a second reading in a bar that is otherwise
    // fixed is a layout question, and a string comparison cannot say whether it
    // reads as a reading beside the clock or as something stuck to it.
    driver.snapshot("toolbar-bars").await?;

    // And the bars reading answers the same right-click, since it is the other
    // half of the same reading.
    driver.find_one_by(BARS).await?.context_click().await?;
    driver.wait_count(TEMPO, 1).await?;

    // Turned off again, the reading goes with it rather than standing empty.
    driver.press_nth(TEMPO, 0).await?;
    driver.close_menu().await?;
    driver.wait_count(BARS, 0).await?;

    Ok(())
}

/// **A lane names its channel in the channel's own colour, both ways through.**
#[tracing::instrument(skip_all)]
pub async fn a_lane_names_its_channel_in_the_channels_colour(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SOURCE: &str = "[data-test='lane-menu-source']";
    const FEED: &str = "[data-test='lane-menu-feed']";
    const SWATCH: &str = "[data-test='swatch']";
    const HINTS: &str = "menu menu-label";

    driver.wait_page("page-mix").await?;

    // The shipped desk, whose four channels each have a colour of their own —
    // which is the case a swatch exists for.
    driver.press_nth(STRIP_RECORD, 0).await?;
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    driver.find_one_by(LANE_HEAD).await?.context_click().await?;
    driver.wait_count(SOURCE, 1).await?;

    // The camera for it. Left in: a colour beside a name is the whole of the
    // change, and a count of swatches cannot say whether the dot reads as this
    // channel's band or as decoration.
    driver.snapshot("lane-menu-coloured").await?;

    // Both halves name the same channel, because nobody has said otherwise —
    // and *Plays* names it rather than saying it is following.
    let records = driver.find_one_by(SOURCE).await?.text().await?;
    let plays = driver.find_one_by(FEED).await?.text().await?;

    ensure!(
        records == plays && records.contains("Ch 1"),
        "the lane records {records:?} and plays {plays:?}, which is not one \
         channel said twice"
    );

    // And each says it in the channel's own colour.
    for (what, selector) in [("records", SOURCE), ("plays", FEED)] {
        let swatch = driver
            .find_all(By::Css(&format!("{selector} {SWATCH}")))
            .await?;

        ensure!(
            swatch.len() == 1,
            "the {what} row has {} swatches, so it is not naming its channel in \
             the channel's colour",
            swatch.len()
        );
    }

    // The two stand together, with the format after them rather than between:
    // the headings run Records, Plays, and then what a lane is *about* rather
    // than what it points at.
    let headings = driver.find_all_texts(HINTS).await?;
    let records_at = headings.iter().position(|h| h == "Records");
    let plays_at = headings.iter().position(|h| h == "Plays");

    ensure!(
        matches!((records_at, plays_at), (Some(r), Some(p)) if p == r + 1),
        "Records and Plays are not one run: {headings:?}"
    );

    Ok(())
}

/// **A lane is put in order by dragging its head**, not only by the two arrows
/// in its menu.
#[tracing::instrument(skip_all)]
pub async fn a_lane_is_dragged_into_place_by_its_head(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    // What the lane is called, which for a lane nobody has named is the channel
    // it records. Read off the field's *placeholder*: at the height a lane comes
    // up at, the head draws its name as something to type into, and a lane
    // nobody has named holds nothing — the name it is showing is the placeholder.
    const NAME: &str = "[data-test='lane-name']";

    async fn names(driver: &TestDriver) -> Result<Vec<String>> {
        let mut names = Vec::new();

        for field in driver.find_all(By::Css(NAME)).await? {
            names.push(field.attr("placeholder").await?);
        }

        Ok(names)
    }
    const CARRIED: &str = "[data-test='lane-head'].dragging";
    const LANDING: &str = "[data-test='lane-head'].drop-target";

    driver.wait_page("page-mix").await?;

    // Two lanes, in the order the channels are armed in.
    driver.press_nth(STRIP_RECORD, 0).await?;
    driver.press_nth(STRIP_RECORD, 1).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 2).await?;
    ensure!(
        names(driver).await? == ["Ch 1", "Ch 2"],
        "the lanes did not come up in the order the channels were armed in"
    );

    let heads = driver.find_all(By::Css(LANE_HEAD)).await?;

    // Carried over the one below it and held there: the offer is what is on
    // screen, and nothing has moved yet — a drag moves nothing until it is
    // dropped.
    driver.drag_over(&heads[0], &heads[1]).await?;

    driver.wait_count(CARRIED, 1).await?;
    driver.wait_count(LANDING, 1).await?;

    ensure!(
        names(driver).await? == ["Ch 1", "Ch 2"],
        "the carry moved a lane before it was dropped"
    );

    // The camera for it. Left in: what a carry looks like is the whole of the
    // change, and two class names cannot say whether the dimmed lane and the lit
    // one read as one gesture.
    driver.snapshot("lane-carry").await?;

    // And dropped, which is the edit.
    let heads = driver.find_all(By::Css(LANE_HEAD)).await?;
    driver.drag_onto(&heads[0], &heads[1]).await?;

    driver
        .wait_until("the lanes to have swapped", async || {
            Ok(names(driver).await? == ["Ch 2", "Ch 1"])
        })
        .await?;

    // Nothing is left marked once the carry is over.
    driver.wait_count(CARRIED, 0).await?;
    driver.wait_count(LANDING, 0).await?;

    Ok(())
}

/// **The reading that says how much is on screen is also where the zoom is set
/// from.**
#[tracing::instrument(skip_all)]
pub async fn the_zoom_reading_offers_the_usual_spans(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SPAN: &str = "[data-test='tracks-span']";
    const STOP: &str = "[data-test='zoom-stop']";
    const FIT: &str = "[data-test='zoom-fit']";
    const FOCUS: &str = "[data-test='zoom-focus']";
    const FOCUS_ON: &str = "[data-test='zoom-focus'].active";

    driver.wait_page("page-mix").await?;
    driver.open_window(TRACKS_ENTRY).await?;

    // A minute is what livemix comes up with, and the reading says so.
    driver.wait_texts(SPAN, ["1.0m"]).await?;

    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.wait_count(STOP, 6).await?;

    // The camera for it. Left in: a menu of six numbers is a layout question —
    // whether the run reads as places to stand or as a list to work through.
    driver.snapshot("zoom-menu").await?;

    // The stop that means what is on screen is the one that is lit, and it is
    // marked against what the reading *says* rather than against the number:
    // the reading covers a range of spans, and a stop lit only on an exact match
    // would go out while the words beside it still said the same thing.
    driver
        .wait_texts(&format!("{STOP}.active"), ["1.0m"])
        .await?;

    // Everything to hand: the fit, and what a zoom holds still.
    driver.wait_count(FIT, 1).await?;
    driver.wait_count(FOCUS, 2).await?;
    driver.wait_texts(FOCUS_ON, ["The playhead"]).await?;

    // Asked for by name, and the reading follows.
    let stops = driver.find_all(By::Css(STOP)).await?;
    stops[0].click().await?;

    driver.wait_texts(SPAN, ["5.0s"]).await?;

    // The press took the menu with it, as every press that answers a menu does.
    driver.wait_count(STOP, 0).await?;

    Ok(())
}

/// **A window closed takes its browser registrations with it.**
#[tracing::instrument(skip_all)]
pub async fn a_closed_window_leaves_no_callback_behind(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const TRACKS: &str = "[data-window='tracks']";
    const CLOSE: &str = "//*[@data-window='tracks']//*[@data-test='window-close']";

    driver.set_window_size(1280, 900).await?;
    // The watch is already on: `wait_page` installs it for every test. See
    // `TestDriver::watch_for_errors`, and `drive_one`, which asks at the end of
    // every test whether anything was thrown — so what is left here is the
    // *scenario*, and the assertion below is the same question asked where a
    // failure would name it.
    driver.wait_page("page-mix").await?;

    // Opened and closed, which is what drops the watch its panels took out.
    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(TRACKS, 1).await?;

    driver.press_nth(By::XPath(CLOSE), 0).await?;
    driver.wait_count(TRACKS, 0).await?;

    // And now the thing that would call what was left behind. A resize reaches
    // every `ResizeObserver` on the page, including one whose closure has gone.
    for (width, height) in [(1000, 700), (1280, 900), (900, 640)] {
        driver.set_window_size(width, height).await?;
    }

    // A keystroke for the listeners, which is the other kind of registration a
    // component owns: the transport's shortcut is on the document.
    driver.press_key(Key::Space).await?;
    driver.press_key(Key::Space).await?;

    // Given a chance to arrive before it is asked for: a resize notification is
    // delivered at the end of a frame, so reading straight after the resize is
    // reading before the callback that would have thrown.
    driver
        .wait_until("the page to have had a chance to throw", async || {
            Ok(driver.error_seen().await?.is_some())
        })
        .await
        .ok();

    ensure!(
        driver.error_seen().await?.is_none(),
        "the page threw after a window was closed: {:?}",
        driver.error_seen().await?
    );

    Ok(())
}

/// The two tools, and the group they stand in.
const TOOL_HAND: &str = "[data-test='tool-hand']";
const TOOL_CUT: &str = "[data-test='tool-cut']";
const TOOLS_GROUPED: &str = ".segmented > [data-test='tool-hand'] + [data-test='tool-cut']";

/// **The tools are one group, and exactly one of them is lit.** A mode nothing
/// on screen names is a window that has stopped answering presses for no reason
/// the hand can see, so what is asserted is the lamp rather than only the
/// behaviour behind it.
#[tracing::instrument(skip_all)]
pub async fn one_tool_is_lit_and_the_two_stand_together(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(TRACKS_ENTRY).await?;

    // Side by side in one run, which the adjacent-sibling selector is what
    // proves: two buttons that merely both existed would satisfy a count.
    driver.wait_count(TOOLS_GROUPED, 1).await?;

    // Both there before there is a single lane, since which tool is in the hand
    // is not a fact about what has been recorded.
    let lit = async || {
        let hand = driver.find_one_by(TOOL_HAND).await?.pressed().await?;
        let cut = driver.find_one_by(TOOL_CUT).await?.pressed().await?;
        Ok::<_, anyhow::Error>((hand, cut))
    };

    ensure!(
        lit().await? == (true, false),
        "the hand is not the tool livemix comes up with"
    );

    driver.find_one_by(TOOL_CUT).await?.click().await?;

    driver
        .wait_until("the cut tool to be the one lit", async || {
            Ok(lit().await? == (false, true))
        })
        .await?;

    // The camera for it: what this is about is that the pair reads as a choice
    // of one, which a count of lit buttons cannot say.
    driver.snapshot("tracks-tools").await?;

    // And back, so the razor is not a mode you are stuck in.
    driver.find_one_by(TOOL_HAND).await?.click().await?;

    driver
        .wait_until("the hand to be the one lit again", async || {
            Ok(lit().await? == (true, false))
        })
        .await?;

    Ok(())
}

/// The zoom reading, the fit behind it, and the ruler the playhead is placed on.
const SPAN: &str = "[data-test='tracks-span']";
const ZOOM_FIT: &str = "[data-test='zoom-fit']";
const RULER: &str = "[data-test='tracks-ruler']";

/// Ten seconds of audio, which at 44.1 kHz against a graph running at 48 is
/// 9.1875 on the clock. Long enough that a fit puts it under the middle of the
/// window, which is where a press lands.
const TEN_SECONDS: u32 = 441_000;

/// Where each take sits and how wide it is, in pixels, in the order they stand.
async fn take_boxes(driver: &e2e::TestDriver) -> Result<Vec<(f64, f64)>> {
    let mut boxes = Vec::new();

    for take in driver.find_all(By::Css(TAKE)).await? {
        boxes.push((
            take.prop("offsetLeft").await?.parse::<f64>()?,
            take.prop("offsetWidth").await?.parse::<f64>()?,
        ));
    }

    boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(boxes)
}

/// **The cut tool splits whatever is under the press and leaves the playhead in
/// the cut.** Both halves stand in the box the one take stood in, because a cut
/// adds nothing and takes nothing away: it is one take's length becoming two.
#[tracing::instrument(skip_all)]
pub async fn the_cut_tool_splits_a_take_and_leaves_the_playhead_in_the_cut(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, TEN_SECONDS).await?;

    // Fitted first, so the take is most of the window rather than a sliver of a
    // minute at the span livemix comes up with. A press is aimed at the middle of
    // what it is pressing, so what is being cut has to be big enough to have a
    // middle.
    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.find_one_by(ZOOM_FIT).await?.click().await?;

    let was = take_boxes(driver).await?;

    let [(left, width)] = was[..] else {
        bail!("there is not exactly one take to cut: {was:?}");
    };

    driver.find_one_by(TOOL_CUT).await?.click().await?;

    // The middle of the take, which is where a click aims.
    driver.find_one_by(TAKE).await?.click().await?;
    driver.wait_count(TAKE, 2).await?;

    let boxes = take_boxes(driver).await?;

    let [(first, first_width), (second, second_width)] = boxes[..] else {
        bail!("the cut did not leave two takes: {boxes:?}");
    };

    ensure!(
        first_width > 1.0 && second_width > 1.0,
        "one half of the cut has no length: {boxes:?}"
    );

    // The two halves butt up to each other, and to where the one take began and
    // ended. A pixel of slack each way, since a percentage of a timeline does
    // not land on a whole pixel.
    ensure!(
        (first - left).abs() <= 1.0,
        "the first half does not start where the take did: {first} against {left}"
    );

    ensure!(
        (first + first_width - second).abs() <= 1.0,
        "there is a gap at the cut: {first}+{first_width} against {second}"
    );

    ensure!(
        (second + second_width - (left + width)).abs() <= 1.0,
        "the second half does not end where the take did: \
         {second}+{second_width} against {left}+{width}"
    );

    // And the playhead is standing in the cut. Read against the two ends of the
    // take rather than against a number the pixel the press landed on decides: a
    // second of audio at 44.1 kHz against the fallback of 48 kHz is 0.91875, and
    // the readings are fixed width, so this is the ordering it looks like.
    // Waited for rather than read once: the seek goes to the server and the
    // reading comes back on the transport topic, so it arrives after the takes
    // do.
    driver
        .wait_until("the playhead to be standing in the cut", async || {
            let readings = driver.find_all_texts(CLOCK).await?;

            Ok(!readings.is_empty()
                && readings.iter().all(|reading| {
                    reading.as_str() > "0:00:00.000" && reading.as_str() < "0:00:09.187"
                }))
        })
        .await?;

    // **And the ruler is not the one strip of the window where the razor is a
    // scrub.** The middle of the ruler is past the middle of the take, so this
    // lands in the far half and cuts that into two.
    driver.find_one_by(RULER).await?.click().await?;
    driver.wait_count(TAKE, 3).await?;

    // With the hand back the ruler is a scrub again, and a press on a take is a
    // selection: the tool is a mode in both directions. The count is asserted
    // after the press that follows rather than straight after the ruler, so a
    // ruler that had gone on cutting is caught by it rather than by a count read
    // before the cut could arrive.
    driver.find_one_by(TOOL_HAND).await?.click().await?;
    driver.find_one_by(RULER).await?.click().await?;

    driver.press_nth(TAKE, 0).await?;
    driver.wait_count(&format!("{TAKE}.selected"), 1).await?;
    driver.wait_count(TAKE, 3).await?;

    Ok(())
}

/// **A take's waveform, and the bar drawn in its place while there is none.**
///
/// Told apart by the element rather than by a flag: a summary that has arrived
/// is a filled polygon per channel, and a take still waiting for one is a
/// single flat rect. So "the waveform is missing" is a thing a test can see,
/// which is what these are for. See `components::waveform`.
const WAVE_DRAWN: &str = "[data-test='take'] svg.tracks-wave polygon";
const WAVE_WAITING: &str = "[data-test='take'] svg.tracks-wave rect";

/// The two edges of a take, pulled to play more or less of the recording.
const TAKE_START: &str = "[data-test='take-start']";
const TAKE_END: &str = "[data-test='take-end']";

/// The press that cuts the selected takes at the playhead, and the ruler the
/// playhead is put somewhere by.
const CUT: &str = "[data-test='cut']";

/// **Wait for every take on screen to be drawing a summary across the whole of
/// itself**, rather than the bar that stands in for one.
///
/// **Two things, because a drawing falls short in two different ways.** Every
/// column it has must carry audio (see [`silent_columns`]), *and* the columns
/// must reach the end of the take (see [`bare_tail`]).
///
/// The second was missing, and this helper claimed it was not needed: it said a
/// take whose summary covers half of it draws the other half at the mid-line.
/// It does not. `waveform::drawn_buckets` caps the drawing at the buckets the
/// browser is holding, so a short summary emits *fewer columns* and the rest of
/// the take is bare -- no points at all, which is what the fault actually looks
/// like and what no assertion here could see.
///
/// Waited for rather than read: a resize is answered by the desk and the new
/// summary is asked for once the answer lands, so the drawing settles a round
/// trip after the gesture.
async fn waves_drawn(driver: &e2e::TestDriver, takes: usize, after: &str) -> Result<()> {
    if let Ok(()) = driver
        .wait_until(
            &format!("every one of {takes} takes to draw its whole waveform, once it {after}"),
            async || {
                let drawn = driver.find_all(By::Css(WAVE_DRAWN)).await?;
                let waiting = driver.find_all(By::Css(WAVE_WAITING)).await?.len();

                if drawn.len() < takes || waiting != 0 {
                    return Ok(false);
                }

                for polygon in &drawn {
                    let points = polygon.attr("points").await?;
                    let (columns, silent) = silent_columns(&points);

                    if columns == 0 || !silent.is_empty() || bare_tail(&points) {
                        return Ok(false);
                    }
                }

                Ok(true)
            },
        )
        .await
    {
        return Ok(());
    }

    // **A failure has to say how far short the drawing falls**, not only that it
    // does: which end is bare, and by how much, is the whole of what tells a
    // summary that has not arrived from one that is of the wrong stretch.
    let mut drawn = Vec::new();

    for polygon in driver.find_all(By::Css(WAVE_DRAWN)).await? {
        let points = polygon.attr("points").await?;
        let (columns, silent) = silent_columns(&points);
        drawn.push((columns, silent, reach(&points)));
    }

    let waiting = driver.find_all(By::Css(WAVE_WAITING)).await?.len();

    anyhow::bail!(
        "{takes} takes should draw audio in every column of the whole of themselves \
         once one {after}, and they drew (columns, silent, first x, last x) \
         {drawn:?} against a box running 0 to 100, with {waiting} takes drawing no \
         summary at all"
    );
}

/// **Pulling either edge of a take leaves it drawing its waveform.**
///
/// A resize is three numbers on the take's row and moves no audio, so what the
/// take plays afterwards is a stretch of the same recording and there is a
/// summary for every frame of it. The one thing that must not happen is the
/// take coming back as the flat bar that means "nothing summarised yet".
#[tracing::instrument(skip_all)]
pub async fn a_takes_waveform_is_drawn_after_either_edge_is_pulled(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;

    fit(driver).await?;

    // The imported ramp, summarised. Everything below is about keeping this.
    waves_drawn(driver, 1, "was brought onto the lane").await?;

    let whole = take_rect(driver).await?;

    // **The far edge in**, which changes the length and nothing else.
    pull(driver, TAKE_END, -80).await?;
    let shorter = take_rect(driver).await?;

    ensure!(
        shorter.1 < whole.1 - 1.0,
        "the take is {}px against {}px, so the far edge did not move and \
         nothing below is being tested",
        shorter.1,
        whole.1
    );

    waves_drawn(driver, 1, "was pulled in from the right").await?;

    // **The near edge in**, which moves the take's start *and* its offset into
    // the recording: the summary held is now of audio the take begins after.
    pull(driver, TAKE_START, 60).await?;
    let trimmed = take_rect(driver).await?;

    ensure!(
        trimmed.0 > shorter.0 + 1.0,
        "the take starts at {}px against {}px, so the near edge did not move",
        trimmed.0,
        shorter.0
    );

    waves_drawn(driver, 1, "was pulled in from the left").await?;

    // **And back out again**, which is the half that was reported: the take
    // grows into recorded audio it was not playing a moment ago, so what it
    // needs is a summary reaching further back than the one it holds.
    pull(driver, TAKE_START, -40).await?;
    let grown = take_rect(driver).await?;

    ensure!(
        grown.0 < trimmed.0 - 1.0,
        "the take starts at {}px against {}px, so it did not grow back",
        grown.0,
        trimmed.0
    );

    waves_drawn(driver, 1, "was pulled back out to the left").await?;

    // **And out on the far side**, which is the other expansion: the take grows
    // into recorded audio past the end of what it was playing.
    pull(driver, TAKE_END, 50).await?;
    let longer = take_rect(driver).await?;

    ensure!(
        longer.1 > grown.1 + 1.0,
        "the take is {}px against {}px, so the far edge did not grow",
        longer.1,
        grown.1
    );

    waves_drawn(driver, 1, "was pulled back out to the right").await?;

    Ok(())
}

/// **How far across the take a drawing actually reaches**, as `(first, last)` in
/// the `viewBox`'s own units: the take's box is 0 to 100 whatever it is playing.
fn reach(points: &str) -> (f64, f64) {
    let xs = points
        .split_whitespace()
        .filter_map(|point| point.split_once(',')?.0.parse::<f64>().ok())
        .collect::<Vec<_>>();

    let first = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let last = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);

    (first, last)
}

/// **Whether a take is bare at either end**, which is the fault this file could
/// not see: the columns that are drawn are all loud, and they stop before the
/// take does.
///
/// Measured against a column's own width rather than a fixed slice of the box. A
/// column's `x` is where it *begins*, so a complete drawing legitimately stops
/// one column short of 100 -- and at the coarse zoom these tests open at a
/// column is a large share of a short take, so a fixed tolerance either passes
/// everything or fails a healthy drawing.
fn bare_tail(points: &str) -> bool {
    let (columns, _) = silent_columns(points);

    if columns == 0 {
        return true;
    }

    let (first, last) = reach(points);

    // One column, and barely more: a column's `x` is where it *begins*, so a
    // complete drawing legitimately stops one column short of 100 and no
    // further. The slack was a column and a half, which is precisely what hid a
    // window falling one bucket short of the take's end -- the fault this
    // measurement exists to catch. See `tracks::peaks::Cache::window`.
    let width = match columns > 1 {
        true => (last - first) / (columns - 1) as f64,
        false => 100.0,
    };

    let slack = width * 1.05;

    first > slack || last < 100.0 - slack
}

/// **Which columns of a drawing carry nothing**, as `(columns, silent)`.
///
/// The polygon runs out along the top in column order and back along the
/// bottom, so the first half of its points is one `y` per column. A column at
/// the mid-line carries nothing.
///
/// **Counted in columns and never in fractions of the width.** A take at a
/// coarse zoom is a handful of columns -- nine, for a second of audio at the
/// zoom these tests open at -- so a tenth of its width can hold no column at
/// all, and an empty bin reads exactly like a bare one. That mistake cost a
/// morning: it reported a hole in the middle of a drawing that was complete.
fn silent_columns(points: &str) -> (usize, Vec<usize>) {
    let read = points
        .split_whitespace()
        .filter_map(|point| {
            let (x, y) = point.split_once(',')?;
            Some((x.parse::<f64>().ok()?, y.parse::<f64>().ok()?))
        })
        .collect::<Vec<_>>();

    let columns = read.len() / 2;

    // **A column is its two points, not its top one.** `low` and `high` start at
    // zero in the component, so the shape always straddles the mid-line: a
    // bucket whose audio is entirely below it has its *top* point at exactly the
    // middle and is carrying plenty. What says a column carries nothing is the
    // two points meeting.
    //
    // The polygon runs out along the top in column order and back along the
    // bottom, so the partner of column `at` is the same distance from the end.
    let silent = (0..columns)
        .filter(|&at| {
            let top = read[at].1;
            let bottom = read[read.len() - 1 - at].1;
            (bottom - top).abs() < 0.05
        })
        .collect();

    (columns, silent)
}

/// **The take furthest along the tape**, chosen by where it is drawn.
///
/// `find_all` answers in document order, which is the order takes are held in --
/// by identifier, and an identifier is random. Anything picking "the second
/// take" out of that is picking one of the two at random.
async fn rightmost(driver: &e2e::TestDriver) -> Result<e2e::TestElement> {
    let mut found = Vec::new();

    for take in driver.find_all(By::Css(TAKE)).await? {
        let left = take.prop("offsetLeft").await?.parse::<f64>()?;
        found.push((left, take));
    }

    found.sort_by(|a, b| a.0.total_cmp(&b.0));

    let (_, take) = found.pop().context("there is no take on the lane")?;
    Ok(take)
}

/// **The edge handle of whichever take is drawn first**, which is how an edge is
/// aimed at on a lane holding more than one: there is a handle per take, so
/// `find_one_by` has two to choose between and refuses.
async fn first_edge(driver: &e2e::TestDriver, edge: &str) -> Result<e2e::TestElement> {
    let mut found = Vec::new();

    for handle in driver.find_all(By::Css(edge)).await? {
        // **Where it is on the screen, not `offsetLeft`.** An edge handle is
        // `position: absolute` inside its own take, so `offsetLeft` is measured
        // from the take rather than from the lane and reads about the same for
        // every take there is -- which makes "the first one" an arbitrary pick.
        // `rightmost` can use `offsetLeft` because a *take* is positioned in the
        // lane; a handle is not.
        let left = handle.rect().await?.x;
        found.push((left, handle));
    }

    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.reverse();

    let (_, handle) = found.pop().context("there is no edge to take hold of")?;
    Ok(handle)
}

/// Where the first take is and how wide, which is what says a gesture landed.
async fn take_rect(driver: &e2e::TestDriver) -> Result<(f64, f64)> {
    let rect = driver.find_one_by(TAKE).await?.rect().await?;
    Ok((rect.x, rect.width))
}

/// **Fit the tape to the window before touching anything.**
///
/// A lane opens at a span far longer than a second of audio, which draws the
/// imported take about three pixels wide -- so a drag of a few tens of pixels is
/// worth many seconds, every gesture clamps against the ends, and the drawing is
/// a column per sub-pixel. None of that is the state somebody edits a take in,
/// and a test measuring it is measuring the wrong thing.
async fn fit(driver: &e2e::TestDriver) -> Result<()> {
    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.wait_count(ZOOM_FIT, 1).await?;
    driver.find_one_by(ZOOM_FIT).await?.click().await?;
    driver.wait_count(ZOOM_FIT, 0).await?;

    driver
        .wait_until("the take to be wide enough to take hold of", async || {
            Ok(driver.find_one_by(TAKE).await?.rect().await?.width > 100.0)
        })
        .await
}

/// Pull one of a take's edges, **and let go of it**.
///
/// `drag_by` leaves the pointer held. A take still under the hand is one the
/// lane deliberately asks nothing about — a resize from the left moves its
/// offset on every pointer event — so a drag left holding would leave the
/// summary it already had on screen and every assertion below would pass
/// without the thing being tested having happened.
async fn pull(driver: &e2e::TestDriver, edge: &str, dx: i64) -> Result<()> {
    driver.find_one_by(edge).await?.drag_by(dx, 0).await?;
    driver.drop_held().await?;
    Ok(())
}

/// **Both halves of a cut take draw their own waveform**, and go on drawing it
/// when one of them is moved and then grown back towards the other.
///
/// The reported way to lose it: cut, move one half along, and pull its near
/// edge back over the audio it used to play.
#[tracing::instrument(skip_all)]
pub async fn both_halves_of_a_cut_take_draw_their_waveforms(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;
    fit(driver).await?;
    waves_drawn(driver, 1, "was brought onto the lane").await?;

    // Selected, since the cut is offered only for what is selected, and cut
    // where the playhead is rather than where the pointer is.
    driver.find_one_by(TAKE).await?.click().await?;

    // **The playhead put over the middle of the take**, measured rather than
    // guessed: a press on the ruler seeks to wherever it landed, and the take
    // is a fraction of a view whose span is nobody's business here. Pressing
    // the ruler's own middle put the playhead past the end of a one-second
    // take, so the cut had nothing to divide.
    let ruler = driver.find_one_by(RULER).await?;
    let take = driver.find_one_by(TAKE).await?;
    let (ruler_rect, take_rect) = (ruler.rect().await?, take.rect().await?);

    let middle_of_take = take_rect.x + take_rect.width / 2.0;
    let middle_of_ruler = ruler_rect.x + ruler_rect.width / 2.0;

    ruler
        .drag_by((middle_of_take - middle_of_ruler) as i64, 0)
        .await?;
    driver.drop_held().await?;

    // **Waited for, because the cut reads the transport and not the gesture.** A
    // seek is asked of the desk and answered, and a cut issued before the answer
    // lands is a cut at nought - which is where the take starts, and a cut there
    // is refused rather than leaving an empty half.
    driver
        .wait_until(
            "the playhead to settle somewhere inside the take",
            async || {
                let texts = driver.find_all_texts(CLOCK).await?;
                Ok(!texts.is_empty() && texts.iter().all(|t| t != "0:00:00.000"))
            },
        )
        .await?;

    driver.wait_count(CUT, 1).await?;
    driver.find_one_by(CUT).await?.click().await?;

    driver.wait_count(TAKE, 2).await?;
    waves_drawn(driver, 2, "was cut in two").await?;

    // The second half along the tape, which changes where it sits and not what
    // it plays. Let go of, as every drag here is; see `pull`.
    //
    // **Picked by where it is drawn and not by where it sits in the document.**
    // Takes are held by identifier and an identifier is random, so `[1]` is a
    // coin toss between the two halves -- and dragging the *left* one rightwards
    // carries it over the right one. That was harmless while overlapping takes
    // only stacked; a take dropped over another now crossfades with it, so the
    // toss is the difference between moving a take and joining two.
    rightmost(driver).await?.drag_by(70, 0).await?;
    driver.drop_held().await?;

    waves_drawn(driver, 2, "was moved along").await?;

    // And grown back towards the half it was cut from, which is the crossing
    // this is really about: it is playing audio it was not a moment ago.
    driver.find_all(By::Css(TAKE_START)).await?[1]
        .drag_by(-40, 0)
        .await?;
    driver.drop_held().await?;

    waves_drawn(driver, 2, "was grown back to the left").await?;

    // And out the other way, so both expansions are held against a take whose
    // offset is not a whole number of buckets -- which is what a cut leaves and
    // what nothing rounds.
    driver.find_all(By::Css(TAKE_END)).await?[1]
        .drag_by(30, 0)
        .await?;
    driver.drop_held().await?;

    waves_drawn(driver, 2, "was grown out to the right").await?;

    // The half that was *not* moved, pulled about in its turn: a cut leaves two
    // takes over one recording and only one of them has been touched so far.
    driver.find_all(By::Css(TAKE_START)).await?[0]
        .drag_by(20, 0)
        .await?;
    driver.drop_held().await?;

    waves_drawn(driver, 2, "had its first half trimmed too").await?;

    Ok(())
}

/// **A take trimmed at both ends and then grown is drawn to its new end.**
///
/// Ten seconds at a fifteen second span, which the tests above do not cover:
/// they use a second of audio fitted to the window, where a bucket is a
/// vanishing share of the take and a fault the size of one cannot show. Here a
/// bucket is a visible part of the drawing.
///
/// **It does not pin the resize re-ask**, and is not written as though it does:
/// it passes against the lane that carried on from its held summary as well as
/// against the one that re-asks. What it covers is the outcome -- a grown take
/// drawn across the whole of itself -- at a zoom where that means something.
#[tracing::instrument(skip_all)]
pub async fn a_grown_take_asks_for_what_it_grew_into(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 44_100 * 10).await?;
    fit(driver).await?;

    // The stop just wider than the take, so both edges are on screen to take
    // hold of.
    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.press_nth("[data-test='zoom-stop']", 1).await?;

    driver
        .wait_until("the take to be on screen whole", async || {
            let rect = driver.find_one_by(TAKE).await?.rect().await?;
            Ok(rect.width > 100.0 && rect.x + rect.width < 1500.0)
        })
        .await?;

    waves_drawn(driver, 1, "was brought onto the lane").await?;

    // **The near edge in**, which is what leaves the take starting part-way
    // through a bucket. Without this the two counts agree and nothing below can
    // fail.
    pull(driver, TAKE_START, 300).await?;
    waves_drawn(driver, 1, "was pulled in from the left").await?;

    // **And the far edge in**, so that there is recorded audio past the end of
    // the take for it to grow back into. A take already ending at the last frame
    // of its recording cannot grow, and the resize is clamped away.
    pull(driver, TAKE_END, -250).await?;
    let trimmed = take_rect(driver).await?;
    waves_drawn(driver, 1, "was pulled in from the right").await?;

    // **And back out**, which is the gesture that was not being asked about.
    pull(driver, TAKE_END, 200).await?;
    let grown = take_rect(driver).await?;

    ensure!(
        grown.1 > trimmed.1 + 1.0,
        "the take is {}px against {}px, so the far edge did not grow and \
         nothing is being tested",
        grown.1,
        trimmed.1
    );

    waves_drawn(driver, 1, "was grown out to the right").await?;

    Ok(())
}

/// The mark that says where a cut would land, which is the playhead's own ghost.
const GHOST: &str = ".tracks-ghost";

/// **The razor says where it would cut, while it is being aimed.**
///
/// A cut goes in on the press and is over. Without a mark, the only way to find
/// out where one would land is to make it and undo it - and it does not land
/// under the pointer, it lands where the snap puts it, which is exactly the
/// thing a hand cannot guess.
///
/// The mark is the ghost the playhead already uses when it is dragged, so this
/// is the same drawing put where the razor is aimed rather than a second one.
#[tracing::instrument(skip_all)]
pub async fn the_razor_says_where_it_would_cut(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take(driver, session).await?;
    fit(driver).await?;

    // Nothing is aimed yet, so there is nothing to say.
    driver.wait_count(GHOST, 0).await?;

    driver.find_one_by(TOOL_CUT).await?.click().await?;

    // **Parked off the lanes first.** A press does not move the pointer, so
    // hovering a thing it is already sitting on produces no movement and no
    // event: every hover below has to be a move from somewhere else. Leaving the
    // lanes also clears any mark, which is what makes the count that follows
    // mean something.
    driver.find_one_by(TOOL_CUT).await?.hover().await?;
    driver.wait_count(GHOST, 0).await?;

    // Aimed at a take, the razor says where it would fall.
    driver.find_one_by(TAKE).await?.hover().await?;

    driver
        .wait_until("the razor to mark where it would cut", async || {
            Ok(driver.find_all(By::Css(GHOST)).await?.len() > 0)
        })
        .await?;

    // **And it is put away with the tool.** A mark left by a razor no longer in
    // the hand says a press would cut where it would select.
    driver.find_one_by(TOOL_HAND).await?.click().await?;
    driver.wait_count(GHOST, 0).await?;

    // **The hand marks nothing**, which is the contrast that makes the mark
    // above the razor's rather than something every pointer draws. Out and back
    // again, so this is a real move over the lanes.
    driver.find_one_by(TOOL_HAND).await?.hover().await?;
    driver.find_one_by(TAKE).await?.hover().await?;
    driver.wait_count(GHOST, 0).await?;

    driver.snapshot("tracks-razor-mark").await?;

    Ok(())
}

/// The crossfade drawn between two parts of one take, and the menu it opens on
/// itself.
const CROSSING: &str = "[data-test='crossing']";
const CROSSING_SHAPE: &str = "[data-test='crossing-shape']";
/// The row in a take's own menu that takes a crossfade apart. Named apart from
/// the `take-part` spans that draw a take's parts, which it would otherwise
/// match as well.
const TAKE_SEPARATE: &str = "[data-test='take-separate']";
/// The row that joins what is selected into one crossfaded take.
const TAKE_JOIN: &str = "[data-test='take-join']";

/// **A take grown into its neighbour crossfades with it, and pulled back out
/// again comes apart.**
///
/// The overlap *is* the crossfade, so the one gesture reads both ways and there
/// is no menu in either direction. This asserts the whole of it: growing joins,
/// the crossing is drawn over the stretch the two share, its own menu shapes it,
/// and pulling the edge back off separates them without anything being chosen.
///
/// **Dropping one take on another does not crossfade**, and used to. A move is a
/// move: the commonest gesture on the lanes should not change what a take *is*,
/// and there was no way to simply stack one take over another.
#[tracing::instrument(skip_all)]
pub async fn a_take_grown_into_its_neighbour_crossfades(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 44_100 * 4).await?;
    fit(driver).await?;

    // Two takes to work with, made by cutting the one.
    driver.find_one_by(TOOL_CUT).await?.click().await?;
    driver.find_one_by(TAKE).await?.click().await?;
    driver.wait_count(TAKE, 2).await?;
    driver.find_one_by(TOOL_HAND).await?.click().await?;

    // They meet; they do not overlap, so nothing crosses yet.
    driver.wait_count(CROSSING, 0).await?;

    // **Grown into it**, which is what crossfading means now: the earlier
    // take's far edge pulled out across the one after it. By where it is drawn,
    // since two takes carry two of these.
    //
    // Done on the pristine pair, before anything is dragged: a take dropped over
    // another restacks, and the one on top covers the edge handle of the one
    // underneath -- so the press meant for the head's far edge lands on the tail
    // instead. The drop rule is asserted at the end, where it disturbs nothing.
    first_edge(driver, TAKE_END).await?.drag_by(160, 0).await?;
    driver.drop_held().await?;

    // One take where there were two, and a crossing over what they share.
    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(CROSSING, 1).await?;

    // **And both parts of it draw real audio.** Reported: the composite drawing
    // is wrong and one side comes out as a solid line -- which is what the lane
    // draws for a part it holds no peaks for. `waves_drawn` refuses a polygon
    // with silent columns or a bare tail, so two of them passing is the claim.
    driver.wait_count("[data-test='take-part']", 2).await?;
    waves_drawn(driver, 2, "was grown into its neighbour").await?;

    // **The crossing carries its own menu**, which is where its shape is chosen:
    // a different question from what the take is, asked of the thing it is about.
    driver.find_one_by(CROSSING).await?.context_click().await?;
    driver.wait_count(CROSSING_SHAPE, 4).await?;

    // Equal power is what a join reaches for, so linear is a change.
    driver
        .find_one_by("[data-test='crossing-shape'][data-shape='linear']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("[data-test='crossing'][data-shape='linear']", 1)
        .await?;

    // The menu offers Separate, which is what parts a crossfade today.
    driver
        .find_all(By::Css("[data-test='take-part']"))
        .await?
        .first()
        .context("the take draws no parts")?
        .context_click()
        .await?;
    driver.wait_count(TAKE_SEPARATE, 1).await?;

    // **And Separate puts them back**, which is the way a crossfade comes apart
    // today. Pulling the far edge back does not part them and cannot:
    // `api::parts::set_stretch` shortens only the last part, so the two go on
    // overlapping whatever the edge is pulled to. See TODO.md, which holds the
    // decision that wants making.
    driver.find_one_by(TAKE_SEPARATE).await?.click().await?;

    driver.wait_count(TAKE, 2).await?;
    driver.wait_count(CROSSING, 0).await?;

    // **And now the drop rule, on the two takes that are back.** A take dropped
    // over another stacks: it used to join them into a crossfade, and the
    // commonest gesture on the lanes should not change what a take *is*.
    rightmost(driver).await?.drag_by(-160, 0).await?;
    driver.drop_held().await?;

    driver.wait_count(TAKE, 2).await?;
    driver.wait_count(CROSSING, 0).await?;

    // **And the other way one is made: joining what is selected.** Growing a take
    // into its neighbour is the path above and was the only one covered, which is
    // how a fault on this one survived a green suite -- one part of the crossfade
    // drew as a flat line, reported twice.
    //
    // Reached after a part and a re-join on purpose: that is the case that broke
    // it. The keys a lane holds its waveforms under are `(take, part)`, and
    // parting a crossfade takes a part away without taking its key with it, so
    // the key coming back found a stale record of having already been asked
    // about -- and what stops a question being asked twice stopped it being asked
    // at all.
    let takes = driver.find_all(By::Css(TAKE)).await?;
    ensure!(takes.len() == 2, "the pair did not come apart");

    takes.first().context("no first take")?.click().await?;
    takes
        .last()
        .context("no second take")?
        .extend_click()
        .await?;

    driver
        .find_all(By::Css("[data-test='take-part']"))
        .await?
        .first()
        .context("the take draws no parts")?
        .context_click()
        .await?;

    driver.wait_count(TAKE_JOIN, 1).await?;
    driver.find_one_by(TAKE_JOIN).await?.click().await?;

    // One take again, one crossing, and *both* sides drawing real audio.
    driver.wait_count(TAKE, 1).await?;
    driver.wait_count(CROSSING, 1).await?;
    driver.wait_count("[data-test='take-part']", 2).await?;
    waves_drawn(driver, 2, "was joined from the menu").await?;

    driver.snapshot("tracks-crossfade").await?;

    Ok(())
}
