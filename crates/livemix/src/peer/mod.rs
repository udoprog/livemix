//! Two livemix instances, joined.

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
pub(crate) fn hostname() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "livemix".to_owned())
}

/// **The one place the two crates' identifiers meet.**
#[inline]
pub(crate) fn machine(id: api::MachineId) -> peer::MachineId {
    peer::MachineId::new(id.get())
}

/// And the way back; see [`machine`].
#[inline]
pub(crate) fn machine_of(id: peer::MachineId) -> api::MachineId {
    api::MachineId::new(id.get())
}
