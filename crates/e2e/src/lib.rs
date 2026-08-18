use std::error::Error;
use std::fmt::Write;
use std::net::SocketAddr;
use std::panic::{self, AssertUnwindSafe};
use std::pin::pin;
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, anyhow, bail, ensure};
use futures_util::FutureExt;
use thirtyfour::prelude::*;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;
use tokio::process::{Child, ChildStderr, ChildStdout, Command};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{self, Duration};

mod dist;

pub mod prelude {
    pub use anyhow::{Context, Result, anyhow, bail, ensure};
    pub use thirtyfour::prelude::*;
}

/// Run the given closure inside of the end to end test environment.
///
/// The server keeps nothing: a test that wants to see what reached the disk
/// asks for a database with [`run_persisted`].
pub async fn run(f: impl AsyncFnOnce(&mut TestDriver, &mut Session) -> Result<()>) -> Result<()> {
    run_inner(None, f).await
}

/// The same, with a database at `db` for the server to write to.
///
/// The one thing the rest of the suite cannot observe. Everything else here is
/// read off the page, which says what the *server* is holding; whether any of it
/// was ever written down is a different question, and the only way to ask it is
/// to read the file while livemix is still running (see
/// [`livemix::session_settings`]).
pub async fn run_persisted(
    db: impl AsRef<std::path::Path>,
    f: impl AsyncFnOnce(&mut TestDriver, &mut Session) -> Result<()>,
) -> Result<()> {
    run_inner(Some(db.as_ref().to_owned()), f).await
}

async fn run_inner(
    db: Option<std::path::PathBuf>,
    f: impl AsyncFnOnce(&mut TestDriver, &mut Session) -> Result<()>,
) -> Result<()> {
    _ = tracing_subscriber::fmt::try_init();

    let mut buf_stdout = String::new();
    let mut buf_stderr = String::new();
    let mut geckodriver = GeckoDriver::new(&mut buf_stdout).await?;

    tracing::info!("Geckodriver address: {:?}", geckodriver.address);

    let (driver, mut session) = Session::new(geckodriver.address, db).await?;
    let mut driver = TestDriver {
        inner: driver,
        wait_timeout: WAIT_TIMEOUT,
        load_timeout: LOAD_TIMEOUT,
    };

    let mut timeout = pin!(time::sleep(TEST_TIMEOUT));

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
            tracing::info!(?by, "Finding all elements");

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
        tracing::info!("Clicking element");
        self.inner.click().await?;
        Ok(())
    }

    /// Right-click the element.
    ///
    /// The one gesture in the application that is not a plain press: a
    /// right-click over any control is what puts it on a control surface. It
    /// goes through an action chain because that is the only way to say *which*
    /// button, and it is aimed at the element rather than at a point so the
    /// press lands where the control is however the surface has been arranged.
    pub async fn context_click(&self) -> Result<()> {
        tracing::info!("Context-clicking element");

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
        tracing::info!(dx, dy, "Dragging element");

        self.inner.scroll_into_view().await?;

        self.inner
            .handle()
            .action_chain()
            .move_to_element_center(&self.inner)
            .click_and_hold()
            // Past whatever threshold the surface uses before a press becomes a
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

    /// One of the element's DOM *attributes*, or the empty string when it has
    /// none.
    ///
    /// The attribute and not the property: what the markup says is what the
    /// application wrote there, which for the `data-` names is the whole point
    /// of writing them.
    pub async fn attr(&self, name: &str) -> Result<String> {
        tracing::info!(name, "Getting element attribute");
        Ok(self.inner.attr(name).await?.unwrap_or_default())
    }

    /// One of the element's *computed* CSS properties.
    ///
    /// What the browser resolved, not what the stylesheet says: the question a
    /// test asks about a style is almost always whether the cascade arrived
    /// where it was meant to, and reading the rule back would be asking the
    /// stylesheet to agree with itself.
    pub async fn css(&self, name: &str) -> Result<String> {
        tracing::info!(name, "Getting element style");
        Ok(self.inner.css_value(name).await?)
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
    /// and a surface that is sized by its content looks identical to one that
    /// is sized by its window.
    pub async fn set_window_size(&self, width: u32, height: u32) -> Result<()> {
        tracing::info!(width, height, "Sizing the window");
        self.inner.set_window_rect(0, 0, width, height).await?;
        Ok(())
    }

    /// Let go of whatever [`TestElement::drag_by`] is holding.
    ///
    /// On the driver rather than on an element, because by now the pointer is
    /// over something else entirely — which is the point of the drag.
    pub async fn drop_held(&self) -> Result<()> {
        tracing::info!("Releasing a held drag");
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

    /// Press the `index`th element matching `by`, re-finding it if the page
    /// moves underneath.
    ///
    /// The counterpart of [`Self::wait_until`] for *doing* something rather than
    /// looking at something, and it exists for the same reason: every look a
    /// test takes is a snapshot of a page that is still moving, and so is every
    /// press. An element is found, the surface re-renders, and the click lands on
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
    /// Everything a browser shows after an edit is its own local copy (the
    /// server never reports a change back to the client that made it), so a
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
    ///
    /// The one wait given [`LOAD_TIMEOUT`] rather than the ordinary one: it is
    /// the only one that is waiting for a browser to start rather than for a
    /// page that is up to agree.
    pub async fn wait_page(&self, page: &str) -> Result<()> {
        tracing::info!(page, "Waiting for page");

        let selector = format!("body[data-page='{page}']");

        self.wait_for(self.load_timeout, format_args!("page {page}"), async || {
            Ok(!self
                .find_all_within(self.load_timeout, By::Css(&selector))
                .await?
                .is_empty())
        })
        .await
    }

    // There is no `navigate_to`, because there is nothing to navigate. Every
    // page this used to reach is a window in the workspace now, opened from the
    // status bar or from the strip that owns it, so a test presses the same
    // thing a hand would.

    /// Open one of the windows the status bar offers, named by its `data-test`.
    ///
    /// Two presses rather than one: the status bar carries a single button now,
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
        tracing::info!(test, "Opening a window from the status bar");

        self.press_nth("[data-test='status-windows']", 0).await?;
        self.press_nth(By::Css(&format!("[data-test='{test}']")), 0)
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
        tracing::info!(index, test, "Pressing a row of a strip's menu");

        self.press_nth(button, index).await?;

        self.press_nth(By::Css(&format!("[data-test='{test}']")), 0)
            .await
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
        tracing::info!("Closing whatever menu is up");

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
    app: JoinHandle<Result<livemix::Exit>>,
    /// Where this session's takes were written, removed when it ends.
    tracks: std::path::PathBuf,
}

impl Session {
    /// Construct a new session.
    async fn new(address: SocketAddr, db: Option<std::path::PathBuf>) -> Result<(WebDriver, Self)> {
        let (tx, rx) = oneshot::channel::<()>();

        let listener = TcpListener::bind("127.0.0.1:0").await?;

        let port = listener.local_addr()?.port();

        // Built once per run into a directory of its own, so what is under test
        // is the frontend built from the code under test rather than whatever
        // was last left in `crates/web/dist`; see [`crate::dist`].
        // Where takes go. **Never the platform's own**, which is the developer's
        // recordings folder: a suite that writes into the directory it is
        // testing against leaves files behind for the next run and for the next
        // test, and its results stop meaning anything. The same reason the
        // database below is per session; see `with_config_path`.
        //
        // Under `target/`, which is disposable, and named per session so two
        // tests running side by side cannot see each other's takes. Removed on
        // the way out, and a run that was killed leaves at most a few files in
        // a directory cargo already owns.
        let tracks = std::env::current_dir()?
            .join("target")
            .join("e2e-tracks")
            .join(port.to_string());

        let _ = std::fs::remove_dir_all(&tracks);

        let mut app = livemix::Application::new(listener)
            .without_audio()
            .with_tracks_dir(&tracks)
            .with_serve_dir(dist::dist().await?);

        // A file only for the persistence test, which is the one that asks what
        // was actually written down. Everything else gets a database of its own
        // **in memory**.
        //
        // Not merely for speed. Left unset this fell back to the default
        // configuration path, which is the developer's own `livemix.db`: a run
        // read whatever was in it, wrote to it, and left its sessions and ports
        // behind for the next run and for the next test. Tests that passed on a
        // clean machine failed on one that had been used, and the suite could
        // not be trusted to be telling the truth about the code.
        //
        // Named per session so tests running side by side cannot see each
        // other's rows, and `cache=shared` because the pool opens several
        // connections and a plain `:memory:` would give each of them a private,
        // empty database.
        app = match db {
            Some(db) => app.with_config_path(db),
            None => {
                static NEXT: AtomicU64 = AtomicU64::new(0);
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                app.with_config_path(format!("file:e2e-{id}-{port}?mode=memory&cache=shared"))
            }
        };

        let app = app
            // A test only ever ends a session, never restarts one, so the sender
            // going away is the same answer as it being used.
            .with_shutdown(async move {
                let _ = rx.await;
                livemix::Exit::Quit
            });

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

        let session = Self { tx, app, tracks };

        Ok((driver, session))
    }

    /// Quite the session.
    async fn quit(self) -> Result<()> {
        let _ = self.tx.send(());
        self.app.await??;

        // After the server has stopped, so nothing is still writing into it.
        let _ = std::fs::remove_dir_all(&self.tracks);
        Ok(())
    }

    /// Write a 16-bit mono WAV of `frames` frames into this session's own
    /// directory, and answer where it landed.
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

        std::fs::create_dir_all(&self.tracks)?;
        let path = self.tracks.join(name);
        std::fs::write(&path, &wav)?;
        Ok(path)
    }

    /// Where this session writes its takes.
    ///
    /// A test that imports one asks here rather than guessing: the directory is
    /// per session precisely so that no test can be told where another's files
    /// are.
    pub fn tracks_dir(&self) -> &std::path::Path {
        &self.tracks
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
