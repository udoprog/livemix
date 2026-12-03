//! Every MIDI mapping there is, as a table.

use sockel::{Align, ClusterProps, Gap, Justify, PanelGround};
use web_sys::MouseEvent;
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{
    Choice, Confirm, ControlAddress, ControlAddressExt, ControllerMenu, EntityTable, FilterBar,
    LineMeter, Note, Select, StripName, address_field, control_strip, controllers, mcu,
    midi_mapping_config,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, Value, args};
use crate::state::{Change, Listener};
use crate::ui::{OpenWindows, Ticker, WindowKind};

/// **What one trigger listens for, without naming the controller.**
pub(crate) fn reads_as(l10n: &Phrases, trigger: api::Trigger) -> String {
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
    SetL10n(Phrases),
    SetOpenWindows(OpenWindows),
}

pub(crate) struct MidiMappings {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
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

        let (global, _global_handle) =
            link_ctx::<Self, Global>(link, link.callback(Msg::SetGlobal));

        let (l10n, _l10n_handle) = link_ctx::<Self, Phrases>(link, link.callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx::<Self, OpenWindows>(link, link.callback(Msg::SetOpenWindows));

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
                <div
                    class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::ENTITY_HEADING, class::MIDI_GROUP)}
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
                    <span class={class::MIDI_GROUP_DOT} aria-hidden="true" />
                    <controllers::ControllerName
                        {controller}
                        class={class::MIDI_GROUP_NAME}
                        fallback={self.l10n.text(controllers::missing_key(controller, "midi-group-gone"))}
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
                    if !controller.is_empty() {
                        <controllers::ControllerMeters {controller} line=true class={class::STACKED} />
                    }
                </div>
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

            let unchosen = mapping.controller.is_empty();

            html! {
                <div
                    class={classes!(class::ENTITY_ROW, class::JOINED_ROW)}
                    key={id.to_string()}
                    data-test="midi-row"
                    data-touched={touched.is_some().to_string()}
                    data-enabled={enabled.to_string()}
                >
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_CELL, class::MIDI_CELL)}>
                        <div class={classes!(ClusterProps { gap: Gap::Medium, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::MIDI_SUBJECT)}>
                            <span class={classes!(class::JOINED_NAME, (!enabled).then_some(class::OFF))} data-test="midi-control">
                                if let Some(target) = control_strip(address) {
                                    <StripName {target} class={class::STRIP_REF_TEXT} name={control.clone()} />
                                } else {
                                    {control}
                                }
                            </span>
                            <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_FACTS)}>
                                <span
                                    class={classes!(class::JOINED_FACT, class::JOINED_FACT_LONG)}
                                    data-test="midi-address"
                                    title={address.to_string()}
                                >
                                    {address_field::shown(&self.global, &self.l10n, &address.to_string())}
                                </span>

                                if let Some(why) = self.deaf(&mapping) {
                                    <sockel::Button
                                        class={class::MIDI_DEAF}
                                        variant={sockel::ButtonVariant::Quiet}
                                        icon={html! { <icon name="exclamation-triangle" class={class::DANGER} /> }}
                                        testid="midi-deaf"
                                        title={self.l10n.text(why)}
                                        onclick={link.callback(move |_: MouseEvent| match unchosen {
                                            true => Msg::Configure(id),
                                            false => Msg::ShowController,
                                        })}
                                    />
                                }

                                <span class={class::JOINED_FACT} data-test="midi-listens">
                                    {reads_as(&self.l10n, mapping.trigger)}
                                </span>

                                <span class={class::JOINED_FACT} data-test="midi-reading">
                                    <span>{self.l10n.text(mode_key(mapping.mode))}</span>

                                    if let Some(range) = mapping.range {
                                        {" "}
                                        <span
                                            class={class::MIDI_NARROWED}
                                            data-test="midi-narrowed"
                                            title={self.l10n.text("midi-narrowed-hint")}
                                        >
                                            {self.l10n.msg("midi-narrowed", &args([
                                                ("low", range.low.to_string()),
                                                ("high", range.high.to_string()),
                                            ]))}
                                        </span>
                                    }
                                </span>
                            </div>
                        </div>

                        <span class={class::MIDI_HIT} data-test="midi-hit">
                            <LineMeter level={touched.unwrap_or(0.0)} midi=true />
                        </span>
                    </div>

                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_CELL, class::MIDI_SWITCH)} title={self.l10n.text("midi-enabled-hint")}>
                        <sockel::Switch
                            on={enabled}
                            testid="midi-enabled"
                            label={self.l10n.text("midi-enabled-hint")}
                            on_change={link.callback(move |on| Msg::SetEnabled(id, on))} />
                    </div>

                    <sockel::Button
                        class={class::JOINED_PRESS}
                        icon={html! { <icon name="cog-6-tooth" /> }}
                        title={self.l10n.text("midi-configure-hint")}
                        testid="midi-configure"
                        onclick={link.callback(move |_: MouseEvent| Msg::Configure(id))}
                    />

                    <sockel::Button
                        class={classes!(class::JOINED_PRESS, class::JOINED_PRESS_DANGER)}
                        icon={html! { <icon name="trash" class={class::DANGER} /> }}
                        node_ref={if armed { self.clear_anchor.clone() } else { Default::default() }}
                        title={self.l10n.text("midi-clear-hint")}
                        testid="midi-clear"
                        onclick={link.callback(move |_: MouseEvent| Msg::ArmClear(Some(id)))}
                    />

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
                    <div class={classes!(class::ENTITY_ROW, class::JOINED_ROW)} key={dead.to_string()} data-test="midi-orphans">
                        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_CELL)}>{
                            self.l10n.msg(
                                "midi-orphaned",
                                &args([("count", Value::from(count))]),
                            )
                        }</div>
                        <Select<api::ControllerId>
                            current={dead}
                            options={options}
                            prompt={self.l10n.text("midi-reattach")}
                            test="midi-reattach"
                            class={class::JOINED_SELECT}
                            onchange={link.callback(move |to| Msg::Reattach(dead, to))} />
                    </div>
                }
            })
            .collect::<Vec<_>>();

        html! {
            <div class={class::FORM}>
                if let Some(only) = narrowed {
                    <FilterBar
                        label={self.l10n.text("midi-filtered")}
                        ground={PanelGround::Tint} class={class::FORM_WIDE}
                        test="midi-filter"
                        clear_test="midi-filter-clear"
                        onclear={link.callback(|()| Msg::Narrow(None))}
                    >
                        <controllers::ControllerName
                            controller={only}
                            fallback={self.l10n.text(controllers::missing_key(only, "midi-group-gone"))}
                            oncontextmenu={link.callback(move |e: MouseEvent| {
                                e.prevent_default();

                                Msg::ControllerMenu(Some((
                                    only,
                                    (f64::from(e.client_x()), f64::from(e.client_y())),
                                )))
                            })}
                        />
                    </FilterBar>
                }

                if !orphans.is_empty() {
                    <Note
                        text={self.l10n.text("midi-orphaned-hint")}
                        detail={self.l10n.text("midi-orphaned-hint-detail")}
                    />

                    <EntityTable test="midi-orphan-table" class={class::JOINED_LIST}>
                        { for orphans }
                    </EntityTable>
                }

                <EntityTable
                    test="midi-table"
                    class={class::JOINED_LIST}
                    empty={empty.then(|| self.l10n.text("midi-mappings-empty"))}
                    onadd={link.callback(|_: MouseEvent| Msg::Add)}
                    add_test="midi-add"
                    add_title={self.l10n.text("midi-add-hint")}
                    add_label={self.l10n.text("midi-add")}
                >
                    { for rows }
                </EntityTable>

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
        if mapping.controller.is_empty() {
            return Some("midi-deaf-unchosen");
        }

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

        if controllers::side(&self.global, mapping.controller, api::Direction::Input).is_none() {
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
    /// it. A mapping never pointed at a controller names none, so it is
    /// unfinished rather than orphaned and is left out.
    fn orphans(&self) -> Vec<(api::ControllerId, usize)> {
        let ports = self.control_ports();

        let mut dead = self
            .mappings()
            .into_iter()
            .map(|(_, mapping)| mapping.controller)
            .filter(|held| !held.is_empty())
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
        let Some(reading) = address.read(&self.global, &self.l10n) else {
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
