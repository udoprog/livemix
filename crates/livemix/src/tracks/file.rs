//! What a take is on disk: a WAV, and a summary of it to draw.
//!
//! Two files per take, named off the same stem:
//!
//! ```text
//! 20260815T142305-<RecordingId>.wav    f32, the strip's width, the graph rate
//! 20260815T142305-<RecordingId>.peaks  min/max per bucket, at every resolution
//! ```
//!
//! The timestamp is first so a directory listing sorts into recording order, and
//! the identifier is there because two strips armed together start in the same
//! millisecond. Every identifier prints as URL-safe base64, so nothing needs
//! escaping. The audio is raw f32 at the graph's own rate: what livemix captured
//! is what is on the disk.
//!
//! ## Why there is a second file
//!
//! A minute of stereo audio is about twenty megabytes and roughly two thousand
//! pixels of lane, so the peaks are accumulated as the take is written and it is
//! the summary that crosses the wire. A pyramid rather than one run of buckets,
//! since no single resolution serves both ends of the zoom: each level is half as
//! fine as the one below, so the whole costs twice the finest. See [`Peaks`].
//!
//! The WAV is the truth and the summary a convenience: one that is missing or
//! will not decode is rebuilt by reading the WAV. That is also why it is written
//! once, when a take finishes — rewriting it every tick is quadratic in the
//! length of the take. While a take is being written its waveform lives in shared
//! state; see [`PeakWriter::since`] and `SharedState::extend_peaks`.

use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api::RecordingId;

use crate::storage::{Handle, Storage};

/// A take being written, and one being read.
pub(crate) type Writer = hound::WavWriter<BufWriter<Box<dyn Handle>>>;
pub(crate) type Reader = hound::WavReader<BufReader<Box<dyn Handle>>>;
use musli::{Decode, Encode};

/// How many frames one bucket of the finest level stands for, and how many
/// levels a summary is kept at.
pub(crate) const PEAK_BUCKET: u32 = api::PEAK_BUCKET;
pub(crate) const PEAK_LEVELS: usize = api::PEAK_LEVELS as usize;

/// The most buckets a take being *written* keeps at its finest level.
pub(crate) const LIVE_MAX_BUCKETS: usize = 1 << 19;

/// The extension a take's audio is written under.
pub(crate) const WAV: &str = "wav";
/// The extension its summary is written under.
pub(crate) const PEAKS: &str = "peaks";

/// Which level of a pyramid whose finest bucket is `bucket` answers a client
/// that wants a bucket of `want` frames.
pub(crate) fn level_for(bucket: u32, want: u32) -> usize {
    if bucket == api::PEAK_BUCKET {
        return api::peak_level(want) as usize;
    }

    let bucket = u64::from(bucket.max(1));
    let want = u64::from(want.max(1));
    let mut level = 0;

    while level + 1 < PEAK_LEVELS && bucket << (level + 1) <= want {
        level += 1;
    }

    level
}

/// One resolution of a summary: the lowest and highest sample in each of its
/// buckets, one pair per channel per bucket, interleaved the way the audio is.
#[derive(Debug, Default, Clone, PartialEq, Encode, Decode)]
pub(crate) struct Level {
    pub(crate) min: Vec<f32>,
    pub(crate) max: Vec<f32>,
}

/// A take's waveform, as the lane draws it: **a pyramid, finest level first**.
#[derive(Debug, Default, Clone, PartialEq, Encode, Decode)]
pub(crate) struct Peaks {
    pub(crate) bucket: u32,
    pub(crate) channels: u8,
    pub(crate) levels: Vec<Level>,
}

impl Peaks {
    /// A summary with one empty level, ready to be pushed into.
    pub(crate) fn new(bucket: u32, channels: u8) -> Self {
        Self {
            bucket: bucket.max(1),
            channels: channels.max(1),
            levels: vec![Level::default()],
        }
    }

    /// How many frames one bucket of `level` covers.
    #[inline]
    pub(crate) fn bucket_at(&self, level: usize) -> u32 {
        self.bucket
            .max(1)
            .checked_shl(level as u32)
            .unwrap_or(u32::MAX)
    }

    /// How many buckets `level` holds. Zero for a level that is not there.
    #[inline]
    pub(crate) fn len_at(&self, level: usize) -> usize {
        let channels = usize::from(self.channels).max(1);

        match self.levels.get(level) {
            Some(level) => level.min.len() / channels,
            None => 0,
        }
    }

    /// The finest level held at all.
    #[inline]
    pub(crate) fn levels(&self) -> usize {
        self.levels.len()
    }

    /// Which level to answer a client that wants a bucket of `want` frames.
    pub(crate) fn level_for(&self, want: u32) -> usize {
        level_for(self.bucket, want).min(self.levels().saturating_sub(1))
    }

    /// The buckets of `level` in `from..to`, as two runs.
    pub(crate) fn slice(&self, level: usize, from: usize, to: usize) -> (&[f32], &[f32]) {
        let Some(held) = self.levels.get(level) else {
            return (&[], &[]);
        };

        let channels = usize::from(self.channels).max(1);
        let len = self.len_at(level);

        let from = from.min(len) * channels;
        let to = to.min(len) * channels;

        if from >= to {
            return (&[], &[]);
        }

        (&held.min[from..to], &held.max[from..to])
    }

    /// Fold the finest level down to `level`, from coarse bucket `from` onwards.
    pub(crate) fn fold_from(&self, level: usize, from: usize, to: usize) -> (Vec<f32>, Vec<f32>) {
        let channels = usize::from(self.channels).max(1);
        let per = 1usize << level.min(31);
        let fine = self.len_at(0);
        let groups = fine / per;
        let groups = groups.min(to);

        if from >= groups {
            return (Vec::new(), Vec::new());
        }

        let (mut min, mut max) = (Vec::new(), Vec::new());

        let Some(held) = self.levels.first() else {
            return (min, max);
        };

        for group in from..groups {
            for channel in 0..channels {
                let mut low = f32::INFINITY;
                let mut high = f32::NEG_INFINITY;

                for bucket in group * per..(group + 1) * per {
                    let at = bucket * channels + channel;
                    low = low.min(held.min[at]);
                    high = high.max(held.max[at]);
                }

                min.push(low);
                max.push(high);
            }
        }

        (min, max)
    }

    /// Build every level above the finest one.
    fn build_levels(&mut self) {
        let channels = usize::from(self.channels).max(1);
        self.levels.truncate(1);

        while self.levels() < PEAK_LEVELS {
            let below = self.levels.last().expect("a level to fold");
            let len = below.min.len() / channels;
            let pairs = len.div_ceil(2);

            let mut level = Level {
                min: Vec::with_capacity(pairs * channels),
                max: Vec::with_capacity(pairs * channels),
            };

            for pair in 0..pairs {
                let (a, b) = (pair * 2, (pair * 2 + 1).min(len - 1));

                for channel in 0..channels {
                    let (l, r) = (a * channels + channel, b * channels + channel);
                    level.min.push(below.min[l].min(below.min[r]));
                    level.max.push(below.max[l].max(below.max[r]));
                }
            }

            self.levels.push(level);
        }
    }

    pub(crate) fn to_storage(&self) -> Result<Vec<u8>, musli::storage::Error> {
        musli::storage::to_vec(self)
    }

    pub(crate) fn from_storage(bytes: &[u8]) -> Result<Self, musli::storage::Error> {
        musli::storage::from_slice(bytes)
    }
}

/// Accumulates a take's summary as it is written.
pub(crate) struct PeakWriter {
    peaks: Peaks,
    min: [f32; api::MAX_CHANNELS],
    max: [f32; api::MAX_CHANNELS],
    frames: u32,
}

impl PeakWriter {
    pub(crate) fn new(channels: u8) -> Self {
        Self {
            peaks: Peaks::new(PEAK_BUCKET, channels),
            min: [f32::INFINITY; api::MAX_CHANNELS],
            max: [f32::NEG_INFINITY; api::MAX_CHANNELS],
            frames: 0,
        }
    }

    /// Fold interleaved samples in.
    pub(crate) fn push(&mut self, interleaved: &[f32]) {
        let channels = usize::from(self.peaks.channels).max(1);

        for frame in interleaved.chunks_exact(channels) {
            for (channel, &s) in frame.iter().enumerate() {
                self.min[channel] = self.min[channel].min(s);
                self.max[channel] = self.max[channel].max(s);
            }

            self.frames += 1;

            if self.frames >= self.peaks.bucket {
                self.close();
            }
        }
    }

    /// Close the bucket in progress and start a new one.
    fn close(&mut self) {
        let channels = usize::from(self.peaks.channels).max(1);
        let level = self.peaks.levels.first_mut().expect("the finest level");

        for channel in 0..channels {
            // A bucket that took no samples is silence rather than infinity,
            // which is what a `points` attribute built from it would otherwise
            // become; see `plugin_curve::bounded`.
            let (min, max) = if self.frames == 0 {
                (0.0, 0.0)
            } else {
                (self.min[channel], self.max[channel])
            };

            level.min.push(min);
            level.max.push(max);
        }

        self.min = [f32::INFINITY; api::MAX_CHANNELS];
        self.max = [f32::NEG_INFINITY; api::MAX_CHANNELS];
        self.frames = 0;

        if self.peaks.len_at(0) >= LIVE_MAX_BUCKETS {
            self.decimate();
        }
    }

    /// Halve the finest level in place and double what a bucket of it covers.
    fn decimate(&mut self) {
        let channels = usize::from(self.peaks.channels).max(1);
        let Some(level) = self.peaks.levels.first_mut() else {
            return;
        };

        let pairs = level.min.len() / channels / 2;

        for pair in 0..pairs {
            for channel in 0..channels {
                let (a, b) = (
                    pair * 2 * channels + channel,
                    (pair * 2 + 1) * channels + channel,
                );

                level.min[pair * channels + channel] = level.min[a].min(level.min[b]);
                level.max[pair * channels + channel] = level.max[a].max(level.max[b]);
            }
        }

        level.min.truncate(pairs * channels);
        level.max.truncate(pairs * channels);

        // Saturating, which at this bucket size is a take longer than anything
        // that can be recorded: what it would mean is a summary that stops
        // getting coarser and starts growing again, which is the safe way round
        // to be wrong.
        self.peaks.bucket = self.peaks.bucket.saturating_mul(2);
    }

    /// How many buckets of the finest level are *closed*, and so final.
    #[inline]
    pub(crate) fn closed(&self) -> usize {
        self.peaks.len_at(0)
    }

    /// The closed buckets from `from` onwards, as two runs.
    #[inline]
    pub(crate) fn since(&self, from: usize) -> (&[f32], &[f32]) {
        self.peaks.slice(0, from, self.peaks.len_at(0))
    }

    /// How many frames the finest bucket covers, and how many channels it holds.
    #[inline]
    pub(crate) fn shape(&self) -> (u32, u8) {
        (self.peaks.bucket, self.peaks.channels)
    }

    /// Finish, closing whatever bucket is in progress and building the levels
    /// above the finest one.
    pub(crate) fn finish(mut self) -> Peaks {
        if self.frames > 0 {
            self.close();
        }

        self.peaks.build_levels();
        self.peaks
    }
}

/// **Whether a stem is one livemix wrote**, which is the shape [`stem`] makes:
/// a sortable stamp, a dash, and the recording's own identifier.
///
/// **What the reaping pass is allowed to touch.** It went by extension alone,
/// so pointing the tracks directory at a folder that already held audio — a
/// bounce folder, somebody's samples — made every `.wav` in it something the
/// pass would collect on the next stop of record. Nothing names those files
/// because nothing here ever wrote them, which is exactly the test the pass was
/// applying.
///
/// A file livemix wrote and then lost the row for still matches, which is the
/// case the pass is *for*.
pub(crate) fn is_livemix_stem(stem: &str) -> bool {
    let Some((stamp, id)) = stem.split_once('-') else {
        return false;
    };

    let stamp = stamp.as_bytes();

    // `YYYYMMDDThhmmss`, and nothing else of that length would parse as one.
    if stamp.len() != 15 || stamp[8] != b'T' {
        return false;
    }

    if !stamp
        .iter()
        .enumerate()
        .all(|(at, byte)| at == 8 || byte.is_ascii_digit())
    {
        return false;
    }

    id.parse::<RecordingId>().is_ok()
}

/// The stem a recording started at `started` is written under.
pub(crate) fn stem(started: u64, id: RecordingId) -> String {
    // Written out rather than reached for a date library, because what is wanted
    // here is a *sortable* stamp and not a rendered date: this string is only
    // ever compared, and it is read by a person looking at a directory listing.
    let secs = started / 1000;
    let days = secs / 86_400;
    let time = secs % 86_400;

    let (year, month, day) = civil_from_days(days as i64);

    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}-{id}",
        time / 3600,
        (time / 60) % 60,
        time % 60,
    )
}

/// Days since the epoch to a civil date.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;

    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Now, in milliseconds since the epoch.
pub(crate) fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// What a stem's audio file is *called*, which is what a recording row stores.
#[inline]
pub(crate) fn wav_name(stem: &str) -> String {
    format!("{stem}.{WAV}")
}

/// The audio file for a stem, within `directory`.
#[inline]
pub(crate) fn wav_path(directory: &Path, stem: &str) -> PathBuf {
    directory.join(wav_name(stem))
}

/// The summary file for a stem.
#[inline]
pub(crate) fn peaks_path(directory: &Path, stem: &str) -> PathBuf {
    directory.join(format!("{stem}.{PEAKS}"))
}

/// The WAV specification livemix writes: 32-bit float, at the graph's own rate.
#[inline]
pub(crate) fn spec(rate: u32, channels: u8) -> hound::WavSpec {
    hound::WavSpec {
        channels: u16::from(channels.max(1)),
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    }
}

/// Open a fresh take for writing.
pub(crate) fn create(
    storage: &dyn Storage,
    path: &Path,
    rate: u32,
    channels: u8,
) -> Result<Writer> {
    let file = storage
        .create(path)
        .with_context(|| anyhow::anyhow!("Creating {}", path.display()))?;

    hound::WavWriter::new(BufWriter::new(file), spec(rate, channels))
        .with_context(|| anyhow::anyhow!("Opening {} for writing", path.display()))
}

/// Open a take for reading.
pub(crate) fn open(storage: &dyn Storage, path: &Path) -> Result<Reader> {
    let file = storage
        .open(path)
        .with_context(|| anyhow::anyhow!("Opening {}", path.display()))?;

    hound::WavReader::new(BufReader::new(file))
        .with_context(|| anyhow::anyhow!("Reading the header of {}", path.display()))
}

/// Read `frames` frames of a take, starting `offset` frames in, interleaved.
pub(crate) fn read_frames(
    reader: &mut Reader,
    offset: u64,
    format: api::SampleFormat,
    out: &mut [f32],
) -> Result<usize> {
    let channels = usize::from(reader.spec().channels.max(1));

    reader
        .seek(u32::try_from(offset).unwrap_or(u32::MAX))
        .with_context(|| anyhow::anyhow!("Seeking to frame {offset}"))?;

    let mut read = 0;

    if format.is_float() {
        for (n, sample) in reader.samples::<f32>().take(out.len()).enumerate() {
            out[n] = sample.context("Reading a sample")?;
            read = n + 1;
        }
    } else {
        // One `i32` whatever the width: hound reads the header's bit depth and
        // sign-extends, so sixteen, twenty-four and thirty-two bits are one path
        // and only the divisor differs.
        let scale = format.scale();

        for (n, sample) in reader.samples::<i32>().take(out.len()).enumerate() {
            out[n] = sample.context("Reading a sample")? as f32 / scale;
            read = n + 1;
        }
    }

    Ok(read / channels)
}

/// The same, for a take that is not as wide as where it is going.
pub(crate) fn fold_frames(
    reader: &mut Reader,
    offset: u64,
    format: api::SampleFormat,
    out: &mut [f32],
    channels: usize,
    scratch: &mut Vec<f32>,
) -> Result<usize> {
    let width = usize::from(reader.spec().channels.max(1));
    let channels = channels.max(1);
    let frames = out.len() / channels;

    scratch.clear();
    scratch.resize(frames * width, 0.0);

    let read = read_frames(reader, offset, format, scratch)?;
    let read = read.min(frames);

    fold_block(
        &scratch[..read * width],
        &mut out[..read * channels],
        width,
        channels,
    );

    Ok(read)
}

/// Fold interleaved frames from one width to another.
fn fold_block(from: &[f32], out: &mut [f32], width: usize, channels: usize) {
    let width = width.max(1);
    let channels = channels.max(1);

    for (frame, into) in out.chunks_exact_mut(channels).enumerate() {
        let Some(from) = from.get(frame * width..frame * width + width) else {
            return;
        };

        if width >= channels {
            // Narrowing: every source channel lands on one destination, which
            // for the ordinary stereo-into-mono case is both summed into one.
            into.fill(0.0);

            for (index, sample) in from.iter().enumerate() {
                into[index % channels] += *sample;
            }
        } else {
            // Widening: each destination takes the source channel that comes
            // round to it, which for mono into stereo is the one channel on both
            // sides.
            for (index, sample) in into.iter_mut().enumerate() {
                *sample = from[index % width];
            }
        }
    }
}

/// Rebuild a take's summary by reading its audio.
pub(crate) fn rebuild_peaks(
    storage: &dyn Storage,
    path: &Path,
    format: api::SampleFormat,
) -> Result<Peaks> {
    let mut reader = open(storage, path)?;

    let channels = reader.spec().channels.min(u16::from(u8::MAX)) as u8;
    let mut peaks = PeakWriter::new(channels);
    let mut block = [0.0f32; 4096];
    let mut n = 0;

    // The same two paths [`read_frames`] takes, and for the same reason: a
    // summary rebuilt from an integer file read as float is noise drawn as a
    // waveform, which looks like a take that was recorded badly.
    let scale = format.scale();

    let mut fold = |sample: Result<f32>, peaks: &mut PeakWriter, n: &mut usize| -> Result<()> {
        block[*n] = sample?;
        *n += 1;

        if *n == block.len() {
            peaks.push(&block);
            *n = 0;
        }

        Ok(())
    };

    if format.is_float() {
        for sample in reader.samples::<f32>() {
            fold(sample.context("Reading a sample"), &mut peaks, &mut n)?;
        }
    } else {
        for sample in reader.samples::<i32>() {
            let sample = sample.context("Reading a sample").map(|s| s as f32 / scale);
            fold(sample, &mut peaks, &mut n)?;
        }
    }

    // Whole frames only: a file truncated mid-frame has a tail that cannot be
    // read as one, and a partial frame folded in would put every channel of the
    // last bucket on the wrong one.
    let whole = n - (n % usize::from(channels.max(1)));
    peaks.push(&block[..whole]);

    Ok(peaks.finish())
}

/// Load a take's summary, rebuilding it from the audio if it is not there or
/// cannot be read.
pub(crate) fn load_peaks(
    storage: &dyn Storage,
    directory: &Path,
    file: &str,
    format: api::SampleFormat,
) -> Result<Peaks> {
    let stem = Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file);

    let path = peaks_path(directory, stem);

    match storage.read(&path) {
        Ok(bytes) => match Peaks::from_storage(&bytes) {
            Ok(peaks) => return Ok(peaks),
            Err(error) => {
                // Logged rather than fatal, and rebuilt below: a summary is
                // something livemix worked out, so one it cannot read is one to
                // work out again.
                tracing::warn!(?path, ?error, "Rebuilding an unreadable waveform summary");
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(?path, ?error, "Rebuilding an unreadable waveform summary");
        }
    }

    let peaks = rebuild_peaks(storage, &directory.join(file), format)?;

    // Written back, so the rebuild happens once rather than on every look.
    if let Ok(bytes) = peaks.to_storage()
        && let Err(error) = storage.write(&path, &bytes)
    {
        tracing::warn!(?path, ?error, "Could not store the rebuilt summary");
    }

    Ok(peaks)
}

/// Store a take's summary beside its audio.
pub(crate) fn store_peaks(
    storage: &dyn Storage,
    directory: &Path,
    stem: &str,
    peaks: &Peaks,
) -> Result<()> {
    let path = peaks_path(directory, stem);
    let bytes = peaks
        .to_storage()
        .context("Encoding the waveform summary")?;
    storage
        .write(&path, &bytes)
        .with_context(|| anyhow::anyhow!("Writing {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use api::RecordingId;

    use super::{
        LIVE_MAX_BUCKETS, PEAK_LEVELS, PeakWriter, Peaks, civil_from_days, level_for, stem,
    };

    /// **A take that does not fit is folded, not restrided.**
    #[test]
    fn a_take_is_folded_into_the_width_it_is_played_at() {
        // Two frames of stereo, summed into one channel each.
        let from = [1.0f32, 2.0, 3.0, 4.0];
        let mut out = [0.0f32; 2];
        super::fold_block(&from, &mut out, 2, 1);
        assert_eq!(out, [3.0, 7.0], "both channels land on the one there is");

        // And the other way: one channel on both sides rather than one side.
        let from = [1.0f32, 2.0];
        let mut out = [0.0f32; 4];
        super::fold_block(&from, &mut out, 1, 2);
        assert_eq!(out, [1.0, 1.0, 2.0, 2.0]);

        // A width that divides unevenly still lands every source channel
        // somewhere and leaves no destination unwritten, which is the whole of
        // what the fold owes a layout nobody planned for.
        let from = [1.0f32, 2.0, 3.0];
        let mut out = [0.0f32; 2];
        super::fold_block(&from, &mut out, 3, 2);
        assert_eq!(out, [4.0, 2.0]);
    }

    #[test]
    fn a_stem_sorts_by_when_the_take_started() {
        let id = RecordingId::new(1);

        // One second apart, and one day apart. Both have to sort the right way
        // as plain text, which is the whole reason the stamp leads.
        let a = stem(1_755_267_785_000, id);
        let b = stem(1_755_267_786_000, id);
        let c = stem(1_755_354_185_000, id);

        assert!(a < b, "{a} should sort before {b}");
        assert!(b < c, "{b} should sort before {c}");
    }

    /// Two strips armed together start in the same millisecond. The identifier
    /// is what keeps their takes apart.
    #[test]
    fn takes_started_together_do_not_collide() {
        let at = 1_755_267_785_000;
        assert_ne!(stem(at, RecordingId::new(1)), stem(at, RecordingId::new(2)));
    }

    #[test]
    fn the_date_is_the_one_the_epoch_says() {
        // 1970-01-01, and a leap day.
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    }

    #[test]
    fn a_summary_survives_the_round_trip() {
        let mut writer = PeakWriter::new(1);
        writer.peaks.bucket = 4;

        writer.push(&[0.5, -0.25, 0.75, -1.0, 0.1, 0.2, 0.3, 0.4]);
        let peaks = writer.finish();

        assert_eq!(peaks.len_at(0), 2);
        assert_eq!(peaks.levels[0].min, vec![-1.0, 0.1]);
        assert_eq!(peaks.levels[0].max, vec![0.75, 0.4]);

        // And the level above it is the two of them merged, which is what makes
        // a coarser drawing the same shape rather than a different answer.
        assert_eq!(peaks.len_at(1), 1);
        assert_eq!(peaks.levels[1].min, vec![-1.0]);
        assert_eq!(peaks.levels[1].max, vec![0.75]);

        let bytes = peaks.to_storage().unwrap();
        assert_eq!(Peaks::from_storage(&bytes).unwrap(), peaks);
    }

    /// The bucket in progress is not published. Handing it over and then
    /// handing it over again, fuller, would be a column to *replace* rather than
    /// to append, which is the one thing the live path cannot do.
    #[test]
    fn a_partial_bucket_is_not_published_until_it_closes() {
        let mut writer = PeakWriter::new(1);
        writer.peaks.bucket = 4;

        writer.push(&[0.5, -0.5]);
        assert_eq!(writer.closed(), 0, "nothing final yet");

        writer.push(&[0.25, -1.0]);
        assert_eq!(writer.closed(), 1);

        let (min, max) = writer.since(0);
        assert_eq!(min, [-1.0]);
        assert_eq!(max, [0.5]);

        // It does survive to the file, though: `finish` closes whatever is in
        // progress, so a take that stopped mid-bucket keeps its last column.
        writer.push(&[0.75]);
        let peaks = writer.finish();
        assert_eq!(peaks.len_at(0), 2);
        assert_eq!(peaks.levels[0].max, vec![0.5, 0.75]);
    }

    /// What a take is handed is its own stretch of the recording, which after a
    /// cut is not the whole of it.
    #[test]
    fn a_take_is_sliced_to_its_own_stretch() {
        let mut writer = PeakWriter::new(1);
        writer.peaks.bucket = 1;

        writer.push(&[0.1, 0.2, 0.3, 0.4]);
        let peaks = writer.finish();

        let (min, max) = peaks.slice(0, 1, 3);
        assert_eq!(min, [0.2, 0.3]);
        assert_eq!(max, [0.2, 0.3]);

        // Past the end is whatever is there rather than an error: a take being
        // recorded is asked about a moment after it grew.
        let (min, _) = peaks.slice(0, 3, 99);
        assert_eq!(min, [0.4]);

        let (min, _) = peaks.slice(0, 99, 100);
        assert!(min.is_empty());
    }

    /// Both extremes rather than one mirrored: asymmetry is what a look at a
    /// waveform is for.
    #[test]
    fn a_stereo_summary_keeps_its_channels_apart() {
        let mut writer = PeakWriter::new(2);
        writer.peaks.bucket = 2;

        // L: 1.0, 0.5   R: -0.25, -1.0
        writer.push(&[1.0, -0.25, 0.5, -1.0]);
        let peaks = writer.finish();

        assert_eq!(peaks.len_at(0), 1);
        assert_eq!(peaks.levels[0].min, vec![0.5, -1.0]);
        assert_eq!(peaks.levels[0].max, vec![1.0, -0.25]);
    }

    /// **A coarser level is the same answer, only shorter.**
    #[test]
    fn a_coarse_level_is_the_fine_one_merged() {
        let mut writer = PeakWriter::new(1);
        writer.peaks.bucket = 1;

        // A spike in the middle, which every level has to keep.
        writer.push(&[0.1, -0.2, 1.0, 0.05, -0.3, 0.4, 0.2, -0.9]);
        let peaks = writer.finish();

        assert_eq!(peaks.len_at(0), 8);
        assert_eq!(peaks.len_at(1), 4);
        assert_eq!(peaks.len_at(2), 2);
        assert_eq!(peaks.len_at(3), 1);

        // Every level reaches both extremes of the whole take.
        for level in 0..peaks.levels() {
            let (min, max) = peaks.slice(level, 0, usize::MAX);

            assert_eq!(
                min.iter().copied().fold(f32::INFINITY, f32::min),
                -0.9,
                "level {level} lost the trough"
            );

            assert_eq!(
                max.iter().copied().fold(f32::NEG_INFINITY, f32::max),
                1.0,
                "level {level} lost the peak"
            );
        }

        // Every level exists, even past the point where there is one bucket
        // left: a client works out which level its request lands on and counts
        // its window in that level's buckets, so a pyramid that stopped early
        // would answer in a unit nobody asked in. See `Peaks::build_levels`.
        assert_eq!(peaks.levels(), PEAK_LEVELS);
        assert_eq!(peaks.len_at(PEAK_LEVELS - 1), 1);
    }

    /// **A take being written folds its coarse levels out of the fine one**, and
    /// only over complete groups: a coarse bucket that is still filling is not
    /// final, and the live summary is published as a run of appends.
    #[test]
    fn a_live_summary_folds_only_the_groups_that_have_closed() {
        let mut writer = PeakWriter::new(1);
        writer.peaks.bucket = 1;

        // Three fine buckets: one complete pair at level one, and a leftover.
        writer.push(&[0.1, 1.0, -0.5]);

        let live = &writer.peaks;
        let (min, max) = live.fold_from(1, 0, usize::MAX);

        assert_eq!(min, [0.1], "the closed pair, and not the odd one after it");
        assert_eq!(max, [1.0]);

        // And from where a client left off, which is what makes watching a take
        // grow cost a tail rather than a copy.
        let (min, _) = live.fold_from(1, 1, usize::MAX);
        assert!(min.is_empty());

        // Finished, the odd bucket becomes a coarse bucket of its own — the very
        // tail the next ask brings back.
        let peaks = writer.finish();
        assert_eq!(peaks.len_at(1), 2);
        assert_eq!(peaks.levels[1].min, vec![0.1, -0.5]);
    }

    /// **A take being written is bounded**, however long it runs: past
    /// [`LIVE_MAX_BUCKETS`] the finest level is halved and its bucket doubled,
    /// which is the same merge every coarse level is built with — so the shape
    /// survives and only the coarseness changes.
    #[test]
    fn a_long_take_coarsens_rather_than_growing_without_bound() {
        let mut writer = PeakWriter::new(1);
        writer.peaks.bucket = 1;

        // Enough to cross the threshold twice, with a spike near the start that
        // every coarsening has to keep.
        let mut block = vec![0.0f32; LIVE_MAX_BUCKETS * 2 + 16];
        block[3] = 1.0;
        block[4] = -1.0;
        writer.push(&block);

        assert!(
            writer.closed() <= LIVE_MAX_BUCKETS,
            "held {} buckets, which is past the bound",
            writer.closed()
        );

        // Coarser by exactly the factor it shrank by, so the summary still
        // covers the same audio.
        let (bucket, _) = writer.shape();
        assert!(bucket > 1, "the bucket did not grow with the take");
        assert!(
            u64::from(bucket) * writer.closed() as u64 >= block.len() as u64 / 2,
            "the summary no longer reaches the end of the take"
        );

        // And the loudest moment survives every halving, which is the whole
        // claim a peak summary makes.
        let (min, max) = writer.since(0);
        assert_eq!(max.iter().copied().fold(f32::NEG_INFINITY, f32::max), 1.0);
        assert_eq!(min.iter().copied().fold(f32::INFINITY, f32::min), -1.0);
    }

    /// The coarsest level that is still at least as fine as asked for.
    #[test]
    fn a_request_lands_on_the_level_it_can_use() {
        assert_eq!(
            level_for(64, 1),
            0,
            "finer than anything held is the finest"
        );
        assert_eq!(level_for(64, 64), 0);
        assert_eq!(level_for(64, 127), 0, "not quite two buckets is one");
        assert_eq!(level_for(64, 128), 1);
        assert_eq!(level_for(64, 4096), 6);

        // Bounded by what there is rather than running off the top.
        assert_eq!(level_for(64, u32::MAX), PEAK_LEVELS - 1);

        // The same rule both ends of the wire speak; see `api::peak_level`.
        for want in [1u32, 63, 64, 65, 1_000, 100_000, u32::MAX] {
            assert_eq!(
                level_for(api::PEAK_BUCKET, want),
                api::peak_level(want) as usize
            );
        }
    }
}
