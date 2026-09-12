//! The take player: a small window a take's own menu opens, playing a
//! finished (or still-recording) take through a channel's transient player.
//!
//! It is not the transport. It attaches to whatever bus or output port the
//! take's own track feeds - the same channel a listener already hears that
//! track through - and answers to nothing else on the desk: opening it does
//! not touch the transport, and closing it unloads the channel's player
//! rather than leaving it standing.
//!
//! It is a window from the start rather than a popover that becomes one, so
//! unlike the popover it replaced there is no anchor point to carry. Until it
//! has been put somewhere by hand it opens floating on its own (see
//! [`WindowKind::opens_floating`]), and [`WindowManager::open_player`] is
//! reached from [`Msg::SetOpenWindows`] rather than from a menu's own click
//! point.

use super::player_waveform::PlayerWaveform;
use super::{
    Callback, Context, Html, MouseEvent, Msg, Recording, Select, SnippetId, TakeFolder,
    TakeLocation, Ticker, WindowManager, args, html, player_choices, player_target, timecode,
};
use crate::components::{Block, block_row, form};

/// How often the open player asks its channel what it is doing.
const POLL_MS: i32 = 100;

/// One take player, open on one take, and the channel its transient player
/// was loaded onto. `token` tells a late answer from an old open apart from
/// the one in front of it, since requests here do not arrive in the order
/// they were sent.
#[derive(Debug)]
pub(super) struct PlayerOpen {
    pub(super) snippet_id: SnippetId,
    target: api::TrackTarget,
    pub(super) token: u64,
    pub(super) state: Option<api::TakePlayerState>,
    error: Option<String>,
    pub(super) waveform: PlayerWaveform,
}

impl PlayerOpen {
    pub(super) fn target(&self) -> api::TrackTarget {
        self.target
    }
}

impl WindowManager {
    /// Where a take's player actually opens: the channel chosen for it by
    /// hand earlier this session, if it is still on the desk, else wherever
    /// the take's own track feeds. A choice that has gone -- its channel
    /// removed since -- is not cleared, just no longer looked at; there is
    /// nothing to fall further back to but the same derived answer a fresh
    /// player would have used.
    pub(super) fn effective_player_target(
        &self,
        snippet_id: SnippetId,
    ) -> Option<api::TrackTarget> {
        if let Some(target) = self.player_target_choice
            && target_exists(&self.global, target)
        {
            return Some(target);
        }

        let tracks = self.global.tracks();
        let tracks = tracks.borrow();
        let track = tracks
            .values()
            .find(|track| track.snippets.values().any(|s| s.id == snippet_id))?;

        player_target(&self.global, track)
    }

    /// Move the open player onto a different channel, in place: it stays on
    /// the same take, only what it plays into changes. Remembered for the
    /// rest of the session, so the next take played opens on this channel
    /// rather than back on whatever it would have been derived to. The
    /// waveform comes across with it, since it is the same take's peaks;
    /// starting a fresh one would blank the bar and ask again for what is
    /// already drawn.
    pub(super) fn set_player_target(
        &mut self,
        ctx: &Context<Self>,
        target: api::TrackTarget,
    ) -> bool {
        let Some(player) = &self.player else {
            return false;
        };

        if player.target == target {
            return false;
        }

        let snippet_id = player.snippet_id;
        let old_target = player.target;

        let Some(path) = self.take_file(snippet_id) else {
            return false;
        };

        let Some(previous) = self.player.take() else {
            return false;
        };

        self.global.control_take_player(
            old_target,
            api::TakePlayerCommand::Unload,
            Callback::noop(),
        );

        self.player_target_choice = Some(target);

        self.player_token = self.player_token.wrapping_add(1);
        let token = self.player_token;

        self.player = Some(PlayerOpen {
            snippet_id,
            target,
            token,
            state: None,
            error: None,
            waveform: previous.waveform,
        });

        self.player_ticker = Some(Ticker::every(ctx, POLL_MS, || Msg::PlayerPoll));

        self.global.load_take_player(
            target,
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
            <span class="form-hint" data-test="take-rate-mismatch">
                {self.l10n.msg(
                    "tracks-take-rate-mismatch",
                    &args([
                        ("take", recording.rate.to_string()),
                        ("graph", graph.to_string()),
                    ]),
                )}
            </span>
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

    /// Open a player on one take, loaded onto `target` and set playing.
    /// Replaces whatever player was already open, on this channel or another.
    pub(super) fn open_player(
        &mut self,
        ctx: &Context<Self>,
        snippet_id: SnippetId,
        target: api::TrackTarget,
    ) -> bool {
        let Some(path) = self.take_file(snippet_id) else {
            return false;
        };

        self.close_player();

        self.player_token = self.player_token.wrapping_add(1);
        let token = self.player_token;

        self.player = Some(PlayerOpen {
            snippet_id,
            target,
            token,
            state: None,
            error: None,
            waveform: PlayerWaveform::default(),
        });

        self.player_ticker = Some(Ticker::every(ctx, POLL_MS, || Msg::PlayerPoll));

        self.global.load_take_player(
            target,
            path,
            ctx.link()
                .callback(move |response| Msg::PlayerState(token, response)),
        );

        true
    }

    /// Shut the player and unload its channel, so a channel never keeps a
    /// stray transient player after nobody is watching it. Does not touch
    /// the window itself -- see [`WindowManager::close_window`] for that.
    pub(super) fn close_player(&mut self) -> bool {
        let Some(player) = self.player.take() else {
            return false;
        };

        self.player_ticker = None;

        self.global.control_take_player(
            player.target,
            api::TakePlayerCommand::Unload,
            Callback::noop(),
        );

        true
    }

    /// Ask the open player's channel what it is doing now.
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

        let target = player.target;
        let token = player.token;

        self.global.take_player(
            target,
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

        let target = player.target;
        let token = player.token;

        self.global.control_take_player(
            target,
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
        let target = player.target;

        player.state = response.player;
        player.error = response.error;

        if starting {
            self.global.control_take_player(
                target,
                api::TakePlayerCommand::Play,
                ctx.link()
                    .callback(move |response| Msg::PlayerState(token, response)),
            );
        }

        self.want_player_peaks(ctx);

        true
    }

    /// The take player's own window body, laid out the way the other windows
    /// lay theirs out: the transport and its clock first, the waveform you
    /// scrub on, which take is loaded and where its file is, and the channel
    /// it plays into as a labelled row. A short note stands in for all of it
    /// when nothing is loaded.
    pub(super) fn player_body(&self, ctx: &Context<Self>) -> Html {
        let Some(player) = &self.player else {
            return html! {
                <p class="config-empty">{self.l10n.text("tracks-take-player-empty")}</p>
            };
        };

        let link = ctx.link();

        let (track, recording_id) = {
            let tracks = self.global.tracks();
            let tracks = tracks.borrow();

            tracks
                .values()
                .find_map(|track| {
                    let snippet = track.snippets.get(&player.snippet_id)?;
                    Some((
                        (track_label(&self.global, track), track.style),
                        snippet.recording_id(),
                    ))
                })
                .unzip()
        };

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

        let restart = Block::new(
            "rewind",
            "take-player-restart",
            self.l10n.text("tracks-take-player-restart"),
        )
        .icon("backward")
        .onclick(
            link.callback(|_: MouseEvent| Msg::PlayerControl(api::TakePlayerCommand::Restart)),
        );

        let play = Block::new(
            "play",
            "take-player-play",
            self.l10n.text("tracks-take-play"),
        )
        .icon("play")
        .pressed(playing)
        .onclick(link.callback(|_: MouseEvent| Msg::PlayerControl(api::TakePlayerCommand::Play)));

        let stop = Block::new(
            "stop",
            "take-player-stop",
            self.l10n.text("tracks-take-player-stop"),
        )
        .icon("pause")
        .pressed(!playing)
        .onclick(link.callback(|_: MouseEvent| Msg::PlayerControl(api::TakePlayerCommand::Stop)));

        let target_select = html! {
            <Select<api::TrackTarget>
                current={player.target}
                options={player_choices(&self.global, &self.l10n)}
                prompt={self.l10n.text("tracks-take-player-target")}
                test="take-player-bus"
                onchange={link.callback(Msg::SetPlayerTarget)} />
        };

        html! {
            <div class="form player-page">
                <row class="form-wide center gap-sm player-transport">
                    {block_row([restart, play, stop])}

                    <readout
                        class="transport-clock"
                        data-test="take-player-position"
                        title={self.l10n.text("tracks-take-player-position")}
                    >
                        {format!("{} / {}", timecode(elapsed), timecode(duration))}
                    </readout>
                </row>

                <div class="form-wide">
                    {self.player_waveform_view(ctx)}
                </div>

                <row class="form-wide center gap-sm">
                    if let Some((name, style)) = track.filter(|(name, _)| !name.is_empty()) {
                        <span class="entity-tag player-track" style={style.port_style()}>
                            {name}
                        </span>
                    }

                    <data
                        class="player-file fill"
                        data-test="take-player-recording"
                        value={title.clone()}
                        title={recording.map(|r| self.take_path(r))}
                    >
                        {title}
                    </data>

                    if let Some(recording) = recording {
                        <TakeLocation
                            path={self.take_path(recording)}
                            folder={TakeFolder::Recording(recording.id)}
                            copy_test="take-player-copy-path"
                            reveal_test="take-player-reveal"
                        />
                    }
                </row>

                {rate_note}

                if let Some(error) = player.error.clone() {
                    <span class="form-hint player-error" data-test="take-player-error">{error}</span>
                }

                {form::unmarked(&self.l10n, "tracks-take-player-target", target_select)}
            </div>
        }
    }
}

/// What a take's track is called where the player names it: its own name, or
/// the strip it records from when it has none, the same as its lane says.
pub(super) fn track_label(global: &super::Global, track: &crate::state::Track) -> String {
    if !track.name.is_empty() {
        return track.name.clone();
    }

    match track.target {
        Some(api::TrackTarget::Port { id }) => global
            .ports()
            .borrow()
            .get(&id)
            .map(|port| port.name.clone())
            .unwrap_or_default(),
        Some(api::TrackTarget::Bus { id }) => global
            .buses()
            .borrow()
            .get(&id)
            .map(|bus| bus.name.clone())
            .unwrap_or_default(),
        None => String::new(),
    }
}

/// Whether `target` still names a live channel -- a bus or an output port
/// that has not been removed since.
pub(super) fn target_exists(global: &super::Global, target: api::TrackTarget) -> bool {
    match target {
        api::TrackTarget::Bus { id } => global.buses().borrow().get(&id).is_some(),
        api::TrackTarget::Port { id } => global.ports().borrow().get(&id).is_some(),
    }
}
