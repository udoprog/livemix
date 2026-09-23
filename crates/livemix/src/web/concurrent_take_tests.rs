use std::sync::Arc;

use anyhow::Result;
use api::{Insertion, Kind, TakePlayerCommand, TrackTarget};

use crate::audio::control::{TrackScratch, refresh_tracks};
use crate::config::Config;
use crate::mixer::testing::Rig;
use crate::shared::Shared;
use crate::tracks::{Store, player::Player};

const RATE: u32 = 48_000;
const BLOCK: usize = 128;
// The real disk worker runs every 250 ms. Round up to whole audio blocks.
const BATCH: usize = 94;
const CYCLES: usize = 12 * BATCH + 1;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Monitor {
    Off,
    Continuous,
    Paused,
}

struct Recorded {
    flushes: Vec<Vec<u8>>,
    finalized: Vec<u8>,
}

fn signal(frame: usize) -> [f32; 2] {
    // Unique, exactly representable samples expose omitted, repeated or swapped
    // frames without a tolerance that could conceal one sample's damage.
    let value = (frame + 1) as f32 / 1_048_576.0;
    [value, -value * 2.0]
}

/// Real mixer capture, Store's blocking disk work, the request loader, buffered
/// reader and bus output. Explicit worker intervals make the control recording
/// have exactly the same source frames as both monitored recordings.
async fn record(mode: Monitor) -> Result<Recorded> {
    let directory = tempfile::tempdir()?;
    let config = Config::new();
    let source = *config.buses.keys().next().expect("source bus");
    let shared = Shared::for_fixture(
        &config,
        std::sync::Arc::new(crate::storage::Disk),
        directory.path().join("peaks"),
    )?;
    let state = shared.shared();
    state.set_tracks_directory(directory.path().to_owned());
    state.set_graph_rate(RATE);
    state.add_bus(Kind::Stereo, false);
    let monitor = *state
        .buses()
        .lock()
        .keys()
        .find(|id| !config.buses.contains_key(id))
        .expect("monitor bus");
    let track = state
        .add_track(Some(TrackTarget::Bus { id: source }), Insertion::PostFader)
        .expect("capture lane");
    state.set_track_capture(track, api::TrackCapture::Audio);
    state.set_track_arm(track, true);

    let mut rig = Rig::builder()
        .rate(RATE)
        .duration(BLOCK)
        .input(Kind::Stereo)
        .bus(Kind::Stereo)
        .bus(Kind::Stereo)
        .output(Kind::Stereo)
        .route(0, 0)
        .send(1, 0)
        .build();
    rig.mixer.to_bus.clear();
    for (slot, id) in [source, monitor].into_iter().enumerate() {
        rig.mixer.buses[slot].id = id;
        rig.mixer.to_bus.insert(id, crate::mixer::BusId(slot));
    }
    rig.mixer.tape = Some(state.transport().clone());
    rig.mixer.graph_rate = RATE;
    let client = shared.notify_client();
    refresh_tracks(
        &mut TrackScratch::default(),
        &mut rig.mixer,
        &client,
        |_| None,
    );
    rig.mixer.refresh_feeds();
    state.transport().set_running(true, true);
    let mut store = Store::new(shared.clone());
    store.begin().await?;
    let (snippet_id, recording_id) = {
        let tracks = state.tracks().lock();
        let snippet = tracks[&track]
            .snippets
            .values()
            .next()
            .expect("active take");
        assert!(snippet.recording);
        (snippet.id, snippet.parts[0].recording_id)
    };
    let path = directory
        .path()
        .join(&state.recordings().lock()[&recording_id].file);
    let player: Option<Arc<Player>> = if mode == Monitor::Off {
        None
    } else {
        super::load_take_player(
            &state,
            &api::LoadTakePlayerRequest {
                target: api::TrackTarget::Bus { id: monitor },
                path: path.display().to_string(),
                insertion: api::Insertion::PostFaderEffects,
            },
        )
        .await?;
        let player = state.buses().lock()[&monitor]
            .take_player
            .clone()
            .expect("player");
        assert_eq!(player.state(RATE, 0).position, 0, "hear the entire take");
        rig.mixer.buses[1].take_player = Some(player.attach());
        rig.mixer.refresh_feeds();
        state.control_take_player(
            api::TrackTarget::Bus { id: monitor },
            TakePlayerCommand::Play,
            0,
        )?;
        Some(player)
    };

    let mut heard = Vec::new();
    let mut flushes = Vec::new();
    let mut max_lag = 0;
    let mut min_lag = u64::MAX;
    let mut pauses = 0;
    for cycle in 0..CYCLES {
        if mode == Monitor::Paused {
            match cycle % BATCH {
                20 => {
                    state.control_take_player(
                        api::TrackTarget::Bus { id: monitor },
                        TakePlayerCommand::Stop,
                        0,
                    )?;
                    pauses += 1;
                }
                23 => state.control_take_player(
                    api::TrackTarget::Bus { id: monitor },
                    TakePlayerCommand::Play,
                    0,
                )?,
                _ => {}
            }
        }
        for channel in 0..2 {
            let input: Vec<_> = (0..BLOCK)
                .map(|at| signal(cycle * BLOCK + at)[channel])
                .collect();
            rig.transport.feed(rig.input_port(0, channel), 0, &input);
        }
        let before = player.as_ref().map(|p| p.state(RATE, 0));
        rig.cycle()?;
        if let (Some(player), Some(before)) = (&player, before) {
            let should_play = mode != Monitor::Paused || !(20..23).contains(&(cycle % BATCH));
            assert_eq!(before.playing, should_play, "playback command was ignored");
            let after = player.state(RATE, 0);
            assert_eq!(after.playing, before.playing, "active recording is not EOF");
            collect(&rig, before.position, &after, &mut heard);
            if !before.playing {
                assert_eq!(after.position, before.position, "Stop must hold position");
            }
            if after.position > 0 {
                let head = state.recordings().lock()[&recording_id].frames;
                let lag = head
                    .checked_sub(after.position)
                    .expect("player passed write head");
                min_lag = min_lag.min(lag);
                max_lag = max_lag.max(lag);
            }
        }
        if (cycle + 1) % BATCH == 0 {
            store.work().await?;
            assert!(state.tracks().lock()[&track].snippets[&snippet_id].recording);
            assert_eq!(
                state.recordings().lock()[&recording_id].frames,
                ((cycle + 1) * BLOCK) as u64
            );
            flushes.push(std::fs::read(&path)?);
        }
    }

    // Leave the last block in capture's ring. Stopping must drain it and patch
    // the final WAV header before the player can declare EOF.
    state.transport().set_running(false, false);
    store.work().await?;
    let frames = (CYCLES * BLOCK) as u64;
    let snippet = state.tracks().lock()[&track].snippets[&snippet_id].clone();
    assert!(!snippet.recording);
    assert_eq!(snippet.len(), frames);
    assert_eq!(state.recordings().lock()[&recording_id].frames, frames);
    let finalized = std::fs::read(&path)?;
    assert_eq!(
        u32::from_le_bytes(finalized[4..8].try_into()?) as usize + 8,
        finalized.len()
    );
    let mut reader = crate::tracks::wav::Reader::open(&path)?;
    assert_eq!(reader.duration(), frames);
    assert_eq!(reader.spec().channels, 2);
    assert_eq!(reader.spec().sample_rate, RATE);
    let samples: Vec<f32> = reader.samples().collect::<std::result::Result<_, _>>()?;
    let expected: Vec<_> = (0..frames as usize).flat_map(signal).collect();
    assert_eq!(
        samples, expected,
        "capture omitted or changed a source sample"
    );

    if let Some(player) = player {
        for _ in 0..CYCLES + BATCH {
            let before = player.state(RATE, 0);
            if !before.playing {
                break;
            }
            rig.cycle()?;
            collect(&rig, before.position, &player.state(RATE, 0), &mut heard);
            store.work().await?;
        }
        let final_state = player.state(RATE, 0);
        assert!(!final_state.playing, "player never reached finalized EOF");
        assert_eq!((final_state.position, final_state.frames), (frames, frames));
        assert_eq!(
            heard, expected,
            "bus output omitted, repeated or changed a recorded frame"
        );
        assert_eq!(
            std::fs::read(&path)?,
            finalized,
            "draining playback changed the WAV"
        );
        assert!(max_lag <= (BATCH * BLOCK + pauses * 3 * BLOCK) as u64);
        assert!(min_lag < u64::MAX);
        if mode == Monitor::Paused {
            assert_eq!(pauses, 12);
        }
        println!(
            "{mode:?}: {frames} stereo frames exact; {pauses} stop/resume cycles; published write-head lag {min_lag}..{max_lag} frames ({:.3}..{:.3} ms)",
            min_lag as f64 * 1000.0 / f64::from(RATE),
            max_lag as f64 * 1000.0 / f64::from(RATE),
        );
    }
    Ok(Recorded { flushes, finalized })
}

fn collect(rig: &Rig, before: u64, after: &api::TakePlayerState, heard: &mut Vec<f32>) {
    let delivered = (after.position - before) as usize;
    assert!(delivered <= BLOCK);
    for at in 0..BLOCK {
        let actual = [rig.published(0, 0)[at], rig.published(0, 1)[at]];
        if at < delivered {
            assert_eq!(
                actual,
                signal(before as usize + at),
                "wrong frame at bus output"
            );
            heard.extend(actual);
        } else {
            assert_eq!(
                actual,
                [0.0, 0.0],
                "a stopped or starved player emitted stale samples"
            );
        }
    }
}

#[tokio::test]
async fn concurrent_take_playback_preserves_every_recorded_and_emitted_frame() -> Result<()> {
    let control = record(Monitor::Off).await?;
    for mode in [Monitor::Continuous, Monitor::Paused] {
        let monitored = record(mode).await?;
        assert_eq!(monitored.flushes.len(), 12);
        assert_eq!(
            monitored.flushes, control.flushes,
            "monitoring changed an in-progress WAV"
        );
        assert_eq!(
            monitored.finalized, control.finalized,
            "monitoring changed the finalized WAV"
        );
    }
    Ok(())
}
