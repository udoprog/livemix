//! The take player: a small popover a take's own menu opens, playing a
//! finished (or still-recording) take through a bus's transient player.
//!
//! It is not the transport. It attaches to whatever bus the take's own track
//! feeds - the same bus a listener already hears that track through - and
//! answers to nothing else on the desk: opening it does not touch the
//! transport, and closing it unloads the bus's player rather than leaving it
//! standing.

use super::*;

/// How often the open player asks its bus what it is doing.
const POLL_MS: i32 = 100;

/// One take player, open on one take, and the bus its transient player was
/// loaded onto. `token` tells a late answer from an old open apart from the
/// one in front of it, since requests here do not arrive in the order they
/// were sent.
#[derive(Debug)]
pub(crate) struct PlayerOpen {
    snippet_id: SnippetId,
    bus_id: BusId,
    x: f64,
    y: f64,
    token: u64,
    state: Option<api::TakePlayerState>,
    error: Option<String>,
}

impl PlayerOpen {
    fn point(&self) -> (f64, f64) {
        (self.x, self.y)
    }
}

impl Tracks {
    /// Where a take's player attaches: the bus its track feeds, the same way
    /// a track attaches to one. A track tapped straight to a port has none, so
    /// the first bus on the desk stands in - any bus can host the transient
    /// player, and this is the one already carrying everything else.
    pub(super) fn player_bus(&self, track: &Track) -> Option<BusId> {
        if let Some((TrackTarget::Bus { id }, _)) = track.feeds() {
            return Some(id);
        }

        self.global
            .buses()
            .borrow()
            .values()
            .next()
            .map(|bus| bus.id)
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
    pub(crate) fn open_player(
        &mut self,
        ctx: &Context<Self>,
        snippet_id: SnippetId,
        bus_id: BusId,
    ) -> bool {
        let point = self.menu.take().map(|aimed| aimed.point());
        let path = self.take_file(snippet_id);

        let (Some((x, y)), Some(path)) = (point, path) else {
            return point.is_some();
        };

        self.close_player();

        self.player_token = self.player_token.wrapping_add(1);
        let token = self.player_token;

        self.player = Some(PlayerOpen {
            snippet_id,
            bus_id,
            x,
            y,
            token,
            state: None,
            error: None,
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
    /// transient player after nobody is watching it.
    pub(crate) fn close_player(&mut self) -> bool {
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
    pub(crate) fn poll_player(&mut self, ctx: &Context<Self>) -> bool {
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
    pub(crate) fn control_player(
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
    pub(crate) fn apply_player_state(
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

        true
    }

    /// The player popover, anchored where the take's menu was opened from.
    pub(crate) fn player_panel(&self, ctx: &Context<Self>) -> Html {
        let Some(player) = &self.player else {
            return Html::default();
        };

        let link = ctx.link();
        let icon = |name: &'static str| html! { <icon name={name} /> };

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

        let play = menu_block(
            "play",
            "take-player-play",
            self.l10n.text("tracks-take-play").to_string(),
            self.l10n.text("tracks-take-play-label").to_string(),
            icon("play"),
            Some(playing),
            link.callback(|_: MouseEvent| Msg::PlayerControl(api::TakePlayerCommand::Play)),
        );

        let stop = menu_block(
            "stop",
            "take-player-stop",
            self.l10n.text("tracks-take-player-stop").to_string(),
            self.l10n.text("tracks-take-player-stop-label").to_string(),
            icon("stop"),
            Some(!playing),
            link.callback(|_: MouseEvent| Msg::PlayerControl(api::TakePlayerCommand::Stop)),
        );

        let restart = menu_block(
            "rewind",
            "take-player-restart",
            self.l10n.text("tracks-take-player-restart").to_string(),
            self.l10n
                .text("tracks-take-player-restart-label")
                .to_string(),
            icon("arrow-uturn-left"),
            None,
            link.callback(|_: MouseEvent| Msg::PlayerControl(api::TakePlayerCommand::Restart)),
        );

        html! {
            <ContextMenu
                icon="play"
                prompt={self.l10n.text("tracks-take-player")}
                at={player.point()}
                modal={false}
                on_close={link.callback(|()| Msg::ClosePlayer)}
            >
                <menu-identity>
                    <data class="fill" data-test="take-player-recording" value={title.clone()}>
                        {title}
                    </data>
                </menu-identity>

                {rate_note}

                if let Some(error) = player.error.clone() {
                    <menu-note data-test="take-player-error">{error}</menu-note>
                }

                {block_row([play, stop, restart])}

                <data
                    class="fill"
                    data-test="take-player-position"
                    title={self.l10n.text("tracks-take-player-position")}
                >
                    {format!("{} / {}", timecode(elapsed), timecode(duration))}
                </data>
            </ContextMenu>
        }
    }
}
