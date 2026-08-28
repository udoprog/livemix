use std::fmt::Write;
use std::panic::AssertUnwindSafe;
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};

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

pub use self::driver::Engine;

use self::driver::Driver;

pub mod prelude {
    pub use anyhow::{Context, Result, anyhow, bail, ensure};
    pub use thirtyfour::prelude::*;

    /// The two things every test is handed, so its signature can be written
    /// without a `use` per file saying so.
    pub use crate::{Session, TestDriver};
}

/// One browser, kept for as long as there are tests to run in it.
///
/// **The expensive thing here is the browser starting**, and nothing in a test's
/// setup requires a fresh one: each test is served by a livemix of its own on a
/// port of its own, and a port is a *different origin*, so the page, its state
/// and even its local storage are new the moment the browser is pointed at it.
/// Starting one per test was three quarters of the suite's wall clock spent
/// proving that a browser can start.
///
/// What does have to be undone between tests is what the last one did to the
/// window, which is [`Self::reset`]. A test that leaves the browser in a state
/// this cannot answer for is a test that failed, and the harness throws the
/// browser away on a failure rather than handing the next test something it
/// cannot describe.
pub(crate) struct Browser {
    webdriver: Driver,
    driver: TestDriver,
    /// Whatever the WebDriver server has said since it was last read, kept here
    /// so the buffers are not reallocated per test.
    stdout: String,
    stderr: String,
}

impl Browser {
    /// Start a WebDriver server and the one browser it drives.
    ///
    /// **Which browser is the run's to decide and not any test's**; see
    /// [`crate::driver`]. The same is true of whether it is drawn where somebody
    /// can watch it, which is why both are asked here rather than carried
    /// through every test body to reach the one line that wants them.
    pub(crate) async fn open() -> Result<Self> {
        let engine = crate::harness::engine();

        let mut stdout = String::new();
        let webdriver = Driver::new(engine, &mut stdout).await?;

        tracing::info!(
            "{} address: {:?}",
            webdriver.engine().driver(),
            webdriver.address
        );

        let caps = engine.capabilities(crate::harness::headed())?;

        let driver = WebDriver::new(&format!("http://{}", webdriver.address), caps).await?;

        Ok(Self {
            webdriver,
            driver: TestDriver {
                inner: driver,
                wait_timeout: WAIT_TIMEOUT,
                load_timeout: LOAD_TIMEOUT,
            },
            stdout,
            stderr: String::new(),
        })
    }

    /// Put the window back the way a test expects to find it and go to `url`.
    ///
    /// The size is set every time rather than only after the tests that change
    /// it: a test that reads a layout has to be told what room it has, and
    /// "whatever the last test left" is exactly the sort of dependence between
    /// tests that a shared browser could otherwise introduce.
    async fn reset(&mut self, url: &str) -> Result<()> {
        self.driver.set_window_size(WINDOW.0, WINDOW.1).await?;
        self.driver.inner.goto(url).await?;
        Ok(())
    }

    /// Take the browser and its driver down.
    pub(crate) async fn close(mut self) -> Result<()> {
        let result = self.driver.inner.quit().await;
        self.webdriver.kill().await?;
        _ = self.webdriver.wait().await?;
        result?;
        Ok(())
    }
}

/// The window every test starts with; see [`Browser::reset`].
const WINDOW: (u32, u32) = (1600, 1000);

/// Start a livemix for one test, run it, and take the server down again.
///
/// The browser is the caller's and outlives this; the server does not. A test
/// asks what livemix is holding, so it has to be holding nothing to begin with,
/// and there is no way to empty one that is as certain as not having started it
/// yet.
pub(crate) async fn run_one(
    browser: &mut Browser,
    start: crate::harness::Start,
    setup: crate::harness::Setup,
) -> Result<()> {
    let mut session = Session::new(setup).await?;

    let mut errors = String::new();

    let result = match browser.reset(&session.url()).await {
        Ok(()) => drive_one(browser, &mut session, start).await,
        Err(error) => Err(error),
    };

    let session_result = session.quit().await;

    if let Err(error) = result {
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

    if !errors.is_empty() {
        return Err(anyhow!("{errors}"));
    }

    Ok(())
}

/// The test itself, against a deadline and with the driver's output being read
/// the whole time.
///
/// **A panic is caught and answered as a failure**, never re-raised: a test that
/// panics must still give its server and its browser back, and an unwind out of
/// here skips both. See the `Ok(Err(..))` arm below for what that cost.
async fn drive_one(
    browser: &mut Browser,
    session: &mut Session,
    start: crate::harness::Start,
) -> Result<()> {
    let mut timeout = pin!(time::sleep(TEST_TIMEOUT));

    // Taken apart rather than borrowed whole: the test holds the driver for as
    // long as it runs, and the WebDriver server's pipes have to be read the
    // whole time or they fill up and stop the process writing into them.
    let Browser {
        webdriver,
        driver,
        stdout,
        stderr,
    } = browser;

    // What to call it in the log, which is the one place the engine is worth
    // naming: two runs of the suite on one machine differ in exactly this.
    let name = webdriver.engine().driver();

    let outcome = {
        let task = AssertUnwindSafe(start(driver, session)).catch_unwind();
        let mut task = pin!(task);

        loop {
            tokio::select! {
                _ = timeout.as_mut() => {
                    break Err("test timed out");
                }
                result = task.as_mut() => {
                    break Ok(result);
                }
                result = webdriver.io(stdout, stderr) => {
                    let (a, b) = result?;

                    if a == 0 && b == 0 {
                        break Err("the WebDriver server's output ended");
                    }

                    if !stdout.is_empty() {
                        tracing::trace!("{name} stdout: {}", stdout.trim());
                    }

                    if !stderr.is_empty() {
                        tracing::warn!("{name} stderr: {}", stderr.trim());
                    }
                }
            }
        }
    };

    match outcome {
        // **Asked after the test rather than during it.** What the page throws
        // arrives whenever the browser gets round to the callback, so a check
        // written into a test would be a check of whatever had landed by then;
        // asked once at the end, everything the run provoked has been delivered.
        //
        // Only when the test itself passed: a test that failed has an answer
        // already, and a panic in the page is very often what a failing test
        // was about to report in its own words.
        Ok(Ok(Ok(()))) => match driver.error_seen().await? {
            Some(threw) => bail!("the page threw: {threw}"),
            None => Ok(()),
        },
        Ok(Ok(result)) => result,
        // **Reported, not re-raised.** This used to `resume_unwind` here, which
        // is *before* the teardown rather than after it whatever the comment
        // above said: the unwind leaves `run_one` without giving the session
        // back and leaves `harness::worker` without calling `Browser::close`,
        // so thirtyfour drops a live `WebDriver` and falls back to a
        // synchronous teardown that blocks the whole run until the driver times
        // the session out — two minutes, for one `assert!`. The livemix that
        // test was running against leaks with it.
        //
        // Nothing is lost by answering instead: the default hook has already
        // printed the panic and its location to stderr by the time the payload
        // gets here, and a panicked test is a failed test, which the report
        // knows how to say.
        Ok(Err(panicked)) => bail!("the test panicked: {}", panic_message(&panicked)),
        Err(error) => bail!(error),
    }
}

/// What a caught panic said, for the one line the report has room for.
///
/// The two shapes `panic!` produces and nothing else: a literal is a `&str` and
/// a formatted message is a `String`. Anything else is a payload livemix did not
/// write.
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
///
/// Short enough that a settled page is not held up by the wait, long enough that
/// a page which is still moving is not asked hundreds of times about it.
const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// How long any one observation of a page that is already up may take to agree.
///
/// A render and a websocket round trip, which is milliseconds on a quiet
/// machine, but a whole binary's tests run at once, each with a browser and a
/// server of its own, and this has to cover the worst of them rather than the
/// average. It is only ever reached by a wait that is *not* going to agree, so
/// what generosity here costs is how long a genuine failure takes to report,
/// and what stinginess costs is a suite that fails on whichever test was
/// unlucky.
const WAIT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the *first* look at a page may take, which is a different quantity
/// entirely: it covers Firefox starting, the bundle being fetched, the wasm
/// being compiled and the websocket connecting, none of which has happened yet
/// when [`TestDriver::wait_page`] is called and all of which is over by the time
/// anything else is.
///
/// The whole binary's tests run at once, each with a browser and a server of its
/// own, so what this has to cover is the worst of them and not the average.
/// Judging startup by the deadline meant for an interaction is what made the
/// suite fail in a different subset every run, on whichever tests happened to be
/// last to get the machine.
const LOAD_TIMEOUT: Duration = Duration::from_secs(15);

/// The cap on one test, after which it is reported as hung rather than as
/// whatever it was waiting for.
///
/// Comfortably past [`LOAD_TIMEOUT`], so that a page which never loads is
/// reported by the wait that was actually watching for it; a cap that fires
/// first turns every diagnosis into "test timed out".
const TEST_TIMEOUT: Duration = Duration::from_secs(30);

macro_rules! common {
    () => {
        /// Repeat `condition` until it holds, or the wait timeout passes.
        ///
        /// Every look a test takes is a snapshot of a page that is still moving:
        /// a response may not have arrived, and Yew may not have rendered what
        /// did. The application used to announce when it was safe to look, which
        /// put test scaffolding in production code and answered a different
        /// question from the one being asked: *something* happened, rather than
        /// *this* is now true. Repeating the look until it agrees needs neither.
        pub async fn wait_until(
            &self,
            what: impl std::fmt::Display,
            condition: impl AsyncFnMut() -> Result<bool>,
        ) -> Result<()> {
            self.wait_for(self.wait_timeout, what, condition).await
        }

        /// [`Self::wait_until`] against a deadline of the caller's choosing.
        ///
        /// One caller asks for anything but the ordinary deadline:
        /// [`TestDriver::wait_page`], which is waiting on a browser starting
        /// rather than on a page rendering. See [`LOAD_TIMEOUT`].
        async fn wait_for(
            &self,
            timeout: Duration,
            what: impl std::fmt::Display,
            mut condition: impl AsyncFnMut() -> Result<bool>,
        ) -> Result<()> {
            let deadline = time::Instant::now() + timeout;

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

            tracing::trace!(?by, ?expected, "Waiting for texts");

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

            tracing::trace!(?by, expected, "Waiting for count");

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

            tracing::trace!(?by, "Finding one element");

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
        tracing::trace!("Clicking element");
        self.inner.click().await?;
        Ok(())
    }

    /// Rest the pointer on the element without pressing anything.
    ///
    /// The one way to say *a hand has arrived here* with a pointer, which is
    /// what [`TestElement::focus`] says with a keyboard. A control that is only
    /// offered while something is hovered — the cross on a background tab — is
    /// otherwise not reachable at all: the driver refuses to click what the
    /// page says is not there to be clicked, which is exactly the answer the
    /// page is meant to give until a hand arrives.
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
    ///
    /// The two presses have to arrive close enough together for the browser to
    /// make a `dblclick` of them, which is what an action chain does and two
    /// clicks in a row do not promise.
    pub async fn double_click(&self) -> Result<()> {
        tracing::trace!("Double-clicking element");

        // See `context_click`: an action chain is aimed at a point, and a point
        // is only reachable once it is on screen.
        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .double_click_element(&self.inner)
            .perform()
            .await?;

        Ok(())
    }

    /// Right-click the element.
    ///
    /// The one gesture in the application that is not a plain press: a
    /// right-click over any control is what puts it on a control controller. It
    /// goes through an action chain because that is the only way to say *which*
    /// button, and it is aimed at the element rather than at a point so the
    /// press lands where the control is however the controller has been arranged.
    pub async fn context_click(&self) -> Result<()> {
        tracing::trace!("Context-clicking element");

        // Brought on screen first. An ordinary click is aimed at an element and
        // the driver scrolls to it on the way; an action chain is aimed at a
        // *point*, and a control that has been scrolled past inside a panel is a
        // point outside the viewport, which is refused outright rather than
        // scrolled to.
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
    ///
    /// Two chains rather than one, because what a drag is worth testing for is
    /// what it draws *while it is happening*: the ghost of where a tab would
    /// land, the mark in a column, the box that says it can be joined. A single
    /// chain ending in a release performs the whole gesture between two frames
    /// and there is nothing left to look at.
    ///
    /// The pointer stays down until [`TestDriver::drop_held`], which is the
    /// other half of it. WebDriver keeps its input state per session, so the two
    /// commands are one gesture.
    pub async fn drag_by(&self, dx: i64, dy: i64) -> Result<()> {
        tracing::trace!(dx, dy, "Dragging element");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .move_to_element_center(&self.inner)
            .click_and_hold()
            // Past whatever threshold the controller uses before a press becomes a
            // drag, then to where the drop is being aimed. One move is enough
            // for the application; two is what a hand does, and is what keeps
            // this honest if the threshold ever moves.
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
    ///
    /// `text()` is the *rendered* text and answers nothing at all for an element
    /// the browser does not consider displayed, which a heading over an empty
    /// section can be. `textContent` is what the element says regardless.
    pub async fn prop(&self, name: &str) -> Result<String> {
        tracing::trace!(name, "Getting element property");
        Ok(self.inner.prop(name).await?.unwrap_or_default())
    }

    /// One of the element's DOM *attributes*, or the empty string when it has
    /// none.
    ///
    /// The attribute and not the property: what the markup says is what the
    /// application wrote there, which for the `data-` names is the whole point
    /// of writing them.
    pub async fn attr(&self, name: &str) -> Result<String> {
        tracing::trace!(name, "Getting element attribute");
        Ok(self.inner.attr(name).await?.unwrap_or_default())
    }

    /// Bring the element into view.
    ///
    /// What a hand would have done to read it. Only ever for *looking* — a test
    /// that had to scroll before it could assert would be a test of the
    /// scrollbar; this is here so a snapshot shows the thing it was taken of.
    pub async fn scroll_into_view(&self) -> Result<()> {
        tracing::trace!("Scrolling element into view");
        self.inner.scroll_into_view().await?;
        Ok(())
    }

    /// Put keyboard focus here without pressing anything.
    ///
    /// The one way to say *a hand has arrived* without also saying *and pressed
    /// it*, which is what tells a control answering a key apart from one that
    /// only ever answered a click.
    pub async fn focus(&self) -> Result<()> {
        tracing::trace!("Focusing element");
        self.inner.focus().await?;
        Ok(())
    }

    /// Where this element is on screen, and how big it is.
    ///
    /// **The one thing about a page a selector cannot ask.** Everything else
    /// here is asked of an element by name; a drop is aimed at a *place*, so a
    /// test about where one lands has to know where two elements are with
    /// respect to each other — which is what [`TestElement::drag_by`] takes.
    pub async fn rect(&self) -> Result<ElementRect> {
        tracing::trace!("Measuring element");
        Ok(self.inner.rect().await?)
    }

    /// One of the element's *computed* CSS properties.
    ///
    /// What the browser resolved, not what the stylesheet says: the question a
    /// test asks about a style is almost always whether the cascade arrived
    /// where it was meant to, and reading the rule back would be asking the
    /// stylesheet to agree with itself.
    pub async fn css(&self, name: &str) -> Result<String> {
        tracing::trace!(name, "Getting element style");
        Ok(self.inner.css_value(name).await?)
    }

    /// The element's `value` property.
    ///
    /// The property and not the attribute: a range input's position is only
    /// ever the former, because nothing writes a moved fader back into the
    /// markup it was rendered from.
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
    ///
    /// The attribute rather than a class, because it is the one an assistive
    /// technology reads: a control whose selected state is only a colour is one
    /// this cannot assert on and a screen reader cannot either.
    pub async fn pressed(&self) -> Result<bool> {
        Ok(self.prop("ariaPressed").await? == "true")
    }

    /// Whether the control can be worked at all.
    ///
    /// A control the controller has taken out of reach is a real answer — a bar
    /// refusing to leave a window with nothing in it, a button with nothing to
    /// act on — and it is one nothing else here can ask: a disabled control is
    /// present, named and visible, and only the browser knows a press would do
    /// nothing.
    pub async fn enabled(&self) -> Result<bool> {
        Ok(self.inner.is_enabled().await?)
    }

    common!();
}

/// Wrapper for `WebDriver` which adds convenience methods for testing.
pub struct TestDriver {
    inner: WebDriver,
    wait_timeout: Duration,
    /// What the first look at a page gets, which is not the same quantity as
    /// what a look at one that is up gets. See [`LOAD_TIMEOUT`].
    load_timeout: Duration,
}

impl TestDriver {
    /// Resize the browser window.
    ///
    /// Layout bugs of the "does not fill the space" kind only show when there
    /// *is* space, so a test for one has to make some: at the default size the
    /// mixer's own controls happen to come to about the height of the window,
    /// and a controller that is sized by its content looks identical to one that
    /// is sized by its window.
    pub async fn set_window_size(&self, width: u32, height: u32) -> Result<()> {
        tracing::trace!(width, height, "Sizing the window");
        self.inner.set_window_rect(0, 0, width, height).await?;
        Ok(())
    }

    /// Turn the wheel over an element.
    ///
    /// **Dispatched rather than performed.** WebDriver has a wheel input source
    /// and this client does not expose it, so the event is made and delivered in
    /// the page. Everything above the browser's own delivery is the real thing:
    /// it reaches the same listener a hand's wheel reaches, through the same
    /// bubbling, carrying the `deltaY` a notch is read off — which is what these
    /// gestures are made of (`crate::wheel::Notch` in the frontend).
    ///
    /// The one thing it cannot say is whether the page scrolled instead, since
    /// nothing scrolls a page that was never really scrolled. What it does catch
    /// is a wheel that reaches nothing at all, which is the failure a control
    /// taking the wheel actually has.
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

    /// Start watching for anything the page throws.
    ///
    /// **Injected as a `<script>`, and answered through the DOM**, because a
    /// WebDriver script does not run in the page. Firefox gives a driver's
    /// script its own realm with an Xray view of `window`: a listener added
    /// there never sees the page's `error` events, and a property written there
    /// is an expando the page cannot see — so a watcher written the obvious way
    /// collects nothing and passes whatever it is asked, which is worse than no
    /// watcher at all.
    ///
    /// A `<script>` element appended to the document runs in the page's own
    /// realm. What it writes back is an *attribute*, for the same reason
    /// `data-page` is one: the DOM is the one thing both realms see the same
    /// way.
    ///
    /// Only what escaped: an exception a handler catches is livemix answering
    /// for itself, and is no business of a test that is asking whether anything
    /// went unanswered.
    pub async fn watch_for_errors(&self) -> Result<()> {
        tracing::trace!("Listening for uncaught errors in the page");

        // **Installed once per page, however often this is called.** Every test
        // calls `wait_page`, and some call it again after a reload; a second
        // injection into the same document is a second `const` of the same name
        // in the page's own realm, which throws a `SyntaxError` — and the
        // watcher would then report *itself*, which is the one thing it must
        // never do. The mark it leaves is what says it is already there, and a
        // reload takes both the mark and the listeners with it.
        let script = "if (!document.body.hasAttribute('data-watching')) { \
                 document.body.setAttribute('data-watching', ''); \
                 const inject = document.createElement('script'); \
                 inject.textContent = `\
                     const say = what => document.body.setAttribute( \
                         'data-threw', String(what).slice(0, 300)); \
                     window.addEventListener('error', e => say(e.message)); \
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
    ///
    /// Best-effort by design: every one of these can fail on a document that is
    /// too broken to answer, and a diagnostic that panics while explaining a
    /// panic is worse than the timeout it replaced. The caller drops the error
    /// and reports what it managed to get.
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
    ///
    /// **Dispatched, not performed**, for the reason [`Self::wheel`] is: HTML5
    /// drag-and-drop has no WebDriver input source, and the native pointer
    /// events a real drag is made of are not turned into `dragstart` by every
    /// browser — Firefox least of all. Everything above the browser's own
    /// delivery is real: the same listeners, the same bubbling, the same
    /// `DataTransfer` carried from the source to the target.
    ///
    /// The four events a drop is made of, in the order a hand makes them. The
    /// `dragover` is what a target answers to say it will take the drop, and it
    /// is the one the controller reads to say where the carry would land — so it
    /// goes out before the drop rather than being folded into it.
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

    /// Pin whatever scrolls this element sideways to the far end of its travel.
    ///
    /// **The nearest ancestor that actually scrolls**, found by asking rather
    /// than named by the caller: which box holds the overflow is the very thing
    /// a test about scrolling is asking after, and a selector here would be the
    /// test agreeing with the stylesheet by construction.
    ///
    /// `scroll_into_view` is not this. That one stops as soon as the element is
    /// visible, which is short of the end of the travel — and the end is where a
    /// scroll container's trailing padding either exists or turns out never to
    /// have been reachable.
    pub async fn scroll_to_far_end(&self, element: &TestElement) -> Result<()> {
        tracing::trace!("Scrolling an element's box to the end of its travel");

        // **Asked of the computed style, not of `scrollWidth` alone.** An
        // element with `overflow: visible` reports the width of what is hanging
        // out of it too, so a walk that only compared the two would stop at the
        // first box the content is wider than — which is the box that does *not*
        // scroll, and setting `scrollLeft` on one of those does nothing at all,
        // silently.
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

    /// Press the middle button over an element.
    ///
    /// **Dispatched rather than performed**, for [`Self::wheel`]'s reason: this
    /// client's action chain names the left and right buttons and not the
    /// middle one. The whole gesture is delivered — the press, the release and
    /// the `auxclick` the browser makes of the pair — because a controller that
    /// answers the middle button answers it in two places at once: the press,
    /// which is where a drag would otherwise start and where the browser's own
    /// autoscroll is armed, and the click, which is where the thing is done.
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

    /// Carry a held drag somewhere else without letting go of it.
    ///
    /// **What a drag is worth testing is what it draws while it is happening**,
    /// and a gesture that can only ever be aimed once cannot say that a controller
    /// *stopped* offering something. Aiming at a window's body and then at its
    /// titlebar is one continuous carry in a hand, and taking it apart into two
    /// drags asks two questions where the interesting one is the difference.
    ///
    /// On the driver rather than on an element, for [`Self::drop_held`]'s
    /// reason: by now the pointer is over something else entirely.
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
    ///
    /// On the driver rather than on an element, because by now the pointer is
    /// over something else entirely — which is the point of the drag.
    pub async fn drop_held(&self) -> Result<()> {
        tracing::trace!("Releasing a held drag");
        self.inner.action_chain().release().perform().await?;
        Ok(())
    }

    /// Write a screenshot of the whole page to `path`.
    ///
    /// **For looking at, not for asserting on.** Nothing in the suite compares
    /// images: a pixel comparison fails on a font, a scrollbar and a machine
    /// rather than on the thing being tested. This is here so that a layout
    /// question — is that box actually covering what is behind it — can be
    /// answered by looking, which is the only way some of them can be.
    pub async fn screenshot(&self, path: impl AsRef<std::path::Path>) -> Result<()> {
        let png = self.inner.screenshot_as_png().await?;
        std::fs::write(path, png)?;
        Ok(())
    }

    /// The same, into `$E2E_SHOTS/<name>.png`, and nothing at all when that is
    /// unset.
    ///
    /// A call to this is left in a test rather than added and taken out again:
    /// the layout it is asking about is the reason the test exists, and the next
    /// person with the same question should be able to answer it by setting a
    /// variable rather than by writing the call. It costs nothing on an ordinary
    /// run, which is what makes leaving it in honest.
    ///
    /// ```text
    /// E2E_SHOTS=/tmp/shots cargo test -p e2e -- faders::
    /// ```
    pub async fn snapshot(&self, name: &str) -> Result<()> {
        let Some(dir) = std::env::var_os("E2E_SHOTS") else {
            return Ok(());
        };

        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir)?;

        let path = dir.join(format!("{name}.png"));
        tracing::info!(path = %path.display(), "Writing snapshot");
        self.screenshot(&path).await
    }

    /// Press the `index`th element matching `by`, re-finding it if the page
    /// moves underneath.
    ///
    /// The counterpart of [`Self::wait_until`] for *doing* something rather than
    /// looking at something, and it exists for the same reason: every look a
    /// test takes is a snapshot of a page that is still moving, and so is every
    /// press. An element is found, the controller re-renders, and the click lands on
    /// a handle the browser has already replaced, which WebDriver reports as a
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

    /// Reload the page, which is the only way to ask what the *server* holds.
    ///
    /// Everything a browser shows after an edit is its own local copy (the
    /// server never reports a change back to the client that made it), so a
    /// test that never reloads cannot tell a stored setting from one that only
    /// ever existed on screen.
    pub async fn reload(&self) -> Result<()> {
        tracing::trace!("Reloading the page");
        self.inner.refresh().await?;

        // **Watched again straight away, because a reload takes the watcher
        // with it.** Every other install happens from `wait_page`, which runs
        // once the page is already up -- so an application that dies while it is
        // *booting* had nobody listening, and the only thing this suite could
        // report was that the page never arrived.
        //
        // Here rather than at the top of `wait_page` for the same reason: by
        // the time that call gives up, fifteen seconds of console have gone by
        // unheard. `refresh` returns on the load event and the application boots
        // after it, so this lands in between.
        //
        // Best-effort: a document too broken to take the script is one this has
        // nothing to say about anyway, and a reload that failed to be watched
        // must not fail the reload.
        let _ = self.watch_for_errors().await;
        Ok(())
    }

    /// Open the page again with `query` in the address.
    ///
    /// **The one thing a test can hand the application before it connects.**
    /// There is no router, so the query says nothing about what is on screen;
    /// what it says is how this page was *opened*, which is where a fact the
    /// connection itself needs — the format it speaks — has to be stated. See
    /// `web`'s `query` module.
    ///
    /// Built off the address the browser is already on, so it stays on the
    /// server this test was given: every test has a livemix of its own on a port
    /// of its own, and a helper that spelled one out would be one that could
    /// name somebody else's.
    pub async fn reopen_with(&self, query: &str) -> Result<()> {
        tracing::trace!(query, "Reopening the page");

        let mut url = self.inner.current_url().await?;
        url.set_query(Some(query));
        self.inner.goto(url.as_str()).await?;
        Ok(())
    }

    /// Go to another livemix and wait for its mixer to be up.
    ///
    /// **The one place a test drives a machine other than its own**, and it is
    /// for the one thing that cannot be seen from one: a link is two mixers, and
    /// what each of them draws of the other is only assertable by looking at
    /// both. Every other test stays on the server it was given — see
    /// [`TestDriver::reopen_with`], which is built off the address the browser is
    /// already on for exactly that reason.
    ///
    /// Answers the address it *left*, so the caller can come back without having
    /// been told where it was.
    pub async fn visit(&self, url: &str) -> Result<String> {
        let was = self.inner.current_url().await?;

        tracing::trace!(url, %was, "Going to another mixer");

        self.inner.goto(url).await?;
        self.wait_page("page-mix").await?;

        Ok(was.to_string())
    }

    /// Wait for `page` to have rendered everything it has.
    ///
    /// Read straight off the document body, which the page writes itself into
    /// once it has drawn with the state it was given (see `web`'s `e2e` module).
    /// An attribute rather than a script hook: it is state and not an event, so
    /// there is no notification to be waiting on the wrong side of, and it can
    /// be read in devtools like anything else on the page.
    ///
    /// The one wait given [`LOAD_TIMEOUT`] rather than the ordinary one: it is
    /// the only one that is waiting for a browser to start rather than for a
    /// page that is up to agree.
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

        // **A page that never arrives has to say something about why**, and
        // until this it said only that it had not arrived.
        //
        // The watcher below is installed once the page *is* up, so an
        // application that dies while it is booting -- a panic in a component
        // being restored, say -- takes the watcher with it and leaves this
        // suite with nothing to report but a timeout. That is exactly the
        // failure worth the most explanation and the one that had the least:
        // see the control-port item in TODO.md, which was bisected by hand over
        // an afternoon because this line said "timed out" and nothing else.
        //
        // Read straight off the document rather than through the watcher, so it
        // answers on a page the watcher never reached: what `data-page` says (a
        // different page, or nothing at all), whether anything was mounted under
        // the root, and whatever a surviving watcher did catch.
        if let Err(error) = arrived {
            let told = self.what_the_page_says().await.unwrap_or_default();
            bail!("{error}{told}");
        }

        // **Every test watches, because every test can be the one that provokes
        // it.** A callback that panics is not a rendering difference — nothing
        // on the page changes, and a suite that only looked at what it was
        // asserting would go on passing while the console filled up. Here rather
        // than in each test because this is the one call they all make, and a
        // watcher somebody has to remember is one that is not watching wherever
        // it was forgotten. See `Self::watch_for_errors`, and `drive_one`, which
        // is what asks afterwards.
        self.watch_for_errors().await
    }

    // There is no `navigate_to`, because there is nothing to navigate. Every
    // page this used to reach is a window in the workspace now, opened from the
    // toolbar or from the strip that owns it, so a test presses the same
    // thing a hand would.

    /// Open one of the windows the toolbar offers, named by its `data-test`.
    ///
    /// Two presses rather than one: the toolbar carries a single button now,
    /// and the windows it can open are rows of the menu behind it. A helper
    /// rather than the pair written out at each of the dozen call sites,
    /// because the shape of that gesture is exactly the sort of thing that
    /// changes again.
    ///
    /// Both presses go through [`Self::press_nth`], which re-finds what it is
    /// pressing: the menu is rendered through the portal after the button's own
    /// render, so the row can appear a frame later than the press that asked
    /// for it.
    pub async fn open_window(&self, test: &str) -> Result<()> {
        tracing::trace!(test, "Opening a window from the toolbar");

        self.press_nth("[data-test='toolbar-windows']", 0).await?;
        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await
    }

    /// Press one row of one of the windows menu's two runs — the mixers, or the
    /// control controllers — opening the menu and turning to that run first.
    ///
    /// Three presses rather than two, because a mixer and a controller are things
    /// somebody *made* and outlive the windows they are drawn in: the row naming
    /// each leads into the run of them rather than making another. `pane` is the
    /// row that leads in (`toolbar-mixers` / `toolbar-surfaces`) and `test` is the
    /// row inside it.
    ///
    /// A helper for the reason [`Self::open_window`] is: where that line is
    /// drawn has moved once already, and a dozen call sites should not each have
    /// to be told.
    pub async fn windows_run(&self, pane: &str, test: &str) -> Result<()> {
        tracing::trace!(pane, test, "Pressing a row of a windows menu run");

        self.open_windows_run(pane).await?;
        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await
    }

    /// Open the windows menu and turn it to one of its two runs, without
    /// pressing anything in it.
    ///
    /// For a test that reads the run rather than acting on it — how many mixers
    /// are listed, what colours their swatches are — and for one that presses a
    /// row it has to find first.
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
    ///
    /// A strip is a column the width of a fader, so everything about it that is
    /// *set once and left* — what it is, where it is wired, what feeds it, its
    /// polarity, trim, balance and tap points — is a press further in. This is
    /// that pair of presses, and it is a helper for the reason
    /// [`Self::open_window`] is: where the line between the two is drawn will
    /// move again, and a dozen call sites should not each have to be told.
    ///
    /// `button` names the strip's own menu button and `index` says which of them
    /// — whatever a caller already uses to tell one strip from another, CSS or
    /// XPath. The **row** is found without any of that in front of it: a menu is
    /// drawn through the portal at the root of the document rather than inside
    /// whatever opened it, so nothing in one is a descendant of the strip it
    /// belongs to, and only one strip's menu is ever up.
    pub async fn strip_menu(&self, button: impl IntoBy, index: usize, test: &str) -> Result<()> {
        tracing::trace!(index, test, "Pressing a row of a strip's menu");

        self.press_nth(button, index).await?;

        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await
    }

    /// Answer a `components::Select`: open the button called `test` and press
    /// the answer named `choice`.
    ///
    /// **A closed choice is two presses now** — one button showing the answer,
    /// with the rest in the menu it opens — and where the line between them
    /// falls is the sort of thing that will move again, which is what makes this
    /// a helper for the reason [`Self::strip_menu`] is one.
    ///
    /// The answer is found without the button in front of it: a menu is drawn
    /// through the portal at the root of the document, and only one is ever up.
    pub async fn choose(&self, test: &str, choice: &str) -> Result<()> {
        tracing::trace!(test, choice, "Answering a select");

        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await?;

        self.press_nth(
            By::Css(format!(
                "[data-test='select-option'][data-choice='{choice}']"
            )),
            0,
        )
        .await
    }

    /// Bring the window whose tab reads `name` to the front of the box it shares.
    ///
    /// **Only the front window of a box is drawn**, so every selector naming
    /// something inside one of the others finds nothing until this has run. A
    /// window opens as a tab of whatever is already in its dock — a routes mixer
    /// opens beside the mixer it was opened from — so a test that presses a
    /// strip on the desk and then reads one in the routes panel has to say which
    /// it means at each step.
    ///
    /// Named by what the tab *says* rather than by `data-tab`, because the case
    /// that needs telling apart is two windows of the same kind: both mixers are
    /// `mix:` windows and only their names differ.
    ///
    /// **Read off the tab's `title` rather than out of the row.** A row too
    /// narrow for its names shrinks them away until each tab is its own icon
    /// (`.window-tabs > .tab`, `flex: 0 1 auto`), which is what the `title` is
    /// there for: it is what a tab is called whatever is left of it. Read as
    /// rendered text, a tab in a crowded dock answers nothing, this walk finds
    /// no match, the raise silently does nothing — and what fails is the next
    /// selector naming something inside the window that was never brought up,
    /// several lines further on. Two windows in a side dock is enough to do it.
    ///
    /// Silent when no tab is called that, which includes there being no tab
    /// strip at all: one window in a box has nothing to take turns with, and a
    /// test that raises before opening anything is asking for something already
    /// true.
    pub async fn raise_tab(&self, name: &str) -> Result<()> {
        const TABS: &str = ".window-tabs .tab";

        // Every tab read before any of them is pressed, and then pressed by
        // index: the press re-renders the strip, so a handle taken before it and
        // used after it is stale — which is what `press_nth` exists to answer.
        let mut at = None;

        for (index, tab) in self.find_all(By::Css(TABS)).await?.iter().enumerate() {
            if tab.attr("title").await? == name {
                at = Some(index);
                break;
            }
        }

        let Some(at) = at else {
            return Ok(());
        };

        tracing::trace!(name, at, "Raising a tabbed window");
        self.press_nth(TABS, at).await
    }

    /// Press a key with nothing in particular focused, the way a hand does when
    /// it has just opened something with the pointer.
    ///
    /// On the driver rather than on an element for the reason
    /// [`Self::drop_held`] is: what answers a key press over an open menu is a
    /// listener on the *document*, since the button that opened it is what still
    /// holds focus and nothing in the menu has any.
    pub async fn press_key(&self, key: Key) -> Result<()> {
        tracing::trace!(?key, "Pressing a key");
        self.inner.action_chain().send_keys(key).perform().await?;
        Ok(())
    }

    /// Which answer of a menu has focus, as its `data-choice`, and `None` where
    /// nothing is focused or what is carries no name.
    ///
    /// The one observation about focus the suite makes. By name rather than by
    /// identity, because WebDriver has no way of asking whether two handles are
    /// the same element — and `data-choice` rather than `data-test`, because
    /// every row of a `Select` is `select-option` and what tells them apart is
    /// the answer each stands for.
    pub async fn focused_choice(&self) -> Result<Option<String>> {
        self.focused_attr("data-choice").await
    }

    /// The same, for a menu whose rows are named by `data-test`: a strip's,
    /// which is a run of `Block`s and where each of them is a different control.
    pub async fn focused_test(&self) -> Result<Option<String>> {
        self.focused_attr("data-test").await
    }

    async fn focused_attr(&self, name: &str) -> Result<Option<String>> {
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

    /// Put down whatever menu is up, the way a hand does: press the page behind
    /// it.
    ///
    /// **Aimed at a corner of the viewport rather than at the backdrop**, which
    /// covers the whole page: an ordinary press lands on an element's *centre*,
    /// and the centre of the backdrop is as often as not the menu standing in
    /// the middle of it. What that hits is a row of the menu, which is a press
    /// on something.
    ///
    /// Needed because the backdrop is what makes a menu a menu: it swallows the
    /// press that dismisses it, so a test that goes straight from one strip's
    /// menu to another's is pressing a button nothing can reach, and WebDriver
    /// refuses it as intercepted rather than waiting for it to clear.
    pub async fn close_menu(&self) -> Result<()> {
        tracing::trace!("Closing whatever menu is up");

        let open = self.find_all(By::Css(".context-catcher")).await?;

        if open.is_empty() {
            return Ok(());
        }

        self.inner
            .action_chain()
            .move_to(4, 4)
            .click()
            .perform()
            .await?;

        self.wait_count(".context-catcher", 0).await
    }

    common!();
}

/// A handle to a livemix server running without an audio backend.
///
/// **One per test, and started fresh.** A test asks what livemix is holding, so
/// it has to be holding nothing to begin with — and there is no way to empty a
/// server that is as certain as not having started it yet. This is the part of
/// the setup the harness does *not* reuse; the browser is [`Browser`].
pub struct Session {
    tx: oneshot::Sender<()>,
    /// What a controller sends while the run is going; see [`Session::send_midi`].
    midi: tokio::sync::mpsc::Sender<(api::PortId, Vec<u8>)>,
    app: JoinHandle<Result<livemix::Exit>>,
    /// Where the browser reaches this server.
    port: u16,
    /// This session's own database — the very handle livemix is using, not a
    /// second connection to the same name; see [`Session::db`].
    db: livemix::Db,
    /// Somewhere to put a file the *browser* has to open, made only if a test
    /// asks for one and taken away with the session; see [`Session::write_wav`].
    fixtures: std::sync::OnceLock<tempfile::TempDir>,
    /// A second livemix, for a test about two of them; see
    /// [`crate::harness::Setup::peer`].
    ///
    /// Held *inside* the first rather than handed to the test beside it, so that
    /// every test in the suite goes on taking one session: a second parameter on
    /// every test body for the sake of the handful that need one is a change to
    /// two hundred signatures to say nothing about any of them.
    peer: Option<Box<Session>>,
    /// What a stopped peer left behind, so the same machine can come back: its
    /// address, and the database holding the key it was joined with.
    stopped_peer: Option<(u16, livemix::Db)>,
}

/// Where this session's takes are named.
///
/// A path that means nothing to any filesystem, because nothing here goes near
/// one: takes are kept in memory (`livemix::storage::Memory`), and every session
/// has a store of its own, so one name serves all of them.
const TRACKS: &str = "/livemix-takes";

impl Session {
    /// Start a livemix, serving the suite's own frontend.
    ///
    /// **Nothing this session holds is on disk.** The configuration is a SQLite
    /// database in memory and the takes are in a `livemix::storage::Memory`;
    /// there is no directory to make, none to remove, and a run that is killed
    /// leaves nothing behind. What is being tested is livemix, and nothing here
    /// doubts that a filesystem works — every line above those four operations
    /// runs exactly as it does for somebody using the mixer.
    ///
    /// It is also what keeps a run honest. Left to their defaults both of these
    /// are the *developer's own* — their `livemix.db` and their recordings
    /// folder — read from, written to, and left changed for the next run.
    ///
    /// **And it starts from the bare default, not the desk livemix ships**,
    /// with the introduction already read, unless the test asked otherwise
    /// (`harness::Setup`). Four channels and the routing between them would be
    /// four strips every selector in the suite had to be written around, and the
    /// introduction is drawn over the workspace until it is answered — both for
    /// a fixture one test each is about.
    pub(crate) async fn new(setup: crate::harness::Setup) -> Result<Self> {
        // Started first and started *bare*, whatever this one was asked for: it
        // is the far end of a link, and a desk on the other side of one is not
        // where a fixture about strips or timings belongs. Its own database, its
        // own port and its own key, which is what two installs on one machine
        // actually look like.
        let peer = match setup.peer {
            true => Some(Box::pin(Session::new(crate::harness::Setup::default())).await?),
            false => None,
        };

        let listener = TcpListener::bind("127.0.0.1:0").await?;

        let port = listener.local_addr()?.port();

        // Named per session so two tests running side by side cannot see each
        // other's rows, and `cache=shared` because the pool opens several
        // connections and a plain `:memory:` would give each of them a private,
        // empty database. It exists for exactly as long as a connection to it
        // does, and the handle below is one, so it lasts as long as the session
        // rather than as long as the server.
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

        // Before the application is built, because the history is restored once
        // at startup and never asked for again. See `Session::timings`.
        if setup.timings {
            db.store_cache(api::ConfigField::Timings, Self::timings()?)
                .await
                .context("seeding a timing history")?;
        }

        let (tx, app, midi) = Self::spawn(listener, db.clone(), setup);

        Ok(Self {
            tx,
            midi,
            app,
            port,
            db,
            fixtures: std::sync::OnceLock::new(),
            peer: peer.map(Box::new),
            stopped_peer: None,
        })
    }

    /// Start one livemix on an already-bound socket and an already-open
    /// database.
    ///
    /// Split out because a session is started twice: once when a test asks for
    /// it, and again when a test *restarts* the far end of a link. The second is
    /// the whole of what makes reconnection provable, and it has to be the same
    /// machine coming back — the same port, and the same database, because the
    /// key another mixer was joined with is in it.
    fn spawn(
        listener: TcpListener,
        db: livemix::Db,
        setup: crate::harness::Setup,
    ) -> (
        oneshot::Sender<()>,
        JoinHandle<Result<livemix::Exit>>,
        tokio::sync::mpsc::Sender<(api::PortId, Vec<u8>)>,
    ) {
        let (tx, rx) = oneshot::channel::<()>();

        let (nodes, ports) = match setup.graph {
            true => Self::graph(),
            false => (Vec::new(), Vec::new()),
        };

        // **What a controller would send, while the run is going.** Held by the
        // session so a test can say "this device sent these bytes" at the moment
        // it means to, which is the half `with_midi` cannot reach: a learn is
        // completed by a message arriving *after* a press in the browser.
        let (midi_tx, midi_rx) = tokio::sync::mpsc::channel(16);

        // Opened here and handed over, so a test asking what was written down is
        // looking at the same pool livemix is writing through.
        let app = livemix::Application::new(listener, db)
            .without_audio()
            .with_device_health(if setup.timings {
                Self::devices()
            } else {
                Vec::new()
            })
            .with_graph(nodes, ports)
            .with_midi(match setup.midi {
                true => Self::midi(),
                false => Vec::new(),
            })
            .with_midi_mappings(match setup.mapped {
                true => Self::mappings(),
                false => Vec::new(),
            })
            // **Asked for rather than always**, which is the change a
            // controller owning its ports forces: seeding one makes the desk
            // give it a MIDI input, and that input is a strip. Every session
            // getting two would be a suite where a selector that used to find
            // one strip silently finds three.
            //
            // A message is read by the controller whose port it arrived on and
            // by nothing else, so `Session::send_midi` needs one of these: a
            // test that speaks without asking is speaking to nobody.
            .with_controllers(match setup.controllers || setup.midi || setup.mapped {
                true => Self::controllers(),
                false => Vec::new(),
            })
            .with_live_midi(midi_rx)
            .with_tracks_dir(TRACKS)
            .with_storage(livemix::storage::Memory::new())
            // Built once for the whole run, so what is under test is the
            // frontend built from the code under test rather than whatever was
            // last left in `crates/web/dist`; see [`crate::dist`].
            .with_serve_dir(dist::dist().expect("the frontend was built once for this run"))
            // The sender going away is the same answer as it being used, which
            // is what makes a session that is dropped rather than quit stop
            // anyway.
            .with_shutdown(async move {
                let _ = rx.await;
                livemix::Exit::Quit
            });

        (tx, tokio::spawn(async move { app.run().await }), midi_tx)
    }

    /// A run of DSP windows with something in it worth charting.
    ///
    /// **Written the way a run of livemix writes one**, which is what makes this
    /// a fixture rather than a mock: the same `TimingsHistoryEvent`, encoded by
    /// the same `to_storage`, into the same cache row the last run's history
    /// goes into. Anything the restore, the wire or the chart does to it is
    /// therefore done to it here too.
    ///
    /// Every window is a **delta**, as the server writes them: what happened
    /// under that second and not since livemix started. The shape is chosen so
    /// each thing the panel claims to tell apart is actually in it —
    ///
    /// - a stretch where nothing went wrong, so a chart with nothing on it is
    ///   distinguishable from one nobody has looked at;
    /// - one desk-wide fault in the *mix* family and one in the *disk* family,
    ///   in different windows, so the stack has two colours in it and the
    ///   expanded lanes have two different rows to put them on;
    /// - two devices, one each way round, one of which has faults and one of
    ///   which has none — which is the reading the device sections are condensed
    ///   for.
    fn timings() -> Result<Vec<u8>> {
        const WINDOWS: u64 = 120;

        // **Both faults inside the stretch the chart opens on**, which is the
        // newest `SPANS[0]` windows and not the whole history. A fault seeded
        // outside it is one the panel is right not to draw, and a test asserting
        // on it would be asserting that the zoom does not work.
        const FAULT_AT: u64 = WINDOWS - 20;
        const DISK_FAULT_AT: u64 = WINDOWS - 10;

        let device = |name: &str, role, at: u64| api::DeviceWindow {
            device: name.to_owned(),
            role,
            period: 480,
            buffer: 960,
            // Ratchets down over the run, which is what a minimum since the last
            // service does.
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
                // A cycle time that wanders, so the plot has a shape rather than
                // a flat line: a chart every column of which is identical would
                // pass a test that had drawn nothing at all.
                sum: 400_000 + at * 1_000,
                sum_squares: (400_000 + at * 1_000) * (400_000 + at * 1_000),
                count: 1,
                min: 400_000 + at * 1_000,
                max: 400_000 + at * 1_000,
                health: api::HealthEvent {
                    output_xruns: u64::from(at == FAULT_AT),
                    track_overruns: u64::from(at == DISK_FAULT_AT),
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
    ///
    /// **Seeded beside the history rather than instead of it**: on a real desk
    /// both are written on the same one-second tick, and the panel reads them
    /// for two different questions — the sections and their summaries come from
    /// these, the charts inside them from the history. A fixture with only one
    /// half would be a panel whose charts describe endpoints it does not list.
    fn devices() -> Vec<api::DeviceHealth> {
        let device = |device: &str, role| api::DeviceHealth {
            device: device.to_owned(),
            role,
            period: 480,
            buffer: 960,
            // The one that has anything wrong with it, so that a device with
            // faults and a device without are both on the panel: telling those
            // apart at a glance is what the summaries are condensed for.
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

    /// A graph with a MIDI keyboard in it, as `pw-dump` reports one.
    ///
    /// **Every ALSA MIDI device arrives on one node.** PipeWire's sequencer
    /// bridge publishes a single `Midi-Bridge` and hangs each device off it as a
    /// port pair, told apart by `port.group` and named by `port.alias` — so this
    /// is a keyboard with two endpoints beside the kernel's own through-port,
    /// which is the arrangement that decides what the MIDI settings page may
    /// offer. Cut down from a real dump; the property names are the real ones.
    fn graph() -> (Vec<api::GraphNode>, Vec<api::GraphPort>) {
        let node = api::GraphNode {
            id: api::GlobalId::new(51),
            props: [("node.name", Self::BRIDGE)].into_iter().collect(),
        };

        let mut ports = Vec::new();

        let mut port = |id: u32, direction, group: &str, name: String, alias: String| {
            ports.push(api::GraphPort {
                id: api::GlobalId::new(id),
                node: node.id,
                direction,
                props: [
                    ("format.dsp".to_owned(), "8 bit raw midi".to_owned()),
                    ("port.group".to_owned(), group.to_owned()),
                    ("port.name".to_owned(), name),
                    ("port.alias".to_owned(), alias),
                ]
                .into_iter()
                .collect(),
            });
        };

        // Both directions of each endpoint, since one alias covers the pair and
        // that is what lets one rule reach a controller both ways.
        let mut at = 52;

        for (group, device, endpoints) in [
            ("client_14", Self::THROUGH, &["Port-0"][..]),
            ("client_28", Self::KEYBOARD, &["MIDI", "MCU/HUI"][..]),
        ] {
            for endpoint in endpoints {
                for (direction, side) in [
                    (api::Direction::Input, "playback"),
                    (api::Direction::Output, "capture"),
                ] {
                    port(
                        at,
                        direction,
                        group,
                        format!("{device}: {endpoint} ({side})"),
                        format!("{device}:{device} {endpoint}"),
                    );

                    at += 1;
                }
            }
        }

        (vec![node], ports)
    }

    /// The two control ports [`Session::midi`] speaks on.
    ///
    /// Bare identifiers, and deliberately: a control port is a port somebody
    /// made, and a desk that has heard from one it does not have draws it by
    /// what it is keyed by. That is the honest state for a fixture that seeds
    /// traffic and no ports — and it is what the window has to survive, since
    /// it is also what a control port removed mid-run leaves behind.
    pub const KEYS: api::PortId = api::PortId::new(0x11);
    pub const PADS: api::PortId = api::PortId::new(0x22);

    /// The controller the seeded traffic arrives on, and what
    /// [`Session::mappings`] binds against.
    ///
    /// Bare for the reason the ports are: a fixture names what it seeds, and
    /// two machines' identifiers never meet here.
    pub const CONTROLLER: api::ControllerId = api::ControllerId::new(0x33);

    /// A second controller, so that grouping is provable rather than assumed.
    ///
    /// One controller is a window that would look right however the messages were
    /// filed. Two, each with a port of its own, is what makes a row mean
    /// something — and it is also the ordinary desk: a keyboard and the pads
    /// beside it are two things somebody thinks of separately.
    pub const PAD_CONTROLLER: api::ControllerId = api::ControllerId::new(0x44);

    /// What two controllers would have sent, in the order they sent it.
    ///
    /// A knob swept, a key struck and let go, and one message from a second
    /// device — which is what makes the grouping provable rather than assumed:
    /// one source is a window that would look right however the messages were
    /// filed.
    fn midi() -> Vec<(api::PortId, Vec<u8>)> {
        let mut out = Vec::new();

        // Controller 7 on channel 1, swept up. The last of them is where the
        // live table has to show it.
        for value in [10, 40, 100] {
            out.push((Self::KEYS, vec![0xb0, 7, value]));
        }

        // A key struck and released, so that "held" has both answers in one
        // fixture: the note ends up not held, and the pad below it does.
        out.push((Self::KEYS, vec![0x90, 60, 96]));
        out.push((Self::KEYS, vec![0x80, 60, 0]));

        out.push((Self::PADS, vec![0x91, 36, 127]));
        out
    }

    /// The controllers the seeded traffic arrives on: one per seeded port.
    ///
    /// **Two, because the traffic window is grouped by controller.** A message is
    /// read by the controllers its port is joined to and by nothing else, so both
    /// ports need one or what `Self::midi` sends is traffic nobody reads — and
    /// one controller holding both would make every message in the fixture one
    /// group, which is a window that looks right however the messages are
    /// filed.
    ///
    /// Read *rawly*, which is what a mapping learned from it will be. Named, so
    /// that rows are ordered by a name rather than by an identifier drawn at
    /// random.
    ///
    /// **The ports are named here rather than left to the desk to draw**, which
    /// is what makes `Session::send_midi` reach them: the reconcile pass makes a
    /// controller the ports it is missing, and a fixture that let it would not
    /// know the identifiers to speak on. What it seeds is the state that pass
    /// leaves behind.
    fn controllers() -> Vec<(api::ControllerId, api::Controller)> {
        let owning = |name: &str, port| api::Controller {
            name: Some(name.to_owned()),
            protocol: api::MidiProtocol::Raw,
            control: Some(port),
            ..api::Controller::default()
        };

        vec![
            (Self::CONTROLLER, owning("Keys", Self::KEYS)),
            (Self::PAD_CONTROLLER, owning("Pads", Self::PADS)),
        ]
    }

    /// A control already mapped to a knob; see `Setup::mapped`.
    ///
    /// **Aimed at a *global* control rather than at a strip's**, and that is
    /// forced rather than chosen. A strip control is named by `PortId`, and a
    /// port's identifier is `PortId::random()` at the moment the desk makes one
    /// — so a fixture running before the browser has drawn anything cannot name
    /// a port that does not exist yet. `MidiPanic` is a control the desk always
    /// has and nothing has to create, which is what makes it nameable from here.
    ///
    /// **The mapping's own controller is under the same wall and on the other side
    /// of it.** A mapping names the controller it listens to, and this fixture
    /// names one the desk does not have — which is deliberate here, since what
    /// these tests read is the mapping window's handling of a mapping whose
    /// controller is not on the desk. A test that wants a live one makes the
    /// controller in the browser first and reads its identifier back.
    ///
    /// Listens for controller 7 on channel 1, which is the sweep `Self::midi`
    /// sends — so the two fixtures together are a mapping and the traffic that
    /// would have made it.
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
                },
                mode: api::MidiMode::Absolute,
                takeover: api::Takeover::default(),
            },
        )]
    }

    /// Say that a device sent these bytes, now.
    ///
    /// **The half `Setup::midi` cannot reach.** That one seeds what has already
    /// arrived, which is enough for a window that *reads* a record and no use at
    /// all for a gesture that has to be completed: learning is armed by a press
    /// in the browser, and the message that finishes it has to arrive after that
    /// press. Seeded at startup it lands on a desk that is not listening yet.
    ///
    /// Enters where the backend enters, past the transport and the ear, so it
    /// moves mappings, fills the traffic window and completes a learn. **It does
    /// not reach a MIDI strip**, which is the audio thread's and is not
    /// reachable from a browser session at all.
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

        // Boxed because this recurses, and it recurses because a peer is a
        // whole session: one level deep in practice, since the far end of a link
        // is started bare and asks for no peer of its own.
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
    ///
    /// Panics where the test did not ask, which is the right answer for a
    /// fixture: a test reaching for a server it never requested is a test that
    /// would otherwise assert against `None` and pass for the wrong reason.
    pub fn peer(&self) -> &Session {
        self.peer.as_deref().expect("this test asked for no peer")
    }

    /// The key another livemix has to present to join this one.
    ///
    /// **Waited for rather than read once.** The server makes one at startup, but
    /// it makes it the way every other setting is written — into shared state,
    /// and to the database on the drain that follows — so a read taken the
    /// instant the session was handed over is a read taken before the row
    /// exists. That is not a fault to work around: it is what "written down like
    /// everything else" costs, and the alternative is livemix writing this one
    /// row by a private door for the benefit of a test.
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
    ///
    /// What a link losing its far end actually is, and the only way to produce
    /// one honestly: a mixer that is *told* the other end is gone is a mixer
    /// being handed the answer this suite exists to check it works out.
    ///
    /// What it keeps is what makes it the same machine when it comes back: the
    /// port, so the address nobody re-typed still reaches it, and the database,
    /// so the key it was joined with is still its key. A fresh one of either
    /// would be a *different* mixer answering, and a link that came back to one
    /// of those would prove nothing about reconnection.
    pub async fn stop_peer(&mut self) -> Result<()> {
        let Some(peer) = self.peer.take() else {
            return Ok(());
        };

        self.stopped_peer = Some((peer.port, peer.db.clone()));
        Box::pin(peer.quit()).await
    }

    /// Start the peer again, on the address and the database it had.
    ///
    /// Nothing is re-configured: this end still holds the row it was given, and
    /// what it is watching for is the link coming back on its own.
    pub async fn start_peer(&mut self) -> Result<()> {
        let (port, db) = self
            .stopped_peer
            .take()
            .context("no peer has been stopped to start again")?;

        // The port is free because the server that had it has been awaited to a
        // stop, which is what `quit` is: the socket is closed before this runs
        // rather than while it does.
        let listener = TcpListener::bind(("127.0.0.1", port))
            .await
            .context("binding the peer's own address again")?;

        let (tx, app, midi) = Self::spawn(listener, db.clone(), crate::harness::Setup::default());

        self.peer = Some(Box::new(Session {
            tx,
            midi,
            app,
            port,
            db,
            fixtures: std::sync::OnceLock::new(),
            peer: None,
            stopped_peer: None,
        }));

        Ok(())
    }

    /// This session's configuration database.
    ///
    /// **The one thing the rest of the suite cannot observe.** Everything else
    /// is read off the page, which says what the *server* is holding; whether
    /// any of it was ever written down is a different question, and the only way
    /// to ask it is to read the rows while livemix is still running.
    ///
    /// The very handle livemix was given, not a second connection to the same
    /// name: one pool, one set of migrations, and no question about whether two
    /// openers of an in-memory database are looking at the same rows.
    pub fn db(&self) -> &livemix::Db {
        &self.db
    }

    /// Write a 16-bit mono WAV of `frames` frames somewhere the *browser* can
    /// open it, and answer where it landed.
    ///
    /// **The one file this suite puts on a disk**, and it is not livemix's: an
    /// import goes through a `<input type="file">`, which Firefox opens itself.
    /// Everything on the far side of that — the bytes livemix is handed, the
    /// take it makes, the file it keeps — is in memory like the rest of the
    /// session. The directory is made on the first ask and goes when the session
    /// does, so a run that imports nothing writes nothing at all.
    ///
    /// **Written out by hand rather than through a library**, because a test
    /// that builds its fixture with the same crate the code under test reads it
    /// with is a test that cannot tell a wrong reader from a wrong writer. Forty
    /// four bytes of header and a ramp is the whole of a WAV.
    ///
    /// Sixteen-bit on purpose: it is the one format livemix never writes, so a
    /// take that comes back as `i16` is one that was read from the header rather
    /// than assumed.
    pub fn write_wav(&self, name: &str, rate: u32, frames: u32) -> Result<std::path::PathBuf> {
        let bytes = 2 * frames;

        let mut wav = Vec::with_capacity(44 + bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        // PCM, one channel.
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        // Bytes a second, and bytes a frame: one channel, two bytes each.
        wav.extend_from_slice(&(rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&bytes.to_le_bytes());

        // A ramp rather than silence, so a waveform drawn from it has a shape
        // and a summary built from it is not all zeroes.
        for n in 0..frames {
            let sample = ((n % 2_000) as i32 * 16 - 16_000) as i16;
            wav.extend_from_slice(&sample.to_le_bytes());
        }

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
