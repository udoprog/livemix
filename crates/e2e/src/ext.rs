//! What the livemix frontend asks of a browser beyond what `yew-e2e` offers
//! every application: its windows, menus, pickers and Library.

use anyhow::{Result, bail};
use thirtyfour::prelude::*;
use tokio::time;
use yew_e2e::{IntoBy, TestDriver};

/// Livemix's own gestures, on the driver every test is handed. In the prelude,
/// so a test calls them as it calls the driver's own.
#[allow(async_fn_in_trait)]
pub trait DriverExt {
    /// **Stand the Library's details dialog open**, on its first recording
    /// unless it is open already: Details on the row's own menu selects it and
    /// opens the dialog, which holds its format, uses, check result and
    /// history.
    async fn show_library_details(&self) -> Result<()>;

    /// **Close the Library's details dialog** with its close press, if it is
    /// open: it covers the desk, so nothing behind it can be pressed.
    async fn hide_library_details(&self) -> Result<()>;

    /// **Wait for the Library's first recording's menu to hold `row`**, a
    /// selector for one of its rows in some state, reading the menu afresh
    /// each time, and put the menu down again.
    async fn wait_library_menu_row(&self, row: &str) -> Result<()>;

    /// **Open the Library's `index`th recording's own menu**, right-clicking
    /// its row again until the menu stands: a right-click sent while a window
    /// is still settling into a new size can land without opening it. While
    /// the details dialog shows that recording, its menu press opens the menu
    /// instead; a dialog showing another one is closed first.
    async fn open_library_menu(&self, index: usize) -> Result<()>;

    /// **Press `item` on the Library's `index`th recording's own menu**, the
    /// right-click menu every action on a recording stands in. Check and
    /// rebuild leave the menu up, turning their row busy while they run.
    async fn library_menu(&self, index: usize, item: &str) -> Result<()>;

    /// **Press one command in the library's File menu.** The window used to
    /// stand its commands on two toolbars of its own; they are all behind
    /// this one menu now, in the band the window's chrome draws.
    ///
    /// The menu closes on the press, so the row is waited out here rather
    /// than left for the next command to trip over. The details dialog is
    /// put down first, since it covers the menu's press; so it is by the
    /// other helpers that press the window's toolbar.
    async fn library_file_command(&self, row: &str) -> Result<()>;

    /// **Rename the library's `index`th recording** the way somebody would:
    /// Rename on its right-click menu, the new name typed where the old one
    /// was, and Enter. Waits for the row to read the new name.
    async fn library_rename(&self, index: usize, name: &str) -> Result<()>;

    /// **Hold the library's File menu open**, for a test that needs to look
    /// at one of its commands rather than press it: any press closes the menu
    /// behind it.
    async fn open_library_file_menu(&self) -> Result<()>;

    /// Put it away again without pressing anything in it.
    async fn close_library_file_menu(&self) -> Result<()>;

    /// **Open the library's Activity menu**, where file work under way and
    /// what failed are listed; nothing to do when it is already open.
    async fn open_library_activity(&self) -> Result<()>;

    /// **Import files into the library**, reached from the File menu the
    /// import command now lives in. Several paths are separated by newlines,
    /// the way a file input takes them.
    ///
    /// The file input itself is the page's, not the menu's: it has to outlive
    /// the press that opens the picker, so it is found after the command
    /// rather than inside it.
    async fn library_import(&self, files: &str) -> Result<()>;

    /// Hold completion of library-import XHRs after the server has answered.
    /// The browser still uploads normally; only the page's response callback is
    /// delayed, which leaves its optimistic state observable without changing
    /// the production server.
    async fn delay_library_import_responses(&self, millis: u64) -> Result<()>;

    /// Observe native selection and recording drags without manufacturing either.
    async fn watch_text_selection(&self) -> Result<()>;

    async fn text_selection(&self) -> Result<(String, u64)>;

    /// Run in a second tab showing `window`, then close it and return.
    async fn in_new_tab(&self, window: &str, run: impl AsyncFnOnce() -> Result<()>) -> Result<()>;

    /// Run in a second window showing `window`, then close it and return.
    async fn in_new_window(
        &self,
        window: &str,
        run: impl AsyncFnOnce() -> Result<()>,
    ) -> Result<()>;

    /// Wait for a visible window named by its `data-window` value.
    /// A second context restores the session's view, which may have no mixer
    /// to publish `page-mix`.
    async fn wait_window(&self, window: &str) -> Result<()>;

    /// Go to another livemix and wait for its mixer to be up.
    async fn visit(&self, url: &str) -> Result<String>;

    /// **Wait for `page` to have rendered everything it has.**
    ///
    /// `page-mix`, which is every caller, is published by a mix view rendering
    /// and by nothing else. A page that never claims it is therefore usually a
    /// page with no mix view open rather than a page that failed to start, and
    /// the report says so: the two look identical from here and are nothing
    /// alike to chase.
    async fn wait_page(&self, page: &str) -> Result<()>;

    /// **Close the window `window` names, and only it.** A window standing in
    /// a tab group is closed from its own tab, since the titlebar's close takes
    /// every tab in the group; one standing alone has only the titlebar's.
    /// `window` names the element carrying `data-window`, which is the tab in
    /// front.
    async fn close_window(&self, window: impl IntoBy) -> Result<()>;

    /// Open one of the windows the toolbar offers, named by its `data-test`.
    async fn open_window(&self, test: &str) -> Result<()>;

    /// Press one row of one of the windows menu's two runs — the mixers, or the
    /// control controllers — opening the menu and turning to that run first.
    async fn windows_run(&self, pane: &str, test: &str) -> Result<()>;

    /// Open the windows menu and turn it to one of its two runs, without
    /// pressing anything in it.
    async fn open_windows_run(&self, pane: &str) -> Result<()>;

    /// Make a mixer from the windows menu, which is where every one of them
    /// after the first comes from.
    async fn add_mixer(&self) -> Result<()>;

    /// Make a control surface from the windows menu.
    async fn add_surface(&self) -> Result<()>;

    /// Press one row of a strip's own menu, opening the menu first.
    async fn strip_menu(&self, button: impl IntoBy, index: usize, test: &str) -> Result<()>;

    /// Answer a picker: press the answer named `choice`, opening the button
    /// called `test` first where the answers are behind one.
    ///
    /// A `components::Select` keeps its answers behind a button, so they exist
    /// only while it is open. A `PageMenu` with room to stand open and a
    /// `ChoiceBar` never had a button at all, and their answers are on the page
    /// already. Which of the three is on screen is a matter of how wide the
    /// window got, so this asks rather than assumes.
    async fn choose(&self, test: &str, choice: &str) -> Result<()>;

    /// Bring a picker's answers into view without answering it, for a test that
    /// reads what is on offer. A no-op where they are already standing; see
    /// [`Self::choose`].
    async fn open_choices(&self, test: &str) -> Result<()>;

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
    /// for it by key: [`Self::raise_tab_key`].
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
    async fn raise_tab(&self, name: &str) -> Result<()>;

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
    async fn raise_tab_key(&self, key: &str) -> Result<()>;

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
    async fn tab_key(&self, prefix: &str) -> Result<String>;

    /// Which answer of a menu has focus, as its `data-choice`, and `None` where
    /// nothing is focused or what is carries no name.
    async fn focused_choice(&self) -> Result<Option<String>>;

    /// The same, for a menu whose rows are named by `data-test`: a strip's,
    /// which is a run of `Block`s and where each of them is a different control.
    async fn focused_test(&self) -> Result<Option<String>>;

    /// The same, for whatever control has the keyboard: a knob and a fader are
    /// named by the control they stand for and by nothing else.
    async fn focused_control(&self) -> Result<Option<String>>;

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
    async fn close_menu(&self) -> Result<()>;
}

impl DriverExt for TestDriver {
    async fn show_library_details(&self) -> Result<()> {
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

    async fn hide_library_details(&self) -> Result<()> {
        const DETAILS: &str = "[data-test='library-recording-details']";

        if self.find_all(By::Css(DETAILS)).await?.is_empty() {
            return Ok(());
        }

        self.find_one_by("[data-test='library-recording-details-close']")
            .await?
            .click()
            .await?;
        self.wait_count(DETAILS, 0).await
    }

    async fn wait_library_menu_row(&self, row: &str) -> Result<()> {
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

    async fn open_library_menu(&self, index: usize) -> Result<()> {
        let recording = self
            .find_nth("[data-test='library-row']", index)
            .await?
            .attr("data-recording-id")
            .await?;
        let shown = match self
            .find_all(By::Css(".library-details[data-recording-id]"))
            .await?
            .first()
        {
            Some(details) => Some(details.attr("data-recording-id").await?),
            None => None,
        };
        let from_details = shown.as_deref() == Some(recording.as_str());

        if !from_details {
            self.hide_library_details().await?;
        }

        self.wait_until("the recording's menu to open", async || {
            self.close_menu().await?;

            if from_details {
                self.find_one_by("[data-test='library-details-menu']")
                    .await?
                    .click()
                    .await?;
            } else {
                self.find_nth("[data-test='library-row']", index)
                    .await?
                    .context_click()
                    .await?;
            }

            Ok(self.count("menu [data-test='library-copy-path']").await? == 1)
        })
        .await
    }

    async fn library_menu(&self, index: usize, item: &str) -> Result<()> {
        tracing::trace!(index, item, "Pressing a library recording's menu row");

        self.open_library_menu(index).await?;

        let row = format!("menu [data-test='{item}']");
        self.wait_count(&row, 1).await?;
        self.find_one_by(&row).await?.click().await
    }

    async fn library_file_command(&self, row: &str) -> Result<()> {
        self.hide_library_details().await?;
        self.find_one_by("[data-test='library-file']")
            .await?
            .click()
            .await?;
        self.wait_count(row, 1).await?;
        self.find_one_by(row).await?.click().await?;
        self.wait_count(row, 0).await?;
        Ok(())
    }

    async fn library_rename(&self, index: usize, name: &str) -> Result<()> {
        tracing::trace!(index, name, "Renaming a library recording");

        self.open_library_menu(index).await?;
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

    async fn open_library_file_menu(&self) -> Result<()> {
        self.hide_library_details().await?;
        self.find_one_by("[data-test='library-file']")
            .await?
            .click()
            .await?;
        self.wait_count("[data-test='library-import']", 1).await?;
        Ok(())
    }

    async fn close_library_file_menu(&self) -> Result<()> {
        self.press_key(Key::Escape).await?;
        self.wait_count("[data-test='library-import']", 0).await?;
        Ok(())
    }

    async fn open_library_activity(&self) -> Result<()> {
        self.hide_library_details().await?;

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

    async fn library_import(&self, files: &str) -> Result<()> {
        self.library_file_command("[data-test='library-import']")
            .await?;
        self.find_one_by("[data-test='library-import-file']")
            .await?
            .send_keys(files)
            .await?;
        Ok(())
    }

    async fn delay_library_import_responses(&self, millis: u64) -> Result<()> {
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
        self.webdriver().execute(script, Vec::new()).await?;
        Ok(())
    }

    async fn watch_text_selection(&self) -> Result<()> {
        self.webdriver().execute(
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

    async fn text_selection(&self) -> Result<(String, u64)> {
        let value = self.webdriver().execute(
            "return [window.getSelection().toString(), Number(document.body.dataset.recordingDrags || 0)];",
            Vec::new()).await?;
        Ok(serde_json::from_value(value.json().clone())?)
    }

    async fn in_new_tab(&self, window: &str, run: impl AsyncFnOnce() -> Result<()>) -> Result<()> {
        self.in_second_tab(async move || {
            self.wait_window(window).await?;
            run().await
        })
        .await
    }

    async fn in_new_window(
        &self,
        window: &str,
        run: impl AsyncFnOnce() -> Result<()>,
    ) -> Result<()> {
        self.in_second_window(async move || {
            self.wait_window(window).await?;
            run().await
        })
        .await
    }

    async fn wait_window(&self, window: &str) -> Result<()> {
        let selector = By::Css(format!("[data-window='{window}']"));
        let arrived = self
            .wait_until_within(
                self.load_timeout(),
                format_args!("window {window}"),
                async || {
                    for element in self
                        .find_all_within(self.load_timeout(), selector.clone())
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

    async fn visit(&self, url: &str) -> Result<String> {
        let was = self.webdriver().current_url().await?;

        tracing::trace!(url, %was, "Going to another mixer");

        self.webdriver().goto(url).await?;
        self.wait_page("page-mix").await?;

        Ok(was.to_string())
    }

    async fn wait_page(&self, page: &str) -> Result<()> {
        tracing::trace!(page, "Waiting for page");

        let selector = format!("body[data-page='{page}']");

        let arrived = self
            .wait_until_within(
                self.load_timeout(),
                format_args!("page {page}"),
                async || {
                    Ok(!self
                        .find_all_within(self.load_timeout(), By::Css(&selector))
                        .await?
                        .is_empty())
                },
            )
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

    async fn close_window(&self, window: impl IntoBy) -> Result<()> {
        let by = window.into_by();

        tracing::trace!(?by, "Closing a window");

        let deadline = time::Instant::now() + self.wait_timeout();

        loop {
            if try_close_window(self, by.clone()).await.is_ok() {
                return Ok(());
            }

            if time::Instant::now() >= deadline {
                return try_close_window(self, by).await;
            }

            time::sleep(yew_e2e::POLL_INTERVAL).await;
        }
    }

    async fn open_window(&self, test: &str) -> Result<()> {
        tracing::trace!(test, "Opening a window from the toolbar");

        self.press_nth("[data-test='toolbar-windows']", 0).await?;
        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await
    }

    async fn windows_run(&self, pane: &str, test: &str) -> Result<()> {
        tracing::trace!(pane, test, "Pressing a row of a windows menu run");

        self.open_windows_run(pane).await?;
        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await
    }

    async fn open_windows_run(&self, pane: &str) -> Result<()> {
        tracing::trace!(pane, "Turning the windows menu to a run");

        self.press_nth("[data-test='toolbar-windows']", 0).await?;
        self.press_nth(By::Css(format!("[data-test='{pane}']")), 0)
            .await
    }

    async fn add_mixer(&self) -> Result<()> {
        self.windows_run("toolbar-mixers", "toolbar-add-mix").await
    }

    async fn add_surface(&self) -> Result<()> {
        self.windows_run("toolbar-surfaces", "toolbar-add-surface")
            .await
    }

    async fn strip_menu(&self, button: impl IntoBy, index: usize, test: &str) -> Result<()> {
        tracing::trace!(index, test, "Pressing a row of a strip's menu");

        self.context_press_nth(button, index).await?;

        self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
            .await
    }

    async fn choose(&self, test: &str, choice: &str) -> Result<()> {
        tracing::trace!(test, choice, "Answering a picker");

        let answer = format!("[data-test='select-option'][data-choice='{choice}']");

        if self.find_all(By::Css(answer.clone())).await?.is_empty() {
            self.press_nth(By::Css(format!("[data-test='{test}']")), 0)
                .await?;
        }

        self.press_nth(By::Css(answer), 0).await
    }

    async fn open_choices(&self, test: &str) -> Result<()> {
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

    async fn raise_tab(&self, name: &str) -> Result<()> {
        tracing::trace!(name, "Raising a tabbed window by title");
        raise_tab_by(self, "title", "titled", name).await
    }

    async fn raise_tab_key(&self, key: &str) -> Result<()> {
        tracing::trace!(key, "Raising a tabbed window by key");
        raise_tab_by(self, "data-tab", "keyed", key).await
    }

    async fn tab_key(&self, prefix: &str) -> Result<String> {
        const TABS: &str = ".window-tabs .tab";

        tracing::trace!(prefix, "Reading a tab key");

        let deadline = time::Instant::now() + self.wait_timeout();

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
                    self.wait_timeout()
                );
            }

            time::sleep(yew_e2e::POLL_INTERVAL).await;
        }
    }

    async fn focused_choice(&self) -> Result<Option<String>> {
        self.focused_attr("data-choice").await
    }

    async fn focused_test(&self) -> Result<Option<String>> {
        self.focused_attr("data-test").await
    }

    async fn focused_control(&self) -> Result<Option<String>> {
        self.focused_attr("data-control").await
    }

    async fn close_menu(&self) -> Result<()> {
        tracing::trace!("Closing whatever menus are up");

        const MENUS: &str = "menu:not(.page-menu)";

        self.wait_until("every menu to come down", async || {
            let up = self.find_all(By::Css(MENUS)).await?.len();

            if up == 0 {
                return Ok(true);
            }

            self.press_key(Key::Escape).await?;

            // A menu leaves the page a moment after its Escape, and another
            // Escape sent into that moment would put down what stands under
            // it, such as the Library's details dialog.
            let _ = self
                .wait_until_within(
                    time::Duration::from_millis(500),
                    "a menu to answer Escape",
                    async || Ok(self.find_all(By::Css(MENUS)).await?.len() < up),
                )
                .await;
            Ok(false)
        })
        .await
    }
}

async fn try_close_window(driver: &TestDriver, by: By) -> Result<()> {
    let window = driver.find_one_by(by).await?;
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

/// The raise both of the above are: poll the box until some tab's `attr`
/// reads `want`, and fail naming what the tabs did read.
///
/// **Polling rather than one scan is deliberate.** A strict failure taken
/// from a single scan made before the tabs had rendered would be a new
/// flake at every one of these call sites, so the refusal is only spent
/// once the wait is genuinely up.
async fn raise_tab_by(driver: &TestDriver, attr: &str, said: &str, want: &str) -> Result<()> {
    const TABS: &str = ".window-tabs .tab";

    let deadline = time::Instant::now() + driver.wait_timeout();

    loop {
        let found = driver.find_all_attrs(TABS, attr).await?;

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
                let keys = driver.find_all_attrs(TABS, "data-tab").await?;

                bail!(
                    "two tabs are {said} {want:?}, at {at} and {other}; \
                     a tab's key is what identifies one, and these are {keys:?}"
                );
            }

            return driver.press_nth(TABS, at).await;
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
                driver.wait_timeout()
            );
        }

        time::sleep(yew_e2e::POLL_INTERVAL).await;
    }
}
