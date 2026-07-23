use std::future::Pending;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;

use anyhow::{Context, Result};
use async_fuse::Fuse;
use system::EventFd;
use tokio::net::TcpListener;
use tokio::signal::ctrl_c;

use crate::{AudioBackend, Config, Db, GainSampler, Shared};

pub struct Application<F = Pending<()>> {
    config_path: Option<PathBuf>,
    listener: TcpListener,
    without_audio: bool,
    shutdown: F,
}

impl Application {
    /// Construct a new application listening to the given socket.
    #[inline]
    pub fn new(listener: TcpListener) -> Self {
        Self {
            config_path: None,
            listener,
            without_audio: false,
            shutdown: std::future::pending(),
        }
    }

    /// Set a configuration path.
    #[inline]
    pub fn with_config_path(mut self, config_path: impl AsRef<Path>) -> Self {
        self.config_path = Some(config_path.as_ref().to_owned());
        self
    }

    /// Disable audio processing.
    #[inline]
    pub fn without_audio(mut self) -> Self {
        self.without_audio = true;
        self
    }
}

impl<F> Application<F>
where
    F: Future,
{
    /// Modify the application with a custom shutdown future.
    ///
    /// Once the future is signaled, the application should shut down.
    ///
    /// By default, this future never completes.
    #[inline]
    pub fn with_shutdown<U>(self, shutdown: U) -> Application<U>
    where
        U: Future,
    {
        Application {
            config_path: self.config_path,
            listener: self.listener,
            without_audio: self.without_audio,
            shutdown,
        }
    }

    pub async fn run(self) -> Result<()> {
        let (sampling_sender_send, sampling_sender_recv) = tokio::sync::mpsc::channel(4);
        let (sampling_return_send, sampling_return_recv) = std::sync::mpsc::channel();

        let db = match &self.config_path {
            Some(path) => Some(Db::open(path).context("opening configuration database")?),
            None => None,
        };

        let config = match &db {
            Some(db) => db
                .load()
                .await
                .context("loading configuration from database")?,
            None => Config::new(),
        };

        let shared = Shared::from_config(&config).context("setting up shared state from config")?;

        // Persistence is incremental from here on (see `Db::apply`); the loaded
        // config is only needed to seed the shared state.
        drop(config);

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

        let mut ctrl_f = pin!(ctrl_c());
        let mut shutdown = pin!(self.shutdown);

        let mut resampler =
            GainSampler::new(shared.clone(), sampling_sender_recv, sampling_return_send);

        loop {
            tokio::select! {
                _ = ctrl_f.as_mut() => {
                    tracing::info!("Received Ctrl-C, shutting down");
                    break;
                }
                _ = shutdown.as_mut() => {
                    tracing::info!("Received shutdown signal, shutting down");
                    break;
                }
                () = client.notified() => {
                    match &db {
                        Some(db) => db.apply(&client).await.context("persisting configuration")?,
                        None => while client.next().is_some() {},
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
                    break;
                },
            }
        }

        if !audio.is_empty() {
            tracing::info!("Waiting for audio backend to finish");
            audio_shutdown.write(1)?;
            audio.await.context("waiting for audio backend to finish")?;
        }

        // Flush any events that arrived after the last notification.
        if let Some(db) = &db {
            if let Err(error) = db.apply(&client).await {
                tracing::error!("Failed to persist configuration: {error}");
            }
        }

        tracing::info!("Shutting down");
        Ok(())
    }
}
