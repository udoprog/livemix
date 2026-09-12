//! Where a take's waveform comes from, and the only place it is read.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;

use crate::shared::Placement;
use crate::storage::Storage;

use super::file::{self, Peaks};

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
    held: Mutex<Held>,
    capacity: usize,
    /// Files a forced rebuild is already reading, so a second request for the
    /// same one answers rather than reading the audio twice at once.
    rebuilding: Mutex<HashSet<String>>,
}

impl Default for Cache {
    #[inline]
    fn default() -> Self {
        Self {
            held: Mutex::new(Held::default()),
            capacity: CAPACITY,
            rebuilding: Mutex::new(HashSet::new()),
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
    ) -> anyhow::Result<bool> {
        if !self.rebuilding.lock().insert(file.clone()) {
            return Ok(false);
        }

        let outcome = {
            let file = file.clone();
            let directory = directory.clone();

            blocking::spawn("track-peaks-rebuild", move || {
                let peaks = file::rebuild_peaks(&*storage, &directory.join(&file), format)?;

                let stem = Path::new(&file)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&file);

                file::store_peaks(&*storage, &directory, stem, &peaks)?;

                anyhow::Ok(peaks)
            })
            .await
        };

        self.rebuilding.lock().remove(&file);

        let peaks = outcome??;
        self.put(file, Arc::new(peaks));
        Ok(true)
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
    use std::collections::HashSet;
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

    /// A cache holding `bytes` of summary. Small, so the tests are about the
    /// rule rather than about allocating tens of megabytes to watch it work.
    fn cache(bytes: usize) -> Cache {
        Cache {
            held: Mutex::new(Held::default()),
            capacity: bytes,
            rebuilding: Mutex::new(HashSet::new()),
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
}
