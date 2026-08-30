//! Where a take's waveform comes from, and the only place it is read.

use std::collections::VecDeque;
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
}

impl Default for Cache {
    #[inline]
    fn default() -> Self {
        Self {
            held: Mutex::new(Held::default()),
            capacity: CAPACITY,
        }
    }
}

impl Cache {
    /// The stretch of a take's waveform a lane asked for.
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

        // Which resolution answers this zoom, and how long a bucket of it is.
        // Everything below is counted in *that* level's buckets, since that is
        // what the client is holding.
        let level = peaks.level_for(want);
        let stride = peaks.bucket_at(level);
        let bucket = u64::from(stride.max(1));

        // Sliced to *this* take's stretch of the recording. After a cut two
        // takes name one file at different offsets, and a half drawn from the
        // whole of it would be showing audio it does not play.
        // Both ends are frames of the *recording*, rounded outwards: the first
        // bucket the take begins inside, and the last one it ends inside. `end`
        // counted the take's own buckets from a truncated start instead, which
        // falls a bucket short of the last frame whenever the offset is not a
        // whole number of buckets - which is every take that has been cut or had
        // its near edge pulled.
        let start = (placement.offset / bucket) as usize;
        let end = (placement.offset + placement.len).div_ceil(bucket) as usize;

        // Whichever ends sooner: the take, or the window the lane can actually
        // see. A take longer than the view is drawn through a hole, and sending
        // the whole of it at a resolution chosen for that hole is the one thing
        // the levels exist to avoid.
        //
        // **Counted from where the take starts, not from the bucket it starts
        // inside.** `to` is the lane's own count of the take's buckets, and
        // `start` is rounded *down* to a boundary the take may begin after -- so
        // adding one to the other stopped up to a bucket short of the end for
        // every take whose offset is not a whole number of buckets. Rounded
        // outwards for the same reason `end` above is, and the two now agree
        // about where the take begins.
        //
        // Saturating throughout: `to` is `usize::MAX` where the lane wants the
        // whole take, which is a count of buckets rather than a number to
        // multiply out.
        let clamp = placement
            .offset
            .saturating_add((to as u64).saturating_mul(bucket))
            .div_ceil(bucket) as usize;

        let end = end.min(clamp);

        let (min, max) = peaks.slice(level, start + from, end);

        // Which frame of the recording the first bucket handed back begins at.
        // Absolute rather than relative to the take, so what comes back says
        // what it is an answer about: a take resized since it asked would
        // otherwise have this placed against an offset it no longer has.
        //
        // Note the division above is a *truncation*: the bucket a take starts
        // inside began up to a bucket before the take did.
        let origin = (start + from) as u64 * bucket;

        Some(Window {
            bucket: stride,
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
        let bytes = weight(&peaks);
        let mut held = self.held.lock();

        // A second reader may have put the same file in while this one was
        // reading it; both are the same summary, so what matters is only that
        // the byte count does not count it twice.
        if let Some(at) = held.entries.iter().position(|(name, _)| *name == file)
            && let Some((_, existing)) = held.entries.remove(at)
        {
            held.bytes = held.bytes.saturating_sub(weight(&existing));
        }

        held.entries.push_back((file, peaks));
        held.bytes = held.bytes.saturating_add(bytes);

        // Never below one entry, whatever it weighs: a single summary larger
        // than the whole cache is still the summary that was just asked for, and
        // evicting it would be a read on every redraw of the one take somebody
        // is working on.
        while held.bytes > self.capacity && held.entries.len() > 1 {
            let Some((_, evicted)) = held.entries.pop_front() else {
                break;
            };

            held.bytes = held.bytes.saturating_sub(weight(&evicted));
        }
    }
}

/// About how much memory one summary is holding.
fn weight(peaks: &Peaks) -> usize {
    peaks
        .levels
        .iter()
        .map(|level| (level.min.len() + level.max.len()) * size_of::<f32>())
        .sum()
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use parking_lot::Mutex;

    use super::{Cache, Held, Peaks, weight};

    /// **A take drawn over a stretch of a recording carries audio all the way
    /// across it**, whatever its offset.
    ///
    /// The drawing has no way of saying "no summary here": a column the answer
    /// does not cover keeps the zero it starts at and is drawn at the mid-line,
    /// which is what real silence looks like. So a hole in the middle of an
    /// answer reaches a reader as a stretch of quiet audio, and the only place
    /// it can be caught is here.
    #[tokio::test]
    async fn a_window_carries_audio_across_the_whole_take() {
        use crate::storage::{Memory, Storage};
        use crate::tracks::file::{self, PeakWriter};

        const RATE: u64 = 44_100;
        const DIRECTORY: &str = "/takes";
        const STEM: &str = "20260829T120000-1f";

        // A sawtooth, as the browser fixture writes: every bucket of it spans
        // several periods, so no bucket of a summary built from it can honestly
        // come back at zero.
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

        // Every offset across one bucket, since what is suspected is arithmetic
        // that only goes wrong where a take does not begin on a boundary --
        // which is every take that has been cut or had its near edge pulled.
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

            // **And it reaches the take's last frame.** The two ends are
            // computed differently -- one rounds down to a bucket, the other
            // used to count the take's own buckets from that rounded start --
            // so a take whose offset is not a whole number of buckets was
            // answered a bucket short of where it ends. The view clamp hides
            // this everywhere but here, where nothing is clamping.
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
    ///
    /// The clamp added the lane's count to `start`, and the two are counted from
    /// different places. `start` is the bucket the take *begins inside*, rounded
    /// down, so it sits up to a bucket before the take does; the lane's `to`
    /// counts buckets from where the take actually starts. Adding one to the
    /// other therefore stopped up to a bucket short of the end -- for every take
    /// whose offset is not a whole number of buckets, which is every take that
    /// has been cut or had an edge pulled.
    ///
    /// It is the same "round both ends outwards" rule `end` already keeps, and
    /// the drawing shows the shortfall as a stretch of the take with no points
    /// on it at all: `waveform::drawn_buckets` stops at the buckets it holds.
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

        // The bucket a lane asks at, and the count it asks with: `Tracks::ask_for`
        // measures the take's own frames, so this is that arithmetic and not a
        // number chosen to fail.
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

    /// A cache holding `bytes` of summary. Small, so the tests are about the
    /// rule rather than about allocating tens of megabytes to watch it work.
    fn cache(bytes: usize) -> Cache {
        Cache {
            held: Mutex::new(Held::default()),
            capacity: bytes,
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
        // Two fifths of the cache each, so two fit beside each other and three
        // do not.
        let cache = cache(1_000);
        let each = 50;

        cache.put("a.wav".to_string(), peaks(each));
        cache.put("b.wav".to_string(), peaks(each));

        assert!(cache.take("b.wav").is_some(), "both fit");

        // Touching `a` makes it the newest, so `b` is what goes.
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
        assert_eq!(held.bytes, weight(&peaks(20)));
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
