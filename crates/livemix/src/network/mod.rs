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
pub(crate) use self::messages::{MAX_MESSAGE, Messages, Receiver, Sender, messages};

#[allow(dead_code, reason = "reached once a link carries a port")]
mod messages;

// What a run of signal is numbered by, and what a gap in the numbering means.
#[allow(dead_code, reason = "reached once a link carries a port")]
mod stream;

#[allow(unused_imports, reason = "reached once a link carries a port")]
pub(crate) use self::stream::{Arriving, LinkId, Offered, Sending, Stream};

// The table of what a link is carrying, and the handover each stream is read
// through.
//
// Opening a stream is what nothing calls yet: *deciding* one exists is offering,
// which is the item after this. What is here is what an offer fills in, and it
// is tested on its own — a run put in one side comes out the other, which is the
// half a socket cannot fix.
#[allow(dead_code, reason = "opened once a link offers something")]
mod engine;
pub(crate) use self::engine::{Engine, Runs};

// What a peer offers, as something the patchbay can see. The design argument for
// it being *that* rather than a strip is in the module itself.
#[allow(dead_code, reason = "published once a link offers something")]
pub(crate) mod remote;
// The one thing outside this module that has to ask: a rule matches a port in
// the patchbay, and whether the answer is the daemon's to wire or a link's to
// feed is this question and nothing else. `cfg` rather than `allow` for the
// reason `Feed` is — a build with a graph in it that stopped asking this would
// be a build that had stopped wiring peers, and should say so.
#[cfg(unix)]
pub(crate) use self::remote::is_remote;
// Reached by the tests that decide what a rule naming a peer means, which stand
// in the backend that acts on the answer.
#[cfg(all(test, unix))]
pub(crate) use self::remote::{Shown, Whose, port_of, publish};

// One cycle's worth of one stream, as a datagram: the fast path's own shape.
// Nothing sends one yet — the socket that binds and the negotiation that
// authorises are the items after this — and it is landed on its own because it
// is the piece the whole mode rests on and the one worth having wrong-proof
// before anything can be fed to it.
#[allow(dead_code, reason = "sent once a link agrees to the fast path")]
mod datagram;

// A source of nonsense that is the same nonsense every time, for the two places
// livemix reads bytes it did not write.
#[cfg(test)]
pub(crate) mod seeded;

// Holding a run back so a later one can be waited for, which is what a path
// that can reorder needs and what one that cannot has no use for.
mod jitter;

// The socket they arrive on, and the one they leave from.
#[allow(dead_code, reason = "sent once a link agrees to the fast path")]
mod fast;
pub(crate) use self::fast::{BEAT, Sending as FastSending, WINDOW, bind, receive};

// Keeping that socket in step with the setting it is opened from, which is a
// task rather than a line in `set_config` because binding is asynchronous and
// the setting is written under a lock.
mod taking;
pub(crate) use self::taking::{Offer, take};

// The seam: a stream arriving from a link, as the cycle sees it.
#[allow(dead_code, reason = "read once a link is wired to a port")]
mod feed;
// Read by the graph's transport and by nothing else: an endpoint backend has no
// port for a link to feed, which is the same division `Format::Midi` is under.
// A `cfg` rather than an `allow`, so that a build which *does* have a graph
// still says so if this ever stops being reached.
//
// And by the two-machine harness, on every platform: what crosses a link is not
// a fact about which graph this build has, and a test of it that only ran on one
// of them would be half a test.
#[cfg(any(unix, test))]
pub(crate) use self::feed::{Feed, Tap};
