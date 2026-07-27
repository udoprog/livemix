//! The dialog behind the graph clock: what it is running, and what livemix
//! wants of it.
//!
//! The quantum is the one setting here that is not livemix's to keep to itself.
//! It belongs to the whole PipeWire graph, every node in it runs the same
//! number of frames per cycle, so the dialog reads as two halves: what the
//! graph is doing, which is reported, and what livemix asks of it, which is
//! stored and then imposed. Keeping the two visibly apart is the point: a
//! wanted quantum that has not been applied should never look like the one in
//! force.

use std::mem;

use api::{GraphClockEvent, GraphConfig};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::Modal;
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::ui::{ContextMenu, Help};

pub(crate) enum Msg {
    SetGlobal(Global),
    SetWs(ws::Handle),
    SetL10n(L10n),
    ConfigSaved(Result<ws::RawPacket, ws::Error>),
    Forced(Result<ws::RawPacket, ws::Error>),
    /// Open or close the buffer size menu.
    ToggleSizes(bool),
    /// Want this quantum, or `None` to leave the graph to negotiate its own.
    SetQuantum(Option<u32>),
    SetEnforce(bool),
    /// Write the graph's forced quantum now, or release it with `None`.
    Force(Option<u32>),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// What livemix wants of the clock, as stored. The dialog is controlled: it
    /// sends a change and redraws when it comes back, so what is shown is
    /// always what is stored.
    pub(crate) config: GraphConfig,
    pub(crate) on_close: Callback<()>,
}

pub(crate) struct ClockConfigModal {
    global: Global,
    _global_handle: ContextHandle<Global>,
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    /// Kept apart so a stored setting and an applied quantum are never each
    /// other's cancelled request, a client may well do both in one gesture.
    set_config: ws::Request,
    force: ws::Request,
    /// Whether the buffer size menu is open, and the button it hangs off.
    sizes_open: bool,
    sizes_anchor: NodeRef,
}

impl Component for ClockConfigModal {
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

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect_throw("missing error sink");

        Self {
            global,
            _global_handle,
            ws,
            _ws_handle,
            l10n,
            _l10n_handle,
            errors,
            _errors_handle,
            set_config: ws::Request::default(),
            force: ws::Request::default(),
            sizes_open: false,
            sizes_anchor: NodeRef::default(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let config = ctx.props().config;

        // A change to the stored settings is not redrawn here, it comes back
        // from the server and arrives as a prop. Opening or closing the menu is
        // ours alone, so that is the only thing that redraws on its own.
        let mut redraw = false;

        let next = match msg {
            Msg::SetGlobal(global) => {
                self.global = global;
                return true;
            }
            Msg::SetWs(ws) => {
                self.ws = ws;
                return true;
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                return true;
            }
            Msg::ConfigSaved(response) => {
                self.report(response, Message::UpdatingConfig);
                return false;
            }
            Msg::Forced(response) => {
                self.report(response, Message::ForcingQuantum);
                return false;
            }
            Msg::Force(quantum) => {
                self.force = self
                    .ws
                    .request()
                    .body(api::ForceQuantumRequest { quantum })
                    .on_raw_packet(ctx.link().callback(Msg::Forced))
                    .send();

                return false;
            }
            Msg::ToggleSizes(open) => {
                if self.sizes_open == open {
                    return false;
                }

                self.sizes_open = open;
                return true;
            }
            Msg::SetQuantum(quantum) => {
                // Picking closes the menu, including the picking of what was
                // already chosen, which is how a menu is dismissed by agreeing
                // with it.
                redraw = mem::take(&mut self.sizes_open);
                GraphConfig { quantum, ..config }
            }
            Msg::SetEnforce(enforce) => GraphConfig { enforce, ..config },
        };

        if next == config {
            return redraw;
        }

        // A payload that will not serialize is a bug rather than a user error,
        // and sending nothing is better than sending something unreadable back
        // to every client.
        let Ok(payload) = next.encode() else {
            return false;
        };

        self.set_config = self
            .ws
            .request()
            .body(api::SetConfigRequest {
                key: GraphConfig::KEY.to_owned(),
                payload,
                scope: GraphConfig::SCOPE,
            })
            .on_raw_packet(ctx.link().callback(Msg::ConfigSaved))
            .send();

        redraw
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().config;
        let clock = self.global.clock().borrow();
        let link = ctx.link();

        // What the graph is doing. The rate is read beside the quantum because
        // neither says anything about latency on its own.
        let readings = html! {
            <div class="rows clock-readings">
                {self.reading("clock-quantum", self.frames(clock.quantum, clock.rate))}
                {self.reading("clock-rate", self.hz(clock.rate))}
                {self.reading("clock-format", clock.format.clone().unwrap_or_else(|| self.l10n.text("clock-unknown")))}
                {self.reading("clock-forced", match clock.forced_quantum {
                    Some(quantum) => self.frames(Some(quantum), clock.rate),
                    None => self.l10n.text("clock-not-forced"),
                })}
                {self.reading("clock-forced-rate", match clock.forced_rate {
                    Some(rate) => self.hz(Some(rate)),
                    None => self.l10n.text("clock-not-forced"),
                })}
                {self.reading("clock-default-quantum", self.frames(clock.default_quantum, clock.rate))}
                {self.reading("clock-default-rate", self.hz(clock.default_rate))}
                {self.reading("clock-limits", self.limits(&clock))}
            </div>
        };

        // Ten sizes will not fit across a dialog as a row of buttons, and a row
        // that has to shrink to fit is a row of numbers too small to aim at.
        // The current one is shown and the rest are a click away, where there
        // is room to say what each of them costs in latency.
        let sizes = (self.sizes_open).then(|| {
            let auto = self.size_option(
                self.l10n.text("clock-auto"),
                None,
                config.quantum.is_none(),
                link.callback(|()| Msg::SetQuantum(None)),
            );

            let offered = GraphConfig::CHOICES.into_iter().map(|quantum| {
                self.size_option(
                    self.l10n
                        .msg("clock-frames", &args([("frames", quantum.to_string())])),
                    latency_ms(quantum, clock.rate),
                    config.quantum == Some(quantum),
                    link.callback(move |()| Msg::SetQuantum(Some(quantum))),
                )
            });

            html! {
                <ContextMenu
                    anchor={self.sizes_anchor.clone()}
                    on_close={link.callback(|()| Msg::ToggleSizes(false))}
                >
                    <div class="rows clock-options">
                        {auto}
                        { for offered }
                    </div>
                </ContextMenu>
            }
        });

        let sizes_open = self.sizes_open;

        let size_label = match config.quantum {
            Some(quantum) => self
                .l10n
                .msg("clock-frames", &args([("frames", quantum.to_string())])),
            None => self.l10n.text("clock-auto"),
        };

        // Off and on as two buttons rather than a checkbox, because that is how
        // every other setting in these dialogs is chosen.
        let enforce = config.enforce;

        let enforce_off = self.choice(
            self.l10n.text("clock-enforce-off"),
            !enforce,
            link.callback(|()| Msg::SetEnforce(false)),
        );

        let enforce_on = self.choice(
            self.l10n.text("clock-enforce-on"),
            enforce,
            link.callback(|()| Msg::SetEnforce(true)),
        );

        // Nothing can be written without the daemon's settings object, and
        // without it a wanted quantum is only a note to itself. Say so once,
        // beside the controls it disables, rather than on each of them.
        let unavailable = (!clock.writable).then(|| {
            html! {
                <span class="form-hint">{self.l10n.text("clock-unavailable-hint")}</span>
            }
        });

        let wanted = config.quantum;

        html! {
            <Modal
                title={self.l10n.text("clock-title")}
                help={self.l10n.text("clock-global-hint")}
                on_close={ctx.props().on_close.clone()}
            >
                <div class="form">
                    {readings}

                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("clock-wanted")}
                            <Help text={self.wanted_hint(wanted, clock.rate)} />
                        </label>
                        <button
                            ref={self.sizes_anchor.clone()}
                            type="button"
                            class="btn clock-select"
                            aria-haspopup="menu"
                            aria-expanded={sizes_open.to_string()}
                            onclick={link.callback(move |_: MouseEvent| Msg::ToggleSizes(!sizes_open))}
                        >
                            <span class="fill">{size_label}</span>
                            <span class="icon chevron-down" />
                        </button>
                        {sizes}
                    </div>

                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("clock-enforce")}
                            <Help text={self.l10n.text("clock-enforce-hint")} />
                        </label>
                        <div class="form-toggle-group">
                            {enforce_off}
                            {enforce_on}
                        </div>
                    </div>

                    <div class="form-field">
                        // One action, whose meaning is always "make the graph
                        // match what is selected", including handing it back
                        // when what is selected is `Auto`. A separate release
                        // would be the same button for `Auto`, and with
                        // enforcement on it would lose a fight with the setting
                        // that put the force there. Nothing to write when the
                        // graph is already where it is wanted.
                        <button
                            type="button"
                            class="btn"
                            disabled={clock.forced_quantum == wanted || !clock.writable}
                            title={self.l10n.text("clock-apply-hint")}
                            onclick={link.callback(move |_: MouseEvent| Msg::Force(wanted))}
                        >
                            {self.l10n.text("clock-apply")}
                        </button>

                        {unavailable}
                    </div>
                </div>
            </Modal>
        }
    }
}

impl ClockConfigModal {
    /// Surface whatever came back from a request, which for these is only ever
    /// the acknowledgement or the reason there is none.
    fn report(&self, response: Result<ws::RawPacket, ws::Error>, message: Message) {
        if let Err(error) = self.try_ack(response, message) {
            self.errors.emit(error);
        }
    }

    fn try_ack(
        &self,
        response: Result<ws::RawPacket, ws::Error>,
        message: Message,
    ) -> Result<(), Error> {
        let packet = response.map_err(|error| Error::new(message, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(message, error))?;
        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(())
    }

    /// One reported value, named.
    fn reading(&self, label: &str, value: String) -> Html {
        html! {
            <div class="columns clock-reading">
                <span class="fill">{self.l10n.text(label)}</span>
                <span class="clock-value">{value}</span>
            </div>
        }
    }

    /// A quantum, with the latency it amounts to at `rate`, which is the number
    /// the quantum is actually chosen for.
    fn frames(&self, quantum: Option<u32>, rate: Option<u32>) -> String {
        let Some(quantum) = quantum else {
            return self.l10n.text("clock-unknown");
        };

        let Some(ms) = latency_ms(quantum, rate) else {
            return self
                .l10n
                .msg("clock-frames", &args([("frames", quantum.to_string())]));
        };

        self.l10n.msg(
            "clock-frames-latency",
            &args([("frames", quantum.to_string()), ("ms", ms)]),
        )
    }

    fn hz(&self, rate: Option<u32>) -> String {
        match rate {
            Some(rate) => self
                .l10n
                .msg("clock-hz", &args([("rate", rate.to_string())])),
            None => self.l10n.text("clock-unknown"),
        }
    }

    /// The window a negotiated quantum is held to, and the ceiling nothing may
    /// pass. Reported as one line because no one of these means much alone.
    fn limits(&self, clock: &GraphClockEvent) -> String {
        let unknown = || self.l10n.text("clock-unknown");

        let (Some(min), Some(max)) = (clock.min_quantum, clock.max_quantum) else {
            return unknown();
        };

        self.l10n.msg(
            "clock-limits-value",
            &args([
                ("min", min.to_string()),
                ("max", max.to_string()),
                (
                    "limit",
                    clock.quantum_limit.map_or_else(unknown, |l| l.to_string()),
                ),
            ]),
        )
    }

    /// What the wanted quantum would mean, said in the units the choice is
    /// actually made in.
    fn wanted_hint(&self, wanted: Option<u32>, rate: Option<u32>) -> String {
        let Some(wanted) = wanted else {
            return self.l10n.text("clock-auto-hint");
        };

        match latency_ms(wanted, rate) {
            Some(ms) => self.l10n.msg(
                "clock-wanted-hint",
                &args([("frames", wanted.to_string()), ("ms", ms)]),
            ),
            None => self.l10n.text("clock-wanted-hint-no-rate"),
        }
    }

    /// One row of the buffer size menu: the size, what it costs in latency, and
    /// a mark if it is the one wanted.
    ///
    /// The latency is the reason a size is picked at all, so it is set beside
    /// each one rather than left to be worked out from the size after the fact.
    fn size_option(
        &self,
        label: String,
        ms: Option<String>,
        active: bool,
        on_pick: Callback<()>,
    ) -> Html {
        let onclick = on_pick.reform(|_: MouseEvent| ());

        html! {
            <button
                type="button"
                class={classes!("clock-option", active.then_some("active"))}
                aria-pressed={active.to_string()}
                {onclick}
            >
                <span class="fill">{label}</span>

                if let Some(ms) = ms {
                    <span class="clock-option-latency">
                        {self.l10n.msg("clock-latency", &args([("ms", ms)]))}
                    </span>
                }
            </button>
        }
    }

    /// A button per choice, with the current one marked. The same shape as the
    /// meter settings, so the two dialogs read alike.
    fn choice(&self, label: String, active: bool, on_pick: Callback<()>) -> Html {
        let onclick = on_pick.reform(|_: MouseEvent| ());

        html! {
            <button
                type="button"
                class={classes!("form-toggle", active.then_some("active"))}
                aria-pressed={active.to_string()}
                {onclick}
            >
                {label}
            </button>
        }
    }
}

/// The latency a quantum amounts to at a rate, to two decimals of a
/// millisecond.
///
/// `None` before the graph has told us its rate, because a quantum without one
/// is a number of frames and not an amount of time.
fn latency_ms(quantum: u32, rate: Option<u32>) -> Option<String> {
    let rate = rate.filter(|&rate| rate != 0)?;
    let ms = f64::from(quantum) * 1000.0 / f64::from(rate);
    Some(format!("{ms:.2}"))
}

#[cfg(test)]
mod tests {
    use super::latency_ms;

    #[test]
    fn a_quantum_is_only_a_time_once_the_rate_is_known() {
        assert_eq!(latency_ms(256, Some(48000)).as_deref(), Some("5.33"));
        assert_eq!(latency_ms(1024, Some(44100)).as_deref(), Some("23.22"));
        assert_eq!(latency_ms(256, None), None);
        assert_eq!(latency_ms(256, Some(0)), None);
    }
}
