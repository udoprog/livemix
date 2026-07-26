use api::{BusId, ChainHost, Color, ControlTarget, Direction, PortId};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;
use yew::virtual_dom::VList;
use yew_router::prelude::*;

use crate::components::{ConfigModal, ConfigTarget, SampleSource, Slider};
use crate::error::{Error, ErrorSink, Message};
use crate::ui::PluginWindows;
use crate::{Global, Route};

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
    SelectBus(BusId),
    SelectIO,
    UpdateState(ControlTarget, MixPortState),
    SetPortTrim(PortId, f32),
    SetPortBalance(PortId, f32),
    SetBusInputBalance(BusId, PortId, f32),
    SetPortAnalyze(PortId, bool),
    SetBusAnalyze(BusId, bool),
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
    navigator: Navigator,
    update_state: ws::Request,
    set_trim: ws::Request,
    set_balance: ws::Request,
    set_analyze: ws::Request,
    config_target: Option<ConfigTarget>,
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

        let navigator = ctx.link().navigator().expect("missing navigator");

        Self {
            global,
            _global_handle,
            ws,
            _ws_handle,
            errors,
            _errors_handle,
            plugin_windows,
            _plugin_windows_handle,
            navigator,
            update_state: ws::Request::default(),
            set_trim: ws::Request::default(),
            set_balance: ws::Request::default(),
            set_analyze: ws::Request::default(),
            config_target: None,
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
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
            Msg::SelectBus(bus_id) => {
                self.navigator.push(&Route::MixBus { bus_id });
                true
            }
            Msg::SelectIO => {
                self.navigator.push(&Route::Mix);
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

        let bus = ctx.props().bus.and_then(|id| buses.get(&id));

        // With a bus selected, only the ports it actually routes are shown: the
        // sources feeding it on the input side, the destinations it delivers to
        // on the output side.
        let shows = |p: &crate::Port| match (bus, p.direction) {
            (None, _) => true,
            (Some(b), Direction::Input) => b.inputs.get(&p.id).is_some_and(|input| input.enabled),
            (Some(b), Direction::Output) => b.delivers_to(p),
        };

        let direction_sliders = |direction: Direction| {
            let ports = self.global.ports().borrow();

            Some(html! {
                <group>
                    <h4 class="group-title">{direction.long()}</h4>

                    <sliders>
                        {for ports.values().flat_map(|p| {
                            if p.direction != direction || !shows(p) {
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

        let direction_button = |direction: Direction| {
            let onclick = ctx.link().callback(move |_| Msg::SelectIO);

            let classes = classes!(
                "btn",
                "btn-primary",
                ctx.props().bus.is_none().then_some("active")
            );

            html! {
                <button class={classes} {onclick}>{direction.short()}</button>
            }
        };

        // A bus on a metering surface is its master followed by the routes
        // feeding it: one strip everything passes through, and the strips that
        // pass through it. The same run is used on its own when a single bus is
        // selected and end to end in the "Buses" section when none is.
        let bus_sliders = |bus: &crate::state::Bus| -> Vec<Html> {
            let ports = self.global.ports().borrow();

            let mut links = Vec::new();

            for (port_id, data) in bus.inputs.iter() {
                if !data.enabled {
                    continue;
                }

                if let Some(from) = ports.get(port_id) {
                    links.push((from, data));
                }
            }

            links.sort_by_key(|(from, _)| (from.order, from.id));

            let bus_id = bus.id;
            let host = ChainHost::Bus { id: bus_id };
            let enabled_plugins = self.global.plugins().borrow().enabled_count(host);

            // The bus master leads its group: everything to its right is a
            // route feeding it, and the master is what they all pass through.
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
                let onconfig = ctx
                    .link()
                    .callback(move |_| Msg::OpenConfig(ConfigTarget::Bus(bus_id)));
                let onplugins = ctx.link().callback(move |()| Msg::TogglePlugins(host));

                html! {
                    <Slider
                        {ongain}
                        gain={bus.master.gain}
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

            let mut sliders = vec![master];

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
                    .callback(move |analyze| Msg::SetBusAnalyze(bus_id, analyze));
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
                        analyze={bus.analyze}
                        {onconfig}
                        control_target={target} />
                }
            }));

            sliders
        };

        let mut inner = VList::default();
        inner.extend(direction_sliders(Direction::Input));

        // Selecting a bus narrows the page to that one bus; otherwise every bus
        // is metered together, the same way the ports on either side of them
        // are.
        match bus {
            Some(bus) => inner.push(html! {
                <group>
                    <h4 class="group-title">{bus.name.clone()}</h4>
                    <sliders>{for bus_sliders(bus)}</sliders>
                </group>
            }),
            None if !buses.is_empty() => inner.push(html! {
                <group>
                    <h4 class="group-title">{"Buses"}</h4>
                    <sliders>{for buses.values().flat_map(bus_sliders)}</sliders>
                </group>
            }),
            None => {}
        }

        inner.extend(direction_sliders(Direction::Output));

        let buses = buses.values().into_iter().map(|bus| {
            let bus_id = bus.id;

            let onclick = ctx.link().callback(move |_| Msg::SelectBus(bus_id));

            let classes = classes!(
                "btn",
                "btn-primary",
                (ctx.props().bus == Some(bus.id)).then_some("active")
            );

            html! {
                <button class={classes} {onclick}>{bus.name.clone()}</button>
            }
        });

        let controls = [direction_button(Direction::Input)]
            .into_iter()
            .chain(buses)
            .chain([direction_button(Direction::Output)]);

        let config_modal = self.config_target.map(|target| {
            let on_close = ctx.link().callback(|_| Msg::CloseConfig);

            html! {
                <ConfigModal {target} {on_close} />
            }
        });

        html! {
            <workspace>
                <div class="btn-group">
                    <span class="btn btn-input disabled">{"Knobs:"}</span>
                    {for controls}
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
