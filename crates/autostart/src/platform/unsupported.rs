//! The backend for platforms which have no autostart mechanism wired up yet.

use anyhow::{Result, bail};

use crate::{Autostart, Status};

pub(crate) async fn status(_: &Autostart) -> Result<Status> {
    Ok(Status::default())
}

pub(crate) async fn set(_: &Autostart, _: bool) -> Result<()> {
    bail!("Autostart is not supported on this platform");
}
