//! The window behind a session: what it is called, the colours the picker draws
//! it in, who is in it, and the button that unmakes it.
//!
//! A session is configured exactly as a mixer strip is, by the same keyed
//! values, so this reads like a narrower [`Config`](super::Config) rather than
//! like a settings page of its own; and like that window, there is one of it
//! and it is *aimed*: which session it is naming arrives as a property from the
//! press that opened it. It is opened on any session, not only the one this
//! client is in: the picker is where sessions are managed, and you cannot join
//! one to name it if it is somebody else's.

use api::{Color, ConfigField, SessionId};
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::components::{ColorInput, Confirm, Note, TextInput};
use crate::l10n::{L10n, args};
use crate::state::Global;
use crate::state::Listener;
use crate::ui::{Help, OpenWindows, WindowKind};

pub(crate) enum Msg {
    /// Something this component reads moved.
    Changed,
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    /// A keystroke in the name field. Held as a draft until it is committed.
    EditName(String),
    /// Commit whatever the name field holds, on blur or on enter.
    CommitName,
    /// Give the name up, so the session is called whatever an unnamed one is
    /// called.
    ResetName,
    SetColor(Color),
    SetTextColor(Color),
    /// Arm or disarm the removal confirmation.
    ArmRemove(bool),
    RemoveSession,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) session_id: SessionId,
}

pub(crate) struct SessionConfig {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// Held so that removing a session can put this window away, which is the
    /// one thing here that is about the window rather than about the session.
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// What this component watches. Held because dropping a
    /// listener is how you stop watching.
    _sessions: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// The name being typed, held until the server is showing it back. See
    /// [`Config`](super::Config): the surface is restated in bulk, so a field
    /// driven straight from the model would be rewritten mid-word.
    name: Option<String>,
    arm_remove: bool,
    /// The button the confirmation hangs off, measured to place the menu.
    remove_anchor: NodeRef,
}

impl Component for SessionConfig {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _sessions = global.on_sessions(ctx.link().callback(|()| Msg::Changed));

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        Self {
            global,
            _global_handle,
            open_windows,
            _open_windows_handle,
            _sessions,
            l10n,
            _l10n_handle,
            name: None,
            arm_remove: false,
            remove_anchor: NodeRef::default(),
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
            Msg::Changed => {
                // Let go of the typed name once the server is showing it.
                if self.name.is_some() && self.name == self.name_of(ctx) {
                    self.name = None;
                }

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
            Msg::ResetName => {
                // Redrawn, where a keystroke is not: nothing is typing into the
                // field, and it has to show the name going out of it.
                self.name = Some(String::new());
                self.set_config(ctx, ConfigField::Name, String::new());
                true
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

                self.global.remove_session(session_id);

                // Deleting from here is done with the window, exactly as it is
                // in the edit window: what it would otherwise leave behind is an
                // empty panel saying to press a cog. Whoever is in the session,
                // possibly including us, is moved to the default one by the
                // server, so there is nothing else to do here.
                self.open_windows.close(WindowKind::Session);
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

        let oninput = ctx.link().callback(Msg::EditName);
        let onblur = ctx.link().callback(|()| Msg::CommitName);
        let onreset = ctx.link().callback(|()| Msg::ResetName);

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
            <div class="form">
                // What holds for a session as a whole rather than for any one
                // field. Inside the form and spanning it, where every other
                // form-wide note in the application sits: the titlebar the
                // dialog's title became has nowhere to hang one.
                <Note
                    text={self.l10n.text("session-hint")}
                    detail={self.l10n.text("session-hint-detail")}
                />

                {self.remove_field(ctx, session_id)}

                <div class="form-field">
                    <label class="form-label">{self.l10n.text("config-name")}</label>
                    // A session nobody has named is called *Unnamed* wherever it
                    // is picked from, so the field says so as a placeholder and
                    // the button beside it is the way back to it.
                    <TextInput
                        test="session-name"
                        placeholder={self.l10n.text("session-unnamed")}
                        value={name}
                        reset_title={self.l10n.text("session-name-reset")}
                        {onreset}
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
                // that other people can be inside of, so the window that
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
        }
    }
}

impl SessionConfig {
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
    ///
    /// **The question is a [`Confirm`] against the button**, as it is for every
    /// other removal. It used to be a row of three buttons that grew in place —
    /// the word *Remove?*, a tick and a cross — so confirming a removal looked
    /// like a different gesture depending on what was being removed, and what it
    /// cost arrived as a line of hint text under the form rather than beside the
    /// press.
    fn remove_field(&self, ctx: &Context<Self>, session_id: SessionId) -> Html {
        if session_id.is_default() {
            return Html::default();
        }

        let cascade = self.l10n.text("session-remove-cascade");

        let confirm = self.arm_remove.then(|| {
            html! {
                <Confirm
                    prompt={self.l10n.text("session-remove-prompt")}
                    cost={cascade.clone()}
                    action={self.l10n.text("config-remove")}
                    anchor={self.remove_anchor.clone()}
                    onconfirm={ctx.link().callback(|()| Msg::RemoveSession)}
                    oncancel={ctx.link().callback(|()| Msg::ArmRemove(false))}
                    test="session-remove-confirm"
                />
            }
        });

        html! {
            <div class="form-field">
                <label class="form-label">
                    {self.l10n.text("session-remove-heading")}
                    <Help text={cascade} />
                </label>
                <div class="segmented">
                    <button
                        ref={self.remove_anchor.clone()}
                        type="button"
                        class={classes!("btn", self.arm_remove.then_some("active"))}
                        onclick={ctx.link().callback(|_: MouseEvent| Msg::ArmRemove(true))}
                        title={self.l10n.text("session-remove-hint")}
                        data-test="session-remove"
                    >
                        <span class="icon trash" />
                        <span>{self.l10n.text("config-remove")}</span>
                    </button>
                </div>
                {confirm}
            </div>
        }
    }

    /// Store one configuration value against the session. Each key travels on
    /// its own, so changing a colour says only that the colour changed.
    fn set_config(&mut self, ctx: &Context<Self>, field: ConfigField, value: String) {
        self.global.set_session_config(
            ctx.props().session_id,
            field.key(),
            api::Value::from(value),
        );
    }
}
