use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use clap::Parser;
use livemix::Application;
use tokio::net::TcpListener;

#[derive(Parser)]
struct Args {
    /// Address to bind to.
    #[clap(long, default_value = "localhost:8140")]
    bind: String,
    /// Custom path to database file.
    #[clap(long)]
    db: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::try_init().map_err(anyhow::Error::msg)?;

    let args = Args::try_parse()?;

    let bind = &args.bind;

    let listener = TcpListener::bind(bind)
        .await
        .with_context(|| anyhow!("Binding {bind}"))?;

    let dirs = directories_next::ProjectDirs::from("se", "tedro", "livemix")
        .ok_or_else(|| anyhow!("Failed to determine configuration directory"))?;

    let db = match args.db {
        Some(db) => db,
        None => dirs.config_dir().join("livemix.db"),
    };

    let app = Application::new(listener).with_config_path(&db);
    app.run().await?;
    Ok(())
}
