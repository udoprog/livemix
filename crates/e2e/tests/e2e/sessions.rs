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

/// Removing a session: the window's File menu, the press inside it that arms
/// the removal, the one that means it, and the line of the confirmation that
/// says what the removal costs — which is what makes it the shared menu rather
/// than a row of buttons grown in place.
const SESSION_FILE: &str = "[data-test='session-file']";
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
/// `icon` is a mask painted with `--icon-color`, so its computed
/// `background-color` is the colour it is actually drawn in.
const SESSION_CONFIGURE: &str = "[data-test='session-configure']";
const CONFIGURE_GLYPH: &str = "[data-test='session-configure'] icon";
const SELECT_GLYPH: &str = "[data-test='session-select'] icon[name='rectangle-stack']";

/// The same button, but read off a row that is not the session being looked
/// through -- the one way to open the session window on a subject other than
/// the one this client has joined.
const SESSION_CONFIGURE_OTHER: &str =
    ".session-option:not(.active) [data-test='session-configure']";

/// The session window's own raw-settings square, offered only when the
/// window's subject is the session this client has joined -- `RawTarget::Session`
/// resolves against the join, not against whichever session the window happens
/// to be showing.
const SESSION_RELATED_RAW: &str = "[data-test='session-related-raw']";

/// Gives a session a colour. The trigger stands in the settings window; the
/// roll is in the popover it opens, which is drawn into the body rather than
/// under the window. Rolled rather than typed because an `<input type="color">`
/// opens the operating system's picker, which WebDriver cannot reach into; the
/// roll also writes both halves of the style at once.
const COLOUR_SELECT: &str = "[data-window='session'] [data-test='colour-select']";
const COLOUR_ROLL: &str = "menu [data-test='colour-roll']";

/// The mixer's Edit toggle and the empty slot it reveals. Here because the lock
/// is the one thing about a mixer that a join has to say something about: it is
/// not stored, so nothing puts it back.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";

/// What a mixer is called, and where that shows. The name is a `mix[0x…]` row,
/// so it is the session's, which makes the titlebar the cheapest place to read
/// whether a session-scoped setting actually moved with the join.
const MIX_NAME: &str = "[data-test='mix-name']";
const MIX_TITLE: &str = "[data-window^='mix:'] .window-title-text";

/// Naming a mixer happens in its settings window now, reached through the cog
/// in the mixer window's titlebar.
const MIX_SETTINGS: &str = "[data-test='mix-settings']";
const MIX_SETTINGS_WINDOW: &str = "[data-window^='mix-settings:']";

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

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.wait_count(SETTINGS_WINDOW, 1).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.find_one_by(SESSION_ADD).await?.click().await?;

    driver.wait_count(SESSION_WINDOW, 1).await?;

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

    driver.wait_count(SESSION_WINDOW, 1).await?;
    let name = driver.find_one_by(SESSION_NAME).await?;

    ensure!(
        !name.value().await?.is_empty(),
        "the session window is showing no session at all"
    );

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

    driver.snapshot("session-name-reset").await?;

    driver
        .find_one_by(SESSION_NAME_RESET)
        .await?
        .click()
        .await?;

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
    driver.wait_count(ADD_INPUT, 1).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 1).await?;
    driver
        .find_one_by(SESSION_JOIN_CURRENT)
        .await?
        .click()
        .await?;

    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;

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

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.wait_count(SETTINGS_WINDOW, 1).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.find_one_by(SESSION_ADD).await?.click().await?;

    driver.wait_count(SESSION_WINDOW, 1).await?;
    driver.wait_count(SETTINGS_WINDOW, 0).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 2).await?;
    driver
        .find_one_by(SESSION_JOIN_OTHER)
        .await?
        .click()
        .await?;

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

    driver.wait_count(SESSION_WINDOW, 1).await?;
    driver.wait_count(CONFIRM_COST, 0).await?;
    driver.wait_count(SESSION_REMOVE, 0).await?;
    driver.find_one_by(SESSION_FILE).await?.click().await?;
    driver.snapshot("session-file-menu").await?;
    driver.find_one_by(SESSION_REMOVE).await?.click().await?;

    driver.wait_count(CONFIRM_COST, 1).await?;
    driver
        .find_one_by(SESSION_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;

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

    driver.press_nth(MIX_SETTINGS, 0).await?;
    driver.wait_count(MIX_SETTINGS_WINDOW, 1).await?;
    driver
        .find_one_by(MIX_NAME)
        .await?
        .send_keys("Alpha")
        .await?;
    driver.wait_texts(MIX_TITLE, ["Alpha"]).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.find_one_by(SESSION_ADD).await?.click().await?;
    driver.wait_count(SESSION_WINDOW, 1).await?;
    driver.wait_texts(MIX_TITLE, ["Mixer"]).await?;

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

    driver.open_window(SETTINGS_ENTRY).await?;
    driver.wait_count(SETTINGS_WINDOW, 1).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(ADD_INPUT, 1).await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 2).await?;
    driver
        .find_one_by(SESSION_JOIN_OTHER)
        .await?
        .click()
        .await?;

    driver.wait_count(SETTINGS_WINDOW, 0).await?;
    driver.wait_count(MIX_WINDOW, 1).await?;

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

    driver.open_window(INSPECTOR_ENTRY).await?;
    driver.wait_count(INSPECTOR_WINDOW, 1).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.find_one_by(SESSION_ADD).await?.click().await?;
    driver.wait_count(SESSION_WINDOW, 1).await?;
    driver.wait_count(INSPECTOR_WINDOW, 0).await?;
    driver.wait_count(MIX_WINDOW, 1).await?;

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

    driver.find_one_by(MIX_CLOSE).await?.click().await?;
    driver.wait_count(MIX_WINDOW, 0).await?;
    driver.add_mixer().await?;
    driver.wait_count(MIX_WINDOW, 1).await?;

    driver.open_window(INSPECTOR_ENTRY).await?;
    driver.wait_count(INSPECTOR_WINDOW, 1).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.find_one_by(SESSION_ADD).await?.click().await?;
    driver.wait_count(SESSION_WINDOW, 1).await?;
    driver.wait_count(INSPECTOR_WINDOW, 0).await?;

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

    driver.press_nth(MIX_SETTINGS, 0).await?;
    driver.wait_count(MIX_SETTINGS_WINDOW, 1).await?;
    driver
        .find_one_by(MIX_NAME)
        .await?
        .send_keys("Alpha")
        .await?;
    driver.wait_texts(MIX_TITLE, ["Alpha"]).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.find_one_by(SESSION_ADD).await?.click().await?;
    driver.wait_count(SESSION_WINDOW, 1).await?;
    driver.wait_texts(MIX_TITLE, ["Mixer"]).await?;

    driver.open_windows_run(MIXERS_RUN).await?;
    driver.wait_texts(MIXERS_OPEN, ["Mixer"]).await?;
    driver.close_menu().await?;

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

    driver.find_one_by(MIXERS_SEND).await?.click().await?;
    driver.wait_count(COPY_HERE, 1).await?;

    driver.snapshot("send-to-session").await?;

    driver.find_one_by(COPY_HERE).await?.click().await?;

    driver
        .wait_count("[data-test='session-copy-here'].btn-primary", 1)
        .await?;

    driver.close_menu().await?;

    driver.open_windows_run(MIXERS_RUN).await?;
    driver.wait_texts(MIXERS_OPEN, ["Alpha"]).await?;
    driver.close_menu().await?;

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
    driver.find_one_by(COLOUR_SELECT).await?.click().await?;
    driver.find_one_by(COLOUR_ROLL).await?.click().await?;
    driver.close_menu().await?;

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

/// **A session window opened on a row that is not the one joined offers no
/// raw square.** `SESSION_CONFIGURE` works on any row in the picker, joined
/// or not, and the session window is a singleton that just re-aims to
/// whatever row was pressed -- so aiming it at a session other than the one
/// this client is in is one click away. `RawTarget::Session` resolves
/// server-side against the join, not against the window's own subject, so
/// pressing the square in that state would show a different session's
/// stored settings than the one on screen. The square must come and go with
/// the aim: present while the window shows the joined session, gone the
/// moment it is re-aimed at the other one.
#[tracing::instrument(skip_all)]
pub async fn a_session_that_is_not_joined_offers_no_raw_square(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 1).await?;
    driver.find_one_by(SESSION_CONFIGURE).await?.click().await?;
    driver.wait_count(SESSION_WINDOW, 1).await?;

    let name = driver.find_one_by(SESSION_NAME).await?;
    name.clear().await?;
    name.send_keys("First\u{e007}").await?;
    driver.wait_texts(SESSION_SELECT_NAME, ["First"]).await?;

    driver.wait_count(SESSION_RELATED_RAW, 1).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 1).await?;
    driver.find_one_by(SESSION_ADD).await?.click().await?;
    driver.wait_count(SESSION_WINDOW, 1).await?;

    let name = driver.find_one_by(SESSION_NAME).await?;
    name.clear().await?;
    name.send_keys("Second\u{e007}").await?;
    driver.wait_texts(SESSION_SELECT_NAME, ["Second"]).await?;

    driver.wait_count(SESSION_RELATED_RAW, 1).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 2).await?;
    driver
        .find_one_by(SESSION_CONFIGURE_OTHER)
        .await?
        .click()
        .await?;
    driver.wait_count(SESSION_WINDOW, 1).await?;

    driver
        .wait_until(
            "the session window to re-aim at the session not joined",
            async || Ok(driver.find_one_by(SESSION_NAME).await?.value().await? == "First"),
        )
        .await?;

    driver.snapshot("session-not-joined-no-raw-square").await?;
    driver.wait_count(SESSION_RELATED_RAW, 0).await?;

    Ok(())
}

/// **A crowded session picker keeps every row full height.** The suspected
/// cause was `menu-identity` carrying no `flex-shrink` of its own, taking the
/// flex default of `1` in `menu-group`'s column - checked directly rather than
/// assumed, and it does not hold: a flex item's automatic `min-height: auto`
/// already floors it at its content's own height as long as `overflow` stays
/// `visible`, which `menu-identity` never overrides. Measured against twelve
/// rows in a 400px-tall window: every row held its uncrowded height and the
/// popup's own `overflow-y: auto` took over instead, exactly as the stylesheet
/// already intends.
///
/// So there is nothing to fix here today - this is the regression guard the
/// item asked for, kept passing rather than proving a defect. Comparing rows
/// to each other would pass even if every one of them squashed equally, so
/// this measures one row's real height in an uncrowded window first, then
/// proves the picker is actually short on room before trusting that the
/// height held.
#[tracing::instrument(skip_all)]
pub async fn a_crowded_session_pickers_rows_keep_their_height(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 1).await?;
    let uncrowded = driver
        .find_one_by(SESSION_OPTIONS)
        .await?
        .rect()
        .await?
        .height;
    driver.close_menu().await?;

    for _ in 0..11 {
        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.find_one_by(SESSION_ADD).await?.click().await?;
        driver.wait_count(SESSION_WINDOW, 1).await?;
        driver
            .find_one_by(&format!("{SESSION_WINDOW} [data-test='window-close']"))
            .await?
            .click()
            .await?;
        driver.wait_count(SESSION_WINDOW, 0).await?;
    }

    driver.set_window_size(1280, 400).await?;

    driver.find_one_by(SESSION_SELECT).await?.click().await?;
    driver.wait_count(SESSION_OPTIONS, 12).await?;

    let menu = driver.find_one_by(".session-menu").await?;
    let scroll_height = menu.prop("scrollHeight").await?.parse::<f64>()?;
    let client_height = menu.prop("clientHeight").await?.parse::<f64>()?;

    ensure!(
        scroll_height > client_height + 1.0,
        "the picker is {client_height}px with {scroll_height}px of rows in it -- it never \
         actually overflowed, so a passing height check here would prove nothing"
    );

    for row in driver.find_all(By::Css(SESSION_OPTIONS)).await? {
        let height = row.rect().await?.height;

        ensure!(
            height >= uncrowded - 1.0,
            "a row is {height}px where an uncrowded one is {uncrowded}px"
        );
    }

    Ok(())
}
