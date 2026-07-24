//! The realtime analyzer (RTA) panel.
//!
//! Overlays every channel that has analysis enabled as its own line trace on a
//! shared log-frequency axis, in the style of an X32's on-screen RTA. Hovering a
//! frequency band reveals that band's frequency range and the level, in dB, of
//! every enabled analyzer in a readout pinned to the bottom-right.
//!
//! Ports contribute one trace each; a bus contributes one trace per enabled link
//! (that is what the audio engine publishes). A stereo source is analyzed a
//! channel at a time, so it draws a trace per side, labelled `L` and `R` the way
//! the mixer labels them. Bin magnitudes and the graph sample rate arrive over
//! the same channel as the meters; the sample rate is what lets each bin be
//! labelled with a real frequency.

use api::SampleTarget;
use web_sys::{Element, MouseEvent};
use yew::prelude::*;

use crate::{Global, GlobalSamples};

/// Plot viewBox. The plot fills the whole box (`preserveAspectRatio="none"`), so
/// a pointer's horizontal fraction maps linearly onto this width.
const VB_W: f64 = 1000.0;
const VB_H: f64 = 300.0;

/// Dynamic range of the display, in dB below full scale. `0 dB` sits at the top
/// of the plot, `-FLOOR_DB` at the bottom.
const FLOOR_DB: f64 = 72.0;

/// Number of log-frequency bands the traces are drawn at. Higher than the old
/// inline bar display for a smoother line.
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
const FREQ_LINES: [f64; 4] = [100.0, 1000.0, 10000.0, 20000.0];

/// One analyzer trace: a name, colour, and its per-band levels in dB.
struct Series {
    name: String,
    color: &'static str,
    db: Vec<f32>,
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

    // Hover position as a fraction across the plot width (0..1), or None.
    let hover = use_state(|| None::<f64>);
    let svg_ref = use_node_ref();

    // Collect the analyzed targets, in a stable order, with a display name.
    let mut targets: Vec<(SampleTarget, String)> = Vec::new();
    {
        let ports = global.ports().borrow();
        let buses = global.buses().borrow();

        for p in ports.values() {
            if p.analyze {
                targets.push((SampleTarget::Port { id: p.id }, p.name.clone()));
            }
        }

        for b in buses.values() {
            if !b.analyze {
                continue;
            }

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

                targets.push((
                    SampleTarget::BusLink {
                        id: b.id,
                        link: *link,
                    },
                    name,
                ));
            }
        }
    }

    let borrow = samples.samples().borrow();
    let sample_rate = borrow.sample_rate() as f64;

    // Expand each target into one entry per channel it published, so a stereo
    // source draws a trace per side rather than being summarized by one. The
    // channel count comes from the frame itself, so it always matches the data.
    let traces: Vec<(SampleTarget, usize, String)> = targets
        .iter()
        .flat_map(|(target, name)| {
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

                (*target, channel, name)
            })
        })
        .collect();

    // The number of published bins fixes the FFT size (`FFT_SIZE = 2 * bins`).
    // Find it from any channel that already has a spectrum.
    let bin_count = traces
        .iter()
        .filter_map(|(t, channel, _)| borrow.spectrum(*t, *channel))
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

    // Log-spread the non-DC bins across the bands (perceptual frequency).
    let log_max = ((n - 1) as f64).ln();
    let bands: Vec<Band> = (0..RTA_BANDS)
        .map(|i| {
            let lo_t = i as f64 / RTA_BANDS as f64;
            let hi_t = (i + 1) as f64 / RTA_BANDS as f64;
            let lo = ((log_max * lo_t).exp().floor() as usize).max(1);
            let hi = ((log_max * hi_t).exp().ceil() as usize).clamp(lo + 1, n);
            Band {
                lo,
                hi,
                f_lo: lo as f64 * bin_hz,
                f_hi: hi as f64 * bin_hz,
            }
        })
        .collect();

    let f_min = bands.first().map(|b| b.f_lo).unwrap_or(bin_hz);
    let f_max = bands.last().map(|b| b.f_hi).unwrap_or(sample_rate / 2.0);
    let log_span = (f_max / f_min).ln();

    // Map a frequency to an x in viewBox units, and a dB value to a y.
    let x_of = |f: f64| ((f / f_min).ln() / log_span).clamp(0.0, 1.0) * VB_W;
    let y_of = |db: f64| ((-db / FLOOR_DB).clamp(0.0, 1.0)) * VB_H;

    // Build a trace (per-band dB) for each analyzed channel that has data.
    let series: Vec<Series> = traces
        .iter()
        .enumerate()
        .filter_map(|(i, (target, channel, name))| {
            let bins = borrow.spectrum(*target, *channel)?;

            if bins.len() < 3 {
                return None;
            }

            let db = bands
                .iter()
                .map(|b| {
                    let hi = b.hi.min(bins.len());
                    let lo = b.lo.min(hi.saturating_sub(1));
                    let mag = bins[lo..hi].iter().copied().fold(0.0f32, f32::max);
                    20.0 * mag.max(1e-6).log10()
                })
                .collect();

            Some(Series {
                name: name.clone(),
                color: PALETTE[i % PALETTE.len()],
                db,
            })
        })
        .collect();

    // dB gridlines + labels.
    let db_grid = DB_LINES.iter().map(|&db| {
        let y = y_of(db);
        html! {
            <>
                <line class="rta-grid" x1="0" y1={y.to_string()} x2={VB_W.to_string()} y2={y.to_string()} />
                <text class="rta-grid-label" x="4" y={(y + 12.0).min(VB_H - 2.0).to_string()}>
                    {format!("{db:.0} dB")}
                </text>
            </>
        }
    });

    // Frequency gridlines + labels, only for marks within range.
    let freq_grid = FREQ_LINES
        .iter()
        .filter(|&&f| f > f_min && f < f_max)
        .map(|&f| {
            let x = x_of(f);
            html! {
                <>
                    <line class="rta-grid" x1={x.to_string()} y1="0" x2={x.to_string()} y2={VB_H.to_string()} />
                    <text class="rta-grid-label" x={(x + 3.0).to_string()} y={(VB_H - 4.0).to_string()}>
                        {fmt_freq(f)}
                    </text>
                </>
            }
        })
        .collect::<Html>();

    // Trace polylines.
    let traces = series.iter().map(|s| {
        let mut points = String::with_capacity(RTA_BANDS * 12);

        for (band, &db) in bands.iter().zip(s.db.iter()) {
            let center = (band.f_lo * band.f_hi).sqrt();
            let x = x_of(center);
            let y = y_of(db as f64);
            points.push_str(&format!("{x:.1},{y:.1} "));
        }

        html! {
            <polyline class="rta-trace" points={points} style={format!("stroke: {}", s.color)} />
        }
    });

    // Hover cursor + readout.
    let cursor = hover.as_ref().map(|&t| {
        let x = t * VB_W;
        html! { <line class="rta-cursor" x1={x.to_string()} y1="0" x2={x.to_string()} y2={VB_H.to_string()} /> }
    });

    let readout = match hover.as_ref() {
        Some(&t) => {
            // Map the hover fraction back to a frequency, then to its band.
            let freq = f_min * (f_max / f_min).powf(t);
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

    html! {
        <div class="rta">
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
                { for traces }
                { cursor }
            </svg>
            { readout }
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
