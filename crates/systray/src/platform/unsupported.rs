//! The backend for platforms which have no tray implementation yet.

use anyhow::Result;
use tokio::sync::watch;

use crate::status::Status;
use crate::{Control, Tray};

pub(crate) async fn run(
    _: &Tray,
    _: &mut watch::Receiver<Status>,
    _: &mut watch::Receiver<Vec<Control>>,
    // There is nothing to take down, so there is nothing to be told to take it
    // down. See `Handle::stop`.
    _: &mut watch::Receiver<bool>,
) -> Result<()> {
    tracing::debug!("No systray backend for this platform");
    Ok(())
}
