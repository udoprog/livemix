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
pub(crate) struct Browser {
    webdriver: Driver,
    driver: TestDriver,
    stdout: String,
    stderr: String,
}

impl Browser {
    /// Start a WebDriver server and the one browser it drives.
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
        // Asked after the test rather than during it: what the page throws arrives
        // whenever the browser gets round to the callback. Only when the test
        // passed — a failing one has an answer already.
        Ok(Ok(Ok(()))) => match driver.error_seen().await? {
            Some(threw) => bail!("the page threw: {threw}"),
            None => Ok(()),
        },
        Ok(Ok(result)) => result,
        // Reported, not re-raised: an unwind here skips the teardown, so thirtyfour
        // drops a live `WebDriver` and blocks the whole run until the driver times
        // the session out. Nothing is lost — the default hook has already printed
        // the panic, and a panicked test is a failed test.
        Ok(Err(panicked)) => bail!("the test panicked: {}", panic_message(&panicked)),
        Err(error) => bail!(error),
    }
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

/// The cap on one test, after which it is reported as hung rather than as
/// whatever it was waiting for.
const TEST_TIMEOUT: Duration = Duration::from_secs(30);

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

        /// [`Self::wait_until`] against a deadline of the caller's choosing.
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

    /// **Press the element with a modifier held**, which is how a selection is
    /// extended: the lanes read either of ctrl and shift as "add this one", takes
    /// spread over several lanes having no order for a range to run along.
    pub async fn extend_click(&self) -> Result<()> {
        tracing::trace!("Extend-clicking element");

        // Brought on screen first, for the reason `context_click` gives: an
        // action chain is aimed at a point rather than at an element.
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
    pub async fn context_click(&self) -> Result<()> {
        tracing::trace!("Context-clicking element");

        // Brought on screen first: an ordinary click is aimed at an element and the
        // driver scrolls to it, where an action chain is aimed at a point and one
        // outside the viewport is refused rather than scrolled to.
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

    common!();
}

/// Wrapper for `WebDriver` which adds convenience methods for testing.
pub struct TestDriver {
    inner: WebDriver,
    wait_timeout: Duration,
    load_timeout: Duration,
}

impl TestDriver {
    /// Resize the browser window.
    pub async fn set_window_size(&self, width: u32, height: u32) -> Result<()> {
        tracing::trace!(width, height, "Sizing the window");
        self.inner.set_window_rect(0, 0, width, height).await?;
        Ok(())
    }

    /// Turn the wheel over an element.
    /// **Turn the wheel and report whether anything consumed it.**
    ///
    /// `dispatchEvent` answers `false` when a handler called `preventDefault`,
    /// which is the difference between a control taking the gesture and the page
    /// scrolling under it. A control that means to act on the wheel and does not
    /// prevent the default leaves the browser to scroll as well -- and what that
    /// reads as is the control moving out from under the pointer, not as a
    /// missing `preventDefault`.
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

    /// Start watching for anything the page throws.
    pub async fn watch_for_errors(&self) -> Result<()> {
        tracing::trace!("Listening for uncaught errors in the page");

        // Installed once per page however often this is called: a second injection
        // is a second `const` of the same name in the page's realm, which throws a
        // `SyntaxError` the watcher would then report as its own. The mark says it
        // is already there, and a reload takes both it and the listeners.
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
    pub async fn scroll_to_far_end(&self, element: &TestElement) -> Result<()> {
        tracing::trace!("Scrolling an element's box to the end of its travel");

        // Asked of the computed style, not `scrollWidth` alone: an element with
        // `overflow: visible` reports what hangs out of it too, so the walk would
        // stop at a box that does not scroll and setting `scrollLeft` would do
        // nothing, silently.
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
    ///
    /// A stylesheet is the one thing here with no gate on it: a rule can be
    /// written, applied, and still mean something else once the layout has had
    /// it. This asks the browser what it actually computed, which is the only
    /// answer that stands. `pseudo` is empty for the element itself.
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

    /// Write a screenshot of the whole page to `path`.
    pub async fn screenshot(&self, path: impl AsRef<std::path::Path>) -> Result<()> {
        let png = self.inner.screenshot_as_png().await?;
        std::fs::write(path, png)?;
        Ok(())
    }

    /// The same, into `$E2E_SHOTS/<name>.png`, and nothing at all when that is
    /// unset. Left in a test rather than added and removed, since it costs nothing
    /// on an ordinary run.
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
    pub async fn reload(&self) -> Result<()> {
        tracing::trace!("Reloading the page");
        self.inner.refresh().await?;

        // Watched again straight away, since a reload takes the watcher with it and
        // an application that dies while booting would have nobody listening. Here
        // rather than at the top of `wait_page`, which would let fifteen seconds of
        // console go unheard: `refresh` returns on the load event and the
        // application boots after it. Best-effort — a failed watch must not fail
        // the reload.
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

    /// Go to another livemix and wait for its mixer to be up.
    pub async fn visit(&self, url: &str) -> Result<String> {
        let was = self.inner.current_url().await?;

        tracing::trace!(url, %was, "Going to another mixer");

        self.inner.goto(url).await?;
        self.wait_page("page-mix").await?;

        Ok(was.to_string())
    }

    /// Wait for `page` to have rendered everything it has.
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

        // Every test watches, since a callback that panics changes nothing on the
        // page and a suite that only looked at its assertions would go on passing.
        // Here rather than in each test, this being the one call they all make. See
        // `Self::watch_for_errors` and `drive_one`.
        self.watch_for_errors().await
    }

    // There is no `navigate_to`, because there is nothing to navigate. Every
    // page this used to reach is a window in the workspace now, opened from the
    // toolbar or from the strip that owns it, so a test presses the same
    // thing a hand would.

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

        self.press_nth(button, index).await?;

        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await
    }

    /// Answer a `components::Select`: open the button called `test` and press
    /// the answer named `choice`.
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
    pub async fn press_key(&self, key: Key) -> Result<()> {
        tracing::trace!(?key, "Pressing a key");
        self.inner.action_chain().send_keys(key).perform().await?;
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
pub struct Session {
    tx: oneshot::Sender<()>,
    midi: tokio::sync::mpsc::Sender<(api::PortId, Vec<u8>)>,
    app: JoinHandle<Result<livemix::Exit>>,
    port: u16,
    db: livemix::Db,
    fixtures: std::sync::OnceLock<tempfile::TempDir>,
    peer: Option<Box<Session>>,
    stopped_peer: Option<(u16, livemix::Db)>,
}

impl Session {
    /// Start a livemix, serving the suite's own frontend.
    pub(crate) async fn new(setup: crate::harness::Setup) -> Result<Self> {
        // Started first and bare whatever this one was asked for: it is the far end
        // of a link. Its own database, port and key, which is what two installs on
        // one machine look like.
        let peer = match setup.peer {
            true => Some(Box::pin(Session::new(crate::harness::Setup::default())).await?),
            false => None,
        };

        let listener = TcpListener::bind("127.0.0.1:0").await?;

        let port = listener.local_addr()?.port();

        // Named per session so two tests side by side cannot see each other's rows,
        // and `cache=shared` because the pool opens several connections and a plain
        // `:memory:` would give each a private one. It lasts as long as a connection
        // does, and the handle below is one.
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
        let app = livemix::testing::application(listener, db)
            .without_audio()
            .with_device_health(if setup.timings {
                Self::devices()
            } else {
                Vec::new()
            })
            .with_graph(nodes, ports)
            .with_midi(match (setup.midi, setup.mcu) {
                (true, _) => Self::midi(),
                // A surface of its own rather than more traffic on the two
                // above: what makes this fixture different is the *protocol*
                // its controller is read in, and a third source in the window
                // would change what every count in the raw tests means.
                (_, true) => Self::mcu_midi(),
                _ => Vec::new(),
            })
            .with_midi_mappings(match setup.mapped {
                true => Self::mappings(),
                false => Vec::new(),
            })
            // Asked for rather than always: seeding a controller gives the desk a
            // MIDI input, and that input is a strip, so every session getting two
            // would silently change what a selector finds. A message is read by the
            // controller whose port it arrived on, so `Session::send_midi` needs
            // one.
            .with_controllers(
                match (setup.mcu, setup.controllers || setup.midi || setup.mapped) {
                    (true, _) => Self::mcu_controllers(),
                    (_, true) => Self::controllers(),
                    _ => Vec::new(),
                },
            )
            .with_live_midi(midi_rx)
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

    /// A device on a node of its own, publishing one endpoint: the run with
    /// nothing to open. See [`Session::graph`].
    pub const SYNTH: &'static str = "Pro-800";

    /// A graph with a MIDI keyboard in it, as `pw-dump` reports one.
    fn graph() -> (Vec<api::GraphNode>, Vec<api::GraphPort>) {
        let node = api::GraphNode {
            id: api::GlobalId::new(51),
            props: [("node.name", Self::BRIDGE)].into_iter().collect(),
        };

        // **A second node, publishing one endpoint and nothing else.**
        //
        // A run is drawn per node, so everything hanging off the bridge is one
        // run however many keyboards it carries — which left the suite with no
        // device that has *nothing to open*. That is a case worth having: a run
        // with one line still carries its name and still carries the press,
        // drawn and greyed rather than left out, so that the band reads the
        // same down every run. It is also the case that caught a one-port
        // device losing its head entirely.
        //
        // A synth rather than a second bridge, because that is what a one-port
        // MIDI device is in the world.
        let solo = api::GraphNode {
            id: api::GlobalId::new(61),
            props: [("node.name", Self::SYNTH)].into_iter().collect(),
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
                    ]
                    .into_iter()
                    .collect(),
                });
            };

        // Both directions of each endpoint, since one alias covers the pair and
        // that is what lets one rule reach a controller both ways.
        let mut at = 52;

        for (host, group, device, endpoints) in [
            (node.id, "client_14", Self::THROUGH, &["Port-0"][..]),
            (
                node.id,
                "client_28",
                Self::KEYBOARD,
                &["MIDI", "MCU/HUI"][..],
            ),
            // The synth's one endpoint, on a node of its own. One run, one
            // line, nothing to open.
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

    /// The control port a Mackie Control surface speaks on, and the controller
    /// that reads it.
    pub const SURFACE: api::PortId = api::PortId::new(0x55);
    pub const SURFACE_CONTROLLER: api::ControllerId = api::ControllerId::new(0x66);

    /// **What a surface sends, in the two shapes that used to read as bytes.**
    ///
    /// The play key, because a transport key is what somebody opens the traffic
    /// window about and it is not on any strip; and a fader, because a fader is
    /// fourteen bits of pitch bend and is the one message a raw reading gets
    /// *wrong* rather than merely unhelpfully -- read as a keyboard's wheel it
    /// is a signed number either side of the middle, and a surface's fader has
    /// no middle to be either side of.
    fn mcu_midi() -> Vec<(api::PortId, Vec<u8>)> {
        vec![
            (Self::SURFACE, vec![0x90, 0x5e, 0x7f]),
            // Channel 3, which is the third strip; `0x68 | (0x36 << 7)`.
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
                control: Some(Self::SURFACE),
                ..api::Controller::default()
            },
        )]
    }

    /// The controllers the seeded traffic arrives on: one per seeded port.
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

        self.stopped_peer = Some((peer.port, peer.db.clone()));
        Box::pin(peer.quit()).await
    }

    /// Start the peer again, on the address and the database it had.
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
    pub fn db(&self) -> &livemix::Db {
        &self.db
    }

    /// Write a 16-bit mono WAV of `frames` frames somewhere the *browser* can
    /// open it, and answer where it landed.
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
