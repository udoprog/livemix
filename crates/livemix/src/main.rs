use anyhow::Result;
use livemix::AudioBackend;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::try_init().map_err(anyhow::Error::msg)?;

    let mut audio_backend = AudioBackend::new();

    audio_backend.run().await?;
    Ok(())
}
