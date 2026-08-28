//! What one mixer shows is the mixer's own, and it is said while the controller is
//! unlocked.
//!
//! Both of these go through the edit lock, because that is where every decision
//! about the arrangement now lives: which strips a view holds, and which inputs
//! feed a bus. Locked, the controller is faders and nothing else.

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
///
/// A sends mixer is a mixer of its **own**, so once one is up there are two
/// pencils on screen and neither of them is "the" pencil: each guards the
/// arrangement under its own titlebar, which is the whole reason the lock is
/// asked per view. The window is found by what it is showing, since its
/// identifier is drawn at random and is not something a test can spell.
const SENDS_EDIT: &str =
    "//*[@data-window][.//*[@data-test='sends-title']]//*[@data-test='mix-edit']";

const SENDS_CLOSE: &str =
    "//*[@data-window][.//*[@data-test='sends-title']]//*[@data-test='window-close']";

/// The Edit toggle of the mixer showing what *feeds* a strip, told from the one
/// showing what it feeds by its heading rather than by its identifier, which is
/// drawn at random. Two mixers of routes can be up at once, one per direction,
/// which is exactly what has to be told apart.
///
/// The headings are `What feeds X` and `What X feeds`, one question asked both
/// ways round, so what tells them apart is which word comes first.
const RECEIVES_EDIT: &str = "//*[@data-window][.//*[@data-test='sends-title']\
     [starts-with(text(),'What feeds ')]]//*[@data-test='mix-edit']";

/// The bus strip on the desk, and its menu button, in the mixer that is *not*
/// showing a bus's sends.
///
/// Scoped for the same reason the two above are, from the other side: a sends
/// mixer draws the bus it is showing as well, so once one is up every plain
/// strip selector matches twice. Before one is up this still names the only
/// mixer there is, so it reads the same either way.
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
///
/// The band is the drag handle and the whole of it: `draggable` is what decides
/// whether a gesture starting there is a drag at all, so counting the marked
/// bands against all of them says which strips can be moved without depending on
/// a drag actually being driven — which WebDriver cannot do for HTML5
/// drag-and-drop.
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
///
/// It used to be the two buttons themselves, taken by `not(.unavailable)` —
/// which also happened to say *which* strip was being pressed, since only an
/// input offers sends and only an output offers receives. A menu button is the
/// same button on every strip, so what tells them apart here is the order the
/// ports were made in, which is what every test below already decides.
///
/// Scoped to the mixer that is not showing routes for the reason
/// [`MAIN_BUS_MENU`] is: a routes window draws the strip it is *about* at the
/// head of its run, so once one is up every port-strip selector matches there
/// too and an index counts strips in two windows at once.
const PORT_MENUS: &str = "//*[@data-window][not(.//*[@data-test='sends-title'])]\
     //strip[@data-target-type='port']//*[@data-test='strip-menu']";

/// What every strip in a route section calls itself, in the order the run is
/// drawn in. Scoped to the window showing routes for the reason the two above
/// are: the desk is still on screen behind it and every plain strip selector
/// matches there too. The name band holds a glyph and a name, and only the
/// second of them is a bare `span`.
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
///
/// Both presses about whether a strip is on the controller at all — hidden from
/// this view, or taken off the mixer entirely — live behind it now: they are
/// decisions about the arrangement, made once and left, and the column is for
/// what a hand goes to while a mix is running.
const PORT_TOOLS: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const SEND_TOOLS: &str = "strip[data-target-type='bus-input'] [data-test='strip-menu']";

/// Locked, a mixer is faders: the row that says what this view shows — its name,
/// the group toggles, the page size — belongs to the arrangement rather than to
/// the mix, so it appears with the edit lock and goes with it.
///
/// **What the lock does not gate is the strip's own menu.** Hiding a strip and
/// taking it off the desk live there, and a menu is already two presses from a
/// running mix; behind the lock as well they were four, for the ordinary reason
/// to open the menu at all. What guards the destructive one is its prompt, which
/// is a better guard than a mode — a mode only asks you to have turned it on.
#[tracing::instrument(skip_all)]
pub async fn what_a_view_shows_is_said_only_while_unlocked(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.wait_count(EDIT_BAR, 0).await?;

    // Locked, the menu already offers both of them, and they are buttons like
    // everything else in there.
    driver.press_nth(BUS_MENU, 0).await?;
    driver.wait_count(STRIP_SHOWN, 1).await?;
    driver.wait_count("[data-test='strip-remove']", 1).await?;
    every_block_is_a_button(driver).await?;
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
///
/// It is the one arrangement edit that needs no guard: a drag is taken hold of
/// by the *name band* — never by a fader, never by a switch — so no hand
/// reaching for a control can start one by accident, and the worst a wrong drop
/// costs is a second drag. What the lock still guards is what a view *holds*:
/// adding a strip, taking one off, hiding one from this mixer.
///
/// The handle is the assertion, since HTML5 drag-and-drop is not a gesture
/// WebDriver can drive. A band the browser will not pick up is a strip that
/// cannot be moved, whatever the handlers behind it say.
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

    // A route is the exception, and stays one: it stands beside the strip whose
    // routes are on show, in a run that is the model's own, so there is nowhere
    // on the controller for it to be moved among. The bus's own strip is drawn at
    // the head of that run and is still a strip, so the window holds two bands
    // and one handle.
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
///
/// A mixer rather than the inputs section given over in place, which is what it
/// used to be: a desk shows you the sends *and* the inputs, and a section that
/// has to be handed back is one you cannot work either side of.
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

    // Read from the bus's side, the far end of a send is its *source*, so
    // that is what it is called here. The same link is called "main" in the
    // run read from the port's side; one send, two names, neither of them
    // the strip the run is already titled after. The bus itself is drawn
    // below the run, which is what a send is read beside.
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

    // Pressing the bus again only ever *opens*, like every press that names
    // what to look at: a window already up is not an answer to close it.
    // The inputs never went anywhere, so there is nothing to hand back.
    //
    // The desk is brought forward first: the routes mixer opened as a tab
    // beside it, so it is behind one now.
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
///
/// The gesture that used to be a bus's alone now reads either way and for any
/// channel: an input port says what it sends to, an output port says what feeds
/// it, and a bus does both. Which side a strip offers is decided by which side
/// has an answer — nothing inside livemix feeds an input port, and an output
/// port feeds nothing inside it, so the button on that side is *absent* rather
/// than opening an empty run.
///
/// The routes drawn are the fader-less kind, which is the other half of the
/// change: a bus destination and a direct out carry no level, so what the strip
/// shows is the far end's name and meter and the one button that wires it.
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

    // **Every channel strip offers both**, one press in: the two directions
    // live in the strip's own menu now, which is where everything about a
    // strip that is set once and left has gone. What differs is which of
    // them has an answer — an input only sends, an output only receives, and
    // a bus does both — and the side with none is drawn *unavailable* rather
    // than left out, so one strip's menu is the same shape as the next's.
    //
    // Read a strip at a time because only one menu is ever up; the run
    // itself is what the strips said before this moved, and what is worth
    // holding is that neither side is ever simply missing.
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
                "[data-test='sends'].unavailable",
                usize::from(empty == "sends"),
            )
            .await?;
        driver
            .wait_count(
                "[data-test='receives'].unavailable",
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

    // **And each is named after the far end**, which is the whole of what
    // the run says: read from the source's side, a send is the *bus* it
    // feeds. Named after the source instead, every strip here would carry
    // the name of the one port the section is already titled after, with
    // nothing anywhere saying which bus any of them went to.
    driver
        .wait_texts(By::XPath(ROUTE_NAMES), ["input1", "main", "output1"])
        .await?;

    // **A route rides the far end's fader**, which is the only level there
    // is: the model carries no gain on a link, and what moves a direct out
    // is the source strip's own. So the fader, the mute and the solo are
    // there and they are that strip's — which is what the address on them
    // says, and is why a controller holding that fader recognises it here.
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
        control.starts_with("po:") && control.ends_with("/gain"),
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
///
/// Locked, a route section is what is *there* — so a send that has just been
/// wired has to still be drawn once the pencil goes back down. It is the whole
/// of what that section is for: the sends a channel actually has, with the
/// faders that ride them.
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
///
/// A press naming a strip's routes is a press naming what to *look at*, so the
/// answer is the panel that is already there with something else in it — the
/// same reading `WindowKind::same_window` gives the routing, rules and links
/// windows. One per strip was a stored view and a stored window for every strip
/// a hand had ever pressed, each with a page size and a set of hidden strips
/// nobody chose, stacking up as tabs for as long as the desk was worked on.
///
/// Counted in *tabs*, because that is the only thing that tells one box holding
/// two windows from one holding three: a window behind another is not rendered,
/// so the panel would look the same either way. A routes mixer docks centre with
/// the mixer it was opened from, so two is the answer throughout — the desk and
/// the one panel being re-aimed — and what it is aimed at is read off the tab
/// that is up, which is where a tabbed window carries its name.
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
///
/// A send and a direct out are each taken off a *strip*, and a strip has four
/// points; which one travels is the ordinary pre/post-fader question every desk
/// asks of a send. A bus's destination is the one route with no answer, because
/// what it is handed is the finished mix and there is nothing before it left to
/// read — so that strip carries no such button, which is the rule every other
/// control here follows.
///
/// **It stands on the route's own rail**, beside the meter's tap, rather than
/// behind the menu every other strip keeps its tap in. A route is not a strip
/// whose tap is set once and left: where it reads decides what actually travels,
/// and a send taken from before a take is played in carries the strip without
/// it — a bus that is silent while the strip's meter moves, with the one control
/// that explains it two presses away on a strip drawn only in a run of routes.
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

    // Wired first, so that what follows survives the controller being locked:
    // choosing a point on a route that is not wired says what it *will*
    // read and leaves it unwired, which is the whole reason the row it makes
    // assigns nothing. The link is one of the presses that stayed on the
    // strip: it is what a hand is doing while the routes are on screen.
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
        .wait_count("[data-test='strip-shown'].hidden", 0)
        .await?;
    driver.find_one_by(STRIP_SHOWN).await?.click().await?;

    // Marked here and now, without waiting for a report that is never coming.
    // The menu stays up: a press that *sets* something leaves it standing.
    driver
        .wait_count("[data-test='strip-shown'].hidden", 1)
        .await?;
    Ok(())
}

/// **The two questions a strip is read for, a row each**: where the fader has
/// been pushed, and how loud that came out.
///
/// Both stand on a ground at control height, so they read as part of the run of
/// buttons above them rather than as a caption somebody put there — which is
/// what a bare bold number between two rows of blocks was. Neither says `dB`:
/// there is no room for it on a strip sixty-four pixels wide, and the fader's
/// own scale says it an inch below.
///
/// The peak's *band* is asserted at silence only, which is all a suite running
/// livemix without audio can see; where the bands meet is `meter::peak_band`'s
/// own test.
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

    // **The peak is pressable, and says so.** A held marker is the one reading
    // here that goes stale — it is the loudest moment of whatever has already
    // happened — so clearing it is how the question gets asked again from now.
    // What is asserted is the affordance and that the press lands: a suite
    // running livemix without audio never sees a peak above silence, so there
    // is no marker for it to be seen falling from.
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

    // And both stand on a ground, which is the whole of what "not a caption"
    // means here.
    // Both are a `readout` — the position and the peak are the same reading
    // twice over and are drawn the same — so each is named by what it says
    // rather than by its element.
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
///
/// The strip used to be a row of its own outside the frame, which made a box
/// holding two windows a taller thing than one holding one and left the row
/// hanging over the panel it belonged to. A tab names a window and so does a
/// titlebar: there is one row now, and which of the two it draws depends only on
/// how many windows are in the box.
///
/// Asserted as grounds rather than as a picture, because that is the whole of
/// what a row of tabs has to say: the one that is up is lighter than the bar it
/// stands in, and every other one melts into it. Six equally-lit buttons say
/// neither.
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
///
/// The two are halves of one question — what a port is wired to *now*, and what
/// it asks to be wired to — and only the first had a way in. A rule outlives the
/// device it names, so the case that most wants the second is exactly the one
/// where the patchbay has nothing to show, and reaching it meant opening the
/// patchbay anyway and finding the button in it.
///
/// Narrowed to the strip it was opened from, which is the whole of what "its
/// rules" means: `RulesFilter::Port` is part of the window's identity.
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
///
/// The run stands where the inputs would, and the rest of the desk used to stand
/// beside it — so a window opened to answer "what does this channel feed" came
/// up holding the buses, the outputs and the DCAs as well, each with the slot
/// that makes another one. Adding a bus from inside a question about routing is
/// not something anybody meant to do, and the groups around the answer are the
/// answer's competition.
///
/// Nor is there anything to say about what it shows: every control on the edit
/// bar is about which strips a *view* holds, and this one holds what the channel
/// can be fed by or feeds, all of it. Unlocking still means something — it is
/// what puts the link button on every route that could be wired — which is what
/// the last half of this asserts.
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
///
/// The bin used to be a row at the top of the column, one line above the name
/// and two above the mutes — the one press on a strip that cannot be pressed
/// again to undo it, sitting where the hand is already working. It is the last
/// row of the strip's menu now, and the prompt has to land *over* that menu:
/// both are drawn through the portal at the root of the document and both stand
/// at the same height off the page, so the one written last is the one on top.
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
///
/// A reload is the only way to ask what the *server* holds: everything drawn
/// after an edit is this browser's own copy, since a change is never reported
/// back to whoever made it.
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
///
/// This is the whole of what the change bought, so it is what is asserted: the
/// bar carries one button rather than nine glyphs, the rows read as names, and
/// routing is a section of its own with the signal's own order down it. A run of
/// icons would still have passed a test that only checked that the windows can
/// be opened.
///
/// The last look is the one worth having: a row is *marked* once its window is
/// up, which is what the lit glyph used to say and is the only thing in the menu
/// that has to be read back out of the model.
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
    driver.wait_count(".context-menu", 0).await?;

    driver.press_nth("[data-test='toolbar-windows']", 0).await?;

    // Three sections, and routing is one of them by itself.
    driver
        .wait_texts(
            ".context-menu .form-hint",
            ["Worked on", "Routing", "About livemix"],
        )
        .await?;

    // Every row, in the order the sections above put them. Read down, the
    // routing four are the path a signal takes: in, through, out, and the
    // wiring around a detector.
    //
    // *Mixer* and *Surface* are named for the thing rather than for the act:
    // neither opens a window, both lead into the run of what has been made, and
    // a row saying "New mixer" is a row with no way back to the mixer built
    // yesterday.
    //
    // The last section is three answers about livemix itself, in that order:
    // what it knows, what it stored, and what it has been saying.
    //
    // Help is last and is the one row here that is not a window: there is no
    // panel to open, so nothing marks it and pressing it puts the manual over
    // the workspace. See `help.rs`.
    driver
        .wait_texts(
            ".context-menu .menu-option",
            [
                "Mixer",
                "Surface",
                "Tracks",
                "Inputs",
                "Routing",
                "Outputs",
                "Inspector",
                "Settings",
                "Stored settings",
                "Log",
                "MIDI mappings",
                "MIDI traffic",
                "Controllers",
                "Help",
            ],
        )
        .await?;

    // Nothing is marked yet: none of these windows is part of the layout
    // livemix ships.
    driver
        .wait_count(".context-menu .menu-option.active", 0)
        .await?;

    driver.press_nth("[data-test='toolbar-routing']", 0).await?;

    // The press opens the window and takes the menu with it.
    driver.wait_count("[data-window^='routing:']", 1).await?;
    driver.wait_count(".context-menu", 0).await?;

    // And the row for it is marked the next time the menu is opened, which
    // is the model being read back rather than the press being remembered.
    driver.press_nth("[data-test='toolbar-windows']", 0).await?;
    driver
        .wait_texts(".context-menu .menu-option.active", ["Routing"])
        .await?;

    Ok(())
}

/// A fader's travel is the whole point of a mixer, so a strip takes the height
/// of the window it is in rather than the height of its own controls.
///
/// This is worth a test because it breaks *silently*: the strips still render,
/// still work, and simply end up stubs in a window with room to spare. It broke
/// when the workspace stopped being a grid whose one row was `1fr` and became a
/// flex column, where filling has to be asked for.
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
///
/// **Measured, because the failure is a sliver.** A box laid out inside its own
/// dock covers that dock and leaves the rest of the row showing, which looks
/// like a maximize that half worked — and which of the two it is depends on
/// which dock the window happened to be in, so it is exactly the kind of thing
/// that passes a glance.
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

    // **And it paints what it covers.** Covering the room is only half of
    // it: a box is a tab strip and a panel, and only the panel has a
    // background of its own — so a maximized box with tabs was a band of
    // nothing across the top through which the titlebar of the window
    // behind could be read. Which is exactly what "still visible" looked
    // like, and exactly what a rectangle comparison cannot see.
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
///
/// The ghost says where the drop lands; the tab says where it is now. Both at
/// once is one tab drawn twice, in a row that is a tab longer than it can end up
/// — and the thing being aimed along is that row. Aimed at another box, the tab
/// stays where it is, because a drag moves nothing until it is dropped.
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
///
/// A drop is measured against a titlebar or a tab strip and nothing else
/// (`tab_target_at`), but the offer was drawn by ringing the whole panel — so a
/// window aimed at anywhere in its body lit up and then refused, which is a
/// controller saying one thing and doing another. This is that difference: the same
/// carry, aimed at the body and then at the bar above it, answering nothing and
/// then answering.
///
/// What it answers *with* is the second half. A ring said "something is offered"
/// without saying what, so joining a box was drawn one way when the box already
/// had tabs (the ghost, standing in the row at the place it would take) and
/// another way when it held one window. A box being offered a drop grows its
/// strip now, so the picture is the ghost either way — the same one dragging a
/// tab along its own row gives.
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
///
/// A maximized box is drawn over the whole workspace, so a window placed into a
/// dock behind one opens where nothing can be seen: the press does something and
/// the something is invisible until the box is un-maximized, which reads exactly
/// like a button that does nothing.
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
///
/// A box with two windows in it draws a row of tabs *inside* its titlebar, where
/// the title would have been — and the strip is only as wide as its own tabs, so
/// the rest of the bar is empty space and the window's own buttons. What was
/// measured for the drop was the strip wherever there was one, which left every
/// pixel of that head past the last tab answering nothing: a window aimed there
/// fell through to the dock band underneath and stood a *second box* up over the
/// one it was aimed at. Dropping on a tab made a tab; dropping on the titlebar
/// two centimetres to the right of it made a window on top of it.
///
/// Which is one rule, said here on the half that was wrong: the bar is the
/// target, and standing a box over another is aimed at the gap above it.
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

    // **By the name, not by the middle of the bar.** A titlebar is a name and
    // then its buttons, and on a side dock's narrow one the middle is one of
    // those buttons: pressing there is a press on the button rather than the
    // start of a carry. The name fills what the buttons leave (`flex: 1`), so it
    // is what a hand takes hold of.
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
///
/// It is one component in two places — the head of the tracks window and the
/// toolbar — which is exactly the claim that was false on sight: the bar made
/// everything in it bold, so the same reading came out as two different controls
/// depending on which one you were looking at.
///
/// Asserted on the computed style rather than on the markup, because that is
/// where the difference was: nothing about the component differed at all.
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
///
/// A strip is a column the width of a fader, read across a run of twenty of
/// them, so every button standing in it is one more thing to look past to find
/// the mute. What it keeps is the fader, mute, solo, arm, the analyzer, the
/// effects rail and the controller's own eye and bin; what it is *set up* with —
/// what it is, where it is wired, what feeds it, its polarity, trim, balance and
/// where it is metered — is one press further in.
///
/// Asserted from both sides, because only one of them is the point: a control
/// that had quietly stayed on the strip as well would pass a test that only
/// looked in the menu.
#[tracing::instrument(skip_all)]
pub async fn a_strips_settings_are_behind_its_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    /// Everything that moved, by the `data-test` each carries wherever it is
    /// drawn. The trim is a `rotary`, and a mono input has exactly the one.
    const MOVED: [&str; 6] = [
        "config", "routes", "receives", "sends", "polarity", "rotary",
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

    // **Mute and solo are a pair; arming is not one of them.** A row divides
    // its line equally between the blocks in it, so a third button on that line
    // cost each of the other two a third of a strip sixty-four pixels wide —
    // and what it bought was a switch whose consequence is a file rather than a
    // sound sitting between the two that are asked together.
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
            .wait_count(&format!(".context-menu [data-test='{test}']"), 1)
            .await?;
    }

    every_block_is_a_button(driver).await?;

    // The camera for the menu's own shape — which sections it is in, and what a
    // knob centred under its heading looks like beside a run of blocks. Left in:
    // this test is about the layout, so the next person with a question about it
    // should be able to answer it by setting a variable. See `snapshot`.
    driver.snapshot("strip-menu").await?;

    // **Every line of the menu starts in the same place**, the controls of a
    // headed section included. A knob is the one thing here that does not size
    // itself by default — it takes a share of its row and centres its dial in it
    // — so a polarity button left where the reading starts and a trim knob in the
    // section below it were two controls on two axes, with the headings above
    // them on a third.
    //
    // Asserted as the left edges themselves rather than as a `justify-content`,
    // because lining up is the claim and the property is only one way of getting
    // there.
    let polarity = driver
        .find_one_by(".context-menu .menu-field [data-test='polarity']")
        .await?
        .rect()
        .await?;

    let trim = driver
        .find_one_by(".context-menu .menu-field .rotary")
        .await?
        .rect()
        .await?;

    ensure!(
        (polarity.x - trim.x).abs() < 1.0,
        "the polarity button starts at {} and the trim knob at {}",
        polarity.x,
        trim.x
    );

    // And the two are what they say they are, in the order the menu reads: what
    // is done to the signal, then where it is read from.
    driver
        .wait_texts(
            ".context-menu .form-hint",
            ["Polarity", "Levels", "Metered from"],
        )
        .await?;

    Ok(())
}

/// **Every block in the open menu is drawn as a button.**
///
/// A `block` whose purpose has no tint of its own has no ground, no hover and no
/// lit state. On a strip's rail that is merely dull; in a menu, where a block
/// carries its name beside its glyph, it is a line of text among the buttons.
/// That is what "Fed by", "Feeds" and the eye were.
///
/// Asked of every block rather than of those three, because the failure is a
/// *missing* rule: a control added later is exactly as likely to arrive without
/// one, and a check naming the ones that did would not notice.
async fn every_block_is_a_button(driver: &TestDriver) -> Result<()> {
    let blocks = driver.find_all(By::Css(".context-menu block")).await?;
    ensure!(!blocks.is_empty(), "the menu is not open");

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
///
/// A strip is sixty-four pixels wide, which is about six characters at the size
/// the rest of it is set in: "main", "input1", and very little else somebody
/// would actually call a channel. Everything longer used to be clipped
/// mid-word — and a run of strips whose names all end at the same place is a run
/// with no names on it.
///
/// Read off the *computed* size rather than off the markup, because half of the
/// answer is the stylesheet's: what crosses from the frontend is only how long
/// the name is (`components::name_length`), and a rule that stopped fitting it
/// would leave that property standing and say nothing.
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
///
/// `components::Block` is most of what a strip, a rail and a strip's menu are
/// made of, and it is a `<block>` rather than a `<button>` because a row of
/// blocks divides its line between them and a browser's button brings a box with
/// it. What it did not bring either was the rest of what a button is — the tab
/// order, Enter and Space, and a name for what an assistive technology is
/// looking at — so the whole controller below the level of a form was pointer-only,
/// and the arrows walked a `Select`'s menu and straight past a strip's.
#[tracing::instrument(skip_all)]
pub async fn a_strips_controls_can_be_reached_by_keyboard(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
    const MENU: &str = ".context-menu";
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

/// The workspace, and the pieces of it a drop is aimed at.
const WORKSPACE: &str = ".workspace-row";
const WORKSPACE_CENTER: &str = ".workspace-center";
const LEFT_DOCK: &str = ".window-dock-left";
const RIGHT_DOCK: &str = ".window-dock-right";

/// Where a drop would land, standing in the column as the box it would become.
const DROP_REGION: &str = ".window-dock-drop-region";

/// **A drop is previewed by the room it takes, not by an outline around a dock.**
///
/// A ring around the side said *this dock* where the question being asked is
/// *where in it*, and an empty dock previewed itself as an overlay so that
/// nothing moved — which is a preview of a drop that moves everything. The
/// region stands in the row at the share the drop gives it, so the centre is
/// pushed over by exactly the width the new dock is about to take.
///
/// A side dock that is holding nothing is reached from the edge of the browser
/// window and nowhere else: the middle of the screen is what a window is dragged
/// *through* on the way out of a dock, and a side that claimed a fifth of the
/// screen while empty would be reserving it for a panel that is not there.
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
///
/// A lone centre window aimed at the centre's own band is a gesture that has
/// asked for the arrangement it is looking at. It used to be answered like any
/// other drop — the controller lit up, and the drop took the window out of its
/// column and put it back — where the honest answer is no offer at all, so that
/// a hand which has changed its mind can simply let go.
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
///
/// Which is the other half of the rule the titlebar carries: aimed at the bar,
/// the drop makes a tab of the box that is there; aimed anywhere else down the
/// side, it stands a box of its own beside it. The region says which by standing
/// where that box would, at the share the two of them will divide the side into.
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
///
/// It closed a *tab*, which is the gesture every tabbed thing has — and a box
/// holding one window draws its name in the titlebar instead of a tab, so the
/// gesture stopped working at exactly the box most likely to be closed. The bar
/// and the tab are one row (`title` is `tabs.is_none()`); they answer the same
/// press.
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
///
/// The two window gestures every desktop has that the workspace had no answer
/// for but the button: a maximized box stayed maximized through a drag, so it
/// went on covering the workspace wherever it was aimed and the gesture read as
/// having done nothing at all.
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

    // **A maximized box is flush with the workspace's own edges**, so its
    // corners have nothing to be corners of: an absolutely positioned box is
    // laid against its ancestor's padding box, which is to say over the margin
    // a docked window keeps, and a radius there is a rounded corner against a
    // square screen with the page showing through the notch.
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
///
/// A dock dragged nearly shut, or a column shoved to one end, is the one thing
/// on the workspace with no way back but dragging it out again — past a handle
/// that is by then a few pixels from the edge. Every editor with a rail answers
/// that with a double-click, and so does this.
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
///
/// The bar's own button closes whatever is in *front*, so a background tab could
/// only be closed by raising it first — and the middle button is a gesture you
/// have to already know. The cross is on the tab in front and on the one under
/// the pointer, which is every row of tabs anybody has used.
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
///
/// Every desktop window answers one, and every row of tabs does. It is not a
/// second place to keep window commands: every row in it is a button that is
/// already on the bar — which is what makes it the answer for a *background*
/// tab, whose window has no bar of its own on screen at all.
#[tracing::instrument(skip_all)]
pub async fn a_right_click_opens_the_windows_own_menu(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const MENU: &str = ".context-menu";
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
///
/// The strips used to overflow all the way out to the window body, and a scroll
/// container's own trailing padding is no part of the region a scroll can reach
/// — so the run ended hard against the edge of the panel while it began eight
/// pixels inside it, and the mixer read as though it had been cut off rather
/// than scrolled. What moves is the run of strips now, in a box the body has
/// already inset on every side.
///
/// Measured rather than looked at: the far end of the run against the far edge
/// of the panel, once the last strip has been scrolled to.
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
///
/// That is what `DragFrom` has said all along and what the drop did not do:
/// every placement named the one window the bar happened to be showing, so a box
/// dragged by its bar arrived somewhere holding one tab and left the rest of
/// itself behind in the dock it came from. Two windows went in and two came out,
/// in different places, from a gesture that moves a window.
///
/// The second half is asserted beside it, because "never split" is the wrong fix
/// and passes the first half on its own.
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
///
/// Closing that window used to unmake the mixer with it, on the argument that a
/// mixer holds nothing but a set of hidden strips and a new one is a new
/// identifier. What that missed is that a set of hidden strips *somebody chose*
/// — beside a name, a colour, which groups are on show and how many at a time —
/// is exactly the thing there was nowhere to get back to: a mixer narrowed to
/// the four channels a job needs was one press from gone.
///
/// The windows menu's run of mixers is the way back, and the one place a mixer
/// is unmade on purpose. The same test as
/// `surface::a_closed_controller_is_kept_and_reopened_from_the_windows_menu`,
/// deliberately: the two are the same kind of thing and are now managed side by
/// side in the one menu, so the day they stop behaving alike is a bug.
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
///
/// A popover is sized by what is in it and has nowhere to wrap to, so
/// `.context-menu` being `width: fit-content` with only the viewport above it
/// meant a `Confirm`'s cost line — a couple of hundred characters saying what an
/// unmaking takes with it — was drawn as one long line across the desk, with the
/// two buttons it is about strung out along the bottom of it.
///
/// Measured rather than read off the stylesheet: what is being asked is whether
/// the cap the cascade arrived at actually bounds the box, and a rule agreeing
/// with itself answers nothing. The number is `$popover-max-width` (28rem) at
/// the browser's own root size, with room for the border and a sub-pixel.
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
    const COST_MENU: &str = "//*[contains(concat(' ', @class, ' '), ' context-menu ')][.//*[@data-test='confirm-cost']]";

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
///
/// Every unnamed mixer is called *Mixer*, so a run of three offered the same row
/// three times and picking the right one meant trying one — which is word for
/// word the complaint a controller's colour already answers. A mixer has a colour
/// from the moment it exists, worked out from its own identifier
/// (`components::auto_color`, shared with the controller so the two runs standing
/// in one menu cannot be told apart by two different wheels), and a name typed
/// on its edit bar is what the row says.
///
/// What is asserted about the colour is the *difference*, not either value:
/// which hue a mixer lands on is the identifier's business and the identifier is
/// random.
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
///
/// Every block draws `block-variant`'s or `block-plain`'s edge on all four
/// sides. Between two blocks that abut — which is every `row`, since a `row` has
/// no gap — that is a double line saying nothing, and where the run is all one
/// tint it is invisible and harmless.
///
/// The transport is where it was neither. Four plain buttons and the record
/// button, so the tinted one was the only block in the run wearing a line
/// anybody could see: a red box drawn round one button, among neighbours with no
/// visible edge at all, which reads as a *bigger* button. It is not bigger — all
/// five are the same rect to the pixel, which this asserts first, because it is
/// the half of the report that turned out to be about the drawing rather than
/// the layout.
///
/// What is asserted about the edge is where it is drawn, not what colour it is:
/// the colour is the variant's business and differs per button by design.
#[tracing::instrument(skip_all)]
pub async fn a_run_of_buttons_carries_one_edge_around_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    /// The horizontal offset of each shadow in a computed `box-shadow`, which is
    /// the first length in each — so a hairline down a *side* is one whose
    /// offset is not zero, and one along the top or bottom is one whose is.
    ///
    /// Read off the computed value rather than off the stylesheet, so what is
    /// checked is what the browser drew.
    fn sides_drawn(shadow: &str) -> usize {
        // Every length in the whole value, in order, four to a shadow: x, y,
        // blur, spread. Collected out of the string rather than by splitting it
        // into shadows first, because a computed colour has commas *and* spaces
        // in it (`rgb(55, 56, 60)`, `color(srgb 0.87 0.34 0.30 / 0.32)`) and no
        // lengths, so it cannot be told from a separator by either.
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
///
/// Solo is the one control that changes what is heard from a window that may not
/// even be open, so the bar carries a lamp for it — drawn only while it is true,
/// which means it is a control that comes and goes in a row that is otherwise
/// fixed. Standing among the readings, every appearance shoved the run after it
/// sideways, the windows button most of all: the one thing in the bar a hand
/// goes to by position, moving out from under the pointer at the exact moment
/// somebody reached for it.
///
/// It is in `.toolbar-end` now, which is flush right and grows leftward, so the
/// lamp arrives at the end of the eye's sweep of the bar and pushes nothing.
/// What is asserted is both halves: where it lands, and what did not move.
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

    // And the lamp is *in* the right-hand group rather than merely somewhere to
    // the right of the readings: it stands immediately before the session
    // picker, one gap away. Asserted as adjacency rather than as "left of the
    // picker", which is also true of every position in the bar — including the
    // one this moved out of.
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
///
/// Pressing the toolbar's clock turns it into a field, and the field closed on
/// `change` — which fires on Enter and on losing focus, but on losing focus
/// *only if the value moved*. So pressing the reading and then clicking anywhere
/// else left a text field standing in the toolbar, with no way back to a reading
/// short of typing a time and pressing Enter. It is `blur` that always fires,
/// and that is what closes it now.
///
/// Escape is asserted beside it, because it is the other way out that changes
/// nothing and the two have to keep agreeing.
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
///
/// Two different numbers decided that, and neither knew about the other: the
/// tab's own padding set the distance from the end of the tab, and the button's
/// `1.5em` height set the distance from the top and bottom of it. At the
/// titlebar's type they came out eight pixels and two and a half — a square very
/// nearly touching the row above and below while standing a clear gap from the
/// end, which is what "the margin is not the same vertically as horizontally"
/// was.
///
/// Measured rather than eyeballed, and asserted as *equality* rather than
/// against a number: which gap it settles on is a taste, and that the four agree
/// is the claim.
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
///
/// The whole of what a MIDI strip is, from the controller: it is added by the same
/// slot every other channel is, it is drawn with everything a sequence has no
/// use for taken away, and the matrix will not join it to an audio end.
///
/// The absences are the assertions. What tells a MIDI strip apart is that it has
/// no fader, no trim and no record arm — so a test that only looked for the
/// glyph would pass on a strip carrying a full set of controls that mean
/// nothing, which is exactly the thing this is drawn to avoid.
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
