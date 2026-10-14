//! WAV, in this crate's own words: RIFF for an ordinary take, and RF64 for one
//! whose audio would otherwise overflow RIFF's 32-bit sizes.
//!
//! Written in place of `hound`, which kept its written byte count in a bare
//! `u32` and wrapped it in silence past 4 GiB rather than erroring or falling
//! back to a 64-bit-capable container. See [`Writer`] for how a take that
//! grows past that point is described instead, and [`recover_data_len`] for
//! reading one `hound` already wrapped before this existed.
//!
//! Every [`Writer`] reserves a `JUNK` chunk the size of a `ds64` chunk right
//! after `WAVE`, whether or not it ever needs one -- the reservation has to be
//! there from the first byte, since RF64 requires `ds64` immediately after
//! `WAVE` and audio already written can never be moved to make room for it
//! later. Finalizing (or flushing) decides, from the true byte count, whether
//! to leave that chunk as `JUNK` under an ordinary `RIFF` header or turn it
//! into `ds64` under `RF64` -- so the audio's own offset in the file never
//! moves either way.

#[cfg(test)]
use std::fs::File;
#[cfg(test)]
use std::io::BufReader;
use std::io::{Read, Seek, SeekFrom, Write};
use std::marker::PhantomData;
#[cfg(test)]
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

/// Whether a WAV's samples are floating point or integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SampleFormat {
    Float,
    Int,
}

/// What a WAV's samples look like, independent of how many of them there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WavSpec {
    pub(crate) channels: u16,
    pub(crate) sample_rate: u32,
    pub(crate) bits_per_sample: u16,
    pub(crate) sample_format: SampleFormat,
}

impl WavSpec {
    fn bytes_per_sample(&self) -> u16 {
        self.bits_per_sample.div_ceil(8)
    }

    fn block_align(&self) -> u64 {
        u64::from(self.bytes_per_sample()) * u64::from(self.channels.max(1))
    }

    /// Whether this spec needs `WAVEFORMATEXTENSIBLE` rather than the older,
    /// more widely supported `PCMWAVEFORMAT` -- the same threshold hound used,
    /// so a file this crate writes looks the way one always has.
    fn extensible(&self) -> bool {
        self.channels > 2 || self.bits_per_sample > 16
    }
}

/// One interleaved sample, read or written as whatever a [`WavSpec`] says it
/// is.
pub(crate) trait Sample: Copy {
    fn write<W: Write>(self, writer: &mut W, spec: WavSpec) -> Result<()>;
    fn read<R: Read>(reader: &mut R, format: SampleFormat, bytes: u16, bits: u16) -> Result<Self>;
}

impl Sample for f32 {
    fn write<W: Write>(self, writer: &mut W, spec: WavSpec) -> Result<()> {
        ensure!(
            spec.sample_format == SampleFormat::Float && spec.bits_per_sample == 32,
            "Writing an f32 sample into a spec that is not 32-bit float"
        );
        writer.write_all(&self.to_le_bytes())?;
        Ok(())
    }

    fn read<R: Read>(reader: &mut R, format: SampleFormat, bytes: u16, bits: u16) -> Result<Self> {
        ensure!(
            format == SampleFormat::Float && bits == 32 && bytes == 4,
            "Reading an f32 sample from a spec that is not 32-bit float"
        );
        let mut buf = [0u8; 4];
        reader.read_exact(&mut buf)?;
        Ok(f32::from_le_bytes(buf))
    }
}

impl Sample for i32 {
    fn write<W: Write>(self, writer: &mut W, spec: WavSpec) -> Result<()> {
        match spec.bits_per_sample {
            8 => writer.write_all(&[i32::clamp(self + 128, 0, 255) as u8])?,
            16 => writer.write_all(&(self as i16).to_le_bytes())?,
            24 => writer.write_all(&self.to_le_bytes()[..3])?,
            32 => writer.write_all(&self.to_le_bytes())?,
            bits => bail!("Unsupported integer bit depth {bits}"),
        }
        Ok(())
    }

    fn read<R: Read>(reader: &mut R, format: SampleFormat, bytes: u16, bits: u16) -> Result<Self> {
        ensure!(
            format == SampleFormat::Int,
            "Reading an integer sample from a float spec"
        );
        let mut buf = [0u8; 4];
        reader.read_exact(&mut buf[..usize::from(bytes)])?;
        Ok(match bits {
            8 => i32::from(buf[0]) - 128,
            16 => i32::from(i16::from_le_bytes([buf[0], buf[1]])),
            24 => (i32::from_le_bytes([buf[0], buf[1], buf[2], 0]) << 8) >> 8,
            32 => i32::from_le_bytes(buf),
            bits => bail!("Unsupported integer bit depth {bits}"),
        })
    }
}

/// The GUIDs `WAVEFORMATEXTENSIBLE` names a sub-format by: a format code
/// (matching the plain `wFormatTag` values below) followed by the fixed
/// `KSDATAFORMAT_SUBTYPE` suffix every standard audio sub-format shares.
const SUBTYPE_PCM: [u8; 16] = [
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];
const SUBTYPE_IEEE_FLOAT: [u8; 16] = [
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

/// The `ds64` chunk this crate ever writes carries no size table, so its
/// content is always exactly riffSize(8) + dataSize(8) + sampleCount(8) +
/// tableLength(4).
const DS64_CONTENT_LEN: u32 = 28;
/// The reservation a `Writer` makes for a `ds64` chunk that may never come:
/// its own 8-byte chunk header plus the content above.
const RESERVED_LEN: u64 = 8 + DS64_CONTENT_LEN as u64;

/// Parse a `fmt ` chunk's content -- `PCMWAVEFORMAT`, `WAVEFORMATEX`, or
/// `WAVEFORMATEXTENSIBLE` -- into the spec it describes and the width, in
/// bytes, one sample is actually stored in (which for 24-bit audio may be 3 or
/// 4, and is what the caller needs to know to read a sample correctly).
pub(crate) fn parse_fmt_chunk(bytes: &[u8]) -> Result<(WavSpec, u16)> {
    ensure!(bytes.len() >= 16, "A WAV fmt chunk shorter than it must be");

    let tag = u16::from_le_bytes([bytes[0], bytes[1]]);
    let channels = u16::from_le_bytes([bytes[2], bytes[3]]);
    let sample_rate = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let block_align = u16::from_le_bytes([bytes[12], bytes[13]]);
    let declared_bits = u16::from_le_bytes([bytes[14], bytes[15]]);

    ensure!(channels > 0, "A WAV with no channels");
    ensure!(
        block_align > 0 && block_align.is_multiple_of(channels),
        "An inconsistent WAV block alignment"
    );

    let sample_bytes = block_align / channels;

    let (format, bits) = if tag == 0xFFFE {
        ensure!(
            bytes.len() >= 40,
            "A WAVEFORMATEXTENSIBLE fmt chunk shorter than it must be"
        );
        let valid_bits = u16::from_le_bytes([bytes[18], bytes[19]]);
        let sub_tag = u16::from_le_bytes([bytes[24], bytes[25]]);
        let format = match sub_tag {
            1 => SampleFormat::Int,
            3 => SampleFormat::Float,
            other => bail!("Unsupported WAV sub-format {other}"),
        };
        (
            format,
            if valid_bits == 0 {
                declared_bits
            } else {
                valid_bits
            },
        )
    } else {
        let format = match tag {
            1 => SampleFormat::Int,
            3 => SampleFormat::Float,
            other => bail!("Unsupported WAV format tag {other}"),
        };
        (format, declared_bits)
    };

    ensure!(
        matches!(
            (format, bits, sample_bytes),
            (SampleFormat::Float, 32, 4)
                | (SampleFormat::Int, 8, 1)
                | (SampleFormat::Int, 16, 2)
                | (SampleFormat::Int, 24, 3 | 4)
                | (SampleFormat::Int, 32, 4)
        ),
        "Unsupported WAV sample format: {bits}-bit {format:?} in a {sample_bytes}-byte sample"
    );

    Ok((
        WavSpec {
            channels,
            sample_rate,
            bits_per_sample: bits,
            sample_format: format,
        },
        sample_bytes,
    ))
}

fn write_fmt_chunk<W: Write>(writer: &mut W, spec: WavSpec, extensible: bool) -> Result<()> {
    let sample_bytes = spec.bytes_per_sample();
    let block_align = u32::from(sample_bytes) * u32::from(spec.channels.max(1));
    let byte_rate = spec.sample_rate * block_align;

    if extensible {
        writer.write_all(&0xFFFEu16.to_le_bytes())?;
    } else {
        let tag: u16 = match spec.sample_format {
            SampleFormat::Int => 1,
            SampleFormat::Float => 3,
        };
        writer.write_all(&tag.to_le_bytes())?;
    }

    writer.write_all(&spec.channels.to_le_bytes())?;
    writer.write_all(&spec.sample_rate.to_le_bytes())?;
    writer.write_all(&byte_rate.to_le_bytes())?;
    writer.write_all(&(block_align as u16).to_le_bytes())?;
    writer.write_all(&(sample_bytes * 8).to_le_bytes())?;

    if extensible {
        writer.write_all(&22u16.to_le_bytes())?;
        writer.write_all(&spec.bits_per_sample.to_le_bytes())?;
        writer.write_all(&0u32.to_le_bytes())?;
        let guid = match spec.sample_format {
            SampleFormat::Int => SUBTYPE_PCM,
            SampleFormat::Float => SUBTYPE_IEEE_FLOAT,
        };
        writer.write_all(&guid)?;
    }

    Ok(())
}

/// Whether a take this large can still describe itself in a plain RIFF
/// header, or must upgrade to RF64. Never wraps: past either true `u32`
/// ceiling this says so, in `u64` arithmetic that cannot itself overflow at
/// any size WAV can actually hold.
fn needs_rf64(riff_size: u64, data_bytes: u64) -> bool {
    riff_size > u64::from(u32::MAX) || data_bytes > u64::from(u32::MAX)
}

/// A take being written, buffered or not, to anything that can be written to
/// and seeked -- a `Storage` handle, a plain file, or an in-memory cursor.
pub(crate) struct Writer<W> {
    inner: W,
    spec: WavSpec,
    data_start: u64,
    data_bytes: u64,
}

impl<W: Write + Seek> Writer<W> {
    pub(crate) fn new(mut inner: W, spec: WavSpec) -> Result<Self> {
        let supported = matches!(spec.bits_per_sample, 8 | 16 | 24 | 32)
            && (spec.sample_format == SampleFormat::Int || spec.bits_per_sample == 32);
        ensure!(supported, "Unsupported WAV spec: {spec:?}");

        let extensible = spec.extensible();
        let fmt_len: u32 = if extensible { 40 } else { 16 };

        inner.write_all(b"RIFF")?;
        inner.write_all(&0u32.to_le_bytes())?;
        inner.write_all(b"WAVE")?;

        inner.write_all(b"JUNK")?;
        inner.write_all(&DS64_CONTENT_LEN.to_le_bytes())?;
        inner.write_all(&[0u8; DS64_CONTENT_LEN as usize])?;

        inner.write_all(b"fmt ")?;
        inner.write_all(&fmt_len.to_le_bytes())?;
        write_fmt_chunk(&mut inner, spec, extensible)?;

        inner.write_all(b"data")?;
        inner.write_all(&0u32.to_le_bytes())?;

        let data_start = 12 + RESERVED_LEN + 8 + u64::from(fmt_len) + 8;

        Ok(Self {
            inner,
            spec,
            data_start,
            data_bytes: 0,
        })
    }

    /// Never wraps: a byte count this can't hold without overflowing `u64`
    /// is refused outright, rather than silently written as one that looks
    /// smaller than it is -- the same bug this module exists to replace,
    /// carried down to the one arithmetic step big enough to still repeat it.
    pub(crate) fn write_sample<S: Sample>(&mut self, sample: S) -> Result<()> {
        let grown = self
            .data_bytes
            .checked_add(u64::from(self.spec.bytes_per_sample()))
            .context("A take's audio size overflowed what a WAV file can describe")?;
        sample.write(&mut self.inner, self.spec)?;
        self.data_bytes = grown;
        Ok(())
    }

    /// Copy already-encoded audio bytes straight through, bypassing
    /// per-sample decoding and re-encoding -- for [`super::file::repair`],
    /// which moves a take's real audio into a freshly reserved header
    /// without decoding a single sample of it. Never wraps, the same as
    /// [`Self::write_sample`].
    pub(crate) fn write_raw(&mut self, bytes: &[u8]) -> Result<()> {
        let grown = self
            .data_bytes
            .checked_add(bytes.len() as u64)
            .context("A take's audio size overflowed what a WAV file can describe")?;
        self.inner.write_all(bytes)?;
        self.data_bytes = grown;
        Ok(())
    }

    /// Flush the underlying writer and patch the header to describe what has
    /// been written so far, so a writer that is never finalized -- a crash, a
    /// process killed mid-take -- still leaves behind a valid, playable file
    /// rather than one whose sizes are all still zero.
    pub(crate) fn flush(&mut self) -> Result<()> {
        self.patch_header().context("Patching a WAV header")?;
        self.inner.flush().context("Flushing a WAV")?;
        Ok(())
    }

    /// Write the final header and consume the writer. Never wraps: past the
    /// true `u32` ceiling this upgrades to RF64 rather than writing a size the
    /// format cannot describe.
    pub(crate) fn finalize(mut self) -> Result<()> {
        self.patch_header().context("Finishing a WAV")?;
        self.inner.flush().context("Finishing a WAV")?;
        Ok(())
    }

    fn patch_header(&mut self) -> Result<()> {
        let riff_size = self.data_start + self.data_bytes - 8;

        if needs_rf64(riff_size, self.data_bytes) {
            self.write_rf64_header(riff_size)?;
        } else {
            self.write_riff_header(riff_size)?;
        }

        self.inner.seek(SeekFrom::End(0))?;
        Ok(())
    }

    fn write_riff_header(&mut self, riff_size: u64) -> Result<()> {
        self.inner.seek(SeekFrom::Start(0))?;
        self.inner.write_all(b"RIFF")?;
        self.inner.write_all(&(riff_size as u32).to_le_bytes())?;
        self.inner.seek(SeekFrom::Start(self.data_start - 4))?;
        self.inner
            .write_all(&(self.data_bytes as u32).to_le_bytes())?;
        Ok(())
    }

    fn write_rf64_header(&mut self, riff_size: u64) -> Result<()> {
        let sample_count = self.data_bytes / self.spec.block_align().max(1);

        self.inner.seek(SeekFrom::Start(0))?;
        self.inner.write_all(b"RF64")?;
        self.inner.write_all(&u32::MAX.to_le_bytes())?;
        self.inner.seek(SeekFrom::Start(12))?;
        self.inner.write_all(b"ds64")?;
        self.inner.seek(SeekFrom::Start(20))?;
        self.inner.write_all(&riff_size.to_le_bytes())?;
        self.inner.write_all(&self.data_bytes.to_le_bytes())?;
        self.inner.write_all(&sample_count.to_le_bytes())?;
        self.inner.write_all(&0u32.to_le_bytes())?;
        self.inner.seek(SeekFrom::Start(self.data_start - 4))?;
        self.inner.write_all(&u32::MAX.to_le_bytes())?;
        Ok(())
    }
}

/// A take being read, from anything that can be read from and seeked.
pub(crate) struct Reader<R> {
    inner: R,
    spec: WavSpec,
    sample_bytes: u16,
    data_start: u64,
    data_len: u64,
    declared_len: u64,
    file_len: u64,
    repair_loss: RepairLoss,
}

struct Header {
    spec: WavSpec,
    sample_bytes: u16,
    data_start: u64,
    data_len: u64,
    /// What the header itself claimed, before [`recover_data_len`] may have
    /// looked past it -- kept apart from `data_len` so a caller can tell
    /// whether that happened at all. See [`Reader::header_mismatch`].
    declared_len: u64,
    file_len: u64,
    /// What a header rewrite (see [`super::file::repair`]) would silently
    /// discard or alter about this file -- see [`Reader::repair_loss`].
    repair_loss: RepairLoss,
}

/// What kind of content an ancillary chunk a header rewrite would discard is
/// generally understood to hold -- enough to explain the loss in plain
/// language without pretending to know more than a four-byte id really
/// says. [`ChunkKind::Other`] covers anything this crate does not recognize
/// by id; nothing here is ever guessed at from a chunk's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChunkKind {
    /// `LIST`: descriptive metadata such as a title, artist or note.
    Info,
    /// `bext`: broadcast-wave origination metadata.
    Broadcast,
    /// `cue `: cue points.
    Cue,
    /// `smpl`: sampler/loop metadata.
    Sampler,
    /// `fact`: a sample-count field some encoders add alongside compressed
    /// data.
    Fact,
    /// `id3 `/`ID3 `: an embedded ID3 tag.
    Id3,
    /// Anything this crate does not recognize by id.
    Other,
}

fn chunk_kind(id: [u8; 4]) -> ChunkKind {
    match &id {
        b"LIST" => ChunkKind::Info,
        b"bext" => ChunkKind::Broadcast,
        b"cue " => ChunkKind::Cue,
        b"smpl" => ChunkKind::Sampler,
        b"fact" => ChunkKind::Fact,
        b"id3 " | b"ID3 " => ChunkKind::Id3,
        _ => ChunkKind::Other,
    }
}

/// One item an explicit, loss-accepting repair (see [`super::file::repair`])
/// would discard or alter, from the file exactly as [`Reader::new`] found
/// it -- never a fabricated estimate: everything here is either a whole
/// chunk this crate's own writer never places, a genuine channel mask it has
/// nowhere to carry through, or bytes honestly reported as unidentified
/// rather than guessed at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LossItem {
    /// A whole chunk -- its 8-byte header plus content, evenly padded --
    /// found before or after the audio.
    Chunk {
        id: [u8; 4],
        kind: ChunkKind,
        bytes: u64,
    },
    /// Bytes past the last chunk this crate recognizes that do not
    /// themselves parse as one: not claimed to be audio, and not claimed to
    /// be anything else either.
    UnrecognizedTrailingBytes { bytes: u64 },
    /// A genuine `WAVEFORMATEXTENSIBLE` channel/speaker mask, replaced by
    /// the zeroed one every rewrite this crate writes carries -- semantic
    /// loss regardless of how few bytes describe it.
    ChannelMask { mask: u32 },
}

impl LossItem {
    /// Bytes this item accounts for in [`RepairLoss::discarded_bytes`] --
    /// the mask field's own width for [`Self::ChannelMask`], since nothing
    /// else about the chunk that carries it is discarded.
    pub(crate) fn bytes(&self) -> u64 {
        match self {
            Self::Chunk { bytes, .. } | Self::UnrecognizedTrailingBytes { bytes } => *bytes,
            Self::ChannelMask { .. } => 4,
        }
    }
}

/// **Everything an explicit, loss-accepting repair would discard or
/// alter**, found while reading a file whose layout [`super::file::repair`]
/// cannot otherwise carry through -- see [`Reader::repair_loss`]. Audio
/// frames themselves are never part of this: a repair always copies a
/// take's [`Reader::data_len`] bytes through unchanged (see
/// [`Reader::read_raw`]/[`Writer::write_raw`]), so what this describes is
/// exclusively the ancillary chunks and format fields a header rewrite
/// cannot keep -- never the header-length mismatch [`Reader::header_mismatch`]
/// reports, and never a recovered-audio length or output file-size
/// difference either.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RepairLoss {
    pub(crate) items: Vec<LossItem>,
}

impl RepairLoss {
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The total this crate can actually account for -- see
    /// [`LossItem::bytes`].
    pub(crate) fn discarded_bytes(&self) -> u64 {
        self.items.iter().map(LossItem::bytes).sum()
    }
}

/// **A token binding an accepted repair to the exact file and loss
/// [`RepairLoss`] describes.** Computed the same way from a file's length,
/// its audio's position and width, and the loss items themselves, so two
/// reads of the same, unchanged file always agree, and any change that would
/// alter what a rewrite discards changes it too. [`super::file::repair`]
/// recomputes this immediately before replacing the file and refuses unless
/// it still matches what a caller accepted -- consent is bound to the file a
/// preview actually inspected, not to the recording in general.
pub(crate) type LossToken = u64;

fn loss_token(loss: &RepairLoss, file_len: u64, data_start: u64, data_len: u64) -> LossToken {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    file_len.hash(&mut hasher);
    data_start.hash(&mut hasher);
    data_len.hash(&mut hasher);

    for item in &loss.items {
        match item {
            LossItem::Chunk { id, bytes, .. } => {
                0u8.hash(&mut hasher);
                id.hash(&mut hasher);
                bytes.hash(&mut hasher);
            }
            LossItem::UnrecognizedTrailingBytes { bytes } => {
                1u8.hash(&mut hasher);
                bytes.hash(&mut hasher);
            }
            LossItem::ChannelMask { mask } => {
                2u8.hash(&mut hasher);
                mask.hash(&mut hasher);
            }
        }
    }

    hasher.finish()
}

/// Walk the bytes from `at` to `end`, describing each item found there for
/// [`RepairLoss`] -- a run of whole chunks when they parse cleanly all the
/// way to `end`, or, the moment they stop making sense, one
/// [`LossItem::UnrecognizedTrailingBytes`] for everything from there to
/// `end` rather than guessing at a structure that is not really there.
fn describe_trailing<R: Read + Seek + ?Sized>(
    reader: &mut R,
    mut at: u64,
    end: u64,
) -> Result<Vec<LossItem>> {
    let mut items = Vec::new();

    while at < end {
        if end - at < 8 {
            items.push(LossItem::UnrecognizedTrailingBytes { bytes: end - at });
            return Ok(items);
        }

        reader.seek(SeekFrom::Start(at))?;
        let mut chunk = [0u8; 8];
        if reader.read_exact(&mut chunk).is_err() {
            items.push(LossItem::UnrecognizedTrailingBytes { bytes: end - at });
            return Ok(items);
        }

        if !chunk[..4]
            .iter()
            .all(|&b| b.is_ascii_graphic() || b == b' ')
        {
            items.push(LossItem::UnrecognizedTrailingBytes { bytes: end - at });
            return Ok(items);
        }

        let size = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        let padded = 8 + size + (size & 1);

        if padded > end - at {
            items.push(LossItem::UnrecognizedTrailingBytes { bytes: end - at });
            return Ok(items);
        }

        let id = [chunk[0], chunk[1], chunk[2], chunk[3]];
        items.push(LossItem::Chunk {
            id,
            kind: chunk_kind(id),
            bytes: padded,
        });
        at += padded;
    }

    Ok(items)
}

/// Whether the bytes from `at` to `end` parse cleanly as zero or more WAV
/// chunks -- each a 4-byte id, a `u32` size, and that many bytes of content
/// with the usual trailing pad byte when the size is odd -- landing exactly on
/// `end`. This is what tells a legitimately short data chunk followed by real
/// trailing chunks (a `LIST`, a `fact`, this crate's own reserved `JUNK`)
/// apart from raw audio a wrapped 32-bit size just stopped short of
/// describing: the latter essentially never happens to look like a valid
/// chunk sequence all the way to the end of the file. Built on
/// [`describe_trailing`]: true exactly when every item it finds is a whole
/// [`LossItem::Chunk`].
fn trailing_forms_valid_chunks<R: Read + Seek + ?Sized>(
    reader: &mut R,
    at: u64,
    end: u64,
) -> Result<bool> {
    Ok(describe_trailing(reader, at, end)?
        .iter()
        .all(|item| matches!(item, LossItem::Chunk { .. })))
}

/// **The data a `RIFF` file's own declared size is wrong about**, recovered
/// from the file's real length. When `declared` is less than the bytes
/// actually present from `data_start` to `file_len`, those bytes divide evenly
/// by `block_align`, and what follows the declared end does not look like a
/// legitimate trailing chunk, the declared size is what a wrapped 32-bit
/// counter looks like -- trust the file's length instead and say so, rather
/// than silently reading a truncated prefix of a take that is really this much
/// longer. Never call this for an RF64 file: `ds64`'s 64-bit fields are not
/// subject to the wrap this exists for, and a genuinely short data chunk there
/// is just that.
pub(crate) fn recover_data_len<R: Read + Seek + ?Sized>(
    reader: &mut R,
    declared: u64,
    data_start: u64,
    file_len: u64,
    block_align: u64,
) -> Result<u64> {
    let available = file_len.saturating_sub(data_start);

    if declared >= available || block_align == 0 || !available.is_multiple_of(block_align) {
        return Ok(declared.min(available));
    }

    if trailing_forms_valid_chunks(reader, data_start + declared, file_len)? {
        return Ok(declared);
    }

    tracing::warn!(
        declared,
        available,
        "A WAV's data chunk declares fewer bytes than the file holds, in a whole number of \
         frames, and what follows does not look like a legitimate trailing chunk -- trusting \
         the file's length instead of a 32-bit size that looks wrapped"
    );
    Ok(available)
}

/// Walk a WAV's chunks to find `fmt ` and `data`, recovering `data`'s length
/// when a plain `RIFF` file's declared size looks like a wrapped `u32`. RF64's
/// `ds64` gives a real 64-bit size that is never subject to that, so recovery
/// only ever applies to a plain `RIFF` file.
fn parse_header<R: Read + Seek>(reader: &mut R) -> Result<Header> {
    let file_len = reader.seek(SeekFrom::End(0)).context("Measuring a WAV")?;
    reader.seek(SeekFrom::Start(0))?;

    let mut riff = [0u8; 12];
    reader
        .read_exact(&mut riff)
        .context("Reading a WAV's RIFF header")?;

    let riff64 = match &riff[0..4] {
        b"RIFF" => false,
        b"RF64" => true,
        other => bail!("Not a WAV: starts with {other:?} rather than RIFF"),
    };
    ensure!(&riff[8..12] == b"WAVE", "Not a WAV: missing the WAVE id");

    let mut at = 12u64;
    let mut spec = None;
    let mut sample_bytes = 0u16;
    let mut ds64_data_len = None;
    // Everything a rewrite of this file (see `super::file::repair`) would
    // drop or alter: any chunk besides the ones this crate's own writer
    // places (`fmt `, `data`, and its `JUNK`/`ds64` reservation), a
    // WAVEFORMATEXTENSIBLE channel mask -- `write_fmt_chunk` always writes a
    // mask of zero, since `WavSpec` has nowhere to carry the real one
    // through -- or trailing bytes this crate cannot itself account for.
    let mut loss_items: Vec<LossItem> = Vec::new();

    loop {
        ensure!(
            file_len.saturating_sub(at) >= 8,
            "A WAV ended before its data chunk"
        );
        reader.seek(SeekFrom::Start(at))?;
        let mut chunk = [0u8; 8];
        reader.read_exact(&mut chunk)?;
        let id = [chunk[0], chunk[1], chunk[2], chunk[3]];
        let declared: u32 = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        at += 8;

        ensure!(
            file_len.saturating_sub(at) >= u64::from(declared) || &id == b"data",
            "A WAV chunk runs past the end of the file"
        );

        if &id == b"ds64" {
            ensure!(
                declared >= DS64_CONTENT_LEN,
                "A ds64 chunk shorter than it must be"
            );
            let mut content = [0u8; DS64_CONTENT_LEN as usize];
            reader.read_exact(&mut content)?;
            ds64_data_len = Some(u64::from_le_bytes([
                content[8],
                content[9],
                content[10],
                content[11],
                content[12],
                content[13],
                content[14],
                content[15],
            ]));
            at += u64::from(declared) + (declared & 1) as u64;
            continue;
        }

        // `JUNK` is padding by definition -- ordinary to skip, and exactly
        // what every take this crate's own `Writer` writes reserves ahead of
        // `fmt ` whether or not it ever becomes a real `ds64` (see
        // `Writer::new`). Never counts as an unsupported layout.
        if &id == b"JUNK" {
            at += u64::from(declared) + (declared & 1) as u64;
            continue;
        }

        if &id == b"fmt " {
            ensure!(
                (16..=4096).contains(&declared),
                "Unsupported WAV fmt chunk length {declared}"
            );
            let mut content = vec![0u8; declared as usize];
            reader.read_exact(&mut content)?;
            let (parsed, bytes) = parse_fmt_chunk(&content)?;

            if content.len() >= 24 {
                let tag = u16::from_le_bytes([content[0], content[1]]);
                let mask = u32::from_le_bytes([content[20], content[21], content[22], content[23]]);
                if tag == 0xFFFE && mask != 0 {
                    loss_items.push(LossItem::ChannelMask { mask });
                }
            }

            spec = Some(parsed);
            sample_bytes = bytes;
            at += u64::from(declared) + (declared & 1) as u64;
            continue;
        }

        if &id == b"data" {
            let spec = spec.context("A WAV's data chunk arrived before its fmt chunk")?;
            let data_start = at;
            let block_align = u64::from(sample_bytes) * u64::from(spec.channels.max(1));

            let declared = if riff64 {
                ds64_data_len.context("An RF64 WAV is missing its ds64 chunk")?
            } else {
                u64::from(declared)
            };

            let data_len = if riff64 {
                declared.min(file_len.saturating_sub(data_start))
            } else {
                recover_data_len(reader, declared, data_start, file_len, block_align)?
            };

            let tail_start = data_start + data_len;

            if file_len > tail_start {
                loss_items.extend(describe_trailing(reader, tail_start, file_len)?);
            }

            return Ok(Header {
                spec,
                sample_bytes,
                data_start,
                data_len,
                declared_len: declared,
                file_len,
                repair_loss: RepairLoss { items: loss_items },
            });
        }

        // An id this crate's own writer never places -- ordinary to see in
        // an imported file, and exactly what a header rewrite cannot carry
        // through.
        loss_items.push(LossItem::Chunk {
            id,
            kind: chunk_kind(id),
            bytes: 8 + u64::from(declared) + (declared & 1) as u64,
        });
        at += u64::from(declared) + (declared & 1) as u64;
    }
}

impl<R: Read + Seek> Reader<R> {
    pub(crate) fn new(mut inner: R) -> Result<Self> {
        let header = parse_header(&mut inner)?;
        inner.seek(SeekFrom::Start(header.data_start))?;

        Ok(Self {
            inner,
            spec: header.spec,
            sample_bytes: header.sample_bytes,
            data_start: header.data_start,
            data_len: header.data_len,
            declared_len: header.declared_len,
            file_len: header.file_len,
            repair_loss: header.repair_loss,
        })
    }

    pub(crate) fn spec(&self) -> WavSpec {
        self.spec
    }

    pub(crate) fn block_align(&self) -> u64 {
        u64::from(self.sample_bytes) * u64::from(self.spec.channels.max(1))
    }

    /// Frames this take holds -- recovered, if its header needed that; see
    /// [`parse_header`].
    pub(crate) fn duration(&self) -> u64 {
        self.data_len / self.block_align().max(1)
    }

    /// How many bytes of audio this take really holds -- recovered, the same
    /// as [`Self::duration`] but in bytes rather than frames.
    pub(crate) fn data_len(&self) -> u64 {
        self.data_len
    }

    /// **The take's length in two tellings: what its header currently
    /// claims, and what audio [`parse_header`] found readable** -- `None`
    /// when they agree, which is the ordinary case. They disagree exactly
    /// when [`Self::new`] had to recover this file's length itself (a
    /// wrapped 32-bit RIFF size from before RF64 existed, or one a crash
    /// left stale before it was ever patched), which every read of this take
    /// -- playback, a waveform rebuild -- already looks past silently. This
    /// is for a caller that wants to know the mismatch happened at all, and
    /// fix the file on disk rather than only work around it in memory.
    pub(crate) fn header_mismatch(&self) -> Option<(u64, u64)> {
        if self.declared_len == self.data_len {
            return None;
        }

        let block_align = self.block_align().max(1);
        Some((self.declared_len / block_align, self.data_len / block_align))
    }

    /// The audio bytes exactly as they sit on disk, with no decoding -- for
    /// [`super::file::repair`], which moves a take's real audio into a
    /// freshly headed file without touching a single sample of it.
    pub(crate) fn read_raw(&mut self, buf: &mut [u8]) -> Result<()> {
        self.inner.read_exact(buf).context("Reading raw WAV audio")
    }

    /// **Whether a header rewrite (see [`super::file::repair`]) would
    /// silently drop something this file carries** -- an extra chunk this
    /// crate's own writer never places (a `LIST`, `bext`, or `cue` from an
    /// imported file), or a genuine `WAVEFORMATEXTENSIBLE` channel mask,
    /// which `write_fmt_chunk` has nowhere to carry through (it always
    /// writes a mask of zero). `repair` refuses to rewrite a file this is
    /// true for, unless a caller explicitly accepts what [`Self::repair_loss`]
    /// describes.
    pub(crate) fn unsupported_layout(&self) -> bool {
        !self.repair_loss.is_empty()
    }

    /// **Everything an explicit, loss-accepting repair would discard or
    /// alter about this file** -- see [`RepairLoss`]. Empty exactly when
    /// [`Self::unsupported_layout`] is `false`.
    pub(crate) fn repair_loss(&self) -> &RepairLoss {
        &self.repair_loss
    }

    /// The [`LossToken`] binding an accepted repair to this file exactly as
    /// it was just read. See [`LossToken`]'s own doc comment.
    pub(crate) fn loss_token(&self) -> LossToken {
        loss_token(
            &self.repair_loss,
            self.file_len,
            self.data_start,
            self.data_len,
        )
    }

    pub(crate) fn seek(&mut self, frame: u64) -> Result<()> {
        let frame = frame.min(self.duration());
        self.inner
            .seek(SeekFrom::Start(
                self.data_start + frame * self.block_align(),
            ))
            .context("Seeking a WAV")?;
        Ok(())
    }

    /// The samples from the current position to the end of the take's audio.
    pub(crate) fn samples<S: Sample>(&mut self) -> Samples<'_, R, S> {
        Samples {
            reader: self,
            marker: PhantomData,
        }
    }
}

#[cfg(test)]
impl Reader<BufReader<File>> {
    /// Open a WAV at `path` on the real filesystem -- for the tests that have
    /// no `Storage` to go through.
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("Opening {}", path.display()))?;
        Self::new(BufReader::new(file))
            .with_context(|| format!("Reading the header of {}", path.display()))
    }
}

pub(crate) struct Samples<'r, R, S> {
    reader: &'r mut Reader<R>,
    marker: PhantomData<S>,
}

impl<R: Read + Seek, S: Sample> Iterator for Samples<'_, R, S> {
    type Item = Result<S>;

    fn next(&mut self) -> Option<Self::Item> {
        let end = self.reader.data_start + self.reader.data_len;

        match self.reader.inner.stream_position() {
            Ok(pos) if pos < end => {}
            Ok(_) => return None,
            Err(error) => return Some(Err(error.into())),
        }

        Some(S::read(
            &mut self.reader.inner,
            self.reader.spec.sample_format,
            self.reader.sample_bytes,
            self.reader.spec.bits_per_sample,
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{ChunkKind, LossItem, Reader, SampleFormat, WavSpec, Writer};

    fn spec(channels: u16, bits: u16, format: SampleFormat) -> WavSpec {
        WavSpec {
            channels,
            sample_rate: 48_000,
            bits_per_sample: bits,
            sample_format: format,
        }
    }

    /// **A file round-trips**, for every width this crate has to read.
    #[test]
    fn a_wav_round_trips_every_supported_width() {
        for (channels, bits, format) in [
            (1u16, 8u16, SampleFormat::Int),
            (1, 16, SampleFormat::Int),
            (2, 16, SampleFormat::Int),
            (1, 24, SampleFormat::Int),
            (2, 32, SampleFormat::Int),
            (1, 32, SampleFormat::Float),
            (2, 32, SampleFormat::Float),
            (8, 32, SampleFormat::Float),
        ] {
            let spec = spec(channels, bits, format);
            let mut cursor = Cursor::new(Vec::new());
            let mut writer = Writer::new(&mut cursor, spec).unwrap();

            let samples: Vec<i32> = (0..channels as i32 * 4).collect();

            if format == SampleFormat::Float {
                for &n in &samples {
                    writer.write_sample(n as f32 / 10.0).unwrap();
                }
            } else {
                for &n in &samples {
                    writer.write_sample(n).unwrap();
                }
            }

            writer.finalize().unwrap();

            let mut reader = Reader::new(Cursor::new(cursor.into_inner())).unwrap();
            assert_eq!(reader.spec(), spec);
            assert_eq!(reader.duration(), 4);

            if format == SampleFormat::Float {
                let read: Vec<f32> = reader.samples::<f32>().collect::<Result<_, _>>().unwrap();
                let expected: Vec<f32> = samples.iter().map(|&n| n as f32 / 10.0).collect();
                assert_eq!(read, expected);
            } else {
                let read: Vec<i32> = reader.samples::<i32>().collect::<Result<_, _>>().unwrap();
                assert_eq!(read, samples);
            }
        }
    }

    /// **A plain RIFF file stays that size** -- the reservation does not grow
    /// with the amount of audio it describes.
    #[test]
    fn an_ordinary_take_stays_plain_riff() {
        let mut cursor = Cursor::new(Vec::new());
        let mut writer = Writer::new(&mut cursor, spec(1, 32, SampleFormat::Float)).unwrap();
        writer.write_sample(0.5f32).unwrap();
        writer.finalize().unwrap();
        let bytes = cursor.into_inner();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[12..16], b"JUNK");
    }

    /// **Past the true `u32` ceiling, a writer decides to upgrade to RF64
    /// rather than wrapping** -- the whole reason this module exists rather
    /// than hound, which did a bare `u32 +=` here. Checked as `u64`
    /// arithmetic rather than by actually writing four-plus gigabytes.
    #[test]
    fn a_take_past_four_gib_is_decided_as_rf64_not_wrapped() {
        use super::needs_rf64;

        assert!(!needs_rf64(1_000, 1_000), "an ordinary take stays RIFF");
        assert!(
            !needs_rf64(u64::from(u32::MAX), u64::from(u32::MAX) - 100),
            "right at the ceiling is still describable as RIFF"
        );
        assert!(
            needs_rf64(u64::from(u32::MAX) + 1, u64::from(u32::MAX) - 100),
            "riff_size alone can cross the ceiling before data_bytes does"
        );
        assert!(
            needs_rf64(u64::from(u32::MAX) - 100, u64::from(u32::MAX) + 1),
            "data_bytes past the ceiling forces RF64 regardless of riff_size"
        );
        assert!(needs_rf64(u64::from(u32::MAX) * 4, u64::from(u32::MAX) * 4));
    }

    /// **A declared size smaller than the file, in whole frames, is
    /// recovered** rather than trusted -- the live desk's own wrapped take
    /// checked directly, at a size this test can actually hold in memory.
    #[test]
    fn a_wrapped_declared_size_is_recovered_from_the_files_true_length() {
        let spec = spec(2, 32, SampleFormat::Float);
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = Writer::new(&mut cursor, spec).unwrap();
            for n in 0..100 {
                writer.write_sample(n as f32).unwrap();
            }
            writer.finalize().unwrap();
        }
        let mut bytes = cursor.into_inner();
        // Patch the data chunk's own declared size down, as a wrap would.
        let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
        bytes[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());

        let mut reader = Reader::new(Cursor::new(bytes)).unwrap();
        assert_eq!(
            reader.duration(),
            50,
            "wrapped size should not have been trusted"
        );
        let read: Vec<f32> = reader.samples::<f32>().collect::<Result<_, _>>().unwrap();
        assert_eq!(read.len(), 100);
    }

    /// **A short read past the end of a legitimately short declared size does
    /// not over-read** -- recovery only fires when the leftover is a whole
    /// number of frames, which a genuinely truncated file will not be.
    #[test]
    fn a_short_leftover_that_is_not_a_whole_frame_is_not_recovered() {
        let spec = spec(2, 32, SampleFormat::Float);
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = Writer::new(&mut cursor, spec).unwrap();
            for n in 0..10 {
                writer.write_sample(n as f32).unwrap();
            }
            writer.finalize().unwrap();
        }
        let mut bytes = cursor.into_inner();
        bytes.extend_from_slice(&[0, 1, 2]);
        let reader = Reader::new(Cursor::new(bytes)).unwrap();
        assert_eq!(
            reader.duration(),
            5,
            "the declared size, not a fractional recovery"
        );
    }

    /// **Bytes that are neither a whole extra frame nor a valid chunk are
    /// reported exactly as what they honestly are: an unidentified byte
    /// count** -- never guessed at as a fabricated number of lost frames, and
    /// never silently ignored either. The same fixture as
    /// [`a_short_leftover_that_is_not_a_whole_frame_is_not_recovered`], this
    /// time read for what it leaves behind rather than what it recovers.
    #[test]
    fn ambiguous_trailing_bytes_are_reported_honestly_rather_than_guessed_at() {
        let spec = spec(2, 32, SampleFormat::Float);
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = Writer::new(&mut cursor, spec).unwrap();
            for n in 0..10 {
                writer.write_sample(n as f32).unwrap();
            }
            writer.finalize().unwrap();
        }
        let mut bytes = cursor.into_inner();
        bytes.extend_from_slice(&[0, 1, 2]);
        let reader = Reader::new(Cursor::new(bytes)).unwrap();

        assert!(reader.unsupported_layout());
        assert_eq!(
            reader.repair_loss().items,
            vec![LossItem::UnrecognizedTrailingBytes { bytes: 3 }],
            "three stray bytes are neither a frame nor a chunk, and must be named as exactly \
             that -- not a fabricated 'lost frame' count"
        );
        assert_eq!(reader.repair_loss().discarded_bytes(), 3);
    }

    /// **A file whose header agrees with its own audio reports no
    /// mismatch** -- the ordinary case, and what every take this crate itself
    /// writes should always look like.
    #[test]
    fn an_ordinary_file_has_no_header_mismatch() {
        let spec = spec(1, 32, SampleFormat::Float);
        let mut cursor = Cursor::new(Vec::new());
        let mut writer = Writer::new(&mut cursor, spec).unwrap();
        writer.write_sample(0.5f32).unwrap();
        writer.finalize().unwrap();

        let reader = Reader::new(Cursor::new(cursor.into_inner())).unwrap();
        assert_eq!(reader.header_mismatch(), None);
    }

    /// **A wrapped or stale header reports exactly what it claims against
    /// what is really there** -- the pair [`super::file::check`] turns into a
    /// reported issue, and [`super::file::repair`] rewrites from.
    #[test]
    fn a_wrapped_header_reports_its_own_mismatch() {
        let spec = spec(2, 32, SampleFormat::Float);
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = Writer::new(&mut cursor, spec).unwrap();
            for n in 0..100 {
                writer.write_sample(n as f32).unwrap();
            }
            writer.finalize().unwrap();
        }
        let mut bytes = cursor.into_inner();
        let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
        bytes[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());

        let reader = Reader::new(Cursor::new(bytes)).unwrap();
        assert_eq!(reader.header_mismatch(), Some((1, 50)));
    }

    /// **Raw bytes copied straight through read back as the samples they
    /// encode** -- what [`super::file::repair`] relies on to move a take's
    /// audio without decoding it.
    #[test]
    fn raw_bytes_written_through_round_trip_as_samples() {
        let spec = spec(2, 32, SampleFormat::Float);
        let mut source = Cursor::new(Vec::new());
        {
            let mut writer = Writer::new(&mut source, spec).unwrap();
            for n in 0..40 {
                writer.write_sample(n as f32 / 4.0).unwrap();
            }
            writer.finalize().unwrap();
        }

        let mut reader = Reader::new(Cursor::new(source.into_inner())).unwrap();
        let mut audio = vec![0u8; reader.data_len() as usize];
        reader.read_raw(&mut audio).unwrap();

        let mut dest = Cursor::new(Vec::new());
        let mut writer = Writer::new(&mut dest, spec).unwrap();
        writer.write_raw(&audio).unwrap();
        writer.finalize().unwrap();

        let mut copy = Reader::new(Cursor::new(dest.into_inner())).unwrap();
        assert_eq!(copy.header_mismatch(), None);
        let expected: Vec<f32> = (0..40).map(|n| n as f32 / 4.0).collect();
        let read: Vec<f32> = copy.samples::<f32>().collect::<Result<_, _>>().unwrap();
        assert_eq!(read, expected);
    }

    /// **An ordinary file this crate wrote itself is always safe to
    /// rewrite** -- both the plain-RIFF shape and the extensible one (past
    /// two channels), whose channel mask this writer always sets to zero.
    #[test]
    fn an_ordinary_written_file_has_a_supported_layout() {
        let mono = spec(1, 32, SampleFormat::Float);
        let mut cursor = Cursor::new(Vec::new());
        let mut writer = Writer::new(&mut cursor, mono).unwrap();
        writer.write_sample(0.5f32).unwrap();
        writer.finalize().unwrap();
        let reader = Reader::new(Cursor::new(cursor.into_inner())).unwrap();
        assert!(!reader.unsupported_layout());

        let extensible = spec(8, 32, SampleFormat::Float);
        let mut cursor = Cursor::new(Vec::new());
        let mut writer = Writer::new(&mut cursor, extensible).unwrap();
        for n in 0..8 {
            writer.write_sample(n as f32).unwrap();
        }
        writer.finalize().unwrap();
        let reader = Reader::new(Cursor::new(cursor.into_inner())).unwrap();
        assert!(!reader.unsupported_layout());
    }

    /// **A chunk this writer never places, ahead of the audio, marks the
    /// layout unsupported and is itemized by id, kind and byte count** -- an
    /// imported file's `LIST` or `bext` chunk, for instance, which a rewrite
    /// would silently drop.
    #[test]
    fn an_extra_chunk_before_the_audio_is_unsupported() {
        let spec = spec(1, 32, SampleFormat::Float);
        let mut cursor = Cursor::new(Vec::new());
        let mut writer = Writer::new(&mut cursor, spec).unwrap();
        writer.write_sample(0.5f32).unwrap();
        writer.finalize().unwrap();
        let mut bytes = cursor.into_inner();

        let fmt_at = bytes.windows(4).position(|w| w == b"fmt ").unwrap();
        let mut extra = b"LIST".to_vec();
        extra.extend_from_slice(&4u32.to_le_bytes());
        extra.extend_from_slice(b"INFO");
        bytes.splice(fmt_at..fmt_at, extra);

        let reader = Reader::new(Cursor::new(bytes)).unwrap();
        assert!(reader.unsupported_layout());
        assert_eq!(
            reader.repair_loss().items,
            vec![LossItem::Chunk {
                id: *b"LIST",
                kind: ChunkKind::Info,
                bytes: 12,
            }]
        );
        assert_eq!(reader.repair_loss().discarded_bytes(), 12);
    }

    /// **A well-formed trailing chunk after the audio marks the layout
    /// unsupported too** -- the same loss, just on the other side of `data`,
    /// itemized the same way.
    #[test]
    fn a_trailing_chunk_after_the_audio_is_unsupported() {
        let spec = spec(1, 32, SampleFormat::Float);
        let mut cursor = Cursor::new(Vec::new());
        let mut writer = Writer::new(&mut cursor, spec).unwrap();
        writer.write_sample(0.5f32).unwrap();
        writer.finalize().unwrap();
        let mut bytes = cursor.into_inner();

        bytes.extend_from_slice(b"LIST");
        bytes.extend_from_slice(&4u32.to_le_bytes());
        bytes.extend_from_slice(b"INFO");

        let reader = Reader::new(Cursor::new(bytes)).unwrap();
        assert!(reader.unsupported_layout());
        assert_eq!(
            reader.repair_loss().items,
            vec![LossItem::Chunk {
                id: *b"LIST",
                kind: ChunkKind::Info,
                bytes: 12,
            }]
        );
    }

    /// **A genuine, non-zero channel mask marks the layout unsupported** --
    /// this writer only ever produces a zeroed one, so a real mask can only
    /// have come from elsewhere, and a rewrite has nowhere to put it back.
    /// Quantified as the mask field's own four bytes, never a fabricated
    /// estimate -- semantic loss is explained by *what* it is, not inflated
    /// in size to seem more important.
    #[test]
    fn a_real_channel_mask_is_unsupported() {
        let spec = spec(8, 32, SampleFormat::Float);
        let mut cursor = Cursor::new(Vec::new());
        let mut writer = Writer::new(&mut cursor, spec).unwrap();
        for n in 0..8 {
            writer.write_sample(n as f32).unwrap();
        }
        writer.finalize().unwrap();
        let mut bytes = cursor.into_inner();

        let fmt_at = bytes.windows(4).position(|w| w == b"fmt ").unwrap();
        let mask_at = fmt_at + 8 + 20;
        bytes[mask_at..mask_at + 4].copy_from_slice(&0x3u32.to_le_bytes());

        let reader = Reader::new(Cursor::new(bytes)).unwrap();
        assert!(reader.unsupported_layout());
        assert_eq!(
            reader.repair_loss().items,
            vec![LossItem::ChannelMask { mask: 0x3 }]
        );
        assert_eq!(reader.repair_loss().discarded_bytes(), 4);
    }

    /// **The same file, read twice, always yields the same token** -- and a
    /// file whose loss plan differs (a second, different extra chunk) never
    /// collides with the first's, which is what lets [`super::file::repair`]
    /// tell "the file I previewed" from "some other file" apart.
    #[test]
    fn the_loss_token_is_stable_for_the_same_file_and_differs_for_a_different_one() {
        let spec = spec(1, 32, SampleFormat::Float);

        let fixture = |extra_id: &[u8; 4]| {
            let mut cursor = Cursor::new(Vec::new());
            let mut writer = Writer::new(&mut cursor, spec).unwrap();
            writer.write_sample(0.5f32).unwrap();
            writer.finalize().unwrap();
            let mut bytes = cursor.into_inner();

            let fmt_at = bytes.windows(4).position(|w| w == b"fmt ").unwrap();
            let mut extra = extra_id.to_vec();
            extra.extend_from_slice(&4u32.to_le_bytes());
            extra.extend_from_slice(b"INFO");
            bytes.splice(fmt_at..fmt_at, extra);
            bytes
        };

        let a1 = Reader::new(Cursor::new(fixture(b"LIST"))).unwrap();
        let a2 = Reader::new(Cursor::new(fixture(b"LIST"))).unwrap();
        let b = Reader::new(Cursor::new(fixture(b"bext"))).unwrap();

        assert_eq!(
            a1.loss_token(),
            a2.loss_token(),
            "two reads of the same plan should agree"
        );
        assert_ne!(
            a1.loss_token(),
            b.loss_token(),
            "a different chunk id is a different loss plan, and should not share a token"
        );
    }
}
