//! Joining a session shows that session, and nothing of the last one.

use e2e::prelude::*;

/// The settings row of the toolbar's windows menu, and the window it opens.
/// Settings is not part of the layout livemix ships, which is what makes it
/// worth opening: a session that has never been arranged cannot have it.
const SETTINGS_ENTRY: &str = "toolbar-settings";
const SETTINGS_WINDOW: &str = "[data-window='settings']";

/// The session picker, and the button in it that makes one.
const SESSION_SELECT: &str = "[data-test='session-select']";
const SESSION_ADD: &str = "[data-test='session-add']";

/// The window a new session opens to be named, which is the join having landed
/// on the surface rather than only in the model.
const SESSION_WINDOW: &str = "[data-window='session']";

/// The one mixer a session that has never been arranged comes up with.
const MIX_WINDOW: &str = "[data-window^='mix:']";

/// The name field in the session window, the button joined to it that gives the
/// name up, and the picker's own reading of the session being looked through.
const SESSION_NAME: &str = "[data-test='session-name']";
const SESSION_NAME_RESET: &str = "[data-test='session-name-reset']";
const SESSION_SELECT_NAME: &str = "[data-test='session-select'] .session-name";

/// Removing a session: the press that arms it and the one that means it, and
/// the line of the confirmation that says what the removal costs — which is what
/// makes it the shared menu rather than a row of buttons grown in place.
const SESSION_REMOVE: &str = "[data-test='session-remove']";
const SESSION_REMOVE_CONFIRM: &str = "[data-test='session-remove-confirm']";
const CONFIRM_COST: &str = "menu [data-test='confirm-cost']";

/// Every session on offer in the picker, and the two halves of one option: the
/// button that joins it, marked when it is the one being looked through.
const SESSION_OPTIONS: &str = ".session-option";
const SESSION_JOIN_CURRENT: &str = ".session-join.active";
const SESSION_JOIN_OTHER: &str = ".session-join:not(.active)";

/// The way into a session's settings from its row, the glyph on it, and the one
/// on the toolbar button. The glyphs are what the colouring is read off: an
/// `.icon` is a mask painted with `--icon-color`, so its computed
/// `background-color` is the colour it is actually drawn in.
const SESSION_CONFIGURE: &str = "[data-test='session-configure']";
const CONFIGURE_GLYPH: &str = "[data-test='session-configure'] .icon";
const SELECT_GLYPH: &str = "[data-test='session-select'] .icon.rectangle-stack";

/// Gives a session a colour. Rolled rather than typed because an
/// `<input type="color">` opens the operating system's picker, which WebDriver
/// cannot reach into; the roll also writes both halves of the style at once.
const COLOUR_ROLL: &str = "[data-window='session'] [data-test='colour-roll']";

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

/// One more panel the toolbar can put on a surface, so that a session can be
/// arranged into something no other session would arrive at by itself.
const INSPECTOR_ENTRY: &str = "toolbar-inspector";
const INSPECTOR_WINDOW: &str = "[data-window='inspector']";

/// The tabs the centre grows once there is more than one window taking turns in
/// it. A mixer asked for from the windows menu is numbered at random, so it is
/// the one thing on a surface that the arrangement livemix ships cannot name.
const MIX_CLOSE: &str = "[data-window^='mix:'] .window-btn[title='Close']";

/// The windows menu's run of mixers: the row leading into it, one row of it, the
/// press that hands one to another session, and what a session with no mixers
/// left says instead of a list.
const MIXERS_RUN: &str = "toolbar-mixers";
const MIXERS_OPEN: &str = "[data-test='mixers-open']";
const MIXERS_SEND: &str = "[data-test='mixers-send']";

/// The two verbs on one session's row of that run. Both are offered on every
/// session but the one being looked through, which is why a suite with two
/// sessions finds exactly one of each.
const COPY_HERE: &str = "[data-test='session-copy-here']";
const MOVE_HERE: &str = "[data-test='session-move-here']";

#[tracing::instrument(skip_all)]
pub async fn joining_a_session_puts_the_surface_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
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
}

/// Livemix names a session, so the browser that asks for one has nothing to put
/// in its model until it is told, which is the one case a report of a change
/// comes back to whoever caused it (`SharedState::notify_created`).
#[tracing::instrument(skip_all)]
pub async fn a_new_session_can_be_named_by_whoever_made_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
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
}

/// **A name is given up by the button joined to the field**, not by selecting
/// what is in it and deleting it.
#[tracing::instrument(skip_all)]
pub async fn a_name_is_given_up_by_the_button_beside_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 1).await?;
    driver.find_one_by(SESSION_ADD).await?.click().await?;
    driver.wait_count(SESSION_WINDOW, 1).await?;

    let name = driver.find_one_by(SESSION_NAME).await?;
    name.clear().await?;
    name.send_keys("Broadcast\u{e007}").await?;

    driver
        .wait_texts(SESSION_SELECT_NAME, ["Broadcast"])
        .await?;

    // The camera for it: what is being asked is that the button is *joined* to
    // the field, which no count of elements can say.
    driver.snapshot("session-name-reset").await?;

    driver
        .find_one_by(SESSION_NAME_RESET)
        .await?
        .click()
        .await?;

    // The picker is drawn from the model, so this is the request having landed
    // rather than the field having been blanked.
    driver.wait_texts(SESSION_SELECT_NAME, ["Unnamed"]).await?;

    ensure!(
        driver
            .find_one_by(SESSION_NAME)
            .await?
            .value()
            .await?
            .is_empty(),
        "the field is still holding the name that was given up"
    );

    Ok(())
}

/// The session already being looked through, pressed again in the picker,
/// leaves the surface exactly as it is.
#[tracing::instrument(skip_all)]
pub async fn rejoining_the_session_already_joined_leaves_the_surface_alone(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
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
}

/// What one session is showing is stored against that session, so going back to
/// it puts it back: the other half of `joining_a_session_puts_the_surface_back`,
/// which only says that the session being *left* goes.
#[tracing::instrument(skip_all)]
pub async fn a_session_comes_back_to_the_arrangement_it_was_left_in(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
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
}

/// A session that has been removed is gone from the picker it was removed in,
/// not only from everybody else's.
#[tracing::instrument(skip_all)]
pub async fn a_removed_session_leaves_the_picker_that_removed_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 1).await?;
    driver.find_one_by(SESSION_ADD).await?.click().await?;

    // Asking for a session joins it and opens it to be named, so the window
    // that removes it again is already up.
    driver.wait_count(SESSION_WINDOW, 1).await?;
    driver.wait_count(CONFIRM_COST, 0).await?;
    driver.find_one_by(SESSION_REMOVE).await?.click().await?;

    // A menu against the button that armed it, saying what the removal takes
    // with it — the same question every other removal asks, in the same shape.
    driver.wait_count(CONFIRM_COST, 1).await?;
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
}

/// What a mixer is called is stored against the session showing it, so a join
/// has to move it: the window that comes back is the same window, in the same
/// box, and only the row behind it has changed.
#[tracing::instrument(skip_all)]
pub async fn a_mixer_is_named_by_the_session_showing_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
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
}

/// The surface a join puts up is one that can still be worked: a window asked
/// for after the switch opens, and it is the *new* session that keeps it.
#[tracing::instrument(skip_all)]
pub async fn the_surface_a_join_puts_up_can_still_be_worked(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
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
}

/// Coming *back* to the default session, and then leaving it again.
#[tracing::instrument(skip_all)]
pub async fn a_session_is_left_and_come_back_to_in_both_directions(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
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
}

/// What a session was left showing survives being joined *through* the
/// arrangement livemix ships, which is a different question from
/// [`a_session_comes_back_to_the_arrangement_it_was_left_in`] and was answered
/// wrongly for as long as nothing on the surface was drawn from a stored row
/// that arrangement could not also name.
#[tracing::instrument(skip_all)]
pub async fn a_join_does_not_close_what_the_shipped_arrangement_cannot_name(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count(MIX_WINDOW, 1).await?;

    // The one livemix ships with goes, and one asked for takes its place: a
    // mixer from the toolbar is numbered at random, so what this session
    // shows now has nothing in common with what a join puts up on its way past.
    driver.find_one_by(MIX_CLOSE).await?.click().await?;
    driver.wait_count(MIX_WINDOW, 0).await?;
    driver.add_mixer().await?;
    driver.wait_count(MIX_WINDOW, 1).await?;

    driver.open_window(INSPECTOR_ENTRY).await?;
    driver.wait_count(INSPECTOR_WINDOW, 1).await?;

    // Somewhere else to be. Asking for a session joins it, so the surface goes
    // back to what livemix ships and this arrangement is left stored.
    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.find_one_by(SESSION_ADD).await?.click().await?;
    driver.wait_count(SESSION_WINDOW, 1).await?;
    driver.wait_count(INSPECTOR_WINDOW, 0).await?;

    // And back, which is the join this is about.
    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 2).await?;
    driver
        .find_one_by(SESSION_JOIN_OTHER)
        .await?
        .click()
        .await?;

    driver.wait_count(MIX_WINDOW, 1).await?;
    driver.wait_count(INSPECTOR_WINDOW, 1).await?;
    driver.wait_count(SESSION_WINDOW, 0).await?;

    Ok(())
}

/// Name the mixer the shipped arrangement puts up, and leave a second session
/// beside this one to send it to.
async fn a_named_mixer_and_somewhere_to_send_it(driver: &mut TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(EDIT_BAR, 1).await?;
    driver
        .find_one_by(MIX_NAME)
        .await?
        .send_keys("Alpha")
        .await?;
    driver.wait_texts(MIX_TITLE, ["Alpha"]).await?;

    // Asking for a session joins it, so this leaves the named mixer behind in
    // the session it was named in.
    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.find_one_by(SESSION_ADD).await?.click().await?;
    driver.wait_count(SESSION_WINDOW, 1).await?;
    driver.wait_texts(MIX_TITLE, ["Mixer"]).await?;

    // **And it is not here**, which is the premise both of these tests rest on:
    // a mixer is a row of the session it was made in and reaches only the
    // clients looking through that one, so this session sees its own and
    // nothing else. Without this, a copy that had quietly done nothing would
    // still find the name it was looking for at the other end.
    driver.open_windows_run(MIXERS_RUN).await?;
    driver.wait_texts(MIXERS_OPEN, ["Mixer"]).await?;
    driver.close_menu().await?;

    // And back to it, which is where the sending is done from.
    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 2).await?;
    driver
        .find_one_by(SESSION_JOIN_OTHER)
        .await?
        .click()
        .await?;

    driver.wait_texts(MIX_TITLE, ["Alpha"]).await?;
    Ok(())
}

/// Join the session this browser is *not* in, of the two there are.
async fn join_the_other_session(driver: &mut TestDriver) -> Result<()> {
    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 2).await?;
    driver
        .find_one_by(SESSION_JOIN_OTHER)
        .await?
        .click()
        .await?;

    Ok(())
}

/// **A mixer copied into another session is in both**, and the one it was
/// copied from is untouched.
#[tracing::instrument(skip_all)]
pub async fn a_mixer_is_copied_into_another_session(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    a_named_mixer_and_somewhere_to_send_it(driver).await?;

    driver.open_windows_run(MIXERS_RUN).await?;
    driver.wait_texts(MIXERS_OPEN, ["Alpha"]).await?;

    // Into the run of sessions, which offers every session but this one.
    driver.find_one_by(MIXERS_SEND).await?.click().await?;
    driver.wait_count(COPY_HERE, 1).await?;

    // The camera for it: a row offering two verbs is a layout, and what is being
    // asked of it — that the session is named once and the two presses are
    // beside it — is not something a count of elements can say.
    driver.snapshot("send-to-session").await?;

    driver.find_one_by(COPY_HERE).await?.click().await?;

    // **A copy leaves nothing on this session to look at** — what it wrote is in
    // a session this browser is not looking through — so the row it was pressed
    // on is the only thing that can say it happened.
    driver
        .wait_count("[data-test='session-copy-here'].btn-primary", 1)
        .await?;

    driver.close_menu().await?;

    // Still here, which is the whole difference between a copy and a move.
    driver.open_windows_run(MIXERS_RUN).await?;
    driver.wait_texts(MIXERS_OPEN, ["Alpha"]).await?;
    driver.close_menu().await?;

    // And there, beside the mixer that session came up with rather than instead
    // of it.
    join_the_other_session(driver).await?;
    driver.open_windows_run(MIXERS_RUN).await?;
    driver.wait_texts(MIXERS_OPEN, ["Mixer", "Alpha"]).await?;

    Ok(())
}

/// **A mixer moved into another session is no longer in this one**, and the
/// window drawing it goes with it.
#[tracing::instrument(skip_all)]
pub async fn a_mixer_is_moved_out_of_the_session_it_was_made_in(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    a_named_mixer_and_somewhere_to_send_it(driver).await?;

    driver.open_windows_run(MIXERS_RUN).await?;
    driver.wait_texts(MIXERS_OPEN, ["Alpha"]).await?;

    driver.find_one_by(MIXERS_SEND).await?.click().await?;
    driver.wait_count(MOVE_HERE, 1).await?;
    driver.find_one_by(MOVE_HERE).await?.click().await?;

    // Back on the run it was sent from, with nothing in it: the one mixer this
    // session had is somewhere else now.
    driver.wait_count(MIXERS_OPEN, 0).await?;
    driver.close_menu().await?;
    driver.wait_count(MIX_WINDOW, 0).await?;

    join_the_other_session(driver).await?;
    driver.open_windows_run(MIXERS_RUN).await?;
    driver.wait_texts(MIXERS_OPEN, ["Mixer", "Alpha"]).await?;

    Ok(())
}

/// A session's colour has to reach the words and the glyphs standing on it and
/// not only the ground behind them. Both halves of a row are drawn against the
/// session, so what the browser computed for each has to be the session's own
/// text colour rather than the one chosen against the panel.
#[tracing::instrument(skip_all)]
pub async fn a_session_wears_its_colour_down_to_its_glyphs(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 1).await?;
    driver.find_one_by(SESSION_CONFIGURE).await?.click().await?;
    driver.wait_count(SESSION_WINDOW, 1).await?;
    driver.find_one_by(COLOUR_ROLL).await?.click().await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 1).await?;

    let row = driver.find_one_by(SESSION_OPTIONS).await?;
    let chosen = driver.computed(&row, "", "--port-text-color").await?;

    // Without this the comparisons below hold trivially: a session with no
    // colour leaves both properties unsaid and everything inherits the panel.
    ensure!(
        !chosen.is_empty(),
        "the session was left with no text colour, so nothing here is a test"
    );

    let worn = driver.computed(&row, "", "color").await?;

    let name = driver.find_one_by(SESSION_JOIN_CURRENT).await?;
    let name_colour = driver.computed(&name, "", "color").await?;

    ensure!(
        name_colour == worn,
        "the session's name is drawn in {name_colour} where the session is {worn}"
    );

    let glyph = driver.find_one_by(CONFIGURE_GLYPH).await?;
    let glyph_colour = driver.computed(&glyph, "", "background-color").await?;

    ensure!(
        glyph_colour == worn,
        "the settings glyph is drawn in {glyph_colour} where the session is {worn}"
    );

    // The toolbar button is the other place a session is worn rather than named.
    let button = driver.find_one_by(SESSION_SELECT).await?;
    let button_colour = driver.computed(&button, "", "color").await?;

    let stack = driver.find_one_by(SELECT_GLYPH).await?;
    let stack_colour = driver.computed(&stack, "", "background-color").await?;

    ensure!(
        stack_colour == button_colour,
        "the picker's glyph is drawn in {stack_colour} where the picker is {button_colour}"
    );

    Ok(())
}
