//! A dynamics plugin's own picture: the transfer curve, and the meters read
//! against it.

use e2e::prelude::*;

const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIP: &str = "strip[data-target-type='port']";

/// The chain rail, the gap an effect is dropped into, and the compressor.
const PLUGINS: &str = "strip[data-target-type='port'] [data-test='plugins']";
const GAP: &str = ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']";
const PICK: &str = "[data-test='plugin-pick'][data-kind='builtin:compressor']";
const SLOT: &str = "[data-test='plugin-slot'][data-kind='builtin:compressor']";

/// The same, for the expander.
const PICK_EXPANDER: &str = "[data-test='plugin-pick'][data-kind='builtin:expander']";
const SLOT_EXPANDER: &str = "[data-test='plugin-slot'][data-kind='builtin:expander']";

/// The ratio row of whichever dynamics plugin is open, found by the control it
/// *is* rather than by what it reads: every parameter row carries its own
/// address, and a key is the tail of one.
const RATIO: &str = ".livemix-plugin-param[data-control$='/ratio']";
const RATIO_VALUE: &str =
    ".livemix-plugin-param[data-control$='/ratio'] .livemix-plugin-param-value";
/// The slider itself. A parameter's control is the project's own `Slider` now,
/// where it was a native `<input type="range">`, so what it holds is
/// `aria-valuenow` and what says it is out of play is `aria-disabled`.
const RATIO_SLIDER: &str = ".livemix-plugin-param[data-control$='/ratio'] slider";
/// The reading opened as a field, which is what a press on it makes of it, and
/// the row's own name, which is somewhere neutral to press to leave the field.
const RATIO_FIELD: &str = ".livemix-plugin-param[data-control$='/ratio'] .livemix-value-field";
const RATIO_NAME: &str = ".livemix-plugin-param[data-control$='/ratio'] .livemix-plugin-param-name";

/// The press beside that slider. Only an expander's params carry a gate at
/// all, and `plugins.rs` draws it as this chip rather than folding it into
/// the generic parameter rows, so a compressor never has one to find.
const GATE: &str = "[data-test='plugin-gate']";

/// The knee row, which an expander offers only while it is still a slope. A
/// gate steps, and `dsp::expander_out_db` reads its knee as zero, so the row
/// goes away with the press rather than sitting there doing nothing.
const KNEE: &str = ".livemix-plugin-param[data-control$='/knee']";

/// How deep the gate goes, which is the other thing about an expander that has
/// an end past which there is no number worth printing.
const RANGE_SLIDER: &str = ".livemix-plugin-param[data-control$='/range'] slider";
const RANGE_VALUE: &str =
    ".livemix-plugin-param[data-control$='/range'] .livemix-plugin-param-value";

/// The plot and the run of meters beside it.
const PLOT: &str = ".livemix-transfer-plot";
const READOUT: &str = ".livemix-transfer-readout";
const BAR: &str = ".transfer-level";
const VALUE: &str = ".livemix-transfer-readout-value";
const UNIT: &str = ".livemix-transfer-readout-unit";

/// The slot's own trash button, only drawn while the rail is in add/remove
/// mode; the same button a right-click's menu reaches by another door.
const REMOVE_BUTTON: &str =
    "[data-test='plugin-slot'][data-kind='builtin:compressor'] [data-test='plugin-remove']";
const MENU_REMOVE: &str = "[data-test='plugin-menu-remove']";
const REMOVE_CONFIRM: &str = "[data-test='plugin-remove-confirm']";

/// Put a compressor on a fresh input and open its own editor window, which is
/// what a press on its slot in the rail does.
async fn open_compressor(driver: &TestDriver) -> Result<()> {
    open_dynamics(driver, PICK, SLOT).await
}

/// The same for an expander, with a different curve and two more controls.
async fn open_expander(driver: &TestDriver) -> Result<()> {
    open_dynamics(driver, PICK_EXPANDER, SLOT_EXPANDER).await
}

async fn open_dynamics(driver: &TestDriver, pick: &str, slot: &str) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.press_nth(PLUGINS, 0).await?;
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(pick, 1).await?;
    driver.find_one_by(pick).await?.click().await?;

    driver.wait_count(slot, 1).await?;
    driver.find_one_by(slot).await?.click().await?;
    driver.wait_count(PLOT, 1).await?;

    Ok(())
}

/// **One run of meters, and one unit for the run.**
#[tracing::instrument(skip_all)]
pub async fn a_plugins_meters_stand_together_beside_its_curve(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_compressor(driver).await?;

    driver.wait_count(GATE, 0).await?;

    driver.wait_count(READOUT, 1).await?;
    driver.wait_count(BAR, 3).await?;

    driver.wait_count(VALUE, 3).await?;
    driver.wait_count(UNIT, 1).await?;

    let readings = driver.find_all_texts(VALUE).await?;

    for reading in &readings {
        ensure!(
            !reading.contains("dB"),
            "a reading says {reading:?}, and the unit belongs to the run"
        );
    }

    let banded = driver.find_all(By::Css(BAR)).await?;
    let mut plain = 0;

    for meter in &banded {
        if !meter.attr("style").await?.contains("--meter") {
            plain += 1;
        }
    }

    ensure!(
        plain == 1,
        "{plain} of {} meters are unbanded; only the reduction should be",
        banded.len()
    );

    driver.snapshot("transfer-meters").await?;

    Ok(())
}

/// **An expander's infinite ratio is a press beside the slider, not the top of
/// its travel.** And the press takes the knee off the panel with it, because a
/// gate has none to set.
#[tracing::instrument(skip_all)]
pub async fn an_expanders_gate_is_a_press_beside_its_ratio(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_expander(driver).await?;

    driver.wait_count(RATIO, 1).await?;
    driver.wait_count(GATE, 1).await?;
    driver.wait_count(KNEE, 1).await?;

    driver.wait_texts(RATIO_VALUE, ["2.0:1"]).await?;

    let held = driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?;

    ensure!(
        driver
            .find_one_by(RATIO_SLIDER)
            .await?
            .attr("aria-disabled")
            .await?
            .is_empty(),
        "the ratio is out of play before anything has been pressed"
    );

    driver.snapshot("expander-ratio").await?;

    driver.find_one_by(GATE).await?.click().await?;

    driver.wait_texts(RATIO_VALUE, ["∞:1"]).await?;

    driver.wait_count(KNEE, 0).await?;

    let slider = driver.find_one_by(RATIO_SLIDER).await?;

    ensure!(
        slider.attr("aria-disabled").await? == "true",
        "the ratio slider still answers the hand while the gate is deciding it"
    );

    ensure!(
        slider.attr("aria-valuenow").await? == held,
        "the slider moved to {} from {held} on its way out of play",
        slider.attr("aria-valuenow").await?
    );

    ensure!(
        driver.find_one_by(GATE).await?.attr("aria-pressed").await? == "true",
        "the press does not say it is the one deciding the ratio"
    );

    driver.snapshot("expander-gate").await?;

    driver.find_one_by(GATE).await?.click().await?;
    driver.wait_texts(RATIO_VALUE, ["2.0:1"]).await?;
    driver.wait_count(KNEE, 1).await?;

    ensure!(
        driver
            .find_one_by(RATIO_SLIDER)
            .await?
            .attr("aria-disabled")
            .await?
            .is_empty(),
        "the slider is still out of play with the gate let go"
    );

    driver.wait_texts(RANGE_VALUE, ["40.0 dB"]).await?;
    driver.find_one_by(RANGE_SLIDER).await?.click().await?;
    driver.press_key(Key::End).await?;
    driver.wait_texts(RANGE_VALUE, ["∞ dB"]).await?;

    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn a_narrow_plugin_keeps_its_controls_inside_the_panel(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.set_window_size(1600, 900).await?;
    open_expander(driver).await?;
    const EDITOR: &str = "[data-test='plugin-editor']";
    const MAXIMIZE: &str =
        "//*[@data-window][.//*[@data-test='plugin-editor']]//*[@data-test='window-maximize']";

    let editor = driver.find_one_by(EDITOR).await?;
    let width = editor.rect().await?.width;
    ensure!(
        (280.0..=320.0).contains(&width),
        "the narrow fixture is {width}px wide"
    );
    assert_plugin_bounds(driver).await?;
    let label = driver.find_one_by(RATIO_NAME).await?.rect().await?;
    let slider = driver.find_one_by(RATIO_SLIDER).await?.rect().await?;
    ensure!(
        label.y + label.height <= slider.y,
        "the narrow label must stand above its controls"
    );

    driver.find_one_by(GATE).await?.click().await?;
    driver.wait_texts(RATIO_VALUE, ["∞:1"]).await?;
    driver.wait_count(KNEE, 0).await?;
    assert_plugin_bounds(driver).await?;
    driver.find_one_by(GATE).await?.click().await?;
    driver.wait_count(KNEE, 1).await?;
    driver.find_one_by(RATIO_VALUE).await?.click().await?;
    driver.wait_count(RATIO_FIELD, 1).await?;
    assert_plugin_bounds(driver).await?;
    driver
        .find_one_by(RATIO_FIELD)
        .await?
        .send_keys("8.0:1")
        .await?;
    driver.press_key(Key::Enter).await?;
    driver.wait_texts(RATIO_VALUE, ["8.0:1"]).await?;
    driver.find_one_by(RATIO_SLIDER).await?.click().await?;
    driver.press_key(Key::End).await?;
    driver.wait_texts(RATIO_VALUE, ["20.0:1"]).await?;

    driver.find_one_by_xpath(MAXIMIZE).await?.click().await?;
    driver
        .wait_until("the plugin to have a wide layout", async || {
            Ok(driver.find_one_by(EDITOR).await?.rect().await?.width > 500.0)
        })
        .await?;
    assert_plugin_bounds(driver).await?;
    let label = driver.find_one_by(RATIO_NAME).await?.rect().await?;
    let slider = driver.find_one_by(RATIO_SLIDER).await?.rect().await?;
    ensure!(
        (label.y + label.height * 0.5 - slider.y - slider.height * 0.5).abs() < 1.0,
        "wide parameter rows must retain their side-by-side layout"
    );
    driver.find_one_by(GATE).await?.click().await?;
    driver.wait_texts(RATIO_VALUE, ["∞:1"]).await?;
    assert_plugin_bounds(driver).await?;
    Ok(())
}

async fn assert_plugin_bounds(driver: &TestDriver) -> Result<()> {
    let editor = driver.find_one_by("[data-test='plugin-editor']").await?;
    let editor_font = editor.css("font-size").await?;
    let form_font = driver
        .find_one_by("[data-test='plugin-editor'] .livemix-form")
        .await?
        .css("font-size")
        .await?;
    let editor_px = editor_font.trim_end_matches("px").parse::<f64>()?;
    ensure!(
        editor_font == form_font,
        "the editor reads at another size than the form it holds: {editor_font}, {form_font}"
    );
    // The editor's form reads at the form size every form does, and its
    // parameter names and presses read at one size between them.
    let gate = driver.find_one_by(GATE).await?;
    let name = driver.find_one_by(RATIO_NAME).await?;
    let gate_font = gate.css("font-size").await?;
    let name_font = name.css("font-size").await?;
    ensure!(
        gate_font == name_font,
        "a parameter press reads at {gate_font} beside a name at {name_font}"
    );
    let gate_box = gate.rect().await?;
    ensure!(
        gate_box.height >= editor_px
            && gate.prop("scrollWidth").await?.parse::<f64>()?
                <= gate.prop("clientWidth").await?.parse::<f64>()? + 1.0,
        "the editor-sized gate label is clipped: {gate_box:?}"
    );
    let rect = editor.rect().await?;
    let client = editor.prop("clientWidth").await?.parse::<f64>()?;
    let scroll = editor.prop("scrollWidth").await?.parse::<f64>()?;
    ensure!(
        scroll <= client + 1.0,
        "plugin content is {scroll}px in a {client}px panel"
    );
    let controls = driver.find_all(By::Css("[data-test='plugin-editor'] slider, [data-test='plugin-editor'] .livemix-plugin-param-value, [data-test='plugin-editor'] .livemix-value-field, [data-test='plugin-gate'], .livemix-transfer, .livemix-plugin-port-row, .livemix-plugin-chain-map")).await?;
    ensure!(
        controls.len() > 12,
        "parameters, plot and port controls must all be present"
    );
    for control in controls {
        let bounds = control.rect().await?;
        ensure!(
            bounds.width > 0.0
                && bounds.x >= rect.x - 1.0
                && bounds.x + bounds.width <= rect.x + client + 1.0,
            "a control escapes the plugin panel: {bounds:?}, panel {rect:?}"
        );
    }
    let slider = driver.find_one_by(RATIO_SLIDER).await?.rect().await?;
    ensure!(
        slider.width >= 112.0,
        "the slider must retain useful travel, got {}px",
        slider.width
    );
    let reading = driver
        .find_one_by(&format!("{RATIO_VALUE}, {RATIO_FIELD}"))
        .await?;
    let shown = reading.prop("clientWidth").await?.parse::<f64>()?;
    let whole = reading.prop("scrollWidth").await?.parse::<f64>()?;
    ensure!(whole <= shown + 1.0, "the ratio reading is clipped");
    Ok(())
}

/// **A reset parameter's slider lands where its reading says, not where the
/// slider's own blank reset would have put it.** A double-click on the row hits
/// the slider itself first, whose own built-in reset knows nothing about a
/// parameter's default and used to snap to zero -- so the number read the
/// default while the thumb stayed behind, stuck there for good because the
/// slider's optimistic position never agreed with what the server confirmed.
#[tracing::instrument(skip_all)]
pub async fn a_reset_parameter_lands_its_slider_back_where_it_started(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_compressor(driver).await?;

    driver.wait_texts(RATIO_VALUE, ["3.0:1"]).await?;

    let held = driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?;

    driver.find_one_by(RATIO_SLIDER).await?.click().await?;
    driver.press_key(Key::End).await?;
    driver.wait_texts(RATIO_VALUE, ["20.0:1"]).await?;

    let moved = driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?;

    ensure!(
        moved != held,
        "the slider did not actually move off its default"
    );

    driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .double_click()
        .await?;
    driver.wait_texts(RATIO_VALUE, ["3.0:1"]).await?;

    let after = driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?;

    ensure!(
        after == held,
        "the reading says 3.0:1 but the slider sits at {after}, not back at {held}"
    );

    Ok(())
}

/// **A plugin comes out of the chain only once a Confirm says so, however
/// removal was asked for.** The slot's own trash button and a right-click's
/// menu both arm the same Confirm rather than removing outright.
#[tracing::instrument(skip_all)]
pub async fn a_plugin_is_removed_from_the_strip_through_confirm(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_compressor(driver).await?;
    driver.wait_count(SLOT, 1).await?;

    driver.find_one_by(SLOT).await?.context_click().await?;
    driver.wait_count(MENU_REMOVE, 1).await?;
    driver.find_one_by(MENU_REMOVE).await?.click().await?;
    driver.wait_count(REMOVE_CONFIRM, 1).await?;

    driver.press_key(Key::Escape).await?;
    driver.wait_count(REMOVE_CONFIRM, 0).await?;
    driver.wait_count(SLOT, 1).await?;

    driver.find_one_by(REMOVE_BUTTON).await?.click().await?;
    driver.wait_count(REMOVE_CONFIRM, 1).await?;
    driver.find_one_by(REMOVE_CONFIRM).await?.click().await?;

    driver.wait_count(SLOT, 0).await?;

    Ok(())
}

/// The press in an effect's own window that opens Routing on it.
const RELATED_ROUTES: &str =
    "//*[@data-window][.//*[@data-test='plugin-editor']]//*[@data-test='plugin-related-routes']";

/// **An effect's own window and Routing narrowed to it are titled "Removed
/// effect" once it is taken off its strip**, rather than falling back to the
/// title of a window aimed at nothing.
#[tracing::instrument(skip_all)]
pub async fn a_removed_effects_windows_are_titled_so(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_compressor(driver).await?;

    driver
        .find_one_by(By::XPath(RELATED_ROUTES))
        .await?
        .click()
        .await?;
    driver.wait_count("[data-window^='routing:']", 1).await?;

    if driver.count(".livemix-window-tabs .livemix-tab").await? > 0 {
        let desk = driver.tab_key("mix:").await?;
        driver.raise_tab_key(&desk).await?;
    }

    driver.find_one_by(SLOT).await?.context_click().await?;
    driver.find_one_by(MENU_REMOVE).await?.click().await?;
    driver.find_one_by(REMOVE_CONFIRM).await?.click().await?;
    driver.wait_count(SLOT, 0).await?;

    crate::routing::wait_window_title(driver, "plugin:", "Removed effect").await?;
    crate::routing::wait_window_title(driver, "routing:", "Removed effect").await?;

    Ok(())
}

/// **A press on the track takes the knob to the pointer, in either direction.**
/// The parameter's control was the mixer's own fader for a while, which is
/// ridden by its cap: a press landing past the cap was no gesture at all, so a
/// slider standing at the top of its travel could not be brought down by
/// pointing at where it should stand. A slider is pointed at, and that is the
/// difference the dedicated widget exists for.
#[tracing::instrument(skip_all)]
pub async fn a_press_on_the_track_takes_the_knob_to_the_pointer(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_compressor(driver).await?;

    driver.wait_texts(RATIO_VALUE, ["3.0:1"]).await?;

    let slider = driver.find_one_by(RATIO_SLIDER).await?;

    let min: i64 = slider.attr("aria-valuemin").await?.parse()?;
    let max: i64 = slider.attr("aria-valuemax").await?.parse()?;

    // Three pixels in from an edge is past the end of the travel, which the
    // control clamps: the ends are the two positions a test can name without
    // knowing how wide the knob is drawn.
    let reach = slider.rect().await?.width as i64 / 2 - 3;

    slider.click_by(reach, 0).await?;

    driver
        .wait_until(
            "a press at the right hand end to take the top",
            async || {
                let at = driver
                    .find_one_by(RATIO_SLIDER)
                    .await?
                    .attr("aria-valuenow")
                    .await?;

                Ok(at.parse::<i64>()? == max)
            },
        )
        .await?;

    // Moved off its default, the slider marks where home was.
    driver
        .wait_count(&format!("{RATIO_SLIDER} slider-detent"), 1)
        .await?;

    driver.snapshot("plugin-slider").await?;

    // And back down, which is the press the fader answered with nothing.
    driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .click_by(-reach, 0)
        .await?;

    driver
        .wait_until(
            "a press at the left hand end to take the bottom",
            async || {
                let at = driver
                    .find_one_by(RATIO_SLIDER)
                    .await?
                    .attr("aria-valuenow")
                    .await?;

                Ok(at.parse::<i64>()? == min)
            },
        )
        .await?;

    // A press in the middle stands in the middle, rather than stepping one
    // notch towards it.
    driver.find_one_by(RATIO_SLIDER).await?.click().await?;

    let at: i64 = driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?
        .parse()?;

    let middle = (min + max) / 2;
    let slack = (max - min) / 10;

    ensure!(
        (at - middle).abs() <= slack,
        "a press on the middle of the travel left the slider at {at}, not near {middle}"
    );

    Ok(())
}

/// **A reading typed into is the value the parameter takes.** A slider is
/// pointed at and pointing is only ever as exact as a hand; the reading beside
/// it opens as a field so a number can be said outright, and what is typed is
/// read back through the same shape the row prints in — `8.0:1`, ratio and all.
#[tracing::instrument(skip_all)]
pub async fn a_typed_reading_is_the_value_the_slider_takes(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_compressor(driver).await?;

    driver.wait_texts(RATIO_VALUE, ["3.0:1"]).await?;

    let held = driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?;

    driver.find_one_by(RATIO_VALUE).await?.click().await?;
    driver.wait_count(RATIO_FIELD, 1).await?;

    let field = driver.find_one_by(RATIO_FIELD).await?;

    ensure!(
        field.value().await? == "3.0:1",
        "the field opened holding {:?} rather than what the row read",
        field.value().await?
    );

    driver.snapshot("plugin-value-field").await?;

    field.send_keys("8.0:1").await?;

    ensure!(
        field.value().await? == "8.0:1",
        "the field holds {:?}; opening it did not offer its reading to be typed over",
        field.value().await?
    );

    driver.press_key(Key::Enter).await?;

    driver.wait_texts(RATIO_VALUE, ["8.0:1"]).await?;
    driver.wait_count(RATIO_FIELD, 0).await?;

    let moved = driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?;

    ensure!(
        moved != held,
        "the row reads 8.0:1 but the slider never left {held}"
    );

    // Past the end is the end, exactly as a drag past the travel is: the number
    // asked for more than the parameter has, and the parameter goes as far as it
    // goes rather than refusing to move.
    driver.find_one_by(RATIO_VALUE).await?.click().await?;
    driver.wait_count(RATIO_FIELD, 1).await?;
    driver
        .find_one_by(RATIO_FIELD)
        .await?
        .send_keys("99")
        .await?;
    driver.press_key(Key::Enter).await?;

    driver.wait_texts(RATIO_VALUE, ["20.0:1"]).await?;

    let slider = driver.find_one_by(RATIO_SLIDER).await?;

    ensure!(
        slider.attr("aria-valuenow").await? == slider.attr("aria-valuemax").await?,
        "a ratio past every ratio there is left the slider short of its top"
    );

    Ok(())
}

/// **A reading the parameter cannot read at all is marked and not taken**, and
/// leaving it standing puts the old one back. A millisecond typed into a ratio
/// is a mistake to be shown rather than a number to take the digits out of.
#[tracing::instrument(skip_all)]
pub async fn a_reading_the_parameter_cannot_read_is_marked_and_refused(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_compressor(driver).await?;

    driver.wait_texts(RATIO_VALUE, ["3.0:1"]).await?;

    let held = driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?;

    driver.find_one_by(RATIO_VALUE).await?.click().await?;
    driver.wait_count(RATIO_FIELD, 1).await?;
    driver
        .find_one_by(RATIO_FIELD)
        .await?
        .send_keys("5 ms")
        .await?;

    // The space in the middle of that is the transport's play key, and the
    // transport's own listener takes the press away from the page when it
    // answers. An open field holds the keyboard, so the space is a character.
    ensure!(
        driver.find_one_by(RATIO_FIELD).await?.value().await? == "5 ms",
        "the field holds {:?}; the transport answered for a key typed into it",
        driver.find_one_by(RATIO_FIELD).await?.value().await?
    );

    driver
        .wait_until(
            "the field to say it cannot read what it holds",
            async || {
                Ok(driver
                    .find_one_by(RATIO_FIELD)
                    .await?
                    .attr("aria-invalid")
                    .await?
                    == "true")
            },
        )
        .await?;

    ensure!(
        driver
            .find_one_by(RATIO_FIELD)
            .await?
            .attr("class")
            .await?
            .contains("livemix-invalid"),
        "the field is not wearing the mark every other field in the desk wears"
    );

    driver.snapshot("plugin-value-field-invalid").await?;

    driver.press_key(Key::Enter).await?;
    driver.wait_count(RATIO_FIELD, 1).await?;

    driver.find_one_by(RATIO_NAME).await?.click().await?;

    driver.wait_count(RATIO_FIELD, 0).await?;
    driver.wait_texts(RATIO_VALUE, ["3.0:1"]).await?;

    ensure!(
        driver
            .find_one_by(RATIO_SLIDER)
            .await?
            .attr("aria-valuenow")
            .await?
            == held,
        "the slider moved for a reading nothing could read"
    );

    Ok(())
}

/// **An edit given up on puts the reading back.** Escape is the way out of a
/// number half typed, and the parameter is left exactly where the hand found it.
#[tracing::instrument(skip_all)]
pub async fn an_abandoned_edit_puts_the_reading_back(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_compressor(driver).await?;

    driver.wait_texts(RATIO_VALUE, ["3.0:1"]).await?;

    let held = driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?;

    driver.find_one_by(RATIO_VALUE).await?.click().await?;
    driver.wait_count(RATIO_FIELD, 1).await?;
    driver
        .find_one_by(RATIO_FIELD)
        .await?
        .send_keys("12.0:1")
        .await?;

    driver.press_key(Key::Escape).await?;

    driver.wait_count(RATIO_FIELD, 0).await?;
    driver.wait_texts(RATIO_VALUE, ["3.0:1"]).await?;

    ensure!(
        driver
            .find_one_by(RATIO_SLIDER)
            .await?
            .attr("aria-valuenow")
            .await?
            == held,
        "a reading typed and given up on moved the slider anyway"
    );

    driver.wait_count(PLOT, 1).await?;

    Ok(())
}

/// **The two double-clicks that still reset a parameter.** The reading owns its
/// presses now — the first opens it as a field and the field swallows the second
/// — so a double-click on the number no longer puts the default back. The slider
/// itself and the row's name do, and they are the whole of what is left: nothing
/// else on the row carries the gesture, so a change that takes one of them away
/// takes reset off the row altogether.
#[tracing::instrument(skip_all)]
pub async fn the_row_resets_from_its_slider_and_from_its_name(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_compressor(driver).await?;

    driver.wait_texts(RATIO_VALUE, ["3.0:1"]).await?;

    let default = driver
        .find_one_by(RATIO_SLIDER)
        .await?
        .attr("aria-valuenow")
        .await?;

    for away in [RATIO_SLIDER, RATIO_NAME] {
        driver.find_one_by(RATIO_SLIDER).await?.click().await?;
        driver.press_key(Key::End).await?;
        driver.wait_texts(RATIO_VALUE, ["20.0:1"]).await?;

        driver.find_one_by(away).await?.double_click().await?;

        driver.wait_texts(RATIO_VALUE, ["3.0:1"]).await?;

        let back = driver
            .find_one_by(RATIO_SLIDER)
            .await?
            .attr("aria-valuenow")
            .await?;

        ensure!(
            back == default,
            "a double-click on {away} read the default back but left the slider at {back}, \
             not at {default}"
        );

        driver.wait_count(RATIO_FIELD, 0).await?;
    }

    // And the gesture the reading took for itself, which is the reason the two
    // above are worth pinning: a double-click there opens the field instead.
    driver.find_one_by(RATIO_SLIDER).await?.click().await?;
    driver.press_key(Key::End).await?;
    driver.wait_texts(RATIO_VALUE, ["20.0:1"]).await?;

    driver
        .find_one_by(RATIO_VALUE)
        .await?
        .double_click()
        .await?;

    driver.wait_count(RATIO_FIELD, 1).await?;

    ensure!(
        driver.find_one_by(RATIO_FIELD).await?.value().await? == "20.0:1",
        "the reading reset on a double-click rather than opening on what it read"
    );

    Ok(())
}

/// The plugin's own window, found by the key every plugin panel carries, and
/// the one-line row its title stands in.
const PLUGIN_TITLE_ROW: &str = "[data-window^='plugin:'] .livemix-window-title-lone";
const PLUGIN_TITLE_TEXT: &str = "[data-window^='plugin:'] .livemix-window-title-text";
const PLUGIN_WINDOW: &str = "[data-window^='plugin:']";

/// The strip's own menu, and the field a rename off it is read back off.
const PORT_MENU: &str = "strip[data-target-type='port'] [data-test='strip-menu']";
const CONFIG_NAME: &str = "[data-test='config-name']";
const STRIP_NAME: &str = "strip[data-target-type='port'] channel > span";
const CONFIG_WINDOW: &str = "[data-window='config']";

/// **A title with more writing than its bar has room for is cut to fit rather
/// than wrapped past it.** Docked, a panel is a fifth of the screen, and
/// "Compressor: drum kit overhead left" is wider than the room that leaves; the
/// row it stands in is a fixed `$bar-control`, so a second line had nothing
/// holding it and spilled over the panel underneath. "input1", the strip's
/// default name, was once long enough to make that point on its own, and so was
/// "overhead left" until the title bar moved onto the tighter `$bar-*` scale;
/// so the strip is renamed, before its plugin panel is opened, to something a
/// person parking a long name on a channel would actually type. The rename's
/// own config window is closed again before that: left standing, it would
/// join the plugin's window into one tabbed panel, and a tabbed window never
/// draws the single-line title this test is about.
#[tracing::instrument(skip_all)]
pub async fn a_title_too_long_for_its_bar_is_cut_rather_than_wrapped(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.press_nth(ADD_INPUT, 0).await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.wait_texts(STRIP_NAME, ["input1"]).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.strip_menu(PORT_MENU, 0, "config").await?;
    let field = driver.find_one_by(CONFIG_NAME).await?;
    field.clear().await?;
    field.send_keys("drum kit overhead left\u{e007}").await?;
    driver
        .wait_texts(STRIP_NAME, ["drum kit overhead left"])
        .await?;

    driver.close_window(CONFIG_WINDOW).await?;

    driver.press_nth(PLUGINS, 0).await?;
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(PICK, 1).await?;
    driver.find_one_by(PICK).await?.click().await?;

    driver.wait_count(SLOT, 1).await?;
    driver.find_one_by(SLOT).await?.click().await?;
    driver.wait_count(PLOT, 1).await?;

    driver
        .wait_texts(PLUGIN_TITLE_TEXT, ["Compressor: drum kit overhead left"])
        .await?;
    driver.snapshot("dynamics-title-too-long").await?;

    let text = driver.find_one_by(PLUGIN_TITLE_TEXT).await?;
    let row = driver.find_one_by(PLUGIN_TITLE_ROW).await?;

    // The premise, in terms that hold whichever way the title is being drawn:
    // the long name is the one on the bar, and the bar is the narrow one the
    // dock gives it. Measuring the writing instead would read the same as a
    // title that fits once it has wrapped onto a second line.
    let drawn = text.prop("clientWidth").await?.parse::<f64>()?;

    ensure!(
        text.prop("textContent").await? == "Compressor: drum kit overhead left",
        "the panel is not the one named after the plugin and its strip"
    );

    let window = driver.find_one_by(PLUGIN_WINDOW).await?;
    let class = window.attr("class").await?;

    ensure!(
        !class
            .split_whitespace()
            .any(|c| c == "livemix-window-floating" || c == "livemix-window-maximized"),
        "the plugin's window is drawn as {class:?}, which is not the docked panel \
         this is about"
    );

    let panel = window.rect().await?.width;
    let page = driver.find_one_by("body").await?.rect().await?.width;

    ensure!(
        panel <= page / 4.0,
        "the plugin's window is {panel}px of a {page}px page, which is not the \
         docked panel this is about"
    );

    let room = row.prop("clientHeight").await?.parse::<f64>()?;
    let stack = row.prop("scrollHeight").await?.parse::<f64>()?;

    ensure!(
        stack <= room,
        "the title row holds {stack}px of writing in {room}px of bar, so the \
         title is wrapping past the bar instead of being cut to it"
    );

    ensure!(
        text.rect().await?.height <= room,
        "the title is taller than the {room}px row it stands in"
    );

    // And it is cut rather than merely fitting: the writing is wider than the
    // box drawing it, which is what leaves the ellipsis standing.
    ensure!(
        text.prop("scrollWidth").await?.parse::<f64>()? > drawn,
        "the title fits its {drawn}px after all, so nothing here was cut"
    );

    Ok(())
}
