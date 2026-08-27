//! The settings pages, and the shape the controls on them take.
//!
//! Nothing here asserts what a setting *does* — that is the mixer's business and
//! is tested where the mix is. What is worth holding is the shape: a setting
//! that is on or off is one button and it says which of the two it is, and a
//! setting with several named answers is one button saying which of *them* it
//! is, with the rest in the menu it opens.

use api::GraphConfig;
use e2e::prelude::*;

/// The settings row of the toolbar's windows menu, and the tabs that open
/// two of the pages.
const SETTINGS_ENTRY: &str = "toolbar-settings";

/// The analyzer page, its range row, and the field in that row's menu for a
/// depth none of the offered ones is.
const ANALYZER_TAB: &str = "[data-test='settings-tab-analyzer']";
const ANALYZER_RANGE: &str = "[data-test='analyzer-range']";
const ANALYZER_RANGE_CUSTOM: &str = "[data-test='analyzer-range-custom']";

/// How many depths are offered by name. Written out rather than read from
/// `rta::RANGE_CHOICES`, which is `pub(crate)` to the frontend: what a test
/// asserts is what the page shows, and a count taken from the code under test
/// would agree with it however wrong both were.
const RANGE_CHOICES: usize = 5;
const SOLO_TAB: &str = "[data-test='settings-tab-solo']";
const LAYOUT_TAB: &str = "[data-test='settings-tab-layout']";
const TRACKS_TAB: &str = "[data-test='settings-tab-tracks']";
/// Which stack livemix runs on and what its buffers are doing, which is one tab
/// because the second is only answerable once the first is. It was two.
const AUDIO_TAB: &str = "[data-test='settings-tab-audio']";

/// The backend chooser, and the line under the buffer section's heading which
/// says which backend that section is describing.
const CLOCK_BACKEND: &str = "[data-test='setting-clock-backend']";
const CLOCK_SAID: &str = "[data-test='clock-said']";

/// The buffer size as a form row: the button showing what is wanted, the sizes
/// behind it, and the field for one that is not among them.
const CLOCK_SIZE: &str = "[data-test='clock-size']";
const CLOCK_SIZE_CUSTOM: &str = "[data-test='clock-size-custom']";
const CLOCK_OPTIONS: &str = ".clock-options .menu-option";
const CLOCK_ENFORCE: &str = "[data-test='clock-enforce']";

/// The sample rate, which is the same shape one row down: the answer, the list
/// behind it, and a field for one the list does not have.
const CLOCK_RATE: &str = "[data-test='clock-wanted-rate']";
const CLOCK_RATE_CUSTOM: &str = "[data-test='clock-rate-custom']";
const SELECT_OPTION: &str = "[data-test='select-option']";

/// Two of the settings that used to be a pair of buttons apiece.
const EXCLUSIVE: &str = "[data-test='solo-exclusive']";
const RETURN: &str = "[data-test='tracks-return']";

/// A tap point as a form row: the one button that says where the tap is, and
/// the four points behind it. Named on the page rather than in the menu, since
/// the whole claim is that the menu is not on the page until it is asked for.
const SOLO_TAP: &str = "[data-test='solo-tap']";
const CONFIG_METER: &str = "[data-test='config-meter']";
const TAP_POINTS: &str = ".form-toggle-choice";
const TAP_POINT_ACTIVE: &str = ".form-toggle-choice.active";
const TAP_POINT_OTHER: &str = ".form-toggle-choice:not(.active)";

/// The mixer's Edit toggle and what it reveals, for the one test here that
/// needs a strip to open an edit window on.
const MIX_EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIP: &str = "strip[data-target-type='port']";

/// The note about there being no monitor, which `e2e::run` produces by
/// construction: livemix is started `without_audio`, so no output port is one.
const NO_MONITORS: &str = "[data-test='solo-no-monitors']";
const NO_MONITORS_MARK: &str = "[data-test='solo-no-monitors'] .form-help";

/// **A note says what happened; the paragraph is behind the mark.**
///
/// These lines are read by somebody who has just found out that a control did
/// not do what they asked, and what they want first is which of the things went
/// wrong. The why they want once. Stated in the page, every one of them was a
/// paragraph standing above the controls it is about whether or not anybody was
/// in trouble — the longest ran to three hundred and forty-seven characters.
///
/// What is asserted is the split rather than the wording: that the line is a
/// line, and that the rest of it is reachable and is not in the page.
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
    driver.find_one_by(SOLO_TAB).await?.click().await?;

    driver.wait_count(NO_MONITORS, 1).await?;

    let text = driver.find_one_by(NO_MONITORS).await?.text().await?;

    ensure!(
        text.len() <= LINE,
        "the note runs to {} characters in the page: {text}",
        text.len()
    );

    // And the half that was taken out of the page is still somewhere: the mark
    // is what a reader who wants it reaches for.
    driver.wait_count(NO_MONITORS_MARK, 1).await?;

    Ok(())
}

/// A setting that is on or off is **one** control, not a run of two agreeing to
/// disagree, and the one control says which state it is in.
///
/// Worth a test because the failure is silent in the way this frontend's are: a
/// switch that draws the same whichever way it is set still looks like a
/// settings page, and there is nothing on screen that says the press did
/// anything. The state read back is `aria-pressed`, which is what an assistive
/// technology reads as well — a control whose state is only a colour is one
/// neither this nor a screen reader can ask about.
#[tracing::instrument(skip_all)]
pub async fn a_binary_setting_is_one_button_that_says_its_state(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(SOLO_TAB).await?.click().await?;

    // One control for the setting, not two.
    driver.wait_count(EXCLUSIVE, 1).await?;

    let before = driver.find_one_by(EXCLUSIVE).await?.pressed().await?;

    driver.press_nth(EXCLUSIVE, 0).await?;

    // The state, read off the very control that was pressed. This is the
    // assertion worth making here rather than anywhere else: the server
    // never reports a change back to the browser that made it, so the local
    // write is the only record this switch has of where it was left.
    driver
        .wait_until("the switch to say it has changed state", async || {
            Ok(driver.find_one_by(EXCLUSIVE).await?.pressed().await? != before)
        })
        .await?;

    // And it is still the one control afterwards.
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
    driver.find_one_by(TRACKS_TAB).await?.click().await?;

    driver.wait_count(RETURN, 1).await?;

    let class = driver.find_one_by(RETURN).await?.attr("class").await?;

    ensure!(
        class.split_whitespace().any(|name| name == "form-switch"),
        "the tracks page draws a control of its own rather than the shared \
             switch: {class:?}"
    );

    Ok(())
}

/// A buffer size that is not one of the offered ones is **typed**, and typing it
/// both sets it and puts the menu away.
///
/// The list is powers of two because that is what most devices and applications
/// think in, and a real buffer size need not be one: a WASAPI endpoint counts in
/// multiples of a fundamental that is very often 480, and a graph will take
/// anything inside its limits. So the set is nearly closed, and a nearly closed
/// set gets a field under its answers.
///
/// Worth a browser test rather than a unit one because the whole claim is about
/// a gesture: the field is *in* the menu, and committing it has to do what
/// picking a row does. A field that set the size and left the menu standing would
/// read as the press not having landed.
#[tracing::instrument(skip_all)]
pub async fn a_buffer_size_that_is_not_offered_is_typed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(AUDIO_TAB).await?.click().await?;

    // The size is one button showing the answer, not a run of ten.
    driver.wait_count(CLOCK_SIZE, 1).await?;
    driver.find_one_by(CLOCK_SIZE).await?.click().await?;

    // Auto and the offered sizes, all behind the one button. Waited for rather
    // than counted: a menu that has not rendered yet counts zero, and a count is
    // a snapshot of a page that is still moving.
    driver
        .wait_count(CLOCK_OPTIONS, 1 + GraphConfig::CHOICES.len())
        .await?;

    // A size no power of two reaches, so nothing here can pass by coincidence.
    let field = driver.find_one_by(CLOCK_SIZE_CUSTOM).await?;
    field.clear().await?;
    field.send_keys("300\u{e007}").await?;

    // Committing is picking: the menu goes down with it.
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
///
/// The same shape the buffer size and the sample rate already take, which is
/// what this asserts by pressing it the same way.
#[tracing::instrument(skip_all)]
pub async fn an_analyzer_range_that_is_not_offered_is_typed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(ANALYZER_TAB).await?.click().await?;

    // One button showing the answer, with the rest behind it.
    driver.wait_count(ANALYZER_RANGE, 1).await?;
    driver.find_one_by(ANALYZER_RANGE).await?.click().await?;
    driver.wait_count(SELECT_OPTION, RANGE_CHOICES).await?;

    // A depth none of the five reaches, so nothing here can pass by
    // coincidence.
    let field = driver.find_one_by(ANALYZER_RANGE_CUSTOM).await?;
    field.clear().await?;
    field.send_keys("66\u{e007}").await?;

    // Committing is picking: the menu goes down with it.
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
///
/// `clock.force-rate` was read and drawn as "Forced rate" for as long as this
/// page has existed, and nothing anywhere could write it: the page reported a
/// setting it had no way to produce. Both families are on the list because they
/// are not interchangeable — a machine running one while its material is the
/// other resamples everything, which is what choosing deliberately is for — so
/// the test asserts a member of each rather than a count.
#[tracing::instrument(skip_all)]
pub async fn the_sample_rate_is_a_setting(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(AUDIO_TAB).await?.click().await?;

    driver.wait_count(CLOCK_RATE, 1).await?;
    driver.find_one_by(CLOCK_RATE).await?.click().await?;

    // Auto and every offered rate. Waited for, so what is read below is a menu
    // that has finished rendering rather than one that is part way there.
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

    // A rate no listed one reaches, and a real one: 37800 is what a CD-ROM XA
    // disc runs at, so it is neither family and not an absurd number either.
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
///
/// They were two tabs, on the argument that a choice which reframes a page
/// cannot be a row buried at the bottom of it. It cannot — and the answer is to
/// read the two together, because what a buffer size *is* depends entirely on
/// which stack is running, and a reader who arrived at the buffers without the
/// choice had a page that had changed its own words underneath them.
///
/// The suite runs with no audio thread, which is the third of the three states
/// and the one worth holding here: nothing has reported, so the section is drawn
/// in the graph's words and has to admit that rather than let them be taken for
/// an answer.
#[tracing::instrument(skip_all)]
pub async fn the_backend_and_its_buffers_are_one_page(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;

    // One tab, and the two it replaced are gone rather than left as aliases for
    // it: a rail with a page on it twice is one nobody can navigate.
    driver.wait_count(AUDIO_TAB, 1).await?;

    for gone in [
        "[data-test='settings-tab-backend']",
        "[data-test='settings-tab-graph']",
    ] {
        driver.wait_count(gone, 0).await?;
    }

    driver.find_one_by(AUDIO_TAB).await?.click().await?;

    // Which stack runs, and — under it, on the same page — what its buffers are
    // doing. The size is the section's first control, so finding it is finding
    // that the section is there at all.
    driver.wait_count(CLOCK_BACKEND, 1).await?;
    driver.wait_count(CLOCK_SIZE, 1).await?;

    let said = driver.find_one_by(CLOCK_SAID).await?.text().await?;

    ensure!(
        !said.is_empty() && said.contains("backend"),
        "the buffer section opens with {said:?}, which does not say what it is \
         describing"
    );

    // **The size is settable whether or not anything is running.** It is a
    // setting being stored for whatever runs next, and greying it out because
    // nothing has reported would be answering a question nobody has asked.
    ensure!(
        driver.find_one_by(CLOCK_SIZE).await?.enabled().await?,
        "the buffer size is dead while no backend has reported"
    );

    // And so is the switch that holds it: a graph is what livemix ships
    // expecting, and enforcement is what imposes the size once a daemon allows
    // it.
    ensure!(
        driver.find_one_by(CLOCK_ENFORCE).await?.enabled().await?,
        "the enforce switch is dead on the page livemix ships expecting"
    );

    Ok(())
}

/// A setting with several named answers is **one** button saying which of them
/// it is, and the rest are behind it.
///
/// The run of four was the shape before, and the argument against it is the room
/// it takes rather than what it says: three of the four are always wrong, they
/// stand in a form whose other rows are one control each, and the column ends up
/// as wide as the longest point's name whether or not anybody is choosing. So
/// the form row answers with the answer, exactly as the strip's own tap does,
/// and this is that button with its text — a strip's rail is one control wide
/// and a form's control column is not.
#[tracing::instrument(skip_all)]
pub async fn a_tap_point_is_one_button_with_the_points_behind_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(SOLO_TAB).await?.click().await?;

    // One control for the setting, and the points are not on the page.
    driver.wait_count(SOLO_TAP, 1).await?;
    driver.wait_count(TAP_POINTS, 0).await?;

    // What it reads now, taken off the button rather than off the model:
    // the button saying where the tap is without being pressed is the whole
    // of what makes one button enough.
    let before = driver.find_one_by(SOLO_TAP).await?.text().await?;

    ensure!(
        !before.is_empty(),
        "the tap button names no point at all: {before:?}"
    );

    // The four, with the one it is at lit.
    driver.find_one_by(SOLO_TAP).await?.click().await?;
    driver.wait_count(TAP_POINTS, 4).await?;
    driver.wait_count(TAP_POINT_ACTIVE, 1).await?;

    // Choosing another closes the menu behind it and moves the button.
    driver.press_nth(TAP_POINT_OTHER, 0).await?;
    driver.wait_count(TAP_POINTS, 0).await?;

    driver
        .wait_until("the tap button to name the point just chosen", async || {
            Ok(driver.find_one_by(SOLO_TAP).await?.text().await? != before)
        })
        .await?;

    // And it is still the one control afterwards.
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

    // A port to have a meter, and the cog on its strip to set it from.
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

    let before = driver.find_one_by(CONFIG_METER).await?.text().await?;

    driver.find_one_by(CONFIG_METER).await?.click().await?;
    driver.wait_count(TAP_POINTS, 4).await?;
    driver.wait_count(TAP_POINT_ACTIVE, 1).await?;

    driver.press_nth(TAP_POINT_OTHER, 0).await?;
    driver.wait_count(TAP_POINTS, 0).await?;

    driver
        .wait_until("the meter's tap button to name the new point", async || {
            Ok(driver.find_one_by(CONFIG_METER).await?.text().await? != before)
        })
        .await?;

    // **And the channel layout in the same window is the same widget.** It was
    // the last closed choice drawn as a run of its answers — two buttons of
    // which one is always wrong — which is what a `Switch` is for only when one
    // answer is the *absence* of the other, and stereo is not the lack of mono.
    const LAYOUT: &str = "[data-test='kind']";

    driver.wait_count(LAYOUT, 1).await?;

    let layout = driver.find_one_by(LAYOUT).await?.text().await?;
    ensure!(!layout.is_empty(), "the layout button names no answer");

    driver.choose("kind", "stereo").await?;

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
const METERS_TAB: &str = "[data-test='settings-tab-meters']";
/// The one button each of those rows answers with, and the list behind it.
const HEADROOM: &str = "[data-test='meters-headroom']";
const SILENCE: &str = "[data-test='meters-silence']";

/// Every meters row, which is the same widget the tap point above them is.
const METER_CHOOSERS: &str = "[data-test^='setting-meters-'] .btn.value-select";

/// The answers a chooser puts in the menu it opens, and the one it is at.
const OPTIONS: &str = "[data-test='select-option']";
const OPTION_ACTIVE: &str = "[data-test='select-option'].active";
const OPTION_OTHER: &str = "[data-test='select-option']:not(.active)";

/// Any meter on the mixer behind the settings window. What is read off it is the
/// property the stylesheet cuts its ladder at.
const METER: &str = ".meter";

/// **The levels a meter is read against are settings, and every meter follows
/// them.**
///
/// The warning threshold was an `-18.0` written into three files — the ladder's
/// colours, the peak readout's bands, and the analyzer's own ramp — each true of
/// the default and of nothing else, and the floor was the bottom of the fader's
/// travel. What this asserts is the end of that: a press on the settings page
/// moves the stops the meters are actually drawn with.
///
/// What each threshold *means* is unit-tested (`meter::tests`), because the
/// browser suite runs livemix without audio and so never sees a bar move at all.
/// This is the wiring: settings page, stored row, context, every meter.
#[tracing::instrument(skip_all)]
pub async fn the_levels_a_meter_is_read_against_are_settings(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Read off a meter that is already on screen, before the window covering it
    // is opened: the mixer's own, which is what the setting is about.
    driver
        .wait_until("a meter to read", async || {
            Ok(!driver.find_all(By::Css(METER)).await?.is_empty())
        })
        .await?;

    let before = warn_stop(driver).await?;

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(METERS_TAB).await?.click().await?;

    // **Every row on this page answers with its answer**, the way the tap point
    // does: one button, and the list behind it. Five of them, and not one is a
    // run of every answer standing on the page.
    driver.wait_count(METER_CHOOSERS, 5).await?;
    driver.wait_count(OPTIONS, 0).await?;
    driver.snapshot("meters-page").await?;

    choose(driver, HEADROOM).await?;

    driver
        .wait_until("the meters to be banded at the new headroom", async || {
            Ok(warn_stop(driver).await? != before)
        })
        .await?;

    // And the floor, which cuts the same ladder from the other end.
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
///
/// The whole gesture the shape is about: the page carries the answer, the list
/// is what a press asks for, and taking one from it puts the list away again.
async fn choose(driver: &TestDriver, button: &str) -> Result<()> {
    let before = driver.find_one_by(button).await?.text().await?;

    driver.find_one_by(button).await?.click().await?;

    // The answers, with the one it is at marked — which is what makes the list
    // a reading as well as a choice.
    driver.wait_count(OPTION_ACTIVE, 1).await?;
    driver.snapshot("meters-menu").await?;

    driver.press_nth(OPTION_OTHER, 0).await?;

    // Taking one puts the list away: the button is about to say the answer, and
    // a list left standing over it is the same fact said twice.
    driver.wait_count(OPTIONS, 0).await?;

    driver
        .wait_until("the button to name what was just chosen", async || {
            Ok(driver.find_one_by(button).await?.text().await? != before)
        })
        .await
}

/// Where the ladder turns amber, as the meter itself carries it.
///
/// The custom property rather than a colour: it is what `components::Meter`
/// works the threshold out to and what the stylesheet cuts the gradient at, so
/// it is the one place the setting and the drawing meet.
async fn warn_stop(driver: &TestDriver) -> Result<String> {
    // Whichever is first: a stereo strip has one meter per channel and they are
    // all banded alike, which is the point of the setting being one setting.
    let Some(meter) = driver.find_all(By::Css(METER)).await?.into_iter().next() else {
        bail!("no meter to read a headroom off");
    };

    meter.attr("style").await
}

/// **A menu answers Escape, and the arrows walk it.**
///
/// A menu is put up by pressing a button and that button keeps focus, so nothing
/// inside one has any: what listens is the *document*, which is the same
/// argument the plugin editor's own listener makes. It matters more than it did
/// — every closed choice in the application is a menu since
/// `components::Select`, where the answers used to be a run of buttons standing
/// in the form — and until now the only way out of one was to click, which is a
/// long way to go to be rid of something opened by accident.
///
/// Asserted on a `Select`, whose rows are buttons. A strip's menu is a run of
/// `Block`s, which are `<block>` elements with an `onclick`: not focusable, so
/// the arrows have nothing to move between there. That is a gap of its own and
/// is written down as one.
#[tracing::instrument(skip_all)]
pub async fn a_menu_answers_the_keyboard(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    const MENU: &str = ".context-menu";
    const ROWS: &str = ".context-menu [data-test='select-option']";

    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(SOLO_TAB).await?.click().await?;

    // The solo page's tap point: one button showing the answer, with the four of
    // them behind it.
    driver.wait_count(MENU, 0).await?;
    driver.press_nth(SOLO_TAP, 0).await?;
    driver.wait_count(MENU, 1).await?;

    let rows = driver.find_all(By::Css(ROWS)).await?;
    ensure!(rows.len() > 1, "a menu with one row cannot be walked");

    // What it opened showing, to compare against once it has been walked and
    // given up on.
    let showing = driver.find_all_texts(TAP_POINT_ACTIVE).await?;
    ensure!(showing.len() == 1, "the menu lit {} answers", showing.len());

    // Down lands on the first row, and again on the second — so what is focused
    // moves rather than merely being set.
    driver.press_key(Key::Down).await?;
    let first = driver.focused_choice().await?;

    driver.press_key(Key::Down).await?;
    let second = driver.focused_choice().await?;

    ensure!(
        first.is_some() && first != second,
        "the arrows did not walk the menu: {first:?} then {second:?}"
    );

    // And Up comes back, which is what makes it a walk rather than two ways of
    // reaching the top.
    driver.press_key(Key::Up).await?;
    ensure!(
        driver.focused_choice().await? == first,
        "up did not undo down"
    );

    // Escape puts it away.
    driver.press_key(Key::Escape).await?;
    driver.wait_count(MENU, 0).await?;

    // And nothing was chosen on the way out: the answer is the one it opened
    // showing. A key that closed a menu by pressing whatever it had walked to
    // would be a setting changed by giving up on changing it.
    driver.press_nth(SOLO_TAP, 0).await?;
    driver.wait_count(MENU, 1).await?;
    driver
        .wait_texts(TAP_POINT_ACTIVE, [showing[0].as_str()])
        .await?;

    Ok(())
}

/// **The desk can be read in daylight, and which desk it is is the session's.**
///
/// The palette is custom properties emitted twice (`style/_theme.scss`), and all
/// the application does is mark the root element — so what is asserted here is
/// the mark *and* a colour that actually moved. The mark alone would pass with a
/// stylesheet that had never been given a second palette.
///
/// It starts from the shipped desk (`desk`) for the sake of the snapshot alone:
/// what a palette looks like is not a question a mixer with nothing on it can
/// answer.
#[tracing::instrument(skip_all)]
pub async fn the_desk_can_be_read_in_daylight(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const THEME: &str = "[data-test='theme']";
    const LIGHT: &str = "[data-choice='light']";
    const DARK: &str = "[data-choice='dark']";

    driver.wait_page("page-mix").await?;
    driver.open_window("toolbar-settings").await?;
    driver.press_nth(LAYOUT_TAB, 0).await?;

    // The desk livemix ships as is the *absence* of the mark, so that a page
    // whose settings have not arrived is already the desk it ships with rather
    // than a flash of the other one.
    let root = driver.find_one_by("html").await?;
    ensure!(
        root.attr("data-theme").await.unwrap_or_default().is_empty(),
        "the shipped desk is marked as something"
    );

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

    // The camera for the palette. Nothing is compared — see the note on
    // `snapshot` — but this is where a question about how either desk *looks*
    // gets answered, so the call is left standing rather than added and taken
    // out again.
    driver.snapshot("desk-in-daylight").await?;

    // Stored, not merely applied: it is a session-scoped row like the layout.
    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver
        .wait_until("the light desk to come back", async || {
            let root = driver.find_one_by("html").await?;
            Ok(root.attr("data-theme").await.unwrap_or_default() == "light")
        })
        .await?;

    // And put back, which is the same row written the other way.
    driver.open_window("toolbar-settings").await?;
    driver.press_nth(LAYOUT_TAB, 0).await?;
    driver.press_nth(THEME, 0).await?;
    driver.press_nth(DARK, 0).await?;

    driver
        .wait_until("the shipped desk to come back unmarked", async || {
            let root = driver.find_one_by("html").await?;
            Ok(root.attr("data-theme").await.unwrap_or_default().is_empty())
        })
        .await?;

    Ok(())
}

/// **Neither desk is one flat sheet.**
///
/// The five grounds a surface is built from — the workspace, a panel, a recess
/// cut into one, a control standing on one, and a thing put up in front of the
/// work — were derived by walking one ladder in the theme's own direction. That
/// is exactly the thing which cannot be derived: on a light desk *up and down are
/// the same direction*, so the ladder walked from one end and a recess came out
/// brighter than the panel it was cut into. A docked titlebar, a meter's well,
/// the settings rail's bar and every menu were all a shade of white on white, and
/// the desk read as one sheet of paper with writing on it.
///
/// **What is asserted is each thing against what it *stands on*, and not all five
/// against each other.** Two grounds far apart on the desk are free to be the
/// same colour — on the light desk a control on a panel and a menu over one are
/// both white, and never meet. What may not happen is a thing being the colour of
/// the very surface it is drawn on, which is what every one of these pairs is.
#[tracing::instrument(skip_all)]
pub async fn neither_desk_is_one_flat_sheet(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    // Read off elements rather than off the custom properties, because what is
    // being asked is whether the desk is legible and not whether the tokens
    // differ: a token nothing draws with is a token that can differ all it likes.
    const WORKSPACE: &str = ".workspace-row";
    const PANEL: &str = ".window-panel";
    const TITLEBAR: &str = ".window-title";
    const CONTROL: &str = "strip [data-test='strip-menu']";
    const MENU: &str = ".context-menu";
    const MENU_ROW: &str = ".context-menu block.config";

    /// The first thing matching, which for a desk full of strips is as good as
    /// any: they are all drawn by the one component.
    async fn ground(driver: &mut TestDriver, name: &'static str) -> Result<String> {
        let all = driver.find_all(By::Css(name.to_owned())).await?;

        let Some(first) = all.first() else {
            bail!("nothing on the desk matches {name}");
        };

        Ok(first.css("background-color").await?)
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

        // The menu is the one surface here that is not on screen until something
        // asks for it, and the row inside it is the pair that matters: a menu
        // over a panel is held up by its shadow as well, where a row on a menu
        // has only its own ground to stand on.
        driver.press_nth(CONTROL, 0).await?;
        driver.wait_count(MENU, 1).await?;

        stands_clear(driver, desk, PANEL, MENU).await?;
        stands_clear(driver, desk, MENU, MENU_ROW).await?;

        driver.close_menu().await?;
        Ok(())
    }

    driver.wait_page("page-mix").await?;
    legible(driver, "dark").await?;

    driver.open_window("toolbar-settings").await?;
    driver.press_nth(LAYOUT_TAB, 0).await?;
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
const SERVER_TAB: &str = "[data-test='settings-tab-server']";
const SATELLITE: &str = "[data-test='server-satellite']";
const SERVER_APPLY: &str = "[data-test='server-apply']";

/// **A satellite is a setting, and it waits for a restart like the address
/// does.**
///
/// What it changes is what somebody opening this machine is *shown* — the
/// wiring rather than a mixer — and that cannot be true of a server already
/// running, for the same reason the address it is reached at cannot: the page
/// asking for it is connected through what it would change. So the press stores
/// and the page says plainly that it is waiting, which is the half this asserts.
///
/// The other half is `DecodedLayout::shipped`, which is what a browser opening a
/// satellite gets. Asserting *that* here would mean restarting the server under
/// the suite into a mode with no mixer in it, and every test after it would be
/// looking at a different desk.
#[tracing::instrument(skip_all)]
pub async fn a_satellite_is_stored_and_waits_for_a_restart(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(SERVER_TAB).await?.click().await?;

    // Nothing is pending on a machine nobody has changed, which is what makes
    // the press below mean something.
    driver.wait_count(SERVER_APPLY, 0).await?;
    wait_pressed(driver, false).await?;

    driver.find_one_by(SATELLITE).await?.click().await?;

    // Stored, said back, and waiting: this server is running as a mixer and the
    // row now says otherwise.
    wait_pressed(driver, true).await?;
    driver.wait_count(SERVER_APPLY, 1).await?;

    // And pressed again it is back to what is in force, so there is nothing left
    // to apply — the page compares against how the server *started* rather than
    // remembering that something was touched.
    driver.find_one_by(SATELLITE).await?.click().await?;
    wait_pressed(driver, false).await?;
    driver.wait_count(SERVER_APPLY, 0).await?;

    Ok(())
}

/// Wait until the satellite press reads as pressed, or not.
///
/// By the attribute rather than by the class, for the reason every other test
/// here reaches for one: a class is a stylesheet's business and this is a state.
async fn wait_pressed(driver: &TestDriver, expected: bool) -> Result<()> {
    driver
        .wait_until(
            format_args!("the satellite press to read {expected}"),
            async || {
                let button = driver.find_one_by(SATELLITE).await?;
                Ok(button.attr("aria-pressed").await? == expected.to_string())
            },
        )
        .await
}

/// **What the settings pages look like in the dock they actually live in.**
///
/// A settings window opens into the right-hand dock, which is a fraction of the
/// workspace wide — and every page in it was laid out at a width nobody sees it
/// at. This is the layout question asked by looking, which is the only way it
/// can be asked: the suite was green while a device's row read `ur`.
///
/// Snapshots rather than assertions, for the reason `TestDriver::snapshot` is a
/// no-op without `E2E_SHOTS`: what is wrong with a panel is a thing somebody
/// looks at, and a test that could assert it would be asserting a pixel.
#[tracing::instrument(skip_all)]
pub async fn every_settings_page_is_read_in_a_dock(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.open_window(SETTINGS_ENTRY).await?;

    // The MIDI page with a device on it, since an empty page says nothing about
    // how a row of controls fits: the graph fixture offers one and this names
    // it, exactly as the MIDI test does.
    driver
        .find_one_by("[data-test='settings-tab-midi']")
        .await?
        .click()
        .await?;

    // Two presses, not one: adding a device is a menu now rather than a run of
    // buttons with one per offer, so the trigger opens it and the row inside it
    // names the device. The keyboard is the second offer, which is what
    // `midi::a_bridged_keyboard_is_offered_by_its_own_name` presses too -- one
    // gesture written the same way in both places, since a second way to say it
    // is how two tests come to disagree about what the page does.
    driver
        .find_one_by("[data-test='midi-device-add']")
        .await?
        .click()
        .await?;

    driver
        .press_nth("[data-test='midi-device-add-row']", 1)
        .await?;

    driver.wait_count("[data-test='midi-device']", 1).await?;
    driver.snapshot("dock-midi").await?;

    for (tab, name) in [
        ("[data-test='settings-tab-audio']", "dock-audio"),
        ("[data-test='settings-tab-network']", "dock-network"),
        ("[data-test='settings-tab-tracks']", "dock-tracks"),
        ("[data-test='settings-tab-meters']", "dock-meters"),
    ] {
        driver.find_one_by(tab).await?.click().await?;
        driver.snapshot(name).await?;
    }

    Ok(())
}
