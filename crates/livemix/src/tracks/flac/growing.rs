//! Reading a FLAC take while it is still being recorded, without sharing or
//! changing its writer: the counterpart of the WAV `file::incremental`
//! reader.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use symphonia::core::audio::{Audio, GenericAudioBufferRef};
use symphonia::core::codecs::audio::well_known::CODEC_ID_FLAC;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::packet::Packet;
use symphonia::core::units::{Duration, Timestamp};
use symphonia::default::codecs::FlacDecoder;

use crate::storage::{Handle, Storage};
use crate::tracks::file::incremental::ReadResult;
use crate::tracks::wav;

use super::frames::{self, Frame, Head, STREAM_INFO_LEN, Walk};

/// The stream as far as it has been found.
struct Found {
    head: Head,
    decoder: FlacDecoder,
    walk: Walk,
    frames: Vec<Frame>,
}

/// A disk-side reader of a FLAC take, recording or finished. It only ever
/// reads its own handle.
///
/// While recording, audio is handed out only up to the total the writer
/// last put in the stream info, which it does once the frames it counts are
/// written; the frames themselves are found by walking the stream.
pub(crate) struct Growing {
    file: Box<dyn Handle>,
    found: Option<Found>,
    position: u64,
    /// The index of the frame `pending` holds.
    decoded: Option<usize>,
    pending: Vec<f32>,
    final_frames: Option<u64>,
}

impl Growing {
    pub(crate) fn open(storage: &dyn Storage, path: &Path) -> Result<Self> {
        Ok(Self {
            file: storage
                .open(path)
                .with_context(|| format!("Opening {}", path.display()))?,
            found: None,
            position: 0,
            decoded: None,
            pending: Vec::new(),
            final_frames: None,
        })
    }

    /// Available after the first poll that sees the whole stream info.
    pub(crate) fn spec(&self) -> Option<wav::WavSpec> {
        let head = &self.found.as_ref()?.head;

        Some(wav::WavSpec {
            channels: head.channels,
            sample_rate: head.rate,
            bits_per_sample: head.bits,
            sample_format: wav::SampleFormat::Int,
        })
    }

    /// The take's total frame count, latched by the first non-recording
    /// poll.
    pub(crate) fn final_frames(&self) -> Option<u64> {
        self.final_frames
    }

    pub(crate) fn seek(&mut self, frame: u64) {
        self.position = frame;
    }

    /// Read up to the buffer's whole-frame capacity, interleaved and
    /// normalized, the same as the WAV incremental reader: pass
    /// `recording = false` only once the take has been finalized.
    pub(crate) fn read_available(
        &mut self,
        out: &mut [f32],
        recording: bool,
    ) -> Result<ReadResult> {
        let size = self.file.seek(SeekFrom::End(0))?;

        if self.found.is_none() {
            let Some(head) = frames::read_head(&mut *self.file, size)? else {
                ensure!(recording, "Recording ended with an incomplete FLAC header");
                return Ok(ReadResult {
                    frames: 0,
                    finished: false,
                });
            };

            let mut params = AudioCodecParameters::new();
            params
                .for_codec(CODEC_ID_FLAC)
                .with_extra_data(Box::from(&head.info[..]));
            let decoder = FlacDecoder::try_new(&params, &AudioDecoderOptions::default())
                .context("Opening the FLAC decoder")?;

            self.found = Some(Found {
                walk: Walk::new(&head),
                head,
                decoder,
                frames: Vec::new(),
            });
        }

        let Some(found) = self.found.as_mut() else {
            bail!("The FLAC header went missing");
        };

        let published = if recording {
            self.file.seek(SeekFrom::Start(found.head.info_at))?;
            let mut info = [0; STREAM_INFO_LEN];
            self.file.read_exact(&mut info)?;
            frames::total_of(&info)
        } else {
            u64::MAX
        };

        if self.final_frames.is_none() {
            let frames = &mut found.frames;
            found
                .walk
                .advance(&mut *self.file, size, |frame| frames.push(frame))?;
        }

        if !recording && self.final_frames.is_none() {
            self.final_frames = Some(found.walk.frames);
        }

        let available = self
            .final_frames
            .unwrap_or_else(|| found.walk.frames.min(published));
        let width = usize::from(found.head.channels.max(1));
        let want = (out.len() / width) as u64;
        let mut written = 0u64;

        while written < want && self.position < available {
            let index = found
                .frames
                .partition_point(|frame| frame.first + u64::from(frame.block) <= self.position);

            let Some(&frame) = found.frames.get(index) else {
                break;
            };

            if self.decoded != Some(index) {
                decode(&mut *self.file, found, frame, &mut self.pending)?;
                self.decoded = Some(index);
            }

            let skip = (self.position - frame.first) as usize;
            let count = (u64::from(frame.block) - skip as u64)
                .min(want - written)
                .min(available - self.position) as usize;
            let from = skip * width;
            let to = (written as usize) * width;

            out[to..to + count * width].copy_from_slice(&self.pending[from..from + count * width]);
            written += count as u64;
            self.position += count as u64;
        }

        Ok(ReadResult {
            frames: written as usize,
            finished: self.final_frames.is_some_and(|end| self.position >= end),
        })
    }
}

/// Decode one whole frame into `pending`, interleaved and normalized.
fn decode(
    file: &mut dyn Handle,
    found: &mut Found,
    frame: Frame,
    pending: &mut Vec<f32>,
) -> Result<()> {
    let mut bytes = vec![0; (frame.end - frame.start) as usize];
    file.seek(SeekFrom::Start(frame.start))?;
    file.read_exact(&mut bytes)?;

    let packet = Packet::new(
        0,
        Timestamp::new(i64::try_from(frame.first).context("A FLAC frame out of range")?),
        Duration::new(u64::from(frame.block)),
        bytes,
    );

    let decoded = found
        .decoder
        .decode(&packet)
        .with_context(|| format!("Decoding the FLAC frame at {}", frame.first))?;

    let GenericAudioBufferRef::S32(buffer) = decoded else {
        bail!("The FLAC decoder produced something other than 32-bit samples");
    };

    let bits = u32::from(found.head.bits);
    let shift = 32 - bits;
    let scale = (1u64 << (bits - 1)) as f32;
    let width = usize::from(found.head.channels.max(1));

    ensure!(
        buffer.num_planes() == width && buffer.frames() == frame.block as usize,
        "A FLAC frame that does not match its stream"
    );

    pending.clear();
    pending.resize(buffer.frames() * width, 0.0);

    for (channel, plane) in buffer.iter_planes().enumerate() {
        let out = pending.iter_mut().skip(channel).step_by(width);

        for (out, sample) in out.zip(plane) {
            *out = (*sample >> shift) as f32 / scale;
        }
    }

    Ok(())
}
