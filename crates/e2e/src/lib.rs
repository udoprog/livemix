use std::error::Error;
use std::fmt::Write;
use std::net::SocketAddr;
use std::panic::{self, AssertUnwindSafe};
use std::pin::pin;
use std::process::{ExitStatus, Stdio};

use anyhow::{Context, Result, anyhow, bail, ensure};
use futures_util::FutureExt;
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

/// How often a pending observation is repeated.
///
/// Short enough that a settled page is not held up by the wait, long enough that
/// a page which is still moving is not asked hundreds of times about it.
const POLL_INTERVAL: Duration = Duration::from_millis(25);

macro_rules! common {
    () => {
        /// Repeat `condition` until it holds, or the wait timeout passes.
        ///
        /// Every look a test takes is a snapshot of a page that is still moving:
        /// a response may not have arrived, and Yew may not have rendered what
        /// did. The application used to announce when it was safe to look, which
        /// put test scaffolding in production code and answered a different
        /// question from the one being asked — *something* happened, rather than
        /// *this* is now true. Repeating the look until it agrees needs neither.
        pub async fn wait_until(
            &self,
            what: impl std::fmt::Display,
            mut condition: impl AsyncFnMut() -> Result<bool>,
        ) -> Result<()> {
            let deadline = time::Instant::now() + self.wait_timeout;

            loop {
                if condition().await? {
                    return Ok(());
                }

                if time::Instant::now() >= deadline {
                    bail!("Timed out after {:?} waiting for {what}", self.wait_timeout);
                }

                time::sleep(POLL_INTERVAL).await;
            }
        }

        /// Wait until the text of every node matching `by` reads `expected`.
        ///
        /// The assertion and the wait are the same act: what is waited for is
        /// exactly what is being asserted, so there is nothing left to go stale
        /// between the two.
        pub async fn wait_texts<const N: usize>(
            &self,
            by: impl IntoBy,
            expected: [&str; N],
        ) -> Result<()> {
            let by = by.into_by();

            tracing::info!(?by, ?expected, "Waiting for texts");

            self.wait_until(format_args!("{by} to read {expected:?}"), async || {
                Ok(self.find_all_texts(by.clone()).await? == expected)
            })
            .await
        }

        /// Wait until exactly `expected` nodes match `by`.
        ///
        /// The counting counterpart of `wait_texts`, for a row whose presence is
        /// the whole of what it says: a group a target is in is *marked*, not
        /// named, so there is no text to compare.
        pub async fn wait_count(&self, by: impl IntoBy, expected: usize) -> Result<()> {
            let by = by.into_by();

            tracing::info!(?by, expected, "Waiting for count");

            self.wait_until(format_args!("{by} to match {expected} nodes"), async || {
                Ok(self.find_all(by.clone()).await?.len() == expected)
            })
            .await
        }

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

        /// Find the one element matching `by`, waiting for it to appear.
        ///
        /// Waiting only covers not being there *yet*. More than one match is a
        /// selector that is too loose rather than a page that is behind, and no
        /// amount of waiting makes the extras go away, so that fails at once
        /// with the count instead of at the deadline with a timeout.
        pub async fn find_one_by(&self, by: impl IntoBy) -> Result<TestElement> {
            let by = by.into_by();

            tracing::info!(?by, "Finding one element");

            let deadline = time::Instant::now() + self.wait_timeout;

            loop {
                let items = self.find_all(by.clone()).await?;

                ensure!(
                    items.len() <= 1,
                    "Expected exactly one by {by}, but got {}",
                    items.len()
                );

                if let Some(item) = items.into_iter().next() {
                    return Ok(item);
                }

                if time::Instant::now() >= deadline {
                    bail!(
                        "Timed out after {:?} waiting for {by}",
                        self.wait_timeout
                    );
                }

                time::sleep(POLL_INTERVAL).await;
            }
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

    /// One of the element's DOM properties.
    ///
    /// `text()` is the *rendered* text and answers nothing at all for an element
    /// the browser does not consider displayed, which a heading over an empty
    /// section can be. `textContent` is what the element says regardless.
    pub async fn prop(&self, name: &str) -> Result<String> {
        tracing::info!(name, "Getting element property");
        Ok(self.inner.prop(name).await?.unwrap_or_default())
    }

    /// The element's `value` property.
    ///
    /// The property and not the attribute: a range input's position is only
    /// ever the former, because nothing writes a moved fader back into the
    /// markup it was rendered from.
    pub async fn value(&self) -> Result<String> {
        tracing::info!("Getting element value");
        Ok(self.inner.prop("value").await?.unwrap_or_default())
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

    /// Whether the element is currently pressed, by `aria-pressed`.
    ///
    /// The attribute rather than a class, because it is the one an assistive
    /// technology reads: a control whose selected state is only a colour is one
    /// this cannot assert on and a screen reader cannot either.
    pub async fn pressed(&self) -> Result<bool> {
        Ok(self.prop("ariaPressed").await? == "true")
    }

    common!();
}

/// Wrapper for `WebDriver` which adds convenience methods for testing.
pub struct TestDriver {
    inner: WebDriver,
    wait_timeout: Duration,
}

impl TestDriver {
    /// Resize the browser window.
    ///
    /// Layout bugs of the "does not fill the space" kind only show when there
    /// *is* space, so a test for one has to make some: at the default size the
    /// mixer's own controls happen to come to about the height of the window,
    /// and a surface that is sized by its content looks identical to one that
    /// is sized by its window.
    pub async fn set_window_size(&self, width: u32, height: u32) -> Result<()> {
        tracing::info!(width, height, "Sizing the window");
        self.inner.set_window_rect(0, 0, width, height).await?;
        Ok(())
    }

    /// Press the `index`th element matching `by`, re-finding it if the page
    /// moves underneath.
    ///
    /// The counterpart of [`Self::wait_until`] for *doing* something rather than
    /// looking at something, and it exists for the same reason: every look a
    /// test takes is a snapshot of a page that is still moving, and so is every
    /// press. An element is found, the surface re-renders, and the click lands on
    /// a handle the browser has already replaced — which WebDriver reports as a
    /// stale reference. `wait_until` cannot express that, because repeating a
    /// press is not the same as repeating a question. Finding and pressing
    /// together, and repeating *that*, is.
    ///
    /// It matters most straight after [`Self::reload`], where the page renders
    /// before the model has finished arriving over the websocket, and under
    /// parallel test load, where every re-render takes longer. A wait for the
    /// content narrows that window but does not close it: the render can always
    /// fall between the find and the press.
    pub async fn press_nth(&self, by: impl IntoBy, index: usize) -> Result<()> {
        let by = by.into_by();

        tracing::info!(?by, index, "Pressing element");

        let deadline = time::Instant::now() + self.wait_timeout;

        loop {
            let found = self.find_all(by.clone()).await?;

            if let Some(item) = found.get(index)
                && item.click().await.is_ok()
            {
                return Ok(());
            }

            if time::Instant::now() >= deadline {
                bail!(
                    "Timed out after {:?} pressing {by} at {index}",
                    self.wait_timeout
                );
            }

            time::sleep(POLL_INTERVAL).await;
        }
    }

    /// Reload the page, which is the only way to ask what the *server* holds.
    ///
    /// Everything a browser shows after an edit is its own local copy — the
    /// server never reports a change back to the client that made it — so a
    /// test that never reloads cannot tell a stored setting from one that only
    /// ever existed on screen.
    pub async fn reload(&self) -> Result<()> {
        tracing::info!("Reloading the page");
        self.inner.refresh().await?;
        Ok(())
    }

    /// Wait for `page` to have rendered everything it has.
    ///
    /// Read straight off the document body, which the page writes itself into
    /// once it has drawn with the state it was given (see `web`'s `e2e` module).
    /// An attribute rather than a script hook: it is state and not an event, so
    /// there is no notification to be waiting on the wrong side of, and it can
    /// be read in devtools like anything else on the page.
    pub async fn wait_page(&self, page: &str) -> Result<()> {
        tracing::info!(page, "Waiting for page");

        let selector = format!("body[data-page='{page}']");

        self.wait_until(format_args!("page {page}"), async || {
            Ok(!self.find_all(By::Css(&selector)).await?.is_empty())
        })
        .await
    }

    // There is no `navigate_to`, because there is nothing to navigate. Every
    // page this used to reach is a window in the workspace now, opened from the
    // status bar or from the strip that owns it, so a test presses the same
    // thing a hand would.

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
            caps.add_arg("--headless")?;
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
