//! Real-browser visual regressions for the Canvas waveform renderer.
//!
//! Card 690e53b8 replaced the shared `Waveform` component's SVG renderer with
//! Canvas after the user confirmed Firefox drew only an initial prefix of a
//! long recording -- and kept drawing an incomplete prefix after reload --
//! while the same recording rendered correctly in the in-app browser. Large
//! SVG viewBox/points coordinates are the leading mechanism (Mozilla bug
//! 1544413). Every check here reads the canvas's own drawn pixels through
//! `TestDriver::canvas_columns`/`canvas_size`, never SVG DOM or pure
//! geometry, because that is exactly what the original incident was invisible
//! to.

use super::*;
use musli_web::api::Format;
use musli_web::tungstenite029::prelude::*;

/// Resize through the public API so growth is exact and immediate rather than
/// depending on real-time recording -- the same approach `peaks_verification`
/// uses for its own fixture.
async fn resize(session: &Session, snippet_id: api::SnippetId, len: u64) -> Result<()> {
    let mut service = ws::connect(format!("ws://127.0.0.1:{}/ws", session.port()))
        .format(Format::Descriptive)
        .reconnect(false)
        .build();
    let handle = service.handle().clone();
    let running = tokio::spawn(async move {
        let _ = service.run().await;
    });
    let result = async {
        handle
            .wait_until_open()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        handle
            .request()
            .body(api::ResizeSnippetRequest {
                snippet_id,
                at: 0,
                lead: 0,
                offset: 0,
                len,
            })
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(())
    }
    .await;
    handle.close();
    let _ = running.await;
    result
}

/// **Close the config window `import_take_of` leaves open.** A docked lane is
/// only ~320px wide in this suite, and at that width the open config window
/// -- not the tracks pane -- is what gets the space (see
/// `a_take_covered_by_the_one_in_front_is_shadowed`'s own note on this).
async fn close_import_config(driver: &TestDriver) -> Result<()> {
    driver
        .find_one_by("[data-window='config'] [data-test='window-close']")
        .await?
        .click()
        .await?;
    driver.wait_count("[data-window='config']", 0).await?;
    Ok(())
}

/// **Whether a take's waveform canvas is drawing real peaks without a gap.**
/// `data-peak-count` is only present once real peaks have arrived (see
/// `components::waveform::Waveform::view`); without it, the canvas is still
/// painting its no-data placeholder bar, which -- being a plain filled
/// rectangle -- would otherwise satisfy a check that only looked for
/// non-negative drawn pixels in every sampled column.
async fn waveform_drawn_without_a_gap(driver: &TestDriver, columns: usize) -> Result<bool> {
    let Ok(canvas) = driver.find_one_by(".tracks-wave").await else {
        return Ok(false);
    };

    if canvas
        .attr("data-peak-count")
        .await
        .unwrap_or_default()
        .is_empty()
    {
        return Ok(false);
    }

    let Ok(read) = driver.canvas_columns(&canvas, columns).await else {
        return Ok(false);
    };

    Ok(!read.is_empty() && read.iter().all(|&(_, top, _)| top >= 0.0))
}

/// Long enough to be well past the roughly six-minute prefix the reported
/// incident showed (a rough estimate, not a measured boundary -- see card
/// d996e53e), without making the fixture or its peak build slow.
const LONG_RECORDING_SECONDS: u32 = 8 * 60;
// `Tracks::rate()`'s own fallback when no audio backend has ever reported
// the graph's real sample rate -- which this test, using no backend, never
// will. Every frame<->second conversion the lane does when positioning a
// take and panning to it (`Tracks::percent_of`, `set_local_storage`'s own
// "seconds" here) goes through that same fallback, so a fixture recorded at
// any other rate would be positioned as though it played faster or slower
// than it actually does, landing the panned-to window outside the take's
// own (wrongly computed) box entirely.
const LONG_RECORDING_RATE: u32 = 48_000;
const LONG_RECORDING_FRAMES: u32 = LONG_RECORDING_RATE * LONG_RECORDING_SECONDS;

/// **A long recording draws healthy peaks at its far end, not just an initial
/// prefix.** Panned to the last 20 seconds of an eight-minute take -- zoomed
/// in far enough that the take's own DOM box is many times the viewport's
/// width -- the waveform canvas must still be painting real pixels there, and
/// its own backing buffer must stay bounded by the viewport rather than
/// growing with the recording's length (see `components::waveform::clip_range`).
#[tracing::instrument(skip_all)]
pub async fn a_long_recordings_waveform_draws_past_its_former_incomplete_prefix(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;

    // 20 seconds wide, ending five seconds before the take's own end -- the
    // stretch a bounded-prefix bug would have left blank.
    let start = LONG_RECORDING_SECONDS.saturating_sub(20 + 5);
    driver
        .set_local_storage("tracks-view", &format!("20 {start}"))
        .await?;

    import_take_at(driver, session, LONG_RECORDING_RATE, LONG_RECORDING_FRAMES).await?;

    driver
        .wait_until(
            "the waveform canvas to draw real peaks across the far end of a long recording",
            async || waveform_drawn_without_a_gap(driver, 64).await,
        )
        .await?;

    driver
        .snapshot("waveform-canvas-long-recording-far-end")
        .await?;

    let canvas = driver.find_one_by(".tracks-wave").await?;
    let columns = driver.canvas_columns(&canvas, 128).await?;
    ensure!(
        columns.iter().all(|&(_, top, _)| top >= 0.0),
        "a gap remains near the far end of an eight-minute recording: {columns:?}"
    );

    let start_frame: u64 = canvas.attr("data-visible-start").await?.parse()?;
    let end_frame: u64 = canvas.attr("data-visible-end").await?.parse()?;
    ensure!(
        start_frame >= u64::from(LONG_RECORDING_RATE) * u64::from(start),
        "the drawn window ({start_frame}..{end_frame}) is not anchored near the take's \
         own end, so this did not actually exercise its far side"
    );

    // The take's own DOM box, at a 20-second zoom on an eight-minute
    // recording, is roughly (480/20) = 24x the viewport's own width -- if the
    // canvas filled that box directly rather than being clipped to what is
    // visible, its backing buffer would be tens of thousands of pixels wide.
    let size = driver.canvas_size(&canvas).await?;
    ensure!(
        size.device_width < 8_192.0,
        "the canvas backing buffer is {}px wide against an 8-minute recording \
         zoomed to 20 seconds -- it looks sized to the take's own length rather \
         than to the visible viewport",
        size.device_width
    );

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A growing recording keeps drawing all the way to its current length**,
/// with no stale gap left behind as it grows -- the file-import equivalent of
/// a live take, exercised through the same public resize API
/// `peaks_verification`'s own fixture uses, so this does not need real-time
/// recording to prove a canvas kept up.
#[tracing::instrument(skip_all)]
pub async fn a_growing_recordings_waveform_keeps_drawing_to_its_current_length(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.set_local_storage("tracks-view", "75 0").await?;
    one_lane(driver).await?;

    let file = session.write_wav("growing.wav", 48_000, 1024)?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver
        .find_one_by(CONFIG_TRACK_IMPORT)
        .await?
        .click()
        .await?;
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&file.display().to_string())
        .await?;
    driver.wait_count(TAKE, 1).await?;
    let snippet_id: api::SnippetId = driver
        .find_one_by(TAKE)
        .await?
        .attr("data-snippet")
        .await?
        .parse()?;

    for buckets in [512u64, 1024, 1536, 2048] {
        resize(session, snippet_id, buckets * 1024).await?;

        driver
            .wait_until(
                &format!("the waveform to keep up with a take grown to {buckets} buckets"),
                async || waveform_drawn_without_a_gap(driver, 64).await,
            )
            .await?;
    }

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A docked lane and a wide one fetch and draw at different resolutions,
/// and neither leaves a gap.** A docked tracks window is only about 320px
/// wide in this suite (see the project's own e2e convention); zoom-aware peak
/// resolution (`Tracks::want_bucket`) means a narrow lane is expected to ask
/// for a coarser bucket than a wide one, not the same fixed column budget
/// either width used to get.
#[tracing::instrument(skip_all)]
pub async fn a_narrow_and_a_wide_waveform_both_draw_without_gaps(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 4096 * 1024).await?;
    fit(driver).await?;
    close_import_config(driver).await?;

    driver.set_window_size(320, 700).await?;

    driver
        .wait_until("the narrow layout to draw its waveform", async || {
            waveform_drawn_without_a_gap(driver, 32).await
        })
        .await?;

    driver.snapshot("waveform-canvas-docked-narrow").await?;

    let narrow_bucket: u32 = driver
        .find_one_by(".tracks-wave")
        .await?
        .attr("data-peak-bucket")
        .await?
        .parse()?;

    driver.set_window_size(1600, 1000).await?;

    driver
        .wait_until("the wide layout to draw its waveform", async || {
            waveform_drawn_without_a_gap(driver, 32).await
        })
        .await?;

    driver.snapshot("waveform-canvas-wide").await?;

    let wide_bucket: u32 = driver
        .find_one_by(".tracks-wave")
        .await?
        .attr("data-peak-bucket")
        .await?
        .parse()?;

    ensure!(
        wide_bucket <= narrow_bucket,
        "a wider lane asked for a coarser bucket ({wide_bucket}) than the narrow \
         one ({narrow_bucket}) -- resolution should track the measured width, \
         never move backwards for more screen space"
    );

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A waveform canvas's backing buffer matches its own measured box and the
/// browser's device pixel ratio**, at both a narrow and a wide layout --
/// this is `Tracks::want_bucket`'s "device pixel ratio" half, checked
/// directly rather than only through resolution effects on what is drawn.
#[tracing::instrument(skip_all)]
pub async fn a_waveform_canvas_matches_its_box_and_device_pixel_ratio(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 4096 * 1024).await?;
    fit(driver).await?;
    close_import_config(driver).await?;

    for (width, height) in [(320, 700), (1600, 1000)] {
        driver.set_window_size(width, height).await?;

        // Wait for the backing buffer to actually catch up with the canvas's
        // own CSS box -- a `ResizeObserver` reports asynchronously, so right
        // after `set_window_size` the canvas can still be its old committed
        // buffer size for a moment, with old (but gap-free) pixels still
        // drawn in it and a CSS box already mid-transition. Checking pixel
        // content alone, or either size alone, would pass on that stale mix.
        driver
            .wait_until(
                "the waveform canvas's backing buffer to catch up with its box",
                async || {
                    let Ok(canvas) = driver.find_one_by(".tracks-wave").await else {
                        return Ok(false);
                    };
                    let Ok(size) = driver.canvas_size(&canvas).await else {
                        return Ok(false);
                    };
                    if size.css_width <= 0.0 || size.css_height <= 0.0 {
                        return Ok(false);
                    }
                    let expected = (size.css_width * size.device_pixel_ratio).round();
                    Ok((size.device_width - expected).abs() <= 2.0)
                },
            )
            .await?;

        driver
            .wait_until("the waveform canvas to draw without gaps", async || {
                waveform_drawn_without_a_gap(driver, 16).await
            })
            .await?;

        let canvas = driver.find_one_by(".tracks-wave").await?;
        let size = driver.canvas_size(&canvas).await?;

        // Run with E2E_SCALE=2 (or any other ratio) to exercise this on an
        // actually non-1 device pixel ratio, the same way `TestDriver::
        // reduced_motion` reads back E2E_MOTION -- a headless run otherwise
        // only ever proves the formula at the platform's own default of 1.
        if let Ok(requested) = std::env::var("E2E_SCALE") {
            let requested: f64 = requested.parse().context("E2E_SCALE")?;
            ensure!(
                (size.device_pixel_ratio - requested).abs() < 0.01,
                "browser reported devicePixelRatio {}, not the requested E2E_SCALE={requested}",
                size.device_pixel_ratio
            );
        }

        let expected_width = (size.css_width * size.device_pixel_ratio).round();
        let expected_height = (size.css_height * size.device_pixel_ratio).round();

        // Within a couple of device pixels: the backing buffer is set once
        // per resize notification and a fractional CSS box can round either
        // way, not exactly the float product.
        ensure!(
            (size.device_width - expected_width).abs() <= 2.0,
            "at {width}x{height}, canvas backing width {} does not match its own \
             {}x{} CSS box at devicePixelRatio {} (expected ~{expected_width})",
            size.device_width,
            size.css_width,
            size.css_height,
            size.device_pixel_ratio
        );
        ensure!(
            (size.device_height - expected_height).abs() <= 2.0,
            "at {width}x{height}, canvas backing height {} does not match its own \
             {}x{} CSS box at devicePixelRatio {} (expected ~{expected_height})",
            size.device_height,
            size.css_width,
            size.css_height,
            size.device_pixel_ratio
        );
    }

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}
