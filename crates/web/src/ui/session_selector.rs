//! The session picker in the toolbar: which saved surface this browser is
//! looking through, who else is looking through each of them, and the way in to
//! making, naming and unmaking them.

use api::SessionId;
use yew::prelude::*;

use crate::class;
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::Listener;
use crate::state::{Global, Session};
use crate::ui::{ContextMenu, MenuItem, OpenWindows, WindowKind};

pub(crate) enum Msg {
    Changed,
    SetL10n(Phrases),
    Toggle(bool),
    Join(SessionId),
    Add,
    Added(SessionId),
    Configure(SessionId),
    SetOpenWindows(OpenWindows),
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) current: SessionId,
    pub(crate) ready: bool,
    pub(crate) onselect: Callback<SessionId>,
}

pub(crate) struct SessionSelector {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _sessions: Listener<()>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    open: bool,
    naming: Option<SessionId>,
    anchor: NodeRef,
}

impl Component for SessionSelector {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _sessions = global.on_sessions(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) =
            link_ctx::<Self, Phrases>(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx::<Self, OpenWindows>(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

        Self {
            global,
            _global_handle,
            _sessions,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            open: false,
            naming: None,
            anchor: NodeRef::default(),
        }
    }

    /// A new session is joined before it can be named, and joining puts the
    /// surface back to what a session ships with, which would take the window
    /// opened to name it with everything else. So the aim waits here, for the
    /// join to actually land, rather than being made at the moment the session
    /// comes back.
    fn changed(&mut self, ctx: &Context<Self>, _: &Self::Properties) -> bool {
        if ctx.props().ready
            && self
                .naming
                .take_if(|&mut id| id == ctx.props().current)
                .is_some()
        {
            self.open_windows.edit_session(ctx.props().current);
        }

        true
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::Toggle(open) => {
                self.open = open;
                true
            }
            Msg::Join(session_id) => {
                self.open = false;
                ctx.props().onselect.emit(session_id);
                true
            }
            Msg::Add => {
                self.global.add_session(ctx.link().callback(Msg::Added));
                false
            }
            Msg::Added(session_id) => {
                self.open = false;
                self.naming = Some(session_id);
                ctx.props().onselect.emit(session_id);
                true
            }
            Msg::Configure(session_id) => {
                self.open_windows.edit_session(session_id);

                self.open = false;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let current = ctx.props().current;
        let sessions = self.global.sessions_ordered();
        let presence = self.global.session_presence().borrow();

        let name = |session: &Session| {
            if session.name.is_empty() {
                self.l10n.text("session-unnamed").into()
            } else {
                AttrValue::from(session.name.clone())
            }
        };

        let joined = sessions.iter().find(|s| s.id == current);

        let joined_style = joined.map(|s| s.style).unwrap_or_default().port_style();

        let options = sessions.iter().map(|session| {
            let session_id = session.id;
            let active = session_id == current;

            let onjoin = ctx.link().callback(move |_: MouseEvent| Msg::Join(session_id));
            let onconfigure = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::Configure(session_id));

            html! {
                <menu-identity
                    class={classes!(class::SESSION_OPTION, active.then_some(class::ACTIVE))}
                    key={session_id}
                    style={session.style.port_style()}
                >
                    <MenuItem
                        class={classes!(class::SESSION_ITEM, class::SESSION_JOIN)}
                        lead=true
                        {active}
                        onclick={onjoin}
                    >
                        <span class={classes!(class::SESSION_NAME, class::SESSION_JOIN_NAME)}>{name(session)}</span>
                        {self.people(presence.get(&session_id).copied().unwrap_or(0), false)}
                    </MenuItem>
                    <MenuItem
                        class={classes!(class::SESSION_ITEM, class::SESSION_CONFIGURE)}
                        test="session-configure"
                        title={self.l10n.msg("session-configure-hint", &args([("name", name(session).to_string())]))}
                        onclick={onconfigure}
                    >
                        <icon name={WindowKind::Session.icon()} class={class::MENU_GLYPH} />
                    </MenuItem>
                </menu-identity>
            }
        });

        let here = presence.get(&current).copied().unwrap_or(0);

        html! {
            <>
                <button
                    ref={self.anchor.clone()}
                    class={classes!(class::SESSION_SELECT, class::CLICKABLE)}
                    style={joined_style}
                    title={self.l10n.text("session-select-hint")}
                    data-test="session-select"
                    onclick={ctx.link().callback(|_: MouseEvent| Msg::Toggle(true))}
                >
                    <span class={class::SESSION_NAME}>
                        {joined
                            .map(name)
                            .unwrap_or_else(|| self.l10n.text("session-unnamed").into())}
                    </span>
                    {self.people(here, true)}
                </button>

                if self.open {
                    <ContextMenu
                        icon="rectangle-stack"
                        prompt={self.l10n.text("session-prompt")}
                        class={class::SESSION_MENU}
                        anchor={self.anchor.clone()}
                        on_close={ctx.link().callback(|()| Msg::Toggle(false))}
                    >
                        <menu-group>
                            {for options}
                        </menu-group>

                        <separator />

                        <menu-group>
                            <MenuItem
                                title={self.l10n.text("session-add-hint")}
                                test="session-add"
                                onclick={ctx.link().callback(|_: MouseEvent| Msg::Add)}
                            >
                                <icon name="plus" class={classes!(class::MENU_GLYPH, class::SESSION_ADD_GLYPH)} />
                                <span>{self.l10n.text("session-add")}</span>
                            </MenuItem>
                        </menu-group>
                    </ContextMenu>
                }
            </>
        }
    }
}

impl SessionSelector {
    /// How many clients are in a session, said the same way wherever it is
    /// said: a head and a number, and nothing at all for a session nobody is
    /// in, since an empty one is the ordinary case rather than news.
    ///
    /// Set a little apart from the name so the head and number read as one
    /// count rather than a run of three things, and quiet by opacity rather
    /// than by colour: the hint colour is chosen against the panel, and this
    /// only ever stands on a session's own ground.
    fn people(&self, count: u32, hinted: bool) -> Html {
        if count == 0 {
            return Html::default();
        }

        html! {
            <span
                class={classes!(class::SESSION_PEOPLE, hinted.then_some(class::HINTED))}
                title={self.l10n.msg("session-people", &args([("count", count)]))}
            >
                <icon name="users" class={class::MENU_GLYPH} />
                <span>{count.to_string()}</span>
            </span>
        }
    }
}
