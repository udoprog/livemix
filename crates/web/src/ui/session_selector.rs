//! The session picker in the toolbar: which saved surface this browser is
//! looking through, who else is looking through each of them, and the way in to
//! making, naming and unmaking them.
//!
//! Joining is not this component's to do. The session a browser is in is
//! remembered by the browser and confirmed by the server, so the choice is
//! handed up and comes back as a property, which is what keeps the button
//! showing where you actually are rather than where you last clicked.

use api::SessionId;
use yew::prelude::*;

use crate::l10n::{L10n, args};
use crate::state::Listener;
use crate::state::{Global, Session};
use crate::ui::{ContextMenu, OpenWindows, WindowKind};

pub(crate) enum Msg {
    /// Something this component reads moved.
    Changed,
    SetL10n(L10n),
    /// Open or close the dropdown.
    Toggle(bool),
    /// Join a session, which closes the dropdown behind it.
    Join(SessionId),
    /// Make a session. What comes back is joined and opened for naming.
    Add,
    /// A session was made, and is the one now being joined and named.
    Added(SessionId),
    /// Aim the session window at a session and show it.
    Configure(SessionId),
    SetOpenWindows(OpenWindows),
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The session this client is in, as the server last confirmed it.
    pub(crate) current: SessionId,
    /// Whether the surface is up and able to be asked for a window.
    ///
    /// Here for one reason, and it is a timing one; see [`SessionSelector::
    /// changed`]. Joining a session takes the workspace down until the new one
    /// has been stated, and a window asked for while it is down is asked of
    /// nothing.
    pub(crate) ready: bool,
    pub(crate) onselect: Callback<SessionId>,
}

pub(crate) struct SessionSelector {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a
    /// listener is how you stop watching.
    _sessions: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Where the session window is asked for. Which session it is naming is the
    /// *window's* to remember, not this picker's: it is stored in the layout, so
    /// it survives a reload, and it can be aimed from anywhere.
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    open: bool,
    /// A session just made here, waiting for the join to land before it is
    /// named. See [`Self::changed`].
    naming: Option<SessionId>,
    anchor: NodeRef,
}

impl Component for SessionSelector {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect("missing global");

        let _sessions = global.on_sessions(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context::<L10n>(ctx.link().callback(Msg::SetL10n))
            .expect("missing l10n");

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context::<OpenWindows>(ctx.link().callback(Msg::SetOpenWindows))
            .expect("missing open windows");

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
    ///
    /// It waits for the surface to be **ready**, and not merely for the session
    /// to have moved, because those are not the same moment: a join takes the
    /// workspace down (`App::ready`) until the new session has been stated, and
    /// the window manager that comes back publishes what *it* holds over
    /// whatever was asked for while it was away. A window asked for in that gap
    /// is therefore asked of nothing — which is what left a new session
    /// joined, named `session1`, and never opened to be named.
    ///
    /// Waiting cannot fire twice or fire for the wrong session: the aim is taken
    /// only when the session it names is the one now current, and taking it is
    /// what clears it.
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
                // A new session is empty and unnamed, so joining it and opening
                // it for naming is the whole of what asking for one meant. The
                // naming half waits for the join; see `changed`.
                self.open = false;
                self.naming = Some(session_id);
                ctx.props().onselect.emit(session_id);
                true
            }
            Msg::Configure(session_id) => {
                self.open_windows.edit_session(session_id);

                // The window is what is being looked at now, so the dropdown it
                // was asked from gets out of the way.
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
                self.l10n.text("session-unnamed")
            } else {
                AttrValue::from(session.name.clone())
            }
        };

        let joined = sessions.iter().find(|s| s.id == current);

        // A session this client has not been told about yet is drawn in no
        // colour at all rather than in the last one's.
        let joined_style = joined.map(|s| s.style).unwrap_or_default().port_style();

        let options = sessions.iter().map(|session| {
            let session_id = session.id;
            let active = session_id == current;

            let onjoin = ctx.link().callback(move |_: MouseEvent| Msg::Join(session_id));
            let onconfigure = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::Configure(session_id));

            html! {
                <div class="session-option" key={session_id}>
                    <button
                        class={classes!("menu-option", "session-join", active.then_some("active"))}
                        style={session.style.port_style()}
                        onclick={onjoin}
                    >
                        <span class="session-swatch" />
                        <span class="session-name">{name(session)}</span>
                        {self.people(presence.get(&session_id).copied().unwrap_or(0))}
                    </button>
                    // The window's own icon, not a cog: what you press and what
                    // appears wear the same picture.
                    <button
                        class="menu-option session-configure"
                        data-test="session-configure"
                        title={self.l10n.msg("session-configure-hint", &args([("name", name(session).to_string())]))}
                        onclick={onconfigure}
                    >
                        <span class={classes!("icon", WindowKind::Session.icon())} />
                    </button>
                </div>
            }
        });

        // The count beside the button is of the session being looked through,
        // which is the one thing about the others worth knowing without opening
        // anything: whether you are alone in here.
        let here = presence.get(&current).copied().unwrap_or(0);

        html! {
            <>
                <button
                    ref={self.anchor.clone()}
                    class="session-select clickable"
                    style={joined_style}
                    title={self.l10n.text("session-select-hint")}
                    data-test="session-select"
                    onclick={ctx.link().callback(|_: MouseEvent| Msg::Toggle(true))}
                >
                    <span class="icon rectangle-stack" />
                    <span class="session-name">
                        {joined
                            .map(name)
                            .unwrap_or_else(|| self.l10n.text("session-unnamed"))}
                    </span>
                    {self.people(here)}
                </button>

                if self.open {
                    <ContextMenu
                        icon="rectangle-stack"
                        prompt={self.l10n.text("session-prompt")}
                        class="session-menu"
                        anchor={self.anchor.clone()}
                        on_close={ctx.link().callback(|()| Msg::Toggle(false))}
                    >
                        <div class="menu-list">
                            {for options}
                        </div>

                        <button
                            class="btn btn-primary"
                            title={self.l10n.text("session-add-hint")}
                            data-test="session-add"
                            onclick={ctx.link().callback(|_: MouseEvent| Msg::Add)}
                        >
                            <span class="icon plus" />
                            <span>{self.l10n.text("session-add")}</span>
                        </button>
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
    fn people(&self, count: u32) -> Html {
        if count == 0 {
            return Html::default();
        }

        html! {
            <span
                class="session-people"
                title={self.l10n.msg("session-people", &args([("count", count)]))}
            >
                <span class="icon users" />
                <span>{count.to_string()}</span>
            </span>
        }
    }
}
