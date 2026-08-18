//! Where a take's waveform comes from, and the only place it is read.
//!
//! **One door, so there is one place the filesystem is touched.** Answering a
//! lane's request is three things stitched together — read a summary, pick the
//! level the zoom asked for, slice it to the stretch this take plays — and the
//! first of those is a file open, a decode, and sometimes a whole WAV read to
//! rebuild a sidecar that is missing. Spread across the websocket handler, that
//! was disk work in the middle of the code that answers a socket, and no place
//! to put a cache even if one were wanted.
//!
//! **And a cache is wanted.** A lane redraws whenever it is zoomed, scrolled or
//! resized, and every one of those is the same file read again — a take's
//! summary does not change, because nothing here ever rewrites a recording. The
//! cache is therefore *only* a cache in the sense the rest of livemix uses the
//! word: losing it costs a read, and holding it can never be wrong.
//!
//! It is bounded by **bytes** rather than by entries, because a summary is as
//! long as the take: an hour of stereo is tens of megabytes and eight of them
//! would be a cache larger than everything else the server holds put together.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;

use crate::shared::Placement;
use crate::storage::Storage;

use super::file::{self, Peaks};

/// How much of the disk's waveforms is worth keeping in memory.
///
/// Sixty-four megabytes is about forty minutes of stereo at the finest level,
/// which covers the takes a lane is being worked on and gives the rest up. Small
/// against what an export holds and large against a redraw, which is the trade
/// this is here to make.
const CAPACITY: usize = 64 * 1024 * 1024;

/// A take's waveform, at the resolution and over the window that was asked for.
pub(crate) struct Window {
    /// How many frames each pair covers, which is the level that answered.
    pub(crate) bucket: u32,
    pub(crate) channels: u8,
    /// Which frame *of the recording* the first bucket begins at; see
    /// [`api::SnippetPeaksResponse::origin`].
    pub(crate) origin: u64,
    pub(crate) min: Vec<f32>,
    pub(crate) max: Vec<f32>,
}

/// Every summary read from the disk lately, newest last.
#[derive(Default)]
struct Held {
    /// Keyed by the recording's file name, which is what a summary belongs to: a
    /// cut leaves two takes over one file, and both are drawn from this one
    /// entry.
    entries: VecDeque<(String, Arc<Peaks>)>,
    bytes: usize,
}

/// The disk side of a waveform, and what has been read from it lately.
pub(crate) struct Cache {
    held: Mutex<Held>,
    /// How many bytes of summary are worth holding; see [`CAPACITY`], which is
    /// what every one of these is built with outside a test.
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
    ///
    /// `want` is the coarsest bucket the asker can draw with, and `from`/`to`
    /// are the window it wants counted in buckets of the level that answers;
    /// see [`api::SnippetPeaksRequest`].
    ///
    /// `None` for a recording with no file, one that cannot be read, and a
    /// server with nowhere to keep recordings — all three are "there is no
    /// waveform" rather than errors, and a lane draws a take with none as a flat
    /// block rather than refusing to draw it.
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
        let start = (placement.offset / bucket) as usize;
        let end = start + (placement.len.div_ceil(bucket)) as usize;

        // Whichever ends sooner: the take, or the window the lane can actually
        // see. A take longer than the view is drawn through a hole, and sending
        // the whole of it at a resolution chosen for that hole is the one thing
        // the levels exist to avoid.
        let end = end.min(start.saturating_add(to));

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
    ///
    /// **Read on a blocking thread**, like every other file livemix opens: a
    /// summary that has to be rebuilt reads the whole take, and doing that on
    /// the runtime would stall every other socket while a lane drew itself.
    ///
    /// Two asks for the same missing file both read it, which is a read done
    /// twice and never a wrong answer — a recording is never rewritten, so the
    /// two reads are the same read. Holding a lock across the disk work to avoid
    /// that would be the one thing this side may not do.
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
        if let Some(at) = held.entries.iter().position(|(name, _)| *name == file) {
            if let Some((_, existing)) = held.entries.remove(at) {
                held.bytes = held.bytes.saturating_sub(weight(&existing));
            }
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
///
/// The samples and nothing else — the two runs per level are all of it that is
/// not a handful of words, and a byte count that tried to be exact would be a
/// number nobody can check against a `Vec`'s own capacity anyway.
fn weight(peaks: &Peaks) -> usize {
    peaks
        .levels
        .iter()
        .map(|level| (level.min.len() + level.max.len()) * size_of::<f32>())
        .sum()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use parking_lot::Mutex;

    use super::{Cache, Held, Peaks, weight};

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
