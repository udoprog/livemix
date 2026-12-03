//! The window behind the DSP indicator: how much of each graph cycle the mixer
//! spends, and what it has already dropped.

use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;

use musli::{Decode, Encode};

use sockel::{Align, ClusterProps, Gap, Justify, stack};
use web_sys::Element;
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{Choice, Expander, Note, Select, clock, form};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, Value, args};
use crate::state::{GlobalClock, GlobalTimings, Listener};
use crate::ui::{Help, OpenWindows, WindowKind};

/// How many columns the chart draws, whatever it is looking at.
const COLUMNS: u64 = 32;

/// How wide one column is in the chart's own units, and how tall the whole plot
/// is. Only the ratio matters (the drawing is stretched to whatever width the
/// panel gives it), so these are chosen to make the arithmetic below read as
/// percentages.
const SLOT: f64 = 10.0;
const PLOT_HEIGHT: f64 = 100.0;

/// How tall the shortest bar on the health chart is drawn, as a share of the
/// lane it stands in.
const MIN_GLITCH: f64 = 0.3;

/// How tall the health chart is, in the same units [`PLOT_HEIGHT`] is.
const HEALTH_HEIGHT: f64 = 34.0;

/// And how tall one counter's own lane is, when the chart has been expanded into
/// a row per counter. Shorter again: a lane holds one series and is read beside
/// the name and the figure on the same line.
const LANE_HEIGHT: f64 = 14.0;

/// How far the pointer must travel before a press counts as a zoom rather than
/// as a press that wobbled, as a fraction of the plot's width: about a column.
const MIN_DRAG: f64 = 0.03;

/// The spans the chart can be zoomed out to by name, in published windows. The
/// server publishes one a second, so these are seconds.
const SPANS: [(u64, &str); 5] = [
    (60, "dsp-zoom-1m"),
    (5 * 60, "dsp-zoom-5m"),
    (15 * 60, "dsp-zoom-15m"),
    (30 * 60, "dsp-zoom-30m"),
    (60 * 60, "dsp-zoom-60m"),
];

/// What stretch of the history the chart is looking at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) struct View {
    #[musli(skip_default, default = default_span)]
    pub(crate) span: u64,
    #[musli(skip_default)]
    pub(crate) end: Option<u64>,
}

fn default_span() -> u64 {
    View::DEFAULT.span
}

impl Default for View {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl View {
    /// What the window opens at, and what a double-click on the plot goes back
    /// to: the last minute, live.
    pub(crate) const DEFAULT: View = View {
        span: SPANS[0].0,
        end: None,
    };

    /// The windows on the chart, `[start, end)`, resolved against the history as
    /// it now stands.
    fn range(self, first: u64, len: u64) -> Range<u64> {
        let live = first + len;
        let end = self.end.unwrap_or(live).clamp(first, live);
        let span = self.span.max(COLUMNS);
        end.saturating_sub(span)..end
    }
}

/// Everything the chart and the figures under it are drawn from, folded once.
struct Frame {
    columns: Vec<api::TimingSample>,
    live: u64,
    focus: api::TimingSample,
    focused: Range<u64>,
}

impl Frame {
    /// Fold the history into the columns one view draws, and pick out what the
    /// readings are about.
    fn new(
        history: &VecDeque<api::TimingSample>,
        first: u64,
        view: View,
        hover: Option<u64>,
    ) -> Option<Frame> {
        let len = history.len() as u64;

        if len == 0 {
            return None;
        }

        let live = first + len;
        let view = view.range(first, len);
        let columns = columns(history, first, &view);

        let (focus, focused) = match hover {
            Some(column) => (
                columns.get(column as usize).cloned().unwrap_or_default(),
                span_of(&view, column),
            ),
            None => {
                let mut whole = api::TimingSample::default();

                for column in &columns {
                    whole.merge(column);
                }

                (whole, view)
            }
        };

        Some(Frame {
            columns,
            live,
            focus,
            focused,
        })
    }
}

/// The absolute windows one column stands for.
fn span_of(view: &Range<u64>, column: u64) -> Range<u64> {
    let span = view.end.saturating_sub(view.start);
    view.start + span * column / COLUMNS..view.start + span * (column + 1) / COLUMNS
}

/// A zoom being dragged out.
#[derive(Debug, Clone, Copy)]
struct Drag {
    pointer: i32,
    from: f64,
    to: f64,
}

impl Drag {
    fn lo(self) -> f64 {
        self.from.min(self.to)
    }

    fn hi(self) -> f64 {
        self.from.max(self.to)
    }

    /// Whether this is a zoom rather than a press that happened to move.
    fn is_zoom(self) -> bool {
        self.hi() - self.lo() >= MIN_DRAG
    }
}

/// Where a cycle time falls against the time a cycle has. The toolbar colours
/// its indicator by this and the window colours its bar by it, so the two always
/// agree about how bad things are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Band {
    Clear,
    Tight,
    Over,
}

impl Band {
    /// Where "close enough to the deadline to worry" begins. A fifth of a cycle
    /// in hand is about the least that survives an unlucky preemption.
    const TIGHT: f64 = 0.8;

    fn of(fraction: f64) -> Band {
        if fraction >= 1.0 {
            Band::Over
        } else if fraction >= Self::TIGHT {
            Band::Tight
        } else {
            Band::Clear
        }
    }

    /// The text colour this band reads in, shared with every other indicator in
    /// the application.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Band::Clear => class::TEXT_SUCCESS,
            Band::Tight => class::TEXT_WARNING,
            Band::Over => class::TEXT_DANGER,
        }
    }

    /// The modifier the headroom bar's fill is tinted by.
    fn fill(self) -> &'static str {
        match self {
            Band::Clear => class::CLEAR,
            Band::Tight => class::TIGHT,
            Band::Over => class::OVER,
        }
    }
}

/// What the DSP is spending of the time it is given: the deadline one cycle sets,
/// and the slowest cycle of the last window measured against it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Load {
    budget: f64,
    worst: u64,
}

impl Load {
    /// `None` until both sides of the comparison exist: the graph has to have
    /// reported a quantum *and* a rate, since a quantum is a number of frames and
    /// not an amount of time without one, and the DSP has to have measured at
    /// least one cycle, since before the first window every timing is zero,
    /// which would otherwise read as a machine with nothing to do.
    pub(crate) fn new(timings: &GlobalTimings, clock: &GlobalClock) -> Option<Self> {
        if timings.count == 0 {
            return None;
        }

        let quantum = clock.quantum.filter(|&quantum| quantum != 0)?;
        let rate = clock.rate.filter(|&rate| rate != 0)?;

        Some(Self {
            budget: f64::from(quantum) * 1e9 / f64::from(rate),
            worst: timings.max,
        })
    }

    /// The share of a cycle that `nanos` of work takes.
    fn share(self, nanos: u64) -> f64 {
        nanos as f64 / self.budget
    }

    /// The share the worst cycle took, which is what everything else is judged by.
    fn worst_share(self) -> f64 {
        self.share(self.worst)
    }

    pub(crate) fn band(self) -> Band {
        Band::of(self.worst_share())
    }

    /// The worst cycle as a whole-number percentage of its budget.
    pub(crate) fn percent(self) -> String {
        percent(self.worst_share())
    }

    /// The time one cycle has, formatted.
    pub(crate) fn budget(self) -> String {
        timing(self.budget as u64)
    }
}

/// Fold the history down to the columns one view draws, oldest at the left.
fn columns(
    history: &VecDeque<api::TimingSample>,
    first: u64,
    view: &Range<u64>,
) -> Vec<api::TimingSample> {
    (0..COLUMNS)
        .map(|column| {
            let mut out = api::TimingSample::default();

            for sample in span_of(view, column)
                .filter_map(|at| at.checked_sub(first))
                .filter_map(|index| history.get(index as usize))
            {
                out.merge(sample);
            }

            out
        })
        .collect()
}

/// Every counter of one window, in the order the panel lists them, each with the
/// l10n key naming it.
fn counters(health: &api::HealthEvent) -> [Counter; 13] {
    let api::HealthEvent {
        input_xruns,
        input_inactive,
        output_xruns,
        input_size_mismatch,
        output_size_mismatch,
        output_stalled,
        output_inactive,
        output_events_dropped,
        cycles_skipped,
        track_overruns,
        track_underruns,
        drift_dropped,
        drift_starved,
    } = *health;

    let mix = |name, value| Counter {
        name,
        value,
        family: Family::Mix,
    };

    [
        mix("dsp-health-input-xruns", input_xruns),
        mix("dsp-health-output-xruns", output_xruns),
        mix("dsp-health-input-size", input_size_mismatch),
        mix("dsp-health-output-size", output_size_mismatch),
        mix("dsp-health-output-stalled", output_stalled),
        Counter {
            name: "dsp-health-input-inactive",
            value: input_inactive,
            family: Family::Transient,
        },
        mix("dsp-health-output-inactive", output_inactive),
        mix("dsp-health-output-events-dropped", output_events_dropped),
        mix("dsp-health-cycles-skipped", cycles_skipped),
        Counter {
            name: "dsp-health-track-overruns",
            value: track_overruns,
            family: Family::Disk,
        },
        Counter {
            name: "dsp-health-track-underruns",
            value: track_underruns,
            family: Family::Disk,
        },
        Counter {
            name: "dsp-health-drift-dropped",
            value: drift_dropped,
            family: Family::Clock,
        },
        Counter {
            name: "dsp-health-drift-starved",
            value: drift_starved,
            family: Family::Clock,
        },
    ]
}

/// The counters one device's row shows, which is not all of them.
fn device_counters(role: api::Role, counts: DeviceCounts) -> Vec<Counter> {
    let DeviceCounts {
        short,
        late,
        discontinuities,
        missed,
        dropped,
        starved,
    } = counts;

    let mix = |name, value| Counter {
        name,
        value,
        family: Family::Mix,
    };

    let mut counters = match role {
        api::Role::Sink => vec![mix("dsp-device-short", short), mix("dsp-device-late", late)],
        api::Role::Source => vec![
            mix("dsp-device-discontinuities", discontinuities),
            mix("dsp-device-missed", missed),
        ],
    };

    counters.push(Counter {
        name: "dsp-device-dropped",
        value: dropped,
        family: Family::Clock,
    });

    counters.push(Counter {
        name: "dsp-device-starved",
        value: starved,
        family: Family::Clock,
    });

    counters
}

/// The six counters a device keeps, lifted out of whichever reading they came
/// from.
#[derive(Clone, Copy, Default)]
struct DeviceCounts {
    short: u64,
    late: u64,
    discontinuities: u64,
    missed: u64,
    dropped: u64,
    starved: u64,
}

impl DeviceCounts {
    /// The totals since the device was opened.
    fn of_health(health: &api::DeviceHealth) -> Self {
        let api::DeviceHealth {
            device: _,
            role: _,
            period: _,
            buffer: _,
            short,
            late,
            discontinuities,
            missed,
            dropped,
            starved,
            slack: _,
        } = *health;

        Self {
            short,
            late,
            discontinuities,
            missed,
            dropped,
            starved,
        }
    }

    /// And the same six over one published window, which is what a column of the
    /// chart is drawn from.
    fn of_window(window: &api::DeviceWindow) -> Self {
        let api::DeviceWindow {
            device: _,
            role: _,
            period: _,
            buffer: _,
            slack: _,
            short,
            late,
            discontinuities,
            missed,
            dropped,
            starved,
        } = window;

        Self {
            short: *short,
            late: *late,
            discontinuities: *discontinuities,
            missed: *missed,
            dropped: *dropped,
            starved: *starved,
        }
    }
}

/// One counter drawn across every column of the chart.
struct Series {
    name: &'static str,
    family: Family,
    values: Vec<u64>,
    total: u64,
}

impl Series {
    /// Fold a run of columns into one series per counter.
    fn fold<C>(columns: usize, of: impl Fn(usize) -> C) -> Vec<Series>
    where
        C: IntoIterator<Item = Counter>,
    {
        let mut series: Vec<Series> = Vec::new();

        for column in 0..columns {
            for (index, counter) in of(column).into_iter().enumerate() {
                let entry = match series.get_mut(index) {
                    Some(entry) => entry,
                    None => {
                        series.push(Series {
                            name: counter.name,
                            family: counter.family,
                            values: vec![0; columns],
                            total: 0,
                        });

                        &mut series[index]
                    }
                };

                entry.values[column] = counter.value;
                entry.total = entry.total.saturating_add(counter.value);
            }
        }

        series
    }
}

/// One counter of a window, as the panel reports it.
struct Counter {
    name: &'static str,
    value: u64,
    family: Family,
}

impl Counter {
    /// Whether a non-zero value here is something that went wrong.
    const fn fault(&self) -> bool {
        self.family.fault()
    }
}

/// What *kind* of trouble a counter names, which is what the chart is banded by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Family {
    Mix,
    Clock,
    Disk,
    Transient,
}

impl Family {
    /// The three that are faults, in the order a stack is built from the foot
    /// up: the mix lowest, because it is the one that means the audio stopped.
    const STACKED: [Family; 3] = [Family::Mix, Family::Clock, Family::Disk];

    /// Whether a non-zero value in this family is something that went *wrong*.
    const fn fault(self) -> bool {
        !matches!(self, Family::Transient)
    }

    /// What the legend calls it.
    const fn key(self) -> &'static str {
        match self {
            Family::Mix => "dsp-family-mix",
            Family::Clock => "dsp-family-clock",
            Family::Disk => "dsp-family-disk",
            Family::Transient => "dsp-family-transient",
        }
    }

    /// What the stylesheet bands it by: a name rather than a colour, so the
    /// two desks answer it themselves.
    const fn class(self) -> &'static str {
        match self {
            Family::Mix => class::DSP_FAMILY_MIX,
            Family::Clock => class::DSP_FAMILY_CLOCK,
            Family::Disk => class::DSP_FAMILY_DISK,
            Family::Transient => class::DSP_FAMILY_TRANSIENT,
        }
    }
}

/// One foldable group of the panel; see [`Dsp::open`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Section {
    Cycles,
    Health,
    Device(String),
}

impl Section {
    /// What a browser test finds this section by.
    fn test(&self) -> String {
        match self {
            Section::Cycles => "cycles".to_owned(),
            Section::Health => "health".to_owned(),
            Section::Device(device) => format!("device-{device}"),
        }
    }
}

pub(crate) enum Msg {
    Changed,
    SetL10n(Phrases),
    Toggle(Section, bool),
    Configure(String),
    SetOpenWindows(OpenWindows),
    SetSpan(u64),
    Live,
    Home,
    Down(PointerEvent),
    Move(PointerEvent),
    Up(PointerEvent),
    Leave,
}

/// What the chart is looking at, and where a change to it goes.
#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) view: View,
    pub(crate) onview: Callback<View>,
}

/// The DSP window.
pub(crate) struct Dsp {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _timings: Listener<()>,
    _clock: Listener<()>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    drag: Option<Drag>,
    hover: Option<u64>,
    plot: NodeRef,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    open: BTreeSet<Section>,
}

impl Component for Dsp {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _timings = global.on_timings(ctx.link().callback(|()| Msg::Changed));
        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

        Self {
            global,
            _global_handle,
            _timings,
            _clock,
            l10n,
            _l10n_handle,
            drag: None,
            hover: None,
            plot: NodeRef::default(),
            open_windows,
            _open_windows_handle,
            open: BTreeSet::new(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let view = ctx.props().view;

        match msg {
            Msg::Changed => true,
            Msg::Toggle(section, open) => {
                if open {
                    self.open.insert(section)
                } else {
                    self.open.remove(&section)
                }
            }
            Msg::Configure(device) => {
                self.open_windows.configure_device(&device);
                false
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::SetSpan(span) => {
                if view.span == span {
                    return false;
                }

                let end = view.end.map(|end| {
                    let centre = end.saturating_sub(view.span.max(COLUMNS) / 2);
                    centre.saturating_add(span.max(COLUMNS) / 2)
                });

                ctx.props().onview.emit(View { span, end });
                false
            }
            Msg::Live => {
                if view.end.is_none() {
                    return false;
                }

                ctx.props().onview.emit(View { end: None, ..view });
                false
            }
            Msg::Home => {
                self.drag = None;
                ctx.props().onview.emit(View::DEFAULT);
                true
            }
            Msg::Down(event) => {
                if let Some(plot) = self.plot.cast::<Element>() {
                    _ = plot.set_pointer_capture(event.pointer_id());
                }

                event.prevent_default();

                let Some(across) = self.across(event.client_x()) else {
                    return false;
                };

                self.drag = Some(Drag {
                    pointer: event.pointer_id(),
                    from: across,
                    to: across,
                });

                self.hover = Some(column_at(across));
                true
            }
            Msg::Move(event) => {
                let Some(across) = self.across(event.client_x()) else {
                    return false;
                };

                let column = Some(column_at(across));
                let mut moved = self.hover != column;
                self.hover = column;

                if let Some(drag) = self
                    .drag
                    .as_mut()
                    .filter(|drag| drag.pointer == event.pointer_id())
                {
                    drag.to = across;
                    moved = true;
                }

                moved
            }
            Msg::Up(event) => {
                let Some(drag) = self.drag.filter(|drag| drag.pointer == event.pointer_id()) else {
                    return false;
                };

                self.drag = None;

                if drag.is_zoom() {
                    ctx.props().onview.emit(self.zoomed(view, drag));
                }

                true
            }
            Msg::Leave => {
                if self.drag.is_some() || self.hover.is_none() {
                    return false;
                }

                self.hover = None;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let l10n = &self.l10n;

        let timings = self.global.timings().borrow();
        let clock = self.global.clock().borrow();

        let load = Load::new(&timings, &clock);

        let history = self.global.timings_history().borrow();
        let frame = Frame::new(
            &history,
            self.global.timings_first(),
            ctx.props().view,
            self.hover,
        );

        let focus = frame
            .as_ref()
            .map_or_else(|| timings.sample(), |f| f.focus.clone());

        let recent = timings.health.total();

        let row = |counter: Counter| {
            let value_color = (counter.fault() && counter.value > 0).then_some(class::TEXT_DANGER);
            let Counter { name, value, .. } = counter;

            form::setting(
                l10n,
                name,
                &format!("{name}-hint"),
                html! {
                    <span class={classes!(class::FORM_VALUE, value_color)}>{value.to_string()}</span>
                },
                None,
            )
        };

        let reading = |label: &str, value: u64| {
            let share = load.map(|load| {
                let share = load.share(value);

                html! {
                    <span class={classes!(class::DSP_TIMING_SHARE, Band::of(share).text())}>
                        {l10n.msg("dsp-percent", &args([("percent", percent(share))]))}
                    </span>
                }
            });

            form::reading(
                l10n,
                label,
                html! {
                    <div class={ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes()}>
                        {share}
                        <span class={class::FORM_VALUE}>{timing(value)}</span>
                    </div>
                },
            )
        };

        let (band, worst, state) = match load {
            Some(load) => {
                let band = load.band();

                let state = matches!(band, Band::Over).then(|| {
                    let args = args([("percent", load.percent()), ("budget", load.budget())]);

                    (
                        AttrValue::from(l10n.msg("dsp-headroom-over", &args)),
                        AttrValue::from(l10n.msg("dsp-headroom-over-detail", &args)),
                    )
                });

                (Some(band), Some(load.worst_share()), state)
            }
            None => (
                None,
                None,
                Some((
                    l10n.text("dsp-headroom-unknown").into(),
                    l10n.text("dsp-headroom-unknown-detail").into(),
                )),
            ),
        };

        let fill = worst.unwrap_or(0.0).clamp(0.0, 1.0) * 100.0;

        let headroom = match worst {
            Some(worst) => {
                let left = ((1.0 - worst) * 100.0).max(0.0).floor();
                AttrValue::from(l10n.msg("dsp-percent", &args([("percent", format!("{left:.0}"))])))
            }
            None => l10n.text("dsp-unknown").into(),
        };

        let budget = match (load, clock.quantum, clock.rate) {
            (Some(load), Some(quantum), Some(rate)) => AttrValue::from(l10n.msg(
                "dsp-budget-value",
                &args([
                    ("time", load.budget()),
                    ("frames", quantum.to_string()),
                    ("rate", rate.to_string()),
                ]),
            )),
            _ => l10n.text("dsp-unknown").into(),
        };

        html! {
            <div class={class::FORM}>
                {form::setting(
                    l10n,
                    "dsp-headroom",
                    "dsp-headroom-hint",
                    html! {
                        <span class={classes!(class::FORM_VALUE, class::DSP_HEADROOM_VALUE, band.map(Band::text))}>
                            {headroom}
                        </span>
                    },
                    None,
                )}

                <div
                    class={classes!(class::DSP_BAR, class::FORM_WIDE)}
                    role="meter"
                    aria-label={l10n.text("dsp-headroom")}
                    aria-valuemin="0"
                    aria-valuemax="100"
                    aria-valuenow={format!("{fill:.0}")}
                >
                    <div
                        class={classes!(class::DSP_BAR_FILL, band.map(Band::fill))}
                        style={format!("width: {fill:.1}%")}
                    />
                </div>

                if let Some((state, detail)) = state {
                    <Note text={state} {detail} />
                }

                <div class={class::FORM_RULE} />

                {form::reading(
                    l10n,
                    "dsp-budget",
                    html! { <span class={class::FORM_VALUE}>{budget}</span> },
                )}

                {row(Counter { name: "dsp-recent", value: recent, family: Family::Mix })}

                {self.chart(ctx, load, frame.as_ref())}

                <div class={class::FORM_RULE} />

                {form::setting(
                    l10n,
                    "dsp-region",
                    "dsp-region-hint",
                    html! { <span class={class::FORM_VALUE}>{self.region(frame.as_ref())}</span> },
                    None,
                )}

                if focus.is_empty() {
                    <span class={class::EMPTY_NOTE}>{l10n.text("dsp-region-empty")}</span>
                } else {
                    <>
                        {self.section(
                            ctx,
                            Section::Cycles,
                            l10n.text("dsp-cycles-section").into(),
                            Some(l10n.text("dsp-cycles-section-hint").into()),
                            html! { {l10n.msg("dsp-cycles-summary", &args([
                                ("min", timing(focus.min)),
                                ("max", timing(focus.max)),
                                ("count", focus.count.to_string()),
                            ]))} },
                            Html::default(),
                            html! {
                                <>
                                    {form::reading(
                                        l10n,
                                        "dsp-cycles",
                                        html! { <span class={class::FORM_VALUE}>{focus.count.to_string()}</span> },
                                    )}

                                    {reading("dsp-min", focus.min)}
                                    {reading("dsp-avg", focus.average())}
                                    {reading("dsp-max", focus.max)}
                                    {reading("dsp-deviation", focus.deviation())}
                                </>
                            },
                        )}

                        {self.health(ctx, frame.as_ref(), &focus)}
                    </>
                }

                {self.devices(ctx, frame.as_ref())}
            </div>
        }
    }
}

impl Dsp {
    /// One foldable group, wired to this panel's own record of what is open.
    #[allow(clippy::too_many_arguments)] // each argument is one distinct slot of the group
    fn section(
        &self,
        ctx: &Context<Self>,
        section: Section,
        title: AttrValue,
        help: Option<AttrValue>,
        summary: Html,
        actions: Html,
        children: Html,
    ) -> Html {
        let open = self.open.contains(&section);
        let test = format!("dsp-section-{}", section.test());

        let ontoggle = ctx
            .link()
            .callback(move |open: bool| Msg::Toggle(section.clone(), open));

        html! {
            <Expander {title} {help} {summary} {actions} {open} {ontoggle} {test}>
                {children}
            </Expander>
        }
    }

    /// The desk's own health, as a chart on the columns the cycle plot is drawn
    /// on and a run of counters behind a press.
    fn health(
        &self,
        ctx: &Context<Self>,
        frame: Option<&Frame>,
        focus: &api::TimingSample,
    ) -> Html {
        let l10n = &self.l10n;

        let columns = frame.map_or(0, |frame| frame.columns.len());

        let series = Series::fold(columns, |column| {
            let window = frame.map(|frame| &frame.columns[column]);
            counters(&window.map(|w| w.health).unwrap_or_default())
        });

        let worst = worst_column(&series, columns);

        let lanes = series.iter().map(|s| {
            let value_color = (s.family.fault() && s.total > 0).then_some(class::TEXT_DANGER);

            form::setting(
                l10n,
                s.name,
                &format!("{}-hint", s.name),
                html! {
                    <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::DSP_HEALTH_ROW)}>
                        {lane(s, worst, columns)}
                        <span class={classes!(class::FORM_VALUE, value_color)}>
                            {s.total.to_string()}
                        </span>
                    </div>
                },
                None,
            )
        });

        let legend = Family::STACKED
            .into_iter()
            .filter(|family| series.iter().any(|s| s.family == *family && s.total > 0))
            .map(|family| {
                html! {
                    <span class={class::DSP_LEGEND_ITEM}>
                        <span class={classes!(class::DSP_LEGEND_SWATCH, family.class())} />
                        {l10n.text(family.key())}
                    </span>
                }
            })
            .collect::<Vec<_>>();

        let total = focus.health.total();

        html! {
            <>
                <div class={classes!(stack(Gap::Snug), class::FORM_WIDE)}>
                    {stacked(&series, columns)}
                    if !legend.is_empty() {
                        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, ..Default::default() }.classes(), class::DSP_LEGEND)}>{for legend}</div>
                    }
                </div>

                {self.section(
                    ctx,
                    Section::Health,
                    l10n.text("dsp-health").into(),
                    Some(l10n.text("dsp-health-hint").into()),
                    html! { {l10n.msg("dsp-health-summary", &args([("total", total)]))} },
                    Html::default(),
                    html! { <>{for lanes}</> },
                )}
            </>
        }
    }

    /// What each device the backend has open is running at, and what has gone
    /// wrong on it since it was opened.
    fn devices(&self, ctx: &Context<Self>, frame: Option<&Frame>) -> Html {
        let l10n = &self.l10n;
        let devices = self.global.device_health().borrow();

        if devices.is_empty() {
            return Html::default();
        }

        let nodes = self.global.graph_nodes().borrow();
        let columns = frame.map_or(0, |frame| frame.columns.len());

        let node = |device: &str| {
            nodes
                .values()
                .find(|node| node.name() == Some(device))
                .cloned()
        };

        let rows = devices.iter().map(|health| {
            let node = node(&health.device);
            let label = node
                .as_ref()
                .map(api::GraphNode::label)
                .unwrap_or_else(|| health.device.clone());

            let title = match health.role {
                api::Role::Sink => l10n.msg("clock-device-playback", &args([("device", label)])),
                api::Role::Source => l10n.msg("clock-device-capture", &args([("device", label)])),
            };

            let rate = node.as_ref().and_then(api::GraphNode::rate);
            let frames = |value: u32| clock::frames(l10n, Some(value), rate);

            let series = Series::fold(columns, |column| {
                let window = frame.and_then(|frame| {
                    frame.columns[column]
                        .devices
                        .iter()
                        .find(|window| window.device == health.device)
                });

                device_counters(
                    health.role,
                    window.map(DeviceCounts::of_window).unwrap_or_default(),
                )
            });

            let worst = worst_column(&series, columns);

            let lanes = series.iter().map(|s| {
                let value_color = (s.family.fault() && s.total > 0).then_some(class::TEXT_DANGER);

                form::setting(
                    l10n,
                    s.name,
                    &format!("{}-hint", s.name),
                    html! {
                        <div class={classes!(ClusterProps { gap: Gap::Normal, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes(), class::DSP_HEALTH_ROW)}>
                            {lane(s, worst, columns)}
                            <span class={classes!(class::FORM_VALUE, value_color)}>
                                {s.total.to_string()}
                            </span>
                        </div>
                    },
                    None,
                )
            });

            let slack = match health.slack {
                Some(slack) => frames(slack),
                None => l10n.text("dsp-unknown").into(),
            };

            let counts = DeviceCounts::of_health(health);
            let faults = device_counters(health.role, counts)
                .into_iter()
                .map(|counter| counter.value)
                .fold(0u64, u64::saturating_add);

            let summary = html! {
                {l10n.msg("dsp-device-summary", &args::<Value<'_>>([
                    ("running", frames(health.period).to_string().into()),
                    ("slack", slack.to_string().into()),
                    ("faults", faults.into()),
                ]))}
            };

            html! {
                <>
                    {self.section(
                        ctx,
                        Section::Device(health.device.clone()),
                        AttrValue::from(title),
                        None,
                        summary,
                        self.configure(ctx, &health.device),
                        html! {
                            <>
                                {form::reading(
                                    l10n,
                                    "clock-device-running",
                                    html! { <span class={class::FORM_VALUE}>{frames(health.period)}</span> },
                                )}

                                {form::reading(
                                    l10n,
                                    "clock-device-buffer",
                                    html! { <span class={class::FORM_VALUE}>{frames(health.buffer)}</span> },
                                )}

                                {form::setting(
                                    l10n,
                                    "dsp-device-slack",
                                    "dsp-device-slack-hint",
                                    html! { <span class={class::FORM_VALUE}>{slack.clone()}</span> },
                                    None,
                                )}

                                {for lanes}
                            </>
                        },
                    )}
                </>
            }
        });

        html! {
            <>
                {form::heading(l10n, "dsp-devices", Some(html! {
                    <Help text={l10n.text("dsp-devices-hint")} />
                }))}

                {for rows}
            </>
        }
    }

    /// The way through to the page that can actually change what this device is
    /// running at.
    fn configure(&self, ctx: &Context<Self>, device: &str) -> Html {
        let device = device.to_owned();

        let onclick = ctx
            .link()
            .callback(move |_: MouseEvent| Msg::Configure(device.clone()));

        html! {
            <sockel::Button
                class={class::EXPANDER_ACTION}
                variant={sockel::ButtonVariant::Quiet}
                icon={html! { <icon name={WindowKind::Settings.icon()} class={class::EXPANDER_ACTION_ICON} /> }}
                testid="dsp-device-configure"
                title={self.l10n.text("dsp-device-configure")}
                {onclick}
            />
        }
    }

    /// Where a pointer sits across the plot, as a fraction of its width.
    fn across(&self, client_x: i32) -> Option<f64> {
        let rect = self.plot.cast::<Element>()?.get_bounding_client_rect();

        (rect.width() > 0.0)
            .then(|| ((f64::from(client_x) - rect.left()) / rect.width()).clamp(0.0, 1.0))
    }

    /// What stretch the readings under the chart are of, said as a time.
    fn region(&self, frame: Option<&Frame>) -> AttrValue {
        let l10n = &self.l10n;

        let Some(frame) = frame else {
            return l10n.text("dsp-unknown").into();
        };

        let from = elapsed(frame.live.saturating_sub(frame.focused.start));

        let to = if frame.focused.end >= frame.live {
            l10n.text("dsp-span-now").to_string()
        } else {
            l10n.msg(
                "dsp-span-ago",
                &args([("time", elapsed(frame.live - frame.focused.end))]),
            )
        };

        AttrValue::from(l10n.msg("dsp-span", &args([("from", from), ("to", to)])))
    }

    /// The view a band dragged across the plot names, resolved against `was`.
    fn zoomed(&self, was: View, drag: Drag) -> View {
        let first = self.global.timings_first();
        let len = self.global.timings_history().borrow().len() as u64;

        let was = was.range(first, len);
        let span = was.end.saturating_sub(was.start) as f64;

        let lo = was.start + (drag.lo() * span).round() as u64;
        let hi = was.start + (drag.hi() * span).round() as u64;

        let (lo, hi) = if hi - lo < COLUMNS {
            let lo = ((lo + hi) / 2).saturating_sub(COLUMNS / 2);
            (lo, lo + COLUMNS)
        } else {
            (lo, hi)
        };

        View {
            span: hi - lo,
            end: (hi < first + len).then_some(hi),
        }
    }

    /// The last hour of windows, or whatever stretch of it is being looked at,
    /// oldest at the left.
    fn chart(&self, ctx: &Context<Self>, load: Option<Load>, frame: Option<&Frame>) -> Html {
        let Some(frame) = frame else {
            return Html::default();
        };

        let samples = &frame.columns;

        let span_choices = SPANS
            .iter()
            .map(|&(span, label)| Choice::new(span, self.l10n.text(label)).key(span.to_string()))
            .collect::<Vec<_>>();

        let span_select = html! {
            <Select<u64>
                current={ctx.props().view.span}
                options={span_choices}
                current_label={(!SPANS.iter().any(|&(span, _)| span == ctx.props().view.span))
                    .then(|| yew::AttrValue::from(elapsed(ctx.props().view.span)))}
                prompt={self.l10n.text("dsp-zoom")}
                test="dsp-zoom"
                onchange={ctx.link().callback(Msg::SetSpan)}
            />
        };

        let follow = ctx.props().view.end.is_some().then(|| {
            let onclick = ctx.link().callback(|_: MouseEvent| Msg::Live);

            html! {
                <button
                    type="button"
                    class={class::CHIP}
                    title={self.l10n.text("dsp-zoom-live-hint")}
                    {onclick}
                >
                    {self.l10n.text("dsp-zoom-live")}
                </button>
            }
        });

        let lo = samples
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| s.min)
            .min()
            .unwrap_or(0);

        let hi = samples.iter().map(|s| s.max).max().unwrap_or(0);

        let span = hi.saturating_sub(lo) as f64;

        let pad = if span > 0.0 {
            span * 0.08
        } else {
            (hi as f64 * 0.08).max(1.0)
        };

        let floor = (lo as f64 - pad).max(0.0);
        let ceiling = hi as f64 + pad;
        let range = (ceiling - floor).max(1.0);

        let y_of = |nanos: u64| {
            let y = PLOT_HEIGHT - ((nanos as f64 - floor) / range) * PLOT_HEIGHT;
            y.clamp(0.0, PLOT_HEIGHT)
        };

        let bars = samples.iter().enumerate().filter_map(|(index, sample)| {
            if sample.is_empty() {
                return None;
            }

            let centre = index as f64 * SLOT + SLOT / 2.0;

            let mean = sample.average();
            let deviation = sample.deviation();

            let top = y_of(sample.max);
            let bottom = y_of(sample.min);
            let average = y_of(mean);

            let spread_top = y_of(mean.saturating_add(deviation));
            let spread_bottom = y_of(mean.saturating_sub(deviation));
            let spread_height = (spread_bottom - spread_top).max(1.0);

            let band = load.map(|load| Band::of(load.share(sample.max)).fill());

            Some(html! {
                <g class={classes!(class::DSP_CHART_COLUMN, band)}>
                    <rect
                        class={class::DSP_CHART_RANGE}
                        x={(centre - 0.5).to_string()}
                        y={top.to_string()}
                        width="1"
                        height={(bottom - top).max(1.0).to_string()}
                    />
                    <rect
                        class={class::DSP_CHART_SPREAD}
                        x={(centre - SLOT * 0.3).to_string()}
                        y={spread_top.to_string()}
                        width={(SLOT * 0.6).to_string()}
                        height={spread_height.to_string()}
                    />
                    <rect
                        class={class::DSP_CHART_AVERAGE}
                        x={(centre - SLOT * 0.35).to_string()}
                        y={(average - 0.5).to_string()}
                        width={(SLOT * 0.7).to_string()}
                        height="1"
                    />
                </g>
            })
        });

        let faults = samples.iter().map(faults_in).collect::<Vec<_>>();
        let worst = faults.iter().copied().max().unwrap_or(0).max(1);

        let alarms = faults
            .into_iter()
            .enumerate()
            .filter_map(move |(index, value)| {
                let height = bar_height(value, worst, PLOT_HEIGHT);

                if height <= 0.0 {
                    return None;
                }

                let centre = index as f64 * SLOT + SLOT / 2.0;

                Some(html! {
                    <rect
                        class={class::DSP_CHART_FAULT}
                        x={(centre - SLOT * 0.3).to_string()}
                        y={(PLOT_HEIGHT - height).to_string()}
                        width={(SLOT * 0.6).to_string()}
                        height={height.to_string()}
                    />
                })
            });

        let deadline = load
            .map(|load| load.budget)
            .filter(|&budget| budget >= floor && budget <= ceiling)
            .map(|budget| {
                let y = y_of(budget as u64);

                html! {
                    <line
                        class={class::DSP_CHART_DEADLINE}
                        x1="0"
                        y1={y.to_string()}
                        x2={(COLUMNS as f64 * SLOT).to_string()}
                        y2={y.to_string()}
                    />
                }
            });

        let width = COLUMNS as f64 * SLOT;

        let marked = self.hover.map(|column| {
            html! {
                <rect
                    class={class::DSP_CHART_HOVER}
                    x={(column as f64 * SLOT).to_string()}
                    y="0"
                    width={SLOT.to_string()}
                    height={PLOT_HEIGHT.to_string()}
                />
            }
        });

        let selection = self.drag.filter(|drag| drag.is_zoom()).map(|drag| {
            html! {
                <rect
                    class={class::DSP_CHART_SELECTION}
                    x={(drag.lo() * width).to_string()}
                    y="0"
                    width={((drag.hi() - drag.lo()) * width).to_string()}
                    height={PLOT_HEIGHT.to_string()}
                />
            }
        });

        let link = ctx.link();

        html! {
            <>
                <div class={classes!(class::DSP_CHART_WRAP, class::FORM_WIDE)}>
                    <svg
                        ref={self.plot.clone()}
                        class={classes!(class::DSP_CHART, self.drag.is_some().then_some(class::DRAGGING))}
                        viewBox={format!("0 0 {width} {PLOT_HEIGHT}")}
                        preserveAspectRatio="none"
                        role="img"
                        aria-label={self.l10n.text("dsp-chart")}
                        onpointerdown={link.callback(Msg::Down)}
                        onpointermove={link.callback(Msg::Move)}
                        onpointerup={link.callback(Msg::Up)}
                        onpointercancel={link.callback(Msg::Up)}
                        onpointerleave={link.callback(|_: PointerEvent| Msg::Leave)}
                        ondblclick={link.callback(|event: MouseEvent| {
                            event.prevent_default();
                            Msg::Home
                        })}
                    >
                        {marked}
                        {for alarms}
                        {deadline}
                        {for bars}
                        {selection}
                    </svg>

                    <span class={classes!(class::DSP_CHART_LABEL, class::DSP_CHART_LABEL_TOP)}>
                        {timing(ceiling as u64)}
                    </span>
                    <span class={classes!(class::DSP_CHART_LABEL, class::DSP_CHART_LABEL_BOTTOM)}>
                        {timing(floor as u64)}
                    </span>
                </div>

                <div class={classes!(ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Stretch, ..Default::default() }.classes(), class::FORM_WIDE)}>
                    {span_select}
                    {follow}
                </div>

                <Note
                    text={self.l10n.text("dsp-chart-hint")}
                    detail={self.l10n.text("dsp-chart-hint-detail")}
                />
            </>
        }
    }
}

/// Everything that went wrong in one column: the mix's own counters and every
/// device reporting in it. Only the families that name a fault are counted, so
/// a transient reading does not paint the chart red.
fn faults_in(sample: &api::TimingSample) -> u64 {
    fn total(counters: impl IntoIterator<Item = Counter>) -> u64 {
        counters
            .into_iter()
            .filter(|counter| counter.family.fault())
            .map(|counter| counter.value)
            .fold(0, u64::saturating_add)
    }

    let devices = sample
        .devices
        .iter()
        .map(|window| {
            total(device_counters(
                window.role,
                DeviceCounts::of_window(window),
            ))
        })
        .fold(0, u64::saturating_add);

    total(counters(&sample.health)).saturating_add(devices)
}

/// The tallest column any of these series reaches, counting only the families
/// that are faults.
fn worst_column(series: &[Series], columns: usize) -> u64 {
    (0..columns)
        .map(|column| {
            series
                .iter()
                .filter(|s| s.family.fault())
                .map(|s| s.values.get(column).copied().unwrap_or_default())
                .fold(0u64, u64::saturating_add)
        })
        .max()
        .unwrap_or(0)
        .max(1)
}

/// A bar's height in a lane of `height`, given what it is scaled against.
fn bar_height(value: u64, worst: u64, height: f64) -> f64 {
    if value == 0 {
        return 0.0;
    }

    (height * (value as f64 / worst as f64)).max(height * MIN_GLITCH)
}

/// The condensed health chart: one stacked bar per column, banded by family.
fn stacked(series: &[Series], columns: usize) -> Html {
    let worst = worst_column(series, columns);

    let bars = (0..columns).flat_map(|column| {
        let mut y = HEALTH_HEIGHT;

        Family::STACKED
            .into_iter()
            .filter_map(|family| {
                let value = series
                    .iter()
                    .filter(|s| s.family == family)
                    .map(|s| s.values.get(column).copied().unwrap_or_default())
                    .fold(0u64, u64::saturating_add);

                let height = bar_height(value, worst, HEALTH_HEIGHT);

                if height <= 0.0 {
                    return None;
                }

                y -= height;

                let centre = column as f64 * SLOT + SLOT / 2.0;

                Some(html! {
                    <rect
                        class={classes!("dsp-health-bar", family.class())}
                        x={(centre - SLOT * 0.3).to_string()}
                        y={y.to_string()}
                        width={(SLOT * 0.6).to_string()}
                        height={height.to_string()}
                    />
                })
            })
            .collect::<Vec<_>>()
    });

    html! {
        <svg
            class={class::DSP_HEALTH_PLOT}
            viewBox={format!("0 0 {} {HEALTH_HEIGHT}", columns as f64 * SLOT)}
            preserveAspectRatio="none"
            aria-hidden="true"
        >
            {for bars}
        </svg>
    }
}

/// One counter's own lane, drawn against the same scale as every other lane.
fn lane(series: &Series, worst: u64, columns: usize) -> Html {
    let bars = (0..columns).filter_map(|column| {
        let value = series.values.get(column).copied().unwrap_or_default();
        let height = bar_height(value, worst, LANE_HEIGHT);

        if height <= 0.0 {
            return None;
        }

        let centre = column as f64 * SLOT + SLOT / 2.0;

        Some(html! {
            <rect
                class={classes!("dsp-health-bar", series.family.class())}
                x={(centre - SLOT * 0.3).to_string()}
                y={(LANE_HEIGHT - height).to_string()}
                width={(SLOT * 0.6).to_string()}
                height={height.to_string()}
            />
        })
    });

    html! {
        <svg
            class={class::DSP_HEALTH_LANE}
            viewBox={format!("0 0 {} {LANE_HEIGHT}", columns as f64 * SLOT)}
            preserveAspectRatio="none"
            aria-hidden="true"
        >
            {for bars}
        </svg>
    }
}

/// Which column a position across the plot falls in.
fn column_at(across: f64) -> u64 {
    ((across * COLUMNS as f64) as u64).min(COLUMNS - 1)
}

/// A number of published windows as the time standing behind them. The server
/// publishes one a second, so a count of them is a count of seconds.
fn elapsed(seconds: u64) -> String {
    let minutes = seconds / 60;
    let hours = minutes / 60;

    if hours > 0 {
        format!("{hours}h {:02}m", minutes % 60)
    } else if minutes > 0 {
        format!("{minutes}m {:02}s", seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

/// A fraction of a cycle as a whole-number percentage. Fractions of a percent say
/// nothing about a figure that moves every second.
fn percent(share: f64) -> String {
    format!("{:.0}", share * 100.0)
}

/// A duration in nanoseconds, in whichever unit keeps it to four significant
/// digits: cycle times span nanoseconds to milliseconds across machines.
fn timing(nanos: u64) -> String {
    if nanos < 1_000 {
        format!("{}ns", nanos)
    } else if nanos < 1_000_000 {
        let rem = nanos % 1_000;
        format!("{}.{rem:03}μs", nanos / 1_000)
    } else if nanos < 1_000_000_000 {
        let rem = (nanos % 1_000_000) / 1_000;
        format!("{}.{rem:03}ms", nanos / 1_000_000)
    } else {
        let rem = (nanos % 1_000_000_000) / 1_000_000;
        format!("{}.{rem:03}s", nanos / 1_000_000_000)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::{Band, COLUMNS, Load, View, columns, elapsed, timing};
    use crate::state::{GlobalClock, GlobalTimings};

    fn load(max: u64, quantum: Option<u32>, rate: Option<u32>) -> Option<Load> {
        let timings = GlobalTimings {
            count: 1,
            max,
            ..GlobalTimings::default()
        };

        let clock = GlobalClock {
            quantum,
            rate,
            ..GlobalClock::default()
        };

        Load::new(&timings, &clock)
    }

    #[test]
    fn a_cycle_time_is_only_a_load_once_the_graph_is_known() {
        let l = load(1_333_333, Some(256), Some(48000)).expect("a load");
        assert_eq!(l.percent(), "25");
        assert_eq!(l.budget(), "5.333ms");
        assert_eq!(l.band(), Band::Clear);

        assert_eq!(load(1_333_333, None, Some(48000)), None);
        assert_eq!(load(1_333_333, Some(256), None), None);
        assert_eq!(load(1_333_333, Some(0), Some(48000)), None);
        assert_eq!(load(1_333_333, Some(256), Some(0)), None);
    }

    #[test]
    fn timings_are_measured_against_the_deadline_not_a_threshold() {
        assert_eq!(
            load(4_500_000, Some(256), Some(48000)).map(Load::band),
            Some(Band::Tight)
        );

        assert_eq!(
            load(1_000_000, Some(48), Some(48000)).map(Load::band),
            Some(Band::Over)
        );

        assert_eq!(
            load(8_000_000, Some(256), Some(48000)).map(Load::percent),
            Some("150".to_owned())
        );
    }

    #[test]
    fn a_load_of_zero_is_still_a_reading() {
        let l = load(0, Some(1024), Some(44100)).expect("a load");
        assert_eq!(l.percent(), "0");
        assert_eq!(l.band(), Band::Clear);
    }

    #[test]
    fn a_duration_reads_in_the_unit_that_fits_it() {
        assert_eq!(timing(900), "900ns");
        assert_eq!(timing(1_500), "1.500μs");
        assert_eq!(timing(5_333_333), "5.333ms");
        assert_eq!(timing(2_000_000_000), "2.000s");
    }

    #[test]
    fn a_span_reads_as_the_time_behind_it() {
        assert_eq!(elapsed(0), "0s");
        assert_eq!(elapsed(45), "45s");
        assert_eq!(elapsed(150), "2m 30s");
        assert_eq!(elapsed(3_660), "1h 01m");
    }

    #[test]
    fn a_live_view_follows_the_newest_window() {
        let view = View {
            span: 60,
            end: None,
        };

        assert_eq!(view.range(3_600, 100), 3_640..3_700);
        assert_eq!(view.range(3_600, 200), 3_740..3_800);

        assert_eq!(view.range(3_600, 10), 3_550..3_610);
    }

    #[test]
    fn a_frozen_view_stays_on_what_it_was_pointed_at() {
        let view = View {
            span: 60,
            end: Some(3_700),
        };

        assert_eq!(view.range(3_600, 200), 3_640..3_700);
        assert_eq!(view.range(3_660, 200), 3_640..3_700);

        assert_eq!(
            View {
                span: 60,
                end: Some(9_000)
            }
            .range(3_600, 100),
            3_640..3_700
        );
    }

    #[test]
    fn a_column_is_everything_under_it_including_the_glitches() {
        let history = (0..4u64)
            .map(|at| api::TimingSample {
                sum: 100 + at,
                sum_squares: (100 + at) * (100 + at),
                count: 1,
                min: 100 + at,
                max: 100 + at,
                health: api::HealthEvent {
                    output_xruns: u64::from(at == 2),
                    ..api::HealthEvent::default()
                },
                devices: Vec::new(),
            })
            .collect::<VecDeque<_>>();

        let view = View {
            span: COLUMNS * 4,
            end: Some(3_604),
        };

        let out = columns(&history, 3_600, &view.range(3_600, 4));
        assert_eq!(out.len() as u64, COLUMNS);

        let mut whole = api::TimingSample::default();

        for column in &out {
            whole.merge(column);
        }

        assert_eq!(whole.count, 4);
        assert_eq!(whole.min, 100);
        assert_eq!(whole.max, 103);
        assert_eq!(whole.health.output_xruns, 1);
        assert_eq!(whole.health.total(), 1);
    }

    #[test]
    fn an_unmeasured_stretch_is_a_column_with_nothing_in_it() {
        let history = VecDeque::from([api::TimingSample {
            sum: 100,
            sum_squares: 10_000,
            count: 1,
            min: 100,
            max: 100,
            ..api::TimingSample::default()
        }]);

        let view = View {
            span: COLUMNS,
            end: None,
        };

        let out = columns(&history, 3_600, &view.range(3_600, 1));

        assert_eq!(out.len() as u64, COLUMNS);
        assert!(out[..COLUMNS as usize - 1].iter().all(|c| c.is_empty()));
        assert_eq!(out[COLUMNS as usize - 1].count, 1);
    }
}
