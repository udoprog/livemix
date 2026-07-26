use api::{BusId, Channel, Color, ConfigField, ConfigValue, Direction, Insertion, Kind, PortId};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::{ButtonLink, ChannelSelect, KindSelect, Modal};
use crate::error::{Error, ErrorSink, Message};
use crate::{Global, Route, gain};

/// What a [`ConfigModal`] configures. Reused wherever a bus link or a port is
/// referenced, so any view can open the same dialog.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ConfigTarget {
    /// An input or output port.
    Port(PortId),
    /// One source feeding a bus.
    BusInput(BusId, PortId),
    /// A bus configuration.
    Bus(BusId),
}

pub(crate) enum Msg {
    SetGlobal(Global),
    SetWs(ws::Handle),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    SetMeter(Insertion),
    SetInsertion(Insertion),
    SetTrim(i32),
    /// A keystroke in the name field. Held as a draft until it is committed.
    EditName(String),
    /// Commit whatever the name field holds, on blur or on enter.
    CommitName,
    SetKind(Kind),
    SetChannel(Channel),
    SetColor(Color),
    SetTextColor(Color),
    /// Arm or disarm the removal confirmation.
    ArmRemove(bool),
    /// Delete whatever the dialog is open on.
    RemoveTarget,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) target: ConfigTarget,
    pub(crate) on_close: Callback<()>,
}

pub(crate) struct ConfigModal {
    global: Global,
    _global_handle: ContextHandle<Global>,
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    request: ws::Request,
    /// The name being typed, held until the server is showing it back. The
    /// whole surface is restated on any change, so a field driven straight from
    /// the model would be rewritten mid-word.
    name: Option<String>,
    /// Whether the remove button is armed. Removing a port takes its routes and
    /// its plugin chain with it, so it asks first.
    arm_remove: bool,
}

impl Component for ConfigModal {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobal))
            .expect_throw("missing global");

        let (ws, _ws_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetWs))
            .expect_throw("missing ws");
        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect_throw("missing error sink");

        Self {
            global,
            _global_handle,
            ws,
            _ws_handle,
            errors,
            _errors_handle,
            request: ws::Request::default(),
            name: None,
            arm_remove: false,
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // Nothing typed against one target carries over to another.
        if ctx.props().target != old.target {
            self.name = None;
            self.arm_remove = false;
        }

        true
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetGlobal(global) => {
                self.global = global;

                // Let go of the typed name once the server is showing it, so
                // the field goes back to following the model.
                if self.name.is_some() && self.name == self.identity(ctx).map(|id| id.name) {
                    self.name = None;
                }

                true
            }
            Msg::SetWs(ws) => {
                self.ws = ws;
                true
            }
            Msg::OnResponse(response) => match self.try_update(ctx, Msg::OnResponse(response)) {
                Ok(()) => false,
                Err(error) => {
                    self.errors.emit(error);
                    false
                }
            },
            Msg::SetMeter(meter) => {
                self.request = match ctx.props().target {
                    ConfigTarget::Port(port_id) => self
                        .ws
                        .request()
                        .body(api::SetPortMeterRequest { port_id, meter })
                        .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                        .send(),
                    ConfigTarget::BusInput(bus_id, from_port) => self
                        .ws
                        .request()
                        .body(api::SetBusInputMeterRequest {
                            bus_id,
                            from_port,
                            meter,
                        })
                        .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                        .send(),
                    ConfigTarget::Bus(bus_id) => self
                        .ws
                        .request()
                        .body(api::SetBusMeterRequest { bus_id, meter })
                        .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                        .send(),
                };

                false
            }
            Msg::SetTrim(knob) => {
                if let ConfigTarget::Port(port_id) = ctx.props().target {
                    self.request = self
                        .ws
                        .request()
                        .body(api::SetPortTrimRequest {
                            port_id,
                            trim: gain::trim_to_gain(knob),
                        })
                        .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                        .send();
                }

                false
            }
            Msg::SetInsertion(insertion) => {
                if let ConfigTarget::BusInput(bus_id, from_port) = ctx.props().target {
                    self.request = self
                        .ws
                        .request()
                        .body(api::SetBusInputInsertionRequest {
                            bus_id,
                            from_port,
                            insertion,
                        })
                        .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                        .send();
                }

                false
            }
            Msg::EditName(name) => {
                self.name = Some(name);
                // The field is uncontrolled while it is being typed in; redrawing
                // it would only move the caret.
                false
            }
            Msg::CommitName => {
                self.commit_name(ctx);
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
                self.set_config(ctx, ConfigField::Color, color.to_string());
                false
            }
            Msg::SetTextColor(color) => {
                self.set_config(ctx, ConfigField::TextColor, color.to_string());
                false
            }
            Msg::ArmRemove(arm) => {
                self.arm_remove = arm;
                true
            }
            Msg::RemoveTarget => {
                self.arm_remove = false;
                self.remove(ctx);
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let Current {
            title,
            meter,
            meter_effects,
            insertion,
            trim,
        } = self.current(ctx);

        let on_meter = ctx.link().callback(Msg::SetMeter);

        let trim_field = trim.map(|trim| {
            let on_trim = ctx.link().callback(Msg::SetTrim);

            html! {
                <div class="form-field">
                    <label class="form-label">{"Input trim"}</label>
                    {trim_control(trim, on_trim)}
                    <span class="form-hint">
                        {"Correction applied at the head of the strip, ahead of the meter, the fader and every route."}
                    </span>
                </div>
            }
        });

        let insertion_field = insertion.map(|insertion| {
            let on_insertion = ctx.link().callback(Msg::SetInsertion);

            html! {
                <div class="form-field">
                    <label class="form-label">{"Routing insertion"}</label>
                    {insertion_toggle(insertion, on_insertion)}
                    <span class="form-hint">
                        {"Where this route reads the source: ahead of its fader or after it, and \
                          ahead of that side's effects or after them."}
                    </span>
                </div>
            }
        });

        // A route has no chain of its own for a tap to sit after, so its meter
        // only offers the two fader-relative points.
        let (meter_toggle, meter_hint) = if meter_effects {
            (
                insertion_toggle(meter, on_meter),
                "Where the meter and spectrum tap the signal: relative to the fader, and to the \
                 effects on that side of it.",
            )
        } else {
            (
                fader_toggle(meter, on_meter),
                "Where the meter and spectrum tap the route, relative to its fader.",
            )
        };

        // A port is the only target this dialog can define rather than merely
        // configure: a bus is edited on the buses page, and a route is nothing
        // but the pairing of a port with a bus.
        let identity = self.identity(ctx);

        // A port and a bus are each a thing in their own right, with a name and
        // a channel layout that this dialog is now the only place to set. A
        // route through a bus is neither, and has none of this.
        let identity_fields = identity.clone().map(|id| {
            let name = self.name.clone().unwrap_or(id.name);
            let is_port = id.port.is_some();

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

            // Only a port sits somewhere in the graph; a bus is a mix, and has
            // no single position to be mapped to.
            let channel_field = id.port.filter(|_| !id.kind.is_stereo()).map(|port| {
                let onchannel = ctx.link().callback(Msg::SetChannel);

                html! {
                    <div class="form-field">
                        <label class="form-label">{"Channel"}</label>
                        <div class="form-options">
                            <ChannelSelect class="btn btn-channel" value={port.channel} onchange={onchannel} />
                        </div>
                        <span class="form-hint">
                            {"The position this port carries, as the graph sees it."}
                        </span>
                    </div>
                }
            });

            // Both a port and a bus are drawn in colours of their own: one the
            // band beside the name, one the name itself.
            let oncolor = ctx.link().batch_callback(|e: Event| {
                let input: HtmlInputElement = e.target_unchecked_into();
                str::parse(&input.value()).ok().map(Msg::SetColor)
            });

            let ontextcolor = ctx.link().batch_callback(|e: Event| {
                let input: HtmlInputElement = e.target_unchecked_into();
                str::parse(&input.value()).ok().map(Msg::SetTextColor)
            });

            let noun = if is_port { "port" } else { "bus" };

            let colour_fields = html! {
                <>
                    <div class="form-field">
                        <label class="form-label">{"Colour"}</label>
                        <input class="input-color" type="color" value={picker_value(id.color)} onchange={oncolor} />
                        <span class="form-hint">
                            {format!("How this {noun} is banded wherever it is drawn.")}
                        </span>
                    </div>

                    <div class="form-field">
                        <label class="form-label">{"Text colour"}</label>
                        <input class="input-color" type="color" value={picker_value(id.text_color)} onchange={ontextcolor} />
                        <span class="form-hint">
                            {format!("What colour this {noun}'s name is written in.")}
                        </span>
                    </div>
                </>
            };

            let layout_hint = if is_port {
                "A stereo port is two channels behind one fader, with a meter each."
            } else {
                "How wide the mix is. Every route in and out of the bus follows it \
                 unless it maps its channels explicitly."
            };

            html! {
                <>
                    <div class="form-field">
                        <label class="form-label">{"Name"}</label>
                        <input
                            class="input-text"
                            type="text"
                            value={name}
                            {oninput}
                            {onblur}
                            {onkeydown} />
                    </div>

                    <div class="form-field">
                        <label class="form-label">{"Layout"}</label>
                        <div class="btn-group">
                            <KindSelect value={id.kind} onchange={onkind} />
                        </div>
                        <span class="form-hint">{layout_hint}</span>
                    </div>

                    {channel_field}
                    {colour_fields}
                </>
            }
        });

        // Following the target to its routes and deleting it both end this
        // dialog, so they lead it rather than hiding under the settings: they
        // are what you came for when you are not here to adjust anything.
        let actions = identity.as_ref().map(|id| self.actions(ctx, id));

        html! {
            <Modal title={title} on_close={ctx.props().on_close.clone()}>
                <div class="form">
                    {actions}
                    {identity_fields}

                    <div class="form-field">
                        <label class="form-label">{"Meter & analyzer"}</label>
                        {meter_toggle}
                        <span class="form-hint">{meter_hint}</span>
                    </div>

                    {trim_field}
                    {insertion_field}
                </div>
            </Modal>
        }
    }
}

/// `<input type="color">` only accepts `#rrggbb`. An unset colour is
/// [`Color::EMPTY`], which prints its alpha and would be rejected outright, so
/// the alpha is dropped and the picker opens on the plain black it would have
/// fallen back to.
fn picker_value(color: Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        color.red(),
        color.green(),
        color.blue()
    )
}

/// What a target *is*, as opposed to how it is metered: the fields the ports and
/// buses pages used to own, which now live in this dialog.
///
/// A bus is a name and a channel layout. A port is that plus where it sits in
/// the graph and the colour it is drawn in.
#[derive(Clone, PartialEq)]
struct Identity {
    name: String,
    kind: Kind,
    /// The band beside the name, and the colour the name is written in. Both a
    /// port and a bus carry them.
    color: Color,
    text_color: Color,
    port: Option<PortIdentity>,
}

#[derive(Clone, Copy, PartialEq)]
struct PortIdentity {
    channel: Channel,
    direction: Direction,
}

impl ConfigModal {
    /// The target's identity as the model currently holds it.
    ///
    /// A route through a bus has none: it is not a thing in its own right, only
    /// the pairing of a port with a bus.
    fn identity(&self, ctx: &Context<Self>) -> Option<Identity> {
        match ctx.props().target {
            ConfigTarget::Port(port_id) => {
                let ports = self.global.ports().borrow();
                let p = ports.get(&port_id)?;

                Some(Identity {
                    name: p.name.clone(),
                    kind: p.kind,
                    color: p.color,
                    text_color: p.text_color,
                    port: Some(PortIdentity {
                        channel: p.channel,
                        direction: p.direction,
                    }),
                })
            }
            ConfigTarget::Bus(bus_id) => {
                let buses = self.global.buses().borrow();
                let b = buses.get(&bus_id)?;

                Some(Identity {
                    name: b.name.clone(),
                    kind: b.kind,
                    color: b.color,
                    text_color: b.text_color,
                    port: None,
                })
            }
            ConfigTarget::BusInput(..) => None,
        }
    }

    /// The two actions that end the dialog: following the target to its routes,
    /// and deleting it. They lead the form rather than trail it — they are what
    /// the dialog is for when you are not here to adjust something.
    fn actions(&self, ctx: &Context<Self>, id: &Identity) -> Html {
        let (noun, routes) = match (ctx.props().target, id.port) {
            (ConfigTarget::Port(port_id), Some(port)) => (
                "Port",
                Route::PortRouting {
                    direction: port.direction,
                    port_id,
                },
            ),
            (ConfigTarget::Bus(bus_id), _) => ("Bus", Route::BusRouting { bus_id }),
            _ => return Html::default(),
        };

        let remove = if self.arm_remove {
            let onconfirm = ctx.link().callback(|_: MouseEvent| Msg::RemoveTarget);
            let oncancel = ctx.link().callback(|_: MouseEvent| Msg::ArmRemove(false));

            html! {
                <>
                    <span class="btn btn-input disabled">{"Remove?"}</span>
                    <span class="btn btn-danger" onclick={onconfirm} title="Confirm">
                        <span class="icon trash" />
                    </span>
                    <span class="btn btn-primary" onclick={oncancel} title="Cancel">
                        <span class="icon x-mark" />
                    </span>
                </>
            }
        } else {
            let onremove = ctx.link().callback(|_: MouseEvent| Msg::ArmRemove(true));
            let title = format!(
                "Remove this {} (requires confirmation)",
                noun.to_lowercase()
            );

            html! {
                <span class="btn" onclick={onremove} {title}>
                    <span class="icon trash" />
                    <span>{"Remove"}</span>
                </span>
            }
        };

        html! {
            <div class="form-field">
                <label class="form-label">{noun}</label>
                <div class="btn-group">
                    <ButtonLink to={routes} title={format!("See routes for this {}", noun.to_lowercase())}>
                        <span class="icon link" />
                        <span>{"Routes"}</span>
                    </ButtonLink>
                    {remove}
                </div>
                <span class="form-hint">
                    {format!("Removing a {} takes its routes and its plugin chain with it.", noun.to_lowercase())}
                </span>
            </div>
        }
    }

    /// Store one configuration value against the target.
    ///
    /// Each key travels on its own, so changing a colour says only that the
    /// colour changed rather than restating everything the target is.
    fn set_config(&mut self, ctx: &Context<Self>, field: ConfigField, value: String) {
        let request = self.ws.request();
        let on_response = ctx.link().callback(Msg::OnResponse);
        let value = ConfigValue::Text(value);

        self.request = match ctx.props().target {
            ConfigTarget::Port(port_id) => request
                .body(api::SetPortConfigRequest {
                    port_id,
                    key: field.key(),
                    value,
                })
                .on_raw_packet(on_response)
                .send(),
            ConfigTarget::Bus(bus_id) => request
                .body(api::SetBusConfigRequest {
                    bus_id,
                    key: field.key(),
                    value,
                })
                .on_raw_packet(on_response)
                .send(),
            // A route through a bus is neither, and has no configuration of its
            // own to set.
            ConfigTarget::BusInput(..) => return,
        };
    }

    /// Commit whatever the name field holds, if it says anything new.
    fn commit_name(&mut self, ctx: &Context<Self>) {
        let Some(name) = self.name.clone() else {
            return;
        };

        self.set_config(ctx, ConfigField::Name, name);
    }

    /// Set the target's channel layout, which is a column rather than a
    /// configuration value.
    fn set_kind(&mut self, ctx: &Context<Self>, kind: Kind) {
        let request = self.ws.request();
        let on_response = ctx.link().callback(Msg::OnResponse);

        self.request = match ctx.props().target {
            ConfigTarget::Port(port_id) => request
                .body(api::SetPortKindRequest { port_id, kind })
                .on_raw_packet(on_response)
                .send(),
            ConfigTarget::Bus(bus_id) => request
                .body(api::SetBusKindRequest { bus_id, kind })
                .on_raw_packet(on_response)
                .send(),
            ConfigTarget::BusInput(..) => return,
        };
    }

    /// Delete whatever the dialog is open on.
    fn remove(&mut self, ctx: &Context<Self>) {
        let request = self.ws.request();
        let on_response = ctx.link().callback(Msg::OnResponse);
        let port = self.identity(ctx).and_then(|id| id.port);

        self.request = match (ctx.props().target, port) {
            (ConfigTarget::Port(port_id), Some(port)) => request
                .body(api::RemovePortRequest {
                    direction: port.direction,
                    port_id,
                })
                .on_raw_packet(on_response)
                .send(),
            (ConfigTarget::Bus(bus_id), _) => request
                .body(api::RemoveBusRequest { bus_id })
                .on_raw_packet(on_response)
                .send(),
            _ => return,
        };

        // It is gone as far as this dialog is concerned; there is nothing left
        // for it to configure.
        ctx.props().on_close.emit(());
    }

    fn try_update(&self, ctx: &Context<Self>, msg: Msg) -> Result<(), Error> {
        let Msg::OnResponse(response) = msg else {
            unreachable!("only response messages are fallible")
        };

        // Since this dialog took over what the ports and buses pages used to
        // do, a request it sends against one of those is a change to the thing
        // itself — its name, its layout, its colour — and says so when it fails.
        // A route through a bus is the only target that is purely configuration.
        let message = match ctx.props().target {
            ConfigTarget::Port(..) => Message::UpdatingPort,
            ConfigTarget::Bus(..) => Message::UpdatingBus,
            ConfigTarget::BusInput(..) => Message::UpdatingConfig,
        };

        let packet = response.map_err(|error| Error::new(message, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(message, error))?;
        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(())
    }
}

/// The settings the dialog shows for whatever it was opened on.
struct Current {
    title: AttrValue,
    meter: Insertion,
    /// Whether the meter tap can sit either side of a plugin chain, which it can
    /// only do on a target that has chains — a port or a bus, not a
    /// single route through one.
    meter_effects: bool,
    /// `None` for a port: routing insertion is a bus-input setting.
    insertion: Option<Insertion>,
    /// `None` unless the target is an input port, the only thing with a trim.
    trim: Option<f32>,
}

impl ConfigModal {
    /// Look up the dialog title and the target's current settings.
    fn current(&self, ctx: &Context<Self>) -> Current {
        match ctx.props().target {
            ConfigTarget::Port(port_id) => {
                let ports = self.global.ports().borrow();

                let Some(p) = ports.get(&port_id) else {
                    return Current {
                        title: AttrValue::from("Port"),
                        meter: Insertion::PostFaderEffects,
                        meter_effects: true,
                        insertion: None,
                        trim: None,
                    };
                };

                Current {
                    title: AttrValue::from(p.name.clone()),
                    meter: p.meter,
                    meter_effects: true,
                    insertion: None,
                    trim: matches!(p.direction, Direction::Input).then_some(p.trim),
                }
            }
            ConfigTarget::BusInput(bus_id, from_port) => {
                let buses = self.global.buses().borrow();
                let ports = self.global.ports().borrow();

                let bus = buses.get(&bus_id);
                let bi = bus.and_then(|b| b.inputs.get(&from_port));

                let title = match (
                    ports.get(&from_port).map(|p| p.name.clone()),
                    bus.map(|b| b.name.clone()),
                ) {
                    (Some(from), Some(to)) => AttrValue::from(format!("{from} to {to}")),
                    _ => AttrValue::from("Route"),
                };

                Current {
                    title,
                    meter: bi.map(|l| l.meter).unwrap_or_default(),
                    meter_effects: false,
                    insertion: Some(bi.map(|l| l.insertion).unwrap_or_default()),
                    trim: None,
                }
            }
            ConfigTarget::Bus(bus_id) => {
                let buses = self.global.buses().borrow();
                let b = buses.get(&bus_id);

                Current {
                    title: b
                        .map(|b| AttrValue::from(b.name.clone()))
                        .unwrap_or_else(|| AttrValue::from("Bus")),
                    meter: b.map(|b| b.meter).unwrap_or_default(),
                    meter_effects: true,
                    insertion: None,
                    trim: None,
                }
            }
        }
    }
}

/// A trim slider spanning the supported range, with a readout that resets to
/// unity when clicked.
fn trim_control(trim: f32, on_change: Callback<i32>) -> Html {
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
            <span class="form-range-value clickable" title="Click to reset to 0 dB" onclick={onreset}>
                {format!("{} dB", gain::to_trim_db(knob))}
            </span>
        </div>
    }
}

/// A button per insertion point, laid out as a grid: pre-fader on the top row,
/// post-fader on the bottom, plain on the left and after that side's effects on
/// the right.
///
/// `Unknown` renders as post-fader, matching its runtime behavior.
fn insertion_toggle(current: Insertion, on_change: Callback<Insertion>) -> Html {
    let button = |insertion: Insertion| {
        // Both halves have to agree for a point to be the one selected, and
        // `Unknown` answers the same as `PostFader` does to both.
        let active = current.is_post_fader() == insertion.is_post_fader()
            && current.has_effects() == insertion.has_effects();

        let onclick = on_change.reform(move |_: MouseEvent| insertion);

        html! {
            <button class={classes!("form-toggle", active.then_some("active"))} {onclick}>
                {insertion.label()}
            </button>
        }
    };

    html! {
        <div class="form-toggle-group form-toggle-grid">
            { for Insertion::ALL.iter().copied().map(button) }
        </div>
    }
}

/// A pre/post-fader two-button toggle, for a target with no chains for a tap to
/// sit either side of. `Unknown` renders as post-fader, matching its runtime
/// behavior.
fn fader_toggle(current: Insertion, on_change: Callback<Insertion>) -> Html {
    let button = |insertion: Insertion| {
        let active = current.is_post_fader() == insertion.is_post_fader();
        let onclick = on_change.reform(move |_: MouseEvent| insertion);

        html! {
            <button class={classes!("form-toggle", active.then_some("active"))} {onclick}>
                {insertion.label()}
            </button>
        }
    };

    html! {
        <div class="form-toggle-group">
            { for Insertion::CHAINS.iter().copied().map(button) }
        </div>
    }
}
