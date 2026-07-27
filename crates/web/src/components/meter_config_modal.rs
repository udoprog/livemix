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
use crate::l10n::L10n;
use crate::ui::Help;

pub(crate) enum Msg {
    SetWs(ws::Handle),
    SetL10n(L10n),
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
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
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

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect_throw("missing error sink");

        Self {
            ws,
            _ws_handle,
            l10n,
            _l10n_handle,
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
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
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
                scope: MeterConfig::SCOPE,
            })
            .on_raw_packet(ctx.link().callback(Msg::OnResponse))
            .send();

        false
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let config = ctx.props().config;

        let attack = options(
            &self.l10n,
            Attack::ALL,
            config.attack,
            Attack::label,
            ctx.link().callback(Msg::SetAttack),
        );

        let release = options(
            &self.l10n,
            Release::ALL,
            config.release,
            Release::label,
            ctx.link().callback(Msg::SetRelease),
        );

        let peak = options(
            &self.l10n,
            PeakHold::ALL,
            config.peak,
            PeakHold::label,
            ctx.link().callback(Msg::SetPeak),
        );

        html! {
            <Modal
                title={self.l10n.text("meters-title")}
                help={self.l10n.text("meters-global-hint")}
                on_close={ctx.props().on_close.clone()}
            >
                <div class="form">
                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("meters-attack")}
                            <Help text={self.l10n.text("meters-attack-hint")} />
                        </label>
                        {attack}
                    </div>

                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("meters-release")}
                            <Help text={self.l10n.text("meters-release-hint")} />
                        </label>
                        {release}
                    </div>

                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("meters-peak")}
                            <Help text={self.l10n.text("meters-peak-hint")} />
                        </label>
                        {peak}
                    </div>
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
    l10n: &L10n,
    all: [T; N],
    current: T,
    label: fn(T) -> &'static str,
    on_change: Callback<T>,
) -> Html
where
    T: Copy + PartialEq + 'static,
{
    let button = |value: T| {
        let active = value == current;
        let onclick = on_change.reform(move |_: MouseEvent| value);

        html! {
            <button
                type="button"
                class={classes!("form-toggle", active.then_some("active"))}
                aria-pressed={active.to_string()}
                {onclick}
            >
                {l10n.text(label(value))}
            </button>
        }
    };

    html! {
        <div class="form-toggle-group">
            { for all.into_iter().map(button) }
        </div>
    }
}
