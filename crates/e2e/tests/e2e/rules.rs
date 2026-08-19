//! What a livemix port *asks* to be wired to, as opposed to what it is wired to
//! now.
//!
//! Driven the way a hand drives it — unlock the surface, make a port, open its
//! rules from its own menu and add one — because that is the whole of what the
//! feature is on screen. Nothing here can assert a *link*: these tests run
//! without a PipeWire graph, so a rule matches nothing and connects nothing.
//! What they can assert is that the presses a rule offers are there and are
//! answered.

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
/// wire it again, and take it away.
const RULES_WINDOW: &str = "[data-window^='rules:']";
const RULE_ADD: &str = "[data-test='rule-add']";
const RULE_INPUT: &str = "[data-test='rule-input']";
const RULE_REAPPLY: &str = "[data-test='rule-reapply']";
const RULE_REMOVE: &str = "[data-test='rule-remove']";

/// Where a request that was refused would be reported: the status bar grows a
/// warning beside the connection reading. Nothing else on the page says a press
/// went nowhere, which is exactly what makes it worth asserting on.
const ERRORS: &str = "status .icon.exclamation-triangle.danger";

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

/// **A rule can be asked for again**, which is a press worth having because a
/// link the daemon refused looks exactly like one that was made: livemix asks,
/// hears nothing back, and goes on believing the rule is wired. Nothing else
/// gives up that belief — deleting the rule and writing it out again was the
/// only way to say otherwise, which is what this replaces.
///
/// The rule survives the press, and that is half of what is being asserted: this
/// takes down the *links*, not the rule, so a reapply that behaved like the
/// workaround it replaces would leave an empty window behind it.
#[tracing::instrument(skip_all)]
pub async fn a_rule_can_be_asked_for_again(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    open_rules(driver).await?;

    // A channel with no rule on it offers none of the three presses.
    driver.wait_count("[data-test='rules-filter']", 1).await?;
    driver.wait_count(RULE_ADD, 1).await?;
    driver.wait_count(RULE_REAPPLY, 0).await?;

    driver.press_nth(RULE_ADD, 0).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    // Every rule carries it, beside the switch and the bin.
    driver.wait_count(RULE_REAPPLY, 1).await?;
    driver.press_nth(RULE_REAPPLY, 0).await?;

    // The rule is still there, and the server took the request: a refused one
    // would be reported, since nothing else on the page says a press went
    // nowhere.
    driver.wait_count(RULE_INPUT, 1).await?;
    driver.wait_count(ERRORS, 0).await?;

    // And it is still there after the page is thrown away, which is the only
    // way to ask what the *server* holds rather than what this browser drew.
    //
    // The rules window is what is waited for rather than `page-mix`: this window
    // docks centre and comes back as the front tab of the box it shares with the
    // mixer, and only the front window of a box is drawn — so the mixer, which
    // is what writes `data-page`, has not rendered and will not until something
    // raises it.
    driver.reload().await?;
    driver.wait_count(RULES_WINDOW, 1).await?;
    driver.wait_count(RULE_INPUT, 1).await?;

    // Where the bin does take it away, which is the difference the two buttons
    // are drawn apart to say.
    driver.press_nth(RULE_REMOVE, 0).await?;
    driver.wait_count(RULE_INPUT, 0).await?;
    Ok(())
}
