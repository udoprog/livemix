//! `livemix update`: replaces the running binary with the latest GitHub
//! release, through [`reinstallme::reinstall`].

use std::error::Error as _;
use std::io::Write;

use anyhow::{Result, anyhow};
use reinstallme::reinstall::{self, Check, Event, Update};

const REPO: &str = "udoprog/livemix";

/// Update the running livemix to the latest release, unless it is already up
/// to date or `force` is set.
pub(crate) fn update(force: bool) -> Result<()> {
    let update = Update::new("livemix", REPO, env!("CARGO_PKG_VERSION"))
        .force(force)
        .reporter(reinstall::Reporter::new(report));

    match update.check().map_err(message)? {
        Check::UpToDate { current, .. } => println!("livemix {current} is up to date"),
        Check::Available(pending) => {
            let (from, to) = (pending.current().to_owned(), pending.latest().to_owned());
            pending.install().map_err(message)?;
            println!("livemix updated from {from} to {to}");
        }
    }

    Ok(())
}

fn report(event: &Event<'_>) {
    let mut err = std::io::stderr().lock();

    _ = match *event {
        Event::Downloading { name, version, .. } => writeln!(err, "Downloading {name} {version}"),
        Event::DownloadProgress { done, total, .. } => {
            write!(err, "\r  {}", progress(done, total)).and_then(|()| err.flush())
        }
        Event::Downloaded { .. } => writeln!(err),
        Event::Extracting { name } => writeln!(err, "Extracting {name}"),
        Event::Replacing { exe } => writeln!(err, "Replacing {}", exe.display()),
        _ => Ok(()),
    };
}

fn progress(done: u64, total: Option<u64>) -> String {
    const MIB: f64 = 1024.0 * 1024.0;

    let mib = |bytes: u64| bytes as f64 / MIB;

    match total {
        Some(total) if total > 0 => {
            let percent = done.saturating_mul(100).checked_div(total).unwrap_or(0);
            format!("{:.1} / {:.1} MiB ({percent}%)", mib(done), mib(total))
        }
        _ => format!("{:.1} MiB", mib(done)),
    }
}

/// `error` with its sources, as one line.
fn message(error: reinstall::Error) -> anyhow::Error {
    let mut text = error.to_string();
    let mut source = error.source();

    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }

    anyhow!(text)
}

#[cfg(test)]
mod tests {
    use super::progress;

    #[test]
    fn progress_with_and_without_total() {
        assert_eq!(
            progress(512 * 1024, Some(2 * 1024 * 1024)),
            "0.5 / 2.0 MiB (25%)"
        );
        assert_eq!(progress(3 * 1024 * 1024, None), "3.0 MiB");
        assert_eq!(progress(10, Some(0)), "0.0 MiB");
    }
}
