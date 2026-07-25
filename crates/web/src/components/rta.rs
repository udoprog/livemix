//! The realtime analyzer (RTA) panel.
//!
//! Overlays every channel that has analysis enabled as its own coloured bars on
//! a shared perceptual-frequency axis, in the style of an X32's on-screen RTA. Hovering a
//! frequency band reveals that band's frequency range and the level, in dB, of
//! every enabled analyzer in a readout pinned to the bottom-right.
//!
//! Ports contribute one trace each; a bus contributes one trace per enabled link
//! (that is what the audio engine publishes). A stereo source is analyzed a
//! channel at a time, so it draws a trace per side, labelled `L` and `R` the way
//! the mixer labels them. Bin magnitudes and the graph sample rate arrive over
//! the same channel as the meters; the sample rate is what lets each bin be
//! labelled with a real frequency.

use std::collections::BTreeMap;

use api::{ChainHost, SampleTarget};
use web_sys::{Element, MouseEvent};
use yew::prelude::*;

use crate::components::plugin_curve::{EqOverlay, Viewport};
use crate::{Global, GlobalSamples};

/// Plot viewBox. The plot fills the whole box (`preserveAspectRatio="none"`), so
/// a pointer's horizontal fraction maps linearly onto this width.
const VB_W: f64 = 1000.0;
const VB_H: f64 = 300.0;

/// Dynamic range of the display, in dB below full scale. `0 dB` sits at the top
/// of the plot, `-FLOOR_DB` at the bottom.
const FLOOR_DB: f64 = 72.0;

/// Number of perceptual-frequency bars across the display.
const RTA_BANDS: usize = 60;

/// Distinct trace colours, cycled by series index. A dedicated palette keeps
/// overlaid traces legible regardless of the channels' own (often similar)
/// colours.
const PALETTE: [&str; 8] = [
    "#4fc3f7", "#ff8a65", "#81c784", "#ba68c8", "#ffd54f", "#4db6ac", "#f06292", "#a1887f",
];

/// dB gridlines drawn across the plot.
const DB_LINES: [f64; 4] = [0.0, -24.0, -48.0, -72.0];

/// Frequency gridlines/labels (Hz), drawn only where they fall within range.
const FREQ_LINES: [f64; 5] = [0.0, 100.0, 1000.0, 10000.0, 20000.0];

/// How long a falling bar takes to traverse the analyzer's displayed range.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Release {
    Fast,
    Medium,
    Slow,
}

impl Release {
    const ALL: [Self; 3] = [Self::Fast, Self::Medium, Self::Slow];

    fn label(self) -> &'static str {
        match self {
            Self::Fast => "Fast",
            Self::Medium => "Medium",
            Self::Slow => "Slow",
        }
    }

    fn duration_seconds(self) -> f32 {
        match self {
            Self::Fast => 0.15,
            Self::Medium => 0.6,
            Self::Slow => 2.0,
        }
    }

    fn fall_db_per_second(self) -> f32 {
        FLOOR_DB as f32 / self.duration_seconds()
    }
}

#[derive(Default)]
struct ReleaseDisplay {
    at_ms: Option<f64>,
    levels: BTreeMap<(SampleTarget, usize), Vec<f32>>,
}

impl ReleaseDisplay {
    /// Start one display frame and return its elapsed time. The timestamp is
    /// shared by every series so channels decay in lockstep.
    fn begin_frame(&mut self, now_ms: f64) -> f32 {
        let elapsed = self
            .at_ms
            .map(|previous| ((now_ms - previous).max(0.0) / 1000.0) as f32)
            .unwrap_or(0.0);
        self.at_ms = Some(now_ms);
        elapsed
    }

    /// Rise immediately, but let a falling bar descend at the selected rate.
    fn apply(
        &mut self,
        key: (SampleTarget, usize),
        incoming: Vec<f32>,
        elapsed: f32,
        release: Release,
    ) -> Vec<f32> {
        let held = self
            .levels
            .entry(key)
            .or_insert_with(|| incoming.clone());

        if held.len() != incoming.len() {
            *held = incoming;
            return held.clone();
        }

        let fall = release.fall_db_per_second() * elapsed;

        for (displayed, next) in held.iter_mut().zip(incoming) {
            *displayed = next.max(*displayed - fall);
        }

        held.clone()
    }
}

/// One analyzer trace: a name, colour, and its per-band levels in dB.
struct Series {
    name: String,
    color: &'static str,
    db: Vec<f32>,
    /// The engaged equalizers shaping this trace, drawn over it in the same
    /// colour so it is obvious which spectrum a curve belongs to.
    equalizers: Vec<crate::state::Plugin>,
}

/// A log-frequency band: the bin range it covers and its frequency edges.
struct Band {
    lo: usize,
    hi: usize,
    f_lo: f64,
    f_hi: f64,
}

#[function_component(Rta)]
pub(crate) fn rta() -> Html {
    let global = use_context::<Global>().expect("missing global");
    let samples = use_context::<GlobalSamples>().expect("missing global samples");
    let release = use_state_eq(|| Release::Medium);
    let released = use_mut_ref(ReleaseDisplay::default);

    // Hover position as a fraction across the plot width (0..1), or None.
    let hover = use_state(|| None::<f64>);
    let svg_ref = use_node_ref();

    // Collect the analyzed targets, in a stable order, with a display name and
    // the chain whose equalizers shape them — which is what the response overlay
    // is drawn from.
    let mut targets: Vec<(SampleTarget, String, Option<ChainHost>)> = Vec::new();
    {
        let ports = global.ports().borrow();
        let buses = global.buses().borrow();

        for p in ports.values() {
            if p.analyze {
                targets.push((
                    SampleTarget::Port { id: p.id },
                    p.name.clone(),
                    Some(ChainHost::Port { id: p.id }),
                ));
            }
        }

        for b in buses.values() {
            if !b.analyze {
                continue;
            }

            targets.push((
                SampleTarget::Bus { id: b.id },
                format!("{} master", b.name),
                Some(ChainHost::Bus { id: b.id }),
            ));

            // Sort links for a stable trace order across frames.
            let mut links: Vec<_> = b.links.iter().filter(|(_, l)| l.enabled).collect();
            links.sort_by_key(|(link, _)| (link.from, link.to));

            let multi = links.len() > 1;

            for (link, _) in links {
                let name = if multi {
                    if let Some(to) = ports.get(&link.to) {
                        format!("{} · {}", b.name, to.name)
                    } else {
                        b.name.clone()
                    }
                } else {
                    b.name.clone()
                };

                // A route is a signal on its way through the bus, not a chain
                // host of its own: what shapes it is the source's chain and the
                // bus's, which are already drawn against their own traces.
                targets.push((
                    SampleTarget::BusLink {
                        id: b.id,
                        link: *link,
                    },
                    name,
                    None,
                ));
            }
        }
    }

    let borrow = samples.samples().borrow();
    let sample_rate = borrow.sample_rate() as f64;

    // Expand each target into one entry per channel it published, so a stereo
    // source draws a trace per side rather than being summarized by one. The
    // channel count comes from the frame itself, so it always matches the data.
    let traces: Vec<(SampleTarget, usize, String, Option<ChainHost>)> = targets
        .iter()
        .flat_map(|(target, name, host)| {
            let channels = borrow.spectrum_channels(*target);

            (0..channels).map(move |channel| {
                // A mono target is just its name; a stereo one names its sides,
                // matching how the mixer labels them.
                let name = if channels > 1 {
                    let side = if channel == 0 { "L" } else { "R" };
                    format!("{name} {side}")
                } else {
                    name.clone()
                };

                // Both sides of a stereo target share one chain, so only the
                // first draws its response — two identical curves on top of each
                // other would just look like one thicker one.
                let host = (channel == 0).then_some(*host).flatten();

                (*target, channel, name, host)
            })
        })
        .collect();

    // The number of published bins fixes the FFT size (`FFT_SIZE = 2 * bins`).
    // Find it from any channel that already has a spectrum.
    let bin_count = traces
        .iter()
        .filter_map(|(t, channel, ..)| borrow.spectrum(*t, *channel))
        .map(<[f32]>::len)
        .find(|&n| n >= 3);

    // Nothing to plot yet: no analyzed data or the rate is still unknown.
    let (Some(n), true) = (bin_count, sample_rate > 0.0) else {
        return html! {
            <div class="rta">
                <div class="rta-empty">{"Waiting for audio…"}</div>
            </div>
        };
    };

    // Frequency of bin `k` is `k * sample_rate / FFT_SIZE`.
    let bin_hz = sample_rate / (2.0 * n as f64);

    let f_max = sample_rate / 2.0;

    // Define the display before making its bands. This is important at the low
    // edge: deriving bands from FFT-bin logarithms and then drawing them on a
    // zero-origin axis leaves a large empty interval after DC.
    let view = Viewport {
        width: VB_W,
        height: VB_H,
        f_min: 0.0,
        f_max,
        floor_db: FLOOR_DB,
        ceiling_db: 0.0,
    };

    // Each band occupies exactly one bar-width in display space. Translate its
    // frequency edges back into FFT-bin ranges for aggregation.
    let bands: Vec<Band> = (0..RTA_BANDS)
        .map(|i| {
            let lo_t = i as f64 / RTA_BANDS as f64;
            let hi_t = (i + 1) as f64 / RTA_BANDS as f64;
            let f_lo = view.freq_at(lo_t);
            let f_hi = view.freq_at(hi_t);
            let lo = ((f_lo / bin_hz).floor() as usize).min(n - 1);
            let hi = ((f_hi / bin_hz).ceil() as usize).clamp(lo + 1, n);

            Band { lo, hi, f_lo, f_hi }
        })
        .collect();

    let x_of = |f: f64| view.x_of(f);
    let y_of = |db: f64| view.y_of(db);

    // Build a trace (per-band dB) for each analyzed channel that has data.
    let now_ms = web_sys::window()
        .and_then(|window| window.performance())
        .map(|performance| performance.now())
        .unwrap_or_default();
    let mut released = released.borrow_mut();
    let elapsed = released.begin_frame(now_ms);

    let series: Vec<Series> = traces
        .iter()
        .enumerate()
        .filter_map(|(i, (target, channel, name, host))| {
            let bins = borrow.spectrum(*target, *channel)?;

            if bins.len() < 3 {
                return None;
            }

            let incoming = bands
                .iter()
                .map(|b| {
                    let hi = b.hi.min(bins.len());
                    let lo = b.lo.min(hi.saturating_sub(1));
                    let mag = bins[lo..hi].iter().copied().fold(0.0f32, f32::max);
                    20.0 * mag.max(1e-6).log10()
                })
                .collect();
            let db = released.apply((*target, *channel), incoming, elapsed, *release);

            // The equalizers shaping this trace, so their response can be drawn
            // over the spectrum they produced it from.
            let equalizers = host
                .map(|host| {
                    global
                        .plugins()
                        .borrow()
                        .equalizers(host)
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();

            Some(Series {
                name: name.clone(),
                color: PALETTE[i % PALETTE.len()],
                db,
                equalizers,
            })
        })
        .collect();

    // The SVG contains only geometry. Labels are HTML overlays so their text
    // remains the same physical size when a floating window is resized.
    let db_grid = DB_LINES.iter().map(|&db| {
        let y = y_of(db);
        html! { <line class="rta-grid" x1="0" y1={y.to_string()} x2={VB_W.to_string()} y2={y.to_string()} /> }
    });

    let db_labels = DB_LINES.iter().map(|&db| {
        let y = y_of(db);
        let edge = if db == 0.0 {
            "rta-axis-label-top"
        } else if db == -FLOOR_DB {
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

    // Frequency gridlines, only for marks within range.
    let freq_grid = FREQ_LINES
        .iter()
        .filter(|&&f| f < f_max)
        .map(|&f| {
            let x = x_of(f);
            html! { <line class="rta-grid" x1={x.to_string()} y1="0" x2={x.to_string()} y2={VB_H.to_string()} /> }
        })
        .collect::<Html>();

    let freq_labels = FREQ_LINES
        .iter()
        .filter(|&&f| f < f_max)
        .map(|&f| {
            let x = x_of(f);
            html! {
                <span
                    class="rta-axis-label rta-frequency-label"
                    style={format!("left: {}%", x / VB_W * 100.0)}
                >
                    {fmt_freq(f)}
                </span>
            }
        });

    // Group each series inside a band. Bars remain individually coloured while
    // sharing the same frequency bins, rather than hiding one another.
    let bar_slot = VB_W / RTA_BANDS as f64;
    let series_slot = bar_slot / series.len().max(1) as f64;
    let bar_width = (series_slot * 0.82).max(1.0);
    let bars = series.iter().enumerate().flat_map(|(series_index, s)| {
        s.db.iter().enumerate().map(move |(band_index, &db)| {
            let x = band_index as f64 * bar_slot
                + series_index as f64 * series_slot
                + (series_slot - bar_width) * 0.5;
            let y = y_of(db as f64);

            html! {
                <rect
                    class="rta-bar"
                    x={x.to_string()}
                    y={y.to_string()}
                    width={bar_width.to_string()}
                    height={(VB_H - y).max(0.0).to_string()}
                    style={format!("fill: {}", s.color)}
                />
            }
        })
    });

    // The equalizer curves of every analyzed channel, laid over the spectra they
    // shape. Drawn after the traces so a curve is never hidden behind one.
    let overlays = series
        .iter()
        .filter(|s| !s.equalizers.is_empty())
        .map(|s| {
            html! {
                <EqOverlay
                    plugins={s.equalizers.clone()}
                    rate={sample_rate as f32}
                    view={view}
                    color={s.color.to_owned()}
                />
            }
        })
        .collect::<Html>();

    // Hover cursor + readout.
    let cursor = hover.as_ref().map(|&t| {
        let x = t * VB_W;
        html! { <line class="rta-cursor" x1={x.to_string()} y1="0" x2={x.to_string()} y2={VB_H.to_string()} /> }
    });

    let readout = match hover.as_ref() {
        Some(&t) => {
            // Map the hover fraction back to a frequency, then to its band.
            let freq = view.freq_at(t);
            let bi = bands
                .iter()
                .position(|b| freq < b.f_hi)
                .unwrap_or(bands.len() - 1);
            let band = &bands[bi];

            let rows = series.iter().map(|s| {
                let db = s.db.get(bi).copied().unwrap_or(f32::NEG_INFINITY) as f64;
                html! {
                    <div class="rta-readout-row">
                        <span class="rta-swatch" style={format!("background: {}", s.color)} />
                        <span class="rta-readout-name">{s.name.clone()}</span>
                        <span class="rta-readout-db">{format!("{:.1} dB", db.max(-99.0))}</span>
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
            <div class="rta-readout rta-readout-idle">{"Hover a band for levels"}</div>
        },
    };

    let onmousemove = {
        let hover = hover.clone();
        let svg_ref = svg_ref.clone();
        Callback::from(move |e: MouseEvent| {
            let Some(el) = svg_ref.cast::<Element>() else {
                return;
            };

            // Measure the svg directly (client_x is viewport-relative), so the
            // reading is correct no matter which child the event bubbled from —
            // Yew's delegated dispatch makes `current_target` unreliable.
            let rect = el.get_bounding_client_rect();
            let w = rect.width();

            if w > 0.0 {
                let t = ((e.client_x() as f64 - rect.left()) / w).clamp(0.0, 1.0);
                hover.set(Some(t));
            }
        })
    };

    let onmouseleave = {
        let hover = hover.clone();
        Callback::from(move |_: MouseEvent| hover.set(None))
    };

    let release_controls = Release::ALL.into_iter().map(|next| {
        let release = release.clone();
        let onclick = Callback::from(move |_: MouseEvent| release.set(next));

        html! {
            <button
                type="button"
                class={classes!("rta-release-option", (*release == next).then_some("selected"))}
                aria-pressed={(*release == next).to_string()}
                {onclick}
            >
                {next.label()}
            </button>
        }
    });

    html! {
        <div class="rta">
            <div class="rta-toolbar">
                <span class="rta-release-label">{"Release"}</span>
                <div class="rta-release-options" role="group" aria-label="RTA bar release time">
                    { for release_controls }
                </div>
            </div>
            <div class="rta-plot-wrap">
                <svg
                    ref={svg_ref}
                    class="rta-plot"
                    viewBox={format!("0 0 {VB_W} {VB_H}")}
                    preserveAspectRatio="none"
                    {onmousemove}
                    {onmouseleave}
                >
                    { for db_grid }
                    { freq_grid }
                    { for bars }
                    { overlays }
                    { cursor }
                </svg>
                { for db_labels }
                { for freq_labels }
                { readout }
            </div>
        </div>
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

#[cfg(test)]
mod tests {
    use super::{Release, ReleaseDisplay};
    use api::{PortId, SampleTarget};

    #[test]
    fn release_rises_immediately_and_falls_at_the_selected_rate() {
        let target = SampleTarget::Port { id: PortId::new(1) };
        let mut display = ReleaseDisplay::default();

        assert_eq!(
            display.apply((target, 0), vec![-30.0], 0.0, Release::Medium),
            vec![-30.0]
        );
        assert_eq!(
            display.apply((target, 0), vec![-10.0], 0.1, Release::Medium),
            vec![-10.0]
        );
        assert_eq!(
            display.apply((target, 0), vec![-50.0], 0.1, Release::Medium),
            vec![-22.0]
        );
    }
}
