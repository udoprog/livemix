//! The realtime analyzer (RTA) panel.
//!
//! Combines every channel that has analysis enabled into one coloured bar per
//! frequency band on a shared perceptual-frequency axis, in the style of an
//! X32's on-screen RTA. Hovering a band reveals its frequency range and the
//! level, in dB, of every enabled analyzer.
//!
//! Ports contribute one trace each; a bus contributes one trace per enabled link
//! (that is what the audio engine publishes). A stereo source is analyzed a
//! channel at a time, so its level readout has one entry per side, labelled `L`
//! and `R` the way the mixer labels them. Native band magnitudes and their exact
//! frequency ranges arrive together.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU32, Ordering};

use api::{BusId, ChainHost, Insertion, PortId, SampleTarget};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, UnwrapThrowExt};
use web_sys::{Element, MouseEvent, ResizeObserver};
use yew::prelude::*;

use crate::components::ballistics::{Attack, Ballistics, FrameClock, Release};
use crate::components::plugin_curve::{EqOverlay, Viewport};
use crate::components::{Headroom, MeterConfig};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::{Global, GlobalSamples};

/// Plot viewBox. The plot fills the whole box (`preserveAspectRatio="none"`), so
/// a pointer's horizontal fraction maps linearly onto this width.
const VB_W: f64 = 1000.0;
const VB_H: f64 = 300.0;

/// Where a trace's colour ramp turns, as a multiple of the configured headroom.
///
/// **The upper turn is the headroom itself** (`MeterConfig::headroom`), so the
/// analyzer calls "close to clipping" what every meter and every peak readout
/// calls it — it was a `-18.0` written here, true of the default and of nothing
/// else. The lower turn is twice that, which is what keeps the ramp its own
/// shape whichever answer the headroom is set to.
const BAND1_OF_BAND2: f32 = 2.0;

/// Dynamic range of a *spectrum*, in dB below full scale: `0 dB` at the top of
/// the plot, `-FLOOR_DB` at the bottom, whatever the labelled scale beside it
/// says. Also the default of that scale, which is the analyzer's own use of this
/// plot, where the two coincide. See [`Props::floor_db`].
const FLOOR_DB: f64 = 54.0;

static NEXT_VIEW_ID: AtomicU32 = AtomicU32::new(1);

/// One pointer location translated onto the plot's live axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PlotPoint {
    pub(crate) freq: f64,
    pub(crate) db: f64,
}

/// Distinct trace colours, cycled by series index. A dedicated palette keeps
/// overlaid traces legible regardless of the channels' own (often similar)
/// colours.
const PALETTE: [&str; 8] = [
    "#4fc3f7", "#ff8a65", "#81c784", "#ba68c8", "#ffd54f", "#4db6ac", "#f06292", "#a1887f",
];

/// The gridlines and labels for a plot running from `ceiling` down to `-floor`.
///
/// Stepped out from unity in both directions rather than down from the top, so
/// that 0 dB always carries a line: it is the one value on this axis that means
/// something on its own, whether the plot is measuring a level against full
/// scale or a curve against flat.
///
/// The step is picked to land on both ends of either scale this plot is used
/// at (ten for the analyzer's sixty decibels of range, twelve for an
/// equalizer's twenty-four either side of unity), so the ends are labelled
/// rather than falling between marks.
fn db_lines(ceiling: f64, floor: f64) -> Vec<f64> {
    let step = if ceiling + floor > 48.0 { 10.0 } else { 12.0 };
    let mut lines = Vec::new();

    let above = (ceiling / step).floor() as i32;
    let below = (floor / step).floor() as i32;

    for n in (1..=above).rev() {
        lines.push(f64::from(n) * step);
    }

    for n in 0..=below {
        lines.push(-f64::from(n) * step);
    }

    lines
}

/// Frequency gridlines/labels (Hz), drawn only where they fall within range.
const FREQ_LINES: [f64; 5] = [0.0, 100.0, 1000.0, 10000.0, 20000.0];

/// How far across the plot a frequency mark has to be before its label is hung
/// from the right edge instead of centred on the mark.
///
/// A little short of the edge itself, because what has to fit is half a label
/// rather than none of one, and the plot is measured in its own units here where
/// the text is measured in pixels.
const LABEL_EDGE_FRACTION: f64 = 0.94;

/// Every analyzer trace's displayed levels, moved under the shared ballistics.
///
/// The analyzer's span is its whole dB range, so "Slow" here covers the same
/// visual distance in the same time as it does on a channel meter.
#[derive(Default)]
struct BallisticsDisplay {
    clock: FrameClock,
    levels: BTreeMap<(SampleTarget, usize), Vec<f32>>,
}

impl BallisticsDisplay {
    /// Start one display frame and return its elapsed time. The clock is shared
    /// by every series so channels decay in lockstep.
    fn begin_frame(&mut self) -> f32 {
        self.clock.tick()
    }

    /// Move rising and falling bars at their independently selected rates.
    fn apply(
        &mut self,
        key: (SampleTarget, usize),
        incoming: Vec<f32>,
        elapsed: f32,
        ballistics: Ballistics,
    ) -> Vec<f32> {
        let held = self.levels.entry(key).or_insert_with(|| incoming.clone());

        if held.len() != incoming.len() {
            *held = incoming;
            return held.clone();
        }

        for (displayed, next) in held.iter_mut().zip(incoming) {
            *displayed = ballistics.advance(*displayed, next, elapsed, FLOOR_DB as f32);
        }

        held.clone()
    }
}

/// One analyzer trace: a name, colour, and its per-band levels in dB.
struct Series {
    name: AttrValue,
    color: &'static str,
    db: Vec<f32>,
}

/// One native logarithmic range and its exact horizontal extent.
struct Band {
    f_lo: f64,
    f_hi: f64,
    t_lo: f64,
    t_hi: f64,
}

fn analyzer_bands(view: &Viewport, ranges: &[api::SpectrumBand]) -> Vec<Band> {
    ranges
        .iter()
        .map(|range| Band {
            f_lo: f64::from(range.lower_hz),
            f_hi: f64::from(range.upper_hz),
            t_lo: view.x_of(f64::from(range.lower_hz)) / view.width,
            t_hi: view.x_of(f64::from(range.upper_hz)) / view.width,
        })
        .collect()
}

fn bands_for_width(width: f64) -> usize {
    let bands = (width / 6.0).round() as usize;
    let quantized = bands.div_ceil(4) * 4;
    quantized.clamp(api::MIN_SPECTRUM_BANDS, api::MAX_SPECTRUM_BANDS)
}

pub(crate) enum Msg {
    /// Something this component reads moved.
    Changed,
    /// The connection was remade, so the analyzer view has to be
    /// registered with the server again.
    Reconnected,
    SetL10n(L10n),
    SetSamples(GlobalSamples),
    /// The meter settings moved, which is where the colour ramp's turns come
    /// from; see [`magnitude_color`].
    SetMeters(MeterConfig),
    Hover(Option<f64>),
    SetAttack(Attack),
    SetRelease(Release),
    Resize(f64),
    /// Drop one source from the analyzer, by turning its own toggle off.
    RemoveSource(SampleTarget),
    /// Take one source out of the *drawing*, leaving its analysis running.
    ///
    /// A different question from [`Msg::RemoveSource`], and the reason both
    /// exist: removing is about what the mixer is measuring, filtering is about
    /// what this panel is showing. A stereo pair drawn over the one trace you
    /// are trying to read is a reason to stop looking at it, not a reason to
    /// stop analyzing it — and stopping the analysis is what costs the setting
    /// on the strip, which is somebody else's answer.
    FilterSource(SampleTarget),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// Restrict the analyzer to one mixer target. `None` is the main RTA,
    /// which combines every target whose analyzer is enabled.
    #[prop_or_default]
    pub(crate) target: Option<SampleTarget>,
    /// Where on that target to read.
    ///
    /// The view's own rather than the strip's: an analyzer inside a plugin has
    /// to read where the plugin sits, which neither is where the strip's meter
    /// reads nor should follow it when it moves. The strip's own RTA passes the
    /// strip's setting and so is unchanged.
    #[prop_or_default]
    pub(crate) insertion: Insertion,
    /// Explicit response curves for an embedded equalizer editor.
    #[prop_or_default]
    pub(crate) equalizers: Vec<crate::state::Plugin>,
    /// Fallback sample rate before the first spectrum frame reaches the UI.
    #[prop_or_default]
    pub(crate) sample_rate: f32,
    /// Extra headroom for response curves that boost above unity.
    #[prop_or_default]
    pub(crate) ceiling_db: f64,
    /// How far below unity the labelled scale reaches.
    ///
    /// The analyzer's own [`FLOOR_DB`] by default, which is the dynamic range a
    /// spectrum is read over. An equalizer editor asks for its band range
    /// instead: the scale there is describing a *curve*, and sixty decibels of
    /// it spent on cuts nothing can be dialled to leaves the whole of what the
    /// equalizer does crammed into the top third of the plot.
    ///
    /// This is the scale the grid, its labels and the response curve are drawn
    /// against. The spectrum is not: it keeps its own [`FLOOR_DB`] whatever the
    /// scale says, because the two are different quantities that happen to share
    /// an axis (one is a level against full scale, the other a gain against
    /// flat), and squeezing the spectrum into an equalizer's range would flatten
    /// everything quieter than a cut it could make into the floor.
    #[prop_or(FLOOR_DB)]
    pub(crate) floor_db: f64,
    /// Anything the owner wants laid over the plot, given the viewport the plot
    /// was drawn in.
    ///
    /// A render callback rather than plain children: where a frequency and a
    /// level land depends on the live sample rate and the band resolution the
    /// plot settled on, both of which are decided here. Handing the viewport out
    /// is what keeps an overlay on the same axes as the spectrum instead of on
    /// its own idea of them.
    #[prop_or_default]
    pub(crate) overlay: Option<Callback<Viewport, Html>>,
    /// Reports a double-click on the plot backdrop in axis coordinates.
    #[prop_or_default]
    pub(crate) onplotdoubleclick: Callback<PlotPoint>,
    /// Controlled attack setting for the main RTA. Embedded analyzers leave
    /// this unset and retain their own local selection.
    #[prop_or_default]
    pub(crate) attack: Option<Attack>,
    /// Reports an attack selection to the layout-owning window manager.
    #[prop_or_default]
    pub(crate) onattack: Callback<Attack>,
    /// Controlled release setting for the main RTA. Embedded analyzers leave
    /// this unset and retain their own local selection.
    #[prop_or_default]
    pub(crate) release: Option<Release>,
    /// Reports a release selection to the layout-owning window manager.
    #[prop_or_default]
    pub(crate) onrelease: Callback<Release>,
    /// The sources this panel is *not* drawing.
    ///
    /// Wholly the owner's, with no local fallback — unlike the two ballistics
    /// above, which an embedded analyzer keeps for itself. An embedded one is
    /// fixed to a single target and lists no sources at all, so the only panel
    /// that can filter is the analyzer window, and that one always has a
    /// window manager behind it holding the answer.
    #[prop_or_default]
    pub(crate) hidden: BTreeSet<SampleTarget>,
    /// Reports that one source's visibility was flipped. The target, not the
    /// whole set: the owner holds the set and this says which of it moved.
    #[prop_or_default]
    pub(crate) onfilter: Callback<SampleTarget>,
}

pub(crate) struct Rta {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a listener is how you
    /// stop watching.
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _plugins: Listener<Change<ChainHost>>,
    _connection: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    samples: GlobalSamples,
    _samples_handle: ContextHandle<GlobalSamples>,
    /// Read for one setting: where a level stops being comfortable, which is
    /// where a trace's colour turns.
    meters: MeterConfig,
    _meters_handle: ContextHandle<MeterConfig>,
    hover: Option<f64>,
    svg_ref: NodeRef,
    attack: Attack,
    release: Release,
    displayed: RefCell<BallisticsDisplay>,
    view_id: u32,
    requested_bands: usize,
    registered: bool,
    resize_observer: Option<ResizeObserver>,
    resize_callback: Option<Closure<dyn FnMut()>>,
}

impl Component for Rta {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        // The analyzer draws what is being analyzed and the equalizer curves
        // shaping it, so it watches the strips that carry an analyzer toggle and
        // the chains behind them.
        let link = ctx.link();
        let _ports = global.on_ports(link.callback(|_| Msg::Changed));
        let _buses = global.on_buses(link.callback(|_| Msg::Changed));
        let _plugins = global.on_plugins(link.callback(|_| Msg::Changed));
        let _connection = global.on_connection(link.callback(|()| Msg::Reconnected));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");
        let (samples, _samples_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetSamples))
            .expect_throw("missing global samples");
        let (meters, _meters_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetMeters))
            .expect_throw("missing meter config");
        Self {
            global,
            _global_handle,
            _ports,
            _buses,
            _plugins,
            _connection,
            l10n,
            _l10n_handle,
            samples,
            _samples_handle,
            meters,
            _meters_handle,
            hover: None,
            svg_ref: NodeRef::default(),
            attack: ctx.props().attack.unwrap_or_default(),
            release: ctx.props().release.unwrap_or_default(),
            displayed: RefCell::new(BallisticsDisplay::default()),
            view_id: NEXT_VIEW_ID.fetch_add(1, Ordering::Relaxed),
            requested_bands: api::DEFAULT_SPECTRUM_BANDS,
            registered: false,
            resize_observer: None,
            resize_callback: None,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Changed => {}
            Msg::Reconnected => {
                // What this view registered with the server went with the old
                // connection, so it has to be asked for again.
                self.registered = false;

                if let Some(element) = self.svg_ref.cast::<Element>() {
                    ctx.link()
                        .send_message(Msg::Resize(element.get_bounding_client_rect().width()));
                }
            }
            Msg::SetL10n(l10n) => self.l10n = l10n,
            Msg::SetSamples(samples) => self.samples = samples,
            Msg::SetMeters(meters) => self.meters = meters,
            Msg::Hover(hover) => self.hover = hover,
            Msg::SetAttack(attack) => {
                if self.attack == attack {
                    return false;
                }

                self.attack = attack;
                ctx.props().onattack.emit(attack);
            }
            Msg::SetRelease(release) => {
                if self.release == release {
                    return false;
                }

                self.release = release;
                ctx.props().onrelease.emit(release);
            }
            Msg::Resize(width) => {
                let bands = bands_for_width(width);

                if self.registered && bands == self.requested_bands {
                    return false;
                }

                self.requested_bands = bands;
                self.registered = true;
                self.global.set_analyzer_setting(
                    self.view_id,
                    ctx.props().target,
                    ctx.props().insertion,
                    "bands",
                    api::Value::i64(bands as i64),
                );
                return false;
            }
            Msg::RemoveSource(target) => {
                // A source leaves the analyzer the same way it joined it: by its
                // own toggle. Nothing here is analyzer-only state, so the strip
                // the source belongs to stays in step without being told.
                match target {
                    SampleTarget::Port { id } => self.global.set_port_analyze(id, false),
                    SampleTarget::Bus { id } => self.global.set_bus_analyze(id, false),
                    SampleTarget::BusInput { bus, port } => {
                        self.global.set_bus_input_analyze(bus, port, false)
                    }
                    // A plugin has no persistent analyzer toggle to clear: its
                    // spectrum exists for exactly as long as its editor is open,
                    // and this list only ever holds the sources of the combined
                    // RTA, which a plugin is never one of.
                    SampleTarget::Plugin { .. } | SampleTarget::PluginOut { .. } => {}
                }

                return false;
            }
            Msg::FilterSource(target) => {
                // Nothing is held here: the set is the window's, so the answer
                // comes back as a prop and the redraw comes with it. Answering
                // locally as well would be the same fact in two places, and the
                // one that is not stored is the one that would win.
                ctx.props().onfilter.emit(target);
                return false;
            }
        }

        true
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if let Some(attack) = ctx.props().attack {
            self.attack = attack;
        }

        if let Some(release) = ctx.props().release {
            self.release = release;
        }

        if ctx.props().target != old.target {
            self.registered = false;
            let width = self
                .svg_ref
                .cast::<Element>()
                .map(|element| element.get_bounding_client_rect().width())
                .unwrap_or(380.0);
            ctx.link().send_message(Msg::Resize(width));
        }

        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if self.resize_observer.is_none() {
            let svg_ref = self.svg_ref.clone();
            let link = ctx.link().clone();
            let callback = Closure::new(move || {
                let Some(element) = svg_ref.cast::<Element>() else {
                    return;
                };

                link.send_message(Msg::Resize(element.get_bounding_client_rect().width()));
            });
            let observer = ResizeObserver::new(callback.as_ref().unchecked_ref())
                .expect_throw("resize observer");

            self.resize_observer = Some(observer);
            self.resize_callback = Some(callback);
        }

        // The main analyzer initially renders a waiting state without an SVG.
        // Observe on every render so the plot is picked up as soon as its first
        // spectrum arrives; observing the same element again is idempotent.
        if let (Some(observer), Some(element)) = (
            self.resize_observer.as_ref(),
            self.svg_ref.cast::<Element>(),
        ) {
            observer.observe(&element);
        }
    }

    fn destroy(&mut self, _: &Context<Self>) {
        if let Some(observer) = self.resize_observer.take() {
            observer.disconnect();
        }

        // Sending is synchronous, and the model outlives this component, so the
        // reply is still accounted for even though nothing here is left to hear
        // it.
        self.global.remove_analyzer_view(self.view_id);
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let global = &self.global;
        let samples = &self.samples;

        // Hover position is a fraction across the plot width (0..1), or None.
        let hover = self.hover;

        // Collect the analyzed targets, in a stable order, with a display name
        // and the point each is read at.
        //
        // A view aimed at one target reads where that view asked to. The
        // aggregate analyzer is the other case: it shows each strip's *own*
        // analyzer, which reads where that strip's meter does, so the point
        // comes from the strip rather than from here.
        //
        // Resolved through `SampleTarget::tap`, exactly as `set_analyzer_setting`
        // does on the way out. A plugin is one target with one tap, so what it
        // is *read* at has to be what it was *registered* at: asking for one
        // and looking up the other is a spectrum that is published and never
        // found.
        let mut targets: Vec<(SampleTarget, Insertion, AttrValue)> = Vec::new();
        if let Some(target) = ctx.props().target {
            targets.push((
                target,
                target.tap(ctx.props().insertion),
                target_name(global, &self.l10n, target),
            ));
        } else {
            let ports = global.ports().borrow();
            let buses = global.buses().borrow();

            for p in ports.values() {
                if p.analyze {
                    targets.push((
                        SampleTarget::Port { id: p.id },
                        p.meter,
                        AttrValue::from(p.name.clone()),
                    ));
                }
            }

            for b in buses.values() {
                // The bus and each route into it carry their own
                // toggles, so one can be examined without the rest of the bus
                // drawing traces beside it.
                if b.analyze {
                    targets.push((
                        SampleTarget::Bus { id: b.id },
                        b.meter,
                        AttrValue::from(b.name.clone()),
                    ));
                }

                // Sort links for a stable trace order across frames.
                let mut links: Vec<_> = b
                    .inputs
                    .iter()
                    .filter(|(_, l)| l.enabled && l.analyze)
                    .map(|(&port, l)| (port, l.meter))
                    .collect();

                links.sort();

                for (port, meter) in links {
                    let name = AttrValue::from(match ports.get(&port) {
                        Some(from) => format!("{} · {}", b.name, from.name),
                        None => b.name.clone(),
                    });

                    targets.push((SampleTarget::BusInput { bus: b.id, port }, meter, name));
                }
            }
        }

        let borrow = samples.samples().borrow();
        let sample_rate = f64::from((borrow.sample_rate() as f32).max(ctx.props().sample_rate));

        // Expand each target into one entry per channel it published, so a stereo
        // source draws a trace per side rather than being summarized by one. The
        // channel count comes from the frame itself, so it always matches the data.
        let traces: Vec<(SampleTarget, Insertion, usize, AttrValue)> = targets
            .iter()
            .flat_map(|(target, at, name)| {
                let at = *at;
                let channels = borrow.spectrum_channels(*target, at);

                (0..channels).map(move |channel| {
                    // A mono target is just its name; a stereo one names its sides,
                    // matching how the mixer labels them.
                    let name = if channels > 1 {
                        let side = if channel == 0 { "L" } else { "R" };
                        AttrValue::from(format!("{name} {side}"))
                    } else {
                        name.clone()
                    };

                    (*target, at, channel, name)
                })
            })
            .collect();

        let published_count = traces
            .iter()
            .filter_map(|(t, at, channel, ..)| borrow.spectrum(*t, *at, *channel))
            .map(<[f32]>::len)
            .find(|&n| n >= 3);

        // The main analyzer waits for real spectrum data. An embedded equalizer
        // can draw its response immediately, before its first analyzer frame.
        let waiting =
            (published_count.is_none() && ctx.props().target.is_none()) || sample_rate <= 0.0;

        // **The plot is what is waiting, not the panel.** This used to return
        // the whole window as one line of text, which took the list of sources
        // with it — so somebody who had turned three analyzers on and was
        // looking at a mixer with no signal in it could neither see which three
        // nor turn one back off, and the one door out was to go and find each
        // strip again. The list says what is being analyzed whether or not
        // anything is arriving; that is the question it answers.
        let plot = if waiting {
            html! {
                <div class="rta-plot-wrap rta-plot-waiting">
                    <div class="rta-empty">{self.l10n.text("rta-waiting")}</div>
                </div>
            }
        } else {
            let f_max = sample_rate / 2.0;
            let published = borrow.spectrum_bands();

            // A frame's own ranges are only usable when they describe the magnitudes
            // that arrived with it. An embedded equalizer draws before its first
            // frame, when there are neither, and falls back to the resolution it
            // asked for, since otherwise it would have no axis to place anything on.
            let ranges = if !published.is_empty() && published.len() == published_count.unwrap_or(0)
            {
                published.to_vec()
            } else {
                (0..self.requested_bands)
                    .map(|index| {
                        api::spectrum_band(index, self.requested_bands, sample_rate as u32)
                    })
                    .collect()
            };

            let view = Viewport {
                width: VB_W,
                height: VB_H,
                f_min: 0.0,
                f_max,
                zero_fraction: 1.0 / ranges.len().max(1) as f64,
                floor_db: ctx.props().floor_db,
                ceiling_db: ctx.props().ceiling_db,
            };

            let bands = analyzer_bands(&view, &ranges);

            let x_of = |f: f64| view.x_of(f);
            let y_of = |db: f64| view.y_of(db);

            // A spectrum is a level against full scale, and is drawn over the whole
            // height whatever scale the grid is labelled in; see `Props::floor_db`.
            // On the analyzer the two are the same mapping, which is why this was one
            // of them until an equalizer wanted a scale of its own.
            let spectrum_y = |db: f64| ((-db) / FLOOR_DB).clamp(0.0, 1.0) * VB_H;

            // Build a trace (per-band dB) for each analyzed channel that has data.
            let mut displayed = self.displayed.borrow_mut();
            let elapsed = displayed.begin_frame();
            let ballistics = Ballistics::new(self.attack, self.release);

            let series: Vec<Series> = traces
                .iter()
                .enumerate()
                .filter_map(|(i, (target, at, channel, name))| {
                    // Filtered out of the drawing, and *after* the numbering:
                    // `i` is what picks the colour, so a source dropped out of
                    // the picture must not shuffle the colours of the ones left
                    // in it. A trace that changed colour when its neighbour was
                    // hidden would undo the whole point of hiding it.
                    if ctx.props().hidden.contains(target) {
                        return None;
                    }

                    let magnitudes = borrow.spectrum(*target, *at, *channel)?;

                    if magnitudes.len() < 3 {
                        return None;
                    }

                    // Floored at the level this project treats as silence, so a
                    // band that has decayed away reads as gone rather than as an
                    // arbitrarily small number.
                    let incoming = magnitudes
                        .iter()
                        .take(bands.len())
                        .map(|&mag| dsp::to_db(mag))
                        .collect();
                    let db = displayed.apply((*target, *channel), incoming, elapsed, ballistics);

                    Some(Series {
                        name: name.clone(),
                        color: PALETTE[i % PALETTE.len()],
                        db,
                    })
                })
                .collect();

            let db_lines = db_lines(ctx.props().ceiling_db, ctx.props().floor_db);

            // The SVG contains only geometry. Labels are HTML overlays so their text
            // remains the same physical size when a floating window is resized.
            let db_grid = db_lines.iter().map(|&db| {
        let y = y_of(db);
        html! { <line class="rta-grid" x1="0" y1={y.to_string()} x2={VB_W.to_string()} y2={y.to_string()} /> }
    });

            let db_labels = db_lines.iter().map(|&db| {
                let y = y_of(db);
                let edge = if db >= ctx.props().ceiling_db {
                    "rta-axis-label-top"
                } else if db <= -ctx.props().floor_db {
                    "rta-axis-label-bottom"
                } else {
                    "rta-axis-label-middle"
                };

                html! {
                    <span
                        class={classes!("rta-axis-label", "rta-db-label", edge)}
                        style={format!("top: {}%", y / VB_H * 100.0)}
                    >
                        {format!("{db:.0} dB")}
                    </span>
                }
            });

            // Frequency marks within range. Collected rather than filtered twice
            // because the labels need to know which of them is the last one.
            let freqs = FREQ_LINES
                .iter()
                .copied()
                .filter(|&f| f < f_max)
                .collect::<Vec<_>>();

            let freq_grid = freqs
            .iter()
            .map(|&f| {
                let x = x_of(f);
                html! { <line class="rta-grid" x1={x.to_string()} y1="0" x2={x.to_string()} y2={VB_H.to_string()} /> }
            })
            .collect::<Html>();

            let freq_labels = freqs.iter().map(|&f| {
                let x = x_of(f);

                // A label at either end is pulled inside rather than centred on its
                // own mark. Half of one hanging past the edge is not merely untidy:
                // these are absolutely positioned, so a box past the edge is
                // scrollable overflow, and the panel grows a horizontal scrollbar
                // over a few pixels of text.
                //
                // Decided by where the mark is, not by it being the last one. The
                // top mark is 20 kHz and the plot reaches Nyquist, so the last mark
                // is against the edge at the usual rates and well inside it at the
                // ones that do not get that far, and a label pulled in from a mark
                // that had room is a label no longer over the line it names.
                let edge = if f == 0.0 {
                    Some("rta-frequency-label-start")
                } else if x / VB_W >= LABEL_EDGE_FRACTION {
                    Some("rta-frequency-label-end")
                } else {
                    None
                };

                html! {
                    <span
                        class={classes!("rta-axis-label", "rta-frequency-label", edge)}
                        style={format!("left: {}%", x / VB_W * 100.0)}
                    >
                        {fmt_freq(f)}
                    </span>
                }
            });

            // The analyzer has one bar per frequency band. Multiple enabled sources
            // contribute their loudest value to it; their individual values remain in
            // the hover readout below.
            let gap = VB_W / bands.len().max(1) as f64 * 0.14;

            // Where the ramp turns, which is what every meter in the application
            // calls "close to clipping"; see `magnitude_color`.
            let headroom = self.meters.headroom;

            let bars = bands.iter().enumerate().map(|(band_index, band)| {
                let db = series
                    .iter()
                    .filter_map(|series| series.db.get(band_index))
                    .copied()
                    .fold(-FLOOR_DB as f32, f32::max);
                let slot_x = band.t_lo * VB_W;
                let slot_width = (band.t_hi - band.t_lo) * VB_W;
                let bar_width = (slot_width - gap).max(1.0);
                let x = slot_x + (slot_width - bar_width) * 0.5;
                let y = spectrum_y(db as f64);

                html! {
                    <rect
                        class="rta-bar"
                        x={x.to_string()}
                        y={y.to_string()}
                        width={bar_width.to_string()}
                        height={(VB_H - y).max(0.0).to_string()}
                        style={format!("fill: {}", magnitude_color(db, headroom))}
                    />
                }
            });

            // Only what the owner handed down, which is the equalizer editor's own
            // curve over its own spectrum. The analyzer window draws none: it is
            // there to show what the signal *is*, and every analyzed channel's chain
            // laid over it made it a picture of what several unrelated equalizers
            // are doing instead: a wall of curves belonging to strips you were not
            // looking at, in colours that only meant which trace they came from.
            let explicit_overlay = (!ctx.props().equalizers.is_empty()).then(|| {
                html! {
                    <EqOverlay
                        plugins={ctx.props().equalizers.clone()}
                        rate={sample_rate as f32}
                        view={view}
                        color={"#4fc3f7".to_owned()}
                    />
                }
            });

            // Hover cursor + readout.
            let cursor = hover.map(|t| {
        let x = t * VB_W;
        html! { <line class="rta-cursor" x1={x.to_string()} y1="0" x2={x.to_string()} y2={VB_H.to_string()} /> }
    });

            // The band the hover falls in: the one whose extent covers it, or the
            // last, since nothing lies beyond the right edge. A plot that has not
            // settled on a resolution yet has no bands to report at all.
            let hovered = hover.and_then(|t| {
                let last = bands.len().checked_sub(1)?;
                let index = bands.iter().position(|b| t < b.t_hi).unwrap_or(last);
                Some((index, bands.get(index)?))
            });

            let readout = match hovered {
                Some((bi, band)) => {
                    let rows = series.iter().map(|s| {
                    let db = s.db.get(bi).copied().unwrap_or(dsp::SILENCE_DB);
                    html! {
                        <div class="rta-readout-row">
                            <span class="rta-swatch" style={format!("background: {}", s.color)} />
                            <span class="rta-readout-name">{s.name.clone()}</span>
                            <span class="rta-readout-db">{fmt_level(db)}</span>
                        </div>
                    }
                });

                    html! {
                        <div class="rta-readout">
                            <div class="rta-readout-freq">{format!("{} – {}", fmt_freq(band.f_lo), fmt_freq(band.f_hi))}</div>
                            { for rows }
                        </div>
                    }
                }
                None => html! {
                    <div class="rta-readout rta-readout-idle">{self.l10n.text("rta-hover")}</div>
                },
            };

            let onmousemove = {
                let link = ctx.link().clone();
                let svg_ref = self.svg_ref.clone();
                Callback::from(move |e: MouseEvent| {
                    let Some(el) = svg_ref.cast::<Element>() else {
                        return;
                    };

                    // Measure the svg directly (client_x is viewport-relative), so the
                    // reading is correct no matter which child the event bubbled
                    // from. Yew's delegated dispatch makes `current_target` unreliable.
                    let rect = el.get_bounding_client_rect();
                    let w = rect.width();

                    if w > 0.0 {
                        let t = ((e.client_x() as f64 - rect.left()) / w).clamp(0.0, 1.0);
                        link.send_message(Msg::Hover(Some(t)));
                    }
                })
            };

            let onmouseleave = ctx.link().callback(|_: MouseEvent| Msg::Hover(None));
            let onplotdoubleclick = {
                let svg_ref = self.svg_ref.clone();
                let callback = ctx.props().onplotdoubleclick.clone();

                Callback::from(move |event: MouseEvent| {
                    let Some(svg) = svg_ref.cast::<Element>() else {
                        return;
                    };

                    let rect = svg.get_bounding_client_rect();
                    if rect.width() <= 0.0 || rect.height() <= 0.0 {
                        return;
                    }

                    let across = ((f64::from(event.client_x()) - rect.left()) / rect.width())
                        .clamp(0.0, 1.0);
                    let down = ((f64::from(event.client_y()) - rect.top()) / rect.height())
                        .clamp(0.0, 1.0);

                    callback.emit(PlotPoint {
                        freq: view.freq_at(across),
                        db: view.db_at(down),
                    });
                })
            };

            html! {
                <div class="rta-plot-wrap" ondblclick={onplotdoubleclick}>
                    <svg
                        ref={self.svg_ref.clone()}
                        class="rta-plot"
                        tabindex="0"
                        viewBox={format!("0 0 {VB_W} {VB_H}")}
                        preserveAspectRatio="none"
                        {onmousemove}
                        {onmouseleave}
                    >
                        { for db_grid }
                        { freq_grid }
                        { for bars }
                        { explicit_overlay }
                        { cursor }
                    </svg>
                    { for db_labels }
                    { for freq_labels }
                    { readout }
                    // Last, so anything interactive an owner lays over the plot
                    // is on top of the readout rather than under it.
                    { ctx.props().overlay.as_ref().map(|overlay| overlay.emit(view)) }
                </div>
            }
        };

        let attack_controls = Attack::ALL.into_iter().map(|next| {
            let selected = self.attack == next;
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetAttack(next));

            html! {
                <button
                    type="button"
                    class={classes!("chip", selected.then_some("selected"))}
                    aria-pressed={selected.to_string()}
                    {onclick}
                >
                    {self.l10n.text(next.label())}
                </button>
            }
        });

        let release_controls = Release::ALL.into_iter().map(|next| {
            let selected = self.release == next;
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetRelease(next));

            html! {
                <button
                    type="button"
                    class={classes!("chip", selected.then_some("selected"))}
                    aria-pressed={selected.to_string()}
                    {onclick}
                >
                    {self.l10n.text(next.label())}
                </button>
            }
        });

        // What the analyzer is drawing, listed under the plot so it can be read
        // off the panel and so a source can be dropped without going back to
        // find the strip it came from. An embedded analyzer is fixed to one
        // target and has nothing to list.
        let sources = ctx.props().target.is_none().then(|| {
            let rows = targets
                .iter()
                .map(|(target, _, name)| {
                    let target = *target;
                    let hidden = ctx.props().hidden.contains(&target);

                    // The swatch is the colour of the source's first trace, so a
                    // row and the trace it names are recognisably the same
                    // thing. A source that has not published a frame yet has no
                    // trace to take a colour from.
                    //
                    // Filtered out, it is the same colour drawn hollow — the
                    // row still says which trace it *would* be, which is what
                    // makes putting it back a decision rather than a guess.
                    let color = traces
                        .iter()
                        .position(|(t, ..)| *t == target)
                        .map(|i| PALETTE[i % PALETTE.len()])
                        .map(|color| {
                            if hidden {
                                format!("box-shadow: inset 0 0 0 1px {color}")
                            } else {
                                format!("background: {color}")
                            }
                        });

                    let onremove = ctx
                        .link()
                        .callback(move |_: MouseEvent| Msg::RemoveSource(target));
                    let onfilter = ctx
                        .link()
                        .callback(move |_: MouseEvent| Msg::FilterSource(target));

                    let title = if hidden { "rta-show" } else { "rta-hide" };

                    html! {
                        <div
                            class={classes!("rta-source", hidden.then_some("rta-source-hidden"))}
                            data-test="rta-source"
                        >
                            // The swatch and the name are one press, and the
                            // bin is another beside it: a button inside a button
                            // is markup the browser takes apart, which is the
                            // same reason a tab carries its own close.
                            <button
                                class="rta-source-filter"
                                data-test="rta-source-filter"
                                aria-pressed={(!hidden).to_string()}
                                title={self.l10n.msg(title, &args([("name", name.as_str())]))}
                                onclick={onfilter}
                            >
                                <span class="rta-swatch" style={color} />
                                <span class="rta-source-name">{name.clone()}</span>
                            </button>
                            <button
                                class="rta-source-remove"
                                data-test="rta-source-remove"
                                title={self.l10n.msg("rta-stop", &args([("name", name.as_str())]))}
                                onclick={onremove}
                            >
                                <span class="icon x-mark" />
                            </button>
                        </div>
                    }
                })
                .collect::<Vec<_>>();

            // The panel stays open with nothing in it, so it has to say why it
            // is empty rather than just looking broken.
            if rows.is_empty() {
                return html! {
                    <div class="rta-sources rta-sources-empty">
                        {self.l10n.text("rta-empty")}
                    </div>
                };
            }

            html! { <div class="rta-sources">{ for rows }</div> }
        });

        html! {
            <div class={classes!("rta", ctx.props().target.is_some().then_some("rta-embedded"))}>
                <div class="rta-toolbar">
                    <div class="rta-ballistics">
                        <span class="rta-ballistics-label">{self.l10n.text("meters-attack")}</span>
                        <div class="chips" role="group" aria-label="RTA bar attack time">
                            { for attack_controls }
                        </div>
                    </div>
                    <div class="rta-ballistics">
                        <span class="rta-ballistics-label">{self.l10n.text("meters-release")}</span>
                        <div class="chips" role="group" aria-label="RTA bar release time">
                            { for release_controls }
                        </div>
                    </div>
                </div>
                {plot}
                {sources}
            </div>
        }
    }
}

fn target_name(global: &Global, l10n: &L10n, target: SampleTarget) -> AttrValue {
    match target {
        SampleTarget::Port { id } => global
            .ports()
            .borrow()
            .get(&id)
            .map(|port| AttrValue::from(port.name.clone()))
            .unwrap_or_else(|| l10n.text("rta-unnamed-port")),
        SampleTarget::Bus { id } => global
            .buses()
            .borrow()
            .get(&id)
            .map(|bus| AttrValue::from(bus.name.clone()))
            .unwrap_or_else(|| l10n.text("rta-unnamed-bus")),
        SampleTarget::BusInput { bus, port } => {
            let bus = global
                .buses()
                .borrow()
                .get(&bus)
                .map(|bus| AttrValue::from(bus.name.clone()))
                .unwrap_or_else(|| l10n.text("rta-unnamed-bus"));
            let port = global
                .ports()
                .borrow()
                .get(&port)
                .map(|port| port.name.clone());

            port.map(|port| AttrValue::from(format!("{bus} · {port}")))
                .unwrap_or(bus)
        }
        // Only ever reached if a plugin's spectrum is drawn somewhere that names
        // its sources, which its editor does not; and an output's meter is drawn
        // beside a name the matrix has already written.
        SampleTarget::Plugin { host, id } | SampleTarget::PluginOut { host, id, .. } => global
            .plugins()
            .borrow()
            .chain(host)
            .iter()
            .find(|p| p.id == id)
            .map(|p| AttrValue::from(p.kind.label()))
            .unwrap_or_else(|| l10n.text("rta-unnamed-plugin")),
    }
}

/// Format a band level for the readout.
///
/// A band that has decayed to the analyzer's floor is not at some very small
/// level, it is silent, and saying so is both shorter and truer than the number
/// the floor happens to be.
fn fmt_level(db: f32) -> String {
    if db <= dsp::SILENCE_DB {
        "-∞ dB".to_owned()
    } else {
        format!("{db:.1} dB")
    }
}

/// Format a frequency compactly for axis labels and the readout.
fn fmt_freq(f: f64) -> String {
    if f >= 1000.0 {
        format!("{:.1} kHz", f / 1000.0)
    } else {
        format!("{f:.0} Hz")
    }
}

/// X32-style magnitude colour: quiet content is blue, approaching clipping
/// moves smoothly through orange and then red.
fn magnitude_color(db: f32, headroom: Headroom) -> String {
    const BLUE: [u8; 3] = [45, 137, 255];
    const ORANGE: [u8; 3] = [255, 152, 0];
    const RED: [u8; 3] = [244, 52, 52];

    let band2 = headroom.db();
    let band1 = band2 * BAND1_OF_BAND2;

    let (from, to, amount) = if db <= band1 {
        (BLUE, BLUE, 0.0)
    } else if db < band2 {
        (BLUE, ORANGE, (db - band1) / (band2 - band1))
    } else {
        (ORANGE, RED, ((db - band2) / (0.0 - band2)).clamp(0.0, 1.0))
    };

    let mix = |channel: usize| {
        (f32::from(from[channel]) + (f32::from(to[channel]) - f32::from(from[channel])) * amount)
            .round() as u8
    };

    format!("rgb({}, {}, {})", mix(0), mix(1), mix(2))
}

#[cfg(test)]
mod tests {
    use super::{
        Attack, BAND1_OF_BAND2, Ballistics, BallisticsDisplay, FLOOR_DB, Headroom, Release,
        Viewport, analyzer_bands, bands_for_width, magnitude_color,
    };
    use api::{PortId, SampleTarget};

    /// How far a tenth of a second moves a value at the rates below.
    ///
    /// Worked out from the display rather than written down as decibels. A rate
    /// is a *time to cross the whole display* (see `ballistics`), so what a
    /// tenth of a second is worth depends on [`FLOOR_DB`], and that is a visual
    /// decision, which has moved before and took these expectations with it.
    /// Both rates named here happen to be 0.6 s, but they are two different
    /// settings on two different enums, so they are stated twice.
    const RELEASE_MEDIUM: f32 = (FLOOR_DB / 0.6 * 0.1) as f32;
    const ATTACK_SLOW: f32 = (FLOOR_DB / 0.6 * 0.1) as f32;

    #[test]
    fn release_falls_at_the_selected_rate() {
        let target = SampleTarget::Port { id: PortId::new(1) };
        let mut display = BallisticsDisplay::default();
        let ballistics = Ballistics::new(Attack::Fast, Release::Medium);

        assert_eq!(
            display.apply((target, 0), vec![-30.0], 0.0, ballistics),
            vec![-30.0]
        );

        // A fast attack has no rate at all: it is wherever the level is.
        assert_eq!(
            display.apply((target, 0), vec![-20.0], 0.1, ballistics),
            vec![-20.0]
        );

        // Falling is rated, so a tenth of a second gets one step of the way
        // towards the level rather than to it.
        assert_eq!(
            display.apply((target, 0), vec![-40.0], 0.1, ballistics),
            vec![-20.0 - RELEASE_MEDIUM]
        );
    }

    #[test]
    fn attack_rises_at_the_selected_rate() {
        let target = SampleTarget::Port { id: PortId::new(1) };
        let mut display = BallisticsDisplay::default();
        let ballistics = Ballistics::new(Attack::Slow, Release::Medium);

        assert_eq!(
            display.apply((target, 0), vec![-50.0], 0.0, ballistics),
            vec![-50.0]
        );

        // Well short of the level it is climbing towards: a slow attack takes
        // the whole display in 0.6 s, and this is a tenth of a second of it.
        assert_eq!(
            display.apply((target, 0), vec![-10.0], 0.1, ballistics),
            vec![-50.0 + ATTACK_SLOW]
        );
    }

    /// Each series keeps its own displayed levels, so one trace moving cannot
    /// drag another with it.
    #[test]
    fn series_are_held_apart_by_their_key() {
        let target = SampleTarget::Port { id: PortId::new(1) };
        let mut display = BallisticsDisplay::default();
        let ballistics = Ballistics::new(Attack::Fast, Release::Medium);

        display.apply((target, 0), vec![-10.0], 0.0, ballistics);
        display.apply((target, 1), vec![-50.0], 0.0, ballistics);

        // Each falls one step from where *it* was, rather than from where the
        // other one was, which is the whole of what a key is for here.
        assert_eq!(
            display.apply((target, 0), vec![-60.0], 0.1, ballistics),
            vec![-10.0 - RELEASE_MEDIUM]
        );
        assert_eq!(
            display.apply((target, 1), vec![-60.0], 0.1, ballistics),
            vec![-50.0 - RELEASE_MEDIUM]
        );
    }

    /// Written against the thresholds rather than against particular decibels.
    /// Where the bands sit is a visual decision: it has moved once already,
    /// which left every line of this test asserting a colour for a level that
    /// was no longer a threshold or a midpoint of anything. It is a *setting*
    /// now, so it is asked of every answer rather than of the default.
    #[test]
    fn magnitude_colour_uses_thresholds_and_smooth_transitions() {
        for headroom in Headroom::ALL {
            let band2 = headroom.db();
            let band1 = band2 * BAND1_OF_BAND2;

            // The three stops the ramp is built from.
            assert_eq!(magnitude_color(band1, headroom), "rgb(45, 137, 255)");
            assert_eq!(magnitude_color(band2, headroom), "rgb(255, 152, 0)");
            assert_eq!(magnitude_color(0.0, headroom), "rgb(244, 52, 52)");

            // Nothing below the first stop is bluer than blue.
            assert_eq!(magnitude_color(band1 - 10.0, headroom), "rgb(45, 137, 255)");

            // And halfway between two stops is the two of them mixed, which is
            // what "smooth" is being asserted about.
            assert_eq!(
                magnitude_color((band1 + band2) / 2.0, headroom),
                "rgb(150, 145, 128)"
            );
            assert_eq!(magnitude_color(band2 / 2.0, headroom), "rgb(250, 102, 26)");
        }
    }

    #[test]
    fn native_bands_are_contiguous_in_frequency_and_display_space() {
        let view = Viewport {
            width: 1000.0,
            height: 300.0,
            f_min: 0.0,
            f_max: 24_000.0,
            zero_fraction: 1.0 / api::DEFAULT_SPECTRUM_BANDS as f64,
            floor_db: FLOOR_DB,
            ceiling_db: 0.0,
        };
        let ranges = (0..api::DEFAULT_SPECTRUM_BANDS)
            .map(|index| api::spectrum_band(index, api::DEFAULT_SPECTRUM_BANDS, 48_000))
            .collect::<Vec<_>>();
        let bands = analyzer_bands(&view, &ranges);

        assert_eq!(bands.first().map(|band| band.f_lo), Some(0.0));
        assert_eq!(bands.last().map(|band| band.f_hi), Some(24_000.0));
        assert!(bands.windows(2).all(|pair| {
            (pair[0].f_hi - pair[1].f_lo).abs() < 0.01 && (pair[0].t_hi - pair[1].t_lo).abs() < 1e-9
        }));
    }

    #[test]
    fn rendered_width_selects_a_bounded_quantized_resolution() {
        assert_eq!(bands_for_width(96.0), api::MIN_SPECTRUM_BANDS);
        assert_eq!(bands_for_width(380.0), 64);
        assert_eq!(bands_for_width(10_000.0), api::MAX_SPECTRUM_BANDS);
    }
}
