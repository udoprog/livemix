use super::*;
use musli_web::api::Format;
use musli_web::tungstenite029::prelude::*;

/// A mono, 16-bit WAV that is silent throughout except one short, loud burst
/// starting at `burst_at` and lasting `burst_frames` -- built the same way
/// `peaks_verification`'s own fixture is, since this test needs its own
/// recognisable transient at a chosen frame rather than whatever
/// `Session::write_wav`'s ramp happens to hold at that point.
fn silence_with_a_burst(rate: u32, frames: u32, burst_at: u32, burst_frames: u32) -> Vec<u8> {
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
        let sample: i16 = if (burst_at..burst_at + burst_frames).contains(&frame) {
            if frame % 2 == 0 { 26_214 } else { -26_214 }
        } else {
            0
        };
        wav.extend_from_slice(&sample.to_le_bytes());
    }

    wav
}

/// **The recording branch's own reading path, watched live rather than
/// reasoned about.** Every earlier attempt at this card's bug drove one real
/// layer against one simulated one -- a real `PeakWriter` answering a real
/// handler, or the real client `absorb` path against a hand-built response.
/// Nobody had recorded into a running desk and watched the lane. This drives
/// audio through the real internal mixer while a track is actually recording
/// it, and checks two things no simulation could: that the drawn waveform
/// keeps growing as the take grows, and that what it draws sits where the
/// audio that produced it actually was -- a recognisable burst fed in at a
/// known moment, found again at that same recording frame in the live lane,
/// not merely somewhere in it.
///
/// Crossing this card's live decimation boundary (`LIVE_MAX_BUCKETS *
/// PEAK_BUCKET` = 33,554,432 frames) needs about 700 seconds of continuous
/// real-time recording under `internal_audio`'s fixed, wall-clock-paced
/// 48 kHz -- there is no test-only override and no way to run it faster than
/// real time. That is longer than any one run in this suite is meant to hold
/// the project-wide e2e lock, so this proves the two properties above on a
/// take the suite can actually afford, short of that boundary.
pub async fn a_live_recording_lane_grows_and_stays_aligned_with_its_audio(
    driver: &mut TestDriver,
    session: &mut Session,
) -> Result<()> {
    const RATE: u32 = 48_000;
    const SOURCE_FRAMES: u32 = RATE * 4;
    const BURST_AT: u32 = RATE * 2;
    const BURST_FRAMES: u32 = RATE / 20;
    // How far the recording's own last-known reported length may lag the true
    // recording-frame the burst arrived at before a mismatch counts as a real
    // misalignment rather than ordinary scheduling jitter: the recorder
    // publishes growth roughly every 250ms, so `heard_at` below can be stale
    // by close to that. A whole second of slack, matching this codebase's own
    // convention for a live read against a moving recording head (see
    // `take_player.rs`'s "Live lag exceeded one second"), is nowhere near what
    // a coordinate-space bug -- a whole-take offset, or timeline position
    // confused with recording frame -- would actually produce.
    const ALIGNMENT_TOLERANCE: u64 = RATE as u64;

    driver.wait_page("page-mix").await?;
    // Zoomed to 5 seconds -- this take's own `MIN_SPAN` -- so every visible
    // column is exactly one `PEAK_BUCKET` (64 frames) wide rather than a
    // group of them, and the drawn frame this test reads back is not further
    // rounded by the view's own zoom.
    driver.set_local_storage("tracks-view", "5 0").await?;
    one_lane(driver).await?;

    let source = session.write_wav("burst-source.wav", RATE, 0)?;
    std::fs::write(
        &source,
        silence_with_a_burst(RATE, SOURCE_FRAMES, BURST_AT, BURST_FRAMES),
    )?;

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
        .send_keys(&source.display().to_string())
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
            .request()
            .body(api::AddBusRequest {
                kind: api::Kind::Stereo,
                midi_enabled: false,
            })
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;

        let mut bus = None;
        let mut source_file = None;
        let mut imported_track = None;
        // A near-instant control-plane round trip on an idle box, but this
        // second connection and the desk it is talking to both still need a
        // CPU timeslice to get it -- and the e2e lock only serialises
        // browser runs against each other, not against the `cargo build`s a
        // few other worktrees may be doing at the same time. 15s matches
        // this harness's own `LOAD_TIMEOUT` for "the first look at a page",
        // the other place a fixed budget has to survive that same
        // contention rather than genuine, bounded audio-pipeline work.
        tokio::time::timeout(std::time::Duration::from_secs(15), async {
            while bus.is_none() || source_file.is_none() || imported_track.is_none() {
                let packet = states
                    .recv()
                    .await
                    .context("state stream closed")?
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                match packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))? {
                    api::StateEvent::BusUpdated(event) => bus = Some(event.bus_id),
                    api::StateEvent::RecordingUpdated(event) => source_file = Some(event.file),
                    api::StateEvent::TrackUpdated(event) => imported_track = Some(event.track_id),
                    _ => {}
                }
            }
            Ok::<_, anyhow::Error>(())
        })
        .await??;
        let bus_id = bus.context("bus")?;
        let source_file = source_file.context("imported file")?;

        let packet = handle
            .request()
            .body(api::LoadTakePlayerRequest {
                target: api::TrackTarget::Bus { id: bus_id },
                path: source_file.clone(),
                // Pre-fader, because this test proves that something capturing
                // the bus hears the player: a capture at a stage runs before any
                // injection made at that same stage, so the default Post-FX would
                // land downstream of every capture in the chain.
                insertion: api::Insertion::PreFader,
            })
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let loaded = packet
            .decode_response()
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        ensure!(loaded.error.is_none(), "load failed: {:?}", loaded.error);
        let loaded = loaded.player.context("loaded player")?;
        ensure!(
            !loaded.playing && loaded.position == 0 && loaded.frames == SOURCE_FRAMES as u64,
            "source take player did not load the fixture as written"
        );
        let packet = handle
            .request()
            .body(api::ControlTakePlayerRequest {
                target: api::TrackTarget::Bus { id: bus_id },
                command: api::TakePlayerCommand::Play,
                revision: 0,
            })
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let played = packet
            .decode_response()
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        ensure!(
            played.error.is_none(),
            "source play failed: {:?}",
            played.error
        );

        // Disarm the lane the fixture was imported onto, then give the source
        // bus's own post-fader output a fresh recording track -- so the
        // recording under test captures the take player's playback, and
        // nothing else is recording alongside it to confuse `.recording`. The
        // source is already playing before the destination is armed, the same
        // order `take_player.rs`'s own live test proves out -- this test's
        // alignment check is anchored empirically, against when the burst is
        // actually heard, rather than against when either command happened to
        // be scheduled, so this ordering costs it nothing.
        handle
            .request()
            .body(api::SetTrackArmRequest {
                track_id: imported_track.context("imported track")?,
                armed: false,
            })
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        handle
            .request()
            .body(api::AddTrackRequest {
                target: Some(api::TrackTarget::Bus { id: bus_id }),
                insertion: api::Insertion::PostFader,
            })
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        handle
            .request()
            .body(api::SetStripRecordRequest {
                target: api::TrackTarget::Bus { id: bus_id },
                record: true,
            })
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;

        for command in [api::TransportCommand::Record, api::TransportCommand::Play] {
            handle
                .request()
                .body(api::SetTransportRequest { command })
                .send()
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
        }

        // Identify the destination purely by the new track this test itself
        // added -- not by a `.recording` class (the imported lane's own
        // strip is still armed from `one_lane`, and Transport Record starts
        // it recording too) and not by comparing file names (a second,
        // unrelated recording on that other lane would also get a file that
        // differs from the source's). The new track's own id, then the
        // snippet and recording it owns, is unambiguous.
        //
        // A track tapping a bus post-fader captures both signals it might
        // carry, so it owns TWO snippets here -- one audio, one MIDI -- each
        // growing on its own schedule. `SnippetUpdated` alone cannot tell
        // them apart (it names a snippet and a recording, never a signal), so
        // a recording is only adopted as the destination once a
        // `RecordingUpdated` for it is seen reporting `Signal::Audio`; until
        // then, a snippet naming it is remembered but not trusted, so a MIDI
        // snippet arriving in between can never bump the real one out.
        let mut checkpoints = Vec::new();
        let mut heard_at = None::<u64>;
        let mut last_frames = 0u64;
        let mut loud_streak = 0u32;
        let mut new_track = None::<api::TrackId>;
        let mut destination_recording = None::<api::RecordingId>;
        let mut destination_snippet = None::<api::SnippetId>;
        let mut snippet_of_recording = std::collections::HashMap::<api::RecordingId, api::SnippetId>::new();
        tokio::time::timeout(std::time::Duration::from_secs(20), async {
            loop {
                tokio::select! {
                    packet = samples.recv() => {
                        let packet = packet
                            .context("sample stream closed")?
                            .map_err(|e| anyhow::anyhow!("{e}"))?;
                        let frame = packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))?;
                        let loud = frame.samples.iter().any(|(target, meter)| {
                            *target == api::SampleTarget::Bus { id: bus_id } && meter.peak() > 0.5
                        });
                        // Debounced, and only once the destination has
                        // actually started publishing growth: a single
                        // stray sample around when routing is first patched
                        // in is not the burst, which does not arrive until
                        // two seconds into a source that is silent before
                        // it.
                        loud_streak = if loud { loud_streak + 1 } else { 0 };
                        if loud_streak >= 2 && heard_at.is_none() && !checkpoints.is_empty() {
                            heard_at = Some(last_frames);
                        }
                    }
                    packet = states.recv() => {
                        let packet = packet
                            .context("state stream closed")?
                            .map_err(|e| anyhow::anyhow!("{e}"))?;
                        match packet.decode_event().map_err(|e| anyhow::anyhow!("{e}"))? {
                            api::StateEvent::TrackUpdated(event)
                                if Some(event.track_id) != imported_track && new_track.is_none() =>
                            {
                                new_track = Some(event.track_id);
                            }
                            api::StateEvent::SnippetUpdated(event)
                                if Some(event.track_id) == new_track =>
                            {
                                if let Some(part) = event.parts.first() {
                                    snippet_of_recording.insert(part.recording_id, event.snippet_id);
                                }
                            }
                            api::StateEvent::RecordingUpdated(event)
                                if destination_recording.is_none()
                                    && event.signal == api::Signal::Audio
                                    && snippet_of_recording.contains_key(&event.recording_id) =>
                            {
                                destination_recording = Some(event.recording_id);
                                destination_snippet = snippet_of_recording.get(&event.recording_id).copied();
                                last_frames = event.frames;
                                checkpoints.push(event.frames);
                            }
                            api::StateEvent::RecordingUpdated(event)
                                if Some(event.recording_id) == destination_recording =>
                            {
                                last_frames = event.frames;
                                checkpoints.push(event.frames);
                            }
                            _ => {}
                        }
                    }
                }
                if let Some(heard) = heard_at {
                    if last_frames >= heard + u64::from(BURST_FRAMES) + u64::from(RATE) {
                        break;
                    }
                }
            }
            Ok::<_, anyhow::Error>(())
        })
        .await
        .with_context(|| {
            format!(
                "waiting for the destination recording to grow past the burst: \
                 heard_at={heard_at:?}, last_frames={last_frames}, \
                 checkpoints seen={}, new_track={new_track:?}, \
                 destination_snippet={destination_snippet:?}",
                checkpoints.len()
            )
        })??;

        let heard_at = heard_at.context("the burst was never heard on the recorded bus")?;
        let destination_snippet = destination_snippet.context("destination snippet")?;
        let destination_selector = format!("{TAKE}[data-snippet='{destination_snippet}']");
        ensure!(
            checkpoints.len() >= 3,
            "too few growth updates to say the recording kept growing: {}",
            checkpoints.len()
        );
        ensure!(
            checkpoints.windows(2).all(|pair| pair[1] >= pair[0]),
            "the recording's reported length went backwards: {checkpoints:?}"
        );
        ensure!(
            *checkpoints.last().unwrap() >= *checkpoints.first().unwrap() + u64::from(RATE),
            "the recording did not keep growing while it ran: {checkpoints:?}"
        );

        // The client's own drawn length, not just the server's own report of
        // it -- this is "the drawn waveform keeps growing" from the side that
        // actually matters to somebody watching the lane. The transport is
        // still running, so a further second of real recording is still
        // ahead of the destination take right now.
        driver
            .wait_until(
                "the recording lane's own drawn length to catch up with the server",
                async || {
                    let len: u64 = driver
                        .find_one_by(&destination_selector)
                        .await?
                        .attr("data-len")
                        .await?
                        .parse()?;
                    Ok(len + u64::from(RATE) >= last_frames)
                },
            )
            .await?;
        let len_at_start: u64 = driver
            .find_one_by(&destination_selector)
            .await?
            .attr("data-len")
            .await?
            .parse()?;
        driver
            .wait_until(
                "the recording lane's own drawn length to keep growing",
                async || {
                    let len: u64 = driver
                        .find_one_by(&destination_selector)
                        .await?
                        .attr("data-len")
                        .await?
                        .parse()?;
                    Ok(len >= len_at_start + u64::from(RATE))
                },
            )
            .await?;

        // The destination bus is stereo, so its waveform draws two bands
        // stacked in one canvas -- both are read, since which of them carries
        // the mono source's burst depends on panning this test does not
        // control. Each channel's own band sits at a different vertical
        // middle (see `Waveform::view`'s `band`/`middle`), so the neutral
        // fraction for a given sampled row is computed from which band it
        // falls in rather than assumed to be the whole canvas's own midline.
        // `data-visible-start`/`data-visible-end` give the recording-frame
        // range the canvas's x axis spans, converting a sampled column's x
        // fraction back to the frame it was drawn at.
        let destination = driver.find_one_by(&destination_selector).await?;
        let canvas = destination.find_one_by(".tracks-wave").await?;
        let start: u64 = canvas.attr("data-visible-start").await?.parse()?;
        let end: u64 = canvas.attr("data-visible-end").await?.parse()?;
        ensure!(end > start, "invalid waveform visible range {start}..{end}");
        let span = (end - start) as f64;
        let channels: f64 = canvas
            .attr("data-peak-channels")
            .await?
            .parse::<f64>()
            .unwrap_or(1.0)
            .max(1.0);

        let columns = driver.canvas_columns(&canvas, 512).await?;
        let mut peak_frame = None;
        let mut peak_deviation = 0.0f64;
        for (x, top, bottom) in columns {
            if top < 0.0 {
                continue;
            }
            let frame = start + (x * span) as u64;
            // Which channel band a drawn row falls in, and that band's own
            // neutral (silent) fraction -- both derived the same way
            // `Waveform::view` derives `band`/`middle` when it draws.
            for edge in [top, bottom] {
                let channel = (edge * channels).floor().min(channels - 1.0);
                let middle = (channel + 0.5) / channels;
                let deviation = (edge - middle).abs();
                if deviation > peak_deviation {
                    peak_deviation = deviation;
                    peak_frame = Some(frame);
                }
            }
        }
        let peak_frame = peak_frame.context("no waveform columns drawn")?;
        ensure!(
            peak_deviation > 0.10,
            "the drawn lane never rose above its near-silent baseline: \
             largest deviation from silence was {peak_deviation}"
        );
        ensure!(
            peak_frame.abs_diff(heard_at) <= ALIGNMENT_TOLERANCE,
            "the drawn burst landed at recording frame {peak_frame}, not within \
             {ALIGNMENT_TOLERANCE} frames of {heard_at}, where it was actually \
             heard entering the recording"
        );

        handle
            .request()
            .body(api::SetTransportRequest {
                command: api::TransportCommand::Stop,
            })
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        ensure!(driver.error_seen().await?.is_none());
        Ok(())
    }
    .await;
    handle.close();
    let _ = running.await;
    result
}
