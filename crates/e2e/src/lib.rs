use std::fmt::Write;
use std::panic::AssertUnwindSafe;
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail, ensure};
use futures_util::FutureExt;
use thirtyfour::common::types::ElementRect;
use thirtyfour::prelude::*;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{self, Duration};

mod dist;
mod driver;
mod fetch;
pub mod harness;
#[cfg(test)]
mod lib_tests;
mod run_lock;
mod sandbox;
mod sessions;

pub use self::driver::Engine;

use self::driver::{Driver, QUIT_TIMEOUT, STARTUP_TIMEOUT, with_cleanup};

pub mod prelude {
    pub use anyhow::{Context, Result, anyhow, bail, ensure};
    pub use thirtyfour::prelude::*;

    /// The two things every test is handed, so its signature can be written
    /// without a `use` per file saying so.
    pub use crate::{Session, TestDriver};
}

/// **What a test last asked to wait for**, in the words the test used.
///
/// A test that is given up on has to say what it was doing, and how long it
/// took says nothing: the run is left reading a name and a number of seconds
/// against a suite of tests that all wait on something. One browser carries one
/// test at a time, so this hangs off the browser's driver and is that test's
/// own; it is cleared as each test begins so that a test which never waited on
/// anything does not inherit the last one's words.
#[derive(Clone, Default)]
pub(crate) struct Waiting(Arc<Mutex<Option<String>>>);

impl Waiting {
    /// Note what is being waited for now.
    fn on(&self, what: impl std::fmt::Display) {
        *self.held() = Some(what.to_string());
    }

    /// Forget it, which is what the start of a test does.
    fn clear(&self) {
        *self.held() = None;
    }

    /// **The clause a report hangs off a timeout**, and nothing at all where
    /// the test never named a wait.
    pub(crate) fn clause(&self) -> String {
        match &*self.held() {
            Some(what) => format!(", last waiting for {what}"),
            None => String::new(),
        }
    }

    /// A panic while a test held this says nothing about the words in it, which
    /// are only ever replaced whole.
    fn held(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.0.lock().unwrap_or_else(|held| held.into_inner())
    }
}

/// One browser, kept for as long as there are tests to run in it.
pub(crate) struct Browser {
    webdriver: Driver,
    driver: TestDriver,
}

impl Browser {
    /// Start a WebDriver server and the one browser it drives.
    pub(crate) async fn open() -> Result<Self> {
        let engine = crate::harness::engine();
        let deadline = time::Instant::now() + STARTUP_TIMEOUT;
        let caps = engine.capabilities(crate::harness::headed())?;
        let webdriver = Driver::new(engine, deadline).await?;
        Self::connect(webdriver, caps, deadline).await
    }

    async fn connect(
        mut webdriver: Driver,
        mut caps: Capabilities,
        deadline: time::Instant,
    ) -> Result<Self> {
        let downloads = tempfile::tempdir().context("creating browser download directory")?;
        let directory = downloads.path().to_string_lossy().into_owned();
        let key = match webdriver.engine() {
            Engine::Firefox => "moz:firefoxOptions",
            Engine::Chrome => "goog:chromeOptions",
        };
        if !caps.contains_key(key) {
            caps.set(key, serde_json::json!({}))?;
        }
        match webdriver.engine() {
            Engine::Firefox => {
                let options = caps
                    .get_mut("moz:firefoxOptions")
                    .context("Firefox capabilities have no options")?;
                let prefs = options
                    .as_object_mut()
                    .context("Firefox options")?
                    .entry("prefs")
                    .or_insert_with(|| serde_json::json!({}));
                let prefs = prefs.as_object_mut().context("Firefox preferences")?;
                prefs.insert("browser.download.folderList".into(), 2.into());
                prefs.insert("browser.download.dir".into(), directory.into());
                prefs.insert("browser.download.useDownloadDir".into(), true.into());
                prefs.insert(
                    "browser.helperApps.neverAsk.saveToDisk".into(),
                    "audio/wav,application/zip,application/json".into(),
                );
            }
            Engine::Chrome => {
                let options = caps
                    .get_mut("goog:chromeOptions")
                    .context("Chrome capabilities have no options")?;
                options["prefs"] = serde_json::json!({
                    "download.default_directory": directory,
                    "download.prompt_for_download": false,
                });
            }
        }
        tracing::info!(
            "{} address: {:?}",
            webdriver.engine().driver(),
            webdriver.address
        );

        let url = format!("http://{}", webdriver.address);
        let connected = webdriver
            .during(deadline, "startup", async {
                Ok(WebDriver::new(&url, caps).await?)
            })
            .await;
        let driver = match connected {
            Ok(driver) => driver,
            Err(error) => return Err(with_cleanup(error, webdriver.terminate().await)),
        };

        Ok(Self {
            webdriver,
            driver: TestDriver {
                inner: driver,
                wait_timeout: WAIT_TIMEOUT,
                load_timeout: LOAD_TIMEOUT,
                waiting: Waiting::default(),
                downloads,
            },
        })
    }

    /// Put the browser on a fresh tab, then go to `url`.
    ///
    /// The preceding document is closed rather than navigated away from. A
    /// WebDriver navigation leaves session history behind; long runs showed
    /// memory growth that closing the previous tab removed.
    async fn reset(&mut self, url: &str) -> Result<()> {
        self.driver.waiting.clear();
        for file in std::fs::read_dir(self.driver.downloads.path())? {
            std::fs::remove_file(file?.path())?;
        }
        let old = self.driver.inner.window().await?;
        let fresh = self.driver.inner.new_tab().await?;
        self.driver.inner.switch_to_window(fresh.clone()).await?;
        self.driver.inner.switch_to_window(old).await?;
        self.driver.inner.close_window().await?;
        self.driver.inner.switch_to_window(fresh).await?;
        self.driver.set_window_size(WINDOW.0, WINDOW.1).await?;
        self.driver.inner.goto(url).await?;
        Ok(())
    }

    /// Take the browser and its driver down.
    ///
    /// A quit that only timed out comes back as `Ok(Some(_))` once the
    /// driver's process group is reaped: nothing is left running, so it is a
    /// warning for the caller to say rather than a failure.
    pub(crate) async fn close(mut self) -> Result<Option<anyhow::Error>> {
        // Keep the original handle alive until Drop marks it leaked. Otherwise
        // cancelling quit would invoke thirtyfour's synchronous fallback before
        // the timeout future could return and before we could kill the driver.
        let driver = self.driver.inner.clone();
        let quit = self
            .webdriver
            .during(time::Instant::now() + QUIT_TIMEOUT, "quit", async {
                Ok(driver.quit().await?)
            })
            .await;
        let reaped = self.webdriver.terminate().await;
        match (quit, reaped) {
            (Ok(()), reaped) => reaped.map(|()| None),
            (Err(error), Ok(())) if error.downcast_ref::<driver::TimedOut>().is_some() => {
                Ok(Some(error))
            }
            (Err(error), reaped) => Err(with_cleanup(error, reaped)),
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        // `leak` marks the shared session as already quit; it leaks no memory.
        // Our Driver owns process teardown, including cancellation and crashes.
        let _ = self.driver.inner.clone().leak();
    }
}

#[cfg(test)]
mod browser_tests {
    use anyhow::{Context, Result, ensure};

    use super::Browser;

    /// Each test gets a document with no predecessor retained in its browser.
    ///
    /// This uses the real WebDriver because only a browser can say which tabs
    /// and history entries survived. Replacing `Browser::reset` with a plain
    /// `goto` makes the second URL retain the first tab and add a history entry.
    #[tokio::test]
    #[ignore = "requires a real WebDriver"]
    async fn a_reset_discards_the_preceding_document() -> Result<()> {
        let mut browser = Browser::open().await?;

        let result = async {
            browser.reset("data:text/html,first").await?;
            let first = browser.driver.inner.window().await?;

            browser.reset("data:text/html,second").await?;
            let second = browser.driver.inner.window().await?;
            let windows = browser.driver.inner.windows().await?;
            let history = browser
                .driver
                .inner
                .execute("return history.length", Vec::new())
                .await?
                .json()
                .as_u64()
                .context("browser history length")?;

            ensure!(first != second, "the second reset kept the first tab");
            ensure!(windows == [second], "reset left tabs behind: {windows:?}");
            ensure!(history <= 2, "the fresh tab has {history} history entries");
            Ok(())
        }
        .await;

        match (result, browser.close().await) {
            (Ok(()), Ok(_)) => Ok(()),
            (Err(error), Ok(_)) | (Ok(()), Err(error)) => Err(error),
            (Err(error), Err(cleanup)) => Err(super::driver::with_cleanup(error, Err(cleanup))),
        }
    }
}

/// The window every test starts with; see [`Browser::reset`].
const WINDOW: (u32, u32) = (1600, 1000);

/// The words a session or a connection that is no longer there says, matched
/// against every link of an error's chain. `invalid session id` is the
/// WebDriver protocol's own answer to a command for a session that is gone,
/// and `session id is invalid` is thirtyfour's wrapper over it; the page
/// crash and the terminated session are the two ways the session dies without
/// a command naming it; the last two are this side of the connection - the
/// runner's own answer when the driver process has ended, and what the HTTP
/// client answers once that driver cannot be reached. Anything else an error
/// can say stays an ordinary failure, because a session death is the one
/// failure here that is not the test's.
const SESSION_DEATH: &[&str] = &[
    "invalid session id",
    "session id is invalid",
    "session deleted because of page crash",
    "session terminated",
    "the webdriver server's output ended",
    "error sending request",
];

/// Whether an error is the browser or its driver being gone, and the words
/// that said so.
pub(crate) fn browser_death(error: &anyhow::Error) -> Option<&'static str> {
    let mut source: Option<&dyn std::error::Error> = Some(error.as_ref());

    while let Some(error) = source {
        let said = error.to_string().to_lowercase();

        if let Some(mark) = SESSION_DEATH.iter().find(|mark| said.contains(**mark)) {
            return Some(mark);
        }

        source = error.source();
    }

    None
}

/// The one error a dead browser reports: what said the session was gone, and
/// what the driver had to say for itself, which the runner was reading all
/// along. The ordinary report is what a session death otherwise reads as -
/// whatever the test was last waiting for - which is how one dead browser
/// becomes two wrong tests.
fn went_away(browser: &Browser, mark: &str) -> anyhow::Error {
    let name = browser.webdriver.engine().driver();

    anyhow!(
        "the browser went away ({mark}); {name} last said: {}",
        driver_said(browser)
    )
}

/// The tail of what the driver said, stderr first, for the one line the report
/// has room for.
fn driver_said(browser: &Browser) -> String {
    let said = browser.webdriver.diagnostics();

    said.lines()
        .rev()
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Start a livemix for one test, run it, and take the server down again.
pub(crate) async fn run_one(
    browser: &mut Browser,
    start: crate::harness::Start,
    setup: crate::harness::Setup,
    limit: Option<Duration>,
) -> Result<()> {
    let mut session = Session::new(setup).await?;

    let mut errors = String::new();

    let result = match browser.reset(&session.url()).await {
        Ok(()) => drive_one(browser, &mut session, start, limit).await,
        Err(error) => Err(error),
    };

    let session_result = session.quit().await;

    if let Err(error) = result.as_ref() {
        if let Some(mark) = browser_death(error) {
            let mut error = went_away(browser, mark);

            if let Err(quit) = session_result {
                error = error.context(format!("the session also failed to quit: {quit}"));
            }

            return Err(error);
        }

        writeln!(errors, "Test error: {error}")?;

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

    if let Err(error) = crate::sandbox::escapes() {
        writeln!(errors, "Sandbox error: {error}")?;
    }

    if !errors.is_empty() {
        return Err(anyhow!("{errors}"));
    }

    Ok(())
}

/// **The test itself, against `--timeout` and with the driver's output being
/// read the whole time.**
///
/// The cap is here rather than around the whole run so that a test which
/// overruns is still followed by the session being taken down: a run that
/// dropped the session where it stood would leave its livemix serving for the
/// rest of the suite. What the report says is the same either way, and names
/// what the test was last waiting for, which is the only thing on hand to say
/// where it stopped.
async fn drive_one(
    browser: &mut Browser,
    session: &mut Session,
    start: crate::harness::Start,
    limit: Option<Duration>,
) -> Result<()> {
    let mut timeout = pin!(async move {
        match limit {
            Some(limit) => time::sleep(limit).await,
            None => std::future::pending::<()>().await,
        }
    });

    let Browser { webdriver, driver } = browser;

    let waiting = driver.waiting.clone();

    let outcome = {
        let task = AssertUnwindSafe(start(driver, session)).catch_unwind();
        let mut task = pin!(task);

        loop {
            tokio::select! {
                _ = timeout.as_mut() => {
                    break Err(overran(limit, &waiting));
                }
                result = task.as_mut() => {
                    break Ok(result);
                }
                result = webdriver.io() => {
                    if !result? {
                        break Err("the WebDriver server's output ended".to_string());
                    }
                }
            }
        }
    };

    match outcome {
        Ok(Ok(Ok(()))) => match driver.error_seen().await? {
            Some(threw) => bail!("the page threw: {threw}"),
            None => Ok(()),
        },
        Ok(Ok(result)) => result,
        Ok(Err(panicked)) => bail!("the test panicked: {}", panic_message(&panicked)),
        Err(error) => bail!(error),
    }
}

/// **What a test that ran out of time is reported as.** The runner and the run
/// itself both have a way of giving up on a test, and both say it this way.
pub(crate) fn overran(limit: Option<Duration>, waiting: &Waiting) -> String {
    let seconds = limit.map_or(0, |limit| limit.as_secs());

    format!(
        "the test was still running after {seconds}s, which is --timeout{}",
        waiting.clause()
    )
}

/// What a caught panic said, for the one line the report has room for.
fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> &str {
    if let Some(message) = payload.downcast_ref::<&'static str>() {
        return message;
    }

    if let Some(message) = payload.downcast_ref::<String>() {
        return message;
    }

    "a payload that is neither a string nor a &str"
}

/// How often a pending observation is repeated.
const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// How long any one observation of a page that is already up may take to agree.
const WAIT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the first look at a page may take: Firefox starting, the bundle being
/// fetched, the wasm compiled and the websocket connected, none of which has
/// happened when [`TestDriver::wait_page`] is called.
const LOAD_TIMEOUT: Duration = Duration::from_secs(15);

macro_rules! common {
    () => {
        /// Repeat `condition` until it holds, or the wait timeout passes.
        pub async fn wait_until(
            &self,
            what: impl std::fmt::Display,
            condition: impl AsyncFnMut() -> Result<bool>,
        ) -> Result<()> {
            self.wait_for(self.wait_timeout, what, condition).await
        }

        /// [`Self::wait_until`] where the default deadline is the wrong one,
        /// because what is being waited for has a length of its own that is
        /// known and is close to it. A wait that habitually lands just inside
        /// its cap is not passing, it is winning a race.
        pub async fn wait_until_within(
            &self,
            timeout: Duration,
            what: impl std::fmt::Display,
            condition: impl AsyncFnMut() -> Result<bool>,
        ) -> Result<()> {
            self.wait_for(timeout, what, condition).await
        }

        /// [`Self::wait_until`] against a deadline of the caller's choosing.
        async fn wait_for(
            &self,
            timeout: Duration,
            what: impl std::fmt::Display,
            mut condition: impl AsyncFnMut() -> Result<bool>,
        ) -> Result<()> {
            let deadline = time::Instant::now() + timeout;

            self.waiting.on(&what);

            loop {
                if condition().await? {
                    return Ok(());
                }

                if time::Instant::now() >= deadline {
                    bail!("Timed out after {timeout:?} waiting for {what}");
                }

                time::sleep(POLL_INTERVAL).await;
            }
        }

        /// Wait until the text of every node matching `by` reads `expected`.
        pub async fn wait_texts<const N: usize>(
            &self,
            by: impl IntoBy,
            expected: [&str; N],
        ) -> Result<()> {
            let by = by.into_by();

            tracing::trace!(?by, ?expected, "Waiting for texts");

            let seen = std::cell::RefCell::new(Vec::new());

            let result = self
                .wait_until(format_args!("{by} to read {expected:?}"), async || {
                    let texts = self.find_all_texts(by.clone()).await?;
                    let matched = texts == expected;
                    *seen.borrow_mut() = texts;
                    Ok(matched)
                })
                .await;

            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    let seen = seen.into_inner();
                    Err(error.context(format!("last read {seen:?}")))
                }
            }
        }

        /// Wait until exactly `expected` nodes match `by`.
        ///
        /// **Exact equality, polled, starting immediately -- which is a trap
        /// directly after an action.** A call whose `expected` is the count that
        /// was already on screen is answered by the very first poll, before the
        /// action it is meant to be checking can have landed, so it asserts only
        /// that the page has not caught up yet. It stays green for months and
        /// then turns into a hard timeout the first time anything, however
        /// unrelated, makes the page a few milliseconds slower to lay out --
        /// and blames that change. Where the count is supposed to have *changed*,
        /// read it before the action and say so with [`Self::wait_count_from`],
        /// which refuses the degenerate case instead of passing it. Plain
        /// `wait_count` belongs where a count is being established rather than
        /// changed: a page just loaded, a selector first asserted.
        pub async fn wait_count(&self, by: impl IntoBy, expected: usize) -> Result<()> {
            let by = by.into_by();

            tracing::trace!(?by, expected, "Waiting for count");

            self.wait_until(format_args!("{by} to match {expected} nodes"), async || {
                Ok(self.find_all(by.clone()).await?.len() == expected)
            })
            .await
        }

        /// How many nodes match `by` right now, without waiting for any
        /// particular number of them. The before-read [`Self::wait_count_from`]
        /// asks for.
        #[inline]
        pub async fn count(&self, by: impl IntoBy) -> Result<usize> {
            Ok(self.find_all(by.into_by()).await?.len())
        }

        /// Wait until exactly `expected` nodes match `by`, having been told the
        /// `before` count that the action in between was supposed to change.
        ///
        /// **The before-read is the whole point.** [`Self::wait_count`] cannot
        /// tell "the action landed" apart from "the action has not started",
        /// because both of those look exactly like the number it was given; this
        /// can, because it knows which number meant "not yet". When `before`
        /// already equals `expected` it refuses outright rather than passing on
        /// the first poll, so the assertion that verifies nothing fails loudly
        /// the day it is written instead of years later on somebody else's
        /// change. Take `before` with [`Self::count`] immediately before the
        /// action -- at the top of the test it is a different question, and
        /// anything landing in between makes it a lie.
        pub async fn wait_count_from(
            &self,
            by: impl IntoBy,
            before: usize,
            expected: usize,
        ) -> Result<()> {
            let by = by.into_by();

            ensure!(
                before != expected,
                "Waiting for {by} to match {expected} nodes verifies nothing: \
                 {expected} is also the count read before the action, so the \
                 first poll agrees whether or not the action has landed. Assert \
                 the count this action is supposed to produce, or if it really \
                 is meant to leave the count alone, assert what it did change.",
            );

            tracing::trace!(?by, before, expected, "Waiting for count to change");

            self.wait_until(
                format_args!("{by} to go from {before} to {expected} nodes"),
                async || Ok(self.find_all(by.clone()).await?.len() == expected),
            )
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

        /// Find an element by xpath.
        #[inline]
        pub async fn find_one_by_xpath(&self, xpath: &str) -> Result<TestElement> {
            self.find_one_by(By::XPath(xpath)).await
        }

        /// Find the one element matching `by`, waiting for it to appear.
        ///
        /// **Refusing a second match is the point.** A selector that was meant
        /// to name one thing and now names three is the way a guard goes quiet,
        /// so this says so instead of picking. Where several *is* what the page
        /// is, the question was never "the one": see [`Self::find_nth`].
        pub async fn find_one_by(&self, by: impl IntoBy) -> Result<TestElement> {
            let by = by.into_by();

            tracing::trace!(?by, "Finding one element");

            let deadline = time::Instant::now() + self.wait_timeout;

            loop {
                let items = self.find_all(by.clone()).await?;

                ensure!(
                    items.len() <= 1,
                    "Expected exactly one by {by}, but got {}: where several is \
                     what the page is, ask for one of them by index with \
                     find_nth, or for the first of them with find_first",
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

        /// Find the `index`th element matching `by`, waiting for that many to
        /// appear.
        ///
        /// **What a test asks when several is the answer**, and the reading twin
        /// of [`TestDriver::press_nth`]: the row a test appended is the one at
        /// the end, three related buttons are three whatever is measured, and
        /// neither is a broken selector for [`Self::find_one_by`] to refuse.
        /// Asked here rather than by reaching for [`Self::find_all`] and
        /// indexing the answer, which drops the wait along with the sentence
        /// saying which one was wanted.
        ///
        /// A wait polling for an element to *arrive* still wants
        /// [`Self::find_all`]: nothing there is an answer to that question, and
        /// this has a deadline of its own to spend before it says so.
        pub async fn find_nth(&self, by: impl IntoBy, index: usize) -> Result<TestElement> {
            let by = by.into_by();

            tracing::trace!(?by, index, "Finding one of several elements");

            let deadline = time::Instant::now() + self.wait_timeout;

            loop {
                if let Some(item) = self.find_all(by.clone()).await?.into_iter().nth(index) {
                    return Ok(item);
                }

                if time::Instant::now() >= deadline {
                    bail!(
                        "Timed out after {:?} waiting for {by} at {index}",
                        self.wait_timeout
                    );
                }

                time::sleep(POLL_INTERVAL).await;
            }
        }

        /// The first element matching `by`, however many there turn out to be.
        /// [`Self::find_nth`] says when that is the question.
        #[inline]
        pub async fn find_first(&self, by: impl IntoBy) -> Result<TestElement> {
            self.find_nth(by, 0).await
        }

        /// Find all elements matching `by`.
        pub async fn find_all(&self, by: impl Into<By>) -> Result<Vec<TestElement>> {
            self.find_all_within(self.wait_timeout, by).await
        }

        /// [`Self::find_all`] with a bound of the caller's choosing on the call
        /// itself. Asked for by the one caller putting the question to a browser
        /// which is still starting. See [`LOAD_TIMEOUT`].
        async fn find_all_within(
            &self,
            timeout: Duration,
            by: impl Into<By>,
        ) -> Result<Vec<TestElement>> {
            let by = by.into();
            tracing::trace!(?by, "Finding all elements");

            let task = self.inner.find_all(by.clone());
            let sleep = time::sleep(timeout);

            tokio::select! {
                _ = sleep => {
                    Err(anyhow!("find_elements({by:?}) timed out after {timeout:?}"))
                }
                result = task => {
                    Ok(result?.into_iter().map(|inner| TestElement { inner, wait_timeout: self.wait_timeout, waiting: self.waiting.clone() }).collect::<Vec<_>>())
                }
            }
        }
    }
}

/// A waveform canvas's own reported size -- see [`TestDriver::canvas_size`].
#[derive(Debug, Clone, Copy)]
pub struct CanvasSize {
    /// The backing buffer's width, in device pixels.
    pub device_width: f64,
    /// The backing buffer's height, in device pixels.
    pub device_height: f64,
    /// The element's own layout box width, in CSS pixels.
    pub css_width: f64,
    /// The element's own layout box height, in CSS pixels.
    pub css_height: f64,
    /// What the browser itself reports for `window.devicePixelRatio`.
    pub device_pixel_ratio: f64,
}

/// A wrapped WebElement.
pub struct TestElement {
    inner: WebElement,
    wait_timeout: Duration,
    waiting: Waiting,
}

impl TestElement {
    /// Click the element.
    pub async fn click(&self) -> Result<()> {
        tracing::trace!("Clicking element");
        self.inner.click().await?;
        Ok(())
    }

    /// **Press the element with a modifier held**, which is how a selection is
    /// extended: the lanes read either of ctrl and shift as "add this one", takes
    /// spread over several lanes having no order for a range to run along.
    pub async fn extend_click(&self) -> Result<()> {
        tracing::trace!("Extend-clicking element");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .key_down(thirtyfour::Key::Control)
            .click_element(&self.inner)
            .key_up(thirtyfour::Key::Control)
            .perform()
            .await?;

        Ok(())
    }

    /// **Press the element with shift held**, which picks the run from the
    /// last item picked to this one in a list that has an order.
    pub async fn shift_click(&self) -> Result<()> {
        tracing::trace!("Shift-clicking element");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .key_down(thirtyfour::Key::Shift)
            .click_element(&self.inner)
            .key_up(thirtyfour::Key::Shift)
            .perform()
            .await?;

        Ok(())
    }

    /// Rest the pointer on the element without pressing anything.
    pub async fn hover(&self) -> Result<()> {
        tracing::trace!("Hovering element");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .move_to_element_center(&self.inner)
            .perform()
            .await?;

        Ok(())
    }

    /// Press the element twice, as one gesture.
    pub async fn double_click(&self) -> Result<()> {
        tracing::trace!("Double-clicking element");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .double_click_element(&self.inner)
            .perform()
            .await?;

        Ok(())
    }

    /// **The same, a given offset from the element's centre.** A piano roll is
    /// one element covering a whole take, so where on it a gesture lands is
    /// what the gesture is about; its centre is not somewhere a test can name.
    pub async fn double_click_by(&self, dx: i64, dy: i64) -> Result<()> {
        tracing::trace!(dx, dy, "Double-clicking element off centre");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .move_to_element_center(&self.inner)
            .move_by_offset(dx, dy)
            .double_click()
            .perform()
            .await?;

        Ok(())
    }

    /// **Press the element once, a given offset from its centre.** A slider is
    /// one element covering its whole travel, so where on it a press lands is
    /// the whole of what the press says.
    pub async fn click_by(&self, dx: i64, dy: i64) -> Result<()> {
        tracing::trace!(dx, dy, "Clicking element off centre");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .move_to_element_center(&self.inner)
            .move_by_offset(dx, dy)
            .click()
            .perform()
            .await?;

        Ok(())
    }

    /// Right-click the element.
    pub async fn context_click(&self) -> Result<()> {
        tracing::trace!("Context-clicking element");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .context_click_element(&self.inner)
            .perform()
            .await?;

        Ok(())
    }

    /// Press on this element and drag `dx`, `dy` from where it is, **leaving
    /// the button down**.
    pub async fn drag_by(&self, dx: i64, dy: i64) -> Result<()> {
        tracing::trace!(dx, dy, "Dragging element");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .move_to_element_center(&self.inner)
            .click_and_hold()
            .move_by_offset(dx.signum() * 8, dy.signum() * 8)
            .move_by_offset(dx, dy)
            .perform()
            .await?;

        Ok(())
    }

    /// The same begun at a point of the element's own choosing rather than at
    /// its centre, `at_x` and `at_y` being pixels from that centre.
    ///
    /// A sweep that has to begin in one row of a roll cannot begin wherever the
    /// element happens to be halved: which row that is depends on the zoom.
    pub async fn drag_from_by(&self, at_x: i64, at_y: i64, dx: i64, dy: i64) -> Result<()> {
        tracing::trace!(at_x, at_y, dx, dy, "Dragging from a point in an element");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .move_to_element_center(&self.inner)
            .move_by_offset(at_x, at_y)
            .click_and_hold()
            .move_by_offset(dx.signum() * 8, dy.signum() * 8)
            .move_by_offset(dx, dy)
            .perform()
            .await?;

        Ok(())
    }

    /// The same with `alt` held, which is the modifier that says a gesture is
    /// about the notes rather than about the take they are on.
    pub async fn alt_drag_by(&self, dx: i64, dy: i64) -> Result<()> {
        tracing::trace!(dx, dy, "Dragging element with alt held");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .key_down(thirtyfour::Key::Alt)
            .move_to_element_center(&self.inner)
            .click_and_hold()
            .move_by_offset(dx.signum() * 8, dy.signum() * 8)
            .move_by_offset(dx, dy)
            .perform()
            .await?;

        Ok(())
    }

    /// Get the text contents for this element.
    pub async fn text(&self) -> Result<String> {
        tracing::trace!("Getting element text");
        Ok(self.inner.text().await?)
    }

    /// One of the element's DOM properties.
    pub async fn prop(&self, name: &str) -> Result<String> {
        tracing::trace!(name, "Getting element property");
        Ok(self.inner.prop(name).await?.unwrap_or_default())
    }

    /// One of the element's DOM *attributes*, or the empty string when it has
    /// none.
    pub async fn attr(&self, name: &str) -> Result<String> {
        tracing::trace!(name, "Getting element attribute");
        Ok(self.inner.attr(name).await?.unwrap_or_default())
    }

    /// Bring the element into view.
    pub async fn scroll_into_view(&self) -> Result<()> {
        tracing::trace!("Scrolling element into view");
        self.inner.scroll_into_view().await?;
        Ok(())
    }

    /// Put keyboard focus here without pressing anything.
    pub async fn focus(&self) -> Result<()> {
        tracing::trace!("Focusing element");
        self.inner.focus().await?;
        Ok(())
    }

    pub async fn visible(&self) -> Result<bool> {
        Ok(self.inner.is_displayed().await?)
    }

    /// Where this element is on screen, and how big it is.
    pub async fn rect(&self) -> Result<ElementRect> {
        tracing::trace!("Measuring element");
        Ok(self.inner.rect().await?)
    }

    /// One of the element's *computed* CSS properties.
    pub async fn css(&self, name: &str) -> Result<String> {
        tracing::trace!(name, "Getting element style");
        Ok(self.inner.css_value(name).await?)
    }

    /// The element's `value` property.
    pub async fn value(&self) -> Result<String> {
        tracing::trace!("Getting element value");
        Ok(self.inner.prop("value").await?.unwrap_or_default())
    }

    /// Clear the element contents.
    pub async fn clear(&self) -> Result<()> {
        tracing::trace!("Clearing element text");
        self.inner.clear().await?;
        Ok(())
    }

    /// Send the specified input targeting the element.
    pub async fn send_keys(&self, keys: &str) -> Result<()> {
        tracing::trace!(?keys, "Sending keys to element");
        self.inner.send_keys(keys).await?;
        Ok(())
    }

    /// Whether the element is currently pressed, by `aria-pressed`.
    pub async fn pressed(&self) -> Result<bool> {
        Ok(self.prop("ariaPressed").await? == "true")
    }

    /// Whether the control can be worked at all.
    pub async fn enabled(&self) -> Result<bool> {
        Ok(self.inner.is_enabled().await?)
    }

    /// Whether the control says it is out of play, by `aria-disabled`. This is
    /// the question to ask of an element of ours: `enabled` reads the form
    /// control's `disabled`, which a `<toggle>` cannot carry, so it answers
    /// `true` for one however dead it is.
    pub async fn disabled(&self) -> Result<bool> {
        Ok(self.prop("ariaDisabled").await? == "true")
    }

    common!();
}

/// Wrapper for `WebDriver` which adds convenience methods for testing.
pub struct TestDriver {
    inner: WebDriver,
    downloads: tempfile::TempDir,
    wait_timeout: Duration,
    load_timeout: Duration,
    waiting: Waiting,
}

impl TestDriver {
    /// **`epoch_ms` on the browser's own clock**: its month (from one), day,
    /// hour and minute, for a test reading a time the page shows in the
    /// reader's zone.
    pub async fn local_clock(&self, epoch_ms: u64) -> Result<[u32; 4]> {
        let read = self
            .inner
            .execute(
                "const d = new Date(arguments[0]); \
                 return [d.getMonth() + 1, d.getDate(), d.getHours(), d.getMinutes()]",
                vec![serde_json::json!(epoch_ms)],
            )
            .await?;
        let parts = read.json().as_array().context("clock array")?;
        let mut clock = [0; 4];

        for (slot, part) in clock.iter_mut().zip(parts) {
            *slot = u32::try_from(part.as_u64().context("clock part")?)?;
        }

        Ok(clock)
    }

    /// **Every matching rendered text in one browser observation.**
    ///
    /// A live viewer can replace its rows while WebDriver walks a list of
    /// element handles. Read the list inside the document when the
    /// observation itself is the assertion, so it is one snapshot rather
    /// than a handle per row.
    pub async fn rendered_texts(&self, selector: &str) -> Result<Vec<String>> {
        let read = self
            .inner
            .execute(
                "return Array.from(document.querySelectorAll(arguments[0])) \
                 .map(n => n.innerText)",
                vec![serde_json::json!(selector)],
            )
            .await?;
        let rows = read.json().as_array().context("rendered text array")?;

        rows.iter()
            .map(|row| row.as_str().context("rendered text").map(str::to_owned))
            .collect()
    }

    /// Files saved by this browser, cleared before each test and removed when it closes.
    pub fn downloads(&self) -> &std::path::Path {
        self.downloads.path()
    }

    /// What this browser's test was last waiting for, for the runner to hang
    /// off a report of giving up on it.
    pub(crate) fn waiting(&self) -> Waiting {
        self.waiting.clone()
    }

    /// Resize the browser window.
    pub async fn set_window_size(&self, width: u32, height: u32) -> Result<()> {
        tracing::trace!(width, height, "Sizing the window");
        self.inner.set_window_rect(0, 0, width, height).await?;
        Ok(())
    }

    /// **Force one inline CSS property on an element**, the same lever a
    /// hand-typed `style=""` pulls, for a size no real window is narrow
    /// enough to produce on its own, such as a popover's own row.
    pub async fn set_style(
        &self,
        element: &TestElement,
        property: &str,
        value: &str,
    ) -> Result<()> {
        tracing::trace!(property, value, "Setting an inline style property");

        let script = format!("arguments[0].style.setProperty({property:?}, {value:?});");

        self.inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(())
    }

    /// **Force one class on or off an element**, for a state the app has no
    /// way to put that element in yet but a stylesheet rule already answers
    /// for, such as a record button that is capturing and unavailable at once.
    pub async fn set_class(&self, element: &TestElement, class: &str, on: bool) -> Result<()> {
        tracing::trace!(class, on, "Forcing a class");

        let script = format!("arguments[0].classList.toggle({class:?}, {on});");

        self.inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(())
    }

    /// **Give a field a value the way a native control would**, then fire
    /// `event` on it, for fields such as `<input type="color">` whose own
    /// picker the driver cannot reach.
    pub async fn set_value(&self, element: &TestElement, value: &str, event: &str) -> Result<()> {
        tracing::trace!(value, event, "Setting a field's value");

        self.inner
            .execute(
                "arguments[0].value = arguments[1]; \
                 arguments[0].dispatchEvent(new Event(arguments[2], {bubbles: true}));",
                vec![
                    element.inner.to_json()?,
                    serde_json::json!(value),
                    serde_json::json!(event),
                ],
            )
            .await?;

        Ok(())
    }

    /// **Replace the text an element already shows**, for content the test
    /// machine cannot be relied on to produce, such as an interface with a
    /// long IPv6 address. Only the existing text node's data changes, so the
    /// page keeps owning the node.
    pub async fn set_text(&self, element: &TestElement, text: &str) -> Result<()> {
        tracing::trace!(text, "Replacing an element's text");

        let script = format!(
            "const node = arguments[0].firstChild; \
             if (!node || node.nodeType !== Node.TEXT_NODE) throw new Error('no text node'); \
             node.data = {text:?};"
        );

        self.inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(())
    }

    /// **Every box inside an element that has more to show than it has room
    /// for**, one line each: a scroller with something to scroll, or a box
    /// that clips what it holds. Empty when everything in it fits. A box a
    /// pixel or less across is passed over, since that is how a control is
    /// hidden from sight while staying reachable, and it clips by design.
    pub async fn overflowing(&self, element: &TestElement) -> Result<Vec<String>> {
        tracing::trace!("Finding what overflows inside an element");

        let script = "const out = []; \
             for (const el of [arguments[0], ...arguments[0].querySelectorAll('*')]) { \
                 if (el.clientHeight <= 1 || el.clientWidth <= 1) continue; \
                 const cs = getComputedStyle(el); \
                 const y = el.scrollHeight - el.clientHeight; \
                 const x = el.scrollWidth - el.clientWidth; \
                 const shows = v => v === 'auto' || v === 'scroll' || v === 'hidden' || v === 'clip'; \
                 if ((y > 1 && shows(cs.overflowY)) || (x > 1 && shows(cs.overflowX))) { \
                     const test = el.getAttribute('data-test'); \
                     out.push(el.localName + (el.className ? '.' + String(el.className).trim().split(/\\s+/).join('.') : '') \
                         + (test ? `[data-test=${test}]` : '') \
                         + ` ${cs.overflowX}/${cs.overflowY} over by ${x}x${y}`); \
                 } \
             } \
             return out;";

        let found = self
            .inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(found
            .json()
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|line| line.as_str().map(str::to_owned))
            .collect())
    }

    /// **Every piece of text inside an element set smaller than `floor`
    /// pixels**, one line each, passing over whatever sits inside `marks`: the
    /// numbers of a scale or a badge's count, which are read at a glance rather
    /// than as words. Text nobody can see is passed over too.
    pub async fn small_text(
        &self,
        element: &TestElement,
        floor: f64,
        marks: &str,
    ) -> Result<Vec<String>> {
        tracing::trace!(floor, marks, "Finding text set below a size");

        let script = format!(
            "const out = []; \
             for (const el of [arguments[0], ...arguments[0].querySelectorAll('*')]) {{ \
                 if (el.closest({marks:?})) continue; \
                 const words = Array.from(el.childNodes) \
                     .filter(n => n.nodeType === Node.TEXT_NODE) \
                     .map(n => n.textContent.trim()).join(' ').trim(); \
                 if (!words) continue; \
                 const rect = el.getBoundingClientRect(); \
                 if (rect.width <= 1 || rect.height <= 1) continue; \
                 const cs = getComputedStyle(el); \
                 if (cs.visibility !== 'visible') continue; \
                 const size = parseFloat(cs.fontSize); \
                 if (size < {floor}) {{ \
                     const test = el.getAttribute('data-test'); \
                     out.push(el.localName + (el.className ? '.' + String(el.className).trim().split(/\\s+/).join('.') : '') \
                         + (test ? `[data-test=${{test}}]` : '') \
                         + ` at ${{cs.fontSize}}: ${{JSON.stringify(words.slice(0, 32))}}`); \
                 }} \
             }} \
             return out;"
        );

        let found = self
            .inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(found
            .json()
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|line| line.as_str().map(str::to_owned))
            .collect())
    }

    /// Turn the wheel over an element.
    /// **Turn the wheel and report whether anything consumed it.**
    pub async fn wheel_consumed(&self, element: &TestElement, delta: f64) -> Result<bool> {
        tracing::trace!(delta, "Turning the wheel and asking who took it");

        let script = format!(
            "return !arguments[0].dispatchEvent(new WheelEvent('wheel', \
             {{ deltaY: {delta}, bubbles: true, cancelable: true }}))"
        );

        let taken = self
            .inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(taken.json().as_bool().unwrap_or(false))
    }

    pub async fn wheel(&self, element: &TestElement, delta: f64) -> Result<()> {
        tracing::trace!(delta, "Turning the wheel over an element");

        let script = format!(
            "arguments[0].dispatchEvent(new WheelEvent('wheel', \
             {{ deltaY: {delta}, bubbles: true, cancelable: true }}))"
        );

        self.inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(())
    }

    /// **Turn the wheel with `alt` held**, which is the gesture that means the
    /// pitch axis rather than the time one.
    ///
    /// The pointer is put at the middle of the element rather than left at the
    /// origin a fresh `WheelEvent` carries: this zoom holds still whatever is
    /// under the pointer, so a notch at `clientY` zero anchors on the top edge
    /// and walks the notes straight out of the window.
    pub async fn wheel_alt(&self, element: &TestElement, delta: f64, shift: bool) -> Result<()> {
        tracing::trace!(delta, shift, "Turning the wheel over the pitch axis");

        let script = format!(
            "const box = arguments[0].getBoundingClientRect(); \
             arguments[0].dispatchEvent(new WheelEvent('wheel', \
             {{ deltaY: {delta}, altKey: true, shiftKey: {shift}, \
             clientX: box.left + box.width / 2, \
             clientY: box.top + box.height / 2, \
             bubbles: true, cancelable: true }}))"
        );

        self.inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(())
    }

    /// **Turn the wheel over an element and say whether the page took it.**
    ///
    /// Both axes and `ctrl` are given, because that is what tells one turn from
    /// another where a surface answers for more than one of them, and the
    /// pointer is put in the middle of the element so a zoom that holds still
    /// whatever is under it has something to hold.
    ///
    /// What comes back is whether the default was prevented, which is the only
    /// thing that separates a gesture the window answered from one it answered
    /// *and* let fall through to scroll the box it landed in.
    pub async fn wheel_over(
        &self,
        element: &TestElement,
        across: f64,
        down: f64,
        ctrl: bool,
    ) -> Result<bool> {
        tracing::trace!(across, down, ctrl, "Turning the wheel over both axes");

        let script = format!(
            "const box = arguments[0].getBoundingClientRect(); \
             return !arguments[0].dispatchEvent(new WheelEvent('wheel', \
             {{ deltaX: {across}, deltaY: {down}, ctrlKey: {ctrl}, \
             clientX: box.left + box.width / 2, \
             clientY: box.top + box.height / 2, \
             bubbles: true, cancelable: true }}))"
        );

        let taken = self
            .inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(taken.json().as_bool().unwrap_or(false))
    }

    /// **Turn the wheel sideways**, which is the pan rather than the zoom. A
    /// timeline reads `deltaX` as a distance across what is on screen, so this
    /// is the gesture a trackpad makes and not the one `wheel` makes.
    pub async fn wheel_across(&self, element: &TestElement, delta: f64) -> Result<()> {
        tracing::trace!(delta, "Turning the wheel sideways over an element");

        let script = format!(
            "arguments[0].dispatchEvent(new WheelEvent('wheel', \
             {{ deltaX: {delta}, bubbles: true, cancelable: true }}))"
        );

        self.inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(())
    }

    /// Capture clipboard writes in this page without accessing the system clipboard.
    pub async fn capture_clipboard(&self) -> Result<()> {
        self.inner
            .execute(
                "const inject = document.createElement('script'); \
                 inject.textContent = `navigator.clipboard.writeText = async text => { \
                     document.body.setAttribute('data-copied', text); \
                 };`; \
                 document.documentElement.appendChild(inject); inject.remove();",
                Vec::new(),
            )
            .await?;
        Ok(())
    }

    /// **Stand the Library's details pane open**, on its first recording
    /// unless it is open already: Details on the row's own menu selects it and
    /// shows the pane, which holds its format, uses, check result and history.
    pub async fn show_library_details(&self) -> Result<()> {
        if !self
            .find_all(By::Css("[data-test='library-recording-details']"))
            .await?
            .is_empty()
        {
            return Ok(());
        }

        self.library_menu(0, "library-menu-details").await?;
        self.wait_count("[data-test='library-recording-details']", 1)
            .await
    }

    /// **Wait for the Library's first recording's menu to hold `row`**, a
    /// selector for one of its rows in some state, reading the menu afresh
    /// each time, and put the menu down again.
    pub async fn wait_library_menu_row(&self, row: &str) -> Result<()> {
        tracing::trace!(row, "Waiting on a library recording's menu row");

        self.wait_until(
            format_args!("the recording's menu to hold {row}"),
            async || {
                self.open_library_menu(0).await?;
                Ok(self.count(&format!("menu {row}")).await? == 1)
            },
        )
        .await?;

        self.close_menu().await
    }

    /// **Open the Library's `index`th recording's own menu**, right-clicking
    /// its row again until the menu stands: a right-click sent while a window
    /// is still settling into a new size can land without opening it.
    pub async fn open_library_menu(&self, index: usize) -> Result<()> {
        self.wait_until("the recording's menu to open", async || {
            self.close_menu().await?;
            self.find_nth("[data-test='library-row']", index)
                .await?
                .context_click()
                .await?;
            Ok(self
                .count("menu [data-test='library-menu-details']")
                .await?
                == 1)
        })
        .await
    }

    /// **Press `item` on the Library's `index`th recording's own menu**, the
    /// right-click menu every action on a recording stands in. Check and
    /// rebuild leave the menu up, turning their row busy while they run.
    pub async fn library_menu(&self, index: usize, item: &str) -> Result<()> {
        tracing::trace!(index, item, "Pressing a library recording's menu row");

        self.open_library_menu(index).await?;

        let row = format!("menu [data-test='{item}']");
        self.wait_count(&row, 1).await?;
        self.find_one_by(&row).await?.click().await
    }

    /// **Press one command in the library's File menu.** The window used to
    /// stand its commands on two toolbars of its own; they are all behind
    /// this one menu now, in the band the window's chrome draws.
    ///
    /// The menu closes on the press, so the row is waited out here rather
    /// than left for the next command to trip over.
    pub async fn library_file_command(&self, row: &str) -> Result<()> {
        self.find_one_by("[data-test='library-file']")
            .await?
            .click()
            .await?;
        self.wait_count(row, 1).await?;
        self.find_one_by(row).await?.click().await?;
        self.wait_count(row, 0).await?;
        Ok(())
    }

    /// **Rename the library's `index`th recording** the way somebody would:
    /// Rename on its right-click menu, the new name typed where the old one
    /// was, and Enter. Waits for the row to read the new name.
    pub async fn library_rename(&self, index: usize, name: &str) -> Result<()> {
        tracing::trace!(index, name, "Renaming a library recording");

        self.find_nth("[data-test='library-row']", index)
            .await?
            .context_click()
            .await?;
        self.wait_count("[data-test='library-menu-rename']", 1)
            .await?;
        self.press_nth("[data-test='library-menu-rename']", 0)
            .await?;
        self.wait_count("[data-test='library-rename-field']", 1)
            .await?;
        let field = self
            .find_one_by("[data-test='library-rename-field']")
            .await?;
        field.clear().await?;
        field.send_keys(&format!("{name}\u{e007}")).await?;
        self.wait_count("[data-test='library-rename-field']", 0)
            .await?;

        let title = self
            .find_nth("[data-test='library-recording-title']", index)
            .await?;
        self.wait_until("the rename to take", async || {
            Ok(title.text().await? == name)
        })
        .await
    }

    /// **Hold the library's File menu open**, for a test that needs to look
    /// at one of its commands rather than press it: any press closes the menu
    /// behind it.
    pub async fn open_library_file_menu(&self) -> Result<()> {
        self.find_one_by("[data-test='library-file']")
            .await?
            .click()
            .await?;
        self.wait_count("[data-test='library-import']", 1).await?;
        Ok(())
    }

    /// Put it away again without pressing anything in it.
    pub async fn close_library_file_menu(&self) -> Result<()> {
        self.press_key(Key::Escape).await?;
        self.wait_count("[data-test='library-import']", 0).await?;
        Ok(())
    }

    /// **Open the library's Activity menu**, where file work under way and
    /// what failed are listed; nothing to do when it is already open.
    pub async fn open_library_activity(&self) -> Result<()> {
        if self
            .find_all(By::Css("[data-test='library-activity-menu']"))
            .await?
            .is_empty()
        {
            self.find_one_by("[data-test='library-activity']")
                .await?
                .click()
                .await?;
        }

        self.wait_count("[data-test='library-activity-menu']", 1)
            .await?;
        Ok(())
    }

    /// **Import files into the library**, reached from the File menu the
    /// import command now lives in. Several paths are separated by newlines,
    /// the way a file input takes them.
    ///
    /// The file input itself is the page's, not the menu's: it has to outlive
    /// the press that opens the picker, so it is found after the command
    /// rather than inside it.
    pub async fn library_import(&self, files: &str) -> Result<()> {
        self.library_file_command("[data-test='library-import']")
            .await?;
        self.find_one_by("[data-test='library-import-file']")
            .await?
            .send_keys(files)
            .await?;
        Ok(())
    }

    /// Hold completion of library-import XHRs after the server has answered.
    /// The browser still uploads normally; only the page's response callback is
    /// delayed, which leaves its optimistic state observable without changing
    /// the production server.
    pub async fn delay_library_import_responses(&self, millis: u64) -> Result<()> {
        let script = format!(
            "const inject = document.createElement('script'); \
             inject.textContent = `(() => {{ \
                 const prototype = XMLHttpRequest.prototype; \
                 const open = prototype.open; \
                 const send = prototype.send; \
                 prototype.open = function(method, url, ...rest) {{ \
                     this.__delayLibraryImport = String(url).startsWith('/tracks/import'); \
                     return open.call(this, method, url, ...rest); \
                 }}; \
                 prototype.send = function(body) {{ \
                     if (this.__delayLibraryImport) {{ \
                         const load = this.onloadend; \
                         this.onloadend = null; \
                         this.addEventListener('loadend', event => \
                             setTimeout(() => load.call(this, event), {millis}), \
                             {{ once: true }}); \
                     }} \
                     return send.call(this, body); \
                 }}; \
             }})();`; \
             document.documentElement.appendChild(inject); inject.remove();"
        );
        self.inner.execute(script, Vec::new()).await?;
        Ok(())
    }

    /// Delay requests on the existing socket so dispatch feedback is observable.
    ///
    /// This defers the call into the real `WebSocket.send`, which means it
    /// must not defer with the caller's own bytes: `send_with_u8_array` hands
    /// JS a raw view over wasm linear memory, not a copy, and musli-web's
    /// client reuses one scratch buffer for every request, clearing it the
    /// moment `send` returns. A connection something else keeps sending on
    /// (the take player's poll ticker, for one) would otherwise overwrite
    /// that memory before a long enough delay's deferred call ever reads it,
    /// corrupting the frame it finally sends. `data.slice()` copies the
    /// bytes out synchronously, before this function returns control to the
    /// caller -- the same moment a real, un-shimmed `send()` would -- so the
    /// delay only ever holds a snapshot, the way a slow network holds bytes
    /// already handed off, never a live alias into memory the caller is free
    /// to keep mutating.
    pub async fn delay_websocket_sends(&self, millis: u64) -> Result<()> {
        self.inner.execute(format!(
            "const inject = document.createElement('script'); \
             inject.textContent = `(() => {{ \
                 WebSocket.__e2eOriginalSend = WebSocket.__e2eOriginalSend \
                     || WebSocket.prototype.send; \
                 const send = WebSocket.__e2eOriginalSend; \
                 WebSocket.prototype.send = function(data) {{ \
                     const copy = data && typeof data.slice === 'function' \
                         ? data.slice() : data; \
                     setTimeout(() => {{ if (this.readyState === 1) send.call(this, copy); }}, {millis}); \
                 }}; \
             }})();`; \
             document.documentElement.appendChild(inject); inject.remove();"
        ), Vec::new()).await?;
        Ok(())
    }

    /// Undo [`Self::delay_websocket_sends`], now that whatever it was
    /// installed to slow down has been observed. The patched `send` stays in
    /// effect for the rest of the page's life otherwise, taxing every later
    /// request on the same connection by the same delay -- fine for a test
    /// that stops looking right after, a trap for one that keeps going and
    /// pays it on every send from here to the next page load.
    pub async fn stop_delaying_websocket_sends(&self) -> Result<()> {
        self.inner
            .execute(
                "const inject = document.createElement('script'); \
                 inject.textContent = `(() => { \
                     if (WebSocket.__e2eOriginalSend) { \
                         WebSocket.prototype.send = WebSocket.__e2eOriginalSend; \
                         delete WebSocket.__e2eOriginalSend; \
                     } \
                 })();`; \
                 document.documentElement.appendChild(inject); inject.remove();"
                    .to_owned(),
                Vec::new(),
            )
            .await?;
        Ok(())
    }

    /// Wait for the copy affordance to pass the complete text to the clipboard API.
    pub async fn wait_copied(&self, text: &str) -> Result<()> {
        self.wait_until("the full text to be copied", async || {
            Ok(self.find_one_by("body").await?.attr("data-copied").await? == text)
        })
        .await
    }

    /// Start watching for anything the page throws.
    pub async fn watch_for_errors(&self) -> Result<()> {
        tracing::trace!("Listening for uncaught errors in the page");

        let script = "if (!document.body.hasAttribute('data-watching')) { \
                 document.body.setAttribute('data-watching', ''); \
                 const inject = document.createElement('script'); \
                 inject.textContent = `\
                     const say = what => document.body.setAttribute( \
                         'data-threw', String(what).slice(0, 6000)); \
                     window.addEventListener('error', e => say( \
                         (e.error && e.error.stack) || e.message)); \
                     window.addEventListener('unhandledrejection', e => say(e.reason)); \
                     const was = console.error; \
                     console.error = (...a) => { say(a.join(' ')); was(...a); }; \
                 `; \
                 document.documentElement.appendChild(inject); \
                 inject.remove(); \
             }";

        self.inner.execute(script, Vec::new()).await?;
        Ok(())
    }

    /// What a page that did not become what was asked for has to say for
    /// itself, as a sentence to hang off a timeout.
    async fn what_the_page_says(&self) -> Result<String> {
        let script = "const b = document.body; \
             if (!b) { return 'and the document has no body at all'; } \
             const page = b.getAttribute('data-page'); \
             const threw = b.getAttribute('data-threw'); \
             const mounted = b.children.length; \
             let out = page ? `; the page showing is '${page}'` \
                 : '; nothing has claimed the page yet'; \
             out += `, ${mounted} element(s) are mounted under the body`; \
             if (threw) { out += `, and the page threw: ${threw}`; } \
             out += `, the document is ${document.readyState}`; \
             out += `, the bundle's exports are ${typeof window.wasmBindings}`; \
             try { new WebAssembly.Module( \
                 new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0])); \
                 out += ', an empty module still compiles'; } \
             catch (e) { out += ', and an empty module will not compile: ' + e; } \
             out += ', history=' + history.length; \
             const nav = performance.getEntriesByType('navigation')[0]; \
             if (nav) { out += `, the document was answered after \
                 ${Math.max(0, Math.round(nav.responseEnd))}ms`; } \
             for (const got of performance.getEntriesByType('resource')) { \
                 if (!/\\.(wasm|js)(\\?|$)/.test(got.name)) { continue; } \
                 out += `, ${got.name.split('/').pop()} was fetched in \
                     ${Math.round(got.duration)}ms`; } \
             return out;";

        let told = self.inner.execute(script, Vec::new()).await?;
        Ok(told.json().as_str().unwrap_or_default().to_owned())
    }

    /// What the page threw since [`Self::watch_for_errors`], if anything did.
    pub async fn error_seen(&self) -> Result<Option<String>> {
        let body = self.find_one_by("body").await?;
        let seen = body.attr("data-threw").await?;

        Ok((!seen.is_empty()).then_some(seen))
    }

    /// Carry one element onto another and let go.
    pub async fn pointer_drag_onto(&self, from: &TestElement, to: &TestElement) -> Result<()> {
        from.inner.scroll_into_view().await?;
        self.inner
            .action_chain()
            .move_to_element_center(&from.inner)
            .click_and_hold()
            .move_by_offset(8, 0)
            .release_on_element(&to.inner)
            .perform()
            .await?;
        Ok(())
    }

    /// **Carry one element over another with the pointer, the way a hand
    /// does, and keep hold**: press on it, move off in small steps so the
    /// browser starts its own drag, and come to rest over the target. Unlike
    /// [`Self::drag_over`] nothing is dispatched, so whatever stops the browser
    /// starting a drag, or a target taking one, stops this too. Let go with
    /// [`Self::native_release`].
    pub async fn native_drag_over(&self, from: &TestElement, to: &TestElement) -> Result<()> {
        tracing::trace!("Carrying one element over another with the pointer");

        from.inner.scroll_into_view().await?;

        self.inner
            .action_chain()
            .move_to_element_center(&from.inner)
            .click_and_hold()
            .move_by_offset(4, 0)
            .move_by_offset(8, 2)
            .move_by_offset(16, 4)
            .move_to_element_center(&to.inner)
            .move_by_offset(2, 0)
            .perform()
            .await?;

        Ok(())
    }

    /// Let go of every key and button the actions above hold, the WebDriver
    /// way, which also puts down a drag an engine would otherwise keep
    /// carrying into the next test.
    pub async fn release_all_input(&self) -> Result<()> {
        self.inner.action_chain().reset_actions().await?;
        Ok(())
    }

    /// Let go of what [`Self::native_drag_over`] is holding, where it is.
    pub async fn native_release(&self) -> Result<()> {
        self.inner
            .action_chain()
            .move_by_offset(1, 0)
            .release()
            .perform()
            .await?;
        Ok(())
    }

    /// **Start counting what changes in the document under `element`**: every
    /// node added or removed, attribute set and text changed there, and the
    /// element itself taken out of the page (moving it does that), and every
    /// canvas in it cleared to be drawn again, read back with
    /// [`Self::mutations`]. Watching again starts the count over.
    pub async fn watch_mutations(&self, element: &TestElement) -> Result<()> {
        self.inner
            .execute(
                "if (window.__e2eMutations) { \
                   window.__e2eMutations.observer.disconnect(); \
                   window.__e2eMutations.outer.disconnect(); \
                 } \
                 const watch = { count: 0, kinds: [] }; \
                 watch.observer = new MutationObserver(records => { \
                   watch.count += records.length; \
                   for (const r of records) watch.kinds.push(r.type + ':' + (r.attributeName || '') + ':' + (r.target.className || r.target.nodeName)); \
                 }); \
                 watch.observer.observe(arguments[0], \
                   { subtree: true, childList: true, attributes: true, characterData: true }); \
                 const node = arguments[0]; \
                 watch.outer = new MutationObserver(records => { \
                   for (const r of records) for (const n of r.removedNodes) \
                     if (n === node || n.contains(node)) { watch.count += 1; watch.kinds.push('removed'); } \
                 }); \
                 watch.outer.observe(document.body, { subtree: true, childList: true }); \
                 if (!window.__e2eClearRect) { \
                   window.__e2eClearRect = CanvasRenderingContext2D.prototype.clearRect; \
                   CanvasRenderingContext2D.prototype.clearRect = function (...args) { \
                     const watch = window.__e2eMutations; \
                     if (watch && watch.node.contains(this.canvas)) { watch.count += 1; watch.kinds.push('redrawn'); } \
                     return window.__e2eClearRect.apply(this, args); \
                   }; \
                 } \
                 watch.node = node; \
                 window.__e2eMutations = watch;",
                vec![element.inner.to_json()?],
            )
            .await?;
        Ok(())
    }

    /// How many changes [`Self::watch_mutations`] has seen, and what each was:
    /// its kind, the attribute where it was one, and the class of the node.
    pub async fn mutations(&self) -> Result<(u64, Vec<String>)> {
        let value = self
            .inner
            .execute(
                "const watch = window.__e2eMutations; \
                 return watch ? [watch.count, watch.kinds] : [0, []];",
                Vec::new(),
            )
            .await?;
        Ok(serde_json::from_value(value.json().clone())?)
    }

    /// Observe native selection and recording drags without manufacturing either.
    pub async fn watch_text_selection(&self) -> Result<()> {
        self.inner.execute(
            "window.getSelection().removeAllRanges(); document.body.dataset.recordingDrags = '0'; \
             if (!document.body.hasAttribute('data-watch-recording-drags')) { \
               document.body.setAttribute('data-watch-recording-drags', ''); \
               window.addEventListener('dragstart', event => { \
                 if (event.dataTransfer.types.includes('application/x-livemix-recording')) \
                   document.body.dataset.recordingDrags = String(Number(document.body.dataset.recordingDrags) + 1); \
               }); \
             }", Vec::new()).await?;
        Ok(())
    }

    pub async fn text_selection(&self) -> Result<(String, u64)> {
        let value = self.inner.execute(
            "return [window.getSelection().toString(), Number(document.body.dataset.recordingDrags || 0)];",
            Vec::new()).await?;
        Ok(serde_json::from_value(value.json().clone())?)
    }

    /// Load real local files into a browser FileList without starting an import.
    pub async fn external_files(&self, paths: &str) -> Result<TestElement> {
        self.inner.execute("const input = document.createElement('input'); input.type = 'file'; input.multiple = true; input.hidden = true; input.dataset.test = 'external-files'; document.body.appendChild(input);", Vec::new()).await?;
        let input = self.find_one_by("[data-test='external-files']").await?;
        input.send_keys(paths).await?;
        Ok(input)
    }

    /// Dispatch the browser file payload onto a drop target; report cancellation.
    pub async fn drag_external_files(
        &self,
        files: &TestElement,
        to: &TestElement,
        kind: &str,
    ) -> Result<bool> {
        let result = self.inner.execute("const data = new DataTransfer(); for (const file of arguments[0].files) data.items.add(file); const event = new DragEvent(arguments[2], {dataTransfer: data, bubbles: true, cancelable: true}); arguments[1].dispatchEvent(event); return event.defaultPrevented;", vec![files.inner.to_json()?, to.inner.to_json()?, kind.into()]).await?;
        Ok(serde_json::from_value(result.json().clone())?)
    }

    /// Carry one element onto another through its HTML drag handlers.
    pub async fn drag_onto(&self, from: &TestElement, to: &TestElement) -> Result<()> {
        tracing::trace!("Carrying one element onto another");

        let script = "const data = new DataTransfer(); \
             const fire = (node, kind) => node.dispatchEvent( \
                 new DragEvent(kind, \
                     { dataTransfer: data, bubbles: true, cancelable: true })); \
             fire(arguments[0], 'dragstart'); \
             fire(arguments[1], 'dragover'); \
             fire(arguments[1], 'drop'); \
             fire(arguments[0], 'dragend');";

        self.inner
            .execute(script, vec![from.inner.to_json()?, to.inner.to_json()?])
            .await?;

        Ok(())
    }

    /// Carry one element over another without letting go, so that what the
    /// controller says about the offer can be read.
    pub async fn drag_over(&self, from: &TestElement, to: &TestElement) -> Result<()> {
        tracing::trace!("Carrying one element over another");

        let script = "const data = new DataTransfer(); \
             const fire = (node, kind) => node.dispatchEvent( \
                 new DragEvent(kind, \
                     { dataTransfer: data, bubbles: true, cancelable: true })); \
             fire(arguments[0], 'dragstart'); \
             fire(arguments[1], 'dragover');";

        self.inner
            .execute(script, vec![from.inner.to_json()?, to.inner.to_json()?])
            .await?;

        Ok(())
    }

    /// Carry a drag in progress back off the element it was over, which is the
    /// `dragleave` a browser sends and neither [`Self::drag_over`] nor
    /// [`Self::drag_onto`] does: both begin their own drag, so this is handed
    /// the element the carry is leaving and nothing else.
    pub async fn drag_off(&self, left: &TestElement) -> Result<()> {
        tracing::trace!("Carrying a drag back off an element");

        let script = "const data = new DataTransfer(); \
             arguments[0].dispatchEvent( \
                 new DragEvent('dragleave', \
                     { dataTransfer: data, bubbles: true, cancelable: true }));";

        self.inner
            .execute(script, vec![left.inner.to_json()?])
            .await?;

        Ok(())
    }

    /// Set a container's vertical scroll, letting the browser emit its scroll event.
    pub async fn scroll_top(&self, element: &TestElement, top: i32) -> Result<()> {
        self.inner
            .execute(
                "arguments[0].scrollTop = arguments[1];",
                vec![element.inner.to_json()?, serde_json::json!(top)],
            )
            .await?;
        Ok(())
    }

    /// Pin whatever scrolls this element sideways to the far end of its travel.
    pub async fn scroll_to_far_end(&self, element: &TestElement) -> Result<()> {
        tracing::trace!("Scrolling an element's box to the end of its travel");

        let script = "let node = arguments[0].parentElement; \
             while (node) { \
                 const how = getComputedStyle(node).overflowX; \
                 if ((how === 'auto' || how === 'scroll') \
                     && node.scrollWidth > node.clientWidth) { \
                     break; \
                 } \
                 node = node.parentElement; \
             } \
             if (node) { node.scrollLeft = node.scrollWidth; }";

        self.inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(())
    }

    /// **What the browser settled on, rather than what a rule says.**
    pub async fn computed(
        &self,
        element: &TestElement,
        pseudo: &str,
        property: &str,
    ) -> Result<String> {
        tracing::trace!(pseudo, property, "Asking what a property computed to");

        let script = "return getComputedStyle(arguments[0], arguments[1] || null) \
             .getPropertyValue(arguments[2]);";

        let value = self
            .inner
            .execute(
                script,
                vec![
                    element.inner.to_json()?,
                    serde_json::json!(pseudo),
                    serde_json::json!(property),
                ],
            )
            .await?;

        Ok(value.json().as_str().unwrap_or_default().trim().to_string())
    }

    /// Run the attention regressions with E2E_MOTION=reduce or normal on Firefox
    /// to exercise the browser's media preference, not a replacement stylesheet.
    pub async fn reduced_motion(&self) -> Result<bool> {
        let value = self
            .inner
            .execute(
                "return matchMedia('(prefers-reduced-motion: reduce)').matches;",
                Vec::new(),
            )
            .await?;
        let reduced = value
            .json()
            .as_bool()
            .context("reduced-motion media query")?;
        if let Ok(requested) = std::env::var("E2E_MOTION") {
            anyhow::ensure!(
                reduced == (requested == "reduce"),
                "browser did not honor E2E_MOTION={requested}"
            );
        }
        Ok(reduced)
    }

    /// Pause an actual CSS animation at a deterministic phase before reading its
    /// computed presentation. Missing animations are failures, not idle samples.
    pub async fn animation_time(
        &self,
        element: &TestElement,
        name: &str,
        millis: f64,
    ) -> Result<()> {
        self.inner.execute(
            "const animation = arguments[0].getAnimations().find(a => a.animationName === arguments[1]); \
             if (!animation) throw new Error('Missing animation: ' + arguments[1]); \
             animation.pause(); animation.currentTime = arguments[2];",
            vec![element.inner.to_json()?, serde_json::json!(name), serde_json::json!(millis)],
        ).await?;
        Ok(())
    }

    /// Read a computed color's alpha through the browser's color parser so both
    /// legacy rgba() and CSS Color 4 serialization describe the same measurement.
    pub async fn color_alpha(&self, element: &TestElement, property: &str) -> Result<f64> {
        let value = self.inner.execute(
            "const canvas = document.createElement('canvas'); canvas.width = canvas.height = 1; \
             const context = canvas.getContext('2d'); context.fillStyle = 'transparent'; \
             context.fillStyle = getComputedStyle(arguments[0]).getPropertyValue(arguments[1]); \
             context.fillRect(0, 0, 1, 1); return context.getImageData(0, 0, 1, 1).data[3] / 255;",
            vec![element.inner.to_json()?, serde_json::json!(property)],
        ).await?;
        value.json().as_f64().context("computed color alpha")
    }

    /// **Which way a computed colour moves what is painted under it.** The
    /// property is filled over mid grey by the browser itself and the result
    /// compared with it, so a band's direction is measured rather than read off
    /// a serialization: negative darkens, positive lightens, zero paints
    /// nothing. `color-mix()` and a legacy `rgba()` are the same measurement.
    pub async fn color_shift(&self, element: &TestElement, property: &str) -> Result<f64> {
        let [red, green, blue] = self.painted(element, property).await?;
        Ok((red + green + blue) / 3.0 - 128.0)
    }

    /// **What a computed colour actually paints**, as red, green and blue.
    ///
    /// The browser fills the property over mid grey and the pixel is read back,
    /// so a `color-mix()`, a legacy `rgba()` and a translucent wash all answer
    /// as the colour that is seen rather than as whatever the property happens
    /// to serialize to.
    pub async fn painted(&self, element: &TestElement, property: &str) -> Result<[f64; 3]> {
        let value = self.inner.execute(
            "const canvas = document.createElement('canvas'); canvas.width = canvas.height = 1; \
             const context = canvas.getContext('2d'); \
             context.fillStyle = '#808080'; context.fillRect(0, 0, 1, 1); \
             context.fillStyle = 'transparent'; \
             context.fillStyle = getComputedStyle(arguments[0]).getPropertyValue(arguments[1]); \
             context.fillRect(0, 0, 1, 1); \
             const painted = context.getImageData(0, 0, 1, 1).data; \
             return [painted[0], painted[1], painted[2]];",
            vec![element.inner.to_json()?, serde_json::json!(property)],
        ).await?;

        let read = value.json();
        let read = read.as_array().context("what a computed colour paints")?;

        let mut rgb = [0.0; 3];

        for (channel, value) in rgb.iter_mut().zip(read) {
            *channel = value.as_f64().context("a painted channel")?;
        }

        Ok(rgb)
    }

    /// **A waveform canvas's own drawn envelope**, read from its actual pixel
    /// buffer rather than any DOM or SVG geometry -- the shared `Waveform`
    /// component paints to a `<canvas>`, which carries no `points`/`viewBox`
    /// attribute a test could read instead. Samples up to `columns` evenly
    /// spaced points across the canvas's backing-buffer width; each entry is
    /// `(x, top, bottom)`, all fractions (0.0..=1.0) of the canvas's own box
    /// -- `x` across its width, `top`/`bottom` the first and last drawn
    /// (non-transparent) pixel row down its height. A sampled column with
    /// nothing drawn reads `(x, -1.0, -1.0)`.
    pub async fn canvas_columns(
        &self,
        canvas: &TestElement,
        columns: usize,
    ) -> Result<Vec<(f64, f64, f64)>> {
        let script = "const canvas = arguments[0]; \
             const columns = Math.max(1, arguments[1]); \
             const w = canvas.width, h = canvas.height; \
             if (w === 0 || h === 0) return []; \
             const ctx = canvas.getContext('2d'); \
             const data = ctx.getImageData(0, 0, w, h).data; \
             const step = Math.max(1, Math.floor(w / columns)); \
             const out = []; \
             for (let x = 0; x < w; x += step) { \
                 let top = -1, bottom = -1; \
                 for (let y = 0; y < h; y++) { \
                     if (data[(y * w + x) * 4 + 3] > 0) { \
                         if (top === -1) top = y; \
                         bottom = y; \
                     } \
                 } \
                 out.push([x / w, top === -1 ? -1 : top / h, bottom === -1 ? -1 : bottom / h]); \
             } \
             return out;";

        let value = self
            .inner
            .execute(
                script,
                vec![canvas.inner.to_json()?, serde_json::json!(columns)],
            )
            .await?;

        let read = value.json();
        let read = read.as_array().context("canvas column scan")?;
        let mut out = Vec::with_capacity(read.len());

        for row in read {
            let row = row.as_array().context("a canvas column")?;
            let field = |at: usize, name: &str| {
                row.get(at)
                    .and_then(serde_json::Value::as_f64)
                    .with_context(|| format!("a canvas column's {name}"))
            };
            out.push((field(0, "x")?, field(1, "top")?, field(2, "bottom")?));
        }

        Ok(out)
    }

    /// A waveform canvas's backing-buffer size in device pixels alongside its
    /// own CSS box and the browser's reported device pixel ratio, so a caller
    /// can check the three agree -- that the buffer is sized for the actual
    /// visible box and pixel density, not a fixed or stale guess.
    pub async fn canvas_size(&self, canvas: &TestElement) -> Result<CanvasSize> {
        let script = "const c = arguments[0]; const r = c.getBoundingClientRect(); \
             return [c.width, c.height, r.width, r.height, window.devicePixelRatio];";

        let value = self
            .inner
            .execute(script, vec![canvas.inner.to_json()?])
            .await?;
        let read = value.json();
        let read = read.as_array().context("canvas size read")?;
        let field = |at: usize, name: &str| {
            read.get(at)
                .and_then(serde_json::Value::as_f64)
                .with_context(|| format!("canvas size's {name}"))
        };

        Ok(CanvasSize {
            device_width: field(0, "device_width")?,
            device_height: field(1, "device_height")?,
            css_width: field(2, "css_width")?,
            css_height: field(3, "css_height")?,
            device_pixel_ratio: field(4, "device_pixel_ratio")?,
        })
    }

    /// Press the middle button over an element.
    pub async fn middle_click(&self, element: &TestElement) -> Result<()> {
        tracing::trace!("Middle-clicking an element");

        let script = "for (const type of ['mousedown', 'mouseup', 'auxclick']) {\
             arguments[0].dispatchEvent(new MouseEvent(type, \
             { button: 1, buttons: 4, bubbles: true, cancelable: true })); \
         }";

        self.inner
            .execute(script, vec![element.inner.to_json()?])
            .await?;

        Ok(())
    }

    /// Pan with a native middle-button drag, releasing the button at the end.
    pub async fn middle_drag_by(&self, element: &TestElement, dx: i64) -> Result<()> {
        use thirtyfour::common::command::Command;

        let actions = serde_json::json!([{
            "type": "pointer", "id": "pointer", "parameters": {"pointerType": "mouse"},
            "actions": [
                {"type": "pointerMove", "duration": 0, "origin": element.inner.to_json()?, "x": 0, "y": 0},
                {"type": "pointerDown", "button": 1},
                {"type": "pointerMove", "duration": 150, "origin": "pointer", "x": dx, "y": 0},
                {"type": "pointerUp", "button": 1}
            ]
        }]);
        self.inner
            .cmd(Command::PerformActions(actions.into()))
            .await?;
        Ok(())
    }

    /// Carry a held drag somewhere else without letting go of it.
    pub async fn move_held(&self, dx: i64, dy: i64) -> Result<()> {
        tracing::trace!(dx, dy, "Carrying a held drag");

        self.inner
            .action_chain()
            .move_by_offset(dx, dy)
            .perform()
            .await?;

        Ok(())
    }

    /// Let go of whatever [`TestElement::drag_by`] is holding.
    pub async fn drop_held(&self) -> Result<()> {
        tracing::trace!("Releasing a held drag");
        self.inner.action_chain().release().perform().await?;
        Ok(())
    }

    /// Cancel a captured pointer without releasing the test's held button, so
    /// a later mouse-up can prove that cancelled work is not committed.
    pub async fn cancel_pointer(&self, element: &TestElement) -> Result<()> {
        self.inner
            .execute(
                "arguments[0].dispatchEvent(new PointerEvent('pointercancel', { bubbles: true }));",
                vec![element.inner.to_json()?],
            )
            .await?;
        Ok(())
    }

    /// The same for a drag that was begun with `alt` held, which has to give
    /// the key back as well as the button.
    pub async fn drop_held_alt(&self) -> Result<()> {
        tracing::trace!("Releasing a held drag and the alt key with it");

        self.inner
            .action_chain()
            .release()
            .key_up(thirtyfour::Key::Alt)
            .perform()
            .await?;

        Ok(())
    }

    /// Whether what is drawn at one point of the page belongs to `selector` and
    /// nothing is standing over it. A frame says what is drawn somewhere but
    /// not what drew it, so a test measuring a window's own content has to be
    /// able to tell that content from whatever floats in front of it.
    ///
    /// Two questions, because one does not do. Hit testing says which element
    /// is uppermost at the point, which settles the ordinary case. But a menu,
    /// a drag ghost or a help bubble is drawn through a portal into the
    /// document body, over the top of a window and often wider than it, and a
    /// bubble takes no pointer events at all -- hit testing looks straight
    /// through it and answers with the window underneath. So anything portaled
    /// beside the application is asked separately whether it covers the point.
    ///
    /// The point is in the page's own pixels, not the frame's.
    pub async fn drawn_inside(&self, selector: &str, x: f64, y: f64) -> Result<bool> {
        tracing::trace!(selector, x, y, "Asking what is drawn at a point");

        let script = "const [selector, x, y] = arguments; \
             const host = document.querySelector(selector); \
             const found = document.elementFromPoint(x, y); \
             if (!host || !found || !host.contains(found)) return false; \
             for (const over of document.body.children) { \
                 if (over.contains(host) || host.contains(over)) continue; \
                 const box = over.getBoundingClientRect(); \
                 if (x >= box.left && x <= box.right && y >= box.top && y <= box.bottom) \
                     return false; \
             } \
             return true;";

        let value = self
            .inner
            .execute(
                script,
                vec![
                    serde_json::json!(selector),
                    serde_json::json!(x),
                    serde_json::json!(y),
                ],
            )
            .await?;

        Ok(value.json().as_bool().unwrap_or_default())
    }

    /// A screenshot of the whole page as the PNG the browser hands back, for a
    /// test that reads a frame rather than writing one out. Taken whether or
    /// not `E2E_SHOTS` is set, since an assertion that measures a frame has to
    /// have one on every run rather than only when somebody is looking.
    pub async fn screenshot_png(&self) -> Result<Vec<u8>> {
        tracing::trace!("Taking a screenshot");
        Ok(self.inner.screenshot_as_png().await?)
    }

    /// Write a screenshot of the whole page to `path`.
    pub async fn screenshot(&self, path: impl AsRef<std::path::Path>) -> Result<()> {
        std::fs::write(path, self.screenshot_png().await?)?;
        Ok(())
    }

    /// The same, into `$E2E_SHOTS/<name>.png`, and nothing at all when that is
    /// unset. Left in a test rather than added and removed, since it costs nothing
    /// on an ordinary run.
    ///
    /// **`E2E_SHOTS` is a directory, and it reads like a flag.** A relative one
    /// is taken under `target/e2e-shots`, where everything else the suite leaves
    /// behind goes — so `E2E_SHOTS=1`, which is what a hand types when it means
    /// *yes*, writes to `target/e2e-shots/1` rather than making a directory
    /// called `1` in whatever the test process's working directory happens to
    /// be. That was `crates/e2e`, and the screenshots sat in the checkout
    /// waiting for somebody's `git add -A`.
    ///
    /// ```text
    /// E2E_SHOTS=1 cargo test -p e2e -- faders::
    /// E2E_SHOTS=/tmp/shots cargo test -p e2e -- faders::
    /// ```
    pub async fn snapshot(&self, name: &str) -> Result<()> {
        let Some(dir) = std::env::var_os("E2E_SHOTS") else {
            return Ok(());
        };

        let dir = std::path::PathBuf::from(dir);

        let dir = match dir.is_absolute() {
            true => dir,
            false => crate::dist::target_dir()?.join("e2e-shots").join(dir),
        };

        std::fs::create_dir_all(&dir)?;

        let path = dir.join(format!("{name}.png"));
        tracing::info!(path = %path.display(), "Writing snapshot");
        self.screenshot(&path).await
    }

    /// Press the `index`th element matching `by`, re-finding it if the page
    /// moves underneath.
    pub async fn press_nth(&self, by: impl IntoBy, index: usize) -> Result<()> {
        let by = by.into_by();

        tracing::trace!(?by, index, "Pressing element");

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

    /// The same as [`TestDriver::press_nth`], right-handed. A context menu that
    /// belongs to a thing is opened on the thing itself, so there is no button
    /// to press and this is how a test reaches one.
    pub async fn context_press_nth(&self, by: impl IntoBy, index: usize) -> Result<()> {
        let by = by.into_by();

        tracing::trace!(?by, index, "Right-clicking element");

        let deadline = time::Instant::now() + self.wait_timeout;

        loop {
            let found = self.find_all(by.clone()).await?;

            if let Some(item) = found.get(index)
                && item.context_click().await.is_ok()
            {
                return Ok(());
            }

            if time::Instant::now() >= deadline {
                bail!(
                    "Timed out after {:?} right-clicking {by} at {index}",
                    self.wait_timeout
                );
            }

            time::sleep(POLL_INTERVAL).await;
        }
    }

    /// Read a browser-persisted setting without changing it.
    pub async fn local_storage(&self, key: &str) -> Result<Option<String>> {
        let value = self
            .inner
            .execute(
                "return localStorage.getItem(arguments[0]);",
                vec![serde_json::json!(key)],
            )
            .await?;
        Ok(value.json().as_str().map(str::to_owned))
    }

    /// Seed a persisted setting before mounting the component that reads it.
    pub async fn set_local_storage(&self, key: &str, value: &str) -> Result<()> {
        self.inner
            .execute(
                "localStorage.setItem(arguments[0], arguments[1]);",
                vec![serde_json::json!(key), serde_json::json!(value)],
            )
            .await?;
        Ok(())
    }

    /// Deny access for the current document, as when browser policy blocks storage.
    pub async fn block_local_storage(&self) -> Result<()> {
        self.inner.execute(
            "const script = document.createElement('script'); \
             script.textContent = `Object.defineProperty(window, 'localStorage', {configurable: true, get() { throw new DOMException('Storage blocked by test', 'SecurityError'); }});`; \
             document.documentElement.appendChild(script); script.remove();",
            vec![],
        ).await?;
        Ok(())
    }

    /// Reload the page, which is the only way to ask what the *server* holds.
    pub async fn reload(&self) -> Result<()> {
        tracing::trace!("Reloading the page");
        self.inner.refresh().await?;

        let _ = self.watch_for_errors().await;
        Ok(())
    }

    /// Open the page again with `query` in the address.
    pub async fn reopen_with(&self, query: &str) -> Result<()> {
        tracing::trace!(query, "Reopening the page");

        let mut url = self.inner.current_url().await?;
        url.set_query(Some(query));
        self.inner.goto(url.as_str()).await?;
        Ok(())
    }

    /// Run in a second tab showing `window`, then close it and return.
    pub async fn in_new_tab(
        &self,
        window: &str,
        run: impl AsyncFnOnce() -> Result<()>,
    ) -> Result<()> {
        self.in_new_context(window, true, run).await
    }

    /// Run in a second window showing `window`, then close it and return.
    pub async fn in_new_window(
        &self,
        window: &str,
        run: impl AsyncFnOnce() -> Result<()>,
    ) -> Result<()> {
        self.in_new_context(window, false, run).await
    }

    async fn in_new_context(
        &self,
        window: &str,
        tab: bool,
        run: impl AsyncFnOnce() -> Result<()>,
    ) -> Result<()> {
        let original = self.inner.window().await?;
        let url = self.inner.current_url().await?;
        let opened = if tab {
            self.inner.new_tab().await?
        } else {
            self.inner.new_window().await?
        };

        let result = async {
            self.inner.switch_to_window(opened.clone()).await?;
            self.set_window_size(WINDOW.0, WINDOW.1).await?;
            self.inner.goto(url.as_str()).await?;
            self.wait_window(window).await?;
            run().await?;
            match self.error_seen().await? {
                Some(threw) => bail!("the page threw: {threw}"),
                None => Ok(()),
            }
        }
        .await;

        let cleanup = async {
            self.inner.switch_to_window(opened).await?;
            self.inner.close_window().await?;
            self.inner.switch_to_window(original).await?;
            Ok(())
        }
        .await;

        match result {
            Ok(()) => cleanup,
            Err(error) => Err(with_cleanup(error, cleanup)),
        }
    }

    /// Wait for a visible window named by its `data-window` value.
    /// A second context restores the session's view, which may have no mixer
    /// to publish `page-mix`.
    pub async fn wait_window(&self, window: &str) -> Result<()> {
        let selector = By::Css(format!("[data-window='{window}']"));
        let arrived = self
            .wait_for(
                self.load_timeout,
                format_args!("window {window}"),
                async || {
                    for element in self
                        .find_all_within(self.load_timeout, selector.clone())
                        .await?
                    {
                        if element.visible().await.unwrap_or(false) {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                },
            )
            .await;

        if let Err(error) = arrived {
            bail!(
                "{error}{}",
                self.what_the_page_says().await.unwrap_or_default()
            );
        }

        self.watch_for_errors().await
    }

    /// Go to another livemix and wait for its mixer to be up.
    pub async fn visit(&self, url: &str) -> Result<String> {
        let was = self.inner.current_url().await?;

        tracing::trace!(url, %was, "Going to another mixer");

        self.inner.goto(url).await?;
        self.wait_page("page-mix").await?;

        Ok(was.to_string())
    }

    /// **Wait for `page` to have rendered everything it has.**
    ///
    /// `page-mix`, which is every caller, is published by a mix view rendering
    /// and by nothing else. A page that never claims it is therefore usually a
    /// page with no mix view open rather than a page that failed to start, and
    /// the report says so: the two look identical from here and are nothing
    /// alike to chase.
    pub async fn wait_page(&self, page: &str) -> Result<()> {
        tracing::trace!(page, "Waiting for page");

        let selector = format!("body[data-page='{page}']");

        let arrived = self
            .wait_for(self.load_timeout, format_args!("page {page}"), async || {
                Ok(!self
                    .find_all_within(self.load_timeout, By::Css(&selector))
                    .await?
                    .is_empty())
            })
            .await;

        if let Err(error) = arrived {
            let told = self.what_the_page_says().await.unwrap_or_default();
            let why = match told.contains("nothing has claimed the page yet") {
                true => format!(
                    "; nothing publishes '{page}' but a mix view rendering, so \
                     check one is open before reading for it"
                ),
                false => String::new(),
            };

            bail!("{error}{told}{why}");
        }

        self.watch_for_errors().await
    }

    /// **Close the window `window` names, and only it.** A window standing in
    /// a tab group is closed from its own tab, since the titlebar's close takes
    /// every tab in the group; one standing alone has only the titlebar's.
    /// `window` names the element carrying `data-window`, which is the tab in
    /// front.
    pub async fn close_window(&self, window: impl IntoBy) -> Result<()> {
        let by = window.into_by();

        tracing::trace!(?by, "Closing a window");

        let deadline = time::Instant::now() + self.wait_timeout;

        loop {
            if self.try_close_window(by.clone()).await.is_ok() {
                return Ok(());
            }

            if time::Instant::now() >= deadline {
                return self.try_close_window(by).await;
            }

            time::sleep(POLL_INTERVAL).await;
        }
    }

    async fn try_close_window(&self, by: By) -> Result<()> {
        let window = self.find_one_by(by).await?;
        let key = window.attr("data-window").await?;
        let tab = format!("[data-tab='{key}'] [data-test='tab-close']");

        let close = match window
            .find_all(By::Css(tab.as_str()))
            .await?
            .into_iter()
            .next()
        {
            Some(close) => close,
            None => window.find_one_by("[data-test='window-close']").await?,
        };

        close.click().await
    }

    /// Open one of the windows the toolbar offers, named by its `data-test`.
    pub async fn open_window(&self, test: &str) -> Result<()> {
        tracing::trace!(test, "Opening a window from the toolbar");

        self.press_nth("[data-test='toolbar-windows']", 0).await?;
        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await
    }

    /// Press one row of one of the windows menu's two runs — the mixers, or the
    /// control controllers — opening the menu and turning to that run first.
    pub async fn windows_run(&self, pane: &str, test: &str) -> Result<()> {
        tracing::trace!(pane, test, "Pressing a row of a windows menu run");

        self.open_windows_run(pane).await?;
        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await
    }

    /// Open the windows menu and turn it to one of its two runs, without
    /// pressing anything in it.
    pub async fn open_windows_run(&self, pane: &str) -> Result<()> {
        tracing::trace!(pane, "Turning the windows menu to a run");

        self.press_nth("[data-test='toolbar-windows']", 0).await?;
        self.press_nth(By::Css(format!("[data-test='{pane}']")), 0)
            .await
    }

    /// Make a mixer from the windows menu, which is where every one of them
    /// after the first comes from.
    pub async fn add_mixer(&self) -> Result<()> {
        self.windows_run("toolbar-mixers", "toolbar-add-mix").await
    }

    /// Make a control surface from the windows menu.
    pub async fn add_surface(&self) -> Result<()> {
        self.windows_run("toolbar-surfaces", "toolbar-add-surface")
            .await
    }

    /// Press one row of a strip's own menu, opening the menu first.
    pub async fn strip_menu(&self, button: impl IntoBy, index: usize, test: &str) -> Result<()> {
        tracing::trace!(index, test, "Pressing a row of a strip's menu");

        self.context_press_nth(button, index).await?;

        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await
    }

    /// Answer a picker: press the answer named `choice`, opening the button
    /// called `test` first where the answers are behind one.
    ///
    /// A `components::Select` keeps its answers behind a button, so they exist
    /// only while it is open. A `PageMenu` with room to stand open and a
    /// `ChoiceBar` never had a button at all, and their answers are on the page
    /// already. Which of the three is on screen is a matter of how wide the
    /// window got, so this asks rather than assumes.
    pub async fn choose(&self, test: &str, choice: &str) -> Result<()> {
        tracing::trace!(test, choice, "Answering a picker");

        let answer = format!("[data-test='select-option'][data-choice='{choice}']");

        if self.find_all(By::Css(answer.clone())).await?.is_empty() {
            self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
                .await?;
        }

        self.press_nth(By::Css(answer), 0).await
    }

    /// Bring a picker's answers into view without answering it, for a test that
    /// reads what is on offer. A no-op where they are already standing; see
    /// [`TestDriver::choose`].
    pub async fn open_choices(&self, test: &str) -> Result<()> {
        tracing::trace!(test, "Opening a picker");

        if !self
            .find_all(By::Css("[data-test='select-option']"))
            .await?
            .is_empty()
        {
            return Ok(());
        }

        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await
    }

    /// Bring the window whose tab reads `name` to the front of the box it
    /// shares, failing with the titles it did find when no tab carries it.
    ///
    /// **A narrowed window is titled after what it is narrowed to, not after
    /// the window.** A rules window aimed at one port reads as that port, so
    /// `raise_tab("Rules")` names nothing the moment it is narrowed -- and a
    /// raise that raises nothing leaves the test pressing at whatever window
    /// was in front, to fail several presses later on something unrelated.
    /// A title is also renamed and translated, neither of which moves the key
    /// underneath it, so a test that cares WHICH window it raised should ask
    /// for it by key: [`TestDriver::raise_tab_key`].
    ///
    /// A box wears tabs only while more than one window takes turns in it, so
    /// finding none at all is an answer too, and it is also a failure: the
    /// window asked for is not sharing a box with anything.
    ///
    /// **Two tabs answering to one title is refused, not won by the first.**
    /// A title is a description and several windows can share one -- every
    /// unnamed mixer is called *Mixer*, since that is what a mix view falls
    /// back to -- so the first match is a coin toss between windows rather
    /// than the window that was asked for. Ask by key where two of a kind can
    /// stand together.
    pub async fn raise_tab(&self, name: &str) -> Result<()> {
        tracing::trace!(name, "Raising a tabbed window by title");
        self.raise_tab_by("title", "titled", name).await
    }

    /// Bring the window whose tab is STAMPED `key` to the front of the box it
    /// shares, failing with the keys it did find when no tab carries it.
    ///
    /// **The key identifies the window; the title only describes it.**
    /// `render.rs` stamps every tab with `data-tab` from `window_key(kind)` --
    /// `rules:port:input1`, `mix:0`, `tracks` -- and that string survives the
    /// three things that move a title out from under a test: narrowing, which
    /// retitles a window after what it is aimed at; renaming; and translation.
    ///
    /// Prefer this wherever raising the WRONG window would still leave the
    /// test passing. Raising by position does that: `press_nth` on the tabs
    /// bails when the tab is missing, but a tab added or reordered in the box
    /// silently raises a different window and nothing fails.
    pub async fn raise_tab_key(&self, key: &str) -> Result<()> {
        tracing::trace!(key, "Raising a tabbed window by key");
        self.raise_tab_by("data-tab", "keyed", key).await
    }

    /// The one tab key beginning `prefix`, waited for and handed back.
    ///
    /// **Most keys name an id that was minted at run time**, so they cannot be
    /// written into a test: a rules window aimed at a port reads
    /// `rules:port:90PFlMmsczU` and reads something else on the next run. What
    /// IS stable is the shape of the key, so a test captures the whole key
    /// while the window is still unambiguous and raises by it afterwards --
    /// after a narrowing has gone stale, say, which is when nothing else about
    /// the window still identifies it.
    ///
    /// Two tabs sharing the prefix is a failure rather than a choice: picking
    /// one would be the coin toss raising by place already is.
    pub async fn tab_key(&self, prefix: &str) -> Result<String> {
        const TABS: &str = ".window-tabs .tab";

        tracing::trace!(prefix, "Reading a tab key");

        let deadline = time::Instant::now() + self.wait_timeout;

        loop {
            let found = self.find_all_attrs(TABS, "data-tab").await?;

            let mut hits = found.iter().filter(|one| one.starts_with(prefix));

            if let Some(one) = hits.next() {
                if let Some(other) = hits.next() {
                    bail!("two tabs are keyed {prefix:?}: {one:?} and {other:?}");
                }

                return Ok(one.clone());
            }

            if time::Instant::now() >= deadline {
                let saw = match found.is_empty() {
                    true => "no box here wears tabs at all".to_owned(),
                    false => format!(
                        "saw: {}",
                        found
                            .iter()
                            .map(|one| format!("{one:?}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                };

                bail!(
                    "Timed out after {:?}: no tab keyed {prefix:?}...; {saw}",
                    self.wait_timeout
                );
            }

            time::sleep(POLL_INTERVAL).await;
        }
    }

    /// The raise both of the above are: poll the box until some tab's `attr`
    /// reads `want`, and fail naming what the tabs did read.
    ///
    /// **Polling rather than one scan is deliberate.** A strict failure taken
    /// from a single scan made before the tabs had rendered would be a new
    /// flake at every one of these call sites, so the refusal is only spent
    /// once the wait is genuinely up.
    async fn raise_tab_by(&self, attr: &str, said: &str, want: &str) -> Result<()> {
        const TABS: &str = ".window-tabs .tab";

        let deadline = time::Instant::now() + self.wait_timeout;

        loop {
            let found = self.find_all_attrs(TABS, attr).await?;

            let mut hits = found
                .iter()
                .enumerate()
                .filter(|(_, one)| one.as_str() == want)
                .map(|(at, _)| at);

            if let Some(at) = hits.next() {
                // Two tabs answering to the same string is the coin toss this
                // helper exists to stop, so it is refused rather than won by
                // whichever is first. Waiting would not help: nothing renames
                // a window on its own, so a second match does not go away.
                if let Some(other) = hits.next() {
                    let keys = self.find_all_attrs(TABS, "data-tab").await?;

                    bail!(
                        "two tabs are {said} {want:?}, at {at} and {other}; \
                         a tab's key is what identifies one, and these are {keys:?}"
                    );
                }

                return self.press_nth(TABS, at).await;
            }

            if time::Instant::now() >= deadline {
                let saw = match found.is_empty() {
                    true => "no box here wears tabs at all".to_owned(),
                    false => format!(
                        "saw: {}",
                        found
                            .iter()
                            .map(|one| format!("{one:?}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                };

                bail!(
                    "Timed out after {:?}: no tab {said} {want:?}; {saw}",
                    self.wait_timeout
                );
            }

            time::sleep(POLL_INTERVAL).await;
        }
    }

    /// Press a key with nothing in particular focused, the way a hand does when
    /// it has just opened something with the pointer.
    pub async fn press_key(&self, key: Key) -> Result<()> {
        tracing::trace!(?key, "Pressing a key");
        self.inner.action_chain().send_keys(key).perform().await?;
        Ok(())
    }

    /// Hold a real WebDriver key across observations, rather than sending a
    /// down/up pair too quickly for a meter frame to show it.
    pub async fn hold_key(&self, key: char) -> Result<()> {
        self.inner.action_chain().key_down(key).perform().await?;
        Ok(())
    }

    pub async fn release_key(&self, key: char) -> Result<()> {
        self.inner.action_chain().key_up(key).perform().await?;
        Ok(())
    }

    /// **Every match's attribute, read in one pass.** Reading them one handle
    /// at a time is how a test goes stale against a window that redraws on the
    /// meter frame: the elements it is holding are replaced between two reads
    /// and the second one throws.
    pub async fn find_all_attrs(&self, selector: &str, attr: &str) -> Result<Vec<String>> {
        let script = format!(
            "return Array.from(document.querySelectorAll({})) \
             .map(n => n.getAttribute({}) ?? '')",
            serde_json::to_string(selector)?,
            serde_json::to_string(attr)?,
        );

        let read = self.inner.execute(script, Vec::new()).await?;

        Ok(read
            .json()
            .as_array()
            .map(|rows| {
                rows.iter()
                    .map(|row| row.as_str().unwrap_or_default().to_owned())
                    .collect()
            })
            .unwrap_or_default())
    }

    /// **Where every match sits down the page, with the attribute that names
    /// it, in one pass.** A band is a top and a height, which is all two things
    /// drawn in different columns have to agree about.
    ///
    /// Measuring a hundred elements one handle at a time is a round trip each
    /// for the attribute and another for the box, which is a test that runs out
    /// of time rather than one that fails. A node the browser is not drawing has
    /// no box and is left out, so a count is also an answer to what is shown.
    pub async fn bands(&self, selector: &str, attr: &str) -> Result<Vec<(String, f64, f64)>> {
        let script = format!(
            "return Array.from(document.querySelectorAll({})) \
             .filter(n => n.getClientRects().length > 0) \
             .map(n => [n.getAttribute({}) ?? '', \
             n.getBoundingClientRect().top, n.getBoundingClientRect().height])",
            serde_json::to_string(selector)?,
            serde_json::to_string(attr)?,
        );

        let read = self.inner.execute(script, Vec::new()).await?;
        let read = read.json();

        let rows = read.as_array().context("a list of bands")?;
        let mut bands = Vec::with_capacity(rows.len());

        for row in rows {
            let row = row.as_array().context("a band")?;

            bands.push((
                row.first()
                    .and_then(|name| name.as_str())
                    .unwrap_or_default()
                    .to_owned(),
                row.get(1).and_then(|top| top.as_f64()).context("a top")?,
                row.get(2)
                    .and_then(|height| height.as_f64())
                    .context("a height")?,
            ));
        }

        Ok(bands)
    }

    /// Dispatch a named key on a focused element, including keys WebDriver cannot encode.
    pub async fn press_key_on(&self, selector: &str, key: &str) -> Result<()> {
        let script = format!(
            "const at = document.querySelector({}); \
             if (!at) throw new Error('No element for keyboard press'); \
             at.focus(); at.dispatchEvent(new KeyboardEvent('keydown', \
             {{ key: {}, bubbles: true, cancelable: true }}));",
            serde_json::to_string(selector)?,
            serde_json::to_string(key)?,
        );
        self.inner.execute(script, Vec::new()).await?;
        Ok(())
    }

    /// **Press a key on one element with `control` held**, which is how undo,
    /// redo and select-all are reached.
    ///
    /// Dispatched on the element so the press lands where the test says. The
    /// event carries the `code` a real letter key does, since the toolbar's
    /// document listener reads the code and a press without one would never
    /// reach it.
    pub async fn press_key_with_ctrl(&self, selector: &str, key: &str) -> Result<()> {
        tracing::trace!(selector, key, "Pressing a key with control held");

        let code = match key.chars().collect::<Vec<_>>().as_slice() {
            [c] if c.is_ascii_alphabetic() => format!("Key{}", c.to_ascii_uppercase()),
            _ => key.to_owned(),
        };

        let script = format!(
            "const at = document.querySelector({}); \
             if (at) {{ at.focus(); at.dispatchEvent(new KeyboardEvent('keydown', \
             {{ key: {}, code: {}, ctrlKey: true, bubbles: true, cancelable: true }})); }}",
            serde_json::to_string(selector)?,
            serde_json::to_string(key)?,
            serde_json::to_string(&code)?,
        );

        self.inner.execute(script, Vec::new()).await?;
        Ok(())
    }

    /// **Press a key on one element with shift held**, dispatched for the
    /// same reason [`Self::press_key_with_ctrl`] is.
    pub async fn press_key_with_shift(&self, selector: &str, key: &str) -> Result<()> {
        tracing::trace!(selector, key, "Pressing a key with shift held");

        let script = format!(
            "const at = document.querySelector({}); \
             if (at) {{ at.focus(); at.dispatchEvent(new KeyboardEvent('keydown', \
             {{ key: {}, shiftKey: true, bubbles: true, cancelable: true }})); }}",
            serde_json::to_string(selector)?,
            serde_json::to_string(key)?,
        );

        self.inner.execute(script, Vec::new()).await?;
        Ok(())
    }

    /// Take keyboard focus off whatever has it, so the next key lands on the
    /// page rather than on a control.
    pub async fn blur(&self) -> Result<()> {
        tracing::trace!("Blurring the focused element");

        self.inner
            .execute(
                "document.activeElement && document.activeElement.blur();",
                Vec::new(),
            )
            .await?;

        Ok(())
    }

    /// Which answer of a menu has focus, as its `data-choice`, and `None` where
    /// nothing is focused or what is carries no name.
    pub async fn focused_choice(&self) -> Result<Option<String>> {
        self.focused_attr("data-choice").await
    }

    /// The same, for a menu whose rows are named by `data-test`: a strip's,
    /// which is a run of `Block`s and where each of them is a different control.
    pub async fn focused_test(&self) -> Result<Option<String>> {
        self.focused_attr("data-test").await
    }

    /// The same, for whatever control has the keyboard: a knob and a fader are
    /// named by the control they stand for and by nothing else.
    pub async fn focused_control(&self) -> Result<Option<String>> {
        self.focused_attr("data-control").await
    }

    pub async fn focused_attr(&self, name: &str) -> Result<Option<String>> {
        let found = self
            .inner
            .execute(
                &format!(
                    "return document.activeElement \
                     && document.activeElement.getAttribute('{name}')"
                ),
                Vec::new(),
            )
            .await?;

        Ok(found.json().as_str().map(str::to_owned))
    }

    /// Put down whatever menus are up, however many stand inside each other.
    ///
    /// **A press reaches every menu where a click reaches one.** Each menu
    /// listens for `Escape` on the document, so one press puts down all of
    /// them; the catchers are siblings once they are portalled, so pressing the
    /// page behind them lands on whichever is topmost and strands the rest.
    /// That is why this asks by key and asks again while any menu is left: an
    /// editor opened from inside a menu is two to put down, and a menu that
    /// answers the first press costs nothing for the second look.
    ///
    /// This keys off the open `<menu>` itself rather than `.context-catcher`:
    /// a non-modal `ContextMenu` never renders a catcher, but it always
    /// renders the menu. `PageMenu`'s own standing `<menu class="page-menu">`
    /// is excluded, since that one is never something to put down.
    pub async fn close_menu(&self) -> Result<()> {
        tracing::trace!("Closing whatever menus are up");

        self.wait_until("every menu to come down", async || {
            if self
                .find_all(By::Css("menu:not(.page-menu)"))
                .await?
                .is_empty()
            {
                return Ok(true);
            }

            self.press_key(Key::Escape).await?;
            Ok(false)
        })
        .await
    }

    common!();
}

/// An isolated server with platform audio disabled. The internal engine is
/// opt-in; synthetic UI fixtures otherwise keep their seeded readings.
pub struct Session {
    tx: oneshot::Sender<()>,
    midi: tokio::sync::mpsc::Sender<(api::PortId, Vec<u8>)>,
    app: JoinHandle<Result<livemix::Exit>>,
    port: u16,
    db: livemix::Db,
    /// The desk's own take storage, kept in memory -- the same handle
    /// `Application` was built on, not a copy. A test can write to it before
    /// the session starts (through `seeded`'s callback) or reach in and write
    /// or overwrite a take's bytes after the desk is already running, e.g. to
    /// corrupt a take that was imported cleanly and prove what plays or
    /// rebuilds against a file that fails to read.
    storage: std::sync::Arc<livemix::storage::Memory>,
    logs: std::sync::Arc<livemix::logging::Memory>,
    internal_audio: bool,
    fixtures: std::sync::OnceLock<tempfile::TempDir>,
    peer: Option<Box<Session>>,
    stopped_peer: Option<(
        u16,
        livemix::Db,
        bool,
        std::sync::Arc<livemix::logging::Memory>,
    )>,
    /// Lets a scenario hold back the *next* connection's own ports and buses
    /// -- see [`Self::defer_next_channels`].
    channels: livemix::DeferrableChannels,
    /// Puts recordings into the desk's Library; see [`Self::add_take`].
    library: livemix::LibraryFixture,
    /// Links latency devices to the desk; see [`Self::link_latency_devices`].
    latency: livemix::LatencyFixture,
    protocol_version: Option<u32>,
    protocol_probe: bool,
}

impl Session {
    /// Start a livemix, serving the suite's own frontend.
    pub(crate) async fn new(setup: crate::harness::Setup) -> Result<Self> {
        let peer = match setup.peer {
            true => Some(Box::pin(Session::new(crate::harness::Setup::default())).await?),
            false => None,
        };

        let listener = TcpListener::bind("127.0.0.1:0").await?;

        let port = listener.local_addr()?.port();

        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut db = livemix::Db::open(format!("file:e2e-{id}-{port}?mode=memory&cache=shared"))
            .context("opening this session's database")?;

        if !setup.desk {
            db = db.without_default_desk();
        }

        if !setup.tutorial {
            db = db.without_tutorial();
        }

        if setup.timings {
            db.store_cache(api::ConfigField::Timings, Self::timings()?)
                .await
                .context("seeding a timing history")?;
        }

        let protocol_version = Some(api::PROTOCOL_VERSION);
        let protocol_probe = false;
        let logs = std::sync::Arc::new(livemix::logging::Memory::new());
        let (tx, app, midi, storage, (channels, library, latency)) = Self::spawn(
            listener,
            db.clone(),
            setup,
            protocol_version,
            protocol_probe,
            logs.clone(),
        );

        Ok(Self {
            tx,
            midi,
            app,
            port,
            db,
            storage,
            logs,
            internal_audio: setup.internal_audio,
            fixtures: std::sync::OnceLock::new(),
            peer: peer.map(Box::new),
            stopped_peer: None,
            channels,
            library,
            latency,
            protocol_version,
            protocol_probe,
        })
    }

    /// Start one livemix on an already-bound socket and an already-open
    /// database.
    fn spawn(
        listener: TcpListener,
        db: livemix::Db,
        setup: crate::harness::Setup,
        protocol_version: Option<u32>,
        protocol_probe: bool,
        logs: std::sync::Arc<livemix::logging::Memory>,
    ) -> (
        oneshot::Sender<()>,
        JoinHandle<Result<livemix::Exit>>,
        tokio::sync::mpsc::Sender<(api::PortId, Vec<u8>)>,
        std::sync::Arc<livemix::storage::Memory>,
        (
            livemix::DeferrableChannels,
            livemix::LibraryFixture,
            livemix::LatencyFixture,
        ),
    ) {
        let (tx, rx) = oneshot::channel::<()>();

        let (nodes, ports) = match setup.graph {
            true => Self::graph(),
            false => (Vec::new(), Vec::new()),
        };

        let (midi_tx, midi_rx) = tokio::sync::mpsc::channel(16);

        let (app, storage) = livemix::testing::seeded(listener, db, |storage| {
            if setup.retired {
                let _ = storage.write(
                    &livemix::testing::retired_path(Self::RETIRED),
                    &Self::wav(44_100, 4_410),
                );
            }
        });
        let app = app.with_logging(logs);
        let app = if setup.internal_audio {
            app.with_internal_audio()
        } else {
            app.without_audio()
        };
        let app = app
            .with_device_health(if setup.timings {
                Self::devices()
            } else {
                Vec::new()
            })
            .with_graph(nodes, ports)
            .with_midi(match (setup.midi, setup.mcu) {
                (true, _) => Self::midi(),
                (_, true) => Self::mcu_midi(),
                _ => Vec::new(),
            })
            .with_midi_mappings(match setup.mapped {
                true => Self::mappings(),
                false => Vec::new(),
            })
            .with_controllers(
                match (setup.mcu, setup.controllers || setup.midi || setup.mapped) {
                    (true, _) => Self::mcu_controllers(),
                    (_, true) => Self::controllers(),
                    _ => Vec::new(),
                },
            )
            .with_controller_ports(
                match (setup.mcu, setup.controllers || setup.midi || setup.mapped) {
                    (true, _) => Self::mcu_controller_ports(),
                    (_, true) => Self::controller_ports(),
                    _ => Vec::new(),
                },
            )
            .with_live_midi(midi_rx)
            .with_serve_dir(dist::dist().expect("the frontend was built once for this run"));
        let app = livemix::testing::with_protocol_handshake(app, protocol_version, protocol_probe);

        let channels = app.deferrable_channels();
        let library = app.library_fixture();
        let latency = app.latency_fixture();

        let app = app.with_shutdown(async move {
            let _ = rx.await;
            livemix::Exit::Quit
        });

        (
            tx,
            tokio::spawn(async move { app.run().await }),
            midi_tx,
            storage,
            (channels, library, latency),
        )
    }

    /// A run of DSP windows with something in it worth charting.
    fn timings() -> Result<Vec<u8>> {
        const WINDOWS: u64 = 120;

        const FAULT_AT: u64 = WINDOWS - 20;
        const DISK_FAULT_AT: u64 = WINDOWS - 10;
        const CLOCK_FAULT_AT: u64 = WINDOWS - 30;

        let device = |name: &str, role, at: u64| api::DeviceWindow {
            device: name.to_owned(),
            role,
            period: 480,
            buffer: 960,
            slack: Some(320 - (at.min(200) as u32)),
            short: u64::from(role == api::Role::Sink && at == FAULT_AT),
            late: 0,
            discontinuities: 0,
            missed: 0,
            dropped: 0,
            starved: 0,
        };

        let samples = (0..WINDOWS)
            .map(|at| api::TimingSample {
                sum: 400_000 + at * 1_000,
                sum_squares: (400_000 + at * 1_000) * (400_000 + at * 1_000),
                count: 1,
                min: 400_000 + at * 1_000,
                max: 400_000 + at * 1_000,
                health: api::HealthEvent {
                    output_xruns: u64::from(at == FAULT_AT),
                    track_overruns: u64::from(at == DISK_FAULT_AT),
                    drift_dropped: u64::from(at == CLOCK_FAULT_AT),
                    ..api::HealthEvent::default()
                },
                devices: vec![
                    device(Self::PLAYBACK, api::Role::Sink, at),
                    device(Self::CAPTURE, api::Role::Source, at),
                ],
            })
            .collect::<Vec<_>>();

        api::TimingsHistoryEvent { first: 0, samples }
            .to_storage()
            .context("encoding the seeded timing history")
    }

    /// The two endpoints the seeded history is about, named the way a real one
    /// is: what a *link* calls it, which on Windows is a GUID and here is a
    /// string nobody would mistake for a label a person chose.
    pub const PLAYBACK: &'static str = "e2e-playback";
    pub const CAPTURE: &'static str = "e2e-capture";

    /// What the backend would say those two are doing, as totals since they were
    /// opened.
    fn devices() -> Vec<api::DeviceHealth> {
        let device = |device: &str, role| api::DeviceHealth {
            device: device.to_owned(),
            role,
            period: 480,
            buffer: 960,
            short: u64::from(role == api::Role::Sink),
            late: 0,
            discontinuities: 0,
            missed: 0,
            dropped: 0,
            starved: 0,
            slack: Some(120),
        };

        vec![
            device(Self::PLAYBACK, api::Role::Sink),
            device(Self::CAPTURE, api::Role::Source),
        ]
    }

    /// What the bridge on a Linux machine calls itself, and the two devices
    /// hanging off it in [`Session::graph`].
    pub const BRIDGE: &'static str = "Midi-Bridge";
    pub const KEYBOARD: &'static str = "Minilab3";
    pub const THROUGH: &'static str = "Midi Through";

    /// A device on a node of its own, publishing one endpoint: the run with
    /// nothing to open. See [`Session::graph`].
    pub const SYNTH: &'static str = "Pro-800";

    /// A graph with a MIDI keyboard in it, as `pw-dump` reports one.
    fn graph() -> (Vec<api::GraphNode>, Vec<api::GraphPort>) {
        let node = api::GraphNode {
            id: api::GlobalId::new(51),
            props: [
                ("node.name", Self::BRIDGE),
                ("object.serial", "1051"),
                ("factory.id", "18"),
                ("client.id", "36"),
            ]
            .into_iter()
            .collect(),
        };

        let solo = api::GraphNode {
            id: api::GlobalId::new(61),
            props: [
                ("node.name", Self::SYNTH),
                ("object.serial", "1061"),
                ("factory.id", "18"),
                ("client.id", "42"),
            ]
            .into_iter()
            .collect(),
        };

        let mut ports = Vec::new();

        let mut port =
            |id: u32, node: api::GlobalId, direction, group: &str, name: String, alias: String| {
                ports.push(api::GraphPort {
                    id: api::GlobalId::new(id),
                    node,
                    direction,
                    props: [
                        ("format.dsp".to_owned(), "8 bit raw midi".to_owned()),
                        ("port.group".to_owned(), group.to_owned()),
                        ("port.name".to_owned(), name),
                        ("port.alias".to_owned(), alias),
                        ("object.serial".to_owned(), format!("{}", 1000 + id)),
                        ("port.id".to_owned(), format!("{}", id - 51)),
                    ]
                    .into_iter()
                    .collect(),
                });
            };

        let mut at = 52;

        for (host, group, device, endpoints) in [
            (node.id, "client_14", Self::THROUGH, &["Port-0"][..]),
            (
                node.id,
                "client_28",
                Self::KEYBOARD,
                &["MIDI", "MCU/HUI"][..],
            ),
            (solo.id, "client_31", Self::SYNTH, &["MIDI"][..]),
        ] {
            for endpoint in endpoints {
                for (direction, side) in [
                    (api::Direction::Input, "playback"),
                    (api::Direction::Output, "capture"),
                ] {
                    port(
                        at,
                        host,
                        direction,
                        group,
                        format!("{device}: {endpoint} ({side})"),
                        format!("{device}:{device} {endpoint}"),
                    );

                    at += 1;
                }
            }
        }

        (vec![node, solo], ports)
    }

    /// The two control ports [`Session::midi`] speaks on.
    /// The take a `retired` run finds already set aside. There is no way to
    /// make one through the browser: retiring follows recording.
    pub const RETIRED: &'static str = "20260101T000000-e2e.wav";

    pub const KEYS: api::PortId = api::PortId::new(0x11);
    pub const PADS: api::PortId = api::PortId::new(0x22);

    /// The controller the seeded traffic arrives on, and what
    /// [`Session::mappings`] binds against.
    pub const CONTROLLER: api::ControllerId = api::ControllerId::new(0x33);

    /// A second controller, so that grouping is provable rather than assumed.
    pub const PAD_CONTROLLER: api::ControllerId = api::ControllerId::new(0x44);

    /// What two controllers would have sent, in the order they sent it.
    fn midi() -> Vec<(api::PortId, Vec<u8>)> {
        let mut out = Vec::new();

        for value in [10, 40, 100] {
            out.push((Self::KEYS, vec![0xb0, 7, value]));
        }

        out.push((Self::KEYS, vec![0x90, 60, 96]));
        out.push((Self::KEYS, vec![0x80, 60, 0]));

        out.push((Self::PADS, vec![0x91, 36, 127]));
        out
    }

    /// The control port a Mackie Control surface speaks on, and the controller
    /// that reads it.
    pub const SURFACE: api::PortId = api::PortId::new(0x55);
    pub const SURFACE_CONTROLLER: api::ControllerId = api::ControllerId::new(0x66);

    /// **What a surface sends, in the two shapes that used to read as bytes.**
    fn mcu_midi() -> Vec<(api::PortId, Vec<u8>)> {
        vec![
            (Self::SURFACE, vec![0x90, 0x5e, 0x7f]),
            (Self::SURFACE, vec![0xe2, 0x68, 0x36]),
        ]
    }

    /// The one controller [`Session::mcu_midi`] arrives on, read in the surface's
    /// own protocol. That setting is the whole of what the decoding hangs on:
    /// nothing in the bytes says a note is the play key.
    fn mcu_controllers() -> Vec<(api::ControllerId, api::Controller)> {
        vec![(
            Self::SURFACE_CONTROLLER,
            api::Controller {
                name: Some("Surface".to_owned()),
                protocol: api::MidiProtocol::Mcu,
                ..api::Controller::default()
            },
        )]
    }

    /// The controllers the seeded traffic arrives on: one per seeded port.
    fn controllers() -> Vec<(api::ControllerId, api::Controller)> {
        let named = |name: &str| api::Controller {
            name: Some(name.to_owned()),
            protocol: api::MidiProtocol::Raw,
            ..api::Controller::default()
        };

        vec![
            (Self::CONTROLLER, named("Keys")),
            (Self::PAD_CONTROLLER, named("Pads")),
        ]
    }

    /// **The ports those controllers are heard on.** A controller does not name
    /// its ports; a port names the controllers that read it, so the two lists
    /// are given separately and the desk joins them.
    fn mcu_controller_ports() -> Vec<(api::PortId, api::Direction, api::ControllerId)> {
        vec![(
            Self::SURFACE,
            api::Direction::Input,
            Self::SURFACE_CONTROLLER,
        )]
    }

    /// The same for the two raw controllers the seeded traffic arrives on.
    fn controller_ports() -> Vec<(api::PortId, api::Direction, api::ControllerId)> {
        vec![
            (Self::KEYS, api::Direction::Input, Self::CONTROLLER),
            (Self::PADS, api::Direction::Input, Self::PAD_CONTROLLER),
        ]
    }

    /// A control already mapped to a knob; see `Setup::mapped`.
    fn mappings() -> Vec<(api::MidiBindingId, api::MidiMapping)> {
        vec![(
            api::MidiBindingId::new(0x51),
            api::MidiMapping {
                controller: Self::CONTROLLER,
                control: api::ControlAddress::Global {
                    control: api::GlobalControl::MidiPanic,
                },
                trigger: api::Trigger {
                    channel: 0,
                    controller: 7,
                    note: false,
                    mcu: None,
                    raw: false,
                },
                mode: api::MidiMode::Absolute,
                takeover: api::Takeover::default(),
                range: None,
                enabled: true,
            },
        )]
    }

    /// Say that a device sent these bytes, now.
    pub async fn send_midi(&self, device: api::PortId, data: &[u8]) -> Result<()> {
        self.midi
            .send((device, data.to_vec()))
            .await
            .map_err(|_| anyhow::anyhow!("livemix stopped before it could be sent to"))
    }

    /// Where the browser is pointed for this session.
    pub(crate) fn url(&self) -> String {
        format!("http://localhost:{}", self.port)
    }

    /// Quit the session, and the peer beside it if there is one.
    pub(crate) async fn quit(self) -> Result<()> {
        let _ = self.tx.send(());
        self.app.await??;

        if let Some(peer) = self.peer {
            Box::pin(peer.quit()).await?;
        }

        Ok(())
    }

    /// Where this session is listening, which is what a *peer* is told: the far
    /// end of a link is reached by address rather than by URL.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The second livemix, for a test that asked for one.
    pub fn peer(&self) -> &Session {
        self.peer.as_deref().expect("this test asked for no peer")
    }

    /// The key another livemix has to present to join this one.
    pub async fn peer_key(&self) -> Result<String> {
        let deadline = time::Instant::now() + Duration::from_secs(5);

        loop {
            if let Some(key) = self.db.peer_config().await?.and_then(|config| config.key) {
                return Ok(key);
            }

            if time::Instant::now() >= deadline {
                bail!("the server generated no key to be joined with");
            }

            time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Stop the peer, leaving this session running.
    pub async fn stop_peer(&mut self) -> Result<()> {
        let Some(peer) = self.peer.take() else {
            return Ok(());
        };

        self.stopped_peer = Some((
            peer.port,
            peer.db.clone(),
            peer.internal_audio,
            peer.logs.clone(),
        ));
        Box::pin(peer.quit()).await
    }

    /// Cut this session's own server without ending the test, so a request in
    /// flight when it happens is genuinely refused rather than merely slow.
    /// `crate::web::serve` runs every connection inline in the same future as
    /// the rest of `Application::run`, so dropping it this way — the same
    /// shutdown signal `quit` sends — takes the browser's live connection down
    /// with it rather than just closing the listener to new ones.
    pub async fn stop_server(&mut self) -> Result<()> {
        let (placeholder_tx, _placeholder_rx) = oneshot::channel::<()>();
        let old_tx = std::mem::replace(&mut self.tx, placeholder_tx);
        let _ = old_tx.send(());

        let old_app = std::mem::replace(
            &mut self.app,
            tokio::spawn(async { Ok(livemix::Exit::Quit) }),
        );

        old_app.await??;
        Ok(())
    }

    /// Pick the version the next server instance identifies itself with.
    /// `None` simulates a desk from before protocol handshakes existed.
    pub fn set_protocol_version(&mut self, version: Option<u32>) {
        self.protocol_version = version;
        self.protocol_probe = version != Some(api::PROTOCOL_VERSION);
    }

    /// How many input and output ports the desk has persisted.
    pub async fn port_count(&self) -> Result<usize> {
        livemix::testing::port_count(&self.db).await
    }

    /// Start this session's server again, on the address and the database it
    /// had — the browser's own reconnect logic picks the channel back up.
    pub async fn start_server(&mut self) -> Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", self.port))
            .await
            .context("binding this session's own address again")?;

        // Only the runtime mode survives; one-shot graph/device fixtures must
        // not be replayed over the state this session has since changed.
        let (tx, app, midi, storage, (channels, library, latency)) = Self::spawn(
            listener,
            self.db.clone(),
            crate::harness::Setup {
                internal_audio: self.internal_audio,
                ..Default::default()
            },
            self.protocol_version,
            self.protocol_probe,
            self.logs.clone(),
        );

        self.tx = tx;
        self.app = app;
        self.midi = midi;
        self.storage = storage;
        self.channels = channels;
        self.library = library;
        self.latency = latency;

        Ok(())
    }

    /// Start the peer again, on the address and the database it had.
    pub async fn start_peer(&mut self) -> Result<()> {
        let (port, db, internal_audio, logs) = self
            .stopped_peer
            .take()
            .context("no peer has been stopped to start again")?;

        let listener = TcpListener::bind(("127.0.0.1", port))
            .await
            .context("binding the peer's own address again")?;

        let (tx, app, midi, storage, (channels, library, latency)) = Self::spawn(
            listener,
            db.clone(),
            crate::harness::Setup {
                internal_audio,
                ..Default::default()
            },
            Some(api::PROTOCOL_VERSION),
            false,
            logs.clone(),
        );

        self.peer = Some(Box::new(Session {
            tx,
            midi,
            app,
            port,
            db,
            storage,
            logs,
            internal_audio,
            fixtures: std::sync::OnceLock::new(),
            peer: None,
            stopped_peer: None,
            channels,
            library,
            latency,
            protocol_version: Some(api::PROTOCOL_VERSION),
            protocol_probe: false,
        }));

        Ok(())
    }

    /// This session's configuration database.
    pub fn db(&self) -> &livemix::Db {
        &self.db
    }

    /// The desk's own take storage. Write to it before the session starts
    /// (through the setup used to build it) or reach in and write or
    /// overwrite a take's bytes once the desk is already running -- e.g. to
    /// corrupt a take that imported cleanly and prove what plays or rebuilds
    /// against a file that fails to read, something the import picker itself
    /// refuses to let onto a lane in the first place.
    pub fn storage(&self) -> &livemix::storage::Memory {
        &self.storage
    }

    /// The desk's own log source, retained across a server restart. Fixtures
    /// write known entries directly, independently of diagnostic tracing.
    pub fn logs(&self) -> &livemix::logging::Memory {
        &self.logs
    }

    /// **Hold back the next connection's own ports and buses**, so a page
    /// that has not yet been navigated to -- or a [`TestDriver::reload`] that
    /// has not yet been asked for -- mounts against a world that is otherwise
    /// fully stated but bare of channels, exactly as a slow reconnect would
    /// leave it. Call [`livemix::ArmedChannels::release`] on the handle once
    /// whatever was asked to mount against that empty world has been
    /// observed, to let its slower sync land the way it eventually would on
    /// its own.
    ///
    /// Holds only the very next connection: an unrelated navigation made
    /// beforehand syncs immediately, and nothing later is held back unless
    /// this is called again.
    pub fn defer_next_channels(&self) -> livemix::ArmedChannels {
        self.channels.arm()
    }

    /// Write a 16-bit mono WAV of `frames` frames somewhere the *browser* can
    /// **One second of 16-bit mono, as bytes.** A take a test can hand to livemix
    /// has to be a readable WAV: what is set aside is a recording, and putting
    /// one back reads it.
    fn wav(rate: u32, frames: u32) -> Vec<u8> {
        let bytes = 2 * frames;

        let mut wav = Vec::with_capacity(44 + bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&bytes.to_le_bytes());

        for n in 0..frames {
            let sample = ((n % 2_000) as i32 * 16 - 16_000) as i16;
            wav.extend_from_slice(&sample.to_le_bytes());
        }

        wav
    }

    /// open it, and answer where it landed.
    pub fn write_wav(&self, name: &str, rate: u32, frames: u32) -> Result<std::path::PathBuf> {
        let wav = Self::wav(rate, frames);

        if self.fixtures.get().is_none() {
            let _ = self.fixtures.set(tempfile::tempdir()?);
        }

        let dir = self
            .fixtures
            .get()
            .context("making somewhere to put a fixture")?;

        let path = dir.path().join(name);
        std::fs::write(&path, &wav)?;
        Ok(path)
    }

    /// **Bring a WAV into the desk's Library**, as Import would, and answer
    /// the recording it became. `name` is where it is filed and what it is
    /// called: `Drums/Kick.wav` is `Kick` in the folder `Drums`.
    pub fn add_take(&self, name: &str, rate: u32, frames: u32) -> Result<api::RecordingId> {
        let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as u64;
        self.add_take_as(
            api::RecordingId::random(),
            stem,
            folder,
            started,
            rate,
            frames,
        )
    }

    /// The same, as the recording `id`, called `name` in `folder` and started
    /// at `started` in epoch milliseconds.
    pub fn add_take_as(
        &self,
        id: api::RecordingId,
        name: &str,
        folder: &str,
        started: u64,
        rate: u32,
        frames: u32,
    ) -> Result<api::RecordingId> {
        self.library
            .add(id, &Self::wav(rate, frames), name, folder, started)?;
        Ok(id)
    }

    /// **Report the desk's first output as linked to `devices`**, each a
    /// node name and a description, the way the audio backend would. The
    /// report lasts until the server stops.
    pub fn link_latency_devices(&self, devices: &[(&str, &str)]) -> Result<()> {
        self.latency.link(devices)
    }

    /// **Put a WAV straight into the desk's takes folder** at `name`, which
    /// no recording names, and answer where it is: how a take an earlier desk
    /// set aside is laid out.
    pub fn put_take(&self, name: &str, rate: u32, frames: u32) -> Result<std::path::PathBuf> {
        use livemix::Storage;

        let path = std::path::Path::new(livemix::testing::TRACKS).join(name);
        self.storage.write(&path, &Self::wav(rate, frames))?;
        Ok(path)
    }

    /// Where recording `id`'s audio is kept in the desk's storage.
    pub fn take_path(&self, id: api::RecordingId) -> std::path::PathBuf {
        livemix::testing::take_path(id)
    }

    /// **A MIDI take of `notes` notes, five seconds apart**, written where the
    /// import picker can reach it. Struck harder as they climb, so a test can
    /// tell which note it is looking at from its velocity as well as from its
    /// pitch.
    ///
    /// Five seconds because a note has to be worth aiming a pointer at: the
    /// timeline opens on a minute, and a take a second long is twenty pixels of
    /// lane with five notes inside it.
    pub fn write_midi(&self, name: &str, notes: u8) -> Result<std::path::PathBuf> {
        const RATE: u32 = 48_000;
        const STEP: u64 = MIDI_STEP_SECONDS * RATE as u64;

        let mut messages = Vec::new();

        for step in 0..notes {
            let at = u64::from(step) * STEP;
            let pitch = MIDI_LOW + step;

            messages.push((at, [0x90, pitch, 40 + step * 10], 3usize));
            messages.push((at + STEP / 2, [0x80, pitch, 0], 3));
        }

        let messages = messages
            .iter()
            .map(|(at, data, len)| (*at, livemix::testing::MIDI_1_0, &data[..*len]))
            .collect::<Vec<_>>();

        let take = livemix::testing::midi_take(RATE, &messages)?;

        if self.fixtures.get().is_none() {
            let _ = self.fixtures.set(tempfile::tempdir()?);
        }

        let dir = self
            .fixtures
            .get()
            .context("making somewhere to put a fixture")?;

        let path = dir.path().join(name);
        std::fs::write(&path, &take)?;
        Ok(path)
    }
}

/// The lowest note a seeded MIDI take carries, which is middle C.
pub const MIDI_LOW: u8 = 60;

/// **How many seconds apart a seeded take's notes are struck**, each sounding
/// for half of that. It is what lets a test read the timeline's own scale off
/// the drawing instead of assuming a rate or a window width.
pub const MIDI_STEP_SECONDS: u64 = 5;

pub trait IntoBy {
    fn into_by(self) -> By;
}

impl IntoBy for &str {
    #[inline]
    fn into_by(self) -> By {
        By::Css(self)
    }
}

/// A selector that was built rather than written out: `pick(kind)`,
/// `slot(kind)` and the rest, which are how a test names a control whose
/// `data-test` carries an identifier in it.
impl IntoBy for &String {
    #[inline]
    fn into_by(self) -> By {
        By::Css(self.as_str())
    }
}

impl IntoBy for By {
    #[inline]
    fn into_by(self) -> By {
        self
    }
}
