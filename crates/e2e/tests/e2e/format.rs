//! The format the websocket speaks, which the address can ask for.
//!
//! Descriptive by default and JSON when it is asked for, so the traffic can be
//! read by eye in devtools. What makes that worth a browser test rather than a
//! unit one is that JSON is the [`Text`] mode: every `#[musli(Text, …)]`
//! attribute in `api` comes into force at once, and a type whose text side is
//! wrong is one nothing would notice until somebody switched this on to
//! diagnose something else.
//!
//! [`Text`]: musli::mode::Text

use e2e::TestDriver;
use e2e::prelude::*;

/// The mixer's Edit toggle, and the press that makes a port while it is
/// unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";

/// The name band of a strip, which is what a rename is read back off.
const STRIP_NAMES: &str = "strip[data-target-type='port'] channel > span:not(.icon)";

/// The edit window, and the field in it that names a strip.
const CONFIG_NAME: &str = "[data-test='config-name']";

/// What the status bar says the connection settled on, which is drawn only when
/// it is not the format livemix speaks by default. It reports what the *server*
/// agreed to rather than what was asked for, which is what makes it worth
/// asserting: a query that was refused, misspelled or quietly ignored leaves
/// this absent.
const FORMAT_CHIP: &str = "[data-test='status-format']";

/// **Everything crosses the wire in JSON, and it all still works.**
///
/// The opening burst of state, a request, the report of what came of it, and the
/// whole of it again after a reload — because what a format changes is not one
/// message but every one of them, in both directions.
///
/// A rename is the round trip worth driving: it is a request carrying a keyed
/// value (`api::SetPortConfigRequest`), and the answer comes back as the
/// configuration event that made this connection descriptive in the first
/// place. Reading it back after a reload is what makes it the *server's* answer
/// rather than the local copy.
#[tracing::instrument(skip_all)]
pub async fn the_address_can_ask_for_json(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.reopen_with("format=json").await?;

    // The desk came up, which is the opening burst having been read: ports,
    // buses and every keyed value in it.
    driver.wait_page("page-mix").await?;

    // And it came up on the format that was asked for, rather than having
    // fallen back to the default with a line in a console nobody is reading.
    driver.wait_texts(FORMAT_CHIP, ["json"]).await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // A name is a keyed value, and one the server reports back through the
    // event that carries an `api::Value`.
    driver.strip_menu(PORT_MENU, 0, "config").await?;

    // Enter commits, and `\u{e007}` is the key rather than a newline: WebDriver
    // reads the pressed key off that code point, where a bare newline arrives as
    // text the field takes and nothing commits.
    let name = driver.find_one_by(CONFIG_NAME).await?;
    name.clear().await?;
    name.send_keys("over json\u{e007}").await?;
    driver.wait_texts(STRIP_NAMES, ["over json"]).await?;

    // And the same connection made again from nothing, which is the only way to
    // ask what the *server* holds rather than what this browser drew. The query
    // is part of the address, so the reload speaks JSON too.
    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_texts(STRIP_NAMES, ["over json"]).await?;

    Ok(())
}

/// A format this build cannot speak leaves the default standing rather than
/// costing somebody the application over a typo — and one that cannot carry a
/// configuration value is refused for the same reason, since it would appear to
/// work and quietly drop every name and colour in the opening burst.
#[tracing::instrument(skip_all)]
pub async fn an_unusable_format_leaves_the_default_standing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    for query in ["format=nonsense", "format=wire", "format="] {
        driver.reopen_with(query).await?;
        driver.wait_page("page-mix").await?;

        // The default is what the bar says nothing about, so an absent chip is
        // the assertion: livemix is speaking what it always speaks.
        driver.wait_count(FORMAT_CHIP, 0).await?;
    }

    Ok(())
}
