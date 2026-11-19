//! Audio files and identifier-keyed waveform summaries.

use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use api::RecordingId;
use musli::{Decode, Encode};

use crate::storage::{Handle, Storage};

use super::{flac, wav};

pub(crate) mod incremental;

/// A take being written as a WAV.
pub(crate) type Writer = wav::Writer<BufWriter<Box<dyn Handle>>>;
pub(crate) type WavReader = wav::Reader<BufReader<Box<dyn Handle>>>;

/// A take being read, in whichever container its file is kept.
#[allow(clippy::large_enum_variant)] // each is built once and moved, not stored in bulk
pub(crate) enum Reader {
    Wav(WavReader),
    Flac(flac::Reader),
}

impl Reader {
    pub(crate) fn spec(&self) -> wav::WavSpec {
        match self {
            Reader::Wav(reader) => reader.spec(),
            Reader::Flac(reader) => reader.spec(),
        }
    }

    pub(crate) fn duration(&self) -> u64 {
        match self {
            Reader::Wav(reader) => reader.duration(),
            Reader::Flac(reader) => reader.duration(),
        }
    }

    pub(crate) fn seek(&mut self, frame: u64) -> Result<()> {
        match self {
            Reader::Wav(reader) => reader.seek(frame),
            Reader::Flac(reader) => reader.seek(frame),
        }
    }

    /// Fill `out` with interleaved samples from the current position, scaled
    /// to -1..1, returning how many were read.
    ///
    /// A WAV is scaled by the recording's own `format`, as it always has been.
    /// A FLAC holds integers only, so it is scaled by its own bit depth
    /// whatever `format` says.
    fn read(&mut self, format: api::SampleFormat, out: &mut [f32]) -> Result<usize> {
        let reader = match self {
            Reader::Wav(reader) => reader,
            Reader::Flac(reader) => return reader.read(out),
        };

        let mut read = 0;

        if format.is_float() {
            for (n, sample) in reader.samples::<f32>().take(out.len()).enumerate() {
                out[n] = sample.context("Reading a sample")?;
                read = n + 1;
            }
        } else {
            let scale = format.scale();

            for (n, sample) in reader.samples::<i32>().take(out.len()).enumerate() {
                out[n] = sample.context("Reading a sample")? as f32 / scale;
                read = n + 1;
            }
        }

        Ok(read)
    }
}

/// Which container an audio take's file is kept in.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Container {
    #[default]
    Wav,
    Flac,
}

impl Container {
    /// The container a take's file names.
    pub(crate) fn of(path: &Path) -> Self {
        match is_flac(path) {
            true => Container::Flac,
            false => Container::Wav,
        }
    }
}

/// Whether the take at `path` is kept as FLAC rather than WAV. A recording's
/// file names its container, so this goes by the name alone.
pub(crate) fn is_flac(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case(flac::FLAC))
}

/// How many frames one bucket of the finest level stands for, and how many
/// levels a summary is kept at.
pub(crate) const PEAK_BUCKET: u32 = api::PEAK_BUCKET;
pub(crate) const PEAK_LEVELS: usize = api::PEAK_LEVELS as usize;

/// The most buckets a take being *written* keeps at its finest level.
pub(crate) const LIVE_MAX_BUCKETS: usize = 1 << 19;

/// The extension a take's audio is written under.
pub(crate) const WAV: &str = "wav";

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
            let Some(below) = self.levels.last() else {
                break;
            };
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

    /// About how much memory this summary is holding.
    pub(crate) fn weight(&self) -> usize {
        self.levels
            .iter()
            .map(|level| (level.min.len() + level.max.len()) * size_of::<f32>())
            .sum()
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

        if self.peaks.levels.is_empty() {
            self.peaks.levels.push(Level::default());
        }

        let level = &mut self.peaks.levels[0];

        for channel in 0..channels {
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

/// **The recording a stem names, if it is one livemix wrote**: the identifier
/// alone, which is what [`super::recording_file`] names a file, or the shape
/// [`stem`] made before that -- a sortable stamp, a dash, and the identifier
/// -- which files set aside by an earlier desk still carry. `None` for
/// anything else.
pub(crate) fn stem_recording_id(stem: &str) -> Option<RecordingId> {
    stem.parse()
        .ok()
        .or_else(|| api::written_stem(stem).map(|(id, _)| id))
}

/// The stem a recording started at `started` is written under.
pub(crate) fn stem(started: u64, id: RecordingId) -> String {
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

/// The stem for a generated recording name. The timestamp and id remain first
/// so scanning and chronological directory order keep their existing meaning;
/// the longest extension still fits a 255-byte filename.
pub(crate) fn named_stem(started: u64, id: RecordingId, name: &str) -> String {
    let stem = stem(started, id);
    let mut safe = String::new();

    for character in name.chars() {
        if !character.is_control()
            && !matches!(
                character,
                '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*'
            )
        {
            safe.push(character);
        } else if !safe.ends_with('-') {
            safe.push('-');
        }
    }

    let safe = safe.trim_matches('-');
    if safe.is_empty() {
        stem
    } else {
        const MAX_STEM_BYTES: usize = 255 - ".lmid".len();
        const TAP_SUFFIX_BYTES: usize = 48;

        let prefix = format!("{stem}-");
        let budget = MAX_STEM_BYTES.saturating_sub(prefix.len());
        if safe.len() <= budget {
            return format!("{prefix}{safe}");
        }

        let suffix_start = safe
            .char_indices()
            .find(|&(at, _)| safe.len() - at <= TAP_SUFFIX_BYTES.min(budget))
            .map_or(0, |(at, _)| at);
        let suffix = &safe[suffix_start..];
        let head_end = safe
            .char_indices()
            .take_while(|&(at, _)| at <= budget.saturating_sub(suffix.len()))
            .map(|(at, _)| at)
            .last()
            .unwrap_or(0)
            .min(suffix_start);
        format!("{prefix}{}{}", &safe[..head_end], suffix)
    }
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

/// An audio file named after a stem, as tests lay out takes by hand.
#[cfg(test)]
#[inline]
pub(crate) fn wav_name(stem: &str) -> String {
    format!("{stem}.{WAV}")
}

/// The audio file for a stem, within `directory`.
#[cfg(test)]
#[inline]
pub(crate) fn wav_path(directory: &Path, stem: &str) -> PathBuf {
    directory.join(wav_name(stem))
}

/// The WAV specification livemix writes: 32-bit float, at the graph's own rate.
#[inline]
pub(crate) fn spec(rate: u32, channels: u8) -> wav::WavSpec {
    wav::WavSpec {
        channels: u16::from(channels.max(1)),
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: wav::SampleFormat::Float,
    }
}

/// How many bytes of audio a take's WAV is let hold before it is closed out and
/// a fresh one started in its place.
///
/// [`wav::Writer`] can describe a take of any size RF64 allows -- a 64-bit
/// byte count -- so this is no longer the 4 GiB `hound` left behind, and no
/// ordinary session gets anywhere near it. It still exists because 47adc740's
/// lesson outlives the ceiling that prompted it: a writer must never silently
/// describe a size it cannot hold. This is that guard, carried up to the size
/// RF64 can actually describe rather than deleted -- the margin below the
/// true `u64::MAX` ceiling is the same generous headroom as before, for the
/// header itself and for however much a single drain of the capture ring adds
/// in one pass, so the take that (in practice, never) trips this closes with
/// a valid, fully readable header rather than one right at the edge. Should a
/// caller's bookkeeping somehow disagree with this and ask for more anyway,
/// [`wav::Writer::write_sample`] refuses outright rather than wrapping.
const WAV_SAFE_DATA_BYTES: u64 = u64::MAX - 64 * 1024 * 1024;

/// The most frames of `channels`-wide, 32-bit-float audio one take's WAV is let
/// hold; see [`WAV_SAFE_DATA_BYTES`].
pub(crate) fn max_take_frames(channels: u8) -> u64 {
    let bytes_per_frame = u64::from(channels.max(1)) * 4;
    WAV_SAFE_DATA_BYTES / bytes_per_frame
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

    wav::Writer::new(BufWriter::new(file), spec(rate, channels))
        .with_context(|| anyhow::anyhow!("Opening {} for writing", path.display()))
}

/// A take being recorded, in whichever container it is recorded in.
#[allow(clippy::large_enum_variant)] // each is built once and moved, not stored in bulk
pub(crate) enum TakeWriter {
    Wav(Writer),
    Flac(flac::Writer<BufWriter<Box<dyn Handle>>>),
}

impl TakeWriter {
    /// Take interleaved samples. A FLAC clips anything past full scale.
    pub(crate) fn write(&mut self, samples: &[f32]) -> Result<()> {
        match self {
            TakeWriter::Wav(writer) => {
                for &sample in samples {
                    writer.write_sample(sample)?;
                }

                Ok(())
            }
            TakeWriter::Flac(writer) => writer.write_float(samples),
        }
    }

    pub(crate) fn flush(&mut self) -> Result<()> {
        match self {
            TakeWriter::Wav(writer) => writer.flush(),
            TakeWriter::Flac(writer) => writer.flush(),
        }
    }

    pub(crate) fn finalize(self) -> Result<()> {
        match self {
            TakeWriter::Wav(writer) => writer.finalize(),
            TakeWriter::Flac(writer) => writer.finalize().map(drop),
        }
    }

    /// Whether anything had to be clipped at full scale to fit.
    pub(crate) fn clipped(&self) -> bool {
        match self {
            TakeWriter::Wav(..) => false,
            TakeWriter::Flac(writer) => writer.clipped(),
        }
    }

    /// The most frames one take is let hold before it is closed out and a
    /// fresh one started in its place.
    pub(crate) fn max_frames(&self, channels: u8) -> u64 {
        match self {
            TakeWriter::Wav(..) => max_take_frames(channels),
            TakeWriter::Flac(..) => flac::MAX_FRAMES - flac::BLOCK as u64,
        }
    }
}

/// Open a fresh take for writing in `container`. A FLAC take keeps the
/// float samples of the graph as [`flac::FLOAT_BITS`]-bit integers.
pub(crate) fn create_take(
    storage: &dyn Storage,
    path: &Path,
    rate: u32,
    channels: u8,
    container: Container,
) -> Result<TakeWriter> {
    if container == Container::Wav {
        return create(storage, path, rate, channels).map(TakeWriter::Wav);
    }

    let file = storage
        .create(path)
        .with_context(|| anyhow::anyhow!("Creating {}", path.display()))?;

    flac::Writer::new(
        BufWriter::new(file),
        rate,
        usize::from(channels.max(1)),
        flac::FLOAT_BITS,
    )
    .map(TakeWriter::Flac)
    .with_context(|| anyhow::anyhow!("Opening {} for writing", path.display()))
}

/// Open a take for reading, as a WAV or a FLAC by its file's name.
pub(crate) fn open(storage: &dyn Storage, path: &Path) -> Result<Reader> {
    if !is_flac(path) {
        return Ok(Reader::Wav(open_wav(storage, path)?));
    }

    let file = storage
        .open(path)
        .with_context(|| anyhow::anyhow!("Opening {}", path.display()))?;

    let reader = flac::Reader::new(file)
        .with_context(|| anyhow::anyhow!("Reading the header of {}", path.display()))?;

    Ok(Reader::Flac(reader))
}

/// Open a take that must be a WAV, for what only a WAV has: its header's
/// own account of its length, and a repair.
pub(crate) fn open_wav(storage: &dyn Storage, path: &Path) -> Result<WavReader> {
    let file = storage
        .open(path)
        .with_context(|| anyhow::anyhow!("Opening {}", path.display()))?;

    wav::Reader::new(BufReader::new(file))
        .with_context(|| anyhow::anyhow!("Reading the header of {}", path.display()))
}

/// **Whether `error` -- as [`open`], [`rebuild_peaks`], or [`check`] returns
/// it -- says the file itself is not there**, as opposed to being there but
/// unreadable or otherwise broken. [`open`] wraps the underlying
/// `std::io::Error` in context on its way up rather than losing it, so this
/// walks the whole chain rather than looking only at the outermost cause.
pub(crate) fn is_missing(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    })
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
        .seek(offset)
        .with_context(|| anyhow::anyhow!("Seeking to frame {offset}"))?;

    Ok(reader.read(format, out)? / channels)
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
            into.fill(0.0);

            for (index, sample) in from.iter().enumerate() {
                into[index % channels] += *sample;
            }
        } else {
            for (index, sample) in into.iter_mut().enumerate() {
                *sample = from[index % width];
            }
        }
    }
}

/// Report every bucket `peaks` has newly closed since `published`.
///
/// **Starts back over from index 0 the moment `peaks`'s finest bucket
/// changes**, rather than carrying on from the old count. [`PeakWriter`]
/// decimates once a take crosses `LIVE_MAX_BUCKETS`, halving what it holds at
/// the finest level and doubling the bucket in place -- every count and every
/// index already reported named a stretch in the *old*, finer numbering, and
/// replaying it against buckets now counted the new way lands on the wrong
/// stretch of the take. What sits at index 0 after a decimation is still the
/// true start of the take (decimation folds the existing buffer, it does not
/// replace it with a new one), so re-seeding from there is enough: the caller
/// on the receiving end resets the same way, on the same signal, and the two
/// stay in step. See `Cache::extend_progress` and
/// `progress_reseeds_at_the_start_when_a_take_decimates` below.
fn publish_progress(
    peaks: &PeakWriter,
    published: &mut usize,
    bucket_seen: &mut u32,
    progress: &mut impl FnMut(u32, u8, &[f32], &[f32]),
) {
    let (bucket, channels) = peaks.shape();

    if bucket != *bucket_seen {
        *bucket_seen = bucket;
        *published = 0;
    }

    let closed = peaks.closed();

    if closed > *published {
        let (min, max) = peaks.since(*published);
        progress(bucket, channels, min, max);
        *published = closed;
    }
}

/// Rebuild a take's summary by reading its audio, calling `progress` with
/// each newly-closed stretch of the finest level as it is read -- the same
/// shape [`PeakWriter::since`] hands a live take's writer, so a caller that
/// wants to draw this rebuild progressively can feed it the same way.
pub(crate) fn rebuild_peaks(
    storage: &dyn Storage,
    path: &Path,
    format: api::SampleFormat,
    progress: impl FnMut(u32, u8, &[f32], &[f32]),
) -> Result<Peaks> {
    rebuild_peaks_with_progress(storage, path, format, progress, |_, _| {})
}

pub(crate) fn rebuild_peaks_with_progress(
    storage: &dyn Storage,
    path: &Path,
    format: api::SampleFormat,
    mut progress: impl FnMut(u32, u8, &[f32], &[f32]),
    mut measured: impl FnMut(u64, u64),
) -> Result<Peaks> {
    let mut reader = open(storage, path)?;

    let channels = reader.spec().channels.min(u16::from(u8::MAX)) as u8;
    let total = reader.duration();
    let mut samples = 0u64;
    measured(0, total);
    let mut peaks = PeakWriter::new(channels);
    let mut block = [0.0f32; 4096];
    let mut n = 0;
    let mut published = 0usize;
    let mut bucket_seen = peaks.shape().0;

    loop {
        let read = reader
            .read(format, &mut block[n..])
            .context("Reading the take's audio")?;
        n += read;
        samples += read as u64;

        if n == block.len() {
            peaks.push(&block);
            n = 0;
            publish_progress(&peaks, &mut published, &mut bucket_seen, &mut progress);
            measured(samples / u64::from(channels.max(1)), total);
        } else if read == 0 {
            break;
        }
    }

    let whole = n - (n % usize::from(channels.max(1)));
    peaks.push(&block[..whole]);
    publish_progress(&peaks, &mut published, &mut bucket_seen, &mut progress);
    measured(samples / u64::from(channels.max(1)), total);

    Ok(peaks.finish())
}

/// The most recent warning [`load_peaks`] logged for a path, so the same
/// failure on the same file is reported once and not again until something
/// about it actually changes: a different error, or the file itself changed
/// underneath it (a `Repair`, or a `Rebuild` that succeeds and stores a fresh
/// summary). Checking and recording happen under the one lock as a single
/// step, so this also still coalesces a burst of concurrent asks racing the
/// same broken summary -- one per visible part of a take, all landing on the
/// same disk read within the same moment (70741b5e: a lane sends one
/// `SnippetPeaks` ask per `(snippet, part)`, and none of them coalesce on
/// their own). Whichever asker's check-and-record runs first is the one that
/// logs; every other one, however soon after, already finds its own
/// signature sitting there.
///
/// Unlike the concurrent-only guard this replaces, nothing here is released
/// when a `load_peaks` call ends. A take whose audio cannot be rebuilt never
/// gets a stored summary, so without this the same broken read would warn
/// again on every later ask -- a pan, a zoom, the lane's `MAX_EMPTY_RETRIES`
/// re-asks, a reload (ef1eb8fc).
static WARNED: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<PathBuf, Signature>>,
> = std::sync::LazyLock::new(Default::default);

/// What made a path's last-logged warning worth logging, so a repeat that
/// still matches this exactly can be told apart from something actually new.
#[derive(Clone, PartialEq, Eq)]
struct Signature {
    error: String,
    /// A hash of the bytes that were actually read, when there were any --
    /// `None` for an error that kept the file from being read at all. Two
    /// failures with identical error text but different bytes underneath (a
    /// `Repair` or `Rebuild` that changed the file without fixing it) still
    /// count as different: this is the part of the signature that notices a
    /// file was touched even when the error it produces reads the same.
    content: Option<u64>,
}

impl Signature {
    fn new(error: &impl std::fmt::Debug, content: Option<&[u8]>) -> Self {
        use std::hash::{Hash, Hasher};

        Self {
            error: format!("{error:?}"),
            content: content.map(|bytes| {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                bytes.hash(&mut hasher);
                hasher.finish()
            }),
        }
    }
}

/// Whether `path`'s warning matching `signature` is worth logging -- true the
/// first time this exact signature is seen for `path`, false for a repeat of
/// it. Records `signature` either way, so the next call has something to
/// compare against.
fn should_warn(path: &Path, signature: Signature) -> bool {
    let mut warned = WARNED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    if warned.get(path) == Some(&signature) {
        false
    } else {
        warned.insert(path.to_path_buf(), signature);
        true
    }
}

/// Read only the stored summary. Missing or corrupt data is repaired by the
/// recording-operation worker, never inside a waveform request.
pub(crate) fn load_peaks(storage: &dyn Storage, path: &Path) -> Result<Peaks> {
    let bytes = storage
        .read(path)
        .with_context(|| format!("Reading {}", path.display()))?;
    Ok(Peaks::from_storage(&bytes).inspect_err(|error| {
        if should_warn(path, Signature::new(error, Some(&bytes))) {
            tracing::warn!(?path, ?error, "Unreadable waveform summary");
        }
    })?)
}

pub(crate) fn store_peaks(storage: &dyn Storage, path: &Path, peaks: &Peaks) -> Result<()> {
    let bytes = peaks
        .to_storage()
        .context("Encoding the waveform summary")?;
    storage
        .write(path, &bytes)
        .with_context(|| anyhow::anyhow!("Writing {}", path.display()))?;
    Ok(())
}

/// **What is wrong with a take's file**, found by [`check`]. Every variant
/// here is something fixable -- a check that finds something it cannot
/// describes it in its own way instead (an `Err` from [`check`] itself, when
/// the file cannot even be opened as a WAV).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum FileIssue {
    /// The WAV header's own declared length disagrees with the audio really
    /// in the file, in frames -- a 32-bit RIFF size a take past 4 GiB
    /// wrapped before RF64 existed (df2d95ff), or one a crash left stale
    /// before it was ever patched to the real size. Every read of this take
    /// already looks past this silently (see [`wav::Reader::header_mismatch`]);
    /// what is wrong is that the file on disk still says otherwise, which is
    /// what an external tool, or a copy of this file elsewhere, trusts.
    /// [`repair`] fixes this alone -- the destructive half of a repair,
    /// since it rewrites the audio file itself.
    HeaderLength {
        declared_frames: u64,
        actual_frames: u64,
    },
    /// The recording's own frame count, tracked apart from the file, disagrees
    /// with what the file holds. Fixed by storing the file's own count back,
    /// never by touching the file.
    FrameCount {
        recorded_frames: u64,
        actual_frames: u64,
    },
    /// The waveform summary is missing, cannot be read, or
    /// covers fewer frames than the take really holds. Fixed by an ordinary
    /// rebuild, never by touching the file.
    Peaks,
    /// **The file carries something an ordinary header rewrite would
    /// silently drop**: an extra chunk this crate's own writer never places
    /// (a `LIST`, `bext`, or `cue` from an imported file), a genuine
    /// `WAVEFORMATEXTENSIBLE` channel mask, which [`wav::WavSpec`] has
    /// nowhere to carry through a rewrite, or trailing bytes this crate
    /// cannot itself account for (see [`wav::Reader::repair_loss`]). Only
    /// ever reported alongside [`Self::HeaderLength`] -- it says why that
    /// specific issue cannot be fixed by an ordinary repair, not a problem of
    /// its own. An ordinary [`repair`] refuses a `HeaderLength` issue while
    /// this is also present; an explicit, loss-accepting one may proceed by
    /// naming `token` back to [`repair`] -- see [`repair`]'s own doc comment.
    UnsupportedForRewrite {
        loss: wav::RepairLoss,
        token: wav::LossToken,
    },
}

/// What checking a take's file found.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FileCheck {
    pub(crate) issues: Vec<FileIssue>,
}

impl FileCheck {
    /// Nothing wrong was found.
    #[cfg(test)]
    pub(crate) fn ok(&self) -> bool {
        self.issues.is_empty()
    }

    /// **Whether fixing what [`check`] found means rewriting the audio file
    /// itself** -- true only for a [`FileIssue::HeaderLength`] that is not
    /// also marked [`FileIssue::UnsupportedForRewrite`]. This is the
    /// destructive half of a repair, and the only half that needs its own
    /// confirmation: [`FileIssue::FrameCount`] alone is a stored number,
    /// [`FileIssue::Peaks`] alone is an ordinary rebuild, and neither touches
    /// the file.
    pub(crate) fn needs_rewrite(&self) -> bool {
        self.issues
            .iter()
            .any(|issue| matches!(issue, FileIssue::HeaderLength { .. }))
            && self.loss_preview().is_none()
    }

    /// Whether there is anything at all to fix -- a rewrite, or a safe fix
    /// that never touches the file ([`FileIssue::FrameCount`],
    /// [`FileIssue::Peaks`]).
    pub(crate) fn repairable(&self) -> bool {
        self.needs_rewrite()
            || self
                .issues
                .iter()
                .any(|issue| matches!(issue, FileIssue::FrameCount { .. } | FileIssue::Peaks))
    }

    /// **What an explicit, loss-accepting repair would discard, and the
    /// token that binds accepting it to this exact file** -- `Some` only
    /// when a header rewrite is otherwise possible
    /// ([`FileIssue::HeaderLength`] is present) but blocked by
    /// [`FileIssue::UnsupportedForRewrite`].
    pub(crate) fn loss_preview(&self) -> Option<(&wav::RepairLoss, wav::LossToken)> {
        if !self
            .issues
            .iter()
            .any(|issue| matches!(issue, FileIssue::HeaderLength { .. }))
        {
            return None;
        }

        self.issues.iter().find_map(|issue| match issue {
            FileIssue::UnsupportedForRewrite { loss, token } => Some((loss, *token)),
            _ => None,
        })
    }
}

/// Whether a take's summary covers the whole of it, allowing the last bucket
/// to be partial.
fn peaks_covers(peaks: &Peaks, frames: u64) -> bool {
    let bucket = u64::from(peaks.bucket.max(1));
    let held = peaks.len_at(0) as u64;
    held >= frames.div_ceil(bucket)
}

/// **Check a take's file for problems that would shorten its waveform, or
/// corrupt playback outside livemix.** Reads the header and, when a `.peaks`
/// summary is there, reads that too -- never the whole of the audio, so this
/// is cheap enough to run on request. See [`repair`] for fixing what this
/// finds.
pub(crate) fn check(
    storage: &dyn Storage,
    audio: &Path,
    peaks: Option<&Path>,
    recorded_frames: u64,
) -> Result<FileCheck> {
    let reader = open(storage, audio)?;
    let mut issues = Vec::new();

    if let Reader::Wav(reader) = &reader
        && let Some((declared_frames, actual_frames)) = reader.header_mismatch()
    {
        issues.push(FileIssue::HeaderLength {
            declared_frames,
            actual_frames,
        });

        if reader.unsupported_layout() {
            issues.push(FileIssue::UnsupportedForRewrite {
                loss: reader.repair_loss().clone(),
                token: reader.loss_token(),
            });
        }
    }

    let actual_frames = reader.duration();

    if actual_frames != recorded_frames {
        issues.push(FileIssue::FrameCount {
            recorded_frames,
            actual_frames,
        });
    }

    let covered = peaks
        .and_then(|path| storage.read(path).ok())
        .and_then(|bytes| Peaks::from_storage(&bytes).ok())
        .is_some_and(|peaks| peaks_covers(&peaks, actual_frames));

    if !covered {
        issues.push(FileIssue::Peaks);
    }

    Ok(FileCheck { issues })
}

/// The token a caller accepted does not match what [`repair`] would really
/// discard from this file, right now -- either none was given, or the file
/// changed (a second repair, an edit from outside livemix) since the preview
/// that token came from. See [`wav::LossToken`]'s own doc comment for why
/// this is recomputed and checked here rather than trusted from an earlier
/// check.
#[derive(Debug)]
pub(crate) struct LossPreviewMismatch;

impl std::fmt::Display for LossPreviewMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the accepted loss preview does not match this file")
    }
}

impl std::error::Error for LossPreviewMismatch {}

/// Whether `error` -- as [`repair`] returns it -- is a refusal over
/// [`LossPreviewMismatch`], as opposed to failing for some other reason.
pub(crate) fn is_stale_loss_preview(error: &anyhow::Error) -> bool {
    error
        .chain()
        .any(|cause| cause.downcast_ref::<LossPreviewMismatch>().is_some())
}

/// **Rewrite a take's WAV from the audio really in it.** Copies the file's
/// already-encoded audio bytes straight through -- never decodes a single
/// sample, so nothing about how the audio itself is stored changes, only
/// what the header says about it -- into a freshly reserved header written
/// under a temporary name, swapped in for the original once it is complete.
///
/// Never patches the original file's header in place: a take written before
/// RF64 existed (df2d95ff) reserves no room for the `ds64` chunk RF64 needs,
/// so a header that has to upgrade past RIFF's 4 GiB ceiling has nowhere to
/// put one without moving the audio that follows it. A fresh file always
/// reserves that room, the same way every take livemix now writes does (see
/// [`wav::Writer::new`]), so the rewrite needs no more logic than an ordinary
/// take already has.
///
/// Returns the take's real frame count, for the caller to store back onto
/// the recording -- fixing [`FileIssue::FrameCount`] is a side effect of
/// this, not something repaired on the file itself.
///
/// **`accept_loss` is the loss-accepting half of this.** When the file's
/// layout is fully supported ([`wav::Reader::unsupported_layout`] is
/// `false`) it is ignored. Otherwise this rewrite would drop something --
/// see [`wav::Reader::repair_loss`] -- and proceeds only when `accept_loss`
/// names the [`wav::LossToken`] this file, read fresh right here, computes
/// for itself; anything else (`None`, or a token from an earlier or
/// different preview) is refused with [`LossPreviewMismatch`]. Recomputing
/// the token from this exact read -- immediately before the file is
/// replaced -- is what "revalidate before replacement" means in practice: a
/// caller's own, possibly-stale check is never trusted for the destructive
/// half on its own.
pub(crate) fn repair(
    storage: &dyn Storage,
    directory: &Path,
    file: &str,
    accept_loss: Option<wav::LossToken>,
) -> Result<u64> {
    let path = directory.join(file);

    if is_flac(&path) {
        bail!(
            "{} is a FLAC take, which has no header to repair",
            path.display()
        );
    }

    let mut reader = open_wav(storage, &path)?;

    if reader.unsupported_layout() && accept_loss != Some(reader.loss_token()) {
        return Err(anyhow::Error::new(LossPreviewMismatch).context(format!(
            "Refusing to rewrite {}: it carries something a rewrite would drop \
             (an extra chunk, trailing bytes, or a real channel mask), and no \
             matching loss acceptance was given",
            path.display()
        )));
    }

    let spec = reader.spec();
    let block_align = reader.block_align().max(1);
    let data_len = reader.data_len();

    let tmp_name = format!("{file}.repair");
    let tmp_path = directory.join(&tmp_name);

    {
        let handle = storage
            .create(&tmp_path)
            .with_context(|| anyhow::anyhow!("Creating {}", tmp_path.display()))?;
        let mut writer = wav::Writer::new(BufWriter::new(handle), spec)
            .with_context(|| anyhow::anyhow!("Opening {} for writing", tmp_path.display()))?;

        let mut block = [0u8; 1 << 20];
        let mut remaining = data_len;

        while remaining > 0 {
            let take = remaining.min(block.len() as u64) as usize;
            reader
                .read_raw(&mut block[..take])
                .context("Reading a take's audio to repair it")?;
            writer
                .write_raw(&block[..take])
                .context("Writing a repaired take")?;
            remaining -= take as u64;
        }

        writer.finalize().context("Finishing a repaired take")?;
    }

    storage
        .rename(&tmp_path, &path)
        .with_context(|| anyhow::anyhow!("Replacing {} with its repair", path.display()))?;

    Ok(data_len / block_align)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use api::RecordingId;

    use super::{
        LIVE_MAX_BUCKETS, PEAK_LEVELS, PeakWriter, Peaks, civil_from_days, level_for, load_peaks,
        max_take_frames, named_stem, publish_progress, stem, stem_recording_id,
    };

    #[test]
    fn named_stems_keep_recording_ids_with_base64_dashes() {
        for id in [
            RecordingId::new(0xf800_0000_0000_0000),
            RecordingId::new(0x000f_8000_0000_0000),
        ] {
            let stem = named_stem(1_789_000_000_000, id, "Vocal / Mäin at Pre-fader + FX");
            assert_eq!(stem_recording_id(&stem), Some(id));
            assert!(id.to_string().contains('-'));
            assert!(stem.ends_with("-Vocal - Mäin at Pre-fader + FX"));
            assert!(!stem.contains('/'));
        }
    }

    #[test]
    fn a_stem_rejects_text_that_does_not_start_a_name() {
        let stem = format!("{}suffix", stem(1_789_000_000_000, RecordingId::new(7)));
        assert_eq!(stem_recording_id(&stem), None);
    }

    #[test]
    fn a_mid_length_named_stem_is_unchanged() {
        let id = RecordingId::new(8);
        let name = "abcdefghijklmnopqrst-uvwxyzABCDEFGHIJKLMN at Pre-fader + FX";
        let named = named_stem(1_789_000_000_000, id, name);

        assert_eq!(named, format!("{}-{name}", stem(1_789_000_000_000, id)));
    }

    #[test]
    fn a_long_unicode_named_stem_fits_files_and_keeps_its_tap() {
        let id = RecordingId::new(9);
        let name = format!("{} at Post-fader + FX", "Mäin ".repeat(80));
        let stem = named_stem(1_789_000_000_000, id, &name);

        assert_eq!(stem_recording_id(&stem), Some(id));
        assert!(stem.ends_with(" at Post-fader + FX"));
        assert!(stem.len() <= 255 - ".lmid".len());
        assert!(format!("{stem}.wav").len() <= 255);
        assert!(format!("{stem}.lmid").len() <= 255);
    }

    /// **A take that does not fit is folded, not restrided.**
    #[test]
    fn a_take_is_folded_into_the_width_it_is_played_at() {
        let from = [1.0f32, 2.0, 3.0, 4.0];
        let mut out = [0.0f32; 2];
        super::fold_block(&from, &mut out, 2, 1);
        assert_eq!(out, [3.0, 7.0], "both channels land on the one there is");

        let from = [1.0f32, 2.0];
        let mut out = [0.0f32; 4];
        super::fold_block(&from, &mut out, 1, 2);
        assert_eq!(out, [1.0, 1.0, 2.0, 2.0]);

        let from = [1.0f32, 2.0, 3.0];
        let mut out = [0.0f32; 2];
        super::fold_block(&from, &mut out, 3, 2);
        assert_eq!(out, [4.0, 2.0]);
    }

    /// **A take is closed out with enough room to spare that no ordinary
    /// write can carry it past what a `u64` byte count -- and so RF64 -- can
    /// actually describe.** The margin has to survive both the header bytes
    /// a take's own writer adds on top of declared audio, and a ring's worth
    /// of frames arriving after the take is already found to be at its
    /// limit; a few seconds of stereo audio at 48 kHz is nowhere near either.
    #[test]
    fn a_take_is_capped_well_short_of_the_true_wav_ceiling() {
        for channels in [1u8, 2, 8] {
            let frames = max_take_frames(channels);
            let bytes = frames * u64::from(channels) * 4;

            assert!(
                bytes < u64::MAX,
                "{channels} channels: {bytes} bytes should stay under the \
                 true u64 ceiling"
            );

            let margin = u64::MAX - bytes;

            assert!(
                margin > 48_000 * 10 * u64::from(channels) * 4,
                "{channels} channels: only {margin} bytes of margin, not \
                 even ten seconds of headroom"
            );
        }

        // RF64 removed the 4 GiB ceiling this cap used to sit just under --
        // the stereo case that found the original bug capped a take at about
        // three hours. What replaces that number is not an hour count worth
        // naming, only that it is nowhere a real session goes.
        let years = max_take_frames(2) as f64 / 48_000.0 / 3600.0 / 24.0 / 365.0;
        assert!(
            years > 1_000_000.0,
            "stereo at 48 kHz capped at {years} years, expected effectively \
             unreachable"
        );
    }

    #[test]
    fn a_stem_sorts_by_when_the_take_started() {
        let id = RecordingId::new(1);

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

        writer.push(&[0.1, -0.2, 1.0, 0.05, -0.3, 0.4, 0.2, -0.9]);
        let peaks = writer.finish();

        assert_eq!(peaks.len_at(0), 8);
        assert_eq!(peaks.len_at(1), 4);
        assert_eq!(peaks.len_at(2), 2);
        assert_eq!(peaks.len_at(3), 1);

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

        writer.push(&[0.1, 1.0, -0.5]);

        let live = &writer.peaks;
        let (min, max) = live.fold_from(1, 0, usize::MAX);

        assert_eq!(min, [0.1], "the closed pair, and not the odd one after it");
        assert_eq!(max, [1.0]);

        let (min, _) = live.fold_from(1, 1, usize::MAX);
        assert!(min.is_empty());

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

        let mut block = vec![0.0f32; LIVE_MAX_BUCKETS * 2 + 16];
        block[3] = 1.0;
        block[4] = -1.0;
        writer.push(&block);

        assert!(
            writer.closed() <= LIVE_MAX_BUCKETS,
            "held {} buckets, which is past the bound",
            writer.closed()
        );

        let (bucket, _) = writer.shape();
        assert!(bucket > 1, "the bucket did not grow with the take");
        assert!(
            u64::from(bucket) * writer.closed() as u64 >= block.len() as u64 / 2,
            "the summary no longer reaches the end of the take"
        );

        let (min, max) = writer.since(0);
        assert_eq!(max.iter().copied().fold(f32::NEG_INFINITY, f32::max), 1.0);
        assert_eq!(min.iter().copied().fold(f32::INFINITY, f32::min), -1.0);
    }

    /// **A rebuild's progress survives a decimation instead of describing the
    /// wrong stretch of the take.** A report taken before the writer
    /// decimates names bucket indices in the old, finer numbering; replaying
    /// it once the bucket has doubled, as [`super::Cache::extend_progress`]
    /// does downstream, has to notice the change and start over from index 0
    /// rather than carry the old count forward onto buckets that no longer
    /// mean what they meant. This drives [`publish_progress`] -- what
    /// `rebuild_peaks` actually calls -- across a real decimation and checks
    /// the replayed result against the writer's own truth.
    #[test]
    fn progress_reseeds_at_the_start_when_a_take_decimates() {
        let mut writer = PeakWriter::new(1);
        writer.peaks.bucket = 1;

        let mut block = vec![0.0f32; LIVE_MAX_BUCKETS * 2 + 16];

        for (at, sample) in block.iter_mut().enumerate() {
            *sample = (at % 7) as f32 - 3.0;
        }

        let mut published = 0usize;
        let mut bucket_seen = writer.shape().0;
        let mut reports: Vec<(u32, u8, Vec<f32>, Vec<f32>)> = Vec::new();

        // A block at a time, the way `rebuild_peaks` itself calls in --
        // enough passes that more than one report is taken, and that at
        // least one of them straddles the decimation.
        for chunk in block.chunks(4_096) {
            writer.push(chunk);

            publish_progress(
                &writer,
                &mut published,
                &mut bucket_seen,
                &mut |bucket, channels, min, max| {
                    reports.push((bucket, channels, min.to_vec(), max.to_vec()));
                },
            );
        }

        assert!(
            reports.iter().any(|(bucket, ..)| *bucket != reports[0].0),
            "the take never actually crossed a decimation, so this proves nothing"
        );

        // Replay the reports the way `Cache::extend_progress` does: reset to
        // empty the moment the bucket changes, append otherwise.
        let mut replayed = Peaks::new(reports[0].0, reports[0].1);

        for (bucket, channels, min, max) in &reports {
            if replayed.bucket != *bucket || replayed.channels != *channels {
                replayed = Peaks::new(*bucket, *channels);
            }

            if let Some(level) = replayed.levels.first_mut() {
                level.min.extend_from_slice(min);
                level.max.extend_from_slice(max);
            }
        }

        let (truth_min, truth_max) = writer.since(0);

        assert_eq!(
            replayed.levels[0].min, truth_min,
            "the replayed progress does not match the take's real finest level"
        );
        assert_eq!(replayed.levels[0].max, truth_max);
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

        assert_eq!(level_for(64, u32::MAX), PEAK_LEVELS - 1);

        for want in [1u32, 63, 64, 65, 1_000, 100_000, u32::MAX] {
            assert_eq!(
                level_for(api::PEAK_BUCKET, want),
                api::peak_level(want) as usize
            );
        }
    }

    /// A `tracing` writer that just remembers everything logged through it,
    /// as text -- there is no other way from here to tell "warned once" from
    /// "warned on every ask" apart.
    #[derive(Clone, Default)]
    struct Capture(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl Capture {
        fn take(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    impl std::io::Write for Capture {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
        type Writer = Capture;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    /// **A broken summary's warning does not repeat across separate asks,
    /// only within a burst of concurrent ones.** 70741b5e's guard coalesces a
    /// burst of concurrent asks racing the same broken summary, but releases
    /// its claim the moment one `load_peaks` call ends -- so a second,
    /// *later* call for a file that is still exactly as broken used to warn
    /// all over again. This is the sequential case that guard never covered;
    /// see `concurrent_asks_for_a_broken_summary_warn_only_once`
    /// (`crate::web::tests`) for the concurrent one (ef1eb8fc).
    #[test]
    fn a_broken_summarys_warning_does_not_repeat_across_separate_asks() {
        use crate::storage::{Memory, Storage};

        let storage = Memory::new();
        let dir = Path::new("/asks");

        // A RIFF/WAVE header that never reaches a `fmt ` or `data` chunk --
        // genuinely unrebuildable, the same fixture
        // `a_broken_takes_load_error_reads_the_same_on_every_attempt`
        // (`crate::web::tests`) uses for a load that fails the same way
        // every time. The take never gets fixed between asks, so nothing
        // here should ever tell a later ask apart from an earlier one.
        storage
            .write(&dir.join("broken.wav"), b"RIFF\x04\0\0\0WAVE")
            .unwrap();
        storage
            .write(
                &crate::testing::peaks_path(api::RecordingId::new(101)),
                b"not a peaks file",
            )
            .unwrap();

        let capture = Capture::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(capture.clone())
            .with_ansi(false)
            .finish();

        tracing::subscriber::with_default(subscriber, || {
            for attempt in 0..3 {
                let result = load_peaks(
                    &storage,
                    &crate::testing::peaks_path(api::RecordingId::new(101)),
                );
                assert!(
                    result.is_err(),
                    "attempt {attempt}: a corrupt summary must return no-data for queued repair"
                );
            }
        });

        let log = capture.take();
        assert_eq!(
            log.matches("Unreadable waveform summary").count(),
            1,
            "a later ask for the same still-broken file should not warn again: {log}"
        );
    }

    /// **A summary that changes underneath it, even into a different kind of
    /// broken, is worth warning about again** -- the part of
    /// [`super::Signature`] a repeated error message alone would miss: the
    /// corrupt bytes here read differently each time, so only the content
    /// hash, not the (identically-worded) decode error, tells the second
    /// break from the first (ef1eb8fc).
    #[test]
    fn a_changed_summary_warns_again_even_though_the_wav_did_not_change() {
        use crate::storage::{Memory, Storage};

        let storage = Memory::new();
        let dir = Path::new("/asks");

        storage
            .write(&dir.join("changed.wav"), b"RIFF\x04\0\0\0WAVE")
            .unwrap();
        storage
            .write(
                &crate::testing::peaks_path(api::RecordingId::new(102)),
                b"not a peaks file",
            )
            .unwrap();

        let capture = Capture::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(capture.clone())
            .with_ansi(false)
            .finish();

        tracing::subscriber::with_default(subscriber, || {
            for _ in 0..2 {
                assert!(
                    load_peaks(
                        &storage,
                        &crate::testing::peaks_path(api::RecordingId::new(102)),
                    )
                    .is_err()
                );
            }

            // Still corrupt, but not the same bytes -- as if a `Repair` or a
            // `Rebuild` touched the file without actually fixing it.
            storage
                .write(
                    &crate::testing::peaks_path(api::RecordingId::new(102)),
                    b"still not a peaks file, but different",
                )
                .unwrap();

            assert!(
                load_peaks(
                    &storage,
                    &crate::testing::peaks_path(api::RecordingId::new(102)),
                )
                .is_err()
            );
        });

        let log = capture.take();
        assert_eq!(
            log.matches("Unreadable waveform summary").count(),
            2,
            "the summary changing underneath it should be worth a second warning: {log}"
        );
    }

    mod check_and_repair {
        use std::path::Path;

        use crate::storage::{Memory, Storage};
        use crate::tracks::wav;

        use super::super::{FileIssue, check, open_wav, rebuild_peaks, repair, store_peaks};

        const DIR: &str = "/takes";
        fn summary() -> std::path::PathBuf {
            crate::testing::peaks_path(api::RecordingId::new(1))
        }

        fn wav_spec() -> wav::WavSpec {
            wav::WavSpec {
                channels: 2,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: wav::SampleFormat::Float,
            }
        }

        /// Write an ordinary take of `frames` stereo frames straight to
        /// `storage`, then patch its data chunk's declared size down --
        /// **a fixture with a wrapped or stale header**, standing in for a
        /// take past the old 4 GiB ceiling (47adc740) without writing
        /// gigabytes to build one.
        fn write_wrapped_fixture(storage: &Memory, name: &str, frames: u32) {
            let mut cursor = std::io::Cursor::new(Vec::new());
            {
                let mut writer = wav::Writer::new(&mut cursor, wav_spec()).unwrap();
                for n in 0..frames * 2 {
                    writer.write_sample(n as f32 / 100.0).unwrap();
                }
                writer.finalize().unwrap();
            }

            let mut bytes = cursor.into_inner();
            let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
            bytes[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());

            storage.write(&Path::new(DIR).join(name), &bytes).unwrap();
        }

        /// The same wrapped fixture as [`write_wrapped_fixture`], with an
        /// extra `LIST` chunk spliced in ahead of `fmt ` -- standing in for
        /// an imported file's own metadata, which a header rewrite would
        /// silently drop.
        fn write_wrapped_fixture_with_extra_chunk(storage: &Memory, name: &str, frames: u32) {
            let mut cursor = std::io::Cursor::new(Vec::new());
            {
                let mut writer = wav::Writer::new(&mut cursor, wav_spec()).unwrap();
                for n in 0..frames * 2 {
                    writer.write_sample(n as f32 / 100.0).unwrap();
                }
                writer.finalize().unwrap();
            }

            let mut bytes = cursor.into_inner();
            let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
            bytes[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());

            let fmt_at = bytes.windows(4).position(|w| w == b"fmt ").unwrap();
            let mut extra = b"LIST".to_vec();
            extra.extend_from_slice(&4u32.to_le_bytes());
            extra.extend_from_slice(b"INFO");
            bytes.splice(fmt_at..fmt_at, extra);

            storage.write(&Path::new(DIR).join(name), &bytes).unwrap();
        }

        /// The same wrapped fixture, with a *different* extra chunk than
        /// [`write_wrapped_fixture_with_extra_chunk`] -- a `bext` alongside
        /// the `LIST` rather than the `LIST` alone, standing in for the file
        /// having changed (a second import, an edit from outside livemix)
        /// since an earlier preview named its own loss.
        fn write_wrapped_fixture_with_two_extra_chunks(storage: &Memory, name: &str, frames: u32) {
            let mut cursor = std::io::Cursor::new(Vec::new());
            {
                let mut writer = wav::Writer::new(&mut cursor, wav_spec()).unwrap();
                for n in 0..frames * 2 {
                    writer.write_sample(n as f32 / 100.0).unwrap();
                }
                writer.finalize().unwrap();
            }

            let mut bytes = cursor.into_inner();
            let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
            bytes[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());

            let fmt_at = bytes.windows(4).position(|w| w == b"fmt ").unwrap();
            let mut extra = b"LIST".to_vec();
            extra.extend_from_slice(&4u32.to_le_bytes());
            extra.extend_from_slice(b"INFO");
            extra.extend_from_slice(b"bext");
            extra.extend_from_slice(&4u32.to_le_bytes());
            extra.extend_from_slice(b"DESC");
            bytes.splice(fmt_at..fmt_at, extra);

            storage.write(&Path::new(DIR).join(name), &bytes).unwrap();
        }

        /// The same wrapped fixture, but for a four-channel take with a
        /// genuine `WAVEFORMATEXTENSIBLE` channel mask -- standing in for an
        /// imported multichannel file whose header also wrapped or went
        /// stale.
        fn write_wrapped_fixture_with_channel_mask(storage: &Memory, name: &str, frames: u32) {
            let spec = wav::WavSpec {
                channels: 4,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: wav::SampleFormat::Float,
            };

            let mut cursor = std::io::Cursor::new(Vec::new());
            {
                let mut writer = wav::Writer::new(&mut cursor, spec).unwrap();
                for n in 0..frames * 4 {
                    writer.write_sample(n as f32 / 100.0).unwrap();
                }
                writer.finalize().unwrap();
            }

            let mut bytes = cursor.into_inner();
            let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
            bytes[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());

            let fmt_at = bytes.windows(4).position(|w| w == b"fmt ").unwrap();
            let mask_at = fmt_at + 8 + 20;
            bytes[mask_at..mask_at + 4].copy_from_slice(&0x3u32.to_le_bytes());

            storage.write(&Path::new(DIR).join(name), &bytes).unwrap();
        }

        /// Write an ordinary, healthy take of `frames` stereo frames.
        fn write_healthy_fixture(storage: &Memory, name: &str, frames: u32) {
            let path = Path::new(DIR).join(name);
            let mut cursor = std::io::Cursor::new(Vec::new());
            let mut writer = wav::Writer::new(&mut cursor, wav_spec()).unwrap();
            for n in 0..frames * 2 {
                writer.write_sample(n as f32 / 100.0).unwrap();
            }
            writer.finalize().unwrap();
            storage.write(&path, &cursor.into_inner()).unwrap();
        }

        /// **A healthy take with a matching, complete summary reports
        /// nothing wrong.**
        #[test]
        fn a_healthy_take_reports_no_issues() {
            let storage = Memory::new();
            write_healthy_fixture(&storage, "take.wav", 64);

            let peaks = rebuild_peaks(
                &storage,
                &Path::new(DIR).join("take.wav"),
                api::SampleFormat::Float32,
                |_, _, _, _| {},
            )
            .unwrap();
            store_peaks(&storage, &summary(), &peaks).unwrap();

            let result = check(
                &storage,
                &Path::new(DIR).join("take.wav"),
                Some(&summary()),
                64,
            )
            .unwrap();
            assert!(result.ok(), "{:?}", result.issues);
            assert!(!result.repairable());
        }

        #[test]
        fn rebuild_progress_measures_recovered_audio_in_frames() {
            let storage = Memory::new();
            write_wrapped_fixture(&storage, "progress.wav", 10_003);
            let mut progress = Vec::new();
            super::super::rebuild_peaks_with_progress(
                &storage,
                &Path::new(DIR).join("progress.wav"),
                api::SampleFormat::Float32,
                |_, _, _, _| {},
                |frames, total| progress.push((frames, total)),
            )
            .unwrap();
            assert_eq!(progress.first(), Some(&(0, 10_003)));
            assert_eq!(progress.last(), Some(&(10_003, 10_003)));
            assert!(
                progress
                    .iter()
                    .any(|(frames, _)| *frames > 0 && *frames < 10_003)
            );
            assert!(progress.windows(2).all(|pair| pair[0].0 <= pair[1].0));
            assert!(
                progress
                    .iter()
                    .all(|(frames, total)| *total == 10_003 && frames <= total)
            );
        }

        /// **A wrapped header is found**, against the file's own recovered
        /// length -- the issue [`super::super::repair`] exists to fix.
        #[test]
        fn a_wrapped_header_is_found() {
            let storage = Memory::new();
            write_wrapped_fixture(&storage, "wrapped.wav", 50);

            let result = check(
                &storage,
                &Path::new(DIR).join("wrapped.wav"),
                Some(&summary()),
                50,
            )
            .unwrap();

            assert!(
                result.issues.contains(&FileIssue::HeaderLength {
                    declared_frames: 1,
                    actual_frames: 50,
                }),
                "{:?}",
                result.issues
            );
            assert!(result.repairable());
            assert!(result.needs_rewrite());
        }

        /// **A header mismatch on a file that also carries something a
        /// rewrite cannot preserve offers no ordinary rewrite, and nothing
        /// else to fix in its place** -- but the loss preview quantifies
        /// exactly what an explicit, loss-accepting repair would discard,
        /// honestly: the spliced `LIST` chunk's own bytes, never the header
        /// length mismatch dressed up as the amount lost. `check` says why
        /// ([`FileIssue::UnsupportedForRewrite`]), and `repair` itself
        /// refuses without a matching acceptance as a second line of
        /// defense.
        #[test]
        fn an_unsupported_layout_blocks_the_rewrite() {
            let storage = Memory::new();
            write_wrapped_fixture_with_extra_chunk(&storage, "extra.wav", 50);

            // A summary that already covers the take, so `Peaks` cannot also
            // be a reason something here reads as fixable.
            let peaks = rebuild_peaks(
                &storage,
                &Path::new(DIR).join("extra.wav"),
                api::SampleFormat::Float32,
                |_, _, _, _| {},
            )
            .unwrap();
            store_peaks(&storage, &summary(), &peaks).unwrap();

            let result = check(
                &storage,
                &Path::new(DIR).join("extra.wav"),
                Some(&summary()),
                50,
            )
            .unwrap();

            assert!(
                result.issues.contains(&FileIssue::HeaderLength {
                    declared_frames: 1,
                    actual_frames: 50,
                }),
                "{:?}",
                result.issues
            );
            assert!(!result.needs_rewrite());
            assert!(
                !result.repairable(),
                "nothing here should read as fixable: {:?}",
                result.issues
            );

            let (loss, token) = result.loss_preview().expect("a loss preview");
            assert_eq!(
                loss.discarded_bytes(),
                12,
                "the spliced LIST chunk is 8 bytes of header plus 4 of content: {loss:?}"
            );
            assert_eq!(
                loss.items,
                vec![wav::LossItem::Chunk {
                    id: *b"LIST",
                    kind: wav::ChunkKind::Info,
                    bytes: 12,
                }],
                "{loss:?}"
            );

            assert!(
                repair(&storage, Path::new(DIR), "extra.wav", None).is_err(),
                "repair itself must refuse this file even if a caller ignores the check"
            );

            let stale = repair(
                &storage,
                Path::new(DIR),
                "extra.wav",
                Some(token.wrapping_add(1)),
            );
            assert!(
                stale
                    .as_ref()
                    .err()
                    .is_some_and(super::super::is_stale_loss_preview),
                "a token from a different plan should be refused as stale: {stale:?}"
            );

            let frames = repair(&storage, Path::new(DIR), "extra.wav", Some(token))
                .expect("the exact accepted token should be honored");
            assert_eq!(frames, 50);

            let reader = open_wav(&storage, &Path::new(DIR).join("extra.wav")).unwrap();
            assert!(
                !reader.unsupported_layout(),
                "the rewrite should have dropped the LIST chunk it warned about"
            );
            assert_eq!(reader.duration(), 50);
        }

        /// **A recording whose stored frame count disagrees with its file is
        /// found**, whether or not the header itself is fine. On its own,
        /// this needs no rewrite.
        #[test]
        fn a_frame_count_mismatch_is_found() {
            let storage = Memory::new();
            write_healthy_fixture(&storage, "take.wav", 64);

            let result = check(
                &storage,
                &Path::new(DIR).join("take.wav"),
                Some(&summary()),
                10,
            )
            .unwrap();

            assert!(!result.needs_rewrite());
            assert!(
                result.issues.contains(&FileIssue::FrameCount {
                    recorded_frames: 10,
                    actual_frames: 64,
                }),
                "{:?}",
                result.issues
            );
        }

        /// **A missing, or a too-short, `.peaks` summary is found.**
        #[test]
        fn a_missing_peaks_summary_is_found() {
            let storage = Memory::new();
            write_healthy_fixture(&storage, "take.wav", 640);

            let result = check(
                &storage,
                &Path::new(DIR).join("take.wav"),
                Some(&summary()),
                640,
            )
            .unwrap();
            assert!(
                result.issues.contains(&FileIssue::Peaks),
                "{:?}",
                result.issues
            );

            // A summary that covers only part of the take is the same issue.
            let mut short = rebuild_peaks(
                &storage,
                &Path::new(DIR).join("take.wav"),
                api::SampleFormat::Float32,
                |_, _, _, _| {},
            )
            .unwrap();
            for level in &mut short.levels {
                level.min.truncate(4);
                level.max.truncate(4);
            }
            store_peaks(&storage, &summary(), &short).unwrap();

            let result = check(
                &storage,
                &Path::new(DIR).join("take.wav"),
                Some(&summary()),
                640,
            )
            .unwrap();
            assert!(
                result.issues.contains(&FileIssue::Peaks),
                "{:?}",
                result.issues
            );
        }

        /// **Repairing a wrapped take rewrites its header from the real
        /// audio, and changes nothing about the samples themselves.**
        #[test]
        fn repair_rewrites_a_wrapped_takes_header() {
            let storage = Memory::new();
            write_wrapped_fixture(&storage, "wrapped.wav", 50);

            let frames = repair(&storage, Path::new(DIR), "wrapped.wav", None).unwrap();
            assert_eq!(frames, 50);

            let mut reader = open_wav(&storage, &Path::new(DIR).join("wrapped.wav")).unwrap();
            assert_eq!(
                reader.header_mismatch(),
                None,
                "the repair should read clean"
            );
            assert_eq!(reader.duration(), 50);

            let expected: Vec<f32> = (0..100).map(|n| n as f32 / 100.0).collect();
            let read: Vec<f32> = reader.samples::<f32>().collect::<Result<_, _>>().unwrap();
            assert_eq!(read, expected, "repair must not touch a single sample");

            // The temporary file used to build the repair does not linger.
            assert!(
                storage
                    .open(&Path::new(DIR).join("wrapped.wav.repair"))
                    .is_err(),
                "the temporary repair file should have been renamed away"
            );
        }

        /// **A repaired take passes its own check afterwards**, once the
        /// caller stores the corrected frame count back (which `repair`
        /// itself does not do -- see its own doc comment).
        #[test]
        fn a_repaired_take_passes_its_own_check() {
            let storage = Memory::new();
            write_wrapped_fixture(&storage, "wrapped.wav", 50);

            let frames = repair(&storage, Path::new(DIR), "wrapped.wav", None).unwrap();

            let peaks = rebuild_peaks(
                &storage,
                &Path::new(DIR).join("wrapped.wav"),
                api::SampleFormat::Float32,
                |_, _, _, _| {},
            )
            .unwrap();
            store_peaks(&storage, &summary(), &peaks).unwrap();

            let result = check(
                &storage,
                &Path::new(DIR).join("wrapped.wav"),
                Some(&summary()),
                frames,
            )
            .unwrap();
            assert!(result.ok(), "{:?}", result.issues);
        }

        /// Sanity: the identifier summary and `store_peaks`/`rebuild_peaks` agree on
        /// where a take's summary lives, which every test above leans on.
        #[test]
        fn the_summary_lands_where_check_looks_for_it() {
            let storage = Memory::new();
            write_healthy_fixture(&storage, "take.wav", 4);
            let peaks = rebuild_peaks(
                &storage,
                &Path::new(DIR).join("take.wav"),
                api::SampleFormat::Float32,
                |_, _, _, _| {},
            )
            .unwrap();
            store_peaks(&storage, &summary(), &peaks).unwrap();
            assert!(storage.read(&summary()).is_ok());
        }

        /// **A genuine channel mask combines with a header mismatch just
        /// like an extra chunk does** -- quantified honestly (four bytes,
        /// the mask field alone) and explicitly repairable by naming the
        /// token back.
        #[test]
        fn a_channel_mask_is_previewed_and_explicitly_repairable() {
            let storage = Memory::new();
            write_wrapped_fixture_with_channel_mask(&storage, "masked.wav", 50);

            let result = check(
                &storage,
                &Path::new(DIR).join("masked.wav"),
                Some(&summary()),
                50,
            )
            .unwrap();
            assert!(!result.needs_rewrite());

            let (loss, token) = result.loss_preview().expect("a loss preview");
            assert_eq!(loss.items, vec![wav::LossItem::ChannelMask { mask: 0x3 }]);
            assert_eq!(
                loss.discarded_bytes(),
                4,
                "a channel mask is quantified as the mask field's own width, never a fabricated \
                 estimate: {loss:?}"
            );

            assert!(
                repair(&storage, Path::new(DIR), "masked.wav", None).is_err(),
                "an ordinary repair must not touch a file with a real channel mask"
            );

            let frames = repair(&storage, Path::new(DIR), "masked.wav", Some(token))
                .expect("the exact accepted token should be honored");
            assert_eq!(frames, 50);

            let reader = open_wav(&storage, &Path::new(DIR).join("masked.wav")).unwrap();
            assert!(
                !reader.unsupported_layout(),
                "the rewrite should have replaced the mask with the writer's own zeroed one"
            );
        }

        /// **Declining leaves the file untouched, and a file that changes
        /// after a preview invalidates it** -- an approval is bound to the
        /// exact file it was taken from, not to the recording in general.
        #[test]
        fn declining_leaves_the_file_untouched_and_a_changed_file_invalidates_approval() {
            let storage = Memory::new();
            write_wrapped_fixture_with_extra_chunk(&storage, "extra.wav", 50);
            let original = storage.read(&Path::new(DIR).join("extra.wav")).unwrap();

            let first = check(
                &storage,
                &Path::new(DIR).join("extra.wav"),
                Some(&summary()),
                50,
            )
            .unwrap();
            let (_, first_token) = first.loss_preview().expect("a loss preview");

            // Declining -- an ordinary repair, or simply doing nothing --
            // leaves the file exactly as it was.
            assert!(repair(&storage, Path::new(DIR), "extra.wav", None).is_err());
            assert_eq!(
                storage.read(&Path::new(DIR).join("extra.wav")).unwrap(),
                original,
                "declining must not change a single byte of the file"
            );

            // The file changes underneath that approval -- a second,
            // different extra chunk, standing in for a second import or an
            // edit made from outside livemix.
            write_wrapped_fixture_with_two_extra_chunks(&storage, "extra.wav", 50);
            let changed = storage.read(&Path::new(DIR).join("extra.wav")).unwrap();
            assert_ne!(
                changed, original,
                "the fixture should have actually changed"
            );

            let stale = repair(&storage, Path::new(DIR), "extra.wav", Some(first_token));
            assert!(
                stale
                    .as_ref()
                    .err()
                    .is_some_and(super::super::is_stale_loss_preview),
                "an approval taken before the file changed must not carry over: {stale:?}"
            );
            assert_eq!(
                storage.read(&Path::new(DIR).join("extra.wav")).unwrap(),
                changed,
                "a refused repair must leave the (changed) file exactly as it was"
            );

            // The fresh preview's own token still works.
            let second = check(
                &storage,
                &Path::new(DIR).join("extra.wav"),
                Some(&summary()),
                50,
            )
            .unwrap();
            let (_, second_token) = second.loss_preview().expect("a loss preview");
            assert_ne!(
                first_token, second_token,
                "a different loss plan should not share the earlier token"
            );
            assert!(repair(&storage, Path::new(DIR), "extra.wav", Some(second_token)).is_ok());
        }
    }
}
