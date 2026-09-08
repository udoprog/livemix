//! Explicit measurement of the extra chain boundary scans enabled by a plugin watch.

use super::*;

#[test]
#[ignore = "explicit plugin-editor chain-meter measurement"]
fn measure_chain_end_scans() {
    use std::hint::black_box;
    use std::time::Instant;

    println!("channels,frames,active_chains,min_us,median_us,p95_us,max_us");
    for channels in [1, 2] {
        for frames in [64, 256, 1024, 8192] {
            for chains in [1, 2] {
                let mut input = vec![vec![0.25; frames]; channels];
                let mut output = vec![vec![-0.5; frames]; channels];
                input[0][frames - 1] = -0.75;
                output[0][frames - 1] = 0.875;
                let input = Blocks::new(input.iter_mut().map(Vec::as_mut_slice));
                let output = Blocks::new(output.iter_mut().map(Vec::as_mut_slice));
                let mut meters: Vec<_> = (0..chains).map(|_| ChainMeters::default()).collect();
                let mut times = Vec::with_capacity(100);
                for trial in 0..110 {
                    let start = Instant::now();
                    // Amortize timer overhead; every pair is one active
                    // insertion chain's input and output scan for a block.
                    for _ in 0..8 {
                        for meter in &mut meters {
                            let meter = black_box(meter);
                            meter.read(Direction::Input, black_box(&input));
                            meter.read(Direction::Output, black_box(&output));
                        }
                    }
                    let elapsed = start.elapsed().as_secs_f64() * 1e6 / 8.0;
                    if trial >= 10 {
                        times.push(elapsed);
                    }
                    for meter in &meters {
                        let entering = black_box(meter.levels(Direction::Input));
                        let leaving = black_box(meter.levels(Direction::Output));
                        assert_eq!(entering.left, 0.75);
                        assert_eq!(leaving.left, 0.875);
                        assert_eq!(entering.right, if channels == 2 { 0.25 } else { 0.0 });
                        assert_eq!(leaving.right, if channels == 2 { 0.5 } else { 0.0 });
                    }
                }
                times.sort_by(f64::total_cmp);
                println!(
                    "{channels},{frames},{chains},{:.3},{:.3},{:.3},{:.3}",
                    times[0],
                    (times[49] + times[50]) / 2.0,
                    times[94],
                    times[99]
                );
            }
        }
    }
}
