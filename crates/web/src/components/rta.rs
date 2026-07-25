//! The realtime analyzer (RTA) panel.
//!
//! Combines every channel that has analysis enabled into one coloured bar per
//! band on a shared perceptual-frequency axis, in the style of an X32's
//! on-screen RTA. Hovering a frequency band reveals that band's frequency range
//! and the level, in dB, of every enabled analyzer in a readout pinned to the
//! bottom-right.
//!
//! Ports contribute one trace each; a bus contributes one trace per enabled link
//! (that is what the audio engine publishes). A stereo source is analyzed a
//! channel at a time, so it draws a trace per side, labelled `L` and `R` the way
//! the mixer labels them. Bin magnitudes and the graph sample rate arrive over
//! the same channel as the meters; the sample rate is what lets each bin be
//! labelled with a real frequency.

use std::cell::RefCell;
use std::collections::BTreeMap;

use api::{ChainHost, SampleTarget};
use wasm_bindgen::UnwrapThrowExt;
use web_sys::{Element, MouseEvent, Performance};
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
pub(crate) enum Release {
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
        let held = self.levels.entry(key).or_insert_with(|| incoming.clone());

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

/// A perceptual-frequency band backed by one disjoint range of FFT bins.
struct Band {
    lo: usize,
    hi: usize,
    f_lo: f64,
    f_hi: f64,
    t_lo: f64,
    t_hi: f64,
}

/// Build display bands without pretending the FFT has more low-frequency
/// resolution than it does. Perceptual slot boundaries that round to the same
/// FFT bin are merged into one wider bar; every resulting bin range is
/// non-overlapping and contiguous.
fn analyzer_bands(view: &Viewport, bin_count: usize) -> Vec<Band> {
    let bin_hz = view.f_max / bin_count as f64;
    let mut bands = Vec::with_capacity(RTA_BANDS);
    let mut lo = 0;
    let mut start_slot = 0;

    for end_slot in 1..=RTA_BANDS {
        let t_hi = end_slot as f64 / RTA_BANDS as f64;
        let hi = ((view.freq_at(t_hi) / bin_hz).round() as usize).min(bin_count);

        if hi <= lo {
            continue;
        }

        bands.push(Band {
            lo,
            hi,
            f_lo: lo as f64 * bin_hz,
            f_hi: hi as f64 * bin_hz,
            t_lo: start_slot as f64 / RTA_BANDS as f64,
            t_hi,
        });
        lo = hi;
        start_slot = end_slot;
    }

    bands
}

pub(crate) enum Msg {
    SetGlobal(Global),
    SetSamples(GlobalSamples),
    Hover(Option<f64>),
    SetRelease(Release),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// Restrict the analyzer to one mixer target. `None` is the main RTA,
    /// which combines every target whose analyzer is enabled.
    #[prop_or_default]
    pub(crate) target: Option<SampleTarget>,
    /// Explicit response curves for an embedded equalizer editor.
    #[prop_or_default]
    pub(crate) equalizers: Vec<crate::state::Plugin>,
    /// Fallback sample rate before the first spectrum frame reaches the UI.
    #[prop_or_default]
    pub(crate) sample_rate: f32,
    /// Extra headroom for response curves that boost above unity.
    #[prop_or_default]
    pub(crate) ceiling_db: f64,
}

pub(crate) struct Rta {
    global: Global,
    _global_handle: ContextHandle<Global>,
    samples: GlobalSamples,
    _samples_handle: ContextHandle<GlobalSamples>,
    hover: Option<f64>,
    svg_ref: NodeRef,
    release: Release,
    released: RefCell<ReleaseDisplay>,
    /// Browser monotonic clock, acquired once rather than looked up for every
    /// spectrum frame.
    performance: Option<Performance>,
}

impl Component for Rta {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobal))
            .expect_throw("missing global");
        let (samples, _samples_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetSamples))
            .expect_throw("missing global samples");

        Self {
            global,
            _global_handle,
            samples,
            _samples_handle,
            hover: None,
            svg_ref: NodeRef::default(),
            release: Release::Medium,
            released: RefCell::new(ReleaseDisplay::default()),
            performance: web_sys::window().and_then(|window| window.performance()),
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetGlobal(global) => self.global = global,
            Msg::SetSamples(samples) => self.samples = samples,
            Msg::Hover(hover) => self.hover = hover,
            Msg::SetRelease(release) => self.release = release,
        }

        true
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let global = &self.global;
        let samples = &self.samples;

        // Hover position is a fraction across the plot width (0..1), or None.
        let hover = self.hover;

        // Collect the analyzed targets, in a stable order, with a display name and
        // the chain whose equalizers shape them — which is what the response overlay
        // is drawn from.
        let mut targets: Vec<(SampleTarget, String, Option<ChainHost>)> = Vec::new();
        if let Some(target) = ctx.props().target {
            targets.push((target, target_name(global, target), None));
        } else {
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
        let sample_rate = f64::from((borrow.sample_rate() as f32).max(ctx.props().sample_rate));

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

        // The main analyzer waits for real spectrum data. An embedded equalizer
        // can draw its response immediately, before its first analyzer frame.
        if (bin_count.is_none() && ctx.props().target.is_none()) || sample_rate <= 0.0 {
            return html! {
                <div class="rta">
                    <div class="rta-empty">{"Waiting for audio…"}</div>
                </div>
            };
        }
        let n = bin_count.unwrap_or(2048);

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
            ceiling_db: ctx.props().ceiling_db,
        };

        let bands = analyzer_bands(&view, n);

        let x_of = |f: f64| view.x_of(f);
        let y_of = |db: f64| view.y_of(db);

        // Build a trace (per-band dB) for each analyzed channel that has data.
        let now_ms = self
            .performance
            .as_ref()
            .map(Performance::now)
            .unwrap_or_default();
        let mut released = self.released.borrow_mut();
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
                let db = released.apply((*target, *channel), incoming, elapsed, self.release);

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

        let db_lines = if ctx.props().ceiling_db > 0.0 {
            let mut lines = Vec::with_capacity(DB_LINES.len() + 1);
            lines.push(ctx.props().ceiling_db);
            lines.extend(DB_LINES);
            lines
        } else {
            DB_LINES.to_vec()
        };

        // The SVG contains only geometry. Labels are HTML overlays so their text
        // remains the same physical size when a floating window is resized.
        let db_grid = db_lines.iter().map(|&db| {
        let y = y_of(db);
        html! { <line class="rta-grid" x1="0" y1={y.to_string()} x2={VB_W.to_string()} y2={y.to_string()} /> }
    });

        let db_labels = db_lines.iter().map(|&db| {
            let y = y_of(db);
            let edge = if db == ctx.props().ceiling_db {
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

        let freq_labels = FREQ_LINES.iter().filter(|&&f| f < f_max).map(|&f| {
            let x = x_of(f);
            html! {
                <span
                    class={classes!(
                        "rta-axis-label",
                        "rta-frequency-label",
                        (f == 0.0).then_some("rta-frequency-label-start"),
                    )}
                    style={format!("left: {}%", x / VB_W * 100.0)}
                >
                    {fmt_freq(f)}
                </span>
            }
        });

        // The analyzer has one bar per frequency band. Multiple enabled sources
        // contribute their loudest value to it; their individual values remain in
        // the hover readout below.
        let gap = VB_W / RTA_BANDS as f64 * 0.14;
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
            let y = y_of(db as f64);

            html! {
                <rect
                    class="rta-bar"
                    x={x.to_string()}
                    y={y.to_string()}
                    width={bar_width.to_string()}
                    height={(VB_H - y).max(0.0).to_string()}
                    style={format!("fill: {}", magnitude_color(db))}
                />
            }
        });

        // The equalizer curves of every analyzed channel, laid over the spectra they
        // shape. Drawn after the traces so a curve is never hidden behind one.
        let source_overlays = series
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

        let readout = match hover {
            Some(t) => {
                // Map the hover fraction back to a frequency, then to its band.
                let freq = view.freq_at(t);
                let bi = bands
                    .iter()
                    .position(|b| t < b.t_hi)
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
            let link = ctx.link().clone();
            let svg_ref = self.svg_ref.clone();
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
                    link.send_message(Msg::Hover(Some(t)));
                }
            })
        };

        let onmouseleave = ctx.link().callback(|_: MouseEvent| Msg::Hover(None));

        let release_controls = Release::ALL.into_iter().map(|next| {
            let selected = self.release == next;
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetRelease(next));

            html! {
                <button
                    type="button"
                    class={classes!("rta-release-option", selected.then_some("selected"))}
                    aria-pressed={selected.to_string()}
                    {onclick}
                >
                    {next.label()}
                </button>
            }
        });

        html! {
            <div class={classes!("rta", ctx.props().target.is_some().then_some("rta-embedded"))}>
                <div class="rta-toolbar">
                    <span class="rta-release-label">{"Release"}</span>
                    <div class="rta-release-options" role="group" aria-label="RTA bar release time">
                        { for release_controls }
                    </div>
                </div>
                <div class="rta-plot-wrap">
                    <svg
                        ref={self.svg_ref.clone()}
                        class="rta-plot"
                        viewBox={format!("0 0 {VB_W} {VB_H}")}
                        preserveAspectRatio="none"
                        {onmousemove}
                        {onmouseleave}
                    >
                        { for db_grid }
                        { freq_grid }
                        { for bars }
                        { source_overlays }
                        { explicit_overlay }
                        { cursor }
                    </svg>
                    { for db_labels }
                    { for freq_labels }
                    { readout }
                </div>
            </div>
        }
    }
}

fn target_name(global: &Global, target: SampleTarget) -> String {
    match target {
        SampleTarget::Port { id } => global
            .ports()
            .borrow()
            .get(&id)
            .map(|port| port.name.clone())
            .unwrap_or_else(|| "Channel".to_owned()),
        SampleTarget::Bus { id } => global
            .buses()
            .borrow()
            .get(&id)
            .map(|bus| format!("{} master", bus.name))
            .unwrap_or_else(|| "Bus master".to_owned()),
        SampleTarget::BusLink { id, link } => {
            let bus = global
                .buses()
                .borrow()
                .get(&id)
                .map(|bus| bus.name.clone())
                .unwrap_or_else(|| "Bus".to_owned());
            let port = global
                .ports()
                .borrow()
                .get(&link.to)
                .map(|port| port.name.clone());

            port.map(|port| format!("{bus} · {port}")).unwrap_or(bus)
        }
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
fn magnitude_color(db: f32) -> String {
    const BLUE: [u8; 3] = [45, 137, 255];
    const ORANGE: [u8; 3] = [255, 152, 0];
    const RED: [u8; 3] = [244, 52, 52];

    let (from, to, amount) = if db <= -20.0 {
        (BLUE, BLUE, 0.0)
    } else if db < -10.0 {
        (BLUE, ORANGE, (db + 20.0) / 10.0)
    } else {
        (ORANGE, RED, ((db + 10.0) / 10.0).clamp(0.0, 1.0))
    };

    let mix = |channel: usize| {
        (f32::from(from[channel]) + (f32::from(to[channel]) - f32::from(from[channel])) * amount)
            .round() as u8
    };

    format!("rgb({}, {}, {})", mix(0), mix(1), mix(2))
}

#[cfg(test)]
mod tests {
    use super::{Release, ReleaseDisplay, magnitude_color};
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

    #[test]
    fn magnitude_colour_uses_thresholds_and_smooth_transitions() {
        assert_eq!(magnitude_color(-30.0), "rgb(45, 137, 255)");
        assert_eq!(magnitude_color(-20.0), "rgb(45, 137, 255)");
        assert_eq!(magnitude_color(-15.0), "rgb(150, 145, 128)");
        assert_eq!(magnitude_color(-10.0), "rgb(255, 152, 0)");
        assert_eq!(magnitude_color(0.0), "rgb(244, 52, 52)");
    }
}
