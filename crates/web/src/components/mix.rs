use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use api::{BusId, ChainHost, ControlTarget, Direction, Insertion, Kind, PluginId, PortId};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::Global;
use crate::components::{
    ChainSlot, ConfigModal, ConfigTarget, MixConfig, MixView, PAGE_ALL, PAGE_SIZES, Reorder,
    SampleSource, Slider,
};
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::ui::PluginWindows;

/// A strip whose position on the surface is its own to choose, and so can be
/// dragged to a new one. Ordering runs per group, so a strip only ever lands
/// among its own kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Strip {
    Port(Direction, PortId),
    Bus(BusId),
}

/// The run of strips a [`Strip`] is ordered within. Only strips sharing one can
/// be dropped on each other, and each is paged separately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Group {
    Ports(Direction),
    Buses,
}

impl Strip {
    #[inline]
    fn group(&self) -> Group {
        match *self {
            Strip::Port(direction, _) => Group::Ports(direction),
            Strip::Bus(_) => Group::Buses,
        }
    }
}

/// What an empty slot at the end of a run of strips adds when pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Add {
    Port(Direction),
    Bus,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MixPortState {
    pub(crate) gain: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
}

pub(crate) enum Msg {
    SetGlobal(Global),
    SetWs(ws::Handle),
    SetPluginWindows(PluginWindows),
    SetMixView(MixView),
    SetL10n(L10n),
    /// Open a host's plugin window, or close it if it is already open, working
    /// on one of its effects if the press named one.
    TogglePlugins(ChainHost, Option<PluginId>),
    /// Engage or bypass one effect from the strip it sits on.
    SetPluginEnabled(ChainHost, PluginId, bool),
    /// Move one effect within its chain, from the strip it sits on.
    ReorderPlugin(ChainHost, PluginId, Insertion, u32),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    /// Show or hide the sources feeding one bus.
    ToggleBusInputs(BusId),
    /// Unlock or lock the surface for rearranging.
    SetEditing(bool),
    /// Change which groups of strips are on show.
    SetConfig(MixConfig),
    /// Change how many strips a group shows at a time.
    SetPageSize(usize),
    /// Turn one group to another page of its strips.
    SetPage(Group, usize),
    UpdateState(ControlTarget, MixPortState),
    SetPortTrim(PortId, f32),
    SetPortBalance(PortId, f32),
    SetBusBalance(BusId, f32),
    SetBusInputBalance(BusId, PortId, f32),
    SetPortAnalyze(PortId, bool),
    SetBusAnalyze(BusId, bool),
    SetBusInputAnalyze(BusId, PortId, bool),
    OpenConfig(ConfigTarget),
    CloseConfig,
    /// Add a port to one side of the surface, with a default configuration.
    AddPort(Direction),
    /// Add a bus, with a default configuration.
    AddBus,
    /// A strip was picked up, hovered over, released, or let go of.
    DragStart(Strip),
    DragOver(Strip),
    Drop(Strip),
    DragEnd,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
    #[prop_or_default]
    pub(crate) bus: Option<BusId>,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

pub(crate) struct Mix {
    global: Global,
    _global_handle: ContextHandle<Global>,
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    plugin_windows: PluginWindows,
    _plugin_windows_handle: ContextHandle<PluginWindows>,
    /// What to show and whether the surface is unlocked. Owned above the mixer
    /// because it is persisted: the surface comes back the way it was left.
    view: MixView,
    _view_handle: ContextHandle<MixView>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    update_state: ws::Request,
    set_trim: ws::Request,
    set_balance: ws::Request,
    set_analyze: ws::Request,
    config_target: Option<ConfigTarget>,
    /// The buses whose sources are shown. A bus in here always shows its own strip
    /// too: the routes feeding a bus are meaningless without the fader they all
    /// pass through.
    show_bus_inputs: BTreeSet<BusId>,
    /// Which page each group is turned to. Not remembered anywhere: a page is
    /// where you happen to be looking, not a setting.
    pages: BTreeMap<Group, usize>,
    set_plugin_enabled: ws::Request,
    reorder_plugin: ws::Request,
    add_port: ws::Request,
    add_bus: ws::Request,
    reorder: ws::Request,
    /// The strip being dragged, and the one it is currently over. A drop moves
    /// the first into the second's place.
    drag: Option<Strip>,
    over: Option<Strip>,
}

impl Component for Mix {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobal))
            .expect_throw("missing global");

        let (ws, _ws_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetWs))
            .expect_throw("missing ws");
        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect_throw("missing error sink");

        let (plugin_windows, _plugin_windows_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetPluginWindows))
            .expect_throw("missing plugin windows");

        let (view, _view_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetMixView))
            .expect_throw("missing mix view");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        Self {
            global,
            _global_handle,
            ws,
            _ws_handle,
            errors,
            _errors_handle,
            plugin_windows,
            _plugin_windows_handle,
            view,
            _view_handle,
            l10n,
            _l10n_handle,
            update_state: ws::Request::default(),
            set_trim: ws::Request::default(),
            set_balance: ws::Request::default(),
            set_analyze: ws::Request::default(),
            config_target: None,
            // A `/mix/:bus_id` link opens with that bus's routes already shown,
            // which is the only thing naming a bus in the URL can usefully mean.
            show_bus_inputs: ctx.props().bus.into_iter().collect(),
            pages: BTreeMap::new(),
            set_plugin_enabled: ws::Request::default(),
            reorder_plugin: ws::Request::default(),
            add_port: ws::Request::default(),
            add_bus: ws::Request::default(),
            reorder: ws::Request::default(),
            drag: None,
            over: None,
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().bus != old.bus
            && let Some(bus) = ctx.props().bus
        {
            self.show_bus_inputs.insert(bus);
        }

        ctx.props().ready != old.ready || ctx.props().bus != old.bus
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetWs(ws) => {
                self.ws = ws;
                true
            }
            Msg::SetPluginWindows(plugin_windows) => {
                self.plugin_windows = plugin_windows;
                true
            }
            Msg::SetMixView(view) => {
                self.view = view;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::TogglePlugins(host, focus) => {
                match focus {
                    Some(plugin_id) => self.plugin_windows.open_at(host, plugin_id),
                    None => self.plugin_windows.toggle(host),
                }

                false
            }
            Msg::SetPluginEnabled(host, plugin_id, enabled) => {
                self.set_plugin_enabled = self
                    .ws
                    .request()
                    .body(api::SetPluginEnabledRequest {
                        host,
                        plugin_id,
                        enabled,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::ReorderPlugin(host, plugin_id, insertion, position) => {
                self.reorder_plugin = self
                    .ws
                    .request()
                    .body(api::ReorderPluginRequest {
                        host,
                        plugin_id,
                        insertion,
                        position,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::OnResponse(response) => match self.try_update(Msg::OnResponse(response)) {
                Ok(()) => false,
                Err(error) => {
                    self.errors.emit(error);
                    false
                }
            },
            Msg::SetEditing(editing) => {
                self.view.set_editing(editing);
                false
            }
            // Hiding a group leaves whatever page each of the others was on
            // alone: the strips have not moved, only the groups around them.
            Msg::SetConfig(config) => {
                self.view.set_config(config);
                false
            }
            Msg::SetPageSize(page_size) => {
                let config = self.view.config();

                // Every group starts again from the top: the strip that was in
                // front of you is on a different page now, and there is no
                // sensible page to be on if it is not the first.
                self.pages.clear();
                self.view.set_config(MixConfig {
                    page_size,
                    ..config
                });
                true
            }
            Msg::SetPage(group, page) => {
                if self.pages.insert(group, page) == Some(page) {
                    return false;
                }

                true
            }
            Msg::ToggleBusInputs(bus_id) => {
                if !self.show_bus_inputs.remove(&bus_id) {
                    self.show_bus_inputs.insert(bus_id);
                }

                true
            }
            // Sending a change renders nothing: the strip that raised it has
            // already moved its own control, and everything the surface draws
            // from the model follows when the change comes back.
            Msg::UpdateState(target, state) => {
                let req = api::UpdateStateRequest {
                    target,
                    gain: state.gain,
                    mute: state.mute,
                    solo: state.solo,
                };

                self.update_state = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::SetPortTrim(port_id, trim) => {
                let req = api::SetPortTrimRequest { port_id, trim };

                self.set_trim = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::SetPortBalance(port_id, balance) => {
                let req = api::SetPortBalanceRequest { port_id, balance };

                self.set_balance = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::SetBusBalance(bus_id, balance) => {
                let req = api::SetBusBalanceRequest { bus_id, balance };

                self.set_balance = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::SetBusInputBalance(bus_id, from_port, balance) => {
                let req = api::SetBusInputBalanceRequest {
                    bus_id,
                    from_port,
                    balance,
                };

                self.set_balance = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::SetPortAnalyze(port_id, analyze) => {
                let req = api::SetPortAnalyzeRequest { port_id, analyze };

                self.set_analyze = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::SetBusAnalyze(bus_id, analyze) => {
                let req = api::SetBusAnalyzeRequest { bus_id, analyze };

                self.set_analyze = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::SetBusInputAnalyze(bus_id, from_port, analyze) => {
                let req = api::SetBusInputAnalyzeRequest {
                    bus_id,
                    from_port,
                    analyze,
                };

                self.set_analyze = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::OpenConfig(target) => {
                self.config_target = Some(target);
                true
            }
            Msg::CloseConfig => {
                self.config_target = None;
                true
            }
            // The server names what it creates: it is what knows which names are
            // already taken. Everything else about a new port or bus is set
            // afterwards, from its own strip.
            Msg::AddPort(direction) => {
                self.add_port = self
                    .ws
                    .request()
                    .body(api::AddPortRequest {
                        direction,
                        kind: Kind::Mono,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::AddBus => {
                self.add_bus = self
                    .ws
                    .request()
                    .body(api::AddBusRequest {
                        // A bus is a mix, and a mix is stereo unless there is a
                        // reason for it not to be.
                        kind: Kind::Stereo,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::DragStart(strip) => {
                self.drag = Some(strip);
                self.over = None;
                true
            }
            Msg::DragOver(strip) => {
                // A strip can only be dropped among its own kind, and dropping
                // one on itself is not a move.
                let over = self
                    .drag
                    .filter(|drag| *drag != strip && drag.group() == strip.group())
                    .map(|_| strip);

                if self.over == over {
                    return false;
                }

                self.over = over;
                true
            }
            Msg::Drop(target) => {
                let source = self.drag.take();
                self.over = None;

                let Some(source) = source.filter(|s| *s != target && s.group() == target.group())
                else {
                    return true;
                };

                // The server moves a strip by a signed number of places within
                // its own group, so a drop is the distance between where the
                // strip is and where the one under the pointer is.
                let Some(delta) = self.distance(source, target) else {
                    return true;
                };

                self.reorder = match source {
                    Strip::Port(direction, port_id) => self
                        .ws
                        .request()
                        .body(api::ReorderPortRequest {
                            direction,
                            port_id,
                            delta,
                        })
                        .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                        .send(),
                    Strip::Bus(bus_id) => self
                        .ws
                        .request()
                        .body(api::ReorderBusRequest { bus_id, delta })
                        .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                        .send(),
                };

                true
            }
            Msg::DragEnd => {
                if self.drag.is_none() && self.over.is_none() {
                    return false;
                }

                self.drag = None;
                self.over = None;
                true
            }
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if ctx.props().ready {
            crate::e2e::page("page-mix");
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let buses = self.global.buses().borrow();
        let config = self.view.config();
        let editing = self.view.editing();

        let direction_sliders = |direction: Direction| {
            let shown = match direction {
                Direction::Input => config.show_inputs,
                Direction::Output => config.show_outputs,
            };

            if !shown {
                return None;
            }

            let ports = self.global.ports().borrow();
            let group = Group::Ports(direction);

            let of_direction = ports
                .values()
                .filter(|p| p.direction == direction)
                .collect::<Vec<_>>();

            let (page, on_page) = self.page_of(group, &of_direction);
            let (previous, next) = self.pager(ctx, group, page, of_direction.len());

            Some(html! {
                <group>
                    <h4 class="group-title">
                        {previous}
                        <span class="group-name">{direction.long()}</span>
                        {next}
                    </h4>

                    <sliders>
                        {for on_page.iter().map(|p| {
                            let port_id = p.id;

                            let base = MixPortState {
                                gain: p.fader.gain,
                                mute: p.fader.mute,
                                solo: p.fader.solo,
                            };

                            let ongain = ctx.link().callback(move |gain| Msg::UpdateState(ControlTarget::Port { id: port_id }, MixPortState { gain, ..base }));
                            let onmute = ctx.link().callback(move |mute| Msg::UpdateState(ControlTarget::Port { id: port_id }, MixPortState { mute, ..base }));
                            let onsolo = ctx.link().callback(move |solo| Msg::UpdateState(ControlTarget::Port { id: port_id }, MixPortState { solo, ..base }));
                            let ontrim = ctx.link().callback(move |trim| Msg::SetPortTrim(port_id, trim));
                            let onbalance = ctx.link().callback(move |balance| Msg::SetPortBalance(port_id, balance));
                            let onanalyze = ctx.link().callback(move |analyze| Msg::SetPortAnalyze(port_id, analyze));
                            let onconfig = ctx.link().callback(move |_| Msg::OpenConfig(ConfigTarget::Port(port_id)));

                            let strip = Strip::Port(direction, port_id);
                            let ondragstart = ctx.link().callback(move |()| Msg::DragStart(strip));
                            let ondragover = ctx.link().callback(move |()| Msg::DragOver(strip));
                            let ondrop = ctx.link().callback(move |()| Msg::Drop(strip));
                            let ondragend = ctx.link().callback(|()| Msg::DragEnd);

                            let control_target = Some(ControlTarget::Port { id: port_id });
                            let host = ChainHost::Port { id: port_id };
                            let onplugins = ctx.link().callback(move |focus| Msg::TogglePlugins(host, focus));
                            let onpluginenabled = ctx.link().callback(move |(plugin_id, enabled)| Msg::SetPluginEnabled(host, plugin_id, enabled));
                            let onpluginreorder = ctx.link().callback(move |(plugin_id, insertion, position)| Msg::ReorderPlugin(host, plugin_id, insertion, position));
                            let enabled_plugins =
                                self.global.plugins().borrow().enabled_count(host);

                            // Only an input port is trimmed; an output port has
                            // nothing ahead of its strip to correct.
                            let trim = matches!(direction, Direction::Input).then_some(p.trim);

                            // Only a stereo port has two sides to sit between.
                            let balance = p.kind.is_stereo().then_some(p.balance);

                            html! {
                                <Slider
                                    key={format!("port-{port_id}")}
                                    {ongain}
                                    gain={p.fader.gain}
                                    {trim}
                                    {ontrim}
                                    {balance}
                                    {onbalance}
                                    disabled={!ctx.props().ready}
                                    name={p.name.clone()}
                                    style={p.style}
                                    channel={p.channel}
                                    channels={p.kind.channels()}
                                    sample_source={SampleSource::Port(port_id)}
                                    {onmute}
                                    mute={p.fader.mute}
                                    {onsolo}
                                    solo={p.fader.solo}
                                    {onanalyze}
                                    analyze={p.analyze}
                                    {onconfig}
                                    chain_host={host}
                                    plugins_open={self.plugin_windows.is_open(host)}
                                    {enabled_plugins}
                                    {onplugins}
                                    {onpluginenabled}
                                    {onpluginreorder}
                                    chain={self.chain_of(host)}
                                    reorder={self.reorder_of(strip)}
                                    {ondragstart}
                                    {ondragend}
                                    {ondragover}
                                    {ondrop}
                                    {control_target} />
                            }
                        })}

                        if editing {
                            {self.add_strip(ctx, Add::Port(direction))}
                        }
                    </sliders>
                </group>
            })
        };

        // A bus on a metering surface is the routes feeding it followed by its
        // own strip: the signal runs left to right, so the strip everything passes
        // through comes after the strips that pass through it.
        //
        // Showing a bus's routes always shows the bus itself, whatever the
        // Buses toggle says: a set of sends with no fader to land in is not a bus, and
        // the bus strip carries the button the routes are revealed from.
        let bus_sliders = |bus: &&crate::state::Bus| -> Vec<Html> {
            let bus_id = bus.id;
            let inputs_shown = self.show_bus_inputs.contains(&bus_id);

            if !inputs_shown && !config.show_buses {
                return Vec::new();
            }

            let ports = self.global.ports().borrow();
            let mut links = Vec::new();

            if inputs_shown {
                for (port_id, data) in bus.inputs.iter() {
                    if !data.enabled {
                        continue;
                    }

                    if let Some(from) = ports.get(port_id) {
                        links.push((from, data));
                    }
                }

                links.sort_by_key(|(from, _)| (from.order, from.id));
            }

            let host = ChainHost::Bus { id: bus_id };
            let enabled_plugins = self.global.plugins().borrow().enabled_count(host);

            let bus_strip = {
                let base = MixPortState {
                    gain: bus.fader.gain,
                    mute: bus.fader.mute,
                    solo: bus.fader.solo,
                };

                let target = ControlTarget::Bus { id: bus_id };

                let ongain = ctx
                    .link()
                    .callback(move |gain| Msg::UpdateState(target, MixPortState { gain, ..base }));
                let onmute = ctx
                    .link()
                    .callback(move |mute| Msg::UpdateState(target, MixPortState { mute, ..base }));
                let onsolo = ctx
                    .link()
                    .callback(move |solo| Msg::UpdateState(target, MixPortState { solo, ..base }));
                let onanalyze = ctx
                    .link()
                    .callback(move |analyze| Msg::SetBusAnalyze(bus_id, analyze));
                let onbalance = ctx
                    .link()
                    .callback(move |balance| Msg::SetBusBalance(bus_id, balance));
                let onconfig = ctx
                    .link()
                    .callback(move |_| Msg::OpenConfig(ConfigTarget::Bus(bus_id)));
                let onplugins = ctx
                    .link()
                    .callback(move |focus| Msg::TogglePlugins(host, focus));
                let onpluginenabled = ctx.link().callback(move |(plugin_id, enabled)| {
                    Msg::SetPluginEnabled(host, plugin_id, enabled)
                });
                let onpluginreorder =
                    ctx.link()
                        .callback(move |(plugin_id, insertion, position)| {
                            Msg::ReorderPlugin(host, plugin_id, insertion, position)
                        });
                let onsources = ctx.link().callback(move |()| Msg::ToggleBusInputs(bus_id));

                let strip = Strip::Bus(bus_id);
                let ondragstart = ctx.link().callback(move |()| Msg::DragStart(strip));
                let ondragover = ctx.link().callback(move |()| Msg::DragOver(strip));
                let ondrop = ctx.link().callback(move |()| Msg::Drop(strip));
                let ondragend = ctx.link().callback(|()| Msg::DragEnd);

                // The bus balances the finished mix across the bus's own
                // channels, so only a stereo bus has sides to sit between.
                let balance = bus.kind.is_stereo().then_some(bus.balance);

                html! {
                    <Slider
                        key={format!("bus-{bus_id}")}
                        {ongain}
                        gain={bus.fader.gain}
                        {balance}
                        {onbalance}
                        disabled={!ctx.props().ready}
                        name={bus.name.clone()}
                        style={bus.style}
                        channels={bus.kind.channels()}
                        sample_source={SampleSource::Bus(bus_id)}
                        {onmute}
                        mute={bus.fader.mute}
                        {onsolo}
                        solo={bus.fader.solo}
                        {onanalyze}
                        analyze={bus.analyze}
                        {onconfig}
                        sources={Some(inputs_shown)}
                        {onsources}
                        chain_host={host}
                        plugins_open={self.plugin_windows.is_open(host)}
                        {enabled_plugins}
                        {onplugins}
                        {onpluginenabled}
                        {onpluginreorder}
                        chain={self.chain_of(host)}
                        reorder={self.reorder_of(strip)}
                        {ondragstart}
                        {ondragend}
                        {ondragover}
                        {ondrop}
                        control_target={target} />
                }
            };

            let mut sliders = Vec::with_capacity(links.len() + 1);

            sliders.extend(links.into_iter().map(|(from, state)| {
                let port = from.id;
                let target = ControlTarget::BusInput { bus: bus_id, port };

                let base = MixPortState {
                    gain: state.fader.gain,
                    mute: state.fader.mute,
                    solo: state.fader.solo,
                };

                let ongain = ctx
                    .link()
                    .callback(move |gain| Msg::UpdateState(target, MixPortState { gain, ..base }));
                let onmute = ctx
                    .link()
                    .callback(move |mute| Msg::UpdateState(target, MixPortState { mute, ..base }));
                let onsolo = ctx
                    .link()
                    .callback(move |solo| Msg::UpdateState(target, MixPortState { solo, ..base }));
                let onbalance = ctx
                    .link()
                    .callback(move |balance| Msg::SetBusInputBalance(bus_id, port, balance));
                let onanalyze = ctx
                    .link()
                    .callback(move |analyze| Msg::SetBusInputAnalyze(bus_id, port, analyze));
                let onconfig = ctx
                    .link()
                    .callback(move |_| Msg::OpenConfig(ConfigTarget::BusInput(bus_id, port)));

                // A route is balanced between the channels it is delivered
                // into, which is now the bus itself, so it is the bus that has
                // to have two sides.
                let balance = bus.kind.is_stereo().then_some(state.balance);

                html! {
                    <Slider
                        key={format!("bus-input-{bus_id}-{port}")}
                        {ongain}
                        gain={state.fader.gain}
                        {balance}
                        {onbalance}
                        disabled={!ctx.props().ready}
                        name={from.name.clone()}
                        style={from.style}
                        feeds={bus.name.clone()}
                        channels={from.kind.channels()}
                        sample_source={SampleSource::BusInput(bus_id, port)}
                        {onmute}
                        mute={state.fader.mute}
                        {onsolo}
                        solo={state.fader.solo}
                        {onanalyze}
                        analyze={state.analyze}
                        {onconfig}
                        control_target={target} />
                }
            }));

            sliders.push(bus_strip);
            sliders
        };

        let mut inner = VList::default();
        inner.extend(direction_sliders(Direction::Input));

        // A bus's own routes are shown beside it, so a page holds that many
        // buses rather than that many strips: paging by strip would cut a bus
        // off from the sends feeding it.
        let all_buses = buses.values().collect::<Vec<_>>();
        let (bus_page, shown_buses) = self.page_of(Group::Buses, &all_buses);
        let bus_group = shown_buses.iter().flat_map(bus_sliders).collect::<Vec<_>>();

        // The group stands even with no bus in it, because the slot that makes
        // the first one lives in it. Hiding the buses hides it too: a run of
        // strips nobody asked to see should not be held open by its own slot.
        if config.show_buses || !bus_group.is_empty() {
            let (previous, next) = self.pager(ctx, Group::Buses, bus_page, all_buses.len());

            inner.push(html! {
                <group>
                    <h4 class="group-title">
                        {previous}
                        <span class="group-name">{self.l10n.text("mix-group-buses")}</span>
                        {next}
                    </h4>
                    <sliders>
                        {for bus_group}
                        if config.show_buses && editing {
                            {self.add_strip(ctx, Add::Bus)}
                        }
                    </sliders>
                </group>
            });
        }

        inner.extend(direction_sliders(Direction::Output));

        let config_modal = self.config_target.map(|target| {
            let on_close = ctx.link().callback(|_| Msg::CloseConfig);

            html! {
                <ConfigModal {target} {on_close} />
            }
        });

        let onedit = ctx
            .link()
            .callback(move |_: MouseEvent| Msg::SetEditing(!editing));

        // Which groups are on show sits with the rest of what shapes the surface,
        // next to the strips it hides rather than in the status bar across the
        // window from them.
        let show = |label: &str, title: &str, active: bool, next: MixConfig| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetConfig(next));

            html! {
                <button
                    class={classes!("btn", "btn-primary", active.then_some("active"))}
                    title={self.l10n.text(title)}
                    {onclick}
                >
                    {self.l10n.text(label)}
                </button>
            }
        };

        let page_sizes = PAGE_SIZES.iter().map(|&size| {
            let label = if size == PAGE_ALL {
                self.l10n.text("mix-page-all")
            } else {
                size.to_string()
            };

            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetPageSize(size));

            html! {
                <button
                    class={classes!("btn", (config.page_size == size).then_some("active"))}
                    {onclick}
                >
                    {label}
                </button>
            }
        });

        html! {
            <workspace>
                // Three groups rather than one long bar: unlocking the surface,
                // choosing which groups of strips are on it, and choosing how many
                // of each are shown at a time are three separate decisions.
                <div class="mix-toolbar">
                    <button
                        class={classes!("btn", "btn-primary", editing.then_some("active"))}
                        title={self.l10n.text(if editing { "mix-editing-hint" } else { "mix-edit-hint" })}
                        data-test="mix-edit"
                        onclick={onedit}
                    >
                        <span class="icon pencil-square" />
                        <span>{self.l10n.text("mix-edit")}</span>
                    </button>

                    <div class="btn-group">
                        <span class="btn btn-input disabled">{self.l10n.text("mix-show")}</span>
                        {show("mix-show-inputs", "mix-show-inputs-hint", config.show_inputs, MixConfig { show_inputs: !config.show_inputs, ..config })}
                        {show("mix-show-buses", "mix-show-buses-hint", config.show_buses, MixConfig { show_buses: !config.show_buses, ..config })}
                        {show("mix-show-outputs", "mix-show-outputs-hint", config.show_outputs, MixConfig { show_outputs: !config.show_outputs, ..config })}
                    </div>

                    <div class="btn-group">
                        <span
                            class="btn btn-input disabled"
                            title={self.l10n.text("mix-page-size-hint")}
                        >
                            {self.l10n.text("mix-page-size")}
                        </span>
                        {for page_sizes}
                    </div>
                </div>

                <groups>
                    {inner}
                </groups>

                {config_modal}
            </workspace>
        }
    }
}

impl Mix {
    /// Where a strip sits within its own group, counting only the strips it is
    /// ordered against.
    fn index(&self, strip: Strip) -> Option<usize> {
        match strip {
            Strip::Port(direction, port_id) => self
                .global
                .ports()
                .borrow()
                .values()
                .filter(|p| p.direction == direction)
                .position(|p| p.id == port_id),
            Strip::Bus(bus_id) => self
                .global
                .buses()
                .borrow()
                .values()
                .position(|b| b.id == bus_id),
        }
    }

    /// How far `source` has to move to land where `target` stands.
    fn distance(&self, source: Strip, target: Strip) -> Option<i32> {
        let source = i32::try_from(self.index(source)?).ok()?;
        let target = i32::try_from(self.index(target)?).ok()?;
        Some(target - source)
    }

    /// The empty slot at the end of a run of strips, standing where the next one
    /// would, which adds one when it is pressed.
    ///
    /// Ports and buses are made and unmade from the surface they are used on
    /// rather than from pages of their own, so this is the only place either
    /// happens.
    fn add_strip(&self, ctx: &Context<Self>, what: Add) -> Html {
        let onclick = ctx.link().callback(move |_: MouseEvent| match what {
            Add::Port(direction) => Msg::AddPort(direction),
            Add::Bus => Msg::AddBus,
        });

        let title = match what {
            Add::Port(direction) => self.l10n.msg(
                "mix-add-port-hint",
                &args([("direction", direction.port_name())]),
            ),
            Add::Bus => self.l10n.text("mix-add-bus-hint"),
        };

        // The group's heading already says what this run holds, so the slot only
        // has to say what pressing it does.
        html! {
            <add-strip data-test="add-strip" {title} {onclick}>
                <span class="icon plus" />
                <span>{self.l10n.text("mix-add")}</span>
            </add-strip>
        }
    }

    /// A host's chain, as its strip lists it: in signal order, each effect
    /// saying which side of the fader it sits on.
    fn chain_of(&self, host: ChainHost) -> Rc<Vec<ChainSlot>> {
        Rc::new(
            self.global
                .plugins()
                .borrow()
                .chain(host)
                .iter()
                .map(|plugin| ChainSlot {
                    id: plugin.id,
                    kind: plugin.kind,
                    enabled: plugin.enabled,
                    post_fader: plugin.insertion.is_post_fader(),
                })
                .collect(),
        )
    }

    /// The page of a group that is on screen, and the strips it holds.
    ///
    /// The page is clamped rather than corrected: strips come and go without
    /// anyone turning a page, and a group that has shrunk past where you were
    /// looking should show its last page, not nothing at all.
    fn page_of<'a, T>(&self, group: Group, all: &'a [T]) -> (usize, &'a [T]) {
        let config = self.view.config();
        let page = self
            .pages
            .get(&group)
            .copied()
            .unwrap_or(0)
            .min(config.pages(all.len()) - 1);

        let (start, end) = config.page_range(page, all.len());
        (page, &all[start..end])
    }

    /// The two arrows a group is turned by, for the ends of its heading, or
    /// nothing at all when the group fits on one page.
    ///
    /// Which page of how many is on the arrows' own titles rather than between
    /// them. It is worth having, but not worth a heading's width — and a
    /// surface is read by the names of the strips on it, not by a page count.
    fn pager(&self, ctx: &Context<Self>, group: Group, page: usize, total: usize) -> (Html, Html) {
        let pages = self.view.config().pages(total);

        if pages <= 1 {
            return (Html::default(), Html::default());
        }

        let arrow = |to: usize, icon: &'static str, key: &'static str, enabled: bool| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetPage(group, to));

            html! {
                <button
                    class="btn group-page-step"
                    disabled={!enabled}
                    title={self.l10n.msg(key, &args([("page", page + 1), ("pages", pages)]))}
                    {onclick}
                >
                    <span class={classes!("icon", icon)} />
                </button>
            }
        };

        (
            arrow(
                page.saturating_sub(1),
                "chevron-left",
                "mix-page-previous",
                page > 0,
            ),
            arrow(page + 1, "chevron-right", "mix-page-next", page + 1 < pages),
        )
    }

    /// How a strip should draw itself while a drag is in progress, or `None`
    /// when the surface is locked and there is no dragging to be done.
    fn reorder_of(&self, strip: Strip) -> Option<Reorder> {
        if !self.view.editing() {
            return None;
        }

        Some(if self.drag == Some(strip) {
            Reorder::Source
        } else if self.over == Some(strip) {
            Reorder::Target
        } else {
            Reorder::Idle
        })
    }

    fn try_update(&self, msg: Msg) -> Result<(), Error> {
        let Msg::OnResponse(response) = msg else {
            unreachable!("only response messages are fallible")
        };
        let packet = response.map_err(|error| Error::new(Message::UpdatingMix, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(Message::UpdatingMix, error))?;
        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(())
    }
}
