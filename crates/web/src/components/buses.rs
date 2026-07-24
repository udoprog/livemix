use std::collections::HashSet;

use api::{BusId, Kind};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::{ButtonLink, KindSelect};
use crate::error::{Error, ErrorSink, Message};
use crate::{Global, Route};

pub(crate) enum Msg {
    SetWs(ws::Handle),
    SetGlobal(Global),
    WebSocketError(ws::Error),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    AddBus(AddedBus),
    UpdateBus(BusId, AddedBus),
    ToggleUpdateBus(BusId, bool),
    RemoveBus(BusId),
    ReorderBus(BusId, i32),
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
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    edited: HashSet<BusId>,
    add_bus: ws::Request,
    update_bus: ws::Request,
    remove_bus: ws::Request,
    reorder_bus: ws::Request,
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
            edited: HashSet::new(),
            add_bus: ws::Request::default(),
            remove_bus: ws::Request::default(),
            update_bus: ws::Request::default(),
            reorder_bus: ws::Request::default(),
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
                self.errors.emit(Error::from(error));
                false
            }
            Msg::OnResponse(response) => match self.try_update(Msg::OnResponse(response)) {
                Ok(()) => false,
                Err(error) => {
                    self.errors.emit(error);
                    false
                }
            },
            Msg::AddBus(bus) => {
                self.add_bus = self
                    .ws
                    .request()
                    .body(api::AddBusRequest {
                        name: &bus.name,
                        kind: bus.kind,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                true
            }
            Msg::UpdateBus(bus_id, bus) => {
                self.update_bus = self
                    .ws
                    .request()
                    .body(api::UpdateBusRequest {
                        bus_id,
                        name: &bus.name,
                        kind: bus.kind,
                    })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                self.edited.remove(&bus_id);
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
                self.remove_bus = self
                    .ws
                    .request()
                    .body(api::RemoveBusRequest { bus_id })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();
                true
            }
            Msg::ReorderBus(bus_id, delta) => {
                self.reorder_bus = self
                    .ws
                    .request()
                    .body(api::ReorderBusRequest { bus_id, delta })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let buses = self.global.buses().borrow();
        let length = buses.len();

        let onaddbus = ctx.link().callback(move |bus: AddedBus| Msg::AddBus(bus));

        html! {
            <div class="page">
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
                                kind={bus.kind}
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
                                    <section class="columns">
                                        <section class="btn-group">
                                            <BusButtons bus_id={bus.id} {onedit} {onremove} />
                                        </section>
                                        <ReorderBus {index} {length} {onreorder} />
                                    </section>
                                </section>
                            </>
                        });

                        html! {
                            <section class="rows">
                                <section class="columns columns-center">
                                    <span class="bus-name link text-block text-block-sm" title="Click to edit" onclick={onedit2}>{bus.name.clone()}</span>
                                    {bus.kind.is_stereo().then(|| html! {
                                        <span class="btn btn-input disabled" title="Every route through this bus carries two channels">{"stereo"}</span>
                                    })}
                                </section>
                            </section>
                        }
                    };

                    html! {
                        <>
                            <div key={bus.id} class="bus columns">
                                <section class="rows">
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
                        <span class="btn btn-warning">{"No buses"}</span>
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

impl Buses {
    fn try_update(&self, msg: Msg) -> Result<(), Error> {
        let Msg::OnResponse(response) = msg else {
            unreachable!("only response messages are fallible")
        };
        let packet = response.map_err(|error| Error::new(Message::UpdatingBus, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(Message::UpdatingBus, error))?;
        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(())
    }
}

#[derive(Properties, Clone, PartialEq)]
struct BusButtonProps {
    bus_id: BusId,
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
                <div class="btn btn-input">{"Remove?"}</div>
                <div class="btn btn-danger" onclick={onconfirm} title="Confirm">
                    <span class="icon trash"></span>
                </div>
                <div class="btn btn-primary" onclick={oncancel} title="Cancel">
                    <span class="icon x-mark"></span>
                </div>
            </>
        };
    }

    let onremove = Callback::from(move |_| remove.set(true));
    let onedit = props.onedit.reform(|_| ());
    let bus_id = props.bus_id;

    html! {
        <>
            <span class="btn" onclick={onedit} title="Edit bus">
                <span class="icon pencil"></span>
                <span>{"Edit"}</span>
            </span>
            <div class="btn" onclick={onremove} title="Remove bus (requires confirmation)">
                <span class="icon trash"></span>
                <span>{"Remove"}</span>
            </div>
            <ButtonLink to={Route::BusRouting { bus_id: bus_id }} title="See routes for bus">
                <span class="icon link"></span>
                <span>{"Routes"}</span>
            </ButtonLink>
        </>
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct UpdateBusProps {
    pub(crate) name: String,
    #[prop_or_default]
    pub(crate) kind: Kind,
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
        kind: props.kind,
        edited: props.edited,
    });

    // Held in state as well as in the mutable value so the toggle reflects the
    // click straight away.
    let kind = use_state_eq(|| props.kind);

    let onchangekind = Callback::from({
        let value = value.clone();
        let kind = kind.clone();

        move |next: Kind| {
            value.borrow_mut().kind = next;
            kind.set(next);
        }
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
        <section class="bus-update rows">
            <section class="columns">
            <section class="inline-form fill">
                <input class="bus-update-name input fill" type="text" value={value.name.clone()} {oninput} {onkeydown} />
                <span class="btn btn-primary" onclick={onsave}>{"Save"}</span>
                <span class="btn" onclick={oncancel}>{"Cancel"}</span>
            </section>
            {onreorder}
            </section>
            <section class="inline-form">
                <span class="btn btn-input disabled inline-label">{"Layout:"}</span>
                <KindSelect value={*kind} onchange={onchangekind} />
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
        let class = classes!("btn", (props.index == 0).then_some("disabled"));
        let onclick = onreorder(-1);
        html! {
            <span {class} {onclick}>
                <span class="icon arrow-up"></span>
            </span>
        }
    };

    let down = {
        let class = classes!(
            "btn",
            (props.index.saturating_add(1) >= props.length).then_some("disabled")
        );
        let onclick = onreorder(1);
        html! {
            <span {class} {onclick}>
                <span class="icon arrow-down"></span>
            </span>
        }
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
    pub(crate) kind: Kind,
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
                kind={Kind::Mono}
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
            <button class="btn btn-primary" {onclick}>{"+bus"}</button>
        }
    }
}
