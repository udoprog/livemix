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
            .call(api::ResizeSnippetRequest {
                snippet_id,
                at: 0,
                lead: 0,
                offset: 0,
                len,
            })
            .await?;
        Ok(())
    }
    .await;
    handle.close();
    let _ = running.await;
    result
}

/// **Close the config window `import_take_of` leaves open.** It takes width
/// from the tracks pane beside it, and at a phone-narrow page is drawn
/// maximized over it.
async fn close_import_config(driver: &TestDriver) -> Result<()> {
    driver.close_window("[data-window='config']").await?;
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
    let Ok(canvas) = driver.find_one_by(".livemix-tracks-wave").await else {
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

/// The menu item for one of `ZOOM_STOPS`, by its place in that list --
/// 5s, 15s, 60s, 5m, 15m, 1h, 4h, 12h, 24h.
const ZOOM_STOP: &str = "[data-test='zoom-stop']";

/// **Change the zoom the way somebody using the desk does**, through the
/// span control's own menu, so this drives `Msg::SetSpan` on a lane that is
/// already mounted and already drawing. Seeding `tracks-view` before load,
/// which every other test here does, would instead mount the lane at the
/// span under test and never exercise a change at all -- and a change is the
/// whole of what card 3ce9f723 is about.
async fn zoom_to_stop(driver: &TestDriver, stop: usize) -> Result<()> {
    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.wait_count(ZOOM_FIT, 1).await?;

    let stops = driver.find_all(By::Css(ZOOM_STOP)).await?;

    ensure!(
        stops.len() == 9,
        "the zoom menu offered {} spans, not the 9 of ZOOM_STOPS -- this \
         helper picks one by its place in that list",
        stops.len()
    );

    stops
        .get(stop)
        .with_context(|| format!("the zoom menu's stop {stop}"))?
        .click()
        .await?;

    driver.wait_count(ZOOM_FIT, 0).await?;
    Ok(())
}

/// What the waveform canvas says about the drawing it has just made: the
/// bucket its peaks came back at, how many recording frames one drawn column
/// covers, the stretch it is drawn over, and how wide its own backing buffer
/// is in device pixels.
struct Drawn {
    bucket: u32,
    column_frames: u64,
    start: u64,
    clip: u64,
    device_width: f64,
}

impl Drawn {
    /// **How many device pixels one drawn column is worth.** One is the
    /// whole aim: a column finer than a pixel is wasted work, and a column
    /// coarser than a pixel is detail thrown away after it was already
    /// fetched.
    fn pixels_per_column(&self) -> f64 {
        self.column_frames as f64 * self.device_width / self.clip.max(1) as f64
    }
}

async fn drawn(driver: &TestDriver) -> Result<Drawn> {
    let canvas = driver.find_one_by(".livemix-tracks-wave").await?;
    let size = driver.canvas_size(&canvas).await?;
    let start: u64 = canvas.attr("data-visible-start").await?.parse()?;
    let end: u64 = canvas.attr("data-visible-end").await?.parse()?;

    Ok(Drawn {
        bucket: canvas.attr("data-peak-bucket").await?.parse()?,
        column_frames: canvas.attr("data-column-frames").await?.parse()?,
        start,
        clip: end.saturating_sub(start),
        device_width: size.device_width,
    })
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

    let canvas = driver.find_one_by(".livemix-tracks-wave").await?;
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
    press_track_import(driver).await?;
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

/// A mono, 16-bit WAV whose loudness steps between eleven levels in blocks
/// of 7,919 frames -- no multiple of a bucket or a pixel -- so a column drawn
/// one device pixel off reads differently from the one that belongs there.
fn uneven_loudness(rate: u32, frames: u32) -> Vec<u8> {
    let bytes = 2 * frames;

    let mut wav = Vec::with_capacity(44 + bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes.to_le_bytes());

    for frame in 0..frames {
        let level = ((frame / 7_919 * 37) % 11 + 1) as i16 * 2_500;
        let sample = if frame % 2 == 0 { level } else { -level };
        wav.extend_from_slice(&sample.to_le_bytes());
    }

    wav
}

/// Every device column of the take's canvas, once it is drawn to `len` and
/// two reads in a row agree.
async fn settled_columns(driver: &TestDriver, len: u64) -> Result<Vec<(f64, f64)>> {
    let mut last = None::<Vec<(f64, f64)>>;

    driver
        .wait_until(
            format!("the waveform to settle at {len} frames"),
            async || {
                let canvas = driver.find_one_by(".livemix-tracks-wave").await?;

                if canvas.attr("data-visible-end").await? != len.to_string()
                    || canvas
                        .attr("data-peak-count")
                        .await
                        .unwrap_or_default()
                        .is_empty()
                {
                    return Ok(false);
                }

                let read = driver
                    .canvas_columns(&canvas, 1 << 20)
                    .await?
                    .into_iter()
                    .map(|(_, top, bottom)| (top, bottom))
                    .collect::<Vec<_>>();

                let settled = last.as_ref() == Some(&read);
                last = Some(read);
                Ok(settled)
            },
        )
        .await?;

    last.context("no columns read")
}

/// **A take growing inside a zoomed-out view leaves what it already drew
/// where it was.** A take still recording ends inside a zoomed-out view, so
/// each update widens its canvas by a fraction of a pixel. The canvas used to
/// learn its new width a frame late and only past half a pixel, and drew in
/// between through the stale one, squeezing the waveform and moving its steps
/// on every update: card 46b4c956's flicker. Grown here through the resize
/// API a third of a pixel at a time, every device column already drawn must
/// read the same after each growth.
#[tracing::instrument(skip_all)]
pub async fn a_growing_take_redraws_nothing_it_already_drew(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const RATE: u32 = 48_000;

    driver.wait_page("page-mix").await?;
    driver.set_local_storage("tracks-view", "60 0").await?;
    one_lane(driver).await?;

    let file = session.write_wav("uneven.wav", RATE, 0)?;
    std::fs::write(&file, uneven_loudness(RATE, RATE * 30))?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    press_track_import(driver).await?;
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&file.display().to_string())
        .await?;
    driver.wait_count(TAKE, 1).await?;
    close_import_config(driver).await?;

    let snippet_id: api::SnippetId = driver
        .find_one_by(TAKE)
        .await?
        .attr("data-snippet")
        .await?
        .parse()?;

    let mut len = u64::from(RATE) * 20;
    resize(session, snippet_id, len).await?;
    let mut before = settled_columns(driver, len).await?;

    let canvas = driver.find_one_by(".livemix-tracks-wave").await?;
    let size = driver.canvas_size(&canvas).await?;
    let step = (len as f64 / size.css_width * 0.3) as u64;
    ensure!(step > 0, "a third of a pixel is no frames at {size:?}");

    for _ in 0..6 {
        len += step;
        resize(session, snippet_id, len).await?;
        let now = settled_columns(driver, len).await?;

        let shared = before.len().min(now.len()).saturating_sub(4);
        ensure!(shared > 100, "too few columns drawn to compare: {shared}");

        let moved = (0..shared).filter(|&x| before[x] != now[x]).count();
        ensure!(
            moved == 0,
            "growing the take to {len} frames redrew {moved} of the {shared} \
             device columns it had already drawn"
        );

        before = now;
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
        .find_one_by(".livemix-tracks-wave")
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
        .find_one_by(".livemix-tracks-wave")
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
                    let Ok(canvas) = driver.find_one_by(".livemix-tracks-wave").await else {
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

        let canvas = driver.find_one_by(".livemix-tracks-wave").await?;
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

/// A take long enough that a fifteen-second window is a small part of it, so
/// zooming out has somewhere to go, without making the fixture or its peak
/// build slow. `LONG_RECORDING_RATE`'s note on why the rate has to be
/// `Tracks::rate()`'s own fallback applies here too.
const ZOOM_RECORDING_SECONDS: u32 = 4 * 60;
const ZOOM_RECORDING_FRAMES: u32 = LONG_RECORDING_RATE * ZOOM_RECORDING_SECONDS;

/// **Zooming and panning redraw the waveform for the view they moved to, at
/// that view's own resolution.** Card 3ce9f723: zoomed out the waveform
/// carried no information and a zoom or a pan left the previous drawing
/// standing, while playing appeared to put it right.
///
/// Both halves were in `crates/web`. `Tracks::want_peaks` is the only thing
/// that asks the desk for peaks and every field of its `Ask` comes from the
/// viewport, but it was called from `Msg::Changed` and the rebuild paths
/// only -- so `Msg::Zoom`, `Msg::SetSpan`, `Msg::ZoomToFit`, `Msg::PanBy`,
/// `Msg::PanAcross`, `Msg::Moved`'s pan gesture and `Msg::RulerWidth` all
/// moved the view without asking for what the new view needed, and each take
/// was left holding peaks fetched for the old window at the old zoom. Only
/// the previously visible stretch had anything to draw. It looked like it
/// righted itself on play because a transport update *is* a `Msg::Changed`.
/// Separately, the drawn column stride was measured against the take's own
/// canvas while the frames handed to it were the whole lane's, which made a
/// take covering a fraction of the lane draw that fraction coarser than the
/// peaks already fetched for it -- worst zoomed out, where every take is a
/// small share of the view.
///
/// So this drives the reporter's own sequence through the span menu on a
/// mounted, already-drawing lane -- in at 15s, out to the whole take, out
/// again past it, then a pan -- and at every stop asks the canvas both
/// questions: is there anything drawn right across it, and is one drawn
/// column about one device pixel. Nothing here plays the transport, on
/// purpose: a play is what used to hide the fault.
#[tracing::instrument(skip_all)]
pub async fn zooming_and_panning_redraw_the_waveform_for_the_view_they_moved_to(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.set_window_size(1600, 1000).await?;

    import_take_at(driver, session, LONG_RECORDING_RATE, ZOOM_RECORDING_FRAMES).await?;
    close_import_config(driver).await?;

    // Zoomed right in, over the take's own beginning.
    zoom_to_stop(driver, 1).await?;

    driver
        .wait_until(
            "the waveform to draw at a fifteen-second zoom",
            async || waveform_drawn_without_a_gap(driver, 64).await,
        )
        .await?;

    driver.snapshot("waveform-canvas-zoom-in-15s").await?;

    let near = drawn(driver).await?;

    ensure!(
        near.pixels_per_column() <= 2.0,
        "zoomed in to 15s, one drawn column covers {} frames, which is {:.1} \
         device pixels of the canvas's own {}px width -- the drawing is \
         coarser than the screen it is on",
        near.column_frames,
        near.pixels_per_column(),
        near.device_width
    );

    // Out to the whole take. Pre-fix this drew nothing outside the fifteen
    // seconds that had been on screen a moment ago, and never asked for the
    // rest, so the coarser bucket below is what says a fresh ask went out.
    zoom_to_stop(driver, 3).await?;

    driver
        .wait_until(
            "the waveform to be fetched again for a five-minute zoom",
            async || {
                Ok(drawn(driver)
                    .await
                    .is_ok_and(|now| now.bucket > near.bucket))
            },
        )
        .await?;

    driver
        .wait_until(
            "the waveform to draw across a five-minute zoom",
            async || waveform_drawn_without_a_gap(driver, 64).await,
        )
        .await?;

    driver.snapshot("waveform-canvas-zoom-out-5m").await?;

    let far = drawn(driver).await?;

    ensure!(
        far.clip > near.clip * 4,
        "zooming out from 15s to 5m only widened the drawn stretch from {} to \
         {} frames, so this did not actually exercise a zoom out",
        near.clip,
        far.clip
    );

    let columns = driver
        .canvas_columns(&driver.find_one_by(".livemix-tracks-wave").await?, 128)
        .await?;

    ensure!(
        columns.iter().all(|&(_, top, _)| top >= 0.0),
        "zoomed out to five minutes, the waveform has undrawn columns left \
         over from the view it was zoomed in on: {columns:?}"
    );

    ensure!(
        far.pixels_per_column() <= 2.0,
        "zoomed out to 5m, one drawn column covers {} frames, {:.1} device \
         pixels of the canvas's own {}px width -- the detail fetched for it \
         was folded away before it was drawn",
        far.column_frames,
        far.pixels_per_column(),
        far.device_width
    );

    // Out past the take, so its canvas is a small share of the lane -- which
    // is where measuring the stride against that canvas instead of the lane
    // cost the most.
    zoom_to_stop(driver, 5).await?;

    driver
        .wait_until("the waveform to draw at an hour's zoom", async || {
            waveform_drawn_without_a_gap(driver, 16).await
        })
        .await?;

    driver.snapshot("waveform-canvas-zoom-out-1h").await?;

    let past = drawn(driver).await?;

    ensure!(
        past.device_width * 4.0 < 1_600.0,
        "at an hour's zoom the take's canvas is {}px wide against a 1600px \
         window, so it is not the small share of the lane this check needs",
        past.device_width
    );

    ensure!(
        past.pixels_per_column() <= 2.0,
        "with the take covering a small share of an hour-wide lane, one drawn \
         column covers {} frames, {:.1} device pixels of the canvas's own \
         {}px width -- the stride is being measured against the take's own \
         box rather than the lane it is drawn in",
        past.column_frames,
        past.pixels_per_column(),
        past.device_width
    );

    // And a pan, which moved the view without asking for it too. Far enough
    // to land past what the previous window was fetched for: `ask_for` takes
    // `VIEW_MARGIN` either side, so a quarter of a viewport beyond the edge
    // is still held and would draw from what was already there.
    zoom_to_stop(driver, 1).await?;

    driver
        .wait_until("the waveform to draw before the pan", async || {
            waveform_drawn_without_a_gap(driver, 64).await
        })
        .await?;

    let before = drawn(driver).await?;
    let lane = driver.find_one_by(".livemix-tracks-timeline").await?;
    let width = lane.rect().await?.width;

    driver.wheel_across(&lane, width * 3.0).await?;

    // Past the far edge of what the pre-pan window was fetched for, so what
    // is drawn now cannot be left over from it.
    let past_the_old_window = before.start + before.clip * 2;

    driver
        .wait_until(
            "the view to pan clear of the window it was drawn for",
            async || {
                Ok(drawn(driver)
                    .await
                    .is_ok_and(|now| now.start > past_the_old_window))
            },
        )
        .await?;

    let panned = drawn(driver).await?;

    driver
        .wait_until(
            "the waveform to draw across the panned-to view",
            async || waveform_drawn_without_a_gap(driver, 64).await,
        )
        .await?;

    driver.snapshot("waveform-canvas-after-a-pan").await?;

    let columns = driver
        .canvas_columns(&driver.find_one_by(".livemix-tracks-wave").await?, 64)
        .await?;

    ensure!(
        columns.iter().all(|&(_, top, _)| top >= 0.0),
        "after panning three viewports across, the waveform has undrawn \
         columns -- the view moved without asking for what it moved to: \
         {columns:?}"
    );

    ensure!(
        panned.pixels_per_column() <= 2.0,
        "after a pan, one drawn column covers {} frames, {:.1} device pixels \
         of the canvas's own {}px width",
        panned.column_frames,
        panned.pixels_per_column(),
        panned.device_width
    );

    driver.find_one_by(SPAN).await?.context_click().await?;
    driver.wait_count(ZOOM_FIT, 1).await?;
    driver.find_one_by(ZOOM_FIT).await?.click().await?;
    driver.wait_count(ZOOM_FIT, 0).await?;

    driver
        .wait_until("the waveform to draw after a fit", async || {
            waveform_drawn_without_a_gap(driver, 64).await
        })
        .await?;

    let fitted = drawn(driver).await?;

    ensure!(
        fitted.clip > before.clip,
        "a fit from 15s did not widen the drawn stretch ({} then {} frames)",
        before.clip,
        fitted.clip
    );

    driver.snapshot("waveform-canvas-zoom-fit").await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// The settings window, which is opened only to be maximized over the tracks
/// window: it is the window `a_maximized_window_covers_the_workspace` already
/// covers the workspace with, and it holds nothing that draws a waveform of
/// its own to be confused with the one under test.
const COVERING_WINDOW: &str = "toolbar-settings";
const COVERING_MAXIMIZE: &str = "[data-window='settings'] [data-test='window-maximize']";

/// **Reload with the covering window already maximized, then read the covered
/// waveform canvas's backing buffer against its own box.** The canvas mounts
/// for the first time with something drawn over it, which is the state card
/// 9c4794ef's sighting was in.
///
/// Reads the box first and only asks about the buffer if there is a box to
/// disagree with: a canvas whose own box is genuinely zero is the case
/// `DEFAULT_COLUMNS` already documents and is not what was reported.
///
/// Waits on the maximized window rather than `wait_page("page-mix")`: coming
/// up with a window already maximized, nothing claims that page -- the
/// maximized window is what the workspace shows -- while the docked windows
/// behind it, the tracks window among them, are still built and still in the
/// document. Waiting for the page here times out at fifteen seconds with the
/// canvas sitting there correctly all along.
async fn covered_buffer_matches_its_box(driver: &TestDriver, at: &str) -> Result<()> {
    driver.reload().await?;
    driver.wait_count(".livemix-window-maximized", 1).await?;

    ensure!(
        !driver
            .find_all(By::Css(".livemix-tracks-wave"))
            .await?
            .is_empty(),
        "at {at} a maximized window left no .livemix-tracks-wave in the document at \
         all, so the covered canvas of card 9c4794ef cannot arise this way -- \
         the sighting read a real bounding box off one"
    );

    driver
        .wait_until("the covered waveform to receive its peaks", async || {
            let Ok(canvas) = driver.find_one_by(".livemix-tracks-wave").await else {
                return Ok(false);
            };
            Ok(!canvas
                .attr("data-peak-count")
                .await
                .unwrap_or_default()
                .is_empty())
        })
        .await?;

    let settled = driver
        .wait_until(
            "the covered waveform canvas's buffer to catch up with its box",
            async || {
                let Ok(canvas) = driver.find_one_by(".livemix-tracks-wave").await else {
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
        .await;

    let canvas = driver.find_one_by(".livemix-tracks-wave").await?;
    let size = driver.canvas_size(&canvas).await?;

    tracing::info!(?size, at, "the covered waveform canvas");

    if settled.is_err() {
        bail!(
            "reproduced 9c4794ef at {at}: a waveform canvas that mounted under \
             a maximized window is still {}x{} device pixels inside its own \
             {}x{} CSS box at devicePixelRatio {} -- {} the pre-measurement \
             fallback Waveform::draw paints when css_size was never set",
            size.device_width,
            size.device_height,
            size.css_width,
            size.css_height,
            size.device_pixel_ratio,
            if size.device_width <= 1.0 {
                "exactly"
            } else {
                "not"
            }
        );
    }

    Ok(())
}

/// **A waveform canvas that mounts while its window is covered still sizes
/// its backing buffer to its own box, and still does once uncovered.**
///
/// Card 9c4794ef: driving the live desk, a `.tracks-wave` under a window
/// stacked over the tracks window was read at a 1197.99x99.60 CSS box with
/// `canvas.width`/`height` of 1x1, unchanged over about a minute, while
/// `data-peak-count` showed real peaks had arrived and been drawn. 1x1 is
/// precisely what `Waveform::draw` paints when `self.css_size` was never set,
/// since it clamps both axes with `max(1.0)`; the only thing that sets it is
/// `Msg::Resized` from the `SizeWatch`'s `ResizeObserver`. So the question is
/// whether a canvas mounted under a covering window is ever measured at all.
///
/// Covered here means a maximized window drawn over the workspace, which is
/// the only covering that leaves the window behind it rendered:
/// `WindowManager::visible_front_windows` builds the content of the front of
/// each stack only, so a Tracks window tabbed behind another has no canvas in
/// the document for a box to be read off in the first place.
///
/// Checked at a wide layout, where the covered lane's box is near the ~1198px
/// of the sighting, and again docked at 320px, since a docked lane in this
/// suite is the narrow case and the existing
/// `a_waveform_canvas_matches_its_box_and_device_pixel_ratio` only ever
/// measures a window that is on top.
///
/// It does not reproduce: covered, the canvas measures 1243.70x99 CSS into a
/// 1244x99 buffer wide and 196.08x99 into 196x99 docked. What the last phase
/// here does find is that the 1x1 buffer is reachable -- a canvas mounted
/// with a genuinely zero-width box keeps it, since the observer drops every
/// zero-sized report -- but that it is left behind the moment a real
/// measurement arrives, which is not the persistent full-box 1x1 that was
/// reported. This test stands as the coverage that says so.
#[tracing::instrument(skip_all)]
pub async fn a_waveform_canvas_covered_at_mount_still_matches_its_box(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.set_window_size(1600, 1000).await?;
    import_take_of(driver, session, 4096 * 1024).await?;
    fit(driver).await?;
    close_import_config(driver).await?;

    driver
        .wait_until(
            "the waveform to draw before anything covers it",
            async || waveform_drawn_without_a_gap(driver, 16).await,
        )
        .await?;

    driver.open_window(COVERING_WINDOW).await?;
    driver.wait_count("[data-window='settings']", 1).await?;
    driver.press_nth(COVERING_MAXIMIZE, 0).await?;
    driver.wait_count(".livemix-window-maximized", 1).await?;

    covered_buffer_matches_its_box(driver, "1600x1000").await?;
    driver.snapshot("waveform-canvas-covered-wide").await?;

    driver.set_window_size(320, 700).await?;
    covered_buffer_matches_its_box(driver, "320x700 docked").await?;
    driver.snapshot("waveform-canvas-covered-docked").await?;

    driver.set_window_size(1600, 1000).await?;
    driver.press_nth(COVERING_MAXIMIZE, 0).await?;
    driver.wait_count(".livemix-window-maximized", 0).await?;

    driver
        .wait_until("the uncovered waveform to draw without gaps", async || {
            waveform_drawn_without_a_gap(driver, 16).await
        })
        .await?;

    let canvas = driver.find_one_by(".livemix-tracks-wave").await?;
    let size = driver.canvas_size(&canvas).await?;
    let expected = (size.css_width * size.device_pixel_ratio).round();

    ensure!(
        (size.device_width - expected).abs() <= 2.0,
        "once the covering window was put away the waveform canvas kept a \
         {}x{} buffer in its own {}x{} CSS box at devicePixelRatio {} \
         (expected ~{expected} wide), so being revealed does not put right \
         what mounting covered left behind",
        size.device_width,
        size.device_height,
        size.css_width,
        size.css_height,
        size.device_pixel_ratio
    );

    driver.snapshot("waveform-canvas-uncovered").await?;

    // The path that used to leave `css_size` at zero while the box ends up
    // real, which is the shape of the sighting: `SizeWatch`'s observer drops
    // every report of a zero-sized box, so a canvas that mounts with no width
    // is measured only if a later report arrives. A config window docked at
    // 320px once took all the width from the tracks pane; it is now drawn
    // maximized over the pane instead, so the lane mounts covered at its full
    // width, and this checks it is still measured once uncovered. Settings is
    // put away first, since at 320px it too is maximized over the lane head.
    driver.close_window("[data-window='settings']").await?;
    driver.wait_count("[data-window='settings']", 0).await?;

    driver.set_window_size(320, 700).await?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.reload().await?;
    driver.wait_count("[data-window='config']", 1).await?;

    let squeezed = match driver
        .find_all(By::Css(".livemix-tracks-wave"))
        .await?
        .first()
    {
        Some(canvas) => Some(driver.canvas_size(canvas).await?),
        None => None,
    };

    tracing::info!(?squeezed, "the waveform canvas under an open config window");

    close_import_config(driver).await?;
    driver.set_window_size(1600, 1000).await?;

    let regained = driver
        .wait_until(
            "the waveform canvas to be measured once the lane has its width back",
            async || {
                let Ok(canvas) = driver.find_one_by(".livemix-tracks-wave").await else {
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
        .await;

    let canvas = driver.find_one_by(".livemix-tracks-wave").await?;
    let size = driver.canvas_size(&canvas).await?;

    tracing::info!(
        ?size,
        "the waveform canvas once the lane had its width back"
    );

    if regained.is_err() {
        bail!(
            "a waveform canvas that mounted with {squeezed:?} kept a {}x{}              buffer after the lane got its width back and its box became              {}x{} at devicePixelRatio {} -- a zero-sized box at mount is              never followed by a measurement",
            size.device_width,
            size.device_height,
            size.css_width,
            size.css_height,
            size.device_pixel_ratio
        );
    }

    driver.snapshot("waveform-canvas-width-regained").await?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// How loud the all-but-silent take is, out of 16-bit full scale: a few
/// hundredths of a pixel of envelope at any lane height.
const QUIET_LEVEL: i16 = 8;

/// The zoom stops walked, from five seconds out to fifteen minutes. Between
/// them the drawing switches between its stepped and smooth paths.
const QUIET_STOPS: usize = 5;

/// **The weakest column of a waveform canvas, as its strongest pixel's
/// alpha.** Samples `columns` evenly spaced device columns and, in each, takes
/// the most opaque pixel; answers the least of those, or `None` when the
/// canvas is not drawing real peaks yet. A column that is there but faint
/// reads low here where `TestDriver::canvas_columns` counts any alpha at all.
async fn weakest_column_alpha(driver: &TestDriver, columns: usize) -> Result<Option<u64>> {
    let script = "const canvas = document.querySelector('.livemix-tracks-wave[data-peak-count]'); \
         if (!canvas || canvas.width < 4 || canvas.height === 0) return null; \
         const w = canvas.width, h = canvas.height, n = arguments[0]; \
         const data = canvas.getContext('2d').getImageData(0, 0, w, h).data; \
         let weakest = 255; \
         for (let i = 0; i < n; i++) { \
             const x = Math.min(w - 3, Math.floor((i + 0.5) * (w - 2) / n)); \
             let strongest = 0; \
             for (let y = 0; y < h; y++) { \
                 strongest = Math.max(strongest, data[(y * w + x) * 4 + 3]); \
             } \
             weakest = Math.min(weakest, strongest); \
         } \
         return weakest;";

    let value = driver
        .webdriver()
        .execute(script, vec![serde_json::json!(columns)])
        .await?;

    Ok(value.json().as_u64())
}

/// What `data-column-frames` says of the waveform canvas, for a failure
/// report.
async fn drawn_column_frames(driver: &TestDriver) -> Option<String> {
    let canvas = driver.find_one_by(".livemix-tracks-wave").await.ok()?;
    canvas.attr("data-column-frames").await.ok()
}

/// **An all-but-silent take still draws a solid line at every zoom.** Where
/// a column's high and low meet, the smooth drawing used to fill a polygon
/// with no thickness, which anti-aliased away to nothing, while the stepped
/// drawing kept a pixel -- so the line came and went as the zoom moved the
/// drawing between the two. Checked at a wide and a phone-narrow layout.
#[tracing::instrument(skip_all)]
pub async fn a_quiet_takes_waveform_line_stays_visible_at_every_zoom(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.set_window_size(1600, 1000).await?;

    one_lane(driver).await?;

    let path = session.write_wav("quiet.wav", LONG_RECORDING_RATE, 0)?;
    std::fs::write(
        &path,
        constant_wav(LONG_RECORDING_RATE, LONG_RECORDING_RATE * 60, QUIET_LEVEL),
    )?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    press_track_import(driver).await?;
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&path.display().to_string())
        .await?;
    driver.wait_count(TAKE, 1).await?;
    close_import_config(driver).await?;

    let mut faint = Vec::new();

    for (width, height, layout) in [(1600, 1000, "wide"), (320, 700, "narrow")] {
        driver.set_window_size(width, height).await?;

        for stop in 0..QUIET_STOPS {
            zoom_to_stop(driver, stop).await?;

            let mut last = None;

            let drawn = driver
                .wait_until(
                    format!("the quiet take's line to show at zoom stop {stop}, {layout}"),
                    async || {
                        last = weakest_column_alpha(driver, 64).await?;
                        Ok(last.is_some_and(|alpha| alpha >= 160))
                    },
                )
                .await;

            driver
                .snapshot(&format!("waveform-quiet-{layout}-stop-{stop}"))
                .await?;

            if drawn.is_err() {
                let column_frames = drawn_column_frames(driver).await;
                faint.push(format!(
                    "stop {stop} {layout}: weakest column alpha {last:?}, \
                     {column_frames:?} frames a column"
                ));
            }
        }
    }

    ensure!(
        faint.is_empty(),
        "the quiet take's line was missing or faint (alpha under 160 of 255) at: {}",
        faint.join("; ")
    );

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}
