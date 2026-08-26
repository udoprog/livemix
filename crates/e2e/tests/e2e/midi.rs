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

/// The peers tab, and what is on it before anybody has joined anything.
const SETTINGS_ENTRY: &str = "toolbar-settings";
const PEERS_TAB: &str = "[data-test='settings-tab-peers']";
const OWN_KEY: &str = "[data-test='peers-own-key']";
const PEER: &str = "[data-test='peer']";
const ADD_ADDRESS: &str = "[data-test='peer-add-address']";
const ADD_KEY: &str = "[data-test='peer-add-key']";
const ADD: &str = "[data-test='peer-add']";
const REMOVE: &str = "[data-test='peer-remove']";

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
    driver.find_one_by(PEERS_TAB).await?.click().await?;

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
        .wait_texts("[data-test='peer'] .form-label", ["stage-left:8140"])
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
    driver.find_one_by(PEERS_TAB).await?.click().await?;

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
