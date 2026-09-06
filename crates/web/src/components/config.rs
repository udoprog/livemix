use api::{
    BusId, Color, ConfigField, ControlTarget, ControllerId, DcaId, DcaTarget, Direction, Insertion,
    Kind, MidiProtocol, NodeId, PortId, Style,
};

use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::graph::{self, Endpoints, Linked};
use crate::components::{
    Channel, ChannelSelect, Choice, ColorInput, DcaConnect, Dcas, KindSelect, LayoutEditor,
    MidiSelect, Note, Number, NumberField, ProtocolSelect, SampleSource, Select, StripLayoutConfig,
    TapSelect, TemplateView, Toggle, choices, controllers, form, nodes,
};
use crate::ctx::link_ctx;
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{
    Help, OpenWindows, RoutingAxis, RoutingEnd, RoutingFilter, RoutingKind, RoutingSignal,
    SizeWatch,
};
use crate::{Global, gain};

/// What a [`Config`] configures. Reused wherever a bus link or a port is
/// referenced, so any view can open the same dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfigTarget {
    Port(PortId),
    BusInput(BusId, PortId),
    Bus(BusId),
    Dca(DcaId),
    Controller(ControllerId),
    Node(NodeId),
}

impl ConfigTarget {
    /// The same target, as the thing a DCA rides, when it is one.
    #[inline]
    fn dca_target(self) -> Option<DcaTarget> {
        match self {
            ConfigTarget::Port(id) => Some(DcaTarget::Port { id }),
            ConfigTarget::Bus(id) => Some(DcaTarget::Bus { id }),
            ConfigTarget::BusInput(..)
            | ConfigTarget::Dca(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..) => None,
        }
    }

    /// The same target, as the thing that carries a fader.
    #[inline]
    fn control_target(self) -> Option<ControlTarget> {
        Some(match self {
            ConfigTarget::Port(id) => ControlTarget::Port { id },
            ConfigTarget::BusInput(bus, port) => ControlTarget::BusInput { bus, port },
            ConfigTarget::Bus(id) => ControlTarget::Bus { id },
            ConfigTarget::Dca(id) => ControlTarget::Dca { id },
            ConfigTarget::Controller(..) | ConfigTarget::Node(..) => return None,
        })
    }
}

pub(crate) enum Msg {
    Changed,
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    SetMeter(Insertion),
    SetInsertion(Insertion),
    SetTrim(i32),
    EditName(String),
    CommitName,
    SetKind(Kind),
    SetChannel(api::Channel),
    SetColor(Color),
    SetTextColor(Color),
    SetStyle(Style),
    SetMonitor(bool),
    SetSoloSafe(bool),
    SetDesktop(bool),
    SetDevice(bool),
    SetMidi(api::MidiMeter),
    SetProtocol(MidiProtocol),
    SetFeedback(bool),
    SetAdvertise(bool),
    SetWidth(u32),
    SetLayout(StripLayoutConfig),
    SetTemplateView(TemplateView),
    SetFormWidth(f64),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) target: ConfigTarget,
}

pub(crate) struct Config {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _configs: Listener<Change<api::ConfigKey>>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<DcaId>>,
    _clock: Listener<()>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    templates: TemplateView,
    _templates_handle: Option<ContextHandle<TemplateView>>,
    root: NodeRef,
    size: SizeWatch,
    narrow: bool,
    name: Option<String>,
}

impl Component for Config {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _configs = global.on_config(ctx.link().callback(|_| Msg::Changed));
        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Changed));
        let _dcas = global.on_dcas(ctx.link().callback(|_| Msg::Changed));
        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

        let (templates, _templates_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetTemplateView));

        Self {
            global,
            _global_handle,
            _configs,
            _ports,
            _buses,
            _dcas,
            _clock,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            templates,
            _templates_handle,
            root: NodeRef::default(),
            size: SizeWatch::new(),
            narrow: false,
            name: None,
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().target != old.target {
            self.name = None;
        }

        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.size
            .measure(&self.root, ctx.link().callback(Msg::SetFormWidth));
    }

    fn destroy(&mut self, _: &Context<Self>) {
        self.size.disconnect();
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::Changed => {
                if self.name.is_some() && self.name == self.identity(ctx).map(|id| id.name) {
                    self.name = None;
                }

                true
            }
            Msg::SetMeter(meter) => {
                match ctx.props().target {
                    ConfigTarget::Port(port_id) => self.global.set_port_meter(port_id, meter),
                    ConfigTarget::BusInput(bus_id, from_port) => {
                        self.global.set_bus_input_meter(bus_id, from_port, meter)
                    }
                    ConfigTarget::Bus(bus_id) => self.global.set_bus_meter(bus_id, meter),
                    ConfigTarget::Dca(..)
                    | ConfigTarget::Controller(..)
                    | ConfigTarget::Node(..) => (),
                }

                false
            }
            Msg::SetTrim(knob) => {
                if let ConfigTarget::Port(port_id) = ctx.props().target {
                    self.global.set_port_trim(port_id, gain::trim_to_gain(knob));
                }

                false
            }
            Msg::SetInsertion(insertion) => {
                if let ConfigTarget::BusInput(bus_id, from_port) = ctx.props().target {
                    self.global
                        .set_bus_input_insertion(bus_id, from_port, insertion);
                }

                false
            }
            Msg::EditName(name) => {
                self.name = Some(name);
                false
            }
            Msg::CommitName => {
                self.commit_name(ctx);
                self.name = None;
                false
            }
            Msg::SetKind(kind) => {
                self.set_kind(ctx, kind);
                false
            }
            Msg::SetChannel(channel) => {
                self.set_config(
                    ctx,
                    ConfigField::Channel,
                    channel.as_prop_value().into_owned(),
                );
                false
            }
            Msg::SetColor(color) => {
                if let ConfigTarget::Node(id) = ctx.props().target {
                    nodes::set_color(&self.global, id, color);
                } else if let ConfigTarget::Controller(id) = ctx.props().target {
                    controllers::set_color(&self.global, id, color);
                } else {
                    self.set_config(ctx, ConfigField::Color, color.to_string());
                }

                false
            }
            Msg::SetTextColor(color) => {
                if let ConfigTarget::Node(id) = ctx.props().target {
                    nodes::set_text_color(&self.global, id, color);
                } else if let ConfigTarget::Controller(id) = ctx.props().target {
                    controllers::set_text_color(&self.global, id, color);
                } else {
                    self.set_config(ctx, ConfigField::TextColor, color.to_string());
                }

                false
            }
            Msg::SetStyle(style) => {
                ctx.link().send_message(Msg::SetColor(style.color));
                ctx.link().send_message(Msg::SetTextColor(style.text_color));
                false
            }
            Msg::SetMonitor(monitor) => {
                if let ConfigTarget::Port(port_id) = ctx.props().target {
                    self.global.set_port_monitor(port_id, monitor);
                }

                false
            }
            Msg::SetSoloSafe(solo_safe) => {
                if let Some(target) = ctx.props().target.control_target() {
                    self.global.set_solo_safe(target, solo_safe);
                }

                false
            }
            Msg::SetDesktop(desktop) => {
                self.set_config_value(
                    ctx,
                    ConfigField::Desktop,
                    api::Value::i64(i64::from(desktop)),
                );
                false
            }
            Msg::SetDevice(device) => {
                self.set_config_value(ctx, ConfigField::Device, api::Value::i64(i64::from(device)));
                false
            }
            Msg::SetWidth(width) => {
                let width = api::clamp_strip_units(width);
                self.set_config_value(ctx, ConfigField::Width, api::Value::i64(i64::from(width)));
                false
            }
            Msg::SetLayout(layout) => {
                if let Some(value) = layout.encode() {
                    self.set_config_value(ctx, ConfigField::StripLayout, value);
                }

                false
            }
            Msg::SetTemplateView(templates) => {
                self.templates = templates;
                true
            }
            Msg::SetFormWidth(width) => {
                let narrow = width < form::NARROW_BELOW;

                if self.narrow == narrow {
                    return false;
                }

                self.narrow = narrow;
                true
            }
            Msg::SetMidi(midi) => {
                self.set_config_value(ctx, ConfigField::Midi, api::Value::i64(midi.to_stored()));
                false
            }
            Msg::SetProtocol(protocol) => {
                if let ConfigTarget::Controller(id) = ctx.props().target {
                    controllers::set_protocol(&self.global, id, protocol);
                }

                false
            }
            Msg::SetFeedback(feedback) => {
                if let ConfigTarget::Controller(id) = ctx.props().target {
                    controllers::set_feedback(&self.global, id, feedback);
                }

                false
            }
            Msg::SetAdvertise(advertise) => {
                if let ConfigTarget::Controller(id) = ctx.props().target {
                    controllers::set_advertise(&self.global, id, advertise);
                }

                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let Current {
            meter,
            meter_effects,
            insertion,
            trim,
            audio,
        } = self.current(ctx);

        let on_meter = ctx.link().callback(Msg::SetMeter);

        let trim_field = trim.map(|trim| {
            let on_trim = ctx.link().callback(Msg::SetTrim);

            self.setting(
                "config-trim",
                self.l10n.text("config-trim-hint"),
                trim_control(&self.l10n, trim, on_trim),
                ctx.link().callback(|()| Msg::SetTrim(0)),
            )
        });

        let insertion_field = insertion.map(|insertion| {
            let onchange = ctx.link().callback(Msg::SetInsertion);
            let hint = self.l10n.text("config-insertion-hint");

            self.setting(
                "config-insertion",
                hint,
                html! {
                    <TapSelect
                        current={insertion}
                        prompt={self.l10n.text("config-insertion")}
                        test="config-insertion"
                        disabled={!audio}
                        {onchange} />
                },
                ctx.link()
                    .callback(|()| Msg::SetInsertion(Insertion::PostFaderEffects)),
            )
        });

        let meter_field = meter.map(|meter| {
            let hint = self.l10n.text(if meter_effects {
                "config-meter-hint-effects"
            } else {
                "config-meter-hint"
            });

            self.setting(
                "config-meter",
                hint,
                html! {
                    <TapSelect
                        current={meter}
                        effects={meter_effects}
                        prompt={self.l10n.text("config-meter")}
                        test="config-meter"
                        disabled={!audio}
                        onchange={on_meter} />
                },
                ctx.link()
                    .callback(|()| Msg::SetMeter(Insertion::PostFaderEffects)),
            )
        });

        let identity = self.identity(ctx);

        let identity_fields = identity.clone().map(|id| {
            let name = self.name.clone().unwrap_or(id.name);

            let published = match ctx.props().target {
                ConfigTarget::Node(id) => nodes::held(&self.global, id).map(|held| held.node),
                _ => None,
            };

            let name_hint = published
                .is_some()
                .then(|| html! { <Help text={self.l10n.text("config-node-name-hint")} /> });

            let oninput = ctx.link().callback(|e: InputEvent| {
                let input: HtmlInputElement = e.target_unchecked_into();
                Msg::EditName(input.value())
            });

            let onblur = ctx.link().callback(|_: FocusEvent| Msg::CommitName);

            let onkeydown = ctx.link().batch_callback(|e: KeyboardEvent| {
                e.key()
                    .eq_ignore_ascii_case("enter")
                    .then_some(Msg::CommitName)
            });

            let onkind = ctx.link().callback(Msg::SetKind);

            let layout_field = id.kind.map(|kind| {
                let layout_hint = match id.noun {
                    "config-noun-port" => "config-layout-hint-port",
                    _ => "config-layout-hint-bus",
                };

                form::setting(
                    &self.l10n,
                    "config-layout",
                    layout_hint,
                    html! { <KindSelect value={kind} onchange={onkind} /> },
                    None,
                )
            });

            let channel_field = id
                .port
                .filter(|port| !port.midi && !id.kind.is_some_and(Kind::is_stereo))
                .map(|port| {
                    let onchannel = ctx.link().callback(Msg::SetChannel);

                    form::setting(
                        &self.l10n,
                        "config-channel",
                        "config-channel-hint",
                        html! {
                            <row class="wrap gap-sm">
                                <ChannelSelect class="btn" value={port.channel} onchange={onchannel} />
                            </row>
                        },
                        None,
                    )
                });

            let monitor_field = id
                .port
                .filter(|port| !port.midi && matches!(port.direction, Direction::Output))
                .map(|port| {
                    let monitor = port.monitor;
                    let onclick = ctx
                        .link()
                        .callback(move |_: MouseEvent| Msg::SetMonitor(!monitor));

                    self.setting(
                        "config-monitor",
                        self.l10n.text("config-monitor-hint"),
                        html! {
                            <Toggle
                                active={monitor}
                                pressed={monitor}
                                test="config-monitor"
                                {onclick}
                            >
                                <icon
                                    name={if monitor { "speaker-wave" } else { "speaker-x-mark" }}
                                />
                                <span>{self.l10n.text(if monitor { "config-monitor-on" } else { "config-monitor-off" })}</span>
                            </Toggle>
                        },
                        ctx.link().callback(|()| Msg::SetMonitor(false)),
                    )
                });

            let oncolor = ctx.link().callback(Msg::SetColor);
            let ontextcolor = ctx.link().callback(Msg::SetTextColor);
            let onstyle = ctx.link().callback(Msg::SetStyle);

            let noun = self.l10n.text(id.noun);

            let colour_fields = html! {
                <>
                    {form::setting_with_mark(
                        &self.l10n,
                        "config-colour",
                        Some(html! {
                            <Help text={self.l10n.msg("config-colour-hint", &args([("noun", noun.as_str())]))} />
                        }),
                        html! {
                            <ColorInput
                                value={id.style.color}
                                onchange={oncolor}
                                onroll={onstyle}
                                title={self.l10n.msg("config-colour-title", &args([("noun", noun.as_str())]))} />
                        },
                        None,
                    )}

                    {form::setting_with_mark(
                        &self.l10n,
                        "config-text-colour",
                        Some(html! {
                            <Help text={self.l10n.msg("config-text-colour-hint", &args([("noun", noun.as_str())]))} />
                        }),
                        html! {
                            <ColorInput
                                value={id.style.text_color}
                                onchange={ontextcolor}
                                rollable=false
                                title={self.l10n.msg("config-text-colour-title", &args([("noun", noun.as_str())]))} />
                        },
                        None,
                    )}
                </>
            };

            html! {
                <>
                    {form::setting_with_mark(
                        &self.l10n,
                        "config-name",
                        name_hint,
                        html! {
                            <input
                                class="input-text"
                                data-test="config-name"
                                type="text"
                                value={name}
                                placeholder={published.clone()}
                                {oninput}
                                {onblur}
                                {onkeydown} />
                        },
                        None,
                    )}

                    {layout_field}
                    {channel_field}
                    {monitor_field}
                    {colour_fields}
                </>
            }
        });

        let controller_fields = self.controller(ctx).map(|(controller, held)| {
            let protocol = self.setting(
                "config-protocol",
                self.l10n.text("config-protocol-hint"),
                html! {
                    <ProtocolSelect
                        value={held.protocol}
                        test="config-protocol"
                        onchange={ctx.link().callback(Msg::SetProtocol)} />
                },
                ctx.link()
                    .callback(|()| Msg::SetProtocol(MidiProtocol::default())),
            );

            let feedback = held.feedback;

            let feedback_field = self.setting(
                "config-feedback",
                self.l10n.text("config-feedback-hint"),
                html! {
                    <Toggle
                        active={feedback}
                        pressed={feedback}
                        test="config-feedback"
                        onclick={ctx.link().callback(move |_: MouseEvent| {
                            Msg::SetFeedback(!feedback)
                        })}
                    >
                        <icon name={if feedback { "arrow-uturn-left" } else { "no-symbol" }} />
                        <span>{self.l10n.text(if feedback {
                            "config-feedback-on"
                        } else {
                            "config-feedback-off"
                        })}</span>
                    </Toggle>
                },
                ctx.link().callback(|()| Msg::SetFeedback(false)),
            );

            let advertise = held.advertise;

            let advertise_field = self.setting(
                "config-advertise",
                self.l10n.text("config-advertise-hint"),
                html! {
                    <Toggle
                        active={advertise}
                        pressed={advertise}
                        test="config-advertise"
                        onclick={ctx.link().callback(move |_: MouseEvent| {
                            Msg::SetAdvertise(!advertise)
                        })}
                    >
                        <icon name={if advertise { "globe-alt" } else { "no-symbol" }} />
                        <span>{self.l10n.text(if advertise {
                            "config-advertise-on"
                        } else {
                            "config-advertise-off"
                        })}</span>
                    </Toggle>
                },
                ctx.link().callback(|()| Msg::SetAdvertise(false)),
            );

            let ports = self.global.ports().borrow();

            let side = |direction: Direction| {
                let id = controllers::side(&self.global, controller, direction)?;
                let port = ports.get(&id)?;

                let joined = self.joined_to(id, direction, port.kind.channels());

                Some((id, joined, port.style))
            };

            let port_row = |label: &str,
                            hint: &str,
                            port: Option<(PortId, Vec<String>, Style)>,
                            test: &'static str,
                            ghost: &'static str,
                            wire: Option<Callback<MouseEvent>>| {
                let joined = port
                    .as_ref()
                    .map(|(_, joined, _)| joined)
                    .filter(|joined| !joined.is_empty())
                    .map(|joined| joined.join(", "));

                let control = html! {
                    if let (Some((id, _, style)), Some(name)) = (port, joined) {
                        <Channel
                            class="data-port"
                            {style}
                            source={SampleSource::Port(id)}
                            title={name.clone()}
                            data_test={test}
                        >{name}</Channel>
                    } else if let Some(wire) = wire {
                        <button
                            type="button"
                            class="entity-ghost"
                            data-test={ghost}
                            title={self.l10n.text(hint)}
                            onclick={wire}
                        >
                            <icon name="plus" />
                        </button>
                    } else {
                        <span class="data-value" data-test={test}>
                            {self.l10n.text("config-controller-no-port")}
                        </span>
                    }
                };

                form::setting(&self.l10n, label, hint, control, None)
            };

            let wire = |direction: Direction| {
                let id = controllers::side(&self.global, controller, direction)?;
                let open_windows = self.open_windows.clone();

                Some(Callback::from(move |_: MouseEvent| {
                    let axis = match direction {
                        Direction::Input => RoutingAxis::To,
                        Direction::Output => RoutingAxis::From,
                    };

                    open_windows.show_routing(RoutingFilter::wiring(
                        axis,
                        RoutingEnd::port(id),
                        RoutingKind::Control(direction),
                        &[RoutingKind::Devices],
                        Some(RoutingSignal::Midi),
                    ));
                }))
            };

            let ports_field = html! {
                <>
                    <h3 class="form-heading">
                        {self.l10n.text("config-controller-connections")}
                    </h3>

                    {port_row(
                        "config-controller-control",
                        "config-controller-control-hint",
                        side(Direction::Input),
                        "config-controller-control",
                        "config-controller-add-control",
                        wire(Direction::Input),
                    )}
                    {feedback.then(|| port_row(
                        "config-controller-feedback",
                        "config-controller-feedback-hint",
                        side(Direction::Output),
                        "config-controller-feedback",
                        "config-controller-add-feedback",
                        wire(Direction::Output),
                    ))}
                </>
            };

            html! {
                <>
                    {protocol}
                    {feedback_field}
                    {advertise_field}
                    {ports_field}
                </>
            }
        });

        let solo_safe_field = self.solo_safe(ctx).map(|solo_safe| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetSoloSafe(!solo_safe));

            self.setting(
                "config-solo-safe",
                self.l10n.text("config-solo-safe-hint"),
                html! {
                    <Toggle
                        active={solo_safe}
                        pressed={solo_safe}
                        test="config-solo-safe"
                        {onclick}
                    >
                        <icon name={if solo_safe { "lock-closed" } else { "lock-open" }} />
                        <span>{self.l10n.text(if solo_safe { "config-solo-safe-on" } else { "config-solo-safe-off" })}</span>
                    </Toggle>
                },
                ctx.link().callback(|()| Msg::SetSoloSafe(false)),
            )
        });

        let desktop_field = self.desktop(ctx).map(|desktop| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetDesktop(!desktop));

            self.setting(
                "config-desktop",
                self.l10n.text("config-desktop-hint"),
                html! {
                    <Toggle
                        active={desktop}
                        pressed={desktop}
                        test="config-desktop"
                        {onclick}
                    >
                        <icon name={if desktop { "computer-desktop" } else { "no-symbol" }} />
                        <span>{self.l10n.text(if desktop { "config-desktop-on" } else { "config-desktop-off" })}</span>
                    </Toggle>
                },
                ctx.link().callback(|()| Msg::SetDesktop(false)),
            )
        });

        let backend = self.global.clock().borrow().backend;

        let publishes_devices = backend
            .map(api::AudioBackendKind::capabilities)
            .is_none_or(|can| can.publishes_devices);

        let device_field = self.device(ctx).map(|device| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetDevice(!device));

            let hint = if publishes_devices {
                self.l10n.text("config-device-hint")
            } else {
                let backend = backend.map(|kind| kind.title()).unwrap_or_default();

                AttrValue::from(
                    self.l10n
                        .msg("config-device-unsupported-hint", &args([("backend", backend)])),
                )
            };

            self.setting(
                "config-device",
                hint,
                html! {
                    <Toggle
                        active={device}
                        pressed={device}
                        disabled={!publishes_devices}
                        test="config-device"
                        {onclick}
                    >
                        <icon name={if device { "microphone" } else { "no-symbol" }} />
                        <span>{self.l10n.text(if device { "config-device-on" } else { "config-device-off" })}</span>
                    </Toggle>
                },
                ctx.link().callback(|()| Msg::SetDevice(false)),
            )
        });

        let width_field = self.width(ctx).map(|width| {
            self.setting(
                "config-width",
                self.l10n.text("config-width-hint"),
                html! {
                    <NumberField<u32>
                        number={
                            Number::new(Some(width), api::STRIP_UNITS_MIN, api::STRIP_UNITS_MAX)
                                .title(self.l10n.text("config-width"))
                                .unit(self.l10n.text("unit-units"))
                                .test("config-width")
                        }
                        on_commit={ctx.link().callback(Msg::SetWidth)}
                    />
                },
                ctx.link().callback(|()| Msg::SetWidth(api::STRIP_UNITS)),
            )
        });

        let layout_fields = self.layout(ctx).map(|layout| {
            let options = Some(Choice::new(None, self.l10n.text("config-layout-own")).key("own"))
                .into_iter()
                .chain(self.templates.templates().ids().into_iter().map(|id| {
                    Choice::new(Some(id), self.templates.name_of(id, &self.l10n))
                        .key(id.to_string())
                }))
                .collect::<Vec<_>>();

            let source = {
                let chosen = layout.clone();
                let cleared = layout.clone();

                self.setting(
                    "config-layout-source",
                    self.l10n.text("config-layout-source-hint"),
                    html! {
                        <Select<Option<api::StripTemplateId>>
                            current={layout.template()}
                            {options}
                            prompt={self.l10n.text("config-layout-source")}
                            headed=false
                            test="config-layout-source"
                            onchange={ctx.link().callback(move |template| {
                                Msg::SetLayout(chosen.with_template(template))
                            })}
                        />
                    },
                    ctx.link()
                        .callback(move |()| Msg::SetLayout(cleared.with_template(None))),
                )
            };

            let editor = layout.template().is_none().then(|| {
                let held = layout.clone();

                html! {
                    <LayoutEditor
                        test="config-layout"
                        layout={layout.custom().clone()}
                        onchange={ctx.link().callback(move |rows| {
                            Msg::SetLayout(held.with_custom(rows))
                        })}
                    />
                }
            });

            html! {
                <>
                    {source}
                    {editor}
                </>
            }
        });

        let midi_field = self.midi(ctx).map(|midi| {
            let onchange = ctx.link().callback(Msg::SetMidi);

            self.setting(
                "config-midi",
                self.l10n.text("config-midi-hint"),
                html! { <MidiSelect value={midi} {onchange} /> },
                ctx.link().callback(|()| Msg::SetMidi(api::MidiMeter::Auto)),
            )
        });

        let dcas_field = ctx.props().target.dca_target().map(|target| {
            html! {
                <>
                    <h3 class="form-heading">
                        {self.l10n.text("config-dcas")}
                        <Help text={self.l10n.text("config-dcas-hint")} />
                    </h3>

                    <Dcas {target} />
                </>
            }
        });

        let connect_field = matches!(ctx.props().target, ConfigTarget::Dca(_)).then(|| {
            let ConfigTarget::Dca(dca_id) = ctx.props().target else {
                return Html::default();
            };

            form::setting(
                &self.l10n,
                "config-dca-connect",
                "config-dca-connect-hint",
                html! { <DcaConnect {dca_id} /> },
                None,
            )
        });

        html! {
            <div ref={self.root.clone()} class={form::class(self.narrow)}>
                {identity_fields}
                {controller_fields}
                {meter_field}
                {trim_field}
                {insertion_field}
                {solo_safe_field}
                {desktop_field}
                {device_field}
                {midi_field}
                {connect_field}
                {dcas_field}

                if width_field.is_some() {
                    <div class="form-heading">{self.l10n.text("config-strip-title")}</div>
                    <Note
                        text={self.l10n.text("config-strip-hint")}
                        detail={self.l10n.text("config-strip-hint-detail")}
                    />
                }

                {width_field}
                {layout_fields}
            </div>
        }
    }
}

/// What a target *is*, as opposed to how it is metered: the fields the ports and
/// buses pages used to own, which now live in this dialog.
#[derive(Clone, PartialEq)]
struct Identity {
    name: String,
    kind: Option<Kind>,
    style: Style,
    port: Option<PortIdentity>,
    noun: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
struct PortIdentity {
    channel: api::Channel,
    direction: Direction,
    monitor: bool,
    /// What this port carries, which the dialog has to ask because a MIDI port
    /// leaves off the fields that are about a signal. See
    /// [`Config::carries_notes`].
    midi: bool,
}

impl Config {
    /// The target's identity as the model currently holds it.
    /// **What one of this desk's ports is joined to out in the machine.**
    fn joined_to(&self, port: PortId, direction: Direction, channels: usize) -> Vec<String> {
        let graph_ports = self.global.graph_ports().borrow();
        let graph_nodes = self.global.graph_nodes().borrow();
        let links = self.global.graph_links().borrow();
        let foreign = self.global.foreign_links().borrow();

        let mut out = Vec::new();

        for (id, node) in graph_nodes.iter() {
            let endpoints = graph::endpoints(
                &graph_ports,
                &graph_nodes,
                Endpoints::Node { id: *id },
                direction,
            );

            if endpoints.is_empty() {
                continue;
            }

            let linked = graph::cell_over(&links, &foreign, &endpoints, port, None, channels);

            if matches!(linked, Linked::Open) {
                continue;
            }

            let published = node.name().unwrap_or_default();
            out.push(nodes::label(&self.global, published, &node.label()));
        }

        out
    }

    fn identity(&self, ctx: &Context<Self>) -> Option<Identity> {
        match ctx.props().target {
            ConfigTarget::Port(port_id) => {
                let ports = self.global.ports().borrow();
                let p = ports.get(&port_id)?;

                let midi = p.signal.is_midi();

                Some(Identity {
                    name: p.name.clone(),
                    kind: (!midi).then_some(p.kind),
                    style: p.style,
                    port: Some(PortIdentity {
                        channel: p.channel,
                        direction: p.direction,
                        monitor: p.monitor,
                        midi,
                    }),
                    noun: "config-noun-port",
                })
            }
            ConfigTarget::Bus(bus_id) => {
                let buses = self.global.buses().borrow();
                let b = buses.get(&bus_id)?;

                Some(Identity {
                    name: b.name.clone(),
                    kind: Some(b.kind),
                    style: b.style,
                    port: None,
                    noun: "config-noun-bus",
                })
            }
            ConfigTarget::Dca(dca_id) => {
                let dcas = self.global.dcas().borrow();
                let d = dcas.get(&dca_id)?;

                Some(Identity {
                    name: d.name.clone(),
                    kind: None,
                    style: d.style,
                    port: None,
                    noun: "config-noun-dca",
                })
            }
            ConfigTarget::Controller(id) => {
                let held = controllers::held(&self.global, id)?;

                Some(Identity {
                    name: held.name.clone().unwrap_or_default(),
                    kind: None,
                    style: held.style(),
                    port: None,
                    noun: "config-noun-controller",
                })
            }
            ConfigTarget::Node(id) => {
                let held = nodes::held(&self.global, id)?;

                Some(Identity {
                    name: held.name.clone().unwrap_or_default(),
                    kind: None,
                    style: held.style(),
                    port: None,
                    noun: "config-noun-node",
                })
            }
            ConfigTarget::BusInput(..) => None,
        }
    }

    /// What a controller is that a strip is not: how it is read, whether it is
    /// told, and whether another machine may listen.
    fn controller(&self, ctx: &Context<Self>) -> Option<(ControllerId, api::Controller)> {
        let ConfigTarget::Controller(id) = ctx.props().target else {
            return None;
        };

        Some((id, controllers::held(&self.global, id)?))
    }

    /// One named field, put back to its default by a double-click anywhere in
    /// it.
    fn setting(&self, label: &str, hint: AttrValue, control: Html, reset: Callback<()>) -> Html {
        form::setting_with_mark(
            &self.l10n,
            label,
            Some(html! { <Help text={hint} /> }),
            control,
            Some(reset),
        )
    }

    /// **Whether the target carries notes rather than samples.** A trim, a
    /// meter's tap point, a channel to stand on, a mono/stereo width and an
    /// in-place dim are every one of them arithmetic on a signal, so on a MIDI
    /// port there is nothing for any of them to work on and the dialog does not
    /// offer them. This is a fact about MIDI rather than about any one port -
    /// the virtual instrument is only where it was noticed.
    ///
    /// **Asked of ports alone, and that is the answer rather than a gap.** A
    /// port carries the one kind its format was negotiated as and will never
    /// carry the other, so a control it cannot use is gone for good and taking
    /// it away costs nothing. A bus is the one end of the matrix that is not a
    /// wire: it takes whichever half a source gives it, so its fader, its tap
    /// and its solo safe are all waiting on the next route rather than
    /// meaningless. Those are greyed on what the desk says the bus *carries* -
    /// see [`Current`] - which is where a bus of notes is answered.
    fn carries_notes(&self, ctx: &Context<Self>) -> bool {
        let ConfigTarget::Port(id) = ctx.props().target else {
            return false;
        };

        self.global
            .ports()
            .borrow()
            .get(&id)
            .is_some_and(|port| port.signal.is_midi())
    }

    /// Whether the desktop offers this strip in its volume panel. `None` where
    /// there is no such switch to show: a MIDI port has no level for a panel
    /// slider to move, and a send, a controller and a node are not strips.
    fn desktop(&self, ctx: &Context<Self>) -> Option<bool> {
        match ctx.props().target {
            ConfigTarget::Port(_) if self.carries_notes(ctx) => None,
            ConfigTarget::Port(id) => Some(self.global.ports().borrow().get(&id)?.desktop),
            ConfigTarget::Bus(id) => Some(self.global.buses().borrow().get(&id)?.desktop),
            ConfigTarget::Dca(id) => Some(self.global.dcas().borrow().get(&id)?.desktop),
            ConfigTarget::BusInput(..) | ConfigTarget::Controller(..) | ConfigTarget::Node(..) => {
                None
            }
        }
    }

    /// Whether this port stands in the graph as a node of its own. A media
    /// class is an audio one, so a MIDI port is refused one by the server and
    /// offered no switch for it here.
    fn device(&self, ctx: &Context<Self>) -> Option<bool> {
        match ctx.props().target {
            ConfigTarget::Port(_) if self.carries_notes(ctx) => None,
            ConfigTarget::Port(id) => Some(self.global.ports().borrow().get(&id)?.device),
            ConfigTarget::Bus(..)
            | ConfigTarget::Dca(..)
            | ConfigTarget::BusInput(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..) => None,
        }
    }

    /// How wide this strip stands, in units.
    fn width(&self, ctx: &Context<Self>) -> Option<u32> {
        match ctx.props().target {
            ConfigTarget::Port(id) => Some(self.global.ports().borrow().get(&id)?.width),
            ConfigTarget::Bus(id) => Some(self.global.buses().borrow().get(&id)?.width),
            ConfigTarget::Dca(id) => Some(self.global.dcas().borrow().get(&id)?.width),
            ConfigTarget::BusInput(..) | ConfigTarget::Controller(..) | ConfigTarget::Node(..) => {
                None
            }
        }
    }

    /// What this strip is built out of: the template it borrows, or the rows it
    /// says itself. A strip that has never said reads the arrangement livemix
    /// ships, which is what the editor then opens on.
    fn layout(&self, ctx: &Context<Self>) -> Option<StripLayoutConfig> {
        let stored = match ctx.props().target {
            ConfigTarget::Port(id) => self.global.ports().borrow().get(&id)?.layout.clone(),
            ConfigTarget::Bus(id) => self.global.buses().borrow().get(&id)?.layout.clone(),
            ConfigTarget::Dca(id) => self.global.dcas().borrow().get(&id)?.layout.clone(),
            ConfigTarget::BusInput(..) | ConfigTarget::Controller(..) | ConfigTarget::Node(..) => {
                return None;
            }
        };

        Some(stored.unwrap_or_default())
    }

    /// Whether this strip draws a MIDI meter beside its audio one.
    fn midi(&self, ctx: &Context<Self>) -> Option<api::MidiMeter> {
        match ctx.props().target {
            ConfigTarget::Port(id) => Some(self.global.ports().borrow().get(&id)?.midi),
            ConfigTarget::Bus(id) => Some(self.global.buses().borrow().get(&id)?.midi),
            ConfigTarget::Dca(..)
            | ConfigTarget::BusInput(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..) => None,
        }
    }

    /// Whether this strip stays up under somebody else's solo.
    fn solo_safe(&self, ctx: &Context<Self>) -> Option<bool> {
        match ctx.props().target {
            ConfigTarget::Port(_) if self.carries_notes(ctx) => None,
            ConfigTarget::Port(id) => Some(self.global.ports().borrow().get(&id)?.solo_safe),
            ConfigTarget::Bus(id) => Some(self.global.buses().borrow().get(&id)?.solo_safe),
            ConfigTarget::Dca(id) => Some(self.global.dcas().borrow().get(&id)?.solo_safe),
            ConfigTarget::BusInput(bus, port) => Some(
                self.global
                    .buses()
                    .borrow()
                    .get(&bus)?
                    .inputs
                    .get(&port)?
                    .solo_safe,
            ),
            ConfigTarget::Controller(..) | ConfigTarget::Node(..) => None,
        }
    }

    /// Store one configuration value against the target.
    fn set_config(&mut self, ctx: &Context<Self>, field: ConfigField, value: String) {
        self.set_config_value(ctx, field, api::Value::from(value));
    }

    /// The same, for a setting that is not text: `desktop` is a toggle, stored
    /// as the integer every other toggle in a keyed table is.
    fn set_config_value(&mut self, ctx: &Context<Self>, field: ConfigField, value: api::Value) {
        match ctx.props().target {
            ConfigTarget::Port(port_id) => self.global.set_port_config(port_id, field.key(), value),
            ConfigTarget::Bus(bus_id) => self.global.set_bus_config(bus_id, field.key(), value),
            ConfigTarget::Dca(dca_id) => self.global.set_dca_config(dca_id, field.key(), value),
            ConfigTarget::Node(..) => (),
            ConfigTarget::BusInput(..) | ConfigTarget::Controller(..) => (),
        }
    }

    /// Commit whatever the name field holds, if it says anything new.
    fn commit_name(&mut self, ctx: &Context<Self>) {
        let Some(name) = self.name.clone() else {
            return;
        };

        if let ConfigTarget::Node(id) = ctx.props().target {
            nodes::set_name(&self.global, id, &name);
            return;
        }

        if let ConfigTarget::Controller(id) = ctx.props().target {
            controllers::set_name(&self.global, id, controllers::trimmed(name));
            return;
        }

        self.set_config(ctx, ConfigField::Name, name);
    }

    /// Set the target's channel layout, which is a column rather than a
    /// configuration value.
    fn set_kind(&mut self, ctx: &Context<Self>, kind: Kind) {
        match ctx.props().target {
            ConfigTarget::Port(port_id) => self.global.set_port_kind(port_id, kind),
            ConfigTarget::Bus(bus_id) => self.global.set_bus_kind(bus_id, kind),
            ConfigTarget::BusInput(..)
            | ConfigTarget::Dca(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..) => (),
        }
    }
}

/// The settings the dialog shows for whatever it was opened on.
///
/// `audio` is what the desk says reaches the strip, and it greys the tap points
/// rather than removing them: a bus takes whichever half a source gives it, so
/// one made for notes may be carrying samples a moment later and there has to
/// be somewhere to have set the tap from. The strip's own menu greys the same
/// picker on the same reading, and this dialog is the second door to it.
struct Current {
    meter: Option<Insertion>,
    meter_effects: bool,
    insertion: Option<Insertion>,
    trim: Option<f32>,
    audio: bool,
}

impl Config {
    /// Look up the target's current settings.
    fn current(&self, ctx: &Context<Self>) -> Current {
        match ctx.props().target {
            ConfigTarget::Port(port_id) => {
                let ports = self.global.ports().borrow();

                let Some(p) = ports.get(&port_id) else {
                    return Current {
                        meter: Some(Insertion::PostFaderEffects),
                        meter_effects: true,
                        insertion: None,
                        trim: None,
                        audio: true,
                    };
                };

                let midi = p.signal.is_midi();

                Current {
                    meter: (!midi).then_some(p.meter),
                    meter_effects: true,
                    insertion: None,
                    trim: (!midi && matches!(p.direction, Direction::Input)).then_some(p.trim),
                    audio: p.carries.audio,
                }
            }
            ConfigTarget::BusInput(bus_id, from_port) => {
                let buses = self.global.buses().borrow();
                let bi = buses.get(&bus_id).and_then(|b| b.inputs.get(&from_port));
                let ports = self.global.ports().borrow();

                Current {
                    meter: Some(bi.map(|l| l.meter).unwrap_or_default()),
                    meter_effects: false,
                    insertion: Some(bi.map(|l| l.insertion).unwrap_or_default()),
                    trim: None,
                    audio: ports.get(&from_port).is_some_and(|p| p.carries.audio),
                }
            }
            ConfigTarget::Bus(bus_id) => {
                let buses = self.global.buses().borrow();
                let b = buses.get(&bus_id);

                Current {
                    meter: Some(b.map(|b| b.meter).unwrap_or_default()),
                    meter_effects: true,
                    insertion: None,
                    trim: None,
                    audio: b.is_some_and(|b| b.carries.audio),
                }
            }
            ConfigTarget::Dca(..) | ConfigTarget::Controller(..) | ConfigTarget::Node(..) => {
                Current {
                    meter: None,
                    meter_effects: false,
                    insertion: None,
                    trim: None,
                    audio: false,
                }
            }
        }
    }
}

/// A trim slider spanning the supported range, with a readout that resets to
/// unity when clicked.
fn trim_control(l10n: &L10n, trim: f32, on_change: Callback<i32>) -> Html {
    let oninput = on_change.reform(|e: InputEvent| {
        let input: HtmlInputElement = e.target_unchecked_into();
        str::parse::<i32>(&input.value()).unwrap_or(0)
    });

    let onreset = on_change.reform(|_: MouseEvent| 0);
    let knob = gain::trim_from_gain(trim);

    html! {
        <row class="center gap-lg">
            <input
                class="form-range-input"
                type="range"
                min={gain::TRIM_MIN.to_string()}
                max={gain::TRIM_MAX.to_string()}
                value={knob.to_string()}
                {oninput} />
            <button
                type="button"
                class="form-range-value clickable"
                title={l10n.text("config-trim-reset")}
                onclick={onreset}
            >
                {format!("{} dB", gain::to_trim_db(knob))}
            </button>
        </row>
    }
}

/// The glyph for one tap point: the strip drawn as a fader with a star for that
/// side's effects, and a caret marking where the meter reads.
pub(crate) fn tap_glyph(insertion: Insertion) -> Html {
    let name = Insertion::from_tap_index(insertion.tap_index()).short();

    html! {
        <span class={classes!("tap", "body-tap", name)} />
    }
}

/// The four tap points as the rows a menu offers, with the one it is at marked.
pub(crate) fn insertion_toggle(current: Insertion, on_change: Callback<Insertion>) -> Html {
    choices(&current, &insertion_choices(Insertion::ALL), on_change)
}

/// The same glyph as [`tap_glyph`], as a menu wears it: how tall it stands is
/// the row or header it is in, said through `--menu-glyph`.
pub(crate) fn menu_tap_glyph(insertion: Insertion) -> Html {
    let name = Insertion::from_tap_index(insertion.tap_index()).short();

    html! { <span class={classes!("tap", "menu-tap", name)} /> }
}

/// The tap points `all` names, each drawn with its own glyph.
pub(crate) fn insertion_choices(
    all: impl IntoIterator<Item = Insertion>,
) -> Vec<Choice<Insertion>> {
    all.into_iter()
        .map(|insertion| {
            Choice::new(insertion, insertion.label().to_owned())
                .glyph(menu_tap_glyph(insertion))
                .key(insertion.short())
        })
        .collect()
}
