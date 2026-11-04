//! Reading a take kept as FLAC: lossless, so every sample decodes to exactly
//! the integer it was encoded from.

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use symphonia::core::audio::{AudioBufferRef, Signal};
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::default::codecs::FlacDecoder;
use symphonia::default::formats::FlacReader;

use crate::storage::Storage;

use super::wav;

/// The extension a FLAC take is kept under.
pub(crate) const FLAC: &str = "flac";

/// The magic every FLAC stream starts with.
pub(crate) const MAGIC: [u8; 4] = *b"fLaC";

/// What a FLAC can be read from.
pub(crate) trait Input: Read + Seek + Send + Sync + 'static {}

impl<T> Input for T where T: Read + Seek + Send + Sync + 'static {}

struct Source {
    handle: Box<dyn Input>,
    len: u64,
}

impl Read for Source {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.handle.read(buf)
    }
}

impl Seek for Source {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.handle.seek(pos)
    }
}

impl MediaSource for Source {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

/// A FLAC take, decoded a packet at a time into samples normalized the way
/// [`super::file::read_frames`] normalizes an integer WAV's.
pub(crate) struct Reader {
    format: FlacReader,
    decoder: FlacDecoder,
    spec: wav::WavSpec,
    frames: u64,
    /// The next sample [`Self::read`] hands out, counted across channels.
    position: u64,
    /// Decoded samples not yet handed out, interleaved and normalized.
    pending: Vec<f32>,
    taken: usize,
    /// The frame a seek asked for, until the packet holding it is decoded.
    target: Option<u64>,
    finished: bool,
}

impl Reader {
    pub(crate) fn new(mut handle: impl Input) -> Result<Self> {
        let len = handle.seek(SeekFrom::End(0))?;
        handle.seek(SeekFrom::Start(0))?;
        let handle: Box<dyn Input> = Box::new(handle);

        let stream = MediaSourceStream::new(
            Box::new(Source { handle, len }),
            MediaSourceStreamOptions::default(),
        );

        let format = FlacReader::try_new(stream, &FormatOptions::default())
            .context("Reading the FLAC header")?;

        let track = format
            .tracks()
            .first()
            .context("A FLAC stream with no audio")?;
        let params = &track.codec_params;

        let channels = params
            .channels
            .map(|channels| channels.count())
            .context("A FLAC stream with no channel count")?;
        let rate = params
            .sample_rate
            .context("A FLAC stream with no sample rate")?;
        let bits = params
            .bits_per_sample
            .context("A FLAC stream with no bit depth")?;

        ensure!(
            (1..=32).contains(&bits),
            "Unsupported FLAC bit depth {bits}"
        );

        let Some(frames) = params.n_frames else {
            bail!("A FLAC stream that does not say how long it is");
        };

        let decoder = FlacDecoder::try_new(params, &DecoderOptions::default())
            .context("Opening the FLAC decoder")?;

        Ok(Self {
            format,
            decoder,
            spec: wav::WavSpec {
                channels: u16::try_from(channels).unwrap_or(u16::MAX),
                sample_rate: rate,
                bits_per_sample: bits as u16,
                sample_format: wav::SampleFormat::Int,
            },
            frames,
            position: 0,
            pending: Vec::new(),
            taken: 0,
            target: None,
            finished: frames == 0,
        })
    }

    pub(crate) fn spec(&self) -> wav::WavSpec {
        self.spec
    }

    /// Frames this take holds, as its stream info says.
    pub(crate) fn duration(&self) -> u64 {
        self.frames
    }

    /// Reading on from where the last read stopped costs nothing: sequential
    /// playback asks for every block at its own offset.
    pub(crate) fn seek(&mut self, frame: u64) -> Result<()> {
        let frame = frame.min(self.frames);
        let width = u64::from(self.spec.channels.max(1));

        if frame * width == self.position {
            return Ok(());
        }

        self.pending.clear();
        self.taken = 0;
        self.position = frame * width;

        if frame == self.frames {
            self.finished = true;
            self.target = None;
            return Ok(());
        }

        self.format
            .seek(
                SeekMode::Accurate,
                SeekTo::TimeStamp {
                    ts: frame,
                    track_id: 0,
                },
            )
            .with_context(|| anyhow::anyhow!("Seeking a FLAC to frame {frame}"))?;
        self.decoder.reset();
        self.target = Some(frame);
        self.finished = false;
        Ok(())
    }

    /// Whether every frame has been read.
    pub(crate) fn finished(&self) -> bool {
        self.position >= self.frames * u64::from(self.spec.channels.max(1))
    }

    /// Fill `out` with interleaved samples from the current position,
    /// returning how many were written; fewer than asked means the take
    /// ended.
    pub(crate) fn read(&mut self, out: &mut [f32]) -> Result<usize> {
        let end = self.frames * u64::from(self.spec.channels.max(1));
        let want = out.len();
        let mut written = 0;

        while written < want {
            if self.taken == self.pending.len() {
                if self.finished || !self.decode()? {
                    break;
                }

                continue;
            }

            let left = usize::try_from(end - self.position).unwrap_or(usize::MAX);
            let count = (self.pending.len() - self.taken)
                .min(want - written)
                .min(left);

            if count == 0 {
                self.finished = true;
                break;
            }

            out[written..written + count]
                .copy_from_slice(&self.pending[self.taken..self.taken + count]);
            self.taken += count;
            written += count;
            self.position += count as u64;
        }

        Ok(written)
    }

    /// Decode the next packet into `pending`; `false` at the end of the
    /// stream.
    fn decode(&mut self) -> Result<bool> {
        let packet = match self.format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(error)) if error.kind() == io::ErrorKind::UnexpectedEof => {
                self.finished = true;
                return Ok(false);
            }
            Err(error) => return Err(error).context("Reading a FLAC packet"),
        };

        let ts = packet.ts();

        let decoded = self
            .decoder
            .decode(&packet)
            .with_context(|| anyhow::anyhow!("Decoding the FLAC packet at frame {ts}"))?;

        let AudioBufferRef::S32(buffer) = decoded else {
            bail!("The FLAC decoder produced something other than 32-bit samples");
        };

        let width = usize::from(self.spec.channels.max(1));
        let shift = 32 - u32::from(self.spec.bits_per_sample);
        let scale = (1u64 << (self.spec.bits_per_sample - 1)) as f32;
        let length = buffer.frames();

        let skip = match self.target {
            Some(target) => usize::try_from(target.saturating_sub(ts))
                .unwrap_or(usize::MAX)
                .min(length),
            None => 0,
        };

        if skip < length {
            self.target = None;
        }

        self.pending.clear();
        self.taken = 0;
        self.pending.reserve((length - skip) * width);

        let planes = buffer.planes();
        let planes = planes.planes();

        ensure!(
            planes.len() == width,
            "A FLAC packet with {} channels in a {width}-channel stream",
            planes.len()
        );

        for frame in skip..length {
            for plane in planes {
                self.pending.push((plane[frame] >> shift) as f32 / scale);
            }
        }

        Ok(true)
    }
}

/// The bit depth a floating-point take is kept at as FLAC, which holds
/// integers only. A step at 24 bits is far below anything a microphone or a
/// converter can tell apart.
pub(crate) const FLOAT_BITS: u16 = 24;

/// How many frames one FLAC frame holds, the size libFLAC uses by default.
const BLOCK: usize = 4096;

/// How a WAV's samples become the integers a FLAC holds.
#[derive(Clone, Copy)]
enum Quantize {
    Float,
    Int,
}

impl Quantize {
    fn of(spec: wav::WavSpec) -> Result<(Self, u16)> {
        match (spec.sample_format, spec.bits_per_sample) {
            (wav::SampleFormat::Float, 32) => Ok((Self::Float, FLOAT_BITS)),
            (wav::SampleFormat::Int, bits @ 8..=24) => Ok((Self::Int, bits)),
            (format, bits) => bail!("A {bits}-bit {format:?} WAV cannot be kept as FLAC"),
        }
    }
}

/// A take louder than full scale, which a FLAC cannot hold without clipping.
#[derive(Debug)]
pub(crate) struct TooLoud;

impl std::fmt::Display for TooLoud {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The take is louder than full scale, which a FLAC cannot hold")
    }
}

impl std::error::Error for TooLoud {}

/// Whether `error` is a refusal over [`TooLoud`].
pub(crate) fn is_too_loud(error: &anyhow::Error) -> bool {
    error
        .chain()
        .any(|cause| cause.downcast_ref::<TooLoud>().is_some())
}

/// Read a WAV's samples as the integers they become in a FLAC.
///
/// A float sample is scaled to [`FLOAT_BITS`]. Full scale itself is kept as
/// the loudest step there is, but anything louder than that is refused: a
/// FLAC cannot hold it, and clipping it would change the take.
fn quantized(
    reader: &mut super::file::WavReader,
    quantize: Quantize,
    out: &mut Vec<i32>,
    want: usize,
) -> Result<()> {
    out.clear();

    match quantize {
        Quantize::Float => {
            let scale = (1i64 << (FLOAT_BITS - 1)) as f64;
            let max = (1i64 << (FLOAT_BITS - 1)) - 1;

            for sample in reader.samples::<f32>().take(want) {
                let sample = f64::from(sample.context("Reading a sample")?);

                if !(sample.is_finite() && (-1.0..=1.0).contains(&sample)) {
                    return Err(anyhow::Error::new(TooLoud));
                }

                out.push(((sample * scale).round() as i64).min(max) as i32);
            }
        }
        Quantize::Int => {
            for sample in reader.samples::<i32>().take(want) {
                out.push(sample.context("Reading a sample")?);
            }
        }
    }

    Ok(())
}

/// **Encode the WAV at `from` into a new FLAC at `to`**, a frame at a time,
/// so a take of any length needs no more memory than one frame of it.
/// Returns how many frames were written.
///
/// The stream header is written first as a placeholder and rewritten once
/// the audio is in, with the total length, the checksum, and the block size
/// as both its bounds -- a short last block left as the minimum makes a
/// fixed-size stream read as a variable one, and symphonia then refuses
/// every frame of it.
pub(crate) fn encode(storage: &dyn Storage, from: &Path, to: &Path) -> Result<u64> {
    use flacenc::bitsink::ByteSink;
    use flacenc::component::{BitRepr, Stream};
    use flacenc::error::Verify;
    use flacenc::source::{Context as Tally, Fill, FrameBuf};

    let mut reader = super::file::open_wav(storage, from)?;
    let spec = reader.spec();
    let (quantize, bits) = Quantize::of(spec)?;
    let channels = usize::from(spec.channels);

    ensure!(
        (1..=8).contains(&channels),
        "A FLAC holds at most 8 channels, not {channels}"
    );

    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|(_, error)| anyhow::anyhow!("The FLAC encoder settings: {error}"))?;

    let mut stream = Stream::new(spec.sample_rate as usize, channels, usize::from(bits))
        .map_err(|error| anyhow::anyhow!("Describing the FLAC stream: {error}"))?;

    let header = |stream: &mut Stream, frames: usize, md5: &[u8; 16]| -> Result<Vec<u8>> {
        let info = stream.stream_info_mut();
        info.set_block_sizes(BLOCK, BLOCK)
            .map_err(|error| anyhow::anyhow!("Setting the FLAC block size: {error}"))?;
        info.set_total_samples(frames);
        info.set_md5_digest(md5);

        let mut sink = ByteSink::new();
        stream
            .write(&mut sink)
            .map_err(|error| anyhow::anyhow!("Writing the FLAC header: {error}"))?;
        Ok(sink.into_inner())
    };

    let mut out = io::BufWriter::new(
        storage
            .create(to)
            .with_context(|| anyhow::anyhow!("Creating {}", to.display()))?,
    );

    let placeholder = header(&mut stream, 0, &[0; 16])?;
    out.write_all(&placeholder)?;

    let mut buffer = FrameBuf::with_size(channels, BLOCK)
        .map_err(|error| anyhow::anyhow!("Sizing the FLAC frame: {error}"))?;
    let mut tally = Tally::new(usize::from(bits), channels);
    let mut samples = Vec::with_capacity(BLOCK * channels);

    loop {
        quantized(&mut reader, quantize, &mut samples, BLOCK * channels)?;
        samples.truncate(samples.len() - samples.len() % channels);

        if samples.is_empty() {
            break;
        }

        buffer
            .fill_interleaved(&samples)
            .map_err(|error| anyhow::anyhow!("Filling a FLAC frame: {error}"))?;
        tally
            .fill_interleaved(&samples)
            .map_err(|error| anyhow::anyhow!("Counting a FLAC frame: {error}"))?;

        let number = tally.current_frame_number().unwrap_or_default();
        let frame =
            flacenc::encode_fixed_size_frame(&config, &buffer, number, stream.stream_info())
                .map_err(|error| anyhow::anyhow!("Encoding FLAC frame {number}: {error}"))?;
        stream.stream_info_mut().update_frame_info(&frame);

        let mut sink = ByteSink::new();
        frame
            .write(&mut sink)
            .map_err(|error| anyhow::anyhow!("Writing FLAC frame {number}: {error}"))?;
        out.write_all(sink.as_slice())?;
    }

    let frames = tally.total_samples();
    let header = header(&mut stream, frames, &tally.md5_digest())?;

    ensure!(
        header.len() == placeholder.len(),
        "The FLAC header changed size from {} to {} bytes",
        placeholder.len(),
        header.len()
    );

    out.seek(SeekFrom::Start(0))?;
    out.write_all(&header)?;
    out.flush()?;

    let mut handle = out.into_inner().map_err(|error| error.into_error())?;
    handle.flush()?;
    drop(handle);

    Ok(frames as u64)
}

/// **Check that the FLAC at `flac` decodes to exactly the samples [`encode`]
/// made from the WAV at `wav`**, read back through the decoder playback uses
/// rather than trusting the encoder's own account.
pub(crate) fn verify(storage: &dyn Storage, wav: &Path, flac: &Path) -> Result<()> {
    let mut expected = super::file::open_wav(storage, wav)?;
    let spec = expected.spec();
    let (quantize, bits) = Quantize::of(spec)?;

    let handle = storage
        .open(flac)
        .with_context(|| anyhow::anyhow!("Opening {}", flac.display()))?;
    let mut decoded = Reader::new(handle)?;
    let got = decoded.spec();

    ensure!(
        (got.channels, got.sample_rate, got.bits_per_sample)
            == (spec.channels, spec.sample_rate, bits),
        "The FLAC does not describe the same audio as the WAV"
    );
    ensure!(
        decoded.duration() == expected.duration(),
        "The FLAC holds {} frames where the WAV holds {}",
        decoded.duration(),
        expected.duration()
    );

    let scale = (1u64 << (bits - 1)) as f32;
    let width = usize::from(spec.channels.max(1));
    let mut want = Vec::with_capacity(BLOCK * width);
    let mut read = vec![0.0f32; BLOCK * width];
    let mut at = 0u64;

    loop {
        quantized(&mut expected, quantize, &mut want, BLOCK * width)?;
        let count = decoded.read(&mut read)?;

        ensure!(
            count == want.len(),
            "The FLAC ends at a different place from the WAV, near frame {at}"
        );

        if count == 0 {
            return Ok(());
        }

        for (n, (&want, &got)) in want.iter().zip(&read[..count]).enumerate() {
            ensure!(
                want as f32 / scale == got,
                "The FLAC differs from the WAV at frame {}",
                at + (n / width) as u64
            );
        }

        at += (count / width) as u64;
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::path::Path;

    use flacenc::component::BitRepr;
    use flacenc::error::Verify;

    use crate::storage::Storage;
    use crate::tracks::wav;

    /// Deterministic noise at `bits`, so a fixture does not compress down to
    /// a handful of bytes and a seek has a real stream to search.
    pub(crate) fn noise(len: usize, bits: u32) -> Vec<i32> {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let half = 1i64 << (bits - 1);

        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                ((state % (2 * half as u64)) as i64 - half) as i32
            })
            .collect()
    }

    /// Encode interleaved samples as a FLAC with small blocks, so a short
    /// fixture still spans many packets.
    ///
    /// `flacenc` records the short last block as the stream's minimum block
    /// size, which makes a fixed-block stream read as a variable one and
    /// `symphonia` then refuses every frame header; libFLAC states the fixed
    /// size as both bounds, and so does this.
    pub(crate) fn encode(samples: &[i32], channels: usize, bits: usize, rate: usize) -> Vec<u8> {
        const BLOCK: usize = 1024;

        let Ok(config) = flacenc::config::Encoder::default().into_verified() else {
            panic!("the default encoder config is valid");
        };
        let source = flacenc::source::MemSource::from_samples(samples, channels, bits, rate);
        let mut stream = flacenc::encode_with_fixed_block_size(&config, source, BLOCK)
            .expect("encoding a FLAC fixture");
        stream
            .stream_info_mut()
            .set_block_sizes(BLOCK, BLOCK)
            .expect("a valid block size");
        let mut sink = flacenc::bitsink::ByteSink::new();
        stream.write(&mut sink).expect("writing a FLAC fixture");
        sink.as_slice().to_vec()
    }

    /// The same samples as both a WAV at `wav` and a FLAC at `flac`.
    pub(crate) fn write_pair(
        storage: &dyn Storage,
        wav: &Path,
        flac: &Path,
        samples: &[i32],
        channels: u16,
        bits: u16,
    ) {
        let spec = wav::WavSpec {
            channels,
            sample_rate: 48_000,
            bits_per_sample: bits,
            sample_format: wav::SampleFormat::Int,
        };
        let mut writer = wav::Writer::new(storage.create(wav).unwrap(), spec).unwrap();

        for &sample in samples {
            writer.write_sample(sample).unwrap();
        }

        writer.finalize().unwrap();

        let bytes = encode(samples, usize::from(channels), usize::from(bits), 48_000);
        storage.write(flac, &bytes).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::storage::Memory;
    use crate::tracks::file;

    use super::testing::{noise, write_pair};

    const FRAMES: usize = 20_000;

    fn format(bits: u16) -> api::SampleFormat {
        match bits {
            16 => api::SampleFormat::Int16,
            24 => api::SampleFormat::Int24,
            _ => api::SampleFormat::Int32,
        }
    }

    /// **A FLAC take reads back exactly the samples of the same take as a
    /// WAV**, front to back and after seeks in either direction, at every
    /// width and depth a take is likely to have.
    #[test]
    fn a_flac_take_reads_the_same_samples_as_its_wav() {
        for (channels, bits) in [(1u16, 16u16), (2, 16), (2, 24), (3, 24)] {
            let memory = Memory::new();
            let wav = Path::new("/takes/a.wav");
            let flac = Path::new("/takes/a.flac");
            let samples = noise(FRAMES * usize::from(channels), u32::from(bits));
            write_pair(&memory, wav, flac, &samples, channels, bits);

            let mut a = file::open(&memory, wav).unwrap();
            let mut b = file::open(&memory, flac).unwrap();
            assert!(matches!(b, file::Reader::Flac(_)));
            assert_eq!(a.spec(), b.spec(), "{channels} x {bits}");
            assert_eq!(a.duration(), FRAMES as u64);
            assert_eq!(b.duration(), FRAMES as u64);

            let width = usize::from(channels);
            let format = format(bits);
            let read = |reader: &mut file::Reader, at: u64, frames: usize| {
                let mut out = vec![0.0; frames * width];
                let read = file::read_frames(reader, at, format, &mut out).unwrap();
                out.truncate(read * width);
                out
            };

            let mut whole = Vec::new();
            let mut at = 0;

            while at < FRAMES as u64 {
                let block = read(&mut b, at, 1_000);
                assert_eq!(
                    block,
                    read(&mut a, at, 1_000),
                    "{channels} x {bits} at {at}"
                );
                at += (block.len() / width) as u64;
                whole.extend(block);
            }

            assert_eq!(whole.len(), samples.len());

            for at in [15_000, 3, 0, 19_999, 7_777, 20_000, 1_023, 1_024, 12_000] {
                assert_eq!(
                    read(&mut b, at, 2_048),
                    read(&mut a, at, 2_048),
                    "{channels} x {bits} after a seek to {at}"
                );
            }
        }
    }

    /// **A FLAC take's waveform rebuilds the same as its WAV's**, and a file
    /// check finds nothing to say about a header it does not have.
    #[test]
    fn a_flac_take_rebuilds_the_same_peaks_and_checks_clean() {
        let memory = Memory::new();
        let wav = Path::new("/takes/a.wav");
        let flac = Path::new("/takes/a.flac");
        let samples = noise(FRAMES * 2, 24);
        write_pair(&memory, wav, flac, &samples, 2, 24);

        let from_wav = file::rebuild_peaks(&memory, wav, format(24), |_, _, _, _| {}).unwrap();
        let mut progress = 0;
        let from_flac = file::rebuild_peaks(&memory, flac, format(24), |_, _, min, _| {
            progress += min.len()
        })
        .unwrap();

        assert!(progress > 0, "a FLAC rebuild reports its progress");
        assert_eq!(
            from_flac.to_storage().unwrap(),
            from_wav.to_storage().unwrap()
        );

        let summary = Path::new("/peaks/a.peaks");
        file::store_peaks(&memory, summary, &from_flac).unwrap();
        let check = file::check(&memory, flac, Some(summary), FRAMES as u64).unwrap();
        assert!(check.ok(), "{check:?}");

        let error = file::repair(&memory, Path::new("/takes"), "a.flac", None).unwrap_err();
        assert!(error.to_string().contains("FLAC"), "{error}");
    }
}
