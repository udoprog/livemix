//! Native logarithmic spectrum analysis for mixer channels.
//!
//! A conventional FFT produces equally spaced frequencies and has to reuse
//! low bins when a logarithmic display asks for more resolution than it
//! contains. This analyzer instead runs a configurable fractional-octave
//! filter bank. Every published value is measured by its own band-pass filter
//! (with a DC-blocked 20 Hz low-pass for the first band), so adjacent
//! logarithmic bars never alias the same linear bin.
//!
//! The first band is the odd one out and is worth knowing about when reading
//! it. It is a low-pass rather than a band-pass, because a 0-20 Hz range has no
//! centre frequency to build one around, and that has two consequences. It
//! needs its own DC blocker, since a low-pass passes a constant offset where a
//! band-pass has an exact zero at DC. And its skirt falls at 12 dB/octave,
//! where a narrow band-pass's is effectively far steeper, so it reports some of
//! the bass above it — 80 Hz is only 24 dB down. It is also about 20 Hz wide
//! where the band above it is under 2 Hz wide, so on any broadband signal it
//! collects roughly ten times the energy of its neighbour. That last part is
//! inherent to bucketing everything below hearing together, not a defect: it
//! reads high because it is wide.
//!
//! Filter state lives with each analyzed signal and is advanced only while that
//! target's persistent analyzer is enabled or a rendered view temporarily
//! requests it. Coefficients and state use fixed-capacity arrays, so changing
//! the active band count or processing audio never allocates on the realtime
//! thread.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginValue, SampleTarget};

use crate::plugins::ConfigKey;

/// Fixed storage capacity used by the shared spectrum cells.
pub(crate) const BINS: usize = api::MAX_SPECTRUM_BANDS;

/// How many new samples pass before a fresh set of magnitudes can be published.
/// At 48 kHz this is about 21 ms, comfortably faster than the 30 fps UI stream.
const HOP: usize = 1024;

/// The magnitude at or below which a band is indistinguishable from silence.
/// Matches the floor the UI clamps at before converting to dB (-120 dB).
const SILENCE: f32 = 1e-6;

/// Corner frequency of the DC blocker ahead of the first band, in hertz.
///
/// Well below the 20 Hz the band covers, so genuine content in it passes
/// essentially untouched (about -0.2 dB at 10 Hz), while a constant offset — not
/// audio at any level — is removed outright.
const DC_CORNER_HZ: f32 = 2.0;

/// A one-pole DC blocker: a zero at DC and a pole just inside it.
///
/// Only the first band needs one, and it needs it badly. Every other band is a
/// band-pass with an exact transmission zero at DC; the first is a low-pass, so
/// it passes a constant offset at full amplitude. A capture device with even a
/// small offset would light the 0-20 Hz bucket permanently — and it would never
/// decay, because a constant never does. It would also read about 3 dB high on
/// top of that, since [`BandFilter::magnitude`] converts mean-square to peak
/// assuming a sinusoid, which a DC component is not.
#[derive(Clone, Copy, Default)]
struct DcBlocker {
    /// Pole radius, `exp(-2*pi*corner/rate)`. Zero until configured, which
    /// makes the blocker a plain differencer rather than anything unstable.
    r: f32,
    x1: f32,
    y1: f32,
}

impl DcBlocker {
    #[inline]
    fn new(rate: u32) -> Self {
        let rate = rate.max(1) as f32;

        Self {
            r: (-std::f32::consts::TAU * DC_CORNER_HZ / rate).exp(),
            x1: 0.0,
            y1: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + self.r * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SpectrumConfig {
    pub(crate) rate: u32,
    pub(crate) bands: usize,
}

/// Validate and normalize one analyzer setting at the control-plane boundary.
pub(crate) fn normalize_setting(key: &ConfigKey, value: &PluginValue) -> Option<PluginValue> {
    if !key.matches("bands") {
        return None;
    }

    let bands = value.as_i64()?;
    let bands = usize::try_from(bands)
        .ok()?
        .clamp(api::MIN_SPECTRUM_BANDS, api::MAX_SPECTRUM_BANDS);
    Some(PluginValue::Int(bands as i64))
}

#[derive(Clone, Copy, Default)]
struct Coeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    envelope: f32,
}

impl Coeffs {
    fn for_band(index: usize, bands: usize, rate: u32) -> Self {
        let range = api::spectrum_band(index, bands, rate);
        let rate = rate.max(1) as f32;
        let bandwidth = (range.upper_hz - range.lower_hz).max(0.1);

        if index == 0 {
            let omega = std::f32::consts::TAU * range.upper_hz / rate;
            let (sin, cos) = omega.sin_cos();
            let alpha = sin / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
            let a0 = 1.0 + alpha;

            return Self {
                b0: (1.0 - cos) * 0.5 / a0,
                b1: (1.0 - cos) / a0,
                b2: (1.0 - cos) * 0.5 / a0,
                a1: -2.0 * cos / a0,
                a2: (1.0 - alpha) / a0,
                envelope: envelope_coefficient(bandwidth, rate),
            };
        }

        let center = (range.lower_hz * range.upper_hz).sqrt();
        let q = (center / bandwidth).max(0.1);
        let omega = std::f32::consts::TAU * center / rate;
        let (sin, cos) = omega.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;

        // RBJ constant-peak-gain band pass. A sinusoid at the geometric centre
        // reads at unity after the filter and envelope have settled.
        Self {
            b0: alpha / a0,
            b1: 0.0,
            b2: -alpha / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            envelope: envelope_coefficient(bandwidth, rate),
        }
    }
}

#[inline]
fn envelope_coefficient(bandwidth: f32, rate: f32) -> f32 {
    (1.0 - (-std::f32::consts::TAU * bandwidth / rate).exp()).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Default)]
struct BandFilter {
    coeffs: Coeffs,
    z1: f32,
    z2: f32,
    power: f32,
}

impl BandFilter {
    #[inline]
    fn process(&mut self, sample: f32) {
        // Transposed direct-form II keeps two history values and is well
        // behaved for the high-Q filters at the bottom of the analyzer.
        let output = self.coeffs.b0 * sample + self.z1;
        self.z1 = self.coeffs.b1 * sample - self.coeffs.a1 * output + self.z2;
        self.z2 = self.coeffs.b2 * sample - self.coeffs.a2 * output;

        let square = output * output;
        self.power += self.coeffs.envelope * (square - self.power);
    }

    #[inline]
    fn magnitude(&self) -> f32 {
        // Convert sinusoidal mean-square back to peak amplitude.
        (2.0 * self.power.max(0.0)).sqrt()
    }
}

/// Per-channel fractional-octave analyzer state.
#[derive(Clone)]
pub(crate) struct SpectrumRing {
    filters: Box<[BandFilter; BINS]>,
    /// Removes any constant offset ahead of the first band, which is the only
    /// one that would otherwise pass it. See [`DcBlocker`].
    dc: DcBlocker,
    rate: u32,
    bands: usize,
    since_hop: usize,
}

impl Default for SpectrumRing {
    fn default() -> Self {
        Self {
            filters: Box::new([BandFilter::default(); BINS]),
            dc: DcBlocker::default(),
            rate: 0,
            bands: 0,
            since_hop: 0,
        }
    }
}

impl SpectrumRing {
    fn configure(&mut self, config: SpectrumConfig) {
        let bands = config
            .bands
            .clamp(api::MIN_SPECTRUM_BANDS, api::MAX_SPECTRUM_BANDS);

        if self.rate == config.rate && self.bands == bands {
            return;
        }

        self.rate = config.rate;
        self.bands = bands;
        self.since_hop = 0;
        self.dc = DcBlocker::new(config.rate);

        for (index, filter) in self.filters.iter_mut().enumerate() {
            *filter = if index < bands {
                BandFilter {
                    coeffs: Coeffs::for_band(index, bands, config.rate),
                    ..BandFilter::default()
                }
            } else {
                BandFilter::default()
            };
        }
    }

    #[inline]
    pub(crate) fn push(&mut self, samples: &[f32], config: SpectrumConfig) {
        self.push_scaled(samples, 1.0, config);
    }

    #[inline]
    pub(crate) fn push_scaled(&mut self, samples: &[f32], gain: f32, config: SpectrumConfig) {
        self.configure(config);

        for &sample in samples {
            self.advance(sample * gain);
        }

        self.since_hop = self.since_hop.saturating_add(samples.len());
    }

    /// Run one sample through every active band.
    ///
    /// The first band is fed the DC-blocked signal and the rest the signal
    /// itself: only the first would pass a constant offset, and taking it out
    /// for the others would cost them a filter they do not need. Splitting the
    /// loop here rather than testing the index inside it keeps the per-band
    /// inner loop branchless.
    #[inline]
    fn advance(&mut self, sample: f32) {
        let Self {
            filters, dc, bands, ..
        } = self;

        let Some((first, rest)) = filters.get_mut(..*bands).and_then(<[_]>::split_first_mut) else {
            return;
        };

        first.process(dc.process(sample));

        for filter in rest {
            filter.process(sample);
        }
    }

    /// Advance the filter bank over `len` samples of silence.
    ///
    /// Zero input still rings the filters, so this is the natural continuation
    /// of a signal that stopped rather than a reset: every band falls to the
    /// floor over the same time constant it always decays with, instead of
    /// cutting to nothing in one frame.
    #[inline]
    pub(crate) fn push_silence(&mut self, len: usize, config: SpectrumConfig) {
        self.configure(config);

        for _ in 0..len {
            self.advance(0.0);
        }

        self.since_hop = self.since_hop.saturating_add(len);
    }

    /// Whether every band has fallen to the floor the UI clamps at, so
    /// advancing this ring further cannot change what it publishes.
    #[inline]
    pub(crate) fn is_silent(&self) -> bool {
        self.filters
            .iter()
            .take(self.bands)
            .all(|f| f.magnitude() < SILENCE)
    }

    #[inline]
    pub(crate) fn take_ready(&mut self) -> bool {
        if self.bands > 0 && self.since_hop >= HOP {
            self.since_hop = 0;
            true
        } else {
            false
        }
    }

    #[inline]
    fn magnitudes(&self) -> impl Iterator<Item = f32> + '_ {
        self.filters
            .iter()
            .take(self.bands)
            .map(BandFilter::magnitude)
    }

    #[inline]
    pub(crate) fn reset(&mut self) {
        self.filters.fill(BandFilter::default());
        self.dc = DcBlocker::default();
        self.rate = 0;
        self.bands = 0;
        self.since_hop = 0;
    }
}

/// Shared output staging and aggregate configuration for every analyzer view.
#[derive(Default)]
struct SpectrumView {
    target: Option<SampleTarget>,
    settings: BTreeMap<ConfigKey, PluginValue>,
}

pub(crate) struct SpectrumEngine {
    mags: Box<[f32; MAX_CHANNELS * BINS]>,
    views: BTreeMap<(usize, u32), SpectrumView>,
    bands: usize,
}

impl SpectrumEngine {
    pub(crate) fn new() -> Self {
        Self {
            mags: Box::new([0.0; MAX_CHANNELS * BINS]),
            views: BTreeMap::new(),
            bands: api::DEFAULT_SPECTRUM_BANDS,
        }
    }

    #[inline]
    pub(crate) fn config(&self, rate: u32) -> SpectrumConfig {
        SpectrumConfig {
            rate,
            bands: self.bands,
        }
    }

    #[inline]
    pub(crate) fn bands(&self) -> usize {
        self.bands
    }

    pub(crate) fn set_setting(
        &mut self,
        client_id: usize,
        view_id: u32,
        target: Option<SampleTarget>,
        key: ConfigKey,
        value: PluginValue,
    ) {
        let view = self.views.entry((client_id, view_id)).or_default();

        if view.target == target && view.settings.get(&key) == Some(&value) {
            return;
        }

        view.target = target;
        view.settings.insert(key, value);
        self.reconfigure();
    }

    pub(crate) fn remove_view(&mut self, client_id: usize, view_id: u32) {
        if self.views.remove(&(client_id, view_id)).is_some() {
            self.reconfigure();
        }
    }

    fn reconfigure(&mut self) {
        self.bands = self
            .views
            .values()
            .flat_map(|view| view.settings.iter())
            .filter(|(key, _)| key.matches("bands"))
            .filter_map(|(_, value)| value.as_i64())
            .filter_map(|bands| usize::try_from(bands).ok())
            .max()
            .unwrap_or(api::DEFAULT_SPECTRUM_BANDS)
            .clamp(api::MIN_SPECTRUM_BANDS, api::MAX_SPECTRUM_BANDS);
    }

    /// Whether any rendered single-target analyzer currently needs this signal,
    /// independently of its persistent RTA toggle.
    #[inline]
    pub(crate) fn requests(&self, target: SampleTarget) -> bool {
        self.views.values().any(|view| view.target == Some(target))
    }

    pub(crate) fn analyze(&mut self, ring: &SpectrumRing, channel: usize) {
        let Some(out) = self
            .mags
            .get_mut(channel * self.bands..channel.saturating_add(1) * self.bands)
        else {
            return;
        };

        for (out, magnitude) in out.iter_mut().zip(ring.magnitudes()) {
            *out = magnitude;
        }
    }

    #[inline]
    pub(crate) fn mags(&self, channels: usize) -> &[f32] {
        let len = channels.min(MAX_CHANNELS) * self.bands;
        &self.mags[..len]
    }
}

#[cfg(test)]
mod tests {
    use api::PluginValue;

    use super::{HOP, SpectrumEngine, SpectrumRing, normalize_setting};
    use crate::plugins::ConfigKey;

    const RATE: u32 = 48_000;

    fn tone(frequency: f32, samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|n| (std::f32::consts::TAU * frequency * n as f32 / RATE as f32).sin())
            .collect()
    }

    fn analyze(frequency: f32, gain: f32) -> Vec<f32> {
        let mut engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut ring = SpectrumRing::default();
        ring.push_scaled(&tone(frequency, RATE as usize), gain, config);
        assert!(ring.take_ready());
        engine.analyze(&ring, 0);
        engine.mags(1).to_vec()
    }

    fn peak(values: &[f32]) -> usize {
        values
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .map(|(index, _)| index)
            .unwrap()
    }

    #[test]
    fn ring_ready_every_hop() {
        let engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut ring = SpectrumRing::default();
        ring.push(&vec![0.0; HOP - 1], config);
        assert!(!ring.take_ready());
        ring.push(&[0.0], config);
        assert!(ring.take_ready());
    }

    #[test]
    fn detects_a_pure_tone_in_its_native_band() {
        let frequency = 1_000.0;
        let mags = analyze(frequency, 1.0);
        let band = peak(&mags);
        let range = api::spectrum_band(band, mags.len(), RATE);

        assert!(
            range.lower_hz <= frequency && frequency <= range.upper_hz,
            "{frequency} Hz peaked in {}–{} Hz",
            range.lower_hz,
            range.upper_hz
        );
        assert!(
            (0.8..=1.2).contains(&mags[band]),
            "centre magnitude {} should be close to unity",
            mags[band]
        );
    }

    #[test]
    fn distinct_low_tones_land_in_distinct_bands() {
        let low = analyze(25.0, 1.0);
        let high = analyze(40.0, 1.0);
        assert_ne!(peak(&low), peak(&high));
    }

    #[test]
    fn push_scaled_scales_the_spectrum() {
        let plain = analyze(1_000.0, 1.0);
        let scaled = analyze(1_000.0, 0.25);
        let band = peak(&plain);

        assert!(
            (plain[band] * 0.25 - scaled[band]).abs() < 1e-3,
            "{} scaled should be {}",
            plain[band] * 0.25,
            scaled[band]
        );
    }

    #[test]
    fn a_constant_offset_does_not_reach_the_first_band() {
        let mut engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut ring = SpectrumRing::default();

        // A steady offset is not audio at any level, and the first band is the
        // only one whose filter would otherwise pass it.
        ring.push(&vec![0.25; RATE as usize], config);
        assert!(ring.take_ready());
        engine.analyze(&ring, 0);

        let mags = engine.mags(1);

        assert!(
            mags[0] < 0.01,
            "a 0.25 DC offset left {} in the first band",
            mags[0]
        );
    }

    #[test]
    fn the_first_band_still_hears_what_belongs_to_it() {
        // The DC blocker sits far enough below the band that content inside it
        // is essentially untouched.
        let mut engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut ring = SpectrumRing::default();
        let samples = tone(10.0, RATE as usize);

        // A band this low ripples within each cycle, because its envelope is far
        // shorter than a 10 Hz period. What a single frame reads therefore
        // depends on where in the cycle it lands; the peak across the run is
        // what says whether the tone reached the band at all.
        let mut best = 0.0f32;

        for chunk in samples.chunks(HOP) {
            ring.push(chunk, config);

            if ring.take_ready() {
                engine.analyze(&ring, 0);
                best = best.max(engine.mags(1)[0]);
            }
        }

        assert!(
            best > 0.8,
            "10 Hz should reach the first band close to unity, got {best}"
        );
    }

    #[test]
    fn silence_decays_a_ring_that_stops_being_fed() {
        let engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut ring = SpectrumRing::default();

        ring.push(&tone(1_000.0, RATE as usize), config);
        assert!(!ring.is_silent(), "a tone is not silent");

        // Comfortably longer than the slowest envelope holding any of the
        // tone's energy takes to run out, which is what a target that goes
        // quiet is left doing.
        for _ in 0..4 {
            ring.push_silence(RATE as usize, config);
        }

        assert!(
            ring.is_silent(),
            "silence should decay every band to the floor"
        );
    }

    #[test]
    fn silence_advances_the_hop_like_audio_does() {
        let engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut ring = SpectrumRing::default();

        ring.push_silence(HOP - 1, config);
        assert!(!ring.take_ready());
        ring.push_silence(1, config);
        assert!(ring.take_ready());
    }

    #[test]
    fn channels_land_in_their_own_slots() {
        let mut engine = SpectrumEngine::new();
        let config = engine.config(RATE);

        for (channel, frequency) in [(0, 500.0), (1, 2_000.0)] {
            let mut ring = SpectrumRing::default();
            ring.push(&tone(frequency, RATE as usize), config);
            assert!(ring.take_ready());
            engine.analyze(&ring, channel);
        }

        let bands = engine.bands();
        let mags = engine.mags(2);
        assert_ne!(peak(&mags[..bands]), peak(&mags[bands..]));
    }

    #[test]
    fn active_views_select_the_highest_requested_resolution() {
        let key = "bands".parse::<ConfigKey>().unwrap();
        let mut engine = SpectrumEngine::new();
        let target = api::SampleTarget::Port {
            id: api::PortId::new(7),
        };

        engine.set_setting(1, 1, Some(target), key.clone(), PluginValue::Int(96));
        engine.set_setting(1, 2, None, key.clone(), PluginValue::Int(48));
        assert_eq!(engine.bands(), 96);
        assert!(engine.requests(target));

        engine.remove_view(1, 1);
        assert_eq!(engine.bands(), 48);
        assert!(!engine.requests(target));
        engine.remove_view(1, 2);
        assert_eq!(engine.bands(), api::DEFAULT_SPECTRUM_BANDS);
    }

    #[test]
    fn analyzer_settings_are_normalized_at_the_boundary() {
        let key = "bands".parse::<ConfigKey>().unwrap();
        assert_eq!(
            normalize_setting(&key, &PluginValue::Int(1)),
            Some(PluginValue::Int(api::MIN_SPECTRUM_BANDS as i64))
        );
        assert_eq!(
            normalize_setting(&key, &PluginValue::Int(10_000)),
            Some(PluginValue::Int(api::MAX_SPECTRUM_BANDS as i64))
        );

        let unknown = "window".parse::<ConfigKey>().unwrap();
        assert_eq!(normalize_setting(&unknown, &PluginValue::Int(64)), None);
        assert_eq!(normalize_setting(&key, &PluginValue::Float(64.0)), None);
    }
}
