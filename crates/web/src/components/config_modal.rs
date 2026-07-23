use api::{BusId, Insertion, Link, PortId};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::Modal;

/// What a [`ConfigModal`] configures. Reused wherever a bus link or a port is
/// referenced, so any view can open the same dialog.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ConfigTarget {
    /// An input or output port.
    Port(PortId),
    /// A bus route from one port to another.
    BusLink(BusId, Link),
}

pub(crate) enum Msg {
    SetGlobal(Global),
    SetWs(ws::Handle),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    SetMeter(Insertion),
    SetInsertion(Insertion),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) target: ConfigTarget,
    pub(crate) on_close: Callback<()>,
}

pub(crate) struct ConfigModal {
    global: Global,
    _global_handle: ContextHandle<Global>,
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    request: ws::Request,
}

impl Component for ConfigModal {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobal))
            .expect_throw("missing global");

        let (ws, _ws_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetWs))
            .expect_throw("missing ws");

        Self {
            global,
            _global_handle,
            ws,
            _ws_handle,
            request: ws::Request::default(),
        }
    }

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
            Msg::OnResponse(Ok(_)) => false,
            Msg::OnResponse(Err(_)) => false,
            Msg::SetMeter(meter) => {
                self.request = match ctx.props().target {
                    ConfigTarget::Port(port_id) => self
                        .ws
                        .request()
                        .body(api::SetPortMeterRequest { port_id, meter })
                        .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                        .send(),
                    ConfigTarget::BusLink(bus_id, link) => self
                        .ws
                        .request()
                        .body(api::SetLinkMeterRequest {
                            bus_id,
                            link,
                            meter,
                        })
                        .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                        .send(),
                };

                false
            }
            Msg::SetInsertion(insertion) => {
                if let ConfigTarget::BusLink(bus_id, link) = ctx.props().target {
                    self.request = self
                        .ws
                        .request()
                        .body(api::SetLinkInsertionRequest {
                            bus_id,
                            link,
                            insertion,
                        })
                        .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                        .send();
                }

                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let (title, meter, insertion) = self.current(ctx);

        let on_meter = ctx.link().callback(Msg::SetMeter);

        let insertion_field = insertion.map(|insertion| {
            let on_insertion = ctx.link().callback(Msg::SetInsertion);

            html! {
                <div class="config-field">
                    <label class="config-label">{"Routing insertion"}</label>
                    {insertion_toggle(insertion, on_insertion)}
                    <span class="config-hint">
                        {"Pre-fader taps the source ahead of its fader; post-fader includes it."}
                    </span>
                </div>
            }
        });

        html! {
            <Modal title={title} on_close={ctx.props().on_close.clone()}>
                <div class="config-form">
                    <div class="config-field">
                        <label class="config-label">{"Meter & analyzer"}</label>
                        {insertion_toggle(meter, on_meter)}
                        <span class="config-hint">
                            {"Where the meter and spectrum tap the signal, relative to the fader."}
                        </span>
                    </div>

                    {insertion_field}
                </div>
            </Modal>
        }
    }
}

impl ConfigModal {
    /// Look up the dialog title and the target's current insertion settings.
    /// `insertion` is `None` for a port (routing insertion is bus-link only).
    fn current(&self, ctx: &Context<Self>) -> (AttrValue, Insertion, Option<Insertion>) {
        match ctx.props().target {
            ConfigTarget::Port(port_id) => {
                let ports = self.global.ports().borrow();

                let (title, meter) = match ports.get(&port_id) {
                    Some(p) => (AttrValue::from(p.name.clone()), p.meter),
                    None => (AttrValue::from("Port"), Insertion::default()),
                };

                (title, meter, None)
            }
            ConfigTarget::BusLink(bus_id, link) => {
                let buses = self.global.buses().borrow();
                let ports = self.global.ports().borrow();

                let bl = buses.get(&bus_id).and_then(|b| b.links.get(&link));
                let meter = bl.map(|l| l.meter).unwrap_or_default();
                let insertion = bl.map(|l| l.insertion).unwrap_or_default();

                let name = |id: PortId| ports.get(&id).map(|p| p.name.clone());
                let title = match (name(link.from), name(link.to)) {
                    (Some(from), Some(to)) => AttrValue::from(format!("{from} → {to}")),
                    _ => AttrValue::from("Route"),
                };

                (title, meter, Some(insertion))
            }
        }
    }
}

/// A pre/post-fader two-button toggle. `Unknown` renders as post-fader, matching
/// its runtime behavior.
fn insertion_toggle(current: Insertion, on_change: Callback<Insertion>) -> Html {
    let is_post = current.is_post_fader();

    let pre_classes = classes!("config-toggle", (!is_post).then_some("active"));
    let post_classes = classes!("config-toggle", is_post.then_some("active"));

    let on_pre = on_change.reform(|_: MouseEvent| Insertion::PreFader);
    let on_post = on_change.reform(|_: MouseEvent| Insertion::PostFader);

    html! {
        <div class="config-toggle-group">
            <button class={pre_classes} onclick={on_pre}>{"Pre-fader"}</button>
            <button class={post_classes} onclick={on_post}>{"Post-fader"}</button>
        </div>
    }
}
