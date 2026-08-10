//! The backend for platforms with no way to find out whether livemix is already
//! running.
//!
//! Answering "you are the only one" is not a guess, it is the only answer that
//! keeps the mixer working: the alternative is a platform where livemix refuses
//! to start because it cannot prove it should. What actually stops two mixers
//! here is the port bind, which is where it would have stopped them anyway.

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
