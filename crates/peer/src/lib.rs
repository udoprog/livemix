//! The wire between two livemix instances.
//!
//! # Why this is not in `api`
//!
//! It shares the machinery and deliberately nothing else:
//!
//! - `api` is shaped for a browser that redraws — coalesced state, broadcast
//!   events, a text encoding readable by hand. This carries signal, and nothing
//!   on it is read by eye.
//! - A browser is served by the build that talks to it, so `api` needs no version
//!   handshake. Two livemix instances are routinely not the same build, so this
//!   opens with an explicit exchange and refuses what it cannot speak.
//! - Anything reachable on `/ws` is reachable by a page in a browser. This is a
//!   machine-to-machine link with a credential on it.
//!
//! # The link is symmetric
//!
//! A peer is configured on one side and the link is one link. Only reconnection
//! tells the two ends apart: the dialling side retries, the answering side waits.
//! Which end typed the address is not something anything below may read.
//!
//! # The greeting is frozen
//!
//! [`Hello`] and [`Greeting`] cannot change incompatibly, ever, including across
//! a major version: they are how two builds discover that they disagree, so a
//! build that could not read the other's greeting could not read the explanation
//! either. Adding a field is fine, since an older build skips what it has no name
//! for; changing what one means is not.

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};
use musli_web::api;

/// What this build speaks.
pub const VERSION: Version = Version { major: 1, minor: 0 };

/// Which version of this protocol a peer speaks.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub struct Version {
    pub major: u32,
    pub minor: u32,
}

impl Version {
    /// Whether a link can be spoken at all, and at which minor version.
    pub fn agree(self, theirs: Version) -> Option<Version> {
        if self.major != theirs.major {
            return None;
        }

        Some(Version {
            major: self.major,
            minor: self.minor.min(theirs.minor),
        })
    }
}

impl fmt::Display for Version {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// A version that is not two numbers separated by a dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseVersionError;

impl fmt::Display for ParseVersionError {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a protocol version")
    }
}

impl core::error::Error for ParseVersionError {}

impl FromStr for Version {
    type Err = ParseVersionError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let (major, minor) = input.split_once('.').ok_or(ParseVersionError)?;

        Ok(Version {
            major: major.parse().map_err(|_| ParseVersionError)?,
            minor: minor.parse().map_err(|_| ParseVersionError)?,
        })
    }
}

/// The first thing said on a peer socket, and the only thing that may be said
/// before it is answered.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Hello<'de> {
    pub version: Version,
    pub key: &'de str,
    pub name: &'de str,
    #[musli(default)]
    pub machine: Option<MachineId>,
}

/// The answer, which is a link or the reason there is not one.
#[derive(Debug, Encode, Decode)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum Greeting<'de> {
    Welcome {
        version: Version,
        name: &'de str,
        #[musli(default)]
        machine: Option<MachineId>,
    },
    Refused(Refusal),
}

/// Why a greeting was refused.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum Refusal {
    Version { speaks: Version },
    Credential,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Version { speaks } => write!(f, "the far end speaks {speaks}"),
            Refusal::Credential => f.write_str("the key was refused"),
        }
    }
}

/// One livemix install, as every machine it has ever been joined to knows it.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(transparent)]
#[repr(transparent)]
pub struct MachineId(u64);

impl MachineId {
    #[inline]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    #[inline]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for MachineId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// One run of signal across a link.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(transparent)]
#[repr(transparent)]
pub struct StreamId(u32);

impl StreamId {
    #[inline]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for StreamId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// What one stream carried over one wakeup.
///
/// # Why a run rather than a message
///
/// A note-on and the note-off after it are two messages and one gesture, and a
/// frame each would be two round trips through every buffer on the way. What is
/// sent is what accumulated since the last send, which on a quiet link is
/// nothing at all and on a busy one is a chord.
///
/// # Why the messages are one buffer
///
/// Length-prefixed, back to back, exactly as the handover ring frames them —
/// so what crosses the wire is what is already in the buffer and there is no
/// per-message encode on the way out. A `Vec<Vec<u8>>` would be an allocation
/// per message on a path whose whole purpose is not to have one.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Frame<'de> {
    pub stream: StreamId,
    pub mine: bool,
    pub seq: u64,
    #[musli(bytes)]
    pub messages: &'de [u8],
}

/// Nothing to say back.
#[derive(Debug, Encode, Decode)]
pub struct Sent;

/// One thing this end is sending, or is ready to.
///
/// # The numbering is the offering end's
///
/// [`Offer::stream`] is allocated by whoever makes the offer, from one, and
/// means nothing at the far end except together with the fact that *they* made
/// it. See [`Frame::mine`], which is how a run says which of the two numberings
/// it is in.
///
/// **An offer is a statement, not a request.** The end that made a route says
/// what it is sending and on which stream; the far end draws it and may wire it
/// to something or not. Nothing is negotiated, because there is nothing to
/// negotiate: what is offered is already leaving.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Offer<'de> {
    pub stream: StreamId,
    pub name: &'de str,
    pub midi: bool,
    pub rate: u32,
    pub frames: u32,
    pub accepts: bool,
}

/// Everything this end is sending, restated whole.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Offers<'de> {
    pub offers: Vec<Offer<'de>>,
}

/// One device this end is sharing.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Advert<'de> {
    pub device: DeviceId,
    pub name: &'de str,
    pub feedback: bool,
    pub driven_by: Option<MachineId>,
}

/// Everything this end is sharing, restated whole.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Advertised<'de> {
    pub devices: Vec<Advert<'de>>,
}

/// One device, in the numbering of the machine sharing it.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(transparent)]
#[repr(transparent)]
pub struct DeviceId(u64);

impl DeviceId {
    #[inline]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    #[inline]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for DeviceId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// What this end wants of what the far end is sharing, restated whole.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Subscribed {
    pub devices: Vec<DeviceId>,
    pub driving: Vec<DeviceId>,
}

/// A run of what one shared device said.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Says<'de> {
    pub device: DeviceId,
    pub seq: u64,
    #[musli(bytes)]
    pub messages: &'de [u8],
}

/// A run of what one shared device is being *told*; see [`Says`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Tells<'de> {
    pub device: DeviceId,
    pub seq: u64,
    #[musli(bytes)]
    pub messages: &'de [u8],
}

/// Where a machine takes datagrams, and what it will take them with.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq)]
#[musli(Text, name_all = "kebab-case")]
pub struct Moved;

#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq)]
#[musli(Text, name_all = "kebab-case")]
pub struct Fast {
    pub port: Option<u16>,
    pub token: u64,
}

api::define! {
    pub type Greet;
    impl Endpoint for Greet {
        impl<'de> Request for Hello<'de>;
        type Response<'de> = Greeting<'de>;
    }

    /// A run of signal from the end that *dialled*.
    ///
    /// # Why this is a request and its opposite is a broadcast
    ///
    /// The link is one socket, and on a websocket the two ends are not the same
    /// shape however symmetric the link is: the answering end can broadcast and
    /// the dialling end can only ask. So a run travels one way as a request
    /// nobody is waiting on the answer to, and the other way as a broadcast.
    ///
    /// **That difference must not leak.** It is a fact about websockets, not
    /// about links: nothing above this decides anything by which end it is, and
    /// what a stream carries, who may offer one, and what a gap means are the
    /// same in both directions. Two sockets would have made the mechanisms match
    /// and would have made the link two links, which is worse.
    ///
    /// The answer is not waited for before the next run is *built* — only before
    /// it is sent, which is the coalescing this path wants anyway: a link under
    /// load sends bigger runs less often rather than queueing more of them.
    pub type Carry;
    impl Endpoint for Carry {
        impl<'de> Request for Frame<'de>;
        type Response<'de> = Sent;
    }

    /// A run of signal from the end that *answered*; see [`Carry`].
    pub type Carried;
    impl Broadcast for Carried {
        impl<'de> Event for Frame<'de>;
    }

    /// What the end that *dialled* is sending, restated whole.
    pub type Offering;
    impl Endpoint for Offering {
        impl<'de> Request for Offers<'de>;
        type Response<'de> = Sent;
    }

    /// What the end that *answered* is sending; see [`Offering`].
    pub type Offered;
    impl Broadcast for Offered {
        impl<'de> Event for Offers<'de>;
    }

    /// What the end that *dialled* is sharing, restated whole.
    pub type Sharing;
    impl Endpoint for Sharing {
        impl<'de> Request for Advertised<'de>;
        type Response<'de> = Sent;
    }

    /// What the end that *answered* is sharing; see [`Sharing`].
    pub type Shared;
    impl Broadcast for Shared {
        impl<'de> Event for Advertised<'de>;
    }

    /// What the end that *dialled* wants of it, restated whole.
    pub type Subscribing;
    impl Endpoint for Subscribing {
        impl<'de> Request for Subscribed;
        type Response<'de> = Sent;
    }

    /// What the end that *answered* wants; see [`Subscribing`].
    pub type Subscribes;
    impl Broadcast for Subscribes {
        impl<'de> Event for Subscribed;
    }

    /// What a device shared by the end that *dialled* just said.
    pub type Saying;
    impl Endpoint for Saying {
        impl<'de> Request for Says<'de>;
        type Response<'de> = Sent;
    }

    /// What one shared by the end that *answered* said; see [`Saying`].
    pub type Said;
    impl Broadcast for Said {
        impl<'de> Event for Says<'de>;
    }

    /// What the end that *dialled* is telling a device it drives.
    pub type Telling;
    impl Endpoint for Telling {
        impl<'de> Request for Tells<'de>;
        type Response<'de> = Sent;
    }

    /// What the end that *answered* is telling one; see [`Telling`].
    pub type Told;
    impl Broadcast for Told {
        impl<'de> Event for Tells<'de>;
    }

    /// Ask for the fast path, and offer it in the same breath.
    pub type Datagrams;
    impl Endpoint for Datagrams {
        impl<'de> Request for Fast;
        type Response<'de> = Fast;
    }

    /// The end that *answered* has moved where it takes datagrams.
    pub type Rebound;
    impl Broadcast for Rebound {
        impl<'de> Event for Moved;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The same major speaks; a different one does not.** The one rule the
    /// whole link rests on, and the reason the number is the protocol's rather
    /// than the product's.
    #[test]
    fn a_link_is_spoken_only_where_the_major_agrees() {
        let ours = Version { major: 1, minor: 4 };

        assert_eq!(ours.agree(ours), Some(ours));
        assert_eq!(ours.agree(Version { major: 2, minor: 4 }), None);
        assert_eq!(ours.agree(Version { major: 0, minor: 4 }), None);
    }

    /// **The lower minor is what is spoken**, whichever end is newer, so the
    /// older end is never asked for anything it has never heard of.
    #[test]
    fn the_older_end_decides_the_minor() {
        let old = Version { major: 1, minor: 2 };
        let new = Version { major: 1, minor: 7 };

        assert_eq!(old.agree(new), Some(old));
        assert_eq!(new.agree(old), Some(old));
    }

    /// **A greeting from a build that has never heard of a machine identity is
    /// still a greeting.** The one rule this exchange cannot break: two builds
    /// discover that they disagree *through* it, so a field added to it has to
    /// read as absent on the end that has no name for it rather than as a
    /// message that could not be decoded.
    #[test]
    fn a_greeting_without_a_machine_is_still_a_greeting() {
        #[derive(Encode)]
        #[musli(Text, name_all = "kebab-case")]
        struct OldHello<'de> {
            version: Version,
            key: &'de str,
            name: &'de str,
        }

        let old = OldHello {
            version: VERSION,
            key: "hunter2",
            name: "stage left",
        };

        let value = musli::value::encode_text(&old).expect("an old greeting");
        let hello: Hello<'_> = musli::value::decode_text(&value).expect("to read an old greeting");

        assert_eq!(hello.name, "stage left");
        assert_eq!(hello.key, "hunter2");
        // And it says so plainly: a machine with no name is one that can be
        // joined and cannot be subscribed to, which is the honest answer rather
        // than a name invented here that would change on the next reconnection.
        assert_eq!(hello.machine, None);
    }

    /// **A run reads back as the bytes that went into it.**
    #[test]
    fn a_run_reads_back_as_the_bytes_that_went_in() {
        let messages: &[u8] = &[3, 0, 0x90, 60, 100];

        let frame = Frame {
            stream: StreamId::new(7),
            mine: true,
            seq: 1,
            messages,
        };

        let bytes = musli::descriptive::to_vec(&frame).expect("a frame encodes");
        let back: Frame<'_> = musli::descriptive::from_slice(&bytes).expect("a frame decodes");

        assert_eq!(back.stream, frame.stream);
        assert_eq!(back.mine, frame.mine);
        assert_eq!(back.seq, frame.seq);
        assert_eq!(back.messages, messages);

        // The other two that carry one, for the same reason: a device's run and
        // what a driver tells it are the same shape and the same trap.
        let says = Says {
            device: DeviceId::new(2),
            seq: 4,
            messages,
        };

        let bytes = musli::descriptive::to_vec(&says).expect("it encodes");
        let back: Says<'_> = musli::descriptive::from_slice(&bytes).expect("it decodes");
        assert_eq!(back.messages, messages);

        let tells = Tells {
            device: DeviceId::new(2),
            seq: 4,
            messages,
        };

        let bytes = musli::descriptive::to_vec(&tells).expect("it encodes");
        let back: Tells<'_> = musli::descriptive::from_slice(&bytes).expect("it decodes");
        assert_eq!(back.messages, messages);
    }

    /// A version round-trips through what a person reads and types, which is
    /// what a refusal has to be able to print.
    #[test]
    fn a_version_reads_back_as_itself() {
        assert_eq!("1.4".parse(), Ok(Version { major: 1, minor: 4 }));
        assert_eq!(VERSION.to_string().parse(), Ok(VERSION));

        for text in ["", "1", "1.", ".4", "1.4.2", "x.4", "1.x"] {
            assert_eq!(text.parse::<Version>(), Err(ParseVersionError), "{text}");
        }
    }
}
