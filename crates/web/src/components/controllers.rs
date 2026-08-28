//! What the browser knows about the desk's control surfaces.
//!
//! **One answer, read by several windows.** The routing matrix asks whether a
//! port is a surface's; the traffic window and the mapping list ask which
//! surface a message belongs to; the controllers page asks for all of it. All
//! three were about to work it out separately, which is how one decision stops
//! being one — the same fault `midi_devices` was written to end.
//!
//! # A port is a control port because a connection says so
//!
//! There is no flag to read. A MIDI port named by some controller's connection
//! is that surface's; one named by none is an ordinary MIDI channel. Which side
//! it is on is the port's own direction, so nothing here stores a copy of it.

use std::collections::HashMap;
use std::rc::Rc;

use api::{Controller, ControllerId, Direction, MidiProtocol, PortId};
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::Global;
use crate::components::{
    Choice, ColorInput, LineMeter, Meter, Note, SampleSource, Select, Switch,
};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::Help;

/// Every controller this desk holds, in the user's own order.
///
/// Ordered here rather than by each caller: it is *their* arrangement, and a
/// list that reshuffled between windows would be two answers to one question.
/// Ties broken by the identifier so two unordered controllers keep a stable
/// order between redraws.
pub(crate) fn controllers(global: &Global) -> Vec<(ControllerId, Controller)> {
    let mut held = global
        .configs()
        .borrow()
        .iter()
        .filter_map(|(key, value)| Some((Controller::id_of(key)?, Controller::decode(value)?)))
        .collect::<Vec<_>>();

    held.sort_by(|a, b| a.1.order.cmp(&b.1.order).then_with(|| a.0.cmp(&b.0)));
    held
}

/// Which controllers read what arrives on one port, and how each reads it.
///
/// **Every one of them**, because a port may be joined to several and each
/// reads it its own way — which is what the protocol living on the connection
/// is for.
#[allow(dead_code, reason = "the controllers page and the traffic window are the callers, and are their own items")]
pub(crate) fn controllers_of(
    global: &Global,
    port: PortId,
) -> Vec<(ControllerId, Controller, MidiProtocol)> {
    controllers(global)
        .into_iter()
        .filter_map(|(id, held)| {
            let protocol = held.protocol_of(port)?;
            Some((id, held, protocol))
        })
        .collect()
}

/// Whether a surface is fed from another machine rather than from a port of
/// this desk.
///
/// **The one thing that makes an empty surface not a broken one.** A controller
/// with no connections is usually one somebody has made and not yet wired; one
/// that is *subscribed* has nothing local to be wired to, because what feeds it
/// arrives over a link. Anything that reads "joined to nothing" as a fault has
/// to ask this first.
pub(crate) fn is_subscribed(global: &Global, controller: ControllerId) -> bool {
    global.configs().borrow().iter().any(|(key, value)| {
        api::Subscription::id_of(key).is_some()
            && api::Subscription::decode(value).is_some_and(|held| held.local == controller)
    })
}

/// Whether any surface is joined to this port, which is the whole of what makes
/// it a control or feedback port.
pub(crate) fn is_connected(global: &Global, port: PortId) -> bool {
    controllers(global)
        .iter()
        .any(|(_, held)| held.protocol_of(port).is_some())
}

/// What one controller is joined to on one side of the desk.
///
/// `Input` is what it hears, `Output` what it is told on. Answered against the
/// ports rather than from the controller alone, because the side *is* the
/// port's direction.
#[allow(dead_code, reason = "the controllers page draws the two sides, and is its own item")]
pub(crate) fn side(
    global: &Global,
    held: &Controller,
    direction: Direction,
) -> Vec<(PortId, MidiProtocol)> {
    let ports = global.ports().borrow();

    held.connections
        .iter()
        .filter(|c| {
            ports
                .get(&c.port)
                .is_some_and(|port| port.direction == direction)
        })
        .map(|c| (c.port, c.protocol))
        .collect()
}

/// What to call a controller, wherever one is named without its row in hand.
///
/// What somebody called it, else the identifier — which is not a name and reads
/// like what it is, but a row with nothing in it is worse. There is no derived
/// middle answer the way a port has one: a surface is named by a person or not
/// at all, since what it is joined to may be several things or nothing.
pub(crate) fn label(id: ControllerId, held: &Controller) -> String {
    held.label(id)
}


/// Write one controller back, and tell everybody.
///
/// **Read, move one thing, write the whole row** — the shape every other
/// stored-setting editor here uses. Answers whether anything moved, so a press
/// that changes nothing is not a write and not a redraw.
pub(crate) fn edit(
    global: &Global,
    id: ControllerId,
    edit: impl FnOnce(&mut Controller) -> bool,
) -> bool {
    let mut held = global
        .configs()
        .borrow()
        .get(&Controller::key(id))
        .and_then(Controller::decode)
        .unwrap_or_default();

    if !edit(&mut held) {
        return false;
    }

    let Some(payload) = held.encode() else {
        return false;
    };

    global.set_config(Controller::key(id), payload, Controller::SCOPE);
    true
}

/// Make one, at the end of the user's order.
///
/// **Empty**, which is the whole of how one is made: a surface can be named
/// before its hardware is plugged in, and joining ports to it is a separate
/// gesture done here or on the routing matrix.
pub(crate) fn add(global: &Global) {
    let order = controllers(global)
        .last()
        .map(|(_, held)| held.order.saturating_add(1))
        .unwrap_or_default();

    let id = ControllerId::new(crate::ui::random_u64());

    let held = Controller {
        order,
        ..Controller::default()
    };

    if let Some(payload) = held.encode() {
        global.set_config(Controller::key(id), payload, Controller::SCOPE);
    }
}

/// Unmake one.
///
/// **Its ports stay on the desk.** A connection is a statement that a port is
/// this surface's, and taking the surface away unsays it — it does not unmake
/// the port, which is a thing of the desk that the routing matrix owns.
pub(crate) fn remove(global: &Global, id: ControllerId) {
    global.remove_config(Controller::key(id), Controller::SCOPE);
}

/// Join a port to a surface, or move an existing connection to another
/// protocol.
///
/// Moved rather than doubled: a second connection on one port would be the same
/// wire drawn twice, and taking one off would then look like nothing happened.
pub(crate) fn join(
    global: &Global,
    id: ControllerId,
    port: PortId,
    protocol: MidiProtocol,
) -> bool {
    edit(global, id, |held| {
        if let Some(held) = held.connections.iter_mut().find(|c| c.port == port) {
            if held.protocol == protocol {
                return false;
            }

            held.protocol = protocol;
            return true;
        }

        held.connections.push(api::Connection { port, protocol });
        true
    })
}

/// And take one off, which leaves the port where it is.
pub(crate) fn detach(global: &Global, id: ControllerId, port: PortId) -> bool {
    edit(global, id, |held| {
        let before = held.connections.len();
        held.connections.retain(|c| c.port != port);
        held.connections.len() != before
    })
}

/// What a press on the page asks for.
pub(crate) enum Msg {
    /// Something a row is drawn from moved: a controller, or a port it names.
    Changed,
    SetGlobal(Global),
    SetL10n(L10n),
    /// Make a surface. Empty, so it can be named before its hardware is there.
    Add,
    /// Unmake one. Its ports stay on the desk; see [`remove`].
    Remove(ControllerId),
    Rename(ControllerId, String),
    Recolor(ControllerId, api::Color),
    Share(ControllerId, bool),
    /// Join a port to a surface, or move a connection to another protocol.
    Join(ControllerId, PortId, MidiProtocol),
    /// And take one off, which leaves the port where it is.
    Detach(ControllerId, PortId),
    /// Pick a row up, and put it down where another one is.
    Drag(Option<ControllerId>),
    DropOn(ControllerId),
    /// Take up a surface another machine is sharing, or put it back.
    ///
    /// Taking one up **makes a controller for it**, named after what the far
    /// end calls it: everything downstream names a controller, so a shared
    /// surface given one is a surface like any other from that point on.
    Listen(api::MachineId, ControllerId, bool),
    /// Ask to drive one this desk has taken up. Asking is not having: which
    /// machine holds the claim is the sharing end's to say.
    Drive(api::MachineId, ControllerId, bool),
}

/// Every control surface this desk answers to, and the two sides of each.
///
/// **A surface is not its ports**, which is the whole reason this page exists
/// separately from the routing matrix: the matrix owns the ports — made,
/// removed, named, patched — and this owns what they *belong to*. A name, a
/// colour, an order, whether it is shared, and which ports are its controls and
/// which its feedbacks.
///
/// **Split into local and remote.** A surface another machine is sharing is
/// taken up here and is a controller like any other afterwards; what it cannot
/// have is local ports, because what feeds it arrives over a link.
pub(crate) struct Controllers {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    _configs: Listener<Change<api::ConfigKey>>,
    /// Redrawn when a *port* moves as well: a row names the ports it is joined
    /// to, and those names are the ports' own.
    _ports: Listener<Change<PortId>>,
    /// What the machines this one is joined to are offering, which is the whole
    /// of the remote half and moves without anything here being touched.
    _shared: Listener<()>,
    /// The row being dragged, if one is. Held rather than read off the event so
    /// that a drop knows what was picked up.
    dragging: Option<ControllerId>,
}

impl Component for Controllers {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) = link
            .context::<Global>(link.callback(Msg::SetGlobal))
            .expect("missing global");

        let (l10n, _l10n_handle) = link
            .context::<L10n>(link.callback(Msg::SetL10n))
            .expect("missing l10n");

        let _configs = global.on_config(link.callback(|_| Msg::Changed));
        let _ports = global.on_ports(link.callback(|_| Msg::Changed));
        let _shared = global.on_shared_devices(link.callback(|()| Msg::Changed));

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            _configs,
            _ports,
            _shared,
            dragging: None,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Add => {
                add(&self.global);
                true
            }
            Msg::Remove(id) => {
                remove(&self.global, id);
                true
            }
            Msg::Rename(id, name) => {
                let wanted = (!name.trim().is_empty()).then(|| name.trim().to_owned());

                edit(&self.global, id, |held| {
                    if held.name == wanted {
                        return false;
                    }

                    held.name = wanted.clone();
                    true
                })
            }
            Msg::Recolor(id, color) => edit(&self.global, id, |held| {
                if held.color == color {
                    return false;
                }

                held.color = color;
                true
            }),
            Msg::Share(id, advertise) => edit(&self.global, id, |held| {
                if held.advertise == advertise {
                    return false;
                }

                held.advertise = advertise;
                true
            }),
            Msg::Join(id, port, protocol) => join(&self.global, id, port, protocol),
            Msg::Detach(id, port) => detach(&self.global, id, port),
            Msg::Drag(id) => {
                self.dragging = id;
                false
            }
            Msg::Listen(machine, remote, on) => {
                let key = api::Subscription::key(machine, remote);

                let held = self
                    .global
                    .configs()
                    .borrow()
                    .get(&key)
                    .and_then(api::Subscription::decode);

                match (on, held) {
                    // Already taken up: nothing to do rather than a second
                    // controller for one surface.
                    (true, Some(_)) => false,
                    (true, None) => {
                        let name = self
                            .global
                            .shared_devices()
                            .borrow()
                            .iter()
                            .find(|d| d.machine == machine && d.controller == remote)
                            .map(|d| d.name.clone());

                        let local = ControllerId::new(crate::ui::random_u64());

                        let one = Controller {
                            name,
                            // Joined to nothing: what feeds it arrives over the
                            // link, so there is no local port to hear it on.
                            ..Controller::default()
                        };

                        let Some(payload) = one.encode() else {
                            return false;
                        };

                        self.global
                            .set_config(Controller::key(local), payload, Controller::SCOPE);

                        let Some(payload) = (api::Subscription {
                            local,
                            driving: false,
                        })
                        .encode() else {
                            return false;
                        };

                        self.global
                            .set_config(key, payload, api::Subscription::SCOPE);

                        true
                    }
                    // Putting it back takes the claim with it: driving
                    // something this desk is not listening to is not a state to
                    // be in. The controller goes too — it stood for the
                    // subscription and nothing else.
                    (false, Some(held)) => {
                        self.global.remove_config(key, api::Subscription::SCOPE);
                        remove(&self.global, held.local);
                        true
                    }
                    (false, None) => false,
                }
            }
            Msg::Drive(machine, remote, driving) => {
                let key = api::Subscription::key(machine, remote);

                let Some(mut held) = self
                    .global
                    .configs()
                    .borrow()
                    .get(&key)
                    .and_then(api::Subscription::decode)
                else {
                    return false;
                };

                if held.driving == driving {
                    return false;
                }

                held.driving = driving;

                let Some(payload) = held.encode() else {
                    return false;
                };

                self.global
                    .set_config(key, payload, api::Subscription::SCOPE);

                true
            }
            Msg::DropOn(onto) => {
                let Some(carried) = self.dragging.take() else {
                    return false;
                };

                reorder(&self.global, carried, onto)
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let held = controllers(&self.global);

        // Which of them are somebody else's. A remote surface is one this desk
        // has taken up over a link: it is joined to no local port, because what
        // feeds it does not arrive on one.
        let remote = self.subscribed();

        let rows = held
            .iter()
            .filter(|(id, _)| !remote.contains_key(id))
            .map(|(id, one)| self.row(ctx, *id, one))
            .collect::<Vec<_>>();

        // **What other machines are offering**, rather than what this desk has
        // taken up: a surface that is shared and not taken up is exactly what
        // somebody opens this half to find, and one that is taken up is drawn
        // in the same row saying so.
        let shared = self
            .global
            .shared_devices()
            .borrow()
            .iter()
            .map(|device| self.remote_row(ctx, device, &held))
            .collect::<Vec<_>>();

        html! {
            <div class="form">
                <Note
                    text={self.l10n.text("controllers-hint")}
                    detail={self.l10n.text("controllers-hint-detail")}
                />

                <h3 class="form-heading">
                    {self.l10n.text("controllers-local")}
                    <Help text={self.l10n.text("controllers-local-hint")} />
                </h3>

                <div class="data-table controllers-table form-wide" data-test="controllers-table">
                    if rows.is_empty() {
                        <span class="data-empty" data-test="controllers-none">
                            {self.l10n.text("controllers-none")}
                        </span>
                    } else {
                        {for rows}
                    }

                    // **A ghost where the next one goes**, which is how a thing
                    // is added everywhere else here: `add-strip` at the end of
                    // the mixer's run, a dashed chip where another can be
                    // named. A press in the heading is a control that says
                    // where a row will appear instead of standing there.
                    <button
                        type="button"
                        class="data-ghost"
                        data-test="controller-add"
                        title={self.l10n.text("controllers-add-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::Add)}
                    >
                        <span class="icon plus" />
                    </button>
                </div>

                <h3 class="form-heading">
                    {self.l10n.text("controllers-remote")}
                    <Help text={self.l10n.text("controllers-remote-hint")} />
                </h3>

                <div
                    class="data-table controllers-remote-table form-wide"
                    data-test="controllers-remote-table"
                >
                    if shared.is_empty() {
                        <span class="data-empty" data-test="controllers-none-remote">
                            {self.l10n.text("controllers-none-remote")}
                        </span>
                    } else {
                        {for shared}
                    }
                </div>
            </div>
        }
    }
}

impl Controllers {
    /// Which surfaces on this desk stand for one somebody else is sharing, and
    /// which machine each came from.
    ///
    /// Read off the subscriptions rather than off a flag on the controller: a
    /// surface is remote because a subscription points at it, which is one fact
    /// in one place — the same reasoning that took the control-port flag off a
    /// port.
    fn subscribed(&self) -> HashMap<ControllerId, api::MachineId> {
        self.global
            .configs()
            .borrow()
            .iter()
            .filter_map(|(key, value)| {
                let (machine, _) = api::Subscription::id_of(key)?;
                Some((api::Subscription::decode(value)?.local, machine))
            })
            .collect()
    }

    /// One surface of this desk.
    fn row(&self, ctx: &Context<Self>, id: ControllerId, held: &Controller) -> Html {
        let link = ctx.link();

        let rename = {
            let link = link.clone();

            Callback::from(move |e: Event| {
                let input: HtmlInputElement = e.target_unchecked_into();
                link.send_message(Msg::Rename(id, input.value()));
            })
        };

        html! {
            <div
                class="data-row"
                data-test="controller"
                data-controller={id.to_string()}
                style={held.style().port_style()}
                key={id.to_string()}
                ondragover={Callback::from(|e: DragEvent| e.prevent_default())}
                ondrop={link.callback(move |e: DragEvent| {
                    e.prevent_default();
                    Msg::DropOn(id)
                })}
            >
                // **The grip is the only part that drags**, so a name can be
                // selected and a colour picked without the row moving under the
                // pointer. The same arrangement an effect slot has.
                <span
                    class="plugin-grip"
                    data-test="controller-grip"
                    draggable="true"
                    aria-hidden="true"
                    ondragstart={link.callback(move |e: DragEvent| {
                        if let Some(transfer) = e.data_transfer() {
                            transfer.set_effect_allowed("move");
                            let _ = transfer.set_data("text/plain", "controller");
                        }

                        Msg::Drag(Some(id))
                    })}
                    ondragend={link.callback(|_: DragEvent| Msg::Drag(None))}
                />

                <ColorInput
                    value={held.color}
                    title={self.l10n.text("controllers-color")}
                    onchange={link.callback(move |color| Msg::Recolor(id, color))} />

                // What it is saying and what it is being told, beside its name
                // and before its connections: the first question about a
                // surface is whether anything is coming out of it.
                <SurfaceMeters controller={id} />

                <input
                    class="input-text fill"
                    type="text"
                    data-test="controller-name"
                    value={held.name.clone().unwrap_or_default()}
                    placeholder={id.to_string()}
                    title={self.l10n.text("controllers-name-hint")}
                    onchange={rename}
                />

                {self.side(ctx, id, held, Direction::Input)}
                {self.side(ctx, id, held, Direction::Output)}

                <Switch
                    check=true
                    on={held.advertise}
                    label={self.l10n.text("controllers-share")}
                    title={self.l10n.text("controllers-share-hint")}
                    test="controller-share"
                    onchange={link.callback(move |on| Msg::Share(id, on))}
                />

                <button
                    type="button"
                    class="btn danger"
                    data-test="controller-remove"
                    title={self.l10n.text("controllers-remove-hint")}
                    onclick={link.callback(move |_: MouseEvent| Msg::Remove(id))}
                >
                    <span class="icon trash" />
                </button>
            </div>
        }
    }

    /// One side of a surface: the ports it is joined to on that side, each with
    /// the protocol that connection speaks, and the press that joins another.
    fn side(
        &self,
        ctx: &Context<Self>,
        id: ControllerId,
        held: &Controller,
        direction: Direction,
    ) -> Html {
        let link = ctx.link();
        let joined = side(&self.global, held, direction);
        let ports = self.ports_on(direction);

        // What is not joined yet, which is what the press offers. A port
        // already on this side is not offered again: a second connection to one
        // port would be the same wire drawn twice.
        let free = ports
            .iter()
            .filter(|(port, _)| !joined.iter().any(|(held, _)| held == port))
            .flat_map(|(port, name)| {
                MidiProtocol::ALL.into_iter().map(move |protocol| {
                    Choice::new(
                        (*port, protocol),
                        AttrValue::from(format!("{name} · {protocol}")),
                    )
                    .key(format!("{port}:{protocol}"))
                })
            })
            .collect::<Vec<_>>();

        html! {
            <span class="chips" data-test={match direction {
                Direction::Input => "controller-controls",
                Direction::Output => "controller-feedbacks",
            }}>
                {for joined.iter().map(|&(port, protocol)| {
                    let name = ports
                        .iter()
                        .find(|(held, _)| *held == port)
                        .map(|(_, name)| name.clone())
                        .unwrap_or_else(|| port.to_string());

                    html! {
                        <button
                            type="button"
                            class="chip active"
                            data-test="controller-connection"
                            data-protocol={protocol.short()}
                            title={self.l10n.text("controllers-detach-hint")}
                            onclick={link.callback(move |_: MouseEvent| Msg::Detach(id, port))}
                        >
                            <span>{format!("{name} · {protocol}")}</span>
                        </button>
                    }
                })}

                if !free.is_empty() {
                    <Select<(PortId, MidiProtocol)>
                        current={(PortId::default(), MidiProtocol::Raw)}
                        options={free}
                        prompt={self.l10n.text(match direction {
                            Direction::Input => "controllers-join-control",
                            Direction::Output => "controllers-join-feedback",
                        })}
                        test={match direction {
                            Direction::Input => "controller-join-control",
                            Direction::Output => "controller-join-feedback",
                        }}
                        onchange={link.callback(move |(port, protocol)| {
                            Msg::Join(id, port, protocol)
                        })} />
                }
            </span>
        }
    }

    /// One surface another machine is sharing.
    ///
    /// **Taken up here, and taking it up makes a controller for it.** Everything
    /// downstream names a controller — a mapping, the message that moves a
    /// fader — so a shared surface given one is a surface like any other from
    /// that point on, and nothing below has to learn the word "peer".
    ///
    /// The controller it makes is joined to no local port: what feeds it
    /// arrives over the link, so there is nothing here for it to be heard on.
    fn remote_row(
        &self,
        ctx: &Context<Self>,
        device: &api::SharedDevice,
        held: &[(ControllerId, Controller)],
    ) -> Html {
        let link = ctx.link();
        let machine = device.machine;
        let remote = device.controller;

        let taken = self.subscription(machine, remote);
        let local = taken.map(|held| held.local);

        // Held by somebody else, which is a state rather than a refusal: the
        // press is there and it is not this machine's to press. Read off what
        // was shared, so both subscribers draw the same thing.
        let elsewhere = device
            .driven_by
            .is_some_and(|by| Some(by) != self.machine());

        let name = local
            .and_then(|local| held.iter().find(|&&(id, _)| id == local))
            .map(|(id, one)| label(*id, one))
            .unwrap_or_else(|| device.name.clone());

        html! {
            <div
                class="data-row"
                data-test="controller-remote"
                data-taken={local.is_some().to_string()}
                key={format!("{machine}:{remote}")}
            >
                <span class="icon globe-alt" aria-hidden="true" />
                <span class="fill">{name}</span>

                // **Which machine it is from**, which is the whole of what
                // tells it from one of this desk's own.
                <span class="form-hint" data-test="controller-from">
                    {self.l10n.msg(
                        "controllers-from",
                        &args([("machine", machine.to_string())]),
                    )}
                </span>

                <Switch
                    check=true
                    on={local.is_some()}
                    label={self.l10n.text("controllers-listen")}
                    title={self.l10n.text("controllers-listen-hint")}
                    test="controller-listen"
                    onchange={link.callback(move |on| Msg::Listen(machine, remote, on))}
                />

                // Only where there is anything to drive: a surface with no
                // feedback side has nothing to be told, so a press on it would
                // do nothing whoever held it.
                if device.feedback {
                    <Switch
                        check=true
                        on={taken.is_some_and(|held| held.driving)}
                        label={self.l10n.text("controllers-drive")}
                        disabled={elsewhere || local.is_none()}
                        title={self.l10n.text(match elsewhere {
                            true => "controllers-drive-taken",
                            false => "controllers-drive-hint",
                        })}
                        test="controller-drive"
                        onchange={link.callback(move |on| Msg::Drive(machine, remote, on))}
                    />
                }
            </div>
        }
    }

    /// What this machine is, as the machines it is joined to know it.
    fn machine(&self) -> Option<api::MachineId> {
        self.global
            .configs()
            .borrow()
            .get(&api::PeerConfig::KEY)
            .and_then(api::PeerConfig::decode)?
            .machine
    }

    /// What this desk has stored against one machine's surface, if anything.
    fn subscription(
        &self,
        machine: api::MachineId,
        remote: ControllerId,
    ) -> Option<api::Subscription> {
        self.global
            .configs()
            .borrow()
            .get(&api::Subscription::key(machine, remote))
            .and_then(api::Subscription::decode)
    }

    /// Every MIDI port on one side of the desk, by name.
    fn ports_on(&self, direction: Direction) -> Vec<(PortId, String)> {
        let mut ports = self
            .global
            .ports()
            .borrow()
            .values()
            .filter(|port| port.direction == direction && port.signal.is_midi())
            .map(|port| (port.id, port.name.clone()))
            .collect::<Vec<_>>();

        ports.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        ports
    }
}

/// Put one surface where another stands, and close the gap it left.
///
/// The order is the user's own, so it is stored rather than derived — and every
/// row between the two moves by one, which is what dropping onto a row means
/// everywhere else on this desk.
fn reorder(global: &Global, carried: ControllerId, onto: ControllerId) -> bool {
    if carried == onto {
        return false;
    }

    let held = controllers(global);

    let Some(from) = held.iter().position(|&(id, _)| id == carried) else {
        return false;
    };

    let Some(to) = held.iter().position(|&(id, _)| id == onto) else {
        return false;
    };

    let mut order = held.iter().map(|&(id, _)| id).collect::<Vec<_>>();
    let carried = order.remove(from);
    order.insert(to, carried);

    for (at, id) in order.into_iter().enumerate() {
        let at = at as u32;

        edit(global, id, |held| {
            if held.order == at {
                return false;
            }

            held.order = at;
            true
        });
    }

    true
}

#[derive(Properties, PartialEq)]
pub(crate) struct SurfaceMetersProps {
    pub(crate) controller: ControllerId,
    /// Drawn sideways, for a line of a matrix.
    ///
    /// **The tight case, and the one this was designed against.** Two bands
    /// have to fit where a port draws one, so they are the same pair stacked
    /// rather than a second set of rules for that one place.
    #[prop_or_default]
    pub(crate) line: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// What a surface is saying, and what it is being told.
///
/// **Two meters and two colours, wherever a surface is named.** Yellow in, red
/// out, so a surface that is talking is told apart from one that is only being
/// talked to at a glance and without reading a label — which is the whole of
/// what a person wants to know when a fader is not moving and they cannot see
/// why.
///
/// **The loudest of that side's ports, not one bar each.** A surface is joined
/// to as many ports as somebody gave it, and two ears of one thing are one
/// thing: a bar apiece would be a row that grows as somebody wires it up. See
/// [`MeterProps::with`](crate::components::meter), where the reading is taken
/// across all of them and the motion is advanced once, so a surface's bar
/// decays exactly as a strip's does.
///
/// **Both drawn even where a side has no ports.** A surface with no feedback
/// port has nothing to be told and reads silence, which is the honest answer
/// and is also what keeps the pair the same shape wherever it appears: a meter
/// that came and went would put every row after it out of step.
#[function_component]
pub(crate) fn SurfaceMeters(props: &SurfaceMetersProps) -> Html {
    let global = use_context::<Global>().expect("missing global");

    let held = controllers(&global)
        .into_iter()
        .find(|&(id, _)| id == props.controller)
        .map(|(_, held)| held)
        .unwrap_or_default();

    let ears = |direction| {
        side(&global, &held, direction)
            .into_iter()
            .map(|(port, _)| SampleSource::Port(port))
            .collect::<Vec<_>>()
    };

    let bar = |ports: Vec<SampleSource>, outgoing: bool| {
        // The first is the meter's own source and the rest ride beside it,
        // which is what `with` is for.
        let (source, with) = match ports.split_first() {
            Some((&first, rest)) => (first, Rc::from(rest)),
            None => (SampleSource::None, Rc::from([] as [SampleSource; 0])),
        };

        let class = classes!(outgoing.then_some("outgoing"));

        match props.line {
            true => html! {
                // **A port nothing holds, where the side has none.** Nothing
                // publishes levels for it, so the bar reads silence -- which is
                // the honest answer and needs no second shape for the empty
                // case. `PortId::EMPTY` is already how "no port" is spelled.
                <LineMeter
                    target={source.target().unwrap_or(api::SampleTarget::Port {
                        id: PortId::EMPTY,
                    })}
                    {with}
                    midi=true
                    {class} />
            },
            false => html! {
                <Meter sample_source={source} {with} midi=true {class} />
            },
        }
    };

    html! {
        <span
            class={classes!("surface-meters", props.line.then_some("line"), props.class.clone())}
            data-test="surface-meters"
        >
            {bar(ears(Direction::Input), false)}
            {bar(ears(Direction::Output), true)}
        </span>
    }
}
