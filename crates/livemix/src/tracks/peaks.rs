//! Where a take's waveform comes from, and the only place it is read.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;

use crate::shared::Placement;
use crate::storage::Storage;

use super::file::{self, Peaks};
use super::wav;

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
    entries: VecDeque<(String, Arc<Peaks>)>,
    bytes: usize,
}

/// The disk side of a waveform, and what has been read from it lately.
pub(crate) struct Cache {
    pub(crate) operations: Arc<super::operations::Operations>,
    held: Mutex<Held>,
    capacity: usize,
    /// Files a forced rebuild is already reading, so a second request for the
    /// same one answers rather than reading the audio twice at once.
    rebuilding: Mutex<HashSet<String>>,
    /// How far a running rebuild has gotten, for whichever files are being
    /// rebuilt -- the finest level only, grown as [`file::rebuild_peaks`]
    /// reads through the audio. See [`Self::rebuilding_window`].
    progress: Mutex<HashMap<String, Peaks>>,
    /// Files a repair is already rewriting, so a second request for the same
    /// one answers rather than racing it -- two repairs of one file would
    /// both create the same `<file>.repair` temporary, each truncating the
    /// other's write, and both rename it over the original. See
    /// [`Self::repair`].
    repairing: Mutex<HashSet<String>>,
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
        }
    }
}

impl Cache {
    /// The stretch of a take's waveform a lane asked for. `from` and `to` are
    /// counted in buckets of `want`, not of the coarser bucket a decimated
    /// take's own summary may hold -- reading them as the same thing lands
    /// past the end of the data instead of on the frames asked for.
    pub(crate) async fn window(
        &self,
        storage: Arc<dyn Storage>,
        directory: &Path,
        placement: &Placement,
        want: u32,
        from: usize,
        to: usize,
    ) -> Option<Window> {
        if directory.as_os_str().is_empty() || placement.file.is_empty() {
            return None;
        }

        let peaks = self
            .load(
                storage,
                directory.to_owned(),
                placement.file.clone(),
                placement.format,
            )
            .await?;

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

    /// The stretch of a take's waveform a lane asked for, while a rebuild of
    /// it is still running: whatever the rebuild has recomputed so far,
    /// backed by the stored summary for the rest of the window -- so a
    /// rebuild that fails partway never draws a gap where fresh data was
    /// going to be, only the picture that was already there.
    ///
    /// `None` when `placement.file` has no rebuild running right now, or when
    /// the rebuild in progress and the stored summary disagree about their
    /// finest bucket or channel count -- a take long enough to have decimated
    /// once already, caught mid a second rebuild that has not decimated yet
    /// in turn. Either way the caller falls back to [`Self::window`], which
    /// reads only the stored summary.
    pub(crate) async fn rebuilding_window(
        &self,
        storage: Arc<dyn Storage>,
        directory: &Path,
        placement: &Placement,
        want: u32,
        from: usize,
        to: usize,
    ) -> Option<Window> {
        let progress = self.progress.lock().get(&placement.file).cloned()?;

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
            let old = self
                .load(
                    storage,
                    directory.to_owned(),
                    placement.file.clone(),
                    placement.format,
                )
                .await?;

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

    /// Fold a rebuild's newly-closed buckets into whatever it has recomputed
    /// so far for `file`.
    fn extend_progress(&self, file: &str, bucket: u32, channels: u8, min: &[f32], max: &[f32]) {
        if min.is_empty() {
            return;
        }

        let mut progress = self.progress.lock();

        let peaks = progress
            .entry(file.to_owned())
            .or_insert_with(|| Peaks::new(bucket, channels));

        if peaks.bucket != bucket || peaks.channels != channels {
            *peaks = Peaks::new(bucket, channels);
        }

        if let Some(level) = peaks.levels.first_mut() {
            level.min.extend_from_slice(min);
            level.max.extend_from_slice(max);
        }
    }

    /// Forget a rebuild's progress, either because it is done or because
    /// nothing is running for `file` and there is nothing to reset.
    fn forget_progress(&self, file: &str) {
        self.progress.lock().remove(file);
    }

    /// One recording's summary, from memory if it is there and from the disk if
    /// it is not.
    async fn load(
        &self,
        storage: Arc<dyn Storage>,
        directory: PathBuf,
        file: String,
        format: api::SampleFormat,
    ) -> Option<Arc<Peaks>> {
        if let Some(held) = self.take(&file) {
            return Some(held);
        }

        let read = {
            let file = file.clone();

            blocking::spawn("track-peaks", move || {
                file::load_peaks(&*storage, &directory, &file, format)
            })
            .await
            .ok()?
            .ok()?
        };

        let peaks = Arc::new(read);
        self.put(file, peaks.clone());
        Some(peaks)
    }

    /// Recompute one recording's summary from its audio, on request, and
    /// replace whatever the disk and this cache hold for it. Unlike
    /// [`Self::load`], this always reads the audio, even when a `.peaks` file
    /// already exists and reads back fine.
    ///
    /// `Ok(false)` when a rebuild of this file is already running: the
    /// caller's request changes nothing rather than reading the audio a
    /// second time alongside the first.
    pub(crate) async fn rebuild(
        &self,
        storage: Arc<dyn Storage>,
        directory: PathBuf,
        file: String,
        format: api::SampleFormat,
        progress: impl FnMut(u64, u64) + Send + 'static,
    ) -> anyhow::Result<bool> {
        if !self.rebuilding.lock().insert(file.clone()) {
            return Ok(false);
        }

        // A retry after a failed attempt could still be sitting here.
        self.forget_progress(&file);

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(u32, u8, Vec<f32>, Vec<f32>)>();

        let read = {
            let file = file.clone();
            let directory = directory.clone();

            blocking::spawn("track-peaks-rebuild", move || {
                let peaks = file::rebuild_peaks_with_progress(
                    &*storage,
                    &directory.join(&file),
                    format,
                    move |bucket, channels, min, max| {
                        let _ = tx.send((bucket, channels, min.to_vec(), max.to_vec()));
                    },
                    progress,
                )?;

                let stem = Path::new(&file)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&file);

                file::store_peaks(&*storage, &directory, stem, &peaks)?;

                anyhow::Ok(peaks)
            })
        };

        // Draining `rx` alongside the blocking read is what actually
        // publishes progress as it happens rather than all at once at the
        // end -- `tx` is dropped, and this loop ends with it, the moment
        // `rebuild_peaks` returns inside the task above, win or lose.
        let drain = async {
            while let Some((bucket, channels, min, max)) = rx.recv().await {
                self.extend_progress(&file, bucket, channels, &min, &max);
            }
        };

        let (outcome, ()) = tokio::join!(read, drain);

        self.rebuilding.lock().remove(&file);
        self.forget_progress(&file);

        let peaks = outcome??;
        self.put(file, Arc::new(peaks));
        Ok(true)
    }

    /// Rewrite one take's WAV from the audio really in it, guarded against a
    /// second repair of the same file racing this one: both would otherwise
    /// build the same `<file>.repair` temporary and rename it over the
    /// original, and a truncated race between the two can destroy the take.
    ///
    /// `Ok(None)` when a repair of this file is already running -- the
    /// caller's request changes nothing, the same shape [`Self::rebuild`]
    /// answers a second concurrent rebuild with.
    ///
    /// `accept_loss` carries through to [`file::repair`] unchanged: `None`
    /// for an ordinary, data-preserving repair, `Some(token)` to authorize
    /// the loss-accepting rewrite `token` was previewed for. See
    /// [`file::repair`]'s own doc comment for how that token is revalidated.
    pub(crate) async fn repair(
        &self,
        storage: Arc<dyn Storage>,
        directory: PathBuf,
        file: String,
        accept_loss: Option<wav::LossToken>,
    ) -> anyhow::Result<Option<u64>> {
        if !self.repairing.lock().insert(file.clone()) {
            return Ok(None);
        }

        let outcome = {
            let file = file.clone();
            blocking::spawn("track-repair", move || {
                file::repair(&*storage, &directory, &file, accept_loss)
            })
            .await
        };

        self.repairing.lock().remove(&file);

        Ok(Some(outcome??))
    }

    /// What is held for `file`, moved to the newest end because it has just been
    /// used. That move is the whole of what makes this least-*recently*-used
    /// rather than least-recently-read.
    fn take(&self, file: &str) -> Option<Arc<Peaks>> {
        let mut held = self.held.lock();
        let at = held.entries.iter().position(|(name, _)| name == file)?;
        let entry = held.entries.remove(at)?;
        let peaks = entry.1.clone();
        held.entries.push_back(entry);
        Some(peaks)
    }

    /// Keep a summary, giving up the oldest until what is held fits.
    fn put(&self, file: String, peaks: Arc<Peaks>) {
        let bytes = peaks.weight();
        let mut held = self.held.lock();

        if let Some(at) = held.entries.iter().position(|(name, _)| *name == file)
            && let Some((_, existing)) = held.entries.remove(at)
        {
            held.bytes = held.bytes.saturating_sub(existing.weight());
        }

        held.entries.push_back((file, peaks));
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

    use super::{Cache, Held, Peaks};

    /// **A take drawn over a stretch of a recording carries audio all the way
    /// across it**, whatever its offset.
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

        file::store_peaks(&memory, directory, STEM, &peaks).expect("a summary");

        let storage: Arc<dyn Storage> = Arc::new(memory);
        let cache = Cache::default();

        for offset in [0u64, 1, 63, 64, 65, 1_000, 4_097] {
            let placement = crate::shared::Placement {
                file: file::wav_name(STEM),
                format: api::SampleFormat::Float32,
                offset,
                len: RATE - offset,
                recording: false,
            };

            let window = cache
                .window(storage.clone(), directory, &placement, 512, 0, usize::MAX)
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

    /// **A take is answered to its last frame when the lane clamps the window
    /// too**, which is every real request: `to` is `usize::MAX` only in the test
    /// above.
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

        file::store_peaks(&memory, directory, STEM, &peaks).expect("a summary");

        let storage: Arc<dyn Storage> = Arc::new(memory);
        let cache = Cache::default();

        let want = 512u32;
        let stride = u64::from(want);

        for offset in [0u64, 1, 63, 64, 65, 1_000, 4_097] {
            let len = RATE - offset;

            let placement = crate::shared::Placement {
                file: file::wav_name(STEM),
                format: api::SampleFormat::Float32,
                offset,
                len,
                recording: false,
            };

            let to = len.div_ceil(stride) as usize;

            let window = cache
                .window(storage.clone(), directory, &placement, want, 0, to)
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

    /// **A decimated take still answers about its second half.** A recording
    /// long enough to have crossed `LIVE_MAX_BUCKETS` once while it was being
    /// written has a finest bucket of 128 frames, not `PEAK_BUCKET`'s 64 -- but
    /// a lane asking about it has no way to know that in advance, and always
    /// counts `from`/`to` in the resolution it asked for. Indexing the slice as
    /// though `from`/`to` were already counted in the take's *actual* bucket
    /// lands on or past the end of the data for anything but the first ask, and
    /// answers empty rather than the frames that were asked for.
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

        file::store_peaks(&memory, directory, STEM, &peaks).expect("a summary");

        let storage: Arc<dyn Storage> = Arc::new(memory);
        let cache = Cache::default();

        let placement = crate::shared::Placement {
            file: file::wav_name(STEM),
            format: api::SampleFormat::Float32,
            offset: 0,
            len: 6_400,
            recording: false,
        };

        let want = 64u32;

        let window = cache
            .window(storage, directory, &placement, want, 50, 100)
            .await
            .expect("a window");

        assert!(
            !window.min.is_empty(),
            "the back half of a decimated take answered with nothing, which \
             draws flat and never redraws"
        );
    }

    /// **A rebuild in progress answers with its own data for the stretch it
    /// has reached, and the stored summary for the rest of it** -- the lane
    /// draws over itself progressively as the boundary moves, rather than
    /// sitting on the old picture until the rebuild's one reply swaps the
    /// whole thing at once.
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

        file::store_peaks(&memory, directory, STEM, &old).expect("a summary");

        let storage: Arc<dyn Storage> = Arc::new(memory);
        let cache = Cache::default();
        let file = file::wav_name(STEM);

        // What a rebuild reading the same take would have reported so far --
        // a different value, so the splice is easy to tell apart.
        cache.extend_progress(
            &file,
            old.bucket,
            old.channels,
            &vec![1.0; REBUILT],
            &vec![1.0; REBUILT],
        );

        let placement = crate::shared::Placement {
            file: file.clone(),
            format: api::SampleFormat::Float32,
            offset: 0,
            len: (BUCKETS * api::PEAK_BUCKET as usize) as u64,
            recording: false,
        };

        let window = cache
            .rebuilding_window(storage, directory, &placement, api::PEAK_BUCKET, 0, BUCKETS)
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

    /// **A rebuild that has not been asked about yet answers with nothing but
    /// the stored summary** -- [`Cache::rebuilding_window`] itself returns
    /// `None` for a file nothing is rebuilding, so the caller falls back to
    /// [`Cache::window`] unchanged.
    #[tokio::test]
    async fn nothing_rebuilding_answers_nothing_from_rebuilding_window() {
        use crate::storage::{Memory, Storage};

        let memory = Memory::new();
        let storage: Arc<dyn Storage> = Arc::new(memory);
        let cache = Cache::default();

        let placement = crate::shared::Placement {
            file: "20260903T090000-5f.wav".to_owned(),
            format: api::SampleFormat::Float32,
            offset: 0,
            len: 6_400,
            recording: false,
        };

        let window = cache
            .rebuilding_window(storage, Path::new("/takes"), &placement, 64, 0, 100)
            .await;

        assert!(window.is_none());
    }

    /// A cache holding `bytes` of summary. Small, so the tests are about the
    /// rule rather than about allocating tens of megabytes to watch it work.
    fn cache(bytes: usize) -> Cache {
        Cache {
            operations: Arc::default(),
            held: Mutex::new(Held::default()),
            capacity: bytes,
            rebuilding: Mutex::new(HashSet::new()),
            progress: Mutex::new(HashMap::new()),
            repairing: Mutex::new(HashSet::new()),
        }
    }

    /// A summary of `buckets` mono buckets, which is `buckets * 8` bytes.
    fn peaks(buckets: usize) -> Arc<Peaks> {
        let mut peaks = Peaks::new(64, 1);

        if let Some(level) = peaks.levels.first_mut() {
            level.min = vec![0.0; buckets];
            level.max = vec![0.0; buckets];
        }

        Arc::new(peaks)
    }

    /// **The oldest goes, and using one makes it the newest.** Least *recently
    /// used* and not least recently read: a lane redrawing the take somebody is
    /// working on has to keep it, however many others have been looked at since
    /// it was first read.
    #[test]
    fn the_least_recently_used_summary_is_the_one_that_goes() {
        let cache = cache(1_000);
        let each = 50;

        cache.put("a.wav".to_string(), peaks(each));
        cache.put("b.wav".to_string(), peaks(each));

        assert!(cache.take("b.wav").is_some(), "both fit");

        assert!(cache.take("a.wav").is_some());

        cache.put("c.wav".to_string(), peaks(each));

        assert!(cache.take("b.wav").is_none(), "the oldest went");
        assert!(cache.take("a.wav").is_some(), "and the one in use stayed");
        assert!(cache.take("c.wav").is_some());
    }

    /// The same file read twice is one entry, and is counted once.
    #[test]
    fn a_summary_read_twice_is_held_once() {
        let cache = cache(1_000);

        cache.put("a.wav".to_string(), peaks(20));
        cache.put("a.wav".to_string(), peaks(20));

        let held = cache.held.lock();

        assert_eq!(held.entries.len(), 1);
        assert_eq!(held.bytes, peaks(20).weight());
    }

    /// **One summary larger than the whole cache is still kept.** It is the one
    /// that was just asked for, and giving it up is a read on every redraw of
    /// the take somebody is actually working on.
    #[test]
    fn the_one_that_was_just_asked_for_is_never_the_one_evicted() {
        let cache = cache(8);

        cache.put("huge.wav".to_string(), peaks(1_000));

        assert!(cache.take("huge.wav").is_some());
    }

    /// **Two repairs of the same file never both run.** `tokio::join!` polls
    /// both futures' synchronous prefix -- the guard's own `insert` -- before
    /// either reaches its first real `.await`, so the second is guaranteed to
    /// see the first already holding the file rather than racing it. Two
    /// repairs racing would both build the same `<file>.repair` temporary,
    /// each truncating the other's write, and both rename it over the
    /// original -- exactly what this guard exists to rule out.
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
            "take.wav".to_string(),
            None,
        );
        let b = cache.repair(
            storage.clone(),
            directory.clone(),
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
