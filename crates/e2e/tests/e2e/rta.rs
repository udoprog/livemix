//! The analyzer, and the one press that puts it on screen.
//!
//! **The analyzer is the one window nothing opens.** It has no row in the
//! toolbar's menu: it is on screen exactly while something is being analyzed, which
//! is decided by the button on a strip. That makes the button and the window one
//! gesture, and a gesture with two halves is a gesture that can come apart —
//! which is what this is here to catch.

use e2e::prelude::*;

/// The mixer's Edit toggle and the press that makes an input port while the
/// surface is unlocked.
const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";

/// The strip, and the analyzer toggle on it.
const PORT_STRIP: &str = "strip[data-target-type='port']";
const PORT_ANALYZE: &str = "strip[data-target-type='port'] [data-test='analyze']";
const BUS_ANALYZE: &str = "strip[data-target-type='bus'] [data-test='analyze']";

/// The analyzer's own window, and the panel inside it.
///
/// The panel and not the plot: the suite runs livemix `without_audio`, so no
/// spectrum ever arrives and the analyzer stands at "waiting for audio" for the
/// whole of a test. That is the analyzer being *on screen*, which is the
/// question here — what it draws once frames arrive is not something a browser
/// with no soundcard can be asked.
const RTA_WINDOW: &str = "[data-window='rta']";
const RTA_PANEL: &str = "[data-window='rta'] .rta";

/// The analyzer's own close button, named through the window it is in: every
/// panel on screen has one.
const RTA_CLOSE: &str = "//*[@data-window='rta']//*[@data-test='window-close']";

/// **Pressing the analyzer on a strip opens the analyzer.**
///
/// Not two things that happen to agree: the window has no other way in — no row
/// in the toolbar's menu, no press of its own — so a button that turned the
/// analysis on without bringing the panel up is a button that reads as doing
/// nothing at all. That is exactly what it did: presence is derived from
/// `rta_open`, and `present_windows` can only show a window there is a *record*
/// of, which nothing was making.
///
/// Both kinds of strip that carry the toggle, and twice over, because the record
/// exists the second time and the placement path is the half that differs.
#[tracing::instrument(skip_all)]
pub async fn the_analyzer_opens_when_a_strip_is_analyzed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // Nothing is being analyzed, so there is no analyzer.
    driver.wait_count(RTA_WINDOW, 0).await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;

    driver.wait_count(RTA_WINDOW, 1).await?;
    driver.wait_count(RTA_PANEL, 1).await?;
    assert!(driver.find_one_by(PORT_ANALYZE).await?.pressed().await?);

    // **Closing the panel is turning its sources off**, which is what makes the
    // toggle on the strip and the window one gesture rather than two states to
    // keep in step.
    driver.find_one_by_xpath(RTA_CLOSE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 0).await?;

    driver
        .wait_until("the strip's analyzer to go back off", async || {
            Ok(!driver.find_one_by(PORT_ANALYZE).await?.pressed().await?)
        })
        .await?;

    // And it comes back. The record is there now, so this is the path that
    // *finds* one rather than the path that makes it — a different half, and the
    // one a fix aimed only at first use would leave broken.
    driver.find_one_by(BUS_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;
    driver.wait_count(RTA_PANEL, 1).await?;

    Ok(())
}

/// One source row, and the press on it that stops analyzing that source.
const RTA_SOURCE: &str = "[data-window='rta'] [data-test='rta-source']";
const RTA_SOURCE_NAME: &str = "[data-window='rta'] .rta-source-name";
const RTA_SOURCE_REMOVE: &str = "[data-window='rta'] [data-test='rta-source-remove']";

/// The plot's box standing empty, which is what the panel looks like for the
/// whole of this suite: nothing here has a soundcard, so no spectrum ever
/// arrives.
const RTA_WAITING: &str = "[data-window='rta'] .rta-empty";

/// **What is being analyzed is listed whether or not anything is arriving.**
///
/// The panel used to answer "waiting for audio" as its *whole* self, which took
/// the list of sources with it — so somebody who had turned three analyzers on
/// and was looking at a mixer with no signal in it could neither see which
/// three nor turn one back off, and the one way out was to go and find each
/// strip again. Every assertion here is made with the plot still waiting, which
/// is the whole point of it and also the only state this suite can produce.
#[tracing::instrument(skip_all)]
pub async fn the_analyzer_lists_its_sources_while_the_plot_waits(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;

    // The plot has nothing to draw and says so; the list beside it still names
    // what it would be drawing.
    driver.wait_count(RTA_WAITING, 1).await?;
    driver.wait_texts(RTA_SOURCE_NAME, ["input1"]).await?;

    // A second source joins the list rather than replacing it.
    driver.find_one_by(BUS_ANALYZE).await?.click().await?;
    driver
        .wait_texts(RTA_SOURCE_NAME, ["input1", "main"])
        .await?;

    // **A source leaves the analyzer by its own toggle**, so dropping it here
    // is the strip's button going back off — not a second piece of state
    // saying the same thing in another place.
    driver.press_nth(RTA_SOURCE_REMOVE, 0).await?;
    driver.wait_texts(RTA_SOURCE_NAME, ["main"]).await?;
    driver.wait_count(RTA_SOURCE, 1).await?;

    driver
        .wait_until("the strip's analyzer to go back off", async || {
            Ok(!driver.find_one_by(PORT_ANALYZE).await?.pressed().await?)
        })
        .await?;

    // And the window is still up, because the bus is still being analyzed.
    driver.wait_count(RTA_WINDOW, 1).await?;
    driver.wait_count(RTA_WAITING, 1).await?;

    Ok(())
}

/// A source row's own press — the swatch and the name — and what it says about
/// itself. `aria-pressed` rather than a class: it is the attribute an assistive
/// technology reads, so a state only a colour carries is one neither this nor a
/// screen reader can ask about.
const RTA_SOURCE_FILTER: &str = "[data-window='rta'] [data-test='rta-source-filter']";
const RTA_SOURCE_SHOWN: &str =
    "[data-window='rta'] [data-test='rta-source-filter'][aria-pressed='true']";
const RTA_SOURCE_FILTERED: &str =
    "[data-window='rta'] [data-test='rta-source-filter'][aria-pressed='false']";
const RTA_FILTERED_NAME: &str = "[data-window='rta'] .rta-source-hidden .rta-source-name";

/// **Filtering a source out of the plot is not turning its analyzer off.**
///
/// Two questions that look like one until you have three traces over each
/// other: whether the mixer is *measuring* a signal belongs to the strip, and
/// whether this panel is *drawing* it belongs to the window. Taking a pair off
/// the plot to read the trace underneath must not spend the setting on
/// somebody's channel — which is the only thing the panel could do about it
/// before, and it is the one press that cannot be undone from here.
///
/// It is the window's, so it is stored with the window, and the reload is what
/// asks that: everything on screen before one is the browser's own copy.
#[tracing::instrument(skip_all)]
pub async fn a_source_is_filtered_out_of_the_plot_without_being_turned_off(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;
    driver.find_one_by(BUS_ANALYZE).await?.click().await?;

    // Both sources joined the panel drawn, which is what a source that nobody
    // has filtered is.
    driver.wait_count(RTA_SOURCE_FILTER, 2).await?;
    driver.wait_count(RTA_SOURCE_SHOWN, 2).await?;

    driver.press_nth(RTA_SOURCE_FILTER, 0).await?;

    // One of the two is out of the drawing, and it is the one that was pressed.
    driver.wait_count(RTA_SOURCE_SHOWN, 1).await?;
    driver.wait_texts(RTA_FILTERED_NAME, ["input1"]).await?;

    // **And its analyzer is still on.** The row stays in the list for the same
    // reason: it is still one of the analyzer's sources, and what changed is
    // only that the plot is not showing it.
    driver.wait_count(RTA_SOURCE_FILTER, 2).await?;
    assert!(driver.find_one_by(PORT_ANALYZE).await?.pressed().await?);

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver.wait_count(RTA_SOURCE_FILTER, 2).await?;
    driver.wait_texts(RTA_FILTERED_NAME, ["input1"]).await?;
    assert!(driver.find_one_by(PORT_ANALYZE).await?.pressed().await?);

    // The same press puts it back, which is the way out of a filter that a
    // strip's own toggle is not.
    driver.press_nth(RTA_SOURCE_FILTERED, 0).await?;
    driver.wait_count(RTA_SOURCE_SHOWN, 2).await?;
    driver.wait_count(RTA_FILTERED_NAME, 0).await?;

    Ok(())
}

/// Which readings the panel is drawing. In the toolbar, which stands whether or
/// not anything is arriving — so these are the half of the spectrogram a suite
/// with no soundcard can reach. What it *draws*, and the seam that divides the
/// two readings when both are up, are inside a plot that is waiting for audio
/// for the whole of this suite; those are checked where they can be, in
/// `rta.rs`'s own unit tests.
const RTA_VIEW_BARS: &str = "[data-window='rta'] [data-test='rta-view-bars']";
const RTA_VIEW_SPECTROGRAM: &str = "[data-window='rta'] [data-test='rta-view-spectrogram']";

/// **Which readings are showing is the window's, and it is remembered.**
///
/// Bars and a waterfall are two readings of one signal and neither is the
/// absence of the other, so each is a switch of its own and both can be up at
/// once — with no third button standing for the pair, which would be the run
/// restating what two of its own members already say. They belong to the window
/// for the same reason the ballistics do — they are about the drawing, not about
/// the mixer — and the reload is what asks that, since everything on screen
/// before one is the browser's own copy.
#[tracing::instrument(skip_all)]
pub async fn the_analyzer_remembers_which_reading_is_showing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;

    // The bars are what an analyzer nobody has asked otherwise of is showing.
    assert!(driver.find_one_by(RTA_VIEW_BARS).await?.pressed().await?);
    assert!(
        !driver
            .find_one_by(RTA_VIEW_SPECTROGRAM)
            .await?
            .pressed()
            .await?
    );

    // **And it cannot be switched off while it is the only one**: a plot
    // drawing neither reading is not a reading of anything.
    assert!(!driver.find_one_by(RTA_VIEW_BARS).await?.enabled().await?);

    // The waterfall joins it rather than replacing it, and now either one can
    // be given up because the other is there to be left with.
    driver
        .find_one_by(RTA_VIEW_SPECTROGRAM)
        .await?
        .click()
        .await?;

    driver
        .wait_until("both readings to be showing", async || {
            Ok(driver.find_one_by(RTA_VIEW_BARS).await?.pressed().await?
                && driver
                    .find_one_by(RTA_VIEW_SPECTROGRAM)
                    .await?
                    .pressed()
                    .await?)
        })
        .await?;

    assert!(driver.find_one_by(RTA_VIEW_BARS).await?.enabled().await?);
    assert!(
        driver
            .find_one_by(RTA_VIEW_SPECTROGRAM)
            .await?
            .enabled()
            .await?
    );

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver
        .wait_until("both readings to have survived the reload", async || {
            Ok(driver.find_one_by(RTA_VIEW_BARS).await?.pressed().await?
                && driver
                    .find_one_by(RTA_VIEW_SPECTROGRAM)
                    .await?
                    .pressed()
                    .await?)
        })
        .await?;

    // And the bars give way, leaving the waterfall the one that cannot.
    driver.find_one_by(RTA_VIEW_BARS).await?.click().await?;

    driver
        .wait_until("the waterfall to be the one reading showing", async || {
            Ok(driver
                .find_one_by(RTA_VIEW_SPECTROGRAM)
                .await?
                .pressed()
                .await?
                && !driver.find_one_by(RTA_VIEW_BARS).await?.pressed().await?
                && !driver
                    .find_one_by(RTA_VIEW_SPECTROGRAM)
                    .await?
                    .enabled()
                    .await?)
        })
        .await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver
        .wait_until(
            "the waterfall to still be the reading showing",
            async || {
                Ok(driver
                    .find_one_by(RTA_VIEW_SPECTROGRAM)
                    .await?
                    .pressed()
                    .await?)
            },
        )
        .await?;

    Ok(())
}

/// The run of ranges beside the plot: how far down this analyzer reads.
///
/// Named by the variant rather than by the label, exactly as the readings above
/// are — a label is read off the page in whatever language the surface is in,
/// and these happen to be numbers only because a decibel is a number in every
/// language.
/// The settings section under the plot, the press that opens it, and the range
/// row inside it — which is the very row the settings page draws, since it is
/// the same component.
const SETTINGS_TOGGLE: &str = "[data-window='rta'] [data-test='rta-settings-toggle']";
const RANGE_ROW: &str = "[data-window='rta'] [data-test='setting-analyzer-range']";

/// And the same row on the page, which has to agree with it.
const PAGE_RANGE: &str = "[data-window='settings'] [data-test='setting-analyzer-range']";

/// The settings window, its analyzer page, and the two tabs this test takes
/// turns between: both windows dock right, so only one of them is drawn at a
/// time and every selector above finds nothing while the other is in front.
const SETTINGS_ENTRY: &str = "toolbar-settings";
const ANALYZER_TAB: &str = "[data-test='settings-tab-analyzer']";
const RTA_TITLE: &str = "RTA";
const SETTINGS_TITLE: &str = "Settings";

/// **The analyzer's settings are set from the analyzer, and they are the same
/// settings the page holds.**
///
/// The one thing a settings page cannot show you is the effect of the setting,
/// and every answer here is a decision about a *picture* — so choosing how far
/// down a plot reads from a page that is not showing the plot is choosing by
/// memory. The section under the plot is that page's rows, drawn where the
/// result of pressing them is visible.
///
/// So the two have to be one answer and not two. This window used to hold a
/// range of its *own* over the setting, for exactly the reason above; that is
/// gone with the reason for it, and what this asserts is the consequence — a
/// range set from either surface is the range on both.
#[tracing::instrument(skip_all)]
pub async fn the_analyzer_is_configured_from_the_analyzer(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.find_one_by(PORT_ANALYZE).await?.click().await?;
    driver.wait_count(RTA_WINDOW, 1).await?;

    // Folded away, which is what the plot is for: the section says its headline
    // and opens on a press. See `components::Expander`.
    driver.wait_count(RANGE_ROW, 0).await?;
    driver.find_one_by(SETTINGS_TOGGLE).await?.click().await?;
    driver.wait_count(RANGE_ROW, 1).await?;

    // The layout this item is about: the settings of the analyzer, beside the
    // analyzer. `E2E_SHOTS=… cargo test -p e2e -- rta::` is how it is looked at.
    driver.snapshot("rta-settings").await?;

    // What livemix comes up with, which is what the plot has always been drawn
    // over: a setting that moved the picture before anybody touched it would be
    // a redesign wearing a setting's clothes.
    driver
        .wait_until("the plot to be read at the shipped range", async || {
            let said = driver.find_all_texts(RANGE_ROW).await?.join(" ");
            Ok(said.contains("54"))
        })
        .await?;

    driver.choose("analyzer-range", "120").await?;

    driver
        .wait_until("the plot to be read down to -120 dB", async || {
            let said = driver.find_all_texts(RANGE_ROW).await?.join(" ");
            Ok(said.contains("120"))
        })
        .await?;

    // **The same answer on the page**, because it is the same setting: it is
    // stored globally so that one plot can be read against another, and a panel
    // that had moved its own copy would be the one plot that no longer agreed
    // with what it was drawn from.
    driver.open_window(SETTINGS_ENTRY).await?;
    driver.find_one_by(ANALYZER_TAB).await?.click().await?;

    driver
        .wait_until("the page to hold what the analyzer set", async || {
            let said = driver.find_all_texts(PAGE_RANGE).await?.join(" ");
            Ok(said.contains("120"))
        })
        .await?;

    // And back the other way, which is the half that already worked and has to
    // go on working now that the window no longer keeps a range of its own.
    driver.choose("analyzer-range", "36").await?;
    driver.raise_tab(RTA_TITLE).await?;

    // **Opened again, because it was never stored.** Both windows dock right,
    // so only one of them is drawn at a time and the analyzer's component went
    // with its turn — taking the fold with it, which is what "the panel's own
    // and stored nowhere" means. What is *set* survived, which is the half this
    // test is about.
    driver.find_one_by(SETTINGS_TOGGLE).await?.click().await?;

    driver
        .wait_until("the analyzer to follow the page", async || {
            let said = driver.find_all_texts(RANGE_ROW).await?.join(" ");
            Ok(said.contains("36"))
        })
        .await?;

    Ok(())
}
