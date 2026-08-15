//! What a take is on disk: a WAV, and a summary of it to draw.
//!
//! Two files per take, named off the same stem:
//!
//! ```text
//! 20260815T142305-<RecordingId>.wav    f32, the strip's width, the graph rate
//! 20260815T142305-<RecordingId>.peaks  min/max per bucket, for the waveform
//! ```
//!
//! The stem is when the take started, then the take's own identifier. The
//! timestamp is first so a directory listing sorts into the order things were
//! recorded — which is what makes the directory readable without livemix — and
//! the identifier is there because two strips armed together start in the same
//! millisecond and would otherwise collide. Nothing needs escaping: every
//! identifier here prints as URL-safe base64.
//!
//! The audio is raw f32 at the graph's own rate: no encoding, no dithering, and
//! nothing to decide. What livemix captured is what is on the disk, which is the
//! only form worth keeping for something that will be dragged into an editor.
//!
//! ## Why there is a second file
//!
//! A minute of stereo audio is about twenty megabytes and roughly two thousand
//! pixels of lane. Sending the samples to a browser to have it throw away
//! 99.99% of them is the wrong shape of answer, so the peaks are accumulated as
//! the take is written — which costs one `peak_abs` per bucket over samples
//! already in cache — and it is the summary that crosses the wire.
//!
//! **The WAV is the truth and the summary is a convenience.** A peaks file that
//! is missing or will not decode is rebuilt by reading the WAV, which is the
//! same answer the cache gives a payload it cannot read: what can be worked out
//! again is never a reason to fail.
//!
//! That is also why the summary file is written **once, when a take finishes**,
//! rather than as the take grows. Rewriting it every tick is quadratic in the
//! length of the take — a ten-minute recording would end up writing a megabyte
//! four times a second — and it buys nothing, because a crash mid-take leaves a
//! WAV the summary can be rebuilt from. While a take is being written its
//! waveform lives in shared state instead, published as a run of appends; see
//! [`PeakWriter::since`] and `SharedState::extend_peaks`.

use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api::RecordingId;
use musli::{Decode, Encode};

/// How many frames one drawn column of a waveform stands for.
///
/// A tenth of a millisecond at 48 kHz is finer than any lane is ever drawn, so
/// zooming in stays honest and the browser downsamples the summary rather than
/// asking for a better one. It costs about 16 KB a minute a channel, against
/// about 11 MB for the audio itself.
pub(crate) const PEAK_BUCKET: u32 = 256;

/// The extension a take's audio is written under.
pub(crate) const WAV: &str = "wav";
/// The extension its summary is written under.
pub(crate) const PEAKS: &str = "peaks";

/// A take's waveform, as the lane draws it.
///
/// `musli::storage` — compact and positional — for the reason the `timings`
/// cache row uses it: only this build ever reads it back, and a summary that
/// will not decode is rebuilt from the audio rather than mourned. That does mean
/// a field added here invalidates every existing summary, which is exactly the
/// cost the rebuild makes affordable.
#[derive(Debug, Default, Clone, PartialEq, Encode, Decode)]
pub(crate) struct Peaks {
    /// How many frames each bucket covers.
    pub(crate) bucket: u32,
    /// How many channels are interleaved in `min` and `max`.
    pub(crate) channels: u8,
    /// The lowest and highest sample in each bucket, one pair per channel per
    /// bucket, interleaved the way the audio is.
    ///
    /// Both rather than an absolute peak: a waveform drawn from `|peak|`
    /// mirrored about the centre is symmetrical, which is a shape almost no
    /// real signal has, and asymmetry is exactly what a look at a waveform is
    /// for — it is how a clipped take and a DC offset are recognised at a
    /// glance.
    pub(crate) min: Vec<f32>,
    pub(crate) max: Vec<f32>,
}

impl Peaks {
    /// How many buckets this summary holds.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        let channels = usize::from(self.channels).max(1);
        self.min.len() / channels
    }

    /// The buckets in `range`, as two runs.
    ///
    /// What a take is actually handed. A summary belongs to a *file*, and after
    /// a cut two takes name one file at different offsets — so what each of them
    /// is drawn from is its own stretch of it, taken here rather than by each
    /// caller working the arithmetic out again.
    ///
    /// A range past the end is not an error: a take being recorded is asked
    /// about a moment after it grew, so the answer is simply whatever is there.
    pub(crate) fn slice(&self, from: usize, to: usize) -> (&[f32], &[f32]) {
        let channels = usize::from(self.channels).max(1);
        let len = self.len();

        let from = from.min(len) * channels;
        let to = to.min(len) * channels;

        if from >= to {
            return (&[], &[]);
        }

        (&self.min[from..to], &self.max[from..to])
    }

    pub(crate) fn to_storage(&self) -> Result<Vec<u8>, musli::storage::Error> {
        musli::storage::to_vec(self)
    }

    pub(crate) fn from_storage(bytes: &[u8]) -> Result<Self, musli::storage::Error> {
        musli::storage::from_slice(bytes)
    }
}

/// Accumulates a take's summary as it is written.
///
/// Fed the same interleaved samples the WAV gets, and carries whatever part of a
/// bucket is left over between calls — the disk writer sees whatever happened to
/// have accumulated in the ring, which has nothing to do with where the bucket
/// boundaries fall.
pub(crate) struct PeakWriter {
    peaks: Peaks,
    /// The bucket being accumulated, one pair per channel.
    min: [f32; api::MAX_CHANNELS],
    max: [f32; api::MAX_CHANNELS],
    /// How many frames of it are in.
    frames: u32,
}

impl PeakWriter {
    pub(crate) fn new(channels: u8) -> Self {
        Self {
            peaks: Peaks {
                bucket: PEAK_BUCKET,
                channels: channels.max(1),
                min: Vec::new(),
                max: Vec::new(),
            },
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

        for channel in 0..channels {
            // A bucket that took no samples is silence rather than infinity,
            // which is what a `points` attribute built from it would otherwise
            // become; see `plugin_curve::bounded`.
            let (min, max) = if self.frames == 0 {
                (0.0, 0.0)
            } else {
                (self.min[channel], self.max[channel])
            };

            self.peaks.min.push(min);
            self.peaks.max.push(max);
        }

        self.min = [f32::INFINITY; api::MAX_CHANNELS];
        self.max = [f32::NEG_INFINITY; api::MAX_CHANNELS];
        self.frames = 0;
    }

    /// How many buckets are *closed*, and so final.
    ///
    /// The bucket in progress is deliberately not counted. It is at most one
    /// bucket — five milliseconds — behind, and leaving it out is what lets the
    /// summary be published as a run of *appends*: a partial bucket handed over
    /// and then handed over again, fuller, would be a column that had to be
    /// replaced rather than added, which is the one thing an append cannot do.
    #[inline]
    pub(crate) fn closed(&self) -> usize {
        self.peaks.len()
    }

    /// The closed buckets from `from` onwards, as two runs.
    ///
    /// What the live summary is published in: the caller remembers how much it
    /// has taken, so a take being recorded costs a tail per tick rather than a
    /// copy of everything so far. That difference is quadratic over a long take,
    /// which is exactly the length of take this matters for.
    #[inline]
    pub(crate) fn since(&self, from: usize) -> (&[f32], &[f32]) {
        self.peaks.slice(from, self.peaks.len())
    }

    /// How many frames each bucket covers, and how many channels it holds.
    #[inline]
    pub(crate) fn shape(&self) -> (u32, u8) {
        (self.peaks.bucket, self.peaks.channels)
    }

    /// Finish, closing whatever bucket is in progress.
    pub(crate) fn finish(mut self) -> Peaks {
        if self.frames > 0 {
            self.close();
        }

        self.peaks
    }
}

/// The stem a recording started at `started` is written under.
///
/// `started` is milliseconds since the epoch, which is what the caller has: the
/// audio thread does not read a clock, so when a recording began is stamped by
/// the control plane that started it.
///
/// Named after the *recording* and not after a take. A take is a stretch of one
/// and there may be several — a cut leaves two, a copy makes a third — so a file
/// named after a take would be named after one of the things that plays it.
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
///
/// Howard Hinnant's `civil_from_days`, which is the standard answer and is
/// exact for every date this will ever see. Here rather than pulled in with a
/// date library, because a stem is the only date livemix formats.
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

/// The audio file for a stem, within `directory`.
#[inline]
pub(crate) fn wav_path(directory: &Path, stem: &str) -> PathBuf {
    directory.join(format!("{stem}.{WAV}"))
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
    path: &Path,
    rate: u32,
    channels: u8,
) -> Result<hound::WavWriter<BufWriter<File>>> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| anyhow::anyhow!("Creating {}", parent.display()))?;
    }

    let file =
        File::create(path).with_context(|| anyhow::anyhow!("Creating {}", path.display()))?;

    hound::WavWriter::new(BufWriter::new(file), spec(rate, channels))
        .with_context(|| anyhow::anyhow!("Opening {} for writing", path.display()))
}

/// Read `frames` frames of a take, starting `offset` frames in, interleaved.
///
/// Answers how many frames were actually read, which is fewer than asked for at
/// the end of the file. The tail of `out` is left alone, so a caller that zeroed
/// it gets silence past the end and one that did not gets whatever it had — the
/// reader task zeroes, because a take that has run out is silence rather than a
/// repeat of its last block.
pub(crate) fn read_frames(
    reader: &mut hound::WavReader<BufReader<File>>,
    offset: u64,
    out: &mut [f32],
) -> Result<usize> {
    let channels = usize::from(reader.spec().channels.max(1));

    reader
        .seek(u32::try_from(offset).unwrap_or(u32::MAX))
        .with_context(|| anyhow::anyhow!("Seeking to frame {offset}"))?;

    let mut read = 0;

    for (n, sample) in reader.samples::<f32>().take(out.len()).enumerate() {
        out[n] = sample.context("Reading a sample")?;
        read = n + 1;
    }

    Ok(read / channels)
}

/// The same, for a take that is not as wide as where it is going.
///
/// **The stride is the file's, and the destination's is something else.**
/// [`read_frames`] fills `out` sample for sample, which is exactly right while
/// the two agree and is nonsense when they do not: a stereo file read into a
/// mono stride is left and right alternating down one channel, which comes out
/// garbled and at half speed. So the samples are read at the width they are
/// actually in, through `scratch`, and folded from there.
///
/// The fold is the natural one, which is what [`api::ChannelMap::AUTO`] means
/// everywhere else here: narrowing sums the extra channels in, widening repeats
/// what there is. Summing rather than averaging, because that is what every
/// other place two signals meet in this mixer does, and a pair of channels
/// carrying the same material is the case a downmix is usually reaching for.
///
/// `scratch` is the caller's so that a lane playing a mismatched take does not
/// allocate once per take per tick; it is resized here and its contents are not
/// read on the way in.
pub(crate) fn fold_frames(
    reader: &mut hound::WavReader<BufReader<File>>,
    offset: u64,
    out: &mut [f32],
    channels: usize,
    scratch: &mut Vec<f32>,
) -> Result<usize> {
    let width = usize::from(reader.spec().channels.max(1));
    let channels = channels.max(1);
    let frames = out.len() / channels;

    scratch.clear();
    scratch.resize(frames * width, 0.0);

    let read = read_frames(reader, offset, scratch)?;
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
///
/// Its own function because it is arithmetic with two directions and an
/// off-by-one in either is a channel silently dropped — and because a fold that
/// is wrong is audible as *something*, which is the hardest kind of bug to
/// notice. Every source channel lands somewhere and every destination is
/// written, whatever the two widths are.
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
///
/// The fallback for a summary that is missing or will not decode. Slow — it
/// reads the whole file — which is why it is a fallback and not the way the
/// summary is normally made.
pub(crate) fn rebuild_peaks(path: &Path) -> Result<Peaks> {
    let mut reader = hound::WavReader::open(path)
        .with_context(|| anyhow::anyhow!("Opening {}", path.display()))?;

    let channels = reader.spec().channels.min(u16::from(u8::MAX)) as u8;
    let mut peaks = PeakWriter::new(channels);
    let mut block = [0.0f32; 4096];
    let mut n = 0;

    for sample in reader.samples::<f32>() {
        block[n] = sample.context("Reading a sample")?;
        n += 1;

        if n == block.len() {
            peaks.push(&block);
            n = 0;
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
pub(crate) fn load_peaks(directory: &Path, file: &str) -> Result<Peaks> {
    let stem = Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file);

    let path = peaks_path(directory, stem);

    match std::fs::read(&path) {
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

    let peaks = rebuild_peaks(&directory.join(file))?;

    // Written back, so the rebuild happens once rather than on every look.
    if let Ok(bytes) = peaks.to_storage()
        && let Err(error) = std::fs::write(&path, &bytes)
    {
        tracing::warn!(?path, ?error, "Could not store the rebuilt summary");
    }

    Ok(peaks)
}

/// Store a take's summary beside its audio.
pub(crate) fn store_peaks(directory: &Path, stem: &str, peaks: &Peaks) -> Result<()> {
    let path = peaks_path(directory, stem);
    let bytes = peaks
        .to_storage()
        .context("Encoding the waveform summary")?;
    std::fs::write(&path, &bytes).with_context(|| anyhow::anyhow!("Writing {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use api::RecordingId;

    use super::{PeakWriter, Peaks, civil_from_days, stem};

    /// **A take that does not fit is folded, not restrided.**
    ///
    /// The bug this exists for: a stereo file read into a mono buffer sample for
    /// sample is left and right alternating down one channel, which plays
    /// garbled and at half speed. Asserted on the arithmetic rather than through
    /// a file, since what can go wrong here is the fold and not the reading.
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

        assert_eq!(peaks.len(), 2);
        assert_eq!(peaks.min, vec![-1.0, 0.1]);
        assert_eq!(peaks.max, vec![0.75, 0.4]);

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
        assert_eq!(peaks.len(), 2);
        assert_eq!(peaks.max, vec![0.5, 0.75]);
    }

    /// What a take is handed is its own stretch of the recording, which after a
    /// cut is not the whole of it.
    #[test]
    fn a_take_is_sliced_to_its_own_stretch() {
        let mut writer = PeakWriter::new(1);
        writer.peaks.bucket = 1;

        writer.push(&[0.1, 0.2, 0.3, 0.4]);
        let peaks = writer.finish();

        let (min, max) = peaks.slice(1, 3);
        assert_eq!(min, [0.2, 0.3]);
        assert_eq!(max, [0.2, 0.3]);

        // Past the end is whatever is there rather than an error: a take being
        // recorded is asked about a moment after it grew.
        let (min, _) = peaks.slice(3, 99);
        assert_eq!(min, [0.4]);

        let (min, _) = peaks.slice(99, 100);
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

        assert_eq!(peaks.len(), 1);
        assert_eq!(peaks.min, vec![0.5, -1.0]);
        assert_eq!(peaks.max, vec![1.0, -0.25]);
    }
}
