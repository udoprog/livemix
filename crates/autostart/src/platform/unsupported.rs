//! The backend for platforms which have no autostart mechanism wired up yet.
//!
//! Reporting `supported: false` rather than erroring is what keeps the toggle
//! out of the UI entirely: a switch that cannot move is worse than no switch.

use anyhow::{Result, bail};

use crate::{Autostart, Status};

pub(crate) async fn status(_: &Autostart) -> Result<Status> {
    Ok(Status::default())
}

pub(crate) async fn set(_: &Autostart, _: bool) -> Result<()> {
    bail!("Autostart is not supported on this platform");
}
