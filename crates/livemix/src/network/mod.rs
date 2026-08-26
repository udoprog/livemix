//! What livemix reads from the network, and writes to it.
//!
//! **A component the mixer reads from, not a backend the mixer runs inside.**
//! It owns the connections, the buffering and the data modes; it knows what a
//! block and a sequence are and nothing about what a fader means. The seam it
//! meets the mixer at is the one that already exists — a remote port is a
//! `Delivery` like any other, and a remote destination is somewhere to publish
//! to — and `crate::audio::platform` is where that seam is documented at length.
//!
//! **The mixer must not learn the word "peer".** If it does, the seam is in the
//! wrong place, and `audio::control`'s reconciliation pass is the precedent for
//! moving it: what a link *is* belongs on the control plane, and what a cycle
//! sees is a port.
//!
//! # What crosses the thread boundary
//!
//! I/O is the network's and a cycle may not do any, so the two meet at a
//! lock-free handover per port, provisioned on the control plane exactly as
//! every other buffer on that path is. [`messages`] is that handover.

// Nothing outside this module reaches for the handover yet: what would is the
// item that puts frames on the socket, which is the next one. Landed ahead of it
// because it is the piece the whole engine stands on and the one worth having
// wrong-proof on its own — which it is, in its own tests, including across a
// real thread.
#[allow(unused_imports, reason = "reached once a link carries a port")]
pub(crate) use self::messages::{MAX_MESSAGE, Messages, Receiver, Sender};

#[allow(dead_code, reason = "reached once a link carries a port")]
mod messages;

// What a run of signal is numbered by, and what a gap in the numbering means.
#[allow(dead_code, reason = "reached once a link carries a port")]
mod stream;

#[allow(unused_imports, reason = "reached once a link carries a port")]
pub(crate) use self::stream::{Arriving, LinkId, Sending, Stream};

// The table of what a link is carrying, and the handover each stream is read
// through.
//
// Opening a stream is what nothing calls yet: *deciding* one exists is offering,
// which is the item after this. What is here is what an offer fills in, and it
// is tested on its own — a run put in one side comes out the other, which is the
// half a socket cannot fix.
#[allow(dead_code, reason = "opened once a link offers something")]
mod engine;
pub(crate) use self::engine::Engine;

// What a peer offers, as something the patchbay can see. The design argument for
// it being *that* rather than a strip is in the module itself.
#[allow(dead_code, reason = "published once a link offers something")]
mod remote;
