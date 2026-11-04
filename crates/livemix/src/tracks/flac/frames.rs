//! Finding where the frames of a FLAC stream are without decoding them, for
//! a take still being written and for one a crash cut short.
//!
//! A frame carries no length. It ends where its CRC-16 closes and the next
//! frame's header begins, or at the end of the file, so a frame is only
//! taken as complete once both its checksum and what follows agree.

use std::io::{Read, Seek, SeekFrom};

use anyhow::{Context, Result, ensure};

use super::MAGIC;

/// The bytes before the first frame of a stream this desk writes: the magic,
/// one metadata block header, and the stream info itself.
pub(crate) const STREAM_INFO_LEN: usize = 34;

/// Where the total sample count sits in the stream info, as the 36 bits
/// ending its 18th byte.
const TOTAL_AT: usize = 13;

const fn crc8_table() -> [u8; 256] {
    let mut table = [0u8; 256];
    let mut n = 0;

    while n < 256 {
        let mut crc = n as u8;
        let mut bit = 0;

        while bit < 8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
            bit += 1;
        }

        table[n] = crc;
        n += 1;
    }

    table
}

const fn crc16_table() -> [u16; 256] {
    let mut table = [0u16; 256];
    let mut n = 0;

    while n < 256 {
        let mut crc = (n as u16) << 8;
        let mut bit = 0;

        while bit < 8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
            bit += 1;
        }

        table[n] = crc;
        n += 1;
    }

    table
}

static CRC8: [u8; 256] = crc8_table();
static CRC16: [u16; 256] = crc16_table();

fn crc8(bytes: &[u8]) -> u8 {
    bytes
        .iter()
        .fold(0, |crc, &byte| CRC8[usize::from(crc ^ byte)])
}

fn crc16_step(crc: u16, byte: u8) -> u16 {
    (crc << 8) ^ CRC16[usize::from((crc >> 8) as u8 ^ byte)]
}

/// The stream info a FLAC starts with, and where its audio begins.
#[derive(Debug, Clone)]
pub(crate) struct Head {
    /// The stream info block's body, as a decoder is opened with it.
    pub(crate) info: [u8; STREAM_INFO_LEN],
    /// Where the stream info's body starts in the file.
    pub(crate) info_at: u64,
    /// Where the first frame starts.
    pub(crate) audio: u64,
    pub(crate) rate: u32,
    pub(crate) channels: u16,
    pub(crate) bits: u16,
}

impl Head {
    /// The total frame count the stream info states, zero when unknown.
    pub(crate) fn total(&self) -> u64 {
        total_of(&self.info)
    }
}

/// The total frame count in a stream info body.
pub(crate) fn total_of(info: &[u8; STREAM_INFO_LEN]) -> u64 {
    let mut total = u64::from(info[TOTAL_AT] & 0x0f);

    for &byte in &info[TOTAL_AT + 1..TOTAL_AT + 5] {
        total = (total << 8) | u64::from(byte);
    }

    total
}

/// Write `total` into a stream info body, and clear its checksum, which no
/// longer describes the audio once the audio has changed.
pub(crate) fn set_total(info: &mut [u8; STREAM_INFO_LEN], total: u64) {
    info[TOTAL_AT] = (info[TOTAL_AT] & 0xf0) | ((total >> 32) & 0x0f) as u8;

    for (n, byte) in info[TOTAL_AT + 1..TOTAL_AT + 5].iter_mut().enumerate() {
        *byte = (total >> (24 - 8 * n)) as u8;
    }

    info[18..].fill(0);
}

/// Read the head of a FLAC from the start of `file`, which is `size` bytes.
/// `None` while the metadata has not all arrived yet.
pub(crate) fn read_head<R: Read + Seek + ?Sized>(file: &mut R, size: u64) -> Result<Option<Head>> {
    if size < 4 {
        return Ok(None);
    }

    file.seek(SeekFrom::Start(0))?;
    let mut magic = [0; 4];
    file.read_exact(&mut magic)?;
    ensure!(magic == MAGIC, "Not a FLAC: does not start with fLaC");

    let mut at = 4u64;
    let mut info = None;

    loop {
        if size.saturating_sub(at) < 4 {
            return Ok(None);
        }

        let mut block = [0; 4];
        file.read_exact(&mut block)?;
        let last = block[0] & 0x80 != 0;
        let kind = block[0] & 0x7f;
        let len = u64::from(u32::from_be_bytes([0, block[1], block[2], block[3]]));
        at += 4;

        if size.saturating_sub(at) < len {
            return Ok(None);
        }

        if kind == 0 {
            ensure!(
                len == STREAM_INFO_LEN as u64,
                "A FLAC stream info of {len} bytes"
            );
            let mut body = [0; STREAM_INFO_LEN];
            file.read_exact(&mut body)?;
            info = Some((body, at));
        } else {
            file.seek(SeekFrom::Current(len as i64))?;
        }

        at += len;

        if last {
            break;
        }
    }

    let (info, info_at) = info.context("A FLAC with no stream info")?;
    let rate = (u32::from(info[10]) << 12) | (u32::from(info[11]) << 4) | u32::from(info[12] >> 4);
    let channels = u16::from((info[12] >> 1) & 0x07) + 1;
    let bits = ((u16::from(info[12] & 0x01) << 4) | u16::from(info[13] >> 4)) + 1;

    Ok(Some(Head {
        info,
        info_at,
        audio: at,
        rate,
        channels,
        bits,
    }))
}

/// What a frame header says about its frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Header {
    /// Frames of audio it holds.
    block: u32,
    /// Its frame number, or for a variable-size stream its first sample.
    number: u64,
}

/// Parse the frame header at the start of `bytes`. `None` when it is not
/// one, or not all of it is there.
fn header(bytes: &[u8]) -> Option<Header> {
    let [0xff, sync, codes, layout, ..] = *bytes else {
        return None;
    };

    if sync & 0xfe != 0xf8 || layout & 0x01 != 0 || layout >> 4 > 10 {
        return None;
    }

    let block_code = codes >> 4;
    let rate_code = codes & 0x0f;

    if block_code == 0 || rate_code == 0x0f {
        return None;
    }

    let first = *bytes.get(4)?;
    let ones = first.leading_ones();
    let (width, mut number) = match ones {
        0 => (1, u64::from(first)),
        2..=7 => (ones as usize, u64::from(first) & (0xff >> (ones + 1))),
        _ => return None,
    };

    for &byte in bytes.get(5..4 + width)? {
        if byte & 0xc0 != 0x80 {
            return None;
        }

        number = (number << 6) | u64::from(byte & 0x3f);
    }

    let mut at = 4 + width;

    let block = match block_code {
        1 => 192,
        2..=5 => 576 << (block_code - 2),
        6 => {
            at += 1;
            u32::from(*bytes.get(at - 1)?) + 1
        }
        7 => {
            at += 2;
            u32::from(u16::from_be_bytes([
                *bytes.get(at - 2)?,
                *bytes.get(at - 1)?,
            ])) + 1
        }
        _ => 256 << (block_code - 8),
    };

    at += match rate_code {
        12 => 1,
        13 | 14 => 2,
        _ => 0,
    };

    if crc8(bytes.get(..at)?) != *bytes.get(at)? {
        return None;
    }

    Some(Header { block, number })
}

/// One complete frame: where it is, and the audio it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Frame {
    pub(crate) start: u64,
    pub(crate) end: u64,
    /// The first frame of audio in it, counted from the start of the take.
    pub(crate) first: u64,
    pub(crate) block: u32,
}

/// **Walks a FLAC stream frame by frame**, from its first frame to wherever
/// the bytes stop being complete frames.
#[derive(Debug, Clone)]
pub(crate) struct Walk {
    /// Where the next frame starts.
    pub(crate) next: u64,
    /// Audio frames in every frame found so far.
    pub(crate) frames: u64,
    count: u64,
    /// Bytes from `next` that were read and are not yet a whole frame.
    tail: Vec<u8>,
}

/// The fewest bytes a frame can be: its header and its checksum.
const MIN_FRAME: usize = 8;

/// The most bytes a frame header can be.
const MAX_HEADER: usize = 16;

/// Bytes read from the file per step of a walk.
const CHUNK: usize = 1 << 20;

impl Walk {
    pub(crate) fn new(head: &Head) -> Self {
        Self {
            next: head.audio,
            frames: 0,
            count: 0,
            tail: Vec::new(),
        }
    }

    /// **Find every complete frame from where the walk got to up to `size`**,
    /// the length of `file` now, handing each to `found`. Stops at the first
    /// stretch that is not yet, or never will be, a whole frame; a later
    /// call with more of the file carries on from there.
    pub(crate) fn advance<R: Read + Seek + ?Sized>(
        &mut self,
        file: &mut R,
        size: u64,
        mut found: impl FnMut(Frame),
    ) -> Result<()> {
        let read_to = self.next + self.tail.len() as u64;

        if size > read_to {
            file.seek(SeekFrom::Start(read_to))?;
            let mut more = (&mut *file).take(size - read_to);
            let mut chunk = vec![0; CHUNK];

            loop {
                let n = more.read(&mut chunk)?;

                if n == 0 {
                    break;
                }

                self.tail.extend_from_slice(&chunk[..n]);
                self.scan(size, &mut found);
            }
        }

        self.scan(size, &mut found);
        Ok(())
    }

    fn scan(&mut self, size: u64, found: &mut impl FnMut(Frame)) {
        let mut consumed = 0;

        while let Some(len) = self.frame_len(&self.tail[consumed..], size) {
            let Some(header) = header(&self.tail[consumed..]) else {
                break;
            };

            found(Frame {
                start: self.next,
                end: self.next + len as u64,
                first: self.frames,
                block: header.block,
            });

            self.next += len as u64;
            self.frames += u64::from(header.block);
            self.count += 1;
            consumed += len;
        }

        self.tail.drain(..consumed);
    }

    /// The length of the frame at the start of `bytes`, once it is whole:
    /// its checksum closes, and either the next frame's header follows, the
    /// file ends right there, or it ends partway into the next header.
    fn frame_len(&self, bytes: &[u8], size: u64) -> Option<usize> {
        let first = header(bytes)?;

        if !self.follows(first) {
            return None;
        }

        let at_end = self.next + bytes.len() as u64 == size;
        let mut crc = 0u16;

        for (n, &byte) in bytes.iter().enumerate() {
            if n >= MIN_FRAME && crc == 0 {
                let rest = &bytes[n..];

                if self.next_header(rest, first)
                    || (at_end && rest.len() < MAX_HEADER && rest[0] == 0xff)
                {
                    return Some(n);
                }
            }

            crc = crc16_step(crc, byte);
        }

        (at_end && crc == 0).then_some(bytes.len())
    }

    /// Whether `header` is the one that comes next in the stream.
    fn follows(&self, header: Header) -> bool {
        header.number == self.count || header.number == self.frames
    }

    /// Whether `bytes` start with the header of the frame after one that
    /// began with `previous`.
    fn next_header(&self, bytes: &[u8], previous: Header) -> bool {
        header(bytes).is_some_and(|next| {
            next.number == self.count + 1 || next.number == self.frames + u64::from(previous.block)
        })
    }
}
