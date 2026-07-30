use std::future::Pending;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use async_fuse::Fuse;
use system::EventFd;
use tokio::net::TcpListener;
use tokio::signal::ctrl_c;
use tokio::time;

use crate::{AudioBackend, Config, Db, GainSampler, Shared, SharedClient, SpectrumSampler};

/// How often the tray is told what the DSP is doing. The same rate a connected
/// websocket is told at, since the two are read side by side and a tray which
/// lagged the strip beside it would look like a fault of its own.
const SYSTRAY_INTERVAL: Duration = Duration::from_secs(1);

/// How long the audio backend gets to notice that it has been asked to stop.
///
/// Under the `spawn-blocking` feature it is a blocking task, which nothing here
/// can cancel: waiting for it is all there is, and waiting without a deadline is
/// the hang this bounds. Giving up on it is what lets `run` return, and only a
/// `run` that has returned can reach `blocking::shutdown`, which is what gives
/// the task a final deadline and then names it.
const AUDIO_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// How a run of the mixer ended.
///
/// Every way out of [`Application::run`] takes the same road — the audio backend
/// is stopped and the database flushed regardless — so this says only what should
/// happen once that road has been walked, and is answered by whoever owns the
/// process rather than here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// The mixer stopped and should stay stopped.
    Quit,
    /// The mixer stopped and should be started again from the executable on disk.
    Restart,
}

impl From<systray::Shutdown> for Exit {
    #[inline]
    fn from(shutdown: systray::Shutdown) -> Self {
        match shutdown {
            systray::Shutdown::Quit => Exit::Quit,
            systray::Shutdown::Restart => Exit::Restart,
        }
    }
}

pub struct Application<F = Pending<Exit>> {
    config_path: Option<PathBuf>,
    listener: TcpListener,
    without_audio: bool,
    systray: Option<systray::Handle>,
    autostart: Option<Arc<autostart::Autostart>>,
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
            systray: None,
            autostart: None,
            shutdown: std::future::pending(),
        }
    }

    /// Set a configuration path.
    #[inline]
    pub fn with_config_path(mut self, config_path: impl AsRef<Path>) -> Self {
        self.config_path = Some(config_path.as_ref().to_owned());
        self
    }

    /// Report what the DSP is doing to a system tray icon.
    #[inline]
    pub fn with_systray(mut self, systray: systray::Handle) -> Self {
        self.systray = Some(systray);
        self
    }

    /// Allow clients to install livemix so that it starts with the session.
    ///
    /// Takes a description of how to relaunch *this* server rather than working
    /// one out, since only the caller knows which of its arguments matter.
    /// Without one, clients are told autostart is not something this server can
    /// change.
    #[inline]
    pub fn with_autostart(mut self, autostart: autostart::Autostart) -> Self {
        self.autostart = Some(Arc::new(autostart));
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
    F: Future<Output = Exit>,
{
    /// Modify the application with a custom shutdown future.
    ///
    /// Once the future is signaled, the application should shut down, in the way
    /// the future resolved to.
    ///
    /// By default, this future never completes.
    #[inline]
    pub fn with_shutdown<U>(self, shutdown: U) -> Application<U>
    where
        U: Future<Output = Exit>,
    {
        Application {
            config_path: self.config_path,
            listener: self.listener,
            without_audio: self.without_audio,
            systray: self.systray,
            autostart: self.autostart,
            shutdown,
        }
    }

    pub async fn run(self) -> Result<Exit> {
        let systray = self.systray;
        let autostart = self.autostart;

        let db = match &self.config_path {
            Some(path) => {
                tracing::info!("Using database at {}", path.display());
                Some(Db::open(path).context("opening configuration database")?)
            }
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

        // The timing history from the last run, if there is one. A diagnostic
        // that started empty on every launch would be blind to exactly the fault
        // worth catching — a graph that stumbles once every twenty minutes.
        //
        // Every failure here is logged and stepped over rather than returned. A
        // cache that cannot be read is a cache to throw away: the format is
        // positional, so an older build's bytes will not decode against a
        // `TimingSample` that has since grown a field, and refusing to start the
        // mixer over that would be absurd.
        if let Some(db) = &db {
            match db.load_cache(api::ConfigField::Timings).await {
                Ok(Some(value)) => match value.as_blob() {
                    Some(bytes) => match api::TimingsHistoryEvent::from_storage(bytes) {
                        Ok(history) => shared
                            .shared()
                            .restore_timings_history(history.first, history.samples),
                        Err(error) => {
                            tracing::warn!("Discarding unreadable timing history: {error}");
                        }
                    },
                    None => tracing::warn!("Cached timing history was not a blob, discarding"),
                },
                Ok(None) => {}
                Err(error) => tracing::warn!("Failed to read cached timing history: {error}"),
            }
        }

        let mut serve = pin!(crate::web::serve(shared.clone(), autostart, self.listener));

        let audio_notify = Arc::new(EventFd::new(0)?);
        audio_notify.set_nonblocking()?;

        let audio_shutdown = Arc::new(EventFd::new(0)?);
        audio_shutdown.set_nonblocking()?;
        let audio_client = shared.event_fd_client(audio_notify.clone());

        #[cfg(feature = "spawn-blocking")]
        macro_rules! audio_backend {
            () => {{
                let audio = blocking::spawn("audio-backend", {
                    let audio_shutdown = audio_shutdown.clone();

                    move || {
                        let mut audio_backend =
                            AudioBackend::new(&audio_shutdown, &audio_notify, &audio_client)?;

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
                    let mut audio_backend =
                        AudioBackend::new_async(&audio_shutdown, &audio_notify, &audio_client)?;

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

        let mut resampler = GainSampler::new(shared.clone());
        let mut spectrum_sampler = SpectrumSampler::new(shared.clone());

        // Polled here rather than off the back of a websocket: the tray is what
        // is watching when nothing is connected, which is exactly when nothing
        // else is sampling the timings.
        let mut systray_tick = time::interval(SYSTRAY_INTERVAL);

        // What the caller is told this run ended as. Only the shutdown future can
        // ask for anything but a plain stop: a backend that fell over is not a
        // reason to put another one in its place.
        let exit;

        loop {
            tokio::select! {
                _ = ctrl_f.as_mut() => {
                    tracing::info!("Received Ctrl-C, shutting down");
                    exit = Exit::Quit;
                    break;
                }
                signalled = shutdown.as_mut() => {
                    tracing::info!("Received shutdown signal, shutting down");
                    exit = signalled;
                    break;
                }
                () = client.notified() => {
                    match &db {
                        Some(db) => db.apply(&client).await.context("persisting configuration")?,
                        None => {
                            while client.next().is_some() {}
                            client.take_state_dirty();
                        }
                    }
                }
                _ = resampler.work() => {
                }
                _ = spectrum_sampler.work() => {
                }
                _ = systray_tick.tick(), if systray.is_some() => {
                    if let Some(systray) = &systray {
                        systray.set_status(systray_status(&client));
                    }
                }
                result = serve.as_mut() => {
                    tracing::info!("Web frontend shut down");
                    result?;
                    exit = Exit::Quit;
                    break;
                },
                result = audio.as_mut() => {
                    tracing::info!("Audio backend shut down");
                    result?;
                    exit = Exit::Quit;
                    break;
                },
            }
        }

        if !audio.is_empty() {
            tracing::info!("Waiting for audio backend to finish");
            audio_shutdown.write(1)?;

            match time::timeout(AUDIO_SHUTDOWN_TIMEOUT, audio.as_mut()).await {
                Ok(result) => result.context("waiting for audio backend to finish")?,
                // Not an error to return: the rest of the shutdown, and the
                // database flush below it in particular, is worth more than a
                // backend which has stopped answering. The task is named, so
                // whatever it is still doing is reported when the runtime gives
                // up on it.
                Err(_) => tracing::error!(
                    "Audio backend did not finish within {AUDIO_SHUTDOWN_TIMEOUT:?}, leaving it behind"
                ),
            }
        }

        // Flush any events that arrived after the last notification.
        if let Some(db) = &db {
            if let Err(error) = db.apply(&client).await {
                tracing::error!("Failed to persist configuration: {error}");
            }

            // The history goes out with it, as one blob under one key. Written
            // here rather than as it accumulates, because a row rewritten once a
            // second for an hour is a hundred kilobytes of write amplification to
            // save a diagnostic — and a history lost to a crash is a history
            // lost, not a mixer that has forgotten a setting.
            let (first, samples) = client.shared().timings_history();
            let history = api::TimingsHistoryEvent { first, samples };

            match history.to_storage() {
                Ok(bytes) => {
                    if let Err(error) = db
                        .store_cache(api::ConfigField::Timings, api::ConfigValue::Blob(bytes))
                        .await
                    {
                        tracing::error!("Failed to persist timing history: {error}");
                    }
                }
                Err(error) => tracing::error!("Failed to encode timing history: {error}"),
            }
        }

        tracing::info!("Shutting down");
        Ok(exit)
    }
}

/// What the tray is told, read from the same cells the web UI's DSP dialog is
/// served from, so that the two never disagree about how a load should be read.
///
/// That extends to the glitch counters: `get_timings` hands them out relative to
/// the last clear, so pressing "reset counters" in a browser empties the tray's
/// count too. A tray still warning about faults the user has already read and
/// dismissed is one that has to be ignored in order to be used.
///
/// They are summed rather than listed, though: a tray answers whether anything
/// has gone wrong, and opening it answers what.
fn systray_status(client: &SharedClient) -> systray::Status {
    let shared = client.shared();
    let timings = shared.get_timings();

    // The buffer size the graph is running is worth reporting whether or not a
    // cycle has been timed against it yet, so it is built first and the load
    // from it — a load is a reading *about* this graph and cannot outlive one.
    let graph = systray::Graph::new(shared.graph_quantum(), shared.graph_rate());

    systray::Status {
        load: graph.and_then(|graph| systray::Load::new(graph, timings.count, timings.max)),
        graph,
        glitches: timings.health.total(),
    }
}
