use anyhow::{Context, Result};
use livemix::{AudioBackend, Shared};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::try_init().map_err(anyhow::Error::msg)?;

    let shared = Shared::from_config().context("loading config from file")?;

    let mut audio_backend = AudioBackend::new();

    let serve = livemix::web::serve(shared.clone());

    let audio_client = shared.client();
    let audio = audio_backend.run(&audio_client);

    tokio::select! {
        result = serve => {
            tracing::info!("Web frontend shut down");
            result?;
        },
        result = audio => {
            tracing::info!("Audio backend shut down");
            result?;
        },
    }

    tracing::info!("Shutting down");
    Ok(())
}
