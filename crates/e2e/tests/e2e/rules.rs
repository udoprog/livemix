//! What a livemix port *asks* to be wired to, as opposed to what it is wired to
//! now.

use e2e::TestDriver;
use e2e::prelude::*;

/// The mixer's Edit toggle, and the press that makes a port while it is
/// unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";

/// The strip's own menu, and the row of it that opens the rules behind its
/// links.
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";

/// The rules window, and the three presses one rule carries: add another,
/// wire it again, and take it away. A channel gets a section of its own, so a
/// stereo port - which is what a channel added to the desk is - draws two of
/// everything a section carries.
const RULES_WINDOW: &str = "[data-window^='rules:']";
const RULE_ADD: &str = "[data-test='rule-add']";
const RULE_INPUT: &str = "[data-test='rule-input']";
const RULE_REAPPLY: &str = "[data-test='rule-reapply']";
const RULE_REMOVE: &str = "[data-test='rule-remove']";

/// Where a request that was refused would be reported: the toolbar grows a
/// warning beside the connection reading. Nothing else on the page says a press
/// went nowhere, which is exactly what makes it worth asserting on.
const ERRORS: &str = "toolbar icon[name='exclamation-triangle'].danger";
const ERROR_DISMISS: &str = ".error-box .btn";

/// Open the rules of the one input port on the desk, having made it.
async fn open_rules(driver: &TestDriver) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(PORT_MENU, 0, "rules").await?;
    driver.wait_count(RULES_WINDOW, 1).await?;
    Ok(())
}

/// A rule can be asked for again, which is a press worth having because a link
/// the daemon refused looks exactly like one that was made: livemix asks, hears
/// nothing back, and goes on believing the rule is wired. Nothing else gives up
/// that belief - deleting the rule and writing it out again was the only way to
/// say otherwise, which is what this replaces.
///
/// The second half takes the server down under a press, because the check that
/// no error is showing had never once been able to go red.
#[tracing::instrument(skip_all)]
pub async fn a_rule_can_be_asked_for_again(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    open_rules(driver).await?;

    driver.wait_count("[data-test='rules-filter']", 2).await?;
    driver.wait_count(RULE_ADD, 2).await?;
    driver.wait_count(RULE_REAPPLY, 0).await?;

    driver.press_nth(RULE_ADD, 0).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    driver.wait_count(RULE_REAPPLY, 1).await?;
    driver.press_nth(RULE_REAPPLY, 0).await?;

    driver.wait_count(RULE_INPUT, 1).await?;
    driver.wait_count(ERRORS, 0).await?;

    session.stop_server().await?;
    driver.press_nth(RULE_REAPPLY, 0).await?;
    driver.wait_count(ERRORS, 1).await?;
    session.start_server().await?;

    driver.press_nth(ERRORS, 0).await?;
    driver.press_nth(ERROR_DISMISS, 0).await?;
    driver.wait_count(ERRORS, 0).await?;

    driver.reload().await?;
    driver.wait_count(RULES_WINDOW, 1).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    driver.press_nth(RULE_REMOVE, 0).await?;
    driver.wait_count(RULE_INPUT, 0).await?;
    Ok(())
}
