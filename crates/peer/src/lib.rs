//! The wire between two livemix instances.
//!
//! # Why this is not in `api`
//!
//! It shares the machinery — `musli_web::api::define!`, the same socket, the
//! same encodings — and deliberately nothing else. The temptation to add a few
//! endpoints to [`api`] instead will come back every time this is touched, so
//! the argument is written down here rather than remembered:
//!
//! - **They answer to different readers.** `api` is shaped for a browser that
//!   redraws: coalesced state, broadcast events, a text encoding a socket can be
//!   read by hand in. This carries signal — streams, sequence numbers, a clock
//!   offset — and nothing on it is read by eye.
//! - **They version differently.** A browser is served by the build that talks
//!   to it, so `api` has never needed a version handshake and does not have one.
//!   Two livemix instances are two installs on two machines and are routinely
//!   not the same build, so this opens with an explicit exchange and refuses
//!   what it cannot speak. Bolting that onto `api` would be a handshake every
//!   browser pays for and none of them need.
//! - **They have different blast radii.** Anything reachable on `/ws` is
//!   reachable by a page in a browser. This is a machine-to-machine link with a
//!   credential on it, and the surface a browser can reach should not grow
//!   because two mixers were joined.
//!
//! # The link is symmetric
//!
//! A peer is configured on one side and the link is one link, not two. The side
//! that dialled and the side that answered have the same rights over it once it
//! is up, and only reconnection tells them apart: the dialling side retries, the
//! answering side waits. Which end typed the address is not a fact anything
//! below this point is allowed to read, or everything under it grows a direction
//! it does not have.
//!
//! # The greeting is frozen
//!
//! [`Hello`] and [`Greeting`] are the one part of this protocol that **cannot
//! change incompatibly, ever**, including across a major version. They are how
//! two builds discover that they disagree, so a build that could not read the
//! other's greeting could not read the explanation either — the link would fail
//! as a decode error somewhere in a socket rather than as "the far end speaks
//! 2.0", which is the one message that would have told somebody what to do.
//!
//! Adding a field to either is fine, since an older build skips what it has no
//! name for. Changing what one means is not.
//!
//! # What is here so far
//!
//! The greeting, which is the whole of what has to be agreed before anything
//! else can be said: what is spoken, and by whom.

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};
use musli_web::api;

/// What this build speaks.
///
/// **The protocol's own number, not livemix's.** A release version says what a
/// product is; this says what a socket can carry, and the two move for different
/// reasons — a release that changes nothing about the wire must not refuse a
/// link, and a wire that changed must refuse one whatever the release is called.
pub const VERSION: Version = Version { major: 1, minor: 0 };

/// Which version of this protocol a peer speaks.
///
/// Two numbers, and they are read differently, which is the whole of the
/// compatibility rule:
///
/// - **`major` must match.** A change here is one that makes a message mean
///   something else, and there is no reading of "nearly" that is safe when what
///   is being carried is somebody's audio.
/// - **`minor` may differ**, and the lower of the two is what the link speaks. A
///   change here only ever *adds*, so the older end is not asked for anything it
///   has never heard of, and the newer end holds back what the older one cannot
///   read.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub struct Version {
    pub major: u32,
    pub minor: u32,
}

impl Version {
    /// Whether a link can be spoken at all, and at which minor version.
    ///
    /// `None` is a refusal, and it is permanent: a version mismatch is not a
    /// thing that comes right by waiting, which is why [`Refusal`] tells it from
    /// a network that is merely out.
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
///
/// Both halves of what has to be agreed travel together on purpose. A handshake
/// that asked for the version and then the credential would be two round trips
/// to learn one thing — whether there is a link — and would leave a socket in a
/// state that is neither open nor closed while it waited.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Hello<'de> {
    /// What the caller speaks; see [`Version::agree`].
    pub version: Version,
    /// The far end's pre-shared key, as it was pasted into the settings of the
    /// end that dialled.
    ///
    /// **What this is and is not**: it stops the wrong mixer joining by accident
    /// and stops a stray process on the network feeding you signal. It does not
    /// protect a link crossing an untrusted network, and livemix must not imply
    /// that it does — it travels in the clear, because a box on a stage has no
    /// hostname and nothing to get a certificate for, and a design that required
    /// one would be a design people work around by not using it.
    pub key: &'de str,
    /// What to call this end, for the other end's benefit. A label rather than
    /// an identity: nothing is keyed by it, because two desks called `mixer` on
    /// one network is the ordinary case rather than a mistake.
    pub name: &'de str,
    /// What *is* an identity: this install, as every machine it has ever been
    /// joined to knows it.
    ///
    /// **Both ends need this and only one of them has a row.** A link is
    /// configured on one side, so the end that answered has no stored name for
    /// the end that dialled — and anything either end has to keep *against the
    /// far machine* has to be keyed by a name they both hold. A subscription is
    /// exactly that, and either end may be the one holding it.
    ///
    /// `None` from a build that predates it, and from a machine that has not
    /// generated one: such a machine can be joined and cannot be subscribed to,
    /// which is the honest answer rather than inventing a name for it here that
    /// would change on the next reconnection.
    #[musli(default)]
    pub machine: Option<MachineId>,
}

/// The answer, which is a link or the reason there is not one.
#[derive(Debug, Encode, Decode)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum Greeting<'de> {
    /// There is a link, and this is what it speaks.
    Welcome {
        /// The agreed version, which is the lower minor of the two. Answered
        /// rather than assumed so that the caller does not have to work out what
        /// the far end concluded and reach the same answer separately.
        version: Version,
        /// What the answering end calls itself.
        name: &'de str,
        /// And what it *is*; see [`Hello::machine`].
        #[musli(default)]
        machine: Option<MachineId>,
    },
    /// There is no link, and there is not going to be one on this socket.
    Refused(Refusal),
}

/// Why a greeting was refused.
///
/// **A refusal is not a failure to connect**, and the two must not be shown as
/// one thing: a link that cannot reach the far end because the network is out
/// will come back on its own and wants no attention, and one refused for either
/// of these will never come back and wants a person. A single "not connected"
/// makes the second look like the first for as long as somebody is willing to
/// wait.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum Refusal {
    /// The two builds do not speak the same protocol.
    ///
    /// Carries what the answering end speaks, so the person reading it is told
    /// which of the two to upgrade rather than only that they disagree.
    Version { speaks: Version },
    /// The key was wrong, or there was none to check against.
    ///
    /// Deliberately one answer for both. Telling "no key configured here" from
    /// "wrong key" would be this end reporting on its own configuration to
    /// whoever asked, and whoever asked is not yet anybody.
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
///
/// **Not the key and not the name.** The key is a credential and has no business
/// in a row or a log; the name is a label, and two desks called `mixer` on one
/// network is the ordinary case rather than a mistake. This is the thing either
/// end can *store something against*, which is what a subscription needs and
/// what neither of the other two can be.
///
/// A number of its own rather than `api`'s, for the reason everything else here
/// is: this crate shares the machinery for defining a protocol with `api` and
/// deliberately not the protocol. The two are converted where a link meets
/// livemix's own state, which is one place.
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
///
/// **Opaque, and the offering end allocates it.** What a stream *is* — which
/// port, going which way — is settled when it is offered; everything under that
/// carries this and nothing else, so the path that moves signal never has to
/// resolve a name. Two links between the same pair of machines have their own
/// numbering, since a stream only means anything on the socket it was offered
/// on.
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
    /// Which stream this belongs to.
    pub stream: StreamId,
    /// Whether that stream is one *this* end offered.
    ///
    /// **A stream identifier means nothing on its own.** Each end numbers the
    /// streams it offers from one, and both ends offer — so a run on "stream 3"
    /// could be on the one the sender offered or on the one the receiver did,
    /// and those are two different pipes carrying two different things. This is
    /// which, and it is read as *the sender's* answer: true means look in what
    /// they offered, false means look in what you did.
    ///
    /// **Not which end dialled.** That one stays forbidden below the greeting
    /// for the reason [`Carry`] gives; which end *offered* a stream is a fact
    /// about the stream, and it is one both ends already know without being
    /// told which of them typed an address.
    ///
    /// The alternative was one shared numbering, which needs the two ends to
    /// agree on who allocates what before either has heard the other — a round
    /// trip at every reconnection, to save a byte on a message that is only sent
    /// when there is signal to put in it.
    pub mine: bool,
    /// How many runs have been sent on this stream, counting from one.
    ///
    /// **Not a timestamp.** What a receiver does with a gap is decide, and what
    /// it cannot do is invent the missing messages — so this says *that*
    /// something was lost and how much, which is what a counter is for and what
    /// a clock is not: two machines' clocks disagree, and a link that tried to
    /// reason about when a message was sent would be reasoning about that
    /// disagreement instead.
    pub seq: u64,
    /// The messages, length-prefixed and back to back.
    ///
    /// **Bytes, said out loud.** Without this a slice of `u8` encodes as a
    /// *sequence* of numbers and decodes expecting bytes, which is a frame that
    /// never reads back — and one that fails at the far end, where nothing was
    /// looking. It also costs a tag per byte on a path whose whole purpose is
    /// that what crosses is what is already in the buffer.
    #[musli(bytes)]
    pub messages: &'de [u8],
}

/// Nothing to say back.
///
/// A carried run is answered so that the socket's own machinery has something to
/// close the exchange with, and the answer is deliberately empty: there is no
/// question in a frame. See [`Sent`] for what the answer is actually worth.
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
    /// Which stream carries it. Allocated by the end that offers, and meaningful
    /// only on this socket.
    pub stream: StreamId,
    /// What to call it where it arrives.
    ///
    /// The offering end's own word for what it is sending — a port's name, a
    /// device's — because that is what somebody on the far end would recognise.
    /// It is a label and not a name a rule matches: what a rule matches is the
    /// properties the far end publishes it under, which is that end's business.
    pub name: &'de str,
    /// Whether it carries a sequence of MIDI events rather than samples.
    ///
    /// A `bool` and not `api::Signal`, because this crate shares nothing with
    /// `api` but identifiers and because a wire has to be explicit about what it
    /// carries rather than borrowing another crate's default.
    pub midi: bool,
    /// The rate the samples on it are at, or zero for a stream carrying MIDI.
    ///
    /// **Said, because it cannot be assumed and must not be guessed.** Two
    /// machines run their graphs at whatever rate each was set to, and a block
    /// of forty-eight thousand played out at forty-four is the same audio a
    /// semitone flat and slowly falling behind. There is no resampler on this
    /// path, so an offer at a rate the far end is not running is one it
    /// **refuses** — which is a port that is not drawn, rather than a port that
    /// is drawn and goes quiet or wrong.
    ///
    /// A sequence has no rate, which is why this is zero rather than absent: a
    /// MIDI offer says nothing about rates because there is nothing to say.
    pub rate: u32,
    /// How many samples are in each block on it, or zero for MIDI.
    ///
    /// Said for the same reason the rate is, and used for a different one: it is
    /// what the far end sizes its handover by, and a block larger than one
    /// datagram is what sends that stream down the reliable path instead.
    pub frames: u32,
    /// Whether the offering end will *accept* a stream here rather than send
    /// one.
    ///
    /// **Both directions are offers**, which is what makes a link need no
    /// gesture of its own. A machine says what it sends and what it will take,
    /// the far end draws both as ports of a box in its patchbay, and wiring one
    /// is the same act as wiring an interface — a rule, a stored link, and the
    /// window that already exists for it. A "route to a peer" invented beside
    /// that would be a second way to say the one thing livemix already has a way
    /// to say.
    ///
    /// Read from the *offering* end's side, and turned around when it is drawn:
    /// something it accepts is somewhere to send to, so it arrives as an input.
    pub accepts: bool,
}

/// Everything this end is sending, restated whole.
///
/// **Whole rather than a change**, for the reason every restating message in
/// livemix is whole: what has to be true afterwards is that the far end's list
/// matches this one, and a stream of additions and removals is a list that
/// drifts the first time one is missed. A link that offers nothing sends an
/// empty one, which is how withdrawing the last route is said.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Offers<'de> {
    pub offers: Vec<Offer<'de>>,
}

/// One device this end is sharing.
///
/// **A device, not a stream.** What crosses for one of these keeps its identity:
/// the far end holds it in the same list its own devices are in and learns
/// mappings against it — which is the whole reason sharing exists beside wiring.
/// A wire carries the events and nothing about where they came from, and nothing
/// can be learned against a wire.
///
/// Only a control surface is ever one of these. An instrument crossing a link is
/// what a wire is for: its notes are a signal, and a signal has somewhere to
/// arrive already.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Advert<'de> {
    /// Which device it is, in the *sharing* machine's numbering.
    ///
    /// Its own stored row's identifier, so it survives a restart at that end and
    /// a subscription against it survives with it. Meaningful only together with
    /// [`MachineId`], which is why a subscription is keyed by the pair.
    pub device: DeviceId,
    /// What the sharing end calls it, which is what the far end draws. A label:
    /// what is keyed by is the pair above.
    pub name: &'de str,
    /// Whether it has anything to be told — motorised faders, lit buttons.
    ///
    /// `false` is a device nothing may drive, so a subscriber does not offer to
    /// take a claim on it. See [`Advertised`] for who holds one.
    pub feedback: bool,
    /// Which machine currently drives it, if any.
    ///
    /// **Exactly one subscriber may.** Two mixers with different mixes both
    /// feeding one motorised surface is not a rare edge — it is the monitor
    /// engineer's desk, which is the reason to want two subscribers at all — and
    /// the faders visibly fight. So it is a thing you hold and can see you hold,
    /// said here so that every subscriber draws the same answer.
    pub driven_by: Option<MachineId>,
}

/// Everything this end is sharing, restated whole.
///
/// Whole rather than a change, for the reason [`Offers`] is. **Live rather than
/// stored at the far end**: it goes out when a link comes up and again whenever
/// it moves, and a device that stops being shared simply stops being in it. What
/// is stored is the flag here and the subscription over there.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Advertised<'de> {
    pub devices: Vec<Advert<'de>>,
}

/// One device, in the numbering of the machine sharing it.
///
/// A number of its own rather than `api`'s, for the reason [`MachineId`] is.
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
///
/// **The subscriber's, and stored on the subscriber's side.** The sharing end
/// offers and forgets: it keeps no list of who wanted what, so a subscriber that
/// goes away takes its subscription with it and nothing has to be cleaned up
/// over there. What it keeps for the length of a link is this message.
///
/// Nothing is carried for a device nobody has asked for, which is what makes
/// sharing free on a machine whose devices nobody uses.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Subscribed {
    /// Which of the shared devices to send.
    pub devices: Vec<DeviceId>,
    /// Which of them this end is asking to *drive* as well as hear.
    ///
    /// A separate claim, because hearing a surface and moving its faders are
    /// different things to want and only one of them may be had at a time. A
    /// claim on a device somebody else already holds is refused by simply not
    /// appearing in the next [`Advertised`], which is the same way every other
    /// disagreement here is settled: the sharing end restates and both
    /// subscribers read the same answer.
    pub driving: Vec<DeviceId>,
}

/// A run of what one shared device said.
///
/// **Keyed by the device rather than by a stream**, which is the whole
/// difference between sharing and wiring: what arrives keeps the identity, so
/// the far end can hold it in the list its own devices are in and learn mappings
/// against it. A stream would carry the events and lose the one thing that makes
/// them a device.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Says<'de> {
    /// Which device, in the *sharing* machine's numbering; see [`Advert`].
    pub device: DeviceId,
    /// How many runs have been sent for this device, counting from one. Read
    /// exactly as [`Frame::seq`] is: it says *that* something was lost, which is
    /// what a counter is for and what a clock is not.
    pub seq: u64,
    /// The messages, length-prefixed and back to back, exactly as a frame's are.
    #[musli(bytes)]
    pub messages: &'de [u8],
}

/// A run of what one shared device is being *told*; see [`Says`].
///
/// A type of its own rather than the same one both ways, because an endpoint
/// binds one body type: what is here is exactly [`Says`] read in the other
/// direction, and the fields mean the same things.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Tells<'de> {
    /// Which device, still in the *sharing* machine's numbering: the machine
    /// driving it is naming something over there.
    pub device: DeviceId,
    pub seq: u64,
    #[musli(bytes)]
    pub messages: &'de [u8],
}

/// Where a machine takes datagrams, and what it will take them with.
///
/// **One exchange settles both directions.** Each end says where *it* can be
/// reached and hands over a token for the other to use, so a link that wants the
/// fast path both ways costs one round trip rather than two — and the end that
/// answers a websocket cannot ask a question of its own, which is what a second
/// exchange would need.
///
/// The host is not here and is not sent. Each end already knows where the other
/// is: one dialled an address and the other took a connection from one. An
/// address a machine states about *itself* is the one thing on a network most
/// likely to be wrong — behind a NAT, on a second interface, or simply stale.
/// Word that the end which answered has moved where it takes datagrams.
///
/// **It carries nothing, and that is deliberate.** What to do about it is to ask
/// [`Datagrams`] again, which settles the port and the token together the way it
/// always has. Carrying the new [`Fast`] here instead would work and would save
/// a round trip, at the cost of a second place that issues tokens — and a token
/// is issued on the socket that has already checked a key, which is a rule worth
/// having exactly one site for.
///
/// A move is rare and this is a message on an idle path, so the round trip costs
/// nothing anybody can hear.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq)]
#[musli(Text, name_all = "kebab-case")]
pub struct Moved;

#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq)]
#[musli(Text, name_all = "kebab-case")]
pub struct Fast {
    /// The port to send to, or `None` for an end that takes none.
    ///
    /// `None` is the ordinary answer: this mode is off until somebody turns it
    /// on, and it is turned on where datagrams are *received* — the end that has
    /// to bind a socket and open a firewall. A sender cannot ask for it to be
    /// on.
    pub port: Option<u16>,
    /// What to put in every datagram, so this end knows it was let in.
    ///
    /// Issued here because this is the socket that has already checked a key.
    /// Worth exactly what the key is worth and no more — it travels in the clear
    /// like everything else — and what it buys is that a stray process cannot
    /// feed a desk by guessing a port.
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
    ///
    /// A request rather than a broadcast for the reason [`Carry`] is one, and
    /// answered with nothing for the same reason: the far end has no opinion
    /// about what it is being sent.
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
    ///
    /// The one thing on this wire that travels *toward* the machine the hardware
    /// is plugged into: a motorised fader on a surface following a mix being made
    /// somewhere else. Carried on the same shape as [`Saying`], because it is the
    /// same thing in the other direction — a run of messages for one device.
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
    ///
    /// A request and no broadcast beside it, which is the one endpoint here that
    /// is genuinely asymmetric — and it is asymmetric because a *question* is:
    /// the answering end of a websocket can only broadcast, and a broadcast has
    /// nobody to answer it. So the dialling end asks, and one exchange settles
    /// both directions; see [`Fast`].
    pub type Datagrams;
    impl Endpoint for Datagrams {
        impl<'de> Request for Fast;
        type Response<'de> = Fast;
    }

    /// The end that *answered* has moved where it takes datagrams.
    ///
    /// **Appended last, and anything after it must be too.** Identifiers here
    /// are allocated in declaration order, so a message inserted above this one
    /// renumbers every one below it and two builds either side of the change
    /// would read each other's messages as the wrong kind entirely.
    ///
    /// This exists because [`Datagrams`] cannot be asked in this direction. A
    /// port is settled in one exchange as the link comes up, which was enough
    /// while it could not move; now that it can, the end that moved has to say
    /// so, and the answering end of a websocket has only broadcasts to say
    /// anything with. So it says *that* it moved and the dialling end asks again
    /// — the question is the one that already exists, and going back to it is
    /// what keeps a token being issued in exactly one place.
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
    ///
    /// Written the way the older build would have written it — without the field
    /// at all — and read by this one, which is exactly the case the freeze is
    /// about.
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
    ///
    /// This is the test that was missing, and what was missing with it was a
    /// link that could carry anything at all: without `#[musli(bytes)]` a slice
    /// of `u8` encodes as a *sequence of numbers* and decodes expecting bytes,
    /// so every frame failed to read at the far end — where nothing was looking,
    /// because a message that will not decode is dropped rather than answered.
    ///
    /// It survived the whole feature because nothing ever carried signal over a
    /// real socket: the pieces were tested by handing one end's output to the
    /// other end's input, and the browser suite runs without a cycle to produce
    /// any. Asserted here, on the type, so that the next field carrying a run
    /// cannot quietly acquire the same fault.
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
