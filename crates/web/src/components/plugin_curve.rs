//! What a plugin is doing, drawn from what the plugin is doing.
//!
//! Both curves here are evaluated with the very functions the audio backend
//! runs: an equalizer's response comes from the same [`dsp::Coeffs`] its filters
//! use, and a dynamics processor's transfer curve from the same gain computer
//! its samples go through. Neither restates the DSP, so neither can drift from
//! it.

use api::{ChainHost, Insertion, PluginKind, SampleTarget};
use dsp::Coeffs;
use dsp::descriptor::{compressor as comp, eq, expander as exp};
use yew::prelude::*;

use crate::GlobalSamples;
use crate::state::Plugin;

/// How finely the equalizer response is sampled. Smooth enough that the curve
/// reads as continuous at any width the panel is given.
const CURVE_POINTS: usize = 160;

/// How a curve maps frequency and level onto a plot.
///
/// Shared with the analyzer so an overlaid response lands exactly on the
/// spectrum it is describing, rather than on its own idea of the same axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Viewport {
    /// Plot width in viewBox units.
    pub(crate) width: f64,
    /// Plot height in viewBox units.
    pub(crate) height: f64,
    /// The frequency at the left edge.
    pub(crate) f_min: f64,
    /// The frequency at the right edge.
    pub(crate) f_max: f64,
    /// How many dB below the top of the plot the bottom sits.
    pub(crate) floor_db: f64,
    /// How many dB above unity the plot can show. Zero for the analyzer, whose
    /// top is full scale; an equalizer panel needs room for a boost.
    pub(crate) ceiling_db: f64,
}

impl Viewport {
    /// A frequency as an x in viewBox units, on a perceptual axis.
    pub(crate) fn x_of(&self, freq: f64) -> f64 {
        if self.f_min <= 0.0 {
            // A pure logarithmic axis cannot contain DC. log1p gives the RTA a
            // real 0 Hz origin while becoming logarithmic above the bottom of
            // the audible range.
            const KNEE_HZ: f64 = 20.0;
            let span = (self.f_max / KNEE_HZ).ln_1p();

            if span <= 0.0 {
                return 0.0;
            }

            return ((freq.max(0.0) / KNEE_HZ).ln_1p() / span).clamp(0.0, 1.0) * self.width;
        }

        let span = (self.f_max / self.f_min).ln();

        if span <= 0.0 {
            return 0.0;
        }

        ((freq / self.f_min).ln() / span).clamp(0.0, 1.0) * self.width
    }

    /// The frequency at a fraction across the plot.
    pub(crate) fn freq_at(&self, fraction: f64) -> f64 {
        if self.f_min <= 0.0 {
            const KNEE_HZ: f64 = 20.0;
            let span = (self.f_max / KNEE_HZ).ln_1p();
            return KNEE_HZ * (span * fraction.clamp(0.0, 1.0)).exp_m1();
        }

        self.f_min * (self.f_max / self.f_min).powf(fraction)
    }

    /// A level as a y in viewBox units, linear in decibels.
    pub(crate) fn y_of(&self, db: f64) -> f64 {
        let span = self.ceiling_db + self.floor_db;

        if span <= 0.0 {
            return 0.0;
        }

        (((self.ceiling_db - db) / span).clamp(0.0, 1.0)) * self.height
    }
}

/// The frequency response of one equalizer, as an SVG path.
///
/// Sums every engaged section's magnitude, which is what a cascade of biquads
/// does to a signal, and is therefore the curve the equalizer actually has.
pub(crate) fn eq_response(plugin: &Plugin, rate: f32, view: &Viewport) -> String {
    let mut sections: Vec<Coeffs> = Vec::new();
    let rate = rate.max(1.0);

    if plugin.flag(eq::HIGHPASS_ENABLED) {
        sections.push(Coeffs::high_pass(
            rate,
            plugin.at(eq::HIGHPASS_FREQ),
            plugin.at(eq::HIGHPASS_Q),
        ));
    }

    if plugin.flag(eq::LOWPASS_ENABLED) {
        sections.push(Coeffs::low_pass(
            rate,
            plugin.at(eq::LOWPASS_FREQ),
            plugin.at(eq::LOWPASS_Q),
        ));
    }

    for band in 0..eq::BANDS {
        if !plugin.flag(eq::band(band, eq::BAND_ENABLED)) {
            continue;
        }

        let freq = plugin.at(eq::band(band, eq::BAND_FREQ));
        let gain = plugin.at(eq::band(band, eq::BAND_GAIN));
        let q = plugin.at(eq::band(band, eq::BAND_Q));

        sections.push(
            match plugin.at(eq::band(band, eq::BAND_TYPE)).round() as i32 {
                0 => Coeffs::peaking(rate, freq, q, gain),
                1 => Coeffs::low_shelf(rate, freq, q, gain),
                _ => Coeffs::high_shelf(rate, freq, q, gain),
            },
        );
    }

    let output_gain = plugin.at(eq::OUTPUT_GAIN) as f64;
    let mut points = String::with_capacity(CURVE_POINTS * 14);

    for i in 0..CURVE_POINTS {
        let fraction = i as f64 / (CURVE_POINTS - 1) as f64;
        let freq = view.freq_at(fraction);

        // Cascaded sections multiply, so their decibels add.
        let db = sections
            .iter()
            .map(|c| c.magnitude_db(freq as f32, rate) as f64)
            .sum::<f64>()
            + output_gain;

        let x = view.x_of(freq);
        let y = view.y_of(db);
        points.push_str(&format!("{x:.1},{y:.1} "));
    }

    points
}

/// The frequency response of every engaged equalizer on a target, drawn over an
/// existing plot.
///
/// Used by the analyzer to lay a channel's equalizer curve over that channel's
/// own spectrum, so what the filter is doing can be read against what it is
/// doing it to.
#[derive(Properties, PartialEq)]
pub(crate) struct OverlayProps {
    pub(crate) plugins: Vec<Plugin>,
    pub(crate) rate: f32,
    pub(crate) view: Viewport,
    pub(crate) color: String,
}

#[function_component(EqOverlay)]
pub(crate) fn eq_overlay(props: &OverlayProps) -> Html {
    let curves = props.plugins.iter().map(|plugin| {
        html! {
            <polyline
                class="plugin-curve"
                points={eq_response(plugin, props.rate, &props.view)}
                style={format!("stroke: {}", props.color)}
            />
        }
    });

    html! { <> { for curves } </> }
}

/// Plot geometry for the transfer square.
const SQ: f64 = 260.0;

/// The level range the square covers, in dBFS. Wide enough that a gate's
/// threshold and a compressor's knee both sit comfortably inside it.
const SQ_MIN_DB: f64 = -72.0;
const SQ_MAX_DB: f64 = 0.0;

#[derive(Properties, PartialEq)]
pub(crate) struct TransferProps {
    pub(crate) plugin: Plugin,
    /// The detector's current input level in dBFS, and what it is coming out as.
    pub(crate) input_db: f32,
    pub(crate) output_db: f32,
    pub(crate) reduction_db: f32,
}

/// The transfer curve of a dynamics plugin: input level across, output level up.
///
/// Shows the unity diagonal for reference, the curve the plugin follows, the
/// threshold it turns at, and a point riding the curve at whatever the signal is
/// doing right now. A bypassed plugin draws the same curve greyed, so what it
/// *would* do stays legible while it is out of circuit.
#[function_component(TransferCurve)]
pub(crate) fn transfer_curve(props: &TransferProps) -> Html {
    let plugin = &props.plugin;

    let x_of = |db: f64| ((db - SQ_MIN_DB) / (SQ_MAX_DB - SQ_MIN_DB)).clamp(0.0, 1.0) * SQ;
    let y_of = |db: f64| (1.0 - ((db - SQ_MIN_DB) / (SQ_MAX_DB - SQ_MIN_DB)).clamp(0.0, 1.0)) * SQ;

    // The same gain computers the audio thread evaluates per sample, so the
    // curve is the processor rather than a picture of one.
    let (threshold, makeup, out_db): (f32, f32, Box<dyn Fn(f32) -> f32>) = match plugin.kind {
        PluginKind::Compressor => {
            let (threshold, ratio, knee) = (
                plugin.at(comp::THRESHOLD),
                plugin.at(comp::RATIO),
                plugin.at(comp::KNEE),
            );

            (
                threshold,
                plugin.at(comp::MAKEUP),
                Box::new(move |x| dsp::compressor_out_db(x, threshold, ratio, knee)),
            )
        }
        _ => {
            let (threshold, ratio, knee, range) = (
                plugin.at(exp::THRESHOLD),
                plugin.at(exp::RATIO),
                plugin.at(exp::KNEE),
                plugin.at(exp::RANGE),
            );

            (
                threshold,
                plugin.at(exp::MAKEUP),
                Box::new(move |x| dsp::expander_out_db(x, threshold, ratio, knee, range)),
            )
        }
    };

    let mut points = String::with_capacity(CURVE_POINTS * 14);

    for i in 0..CURVE_POINTS {
        let db = SQ_MIN_DB + (SQ_MAX_DB - SQ_MIN_DB) * i as f64 / (CURVE_POINTS - 1) as f64;
        let x = x_of(db);
        let y = y_of(apply_makeup(out_db(db as f32), makeup) as f64);
        points.push_str(&format!("{x:.1},{y:.1} "));
    }

    let threshold_x = x_of(threshold as f64);

    // The operating point only means anything while the plugin is engaged and
    // something is actually going through it.
    let live = plugin.enabled && props.input_db > SQ_MIN_DB as f32;

    let point = live.then(|| {
        let x = x_of(props.input_db as f64);
        let y = y_of(apply_makeup(props.output_db, makeup) as f64);

        html! {
            <>
                <line class="transfer-drop" x1={x.to_string()} y1={y.to_string()} x2={x.to_string()} y2={SQ.to_string()} />
                <circle class="transfer-point" cx={x.to_string()} cy={y.to_string()} r="5" />
            </>
        }
    });

    let class = if plugin.enabled {
        "transfer"
    } else {
        "transfer transfer-bypassed"
    };

    html! {
        <div class={class}>
            <svg class="transfer-plot" viewBox={format!("0 0 {SQ} {SQ}")}>
                // Unity: where a signal would land untouched.
                <line class="transfer-unity" x1="0" y1={SQ.to_string()} x2={SQ.to_string()} y2="0" />
                <line
                    class="transfer-threshold"
                    x1={threshold_x.to_string()} y1="0"
                    x2={threshold_x.to_string()} y2={SQ.to_string()}
                />
                <polyline class="transfer-curve" points={points} />
                { point }
            </svg>
            <div class="transfer-readout">
                <DynamicsLevel
                    label="in"
                    value_db={props.input_db}
                    fraction={level_fraction(props.input_db)}
                />
                <DynamicsLevel
                    label="gain"
                    value_db={props.reduction_db}
                    fraction={reduction_fraction(props.reduction_db)}
                    reverse=true
                    active={live}
                />
            </div>
        </div>
    }
}

/// Makeup is applied after the dynamics curve, exactly as it is in the audio
/// processor, so it shifts both the static line and its live operating point.
#[inline]
fn apply_makeup(output_db: f32, makeup_db: f32) -> f32 {
    output_db + makeup_db
}

#[derive(Properties, PartialEq)]
struct DynamicsLevelProps {
    label: &'static str,
    value_db: f32,
    fraction: f64,
    #[prop_or_default]
    reverse: bool,
    #[prop_or(true)]
    active: bool,
}

/// A dynamics readout using the same segmented indicator as the channel meters.
#[function_component(DynamicsLevel)]
fn dynamics_level(props: &DynamicsLevelProps) -> Html {
    let class = classes!("transfer-level", props.reverse.then_some("reverse"));
    let cover = 100.0 - props.fraction.clamp(0.0, 1.0) * 100.0;

    html! {
        <div class="transfer-level-group">
            <span class="transfer-readout-label">{props.label}</span>
            <levels {class}>
                <cover style={format!("height: {cover}%")} />
            </levels>
            <span class="transfer-readout-value">
                { if props.active { fmt_db(props.value_db) } else { "—".to_owned() } }
            </span>
        </div>
    }
}

/// Place an absolute dBFS level on the meter's -72..0 dB range.
fn level_fraction(db: f32) -> f64 {
    ((f64::from(db) + 72.0) / 72.0).clamp(0.0, 1.0)
}

/// Gain reduction grows down from zero, hence the inverted meter.
fn reduction_fraction(db: f32) -> f64 {
    (-f64::from(db) / 72.0).clamp(0.0, 1.0)
}

/// A level in decibels, or a dash when there is nothing to show.
fn fmt_db(db: f32) -> String {
    if !db.is_finite() || db <= dsp::SILENCE_DB {
        return "—".to_owned();
    }

    format!("{db:.1} dB")
}

/// Plot geometry for the equalizer's own panel.
const EQ_W: f64 = 520.0;
const EQ_H: f64 = 200.0;
const EQ_RTA_BANDS: usize = 64;

/// dB gridlines on the equalizer panel.
const EQ_DB_LINES: [f64; 5] = [12.0, 0.0, -24.0, -48.0, -72.0];

/// Frequency gridlines on the equalizer panel.
const EQ_FREQ_LINES: [f64; 5] = [0.0, 100.0, 1000.0, 10_000.0, 20_000.0];

/// The viewport the equalizer's own panel draws in.
fn eq_viewport() -> Viewport {
    Viewport {
        width: EQ_W,
        height: EQ_H,
        f_min: 0.0,
        f_max: 20_000.0,
        floor_db: 72.0,
        ceiling_db: 18.0,
    }
}

#[derive(Properties, PartialEq)]
pub(crate) struct EqPlotProps {
    pub(crate) plugin: Plugin,
    pub(crate) rate: f32,
    pub(crate) target: SampleTarget,
}

/// An equalizer's response over the RTA of the channel it belongs to.
///
/// The response remains visible while spectrum data is unavailable, so a band
/// can still be dialled in before the first analyzer frame arrives.
#[function_component(EqPlot)]
pub(crate) fn eq_plot(props: &EqPlotProps) -> Html {
    let samples = use_context::<GlobalSamples>().expect("missing global samples");
    let view = eq_viewport();

    let db_grid = EQ_DB_LINES.iter().map(|&db| {
        let y = view.y_of(db);

        html! {
            <>
                <line class="plugin-grid" x1="0" y1={y.to_string()} x2={EQ_W.to_string()} y2={y.to_string()} />
                <text class="plugin-grid-label" x="4" y={(y - 3.0).max(10.0).to_string()}>
                    {format!("{db:+.0}")}
                </text>
            </>
        }
    });

    let freq_grid = EQ_FREQ_LINES.iter().map(|&f| {
        let x = view.x_of(f);

        html! {
            <>
                <line class="plugin-grid" x1={x.to_string()} y1="0" x2={x.to_string()} y2={EQ_H.to_string()} />
                <text class="plugin-grid-label" x={(x + 3.0).to_string()} y={(EQ_H - 4.0).to_string()}>
                    { if f >= 1000.0 { format!("{:.0}k", f / 1000.0) } else { format!("{f:.0}") } }
                </text>
            </>
        }
    });

    let class = if props.plugin.enabled {
        "plugin-eq"
    } else {
        "plugin-eq plugin-eq-bypassed"
    };

    let spectra =
        {
            let samples = samples.samples().borrow();
            let channels = samples.spectrum_channels(props.target);
            let rate = samples.sample_rate().max(props.rate as u32) as f64;
            let bar_slot = EQ_W / EQ_RTA_BANDS as f64;
            let channel_slot = bar_slot / channels.max(1) as f64;
            let bar_width = (channel_slot * 0.82).max(0.75);

            (0..channels)
                .flat_map(|channel| {
                    let bins = samples.spectrum(props.target, channel)?;
                    let bin_hz = rate / (2.0 * bins.len() as f64);
                    Some((0..EQ_RTA_BANDS).map(move |band| {
                    let f_lo = view.freq_at(band as f64 / EQ_RTA_BANDS as f64);
                    let f_hi = view.freq_at((band + 1) as f64 / EQ_RTA_BANDS as f64);
                    let lo = ((f_lo / bin_hz).floor() as usize).min(bins.len() - 1);
                    let hi =
                        ((f_hi / bin_hz).ceil() as usize).clamp(lo + 1, bins.len());
                    let magnitude = bins[lo..hi].iter().copied().fold(0.0f32, f32::max);
                    let db = 20.0 * f64::from(magnitude.max(1e-6)).log10();
                    let x = band as f64 * bar_slot
                        + channel as f64 * channel_slot
                        + (channel_slot - bar_width) * 0.5;
                    let y = view.y_of(db);

                    html! {
                        <rect
                            class={classes!("plugin-rta-bar", format!("channel-{channel}"))}
                            x={x.to_string()}
                            y={y.to_string()}
                            width={bar_width.to_string()}
                            height={(EQ_H - y).max(0.0).to_string()}
                        />
                    }
                })
                .collect::<Html>())
                })
                .collect::<Html>()
        };

    html! {
        <div {class}>
            <svg class="plugin-eq-plot" viewBox={format!("0 0 {EQ_W} {EQ_H}")} preserveAspectRatio="none">
                { for db_grid }
                { for freq_grid }
                { spectra }
                <polyline
                    class="plugin-curve plugin-curve-own"
                    points={eq_response(&props.plugin, props.rate, &view)}
                />
            </svg>
        </div>
    }
}

/// The visualization a plugin has, beyond its own controls.
///
/// An equalizer shows its response; a dynamics plugin shows a level against a
/// level, which nothing else on screen does.
pub(crate) fn visual(
    plugin: &Plugin,
    levels: api::PluginLevels,
    rate: f32,
    host: ChainHost,
) -> Html {
    match plugin.kind {
        PluginKind::Eq => html! {
            <EqPlot
                plugin={plugin.clone()}
                {rate}
                target={match host {
                    ChainHost::Port { id } => SampleTarget::Port { id },
                    ChainHost::Bus { id } => SampleTarget::Bus { id },
                }}
            />
        },
        PluginKind::Compressor | PluginKind::Expander => html! {
            <TransferCurve
                plugin={plugin.clone()}
                input_db={levels.input}
                output_db={levels.output}
                reduction_db={levels.reduction}
            />
        },
    }
}

/// A short label for where a plugin sits relative to the fader.
pub(crate) fn insertion_label(insertion: Insertion) -> &'static str {
    if insertion.is_post_fader() {
        "Post"
    } else {
        "Pre"
    }
}

#[cfg(test)]
mod tests {
    use super::{Viewport, apply_makeup, level_fraction, reduction_fraction};

    #[test]
    fn zero_origin_frequency_mapping_is_invertible() {
        let view = Viewport {
            width: 1000.0,
            height: 100.0,
            f_min: 0.0,
            f_max: 20_000.0,
            floor_db: 72.0,
            ceiling_db: 18.0,
        };

        assert_eq!(view.x_of(0.0), 0.0);

        for frequency in [20.0, 100.0, 1_000.0, 10_000.0, 20_000.0] {
            let fraction = view.x_of(frequency) / view.width;
            let round_trip = view.freq_at(fraction);
            assert!((round_trip - frequency).abs() < 1e-8 * frequency.max(1.0));
        }
    }

    #[test]
    fn dynamics_indicators_grow_in_their_respective_directions() {
        assert_eq!(level_fraction(-72.0), 0.0);
        assert_eq!(level_fraction(0.0), 1.0);
        assert_eq!(reduction_fraction(0.0), 0.0);
        assert!(reduction_fraction(-24.0) > reduction_fraction(-12.0));
    }

    #[test]
    fn makeup_shifts_the_dynamics_output() {
        assert_eq!(apply_makeup(-18.0, 6.0), -12.0);
        assert_eq!(apply_makeup(-18.0, -3.0), -21.0);
    }
}
