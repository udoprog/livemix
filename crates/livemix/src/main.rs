use std::{pin::pin, sync::Arc};

use anyhow::{Context, Result};
use livemix::{AudioBackend, GainSampler, Shared, model};
use system::EventFd;
use tokio::{signal::ctrl_c, time};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::try_init().map_err(anyhow::Error::msg)?;

    let (sampling_sender_send, sampling_sender_recv) = tokio::sync::mpsc::channel(4);
    let (sampling_return_send, sampling_return_recv) = std::sync::mpsc::channel();

    let mut config = model::from_config().context("loading configuration from file")?;
    let shared = Shared::from_config(&config).context("setting up shared state from config")?;

    let mut serve = pin!(livemix::web::serve(shared.clone()));

    let audio_notify = Arc::new(EventFd::new(0)?);
    audio_notify.set_nonblocking()?;
    let audio_shutdown = Arc::new(EventFd::new(0)?);
    audio_shutdown.set_nonblocking()?;
    let audio_client = shared.event_fd_client(audio_notify.clone());

    let mut audio = tokio::task::spawn_blocking({
        let audio_shutdown = audio_shutdown.clone();

        move || {
            let mut audio_backend = AudioBackend::new();
            audio_backend.run(
                &audio_shutdown,
                &audio_notify,
                &audio_client,
                sampling_return_recv,
                sampling_sender_send,
            )?;
            Ok::<_, anyhow::Error>(())
        }
    });

    let client = shared.notify_client();

    let mut timer = pin!(time::sleep(time::Duration::from_secs(5)));
    let mut timer_active = config.changed;
    let mut shutdown = pin!(ctrl_c());
    let mut audio_is_running = true;

    let mut resampler =
        GainSampler::new(shared.clone(), sampling_sender_recv, sampling_return_send);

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

                if let Some(file) = config.serialize() {
                    tokio::task::spawn_blocking(move || {
                        if let Err(error) = file.save() {
                            tracing::error!("Failed to save configuration: {error}");
                        }
                    });
                }
            }
            _ = resampler.work() => {
            }
            result = serve.as_mut() => {
                tracing::info!("Web frontend shut down");
                result?;
                break;
            },
            result = &mut audio => {
                tracing::info!("Audio backend shut down");
                result??;
                audio_is_running = false;
                break;
            },
        }
    }

    if audio_is_running {
        tracing::info!("Waiting for audio backend to finish");
        audio_shutdown.write(1)?;
        audio
            .await?
            .context("waiting for audio backend to finish")?;
    }

    if let Some(file) = config.serialize() {
        if let Err(error) = file.save() {
            tracing::error!("Failed to save configuration: {error}");
        }
    }

    tracing::info!("Shutting down");
    Ok(())
}
