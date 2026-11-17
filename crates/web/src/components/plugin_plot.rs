//! What an effect does, drawn from its settings with the formulas it runs on.
//!
//! Every figure here is static: it is worked out from the plugin's parameters
//! alone, through the same `dsp` functions the audio thread uses, so it asks
//! the desk for nothing and costs nothing between edits.

use std::fmt::Write;

use api::PluginKind;
use dsp::descriptor::{MAX_HZ, MIN_HZ};
use dsp::transients::{Times, Transients};
use dsp::{
    align, amplifier, chorus, delay, generator, phaser, position, reverb, saturation, stereo_width,
    synth, transient,
};
use yew::prelude::*;

use crate::class;
use crate::state::Plugin;

/// The wide plot's size in viewBox units: a time or frequency across, a level
/// up.
const W: f64 = 400.0;
const H: f64 = 150.0;

/// The square plot's side, matching the dynamics transfer curve beside it.
const SQ: f64 = 260.0;

/// The quietest level an impulse plot reaches down to.
const FLOOR_DB: f64 = -60.0;

/// How many repeats of an echo are drawn at most, however long it rings.
const MAX_TAPS: u32 = 64;

/// How finely a curve is sampled across a plot.
const POINTS: usize = 240;

/// The rate the transient shaper's detector is run at to draw its response.
/// Its followers are time constants, so any rate draws the same curve.
const TRANSIENT_RATE: f32 = 8_000.0;

/// The levels a transient response is drawn between, in dB about the hit.
const TRANSIENT_TOP_DB: f64 = 24.0;
const TRANSIENT_BOTTOM_DB: f64 = -48.0;

/// The level a noise spectrum is drawn about, either way.
const NOISE_SPAN_DB: f64 = 24.0;

/// How a figure is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Frame {
    /// A level against a level, the same square as a transfer curve.
    Square,
    /// Something along a time or a frequency.
    Wide,
}

/// One thing drawn on a plot.
#[derive(Debug, Clone, PartialEq)]
enum Mark {
    /// A plain reference line.
    Rule(Line),
    /// A dashed reference: unity, a centre, a moment.
    Guide(Line),
    /// The plugin itself.
    Curve(Vec<(f64, f64)>),
    /// The plugin again, for its other side.
    Second(Vec<(f64, f64)>),
    /// What a curve leaves under it, closed down to the bottom edge.
    Area(Vec<(f64, f64)>),
    /// The input a curve is drawn against.
    Reference(Vec<(f64, f64)>),
    /// A single arrival, up from the bottom edge.
    Stem { x: f64, y: f64 },
    /// An arrival of the untouched signal.
    DryStem { x: f64, y: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Line {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl Line {
    fn across(y: f64, width: f64) -> Self {
        Self {
            x1: 0.0,
            y1: y,
            x2: width,
            y2: y,
        }
    }

    fn down(x: f64, height: f64) -> Self {
        Self {
            x1: x,
            y1: 0.0,
            x2: x,
            y2: height,
        }
    }
}

/// Everything one plot draws.
#[derive(Debug, Clone, PartialEq)]
struct Figure {
    frame: Frame,
    marks: Vec<Mark>,
    /// What the two ends of the horizontal axis stand for, where they stand
    /// for something worth reading.
    axis: Option<(String, String)>,
}

/// **The visualization an effect has beside its controls**, or nothing for a
/// kind that draws its own or has no picture that would mean anything.
pub(crate) fn plot(plugin: &Plugin) -> Option<Html> {
    draws(plugin.kind).then(|| html! { <StaticPlot plugin={plugin.clone()} /> })
}

/// Whether a kind has a figure here.
fn draws(kind: PluginKind) -> bool {
    !matches!(
        kind,
        PluginKind::Eq
            | PluginKind::Compressor
            | PluginKind::Expander
            | PluginKind::DeEsser
            | PluginKind::Limiter
            | PluginKind::Voice
            | PluginKind::Pitch
    )
}

#[derive(Properties, PartialEq)]
struct StaticPlotProps {
    plugin: Plugin,
}

#[function_component(StaticPlot)]
fn static_plot(props: &StaticPlotProps) -> Html {
    let Some(figure) = figure(&props.plugin) else {
        return Html::default();
    };

    let (svg_class, width, height) = match figure.frame {
        Frame::Square => (class::TRANSFER_PLOT, SQ, SQ),
        Frame::Wide => (class::PLUGIN_PLOT, W, H),
    };

    let marks = figure.marks.iter().map(|mark| draw(mark, height));

    let axis = figure.axis.map(|(start, end)| {
        html! {
            <div class={class::PLUGIN_PLOT_AXIS}>
                <span>{start}</span>
                <span>{end}</span>
            </div>
        }
    });

    let class = classes!(
        class::PLUGIN_PLOT_FRAME,
        (!props.plugin.enabled).then_some(class::PLUGIN_PLOT_BYPASSED),
    );

    html! {
        <div {class} data-test="plugin-plot" data-kind={props.plugin.kind.short()}>
            <svg class={svg_class} viewBox={format!("0 0 {width} {height}")}>
                { for marks }
            </svg>
            { axis }
        </div>
    }
}

fn draw(mark: &Mark, height: f64) -> Html {
    match mark {
        Mark::Rule(at) => html! {
            <line
                class={class::PLOT_RULE}
                x1={fmt(at.x1)} y1={fmt(at.y1)}
                x2={fmt(at.x2)} y2={fmt(at.y2)}
            />
        },
        Mark::Guide(at) => html! {
            <line
                class={class::PLOT_GUIDE}
                x1={fmt(at.x1)} y1={fmt(at.y1)}
                x2={fmt(at.x2)} y2={fmt(at.y2)}
            />
        },
        Mark::Curve(points) => html! {
            <polyline class={class::PLUGIN_CURVE} points={points_of(points)} />
        },
        Mark::Second(points) => html! {
            <polyline class={classes!(class::PLUGIN_CURVE, class::PLOT_SECOND)} points={points_of(points)} />
        },
        Mark::Reference(points) => html! {
            <polyline class={class::PLOT_REFERENCE} points={points_of(points)} />
        },
        Mark::Area(points) => html! {
            <path class={class::PLOT_AREA} d={area_of(points, height)} />
        },
        Mark::Stem { x, y } => html! {
            <line class={class::PLOT_STEM} x1={fmt(*x)} y1={fmt(height)} x2={fmt(*x)} y2={fmt(*y)} />
        },
        Mark::DryStem { x, y } => html! {
            <line class={class::PLOT_STEM_DRY} x1={fmt(*x)} y1={fmt(height)} x2={fmt(*x)} y2={fmt(*y)} />
        },
    }
}

fn fmt(value: f64) -> String {
    format!("{value:.1}")
}

fn points_of(points: &[(f64, f64)]) -> String {
    let mut out = String::with_capacity(points.len() * 12);

    for (x, y) in points {
        _ = write!(out, "{x:.1},{y:.1} ");
    }

    out
}

fn area_of(points: &[(f64, f64)], height: f64) -> String {
    let (Some((first, _)), Some((last, _))) = (points.first(), points.last()) else {
        return String::new();
    };

    let mut out = String::with_capacity(points.len() * 12 + 32);
    _ = write!(out, "M{first:.1},{height:.1} ");

    for (x, y) in points {
        _ = write!(out, "L{x:.1},{y:.1} ");
    }

    _ = write!(out, "L{last:.1},{height:.1} Z");
    out
}

/// A value held to something a path can be written with, allowed a plot's
/// height past either edge so a steep curve still reads as steep.
fn bounded(value: f64, size: f64) -> f64 {
    if value.is_nan() {
        return size * 2.0;
    }

    value.clamp(-size, size * 2.0)
}

/// A span of time as the axis reads it.
fn duration(ms: f64) -> String {
    if ms < 10.0 {
        format!("{ms:.1} ms")
    } else if ms < 1000.0 {
        format!("{ms:.0} ms")
    } else {
        format!("{:.1} s", ms / 1000.0)
    }
}

/// The figure a plugin draws, or nothing.
fn figure(plugin: &Plugin) -> Option<Figure> {
    match plugin.kind {
        PluginKind::Saturation => Some(shape(|x| saturated(plugin, x))),
        PluginKind::Amplifier => {
            let gain = f64::from(dsp::from_db(plugin.at(amplifier::GAIN)));
            Some(shape(move |x| gain * x))
        }
        PluginKind::StereoWidth => Some(image(plugin)),
        PluginKind::Position => Some(placement(plugin)),
        PluginKind::Delay => Some(echoes(plugin)),
        PluginKind::Reverb => Some(tail(plugin)),
        PluginKind::Align => Some(offset(plugin)),
        PluginKind::Chorus => Some(chorus_sweep(plugin)),
        PluginKind::Phaser => Some(phaser_sweep(plugin)),
        PluginKind::Synth => Some(envelope(plugin)),
        PluginKind::Generator => Some(waveform(plugin)),
        PluginKind::Transient => Some(transient_response(plugin)),
        PluginKind::Eq
        | PluginKind::Compressor
        | PluginKind::Expander
        | PluginKind::DeEsser
        | PluginKind::Limiter
        | PluginKind::Voice
        | PluginKind::Pitch => None,
    }
}

/// A position on the square's axes, from -1 at one edge to 1 at the other.
fn square_x(value: f64) -> f64 {
    bounded((value + 1.0) * 0.5 * SQ, SQ)
}

fn square_y(value: f64) -> f64 {
    bounded((1.0 - (value + 1.0) * 0.5) * SQ, SQ)
}

/// The square's unity line, under whatever is drawn on it, as the transfer
/// curve draws its own.
fn square_guides() -> Vec<Mark> {
    vec![Mark::Rule(Line {
        x1: 0.0,
        y1: SQ,
        x2: SQ,
        y2: 0.0,
    })]
}

/// **A sample in against a sample out**, across full scale either way: what a
/// waveshaper bends a signal through.
fn shape(curve: impl Fn(f64) -> f64) -> Figure {
    let points = (0..=POINTS)
        .map(|i| {
            let x = -1.0 + 2.0 * i as f64 / POINTS as f64;
            (square_x(x), square_y(curve(x)))
        })
        .collect();

    let mut marks = square_guides();
    marks.push(Mark::Curve(points));

    Figure {
        frame: Frame::Square,
        marks,
        axis: None,
    }
}

/// One sample through the saturator as it stands: driven into its curve,
/// trimmed, and mixed back with what came in. Its tone tilts the spectrum
/// rather than bending the sample, so it takes no part.
fn saturated(plugin: &Plugin, x: f64) -> f64 {
    let curve =
        (plugin.count_at(saturation::CURVE).max(0) as usize).min(saturation::CURVES.len() - 1);

    let drive = dsp::from_db(plugin.at(saturation::DRIVE));
    let trim = dsp::from_db(plugin.at(saturation::OUTPUT_GAIN));
    let mix = plugin.at(saturation::MIX) * 0.01;

    let x = x as f32;
    f64::from(mix * trim * saturation::shape(curve, x * drive) + (1.0 - mix) * x)
}

/// **Where a source panned across the image comes out**: a position in
/// against a position out, from hard left to hard right. Nothing wide is the
/// diagonal, mono is flat across the middle, and wider is steeper.
fn image(plugin: &Plugin) -> Figure {
    let (mid_gain, side_gain) = stereo_width::gains(
        plugin.at(stereo_width::WIDTH),
        plugin.at(stereo_width::MID_GAIN),
        plugin.at(stereo_width::SIDE_GAIN),
    );

    let (left_gain, right_gain) = stereo_width::balance(plugin.at(stereo_width::BALANCE) * 0.01);

    let points = (0..=POINTS)
        .map(|i| {
            let position = -1.0 + 2.0 * i as f32 / POINTS as f32;
            let out = placed(position, (mid_gain, side_gain), (left_gain, right_gain));
            (square_x(f64::from(position)), square_y(f64::from(out)))
        })
        .collect();

    let mut marks = square_guides();
    marks.push(Mark::Guide(Line::across(SQ * 0.5, SQ)));
    marks.push(Mark::Curve(points));

    Figure {
        frame: Frame::Square,
        marks,
        axis: None,
    }
}

/// How far out from the head a source's distance is drawn, as a share of the
/// way to the edge: spread so that a metre and the furthest both read.
fn reach(distance: f32) -> f64 {
    let furthest = f64::from(position::MAX_METRES);
    (1.0 + f64::from(distance.max(0.0))).ln() / (1.0 + furthest).ln()
}

/// A ring about a point on the square, `radius` across in viewBox units.
fn ring(x: f64, y: f64, radius: f64) -> Vec<(f64, f64)> {
    (0..=32)
        .map(|i| {
            let angle = std::f64::consts::TAU * f64::from(i) / 32.0;
            (x + radius * angle.cos(), y + radius * angle.sin())
        })
        .collect()
}

/// **Where a positioned source is, seen from above**: the head in the middle
/// facing up, a ring a metre out, and the source with a line to it. Height is
/// shown by drawing the source nearer the head the further up or down it is.
fn placement(plugin: &Plugin) -> Figure {
    let place = position::place(plugin.count_at(position::MODE), |at| plugin.at(at));
    let centre = SQ * 0.5;
    let radius = SQ * 0.45;

    let out = reach(place.distance) * radius;
    let x = centre - f64::from(place.left) * out;
    let y = centre - f64::from(place.forward) * out;

    Figure {
        frame: Frame::Square,
        marks: vec![
            Mark::Guide(Line::across(centre, SQ)),
            Mark::Guide(Line::down(centre, SQ)),
            Mark::Reference(ring(centre, centre, reach(1.0) * radius)),
            Mark::Rule(Line {
                x1: centre,
                y1: centre - 12.0,
                x2: centre,
                y2: centre - 18.0,
            }),
            Mark::Reference(ring(centre, centre, 12.0)),
            Mark::Curve(vec![(centre, centre), (x, y)]),
            Mark::Curve(ring(x, y, 6.0)),
        ],
        axis: None,
    }
}

/// Where a source at `position` between -1, left, and 1, right, stands once
/// through the imager.
fn placed(
    position: f32,
    (mid_gain, side_gain): (f32, f32),
    (left_gain, right_gain): (f32, f32),
) -> f32 {
    let (mid, side) = stereo_width::split((1.0 - position) * 0.5, (1.0 + position) * 0.5);
    let (left, right) = stereo_width::join(mid * mid_gain, side * side_gain);
    let (left, right) = (left * left_gain, right * right_gain);

    let total = left.abs() + right.abs();

    if total <= f32::EPSILON {
        return 0.0;
    }

    (right - left) / total
}

/// How far in from either side a time axis starts and ends, so a stem at
/// the very start is drawn whole rather than half cut off by the edge.
const TIME_INSET: f64 = 3.0;

/// A time along an impulse plot that spans `span` milliseconds.
fn time_x(ms: f64, span: f64) -> f64 {
    let along = ms / span.max(f64::EPSILON);
    bounded(TIME_INSET + along * (W - 2.0 * TIME_INSET), W)
}

/// A level on an impulse plot, full scale at the top.
fn impulse_y(gain: f64) -> f64 {
    let db = f64::from(dsp::to_db(gain as f32));
    bounded(db / FLOOR_DB * H, H).clamp(0.0, H)
}

/// The dry half of a mix, standing at the start, where there is any.
fn dry_stem(mix: f64) -> Option<Mark> {
    let dry = 1.0 - mix;
    (f64::from(dsp::to_db(dry as f32)) > FLOOR_DB).then(|| Mark::DryStem {
        x: TIME_INSET,
        y: impulse_y(dry),
    })
}

/// **An echo's repeats**, each a stem as loud as the loop has left it, until
/// they fall under the floor.
fn echoes(plugin: &Plugin) -> Figure {
    let time = f64::from(plugin.at(delay::TIME)).max(0.0);
    let feedback = plugin.at(delay::FEEDBACK) * 0.01;
    let mix = f64::from(plugin.at(delay::MIX) * 0.01);

    let floor = f64::from(dsp::from_db(FLOOR_DB as f32));

    let taps = (0..MAX_TAPS)
        .map(|repeat| {
            let at = time * f64::from(repeat + 1);
            (at, mix * f64::from(delay::repeat_gain(feedback, repeat)))
        })
        .take_while(|&(_, gain)| gain >= floor)
        .collect::<Vec<_>>();

    let last = taps.last().map_or(time, |&(at, _)| at);
    let span = (last.max(time) * 1.1).max(1.0);

    let mut marks = vec![Mark::Rule(Line::across(H, W))];
    marks.extend(dry_stem(mix));

    marks.extend(taps.into_iter().map(|(at, gain)| Mark::Stem {
        x: time_x(at, span),
        y: impulse_y(gain),
    }));

    Figure {
        frame: Frame::Wide,
        marks,
        axis: Some(("0".to_owned(), duration(span))),
    }
}

/// **A reverb's tail**: silent through the pre-delay, then falling 60 dB over
/// its decay.
fn tail(plugin: &Plugin) -> Figure {
    let predelay = f64::from(plugin.at(reverb::PREDELAY)).max(0.0);
    let decay = plugin.at(reverb::DECAY).max(0.0);
    let mix = plugin.at(reverb::MIX) * 0.01;

    let span = ((predelay + f64::from(decay)) * 1.1).max(1.0);

    let mut points = vec![(time_x(predelay, span), H)];

    points.extend((0..=POINTS).map(|i| {
        let after = (span - predelay) * i as f64 / POINTS as f64;
        let gain = mix * reverb::decay_gain(after as f32 / 1000.0, decay / 1000.0);
        (time_x(predelay + after, span), impulse_y(f64::from(gain)))
    }));

    let mut marks = vec![Mark::Rule(Line::across(H, W))];
    marks.extend(dry_stem(f64::from(mix)));
    marks.push(Mark::Area(points.clone()));
    marks.push(Mark::Curve(points));

    Figure {
        frame: Frame::Wide,
        marks,
        axis: Some(("0".to_owned(), duration(span))),
    }
}

/// The spans an offset is drawn against, so the axis reads as a round number.
const OFFSET_SPANS: [f64; 10] = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0];

/// **Where the signal arrives**, against where it would have without the
/// offset.
fn offset(plugin: &Plugin) -> Figure {
    let delay = f64::from(plugin.at(align::DELAY)).max(0.0);

    let span = OFFSET_SPANS
        .into_iter()
        .find(|&span| span >= delay * 1.2)
        .unwrap_or(f64::from(align::MAX_DELAY_MS) * 1.2);

    Figure {
        frame: Frame::Wide,
        marks: vec![
            Mark::Rule(Line::across(H, W)),
            Mark::Guide(Line::down(time_x(0.0, span), H)),
            Mark::Stem {
                x: time_x(delay, span),
                y: 0.0,
            },
        ],
        axis: Some(("0".to_owned(), duration(span))),
    }
}

/// One cycle of a sweep, `value` read at each point through it.
fn one_cycle(value: impl Fn(f32) -> f64) -> Vec<(f64, f64)> {
    (0..=POINTS)
        .map(|i| {
            let phase = i as f32 / POINTS as f32;
            (W * f64::from(phase), value(phase))
        })
        .collect()
}

/// How long one cycle of a sweep at `hz` takes, as the axis reads it.
fn cycle_axis(hz: f32) -> Option<(String, String)> {
    let ms = 1000.0 / f64::from(hz.max(f32::EPSILON));
    Some(("0".to_owned(), duration(ms)))
}

/// **Where each copy of a chorus reads, over one cycle of its oscillator**:
/// the left side's copies, and the right's set apart by the stereo phase,
/// about the centre delay.
fn chorus_sweep(plugin: &Plugin) -> Figure {
    let delay = plugin.at(chorus::DELAY).max(chorus::MIN_DELAY_MS);
    let depth = plugin.at(chorus::DEPTH) * 0.01;
    let voices = plugin
        .count_at(chorus::VOICES)
        .clamp(1, chorus::MAX_VOICES as i64) as usize;
    let spread = plugin.at(chorus::SPREAD) * 0.01;
    let phase = plugin.at(chorus::PHASE) / 360.0;

    let y_of = |ms: f32| bounded(H * (1.0 - f64::from(ms / (2.0 * delay))), H);

    let mut marks = vec![Mark::Guide(Line::across(H * 0.5, W))];

    for side in [1, 0] {
        for voice in 0..voices {
            let offset = phase * side as f32 + chorus::voice_offset(voice, spread);
            let points =
                one_cycle(|at| y_of(chorus::swept(delay, depth, dsp::lfo::sine_at(at + offset))));

            marks.push(match side {
                0 => Mark::Curve(points),
                _ => Mark::Second(points),
            });
        }
    }

    Figure {
        frame: Frame::Wide,
        marks,
        axis: cycle_axis(plugin.at(chorus::RATE)),
    }
}

/// A frequency up a plot, on the same octave scale as the analyzer.
fn frequency_y(hz: f32) -> f64 {
    let span = (MAX_HZ / MIN_HZ).ln();
    let at = (hz.max(MIN_HZ) / MIN_HZ).ln() / span;
    bounded(H * (1.0 - f64::from(at)), H)
}

/// **Where a phaser's notches are tuned, over one cycle of its oscillator**,
/// for each side, about the centre.
fn phaser_sweep(plugin: &Plugin) -> Figure {
    let center = plugin.at(phaser::CENTER);
    let depth = plugin.at(phaser::DEPTH) * 0.01;
    let phase = plugin.at(phaser::PHASE) / 360.0;

    let mut marks = vec![Mark::Guide(Line::across(frequency_y(center), W))];

    for side in [1, 0] {
        let offset = phase * side as f32;
        let points = one_cycle(|at| {
            frequency_y(phaser::swept(center, depth, dsp::lfo::sine_at(at + offset)))
        });

        marks.push(match side {
            0 => Mark::Curve(points),
            _ => Mark::Second(points),
        });
    }

    Figure {
        frame: Frame::Wide,
        marks,
        axis: cycle_axis(plugin.at(phaser::RATE)),
    }
}

/// **One note's envelope**: struck, held a while past its decay, and let go,
/// with the moment it is let go marked.
fn envelope(plugin: &Plugin) -> Figure {
    let attack = plugin.at(synth::ATTACK).max(0.0);
    let decay = plugin.at(synth::DECAY).max(0.0);
    let sustain = plugin.at(synth::SUSTAIN) * 0.01;
    let release = plugin.at(synth::RELEASE).max(0.0);

    let hold = ((attack + decay + release) * 0.3).max(1.0);
    let held = attack + decay + hold;
    let span = held + release.max(1.0);

    let x_of = |ms: f32| time_x(f64::from(ms), f64::from(span));
    let y_of = |level: f32| H - f64::from(level.clamp(0.0, 1.0)) * H * 0.92;

    let mut times = (0..=POINTS)
        .map(|i| span * i as f32 / POINTS as f32)
        .chain([attack, attack + decay, held])
        .collect::<Vec<_>>();

    times.sort_by(f32::total_cmp);

    let points = times
        .into_iter()
        .map(|ms| {
            let level = synth::envelope(attack, decay, sustain, release, held, ms);
            (x_of(ms), y_of(level))
        })
        .collect::<Vec<_>>();

    Figure {
        frame: Frame::Wide,
        marks: vec![
            Mark::Rule(Line::across(H, W)),
            Mark::Guide(Line::down(x_of(held), H)),
            Mark::Area(points.clone()),
            Mark::Curve(points),
        ],
        axis: Some(("0".to_owned(), duration(f64::from(span)))),
    }
}

/// **Two cycles of the tone**, or for noise, how its level falls across the
/// spectrum: flat for white, a steady fall for pink.
fn waveform(plugin: &Plugin) -> Figure {
    let waveform = plugin.count_at(generator::WAVEFORM).max(0) as usize;

    if !generator::is_tonal(waveform) {
        return noise(waveform);
    }

    let points = (0..=POINTS * 2)
        .map(|i| {
            let along = i as f64 / (POINTS * 2) as f64;
            let phase = (along * 2.0).fract() as f32;
            let phase = if i == POINTS * 2 {
                1.0 - f32::EPSILON
            } else {
                phase
            };
            let value = f64::from(generator::shape(waveform, phase));
            (W * along, H * 0.5 - value * H * 0.45)
        })
        .collect();

    let freq = plugin.at(generator::FREQ).max(f32::EPSILON);

    Figure {
        frame: Frame::Wide,
        marks: vec![Mark::Rule(Line::across(H * 0.5, W)), Mark::Curve(points)],
        axis: Some(("0".to_owned(), duration(2000.0 / f64::from(freq)))),
    }
}

/// How many decibels an octave pink noise falls by.
const PINK_DB_PER_OCTAVE: f64 = -3.0;

/// The frequency a noise spectrum is drawn level at.
const NOISE_PIVOT_HZ: f64 = 1000.0;

fn noise(waveform: usize) -> Figure {
    let slope = match waveform {
        generator::PINK => PINK_DB_PER_OCTAVE,
        _ => 0.0,
    };

    let span = f64::from(MAX_HZ / MIN_HZ).ln();

    let points = (0..=POINTS)
        .map(|i| {
            let along = i as f64 / POINTS as f64;
            let hz = f64::from(MIN_HZ) * (along * span).exp();
            let db = slope * (hz / NOISE_PIVOT_HZ).log2();
            (W * along, bounded(H * 0.5 * (1.0 - db / NOISE_SPAN_DB), H))
        })
        .collect();

    Figure {
        frame: Frame::Wide,
        marks: vec![Mark::Rule(Line::across(H * 0.5, W)), Mark::Curve(points)],
        axis: Some(("20 Hz".to_owned(), "20 kHz".to_owned())),
    }
}

/// **A hit, and what the shaper makes of it**: a sound that starts at once
/// and dies away, drawn as it comes in and as it goes out, the detector run
/// over it exactly as the audio thread runs it.
fn transient_response(plugin: &Plugin) -> Figure {
    let speed = plugin.at(transient::SPEED);
    let attack = plugin.at(transient::ATTACK) * 0.01;
    let sustain = plugin.at(transient::SUSTAIN) * 0.01;
    let trim = dsp::from_db(plugin.at(transient::OUTPUT_GAIN));
    let mix = plugin.at(transient::MIX) * 0.01;

    let span = (speed * 12.0).clamp(150.0, 1000.0);
    let onset = span * 0.1;
    let fall = span * 0.2;

    let times = Times::new(speed, TRANSIENT_RATE);
    let mut detector = Transients::default();

    let frames = (span * TRANSIENT_RATE / 1000.0) as usize;
    let every = (frames / POINTS).max(1);

    let y_of = |gain: f32| {
        let db = f64::from(dsp::to_db(gain));
        let at = (TRANSIENT_TOP_DB - db) / (TRANSIENT_TOP_DB - TRANSIENT_BOTTOM_DB);
        bounded(at * H, H).clamp(0.0, H)
    };

    let mut input = Vec::with_capacity(POINTS + 2);
    let mut output = Vec::with_capacity(POINTS + 2);

    for frame in 0..frames {
        let ms = frame as f32 * 1000.0 / TRANSIENT_RATE;

        let level = if ms < onset {
            0.0
        } else {
            (-(ms - onset) / fall).exp()
        };

        let (starting, dying) = detector.process(level, &times);
        let change = transient::gain_db(starting, dying, attack, sustain);
        let out = level * (mix * dsp::from_db(change) * trim + (1.0 - mix));

        if frame % every == 0 {
            let x = time_x(f64::from(ms), f64::from(span));
            input.push((x, y_of(level)));
            output.push((x, y_of(out)));
        }
    }

    Figure {
        frame: Frame::Wide,
        marks: vec![
            Mark::Guide(Line::across(y_of(1.0), W)),
            Mark::Reference(input),
            Mark::Curve(output),
        ],
        axis: Some(("0".to_owned(), duration(f64::from(span)))),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{Insertion, PluginId, PluginKind};
    use dsp::{
        chorus, delay, generator, position, reverb, saturation, stereo_width, synth, transient,
    };

    use super::{
        FLOOR_DB, Figure, H, Mark, SQ, W, draws, figure, impulse_y, placed, saturated, square_y,
        time_x,
    };
    use crate::state::Plugin;

    fn plugin(kind: PluginKind, values: &[(usize, f32)]) -> Plugin {
        let mut plugin = Plugin {
            id: PluginId::new(1),
            kind,
            name: String::new(),
            insertion: Insertion::PreFader,
            order: 0,
            enabled: true,
            width: api::PluginWidth::FOLLOW,
            settings: BTreeMap::new(),
            keys: Vec::new(),
            ports: api::ChainPorts::DEFAULT,
            taps: Vec::new(),
        };

        for &(index, value) in values {
            let param = &plugin.params()[index];
            plugin
                .settings
                .insert(param.key.to_owned(), param.encode(value));
        }

        plugin
    }

    fn drawn(plugin: &Plugin) -> Figure {
        figure(plugin).expect("a figure")
    }

    fn curve(figure: &Figure) -> &[(f64, f64)] {
        figure
            .marks
            .iter()
            .find_map(|mark| match mark {
                Mark::Curve(points) => Some(points.as_slice()),
                _ => None,
            })
            .expect("a curve")
    }

    fn stems(figure: &Figure) -> Vec<(f64, f64)> {
        figure
            .marks
            .iter()
            .filter_map(|mark| match mark {
                Mark::Stem { x, y } => Some((*x, *y)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_kind_draws_a_figure_but_those_that_draw_their_own_or_none() {
        for &kind in PluginKind::ALL {
            let drawn = figure(&plugin(kind, &[])).is_some();
            assert_eq!(drawn, draws(kind), "{kind:?}");
        }

        assert!(draws(PluginKind::Delay));
        assert!(!draws(PluginKind::Voice));
    }

    #[test]
    fn a_saturator_bends_loud_samples_and_passes_quiet_ones() {
        let hot = plugin(PluginKind::Saturation, &[(saturation::DRIVE, 24.0)]);

        assert!(saturated(&hot, 0.0).abs() < 1e-6);
        assert!(saturated(&hot, 1.0) <= 1.0 + 1e-6);
        assert!(saturated(&hot, 0.5) > 0.9, "{}", saturated(&hot, 0.5));

        let dry = plugin(
            PluginKind::Saturation,
            &[(saturation::DRIVE, 24.0), (saturation::MIX, 0.0)],
        );

        assert!((saturated(&dry, 0.5) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn an_amplifier_is_a_straight_line_as_steep_as_its_gain() {
        let up = drawn(&plugin(PluginKind::Amplifier, &[(0, 6.0206)]));
        let points = curve(&up);

        let (_, at_half) = points[points.len() * 3 / 4];
        assert!((at_half - square_y(1.0)).abs() < 1.0, "{at_half}");
    }

    #[test]
    fn an_image_left_alone_is_the_diagonal_and_mono_is_flat() {
        let unity = (1.0, 1.0);

        for position in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
            let gains = stereo_width::gains(100.0, 0.0, 0.0);
            assert!((placed(position, gains, unity) - position).abs() < 1e-6);

            let gains = stereo_width::gains(0.0, 0.0, 0.0);
            assert!(placed(position, gains, unity).abs() < 1e-6);
        }

        let wide = stereo_width::gains(200.0, 0.0, 0.0);
        assert!(placed(0.25, wide, unity) > 0.25);

        let figure = drawn(&plugin(
            PluginKind::StereoWidth,
            &[(stereo_width::WIDTH, 0.0)],
        ));
        assert!(
            curve(&figure)
                .iter()
                .all(|&(_, y)| (y - SQ * 0.5).abs() < 0.01)
        );
    }

    /// **A source is drawn where it is from above**: a metre ahead straight
    /// up from the head, and one to the left out to the left.
    #[test]
    fn a_positioned_source_is_drawn_where_it_is() {
        let tip = |figure: &Figure| {
            figure
                .marks
                .iter()
                .find_map(|mark| match mark {
                    Mark::Curve(points) if points.len() == 2 => Some(points[1]),
                    _ => None,
                })
                .unwrap()
        };

        let (x, y) = tip(&drawn(&plugin(PluginKind::Position, &[])));
        assert!((x - SQ * 0.5).abs() < 1e-6 && y < SQ * 0.5, "{x} {y}");

        let left = plugin(
            PluginKind::Position,
            &[(position::FORWARD, 0.0), (position::LEFT, 3.0)],
        );
        let (x, y) = tip(&drawn(&left));
        assert!(x < SQ * 0.5 && (y - SQ * 0.5).abs() < 1e-6, "{x} {y}");
    }

    #[test]
    fn an_echo_repeats_until_its_feedback_has_taken_it_under_the_floor() {
        let figure = drawn(&plugin(
            PluginKind::Delay,
            &[
                (delay::TIME, 100.0),
                (delay::FEEDBACK, 50.0),
                (delay::MIX, 100.0),
            ],
        ));

        let taps = stems(&figure);

        // A half each pass is 6 dB, so ten passes reach 60 dB.
        assert_eq!(taps.len(), 10, "{taps:?}");
        assert_eq!(taps[0].1, 0.0);
        assert!((taps[1].1 - impulse_y(0.5)).abs() < 1e-6);
        assert!(taps.windows(2).all(|pair| pair[0].0 < pair[1].0));

        let single = drawn(&plugin(PluginKind::Delay, &[(delay::FEEDBACK, 0.0)]));
        assert_eq!(stems(&single).len(), 1);
    }

    #[test]
    fn a_tail_falls_sixty_decibels_over_its_decay() {
        let figure = drawn(&plugin(
            PluginKind::Reverb,
            &[
                (reverb::PREDELAY, 0.0),
                (reverb::DECAY, 1000.0),
                (reverb::MIX, 100.0),
            ],
        ));

        let points = curve(&figure);
        let start = points[1].1;
        let at_decay = points
            .iter()
            .find(|&&(x, _)| x >= time_x(1000.0, 1100.0) - 0.01)
            .map(|&(_, y)| y)
            .expect("a point at the decay");

        assert!(start.abs() < 1e-6);
        assert!((at_decay - H).abs() < 1.0, "{at_decay}");
        let half = impulse_y(f64::from(dsp::from_db(FLOOR_DB as f32 * 0.5)));
        assert!((half - H * 0.5).abs() < 0.01, "{half}");
    }

    #[test]
    fn an_offset_stands_where_it_was_set_on_a_round_span() {
        let figure = drawn(&plugin(PluginKind::Align, &[(0, 8.0)]));
        let taps = stems(&figure);

        assert_eq!(taps.len(), 1);
        assert!((taps[0].0 - time_x(8.0, 10.0)).abs() < 1e-6, "{taps:?}");
        assert!(time_x(0.0, 10.0) > 0.0 && time_x(10.0, 10.0) < W);
        assert_eq!(figure.axis.expect("an axis").1, "10 ms");
    }

    #[test]
    fn a_chorus_draws_a_copy_per_voice_on_each_side_within_its_sweep() {
        let figure = drawn(&plugin(
            PluginKind::Chorus,
            &[
                (chorus::VOICES, 3.0),
                (chorus::DEPTH, 100.0),
                (chorus::RATE, 2.0),
            ],
        ));

        let curves = figure
            .marks
            .iter()
            .filter(|mark| matches!(mark, Mark::Curve(_) | Mark::Second(_)))
            .count();

        assert_eq!(curves, 6);
        assert_eq!(figure.axis.clone().expect("an axis").1, "500 ms");

        for &(_, y) in curve(&figure) {
            assert!((0.0..=H).contains(&y), "{y}");
        }
    }

    #[test]
    fn an_envelope_peaks_at_the_end_of_its_attack_and_ends_silent() {
        let figure = drawn(&plugin(
            PluginKind::Synth,
            &[
                (synth::ATTACK, 100.0),
                (synth::DECAY, 100.0),
                (synth::SUSTAIN, 50.0),
                (synth::RELEASE, 100.0),
            ],
        ));

        let points = curve(&figure);
        let top = points.iter().map(|&(_, y)| y).fold(f64::INFINITY, f64::min);

        assert!((top - H * 0.08).abs() < 1e-6, "{top}");
        assert_eq!(points.first().map(|p| p.1), Some(H));
        assert_eq!(points.last().map(|p| p.1), Some(H));
    }

    #[test]
    fn a_tone_draws_two_cycles_and_noise_its_spectrum() {
        let sine = drawn(&plugin(PluginKind::Generator, &[(generator::FREQ, 1000.0)]));
        assert_eq!(sine.axis.clone().expect("an axis").1, "2.0 ms");

        let pink = drawn(&plugin(
            PluginKind::Generator,
            &[(generator::WAVEFORM, generator::PINK as f32)],
        ));
        let points = curve(&pink);
        let (first, last) = (points[0].1, points[points.len() - 1].1);
        assert!(
            first < last,
            "pink should fall from the bottom up the spectrum"
        );

        let white = drawn(&plugin(
            PluginKind::Generator,
            &[(generator::WAVEFORM, generator::WHITE as f32)],
        ));
        assert!(
            curve(&white)
                .iter()
                .all(|&(_, y)| (y - H * 0.5).abs() < 1e-6)
        );
    }

    #[test]
    fn a_shaper_lifts_a_hit_where_it_is_told_to_and_leaves_it_alone_at_nothing() {
        let peak = |figure: &Figure| curve(figure).iter().map(|&(_, y)| y).fold(H, f64::min);

        let flat = drawn(&plugin(PluginKind::Transient, &[]));
        let lifted = drawn(&plugin(
            PluginKind::Transient,
            &[(transient::ATTACK, 100.0)],
        ));

        let reference = flat
            .marks
            .iter()
            .find_map(|mark| match mark {
                Mark::Reference(points) => Some(points.clone()),
                _ => None,
            })
            .expect("the input");

        assert_eq!(curve(&flat), reference.as_slice());
        assert!(
            peak(&lifted) < peak(&flat) - 5.0,
            "{} {}",
            peak(&lifted),
            peak(&flat)
        );
    }
}
