use api::{BusId, ChannelMap, Direction, PortId, SampleTarget};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::components::{LineMeter, PortLink, Toggle};
use crate::error::{Error, ErrorSink, Message};
use crate::{Global, Route};

pub(crate) enum Msg {
    SetWs(ws::Handle),
    SetGlobal(Global),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    /// Reassign which source channels feed which bus channels.
    SetInputChannels(BusId, PortId, ChannelMap),
    /// Reassign which bus channels feed which destination channels.
    SetOutputChannels(BusId, PortId, ChannelMap),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
    #[prop_or_default]
    pub(crate) filter_from: PortId,
    #[prop_or_default]
    pub(crate) filter_to: PortId,
    #[prop_or_default]
    pub(crate) filter_bus: Option<BusId>,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

pub(crate) struct Routing {
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    global: Global,
    _global_handle: ContextHandle<Global>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    set_channels: ws::Request,
}

impl Component for Routing {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (ws, _ws_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetWs))
            .expect_throw("missing ws");

        let (global, _global_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobal))
            .expect_throw("missing global");
        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect_throw("missing error sink");

        Self {
            ws,
            _ws_handle,
            global,
            _global_handle,
            errors,
            _errors_handle,
            set_channels: ws::Request::default(),
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        ctx.props().ready != old.ready
            || ctx.props().filter_from != old.filter_from
            || ctx.props().filter_to != old.filter_to
            || ctx.props().filter_bus != old.filter_bus
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetWs(ws) => {
                self.ws = ws;
                true
            }
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::OnResponse(response) => match self.try_update(Msg::OnResponse(response)) {
                Ok(()) => false,
                Err(error) => {
                    self.errors.emit(error);
                    false
                }
            },
            Msg::SetInputChannels(bus_id, from_port, channels) => {
                self.set_channels = self
                    .ws
                    .request()
                    .body(api::SetBusInputChannelsRequest {
                        bus_id,
                        from_port,
                        channels,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
            Msg::SetOutputChannels(bus_id, to_port, channels) => {
                self.set_channels = self
                    .ws
                    .request()
                    .body(api::SetBusOutputChannelsRequest {
                        bus_id,
                        to_port,
                        channels,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
        }
    }

    #[inline]
    fn rendered(&mut self, ctx: &Context<Self>, _first_render: bool) {
        if ctx.props().ready {
            crate::e2e::page("page-routing");
        }
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();
        let filter_from = ctx.props().filter_from;
        let filter_to = ctx.props().filter_to;
        let filter_bus = ctx.props().filter_bus;

        // Both axes are expanded a channel at a time, so each side of a stereo
        // port is routed on its own — the same way the patchbay treats them.
        let inputs = ports
            .values()
            .filter(|p| p.direction == Direction::Input)
            .filter(|p| filter_from.is_empty() || p.id == filter_from)
            .flat_map(|p| p.channels().map(move |channel| (p, channel)))
            .collect::<Vec<_>>();

        let outputs = ports
            .values()
            .filter(|p| p.direction == Direction::Output)
            .filter(|p| filter_to.is_empty() || p.id == filter_to)
            .flat_map(|p| p.channels().map(move |channel| (p, channel)))
            .collect::<Vec<_>>();

        let buses = buses.values().flat_map(|bus| {
            if let Some(filter_bus) = filter_bus {
                if bus.id != filter_bus {
                    return None;
                }
            }

            let bus_id = bus.id;

            // A bus is routed a side at a time, so it gets a matrix per side:
            // sources onto its channels, then its channels onto destinations.
            // The two are independent — nothing about a source reaches a
            // destination except through the bus mix.
            let input_matrix = html! {
                <section class="table table-routing">
                    <section class="table-row">
                        <section class="table-cell corner">
                            <span class="btn btn-input disabled">{"in"}</span>
                        </section>

                        {for bus.channels().map(|bus_channel| html! {
                            <section class="table-cell column-header">
                                <section class="rows">
                                    <port style={bus.style.port_style()}>
                                        {bus.channel_label(bus_channel)}
                                    </port>

                                    <LineMeter
                                        class="vertical-adjust"
                                        target={SampleTarget::Bus { id: bus_id }}
                                        channel={bus_channel} />
                                </section>
                            </section>
                        })}
                    </section>

                    {for inputs.iter().map(|&(from, from_channel)| {
                        let from_id = from.id;
                        let shown = bus.input_delivery(from);

                        html! {
                            <section class="table-row">
                                <section class="table-cell row-header">
                                    <section class="rows">
                                        <PortLink
                                            to={Route::PortRouting { direction: Direction::Input, port_id: from_id }}
                                            style={from.style.port_style()}
                                            title={format!("Only show all routes related to `{}`", from.name)}>
                                            {from.channel_label(from_channel)}
                                        </PortLink>

                                        <LineMeter
                                            target={SampleTarget::Port { id: from_id }}
                                            channel={from_channel} />
                                    </section>
                                </section>

                                {for bus.channels().map(|bus_channel| {
                                    let checked = shown.get(from_channel, bus_channel);

                                    // Ticking the first cell of an unused route
                                    // brings it into the mix; unticking its last
                                    // one takes it back out.
                                    let channels = shown.with(from_channel, bus_channel, !checked);

                                    let onclick = ctx.link().callback(move |()| {
                                        Msg::SetInputChannels(bus_id, from_id, channels)
                                    });

                                    html! {
                                        <section class="table-cell middle route">
                                            <Toggle {checked} {onclick} />
                                        </section>
                                    }
                                })}
                            </section>
                        }
                    })}
                </section>
            };

            let output_matrix = html! {
                <section class="table table-routing">
                    <section class="table-row">
                        <section class="table-cell corner">
                            <span class="btn btn-input disabled">{"out"}</span>
                        </section>

                        {for outputs.iter().map(|&(to, to_channel)| html! {
                            <section class="table-cell column-header">
                                <section class="rows">
                                    <PortLink
                                        to={Route::PortRouting { direction: Direction::Output, port_id: to.id }}
                                        style={to.style.port_style()}
                                        title={format!("Only show all routes related to `{}`", to.name)}>
                                        {to.channel_label(to_channel)}
                                    </PortLink>

                                    <LineMeter
                                        class="vertical-adjust"
                                        target={SampleTarget::Port { id: to.id }}
                                        channel={to_channel} />
                                </section>
                            </section>
                        })}
                    </section>

                    {for bus.channels().map(|bus_channel| html! {
                        <section class="table-row">
                            <section class="table-cell row-header">
                                <section class="rows">
                                    <port style={bus.style.port_style()}>
                                        {bus.channel_label(bus_channel)}
                                    </port>

                                    <LineMeter
                                        target={SampleTarget::Bus { id: bus_id }}
                                        channel={bus_channel} />
                                </section>
                            </section>

                            {for outputs.iter().map(|&(to, to_channel)| {
                                let to_id = to.id;
                                let shown = bus.output_delivery(to);
                                let checked = shown.get(bus_channel, to_channel);
                                let channels = shown.with(bus_channel, to_channel, !checked);

                                let onclick = ctx.link().callback(move |()| {
                                    Msg::SetOutputChannels(bus_id, to_id, channels)
                                });

                                html! {
                                    <section class="table-cell middle route">
                                        <Toggle {checked} {onclick} />
                                    </section>
                                }
                            })}
                        </section>
                    })}
                </section>
            };

            let content = html! {
                <div class="rows">
                    <h4>
                        <PortLink to={Route::BusRouting { bus_id }} title="Only show routes for bus">{bus.name.clone()}</PortLink>

                        {bus.kind.is_stereo().then(|| html! {
                            <span class="btn btn-input disabled" title="This bus mixes two channels">{"stereo"}</span>
                        })}
                    </h4>

                    {input_matrix}
                    {output_matrix}
                </div>
            };

            Some(content)
        });

        html! {
            <div class="page">
                {for buses}
            </div>
        }
    }
}

impl Routing {
    fn try_update(&self, msg: Msg) -> Result<(), Error> {
        let Msg::OnResponse(response) = msg else {
            unreachable!("only response messages are fallible")
        };
        let packet = response.map_err(|error| Error::new(Message::UpdatingRouting, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(Message::UpdatingRouting, error))?;
        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(())
    }
}
