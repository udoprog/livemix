//! Every MIDI mapping there is, as a table.

use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::components::{
    Choice, Confirm, ControlAddress, ControlAddressExt, ControllerMenu, LineMeter, Note, Select,
    Switch, controllers, mcu, midi_mapping_config,
};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{OpenWindows, Ticker, WindowKind};

/// **What one trigger listens for, without naming the controller.**
pub(crate) fn reads_as(l10n: &L10n, trigger: api::Trigger) -> String {
    if let Some(mcu) = trigger.mcu() {
        return mcu::name(l10n, mcu).to_string();
    }

    let what = match trigger.note {
        true => "midi-reads-note",
        false => "midi-reads-controller",
    };

    l10n.msg(
        what,
        &args([
            ("number", trigger.controller.to_string()),
            ("channel", (trigger.channel + 1).to_string()),
        ]),
    )
}

/// **Every mapping this desk holds, in a stable order.**
pub(crate) fn mappings(global: &Global) -> Vec<(api::MidiBindingId, api::MidiMapping)> {
    let mut out = global
        .configs()
        .borrow()
        .iter()
        .filter_map(|(key, payload)| {
            Some((
                api::MidiMapping::id_of(key)?,
                api::MidiMapping::decode(payload)?,
            ))
        })
        .collect::<Vec<_>>();

    out.sort_by_key(|&(id, _)| id);
    out
}

/// The mappings that move one control. Usually none, occasionally one, and the
/// case worth drawing for is two.
pub(crate) fn mappings_of(
    global: &Global,
    address: ControlAddress,
) -> Vec<(api::MidiBindingId, api::MidiMapping)> {
    mappings(global)
        .into_iter()
        .filter(|(_, mapping)| mapping.control == address)
        .collect()
}

/// **Move one field of one mapping and write the whole thing back.**
pub(crate) fn edit(
    global: &Global,
    id: api::MidiBindingId,
    edit: impl FnOnce(&mut api::MidiMapping),
) {
    let key = api::MidiMapping::key(id);

    let Some(mut mapping) = global
        .configs()
        .borrow()
        .get(&key)
        .and_then(api::MidiMapping::decode)
    else {
        return;
    };

    edit(&mut mapping);

    if let Some(payload) = mapping.encode() {
        global.set_config(key, payload, api::MidiMapping::SCOPE);
    }
}

/// Forget one mapping.
pub(crate) fn clear(global: &Global, id: api::MidiBindingId) {
    global.remove_config(api::MidiMapping::key(id), api::MidiMapping::SCOPE);
}

/// How long after a message a mapping still reads as *being touched*, in
/// milliseconds.
const MOVING_MS: u64 = 400;

/// How often this window asks what the controllers are doing.
const POLL_MS: i32 = 100;

pub(crate) enum Msg {
    Changed,
    SetEnabled(api::MidiBindingId, bool),
    Configure(api::MidiBindingId),
    ControllerMenu(Option<(api::ControllerId, (f64, f64))>),
    Add,
    Narrow(Option<api::ControllerId>),
    ArmClear(Option<api::MidiBindingId>),
    Clear(api::MidiBindingId),
    Reattach(api::ControllerId, api::ControllerId),
    ShowController,
    Poll,
    Arrived(api::MidiMonitorResponse),
    SetGlobal(Global),
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
}

pub(crate) struct MidiMappings {
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    _configs: Listener<Change<api::ConfigKey>>,
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _dcas: Listener<Change<api::DcaId>>,
    sources: Vec<api::MidiSource>,
    now: u64,
    ticker: Ticker,
    confirm_clear: Option<api::MidiBindingId>,
    controller_menu: Option<(api::ControllerId, (f64, f64))>,
    clear_anchor: NodeRef,
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The controller this window is narrowed to. Carried by the window rather
    /// than held here, so it survives a layout the way a routing filter does.
    #[prop_or_default]
    pub(crate) only: Option<api::ControllerId>,
}

impl Component for MidiMappings {
    type Message = Msg;
    type Properties = Props;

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
        let _buses = global.on_buses(link.callback(|_| Msg::Changed));
        let _dcas = global.on_dcas(link.callback(|_| Msg::Changed));

        let ticker = Ticker::every(ctx, POLL_MS, || Msg::Poll);
        link.send_message(Msg::Poll);

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            _configs,
            _ports,
            _buses,
            _dcas,
            sources: Vec::new(),
            now: 0,
            ticker,
            confirm_clear: None,
            controller_menu: None,
            clear_anchor: NodeRef::default(),
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.ticker.stop();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::ShowController => {
                self.open_windows.show(WindowKind::Controllers(None));
                false
            }
            Msg::Poll => {
                if !self.ticker.claim() {
                    return false;
                }

                self.global
                    .midi_monitor(0, ctx.link().callback(Msg::Arrived));
                false
            }
            Msg::Arrived(response) => {
                self.ticker.release();

                let now = response.now;

                let lit = |at: u64| {
                    self.sources
                        .iter()
                        .flat_map(|source| source.state.iter())
                        .any(|state| at.saturating_sub(state.at) <= MOVING_MS)
                };

                let watching = lit(now) || lit(self.now);

                let moved = self.sources != response.sources || (self.now != now && watching);

                self.sources = response.sources;
                self.now = now;
                moved
            }
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetEnabled(id, enabled) => {
                edit(&self.global, id, |mapping| mapping.enabled = enabled);
                false
            }
            Msg::ControllerMenu(at) => {
                self.controller_menu = at;
                true
            }
            Msg::Configure(id) => {
                self.open_windows.show(WindowKind::MidiMapping(id));
                false
            }
            Msg::Add => {
                let id = api::MidiBindingId::new(crate::ui::random_u64());

                let controller = controllers::controllers(&self.global).into_iter().next();

                let protocol = controller
                    .as_ref()
                    .map(|(_, held)| held.protocol)
                    .unwrap_or_default();

                let mapping = api::MidiMapping {
                    controller: controller.map(|(id, _)| id).unwrap_or_default(),
                    control: api::ControlAddress::Global {
                        control: api::GlobalControl::Play,
                    },
                    trigger: midi_mapping_config::trigger_for(protocol, api::Trigger::default()),
                    mode: api::MidiMode::Absolute,
                    takeover: api::Takeover::default(),
                    range: None,
                    enabled: false,
                };

                if let Some(payload) = mapping.encode() {
                    self.global.set_config(
                        api::MidiMapping::key(id),
                        payload,
                        api::MidiMapping::SCOPE,
                    );
                }

                self.open_windows.show(WindowKind::MidiMapping(id));
                false
            }
            Msg::Narrow(controller) => {
                self.open_windows.show(WindowKind::Midi(controller));
                true
            }
            Msg::ArmClear(armed) => {
                self.confirm_clear = armed;
                true
            }
            Msg::Clear(id) => {
                self.confirm_clear = None;
                clear(&self.global, id);
                self.open_windows.close(WindowKind::MidiMapping(id));
                false
            }
            Msg::Reattach(dead, to) => {
                let orphans = self
                    .mappings()
                    .into_iter()
                    .filter(|(_, mapping)| mapping.controller == dead)
                    .map(|(id, _)| id)
                    .collect::<Vec<_>>();

                for id in orphans {
                    edit(&self.global, id, |mapping| mapping.controller = to);
                }

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let mappings = self.mappings();

        let narrowed = ctx.props().only;

        let groups = {
            let known = controllers::controllers(&self.global);

            let mut groups: Vec<(api::ControllerId, Vec<_>)> = Vec::new();

            for (id, mapping) in mappings {
                if narrowed.is_some_and(|only| only != mapping.controller) {
                    continue;
                }

                match groups
                    .iter_mut()
                    .find(|(held, _)| *held == mapping.controller)
                {
                    Some((_, run)) => run.push((id, mapping)),
                    None => groups.push((mapping.controller, vec![(id, mapping)])),
                }
            }

            groups.sort_by_key(|(id, _)| {
                let name = known
                    .iter()
                    .find(|(held, _)| held == id)
                    .map(|(held, holding)| controllers::label(*held, holding));

                (name.is_none(), name.unwrap_or_else(|| id.to_string()))
            });

            groups
        };

        let rows = groups.into_iter().flat_map(|(controller, run)| {
            let style = controllers::held(&self.global, controller)
                .map(|held| held.style().port_style().to_string());

            let heading = html! {
                <span
                    class="entity-heading midi-group"
                    data-test="midi-group"
                    data-controller={controller.to_string()}
                    {style}
                    oncontextmenu={link.callback(move |e: MouseEvent| {
                        e.prevent_default();
                        e.stop_propagation();

                        Msg::ControllerMenu(Some((
                            controller,
                            (f64::from(e.client_x()), f64::from(e.client_y())),
                        )))
                    })}
                    title={self.l10n.text("controller-menu-open")}
                >
                    <controllers::ControllerName
                        {controller}
                        class="midi-group-name"
                        fallback={self.l10n.text("midi-group-gone")}
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::Narrow(Some(controller))
                        })}
                        oncontextmenu={link.callback(move |e: MouseEvent| {
                            e.prevent_default();
                            e.stop_propagation();

                            Msg::ControllerMenu(Some((
                                controller,
                                (f64::from(e.client_x()), f64::from(e.client_y())),
                            )))
                        })}
                    />
                    <controllers::ControllerMeters {controller} line=true class="stacked" />
                </span>
            };

            std::iter::once(heading).chain(run.into_iter().map(|(id, mapping)| {
            let address = mapping.control;
            let control = self.control_name(address);

            let armed = self.confirm_clear == Some(id);

            let touched = self.touched(&mapping);

            let confirm = armed.then(|| {
                html! {
                    <Confirm
                        prompt={self.l10n.text("midi-clear-prompt")}
                        cost={self.l10n.msg(
                            "midi-clear-cost-of",
                            &args([("control", control.to_string())]),
                        )}
                        action={self.l10n.text("midi-clear-action")}
                        anchor={self.clear_anchor.clone()}
                        test="midi-clear-confirm"
                        onconfirm={link.callback(move |()| Msg::Clear(id))}
                        oncancel={link.callback(|()| Msg::ArmClear(None))} />
                }
            });

            let enabled = mapping.enabled;

            html! {
                <div
                    class="entity-row midi-row"
                    key={id.to_string()}
                    data-test="midi-row"
                    data-touched={touched.is_some().to_string()}
                    data-enabled={enabled.to_string()}
                >
                    <div class="entity-name midi-subject">
                        <span class="midi-subject-name" data-test="midi-control">{control}</span>
                        <span
                            class="midi-subject-address"
                            data-test="midi-address"
                            title={address.to_string()}
                        >
                            {address.to_string()}
                        </span>
                    </div>

                    <div class="entity-cell midi-mapping">
                        if let Some(why) = self.deaf(&mapping) {
                            <button
                                type="button"
                                class="btn btn-bare"
                                data-test="midi-deaf"
                                title={self.l10n.text(why)}
                                onclick={link.callback(|_: MouseEvent| Msg::ShowController)}
                            >
                                <span class="icon exclamation-triangle danger" />
                            </button>
                        }

                        <span class="midi-listens" data-test="midi-listens">
                            {reads_as(&self.l10n, mapping.trigger)}
                        </span>
                    </div>

                    <div class="entity-cell midi-reading" data-test="midi-reading">
                        <span>{self.l10n.text(mode_key(mapping.mode))}</span>

                        if let Some(range) = mapping.range {
                            <span
                                class="midi-narrowed"
                                data-test="midi-narrowed"
                                title={self.l10n.text("midi-narrowed-hint")}
                            >
                                {self.l10n.msg("midi-narrowed", &args([
                                    ("low", range.low.to_string()),
                                    ("high", range.high.to_string()),
                                ]))}
                            </span>
                        }
                    </div>

                    <div class="entity-cell midi-switch">
                        <Switch
                            on={enabled}
                            test="midi-enabled"
                            title={self.l10n.text("midi-enabled-hint")}
                            onchange={link.callback(move |on| Msg::SetEnabled(id, on))} />
                    </div>

                    <div class="entity-actions">
                        <div class="segmented">
                            <button
                                type="button"
                                class="btn"
                                title={self.l10n.text("midi-configure-hint")}
                                data-test="midi-configure"
                                onclick={link.callback(move |_: MouseEvent| Msg::Configure(id))}
                            >
                                <span class="icon cog-6-tooth" />
                            </button>

                            <button
                                ref={armed.then(|| self.clear_anchor.clone()).unwrap_or_default()}
                                type="button"
                                class="btn btn-danger"
                                title={self.l10n.text("midi-clear-hint")}
                                data-test="midi-clear"
                                onclick={link.callback(move |_: MouseEvent| Msg::ArmClear(Some(id)))}
                            >
                                <span class="icon trash" />
                            </button>
                        </div>
                    </div>

                    <span class="midi-hit" data-test="midi-hit">
                        <LineMeter level={touched.unwrap_or(0.0)} midi=true />
                    </span>

                    {confirm}
                </div>
            }
            }))
        });

        let empty = self.mappings().is_empty();

        let devices = self.control_ports();

        let orphans = self
            .orphans()
            .into_iter()
            .map(|(dead, count)| {
                let options = devices
                    .iter()
                    .map(|(id, name)| {
                        Choice::new(*id, AttrValue::from(name.clone())).key(id.to_string())
                    })
                    .collect::<Vec<_>>();

                html! {
                    <div class="entity-row" key={dead.to_string()} data-test="midi-orphans">
                        <div class="entity-name">{
                            self.l10n.msg(
                                "midi-orphaned",
                                &args([
                                    ("device", dead.to_string()),
                                    ("count", count.to_string()),
                                ]),
                            )
                        }</div>
                        <div class="entity-cell">
                            <Select<api::ControllerId>
                                current={dead}
                                options={options}
                                prompt={self.l10n.text("midi-reattach")}
                                test="midi-reattach"
                                onchange={link.callback(move |to| Msg::Reattach(dead, to))} />
                        </div>
                    </div>
                }
            })
            .collect::<Vec<_>>();

        html! {
            <div class="form">
                if let Some(only) = narrowed {
                    <div
                        class="form-wide filter-bar filter-bar-line"
                        data-test="midi-filter"
                    >
                        <span>{self.l10n.text("midi-filtered")}</span>

                        <controllers::ControllerName
                            controller={only}
                            fallback={self.l10n.text("midi-group-gone")}
                            oncontextmenu={link.callback(move |e: MouseEvent| {
                                e.prevent_default();

                                Msg::ControllerMenu(Some((
                                    only,
                                    (f64::from(e.client_x()), f64::from(e.client_y())),
                                )))
                            })}
                        />

                        <button
                            type="button"
                            class="btn"
                            data-test="midi-filter-clear"
                            title={self.l10n.text("window-clear-filter")}
                            onclick={link.callback(|_: MouseEvent| Msg::Narrow(None))}
                        >
                            <span class="icon backspace" aria-hidden="true" />
                        </button>
                    </div>
                }

                if !orphans.is_empty() {
                    <Note
                        text={self.l10n.text("midi-orphaned-hint")}
                        detail={self.l10n.text("midi-orphaned-hint-detail")}
                    />

                    <div
                        class="entity-table form-wide"
                        data-test="midi-orphan-table"
                        style="--entity-columns: auto minmax(0, 1fr);"
                    >
                        { for orphans }
                    </div>
                }

                <div
                    class="entity-table form-wide"
                    data-test="midi-table"
                    style="--entity-columns: minmax(0, 1.2fr) minmax(0, 1fr) auto auto auto;"
                >
                    if empty {
                        <span class="entity-empty">{self.l10n.text("midi-mappings-empty")}</span>
                    } else {
                        { for rows }
                    }

                    <button
                        type="button"
                        class="entity-ghost"
                        data-test="midi-add"
                        title={self.l10n.text("midi-add-hint")}
                        onclick={link.callback(|_: MouseEvent| Msg::Add)}
                    >
                        <span class="icon plus" />
                    </button>
                </div>

                if let Some((controller, at)) = self.controller_menu {
                    <ControllerMenu
                        {controller}
                        {at}
                        on_close={link.callback(|()| Msg::ControllerMenu(None))} />
                }
            </div>
        }
    }
}

impl MidiMappings {
    /// Every mapping this desk holds, in a stable order.
    fn mappings(&self) -> Vec<(api::MidiBindingId, api::MidiMapping)> {
        mappings(&self.global)
    }

    /// Why this mapping can never receive anything, or `None` where it can.
    fn deaf(&self, mapping: &api::MidiMapping) -> Option<&'static str> {
        let Some(held) = controllers::controllers(&self.global)
            .into_iter()
            .find(|&(id, _)| id == mapping.controller)
            .map(|(_, held)| held)
        else {
            return Some("midi-deaf-gone");
        };

        if controllers::is_subscribed(&self.global, mapping.controller) {
            return None;
        }

        if held.side(api::Direction::Input).is_none() {
            return Some("midi-deaf-unjoined");
        }

        let wanted = match mapping.trigger.mcu().is_some() {
            true => api::MidiProtocol::Mcu,
            false => api::MidiProtocol::Raw,
        };

        if held.protocol != wanted {
            return Some("midi-deaf-protocol");
        }

        None
    }

    /// Every controller on this desk, with what it is called.
    fn control_ports(&self) -> Vec<(api::ControllerId, String)> {
        controllers::controllers(&self.global)
            .into_iter()
            .map(|(id, held)| (id, controllers::label(id, &held)))
            .collect()
    }

    /// The removed control ports mappings still name, each with how many name
    /// it.
    fn orphans(&self) -> Vec<(api::ControllerId, usize)> {
        let ports = self.control_ports();

        let mut dead = self
            .mappings()
            .into_iter()
            .map(|(_, mapping)| mapping.controller)
            .filter(|held| !ports.iter().any(|(id, _)| id == held))
            .fold(
                std::collections::BTreeMap::<api::ControllerId, usize>::new(),
                |mut counts, held| {
                    *counts.entry(held).or_default() += 1;
                    counts
                },
            )
            .into_iter()
            .collect::<Vec<_>>();

        dead.sort_by_key(|&(id, _)| id);
        dead
    }

    /// What the control this drives is called.
    fn control_name(&self, address: ControlAddress) -> AttrValue {
        let Some(reading) = address.read(&self.global) else {
            return AttrValue::from(address.to_string());
        };

        midi_mapping_config::control_name(&self.global, address, &reading, &self.l10n)
    }

    /// The message this mapping answers, as a person would read it off a
    /// controller's manual: the device, then what it sent.
    /// Whether the control this mapping listens for is being touched right now.
    /// **How hard the control this mapping listens for was last hit**, as a
    /// fraction of its travel, and `None` where nothing has arrived recently.
    fn touched(&self, mapping: &api::MidiMapping) -> Option<f32> {
        let wanted = match mapping.trigger.mcu() {
            Some(mcu) => mcu.control(),
            None => api::MidiControl {
                channel: mapping.trigger.channel,
                kind: match mapping.trigger.note {
                    true => api::MidiControlKind::Note,
                    false => api::MidiControlKind::Controller,
                },
                number: mapping.trigger.controller,
            },
        };

        let by_channel =
            wanted.kind == api::MidiControlKind::Bend || mapping.trigger.mcu().is_none();

        self.sources
            .iter()
            .filter(|source| {
                source.subject
                    == api::MidiSubject::Controller {
                        id: mapping.controller,
                    }
            })
            .find_map(|source| {
                source.state.iter().find(|state| {
                    state.control.kind == wanted.kind
                        && state.control.number == wanted.number
                        && (!by_channel || state.control.channel == wanted.channel)
                        && self.now.saturating_sub(state.at) <= MOVING_MS
                })
            })
            .map(|state| {
                let full = match mapping.trigger.mcu() {
                    Some(mcu) => mcu.span(),
                    None => api::midi_binding::MIDI_MAX,
                };

                state.value as f32 / full.max(1) as f32
            })
    }
}

/// The l10n key naming one mode. A `match` rather than a formatted key, so a
/// mode added later is a compile error here rather than a missing string.
/// What each mode does, for the hover; see [`Choice::hint`].
pub(crate) fn mode_hint_key(mode: api::MidiMode) -> &'static str {
    match mode {
        api::MidiMode::Absolute => "midi-mode-absolute-hint",
        api::MidiMode::Toggle => "midi-mode-toggle-hint",
        api::MidiMode::Momentary => "midi-mode-momentary-hint",
        api::MidiMode::RelativeTwos => "midi-mode-relative-twos-hint",
        api::MidiMode::RelativeSigned => "midi-mode-relative-signed-hint",
        api::MidiMode::RelativeOffset => "midi-mode-relative-offset-hint",
    }
}

pub(crate) fn mode_key(mode: api::MidiMode) -> &'static str {
    match mode {
        api::MidiMode::Absolute => "midi-mode-absolute",
        api::MidiMode::RelativeTwos => "midi-mode-relative-twos",
        api::MidiMode::RelativeSigned => "midi-mode-relative-signed",
        api::MidiMode::RelativeOffset => "midi-mode-relative-offset",
        api::MidiMode::Toggle => "midi-mode-toggle",
        api::MidiMode::Momentary => "midi-mode-momentary",
    }
}

pub(crate) fn takeover_key(takeover: api::Takeover) -> &'static str {
    match takeover {
        api::Takeover::Now => "midi-takeover-now",
        api::Takeover::Pickup => "midi-takeover-pickup",
        api::Takeover::Scale => "midi-takeover-scale",
    }
}
