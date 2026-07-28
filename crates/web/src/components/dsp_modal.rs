//! The dialog behind the DSP indicator: how much of each graph cycle the mixer
//! spends, and what it has already dropped.
//!
//! One number here matters more than the others. The graph hands the DSP a
//! cycle's worth of time to produce a cycle's worth of audio, and passes the
//! result on whether or not it is finished, so a cycle that runs long is not
//! merely slow, it is silence. The dialog therefore leads with the headroom left
//! of that deadline at the *worst* of the recently measured cycles, and only then
//! reports the times it was worked out from and the glitches that have already
//! happened.

use yew::prelude::*;

use crate::Global;
use crate::components::Modal;
use crate::l10n::{L10n, args};
use crate::state::{GlobalClock, GlobalTimings, use_changes};
use crate::ui::Help;

/// Where a cycle time falls against the time a cycle has. The status bar colours
/// its indicator by this and the dialog colours its bar by it, so the two always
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

#[derive(Properties, PartialEq)]
pub(crate) struct Props {
    pub(crate) on_reset: Callback<()>,
    pub(crate) on_close: Callback<()>,
}

#[function_component(DspModal)]
pub(crate) fn dsp_modal(props: &Props) -> Html {
    let l10n = use_context::<L10n>().expect("missing l10n");
    let global = use_context::<Global>().expect("missing global");

    // The readings this is made of, and nothing else.
    use_changes(|on| global.on_timings(on));
    use_changes(|on| global.on_clock(on));

    let timings = global.timings().borrow();
    let clock = global.clock().borrow();

    let load = Load::new(&timings, &clock);

    // Already the count since the last clear: the server keeps it, so that this
    // and the tray never report a different number of the same faults.
    let health = timings.health;

    // Each counter gets its value (danger-highlighted when non-zero) and, behind
    // the mark beside its name, what having moved at all would mean. A counter
    // is read by whether it is zero; the paragraph saying why it might not be
    // is only wanted once it isn't.
    let row = |name: &str, hint: &str, value: u64| {
        let value_color = (value > 0).then_some("text-danger");

        html! {
            <div class="columns health-row">
                <span class="health-name fill">
                    {l10n.text(name)}
                    <Help text={l10n.text(hint)} />
                </span>
                <span class={classes!("health-value", value_color)}>{value.to_string()}</span>
            </div>
        }
    };

    // A measured time, and once there is a budget to hold it against, the
    // share of a cycle it is. The share is the reading that means something on
    // its own; the time is what it was worked out from, so it trails it.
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
            <div class="columns dsp-timing">
                <span class="fill">{l10n.text(label)}</span>
                {share}
                <span class="dsp-timing-value">{timing(value)}</span>
            </div>
        }
    };

    // How much of a cycle the worst one took, and what this particular reading
    // has to say for itself. What headroom *is* stays behind the mark beside the
    // heading; a fault and a missing reading are not explanations of the dialog
    // but reports about the moment, so they are said outright.
    let (band, worst, state) = match load {
        Some(load) => {
            let band = load.band();

            // A dialog that says "0% headroom" and leaves it at that has
            // reported a fault without naming it. This is the one state worth
            // spending a sentence on what to do about.
            let state = matches!(band, Band::Over).then(|| {
                l10n.msg(
                    "dsp-headroom-over",
                    &args([("percent", load.percent()), ("budget", load.budget())]),
                )
            });

            (Some(band), Some(load.worst_share()), state)
        }
        // Without a budget there is no share of anything to report, so the bar
        // stays empty and says why instead.
        None => (None, None, Some(l10n.text("dsp-headroom-unknown"))),
    };

    // The bar fills with the load rather than draining with the headroom: a bar
    // that emptied as the headroom ran out would be at its calmest at the very
    // moment of the fault.
    let fill = worst.unwrap_or(0.0).clamp(0.0, 1.0) * 100.0;

    // Floored, so headroom is never rounded up into looking roomier than it is.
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

    html! {
        <Modal title={l10n.text("dsp-title")} on_close={props.on_close.clone()}>
            <div class="rows dsp-panel">
                <div class="rows dsp-headroom">
                    <div class="columns">
                        <span class="dsp-heading fill">
                            {l10n.text("dsp-headroom")}
                            <Help text={l10n.text("dsp-headroom-hint")} />
                        </span>
                        <span class={classes!("dsp-headroom-value", band.map(Band::text))}>
                            {headroom}
                        </span>
                    </div>

                    <div
                        class="dsp-bar"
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
                        <span class="hint">{state}</span>
                    }
                </div>

                <div class="rows dsp-timings">
                    <div class="columns dsp-timing">
                        <span class="fill">{l10n.text("dsp-budget")}</span>
                        <span class="dsp-timing-value">{budget}</span>
                    </div>

                    {reading("dsp-min", timings.min)}
                    {reading("dsp-avg", timings.average())}
                    {reading("dsp-max", timings.max)}
                </div>

                <span class="dsp-heading">{l10n.text("dsp-health")}</span>

                // Set as tightly as the cycle times above, which they are now
                // the same shape as: a name, and the one number that matters.
                <div class="rows dsp-counters">
                    {row("dsp-health-input-xruns", "dsp-health-input-xruns-hint", health.input_xruns)}
                    {row("dsp-health-output-xruns", "dsp-health-output-xruns-hint", health.output_xruns)}
                    {row("dsp-health-input-size", "dsp-health-input-size-hint", health.input_size_mismatch)}
                    {row("dsp-health-output-size", "dsp-health-output-size-hint", health.output_size_mismatch)}
                    {row("dsp-health-output-stalled", "dsp-health-output-stalled-hint", health.output_stalled)}
                    {row("dsp-health-output-inactive", "dsp-health-output-inactive-hint", health.output_inactive)}
                </div>

                // Titled rather than left to be guessed at: there is one set of
                // counters for the whole machine, so this is not a dismissal of
                // what *this* browser has seen.
                <button
                    class="btn"
                    title={l10n.text("dsp-reset-hint")}
                    onclick={props.on_reset.reform(|_: MouseEvent| ())}
                >
                    {l10n.text("dsp-reset")}
                </button>
            </div>
        </Modal>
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
