//! A target with nowhere to install to.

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
