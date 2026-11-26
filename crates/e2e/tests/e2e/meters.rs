//! What a meter says, as opposed to where it stands.

use crate::settings::APPEARANCE_PAGE;
use e2e::prelude::*;

/// The mixer's Edit toggle, and the press that makes a port while unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";

/// The signal a new port carries, offered on a right-click over Add. A MIDI
/// channel is something you make rather than something the shipped desk has, so
/// this press is the only way a browser reaches one at all.
const ADD_MIDI: &str = "[data-test='add-signal-midi']";

/// Every port strip, which is what a press of Add is waited for.
const PORT_STRIPS: &str = "strip[data-target-type='port']";

/// The column of readings above the meters, which every strip has one of.
const READOUTS: &str = "strip[data-target-type='port'] [data-test='readouts']";

/// The bars on those strips, by the mapping each reads its level through.
/// `.meter` rather than a hook of its own: it already selects these, and a
/// second way to name one thing is how two selectors come to disagree.
const STRIP_BARS: &str = "strip[data-target-type='port'] meters .livemix-meter";
const STRIP_MIDI_BARS: &str =
    "strip[data-target-type='port'] meters .livemix-meter[data-midi='true']";
const STRIP_AUDIO_BARS: &str =
    "strip[data-target-type='port'] meters .livemix-meter[data-midi='false']";

/// The routing matrix. **Two shapes of meter, and which one depends on the
/// axis**: `side_line` draws a band that is not `vertical`, so the sources down
/// the side carry `line-meter`; `column_line` draws a vertical one, so the
/// destinations across the top carry `.meter`. A selector written for one finds
/// nothing on the other.
const MATRIX: &str = "[data-test='routing-matrix']";
/// **A channel's own band, which is what this is about.** A controller draws a
/// pair of MIDI bands on its line as well (`controllers::ControllerMeters`), and
/// those are a different reading: what a *controller* is saying and being told,
/// rather than what a channel carries. Excluded by where they sit rather than
/// by a mark of their own, since the pair is already inside its own element.
const SIDE_BARS: &str =
    "[data-test='routing-matrix'] line-meter:not([data-test='controller-meters'] *)";
const SIDE_MIDI_BARS: &str = "[data-test='routing-matrix'] line-meter[data-midi='true']:not([data-test='controller-meters'] *)";

/// Unlock the controller, make one audio input and one MIDI input, and lock it
/// again.
async fn add_both(driver: &mut TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;

    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 2).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// **A MIDI channel is metered as MIDI, and an audio channel beside it is not.**
#[tracing::instrument(skip_all)]
pub async fn a_midi_channel_is_metered_as_midi_and_an_audio_one_is_not(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_both(driver).await?;

    driver.wait_count(STRIP_BARS, 3).await?;
    driver.wait_count(STRIP_MIDI_BARS, 1).await?;
    driver.wait_count(STRIP_AUDIO_BARS, 2).await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn fixed_meter_colors_survive_theme_changes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_both(driver).await?;
    driver.wait_count(STRIP_AUDIO_BARS, 2).await?;
    driver.wait_count(STRIP_MIDI_BARS, 1).await?;
    driver.open_window("toolbar-settings").await?;
    driver.choose("settings-tab", APPEARANCE_PAGE).await?;
    let mut previous = None;

    for theme in ["light", "dark"] {
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;
        let audio = driver.find_all(By::Css(STRIP_AUDIO_BARS)).await?;
        for bar in audio {
            for (name, hex) in [
                ("under", "#7aff61"),
                ("warn", "#ffbe74"),
                ("over", "#ff3030"),
            ] {
                ensure!(
                    driver
                        .computed(&bar, "", &format!("--meter-{name}-color"))
                        .await?
                        .trim()
                        == hex
                );
            }
            let gradient = driver
                .computed(&bar, "::before", "background-image")
                .await?;
            ensure!(gradient.contains("linear-gradient"));
            for color in [
                "rgb(122, 255, 97)",
                "rgb(255, 190, 116)",
                "rgb(255, 48, 48)",
            ] {
                ensure!(
                    gradient.contains(color),
                    "{theme}: missing {color} in {gradient}"
                );
            }
            if let Some(previous) = previous.as_ref() {
                ensure!(&gradient == previous, "theme changed the fixed meter ramp");
            }
            previous = Some(gradient);
        }
        let midi = driver.find_one_by(STRIP_MIDI_BARS).await?;
        let gradient = driver
            .computed(&midi, "::before", "background-image")
            .await?;
        ensure!(gradient.contains("rgb(255, 225, 74)"));
        ensure!(
            !gradient.contains("rgb(122, 255, 97)"),
            "MIDI must keep its own band"
        );
    }
    Ok(())
}

/// **The same channel is metered as MIDI in the routing matrix**, which is where
/// it was not.
#[tracing::instrument(skip_all)]
pub async fn a_midi_channel_is_metered_as_midi_in_the_matrix(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_both(driver).await?;

    driver.open_window("toolbar-routing").await?;
    driver.wait_count(MATRIX, 1).await?;

    let all = driver.find_all(By::Css(SIDE_BARS)).await?;
    let midi = driver.find_all(By::Css(SIDE_MIDI_BARS)).await?;

    assert_eq!(
        midi.len(),
        1,
        "the matrix drew {} bars down its side and {} of them said MIDI",
        all.len(),
        midi.len()
    );

    assert!(
        all.len() > midi.len(),
        "every bar down the side of the matrix was marked as MIDI"
    );

    Ok(())
}

/// **What a bar reads reaches the browser at all**, which is the half of a meter
/// nothing could see.
#[tracing::instrument(skip_all)]
pub async fn a_meter_publishes_its_reading_to_the_page(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_both(driver).await?;

    driver.wait_count(STRIP_BARS, 3).await?;

    for bar in driver.find_all(By::Css(STRIP_BARS)).await? {
        let level = bar.attr("data-level").await?;

        let percent = level
            .parse::<i32>()
            .with_context(|| format!("a bar published {level:?}, which is not a reading"))?;

        assert_eq!(
            percent, 0,
            "nothing is playing, so every bar should be at the bottom"
        );
    }

    let peak_selector = "strip[data-target-type='port'] [data-test='peak']";
    driver.wait_count(peak_selector, 1).await?;
    let peak = driver.find_one_by(peak_selector).await?;
    assert_eq!(peak.text().await?.trim(), "-∞");
    let position = driver.find_one_by(STRIP_POSITION).await?;
    assert_eq!(
        driver.computed(&peak, "", "background-color").await?,
        driver.computed(&position, "", "background-color").await?,
        "silence uses the neutral reading plate, not a signal color"
    );
    driver
        .wait_count(
            &format!("{peak_selector}.livemix-under, {peak_selector}.livemix-warn, {peak_selector}.livemix-over"),
            0,
        )
        .await?;

    Ok(())
}

/// The strip's own menu, which is where what a strip *is* is edited, and the
/// setting in the dialog behind it.
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const CONFIG_MIDI_ENABLED: &str = "[data-test='config-midi-enabled']";

/// The parts of an audio channel switching MIDI support on has no business
/// touching.
const STRIP_GAIN: &str = "strip[data-target-type='port'] [data-control$='/gain']";
const STRIP_SOLO: &str = "strip[data-target-type='port'] [data-control$='/solo']";
const STRIP_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";
const STRIP_POSITION: &str = "strip[data-target-type='port'] [data-test='position']";

/// A strip the desk considers a MIDI channel, which is what the setting must
/// not turn an audio one into.
const NOTE_STRIPS: &str = "strip[data-target-type='port'][data-signal='midi']";

/// **A channel told to carry MIDI draws the band with nothing playing into it**,
/// and carries audio exactly as it did before.
///
/// The two answers are independent - an audio layout, and a MIDI flag - and
/// there is no setting for the band beside them: a band is drawn because the
/// channel is set up to carry notes, not because notes are arriving. Nothing is
/// arriving here at all, and the band is there; it is still there after a
/// reload, because what it follows is stored with the channel.
#[tracing::instrument(skip_all)]
pub async fn a_channel_told_to_carry_midi_draws_the_band_with_nothing_playing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(STRIP_AUDIO_BARS, 2).await?;
    driver.wait_count(STRIP_MIDI_BARS, 0).await?;
    carries_audio(driver).await?;

    driver.snapshot("midi-meter-off").await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;

    driver.wait_count(CONFIG_MIDI_ENABLED, 1).await?;
    driver.press_nth(CONFIG_MIDI_ENABLED, 0).await?;
    driver
        .wait_count(&format!("{CONFIG_MIDI_ENABLED}[aria-pressed='true']"), 1)
        .await?;

    driver.wait_count(STRIP_MIDI_BARS, 1).await?;
    driver.wait_count(STRIP_AUDIO_BARS, 2).await?;

    driver.snapshot("midi-meter-enabled").await?;

    carries_audio(driver).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver.wait_count(STRIP_MIDI_BARS, 1).await?;
    driver.wait_count(STRIP_AUDIO_BARS, 2).await?;
    carries_audio(driver).await?;

    Ok(())
}

/// Everything an audio channel has that a MIDI one does not: a fader and the
/// reading above it, the solo beside the mute, and a chain to put a plugin in.
async fn carries_audio(driver: &mut TestDriver) -> Result<()> {
    driver.wait_count(STRIP_GAIN, 1).await?;
    driver.wait_count(STRIP_POSITION, 1).await?;
    driver.wait_count(STRIP_SOLO, 1).await?;
    driver.wait_count(STRIP_FX, 1).await?;
    driver.wait_count(NOTE_STRIPS, 0).await?;
    Ok(())
}

/// The two rows a channel of notes reads in place of a gain and a peak.
const MIDI_EVENT: &str = "strip[data-target-type='port'] [data-test='midi-event']";
const MIDI_AMOUNT: &str = "strip[data-target-type='port'] [data-test='midi-amount']";

/// **A channel of notes has a readouts column like every other strip**, and
/// what fills it is a reading of the last thing played rather than a spacer.
/// The column is what the rows under it stand on, so a strip without one drew
/// its meter and everything after it out of line with its neighbours.
///
/// A meter is written by the audio thread, which this test's default fixture
/// does not run - so what is checked here is the shape: the column is there,
/// it holds both rows, and it stands as tall as the gain and the peak it takes
/// the place of.
#[tracing::instrument(skip_all)]
pub async fn a_channel_of_notes_reads_what_was_played_where_a_fader_reads_its_level(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_both(driver).await?;

    driver.wait_count(READOUTS, 2).await?;
    driver.wait_count(STRIP_POSITION, 1).await?;
    driver.wait_count(MIDI_EVENT, 1).await?;
    driver.wait_count(MIDI_AMOUNT, 1).await?;

    driver.snapshot("midi-strip-readouts").await?;

    let columns = driver.find_all(By::Css(READOUTS)).await?;

    assert_eq!(columns.len(), 2, "one readouts column per strip");

    let audio = columns[0].rect().await?;
    let notes = columns[1].rect().await?;

    assert!(
        (audio.height - notes.height).abs() < 1.0,
        "the readings stand {} tall on an audio strip and {} on one of notes",
        audio.height,
        notes.height
    );

    for row in [MIDI_EVENT, MIDI_AMOUNT] {
        let read = driver.find_one_by(row).await?.text().await?;

        assert_eq!(
            read.trim(),
            "-",
            "a channel nobody has played read {read:?} on {row}"
        );
    }

    Ok(())
}

/// The mute of every port strip, and the analyzer press under it.
const STRIP_MUTES: &str = "strip[data-target-type='port'] [data-control$='/mute']";
const STRIP_ANALYZE: &str = "strip[data-target-type='port'] [data-control$='/analyze']";

/// **A channel of notes stands its rows where its neighbours stand theirs.**
/// Reported by the user: the mute and solo of a MIDI strip sat 38px below the
/// ones beside them.
///
/// The cause is not where it looks. The shipped layout is `Link, Taps, Chain,
/// Switches, Fader, Analyze` and **`Chain` is the row that grows**, so a row
/// missing *below* the switches is absorbed by the chain growing and pushes
/// them **down**. The missing row was the analyzer, dropped from a strip that
/// could not use it - which is exactly what greying instead of removing is
/// for.
#[tracing::instrument(skip_all)]
pub async fn a_channel_of_notes_stands_its_rows_where_its_neighbours_do(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_both(driver).await?;

    driver.wait_count(STRIP_MUTES, 2).await?;
    driver.wait_count(STRIP_ANALYZE, 2).await?;

    driver.snapshot("notes-strip-alignment").await?;

    let mutes = driver.find_all(By::Css(STRIP_MUTES)).await?;

    let audio = mutes[0].rect().await?;
    let notes = mutes[1].rect().await?;

    assert!(
        (audio.y - notes.y).abs() < 1.0,
        "the mute stands at {} on an audio strip and {} on one of notes",
        audio.y,
        notes.y
    );

    let presses = driver.find_all(By::Css(STRIP_ANALYZE)).await?;

    let audio = presses[0].rect().await?;
    let notes = presses[1].rect().await?;

    assert!(
        (audio.y - notes.y).abs() < 1.0,
        "the analyzer press stands at {} on an audio strip and {} on one of notes",
        audio.y,
        notes.y
    );

    Ok(())
}

/// The Input levels window, a row in it, the meter on that row, and the mark
/// it puts on a muted strip.
const LEVELS_WINDOW: &str = "[data-window='levels']";
const LEVELS_ROWS: &str = "[data-window='levels'] [data-test='levels-row']";
const LEVELS_METERS: &str = "[data-window='levels'] [data-test='levels-row'] line-meter";
const LEVELS_MUTED: &str = "[data-window='levels'] [data-test='levels-muted']";

/// **Input levels lists every strip with a meter of what arrives at it**: the
/// two inputs made here and the bus every desk starts with. It says which of
/// them is muted rather than dropping it.
#[tracing::instrument(skip_all)]
pub async fn input_levels_lists_every_strip_and_says_which_is_muted(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_both(driver).await?;

    driver.open_window("toolbar-levels").await?;
    driver.wait_count(LEVELS_WINDOW, 1).await?;
    driver.wait_count(LEVELS_ROWS, 3).await?;
    driver.wait_count(LEVELS_METERS, 3).await?;
    driver.wait_count(LEVELS_MUTED, 0).await?;

    driver.press_nth(STRIP_MUTES, 0).await?;
    driver.wait_count(LEVELS_MUTED, 1).await?;
    driver.wait_count(LEVELS_ROWS, 3).await?;
    driver.snapshot("input-levels").await?;

    driver.press_nth(STRIP_MUTES, 0).await?;
    driver.wait_count(LEVELS_MUTED, 0).await?;
    Ok(())
}

/// **Ticking a second meter tap draws a meter for each, and unticking it goes
/// back to the one.** The last tap left cannot be unticked.
#[tracing::instrument(skip_all)]
pub async fn ticking_two_meter_taps_draws_two_meters(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const METER_TAP: &str = "menu [data-test='meter-tap']";
    const TAPS: &str = "menu [role='menuitemcheckbox'][data-test='select-option']";
    const TICKED: &str =
        "menu [role='menuitemcheckbox'][data-test='select-option'][aria-checked='true']";
    const UNTICKED: &str =
        "menu [role='menuitemcheckbox'][data-test='select-option'][aria-checked='false']";
    const GROUPS: &str = "strip[data-target-type='port'] meters meter-tap";
    const FADER: &str = "strip[data-target-type='port'] fader";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(GROUPS, 0).await?;
    let single = driver
        .find_one_by(FADER)
        .await?
        .prop("offsetWidth")
        .await?
        .parse::<f64>()?;

    driver.context_press_nth(PORT_MENU, 0).await?;
    driver.press_nth(METER_TAP, 0).await?;
    driver.wait_count(TAPS, 4).await?;
    driver.wait_count(TICKED, 1).await?;
    driver
        .wait_count(&format!("{TICKED}[aria-disabled='true']"), 1)
        .await?;

    driver.press_nth(UNTICKED, 0).await?;
    driver.wait_count(TICKED, 2).await?;
    driver.wait_count(GROUPS, 2).await?;
    driver
        .wait_count(&format!("{GROUPS}[data-tap='pre']"), 1)
        .await?;
    driver
        .wait_count(&format!("{GROUPS}[data-tap='post-fx']"), 1)
        .await?;
    let both = driver
        .find_one_by(FADER)
        .await?
        .prop("offsetWidth")
        .await?
        .parse::<f64>()?;
    ensure!(
        (both - single).abs() < 1.0,
        "the fader shrinks with two taps: {both}px against {single}px"
    );

    driver.press_nth(TICKED, 0).await?;
    driver.wait_count(TICKED, 1).await?;
    driver.wait_count(GROUPS, 0).await?;
    driver.wait_count(STRIP_BARS, 2).await?;

    Ok(())
}
