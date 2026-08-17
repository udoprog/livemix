//! The backend for platforms which have no tray implementation yet.
//!
//! Returning `Ok` rather than an error is deliberate: there is nothing wrong
//! here to report, and a warning on every start of a platform nobody has written
//! a backend for is noise rather than news.

use anyhow::Result;
use tokio::sync::watch;

use crate::status::Status;
use crate::{Control, Tray};

pub(crate) async fn run(
    _: &Tray,
    _: &mut watch::Receiver<Status>,
    _: &mut watch::Receiver<Vec<Control>>,
) -> Result<()> {
    tracing::debug!("No systray backend for this platform");
    Ok(())
}
