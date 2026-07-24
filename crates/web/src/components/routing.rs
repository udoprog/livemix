use api::{BusId, ChannelMap, Direction, Link, PortId, SampleTarget};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::components::{LineLevels, TextLink, Toggle};
use crate::error::{Error, ErrorSink, Message};
use crate::{Global, Route};

pub(crate) enum Msg {
    SetWs(ws::Handle),
    SetGlobal(Global),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    SetLinkChannels(BusId, Link, ChannelMap),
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
    set_link_channels: ws::Request,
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
            set_link_channels: ws::Request::default(),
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
            Msg::SetLinkChannels(bus_id, link, channels) => {
                self.set_link_channels = self
                    .ws
                    .request()
                    .body(api::SetLinkChannelsRequest {
                        bus_id,
                        link,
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
            let bus_channels = bus.kind.channels();

            let content = html! {
                <div class="rows">
                    <h4>
                        <TextLink to={Route::BusRouting { bus_id }} title="Only show routes for bus">{bus.name.clone()}</TextLink>
                        {bus.kind.is_stereo().then(|| html! {
                            <span class="btn btn-input disabled" title="Routes through this bus carry two channels">{"stereo"}</span>
                        })}
                    </h4>

                    <section class="table table-routing">
                        <section class="table-row">
                            <section class="table-cell"></section>

                            {for outputs.iter().map(|&(to, to_channel)| {
                                html! {
                                    <section class="table-cell column-header">
                                        <section class="rows">
                                            <TextLink
                                                to={Route::PortRouting { direction: Direction::Output, port_id: to.id }}
                                                class="port-color"
                                                style={to.color.border_style()}
                                                title={format!("Only show all routes related to `{}`", to.name)}>
                                                {to.channel_label(to_channel)}
                                            </TextLink>

                                            <LineLevels
                                                class="vertical-adjust"
                                                target={SampleTarget::Port { id: to.id }}
                                                channel={to_channel} />
                                        </section>
                                    </section>
                                }
                            })}
                        </section>

                        {for inputs.iter().map(|&(from, from_channel)| {
                            let from_id = from.id;

                            html! {
                                <section class="table-row">
                                    <section class="table-cell row-header">
                                        <section class="rows">
                                            <TextLink
                                                to={Route::PortRouting { direction: Direction::Input, port_id: from.id }}
                                                class="port-color"
                                                style={from.color.border_style()}
                                                title={format!("Only show all routes related to `{}`", from.name)}>
                                                {from.channel_label(from_channel)}
                                            </TextLink>

                                            <LineLevels
                                                target={SampleTarget::Port { id: from_id }}
                                                channel={from_channel} />
                                        </section>
                                    </section>

                                    {for outputs.iter().map(|&(to, to_channel)| {
                                        let link = Link::new(from_id, to.id);
                                        let state = bus.links.get(&link);

                                        // The assignments as the grid shows them: a
                                        // route nobody has touched shows the natural
                                        // fold through the bus, and one that is off
                                        // shows nothing at all.
                                        let shown = match state {
                                            Some(l) if l.enabled => l.channels.delivery(
                                                from.kind.channels(),
                                                bus_channels,
                                                to.kind.channels(),
                                            ),
                                            _ => ChannelMap::NONE,
                                        };

                                        let checked = shown.get(from_channel, to_channel);

                                        // Ticking the first cell of an unused route
                                        // brings it into the mix; unticking its last
                                        // one takes it back out.
                                        let channels = shown.with(from_channel, to_channel, !checked);

                                        let onclick = ctx.link().callback(move |()| {
                                            Msg::SetLinkChannels(bus_id, link, channels)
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
