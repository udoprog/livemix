use std::mem;
use std::pin::pin;
use std::sync::Arc;

use anyhow::{Context, Result};
use async_fuse::Fuse;
use system::EventFd;
use tokio::net::TcpListener;
use tokio::signal::ctrl_c;
use tokio::time;

use crate::config;
use crate::{AudioBackend, GainSampler, Shared};

pub struct Application {
    listener: TcpListener,
    without_audio: bool,
}

impl Application {
    /// Construct a new application listening to the given socket.
    pub fn new(listener: TcpListener) -> Self {
        Self {
            listener,
            without_audio: false,
        }
    }

    /// Disable audio processing.
    #[inline]
    pub fn without_audio(mut self) -> Self {
        self.without_audio = true;
        self
    }

    pub async fn run(self) -> Result<()> {
        let (sampling_sender_send, sampling_sender_recv) = tokio::sync::mpsc::channel(4);
        let (sampling_return_send, sampling_return_recv) = std::sync::mpsc::channel();

        let mut config = config::from_config().context("loading configuration from file")?;
        let shared = Shared::from_config(&config).context("setting up shared state from config")?;

        let mut serve = pin!(crate::web::serve(shared.clone(), self.listener));

        let audio_notify = Arc::new(EventFd::new(0)?);
        audio_notify.set_nonblocking()?;

        let audio_shutdown = Arc::new(EventFd::new(0)?);
        audio_shutdown.set_nonblocking()?;
        let audio_client = shared.event_fd_client(audio_notify.clone());

        #[cfg(feature = "spawn-blocking")]
        macro_rules! audio_backend {
            () => {{
                let audio = tokio::task::spawn_blocking({
                    let audio_shutdown = audio_shutdown.clone();

                    move || {
                        let mut audio_backend = AudioBackend::new(
                            &audio_shutdown,
                            &audio_notify,
                            &audio_client,
                            sampling_return_recv,
                            sampling_sender_send,
                        )?;

                        audio_backend.run()?;
                        Ok::<_, anyhow::Error>(())
                    }
                });

                async move {
                    audio.await.context("audio backend panicked")??;
                    Ok::<_, anyhow::Error>(())
                }
            }};
        }

        #[cfg(not(feature = "spawn-blocking"))]
        macro_rules! audio_backend {
            () => {{
                async {
                    let mut audio_backend = AudioBackend::new_async(
                        &audio_shutdown,
                        &audio_notify,
                        &audio_client,
                        sampling_return_recv,
                        sampling_sender_send,
                    )?;

                    audio_backend.run_async().await
                }
            }};
        }

        let mut audio = pin!(Fuse::empty());

        if !self.without_audio {
            audio.set(Fuse::new(audio_backend!()));
        }

        let client = shared.notify_client();

        let mut timer = pin!(Fuse::empty());
        let mut shutdown = pin!(ctrl_c());
        let mut audio_is_running = true;
        let mut saving = pin!(Fuse::empty());
        let mut save_again = false;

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
                    timer.as_mut().set(Fuse::new(time::sleep(time::Duration::from_secs(5))));
                }
                _ = timer.as_mut() => {
                    if !saving.is_empty() {
                        save_again = true;
                        continue;
                    }

                    if let Some(file) = config.serialize() {
                        saving.set(Fuse::new(tokio::task::spawn_blocking(move || {
                            if let Err(error) = file.save() {
                                tracing::error!("Failed to save configuration: {error}");
                            }
                        })));
                    }
                }
                _ = saving.as_mut() => {
                    tracing::info!("Configuration saved");

                    if mem::take(&mut save_again) {
                        timer.as_mut().set(Fuse::new(time::sleep(time::Duration::from_secs(0))));
                    }
                }
                _ = resampler.work() => {
                }
                result = serve.as_mut() => {
                    tracing::info!("Web frontend shut down");
                    result?;
                    break;
                },
                result = audio.as_mut() => {
                    tracing::info!("Audio backend shut down");
                    result?;
                    audio_is_running = false;
                    break;
                },
            }
        }

        if audio_is_running {
            tracing::info!("Waiting for audio backend to finish");
            audio_shutdown.write(1)?;
            audio.await.context("waiting for audio backend to finish")?;
        }

        if let Some(file) = config.serialize() {
            if let Err(error) = file.save() {
                tracing::error!("Failed to save configuration: {error}");
            }
        }

        tracing::info!("Shutting down");
        Ok(())
    }
}
