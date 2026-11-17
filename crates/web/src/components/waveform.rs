//! A take's waveform, drawn from its peak summary onto a `<canvas>`.
//!
//! Canvas rather than SVG: the earlier renderer wrote the recording's own
//! frame numbers straight into an SVG `viewBox`/`points` attribute, so a long
//! recording produced arbitrarily large SVG user-space coordinates. Firefox is
//! known to mishandle very large SVG coordinates (see
//! <https://bugzilla.mozilla.org/show_bug.cgi?id=1544413>), which is the
//! leading mechanism behind a long recording showing only an initial prefix
//! there while drawing correctly elsewhere. A canvas is painted in its own
//! bounded, viewport-local pixel space instead: however long the recording
//! is, the geometry handed to the drawing calls never exceeds the element's
//! own backing-buffer size.

use std::ops::Range;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, Element, HtmlCanvasElement};
use yew::prelude::*;

use crate::class;
use crate::state::Peaks;
use crate::ui::{SizeWatch, device_pixel_ratio};

/// The column budget used before the canvas has ever been measured -- the
/// first frame after mount, or a canvas hidden (`display: none`) somewhere an
/// observer cannot see. Chosen to match the old fixed SVG budget so an
/// unmeasured first paint is no coarser than the renderer used to be.
const DEFAULT_COLUMNS: u64 = 4096;

/// However wide or however dense a display, never ask the CPU to walk more
/// grouped columns than this drawing a single take -- a very tall monitor at a
/// high device pixel ratio still gets a bounded amount of drawing work.
const MAX_COLUMNS: u64 = 16_384;

/// How many device pixels a CSS width is worth, as a column budget --
/// bounded by [`MAX_COLUMNS`] however wide or however dense the display.
fn device_columns(css_width: f64, dpr: f64) -> u64 {
    (css_width * dpr).ceil().clamp(1.0, MAX_COLUMNS as f64) as u64
}

/// **The column budget a drawn column's stride is measured against**, given
/// [`WaveformProps::viewport`] and this canvas's own measured CSS width.
///
/// [`Grid::new`] is handed the whole window's frames, so it has to be handed
/// the whole window's pixels with them: `viewport` where the lane has
/// reported it, this canvas's own box only where the canvas *is* the window
/// (the take player's is), and [`DEFAULT_COLUMNS`] before either has been
/// measured. Handing it the canvas's own box while the window was wider is
/// what drew a take covering a fraction of the lane that fraction coarser
/// than the peaks already fetched for it could show.
fn stride_columns(viewport: f64, canvas: f64, dpr: f64) -> u64 {
    if viewport > 0.0 {
        return device_columns(viewport, dpr);
    }

    if canvas > 0.0 {
        return device_columns(canvas, dpr);
    }

    DEFAULT_COLUMNS
}

/// A power-of-two bucket stride chosen by zoom, independent of cached length.
fn per_column(span: u64, bucket: u32, columns: u64) -> u64 {
    let buckets = span.div_ceil(u64::from(bucket.max(1)));
    let columns = columns.max(1);
    let mut per = 1;
    while buckets.div_ceil(per) > columns {
        per *= 2;
    }
    per
}

/// Recording-frame grid and the cached buckets intersecting the played range.
struct Grid {
    groups: Range<u64>,
    frames: u64,
    buckets: Range<usize>,
}

impl Grid {
    /// `columns` is how many grouped columns `span` is worth -- the measured,
    /// device-pixel-ratio-aware width of the whole window `span` covers, not
    /// of one take's own box inside it, and not a fixed constant. The two are
    /// only the same for a take filling the window, and measuring against the
    /// narrower one is what made a take covering a fraction of the view draw
    /// that fraction coarser than the screen could show.
    fn new(
        peaks: &Peaks,
        offset: u64,
        len: u64,
        visible: &Range<u64>,
        span: u64,
        columns: u64,
    ) -> Self {
        let bucket = u64::from(peaks.bucket.max(1));
        let frames = bucket * per_column(span, peaks.bucket, columns);
        let end = offset.saturating_add(len);
        let first = offset.saturating_sub(peaks.origin) / bucket;
        let last = end.saturating_sub(peaks.origin).div_ceil(bucket);
        let buckets = first.min(peaks.len() as u64) as usize..last.min(peaks.len() as u64) as usize;
        let near = visible.start.max(offset).max(peaks.origin);
        let far = visible
            .end
            .min(end)
            .min(peaks.origin.saturating_add(peaks.len() as u64 * bucket));

        // Keep a neighbouring vertex on each side for polygon interpolation.
        // Groups stay on the recording's grid when a ranged cache starts later.
        let groups = if near < far && !buckets.is_empty() {
            let first = (near / frames).saturating_sub(1).max(peaks.origin / frames);
            let last = far.div_ceil(frames).saturating_add(1).min(
                peaks
                    .origin
                    .saturating_add(buckets.end as u64 * bucket)
                    .div_ceil(frames),
            );
            first..last
        } else {
            0..0
        };
        Self {
            groups,
            frames,
            buckets,
        }
    }

    /// Absolute frame position and envelope, shared by canvas rendering and
    /// tests. One entry per drawn column -- one recording bucket when the view
    /// is zoomed in past a bucket's own width, several folded together by
    /// min/max when zoomed out past it.
    fn channel(&self, peaks: &Peaks, channel: usize) -> Vec<(u64, f32, f32)> {
        let bucket = u64::from(peaks.bucket.max(1));
        self.groups
            .clone()
            .filter_map(|group| {
                let frame = group * self.frames;
                let first = frame.saturating_sub(peaks.origin).div_ceil(bucket) as usize;
                let last = frame
                    .saturating_add(self.frames)
                    .saturating_sub(peaks.origin)
                    .div_ceil(bucket) as usize;
                let from = first.max(self.buckets.start);
                let to = last.min(self.buckets.end);
                if from >= to {
                    return None;
                }
                let mut low = 0.0f32;
                let mut high = 0.0f32;
                for index in from..to {
                    if let Some((min, max)) = peaks.channel_column(index, channel) {
                        if min.is_finite() {
                            low = low.min(min);
                        }
                        if max.is_finite() {
                            high = high.max(max);
                        }
                    }
                }
                Some((frame, low, high))
            })
            .collect()
    }
}

/// Whether the visible window packs several rendered pixels onto one drawn
/// column -- "sample-level" for this data path, where a peak bucket (never
/// finer than [`api::PEAK_BUCKET`] frames) is the smallest unit it can ever
/// hand back. Below this ratio several columns are folded by min/max into one
/// pixel (downsampling); at or past it, a column already covers more than a
/// pixel of screen space on its own, so it is drawn as its own flat step
/// rather than smoothly connected to its neighbours -- two points that are
/// actually far apart in time must never be drawn as though the curve between
/// them were known.
fn sample_level(frames_per_column: u64, visible_span: u64, pixel_width: f64) -> bool {
    if visible_span == 0 || pixel_width <= 0.0 {
        return false;
    }
    let frames_per_pixel = visible_span as f64 / pixel_width;
    frames_per_column as f64 > frames_per_pixel
}

/// How wide a take's canvas is drawn, in CSS pixels, and how many CSS pixels
/// one recording frame is worth on it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Surface {
    width: f64,
    scale: f64,
}

/// **The canvas's width and scale, from the lane where there is one.**
///
/// Zoomed out, a take still recording ends inside the view, so its canvas grows
/// a fraction of a pixel on every update. A measured width reaches the canvas a
/// frame late and only past half a pixel, and mapping frames through it squeezed
/// the waveform a little differently each update and re-snapped every step: the
/// flicker. On a lane the scale is the lane's own, `viewport` over `span`, which
/// holds still while the view does, and the width is the clip at that scale on
/// whole device pixels, so the canvas is never stretched to a box it was not
/// drawn for. Only a canvas that is itself the window (the take player's) is
/// measured.
fn surface(props: &WaveformProps, clip: &Range<u64>, measured: f64, dpr: f64) -> Surface {
    let frames = clip.end.saturating_sub(clip.start).max(1) as f64;

    if props.viewport > 0.0 && props.span > 0 {
        let dpr = if dpr > 0.0 { dpr } else { 1.0 };
        let scale = props.viewport / props.span as f64;
        let width = (frames * scale * dpr).round().max(1.0) / dpr;
        return Surface { width, scale };
    }

    let width = measured.max(1.0);

    Surface {
        width,
        scale: width / frames,
    }
}

/// Every channel of a take's waveform as drawn over `surface`, `height` CSS
/// pixels tall, with `columns` from [`stride_columns`].
fn shapes(
    props: &WaveformProps,
    peaks: &Peaks,
    surface: Surface,
    columns: u64,
    height: f64,
    dpr: f64,
) -> Vec<Shape> {
    let clip = clip_range(props);

    if clip.is_empty() {
        return Vec::new();
    }

    let clip_frames = clip.end.saturating_sub(clip.start).max(1);
    let grid = Grid::new(peaks, props.offset, props.len, &clip, props.span, columns);
    let stepped = sample_level(grid.frames, clip_frames, clip_frames as f64 * surface.scale);
    let x_of = |frame: u64| frame.saturating_sub(clip.start) as f64 * surface.scale;
    let band = height / peaks.channels() as f64;

    (0..peaks.channels())
        .filter_map(|channel| {
            let points = grid.channel(peaks, channel);

            if points.is_empty() {
                return None;
            }

            let middle = band * (channel as f64 + 0.5);
            let reach = band * 0.5;
            let y_of = |level: f32| middle - f64::from(level.clamp(-1.0, 1.0)) * reach;
            Some(shape(&points, stepped, grid.frames, x_of, y_of, dpr))
        })
        .collect()
}

pub(crate) enum Msg {
    Resized(f64, f64),
}

pub(crate) struct Waveform {
    canvas: NodeRef,
    size: SizeWatch,
    css_size: (f64, f64),
    dirty: bool,
}

#[derive(Properties)]
pub(crate) struct WaveformProps {
    pub(crate) peaks: Option<Rc<Peaks>>,
    pub(crate) offset: u64,
    pub(crate) len: u64,
    /// Visible recording frames; span is the whole viewport width in frames.
    pub(crate) visible: Range<u64>,
    pub(crate) span: u64,
    /// **How wide on screen, in CSS pixels, the window [`Self::span`] frames
    /// cover is** -- the lane's own visible width, not this take's box inside
    /// it. The drawn column stride is one device pixel of *that* width, so a
    /// take covering a tenth of the lane is drawn at the same resolution as
    /// one filling it rather than ten times coarser. `0.0` where the canvas
    /// is itself the whole window, as the take player's is, or before the
    /// lane has ever been measured.
    pub(crate) viewport: f64,
}

impl PartialEq for WaveformProps {
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len
            || self.offset != other.offset
            || self.visible != other.visible
            || self.span != other.span
            || self.viewport != other.viewport
        {
            return false;
        }
        match (&self.peaks, &other.peaks) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Component for Waveform {
    type Message = Msg;
    type Properties = WaveformProps;

    fn create(_: &Context<Self>) -> Self {
        Self {
            canvas: NodeRef::default(),
            size: SizeWatch::new(),
            css_size: (0.0, 0.0),
            dirty: true,
        }
    }

    fn update(&mut self, _ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Resized(width, height) => {
                if (self.css_size.0 - width).abs() < 0.5 && (self.css_size.1 - height).abs() < 0.5 {
                    return false;
                }

                self.css_size = (width, height);
                self.dirty = true;
                true
            }
        }
    }

    // Struct components receive props on every parent render. Compare the cache
    // by identity so unchanged meter updates do not rebuild waveform geometry.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        let changed = ctx.props() != old;

        if changed {
            self.dirty = true;
        }

        changed
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        self.size.watch(
            &self.canvas,
            ctx.link().callback(|(w, h)| Msg::Resized(w, h)),
        );

        if self.dirty {
            self.draw(ctx.props());
            self.dirty = false;
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();

        // A take's own box is sized as a percentage of the *visible* span, so
        // a long take at a fine zoom can be many times wider than the lane
        // itself -- most of it off-screen. Filling that whole (unclipped) box
        // would measure a canvas proportional to it too, so the canvas is
        // instead clipped in CSS to just the part of the take's own box that
        // overlaps the lane's current viewport, which is always bounded by
        // the viewport's own width however long the take is.
        let clip = clip_range(props);

        if clip.is_empty() {
            return Html::default();
        }

        let len = props.len.max(1) as f64;
        let left = (clip.start.saturating_sub(props.offset)) as f64 / len * 100.0;

        let width = if props.viewport > 0.0 {
            let width = surface(props, &clip, self.css_size.0, device_pixel_ratio()).width;
            format!("{width:.6}px")
        } else {
            let width = (clip.end.saturating_sub(clip.start)) as f64 / len * 100.0;
            format!("{width:.6}%")
        };

        let drawn = props.peaks.as_deref().filter(|p| !p.is_empty());

        let peak_count = drawn.map(|p| AttrValue::from(p.len().to_string()));
        let peak_bucket = drawn.map(|p| AttrValue::from(p.bucket.to_string()));
        let peak_channels = drawn.map(|p| AttrValue::from(p.channels().to_string()));
        let column_frames = drawn
            .map(|p| self.column_frames(props, p))
            .map(|frames| AttrValue::from(frames.to_string()));

        html! {
            <canvas
                ref={self.canvas.clone()}
                class={class::TRACKS_WAVE}
                style={format!("position: absolute; top: 0; bottom: 0; left: {left:.6}%; width: {width}")}
                data-peak-count={peak_count}
                data-peak-bucket={peak_bucket}
                data-peak-channels={peak_channels}
                data-column-frames={column_frames}
                data-visible-start={clip.start.to_string()}
                data-visible-end={clip.end.to_string()}
            />
        }
    }
}

/// The stretch of the recording this take's canvas is actually drawn over --
/// the lane's current visible window intersected with the take's own span,
/// both in the recording-relative frame units [`WaveformProps::offset`] and
/// [`WaveformProps::visible`] already share. Empty when the take is entirely
/// off-screen.
fn clip_range(props: &WaveformProps) -> Range<u64> {
    let end = props.offset.saturating_add(props.len);
    let start = props.visible.start.max(props.offset).min(end);
    let stop = props.visible.end.min(end).max(start);
    start..stop
}

impl Waveform {
    /// **How many recording frames one drawn column covers**, which is the
    /// resolution the drawing is actually made at.
    ///
    /// Published as `data-column-frames` because it cannot be read back off
    /// the canvas: a browser test can see how many pixels were painted but
    /// not how much of the recording each one summarizes, and the fixture a
    /// test draws may well have a uniform envelope, in which case a stride
    /// ten times too coarse paints exactly the same block as a correct one.
    /// Divided by the canvas's own device width it says whether a column is
    /// about a device pixel, which is the whole question. Shares
    /// [`stride_columns`] and [`per_column`] with [`Self::draw`] rather than
    /// restating either, so the two cannot drift apart.
    fn column_frames(&self, props: &WaveformProps, peaks: &Peaks) -> u64 {
        let columns = stride_columns(props.viewport, self.css_size.0, device_pixel_ratio());
        u64::from(peaks.bucket.max(1)) * per_column(props.span, peaks.bucket, columns)
    }

    /// Size the backing buffer for the canvas's actual on-screen box and
    /// device pixel ratio, then paint into it in bounded, viewport-local
    /// coordinates -- never in coordinates proportional to the recording's own
    /// length.
    fn draw(&self, props: &WaveformProps) {
        let Some(canvas) = self.canvas.cast::<HtmlCanvasElement>() else {
            return;
        };

        let dpr = device_pixel_ratio();
        // The same clip the canvas was actually sized and positioned to in
        // `view()` -- the take's own span intersected with the lane's visible
        // window -- so drawing always lands inside the box `view()` gave it.
        let clip = clip_range(props);

        if clip.is_empty() {
            return;
        }

        let surface = surface(props, &clip, self.css_size.0, dpr);
        let css_width = surface.width;
        let css_height = self.css_size.1.max(1.0);
        let device_width = (css_width * dpr).round().max(1.0) as u32;
        let device_height = (css_height * dpr).round().max(1.0) as u32;

        if canvas.width() != device_width {
            canvas.set_width(device_width);
        }

        if canvas.height() != device_height {
            canvas.set_height(device_height);
        }

        let Ok(Some(context)) = canvas.get_context("2d") else {
            return;
        };

        let Ok(context) = context.dyn_into::<CanvasRenderingContext2d>() else {
            return;
        };

        // Replaces any previous transform outright, so repeated resizes never
        // compound a stale scale onto the next one.
        let _ = context.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
        context.clear_rect(0.0, 0.0, css_width, css_height);
        context.set_fill_style_str(&fill_color(&canvas));

        let Some(peaks) = props.peaks.as_deref().filter(|p| !p.is_empty()) else {
            let top = css_height * 0.45;
            context.fill_rect(0.0, top, css_width, css_height * 0.10);
            return;
        };

        let columns = stride_columns(props.viewport, self.css_size.0, dpr);

        for shape in shapes(props, peaks, surface, columns, css_height, dpr) {
            match shape {
                Shape::Steps(steps) => {
                    for [x, y, width, height] in steps {
                        context.fill_rect(x, y, width, height);
                    }
                }
                Shape::Outline(outline) => {
                    context.begin_path();

                    for (index, &(x, y)) in outline.iter().enumerate() {
                        if index == 0 {
                            context.move_to(x, y);
                        } else {
                            context.line_to(x, y);
                        }
                    }

                    context.close_path();
                    context.fill();
                }
            }
        }
    }
}

/// One channel of a take's waveform, in CSS pixels: flat steps, each
/// `[x, y, width, height]`, or one outline running forward along the highs and
/// back along the lows.
#[derive(Debug, PartialEq)]
enum Shape {
    Steps(Vec<[f64; 4]>),
    Outline(Vec<(f64, f64)>),
}

/// **Lay out one channel's drawn columns**, stepped or smooth as
/// [`sample_level`] decided. Every column keeps at least one device pixel of
/// thickness (see [`envelope`]), so a quiet or silent stretch draws a solid
/// line in both paths rather than an outline with nothing inside it. Steps
/// start and end on whole device pixels, so neighbours abut without an
/// anti-aliased seam between them.
fn shape(
    points: &[(u64, f32, f32)],
    stepped: bool,
    frames_per_column: u64,
    x_of: impl Fn(u64) -> f64,
    y_of: impl Fn(f32) -> f64,
    dpr: f64,
) -> Shape {
    if stepped {
        let dpr = if dpr > 0.0 { dpr } else { 1.0 };
        let snap = |x: f64| (x * dpr).round() / dpr;

        let steps = points
            .iter()
            .map(|&(frame, low, high)| {
                let x0 = snap(x_of(frame));
                let x1 = snap(x_of(frame.saturating_add(frames_per_column)));
                let (top, bottom) = envelope(y_of(high), y_of(low), dpr);
                [x0, top, (x1 - x0).max(1.0 / dpr), bottom - top]
            })
            .collect();

        return Shape::Steps(steps);
    }

    let columns = points
        .iter()
        .map(|&(frame, low, high)| (x_of(frame), envelope(y_of(high), y_of(low), dpr)))
        .collect::<Vec<_>>();

    let highs = columns.iter().map(|&(x, (top, _))| (x, top));
    let lows = columns.iter().rev().map(|&(x, (_, bottom))| (x, bottom));
    Shape::Outline(highs.chain(lows).collect())
}

/// **A column's top and bottom, at least one device pixel apart.** Where its
/// high and low come closer than that -- silence, a quiet passage, or a fold
/// of a few near-identical buckets -- the column is widened to exactly one
/// device pixel about its own middle, snapped onto the device-pixel grid so it
/// paints one solid row instead of anti-aliasing into two faint ones or into
/// nothing. A column already thicker than that is left exactly as it is.
fn envelope(y_high: f64, y_low: f64, dpr: f64) -> (f64, f64) {
    let dpr = if dpr > 0.0 { dpr } else { 1.0 };
    let least = 1.0 / dpr;

    if y_low - y_high >= least {
        return (y_high, y_low);
    }

    let middle = (y_high + y_low) * 0.5;
    let top = ((middle - least * 0.5) * dpr).round() / dpr;
    (top, top + least)
}

/// The colour a take's waveform is painted, as decided by its stylesheet.
/// Canvas content is opaque to CSS selectors, so the sheet hands the colour
/// down through a custom property instead -- `--wave-fill` on `.tracks-wave`,
/// overridden by a selected take's own rule -- and this reads back whatever it
/// resolved to for the element actually being drawn.
fn fill_color(canvas: &HtmlCanvasElement) -> String {
    let element: &Element = canvas.as_ref();

    web_sys::window()
        .and_then(|window| window.get_computed_style(element).ok().flatten())
        .and_then(|style| style.get_property_value("--wave-fill").ok())
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "currentColor".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peaks(count: usize, origin: u64) -> Peaks {
        Peaks {
            bucket: 512,
            channels: 1,
            origin,
            first: (origin / 512) as usize,
            min: vec![-0.1; count],
            max: vec![0.1; count],
        }
    }

    fn stereo_peaks(count: usize, origin: u64) -> Peaks {
        Peaks {
            bucket: 512,
            channels: 2,
            origin,
            first: (origin / 512) as usize,
            min: vec![-0.1; count * 2],
            max: vec![0.1; count * 2],
        }
    }

    #[test]
    fn appending_across_stride_thresholds_preserves_transient_position_and_envelope() {
        for count in [4096, 8192] {
            let mut peaks = peaks(count, 0);
            peaks.min[101] = -0.75;
            peaks.max[101] = 1.0;
            let visible = 0..2048 * 512;
            let draw = |p: &Peaks| {
                Grid::new(
                    p,
                    0,
                    p.len() as u64 * 512,
                    &visible,
                    visible.end,
                    DEFAULT_COLUMNS,
                )
                .channel(p, 0)
            };
            let before = draw(&peaks);
            assert_eq!(
                before.iter().find(|p| p.2 == 1.0),
                Some(&(101 * 512, -0.75, 1.0))
            );
            for appended in [1, 37, 4096] {
                let len = peaks.len();
                assert!(peaks.absorb(
                    len,
                    512,
                    1,
                    len as u64 * 512,
                    &vec![-0.1; appended],
                    &vec![0.1; appended]
                ));
                assert_eq!(
                    draw(&peaks),
                    before,
                    "cache growth from {count} changed visible geometry"
                );
                assert_eq!(peaks.channel_column(101, 0), Some((-0.75, 1.0)));
            }
        }
    }

    #[test]
    fn groups_use_recording_frames_when_the_cache_start_changes() {
        let mut whole = peaks(40_000, 0);
        whole.max[10_103] = 1.0;
        let visible = 10_000 * 512..20_000 * 512;
        let span = visible.end - visible.start;
        let draw = |p: &Peaks| {
            Grid::new(
                p,
                9000 * 512 + 188,
                20_000 * 512,
                &visible,
                span,
                DEFAULT_COLUMNS,
            )
            .channel(p, 0)
        };
        let before = draw(&whole);
        assert_eq!(
            before.iter().find(|p| p.2 == 1.0).map(|p| p.0),
            Some(10_100 * 512)
        );
        let mut ranged = peaks(0, 9001 * 512);
        ranged.min = whole.min[9001..].to_vec();
        ranged.max = whole.max[9001..].to_vec();
        assert_eq!(draw(&ranged), before);
    }

    #[test]
    fn rendering_is_bounded_by_the_view_and_clipped_to_the_played_range() {
        let peaks = peaks(100_000, 0);
        for span in [1, 512, 4096 * 512, 8193 * 512, 30_000 * 512] {
            let visible = 5000 * 512 + 188..5000 * 512 + 188 + span;
            let grid = Grid::new(&peaks, 0, 100_000 * 512, &visible, span, DEFAULT_COLUMNS);
            assert!(grid.channel(&peaks, 0).len() <= DEFAULT_COLUMNS as usize + 3);
            assert!(per_column(span, 512, DEFAULT_COLUMNS).is_power_of_two());
        }
        let visible = 0..10_000 * 512;
        let grid = Grid::new(
            &peaks,
            100 * 512 + 188,
            10 * 512,
            &visible,
            2048 * 512,
            DEFAULT_COLUMNS,
        );
        let columns = grid.channel(&peaks, 0);
        assert_eq!(columns.first().unwrap().0, 100 * 512);
        assert_eq!(columns.last().unwrap().0, 110 * 512);
        assert!(
            Grid::new(&peaks, 0, 0, &visible, visible.end, DEFAULT_COLUMNS)
                .channel(&peaks, 0)
                .is_empty()
        );
        assert!(
            Grid::new(&peaks, 0, 512, &(1024..2048), 1024, DEFAULT_COLUMNS)
                .channel(&peaks, 0)
                .is_empty()
        );
    }

    #[test]
    fn trimming_or_extending_a_take_does_not_move_its_interior_geometry() {
        let peaks = peaks(2048, 512);
        let visible = 400 * 512..500 * 512;
        let draw = |offset, len| {
            Grid::new(&peaks, offset, len, &visible, 1024 * 512, DEFAULT_COLUMNS).channel(&peaks, 0)
        };
        let before = draw(0, 2049 * 512);
        for (offset, len) in [(188, 2000 * 512), (512, 1800 * 512), (0, 3000 * 512)] {
            assert_eq!(draw(offset, len), before);
        }
    }

    /// **A lone impulse survives a downsample.** Zooming out folds many
    /// buckets into one drawn column by min/max, and a single spike sitting
    /// in the middle of a mostly quiet take must still pull that column's
    /// envelope out to it -- a plain average would have washed it away.
    #[test]
    fn a_lone_impulse_survives_downsampling() {
        let mut data = peaks(1_000_000, 0);
        data.min[431_207] = -1.0;
        data.max[431_207] = 1.0;
        let visible = 0..data.len() as u64 * 512;
        let grid = Grid::new(
            &data,
            0,
            data.len() as u64 * 512,
            &visible,
            visible.end,
            256,
        );
        let columns = grid.channel(&data, 0);
        assert!(
            columns.len() <= 256 + 3,
            "downsampled past its column budget"
        );
        let spike_frame = 431_207 * 512;
        let hit = columns.iter().find(|&&(frame, _, high)| {
            let width = grid.frames;
            frame <= spike_frame && spike_frame < frame + width && high == 1.0
        });
        assert!(
            hit.is_some(),
            "a single-bucket transient was lost by min/max downsampling"
        );
    }

    /// **Silence draws as silence**, exactly -- a run of zero-amplitude
    /// buckets must fold to exactly zero at every zoom level, never a
    /// denormal or a sign flip from the running min/max.
    #[test]
    fn silence_folds_to_exact_zero_at_every_zoom() {
        let mut data = peaks(10_000, 0);
        for value in data.min.iter_mut().chain(data.max.iter_mut()) {
            *value = 0.0;
        }
        let visible = 0..data.len() as u64 * 512;
        for columns in [16, 256, 4096] {
            let grid = Grid::new(
                &data,
                0,
                data.len() as u64 * 512,
                &visible,
                visible.end,
                columns,
            );
            for (_, low, high) in grid.channel(&data, 0) {
                assert_eq!(low, 0.0);
                assert_eq!(high, 0.0);
            }
        }
    }

    /// **Stereo channels stay independent.** Two channels sharing one
    /// interleaved buffer must never bleed into each other's envelope, at
    /// any zoom.
    #[test]
    fn stereo_channels_do_not_bleed_into_each_other() {
        let mut data = stereo_peaks(4096, 0);
        // A left-channel-only transient.
        data.max[101 * 2] = 1.0;
        // A right-channel-only transient, elsewhere.
        data.max[2000 * 2 + 1] = 1.0;
        let visible = 0..data.len() as u64 * 512;
        let grid = Grid::new(
            &data,
            0,
            data.len() as u64 * 512,
            &visible,
            visible.end,
            4096,
        );

        let left = grid.channel(&data, 0);
        let right = grid.channel(&data, 1);

        assert!(left.iter().any(|&(f, _, h)| f == 101 * 512 && h == 1.0));
        assert!(!left.iter().any(|&(f, _, h)| f == 2000 * 512 && h == 1.0));
        assert!(right.iter().any(|&(f, _, h)| f == 2000 * 512 && h == 1.0));
        assert!(!right.iter().any(|&(f, _, h)| f == 101 * 512 && h == 1.0));
    }

    /// **A group never straddles two recording-frame grid cells twice.** The
    /// boundary between one grouped column and the next must be exact: no
    /// bucket counted in both, none skipped, whatever multiple of the bucket
    /// size the boundary lands on.
    #[test]
    fn adjacent_groups_neither_overlap_nor_skip_a_bucket() {
        let data = peaks(65_536, 0);
        let visible = 0..data.len() as u64 * 512;
        let grid = Grid::new(
            &data,
            0,
            data.len() as u64 * 512,
            &visible,
            visible.end,
            512,
        );
        let columns = grid.channel(&data, 0);

        for pair in columns.windows(2) {
            let [(a, ..), (b, ..)] = pair else {
                unreachable!()
            };
            assert_eq!(
                b - a,
                grid.frames,
                "two adjacent drawn columns were not exactly one group apart"
            );
        }
    }

    /// **A nonzero cache origin and a nonzero playback offset compose
    /// correctly together** -- neither one's alignment math may assume the
    /// other is zero.
    #[test]
    fn nonzero_origin_and_nonzero_offset_compose() {
        let mut whole = peaks(20_000, 0);
        whole.max[5_150] = 1.0;
        let offset = 5_000 * 512 + 37;
        let len = 10_000 * 512;
        let visible = offset..offset + len;
        let draw =
            |p: &Peaks| Grid::new(p, offset, len, &visible, len, DEFAULT_COLUMNS).channel(p, 0);
        let before = draw(&whole);
        let spike_frame = 5_150 * 512;
        let group_width = 512 * per_column(len, 512, DEFAULT_COLUMNS);
        assert!(
            before.iter().any(|&(frame, _, high)| frame <= spike_frame
                && spike_frame < frame + group_width
                && high == 1.0),
            "the transient at frame {spike_frame} was not found in any drawn group"
        );

        let mut ranged = peaks(0, 5_001 * 512);
        ranged.min = whole.min[5_001..].to_vec();
        ranged.max = whole.max[5_001..].to_vec();
        assert_eq!(draw(&ranged), before);
    }

    /// **Repeated zoom transitions never move a fixed transient.** Walking
    /// the column budget up and down, the way a lane's own zoom in/out/in
    /// cycle would, must keep answering the same question about a fixed
    /// point in the recording -- not drift it, and not lose it once the
    /// budget returns to a size that held it before.
    #[test]
    fn repeated_zoom_transitions_keep_a_transient_in_place() {
        let mut data = peaks(200_000, 0);
        data.max[88_888] = 1.0;
        let visible = 0..data.len() as u64 * 512;
        let spike_frame = 88_888 * 512;

        for columns in [4096, 64, 4096, 16, 512, 4096] {
            let grid = Grid::new(
                &data,
                0,
                data.len() as u64 * 512,
                &visible,
                visible.end,
                columns,
            );
            let found = grid
                .channel(&data, 0)
                .into_iter()
                .find(|&(frame, _, high)| {
                    frame <= spike_frame && spike_frame < frame + grid.frames && high == 1.0
                });
            assert!(
                found.is_some(),
                "transient lost after cycling to a {columns}-column budget"
            );
        }
    }

    /// **A take covering a fraction of the window is drawn at the window's
    /// own resolution, not that fraction of it.** `columns` is the whole
    /// window's device-pixel width and `span` the whole window's frames, so
    /// the stride is one device pixel whatever share of the window the take
    /// happens to occupy. Measuring instead against the take's own canvas --
    /// which is only `clip/span` of the window wide -- made the stride
    /// `span/clip` times coarser, so a take covering a sixteenth of the view
    /// was drawn with a sixteenth of the detail that had already been
    /// fetched for it. Zoomed out every take is a small share of the view,
    /// which is why that read as a flat or featureless shape there and
    /// looked acceptable zoomed in.
    #[test]
    fn a_takes_stride_follows_the_window_not_its_own_share_of_it() {
        const RATE: u64 = 48_000;
        const VIEWPORT_COLUMNS: u64 = 1_600;

        let peaks = peaks(2_000_000, 0);
        // Ten minutes across 1600 device pixels: 18000 frames a pixel, so
        // the fetched bucket is the coarsest power-of-two multiple of 64 at
        // or under that.
        let span = 600 * RATE;
        let per_pixel = span / VIEWPORT_COLUMNS;

        // A window-filling take and takes covering a sixteenth and a
        // hundredth of the window must all draw at the same stride.
        for share in [1, 16, 100] {
            let len = span / share;
            let visible = 0..span;
            let grid = Grid::new(&peaks, 0, len, &visible, span, VIEWPORT_COLUMNS);

            assert!(
                grid.frames <= per_pixel * 2,
                "a take covering a 1/{share} share of the window drew at \
                 {} frames a column, well past the {per_pixel} frames one \
                 device pixel of that window is worth",
                grid.frames
            );
        }

        // And the sixteenth-share take really would have been coarser had
        // the stride been measured against its own canvas instead, so the
        // check above is not vacuous.
        let own_canvas = VIEWPORT_COLUMNS / 16;
        let narrow = Grid::new(&peaks, 0, span / 16, &(0..span), span, own_canvas);
        let wide = Grid::new(&peaks, 0, span / 16, &(0..span), span, VIEWPORT_COLUMNS);
        assert!(
            narrow.frames >= wide.frames * 8,
            "measuring the stride against a sixteenth-width canvas did not \
             actually coarsen it ({} against {}), so this test would not have \
             caught the bug",
            narrow.frames,
            wide.frames
        );
    }

    /// **The stride is measured against the lane, not against the take's own
    /// box inside it** -- which is the whole of the fix, since the two
    /// numbers only agree for a take filling the lane. A take 100px wide in
    /// a 1600px lane must still get the lane's 1600 columns; only a canvas
    /// that *is* the window (the take player's, which passes `0.0`) falls
    /// back to its own box, and only an unmeasured one falls back to the
    /// fixed budget.
    #[test]
    fn a_stride_is_measured_against_the_lane_not_the_takes_own_box() {
        assert_eq!(stride_columns(1600.0, 100.0, 1.0), 1600);
        assert_eq!(stride_columns(1600.0, 100.0, 2.0), 3200);

        // The take player's canvas is its own window.
        assert_eq!(stride_columns(0.0, 640.0, 1.0), 640);
        assert_eq!(stride_columns(0.0, 640.0, 2.0), 1280);

        // Nothing measured yet, either way.
        assert_eq!(stride_columns(0.0, 0.0, 1.0), DEFAULT_COLUMNS);

        // Bounded however wide or however dense the display.
        assert_eq!(stride_columns(40_000.0, 100.0, 3.0), MAX_COLUMNS);
    }

    #[test]
    fn sample_level_is_true_once_a_column_covers_more_than_one_pixel() {
        // A ten-second window drawn across a thousand device pixels: 480
        // frames/pixel at a 48kHz rate. A 512-frame bucket is just over a
        // pixel wide, so it draws as its own step.
        assert!(sample_level(512, 480_000, 1000.0));
        // The same window with a 64-frame (finest) bucket is well under a
        // pixel wide -- many buckets still fold into one drawn pixel.
        assert!(!sample_level(64, 480_000, 1000.0));
        // Degenerate inputs never divide by zero or panic.
        assert!(!sample_level(64, 0, 1000.0));
        assert!(!sample_level(64, 480_000, 0.0));
    }

    /// A silent run's drawn columns, as [`Waveform::draw`] would lay them
    /// out across a 64px-tall single-channel canvas 400px wide.
    fn silent_shape(stepped: bool, dpr: f64) -> (Shape, usize) {
        let mut data = peaks(4096, 0);
        for value in data.min.iter_mut().chain(data.max.iter_mut()) {
            *value = 0.0;
        }
        let visible = 0..data.len() as u64 * 512;
        let grid = Grid::new(&data, 0, visible.end, &visible, visible.end, 400);
        let points = grid.channel(&data, 0);
        let x_of = |frame: u64| frame as f64 / visible.end as f64 * 400.0;
        let y_of = |level: f32| 32.0 - f64::from(level) * 32.0;
        let shape = shape(&points, stepped, grid.frames, x_of, y_of, dpr);
        (shape, points.len())
    }

    /// The thinnest any column of `shape` is drawn, in CSS pixels.
    fn thinnest(shape: &Shape) -> f64 {
        match shape {
            Shape::Steps(steps) => steps
                .iter()
                .map(|step| step[3])
                .fold(f64::INFINITY, f64::min),
            Shape::Outline(outline) => {
                let n = outline.len() / 2;
                (0..n)
                    .map(|at| outline[2 * n - 1 - at].1 - outline[at].1)
                    .fold(f64::INFINITY, f64::min)
            }
        }
    }

    /// **A silent run draws at least one device pixel thick, in both
    /// paths.** The smooth outline used to run along the highs and back along
    /// identical lows, enclosing nothing, so a quiet take vanished at any zoom
    /// that drew it smoothly; the steps kept one CSS pixel, but off the device
    /// grid, as two half-faint rows.
    #[test]
    fn a_silent_run_is_at_least_one_device_pixel_thick_in_both_paths() {
        for stepped in [true, false] {
            for dpr in [1.0, 2.0] {
                let (shape, columns) = silent_shape(stepped, dpr);
                assert!(columns > 1);

                match (&shape, stepped) {
                    (Shape::Steps(steps), true) => assert_eq!(steps.len(), columns),
                    (Shape::Outline(outline), false) => assert_eq!(outline.len(), columns * 2),
                    _ => panic!("stepped {stepped} drew the other path: {shape:?}"),
                }

                let least = thinnest(&shape) * dpr;
                assert!(
                    (least - 1.0).abs() < 1e-9,
                    "stepped {stepped} at dpr {dpr} drew a silent run {least} device pixels thick"
                );
            }
        }
    }

    /// **Neighbouring steps abut on whole device pixels**, so a flat line
    /// drawn in steps is one solid run rather than dashed by the
    /// anti-aliased seam two fractional edges leave between them.
    #[test]
    fn steps_abut_on_the_device_grid() {
        for dpr in [1.0, 1.25, 2.0] {
            let (shape, _) = silent_shape(true, dpr);
            let Shape::Steps(steps) = shape else {
                panic!("stepped drew an outline");
            };

            for step in &steps {
                assert!((step[0] * dpr - (step[0] * dpr).round()).abs() < 1e-9);
            }

            for pair in steps.windows(2) {
                assert!(
                    (pair[0][0] + pair[0][2] - pair[1][0]).abs() < 1e-9,
                    "steps at dpr {dpr} left a seam: {pair:?}"
                );
            }
        }
    }

    /// **A column whose high and low meet sits on whole device pixels**, so
    /// it paints one solid row rather than two anti-aliased halves.
    #[test]
    fn a_flat_column_is_one_device_pixel_on_the_device_grid() {
        for dpr in [1.0, 1.25, 2.0, 3.0] {
            for at in [32.0, 31.7, 10.25, 0.0] {
                let (top, bottom) = envelope(at, at, dpr);
                assert!(((bottom - top) * dpr - 1.0).abs() < 1e-9);
                assert!(((top * dpr) - (top * dpr).round()).abs() < 1e-9);
                assert!(
                    (top - at).abs() <= 1.0 / dpr,
                    "moved {at} to {top} at dpr {dpr}"
                );
            }
        }

        // A sliver thinner than a device pixel is widened the same way.
        let (top, bottom) = envelope(31.99, 32.01, 2.0);
        assert_eq!((top, bottom), (32.0, 32.5));

        // A degenerate ratio still draws a pixel rather than dividing by zero.
        let (top, bottom) = envelope(5.0, 5.0, 0.0);
        assert_eq!(bottom - top, 1.0);
    }

    /// **A loud column is drawn exactly as loud as it is**: the least
    /// thickness only ever widens a column thinner than a device pixel.
    #[test]
    fn a_loud_column_is_not_thickened() {
        for dpr in [1.0, 2.0] {
            assert_eq!(envelope(16.0, 48.0, dpr), (16.0, 48.0));
            assert_eq!(envelope(31.5, 32.5, 1.0), (31.5, 32.5));
        }

        let points = [(0, -0.5, 0.5), (512, -0.25, 0.75)];
        let x_of = |frame: u64| frame as f64 / 10.0;
        let y_of = |level: f32| 32.0 - f64::from(level) * 32.0;

        assert_eq!(
            shape(&points, true, 512, x_of, y_of, 2.0),
            Shape::Steps(vec![[0.0, 16.0, 51.0, 32.0], [51.0, 8.0, 51.5, 32.0]])
        );
        assert_eq!(
            shape(&points, false, 512, x_of, y_of, 2.0),
            Shape::Outline(vec![(0.0, 16.0), (51.2, 8.0), (51.2, 40.0), (0.0, 48.0)])
        );
    }

    fn props(offset: u64, len: u64, visible: Range<u64>) -> WaveformProps {
        WaveformProps {
            peaks: None,
            offset,
            len,
            span: visible.end.saturating_sub(visible.start),
            visible,
            viewport: 0.0,
        }
    }

    /// **A clip is bounded by the viewport, never by how long the take is.**
    /// A take's own box is a percentage of the *visible* span, so an hour-long
    /// take at a fine zoom is a DOM box many times the viewport's own width --
    /// and unclipped, a canvas filling that box would be sized proportional to
    /// the whole take, exactly what a bounded renderer must never do. However
    /// long the take, the clip can never exceed the lane's own visible window.
    #[test]
    fn a_clip_is_bounded_by_the_viewport_regardless_of_take_length() {
        const HOUR: u64 = 48_000 * 3600;
        let visible = 10 * 48_000..15 * 48_000;
        let viewport_width = visible.end - visible.start;

        let clip = clip_range(&props(0, HOUR, visible));
        assert!(
            clip.end - clip.start <= viewport_width,
            "a hour-long take's clip ({:?}) exceeded the {viewport_width}-frame viewport",
            clip.end - clip.start
        );
    }

    #[test]
    fn a_clip_is_the_intersection_of_the_take_and_the_viewport() {
        // The take starts after the viewport and runs past its end: the clip
        // is exactly the overlap.
        let clip = clip_range(&props(1_000, 10_000, 0..5_000));
        assert_eq!(clip, 1_000..5_000);

        // The viewport is entirely inside a longer take.
        let clip = clip_range(&props(0, 100_000, 40_000..60_000));
        assert_eq!(clip, 40_000..60_000);

        // The take is entirely inside the viewport.
        let clip = clip_range(&props(1_000, 500, 0..5_000));
        assert_eq!(clip, 1_000..1_500);
    }

    #[test]
    fn a_clip_is_empty_when_the_take_is_entirely_off_screen() {
        let clip = clip_range(&props(0, 1_000, 5_000..6_000));
        assert!(clip.is_empty());

        let clip = clip_range(&props(10_000, 1_000, 0..5_000));
        assert!(clip.is_empty());
    }

    /// **The player's own waveform asks for its whole take at once** -- no
    /// scroll, no zoom -- so its clip must be the take's own full span
    /// unchanged, never narrowed the way a lane's viewport would narrow it.
    #[test]
    fn a_clip_spanning_the_whole_take_is_unclipped() {
        let clip = clip_range(&props(0, 4_000_000, 0..4_000_000));
        assert_eq!(clip, 0..4_000_000);
    }

    /// A summary whose every bucket differs, so a column drawn from the
    /// wrong buckets cannot pass for the right one.
    fn varied_peaks(count: usize) -> Peaks {
        let mut seed = 0x2545_f491_u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32
        };

        let mut data = peaks(count, 0);

        for at in 0..count {
            data.min[at] = -next();
            data.max[at] = next();
        }

        data
    }

    /// The steps, or the outline's highs, of one channel.
    fn columns_of(shape: &Shape) -> Vec<[f64; 2]> {
        match shape {
            Shape::Steps(steps) => steps.iter().map(|s| [s[0], s[1]]).collect(),
            Shape::Outline(outline) => outline[..outline.len() / 2]
                .iter()
                .map(|&(x, y)| [x, y])
                .collect(),
        }
    }

    /// **A take still recording holds its drawn columns still as it grows on
    /// a zoomed-out lane.** The take ends inside the view, so every update
    /// widens its canvas a little, and the width measured from the page lags
    /// behind. Drawing through that stale width squeezed the waveform and
    /// re-snapped its steps on every update; drawn at the lane's own scale,
    /// every column already on screen lands on the same pixels whatever the
    /// measurement says.
    #[test]
    fn a_growing_take_holds_its_columns_still_on_a_zoomed_out_lane() {
        const BUCKET: u64 = 512;
        let data = varied_peaks(6_000);
        let span = 9_000 * BUCKET;
        let viewport = 997.0;

        for dpr in [1.0, 1.25, 2.0] {
            let first = 4_000 * BUCKET;
            let stale = first as f64 / span as f64 * viewport;
            let columns = stride_columns(viewport, stale, dpr);
            let mut before: Option<Vec<[f64; 2]>> = None;

            for len in (0..40).map(|k| first + k * 4_801) {
                let props = WaveformProps {
                    viewport,
                    ..props(0, len, 0..span)
                };

                let clip = clip_range(&props);
                let surface = surface(&props, &clip, stale, dpr);

                let exact = len as f64 / span as f64 * viewport;
                assert!((surface.width - exact).abs() <= 0.5 / dpr + 1e-9);
                assert!((surface.width * dpr - (surface.width * dpr).round()).abs() < 1e-9);

                let drawn = shapes(&props, &data, surface, columns, 64.0, dpr);
                assert_eq!(drawn.len(), 1);
                let now = columns_of(&drawn[0]);

                if let Some(before) = &before {
                    let held = before.len().min(now.len()).saturating_sub(2);
                    assert!(held > 100);
                    assert_eq!(
                        now[..held],
                        before[..held],
                        "growing to {len} frames at dpr {dpr} moved columns already drawn"
                    );
                }

                before = Some(now);
            }
        }
    }

    /// **Which buckets fold into a drawn column does not depend on where the
    /// view starts.** Following the playhead pages the view by amounts that
    /// are no multiple of a bucket or a column; every column both windows
    /// show is the same frame and the same envelope in each.
    #[test]
    fn columns_stay_on_the_recordings_grid_across_view_offsets() {
        const BUCKET: u64 = 512;
        let data = varied_peaks(20_000);
        let len = data.len() as u64 * BUCKET;
        let span = 4_000 * BUCKET;

        let draw = |start: u64| {
            let visible = start..start + span;
            let grid = Grid::new(&data, 0, len, &visible, span, 1_000);
            let frames = grid.frames;
            let columns = grid.channel(&data, 0);
            assert!(columns.iter().all(|&(frame, _, _)| frame % frames == 0));
            columns
                .into_iter()
                .map(|(frame, low, high)| (frame, (low, high)))
                .collect::<std::collections::BTreeMap<_, _>>()
        };

        let starts = [
            0,
            37 * BUCKET + 100,
            1_234 * 517,
            3_001 * BUCKET + 511,
            9_999 * 333,
        ];
        let drawn = starts.map(draw);

        for a in &drawn {
            for b in &drawn {
                for (frame, envelope) in a {
                    if let Some(other) = b.get(frame) {
                        assert_eq!(envelope, other, "column at {frame} changed with the view");
                    }
                }
            }
        }

        assert!(drawn[0].keys().filter(|f| drawn[1].contains_key(f)).count() > 100);
    }
}
