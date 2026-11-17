//! The take player's own waveform: one take, shown whole or zoomed into and
//! scrolled along in the bar's own native scroll box.
//!
//! The view is kept as fractions of the take -- where the bar's left edge
//! sits and how many times the take's width it is zoomed -- and the scroll
//! box is made to follow it after each render, so a zoom anchored on the
//! pointer or the playhead lands exactly and a follow page is one assignment.
//! Its `Ask` is the visible stretch with a margin either side, at a bucket
//! chosen for the bar's width, asked through the same request a lane uses so
//! `Ask`/`continues`/`continuation_from` and the lane's give-up-and-retry
//! cadence are reused verbatim; see `crate::components::tracks::waveform`.

use std::fmt;
use std::ops::Range;
use std::rc::Rc;

use sockel::{Align, Gap, Justify, cluster};
use web_sys::{PointerEvent, WheelEvent};

use super::player::PlayerOpen;
use super::{
    ASKING_TIMEOUT_MS, Ask, Context, Html, MouseEvent, Msg, NodeRef, Peaks, PeaksTail, PlayerItem,
    SnippetId, Waveform, WindowManager, classes, continuation_from, continues, fraction_of, html,
    now_ms, resolved, ws,
};
use crate::class;
use crate::components::{follow_padding_fraction, follow_target};

/// The column budget the player's waveform is fetched at before its bar has
/// ever been measured.
const PLAYER_VIEW_COLUMNS: f64 = 512.0;

/// How much either side of the visible stretch is fetched with it, as a share
/// of that stretch, so a short scroll draws from what is already held.
const PLAYER_VIEW_MARGIN: f64 = 0.5;

/// How much one press of a zoom button multiplies or divides the zoom by.
const ZOOM_STEP: f64 = 2.0;

/// How far the wheel turns, in pixels of `deltaY`, to double or halve the
/// zoom -- small enough that a trackpad pinch, which sends many small deltas,
/// zooms smoothly rather than in doublings.
const WHEEL_PER_DOUBLING: f64 = 200.0;

/// The deepest zoom whatever the take: past this the bar would be wider than
/// browsers reliably lay out.
const MAX_ZOOM: f64 = 8192.0;

/// The widest the zoomed track may be laid out, in CSS pixels.
const MAX_TRACK_PX: f64 = 8_000_000.0;

/// Where this browser remembers whether the player follows its playhead.
const FOLLOW_KEY: &str = "player-follow-playhead";

/// The fewest recording frames the deepest zoom leaves each device pixel: the
/// finest peak bucket spread over four pixels, drawn as flat steps.
const FINEST_FRAMES_PER_COLUMN: f64 = api::PEAK_BUCKET as f64 / 4.0;

/// What the player's waveform is told by its own controls and scroll box.
pub(crate) enum WaveMsg {
    /// Multiply the zoom by `factor`, holding still the point `anchor` of the
    /// way across the bar, or the playhead (else the middle) when `None`.
    Zoom { factor: f64, anchor: Option<f64> },
    /// Back to the whole take.
    Fit,
    /// Move the view along by this many CSS pixels of the zoomed track.
    Pan(f64),
    /// The scroll box moved; read where to.
    Scrolled,
    /// Turn following the playhead on or off.
    ToggleFollow,
}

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
    scroller: NodeRef,
    track: NodeRef,
    /// How many times the bar's width the take is drawn at; `1.0` (or the
    /// default `0.0`) is the whole take.
    zoom: f64,
    /// Where the bar's left edge sits, as a fraction of the take.
    start: f64,
    /// Whether the view is paged along to keep the playhead in sight. Moving
    /// the view by hand turns it off, as on the timeline.
    follow: bool,
    /// Whether `start` or `zoom` moved on the view's own account and the
    /// scroll box has yet to be put there. Only then is it put there: the
    /// box otherwise leads, and a render landing between a scroll and its
    /// event must not put it back.
    moved: bool,
    /// The scroll box's width when it was last put where the view says; a
    /// resize changes it, and the box has to be put there again.
    laid_out: i32,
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
            .field("zoom", &self.zoom)
            .field("start", &self.start)
            .field("follow", &self.follow)
            .finish()
    }
}

impl PlayerWaveform {
    pub(super) fn new() -> Self {
        Self {
            follow: load_follow(),
            ..Self::default()
        }
    }

    fn stop_following(&mut self) {
        if self.follow {
            self.follow = false;
            store_follow(false);
        }
    }

    fn zoom(&self) -> f64 {
        self.zoom.max(1.0)
    }

    /// How much of the take the bar shows, as a fraction of it.
    fn span(&self) -> f64 {
        1.0 / self.zoom()
    }

    fn shows(&self, at: f64) -> bool {
        at >= self.start && at <= self.start + self.span()
    }

    fn clamp_start(&mut self) {
        self.start = self.start.clamp(0.0, (1.0 - self.span()).max(0.0));
    }

    /// The recording frames the bar shows.
    fn visible(&self, frames: u64) -> Range<u64> {
        let whole = frames as f64;
        let start = ((self.start * whole).floor() as u64).min(frames);
        let end = (((self.start + self.span()) * whole).ceil() as u64).clamp(start, frames);
        start..end
    }

    /// Page the view along to `head` (a fraction of the take) while
    /// following, the way a lane follows its playhead.
    fn follow(&mut self, head: f64) {
        if !self.follow || self.zoom() <= 1.0 {
            return;
        }

        let span = self.span();
        let padding = follow_padding_fraction(css_width(&self.bar)) * span;

        if let Some(start) = follow_target(self.start, span, padding, head) {
            self.start = start;
            self.clamp_start();
            self.moved = true;
        }
    }
}

/// The deepest zoom worth offering for a take this long in a bar this wide.
fn max_zoom(frames: u64, columns: f64, width: f64) -> f64 {
    let finest = frames as f64 / (columns.max(1.0) * FINEST_FRAMES_PER_COLUMN);
    let widest = if width > 0.0 {
        MAX_TRACK_PX / width
    } else {
        MAX_ZOOM
    };
    finest.min(widest).min(MAX_ZOOM).max(1.0)
}

/// One of a wheel turn's deltas in pixels, whatever unit the browser gave it
/// in.
fn wheel_pixels(event: &WheelEvent, delta: f64, page: f64) -> f64 {
    match event.delta_mode() {
        WheelEvent::DOM_DELTA_LINE => delta * 16.0,
        WheelEvent::DOM_DELTA_PAGE => delta * page.max(1.0),
        _ => delta,
    }
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|window| window.local_storage().ok().flatten())
}

/// Following is on until it has been turned off in this browser.
fn load_follow() -> bool {
    storage()
        .and_then(|storage| storage.get_item(FOLLOW_KEY).ok().flatten())
        .as_deref()
        != Some("0")
}

fn store_follow(follow: bool) {
    if let Some(storage) = storage() {
        let _ = storage.set_item(FOLLOW_KEY, if follow { "1" } else { "0" });
    }
}

fn css_width(bar: &NodeRef) -> f64 {
    bar.cast::<web_sys::Element>()
        .map(|element| element.get_bounding_client_rect().width())
        .unwrap_or_default()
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
    Some(css_width(bar))
        .filter(|&width| width > 0.0)
        .map(|width| width * crate::ui::device_pixel_ratio())
        .unwrap_or(PLAYER_VIEW_COLUMNS)
}

/// What the player's view wants fetched: the visible stretch and a margin
/// either side of it, at a bucket chosen for the bar's width. What is already
/// drawn is kept while it still covers the view at that bucket, so a scroll
/// inside the margin asks for nothing, and a window that reached the end of a
/// growing take grows with it so `continues` carries it on.
fn player_ask(
    waveform: &PlayerWaveform,
    recording_id: api::RecordingId,
    frames: u64,
    columns: f64,
) -> Ask {
    let visible = waveform.visible(frames);
    let shown = visible.end.saturating_sub(visible.start).max(1);
    let bucket = player_bucket(shown, columns);
    let stride = u64::from(bucket.max(1));

    if let Some(drawn) = waveform.drawn
        && drawn.recording_id == recording_id
        && drawn.bucket == bucket
        && u64::from(drawn.from) * stride <= visible.start
    {
        if u64::from(drawn.to) >= drawn.len.div_ceil(stride) {
            return Ask {
                len: frames,
                to: frames.div_ceil(stride).min(u64::from(u32::MAX)) as u32,
                ..drawn
            };
        }

        if u64::from(drawn.to) * stride >= visible.end {
            return drawn;
        }
    }

    let margin = (shown as f64 * PLAYER_VIEW_MARGIN) as u64;
    let near = visible.start.saturating_sub(margin);
    let far = visible.end.saturating_add(margin).min(frames);

    Ask {
        recording_id,
        offset: 0,
        len: frames,
        bucket,
        from: (near / stride).min(u64::from(u32::MAX)) as u32,
        to: far.div_ceil(stride).min(u64::from(u32::MAX)) as u32,
    }
}

impl WindowManager {
    /// Page the open player's view along to its playhead, then ask for the
    /// part of the view's waveform this copy has not got. Drives through `Global::snippet_peaks` -- the same request, the same
    /// `continues`/`continuation_from` cadence, and the same
    /// `ASKING_TIMEOUT_MS` give-up as a lane's own `want_peaks` -- so a lost
    /// response here cannot wedge the player the way it once could a lane.
    /// A recording from the library asks with no take at all, which the desk
    /// answers from the recording's own file.
    pub(super) fn want_player_peaks(&mut self, ctx: &Context<Self>) {
        let Some(player) = &self.player else {
            return;
        };

        let Some((frames, position)) = player
            .state
            .as_ref()
            .map(|state| (state.frames, state.position))
            .filter(|&(frames, _)| frames > 0)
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

        let columns = player_columns(&player.waveform.bar);

        let Some(player) = &mut self.player else {
            return;
        };
        let waveform = &mut player.waveform;

        waveform.follow(position.min(frames) as f64 / frames as f64);

        let ask = player_ask(waveform, recording_id, frames, columns);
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

    /// Answer the player waveform's own controls and scroll box.
    pub(super) fn player_wave(&mut self, ctx: &Context<Self>, msg: WaveMsg) -> bool {
        let Some(player) = &mut self.player else {
            return false;
        };

        let Some((frames, position)) = player
            .state
            .as_ref()
            .map(|state| (state.frames, state.position))
            .filter(|&(frames, _)| frames > 0)
        else {
            return false;
        };

        let waveform = &mut player.waveform;
        let head = position.min(frames) as f64 / frames as f64;

        match msg {
            WaveMsg::Zoom { factor, anchor } => {
                let most = max_zoom(
                    frames,
                    player_columns(&waveform.bar),
                    css_width(&waveform.bar),
                );
                let was = waveform.zoom();
                let zoom = (was * factor).clamp(1.0, most.max(was));

                if zoom == was {
                    return false;
                }

                let anchor = anchor.unwrap_or_else(|| {
                    if waveform.follow && waveform.shows(head) {
                        (head - waveform.start) * was
                    } else {
                        0.5
                    }
                });

                let point = waveform.start + anchor / was;
                waveform.zoom = zoom;
                waveform.start = point - anchor / zoom;
                waveform.clamp_start();
                waveform.moved = true;

                if !waveform.shows(head) {
                    waveform.stop_following();
                }
            }
            WaveMsg::Fit => {
                if waveform.zoom() <= 1.0 {
                    return false;
                }

                waveform.zoom = 1.0;
                waveform.start = 0.0;
                waveform.moved = true;
            }
            WaveMsg::Pan(pixels) => {
                let width = css_width(&waveform.bar) * waveform.zoom();

                if width <= 0.0 {
                    return false;
                }

                let was = waveform.start;
                waveform.start += pixels / width;
                waveform.clamp_start();

                if waveform.start == was {
                    return false;
                }

                waveform.moved = true;
                waveform.stop_following();
            }
            WaveMsg::Scrolled => {
                let Some(scroller) = waveform.scroller.cast::<web_sys::Element>() else {
                    return false;
                };

                let width = f64::from(scroller.scroll_width());

                if width <= 0.0 {
                    return false;
                }

                let left = f64::from(scroller.scroll_left());

                if (left - waveform.start * width).abs() < 1.0 {
                    return false;
                }

                waveform.start = left / width;
                waveform.clamp_start();
                waveform.stop_following();
            }
            WaveMsg::ToggleFollow => {
                waveform.follow = !waveform.follow;
                store_follow(waveform.follow);
            }
        }

        self.want_player_peaks(ctx);
        true
    }

    /// Put the scroll box where the view moved to after a render has laid
    /// out the track at its zoomed width. The scroll this sets comes back as
    /// a `Scrolled` that already matches the view, so it changes nothing.
    ///
    /// Moving the window carries the box to another place in the page, which
    /// drops it back to its left edge without a scroll event, so a box found
    /// there while the view is scrolled is put back too.
    pub(super) fn settle_player_scroll(&mut self) {
        let Some(player) = &mut self.player else {
            return;
        };

        let waveform = &mut player.waveform;

        let Some(scroller) = waveform.scroller.cast::<web_sys::Element>() else {
            return;
        };

        let laid_out = scroller.scroll_width();
        let target = (waveform.start * f64::from(laid_out)).round();
        let dropped = scroller.scroll_left() == 0 && target >= 1.0;

        if !waveform.moved && waveform.laid_out == laid_out && !dropped {
            return;
        }

        waveform.moved = false;
        waveform.laid_out = laid_out;

        if (f64::from(scroller.scroll_left()) - target).abs() >= 1.0 {
            scroller.set_scroll_left(target as i32);
        }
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

        let waveform = &player.waveform;
        let zoom = waveform.zoom();
        let visible = waveform.visible(frames);
        let span = visible.end.saturating_sub(visible.start).max(1);

        let bar = waveform.bar.clone();
        let track = waveform.track.clone();

        let seek = move |fraction: f64| {
            let frame = (fraction * frames as f64).round().min(frames as f64) as u64;
            Msg::PlayerControl(api::TakePlayerCommand::Seek(frame))
        };

        let onpointerdown = {
            let track = track.clone();

            ctx.link().batch_callback(move |e: PointerEvent| {
                e.stop_propagation();

                if let Some(element) = track.cast::<web_sys::Element>() {
                    let _ = element.set_pointer_capture(e.pointer_id());
                }

                fraction_of(&track, &e).map(seek)
            })
        };

        let onpointermove = ctx.link().batch_callback(move |e: PointerEvent| {
            if e.buttons() == 0 {
                return None;
            }

            e.stop_propagation();

            fraction_of(&track, &e).map(seek)
        });

        // As on the timeline: the wheel zooms, and a sideways or Ctrl wheel
        // pans.
        let onwheel = ctx.link().batch_callback(move |e: WheelEvent| {
            let page = css_width(&bar);
            let across = if e.ctrl_key() {
                e.delta_y()
            } else {
                e.delta_x()
            };

            if across != 0.0 {
                if zoom <= 1.0 {
                    return None;
                }

                e.prevent_default();
                return Some(Msg::PlayerWave(WaveMsg::Pan(wheel_pixels(
                    &e, across, page,
                ))));
            }

            let delta = wheel_pixels(&e, e.delta_y(), page);

            if delta == 0.0 {
                return None;
            }

            e.prevent_default();

            Some(Msg::PlayerWave(WaveMsg::Zoom {
                factor: (-delta / WHEEL_PER_DOUBLING).exp2(),
                anchor: fraction_of(&bar, &e),
            }))
        });

        html! {
            <span
                ref={waveform.bar.clone()}
                class={classes!(class::TRACKS_TAKE_PLAYER_WAVEFORM, (zoom > 1.0).then_some(class::ZOOMED))}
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
                    let zoom = |factor| Msg::PlayerWave(WaveMsg::Zoom { factor, anchor: None });
                    let msgs = match event.key().as_str() {
                        "+" | "=" => vec![zoom(ZOOM_STEP)],
                        "-" => vec![zoom(1.0 / ZOOM_STEP)],
                        key => {
                            let frame = match key {
                                "ArrowRight" => position.saturating_add(step).min(frames),
                                "ArrowLeft" => position.saturating_sub(step),
                                "Home" => 0,
                                "End" => frames,
                                _ => return Vec::new(),
                            };
                            vec![Msg::PlayerControl(api::TakePlayerCommand::Seek(frame))]
                        }
                    };
                    event.prevent_default();
                    event.stop_propagation();
                    msgs
                })}
                {onwheel}
            >
                <span
                    ref={waveform.scroller.clone()}
                    class={class::TRACKS_TAKE_PLAYER_SCROLL}
                    data-test="take-player-scroll"
                    onscroll={ctx.link().callback(|_: web_sys::Event| Msg::PlayerWave(WaveMsg::Scrolled))}
                >
                    <span
                        ref={waveform.track.clone()}
                        class={classes!(class::TRACKS_TAKE_PLAYER_TRACK, (zoom > 1.0).then_some(class::ZOOMED))}
                        data-test="take-player-track"
                        style={format!("width: {:.4}%", zoom * 100.0)}
                        {onpointerdown}
                        {onpointermove}
                    >
                        <Waveform
                            peaks={waveform.peaks.clone()}
                            offset={0}
                            len={frames}
                            {visible}
                            {span}
                            viewport={0.0} />
                        <span
                            class={class::TRACKS_TAKE_PLAYER_HEAD}
                            data-test="take-player-head"
                            style={format!("left: {played:.4}%")}
                        />
                    </span>
                </span>
                if seeking {
                    <span class={class::PLAYER_SEEKING} role="status" aria-label={self.l10n.text("loading")}><icon name="arrow-path" class={class::ACTION_SPINNER} /></span>
                }
            </span>
        }
    }

    /// The buttons that zoom the player's waveform in, out, and back to the
    /// whole take, and the switch that follows the playhead; unavailable
    /// until there is a waveform to zoom.
    pub(super) fn player_zoom_view(&self, ctx: &Context<Self>) -> Html {
        let Some(player) = &self.player else {
            return Html::default();
        };

        let frames = player.state.as_ref().map_or(0, |state| state.frames);
        let waveform = &player.waveform;
        let zoom = waveform.zoom();
        let most = max_zoom(
            frames,
            player_columns(&waveform.bar),
            css_width(&waveform.bar),
        );

        let ready = frames > 0;
        let can_out = ready && zoom > 1.0;
        let can_in = ready && zoom < most;

        let button = |name: &'static str,
                      label: &'static str,
                      test: &'static str,
                      on: bool,
                      msg: fn() -> WaveMsg| {
            let label = self.l10n.text(label);
            html! {
                <button
                    type="button"
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, (!on).then_some(class::DISABLED))}
                    disabled={!on}
                    title={label.clone()}
                    aria-label={label}
                    data-test={test}
                    onclick={ctx.link().callback(move |_: web_sys::MouseEvent| Msg::PlayerWave(msg()))}
                >
                    <icon {name} />
                </button>
            }
        };

        let follow = self.l10n.text("player-follow");

        html! {
            <div class={cluster(Gap::Snug, Justify::Start, Align::Stretch, false, false)} role="group" aria-label={self.l10n.text("player-zoom")}>
                {button("magnifying-glass-minus", "player-zoom-out", "take-player-zoom-out", can_out, || WaveMsg::Zoom { factor: 1.0 / ZOOM_STEP, anchor: None })}
                {button("magnifying-glass-plus", "player-zoom-in", "take-player-zoom-in", can_in, || WaveMsg::Zoom { factor: ZOOM_STEP, anchor: None })}
                {button("arrows-pointing-in", "player-zoom-fit", "take-player-zoom-fit", can_out, || WaveMsg::Fit)}
                <button
                    type="button"
                    class={classes!(sockel::class::BUTTON, sockel::class::ICON, (!ready).then_some(class::DISABLED))}
                    disabled={!ready}
                    aria-pressed={waveform.follow.to_string()}
                    title={follow.clone()}
                    aria-label={follow}
                    data-test="take-player-follow"
                    onclick={ctx.link().callback(|_: web_sys::MouseEvent| Msg::PlayerWave(WaveMsg::ToggleFollow))}
                >
                    <icon name="viewfinder-circle" />
                </button>
            </div>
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
                <span class={class::TRACKS_TAKE_PLAYER_WAVEFORM} data-test="take-player-waveform">
                    <span class={class::TRACKS_TAKE_PLAYER_STATUS} data-test="take-player-loading" role="status">
                        <icon name="arrow-path" aria-hidden="true" />
                        {self.l10n.text("loading")}
                    </span>
                </span>
            };
        };

        let retrying = player.retrying;
        let guidance = self.l10n.text(WindowManager::take_player_guidance(*error));

        html! {
            <div class={classes!(cluster(Gap::Medium, Justify::Start, Align::Center, false, false), class::ERROR_CARD)} data-test="take-player-error" role="alert">
                <icon name="exclamation-triangle" class={class::ERROR_CARD_ICON} aria-hidden="true" />
                <span class={class::ERROR_CARD_TEXT} title={guidance.clone()}>{guidance}</span>
                <button
                    type="button"
                    class={classes!(sockel::class::BUTTON, class::ERROR_CARD_ACTION, retrying.then_some(class::DISABLED))}
                    disabled={retrying}
                    aria-busy={retrying.to_string()}
                    data-test="player-retry"
                    onclick={ctx.link().callback(|_: MouseEvent| Msg::PlayerRetry)}
                >
                    <icon name="arrow-path" class={classes!(class::ERROR_CARD_ACTION_ICON, retrying.then_some(class::ACTION_SPINNER))} aria-hidden="true" />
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
            <span class={class::TRACKS_TAKE_PLAYER_WAVEFORM} data-test="take-player-waveform">
                <span
                    class={class::TRACKS_TAKE_PLAYER_STATUS}
                    data-test="take-player-no-audio"
                >
                    {self.l10n.text("tracks-take-player-no-audio")}
                </span>
            </span>
        }
    }
}
