//! The take player: a small window a take's own menu opens, playing a
//! finished (or still-recording) take through a bus's transient player.
//!
//! It is not the transport. It attaches to whatever bus the take's own track
//! feeds - the same bus a listener already hears that track through - and
//! answers to nothing else on the desk: opening it does not touch the
//! transport, and closing it unloads the bus's player rather than leaving it
//! standing.
//!
//! It is a window from the start rather than a popover that becomes one, so
//! unlike the popover it replaced there is no anchor point to carry: it opens
//! wherever [`WindowKind::default_ui`] places every window of its kind, and
//! [`WindowManager::open_player`] is reached from [`Msg::SetOpenWindows`]
//! rather than from a menu's own click point.

use super::player_waveform::PlayerWaveform;
use super::{
    BusId, Callback, Choice, Context, Html, MouseEvent, Msg, Recording, RelatedItem,
    RelatedToolbar, Select, SnippetId, TakeFolder, TakeLocation, Ticker, WindowManager, args,
    classes, html, player_bus, strip_swatch, timecode,
};

/// How often the open player asks its bus what it is doing.
const POLL_MS: i32 = 100;

/// One take player, open on one take, and the bus its transient player was
/// loaded onto. `token` tells a late answer from an old open apart from the
/// one in front of it, since requests here do not arrive in the order they
/// were sent.
#[derive(Debug)]
pub(super) struct PlayerOpen {
    pub(super) snippet_id: SnippetId,
    bus_id: BusId,
    pub(super) token: u64,
    pub(super) state: Option<api::TakePlayerState>,
    error: Option<String>,
    pub(super) waveform: PlayerWaveform,
}

impl PlayerOpen {
    pub(super) fn bus_id(&self) -> BusId {
        self.bus_id
    }
}

impl WindowManager {
    /// Where a take's player actually opens: the bus chosen for it by hand
    /// earlier this session, if it is still on the desk, else wherever the
    /// take's own track feeds. A choice that has gone -- its bus removed
    /// since -- is not cleared, just no longer looked at; there is nothing to
    /// fall further back to but the same derived answer a fresh player would
    /// have used.
    pub(super) fn effective_player_bus(&self, snippet_id: SnippetId) -> Option<BusId> {
        if let Some(bus_id) = self.player_bus_choice
            && self.global.buses().borrow().get(&bus_id).is_some()
        {
            return Some(bus_id);
        }

        let tracks = self.global.tracks();
        let tracks = tracks.borrow();
        let track = tracks
            .values()
            .find(|track| track.snippets.values().any(|s| s.id == snippet_id))?;

        player_bus(&self.global, track)
    }

    /// Every bus a take could be pointed at, as a flat list -- there is
    /// exactly one kind of answer here, unlike a feed's tap-or-strip choice,
    /// so unlike `strip_select`'s own list nothing is grouped.
    fn bus_choices(&self) -> Vec<Choice<BusId>> {
        self.global
            .buses()
            .borrow()
            .values()
            .map(|bus| {
                let target = api::TrackTarget::Bus { id: bus.id };

                Choice::new(bus.id, bus.name.clone())
                    .glyph(strip_swatch(&self.global, &self.l10n, Some(target)))
                    .key(bus.name.clone())
            })
            .collect()
    }

    /// Move the open player onto a different bus, in place: it stays on the
    /// same take, only what it plays into changes. Remembered for the rest of
    /// the session, so the next take played opens on this bus rather than
    /// back on whatever it would have been derived to. The waveform comes
    /// across with it, since it is the same take's peaks; starting a fresh
    /// one would blank the bar and ask again for what is already drawn.
    pub(super) fn set_player_bus(&mut self, ctx: &Context<Self>, bus_id: BusId) -> bool {
        let Some(player) = &self.player else {
            return false;
        };

        if player.bus_id == bus_id {
            return false;
        }

        let snippet_id = player.snippet_id;
        let old_bus = player.bus_id;

        let Some(path) = self.take_file(snippet_id) else {
            return false;
        };

        let Some(previous) = self.player.take() else {
            return false;
        };

        self.global
            .control_take_player(old_bus, api::TakePlayerCommand::Unload, Callback::noop());

        self.player_bus_choice = Some(bus_id);

        self.player_token = self.player_token.wrapping_add(1);
        let token = self.player_token;

        self.player = Some(PlayerOpen {
            snippet_id,
            bus_id,
            token,
            state: None,
            error: None,
            waveform: previous.waveform,
        });

        self.player_ticker = Some(Ticker::every(ctx, POLL_MS, || Msg::PlayerPoll));

        self.global.load_take_player(
            bus_id,
            path,
            ctx.link()
                .callback(move |response| Msg::PlayerState(token, response)),
        );

        true
    }

    /// Where a recording's file is, as a path somebody can paste elsewhere.
    fn take_path(&self, recording: &Recording) -> String {
        let transport = self.global.transport();
        let directory = transport.borrow().directory.clone();

        if directory.is_empty() {
            return recording.file.clone();
        }

        format!("{}/{}", directory.trim_end_matches('/'), recording.file)
    }

    /// Why a recording cannot be played, where the reason is its rate.
    fn rate_note(&self, recording: &Recording) -> Html {
        let graph = self.samples.samples().borrow().sample_rate();

        if graph == 0 || recording.rate == 0 || recording.rate == graph {
            return Html::default();
        }

        html! {
            <menu-note data-test="take-rate-mismatch">
                {self.l10n.msg(
                    "tracks-take-rate-mismatch",
                    &args([
                        ("take", recording.rate.to_string()),
                        ("graph", graph.to_string()),
                    ]),
                )}
            </menu-note>
        }
    }

    /// The recording file a take plays, as the player's endpoints want it.
    fn take_file(&self, snippet_id: SnippetId) -> Option<String> {
        let recording_id = self
            .global
            .tracks()
            .borrow()
            .values()
            .flat_map(|track| track.snippets.values())
            .find(|snippet| snippet.id == snippet_id)
            .map(|snippet| snippet.recording_id())?;

        self.global
            .recordings()
            .borrow()
            .get(&recording_id)
            .map(|recording| recording.file.clone())
    }

    /// Open a player on one take, loaded onto `bus_id` and set playing.
    /// Replaces whatever player was already open, on this bus or another.
    pub(super) fn open_player(
        &mut self,
        ctx: &Context<Self>,
        snippet_id: SnippetId,
        bus_id: BusId,
    ) -> bool {
        let Some(path) = self.take_file(snippet_id) else {
            return false;
        };

        self.close_player();

        self.player_token = self.player_token.wrapping_add(1);
        let token = self.player_token;

        self.player = Some(PlayerOpen {
            snippet_id,
            bus_id,
            token,
            state: None,
            error: None,
            waveform: PlayerWaveform::default(),
        });

        self.player_ticker = Some(Ticker::every(ctx, POLL_MS, || Msg::PlayerPoll));

        self.global.load_take_player(
            bus_id,
            path,
            ctx.link()
                .callback(move |response| Msg::PlayerState(token, response)),
        );

        true
    }

    /// Shut the player and unload its bus, so a bus never keeps a stray
    /// transient player after nobody is watching it. Does not touch the
    /// window itself -- see [`WindowManager::close_window`] for that.
    pub(super) fn close_player(&mut self) -> bool {
        let Some(player) = self.player.take() else {
            return false;
        };

        self.player_ticker = None;

        self.global.control_take_player(
            player.bus_id,
            api::TakePlayerCommand::Unload,
            Callback::noop(),
        );

        true
    }

    /// Ask the open player's bus what it is doing now.
    pub(super) fn poll_player(&mut self, ctx: &Context<Self>) -> bool {
        let Some(player) = &self.player else {
            return false;
        };

        let Some(ticker) = &mut self.player_ticker else {
            return false;
        };

        if !ticker.claim() {
            return false;
        }

        let bus_id = player.bus_id;
        let token = player.token;

        self.global.take_player(
            bus_id,
            ctx.link()
                .callback(move |response| Msg::PlayerState(token, response)),
        );

        false
    }

    /// Play, pause or restart the open player.
    pub(super) fn control_player(
        &mut self,
        ctx: &Context<Self>,
        command: api::TakePlayerCommand,
    ) -> bool {
        let Some(player) = &self.player else {
            return false;
        };

        let bus_id = player.bus_id;
        let token = player.token;

        self.global.control_take_player(
            bus_id,
            command,
            ctx.link()
                .callback(move |response| Msg::PlayerState(token, response)),
        );

        false
    }

    /// Take one answer about the open player, unless it is a late one from a
    /// player that already closed or was replaced. Playback starts on its
    /// own the moment loading is confirmed, so choosing "Play" on the take's
    /// menu is not a two-step "load, then play".
    pub(super) fn apply_player_state(
        &mut self,
        ctx: &Context<Self>,
        token: u64,
        response: api::TakePlayerResponse,
    ) -> bool {
        if let Some(ticker) = &mut self.player_ticker {
            ticker.release();
        }

        let Some(player) = &mut self.player else {
            return false;
        };

        if player.token != token {
            return false;
        }

        let starting =
            player.state.is_none() && response.error.is_none() && response.player.is_some();
        let bus_id = player.bus_id;

        player.state = response.player;
        player.error = response.error;

        if starting {
            self.global.control_take_player(
                bus_id,
                api::TakePlayerCommand::Play,
                ctx.link()
                    .callback(move |response| Msg::PlayerState(token, response)),
            );
        }

        self.want_player_peaks(ctx);

        true
    }

    /// The take player's own window body: identity, a bus picker, the
    /// waveform, and the transport squares -- or a short note when nothing is
    /// loaded, which should only be reachable for a moment between the window
    /// opening and the load it was opened for landing.
    pub(super) fn player_body(&self, ctx: &Context<Self>) -> Html {
        let Some(player) = &self.player else {
            return html! {
                <p class="config-empty">{self.l10n.text("tracks-take-player-empty")}</p>
            };
        };

        let link = ctx.link();

        let recording_id = self
            .global
            .tracks()
            .borrow()
            .values()
            .flat_map(|track| track.snippets.values())
            .find(|snippet| snippet.id == player.snippet_id)
            .map(|snippet| snippet.recording_id());

        let recordings = self.global.recordings();
        let recordings = recordings.borrow();
        let recording = recording_id.and_then(|id| recordings.get(&id));

        let title = recording.map(|r| r.file.clone()).unwrap_or_default();
        let rate_note = recording.map(|r| self.rate_note(r)).unwrap_or_default();

        let bus_id = player.bus_id;
        let bus_select = html! {
            <menu-item class="menu-form">
                <Select<BusId>
                    current={bus_id}
                    options={self.bus_choices()}
                    prompt={self.l10n.text("tracks-take-player-bus")}
                    test="take-player-bus"
                    onchange={link.callback(Msg::SetPlayerBus)} />
            </menu-item>
        };

        let playing = player.state.as_ref().is_some_and(|s| s.playing);

        let (elapsed, duration) = player
            .state
            .as_ref()
            .filter(|s| s.rate > 0)
            .map(|s| {
                (
                    s.position as f64 / f64::from(s.rate),
                    s.frames as f64 / f64::from(s.rate),
                )
            })
            .unwrap_or((0.0, 0.0));

        let tools = vec![
            RelatedItem {
                test: "take-player-play",
                icon: "play",
                tooltip: self.l10n.text("tracks-take-play"),
                onpress: link
                    .callback(|_: MouseEvent| Msg::PlayerControl(api::TakePlayerCommand::Play)),
                pressed: Some(playing),
                ..Default::default()
            },
            RelatedItem {
                test: "take-player-stop",
                icon: "stop",
                tooltip: self.l10n.text("tracks-take-player-stop"),
                onpress: link
                    .callback(|_: MouseEvent| Msg::PlayerControl(api::TakePlayerCommand::Stop)),
                pressed: Some(!playing),
                ..Default::default()
            },
            RelatedItem {
                test: "take-player-restart",
                icon: "arrow-uturn-left",
                tooltip: self.l10n.text("tracks-take-player-restart"),
                onpress: link
                    .callback(|_: MouseEvent| Msg::PlayerControl(api::TakePlayerCommand::Restart)),
                ..Default::default()
            },
        ];

        html! {
            <div class="player-page">
                <RelatedToolbar label={self.l10n.text("window-tools-label")} items={tools} />

                <menu-identity>
                    <data class="fill" data-test="take-player-recording" value={title.clone()}>
                        {title}
                    </data>

                    if let Some(recording) = recording {
                        <TakeLocation
                            path={self.take_path(recording)}
                            folder={TakeFolder::Recording(recording.id)}
                            icon_class={classes!("identity-glyph")}
                            copy_test="take-player-copy-path"
                            reveal_test="take-player-reveal"
                        />
                    }
                </menu-identity>

                {rate_note}

                {bus_select}

                if let Some(error) = player.error.clone() {
                    <menu-note data-test="take-player-error">{error}</menu-note>
                }

                {self.player_waveform_view(ctx)}

                <data
                    class="fill"
                    data-test="take-player-position"
                    title={self.l10n.text("tracks-take-player-position")}
                >
                    {format!("{} / {}", timecode(elapsed), timecode(duration))}
                </data>
            </div>
        }
    }
}
