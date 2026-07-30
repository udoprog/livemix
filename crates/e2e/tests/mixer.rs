//! What one mixer shows is the mixer's own, and it is said while the surface is
//! unlocked.
//!
//! Both of these go through the edit lock, because that is where every decision
//! about the arrangement now lives: which strips a view holds, and which inputs
//! feed a bus. Locked, the surface is faders and nothing else.

use e2e::prelude::*;

/// The mixer's Edit toggle, in its titlebar.
const EDIT: &str = "[data-test='mix-edit']";

/// The row that says what this view shows. Only up while unlocked.
const EDIT_BAR: &str = "mix-edit-bar";

/// The eye on each strip, which is the same rule: only while unlocked.
const STRIP_SHOWN: &str = "[data-test='strip-shown']";

/// The one bus strip, its sources button, and the heading of the section its
/// sends take over.
const BUS_SOURCES: &str = "strip[data-target-type='bus'] [data-test='sources']";
const SENDS_TITLE: &str = "[data-test='sends-title']";

/// Every input strip, and the link button each carries while sends are being
/// wired up.
const INPUT_STRIPS: &str = "strip[data-target-type='bus-input']";
const STRIP_LINK: &str = "[data-test='strip-link']";

/// The input strips themselves, as opposed to the sends standing in their place.
const INPUT_PORTS: &str = "strip[data-target-type='port']";

/// One group's pages, and the one it is turned to. They stand at the head of the
/// run they page rather than in its heading.
const PAGE: &str = "[data-test='mix-page']";
const PAGE_ACTIVE: &str = "[data-test='mix-page'].active";

/// The row holding both of the presses about whether a strip is on the surface
/// at all: hidden from this view, or taken off the mixer entirely.
///
/// Named by what is *in* it rather than by a class of its own, because every
/// line of a strip is the same `row` — which is the point of the row — and
/// what tells this one apart is that it holds those two.
const PORT_TOOLS: &str = "strip[data-target-type='port'] \
     row:has([data-test='strip-shown']):has([data-test='strip-remove'])";

/// The same row on a send strip. See [`PORT_TOOLS`].
const SEND_TOOLS: &str = "strip[data-target-type='bus-input'] \
     row:has([data-test='strip-shown']):has([data-test='strip-remove'])";

/// Locked, a mixer is faders. Everything that says what it *shows* — the name,
/// the group toggles, the page size, and the eye on each strip — belongs to the
/// arrangement rather than to the mix, so it appears with the edit lock and goes
/// with it.
#[tokio::test]
#[tracing::instrument]
async fn what_a_view_shows_is_said_only_while_unlocked() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        driver.wait_count(EDIT_BAR, 0).await?;
        driver.wait_count(STRIP_SHOWN, 0).await?;

        driver.find_one_by(EDIT).await?.click().await?;

        driver.wait_count(EDIT_BAR, 1).await?;
        // One eye per strip on the surface, so at least the bus has one.
        ensure!(
            !driver.find_all(By::Css(STRIP_SHOWN)).await?.is_empty(),
            "no strip offered to be hidden"
        );

        driver.find_one_by(EDIT).await?.click().await?;

        driver.wait_count(EDIT_BAR, 0).await?;
        driver.wait_count(STRIP_SHOWN, 0).await?;
        Ok(())
    })
    .await?;

    Ok(())
}

/// Send to fader: the sends take the inputs' place and say whose they are.
/// Unlocked, every input is there whether or not it is routed, each with the
/// button that makes the route.
#[tokio::test]
#[tracing::instrument]
async fn sends_replace_the_inputs_and_are_wired_from_there() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        // The surface ships with one bus and no ports, so there is an input to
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

        driver.find_one_by(BUS_SOURCES).await?.click().await?;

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
        // every input there with the button that would route it.
        driver.wait_count(INPUT_STRIPS, 0).await?;
        driver.find_one_by(EDIT).await?.click().await?;

        // The input is offered even though nothing routes it yet, carrying the
        // button that would.
        driver.wait_count(INPUT_STRIPS, 1).await?;
        driver.wait_count(STRIP_LINK, 1).await?;

        // Pressing it routes the send, and the button says so at once.
        driver.find_one_by(STRIP_LINK).await?.click().await?;
        driver
            .wait_count("[data-test='strip-link'].active", 1)
            .await?;

        // Routed, so it survives the surface being locked.
        driver.find_one_by(EDIT).await?.click().await?;
        driver.wait_count(INPUT_STRIPS, 1).await?;
        driver.find_one_by(EDIT).await?.click().await?;

        // And pressing it again takes the route back out, which is the half
        // that was missing: the button has to work both ways.
        driver.find_one_by(STRIP_LINK).await?.click().await?;
        driver
            .wait_count("[data-test='strip-link'].active", 0)
            .await?;

        driver.find_one_by(EDIT).await?.click().await?;
        driver.wait_count(INPUT_STRIPS, 0).await?;
        driver.find_one_by(EDIT).await?.click().await?;

        // Pressing the bus again gives the inputs their section back.
        driver.find_one_by(BUS_SOURCES).await?.click().await?;
        driver.wait_count(SENDS_TITLE, 0).await?;
        Ok(())
    })
    .await?;

    Ok(())
}

/// Hiding a strip has to show on the surface that asked for it, immediately.
/// This is the local-update rule: a change this client made is never reported
/// back to it, so a mutator that does not apply it here is a button that does
/// nothing.
#[tokio::test]
#[tracing::instrument]
async fn hiding_a_strip_shows_on_the_surface_that_asked() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.find_one_by(EDIT).await?.click().await?;

        driver.wait_count(STRIP_SHOWN, 1).await?;
        driver
            .wait_count("[data-test='strip-shown'].hidden", 0)
            .await?;

        driver.find_one_by(STRIP_SHOWN).await?.click().await?;

        // Marked here and now, without waiting for a report that is never coming.
        driver
            .wait_count("[data-test='strip-shown'].hidden", 1)
            .await?;
        Ok(())
    })
    .await?;

    Ok(())
}

/// A paged group says which strips are on each page and is turned by pressing
/// one, beside the strips rather than in the heading above them. The buttons are
/// a way *between* pages rather than part of the arrangement, so unlike the edit
/// bar they stay once the surface is locked again.
#[tokio::test]
#[tracing::instrument]
async fn a_paged_group_names_its_pages_beside_the_strips() -> Result<()> {
    e2e::run(async |driver, _| {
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
        driver.wait_texts(PAGE, ["1–4", "5"]).await?;

        driver.wait_count(INPUT_PORTS, 4).await?;
        driver.wait_count(PAGE_ACTIVE, 1).await?;

        // The last page holds the one strip it is named after.
        driver.find_all(By::Css(PAGE)).await?[1].click().await?;
        driver.wait_count(INPUT_PORTS, 1).await?;

        // Locked, the surface is faders — but a fader on another page is still
        // reachable, so the column stays where the edit bar goes.
        driver.find_one_by(EDIT).await?.click().await?;
        driver.wait_count(EDIT_BAR, 0).await?;
        driver.wait_count(PAGE, 2).await?;

        driver.find_all(By::Css(PAGE)).await?[0].click().await?;
        driver.wait_count(INPUT_PORTS, 4).await?;
        Ok(())
    })
    .await?;

    Ok(())
}

/// Which page a run is turned to is part of what the view shows, so it is
/// stored with the rest of it: a session is one arrangement looked at from
/// however many screens are on it, and a page turned on one of them is not a
/// fact about that browser.
#[tokio::test]
#[tracing::instrument]
async fn a_turned_page_is_remembered_across_a_reload() -> Result<()> {
    e2e::run(async |driver, _| {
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

        driver.wait_texts(PAGE, ["1–4", "5"]).await?;
        driver.find_all(By::Css(PAGE)).await?[1].click().await?;
        driver.wait_count(INPUT_PORTS, 1).await?;

        driver.reload().await?;
        driver.wait_page("page-mix").await?;

        // Back on the page it was left on, holding the one strip that page is
        // named after — and not on the first, which is where a surface that had
        // forgotten would come up.
        driver.wait_texts(PAGE, ["1–4", "5"]).await?;
        driver.wait_count(INPUT_PORTS, 1).await?;

        // Turning back is remembered the same way round.
        driver.find_all(By::Css(PAGE)).await?[0].click().await?;
        driver.wait_count(INPUT_PORTS, 4).await?;

        driver.reload().await?;
        driver.wait_page("page-mix").await?;
        driver.wait_count(INPUT_PORTS, 4).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// What a mixer's inputs section has been given over to is part of what that
/// view *shows*, so it is stored with the rest of it rather than held as
/// interaction state beside the lock: a mixer given over to a bus's sends is
/// being used that way for as long as that bus is being worked on, and a surface
/// that came back showing its inputs is a surface that forgot what it was set
/// to.
///
/// A reload is the only way to ask what the *server* holds — everything drawn
/// after an edit is this browser's own copy, since a change is never reported
/// back to whoever made it.
#[tokio::test]
#[tracing::instrument]
async fn send_to_fader_is_remembered_across_a_reload() -> Result<()> {
    e2e::run(async |driver, _| {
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
        driver.find_one_by(BUS_SOURCES).await?.click().await?;
        driver.wait_count(SENDS_TITLE, 1).await?;

        driver.reload().await?;
        driver.wait_page("page-mix").await?;

        // Still the bus's section, and still not the inputs' — the port is
        // there, and it is not what this column is showing.
        driver.wait_count(SENDS_TITLE, 1).await?;
        driver.wait_count(INPUT_PORTS, 0).await?;

        // And handing it back is remembered the same way round.
        driver.find_one_by(BUS_SOURCES).await?.click().await?;
        driver.wait_count(SENDS_TITLE, 0).await?;

        driver.reload().await?;
        driver.wait_page("page-mix").await?;

        driver.wait_count(SENDS_TITLE, 0).await?;
        driver.wait_count(INPUT_PORTS, 1).await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// A strip drawn in the sends section is still a strip: it stands beside the
/// bus strips in the group next to it, so it has to be the same height as them.
/// What makes that true is the chain rail, which every strip keeps and which
/// expands to take up whatever controls that strip does not have.
#[tokio::test]
#[tracing::instrument]
async fn a_send_strip_is_the_same_height_as_the_strips_beside_it() -> Result<()> {
    e2e::run(async |driver, _| {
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
        driver.find_one_by(BUS_SOURCES).await?.click().await?;
        driver.wait_count(INPUT_STRIPS, 1).await?;

        let send = driver
            .find_one_by(INPUT_STRIPS)
            .await?
            .prop("offsetHeight")
            .await?;

        let bus = driver
            .find_one_by("strip[data-target-type='bus']")
            .await?
            .prop("offsetHeight")
            .await?;

        ensure!(
            send == bus && !send.is_empty(),
            "a send strip is {send}px beside a bus strip of {bus}px"
        );

        Ok(())
    })
    .await?;

    Ok(())
}

/// The sends section *is* the inputs section, so a strip in it is still an
/// input strip: it can be hidden from this view and taken off the surface, just
/// as it can in the column it replaced. Losing those made the same port
/// removable in one section and not in the other, which is the section lying
/// about what it is showing.
#[tokio::test]
#[tracing::instrument]
async fn a_send_strip_keeps_the_controls_an_input_strip_has() -> Result<()> {
    e2e::run(async |driver, _| {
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

        // What the input strip offers while unlocked, and that the eye and the
        // bin share one row rather than costing the strip a row each.
        driver.wait_count(PORT_TOOLS, 1).await?;
        driver
            .wait_count(
                "strip[data-target-type='port'] [data-test='strip-remove']",
                1,
            )
            .await?;

        driver.find_one_by(BUS_SOURCES).await?.click().await?;
        driver.wait_count(INPUT_STRIPS, 1).await?;

        // And the same strip in the sends section offers exactly the same.
        driver.wait_count(SEND_TOOLS, 1).await?;
        driver
            .wait_count(
                "strip[data-target-type='bus-input'] [data-test='strip-shown']",
                1,
            )
            .await?;
        driver
            .wait_count(
                "strip[data-target-type='bus-input'] [data-test='strip-remove']",
                1,
            )
            .await?;

        Ok(())
    })
    .await?;

    Ok(())
}

/// No mixer is special: another is opened from the status bar, which is the
/// only thing that can work once the workspace is empty, and two of them share
/// the centre as tabs.
#[tokio::test]
#[tracing::instrument]
async fn the_status_bar_opens_another_mixer() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;

        // One mixer, so the centre has nothing to tab between.
        driver.wait_count(".window-tabs .tab", 0).await?;

        driver
            .find_one_by("[data-test='status-add-mix']")
            .await?
            .click()
            .await?;

        // Two now, taking turns in the centre.
        driver.wait_count(".window-tabs .tab", 2).await?;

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

        // And the surface can be closed like any other window, first one
        // included: back to a single tabless mixer.
        driver
            .find_one_by(".window-tabs .tab.active")
            .await?
            .click()
            .await?;

        Ok(())
    })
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
#[tokio::test]
#[tracing::instrument]
async fn strips_fill_the_height_of_the_window_they_are_in() -> Result<()> {
    e2e::run(async |driver, _| {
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

        ensure!(inner > 0.0, "the surface has no height at all");

        // The strips take everything the workspace has but its own padding.
        ensure!(
            groups / inner > 0.9,
            "the strips come to {groups}px in a {inner}px surface, so they are \
             sized by their own controls rather than by the window"
        );

        Ok(())
    })
    .await?;

    Ok(())
}

/// Every mixer closes, the last one included. It was unconditionally present
/// for a while, so the close button took it out of the open set and the render
/// put it straight back — a button that did nothing.
#[tokio::test]
#[tracing::instrument]
async fn the_last_mixer_can_be_closed() -> Result<()> {
    e2e::run(async |driver, _| {
        driver.wait_page("page-mix").await?;
        driver.wait_count("workspace", 1).await?;

        driver
            .find_one_by(".window .window-btn[title='Close']")
            .await?
            .click()
            .await?;

        // Gone, and the workspace with it.
        driver.wait_count("workspace", 0).await?;

        // And the status bar brings one back, which is the only way left.
        driver
            .find_one_by("[data-test='status-add-mix']")
            .await?
            .click()
            .await?;

        driver.wait_count("workspace", 1).await?;
        Ok(())
    })
    .await?;

    Ok(())
}
