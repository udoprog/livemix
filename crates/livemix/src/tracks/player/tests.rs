use super::*;
use crate::mixer::testing::{Rig, Target};
use crate::storage::Memory;
use crate::tracks::wav;
use api::{Kind, TakePlayerCommand as Command};

fn wav(memory: &Memory, path: &Path, channels: u16, samples: &[f32]) {
    let mut writer = wav::Writer::new(
        memory.create(path).unwrap(),
        wav::WavSpec {
            channels,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: wav::SampleFormat::Float,
        },
    )
    .unwrap();
    for &sample in samples {
        writer.write_sample(sample).unwrap();
    }
    writer.finalize().unwrap();
}

fn loaded(samples: &[f32], channels: u16) -> Arc<Player> {
    let memory = Memory::new();
    let path = Path::new("/takes/player.wav");
    wav(&memory, path, channels, samples);
    Player::load(&memory, path).unwrap()
}

fn render(playback: &mut Playback, rate: u32) -> Vec<f32> {
    let mut scratch = Scratch::preallocated();
    scratch.begin(1, 4);
    playback.inject_scratch(&mut scratch, rate, 4);
    scratch.channels[0].clone()
}

#[test]
fn completed_take_player_stops_resumes_restarts_and_finishes_partial_blocks() {
    let samples: Vec<_> = (1..=10).map(|n| n as f32 / 16.0).collect();
    let player = loaded(&samples, 1);
    let mut playback = player.attach();
    assert_eq!(render(&mut playback, 48_000), [0.0; 4]);
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 48_000), samples[..4]);
    player.command(Command::Stop);
    assert_eq!(render(&mut playback, 48_000), [0.0; 4]);
    assert_eq!(player.state(48_000).position, 4);
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 48_000), samples[4..8]);
    player.command(Command::Restart);
    assert_eq!(render(&mut playback, 48_000), samples[..4]);
    assert_eq!(render(&mut playback, 48_000), samples[4..8]);
    assert_eq!(
        render(&mut playback, 48_000),
        [samples[8], samples[9], 0.0, 0.0]
    );
    assert!(!player.state(48_000).playing);
    assert_eq!(player.state(48_000).position, 10);
    assert_eq!(render(&mut playback, 48_000), [0.0; 4]);
    // A fresh backend must retain the EOF and Play must start the take again.
    let mut playback = player.attach();
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 48_000), samples[..4]);
    player.command(Command::Restart);
    player.command(Command::Stop);
    assert_eq!(render(&mut playback, 48_000), [0.0; 4]);
    assert_eq!(player.state(48_000).position, 0);
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 48_000), samples[..4]);
}

#[test]
fn seek_moves_the_cursor_on_the_next_inject_without_touching_play_state() {
    let samples: Vec<_> = (1..=10).map(|n| n as f32 / 16.0).collect();
    let player = loaded(&samples, 1);
    let mut playback = player.attach();
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 48_000), samples[..4]);

    player.command(Command::Seek(8));
    // Not applied until the next inject, exactly like Restart's reset above.
    assert_eq!(player.state(48_000).position, 4);
    assert_eq!(
        render(&mut playback, 48_000),
        [samples[8], samples[9], 0.0, 0.0]
    );
    assert!(
        !player.state(48_000).playing,
        "reading onto the take's true end still finishes it"
    );

    // A seek is applied whether or not the take is playing, so a scrub over a
    // finished take moves its readout without Play pressed again -- audio
    // itself only resumes once Play is.
    player.command(Command::Seek(2));
    assert_eq!(
        render(&mut playback, 48_000),
        [0.0; 4],
        "seeking a stopped take must not itself start playing it"
    );
    assert_eq!(player.state(48_000).position, 2);

    player.command(Command::Play);
    assert_eq!(render(&mut playback, 48_000), samples[2..6]);
}

#[test]
fn seek_clamps_to_what_has_actually_been_recorded() {
    let samples: Vec<_> = (1..=10).map(|n| n as f32 / 16.0).collect();
    let player = loaded(&samples, 1);
    let mut playback = player.attach();
    player.command(Command::Play);
    player.command(Command::Seek(1_000));
    assert_eq!(render(&mut playback, 48_000), [0.0; 4]);
    assert_eq!(
        player.state(48_000).position,
        10,
        "a seek past the end clamps to the take's known length"
    );
}

#[test]
fn take_player_reaches_each_bus_through_its_real_mix() {
    for selected in 0..2 {
        let player = loaded(&[0.25, 0.75, 0.5, 0.125, 0.25, 0.75, 0.5, 0.125], 2);
        let mut rig = Rig::builder()
            .rate(48_000)
            .duration(4)
            .output(Kind::Stereo)
            .output(Kind::Stereo)
            .bus(Kind::Stereo)
            .bus(Kind::Stereo)
            .send(0, 0)
            .send(1, 1)
            .build();
        rig.mixer.buses[selected].take_player = Some(player.attach());
        rig.mixer.refresh_feeds();
        assert!(rig.mixer.buses[selected].carries.audio);
        player.command(Command::Play);
        rig.cycle().unwrap();
        assert_eq!(rig.published(selected, 0), [0.25, 0.5, 0.25, 0.5]);
        assert_eq!(rig.published(selected, 1), [0.75, 0.125, 0.75, 0.125]);
        assert!(rig.published(1 - selected, 0).iter().all(|&v| v == 0.0));
        assert!(
            !rig.mixer.transport.playing,
            "player started the track transport"
        );
    }
}

#[test]
fn take_player_reaches_an_output_port_through_its_own_chain() {
    // Mono ports only: a multi-channel port's `OutputPort` sits at the slot
    // of its first channel, so a stereo port after another does not sit at
    // the same index this loop counts in -- mono keeps slot and index the
    // same, which is all this test is about.
    for selected in 0..2 {
        let player = loaded(&[0.25, 0.5, 0.75, 0.125], 1);
        let mut rig = Rig::builder()
            .rate(48_000)
            .duration(4)
            .output(Kind::Mono)
            .output(Kind::Mono)
            .build();
        rig.mixer.outputs[selected].take_player = Some(player.attach());
        rig.mixer.refresh_feeds();
        assert!(rig.mixer.outputs[selected].carries.audio);
        player.command(Command::Play);
        rig.cycle().unwrap();
        // `published` reads what a negotiated, acquired hardware buffer
        // received, which nothing here routes into -- this port has no send
        // and no direct out, so its own chain is what `normal_output` reads
        // straight off instead.
        assert_eq!(rig.normal_output(selected, 0), [0.25, 0.5, 0.75, 0.125]);
        assert!(rig.normal_output(1 - selected, 0).iter().all(|&v| v == 0.0));
        assert!(
            !rig.mixer.transport.playing,
            "player started the track transport"
        );
    }
}

#[test]
fn take_player_uses_bus_gain_mute_and_natural_channel_mapping() {
    let player = loaded(&vec![0.5; 48_000], 1);
    let mut rig = Rig::builder()
        .rate(48_000)
        .duration(256)
        .output(Kind::Stereo)
        .bus(Kind::Stereo)
        .send(0, 0)
        .build();
    rig.mixer.buses[0].take_player = Some(player.attach());
    rig.mixer.refresh_feeds();
    player.command(Command::Play);
    rig.set_gain(Target::Bus(0), 0.5);
    // Settle the normal bus smoothing for 0.1 seconds, independently of reads.
    for _ in 0..20 {
        rig.cycle().unwrap();
    }
    for channel in 0..2 {
        assert!(
            rig.published(0, channel)
                .iter()
                .all(|&v| (v - 0.25).abs() < 0.001)
        );
    }
    rig.set_mute(Target::Bus(0), 0.5, true);
    for _ in 0..20 {
        rig.cycle().unwrap();
    }
    assert!(rig.published(0, 0).iter().all(|&v| v.abs() < 0.001));
    assert_eq!(
        player.state(48_000).position,
        40 * 256,
        "mute must not pause the player"
    );
}

#[test]
fn take_player_rate_changes_wait_without_advancing() {
    let player = loaded(&[0.5; 8], 1);
    let mut playback = player.attach();
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 44_100), [0.0; 4]);
    assert!(player.state(44_100).rate_mismatch);
    assert_eq!(player.state(44_100).position, 0);
    assert_eq!(render(&mut playback, 48_000), [0.5; 4]);
}

struct Pending(Arc<std::sync::atomic::AtomicBool>);
impl Source for Pending {
    fn open(&self, _position: u64) -> Box<dyn Frames> {
        Box::new(Self(self.0.clone()))
    }
}
impl Frames for Pending {
    fn read(&mut self, position: u64, out: &mut [f32]) -> ReadResult {
        if !self.0.load(Ordering::Acquire) {
            return ReadResult {
                frames: 0,
                finished: false,
            };
        }
        assert_eq!(position, 0, "starvation moved the cursor");
        out[0] = 0.75;
        ReadResult {
            frames: 1,
            finished: true,
        }
    }
}

#[test]
fn take_player_source_can_wait_for_frames_without_signalling_eof() {
    let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let player = Player::new(
        "pending.wav".into(),
        48_000,
        1,
        1,
        Arc::new(Pending(ready.clone())),
    )
    .unwrap();
    let mut playback = player.attach();
    player.command(Command::Play);
    for _ in 0..3 {
        assert_eq!(render(&mut playback, 48_000), [0.0; 4]);
    }
    assert!(player.state(48_000).playing);
    ready.store(true, Ordering::Release);
    assert_eq!(render(&mut playback, 48_000), [0.75, 0.0, 0.0, 0.0]);
    assert!(!player.state(48_000).playing);
}

struct RestartAtEof(Arc<std::sync::OnceLock<std::sync::Weak<Player>>>, bool);
impl Source for RestartAtEof {
    fn open(&self, _position: u64) -> Box<dyn Frames> {
        Box::new(Self(self.0.clone(), false))
    }
}
impl Frames for RestartAtEof {
    fn read(&mut self, position: u64, out: &mut [f32]) -> ReadResult {
        assert_eq!(position, 0);
        if !self.1 {
            self.1 = true;
            self.0
                .get()
                .unwrap()
                .upgrade()
                .unwrap()
                .command(Command::Restart);
        }
        out[0] = 0.5;
        ReadResult {
            frames: 1,
            finished: true,
        }
    }
}

#[test]
fn take_player_eof_cannot_cancel_a_restart_requested_during_the_read() {
    let target = Arc::new(std::sync::OnceLock::new());
    let player = Player::new(
        "race.wav".into(),
        48_000,
        1,
        1,
        Arc::new(RestartAtEof(target.clone(), false)),
    )
    .unwrap();
    assert!(target.set(Arc::downgrade(&player)).is_ok());
    let mut playback = player.attach();
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 48_000), [0.5, 0.0, 0.0, 0.0]);
    assert!(
        player.state(48_000).playing,
        "old EOF cancelled the new restart"
    );
    assert_eq!(render(&mut playback, 48_000), [0.5, 0.0, 0.0, 0.0]);
    assert!(!player.state(48_000).playing);
}

#[test]
fn take_player_load_errors_and_nonfinite_samples_do_not_reach_the_mix() {
    let memory = Memory::new();
    assert!(Player::load(&memory, Path::new("/missing.wav")).is_err());
    memory
        .write(Path::new("/broken.wav"), b"not a wav")
        .unwrap();
    assert!(Player::load(&memory, Path::new("/broken.wav")).is_err());
    let player = loaded(&[f32::NAN, f32::INFINITY, 0.5], 1);
    player.command(Command::Play);
    assert_eq!(render(&mut player.attach(), 48_000), [0.0, 0.0, 0.5, 0.0]);
}

/// The path a person actually hits: `Player::load`, not `wav::Reader`
/// directly. A finished take whose declared data size wrapped past 4 GiB (or
/// was merely patched down, here, to something a test can hold in memory)
/// must still load its true, full length rather than stopping wherever the
/// wrapped 32-bit field says it did.
#[test]
fn take_player_load_recovers_a_wrapped_declared_size() {
    let memory = Memory::new();
    let path = Path::new("/takes/wrapped.wav");
    let samples: Vec<_> = (0..100).map(|n| n as f32 / 100.0).collect();
    wav(&memory, path, 1, &samples);
    let mut bytes = memory.read(path).unwrap();
    let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
    // Patch the data chunk's own declared size down, as a wrapped 32-bit
    // counter would leave it: far smaller than the bytes actually present,
    // but still a whole number of frames.
    bytes[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());
    memory.write(path, &bytes).unwrap();

    let player = Player::load(&memory, path).unwrap();
    assert_eq!(
        player.state(48_000).frames,
        samples.len() as u64,
        "wrapped size should not have been trusted"
    );
    player.command(Command::Play);
    let mut playback = player.attach();
    let mut rendered = Vec::new();
    while rendered.len() < samples.len() {
        rendered.extend(render(&mut playback, 48_000));
    }
    assert_eq!(rendered[..samples.len()], samples);
}

#[tokio::test]
async fn take_player_load_and_control_preserve_bus_identity_and_reject_stale_loads() {
    let config = crate::config::Config::new();
    let shared = crate::shared::Shared::from_config(
        &config,
        std::sync::Arc::new(crate::storage::Memory::new()),
    )
    .unwrap();
    let state = shared.shared();
    state.add_bus(Kind::Stereo, false);
    let id = *state.buses().lock().keys().next().unwrap();
    let target = api::TrackTarget::Bus { id };
    let revision = state.begin_take_player_load(target).unwrap();
    let newer = state.begin_take_player_load(target).unwrap();
    assert!(
        state
            .attach_take_player(target, revision, loaded(&[0.5], 1))
            .is_err()
    );
    state
        .attach_take_player(target, newer, loaded(&[0.5; 8], 1))
        .unwrap();
    state.control_take_player(target, Command::Play).unwrap();
    assert!(state.take_player(target).player.unwrap().playing);
    let count = state.buses().lock().len();
    state.control_take_player(target, Command::Unload).unwrap();
    assert!(state.take_player(target).player.is_none());
    assert_eq!(state.buses().lock().len(), count);
    assert!(
        state
            .attach_take_player(target, newer, loaded(&[0.5], 1))
            .is_err()
    );
    state.remove_bus(id);
    assert!(state.take_player(target).error.is_some());
    assert!(state.control_take_player(target, Command::Play).is_err());
}

#[test]
fn take_player_sums_with_lane_playback_without_seeking_it() {
    let player = loaded(&[0.25; 32], 1);
    let mut rig = Rig::builder()
        .rate(48_000)
        .duration(4)
        .output(Kind::Mono)
        .bus(Kind::Mono)
        .send(0, 0)
        .build();
    let mut lane = rig.play(Target::Bus(0), api::Insertion::PreFader);
    rig.mixer.buses[0].take_player = Some(player.attach());
    rig.mixer.refresh_feeds();
    rig.set_transport(true, false);
    player.command(Command::Play);
    assert!(lane.write(&[&[0.5; 16]], 16));
    rig.cycle().unwrap();
    assert_eq!(rig.published(0, 0), [0.75; 4]);
    player.command(Command::Stop);
    rig.cycle().unwrap();
    assert_eq!(rig.published(0, 0), [0.5; 4]);
    assert!(rig.mixer.transport.playing);
    player.command(Command::Restart);
    rig.cycle().unwrap();
    assert_eq!(rig.published(0, 0), [0.75; 4]);
}

/// Card 37cad26f: measure where `Player::load` spends its time on a take long
/// enough to matter, against a short one, to tell a fixed per-open cost from
/// one that grows with the take. Writes a real WAV to disk -- decode speed
/// on an in-memory `Cursor` does not reflect a real read -- so needs real
/// scratch disk and is slow; run it explicitly.
///
/// `/tmp` is a tmpfs here, so several GiB there is RAM, not disk; `/var/tmp`
/// is real disk wherever it exists, the same fallback `store.rs`'s own
/// past-4-GiB fixture uses.
#[test]
#[ignore = "writes several GiB to measure take-player load time; not part of the routine sweep"]
fn measuring_take_player_load_time_on_a_long_take() -> Result<()> {
    use std::time::Instant;

    use crate::storage::Disk;
    use crate::tracks::file::incremental;

    let base = std::env::var_os("CARGO_TARGET_TMPDIR")
        .map(std::path::PathBuf::from)
        .or_else(|| Some(std::path::PathBuf::from("/var/tmp")).filter(|p| p.is_dir()))
        .unwrap_or_else(std::env::temp_dir);
    let dir = tempfile::Builder::new()
        .prefix("livemix-player-load-fixture")
        .tempdir_in(base)?;

    let rate = 48_000u32;
    let channels = 2u16;

    fn build(path: &Path, rate: u32, channels: u16, frames: u64) -> Result<()> {
        let mut writer = wav::Writer::new(
            std::io::BufWriter::new(std::fs::File::create(path)?),
            wav::WavSpec {
                channels,
                sample_rate: rate,
                bits_per_sample: 32,
                sample_format: wav::SampleFormat::Float,
            },
        )?;
        for frame in 0..frames {
            for channel in 0..u64::from(channels) {
                writer.write_sample(((frame + channel) % 1000) as f32 * 0.001)?;
            }
        }
        writer.finalize()
    }

    // A short take (5s) for the fixed cost, and one sized to the 4.4 GB take
    // named on the card -- at 48kHz stereo float32, ~191 minutes of it.
    let short_path = dir.path().join("short.wav");
    let short_frames = u64::from(rate) * 5;
    build(&short_path, rate, channels, short_frames)?;

    let long_path = dir.path().join("long.wav");
    let long_frames = 550_000_000u64;
    let write_start = Instant::now();
    build(&long_path, rate, channels, long_frames)?;
    eprintln!(
        "fixture: wrote {} frames ({} bytes) in {:?}",
        long_frames,
        long_frames * u64::from(channels) * 4,
        write_start.elapsed(),
    );

    // A raw sequential read, to separate disk IO from the decode loop above it.
    let raw_start = Instant::now();
    let raw_bytes = std::io::copy(&mut std::fs::File::open(&long_path)?, &mut std::io::sink())?;
    eprintln!(
        "raw sequential read: {} bytes in {:?}",
        raw_bytes,
        raw_start.elapsed(),
    );

    for (label, path) in [("short", &short_path), ("long", &long_path)] {
        // The same loop `Player::load` runs, staged: the header plus its
        // first block, against the rest of the drain.
        let total_start = Instant::now();
        let mut reader = incremental::Reader::open(&Disk, path)?;
        let mut block = vec![0.0; crate::MAX_BLOCK_FRAMES * api::MAX_CHANNELS];
        let mut header_and_first_block = None;
        let mut frames_read = 0u64;
        loop {
            let step = Instant::now();
            let read = reader.read_available(&mut block, false)?;
            if header_and_first_block.is_none() {
                header_and_first_block = Some(step.elapsed());
            }
            frames_read += read.frames as u64;
            if read.finished {
                break;
            }
        }
        eprintln!(
            "{label}: header + first block {:?}, full decode loop {:?} ({frames_read} frames)",
            header_and_first_block.unwrap(),
            total_start.elapsed(),
        );

        // The actual call `load_take_player` awaits, end to end.
        let load_start = Instant::now();
        Player::load(&Disk, path)?;
        eprintln!("{label}: Player::load wall time {:?}", load_start.elapsed());
    }

    Ok(())
}
