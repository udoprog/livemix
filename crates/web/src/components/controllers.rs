//! What the browser knows about the desk's controllers.
//!
//! **One answer, read by several windows.** The routing matrix asks whether a
//! port is a controller's; the traffic window and the mapping list ask which
//! controller a message belongs to; the controllers page asks for all of it. All
//! three were about to work it out separately, which is how one decision stops
//! being one — the same fault `midi_devices` was written to end.
//!
//! # A port is a control port because a controller owns it
//!
//! There is no flag to read and no join to walk. A controller *is* an input
//! port, and an output one too when it asks for feedback; a MIDI port no
//! controller owns is an ordinary MIDI channel. Which side a port is on is the
//! controller's own answer ([`side`]), so nothing here stores a copy of it.
//!
//! **Which is why it is not a strip.** A controller carries nothing that is
//! mixed, so it has no fader, no place in the mixer's run and no press that
//! takes it off the desk: it is drawn where it is *patched* (the patchbay, the
//! matrix) and set up on its own page. The desk names its ports after it, so
//! everything reading `port.name` says the controller without knowing the word.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use api::{Controller, ControllerId, Direction, MidiProtocol, PortId, Style};
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::Global;
use crate::components::{
    Choice, ColorInput, Confirm, ConfigTarget, LineMeter, Meter, Note, SampleSource, Select,
};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{Help, OpenWindows};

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

/// Whether a controller is fed from another machine rather than from a port of
/// this desk.
///
/// **The one thing that makes a controller with no ports of its own not a broken
/// one.** Every local controller is made its ports by the desk; one that is
/// *subscribed* has none and wants none, because what feeds it arrives over a
/// link. Anything that reads "no ports" as a fault has to ask this first.
pub(crate) fn is_subscribed(global: &Global, controller: ControllerId) -> bool {
    global.configs().borrow().iter().any(|(key, value)| {
        api::Subscription::id_of(key).is_some()
            && api::Subscription::decode(value).is_some_and(|held| held.local == controller)
    })
}

/// Whether a controller owns this port, which is the whole of what makes it a
/// control or feedback port.
pub(crate) fn is_connected(global: &Global, port: PortId) -> bool {
    owner(global, port).is_some()
}

/// Every port every controller owns, as one set.
///
/// **Asked once where [`is_connected`] would be asked per port.** The mixer
/// walks its ports four times over in a render and orders them a fifth, and each
/// of those has to leave a controller's ports out; asking one port at a time
/// decodes every controller row again for each of them.
pub(crate) fn owned_ports(global: &Global) -> HashSet<PortId> {
    controllers(global)
        .into_iter()
        .flat_map(|(_, held)| held.ports().collect::<Vec<_>>())
        .collect()
}

/// Which controller owns one port, if any does.
///
/// **What lets a port be drawn as the controller it is.** A controller's ports carry
/// no name of their own — nobody made them and nobody names them — so the
/// Inputs and Outputs pages ask this and draw the controller instead.
pub(crate) fn owner(global: &Global, port: PortId) -> Option<(ControllerId, Controller)> {
    controllers(global)
        .into_iter()
        .find(|(_, held)| held.ports().any(|held| held == port))
}

/// The port a controller owns on one side of the desk.
///
/// `Input` is what it hears on, `Output` what it is told on. Answered from the
/// controller alone: it owns its two and says which is which, so there is no
/// second answer to disagree with the first.
pub(crate) fn side(held: &Controller, direction: Direction) -> Option<PortId> {
    held.side(direction)
}

/// What to call a controller, wherever one is named without its row in hand.
///
/// What somebody called it, else the identifier — which is not a name and reads
/// like what it is, but a row with nothing in it is worse. There is no derived
/// middle answer the way a port has one: a controller is named by a person or not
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
/// **Empty**, which is the whole of how one is made: a controller can be named
/// before its hardware is plugged in, and joining ports to it is a separate
/// gesture done here or on the routing matrix.
pub(crate) fn add(global: &Global) {
    let order = controllers(global)
        .last()
        .map(|(_, held)| held.order.saturating_add(1))
        .unwrap_or_default();

    let id = ControllerId::new(crate::ui::random_u64());

    // **A colour of its own from the moment it exists**, off the identifier,
    // which is already random. One rule for every coloured thing on the desk
    // (see `Style::seeded`), so a run of controllers reads as a set and no two
    // made in a row land on the same colour -- where the default was one colour
    // for all of them until somebody picked.
    let style = Style::seeded(id.get());

    let held = Controller {
        order,
        color: style.color,
        text_color: style.text_color,
        ..Controller::default()
    };

    if let Some(payload) = held.encode() {
        global.set_config(Controller::key(id), payload, Controller::SCOPE);
    }
}

/// Unmake one.
///
/// **Its ports go with it, and the desk is what takes them.** They were made
/// for this controller and nothing else ever read them, so a port left behind
/// would be one nobody made, nobody names and nothing can reach — but which
/// ports they are is the *desk's* answer, and the row this browser is holding
/// is whatever it had when the press was made. So the removal says only which
/// controller is going; see `SharedState::retire_controller_ports`.
pub(crate) fn remove(global: &Global, id: ControllerId) {
    global.remove_config(Controller::key(id), Controller::SCOPE);
}

/// How this controller is read, and written on the way back.
pub(crate) fn set_protocol(global: &Global, id: ControllerId, protocol: MidiProtocol) -> bool {
    edit(global, id, |held| {
        if held.protocol == protocol {
            return false;
        }

        held.protocol = protocol;
        true
    })
}

/// Whether it is told as well as heard, which is what makes it an output port
/// as well as an input one.
///
/// The port itself is the desk's: switching this on is a row saying it wants
/// one, and the reconcile pass is what makes it. See
/// `SharedState::reconcile_controller_ports`.
pub(crate) fn set_feedback(global: &Global, id: ControllerId, feedback: bool) -> bool {
    edit(global, id, |held| {
        if held.feedback == feedback {
            return false;
        }

        held.feedback = feedback;
        true
    })
}

/// One controller as the store currently holds it.
///
/// **The row and not the list**, for the callers that already know which one
/// they are about: the edit window is aimed at a controller and asking
/// [`controllers`] would decode every other one to throw them away.
pub(crate) fn held(global: &Global, id: ControllerId) -> Option<Controller> {
    global
        .configs()
        .borrow()
        .get(&Controller::key(id))
        .and_then(Controller::decode)
}

/// What a name field holds, as a name: the typed text with its edges taken off,
/// and `None` where nothing is left.
///
/// An empty field is *unnamed* rather than named the empty string, which is
/// what [`label`] falls back from: a row storing `""` would draw a controller
/// with nothing where its name goes rather than with its identifier. Written
/// once here because both the page and the edit window have a field to commit.
pub(crate) fn trimmed(name: String) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// What somebody calls it, or `None` for one nobody has named; see [`trimmed`].
pub(crate) fn set_name(global: &Global, id: ControllerId, name: Option<String>) -> bool {
    edit(global, id, |held| {
        if held.name == name {
            return false;
        }

        held.name = name;
        true
    })
}

/// The band a controller is drawn in.
pub(crate) fn set_color(global: &Global, id: ControllerId, color: api::Color) -> bool {
    edit(global, id, |held| {
        if held.color == color {
            return false;
        }

        held.color = color;
        true
    })
}

/// The colour its name is written in.
///
/// **The other half of a pair, and it had no way of being set at all.**
/// `add` seeds both off `Style::seeded`, so a controller has always *had* a
/// foreground; the page drew one picker and wrote only the background, which
/// made the seeded value a colour nobody could change and nobody chose.
pub(crate) fn set_text_color(global: &Global, id: ControllerId, color: api::Color) -> bool {
    edit(global, id, |held| {
        if held.text_color == color {
            return false;
        }

        held.text_color = color;
        true
    })
}

/// Whether a machine on the far end of a link may listen to this controller.
pub(crate) fn set_advertise(global: &Global, id: ControllerId, advertise: bool) -> bool {
    edit(global, id, |held| {
        if held.advertise == advertise {
            return false;
        }

        held.advertise = advertise;
        true
    })
}

/// What a press on the page asks for.
pub(crate) enum Msg {
    /// Something a row is drawn from moved: a controller, or a port it names.
    Changed,
    SetGlobal(Global),
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    /// Make a controller. Empty, so it can be named before its hardware is there.
    Add,
    /// Open the window that says what one *is*, spelled out.
    ///
    /// A row here is a name, a colour and a run of presses; what each of them
    /// means has nowhere to go in a cell. The edit window is where every other
    /// thing on the desk answers that, so a controller answers it there too.
    Configure(ControllerId),
    /// Unmake one, taking its ports with it; see [`remove`]. Asked for twice:
    /// the press arms the prompt and the prompt does it.
    ArmRemove(Option<ControllerId>),
    Remove(ControllerId),
    Rename(ControllerId, String),
    Recolor(ControllerId, api::Color),
    Share(ControllerId, bool),
    /// How this controller is read, and how it is told.
    SetProtocol(ControllerId, MidiProtocol),
    /// Whether it is told at all, which is what gives it an output port.
    SetFeedback(ControllerId, bool),
    /// Pick a row up, and put it down where another one is.
    Drag(Option<ControllerId>),
    DropOn(ControllerId),
    /// Take up a controller another machine is sharing, or put it back.
    ///
    /// Taking one up **makes a controller for it**, named after what the far
    /// end calls it: everything downstream names a controller, so a shared
    /// controller given one is a controller like any other from that point on.
    Listen(api::MachineId, ControllerId, bool),
    /// Ask to drive one this desk has taken up. Asking is not having: which
    /// machine holds the claim is the sharing end's to say.
    Drive(api::MachineId, ControllerId, bool),
}

/// Every controller this desk answers to, and the two sides of each.
///
/// **A controller is not its ports**, which is the whole reason this page exists
/// separately from the routing matrix: the matrix owns the ports — made,
/// removed, named, patched — and this owns what they *belong to*. A name, a
/// colour, an order, whether it is shared, and which ports are its controls and
/// which its feedbacks.
///
/// **Split into local and remote.** A controller another machine is sharing is
/// taken up here and is a controller like any other afterwards; what it cannot
/// have is local ports, because what feeds it arrives over a link.
pub(crate) struct Controllers {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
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
    /// The controller whose removal has been armed, and the button the prompt is
    /// placed against — which is the one that armed it, so the row being
    /// removed is still on screen beside the question.
    confirm_remove: Option<ControllerId>,
    remove_anchor: NodeRef,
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

        let (open_windows, _open_windows_handle) = link
            .context::<OpenWindows>(link.callback(Msg::SetOpenWindows))
            .expect("missing open windows");

        let _configs = global.on_config(link.callback(|_| Msg::Changed));
        let _ports = global.on_ports(link.callback(|_| Msg::Changed));
        let _shared = global.on_shared_devices(link.callback(|()| Msg::Changed));

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            _configs,
            _ports,
            _shared,
            dragging: None,
            confirm_remove: None,
            remove_anchor: NodeRef::default(),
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
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::Configure(id) => {
                self.open_windows.edit(ConfigTarget::Controller(id));
                false
            }
            Msg::Add => {
                add(&self.global);
                true
            }
            Msg::Remove(id) => {
                remove(&self.global, id);
                true
            }
            Msg::Rename(id, name) => set_name(&self.global, id, trimmed(name)),
            Msg::Recolor(id, color) => set_color(&self.global, id, color),
            Msg::Share(id, advertise) => set_advertise(&self.global, id, advertise),
            Msg::ArmRemove(armed) => {
                self.confirm_remove = armed;
                true
            }
            Msg::SetProtocol(id, protocol) => set_protocol(&self.global, id, protocol),
            Msg::SetFeedback(id, feedback) => set_feedback(&self.global, id, feedback),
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
                    // controller for one controller.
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

        // Which of them are somebody else's. A remote controller is one this desk
        // has taken up over a link: it is joined to no local port, because what
        // feeds it does not arrive on one.
        let remote = self.subscribed();

        let rows = held
            .iter()
            .filter(|(id, _)| !remote.contains_key(id))
            .map(|(id, one)| self.row(ctx, *id, one))
            .collect::<Vec<_>>();

        // **What other machines are offering**, rather than what this desk has
        // taken up: a controller that is shared and not taken up is exactly what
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

                // grip, colour, meters, name, protocol, and every press last.
                <div
                    class="entity-table form-wide"
                    style="--entity-columns: auto auto auto minmax(6em, 1fr) auto auto;"
                    data-test="controllers-table"
                >
                    if rows.is_empty() {
                        <span class="entity-empty" data-test="controllers-none">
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
                        class="entity-ghost"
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

                // A mark, the name, which machine it is from, and the presses.
                <div
                    class="entity-table form-wide"
                    style="--entity-columns: auto minmax(6em, 1fr) auto auto;"
                    data-test="controllers-remote-table"
                >
                    if shared.is_empty() {
                        <span class="entity-empty" data-test="controllers-none-remote">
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
    /// Which controllers on this desk stand for one somebody else is sharing, and
    /// which machine each came from.
    ///
    /// Read off the subscriptions rather than off a flag on the controller: a
    /// controller is remote because a subscription points at it, which is one fact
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

    /// One controller of this desk.
    fn row(&self, ctx: &Context<Self>, id: ControllerId, held: &Controller) -> Html {
        let link = ctx.link();

        let rename = {
            let link = link.clone();

            Callback::from(move |e: Event| {
                let input: HtmlInputElement = e.target_unchecked_into();
                link.send_message(Msg::Rename(id, input.value()));
            })
        };

        let protocols = MidiProtocol::ALL
            .into_iter()
            .map(|protocol| Choice::new(protocol, AttrValue::from(protocol.to_string())))
            .collect::<Vec<_>>();

        // Copied out so each press can send the state it is toggling *to*: a
        // press reads what is on the row now and asks for the other thing.
        let feedback = held.feedback;
        let advertise = held.advertise;

        // **Asked before it happens.** A controller takes its ports with it, and
        // every mapping learned against it is left naming something that is not
        // there — which is exactly the kind of cost `Confirm` exists to say out
        // loud rather than leaving somebody to find out.
        let armed = self.confirm_remove == Some(id);
        let anchor = self.remove_anchor.clone();

        let confirm = armed.then(|| {
            let mappings = self.mappings_naming(id);

            html! {
                <Confirm
                    prompt={self.l10n.text("controllers-remove-prompt")}
                    cost={self.l10n.msg(
                        "controllers-remove-cost",
                        &args([("mappings", mappings.to_string())]),
                    )}
                    action={self.l10n.text("controllers-remove")}
                    anchor={self.remove_anchor.clone()}
                    onconfirm={link.callback(move |()| Msg::Remove(id))}
                    oncancel={link.callback(|()| Msg::ArmRemove(None))}
                    test="controller-remove-confirm"
                />
            }
        });

        html! {
            <div
                class="entity-row"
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
                // controller is whether anything is coming out of it.
                <ControllerMeters controller={id} />

                <input
                    class="input-text fill"
                    type="text"
                    data-test="controller-name"
                    value={held.name.clone().unwrap_or_default()}
                    placeholder={id.to_string()}
                    title={self.l10n.text("controllers-name-hint")}
                    onchange={rename}
                />

                // **How it is read, which is a choice and so a menu.** One per
                // controller: a controller speaks one language, and what it is joined
                // to is no longer a list of things that could each be read
                // differently.
                <Select<MidiProtocol>
                    current={held.protocol}
                    options={protocols}
                    prompt={self.l10n.text("controllers-protocol")}
                    test="controller-protocol"
                    onchange={link.callback(move |protocol| Msg::SetProtocol(id, protocol))} />

                // **Every press in the one column at the end**, which is what
                // `.entity-actions` is for: it keeps them at the same place
                // down a table where some rows offer more than others, and it
                // is why a row reads left to right as *what this is* and then
                // *what can be done to it*.
                <div class="entity-actions">
                    // **The way through to what this controller *is*.** The
                    // same cog a strip carries, opening the same window, so a
                    // hand that has set a port up has already set a controller
                    // up. What is left in the row is what a list is: the name,
                    // the colour it is told apart by, and the two switches
                    // somebody throws while the hardware is in front of them.
                    <button
                        type="button"
                        class="btn"
                        data-test="controller-config"
                        title={self.l10n.text("controllers-config-hint")}
                        onclick={link.callback(move |_: MouseEvent| Msg::Configure(id))}
                    >
                        <span class="icon cog-6-tooth" />
                    </button>

                    // Glyphs, not words. Whether it is told as well as heard,
                    // and whether another machine may listen: two states apiece,
                    // so two toggles rather than two menus.
                    <button
                        type="button"
                        class={classes!("btn", held.feedback.then_some("btn-primary"))}
                        data-test="controller-feedback"
                        aria-pressed={held.feedback.to_string()}
                        // **What is true now, not what the press is about.**
                        // The only wording this toggle has is its tooltip, and a
                        // glyph that reads the same either way leaves "whether
                        // it is told" as the answer to "is it?".
                        //
                        // A literal in each arm because the l10n suite reads the
                        // keys the code asks for out of the source, and cannot
                        // see one that is worked out.
                        title={match held.feedback {
                            true => self.l10n.text("controllers-feedback-on"),
                            false => self.l10n.text("controllers-feedback-off"),
                        }}
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::SetFeedback(id, !feedback)
                        })}
                    >
                        <span class="icon arrow-uturn-left" />
                    </button>

                    <button
                        type="button"
                        class={classes!("btn", held.advertise.then_some("btn-primary"))}
                        data-test="controller-share"
                        aria-pressed={held.advertise.to_string()}
                        title={self.l10n.text("controllers-share-hint")}
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::Share(id, !advertise)
                        })}
                    >
                        <span class="icon globe-alt" />
                    </button>

                    <button
                        ref={anchor}
                        type="button"
                        class="btn danger"
                        data-test="controller-remove"
                        title={self.l10n.text("controllers-remove-hint")}
                        onclick={link.callback(move |_: MouseEvent| Msg::ArmRemove(Some(id)))}
                    >
                        <span class="icon trash" />
                    </button>
                </div>

                {confirm}
            </div>
        }
    }

    /// How many mappings name this controller, which is what removing it costs.
    ///
    /// Counted rather than listed: what a person needs before pressing is the
    /// *size* of what goes, and a list of addresses is a paragraph in a popover
    /// that is two buttons wide.
    fn mappings_naming(&self, id: ControllerId) -> usize {
        self.global
            .configs()
            .borrow()
            .iter()
            .filter_map(|(key, value)| {
                api::MidiMapping::id_of(key)?;
                api::MidiMapping::decode(value)
            })
            .filter(|mapping| mapping.controller == id)
            .count()
    }

    /// One controller another machine is sharing.
    ///
    /// **Taken up here, and taking it up makes a controller for it.** Everything
    /// downstream names a controller — a mapping, the message that moves a
    /// fader — so a shared controller given one is a controller like any other from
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

        // What each press asks for, which is the other of the two states it is
        // reading: a toggle says what it would become.
        let taken_up = local.is_none();
        let driving = taken.is_some_and(|held| held.driving);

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
                class="entity-row"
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

                <div class="entity-actions">
                    // Taken up, or not: two states, so a toggle rather than a
                    // menu. The glyph is the ear the local rows wear.
                    <button
                        type="button"
                        class={classes!("btn", local.is_some().then_some("btn-primary"))}
                        data-test="controller-listen"
                        aria-pressed={local.is_some().to_string()}
                        title={self.l10n.text("controllers-listen-hint")}
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::Listen(machine, remote, taken_up)
                        })}
                    >
                        <span class="icon signal" />
                    </button>

                    // Only where there is anything to drive: a controller with
                    // no feedback side has nothing to be told, so a press on it
                    // would do nothing whoever held it.
                    if device.feedback {
                        <button
                            type="button"
                            class={classes!("btn", driving.then_some("btn-primary"))}
                            data-test="controller-drive"
                            aria-pressed={driving.to_string()}
                            disabled={elsewhere || local.is_none()}
                            title={self.l10n.text(match elsewhere {
                                true => "controllers-drive-taken",
                                false => "controllers-drive-hint",
                            })}
                            onclick={link.callback(move |_: MouseEvent| {
                                Msg::Drive(machine, remote, !driving)
                            })}
                        >
                            <span class="icon arrow-uturn-left" />
                        </button>
                    }
                </div>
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

    /// What this desk has stored against one machine's controller, if anything.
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

}

/// Put one controller where another stands, and close the gap it left.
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
pub(crate) struct ControllerMetersProps {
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

/// What a controller is saying, and what it is being told.
///
/// **Two meters and two colours, wherever a controller is named.** Yellow in, red
/// out, so a controller that is talking is told apart from one that is only being
/// talked to at a glance and without reading a label — which is the whole of
/// what a person wants to know when a fader is not moving and they cannot see
/// why.
///
/// **The loudest of that side's ports, not one bar each.** A controller is joined
/// to as many ports as somebody gave it, and two ears of one thing are one
/// thing: a bar apiece would be a row that grows as somebody wires it up. See
/// [`MeterProps::with`](crate::components::meter), where the reading is taken
/// across all of them and the motion is advanced once, so a controller's bar
/// decays exactly as a strip's does.
///
/// **Both drawn even where a side has no ports.** A controller with no feedback
/// port has nothing to be told and reads silence, which is the honest answer
/// and is also what keeps the pair the same shape wherever it appears: a meter
/// that came and went would put every row after it out of step.
#[function_component]
pub(crate) fn ControllerMeters(props: &ControllerMetersProps) -> Html {
    let global = use_context::<Global>().expect("missing global");

    let held = controllers(&global)
        .into_iter()
        .find(|&(id, _)| id == props.controller)
        .map(|(_, held)| held)
        .unwrap_or_default();

    // At most one a side, since a controller owns its two. Still a list, because
    // the bar below takes the loudest of what it is given and a side with
    // nothing on it reads silence.
    let ears = |direction| {
        side(&held, direction)
            .map(SampleSource::Port)
            .into_iter()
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
            class={classes!("controller-meters", props.line.then_some("line"), props.class.clone())}
            data-test="controller-meters"
        >
            {bar(ears(Direction::Input), false)}
            {bar(ears(Direction::Output), true)}
        </span>
    }
}
