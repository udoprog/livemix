//! The backend for platforms with no way to find out whether livemix is already
//! running.

use anyhow::Result;

use crate::Reload;

pub(crate) struct Primary;

pub(crate) async fn acquire(_: &str) -> Option<Primary> {
    tracing::debug!("No single-instance backend for this platform");
    Some(Primary)
}

pub(crate) async fn serve(_: Primary, _: String) -> Result<()> {
    Ok(())
}

pub(crate) async fn reload_services() -> Reload {
    Reload::NoBus
}
