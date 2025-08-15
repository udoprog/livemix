use std::pin::pin;

use anyhow::{Context, Result};
use livemix::{AudioBackend, Shared, model};
use tokio::{signal::ctrl_c, time};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::try_init().map_err(anyhow::Error::msg)?;

    let mut config = model::from_config().context("loading configuration from file")?;
    let shared = Shared::from_config(&config).context("setting up shared state from config")?;

    let mut serve = pin!(livemix::web::serve(shared.clone()));

    let audio_client = shared.client();

    let mut audio = tokio::spawn(async move {
        let mut audio_backend = AudioBackend::new();
        audio_backend.run(&audio_client).await?;
        Ok::<_, anyhow::Error>(())
    });

    let client = shared.client();

    let mut timer = pin!(time::sleep(time::Duration::from_secs(0)));
    let mut timer_active = false;
    let mut shutdown = pin!(ctrl_c());

    loop {
        tokio::select! {
            _ = shutdown.as_mut() => {
                tracing::info!("Received Ctrl-C, shutting down");
                break;
            }
            () = client.notified() => {
                config.update_from_shared(&client).context("updating and saving configuration")?;
                timer.as_mut().reset(time::Instant::now() + time::Duration::from_secs(5));
                timer_active = true;
            }
            _ = timer.as_mut(), if timer_active => {
                timer_active = false;

                tracing::info!("Timer notified");

                if let Some(file) = config.serialize() {
                    tokio::task::spawn_blocking(move || {
                        if let Err(error) = file.save() {
                            tracing::error!("Failed to save configuration: {error}");
                        }
                    });
                }
            }
            result = serve.as_mut() => {
                tracing::info!("Web frontend shut down");
                result?;
                break;
            },
            result = &mut audio => {
                tracing::info!("Audio backend shut down");
                result??;
                break;
            },
        }
    }

    if let Some(file) = config.serialize() {
        if let Err(error) = file.save() {
            tracing::error!("Failed to save configuration: {error}");
        }
    }

    tracing::info!("Shutting down");
    Ok(())
}
