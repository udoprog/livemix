//! What reaches the disk, as opposed to what reaches the page.
//!
//! Every other test here reads the page, which says what the *server* is
//! holding. Whether any of it was ever written down is a different question, and
//! the rest of the suite cannot ask it: those sessions run without a database at
//! all.
//!
//! It matters more since persistence stopped writing as it goes. A change is
//! coalesced into a batch and written on a one-second rate limit, so "the page
//! says so" and "the file says so" are now separated by a deadline, and the
//! deadline is the part no unit test reaches: it lives in the select loop.

use std::time::Duration;

use e2e::prelude::*;
use tokio::time::{self, Instant};

/// The config button on the one bus strip. Pressing it opens a window, which is
/// the chattiest thing the layout has: it writes the `layout` marker and a
/// `window[0x…]` row of that window's own.
const BUS_CONFIG: &str = "strip[data-target-type='bus'] [data-test='config']";

/// How long the write is given to land. Comfortably past the one-second rate
/// limit without being so long that a genuinely stuck flush looks like a slow
/// one.
const REACHES_DISK: Duration = Duration::from_secs(10);

#[tokio::test]
#[tracing::instrument]
async fn an_arrangement_reaches_the_database_while_livemix_is_running() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("config.db");

    e2e::run_persisted(&db, async |driver, _| {
        driver.wait_page("page-mix").await?;

        // Nothing has been arranged yet, so there is no layout to read. Asserted
        // rather than assumed: a database that already held one would make the
        // wait below pass without anything having been written.
        let before = livemix::session_settings(&db, api::SessionId::DEFAULT).await?;

        ensure!(
            !before.iter().any(|(key, _)| key.matches("layout")),
            "a session nobody has arranged has no layout row: {before:?}"
        );

        driver.find_one_by(BUS_CONFIG).await?.click().await?;

        // Read the file, and read it *while livemix is still running*. Waiting
        // for the session to end instead would prove nothing about the deadline:
        // shutdown drains and flushes whatever the timer did or did not do, so
        // the row would be there either way.
        let deadline = Instant::now() + REACHES_DISK;

        let rows = loop {
            let rows = livemix::session_settings(&db, api::SessionId::DEFAULT).await?;

            if rows.iter().any(|(key, _)| key.matches("layout")) {
                break rows;
            }

            ensure!(
                Instant::now() < deadline,
                "the arrangement never reached the database within {REACHES_DISK:?}: {rows:?}"
            );

            time::sleep(Duration::from_millis(100)).await;
        };

        // The window is its own row beside the marker, which is what keeps
        // moving one window from rewriting the arrangement of all of them.
        ensure!(
            rows.iter()
                .any(|(key, _)| api::window_of(key).is_some()),
            "the window that was opened has a row of its own: {rows:?}"
        );

        Ok(())
    })
    .await?;

    Ok(())
}
