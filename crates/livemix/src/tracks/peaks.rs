//! Where a take's waveform comes from, and the only place it is read.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use api::RecordingId;
use parking_lot::Mutex;

use crate::shared::Placement;
use crate::storage::Storage;

use super::file::{self, Peaks};
use super::{Files, wav};
use anyhow::Context as _;

/// How much of the disk's waveforms is worth keeping in memory.
const CAPACITY: usize = 64 * 1024 * 1024;

/// A take's waveform, at the resolution and over the window that was asked for.
pub(crate) struct Window {
    pub(crate) bucket: u32,
    pub(crate) channels: u8,
    pub(crate) origin: u64,
    pub(crate) min: Vec<f32>,
    pub(crate) max: Vec<f32>,
}

/// Every summary read from the disk lately, newest last.
#[derive(Default)]
struct Held {
    entries: VecDeque<(RecordingId, Arc<Peaks>)>,
    bytes: usize,
}

/// The disk side of a waveform, and what has been read from it lately.
pub(crate) struct Cache {
    pub(crate) operations: Arc<super::operations::Operations>,
    held: Mutex<Held>,
    capacity: usize,
    rebuilding: Mutex<HashSet<RecordingId>>,
    /// Finest-level buckets published during rebuilding.
    progress: Mutex<HashMap<RecordingId, Peaks>>,
    repairing: Mutex<HashSet<RecordingId>>,
    automatic_attempts: Mutex<HashSet<RecordingId>>,
    /// The folder `held` and `automatic_attempts` speak for.
    directory: Mutex<PathBuf>,
}

impl Default for Cache {
    #[inline]
    fn default() -> Self {
        Self {
            operations: Arc::default(),
            held: Mutex::new(Held::default()),
            capacity: CAPACITY,
            rebuilding: Mutex::new(HashSet::new()),
            progress: Mutex::new(HashMap::new()),
            repairing: Mutex::new(HashSet::new()),
            automatic_attempts: Mutex::new(HashSet::new()),
            directory: Mutex::new(PathBuf::new()),
        }
    }
}

impl Cache {
    /// A cache whose file work is `operations`, shared with the desk.
    pub(crate) fn with_operations(operations: Arc<super::operations::Operations>) -> Self {
        Self {
            operations,
            ..Self::default()
        }
    }

    /// Admit one automatic attempt. Busy operations are retryable; an actual
    /// failed attempt stays suppressed until an explicit rebuild succeeds.
    pub(crate) fn begin_automatic(
        &self,
        files: &Files,
        id: RecordingId,
        after: u64,
    ) -> Option<super::operations::Operation> {
        self.follow(files);
        let mut attempted = self.automatic_attempts.lock();
        if attempted.contains(&id) || self.take(id).is_some() {
            return None;
        }
        let operation =
            self.operations
                .begin_after(id, api::RecordingHistoryAction::Rebuilt, after)?;
        attempted.insert(id);
        Some(operation)
    }

    pub(crate) fn allow_automatic(&self, id: RecordingId) {
        self.automatic_attempts.lock().remove(&id);
    }

    /// `from` and `to` count buckets of `want`, which may be finer than
    /// the stored summary after decimation.
    pub(crate) async fn window(
        &self,
        files: &Files,
        placement: &Placement,
        want: u32,
        from: usize,
        to: usize,
    ) -> Option<Window> {
        if files.is_unset() || placement.file.is_empty() {
            return None;
        }

        let peaks = self.load(files.clone(), placement.recording_id).await?;

        let level = peaks.level_for(want);
        let bucket = peaks.bucket_at(level);
        let stride = u64::from(bucket.max(1));

        let want = u64::from(want.max(1));

        let from_frames = placement
            .offset
            .saturating_add((from as u64).saturating_mul(want));

        let to_frames = placement
            .offset
            .saturating_add((to as u64).saturating_mul(want))
            .min(placement.offset.saturating_add(placement.len));

        let start = (from_frames / stride) as usize;
        let end = to_frames.div_ceil(stride) as usize;

        let (min, max) = peaks.slice(level, start, end);

        let origin = start as u64 * stride;

        Some(Window {
            bucket,
            channels: peaks.channels,
            origin,
            min: min.to_vec(),
            max: max.to_vec(),
        })
    }

    /// Splice rebuilt buckets over the stored summary. Return `None` for
    /// fallback to `window` when progress is absent, the stored tail cannot
    /// be loaded, or its resolution or channel count differs from progress.
    pub(crate) async fn rebuilding_window(
        &self,
        files: &Files,
        placement: &Placement,
        want: u32,
        from: usize,
        to: usize,
    ) -> Option<Window> {
        let progress = self.progress.lock().get(&placement.recording_id).cloned()?;

        let level = file::level_for(progress.bucket, want);
        let bucket = progress.bucket_at(level);
        let stride = u64::from(bucket.max(1));

        let want = u64::from(want.max(1));

        let from_frames = placement
            .offset
            .saturating_add((from as u64).saturating_mul(want));

        let to_frames = placement
            .offset
            .saturating_add((to as u64).saturating_mul(want))
            .min(placement.offset.saturating_add(placement.len));

        let start = (from_frames / stride) as usize;
        let end = to_frames.div_ceil(stride) as usize;

        let (mut min, mut max) = progress.fold_from(level, start, end);

        let channels = usize::from(progress.channels.max(1));
        let covered = min.len() / channels;
        let boundary = start + covered;

        if boundary < end {
            let old = self.load(files.clone(), placement.recording_id).await?;

            if old.bucket != progress.bucket || old.channels != progress.channels {
                return None;
            }

            let (old_min, old_max) = old.slice(level, boundary, end);
            min.extend_from_slice(old_min);
            max.extend_from_slice(old_max);
        }

        Some(Window {
            bucket,
            channels: progress.channels,
            origin: start as u64 * stride,
            min,
            max,
        })
    }

    fn extend_progress(
        &self,
        recording_id: RecordingId,
        bucket: u32,
        channels: u8,
        min: &[f32],
        max: &[f32],
    ) {
        if min.is_empty() {
            return;
        }

        let mut progress = self.progress.lock();

        let peaks = progress
            .entry(recording_id)
            .or_insert_with(|| Peaks::new(bucket, channels));

        if peaks.bucket != bucket || peaks.channels != channels {
            *peaks = Peaks::new(bucket, channels);
        }

        if let Some(level) = peaks.levels.first_mut() {
            level.min.extend_from_slice(min);
            level.max.extend_from_slice(max);
        }
    }

    fn forget_progress(&self, recording_id: RecordingId) {
        self.progress.lock().remove(&recording_id);
    }

    /// **Forget what was read from another waveform folder.** Moving the
    /// folder must rebuild a summary there rather than keep serving the one
    /// read from the old folder, and a rebuild that failed there may well work
    /// here.
    fn follow(&self, files: &Files) {
        let mut directory = self.directory.lock();

        if *directory == files.peaks_directory {
            return;
        }

        let first = directory.as_os_str().is_empty();
        *directory = files.peaks_directory.clone();
        drop(directory);

        if first {
            return;
        }

        *self.held.lock() = Held::default();
        self.automatic_attempts.lock().clear();
    }

    async fn load(&self, files: Files, recording_id: RecordingId) -> Option<Arc<Peaks>> {
        self.follow(&files);

        if let Some(held) = self.take(recording_id) {
            return Some(held);
        }

        let read = blocking::spawn("track-peaks", move || {
            file::load_peaks(
                files.storage(),
                &files
                    .peaks_path(recording_id)
                    .context("No waveform summary directory")?,
            )
        })
        .await
        .ok()?
        .ok()?;

        let peaks = Arc::new(read);
        self.put(recording_id, peaks.clone());
        Some(peaks)
    }

    /// Always recompute from audio. Return `Ok(false)` if this recording
    /// already has a rebuild running.
    pub(crate) async fn rebuild(
        &self,
        files: Files,
        recording_id: RecordingId,
        file: String,
        format: api::SampleFormat,
        progress: impl FnMut(u64, u64) + Send + 'static,
    ) -> anyhow::Result<bool> {
        if !self.rebuilding.lock().insert(recording_id) {
            return Ok(false);
        }

        // A retry after a failed attempt could still be sitting here.
        self.forget_progress(recording_id);

        self.follow(&files);
        let files_directory = files.peaks_directory.clone();

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(u32, u8, Vec<f32>, Vec<f32>)>();

        let read = {
            blocking::spawn("track-peaks-rebuild", move || {
                let peaks = file::rebuild_peaks_with_progress(
                    files.storage(),
                    &files.directory().join(&file),
                    format,
                    move |bucket, channels, min, max| {
                        let _ = tx.send((bucket, channels, min.to_vec(), max.to_vec()));
                    },
                    progress,
                )?;

                let path = files
                    .peaks_path(recording_id)
                    .context("No waveform summary directory")?;
                file::store_peaks(files.storage(), &path, &peaks)?;

                anyhow::Ok(peaks)
            })
        };

        // Drain concurrently so progress is visible before the rebuild ends.
        let drain = async {
            while let Some((bucket, channels, min, max)) = rx.recv().await {
                self.extend_progress(recording_id, bucket, channels, &min, &max);
            }
        };

        let (outcome, ()) = tokio::join!(read, drain);

        self.rebuilding.lock().remove(&recording_id);
        self.forget_progress(recording_id);

        let peaks = outcome??;

        if *self.directory.lock() == files_directory {
            self.put(recording_id, Arc::new(peaks));
        }

        self.automatic_attempts.lock().remove(&recording_id);
        Ok(true)
    }

    /// Return `Ok(None)` if this recording already has a repair running;
    /// concurrent rewrites would truncate the same repair temporary.
    /// `accept_loss` is revalidated by [`file::repair`].
    pub(crate) async fn repair(
        &self,
        storage: Arc<dyn Storage>,
        directory: PathBuf,
        recording_id: RecordingId,
        file: String,
        accept_loss: Option<wav::LossToken>,
    ) -> anyhow::Result<Option<u64>> {
        if !self.repairing.lock().insert(recording_id) {
            return Ok(None);
        }

        let outcome = blocking::spawn("track-repair", move || {
            file::repair(&*storage, &directory, &file, accept_loss)
        })
        .await;

        self.repairing.lock().remove(&recording_id);

        Ok(Some(outcome??))
    }

    fn take(&self, recording_id: RecordingId) -> Option<Arc<Peaks>> {
        let mut held = self.held.lock();
        let at = held
            .entries
            .iter()
            .position(|(name, _)| *name == recording_id)?;
        let entry = held.entries.remove(at)?;
        let peaks = entry.1.clone();
        held.entries.push_back(entry);
        Some(peaks)
    }

    fn put(&self, recording_id: RecordingId, peaks: Arc<Peaks>) {
        let bytes = peaks.weight();
        let mut held = self.held.lock();

        if let Some(at) = held
            .entries
            .iter()
            .position(|(name, _)| *name == recording_id)
            && let Some((_, existing)) = held.entries.remove(at)
        {
            held.bytes = held.bytes.saturating_sub(existing.weight());
        }

        held.entries.push_back((recording_id, peaks));
        held.bytes = held.bytes.saturating_add(bytes);

        while held.bytes > self.capacity && held.entries.len() > 1 {
            let Some((_, evicted)) = held.entries.pop_front() else {
                break;
            };

            held.bytes = held.bytes.saturating_sub(evicted.weight());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::path::Path;
    use std::sync::Arc;

    use parking_lot::Mutex;

    use super::{Cache, Held, Peaks, RecordingId};
    use crate::testing::peaks_path;
    use crate::tracks::Files;

    fn files(storage: Arc<dyn crate::Storage>, directory: &Path) -> Files {
        Files {
            storage,
            directory: directory.to_owned(),
            peaks_directory: crate::testing::PEAKS.into(),
        }
    }

    #[tokio::test]
    async fn a_window_carries_audio_across_the_whole_take() {
        use crate::storage::{Memory, Storage};
        use crate::tracks::file::{self, PeakWriter};

        const RATE: u64 = 44_100;
        const DIRECTORY: &str = "/takes";
        const STEM: &str = "20260829T120000-1f";

        let mut writer = PeakWriter::new(1);

        for frame in 0..RATE {
            let ramp = ((frame % 2_000) as f32 / 1_000.0) - 1.0;
            writer.push(&[ramp]);
        }

        let peaks = writer.finish();

        let memory = Memory::new();
        let directory = Path::new(DIRECTORY);

        file::store_peaks(&memory, &peaks_path(RecordingId::new(1)), &peaks).expect("a summary");

        let storage: Arc<dyn Storage> = Arc::new(memory);
        let cache = Cache::default();

        for offset in [0u64, 1, 63, 64, 65, 1_000, 4_097] {
            let placement = crate::shared::Placement {
                recording_id: RecordingId::new(1),
                file: file::wav_name(STEM),
                offset,
                len: RATE - offset,
                recording: false,
            };

            let window = cache
                .window(
                    &files(storage.clone(), directory),
                    &placement,
                    512,
                    0,
                    usize::MAX,
                )
                .await
                .expect("a window");

            let holes = window
                .min
                .iter()
                .zip(&window.max)
                .filter(|(min, max)| **min == 0.0 && **max == 0.0)
                .count();

            assert_eq!(
                holes,
                0,
                "a take at offset {offset} is answered with {holes} silent buckets \
                 of {}, and the drawing shows every one of them as quiet audio",
                window.min.len()
            );

            let covered = window.origin + (window.min.len() as u64 * u64::from(window.bucket));

            assert!(
                covered >= offset + placement.len,
                "a take at offset {offset} ending at {} is drawn only as far as {covered}",
                offset + placement.len
            );
        }
    }

    #[tokio::test]
    async fn a_window_reaches_the_end_when_the_lane_clamps_it() {
        use crate::storage::{Memory, Storage};
        use crate::tracks::file::{self, PeakWriter};

        const RATE: u64 = 44_100;
        const DIRECTORY: &str = "/takes";
        const STEM: &str = "20260830T120000-2f";

        let mut writer = PeakWriter::new(1);

        for frame in 0..RATE {
            let ramp = ((frame % 2_000) as f32 / 1_000.0) - 1.0;
            writer.push(&[ramp]);
        }

        let peaks = writer.finish();

        let memory = Memory::new();
        let directory = Path::new(DIRECTORY);

        file::store_peaks(&memory, &peaks_path(RecordingId::new(1)), &peaks).expect("a summary");

        let storage: Arc<dyn Storage> = Arc::new(memory);
        let cache = Cache::default();

        let want = 512u32;
        let stride = u64::from(want);

        for offset in [0u64, 1, 63, 64, 65, 1_000, 4_097] {
            let len = RATE - offset;

            let placement = crate::shared::Placement {
                recording_id: RecordingId::new(1),
                file: file::wav_name(STEM),
                offset,
                len,
                recording: false,
            };

            let to = len.div_ceil(stride) as usize;

            let window = cache
                .window(&files(storage.clone(), directory), &placement, want, 0, to)
                .await
                .expect("a window");

            let covered = window.origin + (window.min.len() as u64 * u64::from(window.bucket));

            assert!(
                covered >= offset + len,
                "a take at offset {offset} ending at {} is drawn only as far as \
                 {covered}, so {} frames of it have no points at all",
                offset + len,
                (offset + len).saturating_sub(covered)
            );
        }
    }

    #[tokio::test]
    async fn a_decimated_take_still_answers_its_second_half() {
        use crate::storage::{Memory, Storage};
        use crate::tracks::file::{self, Level, Peaks};

        const DIRECTORY: &str = "/takes";
        const STEM: &str = "20260901T090000-3f";

        let peaks = Peaks {
            bucket: 128,
            channels: 1,
            levels: vec![Level {
                min: vec![0.0; 50],
                max: vec![0.0; 50],
            }],
        };

        let memory = Memory::new();
        let directory = Path::new(DIRECTORY);

        file::store_peaks(&memory, &peaks_path(RecordingId::new(1)), &peaks).expect("a summary");

        let storage: Arc<dyn Storage> = Arc::new(memory);
        let cache = Cache::default();

        let placement = crate::shared::Placement {
            recording_id: RecordingId::new(1),
            file: file::wav_name(STEM),
            offset: 0,
            len: 6_400,
            recording: false,
        };

        let want = 64u32;

        let window = cache
            .window(&files(storage, directory), &placement, want, 50, 100)
            .await
            .expect("a window");

        assert!(
            !window.min.is_empty(),
            "the back half of a decimated take answered with nothing, which \
             draws flat and never redraws"
        );
    }

    #[tokio::test]
    async fn a_rebuild_in_progress_splices_fresh_data_over_the_old() {
        use crate::storage::{Memory, Storage};
        use crate::tracks::file::{self, PeakWriter};

        const DIRECTORY: &str = "/takes";
        const STEM: &str = "20260902T090000-4f";
        const BUCKETS: usize = 256;
        const REBUILT: usize = 64;

        let mut writer = PeakWriter::new(1);

        for _ in 0..BUCKETS {
            writer.push(&[-1.0; api::PEAK_BUCKET as usize]);
        }

        let old = writer.finish();

        let memory = Memory::new();
        let directory = Path::new(DIRECTORY);

        file::store_peaks(&memory, &peaks_path(RecordingId::new(1)), &old).expect("a summary");

        let storage: Arc<dyn Storage> = Arc::new(memory);
        let cache = Cache::default();
        let file = file::wav_name(STEM);

        // What a rebuild reading the same take would have reported so far --
        // a different value, so the splice is easy to tell apart.
        cache.extend_progress(
            RecordingId::new(1),
            old.bucket,
            old.channels,
            &vec![1.0; REBUILT],
            &vec![1.0; REBUILT],
        );

        let placement = crate::shared::Placement {
            recording_id: RecordingId::new(1),
            file: file.clone(),
            offset: 0,
            len: (BUCKETS * api::PEAK_BUCKET as usize) as u64,
            recording: false,
        };

        let window = cache
            .rebuilding_window(
                &files(storage, directory),
                &placement,
                api::PEAK_BUCKET,
                0,
                BUCKETS,
            )
            .await
            .expect("a spliced window");

        assert_eq!(window.min.len(), BUCKETS);
        assert!(
            window.min[..REBUILT].iter().all(|&v| v == 1.0),
            "the rebuilt prefix should be the fresh data: {:?}",
            &window.min[..REBUILT]
        );
        assert!(
            window.min[REBUILT..].iter().all(|&v| v == -1.0),
            "the rest should still be the stored summary: {:?}",
            &window.min[REBUILT..]
        );
    }

    #[tokio::test]
    async fn nothing_rebuilding_answers_nothing_from_rebuilding_window() {
        use crate::storage::{Memory, Storage};

        let memory = Memory::new();
        let storage: Arc<dyn Storage> = Arc::new(memory);
        let cache = Cache::default();

        let placement = crate::shared::Placement {
            recording_id: RecordingId::new(1),
            file: "20260903T090000-5f.wav".to_owned(),
            offset: 0,
            len: 6_400,
            recording: false,
        };

        let window = cache
            .rebuilding_window(&files(storage, Path::new("/takes")), &placement, 64, 0, 100)
            .await;

        assert!(window.is_none());
    }

    #[tokio::test]
    async fn waveform_cache_follows_identity_across_names_and_separates_same_names() {
        use crate::storage::{Memory, Storage};

        let cache = Cache::default();
        let first = RecordingId::new(1);
        let second = RecordingId::new(2);
        let old = peaks(1);
        let other = peaks(2);
        cache.put(first, old.clone());
        cache.put(second, other.clone());
        let storage: Arc<dyn Storage> = Arc::new(Memory::new());

        for (id, _name, expected) in [
            (first, "original.wav", &old),
            (first, "renamed.wav", &old),
            (second, "original.wav", &other),
        ] {
            let loaded = cache
                .load(files(storage.clone(), Path::new("/takes")), id)
                .await
                .unwrap();
            assert!(Arc::ptr_eq(&loaded, expected));
        }
    }

    #[tokio::test]
    async fn rebuild_progress_follows_identity_and_does_not_leak_to_other_recordings() {
        use crate::storage::Memory;

        let cache = Cache::default();
        cache.extend_progress(RecordingId::new(1), 64, 1, &[-0.5], &[0.5]);
        let mut placement = crate::shared::Placement {
            recording_id: RecordingId::new(1),
            file: "renamed.wav".into(),
            offset: 0,
            len: 64,
            recording: false,
        };
        let window = cache
            .rebuilding_window(
                &files(Arc::new(Memory::new()), Path::new("/takes")),
                &placement,
                64,
                0,
                1,
            )
            .await
            .unwrap();
        assert_eq!(window.min, [-0.5]);
        placement.recording_id = RecordingId::new(2);
        assert!(
            cache
                .rebuilding_window(
                    &files(Arc::new(Memory::new()), Path::new("/takes")),
                    &placement,
                    64,
                    0,
                    1
                )
                .await
                .is_none()
        );
    }

    #[tokio::test]
    async fn operation_guards_follow_identity_across_names_and_allow_other_ids() {
        use crate::storage::Memory;

        let cache = Cache::default();
        let first = RecordingId::new(1);
        let second = RecordingId::new(2);
        cache.rebuilding.lock().insert(first);
        cache.repairing.lock().insert(first);
        let storage = Arc::new(Memory::new());
        assert!(
            !cache
                .rebuild(
                    files(storage.clone(), Path::new("/takes")),
                    first,
                    "renamed.wav".into(),
                    api::SampleFormat::Float32,
                    |_, _| {}
                )
                .await
                .unwrap()
        );
        assert_eq!(
            cache
                .repair(
                    storage.clone(),
                    "/takes".into(),
                    first,
                    "renamed.wav".into(),
                    None
                )
                .await
                .unwrap(),
            None
        );
        assert!(
            cache
                .rebuild(
                    files(storage.clone(), Path::new("/takes")),
                    second,
                    "renamed.wav".into(),
                    api::SampleFormat::Float32,
                    |_, _| {}
                )
                .await
                .is_err()
        );
        assert!(
            cache
                .repair(storage, "/takes".into(), second, "renamed.wav".into(), None)
                .await
                .is_err()
        );
        assert!(!cache.rebuilding.lock().contains(&second));
        assert!(!cache.repairing.lock().contains(&second));
    }

    fn cache(bytes: usize) -> Cache {
        Cache {
            operations: Arc::default(),
            held: Mutex::new(Held::default()),
            capacity: bytes,
            rebuilding: Mutex::new(HashSet::new()),
            progress: Mutex::new(HashMap::new()),
            repairing: Mutex::new(HashSet::new()),
            automatic_attempts: Mutex::new(HashSet::new()),
            directory: Mutex::new(std::path::PathBuf::new()),
        }
    }

    fn peaks(buckets: usize) -> Arc<Peaks> {
        let mut peaks = Peaks::new(64, 1);

        if let Some(level) = peaks.levels.first_mut() {
            level.min = vec![0.0; buckets];
            level.max = vec![0.0; buckets];
        }

        Arc::new(peaks)
    }

    #[test]
    fn the_least_recently_used_summary_is_the_one_that_goes() {
        let cache = cache(1_000);
        let each = 50;

        cache.put(RecordingId::new(1), peaks(each));
        cache.put(RecordingId::new(2), peaks(each));

        assert!(cache.take(RecordingId::new(2)).is_some(), "both fit");

        assert!(cache.take(RecordingId::new(1)).is_some());

        cache.put(RecordingId::new(3), peaks(each));

        assert!(cache.take(RecordingId::new(2)).is_none(), "the oldest went");
        assert!(
            cache.take(RecordingId::new(1)).is_some(),
            "and the one in use stayed"
        );
        assert!(cache.take(RecordingId::new(3)).is_some());
    }

    #[test]
    fn a_summary_read_twice_is_held_once() {
        let cache = cache(1_000);

        cache.put(RecordingId::new(1), peaks(20));
        cache.put(RecordingId::new(1), peaks(20));

        let held = cache.held.lock();

        assert_eq!(held.entries.len(), 1);
        assert_eq!(held.bytes, peaks(20).weight());
    }

    #[test]
    fn the_one_that_was_just_asked_for_is_never_the_one_evicted() {
        let cache = cache(8);

        cache.put(RecordingId::new(4), peaks(1_000));

        assert!(cache.take(RecordingId::new(4)).is_some());
    }

    #[tokio::test]
    async fn a_second_repair_of_the_same_file_answers_nothing() {
        use crate::storage::{Memory, Storage};
        use crate::tracks::wav;

        let spec = wav::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: wav::SampleFormat::Float,
        };

        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = wav::Writer::new(&mut cursor, spec).unwrap();
            for n in 0..40 {
                writer.write_sample(n as f32).unwrap();
            }
            writer.finalize().unwrap();
        }
        let mut bytes = cursor.into_inner();
        // A wrapped header, the same fixture shape `file::repair`'s own tests
        // use -- what actually gives this repair work to do.
        let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
        bytes[data_at + 4..data_at + 8].copy_from_slice(&4u32.to_le_bytes());

        let memory = Memory::new();
        let directory = Path::new("/takes").to_path_buf();
        memory.write(&directory.join("take.wav"), &bytes).unwrap();

        let storage: Arc<dyn Storage> = Arc::new(memory);
        let cache = Cache::default();

        let a = cache.repair(
            storage.clone(),
            directory.clone(),
            RecordingId::new(1),
            "take.wav".to_string(),
            None,
        );
        let b = cache.repair(
            storage.clone(),
            directory.clone(),
            RecordingId::new(1),
            "take.wav".to_string(),
            None,
        );

        let (a, b) = tokio::join!(a, b);
        let a = a.unwrap();
        let b = b.unwrap();

        assert!(
            a.is_some() != b.is_some(),
            "exactly one of the two concurrent repairs should have run: {a:?} {b:?}"
        );

        assert_eq!(
            a.or(b),
            Some(40),
            "the one that ran should have fixed the take"
        );
    }
}
