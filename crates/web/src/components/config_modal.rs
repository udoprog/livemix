use api::{BusId, Direction, Insertion, PortId};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::Modal;
use crate::error::{Error, ErrorSink, Message};
use crate::{Global, gain};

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
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::SetWs(ws) => {
                self.ws = ws;
                true
            }
            Msg::OnResponse(response) => match self.try_update(Msg::OnResponse(response)) {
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
                <div class="config-field">
                    <label class="config-label">{"Input trim"}</label>
                    {trim_control(trim, on_trim)}
                    <span class="config-hint">
                        {"Correction applied at the head of the strip, ahead of the meter, the fader and every route."}
                    </span>
                </div>
            }
        });

        let insertion_field = insertion.map(|insertion| {
            let on_insertion = ctx.link().callback(Msg::SetInsertion);

            html! {
                <div class="config-field">
                    <label class="config-label">{"Routing insertion"}</label>
                    {insertion_toggle(insertion, on_insertion)}
                    <span class="config-hint">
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

        html! {
            <Modal title={title} on_close={ctx.props().on_close.clone()}>
                <div class="config-form">
                    <div class="config-field">
                        <label class="config-label">{"Meter & analyzer"}</label>
                        {meter_toggle}
                        <span class="config-hint">{meter_hint}</span>
                    </div>

                    {trim_field}
                    {insertion_field}
                </div>
            </Modal>
        }
    }
}

impl ConfigModal {
    fn try_update(&self, msg: Msg) -> Result<(), Error> {
        let Msg::OnResponse(response) = msg else {
            unreachable!("only response messages are fallible")
        };
        let packet = response.map_err(|error| Error::new(Message::UpdatingConfig, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(Message::UpdatingConfig, error))?;
        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(())
    }
}

/// The settings the dialog shows for whatever it was opened on.
struct Current {
    title: AttrValue,
    meter: Insertion,
    /// Whether the meter tap can sit either side of a plugin chain, which it can
    /// only do on a target that has chains — a port or a bus master, not a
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
        <div class="config-trim">
            <input
                class="config-trim-range"
                type="range"
                min={gain::TRIM_MIN.to_string()}
                max={gain::TRIM_MAX.to_string()}
                value={knob.to_string()}
                {oninput} />
            <span class="config-trim-value clickable" title="Click to reset to 0 dB" onclick={onreset}>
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
            <button class={classes!("config-toggle", active.then_some("active"))} {onclick}>
                {insertion.label()}
            </button>
        }
    };

    html! {
        <div class="config-toggle-group config-toggle-grid">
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
            <button class={classes!("config-toggle", active.then_some("active"))} {onclick}>
                {insertion.label()}
            </button>
        }
    };

    html! {
        <div class="config-toggle-group">
            { for Insertion::CHAINS.iter().copied().map(button) }
        </div>
    }
}
