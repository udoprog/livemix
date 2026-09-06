//! What livemix reads from the network, and writes to it.

#[allow(unused_imports, reason = "reached once a link carries a port")]
pub(crate) use self::messages::{MAX_MESSAGE, Messages, Receiver, Sender, messages};

#[allow(dead_code, reason = "reached once a link carries a port")]
mod messages;

#[allow(dead_code, reason = "reached once a link carries a port")]
mod stream;

#[allow(unused_imports, reason = "reached once a link carries a port")]
pub(crate) use self::stream::{Arriving, LinkId, Offered, Sending, Stream};

#[allow(dead_code, reason = "opened once a link offers something")]
mod engine;
pub(crate) use self::engine::{Engine, Runs};

#[allow(dead_code, reason = "published once a link offers something")]
pub(crate) mod remote;
#[cfg(all(test, unix))]
pub(crate) use self::remote::{Shown, Whose, port_of, publish};
#[cfg(unix)]
pub(crate) use self::remote::{is_remote, is_synthetic};

#[allow(dead_code, reason = "sent once a link agrees to the fast path")]
mod datagram;

#[cfg(test)]
pub(crate) mod seeded;

mod jitter;

#[allow(dead_code, reason = "sent once a link agrees to the fast path")]
mod fast;
pub(crate) use self::fast::{BEAT, Sending as FastSending, WINDOW, bind, receive};

mod taking;
pub(crate) use self::taking::{Offer, take};

#[allow(dead_code, reason = "read once a link is wired to a port")]
mod feed;
#[cfg(any(unix, test))]
pub(crate) use self::feed::{Feed, Tap};
