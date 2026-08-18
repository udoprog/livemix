//! What reaches the database, as opposed to what reaches the page.
//!
//! Every other test here reads the page, which says what the *server* is
//! holding. Whether any of it was ever written down is a different question, and
//! this is the only test that asks it.
//!
//! It matters more since persistence stopped writing as it goes. A change is
//! coalesced into a batch and written on a one-second rate limit, so "the page
//! says so" and "the rows say so" are separated by a deadline, and the deadline
//! is the part no unit test reaches: it lives in the select loop.
//!
//! **Which is what this is about, and it is not about a file.** The database is
//! in memory like every other session's; what is being asserted is the drain,
//! the coalescing and the rate limit, all of which are the same code whichever
//! engine is underneath. That SQLite can write to a disk is not livemix's claim
//! to make.

use std::time::Duration;

use e2e::prelude::*;
use tokio::time::{self, Instant};

/// The one bus strip, whose menu holds the settings row. Opening the window is
/// the chattiest thing the layout has: it writes the `layout` marker and a
/// `window[0x…]` row of that window's own.
const BUS_MENU: &str = "strip[data-target-type='bus'] [data-test='strip-menu']";

/// How long the write is given to land. Comfortably past the one-second rate
/// limit without being so long that a genuinely stuck flush looks like a slow
/// one.
const WRITTEN_DOWN: Duration = Duration::from_secs(10);

#[tracing::instrument(skip_all)]
pub async fn an_arrangement_reaches_the_database_while_livemix_is_running(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    // Every session has a database of its own, so this is an ordinary test
    // rather than one with its own way of being started. What is special here is
    // only that it *reads* it — through the very handle livemix is writing
    // with, so there is no question of whether the rows being asked for are the
    // rows being written.
    let db = session.db();

    driver.wait_page("page-mix").await?;

    // Nothing has been arranged yet, so there is no layout to read. Asserted
    // rather than assumed: a database that already held one would make the
    // wait below pass without anything having been written.
    let before = db.session_settings(api::SessionId::DEFAULT).await?;

    ensure!(
        !before.iter().any(|(key, _)| key.matches("layout")),
        "a session nobody has arranged has no layout row: {before:?}"
    );

    driver.strip_menu(BUS_MENU, 0, "config").await?;

    // Read the rows, and read them *while livemix is still running*. Waiting
    // for the session to end instead would prove nothing about the deadline:
    // shutdown drains and flushes whatever the timer did or did not do, so
    // the row would be there either way.
    let deadline = Instant::now() + WRITTEN_DOWN;

    // Both rows, and waited for together. Opening a window writes the marker
    // *and* a `window[0x…]` row of its own — which is what keeps moving one
    // window from rewriting the arrangement of all of them — and they are two
    // keys, coalesced separately. The rate limit can therefore fall between
    // them, so either arriving says nothing about the other, and asserting on
    // one after waiting for the other is a test that fails whenever the two
    // land in different batches.
    loop {
        let rows = db.session_settings(api::SessionId::DEFAULT).await?;

        let marker = rows.iter().any(|(key, _)| key.matches("layout"));
        let window = rows.iter().any(|(key, _)| api::window_of(key).is_some());

        if marker && window {
            break;
        }

        ensure!(
            Instant::now() < deadline,
            "the arrangement never reached the database within {WRITTEN_DOWN:?}: {rows:?}"
        );

        time::sleep(Duration::from_millis(100)).await;
    }

    Ok(())
}
