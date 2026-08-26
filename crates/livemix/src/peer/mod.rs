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
// What this machine offers a peer, which is one of its own ports per offer.
mod offering;
pub(crate) use self::link::supervise;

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
