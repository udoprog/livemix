//! Joining a session shows that session, and nothing of the last one.
//!
//! A session is a saved *view*: which windows are open, which strips are on
//! show. Everything it holds is announced behind the join, which means a setting
//! the new session never stored is announced by nothing at all — so joining is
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

/// The status bar's settings button, and the window it opens. Settings is not
/// part of the layout livemix ships, which is what makes it worth opening: a
/// session that has never been arranged cannot have it.
const SETTINGS_BUTTON: &str = "[data-test='status-settings']";
const SETTINGS_WINDOW: &str = "[data-window='settings']";

/// The session picker, and the button in it that makes one.
const SESSION_SELECT: &str = "[data-test='session-select']";
const SESSION_ADD: &str = "[data-test='session-add']";

/// The window a new session opens to be named, which is the join having landed
/// on the surface rather than only in the model.
const SESSION_WINDOW: &str = "[data-window='session']";

/// The one mixer a session that has never been arranged comes up with.
const MIX_WINDOW: &str = "[data-window='mix:1']";

/// The name field in the session window, and the picker's own reading of the
/// session being looked through.
const SESSION_NAME: &str = "[data-test='session-name']";
const SESSION_SELECT_NAME: &str = "[data-test='session-select'] .session-name";

/// Removing a session: the press that arms it and the one that means it.
const SESSION_REMOVE: &str = "[data-test='session-remove']";
const SESSION_REMOVE_CONFIRM: &str = "[data-test='session-remove-confirm']";

/// Every session on offer in the picker.
const SESSION_OPTIONS: &str = ".session-option";

#[tokio::test]
#[tracing::instrument]
async fn joining_a_session_puts_the_surface_back() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.wait_count(SETTINGS_WINDOW, 0).await?;

        // Arrange the session that is being left into something the one being
        // joined cannot have arrived at by itself.
        driver.find_one_by(SETTINGS_BUTTON).await?.click().await?;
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
/// in its model until it is told — which is the one case a report of a change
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
        // dropped here — the name reaching every other browser and not this one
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
        // was in the one that has gone — and the picker offers it alone.
        driver.find_one_by(SESSION_SELECT).await?.click().await?;
        driver.wait_count(SESSION_OPTIONS, 1).await?;

        Ok(())
    })
    .await?;

    Ok(())
}
