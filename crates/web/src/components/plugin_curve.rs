//! What a plugin is doing, drawn from what the plugin is doing.
//!
//! Both curves here are evaluated with the very functions the audio backend
//! runs: an equalizer's response comes from the same [`dsp::Coeffs`] its filters
//! use, and a dynamics processor's transfer curve from the same gain computer
//! its samples go through. Neither restates the DSP, so neither can drift from
//! it.

use std::fmt::Write;

use api::PluginKind;
use dsp::descriptor::{compressor as comp, eq, expander as exp};
use dsp::{BandShape, Coeffs, Pass};
use yew::prelude::*;

use crate::components::{MeterConfig, meter_stops};
use crate::state::Plugin;

/// How finely the equalizer response is sampled across the plot.
///
/// The plot is [`Viewport::width`] units wide and stretched to whatever width its
/// panel has, so this is a little finer than a point per two units: a segment
/// stays under a couple of pixels at any size, and a bell reads as a curve
/// rather than as the corners of one.
const EQ_CURVE_POINTS: usize = 640;

/// How finely a dynamics transfer curve is sampled. Its plot is a small square
/// and its curve is nearly straight, so it needs far fewer points.
const TRANSFER_POINTS: usize = 160;

/// How far past an edge a curve is still plotted, as a multiple of the plot's
/// own size.
///
/// A curve leaves the picture rather than flattening against it (see
/// [`Viewport::curve_y_of`]), but it cannot be left unbounded: a notch
/// evaluates to negative infinity and a bypassed cascade can be evaluated at a
/// frequency where the magnitude is not a number at all, and either one written
/// into a `points` attribute takes the whole polyline with it. One plot-size of
/// overshoot is far more than enough for the segment crossing the edge to have
/// the slope it actually has, which is the only part still on screen.
const CURVE_OVERSHOOT: f64 = 1.0;

/// A value that has left the plot, held to something that can be written into a
/// path.
///
/// The clamp is not a range the curve is being fitted into (that is exactly
/// what this exists to stop); it is a guard on the arithmetic. `NaN` is read as
/// the far side of the bottom, since a magnitude that is not a number is not a
/// level that is being heard.
fn bounded(value: f64, size: f64) -> f64 {
    let overshoot = size * CURVE_OVERSHOOT;

    if value.is_nan() {
        return size + overshoot;
    }

    value.clamp(-overshoot, size + overshoot)
}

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
    /// Fraction reserved for the linear DC-to-20 Hz band before the
    /// logarithmic portion begins.
    pub(crate) zero_fraction: f64,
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
    ///
    /// Clamped to the plot, because this places things that only mean anything
    /// while they can be seen: a grid line, the label naming it, the handle a
    /// band is dragged by. A curve is the exception and uses
    /// [`Self::curve_y_of`].
    pub(crate) fn y_of(&self, db: f64) -> f64 {
        self.curve_y_of(db).clamp(0.0, self.height)
    }

    /// A level as a y in viewBox units, allowed to leave the plot.
    ///
    /// A curve is the one thing here that still means something outside the
    /// picture. A band boosted past the top of the plot is at the top *and
    /// still climbing*, and a clamp draws it as a shelf that levels off at
    /// whatever value the axis happens to stop at: a shape the equalizer does
    /// not have, at a frequency it is not flat at. So the sample is left where
    /// it lands and the SVG viewport clips it, which is what a response running
    /// off the top of a plot looks like.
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
///
/// Sums every engaged section's magnitude, which is what a cascade of biquads
/// does to a signal, and is therefore the curve the equalizer actually has.
///
/// Points rather than a finished string, because two things are drawn from the
/// same samples (the curve, and the area between it and unity), and a few
/// hundred biquad evaluations is not worth doing twice for one frame of one
/// equalizer.
fn eq_samples(plugin: &Plugin, rate: f32, view: &Viewport) -> Vec<(f64, f64)> {
    let mut sections: Vec<Coeffs> = Vec::new();
    let rate = rate.max(1.0);

    // The frequencies the response is evaluated at whatever the uniform grid
    // does. A narrow bell's peak is a single point on the curve, and a grid that
    // steps over it draws a band shorter than the one being heard, so every
    // section is sampled at its own frequency as well.
    let mut corners: Vec<f64> = Vec::new();

    // Wide enough for the steepest slope either pass filter can be set to; only
    // the sections a slope actually asks for come back to be summed.
    let mut window = [Coeffs::BYPASS; eq::MAX_STAGES];

    if plugin.flag(eq::HIGHPASS_ENABLED) {
        let freq = plugin.at(eq::HIGHPASS_FREQ);
        corners.push(f64::from(freq));

        sections.extend_from_slice(dsp::cascade(
            Pass::High,
            rate,
            freq,
            plugin.at(eq::HIGHPASS_Q),
            eq::stages(plugin.at(eq::HIGHPASS_SLOPE)),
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
            eq::stages(plugin.at(eq::LOWPASS_SLOPE)),
            &mut window,
        ));
    }

    for band in 0..eq::bands(plugin.at(eq::BAND_COUNT)) {
        if !plugin.flag(eq::band(band, eq::BAND_ENABLED)) {
            continue;
        }

        let freq = plugin.at(eq::band(band, eq::BAND_FREQ));
        let q = plugin.at(eq::band(band, eq::BAND_Q));

        // Its centre, and where it is half as wide either side of it: three
        // points is what makes a narrow band read as round rather than as a
        // spike, however finely the rest of the plot is sampled.
        let half_width = 2f64.powf(0.5 / f64::from(q).max(0.1));
        corners.push(f64::from(freq) / half_width);
        corners.push(f64::from(freq));
        corners.push(f64::from(freq) * half_width);

        sections.push(Coeffs::band(
            BandShape::from_index(plugin.at(eq::band(band, eq::BAND_TYPE))),
            rate,
            freq,
            q,
            plugin.at(eq::band(band, eq::BAND_GAIN)),
        ));
    }

    let output_gain = plugin.at(eq::OUTPUT_GAIN) as f64;

    // The uniform grid and the frequencies that had to be in it, in order: a
    // polyline is only a curve if its points run across the plot.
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
            // Cascaded sections multiply, so their decibels add.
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
        // Written straight into the string: this runs a few hundred times per
        // curve per frame, and formatting into a temporary first would allocate
        // every one of them.
        _ = write!(points, "{x:.1},{y:.1} ");
    }

    points
}

/// The area between an equalizer's curve and unity, as an SVG path.
///
/// What is filled is the *departure from flat*: a boost fills up from the 0 dB
/// line to the curve, a cut fills down from it, and an equalizer doing nothing
/// fills nothing at all. That is the reading a mixer's equalizer display has,
/// and it is why the fill is bounded by unity rather than by an edge of the
/// plot: an area measured from the top of the plot would be at its largest when
/// the equalizer was flat.
///
/// The path closes back along the unity line, so where the curve crosses it the
/// outline self-intersects and each lobe is filled on its own. Both fill rules
/// give the same answer for that, so the default is left alone.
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

/// How many steps the shading over a pass filter's stopband fades in.
///
/// It is following a rolloff that is a straight line on these axes, so a handful
/// of stops is already indistinguishable from the curve itself.
const PASS_SHADE_STOPS: usize = 12;

/// The attenuation at which a pass filter's shading reaches its darkest.
///
/// Not the plot's whole range: a filter is *audibly* finished long before it
/// stops measuring, and shading that only deepened fully at the bottom of the
/// plot would leave the region a highpass has plainly emptied looking half
/// removed.
const PASS_SHADE_FULL_DB: f64 = 24.0;

/// How dark that darkest ever gets.
///
/// Short of opaque, deliberately. What is under the shading is the spectrum in
/// the very region a pass filter exists to let you inspect: whether there is
/// anything down there still worth cutting, and how much of it the filter is
/// actually taking. Ink that answered "what has been removed" by removing it
/// from the picture as well would be hiding the one thing being looked for.
const PASS_SHADE_MAX: f64 = 0.5;

/// The shading over what an enabled pass filter has taken out.
///
/// A highpass passes what is high, so what it removes is *below* its corner and
/// the shading is against the left edge of the plot; a lowpass is the mirror of
/// it against the right. Only the ends of the plot are ever shaded, never the
/// middle: this says what is no longer there, where the fill under the curve
/// says what is being done to what remains.
///
/// The opacity follows the filter's own attenuation rather than being a block
/// bounded at the corner. A corner is the -3 dB point, not a wall (a 12 dB per
/// octave highpass at 80 Hz still passes most of what sits at 60), and a hard
/// edge there would be claiming the filter removed something it did not. Fading
/// it along the rolloff also makes the slope visible: a steeper filter darkens
/// sooner, which is the difference between the two settings.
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
            eq::stages(plugin.at(slope_of)),
            &mut window,
        );

        // The stopband, from the corner out to the edge of the plot the filter
        // faces. Sampled in plot units so the gradient's offsets and the
        // frequencies they stand for are the same points.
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

            // Cascaded sections multiply, so their decibels add. Attenuation is
            // a loss, so it reads as a positive depth here.
            let depth = -sections
                .iter()
                .map(|c| c.magnitude_db(freq as f32, rate) as f64)
                .sum::<f64>();

            // The fade still follows the rolloff; only its ceiling is lower, so
            // a steeper filter still darkens sooner and further than a shallow
            // one; it just never darkens all the way.
            let opacity = (depth / PASS_SHADE_FULL_DB).clamp(0.0, 1.0) * PASS_SHADE_MAX;

            html! {
                <stop
                    offset={format!("{along:.4}")}
                    stop-opacity={format!("{opacity:.3}")}
                />
            }
        });

        // Keyed on the plugin so two equalizers overlaid on one plot cannot
        // reach for each other's gradient.
        let id = match pass {
            Pass::High => format!("eq-stopband-hp-{}", plugin.id),
            Pass::Low => format!("eq-stopband-lp-{}", plugin.id),
        };

        shades.push(html! {
            <>
                <defs>
                    <linearGradient
                        class="plugin-eq-stopband-fade"
                        id={id.clone()}
                        gradientUnits="userSpaceOnUse"
                        x1={format!("{from:.1}")}
                        x2={format!("{to:.1}")}
                    >
                        { for stops }
                    </linearGradient>
                </defs>
                <rect
                    class="plugin-eq-stopband"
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
    // The fill wants unity to be a line *inside* the plot, with room either side
    // of it: that is what makes an area above it read as a boost and one below
    // it as a cut. The analyzer's top is full scale and its unity is that same
    // top edge, so there is no above: every equalizer would fill downwards from
    // the ceiling and several channels overlaid would silt the spectrum up.
    // There the curve is left as a line, which is what it has always been.
    let filled = props.view.ceiling_db > 0.0;

    let curves = props.plugins.iter().map(|plugin| {
        let samples = eq_samples(plugin, props.rate, &props.view);

        let area = filled.then(|| {
            html! {
                <path
                    class="plugin-curve-area"
                    d={eq_area(&samples, &props.view)}
                    style={format!("fill: {}", props.color)}
                />
            }
        });

        html! {
            <>
                // Under the curve it belongs to, and under the fill: it is the
                // ground the response is read against, not a mark on it. Drawn
                // whatever the plot is, unlike the fill: what a filter has taken
                // out is a fact about frequency, and holds on axes with no room
                // above unity just as well.
                { pass_shading(plugin, props.rate, &props.view) }
                { area }
                <polyline
                    class="plugin-curve"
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
    /// The audio on its way past, in dBFS: what arrives and what leaves.
    pub(crate) input_db: f32,
    pub(crate) output_db: f32,
    /// The level the detector reached, which is the key when one is routed.
    ///
    /// Where the plugin sits along its curve, and so where the operating point
    /// is plotted, never the audio, which under a sidechain is a different
    /// signal entirely and would put the dot somewhere the curve does not go.
    pub(crate) detector_db: f32,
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

    // Unclamped, for the reason `Viewport::curve_y_of` is: makeup lifts the top
    // of the curve past 0 dBFS and a threshold can be set below the bottom of
    // the square, and pinning either one to an edge draws a processor that
    // stops applying makeup at exactly full scale, or a threshold sitting on
    // the left edge that is not where it was set. The line leaves the square
    // and the SVG viewport clips it.
    let fraction = |db: f64| (db - SQ_MIN_DB) / (SQ_MAX_DB - SQ_MIN_DB);
    let x_of = |db: f64| bounded(fraction(db) * SQ, SQ);
    let y_of = |db: f64| bounded((1.0 - fraction(db)) * SQ, SQ);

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
        // Only a dynamics plugin has a static gain curve to draw. Naming the
        // rest is what keeps a new kind from being drawn silently, and wrongly,
        // with the parameter indices of whichever one this arm fell through to.
        PluginKind::Eq
        | PluginKind::Reverb
        | PluginKind::Generator
        | PluginKind::Limiter
        | PluginKind::Align
        | PluginKind::Delay => return html! {},
        PluginKind::Expander => {
            let (threshold, ratio, knee, range) = (
                plugin.at(exp::THRESHOLD),
                exp::ratio_of(plugin.at(exp::RATIO), plugin.at(exp::GATE) >= 0.5),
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

    // The operating point only means anything while the plugin is engaged and
    // the *detector* is hearing something: a keyed plugin sitting on a silent
    // key is at rest however loud the audio through it happens to be.
    let live = plugin.enabled && props.detector_db > SQ_MIN_DB as f32;

    // Where the curve puts the level the detector arrived at, which is the one
    // point on the curve that is actually being used.
    let curve_out = apply_makeup(props.detector_db + props.reduction_db, makeup);

    let point = live.then(|| {
        let x = x_of(props.detector_db as f64);
        let y = y_of(curve_out as f64);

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

            // **One run of meters, packed against the plot they are read with.**
            // It was two groups a `$padding-xl` apart, on the argument that the
            // reduction says what the plugin is *doing* and the levels say what
            // is passing through it — which is true, and is now said by the
            // reduction's own wider bar rather than by a gutter wide enough to
            // put the levels at the far side of the panel. What a meter is read
            // against is the curve beside it, and every one of these was further
            // from that curve than it needed to be.
            <div class="transfer-readout">
                // Gain reduction first and nearest the plot: it is read together
                // with the curve, as how far down that curve the signal is being
                // taken.
                <DynamicsLevel
                    label="gain"
                    value_db={props.reduction_db}
                    fraction={reduction_fraction(props.reduction_db)}
                    reverse=true
                    active={live}
                    prominent=true
                />

                // What the detector is hearing, and only while that is
                // something other than the audio. Unkeyed it would be a second
                // copy of `in` sitting beside it, and a meter that only ever
                // agrees with its neighbour teaches you to stop reading both.
                //
                // First of the levels, and so nearest the reduction it explains:
                // when a key is routed, the key is what the reduction is
                // answering to, and `in` is a signal that had no say in it.
                if plugin.sidechain.is_keyed() {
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
                // The audio measured on its way out, makeup and all. Derived
                // from the curve it would be a figure about the detector, which
                // under a sidechain describes no signal that leaves anything.
                <DynamicsLevel
                    label="out"
                    value_db={props.output_db}
                    fraction={level_fraction(props.output_db)}
                    active={live}
                />

                // The unit, once, for the run of readings under the bars; see
                // `fmt_db`. In the value row rather than over the labels,
                // because it is about the figures and not about the meters.
                <span class="transfer-readout-unit">{UNIT}</span>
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
    /// The one reading the plugin exists to produce, drawn wide and up against
    /// the plot. Only gain reduction is ever this.
    #[prop_or_default]
    prominent: bool,
}

/// A dynamics readout using the same segmented indicator as the channel meters.
///
/// Drawn directly rather than through [`crate::components::Meter`]: this shows a
/// plugin's own operating point, which is already smoothed by the detector that
/// produced it, and adding meter ballistics on top would show neither.
#[function_component(DynamicsLevel)]
fn dynamics_level(props: &DynamicsLevelProps) -> Html {
    let class = classes!(
        "meter",
        "transfer-level",
        props.reverse.then_some("reverse"),
        props.prominent.then_some("transfer-level-prominent"),
    );
    // No `transfer-gain` beside it any more: that named the reduction's own
    // *column*, which it had while it stood outside the run of levels. It is in
    // the run now and the group is `display: contents`, so what tells it from
    // the levels is the width of its bar and nothing about the box.
    let group = classes!("transfer-level-group");
    let cover = 100.0 - props.fraction.clamp(0.0, 1.0) * 100.0;

    // Built once per setting and cloned after, which is what a `Meter` holds a
    // field for; see [`meter_stops`]. This is the third copy of one string in
    // the application and is meant to be: the alternative is a cache outliving
    // every meter that reads it, to save two allocations.
    //
    // The headroom is asked of the context rather than passed in, because this
    // is a `.meter` written out by hand rather than a `Meter` — it has no core
    // holding the settings, and a prop would make every caller of a *plugin's*
    // readout know about a meter setting to get the bands right.
    let meters = use_context::<MeterConfig>().unwrap_or_default();
    let stops = use_memo(meters, |meters| {
        meter_stops(meters.headroom, meters.silence)
    });

    // None of these carries its unit; the run says it once at the end of the
    // figures. See `fmt_db`, which is where that is argued.
    let value = if props.active {
        fmt_db(props.value_db)
    } else {
        "-".to_owned()
    };

    html! {
        <div class={group}>
            <span class="transfer-readout-label">{props.label}</span>

            // The band stops go on explicitly: this is `.meter`'s markup
            // written out rather than a `Meter`, so nothing else here carries
            // the two percentages the ladder is cut at.
            //
            // **Except on the reduction, which has no bands.** It is drawn in
            // one colour (`.transfer-level-prominent`), so the two percentages
            // would be a setting handed to a ladder that does not read it — and
            // a reader finding them on the element would reasonably conclude
            // they meant something here.
            <section {class} style={(!props.prominent).then(|| (*stops).clone())}>
                <section class="meter-cover" style={format!("height: {cover}%")} />
            </section>

            <span class="transfer-readout-value">{value}</span>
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
///
/// **No unit, because none of them carries one.** Every reading in this run is
/// decibels and they are read as a group, so the unit said four times is three
/// characters of column reserved four times over — and the column is what pushed
/// the bars apart, since a bar is thin and `-77.6 dB` is six times its width.
///
/// It used to be stated on every one of them, on the argument that a number with
/// no unit *beside numbers that have one* reads as a different kind of quantity.
/// That is true and is why they all lose it together: what the argument objects
/// to is one reading being spelled differently from its neighbours, not the unit
/// being left out. The run says it once instead ([`UNIT`]), where a run of
/// meters says everything else about itself.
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
///
/// An equalizer's own visualization is its editor (see
/// [`crate::components::eq`]) because its curve is a thing to be dragged rather
/// than only read.
pub(crate) fn transfer(plugin: &Plugin, levels: api::PluginLevels) -> Html {
    html! {
        <TransferCurve
            plugin={plugin.clone()}
            input_db={levels.input}
            output_db={levels.output}
            detector_db={levels.detector}
            reduction_db={levels.reduction}
        />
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

        // A boost past the ceiling is above the plot, a cut past the floor is
        // below it, and neither is pinned to an edge the way `y_of` pins them.
        assert!(view.curve_y_of(36.0) < 0.0);
        assert!(view.curve_y_of(-36.0) > view.height);
        assert_eq!(view.y_of(36.0), 0.0);
        assert_eq!(view.y_of(-36.0), view.height);

        // Whatever the level, the result can be written into a path.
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
}
