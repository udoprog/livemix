//! The session picker in the toolbar: which saved surface this browser is
//! looking through, who else is looking through each of them, and the way in to
//! making, naming and unmaking them.
//!
//! Joining is not this component's to do. The session a browser is in is
//! remembered by the browser and confirmed by the server, so the choice is
//! handed up and comes back as a property, which is what keeps the button
//! showing where you actually are rather than where you last clicked.

use api::SessionId;
use musli_web::web03::prelude::*;
use yew::prelude::*;

use crate::components::SessionModal;
use crate::error::{Error, ErrorSink, Message};
use crate::l10n::{L10n, args};
use crate::state::{Global, Session};
use crate::ui::ContextMenu;

pub(crate) enum Msg {
    SetWs(ws::Handle),
    SetGlobal(Global),
    SetL10n(L10n),
    /// Open or close the dropdown.
    Toggle(bool),
    /// Join a session, which closes the dropdown behind it.
    Join(SessionId),
    /// Make a session. What comes back is joined and opened for naming.
    Add,
    AddResponse(Result<ws::RawPacket, ws::Error>),
    /// Open the settings dialog on a session, or close it.
    Configure(Option<SessionId>),
}

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    /// The session this client is in, as the server last confirmed it.
    pub(crate) current: SessionId,
    pub(crate) onselect: Callback<SessionId>,
}

pub(crate) struct SessionSelector {
    ws: ws::Handle,
    _ws_handle: ContextHandle<ws::Handle>,
    global: Global,
    _global_handle: ContextHandle<Global>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    request: ws::Request,
    open: bool,
    /// Which session the settings dialog is open on. Not necessarily the one
    /// this client is in: every session is editable from the picker.
    configuring: Option<SessionId>,
    anchor: NodeRef,
}

impl Component for SessionSelector {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (ws, _ws_handle) = ctx
            .link()
            .context::<ws::Handle>(ctx.link().callback(Msg::SetWs))
            .expect("missing websocket handle");

        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(ctx.link().callback(Msg::SetGlobal))
            .expect("missing global");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context::<L10n>(ctx.link().callback(Msg::SetL10n))
            .expect("missing l10n");

        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect("missing error sink");

        Self {
            ws,
            _ws_handle,
            global,
            _global_handle,
            l10n,
            _l10n_handle,
            errors,
            _errors_handle,
            request: ws::Request::default(),
            open: false,
            configuring: None,
            anchor: NodeRef::default(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetWs(ws) => {
                self.ws = ws;
                true
            }
            Msg::SetGlobal(global) => {
                self.global = global;

                // A session removed by someone else takes its dialog with it.
                if let Some(session_id) = self.configuring
                    && !self.global.sessions().borrow().contains_key(&session_id)
                {
                    self.configuring = None;
                }

                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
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
                self.request = self
                    .ws
                    .request()
                    .body(api::AddSessionRequest)
                    .on_raw_packet(ctx.link().callback(Msg::AddResponse))
                    .send();

                false
            }
            Msg::AddResponse(response) => {
                let session_id = match self.try_add(response) {
                    Ok(session_id) => session_id,
                    Err(error) => {
                        self.errors.emit(error);
                        return false;
                    }
                };

                // A new session is empty and unnamed, so joining it and opening
                // it for naming is the whole of what asking for one meant.
                self.open = false;
                self.configuring = Some(session_id);
                ctx.props().onselect.emit(session_id);
                true
            }
            Msg::Configure(session_id) => {
                self.configuring = session_id;

                // The dialog is what is being looked at now, so the dropdown it
                // was opened from gets out of the way.
                if session_id.is_some() {
                    self.open = false;
                }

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
                session.name.clone()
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
                .callback(move |_: MouseEvent| Msg::Configure(Some(session_id)));

            html! {
                <div class="session-option" key={session_id}>
                    <button
                        class={classes!("session-join", active.then_some("active"))}
                        style={session.style.port_style()}
                        onclick={onjoin}
                    >
                        <span class="session-swatch" />
                        <span class="session-name">{name(session)}</span>
                        {self.people(presence.get(&session_id).copied().unwrap_or(0))}
                    </button>
                    <button
                        class="session-configure"
                        title={self.l10n.msg("session-configure-hint", &args([("name", name(session))]))}
                        onclick={onconfigure}
                    >
                        <span class="icon cog-6-tooth" />
                    </button>
                </div>
            }
        });

        let modal = self.configuring.map(|session_id| {
            html! {
                <SessionModal
                    {session_id}
                    on_close={ctx.link().callback(|()| Msg::Configure(None))}
                />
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
                    class="session-select item-inline clickable"
                    style={joined_style}
                    title={self.l10n.text("session-select-hint")}
                    data-test="session-select"
                    onclick={ctx.link().callback(|_: MouseEvent| Msg::Toggle(true))}
                >
                    <span class="icon rectangle-stack" />
                    <span class="session-name">
                        {joined
                            .map(|session| name(session))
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
                        <div class="column no-gap">
                            {for options}
                        </div>

                        <button
                            class="btn btn-primary session-add"
                            title={self.l10n.text("session-add-hint")}
                            data-test="session-add"
                            onclick={ctx.link().callback(|_: MouseEvent| Msg::Add)}
                        >
                            <span class="icon plus" />
                            <span>{self.l10n.text("session-add")}</span>
                        </button>
                    </ContextMenu>
                }

                {modal}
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

    fn try_add(&self, response: Result<ws::RawPacket, ws::Error>) -> Result<SessionId, Error> {
        let packet = response.map_err(|error| Error::new(Message::UpdatingSession, error))?;

        let api::AddSessionResponse { session_id } = packet
            .decode()
            .map_err(|error| Error::new(Message::UpdatingSession, error))?;

        crate::e2e::trigger(&format!("{:?}", api::debug_id(packet.id())));
        Ok(session_id)
    }
}
