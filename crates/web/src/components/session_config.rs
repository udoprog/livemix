//! The window behind a session: what it is called, the colours the picker draws
//! it in, who is in it, and the button that unmakes it.

use api::{ConfigField, RawTarget, SessionId, Style};

use yew::prelude::*;

use crate::components::{
    BarHost, ColorSelect, Confirm, Note, RelatedItem, RelatedToolbar, TextInput, form,
};
use crate::ctx::link_ctx;
use crate::l10n::{L10n, args};
use crate::state::Global;
use crate::state::Listener;
use crate::ui::{ContextMenu, MenuRow, OpenWindows, WindowKind};

pub(crate) enum Msg {
    Changed,
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    EditName(String),
    CommitName,
    ResetName,
    SetStyle(Style),
    ArmRemove(bool),
    RemoveSession,
    FileMenu(bool),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) session_id: SessionId,
    /// The session this client has joined. `RawTarget::Session` resolves
    /// server-side against whichever session that is, not against
    /// `session_id`, so the raw square is only offered when the two agree.
    pub(crate) current_session: SessionId,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct SessionConfig {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    _sessions: Listener<()>,
    l10n: L10n,
    _l10n_handle: Option<ContextHandle<L10n>>,
    name: Option<String>,
    arm_remove: bool,
    file_menu: bool,
    file_anchor: NodeRef,
}

impl Component for SessionConfig {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _sessions = global.on_sessions(ctx.link().callback(|()| Msg::Changed));

        let (open_windows, _open_windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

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
            file_menu: false,
            file_anchor: NodeRef::default(),
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if ctx.props().session_id != old.session_id {
            self.name = None;
            self.arm_remove = false;
            self.file_menu = false;
        }

        true
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Changed => {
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
                false
            }
            Msg::CommitName => {
                if let Some(name) = self.name.clone() {
                    self.set_config(ctx, ConfigField::Name, name);
                }

                false
            }
            Msg::ResetName => {
                self.name = Some(String::new());
                self.set_config(ctx, ConfigField::Name, String::new());
                true
            }
            Msg::SetStyle(style) => {
                self.set_config(ctx, ConfigField::Color, style.color.to_string());
                self.set_config(ctx, ConfigField::TextColor, style.text_color.to_string());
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

                self.open_windows.close(WindowKind::Session);
                false
            }
            Msg::FileMenu(open) => {
                self.file_menu = open;
                true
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

        let mut items = Vec::from_iter(self.file_item(ctx));
        items.extend(self.related(ctx));

        html! {
            <div class="form">
                <RelatedToolbar
                    label={self.l10n.text("config-related-label")}
                    host={ctx.props().menus.clone()}
                    items={items}
                />

                {self.file_menu(ctx)}
                {self.remove_confirm(ctx)}

                <Note
                    text={self.l10n.text("session-hint")}
                    detail={self.l10n.text("session-hint-detail")}
                />

                {form::unmarked(
                    &self.l10n,
                    "config-name",
                    html! {
                        <TextInput
                            test="session-name"
                            placeholder={self.l10n.text("session-unnamed")}
                            value={name}
                            reset_title={self.l10n.text("session-name-reset")}
                            {onreset}
                            {oninput}
                            {onblur}
                            {onkeydown} />
                    },
                )}

                {form::setting(
                    &self.l10n,
                    "config-colour",
                    "session-colour-hint",
                    html! {
                        <ColorSelect
                            style={session.style}
                            onchange={ctx.link().callback(Msg::SetStyle)}
                            title={self.l10n.text("session-colour-title")} />
                    },
                    None,
                )}

                {form::setting(
                    &self.l10n,
                    "session-people-label",
                    "session-people-hint",
                    html! {
                        <span class="form-hint session-people">
                            <icon name="users" />
                            <span>{self.l10n.msg("session-people", &args([("count", count)]))}</span>
                        </span>
                    },
                    None,
                )}
            </div>
        }
    }
}

impl SessionConfig {
    /// The one destination a session offers: what is actually stored against
    /// it. Kept as a single-square toolbar, matching the run [`Config`] draws
    /// for every other target, rather than a bare button standing alone.
    ///
    /// `RawTarget::Session` is a unit variant resolved against the client's
    /// own joined session, not against whichever session this window
    /// happens to be showing -- so the square is withheld unless the two are
    /// the same session, or it would open a different session's settings
    /// than the one on screen.
    fn related(&self, ctx: &Context<Self>) -> Vec<RelatedItem> {
        if ctx.props().session_id != ctx.props().current_session {
            return Vec::new();
        }

        let open_windows = self.open_windows.clone();
        let window = WindowKind::Raw(RawTarget::Session);

        vec![RelatedItem {
            test: "session-related-raw",
            icon: window.icon(),
            tooltip: self.l10n.text("window-raw-open"),
            onpress: Callback::from(move |_: MouseEvent| open_windows.show(window)),
            ..Default::default()
        }]
    }

    /// The name the model currently holds for the session being configured.
    fn name_of(&self, ctx: &Context<Self>) -> Option<String> {
        self.global
            .sessions()
            .borrow()
            .get(&ctx.props().session_id)
            .map(|s| s.name.clone())
    }

    /// **Whether this session can be unmade at all.** The default session is
    /// what every browser falls back to, so there is nothing to move its
    /// people to and the command is withheld rather than offered dimmed.
    fn removable(&self, ctx: &Context<Self>) -> bool {
        !ctx.props().session_id.is_default()
    }

    /// **The one word this window's own command stands under**, in the band
    /// its chrome leaves above the page.
    ///
    /// Unmaking the session used to be a form field near the top of the body,
    /// above the name and the colour it was nothing like: those describe the
    /// session, and this ends it. Withheld entirely where the session cannot
    /// be unmade, which is the same absence the field had.
    fn file_item(&self, ctx: &Context<Self>) -> Option<RelatedItem> {
        if !self.removable(ctx) {
            return None;
        }

        Some(RelatedItem {
            test: "session-file",
            icon: "document",
            tooltip: self.l10n.text("session-file-hint"),
            label: Some(self.l10n.text("session-file")),
            opens: true,
            node_ref: self.file_anchor.clone(),
            onpress: ctx.link().callback(|_: MouseEvent| Msg::FileMenu(true)),
            ..Default::default()
        })
    }

    /// The command that unmakes the session, under the word the other windows
    /// keep theirs under.
    fn file_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.file_menu || !self.removable(ctx) {
            return Html::default();
        }

        let link = ctx.link();

        html! {
            <ContextMenu
                icon="document"
                prompt={self.l10n.text("session-file")}
                anchor={self.file_anchor.clone()}
                on_close={link.callback(|()| Msg::FileMenu(false))}
            >
                <menu-group>
                    {MenuRow::new(
                        "session-remove",
                        "trash",
                        self.l10n.text("session-remove-hint"),
                        self.l10n.text("config-remove"),
                        link.batch_callback(|_: MouseEvent| {
                            vec![Msg::FileMenu(false), Msg::ArmRemove(true)]
                        }),
                    ).danger().render()}
                </menu-group>
            </ContextMenu>
        }
    }

    /// The question the remove row arms, hung from the File button rather than
    /// from the row that armed it: the row goes away with the menu, and a
    /// prompt anchored to it would be left pointing at nothing.
    ///
    /// Gated on the session still being one that can be unmade, not only on
    /// the arming, so that an armed question cannot outlive the thing it is
    /// asking about.
    fn remove_confirm(&self, ctx: &Context<Self>) -> Html {
        if !self.arm_remove || !self.removable(ctx) {
            return Html::default();
        }

        html! {
            <Confirm
                prompt={self.l10n.text("session-remove-prompt")}
                cost={self.l10n.text("session-remove-cascade")}
                action={self.l10n.text("config-remove")}
                anchor={self.file_anchor.clone()}
                onconfirm={ctx.link().callback(|()| Msg::RemoveSession)}
                oncancel={ctx.link().callback(|()| Msg::ArmRemove(false))}
                test="session-remove-confirm"
            />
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
