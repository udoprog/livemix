use std::collections::BTreeSet;
use std::fmt;

use api::{ControlGroupUuid, ControlTarget};
use musli_web::yew021 as ws;
use yew::{prelude::*, virtual_dom::VList};

use crate::state::Global;

pub(crate) enum Msg {
    SetWs(ws::Handle),
    SetGlobal(Global),
    WebSocketError(ws::Error),
    ToggleMenu(bool, Option<(i32, i32)>),
    Assign(GroupSelect),
    OnCreate(ws::Packet<api::CreateControlGroup>),
    OnUpdate(ws::Packet<api::UpdateControlGroup>),
    OnRemove(ws::Packet<api::RemoveControlGroup>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum GroupSelect {
    New,
    Toggle(ControlGroupUuid),
    RemoveAll,
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(err: ws::Error) -> Self {
        Msg::WebSocketError(err)
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) target: ControlTarget,
    #[prop_or_default]
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

pub(crate) struct ControlGroups {
    open: bool,
    coordinates: Option<(i32, i32)>,
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    global: Global,
    _global_handle: ContextHandle<Global>,
    create_control_group: ws::Request<api::CreateControlGroup>,
    update_control_group: ws::Request<api::UpdateControlGroup>,
    remove_control_group: ws::Request<api::RemoveControlGroup>,
}

impl Component for ControlGroups {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (ws, _ws_handle) = ctx
            .link()
            .context::<ws::Handle>(ctx.link().callback(Msg::SetWs))
            .expect("missing websocket handle");

        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(ctx.link().callback(Msg::SetGlobal))
            .expect("missing global");

        Self {
            open: false,
            coordinates: None,
            ws,
            _ws_handle,
            global,
            _global_handle,
            create_control_group: ws::Request::empty(),
            update_control_group: ws::Request::empty(),
            remove_control_group: ws::Request::empty(),
        }
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetWs(ws) => {
                self.ws = ws;
                false
            }
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::WebSocketError(error) => {
                ctx.props().onwebsocketerror.emit(error);
                false
            }
            Msg::ToggleMenu(open, coordinates) => {
                self.open = open;
                self.coordinates = coordinates;
                true
            }
            Msg::Assign(group_select) => {
                let target = ctx.props().target;

                match group_select {
                    GroupSelect::New => {
                        self.create_control_group = self.ws.request(
                            ctx,
                            api::CreateControlGroupRequest { target },
                            Msg::OnCreate,
                        );
                    }
                    GroupSelect::Toggle(group_id) => {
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
                            Msg::OnUpdate,
                        );
                    }
                    GroupSelect::RemoveAll => {
                        self.remove_control_group = self.ws.request(
                            ctx,
                            api::RemoveControlGroupRequest { target },
                            Msg::OnRemove,
                        );
                        self.open = false;
                    }
                }

                true
            }
            Msg::OnCreate(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };
                crate::e2e::trigger("on-create-control-group");
                true
            }
            Msg::OnUpdate(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };
                crate::e2e::trigger("on-update-control-group");
                true
            }
            Msg::OnRemove(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };
                crate::e2e::trigger("on-remove-control-group");
                true
            }
        }
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let target = ctx.props().target;
        let open = self.open;
        let coordinates = self.coordinates;

        let onclick = ctx.link().callback(move |event: MouseEvent| {
            let coordinates = Some((event.client_x(), event.client_y()));
            Msg::ToggleMenu(!open, coordinates)
        });

        let onclose = ctx.link().callback(move |_| Msg::ToggleMenu(false, None));

        let ongroupselect = ctx.link().callback(Msg::Assign);

        html! {
            <div class="control-group-section">
                <ControlGroupBadge {target} />
                <ControlGroupButton {target} {onclick} />
                <ControlGroupMenu
                    {target}
                    {open}
                    {coordinates}
                    {ongroupselect}
                    {onclose}
                />
            </div>
        }
    }
}

#[derive(Properties, PartialEq)]
struct ControlGroupMenuProps {
    target: ControlTarget,
    open: bool,
    ongroupselect: Callback<GroupSelect>,
    onclose: Callback<()>,
    coordinates: Option<(i32, i32)>,
}

#[function_component(ControlGroupMenu)]
fn control_group_menu(props: &ControlGroupMenuProps) -> Html {
    let global = use_context::<Global>().expect("missing global");
    let control_groups = global.control_groups();
    let groups = control_groups.borrow();

    let current_group_ids = groups.groups_of(props.target);

    if !props.open {
        return html! {};
    }

    let on_group_select = props.ongroupselect.clone();
    let on_close = props.onclose.clone();

    let mut items = VList::new();

    items.push(html! {
        <header class="control-group-menu-item rows">
            <section class="control-group-menu-header">{"Control Groups"}</section>
            <section class="control-group-menu-subtitle">{"(click to toggle)"}</section>
        </header>
    });

    for (group_id, group) in groups.groups().iter() {
        let is_selected = current_group_ids.contains(group_id);
        let member_tokens = render_member_tokens(&global, &group.targets);

        let on_toggle = {
            let on_group_select = on_group_select.clone();
            let group_id = *group_id;
            Callback::from(move |_| {
                on_group_select.emit(GroupSelect::Toggle(group_id));
            })
        };

        let checkmark = is_selected.then(|| {
            html! {
                <span class="control-group-checkmark">{"✓"}</span>
            }
        });

        items.push(html! {
            <section class={classes!("control-group-menu-item", "columns", "clickable", is_selected.then_some("active"))} data-test="control-group-item" onclick={on_toggle}>
                <span class="control-group-member-tokens">{member_tokens}</span>
                {for checkmark}
            </section>
        });
    }

    let on_create = {
        let on_group_select = on_group_select.clone();
        Callback::from(move |_| {
            on_group_select.emit(GroupSelect::New);
        })
    };

    let mut remove_all = None;

    if current_group_ids.len() > 1 {
        let on_remove_all = {
            let on_group_select = on_group_select.clone();
            Callback::from(move |_| {
                on_group_select.emit(GroupSelect::RemoveAll);
            })
        };

        remove_all = Some(html! {
            <span class="btn btn-xs btn-danger" data-test="control-group-remove-all" title="Remove from all control groups" onclick={on_remove_all}>{"🗙"}</span>
        });
    }

    items.push(html! {
        <section class="control-group-menu-item rows">
            <section class="btn-group">
                <span class="btn btn-xs btn-primary" data-test="control-group-new" title="Add new control group" onclick={on_create}>{"new group"}</span>
                {remove_all}
            </section>
        </section>
    });

    let on_backdrop_click = {
        let on_close = on_close.clone();
        Callback::from(move |_| {
            on_close.emit(());
        })
    };

    let stop_propagation = Callback::from(|e: MouseEvent| {
        e.stop_propagation();
    });

    // Generate CSS custom properties for viewport-aware positioning
    let menu_style = if let Some((x, y)) = props.coordinates {
        format!(
            "--menu-anchor-x: {}px; --menu-anchor-y: {}px; --menu-offset-y: 4px;",
            x, y
        )
    } else {
        String::new()
    };

    html! {
        <>
            <section class="control-group-menu-backdrop" onclick={on_backdrop_click}></section>
            <section class="control-group-menu" data-test="control-group-menu" style={menu_style} onclick={stop_propagation}>
                {items}
            </section>
        </>
    }
}

#[derive(Properties, PartialEq)]
struct ControlGroupBadgeProps {
    target: ControlTarget,
}

#[function_component]
fn ControlGroupBadge(props: &ControlGroupBadgeProps) -> Html {
    let global = use_context::<Global>().expect("missing global");
    let control_groups = global.control_groups();
    let groups = control_groups.borrow();

    let group_ids = groups.groups_of(props.target);

    if group_ids.is_empty() {
        return html! {};
    }

    let badges: Vec<Html> = group_ids
        .iter()
        .take(3)
        .map(|&group_id| {
            let color = group_color(group_id);
            let count = groups.get(group_id).map(|g| g.targets.len()).unwrap_or(0);
            let title = format!("Control Group ({} members)", count);

            html! {
                <span
                    class="control-group-badge"
                    data-test="control-group-badge"
                    style={format!("background-color: {}", color)}
                    title={title}
                >
                    {"●"}
                </span>
            }
        })
        .collect();

    let overflow_count = group_ids.len().saturating_sub(3);
    let overflow_badge = if overflow_count > 0 {
        html! {
            <span class="control-group-badge" data-test="control-group-badge" title={format!("+{} more groups", overflow_count)}>
                {format!("+{}", overflow_count)}
            </span>
        }
    } else {
        html! {}
    };

    html! {
        <span class="control-group-section">
            { for badges }
            {overflow_badge}
        </span>
    }
}

#[derive(Properties, PartialEq)]
struct ControlGroupButtonProps {
    target: ControlTarget,
    onclick: Callback<MouseEvent>,
}

#[function_component]
fn ControlGroupButton(props: &ControlGroupButtonProps) -> Html {
    let onclick = {
        let on_click = props.onclick.clone();
        Callback::from(move |e: MouseEvent| on_click.emit(e))
    };

    html! {
        <button class="control-group-button" data-test="control-group-button" onclick={onclick} title="Manage control group">
            {"🔗"}
        </button>
    }
}

fn render_member_tokens(global: &Global, members: &BTreeSet<ControlTarget>) -> Html {
    let ports = global.ports().borrow();
    let buses = global.buses().borrow();

    let displayed = members.iter().map(|target| {
        match target {
            ControlTarget::Port { id } => {
                let name = ports.get(id).map(|p| p.name.as_str()).unwrap_or("?");

                html! {
                    <span class="control-group-member-token control-group-port-token" title={format!("Port: {}", name)}>
                        {summarize(name).to_string()}
                    </span>
                }
            }
            ControlTarget::BusLink { id, link } => {
                let name = buses.get(id).map(|b| b.name.as_str()).unwrap_or("?");
                let from_port = ports.get(&link.from).map(|p| p.name.as_str()).unwrap_or("?");
                let to_port = ports.get(&link.to).map(|p| p.name.as_str()).unwrap_or("?");

                html! {
                    <span class="control-group-member-token control-group-bus-token" title={format!("Bus '{}': {} → {}", name, from_port, to_port)}>
                        {format!("{}→{}", 
                            summarize(from_port),
                            summarize(to_port)
                        )}
                    </span>
                }
            }
        }
    });

    html! {
        <span class="control-group-member-preview">
            {for displayed}
        </span>
    }
}

struct Summarize<'a> {
    text: &'a str,
}

impl fmt::Display for Summarize<'_> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.text == "?" {
            return write!(f, "?");
        }

        let mut s = self.text;
        let mut numeric = false;
        let mut continuing_uppercase = false;

        loop {
            let Some(c) = s.chars().next() else {
                break;
            };

            if continuing_uppercase && c.is_uppercase() {
                write!(f, "{}", c.to_uppercase())?;
            } else if numeric {
                if c.is_numeric() {
                    let e = s.find(|c: char| !c.is_numeric()).unwrap_or(s.len());
                    write!(f, "{}", &s[..e])?;
                    s = &s[e..];
                    numeric = false;
                    continue;
                }

                if c.is_whitespace() || !c.is_alphabetic() {
                    numeric = false;
                }

                continuing_uppercase = false;
            } else if c.is_alphabetic() {
                write!(f, "{}", c.to_uppercase())?;
                numeric = true;
                continuing_uppercase = true;
            }

            s = &s[c.len_utf8()..];
        }

        Ok(())
    }
}

fn summarize(text: &str) -> Summarize<'_> {
    Summarize { text }
}

fn group_color(group_id: ControlGroupUuid) -> String {
    let uuid_str = group_id.to_string();
    let hash = uuid_str
        .chars()
        .fold(0u32, |acc, c| acc.wrapping_mul(31).wrapping_add(c as u32));
    let hue = hash % 360;
    format!("hsl({}, 45%, 45%)", hue)
}
