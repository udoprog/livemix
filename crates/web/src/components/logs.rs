//! What the server has been saying about itself, without going and finding a
//! file.

use std::collections::VecDeque;

use wasm_bindgen::{JsValue, UnwrapThrowExt};
use web_sys::{Element, MouseEvent};
use yew::prelude::*;

use api::ConfigKey;

use crate::Global;
use crate::components::{Choice, Note, Select, TextInput, Toggle};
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

        let _config =
            global.on_config(
                ctx.link()
                    .batch_callback(|change: Change<ConfigKey>| match change {
                        Change::One(key) => {
                            (key == api::ServerConfig::KEY).then_some(Msg::LevelChanged)
                        }
                        Change::All => Some(Msg::LevelChanged),
                    }),
            );

        let ticker = Ticker::every(ctx, POLL_MS, || Msg::Poll);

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
                    level: Some(level),
                    ..config
                }
                .encode() else {
                    return false;
                };

                self.global
                    .set_config(api::ServerConfig::KEY, payload, api::ServerConfig::SCOPE);

                false
            }
            Msg::LevelChanged => {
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
                self.scroll = follow;
                true
            }
            Msg::Scrolled => {
                let follow = self.at_bottom();

                if self.follow == follow {
                    return false;
                }

                self.follow = follow;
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

        let level = self.global.server_config().level.unwrap_or_default();

        let needle = self.search.to_lowercase();

        let shown = self
            .lines
            .iter()
            .filter(|line| shows(line, level, &needle))
            .collect::<Vec<_>>();

        let count = self.l10n.msg(
            "logs-count",
            &args([
                ("shown", shown.len().to_string()),
                ("kept", self.lines.len().to_string()),
            ]),
        );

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

                    <Toggle
                        class="toggle-bar"
                        active={self.follow}
                        pressed={self.follow}
                        test="logs-follow"
                        title={self.l10n.text("logs-follow-hint")}
                        onclick={link.callback({
                            let follow = self.follow;
                            move |_: MouseEvent| Msg::SetFollow(!follow)
                        })}
                    >
                        <span class={classes!(
                            "icon",
                            "toggle-glyph",
                            if self.follow { "pause" } else { "play" },
                        )} />
                        <span>{self.l10n.text("logs-follow")}</span>
                    </Toggle>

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
            <Toggle
                class="toggle-bar"
                test="logs-folder"
                title={format!("{}\n{path}", self.l10n.text("logs-folder-hint"))}
                onclick={ctx.link().callback(|_: MouseEvent| Msg::OpenFolder)}
            >
                <span class="icon toggle-glyph folder-open" aria-hidden="true" />
                <span>{self.l10n.text("logs-folder")}</span>
            </Toggle>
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
    if line.level > level {
        return false;
    }

    if needle.is_empty() {
        return true;
    }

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
