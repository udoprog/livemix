//! The take player's own waveform: the whole take at a fixed resolution,
//! rather than a lane's pan-and-zoom slice of one.
//!
//! The player has none of a lane's viewport -- no scroll, no zoom, a fixed
//! window width -- so its `Ask` is the simplest one this take can have: from
//! frame zero to however much of it is known, at one bucket size chosen to
//! fill the window. That, and asking through the same request the lane
//! itself uses, is what lets this reuse `Ask`/`continues`/`continuation_from`
//! and the lane's give-up-and-retry cadence verbatim instead of growing its
//! own; see `crate::components::tracks::waveform`.

use std::fmt;
use std::rc::Rc;

use web_sys::PointerEvent;

use super::player::PlayerOpen;
use super::{
    ASKING_TIMEOUT_MS, Ask, Context, Html, MouseEvent, Msg, NodeRef, Peaks, PeaksTail, PlayerItem,
    SnippetId, Waveform, WindowManager, classes, continuation_from, continues, fraction_of, html,
    now_ms, resolved, ws,
};

/// The column budget the player's waveform is fetched at before its bar has
/// ever been measured. Small next to the lane's `VIEW_COLUMNS`: the window is
/// a utility box, never a whole zoomable timeline.
const PLAYER_VIEW_COLUMNS: f64 = 512.0;

/// What the open player's waveform has asked for and been given, kept apart
/// from a lane's own per-`(snippet, part)` maps. At most one player is ever
/// open, so this is scalar rather than keyed -- and keeping it scalar means a
/// lane drawing the same take at its own zoom never has its request stepped on
/// by the player's, or the other way around.
#[derive(Default)]
pub(super) struct PlayerWaveform {
    peaks: Option<Rc<Peaks>>,
    asking: Option<ws::Request>,
    asking_since: f64,
    drawn: Option<Ask>,
    retried: u32,
    operation_revision: u64,
    bar: NodeRef,
}

impl fmt::Debug for PlayerWaveform {
    // `ws::Request` carries no `Debug` impl of its own.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlayerWaveform")
            .field("peaks", &self.peaks)
            .field("asking", &self.asking.is_some())
            .field("asking_since", &self.asking_since)
            .field("drawn", &self.drawn)
            .field("retried", &self.retried)
            .finish()
    }
}

/// The bucket size that fits this take's current length into `columns`
/// drawn columns -- the bar's own measured, device-pixel-ratio-aware width
/// where that is known, `PLAYER_VIEW_COLUMNS` otherwise.
fn player_bucket(frames: u64, columns: f64) -> u32 {
    let per_column = (frames as f64 / columns.max(1.0))
        .max(1.0)
        .min(f64::from(u32::MAX));
    api::peak_bucket(per_column as u32)
}

/// The player waveform bar's own on-screen width, in device pixels -- the
/// column budget its peak request is chosen at.
fn player_columns(bar: &NodeRef) -> f64 {
    bar.cast::<web_sys::Element>()
        .map(|element| element.get_bounding_client_rect().width())
        .filter(|&width| width > 0.0)
        .map(|width| width * crate::ui::device_pixel_ratio())
        .unwrap_or(PLAYER_VIEW_COLUMNS)
}

impl WindowManager {
    /// Ask for the part of the open player's waveform this copy has not got.
    /// Drives through `Global::snippet_peaks` -- the same request, the same
    /// `continues`/`continuation_from` cadence, and the same
    /// `ASKING_TIMEOUT_MS` give-up as a lane's own `want_peaks` -- so a lost
    /// response here cannot wedge the player the way it once could a lane.
    /// A recording from the library asks with no take at all, which the desk
    /// answers from the recording's own file.
    pub(super) fn want_player_peaks(&mut self, ctx: &Context<Self>) {
        let Some(player) = &self.player else {
            return;
        };

        let Some(frames) = player
            .state
            .as_ref()
            .map(|state| state.frames)
            .filter(|&frames| frames > 0)
        else {
            return;
        };

        let item = player.item;
        let token = player.token;

        let Some((recording_id, live)) = self.item_recording(item) else {
            return;
        };

        let snippet_id = match item {
            PlayerItem::Take(snippet_id) => snippet_id,
            PlayerItem::Recording(_) => SnippetId::EMPTY,
        };

        let bucket = player_bucket(frames, player_columns(&player.waveform.bar));
        let ask = Ask {
            recording_id,
            offset: 0,
            len: frames,
            bucket,
            from: 0,
            to: frames
                .div_ceil(u64::from(bucket.max(1)))
                .min(u64::from(u32::MAX)) as u32,
        };

        let Some(player) = &mut self.player else {
            return;
        };
        let waveform = &mut player.waveform;
        let revision = self.global.recording_operations_revision();
        if waveform.operation_revision != revision {
            waveform.operation_revision = revision;
            waveform.drawn = None;
            waveform.retried = 0;
        }

        if waveform.asking.is_some() {
            if now_ms() - waveform.asking_since < ASKING_TIMEOUT_MS {
                return;
            }

            waveform.asking = None;
            waveform.asking_since = 0.0;
            waveform.drawn = None;
        }

        if waveform.drawn == Some(ask) {
            return;
        }

        if ask.to <= ask.from {
            waveform.drawn = Some(ask);
            return;
        }

        let carries_on = live && waveform.drawn.is_some_and(|was| continues(&was, &ask));

        let from = match (carries_on, waveform.peaks.as_deref()) {
            (true, Some(held)) => continuation_from(held, &ask).unwrap_or(ask.from),
            _ => ask.from,
        };

        if from >= ask.to {
            waveform.drawn = Some(ask);
            return;
        }

        let on_peaks = ctx
            .link()
            .callback(move |tail| Msg::PlayerPeaks(token, tail));

        let Some(request) = self.global.snippet_peaks(
            snippet_id,
            0,
            ask.recording_id,
            ask.offset,
            ask.len,
            from,
            ask.to,
            ask.bucket,
            on_peaks,
        ) else {
            return;
        };

        let Some(player) = &mut self.player else {
            return;
        };
        player.waveform.asking = Some(request);
        player.waveform.asking_since = now_ms();
        player.waveform.drawn = Some(ask);
    }

    /// Take one answer about the open player's waveform, unless it is a late
    /// one from a player that already closed or was replaced.
    pub(super) fn apply_player_peaks(
        &mut self,
        ctx: &Context<Self>,
        token: u64,
        tail: Option<PeaksTail>,
    ) -> bool {
        let Some(player) = &mut self.player else {
            return false;
        };

        if player.token != token {
            return false;
        }

        let waveform = &mut player.waveform;
        waveform.asking = None;
        waveform.asking_since = 0.0;

        let Some(tail) = tail else {
            waveform.drawn = None;
            waveform.retried = 0;
            return false;
        };

        if waveform.drawn.is_none() {
            return false;
        }

        if !resolved(&tail, waveform.retried) {
            waveform.drawn = None;
            waveform.retried += 1;
            return false;
        }

        waveform.retried = 0;

        let peaks = Rc::make_mut(waveform.peaks.get_or_insert_with(Rc::default));

        peaks.absorb(
            tail.first,
            tail.bucket,
            tail.channels,
            tail.origin,
            &tail.min,
            &tail.max,
        );

        self.want_player_peaks(ctx);

        true
    }

    /// The waveform an open take player draws, and the bar you scrub it on --
    /// or, before `state` has ever arrived, the same box standing in as a
    /// loading indicator, or as the error if loading failed. Either way the
    /// box is never blank while a player is open, since blank is what "idle"
    /// looks like.
    pub(super) fn player_waveform_view(&self, ctx: &Context<Self>) -> Html {
        let Some(player) = &self.player else {
            return Html::default();
        };

        let Some(state) = &player.state else {
            return self.player_status_view(ctx, player);
        };

        let frames = state.frames;

        if frames == 0 {
            // A take still being recorded legitimately has no frames yet --
            // that is not the same as a finished take whose file turned out
            // to hold none. Only the latter gets a persistent notice; the
            // former stays blank and fills in as the recording grows.
            let live = self
                .item_recording(player.item)
                .is_some_and(|(_, live)| live);

            if live {
                return Html::default();
            }

            return self.player_no_audio_view();
        }

        let played = (state.position.min(frames) as f64 / frames as f64) * 100.0;
        let seeking = matches!(player.pending, Some(api::TakePlayerCommand::Seek(_)));
        let position = state.position;
        let step = u64::from(state.rate).saturating_mul(5);

        let bar = player.waveform.bar.clone();

        let onpointerdown = {
            let bar = bar.clone();

            ctx.link().batch_callback(move |e: PointerEvent| {
                e.stop_propagation();

                if let Some(element) = bar.cast::<web_sys::Element>() {
                    let _ = element.set_pointer_capture(e.pointer_id());
                }

                fraction_of(&bar, &e).map(|fraction| {
                    let frame = (fraction * frames as f64).round().min(frames as f64) as u64;
                    Msg::PlayerControl(api::TakePlayerCommand::Seek(frame))
                })
            })
        };

        let onpointermove = ctx.link().batch_callback(move |e: PointerEvent| {
            if e.buttons() == 0 {
                return None;
            }

            e.stop_propagation();

            fraction_of(&bar, &e).map(|fraction| {
                let frame = (fraction * frames as f64).round().min(frames as f64) as u64;
                Msg::PlayerControl(api::TakePlayerCommand::Seek(frame))
            })
        });

        html! {
            <span
                ref={player.waveform.bar.clone()}
                class="tracks-take-player-waveform"
                data-test="take-player-waveform"
                role="slider"
                tabindex="0"
                aria-label={self.l10n.text("tracks-take-player-position")}
                aria-valuemin="0"
                aria-valuemax={frames.to_string()}
                aria-valuenow={position.to_string()}
                aria-valuetext={super::timecode(position as f64 / f64::from(state.rate.max(1)))}
                aria-busy={seeking.to_string()}
                onkeydown={ctx.link().batch_callback(move |event: web_sys::KeyboardEvent| {
                    let frame = match event.key().as_str() {
                        "ArrowRight" => position.saturating_add(step).min(frames),
                        "ArrowLeft" => position.saturating_sub(step),
                        "Home" => 0,
                        "End" => frames,
                        _ => return None,
                    };
                    event.prevent_default();
                    event.stop_propagation();
                    Some(Msg::PlayerControl(api::TakePlayerCommand::Seek(frame)))
                })}
                {onpointerdown}
                {onpointermove}
            >
                <Waveform
                    peaks={player.waveform.peaks.clone()}
                    offset={0}
                    len={frames}
                    visible={0..frames}
                    span={frames}
                    viewport={0.0} />
                <span
                    class="tracks-take-player-head"
                    data-test="take-player-head"
                    style={format!("left: {played:.4}%")}
                />
                if seeking {
                    <span class="player-seeking" role="status" aria-label={self.l10n.text("loading")}><icon name="arrow-path" class="action-spinner" /></span>
                }
            </span>
        }
    }

    /// The waveform box before there is anything to draw in it: spinning
    /// while the load is still out, or carrying the reason it failed once an
    /// answer says so. `player.token` already keeps a stale answer from
    /// reaching `state` or `error` at all, so there is nothing left here to
    /// tell apart.
    fn player_status_view(&self, ctx: &Context<Self>, player: &PlayerOpen) -> Html {
        let Some(error) = &player.error else {
            return html! {
                <span class="tracks-take-player-waveform" data-test="take-player-waveform">
                    <span class="tracks-take-player-status" data-test="take-player-loading" role="status">
                        <icon name="arrow-path" aria-hidden="true" />
                        {self.l10n.text("loading")}
                    </span>
                </span>
            };
        };

        let retrying = player.retrying;

        html! {
            <div class="player-error" data-test="take-player-error" role="alert">
                <icon name="exclamation-triangle" class="player-error-icon" aria-hidden="true" />
                <span class="player-error-text">{self.l10n.text(WindowManager::take_player_guidance(*error))}</span>
                <button
                    type="button"
                    class={classes!("btn", "player-error-retry", retrying.then_some("disabled"))}
                    disabled={retrying}
                    aria-busy={retrying.to_string()}
                    data-test="player-retry"
                    onclick={ctx.link().callback(|_: MouseEvent| Msg::PlayerRetry)}
                >
                    <icon name="arrow-path" class={classes!("player-error-retry-icon", retrying.then_some("action-spinner"))} aria-hidden="true" />
                    <span>{self.l10n.text("player-retry")}</span>
                </button>
            </div>
        }
    }

    /// The waveform box for a take that loaded fine but turned out to have no
    /// audio in it: a lasting notice in place of the waveform, distinct from
    /// [`Self::player_status_view`]'s loading and error states -- the load
    /// itself did not fail, there is just nothing to draw or play.
    fn player_no_audio_view(&self) -> Html {
        html! {
            <span class="tracks-take-player-waveform" data-test="take-player-waveform">
                <span
                    class="tracks-take-player-status"
                    data-test="take-player-no-audio"
                >
                    {self.l10n.text("tracks-take-player-no-audio")}
                </span>
            </span>
        }
    }
}
