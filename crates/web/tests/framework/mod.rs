use std::error::Error;
use std::fmt::Write;
use std::net::SocketAddr;
use std::ops::{Deref, DerefMut};
use std::panic::{self, AssertUnwindSafe};
use std::pin::pin;
use std::process::{ExitStatus, Stdio};

use anyhow::{Context, Result, anyhow, bail};
use futures_util::FutureExt;
use serde_json::Value;
use thirtyfour::prelude::*;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Run the given closure inside of the end to end test environment.
pub(crate) async fn run(
    f: impl AsyncFnOnce(&mut TestDriver, &mut Session) -> Result<()>,
) -> Result<()> {
    _ = tracing_subscriber::fmt::try_init();

    let mut buf = String::new();
    let mut geckodriver = GeckoDriver::new(&mut buf).await?;

    tracing::info!("Geckodriver address: {:?}", geckodriver.address);

    let (driver, mut session) = Session::new(geckodriver.address).await?;
    let mut driver = TestDriver(driver);

    let result = {
        let task = AssertUnwindSafe(f(&mut driver, &mut session)).catch_unwind();

        let mut task = pin!(task);

        loop {
            tokio::select! {
                result = task.as_mut() => {
                    break Some(result);
                }
                result = geckodriver.line(&mut buf) => {
                    let n = result?;

                    if n == 0 {
                        tracing::warn!("geckodriver output ended");
                        break None;
                    }

                    tracing::info!("geckodriver: {}", buf.trim());
                }
            }
        }
    };

    let TestDriver(driver) = driver;

    let driver_result = driver.quit().await;
    let session_result = session.quit().await;

    geckodriver.kill().await?;
    let status = geckodriver.wait().await?;

    let Some(panic_result) = result else {
        bail!("geckodriver exited unexpectedly: {status}");
    };

    let result = match panic_result {
        Ok(result) => result,
        Err(error) => panic::resume_unwind(error),
    };

    let mut errors = String::new();

    if let Err(error) = result {
        writeln!(errors, "Test error: {error}")?;

        let mut source = error.source();

        while let Some(e) = source.take() {
            writeln!(errors, "  Caused by: {e}")?;
            source = e.source();
        }
    }

    if let Err(error) = driver_result {
        writeln!(errors, "Driver error: {error}")?;

        let mut source = error.source();

        while let Some(e) = source.take() {
            writeln!(errors, "  Caused by: {e}")?;
            source = e.source();
        }
    }

    if let Err(error) = session_result {
        writeln!(errors, "Session error: {error}")?;

        let mut source = error.source();

        while let Some(e) = source.take() {
            writeln!(errors, "  Caused by: {e}")?;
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
    async fn new(address: SocketAddr) -> Result<(WebDriver, Self)> {
        let (tx, rx) = oneshot::channel::<()>();

        let listener = TcpListener::bind("127.0.0.1:0").await?;

        let port = listener.local_addr()?.port();

        let app = livemix::Application::new(listener)
            .without_audio()
            .with_shutdown(rx);

        let app = tokio::spawn(async move { app.run().await });

        let mut caps = DesiredCapabilities::firefox();
        caps.add_firefox_arg("--headless")?;

        let driver = WebDriver::new(&format!("http://{address}"), caps).await?;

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

const GECKODRIVER: &str = "geckodriver";

struct GeckoDriver {
    process: Child,
    stdout: BufReader<ChildStdout>,
    address: SocketAddr,
}

impl GeckoDriver {
    async fn new(buf: &mut String) -> Result<Self> {
        let mut process = Command::new(GECKODRIVER)
            .args(["--port", "0"])
            .stdout(Stdio::piped())
            .stdin(Stdio::null())
            .spawn()
            .with_context(|| anyhow!("Failed to spawn {GECKODRIVER}"))?;

        let mut stdout = BufReader::new(process.stdout.take().context("missing stdout")?);

        stdout.read_line(buf).await?;

        let Some(n) = buf.find("Listening on ") else {
            bail!("Failed to receive address from {GECKODRIVER}");
        };

        let address = str::parse::<SocketAddr>(buf[n..]["Listening on ".len()..].trim())?;

        Ok(Self {
            process,
            stdout,
            address,
        })
    }

    #[inline]
    async fn line(&mut self, buf: &mut String) -> Result<usize> {
        let n = self.stdout.read_line(buf).await?;
        Ok(n)
    }

    #[inline]
    async fn kill(&mut self) -> Result<()> {
        self.process.kill().await?;
        Ok(())
    }

    #[inline]
    async fn wait(&mut self) -> Result<ExitStatus> {
        Ok(self.process.wait().await?)
    }
}
