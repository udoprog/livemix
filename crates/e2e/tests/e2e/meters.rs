//! What a meter says, as opposed to where it stands.
//!
//! **The suite could already find a meter and never ask what it said.** Ports
//! elsewhere in here count the bars on a strip, check a mono run is as wide as a
//! stereo pair, and check the run sits left of the fader — so a meter has always
//! been selectable. What nothing could see was the two things a meter *is*:
//! which mapping it reads its level through, and where its bar got to.
//!
//! That is not a hypothetical gap. A MIDI meter is drawn by three different
//! views, and the flag that makes it one was missing from two of them for as
//! long as those views existed. Every unit test passed the whole time, because
//! a unit test cannot see the page: the property was simply never passed, so
//! there was nothing on either side of the seam to disagree.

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

/// The bars on those strips, by the mapping each reads its level through.
/// `.meter` rather than a hook of its own: it already selects these, and a
/// second way to name one thing is how two selectors come to disagree.
const STRIP_BARS: &str = "strip[data-target-type='port'] meters .meter";
const STRIP_MIDI_BARS: &str = "strip[data-target-type='port'] meters .meter[data-midi='true']";
const STRIP_AUDIO_BARS: &str = "strip[data-target-type='port'] meters .meter[data-midi='false']";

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
const SIDE_MIDI_BARS: &str =
    "[data-test='routing-matrix'] line-meter[data-midi='true']:not([data-test='controller-meters'] *)";

/// Unlock the controller, make one audio input and one MIDI input, and lock it
/// again.
///
/// The MIDI one second, so that "the last strip added" and "the MIDI strip"
/// cannot be the same accident: an assertion that counts one of each would pass
/// on a page that had labelled every meter alike if there were only ever one.
async fn add_both(driver: &mut TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;

    // Right-click offers the signal; a plain press takes audio without asking.
    driver.find_one_by(ADD_INPUT).await?.context_click().await?;
    driver.wait_count(ADD_MIDI, 1).await?;
    driver.find_one_by(ADD_MIDI).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 2).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

/// **A MIDI channel is metered as MIDI, and an audio channel beside it is not.**
///
/// The two together rather than the MIDI one alone: what makes this a reading is
/// that the page tells them apart, and a page that had marked *every* meter as
/// MIDI would pass a test that only ever looked at the MIDI strip.
///
/// Both are mono, so each strip draws exactly one bar — which is what makes the
/// count assertable rather than a matter of how many channels a port happened to
/// be given.
#[tracing::instrument(skip_all)]
pub async fn a_midi_channel_is_metered_as_midi_and_an_audio_one_is_not(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_both(driver).await?;

    driver.wait_count(STRIP_BARS, 2).await?;
    driver.wait_count(STRIP_MIDI_BARS, 1).await?;
    driver.wait_count(STRIP_AUDIO_BARS, 1).await?;

    Ok(())
}

/// **The same channel is metered as MIDI in the routing matrix**, which is where
/// it was not.
///
/// A strip and a matrix row are two drawings of one channel, and this is the
/// pair that disagreed: the mixer strip passed the flag and the matrix had
/// nowhere to pass it to. Asserted through the matrix's own bars rather than by
/// counting every meter on the page, since the strips behind the window are
/// still on it and would answer the same selector.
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

    // **One, rather than a count of every bar down the side.** How many bands
    // the matrix draws is a fact about the shipped desk plus whatever this test
    // added, and an exact total breaks the next time either moves. What this is
    // about is the one channel: it is marked, and it is marked once.
    assert_eq!(
        midi.len(),
        1,
        "the matrix drew {} bars down its side and {} of them said MIDI",
        all.len(),
        midi.len()
    );

    // And the audio bands beside it are not marked, which is what makes the
    // line above a reading rather than a page that labelled everything alike.
    assert!(
        all.len() > midi.len(),
        "every bar down the side of the matrix was marked as MIDI"
    );

    Ok(())
}

/// **What a bar reads reaches the browser at all**, which is the half of a meter
/// nothing could see.
///
/// A modest assertion on purpose. The suite runs livemix `without_audio`, so
/// every level published is silence and every bar is where silence puts it —
/// which for an audio meter is the bottom, and for a MIDI meter is *also* the
/// bottom, since a velocity of zero is the one reading exempt from that meter's
/// floor. So what is provable here is that the reading is published, is a
/// number, and is the number silence should draw.
///
/// **Moving one is the other half of this item and needs a fixture that does not
/// exist.** A level is written by the audio thread into a lock-free cell, and a
/// session here has no audio thread — the same shape as the DSP panel's timings
/// and the graph, both of which had to be seeded before a browser could reach
/// them. Seeding this one is harder than either, because a meter is keyed by
/// `SampleTarget` and a desk port's id is `PortId::random()`: a fixture running
/// before the browser has pressed Add cannot name a port that does not exist
/// yet. That is a design question rather than a missing line, so it is left
/// stated rather than guessed at.
#[tracing::instrument(skip_all)]
pub async fn a_meter_publishes_its_reading_to_the_page(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    add_both(driver).await?;

    driver.wait_count(STRIP_BARS, 2).await?;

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

    Ok(())
}

/// The strip's own menu, which is where what a strip *is* is edited, and the
/// setting in the dialog behind it.
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const CONFIG_MIDI: &str = "[data-test='config-midi']";
const MIDI_ALWAYS: &str = "[data-test='select-option'][data-choice='on']";
const MIDI_OPTIONS: &str = "[data-test='select-option']";

/// **A channel can be told it carries MIDI**, and then it draws the band whether
/// or not anything livemix can see says so.
///
/// This is the whole reason the setting exists rather than a rule. Nothing that
/// is *routed* can put MIDI on an audio channel — the matrix will not join the
/// two signals, which
/// `routing::a_midi_source_and_an_audio_bus_do_not_join` is about — so a
/// channel played into by something livemix has no port for has no way to say
/// so except by being told.
///
/// **Beside and not instead**: the audio bar is still there afterwards, because
/// the strip has a level *and* is being played into. A setting that swapped one
/// reading for the other would be trading away the one that was already right.
///
/// Reloaded at the end for the reason `buses::a_strip_is_offered_to_the_desktop`
/// is: this is a keyed row rather than a column, and `Auto` is a written zero
/// rather than a missing one, so a strip told either thing has to still be
/// saying it after a restart.
#[tracing::instrument(skip_all)]
pub async fn a_channel_can_be_told_it_carries_midi(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // One audio input, and nothing else, so every count below is about it.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // An audio channel on auto, which is what every strip reads as until it is
    // told otherwise.
    driver.wait_count(STRIP_AUDIO_BARS, 1).await?;
    driver.wait_count(STRIP_MIDI_BARS, 0).await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;

    // Three answers behind one button, which is what every closed choice here
    // is. Counted before one is pressed so that a menu that had quietly lost an
    // answer is a failure rather than a press that misses.
    driver.find_one_by(CONFIG_MIDI).await?.click().await?;
    driver.wait_count(MIDI_OPTIONS, 3).await?;
    driver.find_one_by(MIDI_ALWAYS).await?.click().await?;

    // Told, so it draws one -- and keeps the level it already had.
    driver.wait_count(STRIP_MIDI_BARS, 1).await?;
    driver.wait_count(STRIP_AUDIO_BARS, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    // And it is still saying it. A setting that lived only on the page that set
    // it would pass every line above.
    driver.wait_count(STRIP_MIDI_BARS, 1).await?;
    driver.wait_count(STRIP_AUDIO_BARS, 1).await?;

    Ok(())
}
