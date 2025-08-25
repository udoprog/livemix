use std::collections::{HashMap, HashSet};

use api::{AuxPort, Channel, Color, ControlTarget, Direction, PortUuid};
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::components::control_groups::GroupSelect;
use crate::components::{
    ButtonLink, ControlGroupBadge, ControlGroupButton, ControlGroupMenu, LineLevels,
};
use crate::{Global, Route};

pub(crate) enum Msg {
    WebSocketError(ws::Error),
    SetWs(ws::Handle),
    SetGlobal(Global),
    AddPort(Direction, SavePort),
    OnAddPort(ws::Packet<api::AddPort>),
    UpdatePort(PortUuid, SavePort),
    ToggleUpdatePort(PortUuid, bool),
    RemovePort(Direction, PortUuid),
    ReorderPort(Direction, PortUuid, i32),
    OnRemovePort(ws::Packet<api::RemovePort>),
    OnRenamePort(ws::Packet<api::UpdatePort>),
    OnReorderPort(ws::Packet<api::ReorderPort>),
    ToggleControlGroupMenu(PortUuid, bool, Option<(i32, i32)>),
    AssignToGroup(PortUuid, GroupSelect),
    OnCreateControlGroup(ws::Packet<api::CreateControlGroup>),
    OnUpdateControlGroup(ws::Packet<api::UpdateControlGroup>),
    OnRemoveControlGroup(ws::Packet<api::RemoveControlGroup>),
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

pub(crate) struct Ports {
    edited: HashSet<PortUuid>,
    control_group_menus_open: HashSet<PortUuid>,
    menu_coordinates: HashMap<PortUuid, (i32, i32)>,
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    global: Global,
    _global_handle: ContextHandle<Global>,
    add_port: ws::Request<api::AddPort>,
    update_port: ws::Request<api::UpdatePort>,
    remove_port: ws::Request<api::RemovePort>,
    reorder_port: ws::Request<api::ReorderPort>,
    create_control_group: ws::Request<api::CreateControlGroup>,
    update_control_group: ws::Request<api::UpdateControlGroup>,
    remove_control_group: ws::Request<api::RemoveControlGroup>,
}

impl Component for Ports {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (ws, _ws_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetWs))
            .expect_throw("missing ws");

        let (global, _state_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobal))
            .expect_throw("missing global");

        Self {
            edited: HashSet::new(),
            control_group_menus_open: HashSet::new(),
            menu_coordinates: HashMap::new(),
            ws,
            _ws_handle: _ws_handle,
            global,
            _global_handle: _state_handle,
            add_port: ws::Request::empty(),
            update_port: ws::Request::empty(),
            remove_port: ws::Request::empty(),
            reorder_port: ws::Request::empty(),
            create_control_group: ws::Request::empty(),
            update_control_group: ws::Request::empty(),
            remove_control_group: ws::Request::empty(),
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old_props: &Self::Properties) -> bool {
        ctx.props().ready != old_props.ready
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::WebSocketError(error) => {
                ctx.props().onwebsocketerror.emit(error);
                false
            }
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetWs(ws) => {
                self.ws = ws;
                false
            }
            Msg::AddPort(direction, port) => {
                self.add_port = self.ws.request(
                    ctx,
                    api::AddPortRequest {
                        direction,
                        name: &port.name,
                        channel: port.channel,
                        color: port.color,
                    },
                    Msg::OnAddPort,
                );
                true
            }
            Msg::OnAddPort(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::UpdatePort(port_id, port) => {
                self.update_port = self.ws.request(
                    ctx,
                    api::UpdatePortRequest {
                        port_id,
                        name: &port.name,
                        channel: port.channel,
                        color: port.color,
                    },
                    Msg::OnRenamePort,
                );

                self.edited.remove(&port_id);
                true
            }
            Msg::ToggleUpdatePort(port_id, edit) => {
                if edit {
                    self.edited.insert(port_id);
                } else {
                    self.edited.remove(&port_id);
                }

                true
            }
            Msg::RemovePort(direction, port_id) => {
                self.remove_port = self.ws.request(
                    ctx,
                    api::RemovePortRequest { direction, port_id },
                    Msg::OnRemovePort,
                );
                true
            }
            Msg::ReorderPort(direction, port_id, delta) => {
                self.reorder_port = self.ws.request(
                    ctx,
                    api::ReorderPortRequest {
                        direction,
                        port_id,
                        delta,
                    },
                    Msg::OnReorderPort,
                );

                true
            }
            Msg::OnRemovePort(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::OnRenamePort(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::OnReorderPort(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::ToggleControlGroupMenu(port_id, open, coordinates) => {
                if open {
                    self.control_group_menus_open.insert(port_id);
                    if let Some(coords) = coordinates {
                        self.menu_coordinates.insert(port_id, coords);
                    }
                } else {
                    self.control_group_menus_open.remove(&port_id);
                    self.menu_coordinates.remove(&port_id);
                }

                true
            }
            Msg::AssignToGroup(port_id, group_select) => {
                let target = ControlTarget::Port { id: port_id };

                match group_select {
                    GroupSelect::New => {
                        self.create_control_group = self.ws.request(
                            ctx,
                            api::CreateControlGroupRequest { target },
                            Msg::OnCreateControlGroup,
                        );
                    }
                    GroupSelect::Toggle(group_id) => {
                        let target = ControlTarget::Port { id: port_id };
                        let groups = self.global.control_groups().borrow();
                        let current_groups = groups.groups_of(target);
                        let is_assigned = current_groups.contains(&group_id);

                        let action = if is_assigned {
                            api::ControlGroupAction::Unassign
                        } else {
                            api::ControlGroupAction::Assign
                        };

                        self.update_control_group = self.ws.request(
                            ctx,
                            api::UpdateControlGroupRequest {
                                group_id,
                                target,
                                action,
                            },
                            Msg::OnUpdateControlGroup,
                        );
                    }
                    GroupSelect::RemoveAll => {
                        self.remove_control_group = self.ws.request(
                            ctx,
                            api::RemoveControlGroupRequest { target },
                            Msg::OnRemoveControlGroup,
                        );
                        self.control_group_menus_open.remove(&port_id);
                    }
                }

                true
            }
            Msg::OnCreateControlGroup(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::OnUpdateControlGroup(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::OnRemoveControlGroup(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
        }
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let mut inner = VList::new();

        let ports = self.global.ports().borrow();

        for direction in [Direction::Input, Direction::Output] {
            let onaddport = ctx
                .link()
                .callback(move |port: SavePort| Msg::AddPort(direction, port));
            let length = ports.len();

            inner.push(html! {
                <div class="rows fill gap-sm">
                    <h4>{direction.long()}</h4>

                    {for ports.values().filter(|p| p.direction == direction).enumerate().map(|(index, port)| {
                        let port_id = port.id;
                        let edit = self.edited.contains(&port_id);

                        let left;
                        let mut right = None;

                        if edit {
                            let onsave = ctx.link().callback(move |port| {
                                Msg::UpdatePort(port_id, port)
                            });

                            let onreorder = ctx.link().callback(move |delta| Msg::ReorderPort(direction, port_id, delta));
                            let oncancel = ctx.link().callback(move |_| Msg::ToggleUpdatePort(port_id, false));

                            left = html! {
                                <UpdatePort
                                    {onsave}
                                    name={port.name.clone()}
                                    {direction}
                                    channel={port.channel}
                                    color={port.color}
                                    {index}
                                    {length}
                                    edited={true}
                                    {onreorder}
                                    {oncancel} />
                            };
                        } else {
                            let onreorder = ctx.link().callback(move |delta| Msg::ReorderPort(direction, port_id, delta));

                            let onremove = ctx.link().callback(move |()| {
                                Msg::RemovePort(direction, port_id)
                            });

                            let onedit = ctx.link().callback(move |()| Msg::ToggleUpdatePort(port_id, true));
                            let onedit2 = onedit.reform(|_: MouseEvent| ());

                            left = html! {
                                <section class="rows gap-sm">
                                    <span class="link text-block text-block-sm port-color" style={port.color.border_style()} title="Click to edit" onclick={onedit2}>{port.name.clone()}</span>
                                    {render_control_group_ui(ctx, port_id, self.control_group_menus_open.contains(&port_id), self.menu_coordinates.get(&port_id).copied())}
                                </section>
                            };

                            right = Some(html! {
                                <>
                                    <section class="table-fill"></section>
                                    <section class="table-cell">
                                        <section class="columns gap-xs">
                                            <section class="btn-group">
                                                <PortButtons {direction} port_id={port.id} {onedit} {onremove} />
                                            </section>
                                            <ReorderPort {index} {length} {onreorder} />
                                        </section>
                                    </section>
                                </>
                            });
                        };

                        html! {
                            <>
                                <div key={port.id} class="port columns gap-sm table">
                                    <section class="table-cell rows">
                                        {left}
                                    </section>
                                    {right}
                                </div>

                                <LineLevels {port_id} />
                            </>
                        }
                    })}

                    <div>
                        <AddPort {onaddport} {direction} {length} />
                    </div>

                    {ports.is_empty().then(|| html! {
                        <div>
                            <span class="text btn-warning">{"No ports"}</span>
                        </div>
                    })}
                </div>
            });
        }

        html! {
            <div class="columns gap page">
                {inner}
            </div>
        }
    }
}

#[derive(Properties, Clone, PartialEq)]
struct PortButtonProps {
    direction: Direction,
    port_id: PortUuid,
    onedit: Callback<()>,
    onremove: Callback<()>,
}

#[function_component]
fn PortButtons(props: &PortButtonProps) -> Html {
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
    let direction = props.direction;
    let port_id = props.port_id;

    html! {
        <>
        <span class="btn btn-sm" onclick={onedit} title="Edit port">{"Edit ✎"}</span>
        <div class="btn btn-sm" onclick={onremove} title="Remove port (requires confirmation)">{"Remove"}</div>
        <ButtonLink to={Route::PortRouting { direction, port_id: port_id }} class={"btn-sm"} title="See routes for port">{"Routes ⟗"}</ButtonLink>
        </>
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct UpdatePortProps {
    pub(crate) name: String,
    pub(crate) direction: Direction,
    pub(crate) channel: Channel,
    #[prop_or_default]
    pub(crate) color: Color,
    pub(crate) edited: bool,
    pub(crate) length: usize,
    pub(crate) onsave: Callback<SavePort>,
    pub(crate) oncancel: Callback<()>,
    #[prop_or_default]
    pub(crate) index: Option<usize>,
    #[prop_or_default]
    pub(crate) onreorder: Option<Callback<i32>>,
}

#[function_component]
pub(crate) fn UpdatePort(props: &UpdatePortProps) -> Html {
    let value = use_mut_ref(|| SavePort {
        name: props.name.clone(),
        channel: props.channel.clone(),
        color: props.color,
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

    let onchangechannel = Callback::from({
        let value = value.clone();
        let direction = props.direction;

        move |channel: Channel| {
            let mut v = value.borrow_mut();
            v.channel = channel;

            if !v.edited {
                if channel == Channel::Mono {
                    v.name = format!("{}{length}", direction.port_name());
                } else {
                    v.name = format!("{}{length}_{}", direction.port_name(), channel.as_repr());
                }
            }
        }
    });

    let index = props.index;

    let onreorder = props.onreorder.clone().and_then(move |onreorder| {
        let index = index?;
        Some(html!(<ReorderPort {index} {length} {onreorder} />))
    });

    let oncancel = props.oncancel.reform(|_| ());

    let onchangecolor = Callback::from({
        let value = value.clone();

        move |e: Event| {
            let mut v = value.borrow_mut();
            let input = e.target_unchecked_into::<HtmlInputElement>();

            if let Ok(color) = str::parse(&input.value()) {
                v.color = color;
                v.edited = true;
            }
        }
    });

    let value = value.borrow();

    html!(
        <section class="rows gap-xs">
            <section class="columns gap-xs">
            <section class="inline-form fill">
                <input class="input input-sm fill" type="text" value={value.name.clone()} {oninput} {onkeydown} />
                <span class="btn btn-sm btn-primary" onclick={onsave}>{"Save"}</span>
                <span class="btn btn-sm" onclick={oncancel}>{"Cancel"}</span>
            </section>
            {onreorder}
            </section>
            <section class="inline-form">
                <span class="btn btn-xs btn-input disabled inline-label">{"Channel:"}</span>
                <ChannelSelect class="btn btn-xs btn-channel" value={value.channel} onchange={onchangechannel} />
            </section>
            <section class="inline-form">
                <span class="btn btn-xs btn-input disabled inline-label">{"Color:"}</span>
                <input class="input input-xs" type="color" onchange={onchangecolor} value={value.color.to_string()} />
            </section>
        </section>
    )
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct ReorderPortProps {
    pub(crate) index: usize,
    pub(crate) length: usize,
    #[prop_or_default]
    pub(crate) onreorder: Callback<i32>,
}

#[function_component]
pub(crate) fn ReorderPort(props: &ReorderPortProps) -> Html {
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
pub(crate) struct SavePort {
    pub(crate) name: String,
    pub(crate) channel: Channel,
    pub(crate) color: Color,
    pub(crate) edited: bool,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct AddPortProps {
    pub(crate) onaddport: Callback<SavePort>,
    pub(crate) direction: Direction,
    pub(crate) length: usize,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component]
pub(crate) fn AddPort(props: &AddPortProps) -> Html {
    let state = use_state_eq(|| false);

    if *state {
        let onsave = props.onaddport.reform({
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

        let base = props.direction.port_name();
        let length = props.length;

        html! {
            <UpdatePort
                name={format!("{base}_{length}")}
                direction={props.direction}
                channel={Channel::Mono}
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
            <button class="btn btn-sm btn-primary" {onclick}>{"+port"}</button>
        }
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct ChannelSelectProps {
    pub(crate) onchange: Callback<Channel>,
    pub(crate) value: Channel,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[derive(Debug, Clone, Copy)]
pub enum Element<'a> {
    Channel(Channel),
    Aux,
    Category(&'a str, &'a [Element<'a>]),
}

pub const FRONT: &[Element<'static>] = &[
    Element::Channel(Channel::FrontLeft),
    Element::Channel(Channel::FrontRight),
    Element::Channel(Channel::FrontCenter),
    Element::Channel(Channel::FrontLeftCenter),
    Element::Channel(Channel::FrontRightCenter),
    Element::Channel(Channel::FrontLeftWide),
    Element::Channel(Channel::FrontRightWide),
    Element::Channel(Channel::FrontLeftHigh),
    Element::Channel(Channel::FrontCenterHigh),
    Element::Channel(Channel::FrontRightHigh),
];

pub const SIDE: &[Element<'static>] = &[
    Element::Channel(Channel::SideLeft),
    Element::Channel(Channel::SideRight),
];

pub const REAR: &[Element<'_>] = &[
    Element::Channel(Channel::RearLeft),
    Element::Channel(Channel::RearRight),
    Element::Channel(Channel::RearLeftCenter),
    Element::Channel(Channel::RearRightCenter),
];

pub const TOP: &[Element<'_>] = &[
    Element::Channel(Channel::TopCenter),
    Element::Channel(Channel::TopFrontLeft),
    Element::Channel(Channel::TopFrontCenter),
    Element::Channel(Channel::TopFrontRight),
    Element::Channel(Channel::TopRightLeft),
    Element::Channel(Channel::TopRightightCenter),
    Element::Channel(Channel::TopRightRight),
    Element::Channel(Channel::TopFrontLeftCenter),
    Element::Channel(Channel::TopFrontRightCenter),
    Element::Channel(Channel::TopSideLeft),
    Element::Channel(Channel::TopSideRight),
];

pub const BOTTOM: &[Element<'_>] = &[
    Element::Channel(Channel::BottomCenter),
    Element::Channel(Channel::BottomLeftCenter),
    Element::Channel(Channel::BottomRightCenter),
];

pub const LFE: &[Element<'_>] = &[
    Element::Channel(Channel::LFE),
    Element::Channel(Channel::LFE2),
    Element::Channel(Channel::LeftLFE),
    Element::Channel(Channel::RightLFE),
];

pub const OTHER: &[Element<'static>] = &[
    Element::Category("Front", FRONT),
    Element::Category("Side", SIDE),
    Element::Category("Rear", REAR),
    Element::Category("Top", TOP),
    Element::Category("Bottom", BOTTOM),
    Element::Category("LFE", LFE),
    Element::Aux,
];

pub const BASE: &[Element<'static>] = &[
    Element::Channel(Channel::Unknown),
    Element::Channel(Channel::Silent),
    Element::Channel(Channel::Mono),
    Element::Channel(Channel::FrontLeft),
    Element::Channel(Channel::FrontRight),
    Element::Category("Other", OTHER),
];

#[function_component]
pub(crate) fn ChannelSelect(props: &ChannelSelectProps) -> Html {
    let parents = use_mut_ref(|| Vec::new());
    let this = use_mut_ref(|| BASE);

    let current = &**this.borrow();

    let mut html = VList::new();

    if let Some(back) = parents.borrow().last().copied() {
        let mut class = props.class.clone();
        class.push("btn-warning");

        let onclick = Callback::from({
            let this = this.clone();
            let parents = parents.clone();

            move |_| {
                *this.borrow_mut() = back;
                parents.borrow_mut().pop();
            }
        });

        html.push(html! {
            <section {class} {onclick}>{"Back"}</section>
        });
    } else {
        if !current
            .iter()
            .any(|e| matches!(*e, Element::Channel(c) if c == props.value))
        {
            let mut class = props.class.clone();
            class.push("btn-primary");
            class.push("active");

            html.push(html! {
                <section {class}>{props.value.as_repr()}</section>
            });
        }
    }

    for category in current {
        match *category {
            Element::Channel(channel) => {
                let class = props.class.clone();

                let onclick = props.onchange.reform({
                    let this = this.clone();
                    let parents = parents.clone();

                    move |_| {
                        *this.borrow_mut() = BASE;
                        parents.borrow_mut().clear();
                        channel
                    }
                });

                let title = channel.title();

                html.push(html! {
                    <section class={classes!(class.clone(), (props.value == channel).then_some("active"))} {onclick} {title}>
                        {channel.as_repr()}
                    </section>
                });
            }
            Element::Aux => {
                let class = classes!(
                    "btn",
                    "btn-xs",
                    (matches!(props.value, Channel::Aux(..))).then_some("active"),
                    "disabled",
                );

                let onkeydown = Callback::from({
                    let this = this.clone();
                    let parents = parents.clone();

                    move |e: KeyboardEvent| {
                        if e.key().eq_ignore_ascii_case("enter") {
                            *this.borrow_mut() = BASE;
                            parents.borrow_mut().clear();
                        }
                    }
                });

                let oninput = props.onchange.reform(move |e: InputEvent| {
                    let input: HtmlInputElement = e.target_unchecked_into();

                    match input.value().parse::<AuxPort>() {
                        Ok(value) => Channel::Aux(value),
                        Err(..) => Channel::Unknown,
                    }
                });

                let value = match props.value {
                    Channel::Aux(value) => value.to_string(),
                    _ => String::new(),
                };

                html.push(html! {
                    <>
                        <section {class}>{"Aux:"}</section>
                        <input class="input input-xs input-narrow" type="text" {onkeydown} {oninput} {value} />
                    </>
                });
            }
            Element::Category(title, category) => {
                let mut class = props.class.clone();
                class.push("btn-primary");

                let onclick = Callback::from({
                    let this = this.clone();
                    let parents = parents.clone();

                    move |_| {
                        *this.borrow_mut() = category;
                        parents.borrow_mut().push(current);
                    }
                });

                html.push(html! {
                    <section {class} {onclick}>{title}</section>
                });
            }
        }
    }

    html.into()
}

fn render_control_group_ui(
    ctx: &Context<Ports>,
    port_id: PortUuid,
    open: bool,
    coordinates: Option<(i32, i32)>,
) -> Html {
    let target = ControlTarget::Port { id: port_id };

    let onclick = ctx.link().callback(move |e: MouseEvent| {
        let coordinates = Some((e.client_x(), e.client_y()));
        Msg::ToggleControlGroupMenu(port_id, !open, coordinates)
    });

    let onclose = ctx
        .link()
        .callback(move |_| Msg::ToggleControlGroupMenu(port_id, false, None));

    let ongroupselect = ctx
        .link()
        .callback(move |group_select: GroupSelect| Msg::AssignToGroup(port_id, group_select));

    html! {
        <div class="control-group-section">
            <ControlGroupBadge {target} />
            <ControlGroupButton {target} {onclick} />
            <ControlGroupMenu
                {target}
                {open}
                {ongroupselect}
                {onclose}
                {coordinates}
            />
        </div>
    }
}
