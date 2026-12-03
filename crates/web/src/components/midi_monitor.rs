//! What the desk's controllers are actually sending.

use std::collections::VecDeque;

use sockel::{Align, ClusterProps, Gap, Justify, stack};
use wasm_bindgen::JsValue;
use web_sys::{Element, MouseEvent};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::midi_devices::{self};
use crate::components::{
    BarHost, ControllerMenu, FilterBar, RelatedItem, RelatedToolbar, Toggle, chip, controllers,
    mcu, midi_mappings,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Change, Listener};
use crate::ui::{ContextMenu, MenuRow, OpenWindows, Ticker, WindowKind};

/// **A stable word for one source**, which is what a browser test finds a row
/// by and what a key is built from. Not what a person reads: that is the port's
/// or the controller's own name, which somebody can change.
fn subject_key(subject: api::MidiSubject) -> String {
    match subject {
        api::MidiSubject::Controller { id } => format!("controller:{id}"),
        api::MidiSubject::Port { id } => format!("port:{id}"),
        api::MidiSubject::Bus { id } => format!("bus:{id}"),
    }
}

/// How often the traffic is asked for, in milliseconds.
const POLL_MS: i32 = 100;

/// How many messages this window keeps.
const KEEP_EVENTS: usize = 2_000;

#[derive(Default)]
struct History {
    devices: VecDeque<api::MidiEvent>,
    buses: VecDeque<api::MidiEvent>,
    epoch: u64,
    request: u64,
    pending: Option<(u64, u64)>,
    replace: bool,
}

impl History {
    fn request(&mut self) -> Option<(u64, u64)> {
        if self.pending.is_some() {
            return None;
        }
        self.request = self.request.wrapping_add(1);
        let request = (self.request, self.epoch);
        self.pending = Some(request);
        Some(request)
    }

    fn finish(&mut self, request: (u64, u64)) -> bool {
        if self.pending != Some(request) {
            return false;
        }
        self.pending = None;
        true
    }

    fn reconnect(&mut self) {
        self.invalidate();
        self.pending = None;
        // A bulk state refresh cannot tell us which buses disappeared while
        // offline. Replace from an authoritative history snapshot instead.
        self.replace = true;
    }

    fn request_after(&self, after: u64) -> u64 {
        if self.replace { 0 } else { after }
    }

    fn begin_response(&mut self, next: u64, after: &mut u64) -> bool {
        if !self.replace && next > *after {
            return false;
        }
        self.clear();
        *after = 0;
        true
    }

    fn admit(
        &self,
        epoch: u64,
        response: api::MidiMonitorResponse,
    ) -> Option<api::MidiMonitorResponse> {
        (epoch == self.epoch).then_some(response)
    }

    fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    fn buses_changed(
        &mut self,
        change: Change<api::BusId>,
        live: impl Fn(api::BusId) -> bool,
        sources: &mut Vec<api::MidiSource>,
    ) {
        let Change::One(id) = change else {
            return;
        };
        if live(id) {
            return;
        }
        // One bounded epoch invalidates every response captured before an
        // explicit deletion; bulk initial state is not evidence of retirement.
        self.invalidate();
        let subject = api::MidiSubject::Bus { id };
        self.retain(|event| event.subject != subject);
        sources.retain(|source| source.subject != subject);
    }

    fn push(&mut self, event: api::MidiEvent) {
        let events = if matches!(event.subject, api::MidiSubject::Bus { .. }) {
            &mut self.buses
        } else {
            &mut self.devices
        };
        if events.len() >= KEEP_EVENTS {
            events.pop_front();
        }
        events.push_back(event);
    }

    fn iter(&self) -> impl Iterator<Item = &api::MidiEvent> {
        self.devices.iter().chain(&self.buses)
    }

    fn shown(&self, only: Option<api::MidiSubject>) -> Vec<&api::MidiEvent> {
        let mut shown = self
            .iter()
            .filter(|event| only.is_none_or(|subject| subject == event.subject))
            .collect::<Vec<_>>();
        shown.sort_by_key(|event| event.seq);
        shown
    }

    fn take(&mut self, after: &mut u64, next: u64, events: Vec<api::MidiEvent>) -> bool {
        let mut moved = false;
        for event in events {
            if event.seq <= *after {
                continue;
            }
            *after = event.seq;
            self.push(event);
            moved = true;
        }
        *after = (*after).max(next.saturating_sub(1));
        moved
    }

    fn len(&self) -> usize {
        self.devices.len().saturating_add(self.buses.len())
    }

    fn is_empty(&self) -> bool {
        self.devices.is_empty() && self.buses.is_empty()
    }

    fn clear(&mut self) {
        self.invalidate();
        self.replace = false;
        self.devices.clear();
        self.buses.clear();
    }

    fn retain(&mut self, keep: impl Fn(&api::MidiEvent) -> bool) {
        self.devices.retain(&keep);
        self.buses.retain(keep);
    }
}

/// **Whether a narrowing still names something this window could show.**
///
/// Kept out of the component so the rule can be pinned without a desk. A thing
/// the desk still has holds the narrowing even though it has never spoken, and
/// so does one that is gone but left messages behind; what does not hold is a
/// narrowing to something the desk has never heard of, which is a window that
/// can never fill sitting behind a filter nobody put there today.
///
/// `stated` is the whole of what makes that safe to act on, and it is
/// [`Global::stated`] rather than anything this window counts for itself: an
/// empty model is the desk saying it has nothing only once the server has
/// finished saying what there is. This window polls on a clock instead of
/// waking on the model, so unlike its neighbours it has to ask. A reconnect
/// empties the model and puts the answer back to no, which is why nothing here
/// has to be told about one.
fn narrowing_holds(
    stated: bool,
    only: api::MidiSubject,
    on_desk: impl Fn(api::MidiSubject) -> bool,
    sources: &[api::MidiSource],
) -> bool {
    !stated || on_desk(only) || sources.iter().any(|source| source.subject == only)
}

/// How close to the bottom still counts as being at the bottom, in pixels. The
/// log window's own, and for the reason stated there: a browser's scroll
/// arithmetic is fractional.
const AT_BOTTOM: f64 = 4.0;

/// How long after a message a control still reads as *moving*, in milliseconds.
const MOVING_MS: u64 = 400;

pub(crate) enum Msg {
    SetL10n(Phrases),
    SetOpenWindows(OpenWindows),
    Poll,
    Arrived((u64, u64), api::MidiMonitorResponse),
    BusesChanged(Change<api::BusId>),
    Reconnected,
    Only(Option<api::MidiSubject>),
    Clear,
    Cleared(api::ClearMidiMonitorResponse),
    ToggleRaw,
    ToggleLogging,
    ControllerMenu(Option<(api::ControllerId, (f64, f64))>),
    ShowMapping(api::MidiBindingId),
    ClearState(api::MidiSubject),
    Detach(api::MidiWatchTarget),
    LogMenu(bool),
    ViewMenu(bool),
    SetFollow(bool),
    Scrolled,
    Changed,
    Ignore,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The subject this window is narrowed to. Carried by the window rather than
    /// held here, so it survives a layout the way a routing filter does.
    #[prop_or_default]
    pub(crate) only: Option<api::MidiSubject>,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct MidiMonitor {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    _connection: Listener<()>,
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _graph: Listener<()>,
    _config: Listener<Change<api::ConfigKey>>,
    events: History,
    sources: Vec<api::MidiSource>,
    after: u64,
    missed: bool,
    now: u64,
    only: Option<api::MidiSubject>,
    follow: bool,
    raw: bool,
    controller_menu: Option<(api::ControllerId, (f64, f64))>,
    log_menu: bool,
    view_menu: bool,
    log_anchor: NodeRef,
    view_anchor: NodeRef,
    list: NodeRef,
    scroll: bool,
    ticker: Ticker,
}

impl Component for MidiMonitor {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx::<Self, OpenWindows>(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

        let _connection = global.on_connection(ctx.link().callback(|()| Msg::Reconnected));

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(Msg::BusesChanged));
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));

        let _config =
            global.on_config(
                ctx.link()
                    .callback(|change: Change<api::ConfigKey>| match &change {
                        Change::One(key)
                            if api::Controller::id_of(key).is_none()
                                && api::MidiWatch::target_of(key).is_none()
                                && *key != api::ConfigKey::field(api::ConfigField::MidiLog) =>
                        {
                            Msg::Ignore
                        }
                        _ => Msg::Changed,
                    }),
            );

        let ticker = Ticker::every(ctx, POLL_MS, || Msg::Poll);

        ctx.link().send_message(Msg::Poll);

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            _connection,
            _ports,
            _buses,
            _graph,
            _config,
            events: History::default(),
            sources: Vec::new(),
            after: 0,
            missed: false,
            now: 0,
            only: ctx.props().only,
            follow: true,
            raw: false,
            controller_menu: None,
            log_menu: false,
            view_menu: false,
            log_anchor: NodeRef::default(),
            view_anchor: NodeRef::default(),
            list: NodeRef::default(),
            scroll: false,
            ticker,
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.ticker.stop();
    }

    /// The window carries what this is narrowed to, so a change to it arrives
    /// here rather than being held on both sides.
    fn changed(&mut self, ctx: &Context<Self>, _: &Self::Properties) -> bool {
        self.only = ctx.props().only;
        true
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Poll => {
                let Some(request) = self.events.request() else {
                    return false;
                };

                self.global.midi_monitor(
                    self.events.request_after(self.after),
                    ctx.link()
                        .callback(move |response| Msg::Arrived(request, response)),
                );
                false
            }
            Msg::Arrived(request, response) => {
                if !self.events.finish(request) {
                    return false;
                }
                let Some(response) = self.events.admit(request.1, response) else {
                    // Keep the cursor unchanged: the replacement poll can
                    // still recover device lines from the rejected response.
                    ctx.link().send_message(Msg::Poll);
                    return false;
                };

                let moved = self.take(response);

                if let Some(only) = self.only
                    && !narrowing_holds(
                        self.global.stated(),
                        only,
                        |subject| self.on_desk(subject),
                        &self.sources,
                    )
                {
                    ctx.link().send_message(Msg::Only(None));
                }

                moved
            }
            Msg::Reconnected => {
                self.events.reconnect();
                ctx.link().send_message(Msg::Poll);
                false
            }
            Msg::Only(only) => {
                if self.only == only {
                    return false;
                }

                self.open_windows.show(WindowKind::MidiMonitor(only));
                self.scroll = self.follow;
                false
            }
            Msg::Clear => {
                self.global
                    .clear_midi_monitor(ctx.link().callback(Msg::Cleared));
                false
            }
            Msg::Detach(watching) => {
                self.global
                    .remove_config(api::MidiWatch::key(watching), api::MidiWatch::SCOPE);

                false
            }
            Msg::ClearState(subject) => {
                self.global.clear_controller_state(subject);
                false
            }
            Msg::Cleared(response) => {
                self.events.clear();

                self.after = response.next.saturating_sub(1);
                self.missed = false;
                self.scroll = self.follow;
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::ControllerMenu(at) => {
                self.controller_menu = at;
                true
            }
            Msg::LogMenu(open) => {
                if self.log_menu == open {
                    return false;
                }

                self.log_menu = open;
                true
            }
            Msg::ViewMenu(open) => {
                if self.view_menu == open {
                    return false;
                }

                self.view_menu = open;
                true
            }
            Msg::ShowMapping(id) => {
                self.open_windows.show(WindowKind::MidiMapping(id));
                false
            }
            Msg::ToggleRaw => {
                self.raw = !self.raw;
                true
            }
            Msg::ToggleLogging => {
                let key = api::ConfigKey::field(api::ConfigField::MidiLog);
                let logging = self.logging();

                self.global
                    .set_config(key, api::Value::from(!logging), api::ConfigScope::Global);

                false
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
            Msg::BusesChanged(change) => {
                let buses = self.global.buses().borrow();
                self.events
                    .buses_changed(change, |id| buses.get(&id).is_some(), &mut self.sources);
                true
            }
            Msg::Changed => true,
            Msg::Ignore => false,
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

        let now = self.now;

        let speaking = self.mcu_sources();

        let named: &[api::ControllerId] = match self.raw {
            true => &[],
            false => &speaking,
        };

        let listed = self
            .sources
            .iter()
            .filter(|source| self.only.is_none_or(|only| source.subject == only))
            .collect::<Vec<_>>();

        let sources = listed
            .into_iter()
            .map(|source| self.source(ctx, source, now, named))
            .collect::<Html>();

        let shown = self.events.shown(self.only);

        let count = self.l10n.msg(
            "midi-monitor-count",
            &args([
                ("shown", shown.len().to_string()),
                ("kept", self.events.len().to_string()),
            ]),
        );

        let missed = self.missed.then(|| {
            html! {
                <span class={classes!(class::FORM_HINT, class::INSET)} data-test="midi-monitor-missed">
                    {self.l10n.text("midi-monitor-missed")}
                </span>
            }
        });

        let body = if shown.is_empty() {
            let empty = match self.only {
                Some(_) => "midi-monitor-empty",
                None => "midi-monitor-empty-all",
            };

            html! {
                <p class={class::EMPTY_PAGE} data-test="midi-monitor-empty">
                    {self.l10n.text(empty)}
                </p>
            }
        } else {
            shown
                .into_iter()
                .map(|event| self.line(ctx, event, named))
                .collect()
        };

        html! {
            <div class={classes!(stack(Gap::Tight), class::MIDI_MONITOR_PAGE)}>
                {self.command_bar(ctx, !speaking.is_empty())}

                if let Some(only) = self.only {
                    <FilterBar
                        label={self.l10n.text("midi-filtered")}
                        test="midi-monitor-filter"
                        label_test="midi-monitor-filter-text"
                        clear_test="midi-monitor-filter-clear"
                        onclear={link.callback(|()| Msg::Only(None))}
                    >
                        {chip(
                            self.narrowed_name(only),
                            self.style(only),
                            "midi-monitor-filter-chip",
                        )}
                    </FilterBar>
                }

                {self.device_list(ctx)}

                <div class={class::MIDI_SOURCES} data-test="midi-sources">
                    {sources}
                </div>

                <div class={class::MIDI_MONITOR_STATUS}>
                    <span class={classes!(class::FORM_HINT, class::INSET)} data-test="midi-monitor-count">{count}</span>
                    {missed}
                </div>

                <div
                    ref={self.list.clone()}
                    class={class::MIDI_LOG}
                    data-test="midi-log"
                    onscroll={link.callback(|_: Event| Msg::Scrolled)}
                >
                    {body}
                </div>

                if let Some((controller, at)) = self.controller_menu {
                    <ControllerMenu
                        {controller}
                        {at}
                        on_close={link.callback(|()| Msg::ControllerMenu(None))} />
                }
            </div>
        }
    }
}

impl MidiMonitor {
    /// **The bar above the traffic.** Two menus of what this window can be
    /// asked to do, and beside them the two switches that keep a button as
    /// well as a row: raw because it rewrites what every line says, and follow
    /// because the window turns it off by itself the moment somebody scrolls
    /// off the bottom of the log. A state that changes without being asked has
    /// to be readable without opening anything. Logging keeps no button: it
    /// records to the desk, off screen, and changes nothing here.
    fn command_bar(&self, ctx: &Context<Self>, speaks: bool) -> Html {
        let link = ctx.link();

        let items = vec![
            RelatedItem {
                test: "midi-monitor-log",
                icon: "document-text",
                tooltip: self.l10n.text("midi-monitor-log-hint").into(),
                label: Some(self.l10n.text("midi-monitor-log").into()),
                opens: true,
                node_ref: self.log_anchor.clone(),
                onpress: link.callback(|_: MouseEvent| Msg::LogMenu(true)),
                ..Default::default()
            },
            RelatedItem {
                test: "midi-monitor-view",
                icon: "eye",
                tooltip: self.l10n.text("midi-monitor-view-hint").into(),
                label: Some(self.l10n.text("midi-monitor-view").into()),
                opens: true,
                node_ref: self.view_anchor.clone(),
                onpress: link.callback(|_: MouseEvent| Msg::ViewMenu(true)),
                ..Default::default()
            },
            RelatedItem {
                test: "midi-monitor-raw",
                icon: "hashtag",
                tooltip: self.l10n.text("midi-monitor-raw-hint").into(),
                label: Some(self.l10n.text("midi-monitor-raw").into()),
                pressed: Some(self.raw),
                disabled: !speaks,
                onpress: link.callback(|_: MouseEvent| Msg::ToggleRaw),
                ..Default::default()
            },
            RelatedItem {
                test: "midi-monitor-follow",
                icon: "viewfinder-circle",
                tooltip: self.l10n.text("midi-monitor-follow-hint").into(),
                label: Some(self.l10n.text("midi-monitor-follow").into()),
                pressed: Some(self.follow),
                onpress: link.callback({
                    let follow = self.follow;
                    move |_: MouseEvent| Msg::SetFollow(!follow)
                }),
                ..Default::default()
            },
        ];

        html! {
            <>
                <RelatedToolbar
                    label={self.l10n.text("midi-monitor-menus-label")}
                    host={ctx.props().menus.clone()}
                    {items}
                />
                {self.log_menu(ctx)}
                {self.view_menu(ctx, speaks)}
            </>
        }
    }

    /// **What can be done to the log itself**: throwing away what the desk is
    /// holding, and whether it records what arrives at all. Clearing is left
    /// standing and dimmed over an empty log rather than left out, so the menu
    /// is the same shape whether or not anything has been heard.
    fn log_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.log_menu {
            return Html::default();
        }

        let link = ctx.link();

        html! {
            <ContextMenu
                icon="document-text"
                prompt={self.l10n.text("midi-monitor-log")}
                anchor={self.log_anchor.clone()}
                on_close={link.callback(|()| Msg::LogMenu(false))}
            >
                {MenuRow::new(
                    "midi-monitor-clear",
                    "trash",
                    self.l10n.text("midi-monitor-clear-hint"),
                    self.l10n.text("midi-monitor-clear"),
                    link.batch_callback(|_: MouseEvent| {
                        vec![Msg::LogMenu(false), Msg::Clear]
                    }),
                )
                .danger()
                .disabled(self.events.is_empty())
                .render()}
                {MenuRow::new(
                    "midi-monitor-logging",
                    "pencil",
                    self.l10n.text("midi-monitor-logging-hint"),
                    self.l10n.text("midi-monitor-logging"),
                    link.batch_callback(|_: MouseEvent| {
                        vec![Msg::LogMenu(false), Msg::ToggleLogging]
                    }),
                )
                .toggle(self.logging())
                .render()}
            </ContextMenu>
        }
    }

    /// **How the traffic is read.** Both rows stand a button in the bar as
    /// well; this is where they are found by name rather than by glyph.
    fn view_menu(&self, ctx: &Context<Self>, speaks: bool) -> Html {
        if !self.view_menu {
            return Html::default();
        }

        let link = ctx.link();

        html! {
            <ContextMenu
                icon="eye"
                prompt={self.l10n.text("midi-monitor-view")}
                anchor={self.view_anchor.clone()}
                on_close={link.callback(|()| Msg::ViewMenu(false))}
            >
                {MenuRow::new(
                    "midi-monitor-view-raw",
                    "hashtag",
                    self.l10n.text("midi-monitor-raw-hint"),
                    self.l10n.text("midi-monitor-raw"),
                    link.batch_callback(|_: MouseEvent| {
                        vec![Msg::ViewMenu(false), Msg::ToggleRaw]
                    }),
                )
                .toggle(self.raw)
                .disabled(!speaks)
                .render()}
                {MenuRow::new(
                    "midi-monitor-view-follow",
                    "viewfinder-circle",
                    self.l10n.text("midi-monitor-follow-hint"),
                    self.l10n.text("midi-monitor-follow"),
                    link.batch_callback({
                        let follow = self.follow;
                        move |_: MouseEvent| {
                            vec![Msg::ViewMenu(false), Msg::SetFollow(!follow)]
                        }
                    }),
                )
                .toggle(self.follow)
                .render()}
            </ContextMenu>
        }
    }

    /// Take what the server answered with.
    fn take(&mut self, response: api::MidiMonitorResponse) -> bool {
        let reset = self.events.begin_response(response.next, &mut self.after);
        if reset {
            self.missed = false;
        }

        let mut moved = reset || response.missed != self.missed;
        self.missed = response.missed;

        if self.now != response.now {
            let lit = |at: u64| {
                self.sources
                    .iter()
                    .flat_map(|source| source.state.iter())
                    .any(|state| at.saturating_sub(state.at) <= MOVING_MS)
            };

            let watching = lit(response.now) || lit(self.now);

            self.now = response.now;
            moved |= watching;
        }

        if self.sources != response.sources {
            self.sources = response.sources;
            moved = true;
        }

        moved |= self
            .events
            .take(&mut self.after, response.next, response.events);

        if moved && self.follow {
            self.scroll = true;
        }

        moved
    }

    /// One source: what it is called, what it has sent, and where every control
    /// it has touched is now. Its clear wears the app's discard glyph rather
    /// than the backspace the filter bar keeps: the filter's press only widens
    /// this window again, while this one asks the server to forget where the
    /// device's controls were, and the two stand a few squares apart.
    fn source(
        &self,
        ctx: &Context<Self>,
        source: &api::MidiSource,
        now: u64,
        named: &[api::ControllerId],
    ) -> Html {
        let device = source.subject;
        let only = self.only == Some(device);

        let named = device.controller().is_some_and(|id| named.contains(&id));

        let onclick = ctx.link().callback(move |_: MouseEvent| {
            Msg::Only(match only {
                true => None,
                false => Some(device),
            })
        });

        let controls = if source.state.is_empty() {
            html! {
                <span class={class::EMPTY_NOTE} data-test="midi-source-quiet">
                    {self.l10n.text("midi-monitor-no-controls")}
                </span>
            }
        } else {
            source
                .state
                .iter()
                .map(|state| self.control(state, now, named))
                .collect()
        };

        let style = self.style(device);

        html! {
            <div
                class={classes!(stack(Gap::Tight), class::MIDI_SOURCE)}
                data-test="midi-source"
                oncontextmenu={device.controller().map(|id| {
                    ctx.link().callback(move |e: MouseEvent| {
                        e.prevent_default();
                        e.stop_propagation();

                        Msg::ControllerMenu(Some((
                            id,
                            (f64::from(e.client_x()), f64::from(e.client_y())),
                        )))
                    })
                })}
                data-subject={subject_key(device)}
                key={subject_key(device)}
            >
                <div class={ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes()}>
                    <Toggle
                        class={classes!(class::MIDI_SOURCE_HEAD, class::FILL, only.then_some(class::ACTIVE))}
                        test="midi-source-only"
                        pressed={only}
                        style={style.port_style()}
                        title={self.l10n.text("midi-monitor-only-hint")}
                        {onclick}
                    >
                        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::FILL)}>
                            if let Some(id) = device.controller() {
                                <controllers::ControllerName
                                    controller={id}
                                    class={classes!(class::MIDI_SOURCE_NAME, class::FILL)}
                                />
                            } else {
                                <span class={classes!(class::MIDI_SOURCE_NAME, class::FILL)}>{self.label(device)}</span>
                            }
                            <span class={class::MIDI_SOURCE_COUNT}>
                                {self.l10n.msg(
                                    "midi-monitor-source-count",
                                    &args([("count", source.count.to_string())]),
                                )}
                            </span>
                        </div>
                    </Toggle>

                    if let api::MidiSubject::Controller { id } = device {
                        <controllers::ControllerMeters controller={id} />
                    }

                    <sockel::Button
                        icon={html! { <icon name="trash" /> }}
                        testid="midi-source-clear"
                        title={self.l10n.text("midi-monitor-clear-state-hint")}
                        onclick={ctx.link().callback(move |_: MouseEvent| {
                            Msg::ClearState(device)
                        })}
                    />
                </div>

                <div class={classes!(stack(Gap::Tight), class::MIDI_CONTROLS)}>{controls}</div>
            </div>
        }
    }

    /// Every control port on the desk, and what each of them is doing.
    fn device_list(&self, ctx: &Context<Self>) -> Html {
        let ports = self
            .global
            .ports()
            .borrow()
            .values()
            .filter(|port| {
                port.direction == api::Direction::Input
                    && (controllers::is_connected(&self.global, port.id)
                        || self.watched(api::MidiWatchTarget::Port { id: port.id }))
            })
            .map(|port| (port.id, port.name.clone()))
            .collect::<Vec<_>>();

        let offers = midi_devices::offers_of(&self.global);

        let named = ports
            .iter()
            .map(|(id, name)| {
                let id = *id;

                let rules = self
                    .global
                    .graph_links()
                    .borrow()
                    .values()
                    .filter(|link| link.port == id && link.enabled)
                    .map(|link| link.rule.clone())
                    .collect::<Vec<_>>();

                let heard = self
                    .sources
                    .iter()
                    .any(|source| source.state.iter().any(|state| state.port == id));

                let (state, hint) = if rules.is_empty() {
                    ("linked", "midi-devices-linked")
                } else if !rules
                    .iter()
                    .any(|rule| offers.iter().any(|o| o.matched(rule)))
                {
                    ("unplugged", "midi-devices-unplugged")
                } else if heard {
                    ("listening", "midi-devices-listening")
                } else {
                    ("silent", "midi-devices-listening")
                };

                let watched = self.watched(api::MidiWatchTarget::Port { id });

                let detach = watched.then(|| {
                    html! {
                        <sockel::Button
                            icon={html! { <icon name="x-mark" /> }}
                            testid="midi-devices-detach"
                            data={vec![("data-port", AttrValue::from(id.to_string()))]}
                            title={self.l10n.text("midi-devices-detach-hint")}
                            onclick={ctx.link().callback(move |_: MouseEvent| {
                                Msg::Detach(api::MidiWatchTarget::Port { id })
                            })}
                        />
                    }
                });

                let owner = controllers::owner(&self.global, id).map(|(held, _)| held);

                let menu = owner.map(|controller| {
                    ctx.link().callback(move |e: MouseEvent| {
                        e.prevent_default();
                        e.stop_propagation();

                        Msg::ControllerMenu(Some((
                            controller,
                            (f64::from(e.client_x()), f64::from(e.client_y())),
                        )))
                    })
                });

                let label = match owner {
                    Some(controller) => {
                        let subject = api::MidiSubject::Controller { id: controller };
                        let only = self.only == Some(subject);

                        html! {
                            <controllers::ControllerName
                                {controller}
                                class={class::FORM_LABEL}
                                test="midi-devices-only"
                                active={only}
                                title={self.l10n.text("midi-monitor-only-hint")}
                                onclick={ctx.link().callback(move |_: MouseEvent| {
                                    Msg::Only((!only).then_some(subject))
                                })}
                            />
                        }
                    }
                    None => html! { <span class={class::FORM_LABEL}>{name.clone()}</span> },
                };

                html! {
                    <div
                        class={class::FORM_FIELD}
                        data-test="midi-devices-row"
                        data-state={state}
                        data-held={match watched {
                            true => "watch",
                            false => "controller",
                        }}
                        data-controller={owner.map(|c| AttrValue::from(c.to_string()))}
                        oncontextmenu={menu}
                        title={owner.map(|_| self.l10n.text("controller-menu-open"))}
                        key={id.to_string()}
                    >
                        {label}
                        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::FORM_VALUE)}>
                            <span class={classes!(class::FORM_HINT, class::FILL)}>{self.l10n.text(hint)}</span>
                            {detach}
                        </div>
                    </div>
                }
            })
            .collect::<Html>();

        let buses = self
            .global
            .buses()
            .borrow()
            .values()
            .filter(|bus| self.watched(api::MidiWatchTarget::Bus { id: bus.id }))
            .map(|bus| (bus.id, bus.name.clone()))
            .collect::<Vec<_>>();

        let merged = buses
            .iter()
            .map(|(id, name)| {
                let id = *id;
                let subject = api::MidiSubject::Bus { id };

                let heard = self.sources.iter().any(|source| source.subject == subject);

                html! {
                    <div
                        class={class::FORM_FIELD}
                        data-test="midi-devices-row"
                        data-state={match heard {
                            true => "listening",
                            false => "silent",
                        }}
                        data-held="watch"
                        key={subject_key(subject)}
                    >
                        <span class={class::FORM_LABEL}>{name.clone()}</span>
                        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::FORM_VALUE)}>
                            <span class={classes!(class::FORM_HINT, class::FILL)}>
                                {self.l10n.text("midi-devices-listening")}
                            </span>
                            <sockel::Button
                                icon={html! { <icon name="x-mark" /> }}
                                testid="midi-devices-detach"
                                data={vec![("data-bus", AttrValue::from(id.to_string()))]}
                                title={self.l10n.text("midi-devices-detach-hint")}
                                onclick={ctx.link().callback(move |_: MouseEvent| {
                                    Msg::Detach(api::MidiWatchTarget::Bus { id })
                                })}
                            />
                        </div>
                    </div>
                }
            })
            .collect::<Html>();

        let empty = ports.is_empty() && buses.is_empty();

        html! {
        <div class={class::INSET} data-test="midi-devices">
            <div class={ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes()}>
                <h3 class={classes!(class::FORM_HEADING, class::FILL)}>{self.l10n.text("midi-devices-title")}</h3>

            </div>

            if empty {
                <p class={class::EMPTY_NOTE} data-test="midi-devices-none">
                    {self.l10n.text("midi-devices-none")}
                </p>
            } else {
                {named}
                {merged}
            }
        </div>
            }
    }

    /// One control of one source, as it stands.
    fn control(&self, state: &api::MidiState, now: u64, named: bool) -> Html {
        let control = state.control;

        let mcu = named
            .then(|| api::McuControl::of_control(control))
            .flatten();

        let moving = now.saturating_sub(state.at) <= MOVING_MS;

        html! {
            <div
                class={class::MIDI_CONTROL}
                data-test="midi-monitor-control"
                data-kind={control.kind.key()}
                data-mcu={mcu.map(|mcu| AttrValue::from(mcu.to_string()))}
                data-held={state.held.to_string()}
                data-moving={moving.to_string()}
                key={format!("{}:{}:{}", control.channel, control.kind.key(), control.number)}
            >
                <span class={class::MIDI_CONTROL_NAME}>{self.name_of(control, mcu)}</span>
                <span class={class::MIDI_CONTROL_VALUE}>{value_of(state, mcu)}</span>

                <span class={class::MIDI_CONTROL_BAR} aria-hidden="true">
                    <span class={class::MIDI_CONTROL_FILL} style={fill_of(state)} />
                </span>
            </div>
        }
    }

    /// What one control is called, in whichever vocabulary it was read in.
    fn name_of(&self, control: api::MidiControl, mcu: Option<api::McuControl>) -> String {
        match mcu {
            Some(mcu) => mcu::name(&self.l10n, mcu),
            None => self.names(control),
        }
    }

    /// Which controllers on this desk are read as Mackie Control.
    fn mcu_sources(&self) -> Vec<api::ControllerId> {
        controllers::controllers(&self.global)
            .into_iter()
            .filter(|(_, held)| held.protocol == api::MidiProtocol::Mcu)
            .map(|(id, _)| id)
            .collect()
    }

    /// What one control is called: the channel a person's manual counts from
    /// one, then the kind and its number.
    fn names(&self, control: api::MidiControl) -> String {
        let key = match control.kind {
            api::MidiControlKind::Note => "midi-control-note",
            api::MidiControlKind::Controller => "midi-control-controller",
            api::MidiControlKind::Aftertouch => "midi-control-aftertouch",
            api::MidiControlKind::Pressure => "midi-control-pressure",
            api::MidiControlKind::Bend => "midi-control-bend",
            api::MidiControlKind::Program => "midi-control-program",
        };

        self.l10n.msg(
            key,
            &args([
                ("channel", (control.channel + 1).to_string()),
                ("number", control.number.to_string()),
            ]),
        )
    }

    /// One message, as it arrived.
    /// Whether the desk is writing down what crosses its control ports. Absent
    /// means yes, which is what every desk did before the switch existed.
    fn logging(&self) -> bool {
        self.global
            .configs()
            .borrow()
            .get(&api::ConfigKey::field(api::ConfigField::MidiLog))
            .and_then(|value| value.as_bool())
            .unwrap_or(true)
    }

    fn line(
        &self,
        ctx: &Context<Self>,
        event: &api::MidiEvent,
        named: &[api::ControllerId],
    ) -> Html {
        let mcu = event
            .subject
            .controller()
            .filter(|id| named.contains(id))
            .and_then(|_| api::McuControl::decode(&event.data));

        let message = api::MidiMessage::read(&event.data);

        let said = match (mcu, message) {
            (Some((control, value)), _) => {
                format!("{} = {}", mcu::name(&self.l10n, control), value)
            }
            (None, api::MidiMessage::Voice { control, value, .. }) => {
                let name = self.names(control);
                let shown = match control.kind {
                    api::MidiControlKind::Bend => value - api::BEND_CENTRE,
                    _ => value,
                };

                format!("{name} = {shown}")
            }
            (None, api::MidiMessage::System { status }) => self.l10n.msg(
                "midi-monitor-system",
                &args([("status", format!("{status:02x}"))]),
            ),
            (None, api::MidiMessage::Unknown) => {
                self.l10n.text("midi-monitor-unreadable").to_string()
            }
        };

        let ear = self
            .ear(event.port)
            .filter(|ear| *ear != self.label(event.subject));

        html! {
            <div
                class={class::MIDI_LINE}
                data-test="midi-line"
                data-device={subject_key(event.subject)}
                data-mcu={mcu.map(|(control, _)| AttrValue::from(control.to_string()))}
                key={event.seq.to_string()}
            >
                <span class={class::MIDI_AT}>{clock(event.at)}</span>
                {self.device(ctx, event.subject)}
                <span class={class::MIDI_EAR} data-test="midi-ear">
                    {ear.unwrap_or_default()}
                </span>
                <span class={class::MIDI_SAID}>{said}</span>
                <div class={ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes()} data-test="midi-answered">
                    { for self.answered(event).into_iter().map(|(id, mapping)| {
                        let off = !mapping.enabled;

                        html! {
                            <button
                                type="button"
                                class={classes!(class::MIDI_ANSWER, off.then_some(class::OFF))}
                                data-test="midi-answer"
                                data-mapping={id.to_string()}
                                data-enabled={mapping.enabled.to_string()}
                                title={self.l10n.text(match off {
                                    true => "midi-answered-off-hint",
                                    false => "midi-answered-hint",
                                })}
                                onclick={ctx.link().callback(move |e: MouseEvent| {
                                    e.stop_propagation();
                                    Msg::ShowMapping(id)
                                })}
                            >
                                <icon name="link" class={class::MIDI_ANSWER_GLYPH} aria-hidden="true" />
                                <span>{self.control_name(mapping.control)}</span>
                            </button>
                        }
                    }) }
                </div>
                <span class={class::MIDI_BYTES}>{bytes(event)}</span>
            </div>
        }
    }

    /// What the control a mapping drives is called, in the words every other
    /// window uses for it.
    fn control_name(&self, address: api::ControlAddress) -> AttrValue {
        let Some(reading) =
            crate::components::ControlAddressExt::read(address, &self.global, &self.l10n)
        else {
            return AttrValue::from(address.to_string());
        };

        crate::components::midi_mapping_config::control_name(
            &self.global,
            address,
            &reading,
            &self.l10n,
        )
    }

    /// **Which mappings answered one message**, if any did.
    fn answered(&self, event: &api::MidiEvent) -> Vec<(api::MidiBindingId, api::MidiMapping)> {
        let Some(controller) = event.subject.controller() else {
            return Vec::new();
        };

        midi_mappings::mappings(&self.global)
            .into_iter()
            .filter(|(_, mapping)| mapping.controller == controller)
            .filter(|(_, mapping)| mapping.trigger.matches(&event.data).is_some())
            .collect()
    }

    /// **The controller a line belongs to: its name, its colour, and the way in
    /// to it.**
    fn device(&self, ctx: &Context<Self>, subject: api::MidiSubject) -> Html {
        let Some(id) = subject.controller() else {
            return html! { <span class={class::MIDI_DEVICE}>{self.label(subject)}</span> };
        };

        let only = self.only == Some(subject);

        html! {
            <Toggle
                class={classes!(class::MIDI_DEVICE, class::MIDI_DEVICE_OPEN, only.then_some(class::ACTIVE))}
                test="midi-device"
                controller={id.to_string()}
                pressed={only}
                title={self.l10n.text("midi-monitor-only-hint")}
                onclick={ctx.link().callback(move |_: MouseEvent| {
                    Msg::Only(match only {
                        true => None,
                        false => Some(subject),
                    })
                })}
                oncontextmenu={ctx.link().callback(move |e: MouseEvent| {
                    e.prevent_default();
                    e.stop_propagation();

                    Msg::ControllerMenu(Some((
                        id,
                        (f64::from(e.client_x()), f64::from(e.client_y())),
                    )))
                })}
            >
                <controllers::ControllerName controller={id} />
            </Toggle>
        }
    }

    /// The colours one source is drawn with, which are the port's or the
    /// controller's own rather than this window's.
    fn style(&self, subject: api::MidiSubject) -> api::Style {
        match subject {
            api::MidiSubject::Controller { id } => controllers::held(&self.global, id)
                .map(|held| held.style())
                .unwrap_or_default(),
            api::MidiSubject::Port { id } => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|port| port.style)
                .unwrap_or_default(),
            api::MidiSubject::Bus { id } => self
                .global
                .buses()
                .borrow()
                .get(&id)
                .map(|bus| bus.style)
                .unwrap_or_default(),
        }
    }

    /// Whether the desk still has this subject on it, which is a different
    /// question from whether it has ever been heard from.
    fn on_desk(&self, subject: api::MidiSubject) -> bool {
        match subject {
            api::MidiSubject::Controller { id } => controllers::held(&self.global, id).is_some(),
            api::MidiSubject::Port { id } => self.global.ports().borrow().get(&id).is_some(),
            api::MidiSubject::Bus { id } => self.global.buses().borrow().get(&id).is_some(),
        }
    }

    /// **What the filter bar calls the one subject this window is narrowed
    /// to.** A controller that has been taken off the desk since the narrowing
    /// was made is said in words: its identifier is what the bar would
    /// otherwise be left holding, and that names nothing anybody can act on.
    fn narrowed_name(&self, subject: api::MidiSubject) -> AttrValue {
        if let Some(id) = subject.controller()
            && controllers::held(&self.global, id).is_none()
        {
            return self.l10n.text("midi-group-gone").into();
        }

        AttrValue::from(self.label(subject))
    }

    /// What to call one controller on a log line.
    fn label(&self, subject: api::MidiSubject) -> String {
        if let api::MidiSubject::Controller { id } = subject
            && let Some(held) = controllers::held(&self.global, id)
        {
            return controllers::label(id, &held);
        }

        if let api::MidiSubject::Port { id } = subject
            && let Some(name) = self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|p| p.name.clone())
            && !name.is_empty()
        {
            return name;
        }

        if let api::MidiSubject::Bus { id } = subject
            && let Some(name) = self
                .global
                .buses()
                .borrow()
                .get(&id)
                .map(|bus| bus.name.clone())
            && !name.is_empty()
        {
            return name;
        }

        self.sources
            .iter()
            .find(|source| source.subject == subject)
            .map(|source| source.label.clone())
            .unwrap_or_else(|| subject_key(subject))
    }

    /// Whether this window has been asked to listen to one channel; see
    /// [`api::MidiWatch`].
    fn watched(&self, target: api::MidiWatchTarget) -> bool {
        self.global
            .configs()
            .borrow()
            .get(&api::MidiWatch::key(target))
            .and_then(api::MidiWatch::decode)
            .is_some()
    }

    /// What to call the port one line came in on, or nothing where it came over
    /// a link and has none.
    fn ear(&self, port: api::PortId) -> Option<String> {
        if port.is_empty() {
            return None;
        }

        Some(
            self.global
                .ports()
                .borrow()
                .get(&port)
                .map(|port| port.name.clone())
                .unwrap_or_else(|| port.to_string()),
        )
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

/// What one control reads as.
fn value_of(state: &api::MidiState, mcu: Option<api::McuControl>) -> String {
    if mcu.is_some() {
        return state.value.to_string();
    }

    match state.control.kind {
        api::MidiControlKind::Bend => {
            let value = state.value - api::BEND_CENTRE;
            format!("{value:+}")
        }
        _ => state.value.to_string(),
    }
}

/// How far along the bar the value sits, as the style that draws it.
fn fill_of(state: &api::MidiState) -> String {
    let full = match state.control.kind {
        api::MidiControlKind::Bend => f64::from(api::BEND_CENTRE * 2 - 1),
        _ => 127.0,
    };

    let at = (f64::from(state.value) / full).clamp(0.0, 1.0) * 100.0;
    format!("width: {at:.1}%")
}

/// The message as it arrived, and how much of it there was.
fn bytes(event: &api::MidiEvent) -> String {
    let mut out = String::new();

    for (index, byte) in event.data.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }

        out.push_str(&format!("{byte:02x}"));
    }

    if event.len as usize > event.data.len() {
        out.push_str(&format!(" …{}", event.len));
    }

    out
}

/// When a message arrived, in the reader's own zone.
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

#[cfg(test)]
mod tests {
    use super::{History, KEEP_EVENTS, narrowing_holds};
    use crate::state::Change;
    use api::{
        BusId, ControllerId, MidiEvent, MidiMonitorResponse, MidiSource, MidiSubject, PortId,
    };

    fn event(seq: u64, bus: bool) -> MidiEvent {
        MidiEvent {
            seq,
            at: seq,
            subject: if bus {
                MidiSubject::Bus { id: BusId::new(1) }
            } else {
                MidiSubject::Port { id: PortId::new(1) }
            },
            port: if bus { PortId::EMPTY } else { PortId::new(1) },
            data: vec![0xf8],
            len: 1,
        }
    }

    /// **A window narrowed to something the desk has never heard of lets go of
    /// the narrowing**, which is the state a stored layout can put it in: a
    /// filter bar naming nothing over a log that can never fill, with no sign
    /// of why. What must not happen is letting go of a live one, so the two
    /// ways a narrowing earns its keep are pinned beside it - the thing is on
    /// the desk though it has never spoken, or it has spoken though it is gone.
    #[test]
    fn a_narrowing_the_desk_cannot_fill_is_let_go_of_once_state_has_landed() {
        let gone = MidiSubject::Controller {
            id: ControllerId::new(0x33),
        };
        let quiet = MidiSubject::Port { id: PortId::new(1) };
        let heard = MidiSubject::Bus { id: BusId::new(1) };

        let source = |subject| MidiSource {
            subject,
            label: String::new(),
            count: 1,
            at: 0,
            state: Vec::new(),
        };

        let sources = [source(heard)];
        let on_desk = |subject| subject == quiet;

        assert!(
            narrowing_holds(true, quiet, on_desk, &sources),
            "a device that has never spoken is still a device"
        );

        assert!(
            narrowing_holds(true, heard, on_desk, &sources),
            "what a removed channel already said is still worth showing"
        );

        assert!(
            !narrowing_holds(true, gone, on_desk, &sources),
            "a narrowing to something neither on the desk nor in the log holds nothing"
        );
    }

    /// **An unstated model is never evidence that a thing is gone.**
    ///
    /// The two ways this window can be looking at an empty model that is about
    /// to fill: the opening burst, which arrives after the window does, and a
    /// reconnect, which empties every table and refills it from a fresh burst
    /// while the window stays up and goes on polling. Both read the same here,
    /// because both are the server not having said yet - and neither is an
    /// elapsed time, which is why nothing about how long a poll took appears
    /// in this rule. The desk in this test *has* the narrowed device; a rule
    /// that trusted an unstated model would drop a live narrowing.
    #[test]
    fn an_unstated_model_holds_every_narrowing_through_a_reconnect() {
        let device = MidiSubject::Controller {
            id: ControllerId::new(0x33),
        };

        let empty = |_| false;

        assert!(
            narrowing_holds(false, device, empty, &[]),
            "the opening burst has not landed, so an empty desk says nothing"
        );

        assert!(
            narrowing_holds(true, device, |subject| subject == device, &[]),
            "and once it has, the device is there"
        );

        // A reconnect: Global::stated goes back to false with the tables it
        // cleared, so the window is back in the first case rather than the
        // second and holds what it was narrowed to.
        assert!(
            narrowing_holds(false, device, empty, &[]),
            "a reconnect empties the model, and an emptied model is not a removal"
        );

        assert!(
            narrowing_holds(true, device, |subject| subject == device, &[]),
            "the fresh burst puts the device back and the narrowing was never lost"
        );
    }

    #[test]
    fn independent_window_histories_remain_bounded_and_chronological() {
        let mut history = History::default();
        history.push(event(1, false));
        for seq in 2..KEEP_EVENTS as u64 + 4 {
            history.push(event(seq, true));
        }
        assert_eq!(history.len(), KEEP_EVENTS + 1);
        assert_eq!(history.shown(None)[0].seq, 1);
        for seq in KEEP_EVENTS as u64 + 4..KEEP_EVENTS as u64 * 2 + 4 {
            history.push(event(seq, false));
        }
        assert_eq!(history.len(), KEEP_EVENTS * 2);
        let shown = history.shown(None);
        assert!(shown.windows(2).all(|pair| pair[0].seq < pair[1].seq));
        assert_eq!(
            history
                .shown(Some(MidiSubject::Bus { id: BusId::new(1) }))
                .len(),
            KEEP_EVENTS
        );
        history.retain(|event| !matches!(event.subject, MidiSubject::Bus { .. }));
        assert_eq!(history.len(), KEEP_EVENTS);
        assert!(
            history
                .shown(None)
                .iter()
                .all(|event| event.port == PortId::new(1))
        );
        history.clear();
        assert!(history.is_empty());
    }

    #[test]
    fn polling_advances_past_retired_holes_without_duplicating_lines() {
        let mut history = History::default();
        let mut after = 0;
        assert!(history.take(&mut after, 4, vec![event(1, false), event(3, true)]));
        assert_eq!(after, 3);
        assert!(!history.take(&mut after, 5, Vec::new()));
        assert_eq!(after, 4);
        assert!(history.take(&mut after, 6, vec![event(3, true), event(5, false)]));
        assert_eq!(history.len(), 3);
        assert_eq!(after, 5);
        history.clear();
        let next = 6u64;
        after = next.saturating_sub(1);
        assert!(history.take(&mut after, 7, vec![event(6, true)]));
        assert_eq!(
            history.shown(None)[0].seq,
            6,
            "clear must not skip the first new line"
        );
    }

    #[test]
    fn a_delayed_response_cannot_restore_a_retired_bus_or_skip_device_replay() {
        let mut history = History::default();
        history.push(event(1, false));
        history.push(event(2, true));
        let source = |bus| MidiSource {
            subject: event(0, bus).subject,
            label: String::new(),
            count: 1,
            at: 0,
            state: Vec::new(),
        };
        let mut sources = vec![source(false), source(true)];
        let mut after = 2;
        let request = history.request().expect("initial poll");
        let requested = request.1;
        let delayed = MidiMonitorResponse {
            events: vec![event(3, false), event(4, true)],
            sources: sources.clone(),
            next: 5,
            ..Default::default()
        };
        history.buses_changed(Change::All, |_| false, &mut sources);
        assert_eq!(
            history.epoch, requested,
            "initial bulk state is not deletion"
        );
        history.buses_changed(Change::One(BusId::new(1)), |_| true, &mut sources);
        assert_eq!(history.epoch, requested, "a live row is not deletion");
        history.buses_changed(Change::One(BusId::new(1)), |_| false, &mut sources);
        assert_eq!(history.len(), 1);
        assert_eq!(sources, [source(false)]);
        assert!(history.finish(request), "stale owner releases its own slot");
        assert!(history.admit(requested, delayed).is_none());
        assert_eq!(
            after, 2,
            "rejection must not consume the unseen device line"
        );
        let retry = history.request().expect("rejected response can repoll");
        assert!(history.finish(retry));
        let replay = history
            .admit(
                retry.1,
                MidiMonitorResponse {
                    events: vec![event(3, false)],
                    sources: vec![source(false)],
                    next: 5,
                    ..Default::default()
                },
            )
            .expect("fresh response");
        assert!(
            !replay.missed,
            "intentional retirement creates no gap warning"
        );
        sources = replay.sources;
        history.take(&mut after, replay.next, replay.events);
        assert_eq!(
            history
                .shown(None)
                .iter()
                .map(|event| event.seq)
                .collect::<Vec<_>>(),
            [1, 3]
        );
        assert_eq!(sources, [source(false)]);
        assert_eq!(after, 4, "the retired bus's hole is acknowledged");
        let before_clear = history.epoch;
        history.clear();
        assert!(
            history
                .admit(before_clear, MidiMonitorResponse::default())
                .is_none()
        );
        assert!(history.is_empty());
    }

    #[test]
    fn reconnect_replaces_offline_retirements_without_releasing_a_newer_poll() {
        let mut history = History::default();
        let mut after = 0;
        history.take(&mut after, 3, vec![event(1, false), event(2, true)]);
        let old = history.request().expect("poll before disconnect");
        history.reconnect();
        assert_eq!(history.request_after(after), 0);
        assert_eq!(history.len(), 2, "retain display until snapshot admission");
        let fresh = history.request().expect("replacement poll");

        // An old callback arriving while the replacement is outstanding must
        // not unlock it, allowing a second same-epoch snapshot to race it.
        assert!(!history.finish(old));
        assert!(history.request().is_none());
        assert_eq!(history.pending, Some(fresh));

        let response = MidiMonitorResponse {
            events: vec![event(1, false), event(3, false), event(4, false)],
            sources: vec![MidiSource {
                subject: event(0, false).subject,
                label: String::new(),
                count: 3,
                at: 4,
                state: Vec::new(),
            }],
            next: 5,
            ..Default::default()
        };
        assert!(
            response.next > after,
            "same server has kept receiving traffic"
        );
        assert!(history.finish(fresh));
        let response = history.admit(fresh.1, response).expect("fresh snapshot");
        assert!(!response.missed, "retirement is not an eviction");
        assert!(history.begin_response(response.next, &mut after));
        assert!(history.is_empty());
        history.take(&mut after, response.next, response.events);
        assert_eq!(
            history
                .shown(None)
                .iter()
                .map(|event| event.seq)
                .collect::<Vec<_>>(),
            [1, 3, 4],
            "older device history is replayed once, removed bus history is gone"
        );
        assert_eq!(response.sources.len(), 1);
        assert!(matches!(
            response.sources[0].subject,
            MidiSubject::Port { .. }
        ));
        assert_eq!(after, 4);
        assert_eq!(history.request_after(after), 4);

        let following = history.request().expect("incremental poll");
        assert!(!history.finish(old));
        assert!(!history.finish(fresh), "duplicate callback is not an owner");
        assert!(history.request().is_none());
        assert!(history.finish(following));
        assert!(!history.begin_response(6, &mut after));
        history.take(&mut after, 6, vec![event(5, false)]);
        assert_eq!(history.len(), 4);
        assert_eq!(after, 5);
    }
}
