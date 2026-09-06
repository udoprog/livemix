//! What the desk's controllers are actually sending.

use std::collections::VecDeque;

use wasm_bindgen::JsValue;
use web_sys::{Element, MouseEvent};
use yew::prelude::*;

use crate::Global;
use crate::components::midi_devices::{self};
use crate::components::{ControllerMenu, FilterBar, Toggle, chip, controllers, mcu, midi_mappings};
use crate::ctx::link_ctx;
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{OpenWindows, Ticker, WindowKind};
use api::ValueExt;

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

/// How close to the bottom still counts as being at the bottom, in pixels. The
/// log window's own, and for the reason stated there: a browser's scroll
/// arithmetic is fractional.
const AT_BOTTOM: f64 = 4.0;

/// How long after a message a control still reads as *moving*, in milliseconds.
const MOVING_MS: u64 = 400;

pub(crate) enum Msg {
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    Poll,
    Arrived(api::MidiMonitorResponse),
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
}

pub(crate) struct MidiMonitor {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    _connection: Listener<()>,
    _ports: Listener<Change<api::PortId>>,
    _graph: Listener<()>,
    _config: Listener<Change<api::ConfigKey>>,
    events: VecDeque<api::MidiEvent>,
    sources: Vec<api::MidiSource>,
    after: u64,
    missed: u64,
    now: u64,
    only: Option<api::MidiSubject>,
    follow: bool,
    raw: bool,
    controller_menu: Option<(api::ControllerId, (f64, f64))>,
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
            _graph,
            _config,
            events: VecDeque::new(),
            sources: Vec::new(),
            after: 0,
            missed: 0,
            now: 0,
            only: ctx.props().only,
            follow: true,
            raw: false,
            controller_menu: None,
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
                if !self.ticker.claim() {
                    return false;
                }

                self.global
                    .midi_monitor(self.after, ctx.link().callback(Msg::Arrived));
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

                self.after = response.next;
                self.missed = 0;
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

                self.global.set_config(
                    key,
                    api::Value::i64(i64::from(!logging)),
                    api::ConfigScope::Global,
                );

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

        let shown = self
            .events
            .iter()
            .filter(|event| self.only.is_none_or(|only| event.subject == only))
            .collect::<Vec<_>>();

        let count = self.l10n.msg(
            "midi-monitor-count",
            &args([
                ("shown", shown.len().to_string()),
                ("kept", self.events.len().to_string()),
            ]),
        );

        let missed = (self.missed > 0).then(|| {
            html! {
                <span class="form-hint" data-test="midi-monitor-missed">
                    {self.l10n.msg(
                        "midi-monitor-missed",
                        &args([("missed", self.missed.to_string())]),
                    )}
                </span>
            }
        });

        let body = if shown.is_empty() {
            let empty = match self.only {
                Some(_) => "midi-monitor-empty",
                None => "midi-monitor-empty-all",
            };

            html! {
                <p class="config-empty" data-test="midi-monitor-empty">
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
            <column class="midi-monitor-page">
                if let Some(only) = self.only {
                    <FilterBar
                        class="filter-bar"
                        label={self.l10n.text("midi-filtered")}
                        test="midi-monitor-filter"
                        clear_test="midi-monitor-filter-clear"
                        onclear={link.callback(|()| Msg::Only(None))}
                    >
                        if let Some(id) = only.controller() {
                            <controllers::ControllerName
                                controller={id}
                                test="midi-monitor-filter-chip"
                                fallback={self.l10n.text("midi-group-gone")}
                                oncontextmenu={link.callback(move |e: MouseEvent| {
                                    e.prevent_default();

                                    Msg::ControllerMenu(Some((
                                        id,
                                        (f64::from(e.client_x()), f64::from(e.client_y())),
                                    )))
                                })}
                            />
                        } else {
                            {chip(
                                self.label(only),
                                self.style(only),
                                "midi-monitor-filter-chip",
                            )}
                        }
                    </FilterBar>
                }

                {self.device_list(ctx)}

                <div class="midi-sources" data-test="midi-sources">
                    {sources}
                </div>

                <div class="midi-monitor-bar">
                    <span class="form-hint" data-test="midi-monitor-count">{count}</span>
                    {missed}

                    <Toggle
                        class="toggle-bar"
                        active={self.raw}
                        pressed={self.raw}
                        disabled={speaking.is_empty()}
                        test="midi-monitor-raw"
                        title={self.l10n.text("midi-monitor-raw-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::ToggleRaw)}
                    >
                        {self.l10n.text("midi-monitor-raw")}
                    </Toggle>

                    <Toggle
                        class="toggle-bar"
                        disabled={self.only.is_none()}
                        test="midi-monitor-all"
                        title={self.l10n.text("midi-monitor-all-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::Only(None))}
                    >
                        {self.l10n.text("midi-monitor-all")}
                    </Toggle>

                    <Toggle
                        class="toggle-bar"
                        disabled={self.events.is_empty()}
                        test="midi-monitor-clear"
                        title={self.l10n.text("midi-monitor-clear-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::Clear)}
                    >
                        {self.l10n.text("midi-monitor-clear")}
                    </Toggle>

                    <Toggle
                        class="toggle-bar"
                        active={self.logging()}
                        pressed={self.logging()}
                        test="midi-monitor-logging"
                        title={self.l10n.text("midi-monitor-logging-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::ToggleLogging)}
                    >
                        {self.l10n.text("midi-monitor-logging")}
                    </Toggle>

                    <Toggle
                        class="toggle-bar"
                        active={self.follow}
                        pressed={self.follow}
                        test="midi-monitor-follow"
                        title={self.l10n.text("midi-monitor-follow-hint")}
                        onclick={link.callback({
                            let follow = self.follow;
                            move |_: MouseEvent| Msg::SetFollow(!follow)
                        })}
                    >
                        <icon
                            name={if self.follow { "pause" } else { "play" }}
                            class="toggle-glyph"
                        />
                        <span>{self.l10n.text("midi-monitor-follow")}</span>
                    </Toggle>
                </div>

                <div
                    ref={self.list.clone()}
                    class="midi-log"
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
            </column>
        }
    }
}

impl MidiMonitor {
    /// Take what the server answered with.
    fn take(&mut self, response: api::MidiMonitorResponse) -> bool {
        if response.next < self.after {
            self.events.clear();
            self.after = 0;
            self.missed = 0;
        }

        let mut moved = response.missed != self.missed;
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

        for event in response.events {
            if event.seq <= self.after {
                continue;
            }

            self.after = event.seq;

            while self.events.len() >= KEEP_EVENTS {
                self.events.pop_front();
            }

            self.events.push_back(event);
            moved = true;
        }

        if moved && self.follow {
            self.scroll = true;
        }

        moved
    }

    /// One source: what it is called, what it has sent, and where every control
    /// it has touched is now.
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
                <span class="data-empty" data-test="midi-source-quiet">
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
            <column
                class="midi-source"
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
                <row class="center">
                    <Toggle
                        class={classes!("midi-source-head", "fill", only.then_some("active"))}
                        test="midi-source-only"
                        pressed={only}
                        style={style.port_style()}
                        title={self.l10n.text("midi-monitor-only-hint")}
                        {onclick}
                    >
                        if let Some(id) = device.controller() {
                            <controllers::ControllerName
                                controller={id}
                                class="midi-source-name"
                            />
                        } else {
                            <span class="midi-source-name">{self.label(device)}</span>
                        }
                        <span class="midi-source-count">
                            {self.l10n.msg(
                                "midi-monitor-source-count",
                                &args([("count", source.count.to_string())]),
                            )}
                        </span>
                    </Toggle>

                    if let api::MidiSubject::Controller { id } = device {
                        <controllers::ControllerMeters controller={id} />
                    }

                    <button
                        type="button"
                        class="btn"
                        data-test="midi-source-clear"
                        title={self.l10n.text("midi-monitor-clear-state-hint")}
                        onclick={ctx.link().callback(move |_: MouseEvent| {
                            Msg::ClearState(device)
                        })}
                    >
                        <icon name="backspace" />
                    </button>
                </row>

                <column class="midi-controls">{controls}</column>
            </column>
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
                        <button
                            type="button"
                            class="btn"
                            data-test="midi-devices-detach"
                            data-port={id.to_string()}
                            title={self.l10n.text("midi-devices-detach-hint")}
                            onclick={ctx.link().callback(move |_: MouseEvent| {
                                Msg::Detach(api::MidiWatchTarget::Port { id })
                            })}
                        >
                            <icon name="x-mark" />
                        </button>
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
                                class="form-label"
                                test="midi-devices-only"
                                active={only}
                                title={self.l10n.text("midi-monitor-only-hint")}
                                onclick={ctx.link().callback(move |_: MouseEvent| {
                                    Msg::Only((!only).then_some(subject))
                                })}
                            />
                        }
                    }
                    None => html! { <span class="form-label">{name.clone()}</span> },
                };

                html! {
                    <div
                        class="form-field"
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
                        <row class="form-value center">
                            <span class="form-hint fill">{self.l10n.text(hint)}</span>
                            {detach}
                        </row>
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
                        class="form-field"
                        data-test="midi-devices-row"
                        data-state={match heard {
                            true => "listening",
                            false => "silent",
                        }}
                        data-held="watch"
                        key={subject_key(subject)}
                    >
                        <span class="form-label">{name.clone()}</span>
                        <row class="form-value center">
                            <span class="form-hint fill">
                                {self.l10n.text("midi-devices-listening")}
                            </span>
                            <button
                                type="button"
                                class="btn"
                                data-test="midi-devices-detach"
                                data-bus={id.to_string()}
                                title={self.l10n.text("midi-devices-detach-hint")}
                                onclick={ctx.link().callback(move |_: MouseEvent| {
                                    Msg::Detach(api::MidiWatchTarget::Bus { id })
                                })}
                            >
                                <icon name="x-mark" />
                            </button>
                        </row>
                    </div>
                }
            })
            .collect::<Html>();

        let empty = ports.is_empty() && buses.is_empty();

        html! {
            <div data-test="midi-devices">
                <row class="center">
                    <h3 class="form-heading fill">{self.l10n.text("midi-devices-title")}</h3>

                </row>

                if empty {
                    <p class="config-empty" data-test="midi-devices-none">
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
                class="midi-control"
                data-test="midi-control"
                data-kind={control.kind.key()}
                data-mcu={mcu.map(|mcu| AttrValue::from(mcu.to_string()))}
                data-held={state.held.to_string()}
                data-moving={moving.to_string()}
                key={format!("{}:{}:{}", control.channel, control.kind.key(), control.number)}
            >
                <span class="midi-control-name">{self.name_of(control, mcu)}</span>
                <span class="midi-control-value">{value_of(state, mcu)}</span>

                <span class="midi-control-bar" aria-hidden="true">
                    <span class="midi-control-fill" style={fill_of(state)} />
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
                class="midi-line"
                data-test="midi-line"
                data-device={subject_key(event.subject)}
                data-mcu={mcu.map(|(control, _)| AttrValue::from(control.to_string()))}
                key={event.seq.to_string()}
            >
                <span class="midi-at">{clock(event.at)}</span>
                {self.device(ctx, event.subject)}
                <span class="midi-ear" data-test="midi-ear">
                    {ear.unwrap_or_default()}
                </span>
                <span class="midi-said">{said}</span>
                <span class="midi-answered" data-test="midi-answered">
                    { for self.answered(event).into_iter().map(|(id, mapping)| {
                        let off = !mapping.enabled;

                        html! {
                            <button
                                type="button"
                                class={classes!("midi-answer", off.then_some("off"))}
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
                                <icon name="link" class="midi-answer-glyph" aria-hidden="true" />
                                <span>{self.control_name(mapping.control)}</span>
                            </button>
                        }
                    }) }
                </span>
                <span class="midi-bytes">{bytes(event)}</span>
            </div>
        }
    }

    /// What the control a mapping drives is called, in the words every other
    /// window uses for it.
    fn control_name(&self, address: api::ControlAddress) -> AttrValue {
        let Some(reading) = crate::components::ControlAddressExt::read(address, &self.global)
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
            return html! { <span class="midi-device">{self.label(subject)}</span> };
        };

        let only = self.only == Some(subject);

        html! {
            <Toggle
                class={classes!("midi-device", "midi-device-open", only.then_some("active"))}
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
