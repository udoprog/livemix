use std::error::Error;
use std::fmt::Write;
use std::net::SocketAddr;
use std::panic::{self, AssertUnwindSafe};
use std::pin::pin;
use std::process::{ExitStatus, Stdio};

use anyhow::{Context, Result, anyhow, bail, ensure};
use futures_util::FutureExt;
use serde_json::Value;
use thirtyfour::prelude::*;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;
use tokio::process::{Child, ChildStderr, ChildStdout, Command};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{self, Duration};

pub mod prelude {
    pub use anyhow::{Context, Result, anyhow, bail, ensure};
    pub use thirtyfour::prelude::*;
}

/// Run the given closure inside of the end to end test environment.
pub async fn run(f: impl AsyncFnOnce(&mut TestDriver, &mut Session) -> Result<()>) -> Result<()> {
    _ = tracing_subscriber::fmt::try_init();

    let mut buf_stdout = String::new();
    let mut buf_stderr = String::new();
    let mut geckodriver = GeckoDriver::new(&mut buf_stdout).await?;

    tracing::info!("Geckodriver address: {:?}", geckodriver.address);

    let (driver, mut session) = Session::new(geckodriver.address).await?;
    let mut driver = TestDriver {
        inner: driver,
        wait_timeout: Duration::from_secs(1),
    };

    let mut timeout = pin!(time::sleep(Duration::from_secs(10)));

    let result = {
        let task = AssertUnwindSafe(f(&mut driver, &mut session)).catch_unwind();

        let mut task = pin!(task);

        loop {
            tokio::select! {
                _ = timeout.as_mut() => {
                    break Err("test timed out");
                }
                result = task.as_mut() => {
                    break Ok(result);
                }
                result = geckodriver.io(&mut buf_stdout, &mut buf_stderr) => {
                    let (a, b) = result?;

                    if a == 0 && b == 0 {
                        break Err("geckodriver output ended");
                    }

                    if !buf_stdout.is_empty() {
                        tracing::info!("geckodriver stdout: {}", buf_stdout.trim());
                    }

                    if !buf_stderr.is_empty() {
                        tracing::warn!("geckodriver stderr: {}", buf_stderr.trim());
                    }
                }
            }
        }
    };

    let TestDriver { inner: driver, .. } = driver;

    let driver_result = driver.quit().await;
    let session_result = session.quit().await;

    geckodriver.kill().await?;
    _ = geckodriver.wait().await?;

    let panic_result = match result {
        Ok(result) => result,
        Err(error) => bail!(error),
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

macro_rules! common {
    () => {
        /// Find the text contents of all nodes match the given [`By`].
        #[inline]
        pub async fn find_all_texts(&self, by: impl IntoBy) -> Result<Vec<String>> {
            let mut texts = Vec::new();

            for item in self.find_all(by.into_by()).await? {
                texts.push(item.text().await?);
            }

            Ok(texts)
        }

        /// Find an element by text.
        #[inline]
        pub async fn find_one_by_text(&self, text: &str) -> Result<TestElement> {
            self.find_one_by(By::XPath(&format!("//*[text()='{text}']")))
                .await
        }

        /// Find an element by xpath.
        #[inline]
        pub async fn find_one_by_xpath(&self, xpath: &str) -> Result<TestElement> {
            self.find_one_by(By::XPath(xpath)).await
        }

        /// Find an element by css.
        pub async fn find_one_by(&self, by: impl IntoBy) -> Result<TestElement> {
            let by = by.into_by();

            tracing::info!(?by, "Finding one element");

            let items = self.find_all(by.clone()).await?;

            ensure!(
                items.len() == 1,
                "Expected exactly one by {by}, but got {}",
                items.len()
            );

            let Some(item) = items.into_iter().next() else {
                bail!("Missing element by {by}")
            };

            Ok(item)
        }

        /// Find all elements matching `by`.
        pub async fn find_all(&self, by: impl Into<By>) -> Result<Vec<TestElement>> {
            let by = by.into();
            tracing::info!(?by, "Finding all elements");

            let task = self.inner.find_all(by.clone());
            let timeout = time::sleep(self.wait_timeout);

            tokio::select! {
                _ = timeout => {
                    Err(anyhow!("find_elements({by:?}) timed out after {:?}", self.wait_timeout))
                }
                result = task => {
                    Ok(result?.into_iter().map(|inner| TestElement { inner, wait_timeout: self.wait_timeout }).collect::<Vec<_>>())
                }
            }
        }
    }
}

/// A wrapped WebElement.
pub struct TestElement {
    inner: WebElement,
    wait_timeout: Duration,
}

impl TestElement {
    /// Click the element.
    pub async fn click(&self) -> Result<()> {
        tracing::info!("Clicking element");
        self.inner.click().await?;
        Ok(())
    }

    /// Get the text contents for this element.
    pub async fn text(&self) -> Result<String> {
        tracing::info!("Getting element text");
        Ok(self.inner.text().await?)
    }

    /// Clear the element contents.
    pub async fn clear(&self) -> Result<()> {
        tracing::info!("Clearing element text");
        self.inner.clear().await?;
        Ok(())
    }

    /// Send the specified input targeting the element.
    pub async fn send_keys(&self, keys: &str) -> Result<()> {
        tracing::info!(?keys, "Sending keys to element");
        self.inner.send_keys(keys).await?;
        Ok(())
    }

    common!();
}

/// Wrapper for `WebDriver` which adds convenience methods for testing.
pub struct TestDriver {
    inner: WebDriver,
    wait_timeout: Duration,
}

impl TestDriver {
    /// Wait for the custom event to be ready.
    ///
    /// These events are specific to livemix, and are emitted explicitly by
    /// livemix to support these tests.
    ///
    /// This will timeout after a configured timeout.
    pub async fn wait_page(&self, page: &str) -> Result<()> {
        tracing::info!(page, "Waiting");

        self.run_function("window.e2e.wait_page", vec![Value::from(page)])
            .await
    }

    /// Wait for a response of the given type to be triggered.
    ///
    /// These events are specific to livemix, and are emitted explicitly by
    /// livemix to support these tests.
    ///
    /// This will timeout after a configured timeout.
    pub async fn wait_trigger(&self, response: &str) -> Result<()> {
        tracing::info!(response, "Waiting");

        self.run_function("window.e2e.wait_trigger", vec![Value::from(response)])
            .await
    }

    async fn run_function(&self, what: &str, args: Vec<Value>) -> Result<()> {
        let script = format!("{what}(...arguments)");
        let task = self.inner.execute_async(&script, args.clone());
        let timeout = time::sleep(self.wait_timeout);

        tokio::select! {
            _ = timeout => {
                Err(anyhow!("{what}({args:?}) timed out after {:?}", self.wait_timeout))
            }
            result = task => {
                result?;
                Ok(())
            }
        }
    }

    /// Navigate to the given page.
    pub async fn navigate_to(&self, id: &str, name: &str) -> Result<()> {
        let items = self.find_all(By::Css(".nav-item")).await?;

        let item = 'item: {
            for item in items {
                if item.text().await? == name {
                    break 'item item;
                }
            }

            bail!("Missing navigation for name `{name}`")
        };

        item.click().await?;
        self.wait_page(id).await?;
        Ok(())
    }

    common!();
}

/// A handle to a livemix server running without an audio backend.
pub struct Session {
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

        let headless = if let Some(headless) = std::env::var_os("E2E_HEADLESS") {
            headless != "0" && headless != "false"
        } else {
            true
        };

        if headless {
            caps.add_firefox_arg("--headless")?;
        }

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
    stderr: BufReader<ChildStderr>,
    address: SocketAddr,
}

impl GeckoDriver {
    async fn new(buf: &mut String) -> Result<Self> {
        let mut process = Command::new(GECKODRIVER)
            .args(["--port", "0"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null())
            .spawn()
            .with_context(|| anyhow!("Failed to spawn {GECKODRIVER}"))?;

        let mut stdout = BufReader::new(process.stdout.take().context("missing stdout")?);
        let stderr = BufReader::new(process.stderr.take().context("missing stderr")?);

        stdout.read_line(buf).await?;

        let Some(n) = buf.find("Listening on ") else {
            bail!("Failed to receive address from {GECKODRIVER}");
        };

        let address = str::parse::<SocketAddr>(buf[n..]["Listening on ".len()..].trim())?;

        Ok(Self {
            process,
            stdout,
            stderr,
            address,
        })
    }

    #[inline]
    async fn io(&mut self, stdout: &mut String, stderr: &mut String) -> Result<(usize, usize)> {
        stdout.clear();
        stderr.clear();

        tokio::select! {
            n = self.stdout.read_line(stdout) => {
                let n = n?;
                Ok((n, 0))
            }
            n = self.stderr.read_line(stderr) => {
                let n = n?;
                Ok((0, n))
            }
        }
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

pub trait IntoBy {
    fn into_by(self) -> By;
}

impl IntoBy for &str {
    #[inline]
    fn into_by(self) -> By {
        By::Css(self)
    }
}

impl IntoBy for By {
    #[inline]
    fn into_by(self) -> By {
        self
    }
}
