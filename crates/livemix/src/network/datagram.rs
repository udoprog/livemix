//! One cycle's worth of one stream, as a datagram.
//!
//! # Fire and forget, and what that has to mean
//!
//! Nothing here is ever acknowledged, retried, or acted on except by playing it.
//! That is not a simplification, it is the whole point: the moment a datagram
//! can cause a retransmit it has the latency of the socket it was meant to
//! avoid, and there would be no reason to have left that socket.
//!
//! So a lost datagram is a lost block. The far end notices — the sequence says
//! so — and counts it, and carries on. A stall is the one thing this path must
//! never produce.
//!
//! # Self-describing, and no control
//!
//! Every datagram says what it is: which conversation, which stream, where in
//! the run, and when. That is what lets one be dropped without anything behind
//! it being held up, and it is what lets a receiver read one that arrived out of
//! order.
//!
//! **No control ever travels here.** A datagram that is not a run of signal is
//! dropped without being parsed. The socket is on a network and takes whatever
//! is sent to it, so the surface it presents has to be one shape and one shape
//! only — the alternative is a parser for arbitrary bytes from anybody, bound to
//! a port, reachable before anything has checked a credential.
//!
//! # The token is what was let in through the front door
//!
//! A datagram carries a token issued over `/peer` — the socket that has already
//! checked a key. It is per link and it lives as long as the link does, so an
//! unauthenticated port on the network cannot be fed by anything that has not
//! first been let in.
//!
//! It is **not** a secret worth more than the key is: it travels in the clear
//! like everything else here, and what it buys is that a stray process cannot
//! feed a desk by guessing a port. See `api::PeerConfig` for the whole of what
//! this credential is worth.

use peer::StreamId;

/// What every datagram starts with, so that anything else is dropped before it
/// is read.
///
/// Four bytes and a version, which is two questions: is this livemix at all, and
/// is it a livemix that means what this build means. A port on a network takes
/// whatever is sent to it, and the first thing a reader must be able to do is
/// say no.
const MAGIC: [u8; 4] = *b"LMXD";

/// What this build sends and reads.
///
/// **A number of its own, not `peer::VERSION`.** The greeting's version is what
/// two builds agree on; this is what a *datagram* is shaped like, and the two
/// move for different reasons — a control endpoint added is a new minor on the
/// wire and changes nothing here.
const VERSION: u8 = 1;

/// Bit zero of the flags: whose numbering [`Datagram::stream`] is in.
///
/// The same fact [`peer::Frame::mine`] carries and read exactly the same way:
/// both ends number the streams they offer from one, so an identifier means
/// nothing without which end offered it.
const FLAG_MINE: u8 = 1 << 0;

/// How many bytes a datagram spends before the payload.
///
/// Laid out by hand rather than encoded, for the reason the payload is carried
/// whole: this is read on the path that exists to be fast, and a fixed offset is
/// a read where a decoder would be a parse.
pub(crate) const HEADER: usize = 36;

/// The largest datagram this sends.
///
/// Under the smallest MTU anybody has after IPv6 and UDP headers, because a
/// datagram that is fragmented is one that is lost whenever any fragment is —
/// which is the opposite of what this path is for. A run longer than this is
/// sent as more than one datagram, each with its own sequence.
pub(crate) const MAX: usize = 1200;

/// One cycle's worth of one stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Datagram<'de> {
    /// Which conversation this belongs to, as the receiving end issued it.
    ///
    /// Checked before anything else is read: a datagram whose token is not one
    /// this machine handed out is not a livemix that was let in, whatever else
    /// it says about itself.
    pub(crate) token: u64,
    /// Which stream, and whose numbering it is in.
    pub(crate) stream: StreamId,
    pub(crate) mine: bool,
    /// How many runs have been sent on this stream, counting from one; read
    /// exactly as [`peer::Frame::seq`] is.
    pub(crate) seq: u64,
    /// The sender's cycle this was produced in.
    ///
    /// **Not a time and not a clock to be corrected against.** Two machines'
    /// clocks disagree and nothing here disciplines them; what this is for is
    /// telling two datagrams that arrived out of order apart, and saying how far
    /// apart in the sender's own terms they were.
    pub(crate) cycle: u64,
    /// The messages, length-prefixed and back to back, exactly as a frame's are.
    pub(crate) messages: &'de [u8],
}

impl Datagram<'_> {
    /// Write one into `out`, which is reused across sends.
    ///
    /// Answers whether it fit. A payload past [`MAX`] is refused rather than
    /// truncated, because half a run is not a shorter run — it is a status byte
    /// followed by somebody else's data.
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
    ///
    /// **Everything that is not exactly this is nothing**, which is what a
    /// socket on a network needs the answer to be: no partial reads, no
    /// best-effort, and nothing acted on before the magic and the version have
    /// agreed.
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
    ///
    /// This parser is bound to a port and is reachable before any credential has
    /// been checked — it is the only code in livemix that reads what an unknown
    /// party sent. So what it has to do with nonsense is nothing at all: not
    /// panic, not read past what it was given, and not hand anything on.
    ///
    /// Every length from empty to a whole datagram, because the interesting
    /// failures are at the boundaries: a header one byte short, a payload
    /// claiming to be longer than what arrived.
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
    ///
    /// Closer to what a network actually produces than random bytes are: a bit
    /// flipped in flight, a build that means something slightly different, a
    /// length that no longer matches what arrived. Every byte of the header, and
    /// a sample of the payload.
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
