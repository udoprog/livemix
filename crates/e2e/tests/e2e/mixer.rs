//! What one mixer shows is the mixer's own, and it is said while the controller is
//! unlocked.

use e2e::prelude::*;

/// The mixer's Edit toggle, in its titlebar.
const EDIT: &str = "[data-test='mix-edit']";

/// The row that backs out of either of the windows menu's two runs.
const WINDOWS_BACK: &str = "[data-test='toolbar-windows-back']";

/// The row that says what this view shows. Only up while unlocked.
const EDIT_BAR: &str = "mix-edit-bar";

/// The eye on each strip, which is the same rule: only while unlocked.
const STRIP_SHOWN: &str = "[data-test='strip-shown']";

/// The one bus strip, its own menu button — which is where both directions a
/// strip is looked along now live — and the heading of the section those strips
/// take over.
const BUS_STRIPS: &str = "strip[data-target-type='bus']";
const BUS_MENU: &str = "strip[data-target-type='bus'] [data-test='strip-menu']";
const SENDS_TITLE: &str = "[data-test='sends-title']";

/// The Edit toggle of the mixer showing a bus's sends, and its close button,
/// both named through the window they are in.
const SENDS_EDIT: &str =
    "//*[@data-window][.//*[@data-test='sends-title']]//*[@data-test='mix-edit']";

const SENDS_CLOSE: &str =
    "//*[@data-window][.//*[@data-test='sends-title']]//*[@data-test='window-close']";

/// The Edit toggle of the mixer showing what *feeds* a strip, told from the one
/// showing what it feeds by its heading rather than by its identifier, which is
/// drawn at random. Two mixers of routes can be up at once, one per direction,
/// which is exactly what has to be told apart.
const RECEIVES_EDIT: &str = "//*[@data-window][.//*[@data-test='sends-title']\
     [starts-with(text(),'What feeds ')]]//*[@data-test='mix-edit']";

/// The bus strip on the desk, and its menu button, in the mixer that is *not*
/// showing a bus's sends.
const MAIN_BUS_MENU: &str = "//*[@data-window][not(.//*[@data-test='sends-title'])]\
     //strip[@data-target-type='bus']//*[@data-test='strip-menu']";

/// The bus strip inside the sends mixer, which is the one a send strip is read
/// *beside*. Strips line up within the run they are in; two mixers are two
/// windows of whatever height each has been given, so across them there is
/// nothing to line up with.
const SENDS_BUS: &str =
    "//*[@data-window][.//*[@data-test='sends-title']]//strip[@data-target-type='bus']";

/// Every input strip, and the link button each carries while sends are being
/// wired up.
const INPUT_STRIPS: &str = "strip[data-target-type='bus-input']";
const STRIP_LINK: &str = "[data-test='strip-link']";

/// The input strips themselves, as opposed to the sends standing in their place.
const INPUT_PORTS: &str = "strip[data-target-type='port']";

/// Every strip's name band, and the ones the browser will pick up.
const STRIP_BANDS: &str = "strip > channel";
const STRIP_HANDLES: &str = "strip > channel[draggable='true']";

/// The same two counted inside the mixer showing a strip's routes, where the
/// answer differs: the strip the run is about carries a handle and the routes
/// beside it do not. Scoped by window for the reason [`MAIN_BUS_MENU`] is.
const SENDS_BANDS: &str = "//*[@data-window][.//*[@data-test='sends-title']]//strip/channel";
const SENDS_HANDLES: &str =
    "//*[@data-window][.//*[@data-test='sends-title']]//strip/channel[@draggable='true']";

/// The menu button on a port strip **of the desk**, which is where both
/// directions a strip is looked along now live.
const PORT_MENUS: &str = "//*[@data-window][not(.//*[@data-test='sends-title'])]\
     //strip[@data-target-type='port']//*[@data-test='strip-menu']";

/// What every strip in a route section calls itself, in draw order. Scoped to the
/// routes window, the desk being still on screen behind it. Only the name is a
/// bare `span`; the band also holds a glyph.
const ROUTE_NAMES: &str = "//*[@data-window][.//*[@data-test='sends-title']]\
     //strip/channel/span[not(@class)]";

/// Every tab standing for a mixer. A box holding one window draws no tab strip
/// at all, so none of these is one mixer and two of them is two.
const MIX_TABS: &str = "[data-tab^='mix:']";

/// Where a route is taken from the strip it leaves, and the four points its menu
/// offers. The button draws the point it is at, so the class on the glyph is the
/// answer without opening anything — and it stands on the route's own rail, so
/// every route on screen has one.
const SOURCE_TAP: &str = "[data-test='source-tap']";
const TAP_POINTS: &str = ".form-toggle-choice";

/// The menu button on the one kind of route strip with no such tap: what a bus
/// delivers is the finished mix, so there is nothing before it left to read.
const BUS_OUT_MENU: &str = "strip[data-target-type='bus-output'] [data-test='strip-menu']";

/// One group's pages, and the one it is turned to. They stand at the head of the
/// run they page rather than in its heading.
const PAGE: &str = "[data-test='mix-page']";
const PAGE_ACTIVE: &str = "[data-test='mix-page'].active";

/// The menu button on an input strip, and on a send strip.
const PORT_TOOLS: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const SEND_TOOLS: &str = "strip[data-target-type='bus-input'] [data-test='strip-menu']";

/// Locked, a mixer is faders: the row that says what this view shows — its name,
/// the group toggles, the page size — belongs to the arrangement rather than to
/// the mix, so it appears with the edit lock and goes with it.
#[tracing::instrument(skip_all)]
pub async fn what_a_view_shows_is_said_only_while_unlocked(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_count(EDIT_BAR, 0).await?;

    // Locked, the menu already offers both of them, and they are rows like
    // everything else in there. A bus menu is now *all* rows: it has no polarity
    // and no taps, so the presses are the whole of it.
    driver.press_nth(BUS_MENU, 0).await?;
    driver.wait_count(STRIP_SHOWN, 1).await?;
    driver.wait_count("[data-test='strip-remove']", 1).await?;
    driver
        .wait_count("menu .menu-item[data-test='strip-shown']", 1)
        .await?;
    driver
        .wait_count("menu .menu-item[data-test='strip-remove']", 1)
        .await?;
    driver.close_menu().await?;

    // The row that says what the view shows is the lock's, and only it.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(EDIT_BAR, 1).await?;

    driver.press_nth(BUS_MENU, 0).await?;
    driver.wait_count(STRIP_SHOWN, 1).await?;
    driver.wait_count("[data-test='strip-remove']", 1).await?;
    driver.close_menu().await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(EDIT_BAR, 0).await?;
    Ok(())
}

/// **Putting two channels the right way round is not a decision that wants a
/// mode.** A strip is dragged into place on a locked controller, like every other
/// mixer there is.
#[tracing::instrument(skip_all)]
pub async fn a_strip_is_dragged_into_place_without_unlocking(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Locked: no edit bar, and the desk's six strips — four channels, the bus,
    // and the output the mix leaves by — every one of them with a handle.
    driver.wait_count(EDIT_BAR, 0).await?;
    driver.wait_count(STRIP_BANDS, 6).await?;
    driver.wait_count(STRIP_HANDLES, 6).await?;

    // Unlocking adds nothing here, which is the point: the handle was never the
    // lock's to give.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(EDIT_BAR, 1).await?;
    driver.wait_count(STRIP_HANDLES, 6).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(EDIT_BAR, 0).await?;

    // A route is the exception: it stands in a run that is the model's own, so
    // there is nowhere for it to be moved among. The bus's own strip heads that run
    // and is still a strip, so the window holds two bands and one handle.
    driver
        .strip_menu(By::XPath(MAIN_BUS_MENU), 0, "sends")
        .await?;
    driver.wait_texts(SENDS_TITLE, ["What main feeds"]).await?;

    driver.wait_count(By::XPath(SENDS_BANDS), 2).await?;
    driver.wait_count(By::XPath(SENDS_HANDLES), 1).await?;

    Ok(())
}

/// Send to fader: pressing a bus's sources button opens a mixer of its own,
/// showing the sends feeding that bus and saying whose they are. Unlocked, every
/// input is there whether or not it is routed, each with the button that makes
/// the route.
#[tracing::instrument(skip_all)]
pub async fn sends_open_in_a_mixer_of_their_own_and_are_wired_from_there(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // The controller ships with one bus and no ports, so there is an input to
    // make before there is a send to make.
    driver.find_one_by(EDIT).await?.click().await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // Nothing is sending yet, so the section is the inputs and has no title
    // naming a bus.
    driver.wait_count(SENDS_TITLE, 0).await?;

    driver.strip_menu(BUS_MENU, 0, "receives").await?;

    // The section is now the bus's, and says so.
    driver.wait_count(SENDS_TITLE, 1).await?;

    let title = driver
        .find_one_by(SENDS_TITLE)
        .await?
        .prop("textContent")
        .await?;
    ensure!(
        title.contains("main"),
        "sends are not titled by the bus: {title}"
    );

    // Locked there is nothing routed, so nothing to ride. Unlocking puts
    // every input there with the button that would route it — and it is
    // *this* mixer's lock, not the one the inputs are drawn under.
    driver.wait_count(INPUT_STRIPS, 0).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    // The input is offered even though nothing routes it yet, carrying the
    // button that would.
    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver.wait_count(STRIP_LINK, 1).await?;

    // Read from the bus's side, the far end of a send is its source, so that is
    // what it is called here; the same link is "main" read from the port's side.
    // The bus itself is drawn below the run.
    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["main", "input1"])
        .await?;

    // Pressing it routes the send, and the button says so at once.
    driver.find_one_by(STRIP_LINK).await?.click().await?;
    driver
        .wait_count("[data-test='strip-link'].active", 1)
        .await?;

    // Routed, so it survives the controller being locked.
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    // And pressing it again takes the route back out, which is the half
    // that was missing: the button has to work both ways.
    driver.find_one_by(STRIP_LINK).await?.click().await?;
    driver
        .wait_count("[data-test='strip-link'].active", 0)
        .await?;

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 0).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    // Pressing the bus again only opens: a window already up is not an answer to
    // close it. The desk is brought forward first, the routes mixer having opened
    // as a tab beside it.
    driver.raise_tab("Mixer").await?;
    driver
        .strip_menu(By::XPath(MAIN_BUS_MENU), 0, "receives")
        .await?;
    driver.wait_count(SENDS_TITLE, 1).await?;

    // And the desk behind it is untouched — read by bringing it forward, since
    // the two now take turns in one box rather than dividing the workspace.
    driver.raise_tab("Mixer").await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    // It is closed from its own titlebar, like any other window — which means
    // bringing it back to the front first.
    driver.raise_tab("Fed by: main").await?;
    driver.find_one_by_xpath(SENDS_CLOSE).await?.click().await?;
    driver.wait_count(SENDS_TITLE, 0).await?;
    Ok(())
}

/// **Every channel is between two sets of strips, and both are on offer.**
#[tracing::instrument(skip_all)]
pub async fn every_channel_shows_what_it_sends_to_and_what_feeds_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // One input and one output, so there is something on both sides.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 2)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // Every channel strip offers both, one press in. What differs is which has an
    // answer — an input only sends, an output only receives, a bus does both — and
    // the side with none is drawn unavailable rather than left out. Read a strip at
    // a time, only one menu ever being up.
    for (menu, index, empty) in [
        (INPUT_PORTS, 0, "receives"),
        (INPUT_PORTS, 1, "sends"),
        (BUS_STRIPS, 0, ""),
    ] {
        driver
            .press_nth(&format!("{menu} [data-test='strip-menu']"), index)
            .await?;

        driver.wait_count("[data-test='sends']", 1).await?;
        driver.wait_count("[data-test='receives']", 1).await?;
        driver
            .wait_count(
                "[data-test='sends'][disabled]",
                usize::from(empty == "sends"),
            )
            .await?;
        driver
            .wait_count(
                "[data-test='receives'][disabled]",
                usize::from(empty == "receives"),
            )
            .await?;

        driver.close_menu().await?;
    }

    // What the input sends to: the bus, and the output port it could feed
    // directly. Both are offered while the controller is unlocked, each with
    // the button that would wire it.
    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;

    driver.wait_count(SENDS_TITLE, 1).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    // The send into the bus, which has a fader, and the direct out, which
    // has none. Both are drawn; only the first is a `bus-input`.
    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver
        .wait_count("strip[data-target-type='direct']", 1)
        .await?;

    // And each is named after the far end: read from the source's side, a send is
    // the bus it feeds. Named after the source, every strip here would carry the
    // name of the port the section is already titled after.
    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["input1", "main", "output1"])
        .await?;

    // A route rides the far end's fader, which is the only level there is: the
    // model carries no gain on a link. The address on the fader, mute and solo says
    // so, which is why a controller holding that fader recognises it here.
    driver
        .wait_count("strip[data-target-type='direct'] fader", 1)
        .await?;
    driver
        .wait_count("strip[data-target-type='direct'] [data-test='mute']", 1)
        .await?;
    driver
        .wait_count("strip[data-target-type='direct'] [data-test='solo']", 1)
        .await?;

    let control = driver
        .find_one_by("strip[data-target-type='direct'] fader")
        .await?
        .attr("data-control")
        .await?;

    ensure!(
        control.starts_with("out:") && control.ends_with("/gain"),
        "a direct out read from the source's side rides the destination \
             port's own fader, and says so: {control}"
    );

    // Wiring the direct out from here is one press, and it says so at once.
    driver
        .press_nth(
            "strip[data-target-type='direct'] [data-test='strip-link']",
            0,
        )
        .await?;

    driver
        .wait_count(
            "strip[data-target-type='direct'] [data-test='strip-link'].active",
            1,
        )
        .await?;

    // **And read from the other end it is the same link.** The pencil goes
    // back down first: there is one routes mixer and it is re-aimed rather
    // than replaced, so the lock is the same lock and an unlocked panel
    // would offer every route that *could* be rather than the ones that are.
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.raise_tab("Mixer").await?;
    driver
        .strip_menu(By::XPath(PORT_MENUS), 1, "receives")
        .await?;

    driver
        .wait_texts(SENDS_TITLE, ["What feeds output1"])
        .await?;

    driver
        .wait_count("strip[data-target-type='direct']", 1)
        .await?;

    // The bus is not routed to this output, so locked there is nothing to
    // show for it; unlocking offers it with the button that would wire it.
    driver
        .wait_count("strip[data-target-type='bus-output']", 0)
        .await?;

    driver.press_nth(By::XPath(RECEIVES_EDIT), 0).await?;
    driver
        .wait_count("strip[data-target-type='bus-output']", 1)
        .await?;

    // **Every one of the four runs is wired from the strip standing in it**,
    // which is the whole of what unlocking a route section is for: the bus's
    // delivery into this output is made here, with the same button the send
    // and the direct out carry.
    driver
        .press_nth(
            "strip[data-target-type='bus-output'] [data-test='strip-link']",
            0,
        )
        .await?;

    driver
        .wait_count(
            "strip[data-target-type='bus-output'] [data-test='strip-link'].active",
            1,
        )
        .await?;

    // And it is the same link seen from the bus's own side, which is the
    // fourth run: the panel is re-aimed and the route is already there,
    // drawn while it is *locked* because it is wired.
    driver.press_nth(By::XPath(RECEIVES_EDIT), 0).await?;

    // Asked of the bus on the desk, which is behind the routes tab now: the
    // two take turns in one box, so it is brought forward first.
    driver.raise_tab("Mixer").await?;
    driver.strip_menu(BUS_MENU, 0, "sends").await?;

    driver.wait_texts(SENDS_TITLE, ["What main feeds"]).await?;
    driver
        .wait_count("strip[data-target-type='bus-output']", 1)
        .await?;

    Ok(())
}

/// **A route that is wired survives the controller being locked, read from either
/// end.** The bus's own side of that is asserted above; this is the same link
/// seen from the input port feeding it, which is the reading with no test until
/// now.
#[tracing::instrument(skip_all)]
pub async fn an_input_ports_sends_survive_the_lock(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;

    driver.wait_count(SENDS_TITLE, 1).await?;

    // Nothing is routed yet, and the mixer opens locked, so the run is
    // empty. Unlocking offers the bus with the button that would wire it.
    driver.wait_count(INPUT_STRIPS, 0).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;

    driver.press_nth(STRIP_LINK, 0).await?;
    driver
        .wait_count("[data-test='strip-link'].active", 1)
        .await?;

    // Routed, so it stays once the pencil goes back down — still named after
    // the bus it feeds, which is the only thing on it that says where it
    // goes.
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["input1", "main"])
        .await?;
    Ok(())
}

/// **One routes mixer, aimed somewhere else.**
#[tracing::instrument(skip_all)]
pub async fn one_mixer_shows_whichever_routes_were_asked_for(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const ACTIVE_TAB: &str = ".window-tabs .tab.active .tab-text";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // One mixer, so the box it is in has nothing to take turns with and draws
    // no tab strip at all.
    driver.wait_count(MIX_TABS, 0).await?;

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;
    driver.wait_texts(ACTIVE_TAB, ["Feeds: input1"]).await?;
    driver.wait_count(MIX_TABS, 2).await?;

    // The second press re-aims it. One panel, in the place the first one was
    // put, showing the other port's run — so still two tabs and not three.
    driver.raise_tab("Mixer").await?;
    driver.strip_menu(By::XPath(PORT_MENUS), 1, "sends").await?;
    driver.wait_texts(ACTIVE_TAB, ["Feeds: input2"]).await?;
    driver.wait_count(MIX_TABS, 2).await?;

    // And the other direction is the same window again, not a third one.
    driver.raise_tab("Mixer").await?;
    driver.strip_menu(BUS_MENU, 0, "receives").await?;
    driver.wait_texts(ACTIVE_TAB, ["Fed by: main"]).await?;
    driver.wait_count(MIX_TABS, 2).await?;
    Ok(())
}

/// **Where a route is taken from is the route's own, and it is set where the
/// route is drawn.**
#[tracing::instrument(skip_all)]
pub async fn a_route_says_where_it_is_taken_from(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.press_nth("[data-test='add-output']", 0).await?;
    driver.wait_count(INPUT_PORTS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // What the input sends to: the bus, and the output it could feed
    // directly. Both are taken off this strip, so both say where.
    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;
    driver.wait_count(SENDS_TITLE, 1).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    // Both routes say where they are taken from, each on its own rail and
    // without anything being opened first — which is the whole point of it
    // being there.
    for kind in ["bus-input", "direct"] {
        driver
            .wait_count(&format!("strip[data-target-type='{kind}'] {SOURCE_TAP}"), 1)
            .await?;
    }

    // And on the one route that has a meter of its own, the meter's tap stands
    // beside it, so the two different questions are read side by side. A direct
    // out has none: it carries no fader and no meter, only the far end's.
    driver
        .wait_count(
            "strip[data-target-type='bus-input'] [data-test='meter-tap']",
            1,
        )
        .await?;

    driver
        .wait_count(
            "strip[data-target-type='direct'] [data-test='meter-tap']",
            0,
        )
        .await?;

    // Wired first, so what follows survives the controller being locked: choosing a
    // point on an unwired route says what it will read and leaves it unwired.
    driver
        .press_nth(
            "strip[data-target-type='direct'] [data-test='strip-link']",
            0,
        )
        .await?;

    driver
        .wait_count(
            "strip[data-target-type='direct'] [data-test='strip-link'].active",
            1,
        )
        .await?;

    // Moving one is a press and a point: the menu behind the tap is the same
    // four the meter's own tap offers, and the button then draws the one
    // chosen. One popover deep now rather than two, which is the difference
    // between a control a hand finds and one it has to be told about.
    const DIRECT_SOURCE: &str = "strip[data-target-type='direct'] [data-test='source-tap']";

    driver.press_nth(DIRECT_SOURCE, 0).await?;

    driver.wait_count(TAP_POINTS, 4).await?;
    driver.press_nth(TAP_POINTS, 0).await?;

    driver
        .wait_count(&format!("{DIRECT_SOURCE} .tap.pre"), 1)
        .await?;

    // And it survives the round trip, which is what says the column reached
    // the database under the name both ends spell it with.
    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver
        .wait_count(&format!("{DIRECT_SOURCE} .tap.pre"), 1)
        .await?;

    // A bus's destination has none: what it delivers is the finished mix. Asked
    // of the bus on the desk, which is behind the routes tab.
    driver.raise_tab("Mixer").await?;
    driver.strip_menu(BUS_MENU, 0, "sends").await?;
    driver.wait_texts(SENDS_TITLE, ["What main feeds"]).await?;
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    driver
        .wait_count("strip[data-target-type='bus-output']", 1)
        .await?;

    driver
        .wait_count(
            &format!("strip[data-target-type='bus-output'] {SOURCE_TAP}"),
            0,
        )
        .await?;

    // Nor behind its menu, which is the other place a tap can be.
    driver.press_nth(BUS_OUT_MENU, 0).await?;
    driver.wait_count(SOURCE_TAP, 0).await?;
    Ok(())
}

/// Hiding a strip has to show on the controller that asked for it, immediately.
/// This is the local-update rule: a change this client made is never reported
/// back to it, so a mutator that does not apply it here is a button that does
/// nothing.
#[tracing::instrument(skip_all)]
pub async fn hiding_a_strip_shows_on_the_controller_that_asked(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // In the strip's own menu, which is where every decision about the
    // arrangement now lives.
    driver.press_nth(BUS_MENU, 0).await?;

    driver.wait_count(STRIP_SHOWN, 1).await?;
    driver
        .wait_count("[data-test='strip-shown'].strip-hidden", 0)
        .await?;
    driver.wait_count("strip.hidden", 0).await?;
    driver.find_one_by(STRIP_SHOWN).await?.click().await?;

    // Marked here and now, without waiting for a report that is never coming.
    // The menu stays up: a press that *sets* something leaves it standing.
    driver
        .wait_count("[data-test='strip-shown'].strip-hidden", 1)
        .await?;

    // **And the strip itself says so**, which is what actually fades it. Read
    // off the strip rather than off the eye: `_mix.scss` asked
    // `strip:has(block.shown.hidden)` until the eye moved into the menu, and a
    // menu is drawn through the portal - so the eye is not inside the strip in
    // the DOM, the rule matched nothing, and a hidden strip stopped fading with
    // no test to notice. This is that test.
    driver.wait_count("strip.hidden", 1).await?;
    Ok(())
}

/// **The two questions a strip is read for, a row each**: where the fader has
/// been pushed, and how loud that came out.
#[tracing::instrument(skip_all)]
pub async fn a_fader_reads_out_its_position_and_its_peak(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    const READOUTS: &str = "strip[data-target-type='port'] readouts";

    // One column holding both, a row each, in that order.
    driver.wait_count(READOUTS, 1).await?;
    driver
        .wait_texts(&format!("{READOUTS} > *"), ["0.0", "-∞"])
        .await?;

    // Silence, which is the bottom band and the calm one.
    driver
        .wait_count(&format!("{READOUTS} [data-test='peak'].under"), 1)
        .await?;

    // The peak is pressable and says so, a held marker being the one reading here
    // that goes stale. What is asserted is the affordance and that the press lands:
    // a suite without audio never sees a peak above silence.
    driver
        .wait_count(&format!("{READOUTS} [data-test='peak'].clickable"), 1)
        .await?;

    driver
        .find_one_by(&format!("{READOUTS} [data-test='peak']"))
        .await?
        .click()
        .await?;

    driver
        .wait_count(&format!("{READOUTS} [data-test='peak'].under"), 1)
        .await?;

    // And both stand on a ground, which is what "not a caption" means here. Both
    // are a `readout`, so each is named by what it says rather than by its element.
    for selector in [
        format!("{READOUTS} > [data-test='position']"),
        format!("{READOUTS} > [data-test='peak']"),
    ] {
        let ground = driver
            .find_one_by(&selector)
            .await?
            .css("background-color")
            .await?;

        ensure!(
            !ground.contains("rgba(0, 0, 0, 0)"),
            "{selector} has no ground: {ground:?}"
        );
    }

    Ok(())
}

/// **A row of tabs is part of the titlebar, and says which window is up.**
#[tracing::instrument(skip_all)]
pub async fn a_tab_row_is_part_of_the_titlebar(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Two windows in the centre box, so it draws a tab strip at all.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "rules").await?;
    driver.wait_count(".window-tabs .tab", 2).await?;

    // In the titlebar, which is the whole change: a direct child of it, beside
    // the buttons rather than above them.
    driver.wait_count(".window-title > .window-tabs", 1).await?;

    async fn ground(driver: &TestDriver, selector: &str) -> Result<String> {
        driver
            .find_one_by(selector)
            .await?
            .css("background-color")
            .await
    }

    let bar = ground(driver, ".window-title").await?;
    let active = ground(driver, ".window-tabs .tab.active").await?;
    let resting = ground(driver, ".window-tabs .tab:not(.active)").await?;

    ensure!(
        active != bar,
        "the tab that is up is the same colour as the bar it stands in: {active:?}"
    );

    ensure!(
        resting.contains("rgba(0, 0, 0, 0)"),
        "a tab that is not showing has a ground of its own rather than melting \
         into the titlebar: {resting:?}"
    );

    // **A tab is a control**, so it stands as tall as the buttons at the other
    // end of the bar it is in. Compared against one of those rather than against
    // a number, because the number is `$input-height` on a desktop and
    // `$input-height-touch` under a thumb — what has to hold is that a tab is
    // whichever of the two everything else in the row is.
    async fn measured(driver: &TestDriver, selector: &str, property: &str) -> Result<f64> {
        let found = driver.find_all(By::Css(selector)).await?;

        let first = found
            .first()
            .with_context(|| format!("{selector}: nothing to measure"))?;

        let length = first.css(property).await?;

        length
            .trim_end_matches("px")
            .parse()
            .with_context(|| format!("{selector}: {length:?} is not a {property}"))
    }

    async fn tall(driver: &TestDriver, selector: &str) -> Result<f64> {
        measured(driver, selector, "height").await
    }

    // The bar the tabs are in, and a button at the other end of that same bar.
    const BAR: &str = ".window-title:has(.window-tabs)";

    let tab = tall(driver, ".window-tabs .tab.active").await?;
    let btn = tall(driver, &format!("{BAR} .window-btn")).await?;

    ensure!(
        tab == btn,
        "a tab is not the height of a control: tab {tab}, button {btn}"
    );

    // And the bar is bigger than what it holds, which is the room around it.
    let row = tall(driver, BAR).await?;

    ensure!(
        row > tab,
        "a tab fills the titlebar edge to edge: bar {row}, tab {tab}"
    );

    // And what a tab is called survives the row being squeezed to icons, because
    // it is on the tab itself.
    let named = driver
        .find_one_by(".window-tabs .tab.active")
        .await?
        .attr("title")
        .await?;

    ensure!(!named.is_empty(), "a tab carries no name to hover for");

    // **The cross that closes it is a square.** It was a glyph with a little
    // padding either side, so the ground that lights under the pointer was a
    // squat rectangle — which is the one thing on the bar that is not shaped
    // like something to press.
    const CLOSE: &str = ".window-tabs .tab.active .tab-close";

    let down = tall(driver, CLOSE).await?;
    let across = measured(driver, CLOSE, "width").await?;

    ensure!(
        (across - down).abs() < 1.0,
        "the cross that closes a tab is not square: {across} by {down}"
    );

    // Held under the pointer for the picture, since the ground it is being
    // asked about is the one it only wears while it is being aimed at.
    driver.find_one_by(CLOSE).await?.hover().await?;
    driver.snapshot("window-tabs").await?;

    // Squeezed, the names go and the icons stay: what a tab is called is on the
    // tab, so nothing is lost that a hand cannot get back.
    driver.set_window_size(560, 700).await?;

    driver
        .wait_until("the names to give way before the tabs do", async || {
            let tabs = driver.find_all(By::Css(".window-tabs .tab")).await?;
            Ok(tabs.len() == 2)
        })
        .await?;

    driver.snapshot("window-tabs-narrow").await?;

    Ok(())
}

/// **A channel's rules are one press from its strip**, on the row under the one
/// that shows its links.
#[tracing::instrument(skip_all)]
pub async fn a_strips_menu_opens_its_own_rules(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count("[data-window^='rules:']", 0).await?;

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "rules").await?;

    // Narrowed to this port, so it says which channel it is about rather than
    // listing every rule there is. Read off the tab, which is where a window
    // sharing a box carries its name: the rules dock centre with the mixer.
    driver.wait_count("[data-window^='rules:']", 1).await?;
    driver
        .wait_texts(".window-tabs .tab.active .tab-text", ["Rules: input1"])
        .await?;

    // A bus is not wired to the graph at all, so its strip offers none.
    driver.raise_tab("Mixer").await?;
    driver.press_nth(BUS_MENU, 0).await?;
    driver.wait_count("[data-test='rules']", 0).await?;
    Ok(())
}

/// **A mixer given over to a run of routes is that run and nothing else.**
#[tracing::instrument(skip_all)]
pub async fn a_routes_mixer_is_one_run_and_nothing_else(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // The desk has every group and, unlocked, a slot to add to each.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count("[data-test='add-bus']", 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(By::XPath(PORT_MENUS), 0, "sends").await?;
    driver.wait_count(SENDS_TITLE, 1).await?;

    // One group in the routes window: the run it was opened for.
    const ROUTES_GROUPS: &str = "//*[@data-window][.//*[@data-test='sends-title']]//group";

    driver.wait_count(By::XPath(ROUTES_GROUPS), 1).await?;

    // And no bar, so nothing in it to add a bus with or to hide a strip from.
    const ROUTES_BAR: &str = "//*[@data-window][.//*[@data-test='sends-title']]//mix-edit-bar";

    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;

    driver.wait_count(By::XPath(ROUTES_BAR), 0).await?;
    driver
        .wait_count(
            By::XPath("//*[@data-window][.//*[@data-test='sends-title']]//*[@data-test='add-bus']"),
            0,
        )
        .await?;

    // Unlocking it still does what it is for: every route that *could* be wired
    // is drawn, each with the button that would wire it.
    driver.wait_count(By::XPath(ROUTES_GROUPS), 1).await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;
    driver
        .wait_count(&format!("{INPUT_STRIPS} {STRIP_LINK}"), 1)
        .await?;

    Ok(())
}

/// **Removing a strip is asked about, from inside the menu that armed it.**
#[tracing::instrument(skip_all)]
pub async fn removing_a_strip_is_asked_about_from_its_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver.press_nth(PORT_TOOLS, 0).await?;
    driver
        .find_one_by("[data-test='strip-remove']")
        .await?
        .click()
        .await?;

    // The question, and what it costs — which is the whole reason it is asked.
    driver.wait_count("[data-test='confirm-cost']", 1).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver
        .find_one_by("[data-test='strip-remove-confirm']")
        .await?
        .click()
        .await?;

    driver.wait_count(INPUT_PORTS, 0).await?;
    Ok(())
}

/// A paged group says which strips are on each page and is turned by pressing
/// one, beside the strips rather than in the heading above them. The buttons are
/// a way *between* pages rather than part of the arrangement, so unlike the edit
/// bar they stay once the controller is locked again.
#[tracing::instrument(skip_all)]
pub async fn a_paged_group_names_its_pages_beside_the_strips(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // Five inputs at four to a page, so the last page holds the one left
    // over and has to say so. One at a time: the slot is redrawn as each
    // port arrives, and a press aimed at the node it replaced is a press
    // that lands nowhere.
    for expected in 1..=5 {
        driver
            .find_one_by("[data-test='add-input']")
            .await?
            .click()
            .await?;

        driver.wait_count(INPUT_PORTS, expected).await?;
    }

    // Unpaged, there is nothing to turn.
    driver.wait_count(PAGE, 0).await?;

    driver
        .find_one_by("[data-test='page-size-4']")
        .await?
        .click()
        .await?;

    // Two pages, each named for the strips on it, and the last one for the
    // one strip left over rather than for the four slots it had room for.
    driver.wait_texts(PAGE, ["1-4", "5"]).await?;

    driver.wait_count(INPUT_PORTS, 4).await?;
    driver.wait_count(PAGE_ACTIVE, 1).await?;

    // The last page holds the one strip it is named after.
    driver.find_all(By::Css(PAGE)).await?[1].click().await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    // Locked, the controller is faders, but a fader on another page is still
    // reachable, so the column stays where the edit bar goes.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(EDIT_BAR, 0).await?;
    driver.wait_count(PAGE, 2).await?;

    driver.find_all(By::Css(PAGE)).await?[0].click().await?;
    driver.wait_count(INPUT_PORTS, 4).await?;
    Ok(())
}

/// Which page a run is turned to is part of what the view shows, so it is
/// stored with the rest of it: a session is one arrangement looked at from
/// however many screens are on it, and a page turned on one of them is not a
/// fact about that browser.
#[tracing::instrument(skip_all)]
pub async fn a_turned_page_is_remembered_across_a_reload(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // Five at four to a page, so there is a second page to be on. One at a
    // time: the slot is redrawn as each port arrives.
    for expected in 1..=5 {
        driver
            .find_one_by("[data-test='add-input']")
            .await?
            .click()
            .await?;

        driver.wait_count(INPUT_PORTS, expected).await?;
    }

    driver
        .find_one_by("[data-test='page-size-4']")
        .await?
        .click()
        .await?;

    driver.wait_texts(PAGE, ["1-4", "5"]).await?;
    driver.find_all(By::Css(PAGE)).await?[1].click().await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    // Back on the page it was left on, holding the one strip that page is
    // named after, and not on the first, which is where a controller that had
    // forgotten would come up.
    driver.wait_texts(PAGE, ["1-4", "5"]).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    // Turning back is remembered the same way round.
    driver.find_all(By::Css(PAGE)).await?[0].click().await?;
    driver.wait_count(INPUT_PORTS, 4).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(INPUT_PORTS, 4).await?;

    Ok(())
}

/// What a mixer's inputs section has been given over to is part of what that
/// view *shows*, so it is stored with the rest of it rather than held as
/// interaction state beside the lock: a mixer given over to a bus's sends is
/// being used that way for as long as that bus is being worked on, and a controller
/// that came back showing its inputs is a controller that forgot what it was set
/// to.
#[tracing::instrument(skip_all)]
pub async fn send_to_fader_is_remembered_across_a_reload(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // One input, so the section has something in it either way and what
    // comes back is not simply an empty column both times.
    driver.find_one_by(EDIT).await?.click().await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .click()
        .await?;

    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.wait_count(SENDS_TITLE, 0).await?;
    driver.strip_menu(BUS_MENU, 0, "receives").await?;
    driver.wait_count(SENDS_TITLE, 1).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    // The sends mixer comes back, because what it is showing is stored with
    // the rest of what a view shows and the window is named after it.
    driver.wait_count(SENDS_TITLE, 1).await?;

    // The inputs come back too: they were never given up, which is the point
    // of the sends being a mixer of their own. Behind the routes tab it shares
    // a box with, so it is brought forward to be read.
    driver.raise_tab("Mixer").await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    // Closing it takes both halves: the window, and the view it was named
    // after. Left behind, the view is read again on the next join and a
    // mixer reopens for a bus nobody asked about.
    driver.raise_tab("Fed by: main").await?;
    driver.find_one_by_xpath(SENDS_CLOSE).await?.click().await?;
    driver.wait_count(SENDS_TITLE, 0).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver.wait_count(SENDS_TITLE, 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;

    Ok(())
}

/// A strip drawn in the sends section is still a strip: it stands beside the
/// bus strips in the group next to it, so it has to be the same height as them.
/// What makes that true is the chain rail, which every strip keeps and which
/// expands to take up whatever controls that strip does not have.
#[tracing::instrument(skip_all)]
pub async fn a_send_strip_is_the_same_height_as_the_strips_beside_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // One input to send from, then the sends section showing it.
    driver.find_one_by(EDIT).await?.click().await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;
    driver.strip_menu(BUS_MENU, 0, "receives").await?;

    // Unlocked, so the unrouted input is drawn: this is about how tall a
    // send strip is, and there has to be one to measure.
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;

    let send = driver
        .find_one_by(INPUT_STRIPS)
        .await?
        .prop("offsetHeight")
        .await?;

    let bus = driver
        .find_one_by_xpath(SENDS_BUS)
        .await?
        .prop("offsetHeight")
        .await?;

    ensure!(
        send == bus && !send.is_empty(),
        "a send strip is {send}px beside a bus strip of {bus}px"
    );

    Ok(())
}

/// A send strip is the input port's own strip, so it is still an input strip: it
/// can be hidden from the view and taken off the controller, just as it can in the
/// inputs column. Losing those made the same port removable in one mixer and not
/// in the other, which is a controller lying about what it is showing.
#[tracing::instrument(skip_all)]
pub async fn a_send_strip_keeps_the_controls_an_input_strip_has(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("strip[data-target-type='port']", 1)
        .await?;

    // What the input strip offers while unlocked, both of them in its own
    // menu rather than costing the column a row.
    driver.press_nth(PORT_TOOLS, 0).await?;
    driver.wait_count(STRIP_SHOWN, 1).await?;
    driver.wait_count("[data-test='strip-remove']", 1).await?;
    driver.close_menu().await?;

    driver.strip_menu(BUS_MENU, 0, "receives").await?;

    // The sends mixer comes up locked, and locked it draws only what is
    // routed — which is nothing yet. Its own pencil is what puts every input
    // there with the button that would route it.
    driver.find_one_by_xpath(SENDS_EDIT).await?.click().await?;
    driver.wait_count(INPUT_STRIPS, 1).await?;

    // And the same strip in the sends mixer offers exactly the same, out of
    // the same menu.
    driver.press_nth(SEND_TOOLS, 0).await?;
    driver.wait_count(STRIP_SHOWN, 1).await?;
    driver.wait_count("[data-test='strip-remove']", 1).await?;

    Ok(())
}

/// No mixer is special: another is opened from the toolbar, which is the
/// only thing that can work once the workspace is empty, and two of them share
/// the centre as tabs.
#[tracing::instrument(skip_all)]
pub async fn the_status_bar_opens_another_mixer(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // One mixer, so the centre has nothing to tab between.
    driver.wait_count(".window-tabs .tab", 0).await?;

    // And with no tab naming it, the panel names itself.
    driver
        .wait_count("[data-window^='mix:'] .window-title-text", 1)
        .await?;

    driver.add_mixer().await?;

    // Two now, taking turns in the centre.
    driver.wait_count(".window-tabs .tab", 2).await?;

    // The one in front is named on its tab, so its titlebar does not name it
    // a second time directly underneath. The titlebar itself stays — it is
    // what the buttons and the grab handle are — which is why this counts the
    // name rather than the row.
    driver
        .wait_count("[data-window^='mix:'] .window-title-text", 0)
        .await?;
    driver
        .wait_count("[data-window^='mix:'] .window-title", 1)
        .await?;

    // And pressing the one that is not showing brings it forward.
    //
    // This is worth asserting because it broke *silently* and looked like
    // nothing at all: the press raised the window its tab named and was
    // then caught on the way up by the box the strip was drawn inside,
    // which raised whatever was already in front and put it straight back.
    // The tabs were there, they were tinted, and they did nothing.
    let background = driver
        .find_one_by(".window-tabs .tab:not(.active) .tab-text")
        .await?;
    let name = background.text().await?;
    background.click().await?;

    driver
        .wait_texts(".window-tabs .tab.active .tab-text", [name.as_str()])
        .await?;

    // And the controller can be closed like any other window, first one
    // included: back to a single tabless mixer.
    driver
        .find_one_by(".window-tabs .tab.active")
        .await?
        .click()
        .await?;

    Ok(())
}

/// Every window the toolbar can open is a **named row of one menu**, grouped
/// by what it is about, and a row says in words what its picture opens.
#[tracing::instrument(skip_all)]
pub async fn the_status_bar_opens_every_window_from_one_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // One button, and nothing else in the bar standing for a window.
    driver
        .wait_count("[data-test='toolbar-windows']", 1)
        .await?;
    driver.wait_count("menu", 0).await?;

    driver.press_nth("[data-test='toolbar-windows']", 0).await?;

    // Five sections, each named for what its rows have in common. It was three:
    // a heading over the desk, a heading over a single row, and a heading over
    // everything else livemix had.
    driver
        .wait_texts(
            "menu menu-label",
            [
                "The desk",
                "Routing",
                "Control surfaces",
                "Underneath",
                "livemix",
            ],
        )
        .await?;

    // Every row, in the order the sections above put them. Read down, routing
    // is a pair: the one matrix, and the wiring around a detector.
    //
    // It used to be four — in, through, out, and the inspector — because the
    // way in and the way out were windows of their own. `122e4ac6` folded both
    // into the matrix, so `window-graph-inputs` and `window-graph-outputs` no
    // longer exist and the path a signal takes is read on one grid instead of
    // across three windows.
    //
    // *Mixer* and *Surface* are named for the thing rather than for the act:
    // neither opens a window, both lead into the run of what has been made, and
    // a row saying "New mixer" is a row with no way back to the mixer built
    // yesterday.
    //
    // *Underneath* is three answers about what is really there, in that order:
    // what the graph publishes, what livemix stored, and what it has been
    // saying. The section after it is livemix itself.
    //
    // Help is last and is the one row here that is not a window: there is no
    // panel to open, so nothing marks it and pressing it puts the manual over
    // the workspace. See `help.rs`.
    driver
        .wait_texts(
            "menu .menu-item",
            [
                "Mixer",
                "Surface",
                "Tracks",
                "Routing",
                "Rules",
                "Controllers",
                "MIDI mappings",
                "MIDI traffic",
                "Inspector",
                "Stored settings",
                "Log",
                "Settings",
                "Help",
            ],
        )
        .await?;

    // Nothing is marked yet: none of these windows is part of the layout
    // livemix ships.
    driver.wait_count("menu .menu-item.active", 0).await?;

    driver.press_nth("[data-test='toolbar-routing']", 0).await?;

    // The press opens the window and takes the menu with it.
    driver.wait_count("[data-window^='routing:']", 1).await?;
    driver.wait_count("menu", 0).await?;

    // And the row for it is marked the next time the menu is opened, which
    // is the model being read back rather than the press being remembered.
    driver.press_nth("[data-test='toolbar-windows']", 0).await?;
    driver
        .wait_texts("menu .menu-item.active", ["Routing"])
        .await?;

    Ok(())
}

/// A fader's travel is the whole point of a mixer, so a strip takes the height
/// of the window it is in rather than the height of its own controls.
#[tracing::instrument(skip_all)]
pub async fn strips_fill_the_height_of_the_window_they_are_in(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    // Taller than the strips need, so that "sized by content" and "sized by
    // the window" are two different answers.
    driver.set_window_size(1280, 1400).await?;
    driver.wait_page("page-mix").await?;

    let inner = driver
        .find_one_by("workspace")
        .await?
        .prop("clientHeight")
        .await?
        .parse::<f64>()?;

    let groups = driver
        .find_one_by("groups")
        .await?
        .prop("offsetHeight")
        .await?
        .parse::<f64>()?;

    ensure!(inner > 0.0, "the controller has no height at all");

    // The strips take everything the workspace has but its own padding.
    ensure!(
        groups / inner > 0.9,
        "the strips come to {groups}px in a {inner}px controller, so they are \
             sized by their own controls rather than by the window"
    );

    Ok(())
}

/// Every mixer closes, the last one included. It was unconditionally present
/// for a while, so the close button took it out of the open set and the render
/// put it straight back: a button that did nothing.
#[tracing::instrument(skip_all)]
pub async fn the_last_mixer_can_be_closed(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.wait_count("workspace", 1).await?;

    driver
        .find_one_by(".window .window-btn[title='Close']")
        .await?
        .click()
        .await?;

    // Gone, and the workspace with it.
    driver.wait_count("workspace", 0).await?;

    // And the toolbar brings one back, which is the only way left.
    driver.add_mixer().await?;

    driver.wait_count("workspace", 1).await?;
    Ok(())
}

/// A maximized window is drawn over the whole workspace, so nothing else in it
/// can be seen.
#[tracing::instrument(skip_all)]
pub async fn a_maximized_window_covers_the_workspace(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    // A second window, so there is something behind the first to cover.
    driver.open_window("toolbar-settings").await?;

    driver.wait_count("[data-window='settings']", 1).await?;

    let row = driver.find_one_by(".workspace-row").await?;
    let width = row.prop("clientWidth").await?.parse::<f64>()?;
    let height = row.prop("clientHeight").await?.parse::<f64>()?;

    ensure!(width > 0.0 && height > 0.0, "the workspace has no size");

    driver.add_mixer().await?;

    driver.wait_count(".window-tabs .tab", 2).await?;

    driver
        .press_nth("[data-window^='mix:'] [data-test='window-maximize']", 0)
        .await?;

    driver.wait_count(".window-maximized", 1).await?;

    let box_ = driver.find_one_by(".window-maximized").await?;
    let covered_w = box_.prop("offsetWidth").await?.parse::<f64>()?;
    let covered_h = box_.prop("offsetHeight").await?.parse::<f64>()?;

    ensure!(
        covered_w >= width && covered_h >= height,
        "a maximized window is {covered_w}x{covered_h} in a {width}x{height} \
             workspace, so what is behind it is still on screen"
    );

    // And it paints what it covers: only the panel has a background of its own, so
    // a maximized box with tabs left a band of nothing across the top through
    // which the window behind could be read.
    let ground = box_.css("background-color").await?;

    ensure!(
        !ground.contains("rgba(0, 0, 0, 0)") && ground != "transparent",
        "a maximized window has no ground of its own ({ground}), so what is \
             behind its tab strip shows through it"
    );

    Ok(())
}

/// The tabs of a box, and the ghost of where a dragged one would land.
const TABS: &str = ".window-tabs .tab";
const TAB_GHOST: &str = ".window-tabs .tab-ghost";
const TAB_TEXT: &str = ".window-tabs .tab:not(.tab-ghost) .tab-text";
const FIRST_TAB: &str = ".window-tabs .tab:first-child";

/// **A tab being dragged along its own row gives its place to its own ghost.**
#[tracing::instrument(skip_all)]
pub async fn a_tab_dragged_along_its_row_is_replaced_by_its_ghost(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Two mixers, taking turns in the centre.
    driver.add_mixer().await?;

    driver.wait_count(TABS, 2).await?;

    let names = driver.find_all_texts(TAB_TEXT).await?;
    ensure!(names.len() == 2, "expected two tabs: {names:?}");

    // Nothing is being dragged, so there is no ghost.
    driver.wait_count(TAB_GHOST, 0).await?;

    // The first tab, carried past the second. Held down, so what the row
    // draws mid-gesture is what is being asked about.
    let width = driver
        .find_one_by(FIRST_TAB)
        .await?
        .prop("offsetWidth")
        .await?
        .parse::<f64>()?;

    driver
        .find_one_by(FIRST_TAB)
        .await?
        .drag_by(width as i64 + 8, 0)
        .await?;

    // One ghost, and still two tabs in the row: the one that is not moving,
    // and the ghost standing where the one that is would land.
    driver.wait_count(TAB_GHOST, 1).await?;
    driver.wait_count(TABS, 2).await?;

    // Which is to say the tab being carried is *not* also drawn. It was, and
    // the row read as three things for a box that holds two.
    let showing = driver.find_all_texts(TAB_TEXT).await?;

    ensure!(
        showing.len() == 1 && showing[0] == names[1],
        "the tab being dragged is still in the row: {showing:?}"
    );

    driver.drop_held().await?;

    // Dropped, the row is two tabs again and in the other order.
    driver.wait_count(TAB_GHOST, 0).await?;
    driver
        .wait_texts(TAB_TEXT, [names[1].as_str(), names[0].as_str()])
        .await?;

    Ok(())
}

/// **A window's titlebar is the drop region, not the window — and what it offers
/// is the tab it would make.**
#[tracing::instrument(skip_all)]
pub async fn a_titlebar_is_the_drop_region_and_the_body_is_not(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const JOINING: &str = ".window-joining";
    const SETTINGS: &str = "[data-window='settings']";

    driver.wait_page("page-mix").await?;

    // A second box, in a dock of its own: the mixer takes the centre and the
    // settings the right, so there is a whole window to aim at that is not the
    // one being carried.
    driver.open_window("toolbar-settings").await?;
    driver.wait_count(SETTINGS, 1).await?;

    let bar = driver
        .find_one_by(&format!("{SETTINGS} .window-title"))
        .await?
        .rect()
        .await?;

    let body = driver
        .find_one_by(&format!("{SETTINGS} .window-panel"))
        .await?
        .rect()
        .await?;

    let carried = driver
        .find_one_by("[data-window^='mix:'] .window-title")
        .await?;
    let from = carried.rect().await?.icenter();

    // Into the middle of the settings panel, which is a long way below its bar.
    let into = (
        (body.x + body.width / 2.0) as i64,
        (body.y + body.height / 2.0) as i64,
    );

    carried.drag_by(into.0 - from.0, into.1 - from.1).await?;

    // Nothing is offered over the body: no ring, and no strip grown to put a
    // ghost in.
    driver.wait_count(JOINING, 0).await?;
    driver.wait_count(TAB_GHOST, 0).await?;

    // And now up onto the bar, without letting go: the same window, the same
    // gesture, and this time an offer.
    let onto = ((bar.x + bar.width / 2.0) as i64, bar.icenter().1);

    driver.move_held(onto.0 - into.0, onto.1 - into.1).await?;

    // **The offer is the tab it would make.** The box held one window and had no
    // strip; being aimed at, it grows one — the window it holds, and the ghost
    // of the one being carried beside it — which is exactly what the row shows
    // when a tab is dragged along it.
    driver
        .wait_count(&format!("{SETTINGS} {TAB_GHOST}"), 1)
        .await?;

    // The camera for the offer. Left in: what this change is *about* is what the
    // offer looks like, and a count of ghosts cannot say whether the strip it
    // grew reads as a row of tabs.
    driver.snapshot("tab-drop-offer").await?;

    // Said on the bar and nowhere else. A ring on the panel is the offer the
    // body does not answer for.
    driver
        .wait_count(&format!(".window-panel{JOINING}"), 0)
        .await?;

    // And the offer is good: dropped there, the two take turns in one box.
    // Which box that is answers to the window now in *front* of it, so it is
    // asked for by the row rather than by the name it was aimed at.
    driver.drop_held().await?;
    driver.wait_count(JOINING, 0).await?;
    driver.wait_count(TAB_GHOST, 0).await?;
    driver.wait_count(TABS, 2).await?;

    Ok(())
}

/// **A window opened while one is maximized joins it as a tab.**
#[tracing::instrument(skip_all)]
pub async fn a_window_opened_over_a_maximized_one_joins_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    // One mixer in the centre, maximized, and nothing else open.
    driver.wait_count(".window-tabs .tab", 0).await?;
    driver
        .press_nth("[data-window^='mix:'] [data-test='window-maximize']", 0)
        .await?;
    driver.wait_count(".window-maximized", 1).await?;

    // Anything opened from the toolbar. The settings dock to the side,
    // which is the case worth testing: without this it would open where the
    // maximized mixer is covering.
    driver.open_window("toolbar-settings").await?;

    driver.wait_count("[data-window='settings']", 1).await?;

    // In the maximized box, taking turns with the mixer.
    driver
        .wait_count(".window-maximized .window-tabs .tab", 2)
        .await?;

    // And there is still exactly one box drawn over the workspace, rather
    // than a second one stacked on top of it.
    driver.wait_count(".window-maximized", 1).await?;

    Ok(())
}

/// **A titlebar answers a drop over the whole of itself, tabs or no tabs.**
#[tracing::instrument(skip_all)]
pub async fn a_titlebar_past_its_tabs_still_offers_a_tab(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const CENTER_BAR: &str = ".workspace-center .window-title";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    // A box of two in the centre, which is where a titlebar is wide enough for
    // there to *be* a past-the-tabs to aim at. No drag needed to make one: the
    // tracks window opens into the centre, and a window opens as a tab of
    // whatever is already at the top of its dock.
    driver.open_window("toolbar-tracks").await?;
    driver
        .wait_count(&format!("{CENTER_BAR} {TABS}"), 2)
        .await?;

    // And a third window to carry, in a dock of its own.
    driver.open_window("toolbar-settings").await?;
    driver.wait_count("[data-window='settings']", 1).await?;

    // The room in that bar between the end of the tabs and the buttons at the
    // far end, which is what the drop used to fall straight through.
    let tabs = driver
        .find_one_by(&format!("{CENTER_BAR} .window-tabs"))
        .await?
        .rect()
        .await?;

    let actions = driver
        .find_one_by(&format!("{CENTER_BAR} .window-actions"))
        .await?
        .rect()
        .await?;

    let gap = actions.x - (tabs.x + tabs.width);

    // **The premise, asserted.** A bar whose tabs reach its buttons has no
    // past-the-tabs in it, and a test aiming at one would be aiming at a tab and
    // passing for the wrong reason.
    ensure!(
        gap > 16.0,
        "the centre's tabs reach its buttons, so there is no bare titlebar to \
         aim at: tabs end at {}, buttons begin at {}",
        tabs.x + tabs.width,
        actions.x
    );

    let bare = (
        (tabs.x + tabs.width + gap / 2.0) as i64,
        (tabs.y + tabs.height / 2.0) as i64,
    );

    // By the name, not the middle of the bar: on a side dock's narrow titlebar the
    // middle is one of the buttons. The name fills what the buttons leave, so it is
    // what a hand takes hold of.
    let carried = driver
        .find_one_by("[data-window='settings'] .window-title-text")
        .await?;

    let from = carried.rect().await?.icenter();
    carried.drag_by(bare.0 - from.0, bare.1 - from.1).await?;

    // The offer is the tab it would make, in the row it would join.
    driver
        .wait_count(&format!("{CENTER_BAR} {TAB_GHOST}"), 1)
        .await?;

    // And not a box standing up beside it, which is what the bare bar answered
    // before: a drop region is drawn for that and for nothing else.
    driver.wait_count(DROP_REGION, 0).await?;

    driver.snapshot("titlebar-past-tabs-offer").await?;

    driver.drop_held().await?;
    driver
        .wait_count(&format!("{CENTER_BAR} {TABS}"), 3)
        .await?;

    Ok(())
}

/// **The playhead reads the same wherever it is drawn.**
#[tracing::instrument(skip_all)]
pub async fn the_playhead_reads_the_same_in_both_places(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // The tracks window, so there are two of them on screen.
    driver.open_window("toolbar-tracks").await?;

    driver
        .wait_count("[data-test='transport-clock']", 2)
        .await?;

    let clocks = driver
        .find_all(By::Css("[data-test='transport-clock']"))
        .await?;

    let mut seen = Vec::new();

    for clock in &clocks {
        let mut style = Vec::new();

        for property in ["font-weight", "font-family", "font-size", "color"] {
            style.push(clock.css(property).await?);
        }

        seen.push(style);
    }

    ensure!(
        seen.windows(2).all(|pair| pair[0] == pair[1]),
        "the playhead is set differently depending on where it is drawn: {seen:?}"
    );

    // And it is set apart from the text around it, which is what a reading
    // has to be: the bar no longer shouts, so this has to say so itself.
    let weight = seen
        .first()
        .and_then(|style| style.first())
        .cloned()
        .unwrap_or_default();

    ensure!(
        weight.parse::<u32>().is_ok_and(|weight| weight > 400),
        "the playhead is set in the body weight, so it reads as prose: {weight:?}"
    );

    Ok(())
}

/// **A strip is what a hand reaches for while a mix is running, and nothing
/// else.**
#[tracing::instrument(skip_all)]
pub async fn a_strips_settings_are_behind_its_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    /// Everything that moved, by the `data-test` each carries wherever it is
    /// drawn. The trim is a `rotary`, and a mono input has exactly the one.
    const MOVED: [&str; 7] = [
        "config",
        "routes-in",
        "routes-out",
        "receives",
        "sends",
        "polarity",
        "rotary",
    ];

    /// The tap point, which is drawn as the settings widget in a menu rather
    /// than as the bare glyph a strip's rail has room for.
    const METER_TAP: &str = "meter-tap";

    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // The strip itself carries one of them: the button that opens the rest.
    driver.wait_count(PORT_MENU, 1).await?;

    // Mute and solo are a pair; arming is not one of them. A row divides its line
    // equally, so a third button would cost each of the other two a third of a
    // strip sixty-four pixels wide.
    driver
        .wait_count(
            "strip[data-target-type='port'] \
             row:has([data-test='mute']):has([data-test='solo'])",
            1,
        )
        .await?;

    driver
        .wait_count(
            "strip[data-target-type='port'] \
             row:has([data-test='record']):not(:has([data-test='mute']))",
            1,
        )
        .await?;

    for test in MOVED.into_iter().chain([METER_TAP]) {
        driver
            .wait_count(&format!("strip [data-test='{test}']"), 0)
            .await?;
    }

    // And what it opens holds every one of them.
    driver.press_nth(PORT_MENU, 0).await?;

    for test in MOVED.into_iter().chain([METER_TAP]) {
        driver
            .wait_count(&format!("menu [data-test='{test}']"), 1)
            .await?;
    }

    every_block_is_a_button(driver).await?;

    // The camera for the menu's own shape — which sections it is in, and what a
    // knob centred under its heading looks like beside a run of blocks. Left in:
    // this test is about the layout, so the next person with a question about it
    // should be able to answer it by setting a variable. See `snapshot`.
    driver.snapshot("strip-menu").await?;

    // Every line of the menu starts in the same place, headed sections included. A
    // knob is the one thing that does not size itself, taking a share of its row
    // and centring its dial. Asserted as the left edges rather than a
    // `justify-content`, since lining up is the claim.
    let polarity = driver
        .find_one_by("menu [data-test='polarity']")
        .await?
        .rect()
        .await?;

    let trim = driver.find_one_by("menu .rotary").await?.rect().await?;

    ensure!(
        (polarity.x - trim.x).abs() < 1.0,
        "the polarity button starts at {} and the trim knob at {}",
        polarity.x,
        trim.x
    );

    // And the two are what they say they are, in the order the menu reads: what
    // is done to the signal, then where it is read from.
    driver
        .wait_texts("menu menu-label", ["Polarity", "Levels", "Metered from"])
        .await?;

    // **And the menu divides where it says it does.** The run that takes the
    // strip away stands apart from everything above it, and what says so is a
    // `<separator />` in the markup rather than a border grown out of whichever
    // section happened to be last — which is what three rules used to do, each
    // firing off adjacency, so a section that comes and goes divided the menu in
    // one state and not the other. Counted rather than looked at, since the rule
    // is a hairline and a snapshot cannot tell one missing from one drawn.
    driver.wait_count("menu separator", 1).await?;

    Ok(())
}

/// **Every block in the open menu is drawn as a button.**
///
/// The menu being open is asked of its rows rather than of its blocks: what is
/// left as a block is the controls, and a menu can honestly hold none of them -
/// a bus has no polarity and no taps, so its menu is presses all the way down.
async fn every_block_is_a_button(driver: &TestDriver) -> Result<()> {
    let rows = driver.find_all(By::Css("menu .menu-item")).await?;
    ensure!(!rows.is_empty(), "the menu is not open");

    let blocks = driver.find_all(By::Css("menu block")).await?;

    for block in blocks {
        let ground = block.css("background-color").await?;

        ensure!(
            !ground.is_empty() && !ground.contains("rgba(0, 0, 0, 0)"),
            "a block in the menu has no ground: {ground:?} on {:?}",
            block.attr("data-test").await?,
        );
    }

    Ok(())
}

/// **A name too long for the band is set smaller, not cut off.**
#[tracing::instrument(skip_all)]
pub async fn a_long_name_is_fitted_to_the_strip(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    /// The bus strip's name, and the field that renames it.
    const BUS_NAME: &str = "strip[data-target-type='bus'] channel > span:not(.icon)";
    const CONFIG_NAME: &str = "[data-test='config-name']";

    /// Long enough to be past any reasonable fit, and a name somebody might
    /// really give a bus.
    const LONG: &str = "drums bus with everything on it";

    /// The floor, which is `$font-size-xs`. A name nobody can read is not a name
    /// that fits, so past this it is clipped instead — and this is what says the
    /// fitting has a bottom rather than shrinking away to nothing.
    const FLOOR: f64 = 8.0;

    async fn size(driver: &TestDriver, selector: &str) -> Result<f64> {
        let value = driver.find_one_by(selector).await?.css("font-size").await?;

        value
            .trim_end_matches("px")
            .parse::<f64>()
            .with_context(|| format!("reading a font size from {value:?}"))
    }

    driver.wait_page("page-mix").await?;
    driver.wait_texts(BUS_NAME, ["main"]).await?;

    // Four characters fit, so this is the size everything else on the strip is
    // set in and nothing has been fitted yet.
    let short = size(driver, BUS_NAME).await?;

    driver.strip_menu(BUS_MENU, 0, "config").await?;

    let field = driver.find_one_by(CONFIG_NAME).await?;
    field.clear().await?;
    field.send_keys(&format!("{LONG}\u{e007}")).await?;

    driver.wait_texts(BUS_NAME, [LONG]).await?;

    let long = size(driver, BUS_NAME).await?;

    ensure!(
        long < short,
        "a name five times too long for the band is set at {long}px, the same as \
         the {short}px a name that fits is given"
    );

    ensure!(
        long >= FLOOR,
        "the name is set at {long}px, which is past the floor a name stops \
         shrinking at and starts being clipped at"
    );

    Ok(())
}

/// **A block is a control a hand can reach without a pointer.**
#[tracing::instrument(skip_all)]
pub async fn a_strips_controls_can_be_reached_by_keyboard(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const MENU: &str = "menu";
    const MUTE: &str = "strip[data-target-type='port'] block[data-test='mute']";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth("[data-test='add-input']", 0).await?;
    driver.wait_count(INPUT_PORTS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // A block that can be pressed says what it is and stands in the tab order.
    let mute = driver.find_one_by(MUTE).await?;

    ensure!(
        mute.attr("role").await? == "button" && mute.attr("tabindex").await? == "0",
        "a strip's mute is not a control anything but a pointer can find"
    );

    // And Enter presses it. Read back off `aria-pressed`, which is what the
    // switch says about itself and what a screen reader is given.
    let before = mute.pressed().await?;

    mute.focus().await?;
    driver.press_key(Key::Return).await?;

    driver
        .wait_until("the mute to answer a key", async || {
            Ok(driver.find_one_by(MUTE).await?.pressed().await? != before)
        })
        .await?;

    // And now the arrows walk a strip's menu, which is a run of blocks: they
    // found nothing there while a block was a thing with an `onclick` and no
    // place in the tab order.
    driver.press_nth(PORT_MENU, 0).await?;
    driver.wait_count(MENU, 1).await?;

    driver.press_key(Key::Down).await?;
    let first = driver.focused_test().await?;

    driver.press_key(Key::Down).await?;
    let second = driver.focused_test().await?;

    ensure!(
        first.is_some() && first != second,
        "the arrows did not walk a strip's menu: {first:?} then {second:?}"
    );

    driver.press_key(Key::Escape).await?;
    driver.wait_count(MENU, 0).await?;

    Ok(())
}

/// **The arrows walk a menu by its rows, not by every button in one.**
///
/// A made thing's row is a name with the things done to it beside it — its
/// colour, the way to send it to another session, the bin — and all four of
/// those are buttons. Walking every one of them meant a press of Down moved a
/// quarter of a row: passing three mixers took twelve presses, nine of them
/// landing on something nobody was arrowing towards. See `menu-identity`, which
/// is the shape that means "one answer with operations attached", and
/// `ContextMenu::walk`, which is where the rule lives.
#[tracing::instrument(skip_all)]
pub async fn the_arrows_walk_a_menu_by_rows_not_by_buttons(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MENU: &str = "menu";
    const OPEN: &str = "mixers-open";
    const SEND: &str = "mixers-send";
    const FORGET: &str = "mixers-forget";

    driver.wait_page("page-mix").await?;

    // The run of mixers, where every row is a `menu-identity`.
    driver.open_windows_run("toolbar-mixers").await?;
    driver.wait_count(MENU, 1).await?;
    driver
        .wait_count(&format!("[data-test='{OPEN}']"), 1)
        .await?;

    // Round the whole menu more than once, so a stop that would only be reached
    // coming back around is still caught.
    let mut stops = Vec::new();

    for _ in 0..8 {
        driver.press_key(Key::Down).await?;
        stops.push(driver.focused_test().await?);
    }

    // The row itself is a stop, or the arrows do not reach the mixers at all.
    ensure!(
        stops.iter().any(|stop| stop.as_deref() == Some(OPEN)),
        "the arrows never reached a mixer's own row: {stops:?}"
    );

    // And what is done *to* the mixer is not a stop. Those are Tab's, which is
    // the division every other menu on the desktop draws.
    ensure!(
        !stops
            .iter()
            .any(|stop| matches!(stop.as_deref(), Some(SEND) | Some(FORGET))),
        "the arrows stopped on a row's trailing controls rather than passing \
         the row: {stops:?}"
    );

    driver.press_key(Key::Escape).await?;
    driver.wait_count(MENU, 0).await?;

    Ok(())
}

/// The workspace, and the pieces of it a drop is aimed at.
const WORKSPACE: &str = ".workspace-row";
const WORKSPACE_CENTER: &str = ".workspace-center";
const LEFT_DOCK: &str = ".window-dock-left";
const RIGHT_DOCK: &str = ".window-dock-right";

/// Where a drop would land, standing in the column as the box it would become.
const DROP_REGION: &str = ".window-dock-drop-region";

/// **A drop is previewed by the room it takes, not by an outline around a dock.**
#[tracing::instrument(skip_all)]
pub async fn a_drop_region_stands_where_the_window_would_land(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    // One mixer, in the centre, and so nothing offered anywhere.
    driver.wait_count(DROP_REGION, 0).await?;

    let row = driver.find_one_by(WORKSPACE).await?.rect().await?;
    let before = driver.find_one_by(WORKSPACE_CENTER).await?.rect().await?;

    let carried = driver
        .find_one_by("[data-window^='mix:'] .window-title")
        .await?;

    let from = carried.rect().await?.icenter();

    // The middle of the screen first, which is the deadzone: a drag has to be
    // able to cross the workspace without being offered a dock at every point
    // of it.
    let middle = (
        (row.x + row.width / 2.0) as i64,
        (row.y + row.height / 2.0) as i64,
    );

    carried
        .drag_by(middle.0 - from.0, middle.1 - from.1)
        .await?;

    driver.wait_count(DROP_REGION, 0).await?;

    // And now to the left edge, which is what asks for a dock that is not there.
    let edge = ((row.x + 12.0) as i64, middle.1);

    driver
        .move_held(edge.0 - middle.0, edge.1 - middle.1)
        .await?;

    driver
        .wait_count(&format!("{LEFT_DOCK} {DROP_REGION}"), 1)
        .await?;

    // The room the drop takes, taken now. Nothing else on the row says where a
    // window is going as plainly as the controller making space for it.
    driver
        .wait_until("the centre to give the new dock its room", async || {
            let now = driver.find_one_by(WORKSPACE_CENTER).await?.rect().await?;
            Ok(now.width < before.width - 1.0)
        })
        .await?;

    // What the region actually looks like standing in the row is the whole
    // reason this exists; see `TestDriver::snapshot`.
    driver.snapshot("window-drop-region-empty-dock").await?;

    // The region is what the pointer is now inside of, so the offer has to
    // survive the pointer being there: a band pinned to the edge would collapse
    // the very ghost it had just put up.
    let region = driver
        .find_one_by(&format!("{LEFT_DOCK} {DROP_REGION}"))
        .await?
        .rect()
        .await?;

    let inside = (
        (region.x + region.width - 8.0) as i64,
        (region.y + region.height / 2.0) as i64,
    );

    driver
        .move_held(inside.0 - edge.0, inside.1 - edge.1)
        .await?;
    driver
        .wait_count(&format!("{LEFT_DOCK} {DROP_REGION}"), 1)
        .await?;

    // Dropped, the mixer is the left dock and the preview is gone.
    driver.drop_held().await?;
    driver.wait_count(DROP_REGION, 0).await?;
    driver
        .wait_count(&format!("{LEFT_DOCK} > .window"), 1)
        .await?;

    Ok(())
}

/// **A drop that puts a window back where it already is does nothing.**
#[tracing::instrument(skip_all)]
pub async fn a_drop_where_the_window_already_is_offers_nothing(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    let row = driver.find_one_by(WORKSPACE).await?.rect().await?;

    let carried = driver
        .find_one_by("[data-window^='mix:'] .window-title")
        .await?;

    let from = carried.rect().await?.icenter();

    // The bottom of the centre, which is where a second box is stood up under
    // the first — and with only one box in the column, under it is where it
    // already is.
    let under = (
        (row.x + row.width / 2.0) as i64,
        (row.y + row.height - 8.0) as i64,
    );

    carried.drag_by(under.0 - from.0, under.1 - from.1).await?;

    driver.wait_count(DROP_REGION, 0).await?;
    driver.wait_count(".window-joining", 0).await?;

    // And the same at the top of it, which is the other half of the same
    // question.
    let over = (under.0, (row.y + 8.0) as i64);
    driver.move_held(over.0 - under.0, over.1 - under.1).await?;

    driver.wait_count(DROP_REGION, 0).await?;

    // Let go, and nothing has happened: the window is docked in the centre, as
    // it was. A drop with nothing to apply must not be read as the drag having
    // left the dock, which is what floats a window.
    driver.drop_held().await?;
    driver.wait_count(".window-floating", 0).await?;
    driver
        .wait_count(".window-dock-center > .window", 1)
        .await?;

    Ok(())
}

/// **A dock already holding a window is divided by a drop below it.**
#[tracing::instrument(skip_all)]
pub async fn a_drop_below_a_docked_window_divides_the_dock(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    // The settings dock to the side, so there is a column with something in it
    // to be divided.
    driver.open_window("toolbar-settings").await?;
    driver
        .wait_count(&format!("{RIGHT_DOCK} > .window"), 1)
        .await?;

    let panel = driver
        .find_one_by(&format!("{RIGHT_DOCK} > .window"))
        .await?
        .rect()
        .await?;

    let carried = driver
        .find_one_by("[data-window^='mix:'] .window-title")
        .await?;

    let from = carried.rect().await?.icenter();

    // The lower half of what is there, which targets the gap under it.
    let under = (
        (panel.x + panel.width / 2.0) as i64,
        (panel.y + panel.height * 0.8) as i64,
    );

    carried.drag_by(under.0 - from.0, under.1 - from.1).await?;

    // Under the box that is there, and not a tab of it: a tab is the titlebar
    // and nothing else.
    driver
        .wait_count(&format!("{RIGHT_DOCK} > {DROP_REGION}:last-child"), 1)
        .await?;
    driver.wait_count(".window-joining", 0).await?;

    // The box gives up half the column to it, which is the column the drop
    // makes.
    driver
        .wait_until("the docked box to give the region its share", async || {
            let now = driver
                .find_one_by(&format!("{RIGHT_DOCK} > .window"))
                .await?
                .rect()
                .await?;

            Ok(now.height < panel.height * 0.75)
        })
        .await?;

    driver.snapshot("window-drop-region-divided-dock").await?;

    // Dropped, the side holds two boxes and neither is a tab of the other.
    driver.drop_held().await?;
    driver.wait_count(DROP_REGION, 0).await?;
    driver
        .wait_count(&format!("{RIGHT_DOCK} > .window"), 2)
        .await?;
    driver.wait_count(TABS, 0).await?;

    Ok(())
}

/// **The middle button closes a window from its titlebar, tabs or no tabs.**
#[tracing::instrument(skip_all)]
pub async fn the_middle_button_closes_a_window_from_its_titlebar(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SETTINGS: &str = "[data-window='settings']";

    driver.wait_page("page-mix").await?;

    // A box of its own, in a dock of its own, with no tab row: the case the
    // gesture could not reach.
    driver.open_window("toolbar-settings").await?;
    driver.wait_count(SETTINGS, 1).await?;
    driver.wait_count(TABS, 0).await?;

    let bar = driver
        .find_one_by(&format!("{SETTINGS} .window-title"))
        .await?;

    driver.middle_click(&bar).await?;
    driver.wait_count(SETTINGS, 0).await?;

    // And the buttons standing in that bar are still their own: a middle press
    // aimed at one of them is not a press on the bar behind it.
    driver.open_window("toolbar-settings").await?;
    driver.wait_count(SETTINGS, 1).await?;

    let maximize = driver
        .find_one_by(&format!("{SETTINGS} [data-test='window-maximize']"))
        .await?;

    driver.middle_click(&maximize).await?;
    driver.wait_count(SETTINGS, 1).await?;

    Ok(())
}

/// **A titlebar maximizes on a second click, and a drag restores it.**
#[tracing::instrument(skip_all)]
pub async fn a_titlebar_maximizes_on_a_second_click_and_a_drag_restores_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MAXIMIZED: &str = ".window-maximized";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    let bar = "[data-window^='mix:'] .window-title";

    driver.wait_count(MAXIMIZED, 0).await?;
    driver.find_one_by(bar).await?.double_click().await?;
    driver.wait_count(MAXIMIZED, 1).await?;

    // A maximized box is flush with the workspace's edges, so its corners have
    // nothing to be corners of: it is laid against its ancestor's padding box, and
    // a radius there shows the page through the notch.
    let cut = driver
        .find_one_by(&format!("{MAXIMIZED} > .window-panel"))
        .await?
        .css("border-top-left-radius")
        .await?;

    ensure!(
        cut == "0px",
        "a maximized window is cut to a corner it does not have: {cut:?}"
    );

    driver.snapshot("window-maximized").await?;

    // And back, which is the half a button that only ever maximized would leave
    // somebody stuck in.
    driver.find_one_by(bar).await?.double_click().await?;
    driver.wait_count(MAXIMIZED, 0).await?;

    // Maximized again, and this time carried into the left dock: the drop
    // restores it, or the window would still be over the whole workspace.
    driver.find_one_by(bar).await?.double_click().await?;
    driver.wait_count(MAXIMIZED, 1).await?;

    let row = driver.find_one_by(WORKSPACE).await?.rect().await?;
    let carried = driver.find_one_by(bar).await?;
    let from = carried.rect().await?.icenter();

    let edge = ((row.x + 12.0) as i64, (row.y + row.height / 2.0) as i64);
    carried.drag_by(edge.0 - from.0, edge.1 - from.1).await?;

    driver
        .wait_count(&format!("{LEFT_DOCK} {DROP_REGION}"), 1)
        .await?;

    driver.drop_held().await?;

    driver.wait_count(MAXIMIZED, 0).await?;
    driver
        .wait_count(&format!("{LEFT_DOCK} > .window"), 1)
        .await?;

    Ok(())
}

/// **A divider evens up on a second press.**
#[tracing::instrument(skip_all)]
pub async fn a_divider_evens_up_on_a_second_press(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SEAM: &str = ".window-dock-seam-right";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    // Something in a side dock, so the side has a seam to drag.
    driver.open_window("toolbar-settings").await?;
    driver
        .wait_count(&format!("{RIGHT_DOCK} > .window"), 1)
        .await?;

    let width =
        async || -> Result<f64> { Ok(driver.find_one_by(RIGHT_DOCK).await?.rect().await?.width) };

    let before = width().await?;

    // Dragged well out, which is the state there is no way back from.
    let seam = driver.find_one_by(SEAM).await?;
    seam.drag_by(-260, 0).await?;
    driver.drop_held().await?;

    driver
        .wait_until("the dock to take the room it was dragged", async || {
            Ok(width().await? > before + 100.0)
        })
        .await?;

    // And back to what it ships as, without having to find the handle again in
    // whatever corner it was left in.
    driver.find_one_by(SEAM).await?.double_click().await?;

    driver
        .wait_until("the dock to be evened up again", async || {
            Ok((width().await? - before).abs() < 2.0)
        })
        .await?;

    Ok(())
}

/// **A tab closes from the tab.**
#[tracing::instrument(skip_all)]
pub async fn a_tab_closes_from_the_tab(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    const CLOSE: &str = ".window-tabs [data-test='tab-close']";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    // Two windows taking turns in the centre, which is what a second mixer
    // opened from the toolbar does.
    driver.add_mixer().await?;
    driver.wait_count(TABS, 2).await?;

    let names = driver.find_all_texts(TAB_TEXT).await?;

    // One cross per closable tab, drawn whether or not it is showing: hidden by
    // taking it out of the row, a hover would change how wide a tab is — and the
    // row is what a drop into it is measured across.
    driver.wait_count(CLOSE, 2).await?;

    // The tab that is *not* in front, which is the one the titlebar's own button
    // cannot reach. Hovered first, because a background tab's cross is offered
    // to a hand that has arrived and to nobody else.
    const BACKGROUND: &str = ".window-tabs .tab:not(.active)";

    driver.find_one_by(BACKGROUND).await?.hover().await?;
    driver
        .press_nth(&format!("{BACKGROUND} [data-test='tab-close']"), 0)
        .await?;

    driver.wait_count(TABS, 0).await?;
    driver
        .wait_texts(
            "[data-window^='mix:'] .window-title-text",
            [names[1].as_str()],
        )
        .await?;

    Ok(())
}

/// **A right-click on a titlebar or a tab opens the window's own menu.**
#[tracing::instrument(skip_all)]
pub async fn a_right_click_opens_the_windows_own_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MENU: &str = "menu";
    const MAXIMIZE: &str = "[data-test='window-menu-maximize']";
    const OTHERS: &str = "[data-test='window-menu-close-others']";

    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    let bar = "[data-window^='mix:'] .window-title";

    // The bar, first: the same presses that are on it, reached the way a hand
    // reaches for a window's menu anywhere else.
    driver.find_one_by(bar).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;
    driver.snapshot("window-menu").await?;

    // One window in the box, so there are no others to close.
    driver.wait_count(OTHERS, 0).await?;

    driver.press_nth(MAXIMIZE, 0).await?;
    driver.wait_count(".window-maximized", 1).await?;

    // A press that does something to the box takes the menu down with it.
    driver.wait_count(MENU, 0).await?;

    driver.press_nth("[data-test='window-maximize']", 0).await?;
    driver.wait_count(".window-maximized", 0).await?;

    // And now a tab, which is the case the bar cannot answer: the menu belongs
    // to the window that tab names, not to whatever is in front of it.
    driver.add_mixer().await?;
    driver.wait_count(TABS, 2).await?;

    let names = driver.find_all_texts(TAB_TEXT).await?;

    driver
        .find_one_by(".window-tabs .tab:not(.active)")
        .await?
        .context_click()
        .await?;

    driver.wait_count(MENU, 1).await?;
    driver.press_nth(OTHERS, 0).await?;

    // The box is one window again, and it is the one whose tab was aimed at.
    driver.wait_count(TABS, 0).await?;
    driver.wait_count(MENU, 0).await?;
    driver
        .wait_texts(
            "[data-window^='mix:'] .window-title-text",
            [names[0].as_str()],
        )
        .await?;

    Ok(())
}

/// **A desk too wide for its dock keeps its inset at the far end too.**
#[tracing::instrument(skip_all)]
pub async fn a_scrolled_mixer_keeps_its_inset(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const STRIP: &str = "[data-window^='mix:'] strip";
    const PANEL: &str = "[data-window^='mix:'] .window-panel";

    // Narrow, and then given more desk than fits in it. The window is the
    // narrow half — a browser will not open one as small as the strips would
    // need — so the run is lengthened until it is wider than the dock: the
    // four channels it ships with, four more, a bus and an output.
    driver.set_window_size(560, 700).await?;
    driver.wait_page("page-mix").await?;
    driver.wait_count(STRIP, 6).await?;

    driver.find_one_by(EDIT).await?.click().await?;

    for _ in 0..4 {
        driver.press_nth("[data-test='add-input']", 0).await?;
    }

    driver.wait_count(STRIP, 10).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    let panel = driver.find_one_by(PANEL).await?.rect().await?;

    let strips = driver.find_all(By::Css(STRIP)).await?;

    let last = strips
        .last()
        .context("the desk has no strips to scroll to")?;

    // To the *end* of the travel and not merely into view: short of the end,
    // every scroll container has room to spare and the question is not being
    // asked. Which box scrolls is found rather than named, since which box that
    // is is exactly what this is about.
    driver.scroll_to_far_end(last).await?;

    let end = last.rect().await?;
    let inset = (panel.x + panel.width) - (end.x + end.width);

    ensure!(
        inset >= 4.0,
        "the far end of a scrolled mixer is against the panel: {inset}px"
    );

    driver.snapshot("mixer-scrolled").await?;

    Ok(())
}

/// **A titlebar carries the box and everything taking turns in it; a tab carries
/// one window out of it.**
#[tracing::instrument(skip_all)]
pub async fn a_box_dragged_by_its_titlebar_carries_every_tab_in_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1280, 900).await?;
    driver.wait_page("page-mix").await?;

    // Two windows taking turns in one box, which is what a second mixer does.
    driver.add_mixer().await?;
    driver.wait_count(TABS, 2).await?;
    driver.wait_count(".window", 1).await?;

    // Held by the bar itself rather than by a tab: the row of tabs is at the
    // near end and the buttons at the far one, so the middle of a bar this wide
    // is the blank between them.
    let title = driver
        .find_one_by("[data-window^='mix:'] .window-title")
        .await?;

    let from = title.rect().await?.icenter();
    title.drag_by(120 - from.0, 500 - from.1).await?;
    driver.drop_held().await?;

    // One box, over the workspace, with both of its tabs.
    driver.wait_count(".window", 1).await?;
    driver.wait_count(".window-floating", 1).await?;
    driver.wait_count(TABS, 2).await?;

    // And the tab behind it, pulled off and let go somewhere else, is still how
    // a box is taken apart.
    let tab = driver.find_one_by(".window-tabs .tab:not(.active)").await?;
    let from = tab.rect().await?.icenter();
    tab.drag_by(900 - from.0, 700 - from.1).await?;
    driver.drop_held().await?;

    driver.wait_count(".window", 2).await?;
    driver.wait_count(TABS, 0).await?;

    Ok(())
}

/// **A mixer outlives the window it is drawn in.**
#[tracing::instrument(skip_all)]
pub async fn a_closed_mixer_is_kept_and_reopened_from_the_windows_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const RUN: &str = "toolbar-mixers";
    const OPEN: &str = "[data-test='mixers-open']";
    const FORGET: &str = "[data-test='mixers-forget']";
    const FORGET_CONFIRM: &str = "[data-test='mixers-forget-confirm']";
    const MIX_WINDOW: &str = "[data-window^='mix:']";
    const CLOSE: &str = "//*[@data-window[starts-with(., 'mix:')]]//*[@data-test='window-close']";

    driver.wait_page("page-mix").await?;
    driver.wait_count(MIX_WINDOW, 1).await?;

    // The mixer the shipped arrangement puts up is the one with no row of its
    // own until it is drawn — `Mix::create` writes one — so it is the case worth
    // testing rather than one made from the menu.
    driver.open_windows_run(RUN).await?;
    driver.wait_count(OPEN, 1).await?;

    // Back out of the run, which is the one row of a pane that is not about the
    // things in it: the windows are there again behind it.
    driver.press_nth(WINDOWS_BACK, 0).await?;
    driver.wait_count("[data-test='toolbar-tracks']", 1).await?;
    driver.close_menu().await?;

    // Closed, and it is still a mixer.
    driver.press_nth(By::XPath(CLOSE), 0).await?;
    driver.wait_count(MIX_WINDOW, 0).await?;

    driver.open_windows_run(RUN).await?;
    driver.wait_count(OPEN, 1).await?;

    // The camera for the run: a list of made things inside a popover, which is a
    // layout question — a name longer than the menu has to be cut rather than
    // widen it, since a popover has nowhere to wrap to.
    driver.snapshot("mixers-menu").await?;

    // Pressing its name is how it comes back.
    driver.press_nth(OPEN, 0).await?;
    driver.wait_count(MIX_WINDOW, 1).await?;

    // And unmaking it is a decision of its own, asked about like every other
    // removal. The window goes with it: a panel drawing a mixer that is not
    // there is what the removal has to take away.
    driver.open_windows_run(RUN).await?;
    driver.press_nth(FORGET, 0).await?;
    driver.press_nth(FORGET_CONFIRM, 0).await?;

    driver.wait_count(MIX_WINDOW, 0).await?;

    // The menu stays up behind the question, so the run is still on screen with
    // the mixer gone from it — which is the point of asking there rather than
    // putting the menu away first, since unmaking one of several is usually
    // unmaking two.
    driver.wait_count(OPEN, 0).await?;

    Ok(())
}

/// **A menu carrying a sentence is not as wide as the sentence.**
#[tracing::instrument(skip_all)]
pub async fn a_menu_carrying_a_sentence_is_not_as_wide_as_the_sentence(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const RUN: &str = "toolbar-mixers";
    const FORGET: &str = "[data-test='mixers-forget']";

    /// The menu holding the cost line, which is the confirmation's own and not
    /// the run it was armed from: the two are siblings, since a question opened
    /// over the row it is about cannot be laid out by it.
    const COST_MENU: &str = "//menu[.//*[@data-test='confirm-cost']]";

    /// 28rem at a 16px root, and a couple of pixels for the ring around it.
    const CAP: f64 = 28.0 * 16.0 + 4.0;

    driver.wait_page("page-mix").await?;

    driver.open_windows_run(RUN).await?;
    driver.press_nth(FORGET, 0).await?;
    driver.wait_count("[data-test='confirm-cost']", 1).await?;

    let menu = driver.find_one_by_xpath(COST_MENU).await?;
    let rect = menu.rect().await?;

    // `ensure!` rather than `assert!`: a test that panics unwinds past
    // `harness::worker`, so the browser is dropped without `quit()` and
    // thirtyfour's synchronous fallback blocks the run for two minutes.
    ensure!(
        rect.width <= CAP,
        "the confirmation menu is {} wide, past the {CAP} it is capped at",
        rect.width
    );

    Ok(())
}

/// **What tells two mixers apart in a menu that lists both.**
#[tracing::instrument(skip_all)]
pub async fn a_mixer_is_named_and_coloured_and_the_menu_says_so(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const RUN: &str = "toolbar-mixers";
    const OPEN: &str = "[data-test='mixers-open']";
    const SWATCH: &str = "[data-test='mixers-open'] [data-test='swatch']";
    const NAME: &str = "[data-test='mix-name']";

    driver.wait_page("page-mix").await?;

    // Two, neither named: the premise.
    driver.add_mixer().await?;
    driver.open_windows_run(RUN).await?;
    driver.wait_texts(OPEN, ["Mixer", "Mixer"]).await?;

    // Told apart all the same, before anybody has typed anything — which is the
    // whole point, since not naming them is exactly the case that was broken.
    let swatches = driver.find_all(By::Css(SWATCH)).await?;

    ensure!(swatches.len() == 2, "a row is missing its colour");

    let first = swatches[0].css("background-color").await?;
    let second = swatches[1].css("background-color").await?;

    ensure!(
        first != second,
        "both unnamed mixers are drawn in {first}, so the menu offers the same \
         row twice"
    );

    driver.close_menu().await?;

    // Named from its own edit bar, which is where a mixer has always been named,
    // and read back in the menu — the row is the model rather than a copy of it.
    driver.press_nth(EDIT, 0).await?;
    driver.wait_count(EDIT_BAR, 1).await?;

    let field = driver.find_one_by(NAME).await?;
    field.clear().await?;
    field.send_keys("Broadcast\u{e007}").await?;

    driver.open_windows_run(RUN).await?;
    driver.wait_texts(OPEN, ["Mixer", "Broadcast"]).await?;

    Ok(())
}

/// **A run of blocks is one control, so the hairline goes round the run.**
#[tracing::instrument(skip_all)]
pub async fn a_run_of_buttons_carries_one_edge_around_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    /// The horizontal offset of each shadow in a computed `box-shadow`, which is
    /// the first length in each — so a hairline down a *side* is one whose
    /// offset is not zero, and one along the top or bottom is one whose is.
    fn sides_drawn(shadow: &str) -> usize {
        // Every length in the value, in order, four to a shadow: x, y, blur, spread.
        // Collected out of the string rather than split into shadows first, since a
        // computed colour has commas and spaces in it and no lengths.
        let lengths = shadow
            .split_whitespace()
            .filter(|word| word.ends_with("px"))
            .collect::<Vec<_>>();

        lengths
            .chunks(4)
            .filter(|shadow| match shadow {
                // **A spread is what makes a ring**, and a ring paints all four
                // sides — which is the whole of what this is looking for, and
                // what a check on the offset alone would walk straight past: a
                // uniform `inset 0 0 0 1px` has no offset at all.
                [x, _, _, spread] => *spread != "0px" || *x != "0px",
                _ => false,
            })
            .count()
    }

    const BUTTONS: [&str; 5] = ["rewind", "play", "stop", "record", "return-on-stop"];

    driver.wait_page("page-mix").await?;

    let mut boxes = Vec::new();
    let mut shadows = Vec::new();

    for test in BUTTONS {
        let el = driver
            .find_one_by(&format!(".toolbar-transport [data-test='{test}']"))
            .await?;

        let rect = el.rect().await?;
        boxes.push((rect.width.round(), rect.height.round()));
        shadows.push(el.css("box-shadow").await?);
    }

    // The report was that the record button is bigger. It is not, and never was:
    // what differed was the drawing.
    ensure!(
        boxes.windows(2).all(|w| w[0] == w[1]),
        "the transport's buttons are not one size: {boxes:?}"
    );

    // The two ends of the run carry a side edge, one each; nothing in the middle
    // carries any.
    for (test, shadow) in BUTTONS.iter().zip(&shadows) {
        let sides = sides_drawn(shadow);
        let expected = usize::from(*test == "rewind" || *test == "return-on-stop");

        ensure!(
            sides == expected,
            "{test} paints {sides} side edges where the run wants {expected}: {shadow}"
        );
    }

    Ok(())
}

/// **The lamp that says something is soloed stands at the far end of the bar,
/// and its appearing moves nothing.**
#[tracing::instrument(skip_all)]
pub async fn the_solo_lamp_stands_at_the_end_of_the_bar(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const BUS_SOLO: &str = "strip[data-target-type='bus'] [data-test='solo']";
    const LAMP: &str = "[data-test='clear-solo']";
    const WINDOWS: &str = "[data-test='toolbar-windows']";
    const SESSION: &str = "[data-test='session-select']";

    driver.wait_page("page-mix").await?;

    // Nothing is soloed, so there is no lamp — it is not furniture.
    driver.wait_count(LAMP, 0).await?;

    let before = driver.find_one_by(WINDOWS).await?.rect().await?;

    driver.find_one_by(BUS_SOLO).await?.click().await?;
    driver.wait_count(LAMP, 1).await?;

    // The button a hand goes to by position is exactly where it was.
    let after = driver.find_one_by(WINDOWS).await?.rect().await?;

    ensure!(
        before.x.round() == after.x.round(),
        "the windows button moved from {} to {} when the solo lamp appeared",
        before.x,
        after.x
    );

    // And the lamp is in the right-hand group rather than merely right of the
    // readings: it stands immediately before the session picker. Asserted as
    // adjacency, since "left of the picker" is true of every position in the bar.
    let lamp = driver.find_one_by(LAMP).await?.rect().await?;
    let session = driver.find_one_by(SESSION).await?.rect().await?;

    let gap = session.x - (lamp.x + lamp.width);

    ensure!(
        (0.0..=16.0).contains(&gap),
        "the solo lamp ends at {} and the session picker begins at {}, which is \
         {gap} apart: it is not standing in the bar's right-hand group",
        lamp.x + lamp.width,
        session.x
    );

    Ok(())
}

/// **The way out of the readout, for somebody who typed nothing.**
#[tracing::instrument(skip_all)]
pub async fn the_readout_closes_when_it_is_left_alone(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const READOUT: &str = "[data-test='transport-clock']";
    const FIELD: &str = "[data-test='transport-clock-field']";

    driver.wait_page("page-mix").await?;

    // Pressed, and typed into by nobody.
    driver.press_nth(READOUT, 0).await?;
    driver.wait_count(FIELD, 1).await?;

    // Clicking away is the ordinary way to be finished with a field. It is what
    // reported this: nothing changed, so `change` never came, and the field
    // stayed.
    driver.find_one_by("workspace").await?.click().await?;

    driver.wait_count(FIELD, 0).await?;
    driver.wait_count(READOUT, 1).await?;

    // And Escape, which means the same thing here as it does over any menu.
    driver.press_nth(READOUT, 0).await?;
    driver.wait_count(FIELD, 1).await?;
    driver.press_key(Key::Escape).await?;

    driver.wait_count(FIELD, 0).await?;
    driver.wait_count(READOUT, 1).await?;

    Ok(())
}

/// **The cross that closes a tab is inset the same on every side.**
#[tracing::instrument(skip_all)]
pub async fn a_tabs_close_button_is_inset_alike_on_every_side(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Two mixers, so the centre has a row of tabs to read across at all.
    driver.add_mixer().await?;
    driver.wait_count(TABS, 2).await?;

    let tab = driver.find_one_by(".window-tabs .tab.active").await?;
    let close = driver
        .find_one_by(".window-tabs .tab.active [data-test='tab-close']")
        .await?;

    let t = tab.rect().await?;
    let c = close.rect().await?;

    // The camera for it. Left in: what this is about is how a row of tabs reads,
    // and four numbers agreeing cannot say whether the cross sits comfortably in
    // the tab it closes.
    driver.snapshot("tab-close").await?;

    let right = (t.x + t.width) - (c.x + c.width);
    let top = c.y - t.y;
    let bottom = (t.y + t.height) - (c.y + c.height);

    // The left is deliberately not among them: what is on that side is the tab's
    // name, and how far a cross stands from the word beside it is a different
    // question from how far it stands from the edge of the thing it is in.
    ensure!(
        [right, top, bottom]
            .iter()
            .all(|gap| (gap - right).abs() < 0.5),
        "the close button is inset {right} from the end of the tab but {top} and \
         {bottom} from its top and bottom"
    );

    // And it is a square, which is what makes those three one number rather than
    // two that happen to agree.
    ensure!(
        (c.width - c.height).abs() < 0.5,
        "the close button is {} by {}, which is not a square",
        c.width,
        c.height
    );

    Ok(())
}

/// **A MIDI channel is made, drawn as one, and will not cross with audio.**
#[tracing::instrument(skip_all)]
pub async fn a_midi_channel_is_made_and_drawn_without_a_fader(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // Adding a channel is behind the lock, like every other edit to what the
    // controller holds.
    driver.find_one_by(EDIT).await?.click().await?;
    driver.wait_count(EDIT_BAR, 1).await?;

    let inputs_before = driver
        .find_all(By::Css("strip[data-target-type='port']"))
        .await?
        .len();

    // The press adds audio; the choice is a right-click away. See `Mix::add_menu`.
    driver
        .find_one_by("[data-test='add-input']")
        .await?
        .context_click()
        .await?;

    driver.wait_count("[data-test='add-signal']", 1).await?;
    driver.snapshot("midi-add-menu").await?;

    driver
        .find_one_by("[data-test='add-signal-midi']")
        .await?
        .click()
        .await?;

    driver
        .wait_count("strip[data-target-type='port']", inputs_before + 1)
        .await?;

    // The one strip on the desk carrying MIDI.
    const MIDI_STRIP: &str = "strip[data-signal='midi']";

    driver.wait_count(MIDI_STRIP, 1).await?;
    driver.snapshot("midi-strip").await?;

    // **What it has not got**, which is the distinction itself. Named by the
    // control address each one carries (`data-control`), which is the DOM hook
    // every control in the application already has.
    for absent in [
        "[data-control$='/gain']",
        "[data-control$='/trim']",
        "[data-control$='/record']",
        "[data-control$='/analyze']",
        "[data-test='position']",
    ] {
        driver
            .wait_count(&format!("{MIDI_STRIP} {absent}"), 0)
            .await?;
    }

    // And what it has: a meter drawn as a MIDI one, and a mute, because muting
    // is the path closing and that means something here.
    driver
        .wait_count(&format!("{MIDI_STRIP} .meter.midi"), 1)
        .await?;

    driver
        .wait_count(&format!("{MIDI_STRIP} [data-control$='/mute']"), 1)
        .await?;

    // An audio strip still has one, which is what makes the absences above a
    // fact about this strip rather than about the selectors.
    driver
        .find_one_by("strip:not([data-signal]) [data-control$='/gain']")
        .await?;

    Ok(())
}
