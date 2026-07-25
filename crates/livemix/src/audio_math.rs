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
