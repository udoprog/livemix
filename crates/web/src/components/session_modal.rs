//! The dialog behind a session: what it is called, the colours the picker draws
//! it in, who is in it, and the button that unmakes it.
//!
//! A session is configured exactly as a mixer strip is, by the same keyed
//! values, so this reads like a narrower [`ConfigModal`](super::ConfigModal)
//! rather than like a settings page of its own. It is opened on any session,
//! not only the one this client is in: the picker is where sessions are
//! managed, and you cannot join one to name it if it is somebody else's.

use api::{Color, ConfigField, ConfigValue, SessionId};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::{ColorInput, Modal};
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::state::Global;
use crate::ui::Help;

pub(crate) enum Msg {
    SetGlobal(Global),
    SetWs(ws::Handle),
    SetL10n(L10n),
    OnResponse(Result<ws::RawPacket, ws::Error>),
    /// A keystroke in the name field. Held as a draft until it is committed.
    EditName(String),
    /// Commit whatever the name field holds, on blur or on enter.
    CommitName,
    SetColor(Color),
    SetTextColor(Color),
    /// Arm or disarm the removal confirmation.
    ArmRemove(bool),
    RemoveSession,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) session_id: SessionId,
    pub(crate) on_close: Callback<()>,
}

pub(crate) struct SessionModal {
    global: Global,
    _global_handle: ContextHandle<Global>,
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    request: ws::Request,
    /// The name being typed, held until the server is showing it back. See
    /// [`ConfigModal`](super::ConfigModal): the surface is restated in bulk, so
    /// a field driven straight from the model would be rewritten mid-word.
    name: Option<String>,
    arm_remove: bool,
}

impl Component for SessionModal {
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
            name: None,
            arm_remove: false,
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // Nothing typed against one session carries over to another.
        if ctx.props().session_id != old.session_id {
            self.name = None;
            self.arm_remove = false;
        }

        true
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetGlobal(global) => {
                self.global = global;

                // Let go of the typed name once the server is showing it.
                if self.name.is_some() && self.name == self.name_of(ctx) {
                    self.name = None;
                }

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
            Msg::EditName(name) => {
                self.name = Some(name);
                // Uncontrolled while it is being typed in; redrawing it would
                // only move the caret.
                false
            }
            Msg::CommitName => {
                if let Some(name) = self.name.clone() {
                    self.set_config(ctx, ConfigField::Name, name);
                }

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
            Msg::RemoveSession => {
                let session_id = ctx.props().session_id;
                self.arm_remove = false;

                self.request = self
                    .ws
                    .request()
                    .body(api::RemoveSessionRequest { session_id })
                    .on_raw_packet(ctx.link().callback(Msg::OnResponse))
                    .send();

                // Whoever is in it, including possibly us, is moved to the
                // default session by the server, so there is nothing to do here
                // but get out of the way.
                ctx.props().on_close.emit(());
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let session_id = ctx.props().session_id;
        let sessions = self.global.sessions().borrow();

        let Some(session) = sessions.get(&session_id) else {
            return Html::default();
        };

        let name = self.name.clone().unwrap_or_else(|| session.name.clone());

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

        let count = self
            .global
            .session_presence()
            .borrow()
            .get(&session_id)
            .copied()
            .unwrap_or(0);

        html! {
            <Modal
                title={self.l10n.text("session-title")}
                help={self.l10n.text("session-hint")}
                on_close={ctx.props().on_close.clone()}
            >
                <div class="form">
                    {self.remove_field(ctx, session_id)}

                    <div class="form-field">
                        <label class="form-label">{self.l10n.text("config-name")}</label>
                        <input
                            class="input-text"
                            type="text"
                            value={name}
                            data-test="session-name"
                            {oninput}
                            {onblur}
                            {onkeydown} />
                    </div>

                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("config-colour")}
                            <Help text={self.l10n.text("session-colour-hint")} />
                        </label>
                        <ColorInput
                            value={session.style.color}
                            onchange={ctx.link().callback(Msg::SetColor)}
                            title={self.l10n.text("session-colour-title")} />
                    </div>

                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("config-text-colour")}
                            <Help text={self.l10n.text("session-text-colour-hint")} />
                        </label>
                        <ColorInput
                            value={session.style.text_color}
                            onchange={ctx.link().callback(Msg::SetTextColor)}
                            title={self.l10n.text("session-text-colour-title")} />
                    </div>

                    // Who else is in here. A session is the one thing in livemix
                    // that other people can be inside of, so the dialog that
                    // configures one says how many are.
                    <div class="form-field">
                        <label class="form-label">
                            {self.l10n.text("session-people-label")}
                            <Help text={self.l10n.text("session-people-hint")} />
                        </label>
                        <span class="form-hint session-people">
                            <span class="icon users" />
                            <span>{self.l10n.msg("session-people", &args([("count", count)]))}</span>
                        </span>
                    </div>
                </div>
            </Modal>
        }
    }
}

impl SessionModal {
    /// The name the model currently holds for the session being configured.
    fn name_of(&self, ctx: &Context<Self>) -> Option<String> {
        self.global
            .sessions()
            .borrow()
            .get(&ctx.props().session_id)
            .map(|s| s.name.clone())
    }

    /// The button that unmakes a session, and the confirmation it arms.
    ///
    /// The default session has none: it is where clients go when the session
    /// they were in disappears, so something has to be left standing.
    fn remove_field(&self, ctx: &Context<Self>, session_id: SessionId) -> Html {
        if session_id.is_default() {
            return Html::default();
        }

        let cascade = self.l10n.text("session-remove-cascade");

        let armed_cascade = self.arm_remove.then(|| {
            html! {
                <span class="form-hint">{cascade.clone()}</span>
            }
        });

        let remove = if self.arm_remove {
            let onconfirm = ctx.link().callback(|_: MouseEvent| Msg::RemoveSession);
            let oncancel = ctx.link().callback(|_: MouseEvent| Msg::ArmRemove(false));

            html! {
                <>
                    <span class="btn btn-input disabled">
                        {self.l10n.text("config-remove-armed")}
                    </span>
                    <span
                        class="btn btn-danger"
                        onclick={onconfirm}
                        title={self.l10n.text("confirm")}
                    >
                        <span class="icon trash" />
                    </span>
                    <span
                        class="btn btn-primary"
                        onclick={oncancel}
                        title={self.l10n.text("cancel")}
                    >
                        <span class="icon x-mark" />
                    </span>
                </>
            }
        } else {
            let onremove = ctx.link().callback(|_: MouseEvent| Msg::ArmRemove(true));

            html! {
                <span
                    class="btn"
                    onclick={onremove}
                    title={self.l10n.text("session-remove-hint")}
                    data-test="session-remove"
                >
                    <span class="icon trash" />
                    <span>{self.l10n.text("config-remove")}</span>
                </span>
            }
        };

        html! {
            <div class="form-field">
                <label class="form-label">
                    {self.l10n.text("session-remove-heading")}
                    <Help text={cascade} />
                </label>
                <div class="btn-group">{remove}</div>
                {armed_cascade}
            </div>
        }
    }

    /// Store one configuration value against the session. Each key travels on
    /// its own, so changing a colour says only that the colour changed.
    fn set_config(&mut self, ctx: &Context<Self>, field: ConfigField, value: String) {
        self.request = self
            .ws
            .request()
            .body(api::SetSessionConfigRequest {
                session_id: ctx.props().session_id,
                key: field.key(),
                value: ConfigValue::Text(value),
            })
            .on_raw_packet(ctx.link().callback(Msg::OnResponse))
            .send();
    }

    fn try_update(&self, response: Result<ws::RawPacket, ws::Error>) -> Result<(), Error> {
        let packet = response.map_err(|error| Error::new(Message::UpdatingSession, error))?;
        let api::Empty = packet
            .decode()
            .map_err(|error| Error::new(Message::UpdatingSession, error))?;
        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(())
    }
}
