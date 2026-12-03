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

use std::fmt;
use std::str::FromStr;

use api::RecordingId;
use sockel::{Align, ClusterProps, Gap, Justify};
use wasm_bindgen::JsCast;
use web_sys::{DragEvent, KeyboardEvent};

use super::WindowKind;
use super::player_waveform::PlayerWaveform;
use super::{
    Callback, Context, ContextMenu, Html, MouseEvent, Msg, Recording, RelatedItem, RelatedToolbar,
    SnippetId, Ticker, WindowManager, args, classes, html, player_choices, player_target, timecode,
};
use crate::class;
use crate::components::{
    RoutePicker, SectionHead, Swatch, insertion_choices, synced_recording_name,
};
use crate::error::{Error, Message};
use crate::l10n::Value;
use crate::state::recording_player_target;
use crate::ui::Help;
use crate::ui::{is_field, is_pressing};

/// How often the open player asks its channel what it is doing.
const POLL_MS: i32 = 100;

/// **What the player plays**: a take laid on a track, or a recording straight
/// out of the library, which may have no take and no track at all. Either way
/// what is loaded is one recording's file; a take only adds where it sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PlayerItem {
    Take(SnippetId),
    Recording(RecordingId),
}

/// Which of the player window's menus is open.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayerMenu {
    File,
    Output,
}

/// What a stored playlist entry for a recording starts with. A take is stored
/// as its bare id, as it was before recordings could be listed, and `:` is not
/// part of an id's alphabet, so the two can never be read as each other.
const STORED_RECORDING: &str = "recording:";

impl fmt::Display for PlayerItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlayerItem::Take(snippet_id) => snippet_id.fmt(f),
            PlayerItem::Recording(recording_id) => write!(f, "{STORED_RECORDING}{recording_id}"),
        }
    }
}

impl FromStr for PlayerItem {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if let Some(id) = s.strip_prefix(STORED_RECORDING) {
            return id.parse().map(PlayerItem::Recording).map_err(|_| ());
        }

        s.parse().map(PlayerItem::Take).map_err(|_| ())
    }
}

/// One take player, open on one item, and the channel its transient player
/// was loaded onto. `token` tells a late answer from an old open apart from
/// the one in front of it, since requests here do not arrive in the order
/// they were sent.
#[derive(Debug)]
pub(super) struct PlayerOpen {
    pub(super) item: PlayerItem,
    target: api::TrackTarget,
    pub(super) token: u64,
    pub(super) state: Option<api::TakePlayerState>,
    pub(super) error: Option<api::TakePlayerError>,
    pub(super) waveform: PlayerWaveform,
    pub(super) loading: bool,
    pub(super) retrying: bool,
    pub(super) pending: Option<api::TakePlayerCommand>,
    revision: u64,
    queued_seek: Option<u64>,
    /// The load this open answers to, echoed back from the server on every
    /// [`api::TakePlayerState`] -- carried on `Control`/`Move` requests so a
    /// stale one from before a reload or a move cannot reach whatever is
    /// running now. Zero until a first answer names one, which is also the
    /// sentinel a request reads as "no expectation yet".
    load_revision: u64,
}

impl PlayerOpen {
    pub(super) fn target(&self) -> api::TrackTarget {
        self.target
    }

    /// Where playback currently sums in, as last answered -- the default
    /// while nothing has answered yet, same as an unloaded player resolves to
    /// server-side.
    pub(super) fn feed(&self) -> api::Insertion {
        self.state
            .as_ref()
            .map(|state| state.insertion)
            .unwrap_or(api::TAKE_PLAYER_INSERTION)
    }

    fn begin_command(&mut self, command: api::TakePlayerCommand) -> Option<u64> {
        if self.loading {
            return None;
        }
        if self.pending.is_some() {
            if let api::TakePlayerCommand::Seek(frame) = command {
                self.queued_seek = Some(frame);
            }
            return None;
        }
        self.pending = Some(command);
        self.revision = self.revision.wrapping_add(1);
        Some(self.revision)
    }

    fn accepts_poll(&self, token: u64, revision: u64) -> bool {
        self.token == token && self.revision == revision && !self.loading && self.pending.is_none()
    }
}

impl WindowManager {
    /// Where a player actually opens: the channel chosen for it by hand
    /// earlier this session, if it is still on the desk, else wherever the
    /// take's own track feeds, or for a recording from the library see
    /// [`recording_player_target`]. A choice that has gone -- its channel
    /// removed since -- is not cleared, just no longer looked at; there is
    /// nothing to fall further back to but the same derived answer a fresh
    /// player would have used.
    pub(super) fn effective_player_target(&self, item: PlayerItem) -> Option<api::TrackTarget> {
        if let Some(target) = self.aim_of(WindowKind::Player, |ui| ui.player_target)
            && target_exists(&self.global, target)
        {
            return Some(target);
        }

        let snippet_id = match item {
            PlayerItem::Take(snippet_id) => snippet_id,
            PlayerItem::Recording(recording_id) => {
                return recording_player_target(&self.global, recording_id);
            }
        };

        let tracks = self.global.tracks();
        let tracks = tracks.borrow();
        let track = tracks
            .values()
            .find(|track| track.snippets.values().any(|s| s.id == snippet_id))?;

        player_target(&self.global, track)
    }

    /// Where a fresh load sums in when nobody has chosen a feed yet this
    /// session: the feed chosen by hand earlier, remembered the same way
    /// [`WindowManager::effective_player_target`] remembers a destination, or
    /// [`api::Insertion::Unknown`] for the server to resolve to its own
    /// default.
    fn effective_player_feed(&self) -> api::Insertion {
        self.aim_of(WindowKind::Player, |ui| Some(ui.player_feed))
            .unwrap_or(api::Insertion::Unknown)
    }

    /// Move the open player onto a different channel, in place: it stays on
    /// the same take, at the same position and playing/paused state, only
    /// what it plays into changes -- the server relocates the same running
    /// player rather than reloading it, so this is never an unintended
    /// restart or a moment of duplicate playback. Remembered for the rest of
    /// the session (and across a reload, see [`WindowManager::restore_player`]),
    /// so the next take played opens on this channel rather than back on
    /// whatever it would have been derived to.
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
        if player.loading || player.pending.is_some() {
            return false;
        }

        let old_target = player.target;
        let load_revision = player.load_revision;

        let id = self.find_or_create(WindowKind::Player);
        if let Some(ui) = self.ui_mut(id) {
            ui.player_target = Some(target);
        }
        self.persist_dirty();

        self.player_token = self.player_token.wrapping_add(1);
        let token = self.player_token;

        let Some(player) = &mut self.player else {
            return false;
        };
        player.target = target;
        player.loading = true;
        player.token = token;

        self.player_ticker = Some(Ticker::every(ctx, POLL_MS, || Msg::PlayerPoll));

        self.global.move_take_player(
            old_target,
            target,
            load_revision,
            ctx.link()
                .callback(move |response| Msg::PlayerMoved(token, old_target, response)),
        );

        true
    }

    /// Change where on the destination's own chain playback sums in, without
    /// touching position or the playing/paused state -- a re-feed in place
    /// through the same command path Play/Stop/Seek use, not a reload.
    /// Remembered the same way a destination choice is.
    pub(super) fn set_player_feed(&mut self, ctx: &Context<Self>, feed: api::Insertion) -> bool {
        let id = self.find_or_create(WindowKind::Player);
        let Some(ui) = self.ui_mut(id) else {
            return false;
        };
        if ui.player_feed == feed {
            return false;
        }
        ui.player_feed = feed;
        self.persist_dirty();

        if self.player.is_some() {
            self.control_player(ctx, api::TakePlayerCommand::SetInsertion(feed));
        }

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

    /// **Why a recording taken off this channel would come out silent**: the
    /// feed sits at or past the point every lane recording the channel picks
    /// up from, and a capture at a stage runs before the player injects at
    /// that same stage. Said here as well as on the lanes themselves, because
    /// this is where the feed is chosen and the lane heads may be behind
    /// another window. Nothing is said where no lane records the channel, or
    /// where one of them can still hear the player.
    fn feed_deaf(&self, target: api::TrackTarget, feed: api::Insertion) -> bool {
        let tracks = self.global.tracks().borrow();

        let mut recording = tracks
            .values()
            .filter(|track| track.capture.audio() && track.target == Some(target))
            .peekable();

        recording.peek().is_some()
            && recording.all(|track| feed.tap_index() >= track.insertion.tap_index())
    }

    /// Why a recording cannot be played, where the reason is its rate.
    fn rate_note(&self, recording: &Recording) -> Html {
        let graph = self.samples.samples().borrow().sample_rate();

        if graph == 0 || recording.rate == 0 || recording.rate == graph {
            return Html::default();
        }

        html! {
            <span class={class::FORM_HINT} data-test="take-player-rate-mismatch">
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

    /// The recording an item plays, and whether it is still being recorded.
    /// A recording from the library is read as finished: only a take knows it
    /// is being written.
    pub(super) fn item_recording(&self, item: PlayerItem) -> Option<(RecordingId, bool)> {
        let snippet_id = match item {
            PlayerItem::Take(snippet_id) => snippet_id,
            PlayerItem::Recording(recording_id) => return Some((recording_id, false)),
        };

        self.global
            .tracks()
            .borrow()
            .values()
            .flat_map(|track| track.snippets.values())
            .find(|snippet| snippet.id == snippet_id)
            .map(|snippet| (snippet.recording_id(), snippet.recording))
    }

    /// The recording file an item plays, as the player's endpoints want it.
    fn item_file(&self, item: PlayerItem) -> Option<String> {
        let (recording_id, _) = self.item_recording(item)?;

        self.global
            .recordings()
            .borrow()
            .get(&recording_id)
            .map(|recording| recording.file.clone())
    }

    /// Open a player on one take or recording, loaded onto `target` and set
    /// playing, at the feed remembered from earlier this session (see
    /// [`WindowManager::effective_player_feed`]). Replaces whatever player
    /// was already open, on this channel or another.
    pub(super) fn open_player(
        &mut self,
        ctx: &Context<Self>,
        item: PlayerItem,
        target: api::TrackTarget,
    ) -> bool {
        let Some(path) = self.item_file(item) else {
            return false;
        };

        let feed = self.effective_player_feed();

        self.close_player();

        let id = self.find_or_create(WindowKind::Player);
        if let Some(ui) = self.ui_mut(id) {
            ui.player_item = Some(item);
            ui.player_target = Some(target);
        }
        self.persist_dirty();

        self.player_token = self.player_token.wrapping_add(1);
        let token = self.player_token;

        self.player = Some(PlayerOpen {
            item,
            target,
            token,
            state: None,
            error: None,
            waveform: PlayerWaveform::new(),
            loading: true,
            retrying: false,
            pending: None,
            revision: 0,
            queued_seek: None,
            load_revision: 0,
        });

        self.global
            .set_player_loading(self.item_recording(item).map(|(id, _)| id));

        self.player_ticker = Some(Ticker::every(ctx, POLL_MS, || Msg::PlayerPoll));

        self.global.load_take_player(
            target,
            path,
            feed,
            ctx.link()
                .callback(move |response| Msg::PlayerLoaded(token, response)),
        );

        true
    }

    /// Re-attach the player window to whatever its channel's transient
    /// player is already doing, after a reload or a reconnect -- a poll,
    /// never a fresh load, so restoring a view never itself unloads,
    /// restarts or duplicates playback and never invents playback after a
    /// server restart. If nothing answers back as still running there (the
    /// server was restarted, or somebody unloaded it from another view since)
    /// the window opens empty rather than reloading the file on its own.
    ///
    /// Called from three places, none of them redundant. [`Component::create`]
    /// covers a reload: `App::view` only mounts this window once `ready` is
    /// true, so by the time this component exists the desk and session sync
    /// that `target_exists` depends on has already landed, but `create` is
    /// also the *only* time this component sees that first-ever state --
    /// nothing else runs before it, so skipping the call here (as it used to)
    /// meant a reload never restored anything. [`Component::changed`] covers
    /// the window staying mounted across a session switch. The `Msg::Changed`
    /// arm covers a slower sync landing after either of those already ran and
    /// found nothing to attach to (a bare desk with the session still joining,
    /// for instance): it is the one driven by the buses/ports/sessions
    /// listeners themselves rather than by a prop update, so it is what
    /// actually retries rather than running once and giving up. All three
    /// share this one function because it already guards every case that
    /// makes it a no-op: nothing persisted to restore, no such channel, or a
    /// player already open.
    pub(super) fn restore_player(&mut self, ctx: &Context<Self>) -> bool {
        if self.player.is_some() {
            return false;
        }

        let Some((item, target)) = self.aim_of(WindowKind::Player, |ui| {
            Some((ui.player_item?, ui.player_target?))
        }) else {
            return false;
        };

        if !target_exists(&self.global, target) || self.player_found_empty == Some((item, target)) {
            return false;
        }

        self.player_token = self.player_token.wrapping_add(1);
        let token = self.player_token;

        self.player = Some(PlayerOpen {
            item,
            target,
            token,
            state: None,
            error: None,
            waveform: PlayerWaveform::new(),
            loading: true,
            retrying: false,
            pending: None,
            revision: 0,
            queued_seek: None,
            load_revision: 0,
        });

        self.player_ticker = Some(Ticker::every(ctx, POLL_MS, || Msg::PlayerPoll));

        self.global.take_player(
            target,
            ctx.link()
                .callback(move |response| Msg::PlayerRestored(token, response)),
        );

        true
    }

    /// Take the answer restoring a player asked for. Nothing running there
    /// any more reads as a clean, empty player rather than a reason to load
    /// the file itself back onto it.
    pub(super) fn player_restored(
        &mut self,
        ctx: &Context<Self>,
        token: u64,
        response: api::TakePlayerResponse,
    ) -> bool {
        let Some(player) = &mut self.player else {
            return false;
        };
        if player.token != token {
            return false;
        }
        player.loading = false;

        if response.player.is_none() {
            self.player_found_empty = Some((player.item, player.target));
            self.player = None;
            self.player_ticker = None;
            self.global.set_player_feed(None);
            return true;
        }

        self.apply_player_state(ctx, token, response)
    }

    /// Shut the player and unload its channel, so a channel never keeps a
    /// stray transient player after nobody is watching it. Does not touch
    /// the window itself -- see [`WindowManager::close_window`] for that.
    pub(super) fn close_player(&mut self) -> bool {
        let Some(player) = self.player.take() else {
            return false;
        };

        self.player_ticker = None;
        self.global.set_player_loading(None);
        self.global.set_player_feed(None);

        self.global.control_take_player(
            player.target,
            api::TakePlayerCommand::Unload,
            player.load_revision,
            Callback::noop(),
        );

        true
    }

    /// Ask the open player's channel what it is doing now.
    pub(super) fn poll_player(&mut self, ctx: &Context<Self>) -> bool {
        let Some(player) = &self.player else {
            return false;
        };
        if player.loading || player.pending.is_some() {
            return false;
        }

        let Some(ticker) = &mut self.player_ticker else {
            return false;
        };

        if !ticker.claim() {
            return false;
        }

        let target = player.target;
        let token = player.token;
        let revision = player.revision;

        self.global.take_player(
            target,
            ctx.link()
                .callback(move |response| Msg::PlayerState(token, revision, response)),
        );

        false
    }

    /// Play, pause or restart the open player.
    pub(super) fn control_player(
        &mut self,
        ctx: &Context<Self>,
        command: api::TakePlayerCommand,
    ) -> bool {
        let Some(player) = &mut self.player else {
            return false;
        };

        let Some(revision) = player.begin_command(command) else {
            return false;
        };

        let target = player.target;
        let token = player.token;
        let load_revision = player.load_revision;

        self.global.control_take_player(
            target,
            command,
            load_revision,
            ctx.link()
                .callback(move |response| Msg::PlayerControlled(token, revision, response)),
        );

        true
    }

    /// Take the answer a destination move asked for. A refused move (the
    /// destination has gone, or the load it answered to was superseded)
    /// leaves the running player exactly where it actually is: `from`, not
    /// wherever it was optimistically pointed while the move was in flight.
    /// The response describes `to`, which a refusal never touched, so it is
    /// not applied as this player's state here -- the next regular poll,
    /// now aimed back at `from`, settles on the truth instead.
    pub(super) fn player_moved(
        &mut self,
        ctx: &Context<Self>,
        token: u64,
        from: api::TrackTarget,
        response: api::TakePlayerResponse,
    ) -> bool {
        let Some(player) = &mut self.player else {
            return false;
        };
        if player.token != token {
            return false;
        }
        player.loading = false;
        self.global.set_player_loading(None);

        if let Some(error) = response.error {
            let Some(player) = &mut self.player else {
                return false;
            };
            player.target = from;
            player.error = Some(error);
            let item = player.item;

            let id = self.find_or_create(WindowKind::Player);
            if let Some(ui) = self.ui_mut(id) {
                ui.player_target = Some(from);
            }
            self.persist_dirty();
            self.mark_take_problem(item, Some(error));

            return true;
        }

        self.apply_player_state(ctx, token, response)
    }

    pub(super) fn player_loaded(
        &mut self,
        ctx: &Context<Self>,
        token: u64,
        response: api::TakePlayerResponse,
    ) -> bool {
        let Some(player) = &mut self.player else {
            return false;
        };
        if player.token != token {
            return false;
        }
        player.loading = false;
        let ready = response.error.is_none() && response.player.is_some();
        self.apply_player_state(ctx, token, response);
        if ready {
            self.control_player(ctx, api::TakePlayerCommand::Play);
        } else {
            if let Some(player) = &mut self.player {
                player.retrying = false;
            }
            self.global.set_player_loading(None);
        }
        true
    }

    pub(super) fn player_controlled(
        &mut self,
        ctx: &Context<Self>,
        token: u64,
        revision: u64,
        response: api::TakePlayerResponse,
    ) -> bool {
        let Some(player) = &mut self.player else {
            return false;
        };
        if player.token != token || player.revision != revision {
            return false;
        }
        player.pending = None;
        player.retrying = false;
        let queued = player.queued_seek.take();
        self.global.set_player_loading(None);
        self.apply_player_state(ctx, token, response);
        if let Some(frame) = queued
            && self
                .player
                .as_ref()
                .is_some_and(|player| player.token == token)
        {
            self.control_player(ctx, api::TakePlayerCommand::Seek(frame));
        }
        true
    }

    pub(super) fn player_polled(
        &mut self,
        ctx: &Context<Self>,
        token: u64,
        revision: u64,
        response: api::TakePlayerResponse,
    ) -> bool {
        let Some(player) = &self.player else {
            return false;
        };
        if player.token != token {
            return false;
        }
        if let Some(ticker) = &mut self.player_ticker {
            ticker.release();
        }
        if !player.accepts_poll(token, revision) {
            return false;
        }
        self.apply_player_state(ctx, token, response)
    }

    /// Take one answer about the open player, unless it is a late one from a
    /// player that already closed or was replaced. Playback starts on its
    /// own the moment loading is confirmed, so choosing "Play" on the take's
    /// menu is not a two-step "load, then play". With play through on, an
    /// answer saying the take just played to its end loads the playlist's
    /// next row, see [`ended`].
    pub(super) fn apply_player_state(
        &mut self,
        ctx: &Context<Self>,
        token: u64,
        response: api::TakePlayerResponse,
    ) -> bool {
        let Some(player) = &self.player else {
            return false;
        };

        if player.token != token {
            return false;
        }

        let finished = ended(player.state.as_ref(), response.player.as_ref());
        let item = player.item;

        // A poll answers (None, None) for as long as nothing is attached --
        // which is also the shape of the answer the moment a load failed and
        // stayed failed. Only a response actually carrying something, one way
        // or the other, gets to say what the error is; otherwise the next
        // poll after a load failure would silently clear it again.
        let answered = response.player.is_some() || response.error.is_some();

        // Adopt the feed the load actually answers with -- an explicit
        // choice made from another view, or the server's own default when
        // nobody had chosen one -- so every view sharing this session agrees
        // on it rather than one silently overwriting what another just set.
        if let Some(state) = &response.player {
            let differs = self
                .aim_of(WindowKind::Player, |ui| {
                    Some(ui.player_feed != state.insertion)
                })
                .unwrap_or(false);

            if differs {
                let id = self.find_or_create(WindowKind::Player);
                if let Some(ui) = self.ui_mut(id) {
                    ui.player_feed = state.insertion;
                }
                self.persist_dirty();
            }
        }

        let Some(player) = &mut self.player else {
            return false;
        };

        if let Some(state) = &response.player {
            player.load_revision = state.revision;
        }

        player.state = response.player;

        // Publish where this player feeds, so a lane recording the same
        // channel can say whether it is able to hear it at all.
        self.global.set_player_feed(
            player
                .state
                .as_ref()
                .map(|state| (player.target, state.insertion)),
        );

        if answered {
            player.error = response.error;
        }

        let problem = answered.then_some(player.error).flatten();

        if finished
            && self.play_through()
            && let Some(next) = self.playlist_after(item)
        {
            return self.load_from_playlist(ctx, next);
        }

        if answered {
            self.mark_take_problem(item, problem);
        }

        self.want_player_peaks(ctx);

        true
    }

    /// Keep the take's shared problem mark in step with what the player just
    /// learned about it. This goes through the same
    /// [`crate::state::Global::report_recording_problem`] a rebuild, check or
    /// repair refusal does, so the tracks lane's mark and this player's own
    /// error box agree on which takes are broken, and a retry that hits the
    /// identical failure logs it once rather than again.
    fn mark_take_problem(&self, item: PlayerItem, error: Option<api::TakePlayerError>) {
        let Some((recording_id, _)) = self.item_recording(item) else {
            return;
        };

        let Some(message) = error else {
            self.global.clear_recording_problem(recording_id);
            return;
        };

        let message = self
            .l10n
            .text(Self::take_player_guidance(message))
            .to_string();
        if self
            .global
            .report_recording_problem(recording_id, message.clone())
        {
            self.errors.emit(Error::new(Message::PlayingTake, message));
        }
    }

    pub(super) fn take_player_guidance(error: api::TakePlayerError) -> &'static str {
        match error {
            api::TakePlayerError::Missing => "tracks-take-player-error-missing",
            api::TakePlayerError::Busy => "tracks-take-player-error-busy",
            api::TakePlayerError::Unreadable => "tracks-take-player-error-unreadable",
            api::TakePlayerError::NoAudio => "tracks-take-player-error-no-audio",
            api::TakePlayerError::UnsupportedChannels => "tracks-take-player-error-channels",
            api::TakePlayerError::TooLong => "tracks-take-player-error-too-long",
            api::TakePlayerError::Failed => "tracks-take-player-error-failed",
        }
    }

    /// Whether the player window's play through switch is on.
    fn play_through(&self) -> bool {
        self.aim_of(WindowKind::Player, |ui| Some(ui.play_through))
            .unwrap_or(true)
    }

    /// Whether the player window keeps its playlist out of sight.
    fn playlist_hidden(&self) -> bool {
        self.aim_of(WindowKind::Player, |ui| Some(ui.playlist_hidden))
            .unwrap_or(false)
    }

    /// Show or hide the playlist, and write the row.
    pub(super) fn set_playlist_shown(&mut self, shown: bool) -> bool {
        let id = self.find_or_create(WindowKind::Player);

        let Some(ui) = self.ui_mut(id) else {
            return false;
        };

        if ui.playlist_hidden == !shown {
            return false;
        }

        ui.playlist_hidden = !shown;
        self.persist_dirty();
        true
    }

    /// Switch play through on or off, and write the row.
    pub(super) fn set_play_through(&mut self, on: bool) -> bool {
        let id = self.find_or_create(WindowKind::Player);

        let Some(ui) = self.ui_mut(id) else {
            return false;
        };

        if ui.play_through == on {
            return false;
        }

        ui.play_through = on;
        self.persist_dirty();
        true
    }

    /// The first row after `item` on the playlist that can still be played:
    /// its take or recording is still there, and there is a channel to play
    /// it into. `None` at the last row, and for an item not listed at all.
    fn playlist_after(&self, item: PlayerItem) -> Option<PlayerItem> {
        let playlist = self.aim_of(WindowKind::Player, |ui| Some(ui.playlist.clone()))?;
        let at = playlist.iter().position(|listed| *listed == item)?;

        playlist[at + 1..]
            .iter()
            .copied()
            .find(|&next| self.playable(next))
    }

    /// The last row before `item` on the playlist that can still be played,
    /// as [`Self::playlist_after`] looks forward.
    fn playlist_before(&self, item: PlayerItem) -> Option<PlayerItem> {
        let playlist = self.aim_of(WindowKind::Player, |ui| Some(ui.playlist.clone()))?;
        let at = playlist.iter().position(|listed| *listed == item)?;

        playlist[..at]
            .iter()
            .rev()
            .copied()
            .find(|&previous| self.playable(previous))
    }

    fn playable(&self, item: PlayerItem) -> bool {
        self.item_file(item).is_some() && self.effective_player_target(item).is_some()
    }

    /// The take player's own window body, laid out the way the other windows
    /// lay theirs out: the transport and its clock first, the waveform you
    /// scrub on, which take is loaded and where its file is, and the channel
    /// it plays into as a labelled row. A short note stands in for all of it
    /// when nothing is loaded.
    pub(super) fn player_body(&self, ctx: &Context<Self>, id: api::WindowId) -> Html {
        let toolbar = self.player_toolbar(ctx, id);
        let playlist = (!self.playlist_hidden()).then(|| self.playlist_view(ctx));

        let Some(player) = &self.player else {
            return html! {
                <div class={class::PLAYER_PAGE}>
                    {toolbar}
                    <div class={class::PLAYER_EMPTY}><icon name="play" /><p>{self.l10n.text("tracks-take-player-empty")}</p></div>
                    {playlist}
                </div>
            };
        };

        let link = ctx.link();

        let track = match player.item {
            PlayerItem::Take(snippet_id) => {
                let tracks = self.global.tracks();
                let tracks = tracks.borrow();

                tracks.values().find_map(|track| {
                    track.snippets.get(&snippet_id)?;
                    Some((track_label(&self.global, track), track.style.color))
                })
            }
            PlayerItem::Recording(_) => None,
        };

        let (recording_id, live) = match self.item_recording(player.item) {
            Some((id, live)) => (Some(id), live),
            None => (None, false),
        };

        let recordings = self.global.recordings();
        let recordings = recordings.borrow();
        let recording = recording_id.and_then(|id| recordings.get(&id));

        let label = match player.item {
            PlayerItem::Take(_) => track,
            PlayerItem::Recording(_) => {
                recording.map(|r| (synced_recording_name(&self.l10n, r), api::Color::EMPTY))
            }
        };

        let title = recording.map(|r| r.file.clone()).unwrap_or_default();
        let shown = recording
            .map(|r| synced_recording_name(&self.l10n, r))
            .unwrap_or_default();
        let rate_note = recording.map(|r| self.rate_note(r)).unwrap_or_default();

        let playing = player.state.as_ref().is_some_and(|s| s.playing);
        // A take that loaded but turned out to hold no audio (see
        // `player_waveform_view`) offers nothing to transport across, so the
        // controls stay unavailable right alongside its persistent notice.
        let no_audio = player.state.as_ref().is_some_and(|s| s.frames == 0) && !live;
        let not_ready = player.state.is_none() || no_audio;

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

        let loading = player.loading;
        let pending = player.pending.is_some();
        let play_busy = loading
            || matches!(
                player.pending,
                Some(api::TakePlayerCommand::Play | api::TakePlayerCommand::Stop)
            );
        let restart_busy = matches!(player.pending, Some(api::TakePlayerCommand::Restart));
        let command = if playing {
            api::TakePlayerCommand::Stop
        } else {
            api::TakePlayerCommand::Play
        };
        let play_label = self.l10n.text(if playing {
            "tracks-take-player-stop"
        } else {
            "player-play"
        });
        let named = label.as_ref().is_some_and(|(name, _)| !name.is_empty());
        let previous = self.playlist_before(player.item);
        let next = self.playlist_after(player.item);
        let skip = |to: Option<PlayerItem>, icon: &'static str, test: &'static str, key: &str| {
            let off = to.is_none() || loading;
            let label = self.l10n.text(key);
            html! {
                <sockel::Button class={classes!(off.then_some(class::DISABLED))} icon={player_icon(icon, false)} disabled={off} testid={test} title={label.clone()} label={label} onclick={link.batch_callback(move |_: MouseEvent| to.map(Msg::PlaylistLoad))} />
            }
        };
        let onkeydown = link.batch_callback(move |e: KeyboardEvent| {
            if e.key() != " " || e.default_prevented() || !player_takes_space(&e) {
                return None;
            }

            e.prevent_default();
            (!e.repeat() && !not_ready && !pending).then_some(Msg::PlayerControl(command))
        });

        html! {
            <div class={class::PLAYER_PAGE} tabindex="-1" {onkeydown}>
                {toolbar}
                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::INSET)}>
                    <data class={class::PLAYER_TITLE} data-test="take-player-recording" value={title} title={recording.map(|r| self.take_path(r))}>
                        if let Some((name, color)) = label.filter(|(name, _)| !name.is_empty()) {
                            <strong class={class::PLAYER_TRACK} data-test="take-player-name">
                                if color != api::Color::EMPTY { <Swatch {color} label={name.clone()} /> }
                                {name}
                            </strong>
                        }
                        if !named {
                            <span class={classes!(class::PLAYER_FILE, class::PRIMARY)}>{shown}</span>
                        }
                    </data>
                </div>
                {self.player_waveform_view(ctx)}
                <div class={sockel::ToolbarProps { band: true, ..Default::default() }.classes()}>
                    {skip(previous, "chevron-double-left", "take-player-previous", "tracks-take-player-previous")}
                    <button type="button" class={classes!(sockel::class::BUTTON, sockel::class::ICON, (not_ready || pending).then_some(class::DISABLED))} disabled={not_ready || pending} aria-busy={restart_busy.to_string()} data-test="take-player-restart" title={self.l10n.text("tracks-take-player-restart")} aria-label={self.l10n.text("tracks-take-player-restart")} onclick={link.callback(|_: MouseEvent| Msg::PlayerControl(api::TakePlayerCommand::Restart))}>
                        {player_icon("backward", restart_busy)}
                    </button>
                    <button type="button" class={classes!(sockel::class::BUTTON, sockel::class::ICON, sockel::class::PRIMARY, class::PLAYER_TOGGLE, (not_ready || pending).then_some(class::DISABLED))} disabled={not_ready || pending} aria-busy={play_busy.to_string()} aria-pressed={playing.to_string()} aria-label={play_label.clone()} title={play_label} data-test="take-player-play" onclick={link.callback(move |_: MouseEvent| Msg::PlayerControl(command))}>
                        {player_icon(if playing { "pause" } else { "play" }, play_busy)}
                    </button>
                    {skip(next, "chevron-double-right", "take-player-next", "tracks-take-player-next")}
                    <readout class={class::PLAYER_CLOCK} data-test="take-player-position" title={self.l10n.text("tracks-take-player-position")}>
                        {timecode(elapsed)}<span>{" / "}{timecode(duration)}</span>
                    </readout>
                    {self.player_zoom_view(ctx)}
                </div>
                {rate_note}
                if let Some((recording_id, _)) = self.item_recording(player.item) {
                    <crate::ui::RecordingProgress {recording_id} />
                }
                {playlist}
            </div>
        }
    }

    /// The player's menus, portalled into its window's band: where the loaded
    /// recording lives, where it plays into, and whether the playlist shows
    /// and plays through.
    fn player_toolbar(&self, ctx: &Context<Self>, id: api::WindowId) -> Html {
        let link = ctx.link();
        let player = self.player.as_ref();

        let mut items = Vec::new();

        if let Some(player) = player {
            items.push(RelatedItem {
                test: "take-player-file",
                icon: "document",
                tooltip: self.l10n.text("player-file-hint").into(),
                label: Some(self.l10n.text("player-file").into()),
                opens: true,
                disabled: self.item_recording(player.item).is_none(),
                node_ref: self.player_file_anchor.clone(),
                onpress: link.callback(|_: MouseEvent| Msg::PlayerMenu(Some(PlayerMenu::File))),
                ..Default::default()
            });

            let deaf = self.feed_deaf(player.target, player.feed());

            items.push(RelatedItem {
                test: "take-player-output",
                class: classes!(deaf.then_some(class::PLAYER_OUTPUT_DEAF)),
                icon: if deaf {
                    "exclamation-triangle"
                } else {
                    "speaker-wave"
                },
                tooltip: self.l10n.text("player-output-hint").into(),
                label: Some(self.output_label(player).into()),
                opens: true,
                busy: player.loading || player.pending.is_some(),
                node_ref: self.player_output_anchor.clone(),
                onpress: link.callback(|_: MouseEvent| Msg::PlayerMenu(Some(PlayerMenu::Output))),
                ..Default::default()
            });
        }

        let shown = !self.playlist_hidden();

        items.push(RelatedItem {
            test: "take-playlist-toggle",
            icon: "queue-list",
            tooltip: self.l10n.text("take-playlist-toggle-hint").into(),
            label: Some(self.l10n.text("take-playlist").into()),
            pressed: Some(shown),
            onpress: link.callback(move |_: MouseEvent| Msg::PlaylistShown(!shown)),
            ..Default::default()
        });

        let through = self.play_through();

        items.push(RelatedItem {
            test: "take-playlist-play-through",
            icon: "forward",
            tooltip: self.l10n.text("take-playlist-play-through-hint").into(),
            label: Some(self.l10n.text("take-playlist-play-through").into()),
            pressed: Some(through),
            onpress: link.callback(move |_: MouseEvent| Msg::PlaylistPlayThrough(!through)),
            ..Default::default()
        });

        html! {
            <>
                <RelatedToolbar
                    label={self.l10n.text("player-menus-label")}
                    host={self.page_menus(id)}
                    {items}
                />
                {self.player_menu_view(ctx)}
            </>
        }
    }

    /// What the output button reads: the channel, then where along it.
    fn output_label(&self, player: &PlayerOpen) -> String {
        let target = player_choices(&self.global, &self.l10n)
            .into_iter()
            .find(|choice| choice.value == player.target)
            .map(|choice| choice.label.to_string())
            .unwrap_or_default();

        let feed = player.feed().to_tap();

        let feed = insertion_choices(&self.l10n, [feed])
            .into_iter()
            .next()
            .map(|choice| choice.label.to_string())
            .unwrap_or_default();

        format!("{target} \u{b7} {feed}")
    }

    fn player_menu_view(&self, ctx: &Context<Self>) -> Html {
        let (Some(menu), Some(player)) = (self.player_menu, self.player.as_ref()) else {
            return Html::default();
        };

        let link = ctx.link();
        let on_close = link.callback(|()| Msg::PlayerMenu(None));

        match menu {
            PlayerMenu::File => {
                let recordings = self.global.recordings();
                let recordings = recordings.borrow();

                let Some(recording) = self
                    .item_recording(player.item)
                    .and_then(|(id, _)| recordings.get(&id))
                else {
                    return Html::default();
                };

                let path = self.take_path(recording);
                let recording_id = recording.id;
                let global = self.global.clone();

                html! {
                    <ContextMenu
                        icon="document"
                        prompt={self.l10n.text("player-file")}
                        anchor={self.player_file_anchor.clone()}
                        {on_close}
                    >
                        <menu-group>
                            <sockel::MenuItem
                                testid="take-player-copy-path"
                                title={self.l10n.text("tracks-take-copy-path")}
                                onclick={link.callback(move |_: MouseEvent| {
                                    crate::ui::copy(&path);
                                    Msg::PlayerMenu(None)
                                })}
                                icon={html! { <icon name="clipboard-document" class={class::MENU_GLYPH} aria-hidden="true" /> }}
                            >
                                {self.l10n.text("player-copy-location")}
                            </sockel::MenuItem>
                            <sockel::MenuItem
                                testid="take-player-reveal"
                                title={self.l10n.text("tracks-take-reveal")}
                                onclick={link.callback(move |_: MouseEvent| {
                                    global.reveal_take_with_callback(recording_id, Callback::noop());
                                    Msg::PlayerMenu(None)
                                })}
                                icon={html! { <icon name="folder-open" class={class::MENU_GLYPH} aria-hidden="true" /> }}
                            >
                                {self.l10n.text("player-show-folder")}
                            </sockel::MenuItem>
                        </menu-group>
                    </ContextMenu>
                }
            }
            PlayerMenu::Output => {
                let loading = player.loading;
                let pending = player.pending.is_some();
                let deaf = self.feed_deaf(player.target, player.feed());

                html! {
                    <ContextMenu
                        icon="speaker-wave"
                        prompt={self.l10n.text("tracks-take-player-target")}
                        anchor={self.player_output_anchor.clone()}
                        {on_close}
                    >
                        <menu-item class={class::MENU_FORM}>
                            <RoutePicker<api::TrackTarget>
                                target={player.target}
                                target_aria={self.l10n.text("tracks-take-player-target")}
                                targets={player_choices(&self.global, &self.l10n)}
                                target_prompt={self.l10n.text("tracks-take-player-target")}
                                target_test="take-player-bus"
                                ontarget={link.callback(Msg::SetPlayerTarget)}
                                point={player.feed()}
                                point_prompt={self.l10n.text("tracks-take-player-feed")}
                                point_test="take-player-feed"
                                onpoint={link.callback(Msg::SetPlayerFeed)}
                                disabled={loading || pending}
                                class={class::FILL} />
                        </menu-item>
                        if deaf {
                            <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Stretch, nowrap: true, ..Default::default() }.classes(), class::PLAYER_DEAF)} data-test="take-player-feed-deaf">
                                <icon name="exclamation-triangle" class={class::PLAYER_DEAF_ICON} aria-hidden="true" />
                                <span>{self.l10n.text("tracks-take-player-feed-deaf")}</span>
                                <Help text={self.l10n.text("tracks-take-player-feed-deaf-detail")} />
                            </div>
                        }
                    </ContextMenu>
                }
            }
        }
    }

    /// Put a take or recording on the player's playlist, at its end, unless it
    /// is already on it. Reports whether the list changed; writing the row is
    /// the caller's.
    pub(super) fn add_to_playlist(&mut self, item: PlayerItem) -> bool {
        if self
            .aim_of(WindowKind::Player, |ui| Some(ui.playlist.contains(&item)))
            .unwrap_or(false)
        {
            return false;
        }

        let id = self.find_or_create(WindowKind::Player);

        let Some(ui) = self.ui_mut(id) else {
            return false;
        };

        ui.playlist.push(item);
        true
    }

    /// Put `carried` where `onto` stands on the playlist, pushing `onto` and
    /// everything after it down when moving up the list, and up when moving
    /// down, and write the row.
    pub(super) fn move_in_playlist(&mut self, carried: PlayerItem, onto: PlayerItem) -> bool {
        let Some(to) = self.aim_of(WindowKind::Player, |ui| {
            ui.playlist.iter().position(|listed| *listed == onto)
        }) else {
            return false;
        };

        self.place_in_playlist(carried, to)
    }

    /// Move an entry `step` places along the playlist, stopping at its ends,
    /// and write the row.
    pub(super) fn step_in_playlist(&mut self, item: PlayerItem, step: isize) -> bool {
        let Some((at, len)) = self.aim_of(WindowKind::Player, |ui| {
            Some((
                ui.playlist.iter().position(|listed| *listed == item)?,
                ui.playlist.len(),
            ))
        }) else {
            return false;
        };

        let to = at.saturating_add_signed(step).min(len.saturating_sub(1));
        self.place_in_playlist(item, to)
    }

    fn place_in_playlist(&mut self, item: PlayerItem, to: usize) -> bool {
        let Some(id) = self.find(WindowKind::Player) else {
            return false;
        };

        let Some(ui) = self.ui_mut(id) else {
            return false;
        };

        let Some(from) = ui.playlist.iter().position(|listed| *listed == item) else {
            return false;
        };

        if from == to || to >= ui.playlist.len() {
            return false;
        }

        let item = ui.playlist.remove(from);
        ui.playlist.insert(to, item);
        self.persist_dirty();
        true
    }

    /// Focus the row just moved from the keyboard, now that it stands in its
    /// new place.
    pub(super) fn refocus_playlist_row(&mut self) {
        let Some(item) = self.playlist_refocus.take() else {
            return;
        };

        let found = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| {
                document
                    .query_selector(&format!(
                        "[data-test='take-playlist-row'][data-item='{item}'] > .livemix-take-playlist-load"
                    ))
                    .ok()
                    .flatten()
            })
            .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok());

        if let Some(element) = found {
            let _ = element.focus();
        }
    }

    /// Take an entry off the player's playlist, and write the row.
    pub(super) fn remove_from_playlist(&mut self, item: PlayerItem) -> bool {
        let Some(id) = self.find(WindowKind::Player) else {
            return false;
        };

        let listed = self
            .windows
            .get(&id)
            .is_some_and(|window| window.ui.playlist.contains(&item));

        if !listed {
            return false;
        }

        if let Some(ui) = self.ui_mut(id) {
            ui.playlist.retain(|listed| *listed != item);
        }

        self.persist_dirty();
        true
    }

    /// Load one row of the playlist into the player, the same way Play on
    /// the take's own menu does: onto the channel the player would choose,
    /// playing as soon as it is loaded.
    pub(super) fn load_from_playlist(&mut self, ctx: &Context<Self>, item: PlayerItem) -> bool {
        let Some(target) = self.effective_player_target(item) else {
            return false;
        };

        self.open_player(ctx, item, target)
    }

    /// The playlist: a heading counting the entries and their length, one
    /// row per take or recording with the loaded one marked, a row whose take
    /// or recording has gone kept but no longer loadable, and the ghost at its
    /// foot adding whatever is loaded now when that is not listed yet.
    fn playlist_view(&self, ctx: &Context<Self>) -> Html {
        let playlist = self
            .aim_of(WindowKind::Player, |ui| Some(ui.playlist.clone()))
            .unwrap_or_default();

        let loaded = self.player.as_ref().map(|player| player.item);

        let total = playlist
            .iter()
            .filter_map(|&item| self.playlist_entry(item))
            .map(|entry| entry.length)
            .sum::<f64>();

        let rows = playlist
            .iter()
            .enumerate()
            .map(|(index, &item)| self.playlist_row(ctx, index, item, loaded == Some(item)))
            .collect::<Vec<_>>();

        let add = loaded.filter(|item| !playlist.contains(item)).map(|_| {
            html! {
                <button
                    type="button"
                    class={class::TAKE_PLAYLIST_ADD}
                    data-test="take-playlist-add"
                    title={self.l10n.text("take-playlist-add")}
                    onclick={ctx.link().callback(|_: MouseEvent| Msg::PlaylistAddLoaded)}
                >
                    <icon name="plus" />
                </button>
            }
        });

        html! {
            <section class={class::PLAYER_PLAYLIST}>
                {SectionHead {
                    title: html! { {self.l10n.text("take-playlist")} },
                    detail: (!playlist.is_empty()).then(|| html! {
                        {self.l10n.msg(
                            "take-playlist-summary",
                            &args([
                                ("count", Value::from(playlist.len())),
                                ("length", Value::from(timecode(total))),
                            ]),
                        )}
                    }),
                    actions: Html::default(),
                    test: None,
                    inset: true,
                }.render()}
                if playlist.is_empty() {
                    <p class={class::TAKE_PLAYLIST_EMPTY} data-test="take-playlist-empty">
                        {self.l10n.text("take-playlist-empty")}
                    </p>
                }
                <ol class={class::TAKE_PLAYLIST} data-test="take-playlist">
                    {for rows}
                </ol>
                {add}
            </section>
        }
    }

    /// What a playlist row says about its take or recording, or nothing when
    /// it has gone. A take reads as its track and where it starts on the
    /// timeline; a recording reads as the library names it.
    fn playlist_entry(&self, item: PlayerItem) -> Option<PlaylistEntry> {
        let rate = match self.samples.samples().borrow().sample_rate() {
            0 => 48_000.0,
            rate => f64::from(rate),
        };

        let tracks = self.global.tracks();
        let tracks = tracks.borrow();
        let recordings = self.global.recordings();
        let recordings = recordings.borrow();

        match item {
            PlayerItem::Take(snippet_id) => {
                let (track, snippet) = tracks
                    .values()
                    .find_map(|track| Some((track, track.snippets.get(&snippet_id)?)))?;

                Some(PlaylistEntry {
                    name: track_label(&self.global, track),
                    color: track.style.color,
                    at: Some(snippet.at as f64 / rate),
                    end: snippet.end() as f64 / rate,
                    length: snippet.len() as f64 / rate,
                    file: recordings
                        .get(&snippet.recording_id())
                        .map(|recording| recording.file.clone()),
                })
            }
            PlayerItem::Recording(recording_id) => {
                let recording = recordings.get(&recording_id)?;
                let length = recording.frames as f64 / f64::from(recording.rate.max(1));

                Some(PlaylistEntry {
                    name: synced_recording_name(&self.l10n, recording),
                    color: api::Color::EMPTY,
                    at: None,
                    end: length,
                    length,
                    file: Some(recording.file.clone()),
                })
            }
        }
    }

    /// One row of the playlist: its place on the list, or the play mark on
    /// the loaded one, then its name and length, and the press that takes it
    /// off the list, shown while the row is hovered.
    fn playlist_row(
        &self,
        ctx: &Context<Self>,
        index: usize,
        item: PlayerItem,
        current: bool,
    ) -> Html {
        let link = ctx.link();
        let loading = current
            && self
                .player
                .as_ref()
                .is_some_and(|player| player.loading || self.global.player_loading().is_some());

        let remove = html! {
            <button
                type="button"
                class={class::TAKE_PLAYLIST_REMOVE}
                data-test="take-playlist-remove"
                title={self.l10n.text("take-playlist-remove")}
                aria-label={self.l10n.text("take-playlist-remove")}
                onclick={link.callback(move |e: MouseEvent| {
                    e.stop_propagation();
                    Msg::PlaylistRemove(item)
                })}
            >
                <icon name="x-mark" />
            </button>
        };

        let carried = self.playlist_dragging == Some(item);
        let landing = self.playlist_landing == Some(item)
            && self.playlist_dragging.is_some_and(|held| held != item);

        let row_class = classes!(
            class::TAKE_PLAYLIST_ROW,
            current.then_some(class::SELECTED),
            carried.then_some(class::DRAGGING),
            landing.then_some(class::DROP_TARGET),
        );

        let hint = self.l10n.text("take-playlist-reorder-hint");

        let ondragstart = link.callback(move |e: DragEvent| {
            if let Some(transfer) = e.data_transfer() {
                transfer.set_effect_allowed("move");
                let _ = transfer.set_data("text/plain", "playlist");
            }

            Msg::PlaylistDrag(Some(item))
        });
        let ondragend = link.callback(|_: DragEvent| Msg::PlaylistDrag(None));
        let ondragover = link.callback(move |e: DragEvent| {
            e.prevent_default();
            Msg::PlaylistDragOver(Some(item))
        });
        let ondragleave = link.callback(|_: DragEvent| Msg::PlaylistDragOver(None));
        let ondrop = link.callback(move |e: DragEvent| {
            e.prevent_default();
            Msg::PlaylistDropOn(item)
        });
        let onkeydown = link.batch_callback(move |e: KeyboardEvent| {
            let step = match e.key().as_str() {
                "ArrowUp" if e.alt_key() => -1,
                "ArrowDown" if e.alt_key() => 1,
                _ => return None,
            };

            e.prevent_default();
            Some(Msg::PlaylistStep(item, step))
        });

        let marker = html! {
            <span class={class::TAKE_PLAYLIST_MARKER}>
                if current {
                    {player_icon("play", loading)}
                } else {
                    {index + 1}
                }
            </span>
        };

        let Some(entry) = self.playlist_entry(item) else {
            let gone = match item {
                PlayerItem::Take(_) => "take-playlist-gone",
                PlayerItem::Recording(_) => "take-playlist-recording-gone",
            };

            return html! {
                <li
                    class={row_class}
                    data-test="take-playlist-row"
                    data-item={item.to_string()}
                    key={item.to_string()}
                    draggable="true"
                    aria-description={hint.clone()}
                    title={hint}
                    {ondragstart}
                    {ondragend}
                    {ondragover}
                    {ondragleave}
                    {ondrop}
                >
                    <span class={class::TAKE_PLAYLIST_LOAD} tabindex="0" {onkeydown}>
                        {marker}
                        <span class={class::TAKE_PLAYLIST_GONE}>{self.l10n.text(gone)}</span>
                    </span>
                    {remove}
                </li>
            };
        };

        let span_title = match entry.at {
            Some(at) => self.l10n.msg(
                "take-playlist-span",
                &args([("from", timecode(at)), ("to", timecode(entry.end))]),
            ),
            None => entry.file.clone().unwrap_or_default(),
        };

        html! {
            <li
                class={row_class}
                data-test="take-playlist-row"
                data-item={item.to_string()}
                data-file={entry.file.clone()}
                aria-current={current.then_some("true")}
                aria-busy={loading.to_string()}
                key={item.to_string()}
                draggable="true"
                aria-description={hint.clone()}
                title={match &entry.file {
                    Some(file) => format!("{file}\n{hint}"),
                    None => hint.to_string(),
                }}
                {ondragstart}
                {ondragend}
                {ondragover}
                {ondragleave}
                {ondrop}
            >
                <button type="button" class={class::TAKE_PLAYLIST_LOAD} data-test="take-playlist-load" disabled={loading} aria-busy={loading.to_string()} {onkeydown} onclick={link.callback(move |_: MouseEvent| Msg::PlaylistLoad(item))}>
                    {marker}
                    <div class={ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes()}>
                        if entry.color != api::Color::EMPTY {
                            <Swatch color={entry.color} />
                        }
                        <span class={class::TAKE_PLAYLIST_TITLE}>{entry.name}</span>
                        if let Some(at) = entry.at {
                            <span class={class::TAKE_PLAYLIST_AT}>
                                {self.l10n.msg("take-playlist-at", &args([("at", timecode(at))]))}
                            </span>
                        }
                    </div>
                    <span class={class::TAKE_PLAYLIST_LENGTH} data-test="take-playlist-span" title={span_title}>
                        {timecode(entry.length)}
                    </span>
                </button>
                {remove}
            </li>
        }
    }
}

/// What a playlist row shows for a take or recording that is still there.
struct PlaylistEntry {
    name: String,
    color: api::Color,
    /// Where a take starts on the timeline; a recording has no place there.
    at: Option<f64>,
    end: f64,
    length: f64,
    file: Option<String>,
}

/// Whether two answers in a row say the take played to its end: the one
/// before was playing somewhere short of the end, and this one has stopped at
/// it. Asking the earlier answer to be short of the end keeps a late answer
/// from before Play on a finished take, which still reads as stopped at the
/// end, from counting as the take ending again. Pause never counts, since it
/// stops short of the end.
fn ended(before: Option<&api::TakePlayerState>, now: Option<&api::TakePlayerState>) -> bool {
    let (Some(before), Some(now)) = (before, now) else {
        return false;
    };

    before.playing
        && before.position < before.frames
        && !now.playing
        && now.frames > 0
        && now.position >= now.frames
}

/// Whether a space bar pressed inside the Player plays or pauses it: not in a
/// field, and not on a control the space bar presses, except a playlist row,
/// whose load is an Enter or a click.
fn player_takes_space(e: &KeyboardEvent) -> bool {
    if e.ctrl_key() || e.meta_key() || e.alt_key() || is_field(e.target()) {
        return false;
    }

    let row = e
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|element| {
            element
                .class_name()
                .split_whitespace()
                .any(|class| class == class::TAKE_PLAYLIST_LOAD)
        });

    row || !is_pressing(e.target())
}

fn player_icon(name: &'static str, busy: bool) -> Html {
    html! { <icon name={if busy { "arrow-path" } else { name }} class={classes!(busy.then_some(class::ACTION_SPINNER))} aria-hidden="true" /> }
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

#[cfg(test)]
mod tests {
    use super::{PlayerItem, PlayerOpen, PlayerWaveform, WindowManager, ended};

    fn open() -> PlayerOpen {
        PlayerOpen {
            item: PlayerItem::Recording(api::RecordingId::new(1)),
            target: api::TrackTarget::Bus {
                id: api::BusId::new(2),
            },
            token: 7,
            state: None,
            error: None,
            waveform: PlayerWaveform::default(),
            loading: true,
            retrying: false,
            pending: None,
            revision: 0,
            queued_seek: None,
            load_revision: 0,
        }
    }

    #[test]
    fn a_poll_cannot_finish_a_load_or_overwrite_a_newer_command() {
        let mut player = open();
        assert!(!player.accepts_poll(7, 0));
        assert!(player.begin_command(api::TakePlayerCommand::Play).is_none());
        player.loading = false;
        assert_eq!(player.begin_command(api::TakePlayerCommand::Play), Some(1));
        assert!(!player.accepts_poll(7, 1));
        player.pending = None;
        assert!(!player.accepts_poll(7, 0));
        assert!(!player.accepts_poll(6, 1));
        assert!(player.accepts_poll(7, 1));
    }

    #[test]
    fn seeking_keeps_the_last_pointer_position_while_a_command_is_pending() {
        let mut player = open();
        player.loading = false;
        assert_eq!(
            player.begin_command(api::TakePlayerCommand::Seek(10)),
            Some(1)
        );
        assert!(
            player
                .begin_command(api::TakePlayerCommand::Seek(20))
                .is_none()
        );
        assert!(
            player
                .begin_command(api::TakePlayerCommand::Seek(30))
                .is_none()
        );
        assert_eq!(player.queued_seek, Some(30));
        assert!(player.begin_command(api::TakePlayerCommand::Play).is_none());
        assert_eq!(player.revision, 1);
        assert_eq!(player.queued_seek, Some(30));
    }

    #[test]
    fn every_take_player_error_has_a_fluent_key() {
        let cases = [
            (
                api::TakePlayerError::Missing,
                "tracks-take-player-error-missing",
            ),
            (api::TakePlayerError::Busy, "tracks-take-player-error-busy"),
            (
                api::TakePlayerError::Unreadable,
                "tracks-take-player-error-unreadable",
            ),
            (
                api::TakePlayerError::NoAudio,
                "tracks-take-player-error-no-audio",
            ),
            (
                api::TakePlayerError::UnsupportedChannels,
                "tracks-take-player-error-channels",
            ),
            (
                api::TakePlayerError::TooLong,
                "tracks-take-player-error-too-long",
            ),
            (
                api::TakePlayerError::Failed,
                "tracks-take-player-error-failed",
            ),
        ];
        for (error, key) in cases {
            assert_eq!(WindowManager::take_player_guidance(error), key);
        }
    }

    fn state(position: u64, playing: bool) -> api::TakePlayerState {
        api::TakePlayerState {
            path: String::from("take.wav"),
            rate: 48_000,
            channels: 2,
            frames: 1_000,
            position,
            playing,
            rate_mismatch: false,
            insertion: api::Insertion::PostFaderEffects,
            revision: 1,
        }
    }

    /// Only playing short of the end and then stopping at it is a take that
    /// ended: a pause, a late answer from before Play on a finished take, and
    /// a first answer all are not.
    #[test]
    fn a_take_ends_only_when_it_plays_to_its_last_frame() {
        assert!(ended(Some(&state(900, true)), Some(&state(1_000, false))));
        assert!(!ended(Some(&state(400, true)), Some(&state(500, false))));
        assert!(!ended(
            Some(&state(1_000, true)),
            Some(&state(1_000, false))
        ));
        assert!(!ended(
            Some(&state(1_000, false)),
            Some(&state(1_000, false))
        ));
        assert!(!ended(None, Some(&state(1_000, false))));
        assert!(!ended(Some(&state(900, true)), None));
    }
}
