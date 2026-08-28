//! What the server has been saying about itself, without going and finding a
//! file.
//!
//! livemix writes a log per run (see `livemix::logging`), and on Windows a
//! desktop launch has no terminal beside it — so reading it meant a file browser
//! in a data directory most people have never seen, and over the network it meant
//! not at all. The last few hundred lines are kept in memory by the subscriber
//! that writes them, and this window asks for them.
//!
//! It asks on a clock, once a second, carrying the sequence it already holds; see
//! [`api::LogsRequest`] for why the log is not pushed. A poll that brings nothing
//! redraws nothing, which is most of them. The lines it holds are the window's own
//! and go when it closes.
//!
//! The search and the follow switch are modes forgotten with the window. The level
//! is not: it was a filter over lines already in hand, which could only hide
//! things — asking for `debug` filtered a ring with no `debug` in it. So it is
//! `api::ServerConfig::level`, a stored setting the server acts on, which is why
//! it persists and updates live.
//!
//! It is still a filter here as well, and both halves are wanted: the server
//! decides what is written and this decides what is shown of it. A ring filled at
//! `trace` and turned down to `info` still holds those lines, and turning it back
//! up shows them again without waiting for the server.

use std::collections::VecDeque;

use wasm_bindgen::{JsValue, UnwrapThrowExt};
use web_sys::{Element, MouseEvent};
use yew::prelude::*;

use api::ConfigKey;

use crate::Global;
use crate::components::{Choice, Note, Select, TextInput};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::Ticker;

/// How often the tail is asked for, in milliseconds.
const POLL_MS: i32 = 1_000;

/// How many lines this window keeps.
const KEEP_LINES: usize = 2_000;

/// How close to the bottom still counts as being at the bottom, in pixels.
const AT_BOTTOM: f64 = 4.0;

pub(crate) enum Msg {
    SetL10n(L10n),
    Poll,
    Arrived(api::LogsResponse),
    Reconnected,
    ServerChanged,
    SetLevel(api::LogLevel),
    LevelChanged,
    SetSearch(String),
    SetFollow(bool),
    Scrolled,
    OpenFolder,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {}

pub(crate) struct Logs {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    _connection: Listener<()>,
    _server: Listener<()>,
    _config: Listener<Change<ConfigKey>>,
    lines: VecDeque<api::LogEntry>,
    after: u64,
    missed: u64,
    search: String,
    follow: bool,
    list: NodeRef,
    scroll: bool,
    ticker: Ticker,
}

impl Component for Logs {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let _connection = global.on_connection(ctx.link().callback(|()| Msg::Reconnected));
        let _server = global.on_server(ctx.link().callback(|()| Msg::ServerChanged));

        // Narrowed to the one row this window reads, because every application
        // setting there is arrives on this topic and a log that redrew for the
        // meter ballistics would be redrawing a couple of thousand lines for
        // something it does not draw.
        let _config = global.on_config(ctx.link().batch_callback(|change: Change<ConfigKey>| {
            match change {
                Change::One(key) => (key == api::ServerConfig::KEY).then_some(Msg::LevelChanged),
                // Everything at once, which is a reconnection restating the
                // model. The row may well be in there.
                Change::All => Some(Msg::LevelChanged),
            }
        }));

        let ticker = Ticker::every(ctx, POLL_MS, || Msg::Poll);

        // Opened rather than waited a second for: what a reader wants first is
        // whatever has already happened.
        ctx.link().send_message(Msg::Poll);

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _connection,
            _server,
            _config,
            lines: VecDeque::new(),
            after: 0,
            missed: 0,
            search: String::new(),
            follow: true,
            list: NodeRef::default(),
            scroll: false,
            ticker,
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.ticker.stop();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Poll => {
                if !self.ticker.claim() {
                    return false;
                }

                self.global
                    .logs(self.after, ctx.link().callback(Msg::Arrived));
                false
            }
            Msg::Arrived(response) => {
                self.ticker.release();
                self.take(response)
            }
            Msg::Reconnected => {
                // Whatever was asked for over the connection that has gone is
                // never answered — the queue it was in is dropped with it — so
                // the turn has to be given back here or this window would go
                // quiet for the life of the page. What it holds is *not* thrown
                // away: a reconnection to the same run continues the same log,
                // and one to a restarted run is caught by `take`.
                self.ticker.release();
                ctx.link().send_message(Msg::Poll);
                false
            }
            Msg::ServerChanged => true,
            Msg::SetLevel(level) => {
                let config = self.global.server_config();

                if config.level == Some(level) {
                    return false;
                }

                let Some(payload) = api::ServerConfig {
                    // Stored as an answer somebody gave, even where it is the
                    // level the server would have used anyway: the field's
                    // absence means *nobody has said*, which hands the run back
                    // to `RUST_LOG`. Somebody who has just picked `Info` in a
                    // window has said.
                    level: Some(level),
                    // The rest of the row read now and put straight back, the
                    // way the settings page does it: three settings share this
                    // envelope, and one written against a stale copy of the
                    // others would quietly move an address.
                    ..config
                }
                .encode() else {
                    return false;
                };

                self.global
                    .set_config(api::ServerConfig::KEY, payload, api::ServerConfig::SCOPE);

                // Nothing drawn here: the write announces itself, and
                // `Msg::LevelChanged` is where both that and somebody else's
                // arrive.
                false
            }
            Msg::LevelChanged => {
                // Whether it *moved* is not asked, because there is nowhere here
                // that would remember: the level is read out of the model at
                // draw time. What this costs when the row moved for some other
                // reason is one render of a list that comes out identical.
                self.scroll = self.follow;
                true
            }
            Msg::SetSearch(search) => {
                if self.search == search {
                    return false;
                }

                self.search = search;
                self.scroll = self.follow;
                true
            }
            Msg::SetFollow(follow) => {
                if self.follow == follow {
                    return false;
                }

                self.follow = follow;
                // Pressing it is asking to be taken there, where letting go of
                // it is only asking to be left alone.
                self.scroll = follow;
                true
            }
            Msg::Scrolled => {
                let follow = self.at_bottom();

                if self.follow == follow {
                    return false;
                }

                self.follow = follow;
                // Nothing to scroll: the reader is the one who moved.
                true
            }
            Msg::OpenFolder => {
                self.global.open_logs();
                false
            }
        }
    }

    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        if !self.scroll {
            return;
        }

        self.scroll = false;

        if let Some(list) = self.list.cast::<Element>() {
            list.set_scroll_top(list.scroll_height());
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        // Out of the model rather than out of this window, which is the whole of
        // why the picker now does anything; see this module's own
        // documentation. Nothing stored reads as `Info`, which is what the
        // server writes at when nobody has said — so the picker shows what is
        // actually happening rather than an empty box.
        let level = self.global.server_config().level.unwrap_or_default();

        // Folded once rather than per line: the list is up to `KEEP_LINES` long,
        // and a lowercased copy of the needle for each of them is a couple of
        // thousand allocations every time a line arrives.
        let needle = self.search.to_lowercase();

        let shown = self
            .lines
            .iter()
            .filter(|line| shows(line, level, &needle))
            .collect::<Vec<_>>();

        // What the count is a count *of*, said before the list rather than as a
        // list that is quietly shorter than it was: a filter that has hidden
        // everything and a run that has logged nothing look the same otherwise.
        let count = self.l10n.msg(
            "logs-count",
            &args([
                ("shown", shown.len().to_string()),
                ("kept", self.lines.len().to_string()),
            ]),
        );

        // Only where something actually rolled out of the server's ring. What it
        // says is that this is a tail and the file is the run.
        let missed = (self.missed > 0).then(|| {
            html! {
                <span class="form-hint" data-test="logs-missed">
                    {self.l10n.msg("logs-missed", &args([("missed", self.missed.to_string())]))}
                </span>
            }
        });

        let body = if shown.is_empty() {
            html! {
                <p class="config-empty" data-test="logs-empty">
                    {self.l10n.text("logs-empty")}
                </p>
            }
        } else {
            shown.into_iter().map(|line| self.line(line)).collect()
        };

        let levels = api::LogLevel::ALL
            .into_iter()
            .map(|level| Choice::new(level, self.l10n.text(level_key(level))).key(level.key()))
            .collect::<Vec<_>>();

        // Said only where it is being paid, which is the point of saying it at
        // all: below `info` the audio thread reaches a layer that allocates and
        // takes a lock, and a mixer can drop cycles for it. See
        // `livemix::logging`'s `Collector`. Not a reason to refuse the setting —
        // it is exactly what somebody chasing a fault wants, and `RUST_LOG` has
        // always been able to do it — but it is a reason not to let it be
        // discovered as an xrun an hour later.
        let cost = (level > api::LogLevel::Info).then(|| {
            html! {
                <Note
                    test="logs-level-cost"
                    text={self.l10n.text("logs-level-cost")}
                    detail={self.l10n.text("logs-level-cost-detail")}
                />
            }
        });

        html! {
            <div class="rows logs-page">
                <div class="logs-bar">
                    <Select<api::LogLevel>
                        current={level}
                        options={levels}
                        prompt={self.l10n.text("logs-level")}
                        help={self.l10n.text("logs-level-hint")}
                        test="logs-level"
                        onchange={link.callback(Msg::SetLevel)}
                    />

                    <TextInput
                        value={self.search.clone()}
                        placeholder={self.l10n.text("logs-search")}
                        title={self.l10n.text("logs-search-hint")}
                        test="logs-search"
                        oninput={link.callback(Msg::SetSearch)}
                        onreset={link.callback(|()| Msg::SetSearch(String::new()))}
                    />

                    <button
                        type="button"
                        class={classes!("form-toggle", self.follow.then_some("active"))}
                        data-test="logs-follow"
                        aria-pressed={self.follow.to_string()}
                        title={self.l10n.text("logs-follow-hint")}
                        onclick={link.callback({
                            let follow = self.follow;
                            move |_: MouseEvent| Msg::SetFollow(!follow)
                        })}
                    >
                        <span class={classes!("icon", if self.follow { "pause" } else { "play" })} />
                        <span>{self.l10n.text("logs-follow")}</span>
                    </button>

                    {self.folder(ctx)}
                </div>

                <Note
                    test="logs-hint"
                    text={self.l10n.text("logs-hint")}
                    detail={self.l10n.text("logs-hint-detail")}
                />
                {cost}
                {missed}
                <span class="form-hint" data-test="logs-count">{count}</span>

                <div
                    ref={self.list.clone()}
                    class="logs-list"
                    data-test="logs-list"
                    onscroll={link.callback(|_: Event| Msg::Scrolled)}
                >
                    {body}
                </div>
            </div>
        }
    }
}

impl Logs {
    /// Take what the server answered with.
    fn take(&mut self, response: api::LogsResponse) -> bool {
        // **The run this window was reading is not the run answering.** A
        // restart closes the socket, so this arrives just after a reconnection,
        // and the sequences the two runs hand out are both counted from one:
        // read as a continuation, the new run's opening lines would be dropped
        // as ones already held and the window would sit there empty.
        if response.next < self.after {
            self.lines.clear();
            self.after = 0;
            self.missed = 0;
        }

        let missed = response.missed;

        let mut moved = missed != self.missed;
        self.missed = missed;

        for line in response.entries {
            if line.seq <= self.after {
                continue;
            }

            self.after = line.seq;

            while self.lines.len() >= KEEP_LINES {
                self.lines.pop_front();
            }

            self.lines.push_back(line);
            moved = true;
        }

        if moved && self.follow {
            self.scroll = true;
        }

        moved
    }

    /// One line.
    fn line(&self, line: &api::LogEntry) -> Html {
        html! {
            <div class="log-line" data-level={line.level.key()} key={line.seq.to_string()}>
                <span class="log-at">{clock(line.at)}</span>
                <span class="log-level">{self.l10n.text(level_key(line.level))}</span>
                <span class="log-target">{line.target.clone()}</span>
                <span class="log-message">{line.message.clone()}</span>
            </div>
        }
    }

    /// The path the files are at, and the button that opens it there.
    fn folder(&self, ctx: &Context<Self>) -> Html {
        let Some(path) = self.global.server().borrow().logs.clone() else {
            return Html::default();
        };

        html! {
            <button
                type="button"
                class="form-toggle"
                data-test="logs-folder"
                // What the press does, and then where. The path alone was the
                // whole title, which answers the second question and leaves the
                // first — *whose* file browser — to be found out by pressing it
                // from another machine and watching nothing happen. That is
                // exactly what `logs-folder-hint` says, and it was written and
                // then never shown.
                title={format!("{}\n{path}", self.l10n.text("logs-folder-hint"))}
                onclick={ctx.link().callback(|_: MouseEvent| Msg::OpenFolder)}
            >
                <span class="icon folder-open" aria-hidden="true" />
                <span>{self.l10n.text("logs-folder")}</span>
            </button>
        }
    }

    /// Whether the list is at its foot, which is the whole of what following is.
    fn at_bottom(&self) -> bool {
        let Some(list) = self.list.cast::<Element>() else {
            return self.follow;
        };

        let seen = f64::from(list.scroll_top()) + f64::from(list.client_height());
        seen >= f64::from(list.scroll_height()) - AT_BOTTOM
    }
}

/// Whether one line is one of the ones on show.
fn shows(line: &api::LogEntry, level: api::LogLevel, needle: &str) -> bool {
    // Ordered by severity, so "this level and above" is the comparison rather
    // than a table; see `api::LogLevel`.
    if line.level > level {
        return false;
    }

    if needle.is_empty() {
        return true;
    }

    // Over the target as well as the message, because half of what somebody
    // types here is the part of livemix they are asking about — `audio`,
    // `schedule` — which is what a target is.
    line.message.to_lowercase().contains(needle) || line.target.to_lowercase().contains(needle)
}

/// What one level is called, as a message key.
fn level_key(level: api::LogLevel) -> &'static str {
    match level {
        api::LogLevel::Error => "logs-level-error",
        api::LogLevel::Warn => "logs-level-warn",
        api::LogLevel::Info => "logs-level-info",
        api::LogLevel::Debug => "logs-level-debug",
        api::LogLevel::Trace => "logs-level-trace",
    }
}

/// When a line was logged, in the reader's own zone.
fn clock(at: u64) -> String {
    let date = js_sys::Date::new(&JsValue::from_f64(at as f64));

    format!(
        "{:02}:{:02}:{:02}.{:03}",
        date.get_hours(),
        date.get_minutes(),
        date.get_seconds(),
        date.get_milliseconds(),
    )
}
