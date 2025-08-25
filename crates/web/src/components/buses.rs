use std::collections::HashSet;

use api::BusUuid;
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::ButtonLink;
use crate::{Global, Route};

pub(crate) enum Msg {
    SetWs(ws::Handle),
    SetGlobal(Global),
    WebSocketError(ws::Error),
    AddBus(AddedBus),
    OnAddBus(ws::Packet<api::AddBus>),
    UpdateBus(BusUuid, AddedBus),
    OnUpdateBus(ws::Packet<api::UpdateBus>),
    ToggleUpdateBus(BusUuid, bool),
    RemoveBus(BusUuid),
    OnRemoveBus(ws::Packet<api::RemoveBus>),
    ReorderBus(BusUuid, i32),
    OnReorderBus(ws::Packet<api::ReorderBus>),
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(err: ws::Error) -> Self {
        Msg::WebSocketError(err)
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) onwebsocketerror: Callback<ws::Error>,
    pub(crate) ready: bool,
}

pub(crate) struct Buses {
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    global: Global,
    _global_handle: ContextHandle<Global>,
    edited: HashSet<BusUuid>,
    add_bus: ws::Request<api::AddBus>,
    update_bus: ws::Request<api::UpdateBus>,
    remove_bus: ws::Request<api::RemoveBus>,
    reorder_bus: ws::Request<api::ReorderBus>,
}

impl Component for Buses {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (ws, _ws_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetWs))
            .expect_throw("missing ws");

        let (global, _global_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobal))
            .expect_throw("missing global");

        Self {
            ws,
            _ws_handle,
            global,
            _global_handle,
            edited: HashSet::new(),
            add_bus: ws::Request::empty(),
            remove_bus: ws::Request::empty(),
            update_bus: ws::Request::empty(),
            reorder_bus: ws::Request::empty(),
        }
    }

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
            Msg::WebSocketError(error) => {
                ctx.props().onwebsocketerror.emit(error);
                false
            }
            Msg::AddBus(bus) => {
                self.add_bus =
                    self.ws
                        .request(ctx, api::AddBusRequest { name: &bus.name }, Msg::OnAddBus);
                true
            }
            Msg::OnAddBus(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                crate::e2e::trigger("on-add-bus");
                true
            }
            Msg::UpdateBus(bus_id, bus) => {
                self.update_bus = self.ws.request(
                    ctx,
                    api::UpdateBusRequest {
                        bus_id,
                        name: &bus.name,
                    },
                    Msg::OnUpdateBus,
                );

                self.edited.remove(&bus_id);
                true
            }
            Msg::OnUpdateBus(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                crate::e2e::trigger("on-update-bus");
                true
            }
            Msg::ToggleUpdateBus(bus_id, edit) => {
                if edit {
                    self.edited.insert(bus_id);
                } else {
                    self.edited.remove(&bus_id);
                }

                true
            }
            Msg::RemoveBus(bus_id) => {
                self.remove_bus =
                    self.ws
                        .request(ctx, api::RemoveBusRequest { bus_id }, Msg::OnRemoveBus);
                true
            }
            Msg::ReorderBus(bus_id, delta) => {
                self.reorder_bus = self.ws.request(
                    ctx,
                    api::ReorderBusRequest { bus_id, delta },
                    Msg::OnReorderBus,
                );

                true
            }
            Msg::OnRemoveBus(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::OnReorderBus(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let buses = self.global.buses().borrow();
        let length = buses.len();

        let onaddbus = ctx.link().callback(move |bus: AddedBus| Msg::AddBus(bus));

        html! {
            <div class="rows gap page">
                {for buses.values().enumerate().map(move |(index, bus)| {
                    let bus_id = bus.id;
                    let edit = self.edited.contains(&bus_id);

                    let mut right = None;

                    let left = if edit {
                        let onsave = ctx.link().callback(move |bus| {
                            Msg::UpdateBus(bus_id, bus)
                        });

                        let onreorder = ctx.link().callback(move |delta| Msg::ReorderBus(bus_id, delta));
                        let oncancel = ctx.link().callback(move |_| Msg::ToggleUpdateBus(bus_id, false));

                        html! {
                            <UpdateBus
                                {onsave}
                                name={bus.name.clone()}
                                {index}
                                {length}
                                {onreorder}
                                edited={true}
                                {oncancel} />
                        }
                    } else {
                        let onreorder = ctx.link().callback(move |delta| Msg::ReorderBus(bus_id, delta));

                        let onremove = ctx.link().callback(move |()| {
                            Msg::RemoveBus(bus_id)
                        });

                        let onedit = ctx.link().callback(move |()| Msg::ToggleUpdateBus(bus_id, true));
                        let onedit2 = onedit.reform(|_: MouseEvent| ());

                        right = Some(html! {
                            <>
                                <section class="table-fill"></section>
                                <section class="table-cell">
                                    <section class="columns gap-xs">
                                        <section class="btn-group">
                                            <BusButtons bus_id={bus.id} {onedit} {onremove} />
                                        </section>
                                        <ReorderBus {index} {length} {onreorder} />
                                    </section>
                                </section>
                            </>
                        });

                        html! {
                            <section class="rows gap-sm">
                                <span class="bus-name link text-block text-block-sm" title="Click to edit" onclick={onedit2}>{bus.name.clone()}</span>
                            </section>
                        }
                    };

                    html! {
                        <>
                            <div key={bus.id} class="bus columns gap-sm table">
                                <section class="table-cell rows">
                                    {left}
                                </section>
                                {right}
                            </div>
                        </>
                    }
                })}

                <div>
                    <AddBus {onaddbus} {length} />
                </div>

                {buses.is_empty().then(|| html! {
                    <div>
                        <span class="text btn-warning">{"No buses"}</span>
                    </div>
                })}
            </div>
        }
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if ctx.props().ready {
            crate::e2e::page("page-buses");
        }
    }
}

#[derive(Properties, Clone, PartialEq)]
struct BusButtonProps {
    bus_id: BusUuid,
    onedit: Callback<()>,
    onremove: Callback<()>,
}

#[function_component]
fn BusButtons(props: &BusButtonProps) -> Html {
    let remove = use_state_eq(|| false);

    if *remove {
        let onconfirm = props.onremove.reform({
            let remove = remove.clone();
            move |_| remove.set(false)
        });

        let oncancel = Callback::from(move |_| remove.set(false));

        return html! {
            <>
            <div class="btn btn-sm btn-input">{"Remove ?"}</div>
            <div class="btn btn-sm btn-danger" onclick={onconfirm} title="Confirm">{"✔"}</div>
            <div class="btn btn-sm btn-primary" onclick={oncancel} title="Cancel">{"🗙"}</div>
            </>
        };
    }

    let onremove = Callback::from(move |_| remove.set(true));
    let onedit = props.onedit.reform(|_| ());
    let bus_id = props.bus_id;

    html! {
        <>
        <span class="btn btn-sm" onclick={onedit} title="Edit bus">{"Edit ✎"}</span>
        <div class="btn btn-sm" onclick={onremove} title="Remove bus (requires confirmation)">{"Remove"}</div>
        <ButtonLink to={Route::BusRouting { bus_id: bus_id }} class={"btn-sm"} title="See routes for bus">{"Routes ⟗"}</ButtonLink>
        </>
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct UpdateBusProps {
    pub(crate) name: String,
    pub(crate) length: usize,
    pub(crate) edited: bool,
    pub(crate) onsave: Callback<AddedBus>,
    pub(crate) oncancel: Callback<()>,
    #[prop_or_default]
    pub(crate) index: Option<usize>,
    #[prop_or_default]
    pub(crate) onreorder: Option<Callback<i32>>,
}

#[function_component]
pub(crate) fn UpdateBus(props: &UpdateBusProps) -> Html {
    let value = use_mut_ref(|| AddedBus {
        name: props.name.clone(),
        edited: props.edited,
    });

    let oninput = Callback::from({
        let value = value.clone();

        move |e: InputEvent| {
            let input = e.target_unchecked_into::<HtmlInputElement>();
            let mut v = value.borrow_mut();
            v.name = input.value();
            v.edited = true;
        }
    });

    let onkeydown = Callback::from({
        let value = value.clone();
        let onsave = props.onsave.clone();

        move |e: KeyboardEvent| {
            if e.key().eq_ignore_ascii_case("enter") {
                onsave.emit(value.borrow().clone());
            }
        }
    });

    let onsave = props.onsave.reform({
        let value = value.clone();
        move |_| value.borrow().clone()
    });

    let length = props.length;
    let index = props.index;

    let onreorder = props.onreorder.clone().and_then(move |onreorder| {
        let index = index?;
        Some(html!(<ReorderBus {index} {length} {onreorder} />))
    });

    let oncancel = props.oncancel.reform(|_| ());

    let value = value.borrow();

    html!(
        <section class="bus-update rows gap-xs">
            <section class="columns gap-xs">
            <section class="inline-form fill">
                <input class="bus-update-name input input-sm fill" type="text" value={value.name.clone()} {oninput} {onkeydown} />
                <span class="bus-update-save btn btn-sm btn-primary" onclick={onsave}>{"Save"}</span>
                <span class="bus-update-cancel btn btn-sm" onclick={oncancel}>{"Cancel"}</span>
            </section>
            {onreorder}
            </section>
        </section>
    )
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct ReorderBusProps {
    pub(crate) index: usize,
    pub(crate) length: usize,
    #[prop_or_default]
    pub(crate) onreorder: Callback<i32>,
}

#[function_component]
pub(crate) fn ReorderBus(props: &ReorderBusProps) -> Html {
    let onreorder = |number: i32| props.onreorder.reform(move |_| number);

    let up = {
        let class = classes!(
            "btn",
            "btn-sm",
            "btn-symbol",
            (props.index == 0).then_some("disabled")
        );
        let onclick = onreorder(-1);
        html!(<span {class} {onclick}>{"🠉"}</span>)
    };

    let down = {
        let class = classes!(
            "btn",
            "btn-sm",
            "btn-symbol",
            (props.index.saturating_add(1) >= props.length).then_some("disabled")
        );
        let onclick = onreorder(1);
        html!(<span {class} {onclick}>{"🠋"}</span>)
    };

    html! {
        <section class="inline-form">
            {up}
            {down}
        </section>
    }
}

#[derive(PartialEq, Eq, Debug, Clone)]
pub(crate) struct AddedBus {
    pub(crate) name: String,
    pub(crate) edited: bool,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct AddBusProps {
    pub(crate) onaddbus: Callback<AddedBus>,
    pub(crate) length: usize,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component]
pub(crate) fn AddBus(props: &AddBusProps) -> Html {
    let state = use_state_eq(|| false);

    if *state {
        let onsave = props.onaddbus.reform({
            let state = state.clone();
            move |value| {
                state.set(false);
                value
            }
        });

        let oncancel = Callback::from({
            let state = state.clone();
            move |_| {
                state.set(false);
            }
        });

        let length = props.length;

        html! {
            <UpdateBus
                name={format!("bus{length}")}
                edited={false}
                {length}
                {onsave}
                {oncancel} />
        }
    } else {
        let onclick = Callback::from(move |_| {
            state.set(true);
        });

        html! {
            <button class="btn btn-sm btn-primary" {onclick}>{"+bus"}</button>
        }
    }
}
