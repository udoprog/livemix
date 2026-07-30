//! The backend for a platform livemix has no scheduling story for yet.
//!
//! It refuses rather than pretending, and [`SUPPORTED`] says so up front so that
//! nothing offers a switch for it. The mixer runs exactly as it always has: this
//! is a nicety, and a platform without it is not a platform without a mixer.

use anyhow::Result;

use crate::Granted;

pub(crate) const SUPPORTED: bool = false;

/// There is no thread identifier to hand out, and nothing that would read one.
pub(crate) fn current() -> u32 {
    0
}

/// Asked for and not granted, which is the honest answer. Nothing should be
/// asking — [`SUPPORTED`] is false — but a mixer that reported success here would
/// have its status bar claim a priority it never had.
pub(crate) async fn promote(_: u32, _: u32) -> Granted {
    Granted::Denied
}

/// Nothing was ever raised, so there is nothing to put back. Success rather than
/// an error: this is a statement about the end state, and the end state is the
/// one asked for.
pub(crate) fn demote(_: u32) -> Result<()> {
    Ok(())
}
