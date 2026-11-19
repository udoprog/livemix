//! Writing a FLAC a frame at a time, for a take being recorded and for one
//! compressed after Stop.

use std::io::{Seek, SeekFrom, Write};

use anyhow::{Result, anyhow, ensure};
use flacenc::bitsink::ByteSink;
use flacenc::component::{BitRepr, Stream};
use flacenc::error::{Verified, Verify};
use flacenc::source::{Context as Tally, Fill, FrameBuf};

use super::{BLOCK, FLOAT_BITS};

/// The most audio frames a FLAC's stream info can count.
pub(crate) const MAX_FRAMES: u64 = (1 << 36) - 1;

/// **A FLAC being written.** Audio is held until it fills a frame of
/// [`BLOCK`] frames, which is then encoded and written out; [`Self::flush`]
/// also brings the stream info's total up to every frame written, so a
/// writer that is never finished still leaves a FLAC that plays up to its
/// last whole frame.
///
/// The stream info states the block size as both of its bounds, even though
/// the last block is usually shorter: a short last block left as the
/// minimum makes a fixed-size stream read as a variable one, and symphonia
/// then refuses every frame of it. Its checksum is only written by
/// [`Self::finalize`]; until then it is zero, which says it is not known.
pub(crate) struct Writer<W>
where
    W: Write + Seek,
{
    out: W,
    config: Verified<flacenc::config::Encoder>,
    stream: Stream,
    buffer: FrameBuf,
    tally: Tally,
    channels: usize,
    header_len: usize,
    /// Interleaved samples not yet a whole frame.
    pending: Vec<i32>,
    /// Frames written out since the stream info was last brought up to date.
    stale: bool,
    clipped: bool,
}

impl<W> Writer<W>
where
    W: Write + Seek,
{
    /// Start a FLAC of `channels` at `rate`, holding `bits`-bit integers.
    pub(crate) fn new(mut out: W, rate: u32, channels: usize, bits: u16) -> Result<Self> {
        ensure!(
            (1..=8).contains(&channels),
            "A FLAC holds at most 8 channels, not {channels}"
        );

        let config = flacenc::config::Encoder::default()
            .into_verified()
            .map_err(|(_, error)| anyhow!("The FLAC encoder settings: {error}"))?;

        let mut stream = Stream::new(rate as usize, channels, usize::from(bits))
            .map_err(|error| anyhow!("Describing the FLAC stream: {error}"))?;

        let header = header(&mut stream, 0, &[0; 16])?;
        out.write_all(&header)?;

        let buffer = FrameBuf::with_size(channels, BLOCK)
            .map_err(|error| anyhow!("Sizing the FLAC frame: {error}"))?;

        Ok(Self {
            out,
            config,
            stream,
            buffer,
            tally: Tally::new(usize::from(bits), channels),
            channels,
            header_len: header.len(),
            pending: Vec::with_capacity(BLOCK * channels),
            stale: false,
            clipped: false,
        })
    }

    /// Whether any float sample had to be clipped at full scale.
    pub(crate) fn clipped(&self) -> bool {
        self.clipped
    }

    /// Take interleaved integer samples, in whole frames.
    pub(crate) fn write(&mut self, mut samples: &[i32]) -> Result<()> {
        ensure!(
            samples.len().is_multiple_of(self.channels),
            "{} samples are not whole frames of {} channels",
            samples.len(),
            self.channels
        );

        while !samples.is_empty() {
            let room = BLOCK * self.channels - self.pending.len();
            let (now, rest) = samples.split_at(room.min(samples.len()));
            self.pending.extend_from_slice(now);
            samples = rest;

            if self.pending.len() == BLOCK * self.channels {
                self.encode()?;
            }
        }

        Ok(())
    }

    /// Take interleaved float samples at [`FLOAT_BITS`], clipping anything
    /// past full scale to it.
    pub(crate) fn write_float(&mut self, samples: &[f32]) -> Result<()> {
        let scale = (1i64 << (FLOAT_BITS - 1)) as f32;
        let max = (1i32 << (FLOAT_BITS - 1)) - 1;
        let mut quantized = Vec::with_capacity(samples.len().min(BLOCK * self.channels));

        for chunk in samples.chunks(BLOCK * self.channels) {
            quantized.clear();

            for &sample in chunk {
                let sample = if sample.is_nan() { 0.0 } else { sample };

                if !(-1.0..=1.0).contains(&sample) {
                    self.clipped = true;
                }

                let sample = sample.clamp(-1.0, 1.0);
                quantized.push(((sample * scale).round() as i32).min(max));
            }

            self.write(&quantized)?;
        }

        Ok(())
    }

    fn encode(&mut self) -> Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }

        ensure!(
            (self.tally.total_samples() as u64) < MAX_FRAMES,
            "A FLAC cannot count more than {MAX_FRAMES} frames"
        );

        self.buffer
            .fill_interleaved(&self.pending)
            .map_err(|error| anyhow!("Filling a FLAC frame: {error}"))?;
        self.tally
            .fill_interleaved(&self.pending)
            .map_err(|error| anyhow!("Counting a FLAC frame: {error}"))?;
        self.pending.clear();

        let number = self.tally.current_frame_number().unwrap_or_default();
        let frame = flacenc::encode_fixed_size_frame(
            &self.config,
            &self.buffer,
            number,
            self.stream.stream_info(),
        )
        .map_err(|error| anyhow!("Encoding FLAC frame {number}: {error}"))?;
        self.stream.stream_info_mut().update_frame_info(&frame);

        let mut sink = ByteSink::new();
        frame
            .write(&mut sink)
            .map_err(|error| anyhow!("Writing FLAC frame {number}: {error}"))?;
        self.out.write_all(sink.as_slice())?;
        self.stale = true;
        Ok(())
    }

    fn rewrite_header(&mut self, md5: &[u8; 16]) -> Result<()> {
        let frames = self.tally.total_samples();
        let header = header(&mut self.stream, frames, md5)?;

        ensure!(
            header.len() == self.header_len,
            "The FLAC header changed size from {} to {} bytes",
            self.header_len,
            header.len()
        );

        let end = self.out.stream_position()?;
        self.out.seek(SeekFrom::Start(0))?;
        self.out.write_all(&header)?;
        self.out.seek(SeekFrom::Start(end))?;
        self.stale = false;
        Ok(())
    }

    /// Write out what is not yet on its way to the file, and bring the
    /// stream info up to every whole frame written. Audio short of a whole
    /// frame stays held, so at most one frame's worth is lost to a crash.
    pub(crate) fn flush(&mut self) -> Result<()> {
        if self.stale {
            self.rewrite_header(&[0; 16])?;
        }

        self.out.flush()?;
        Ok(())
    }

    /// Write the last, usually short, frame and the final stream info with
    /// its checksum. Returns how many frames the FLAC holds.
    pub(crate) fn finalize(self) -> Result<u64> {
        Ok(self.finish()?.0)
    }

    /// The same as [`Self::finalize`], handing back what it was writing to.
    pub(crate) fn finish(mut self) -> Result<(u64, W)> {
        self.encode()?;
        let md5 = self.tally.md5_digest();
        self.rewrite_header(&md5)?;
        self.out.flush()?;
        Ok((self.tally.total_samples() as u64, self.out))
    }
}

/// The stream's metadata, with `frames` as its total and `md5` as its
/// checksum.
fn header(stream: &mut Stream, frames: usize, md5: &[u8; 16]) -> Result<Vec<u8>> {
    let info = stream.stream_info_mut();
    info.set_block_sizes(BLOCK, BLOCK)
        .map_err(|error| anyhow!("Setting the FLAC block size: {error}"))?;
    info.set_total_samples(frames);
    info.set_md5_digest(md5);

    let mut sink = ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|error| anyhow!("Writing the FLAC header: {error}"))?;
    Ok(sink.into_inner())
}
