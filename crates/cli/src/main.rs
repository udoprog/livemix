//! The binary: read the arguments, stand up a runtime, hand over.
//!
//! Everything else is in the library beside this, so that the browser suite's
//! trick — a livemix started in-process, on a database in memory — is available
//! to this crate's own tests without going through a subprocess.

use anyhow::{Context, Result};
use clap::Parser;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let args = cli::Args::parse();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("Building the runtime")?;

    runtime.block_on(cli::run(args))
}
