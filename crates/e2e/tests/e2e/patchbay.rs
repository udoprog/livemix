//! The patchbay: livemix's own ports across the top, what the machine publishes
//! down the side, and a link at each crossing. The other half of *one drawing,
//! two matrices* — so what the routing matrix offers on a line, this offers on a
//! column.

use e2e::TestDriver;
use e2e::prelude::*;

/// The mixer's Edit toggle, and the press that makes a port while it is
/// unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";

/// The window a livemix input is wired from.
const GRAPH_INPUTS: &str = "toolbar-graph-inputs";

/// One column of it, which is one of this desk's own ports, and the press on its
/// name that narrows the window to it. Scoped to the window, since the outputs
/// patchbay draws the same cells and either could be the one found.
const COLUMN: &str = "[data-window^='graph:in'] [data-test='graph-column']";
const COLUMN_NAME: &str = "[data-window^='graph:in'] [data-test='graph-column'] channel";

/// The two presses the band above the ticks carries: the ellipsis, and the one
/// that opens the port out into its channels. The opener is counted greyed
/// because these ports are mono — it is drawn either way, so that the ellipsis
/// beside it stands in the same place down every column.
const COLUMN_MENU: &str = "[data-window^='graph:in'] [data-test='graph-column-menu']";
const COLUMN_OPEN_INERT: &str =
    "[data-window^='graph:in'] [data-test='routing-open'][data-axis='port'][aria-disabled='true']";

/// What that ellipsis opens.
const COLUMN_CONFIG: &str = "[data-test='graph-column-config']";
const COLUMN_REMOVE: &str = "[data-test='graph-column-remove']";

/// The press in the filter run that widens the window back out, beside the two
/// that say which signals the rows are showing.
const CLEAR: &str = "[data-window^='graph:in'] [data-test='graph-clear-filter']";

/// A field the strip dialog always has, used only to know that it is open.
const CONFIG_NAME: &str = "[data-test='config-name']";

/// **A column of the patchbay carries what a line of the routing matrix
/// carries**, and the way out of a narrowing stands with the filters.
///
/// Both halves are about the same absence: a port reached through the patchbay
/// was a port with less about it than the same port reached through routing, and
/// the press that undid a narrowing made *on the grid* was in the titlebar.
#[tracing::instrument(skip_all)]
pub async fn a_column_carries_its_settings_and_the_way_back_out(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Two, so that removing one below leaves a matrix to read rather than the
    // note an emptied side draws.
    driver.find_one_by(EDIT).await?.click().await?;

    for n in 1..=2 {
        driver.find_one_by(ADD_INPUT).await?.click().await?;
        driver.wait_count(PORT_STRIPS, n).await?;
    }

    driver.find_one_by(EDIT).await?.click().await?;

    driver.open_window(GRAPH_INPUTS).await?;
    driver.wait_count(COLUMN, 2).await?;

    // One ellipsis per column, and one opener per column beside it: a mono port
    // has nothing to open and says so greyed rather than by leaving a hole in
    // the band, which would move the ellipsis into the missing press's place.
    driver.wait_count(COLUMN_MENU, 2).await?;
    driver.wait_count(COLUMN_OPEN_INERT, 2).await?;

    // Nothing to clear while the window is showing the whole side: a press that
    // widens a window already showing everything is a control that can say
    // nothing.
    driver.wait_count(CLEAR, 0).await?;

    // Narrowed by a press on a column's name, which is how a patchbay is
    // narrowed at all -- and the way back appears in the filter run with it.
    driver.press_nth(COLUMN_NAME, 0).await?;
    driver.wait_count(COLUMN, 1).await?;
    driver.wait_count(CLEAR, 1).await?;

    // And that press widens it back, leaving the run as it was.
    driver.press_nth(CLEAR, 0).await?;
    driver.wait_count(COLUMN, 2).await?;
    driver.wait_count(CLEAR, 0).await?;

    // **The menu takes a port off the desk**, which is the routing matrix's own
    // `routing-line-remove` reached from the other matrix.
    driver.press_nth(COLUMN_MENU, 0).await?;
    driver.wait_count(COLUMN_REMOVE, 1).await?;
    driver.find_one_by(COLUMN_REMOVE).await?.click().await?;

    driver.wait_count(COLUMN, 1).await?;
    driver.wait_count(COLUMN_MENU, 1).await?;
    driver.wait_count(PORT_STRIPS, 1).await?;

    // And it opens where the port is set up, which is the one dialog the
    // strip's own cog opens rather than a second copy of those fields.
    driver.press_nth(COLUMN_MENU, 0).await?;
    driver.wait_count(COLUMN_CONFIG, 1).await?;
    driver.find_one_by(COLUMN_CONFIG).await?.click().await?;
    driver.wait_count(CONFIG_NAME, 1).await?;

    Ok(())
}
