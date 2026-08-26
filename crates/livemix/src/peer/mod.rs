//! Two livemix instances, joined.
//!
//! Two halves that never meet in the middle, because a link is symmetric and
//! only reconnection tells its ends apart:
//!
//! - [`serve`] is the socket another livemix arrives on, at `/peer`.
//! - [`link`] is going and knocking on one, for every peer somebody configured
//!   here.
//!
//! The protocol both speak is [`peer`], which is a crate of its own and shares
//! nothing with [`api`] but the machinery for defining one. The argument for
//! that is in its own docs, and the shortest form of it is that anything
//! reachable on `/ws` is reachable by a page in a browser, and this is not that.

mod link;
// Two mixers in one process, joined by a real socket: what tests the
// conversation rather than the pieces it is made of.
#[cfg(test)]
pub(crate) mod testing;
// What this machine offers a peer, which is one of its own ports per offer.
mod offering;
// What this machine hands to whoever is on a link, and what it takes back.
mod sharing;
// Reached by the fast path's own tests, which frame a message the way a device's
// run is framed; see `sharing::frame`.
pub(crate) use self::link::supervise;
#[cfg(test)]
pub(crate) use self::sharing::frame;

mod serve;
pub(crate) use self::serve::handler;

/// What to call this machine when nobody has said.
///
/// The host's name, which is what somebody looking at the other end's settings
/// page would call it anyway. Not an identity: nothing is keyed by it, and two
/// desks called `mixer` on one network is the ordinary case.
pub(crate) fn hostname() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "livemix".to_owned())
}

/// **The one place the two crates' identifiers meet.**
///
/// `peer` shares the machinery for defining a protocol with `api` and
/// deliberately not the protocol, so a machine has a number on the wire and a
/// number in shared state and they are converted here rather than anywhere the
/// two happen to be in scope. The same number either way; two names for it is
/// the price of the boundary, and the boundary is worth it.
#[inline]
pub(crate) fn machine(id: api::MachineId) -> peer::MachineId {
    peer::MachineId::new(id.get())
}

/// And the way back; see [`machine`].
#[inline]
pub(crate) fn machine_of(id: peer::MachineId) -> api::MachineId {
    api::MachineId::new(id.get())
}
