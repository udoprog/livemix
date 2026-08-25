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
//! the bass above it: 80 Hz is only 24 dB down. It is also about 20 Hz wide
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
use std::sync::Arc;

use api::{Insertion, MAX_CHANNELS, SampleTarget, Value, ValueExt};

use crate::plugins::ConfigKey;

/// Fixed storage capacity used by the shared spectrum cells.
pub(crate) const BINS: usize = api::MAX_SPECTRUM_BANDS;

/// How many new samples pass before a fresh set of magnitudes can be published.
/// At 48 kHz this is about 21 ms, comfortably faster than the 30 fps UI stream.
const HOP: usize = 1024;

/// The magnitude below which a band is indistinguishable from silence:
/// [`dsp::SILENCE_DB`], as a gain.
///
/// **The same floor everything else calls silence**, in the unit the filters
/// report. It was `1e-6` beside a comment naming -120 dB, which is how it stayed
/// at -120 once that floor moved. See `crate::meter::SILENCE`, which is the same
/// conversion of the same number and is held to it by the same kind of test.
const SILENCE: f32 = 6.309_573e-8;

/// [`SILENCE`] expressed in the mean-square domain the filters accumulate.
///
/// A filter's reported magnitude is `sqrt(2 * power)`, so comparing its power
/// against this value is equivalent to comparing that magnitude against
/// [`SILENCE`], without taking a square root for every band.
const SILENCE_POWER: f32 = SILENCE * SILENCE * 0.5;

/// Corner frequency of the DC blocker ahead of the first band, in hertz.
///
/// Well below the 20 Hz the band covers, so genuine content in it passes
/// essentially untouched (about -0.2 dB at 10 Hz), while a constant offset,
/// which is not audio at any level, is removed outright.
const DC_CORNER_HZ: f32 = 2.0;

/// A one-pole DC blocker: a zero at DC and a pole just inside it.
///
/// Only the first band needs one, and it needs it badly. Every other band is a
/// band-pass with an exact transmission zero at DC; the first is a low-pass, so
/// it passes a constant offset at full amplitude. A capture device with even a
/// small offset would light the 0-20 Hz bucket permanently, and it would never
/// decay, because a constant never does. It would also read about 3 dB high on
/// top of that, since [`magnitude`] converts mean-square to peak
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
    fn with_coefficient(r: f32) -> Self {
        Self {
            r,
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

/// SIMD implementation selected once when the analyzer engine is constructed.
///
/// Keeping the choice in [`SpectrumConfig`] avoids consulting Rust's runtime
/// feature cache for every sample of every analyzed signal.
#[derive(Clone, Copy)]
enum SpectrumKernel {
    Scalar,
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    Sse2,
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    Avx2,
    /// AVX2 with contracted multiply-adds. Separate from [`SpectrumKernel::Avx2`]
    /// because FMA is its own CPUID bit, and because contraction changes the
    /// results. See [`FilterState::process_rest_avx2_fma`].
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    Avx2Fma,
    #[cfg(target_arch = "aarch64")]
    Neon,
}

impl SpectrumKernel {
    fn detect() -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            if std::arch::is_x86_feature_detected!("avx2") {
                if std::arch::is_x86_feature_detected!("fma") {
                    return Self::Avx2Fma;
                }

                return Self::Avx2;
            }

            #[cfg(target_arch = "x86_64")]
            return Self::Sse2;

            #[cfg(target_arch = "x86")]
            if std::arch::is_x86_feature_detected!("sse2") {
                return Self::Sse2;
            }
        }

        #[cfg(target_arch = "aarch64")]
        return Self::Neon;

        #[allow(unreachable_code)]
        Self::Scalar
    }
}

#[derive(Clone)]
pub(crate) struct SpectrumConfig {
    pub(crate) rate: u32,
    pub(crate) bands: usize,
    coeffs: Arc<CoeffBank>,
    kernel: SpectrumKernel,
}

/// Validate and normalize one analyzer setting at the control-plane boundary.
pub(crate) fn normalize_setting(key: &ConfigKey, value: &Value) -> Option<Value> {
    if !key.matches("bands") {
        return None;
    }

    let bands = value.as_i64()?;
    let bands = usize::try_from(bands)
        .ok()?
        .clamp(api::MIN_SPECTRUM_BANDS, api::MAX_SPECTRUM_BANDS);
    Some(Value::i64(bands as i64))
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

/// Every filter coefficient laid out one field at a time.
///
/// A sample is run through all bands before the next sample arrives. Keeping a
/// coefficient's value for adjacent bands adjacent in memory lets LLVM load a
/// vector of `b0`s, `b1`s, and so on for that inner loop. The previous
/// array-of-structures layout interleaved nine unrelated values per band and
/// forced each SIMD lane to gather them from a different stride.
#[derive(Clone)]
struct CoeffBank {
    b0: [f32; BINS],
    b1: [f32; BINS],
    b2: [f32; BINS],
    a1: [f32; BINS],
    a2: [f32; BINS],
    envelope: [f32; BINS],
    dc_r: f32,
}

impl Default for CoeffBank {
    fn default() -> Self {
        Self {
            b0: [0.0; BINS],
            b1: [0.0; BINS],
            b2: [0.0; BINS],
            a1: [0.0; BINS],
            a2: [0.0; BINS],
            envelope: [0.0; BINS],
            dc_r: 0.0,
        }
    }
}

impl CoeffBank {
    #[inline]
    fn set(&mut self, index: usize, coeffs: Coeffs) {
        self.b0[index] = coeffs.b0;
        self.b1[index] = coeffs.b1;
        self.b2[index] = coeffs.b2;
        self.a1[index] = coeffs.a1;
        self.a2[index] = coeffs.a2;
        self.envelope[index] = coeffs.envelope;
    }

    #[inline]
    fn clear(&mut self) {
        self.b0.fill(0.0);
        self.b1.fill(0.0);
        self.b2.fill(0.0);
        self.a1.fill(0.0);
        self.a2.fill(0.0);
        self.envelope.fill(0.0);
        self.dc_r = 0.0;
    }
}

/// Running state for every band, in structure-of-arrays form.
///
/// Immutable coefficients are shared by every ring through [`SpectrumConfig`];
/// only these three history arrays belong to an individual signal.
#[derive(Clone)]
struct FilterState {
    z1: [f32; BINS],
    z2: [f32; BINS],
    power: [f32; BINS],
}

impl Default for FilterState {
    fn default() -> Self {
        Self {
            z1: [0.0; BINS],
            z2: [0.0; BINS],
            power: [0.0; BINS],
        }
    }
}

impl FilterState {
    #[inline]
    fn clear(&mut self) {
        self.z1.fill(0.0);
        self.z2.fill(0.0);
        self.power.fill(0.0);
    }

    /// Process the low-pass first band with its separately DC-blocked sample.
    #[inline]
    fn process_first(&mut self, coeffs: &CoeffBank, sample: f32) {
        let output = coeffs.b0[0] * sample + self.z1[0];
        self.z1[0] = coeffs.b1[0] * sample - coeffs.a1[0] * output + self.z2[0];
        self.z2[0] = coeffs.b2[0] * sample - coeffs.a2[0] * output;

        let square = output * output;
        self.power[0] += coeffs.envelope[0] * (square - self.power[0]);
    }

    /// Process every ordinary band with the same input sample.
    ///
    /// Each field is sliced to the same range before the loop. That gives the
    /// optimizer one common trip count, lets it eliminate the per-array bounds
    /// checks, and exposes independent adjacent iterations for SIMD.
    #[cfg(test)]
    #[inline]
    fn process_rest(&mut self, coeffs: &CoeffBank, sample: f32, bands: usize) {
        let end = bands.min(BINS);

        if end <= 1 {
            return;
        }

        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            if std::arch::is_x86_feature_detected!("avx2") {
                // SAFETY: The feature check guards the AVX2 implementation and
                // every coefficient/state array has `BINS` lanes.
                unsafe {
                    self.process_rest_avx2(coeffs, sample, end);
                }
                return;
            }

            // SSE2 is part of the x86-64 baseline. On 32-bit x86, dispatch only
            // when the host advertises it.
            #[cfg(target_arch = "x86_64")]
            unsafe {
                self.process_rest_sse(coeffs, sample, end);
                return;
            }

            #[cfg(target_arch = "x86")]
            if std::arch::is_x86_feature_detected!("sse2") {
                unsafe {
                    self.process_rest_sse(coeffs, sample, end);
                }
                return;
            }
        }

        #[cfg(target_arch = "aarch64")]
        unsafe {
            // Advanced SIMD is mandatory in AArch64.
            self.process_rest_neon(coeffs, sample, end);
            return;
        }

        #[allow(unreachable_code)]
        self.process_rest_scalar(coeffs, sample, 1, end);
    }

    #[inline]
    fn process_rest_scalar(&mut self, coeffs: &CoeffBank, sample: f32, start: usize, end: usize) {
        let b0 = &coeffs.b0[1..end];
        let b1 = &coeffs.b1[1..end];
        let b2 = &coeffs.b2[1..end];
        let a1 = &coeffs.a1[1..end];
        let a2 = &coeffs.a2[1..end];
        let envelope = &coeffs.envelope[1..end];
        let z1 = &mut self.z1[1..end];
        let z2 = &mut self.z2[1..end];
        let power = &mut self.power[1..end];

        for index in start.saturating_sub(1)..z1.len() {
            // Transposed direct-form II keeps two history values and is well
            // behaved for the high-Q filters at the bottom of the analyzer.
            let output = b0[index] * sample + z1[index];
            z1[index] = b1[index] * sample - a1[index] * output + z2[index];
            z2[index] = b2[index] * sample - a2[index] * output;

            let square = output * output;
            power[index] += envelope[index] * (square - power[index]);
        }
    }

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn process_rest_avx2(&mut self, coeffs: &CoeffBank, sample: f32, end: usize) {
        #[cfg(target_arch = "x86")]
        use core::arch::x86 as simd;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64 as simd;

        let sample8 = simd::_mm256_set1_ps(sample);
        let mut index = 1;

        while index + 8 <= end {
            // SAFETY: `index..index + 8` is within every `BINS`-element array.
            unsafe {
                let b0 = simd::_mm256_loadu_ps(coeffs.b0.as_ptr().add(index));
                let b1 = simd::_mm256_loadu_ps(coeffs.b1.as_ptr().add(index));
                let b2 = simd::_mm256_loadu_ps(coeffs.b2.as_ptr().add(index));
                let a1 = simd::_mm256_loadu_ps(coeffs.a1.as_ptr().add(index));
                let a2 = simd::_mm256_loadu_ps(coeffs.a2.as_ptr().add(index));
                let envelope = simd::_mm256_loadu_ps(coeffs.envelope.as_ptr().add(index));
                let z1 = simd::_mm256_loadu_ps(self.z1.as_ptr().add(index));
                let z2 = simd::_mm256_loadu_ps(self.z2.as_ptr().add(index));
                let power = simd::_mm256_loadu_ps(self.power.as_ptr().add(index));

                let output = simd::_mm256_add_ps(simd::_mm256_mul_ps(b0, sample8), z1);
                let next_z1 = simd::_mm256_add_ps(
                    simd::_mm256_sub_ps(
                        simd::_mm256_mul_ps(b1, sample8),
                        simd::_mm256_mul_ps(a1, output),
                    ),
                    z2,
                );
                let next_z2 = simd::_mm256_sub_ps(
                    simd::_mm256_mul_ps(b2, sample8),
                    simd::_mm256_mul_ps(a2, output),
                );
                let square = simd::_mm256_mul_ps(output, output);
                let next_power = simd::_mm256_add_ps(
                    power,
                    simd::_mm256_mul_ps(envelope, simd::_mm256_sub_ps(square, power)),
                );

                simd::_mm256_storeu_ps(self.z1.as_mut_ptr().add(index), next_z1);
                simd::_mm256_storeu_ps(self.z2.as_mut_ptr().add(index), next_z2);
                simd::_mm256_storeu_ps(self.power.as_mut_ptr().add(index), next_power);
            }

            index += 8;
        }

        self.process_rest_scalar(coeffs, sample, index, end);
    }

    /// As [`FilterState::process_rest_avx2`], with the multiply-adds contracted.
    ///
    /// Thirteen floating-point operations per band group become eight. The loop
    /// walks independent bands rather than successive samples, so it is bound by
    /// throughput rather than by the recurrence, which is exactly the case
    /// where removing operations pays.
    ///
    /// Contraction drops an intermediate rounding, so this does *not* agree
    /// bit-for-bit with the other kernels. That is acceptable here because the
    /// bank drives a display rather than the audio; the tests compare it within
    /// a tolerance rather than exactly.
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[inline]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn process_rest_avx2_fma(&mut self, coeffs: &CoeffBank, sample: f32, end: usize) {
        #[cfg(target_arch = "x86")]
        use core::arch::x86 as simd;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64 as simd;

        let sample8 = simd::_mm256_set1_ps(sample);
        let mut index = 1;

        while index + 8 <= end {
            // SAFETY: `index..index + 8` is within every `BINS`-element array.
            unsafe {
                let b0 = simd::_mm256_loadu_ps(coeffs.b0.as_ptr().add(index));
                let b1 = simd::_mm256_loadu_ps(coeffs.b1.as_ptr().add(index));
                let b2 = simd::_mm256_loadu_ps(coeffs.b2.as_ptr().add(index));
                let a1 = simd::_mm256_loadu_ps(coeffs.a1.as_ptr().add(index));
                let a2 = simd::_mm256_loadu_ps(coeffs.a2.as_ptr().add(index));
                let envelope = simd::_mm256_loadu_ps(coeffs.envelope.as_ptr().add(index));
                let z1 = simd::_mm256_loadu_ps(self.z1.as_ptr().add(index));
                let z2 = simd::_mm256_loadu_ps(self.z2.as_ptr().add(index));
                let power = simd::_mm256_loadu_ps(self.power.as_ptr().add(index));

                let output = simd::_mm256_fmadd_ps(b0, sample8, z1);
                let next_z1 =
                    simd::_mm256_fnmadd_ps(a1, output, simd::_mm256_fmadd_ps(b1, sample8, z2));
                let next_z2 = simd::_mm256_fnmadd_ps(a2, output, simd::_mm256_mul_ps(b2, sample8));
                let square = simd::_mm256_mul_ps(output, output);
                let next_power =
                    simd::_mm256_fmadd_ps(envelope, simd::_mm256_sub_ps(square, power), power);

                simd::_mm256_storeu_ps(self.z1.as_mut_ptr().add(index), next_z1);
                simd::_mm256_storeu_ps(self.z2.as_mut_ptr().add(index), next_z2);
                simd::_mm256_storeu_ps(self.power.as_mut_ptr().add(index), next_power);
            }

            index += 8;
        }

        self.process_rest_scalar(coeffs, sample, index, end);
    }

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[inline]
    #[target_feature(enable = "sse2")]
    unsafe fn process_rest_sse(&mut self, coeffs: &CoeffBank, sample: f32, end: usize) {
        #[cfg(target_arch = "x86")]
        use core::arch::x86 as simd;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64 as simd;

        let sample4 = simd::_mm_set1_ps(sample);
        let mut index = 1;

        while index + 4 <= end {
            unsafe {
                let b0 = simd::_mm_loadu_ps(coeffs.b0.as_ptr().add(index));
                let b1 = simd::_mm_loadu_ps(coeffs.b1.as_ptr().add(index));
                let b2 = simd::_mm_loadu_ps(coeffs.b2.as_ptr().add(index));
                let a1 = simd::_mm_loadu_ps(coeffs.a1.as_ptr().add(index));
                let a2 = simd::_mm_loadu_ps(coeffs.a2.as_ptr().add(index));
                let envelope = simd::_mm_loadu_ps(coeffs.envelope.as_ptr().add(index));
                let z1 = simd::_mm_loadu_ps(self.z1.as_ptr().add(index));
                let z2 = simd::_mm_loadu_ps(self.z2.as_ptr().add(index));
                let power = simd::_mm_loadu_ps(self.power.as_ptr().add(index));

                let output = simd::_mm_add_ps(simd::_mm_mul_ps(b0, sample4), z1);
                let next_z1 = simd::_mm_add_ps(
                    simd::_mm_sub_ps(simd::_mm_mul_ps(b1, sample4), simd::_mm_mul_ps(a1, output)),
                    z2,
                );
                let next_z2 =
                    simd::_mm_sub_ps(simd::_mm_mul_ps(b2, sample4), simd::_mm_mul_ps(a2, output));
                let square = simd::_mm_mul_ps(output, output);
                let next_power = simd::_mm_add_ps(
                    power,
                    simd::_mm_mul_ps(envelope, simd::_mm_sub_ps(square, power)),
                );

                simd::_mm_storeu_ps(self.z1.as_mut_ptr().add(index), next_z1);
                simd::_mm_storeu_ps(self.z2.as_mut_ptr().add(index), next_z2);
                simd::_mm_storeu_ps(self.power.as_mut_ptr().add(index), next_power);
            }

            index += 4;
        }

        self.process_rest_scalar(coeffs, sample, index, end);
    }

    #[cfg(target_arch = "aarch64")]
    #[inline]
    unsafe fn process_rest_neon(&mut self, coeffs: &CoeffBank, sample: f32, end: usize) {
        use core::arch::aarch64 as simd;

        let sample4 = simd::vdupq_n_f32(sample);
        let mut index = 1;

        while index + 4 <= end {
            unsafe {
                let b0 = simd::vld1q_f32(coeffs.b0.as_ptr().add(index));
                let b1 = simd::vld1q_f32(coeffs.b1.as_ptr().add(index));
                let b2 = simd::vld1q_f32(coeffs.b2.as_ptr().add(index));
                let a1 = simd::vld1q_f32(coeffs.a1.as_ptr().add(index));
                let a2 = simd::vld1q_f32(coeffs.a2.as_ptr().add(index));
                let envelope = simd::vld1q_f32(coeffs.envelope.as_ptr().add(index));
                let z1 = simd::vld1q_f32(self.z1.as_ptr().add(index));
                let z2 = simd::vld1q_f32(self.z2.as_ptr().add(index));
                let power = simd::vld1q_f32(self.power.as_ptr().add(index));

                let output = simd::vaddq_f32(simd::vmulq_f32(b0, sample4), z1);
                let next_z1 = simd::vaddq_f32(
                    simd::vsubq_f32(simd::vmulq_f32(b1, sample4), simd::vmulq_f32(a1, output)),
                    z2,
                );
                let next_z2 =
                    simd::vsubq_f32(simd::vmulq_f32(b2, sample4), simd::vmulq_f32(a2, output));
                let square = simd::vmulq_f32(output, output);
                let next_power = simd::vaddq_f32(
                    power,
                    simd::vmulq_f32(envelope, simd::vsubq_f32(square, power)),
                );

                simd::vst1q_f32(self.z1.as_mut_ptr().add(index), next_z1);
                simd::vst1q_f32(self.z2.as_mut_ptr().add(index), next_z2);
                simd::vst1q_f32(self.power.as_mut_ptr().add(index), next_power);
            }

            index += 4;
        }

        self.process_rest_scalar(coeffs, sample, index, end);
    }
}

/// Convert a band's sinusoidal mean-square envelope back to peak amplitude.
#[inline]
fn magnitude(power: f32) -> f32 {
    (2.0 * power.max(0.0)).sqrt()
}

/// Per-channel fractional-octave analyzer state.
#[derive(Clone, Default)]
pub(crate) struct SpectrumRing {
    // Allocated on the control plane only for targets whose analyzer is enabled
    // or requested. Padding cells in the sparse routing matrices stay tiny.
    filters: Option<Box<FilterState>>,
    /// Removes any constant offset ahead of the first band, which is the only
    /// one that would otherwise pass it. See [`DcBlocker`].
    dc: DcBlocker,
    rate: u32,
    bands: usize,
    since_hop: usize,
}

impl SpectrumRing {
    /// Provision analyzer state before this ring can be fed by the callback.
    pub(crate) fn reserve(&mut self) {
        self.filters
            .get_or_insert_with(|| Box::new(FilterState::default()));
    }

    #[cold]
    #[inline(never)]
    fn reserve_missing(&mut self) {
        self.reserve();
    }

    fn configure(&mut self, config: &SpectrumConfig) {
        let bands = config
            .bands
            .clamp(api::MIN_SPECTRUM_BANDS, api::MAX_SPECTRUM_BANDS);

        if self.rate == config.rate && self.bands == bands {
            return;
        }

        self.rate = config.rate;
        self.bands = bands;
        self.since_hop = 0;
        self.dc = DcBlocker::with_coefficient(config.coeffs.dc_r);
        // Production callers reserve on the control plane. Keeping this
        // fallback makes the standalone DSP type robust and keeps unit tests
        // ergonomic. The slow path is kept out of the callback's instruction
        // body; reaching it in production means the reserve invariant was
        // violated.
        if self.filters.is_none() {
            self.reserve_missing();
        }

        let filters = self.filters.as_mut().expect("filter bank was reserved");
        filters.clear();
    }

    #[inline]
    pub(crate) fn push(&mut self, samples: &[f32], config: &SpectrumConfig) {
        self.push_scaled(samples, 1.0, config);
    }

    #[inline]
    pub(crate) fn push_scaled(&mut self, samples: &[f32], gain: f32, config: &SpectrumConfig) {
        self.configure(config);

        match config.kernel {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            SpectrumKernel::Avx2Fma => unsafe {
                self.process_scaled_avx2_fma(samples, gain, &config.coeffs);
            },
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            SpectrumKernel::Avx2 => unsafe {
                self.process_scaled_avx2(samples, gain, &config.coeffs);
            },
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            SpectrumKernel::Sse2 => unsafe {
                self.process_scaled_sse(samples, gain, &config.coeffs);
            },
            #[cfg(target_arch = "aarch64")]
            SpectrumKernel::Neon => unsafe {
                self.process_scaled_neon(samples, gain, &config.coeffs);
            },
            SpectrumKernel::Scalar => {
                self.process_scaled_scalar(samples, gain, &config.coeffs);
            }
        }

        self.since_hop = self.since_hop.saturating_add(samples.len());
    }

    #[inline]
    fn process_scaled_scalar(&mut self, samples: &[f32], gain: f32, coeffs: &CoeffBank) {
        if self.bands == 0 {
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        for &sample in samples {
            let sample = sample * gain;
            filters.process_first(coeffs, self.dc.process(sample));
            filters.process_rest_scalar(coeffs, sample, 1, self.bands);
        }
    }

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[inline]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn process_scaled_avx2_fma(&mut self, samples: &[f32], gain: f32, coeffs: &CoeffBank) {
        if self.bands == 0 {
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        for &sample in samples {
            let sample = sample * gain;
            filters.process_first(coeffs, self.dc.process(sample));
            unsafe {
                filters.process_rest_avx2_fma(coeffs, sample, self.bands);
            }
        }
    }

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn process_scaled_avx2(&mut self, samples: &[f32], gain: f32, coeffs: &CoeffBank) {
        if self.bands == 0 {
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        for &sample in samples {
            let sample = sample * gain;
            filters.process_first(coeffs, self.dc.process(sample));
            unsafe {
                filters.process_rest_avx2(coeffs, sample, self.bands);
            }
        }
    }

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[inline]
    #[target_feature(enable = "sse2")]
    unsafe fn process_scaled_sse(&mut self, samples: &[f32], gain: f32, coeffs: &CoeffBank) {
        if self.bands == 0 {
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        for &sample in samples {
            let sample = sample * gain;
            filters.process_first(coeffs, self.dc.process(sample));
            unsafe {
                filters.process_rest_sse(coeffs, sample, self.bands);
            }
        }
    }

    #[cfg(target_arch = "aarch64")]
    #[inline]
    unsafe fn process_scaled_neon(&mut self, samples: &[f32], gain: f32, coeffs: &CoeffBank) {
        if self.bands == 0 {
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        for &sample in samples {
            let sample = sample * gain;
            filters.process_first(coeffs, self.dc.process(sample));
            unsafe {
                filters.process_rest_neon(coeffs, sample, self.bands);
            }
        }
    }

    /// Advance the filter bank over `len` samples of silence.
    ///
    /// Zero input still rings the filters, so this is the natural continuation
    /// of a signal that stopped rather than a reset: every band falls to the
    /// floor over the same time constant it always decays with, instead of
    /// cutting to nothing in one frame.
    #[inline]
    pub(crate) fn push_silence(&mut self, len: usize, config: &SpectrumConfig) {
        self.configure(config);

        match config.kernel {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            SpectrumKernel::Avx2Fma => unsafe {
                self.process_silence_avx2_fma(len, &config.coeffs);
            },
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            SpectrumKernel::Avx2 => unsafe {
                self.process_silence_avx2(len, &config.coeffs);
            },
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            SpectrumKernel::Sse2 => unsafe {
                self.process_silence_sse(len, &config.coeffs);
            },
            #[cfg(target_arch = "aarch64")]
            SpectrumKernel::Neon => unsafe {
                self.process_silence_neon(len, &config.coeffs);
            },
            SpectrumKernel::Scalar => {
                self.process_silence_scalar(len, &config.coeffs);
            }
        }

        self.since_hop = self.since_hop.saturating_add(len);
    }

    #[inline]
    fn process_silence_scalar(&mut self, len: usize, coeffs: &CoeffBank) {
        if self.bands == 0 {
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        for _ in 0..len {
            filters.process_first(coeffs, self.dc.process(0.0));
            filters.process_rest_scalar(coeffs, 0.0, 1, self.bands);
        }
    }

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[inline]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn process_silence_avx2_fma(&mut self, len: usize, coeffs: &CoeffBank) {
        if self.bands == 0 {
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        for _ in 0..len {
            filters.process_first(coeffs, self.dc.process(0.0));
            unsafe {
                filters.process_rest_avx2_fma(coeffs, 0.0, self.bands);
            }
        }
    }

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn process_silence_avx2(&mut self, len: usize, coeffs: &CoeffBank) {
        if self.bands == 0 {
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        for _ in 0..len {
            filters.process_first(coeffs, self.dc.process(0.0));
            unsafe {
                filters.process_rest_avx2(coeffs, 0.0, self.bands);
            }
        }
    }

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[inline]
    #[target_feature(enable = "sse2")]
    unsafe fn process_silence_sse(&mut self, len: usize, coeffs: &CoeffBank) {
        if self.bands == 0 {
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        for _ in 0..len {
            filters.process_first(coeffs, self.dc.process(0.0));
            unsafe {
                filters.process_rest_sse(coeffs, 0.0, self.bands);
            }
        }
    }

    #[cfg(target_arch = "aarch64")]
    #[inline]
    unsafe fn process_silence_neon(&mut self, len: usize, coeffs: &CoeffBank) {
        if self.bands == 0 {
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        for _ in 0..len {
            filters.process_first(coeffs, self.dc.process(0.0));
            unsafe {
                filters.process_rest_neon(coeffs, 0.0, self.bands);
            }
        }
    }

    /// Whether every band has fallen to the floor the UI clamps at, so
    /// advancing this ring further cannot change what it publishes.
    #[inline]
    pub(crate) fn is_silent(&self) -> bool {
        self.filters.as_ref().is_none_or(|filters| {
            filters
                .power
                .iter()
                .take(self.bands)
                // `max` preserves the old treatment of a negative or NaN
                // envelope as zero while avoiding a square root per band.
                .all(|power| power.max(0.0) < SILENCE_POWER)
        })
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
        self.filters.iter().flat_map(|filters| {
            filters
                .power
                .iter()
                .take(self.bands)
                .copied()
                .map(magnitude)
        })
    }
}

/// Shared output staging and aggregate configuration for every analyzer view.
#[derive(Default)]
struct SpectrumView {
    target: Option<SampleTarget>,
    /// Where on that target this view reads. See [`shared::AnalyzerView`].
    insertion: Insertion,
    settings: BTreeMap<ConfigKey, Value>,
}

pub(crate) struct SpectrumEngine {
    mags: Box<[f32; MAX_CHANNELS * BINS]>,
    views: BTreeMap<(usize, u32), SpectrumView>,
    bands: usize,
    /// One immutable coefficient bank shared by every analyzed target.
    coeffs: Arc<CoeffBank>,
    coeff_rate: u32,
    coeff_bands: usize,
    kernel: SpectrumKernel,
}

impl SpectrumEngine {
    pub(crate) fn new() -> Self {
        Self {
            mags: Box::new([0.0; MAX_CHANNELS * BINS]),
            views: BTreeMap::new(),
            bands: api::DEFAULT_SPECTRUM_BANDS,
            // Allocate the fixed-capacity bank before processing begins.
            coeffs: Arc::new(CoeffBank::default()),
            coeff_rate: 0,
            coeff_bands: 0,
            kernel: SpectrumKernel::detect(),
        }
    }

    pub(crate) fn config(&mut self, rate: u32) -> SpectrumConfig {
        if self.coeff_rate != rate || self.coeff_bands != self.bands {
            // In production the previous per-cycle config has been dropped, so
            // this mutates the preallocated Arc in place. `make_mut` also keeps
            // the type robust for tests that intentionally retain an old
            // configuration while asking for a new one.
            let coeffs = Arc::make_mut(&mut self.coeffs);
            coeffs.clear();
            let rate_f32 = rate.max(1) as f32;
            coeffs.dc_r = (-std::f32::consts::TAU * DC_CORNER_HZ / rate_f32).exp();

            for index in 0..self.bands {
                coeffs.set(index, Coeffs::for_band(index, self.bands, rate));
            }

            self.coeff_rate = rate;
            self.coeff_bands = self.bands;
        }

        SpectrumConfig {
            rate,
            bands: self.bands,
            coeffs: self.coeffs.clone(),
            kernel: self.kernel,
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
        insertion: Insertion,
        key: ConfigKey,
        value: Value,
    ) {
        let view = self.views.entry((client_id, view_id)).or_default();

        if view.target == target
            && view.insertion == insertion
            && view.settings.get(&key) == Some(&value)
        {
            return;
        }

        view.target = target;
        view.insertion = insertion;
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
    /// Which points anything currently wants this target analysed at.
    ///
    /// A set rather than a flag, because a target can be wanted at more than one
    /// at once: the strip's own analyzer where its meter reads, and a plugin's
    /// where that plugin sits.
    pub(crate) fn requests(&self, target: SampleTarget) -> [bool; Insertion::TAPS] {
        let mut wanted = [false; Insertion::TAPS];

        for view in self.views.values() {
            if view.target == Some(target) {
                wanted[view.insertion.tap_index()] = true;
            }
        }

        wanted
    }

    /// Whether anything currently wants this target analysed at all.
    ///
    /// The whole question for a target with one tap point, which is what a
    /// plugin is: there is nowhere else on it to read, so *where* never comes
    /// up. Asked instead of [`SpectrumEngine::requests`] rather than beside it,
    /// so a plugin never touches the four-slot array a strip is keyed by.
    #[inline]
    pub(crate) fn wants(&self, target: SampleTarget) -> bool {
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
    use std::sync::Arc;

    use api::{Insertion, Value};

    use super::{FilterState, HOP, SILENCE, SpectrumEngine, SpectrumRing, normalize_setting};
    use crate::plugins::ConfigKey;

    const RATE: u32 = 48_000;

    /// The same guard `meter::tests::silence_is_the_floor_everything_else_uses`
    /// keeps, over the second copy of that conversion. Two copies because the
    /// two are read on different threads in different units and neither wants
    /// the other's header; one test each, because a copy nothing checks is how
    /// the first of them came to be twenty-four decibels adrift.
    #[test]
    fn silence_is_the_floor_everything_else_uses() {
        let want = 10f32.powf(dsp::SILENCE_DB / 20.0);

        assert!(
            (SILENCE - want).abs() <= want * 1e-3,
            "a band reads as silent at {SILENCE}, where {} dB is {want}",
            dsp::SILENCE_DB
        );
    }

    fn tone(frequency: f32, samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|n| (std::f32::consts::TAU * frequency * n as f32 / RATE as f32).sin())
            .collect()
    }

    fn analyze(frequency: f32, gain: f32) -> Vec<f32> {
        let mut engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut ring = SpectrumRing::default();
        ring.push_scaled(&tone(frequency, RATE as usize), gain, &config);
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
        let mut engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut ring = SpectrumRing::default();
        ring.push(&vec![0.0; HOP - 1], &config);
        assert!(!ring.take_ready());
        ring.push(&[0.0], &config);
        assert!(ring.take_ready());
    }

    #[test]
    fn stable_configuration_shares_one_coefficient_bank() {
        let mut engine = SpectrumEngine::new();
        let first = engine.config(RATE);
        let second = engine.config(RATE);

        assert!(Arc::ptr_eq(&first.coeffs, &second.coeffs));
    }

    #[test]
    fn vector_band_kernel_matches_the_scalar_recurrence() {
        let mut engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut vector = FilterState::default();
        let mut scalar = FilterState::default();

        for index in 0..257 {
            let sample =
                ((index as f32 * 0.173).sin() * 0.8) + ((index as f32 * 0.071).cos() * 0.2);
            vector.process_rest(&config.coeffs, sample, config.bands);
            scalar.process_rest_scalar(&config.coeffs, sample, 1, config.bands);
        }

        for band in 1..config.bands {
            assert_eq!(vector.z1[band].to_bits(), scalar.z1[band].to_bits());
            assert_eq!(vector.z2[band].to_bits(), scalar.z2[band].to_bits());
            assert_eq!(vector.power[band].to_bits(), scalar.power[band].to_bits());
        }
    }

    /// The contracted kernel drops an intermediate rounding, so it tracks the
    /// scalar recurrence closely rather than matching it bit for bit. Drift
    /// beyond this would mean a genuine error rather than the missing rounding.
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    #[test]
    fn the_contracted_kernel_tracks_the_scalar_recurrence() {
        if !std::arch::is_x86_feature_detected!("avx2")
            || !std::arch::is_x86_feature_detected!("fma")
        {
            return;
        }

        let mut engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut fma = FilterState::default();
        let mut scalar = FilterState::default();

        for index in 0..2_048 {
            let sample =
                ((index as f32 * 0.173).sin() * 0.8) + ((index as f32 * 0.071).cos() * 0.2);

            unsafe {
                fma.process_rest_avx2_fma(&config.coeffs, sample, config.bands);
            }

            scalar.process_rest_scalar(&config.coeffs, sample, 1, config.bands);
        }

        for band in 1..config.bands {
            let (a, b) = (scalar.power[band], fma.power[band]);
            let tolerance = a.abs().max(b.abs()) * 1e-3 + 1e-12;
            assert!(
                (a - b).abs() <= tolerance,
                "band {band}: scalar {a}, contracted {b}"
            );
        }
    }

    #[test]
    fn detects_a_pure_tone_in_its_native_band() {
        let frequency = 1_000.0;
        let mags = analyze(frequency, 1.0);
        let band = peak(&mags);
        let range = api::spectrum_band(band, mags.len(), RATE);

        assert!(
            range.lower_hz <= frequency && frequency <= range.upper_hz,
            "{frequency} Hz peaked in {} to {} Hz",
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
        ring.push(&vec![0.25; RATE as usize], &config);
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
            ring.push(chunk, &config);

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
        let mut engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut ring = SpectrumRing::default();

        ring.push(&tone(1_000.0, RATE as usize), &config);
        assert!(!ring.is_silent(), "a tone is not silent");

        // Comfortably longer than the slowest envelope holding any of the
        // tone's energy takes to run out, which is what a target that goes
        // quiet is left doing.
        for _ in 0..4 {
            ring.push_silence(RATE as usize, &config);
        }

        assert!(
            ring.is_silent(),
            "silence should decay every band to the floor"
        );
    }

    #[test]
    fn silence_advances_the_hop_like_audio_does() {
        let mut engine = SpectrumEngine::new();
        let config = engine.config(RATE);
        let mut ring = SpectrumRing::default();

        ring.push_silence(HOP - 1, &config);
        assert!(!ring.take_ready());
        ring.push_silence(1, &config);
        assert!(ring.take_ready());
    }

    #[test]
    fn maximum_band_count_processes_the_last_band() {
        let mut engine = SpectrumEngine::new();
        engine.bands = api::MAX_SPECTRUM_BANDS;
        let mut config = engine.config(RATE);
        // Also exercises normalization inside the ring rather than relying on
        // the control-plane boundary to have clamped it first. The shared bank
        // itself contains every supported coefficient.
        config.bands = usize::MAX;
        let last = api::MAX_SPECTRUM_BANDS - 1;
        let range = api::spectrum_band(last, api::MAX_SPECTRUM_BANDS, RATE);
        let frequency = (range.lower_hz * range.upper_hz).sqrt();
        let mut ring = SpectrumRing::default();

        ring.push(&tone(frequency, HOP * 4), &config);

        let magnitudes = ring.magnitudes().collect::<Vec<_>>();
        assert_eq!(ring.bands, api::MAX_SPECTRUM_BANDS);
        assert_eq!(magnitudes.len(), api::MAX_SPECTRUM_BANDS);
        assert!(magnitudes.iter().all(|magnitude| magnitude.is_finite()));
        assert!(
            magnitudes[last] > 0.5,
            "the final SIMD-tail band was not advanced: {}",
            magnitudes[last]
        );
    }

    #[test]
    fn reconfiguration_rebuilds_coefficients_and_clears_all_state() {
        let mut ring = SpectrumRing::default();
        let mut engine = SpectrumEngine::new();
        engine.bands = api::MAX_SPECTRUM_BANDS;
        let original = engine.config(RATE);

        ring.push(&tone(1_000.0, HOP), &original);
        assert!(!ring.is_silent());
        assert!(ring.take_ready());

        engine.bands = api::MIN_SPECTRUM_BANDS;
        let reconfigured = engine.config(96_000);

        // Configuration is deliberately lazy at the push boundary. An empty
        // push changes no hop accounting but must still rebuild and clear the
        // bank before any audio at the new layout arrives.
        ring.push(&[], &reconfigured);

        assert_eq!(ring.rate, reconfigured.rate);
        assert_eq!(ring.bands, reconfigured.bands);
        assert_eq!(ring.since_hop, 0);
        assert!(ring.is_silent());
        assert_eq!(ring.magnitudes().count(), reconfigured.bands);
        let filters = ring.filters.as_ref().expect("push reserved the bank");
        assert!(
            filters.power.iter().all(|power| *power == 0.0),
            "reconfiguration retained an old envelope"
        );
        assert!(
            filters.z1.iter().all(|state| *state == 0.0)
                && filters.z2.iter().all(|state| *state == 0.0),
            "reconfiguration retained old filter history"
        );
        assert!(
            reconfigured.coeffs.envelope[reconfigured.bands..]
                .iter()
                .all(|coefficient| *coefficient == 0.0),
            "inactive coefficient lanes were not cleared"
        );
        assert!(
            reconfigured.coeffs.envelope[..reconfigured.bands]
                .iter()
                .all(|coefficient| coefficient.is_finite() && *coefficient > 0.0),
            "active coefficient lanes were not rebuilt"
        );
    }

    #[test]
    fn channels_land_in_their_own_slots() {
        let mut engine = SpectrumEngine::new();
        let config = engine.config(RATE);

        for (channel, frequency) in [(0, 500.0), (1, 2_000.0)] {
            let mut ring = SpectrumRing::default();
            ring.push(&tone(frequency, RATE as usize), &config);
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

        engine.set_setting(
            1,
            1,
            Some(target),
            Insertion::PostFaderEffects,
            key,
            Value::i64(96),
        );
        engine.set_setting(1, 2, None, Insertion::PostFaderEffects, key, Value::i64(48));
        assert_eq!(engine.bands(), 96);
        assert!(engine.requests(target).into_iter().any(|on| on));

        engine.remove_view(1, 1);
        assert_eq!(engine.bands(), 48);
        assert!(!engine.requests(target).into_iter().any(|on| on));
        engine.remove_view(1, 2);
        assert_eq!(engine.bands(), api::DEFAULT_SPECTRUM_BANDS);
    }

    #[test]
    fn analyzer_settings_are_normalized_at_the_boundary() {
        let key = "bands".parse::<ConfigKey>().unwrap();
        assert_eq!(
            normalize_setting(&key, &Value::i64(1)),
            Some(Value::i64(api::MIN_SPECTRUM_BANDS as i64))
        );
        assert_eq!(
            normalize_setting(&key, &Value::i64(10_000)),
            Some(Value::i64(api::MAX_SPECTRUM_BANDS as i64))
        );

        // A field name nothing answers to is now rejected by the key parser, so
        // it never reaches here at all.
        assert!("nonesuch".parse::<ConfigKey>().is_err());

        // A field that exists but is not one of the analyzer's does reach here,
        // and is refused.
        let other = "gain".parse::<ConfigKey>().unwrap();
        assert_eq!(normalize_setting(&other, &Value::i64(64)), None);

        // **A number is a number.** This used to refuse a real outright, on the
        // argument that a band count is discrete — a rule the storage can no
        // longer keep, since JSON cannot tell `64` from `64.0`. So a real reads
        // as the integer it names, which is musli's own rule for reading a
        // number as one.
        assert_eq!(
            normalize_setting(&key, &Value::f64(64.0)),
            Some(Value::i64(64))
        );
    }
}
