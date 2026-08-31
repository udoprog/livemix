//! What reaches the database, as opposed to what reaches the page.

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
    let db = session.db();

    driver.wait_page("page-mix").await?;

    let before = db.session_settings(api::SessionId::DEFAULT).await?;

    ensure!(
        !before.iter().any(|(key, _)| key.matches("layout")),
        "a session nobody has arranged has no layout row: {before:?}"
    );

    driver.strip_menu(BUS_MENU, 0, "config").await?;

    let deadline = Instant::now() + WRITTEN_DOWN;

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
