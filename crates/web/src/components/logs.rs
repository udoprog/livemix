//! What the server has been saying about itself, without going and finding a
//! file.

use crate::class;
use crate::components::Well;
use std::collections::VecDeque;

use sockel::{Gap, stack};
use wasm_bindgen::JsValue;
use web_sys::{Element, MouseEvent};
use yew::prelude::*;

use api::ConfigKey;

use crate::Global;
use crate::components::{BarHost, Note, RelatedItem, RelatedToolbar, TextInput};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Change, Listener};
use crate::ui::{ContextMenu, MenuRow, Ticker};

/// How often the tail is asked for, in milliseconds.
const POLL_MS: i32 = 1_000;

/// How many lines this window keeps.
const KEEP_LINES: usize = 2_000;

/// How close to the bottom still counts as being at the bottom, in pixels.
const AT_BOTTOM: f64 = 4.0;

pub(crate) enum Msg {
    SetL10n(Phrases),
    Poll,
    Arrived(api::LogsResponse),
    Reconnected,
    ServerChanged,
    SetLevel(api::LogLevel),
    LevelChanged,
    SetSearch(String),
    SetFollow(bool),
    LevelMenu(bool),
    Scrolled,
    OpenFolder,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// A row the toolbar's error mark asked to be taken to, and which press
    /// asked -- see [`crate::ui::WindowKind::Logs`].
    #[prop_or_default]
    pub(crate) jump: Option<(u64, u64)>,
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct Logs {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    _connection: Listener<()>,
    _server: Listener<()>,
    _config: Listener<Change<ConfigKey>>,
    lines: VecDeque<api::LogEntry>,
    after: u64,
    missed: u64,
    search: String,
    follow: bool,
    level_menu: bool,
    level_anchor: NodeRef,
    list: NodeRef,
    scroll: bool,
    target: NodeRef,
    jump_scroll: bool,
    jump_to_top: bool,
    jump_pending: bool,
    jump_missing: bool,
    ticker: Ticker,
}

impl Component for Logs {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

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

        let jumping = ctx.props().jump.is_some();

        let mut this = Self {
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
            follow: !jumping,
            level_menu: false,
            level_anchor: NodeRef::default(),
            list: NodeRef::default(),
            scroll: false,
            target: NodeRef::default(),
            jump_scroll: false,
            jump_to_top: false,
            jump_pending: jumping,
            jump_missing: false,
            ticker,
        };

        this.resolve_jump(ctx);
        this
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().jump != old.jump {
            self.follow = false;
            self.jump_pending = true;
            self.jump_missing = false;
            self.resolve_jump(ctx);
        }

        true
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
                let moved = self.take(response);
                let jumping = self.jump_pending;

                if jumping {
                    self.resolve_jump(ctx);
                }

                moved || jumping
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
            Msg::LevelMenu(open) => {
                if self.level_menu == open {
                    return false;
                }

                self.level_menu = open;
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
        if self.jump_scroll {
            self.jump_scroll = false;

            if let Some(element) = self.target.cast::<Element>() {
                element.scroll_into_view();
            }

            return;
        }

        if self.jump_to_top {
            self.jump_to_top = false;

            if let Some(list) = self.list.cast::<Element>() {
                list.set_scroll_top(0);
            }

            return;
        }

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

        let target = ctx.props().jump.map(|(seq, _)| seq);

        let shown = self
            .lines
            .iter()
            .filter(|line| shows(line, level, &needle, target))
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
                <span class={classes!(class::FORM_HINT, class::INSET)} data-test="logs-missed">
                    {self.l10n.msg("logs-missed", &args([("missed", self.missed.to_string())]))}
                </span>
            }
        });

        let jump_missing = self.jump_missing.then(|| {
            html! {
                <span class={classes!(class::FORM_HINT, class::INSET)} data-test="logs-jump-missing">
                    {self.l10n.text("logs-jump-missing")}
                </span>
            }
        });

        let body = if shown.is_empty() {
            html! {
                <p class={class::EMPTY_PAGE} data-test="logs-empty">
                    {self.l10n.text("logs-empty")}
                </p>
            }
        } else {
            shown
                .into_iter()
                .map(|line| self.line(line, target))
                .collect()
        };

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
            <div class={classes!(stack(Gap::Tight), class::LOGS_PAGE)}>
                {self.command_bar(ctx, level)}

                <div class={sockel::ToolbarProps { band: true, search: true, ..Default::default() }.classes()}>
                    <TextInput
                        class={class::FILL}
                        value={self.search.clone()}
                        placeholder={self.l10n.text("logs-search")}
                        title={self.l10n.text("logs-search-hint")}
                        test="logs-search"
                        oninput={link.callback(Msg::SetSearch)}
                        onreset={link.callback(|()| Msg::SetSearch(String::new()))}
                    />
                </div>

                {cost}
                {missed}
                {jump_missing}
                <span class={classes!(class::FORM_HINT, class::INSET)} data-test="logs-count">{count}</span>

                <div
                    ref={self.list.clone()}
                    class={Well::new().scroll().classes()}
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

    /// One line. `target` is the row a jump asked to be taken to, if there is
    /// one still pending -- see [`Self::resolve_jump`].
    fn line(&self, line: &api::LogEntry, target: Option<u64>) -> Html {
        let targeted = target == Some(line.seq);

        let node = if targeted {
            self.target.clone()
        } else {
            NodeRef::default()
        };

        html! {
            <div
                ref={node}
                class={classes!(class::LOG_LINE, targeted.then_some(class::LOG_LINE_TARGET))}
                data-level={line.level.key()}
                data-test={targeted.then_some("logs-target")}
                key={line.seq.to_string()}
            >
                <span class={class::LOG_AT}>{clock(line.at)}</span>
                <span class={classes!(class::LOG_LEVEL, level_class(line.level))}>{self.l10n.text(level_key(line.level))}</span>
                <span class={class::LOG_TARGET}>{line.target.clone()}</span>
                <span class={class::LOG_MESSAGE}>{line.message.clone()}</span>
            </div>
        }
    }

    /// Do what a press elsewhere asked: reveal the row it named, or -- once it
    /// is clear the row has already rolled out of what this window keeps --
    /// open at the oldest one still here and say so. Left pending, for a row
    /// this has not polled as far as yet, until the next answer settles it
    /// either way.
    fn resolve_jump(&mut self, ctx: &Context<Self>) {
        let Some((seq, _)) = ctx.props().jump else {
            return;
        };

        if self.lines.iter().any(|line| line.seq == seq) {
            self.jump_pending = false;
            self.jump_missing = false;
            self.jump_scroll = true;
            return;
        }

        if seq <= self.after {
            self.jump_pending = false;
            self.jump_missing = true;
            self.jump_to_top = true;
        }
    }

    /// **The window's own band.** The level the server logs at, whether the
    /// list keeps to its newest line, and where the files are on disk.
    fn command_bar(&self, ctx: &Context<Self>, level: api::LogLevel) -> Html {
        let link = ctx.link();
        let follow = self.follow;

        let mut items = vec![
            RelatedItem {
                test: "logs-level",
                icon: "funnel",
                tooltip: self.l10n.text("logs-level-hint").into(),
                label: Some(self.l10n.text(level_key(level)).into()),
                opens: true,
                node_ref: self.level_anchor.clone(),
                onpress: link.callback(|_: MouseEvent| Msg::LevelMenu(true)),
                ..Default::default()
            },
            RelatedItem {
                test: "logs-follow",
                icon: if follow { "pause" } else { "play" },
                tooltip: self.l10n.text("logs-follow-hint").into(),
                label: Some(self.l10n.text("logs-follow").into()),
                pressed: Some(follow),
                onpress: link.callback(move |_: MouseEvent| Msg::SetFollow(!follow)),
                ..Default::default()
            },
        ];

        if let Some(path) = self.global.server().borrow().logs.clone() {
            items.push(RelatedItem {
                test: "logs-folder",
                icon: "folder-open",
                tooltip: AttrValue::from(format!("{}\n{path}", self.l10n.text("logs-folder-hint"))),
                onpress: link.callback(|_: MouseEvent| Msg::OpenFolder),
                ..Default::default()
            });
        }

        html! {
            <>
                <RelatedToolbar
                    label={self.l10n.text("logs-level")}
                    host={ctx.props().menus.clone()}
                    {items}
                />
                {self.level_menu(ctx, level)}
            </>
        }
    }

    /// The levels the server can log at, one of them chosen.
    fn level_menu(&self, ctx: &Context<Self>, current: api::LogLevel) -> Html {
        if !self.level_menu {
            return Html::default();
        }

        let link = ctx.link();

        let rows = api::LogLevel::ALL.into_iter().map(|level| {
            MenuRow::new(
                level_key(level),
                "funnel",
                self.l10n.text(level_key(level)),
                self.l10n.text(level_key(level)),
                link.batch_callback(move |_: MouseEvent| {
                    vec![Msg::LevelMenu(false), Msg::SetLevel(level)]
                }),
            )
            .choice(level == current)
            .render()
        });

        html! {
            <ContextMenu
                icon="funnel"
                prompt={self.l10n.text("logs-level")}
                anchor={self.level_anchor.clone()}
                on_close={link.callback(|()| Msg::LevelMenu(false))}
            >
                <menu-group>{ for rows }</menu-group>
            </ContextMenu>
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

/// Whether one line is one of the ones on show. `target` is a row a jump asked
/// for, which the level filter never hides -- see [`Logs::resolve_jump`].
fn shows(line: &api::LogEntry, level: api::LogLevel, needle: &str, target: Option<u64>) -> bool {
    if line.level > level && Some(line.seq) != target {
        return false;
    }

    if needle.is_empty() {
        return true;
    }

    line.message.to_lowercase().contains(needle) || line.target.to_lowercase().contains(needle)
}

/// What one level is called, as a message key.
/// The colour modifier of a level's name, if it has one.
fn level_class(level: api::LogLevel) -> Option<&'static str> {
    match level {
        api::LogLevel::Error => Some(class::ERROR),
        api::LogLevel::Warn => Some(class::WARN),
        api::LogLevel::Info => Some(class::INFO),
        api::LogLevel::Debug | api::LogLevel::Trace => None,
    }
}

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
