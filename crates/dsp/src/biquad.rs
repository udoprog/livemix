//! Second-order IIR sections and the magnitude response they describe.
//!
//! Coefficients follow the Audio EQ Cookbook, normalized by `a0` when they are
//! built so the inner loop never divides. A [`Coeffs`] is a plain value: the
//! audio thread recomputes one only when a parameter moves, and the browser
//! builds throwaway ones to draw a curve.

use core::f32::consts::PI;

/// The coefficients of one normalized second-order section.
///
/// `y[n] = b0*x[n] + b1*x[n-1] + b2*x[n-2] - a1*y[n-1] - a2*y[n-2]`
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coeffs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Default for Coeffs {
    /// A section that passes its input through unchanged.
    #[inline]
    fn default() -> Self {
        Self::BYPASS
    }
}

impl Coeffs {
    /// The identity section, which a disabled band is left set to so the chain
    /// needs no branch per band.
    pub const BYPASS: Self = Self {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    /// Normalize a raw cookbook design by its `a0`.
    #[inline]
    fn normalize(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        // A degenerate design, a zero frequency, a nonsense Q, must not produce
        // infinities that then propagate into the audio for good.
        if a0.abs() < f32::EPSILON || !a0.is_finite() {
            return Self::BYPASS;
        }

        let coeffs = Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        };

        if coeffs.is_finite() {
            coeffs
        } else {
            Self::BYPASS
        }
    }

    #[inline]
    fn is_finite(&self) -> bool {
        self.b0.is_finite()
            && self.b1.is_finite()
            && self.b2.is_finite()
            && self.a1.is_finite()
            && self.a2.is_finite()
    }

    /// The intermediate terms every cookbook design starts from.
    ///
    /// The frequency is clamped below Nyquist: a filter tuned at or above it
    /// has no meaning, and the tangent of the resulting angle runs away.
    #[inline]
    fn design(rate: f32, freq: f32, q: f32) -> (f32, f32, f32) {
        let nyquist = rate * 0.5;
        let freq = freq.clamp(1.0, (nyquist - 1.0).max(1.0));
        let q = q.max(0.01);

        let w0 = 2.0 * PI * freq / rate;
        let alpha = w0.sin() / (2.0 * q);
        (w0.cos(), w0.sin(), alpha)
    }

    /// A peaking bell: a boost or cut centred on `freq`, `q` wide.
    pub fn peaking(rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        let (cos_w0, _, alpha) = Self::design(rate, freq, q);
        let a = 10f32.powf(gain_db / 40.0);

        Self::normalize(
            1.0 + alpha * a,
            -2.0 * cos_w0,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos_w0,
            1.0 - alpha / a,
        )
    }

    /// A low shelf: everything below `freq` lifted or dropped by `gain_db`.
    pub fn low_shelf(rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        let (cos_w0, _, alpha) = Self::design(rate, freq, q);
        let a = 10f32.powf(gain_db / 40.0);
        let sqrt_a = a.sqrt();
        let two_sqrt_a_alpha = 2.0 * sqrt_a * alpha;

        Self::normalize(
            a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
            a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
            (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
            -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
            (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
        )
    }

    /// A high shelf: everything above `freq` lifted or dropped by `gain_db`.
    pub fn high_shelf(rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        let (cos_w0, _, alpha) = Self::design(rate, freq, q);
        let a = 10f32.powf(gain_db / 40.0);
        let sqrt_a = a.sqrt();
        let two_sqrt_a_alpha = 2.0 * sqrt_a * alpha;

        Self::normalize(
            a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
            a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
            (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
            2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
            (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
        )
    }

    /// A 12 dB/octave low pass.
    pub fn low_pass(rate: f32, freq: f32, q: f32) -> Self {
        let (cos_w0, _, alpha) = Self::design(rate, freq, q);
        let b1 = 1.0 - cos_w0;

        Self::normalize(
            b1 * 0.5,
            b1,
            b1 * 0.5,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        )
    }

    /// A 12 dB/octave high pass.
    pub fn high_pass(rate: f32, freq: f32, q: f32) -> Self {
        let (cos_w0, _, alpha) = Self::design(rate, freq, q);
        let b0 = (1.0 + cos_w0) * 0.5;

        Self::normalize(
            b0,
            -(1.0 + cos_w0),
            b0,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        )
    }

    /// One parametric band, whatever shape it has been set to.
    ///
    /// Here rather than at either call site so the curve the browser draws and
    /// the filter the audio thread runs cannot disagree about what a shape is.
    pub fn band(shape: BandShape, rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        match shape {
            BandShape::Bell => Self::peaking(rate, freq, q, gain_db),
            BandShape::LowShelf => Self::low_shelf(rate, freq, q, gain_db),
            BandShape::HighShelf => Self::high_shelf(rate, freq, q, gain_db),
        }
    }

    /// One 12 dB/octave section of a pass filter, either way round.
    pub fn pass(pass: Pass, rate: f32, freq: f32, q: f32) -> Self {
        match pass {
            Pass::Low => Self::low_pass(rate, freq, q),
            Pass::High => Self::high_pass(rate, freq, q),
        }
    }

    /// What this section does to a sine at `freq`, in decibels.
    ///
    /// Evaluates the transfer function on the unit circle. This is what draws
    /// the equalizer curve, and it is deliberately the same coefficients the
    /// audio runs through rather than an idealized restatement of them, a
    /// filter that is doing something else near Nyquist says so.
    pub fn magnitude_db(&self, freq: f32, rate: f32) -> f32 {
        let w = 2.0 * PI * freq / rate;
        let (sin_w, cos_w) = w.sin_cos();
        let (sin_2w, cos_2w) = (2.0 * w).sin_cos();

        // z^-1 = e^-jw, so each delayed term contributes a negative imaginary
        // part.
        let num_re = self.b0 + self.b1 * cos_w + self.b2 * cos_2w;
        let num_im = -(self.b1 * sin_w + self.b2 * sin_2w);
        let den_re = 1.0 + self.a1 * cos_w + self.a2 * cos_2w;
        let den_im = -(self.a1 * sin_w + self.a2 * sin_2w);

        let num = num_re * num_re + num_im * num_im;
        let den = den_re * den_re + den_im * den_im;

        if den <= 0.0 || num <= 0.0 {
            return crate::SILENCE_DB;
        }

        // 10*log10 of a squared magnitude is 20*log10 of the magnitude.
        (10.0 * (num / den).log10()).max(crate::SILENCE_DB)
    }
}

/// Which side of its corner a pass filter keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    /// Keep what is below the corner.
    Low,
    /// Keep what is above it.
    High,
}

/// The shape a parametric band takes, in the order
/// [`crate::descriptor::eq::TYPES`] names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BandShape {
    Bell,
    LowShelf,
    HighShelf,
}

impl BandShape {
    /// The shape a stored `type` parameter selects.
    ///
    /// Anything the table does not name is a bell: it is what a band is created
    /// as, and the shape that does the least to a signal it was not aimed at.
    #[inline]
    pub fn from_index(index: f32) -> Self {
        match index.round() as i32 {
            1 => Self::LowShelf,
            2 => Self::HighShelf,
            _ => Self::Bell,
        }
    }
}

/// The Q of one section of a cascade that together forms a Butterworth response
/// of order `2 * stages`.
///
/// The poles of a Butterworth are evenly spaced around a semicircle, and each
/// second-order section carries one conjugate pair; this is that pair's angle
/// expressed as a Q. A single section comes out at `1/sqrt(2)`, which is the
/// textbook value and the one a 12 dB/octave filter has always been designed
/// at.
fn cascade_q(stage: usize, stages: usize) -> f32 {
    let order = 2 * stages;
    let theta = PI * (2 * stage + 1) as f32 / (2 * order) as f32;
    0.5 / theta.cos()
}

/// Design a pass filter of `stages` second-order sections, that is, of order `2
/// * stages`, or `12 * stages` dB per octave, into `out`.
///
/// Cascading identical sections would not give a steeper version of the same
/// filter: their corners would compound and the response would sag well before
/// it. Each section therefore takes its own Butterworth Q, and `q` scales all
/// of them together, which is what keeps it a resonance control that the chosen
/// slope does not overrule. At the default `1/sqrt(2)` the cascade is exactly
/// Butterworth, whatever its order.
///
/// Sections beyond `stages`, and all of them, when `stages` is zero, are left
/// passing their input through, so a caller may hand over a filter's whole
/// fixed window and have the unused part of it neutralized.
pub fn cascade(
    pass: Pass,
    rate: f32,
    freq: f32,
    q: f32,
    stages: usize,
    out: &mut [Coeffs],
) -> &[Coeffs] {
    let stages = stages.min(out.len());
    let resonance = q / core::f32::consts::FRAC_1_SQRT_2;

    for (stage, section) in out.iter_mut().enumerate() {
        *section = if stage < stages {
            Coeffs::pass(pass, rate, freq, cascade_q(stage, stages) * resonance)
        } else {
            Coeffs::BYPASS
        };
    }

    &out[..stages]
}

/// One section's delay memory.
///
/// Transposed direct form II: two state words per section per channel, which is
/// why an equalizer's whole state is a fixed-size array and nothing about a
/// plugin ever allocates once it exists.
#[derive(Debug, Default, Clone, Copy)]
pub struct Biquad {
    z1: f32,
    z2: f32,
}

impl Biquad {
    /// Filter a single sample.
    #[inline]
    pub fn process(&mut self, coeffs: &Coeffs, x: f32) -> f32 {
        let y = coeffs.b0 * x + self.z1;
        self.z1 = coeffs.b1 * x - coeffs.a1 * y + self.z2;
        self.z2 = coeffs.b2 * x - coeffs.a2 * y;
        y
    }

    /// Filter a block in place. Run two channels of the same section over their
    /// blocks together.
    ///
    /// A biquad is serial in time: `z1` feeds the output which feeds `z1`
    /// again, so a block of one channel runs at the latency of that chain
    /// rather than at the machine's throughput. Two channels share coefficients
    /// but not state, so they are independent, and interleaving them in a
    /// single loop lets the two chains overlap. No intrinsics are involved, the
    /// scheduler does the overlapping once the independence is visible.
    #[inline]
    pub fn process_block_pair(
        filters: &mut [Biquad; 2],
        coeffs: &Coeffs,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let [l, r] = filters;

        for (a, b) in left.iter_mut().zip(right) {
            *a = l.process(coeffs, *a);
            *b = r.process(coeffs, *b);
        }
    }

    #[inline]
    pub fn process_block(&mut self, coeffs: &Coeffs, block: &mut [f32]) {
        for s in block {
            *s = self.process(coeffs, *s);
        }
    }

    /// Forget the history, so the section starts from silence.
    ///
    /// Used when a plugin is engaged after being bypassed: resuming with the
    /// memory of a signal from minutes ago would be an audible thump.
    #[inline]
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use core::f32::consts::FRAC_1_SQRT_2;

    use super::{Biquad, Coeffs, Pass, cascade};

    const RATE: f32 = 48_000.0;

    /// What a whole cascade does at a frequency: its sections multiply, so
    /// their decibels add. This is the same sum the browser draws the curve
    /// from.
    fn cascade_db(sections: &[Coeffs], freq: f32) -> f32 {
        sections.iter().map(|c| c.magnitude_db(freq, RATE)).sum()
    }

    /// The gain this section applies to a steady sine at `freq`, measured by
    /// running one through it, the response as heard, not as calculated.
    ///
    /// The steady state is correlated against the drive rather than
    /// peak-picked: near Nyquist a cycle is only a handful of samples, and its
    /// peak may fall between two of them.
    fn measured_db(coeffs: &Coeffs, freq: f32) -> f32 {
        use core::f64::consts::PI;

        let mut biquad = Biquad::default();
        let step = 2.0 * PI * freq as f64 / RATE as f64;

        // Well past the settling of a second-order section.
        let settle = 20_000;
        // A whole number of cycles, so the correlation has no leakage.
        let cycles = 64.0;
        let measure = (cycles * RATE as f64 / freq as f64).round() as usize;

        let mut re = 0.0f64;
        let mut im = 0.0f64;

        for n in 0..settle + measure {
            let phase = step * n as f64;
            let y = biquad.process(coeffs, phase.sin() as f32) as f64;

            if n >= settle {
                re += y * phase.cos();
                im += y * phase.sin();
            }
        }

        let scale = 2.0 / measure as f64;
        let amplitude = ((re * scale).powi(2) + (im * scale).powi(2)).sqrt();

        (20.0 * amplitude.log10()) as f32
    }

    #[test]
    fn magnitude_matches_the_measured_response() {
        let cases = [
            Coeffs::peaking(RATE, 1000.0, 1.0, 6.0),
            Coeffs::peaking(RATE, 300.0, 2.5, -9.0),
            Coeffs::low_pass(RATE, 2000.0, 0.707),
            Coeffs::high_pass(RATE, 120.0, 0.707),
            Coeffs::low_shelf(RATE, 200.0, 0.707, 6.0),
            Coeffs::high_shelf(RATE, 6000.0, 0.707, -6.0),
        ];

        for coeffs in cases {
            for freq in [60.0, 200.0, 1000.0, 4000.0, 12000.0] {
                let predicted = coeffs.magnitude_db(freq, RATE);
                let measured = measured_db(&coeffs, freq);

                assert!(
                    (predicted - measured).abs() < 0.2,
                    "{coeffs:?} at {freq} Hz: predicted {predicted}, measured {measured}"
                );
            }
        }
    }

    #[test]
    fn a_peaking_band_hits_its_gain_at_its_centre() {
        let coeffs = Coeffs::peaking(RATE, 1000.0, 1.0, 6.0);
        assert!((coeffs.magnitude_db(1000.0, RATE) - 6.0).abs() < 0.01);
        // ...and leaves the far ends of the spectrum alone.
        assert!(coeffs.magnitude_db(20.0, RATE).abs() < 0.1);
        assert!(coeffs.magnitude_db(20000.0, RATE).abs() < 0.1);
    }

    #[test]
    fn a_filter_is_three_db_down_at_its_corner() {
        let low = Coeffs::low_pass(RATE, 1000.0, core::f32::consts::FRAC_1_SQRT_2);
        assert!((low.magnitude_db(1000.0, RATE) + 3.0).abs() < 0.1);

        let high = Coeffs::high_pass(RATE, 1000.0, core::f32::consts::FRAC_1_SQRT_2);
        assert!((high.magnitude_db(1000.0, RATE) + 3.0).abs() < 0.1);
    }

    #[test]
    fn bypass_is_flat() {
        for freq in [20.0, 1000.0, 20000.0] {
            assert!(Coeffs::BYPASS.magnitude_db(freq, RATE).abs() < 1e-6);
        }
    }

    #[test]
    fn a_cascade_is_butterworth_at_every_order() {
        // Whatever its order, a Butterworth is flat in its passband and exactly
        // 3 dB down at its corner. That is the property cascading identical
        // sections would destroy, and the reason each section has its own Q.
        for stages in 1..=4 {
            let mut window = [Coeffs::BYPASS; 4];

            for pass in [Pass::Low, Pass::High] {
                let sections = cascade(pass, RATE, 1000.0, FRAC_1_SQRT_2, stages, &mut window);
                assert_eq!(sections.len(), stages);

                let corner = cascade_db(sections, 1000.0);
                assert!(
                    (corner + 3.0).abs() < 0.2,
                    "{pass:?} of {stages} sections is {corner} dB at its corner"
                );

                let passband = match pass {
                    Pass::Low => cascade_db(sections, 125.0),
                    Pass::High => cascade_db(sections, 8000.0),
                };
                assert!(
                    passband.abs() < 0.2,
                    "{pass:?} of {stages} sections is {passband} dB in its passband"
                );
            }
        }
    }

    #[test]
    fn a_cascade_falls_at_twelve_db_per_octave_per_section() {
        // Which is what the slope parameter promises, and the only reason to
        // spend sections on a filter that already had a corner.
        for stages in 1..=4 {
            let mut window = [Coeffs::BYPASS; 4];
            let sections = cascade(Pass::Low, RATE, 200.0, FRAC_1_SQRT_2, stages, &mut window);
            // Measured well inside the stopband but far from Nyquist, where the
            // bilinear transform's warping would flatter the slope.
            let octave = cascade_db(sections, 800.0) - cascade_db(sections, 1600.0);

            assert!(
                (octave - 12.0 * stages as f32).abs() < 0.5,
                "{stages} sections fall {octave} dB across an octave"
            );
        }
    }

    #[test]
    fn q_stays_a_resonance_control_at_every_slope() {
        // A raised Q lifts the corner rather than being overruled by the order,
        // so the control means the same thing wherever the slope is set.
        for stages in 1..=4 {
            let mut flat = [Coeffs::BYPASS; 4];
            let mut peaked = [Coeffs::BYPASS; 4];

            let neutral = cascade_db(
                cascade(Pass::Low, RATE, 1000.0, FRAC_1_SQRT_2, stages, &mut flat),
                1000.0,
            );
            let resonant = cascade_db(
                cascade(Pass::Low, RATE, 1000.0, 2.0, stages, &mut peaked),
                1000.0,
            );

            assert!(
                resonant > neutral + 1.0,
                "{stages} sections at Q 2 peak {resonant} dB against {neutral} dB"
            );
        }
    }

    #[test]
    fn an_unused_section_of_a_window_passes_its_input_through() {
        let mut window = [Coeffs::peaking(RATE, 1000.0, 1.0, 12.0); 4];
        let sections = cascade(Pass::High, RATE, 100.0, FRAC_1_SQRT_2, 2, &mut window);

        assert_eq!(sections.len(), 2);
        assert_eq!(window[2], Coeffs::BYPASS);
        assert_eq!(window[3], Coeffs::BYPASS);

        // A filter that has been switched off leaves nothing of itself behind.
        assert_eq!(
            cascade(Pass::High, RATE, 100.0, FRAC_1_SQRT_2, 0, &mut window),
            &[]
        );
        assert!(window.iter().all(|c| *c == Coeffs::BYPASS));
    }

    #[test]
    fn a_degenerate_design_falls_back_to_bypass_rather_than_infinities() {
        for coeffs in [
            Coeffs::low_pass(RATE, 0.0, 0.0),
            Coeffs::peaking(RATE, RATE, 1.0, 6.0),
            Coeffs::high_pass(RATE, f32::NAN, 1.0),
        ] {
            assert!(coeffs.is_finite(), "{coeffs:?}");
        }
    }
}
