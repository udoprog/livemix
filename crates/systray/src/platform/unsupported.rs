//! The backend for platforms which have no tray implementation yet.
//!
//! Returning `Ok` rather than an error is deliberate: there is nothing wrong
//! here to report, and a warning on every start of a platform nobody has written
//! a backend for is noise rather than news.

use anyhow::Result;
use tokio::sync::watch;

use crate::Tray;
use crate::status::Status;

pub(crate) async fn run(_: &Tray, _: &mut watch::Receiver<Status>) -> Result<()> {
    tracing::debug!("No systray backend for this platform");
    Ok(())
}
