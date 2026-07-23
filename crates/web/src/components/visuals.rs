use api::{BusId, Link, PortId, SampleTarget};
use yew::prelude::*;

use crate::{GlobalSamples, gain};

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct LineLevelsProps {
    pub(crate) target: SampleTarget,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(LineLevels)]
pub(crate) fn line_levels(props: &LineLevelsProps) -> Html {
    let samples = use_context::<GlobalSamples>().expect("missing global samples");

    let samples = samples.samples().borrow();

    let sample = samples.get(props.target);
    let value = gain::from_gain(sample, &gain::SLIDER_STEPS) as f32 / 10.0;

    html! {
        <section class="line-levels">
            <section class="line-levels-cover" style={format!("left: {value}%; right: 0px;")}></section>
        </section>
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SampleSource {
    #[default]
    None,
    Port(PortId),
    Bus(BusId, Link),
}

impl SampleSource {
    /// The metering/spectrum target this source refers to, if any.
    #[inline]
    fn target(self) -> Option<SampleTarget> {
        match self {
            SampleSource::None => None,
            SampleSource::Port(id) => Some(SampleTarget::Port { id }),
            SampleSource::Bus(id, link) => Some(SampleTarget::BusLink { id, link }),
        }
    }
}

/// Number of log-frequency bars drawn in the spectrum display.
const SPECTRUM_BARS: usize = 24;

/// Dynamic range of the spectrum display, in dB below full scale. A bin at or
/// below `-SPECTRUM_FLOOR_DB` renders as an empty bar; full scale renders full.
const SPECTRUM_FLOOR_DB: f32 = 72.0;

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct SpectrumProps {
    pub(crate) sample_source: SampleSource,
    #[prop_or_default]
    pub(crate) class: Classes,
}

/// A compact spectrum analyzer: the target's FFT magnitudes grouped into a few
/// log-frequency bars and drawn on a dB scale, in the style of a mixer channel
/// analyzer. Reads the latest magnitudes published by the audio engine.
#[function_component(Spectrum)]
pub(crate) fn spectrum(props: &SpectrumProps) -> Html {
    let samples = use_context::<GlobalSamples>().expect("missing global samples");

    let heights = {
        let borrow = samples.samples().borrow();
        let bins = props
            .sample_source
            .target()
            .and_then(|t| borrow.spectrum(t));
        bins.map(spectrum_bars).unwrap_or_default()
    };

    let mut class = props.class.clone();
    class.push("spectrum");

    html! {
        <div {class}>
            {for heights.iter().map(|h| html! {
                <div class="spectrum-bar">
                    <div class="spectrum-bar-fill" style={format!("height: {h}%")} />
                </div>
            })}
        </div>
    }
}

/// Group raw magnitude bins into [`SPECTRUM_BARS`] log-frequency bars, each
/// expressed as a 0–100% height on a dB scale.
fn spectrum_bars(bins: &[f32]) -> Vec<f32> {
    let mut heights = vec![0.0f32; SPECTRUM_BARS];

    let n = bins.len();

    // Need at least DC plus a couple of bins to form a range; otherwise leave
    // the bars empty.
    if n < 3 {
        return heights;
    }

    // Skip the DC bin and spread the remaining bins logarithmically across the
    // bars, which matches how frequency is perceived.
    let log_min = 1.0f32.ln();
    let log_max = ((n - 1) as f32).ln();

    for (i, h) in heights.iter_mut().enumerate() {
        let lo_t = i as f32 / SPECTRUM_BARS as f32;
        let hi_t = (i + 1) as f32 / SPECTRUM_BARS as f32;

        let lo = (log_min + (log_max - log_min) * lo_t).exp().floor() as usize;
        let hi = (log_min + (log_max - log_min) * hi_t).exp().ceil() as usize;

        let lo = lo.max(1);
        let hi = hi.clamp(lo + 1, n);

        let mag = bins[lo..hi].iter().copied().fold(0.0f32, f32::max);

        // Convert to dBFS and normalize onto the display's floor..0 range.
        let db = 20.0 * mag.max(1e-6).log10();
        *h = ((db + SPECTRUM_FLOOR_DB) / SPECTRUM_FLOOR_DB).clamp(0.0, 1.0) * 100.0;
    }

    heights
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct LevelsProps {
    pub(crate) sample_source: SampleSource,
    #[prop_or_default]
    pub(crate) class: Classes,
}

#[function_component(Levels)]
pub(crate) fn levels(props: &LevelsProps) -> Html {
    let samples = use_context::<GlobalSamples>().expect("missing global samples");

    let sample = match props.sample_source {
        SampleSource::None => 0.0,
        SampleSource::Port(id) => samples
            .samples()
            .borrow()
            .get(SampleTarget::Port { id: id }),
        SampleSource::Bus(id, link) => samples
            .samples()
            .borrow()
            .get(SampleTarget::BusLink { id, link }),
    };

    let mut gain = 100f32 - gain::from_gain(sample, &gain::SLIDER_STEPS) as f32 / 10.0;

    if gain < 0.0 {
        gain = 0.0;
    }

    let mut class = props.class.clone();
    class.push("levels");

    html! {
        <div {class}>
            <div class="levels-cover" style={format!("height: {gain}%")}></div>
        </div>
    }
}
