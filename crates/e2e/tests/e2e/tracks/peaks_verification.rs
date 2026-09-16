use super::*;
use musli_web::api::Format;
use musli_web::tungstenite029::prelude::*;

/// Resize through the public API so a one-bucket change is exact even when it
/// is much smaller than a browser pixel.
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

/// The earlier stretch of a take's waveform canvas -- everything drawn before
/// frame 200*1024 -- read from its own pixels rather than any SVG geometry.
/// Each entry is `(frame, top, bottom)`, `top`/`bottom` fractions (0.0..=1.0)
/// of the canvas's own height. `data-visible-start`/`data-visible-end` (see
/// `crate::components::waveform::Waveform::view`) give the recording-frame
/// range the canvas's own x axis spans, so a sampled column's x fraction
/// converts back to the frame it was drawn at.
async fn prefix(driver: &TestDriver) -> Result<Vec<(u64, f64, f64)>> {
    let canvas = driver.find_one_by(".tracks-wave").await?;
    let start: u64 = canvas.attr("data-visible-start").await?.parse()?;
    let end: u64 = canvas.attr("data-visible-end").await?.parse()?;
    ensure!(end > start, "invalid waveform visible range {start}..{end}");
    let span = end - start;

    let columns = driver.canvas_columns(&canvas, 512).await?;
    let mut prefix = Vec::new();
    for (x, top, bottom) in columns {
        if top < 0.0 {
            continue;
        }
        let frame = start + (x * span as f64) as u64;
        if frame < 200 * 1024 {
            prefix.push((frame, top, bottom));
        }
    }
    ensure!(!prefix.is_empty(), "no earlier waveform columns drawn");
    Ok(prefix)
}

/// Wait for the take's waveform canvas to have drawn at least `frames` of the
/// recording, at whatever bucket resolution the browser actually measured.
/// Zoom-aware peak resolution now depends on the lane's own on-screen width
/// and device pixel ratio (see `Tracks::want_bucket`), so the exact bucket
/// size an e2e run settles on is not something a test can hardcode the way a
/// fixed column count once let it. Returns the bucket size actually drawn at,
/// for the caller to check it did not change later.
async fn wait_for_coverage(driver: &TestDriver, frames: u64) -> Result<u32> {
    driver
        .wait_until("the waveform canvas to cover the take", async || {
            let Ok(canvas) = driver.find_one_by(".tracks-wave").await else {
                return Ok(false);
            };
            let (Ok(bucket), Ok(count)) = (
                canvas.attr("data-peak-bucket").await,
                canvas.attr("data-peak-count").await,
            ) else {
                return Ok(false);
            };
            let (Ok(bucket), Ok(count)) = (bucket.parse::<u64>(), count.parse::<u64>()) else {
                return Ok(false);
            };
            Ok(bucket > 0 && count.saturating_mul(bucket) >= frames)
        })
        .await?;

    let canvas = driver.find_one_by(".tracks-wave").await?;
    Ok(canvas.attr("data-peak-bucket").await?.parse()?)
}

/// A mono, 16-bit WAV of `frames` frames, one sample at a time from `sample_at`
/// -- built the same way `Session::wav` builds its own fixtures, since this
/// test needs a specific transient pattern that helper does not.
fn wav_i16_mono(rate: u32, frames: u32, sample_at: impl Fn(u32) -> i16) -> Vec<u8> {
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
        wav.extend_from_slice(&sample_at(frame).to_le_bytes());
    }

    wav
}

pub async fn a_quiet_bucket_append_preserves_the_earlier_transient(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.set_local_storage("tracks-view", "75 0").await?;
    one_lane(driver).await?;
    let file = session.write_wav("transient.wav", 48_000, 0)?;
    let bytes = wav_i16_mono(48_000, 4097 * 1024, |frame| match frame {
        n if n == 101 * 1024 => 32767,
        n if n == 101 * 1024 + 1 => -24576,
        n if n % 2 == 0 => 3277,
        _ => -3277,
    });
    std::fs::write(&file, &bytes)?;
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
    let snippet_id = driver
        .find_one_by(TAKE)
        .await?
        .attr("data-snippet")
        .await?
        .parse()?;

    resize(session, snippet_id, 4096 * 1024).await?;
    let bucket_before = wait_for_coverage(driver, 4096 * 1024).await?;
    let before = prefix(driver).await?;
    let transient = before
        .iter()
        .find(|&&(frame, ..)| frame.abs_diff(101 * 1024) < u64::from(bucket_before))
        .copied();
    let Some((frame, top, bottom)) = transient else {
        anyhow::bail!("no drawn column near the transient's frame: {before:?}");
    };
    ensure!(
        top < 0.05,
        "the positive transient was not at the top of its column ({frame}, top={top})"
    );
    ensure!(
        bottom > 0.80,
        "the negative transient was not near the bottom of its column ({frame}, bottom={bottom})"
    );

    resize(session, snippet_id, 4097 * 1024).await?;
    let bucket_after = wait_for_coverage(driver, 4097 * 1024).await?;
    ensure!(
        bucket_after == bucket_before,
        "the append changed the drawn resolution from {bucket_before} to {bucket_after} \
         frames/bucket, so this run is not testing a same-resolution quiet append"
    );
    ensure!(
        prefix(driver).await? == before,
        "a quiet appended bucket changed the earlier waveform"
    );
    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}
