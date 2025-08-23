use anyhow::{Context, Result, anyhow};
use clap::Parser;
use livemix::Application;
use tokio::net::TcpListener;

#[derive(Parser)]
struct Args {
    #[clap(long, default_value = "localhost:8140")]
    bind: String,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::try_init().map_err(anyhow::Error::msg)?;

    let args = Args::try_parse()?;

    let bind = &args.bind;

    let listener = TcpListener::bind(bind)
        .await
        .with_context(|| anyhow!("Binding {bind}"))?;

    let app = Application::new(listener).with_config_path("livemix.json");
    app.run().await?;
    Ok(())
}
