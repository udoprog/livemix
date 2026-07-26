//! Allocation-free block operations used by the realtime mixer.
//!
//! Keeping these kernels small and slice-based gives LLVM a simple aliasing and
//! bounds-checking story. Settled gains take a separate, dependency-free path
//! which autovectorizes; only a gain that is genuinely moving pays for ramp
//! generation.

/// Temporarily flush subnormal floating-point inputs and results to zero.
///
/// Filter tails below roughly -750 dBFS are inaudible but can take a hardware
/// slow path. The guard is scoped to one callback so the async backend cannot
/// leak floating-point control changes if its future migrates between threads.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub(crate) struct FlushDenormals(u32);

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
impl FlushDenormals {
    #[inline]
    pub(crate) fn new() -> Self {
        const DAZ: u32 = 1 << 6;
        const FTZ: u32 = 1 << 15;

        let mut previous = 0u32;

        // SAFETY: `stmxcsr`/`ldmxcsr` access this thread's floating-point
        // control register and the pointers refer to live, aligned u32 values.
        unsafe {
            core::arch::asm!(
                "stmxcsr [{previous}]",
                previous = in(reg) &mut previous,
                options(nostack, preserves_flags)
            );

            let enabled = previous | DAZ | FTZ;
            core::arch::asm!(
                "ldmxcsr [{enabled}]",
                enabled = in(reg) &enabled,
                options(nostack, preserves_flags)
            );
        }

        Self(previous)
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
impl Drop for FlushDenormals {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: Restore the control word captured on this same thread. The
        // guard never crosses an await point.
        unsafe {
            core::arch::asm!(
                "ldmxcsr [{previous}]",
                previous = in(reg) &self.0,
                options(nostack, preserves_flags)
            );
        }
    }
}

#[cfg(target_arch = "aarch64")]
pub(crate) struct FlushDenormals(u64);

#[cfg(target_arch = "aarch64")]
impl FlushDenormals {
    #[inline]
    pub(crate) fn new() -> Self {
        const FZ: u64 = 1 << 24;
        let previous: u64;

        // SAFETY: FPCR is thread-local architectural state. The matching Drop
        // restores the exact value read here.
        unsafe {
            core::arch::asm!("mrs {value}, fpcr", value = out(reg) previous);
            let enabled = previous | FZ;
            core::arch::asm!("msr fpcr, {value}", value = in(reg) enabled);
        }

        Self(previous)
    }
}

#[cfg(target_arch = "aarch64")]
impl Drop for FlushDenormals {
    #[inline]
    fn drop(&mut self) {
        unsafe {
            core::arch::asm!("msr fpcr, {value}", value = in(reg) self.0);
        }
    }
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")))]
pub(crate) struct FlushDenormals;

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64", target_arch = "aarch64")))]
impl FlushDenormals {
    #[inline]
    pub(crate) fn new() -> Self {
        Self
    }
}

/// Add `input` to `output`.
#[inline(always)]
pub(crate) fn add(output: &mut [f32], input: &[f32]) -> usize {
    let len = output.len().min(input.len());
    let processed = add_simd(&mut output[..len], &input[..len]);

    for (output, input) in output[processed..len]
        .iter_mut()
        .zip(&input[processed..len])
    {
        *output += *input;
    }

    len
}

/// Multiply a block by a constant gain.
#[inline(always)]
pub(crate) fn scale(block: &mut [f32], gain: f32) {
    if gain == 1.0 {
        return;
    }

    if gain == 0.0 {
        block.fill(0.0);
        return;
    }

    let processed = scale_simd(block, gain);

    for sample in &mut block[processed..] {
        *sample *= gain;
    }
}

/// Multiply a block by a gain moving from `start` towards `end`.
///
/// The endpoint convention matches the mixer: `end` belongs to the next block,
/// so sample `n - 1` uses `start + (n - 1) * (end - start) / n`.
#[inline(always)]
pub(crate) fn scale_ramp(block: &mut [f32], start: f32, end: f32) {
    if start == end {
        scale(block, start);
        return;
    }

    let step = (end - start) / block.len().max(1) as f32;
    let processed = scale_ramp_simd(block, start, step);

    // Deriving each lane from its index removes the loop-carried floating-point
    // dependency of `gain += step`, allowing the multiply loop to vectorize.
    for (index, sample) in block.iter_mut().enumerate().skip(processed) {
        *sample *= start + step * index as f32;
    }
}

/// Copy `input` into `output`, applying a gain ramp while doing so.
#[inline(always)]
pub(crate) fn copy_ramp(output: &mut [f32], input: &[f32], start: f32, end: f32) {
    let len = output.len().min(input.len());
    let output = &mut output[..len];
    let input = &input[..len];

    if start == end {
        if start == 1.0 {
            output.copy_from_slice(input);
            return;
        }

        if start == 0.0 {
            output.fill(0.0);
            return;
        }

        let processed = copy_ramp_simd(output, input, start, 0.0);

        for (output, input) in output[processed..].iter_mut().zip(&input[processed..]) {
            *output = *input * start;
        }

        return;
    }

    let step = (end - start) / len.max(1) as f32;
    let processed = copy_ramp_simd(output, input, start, step);

    for (index, (output, input)) in output.iter_mut().zip(input).enumerate().skip(processed) {
        *output = *input * (start + step * index as f32);
    }
}

/// Accumulate `input` into `output`, applying a gain ramp while doing so.
#[inline(always)]
pub(crate) fn add_ramp(output: &mut [f32], input: &[f32], start: f32, end: f32) {
    let len = output.len().min(input.len());
    let output = &mut output[..len];
    let input = &input[..len];

    if start == end {
        if start == 0.0 {
            return;
        }

        if start == 1.0 {
            add(output, input);
            return;
        }

        let processed = add_ramp_simd(output, input, start, 0.0);

        for (output, input) in output[processed..].iter_mut().zip(&input[processed..]) {
            *output += *input * start;
        }

        return;
    }

    let step = (end - start) / len.max(1) as f32;
    let processed = add_ramp_simd(output, input, start, step);

    for (index, (output, input)) in output.iter_mut().zip(input).enumerate().skip(processed) {
        *output += *input * (start + step * index as f32);
    }
}

/// The largest absolute sample in `block`.
///
/// Every meter in the mix folds a block through this: once per input channel,
/// once per bus channel, once per output channel, and once per source channel of
/// every enabled route — so on a wide matrix it is the most-executed loop in the
/// cycle that is not a plugin.
///
/// Written by hand because the obvious `fold(f32::max)` cannot be vectorized by
/// the compiler. `f32::max` has to propagate a non-NaN operand, which is not
/// reassociable, so it lowers to one serial `maxss` per sample and the whole
/// scan runs at the latency of that chain. Independent accumulators break it,
/// and the sign bit is cleared with a mask rather than a separate `abs`.
///
/// Agrees exactly with the scalar fold for any block free of NaN, which is the
/// only case a meter is defined on: max is associative over ordinary floats, so
/// reassociating it cannot change the answer. A NaN in the signal is already a
/// fault, and the two disagree on which operand survives one.
#[inline(always)]
pub(crate) fn peak_abs(block: &[f32]) -> f32 {
    let (processed, mut peak) = peak_abs_simd(block);

    for sample in &block[processed..] {
        peak = peak.max(sample.abs());
    }

    peak
}

#[inline]
fn peak_abs_simd(block: &[f32]) -> (usize, f32) {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return unsafe { x86_kernels::peak_abs_avx2(block) };
        }

        #[cfg(target_arch = "x86_64")]
        return unsafe { x86_kernels::peak_abs_sse(block) };

        #[cfg(target_arch = "x86")]
        if std::arch::is_x86_feature_detected!("sse2") {
            return unsafe { x86_kernels::peak_abs_sse(block) };
        }
    }

    #[cfg(target_arch = "aarch64")]
    return unsafe { neon_kernels::peak_abs(block) };

    #[allow(unreachable_code)]
    (0, 0.0)
}

#[inline]
fn add_simd(output: &mut [f32], input: &[f32]) -> usize {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return unsafe { x86_kernels::add_avx2(output, input) };
        }

        #[cfg(target_arch = "x86_64")]
        return unsafe { x86_kernels::add_sse(output, input) };

        #[cfg(target_arch = "x86")]
        if std::arch::is_x86_feature_detected!("sse2") {
            return unsafe { x86_kernels::add_sse(output, input) };
        }
    }

    #[cfg(target_arch = "aarch64")]
    return unsafe { neon_kernels::add(output, input) };

    #[allow(unreachable_code)]
    0
}

#[inline]
fn scale_simd(block: &mut [f32], gain: f32) -> usize {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return unsafe { x86_kernels::scale_avx2(block, gain) };
        }

        #[cfg(target_arch = "x86_64")]
        return unsafe { x86_kernels::scale_sse(block, gain) };

        #[cfg(target_arch = "x86")]
        if std::arch::is_x86_feature_detected!("sse2") {
            return unsafe { x86_kernels::scale_sse(block, gain) };
        }
    }

    #[cfg(target_arch = "aarch64")]
    return unsafe { neon_kernels::scale(block, gain) };

    #[allow(unreachable_code)]
    0
}

#[inline]
fn scale_ramp_simd(block: &mut [f32], start: f32, step: f32) -> usize {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return unsafe { x86_kernels::scale_ramp_avx2(block, start, step) };
        }

        #[cfg(target_arch = "x86_64")]
        return unsafe { x86_kernels::scale_ramp_sse(block, start, step) };

        #[cfg(target_arch = "x86")]
        if std::arch::is_x86_feature_detected!("sse2") {
            return unsafe { x86_kernels::scale_ramp_sse(block, start, step) };
        }
    }

    #[cfg(target_arch = "aarch64")]
    return unsafe { neon_kernels::scale_ramp(block, start, step) };

    #[allow(unreachable_code)]
    0
}

#[inline]
fn copy_ramp_simd(output: &mut [f32], input: &[f32], start: f32, step: f32) -> usize {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return unsafe { x86_kernels::copy_ramp_avx2(output, input, start, step) };
        }

        #[cfg(target_arch = "x86_64")]
        return unsafe { x86_kernels::copy_ramp_sse(output, input, start, step) };

        #[cfg(target_arch = "x86")]
        if std::arch::is_x86_feature_detected!("sse2") {
            return unsafe { x86_kernels::copy_ramp_sse(output, input, start, step) };
        }
    }

    #[cfg(target_arch = "aarch64")]
    return unsafe { neon_kernels::copy_ramp(output, input, start, step) };

    #[allow(unreachable_code)]
    0
}

#[inline]
fn add_ramp_simd(output: &mut [f32], input: &[f32], start: f32, step: f32) -> usize {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return unsafe { x86_kernels::add_ramp_avx2(output, input, start, step) };
        }

        #[cfg(target_arch = "x86_64")]
        return unsafe { x86_kernels::add_ramp_sse(output, input, start, step) };

        #[cfg(target_arch = "x86")]
        if std::arch::is_x86_feature_detected!("sse2") {
            return unsafe { x86_kernels::add_ramp_sse(output, input, start, step) };
        }
    }

    #[cfg(target_arch = "aarch64")]
    return unsafe { neon_kernels::add_ramp(output, input, start, step) };

    #[allow(unreachable_code)]
    0
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod x86_kernels {
    #[cfg(target_arch = "x86")]
    use core::arch::x86 as simd;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64 as simd;

    /// Four accumulators, so four independent `maxps` chains overlap instead of
    /// one serial one. `ABS` clears the sign bit in place of a separate `abs`.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn peak_abs_avx2(block: &[f32]) -> (usize, f32) {
        const ABS: i32 = 0x7FFF_FFFF;

        let len = block.len();
        let mut index = 0;

        unsafe {
            let mask = simd::_mm256_castsi256_ps(simd::_mm256_set1_epi32(ABS));
            let mut a0 = simd::_mm256_setzero_ps();
            let mut a1 = simd::_mm256_setzero_ps();
            let mut a2 = simd::_mm256_setzero_ps();
            let mut a3 = simd::_mm256_setzero_ps();

            while index + 32 <= len {
                let p = block.as_ptr().add(index);
                a0 = simd::_mm256_max_ps(a0, simd::_mm256_and_ps(simd::_mm256_loadu_ps(p), mask));
                a1 = simd::_mm256_max_ps(
                    a1,
                    simd::_mm256_and_ps(simd::_mm256_loadu_ps(p.add(8)), mask),
                );
                a2 = simd::_mm256_max_ps(
                    a2,
                    simd::_mm256_and_ps(simd::_mm256_loadu_ps(p.add(16)), mask),
                );
                a3 = simd::_mm256_max_ps(
                    a3,
                    simd::_mm256_and_ps(simd::_mm256_loadu_ps(p.add(24)), mask),
                );
                index += 32;
            }

            while index + 8 <= len {
                let v = simd::_mm256_loadu_ps(block.as_ptr().add(index));
                a0 = simd::_mm256_max_ps(a0, simd::_mm256_and_ps(v, mask));
                index += 8;
            }

            let wide =
                simd::_mm256_max_ps(simd::_mm256_max_ps(a0, a1), simd::_mm256_max_ps(a2, a3));

            // Fold eight lanes down to one.
            let mut half = simd::_mm_max_ps(
                simd::_mm256_castps256_ps128(wide),
                simd::_mm256_extractf128_ps(wide, 1),
            );
            half = simd::_mm_max_ps(half, simd::_mm_movehl_ps(half, half));
            half = simd::_mm_max_ss(half, simd::_mm_shuffle_ps(half, half, 0x55));

            (index, simd::_mm_cvtss_f32(half))
        }
    }

    /// See [`peak_abs_avx2`].
    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn peak_abs_sse(block: &[f32]) -> (usize, f32) {
        const ABS: i32 = 0x7FFF_FFFF;

        let len = block.len();
        let mut index = 0;

        unsafe {
            let mask = simd::_mm_castsi128_ps(simd::_mm_set1_epi32(ABS));
            let mut a0 = simd::_mm_setzero_ps();
            let mut a1 = simd::_mm_setzero_ps();
            let mut a2 = simd::_mm_setzero_ps();
            let mut a3 = simd::_mm_setzero_ps();

            while index + 16 <= len {
                let p = block.as_ptr().add(index);
                a0 = simd::_mm_max_ps(a0, simd::_mm_and_ps(simd::_mm_loadu_ps(p), mask));
                a1 = simd::_mm_max_ps(a1, simd::_mm_and_ps(simd::_mm_loadu_ps(p.add(4)), mask));
                a2 = simd::_mm_max_ps(a2, simd::_mm_and_ps(simd::_mm_loadu_ps(p.add(8)), mask));
                a3 = simd::_mm_max_ps(a3, simd::_mm_and_ps(simd::_mm_loadu_ps(p.add(12)), mask));
                index += 16;
            }

            while index + 4 <= len {
                let v = simd::_mm_loadu_ps(block.as_ptr().add(index));
                a0 = simd::_mm_max_ps(a0, simd::_mm_and_ps(v, mask));
                index += 4;
            }

            let mut wide = simd::_mm_max_ps(simd::_mm_max_ps(a0, a1), simd::_mm_max_ps(a2, a3));
            wide = simd::_mm_max_ps(wide, simd::_mm_movehl_ps(wide, wide));
            wide = simd::_mm_max_ss(wide, simd::_mm_shuffle_ps(wide, wide, 0x55));

            (index, simd::_mm_cvtss_f32(wide))
        }
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn add_avx2(output: &mut [f32], input: &[f32]) -> usize {
        let len = output.len().min(input.len());
        let mut index = 0;

        while index + 8 <= len {
            unsafe {
                let output8 = simd::_mm256_loadu_ps(output.as_ptr().add(index));
                let input8 = simd::_mm256_loadu_ps(input.as_ptr().add(index));
                simd::_mm256_storeu_ps(
                    output.as_mut_ptr().add(index),
                    simd::_mm256_add_ps(output8, input8),
                );
            }
            index += 8;
        }

        index
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn add_sse(output: &mut [f32], input: &[f32]) -> usize {
        let len = output.len().min(input.len());
        let mut index = 0;

        while index + 4 <= len {
            unsafe {
                let output4 = simd::_mm_loadu_ps(output.as_ptr().add(index));
                let input4 = simd::_mm_loadu_ps(input.as_ptr().add(index));
                simd::_mm_storeu_ps(
                    output.as_mut_ptr().add(index),
                    simd::_mm_add_ps(output4, input4),
                );
            }
            index += 4;
        }

        index
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn scale_avx2(block: &mut [f32], gain: f32) -> usize {
        let gain8 = simd::_mm256_set1_ps(gain);
        let mut index = 0;

        while index + 8 <= block.len() {
            unsafe {
                let samples = simd::_mm256_loadu_ps(block.as_ptr().add(index));
                simd::_mm256_storeu_ps(
                    block.as_mut_ptr().add(index),
                    simd::_mm256_mul_ps(samples, gain8),
                );
            }
            index += 8;
        }

        index
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn scale_sse(block: &mut [f32], gain: f32) -> usize {
        let gain4 = simd::_mm_set1_ps(gain);
        let mut index = 0;

        while index + 4 <= block.len() {
            unsafe {
                let samples = simd::_mm_loadu_ps(block.as_ptr().add(index));
                simd::_mm_storeu_ps(
                    block.as_mut_ptr().add(index),
                    simd::_mm_mul_ps(samples, gain4),
                );
            }
            index += 4;
        }

        index
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn scale_ramp_avx2(block: &mut [f32], start: f32, step: f32) -> usize {
        let start8 = simd::_mm256_set1_ps(start);
        let step8 = simd::_mm256_set1_ps(step);
        let advance8 = simd::_mm256_set1_ps(8.0);
        let mut lanes = simd::_mm256_set_ps(7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0, 0.0);
        let mut index = 0;

        while index + 8 <= block.len() {
            unsafe {
                let gain = simd::_mm256_add_ps(start8, simd::_mm256_mul_ps(step8, lanes));
                let samples = simd::_mm256_loadu_ps(block.as_ptr().add(index));
                simd::_mm256_storeu_ps(
                    block.as_mut_ptr().add(index),
                    simd::_mm256_mul_ps(samples, gain),
                );
                lanes = simd::_mm256_add_ps(lanes, advance8);
            }
            index += 8;
        }

        index
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn scale_ramp_sse(block: &mut [f32], start: f32, step: f32) -> usize {
        let start4 = simd::_mm_set1_ps(start);
        let step4 = simd::_mm_set1_ps(step);
        let advance4 = simd::_mm_set1_ps(4.0);
        let mut lanes = simd::_mm_set_ps(3.0, 2.0, 1.0, 0.0);
        let mut index = 0;

        while index + 4 <= block.len() {
            unsafe {
                let gain = simd::_mm_add_ps(start4, simd::_mm_mul_ps(step4, lanes));
                let samples = simd::_mm_loadu_ps(block.as_ptr().add(index));
                simd::_mm_storeu_ps(
                    block.as_mut_ptr().add(index),
                    simd::_mm_mul_ps(samples, gain),
                );
                lanes = simd::_mm_add_ps(lanes, advance4);
            }
            index += 4;
        }

        index
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn copy_ramp_avx2(
        output: &mut [f32],
        input: &[f32],
        start: f32,
        step: f32,
    ) -> usize {
        let len = output.len().min(input.len());
        let start8 = simd::_mm256_set1_ps(start);
        let step8 = simd::_mm256_set1_ps(step);
        let advance8 = simd::_mm256_set1_ps(8.0);
        let mut lanes = simd::_mm256_set_ps(7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0, 0.0);
        let mut index = 0;

        while index + 8 <= len {
            unsafe {
                let gain = simd::_mm256_add_ps(start8, simd::_mm256_mul_ps(step8, lanes));
                let samples = simd::_mm256_loadu_ps(input.as_ptr().add(index));
                simd::_mm256_storeu_ps(
                    output.as_mut_ptr().add(index),
                    simd::_mm256_mul_ps(samples, gain),
                );
                lanes = simd::_mm256_add_ps(lanes, advance8);
            }
            index += 8;
        }

        index
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn copy_ramp_sse(
        output: &mut [f32],
        input: &[f32],
        start: f32,
        step: f32,
    ) -> usize {
        let len = output.len().min(input.len());
        let start4 = simd::_mm_set1_ps(start);
        let step4 = simd::_mm_set1_ps(step);
        let advance4 = simd::_mm_set1_ps(4.0);
        let mut lanes = simd::_mm_set_ps(3.0, 2.0, 1.0, 0.0);
        let mut index = 0;

        while index + 4 <= len {
            unsafe {
                let gain = simd::_mm_add_ps(start4, simd::_mm_mul_ps(step4, lanes));
                let samples = simd::_mm_loadu_ps(input.as_ptr().add(index));
                simd::_mm_storeu_ps(
                    output.as_mut_ptr().add(index),
                    simd::_mm_mul_ps(samples, gain),
                );
                lanes = simd::_mm_add_ps(lanes, advance4);
            }
            index += 4;
        }

        index
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn add_ramp_avx2(
        output: &mut [f32],
        input: &[f32],
        start: f32,
        step: f32,
    ) -> usize {
        let len = output.len().min(input.len());
        let start8 = simd::_mm256_set1_ps(start);
        let step8 = simd::_mm256_set1_ps(step);
        let advance8 = simd::_mm256_set1_ps(8.0);
        let mut lanes = simd::_mm256_set_ps(7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0, 0.0);
        let mut index = 0;

        while index + 8 <= len {
            unsafe {
                let gain = simd::_mm256_add_ps(start8, simd::_mm256_mul_ps(step8, lanes));
                let samples = simd::_mm256_loadu_ps(input.as_ptr().add(index));
                let output8 = simd::_mm256_loadu_ps(output.as_ptr().add(index));
                simd::_mm256_storeu_ps(
                    output.as_mut_ptr().add(index),
                    simd::_mm256_add_ps(output8, simd::_mm256_mul_ps(samples, gain)),
                );
                lanes = simd::_mm256_add_ps(lanes, advance8);
            }
            index += 8;
        }

        index
    }

    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn add_ramp_sse(
        output: &mut [f32],
        input: &[f32],
        start: f32,
        step: f32,
    ) -> usize {
        let len = output.len().min(input.len());
        let start4 = simd::_mm_set1_ps(start);
        let step4 = simd::_mm_set1_ps(step);
        let advance4 = simd::_mm_set1_ps(4.0);
        let mut lanes = simd::_mm_set_ps(3.0, 2.0, 1.0, 0.0);
        let mut index = 0;

        while index + 4 <= len {
            unsafe {
                let gain = simd::_mm_add_ps(start4, simd::_mm_mul_ps(step4, lanes));
                let samples = simd::_mm_loadu_ps(input.as_ptr().add(index));
                let output4 = simd::_mm_loadu_ps(output.as_ptr().add(index));
                simd::_mm_storeu_ps(
                    output.as_mut_ptr().add(index),
                    simd::_mm_add_ps(output4, simd::_mm_mul_ps(samples, gain)),
                );
                lanes = simd::_mm_add_ps(lanes, advance4);
            }
            index += 4;
        }

        index
    }
}

#[cfg(target_arch = "aarch64")]
mod neon_kernels {
    use core::arch::aarch64 as simd;

    /// See [`super::x86_kernels::peak_abs_avx2`]; `vabsq_f32` stands in for the
    /// sign mask, and `vmaxvq_f32` for the horizontal fold.
    pub(super) unsafe fn peak_abs(block: &[f32]) -> (usize, f32) {
        let len = block.len();
        let mut index = 0;

        unsafe {
            let mut a0 = simd::vdupq_n_f32(0.0);
            let mut a1 = simd::vdupq_n_f32(0.0);
            let mut a2 = simd::vdupq_n_f32(0.0);
            let mut a3 = simd::vdupq_n_f32(0.0);

            while index + 16 <= len {
                let p = block.as_ptr().add(index);
                a0 = simd::vmaxq_f32(a0, simd::vabsq_f32(simd::vld1q_f32(p)));
                a1 = simd::vmaxq_f32(a1, simd::vabsq_f32(simd::vld1q_f32(p.add(4))));
                a2 = simd::vmaxq_f32(a2, simd::vabsq_f32(simd::vld1q_f32(p.add(8))));
                a3 = simd::vmaxq_f32(a3, simd::vabsq_f32(simd::vld1q_f32(p.add(12))));
                index += 16;
            }

            while index + 4 <= len {
                let v = simd::vld1q_f32(block.as_ptr().add(index));
                a0 = simd::vmaxq_f32(a0, simd::vabsq_f32(v));
                index += 4;
            }

            let wide = simd::vmaxq_f32(simd::vmaxq_f32(a0, a1), simd::vmaxq_f32(a2, a3));
            (index, simd::vmaxvq_f32(wide))
        }
    }

    pub(super) unsafe fn add(output: &mut [f32], input: &[f32]) -> usize {
        let len = output.len().min(input.len());
        let mut index = 0;

        while index + 4 <= len {
            unsafe {
                let output4 = simd::vld1q_f32(output.as_ptr().add(index));
                let input4 = simd::vld1q_f32(input.as_ptr().add(index));
                simd::vst1q_f32(
                    output.as_mut_ptr().add(index),
                    simd::vaddq_f32(output4, input4),
                );
            }
            index += 4;
        }

        index
    }

    pub(super) unsafe fn scale(block: &mut [f32], gain: f32) -> usize {
        let gain4 = simd::vdupq_n_f32(gain);
        let mut index = 0;

        while index + 4 <= block.len() {
            unsafe {
                let samples = simd::vld1q_f32(block.as_ptr().add(index));
                simd::vst1q_f32(
                    block.as_mut_ptr().add(index),
                    simd::vmulq_f32(samples, gain4),
                );
            }
            index += 4;
        }

        index
    }

    pub(super) unsafe fn scale_ramp(block: &mut [f32], start: f32, step: f32) -> usize {
        let start4 = simd::vdupq_n_f32(start);
        let step4 = simd::vdupq_n_f32(step);
        let advance4 = simd::vdupq_n_f32(4.0);
        let lane_values = [0.0, 1.0, 2.0, 3.0];
        let mut lanes = unsafe { simd::vld1q_f32(lane_values.as_ptr()) };
        let mut index = 0;

        while index + 4 <= block.len() {
            unsafe {
                let gain = simd::vaddq_f32(start4, simd::vmulq_f32(step4, lanes));
                let samples = simd::vld1q_f32(block.as_ptr().add(index));
                simd::vst1q_f32(
                    block.as_mut_ptr().add(index),
                    simd::vmulq_f32(samples, gain),
                );
                lanes = simd::vaddq_f32(lanes, advance4);
            }
            index += 4;
        }

        index
    }

    pub(super) unsafe fn copy_ramp(
        output: &mut [f32],
        input: &[f32],
        start: f32,
        step: f32,
    ) -> usize {
        let len = output.len().min(input.len());
        let start4 = simd::vdupq_n_f32(start);
        let step4 = simd::vdupq_n_f32(step);
        let advance4 = simd::vdupq_n_f32(4.0);
        let lane_values = [0.0, 1.0, 2.0, 3.0];
        let mut lanes = unsafe { simd::vld1q_f32(lane_values.as_ptr()) };
        let mut index = 0;

        while index + 4 <= len {
            unsafe {
                let gain = simd::vaddq_f32(start4, simd::vmulq_f32(step4, lanes));
                let samples = simd::vld1q_f32(input.as_ptr().add(index));
                simd::vst1q_f32(
                    output.as_mut_ptr().add(index),
                    simd::vmulq_f32(samples, gain),
                );
                lanes = simd::vaddq_f32(lanes, advance4);
            }
            index += 4;
        }

        index
    }

    pub(super) unsafe fn add_ramp(
        output: &mut [f32],
        input: &[f32],
        start: f32,
        step: f32,
    ) -> usize {
        let len = output.len().min(input.len());
        let start4 = simd::vdupq_n_f32(start);
        let step4 = simd::vdupq_n_f32(step);
        let advance4 = simd::vdupq_n_f32(4.0);
        let lane_values = [0.0, 1.0, 2.0, 3.0];
        let mut lanes = unsafe { simd::vld1q_f32(lane_values.as_ptr()) };
        let mut index = 0;

        while index + 4 <= len {
            unsafe {
                let gain = simd::vaddq_f32(start4, simd::vmulq_f32(step4, lanes));
                let samples = simd::vld1q_f32(input.as_ptr().add(index));
                let output4 = simd::vld1q_f32(output.as_ptr().add(index));
                simd::vst1q_f32(
                    output.as_mut_ptr().add(index),
                    simd::vaddq_f32(output4, simd::vmulq_f32(samples, gain)),
                );
                lanes = simd::vaddq_f32(lanes, advance4);
            }
            index += 4;
        }

        index
    }
}

#[cfg(test)]
mod tests {
    /// The hand-written kernel must agree with the obvious fold exactly. Max is
    /// associative over non-NaN floats, so reassociating it across independent
    /// accumulators cannot change the answer.
    #[test]
    fn peak_abs_matches_the_scalar_fold() {
        fn reference(block: &[f32]) -> f32 {
            block.iter().fold(0.0f32, |peak, s| peak.max(s.abs()))
        }

        // Lengths spanning every vector width and every tail remainder.
        for len in 0..96 {
            let block: Vec<f32> = (0..len)
                .map(|i| ((i as f32 * 0.37).sin() * 0.9) - 0.15)
                .collect();

            assert_eq!(
                super::peak_abs(&block).to_bits(),
                reference(&block).to_bits(),
                "len {len}"
            );
        }

        // A lone spike past the vectorized body, alongside a denormal.
        let mut block = vec![0.0f32; 131];
        block[130] = -0.75;
        block[7] = f32::MIN_POSITIVE / 4.0;
        assert_eq!(super::peak_abs(&block), 0.75);

        assert_eq!(super::peak_abs(&[]), 0.0);
        assert_eq!(super::peak_abs(&[-0.0]), 0.0);
    }

    use super::{add, add_ramp, copy_ramp, scale, scale_ramp};

    fn close(actual: &[f32], expected: &[f32]) {
        assert_eq!(actual.len(), expected.len());

        for (index, (&actual, &expected)) in actual.iter().zip(expected).enumerate() {
            assert!(
                (actual - expected).abs() <= 2.0e-6,
                "sample {index}: expected {expected}, got {actual}"
            );
        }
    }

    #[test]
    fn constant_operations_cover_identity_and_silence() {
        let input = [1.0, -2.0, 3.0, -4.0];

        let mut sum = [10.0; 4];
        add(&mut sum, &input);
        assert_eq!(sum, [11.0, 8.0, 13.0, 6.0]);

        let mut identity = input;
        scale(&mut identity, 1.0);
        assert_eq!(identity, input);

        scale(&mut identity, 0.0);
        assert_eq!(identity, [0.0; 4]);
    }

    #[test]
    fn ramps_keep_the_next_block_endpoint_convention() {
        let mut block = [1.0; 4];
        scale_ramp(&mut block, 0.0, 1.0);
        close(&block, &[0.0, 0.25, 0.5, 0.75]);

        let input = [2.0; 4];
        let mut copied = [0.0; 4];
        copy_ramp(&mut copied, &input, 1.0, 0.0);
        close(&copied, &[2.0, 1.5, 1.0, 0.5]);

        let mut summed = [1.0; 4];
        add_ramp(&mut summed, &input, 0.0, 1.0);
        close(&summed, &[1.0, 1.5, 2.0, 2.5]);
    }

    #[test]
    fn kernels_handle_empty_and_odd_tail_lengths() {
        scale_ramp(&mut [], 0.0, 1.0);
        copy_ramp(&mut [], &[], 0.0, 1.0);
        add_ramp(&mut [], &[], 0.0, 1.0);

        for len in [1, 3, 7, 15, 31, 127, 129] {
            let input = vec![0.5; len];
            let mut output = vec![1.0; len];
            add_ramp(&mut output, &input, 0.25, 0.75);

            for (index, sample) in output.into_iter().enumerate() {
                let gain = 0.25 + (0.75 - 0.25) / len as f32 * index as f32;
                assert!((sample - (1.0 + 0.5 * gain)).abs() <= 2.0e-6);
            }
        }
    }

    #[test]
    fn simd_kernels_match_scalar_oracles_for_all_tail_shapes() {
        const LENGTHS: &[usize] = &[
            0, 1, 3, 4, 7, 8, 15, 16, 31, 32, 127, 128, 129, 255, 8191, 8192,
        ];

        for &len in LENGTHS {
            // Leading/trailing sentinels also exercise unaligned subslices and
            // catch a kernel writing outside its declared range.
            let mut input_storage = vec![1234.5; len + 2];
            let mut output_storage = vec![-4321.5; len + 2];

            for (index, sample) in input_storage[1..len + 1].iter_mut().enumerate() {
                *sample = ((index as f32 * 0.013).sin() + index as f32 * 0.0001) * 0.5;
            }

            for (index, sample) in output_storage[1..len + 1].iter_mut().enumerate() {
                *sample = ((index as f32 * 0.021).cos() - index as f32 * 0.0002) * 0.25;
            }

            let input = &input_storage[1..len + 1];
            let original = output_storage[1..len + 1].to_vec();

            let mut actual = output_storage.clone();
            add(&mut actual[1..len + 1], input);
            let expected: Vec<_> = original
                .iter()
                .zip(input)
                .map(|(&output, &input)| output + input)
                .collect();
            close(&actual[1..len + 1], &expected);
            assert_eq!(actual[0], -4321.5);
            assert_eq!(actual[len + 1], -4321.5);

            let mut actual = output_storage.clone();
            scale(&mut actual[1..len + 1], -0.375);
            let expected: Vec<_> = original.iter().map(|sample| sample * -0.375).collect();
            close(&actual[1..len + 1], &expected);

            let start = -0.25;
            let end = 0.875;
            let step = (end - start) / len.max(1) as f32;

            let mut actual = output_storage.clone();
            scale_ramp(&mut actual[1..len + 1], start, end);
            let expected: Vec<_> = original
                .iter()
                .enumerate()
                .map(|(index, sample)| sample * (start + step * index as f32))
                .collect();
            close(&actual[1..len + 1], &expected);

            let mut actual = output_storage.clone();
            copy_ramp(&mut actual[1..len + 1], input, start, end);
            let expected: Vec<_> = input
                .iter()
                .enumerate()
                .map(|(index, sample)| sample * (start + step * index as f32))
                .collect();
            close(&actual[1..len + 1], &expected);
            assert_eq!(actual[0], -4321.5);
            assert_eq!(actual[len + 1], -4321.5);

            let mut actual = output_storage.clone();
            add_ramp(&mut actual[1..len + 1], input, start, end);
            let expected: Vec<_> = original
                .iter()
                .zip(input)
                .enumerate()
                .map(|(index, (&output, &input))| output + input * (start + step * index as f32))
                .collect();
            close(&actual[1..len + 1], &expected);
            assert_eq!(actual[0], -4321.5);
            assert_eq!(actual[len + 1], -4321.5);
        }
    }
}
