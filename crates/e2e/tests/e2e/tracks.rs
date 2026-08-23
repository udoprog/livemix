//! The tracks window, and the settings that decide what a take is placed
//! against.
//!
//! Nothing here records anything: `e2e::run` starts livemix `without_audio`, so
//! there is no graph to capture from. What can be asked of it is everything
//! about the ruler, which is drawn from settings rather than from audio.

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
///
/// The stops are the ones worth reaching for; a run of them with no way past it
/// is a setting that only works for the material somebody happened to think of.
/// They were a run of six standing open in a menu that is already three sections
/// tall, which is the shape `components::Select` exists to replace: all but one
/// of them is always wrong, and the one question anybody opens the menu for was
/// the longest thing in it.
///
/// What is asserted is the *stops*, not the field: a number typed into a field
/// that never reaches the setting looks exactly like a field that works, and the
/// stops are lit from the stored grid. So an interval typed here lighting the
/// stop that means the same thing is the round trip through the model.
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
///
/// A half each is right on a strip, where every button is a glyph. It is wrong
/// here: the name is as long as it is and the glyph beside it is a square
/// whatever happens, so an equal share clipped "Main out" into half a menu while
/// the caret next to it sat in four times the room it needed.
///
/// Measured rather than eyeballed because it fails *quietly*: both buttons are
/// there, both work, and the only thing wrong is that one of them cannot be
/// read.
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
    // A `.menu-list` is a flex column, so a block standing alone in one is a
    // flex item and shrinks — and a menu with a `max-height` squashes whatever
    // will give on its way to scrolling. Import was two thirds the height of the
    // buttons around it, which is a control quietly the wrong shape rather than
    // one that is missing, so it is measured rather than looked at.
    let mut heights = Vec::new();

    for block in driver.find_all(By::Css(".context-menu block")).await? {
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

/// Make a lane, and bring a 16-bit mono WAV onto it.
///
/// **The only way a take exists in a browser test.** `e2e::run` starts livemix
/// `without_audio`, so there is no graph to capture from and nothing to record —
/// which makes importing both the thing under test and the way everything else
/// about a take is reached.
async fn import_take(driver: &mut e2e::TestDriver, session: &e2e::Session) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // A channel, and the arm that makes a lane for it.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(STRIP_RECORD, 0).await?;

    driver.open_window(TRACKS_ENTRY).await?;
    driver.wait_count(LANE_HEAD, 1).await?;

    let wav = session.write_wav("import.wav", 44_100, 44_100)?;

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
///
/// Sixteen-bit mono at 44.1 kHz is deliberately none of livemix's own defaults —
/// it records 32-bit float at the graph's rate — so every one of the three
/// fields is read from the file rather than assumed. That is the whole of what
/// an import has to get right: the bytes are stored untouched, and the row
/// beside them is the only description there is.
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
///
/// Both were one dimmed line of prose with a middle dot in it, which read as a
/// caption rather than as the two facts it is — and the filename, the one thing
/// there somebody wants to take away, was the least legible part of the menu.
///
/// The count is worth its own field because it is what you need before removing
/// a take: with company, a removal is a row going away; alone, it takes the
/// audio with it.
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
///
/// There is more than one on screen — the toolbar's and the tracks window's
/// head are the same component in two places — and they are drawn from one
/// model, so a test that accepted either would be one that could not see them
/// disagree. Which is exactly the failure this is here for.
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
///
/// End is the far end of the *material* rather than of the view, so it means the
/// same thing whatever the timeline is zoomed to — which is why it is asked of
/// the takes and not of the ruler.
///
/// The reading is asserted rather than the model, because the two disagreeing is
/// the bug that came with this: the seek generation moved on the server before
/// the position did, so a browser watching the generation settled on a frame
/// that still said where the playhead had been. It jumped, snapped back, and
/// jumped again.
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
///
/// Asserted on the geometry rather than on the markup: what makes a pair read as
/// a pair is that they sit side by side and share an edge, and a test that
/// looked for a class would go on passing if they were stacked again in a
/// container that happened to keep it.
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
///
/// Every part of it follows from somewhere else — the rate is the graph's, the
/// width is that of the strip being tapped, and everything livemix captures is
/// float — so there is nothing to set, and the whole point of having it on
/// screen beside a take's is that the two can be compared.
///
/// Read as a run of three rather than three fields, because that is what makes
/// them line up: what is asserted is that the *same* component drew both.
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
///
/// A lane takes every take on it with it, and the last take on a recording takes
/// the audio — which is the one thing in this model that cannot be made again.
/// So the bin arms a question, and the question says what it costs rather than
/// asking whether you are sure: sure is something the presser already decided.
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
///
/// The button on a lane head used to press the *tapped strip's* mute, on the
/// argument that a lane plays back into one and a second mute would be a second
/// answer to one question. It is a different question wearing the same word:
/// silencing a channel takes what is live on it away with the takes, where
/// silencing a lane is about which of the takes you are listening to. So the
/// assertion that matters here is the negative one — the channel is left alone.
///
/// And a take carries its own, because a lane holds a stack of them and one
/// being in the way of another is the ordinary reason to reach for a mute at
/// all. Both say so where they are drawn, since neither is visible in a fader:
/// a muted take is not read from the disk, and nothing else on the surface
/// would say that its waveform is a picture of audio going nowhere.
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
///
/// A grid of even seconds says where things are; a grid of beats says where they
/// *belong*, and somebody working to one is counting bars rather than seconds —
/// so the clock alone was the one reading on the bar in the wrong unit for the
/// work being done. Beside the time and not instead of it: a take is still at a
/// moment on a disk, and the two answer different questions.
///
/// The second half is the way in. What a take lands on was reachable only from
/// the tracks window's own head, which on the toolbar's copy of the transport is
/// in another window that may not even be open — and the reading is exactly
/// where a hand is when the question comes up. Both readings answer the
/// right-click, because they are two halves of one thing.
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
///
/// A lane is about one channel, and what tells one channel from the next on a
/// mixer is its band — so a menu naming three of them in words alone asked the
/// reader to match names against a surface that does not go by names. The
/// swatch is the same one the windows menu and the control menu draw.
///
/// *Plays* is the half that had two things wrong with it. It said **Back where
/// it is recorded**, which is the answer to a question the reader did not ask —
/// what they are asking is which channel, and the lane knows. It says the
/// channel now, with a glyph to say it is following the tap rather than pointed
/// somewhere itself.
///
/// And the two stand together: the format used to be wedged between them, which
/// split one pair of rows into two halves with a fact in the middle.
#[tracing::instrument(skip_all)]
pub async fn a_lane_names_its_channel_in_the_channels_colour(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SOURCE: &str = "[data-test='lane-menu-source']";
    const FEED: &str = "[data-test='lane-menu-feed']";
    const SWATCH: &str = "[data-test='swatch']";
    const HINTS: &str = ".context-menu .form-hint";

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
///
/// Reordering a column of lanes and reordering a run of strips are the same
/// gesture, so they are the same gesture: the head is the handle *and* the
/// target — a lane's timeline is where takes are worked, and a drop there would
/// be a second meaning for a press that already has one — and what a carry looks
/// like is the mixer's own pair of marks. The lane being carried is dimmed so
/// the column keeps its shape, and the lane whose place it would take is lit.
///
/// The drag is **dispatched rather than performed** (`TestDriver::drag_onto`),
/// for the reason a wheel is: HTML5 drag-and-drop has no WebDriver input source.
/// Everything above the browser's own delivery is real.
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
///
/// The zoom is continuous and stays that way: the wheel moves the view by a
/// proportion per notch, which is what a zoom actually is, and a run of buttons
/// would be a list of places you are allowed to stand — which is what it used to
/// be. What a menu adds is the ability to *ask* for a span by name, since
/// spinning from a take to a set is a dozen notches and a look at the reading
/// each time.
///
/// Asked for by right-clicking the reading, the same gesture the toolbar's clock
/// answers with the grid: the thing on screen the question is about is the thing
/// you point at.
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
///
/// A `Closure` handed to `addEventListener` or to a `ResizeObserver` is a
/// function the browser goes on holding. Dropping it detaches *nothing* — what
/// it does is make the next call a panic, *closure invoked recursively or after
/// being dropped*, out of a resize or a keystroke, with nothing on screen to say
/// which component had gone.
///
/// The tracks window is what showed it: it owns a `SizeWatch` and never
/// disconnected it, and it is opened and closed as often as anything in the
/// application. `SizeWatch` takes itself off on `Drop` now, so no owner has to
/// remember.
///
/// Asserted by **listening**, because a panic in a callback is not a rendering
/// difference: nothing on the page changes, and the only evidence is what the
/// page threw. See `TestDriver::watch_for_errors` for why that has to be
/// injected rather than added from here.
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
