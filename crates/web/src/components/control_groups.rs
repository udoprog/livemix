//! Control groups: which faders move together, and who else moves with them.
//!
//! There are two views of the same thing here, and they are deliberately split.
//! [`ControlGroups`] is where the assignment is *made*, and lives in the
//! target's settings dialog alongside everything else that is set once and then
//! left alone. [`ControlGroupMembers`] is where it is *read*, on the strip
//! itself, and is never anything but a list: a fader that moves other faders has
//! to say which ones without being asked, because finding out by moving it is
//! the whole problem.

use std::collections::BTreeSet;
use std::fmt;

use api::{ControlGroupId, ControlTarget};
use musli_web::web03::prelude::*;
use yew::prelude::*;

use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::state::Global;

pub(crate) enum Msg {
    SetWs(ws::Handle),
    SetGlobal(Global),
    SetL10n(L10n),
    WebSocketError(ws::Error),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    Assign(GroupSelect),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum GroupSelect {
    New,
    Toggle(ControlGroupId, api::ControlGroupAction),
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

/// The assignment editor: every control group there is, which of them this
/// target belongs to, and the two buttons that make and unmake them.
pub(crate) struct ControlGroups {
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    create_control_group: ws::Request,
    update_control_group: ws::Request,
    remove_control_group: ws::Request,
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

        let (l10n, _l10n_handle) = ctx
            .link()
            .context::<L10n>(ctx.link().callback(Msg::SetL10n))
            .expect("missing l10n");

        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect("missing error sink");

        Self {
            ws,
            _ws_handle,
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            errors,
            _errors_handle,
            create_control_group: ws::Request::default(),
            update_control_group: ws::Request::default(),
            remove_control_group: ws::Request::default(),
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
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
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
            Msg::Assign(group_select) => {
                let target = ctx.props().target;

                match group_select {
                    GroupSelect::New => {
                        self.create_control_group = self
                            .ws
                            .request()
                            .body(api::CreateControlGroupRequest { target })
                            .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                            .send();
                    }
                    GroupSelect::Toggle(group_id, action) => {
                        self.update_control_group = self
                            .ws
                            .request()
                            .body(api::UpdateControlGroupRequest {
                                group_id,
                                target,
                                action,
                            })
                            .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                            .send();
                    }
                    GroupSelect::RemoveAll => {
                        self.remove_control_group = self
                            .ws
                            .request()
                            .body(api::RemoveControlGroupRequest { target })
                            .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                            .send();
                    }
                }

                true
            }
        }
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let target = ctx.props().target;
        let groups = self.global.control_groups().borrow();
        let assigned = groups.groups_of(target);

        let rows = groups.groups().iter().map(|(group_id, group)| {
            let group_id = *group_id;
            let is_assigned = assigned.contains(&group_id);

            let onclick = ctx.link().callback(move |_: MouseEvent| {
                let action = if is_assigned {
                    api::ControlGroupAction::Unassign
                } else {
                    api::ControlGroupAction::Assign
                };

                Msg::Assign(GroupSelect::Toggle(group_id, action))
            });

            html! {
                <section
                    class={classes!("group", "clickable", is_assigned.then_some("active"))}
                    data-test="control-group-item"
                    style={format!("--group-color: {}", group_color(group_id))}
                    {onclick}
                >
                    <span class="member-tokens">
                        {render_member_tokens(&self.global, &self.l10n, &group.targets, Some(target))}
                    </span>
                    if is_assigned {
                        <span class="icon check" />
                    }
                </section>
            }
        });

        let on_create = ctx
            .link()
            .callback(|_: MouseEvent| Msg::Assign(GroupSelect::New));

        // Only worth offering where there is more than one assignment to undo;
        // a single one is unassigned by clicking the group it is in.
        let remove_all = (assigned.len() > 1).then(|| {
            let onclick = ctx
                .link()
                .callback(|_: MouseEvent| Msg::Assign(GroupSelect::RemoveAll));

            html! {
                <span
                    class="btn btn-danger"
                    data-test="control-group-remove-all"
                    title={self.l10n.text("control-group-remove-all")}
                    {onclick}
                >
                    <span class="icon trash" />
                </span>
            }
        });

        html! {
            <control-group class="control-group-edit" data-test="control-group-menu">
                <div class="control-group-list">
                    { for rows }
                </div>

                <section class="btn-group">
                    <span
                        class="btn btn-primary"
                        data-test="control-group-new"
                        title={self.l10n.text("control-group-new")}
                        onclick={on_create}
                    >
                        <span class="icon folder-plus" />
                    </span>

                    {remove_all}
                </section>
            </control-group>
        }
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct MembersProps {
    pub(crate) target: ControlTarget,
}

/// What a strip says about the groups it is in: every one of them, with every
/// other member named.
///
/// Read-only and always open. Which faders a fader takes with it is not
/// something to go looking for behind a button; it is part of what the strip is.
#[function_component]
pub(crate) fn ControlGroupMembers(props: &MembersProps) -> Html {
    let global = use_context::<Global>().expect("missing global");
    let l10n = use_context::<L10n>().expect("missing l10n");
    let control_groups = global.control_groups();
    let groups = control_groups.borrow();

    let assigned = groups.groups_of(props.target);

    if assigned.is_empty() {
        return html! {};
    }

    let rows = assigned.iter().filter_map(|&group_id| {
        let group = groups.get(group_id)?;

        Some(html! {
            <section
                class="control-group-row"
                data-test="control-group-badge"
                style={format!("--group-color: {}", group_color(group_id))}
                title={l10n.msg(
                    "control-group-members",
                    &args([("count", group.targets.len().saturating_sub(1))]),
                )}
            >
                {render_member_tokens(&global, &l10n, &group.targets, Some(props.target))}
            </section>
        })
    });

    html! {
        <control-group class="control-group-members">
            { for rows }
        </control-group>
    }
}

impl ControlGroups {
    fn try_update(&self, msg: Msg) -> Result<(), Error> {
        let Msg::OnResponse(response) = msg else {
            unreachable!("only response messages are fallible")
        };
        let packet = response.map_err(|error| Error::new(Message::UpdatingControlGroups, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(Message::UpdatingControlGroups, error))?;
        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(())
    }
}

/// A group's members, named the short way, shared by the strip that reads them
/// and the dialog that assigns them.
///
/// `self_target` is the one being looked at, if any: the strip showing its own
/// groups marks itself in each, so the rest of the row reads as who else.
fn render_member_tokens(
    global: &Global,
    l10n: &L10n,
    members: &BTreeSet<ControlTarget>,
    self_target: Option<ControlTarget>,
) -> Html {
    let ports = global.ports().borrow();
    let buses = global.buses().borrow();

    let displayed = members.iter().map(|target| {
        let is_self = self_target == Some(*target);
        let classes = classes!("member-token", is_self.then_some("member-self"));

        match target {
            ControlTarget::Port { id } => {
                let name = ports.get(id).map(|p| p.name.as_str()).unwrap_or("?");
                let title = l10n.msg("control-group-port", &args([("name", name)]));

                html! {
                    <span class={classes!(classes, "port-token")} {title}>
                        {summarize(name).to_string()}
                    </span>
                }
            }
            ControlTarget::BusInput { bus, port } => {
                let name = buses.get(bus).map(|b| b.name.as_str()).unwrap_or("?");
                let from_port = ports.get(port).map(|p| p.name.as_str()).unwrap_or("?");
                let title = l10n.msg(
                    "control-group-bus-input",
                    &args([("bus", name), ("port", from_port)]),
                );

                html! {
                    <span class={classes!(classes, "bus-token")} {title}>
                        {summarize(from_port)}
                        <span class="icon arrow-right" />
                        {summarize(name)}
                    </span>
                }
            }
            ControlTarget::Bus { id } => {
                let name = buses.get(id).map(|b| b.name.as_str()).unwrap_or("?");
                let title = l10n.msg("control-group-bus", &args([("name", name)]));

                html! {
                    <span class={classes!(classes, "bus-token")} {title}>
                        {summarize(name).to_string()}
                    </span>
                }
            }
        }
    });

    html! {
        <span class="member-preview">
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

fn group_color(group_id: ControlGroupId) -> String {
    let uuid_str = group_id.to_string();
    let hash = uuid_str
        .chars()
        .fold(0u32, |acc, c| acc.wrapping_mul(31).wrapping_add(c as u32));
    let hue = hash % 360;
    format!("hsl({}, 45%, 45%)", hue)
}
