//! Native logarithmic spectrum analysis for mixer channels.
//!
//! A conventional FFT produces equally spaced frequencies and has to reuse
//! low bins when a logarithmic display asks for more resolution than it
//! contains. This analyzer instead runs a configurable fractional-octave
//! filter bank. Every published value is measured by its own band-pass filter
//! (with a DC-to-20 Hz low-pass for the first band), so adjacent logarithmic
//! bars never alias the same linear bin.
//!
//! Filter state lives with each analyzed signal and is advanced only while that
//! target has analysis enabled. Coefficients and state use fixed-capacity
//! arrays, so changing the active band count or processing audio never allocates
//! on the realtime thread.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginValue};

use crate::plugins::ConfigKey;

/// Fixed storage capacity used by the shared spectrum cells.
pub(crate) const BINS: usize = api::MAX_SPECTRUM_BANDS;

/// How many new samples pass before a fresh set of magnitudes can be published.
/// At 48 kHz this is about 21 ms, comfortably faster than the 30 fps UI stream.
const HOP: usize = 1024;

/// The magnitude at or below which a band is indistinguishable from silence.
/// Matches the floor the UI clamps at before converting to dB (-120 dB).
const SILENCE: f32 = 1e-6;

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
    rate: u32,
    bands: usize,
    since_hop: usize,
}

impl Default for SpectrumRing {
    fn default() -> Self {
        Self {
            filters: Box::new([BandFilter::default(); BINS]),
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
            let sample = sample * gain;

            for filter in self.filters.iter_mut().take(self.bands) {
                filter.process(sample);
            }
        }

        self.since_hop = self.since_hop.saturating_add(samples.len());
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
            for filter in self.filters.iter_mut().take(self.bands) {
                filter.process(0.0);
            }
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
        self.rate = 0;
        self.bands = 0;
        self.since_hop = 0;
    }
}

/// Shared output staging and aggregate configuration for every analyzer view.
pub(crate) struct SpectrumEngine {
    mags: Box<[f32; MAX_CHANNELS * BINS]>,
    views: BTreeMap<(usize, u32), BTreeMap<ConfigKey, PluginValue>>,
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
        key: ConfigKey,
        value: PluginValue,
    ) {
        let settings = self.views.entry((client_id, view_id)).or_default();

        if settings.get(&key) == Some(&value) {
            return;
        }

        settings.insert(key, value);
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
            .flat_map(BTreeMap::iter)
            .filter(|(key, _)| key.matches("bands"))
            .filter_map(|(_, value)| value.as_i64())
            .filter_map(|bands| usize::try_from(bands).ok())
            .max()
            .unwrap_or(api::DEFAULT_SPECTRUM_BANDS)
            .clamp(api::MIN_SPECTRUM_BANDS, api::MAX_SPECTRUM_BANDS);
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

        engine.set_setting(1, 1, key.clone(), PluginValue::Int(96));
        engine.set_setting(1, 2, key.clone(), PluginValue::Int(48));
        assert_eq!(engine.bands(), 96);

        engine.remove_view(1, 1);
        assert_eq!(engine.bands(), 48);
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
