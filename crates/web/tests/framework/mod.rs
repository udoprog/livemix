use std::error::Error;
use std::fmt::Write;
use std::ops::{Deref, DerefMut};
use std::panic::{self, AssertUnwindSafe};

use anyhow::{Result, anyhow};
use futures_util::FutureExt;
use serde_json::Value;
use thirtyfour::prelude::*;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Run the given closure inside of the end to end test environment.
pub(crate) async fn run(
    f: impl AsyncFnOnce(&mut TestDriver, &mut Session) -> Result<()>,
) -> Result<()> {
    tracing_subscriber::fmt::try_init().map_err(|e| anyhow!(e))?;

    let (driver, mut session) = Session::new().await?;
    let mut driver = TestDriver(driver);

    let panic_result = AssertUnwindSafe(f(&mut driver, &mut session))
        .catch_unwind()
        .await;
    let TestDriver(driver) = driver;

    let driver_result = driver.quit().await;
    let session_result = session.quit().await;

    let result = match panic_result {
        Ok(result) => result,
        Err(error) => panic::resume_unwind(error),
    };

    let mut errors = String::new();

    if let Err(error) = result {
        write!(errors, "Test error: {error}\n")?;

        let mut source = error.source();

        while let Some(e) = source.take() {
            write!(errors, "  Caused by: {e}\n")?;
            source = e.source();
        }
    }

    if let Err(error) = driver_result {
        write!(errors, "Driver error: {error}\n")?;

        let mut source = error.source();

        while let Some(e) = source.take() {
            write!(errors, "  Caused by: {e}\n")?;
            source = e.source();
        }
    }

    if let Err(error) = session_result {
        write!(errors, "Session error: {error}\n")?;

        let mut source = error.source();

        while let Some(e) = source.take() {
            write!(errors, "  Caused by: {e}\n")?;
            source = e.source();
        }
    }

    if !errors.is_empty() {
        return Err(anyhow!("{errors}"));
    }

    Ok(())
}

/// Wrapper for `WebDriver` which adds convenience methods for testing.
pub(crate) struct TestDriver(WebDriver);

impl TestDriver {
    /// Wait for the custom event to be ready.
    ///
    /// These events are specific to livemix, and are emitted explicitly by
    /// livemix to support these tests.
    pub(crate) async fn wait_for_ready(&self, event: &str) -> Result<()> {
        self.0
            .execute_async(
                "window.wait.apply(null, arguments)",
                vec![Value::from(event)],
            )
            .await?;
        Ok(())
    }
}

impl Deref for TestDriver {
    type Target = WebDriver;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for TestDriver {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// A handle to a livemix server running without an audio backend.
pub(crate) struct Session {
    tx: oneshot::Sender<()>,
    app: JoinHandle<Result<()>>,
}

impl Session {
    /// Construct a new session.
    async fn new() -> Result<(WebDriver, Self)> {
        let (tx, rx) = oneshot::channel::<()>();

        let listener = TcpListener::bind("127.0.0.1:0").await?;

        let port = listener.local_addr()?.port();

        let app = livemix::Application::new(listener)
            .without_audio()
            .with_shutdown(rx);

        let app = tokio::spawn(async move { app.run().await });

        let mut caps = DesiredCapabilities::firefox();
        caps.add_firefox_arg("--headless")?;

        let driver = WebDriver::new("http://localhost:4444", caps).await?;

        driver.goto(format!("http://localhost:{port}")).await?;

        let session = Self { tx, app };

        Ok((driver, session))
    }

    /// Quite the session.
    async fn quit(self) -> Result<()> {
        let _ = self.tx.send(());
        self.app.await??;
        Ok(())
    }
}
