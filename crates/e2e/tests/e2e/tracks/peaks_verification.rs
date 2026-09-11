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

async fn prefix(driver: &TestDriver) -> Result<Vec<(u64, f64)>> {
    let points = driver
        .find_one_by(".tracks-wave polygon")
        .await?
        .attr("points")
        .await?;
    let mut prefix = Vec::new();
    for point in points.split_whitespace() {
        let (frame, amplitude) = point.split_once(',').context("a waveform vertex")?;
        let frame = frame.parse()?;
        if frame < 200 * 1024 {
            prefix.push((frame, amplitude.parse()?));
        }
    }
    ensure!(!prefix.is_empty(), "no earlier waveform vertices");
    Ok(prefix)
}

pub async fn a_quiet_bucket_append_preserves_the_earlier_transient(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    driver.wait_page("page-mix").await?;
    driver.set_local_storage("tracks-view", "75 0").await?;
    one_lane(driver).await?;
    let file = session.write_wav("transient.wav", 48_000, 0)?;
    let mut wav = hound::WavWriter::create(
        &file,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    for frame in 0..4097 * 1024 {
        let sample: i16 = match frame {
            n if n == 101 * 1024 => 32767,
            n if n == 101 * 1024 + 1 => -24576,
            n if n % 2 == 0 => 3277,
            _ => -3277,
        };
        wav.write_sample(sample)?;
    }
    wav.finalize()?;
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
    driver
        .wait_count(
            ".tracks-wave[data-peak-count='4096'][data-peak-bucket='1024']",
            1,
        )
        .await?;
    let before = prefix(driver).await?;
    ensure!(
        before.contains(&(101 * 1024, 0.0)),
        "the positive transient was not at its frame"
    );
    ensure!(
        before.contains(&(101 * 1024, 87.5)),
        "the negative transient was not at its frame"
    );

    resize(session, snippet_id, 4097 * 1024).await?;
    driver
        .wait_count(
            ".tracks-wave[data-peak-count='4097'][data-peak-bucket='1024']",
            1,
        )
        .await?;
    ensure!(
        prefix(driver).await? == before,
        "a quiet appended bucket changed the earlier polygon"
    );
    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}
