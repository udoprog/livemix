//! The picture each effect draws beside its controls.

use e2e::prelude::*;

const EDIT: &str = "[data-test='mix-edit']";
const ADD_INPUT: &str = "[data-test='add-input']";
const PORT_STRIP: &str = "strip[data-target-type='port']";

const PLUGINS: &str = "strip[data-target-type='port'] [data-test='plugins']";
const GAP: &str = ".livemix-chain.livemix-adding [data-test='plugin-drop-zone']";

const EDITOR: &str = "[data-test='plugin-editor']";
const TRANSFER: &str = "[data-test='plugin-editor'] .livemix-transfer-plot";
const TRANSFER_CURVE: &str = "[data-test='plugin-editor'] .livemix-transfer-curve";
const READOUT: &str = "[data-test='plugin-editor'] .livemix-transfer-readout";

const DELAY_STEMS: &str = "[data-test='plugin-plot'][data-kind='builtin:delay'] .livemix-plot-stem";

/// The side of the transfer square, and the levels its edges stand for, as
/// `plugin_curve` draws it.
const SQ: f64 = 260.0;
const SQ_MIN_DB: f64 = -72.0;

/// The ceiling a new limiter holds, which is its descriptor default.
const CEILING_DB: f64 = -1.0;

/// Put one effect of `kind` on a fresh input and open its editor.
async fn open_effect(driver: &TestDriver, kind: &str) -> Result<()> {
    let pick = format!("[data-test='plugin-pick'][data-kind='builtin:{kind}']");
    let slot = format!("[data-test='plugin-slot'][data-kind='builtin:{kind}']");

    driver.wait_page("page-mix").await?;

    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_INPUT).await?.click().await?;
    driver.wait_count(PORT_STRIP, 1).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.press_nth(PLUGINS, 0).await?;
    driver.press_nth(GAP, 0).await?;
    driver.wait_count(&pick, 1).await?;
    driver.find_one_by(&pick).await?.click().await?;

    driver.wait_count(&slot, 1).await?;
    driver.find_one_by(&slot).await?.click().await?;
    driver.wait_count(EDITOR, 1).await?;

    Ok(())
}

/// The points of a polyline, as numbers.
fn points_of(points: &str) -> Result<Vec<(f64, f64)>> {
    points
        .split_whitespace()
        .map(|pair| {
            let (x, y) = pair
                .split_once(',')
                .with_context(|| format!("a point without a comma: {pair:?}"))?;
            Ok((x.parse()?, y.parse()?))
        })
        .collect()
}

/// **A limiter draws its transfer curve, and the curve holds at its
/// ceiling**: unity up to it, flat across the top from there, with its readout
/// beside it as the other dynamics plugins have.
#[tracing::instrument(skip_all)]
pub async fn a_limiter_draws_a_curve_flat_at_its_ceiling(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    open_effect(driver, "limiter").await?;

    driver.wait_count(TRANSFER, 1).await?;
    driver.wait_count(READOUT, 1).await?;

    let curve = driver.find_one_by(TRANSFER_CURVE).await?;
    let points = points_of(&curve.attr("points").await?)?;

    let x_of = |db: f64| (db - SQ_MIN_DB) / -SQ_MIN_DB * SQ;
    let y_of = |db: f64| SQ - x_of(db);

    let (first, last) = (
        *points.first().context("an empty curve")?,
        *points.last().context("an empty curve")?,
    );

    ensure!(
        (first.0 - 0.0).abs() < 0.2 && (first.1 - SQ).abs() < 0.2,
        "the curve starts at {first:?}, not on unity at the bottom corner"
    );

    ensure!(
        (last.1 - y_of(CEILING_DB)).abs() < 0.2,
        "the curve ends at {last:?}, not at the ceiling's {}",
        y_of(CEILING_DB)
    );

    let ceiling_x = x_of(CEILING_DB);

    for &(x, y) in &points {
        let expected = if x <= ceiling_x {
            SQ - x
        } else {
            y_of(CEILING_DB)
        };

        ensure!(
            (y - expected).abs() < 0.3,
            "the curve stands at {y} over {x}, where {expected} was the limiter's own"
        );
    }

    Ok(())
}

/// **A delay draws its repeats**, one for each the feedback leaves audible.
#[tracing::instrument(skip_all)]
pub async fn a_delay_draws_its_repeats(driver: &mut TestDriver, _: &mut Session) -> Result<()> {
    open_effect(driver, "delay").await?;

    driver.wait_count(TRANSFER, 0).await?;

    let stems = driver.find_all(By::Css(DELAY_STEMS)).await?;

    ensure!(
        stems.len() > 1,
        "a delay with feedback drew {} repeats",
        stems.len()
    );

    Ok(())
}
