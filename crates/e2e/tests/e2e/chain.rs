//! A plugin's own width, its name, and the chain it stands in as a route.

use e2e::TestDriver;
use e2e::prelude::*;

const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIPS: &str = "strip[data-target-type='port']";
const PORT_FX: &str = "strip[data-target-type='port'] [data-test='plugins']";
const GAP: &str = ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']";
const EDITOR: &str = "[data-test='plugin-editor']";

const EQ: &str = "builtin:eq";

/// What a chain slot on the mixer strip wears, which is the plugin's name where
/// it has one and the kind's short tag otherwise.
const SLOT_NAME: &str = "[data-test='plugin-slot'] .livemix-chain-name";

/// The tag on the fixed slot that marks where the fader stands in the chain.
const FADER_NAME: &str = "[data-test='chain-fader'] .livemix-chain-name";

/// The name field, and the routing section holding everything about where the
/// plugin's signal comes from and goes.
const NAME: &str = "[data-test='plugin-name']";
const ROUTING: &str = "[data-test='plugin-routing']";
const WIDTH: &str = "[data-test='plugin-width-select']";

/// One crossing between the strip and one of the plugin's ports, under the
/// port's own row in the editor. The same `.link-toggle` the matrix draws, so it
/// is found the same way.
const CROSS: &str = "[data-test='plugin-chain-cross'] .livemix-link-toggle";
const CROSS_ON: &str = "[data-test='plugin-chain-cross'] .livemix-link-toggle.livemix-on";

/// The same crossing on the matrix, where the chain stands as a line of its own.
const CHAIN_CELL: &str = "[data-test='routing-chain-cell'] .livemix-link-toggle";
const CHAIN_ON: &str = "[data-test='routing-chain-cell'] .livemix-link-toggle.livemix-on";

async fn add_input(driver: &mut TestDriver) -> Result<()> {
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn a_notes_only_bus_picker_follows_the_gap_before_and_after_its_sources(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SYNTH: &str = "[data-test='plugin-pick'][data-kind='builtin:synth']";
    const GENERATOR: &str = "[data-test='plugin-pick'][data-kind='builtin:generator']";
    const EQ_PICK: &str = "[data-test='plugin-pick'][data-kind='builtin:eq']";
    const POWER: &str = "[data-test='plugin-slot'][data-kind='builtin:synth'] .livemix-chain-power";
    const BUS_FX: &str = "strip[data-target-type='bus'] [data-test='plugins']";
    const MIDI_BUS_FX: &str =
        "strip[data-target-type='bus'][data-signal='midi'] [data-test='plugins']";

    async fn bypass(driver: &TestDriver, bypassed: usize) -> Result<()> {
        driver.find_one_by(MIDI_BUS_FX).await?.click().await?;
        driver.wait_count(GAP, 0).await?;
        driver.find_one_by(POWER).await?.click().await?;
        driver
            .wait_count("[data-test='plugin-slot'].livemix-bypassed", bypassed)
            .await?;
        driver.find_one_by(MIDI_BUS_FX).await?.click().await?;
        driver.wait_count(GAP, 3).await?;
        Ok(())
    }

    async fn choices(driver: &TestDriver, gap: usize, audio: bool) -> Result<()> {
        driver.press_nth(GAP, gap).await?;
        driver.wait_count(SYNTH, 1).await?;
        driver.wait_count(GENERATOR, 1).await?;
        driver.wait_count(EQ_PICK, usize::from(audio)).await?;
        driver.press_key(Key::Escape).await?;
        driver.wait_count(".livemix-plugin-picker", 0).await?;
        Ok(())
    }

    driver.wait_page("page-mix").await?;
    // The empty test desk still contains its audio-preset main bus. It keeps
    // every choice; only the MIDI bus added below should be restricted.
    driver
        .wait_count("strip[data-target-type='bus']", 1)
        .await?;
    driver.find_one_by(BUS_FX).await?.click().await?;
    driver.wait_count(GAP, 2).await?;
    choices(driver, 0, true).await?;
    driver.find_one_by(BUS_FX).await?.click().await?;
    driver.wait_count(GAP, 0).await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver
        .find_one_by("[data-test='add-bus']")
        .await?
        .context_click()
        .await?;
    driver
        .find_one_by("[data-test='add-signal-midi']")
        .await?
        .click()
        .await?;
    driver
        .wait_count("strip[data-target-type='bus']", 2)
        .await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(MIDI_BUS_FX).await?.click().await?;
    driver.wait_count(GAP, 2).await?;
    choices(driver, 0, false).await?;
    driver.press_nth(GAP, 1).await?;
    driver.find_one_by(SYNTH).await?.click().await?;
    driver.wait_count(GAP, 3).await?;
    choices(driver, 0, false).await?;
    choices(driver, 1, false).await?;
    choices(driver, 2, true).await?;

    // The power button stands on a slot only while the chain is at rest; while
    // it is being arranged the bin stands there instead.
    bypass(driver, 1).await?;
    choices(driver, 2, false).await?;
    bypass(driver, 0).await?;

    // A pre-fader source also feeds the beginning of the post-fader chain;
    // the later synth did not make that earlier gap useful on its own.
    driver.press_nth(GAP, 0).await?;
    driver.find_one_by(GENERATOR).await?.click().await?;
    driver.wait_count(GAP, 4).await?;
    choices(driver, 0, false).await?;
    choices(driver, 1, true).await?;
    choices(driver, 2, true).await?;
    choices(driver, 3, true).await?;
    Ok(())
}

/// Put an equalizer on `input1` and open its own window.
async fn open_eq(driver: &mut TestDriver) -> Result<()> {
    driver.press_nth(PORT_FX, 0).await?;
    driver.press_nth(GAP, 0).await?;

    let pick = format!("[data-test='plugin-pick'][data-kind='{EQ}']");
    driver.wait_count(&pick, 1).await?;
    driver.find_one_by(&pick).await?.click().await?;

    let slot = format!("[data-test='plugin-slot'][data-kind='{EQ}']");
    driver.wait_count(&slot, 1).await?;
    driver.find_one_by(&slot).await?.click().await?;
    driver.wait_count(EDITOR, 1).await?;
    Ok(())
}

const PICKER: &str = ".livemix-plugin-picker";
const SEARCH: &str = ".livemix-plugin-picker [data-test='plugin-search']";
const PICKS: &str = ".livemix-plugin-picker [data-test='plugin-pick']";
const FAMILIES: &str = ".livemix-plugin-picker [data-test='plugin-families']";
const HEADINGS: &str = ".livemix-plugin-picker [data-test='plugin-family']";
const NONE: &str = ".livemix-plugin-picker [data-test='plugin-none']";

/// Open the effect picker on the first gap of `input1`'s chain, with the
/// hand already in its search field.
async fn open_picker(driver: &TestDriver) -> Result<()> {
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(PICKER, 1).await?;
    driver
        .wait_until("the search field to take the hand", async || {
            Ok(driver.focused_test().await?.as_deref() == Some("plugin-search"))
        })
        .await
}

/// The kinds the picker lists, in the order it lists them.
async fn listed(driver: &TestDriver) -> Result<Vec<String>> {
    let mut kinds = Vec::new();
    for pick in driver.find_all(By::Css(PICKS)).await? {
        kinds.push(pick.attr("data-kind").await?);
    }
    Ok(kinds)
}

/// **Typing narrows the effect picker, the arrows walk what is left and Enter
/// adds the one walked to.** Escape empties a search before it closes the menu.
#[tracing::instrument(skip_all)]
pub async fn a_search_narrows_the_effect_picker(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    driver.press_nth(PORT_FX, 0).await?;
    open_picker(driver).await?;

    let all = listed(driver).await?.len();
    ensure!(all > 2, "an input offers more than a couple of effects");
    let picker = driver.find_one_by(PICKER).await?.rect().await?;
    driver.snapshot("plugin-picker").await?;

    driver.find_one_by(SEARCH).await?.send_keys("GATE").await?;
    driver
        .wait_count(&format!("{PICKS}[data-kind='builtin:expander']"), 1)
        .await?;
    driver.wait_count(PICKS, 1).await?;
    let narrowed = driver.find_one_by(PICKER).await?.rect().await?;
    ensure!(
        (narrowed.x, narrowed.y) == (picker.x, picker.y),
        "the picker stays where it opened: {picker:?} became {narrowed:?}"
    );

    driver.find_one_by(SEARCH).await?.send_keys("zz").await?;
    driver.wait_count(PICKS, 0).await?;
    driver.wait_count(NONE, 1).await?;
    driver.snapshot("plugin-picker-none").await?;

    driver.press_key(Key::Escape).await?;
    driver.wait_count(PICKS, all).await?;
    driver.wait_count(PICKER, 1).await?;
    ensure!(
        driver
            .find_one_by(SEARCH)
            .await?
            .prop("value")
            .await?
            .is_empty()
    );

    driver.find_one_by(SEARCH).await?.send_keys("er").await?;
    driver
        .wait_until("a short search to narrow the list", async || {
            Ok((2..all).contains(&driver.count(PICKS).await?))
        })
        .await?;
    let kinds = listed(driver).await?;
    driver.press_key(Key::Down).await?;
    driver.press_key(Key::Down).await?;
    driver.press_key(Key::Up).await?;
    driver
        .wait_count(
            &format!("{PICKS}.livemix-highlighted[data-kind='{}']", kinds[1]),
            1,
        )
        .await?;
    driver.press_key(Key::Enter).await?;

    driver.wait_count(PICKER, 0).await?;
    driver
        .wait_count(
            &format!("[data-test='plugin-slot'][data-kind='{}']", kinds[1]),
            1,
        )
        .await?;

    driver.press_nth(GAP, 0).await?;
    driver.wait_count(PICKER, 1).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count(PICKER, 0).await?;
    Ok(())
}

/// **A kind of effect narrows the picker to its own**, under no headings,
/// and a search then looks only among them.
#[tracing::instrument(skip_all)]
pub async fn a_kind_of_effect_narrows_the_effect_picker(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    let family = |key: &str| format!("{FAMILIES} [data-test='select-option'][data-choice='{key}']");

    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    driver.press_nth(PORT_FX, 0).await?;
    open_picker(driver).await?;

    let all = listed(driver).await?.len();
    driver
        .wait_count(&format!("{HEADINGS}[data-family='dynamics']"), 1)
        .await?;
    driver
        .wait_count(&format!("{}[aria-pressed='true']", family("all")), 1)
        .await?;

    driver.press_nth(&family("modulation"), 0).await?;
    driver
        .wait_until("the list to hold only modulation", async || {
            Ok(listed(driver).await? == ["builtin:chorus", "builtin:phaser"])
        })
        .await?;
    driver.wait_count(HEADINGS, 0).await?;
    driver.snapshot("plugin-picker-modulation").await?;

    driver
        .wait_until("the search field to take the hand back", async || {
            Ok(driver.focused_test().await?.as_deref() == Some("plugin-search"))
        })
        .await?;
    driver.find_one_by(SEARCH).await?.send_keys("echo").await?;
    driver.wait_count(NONE, 1).await?;

    driver.press_nth(&family("all"), 0).await?;
    driver
        .wait_until("every kind to find the delay again", async || {
            Ok(listed(driver).await? == ["builtin:delay"])
        })
        .await?;
    driver
        .wait_count(&format!("{HEADINGS}[data-family='space']"), 1)
        .await?;

    driver.press_key(Key::Escape).await?;
    driver.wait_count(PICKS, all).await?;
    driver.press_nth(&family("dynamics"), 0).await?;
    driver.wait_count(PICKS, 6).await?;
    driver
        .press_nth(&format!("{PICKS}[data-kind='builtin:limiter']"), 0)
        .await?;
    driver
        .wait_count("[data-test='plugin-slot'][data-kind='builtin:limiter']", 1)
        .await?;
    Ok(())
}

/// What the slot on the strip is calling this effect.
async fn slot_text(driver: &TestDriver) -> Result<String> {
    driver
        .find_one_by(SLOT_NAME)
        .await?
        .prop("textContent")
        .await
}

/// **A named effect is named where it is drawn.** Two of the same kind on one
/// strip are the same three letters twice until somebody says which is which, so
/// the name typed in the editor is what the chain slot wears.
#[tracing::instrument(skip_all)]
pub async fn a_named_effect_is_named_on_the_strip(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    open_eq(driver).await?;

    ensure!(
        slot_text(driver).await? == "EQ",
        "an effect nobody has named wears its kind's tag"
    );

    let field = driver.find_one_by(NAME).await?;
    field.click().await?;
    field.send_keys("Vocal air").await?;
    driver.press_key(Key::Enter).await?;

    driver
        .wait_until("the slot to wear the name", async || {
            Ok(slot_text(driver).await? == "Vocal air")
        })
        .await?;

    // And it survives the round trip, which is the whole point of storing it.
    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    driver
        .wait_until("the name to come back", async || {
            Ok(slot_text(driver).await? == "Vocal air")
        })
        .await?;

    Ok(())
}

/// Fail if the tag on any chain slot, the fader's marker included, is cut
/// short, saying `when`.
async fn tags_drawn_whole(driver: &TestDriver, when: &str) -> Result<()> {
    let slots = driver.find_all(By::Css(SLOT_NAME)).await?;
    ensure!(!slots.is_empty(), "no chain slot is drawn {when}");
    let faders = driver.find_all(By::Css(FADER_NAME)).await?;
    ensure!(!faders.is_empty(), "no fader marker is drawn {when}");

    for name in slots.into_iter().chain(faders) {
        let text = name.prop("textContent").await?;
        let shown = name.prop("clientWidth").await?.parse::<f64>()?;
        let whole = name.prop("scrollWidth").await?.parse::<f64>()?;
        ensure!(
            whole <= shown,
            "the slot's tag {text:?} is cut to {shown}px of {whole}px {when}"
        );
    }

    Ok(())
}

/// **A chain slot draws its whole tag at the default strip width.** The tags
/// are kept to three characters for translators because that is what a slot has
/// room for, and the compressor's is the widest of them. It has to fit while
/// the chain is being arranged as well as at rest, which is when a slot wore
/// both its power button and its bin and cut the tag to its first letter. The
/// marker for where the fader stands is held to the same room, which it
/// overran by spelling the word out beside a larger glyph.
#[tracing::instrument(skip_all)]
pub async fn a_chain_slot_draws_its_whole_tag(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const COMPRESSOR: &str = "builtin:compressor";

    driver.wait_page("page-mix").await?;
    add_input(driver).await?;

    driver
        .wait_count("strip[data-target-type='port'][data-units='2']", 1)
        .await?;

    driver.press_nth(PORT_FX, 0).await?;
    driver.press_nth(GAP, 0).await?;
    let pick = format!("[data-test='plugin-pick'][data-kind='{COMPRESSOR}']");
    driver.wait_count(&pick, 1).await?;
    driver.find_one_by(&pick).await?.click().await?;
    driver
        .wait_count(
            &format!("[data-test='plugin-slot'][data-kind='{COMPRESSOR}']"),
            1,
        )
        .await?;

    tags_drawn_whole(driver, "while the chain is arranged").await?;

    driver.press_nth(PORT_FX, 0).await?;
    driver.wait_count(GAP, 0).await?;

    tags_drawn_whole(driver, "at rest").await?;
    Ok(())
}

/// **A long chain at rest keeps its tags whole.** Put away, a chain holding
/// more slots than its strip has room for scrolls in its own box, and in Chrome
/// that box draws a scrollbar inside the strip. A thin one leaves a slot just
/// room for the compressor's tag, the widest there is; the full one cut every
/// tag to a letter or two. Headless Firefox narrows the slot for its own
/// scrollbar too, though less than Chrome did, so this holds the tags whole
/// there and says nothing about the width of Chrome's.
#[tracing::instrument(skip_all)]
pub async fn a_long_chain_at_rest_draws_its_whole_tags(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SHORT: (u32, u32) = (1280, 700);
    const LONG: usize = 12;
    const KINDS: [&str; 2] = ["builtin:compressor", EQ];
    const CHAIN: &str = "strip[data-target-type='port'] .livemix-chain";

    driver.wait_page("page-mix").await?;
    driver.set_window_size(SHORT.0, SHORT.1).await?;
    add_input(driver).await?;

    driver.press_nth(PORT_FX, 0).await?;

    for n in 0..LONG {
        driver.press_nth(GAP, 0).await?;
        let pick = format!("[data-test='plugin-pick'][data-kind='{}']", KINDS[n % 2]);
        driver.wait_count(&pick, 1).await?;
        driver.find_one_by(&pick).await?.click().await?;
        driver
            .wait_count("[data-test='plugin-slot']", n + 1)
            .await?;
    }

    driver.press_nth(PORT_FX, 0).await?;
    driver.wait_count(GAP, 0).await?;

    let chain = driver.find_one_by(CHAIN).await?;
    driver
        .wait_until("the chain at rest to scroll", async || {
            let shown = chain.prop("clientHeight").await?.parse::<f64>()?;
            let whole = chain.prop("scrollHeight").await?.parse::<f64>()?;
            Ok(whole > shown + 1.0)
        })
        .await?;

    tags_drawn_whole(driver, "in a long chain at rest").await?;
    Ok(())
}

/// **Arranging a chain grows it rather than scrolling it.** Opening the chain
/// for arranging widens every gap between its slots, and in a short window that
/// used to overrun the chain's box. Chrome then drew a scrollbar inside the
/// strip that took a quarter of its width from every slot and cut the tags
/// short again. Headless Firefox's classic scrollbar narrows a slot too, by
/// about 12px, but how much depends on the browser and the chain's scrollbar
/// width, so the box is held to not scroll at all rather than the tags alone.
#[tracing::instrument(skip_all)]
pub async fn arranging_a_chain_grows_it_rather_than_scroll(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const SHORT: (u32, u32) = (1280, 700);
    const KINDS: [&str; 3] = ["builtin:compressor", EQ, "builtin:compressor"];
    const ARRANGED: &str = "strip[data-target-type='port'] .livemix-chain.livemix-adding";

    driver.wait_page("page-mix").await?;
    driver.set_window_size(SHORT.0, SHORT.1).await?;
    add_input(driver).await?;

    driver.press_nth(PORT_FX, 0).await?;

    for (n, kind) in KINDS.into_iter().enumerate() {
        driver.press_nth(GAP, 0).await?;
        let pick = format!("[data-test='plugin-pick'][data-kind='{kind}']");
        driver.wait_count(&pick, 1).await?;
        driver.find_one_by(&pick).await?.click().await?;
        driver
            .wait_count("[data-test='plugin-slot']", n + 1)
            .await?;
    }

    let chain = driver.find_one_by(ARRANGED).await?;
    let shown = chain.prop("clientHeight").await?.parse::<f64>()?;
    let whole = chain.prop("scrollHeight").await?.parse::<f64>()?;
    ensure!(
        whole <= shown,
        "the chain being arranged scrolls: {shown}px of its {whole}px are shown"
    );

    tags_drawn_whole(driver, "while the chain is arranged").await?;
    Ok(())
}

/// **A plugin given a width of its own has to be wired to the strip.** Following
/// the strip there is one crossing each way and the in-chain switch already is
/// it; at a width of its own there is a choice, so the crossings are drawn.
#[tracing::instrument(skip_all)]
pub async fn a_width_of_its_own_opens_the_chain_out(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    open_eq(driver).await?;

    driver.wait_count(ROUTING, 1).await?;

    // A fresh port is stereo and a fresh plugin follows it, so the two widths
    // agree and there is nothing to choose between.
    driver.wait_count(CROSS, 0).await?;

    driver.find_one_by(WIDTH).await?.click().await?;
    driver
        .find_one_by_xpath("//*[@data-test='select-option'][.='Mono']")
        .await?
        .click()
        .await?;

    // Two channels into one on the way in, one back into two on the way out.
    driver.wait_count(CROSS, 4).await?;
    driver.wait_count(CROSS_ON, 4).await?;

    // Taking one crossing off leaves the rest standing: the map is the map.
    driver.press_nth(CROSS_ON, 0).await?;
    driver.wait_count(CROSS_ON, 3).await?;

    driver.reload().await?;
    driver.wait_page("page-mix").await?;

    let slot = format!("[data-test='plugin-slot'][data-kind='{EQ}']");
    driver.wait_count(&slot, 1).await?;
    driver.find_one_by(&slot).await?.click().await?;
    driver.wait_count(EDITOR, 1).await?;

    driver.wait_count(CROSS_ON, 3).await?;
    driver.snapshot("plugin-routing").await?;

    Ok(())
}

/// The line under the width saying how the strip's channels reach an effect of
/// another width.
const FOLD: &str = "[data-test='plugin-width-fold']";

/// Choose `width` from the plugin's own Channels select.
async fn choose_width(driver: &TestDriver, width: &str) -> Result<()> {
    driver.find_one_by(WIDTH).await?.click().await?;
    driver
        .find_one_by_xpath(&format!(
            "//*[@data-test='select-option'][starts-with(., '{width}')]"
        ))
        .await?
        .click()
        .await?;
    Ok(())
}

/// Wait for the fold line to say `fold` in words holding `words`.
async fn fold_says(driver: &TestDriver, fold: &str, words: &str) -> Result<()> {
    let selector = format!("{FOLD}[data-fold='{fold}']");
    driver.wait_count(&selector, 1).await?;
    let text = driver
        .find_one_by(&selector)
        .await?
        .prop("textContent")
        .await?;
    ensure!(
        text.contains(words),
        "the fold line reads {text:?}, which does not say {words:?}"
    );
    Ok(())
}

/// **An effect of another width says how the strip reaches it.** A mono effect
/// on a stereo strip is fed both sides summed and spread back, a stereo one on
/// a mono strip the reverse; where the widths agree nothing is said.
#[tracing::instrument(skip_all)]
pub async fn an_effect_of_another_width_says_how_it_is_fed(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    open_eq(driver).await?;
    driver.wait_count(ROUTING, 1).await?;
    driver.wait_count(FOLD, 0).await?;

    choose_width(driver, "Mono").await?;
    fold_says(driver, "fx-width-sums", "2 channels into 1").await?;

    choose_width(driver, "Stereo").await?;
    driver.wait_count(FOLD, 0).await?;

    driver
        .strip_menu(
            "strip[data-target-type='port'] [data-test='strip-menu']",
            0,
            "config",
        )
        .await?;
    driver.choose("kind", "mono").await?;
    driver.close_menu().await?;

    let slot = format!("[data-test='plugin-slot'][data-kind='{EQ}']");
    driver.find_one_by(&slot).await?.click().await?;
    driver.wait_count(EDITOR, 1).await?;

    fold_says(driver, "fx-width-spreads", "single channel across 2").await?;

    choose_width(driver, "Follow").await?;
    driver.wait_count(FOLD, 0).await?;

    Ok(())
}

/// **The chain stands on the matrix like anything else.** A press on a port
/// opens the window aimed at it, and the chain is a line of the other axis --
/// so what the in-chain switch says can be said there too, channel by channel.
#[tracing::instrument(skip_all)]
pub async fn the_chain_is_a_line_of_the_matrix(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    open_eq(driver).await?;

    let port = "[data-test='plugin-port-row'][data-side='input'][data-port='0'] \
         [data-test='plugin-port-open']";

    driver.press_nth(port, 0).await?;

    // The audio input is joined by default, so its crossing with the chain is
    // made rather than merely offered.
    driver.wait_count(CHAIN_CELL, 1).await?;
    driver.wait_count(CHAIN_ON, 1).await?;

    // And pressing it off takes the port off the chain, which the editor's own
    // switch then says too.
    driver.press_nth(CHAIN_ON, 0).await?;
    driver.wait_count(CHAIN_ON, 0).await?;

    driver.snapshot("routing-chain").await?;

    Ok(())
}

/// The tap grid, and one crossing of it against a bus.
const TAP_OFF: &str = "[data-test='routing-tap-cell'] .livemix-link-toggle.livemix-off";
const TAP_ON: &str = "[data-test='routing-tap-cell'] .livemix-link-toggle.livemix-on";
const SHOW_FX_FROM: &str = "[data-axis='from'] [data-test='routing-fx']:not([aria-disabled])";

/// **An effect on an input channel feeds a bus the way that channel's own send
/// does.** A bus takes its sources part-way through the cycle, so only an input
/// channel's chain can reach one — an effect on an output channel is offered the
/// ports and not the bus.
#[tracing::instrument(skip_all)]
pub async fn an_input_effect_taps_a_bus(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    driver.wait_page("page-mix").await?;

    add_input(driver).await?;
    open_eq(driver).await?;

    driver.open_window("toolbar-routing").await?;
    driver.press_nth(SHOW_FX_FROM, 0).await?;

    // One output against the desk's own `main` bus, offered and not yet made.
    driver.wait_count(TAP_OFF, 1).await?;
    driver.wait_count(TAP_ON, 0).await?;

    driver.press_nth(TAP_OFF, 0).await?;
    driver.wait_count(TAP_ON, 1).await?;

    driver.snapshot("routing-bus-tap").await?;

    Ok(())
}
