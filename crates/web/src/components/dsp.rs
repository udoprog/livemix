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

use std::collections::{BTreeSet, VecDeque};
use std::ops::Range;

use musli::{Decode, Encode};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::Element;
use yew::prelude::*;

use crate::Global;
use crate::components::{Expander, clock};
use crate::l10n::{L10n, args};
use crate::state::{GlobalClock, GlobalTimings, Listener};
use crate::stored::is_default;
use crate::ui::{Help, OpenWindows, WindowKind};

/// How many columns the chart draws, whatever it is looking at.
///
/// The count is fixed and the *span* behind each column is what zoom changes, so
/// the bars stay the same size and only the amount of time behind each one
/// moves. A chart that changed shape as it was zoomed would be one where the eye
/// has to find its place again at every step.
///
/// Enough of them to read a shape from, and few enough that any one of them can
/// be picked out with a pointer: every column here is something to be *read*
/// (it has a range, a spread, an average and a glitch count) rather than a
/// pixel of a trend.
const COLUMNS: u64 = 32;

/// How wide one column is in the chart's own units, and how tall the whole plot
/// is. Only the ratio matters (the drawing is stretched to whatever width the
/// panel gives it), so these are chosen to make the arithmetic below read as
/// percentages.
const SLOT: f64 = 10.0;
const PLOT_HEIGHT: f64 = 100.0;

/// How much of the plot's height is given over to the glitch gutter.
///
/// A glitch count is not a cycle time and does not belong on the same axis, so
/// it gets a lane of its own along the bottom rather than a bar drawn against a
/// scale of nanoseconds.
///
/// Reserved whether or not anything has gone wrong. A lane that appeared only
/// once something did would resize the plot above it at the exact moment there
/// was something in it worth looking at, which is the one moment the eye cannot
/// afford to go looking for its place again.
const GUTTER: f64 = 0.2;

/// How tall the shortest glitch bar is drawn, as a share of the gutter.
///
/// The lane is scaled to the worst column on the chart, so beside a window that
/// dropped forty cycles a window that dropped one would round to nothing,
/// which is the wrong way round: that one is still a fault, and the chart is
/// read to find *where* the faults were.
const MIN_GLITCH: f64 = 0.3;

/// How tall the health chart is, in the same units [`PLOT_HEIGHT`] is.
///
/// Shorter than the cycle plot, and deliberately: that one is read for a
/// *shape* — a range, a spread and an average per column — where this is read
/// for where the bars are and how tall relative to each other. A run of counts
/// needs far less height to answer that, and the panel has other things to say.
const HEALTH_HEIGHT: f64 = 34.0;

/// And how tall one counter's own lane is, when the chart has been expanded into
/// a row per counter. Shorter again: a lane holds one series and is read beside
/// the name and the figure on the same line.
const LANE_HEIGHT: f64 = 14.0;

/// How far the pointer must travel before a press counts as a zoom rather than
/// as a press that wobbled, as a fraction of the plot's width: about a column.
///
/// Without it every click on the chart would zoom to the pixel under it, which
/// is the one thing a stray press must not do to a diagnostic somebody is in the
/// middle of reading.
const MIN_DRAG: f64 = 0.03;

/// The spans the chart can be zoomed out to by name, in published windows. The
/// server publishes one a second, so these are seconds.
///
/// Coarse steps rather than a continuous scale: each is a span somebody would
/// ask for by name, and dragging covers everything in between. Every one of them
/// is divided into the same [`COLUMNS`], so what a step changes is how much time
/// stands behind a column and never how many there are.
///
/// Merging is exact rather than approximate (see [`api::TimingSample`]), so
/// zooming out loses no outlier: a single slow cycle an hour ago is still the
/// `max` of the column that holds it, and the glitches counted under it are
/// still counted. That is the whole reason this can be a zoom at all rather than
/// a choice between separate recordings.
const SPANS: [(u64, &str); 5] = [
    (60, "dsp-zoom-1m"),
    (5 * 60, "dsp-zoom-5m"),
    (15 * 60, "dsp-zoom-15m"),
    (30 * 60, "dsp-zoom-30m"),
    (60 * 60, "dsp-zoom-60m"),
];

/// What stretch of the history the chart is looking at.
///
/// Held in the server's own numbering rather than as an index into the ring, so
/// that a view zoomed onto a stumble two minutes ago goes on showing that
/// stumble. An index from the front would slide one window to the left every
/// second as the oldest is dropped, carrying whatever was zoomed into off the
/// edge within a minute of arriving at it.
///
/// Stored in the session's `layout`, which is why it is serializable and why it
/// reaches the component as a property rather than living in it. The numbering
/// survives a restart (`api::TimingsHistoryEvent::first` is cached with the
/// windows), so a stored view still names the minute it named; where it
/// cannot, [`View::range`] clamps it back onto the history rather than showing
/// a stretch that is not there.
///
/// Exported as `DspView`: `View` says nothing on its own in a layout that also
/// remembers window geometry and which page the settings are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) struct View {
    /// Published windows across the whole chart, divided into [`COLUMNS`].
    ///
    /// Its own pair of predicates rather than [`is_default`], because the
    /// default here is not `u64`'s: a span of zero is a chart showing nothing.
    /// The whole view is skipped when it is the default, so this only says
    /// anything on a chart that has been frozen at the width it opens at — but
    /// that is exactly the row where a width nobody chose would be written.
    #[musli(default = default_span, skip_encoding_if = is_default_span)]
    pub(crate) span: u64,
    /// The window just past the right-hand edge, or `None` to follow whatever
    /// the newest is.
    ///
    /// Dragging a region out freezes it, because a view that went on sliding
    /// would carry the very thing it was pointed at off the screen. Widening it
    /// by name does not, because that is a question about how much to see and
    /// not about when.
    #[musli(default, skip_encoding_if = is_default)]
    pub(crate) end: Option<u64>,
}

fn default_span() -> u64 {
    View::DEFAULT.span
}

fn is_default_span(span: &u64) -> bool {
    *span == View::DEFAULT.span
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
    ///
    /// `start` is allowed to fall before the history begins. Those columns are
    /// drawn empty rather than dropped: a chart that shed them would be one
    /// whose columns changed width as livemix ran, and the width of a column is
    /// the only thing saying how much time stands behind it.
    fn range(self, first: u64, len: u64) -> Range<u64> {
        let live = first + len;
        let end = self.end.unwrap_or(live).clamp(first, live);
        let span = self.span.max(COLUMNS);
        end.saturating_sub(span)..end
    }
}

/// Everything the chart and the figures under it are drawn from, folded once.
///
/// One fold rather than two, because the plot and the readings below it are two
/// pictures of the same windows: working them out separately is two walks of the
/// history that can disagree, and a panel whose numbers do not match the bar
/// they are printed under is worse than one that shows only the bar.
struct Frame {
    /// One per column, oldest first. Some may be empty.
    columns: Vec<api::TimingSample>,
    /// One past the newest window held, which is *now*.
    live: u64,
    /// What the readings under the chart are about, and over what stretch.
    ///
    /// The hovered column when there is one, and otherwise the whole of what is
    /// on the chart. That is the point of it: the panel used to report the last
    /// second whatever the chart was showing, so zooming onto a stumble a
    /// quarter of an hour ago left every figure beside it describing now.
    focus: api::TimingSample,
    focused: Range<u64>,
}

impl Frame {
    /// Fold the history into the columns one view draws, and pick out what the
    /// readings are about.
    ///
    /// `None` when nothing has been measured yet, which is the state livemix
    /// starts in: there is no chart to draw and no region to report, so the
    /// panel falls back to the live reading until the first window arrives.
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
///
/// Worked out from the view's own ends rather than by stepping a fixed stride,
/// exactly as [`columns`] does: the two must agree, or the readings would be
/// labelled with a stretch of time other than the one they were folded from.
fn span_of(view: &Range<u64>, column: u64) -> Range<u64> {
    let span = view.end.saturating_sub(view.start);
    view.start + span * column / COLUMNS..view.start + span * (column + 1) / COLUMNS
}

/// A zoom being dragged out.
#[derive(Debug, Clone, Copy)]
struct Drag {
    pointer: i32,
    /// Where the press landed and where the pointer is now, each a fraction
    /// across the plot.
    ///
    /// Fractions rather than columns, so the band drawn follows the pointer
    /// instead of snapping to the bars underneath it, and so a band narrower
    /// than one column is still a band, which is how a zoom reaches a resolution
    /// finer than the one it is being made from.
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

/// Fold the history down to the columns one view draws, oldest at the left.
///
/// Always exactly [`COLUMNS`] of them, some of which may be empty: a view can
/// reach back further than livemix has been running, and "nothing was measured
/// then" is a column with nothing in it rather than a column that is not there.
///
/// The boundaries are worked out from the view's own ends rather than by
/// stepping a fixed stride, so a span that does not divide evenly spreads the
/// remainder across the run instead of piling it into the last column.
///
/// Merging is [`api::TimingSample::merge`], which is exact, so a column stands
/// for the whole of its span rather than for a sample of it, including the
/// glitches counted under it.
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
///
/// Built from an **exhaustive destructure** with no `..`, for the reason
/// `Strip::changed` is: a counter added to [`api::HealthEvent`] fails to compile
/// here until it has been given a name, rather than quietly going unreported by
/// both the readings that walk this: the panel's own rows, and the readout
/// saying what one column of the chart is made of.
fn counters(health: &api::HealthEvent) -> [Counter; 12] {
    let api::HealthEvent {
        input_xruns,
        input_inactive,
        output_xruns,
        input_size_mismatch,
        output_size_mismatch,
        output_stalled,
        output_inactive,
        cycles_skipped,
        track_overruns,
        track_underruns,
        drift_dropped,
        drift_starved,
    } = *health;

    // The family is what the chart bands a counter by and what says whether a
    // non-zero reading is a fault; see `Family`. The groups below are the ones
    // the comments here already named in prose.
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
        // The one counter here that is *expected* to move. See `Family::Transient`.
        Counter {
            name: "dsp-health-input-inactive",
            value: input_inactive,
            family: Family::Transient,
        },
        mix("dsp-health-output-inactive", output_inactive),
        mix("dsp-health-cycles-skipped", cycles_skipped),
        // The two the disk can cause. Last, because they are the only ones here
        // that say nothing about whether the *mix* is running: a recording that
        // lost a block is a hole in a file, not a gap in what was heard.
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
        // And the two that only a backend opening its own devices can report: a
        // capture clock and a render clock that are not the same clock. A graph
        // server hides this by being the one clock everything runs on, so on
        // PipeWire these stay at zero.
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
///
/// **Only the ones its direction can produce.** A capture endpoint cannot be
/// short or late — those are about a device waiting to be *given* audio — and a
/// render endpoint has no discontinuities or missed cycles, which are about one
/// failing to hand audio over. Shown for both, half of every device's row would
/// be zeroes that can never be anything else, and a reading that is structurally
/// zero teaches somebody to skip the row it is in.
///
/// An **exhaustive destructure** with no `..`, for the reason [`counters`] is
/// one: a counter added to [`api::DeviceHealth`] fails to compile here until it
/// has been given a name and a side.
fn device_counters(direction: api::Direction, counts: DeviceCounts) -> Vec<Counter> {
    let DeviceCounts {
        short,
        late,
        discontinuities,
        missed,
        dropped,
        starved,
    } = counts;

    // Audio that did not change hands in time, whichever way it was going: the
    // desk was late to the device, or the device to the desk.
    let mix = |name, value| Counter {
        name,
        value,
        family: Family::Mix,
    };

    // A sink is played into, so `Input` is the playback side. The inversion is
    // the graph's; see `api::graph::GraphNode::direction`.
    let mut counters = match direction {
        api::Direction::Input => vec![mix("dsp-device-short", short), mix("dsp-device-late", late)],
        api::Direction::Output => vec![
            mix("dsp-device-discontinuities", discontinuities),
            mix("dsp-device-missed", missed),
        ],
    };

    // Both sides have buffering in front of them, and both can overrun and
    // underrun it, so these are asked of every device. The drift loop is what
    // fills and empties it, which is why they band with the desk's own clock
    // counters rather than with the two above.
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
///
/// [`api::DeviceHealth`] is the totals since the endpoint was opened and
/// [`api::DeviceWindow`] is one window's worth of them; the panel draws the same
/// six either way, and the summary row and the chart would otherwise each need a
/// copy of [`device_counters`] with one type filled in.
///
/// Both readers are **exhaustive destructures** with no `..`, for the reason
/// [`counters`] is one: a counter added to either type fails to compile here
/// until it has been given a name and a family.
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
            direction: _,
            period: _,
            buffer: _,
            short,
            late,
            discontinuities,
            missed,
            dropped,
            starved,
            // Not a counter and not a fault: it is what the device had left
            // rather than what it lost, and it is drawn above these with the
            // sizes it is a margin against.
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
        // By reference rather than by value: a window carries the name it is
        // matched by, so it is not `Copy`.
        let api::DeviceWindow {
            device: _,
            direction: _,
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
///
/// **The same columns the cycle plot uses**, folded from the same windows by the
/// same [`columns`] call — so the two charts stand one above the other with a
/// shared x-axis, and reading straight down a column is reading one stretch of
/// time. Two folds would be two charts that can disagree about which second is
/// which, which is the whole thing [`Frame`] exists to prevent.
struct Series {
    /// The l10n key naming the counter; its hint is the same key with `-hint`.
    name: &'static str,
    family: Family,
    /// One count per column, oldest first, and always exactly as many as there
    /// are columns: a stretch nothing was measured in is a zero rather than a
    /// gap, because a gap would shift every later column sideways.
    values: Vec<u64>,
    /// Everything in view, which is what the row beside the lane reads and what
    /// decides whether a counter is worth drawing at all.
    total: u64,
}

impl Series {
    /// Fold a run of columns into one series per counter.
    ///
    /// `of` is asked for each column's counters in a fixed order — every
    /// implementation walks an exhaustive destructure, so the order is the same
    /// for every column by construction and a series cannot come to hold two
    /// different counters' values.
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
    /// The l10n key naming it. Its hint is the same key with `-hint`.
    name: &'static str,
    value: u64,
    /// Which kind of trouble it names, which decides both the colour it is drawn
    /// in on the chart and whether a non-zero reading is painted as a fault.
    ///
    /// One answer where there were two: `fault` was a `bool` written out beside
    /// every counter, which is a thing to get wrong once per counter and says
    /// nothing about *which* kind of wrong. See [`Family`].
    family: Family,
}

impl Counter {
    /// Whether a non-zero value here is something that went wrong.
    const fn fault(&self) -> bool {
        self.family.fault()
    }
}

/// What *kind* of trouble a counter names, which is what the chart is banded by.
///
/// **A colour that says which family is a colour that teaches something**, where
/// twelve hues would only be a legend to look things up in. The three that are
/// faults are three different remedies — the mix is too slow, the clocks
/// disagree, the disk cannot keep up — so a stack that is mostly one colour has
/// already answered which part of the machine to go and look at.
///
/// There are exactly four, which is exactly how many inks a plot may use (see
/// `$plot-*-color`). That is a budget this had to fit rather than a coincidence
/// to lean on, and it fits because the counters really do fall into these
/// groups: the comments in [`counters`] were already saying so in prose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Family {
    /// Audio that did not change hands in time: the desk was late, or something
    /// it was waiting on was. The remedy is a bigger block or less work in one.
    Mix,
    /// Two clocks that are not the same clock. Only a backend that opens its own
    /// devices can see this, and the remedy is that device's own buffer.
    Clock,
    /// The disk, which can only ever cost a hole in a file: the audio thread
    /// never waits on one, so nothing here says the *mix* stopped.
    Disk,
    /// **Expected to move, and so not a fault.** `input_inactive` reads non-zero
    /// for a few cycles every time anything starts playing, because a link is
    /// silent by construction until both of its ends have run a cycle. It is
    /// left out of [`api::HealthEvent::total`] for that reason — so the tray,
    /// the badge and this panel agree — and it is left out of the condensed
    /// stack for the same one: a chart that grew a band every time somebody
    /// pressed play would be a chart that has to be ignored to be used.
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

    /// What the stylesheet bands it by, and what the legend calls it. A name
    /// rather than a colour, so the two desks answer it themselves.
    const fn key(self) -> &'static str {
        match self {
            Family::Mix => "dsp-family-mix",
            Family::Clock => "dsp-family-clock",
            Family::Disk => "dsp-family-disk",
            Family::Transient => "dsp-family-transient",
        }
    }
}

/// One foldable group of the panel; see [`Dsp::open`].
///
/// A key rather than a field per section, so that a device — of which there are
/// as many as the machine has endpoints — is a section like any other rather
/// than a list this has to grow a parallel list for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Section {
    /// The four figures the cycle chart was drawn from.
    Cycles,
    /// The desk's own counters, broken out of the condensed stack into a lane
    /// and a figure apiece.
    Health,
    /// One device, by the name it is published under. The name rather than an
    /// index, for the reason a device window is matched by one: an endpoint that
    /// comes or goes moves every entry after it, and a section keyed by position
    /// would then be open on whichever device inherited the row.
    Device(String),
}

impl Section {
    /// What a browser test finds this section by.
    ///
    /// A device answers to the name it is published under, which is the one
    /// thing about it that does not depend on the reader's language or on how
    /// many endpoints happen to be open.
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
    SetL10n(L10n),
    /// Open one section of the panel, or put it away.
    Toggle(Section, bool),
    /// Go to the page that can change what one device is running at.
    Configure(String),
    SetOpenWindows(OpenWindows),
    /// Show more time at less detail, or less at more, without moving where the
    /// chart is looking. One of [`SPANS`], in published windows.
    SetSpan(u64),
    /// Follow the newest window again, after a drag froze the view.
    Live,
    /// Back to what the window opens at, which is what a double-click on the
    /// plot asks for: one gesture out of any zoom, however deep.
    Home,
    /// A zoom being dragged out, and the hover that rides with it.
    Down(PointerEvent),
    Move(PointerEvent),
    Up(PointerEvent),
    /// The pointer left the plot, so there is no column to report on.
    Leave,
}

/// What the chart is looking at, and where a change to it goes.
///
/// The view is the *layout's*, not this component's, so that two browsers in one
/// session are reading the same stretch of the same chart: a diagnostic is
/// something two people look at together, and one of them saying "the spike four
/// minutes back" is no use if the other's chart is somewhere else. It follows
/// the analyzer's ballistics, which are in the layout for the same reason and
/// reach `Rta` the same way.
///
/// What is *not* here is the hover and the drag. Those are one pointer's, and
/// there is a pointer per browser.
#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) view: View,
    pub(crate) onview: Callback<View>,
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
    /// A zoom being dragged out, if one is.
    drag: Option<Drag>,
    /// Which column the pointer is over, and so which one the readout is about.
    hover: Option<u64>,
    /// The plot, held so that a pointer position can be measured against it.
    ///
    /// Measured directly rather than read off the event: `client_x` is
    /// viewport-relative and Yew's delegated dispatch makes `current_target`
    /// unreliable, so this is the only handle that answers the same way whichever
    /// bar the event bubbled out of.
    plot: NodeRef,
    /// How a press beside a device reaches the page that configures it.
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// Which sections are open.
    ///
    /// **Not in the layout**, unlike the view the chart is pointed at, and the
    /// difference is what the two are *for*: where the chart is looking is the
    /// subject two people are reading together and travels with the session,
    /// where this is how much of a group one of them has unfolded to answer one
    /// question. The same rule the inspector's bookkeeping switch follows, and
    /// it is what makes "condensed by default" mean anything — a panel that
    /// remembered every section somebody ever opened would come back as verbose
    /// as the one this replaced.
    open: BTreeSet<Section>,
}

impl Component for Dsp {
    type Message = Msg;
    type Properties = Props;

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

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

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
            // Everything folded away, which is what "condensed by default"
            // means: what a panel of diagnostics opens showing is the handful of
            // figures that decide whether anything else is worth reading.
            open: BTreeSet::new(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        let view = ctx.props().view;

        match msg {
            Msg::Changed => true,
            Msg::Toggle(section, open) => {
                let moved = if open {
                    self.open.insert(section)
                } else {
                    self.open.remove(&section)
                };

                moved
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

                // A frozen view is widened about its middle rather than about
                // its right-hand edge, so that whatever it was pointed at is
                // still on it afterwards. Anchoring on the edge would push that
                // off the left of a chart that had just been asked to show
                // *more*. A live one keeps its edge, because its edge is now.
                let end = view.end.map(|end| {
                    let centre = end.saturating_sub(view.span.max(COLUMNS) / 2);
                    centre.saturating_add(span.max(COLUMNS) / 2)
                });

                // Nothing is written here. The view belongs to the layout, so it
                // comes back as a property, which is also what carries it to
                // every other browser in the session.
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
                // A double-click delivers a press first, which has already taken
                // the plot for a drag that was never meant.
                self.drag = None;
                ctx.props().onview.emit(View::DEFAULT);
                true
            }
            Msg::Down(event) => {
                // The gesture follows the pointer wherever it goes, including
                // off the plot: a band is dragged to an edge as often as not,
                // and one that stopped being tracked there could never reach it.
                //
                // Captured on the plot rather than on whatever the press landed
                // on, which is a bar. Capture is released when the element
                // holding it leaves the document, and the bars are redrawn by
                // the very drag being tracked, so a capture taken on one of
                // them lets go the moment the band moves.
                if let Some(plot) = self.plot.cast::<Element>() {
                    _ = plot.set_pointer_capture(event.pointer_id());
                }

                // Otherwise the press begins a text selection over the panel.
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
                    // Redrawn on every move while dragging, not only when the
                    // column under the pointer changes: it is the band that is
                    // following the hand, and it is drawn where the hand is.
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
                // Not while a band is being dragged out: the pointer leaving the
                // plot is half of how a band reaches its edge, and the drag is
                // captured precisely so that it survives.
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

        // What the readings below the chart are of. Until the first window has
        // been published there is no chart and no region, so they report the
        // live second, which is also all the panel ever had before the chart
        // could be pointed at a stretch of the past.
        let focus = frame
            .as_ref()
            .map_or_else(|| timings.sample(), |f| f.focus.clone());

        // The glitches counted over the last minute, which is the server's
        // reading and so also the tray's. Deliberately *not* the region's: this
        // is the one figure in the window that has to agree with what the tray
        // and the toolbar are showing, and none of the three would be worth
        // consulting if each said something different.
        //
        // It is a rolling minute rather than a total to be dismissed, which is
        // why there is no longer anything here to press: a count that falls back
        // to zero once the machine settles never needed clearing, and one that
        // did was a warning that had to be ignored to be used.
        let recent = timings.health.total();

        // Each counter gets its value (danger-highlighted when non-zero) and,
        // behind the mark beside its name, what having moved at all would mean.
        // A counter is read by whether it is zero; the paragraph saying why it
        // might not be is only wanted once it isn't.
        let row = |counter: Counter| {
            let value_color = (counter.fault() && counter.value > 0).then_some("text-danger");
            let Counter { name, value, .. } = counter;

            html! {
                <div class="form-field">
                    <span class="form-label">
                        {l10n.text(name)}
                        <Help text={l10n.text(&format!("{name}-hint"))} />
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
                    AttrValue::from(l10n.msg(
                        "dsp-headroom-over",
                        &args([("percent", load.percent()), ("budget", load.budget())]),
                    ))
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
                AttrValue::from(l10n.msg("dsp-percent", &args([("percent", format!("{left:.0}"))])))
            }
            None => l10n.text("dsp-unknown"),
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

                // Beside the budget rather than down among the region's own
                // counters, because like the headroom above it this is a reading
                // of *now*: what the machine is doing this minute, which is the
                // question the toolbar's badge and the tray icon are both
                // answering with this very number.
                {row(Counter { name: "dsp-recent", value: recent, family: Family::Mix })}

                {self.chart(ctx, load, frame.as_ref())}

                <div class="form-rule" />

                // Everything from here down is a reading of the stretch named on
                // this line, and everything above it is a reading of now. The
                // rule and this row are the seam between the two, which is why
                // the figures were moved below the chart: a reading that follows
                // the pointer has to be beside the thing the pointer is on.
                <div class="form-field">
                    <span class="form-label">
                        {l10n.text("dsp-region")}
                        <Help text={l10n.text("dsp-region-hint")} />
                    </span>
                    <span class="form-value">{self.region(frame.as_ref())}</span>
                </div>

                if focus.is_empty() {
                    <span class="form-hint">{l10n.text("dsp-region-empty")}</span>
                } else {
                    <>
                        // **What the cycles under this stretch came to, as one
                        // line until it is asked about.** The chart above has
                        // already drawn the shape of them; these four are the
                        // figures behind it, and a panel that printed all four
                        // whether or not anybody was reading them is what put
                        // the device sections below the fold.
                        {self.section(
                            ctx,
                            Section::Cycles,
                            l10n.text("dsp-cycles-section"),
                            Some(l10n.text("dsp-cycles-section-hint")),
                            html! { {l10n.msg("dsp-cycles-summary", &args([
                                ("min", timing(focus.min)),
                                ("max", timing(focus.max)),
                                ("count", focus.count.to_string()),
                            ]))} },
                            Html::default(),
                            html! {
                                <>
                                    <div class="form-field">
                                        <span class="form-label">{l10n.text("dsp-cycles")}</span>
                                        <span class="form-value">{focus.count.to_string()}</span>
                                    </div>

                                    {reading("dsp-min", focus.min)}
                                    {reading("dsp-avg", focus.average())}
                                    {reading("dsp-max", focus.max)}
                                    {reading("dsp-deviation", focus.deviation())}
                                </>
                            },
                        )}

                        // And the same stretch's health, as a chart on the very
                        // columns the one above is drawn on.
                        {self.health(ctx, frame.as_ref(), &focus)}
                    </>
                }

                // **Which device, under what the desk as a whole did.** The
                // counters above say the machine glitched; these say which
                // endpoint and which way round, which is the difference between
                // a reading and a diagnosis on a backend that opens several
                // devices with a buffer size each.
                {self.devices(ctx, frame.as_ref())}
            </div>
        }
    }
}

impl Dsp {
    /// One foldable group, wired to this panel's own record of what is open.
    ///
    /// Every section on the panel goes through here rather than writing an
    /// `Expander` out, so that a group added later cannot arrive with its own
    /// idea of what a summary is or forget to be closable.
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
    ///
    /// **The chart is there whether or not the section is open**, which is the
    /// whole of what condensing this bought: the stack says when the trouble was
    /// and which part of the machine it belonged to, and that is the reading
    /// somebody came for. What opening adds is *which counter* — a lane and a
    /// figure apiece — which is the question only asked once the stack is not
    /// empty.
    fn health(
        &self,
        ctx: &Context<Self>,
        frame: Option<&Frame>,
        focus: &api::TimingSample,
    ) -> Html {
        let l10n = &self.l10n;

        let columns = frame.map_or(0, |frame| frame.columns.len());

        // One series per counter, in `counters`' own order and folded from the
        // very columns the plot above was drawn from.
        let series = Series::fold(columns, |column| {
            let window = frame.map(|frame| &frame.columns[column]);
            counters(&window.map(|w| w.health).unwrap_or_default())
        });

        let worst = worst_column(&series, columns);

        // A lane and a figure per counter, every one of them, including the ones
        // that never moved: what opening this is *for* is completeness, and a
        // list that quietly left out its zeroes would be one where a counter
        // reading zero and a counter that is not reported look the same.
        let lanes = series.iter().map(|s| {
            let value_color = (s.family.fault() && s.total > 0).then_some("text-danger");

            html! {
                <div class="form-field">
                    <span class="form-label">
                        {l10n.text(s.name)}
                        <Help text={l10n.text(&format!("{}-hint", s.name))} />
                    </span>
                    <span class="dsp-health-row">
                        {lane(s, worst, columns)}
                        <span class={classes!("form-value", value_color)}>
                            {s.total.to_string()}
                        </span>
                    </span>
                </div>
            }
        });

        // What each colour on the stack is. Only the families actually on the
        // chart: a key naming a band nobody can see is a key that has to be read
        // to discover it says nothing.
        let legend = Family::STACKED
            .into_iter()
            .filter(|family| series.iter().any(|s| s.family == *family && s.total > 0))
            .map(|family| {
                html! {
                    <span class="dsp-legend-item">
                        <span class={classes!("dsp-legend-swatch", family.key())} />
                        {l10n.text(family.key())}
                    </span>
                }
            })
            .collect::<Vec<_>>();

        let total = focus.health.total();

        html! {
            <>
                // The chart first and the fold under it: what is drawn is the
                // subject, and the press is an offer to say more about it.
                <div class="dsp-health form-wide">
                    {stacked(&series, columns)}
                    if !legend.is_empty() {
                        <div class="dsp-legend">{for legend}</div>
                    }
                </div>

                {self.section(
                    ctx,
                    Section::Health,
                    l10n.text("dsp-health"),
                    Some(l10n.text("dsp-health-hint")),
                    html! { {l10n.msg("dsp-health-summary", &args([("total", total.to_string())]))} },
                    Html::default(),
                    html! { <>{for lanes}</> },
                )}
            </>
        }
    }

    /// What each device the backend has open is running at, and what has gone
    /// wrong on it since it was opened.
    ///
    /// **Nothing at all where there are no devices**, which is every backend
    /// with one clock for the whole of itself: a graph has one buffer size,
    /// negotiated for every client on the machine at once, and a heading over an
    /// empty list would be livemix implying it had a reading it has not got.
    ///
    /// The name is resolved against the patchbay rather than shown as it
    /// arrives, because what arrives is what a *link* names the device by — on
    /// Windows a GUID — and nobody can pick their interface out of a list of
    /// those. Falling back to the raw name where the node is not there, which is
    /// a device that has just gone: a row that says less is better than a row
    /// that disappears while it is being read.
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

            // A sound card is published twice under one friendly name — once to
            // play into and once to read from — so the direction is part of
            // naming it and not decoration. The same two phrasings the settings
            // page picks a device by.
            let title = match health.direction {
                api::Direction::Input => {
                    l10n.msg("clock-device-playback", &args([("device", label)]))
                }
                api::Direction::Output => {
                    l10n.msg("clock-device-capture", &args([("device", label)]))
                }
            };

            // **This device's own rate, not the desk's.** Every number below is
            // a count of frames and only a rate turns one into a time — and a
            // microphone at 44.1k beside speakers at 48k is the ordinary shape
            // of a laptop, so the desk's rate would put the wrong milliseconds
            // against half the list.
            let rate = node.as_ref().and_then(api::GraphNode::rate);
            let frames = |value: u32| clock::frames(l10n, Some(value), rate);

            // **This device's own history, on the desk's own columns.** Matched
            // out of each window by name, and a window in which the endpoint was
            // not open at all contributes zeroes rather than shifting the run —
            // which is what makes a device that was plugged in half way along
            // draw its bars under the minutes it was actually there for.
            let series = Series::fold(columns, |column| {
                let window = frame.and_then(|frame| {
                    frame.columns[column]
                        .devices
                        .iter()
                        .find(|window| window.device == health.device)
                });

                device_counters(
                    health.direction,
                    window.map(DeviceCounts::of_window).unwrap_or_default(),
                )
            });

            let worst = worst_column(&series, columns);

            let lanes = series.iter().map(|s| {
                let value_color = (s.family.fault() && s.total > 0).then_some("text-danger");

                html! {
                    <div class="form-field">
                        <span class="form-label">
                            {l10n.text(s.name)}
                            <Help text={l10n.text(&format!("{}-hint", s.name))} />
                        </span>
                        <span class="dsp-health-row">
                            {lane(s, worst, columns)}
                            <span class={classes!("form-value", value_color)}>
                                {s.total.to_string()}
                            </span>
                        </span>
                    </div>
                }
            });

            // **The two figures that decide whether to open it**, and they are
            // deliberately not the same kind of number: the slack is how close
            // this endpoint has come to a fault and answers before anything has
            // gone wrong, and the total is what has already gone wrong since it
            // was opened. A device whose slack is comfortable and whose faults
            // are zero needs no further reading, which is the case this is
            // condensed for.
            let slack = match health.slack {
                Some(slack) => frames(slack),
                // Nothing has been through it yet, which is a device with no
                // reading rather than one with no room.
                None => l10n.text("dsp-unknown"),
            };

            let counts = DeviceCounts::of_health(health);
            let faults = device_counters(health.direction, counts)
                .into_iter()
                .map(|counter| counter.value)
                .fold(0u64, u64::saturating_add);

            let summary = html! {
                {l10n.msg("dsp-device-summary", &args([
                    ("running", frames(health.period).to_string()),
                    ("slack", slack.to_string()),
                    ("faults", faults.to_string()),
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
                                // What it is running at, beside what that cost:
                                // a fault count means nothing without the size
                                // it was counted at, and the size is the thing
                                // somebody came here to change.
                                <div class="form-field">
                                    <span class="form-label">
                                        {l10n.text("clock-device-running")}
                                    </span>
                                    <span class="form-value">{frames(health.period)}</span>
                                </div>

                                <div class="form-field">
                                    <span class="form-label">
                                        {l10n.text("clock-device-buffer")}
                                    </span>
                                    <span class="form-value">{frames(health.buffer)}</span>
                                </div>

                                // **The one reading here that answers before
                                // anything has gone wrong.** Everything under it
                                // is a fault that was already audible; this is
                                // how close the device came to one, which is
                                // what somebody choosing a buffer size is
                                // actually asking. Above the counters for that
                                // reason: it is the reading that is still useful
                                // when they are all zero.
                                <div class="form-field">
                                    <span class="form-label">
                                        {l10n.text("dsp-device-slack")}
                                        <Help text={l10n.text("dsp-device-slack-hint")} />
                                    </span>
                                    <span class="form-value">{slack.clone()}</span>
                                </div>

                                {for lanes}
                            </>
                        },
                    )}
                </>
            }
        });

        // The desk's counters are drawn against the stretch the chart is pointed
        // at; a device's totals are since it was opened. That is why the run
        // stands under its own heading rather than among the readings above:
        // they answer to the pointer and these do not.
        //
        // Its *chart*, though, is on the same columns as everything else — a
        // device window is a delta like any other, which is exactly what the
        // per-device buckets were added for.
        html! {
            <>
                <div class="form-rule" />

                <span class="form-heading">
                    {l10n.text("dsp-devices")}
                    <Help text={l10n.text("dsp-devices-hint")} />
                </span>

                {for rows}
            </>
        }
    }

    /// The way through to the page that can actually change what this device is
    /// running at.
    ///
    /// **A reading that names a fault and no way to act on it is half an
    /// answer.** Every counter under a device says the same thing in the end —
    /// this endpoint's buffer is the wrong size — and until this the reader had
    /// to go and find the settings window, pick the audio page, and pick the
    /// device out of a list by a name the panel was already showing them.
    ///
    /// It aims the settings window rather than opening a page of its own, for
    /// the reason the strip's routing button aims the routing window: the buffer
    /// size is a *setting* and there is one place settings live.
    fn configure(&self, ctx: &Context<Self>, device: &str) -> Html {
        let device = device.to_owned();

        let onclick = ctx
            .link()
            .callback(move |_: MouseEvent| Msg::Configure(device.clone()));

        html! {
            <button
                type="button"
                class="btn expander-action"
                data-test="dsp-device-configure"
                title={self.l10n.text("dsp-device-configure")}
                {onclick}
            >
                <span class={classes!("icon", WindowKind::Settings.icon())} />
            </button>
        }
    }

    /// Where a pointer sits across the plot, as a fraction of its width.
    ///
    /// `None` before the plot has been laid out, which is the one moment the
    /// measurement would be a division by zero.
    fn across(&self, client_x: i32) -> Option<f64> {
        let rect = self.plot.cast::<Element>()?.get_bounding_client_rect();

        (rect.width() > 0.0)
            .then(|| ((f64::from(client_x) - rect.left()) / rect.width()).clamp(0.0, 1.0))
    }

    /// What stretch the readings under the chart are of, said as a time.
    ///
    /// One phrasing for both cases. A hovered column and the whole chart are the
    /// same kind of answer (a run of windows with two ends), and saying them
    /// two different ways would make the panel look like it had changed subject
    /// when all that happened was that the pointer moved.
    fn region(&self, frame: Option<&Frame>) -> AttrValue {
        let l10n = &self.l10n;

        let Some(frame) = frame else {
            return l10n.text("dsp-unknown");
        };

        let from = elapsed(frame.live.saturating_sub(frame.focused.start));

        // The newest end of the newest column is *now*, and "0s ago" is a
        // reading somebody has to stop and work out.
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

        // A column cannot stand for less than one window, because there is
        // nothing finer to draw. A band narrower than that is widened about its
        // own centre rather than refused: the gesture said where to look, and
        // only how closely was out of reach.
        let (lo, hi) = if hi - lo < COLUMNS {
            let lo = ((lo + hi) / 2).saturating_sub(COLUMNS / 2);
            (lo, lo + COLUMNS)
        } else {
            (lo, hi)
        };

        View {
            span: hi - lo,
            // A band dragged out to the live edge is a request to go on
            // watching, not to freeze one second short of now.
            end: (hi < first + len).then_some(hi),
        }
    }

    /// The last hour of windows, or whatever stretch of it is being looked at,
    /// oldest at the left.
    ///
    /// Each column is the whole of what its span was rather than a single number
    /// out of it: the wick runs from its slowest cycle to its fastest, the box
    /// around the middle is a standard deviation either side of the average, and
    /// the line across the box is the average itself. Read together they answer
    /// the question a bare average cannot: whether the machine is steady. Two
    /// graphs with the same average, one drawing flat boxes and one drawing tall
    /// ones, are not the same machine to mix on, and it is the second that is
    /// about to glitch.
    ///
    /// Along the bottom, in a lane of its own, each column also carries what
    /// went *wrong* under it; see [`GUTTER`]. A cycle time and a dropped cycle
    /// are two different things and share no axis, but they share a moment, and
    /// the whole reason to look at this chart is to find the moment.
    ///
    /// Dragging across it zooms into what was dragged over; hovering a column
    /// puts every figure below the chart onto that column alone. The two
    /// gestures share a press, which is why a drag has to travel [`MIN_DRAG`]
    /// before it counts as one.
    fn chart(&self, ctx: &Context<Self>, load: Option<Load>, frame: Option<&Frame>) -> Html {
        let Some(frame) = frame else {
            return Html::default();
        };

        let samples = &frame.columns;

        // How much time is on the chart. A run of `.chip`s, like every other
        // small run of choices in the application, and only a run of spans:
        // *where* it is looking is said by dragging, which is a question with an
        // answer already on the screen.
        let spans = SPANS.iter().map(|&(span, label)| {
            let selected = ctx.props().view.span == span;
            let onclick = ctx.link().callback(move |_: MouseEvent| Msg::SetSpan(span));

            html! {
                <button
                    type="button"
                    class={classes!("chip", selected.then_some("selected"))}
                    aria-pressed={selected.to_string()}
                    {onclick}
                >
                    {self.l10n.text(label)}
                </button>
            }
        });

        // Offered only once the view has been frozen by a drag. A chart that is
        // already following the newest window has nothing to say about going
        // back to it, and a permanently lit "live" button would be one more
        // thing on the panel that is only ever a statement.
        let follow = ctx.props().view.end.is_some().then(|| {
            let onclick = ctx.link().callback(|_: MouseEvent| Msg::Live);

            html! {
                <button
                    type="button"
                    class="chip"
                    title={self.l10n.text("dsp-zoom-live-hint")}
                    {onclick}
                >
                    {self.l10n.text("dsp-zoom-live")}
                </button>
            }
        });

        // The chart is scaled to what is *in* it, not to the deadline.
        //
        // A cycle normally takes a small fraction of the time it is given (a
        // few hundred microseconds against a budget of twenty-odd
        // milliseconds), so a plot running from zero to the deadline drew
        // every column as a smear one pixel off the bottom edge, and the
        // variation, which is the whole reason this chart exists, could not be
        // read at all. The headroom bar above is what says how the readings
        // sit against the deadline; this says how they sit against each other.
        //
        // Only the columns that hold something take part. An empty one is a
        // stretch livemix was not running for, and its `min` of zero would drag
        // the floor of the scale down to a cycle time nothing ever took.
        let lo = samples
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| s.min)
            .min()
            .unwrap_or(0);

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

        // Where the cycle-time plot stops and the glitch gutter begins. Every
        // height above is measured against the first, not against the whole, so
        // that reserving the lane does not silently rescale the readings drawn
        // over it.
        let base = PLOT_HEIGHT * (1.0 - GUTTER);
        let gutter = PLOT_HEIGHT - base;

        // Nanoseconds to a distance up the plot. Clamped, because a column is
        // only readable while it is inside the box that holds it.
        let y_of = |nanos: u64| {
            let y = base - ((nanos as f64 - floor) / range) * base;
            y.clamp(0.0, base)
        };

        // The lane is scaled to the worst column on the chart rather than to a
        // fixed number of glitches: what is being read here is which moment was
        // the bad one, and against a fixed scale a healthy machine's single
        // dropped cycle and a failing one's forty would both be a red smear at
        // the bottom.
        let worst = samples
            .iter()
            .map(|s| s.health.total())
            .max()
            .unwrap_or(0)
            .max(1);

        let glitches = samples.iter().enumerate().filter_map(|(index, sample)| {
            let total = sample.health.total();

            if total == 0 {
                return None;
            }

            let height = (gutter * (total as f64 / worst as f64)).max(gutter * MIN_GLITCH);
            let centre = index as f64 * SLOT + SLOT / 2.0;

            Some(html! {
                <rect
                    class="dsp-chart-glitch"
                    x={(centre - SLOT * 0.3).to_string()}
                    y={(PLOT_HEIGHT - height).to_string()}
                    width={(SLOT * 0.6).to_string()}
                    height={height.to_string()}
                />
            })
        });

        // Every column keeps its place, and one standing for a stretch nothing
        // was measured in is simply not drawn. Packing what there is to one end
        // would move every bar sideways as the history filled, which is exactly
        // what a zoom into a moment cannot survive.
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

            // A deviation is a distance either side of the average, and it is
            // drawn as one, but a window whose cycles all took the same time has
            // a deviation of zero, and a box of no height is a box that is not
            // there. The floor is what keeps the average's own mark legible.
            let spread_top = y_of(mean.saturating_add(deviation));
            let spread_bottom = y_of(mean.saturating_sub(deviation));
            let spread_height = (spread_bottom - spread_top).max(1.0);

            // The column is banded by its *worst* cycle, exactly as the headroom
            // reading above is: a window is as bad as the one cycle in it that
            // came closest to the deadline.
            let band = load.map(|load| Band::of(load.share(sample.max)).fill());

            Some(html! {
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
            })
        });

        // Where the deadline sits on the scale, drawn only when it is actually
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

        let width = COLUMNS as f64 * SLOT;

        // The column under the pointer, marked behind the bars rather than
        // around them: what is being read is the bar, and a box drawn over it
        // would be between the eye and the reading.
        let marked = self.hover.map(|column| {
            html! {
                <rect
                    class="dsp-chart-hover"
                    x={(column as f64 * SLOT).to_string()}
                    y="0"
                    width={SLOT.to_string()}
                    height={PLOT_HEIGHT.to_string()}
                />
            }
        });

        // The band being dragged out, over everything, and only once it is wide
        // enough to be a zoom, so a press that has not travelled yet shows
        // nothing rather than flickering a sliver.
        let selection = self.drag.filter(|drag| drag.is_zoom()).map(|drag| {
            html! {
                <rect
                    class="dsp-chart-selection"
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
                // The two ends of the scale, said outright. A plot scaled to its
                // own readings has no fixed meaning for a height, so without
                // these a column standing twice as tall as its neighbour could be
                // twice the work or a fifth of a percent more of it.
                //
                // How deep the glitch lane is goes out as a custom property
                // rather than being restated in the stylesheet: the lower label
                // marks the foot of the *cycle-time* scale, which is the top of
                // that lane and not the bottom of the box.
                <div
                    class="dsp-chart-wrap form-wide"
                    style={format!("--dsp-gutter: {}%", GUTTER * 100.0)}
                >
                    <svg
                        ref={self.plot.clone()}
                        class={classes!("dsp-chart", self.drag.is_some().then_some("dragging"))}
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

                        // Where the cycle times stop and the glitch lane begins.
                        // Drawn whether or not the lane holds anything, because
                        // an empty lane is a reading too: nothing went wrong.
                        <line
                            class="dsp-chart-floor"
                            x1="0"
                            y1={base.to_string()}
                            x2={width.to_string()}
                            y2={base.to_string()}
                        />

                        {deadline}
                        {for bars}
                        {for glitches}
                        {selection}
                    </svg>

                    <span class="dsp-chart-label dsp-chart-label-top">
                        {timing(ceiling as u64)}
                    </span>
                    <span class="dsp-chart-label dsp-chart-label-bottom">
                        {timing(floor as u64)}
                    </span>
                </div>

                <div class="chips form-wide">
                    {for spans}
                    {follow}
                </div>

                <span class="form-hint">{self.l10n.text("dsp-chart-hint")}</span>
            </>
        }
    }
}

/// The tallest column any of these series reaches, counting only the families
/// that are faults.
///
/// What every health drawing is scaled against, and floored at one so that a
/// chart with nothing on it divides by something. Faults only, for the reason
/// [`Family::Transient`] gives: a chart scaled to include the cycles a source is
/// silent for while it starts up is a chart whose real faults are a smear along
/// the bottom.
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
///
/// **A count that is not zero is never drawn as nothing.** Beside a column that
/// dropped four hundred, a column that dropped one would round below a pixel —
/// and that one is still a fault, and finding *where* the faults were is what
/// the chart is read for. The same rule, and the same floor, the cycle plot's
/// own gutter follows.
fn bar_height(value: u64, worst: u64, height: f64) -> f64 {
    if value == 0 {
        return 0.0;
    }

    (height * (value as f64 / worst as f64)).max(height * MIN_GLITCH)
}

/// The condensed health chart: one stacked bar per column, banded by family.
///
/// Read as *when* and *which kind*: the height says how much trouble a stretch
/// held and the colours say which part of the machine it belonged to, which is
/// the question that decides where to go and look. Which *counter* it was is one
/// press further in, and that press is what expanding is.
fn stacked(series: &[Series], columns: usize) -> Html {
    let worst = worst_column(series, columns);

    let bars = (0..columns).flat_map(|column| {
        // Stacked from the foot up in one fixed order, so a column with two
        // families in it puts them in the same order as every other column: a
        // stack whose bands changed places would be one where a colour has to
        // be looked up rather than recognised.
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
                        class={classes!("dsp-health-bar", family.key())}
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
            class="dsp-health-plot"
            viewBox={format!("0 0 {} {HEALTH_HEIGHT}", columns as f64 * SLOT)}
            preserveAspectRatio="none"
            aria-hidden="true"
        >
            {for bars}
        </svg>
    }
}

/// One counter's own lane, drawn against the same scale as every other lane.
///
/// **The same scale, so the lanes can be compared**, which is the whole reason
/// to break the stack out: a reader wants to know whether the drift counter or
/// the mix counter is the one that moved, and lanes each scaled to themselves
/// would draw one event and four hundred at the same height.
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
                class={classes!("dsp-health-bar", series.family.key())}
                x={(centre - SLOT * 0.3).to_string()}
                y={(LANE_HEIGHT - height).to_string()}
                width={(SLOT * 0.6).to_string()}
                height={height.to_string()}
            />
        })
    });

    html! {
        <svg
            class="dsp-health-lane"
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
///
/// Coarse on purpose: this labels how long ago a column was, which is read to
/// place it in the run rather than to time anything.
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
        // Measured at 48 frames, which is exactly 1ms; 256 frames at this rate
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

        // Whatever the history has grown to, the right-hand edge is the end of
        // it and the span is measured back from there.
        assert_eq!(view.range(3_600, 100), 3_640..3_700);
        assert_eq!(view.range(3_600, 200), 3_740..3_800);

        // Reaching back further than livemix has been running is not an error:
        // the columns before it began are simply empty. What must not happen is
        // the span changing to fit, which would leave a column standing for a
        // different amount of time from the one beside it.
        assert_eq!(view.range(3_600, 10), 3_550..3_610);
    }

    #[test]
    fn a_frozen_view_stays_on_what_it_was_pointed_at() {
        let view = View {
            span: 60,
            end: Some(3_700),
        };

        // The ring rolls forward under it (sixty more windows published, sixty
        // dropped off the front), and the view is still on the same sixty. Held
        // as an index from the front of the ring, this is where it would have
        // slid a whole minute to the left.
        assert_eq!(view.range(3_600, 200), 3_640..3_700);
        assert_eq!(view.range(3_660, 200), 3_640..3_700);

        // Except that it cannot outrun the history in either direction: an end
        // ahead of the newest window is clamped back to it.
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
        // Four windows, one of which dropped a cycle.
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

        // A view wide enough that every column holds more than one window, so
        // the merge is what is being tested rather than a pass-through.
        let view = View {
            span: COLUMNS * 4,
            end: Some(3_604),
        };

        let out = columns(&history, 3_600, &view.range(3_600, 4));
        assert_eq!(out.len() as u64, COLUMNS);

        // Everything folds into one reading of the four windows: the fastest and
        // the slowest of them, and the one glitch, wherever it fell.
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
        // One window, and a view reaching back past the start of the history.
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

        // Still the full run of columns (the width of one is the only thing
        // saying how much time stands behind it), with everything before
        // livemix started empty.
        assert_eq!(out.len() as u64, COLUMNS);
        assert!(out[..COLUMNS as usize - 1].iter().all(|c| c.is_empty()));
        assert_eq!(out[COLUMNS as usize - 1].count, 1);
    }
}
