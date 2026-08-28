//! One cycle's worth of one stream, as a datagram.
//!
//! Nothing here is acknowledged, retried, or acted on except by playing it: the
//! moment a datagram can cause a retransmit it has the latency of the socket it
//! was meant to avoid. So a lost datagram is a lost block, which the far end
//! notices from the sequence and counts. A stall is the one thing this path must
//! never produce.
//!
//! Every datagram says what it is — which conversation, which stream, where in the
//! run, and when — so one can be dropped without holding up what is behind it, and
//! one that arrived out of order can still be read. No control ever travels here:
//! anything that is not a run of signal is dropped without being parsed, since the
//! alternative is a parser for arbitrary bytes from anybody, bound to a port.
//!
//! A datagram carries a token issued over `/peer`, the socket that has already
//! checked a key. It is per link and lives as long as the link. Not a secret worth
//! more than the key: it travels in the clear, and what it buys is that a stray
//! process cannot feed a desk by guessing a port. See `api::PeerConfig`.

use peer::StreamId;

/// What every datagram starts with, so that anything else is dropped before it
/// is read.
const MAGIC: [u8; 4] = *b"LMXD";

/// What this build sends and reads.
const VERSION: u8 = 1;

/// Bit zero of the flags: whose numbering [`Datagram::stream`] is in.
const FLAG_MINE: u8 = 1 << 0;

/// How many bytes a datagram spends before the payload.
pub(crate) const HEADER: usize = 36;

/// The largest datagram this sends.
pub(crate) const MAX: usize = 1200;

/// One cycle's worth of one stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Datagram<'de> {
    pub(crate) token: u64,
    pub(crate) stream: StreamId,
    pub(crate) mine: bool,
    pub(crate) seq: u64,
    pub(crate) cycle: u64,
    pub(crate) messages: &'de [u8],
}

impl Datagram<'_> {
    /// Write one into `out`, which is reused across sends.
    pub(crate) fn write(&self, out: &mut Vec<u8>) -> bool {
        if HEADER + self.messages.len() > MAX {
            return false;
        }

        out.clear();
        out.extend_from_slice(&MAGIC);
        out.push(VERSION);

        out.push(match self.mine {
            true => FLAG_MINE,
            false => 0,
        });

        // Two bytes nobody uses, which is what puts the payload on an eight-byte
        // boundary: a header laid out by hand should be laid out to be read.
        out.extend_from_slice(&[0, 0]);

        out.extend_from_slice(&self.token.to_le_bytes());
        out.extend_from_slice(&self.stream.get().to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&self.cycle.to_le_bytes());
        out.extend_from_slice(self.messages);
        true
    }

    /// Read one, or `None` for anything that is not one.
    pub(crate) fn read(bytes: &[u8]) -> Option<Datagram<'_>> {
        let header = bytes.get(..HEADER)?;

        if header[..4] != MAGIC || header[4] != VERSION {
            return None;
        }

        Some(Datagram {
            token: u64::from_le_bytes(header[8..16].try_into().ok()?),
            stream: StreamId::new(u32::from_le_bytes(header[16..20].try_into().ok()?)),
            mine: header[5] & FLAG_MINE != 0,
            seq: u64::from_le_bytes(header[20..28].try_into().ok()?),
            cycle: u64::from_le_bytes(header[28..36].try_into().ok()?),
            messages: &bytes[HEADER..],
        })
    }
}

#[cfg(test)]
mod tests {
    use peer::StreamId;

    use super::{Datagram, HEADER, MAGIC, MAX, VERSION};

    fn datagram(messages: &[u8]) -> Datagram<'_> {
        Datagram {
            token: 0x0123_4567_89ab_cdef,
            stream: StreamId::new(7),
            mine: true,
            seq: 42,
            cycle: 1_000_000,
            messages,
        }
    }

    /// A datagram says everything about itself that a reader needs, and reads
    /// back as what it was.
    #[test]
    fn a_datagram_reads_back_as_itself() {
        let mut out = Vec::new();
        let sent = datagram(&[3, 0, 0x90, 60, 100]);

        assert!(sent.write(&mut out));
        assert_eq!(Datagram::read(&out), Some(sent));
    }

    /// **Anything that is not one is nothing.** The socket is on a network and
    /// takes whatever is sent to it, so the first thing a reader has to be able
    /// to do is say no — before any of it has been acted on.
    #[test]
    fn anything_else_is_dropped_unread() {
        // Too short to be a header at all.
        assert!(Datagram::read(&[]).is_none());
        assert!(Datagram::read(&[0; HEADER - 1]).is_none());

        // The right length and nothing else.
        assert!(Datagram::read(&[0; HEADER]).is_none());

        // A livemix datagram from a build that means something else by it.
        let mut out = Vec::new();
        assert!(datagram(&[]).write(&mut out));
        out[4] = VERSION + 1;
        assert!(Datagram::read(&out).is_none());

        // And something that is livemix-shaped up to the magic.
        let mut out = Vec::new();
        assert!(datagram(&[]).write(&mut out));
        out[0] = MAGIC[0].wrapping_add(1);
        assert!(Datagram::read(&out).is_none());
    }

    /// **A run too long is refused rather than cut.** Half a run is not a
    /// shorter run: the framing is what says where a message ends, so what is
    /// left of a truncated one is somebody else's bytes read as a message.
    #[test]
    fn a_run_that_does_not_fit_is_not_sent() {
        let long = vec![0u8; MAX];
        let mut out = Vec::new();

        assert!(!datagram(&long).write(&mut out));

        // And the largest one that does fit, which is the boundary the check is
        // actually about.
        let fits = vec![0u8; MAX - HEADER];
        assert!(datagram(&fits).write(&mut out));
        assert_eq!(out.len(), MAX);
    }

    /// **Whose numbering the stream is in survives the crossing**, which is the
    /// one field a fast path is most likely to drop: both ends number the
    /// streams they offer from one, so a datagram read without it is a keyboard
    /// arriving down the pipe meant for a foot pedal.
    #[test]
    fn whose_numbering_it_is_survives() {
        let mut out = Vec::new();

        let mut sent = datagram(&[]);
        sent.mine = false;

        assert!(sent.write(&mut out));
        assert!(!Datagram::read(&out).unwrap().mine);

        sent.mine = true;
        assert!(sent.write(&mut out));
        assert!(Datagram::read(&out).unwrap().mine);
    }

    /// **Rubbish, at every length, never reads as anything.**
    #[test]
    fn rubbish_never_reads_as_a_datagram() {
        let mut seeded = crate::network::seeded::Seeded::new(1);

        for len in 0..=MAX {
            for _ in 0..8 {
                let bytes = seeded.bytes(len);

                // The only way random bytes read as one is by accidentally
                // spelling the magic and the version, which is what the check is
                // for. If they do, what comes back must still be within what was
                // given.
                if let Some(datagram) = Datagram::read(&bytes) {
                    assert_eq!(&bytes[..4], &MAGIC);
                    assert_eq!(bytes[4], VERSION);
                    assert_eq!(datagram.messages.len(), len - HEADER);
                }
            }
        }
    }

    /// **A real datagram with one byte changed is still not a crash.**
    #[test]
    fn a_datagram_with_a_byte_changed_is_read_or_refused() {
        let mut seeded = crate::network::seeded::Seeded::new(2);
        let mut out = Vec::new();

        assert!(datagram(&[3, 0, 0x90, 60, 100]).write(&mut out));

        for at in 0..out.len() {
            for _ in 0..4 {
                let mut bent = out.clone();
                bent[at] ^= seeded.byte();

                // Read or refused, and either is fine. What is not fine is
                // anything else.
                if let Some(read) = Datagram::read(&bent) {
                    assert!(read.messages.len() <= bent.len());
                }
            }
        }
    }

    /// **And truncated at every boundary**, which is what a datagram that was
    /// cut short on the way looks like: the header half there, the payload half
    /// there, nothing there at all.
    #[test]
    fn a_datagram_cut_short_is_refused() {
        let mut out = Vec::new();
        assert!(datagram(&[3, 0, 0x90, 60, 100]).write(&mut out));

        for len in 0..out.len() {
            let cut = &out[..len];

            match Datagram::read(cut) {
                // A cut inside the header is not a datagram at all.
                None => assert!(len < HEADER),
                // One that kept the whole header is a datagram with a shorter
                // run, which is exactly what it is: the framing inside says
                // where each message ends, and a message that was cut is
                // dropped by the walker rather than guessed at.
                Some(read) => {
                    assert!(len >= HEADER);
                    assert_eq!(read.messages.len(), len - HEADER);
                }
            }
        }
    }
}
