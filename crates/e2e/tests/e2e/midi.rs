//! The window that lists what a control surface moves.
//!
//! **What is not here is a mapping.** Making one takes a message from a device
//! in the Surface role, and a suite that drives a real livemix has no MIDI
//! hardware to send one — see `livemix::audio::control::deliver_surfaces`, which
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
const MIDI_EMPTY: &str = "[data-test='midi-table'] .data-empty";

/// The two rows of the control menu this window is reached from.
const CONTROL_LEARN: &str = "[data-test='control-midi-learn']";
const CONTROL_MAPPINGS: &str = "[data-test='control-midi-mappings']";

/// A control drawn as waiting for a surface to move. By the attribute rather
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
