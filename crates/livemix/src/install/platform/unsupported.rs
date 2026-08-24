//! A target with nowhere to install to.
//!
//! **Reported rather than refused.** `--install` on a machine with no desktop to
//! put livemix into is somebody asking for something that cannot be done here,
//! which is a sentence to read rather than an error to handle: the mixer runs
//! either way, and the command exits having changed nothing. `--uninstall` says
//! the same thing, and is not a failure for the same reason it is not one on a
//! machine where the files were already gone.

use anyhow::Result;

use crate::install::Report;

pub(crate) async fn install() -> Result<Report> {
    Ok(nothing())
}

pub(crate) async fn uninstall() -> Result<Report> {
    Ok(nothing())
}

/// No icon is installed, because nothing is.
pub(crate) fn installed_icon() -> Option<String> {
    None
}

fn nothing() -> Report {
    Report {
        paths: Vec::new(),
        notes: vec![String::from(
            "There is nowhere to install livemix to on this platform",
        )],
    }
}
