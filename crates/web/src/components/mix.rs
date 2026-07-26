use std::collections::BTreeSet;

use api::{BusId, ChainHost, Color, ControlTarget, Direction, PortId};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::Global;
use crate::components::{ConfigModal, ConfigTarget, SampleSource, Slider};
use crate::error::{Error, ErrorSink, Message};
use crate::ui::PluginWindows;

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
    /// Show or hide the bus masters.
    ToggleMasters,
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
    show_masters: bool,
    /// The buses whose sources are shown. A bus in here always shows its master
    /// too: the routes feeding a bus are meaningless without the fader they all
    /// pass through.
    show_bus_inputs: BTreeSet<BusId>,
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
            // The ports on either side and the master of every bus: the whole
            // signal path at a glance, without the routes inside each bus.
            show_inputs: true,
            show_outputs: true,
            show_masters: true,
            // A `/mix/:bus_id` link opens with that bus's routes already shown,
            // which is the only thing naming a bus in the URL can usefully mean.
            show_bus_inputs: ctx.props().bus.into_iter().collect(),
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
            Msg::ToggleMasters => {
                self.show_masters = !self.show_masters;
                true
            }
            Msg::ToggleBusInputs(bus_id) => {
                if !self.show_bus_inputs.remove(&bus_id) {
                    self.show_bus_inputs.insert(bus_id);
                }

                true
            }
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

                true
            }
            Msg::SetPortTrim(port_id, trim) => {
                let req = api::SetPortTrimRequest { port_id, trim };

                self.set_trim = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
            Msg::SetPortBalance(port_id, balance) => {
                let req = api::SetPortBalanceRequest { port_id, balance };

                self.set_balance = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
            Msg::SetBusBalance(bus_id, balance) => {
                let req = api::SetBusBalanceRequest { bus_id, balance };

                self.set_balance = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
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

                true
            }
            Msg::SetPortAnalyze(port_id, analyze) => {
                let req = api::SetPortAnalyzeRequest { port_id, analyze };

                self.set_analyze = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
            Msg::SetBusAnalyze(bus_id, analyze) => {
                let req = api::SetBusAnalyzeRequest { bus_id, analyze };

                self.set_analyze = self
                    .ws
                    .request()
                    .body(req)
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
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

                true
            }
            Msg::OpenConfig(target) => {
                self.config_target = Some(target);
                true
            }
            Msg::CloseConfig => {
                self.config_target = None;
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

                            let from;
                            let from_color;
                            let to;
                            let to_color;

                            match direction {
                                Direction::Input => {
                                    from = None;
                                    from_color = Color::default();
                                    to = Some(p.name.clone());
                                    to_color = p.color;
                                }
                                Direction::Output => {
                                    from = Some(p.name.clone());
                                    from_color = p.color;
                                    to = None;
                                    to_color = Color::default();
                                }
                            }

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
                                    {ongain}
                                    gain={p.fader.gain}
                                    {trim}
                                    {ontrim}
                                    {balance}
                                    {onbalance}
                                    disabled={!ctx.props().ready}
                                    from={from}
                                    from_color={from_color}
                                    to={to}
                                    to_color={to_color}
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
                                    {control_target} />
                            })
                        })}
                    </sliders>
                </group>
            })
        };

        // A bus on a metering surface is the routes feeding it followed by its
        // master: the signal runs left to right, so the strip everything passes
        // through comes after the strips that pass through it.
        //
        // Showing a bus's routes always shows its master, whatever the master
        // toggle says: a set of sends with no fader to land in is not a bus.
        let bus_sliders = |bus: &crate::state::Bus| -> Vec<Html> {
            let bus_id = bus.id;
            let inputs_shown = self.show_bus_inputs.contains(&bus_id);

            if !inputs_shown && !self.show_masters {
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

            let master = {
                let base = MixPortState {
                    gain: bus.master.gain,
                    mute: bus.master.mute,
                    solo: bus.master.solo,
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

                // The master balances the finished mix across the bus's own
                // channels, so only a stereo bus has sides to sit between.
                let balance = bus.kind.is_stereo().then_some(bus.balance);

                html! {
                    <Slider
                        {ongain}
                        gain={bus.master.gain}
                        {balance}
                        {onbalance}
                        disabled={!ctx.props().ready}
                        from={bus.name.clone()}
                        channels={bus.kind.channels()}
                        sample_source={SampleSource::BusMaster(bus_id)}
                        {onmute}
                        mute={bus.master.mute}
                        {onsolo}
                        solo={bus.master.solo}
                        {onanalyze}
                        analyze={bus.analyze}
                        {onconfig}
                        chain_host={host}
                        plugins_open={self.plugin_windows.is_open(host)}
                        {enabled_plugins}
                        {onplugins}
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
                        {ongain}
                        gain={state.fader.gain}
                        {balance}
                        {onbalance}
                        disabled={!ctx.props().ready}
                        from={from.name.clone()}
                        from_color={from.color}
                        to={bus.name.clone()}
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

            sliders.push(master);
            sliders
        };

        let mut inner = VList::default();
        inner.extend(direction_sliders(Direction::Input));

        let bus_group = buses.values().flat_map(bus_sliders).collect::<Vec<_>>();

        if !bus_group.is_empty() {
            inner.push(html! {
                <group>
                    <h4 class="group-title">{"Buses"}</h4>
                    <sliders>{for bus_group}</sliders>
                </group>
            });
        }

        inner.extend(direction_sliders(Direction::Output));

        let bus_toggles = buses.values().map(|bus| {
            let bus_id = bus.id;

            toggle(
                ctx,
                bus.name.clone(),
                format!("Show the sources feeding `{}`", bus.name),
                self.show_bus_inputs.contains(&bus_id),
                move || Msg::ToggleBusInputs(bus_id),
            )
        });

        let group_toggles = [
            toggle(
                ctx,
                "Inputs".to_owned(),
                "Show the input ports".to_owned(),
                self.show_inputs,
                || Msg::ToggleInputs,
            ),
            toggle(
                ctx,
                "Masters".to_owned(),
                "Show every bus master".to_owned(),
                self.show_masters,
                || Msg::ToggleMasters,
            ),
            toggle(
                ctx,
                "Outputs".to_owned(),
                "Show the output ports".to_owned(),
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
                <div class="mix-toolbar">
                    <div class="btn-group">
                        <span class="btn btn-input disabled">{"Knobs:"}</span>
                        {for group_toggles}
                    </div>

                    if !buses.is_empty() {
                        <div class="btn-group">
                            <span class="btn btn-input disabled">{"Bus sources:"}</span>
                            {for bus_toggles}
                        </div>
                    }
                </div>

                <groups>
                    {inner}
                </groups>

                {config_modal}
            </workspace>
        }
    }
}

/// One group-visibility button. A press is the whole of what it reports, so the
/// message it sends is built on demand rather than held.
fn toggle<F>(ctx: &Context<Mix>, label: String, title: String, active: bool, make: F) -> Html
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
