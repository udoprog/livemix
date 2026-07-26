//! The dialog behind the mixer's meter settings.
//!
//! Meter ballistics are global (see [`MeterConfig`]), so unlike the per-strip
//! configuration dialog this one edits a single stored value and every meter on
//! screen follows it at once.

use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::components::Modal;
use crate::components::ballistics::{Attack, PeakHold, Release};
use crate::components::meter::MeterConfig;
use crate::error::{Error, ErrorSink, Message};

pub(crate) enum Msg {
    SetWs(ws::Handle),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    SetAttack(Attack),
    SetRelease(Release),
    SetPeak(PeakHold),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// The settings as they currently stand. The dialog is controlled: it sends
    /// a change and redraws when it comes back, so what is shown is always what
    /// is stored.
    pub(crate) config: MeterConfig,
    pub(crate) on_close: Callback<()>,
}

pub(crate) struct MeterConfigModal {
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    request: ws::Request,
}

impl Component for MeterConfigModal {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (ws, _ws_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetWs))
            .expect_throw("missing ws");

        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect_throw("missing error sink");

        Self {
            ws,
            _ws_handle,
            errors,
            _errors_handle,
            request: ws::Request::default(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let config = ctx.props().config;

        let next = match msg {
            Msg::SetWs(ws) => {
                self.ws = ws;
                return true;
            }
            Msg::OnResponse(response) => {
                if let Err(error) = self.try_update(response) {
                    self.errors.emit(error);
                }

                return false;
            }
            Msg::SetAttack(attack) => MeterConfig { attack, ..config },
            Msg::SetRelease(release) => MeterConfig { release, ..config },
            Msg::SetPeak(peak) => MeterConfig { peak, ..config },
        };

        if next == config {
            return false;
        }

        // A payload that will not serialize is a bug rather than a user error,
        // and sending nothing is better than sending something unreadable back
        // to every client.
        let Ok(payload) = next.encode() else {
            return false;
        };

        self.request = self
            .ws
            .request()
            .body(api::SetConfigRequest {
                key: MeterConfig::KEY.to_owned(),
                payload,
            })
            .on_raw_packet(ctx.link().callback(Msg::OnResponse))
            .send();

        false
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().config;

        let attack = options(
            Attack::ALL,
            config.attack,
            Attack::label,
            ctx.link().callback(Msg::SetAttack),
        );

        let release = options(
            Release::ALL,
            config.release,
            Release::label,
            ctx.link().callback(Msg::SetRelease),
        );

        let peak = options(
            PeakHold::ALL,
            config.peak,
            PeakHold::label,
            ctx.link().callback(Msg::SetPeak),
        );

        html! {
            <Modal title="Meters" on_close={ctx.props().on_close.clone()}>
                <div class="config-form">
                    <div class="config-field">
                        <label class="config-label">{"Attack"}</label>
                        {attack}
                        <span class="config-hint">
                            {"How quickly a meter rises to a louder signal. Fast shows the peak as \
                              it arrives; slower averages transients away."}
                        </span>
                    </div>

                    <div class="config-field">
                        <label class="config-label">{"Release"}</label>
                        {release}
                        <span class="config-hint">
                            {"How long a meter takes to fall the length of its scale once the \
                              signal drops."}
                        </span>
                    </div>

                    <div class="config-field">
                        <label class="config-label">{"Peak hold"}</label>
                        {peak}
                        <span class="config-hint">
                            {"How long the peak marker stays at the loudest level seen before it \
                              falls back to the bar."}
                        </span>
                    </div>

                    <span class="config-hint">
                        {"These settings apply to every meter in the mixer, so meters can be read \
                          against each other."}
                    </span>
                </div>
            </Modal>
        }
    }
}

impl MeterConfigModal {
    fn try_update(&self, response: Result<ws::RawPacket, ws::Error>) -> Result<(), Error> {
        let packet = response.map_err(|error| Error::new(Message::UpdatingConfig, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(Message::UpdatingConfig, error))?;
        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(())
    }
}

/// A button per choice, with the current one marked. The same shape as the
/// insertion toggles on the per-strip dialog, so the two dialogs read alike.
fn options<T, const N: usize>(
    all: [T; N],
    current: T,
    label: fn(T) -> &'static str,
    on_change: Callback<T>,
) -> Html
where
    T: Copy + PartialEq + 'static,
{
    let button = move |value: T| {
        let active = value == current;
        let onclick = on_change.reform(move |_: MouseEvent| value);

        html! {
            <button
                type="button"
                class={classes!("config-toggle", active.then_some("active"))}
                aria-pressed={active.to_string()}
                {onclick}
            >
                {label(value)}
            </button>
        }
    };

    html! {
        <div class="config-toggle-group">
            { for all.into_iter().map(button) }
        </div>
    }
}
