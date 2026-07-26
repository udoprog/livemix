use std::collections::{BTreeSet, HashSet};

use api::{BusId, ChainHost, Channel, Color, ControlTarget, Direction, Kind, PortId};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::Global;
use crate::components::{ConfigModal, ConfigTarget, Reorder, SampleSource, Slider};
use crate::error::{Error, ErrorSink, Message};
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
/// be dropped on each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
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
    /// Open a host's plugin window, or close it if it is already open.
    TogglePlugins(ChainHost),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    /// Show or hide every input port's fader.
    ToggleInputs,
    /// Show or hide every output port's fader.
    ToggleOutputs,
    /// Show or hide the bus strips.
    ToggleBuses,
    /// Show or hide the sources feeding one bus.
    ToggleBusInputs(BusId),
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
    update_state: ws::Request,
    set_trim: ws::Request,
    set_balance: ws::Request,
    set_analyze: ws::Request,
    config_target: Option<ConfigTarget>,
    /// Which groups of faders are on show. Every group is independent, so the
    /// page can be narrowed to exactly the strips being worked on rather than to
    /// one preset arrangement of them.
    show_inputs: bool,
    show_outputs: bool,
    show_buses: bool,
    /// The buses whose sources are shown. A bus in here always shows its own strip
    /// too: the routes feeding a bus are meaningless without the fader they all
    /// pass through.
    show_bus_inputs: BTreeSet<BusId>,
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

        Self {
            global,
            _global_handle,
            ws,
            _ws_handle,
            errors,
            _errors_handle,
            plugin_windows,
            _plugin_windows_handle,
            update_state: ws::Request::default(),
            set_trim: ws::Request::default(),
            set_balance: ws::Request::default(),
            set_analyze: ws::Request::default(),
            config_target: None,
            // The ports on either side and the strip of every bus: the whole
            // signal path at a glance, without the routes inside each bus.
            show_inputs: true,
            show_outputs: true,
            show_buses: true,
            // A `/mix/:bus_id` link opens with that bus's routes already shown,
            // which is the only thing naming a bus in the URL can usefully mean.
            show_bus_inputs: ctx.props().bus.into_iter().collect(),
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
            Msg::TogglePlugins(host) => {
                self.plugin_windows.toggle(host);
                false
            }
            Msg::OnResponse(response) => match self.try_update(Msg::OnResponse(response)) {
                Ok(()) => false,
                Err(error) => {
                    self.errors.emit(error);
                    false
                }
            },
            Msg::ToggleInputs => {
                self.show_inputs = !self.show_inputs;
                true
            }
            Msg::ToggleOutputs => {
                self.show_outputs = !self.show_outputs;
                true
            }
            Msg::ToggleBuses => {
                self.show_buses = !self.show_buses;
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
            Msg::AddPort(direction) => {
                let taken = self
                    .global
                    .ports()
                    .borrow()
                    .values()
                    .map(|p| p.name.clone())
                    .collect();

                let name = next_name(direction.port_name(), &taken);

                self.add_port = self
                    .ws
                    .request()
                    .body(api::AddPortRequest {
                        direction,
                        name: &name,
                        // A new port is one mono channel at unity with no colour
                        // of its own. Everything about it is then editable from
                        // its own strip, so the defaults only have to be a
                        // sensible place to start.
                        channel: Channel::Mono,
                        kind: Kind::Mono,
                        color: Color::default(),
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
            Msg::AddBus => {
                let taken = self
                    .global
                    .buses()
                    .borrow()
                    .values()
                    .map(|b| b.name.clone())
                    .collect();

                let name = next_name("bus", &taken);

                self.add_bus = self
                    .ws
                    .request()
                    .body(api::AddBusRequest {
                        name: &name,
                        // A bus is a mix, and a mix is stereo unless there is a
                        // reason for it not to be. Everything else about it is
                        // set from its own strip.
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

        let direction_sliders = |direction: Direction| {
            let shown = match direction {
                Direction::Input => self.show_inputs,
                Direction::Output => self.show_outputs,
            };

            if !shown {
                return None;
            }

            let ports = self.global.ports().borrow();

            Some(html! {
                <group>
                    <h4 class="group-title">{direction.long()}</h4>

                    <sliders>
                        {for ports.values().flat_map(|p| {
                            if p.direction != direction {
                                return None;
                            }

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
                            let onplugins = ctx.link().callback(move |()| Msg::TogglePlugins(host));
                            let enabled_plugins =
                                self.global.plugins().borrow().enabled_count(host);

                            // Only an input port is trimmed; an output port has
                            // nothing ahead of its strip to correct.
                            let trim = matches!(direction, Direction::Input).then_some(p.trim);

                            // Only a stereo port has two sides to sit between.
                            let balance = p.kind.is_stereo().then_some(p.balance);

                            Some(html! {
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
                                    color={p.color}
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
                                    reorder={Some(self.reorder_of(strip))}
                                    {ondragstart}
                                    {ondragend}
                                    {ondragover}
                                    {ondrop}
                                    {control_target} />
                            })
                        })}

                        {self.add_strip(ctx, Add::Port(direction))}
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
        let bus_sliders = |bus: &crate::state::Bus| -> Vec<Html> {
            let bus_id = bus.id;
            let inputs_shown = self.show_bus_inputs.contains(&bus_id);

            if !inputs_shown && !self.show_buses {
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
                let onplugins = ctx.link().callback(move |()| Msg::TogglePlugins(host));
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
                        reorder={Some(self.reorder_of(strip))}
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
                        color={from.color}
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

        let bus_group = buses.values().flat_map(bus_sliders).collect::<Vec<_>>();

        // The group stands even with no bus in it, because the slot that makes
        // the first one lives in it. Hiding the buses hides it too: a run of
        // strips nobody asked to see should not be held open by its own slot.
        if self.show_buses || !bus_group.is_empty() {
            inner.push(html! {
                <group>
                    <h4 class="group-title">{"Buses"}</h4>
                    <sliders>
                        {for bus_group}
                        if self.show_buses {
                            {self.add_strip(ctx, Add::Bus)}
                        }
                    </sliders>
                </group>
            });
        }

        inner.extend(direction_sliders(Direction::Output));

        let group_toggles = [
            toggle(
                ctx,
                "Inputs",
                "Show the input ports",
                self.show_inputs,
                || Msg::ToggleInputs,
            ),
            toggle(ctx, "Buses", "Show buses", self.show_buses, || {
                Msg::ToggleBuses
            }),
            toggle(
                ctx,
                "Outputs",
                "Show the output ports",
                self.show_outputs,
                || Msg::ToggleOutputs,
            ),
        ];

        let config_modal = self.config_target.map(|target| {
            let on_close = ctx.link().callback(|_| Msg::CloseConfig);

            html! {
                <ConfigModal {target} {on_close} />
            }
        });

        html! {
            <workspace>
                <div class="btn-group">
                    <span class="btn btn-input disabled">{"Show:"}</span>
                    {for group_toggles}
                </div>

                <groups>
                    {inner}
                </groups>

                {config_modal}
            </workspace>
        }
    }
}

/// The name a newly added port or bus takes.
///
/// The kind's own word and the lowest number not already spoken for, so adding
/// one after removing another does not collide with what is left.
fn next_name(base: &str, taken: &HashSet<String>) -> String {
    for n in 1.. {
        let name = format!("{base}{n}");

        if !taken.contains(&name) {
            return name;
        }
    }

    base.to_owned()
}

/// One group-visibility button. A press is the whole of what it reports, so the
/// message it sends is built on demand rather than held.
fn toggle<F>(
    ctx: &Context<Mix>,
    label: &'static str,
    title: &'static str,
    active: bool,
    make: F,
) -> Html
where
    F: Fn() -> Msg + 'static,
{
    let onclick = ctx.link().callback(move |_: MouseEvent| make());
    let classes = classes!("btn", "btn-primary", active.then_some("active"));

    html! {
        <button class={classes} {title} {onclick}>{label}</button>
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
            Add::Port(direction) => format!(
                "Add an {} port — name, layout and colour are set from its own strip",
                direction.port_name()
            ),
            Add::Bus => {
                "Add a stereo bus — its name and layout are set from its own strip".to_owned()
            }
        };

        // The group's heading already says what this run holds, so the slot only
        // has to say what pressing it does.
        html! {
            <add-strip data-test="add-strip" {title} {onclick}>
                <span class="icon plus" />
                <span>{"Add"}</span>
            </add-strip>
        }
    }

    /// How a strip should draw itself while a drag is in progress.
    fn reorder_of(&self, strip: Strip) -> Reorder {
        if self.drag == Some(strip) {
            Reorder::Source
        } else if self.over == Some(strip) {
            Reorder::Target
        } else {
            Reorder::Idle
        }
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
