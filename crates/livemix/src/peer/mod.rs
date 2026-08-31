//! Two livemix instances, joined.

mod link;
mod offering;
mod sharing;
#[cfg(test)]
pub(crate) mod testing;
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
