//! Cycle-level tests: a whole `process` call driven over a synthetic transport,
//! asserting on the samples that actually come out.

use api::{ChannelMap, Insertion, Kind, SoloRouting};

use crate::shared::State;

use super::PortIndex;
use super::testing::{Availability, Rig, Target};

/// Cycles to run for a meter to release all the way to its silence floor.
const RELEASE: usize = 4000;

/// Cycles to run for a gain change to settle.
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

/// **A direct out needs no bus at all**, and is bit exact through the same path
/// the bus one is.
#[test]
fn a_direct_out_reaches_the_output_without_a_bus() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .build();

    let block = ramp_block(64);
    rig.feed(0, &block);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &block[..]);
}

/// **The source's own fader is what rides a direct out.** There is no second one
/// anywhere, which is the whole reason a direct out is drawn as a tick rather
/// than as a strip.
#[test]
fn a_direct_out_carries_the_source_fader() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.set_gain(Target::Input(0), 0.5);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
}

/// A direct out and a bus feeding the same output are two paths that sum, which
/// is what makes "direct" an addition to the mix rather than a mode of it.
#[test]
fn a_direct_out_sums_with_the_bus_feeding_the_same_output() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Stereo)
        .route(0, 0)
        .send(0, 0)
        .direct(1, 0)
        .build();

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
    assert_eq!(rig.published(0, 1), &vec![0.75f32; 64][..]);
}

/// A map that assigns nothing delivers nothing, which is how the last tick of a
/// direct out unticks it — exactly as it is for a bus destination.
#[test]
fn a_direct_out_that_assigns_nothing_delivers_nothing() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .output(Kind::Mono)
        .direct_map(0, 0, ChannelMap::NONE)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.0f32; 64][..]);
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

/// A flipped channel comes out negated, and it is flipped where the trim is
/// (ahead of the fader), so even a pre-fader route carries it. That is the whole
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
/// full-scale discontinuity, the loudest splice there is, so it passes through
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

/// A source that has nothing to give yet is silent without being an xrun.
#[test]
fn a_source_that_has_not_started_is_inactive_not_an_xrun() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let port = rig.input_port(0, 0);
    rig.transport.inactive(port, 0);
    rig.cycle().expect("cycle");

    // Silence either way; what differs is which counter says so.
    assert_eq!(rig.published(0, 0), &vec![0.0f32; 64][..]);
    assert_eq!(rig.mixer.window.input_xruns, 0);
    assert_eq!(rig.mixer.window.input_inactive, 1);
    assert_eq!(rig.mixer.window.input_size_mismatch, 0);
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
    assert_eq!(rig.mixer.window.input_inactive, 0);
}

/// A source that delivers *more* than a whole cycle is the same disagreement
/// seen from the other side, and is counted the same.
#[test]
fn a_long_block_is_truncated_and_counted() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let port = rig.input_port(0, 0);
    rig.transport.feed(port, 0, &[1.0; 80]);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![1.0f32; 64][..]);
    assert_eq!(rig.mixer.window.input_size_mismatch, 1);
}

/// An empty block is a peer with nothing to say this cycle, not a truncated one.
#[test]
fn an_empty_block_is_inactive_not_a_size_mismatch() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let port = rig.input_port(0, 0);
    rig.transport.feed(port, 0, &[]);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.0f32; 64][..]);
    assert_eq!(rig.mixer.window.input_size_mismatch, 0);
    assert_eq!(rig.mixer.window.input_inactive, 1);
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

/// An output nobody outside has linked is still an output. The bus routed into
/// it reaches it, its strip is walked, and its meter says what it is carrying —
/// the only thing missing is the publish, because there is nobody to publish to.
#[test]
fn an_unlinked_output_is_still_mixed_into() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.unlink(0);
    rig.feed(0, &vec![1.0f32; 64]);
    rig.cycle().expect("cycle");

    assert!(
        rig.meter(Target::Output(0)).left > 0.0,
        "an unlinked output must still meter what is routed into it"
    );

    let out = rig.output_port(0, 0);
    assert_eq!(rig.transport.publishes(out), 0);
    // Nobody is re-reading a stale block, so sitting the publish out is idle
    // rather than unhealthy.
    assert_eq!(rig.mixer.window.output_inactive, 0);
    assert_eq!(rig.mixer.window.output_xruns, 0);
}

/// The one output left out of the cycle is the one that is provably silent:
/// nothing routed into it, nothing tapped at it, no lane playing into it, and
/// nobody outside reading it.
#[test]
fn an_output_nothing_can_reach_is_left_out() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.unlink(0);
    rig.unlink(1);
    rig.feed(0, &vec![1.0f32; 64]);
    rig.cycle().expect("cycle");

    assert!(rig.walked(0), "the bus reaches this one");
    assert!(
        !rig.walked(1),
        "nothing can reach this one, so there is nothing for it to do"
    );
}

/// A lane parked on an unlinked output is a reason to walk it, exactly as it is
/// on an input port: the take is the data source, and it arrives inside livemix
/// rather than over a link.
#[test]
fn a_lane_keeps_an_unlinked_output_in_the_cycle() {
    let mut rig = Rig::builder().duration(64).output(Kind::Mono).build();

    rig.unlink(0);
    rig.cycle().expect("cycle");

    assert!(!rig.walked(0));

    let _lane = rig.play(Target::Output(0), Insertion::PreFader);
    rig.cycle().expect("cycle");

    assert!(
        rig.walked(0),
        "a lane pointed at an output must keep it in the cycle"
    );
}

/// A plugin tap is the third of the three things that can reach an output, so it
/// keeps an unlinked one in the cycle exactly as a bus route and a lane do.
#[test]
fn a_tap_keeps_an_unlinked_output_in_the_cycle() {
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

    // Output 1 is fed by nothing at all except the tap below, and nobody outside
    // reads it either.
    rig.unlink(1);
    rig.cycle().expect("cycle");
    assert!(!rig.walked(1));

    // Fully wet, so the tap of the dry output is plainly the tap rather than
    // whatever the main path happens to carry.
    rig.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        plugin_settings(&[("mix", 100.0)]),
        dsp::OUTPUT_MAIN as u8,
        [(dsp::OUTPUT_DRY as u8, 1, ChannelMap::AUTO)],
    );

    rig.feed(0, &ramp_block(64));
    settle(&mut rig);

    assert!(rig.walked(1));
    assert!(
        rig.meter(Target::Output(1)).left > 0.0,
        "a tap must reach an output nobody has linked"
    );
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

    // The mix is untouched (the soloed input is still feeding the bus), and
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
    // moves the output, which it would not if the cue were still in circuit.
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
/// than its own: the whole point of a sidechain, and the thing the audio path
/// has been able to do since it was written without any way to ask for it.
#[test]
fn a_keyed_compressor_ducks_on_the_port_it_is_keyed_off() {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};

    use crate::plugins::ConfigKey;

    let settings = |pairs: &[(&str, f64)]| {
        pairs
            .iter()
            .map(|(key, value)| {
                (
                    key.parse::<ConfigKey>().expect("descriptor key"),
                    Value::f64(*value),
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
#[test]
fn a_key_from_a_port_that_never_runs_is_silence() {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};

    use crate::plugins::ConfigKey;

    let settings = |pairs: &[(&str, f64)]| {
        pairs
            .iter()
            .map(|(key, value)| {
                (
                    key.parse::<ConfigKey>().expect("descriptor key"),
                    Value::f64(*value),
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

    // Only the soloed one survives, and it is still audible, which is the half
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
/// replacing it outright, the other way a console offers to listen.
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
) -> std::collections::BTreeMap<crate::plugins::ConfigKey, api::Value> {
    pairs
        .iter()
        .map(|(key, value)| {
            (
                key.parse::<crate::plugins::ConfigKey>()
                    .expect("descriptor key"),
                api::Value::f64(*value),
            )
        })
        .collect()
}

/// A plugin output that is routed reaches the port it names, and one that is not
/// reaches nothing.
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

/// Every output an effect actually renders reads what it is producing.
#[test]
fn an_effects_outputs_read_what_they_are_producing() {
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

    // Fully wet, and the dry output tapped: two of the three are rendered, and
    // the third is not asked for by anything.
    rig.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        plugin_settings(&[("mix", 100.0)]),
        dsp::OUTPUT_MAIN as u8,
        [(dsp::OUTPUT_DRY as u8, 1, ChannelMap::AUTO)],
    );

    rig.feed(0, &ramp_block(64));
    settle(&mut rig);

    // The main output is the block the plugin processed in place, so it reads
    // whatever the reverb is handing the chain.
    assert!(
        rig.plugin_meter(dsp::OUTPUT_MAIN as u8).left > 0.0,
        "an effect's main output read nothing while it was processing"
    );

    // And the dry, which is rendered because it is tapped, reads the signal as
    // it arrived — the ramp's own peak.
    assert!(
        (rig.plugin_meter(dsp::OUTPUT_DRY as u8).left - 1.0).abs() < 0.01,
        "the dry output read {} rather than the block it was handed",
        rig.plugin_meter(dsp::OUTPUT_DRY as u8).left
    );

    // The wet is neither carried on with nor tapped, so nothing renders it and
    // there is nothing for it to be reading.
    assert_eq!(rig.plugin_meter(dsp::OUTPUT_WET as u8).left, 0.0);
}

/// An output nothing routes still reads while something is watching it.
#[test]
fn a_watched_output_reads_without_being_routed() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    // Fully wet, main output carried on, nothing tapped: neither the dry nor
    // the wet is asked for by anything in the mix.
    rig.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        plugin_settings(&[("mix", 100.0)]),
        dsp::OUTPUT_MAIN as u8,
        [],
    );

    rig.feed(0, &ramp_block(64));
    settle(&mut rig);

    assert_eq!(rig.plugin_meter(dsp::OUTPUT_DRY as u8).left, 0.0);
    assert_eq!(rig.plugin_meter(dsp::OUTPUT_WET as u8).left, 0.0);

    // Watched, both are rendered: the dry reads the block as it arrived, and
    // the wet reads the reverberation it is producing.
    rig.watch_attached_outputs(true);
    rig.feed(0, &ramp_block(64));
    settle(&mut rig);

    assert!(
        (rig.plugin_meter(dsp::OUTPUT_DRY as u8).left - 1.0).abs() < 0.01,
        "a watched dry output read {} rather than the block it was handed",
        rig.plugin_meter(dsp::OUTPUT_DRY as u8).left
    );
    assert!(
        rig.plugin_meter(dsp::OUTPUT_WET as u8).left > 0.0,
        "a watched wet output read nothing while the reverb was producing"
    );

    // And the ask ends with the view: nothing renders the outputs any more, so
    // the meters run down instead of holding a reading of a signal that is
    // still being produced but no longer being watched.
    rig.watch_attached_outputs(false);

    let held = rig.plugin_meter(dsp::OUTPUT_DRY as u8).left;
    rig.feed(0, &ramp_block(64));
    settle(&mut rig);

    assert!(
        rig.plugin_meter(dsp::OUTPUT_DRY as u8).left < held * 0.9,
        "an unwatched output went on being rendered"
    );
}

/// A slot the chain does not carry on with leaves the strip carrying what it was
/// carrying, and still delivers everywhere it is tapped.
#[test]
fn a_slot_out_of_the_chain_leaves_the_strip_alone_and_still_delivers() {
    use api::PluginKind;

    // Output 0 carries the ordinary path, so it says what the strip came out
    // with; output 1 is fed by nothing except the tap.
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
    let config = plugin_settings(&[("mix", 100.0)]);

    let mut sent = build();
    sent.tap_builtin_out_of_chain(
        Target::Input(0),
        PluginKind::Reverb,
        config.clone(),
        dsp::OUTPUT_MAIN as u8,
        [(dsp::OUTPUT_DRY as u8, 1, ChannelMap::AUTO)],
    );
    sent.feed(0, &programme);
    settle(&mut sent);

    // The strip carries what it was carrying, exactly.
    assert_eq!(sent.published(0, 0), &programme[..]);

    // And the plugin ran: what it was tapped for is still delivered.
    assert_eq!(sent.published(1, 0), &programme[..]);

    // The same plugin *in* the chain, which is the contrast that says the first
    // assertion is about this setting and not about a reverb that does nothing.
    let mut inserted = build();
    inserted.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        config,
        dsp::OUTPUT_MAIN as u8,
        [(dsp::OUTPUT_DRY as u8, 1, ChannelMap::AUTO)],
    );
    inserted.feed(0, &programme);
    settle(&mut inserted);

    assert_ne!(inserted.published(0, 0), &programme[..]);
}

/// Pointing a slot at another of its outputs changes what the chain carries on
/// with, and nothing else about the strip.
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

/// A tap of output `0` leaves the strip where the *plugin* is rather than where
/// the strip ends, so the fader never reaches it.
#[test]
fn a_tap_of_the_main_output_is_taken_ahead_of_the_strip_fader() {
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

/// A track captures what actually arrived at the point it taps.
#[test]
fn a_track_captures_the_point_it_taps() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut taken = rig.record(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, true);

    let block = ramp_block(128);
    rig.feed(0, &block);
    rig.cycle().expect("cycle");

    let mut out = vec![0.0f32; 128];
    assert_eq!(taken.drain(&mut out), 128);
    assert_eq!(out, block);
}

/// Nothing is captured while the tape is not rolling, however armed everything
/// is. Arming says *what* would be recorded; the transport says *when*.
#[test]
fn a_stopped_transport_captures_nothing() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let taken = rig.record(Target::Input(0), Insertion::PreFader);

    // Rolling, but not recording.
    rig.set_transport(true, false);
    rig.feed(0, &ramp_block(128));
    rig.cycle().expect("cycle");

    assert_eq!(taken.available(), 0);
}

/// A track plays back into the point it taps, so everything downstream of that
/// point acts on it — here, the fader and the bus below an input port.
#[test]
fn a_track_plays_into_the_point_it_taps() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, false);

    let take = ramp_block(128);
    assert!(feed.write(&[&take], 128));

    // Nothing is fed into the port, so what leaves is the take alone — which is
    // what says it went in at the head of the strip and travelled the whole way
    // down it.
    rig.cycle().expect("cycle");
    assert_eq!(rig.published(0, 0), &take[..]);
}

/// **The head of the strip happens first, and `PreFader` is after it.**
#[test]
fn a_pre_fader_take_is_played_in_past_the_head_of_the_strip() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, false);
    rig.set_trim(Target::Input(0), 0.5);
    rig.set_polarity(Target::Input(0), 0, true);

    let take = vec![0.5f32; 128];

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take], 128);
        rig.cycle().expect("cycle");
    }

    assert_eq!(
        rig.published(0, 0),
        &take[..],
        "neither the trim nor the flip is applied to what is played in past them"
    );
}

/// The other half of the same rule: a take recorded at `PreFader` holds the head
/// of the strip, because the point is after it.
#[test]
fn a_pre_fader_take_is_recorded_through_the_head_of_the_strip() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut taken = rig.record(Target::Input(0), Insertion::PreFader);
    let block = ramp_block(128);
    rig.feed(0, &block);
    rig.set_trim(Target::Input(0), 0.5);
    settle(&mut rig);

    // Only now, so that everything drained below was captured with the trim
    // fully in force rather than partway through its ramp.
    rig.set_transport(true, true);
    rig.cycle().expect("cycle");

    let trimmed = block.iter().map(|s| s * 0.5).collect::<Vec<_>>();

    let mut out = vec![0.0f32; 128];
    assert_eq!(taken.drain(&mut out), 128);
    assert_eq!(
        out, trimmed,
        "the take holds the trim it was recorded through"
    );

    // And what left the desk is the same signal, which is what says the take is
    // the strip as everything downstream of the trim sees it.
    assert_eq!(rig.published(0, 0), &trimmed[..]);
}

/// Balance is the head of the strip too, so a stereo take played in at
/// `PreFader` is past it as well.
#[test]
fn balance_does_not_place_a_pre_fader_take() {
    let mut rig = Rig::builder()
        .input(Kind::Stereo)
        .bus(Kind::Stereo)
        .output(Kind::Stereo)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, false);

    // Hard left, which would pull the right channel out from under the take if
    // the take were ahead of it.
    rig.set_balance(Target::Input(0), -1.0);

    let take = vec![0.5f32; 128];

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take, &take], 128);
        rig.cycle().expect("cycle");
    }

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 128][..]);
    assert_eq!(rig.published(0, 1), &vec![0.5f32; 128][..]);
}

/// **A track never records itself.**
#[test]
fn a_track_does_not_record_its_own_playback() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut taken = rig.record(Target::Input(0), Insertion::PreFader);
    let mut feed = rig.play(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, true);

    // Something on the wire, and something on the tape, at the same point.
    let live = vec![0.25f32; 128];
    let take = vec![0.5f32; 128];

    rig.feed(0, &live);
    assert!(feed.write(&[&take], 128));
    rig.cycle().expect("cycle");

    // What was captured is what arrived, not what arrived plus what was played.
    let mut out = vec![0.0f32; 128];
    assert_eq!(taken.drain(&mut out), 128);
    assert_eq!(out, live);

    // And the playback did happen: it is in what left the mixer, summed with
    // the live signal.
    assert_eq!(rig.published(0, 0), &vec![0.75f32; 128][..]);
}

/// **A take played in past the fader is heard downstream, chain or no chain.**
#[test]
fn a_take_played_in_after_the_effects_is_heard_with_no_effects_there() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        // The point a send actually defaults to (`Insertion::default`), which
        // the rig's own `route` does not use: it taps `PostFader`, and a take
        // played in *after* that is correctly not heard by it.
        .route_at(0, 0, Insertion::PostFaderEffects)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PostFaderEffects);
    rig.set_transport(true, false);

    let take = vec![0.5f32; 128];

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take], 128);
        rig.cycle().expect("cycle");
    }

    assert_eq!(rig.published(0, 0), &take[..]);
}

/// The same on an output port, which is where it matters most: a track on one
/// *defaults* to this point, so a take that is inaudible here is inaudible in
/// the ordinary case rather than an unusual one.
#[test]
fn a_take_played_in_after_an_outputs_effects_is_heard() {
    let mut rig = Rig::builder().output(Kind::Mono).build();

    let mut feed = rig.play(Target::Output(0), Insertion::PostFaderEffects);
    rig.set_transport(true, false);

    let take = vec![0.5f32; 128];

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take], 128);
        rig.cycle().expect("cycle");
    }

    assert_eq!(rig.published(0, 0), &take[..]);
}

/// And on a bus, whose four points are all materialized.
#[test]
fn a_take_played_in_after_a_buss_effects_is_heard() {
    let mut rig = Rig::builder()
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Bus(0), Insertion::PostFaderEffects);
    rig.set_transport(true, false);

    let take = vec![0.5f32; 128];

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take], 128);
        rig.cycle().expect("cycle");
    }

    assert_eq!(rig.published(0, 0), &take[..]);
}

/// **A lane's mute is the lane's own**, and it silences what the lane plays
/// without touching the strip it plays into.
#[test]
fn a_muted_lane_plays_nothing() {
    let mut rig = Rig::builder().output(Kind::Mono).build();

    let mut feed = rig.play(Target::Output(0), Insertion::PostFaderEffects);
    rig.set_transport(true, false);

    let take = vec![0.5f32; 128];

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take], 128);
        rig.cycle().expect("cycle");
    }

    assert_eq!(rig.published(0, 0), &take[..], "the lane is heard");

    rig.lane_state(0, true, false);

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take], 128);
        rig.cycle().expect("cycle");
    }

    assert_eq!(
        rig.published(0, 0),
        &vec![0.0f32; 128][..],
        "a muted lane plays nothing"
    );
}

/// **Soloing a lane is muting the other lanes**, and that is the whole of what
/// it means: it never reaches the desk's own solo, which is a question asked of
/// strips and carries dim, cue and solo safe with it.
#[test]
fn soloing_a_lane_silences_the_others() {
    let mut rig = Rig::builder().output(Kind::Mono).build();

    let mut first = rig.play(Target::Output(0), Insertion::PostFaderEffects);
    let mut second = rig.play(Target::Output(0), Insertion::PostFaderEffects);
    rig.set_transport(true, false);

    let one = vec![0.25f32; 128];
    let two = vec![0.5f32; 128];

    let run = |rig: &mut Rig, first: &mut _, second: &mut _| {
        for _ in 0..SETTLE {
            let _ = crate::tracks::Producer::write(first, &[&one], 128);
            let _ = crate::tracks::Producer::write(second, &[&two], 128);
            rig.cycle().expect("cycle");
        }
    };

    run(&mut rig, &mut first, &mut second);

    assert_eq!(
        rig.published(0, 0),
        &vec![0.75f32; 128][..],
        "both lanes are heard"
    );

    rig.lane_state(0, false, true);
    run(&mut rig, &mut first, &mut second);

    assert_eq!(
        rig.published(0, 0),
        &vec![0.25f32; 128][..],
        "only the soloed lane is heard"
    );

    // And a lane both muted and soloed is muted, the same way round a strip
    // answers it — which with nothing else soloed leaves the desk silent.
    rig.lane_state(0, true, true);
    run(&mut rig, &mut first, &mut second);

    assert_eq!(
        rig.published(0, 0),
        &vec![0.0f32; 128][..],
        "mute wins over solo"
    );
}

/// **A route hears a take played in at or before its own tap, and not after.**
#[test]
fn a_route_does_not_hear_a_take_played_in_past_its_own_tap() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route_at(0, 0, Insertion::PostFader)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PostFaderEffects);
    rig.set_transport(true, false);

    let take = vec![0.5f32; 128];

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take], 128);
        rig.cycle().expect("cycle");
    }

    assert_eq!(rig.published(0, 0), &vec![0.0f32; 128][..]);
}

/// **And the strip's own meter moves the whole time it is doing so**, which is
/// what makes the rule above read as a fault rather than as a rule.
#[test]
fn a_take_past_a_sends_tap_moves_the_meter_and_not_the_bus() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        // Where a send made before `Insertion`'s default moved still sits.
        .route_at(0, 0, Insertion::PostFader)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PostFaderEffects);
    rig.set_transport(true, false);

    let take = vec![0.5f32; 128];

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take], 128);
        rig.cycle().expect("cycle");
    }

    assert_eq!(
        rig.published(0, 0),
        &vec![0.0f32; 128][..],
        "the send reads before the take is injected, so the bus carries nothing"
    );

    assert!(
        rig.meter(Target::Input(0)).peak() > 0.0,
        "and the strip's own meter, which taps where the take lands, is reading it"
    );
}

/// **A lane records on its own arm, with no second flag to agree.**
#[test]
fn a_lane_records_on_its_own_arm() {
    let mut rig = Rig::builder().input(Kind::Mono).build();

    let mut taken = rig.record(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, true);

    let live = vec![0.25f32; 128];
    rig.feed(0, &live);
    rig.cycle().expect("cycle");

    let mut out = vec![0.0f32; 128];
    assert_eq!(taken.drain(&mut out), 128);
    assert_eq!(out, live);
}

/// **A take plays into a port with nothing patched to it.**
#[test]
fn a_take_plays_into_a_port_the_graph_never_visits() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PreFader);

    // Nothing is patched to it, which is how a channel kept for playing takes
    // back on differs from one being recorded through.
    rig.unplug(0);
    rig.set_transport(true, false);

    let take = vec![0.5f32; 128];
    assert!(feed.write(&[&take], 128));
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 128][..]);
}

/// And an output port with nothing routed into it.
#[test]
fn a_take_plays_into_an_output_nothing_is_routed_to() {
    let mut rig = Rig::builder().output(Kind::Mono).build();

    let mut feed = rig.play(Target::Output(0), Insertion::PreFader);
    rig.set_transport(true, false);

    let take = vec![0.5f32; 128];
    assert!(feed.write(&[&take], 128));
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 128][..]);
}

/// The same for a bus nothing feeds.
#[test]
fn a_take_plays_into_a_bus_nothing_feeds() {
    let mut rig = Rig::builder()
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Bus(0), Insertion::PreFader);
    rig.set_transport(true, false);

    let take = vec![0.5f32; 128];
    assert!(feed.write(&[&take], 128));
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 128][..]);
}

/// **Two lanes tapping two strips each play into their own.**
#[test]
fn each_lane_plays_into_the_strip_it_taps() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .build();

    let mut first = rig.play(Target::Input(0), Insertion::PreFader);
    let mut second = rig.play(Target::Input(1), Insertion::PreFader);
    rig.set_transport(true, false);

    // Only the second lane has anything on it, which is the take having been
    // moved there: what leaves the mixer has to be the second port's signal.
    let take = vec![0.5f32; 128];
    assert!(second.write(&[&take], 128));
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 128][..]);

    // And the other way round, so the assertion above is not simply "the mixer
    // sums everything it is given".
    let take = vec![0.25f32; 128];
    assert!(first.write(&[&take], 128));
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.25f32; 128][..]);
}

/// A track playing past the fader is not then scaled by it.
#[test]
fn a_take_played_after_the_fader_is_not_faded_again() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PostFader);
    rig.set_transport(true, false);

    // The strip is pulled right down. Anything ahead of the fader would be
    // silenced by it; anything after it is not.
    rig.set_gain(Target::Input(0), 0.0);
    settle(&mut rig);

    let take = vec![0.5f32; 128];

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take], 128);
        rig.cycle().expect("cycle");
    }

    assert_eq!(rig.published(0, 0), &take[..]);
}

/// **A lane with nothing to play is not starving.**
#[test]
fn a_lane_waiting_for_the_disk_is_not_an_xrun() {
    let mut rig = Rig::builder().output(Kind::Mono).build();

    let mut feed = rig.play(Target::Output(0), Insertion::PreFader);
    rig.set_transport(true, false);

    // Nothing has ever been written to it, which is where every lane starts.
    for _ in 0..8 {
        rig.cycle().expect("cycle");
    }

    assert_eq!(
        rig.mixer.playbacks.starved(),
        0,
        "an empty lane is silence, not a fault"
    );

    // Once it has played something, a ring that then runs dry *is* late.
    let take = vec![0.5f32; 128];
    assert!(feed.write(&[&take], 128));
    rig.cycle().expect("cycle");
    rig.cycle().expect("cycle");

    assert!(rig.mixer.playbacks.starved() > 0, "and now it is");
}

/// **A lane has no mute of its own — the strip it taps does.**
#[test]
fn muting_the_tapped_strip_silences_what_a_lane_plays() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, false);
    rig.set_mute(Target::Input(0), 1.0, true);

    let take = vec![0.5f32; 128];

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take], 128);
        rig.cycle().expect("cycle");
    }

    assert_eq!(rig.published(0, 0), &vec![0.0f32; 128][..]);
}

/// A block the disk side did not take is reported as an xrun, on the same window
/// as every other fault. The mix is untouched: the callback never waits.
#[test]
fn a_dropped_block_is_counted_as_an_xrun() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    // Held rather than read, which is what a writer that has stopped running
    // looks like from this end.
    let _taken = rig.record(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, true);

    let block = ramp_block(128);

    // The ring is rounded up to a power of two covering `RING_SECONDS`, so this
    // is comfortably past whatever that rounding landed on.
    for _ in 0..(48_000 * (crate::tracks::RING_SECONDS + 2) / 128) {
        rig.feed(0, &block);
        rig.cycle().expect("cycle");
    }

    assert!(
        rig.mixer.window.track_overruns > 0,
        "a full ring should report dropped blocks"
    );

    // And the mix carried on regardless, which is the whole point.
    assert_eq!(rig.published(0, 0), &block[..]);
}

/// **A seek empties what was read ahead.**
#[test]
fn a_seek_throws_away_what_was_read_ahead() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, false);

    // Audio for where the playhead used to be.
    let stale = vec![0.5f32; 128];
    assert!(feed.write(&[&stale], 128));
    assert!(feed.write(&[&stale], 128));

    rig.seek();

    // The cycle a seek is adopted on plays nothing — there is nothing yet from
    // the new position — and it is the cycle the stale audio goes in.
    rig.cycle().expect("cycle");
    assert_eq!(rig.published(0, 0), &vec![0.0f32; 128][..]);

    // And the next cycle plays nothing either, rather than the audio from
    // before the seek that was still sitting in the ring.
    rig.cycle().expect("cycle");
    assert_eq!(rig.published(0, 0), &vec![0.0f32; 128][..]);

    // What the disk side puts in *after* the seek is what plays.
    let fresh = vec![0.25f32; 128];
    assert!(feed.write(&[&fresh], 128));

    rig.cycle().expect("cycle");
    assert_eq!(rig.published(0, 0), &fresh[..]);
}

/// The same, for a seek made while the transport is stopped — which is the
/// commonest one there is: drag the playhead, then press play.
#[test]
fn a_seek_while_stopped_throws_away_what_was_read_ahead() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PreFader);

    // Stopped, and topped up against the playhead — which is what the disk side
    // does while stopped so that play is immediate.
    rig.set_transport(false, false);
    assert!(feed.write(&[&vec![0.5f32; 128]], 128));
    rig.cycle().expect("cycle");

    rig.seek();

    // Still stopped. This is the cycle that has to notice.
    rig.cycle().expect("cycle");

    rig.set_transport(true, false);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published(0, 0),
        &vec![0.0f32; 128][..],
        "pressing play after a seek must not start with the audio from before it"
    );
}

/// **Every one of an output port's four points plays a take.**
#[test]
fn every_point_on_an_output_port_plays_a_take() {
    for at in Insertion::ALL {
        let mut rig = Rig::builder().output(Kind::Mono).build();

        let mut feed = rig.play(Target::Output(0), at);
        rig.set_transport(true, false);

        let take = vec![0.5f32; 128];

        for _ in 0..SETTLE {
            let _ = feed.write(&[&take], 128);
            rig.cycle().expect("cycle");
        }

        assert_eq!(rig.published(0, 0), &take[..], "an output port at {at:?}");
    }
}

/// And every one of an input port's, heard through the bus below it.
#[test]
fn every_point_on_an_input_port_plays_a_take() {
    for at in Insertion::ALL {
        let mut rig = Rig::builder()
            .input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route_at(0, 0, Insertion::PostFaderEffects)
            .send(0, 0)
            .build();

        let mut feed = rig.play(Target::Input(0), at);
        rig.set_transport(true, false);

        let take = vec![0.5f32; 128];

        for _ in 0..SETTLE {
            let _ = feed.write(&[&take], 128);
            rig.cycle().expect("cycle");
        }

        assert_eq!(rig.published(0, 0), &take[..], "an input port at {at:?}");
    }
}

/// And every one of a bus's, whose four points are all materialized.
#[test]
fn every_point_on_a_bus_plays_a_take() {
    for at in Insertion::ALL {
        let mut rig = Rig::builder()
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .send(0, 0)
            .build();

        let mut feed = rig.play(Target::Bus(0), at);
        rig.set_transport(true, false);

        let take = vec![0.5f32; 128];

        for _ in 0..SETTLE {
            let _ = feed.write(&[&take], 128);
            rig.cycle().expect("cycle");
        }

        assert_eq!(rig.published(0, 0), &take[..], "a bus at {at:?}");
    }
}

/// **Two devices into one channel sum, they do not take turns.**
#[test]
fn two_devices_on_one_input_channel_are_summed() {
    let mut rig = Rig::builder()
        .duration(8)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    let first = rig.input_port(0, 0);

    // A second transport port carrying the same strip channel, which is what a
    // second endpoint patched to it produces.
    let second = first + 8;
    let slot = rig.mixer.input_channels.get(PortIndex::new(first as u32));
    let (slot, channel) = slot.expect("the rig's own port should be registered");

    rig.mixer
        .input_channels
        .insert(PortIndex::new(second as u32), slot, channel);

    // The format is what decides whether a port is read at all.
    rig.mixer.set_format(
        api::Direction::Input,
        PortIndex::new(second as u32),
        Some(super::Format::Audio { rate: 48_000 }),
    );

    let a = [1.0f32; 8];
    let b = [0.25f32; 8];

    rig.transport.feed(first, 0, &a);
    rig.transport.feed(second, 0, &b);
    rig.cycle().expect("cycle");

    // Straight through a unity fader, so what leaves is what arrived: both.
    assert_eq!(rig.published(0, 0), &[1.25f32; 8][..]);
}

/// **A MIDI channel routes through a whole cycle**, on the same four phases the
/// audio one does and with none of its arithmetic.
#[test]
fn a_midi_direct_out_carries_its_messages_through_a_cycle() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.transport.feed_events(
        0,
        0,
        &[
            (0, &[0x90, 60, 100]),
            (32, &[0xb0, 7, 64]),
            (48, &[0x80, 60, 0]),
        ],
    );

    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [
            (0, vec![0x90, 60, 100]),
            (32, vec![0xb0, 7, 64]),
            (48, vec![0x80, 60, 0]),
        ],
        "what arrived is what left, at the offsets it arrived at"
    );

    // And a cycle with nothing in it publishes nothing, rather than repeating
    // what the last one carried. A note played once is played once.
    rig.transport.feed_events(0, 0, &[]);
    rig.cycle().expect("cycle");
    assert!(rig.transport.published_events(0).is_empty());
}

/// **What the control plane queues for a controller leaves on the next cycle**,
/// and `tell` says so.
#[test]
fn a_feedback_message_reaches_the_port_it_was_told_on() {
    let mut rig = Rig::builder().duration(64).midi_output().build();

    assert!(
        rig.tell(0, &[0xb0, 7, 64]),
        "a port that carries events accepts a message for it"
    );

    rig.cycle().expect("cycle");

    assert_eq!(rig.transport.published_events(0), [(0, vec![0xb0, 7, 64])]);
    assert_eq!(rig.mixer.window.output_events_dropped, 0);
}

/// **A feedback message too large to ever send is refused, and counted.**
///
/// Both halves used to be wrong, and the first is the one that is audible.
/// `tell` returned `true` whatever the queue did with the message, so
/// `audio::control` recorded the fader as sitting where it had never been told
/// to sit (`feedback.told.insert(id, value)` runs on a yes) and never told it
/// again — word for word the failure `tell`'s own comment says its return value
/// exists to prevent. The second half is that the refusal left a count in the
/// `told` queue that nothing ever read, so a message the desk was handed and
/// never sent was invisible in `output_events_dropped`, which is defined as
/// exactly that.
#[test]
fn a_feedback_message_too_large_to_send_is_refused_and_counted() {
    let mut rig = Rig::builder().duration(64).midi_output().build();

    let huge = vec![0u8; super::events::EVENT_BYTES + 1];

    assert!(
        !rig.tell(0, &huge),
        "a message no buffer could ever hold must be refused, so the caller \
         does not record it as sent"
    );

    rig.cycle().expect("cycle");

    assert_eq!(
        rig.mixer.window.output_events_dropped, 1,
        "and the desk says it gave up on one"
    );
    assert_eq!(rig.transport.publishes(0), 0, "nothing went out");

    // Counted once, not once per cycle for the rest of the process: the queue
    // that held the count is asked and reset in the same pass.
    rig.cycle().expect("cycle");
    assert_eq!(rig.mixer.window.output_events_dropped, 1);
}

/// **A MIDI port with nothing to say hands its buffer straight back**, rather
/// than publishing a sequence carrying no messages.
///
/// An empty publish is not free and is not harmless. It costs a buffer out of a
/// pool that only turns over as fast as the peer acks, and PipeWire's control
/// mixer does not ack one at all -- it skips a sequence it cannot read a control
/// out of *before* it writes `NEED_DATA` (`spa/plugins/control/mixer.c`). A MIDI
/// output patched to a device therefore parked a buffer in each of its two async
/// slots, never got either back, and counted an `output_xruns` on every cycle
/// from then on. The quiet cycle is the ordinary one for a MIDI port -- nobody
/// has pressed anything -- so this is most of them.
#[test]
fn a_quiet_midi_output_gives_its_buffer_back() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.publishes(0),
        0,
        "a cycle with no messages must not publish an empty sequence"
    );
    assert_eq!(
        rig.transport.releases(0),
        1,
        "the buffer it was given must go back to the pool the same cycle"
    );
    assert_eq!(
        rig.mixer.window.output_xruns, 0,
        "and nothing about a quiet cycle is a fault"
    );

    // A message turns the publish back on, which is the half that would still
    // pass if `release` were reached for unconditionally.
    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(rig.transport.publishes(0), 1);
    assert_eq!(rig.transport.releases(0), 1);
    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x90, 60, 100])]
    );
}

/// **A cycle's messages spill by bytes, not only by count.** What fits goes,
/// what does not leads the next cycle in the order it happened.
#[test]
fn a_midi_output_spills_on_the_byte_budget_it_has() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    // Room for two three-byte messages and not the third.
    rig.transport.set_event_bytes(0, 6);
    rig.transport.feed_events(
        0,
        0,
        &[
            (0, &[0x90, 60, 100]),
            (16, &[0x90, 64, 100]),
            (32, &[0x90, 67, 100]),
        ],
    );

    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x90, 60, 100]), (16, vec![0x90, 64, 100])],
        "the budget takes whole messages off the front, in order"
    );

    // The third was carried rather than dropped, so nothing is counted lost and
    // it leads the next cycle.
    assert_eq!(rig.mixer.window.output_events_dropped, 0);

    rig.transport.feed_events(0, 0, &[]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x90, 67, 100])],
        "what did not fit leads the next cycle"
    );
}

/// **A message larger than the whole buffer stops the run at nothing, and is
/// carried rather than dropped — for ever.**
///
/// This is the case the rig could not express before: `Fake` modelled how many
/// messages a buffer holds and never how many bytes, which is why a transport
/// scratch four times smaller than the mixer's own per-message ceiling went
/// unnoticed. Written down here as what the mixer *does*, not as what it should
/// do, because what it does is a head-of-line block that reports itself as
/// perfect health: nothing is published, everything queued behind the stuck
/// message waits with it, and `output_events_dropped` never moves because
/// nothing was dropped.
///
/// The transport half of this is fixed — `CONTROL_BUFFER_BYTES` is now sized
/// above the mixer's ceiling, so livemix cannot do it to itself. The mixer half
/// is not: a peer that negotiates a buffer smaller than livemix advertised
/// reaches the same place, and the mixer has no way to tell "the head cannot fit
/// an empty buffer" from "this cycle could not publish". Both answer zero.
#[test]
fn a_message_larger_than_the_buffer_blocks_the_port_rather_than_being_dropped() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.transport.set_event_bytes(0, 4);

    let too_large = vec![0xf0u8; 16];
    rig.transport.feed_events(0, 0, &[(0, &too_large)]);
    rig.cycle().expect("cycle");

    assert!(
        rig.transport.published_events(0).is_empty(),
        "a message that cannot fit an empty buffer publishes nothing"
    );
    assert_eq!(
        rig.mixer.window.output_events_dropped, 0,
        "and it is not counted lost, because it was carried rather than dropped"
    );

    // Every later message queues behind it and never leaves either, however many
    // cycles pass and however small it is.
    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 100])]);

    for _ in 0..8 {
        rig.cycle().expect("cycle");
    }

    assert!(
        rig.transport.published_events(0).is_empty(),
        "the small message behind it is blocked too, which is what makes this a \
         head-of-line block rather than one lost message"
    );
    assert_eq!(rig.mixer.window.output_events_dropped, 0);
}

/// **Two sources into one destination interleave by when they happened.**
#[test]
fn two_midi_sources_into_one_output_interleave() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.transport
        .feed_events(0, 0, &[(0, &[0x90, 60, 100]), (48, &[0x80, 60, 0])]);
    rig.transport
        .feed_events(0, 1, &[(16, &[0x90, 64, 100]), (32, &[0x80, 64, 0])]);

    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport
            .published_events(0)
            .iter()
            .map(|(offset, _)| *offset)
            .collect::<Vec<_>>(),
        [0, 16, 32, 48],
        "both sources, in the order they happened rather than the order they were walked"
    );
}

/// **What does not fit a cycle leads the next one**, rather than being lost.
#[test]
fn a_midi_output_that_cannot_take_everything_carries_the_rest() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    // Only two messages fit in a cycle.
    rig.transport.set_event_capacity(0, 2);

    rig.transport.feed_events(
        0,
        0,
        &[
            (0, &[0x90, 60, 100]),
            (16, &[0x90, 62, 100]),
            (32, &[0x90, 64, 100]),
        ],
    );

    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x90, 60, 100]), (16, vec![0x90, 62, 100])],
        "as many whole messages as fit, and never part of one"
    );

    // The next cycle leads with what was held back, at offset zero: its moment
    // has gone, and the start of this cycle is the earliest it can still be
    // said.
    rig.transport.feed_events(0, 0, &[]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x90, 64, 100])],
        "the tail leads the next cycle rather than being dropped"
    );
}

/// **Unticking a MIDI route stops it, and finishes what it was holding.**
#[test]
fn unticking_a_midi_route_stops_it_and_finishes_the_note() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.transport.published_events(0).len(), 1);

    // Unticked: the row stays, assigning nothing.
    rig.mixer.inputs[0].outputs[0].channels = api::ChannelMap::NONE;

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 64, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x80, 60, 0])],
        "the new note went through an unticked route, or the old one was left sounding"
    );

    // And it stays stopped.
    rig.transport.feed_events(0, 0, &[(0, &[0x90, 67, 100])]);
    rig.cycle().expect("cycle");
    assert!(rig.transport.published_events(0).is_empty());
}

/// **A source that is removed finishes what it left sounding**, on the cycle
/// after.
#[test]
fn removing_a_midi_source_finishes_the_notes_it_left() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.transport
        .feed_events(0, 0, &[(0, &[0x90, 60, 100]), (8, &[0x90, 64, 100])]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.transport.published_events(0).len(), 2);

    // The channel is deleted, which is what the control plane does to it.
    crate::audio::control::remove_port(&mut rig.mixer, 0, api::Direction::Input);

    rig.transport.feed_events(0, 0, &[]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x80, 60, 0]), (0, vec![0x80, 64, 0])],
        "deleting the channel left both notes sounding on the far synth"
    );

    // Said once: the queue is drained, not re-read.
    rig.cycle().expect("cycle");
    assert!(rig.transport.published_events(0).is_empty());
}

/// **A MIDI meter is a light with ballistics on it, and its height is how hard
/// the key was hit.** A cycle carrying something pins it to that reading; a
/// cycle carrying nothing lets it fall at the rate the desk releases everything
/// else.
#[test]
fn a_midi_meter_reads_how_hard_a_note_was_played_and_then_falls() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    // Nothing yet. The one reading that means "no message has arrived", which
    // is why `event_velocity` never answers it.
    rig.cycle().expect("cycle");
    assert_eq!(rig.meter(Target::Input(0)).midi, 0.0);

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    // `(100 + 1) / 128`. See `strip::event_velocity` for why the scale is that
    // and not `v / 127`: it is what keeps a note-off off the reserved zero.
    assert_eq!(
        rig.meter(Target::Input(0)).midi,
        101.0 / 128.0,
        "the bar should stand at the velocity the note was played at"
    );

    // **And the channel levels are untouched**, which is the whole reason this
    // reading is beside them rather than among them. It used to be written into
    // the first channel, which is indistinguishable from correct on a MIDI-only
    // port and is two writers on one number the moment a channel carries both.
    let levels = rig.meter(Target::Input(0));
    assert_eq!(
        (levels.left, levels.right),
        (0.0, 0.0),
        "a sequence has no samples, so neither channel should have moved"
    );

    // The destination's reads too, which is what makes the yellow bar useful at
    // both ends of a route.
    assert_eq!(rig.meter(Target::Output(0)).midi, 101.0 / 128.0);

    // And then it falls, rather than latching on or going out at once.
    rig.transport.feed_events(0, 0, &[]);
    rig.cycle().expect("cycle");

    let fallen = rig.meter(Target::Input(0)).midi;
    assert!(
        fallen > 0.0 && fallen < 101.0 / 128.0,
        "the meter should be releasing, got {fallen}"
    );
}

/// **A quiet note and no note at all have to look different**, and on a scale
/// where velocity `0` is a real message that is not free.
#[test]
fn every_midi_message_reads_above_the_silence_reserved_for_none() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    // A note-on of velocity zero, which *is* a note-off and is the message that
    // would collide with "nothing arrived" on any scale using a bare velocity.
    // The bottom of the scale, but not the floor of it.
    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 0])]);
    rig.cycle().expect("cycle");

    let released = rig.meter(Target::Input(0)).midi;
    assert_eq!(released, 1.0 / 128.0, "a release has to be visible");
    assert!(
        released > 0.0,
        "a release must not read as no message at all"
    );

    // A controller carries no velocity: a knob has a position, not a strength.
    // Reading its value as a height would draw a knob wound to zero as an event
    // that never happened, so it maxes the bar instead.
    rig.transport.feed_events(0, 0, &[(0, &[0xb0, 7, 0])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.meter(Target::Input(0)).midi,
        1.0,
        "a controller has no velocity, so it maxes the bar"
    );
}

/// **The loudest thing in the cycle is what the bar shows**, exactly as an audio
/// meter shows a block's peak rather than its last sample.
#[test]
fn a_midi_meter_shows_the_hardest_note_in_the_cycle() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    // The hard one first, so that "the last one wins" and "the loudest one
    // wins" cannot both pass.
    rig.transport
        .feed_events(0, 0, &[(0, &[0x90, 60, 120]), (8, &[0x90, 64, 20])]);
    rig.cycle().expect("cycle");

    assert_eq!(rig.meter(Target::Input(0)).midi, 121.0 / 128.0);
    assert_eq!(rig.meter(Target::Output(0)).midi, 121.0 / 128.0);
}

/// **A MIDI bus is a merge point**: several keyboards in, one synth out, in the
/// order things happened.
#[test]
fn a_midi_bus_merges_its_sources_into_every_destination() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_input()
        .midi_bus()
        .midi_output()
        .midi_output()
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 100])]);
    rig.transport.feed_events(1, 0, &[(32, &[0x90, 64, 100])]);

    rig.cycle().expect("cycle");

    // Both destinations get the whole merged run, in offset order.
    for output in [0, 1] {
        assert_eq!(
            rig.transport.published_events(output),
            [(0, vec![0x90, 60, 100]), (32, vec![0x90, 64, 100])],
            "destination {output} did not get the whole merge"
        );
    }
}

/// **Muting a MIDI bus finishes what each destination was sent**, which is not
/// the same as what the bus merged: a bus with two synths on it has told each of
/// them the same notes, and each is holding its own.
#[test]
fn muting_a_midi_bus_finishes_every_destination() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_bus()
        .midi_output()
        .midi_output()
        .route(0, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    rig.transport.feed_events(0, 0, &[]);
    rig.set_mute(Target::Bus(0), 1.0, true);
    rig.cycle().expect("cycle");

    for output in [0, 1] {
        assert_eq!(
            rig.transport.published_events(output),
            [(0, vec![0x80, 60, 0])],
            "destination {output} was left holding the note"
        );
    }
}

/// **What a control surface sends is heard and mixed nowhere.**
#[test]
fn what_a_control_surface_sends_reaches_the_control_plane() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_output()
        .control_input()
        .build();

    // The control port is the rig's only input, so it is index 0 and carries
    // the identifier the rig gives its first input.
    let device = api::PortId::new(1);

    rig.feed_midi(0, &[(0, &[0xb0, 7, 64]), (8, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.heard(),
        [(device, vec![0xb0, 7, 64]), (device, vec![0x90, 60, 100])],
        "the desk did not hear its own control surface"
    );

    // Said once. Twice would be a knob that moved twice, which on a relative
    // mapping is a fader that goes twice as far.
    assert!(rig.heard().is_empty());

    // And nowhere near the mix: the matrix voids every crosspoint on a control
    // port's row, so nothing it carries is routed anywhere.
    assert!(rig.transport.published_events(0).is_empty());

    // Unmarking it stops the listening. The port goes on being fed — it is
    // still a MIDI strip, and the graph does not come down because a setting
    // changed — and what arrives on it is no longer control.
    rig.set_ears(&[]);
    rig.feed_midi(0, &[(0, &[0xb0, 7, 0])]);
    rig.cycle().expect("cycle");

    assert!(
        rig.heard().is_empty(),
        "a desk that is no longer listening still heard something"
    );
}

/// **Unticking a route mid-chord finishes what it started.**
#[test]
fn unrouting_a_midi_channel_finishes_the_notes_it_started() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.transport
        .feed_events(0, 0, &[(0, &[0x90, 60, 100]), (8, &[0x90, 64, 100])]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.transport.published_events(0).len(), 2);

    // What the matrix does to a ticked cell: the row stays, and nothing is
    // assigned to it.
    rig.transport.feed_events(0, 0, &[]);
    rig.set_direct_channels(0, 0, ChannelMap::NONE);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x80, 60, 0]), (0, vec![0x80, 64, 0])],
        "unrouting left the chord sounding on the far synth"
    );

    // And nothing arrives down a route nobody has.
    rig.transport.feed_events(0, 0, &[(0, &[0x90, 67, 100])]);
    rig.cycle().expect("cycle");
    assert!(
        rig.transport.published_events(0).is_empty(),
        "an unrouted channel went on playing"
    );
}

/// **Muting a MIDI channel mid-chord finishes what it started.**
#[test]
fn muting_a_midi_channel_finishes_the_notes_it_started() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.transport.feed_events(
        0,
        0,
        &[
            (0, &[0x90, 60, 100]),
            (8, &[0x90, 64, 100]),
            (16, &[0xb0, 64, 127]),
        ],
    );

    rig.cycle().expect("cycle");
    assert_eq!(rig.transport.published_events(0).len(), 3);

    rig.transport.feed_events(0, 0, &[]);
    rig.set_mute(Target::Input(0), 1.0, true);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [
            (0, vec![0x80, 60, 0]),
            (0, vec![0x80, 64, 0]),
            // After the notes: a note-off under a held pedal is held.
            (0, vec![0xb0, 64, 0]),
        ],
        "the chord and the pedal were left sounding by the mute"
    );

    // And staying muted says nothing more.
    rig.cycle().expect("cycle");
    assert!(rig.transport.published_events(0).is_empty());
}

/// **A panic says stop whatever the tracker believes.**
#[test]
fn a_panic_reaches_a_destination_nothing_has_played_through() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.mixer.arm_midi_panic();
    rig.cycle().expect("cycle");

    let sent = rig.transport.published_events(0);

    assert_eq!(sent.len(), 16 * 4, "every channel, whatever is believed");
    assert!(
        sent.iter().all(|(offset, _)| *offset == 0),
        "a panic is as soon as possible, which is the start of the cycle"
    );
    assert_eq!(sent[0].1, vec![0xb0, 64, 0], "the pedal is released first");
    assert_eq!(
        sent[sent.len() - 1].1,
        vec![0xbf, 120, 0],
        "and all-sound-off is the last word, on the last channel"
    );

    // Once, not every cycle after.
    rig.cycle().expect("cycle");
    assert!(rig.transport.published_events(0).is_empty());
}

/// **After a panic the tracker is forgotten rather than released.**
#[test]
fn a_panic_leaves_nothing_for_a_later_mute_to_finish() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    rig.transport.feed_events(0, 0, &[]);
    rig.mixer.arm_midi_panic();
    rig.cycle().expect("cycle");

    // Muting now has nothing left to say: the panic already said it.
    rig.set_mute(Target::Input(0), 1.0, true);
    rig.cycle().expect("cycle");

    assert!(
        rig.transport.published_events(0).is_empty(),
        "the mute re-finished notes the panic had already stopped"
    );
}

/// **A sequence matches by existing, and audio still has to agree on a rate.**
#[test]
fn a_sequence_has_no_rate_to_disagree_about() {
    use super::Format;
    use super::processor::format_matches;

    assert!(format_matches(Some(Format::Midi), 48_000));
    assert!(format_matches(Some(Format::Midi), 44_100));
    // Including before the first cycle has established one.
    assert!(format_matches(Some(Format::Midi), 0));

    assert!(format_matches(Some(Format::Audio { rate: 48_000 }), 48_000));
    assert!(!format_matches(
        Some(Format::Audio { rate: 44_100 }),
        48_000
    ));
    // An unknown graph rate takes what it is given, which is what lets a port
    // work before the first cycle has run.
    assert!(format_matches(Some(Format::Audio { rate: 44_100 }), 0));

    // And a channel that never negotiated is skipped whatever the rate.
    assert!(!format_matches(None, 48_000));
    assert!(!format_matches(None, 0));
}
