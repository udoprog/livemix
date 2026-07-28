//! The window behind the DSP indicator: how much of each graph cycle the mixer
//! spends, and what it has already dropped.
//!
//! One number here matters more than the others. The graph hands the DSP a
//! cycle's worth of time to produce a cycle's worth of audio, and passes the
//! result on whether or not it is finished, so a cycle that runs long is not
//! merely slow, it is silence. The panel therefore leads with the headroom left
//! of that deadline at the *worst* of the recently measured cycles, and only then
//! reports the times it was worked out from and the glitches that have already
//! happened.
//!
//! It reads its own state and clears its own counters, so it takes no properties
//! at all: what it shows is a reading of the running system rather than
//! something the surface that opened it knows, and nothing about it depends on
//! where it is docked.

use std::collections::VecDeque;

use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::l10n::{L10n, args};
use crate::state::{GlobalClock, GlobalTimings, Listener};
use crate::ui::Help;

/// How many columns the chart draws, whatever it is zoomed to.
///
/// The width is fixed and the *span* of each column is what zoom changes, so the
/// bars stay the same size and only the amount of time behind each one moves.
/// A chart that changed shape as it was zoomed would be one where the eye has to
/// find its place again at every step.
const COLUMNS: usize = 60;

/// How wide one column is in the chart's own units, and how tall the whole plot
/// is. Only the ratio matters — the drawing is stretched to whatever width the
/// panel gives it — so these are chosen to make the arithmetic below read as
/// percentages.
const SLOT: f64 = 10.0;
const PLOT_HEIGHT: f64 = 100.0;

/// How many published windows go into one column, and what to call that.
///
/// Merging is exact rather than approximate — see [`api::TimingSample`] — so
/// zooming out loses no outlier: a single slow cycle an hour ago is still the
/// `max` of the minute that holds it. That is the whole reason this can be a
/// zoom at all rather than a choice between separate recordings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Zoom {
    /// Windows per column. The server publishes one a second, so this is also
    /// seconds per column.
    span: usize,
    /// The l10n key naming the span this covers.
    label: &'static str,
}

impl Zoom {
    /// Coarse steps rather than a continuous scale: each is a span somebody
    /// would ask for by name, and the whole chart is `COLUMNS` of them — one
    /// minute, five, fifteen, half an hour, the whole hour.
    const ALL: [Zoom; 5] = [
        Zoom {
            span: 1,
            label: "dsp-zoom-1m",
        },
        Zoom {
            span: 5,
            label: "dsp-zoom-5m",
        },
        Zoom {
            span: 15,
            label: "dsp-zoom-15m",
        },
        Zoom {
            span: 30,
            label: "dsp-zoom-30m",
        },
        Zoom {
            span: 60,
            label: "dsp-zoom-60m",
        },
    ];
}

/// Where a cycle time falls against the time a cycle has. The status bar colours
/// its indicator by this and the window colours its bar by it, so the two always
/// agree about how bad things are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Band {
    Clear,
    /// Not over the deadline, but close enough that the next scheduling hiccup
    /// will be. Worth a warning while there is still time to act on it.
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
            Band::Clear => "text-success",
            Band::Tight => "text-warning",
            Band::Over => "text-danger",
        }
    }

    /// The modifier the headroom bar's fill is tinted by.
    fn fill(self) -> &'static str {
        match self {
            Band::Clear => "clear",
            Band::Tight => "tight",
            Band::Over => "over",
        }
    }
}

/// What the DSP is spending of the time it is given: the deadline one cycle sets,
/// and the slowest cycle of the last window measured against it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Load {
    /// Nanoseconds one graph cycle amounts to.
    budget: f64,
    /// Nanoseconds the slowest cycle of the last window took.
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
    ///
    /// Deliberately not clamped: past 1.0 is the case worth knowing about, and by
    /// how much is exactly the thing being reported.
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

/// Fold the history down to the columns one zoom level draws.
///
/// The newest window is always the right-hand edge of the newest column, so the
/// run is walked from the back: a chart that packed from the front would leave
/// the live column half empty and shuffle every bar sideways once a second.
///
/// Merging is [`api::TimingSample::merge`], which is exact, so a column stands
/// for its whole span rather than for a sample of it.
fn columns(history: &VecDeque<api::TimingSample>, zoom: Zoom) -> Vec<api::TimingSample> {
    let mut out = Vec::new();
    let mut remaining = history.iter().rev();

    for _ in 0..COLUMNS {
        let mut column = api::TimingSample::default();

        for _ in 0..zoom.span {
            let Some(sample) = remaining.next() else {
                break;
            };

            column.merge(sample);
        }

        // Nothing left to fold: the history is shorter than the chart is wide,
        // which is every chart until livemix has been running an hour.
        if column.is_empty() {
            break;
        }

        out.push(column);
    }

    out.reverse();
    out
}

pub(crate) enum Msg {
    Changed,
    SetL10n(L10n),
    Reset,
    /// Show more time at less detail, or less at more. An index into
    /// [`Zoom::ALL`].
    SetZoom(usize),
}

/// The DSP window.
pub(crate) struct Dsp {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a listener is how you
    /// stop watching.
    _timings: Listener<()>,
    _clock: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    /// Which of [`Zoom::ALL`] the chart is showing.
    ///
    /// Not persisted, unlike everything a session remembers: how far out a
    /// diagnostic is zoomed is a question about what is being looked into right
    /// now, and one restored days later would be an answer to a question nobody
    /// asked.
    zoom: usize,
}

impl Component for Dsp {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _timings = global.on_timings(ctx.link().callback(|()| Msg::Changed));
        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        Self {
            global,
            _global_handle,
            _timings,
            _clock,
            l10n,
            _l10n_handle,
            zoom: 0,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Changed => true,
            Msg::SetZoom(zoom) => {
                if self.zoom == zoom {
                    return false;
                }

                self.zoom = zoom;
                true
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Reset => {
                // Cleared on the server, not here: the tray reports the same
                // count and is watching exactly when this browser is not, so a
                // count only this one had dismissed would leave it warning about
                // faults that had already been read.
                self.global.clear_health();
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let l10n = &self.l10n;
        let on_reset = ctx.link().callback(|_: MouseEvent| Msg::Reset);

        let timings = self.global.timings().borrow();
        let clock = self.global.clock().borrow();

        let load = Load::new(&timings, &clock);

        // Already the count since the last clear: the server keeps it, so that
        // this and the tray never report a different number of the same faults.
        let health = timings.health;

        // Each counter gets its value (danger-highlighted when non-zero) and,
        // behind the mark beside its name, what having moved at all would mean.
        // A counter is read by whether it is zero; the paragraph saying why it
        // might not be is only wanted once it isn't.
        let row = |name: &str, hint: &str, value: u64| {
            let value_color = (value > 0).then_some("text-danger");

            html! {
                <div class="form-field">
                    <span class="form-label">
                        {l10n.text(name)}
                        <Help text={l10n.text(hint)} />
                    </span>
                    <span class={classes!("form-value", value_color)}>{value.to_string()}</span>
                </div>
            }
        };

        // A measured time, and once there is a budget to hold it against, the
        // share of a cycle it is. The share is the reading that means something
        // on its own; the time is what it was worked out from, so it trails it.
        let reading = |label: &str, value: u64| {
            let share = load.map(|load| {
                let share = load.share(value);

                html! {
                    <span class={classes!("dsp-timing-share", Band::of(share).text())}>
                        {l10n.msg("dsp-percent", &args([("percent", percent(share))]))}
                    </span>
                }
            });

            html! {
                <div class="form-field">
                    <span class="form-label">{l10n.text(label)}</span>
                    <span class="dsp-reading">
                        {share}
                        <span class="form-value">{timing(value)}</span>
                    </span>
                </div>
            }
        };

        // How much of a cycle the worst one took, and what this particular
        // reading has to say for itself. What headroom *is* stays behind the
        // mark beside the heading; a fault and a missing reading are not
        // explanations of the panel but reports about the moment, so they are
        // said outright.
        let (band, worst, state) = match load {
            Some(load) => {
                let band = load.band();

                // A panel that says "0% headroom" and leaves it at that has
                // reported a fault without naming it. This is the one state
                // worth spending a sentence on what to do about.
                let state = matches!(band, Band::Over).then(|| {
                    l10n.msg(
                        "dsp-headroom-over",
                        &args([("percent", load.percent()), ("budget", load.budget())]),
                    )
                });

                (Some(band), Some(load.worst_share()), state)
            }
            // Without a budget there is no share of anything to report, so the
            // bar stays empty and says why instead.
            None => (None, None, Some(l10n.text("dsp-headroom-unknown"))),
        };

        // The bar fills with the load rather than draining with the headroom: a
        // bar that emptied as the headroom ran out would be at its calmest at
        // the very moment of the fault.
        let fill = worst.unwrap_or(0.0).clamp(0.0, 1.0) * 100.0;

        // Floored, so headroom is never rounded up into looking roomier than it
        // is.
        let headroom = match worst {
            Some(worst) => {
                let left = ((1.0 - worst) * 100.0).max(0.0).floor();
                l10n.msg("dsp-percent", &args([("percent", format!("{left:.0}"))]))
            }
            None => l10n.text("dsp-unknown"),
        };

        let budget = match (load, clock.quantum, clock.rate) {
            (Some(load), Some(quantum), Some(rate)) => l10n.msg(
                "dsp-budget-value",
                &args([
                    ("time", load.budget()),
                    ("frames", quantum.to_string()),
                    ("rate", rate.to_string()),
                ]),
            ),
            _ => l10n.text("dsp-unknown"),
        };

        // A form, because every line of this window is a name and a reading,
        // which is the one shape a form has. The groups are told apart by a rule
        // across the two columns rather than by each one padding itself and
        // drawing a border under what it holds.
        html! {
            <div class="form">
                <div class="form-field">
                    <span class="form-label">
                        {l10n.text("dsp-headroom")}
                        <Help text={l10n.text("dsp-headroom-hint")} />
                    </span>
                    <span class={classes!("form-value", "dsp-headroom-value", band.map(Band::text))}>
                        {headroom}
                    </span>
                </div>

                <div
                    class="dsp-bar form-wide"
                    role="meter"
                    aria-label={l10n.text("dsp-headroom")}
                    aria-valuemin="0"
                    aria-valuemax="100"
                    aria-valuenow={format!("{fill:.0}")}
                >
                    <div
                        class={classes!("dsp-bar-fill", band.map(Band::fill))}
                        style={format!("width: {fill:.1}%")}
                    />
                </div>

                if let Some(state) = state {
                    <span class="form-hint">{state}</span>
                }

                <div class="form-rule" />

                <div class="form-field">
                    <span class="form-label">{l10n.text("dsp-budget")}</span>
                    <span class="form-value">{budget}</span>
                </div>

                {reading("dsp-min", timings.min)}
                {reading("dsp-avg", timings.average())}
                {reading("dsp-max", timings.max)}
                {reading("dsp-deviation", timings.deviation())}

                {self.chart(ctx, load)}

                <div class="form-rule" />

                <span class="form-heading">{l10n.text("dsp-health")}</span>

                {row("dsp-health-input-xruns", "dsp-health-input-xruns-hint", health.input_xruns)}
                {row("dsp-health-output-xruns", "dsp-health-output-xruns-hint", health.output_xruns)}
                {row("dsp-health-input-size", "dsp-health-input-size-hint", health.input_size_mismatch)}
                {row("dsp-health-output-size", "dsp-health-output-size-hint", health.output_size_mismatch)}
                {row("dsp-health-output-stalled", "dsp-health-output-stalled-hint", health.output_stalled)}
                {row("dsp-health-output-inactive", "dsp-health-output-inactive-hint", health.output_inactive)}

                // Titled rather than left to be guessed at: there is one set of
                // counters for the whole machine, so this is not a dismissal of
                // what *this* browser has seen.
                <button class="btn form-wide" title={l10n.text("dsp-reset-hint")} onclick={on_reset}>
                    {l10n.text("dsp-reset")}
                </button>
            </div>
        }
    }
}

impl Dsp {
    /// The last ten windows, oldest at the left.
    ///
    /// One column per window, and each column is the whole of what that window
    /// was rather than a single number out of it: the wick spans its slowest
    /// cycle to its fastest, the box around the middle is a standard deviation
    /// either side of the average, and the line across the box is the average
    /// itself. Read together they answer the question a bare average cannot —
    /// whether the machine is steady. Two graphs with the same average, one
    /// drawing flat boxes and one drawing tall ones, are not the same machine to
    /// mix on, and it is the second that is about to glitch.
    ///
    /// Scaled against the cycle deadline whenever there is one, so the height of
    /// a column means the same thing from second to second and the dashed rule
    /// across the top is the line none of them may cross.
    fn chart(&self, ctx: &Context<Self>, load: Option<Load>) -> Html {
        let zoom = Zoom::ALL[self.zoom];
        let history = self.global.timings_history().borrow();
        let samples = columns(&history, zoom);

        if samples.is_empty() {
            return Html::default();
        }

        // How far out the chart is looking. A run of `.chip`s, like every other
        // small run of choices in the application.
        let zooms = Zoom::ALL.iter().enumerate().map(|(index, level)| {
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetZoom(index));

            html! {
                <button
                    type="button"
                    class={classes!("chip", (index == self.zoom).then_some("selected"))}
                    {onclick}
                >
                    {self.l10n.text(level.label)}
                </button>
            }
        });

        // The chart is scaled to what is *in* it, not to the deadline.
        //
        // A cycle normally takes a small fraction of the time it is given — a
        // few hundred microseconds against a budget of twenty-odd milliseconds —
        // so a plot running from zero to the deadline drew every column as a
        // smear one pixel off the bottom edge, and the variation, which is the
        // whole reason this chart exists, could not be read at all. The headroom
        // bar above is what says how the readings sit against the deadline; this
        // says how they sit against each other.
        let lo = samples.iter().map(|s| s.min).min().unwrap_or(0);
        let hi = samples.iter().map(|s| s.max).max().unwrap_or(0);

        // A little room at each end, so the tallest column is not flush against
        // the top and the shortest is not standing on the floor. A run in which
        // every cycle took exactly the same time has no range to scale to and
        // would divide by zero, so it is given a span of its own size: the flat
        // line then lands across the middle rather than nowhere.
        let span = hi.saturating_sub(lo) as f64;

        let pad = if span > 0.0 {
            span * 0.08
        } else {
            (hi as f64 * 0.08).max(1.0)
        };

        let floor = (lo as f64 - pad).max(0.0);
        let ceiling = hi as f64 + pad;
        let range = (ceiling - floor).max(1.0);

        // Nanoseconds to a distance up the plot. Clamped, because a column is
        // only readable while it is inside the box that holds it.
        let y_of = |nanos: u64| {
            let y = PLOT_HEIGHT - ((nanos as f64 - floor) / range) * PLOT_HEIGHT;
            y.clamp(0.0, PLOT_HEIGHT)
        };

        // Packed to the right, so the newest column is always at the edge and
        // the chart fills leftwards as history accumulates.
        let offset = COLUMNS.saturating_sub(samples.len());

        let bars = samples.iter().enumerate().map(|(index, sample)| {
            let centre = (offset + index) as f64 * SLOT + SLOT / 2.0;

            let mean = sample.average();
            let deviation = sample.deviation();

            let top = y_of(sample.max);
            let bottom = y_of(sample.min);
            let average = y_of(mean);

            // A deviation is a distance either side of the average, and it is
            // drawn as one — but a window whose cycles all took the same time has
            // a deviation of zero, and a box of no height is a box that is not
            // there. The floor is what keeps the average's own mark legible.
            let spread_top = y_of(mean.saturating_add(deviation));
            let spread_bottom = y_of(mean.saturating_sub(deviation));
            let spread_height = (spread_bottom - spread_top).max(1.0);

            // The column is banded by its *worst* cycle, exactly as the headroom
            // reading above is: a window is as bad as the one cycle in it that
            // came closest to the deadline.
            let band = load.map(|load| Band::of(load.share(sample.max)).fill());

            html! {
                <g class={classes!("dsp-chart-column", band)}>
                    <rect
                        class="dsp-chart-range"
                        x={(centre - 0.5).to_string()}
                        y={top.to_string()}
                        width="1"
                        height={(bottom - top).max(1.0).to_string()}
                    />
                    <rect
                        class="dsp-chart-spread"
                        x={(centre - SLOT * 0.3).to_string()}
                        y={spread_top.to_string()}
                        width={(SLOT * 0.6).to_string()}
                        height={spread_height.to_string()}
                    />
                    <rect
                        class="dsp-chart-average"
                        x={(centre - SLOT * 0.35).to_string()}
                        y={(average - 0.5).to_string()}
                        width={(SLOT * 0.7).to_string()}
                        height="1"
                    />
                </g>
            }
        });

        // Where the deadline sits on the scale — drawn only when it is actually
        // on the scale.
        //
        // Now that the plot is scaled to its own readings, a healthy graph puts
        // the deadline far above the top of it, and a line pinned to the ceiling
        // would be a permanent warning that the cycles were about to overrun
        // when they were nowhere near it. It appears when the readings climb far
        // enough to be worth measuring against, which is the only time it says
        // anything.
        let deadline = load
            .map(|load| load.budget)
            .filter(|&budget| budget >= floor && budget <= ceiling)
            .map(|budget| {
                let y = y_of(budget as u64);

                html! {
                    <line
                        class="dsp-chart-deadline"
                        x1="0"
                        y1={y.to_string()}
                        x2={(COLUMNS as f64 * SLOT).to_string()}
                        y2={y.to_string()}
                    />
                }
            });

        html! {
            <>
                // The two ends of the scale, said outright. A plot scaled to its
                // own readings has no fixed meaning for a height, so without
                // these a column standing twice as tall as its neighbour could be
                // twice the work or a fifth of a percent more of it.
                <div class="dsp-chart-wrap form-wide">
                    <svg
                        class="dsp-chart"
                        viewBox={format!("0 0 {} {PLOT_HEIGHT}", COLUMNS as f64 * SLOT)}
                        preserveAspectRatio="none"
                        role="img"
                        aria-label={self.l10n.text("dsp-chart")}
                    >
                        {deadline}
                        {for bars}
                    </svg>

                    <span class="dsp-chart-label dsp-chart-label-top">
                        {timing(ceiling as u64)}
                    </span>
                    <span class="dsp-chart-label dsp-chart-label-bottom">
                        {timing(floor as u64)}
                    </span>
                </div>

                <div class="chips form-wide">{for zooms}</div>
            </>
        }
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
    use super::{Band, Load, timing};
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
        // 256 frames at 48 kHz is 5.333ms per cycle.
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

        // Exactly on the deadline is already too late: the graph has moved on.
        // Measured at 48 frames, which is exactly 1ms — 256 frames at this rate
        // is 5.333…ms, a deadline no whole number of nanoseconds lands on.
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
        // A window did happen, it was just fast. That is not the same as having
        // no window at all, which `new` reports as `None`.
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
}
