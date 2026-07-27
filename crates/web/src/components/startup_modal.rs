//! The dialog behind the startup indicator: whether livemix starts with the
//! desktop session.
//!
//! The one setting here is not livemix's own. It is a desktop entry which the
//! session's own startup settings can change just as readily, so the dialog is
//! not controlled the way the others are: it sends a request and shows whatever
//! the server reports afterwards, because what was asked for and what is true
//! are not the same thing until the platform has agreed.

use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::Modal;
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::L10n;
use crate::state::GlobalAutostart;
use crate::ui::Help;

pub(crate) enum Msg {
    SetGlobal(Global),
    SetWs(ws::Handle),
    SetL10n(L10n),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    Set(bool),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) on_close: Callback<()>,
}

pub(crate) struct StartupModal {
    global: Global,
    _global_handle: ContextHandle<Global>,
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    request: ws::Request,
}

impl Component for StartupModal {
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
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::OnResponse(response) => {
                if let Err(error) = self.try_update(response) {
                    self.errors.emit(error);
                }

                false
            }
            Msg::Set(enabled) => {
                if self.autostart().enabled == enabled {
                    return false;
                }

                self.request = self
                    .ws
                    .request()
                    .body(api::SetAutostartRequest { enabled })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let autostart = self.autostart();
        let link = ctx.link();

        // A platform livemix cannot install itself into gets an explanation
        // instead of a switch. Showing a dead control would only invite the
        // question this answers.
        let body = if autostart.supported {
            let off = self.choice(
                self.l10n.text("startup-off"),
                !autostart.enabled,
                link.callback(|()| Msg::Set(false)),
            );

            let on = self.choice(
                self.l10n.text("startup-on"),
                autostart.enabled,
                link.callback(|()| Msg::Set(true)),
            );

            html! {
                <div class="form-field">
                    <label class="form-label">
                        {self.l10n.text("startup-enabled")}
                        <Help text={self.l10n.text("startup-enabled-hint")} />
                    </label>
                    <div class="form-toggle-group">
                        {off}
                        {on}
                    </div>
                </div>
            }
        } else {
            html! {
                <div class="banner">{self.l10n.text("startup-unsupported")}</div>
            }
        };

        html! {
            <Modal
                title={self.l10n.text("startup-title")}
                help={self.l10n.text("startup-hint")}
                on_close={ctx.props().on_close.clone()}
            >
                <div class="form">{body}</div>
            </Modal>
        }
    }
}

impl StartupModal {
    fn autostart(&self) -> GlobalAutostart {
        *self.global.autostart().borrow()
    }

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

    fn try_update(&self, response: Result<ws::RawPacket, ws::Error>) -> Result<(), Error> {
        let packet = response.map_err(|error| Error::new(Message::UpdatingConfig, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(Message::UpdatingConfig, error))?;
        Ok(())
    }
}
