//! Joining a session shows that session, and nothing of the last one.
//!
//! A session is a saved *view*: which windows are open, which strips are on
//! show. Everything it holds is announced behind the join, which means a setting
//! the new session never stored is announced by nothing at all, so joining is
//! what has to put the surface back to what livemix ships, and whatever the new
//! session does have lands on top of that a moment later.
//!
//! What broke it was one layer up. `SessionJoined` moved the session the app is
//! in, and the app declined to render on its own account, so the window manager
//! was never told it had changed session and went on showing the previous one's
//! windows. It was invisible for as long as a meter frame came along and
//! rendered the app for unrelated reasons, which is every desk with audio
//! running and no browser test.

use e2e::prelude::*;

/// The settings row of the status bar's windows menu, and the window it opens.
/// Settings is not part of the layout livemix ships, which is what makes it
/// worth opening: a session that has never been arranged cannot have it.
const SETTINGS_ENTRY: &str = "status-settings";
const SETTINGS_WINDOW: &str = "[data-window='settings']";

/// The session picker, and the button in it that makes one.
const SESSION_SELECT: &str = "[data-test='session-select']";
const SESSION_ADD: &str = "[data-test='session-add']";

/// The window a new session opens to be named, which is the join having landed
/// on the surface rather than only in the model.
const SESSION_WINDOW: &str = "[data-window='session']";

/// The one mixer a session that has never been arranged comes up with.
///
/// Named by prefix rather than in full: a mixer's identifier is drawn rather
/// than counted, so what a window is showing is not something a test can spell,
/// and what is being asserted is that a mixer is up, not which one.
const MIX_WINDOW: &str = "[data-window^='mix:']";

/// The name field in the session window, and the picker's own reading of the
/// session being looked through.
const SESSION_NAME: &str = "[data-test='session-name']";
const SESSION_SELECT_NAME: &str = "[data-test='session-select'] .session-name";

/// Removing a session: the press that arms it and the one that means it.
const SESSION_REMOVE: &str = "[data-test='session-remove']";
const SESSION_REMOVE_CONFIRM: &str = "[data-test='session-remove-confirm']";

/// Every session on offer in the picker, and the two halves of one option: the
/// button that joins it, marked when it is the one being looked through.
const SESSION_OPTIONS: &str = ".session-option";
const SESSION_JOIN_CURRENT: &str = ".session-join.active";
const SESSION_JOIN_OTHER: &str = ".session-join:not(.active)";

/// The mixer's Edit toggle and the row it reveals. Here because the lock is the
/// one thing about a mixer that a join has to say something about: it is not
/// stored, so nothing puts it back.
const EDIT: &str = "[data-test='mix-edit']";
const EDIT_BAR: &str = "mix-edit-bar";
const ADD_INPUT: &str = "[data-test='add-input']";

/// What a mixer is called, and where that shows. The name is a `mix[0x…]` row,
/// so it is the session's, which makes the titlebar the cheapest place to read
/// whether a session-scoped setting actually moved with the join.
const MIX_NAME: &str = "[data-test='mix-name']";
const MIX_TITLE: &str = "[data-window^='mix:'] .window-title-text";

/// One more panel the status bar can put on a surface, so that a session can be
/// arranged into something no other session would arrive at by itself.
const INSPECTOR_ENTRY: &str = "status-inspector";
const INSPECTOR_WINDOW: &str = "[data-window='inspector']";

#[tokio::test]
#[tracing::instrument]
async fn joining_a_session_puts_the_surface_back() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.wait_count(SETTINGS_WINDOW, 0).await?;

        // Arrange the session that is being left into something the one being
        // joined cannot have arrived at by itself.
        driver.open_window(SETTINGS_ENTRY).await?;
        driver.wait_count(SETTINGS_WINDOW, 1).await?;

        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.find_one_by(SESSION_ADD).await?.click().await?;

        // Asking for a session joins it and opens it to be named, so this is
        // the join reaching the surface at all.
        driver.wait_count(SESSION_WINDOW, 1).await?;

        // And a session nobody has arranged shows the layout livemix ships,
        // not whatever was up a moment ago. `data-page` is no use here: it is
        // written once and never taken back, so it would still read `page-mix`
        // from before the switch whatever happened to the surface.
        driver.wait_count(SETTINGS_WINDOW, 0).await?;
        driver.wait_count(MIX_WINDOW, 1).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// Livemix names a session, so the browser that asks for one has nothing to put
/// in its model until it is told, which is the one case a report of a change
/// comes back to whoever caused it (`SharedState::notify_created`).
///
/// Sessions were the one creation still reported attributed, so the requester
/// dropped it like any other change of its own: the picker went on offering the
/// sessions it already knew, and the window that opens to name the new one had
/// no session to draw and came up blank.
#[tokio::test]
#[tracing::instrument]
async fn a_new_session_can_be_named_by_whoever_made_it() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.wait_count(SESSION_OPTIONS, 1).await?;
        driver.find_one_by(SESSION_ADD).await?.click().await?;

        // The window opens aimed at the new session, and can only draw a form
        // for a session this browser has been told about.
        driver.wait_count(SESSION_WINDOW, 1).await?;
        let name = driver.find_one_by(SESSION_NAME).await?;

        ensure!(
            !name.value().await?.is_empty(),
            "the session window is showing no session at all"
        );

        // Renaming is an ordinary edit, so its report *is* attributed and is
        // dropped here: the name reaching every other browser and not this one
        // is the whole of the third bug in "Changing something from the
        // browser". The picker is where it shows, being drawn from the model
        // rather than from the field it was typed into.
        name.clear().await?;
        name.send_keys("Broadcast\u{e007}").await?;

        driver
            .wait_texts(SESSION_SELECT_NAME, ["Broadcast"])
            .await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// The session already being looked through, pressed again in the picker,
/// leaves the surface exactly as it is.
///
/// Two rules hold that up and this asks for both together, because losing
/// either one alone is not what the surface does about it: it simply comes
/// back to what livemix ships, with whatever was being worked on gone.
/// `Msg::JoinSession` does not ask for a join it is already in, and
/// `SessionJoined` treats one that does not move the session as a
/// *confirmation* rather than a change. The second is what a connect and every
/// reconnect land on: a join is what makes the surface appear at all, it is
/// answered some way behind the first render, and throwing the view away there
/// threw away whatever had been done in between. It did, and the mixer's own
/// suite is what found it: pressing the pencil the instant the surface was up
/// unpressed it a moment later, in a different subset of tests every run.
///
/// The port is what makes the last look here worth taking. It is named by the
/// server, so its arrival is a full round trip *sent after* the press, and the
/// socket is ordered: anything the press provoked has landed by the time the
/// strip is on screen.
#[tokio::test]
#[tracing::instrument]
async fn rejoining_the_session_already_joined_leaves_the_surface_alone() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.find_one_by(EDIT).await?.click().await?;
        driver.wait_count(EDIT_BAR, 1).await?;

        // The session already being looked through, pressed again.
        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.wait_count(SESSION_OPTIONS, 1).await?;
        driver
            .find_one_by(SESSION_JOIN_CURRENT)
            .await?
            .click()
            .await?;

        // Only offered while the surface is unlocked, so pressing it at all is
        // half the assertion.
        driver.find_one_by(ADD_INPUT).await?.click().await?;
        driver
            .wait_count("strip[data-target-type='port']", 1)
            .await?;

        // The port is here, so the join is too, and the surface is still
        // unlocked.
        driver.wait_count(EDIT_BAR, 1).await?;
        driver.wait_count(ADD_INPUT, 1).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// What one session is showing is stored against that session, so going back to
/// it puts it back: the other half of `joining_a_session_puts_the_surface_back`,
/// which only says that the session being *left* goes.
#[tokio::test]
#[tracing::instrument]
async fn a_session_comes_back_to_the_arrangement_it_was_left_in() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        // Arrange the default session into something a session nobody has
        // arranged cannot be mistaken for.
        driver.open_window(SETTINGS_ENTRY).await?;
        driver.wait_count(SETTINGS_WINDOW, 1).await?;

        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.find_one_by(SESSION_ADD).await?.click().await?;

        // The new session ships with what livemix ships with, so the settings
        // window is gone with the rest of the arrangement it was in.
        driver.wait_count(SESSION_WINDOW, 1).await?;
        driver.wait_count(SETTINGS_WINDOW, 0).await?;

        // Back to the one that was arranged. Two sessions now, so the one not
        // marked as current is the default.
        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.wait_count(SESSION_OPTIONS, 2).await?;
        driver
            .find_one_by(SESSION_JOIN_OTHER)
            .await?
            .click()
            .await?;

        // Its layout is stored against it, so it comes back with it, and the
        // window that was naming the new session goes, being no part of this
        // one.
        driver.wait_count(SETTINGS_WINDOW, 1).await?;
        driver.wait_count(SESSION_WINDOW, 0).await?;
        driver.wait_count(MIX_WINDOW, 1).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// A session that has been removed is gone from the picker it was removed in,
/// not only from everybody else's.
#[tokio::test]
#[tracing::instrument]
async fn a_removed_session_leaves_the_picker_that_removed_it() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.wait_count(SESSION_OPTIONS, 1).await?;
        driver.find_one_by(SESSION_ADD).await?.click().await?;

        // Asking for a session joins it and opens it to be named, so the window
        // that removes it again is already up.
        driver.wait_count(SESSION_WINDOW, 1).await?;
        driver.find_one_by(SESSION_REMOVE).await?.click().await?;
        driver
            .find_one_by(SESSION_REMOVE_CONFIRM)
            .await?
            .click()
            .await?;

        // Back to the default session, which is where the server puts whoever
        // was in the one that has gone, and the picker offers it alone.
        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.wait_count(SESSION_OPTIONS, 1).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// What a mixer is called is stored against the session showing it, so a join
/// has to move it: the window that comes back is the same window, in the same
/// box, and only the row behind it has changed.
#[tokio::test]
#[tracing::instrument]
async fn a_mixer_is_named_by_the_session_showing_it() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.wait_texts(MIX_TITLE, ["Mixer"]).await?;

        // Naming is an edit, so it is offered only while the surface is
        // unlocked.
        driver.find_one_by(EDIT).await?.click().await?;
        driver.wait_count(EDIT_BAR, 1).await?;
        driver
            .find_one_by(MIX_NAME)
            .await?
            .send_keys("Alpha")
            .await?;
        driver.wait_texts(MIX_TITLE, ["Alpha"]).await?;

        // A session nobody has arranged has no name for its mixer either.
        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.find_one_by(SESSION_ADD).await?.click().await?;
        driver.wait_count(SESSION_WINDOW, 1).await?;
        driver.wait_texts(MIX_TITLE, ["Mixer"]).await?;

        // And the one that was named comes back named.
        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.wait_count(SESSION_OPTIONS, 2).await?;
        driver
            .find_one_by(SESSION_JOIN_OTHER)
            .await?
            .click()
            .await?;

        driver.wait_texts(MIX_TITLE, ["Alpha"]).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// The surface a join puts up is one that can still be worked: a window asked
/// for after the switch opens, and it is the *new* session that keeps it.
#[tokio::test]
#[tracing::instrument]
async fn the_surface_a_join_puts_up_can_still_be_worked() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.find_one_by(SESSION_ADD).await?.click().await?;
        driver.wait_count(SESSION_WINDOW, 1).await?;

        // Asked for after the join rather than before it.
        driver.open_window(SETTINGS_ENTRY).await?;
        driver.wait_count(SETTINGS_WINDOW, 1).await?;

        // Unlocking a mixer that came up with the new session, which is the
        // other half of "still be worked": the lock is not stored, so this is
        // the window responding rather than a row being read.
        driver.find_one_by(EDIT).await?.click().await?;
        driver.wait_count(EDIT_BAR, 1).await?;
        driver.find_one_by(ADD_INPUT).await?.click().await?;
        driver
            .wait_count("strip[data-target-type='port']", 1)
            .await?;

        // And back to the default session, which never had the settings up.
        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.wait_count(SESSION_OPTIONS, 2).await?;
        driver
            .find_one_by(SESSION_JOIN_OTHER)
            .await?
            .click()
            .await?;

        driver.wait_count(SETTINGS_WINDOW, 0).await?;
        driver.wait_count(MIX_WINDOW, 1).await?;

        // The port is the desk's, not the session's, so it is still on the
        // mixer this join put up.
        driver
            .wait_count("strip[data-target-type='port']", 1)
            .await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// Coming *back* to the default session, and then leaving it again.
///
/// The default is a session like any other, and it is the switch worth asking
/// about: every browser starts in it, so it is the one with an arrangement to
/// lose, and it is the only one that is joined without ever having been made.
///
/// Both sides are arranged here, which is what the tests above do not do: the
/// session being left has rows of its own, so what is written on the way out and
/// what is read on the way in are both in play, in both directions.
///
/// One panel each, and they are different panels. Two would say less than it
/// looks: a window opens as a *tab* of the box already in its dock, so a second
/// panel in the same dock hides the first and `data-window` names only the one
/// in front.
#[tokio::test]
#[tracing::instrument]
async fn a_session_is_left_and_come_back_to_in_both_directions() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        // The default, arranged into something a session nobody has touched
        // cannot be mistaken for.
        driver.open_window(INSPECTOR_ENTRY).await?;
        driver.wait_count(INSPECTOR_WINDOW, 1).await?;

        // A session of its own. Asking for one opens it to be named, so it
        // arrives arranged differently without anything else being pressed.
        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.find_one_by(SESSION_ADD).await?.click().await?;
        driver.wait_count(SESSION_WINDOW, 1).await?;
        driver.wait_count(INSPECTOR_WINDOW, 0).await?;
        driver.wait_count(MIX_WINDOW, 1).await?;

        // Back to the default, which is the switch this is about.
        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.wait_count(SESSION_OPTIONS, 2).await?;
        driver
            .find_one_by(SESSION_JOIN_OTHER)
            .await?
            .click()
            .await?;

        driver.wait_count(INSPECTOR_WINDOW, 1).await?;
        driver.wait_count(SESSION_WINDOW, 0).await?;
        driver.wait_count(MIX_WINDOW, 1).await?;

        // And out to the custom one again, which must have kept what it was
        // left showing and picked up nothing on the way past.
        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.wait_count(SESSION_OPTIONS, 2).await?;
        driver
            .find_one_by(SESSION_JOIN_OTHER)
            .await?
            .click()
            .await?;

        driver.wait_count(SESSION_WINDOW, 1).await?;
        driver.wait_count(INSPECTOR_WINDOW, 0).await?;
        driver.wait_count(MIX_WINDOW, 1).await?;

        Ok(())
    })
    .await?;

    Ok(())
}
