use super::*;
use musli_web::api::Format;
use musli_web::tungstenite029::prelude::*;

const PLAYER_WINDOW: &str = "[data-window='player']";

/// The take player is a real window now, not a popover, so closing it means
/// the same titlebar button every other window closes with, once any of its
/// menus is put down.
pub(crate) async fn close_player(driver: &TestDriver) -> Result<()> {
    driver.close_menu().await?;
    driver.close_window(PLAYER_WINDOW).await?;
    driver.wait_count(PLAYER_WINDOW, 0).await
}

async fn command(
    handle: &ws::Handle,
    bus_id: api::BusId,
    command: api::TakePlayerCommand,
) -> Result<api::TakePlayerResponse> {
    let target = api::TrackTarget::Bus { id: bus_id };
    Ok(handle
        .call(api::ControlTakePlayerRequest {
            target,
            command,
            revision: 0,
        })
        .await?)
}

async fn player(handle: &ws::Handle, bus_id: api::BusId) -> Result<api::TakePlayerResponse> {
    let target = api::TrackTarget::Bus { id: bus_id };
    Ok(handle.call(api::TakePlayerRequest { target }).await?)
}

/// Exercise the real websocket, control reconciliation and internal audio pass.
/// The browser imports the take; the player UI belongs to its separate card.
pub async fn a_take_player_feeds_a_bus_without_starting_transport(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    exercise_player(driver, session, false).await
}

pub async fn a_live_take_player_follows_recording_and_stops_at_its_final_frame(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    exercise_player(driver, session, true).await
}

async fn exercise_player(driver: &mut TestDriver, session: &mut Session, live: bool) -> Result<()> {
    one_lane(driver).await?;
    let frames = if live { 48_000 * 30 } else { 48_000 * 5 };
    let wav = session.write_wav("player.wav", 48_000, frames)?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    press_track_import(driver).await?;
    driver
        .find_one_by(IMPORT_FILE)
        .await?
        .send_keys(&wav.display().to_string())
        .await?;
    driver.wait_count(TAKE, 1).await?;

    let mut service = ws::connect(format!("ws://127.0.0.1:{}/ws", session.port()))
        .format(Format::Descriptive)
        .reconnect(false)
        .build();
    let handle = service.handle().clone();
    let mut states = handle.on_broadcast::<api::State>();
    let mut samples = handle.on_broadcast::<api::Samples>();
    let running = tokio::spawn(async move {
        let _ = service.run().await;
    });
    let result = async {
        handle
            .wait_until_open()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        handle
            .call(api::AddBusRequest {
                kind: api::Kind::Stereo,
                midi_enabled: false,
            }).await?;
        let mut bus = None;
        let mut file = None;
        let mut imported_track = None;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while bus.is_none() || file.is_none() || (live && imported_track.is_none()) {
                let packet = states
                    .recv()
                    .await
                    .context("state stream closed")?
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                match packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))? {
                    api::StateEvent::BusUpdated(event) => bus = Some(event.bus_id),
                    api::StateEvent::RecordingUpdated(event) => file = Some(event.file),
                    api::StateEvent::TrackUpdated(event) => imported_track = Some(event.track_id),
                    _ => {}
                }
            }
            Ok::<_, anyhow::Error>(())
        })
        .await??;
        let bus_id = bus.context("bus")?;
        let loaded = handle
            .call(api::LoadTakePlayerRequest {
                target: api::TrackTarget::Bus { id: bus_id },
                path: file.clone().context("recorded file")?,
                // Pre-fader, asked for rather than left to the default even
                // though the default is now pre-fader too: this test proves
                // that something capturing the bus hears the player, and a
                // capture at a stage runs before any injection made at that
                // same stage, so saying it here keeps the test honest if the
                // default ever moves again.
                insertion: api::Insertion::PreFader,
            }).await?;
        ensure!(loaded.error.is_none(), "load failed: {:?}", loaded.error);
        let loaded = loaded.player.context("loaded player")?;
        ensure!(!loaded.playing && loaded.position == 0 && loaded.frames == frames as u64);
        ensure!(
            command(&handle, bus_id, api::TakePlayerCommand::Play)
                .await?
                .error
                .is_none()
        );
        if live {
            // Create the lane before waiting for source audio. Late Carries
            // must provision capture without another mixer edit.
            // Record the completed source player's actual bus output, then
            // monitor that growing file on a separate, otherwise silent bus.
            handle.call(api::SetTrackArmRequest {
                track_id: imported_track.context("imported track")?, armed: false,
            }).await?;
            handle.call(api::AddTrackRequest {
                target: Some(api::TrackTarget::Bus { id: bus_id }), insertion: api::Insertion::PostFader,
            }).await?;
            handle.call(api::SetStripRecordRequest {
                target: api::TrackTarget::Bus { id: bus_id }, record: true,
            }).await?;
            for command in [api::TransportCommand::Record, api::TransportCommand::Play] {
                handle.call(api::SetTransportRequest { command }).await?;
            }
            handle.call(api::AddBusRequest { kind: api::Kind::Stereo, midi_enabled: false }).await?;
            let mut monitor = None;
            let mut take = None;
            let mut observed = None;
            let mut observed_track = None;
            let mut source_carries = Vec::new();
            let mut source_peak = 0.0f32;
            tokio::time::timeout(std::time::Duration::from_secs(8), async {
                while monitor.is_none() || take.is_none() || source_peak <= 0.1 {
                    let packet = tokio::select! {
                        packet = samples.recv() => {
                            let packet = packet.context("sample stream closed")?
                                .map_err(|e| anyhow::anyhow!("{e}"))?;
                            let frame = packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))?;
                            for (target, meter) in frame.samples {
                                if target == (api::SampleTarget::Bus { id: bus_id }) {
                                    source_peak = source_peak.max(meter.peak());
                                }
                            }
                            continue;
                        }
                        packet = states.recv() => packet,
                    };
                    let packet = packet.context("state stream closed")?
                        .map_err(|e| anyhow::anyhow!("{e}"))?;
                    match packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))? {
                        api::StateEvent::BusUpdated(event) if event.bus_id != bus_id => monitor = Some(event.bus_id),
                        api::StateEvent::BusUpdated(event) => source_carries.push(event.carries),
                        api::StateEvent::RecordingUpdated(event) => {
                            observed = Some((event.file.clone(), event.frames));
                            if Some(&event.file) != file.as_ref() && event.frames >= 48_000 { take = Some(event); }
                        }
                        api::StateEvent::TrackUpdated(event) => observed_track = Some(event),
                        _ => {}
                    }
                }
                Ok::<_, anyhow::Error>(())
            }).await.with_context(|| format!("waiting for a growing WAV and monitor bus: monitor={monitor:?}, recording={observed:?}, track={observed_track:?}, source_carries={source_carries:?}, source_peak={source_peak}"))??;
            let monitor = monitor.context("monitor bus")?;
            let take = take.context("growing take")?;
            let loaded = handle.call(api::LoadTakePlayerRequest { target: api::TrackTarget::Bus { id: monitor }, path: take.file, insertion: api::Insertion::PreFader }).await?;
            ensure!(loaded.error.is_none(), "live load failed: {:?}", loaded.error);
            ensure!(command(&handle, monitor, api::TakePlayerCommand::Play).await?.error.is_none());
            let mut heard = false;
            let mut grown = false;
            let mut capturing = false;
            let mut head = take.frames;
            tokio::time::timeout(std::time::Duration::from_secs(8), async {
                while !heard || !grown {
                    tokio::select! {
                        packet = samples.recv() => {
                            let packet = packet.context("sample stream closed")?.map_err(|e| anyhow::anyhow!("{e}"))?;
                            let frame = packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))?;
                            if !capturing && !frame.transport.captures() { continue; }
                            capturing = true;
                            ensure!(frame.transport.captures(), "Monitoring stopped recording");
                            heard |= frame.samples.iter().any(|(target, meter)|
                                *target == api::SampleTarget::Bus { id: monitor } && meter.peak() > 0.1);
                        }
                        packet = states.recv() => {
                            let packet = packet.context("state stream closed")?.map_err(|e| anyhow::anyhow!("{e}"))?;
                            if let api::StateEvent::RecordingUpdated(event) = packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))?
                                && event.recording_id == take.recording_id
                            {
                                head = event.frames;
                                grown = head >= take.frames + 96_000;
                            }
                        }
                    }
                }
                Ok::<_, anyhow::Error>(())
            }).await.with_context(|| format!("waiting for live audio and growth: heard={heard}, grown={grown}, head={head}"))??;
            let followed = player(&handle, monitor).await?.player.context("live player")?;
            ensure!(followed.playing && followed.position > take.frames);
            ensure!(head.abs_diff(followed.position) < 48_000, "Live lag exceeded one second: head={head}, player={}", followed.position);
            let mut lags = vec![head as i128 - followed.position as i128];
            for cycle in 0..3 {
                let stopped = command(&handle, monitor, api::TakePlayerCommand::Stop).await?;
                ensure!(stopped.error.is_none(), "stop failed: {:?}", stopped.error);
                ensure!(!stopped.player.context("stopped live player")?.playing);
                // Let an in-flight audio block finish, then require a stationary
                // player across another recorder flush while capture continues.
                let mut paused_position = None;
                let mut publications = 0;
                let wanted = head + 24_000;
                tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    while head < wanted || publications < 2 {
                        let packet = states.recv().await.context("state stream closed")?
                            .map_err(|e| anyhow::anyhow!("{e}"))?;
                        if let api::StateEvent::RecordingUpdated(event) = packet.decode_event()
                            .map_err(|e| anyhow::anyhow!("{e}"))? {
                            if event.recording_id != take.recording_id || event.frames <= head { continue; }
                            head = event.frames;
                            publications += 1;
                            let paused = player(&handle, monitor).await?.player.context("paused player")?;
                            ensure!(!paused.playing, "playback resumed by itself");
                            if let Some(position) = paused_position {
                                ensure!(paused.position == position, "stopped playback advanced");
                            } else {
                                paused_position = Some(paused.position);
                            }
                        }
                    }
                    Ok::<_, anyhow::Error>(())
                }).await.context("recording must keep growing while live playback is stopped")??;
                let paused = paused_position.context("paused position")?;
                let resumed = command(&handle, monitor, api::TakePlayerCommand::Play).await?;
                ensure!(resumed.error.is_none(), "resume failed: {:?}", resumed.error);
                driver.wait_until("live player to resume from its paused frame", async || {
                    let state = player(&handle, monitor).await?.player.context("resumed live player")?;
                    Ok(state.playing && state.position > paused)
                }).await?;
                let resumed = player(&handle, monitor).await?.player.context("resumed player")?;
                lags.push(head as i128 - resumed.position as i128);
                tracing::info!(cycle, write_head = head, playback_head = resumed.position,
                    "Live playback resumed while recording continued");
            }
            tracing::info!(lag_frames = ?lags, rate = 48_000,
                "Observed live lag against the latest recorder publication, including intentional pauses");
            handle.call(api::SetTransportRequest { command: api::TransportCommand::Stop }).await?;
            let final_frames = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    let packet = states.recv().await.context("state stream closed")?
                        .map_err(|e| anyhow::anyhow!("{e}"))?;
                    if let api::StateEvent::SnippetUpdated(event) = packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))?
                        && !event.recording
                        && let Some(part) = event.parts.iter().find(|part| part.recording_id == take.recording_id)
                    {
                        return Ok::<_, anyhow::Error>(part.offset + part.len);
                    }
                }
            }).await.context("waiting for the recorder to publish final length")??;
            driver.wait_until("live player to drain its final frame", async || {
                let state = player(&handle, monitor).await?.player.context("live player")?;
                Ok(!state.playing && state.position == final_frames && state.frames == final_frames)
            }).await?;
            ensure!(driver.error_seen().await?.is_none());
            return Ok(());
        }
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let packet = samples
                    .recv()
                    .await
                    .context("samples stream closed")?
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                let frame = packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))?;
                ensure!(
                    !frame.transport.playing,
                    "player started the track transport"
                );
                if frame.samples.iter().any(|(target, meter)| {
                    *target == api::SampleTarget::Bus { id: bus_id } && meter.peak() > 0.1
                }) {
                    break;
                }
            }
            Ok::<_, anyhow::Error>(())
        })
        .await??;
        driver
            .wait_until("player to advance independently", async || {
                Ok(player(&handle, bus_id)
                    .await?
                    .player
                    .context("player")?
                    .position
                    > 24_000)
            })
            .await?;
        let stopped = command(&handle, bus_id, api::TakePlayerCommand::Stop)
            .await?
            .player
            .context("stopped player")?;
        ensure!(!stopped.playing && stopped.position > 24_000);
        ensure!(
            command(&handle, bus_id, api::TakePlayerCommand::Restart)
                .await?
                .error
                .is_none()
        );
        driver
            .wait_until("restart to begin before the stopped frame", async || {
                let state = player(&handle, bus_id).await?.player.context("player")?;
                Ok(state.playing && state.position > 0 && state.position < stopped.position)
            })
            .await?;
        let unloaded = command(&handle, bus_id, api::TakePlayerCommand::Unload).await?;
        ensure!(unloaded.error.is_none() && unloaded.player.is_none());
        ensure!(player(&handle, bus_id).await?.player.is_none());
        ensure!(driver.error_seen().await?.is_none());
        Ok(())
    }
    .await;
    handle.close();
    let _ = running.await;
    result
}

/// **A take's menu has nothing to attach a player to when the desk carries no
/// bus at all**, so Play is left off the menu rather than offered with
/// nowhere to play into.
#[tracing::instrument(skip_all)]
pub async fn a_takes_menu_offers_no_play_with_no_bus_to_attach_to(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const BUS_MENU: &str = "strip[data-target-type='bus'] [data-test='strip-menu']";
    const BUS_STRIPS: &str = "strip[data-target-type='bus']";

    import_take(driver, session).await?;

    driver.raise_tab("Mixer").await?;
    driver.strip_menu(BUS_MENU, 0, "config").await?;
    driver.find_one_by(CONFIG_FILE_MENU).await?.click().await?;
    driver.find_one_by(CONFIG_REMOVE).await?.click().await?;
    driver
        .find_one_by(CONFIG_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(BUS_STRIPS, 0).await?;

    driver.raise_tab("Tracks").await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_MUTE, 1).await?;

    driver.snapshot("take-menu-no-bus").await?;

    ensure!(
        driver.find_all(By::Css(TAKE_PLAY)).await?.is_empty(),
        "the take menu offers Play with no bus on the desk for the player to \
         attach to"
    );

    driver.close_menu().await?;

    Ok(())
}

/// **The take menu's own Play reaches a take that is still recording.** The
/// protocol side of this is already proven, above; this is the UI path to
/// it: opening the player does not disturb the recording, the readout is not
/// built against a fixed duration, and stopping the recording drains the
/// player to the end rather than looping or erroring on the last
/// partially-grown read - the same three things t_58de2a7b promised.
#[tracing::instrument(skip_all)]
pub async fn a_takes_menu_play_follows_a_take_that_is_still_recording(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    one_lane(driver).await?;

    driver.find_one_by(TRANSPORT_RECORD).await?.click().await?;
    driver.find_one_by(TRANSPORT_PLAY).await?.click().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 1)
        .await?;

    driver
        .wait_until("the take to hold more than a beat of audio", async || {
            let len: u64 = driver
                .find_one_by(TAKE)
                .await?
                .attr("data-len")
                .await?
                .parse()?;
            Ok(len > 22_050)
        })
        .await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;

    driver
        .wait_until("the opened player to follow the recording", async || {
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
        })
        .await?;

    driver.snapshot("take-player-live-recording").await?;

    ensure!(
        driver
            .find_all(By::Css(format!("{TAKE}.livemix-recording")))
            .await?
            .len()
            == 1,
        "opening the player disturbed the recording it was opened on"
    );
    ensure!(
        driver
            .find_all(By::Css(TAKE_PLAYER_ERROR))
            .await?
            .is_empty(),
        "the player reported an error while following a growing take"
    );

    let first = driver
        .find_one_by(TAKE_PLAYER_POSITION)
        .await?
        .text()
        .await?;
    driver
        .wait_until(
            "the readout to move on its own as the take keeps growing",
            async || {
                Ok(driver
                    .find_one_by(TAKE_PLAYER_POSITION)
                    .await?
                    .text()
                    .await?
                    != first)
            },
        )
        .await?;

    driver.find_one_by(TRANSPORT_STOP).await?.click().await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver
        .wait_until_within(
            std::time::Duration::from_secs(10),
            "the player to drain to the take's final frame rather than loop",
            async || {
                Ok(!driver
                    .find_one_by(TAKE_PLAYER_PLAY)
                    .await?
                    .pressed()
                    .await?)
            },
        )
        .await?;

    ensure!(
        driver
            .find_all(By::Css(TAKE_PLAYER_ERROR))
            .await?
            .is_empty(),
        "the player errored on the take's last, partially-grown read"
    );

    close_player(driver).await?;

    Ok(())
}

/// The player position readout's leading `H:MM:SS.mmm`, in seconds -- so a
/// scrub's direction can be checked as a number rather than as opaque text.
fn elapsed_seconds(readout: &str) -> Result<f64> {
    let elapsed = readout
        .split(" / ")
        .next()
        .context("player position readout")?;
    let mut parts = elapsed.split(':');
    let hours: f64 = parts.next().context("hours")?.parse()?;
    let minutes: f64 = parts.next().context("minutes")?.parse()?;
    let seconds: f64 = parts.next().context("seconds")?.parse()?;
    Ok(hours * 3600.0 + minutes * 60.0 + seconds)
}

/// **The player draws its own waveform, and a press on it seeks there.** The
/// bar draws from the player's own request -- t_27de60c5's first question was
/// whether it could just reuse the lane's per-part asking, and it cannot: the
/// player asks for the whole take at its own fixed resolution, keyed to
/// nothing a lane keeps. A press near the bar's start jumps playback there
/// even mid-playback, through the same `TakePlayerCommand` the transport
/// buttons use.
///
/// The fixture is written at 48kHz, matching the engine's own rate:
/// `Playback::inject` silently declines to advance a take recorded at any
/// other rate (its `rate != self.player.rate` guard), so a mismatched
/// fixture would never move no matter what `Seek` does -- this is what sent
/// this card's e2e test back from review in the first place, misread as the
/// player never having started at all.
#[tracing::instrument(skip_all)]
pub async fn a_takes_menu_player_draws_a_waveform_you_can_scrub(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TAKE_RATE: u32 = 48_000;
    ensure_take_plays(TAKE_RATE)?;
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 5).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;

    driver.wait_count(TAKE_PLAYER_WAVE_DRAWN, 1).await?;

    driver.snapshot("take-player-waveform").await?;

    driver
        .wait_until("the player to play a full second in", async || {
            let text = driver
                .find_one_by(TAKE_PLAYER_POSITION)
                .await?
                .text()
                .await?;
            Ok(elapsed_seconds(&text)? > 1.0)
        })
        .await?;

    // A fixed offset assumed the popover's own width; the bar is a real
    // window's body now and only ~320px wide docked, so the press near its
    // start is measured off the bar's own rect rather than guessed.
    let waveform = driver.find_one_by(TAKE_PLAYER_WAVEFORM).await?;
    let width = waveform.rect().await?.width;
    waveform
        .click_by(-((width / 2.0 - 8.0).max(0.0)) as i64, 0)
        .await?;

    driver
        .wait_until(
            "a press near the bar's start to seek the player there",
            async || {
                let text = driver
                    .find_one_by(TAKE_PLAYER_POSITION)
                    .await?
                    .text()
                    .await?;
                Ok(elapsed_seconds(&text)? < 0.5)
            },
        )
        .await?;

    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// The recording frames the player's waveform canvas is drawn over.
async fn player_view(driver: &TestDriver) -> Result<(u64, u64)> {
    let wave = driver.find_one_by(TAKE_PLAYER_WAVE_DRAWN).await?;
    let start = wave.attr("data-visible-start").await?.parse()?;
    let end = wave.attr("data-visible-end").await?.parse()?;
    Ok((start, end))
}

async fn player_bucket(driver: &TestDriver) -> Result<u32> {
    let wave = driver.find_one_by(TAKE_PLAYER_WAVE_DRAWN).await?;
    Ok(wave.attr("data-peak-bucket").await?.parse()?)
}

async fn player_elapsed(driver: &TestDriver) -> Result<f64> {
    let text = driver
        .find_one_by(TAKE_PLAYER_POSITION)
        .await?
        .text()
        .await?;
    elapsed_seconds(&text)
}

fn color_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}

/// **The player's waveform zooms in and out, scrolls when zoomed, and a press
/// on it still seeks to what is under the pointer; its playhead stands apart
/// from both the wave and the empty bar.** Zooming in has to fetch finer peaks
/// for the view rather than stretch the whole take's. The wheel zooms and a
/// Ctrl or sideways wheel pans, as on the timeline. Scrolling away turns
/// following the playhead off, so a seek leaves the view where it is until
/// Follow is pressed again.
#[tracing::instrument(skip_all)]
pub async fn the_take_players_waveform_zooms_scrolls_and_seeks_while_zoomed(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TAKE_RATE: u32 = 48_000;
    const FRAMES: u64 = TAKE_RATE as u64 * 20;
    const HEAD: &str = "[data-test='take-player-head']";
    const TRACK: &str = "[data-test='take-player-track']";
    const ZOOM_IN: &str = "[data-test='take-player-zoom-in']";
    const ZOOM_OUT: &str = "[data-test='take-player-zoom-out']";
    const ZOOM_FIT: &str = "[data-test='take-player-zoom-fit']";
    const FOLLOW: &str = "[data-test='take-player-follow']";
    const SETTINGS_WINDOW: &str = "[data-window='settings']";

    ensure_take_plays(TAKE_RATE)?;
    import_take_at(driver, session, TAKE_RATE, FRAMES as u32).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_WAVE_DRAWN, 1).await?;

    for theme in ["dark", "light"] {
        driver.open_window("toolbar-settings").await?;
        driver
            .choose("settings-tab", crate::settings::APPEARANCE_PAGE)
            .await?;
        driver.choose("theme", theme).await?;
        driver
            .wait_until("the chosen theme to apply", async || {
                Ok(driver.find_one_by("html").await?.attr("data-theme").await? == theme)
            })
            .await?;
        driver.close_window(SETTINGS_WINDOW).await?;
        driver.wait_count(SETTINGS_WINDOW, 0).await?;

        let head = driver.find_one_by(HEAD).await?;
        let wave = driver.find_one_by(TAKE_PLAYER_WAVE_DRAWN).await?;
        let bar = driver.find_one_by(TAKE_PLAYER_WAVEFORM).await?;
        let ink = driver.painted(&head, "background-color").await?;
        let fill = driver.painted(&wave, "--wave-fill").await?;
        let ground = driver.painted(&bar, "background-color").await?;
        let edge = driver.painted(&head, "--head-edge").await?;

        // Over the wave the line is told apart by its own colour or by the
        // dark edge drawn around it, whichever stands further from the wave.
        ensure!(
            color_distance(ink, ground) > 120.0
                && (color_distance(ink, fill) > 120.0 || color_distance(edge, fill) > 120.0),
            "in the {theme} theme the playhead {ink:?}, edged {edge:?}, does not stand \
             out from the wave {fill:?} and the bar {ground:?}"
        );
    }

    let bar = driver.find_one_by(TAKE_PLAYER_WAVEFORM).await?;

    driver.wait_count(TAKE_PLAYER_STOP, 1).await?;
    driver.find_one_by(TAKE_PLAYER_STOP).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_STOP, 0).await?;

    ensure!(player_view(driver).await? == (0, FRAMES));
    ensure!(!driver.find_one_by(ZOOM_OUT).await?.enabled().await?);
    let coarse = player_bucket(driver).await?;

    if driver
        .find_one_by(FOLLOW)
        .await?
        .attr("aria-pressed")
        .await?
        != "true"
    {
        driver.find_one_by(FOLLOW).await?.click().await?;
    }

    driver.find_one_by(ZOOM_IN).await?.click().await?;
    driver.find_one_by(ZOOM_IN).await?.click().await?;

    driver
        .wait_until("two zoom-ins to show a quarter of the take", async || {
            let (start, end) = player_view(driver).await?;
            Ok((end - start).abs_diff(FRAMES / 4) <= 2)
        })
        .await?;

    driver
        .wait_until("the zoomed view to be drawn from finer peaks", async || {
            Ok(player_bucket(driver).await? < coarse)
        })
        .await?;

    let track = driver.find_one_by(TRACK).await?;
    let wide = track.rect().await?.width / bar.rect().await?.width;
    ensure!(
        (wide - 4.0).abs() < 0.1,
        "the zoomed track is {wide}x the bar, not 4x"
    );

    driver.scroll_to_far_end(&track).await?;

    driver
        .wait_until("scrolling to show the end of the take", async || {
            Ok(player_view(driver).await?.1 == FRAMES)
        })
        .await?;

    let (start, end) = player_view(driver).await?;
    let width = bar.rect().await?.width;
    bar.click_by(-(width * 0.4) as i64, 0).await?;

    let expected = (start as f64 + (end - start) as f64 * 0.1) / f64::from(TAKE_RATE);

    driver
        .wait_until(
            "a press on the zoomed bar to seek under the pointer",
            async || Ok((player_elapsed(driver).await? - expected).abs() < 0.3),
        )
        .await?;

    ensure!(
        player_view(driver).await? == (start, end),
        "seeking inside the view moved it"
    );

    ensure!(
        driver
            .find_one_by(FOLLOW)
            .await?
            .attr("aria-pressed")
            .await?
            == "false",
        "scrolling the view away left the player following its playhead"
    );

    driver.press_key_on(TAKE_PLAYER_WAVEFORM, "Home").await?;

    driver
        .wait_until("a seek to the start", async || {
            Ok(player_elapsed(driver).await? < 0.1)
        })
        .await?;

    ensure!(
        player_view(driver).await? == (start, end),
        "a seek moved the view while not following"
    );

    driver.find_one_by(FOLLOW).await?.click().await?;

    driver
        .wait_until(
            "pressing Follow to bring the view to the playhead",
            async || Ok(player_view(driver).await?.0 == 0),
        )
        .await?;

    ensure!(
        driver
            .find_one_by(FOLLOW)
            .await?
            .attr("aria-pressed")
            .await?
            == "true"
    );

    ensure!(driver.wheel_over(&bar, 0.0, 400.0, true).await?);

    driver
        .wait_until("a ctrl+wheel to pan the view along", async || {
            Ok(player_view(driver).await?.0 > 0)
        })
        .await?;

    ensure!(
        driver
            .find_one_by(FOLLOW)
            .await?
            .attr("aria-pressed")
            .await?
            == "false",
        "panning the view away left the player following its playhead"
    );

    let (panned, _) = player_view(driver).await?;
    ensure!(driver.wheel_over(&bar, -200.0, 0.0, false).await?);

    driver
        .wait_until("a sideways wheel to pan the view back", async || {
            Ok(player_view(driver).await?.0 < panned)
        })
        .await?;

    ensure!(driver.wheel_over(&bar, 0.0, 400.0, false).await?);

    driver
        .wait_until(
            "a wheel down to zoom back out to the whole take",
            async || Ok(player_view(driver).await? == (0, FRAMES)),
        )
        .await?;

    ensure!(driver.wheel_over(&bar, 0.0, -400.0, false).await?);

    driver
        .wait_until("a wheel up to zoom in", async || {
            let (start, end) = player_view(driver).await?;
            Ok(end - start < FRAMES / 2)
        })
        .await?;

    driver.find_one_by(ZOOM_FIT).await?.click().await?;

    driver
        .wait_until("the fit button to show the whole take", async || {
            Ok(player_view(driver).await? == (0, FRAMES))
        })
        .await?;

    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// **Moving the player's window keeps its zoomed waveform scrolled where it
/// was.** Moving a window carries its body to another place in the page, and
/// a scroll box carried that way starts again at its left edge unless the
/// view puts it back.
#[tracing::instrument(skip_all)]
pub async fn the_take_players_scroll_survives_moving_its_window(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TAKE_RATE: u32 = 48_000;
    const FRAMES: u64 = TAKE_RATE as u64 * 20;
    const TITLE: &str = "[data-window='player'] .livemix-window-title";
    const FLOATING: &str = "[data-window='player'].livemix-window-floating";
    const SCROLL: &str = "[data-test='take-player-scroll']";
    const TRACK: &str = "[data-test='take-player-track']";
    const ZOOM_IN: &str = "[data-test='take-player-zoom-in']";
    const LEFT_DROP: &str = ".livemix-window-dock-left .livemix-window-dock-drop-region";
    const PLAYER_IN_LEFT_DOCK: &str = ".livemix-window-dock-left [data-window='player']";

    async fn scrolled_to_end(driver: &TestDriver) -> Result<bool> {
        let scroll = driver.find_one_by(SCROLL).await?;
        let left: f64 = scroll.prop("scrollLeft").await?.parse()?;
        let width: f64 = scroll.prop("scrollWidth").await?.parse()?;
        let client: f64 = scroll.prop("clientWidth").await?.parse()?;
        Ok(width > client && (left + client - width).abs() <= 2.0)
    }

    ensure_take_plays(TAKE_RATE)?;

    driver.set_window_size(1600, 900).await?;
    import_take_at(driver, session, TAKE_RATE, FRAMES as u32).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(FLOATING, 1).await?;
    driver.wait_count(TAKE_PLAYER_WAVE_DRAWN, 1).await?;

    driver.wait_count(TAKE_PLAYER_STOP, 1).await?;
    driver.find_one_by(TAKE_PLAYER_STOP).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_STOP, 0).await?;

    driver.find_one_by(ZOOM_IN).await?.click().await?;
    driver.find_one_by(ZOOM_IN).await?.click().await?;

    driver
        .wait_until("two zoom-ins to show a quarter of the take", async || {
            let (start, end) = player_view(driver).await?;
            Ok((end - start).abs_diff(FRAMES / 4) <= 2)
        })
        .await?;

    let track = driver.find_one_by(TRACK).await?;
    driver.scroll_to_far_end(&track).await?;

    driver
        .wait_until("scrolling to show the end of the take", async || {
            Ok(player_view(driver).await?.1 == FRAMES && scrolled_to_end(driver).await?)
        })
        .await?;

    let before = driver.find_one_by(PLAYER_WINDOW).await?.rect().await?;

    let title = driver.find_one_by(TITLE).await?;
    title.drag_by(-200, -40).await?;
    driver.move_held(-40, -20).await?;
    driver.drop_held().await?;

    driver
        .wait_until("the player to move with its titlebar", async || {
            let now = driver.find_one_by(PLAYER_WINDOW).await?.rect().await?;
            Ok(now.x < before.x - 100.0)
        })
        .await?;

    driver
        .wait_until("the moved player to stay scrolled to the end", async || {
            scrolled_to_end(driver).await
        })
        .await?;

    let row = driver
        .find_one_by(".livemix-workspace-row")
        .await?
        .rect()
        .await?;
    let title = driver.find_one_by(TITLE).await?;
    let from = title.rect().await?.icenter();
    let middle = (
        (row.x + row.width / 2.0) as i64,
        (row.y + row.height / 2.0) as i64,
    );
    let edge = ((row.x + 12.0) as i64, middle.1);

    title.drag_by(middle.0 - from.0, middle.1 - from.1).await?;
    driver
        .move_held(edge.0 - middle.0, edge.1 - middle.1)
        .await?;
    driver.wait_count(LEFT_DROP, 1).await?;
    driver.drop_held().await?;

    driver.wait_count(PLAYER_IN_LEFT_DOCK, 1).await?;

    driver
        .wait_until(
            "the docked player to stay scrolled to the end",
            async || scrolled_to_end(driver).await,
        )
        .await?;

    ensure!(
        player_view(driver).await?.1 == FRAMES,
        "docking the player moved its view"
    );

    close_player(driver).await?;

    Ok(())
}

/// **Picking a different bus in the open player moves it there, and the
/// choice outlives that one player.** Closing it and opening it again --
/// same take, in this case, since the point is the player's own memory and
/// not the take's -- comes back on the bus chosen last, not back on
/// whatever the take would have defaulted to on its own.
#[tracing::instrument(skip_all)]
pub async fn a_take_players_bus_is_switched_and_remembered_for_the_session(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const PLAYER_BUS: &str = "[data-test='take-player-bus']";
    const BUS_STRIPS: &str = "strip[data-target-type='bus']";
    // Scoped under `menu`: `data-test='select-option'` is not unique to a
    // Select's own rows -- ChoiceBar's always-on-page grid-spacing row reuses
    // it too, and an unscoped selector picks those up as well.
    const BUS_OPTION: &str = "menu [data-test='select-option']";
    const BUS_OPTION_OTHER: &str = "menu [data-test='select-option']:not(.livemix-active)";

    import_take_of(driver, session, 5 * 44_100).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.raise_tab("Mixer").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_BUS).await?.click().await?;
    driver.wait_count(BUS_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.raise_tab("Tracks").await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;

    let first = player_route(driver).await?.0;

    open_player_output(driver).await?;

    driver.find_one_by(PLAYER_BUS).await?.click().await?;
    driver.wait_count(BUS_OPTION, 2).await?;
    driver.find_one_by(BUS_OPTION_OTHER).await?.click().await?;

    driver
        .wait_until("the player's bus reading to change", async || {
            Ok(player_route(driver).await?.0 != first)
        })
        .await?;

    let switched = player_route(driver).await?.0;
    ensure!(
        switched != first,
        "picking the other bus did not change the player's reading"
    );

    close_player(driver).await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 0).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;

    let reopened = player_route(driver).await?.0;
    ensure!(
        reopened == switched,
        "reopening the player forgot the bus chosen last time: was \
         {switched:?}, now {reopened:?}"
    );

    close_player(driver).await?;

    Ok(())
}

/// **The take player's destination is not only buses.** Once an output port
/// exists on the desk, the same picker the bus test above drives offers it
/// too -- grouped under "Outputs" ahead of the bus group, the way
/// `player_choices` builds the list -- and picking it moves the running
/// player onto the port exactly as picking another bus already does.
#[tracing::instrument(skip_all)]
pub async fn a_take_player_can_play_into_an_output_port(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const PLAYER_BUS: &str = "[data-test='take-player-bus']";
    const ADD_OUTPUT: &str = "[data-test='add-output']";
    // Scoped under `menu`: `data-test='select-option'` is not unique to a
    // Select's own rows -- ChoiceBar's always-on-page grid-spacing row reuses
    // it too, and an unscoped selector picks those up as well.
    const OTHER_OPTION: &str = "menu [data-test='select-option']:not(.livemix-active)";

    import_take_of(driver, session, 5 * 44_100).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    // `import_take_of` already brought up one lane, and with it the one
    // input port that taps -- so this is the desk's second port, not its
    // first.
    driver.raise_tab("Mixer").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_OUTPUT).await?.click().await?;
    driver.wait_count(PORT_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.raise_tab("Tracks").await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;

    let before = player_route(driver).await?.0;

    open_player_output(driver).await?;

    driver.find_one_by(PLAYER_BUS).await?.click().await?;
    driver.wait_count(OTHER_OPTION, 1).await?;
    driver.snapshot("take-player-target-picker").await?;
    driver.find_one_by(OTHER_OPTION).await?.click().await?;

    driver
        .wait_until(
            "the player's reading to move onto the output port",
            async || Ok(player_route(driver).await?.0 != before),
        )
        .await?;

    driver
        .wait_until(
            "playback to keep running once moved to the output port",
            async || driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await,
        )
        .await?;

    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// **A lane recording the channel the player feeds greys its arm, and says
/// why, whenever that feed is past the point the lane records from.** A
/// capture at a stage runs before the player injects at that same stage, so a
/// capture only ever hears a player fed in ahead of it; at Post-FX, the last
/// stage, nothing recording the channel hears it at all and the recording
/// comes out silent. The default moved to pre-fader so this cannot happen by
/// itself, but choosing Post-FX by hand is still allowed, and this is what
/// stops that being a silent trap. The lane is retapped onto the bus first,
/// because the bus is where the player lands and a lane on the input port is
/// not recording the player's channel at all.
#[tracing::instrument(skip_all)]
pub async fn a_lane_the_players_feed_is_past_greys_its_arm_and_says_why(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const ARM: &str = "[data-test='arm']";
    const ARM_DEAF: &str = "[data-test='arm'][aria-disabled='true']";
    const FEED_NOTE: &str = "[data-test='take-player-feed-deaf']";

    import_take_of(driver, session, 5 * 44_100).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.raise_tab("Tracks").await?;
    let head = driver.find_one_by(LANE_HEAD).await?;
    head.context_click().await?;
    pick_lane_source(driver, 1).await?;
    driver.press_key(Key::Escape).await?;
    driver.wait_count("menu", 0).await?;

    // Give the lane a recording tap the default feed is ahead of. A lane
    // records pre-fader until told otherwise, and a pre-fader capture runs
    // before a pre-fader injection just as every other stage does -- so it is
    // deaf even to the default, which is the ordering this whole test is
    // about rather than an accident of the fixture.
    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.choose("config-track-tap", "post").await?;

    driver.raise_tab("Tracks").await?;
    driver.wait_count(ARM, 1).await?;
    ensure!(
        driver.find_all(By::Css(ARM_DEAF)).await?.is_empty(),
        "an arm greyed with no player loaded at all"
    );

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;

    // The default feed is ahead of the lane's tap, so nothing greys yet.
    ensure!(
        driver.find_all(By::Css(ARM_DEAF)).await?.is_empty(),
        "an arm greyed although the player's default feed is ahead of its tap"
    );

    open_player_output(driver).await?;

    driver.choose("take-player-feed", "post-fx").await?;
    driver.wait_count(ARM_DEAF, 1).await?;
    driver.wait_count(FEED_NOTE, 1).await?;
    driver.snapshot("arm-greyed-by-a-feed-past-it").await?;

    // The lane's settings stand in a box of their own rather than taking turns
    // with the tracks editor, so there is no tab to raise to see them. This
    // asked for one titled "Settings" and quietly got nothing until raise_tab
    // started refusing, which means the shot below was of whatever was already
    // in front.
    driver.snapshot("tap-hint-with-a-feed-past-it").await?;

    let title = driver.find_one_by(ARM_DEAF).await?.attr("title").await?;
    ensure!(
        !title.is_empty(),
        "a greyed arm says nothing about why it is greyed"
    );

    // And back: the greying is a reading of the feed, not a latch.
    open_player_output(driver).await?;
    driver.choose("take-player-feed", "pre").await?;
    driver
        .wait_until(
            "the arm to come back once the feed moves ahead of it",
            async || Ok(driver.find_all(By::Css(ARM_DEAF)).await?.is_empty()),
        )
        .await?;
    driver.wait_count(ARM, 1).await?;
    driver.wait_count(FEED_NOTE, 0).await?;

    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// **The player defaults to pre-fader, and the feed can be changed to any of
/// the four choices while playing or paused without an unintended restart or
/// duplicate playback.** The default is pre-fader so that a capture on the
/// destination hears the player: a capture at a stage runs before any
/// injection made at that same stage, so a feed at the last stage would be
/// heard by nobody recording or monitoring the channel. Which point in the
/// chain each choice actually lands the signal at is proven server-side, not
/// here -- see
/// `a_players_feed_choice_decides_whether_the_fader_reaches_it` in
/// `crates/livemix/src/tracks/player/tests.rs`, which shows a pre-fader feed
/// is scaled by the bus fader and a post-fader-plus-fx one is not. This shows
/// the picker offers and drives all four choices on the same running player
/// instead of reloading the file.
#[tracing::instrument(skip_all)]
pub async fn a_players_feed_defaults_to_pre_fader_and_moves_through_every_choice(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const PLAYER_FEED: &str = "[data-test='take-player-feed']";
    const FEED_OPTIONS: &str = "menu [data-test='select-option']";
    let feed_option =
        |choice: &str| format!("menu [data-test='select-option'][data-choice='{choice}']");

    import_take_of(driver, session, 5 * 44_100).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.raise_tab("Tracks").await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;

    driver
        .wait_until("the take player to start playing", async || {
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
        })
        .await?;

    open_player_output(driver).await?;

    driver.find_one_by(PLAYER_FEED).await?.click().await?;
    driver.wait_count(FEED_OPTIONS, 4).await?;
    ensure!(
        driver
            .find_one_by(&feed_option("pre"))
            .await?
            .pressed()
            .await?,
        "a fresh player did not default to pre-fader"
    );
    driver.close_menu().await?;

    // Every choice, in turn, while playing: the transport keeps running and
    // the reading changes each time, which a reload -- rather than a re-feed
    // in place -- would not do without a visible stall. The order is not the
    // picker's own: it starts away from the pre-fader default and ends away
    // from pre-fader, so that every step here is a real change and so is the
    // paused one below, which asks for pre-fader.
    for choice in ["post-fx", "pre", "post", "pre-fx"] {
        driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;
        let before = player_route(driver).await?.1;

        open_player_output(driver).await?;

        driver.find_one_by(PLAYER_FEED).await?.click().await?;
        driver.wait_count(FEED_OPTIONS, 4).await?;
        driver
            .find_one_by(&feed_option(choice))
            .await?
            .click()
            .await?;

        driver
            .wait_until("the feed reading to change", async || {
                Ok(player_route(driver).await?.1 != before)
            })
            .await?;

        ensure!(
            driver
                .find_one_by(TAKE_PLAYER_PLAY)
                .await?
                .pressed()
                .await?,
            "changing the feed to {choice} stopped playback rather than re-feeding in place"
        );
        ensure!(driver.error_seen().await?.is_none());
    }

    // Pausing, then changing the feed, must not resume playback on its own.
    driver.close_menu().await?;
    driver.find_one_by(TAKE_PLAYER_PLAY).await?.click().await?;
    driver
        .wait_until("the take player to pause", async || {
            Ok(!driver
                .find_one_by(TAKE_PLAYER_PLAY)
                .await?
                .pressed()
                .await?)
        })
        .await?;

    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;
    let before = player_route(driver).await?.1;
    open_player_output(driver).await?;
    driver.find_one_by(PLAYER_FEED).await?.click().await?;
    driver.wait_count(FEED_OPTIONS, 4).await?;
    driver
        .find_one_by(&feed_option("pre"))
        .await?
        .click()
        .await?;

    driver
        .wait_until("the feed reading to change while paused", async || {
            Ok(player_route(driver).await?.1 != before)
        })
        .await?;

    ensure!(
        !driver
            .find_one_by(TAKE_PLAYER_PLAY)
            .await?
            .pressed()
            .await?,
        "changing the feed while paused resumed playback on its own"
    );
    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// **The player survives a page reload.** What is loaded, its destination and
/// feed, and its playing state and position all come back from a poll
/// against the still-running server-side player rather than a fresh load,
/// which would restart the take at frame zero and could duplicate playback.
/// See `WindowManager::restore_player`.
#[tracing::instrument(skip_all)]
pub async fn a_players_state_survives_a_page_reload(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const POSITION: &str = "[data-test='take-player-position']";
    const TAKE_RATE: u32 = 48_000;

    ensure_take_plays(TAKE_RATE)?;
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 5).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.raise_tab("Tracks").await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;

    driver
        .wait_until("the take player to start playing", async || {
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
        })
        .await?;

    let position_before = driver.find_one_by(POSITION).await?.text().await?;
    driver
        .wait_until("the clock to move past its opening reading", async || {
            Ok(driver.find_one_by(POSITION).await?.text().await? != position_before)
        })
        .await?;

    let (recording, _) = player_loaded(driver).await?;

    driver.reload().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;

    let (restored_recording, restored_playing) = player_loaded(driver).await?;
    ensure!(
        restored_recording == recording,
        "reload lost which recording was loaded: was {recording:?}, now {restored_recording:?}"
    );
    ensure!(restored_playing, "reload did not restore the playing state");

    let restored_position = driver.find_one_by(POSITION).await?.text().await?;
    let (elapsed, duration) = parse_position(&restored_position)?;
    ensure!(
        elapsed > 0.0,
        "reload restarted the take from zero instead of continuing it: {restored_position:?}"
    );
    ensure!(
        elapsed < duration,
        "reload reported a position past the take's own end: {restored_position:?}"
    );

    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// **Two tabs on the same session agree on what the player is doing, and each
/// one's own reload continues rather than restarts it.** One tab picks the
/// item, moves it off its default bus and default feed, and seeks into it;
/// a second tab opened after all of that must come up already agreeing,
/// not catching up after its own poll. From there each tab is reloaded once
/// paused (the position must not move by a millisecond) and once playing
/// (the position must move on, past where it stood, never back to zero) --
/// and the playlist and its current row survive every one of those reloads,
/// on both tabs, along with the route and feed chosen at the very start.
/// Set up a two-entry playlist with the longer take playing, routed off its
/// default bus and feed, and seeked just past the start. Returns
/// `(loaded_file, chosen_bus, chosen_feed)`.
async fn setup_routed_playlist_player(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<(String, String, String)> {
    const PLAYER_BUS: &str = "[data-test='take-player-bus']";
    const PLAYER_FEED: &str = "[data-test='take-player-feed']";
    const POSITION: &str = "[data-test='take-player-position']";
    const RECORDING: &str = "[data-test='take-player-recording']";
    const BUS_STRIPS: &str = "strip[data-target-type='bus']";
    const ROW: &str = "[data-test='take-playlist-row']";
    const TAKE_ADD: &str = "[data-test='take-add-to-playlist']";
    const OPTION: &str = "menu [data-test='select-option']";
    const OTHER_OPTION: &str = "menu [data-test='select-option']:not(.livemix-active)";
    let feed_option =
        |choice: &str| format!("menu [data-test='select-option'][data-choice='{choice}']");

    const TAKE_RATE: u32 = 48_000;
    ensure_take_plays(TAKE_RATE)?;

    // Long enough that the waits and reloads cannot plausibly run the take
    // out before the last check, which would otherwise read as a frozen or
    // reset clock rather than nothing left to advance.
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 30).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    let second = session.write_wav("second.wav", TAKE_RATE, TAKE_RATE * 2)?;
    export_import(driver, &second, 2).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.raise_tab("Mixer").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_BUS).await?.click().await?;
    driver.wait_count(BUS_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.raise_tab("Tracks").await?;

    // A two-entry playlist, built before anything is loaded, with the longer
    // take added first so pressing its row is unambiguous. Adding the first
    // opens the player window and reflows the page, so the second is reached
    // by index through `context_press_nth`.
    let mut indices = Vec::new();
    for (index, take) in driver.find_all(By::Css(TAKE)).await?.iter().enumerate() {
        let len: u64 = take.attr("data-len").await?.parse()?;
        indices.push((len, index));
    }
    indices.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, index) in &indices {
        driver.context_press_nth(TAKE, *index).await?;
        driver.find_one_by(TAKE_ADD).await?.click().await?;
        close_player(driver).await?;
    }
    driver.open_window("toolbar-player").await?;
    driver.wait_count(ROW, 2).await?;

    driver.press_nth(ROW, 0).await?;
    driver
        .wait_until("the first row to load and play", async || {
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
        })
        .await?;
    driver.wait_count(TAKE_PLAYER_WAVE_DRAWN, 1).await?;

    let loaded_file = driver.find_one_by(RECORDING).await?.attr("value").await?;
    let (_, loaded_duration) = parse_position(&driver.find_one_by(POSITION).await?.text().await?)?;
    ensure!(
        loaded_duration > 10.0,
        "the playlist's first row loaded the shorter take, not the longer one: duration {loaded_duration}"
    );

    // Move it off its default bus and default feed -- a fresh load coming
    // back on the defaults instead of what was actually chosen is exactly
    // what these checks below are for. Keep the Output menu open across both
    // picks so we don't pay redundant Escape/reopen round-trips.
    open_player_output(driver).await?;
    let default_bus = driver.find_one_by(PLAYER_BUS).await?.text().await?;
    let default_feed = driver
        .find_one_by(PLAYER_FEED)
        .await?
        .attr("data-point")
        .await?;

    driver.find_one_by(PLAYER_BUS).await?.click().await?;
    driver.wait_count(OPTION, 2).await?;
    driver.find_one_by(OTHER_OPTION).await?.click().await?;
    driver
        .wait_until("the route reading to change", async || {
            Ok(driver.find_one_by(PLAYER_BUS).await?.text().await? != default_bus)
        })
        .await?;
    let chosen_bus = driver.find_one_by(PLAYER_BUS).await?.text().await?;

    driver.find_one_by(PLAYER_FEED).await?.click().await?;
    driver.wait_count(OPTION, 4).await?;
    // Post-FX because the point here is a feed that is not the default one,
    // and pre-fader is the default.
    driver
        .find_one_by(&feed_option("post-fx"))
        .await?
        .click()
        .await?;
    driver
        .wait_until("the feed reading to change", async || {
            Ok(driver
                .find_one_by(PLAYER_FEED)
                .await?
                .attr("data-point")
                .await?
                != default_feed)
        })
        .await?;
    let chosen_feed = driver
        .find_one_by(PLAYER_FEED)
        .await?
        .attr("data-point")
        .await?;
    driver.close_menu().await?;

    // Seek near the start, then let it play on a little: a reload that
    // silently restarted from zero would otherwise read no differently from
    // one that genuinely continued.
    let waveform = driver.find_one_by(TAKE_PLAYER_WAVEFORM).await?;
    let width = waveform.rect().await?.width;
    waveform
        .click_by(-((width / 2.0 - 8.0).max(0.0)) as i64, 0)
        .await?;
    driver
        .wait_until("the seek to land near the take's start", async || {
            let text = driver.find_one_by(POSITION).await?.text().await?;
            Ok(parse_position(&text)?.0 < 1.0)
        })
        .await?;
    driver
        .wait_until("the clock to move on past the seek", async || {
            let text = driver.find_one_by(POSITION).await?.text().await?;
            Ok(parse_position(&text)?.0 > 0.5)
        })
        .await?;

    Ok((loaded_file, chosen_bus, chosen_feed))
}

#[tracing::instrument(skip_all)]
pub async fn two_tabs_stay_in_sync_and_each_survives_its_own_reload(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const POSITION: &str = "[data-test='take-player-position']";
    const RECORDING: &str = "[data-test='take-player-recording']";
    const ROW: &str = "[data-test='take-playlist-row']";
    const CURRENT_ROW: &str = "[data-test='take-playlist-row'][aria-current='true']";

    let (loaded_file, chosen_bus, chosen_feed) =
        setup_routed_playlist_player(driver, session).await?;

    driver
        .in_new_tab("player", async || {
            ensure!(
                driver.find_one_by(RECORDING).await?.attr("value").await? == loaded_file,
                "the second tab loaded a different recording than the first"
            );
            let (bus, feed) = player_route(driver).await?;
            ensure!(
                bus == chosen_bus,
                "the second tab did not see the route chosen in the first"
            );
            ensure!(
                feed == chosen_feed,
                "the second tab did not see the feed chosen in the first"
            );
            ensure!(
                driver
                    .find_one_by(TAKE_PLAYER_PLAY)
                    .await?
                    .pressed()
                    .await?,
                "the second tab did not see playback running"
            );
            let (elapsed, duration) =
                parse_position(&driver.find_one_by(POSITION).await?.text().await?)?;
            ensure!(
                elapsed > 0.0 && elapsed < duration,
                "the second tab did not pick up the ongoing position rather than its own zero"
            );
            driver.wait_count(ROW, 2).await?;
            driver.wait_count(CURRENT_ROW, 1).await?;

            // Pause from the second tab, then reload it while paused: the
            // position must not move by a millisecond.
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.click().await?;
            driver
                .wait_until("the second tab's player to pause", async || {
                    Ok(!driver
                        .find_one_by(TAKE_PLAYER_PLAY)
                        .await?
                        .pressed()
                        .await?)
                })
                .await?;
            let paused = driver.find_one_by(POSITION).await?.text().await?;

            driver.reload().await?;
            driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;
            ensure!(
                !driver
                    .find_one_by(TAKE_PLAYER_PLAY)
                    .await?
                    .pressed()
                    .await?,
                "reloading the second tab while paused resumed playback"
            );
            ensure!(
                driver.find_one_by(RECORDING).await?.attr("value").await? == loaded_file,
                "reloading the second tab while paused lost which recording was loaded"
            );
            ensure!(
                player_route(driver).await? == (chosen_bus.clone(), chosen_feed.clone()),
                "reloading the second tab while paused lost its route or feed"
            );
            ensure!(
                driver.find_one_by(POSITION).await?.text().await? == paused,
                "reloading the second tab while paused moved its position"
            );
            driver.wait_count(ROW, 2).await?;
            driver.wait_count(CURRENT_ROW, 1).await?;

            // Resume, then reload again while playing: this reload must move
            // forward from where the paused reload left it, never back to zero.
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.click().await?;
            driver
                .wait_until("the second tab's player to resume", async || {
                    driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
                })
                .await?;
            driver
                .wait_until("the clock to move on from its paused reading", async || {
                    Ok(driver.find_one_by(POSITION).await?.text().await? != paused)
                })
                .await?;
            let (before_reload, _) =
                parse_position(&driver.find_one_by(POSITION).await?.text().await?)?;

            driver.reload().await?;
            driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;
            ensure!(
                driver
                    .find_one_by(TAKE_PLAYER_PLAY)
                    .await?
                    .pressed()
                    .await?,
                "reloading the second tab while playing did not restore the playing state"
            );
            let (after_reload, duration) =
                parse_position(&driver.find_one_by(POSITION).await?.text().await?)?;
            ensure!(
                after_reload > before_reload && after_reload < duration,
                "reloading the second tab while playing restarted the take instead of \
                 continuing it: was {before_reload}, now {after_reload}"
            );
            ensure!(
                player_route(driver).await? == (chosen_bus.clone(), chosen_feed.clone()),
                "reloading the second tab while playing lost its route or feed"
            );
            driver.wait_count(ROW, 2).await?;
            driver.wait_count(CURRENT_ROW, 1).await?;

            Ok(())
        })
        .await?;

    // Back in the first tab: it must show what the second tab actually left
    // behind -- playing again, on the same recording, route and feed -- not
    // whatever it last knew locally before the second tab was opened.
    driver
        .wait_until(
            "the first tab to agree with what the second tab left behind",
            async || driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await,
        )
        .await?;
    ensure!(
        driver.find_one_by(RECORDING).await?.attr("value").await? == loaded_file,
        "the first tab does not agree on which recording is loaded"
    );
    ensure!(
        player_route(driver).await? == (chosen_bus.clone(), chosen_feed.clone()),
        "the first tab does not agree on the route or feed the second tab left it on"
    );
    driver.wait_count(ROW, 2).await?;
    driver.wait_count(CURRENT_ROW, 1).await?;

    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// **Reloading the tab that started playback preserves playing and paused
/// state, route, feed, and playlist.** Companion to
/// [`two_tabs_stay_in_sync_and_each_survives_its_own_reload`] so each test
/// stays comfortably under the per-test timeout on slower CI runners.
#[tracing::instrument(skip_all)]
pub async fn take_player_survives_playing_and_paused_reloads(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const POSITION: &str = "[data-test='take-player-position']";
    const RECORDING: &str = "[data-test='take-player-recording']";
    const ROW: &str = "[data-test='take-playlist-row']";
    const CURRENT_ROW: &str = "[data-test='take-playlist-row'][aria-current='true']";

    let (loaded_file, chosen_bus, chosen_feed) =
        setup_routed_playlist_player(driver, session).await?;

    let (before_first_reload, _) =
        parse_position(&driver.find_one_by(POSITION).await?.text().await?)?;

    driver.reload().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;
    ensure!(
        driver
            .find_one_by(TAKE_PLAYER_PLAY)
            .await?
            .pressed()
            .await?,
        "reloading the first tab while playing did not restore the playing state"
    );
    let (after_first_reload, duration) =
        parse_position(&driver.find_one_by(POSITION).await?.text().await?)?;
    ensure!(
        after_first_reload > before_first_reload && after_first_reload < duration,
        "reloading the first tab while playing restarted the take instead of continuing it: \
         was {before_first_reload}, now {after_first_reload}"
    );
    ensure!(driver.find_one_by(RECORDING).await?.attr("value").await? == loaded_file);
    ensure!(player_route(driver).await? == (chosen_bus.clone(), chosen_feed.clone()));
    driver.wait_count(ROW, 2).await?;
    driver.wait_count(CURRENT_ROW, 1).await?;

    driver.find_one_by(TAKE_PLAYER_PLAY).await?.click().await?;
    driver
        .wait_until("the first tab's player to pause", async || {
            Ok(!driver
                .find_one_by(TAKE_PLAYER_PLAY)
                .await?
                .pressed()
                .await?)
        })
        .await?;
    let paused_first = driver.find_one_by(POSITION).await?.text().await?;

    driver.reload().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;
    ensure!(
        !driver
            .find_one_by(TAKE_PLAYER_PLAY)
            .await?
            .pressed()
            .await?,
        "reloading the first tab while paused resumed playback"
    );
    ensure!(
        driver.find_one_by(POSITION).await?.text().await? == paused_first,
        "reloading the first tab while paused moved its position"
    );
    ensure!(driver.find_one_by(RECORDING).await?.attr("value").await? == loaded_file);
    ensure!(player_route(driver).await? == (chosen_bus.clone(), chosen_feed.clone()));
    driver.wait_count(ROW, 2).await?;
    driver.wait_count(CURRENT_ROW, 1).await?;

    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// **A menu opened inside another comes down with it.** This used to be the
/// take player's own bus picker: a `Select` renders a modal `ContextMenu` of
/// its own, and the take player's popover was itself a non-modal `ContextMenu`
/// -- so the moment the bus picker opened there were two menus up but only one
/// catcher, and `close_menu` had to bring both down with it. The take player
/// is a real window now, not a menu, so it no longer stands in for this --
/// and it was also the only menu in the app that opened non-modal, so the
/// asymmetric count went with it. The grid menu opened from the transport
/// clock nests a `Select` the same way, except both it and the `Select`'s own
/// menu are modal, so two menus opening stacks two catchers rather than one;
/// `close_menu` still has to bring both catchers and both menus down
/// together, which is the invariant this actually exercises.
#[tracing::instrument(skip_all)]
pub async fn a_menu_opened_inside_a_menu_is_closed_with_it(
    driver: &mut TestDriver,
    _: &mut Session,
) -> Result<()> {
    const CLOCK: &str = "toolbar .livemix-transport [data-test='transport-clock']";
    const GRID_SPACING: &str = "[data-test='grid-spacing']";
    const MENU: &str = "menu:not(.livemix-page-menu)";
    const CATCHER: &str = ".livemix-context-catcher";

    driver.wait_page("page-mix").await?;

    driver.find_one_by(CLOCK).await?.context_click().await?;
    driver.wait_count(MENU, 1).await?;

    driver.find_one_by(GRID_SPACING).await?.click().await?;
    driver.wait_count(MENU, 2).await?;
    driver.wait_count(CATCHER, 2).await?;

    driver.close_menu().await?;
    driver.wait_count(MENU, 0).await?;
    driver.wait_count(CATCHER, 0).await?;

    Ok(())
}

/// **The take player is a window of its own: it opens floating rather than as
/// one more tab of whatever stands in its dock, and it is moved, resized and
/// docked like any other window.** Importing the take leaves the edit window
/// open in the right dock, which is exactly where the player used to land as
/// a second tab. Once it has been put somewhere by hand it comes back there,
/// and the windows menu opens it on its own with nothing loaded.
#[tracing::instrument(skip_all)]
pub async fn the_take_player_is_moved_resized_and_docked_like_any_window(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TITLE: &str = "[data-window='player'] .livemix-window-title";
    const LONE_TITLE: &str = "[data-window='player'] .livemix-window-title-lone";
    const FLOATING: &str = "[data-window='player'].livemix-window-floating";
    const RESIZE: &str = "[data-window='player'] .livemix-window-resize-south-east";
    const EDIT_IN_RIGHT_DOCK: &str = ".livemix-window-dock-right [data-window='config']";
    const LEFT_DROP: &str = ".livemix-window-dock-left .livemix-window-dock-drop-region";
    const PLAYER_IN_LEFT_DOCK: &str = ".livemix-window-dock-left [data-window='player']";
    const PLAYER_EMPTY: &str = "[data-window='player'] .livemix-player-empty";

    const TAKE_RATE: u32 = 48_000;
    ensure_take_plays(TAKE_RATE)?;

    driver.set_window_size(1600, 900).await?;
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 5).await?;
    driver.wait_count(EDIT_IN_RIGHT_DOCK, 1).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;

    driver.wait_count(FLOATING, 1).await?;
    driver.wait_count(LONE_TITLE, 1).await?;
    driver.wait_count(EDIT_IN_RIGHT_DOCK, 1).await?;
    driver.wait_count(TAKE_PLAYER_WAVE_DRAWN, 1).await?;
    driver.snapshot("take-player-floating").await?;

    let before = driver.find_one_by(PLAYER_WINDOW).await?.rect().await?;

    let title = driver.find_one_by(TITLE).await?;
    title.drag_by(-200, -40).await?;
    driver.move_held(-40, -20).await?;
    driver.drop_held().await?;

    driver
        .wait_until("the player to move with its titlebar", async || {
            let now = driver.find_one_by(PLAYER_WINDOW).await?.rect().await?;
            Ok(now.x < before.x - 100.0 && now.y < before.y - 20.0)
        })
        .await?;

    driver.wait_count(FLOATING, 1).await?;

    let moved = driver.find_one_by(PLAYER_WINDOW).await?.rect().await?;

    let handle = driver.find_one_by(RESIZE).await?;
    handle.drag_by(100, 60).await?;
    driver.move_held(20, 20).await?;
    driver.drop_held().await?;

    driver
        .wait_until("the player to grow from its corner", async || {
            let now = driver.find_one_by(PLAYER_WINDOW).await?.rect().await?;
            Ok(now.width > moved.width + 60.0 && now.height > moved.height + 40.0)
        })
        .await?;

    driver.snapshot("take-player-resized").await?;

    let row = driver
        .find_one_by(".livemix-workspace-row")
        .await?
        .rect()
        .await?;
    let title = driver.find_one_by(TITLE).await?;
    let from = title.rect().await?.icenter();
    let middle = (
        (row.x + row.width / 2.0) as i64,
        (row.y + row.height / 2.0) as i64,
    );
    let edge = ((row.x + 12.0) as i64, middle.1);

    title.drag_by(middle.0 - from.0, middle.1 - from.1).await?;
    driver
        .move_held(edge.0 - middle.0, edge.1 - middle.1)
        .await?;
    driver.wait_count(LEFT_DROP, 1).await?;
    driver.drop_held().await?;

    driver.wait_count(PLAYER_IN_LEFT_DOCK, 1).await?;
    driver.wait_count(FLOATING, 0).await?;
    driver.wait_count(TAKE_PLAYER_POSITION, 1).await?;
    driver.snapshot("take-player-docked").await?;

    close_player(driver).await?;

    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(PLAYER_IN_LEFT_DOCK, 1).await?;
    driver.wait_count(FLOATING, 0).await?;

    close_player(driver).await?;

    driver.open_window("toolbar-player").await?;
    driver.wait_count(PLAYER_IN_LEFT_DOCK, 1).await?;
    driver.wait_count(PLAYER_EMPTY, 1).await?;
    driver.wait_count(TAKE_PLAYER_POSITION, 0).await?;
    driver.snapshot("take-player-empty").await?;

    ensure!(driver.error_seen().await?.is_none());

    Ok(())
}

/// **The take player keeps a playlist of takes: added from a take's own menu
/// or from what is loaded, loaded by pressing its row, taken off one row at a
/// time, and still there after a reload.** Adding from a menu shows the
/// player without loading anything, and a take is listed once however often it
/// is added.
#[tracing::instrument(skip_all)]
pub async fn the_take_players_playlist_is_added_to_loaded_from_and_removed_from(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TAKE_ADD: &str = "[data-test='take-add-to-playlist']";
    const ROW: &str = "[data-test='take-playlist-row']";
    const CURRENT_ROW: &str = "[data-test='take-playlist-row'][aria-current='true']";
    const REMOVE: &str = "[data-test='take-playlist-remove']";
    const EMPTY: &str = "[data-test='take-playlist-empty']";
    const ADD_LOADED: &str = "[data-test='take-playlist-add']";
    const RECORDING: &str = "[data-test='take-player-recording']";

    const TAKE_RATE: u32 = 48_000;
    ensure_take_plays(TAKE_RATE)?;

    driver.set_window_size(1600, 900).await?;
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 3).await?;

    let second = session.write_wav("second.wav", TAKE_RATE, TAKE_RATE * 2)?;
    export_import(driver, &second, 2).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.open_window("toolbar-player").await?;
    driver.wait_count(EMPTY, 1).await?;
    driver.wait_count(ROW, 0).await?;
    driver.wait_count(ADD_LOADED, 0).await?;

    driver.find_first(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_ADD).await?.click().await?;
    driver.wait_count(ROW, 1).await?;
    driver.wait_count(TAKE_PLAYER_POSITION, 0).await?;

    let takes = driver.find_all(By::Css(TAKE)).await?;
    takes
        .get(1)
        .context("a second take")?
        .context_click()
        .await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_POSITION, 1).await?;
    driver.wait_count(ROW, 1).await?;

    driver.press_nth(ADD_LOADED, 0).await?;
    driver.wait_count(ROW, 2).await?;
    driver.wait_count(ADD_LOADED, 0).await?;

    driver.find_first(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_ADD).await?.click().await?;
    driver.wait_count(ROW, 2).await?;
    driver.wait_count(EMPTY, 0).await?;

    close_player(driver).await?;
    driver.open_window("toolbar-player").await?;
    driver.wait_count(ROW, 2).await?;
    driver.wait_count(TAKE_PLAYER_POSITION, 0).await?;

    let rows = driver.find_all(By::Css(ROW)).await?;
    let first_row = rows.first().context("a first row")?;
    let file = first_row.attr("data-file").await?;
    first_row.click().await?;

    driver
        .wait_until("the pressed row to be loaded and playing", async || {
            let recording = driver.find_one_by(RECORDING).await?.attr("value").await?;
            let playing = driver
                .find_one_by(TAKE_PLAYER_PLAY)
                .await?
                .pressed()
                .await?;
            Ok(recording == file && playing)
        })
        .await?;

    driver.wait_count(CURRENT_ROW, 1).await?;
    driver.snapshot("take-playlist").await?;

    driver.press_nth(REMOVE, 1).await?;
    driver.wait_count(ROW, 1).await?;
    driver.wait_count(CURRENT_ROW, 1).await?;

    driver.reload().await?;
    driver.wait_window("player").await?;
    driver.wait_count(ROW, 1).await?;

    let kept = driver.find_one_by(ROW).await?.attr("data-file").await?;
    ensure!(
        kept == file,
        "the playlist came back holding {kept}, not {file}"
    );

    ensure!(driver.error_seen().await?.is_none());

    Ok(())
}

/// **A playlist row moves with Alt and the arrow keys, keeps the focus while
/// it moves, stops at the ends of the list, and the new order is still there
/// after a reload.**
#[tracing::instrument(skip_all)]
pub async fn the_take_players_playlist_is_reordered_from_the_keyboard(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TAKE_ADD: &str = "[data-test='take-add-to-playlist']";
    const ROW: &str = "[data-test='take-playlist-row']";
    const LOAD: &str = "[data-test='take-playlist-load']";
    const ALT_UP: &str = "\u{e00a}\u{e013}\u{e000}";
    const ALT_DOWN: &str = "\u{e00a}\u{e015}\u{e000}";

    const TAKE_RATE: u32 = 48_000;
    ensure_take_plays(TAKE_RATE)?;

    driver.set_window_size(1600, 900).await?;
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 3).await?;

    let second = session.write_wav("second.wav", TAKE_RATE, TAKE_RATE * 2)?;
    export_import(driver, &second, 2).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.open_window("toolbar-player").await?;

    for at in 0..2 {
        let takes = driver.find_all(By::Css(TAKE)).await?;
        takes.get(at).context("a take")?.context_click().await?;
        driver.find_one_by(TAKE_ADD).await?.click().await?;
        driver.wait_count(ROW, at + 1).await?;
    }

    let order = async || -> Result<Vec<String>> {
        let mut items = Vec::new();

        for row in driver.find_all(By::Css(ROW)).await? {
            items.push(row.attr("data-item").await?);
        }

        Ok(items)
    };

    let before = order().await?;
    let [first, second] = before.as_slice() else {
        bail!("the playlist holds {before:?}, not two rows");
    };

    let first_load = format!("{ROW}[data-item='{first}'] {LOAD}");

    driver
        .find_one_by(&first_load)
        .await?
        .send_keys(ALT_DOWN)
        .await?;

    driver
        .wait_until("the first row to move below the second", async || {
            Ok(order().await? == [second.clone(), first.clone()])
        })
        .await?;

    let focused = driver.focused_test().await?;
    ensure!(
        focused.as_deref() == Some("take-playlist-load"),
        "the moved row lost the focus, which is on {focused:?}"
    );

    driver
        .find_one_by(&first_load)
        .await?
        .send_keys(ALT_DOWN)
        .await?;
    ensure!(
        order().await? == [second.clone(), first.clone()],
        "the last row moved past the end of the playlist"
    );

    driver.reload().await?;
    driver.wait_window("player").await?;
    driver.wait_count(ROW, 2).await?;
    ensure!(
        order().await? == [second.clone(), first.clone()],
        "the playlist came back as {:?}",
        order().await?
    );

    driver
        .find_one_by(&first_load)
        .await?
        .send_keys(ALT_UP)
        .await?;

    driver
        .wait_until("the row to move back to the top", async || {
            Ok(order().await? == [first.clone(), second.clone()])
        })
        .await?;

    ensure!(driver.error_seen().await?.is_none());

    Ok(())
}

/// **Previous and Next skip along the playlist.** Both stay in place but out of
/// play while the loaded take is not on the playlist; on its first row only
/// Next works, on its last only Previous, and each loads its neighbour.
#[tracing::instrument(skip_all)]
pub async fn the_take_player_skips_to_the_previous_and_next_playlist_row(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TAKE_ADD: &str = "[data-test='take-add-to-playlist']";
    const ROW: &str = "[data-test='take-playlist-row']";
    const PREVIOUS: &str = "[data-test='take-player-previous']";
    const NEXT: &str = "[data-test='take-player-next']";

    const TAKE_RATE: u32 = 48_000;
    ensure_take_plays(TAKE_RATE)?;

    driver.set_window_size(1600, 900).await?;
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 3).await?;

    let second = session.write_wav("second.wav", TAKE_RATE, TAKE_RATE * 3)?;
    export_import(driver, &second, 2).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.open_window("toolbar-player").await?;

    driver.find_first(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(PREVIOUS, 1).await?;

    let skips = async || -> Result<(bool, bool)> {
        Ok((
            driver.find_one_by(PREVIOUS).await?.enabled().await?,
            driver.find_one_by(NEXT).await?.enabled().await?,
        ))
    };

    ensure!(
        skips().await? == (false, false),
        "a take off the playlist can skip: {:?}",
        skips().await?
    );

    for at in 0..2 {
        let takes = driver.find_all(By::Css(TAKE)).await?;
        takes.get(at).context("a take")?.context_click().await?;
        driver.find_one_by(TAKE_ADD).await?.click().await?;
        driver.wait_count(ROW, at + 1).await?;
    }

    let mut files = Vec::new();

    for row in driver.find_all(By::Css(ROW)).await? {
        files.push(row.attr("data-file").await?);
    }

    let [first, last] = files.as_slice() else {
        bail!("the playlist holds {files:?}, not two rows");
    };

    ensure!(
        player_loaded(driver).await?.0 == *first,
        "the loaded take is not the playlist's first row"
    );

    driver
        .wait_until("only Next to work on the first row", async || {
            Ok(skips().await? == (false, true))
        })
        .await?;

    driver.find_one_by(NEXT).await?.click().await?;
    driver
        .wait_until("Next to load and play the last row", async || {
            Ok(player_loaded(driver).await? == (last.clone(), true))
        })
        .await?;

    driver
        .wait_until("only Previous to work on the last row", async || {
            Ok(skips().await? == (true, false))
        })
        .await?;

    driver.find_one_by(PREVIOUS).await?.click().await?;
    driver
        .wait_until("Previous to load and play the first row", async || {
            Ok(player_loaded(driver).await? == (first.clone(), true))
        })
        .await?;

    ensure!(driver.error_seen().await?.is_none());

    Ok(())
}

/// **The space bar plays and pauses the Player while it has the focus**: on
/// its waveform, on a playlist row and on the window itself. A focused button
/// in it is pressed once and nothing more, and outside the Player the space
/// bar stays the transport's.
#[tracing::instrument(skip_all)]
pub async fn the_space_bar_plays_and_pauses_the_focused_player(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TAKE_ADD: &str = "[data-test='take-add-to-playlist']";
    const LOAD: &str = "[data-test='take-playlist-load']";
    const WAVEFORM: &str = "[data-test='take-player-waveform']";
    const IDENTITY: &str = "[data-window='player'] [data-test='take-player-recording']";
    const TRANSPORT_PLAY: &str = ".livemix-toolbar-transport [data-test='play']";

    const TAKE_RATE: u32 = 48_000;
    ensure_take_plays(TAKE_RATE)?;

    driver.set_window_size(1600, 900).await?;
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 20).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.open_window("toolbar-player").await?;

    driver.find_first(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_ADD).await?.click().await?;
    driver.wait_count(LOAD, 1).await?;

    driver.find_first(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;

    let playing = async || -> Result<bool> { Ok(player_loaded(driver).await?.1) };
    let transport = async || driver.find_one_by(TRANSPORT_PLAY).await?.pressed().await;
    let wait_playing = async |on: bool, what: &str| {
        driver
            .wait_until(what, async || Ok(playing().await? == on))
            .await
    };

    wait_playing(true, "the take to load and play").await?;

    let waveform = driver.find_one_by(WAVEFORM).await?;
    waveform.focus().await?;
    waveform.send_keys(" ").await?;
    wait_playing(false, "the space bar on the waveform to pause").await?;

    driver.find_one_by(WAVEFORM).await?.send_keys(" ").await?;
    wait_playing(true, "the space bar on the waveform to play").await?;

    let row = driver.find_one_by(LOAD).await?;
    row.focus().await?;
    row.send_keys(" ").await?;
    wait_playing(false, "the space bar on a playlist row to pause").await?;

    driver.find_one_by(IDENTITY).await?.click().await?;
    ensure!(
        driver.focused_test().await?.is_none(),
        "clicking the window's body focused {:?}",
        driver.focused_test().await?
    );
    driver.press_key(Key::Space).await?;
    wait_playing(true, "the space bar on the window itself to play").await?;

    let play = driver.find_one_by(TAKE_PLAYER_PLAY).await?;
    play.focus().await?;
    play.send_keys(" ").await?;
    wait_playing(false, "the space bar on the play button to pause").await?;

    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    ensure!(
        !playing().await?,
        "the space bar on the play button pressed it and toggled it again"
    );
    ensure!(
        !transport().await?,
        "the space bar inside the Player started the transport"
    );

    driver.blur().await?;
    driver.press_key(Key::Space).await?;
    driver
        .wait_until(
            "the space bar outside the Player to play the transport",
            async || transport().await,
        )
        .await?;
    ensure!(
        !playing().await?,
        "the space bar outside the Player played the Player"
    );

    driver.press_key(Key::Space).await?;
    driver
        .wait_until("the transport to stop", async || Ok(!transport().await?))
        .await?;

    ensure!(driver.error_seen().await?.is_none());

    Ok(())
}

/// **Picking in the Library leaves an open player alone**, the empty one a
/// reload leaves when nothing is playing there any more included: a click that
/// only changes what the Library has selected changes nothing in the player
/// window, and neither that nor a change to the desk has the empty player
/// look for something to play again.
#[tracing::instrument(skip_all)]
pub async fn a_library_pick_leaves_the_player_alone(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const LIBRARY_ROW: &str = "[data-test='library-row']";
    const LIBRARY_PLAY: &str = "[data-test='library-play']";
    const TAKE_RATE: u32 = 48_000;

    ensure_take_plays(TAKE_RATE)?;

    driver.set_window_size(1600, 900).await?;
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 3).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.open_window("toolbar-library").await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.press_nth(LIBRARY_PLAY, 0).await?;
    driver.wait_count(TAKE_PLAYER_WAVE_DRAWN, 1).await?;
    driver
        .wait_until("the player to be playing", async || {
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
        })
        .await?;
    driver.press_nth(TAKE_PLAYER_PLAY, 0).await?;
    driver
        .wait_until("the player to be paused", async || {
            Ok(!driver
                .find_one_by(TAKE_PLAYER_PLAY)
                .await?
                .pressed()
                .await?)
        })
        .await?;

    let picks = async |driver: &TestDriver| -> Result<()> {
        let window = driver.find_one_by(PLAYER_WINDOW).await?;
        driver.watch_mutations(&window).await?;

        for _ in 0..3 {
            driver.find_one_by(LIBRARY_ROW).await?.click().await?;
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }

        let (count, kinds) = driver.mutations().await?;
        ensure!(
            count == 0,
            "picking in the Library changed the player {count} times: {kinds:?}"
        );
        Ok(())
    };

    picks(driver).await?;

    let mut service = ws::connect(format!("ws://127.0.0.1:{}/ws", session.port()))
        .format(Format::Descriptive)
        .reconnect(false)
        .build();
    let handle = service.handle().clone();
    let mut states = handle.on_broadcast::<api::State>();
    let running = tokio::spawn(async move {
        let _ = service.run().await;
    });

    let result = async {
        handle
            .wait_until_open()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;

        let bus_id = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let packet = states
                    .recv()
                    .await
                    .context("state stream closed")?
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                if let api::StateEvent::BusUpdated(event) =
                    packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))?
                {
                    return Ok::<_, anyhow::Error>(event.bus_id);
                }
            }
        })
        .await
        .context("waiting for the desk's one bus to resync")??;

        let unloaded = command(&handle, bus_id, api::TakePlayerCommand::Unload).await?;
        ensure!(unloaded.error.is_none() && unloaded.player.is_none());

        driver.reload().await?;
        driver.wait_count(PLAYER_WINDOW, 1).await?;
        driver.wait_count(TAKE_PLAYER_WAVE_DRAWN, 0).await?;
        driver.wait_count(LIBRARY_ROW, 1).await?;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        picks(driver).await?;

        let window = driver.find_one_by(PLAYER_WINDOW).await?;
        driver.watch_mutations(&window).await?;
        handle
            .call(api::SetBusConfigRequest {
                bus_id,
                key: api::ConfigField::Width.key(),
                value: api::value_of(&3u32).context("width")?,
            })
            .await?;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        let (count, kinds) = driver.mutations().await?;
        ensure!(
            count == 0,
            "a change to the bus changed the empty player {count} times: {kinds:?}"
        );
        Ok(())
    }
    .await;

    handle.close();
    let _ = running.await;
    result?;

    ensure!(driver.error_seen().await?.is_none());
    Ok(())
}

/// **A recording in the library plays in the take player even when no track
/// uses it any more**, landing on a bus of its own accord, naming itself by
/// its library name, drawing its waveform, and going on the playlist like a
/// take does -- still there, and still playable, after a reload.
#[tracing::instrument(skip_all)]
pub async fn a_library_recording_plays_in_the_take_player(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const LIBRARY_ROW: &str = "[data-test='library-row']";
    const LIBRARY_PLAYBACK: &str = "[data-test='library-recording-playback']";
    const LIBRARY_USES: &str = "[data-test='library-uses']";
    const LIBRARY_PLAY: &str = "[data-test='library-play']";
    const PLAYER_NAME: &str = "[data-test='take-player-name']";
    const RECORDING: &str = "[data-test='take-player-recording']";
    const ROW: &str = "[data-test='take-playlist-row']";
    const CURRENT_ROW: &str = "[data-test='take-playlist-row'][aria-current='true']";
    const ADD_LOADED: &str = "[data-test='take-playlist-add']";
    const NAME: &str = "Library take";

    const TAKE_RATE: u32 = 48_000;
    ensure_take_plays(TAKE_RATE)?;

    driver.set_window_size(1600, 900).await?;
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 3).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    let head = driver.find_one_by(LANE_HEAD).await?;
    open_lane_settings(driver, &head).await?;
    driver.find_one_by(CONFIG_FILE_MENU).await?.click().await?;
    driver.find_one_by(CONFIG_REMOVE).await?.click().await?;
    driver
        .find_one_by(CONFIG_REMOVE_CONFIRM)
        .await?
        .click()
        .await?;
    driver.wait_count(LANE_HEAD, 0).await?;
    driver.wait_count(TAKE, 0).await?;

    driver.open_window("toolbar-library").await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.show_library_details().await?;

    let uses = driver.find_one_by(LIBRARY_USES).await?.text().await?;
    ensure!(
        uses == "Not used",
        "the recording still reads as used by a track after its lane went: {uses}"
    );

    let file = driver
        .find_one_by(LIBRARY_ROW)
        .await?
        .attr("data-file")
        .await?;
    ensure!(!file.is_empty(), "the library row names no file");
    driver.hide_library_details().await?;

    driver.library_rename(0, NAME).await?;
    driver
        .wait_texts("[data-test='library-recording-title']", [NAME])
        .await?;

    // A rename leaves the file where it is, and the player loads it there.
    let row = driver.find_one_by(LIBRARY_ROW).await?;
    ensure!(
        row.attr("data-file").await? == file,
        "a rename moved the file"
    );
    driver.wait_count(PLAYER_WINDOW, 0).await?;

    driver.delay_websocket_sends(1_500).await?;
    driver.press_nth(LIBRARY_PLAY, 0).await?;
    driver.wait_count(PLAYER_WINDOW, 1).await?;
    driver
        .wait_count(
            "[data-test='library-play'][disabled][aria-busy='true'] .livemix-library-spinner",
            1,
        )
        .await?;
    driver
        .wait_count(
            "[data-test='take-player-play'][disabled][aria-busy='true'] .livemix-action-spinner",
            1,
        )
        .await?;
    driver.snapshot("library-player-loading").await?;

    driver
        .wait_until("the recording to be loaded and playing", async || {
            let recording = driver.find_one_by(RECORDING).await?.attr("value").await?;
            let playing = driver
                .find_one_by(TAKE_PLAYER_PLAY)
                .await?
                .pressed()
                .await?;
            Ok(recording == file && playing)
        })
        .await?;
    // The busy spinners above are what this delay exists to prove; nothing
    // past this point is about the load any more, and leaving every later
    // send on this connection taxed by it is what timed out the playlist add
    // below before this call existed.
    driver.stop_delaying_websocket_sends().await?;

    driver.wait_count(TAKE_PLAYER_WAVE_DRAWN, 1).await?;

    close_player(driver).await?;
    driver
        .find_one_by(LIBRARY_PLAYBACK)
        .await?
        .double_click()
        .await?;
    driver.wait_count_from(PLAYER_WINDOW, 0, 1).await?;

    let shown = driver.find_one_by(PLAYER_NAME).await?.text().await?;
    ensure!(
        shown == NAME,
        "the player names the recording {shown}, not its library name {NAME}"
    );

    driver.press_nth(ADD_LOADED, 0).await?;
    driver.wait_count(ROW, 1).await?;
    driver.wait_count(CURRENT_ROW, 1).await?;
    driver.wait_count(ADD_LOADED, 0).await?;

    let row = driver.find_one_by(ROW).await?;
    ensure!(
        row.attr("data-file").await? == file,
        "the playlist row does not hold the library recording"
    );
    ensure!(
        row.text().await?.contains(NAME),
        "the playlist row does not read as the recording's library name"
    );

    driver.snapshot("library-recording-player").await?;

    close_player(driver).await?;
    driver.reload().await?;
    driver.open_window("toolbar-player").await?;
    driver.wait_count(ROW, 1).await?;
    driver.wait_count(TAKE_PLAYER_POSITION, 0).await?;

    let row = driver.find_one_by(ROW).await?;
    ensure!(
        row.attr("data-file").await? == file,
        "the playlist did not keep the library recording across a reload"
    );
    row.click().await?;

    driver
        .wait_until(
            "the playlist row to load and play the recording",
            async || {
                let recording = driver.find_one_by(RECORDING).await?.attr("value").await?;
                let playing = driver
                    .find_one_by(TAKE_PLAYER_PLAY)
                    .await?
                    .pressed()
                    .await?;
                Ok(recording == file && playing)
            },
        )
        .await?;

    driver.wait_count(CURRENT_ROW, 1).await?;

    ensure!(driver.error_seen().await?.is_none());

    Ok(())
}

/// The file the take player has loaded, and whether it is playing.
async fn player_loaded(driver: &TestDriver) -> Result<(String, bool)> {
    let recording = driver
        .find_one_by("[data-test='take-player-recording']")
        .await?
        .attr("value")
        .await?;
    let playing = driver
        .find_one_by(TAKE_PLAYER_PLAY)
        .await?
        .pressed()
        .await?;
    Ok((recording, playing))
}

/// Seconds out of one `h:mm:ss.mmm` reading, the same shape
/// `crate::components::transport::timecode` renders. `h` and `mm` stay `"0"`
/// and `"00"` for anything under an hour, so a take a few seconds long can
/// never be told apart from its own start by matching against those digits
/// -- this reads the number instead.
fn parse_timecode(text: &str) -> Result<f64> {
    let mut parts = text.trim().splitn(3, ':');
    let hours: f64 = parts
        .next()
        .context("timecode has no hours field")?
        .parse()
        .context("timecode hours did not parse")?;
    let minutes: f64 = parts
        .next()
        .context("timecode has no minutes field")?
        .parse()
        .context("timecode minutes did not parse")?;
    let seconds: f64 = parts
        .next()
        .context("timecode has no seconds field")?
        .parse()
        .context("timecode seconds did not parse")?;
    Ok(hours * 3600.0 + minutes * 60.0 + seconds)
}

/// The take player's `elapsed / duration` position readout, in seconds.
fn parse_position(text: &str) -> Result<(f64, f64)> {
    let (elapsed, duration) = text
        .split_once('/')
        .with_context(|| format!("position reading has no '/': {text:?}"))?;
    Ok((parse_timecode(elapsed)?, parse_timecode(duration)?))
}

/// **The playlist plays through only while it is switched on.** It starts on,
/// and switched off it stays off across a reload; off, a take that plays to
/// its end stops there. On, it goes on to the next row the way pressing that
/// row does, from a take to a library recording, and stops after the last row
/// rather than going round again. The switch is still on after a reload.
#[tracing::instrument(skip_all)]
pub async fn the_take_players_playlist_plays_through_only_when_switched_on(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TAKE_ADD: &str = "[data-test='take-add-to-playlist']";
    const ROW: &str = "[data-test='take-playlist-row']";
    const CURRENT_ROW: &str = "[data-test='take-playlist-row'][aria-current='true']";
    const ADD_LOADED: &str = "[data-test='take-playlist-add']";
    const PLAY_THROUGH: &str = "[data-test='take-playlist-play-through']";
    const LIBRARY_PLAY: &str = "[data-test='library-play']";

    const TAKE_RATE: u32 = 48_000;
    ensure_take_plays(TAKE_RATE)?;

    let length = std::time::Duration::from_secs(2);
    let ending = length * 3;

    driver.set_window_size(1600, 900).await?;
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 2).await?;

    let second = session.write_wav("second.wav", TAKE_RATE, TAKE_RATE * 2)?;
    export_import(driver, &second, 2).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.open_window("toolbar-player").await?;
    driver.wait_count(PLAY_THROUGH, 1).await?;
    ensure!(
        driver.find_one_by(PLAY_THROUGH).await?.pressed().await?,
        "play through starts switched off"
    );

    driver.press_nth(PLAY_THROUGH, 0).await?;
    driver
        .wait_until("play through to read as off", async || {
            Ok(!driver.find_one_by(PLAY_THROUGH).await?.pressed().await?)
        })
        .await?;

    driver.reload().await?;
    driver.wait_window("player").await?;
    driver.wait_count(PLAY_THROUGH, 1).await?;
    ensure!(
        !driver.find_one_by(PLAY_THROUGH).await?.pressed().await?,
        "play through came back on after it was switched off and the page reloaded"
    );

    driver.find_first(TAKE).await?.context_click().await?;
    driver.find_one_by(TAKE_ADD).await?.click().await?;
    driver.wait_count(ROW, 1).await?;

    let first = driver.find_one_by(ROW).await?.attr("data-file").await?;

    driver.open_window("toolbar-library").await?;
    driver.wait_count("[data-test='library-row']", 2).await?;

    let mut library = None;

    for (index, row) in driver
        .find_all(By::Css("[data-test='library-row']"))
        .await?
        .iter()
        .enumerate()
    {
        let file = row.attr("data-file").await?;

        if file != first {
            library = Some((index, file));
        }
    }

    let (index, recording) = library.context("a library recording besides the first take's")?;

    driver.press_nth(LIBRARY_PLAY, index).await?;
    driver
        .wait_until("the library recording to load and play", async || {
            Ok(player_loaded(driver).await? == (recording.clone(), true))
        })
        .await?;

    driver.press_nth(ADD_LOADED, 0).await?;
    driver.wait_count(ROW, 2).await?;

    driver.press_nth(ROW, 0).await?;
    driver
        .wait_until("the first row to load and play", async || {
            Ok(player_loaded(driver).await? == (first.clone(), true))
        })
        .await?;

    driver
        .wait_until_within(ending, "the first take to stop at its end", async || {
            Ok(player_loaded(driver).await? == (first.clone(), false))
        })
        .await?;

    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    ensure!(
        player_loaded(driver).await? == (first.clone(), false),
        "the playlist went on to the next row with play through off"
    );

    driver.press_nth(PLAY_THROUGH, 0).await?;
    driver
        .wait_until("play through to read as on", async || {
            driver.find_one_by(PLAY_THROUGH).await?.pressed().await
        })
        .await?;

    driver.press_nth(ROW, 0).await?;
    driver
        .wait_until("the first row to load and play again", async || {
            Ok(player_loaded(driver).await? == (first.clone(), true))
        })
        .await?;

    driver
        .wait_until_within(
            ending,
            "the library recording to load and play after the first take",
            async || Ok(player_loaded(driver).await? == (recording.clone(), true)),
        )
        .await?;

    let rows = driver.find_all(By::Css(ROW)).await?;
    let current = rows.get(1).context("a second row")?;
    ensure!(
        current.attr("aria-current").await? == "true",
        "the second row is not marked as the one loaded"
    );
    driver.wait_count(CURRENT_ROW, 1).await?;
    driver.snapshot("take-playlist-play-through").await?;

    driver
        .wait_until_within(ending, "the last row to stop at its end", async || {
            Ok(player_loaded(driver).await? == (recording.clone(), false))
        })
        .await?;

    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    ensure!(
        player_loaded(driver).await? == (recording.clone(), false),
        "the playlist went round again after its last row"
    );

    driver.reload().await?;
    driver.wait_window("player").await?;
    driver.wait_count(ROW, 2).await?;
    ensure!(
        driver.find_one_by(PLAY_THROUGH).await?.pressed().await?,
        "play through did not stay on across a reload"
    );

    ensure!(driver.error_seen().await?.is_none());

    Ok(())
}

/// **Both of the player's pickers answer the keyboard, not just the
/// pointer.** Their own button is a native `<button>`, so Enter opens it
/// without any handler of this page's own; once open, the arrows walk its
/// rows through `ContextMenu`'s own document-level listener -- already
/// proven at `a_menu_answers_the_keyboard` -- and Enter chooses the focused
/// row, a native `<button>` like every menu row.
#[tracing::instrument(skip_all)]
pub async fn a_players_destination_and_feed_pickers_are_reached_by_keyboard(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const PLAYER_BUS: &str = "[data-test='take-player-bus']";
    const PLAYER_FEED: &str = "[data-test='take-player-feed']";
    const BUS_STRIPS: &str = "strip[data-target-type='bus']";
    const OPTION: &str = "menu [data-test='select-option']";

    import_take_of(driver, session, 5 * 44_100).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.raise_tab("Mixer").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_BUS).await?.click().await?;
    driver.wait_count(BUS_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.raise_tab("Tracks").await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;
    driver
        .wait_until("the take player to start playing", async || {
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
        })
        .await?;

    // The destination: focus the button and open it with Enter, its own
    // default action as a native <button> rather than a handler this page
    // wires up; walk to the other bus with the arrows, then choose it.
    let before_bus = player_route(driver).await?.0;
    open_player_output(driver).await?;
    let bus_picker = driver.find_one_by(PLAYER_BUS).await?;
    bus_picker.focus().await?;
    bus_picker.send_keys("\u{e007}").await?;
    driver.wait_count(OPTION, 2).await?;

    // The first arrow always lands on row zero, which `player_choices`
    // builds with the currently active bus first; a second step is what
    // actually reaches the other one of the two.
    driver.press_key(Key::Down).await?;
    ensure!(
        driver.focused_test().await?.as_deref() == Some("select-option"),
        "Enter on the destination picker did not open a menu the arrows could walk"
    );
    driver.press_key(Key::Down).await?;
    driver.press_key(Key::Enter).await?;

    driver
        .wait_until("the destination reading to change", async || {
            Ok(player_route(driver).await?.0 != before_bus)
        })
        .await?;
    driver.wait_count(OPTION, 0).await?;
    ensure!(
        driver
            .find_one_by(TAKE_PLAYER_PLAY)
            .await?
            .pressed()
            .await?,
        "choosing a destination by keyboard stopped playback"
    );

    // The feed: the same shape, on the tap-point picker.
    let before_feed = player_route(driver).await?.1;
    open_player_output(driver).await?;
    let feed_picker = driver.find_one_by(PLAYER_FEED).await?;
    feed_picker.focus().await?;
    feed_picker.send_keys("\u{e007}").await?;
    driver.wait_count(OPTION, 4).await?;

    driver.press_key(Key::Down).await?;
    ensure!(
        driver.focused_test().await?.as_deref() == Some("select-option"),
        "Enter on the feed picker did not open a menu the arrows could walk"
    );
    // A second step, because the first lands on the menu's first answer and
    // that is pre-fader, which a fresh player already reads: walking onto
    // what is already chosen would leave the reading alone and prove
    // nothing about the arrows having moved.
    driver.press_key(Key::Down).await?;
    driver.press_key(Key::Enter).await?;

    driver
        .wait_until("the feed reading to change", async || {
            Ok(player_route(driver).await?.1 != before_feed)
        })
        .await?;
    driver.wait_count(OPTION, 0).await?;
    ensure!(
        driver
            .find_one_by(TAKE_PLAYER_PLAY)
            .await?
            .pressed()
            .await?,
        "choosing a feed by keyboard stopped playback"
    );

    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// **The destination and feed pickers still open and choose by pointer once
/// the player is docked**, at the roughly 320px a docked window actually
/// gets rather than the width a floating one starts with --
/// `the_take_player_is_moved_resized_and_docked_like_any_window` already
/// proves the window itself docks; this is what the two pickers do once it
/// has.
#[tracing::instrument(skip_all)]
pub async fn a_docked_players_destination_and_feed_pickers_still_work(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const TITLE: &str = "[data-window='player'] .livemix-window-title";
    const LEFT_DROP: &str = ".livemix-window-dock-left .livemix-window-dock-drop-region";
    const PLAYER_IN_LEFT_DOCK: &str = ".livemix-window-dock-left [data-window='player']";
    const PLAYER_BUS: &str = "[data-test='take-player-bus']";
    const PLAYER_FEED: &str = "[data-test='take-player-feed']";
    const BUS_STRIPS: &str = "strip[data-target-type='bus']";
    const OPTION: &str = "menu [data-test='select-option']";
    const OTHER_OPTION: &str = "menu [data-test='select-option']:not(.livemix-active)";
    let feed_option =
        |choice: &str| format!("menu [data-test='select-option'][data-choice='{choice}']");

    driver.set_window_size(1600, 900).await?;
    import_take_of(driver, session, 5 * 44_100).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.raise_tab("Mixer").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_BUS).await?.click().await?;
    driver.wait_count(BUS_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    driver.raise_tab("Tracks").await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;

    // Dock it against the workspace's left edge -- the same choreography
    // `the_take_player_is_moved_resized_and_docked_like_any_window` proves
    // works for the window itself; this test is about the pickers, not
    // about docking.
    let row = driver
        .find_one_by(".livemix-workspace-row")
        .await?
        .rect()
        .await?;
    let title = driver.find_one_by(TITLE).await?;
    let from = title.rect().await?.icenter();
    let middle = (
        (row.x + row.width / 2.0) as i64,
        (row.y + row.height / 2.0) as i64,
    );
    let edge = ((row.x + 12.0) as i64, middle.1);

    title.drag_by(middle.0 - from.0, middle.1 - from.1).await?;
    driver
        .move_held(edge.0 - middle.0, edge.1 - middle.1)
        .await?;
    driver.wait_count(LEFT_DROP, 1).await?;
    driver.drop_held().await?;
    driver.wait_count(PLAYER_IN_LEFT_DOCK, 1).await?;

    driver
        .wait_until("the take player to start playing", async || {
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
        })
        .await?;
    driver.snapshot("take-player-docked-pickers").await?;

    let before_bus = player_route(driver).await?.0;
    open_player_output(driver).await?;
    driver.find_one_by(PLAYER_BUS).await?.click().await?;
    driver.wait_count(OPTION, 2).await?;
    driver.find_one_by(OTHER_OPTION).await?.click().await?;
    driver
        .wait_until("the destination reading to change", async || {
            Ok(player_route(driver).await?.0 != before_bus)
        })
        .await?;

    let before_feed = player_route(driver).await?.1;
    open_player_output(driver).await?;
    driver.find_one_by(PLAYER_FEED).await?.click().await?;
    driver.wait_count(OPTION, 4).await?;
    // Post-FX, because a fresh player already reads pre-fader and this is
    // waiting on the reading to change.
    driver
        .find_one_by(&feed_option("post-fx"))
        .await?
        .click()
        .await?;
    driver
        .wait_until("the feed reading to change", async || {
            Ok(player_route(driver).await?.1 != before_feed)
        })
        .await?;

    ensure!(
        driver
            .find_one_by(TAKE_PLAYER_PLAY)
            .await?
            .pressed()
            .await?,
        "the docked pickers stopped playback"
    );
    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// **Loading onto a destination that exists but cannot play shows busy
/// feedback at the destination picker, refuses a second click while the
/// load is still in flight, and comes back genuinely usable -- not just
/// re-enabled -- once it answers.** The desk's one bus is swapped for one
/// with no audio channels at all (`Kind::None`, the same shape a MIDI-only
/// bus has) through a second, protocol-level connection, so the very first
/// load lands there and is refused server-side rather than silently
/// accepted; there is no earlier, working destination to fall back to, so
/// this exercises recovery from failure on its own terms rather than
/// reverting to one. The open player's own poll ticker is why this is a
/// load rather than a move on an already-playing one: nothing is polling
/// yet while a load is still out, where a second delayed request racing the
/// poll ticker's own would be a different, unrelated flake. `04a44f78` is
/// the regression this is built to catch: before it, the picker's `onclick`
/// closed over `disabled` once at the player's first, still-loading render
/// and never again, so the button looked enabled once loading finished but
/// silently ignored every click after that -- reverting it locally makes
/// this fail at the very last step below, where the control is used again
/// after recovering. A destination that disappears outright rather than
/// merely refusing to host a player is a different case, covered separately
/// at `a_removed_destination_closes_the_player_instead_of_leaving_it_stuck`:
/// `Msg::Changed` closes the whole player then, rather than leaving a
/// control to recover -- and that case needs no delay to observe, so it is
/// not sharing this test's own exposure to the poll-ticker risk below.
#[tracing::instrument(skip_all)]
pub async fn loading_onto_a_silent_destination_shows_busy_feedback_blocks_a_second_click_and_recovers(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const PLAYER_BUS: &str = "[data-test='take-player-bus']";
    const OPTION: &str = "menu [data-test='select-option']";

    import_take_of(driver, session, 5 * 44_100).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    let mut service = ws::connect(format!("ws://127.0.0.1:{}/ws", session.port()))
        .format(Format::Descriptive)
        .reconnect(false)
        .build();
    let handle = service.handle().clone();
    let mut states = handle.on_broadcast::<api::State>();
    let running = tokio::spawn(async move {
        let _ = service.run().await;
    });

    let result = async {
        handle
            .wait_until_open()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;

        // The desk's own default bus, read off the resync every connection
        // gets.
        let origin = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let packet = states
                    .recv()
                    .await
                    .context("state stream closed")?
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                if let api::StateEvent::BusUpdated(event) =
                    packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))?
                {
                    return Ok::<_, anyhow::Error>(event.bus_id);
                }
            }
        })
        .await
        .context("waiting for the desk's one bus to resync")??;

        handle
            .call(api::RemoveBusRequest { bus_id: origin })
            .await?;

        // The one bus left standing has no audio channels: `player_target`'s
        // "desk's first bus" fallback lands the very first load there, and
        // `player_choices` still offers it like any other, but nothing can
        // actually be summed into it.
        handle
            .call(api::AddBusRequest {
                kind: api::Kind::None,
                midi_enabled: true,
            })
            .await?;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let packet = states
                    .recv()
                    .await
                    .context("state stream closed")?
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                if let api::StateEvent::BusUpdated(event) =
                    packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))?
                    && event.bus_id != origin
                {
                    return Ok::<_, anyhow::Error>(());
                }
            }
        })
        .await
        .context("waiting for the silent bus to sync")??;

        driver.delay_websocket_sends(1_500).await?;

        driver.raise_tab("Tracks").await?;
        driver.find_one_by(TAKE).await?.context_click().await?;
        driver.wait_count(TAKE_PLAY, 1).await?;
        driver.find_one_by(TAKE_PLAY).await?.click().await?;
        open_player_output(driver).await?;

        // Set synchronously the moment the player opens, so this is already
        // true before the (now delayed) load has even reached the wire --
        // the busy feedback is not waiting on a round trip.
        ensure!(
            !driver.find_one_by(PLAYER_BUS).await?.enabled().await?,
            "the destination picker did not open busy while its own load was \
             still out"
        );
        driver
            .wait_count("[data-test='take-player-output'][aria-busy='true']", 1)
            .await?;

        // A disabled native <button> does not dispatch click to its own
        // handler at all, so WebDriver's click command on it succeeds as a
        // no-op rather than erroring -- the proof is that nothing opens.
        let _ = driver.find_one_by(PLAYER_BUS).await?.click().await;
        ensure!(
            driver.find_all(By::Css(OPTION)).await?.is_empty(),
            "a busy destination picker still opened a menu for a second click"
        );

        driver
            .wait_until(
                "the busy feedback to clear once the load answers",
                async || Ok(driver.find_one_by(PLAYER_BUS).await?.enabled().await?),
            )
            .await?;

        driver.wait_count(TAKE_PLAYER_ERROR, 1).await?;
        ensure!(
            !driver
                .find_one_by(TAKE_PLAYER_PLAY)
                .await?
                .pressed()
                .await?,
            "a load refused for lacking audio channels still read as playing"
        );

        // Genuinely usable, not just re-enabled: the regression `04a44f78`
        // fixed left the button looking enabled while its own onclick
        // handler still ran against the disabled flag it had at its very
        // first render, so a click here did nothing at all under it.
        open_player_output(driver).await?;
        driver.find_one_by(PLAYER_BUS).await?.click().await?;
        driver.wait_count(OPTION, 1).await?;
        driver.close_menu().await?;

        Ok::<_, anyhow::Error>(())
    }
    .await;

    handle.close();
    let _ = running.await;
    result
}

/// **A destination that disappears outright, rather than merely refusing to
/// host a player, closes the whole player instead of leaving a control to
/// recover.** `Msg::Changed` reacts the moment the channel an open player is
/// actually attached to is gone -- the case the busy/recovery test above
/// does not cover, since a bus that only lacks audio channels still exists
/// and leaves a picker to try again. No delay is used here: it is not
/// needed to observe an outright removal, and the take player's own poll
/// ticker (100ms) makes a page-wide send delay unreliable once it is
/// running, as the busy/recovery test's own doc comment explains.
#[tracing::instrument(skip_all)]
pub async fn a_removed_destination_closes_the_player_instead_of_leaving_it_stuck(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    import_take_of(driver, session, 5 * 44_100).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    let mut service = ws::connect(format!("ws://127.0.0.1:{}/ws", session.port()))
        .format(Format::Descriptive)
        .reconnect(false)
        .build();
    let handle = service.handle().clone();
    let mut states = handle.on_broadcast::<api::State>();
    let running = tokio::spawn(async move {
        let _ = service.run().await;
    });

    let result = async {
        handle
            .wait_until_open()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;

        let bus_id = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let packet = states
                    .recv()
                    .await
                    .context("state stream closed")?
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                if let api::StateEvent::BusUpdated(event) =
                    packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))?
                {
                    return Ok::<_, anyhow::Error>(event.bus_id);
                }
            }
        })
        .await
        .context("waiting for the desk's one bus to resync")??;

        driver.raise_tab("Tracks").await?;
        driver.find_one_by(TAKE).await?.context_click().await?;
        driver.wait_count(TAKE_PLAY, 1).await?;
        driver.find_one_by(TAKE_PLAY).await?.click().await?;
        driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;
        driver
            .wait_until("the take player to start playing", async || {
                driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
            })
            .await?;

        handle.call(api::RemoveBusRequest { bus_id }).await?;

        driver.wait_count(PLAYER_WINDOW, 0).await?;

        Ok::<_, anyhow::Error>(())
    }
    .await;

    handle.close();
    let _ = running.await;
    result
}

/// **The feed picker shows the same busy feedback and refuses the same
/// second click while a load is in flight as the destination picker
/// does**, and comes back genuinely usable once it answers.
/// `a_players_feed_defaults_to_pre_fader_and_moves_through_every_choice`
/// already drives every choice through a running player and proves each one
/// actually lands; what it does not prove is that this control, too, goes
/// through the same disabled-while-busy gate the destination picker does --
/// `disabled={loading || pending}` names both. Delayed the same way
/// `loading_onto_a_silent_destination_shows_busy_feedback_blocks_a_second_click_and_recovers`
/// delays its own load rather than a change on an already-playing player:
/// the take player's own poll ticker only starts once loading finishes, so
/// a load in flight is the one moment a page-wide send delay is safe to use
/// on an open player -- see that test's own doc comment for what goes wrong
/// once the ticker is running underneath it. A feed choice, unlike a
/// destination, is never refused (every `Insertion` the picker offers is
/// always valid), so there is no failure case of its own to add here.
#[tracing::instrument(skip_all)]
pub async fn changing_the_players_feed_shows_busy_feedback_and_blocks_a_second_change(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const PLAYER_FEED: &str = "[data-test='take-player-feed']";
    const FEED_OPTIONS: &str = "menu [data-test='select-option']";

    import_take_of(driver, session, 5 * 44_100).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.delay_websocket_sends(1_500).await?;

    driver.raise_tab("Tracks").await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    open_player_output(driver).await?;

    // Set synchronously the moment the player opens, so this is already
    // true before the (now delayed) load has even reached the wire -- the
    // busy feedback is not waiting on a round trip.
    ensure!(
        !driver.find_one_by(PLAYER_FEED).await?.enabled().await?,
        "the feed picker did not open busy while the load was still out"
    );

    // A disabled native <button> does not dispatch click to its own handler
    // at all, so WebDriver's click command on it succeeds as a no-op rather
    // than erroring -- the proof is that nothing opens.
    let _ = driver.find_one_by(PLAYER_FEED).await?.click().await;
    ensure!(
        driver.find_all(By::Css(FEED_OPTIONS)).await?.is_empty(),
        "a busy feed picker still opened a menu for a second click while its \
         load was still in flight"
    );

    driver
        .wait_until(
            "the feed picker to become usable once the load answers",
            async || Ok(driver.find_one_by(PLAYER_FEED).await?.enabled().await?),
        )
        .await?;

    // Genuinely usable, not just re-enabled: the regression `04a44f78`
    // fixed left the button looking enabled while its own onclick handler
    // still ran against the disabled flag it had at its very first render,
    // so a click here did nothing at all under it.
    open_player_output(driver).await?;
    driver.find_one_by(PLAYER_FEED).await?.click().await?;
    driver.wait_count(FEED_OPTIONS, 4).await?;
    driver.close_menu().await?;

    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// **A recording opened from the library, while a track still uses it,
/// lands on that track's own destination -- the same one opening it from
/// the take's own menu would -- and its pickers work exactly the same way
/// from there.** `a_library_recording_plays_in_the_take_player` already
/// covers the other half of `recording_player_target`: a recording no track
/// uses any more, which falls back to the desk's first bus instead. This is
/// the case where a track still feeds it, which is where the two entry
/// paths could diverge and, going by `recording_player_target` and
/// `player_target`, should not.
#[tracing::instrument(skip_all)]
pub async fn a_library_opened_player_uses_its_takes_own_destination_and_its_pickers_still_work(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const PLAYER_BUS: &str = "[data-test='take-player-bus']";
    const PLAYER_FEED: &str = "[data-test='take-player-feed']";
    const LIBRARY_ROW: &str = "[data-test='library-row']";
    const LIBRARY_PLAY: &str = "[data-test='library-play']";
    const BUS_STRIPS: &str = "strip[data-target-type='bus']";
    const OPTION: &str = "menu [data-test='select-option']";
    const OTHER_OPTION: &str = "menu [data-test='select-option']:not(.livemix-active)";
    let feed_option =
        |choice: &str| format!("menu [data-test='select-option'][data-choice='{choice}']");

    import_take_of(driver, session, 5 * 44_100).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.raise_tab("Mixer").await?;
    driver.find_one_by(EDIT).await?.click().await?;
    driver.find_one_by(ADD_BUS).await?.click().await?;
    driver.wait_count(BUS_STRIPS, 2).await?;
    driver.find_one_by(EDIT).await?.click().await?;

    // The take entry path's own destination, read once and closed, while
    // the lane still stands -- this is what the library entry below ought
    // to agree with.
    driver.raise_tab("Tracks").await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;
    let take_default = player_route(driver).await?.0;
    close_player(driver).await?;

    // The same recording, played from the library instead -- the lane is
    // left standing, unlike `a_library_recording_plays_in_the_take_player`,
    // which removes it first to reach the "no track uses it" fallback.
    driver.open_window("toolbar-library").await?;
    driver.wait_count(LIBRARY_ROW, 1).await?;
    driver.press_nth(LIBRARY_PLAY, 0).await?;
    driver.wait_count(TAKE_PLAYER_OUTPUT, 1).await?;
    driver
        .wait_until("the library entry to start playing", async || {
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
        })
        .await?;

    let library_default = player_route(driver).await?.0;
    ensure!(
        library_default == take_default,
        "opening the same recording from the library landed on a different \
         destination than opening it from its own take: take entry read \
         {take_default:?}, library entry read {library_default:?}"
    );

    let before_bus = library_default;
    open_player_output(driver).await?;
    driver.find_one_by(PLAYER_BUS).await?.click().await?;
    driver.wait_count(OPTION, 2).await?;
    driver.find_one_by(OTHER_OPTION).await?.click().await?;
    driver
        .wait_until("the destination reading to change", async || {
            Ok(player_route(driver).await?.0 != before_bus)
        })
        .await?;

    let before_feed = player_route(driver).await?.1;
    open_player_output(driver).await?;
    driver.find_one_by(PLAYER_FEED).await?.click().await?;
    driver.wait_count(OPTION, 4).await?;
    // Post-FX, because a fresh player already reads pre-fader and this is
    // waiting on the reading to change.
    driver
        .find_one_by(&feed_option("post-fx"))
        .await?
        .click()
        .await?;
    driver
        .wait_until("the feed reading to change", async || {
            Ok(player_route(driver).await?.1 != before_feed)
        })
        .await?;

    ensure!(
        driver
            .find_one_by(TAKE_PLAYER_PLAY)
            .await?
            .pressed()
            .await?,
        "moving a library-opened player's destination or feed stopped playback"
    );
    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}

/// **A load whose one destination disappears while it is still in flight
/// closes the player rather than leaving it stuck, and a second tab opened
/// afterwards agrees there is nothing there either.** Deferred here from
/// `24fad50f` rather than left homeless, per the note on this card: the
/// destination is removed the same deterministic way the second half of
/// `loading_onto_a_silent_destination_shows_busy_feedback_blocks_a_second_click_and_recovers`
/// removes the one it is standing on -- a second, protocol-level connection,
/// while the browser's own request is delayed -- except here it is the very
/// first load that answers to a target already gone, not a move away from
/// one still standing, and `Msg::Changed` reacts to the target vanishing on
/// its own rather than waiting on the load's own response to say so. The
/// stale-response race that same card deferred does not need an in-browser
/// demonstration: the server-side guard is
/// `crates/livemix/src/tracks/player.rs`'s revision check, already covered
/// by a livemix unit test.
#[tracing::instrument(skip_all)]
pub async fn a_failed_load_reads_the_same_empty_player_in_a_second_tab(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const PLAYER_BUS: &str = "[data-test='take-player-bus']";

    import_take_of(driver, session, 5 * 44_100).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    let mut service = ws::connect(format!("ws://127.0.0.1:{}/ws", session.port()))
        .format(Format::Descriptive)
        .reconnect(false)
        .build();
    let handle = service.handle().clone();
    let mut states = handle.on_broadcast::<api::State>();
    let running = tokio::spawn(async move {
        let _ = service.run().await;
    });

    let result = async {
        handle
            .wait_until_open()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;

        let bus_id = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let packet = states
                    .recv()
                    .await
                    .context("state stream closed")?
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                if let api::StateEvent::BusUpdated(event) =
                    packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))?
                {
                    return Ok::<_, anyhow::Error>(event.bus_id);
                }
            }
        })
        .await
        .context("waiting for the desk's one bus to resync")??;

        driver.delay_websocket_sends(3_000).await?;

        driver.raise_tab("Tracks").await?;
        driver.find_one_by(TAKE).await?.context_click().await?;
        driver.wait_count(TAKE_PLAY, 1).await?;
        driver.find_one_by(TAKE_PLAY).await?.click().await?;

        driver
            .wait_count(
                "[data-test='take-player-play'][disabled][aria-busy='true'] .livemix-action-spinner",
                1,
            )
            .await?;

        handle.call(api::RemoveBusRequest { bus_id }).await?;

        driver.wait_count(PLAYER_WINDOW, 0).await?;

        driver
            .in_new_tab("tracks", async || {
                ensure!(
                    driver.find_all(By::Css(PLAYER_WINDOW)).await?.is_empty(),
                    "a second tab still showed a player window for a load \
                     that answered to a destination already gone"
                );
                ensure!(
                    driver.find_all(By::Css(PLAYER_BUS)).await?.is_empty(),
                    "a second tab still offered a destination for a player \
                     that never loaded"
                );
                Ok(())
            })
            .await?;

        ensure!(driver.error_seen().await?.is_none());

        Ok(())
    }
    .await;

    handle.close();
    let _ = running.await;
    result
}

/// **A take that simply runs out reads the same way in a second tab as the
/// first: stopped at its own last frame, not as an error.** Deferred here
/// from `24fad50f` alongside the failed-load case above --
/// `a_live_take_player_follows_recording_and_stops_at_its_final_frame`
/// already proves this for a take still being recorded; this is the same
/// invariant for a finished one, watched from two tabs rather than one.
#[tracing::instrument(skip_all)]
pub async fn two_tabs_agree_when_a_take_reaches_its_end(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const RECORDING: &str = "[data-test='take-player-recording']";
    const TAKE_RATE: u32 = 48_000;

    // Long enough that opening a second tab and loading the dev wasm bundle
    // under CI load cannot outrun the take before the second tab checks that
    // playback is running; once it has seen playback running, it seeks near
    // the end so the test still finishes quickly.
    ensure_take_plays(TAKE_RATE)?;
    import_take_at(driver, session, TAKE_RATE, TAKE_RATE * 15).await?;
    driver
        .wait_count(&format!("{TAKE}.livemix-recording"), 0)
        .await?;

    driver.raise_tab("Tracks").await?;
    driver.find_one_by(TAKE).await?.context_click().await?;
    driver.wait_count(TAKE_PLAY, 1).await?;
    driver.find_one_by(TAKE_PLAY).await?.click().await?;
    driver.wait_count(TAKE_PLAYER_PLAY, 1).await?;
    driver
        .wait_until("the take player to start playing", async || {
            driver.find_one_by(TAKE_PLAYER_PLAY).await?.pressed().await
        })
        .await?;

    let loaded_file = driver.find_one_by(RECORDING).await?.attr("value").await?;

    driver
        .in_new_tab("player", async || {
            ensure!(
                driver.find_one_by(RECORDING).await?.attr("value").await? == loaded_file,
                "the second tab loaded a different recording than the first"
            );
            ensure!(
                driver
                    .find_one_by(TAKE_PLAYER_PLAY)
                    .await?
                    .pressed()
                    .await?,
                "the second tab did not see playback running"
            );

            driver.wait_count(TAKE_PLAYER_WAVE_DRAWN, 1).await?;
            let waveform = driver.find_one_by(TAKE_PLAYER_WAVEFORM).await?;
            let width = waveform.rect().await?.width;
            waveform.click_by((width * 0.4) as i64, 0).await?;

            driver
                .wait_until_within(
                    std::time::Duration::from_secs(8),
                    "the second tab to see the take stop at its own end",
                    async || {
                        Ok(!driver
                            .find_one_by(TAKE_PLAYER_PLAY)
                            .await?
                            .pressed()
                            .await?)
                    },
                )
                .await?;

            let text = driver
                .find_one_by(TAKE_PLAYER_POSITION)
                .await?
                .text()
                .await?;
            let (elapsed, duration) = parse_position(&text)?;
            ensure!(
                (elapsed - duration).abs() < 0.05,
                "the second tab's clock did not settle at the take's own end: \
                 {elapsed} of {duration}"
            );
            ensure!(
                driver
                    .find_all(By::Css(TAKE_PLAYER_ERROR))
                    .await?
                    .is_empty(),
                "a take that simply ran out read as an error"
            );

            Ok(())
        })
        .await?;

    driver
        .wait_until(
            "the first tab to see the take stop at its own end",
            async || {
                Ok(!driver
                    .find_one_by(TAKE_PLAYER_PLAY)
                    .await?
                    .pressed()
                    .await?)
            },
        )
        .await?;
    let text = driver
        .find_one_by(TAKE_PLAYER_POSITION)
        .await?
        .text()
        .await?;
    let (elapsed, duration) = parse_position(&text)?;
    ensure!(
        (elapsed - duration).abs() < 0.05,
        "the first tab's clock did not settle at the take's own end: {elapsed} of {duration}"
    );

    ensure!(driver.error_seen().await?.is_none());

    close_player(driver).await?;

    Ok(())
}
