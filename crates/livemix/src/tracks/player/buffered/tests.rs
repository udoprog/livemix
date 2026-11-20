use super::*;
use crate::mixer::testing::Rig;
use crate::storage::{Memory, Storage};
use crate::tracks::wav;

struct Fixture {
    memory: Arc<Memory>,
    path: PathBuf,
    writer: wav::Writer<Box<dyn crate::storage::Handle>>,
    player: Arc<Player>,
    active: HashSet<api::RecordingId>,
}

impl Fixture {
    fn new() -> Self {
        let memory = Arc::new(Memory::new());
        let path = PathBuf::from("/takes/live.wav");
        let writer = wav::Writer::new(
            memory.create(&path).unwrap(),
            wav::WavSpec {
                channels: 2,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: wav::SampleFormat::Float,
            },
        )
        .unwrap();
        let id = api::RecordingId::random();
        let player = Buffered::load(
            Files {
                directory: "/takes".into(),
                peaks_directory: crate::testing::PEAKS.into(),
                storage: memory.clone(),
            },
            path.clone(),
            id,
            48_000,
            2,
            0,
            api::Insertion::PostFaderEffects,
        )
        .unwrap();
        Self {
            memory,
            path,
            writer,
            player,
            active: HashSet::from([id]),
        }
    }

    fn append(&mut self, frames: usize, value: f32) {
        for _ in 0..frames {
            self.writer.write_sample(value).unwrap();
            self.writer.write_sample(-value).unwrap();
        }
        self.writer.flush().unwrap();
    }

    fn poll(&self) {
        self.player.source.poll(&self.active);
    }
}

#[test]
fn live_take_player_follows_flushes_and_stalls_then_drains_the_final_partial_block() {
    let mut f = Fixture::new();
    let mut rig = Rig::builder()
        .rate(48_000)
        .duration(4)
        .output(api::Kind::Stereo)
        .bus(api::Kind::Stereo)
        .send(0, 0)
        .build();
    rig.mixer.buses[0].take_player = Some(f.player.attach());
    rig.mixer.refresh_feeds();
    f.player.command(api::TakePlayerCommand::Play);
    let mut expected = Vec::new();
    for n in 1..=5 {
        let value = n as f32 / 8.0;
        f.append(4, value);
        expected.extend((0..4).flat_map(|_| [value, -value]));
        let before = f.memory.read(&f.path).unwrap();
        f.poll();
        rig.cycle().unwrap();
        assert_eq!(rig.published(0, 0), [value; 4]);
        assert_eq!(rig.published(0, 1), [-value; 4]);
        for _ in 0..3 {
            f.poll();
            rig.cycle().unwrap();
            assert_eq!(rig.published(0, 0), [0.0; 4]);
            assert!(
                f.player.state(48_000, 0).playing,
                "A stalled writer is not EOF"
            );
        }
        assert_eq!(
            before,
            f.memory.read(&f.path).unwrap(),
            "Reader changed the file"
        );
        assert_eq!(f.player.state(48_000, 0).position, n * 4);
        assert!(!rig.mixer.transport.playing);
    }
    f.append(3, 0.75);
    expected.extend((0..3).flat_map(|_| [0.75, -0.75]));
    f.writer.finalize().unwrap();
    f.active.clear();
    f.player.source.poll(&f.active);
    rig.cycle().unwrap();
    assert_eq!(rig.published(0, 0), [0.75, 0.75, 0.75, 0.0]);
    let state = f.player.state(48_000, 0);
    assert_eq!(
        (state.position, state.frames, state.playing),
        (23, 23, false)
    );
    let recorded: Vec<f32> = wav::Reader::new(f.memory.open(&f.path).unwrap())
        .unwrap()
        .samples()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(recorded, expected, "Recording was disrupted by monitoring");
}

#[test]
fn live_take_player_seek_discards_old_read_ahead_and_cursors_are_independent() {
    let mut f = Fixture::new();
    f.append(4, 0.25);
    f.append(4, 0.5);
    let mut a = f.player.source.open(0);
    let mut b = f.player.source.open(0);
    let mut out = [0.0; 8];
    f.poll();
    assert_eq!(a.read(0, &mut out).frames, 4);
    assert_eq!(out, [0.25, -0.25, 0.25, -0.25, 0.25, -0.25, 0.25, -0.25]);
    assert_eq!(a.read(0, &mut out).frames, 0);
    f.poll(); // Acknowledges, but cannot refill before the consumer clears.
    assert_eq!(a.read(0, &mut out).frames, 0);
    f.poll();
    assert_eq!(a.read(0, &mut out).frames, 4);
    assert_eq!(out[0], 0.25, "Old read-ahead survived restart");
    assert_eq!(b.read(0, &mut out).frames, 4);
    assert_eq!(out[0], 0.25, "One cursor consumed another's buffer");
    assert_eq!(a.read(4, &mut out).frames, 4);
    assert_eq!(out[0], 0.5);
    // Two requests before a worker pass must use the newest frame.
    assert_eq!(a.read(0, &mut out).frames, 0);
    assert_eq!(a.read(4, &mut out).frames, 0);
    f.poll();
    assert_eq!(a.read(4, &mut out).frames, 0);
    f.poll();
    assert_eq!(a.read(4, &mut out).frames, 4);
    assert_eq!(out[0], 0.5);
}

#[test]
fn live_take_player_waits_for_a_whole_stereo_frame() {
    let mut f = Fixture::new();
    let mut cursor = f.player.source.open(0);
    f.writer.flush().unwrap();
    // Memory exposes writes immediately; the second channel has not arrived.
    // A reader only ever returns whole frames, so one channel of a stereo
    // frame is not readable yet even though the writer has flushed it.
    f.writer.write_sample(0.25f32).unwrap();
    f.poll();
    let mut out = [0.0; 2];
    assert_eq!(
        cursor.read(0, &mut out),
        ReadResult {
            frames: 0,
            finished: false
        }
    );
    f.writer.write_sample(-0.25f32).unwrap();
    f.writer.flush().unwrap();
    f.poll();
    assert_eq!(
        cursor.read(0, &mut out),
        ReadResult {
            frames: 1,
            finished: false
        }
    );
    assert_eq!(out, [0.25, -0.25]);
}

#[test]
fn live_take_player_starts_near_the_recording_head_and_resumes_a_backend_cursor() {
    let mut f = Fixture::new();
    f.append(36_000, 0.25);
    f.append(12_000, 0.5);
    let player = Buffered::load(
        Files {
            directory: "/takes".into(),
            peaks_directory: crate::testing::PEAKS.into(),
            storage: f.memory.clone(),
        },
        f.path.clone(),
        *f.active.iter().next().unwrap(),
        48_000,
        2,
        48_000,
        api::Insertion::PostFaderEffects,
    )
    .unwrap();
    assert_eq!(player.state(48_000, 0).position, 36_000);
    let mut playback = player.attach();
    player.source.poll(&f.active);
    player.command(api::TakePlayerCommand::Play);
    let mut scratch = crate::mixer::Scratch::preallocated();
    scratch.begin(2, 4);
    playback.inject_scratch(&mut scratch, 48_000, 4);
    assert_eq!(scratch.channels[0], [0.5; 4]);
    assert_eq!(player.state(48_000, 0).position, 36_004);
    drop(playback);
    let mut playback = player.attach();
    player.source.poll(&f.active);
    scratch.begin(2, 4);
    playback.inject_scratch(&mut scratch, 48_000, 4);
    assert_eq!(scratch.channels[0], [0.5; 4]);
    assert_eq!(player.state(48_000, 0).position, 36_008);
}

#[test]
fn live_take_player_preserves_channels_across_ring_wraps() {
    let mut f = Fixture::new();
    let mut cursor = f.player.source.open(0);
    let mut out = vec![0.0; 24_000];
    for n in 0..20 {
        let level = (n + 1) as f32 / 32.0;
        f.append(12_000, level);
        f.poll();
        let read = cursor.read(n * 12_000, &mut out);
        assert_eq!(
            read,
            ReadResult {
                frames: 12_000,
                finished: false
            }
        );
        assert!(
            out.as_chunks::<2>()
                .0
                .iter()
                .all(|frame| *frame == [level, -level])
        );
    }
}

/// **A take recorded straight to FLAC plays while it records**, a whole
/// FLAC frame at a time, and to its end once it is finished.
#[test]
fn live_take_player_follows_a_flac_take_until_it_finishes() {
    let memory = Arc::new(Memory::new());
    let path = PathBuf::from("/takes/live.flac");
    let mut writer = flac::Writer::new(
        std::io::BufWriter::new(memory.create(&path).unwrap()),
        48_000,
        2,
        flac::FLOAT_BITS,
    )
    .unwrap();
    writer.flush().unwrap();

    let id = api::RecordingId::random();
    let active = HashSet::from([id]);
    let player = Buffered::load(
        Files {
            directory: "/takes".into(),
            peaks_directory: crate::testing::PEAKS.into(),
            storage: memory.clone(),
        },
        path.clone(),
        id,
        48_000,
        2,
        0,
        api::Insertion::PostFaderEffects,
    )
    .unwrap();

    let block = flac::BLOCK;
    let samples = |frames: usize, value: f32| {
        (0..frames)
            .flat_map(|_| [value, -value])
            .collect::<Vec<f32>>()
    };

    writer.write_float(&samples(block + 20, 0.25)).unwrap();
    writer.flush().unwrap();

    let mut cursor = player.source.open(0);
    let mut out = vec![0.0; 2 * block * 2];
    player.source.poll(&active);
    let read = cursor.read(0, &mut out).frames;
    assert_eq!(read, block, "only the whole FLAC frame is heard");
    assert!(
        out[..read * 2]
            .chunks(2)
            .all(|frame| frame == [0.25, -0.25])
    );

    writer.write_float(&samples(10, 0.5)).unwrap();
    writer.finalize().unwrap();
    player.source.poll(&HashSet::new());
    let read = cursor.read(block as u64, &mut out).frames;
    assert_eq!(read, 30, "the rest once it is finished");
    assert!(out[..40].chunks(2).all(|frame| frame == [0.25, -0.25]));
    assert!(out[40..60].chunks(2).all(|frame| frame == [0.5, -0.5]));
}
