//! What the browser knows about the desk's controllers.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use api::{Controller, ControllerId, Direction, MidiProtocol, PortId, Style};
use sockel::{Align, Gap, Justify, PanelGround, cluster};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{
    ConfigTarget, Confirm, ControllerMenu, EntityTable, FilterBar, LineMeter, Meter, SampleSource,
    Toggle, form, midi_mapping_config, midi_mappings,
};
use crate::ctx::{link_ctx, use_ctx};
use crate::l10n::{Phrases, args};
use crate::state::{Change, Listener};
use crate::ui::{
    Help, OpenWindows, RoutingAxis, RoutingEnd, RoutingFilter, RoutingKind, RoutingSignal,
    WindowKind,
};

/// Every controller this desk holds, in the user's own order.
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
#[allow(
    dead_code,
    reason = "the controllers page and the traffic window are the callers, and are their own items"
)]
pub(crate) fn controllers_of(
    global: &Global,
    port: PortId,
) -> Vec<(ControllerId, Controller, MidiProtocol)> {
    let Some(read_by) = global
        .ports()
        .borrow()
        .get(&port)
        .map(|port| port.controllers.clone())
    else {
        return Vec::new();
    };

    controllers(global)
        .into_iter()
        .filter(|(id, _)| read_by.contains(id))
        .map(|(id, held)| {
            let protocol = held.protocol;
            (id, held, protocol)
        })
        .collect()
}

/// Whether a controller is fed from another machine rather than from a port of
/// this desk.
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

/// Every port some controller is read through, as one set. **Asked of the
/// ports**, which is where the join is written: a controller's row says what it
/// is, and a port says which controllers read it.
pub(crate) fn owned_ports(global: &Global) -> HashSet<PortId> {
    global
        .ports()
        .borrow()
        .values()
        .filter(|port| !port.controllers.is_empty())
        .map(|port| port.id)
        .collect()
}

/// Which controller owns one port, taking the first where more than one reads
/// it - what is drawn on a port is a colour and a name, and it can only carry
/// one of each.
pub(crate) fn owner(global: &Global, port: PortId) -> Option<(ControllerId, Controller)> {
    let read_by = global
        .ports()
        .borrow()
        .get(&port)
        .map(|port| port.controllers.clone())?;

    controllers(global)
        .into_iter()
        .find(|(id, _)| read_by.contains(id))
}

/// The port a controller is reached through on one side of the desk.
pub(crate) fn side(global: &Global, id: ControllerId, direction: Direction) -> Option<PortId> {
    let ports = global.ports().borrow();

    let mut found = ports
        .values()
        .filter(|port| port.direction == direction && port.controllers.contains(&id))
        .map(|port| port.id)
        .collect::<Vec<_>>();

    found.sort();
    found.into_iter().next()
}

/// Whether the persistent link wiring a controller's control or feedback
/// port to a device is one the daemon is actively refusing (format mismatch,
/// device busy, device gone but still named by something else in the
/// graph) -- picking a device for a controller is just a graph link, opened
/// through the Routing window, and this is the same failure `rules.rs` shows
/// on a rule row. See [`device_link_absent`] for the more ordinary case: the
/// device simply is not there.
pub(crate) fn device_link_failed(global: &Global, port: PortId) -> bool {
    let channel = {
        let ports = global.ports().borrow();
        let Some(port_row) = ports.get(&port) else {
            return false;
        };
        port_row.kind.channels() as u32
    };

    global
        .graph_links()
        .borrow()
        .values()
        .any(|gl| gl.port == port && gl.channel() == Some(channel) && gl.enabled && gl.failed)
}

/// Whether an enabled link naming a controller's device currently reaches
/// nothing in the graph: unplugging a device does not refuse a link, it
/// just takes the device's port out of the graph, so this is what actually
/// catches "unplugged" -- [`device_link_failed`] never will. A channel
/// nobody has picked a device for yet has no link at all, so it is never
/// reported as absent either.
pub(crate) fn device_link_absent(global: &Global, port: PortId) -> bool {
    let ports = global.ports().borrow();

    let Some(port_row) = ports.get(&port) else {
        return false;
    };

    let direction = port_row.direction;
    let channel = port_row.kind.channels() as u32;

    let graph_links = global.graph_links().borrow();

    let Some(gl) = graph_links
        .values()
        .find(|gl| gl.port == port && gl.channel() == Some(channel) && gl.enabled)
    else {
        return false;
    };

    if gl.failed {
        return false;
    }

    let wanted = direction.opposite();
    let nodes = global.graph_nodes().borrow();
    let graph_ports = global.graph_ports().borrow();

    !graph_ports.values().any(|p| {
        p.direction == wanted
            && nodes
                .get(&p.node)
                .is_some_and(|node| gl.rule.is_match(&p.matched(node)))
    })
}

/// What to call a controller, wherever one is named without its row in hand.
pub(crate) fn label(id: ControllerId, held: &Controller) -> String {
    held.label(id)
}

/// **What one protocol is called, for a person.**
pub(crate) fn protocol_key(protocol: MidiProtocol) -> &'static str {
    match protocol {
        MidiProtocol::Raw => "midi-protocol-raw",
        MidiProtocol::Mcu => "midi-protocol-mcu",
    }
}

/// Write one controller back, and tell everybody.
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

/// Make one, at the end of the user's order, named after the lowest free number.
pub(crate) fn add(global: &Global) {
    let held = controllers(global);

    let order = held
        .last()
        .map(|(_, held)| held.order.saturating_add(1))
        .unwrap_or_default();

    let name = Controller::next_name(held.iter().filter_map(|(_, held)| held.name.as_deref()));

    let id = ControllerId::new(crate::ui::random_u64());

    let style = Style::seeded(id.get());

    let held = Controller {
        name: Some(name),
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
pub(crate) fn remove(global: &Global, id: ControllerId) {
    global.remove_config(Controller::key(id), Controller::SCOPE);
}

/// How this controller is read, and written on the way back. Its mappings
/// follow it, each keeping the trigger it had in the other protocol.
pub(crate) fn set_protocol(global: &Global, id: ControllerId, protocol: MidiProtocol) -> bool {
    let changed = edit(global, id, |held| {
        if held.protocol == protocol {
            return false;
        }

        held.protocol = protocol;
        true
    });

    if changed {
        for (binding, mapping) in midi_mappings::mappings(global) {
            if mapping.controller != id {
                continue;
            }

            midi_mappings::edit(global, binding, |m| {
                m.trigger = midi_mapping_config::trigger_for(protocol, m.trigger);
            });
        }
    }

    changed
}

/// Whether it is told as well as heard, which is what makes it an output port
/// as well as an input one.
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
pub(crate) fn held(global: &Global, id: ControllerId) -> Option<Controller> {
    global
        .configs()
        .borrow()
        .get(&Controller::key(id))
        .and_then(Controller::decode)
}

/// What a name field holds, as a name: the typed text with its edges taken off,
/// and `None` where nothing is left.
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

/// The colour a controller's row wears: its own, or the one the desk would
/// give it where none is stored, which is what the settings' editor offers as
/// its automatic choice.
fn worn_style(id: ControllerId, held: &Controller) -> Style {
    let style = held.style();

    if style.color == api::Color::EMPTY {
        Style::seeded(id.get())
    } else {
        style
    }
}

/// What a press on the page asks for.
pub(crate) enum Msg {
    Changed,
    SetGlobal(Global),
    SetL10n(Phrases),
    SetOpenWindows(OpenWindows),
    Add,
    Configure(ControllerId),
    Menu(Option<(ControllerId, (f64, f64))>),
    Narrow(Option<ControllerId>),
    ArmRemove(Option<ControllerId>),
    Remove(ControllerId),
    Drag(Option<ControllerId>),
    DragOver(Option<ControllerId>),
    DropOn(ControllerId),
    Listen(api::MachineId, ControllerId, bool),
    Drive(api::MachineId, ControllerId, bool),
}

/// Every controller this desk answers to, and the two sides of each.
pub(crate) struct Controllers {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    _configs: Listener<Change<api::ConfigKey>>,
    _ports: Listener<Change<PortId>>,
    _shared: Listener<()>,
    dragging: Option<ControllerId>,
    /// Which row the drag is pointing at, which is what gets marked.
    landing: Option<ControllerId>,
    confirm_remove: Option<ControllerId>,
    remove_anchor: NodeRef,
    menu: Option<(ControllerId, (f64, f64))>,
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The controller this window is narrowed to. Carried by the window rather
    /// than held here, so it survives a layout.
    #[prop_or_default]
    pub(crate) only: Option<ControllerId>,
}

impl Component for Controllers {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) =
            link_ctx::<Self, Global>(link, link.callback(Msg::SetGlobal));

        let (l10n, _l10n_handle) = link_ctx::<Self, Phrases>(link, link.callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx::<Self, OpenWindows>(link, link.callback(Msg::SetOpenWindows));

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
            landing: None,
            confirm_remove: None,
            remove_anchor: NodeRef::default(),
            menu: None,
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
            Msg::Menu(at) => {
                self.menu = at;
                true
            }
            Msg::Narrow(only) => {
                self.open_windows.show(WindowKind::Controllers(only));
                true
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
            Msg::ArmRemove(armed) => {
                self.confirm_remove = armed;
                true
            }
            Msg::Drag(id) => {
                self.dragging = id;

                if id.is_none() {
                    self.landing = None;
                }

                true
            }
            Msg::DragOver(onto) => {
                // A leave says where it is leaving, so a leave for somewhere the
                // drag has already moved off is not the one to act on.
                if onto.is_none() && self.landing.is_none() {
                    return false;
                }

                if self.landing == onto {
                    return false;
                }

                self.landing = onto;
                true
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
                self.landing = None;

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

        let remote = self.subscribed();

        let only = ctx.props().only;

        let rows = held
            .iter()
            .filter(|(id, _)| !remote.contains_key(id))
            .filter(|(id, _)| only.is_none_or(|only| only == *id))
            .map(|(id, one)| self.row(ctx, *id, one))
            .collect::<Vec<_>>();

        let shared = self
            .global
            .shared_devices()
            .borrow()
            .iter()
            .map(|device| self.remote_row(ctx, device, &held))
            .collect::<Vec<_>>();

        html! {
            <div class={class::FORM}>
                if let Some(only) = only {
                    <FilterBar
                        label={self.l10n.text("midi-filtered")}
                        ground={PanelGround::Tint} class={class::FORM_WIDE}
                        test="controllers-filter"
                        clear_test="controllers-filter-clear"
                        onclear={link.callback(|()| Msg::Narrow(None))}
                    >
                        <ControllerName
                            controller={only}
                            oncontextmenu={link.callback(move |e: MouseEvent| {
                                e.prevent_default();

                                Msg::Menu(Some((
                                    only,
                                    (f64::from(e.client_x()), f64::from(e.client_y())),
                                )))
                            })}
                        />
                    </FilterBar>
                }

                {form::heading(&self.l10n, "controllers-local", Some(html! {
                    <Help text={self.l10n.text("controllers-local-hint")} />
                }))}
                <EntityTable
                    test="controllers-table"
                    class={class::JOINED_LIST}
                    empty={rows.is_empty().then(|| self.l10n.text("controllers-none"))}
                    empty_test="controllers-none"
                    onadd={link.callback(|_: MouseEvent| Msg::Add)}
                    add_test="controller-add"
                    add_title={self.l10n.text("controllers-add-hint")}
                    add_label={self.l10n.text("controllers-add")}
                >
                    {for rows}
                </EntityTable>
                {form::heading(&self.l10n, "controllers-remote", Some(html! {
                    <Help text={self.l10n.text("controllers-remote-hint")} />
                }))}
                <EntityTable
                    test="controllers-remote-table"
                    class={class::JOINED_LIST}
                    empty={shared.is_empty().then(|| self.l10n.text("controllers-none-remote"))}
                    empty_test="controllers-none-remote"
                >
                    {for shared}
                </EntityTable>

                if let Some((controller, at)) = self.menu {
                    <ControllerMenu
                        {controller}
                        {at}
                        on_close={link.callback(|()| Msg::Menu(None))} />
                }
            </div>
        }
    }
}

impl Controllers {
    /// Which controllers on this desk stand for one somebody else is sharing, and
    /// which machine each came from.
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

    /// The small warning beside a wire button when the link naming that
    /// side's device has a problem, if it does -- the daemon refusing it
    /// outright, or the device simply not being there right now. `None` when
    /// the link is fine, or nothing has been picked yet. Presses the same
    /// jump into Routing the wire button beside it opens.
    fn device_problem_badge(
        &self,
        port: PortId,
        axis: RoutingAxis,
        kind: RoutingKind,
        test: &'static str,
    ) -> Option<Html> {
        let (test, title) = if device_link_failed(&self.global, port) {
            (format!("{test}-failed"), "controllers-device-failed")
        } else if device_link_absent(&self.global, port) {
            (format!("{test}-absent"), "controllers-device-absent")
        } else {
            return None;
        };

        let open_windows = self.open_windows.clone();

        Some(html! {
            <button
                type="button"
                class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::JOINED_PRESS)}
                data-test={test}
                title={self.l10n.text(title)}
                onclick={Callback::from(move |_: MouseEvent| {
                    open_windows.show_routing(RoutingFilter::wiring(
                        axis,
                        RoutingEnd::port(port),
                        kind,
                        &[RoutingKind::Devices],
                        Some(RoutingSignal::Midi),
                    ));
                })}
            >
                <icon name="exclamation-triangle" class={class::DANGER} />
            </button>
        })
    }

    /// One controller of this desk.
    fn row(&self, ctx: &Context<Self>, id: ControllerId, held: &Controller) -> Html {
        let link = ctx.link();

        let armed = self.confirm_remove == Some(id);
        let anchor = self.remove_anchor.clone();
        let narrowed = ctx.props().only == Some(id);

        let carried = self.dragging == Some(id);
        // The row a drag started on is not a place to put it back down.
        let landing = self.landing == Some(id) && self.dragging.is_some_and(|held| held != id);

        let confirm = armed.then(|| {
            let mappings = self.mappings_naming(id);

            html! {
                <Confirm
                    prompt={self.l10n.text("controllers-remove-prompt")}
                    cost={self.l10n.msg(
                        "controllers-remove-cost",
                        &args([("mappings", mappings)]),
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
                class={classes!(
                    class::ENTITY_ROW,
                    class::ENTITY_ROW_REORDER,
                    class::JOINED_ROW,
                    carried.then_some(class::DRAGGING),
                    landing.then_some(class::DROP_TARGET),
                )}
                data-test="controller"
                data-controller={id.to_string()}
                style={worn_style(id, held).port_style()}
                key={id.to_string()}
                ondragover={link.callback(move |e: DragEvent| {
                    e.prevent_default();
                    Msg::DragOver(Some(id))
                })}
                ondragleave={link.callback(move |_: DragEvent| Msg::DragOver(None))}
                oncontextmenu={link.callback(move |e: MouseEvent| {
                    e.prevent_default();
                    e.stop_propagation();

                    Msg::Menu(Some((
                        id,
                        (f64::from(e.client_x()), f64::from(e.client_y())),
                    )))
                })}
                ondrop={link.callback(move |e: DragEvent| {
                    e.prevent_default();
                    Msg::DropOn(id)
                })}
            >
                <span
                    class={class::JOINED_GRIP}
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
                    title={self.l10n.text("controllers-reorder-hint")}
                >
                    <icon name="bars-3" />
                </span>
                <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::JOINED_CELL, class::COLOURED, narrowed.then_some(class::ACTIVE))}>
                    <span class={class::CONTROLLER_DOT} aria-hidden="true" />
                    <ControllerName
                        controller={id}
                        class={class::CONTROLLER_CELL_NAME}
                        test="controller-name"
                        active={narrowed}
                        title={self.l10n.text("controllers-narrow-hint")}
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::Narrow((!narrowed).then_some(id))
                        })}
                    />
                    <span class={class::CONTROLLER_PROTOCOL} data-test="controller-protocol">
                        {self.l10n.text(protocol_key(held.protocol))}
                    </span>
                    <ControllerMeters controller={id} line=true class={class::CONTROLLER_HIT} />
                </div>
                if let Some(control) = side(&self.global, id, Direction::Input) {
                    {self.device_problem_badge(
                        control,
                        RoutingAxis::To,
                        RoutingKind::Control(Direction::Input),
                        "controller-wire-in",
                    )}
                }

                if let Some(feedback) = side(&self.global, id, Direction::Output) {
                    {self.device_problem_badge(
                        feedback,
                        RoutingAxis::From,
                        RoutingKind::Control(Direction::Output),
                        "controller-wire-out",
                    )}
                }
                <button
                    type="button"
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::JOINED_PRESS)}
                    data-test="controller-mappings"
                    title={self.l10n.text("controllers-mappings-hint")}
                    onclick={
                        let open_windows = self.open_windows.clone();

                        Callback::from(move |_: MouseEvent| {
                            open_windows.show(WindowKind::Midi(Some(id)));
                        })
                    }
                >
                    <icon name="link" />
                </button>
                <button
                    type="button"
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::JOINED_PRESS)}
                    data-test="controller-config"
                    title={self.l10n.text("controllers-config-hint")}
                    onclick={link.callback(move |_: MouseEvent| Msg::Configure(id))}
                >
                    <icon name="cog-6-tooth" />
                </button>
                <button
                    ref={anchor}
                    type="button"
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::JOINED_PRESS, class::JOINED_PRESS_DANGER)}
                    data-test="controller-remove"
                    title={self.l10n.text("controllers-remove-hint")}
                    onclick={link.callback(move |_: MouseEvent| Msg::ArmRemove(Some(id)))}
                >
                    <icon name="trash" class={class::DANGER} />
                </button>

                {confirm}
            </div>
        }
    }

    /// How many mappings name this controller, which is what removing it costs.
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

        let taken_up = local.is_none();
        let driving = taken.is_some_and(|held| held.driving);

        let elsewhere = device
            .driven_by
            .is_some_and(|by| Some(by) != self.machine());

        let name = local
            .and_then(|local| held.iter().find(|&&(id, _)| id == local))
            .map(|(id, one)| label(*id, one))
            .unwrap_or_else(|| device.name.clone());

        html! {
            <div
                class={classes!(class::ENTITY_ROW, class::JOINED_ROW)}
                data-test="controller-remote"
                data-taken={local.is_some().to_string()}
                key={format!("{machine}:{remote}")}
            >
                <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::JOINED_CELL)}>
                    <icon name="globe-alt" aria-hidden="true" />
                    <span class={class::FILL}>{name}</span>
                    <div class={classes!(cluster(Gap::Normal, Justify::Start, Align::Center, false, false), class::JOINED_FACTS)}>
                        <span class={class::JOINED_FACT} data-test="controller-from">
                            {self.l10n.msg(
                                "controllers-from",
                                &args([("machine", machine.to_string())]),
                            )}
                        </span>
                    </div>
                </div>
                <Toggle
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::JOINED_PRESS, local.is_some().then_some(class::ACTIVE))}
                    test="controller-listen"
                    pressed={local.is_some()}
                    title={self.l10n.text("controllers-listen-hint")}
                    onclick={link.callback(move |_: MouseEvent| {
                        Msg::Listen(machine, remote, taken_up)
                    })}
                >
                    <icon name="signal" />
                </Toggle>
                if device.feedback {
                    <Toggle
                        class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::JOINED_PRESS, driving.then_some(class::ACTIVE))}
                        test="controller-drive"
                        pressed={driving}
                        disabled={elsewhere || local.is_none()}
                        title={self.l10n.text(match elsewhere {
                            true => "controllers-drive-taken",
                            false => "controllers-drive-hint",
                        })}
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::Drive(machine, remote, !driving)
                        })}
                    >
                        <icon name="arrow-uturn-left" />
                    </Toggle>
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
pub(crate) struct ControllerNameProps {
    pub(crate) controller: ControllerId,
    #[prop_or_default]
    pub(crate) class: Classes,
    /// What to say where the controller is gone, which each window words in its
    /// own way. Its own id where nothing is given.
    #[prop_or_default]
    pub(crate) fallback: Option<AttrValue>,
    /// What the press does, where the chip is one. The window that owns it says
    /// so, since a controller is pressed for a different reason in each.
    #[prop_or_default]
    pub(crate) title: Option<AttrValue>,
    /// Whether this is the controller its window is narrowed to, drawn on the
    /// chip rather than beside it. Left out where the press is not a narrowing
    /// and so has nothing to be on or off.
    #[prop_or_default]
    pub(crate) active: Option<bool>,
    #[prop_or_default]
    pub(crate) onclick: Option<Callback<MouseEvent>>,
    #[prop_or_default]
    pub(crate) oncontextmenu: Option<Callback<MouseEvent>>,
    #[prop_or_default]
    pub(crate) test: Option<AttrValue>,
}

/// **What to call a controller this desk does not hold**, where `gone` is how
/// the asking window words one that was removed. The empty id is the one a
/// mapping added by hand carries until somebody chooses a controller for it:
/// nothing has gone, so it is not said to have.
pub(crate) fn missing_key(controller: ControllerId, gone: &'static str) -> &'static str {
    match controller.is_empty() {
        true => "midi-group-unchosen",
        false => gone,
    }
}

/// A controller named the way it looks: its own ground, its own text, its own
/// glyphs. One place decides that, so every window naming a controller agrees.
///
/// Where it presses, it is a `<toggle>` undoing the form skin the same way
/// `toggle.toolbar-item` does: it does not share a row, so it takes only its
/// own content's width, and it keeps the port's colour through hover and
/// active rather than losing it to the primary fill every other toggle wears
/// when pressed. Not `bare-button`, which resets the background and the
/// colour too -- those are the whole of what a controller wears.
#[function_component]
pub(crate) fn ControllerName(props: &ControllerNameProps) -> Html {
    let global = use_ctx::<Global>();

    let class = classes!(class::CONTROLLER_NAME, props.class.clone());

    let (style, name) = match held(&global, props.controller) {
        Some(held) => (
            Some(held.style().port_style().to_string()),
            AttrValue::from(label(props.controller, &held)),
        ),
        None => (
            None,
            props
                .fallback
                .clone()
                .unwrap_or_else(|| AttrValue::from(props.controller.to_string())),
        ),
    };

    let oncontextmenu = props.oncontextmenu.clone().unwrap_or_default();

    let title = props.title.clone();

    let Some(onclick) = props.onclick.clone() else {
        return html! {
            <span
                class={classes!(class, props.active.unwrap_or_default().then_some(class::ACTIVE))}
                {style}
                {title}
                data-test={props.test.clone()}
                {oncontextmenu}
            >
                {name}
            </span>
        };
    };

    html! {
        <Toggle
            class={classes!(class, class::CONTROLLER_NAME_PRESS)}
            active={props.active.unwrap_or_default()}
            pressed={props.active}
            test={props.test.clone()}
            {style}
            {title}
            {onclick}
            {oncontextmenu}
        >
            {name}
        </Toggle>
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct ControllerMetersProps {
    pub(crate) controller: ControllerId,
    #[prop_or_default]
    pub(crate) line: bool,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// What a controller is saying, and what it is being told.
#[function_component]
pub(crate) fn ControllerMeters(props: &ControllerMetersProps) -> Html {
    let global = use_ctx::<Global>();

    let ears = |direction| {
        side(&global, props.controller, direction)
            .map(SampleSource::Port)
            .into_iter()
            .collect::<Vec<_>>()
    };

    let bar = |ports: Vec<SampleSource>, outgoing: bool| {
        let (source, with) = match ports.split_first() {
            Some((&first, rest)) => (first, Rc::from(rest)),
            None => (SampleSource::None, Rc::from([] as [SampleSource; 0])),
        };

        let class = classes!(outgoing.then_some(class::OUTGOING));

        match props.line {
            true => html! {
                <LineMeter
                    target={source.target()}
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
            class={classes!(class::CONTROLLER_METERS, props.class.clone())}
            data-test="controller-meters"
        >
            {bar(ears(Direction::Input), false)}
            {bar(ears(Direction::Output), true)}
        </span>
    }
}

#[cfg(test)]
mod tests {
    use api::{
        Carries, Channel, GlobalId, GraphLinkId, GraphNode, GraphPort, Insertion, Kind, Polarity,
        Props, Rule, Signal,
    };

    use crate::error::ErrorSink;
    use crate::state::{Fader, GraphLink, Port};

    use super::*;

    fn global() -> Global {
        Global::new(ErrorSink::new(Callback::noop()))
    }

    /// A bare port, present only so `device_link_failed` has something to
    /// look a channel count up on.
    fn port(global: &Global, id: PortId) {
        let mut ports = global.ports().borrow_mut();

        let crate::state::Entry::Vacant(vacant) = ports.entry(id) else {
            return;
        };

        vacant.insert(Port {
            direction: Direction::Input,
            id,
            order: 0,
            name: String::new(),
            channel: Channel::default(),
            kind: Kind::None,
            midi_enabled: true,
            carries: Carries::of(Signal::Midi),
            style: Style::default(),
            controllers: Vec::new(),
            analyze: false,
            meter: Insertion::PostFaderEffects,
            trim: 1.0,
            output_gain: 1.0,
            output_delay: 0,
            report_latency: None,
            auto_output_delay: false,
            polarity: Polarity::default(),
            balance: 0.0,
            monitor: false,
            connected: true,
            disconnectable: false,
            record: false,
            desktop: false,
            device: false,
            app_hold: api::AppHold::Suggest,
            width: api::STRIP_UNITS,
            layout: None,
            fader: Fader::default(),
            outputs: HashMap::new(),
        });
    }

    fn link(global: &Global, port: PortId, enabled: bool, failed: bool) {
        link_with_rule(global, port, Rule::always(), enabled, failed);
    }

    fn link_with_rule(global: &Global, port: PortId, rule: Rule, enabled: bool, failed: bool) {
        global.graph_links().borrow_mut().insert(
            GraphLinkId::new(1),
            GraphLink {
                port,
                target: api::LinkTarget::Port { channel: 0 },
                direction: api::Direction::Input,
                rule,
                enabled,
                exclusive: false,
                failed,
                links_itself: false,
                also_linked: Vec::new(),
                seen: 0,
            },
        );
    }

    /// An external device's single port, named so a rule can single it out.
    fn external_port(global: &Global, node_name: &str, direction: Direction) {
        let node_id = GlobalId::new(10);
        let port_id = GlobalId::new(11);

        let mut node_props = Props::new();
        node_props.insert("node.name", node_name);

        global.graph_nodes().borrow_mut().insert(
            node_id,
            GraphNode {
                id: node_id,
                props: node_props,
            },
        );

        global.graph_ports().borrow_mut().insert(
            port_id,
            GraphPort {
                id: port_id,
                node: node_id,
                direction,
                props: Props::new(),
            },
        );
    }

    /// **A mapping follows its controller's protocol**, and a round trip
    /// through the other protocol loses neither form of its trigger. Another
    /// controller's mapping is left alone.
    #[test]
    fn a_mapping_follows_its_controllers_protocol() {
        let global = global();
        let (ours, theirs) = (ControllerId::new(1), ControllerId::new(2));

        for (id, order) in [(ours, 0), (theirs, 1)] {
            let held = Controller {
                order,
                ..Controller::default()
            };

            global.set_config(
                Controller::key(id),
                held.encode().expect("a controller encodes"),
                Controller::SCOPE,
            );
        }

        let mapping = |controller| api::MidiMapping {
            controller,
            control: api::ControlAddress::Global {
                control: api::GlobalControl::Play,
            },
            trigger: api::Trigger {
                channel: 3,
                controller: 9,
                ..api::Trigger::default()
            },
            mode: api::MidiMode::default(),
            takeover: api::Takeover::default(),
            range: None,
            enabled: true,
        };

        let store = |id: u64, held: api::MidiMapping| {
            global.set_config(
                api::MidiMapping::key(api::MidiBindingId::new(id)),
                held.encode().expect("a mapping encodes"),
                api::MidiMapping::SCOPE,
            );
        };

        store(1, mapping(ours));
        store(2, mapping(theirs));

        let trigger = |id: u64| {
            midi_mappings::mappings(&global)
                .into_iter()
                .find(|(held, _)| *held == api::MidiBindingId::new(id))
                .map(|(_, mapping)| mapping.trigger)
                .expect("the mapping is there")
        };

        assert!(set_protocol(&global, ours, MidiProtocol::Mcu));
        assert!(trigger(1).mcu().is_some(), "the mapping stayed raw");
        assert!(
            trigger(2).mcu().is_none(),
            "another controller's mapping moved"
        );

        let mcu = trigger(1).mcu();

        assert!(set_protocol(&global, ours, MidiProtocol::Raw));
        let back = trigger(1);
        assert!(back.mcu().is_none());
        assert_eq!(
            (back.channel, back.controller),
            (3, 9),
            "the raw form was lost"
        );

        assert!(set_protocol(&global, ours, MidiProtocol::Mcu));
        assert_eq!(trigger(1).mcu(), mcu, "the Mackie Control form was lost");
    }

    /// **A device the daemon keeps refusing shows on the controller's own
    /// row**, the same missing-device shape as an unplugged interface.
    #[test]
    fn a_refused_device_link_is_seen_on_its_port() {
        let global = global();
        let id = PortId::new(1);

        port(&global, id);
        link(&global, id, true, true);

        assert!(device_link_failed(&global, id));
    }

    /// A link that has never been asked to bind, or one still doing so, is
    /// not shown as refused.
    #[test]
    fn a_link_that_has_not_failed_is_not_shown_as_one() {
        let global = global();
        let id = PortId::new(1);

        port(&global, id);
        link(&global, id, true, false);

        assert!(!device_link_failed(&global, id));
    }

    /// A disabled rule is already shown as off; it is not also shown as
    /// refused, whatever it last did before it was disabled.
    #[test]
    fn a_disabled_link_is_not_shown_as_failed() {
        let global = global();
        let id = PortId::new(1);

        port(&global, id);
        link(&global, id, false, true);

        assert!(!device_link_failed(&global, id));
    }

    /// **Listen says why it cannot hear**: with no controller, with none
    /// joined to an input, and with every input unplugged; and it can as soon
    /// as one input is joined and reachable.
    #[test]
    fn listen_says_why_nothing_can_be_heard() {
        use super::midi_mapping_config::listen_blocked;

        let global = global();
        assert_eq!(listen_blocked(&global), Some("midi-listen-no-controller"));

        let controller = ControllerId::new(1);
        global.set_config(
            Controller::key(controller),
            Controller::default()
                .encode()
                .expect("a controller encodes"),
            Controller::SCOPE,
        );
        assert_eq!(listen_blocked(&global), Some("midi-listen-no-input"));

        let id = PortId::new(1);
        port(&global, id);

        if let Some(held) = global.ports().borrow_mut().get_mut(&id) {
            held.controllers.push(controller);
        }

        assert_eq!(listen_blocked(&global), None, "a joined input with no link");

        link_with_rule(
            &global,
            id,
            Rule::equals("node.name", "Interface"),
            true,
            false,
        );
        assert_eq!(listen_blocked(&global), Some("midi-listen-unplugged"));

        external_port(&global, "Interface", Direction::Output);
        assert_eq!(listen_blocked(&global), None, "the device is back");
    }

    /// **An unplugged device shows on the controller's row too**, even
    /// though nothing was ever refused: the device's port just left the
    /// graph, which `device_link_failed` cannot see.
    #[test]
    fn an_unplugged_device_is_shown_as_not_connected() {
        let global = global();
        let id = PortId::new(1);

        port(&global, id);
        link_with_rule(
            &global,
            id,
            Rule::equals("node.name", "Interface"),
            true,
            false,
        );

        assert!(device_link_absent(&global, id));
    }

    /// The device the rule names is right there in the graph, so nothing is
    /// wrong with the link.
    #[test]
    fn a_device_the_rule_still_reaches_is_not_shown_as_absent() {
        let global = global();
        let id = PortId::new(1);

        port(&global, id);
        link_with_rule(
            &global,
            id,
            Rule::equals("node.name", "Interface"),
            true,
            false,
        );
        external_port(&global, "Interface", Direction::Output);

        assert!(!device_link_absent(&global, id));
    }

    /// A link the daemon is actively refusing is shown as refused, not as
    /// merely absent -- the two badges never both apply.
    #[test]
    fn a_failed_link_is_not_also_shown_as_absent() {
        let global = global();
        let id = PortId::new(1);

        port(&global, id);
        link_with_rule(
            &global,
            id,
            Rule::equals("node.name", "Interface"),
            true,
            true,
        );

        assert!(!device_link_absent(&global, id));
    }

    /// A channel nobody has picked a device for has no link at all, so it
    /// is not reported as absent either -- there is nothing missing yet.
    #[test]
    fn a_channel_with_no_link_is_not_shown_as_absent() {
        let global = global();
        let id = PortId::new(1);

        port(&global, id);

        assert!(!device_link_absent(&global, id));
    }
}
