//! What a plugin is doing, drawn from what the plugin is doing.

use std::fmt::Write;

use api::{ChainHost, PluginKind};
use dsp::descriptor::{compressor as comp, de_esser, eq, expander as exp, limiter};
use dsp::{BandShape, Coeffs, Pass};
use yew::prelude::*;

use crate::class;
use crate::components::{MeterConfig, PluginOutsWatch, meter_stops};
use crate::state::{GlobalSamples, Plugin};

/// How finely the equalizer response is sampled across the plot.
const EQ_CURVE_POINTS: usize = 640;

/// How finely a dynamics transfer curve is sampled. Its plot is a small square
/// and its curve is nearly straight, so it needs far fewer points.
const TRANSFER_POINTS: usize = 160;

/// How far past an edge a curve is still plotted, as a multiple of the plot's
/// own size.
const CURVE_OVERSHOOT: f64 = 1.0;

/// A value that has left the plot, held to something that can be written into a
/// path.
fn bounded(value: f64, size: f64) -> f64 {
    let overshoot = size * CURVE_OVERSHOOT;

    if value.is_nan() {
        return size + overshoot;
    }

    value.clamp(-overshoot, size + overshoot)
}

/// Where a plotted point may sit vertically: nowhere below the square. The
/// curve is allowed to overshoot so its shape stays readable, but the live
/// point means "this level now", so a zero transfer bottoms out on the bottom
/// edge rather than floating outside the plot.
fn point_y_of(y: f64) -> f64 {
    y.clamp(0.0, SQ)
}

/// How a curve maps frequency and level onto a plot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Viewport {
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) f_min: f64,
    pub(crate) f_max: f64,
    pub(crate) zero_fraction: f64,
    pub(crate) floor_db: f64,
    pub(crate) ceiling_db: f64,
}

impl Viewport {
    /// A frequency as an x in viewBox units, on a perceptual axis.
    pub(crate) fn x_of(&self, freq: f64) -> f64 {
        if self.f_min <= 0.0 {
            let start = f64::from(api::MIN_LOG_FREQUENCY);
            let zero = self.zero_fraction.clamp(0.0, 1.0);

            if freq <= start || self.f_max <= start {
                return (freq.max(0.0) / start).clamp(0.0, 1.0) * zero * self.width;
            }

            let logarithmic = (freq / start).ln() / (self.f_max / start).ln();
            return (zero + (1.0 - zero) * logarithmic.clamp(0.0, 1.0)) * self.width;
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
            let start = f64::from(api::MIN_LOG_FREQUENCY);
            let zero = self.zero_fraction.clamp(0.0, 1.0);
            let fraction = fraction.clamp(0.0, 1.0);

            if fraction <= zero || self.f_max <= start {
                return start * fraction / zero.max(f64::EPSILON);
            }

            let logarithmic = (fraction - zero) / (1.0 - zero).max(f64::EPSILON);
            return start * (self.f_max / start).powf(logarithmic);
        }

        self.f_min * (self.f_max / self.f_min).powf(fraction)
    }

    /// A level as a y in viewBox units, linear in decibels.
    pub(crate) fn y_of(&self, db: f64) -> f64 {
        self.curve_y_of(db).clamp(0.0, self.height)
    }

    /// A level as a y in viewBox units, allowed to leave the plot.
    pub(crate) fn curve_y_of(&self, db: f64) -> f64 {
        let span = self.ceiling_db + self.floor_db;

        if span <= 0.0 {
            return 0.0;
        }

        bounded((self.ceiling_db - db) / span * self.height, self.height)
    }

    /// The level at a fraction down the plot. The inverse of [`Self::y_of`],
    /// and what turns a dragged handle back into a gain.
    pub(crate) fn db_at(&self, fraction: f64) -> f64 {
        self.ceiling_db - fraction.clamp(0.0, 1.0) * (self.ceiling_db + self.floor_db)
    }
}

/// The frequency response of one equalizer, sampled across the plot.
fn eq_samples(plugin: &Plugin, rate: f32, view: &Viewport) -> Vec<(f64, f64)> {
    let mut sections: Vec<Coeffs> = Vec::new();
    let rate = rate.max(1.0);

    let mut corners: Vec<f64> = Vec::new();

    let mut window = [Coeffs::BYPASS; eq::MAX_STAGES];

    if plugin.flag(eq::HIGHPASS_ENABLED) {
        let freq = plugin.at(eq::HIGHPASS_FREQ);
        corners.push(f64::from(freq));

        sections.extend_from_slice(dsp::cascade(
            Pass::High,
            rate,
            freq,
            plugin.at(eq::HIGHPASS_Q),
            eq::stages(plugin.count_at(eq::HIGHPASS_SLOPE)),
            &mut window,
        ));
    }

    if plugin.flag(eq::LOWPASS_ENABLED) {
        let freq = plugin.at(eq::LOWPASS_FREQ);
        corners.push(f64::from(freq));

        sections.extend_from_slice(dsp::cascade(
            Pass::Low,
            rate,
            freq,
            plugin.at(eq::LOWPASS_Q),
            eq::stages(plugin.count_at(eq::LOWPASS_SLOPE)),
            &mut window,
        ));
    }

    for band in 0..plugin.bands() {
        if !plugin.flag(eq::band(band, eq::BAND_ENABLED)) {
            continue;
        }

        let freq = plugin.at(eq::band(band, eq::BAND_FREQ));
        let q = plugin.at(eq::band(band, eq::BAND_Q));

        let half_width = 2f64.powf(0.5 / f64::from(q).max(0.1));
        corners.push(f64::from(freq) / half_width);
        corners.push(f64::from(freq));
        corners.push(f64::from(freq) * half_width);

        sections.push(Coeffs::band(
            BandShape::from_index(plugin.count_at(eq::band(band, eq::BAND_TYPE))),
            rate,
            freq,
            q,
            plugin.at(eq::band(band, eq::BAND_GAIN)),
        ));
    }

    let output_gain = plugin.at(eq::OUTPUT_GAIN) as f64;

    let mut freqs = Vec::with_capacity(EQ_CURVE_POINTS + corners.len());

    freqs.extend((0..EQ_CURVE_POINTS).map(|i| {
        let fraction = i as f64 / (EQ_CURVE_POINTS - 1) as f64;
        view.freq_at(fraction)
    }));

    freqs.append(&mut corners);
    freqs.sort_by(f64::total_cmp);

    freqs
        .into_iter()
        .map(|freq| {
            let db = sections
                .iter()
                .map(|c| c.magnitude_db(freq as f32, rate) as f64)
                .sum::<f64>()
                + output_gain;

            (view.x_of(freq), view.curve_y_of(db))
        })
        .collect()
}

/// Sampled points as the `points` of a polyline.
fn points_of(samples: &[(f64, f64)]) -> String {
    let mut points = String::with_capacity(samples.len() * 14);

    for (x, y) in samples {
        _ = write!(points, "{x:.1},{y:.1} ");
    }

    points
}

/// The area between an equalizer's curve and unity, as an SVG path.
fn eq_area(samples: &[(f64, f64)], view: &Viewport) -> String {
    let (Some((first_x, _)), Some((last_x, _))) = (samples.first(), samples.last()) else {
        return String::new();
    };

    let unity = view.y_of(0.0);
    let mut path = String::with_capacity(samples.len() * 14 + 48);

    for (index, (x, y)) in samples.iter().enumerate() {
        let cmd = if index == 0 { 'M' } else { 'L' };
        _ = write!(path, "{cmd}{x:.1},{y:.1} ");
    }

    _ = write!(path, "L{last_x:.1},{unity:.1} L{first_x:.1},{unity:.1} Z");
    path
}

/// The frequency response of every engaged equalizer on a target, drawn over an
/// existing plot.
#[derive(Properties, PartialEq)]
pub(crate) struct OverlayProps {
    pub(crate) plugins: Vec<Plugin>,
    pub(crate) rate: f32,
    pub(crate) view: Viewport,
    pub(crate) color: String,
}

/// How many steps the shading over a pass filter's stopband fades in.
const PASS_SHADE_STOPS: usize = 12;

/// The attenuation at which a pass filter's shading reaches its darkest.
const PASS_SHADE_FULL_DB: f64 = 24.0;

/// How dark that darkest ever gets.
const PASS_SHADE_MAX: f64 = 0.5;

/// The shading over what an enabled pass filter has taken out.
fn pass_shading(plugin: &Plugin, rate: f32, view: &Viewport) -> Html {
    let mut window = [Coeffs::BYPASS; eq::MAX_STAGES];
    let mut shades = Vec::new();

    for (pass, on, corner_of, q_of, slope_of) in [
        (
            Pass::High,
            eq::HIGHPASS_ENABLED,
            eq::HIGHPASS_FREQ,
            eq::HIGHPASS_Q,
            eq::HIGHPASS_SLOPE,
        ),
        (
            Pass::Low,
            eq::LOWPASS_ENABLED,
            eq::LOWPASS_FREQ,
            eq::LOWPASS_Q,
            eq::LOWPASS_SLOPE,
        ),
    ] {
        if !plugin.flag(on) {
            continue;
        }

        let corner = plugin.at(corner_of);
        let sections = dsp::cascade(
            pass,
            rate,
            corner,
            plugin.at(q_of),
            eq::stages(plugin.count_at(slope_of)),
            &mut window,
        );

        let corner_x = view.x_of(f64::from(corner)).clamp(0.0, view.width);

        let (from, to) = match pass {
            Pass::High => (0.0, corner_x),
            Pass::Low => (corner_x, view.width),
        };

        if to - from <= 0.0 {
            continue;
        }

        let stops = (0..PASS_SHADE_STOPS).map(|i| {
            let along = i as f64 / (PASS_SHADE_STOPS - 1) as f64;
            let x = from + (to - from) * along;
            let freq = view.freq_at(x / view.width);

            let depth = -sections
                .iter()
                .map(|c| c.magnitude_db(freq as f32, rate) as f64)
                .sum::<f64>();

            let opacity = (depth / PASS_SHADE_FULL_DB).clamp(0.0, 1.0) * PASS_SHADE_MAX;

            html! {
                <stop
                    offset={format!("{along:.4}")}
                    stop-opacity={format!("{opacity:.3}")}
                />
            }
        });

        let id = match pass {
            Pass::High => format!("eq-stopband-hp-{}", plugin.id),
            Pass::Low => format!("eq-stopband-lp-{}", plugin.id),
        };

        shades.push(html! {
            <>
                <defs>
                    <linearGradient
                        class={class::PLUGIN_EQ_STOPBAND_FADE}
                        id={id.clone()}
                        gradientUnits="userSpaceOnUse"
                        x1={format!("{from:.1}")}
                        x2={format!("{to:.1}")}
                    >
                        { for stops }
                    </linearGradient>
                </defs>
                <rect
                    class={class::PLUGIN_EQ_STOPBAND}
                    x={format!("{from:.1}")}
                    y="0"
                    width={format!("{:.1}", to - from)}
                    height={format!("{:.1}", view.height)}
                    fill={format!("url(#{id})")}
                />
            </>
        });
    }

    html! { <> { for shades } </> }
}

#[function_component(EqOverlay)]
pub(crate) fn eq_overlay(props: &OverlayProps) -> Html {
    let filled = props.view.ceiling_db > 0.0;

    let curves = props.plugins.iter().map(|plugin| {
        let samples = eq_samples(plugin, props.rate, &props.view);

        let area = filled.then(|| {
            html! {
                <path
                    class={class::PLUGIN_CURVE_AREA}
                    d={eq_area(&samples, &props.view)}
                    style={format!("fill: {}", props.color)}
                />
            }
        });

        html! {
            <>
                { pass_shading(plugin, props.rate, &props.view) }
                { area }
                <polyline
                    class={class::PLUGIN_CURVE}
                    points={points_of(&samples)}
                    style={format!("stroke: {}", props.color)}
                />
            </>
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
    pub(crate) input_db: f32,
    pub(crate) output_db: f32,
    pub(crate) detector_db: f32,
    pub(crate) reduction_db: f32,
}

/// The transfer curve of a dynamics plugin: input level across, output level up.
#[function_component(TransferCurve)]
pub(crate) fn transfer_curve(props: &TransferProps) -> Html {
    let plugin = &props.plugin;

    let fraction = |db: f64| (db - SQ_MIN_DB) / (SQ_MAX_DB - SQ_MIN_DB);
    let x_of = |db: f64| bounded(fraction(db) * SQ, SQ);
    let y_of = |db: f64| bounded((1.0 - fraction(db)) * SQ, SQ);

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
        PluginKind::DeEsser => {
            let (threshold, range) = (plugin.at(de_esser::THRESHOLD), plugin.at(de_esser::RANGE));

            (
                threshold,
                0.0,
                Box::new(move |x| de_esser::out_db(x, threshold, range)),
            )
        }
        PluginKind::Limiter => {
            let ceiling = plugin.at(limiter::CEILING);

            (ceiling, 0.0, Box::new(move |x| limiter::out_db(x, ceiling)))
        }
        PluginKind::Eq
        | PluginKind::Reverb
        | PluginKind::Generator
        | PluginKind::Align
        | PluginKind::Delay
        | PluginKind::Chorus
        | PluginKind::Phaser
        | PluginKind::Saturation
        | PluginKind::StereoWidth
        | PluginKind::Position
        | PluginKind::Transient
        | PluginKind::Amplifier
        | PluginKind::Voice
        | PluginKind::Pitch
        | PluginKind::Synth => return html! {},
        PluginKind::Expander => {
            let (threshold, ratio, knee, range) = (
                plugin.at(exp::THRESHOLD),
                exp::ratio_of(plugin.at(exp::RATIO), plugin.flag(exp::GATE)),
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

    let mut points = String::with_capacity(TRANSFER_POINTS * 14);

    for i in 0..TRANSFER_POINTS {
        let db = SQ_MIN_DB + (SQ_MAX_DB - SQ_MIN_DB) * i as f64 / (TRANSFER_POINTS - 1) as f64;
        let x = x_of(db);
        let y = y_of(apply_makeup(out_db(db as f32), makeup) as f64);
        points.push_str(&format!("{x:.1},{y:.1} "));
    }

    let threshold_x = x_of(threshold as f64);

    let live = plugin.enabled && props.detector_db > SQ_MIN_DB as f32;

    let curve_out = apply_makeup(props.detector_db + props.reduction_db, makeup);

    let point = live.then(|| {
        let x = x_of(props.detector_db as f64);
        let y = point_y_of(y_of(curve_out as f64));

        html! {
            <>
                <line class={class::TRANSFER_DROP} x1={x.to_string()} y1={y.to_string()} x2={x.to_string()} y2={SQ.to_string()} />
                <circle class={class::TRANSFER_POINT} cx={x.to_string()} cy={y.to_string()} r="5" />
            </>
        }
    });

    let class = if plugin.enabled {
        class::TRANSFER
    } else {
        "livemix-transfer livemix-transfer-bypassed"
    };

    html! {
        <div class={class}>
            <svg class={class::TRANSFER_PLOT} viewBox={format!("0 0 {SQ} {SQ}")}>
                <line class={class::TRANSFER_UNITY} x1="0" y1={SQ.to_string()} x2={SQ.to_string()} y2="0" />
                <line
                    class={class::TRANSFER_THRESHOLD}
                    x1={threshold_x.to_string()} y1="0"
                    x2={threshold_x.to_string()} y2={SQ.to_string()}
                />
                <polyline class={class::TRANSFER_CURVE} points={points} />
                { point }
            </svg>

            <div class={class::TRANSFER_READOUT}>
                <DynamicsLevel
                    label="gain"
                    value_db={props.reduction_db}
                    fraction={reduction_fraction(props.reduction_db)}
                    reverse=true
                    active={live}
                    prominent=true
                />

                if plugin.keyed(dsp::INPUT_KEY) {
                    <DynamicsLevel
                        label="key"
                        value_db={props.detector_db}
                        fraction={level_fraction(props.detector_db)}
                        active={live}
                    />
                }

                <DynamicsLevel
                    label="in"
                    value_db={props.input_db}
                    fraction={level_fraction(props.input_db)}
                />
                <DynamicsLevel
                    label="out"
                    value_db={props.output_db}
                    fraction={level_fraction(props.output_db)}
                    active={live}
                />

                <span class={class::TRANSFER_READOUT_UNIT}>{UNIT}</span>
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
    #[prop_or_default]
    prominent: bool,
}

/// A dynamics readout using the same segmented indicator as the channel meters.
#[function_component(DynamicsLevel)]
fn dynamics_level(props: &DynamicsLevelProps) -> Html {
    let class = classes!(
        class::METER,
        // Carries no style - `meter` does that - but `dynamics.rs`'s BAR selects
        // on it, so it is a test hook and not dead weight.
        "transfer-level",
        props.reverse.then_some(class::REVERSE),
        props.prominent.then_some(class::TRANSFER_LEVEL_PROMINENT),
    );
    let group = classes!(class::TRANSFER_LEVEL_GROUP);
    let cover = 100.0 - props.fraction.clamp(0.0, 1.0) * 100.0;

    let meters = use_context::<MeterConfig>().unwrap_or_default();
    let stops = use_memo(meters, |meters| {
        meter_stops(meters.headroom, meters.silence)
    });

    let value = if props.active {
        fmt_db(props.value_db)
    } else {
        "-".to_owned()
    };

    html! {
        <div class={group}>
            <span class={class::TRANSFER_READOUT_LABEL}>{props.label}</span>

            <section {class} style={(!props.prominent).then(|| (*stops).clone())}>
                <section class={class::METER_COVER} style={format!("height: {cover}%")} />
            </section>

            <span class={class::TRANSFER_READOUT_VALUE}>{value}</span>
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

/// A level, or a dash when there is nothing to show.
fn fmt_db(db: f32) -> String {
    if !db.is_finite() || db <= dsp::SILENCE_DB {
        return "-".to_owned();
    }

    format!("{db:.1}")
}

/// What the readings under the meters are in, said once for the run.
const UNIT: &str = "dB";

/// The visualization a dynamics plugin has, beyond its own controls: a level
/// against a level, which nothing else on screen does.
pub(crate) fn transfer(host: ChainHost, plugin: &Plugin) -> Html {
    html! { <LiveTransfer {host} plugin={plugin.clone()} /> }
}

#[derive(Properties, PartialEq)]
pub(crate) struct LiveTransferProps {
    pub(crate) host: ChainHost,
    pub(crate) plugin: Plugin,
}

/// The transfer curve, taking the meter frame itself rather than being handed
/// it. **Where the levels arrive is the whole point**: an editor given them
/// redraws every parameter row of every plugin sixty times a second to move one
/// dot, and nothing else on that window moves on the frame.
///
/// **It asks for its own levels**, and only for as long as it is drawn: the
/// desk takes a plugin's reading only while some view's watch says it is
/// plotted, so a closed editor costs nothing.
#[function_component(LiveTransfer)]
pub(crate) fn live_transfer(props: &LiveTransferProps) -> Html {
    let Some(samples) = use_context::<GlobalSamples>() else {
        return Html::default();
    };

    let levels = samples.samples().borrow().plugin(props.plugin.id);

    html! {
        <>
            <PluginOutsWatch host={props.host} plugin={props.plugin.id} levels=true />
            <TransferCurve
                plugin={props.plugin.clone()}
                input_db={levels.input}
                output_db={levels.output}
                detector_db={levels.detector}
                reduction_db={levels.reduction}
            />
        </>
    }
}

#[cfg(test)]
mod tests {
    use super::{SQ, Viewport, apply_makeup, level_fraction, point_y_of, reduction_fraction};

    #[test]
    fn zero_origin_frequency_mapping_is_invertible() {
        let view = Viewport {
            width: 1000.0,
            height: 100.0,
            f_min: 0.0,
            f_max: 20_000.0,
            zero_fraction: 1.0 / api::DEFAULT_SPECTRUM_BANDS as f64,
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
    fn a_curve_leaves_the_plot_but_stays_writable() {
        let view = Viewport {
            width: 1000.0,
            height: 100.0,
            f_min: 0.0,
            f_max: 20_000.0,
            zero_fraction: 0.05,
            floor_db: 18.0,
            ceiling_db: 18.0,
        };

        assert!(view.curve_y_of(36.0) < 0.0);
        assert!(view.curve_y_of(-36.0) > view.height);
        assert_eq!(view.y_of(36.0), 0.0);
        assert_eq!(view.y_of(-36.0), view.height);

        for db in [f64::NEG_INFINITY, f64::INFINITY, f64::NAN, -1e12, 1e12] {
            assert!(view.curve_y_of(db).is_finite());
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

    #[test]
    fn the_live_point_never_leaves_the_square() {
        // A zero transfer bottoms out on the bottom edge, not below it.
        assert_eq!(point_y_of(SQ * 2.0), SQ);
        assert_eq!(point_y_of(SQ), SQ);

        // Levels inside the square are untouched.
        assert_eq!(point_y_of(SQ / 2.0), SQ / 2.0);
        assert_eq!(point_y_of(0.0), 0.0);

        // Nowhere above the top edge either.
        assert_eq!(point_y_of(-SQ), 0.0);
    }
}
