//! What every strip's latency reads as, and the list of them on the Latency
//! settings page.

use api::{Direction, PortId};
use std::cell::RefCell;
use std::collections::HashMap;

use sockel::{Align, ClusterProps, Gap, Justify};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::clock::span_ms;
use crate::components::{
    ConfigTarget, EntityTable, InlineToggle, Number, NumberField, StripName, StripTarget, form,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Change, Listener, Port};

/// What the latency views need of a strip, taken out of the port it is.
#[derive(Clone)]
pub(crate) struct Strip {
    id: PortId,
    direction: Direction,
    name: String,
    style: api::Style,
    order: u32,
    output_delay: u32,
    report_latency: Option<bool>,
    auto_output_delay: bool,
}

impl Strip {
    pub(crate) fn of(port: &Port) -> Self {
        Self {
            id: port.id,
            direction: port.direction,
            name: port.name.clone(),
            style: port.style,
            order: port.order,
            output_delay: port.output_delay,
            report_latency: port.report_latency,
            auto_output_delay: port.auto_output_delay,
        }
    }

    #[inline]
    pub(crate) fn direction(&self) -> Direction {
        self.direction
    }
}
use crate::ui::{ContextMenu, MenuRow, OpenWindows};

/// What the devices an output is linked to report, in words.
pub(crate) fn device_text(global: &Global, l10n: &Phrases, port: PortId) -> String {
    let clock = global.clock().borrow();

    match global.port_latency(port).and_then(|latency| latency.device) {
        Some(span) => span_ms(l10n, &span, &clock),
        None => l10n.text("latency-device-unknown").to_string(),
    }
}

/// What apps playing through a strip are told, in words: for an output, what
/// its devices report with its delay on top, where it tells anybody at all.
pub(crate) fn told_text(global: &Global, l10n: &Phrases, port: &Strip) -> String {
    let clock = global.clock().borrow();

    let Some(latency) = global.port_latency(port.id) else {
        return l10n.text("latency-unknown").to_string();
    };

    let span = latency.stated;

    match span {
        Some(span) => span_ms(l10n, &span, &clock),
        None => l10n.text("latency-nothing").to_string(),
    }
}

/// How far a strip's own engaged effects hold its sound back, in words, or
/// `None` where they hold nothing back or the graph's rate is not known yet.
pub(crate) fn effects_text(global: &Global, l10n: &Phrases, port: PortId) -> Option<String> {
    let rate = global.clock().borrow().rate.filter(|&rate| rate != 0)?;
    let plugins = global.plugins().borrow();

    let frames = plugins
        .chain(api::ChainHost::Port { id: port })
        .iter()
        .filter(|plugin| plugin.enabled)
        .map(|plugin| {
            dsp::descriptor(plugin.kind).delay_frames(|index| plugin.at(index), rate as f32)
        })
        .sum::<usize>();

    if frames == 0 {
        return None;
    }

    let ms = format!("{:.2}", frames as f64 * 1000.0 / f64::from(rate));
    let ms = ms.trim_end_matches('0').trim_end_matches('.');
    Some(l10n.msg("clock-latency", &args([("ms", ms)])))
}

/// The key an output's latency override reads as.
fn policy_key(report: Option<bool>, compensates: bool) -> &'static str {
    match (report, compensates) {
        (None, true) => "config-report-latency-follow-on",
        (None, false) => "config-report-latency-follow-off",
        (Some(true), _) => "config-report-latency-on",
        (Some(false), _) => "config-report-latency-off",
    }
}

fn policy_icon(report: Option<bool>) -> &'static str {
    match report {
        None => "link",
        Some(true) => "check-circle",
        Some(false) => "no-symbol",
    }
}

pub(crate) enum Msg {
    Changed,
    SetGlobal(Global),
    SetL10n(Phrases),
    SetOpenWindows(OpenWindows),
    Policy(Option<PortId>),
    SetPolicy(PortId, Option<bool>),
    SetDelay(PortId, u32),
    SetActive(String, bool),
    SetEnabled(String, bool),
    SetHighest(bool),
    SetAutoDelay(PortId, bool),
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// Whether the desk hands its outputs' latency back where an output does
    /// not say otherwise.
    pub(crate) compensates: bool,
}

/// **Every strip's latency in one place**: what each output's devices report,
/// its delay and whether apps are told, and what apps playing into each input
/// are told.
pub(crate) struct LatencyList {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    _ports: Listener<Change<PortId>>,
    _clock: Listener<()>,
    _config: Listener<Change<api::ConfigKey>>,
    _plugins: Listener<Change<api::ChainHost>>,
    /// The output whose override menu is open.
    policy: Option<PortId>,
    /// Each output's override press, bound from the row's first drawing so a
    /// menu opened from it always has somewhere to stand.
    anchors: RefCell<HashMap<PortId, NodeRef>>,
}

impl Component for LatencyList {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let link = ctx.link();

        let (global, _global_handle) =
            link_ctx::<Self, Global>(link, link.callback(Msg::SetGlobal));
        let (l10n, _l10n_handle) = link_ctx::<Self, Phrases>(link, link.callback(Msg::SetL10n));
        let (open_windows, _open_windows_handle) =
            link_ctx::<Self, OpenWindows>(link, link.callback(Msg::SetOpenWindows));

        let _ports = global.on_ports(link.callback(|_| Msg::Changed));
        let _clock = global.on_clock(link.callback(|()| Msg::Changed));
        let _config = global.on_config(link.callback(|_| Msg::Changed));
        let _plugins = global.on_plugins(link.callback(|_| Msg::Changed));

        Self {
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            _ports,
            _clock,
            _config,
            _plugins,
            policy: None,
            anchors: RefCell::default(),
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Msg) -> bool {
        match msg {
            Msg::SetActive(device, active) => {
                self.global
                    .update_latency_config(|config| config.set_active(&device, active));
                false
            }
            Msg::SetEnabled(device, enabled) => {
                self.global
                    .update_latency_config(|config| config.set_enabled(&device, enabled));
                false
            }
            Msg::SetAutoDelay(port, enabled) => {
                self.global.set_port_config(
                    port,
                    api::ConfigField::AutoOutputDelay.key(),
                    api::Value::from(enabled),
                );
                false
            }
            Msg::SetHighest(highest) => {
                self.global
                    .update_latency_config(|config| config.highest = highest);
                false
            }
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
            Msg::Policy(policy) => {
                self.policy = policy;
                true
            }
            Msg::SetDelay(port, ms) => {
                self.global.set_port_output_delay(port, ms);
                false
            }
            Msg::SetPolicy(port, report) => {
                self.policy = None;
                self.global.set_port_report_latency(port, report);
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let mut ports = self
            .global
            .ports()
            .borrow()
            .values()
            .map(Strip::of)
            .collect::<Vec<_>>();

        ports.sort_by_key(|port| port.order);

        let outputs = ports
            .iter()
            .filter(|port| port.direction == Direction::Output)
            .map(|port| self.output_row(ctx, port))
            .collect::<Vec<_>>();

        let inputs = ports
            .iter()
            .filter(|port| port.direction == Direction::Input)
            .map(|port| self.input_row(port))
            .collect::<Vec<_>>();

        html! {
            <>
                {form::setting(&self.l10n, "latency-highest", "latency-highest-hint",
                    html! { <sockel::Switch on={self.global.latency_config().highest}
                        testid="latency-highest" on_change={ctx.link().callback(Msg::SetHighest)} /> }, None)}
                {self.devices(ctx)}
                {crate::components::form::heading(&self.l10n, "latency-outputs", None)}
                <EntityTable
                    test="latency-outputs"
                    class={classes!(class::JOINED_LIST, class::LATENCY_LIST)}
                    empty={outputs.is_empty().then(|| self.l10n.text("latency-no-outputs"))}
                >
                    {for outputs}
                </EntityTable>

                {crate::components::form::heading(&self.l10n, "latency-inputs", None)}
                <EntityTable
                    test="latency-inputs"
                    class={classes!(class::JOINED_LIST, class::LATENCY_LIST)}
                    empty={inputs.is_empty().then(|| self.l10n.text("latency-no-inputs"))}
                >
                    {for inputs}
                </EntityTable>

                {self.policy_menu(ctx)}
            </>
        }
    }
}

impl LatencyList {
    /// Every device the outputs are linked to, each with its compensation
    /// switch and the press enabling it. A disabled device keeps its switch's
    /// position but it no longer counts, so the switch is out of play.
    fn devices(&self, ctx: &Context<Self>) -> Html {
        let devices = self.global.latency_devices();
        let empty = devices.is_empty();
        let link = ctx.link();
        let rows = devices.into_iter().map(|device| {
            let enabled = device.enabled;
            let counts = enabled && device.active;
            let reading = device.latency.as_ref().map(|span|
                span_ms(&self.l10n, span, &self.global.clock().borrow()))
                .unwrap_or_else(|| self.l10n.text("latency-unknown").to_string());
            let named = args([("device", device.description.clone())]);
            let active_name = device.name.clone();
            let enabled_name = device.name.clone();
            html! {
                <div class={classes!(class::ENTITY_ROW, class::JOINED_ROW)} data-test="latency-external-device"
                    data-device={device.name.clone()} key={device.name.clone()}>
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_CELL, class::LATENCY_CELL)}>
                        <span class={classes!(class::JOINED_NAME, class::LATENCY_NAME, (!counts).then_some(class::OFF))}
                            title={device.description.clone()}>{device.description.clone()}</span>
                        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_FACTS, class::LATENCY_FACTS)}>
                            <span class={class::JOINED_FACT} data-test="latency-external-reading">{reading}</span>
                        </div>
                    </div>
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_CELL, class::LATENCY_DEVICE_SWITCH)}
                        title={self.l10n.msg("latency-device-use", &named)}>
                        <sockel::Switch on={device.active} testid="latency-device-include" disabled={!enabled}
                            label={self.l10n.msg("latency-device-use", &named)}
                            on_change={link.callback(move |on| Msg::SetActive(active_name.clone(), on))} />
                    </div>
                    <InlineToggle class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::JOINED_PRESS, enabled.then_some(class::ACTIVE))}
                        pressed={enabled} test="latency-device-enabled"
                        title={self.l10n.msg("latency-device-enabled", &named)}
                        onclick={link.callback(move |_: MouseEvent| Msg::SetEnabled(enabled_name.clone(), !enabled))}>
                        <icon name="power" />
                    </InlineToggle>
                </div>
            }
        });
        html! {
            <>
                {form::heading(&self.l10n, "latency-devices", Some(html! {
                    <crate::ui::Help text={self.l10n.text("latency-devices-hint")} />
                }))}
                <EntityTable test="latency-devices" class={classes!(class::JOINED_LIST, class::LATENCY_LIST)}
                    empty={empty.then(|| self.l10n.text("latency-no-devices"))}>
                    {for rows}
                </EntityTable>
            </>
        }
    }

    /// One output's row. Where the list is as narrow as a docked window, the
    /// device reading gives way to what apps are told, which already counts
    /// it; the detail's title and the strip's own settings still hold both.
    fn output_row(&self, ctx: &Context<Self>, port: &Strip) -> Html {
        let link = ctx.link();
        let id = port.id;
        let open = self.policy == Some(id);
        let anchor = self.anchors.borrow_mut().entry(id).or_default().clone();
        let policy = self
            .l10n
            .text(policy_key(port.report_latency, ctx.props().compensates));
        let device = self.device(id);
        let told = self.told(port);
        let effects = self.effects(id);
        let auto = port.auto_output_delay;
        let reading = self.global.port_latency(id);
        let available = reading
            .as_ref()
            .is_some_and(|reading| reading.automatic_delay_available);
        let automatic_ms = reading
            .as_ref()
            .map_or(0.0, |reading| reading.automatic_delay_ms);
        let compact_told = reading
            .as_ref()
            .and_then(|reading| reading.stated.as_ref())
            .map(|span| span_ms(&self.l10n, span, &self.global.clock().borrow()))
            .unwrap_or_else(|| self.l10n.text("latency-reading-unavailable").to_string());
        let delay_text = format!("{automatic_ms:.2}");
        let delay_text = delay_text.trim_end_matches('0').trim_end_matches('.');
        let added = self
            .l10n
            .msg("latency-auto-added", &args([("time", delay_text)]));
        let added_short = self
            .l10n
            .msg("latency-auto-added-short", &args([("time", delay_text)]));
        let auto_hint = self.l10n.text(if available {
            "latency-auto-delay-hint"
        } else {
            "latency-auto-delay-unavailable"
        });
        let facts_title = [
            Some(device.clone()),
            auto.then(|| added.clone()),
            Some(told.clone()),
            effects.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" \u{b7} ");

        html! {
            <div
                class={classes!(class::ENTITY_ROW, class::JOINED_ROW)}
                data-test="latency-output"
                style={port.style.port_style()}
                key={id.to_string()}
            >
                <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_CELL, class::COLOURED, class::LATENCY_CELL)}>
                    <span class={classes!(class::JOINED_NAME, class::LATENCY_NAME)} data-test="latency-name">
                        <StripName
                            target={StripTarget::Port(port.direction, port.id)}
                            class={class::STRIP_REF_TEXT}
                            name={AttrValue::from(port.name.clone())} />
                    </span>
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_FACTS, class::LATENCY_FACTS)} title={facts_title}>
                        <span class={classes!(class::JOINED_FACT, class::LATENCY_DEVICE)} data-test="latency-device">
                            {device}
                        </span>
                        if auto {
                            <span class={class::JOINED_FACT} data-test="latency-auto-delay-value">
                                <span class={class::LATENCY_READING_FULL}>{added.clone()}</span>
                                <span class={class::LATENCY_READING_SHORT}>{added_short}</span>
                            </span>
                        }
                        <span class={classes!(class::JOINED_FACT, class::JOINED_FACT_LONG, auto.then_some(class::LATENCY_TOLD_AUTO))} data-test="latency-told">
                            <span class={class::LATENCY_READING_FULL}>{told.clone()}</span>
                            <span class={class::LATENCY_READING_SHORT}>{compact_told}</span>
                        </span>
                        {Self::effects_fact(effects)}
                    </div>
                </div>
                <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_CELL, class::LATENCY_DELAY)} title={self.l10n.text("config-output-delay")}>
                    <NumberField<u32>
                        number={
                            Number::new(Some(port.output_delay), 0, api::MAX_OUTPUT_DELAY_MS)
                                .title(self.l10n.text("config-output-delay"))
                                .unit(self.l10n.text("unit-ms"))
                                .test("latency-delay")
                        }
                        on_commit={link.callback(move |ms| Msg::SetDelay(id, ms))}
                    />
                </div>

                <InlineToggle class={classes!(sockel::class::BUTTON, sockel::class::ICON, class::JOINED_PRESS, auto.then_some(class::ACTIVE))}
                    pressed={auto} title={format!("{}: {}. {}", self.l10n.text("config-auto-output-delay"), added, auto_hint)}
                    test="latency-auto-delay" onclick={link.callback(move |_: MouseEvent| Msg::SetAutoDelay(id, !auto))}>
                    <icon name="clock" />
                </InlineToggle>
                <sockel::Button
                    node_ref={anchor}
                    class={classes!(class::JOINED_PRESS)}
                    icon={html! { <icon name={policy_icon(port.report_latency)} /> }}
                    testid="latency-policy"
                    data={vec![("data-policy", AttrValue::from(match port.report_latency {
                        None => "follow",
                        Some(true) => "on",
                        Some(false) => "off",
                    }))]}
                    title={policy}
                    haspopup="menu"
                    expanded={open}
                    onclick={link.callback(move |_: MouseEvent| Msg::Policy((!open).then_some(id)))}
                />
                {self.settings_press(id)}
            </div>
        }
    }

    fn input_row(&self, port: &Strip) -> Html {
        let told = self.told(port);
        let effects = self.effects(port.id);
        let facts_title = match &effects {
            Some(effects) => format!("{told} \u{b7} {effects}"),
            None => told.clone(),
        };

        html! {
            <div
                class={classes!(class::ENTITY_ROW, class::JOINED_ROW)}
                data-test="latency-input"
                style={port.style.port_style()}
                key={port.id.to_string()}
            >
                <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_CELL, class::COLOURED, class::LATENCY_CELL)}>
                    <span class={classes!(class::JOINED_NAME, class::LATENCY_NAME)} data-test="latency-name">
                        <StripName
                            target={StripTarget::Port(port.direction, port.id)}
                            class={class::STRIP_REF_TEXT}
                            name={AttrValue::from(port.name.clone())} />
                    </span>
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::JOINED_FACTS, class::LATENCY_FACTS)} title={facts_title}>
                        <span class={classes!(class::JOINED_FACT, class::JOINED_FACT_LONG)} data-test="latency-told">
                            {told}
                        </span>
                        {Self::effects_fact(effects)}
                    </div>
                </div>
                {self.settings_press(port.id)}
            </div>
        }
    }

    fn device(&self, id: PortId) -> String {
        if self
            .global
            .port_latency(id)
            .and_then(|latency| latency.device)
            .is_none()
        {
            return self.l10n.text("latency-device-unknown").to_string();
        }

        self.l10n.msg(
            "latency-device",
            &args([("time", device_text(&self.global, &self.l10n, id))]),
        )
    }

    fn told(&self, port: &Strip) -> String {
        let Some(latency) = self.global.port_latency(port.id) else {
            return self.l10n.text("latency-unknown").to_string();
        };

        if port.direction == Direction::Output && !latency.reported {
            return self.l10n.text("latency-not-told").to_string();
        }

        self.l10n.msg(
            "latency-told",
            &args([("time", told_text(&self.global, &self.l10n, port))]),
        )
    }

    /// What a strip's effects hold its sound back by, as a row's fact.
    fn effects(&self, id: PortId) -> Option<String> {
        let time = effects_text(&self.global, &self.l10n, id)?;
        Some(self.l10n.msg("latency-effects", &args([("time", time)])))
    }

    fn effects_fact(effects: Option<String>) -> Html {
        let Some(effects) = effects else {
            return Html::default();
        };

        html! {
            <span class={classes!(class::JOINED_FACT, class::LATENCY_EFFECTS)} data-test="latency-effects">{effects}</span>
        }
    }

    fn settings_press(&self, id: PortId) -> Html {
        let open_windows = self.open_windows.clone();

        html! {
            <sockel::Button
                class={classes!(class::JOINED_PRESS)}
                icon={html! { <icon name="cog-6-tooth" /> }}
                testid="latency-settings"
                title={self.l10n.text("latency-settings-hint")}
                onclick={Callback::from(move |_: MouseEvent| {
                    open_windows.edit(ConfigTarget::Port(id));
                })}
            />
        }
    }

    fn policy_menu(&self, ctx: &Context<Self>) -> Html {
        let Some(id) = self.policy else {
            return Html::default();
        };

        let anchor = self.anchors.borrow_mut().entry(id).or_default().clone();

        let current = self
            .global
            .ports()
            .borrow()
            .get(&id)
            .and_then(|port| port.report_latency);

        let link = ctx.link();
        let compensates = ctx.props().compensates;

        let rows = [
            (None, "latency-policy-follow"),
            (Some(true), "latency-policy-on"),
            (Some(false), "latency-policy-off"),
        ]
        .into_iter()
        .map(|(report, test)| {
            let label = self.l10n.text(policy_key(report, compensates));

            MenuRow::new(
                test,
                policy_icon(report),
                label.clone(),
                label,
                link.callback(move |_: MouseEvent| Msg::SetPolicy(id, report)),
            )
            .choice(current == report)
            .render()
        });

        html! {
            <ContextMenu
                icon="clock"
                prompt={self.l10n.text("config-report-latency")}
                {anchor}
                on_close={link.callback(|()| Msg::Policy(None))}
            >
                <menu-group>
                    {for rows}
                </menu-group>
            </ContextMenu>
        }
    }
}
