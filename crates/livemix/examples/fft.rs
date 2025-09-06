use anyhow::Result;
use rustfft::FftPlanner;
use rustfft::num_complex::Complex;
use std::f32::consts::PI;

const SAMPLE_RATE: f32 = 44_100.0;
const FREQ: f32 = 500.0;
const N: usize = 4096;

fn main() -> Result<()> {
    // generate a real sine wave and put it in the real part of the complex buffer
    let mut buffer: Vec<Complex<f32>> = (0..N)
        .map(|n| {
            let t = n as f32 / SAMPLE_RATE;
            let sample = (2.0 * PI * FREQ * t).sin(); // amplitude 1.0
            Complex::new(sample, 0.0)
        })
        .collect();

    // plan and run forward FFT
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N);
    fft.process(&mut buffer);

    // rustfft does NOT normalize the transform. divide by N to get physical amplitudes.
    let scale = 1.0 / (N as f32);

    // compute magnitudes and print overview
    let mags: Vec<f32> = buffer
        .iter()
        .map(|c| (c.re * c.re + c.im * c.im).sqrt() * scale)
        .collect();

    // bin frequency helper
    let bin_freq = |k: usize| -> f32 { k as f32 * SAMPLE_RATE / (N as f32) };

    // expected bin for our sine
    let expected_bin = (FREQ * N as f32 / SAMPLE_RATE).round() as usize;

    println!(
        "N = {}, sample_rate = {}, tone = {} Hz",
        N, SAMPLE_RATE, FREQ
    );
    println!(
        "expected bin ~= {} -> {} Hz",
        expected_bin,
        bin_freq(expected_bin)
    );
    println!(
        "magnitude at bin {} = {:.6}, at bin {} (N-{}) = {:.6}",
        expected_bin,
        mags[expected_bin],
        N - expected_bin,
        expected_bin,
        mags[N - expected_bin]
    );
    println!("(For a unit-amplitude sine you should see ~0.5 at each symmetric bin)");

    // show top 6 peaks
    let mut indexed: Vec<(usize, f32)> = mags.iter().copied().enumerate().collect();
    indexed.sort_unstable_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    println!("\nTop peaks:");
    for (i, &(k, mag)) in indexed.iter().take(6).enumerate() {
        println!(
            "{}. bin {}: freq {:.1} Hz  mag {:.6}",
            i + 1,
            k,
            bin_freq(k),
            mag
        );
    }

    Ok(())
}
