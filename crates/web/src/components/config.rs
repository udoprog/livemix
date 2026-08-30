use api::{
    BusId, Color, ConfigField, ControlTarget, ControllerId, DcaId, DcaTarget, Direction, Insertion,
    Kind, MidiProtocol, NodeId, PortId, Style,
};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::graph::{self, Endpoints, Linked};
use crate::components::{
    Channel, ChannelSelect, Choice, ColorInput, DcaRides, Dcas, KindSelect, MidiSelect,
    SampleSource, Select, TapSelect, choices, controllers, nodes,
};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{
    Help, OpenWindows, RoutingAxis, RoutingEnd, RoutingFilter, RoutingKind, RoutingSignal,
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
    /// One device out in the graph. Not this desk's, which is what leaves its
    /// page holding only the two things this desk gets to say about it: what to
    /// call it, and what colour to draw it.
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
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) target: ConfigTarget,
}

pub(crate) struct Config {
    global: Global,
    _global_handle: ContextHandle<Global>,
    _configs: Listener<Change<api::ConfigKey>>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _dcas: Listener<Change<DcaId>>,
    _clock: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    name: Option<String>,
}

impl Component for Config {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        // What a controller *is* lives in the config store, so without this the
        // window reads a row nothing tells it has changed: the mouth port lands
        // in a second event, and a redraw on ports alone happens before it.
        let _configs = global.on_config(ctx.link().callback(|_| Msg::Changed));
        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Changed));
        let _dcas = global.on_dcas(ctx.link().callback(|_| Msg::Changed));
        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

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
            name: None,
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // Nothing typed against one target carries over to another.
        if ctx.props().target != old.target {
            self.name = None;
        }

        true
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
                // Let go of the typed name once the server is showing it, so
                // the field goes back to following the model.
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
                    // A DCA has no meter, and a controller carries nothing that
                    // is mixed, so neither page draws the control this comes
                    // from.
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
                // No redraw: the field already holds this, being where it came
                // from, and the rest of the dialog says nothing about it.
                false
            }
            Msg::CommitName => {
                self.commit_name(ctx);
                // The draft is given up once it has been sent, so the field goes
                // back to following the model, which now holds the committed
                // name, applied locally on the way out. Keeping it would mean a
                // rename arriving from another client never reached the field.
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
            // A drawn colour is a pair, and the ink is only right for the
            // background it was drawn with. Sent back through the two arms above
            // so which target is written stays stated in one place.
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
            Msg::SetMidi(midi) => {
                self.set_config_value(ctx, ConfigField::Midi, api::Value::i64(midi.to_stored()));
                false
            }
            // A controller is a stored row rather than a keyed strip setting, so
            // these three go through `controllers`, which is the one door every
            // window writing a controller uses. Redrawn from the config
            // listener like everything else here, so the answer on screen is the
            // one the store now holds rather than the one this press asked for.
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
        } = self.current(ctx);

        let on_meter = ctx.link().callback(Msg::SetMeter);

        let trim_field = trim.map(|trim| {
            let on_trim = ctx.link().callback(Msg::SetTrim);

            self.setting(
                "config-trim",
                self.l10n.text("config-trim-hint"),
                trim_control(&self.l10n, trim, on_trim),
                // Unity, which is what the readout's own click already resets
                // to; `0` is the knob's centre rather than a gain.
                ctx.link().callback(|()| Msg::SetTrim(0)),
            )
        });

        let insertion_field = insertion.map(|insertion| {
            let onchange = ctx.link().callback(Msg::SetInsertion);
            let hint = self.l10n.text("config-insertion-hint");

            // No `help` on the menu: a form row explains itself behind the mark
            // beside its label, and the same sentence in both places is the
            // setting saying itself twice.
            self.setting(
                "config-insertion",
                hint,
                html! {
                    <TapSelect
                        current={insertion}
                        prompt={self.l10n.text("config-insertion")}
                        test="config-insertion"
                        {onchange} />
                },
                // What routing a channel somewhere ordinarily means: the source
                // as it finally leaves the strip. See `BusInput::default`.
                ctx.link()
                    .callback(|()| Msg::SetInsertion(Insertion::PostFaderEffects)),
            )
        });

        // A route has no chain of its own for a tap to sit after, so its meter
        // only offers the two fader-relative points. A DCA has no meter at all,
        // so the field is absent rather than present and inert.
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
                        onchange={on_meter} />
                },
                // Where every insertion in livemix defaults to: the finished
                // signal as it leaves the strip.
                ctx.link()
                    .callback(|()| Msg::SetMeter(Insertion::PostFaderEffects)),
            )
        });

        // A port is the only target this dialog can define rather than merely
        // configure: a bus is edited on the buses page, and a route is nothing
        // but the pairing of a port with a bus.
        let identity = self.identity(ctx);

        // A port and a bus are each a thing in their own right, with a name and
        // a channel layout that this dialog is now the only place to set. A
        // route through a bus is neither, and has none of this.
        let identity_fields = identity.clone().map(|id| {
            // The draft while there is one, the model's name otherwise — but always
            // a value. Yew's `Value::apply_diff` writes an empty string when a value
            // it had goes away, so omitting it wipes the field on every redraw
            // arriving mid-word.
            let name = self.name.clone().unwrap_or(id.name);

            // **A device's name is an override, and the field says so twice.**
            // What it reads as when empty is the name the device publishes, on
            // the `placeholder`, so leaving it blank is visibly a choice rather
            // than an omission — and the `Help` beside the label says what that
            // means, since a placeholder alone reads as a default somebody
            // failed to fill in.
            //
            // Nothing else this dialog opens on has a name it falls back to: a
            // port and a bus are this desk's own and are called what they are
            // called, so neither the hint nor the placeholder belongs there.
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

            // A DCA carries no signal, so it has no layout to choose. The field
            // is absent rather than present and meaningless.
            let layout_field = id.kind.map(|kind| {
                let layout_hint = self.l10n.text(match id.noun {
                    "config-noun-port" => "config-layout-hint-port",
                    _ => "config-layout-hint-bus",
                });

                html! {
                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("config-layout")}
                            <Help text={layout_hint} />
                        </label>
                        <KindSelect value={kind} onchange={onkind} />
                    </div>
                }
            });

            // Only a port sits somewhere in the graph; a bus is a mix, and has
            // no single position to be mapped to.
            let channel_field = id
                .port
                .filter(|_| !id.kind.is_some_and(Kind::is_stereo))
                .map(|port| {
                    let onchannel = ctx.link().callback(Msg::SetChannel);

                    html! {
                        <div class="form-field">
                            <label class="form-label">
                                {self.l10n.text("config-channel")}
                                <Help text={self.l10n.text("config-channel-hint")} />
                            </label>
                            <div class="form-options">
                                <ChannelSelect class="btn" value={port.channel} onchange={onchannel} />
                            </div>
                        </div>
                    }
                });

            // A monitor is where solo is heard, so only somewhere a signal
            // leaves for can be one: the field is absent on an input port
            // rather than there and refusing to do anything.
            let monitor_field = id
                .port
                .filter(|port| matches!(port.direction, Direction::Output))
                .map(|port| {
                    let monitor = port.monitor;
                    let onclick = ctx
                        .link()
                        .callback(move |_: MouseEvent| Msg::SetMonitor(!monitor));

                    self.setting(
                        "config-monitor",
                        self.l10n.text("config-monitor-hint"),
                        html! {
                            <button
                                type="button"
                                class={classes!("form-toggle", monitor.then_some("active"))}
                                data-test="config-monitor"
                                aria-pressed={monitor.to_string()}
                                {onclick}
                            >
                                <span class={classes!("icon", if monitor { "speaker-wave" } else { "speaker-x-mark" })} />
                                <span>{self.l10n.text(if monitor { "config-monitor-on" } else { "config-monitor-off" })}</span>
                            </button>
                        },
                        ctx.link().callback(|()| Msg::SetMonitor(false)),
                    )
                });

            // Both a port and a bus are drawn in colours of their own: one the
            // band beside the name, one the name itself. Either can be cleared
            // back to none, which is what a freshly added one starts at.
            let oncolor = ctx.link().callback(Msg::SetColor);
            let ontextcolor = ctx.link().callback(Msg::SetTextColor);
            let onstyle = ctx.link().callback(Msg::SetStyle);

            let noun = self.l10n.text(id.noun);

            let colour_fields = html! {
                <>
                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("config-colour")}
                            <Help text={self.l10n.msg("config-colour-hint", &args([("noun", noun.as_str())]))} />
                        </label>
                        <ColorInput
                            value={id.style.color}
                            onchange={oncolor}
                            onroll={onstyle}
                            title={self.l10n.msg("config-colour-title", &args([("noun", noun.as_str())]))} />
                    </div>

                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("config-text-colour")}
                            <Help text={self.l10n.msg("config-text-colour-hint", &args([("noun", noun.as_str())]))} />
                        </label>
                        <ColorInput
                            value={id.style.text_color}
                            onchange={ontextcolor}
                            rollable=false
                            title={self.l10n.msg("config-text-colour-title", &args([("noun", noun.as_str())]))} />
                    </div>
                </>
            };

            html! {
                <>
                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("config-name")}
                            {name_hint}
                        </label>
                        <input
                            class="input-text"
                            data-test="config-name"
                            type="text"
                            value={name}
                            placeholder={published.clone()}
                            {oninput}
                            {onblur}
                            {onkeydown} />
                    </div>

                    {layout_field}
                    {channel_field}
                    {monitor_field}
                    {colour_fields}
                </>
            }
        });

        // What a controller is, spelled out: the controllers page is a list, and
        // what a row there means has nowhere to go in a cell. Under the name and
        // colours every target shares, and above nothing — a controller has none of
        // the strip fields below.
        let controller_fields = self.controller(ctx).map(|(_, held)| {
            let protocols = MidiProtocol::ALL
                .into_iter()
                .map(|protocol| Choice::new(protocol, AttrValue::from(protocol.to_string())))
                .collect::<Vec<_>>();

            let protocol = self.setting(
                "config-protocol",
                self.l10n.text("config-protocol-hint"),
                html! {
                    <Select<MidiProtocol>
                        current={held.protocol}
                        options={protocols}
                        prompt={self.l10n.text("config-protocol")}
                        test="config-protocol"
                        onchange={ctx.link().callback(Msg::SetProtocol)} />
                },
                // Raw is what a controller speaks until somebody says otherwise:
                // the vocabularies are read *into*, and reading a keyboard as an
                // MCU is a claim about the hardware.
                ctx.link()
                    .callback(|()| Msg::SetProtocol(MidiProtocol::default())),
            );

            let feedback = held.feedback;

            let feedback_field = self.setting(
                "config-feedback",
                self.l10n.text("config-feedback-hint"),
                html! {
                    <button
                        type="button"
                        class={classes!("form-toggle", feedback.then_some("active"))}
                        data-test="config-feedback"
                        aria-pressed={feedback.to_string()}
                        onclick={ctx.link().callback(move |_: MouseEvent| {
                            Msg::SetFeedback(!feedback)
                        })}
                    >
                        <span class={classes!("icon", if feedback {
                            "arrow-uturn-left"
                        } else {
                            "no-symbol"
                        })} />
                        <span>{self.l10n.text(if feedback {
                            "config-feedback-on"
                        } else {
                            "config-feedback-off"
                        })}</span>
                    </button>
                },
                ctx.link().callback(|()| Msg::SetFeedback(false)),
            );

            let advertise = held.advertise;

            let advertise_field = self.setting(
                "config-advertise",
                self.l10n.text("config-advertise-hint"),
                html! {
                    <button
                        type="button"
                        class={classes!("form-toggle", advertise.then_some("active"))}
                        data-test="config-advertise"
                        aria-pressed={advertise.to_string()}
                        onclick={ctx.link().callback(move |_: MouseEvent| {
                            Msg::SetAdvertise(!advertise)
                        })}
                    >
                        <span class={classes!("icon", if advertise {
                            "globe-alt"
                        } else {
                            "no-symbol"
                        })} />
                        <span>{self.l10n.text(if advertise {
                            "config-advertise-on"
                        } else {
                            "config-advertise-off"
                        })}</span>
                    </button>
                },
                ctx.link().callback(|()| Msg::SetAdvertise(false)),
            );

            // **A reading, not a setting**, which is why it is a `.data-table`
            // and carries no control: a controller's ports are drawn by the
            // server and written back to its row (see `api::Controller`), so
            // there is nothing here for a hand to change. It is here because
            // "which ports is this thing actually on" is the first question
            // asked of a controller that is not working, and the row on the
            // page cannot answer it in the space it has.
            let ports = self.global.ports().borrow();

            let side = |direction: Direction| {
                let id = controllers::side(&held, direction)?;
                let port = ports.get(&id)?;

                // **Named by what it is joined to, not by itself.** A
                // controller's ports carry the controller's own name, so drawing
                // one by `port.name` answered "which ports is this on" with the
                // name of the thing being asked about. The machine's side of the
                // link is the answer; where there is no link there is nothing to
                // name, and the row says so.
                let joined = self.joined_to(id, direction, port.kind.channels());

                Some((id, joined, port.style))
            };

            // Drawn as a port is drawn everywhere else on the desk, meter and
            // all, rather than as its name in text. It stays a reading: no
            // `onclick`, so the band never wears `clickable`.
            let port_row = |label: &str,
                            hint: &str,
                            port: Option<(PortId, Vec<String>, Style)>,
                            test: &'static str,
                            ghost: &'static str,
                            wire: Option<Callback<MouseEvent>>| {
                // **Joined to nothing reads the same as having no port at
                // all**: either way the question "which device is this" has no
                // answer yet, and either way the way to give it one is the same
                // press. A name is drawn only where there is a device to name.
                let joined = port
                    .as_ref()
                    .map(|(_, joined, _)| joined)
                    .filter(|joined| !joined.is_empty())
                    .map(|joined| joined.join(", "));

                html! {
                    <div class="data-row">
                        <span class="data-key">
                            {self.l10n.text(label)}
                            <Help text={self.l10n.text(hint)} />
                        </span>
                        if let (Some((id, _, style)), Some(name)) = (port, joined) {
                            <Channel
                                class="data-port"
                                {style}
                                source={SampleSource::Port(id)}
                                title={name.clone()}
                                data_test={test}
                            >{name}</Channel>
                        } else if let Some(wire) = wire {
                            // **A ghost where the device goes**, which is how a
                            // thing is added everywhere else: a dashed press
                            // standing in the room the answer will fill. It
                            // opens the matrix with this controller's port
                            // already pinned, so the only thing left to pick is
                            // the device — see `components::controllers`, which
                            // carries the same press on the row.
                            <button
                                type="button"
                                class="entity-ghost"
                                data-test={ghost}
                                title={self.l10n.text(hint)}
                                onclick={wire}
                            >
                                <span class="icon plus" />
                            </button>
                        } else {
                            // A band with nothing in it reads as a port that has
                            // no name, so the side with no port stays words.
                            <span class="data-value" data-test={test}>
                                {self.l10n.text("config-controller-no-port")}
                            </span>
                        }
                    </div>
                }
            };

            // **The same two presses the controllers page carries**, and the
            // same filters: the control port is pinned across the top, where it
            // stands to meet what a device publishes, and the feedback port
            // down the side. See `components::controllers`.
            let wire = |direction: Direction| {
                let id = controllers::side(&held, direction)?;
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
                <div class="form-field">
                    <label class="form-label">
                        {self.l10n.text("config-controller-ports")}
                        <Help text={self.l10n.text("config-controller-ports-hint")} />
                    </label>
                    <div class="data-table">
                        {port_row(
                            "config-controller-control",
                            "config-controller-control-hint",
                            side(Direction::Input),
                            "config-controller-control",
                            "config-controller-add-control",
                            wire(Direction::Input),
                        )}
                        {port_row(
                            "config-controller-feedback",
                            "config-controller-feedback-hint",
                            side(Direction::Output),
                            "config-controller-feedback",
                            "config-controller-add-feedback",
                            wire(Direction::Output),
                        )}
                    </div>
                </div>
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

        // Solo safe is what a strip *is* rather than something mixed on, which
        // is why it is here and not a button on the surface: it is set once,
        // when a return or a talkback is patched, and then left alone. Every
        // strip can be one, sends included, so unlike the monitor field above
        // this is never absent.
        let solo_safe_field = self.solo_safe(ctx).map(|solo_safe| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetSoloSafe(!solo_safe));

            self.setting(
                "config-solo-safe",
                self.l10n.text("config-solo-safe-hint"),
                html! {
                    <button
                        type="button"
                        class={classes!("form-toggle", solo_safe.then_some("active"))}
                        data-test="config-solo-safe"
                        aria-pressed={solo_safe.to_string()}
                        {onclick}
                    >
                        <span class={classes!("icon", if solo_safe { "lock-closed" } else { "lock-open" })} />
                        <span>{self.l10n.text(if solo_safe { "config-solo-safe-on" } else { "config-solo-safe-off" })}</span>
                    </button>
                },
                ctx.link().callback(|()| Msg::SetSoloSafe(false)),
            )
        });

        // Which strips the desktop draws as volume sliders. Here for the reason solo
        // safe is: a decision about what the desk is, made once when a channel is
        // patched. Per strip rather than a list on the settings page, the question
        // being asked of the strip already on screen. A send is not offered, being a
        // route into a bus; see `api::DesktopTarget`.
        let desktop_field = self.desktop(ctx).map(|desktop| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetDesktop(!desktop));

            self.setting(
                "config-desktop",
                self.l10n.text("config-desktop-hint"),
                html! {
                    <button
                        type="button"
                        class={classes!("form-toggle", desktop.then_some("active"))}
                        data-test="config-desktop"
                        aria-pressed={desktop.to_string()}
                        {onclick}
                    >
                        <span class={classes!("icon", if desktop { "computer-desktop" } else { "no-symbol" })} />
                        <span>{self.l10n.text(if desktop { "config-desktop-on" } else { "config-desktop-off" })}</span>
                    </button>
                },
                ctx.link().callback(|()| Msg::SetDesktop(false)),
            )
        });

        // Whether this port stands in the graph as a node of its own. Beside
        // `desktop`, the two being how this strip meets the desktop, and not one
        // switch: being mixed from the panel and being selectable as a device are
        // different things. Only a port has one, a media class being carried by a
        // node. Disabled rather than taken away where the running backend cannot
        // offer one, since the setting is stored either way.
        let backend = self.global.clock().borrow().backend;

        let publishes_devices = backend
            .map(api::AudioBackendKind::capabilities)
            .is_none_or(|can| can.publishes_devices);

        let device_field = self.device(ctx).map(|device| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetDevice(!device));

            // The hint is what says *why* the control is dead, so it is the hint
            // that changes rather than a second line appearing beside it.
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
                    <button
                        type="button"
                        class={classes!("form-toggle", device.then_some("active"))}
                        data-test="config-device"
                        aria-pressed={device.to_string()}
                        disabled={!publishes_devices}
                        {onclick}
                    >
                        <span class={classes!("icon", if device { "microphone" } else { "no-symbol" })} />
                        <span>{self.l10n.text(if device { "config-device-on" } else { "config-device-off" })}</span>
                    </button>
                },
                ctx.link().callback(|()| Msg::SetDevice(false)),
            )
        });

        // Whether this strip draws a MIDI meter beside its audio one. A setting
        // rather than something worked out: the routing matrix refuses to join two
        // ends carrying different signals, so nothing routed into a channel can say
        // anything its own signal did not. See `api::MidiMeter`.
        let midi_field = self.midi(ctx).map(|midi| {
            let onchange = ctx.link().callback(Msg::SetMidi);

            self.setting(
                "config-midi",
                self.l10n.text("config-midi-hint"),
                html! { <MidiSelect value={midi} {onchange} /> },
                ctx.link().callback(|()| Msg::SetMidi(api::MidiMeter::Auto)),
            )
        });

        // Which DCAs ride this strip, set beside the groups it is in for the
        // same reason and read as the other half of the same question: a group
        // moves this fader, a DCA scales what passes it.
        let dcas_field = ctx.props().target.dca_target().map(|target| {
            html! {
                <div class="form-field">
                    <label class="form-label">
                        {self.l10n.text("config-dcas")}
                        <Help text={self.l10n.text("config-dcas-hint")} />
                    </label>
                    <Dcas {target} />
                </div>
            }
        });

        // The other end of the same membership: a DCA has no strip of its own
        // to point at, so its page is where what it rides is listed.
        let rides_field = matches!(ctx.props().target, ConfigTarget::Dca(_)).then(|| {
            let ConfigTarget::Dca(dca_id) = ctx.props().target else {
                return Html::default();
            };

            html! {
                <div class="form-field">
                    <label class="form-label">
                        {self.l10n.text("config-dca-rides")}
                        <Help text={self.l10n.text("config-dca-rides-hint")} />
                    </label>
                    <DcaRides {dca_id} />
                </div>
            }
        });

        html! {
            // **No heading.** The titlebar is already named after the strip this
            // window is aimed at (`WindowManager::window_title`), so one here
            // was the same name a hand's breadth below itself — and the name
            // field in the form below is a third copy of it, the one you can
            // actually change.
            <div class="form">
                {identity_fields}
                {controller_fields}
                {meter_field}
                {trim_field}
                {insertion_field}
                {solo_safe_field}
                {desktop_field}
                {device_field}
                {midi_field}
                    {rides_field}
                {dcas_field}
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
}

impl Config {
    /// The target's identity as the model currently holds it.
    /// **What one of this desk's ports is joined to out in the machine.**
    ///
    /// A controller's ports are named after the controller, so a row drawn by
    /// `port.name` answers "which ports is this on" with the name of the thing
    /// being asked about. The device at the far end of the link is the answer,
    /// found the way the matrix finds it: ask each node whether any of its
    /// endpoints is linked to this port.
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

                Some(Identity {
                    name: p.name.clone(),
                    kind: Some(p.kind),
                    style: p.style,
                    port: Some(PortIdentity {
                        channel: p.channel,
                        direction: p.direction,
                        monitor: p.monitor,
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
                    // A DCA carries no signal, so it has no layout: the layout
                    // field is simply not there rather than being there and
                    // meaning nothing.
                    kind: None,
                    style: d.style,
                    port: None,
                    noun: "config-noun-dca",
                })
            }
            // A controller is named, coloured and told apart exactly as a strip
            // is, so it answers here — and answers `None` to everything that is
            // about a *signal*, which is what leaves its page holding only what
            // a controller is.
            ConfigTarget::Controller(id) => {
                let held = controllers::held(&self.global, id)?;

                Some(Identity {
                    // What was typed, and empty for one nobody has named:
                    // `controllers::label` falls back to the identifier for
                    // *drawing* a controller, and putting that in the field
                    // would offer somebody their own identifier to edit.
                    name: held.name.clone().unwrap_or_default(),
                    kind: None,
                    style: held.style(),
                    port: None,
                    noun: "config-noun-controller",
                })
            }
            // **A device is named and coloured and nothing else**, which is
            // the whole of what this desk is entitled to say about a thing it
            // did not make: everything below about a signal answers `None`, and
            // what is left is the page.
            ConfigTarget::Node(id) => {
                let held = nodes::held(&self.global, id)?;

                Some(Identity {
                    // Empty for a device nobody has renamed, so the field
                    // offers a fresh answer rather than the published name for
                    // somebody to edit into a near-copy of itself. What it
                    // reads as when empty is on the `placeholder`.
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
        let ondblclick = reset.reform(|event: MouseEvent| event.prevent_default());

        html! {
            <div class="form-field" title={self.l10n.text("settings-reset-hint")} {ondblclick}>
                <label class="form-label">
                    {self.l10n.text(label)}
                    <Help text={hint} />
                </label>
                {control}
            </div>
        }
    }

    /// Whether this strip is currently exempt from an in-place solo.
    fn desktop(&self, ctx: &Context<Self>) -> Option<bool> {
        match ctx.props().target {
            ConfigTarget::Port(id) => Some(self.global.ports().borrow().get(&id)?.desktop),
            ConfigTarget::Bus(id) => Some(self.global.buses().borrow().get(&id)?.desktop),
            ConfigTarget::Dca(id) => Some(self.global.dcas().borrow().get(&id)?.desktop),
            ConfigTarget::BusInput(..) | ConfigTarget::Controller(..) | ConfigTarget::Node(..) => {
                None
            }
        }
    }

    /// Whether this port stands in the graph as a node of its own.
    fn device(&self, ctx: &Context<Self>) -> Option<bool> {
        match ctx.props().target {
            ConfigTarget::Port(id) => Some(self.global.ports().borrow().get(&id)?.device),
            ConfigTarget::Bus(..)
            | ConfigTarget::Dca(..)
            | ConfigTarget::BusInput(..)
            | ConfigTarget::Controller(..)
            | ConfigTarget::Node(..) => None,
        }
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

    fn solo_safe(&self, ctx: &Context<Self>) -> Option<bool> {
        match ctx.props().target {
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
            // A controller carries nothing that is soloed, so the field is
            // absent rather than there and meaning nothing.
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
            // A device out in the graph is a stored row of this desk's own, not
            // a strip with settings on the server; what it holds is written
            // through `nodes`, which is the one door for it.
            ConfigTarget::Node(..) => (),
            // A route through a bus is none of these, and has no configuration
            // of its own to set. A controller has one and it is not keyed
            // against a strip: every field of it is written through
            // `controllers`, and the presses that do so never reach here.
            ConfigTarget::BusInput(..) | ConfigTarget::Controller(..) => (),
        }
    }

    /// Commit whatever the name field holds, if it says anything new.
    fn commit_name(&mut self, ctx: &Context<Self>) {
        let Some(name) = self.name.clone() else {
            return;
        };

        // A device's name is an *override*: emptying the field hands it back
        // the name it publishes rather than leaving it answering to nothing,
        // which is why this does not go through `ConfigField::Name`.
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
struct Current {
    meter: Option<Insertion>,
    meter_effects: bool,
    insertion: Option<Insertion>,
    trim: Option<f32>,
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
                    };
                };

                Current {
                    meter: Some(p.meter),
                    meter_effects: true,
                    insertion: None,
                    trim: matches!(p.direction, Direction::Input).then_some(p.trim),
                }
            }
            ConfigTarget::BusInput(bus_id, from_port) => {
                let buses = self.global.buses().borrow();
                let bi = buses.get(&bus_id).and_then(|b| b.inputs.get(&from_port));

                Current {
                    meter: Some(bi.map(|l| l.meter).unwrap_or_default()),
                    meter_effects: false,
                    insertion: Some(bi.map(|l| l.insertion).unwrap_or_default()),
                    trim: None,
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
                }
            }
            // Nothing passes a DCA and nothing that is mixed passes a
            // controller, so neither has anything to meter, a trim to correct on
            // the way in, or a route to place.
            ConfigTarget::Dca(..) | ConfigTarget::Controller(..) | ConfigTarget::Node(..) => {
                Current {
                    meter: None,
                    meter_effects: false,
                    insertion: None,
                    trim: None,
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
        <div class="form-range">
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
        </div>
    }
}

/// The glyph for one tap point: the strip drawn as a fader with a star for that
/// side's effects, and a caret marking where the meter reads.
pub(crate) fn tap_glyph(insertion: Insertion) -> Html {
    let name = Insertion::from_tap_index(insertion.tap_index()).short();

    html! {
        <span class={classes!("tap", name)} />
    }
}

/// The four tap points as the rows a menu offers, with the one it is at marked.
pub(crate) fn insertion_toggle(current: Insertion, on_change: Callback<Insertion>) -> Html {
    choices(&current, &insertion_choices(Insertion::ALL), on_change)
}

/// The tap points `all` names, each drawn with its own glyph.
pub(crate) fn insertion_choices(
    all: impl IntoIterator<Item = Insertion>,
) -> Vec<Choice<Insertion>> {
    all.into_iter()
        .map(|insertion| {
            Choice::new(insertion, insertion.label().to_owned())
                .glyph(tap_glyph(insertion))
                .key(insertion.short())
        })
        .collect()
}
