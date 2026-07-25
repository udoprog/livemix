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
const FREQ_LINES: [f64; 5] = [0.0, 100.0, 1000.0, 10000.0, 20000.0];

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
                f_lo: if i == 0 { 0.0 } else { lo as f64 * bin_hz },
                f_hi: hi as f64 * bin_hz,
            }
        })
        .collect();

    let f_max = bands.last().map(|b| b.f_hi).unwrap_or(sample_rate / 2.0);

    // The same mapping an overlaid equalizer response is drawn with, so a curve
    // lands exactly on the spectrum it is describing.
    let view = Viewport {
        width: VB_W,
        height: VB_H,
        f_min: 0.0,
        f_max,
        floor_db: FLOOR_DB,
        ceiling_db: 0.0,
    };

    let x_of = |f: f64| view.x_of(f);
    let y_of = |db: f64| view.y_of(db);

    // Build a trace (per-band dB) for each analyzed channel that has data.
    let series: Vec<Series> = traces
        .iter()
        .enumerate()
        .filter_map(|(i, (target, channel, name, host))| {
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
        .filter(|&&f| f < f_max)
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
            let center = if band.f_lo == 0.0 {
                0.0
            } else {
                (band.f_lo * band.f_hi).sqrt()
            };
            let x = x_of(center);
            let y = y_of(db as f64);
            points.push_str(&format!("{x:.1},{y:.1} "));
        }

        html! {
            <polyline class="rta-trace" points={points} style={format!("stroke: {}", s.color)} />
        }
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
                { overlays }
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
