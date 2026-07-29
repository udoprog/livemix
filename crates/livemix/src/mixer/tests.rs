//! Cycle-level tests: a whole `process` call driven over a synthetic transport,
//! asserting on the samples that actually come out.
//!
//! These exist because nothing else covers the mix as a whole. The kernel tests
//! in `audio_math` and the plugin tests check their own arithmetic, but until
//! there was a [`Transport`](super::Transport) there was no way to assert that a
//! fader ramp, a mute fade, a channel map and an insertion point compose into
//! the right block. That composition is exactly what optimization work
//! disturbs.

use api::{ChannelMap, Insertion, Kind, SoloRouting};

use crate::shared::State;

use super::testing::{Availability, Rig, Target};

/// Cycles to run for a meter to release all the way to its silence floor.
///
/// The release is exponential with a 300 ms time constant and a floor at
/// -120 dB, so falling from half scale needs `ln(0.5 / 1e-6) ~= 13.1` time
/// constants. At the 64-frame quantum these tests use, one cycle is 1.33 ms, so
/// that is ~2950 cycles, far more than a gain smoother needs, which is why it
/// has its own count rather than reusing `SETTLE`.
const RELEASE: usize = 4000;

/// Cycles to run for a gain change to settle.
///
/// The smoother closes on its target with a 15 ms time constant and snaps home
/// once within `EPSILON`, so this is comfortably enough for `current` to equal
/// the target *exactly*, which is what lets the assertions below be exact
/// rather than approximate.
const SETTLE: usize = 200;

fn ramp_block(len: usize) -> Vec<f32> {
    (0..len).map(|i| (i as f32 + 1.0) / len as f32).collect()
}

fn settle(rig: &mut Rig) {
    for _ in 0..SETTLE {
        rig.cycle().expect("cycle");
    }
}

/// The simplest whole path: one mono input, through one mono bus, to one mono
/// output, every gain at unity. Nothing should touch the samples at all.
#[test]
fn unity_passthrough_is_bit_exact() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let block = ramp_block(128);
    rig.feed(0, &block);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &block[..]);
}

/// A bus is a mix: two sources land on the same bus channel and are summed.
#[test]
fn bus_sums_its_sources() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .build();

    let a = vec![0.25f32; 64];
    let b = vec![0.5f32; 64];
    rig.feed(0, &a);
    rig.feed(1, &b);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
}

/// With no explicit channel map, a mono source folds onto both sides of a
/// stereo bus rather than only the first.
#[test]
fn mono_source_feeds_both_bus_channels() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Stereo)
        .output(Kind::Stereo)
        .route(0, 0)
        .send(0, 0)
        .build();

    let block = ramp_block(64);
    rig.feed(0, &block);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &block[..]);
    assert_eq!(rig.published(0, 1), &block[..]);
}

/// The other direction: a stereo source summed down to a mono bus is the sum of
/// its sides, not just the left one.
#[test]
fn stereo_source_folds_into_a_mono_bus() {
    let mut rig = Rig::builder()
        .duration(32)
        .input(Kind::Stereo)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let left = vec![0.25f32; 32];
    let right = vec![0.5f32; 32];
    let (l, r) = (rig.input_port(0, 0), rig.input_port(0, 1));
    rig.transport.feed(l, 0, &left);
    rig.transport.feed(r, 0, &right);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.75f32; 32][..]);
}

/// A settled fader is an exact scale: no residual ramp, no drift.
#[test]
fn a_settled_fader_scales_exactly() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.set_gain(Target::Input(0), 0.5);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
}

/// The endpoint convention: `end` belongs to the *next* block, so the first
/// sample of a ramping block carries exactly the previous block's gain. This is
/// what keeps consecutive blocks continuous across the boundary.
#[test]
fn a_fader_ramp_starts_at_the_previous_blocks_gain() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.cycle().expect("settled at unity");
    assert_eq!(rig.published(0, 0)[0], 1.0);

    // One cycle into a move towards silence: the block opens exactly where the
    // last one closed, and is on its way down by the end.
    rig.set_gain(Target::Input(0), 0.0);
    rig.cycle().expect("cycle");

    let out = rig.published(0, 0);
    assert_eq!(out[0], 1.0, "the ramp must open at the previous gain");
    assert!(out[63] < 1.0, "and be on its way down by the end");
    assert!(out[63] > 0.0, "without having stepped to silence");
}

/// Mute is the fader's target rather than a branch over it, so it fades, and
/// then, once the fade has actually landed, it is exactly silent.
#[test]
fn mute_fades_and_then_reaches_exact_silence() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.cycle().expect("cycle");

    rig.set_mute(Target::Input(0), 1.0, true);
    rig.cycle().expect("cycle");

    let out = rig.published(0, 0);
    assert_eq!(out[0], 1.0, "a mute fades rather than stepping");
    assert!(out[63] < 1.0);

    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![0.0f32; 64][..]);
}

/// A pre-fader route takes the signal from ahead of the source fader, so moving
/// that fader does not change what the bus hears.
#[test]
fn a_pre_fader_route_ignores_the_source_fader() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route_at(0, 0, Insertion::PreFader)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.set_gain(Target::Input(0), 0.25);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![1.0f32; 64][..]);
}

/// The same topology tapped after the fader does follow it, which is what makes
/// the two insertion points distinguishable at all.
#[test]
fn a_post_fader_route_follows_the_source_fader() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route_at(0, 0, Insertion::PostFader)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.set_gain(Target::Input(0), 0.25);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);
}

/// Trim sits at the head of the strip, ahead of the fader and of every route,
/// so even a pre-fader route sees it.
#[test]
fn trim_is_applied_ahead_of_every_route() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route_at(0, 0, Insertion::PreFader)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.set_trim(Target::Input(0), 0.5);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
}

/// A flipped channel comes out negated, and it is flipped where the trim is —
/// ahead of the fader — so even a pre-fader route carries it. That is the whole
/// point: what a flip corrects is how this port sums with another one, and a
/// route reading the signal from ahead of the flip is reading the problem.
#[test]
fn polarity_inverts_ahead_of_every_route() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route_at(0, 0, Insertion::PreFader)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![0.5f32; 64]);
    rig.set_polarity(Target::Input(0), 0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![-0.5f32; 64][..]);
}

/// One side of a pair at a time, which is the case a polarity switch exists for:
/// two mics on one source, one of them arriving from a preamp that disagrees.
#[test]
fn polarity_is_per_channel() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Stereo)
        .bus(Kind::Stereo)
        .output(Kind::Stereo)
        .route(0, 0)
        .send(0, 0)
        .build();

    let (l, r) = (rig.input_port(0, 0), rig.input_port(0, 1));
    rig.transport.feed(l, 0, &[0.25; 64]);
    rig.transport.feed(r, 0, &[0.5; 64]);
    rig.set_polarity(Target::Input(0), 1, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);
    assert_eq!(rig.published(0, 1), &vec![-0.5f32; 64][..]);
}

/// The flip ramps rather than stepping. Installing a sign outright is a
/// full-scale discontinuity — the loudest splice there is — so it passes through
/// zero instead, and the first block after the press is somewhere on the way.
#[test]
fn a_flip_ramps_through_zero_rather_than_stepping() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![1.0f32; 64][..]);

    rig.feed(0, &vec![1.0f32; 64]);
    rig.set_polarity(Target::Input(0), 0, true);
    rig.cycle().expect("cycle");

    // Still positive and already falling: one block is nowhere near the whole
    // journey, and nothing has jumped to the other side of zero.
    let first = rig.published(0, 0).to_vec();
    let last = *first.last().expect("a block");
    assert!(last < 1.0, "the flip should have started: {last}");
    assert!(last > -1.0, "the flip should not have arrived: {last}");

    rig.feed(0, &vec![1.0f32; 64]);
    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![-1.0f32; 64][..]);
}

/// An explicit channel map overrides the natural fold: assigning only the left
/// source channel to the bus leaves the right one out entirely.
#[test]
fn an_explicit_channel_map_overrides_the_natural_fold() {
    let map = ChannelMap::default().with(0, 0, true);

    let mut rig = Rig::builder()
        .duration(32)
        .input(Kind::Stereo)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route_map(0, 0, map)
        .send(0, 0)
        .build();

    let (l, r) = (rig.input_port(0, 0), rig.input_port(0, 1));
    rig.transport.feed(l, 0, &[0.25; 32]);
    rig.transport.feed(r, 0, &[0.5; 32]);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.25f32; 32][..]);
}

/// A source that misses its handover cannot be waited for: the block is due
/// now, so it contributes silence and the cycle is counted as an xrun.
#[test]
fn a_missed_delivery_contributes_silence_and_counts_an_xrun() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.mixer.window.input_xruns, 0);

    let port = rig.input_port(0, 0);
    rig.transport.miss(port, 0);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.0f32; 64][..]);
    assert_eq!(rig.mixer.window.input_xruns, 1);
}

/// A source that delivers less than a whole cycle leaves the rest of the block
/// silent rather than stale, and says so.
#[test]
fn a_short_block_leaves_a_silent_tail() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let port = rig.input_port(0, 0);
    rig.transport.feed(port, 0, &[1.0; 16]);
    rig.cycle().expect("cycle");

    let out = rig.published(0, 0);
    assert_eq!(&out[..16], &[1.0f32; 16][..]);
    assert_eq!(&out[16..], &vec![0.0f32; 48][..]);
    assert_eq!(rig.mixer.window.input_size_mismatch, 1);
}

/// An output with no free buffer takes no part in the cycle: nothing is
/// published, and it is counted as an xrun rather than passing silently.
#[test]
fn a_busy_output_publishes_nothing_and_counts_an_xrun() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let out = rig.output_port(0, 0);
    rig.feed(0, &vec![1.0f32; 64]);
    rig.cycle().expect("cycle");
    let published = rig.transport.publishes(out);

    rig.transport.set_availability(out, Availability::Busy);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.publishes(out),
        published,
        "a busy output must not be published to"
    );
    assert_eq!(rig.mixer.window.output_xruns, 1);
}

/// An unnegotiated output is a setup state, not a missed cycle, so it must not
/// be reported as an xrun.
#[test]
fn an_unnegotiated_output_is_not_an_xrun() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let out = rig.output_port(0, 0);
    rig.transport
        .set_availability(out, Availability::Unnegotiated);
    rig.feed(0, &vec![1.0f32; 64]);
    rig.cycle().expect("cycle");

    assert_eq!(rig.mixer.window.output_xruns, 0);
    assert_eq!(rig.mixer.window.output_inactive, 1);
}

/// A cycle the node was not triggered for is not ours to run: nothing is read,
/// nothing is acquired, nothing is published.
#[test]
fn an_untriggered_cycle_does_nothing() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.transport.set_triggered(false);
    rig.cycle().expect("cycle");

    let out = rig.output_port(0, 0);
    assert_eq!(rig.transport.publishes(out), 0);
}

/// The meter follows the signal it is pointed at, and releases when the signal
/// stops rather than holding its last peak.
#[test]
fn the_meter_attacks_and_then_releases() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![0.5f32; 64]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.meter(Target::Input(0)).left, 0.5);

    rig.feed(0, &vec![0.0f32; 64]);

    for _ in 0..RELEASE {
        rig.cycle().expect("cycle");
    }

    assert_eq!(
        rig.meter(Target::Input(0)).left,
        0.0,
        "a meter with nothing feeding it must fall to silence"
    );
}

/// One bus, two destinations: both are handed the same finished mix.
#[test]
fn a_bus_delivers_the_same_mix_to_every_destination() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    let block = ramp_block(64);
    rig.feed(0, &block);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &block[..]);
    assert_eq!(rig.published(1, 0), &block[..]);
}

/// An analyzer is a tap, not a stage: turning it on must not alter a single
/// sample of what the mix produces.
#[test]
fn analysis_does_not_change_the_audio() {
    let block = ramp_block(128);

    let mut plain = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut analyzed = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .analyze(Target::Input(0))
        .analyze(Target::Bus(0))
        .analyze(Target::Output(0))
        .build();

    plain.feed(0, &block);
    analyzed.feed(0, &block);

    for _ in 0..16 {
        plain.cycle().expect("cycle");
        analyzed.cycle().expect("cycle");
    }

    assert_eq!(analyzed.published(0, 0), plain.published(0, 0));
}

/// The filter bank publishes once it has advanced by a whole hop, so a target
/// being fed real audio ends up with a spectrum rather than an empty cell.
#[test]
fn an_analyzed_target_publishes_a_spectrum() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .analyze(Target::Input(0))
        .build();

    // A tone rather than a ramp, so the bank has something with energy in it.
    let block: Vec<f32> = (0..128)
        .map(|i| (i as f32 * core::f32::consts::TAU / 48.0).sin() * 0.5)
        .collect();

    rig.feed(0, &block);

    // The hop is 1024 samples; run comfortably past it.
    for _ in 0..32 {
        rig.cycle().expect("cycle");
    }

    let (mags, channels, bands) = rig.spectrum(Target::Input(0));

    assert!(channels >= 1, "the analyzed channel must be published");
    assert!(bands > 0, "with a band count");
    assert!(
        mags.iter().take(bands).any(|m| *m > 0.0),
        "and some energy in them"
    );
}

/// A target with no analyzer publishes nothing, which is what keeps an
/// un-analyzed mix free of the filter bank entirely.
#[test]
fn an_unanalyzed_target_publishes_no_spectrum() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![0.5f32; 128]);

    for _ in 0..32 {
        rig.cycle().expect("cycle");
    }

    let (_, channels, _) = rig.spectrum(Target::Input(0));
    assert_eq!(channels, 0);
}

/// A chain that is present but transparent must leave the signal alone. This is
/// the control for the two tests below: whatever they show is about where the
/// signal is taken from, not about what the plugin did to it.
#[test]
fn a_transparent_chain_does_not_change_the_signal() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .plugin(Target::Input(0), Insertion::PreFader)
        .plugin(Target::Input(0), Insertion::PostFader)
        .build();

    let block = ramp_block(64);
    rig.feed(0, &block);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &block[..]);
}

/// A pre-fader chain processes in place, so the signal ahead of it would
/// otherwise be lost. It is kept, and a route that taps ahead of the chain
/// reads it rather than whatever the chain produced.
#[test]
fn a_pre_fader_chain_keeps_the_dry_signal_for_pre_fader_routes() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route_at(0, 0, Insertion::PreFader)
        .send(0, 0)
        .plugin(Target::Input(0), Insertion::PreFader)
        .build();

    let block = ramp_block(64);
    rig.feed(0, &block);
    rig.set_gain(Target::Input(0), 0.25);
    settle(&mut rig);

    assert_eq!(
        rig.published(0, 0),
        &block[..],
        "a pre-fader route reads the signal as it arrived"
    );
}

/// The fader is normally folded into each route's gain, because it is never
/// written into a block. A post-fader chain changes that: the faded signal has
/// been materialized for the chain to run over, so a route reading it must not
/// apply the fader a second time.
#[test]
fn a_post_fader_chain_does_not_double_apply_the_fader() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route_at(0, 0, Insertion::PostFaderEffects)
        .send(0, 0)
        .plugin(Target::Input(0), Insertion::PostFader)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.set_gain(Target::Input(0), 0.5);
    settle(&mut rig);

    assert_eq!(
        rig.published(0, 0),
        &vec![0.5f32; 64][..],
        "the fader must be applied exactly once"
    );
}

/// Taking a plugin out of circuit must not step the signal.
///
/// A compressor holding six decibels off a signal is six decibels away from the
/// signal beside it. Switching between them between one sample and the next is
/// a discontinuity, and a discontinuity is a click, which is what bypass used
/// to be before it became a ramp. The makeup cases matter because makeup moves
/// how far apart the two signals are, and so how loud the click was.
#[test]
fn bypassing_a_plugin_crosses_rather_than_steps() {
    for makeup_db in [0.0f32, 6.0, -6.0] {
        let mut rig = Rig::builder()
            .duration(64)
            .input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route_at(0, 0, Insertion::PostFaderEffects)
            .send(0, 0)
            .compressor_with_makeup(Target::Input(0), Insertion::PostFader, makeup_db)
            .build();

        // A constant input, so every step in the output is the plugin's doing
        // rather than the signal's.
        rig.feed(0, &vec![0.5f32; 64]);
        settle(&mut rig);

        let engaged = rig.published(0, 0).to_vec();
        rig.set_builtin_enabled(0, false);
        rig.cycle().expect("cycle");
        let crossing = rig.published(0, 0).to_vec();

        // Nothing jumps at the boundary, and nothing jumps inside the block
        // either: the whole transition is a ramp.
        let boundary = (crossing[0] - engaged[63]).abs();
        assert!(
            boundary <= 1e-3,
            "makeup {makeup_db}: bypass stepped {boundary} at the block boundary"
        );

        let largest = crossing
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(
            largest <= 1e-2,
            "makeup {makeup_db}: bypass stepped {largest} within the block"
        );

        // And it does finish: once the fade has landed the signal is the one
        // that arrived, untouched.
        settle(&mut rig);
        for (index, sample) in rig.published(0, 0).iter().enumerate() {
            assert!(
                (sample - 0.5).abs() <= 1e-4,
                "makeup {makeup_db}: sample {index} settled at {sample}, not the dry signal"
            );
        }
    }
}

/// And the same putting one back in.
#[test]
fn engaging_a_plugin_crosses_rather_than_steps() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route_at(0, 0, Insertion::PostFaderEffects)
        .send(0, 0)
        .compressor_with_makeup(Target::Input(0), Insertion::PostFader, 6.0)
        .build();

    rig.feed(0, &vec![0.5f32; 64]);
    rig.set_builtin_enabled(0, false);
    settle(&mut rig);

    let bypassed = rig.published(0, 0).to_vec();
    rig.set_builtin_enabled(0, true);
    rig.cycle().expect("cycle");
    let crossing = rig.published(0, 0).to_vec();

    let boundary = (crossing[0] - bypassed[63]).abs();
    assert!(boundary <= 1e-3, "engaging stepped {boundary}");

    let largest = crossing
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(
        largest <= 1e-2,
        "engaging stepped {largest} within the block"
    );
}

/// Solo is a cue, not a change to the mix: the monitor carries the soloed strip
/// and everything else goes on exactly as it was.
#[test]
fn a_solo_reaches_the_monitor_and_leaves_the_mix_alone() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    // The second output is where the cue is heard; the first carries the mix.
    rig.set_monitor(1, true);

    let a = vec![0.25f32; 64];
    let b = vec![0.5f32; 64];
    rig.feed(0, &a);
    rig.feed(1, &b);

    // Nothing soloed: both outputs carry the same bus mix.
    rig.cycle().expect("cycle");
    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.75f32; 64][..]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    // The mix is untouched — the soloed input is still feeding the bus — and
    // the monitor has stopped carrying it and carries the cue instead.
    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
    assert_eq!(rig.published(1, 0), &a[..]);
}

/// Two soloed strips are summed into the one cue, which is what makes solo a
/// bus rather than a selection.
#[test]
fn solos_sum_into_one_cue() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.set_monitor(0, true);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    rig.set_solo(Target::Input(0), 1.0, true);
    rig.set_solo(Target::Input(1), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
}

/// Where the cue is taken from is the setting's to decide: a pre-fader cue
/// hears a strip wherever its fader is sitting, which is what makes solo a way
/// of finding a signal.
#[test]
fn a_pre_fader_cue_ignores_the_soloed_faders_position() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.set_monitor(0, true);
    rig.set_solo_insertion(Insertion::PreFader);

    let block = vec![0.5f32; 64];
    rig.feed(0, &block);
    rig.set_solo(Target::Input(0), 0.25, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &block[..]);
}

/// And a post-fader cue hears it as it is being mixed.
#[test]
fn a_post_fader_cue_follows_the_soloed_fader() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.set_monitor(0, true);
    rig.set_solo_insertion(Insertion::PostFaderEffects);

    rig.feed(0, &vec![0.5f32; 64]);
    rig.set_solo(Target::Input(0), 0.25, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.125f32; 64][..]);
}

/// A monitor with nothing soloed is an ordinary output. This is the state the
/// cue has to return to, and the one a suppressed route must not be stuck in.
#[test]
fn releasing_the_last_solo_gives_the_monitor_its_mix_back() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.set_monitor(0, true);
    rig.feed(0, &vec![0.5f32; 64]);

    rig.set_solo(Target::Input(0), 0.25, true);
    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![0.125f32; 64][..]);

    rig.set_solo(Target::Input(0), 0.25, false);
    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![0.125f32; 64][..]);

    // With the solo released the fader is what is being heard, so moving it
    // moves the output — which it would not if the cue were still in circuit.
    rig.set_gain(Target::Input(0), 1.0);
    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
}

/// A DCA multiplies the fader it rides rather than replacing it.
#[test]
fn a_dca_scales_the_fader_it_rides() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.set_gain(Target::Bus(0), 0.5);
    let dca = rig.attach_dca(
        &[Target::Bus(0)],
        State {
            gain: 0.5,
            ..State::default()
        },
    );
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);

    // The bus fader has not moved; the DCA has.
    dca.store(State::default());
    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
}

/// Two DCAs on one strip compose the way stacked faders do.
#[test]
fn two_dcas_on_one_strip_multiply() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    let half = State {
        gain: 0.5,
        ..State::default()
    };

    rig.attach_dca(&[Target::Bus(0)], half);
    rig.attach_dca(&[Target::Bus(0)], half);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);
}

/// Muting a DCA silences everything under it, and reaches exact silence rather
/// than merely approaching it.
#[test]
fn a_muted_dca_silences_what_it_rides() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.attach_dca(
        &[Target::Bus(0)],
        State {
            mute: true,
            ..State::default()
        },
    );
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.0f32; 64][..]);
}

/// "Soloing a DCA is the same as soloing each of its associated buses": the cue
/// carries what is under the DCA, not the DCA itself, which carries nothing.
#[test]
fn soloing_a_dca_solos_what_it_rides() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    rig.set_monitor(1, true);
    rig.set_solo_insertion(Insertion::PreFader);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    // The DCA rides the first input only, and is soloed rather than moved.
    rig.attach_dca(
        &[Target::Input(0)],
        State {
            solo: true,
            ..State::default()
        },
    );
    settle(&mut rig);

    // The mix still holds both; the cue holds only what the DCA rides.
    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.25f32; 64][..]);
}

/// A send carries a solo of its own, heard as the send rather than as its
/// source: the source fader is in it, and so is the send's own.
#[test]
fn a_soloed_send_is_heard_as_the_send() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.set_monitor(0, true);
    rig.set_solo_insertion(Insertion::PostFaderEffects);

    rig.feed(0, &vec![1.0f32; 64]);
    rig.set_gain(Target::Input(0), 0.5);
    rig.set_send_solo(0, 0, 0.5, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);
}

/// A monitor soloed into itself would be a feedback path rather than a cue, so
/// it does not count as anything being soloed at all.
#[test]
fn a_soloed_monitor_does_not_engage_the_cue() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.set_monitor(0, true);
    rig.feed(0, &vec![0.5f32; 64]);
    rig.set_solo(Target::Output(0), 1.0, true);
    settle(&mut rig);

    // Still the mix, not a cue of itself and not silence.
    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
}

/// A mono strip soloed onto a stereo monitor reaches both sides, by the same
/// natural fold every route through a bus takes.
#[test]
fn a_mono_solo_reaches_both_sides_of_a_stereo_monitor() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Stereo)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.set_monitor(0, true);
    rig.set_solo_insertion(Insertion::PreFader);

    let block = vec![0.5f32; 64];
    rig.feed(0, &block);
    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &block[..]);
    assert_eq!(rig.published(0, 1), &block[..]);
}

/// A compressor keyed off another port ducks on that port's signal rather
/// than its own — the whole point of a sidechain, and the thing the audio path
/// has been able to do since it was written without any way to ask for it.
#[test]
fn a_keyed_compressor_ducks_on_the_port_it_is_keyed_off() {
    use std::collections::BTreeMap;

    use api::{ConfigValue, PluginKind};

    use crate::plugins::ConfigKey;

    let settings = |pairs: &[(&str, f64)]| {
        pairs
            .iter()
            .map(|(key, value)| {
                (
                    key.parse::<ConfigKey>().expect("descriptor key"),
                    ConfigValue::Float(*value),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };

    // Input 0 is the programme, input 1 the key. The programme sits well under
    // a threshold it would never trip on its own, so anything that moves it can
    // only have come from the other port.
    let build = || {
        Rig::builder()
            .duration(64)
            .input(Kind::Mono)
            .input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route(0, 0)
            .send(0, 0)
            .build()
    };

    let config = settings(&[
        ("threshold", -30.0),
        ("ratio", 20.0),
        ("attack", 0.1),
        ("release", 5.0),
        ("knee", 0.0),
    ]);

    let programme = vec![0.02f32; 64];
    let key = vec![0.9f32; 64];

    // Keyed, with the loud source present.
    let mut ducked = build();
    ducked.key_builtin(
        Target::Input(0),
        PluginKind::Compressor,
        config.clone(),
        1,
        Insertion::PreFader,
    );
    ducked.feed(0, &programme);
    ducked.feed(1, &key);
    settle(&mut ducked);

    // The same thing with nothing on the key port. Same plugin, same settings,
    // so any difference is the sidechain and nothing else.
    let mut open = build();
    open.key_builtin(
        Target::Input(0),
        PluginKind::Compressor,
        config,
        1,
        Insertion::PreFader,
    );
    open.feed(0, &programme);
    open.feed(1, &vec![0.0f32; 64]);
    settle(&mut open);

    let peak = |block: &[f32]| block.iter().fold(0.0f32, |a, b| a.max(b.abs()));

    let with_key = peak(ducked.published(0, 0));
    let without = peak(open.published(0, 0));

    assert!(
        with_key < without * 0.5,
        "the key did not duck the programme: {with_key} against {without}"
    );

    // And the programme is still audible rather than gated away, which is what
    // separates a duck from a mute.
    assert!(with_key > 0.0, "the programme was silenced outright");
}

/// A key from a port that is never fed is *silence*, not the plugin's own input.
///
/// The bug this pins is the quiet one: if an unresolvable link fell back to
/// internal detection, a compressor keyed off a microphone that is not running
/// would duck on the programme it is sitting on — behaving exactly as though the
/// routing had never been made, and saying nothing about it.
#[test]
fn a_key_from_a_port_that_never_runs_is_silence() {
    use std::collections::BTreeMap;

    use api::{ConfigValue, PluginKind};

    use crate::plugins::ConfigKey;

    let settings = |pairs: &[(&str, f64)]| {
        pairs
            .iter()
            .map(|(key, value)| {
                (
                    key.parse::<ConfigKey>().expect("descriptor key"),
                    ConfigValue::Float(*value),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };

    // A threshold the programme trips on its own, so internal detection is
    // plainly visible in the output and cannot be confused with no plugin.
    let config = settings(&[
        ("threshold", -30.0),
        ("ratio", 20.0),
        ("attack", 0.1),
        ("release", 5.0),
        ("knee", 0.0),
    ]);

    let build = || {
        Rig::builder()
            .duration(64)
            .input(Kind::Mono)
            .input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route(0, 0)
            .send(0, 0)
            .build()
    };

    let programme = vec![0.9f32; 64];
    let peak = |block: &[f32]| block.iter().fold(0.0f32, |a, b| a.max(b.abs()));

    // Input 1 exists but is never fed, so the link cannot be resolved.
    let mut keyed = build();
    keyed.key_builtin(
        Target::Input(0),
        PluginKind::Compressor,
        config.clone(),
        1,
        Insertion::PreFader,
    );
    keyed.feed(0, &programme);
    settle(&mut keyed);

    // The same plugin detecting off its own input, which is what a fallback
    // would silently turn the above into.
    let mut internal = build();
    internal.attach_builtin(
        Target::Input(0),
        PluginKind::Compressor,
        config,
        api::Sidechain::NONE,
    );
    internal.feed(0, &programme);
    settle(&mut internal);

    let with_dead_key = peak(keyed.published(0, 0));
    let detecting_itself = peak(internal.published(0, 0));

    assert!(
        detecting_itself < with_dead_key * 0.9,
        "the programme did not trip the compressor on its own, so this proves nothing: \
         {detecting_itself} against {with_dead_key}"
    );

    // The whole assertion: a dead key leaves the programme alone.
    assert!(
        (with_dead_key - 0.9).abs() < 0.01,
        "a key that cannot be resolved still ducked the programme: {with_dead_key}"
    );
}

/// A pre-fader analyzer keeps reading a muted strip, and a post-fader one does
/// not.
///
/// This is the bug the per-view tap exists for. Mute rides in the fader, so a
/// tap ahead of it is untouched by one — exactly as a pre-fader insert is. The
/// analyzer behind an equalizer reads where the *equalizer* sits, so muting the
/// strip must not blank the picture the band is being dragged over, while the
/// strip's own analyzer, which reads where its meter does, follows the fader
/// down as it always did.
#[test]
fn a_pre_fader_analyzer_survives_a_mute_and_a_post_fader_one_does_not() {
    let tone = |len: usize| -> Vec<f32> {
        (0..len)
            .map(|i| (i as f32 * core::f32::consts::TAU / 48.0).sin() * 0.5)
            .collect()
    };

    // The loudest band, rather than whether anything is non-zero: a filter bank
    // decays exponentially towards its floor, so a tap the mute reached is very
    // quiet rather than exactly silent, and the two are told apart by how far
    // below the other one sits.
    let peak = |mags: &[f32], bands: usize| mags.iter().take(bands).fold(0.0f32, |a, b| a.max(*b));

    let run = |at: Insertion| {
        let mut rig = Rig::builder()
            .duration(128)
            .input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route(0, 0)
            .send(0, 0)
            .build();

        rig.request_tap(Target::Input(0), at);
        rig.feed(0, &tone(128));

        // Muted from the outset, and left long enough for the fade to land and
        // for a bank that was fed during it to decay back to its floor. A bank
        // integrates, so a short run measures the fade rather than the mute.
        rig.set_mute(Target::Input(0), 1.0, true);

        for _ in 0..400 {
            rig.cycle().expect("cycle");
        }

        let (mags, _, bands) = rig.spectrum_at(Target::Input(0), at);
        (mags, bands)
    };

    let (pre, pre_bands) = run(Insertion::PreFader);
    let (post, post_bands) = run(Insertion::PostFaderEffects);

    let pre = peak(&pre, pre_bands);
    let post = peak(&post, post_bands);

    assert!(
        pre > 0.0,
        "a pre-fader analyzer went silent with the fader it sits ahead of"
    );

    assert!(
        post < pre * 0.01,
        "a post-fader analyzer kept reading through a mute: {post} against {pre}"
    );
}

/// A muted strip put on solo is heard on the monitor, and still contributes
/// nothing to the mix.
///
/// Those two halves are the whole of what a cue is for. Muting a channel and
/// then soloing it to hear what is on it is the ordinary way to identify one,
/// so a cue that followed the mute would be silent exactly when it was reached
/// for — while the mix must go on hearing nothing, because the channel really is
/// muted.
///
/// Tapped after the fader, which is the point a mute would otherwise reach. A
/// pre-fader cue never followed one, because mute rides in the fader it sits
/// ahead of.
#[test]
fn a_muted_strip_on_solo_is_heard_on_the_monitor_but_not_in_the_mix() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        // Output 0 carries the cue, output 1 carries the mix.
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    rig.set_monitor(0, true);
    rig.set_solo_insertion(Insertion::PostFader);

    rig.feed(0, &vec![0.5f32; 64]);

    rig.set_state(
        Target::Input(0),
        State {
            mute: true,
            solo: true,
            ..State::default()
        },
    );

    settle(&mut rig);

    let peak = |block: &[f32]| block.iter().fold(0.0f32, |a, b| a.max(b.abs()));

    let cue = peak(rig.published(0, 0));
    let mix = peak(rig.published(1, 0));

    assert!(
        cue > 0.4,
        "a muted strip on solo was not heard on the monitor: {cue}"
    );

    assert!(mix < 1e-4, "a muted strip reached the mix after all: {mix}");
}

/// Told to follow the mute instead, the same cue goes quiet.
///
/// The setting is what makes this a choice rather than livemix's opinion:
/// consoles genuinely disagree about whether a muted channel should be
/// inaudible everywhere, including on the monitor.
#[test]
fn a_cue_told_to_follow_the_mute_does() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.set_monitor(0, true);
    rig.set_solo_insertion(Insertion::PostFader);
    rig.set_solo_ignores_mute(false);

    rig.feed(0, &vec![0.5f32; 64]);

    rig.set_state(
        Target::Input(0),
        State {
            mute: true,
            solo: true,
            ..State::default()
        },
    );

    settle(&mut rig);

    let cue = rig
        .published(0, 0)
        .iter()
        .fold(0.0f32, |a, b| a.max(b.abs()));

    assert!(
        cue < 1e-4,
        "the cue was heard through a mute it was told to follow: {cue}"
    );
}

/// Solo in place, with no monitor anywhere: the soloed strip is heard in the
/// mix and the one beside it is not.
///
/// The case the mode exists for. A desktop user with one pair of speakers and
/// nothing flagged a monitor pressed solo and heard nothing at all, because the
/// cue was delivered only to monitors and there were none.
#[test]
fn in_place_silences_what_was_not_soloed() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .build();

    rig.set_solo_routing(SoloRouting::InPlace);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    // Both are in the mix while nothing is soloed at all.
    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    // Only the soloed one survives — and it is still audible, which is the half
    // of this a dim folded into every stage would have got wrong: the bus and
    // the output carrying it were not soloed either.
    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);
}

/// A solo-safe strip is left standing by an in-place solo it had nothing to do
/// with. Reverb returns and talkback are what it is for.
#[test]
fn a_solo_safe_strip_survives_an_in_place_solo() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .route(2, 0)
        .send(0, 0)
        .build();

    rig.set_solo_routing(SoloRouting::InPlace);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);
    rig.feed(2, &vec![0.125f32; 64]);

    rig.set_solo(Target::Input(0), 1.0, true);
    rig.set_solo_safe(Target::Input(2), 1.0, true);
    settle(&mut rig);

    // The soloed strip and the exempt one; the third is gone.
    assert_eq!(rig.published(0, 0), &vec![0.375f32; 64][..]);
}

/// The dim is a level rather than a switch: told to drop the rest by half, an
/// in-place solo leaves it audible underneath.
///
/// It is also applied exactly once along a path. Folding it into every strip a
/// signal passes would take it at the input, at the send and at the bus, and a
/// dim set to a half would come out an eighth.
#[test]
fn the_dim_attenuates_rather_than_silencing() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .build();

    rig.set_solo_routing(SoloRouting::InPlace);
    rig.set_solo_dim(0.5);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
}

/// In place does not also hijack the monitors. Mode decides one thing or the
/// other; doing both at once is not a coherent answer to "where do I hear it".
#[test]
fn in_place_leaves_a_monitor_carrying_its_own_mix() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    rig.set_monitor(1, true);
    rig.set_solo_routing(SoloRouting::InPlace);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    // Both outputs carry the same thing: the mix, with the solo already in it.
    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.25f32; 64][..]);
}

/// The cue trim scales what a monitor is handed, and nothing else.
#[test]
fn the_cue_level_trims_what_a_monitor_hears() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    rig.set_monitor(1, true);
    rig.set_solo_insertion(Insertion::PreFader);
    rig.set_solo_level(0.5);

    rig.feed(0, &vec![0.5f32; 64]);
    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    // The mix is untouched; the cue arrives at half.
    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.25f32; 64][..]);
}

/// A dim above silence leaves the monitor's own mix under the cue rather than
/// replacing it outright — the other way a console offers to listen.
#[test]
fn a_dimmed_monitor_keeps_its_mix_under_the_cue() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .build();

    rig.set_monitor(0, true);
    rig.set_solo_insertion(Insertion::PreFader);
    rig.set_solo_dim(0.5);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    // Half of the 0.75 mix, plus the whole of the 0.25 cue.
    assert_eq!(rig.published(0, 0), &vec![0.625f32; 64][..]);
}

/// A solo-safe strip is in the cue as well as exempt from the dim: a channel
/// auditioned without its reverb return is not what that channel sounds like.
#[test]
fn a_solo_safe_strip_is_in_the_cue() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .route(2, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    rig.set_monitor(1, true);
    rig.set_solo_insertion(Insertion::PreFader);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);
    rig.feed(2, &vec![0.125f32; 64]);

    rig.set_solo(Target::Input(0), 1.0, true);
    rig.set_solo_safe(Target::Input(2), 1.0, true);
    settle(&mut rig);

    // The mix still holds all three; the cue holds the soloed one and the safe
    // one, and not the third.
    assert_eq!(rig.published(0, 0), &vec![0.875f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.375f32; 64][..]);
}

/// Soloing a bus in place opens what feeds it, rather than silencing the lot.
///
/// The upstream half of the path rule: nothing feeding the bus carries a solo
/// switch of its own, so a dim decided strip by strip would pull every source
/// down and leave the soloed bus with nothing in it.
#[test]
fn soloing_a_bus_in_place_keeps_what_feeds_it() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 1)
        .send(0, 0)
        .send(1, 0)
        .build();

    rig.set_solo_routing(SoloRouting::InPlace);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    rig.set_solo(Target::Bus(0), 1.0, true);
    settle(&mut rig);

    // The first bus and the input feeding it; the second bus's source is gone.
    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);
}

/// One input feeding two buses, soloed into one of them: it stays up, and is
/// cut out of the bus it was not soloed into.
///
/// The downstream half of the same rule, and the case that decides *where* the
/// dim is applied. Cutting at the input would take the soloed send with it;
/// cutting at both would take the dim twice.
#[test]
fn soloing_a_send_cuts_the_other_sends_from_the_same_source() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(0, 1)
        .send(0, 0)
        .send(1, 1)
        .build();

    rig.set_solo_routing(SoloRouting::InPlace);
    rig.set_solo_dim(0.5);

    rig.feed(0, &vec![0.5f32; 64]);

    rig.set_send_state(
        0,
        0,
        State {
            solo: true,
            ..State::default()
        },
    );
    settle(&mut rig);

    // Through the bus it was soloed into, untouched; through the other, dimmed
    // exactly once.
    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.25f32; 64][..]);
}

/// A settings map from descriptor keys, for the plugin tests below.
fn plugin_settings(
    pairs: &[(&str, f64)],
) -> std::collections::BTreeMap<crate::plugins::ConfigKey, api::ConfigValue> {
    pairs
        .iter()
        .map(|(key, value)| {
            (
                key.parse::<crate::plugins::ConfigKey>()
                    .expect("descriptor key"),
                api::ConfigValue::Float(*value),
            )
        })
        .collect()
}

/// A plugin output that is routed reaches the port it names, and one that is not
/// reaches nothing.
///
/// The whole of the output side of sidechain routing, asserted exactly rather
/// than approximately: a reverb's dry output is the signal precisely as it
/// arrived, so a tap of it into an idle output port is the input block and
/// nothing else. That also pins the two things a tap deliberately does *not*
/// pick up on the way — the host strip's fader is downstream of where the tap
/// leaves, and nothing else is mixed into the destination.
#[test]
fn a_tapped_plugin_output_reaches_the_port_it_names() {
    use api::PluginKind;

    // Output 0 carries the ordinary path, so it says whether the strip is still
    // working; output 1 is fed by nothing at all except the tap.
    let build = || {
        Rig::builder()
            .duration(64)
            .input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .output(Kind::Mono)
            .route(0, 0)
            .send(0, 0)
            .build()
    };

    let programme = ramp_block(64);

    // Fully wet, so the main output is plainly not the dry one and a tap that
    // quietly delivered the wrong signal could not pass.
    let config = plugin_settings(&[("mix", 100.0)]);

    let mut tapped = build();
    tapped.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        config.clone(),
        dsp::OUTPUT_MAIN as u8,
        [(dsp::OUTPUT_DRY as u8, 1, ChannelMap::AUTO)],
    );
    tapped.feed(0, &programme);
    settle(&mut tapped);

    assert_eq!(tapped.published(1, 0), &programme[..]);

    // The same plugin with nothing tapped. The output it was reaching is silent,
    // which is what says the delivery is the routing's doing and not something
    // every reverb does.
    let mut untapped = build();
    untapped.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        config,
        dsp::OUTPUT_MAIN as u8,
        [],
    );
    untapped.feed(0, &programme);
    settle(&mut untapped);

    assert_eq!(untapped.published(1, 0), &vec![0.0f32; 64][..]);
}

/// Pointing a slot at another of its outputs changes what the chain carries on
/// with, and nothing else about the strip.
///
/// A reverb at full mix is the case worth asserting on, because the two answers
/// are unmistakable: down the main output the strip carries reverberation alone,
/// and down the dry output it carries exactly what arrived, with a reverb still
/// engaged in front of it.
#[test]
fn a_chain_pointed_at_the_dry_output_carries_it_on() {
    use api::PluginKind;

    let build = || {
        Rig::builder()
            .duration(64)
            .input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route(0, 0)
            .send(0, 0)
            .build()
    };

    let programme = ramp_block(64);
    let config = plugin_settings(&[("mix", 100.0)]);

    let mut dry = build();
    dry.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        config.clone(),
        dsp::OUTPUT_DRY as u8,
        [],
    );
    dry.feed(0, &programme);
    settle(&mut dry);

    assert_eq!(dry.published(0, 0), &programme[..]);

    let mut main = build();
    main.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        config,
        dsp::OUTPUT_MAIN as u8,
        [],
    );
    main.feed(0, &programme);
    settle(&mut main);

    assert_ne!(
        main.published(0, 0),
        &programme[..],
        "a fully wet reverb left the signal untouched, so this proves nothing"
    );
}

/// A tap of output `0` is a direct out: the plugin's main output, taken where it
/// leaves the plugin rather than where it leaves the strip.
///
/// The one output no plugin renders into scratch, because it has already
/// produced it into the block it was handed. Asserted through the fader, which
/// is what makes it a *direct* out: the strip is pulled right down and the tap
/// is unmoved.
#[test]
fn a_direct_out_is_taken_ahead_of_the_strip_fader() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    // Fully dry, so the plugin's main output is the block it was handed and the
    // assertion is exact.
    rig.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        plugin_settings(&[("mix", 0.0)]),
        dsp::OUTPUT_MAIN as u8,
        [(dsp::OUTPUT_MAIN as u8, 1, ChannelMap::AUTO)],
    );

    let programme = ramp_block(64);
    rig.feed(0, &programme);

    rig.set_state(
        Target::Input(0),
        State {
            gain: 0.0,
            ..State::default()
        },
    );
    settle(&mut rig);

    // The mix is gone, and the direct out is exactly what the plugin produced.
    assert_eq!(rig.published(0, 0), &vec![0.0f32; 64][..]);
    assert_eq!(rig.published(1, 0), &programme[..]);
}

/// A bypassed plugin delivers nothing, rather than delivering the last block it
/// rendered for as long as the routing stands.
///
/// The stale-buffer bug, which is invisible while a plugin keeps running: a tap
/// scratch is only ever written when its plugin is run, so a slot taken out of
/// circuit has to stop the delivery rather than leave one cycle's audio looping
/// in the destination.
#[test]
fn a_bypassed_plugin_stops_delivering_its_tap() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        plugin_settings(&[("mix", 0.0)]),
        dsp::OUTPUT_MAIN as u8,
        [(dsp::OUTPUT_MAIN as u8, 1, ChannelMap::AUTO)],
    );

    let programme = ramp_block(64);
    rig.feed(0, &programme);
    settle(&mut rig);

    assert_eq!(rig.published(1, 0), &programme[..]);

    rig.set_attached_builtin_enabled(false);
    settle(&mut rig);

    assert_eq!(rig.published(1, 0), &vec![0.0f32; 64][..]);
}
