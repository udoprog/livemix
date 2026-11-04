use std::path::{Path, PathBuf};

use anyhow::Context;

use super::*;
use crate::mixer::testing::{Rig, Target};
use crate::storage::{Memory, Storage};
use crate::tracks::{Files, wav};
use api::{Kind, TakePlayerCommand as Command};

/// A whole decoded take, read synchronously so playback tests need no IO
/// worker. Finished takes are streamed through [`Buffered`] in the app.
struct Samples {
    data: Arc<[f32]>,
    channels: usize,
}

impl Source for Samples {
    fn open(&self, _position: u64) -> Box<dyn Frames> {
        Box::new(Self {
            data: self.data.clone(),
            channels: self.channels,
        })
    }
}

impl Frames for Samples {
    fn read(&mut self, position: u64, out: &mut [f32]) -> ReadResult {
        let at = usize::try_from(position)
            .unwrap_or(usize::MAX)
            .saturating_mul(self.channels)
            .min(self.data.len());
        let count = out.len().min(self.data.len() - at) / self.channels * self.channels;
        out[..count].copy_from_slice(&self.data[at..at + count]);
        ReadResult {
            frames: count / self.channels,
            finished: at + count == self.data.len(),
        }
    }
}

fn decode_whole(
    storage: &dyn Storage,
    path: &Path,
    insertion: api::Insertion,
) -> Result<Arc<Player>> {
    let mut reader = crate::tracks::file::incremental::Reader::open(storage, path)?;
    let mut block = vec![0.0; crate::MAX_BLOCK_FRAMES * api::MAX_CHANNELS];
    let mut samples = Vec::new();
    loop {
        let read = reader.read_available(&mut block, false)?;
        let channels = usize::from(reader.spec().context("no header")?.channels);
        samples.extend(
            block[..read.frames * channels]
                .iter()
                .map(|&sample| if sample.is_finite() { sample } else { 0.0 }),
        );
        if read.finished {
            break;
        }
        ensure!(read.frames != 0, "completed WAV stopped yielding frames");
    }
    let spec = reader.spec().context("no header")?;
    Player::new(
        path.display().to_string(),
        spec.sample_rate,
        spec.channels as u8,
        reader.final_frames().context("no final length")?,
        Arc::new(Samples {
            data: samples.into(),
            channels: usize::from(spec.channels),
        }),
        insertion,
    )
}

fn memory_files(memory: Memory) -> Files {
    Files {
        directory: "/takes".into(),
        peaks_directory: crate::testing::PEAKS.into(),
        storage: Arc::new(memory),
    }
}

fn completed(memory: Memory, path: &str) -> Result<Arc<Player>> {
    Buffered::completed(
        memory_files(memory),
        PathBuf::from(path),
        api::Insertion::PostFaderEffects,
    )
}

/// Render through the streaming source, polling the IO worker between blocks.
fn drain(player: &Arc<Player>, frames: usize) -> Vec<f32> {
    let mut playback = player.attach();
    let mut rendered = Vec::new();
    for _ in 0..frames + 16 {
        player.source.poll(&Default::default());
        let before = player.state(48_000, 0).position;
        let block = render(&mut playback, 48_000);
        let read = player.state(48_000, 0).position - before;
        rendered.extend(&block[..read as usize]);
        if rendered.len() >= frames {
            break;
        }
    }
    rendered
}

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
    loaded_at(samples, channels, api::Insertion::PostFaderEffects)
}

fn loaded_at(samples: &[f32], channels: u16, insertion: api::Insertion) -> Arc<Player> {
    let memory = Memory::new();
    let path = Path::new("/takes/player.wav");
    wav(&memory, path, channels, samples);
    decode_whole(&memory, path, insertion).unwrap()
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
    assert_eq!(player.state(48_000, 0).position, 4);
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 48_000), samples[4..8]);
    player.command(Command::Restart);
    assert_eq!(render(&mut playback, 48_000), samples[..4]);
    assert_eq!(render(&mut playback, 48_000), samples[4..8]);
    assert_eq!(
        render(&mut playback, 48_000),
        [samples[8], samples[9], 0.0, 0.0]
    );
    assert!(!player.state(48_000, 0).playing);
    assert_eq!(player.state(48_000, 0).position, 10);
    assert_eq!(render(&mut playback, 48_000), [0.0; 4]);
    // A fresh backend must retain the EOF and Play must start the take again.
    let mut playback = player.attach();
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 48_000), samples[..4]);
    player.command(Command::Restart);
    player.command(Command::Stop);
    assert_eq!(render(&mut playback, 48_000), [0.0; 4]);
    assert_eq!(player.state(48_000, 0).position, 0);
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
    assert_eq!(player.state(48_000, 0).position, 4);
    assert_eq!(
        render(&mut playback, 48_000),
        [samples[8], samples[9], 0.0, 0.0]
    );
    assert!(
        !player.state(48_000, 0).playing,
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
    assert_eq!(player.state(48_000, 0).position, 2);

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
        player.state(48_000, 0).position,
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
    // Fed pre-fader, which is also the default, so this exercises the feed
    // every fresh player gets -- one that sits in front of the bus's own gain
    // and mute, unlike a post-fader-plus-fx feed. See
    // `a_players_feed_choice_decides_whether_the_fader_reaches_it` below for
    // the point of choosing one over the other.
    let player = loaded_at(&vec![0.5; 48_000], 1, api::Insertion::PreFader);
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
        player.state(48_000, 0).position,
        40 * 256,
        "mute must not pause the player"
    );
}

/// **The chosen feed decides whether the bus's own fader reaches the
/// player**, not just what a readout says -- a pre-fader feed (the default)
/// is scaled by the bus gain the same way any other pre-fader source is, and
/// a post-fader-plus-fx feed reaches the output at the take's own level
/// regardless of where the fader sits.
#[test]
fn a_players_feed_choice_decides_whether_the_fader_reaches_it() {
    let settle = |rig: &mut Rig| {
        for _ in 0..20 {
            rig.cycle().unwrap();
        }
    };

    let pre = loaded_at(&vec![0.5; 48_000], 1, api::Insertion::PreFader);
    let mut rig = Rig::builder()
        .rate(48_000)
        .duration(256)
        .output(Kind::Stereo)
        .bus(Kind::Stereo)
        .send(0, 0)
        .build();
    rig.mixer.buses[0].take_player = Some(pre.attach());
    rig.mixer.refresh_feeds();
    pre.command(Command::Play);
    rig.set_gain(Target::Bus(0), 0.5);
    settle(&mut rig);
    assert!(
        rig.published(0, 0)
            .iter()
            .all(|&v| (v - 0.25).abs() < 0.001),
        "a pre-fader feed is halved by a bus gain of 0.5"
    );

    let post = loaded_at(&vec![0.5; 48_000], 1, api::Insertion::PostFaderEffects);
    let mut rig = Rig::builder()
        .rate(48_000)
        .duration(256)
        .output(Kind::Stereo)
        .bus(Kind::Stereo)
        .send(0, 0)
        .build();
    rig.mixer.buses[0].take_player = Some(post.attach());
    rig.mixer.refresh_feeds();
    post.command(Command::Play);
    rig.set_gain(Target::Bus(0), 0.5);
    settle(&mut rig);
    assert!(
        rig.published(0, 0).iter().all(|&v| (v - 0.5).abs() < 0.001),
        "a post-fader-plus-fx feed reaches the output at its own level, \
         unaffected by the same bus gain"
    );
}

/// **A capture hears a take player on its default feed, and hears nothing at
/// all of one fed at Post-FX** -- on an output port as well as on a bus. Both
/// chains run the same four stages in the same order, and within a stage the
/// capture runs before the player injects, so a feed at the last stage reaches
/// the output without reaching a single capture on the way. The bus chain is
/// what this was filed on; the output-port chain was changed alongside it and
/// never measured until here.
#[test]
fn a_capture_hears_the_default_feed_and_never_a_post_fx_one() {
    let captured = |on_bus: bool, feed: api::Insertion| {
        let player = loaded_at(&vec![0.5; 4096], 1, feed);
        let builder = Rig::builder().rate(48_000).duration(128).output(Kind::Mono);
        let (mut rig, target) = if on_bus {
            (builder.bus(Kind::Mono).send(0, 0).build(), Target::Bus(0))
        } else {
            (builder.build(), Target::Output(0))
        };
        // Post-fader, so a pre-fader feed is upstream of it and a
        // post-fader-plus-fx feed is downstream: the one capture point that
        // tells the two apart.
        let mut taken = rig.record(target, api::Insertion::PostFader);
        let playback = Some(player.attach());
        if on_bus {
            rig.mixer.buses[0].take_player = playback;
        } else {
            rig.mixer.outputs[0].take_player = playback;
        }
        rig.mixer.refresh_feeds();
        rig.set_transport(true, true);
        player.command(Command::Play);
        rig.cycle().unwrap();
        let mut out = vec![0.0f32; 128];
        let frames = taken.drain(&mut out);
        out[..frames].iter().fold(0.0f32, |a, &b| a.max(b.abs()))
    };

    for on_bus in [true, false] {
        let where_ = if on_bus { "bus" } else { "output port" };
        assert!(
            captured(on_bus, api::Insertion::Unknown) > 0.4,
            "a fresh player's default feed did not reach a capture on the {where_}"
        );
        assert!(
            captured(on_bus, api::TAKE_PLAYER_INSERTION) > 0.4,
            "a pre-fader feed did not reach a capture on the {where_}"
        );
        assert!(
            captured(on_bus, api::Insertion::PostFaderEffects) < 0.001,
            "a Post-FX feed reached a capture on the {where_}, which no stage \
             ordering allows"
        );
    }
}

#[test]
fn take_player_rate_changes_wait_without_advancing() {
    let player = loaded(&[0.5; 8], 1);
    let mut playback = player.attach();
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 44_100), [0.0; 4]);
    assert!(player.state(44_100, 0).rate_mismatch);
    assert_eq!(player.state(44_100, 0).position, 0);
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
        api::Insertion::PostFaderEffects,
    )
    .unwrap();
    let mut playback = player.attach();
    player.command(Command::Play);
    for _ in 0..3 {
        assert_eq!(render(&mut playback, 48_000), [0.0; 4]);
    }
    assert!(player.state(48_000, 0).playing);
    ready.store(true, Ordering::Release);
    assert_eq!(render(&mut playback, 48_000), [0.75, 0.0, 0.0, 0.0]);
    assert!(!player.state(48_000, 0).playing);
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
        api::Insertion::PostFaderEffects,
    )
    .unwrap();
    assert!(target.set(Arc::downgrade(&player)).is_ok());
    let mut playback = player.attach();
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 48_000), [0.5, 0.0, 0.0, 0.0]);
    assert!(
        player.state(48_000, 0).playing,
        "old EOF cancelled the new restart"
    );
    assert_eq!(render(&mut playback, 48_000), [0.5, 0.0, 0.0, 0.0]);
    assert!(!player.state(48_000, 0).playing);
}

#[test]
fn take_player_load_errors_and_nonfinite_samples_do_not_reach_the_mix() {
    assert!(completed(Memory::new(), "/takes/missing.wav").is_err());
    let memory = Memory::new();
    memory
        .write(Path::new("/takes/broken.wav"), b"not a wav")
        .unwrap();
    assert!(completed(memory, "/takes/broken.wav").is_err());
    let memory = Memory::new();
    wav(
        &memory,
        Path::new("/takes/nan.wav"),
        1,
        &[f32::NAN, f32::INFINITY, 0.5],
    );
    let player = completed(memory, "/takes/nan.wav").unwrap();
    player.command(Command::Play);
    assert_eq!(drain(&player, 3), [0.0, 0.0, 0.5]);
}

/// A finished take whose declared data size wrapped past 4 GiB (or was merely
/// patched down, here, to something a test can hold in memory) must still
/// load its true, full length rather than stopping wherever the wrapped
/// 32-bit field says it did.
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

    let player = completed(memory, "/takes/wrapped.wav").unwrap();
    assert_eq!(
        player.state(48_000, 0).frames,
        samples.len() as u64,
        "wrapped size should not have been trusted"
    );
    player.command(Command::Play);
    assert_eq!(drain(&player, samples.len()), samples);
}

/// A finished take streams from the start, knows its length before any audio
/// is read, and stops by itself at the end.
#[test]
fn finished_take_streams_from_the_start_and_stops_at_its_end() {
    let memory = Memory::new();
    let samples: Vec<_> = (1..=10).map(|n| n as f32 / 16.0).collect();
    wav(&memory, Path::new("/takes/done.wav"), 1, &samples);
    let player = completed(memory, "/takes/done.wav").unwrap();
    let state = player.state(48_000, 0);
    assert_eq!(
        (state.position, state.frames, state.playing),
        (0, 10, false)
    );
    player.command(Command::Play);
    assert_eq!(drain(&player, 10), samples);
    let state = player.state(48_000, 0);
    assert_eq!((state.position, state.playing), (10, false));
}

/// Restart and seek on a finished take go through the streaming seek, which
/// waits for the worker and never plays stale read-ahead.
#[test]
fn finished_take_restarts_and_seeks_through_the_stream() {
    let memory = Memory::new();
    let samples: Vec<_> = (1..=12).map(|n| n as f32 / 16.0).collect();
    wav(&memory, Path::new("/takes/done.wav"), 1, &samples);
    let player = completed(memory, "/takes/done.wav").unwrap();
    let mut playback = player.attach();
    let poll = || player.source.poll(&Default::default());
    poll();
    player.command(Command::Play);
    assert_eq!(render(&mut playback, 48_000), samples[..4]);
    player.command(Command::Seek(8));
    let mut heard = Vec::new();
    for _ in 0..4 {
        poll();
        heard.extend(render(&mut playback, 48_000));
    }
    let heard: Vec<_> = heard.into_iter().filter(|&s| s != 0.0).collect();
    assert_eq!(heard, samples[8..]);
    assert!(!player.state(48_000, 0).playing);
    player.command(Command::Restart);
    let mut heard = Vec::new();
    for _ in 0..8 {
        poll();
        heard.extend(render(&mut playback, 48_000));
    }
    let heard: Vec<_> = heard.into_iter().filter(|&s| s != 0.0).collect();
    assert_eq!(heard, samples);
}

/// **A finished FLAC take plays and seeks like the same take as a WAV.**
#[test]
fn finished_flac_take_streams_and_seeks_like_its_wav() {
    let memory = Memory::new();
    let ints: Vec<_> = crate::tracks::flac::testing::noise(3_000, 16)
        .into_iter()
        .map(|sample| if sample == 0 { 1 } else { sample })
        .collect();
    crate::tracks::flac::testing::write_pair(
        &memory,
        Path::new("/takes/done.wav"),
        Path::new("/takes/done.flac"),
        &ints,
        1,
        16,
    );
    let samples: Vec<_> = ints.iter().map(|&n| n as f32 / 32_768.0).collect();

    let player = completed(memory, "/takes/done.flac").unwrap();
    let state = player.state(48_000, 0);
    assert_eq!((state.position, state.frames), (0, 3_000));
    player.command(Command::Play);
    assert_eq!(drain(&player, 3_000), samples);
    assert!(!player.state(48_000, 0).playing);

    let mut playback = player.attach();
    let poll = || player.source.poll(&Default::default());
    player.command(Command::Seek(2_500));
    player.command(Command::Play);
    let mut heard = Vec::new();
    for _ in 0..200 {
        poll();
        heard.extend(render(&mut playback, 48_000));
    }
    let heard: Vec<_> = heard.into_iter().filter(|&s| s != 0.0).collect();
    assert_eq!(heard, samples[2_500..]);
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
    state.control_take_player(target, Command::Play, 0).unwrap();
    assert!(state.take_player(target).player.unwrap().playing);
    let count = state.buses().lock().len();
    state
        .control_take_player(target, Command::Unload, 0)
        .unwrap();
    assert!(state.take_player(target).player.is_none());
    assert_eq!(state.buses().lock().len(), count);
    assert!(
        state
            .attach_take_player(target, newer, loaded(&[0.5], 1))
            .is_err()
    );
    state.remove_bus(id);
    assert!(state.take_player(target).error.is_some());
    assert!(state.control_take_player(target, Command::Play, 0).is_err());
}

/// **Moving a player to a different destination relocates the same running
/// `Player` rather than reloading it** -- position, the playing bit and the
/// chosen feed all ride along, which is what lets a destination change while
/// playing avoid an unintended restart or duplicate playback.
#[tokio::test]
async fn moving_a_take_player_relocates_it_without_reloading() {
    let config = crate::config::Config::new();
    let shared = crate::shared::Shared::from_config(
        &config,
        std::sync::Arc::new(crate::storage::Memory::new()),
    )
    .unwrap();
    let state = shared.shared();
    state.add_bus(Kind::Stereo, false);
    state.add_bus(Kind::Stereo, false);
    let ids: Vec<_> = state.buses().lock().keys().copied().collect();
    let from_id = ids[0];
    let to_id = ids[1];
    let from = api::TrackTarget::Bus { id: from_id };
    let to = api::TrackTarget::Bus { id: to_id };

    let revision = state.begin_take_player_load(from).unwrap();
    let player = loaded(&[0.5; 8], 1);
    state
        .attach_take_player(from, revision, player.clone())
        .unwrap();
    state.control_take_player(from, Command::Play, 0).unwrap();
    state
        .control_take_player(from, Command::SetInsertion(api::Insertion::PreFader), 0)
        .unwrap();
    // Advance position the way the audio thread does, by actually reading a
    // cycle from the attached `Playback` -- a plain `Seek` command only takes
    // effect on the next such read, so it cannot stand in for one here.
    let mut playback = player.attach();
    let mut scratch = Scratch::preallocated();
    scratch.begin(1, 3);
    playback.inject_scratch(&mut scratch, 48_000, 3);

    let before = state.take_player(from).player.unwrap();
    assert_eq!(before.position, 3);
    assert!(before.playing);
    assert_eq!(before.insertion, api::Insertion::PreFader);

    // A move answering a superseded load is rejected, and leaves the running
    // player exactly where it was.
    assert!(
        state
            .move_take_player(from, to, revision.wrapping_add(1))
            .is_err()
    );
    assert!(state.take_player(from).player.is_some());
    assert!(state.take_player(to).player.is_none());

    state.move_take_player(from, to, before.revision).unwrap();
    assert!(
        state.take_player(from).player.is_none(),
        "the source destination no longer hosts it"
    );
    let after = state.take_player(to).player.unwrap();
    assert_eq!(after.position, 3, "position rode along, not restarted");
    assert!(after.playing, "still playing, not stopped by the move");
    assert_eq!(
        after.insertion,
        api::Insertion::PreFader,
        "the chosen feed rode along too"
    );

    // A stale command against the old target's superseded revision is now a
    // no-op rather than reaching whatever the destination is doing next.
    assert!(
        state
            .control_take_player(from, Command::Stop, revision)
            .is_err()
    );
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

/// Card 37cad26f: measure a take-player load on a take long enough to matter,
/// against a short one, to tell a fixed per-open cost from one that grows
/// with the take. The full decode loop is what the load used to wait on
/// before finished takes streamed (card 332ae0c3). Writes a real WAV to disk -- decode speed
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
        // The whole-take decode, staged: the header plus its first block,
        // against the rest of the drain.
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

        // The call `load_take_player` awaits, then the first block a cursor
        // hears once the IO worker has polled it.
        let load_start = Instant::now();
        let player = Buffered::completed(
            Files {
                directory: dir.path().into(),
                peaks_directory: crate::testing::PEAKS.into(),
                storage: Arc::new(Disk),
            },
            path.clone(),
            api::Insertion::PostFaderEffects,
        )?;
        let loaded = load_start.elapsed();
        let mut cursor = player.source.open(0);
        player.source.poll(&Default::default());
        let mut out = [0.0; 64];
        ensure!(cursor.read(0, &mut out).frames > 0, "no audio after a poll");
        eprintln!(
            "{label}: Buffered::completed {loaded:?}, first audio {:?}",
            load_start.elapsed()
        );
    }

    Ok(())
}

#[test]
fn unloaded_players_release_only_after_cursors_detach_on_the_io_worker() {
    for on_port in [false, true] {
        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            Arc::new(Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let target = if on_port {
            api::TrackTarget::Port {
                id: state.add_port(api::Direction::Output, Kind::Stereo, false),
            }
        } else {
            state.add_bus(Kind::Stereo, false);
            api::TrackTarget::Bus {
                id: *state.buses().lock().keys().next().unwrap(),
            }
        };
        let player = loaded(&[0.5; 8], 1);
        let weak = Arc::downgrade(&player);
        let playback = player.attach();
        let revision = state.begin_take_player_load(target).unwrap();
        state.attach_take_player(target, revision, player).unwrap();
        state
            .control_take_player(target, Command::Unload, revision)
            .unwrap();
        poll(&shared);
        assert!(
            weak.upgrade().is_some(),
            "attached cursor must retain player: {target:?}"
        );
        drop(playback);
        assert!(
            weak.upgrade().is_some(),
            "audio cursor must not release source: {target:?}"
        );
        poll(&shared);
        assert!(
            weak.upgrade().is_none(),
            "IO worker must reclaim last unloaded player: {target:?}"
        );
    }
}
