//! Cycle-level tests: a whole `process` call driven over a synthetic transport,
//! asserting on the samples that actually come out.
//!
//! The rig delivers silent blocks to inputs by default, keeping them active.
//! `Rig::idle` reports inactive deliveries, but the transport still visits the
//! input and keeps it active. Use `Rig::unplug` for an input the graph does not
//! visit. Connection capabilities alone do not stop delivery.

use api::{ChannelMap, Direction, Insertion, Kind, MeterTaps};

use crate::shared::State;

use super::notes::MIDI_1_0;
use super::testing::{Availability, Rig, Target};
use super::{Format, PortIndex};

/// Cycles to run for a meter to release all the way to its silence floor.
const RELEASE: usize = 4000;

/// The connection a strike on the virtual instrument comes from, where a
/// test is not about whose strike it is. A key held down belongs to the
/// browser that struck it, and every test here has one browser in it.
const HAND: usize = 0;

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

    rig.unlink(1);
    rig.cycle().expect("cycle");
    assert!(!rig.walked(1));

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
        "a meter fed silent blocks must fall to silence"
    );
}

/// **A strip metered at several taps reads each of them**, and its own meter
/// (what its controllers and analyzer read) is the tap nearest the output.
#[test]
fn a_strip_meters_every_tap_it_is_given() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .build();

    rig.set_meter_taps(
        Target::Input(0),
        MeterTaps::of([Insertion::PreFader, Insertion::PostFader]),
    );
    rig.set_gain(Target::Input(0), 0.5);
    rig.feed(0, &[0.8; 64]);
    settle(&mut rig);

    let pre = rig.tap_meter(Target::Input(0), Insertion::PreFader).left;
    let post = rig.tap_meter(Target::Input(0), Insertion::PostFader).left;
    assert!((pre - 0.8).abs() < 1e-4, "pre-fader tap read {pre}");
    assert!((post - 0.4).abs() < 1e-4, "post-fader tap read {post}");

    let primary = rig.meter(Target::Input(0)).left;
    assert!(
        (primary - post).abs() < 1e-6,
        "the strip's meter reads {primary}, not its last tap's {post}"
    );

    assert_eq!(
        rig.tap_meter(Target::Input(0), Insertion::PostFaderEffects)
            .left,
        0.0,
        "a tap nobody picked publishes nothing"
    );

    rig.set_meter_taps(Target::Input(0), MeterTaps::single(Insertion::PreFader));
    settle(&mut rig);

    let primary = rig.meter(Target::Input(0)).left;
    assert!(
        (primary - 0.8).abs() < 1e-4,
        "with only the pre-fader tap left, the strip's meter reads it: {primary}"
    );
}

/// What arrives at an input is read before its trim, fader and mute, so a
/// muted input whose meter has fallen silent still shows its source.
#[test]
fn a_muted_input_still_shows_what_arrives() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .build();

    rig.set_trim(Target::Input(0), 0.25);
    rig.set_mute(Target::Input(0), 1.0, true);
    rig.feed(0, &[0.5; 64]);

    for _ in 0..RELEASE {
        rig.cycle().expect("cycle");
    }

    assert_eq!(rig.meter(Target::Input(0)).left, 0.0);
    assert_eq!(rig.arriving(Target::Input(0)).left, 0.5);
}

/// A bus and an output read what is summed into them before their own fader
/// and mute.
#[test]
fn a_muted_bus_and_output_still_show_the_mix_arriving() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .direct(0, 0)
        .build();

    rig.set_mute(Target::Bus(0), 1.0, true);
    rig.set_mute(Target::Output(0), 1.0, true);
    rig.feed(0, &[0.5; 64]);

    for _ in 0..RELEASE {
        rig.cycle().expect("cycle");
    }

    for target in [Target::Bus(0), Target::Output(0)] {
        assert_eq!(rig.meter(target).left, 0.0, "{target:?}");
        assert_eq!(rig.arriving(target).left, 0.5, "{target:?}");
    }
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

    let block: Vec<f32> = (0..128)
        .map(|i| (i as f32 * core::f32::consts::TAU / 48.0).sin() * 0.5)
        .collect();

    rig.feed(0, &block);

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

        rig.feed(0, &vec![0.5f32; 64]);
        settle(&mut rig);

        let engaged = rig.published(0, 0).to_vec();
        rig.set_builtin_enabled(0, false);
        rig.cycle().expect("cycle");
        let crossing = rig.published(0, 0).to_vec();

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

/// Listening changes external audio, not the shared bus or output buffers.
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

    rig.set_monitor(1, true);

    let a = vec![0.25f32; 64];
    let b = vec![0.5f32; 64];
    rig.feed(0, &a);
    rig.feed(1, &b);

    rig.cycle().expect("cycle");
    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.75f32; 64][..]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
    assert_eq!(rig.published(1, 0), &a[..]);
    assert_eq!(rig.normal_output(0, 0), vec![0.75f32; 64]);
    assert_eq!(rig.normal_output(1, 0), vec![0.75f32; 64]);

    rig.set_solo(Target::Output(0), 1.0, true);
    rig.cycle().expect("sum input and shared-bus output taps");
    assert_eq!(rig.published(1, 0), &[1.0; 64]);
    assert_eq!(rig.normal_output(0, 0), &[0.75; 64]);
    assert_eq!(rig.published(0, 0), &[0.75; 64]);
}

/// A completely unrelated non-monitor output -- fed by a different strip and
/// never near the soloed one -- keeps delivering its own signal untouched, both
/// before and during a solo elsewhere.
#[test]
fn an_unrelated_non_monitor_output_keeps_delivering_through_a_solo() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .route(1, 1)
        .send(0, 0)
        .send(1, 1)
        .build();

    rig.set_monitor(0, true);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);
    settle(&mut rig);

    assert_eq!(rig.published(1, 0), &vec![0.5f32; 64][..]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.5f32; 64][..]);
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

    let dca = rig.attach_dca(
        &[Target::Input(0)],
        State {
            solo: true,
            ..State::default()
        },
    );
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.25f32; 64][..]);

    rig.set_monitor(1, false);
    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);

    dca.store(State::default());
    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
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

/// A monitor contributes its normal tap before final listening substitution.
#[test]
fn a_soloed_monitor_contributes_its_normal_signal_without_recursion() {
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
    rig.set_solo_level(0.5);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);
    assert_eq!(rig.normal_output(0, 0), vec![0.5f32; 64]);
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

#[test]
fn an_expander_bus_keeps_the_scalar_threshold_when_gate_mode_ignores_its_knee() {
    use std::collections::BTreeMap;

    use crate::plugins::ConfigKey;
    use api::{PluginKind, Value};

    for gate in [false, true] {
        for knee in [0.0, 24.0] {
            let mut rig = Rig::builder()
                .duration(64)
                .input(Kind::Mono)
                .bus(Kind::Mono)
                .output(Kind::Mono)
                .route(0, 0)
                .send(0, 0)
                .build();
            let mut settings = [
                ("threshold", -30.0),
                ("ratio", 3.0),
                ("knee", knee),
                ("range", 60.0),
                ("attack", 0.1),
                ("release", 1.0),
                ("hold", 0.0),
                ("hysteresis", 0.0),
                ("makeup", 0.0),
            ]
            .into_iter()
            .map(|(key, value)| {
                (
                    key.parse::<ConfigKey>().expect("descriptor key"),
                    Value::f64(value),
                )
            })
            .collect::<BTreeMap<_, _>>();
            settings.insert("gate".parse().expect("gate key"), Value::from(gate));
            rig.attach_builtin(Target::Bus(0), PluginKind::Expander, settings, Vec::new());

            for db in [-36.0, -30.01, -29.99, -24.0, -29.99, -36.0] {
                let input = dsp::from_db(db);
                rig.feed(0, &vec![input; 64]);
                settle(&mut rig);
                let input_db = dsp::to_db(input);
                let ratio = if gate { dsp::INFINITE_RATIO } else { 3.0 };
                let output_db = dsp::expander_out_db(input_db, -30.0, ratio, knee as f32, 60.0);
                let expected = input * dsp::from_db(output_db - input_db);
                for &sample in rig.published(0, 0) {
                    assert!(
                        (sample - expected).abs() <= 1.0e-6,
                        "gate={gate}, knee={knee}, input={db}: {sample} != {expected}"
                    );
                    if gate && db > -30.0 {
                        assert_eq!(
                            sample.to_bits(),
                            input.to_bits(),
                            "a gate is fully open above its threshold regardless of knee"
                        );
                    }
                }
            }
        }
    }
}

/// A compressor keyed off another port ducks on that port's signal rather
/// than its own: the whole point of keying a detector, and the thing the audio
/// path has been able to do since it was written without any way to ask for it.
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

    assert!(with_key > 0.0, "the programme was silenced outright");
}

/// **A strip key into an effect of another width renders exactly the channels
/// the routing matrix draws for it**: the map read between the strip's width
/// and the effect's, written crosspoint by crosspoint as the matrix writes it.
/// An equalizer with no bands hands on what reaches its main input, so the
/// strip carries what the key delivered.
#[test]
fn a_strip_key_between_widths_renders_the_drawn_channels() {
    use std::collections::BTreeMap;

    use api::{PluginKey, PluginKind};

    let kind = |width: usize| match width {
        1 => Kind::Mono,
        _ => Kind::Stereo,
    };

    type Case<'a> = ((usize, usize), &'a [(usize, usize)]);

    let cases: &[Case] = &[
        ((1, 2), &[(0, 1)]),
        ((1, 2), &[(0, 0)]),
        ((1, 2), &[(0, 0), (0, 1)]),
        ((2, 1), &[(1, 0)]),
        ((2, 1), &[(0, 0)]),
        ((2, 1), &[(0, 0), (1, 0)]),
    ];

    for &((from, to), ticks) in cases {
        let map = ticks.iter().fold(ChannelMap::NONE, |map, &(f, t)| {
            map.crossed(Some(f), Some(t), (from, to), true)
        });

        let drawn = map.resolve(from, to);

        let mut rig = Rig::builder()
            .duration(64)
            .input(kind(to))
            .input(kind(from))
            .output(kind(to))
            .direct(0, 0)
            .build();

        let source = rig.input_id(1);
        let key = PluginKey::new(dsp::INPUT_AUDIO as u8, source, Insertion::PreFader, map);

        rig.attach_builtin(Target::Input(0), PluginKind::Eq, BTreeMap::new(), vec![key]);

        rig.feed(0, &[0.0; 64]);

        for channel in 0..from {
            rig.feed_channel(1, channel, &[(channel + 1) as f32 * 0.1; 64]);
        }

        settle(&mut rig);

        for t in 0..to {
            let expected = (0..from)
                .filter(|&f| drawn.get(f, t))
                .map(|f| (f + 1) as f32 * 0.1)
                .sum::<f32>();

            let heard = rig.published(0, t).last().copied().unwrap_or_default();

            assert!(
                (heard - expected).abs() < 1e-6,
                "{from} into {to}, ticks {ticks:?}, channel {t}: heard {heard}, drawn {expected}"
            );
        }
    }
}

/// **A compressor fed a reverb's wet output on its detector ducks on it.** The
/// reverb stands first and hands the chain back untouched, so the programme
/// reaching the compressor is the same either way; only what its key hears
/// differs, and with the reverb switched out the wet output is never rendered
/// and the key hears nothing.
#[test]
fn a_compressor_fed_a_reverbs_wet_output_ducks_on_it() {
    use std::collections::BTreeMap;

    use api::{ChainPorts, PluginId, PluginKey, PluginKind, Value};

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

    let programme = (0..64)
        .map(|n| 0.5 * (n as f32 * std::f32::consts::TAU / 32.0).sin())
        .collect::<Vec<_>>();

    let run = |reverb_on: bool| {
        let mut rig = Rig::builder()
            .duration(64)
            .input(Kind::Mono)
            .output(Kind::Mono)
            .direct(0, 0)
            .build();

        let untouched = ChainPorts {
            outputs: 0,
            ..ChainPorts::DEFAULT
        };

        let wet = PluginKey::from_output(
            dsp::INPUT_KEY as u8,
            PluginId::new(9_000),
            dsp::OUTPUT_WET as u8,
            ChannelMap::AUTO,
        );

        rig.attach_chain(
            Target::Input(0),
            vec![
                (
                    PluginKind::Reverb,
                    settings(&[("predelay", 0.0)]),
                    Vec::new(),
                    untouched,
                    reverb_on,
                ),
                (
                    PluginKind::Compressor,
                    settings(&[
                        ("threshold", -40.0),
                        ("ratio", 20.0),
                        ("attack", 0.1),
                        ("release", 5.0),
                        ("knee", 0.0),
                    ]),
                    vec![wet],
                    ChainPorts::DEFAULT.join(Direction::Input, dsp::INPUT_KEY, false),
                    true,
                ),
            ],
        );

        rig.feed(0, &programme);
        settle(&mut rig);

        rig.published(0, 0)
            .iter()
            .fold(0.0f32, |a, b| a.max(b.abs()))
    };

    let ducked = run(true);
    let open = run(false);

    assert!(
        ducked < open * 0.5,
        "the wet feed did not duck the programme: {ducked} against {open}"
    );

    assert!(ducked > 0.0, "the programme was silenced outright");
}

/// Silent blocks, inactive deliveries and an unvisited key all remain silence
/// rather than falling back to the plugin's own input.
#[test]
fn a_silent_or_unvisited_key_does_not_fall_back_to_the_programme() {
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

    let mut internal = build();
    internal.attach_builtin(
        Target::Input(0),
        PluginKind::Compressor,
        config.clone(),
        Vec::new(),
    );
    internal.feed(0, &programme);
    settle(&mut internal);
    let detecting_itself = peak(internal.published(0, 0));

    for source in ["silent", "inactive", "unplugged"] {
        let mut keyed = build();
        keyed.key_builtin(
            Target::Input(0),
            PluginKind::Compressor,
            config.clone(),
            1,
            Insertion::PreFader,
        );
        match source {
            "inactive" => keyed.idle(1),
            "unplugged" => keyed.unplug(1),
            _ => {}
        }
        keyed.feed(0, &programme);
        settle(&mut keyed);
        assert!(keyed.input_walked(0));
        assert_eq!(
            keyed.input_walked(1),
            source != "unplugged",
            "key input: {source}"
        );

        let with_silent_key = peak(keyed.published(0, 0));
        assert!(
            detecting_itself < with_silent_key * 0.9,
            "the programme did not trip the compressor on its own, so this proves nothing: \
             {detecting_itself} against {with_silent_key}, source={source}"
        );
        assert!(
            (with_silent_key - 0.9).abs() < 0.01,
            "a silent key ducked the programme: {with_silent_key}, source={source}"
        );
    }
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

/// A pre-fader tap remains available while the normal post-fader mix is muted.
#[test]
fn a_muted_strip_pre_fader_tap_is_heard_without_unmuting_its_mix() {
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

    rig.set_monitor(0, true);
    rig.set_solo_insertion(Insertion::PreFader);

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

/// The actual post-fader tap contains the mute, without a solo-only override.
#[test]
fn a_post_fader_cue_follows_the_actual_mute() {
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

/// With no monitor configured anywhere, soloing is simply inaudible: an
/// ordinary output keeps publishing its normal mix regardless.
#[test]
fn listening_never_reaches_an_ordinary_output_without_a_monitor() {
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

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
}

/// Selecting more strips without a monitor still changes nothing an ordinary
/// output publishes -- there is no cue for it to fall back to.
#[test]
fn soloing_more_strips_without_a_monitor_still_changes_nothing_published() {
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

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);
    rig.feed(2, &vec![0.125f32; 64]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);
    assert_eq!(rig.published(0, 0), &vec![0.875f32; 64][..]);
    rig.set_solo(Target::Input(2), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.875f32; 64][..]);
}

/// Unselected audio keeps reaching an ordinary output without a monitor --
/// solo has nothing to exclude it from.
#[test]
fn unselected_audio_still_reaches_an_ordinary_output_without_a_monitor() {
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

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
}

/// An assigned audio monitor changes only what it itself publishes; an
/// ordinary device keeps its normal mix.
#[test]
fn a_configured_monitor_does_not_suppress_ordinary_audio_deliveries() {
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

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.75f32; 64][..]);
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

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.25f32; 64][..]);
}

/// The monitor's normal mix is not included underneath the selected tap.
#[test]
fn a_monitor_does_not_add_its_normal_mix_to_the_cue() {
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

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);
}

/// Summing adds the monitor's own mix underneath the cue rather than
/// replacing it -- the two are heard together.
#[test]
fn summing_the_cue_adds_the_monitors_own_mix_underneath() {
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
    rig.set_solo_sum(true);

    rig.feed(0, &vec![0.5f32; 64]);
    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.normal_output(1, 0), vec![0.5f32; 64]);
    assert_eq!(rig.published(1, 0), &vec![1.0f32; 64][..]);
    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
}

/// Ducking scales only the monitor's own signal under the cue; the soloed
/// material sits on top unchanged.
#[test]
fn ducking_the_summed_mix_scales_only_the_monitors_own_signal() {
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
    rig.set_solo_sum(true);
    rig.set_solo_duck(0.5);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);
    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.normal_output(0, 0), vec![0.75f32; 64]);
    assert_eq!(rig.published(0, 0), &vec![0.625f32; 64][..]);
}

/// Replacing ignores the duck setting entirely -- there is nothing to duck
/// once the cue has taken the monitor's output over outright.
#[test]
fn replacing_the_cue_ignores_the_duck_setting() {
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
    rig.set_solo_duck(0.9);

    rig.feed(0, &vec![0.5f32; 64]);
    rig.set_solo(Target::Input(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
}

/// The cue contains the strips actually soloed, while the mix is unchanged.
#[test]
fn unrelated_strips_stay_out_of_the_cue_until_soloed() {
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
    settle(&mut rig);
    assert_eq!(rig.published(1, 0), &vec![0.25f32; 64][..]);
    rig.set_solo(Target::Input(2), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.875f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.375f32; 64][..]);
}

/// A selected bus contains its complete normal input mix.
#[test]
fn soloing_a_bus_keeps_what_feeds_it() {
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

    rig.set_monitor(0, true);

    rig.feed(0, &vec![0.25f32; 64]);
    rig.feed(1, &vec![0.5f32; 64]);

    rig.set_solo(Target::Bus(0), 1.0, true);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &vec![0.25f32; 64][..]);
}

/// Selecting a send leaves the other sends and both normal buses untouched.
#[test]
fn soloing_a_send_preserves_the_other_sends_from_the_same_source() {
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

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 64][..]);
    assert_eq!(rig.published(1, 0), &vec![0.5f32; 64][..]);
    for output in 0..2 {
        assert_eq!(rig.normal_output(output, 0), vec![0.5f32; 64]);
    }
}

#[test]
fn listening_matches_every_actual_muted_tap_without_changing_processing_or_recording() {
    for target in [Target::Input(0), Target::Bus(0), Target::Output(0)] {
        for insertion in [
            Insertion::PreFader,
            Insertion::PreFaderEffects,
            Insertion::PostFader,
            Insertion::PostFaderEffects,
        ] {
            let build = || {
                Rig::builder()
                    .duration(64)
                    .input(Kind::Mono)
                    .bus(Kind::Mono)
                    .output(Kind::Mono)
                    .output(Kind::Mono)
                    .route(0, 0)
                    .send(0, 0)
                    .send(0, 1)
                    .builtin(target, Insertion::PreFaderEffects, api::PluginKind::Delay)
                    .builtin(target, Insertion::PostFaderEffects, api::PluginKind::Delay)
                    .build()
            };
            let mut normal = build();
            let mut listening = build();
            listening.set_monitor(1, true);
            listening.set_solo_insertion(insertion);
            let mut reference = normal.record(target, insertion);
            let mut selected = listening.record(target, insertion);
            for rig in [&mut normal, &mut listening] {
                rig.set_transport(true, true);
            }
            let mut heard = false;
            for cycle in 0..320 {
                let muted = cycle >= 100;
                normal.set_state(
                    target,
                    State {
                        gain: 0.5,
                        mute: muted,
                        solo: false,
                    },
                );
                listening.set_state(
                    target,
                    State {
                        gain: 0.5,
                        mute: muted,
                        solo: cycle < 280,
                    },
                );
                let block = if cycle < 240 {
                    vec![0.25; 64]
                } else {
                    vec![0.0; 64]
                };
                normal.feed(0, &block);
                listening.feed(0, &block);
                normal.cycle().expect("normal graph");
                listening.cycle().expect("listening graph");
                let mut original = vec![0.0; 64];
                let mut tapped = vec![0.0; 64];
                assert_eq!(reference.drain(&mut original), 64);
                assert_eq!(selected.drain(&mut tapped), 64);
                assert_eq!(
                    tapped, original,
                    "recording changed at {target:?}/{insertion:?}/{cycle}"
                );
                if cycle < 280 {
                    assert_eq!(
                        listening.published(1, 0),
                        tapped,
                        "not the actual tap at {target:?}/{insertion:?}/{cycle}"
                    );
                } else {
                    assert_eq!(
                        listening.published(1, 0),
                        normal.published(1, 0),
                        "clearing solo changed the preserved effect state"
                    );
                }
                assert_eq!(
                    listening.published(0, 0),
                    normal.published(0, 0),
                    "a non-monitor output was not left publishing its own mix at {target:?}/{insertion:?}/{cycle}"
                );
                heard |= tapped.iter().any(|sample| sample.abs() > 1e-5);
                for output in 0..2 {
                    assert_eq!(
                        listening.normal_output(output, 0),
                        normal.normal_output(output, 0),
                        "normal chain changed at {target:?}/{insertion:?}/{cycle}"
                    );
                }
            }
            assert!(heard, "vacuous silent fixture at {target:?}/{insertion:?}");
        }
    }
}

#[test]
fn soloed_sends_use_their_map_and_actual_fader_balance_stage() {
    let swapped = ChannelMap::NONE.with(0, 1, true).with(1, 0, true);
    for map in [ChannelMap::AUTO, swapped, ChannelMap::NONE] {
        for insertion in [Insertion::PreFader, Insertion::PostFader] {
            for disabled in [false, true] {
                for source_muted in [false, true] {
                    let mut rig = Rig::builder()
                        .duration(64)
                        .input(Kind::Stereo)
                        .input(Kind::Mono)
                        .bus(Kind::Stereo)
                        .output(Kind::Stereo)
                        .output(Kind::Stereo)
                        .route(0, 0)
                        .send(0, 0)
                        .build();
                    rig.set_monitor(1, true);
                    rig.set_solo_insertion(insertion);
                    rig.set_send_solo(0, 0, 0.5, true);
                    // Keeps listening active when removing the selected send.
                    rig.set_solo(Target::Input(1), 1.0, true);
                    rig.feed(1, &[0.0; 64]);
                    rig.set_mute(Target::Input(0), 1.0, source_muted);
                    let left = rig.input_port(0, 0);
                    let right = rig.input_port(0, 1);
                    rig.transport.feed(left, 0, &[0.25; 64]);
                    rig.transport.feed(right, 0, &[0.75; 64]);
                    let link = &mut rig.mixer.buses[0].inputs[left];
                    link.channels = map;
                    link.balance
                        .control
                        .as_ref()
                        .expect("send balance")
                        .store(1.0);
                    if disabled {
                        rig.unroute(0, 0);
                    }
                    settle(&mut rig);
                    let mapped = if map == swapped {
                        [0.75, 0.25]
                    } else {
                        [0.25, 0.75]
                    };
                    let expected = if disabled || source_muted || map == ChannelMap::NONE {
                        [0.0, 0.0]
                    } else if insertion.is_post_fader() {
                        [0.0, mapped[1] * 0.5]
                    } else {
                        mapped
                    };
                    for (channel, level) in expected.into_iter().enumerate() {
                        assert_eq!(
                            rig.published(1, channel),
                            &[level; 64],
                            "{map:?}/{insertion:?}/disabled={disabled}/muted={source_muted}"
                        );
                        if insertion.is_post_fader() {
                            assert_eq!(
                                rig.published(1, channel),
                                rig.normal_output(0, channel),
                                "send solo differs from its isolated normal contribution"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_solo_only_output_keeps_its_unfed_delay_running_without_a_native_receiver() {
    let build = || {
        Rig::builder()
            .duration(64)
            .input(Kind::Mono)
            .output(Kind::Mono)
            .output(Kind::Mono)
            .direct(0, 0)
            .builtin(
                Target::Output(0),
                Insertion::PostFaderEffects,
                api::PluginKind::Delay,
            )
            .build()
    };
    let mut reference = build();
    let mut listening = build();
    listening.set_monitor(1, true);
    listening.set_solo(Target::Output(0), 1.0, true);
    for rig in [&mut reference, &mut listening] {
        rig.feed(0, &[0.5; 64]);
        rig.cycle().expect("seed delay history");
        rig.mixer.inputs[0].output_slots.clear();
        rig.mixer.refresh_feeds();
        assert!(
            !rig.mixer.outputs[0].fed,
            "the readiness fixture still has a feed"
        );
    }
    listening.unlink(0);
    let mut echo = false;
    for _ in 0..400 {
        reference
            .cycle()
            .expect("native receiver advances normal chain");
        listening
            .cycle()
            .expect("solo alone advances the same chain");
        assert!(listening.walked(0));
        assert_eq!(
            listening.published(1, 0),
            reference.published(0, 0),
            "delay advanced zero or multiple times for the selected output"
        );
        echo |= peak(listening.published(1, 0)) > 1e-4;
    }
    assert!(echo, "unfed selected output lost its delayed audio");
}

#[test]
fn an_unconnected_soloed_output_renders_once_and_bypasses_destination_processing() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .compressor_with_makeup(Target::Output(1), Insertion::PostFaderEffects, 12.0)
        .build();
    rig.set_monitor(1, true);
    rig.set_solo(Target::Output(0), 0.5, true);
    rig.set_mute(Target::Output(1), 0.125, true);
    let local = rig.output_port(0, 0);
    rig.transport.set_peers(local, false);
    rig.transport
        .set_availability(local, Availability::Unnegotiated);
    rig.feed(0, &[0.5; 64]);
    settle(&mut rig);
    assert_eq!(rig.normal_output(0, 0), &[0.25; 64]);
    assert_eq!(
        rig.published(1, 0),
        &[0.25; 64],
        "destination gain/mute/effects were applied again"
    );
}

/// **An output port's gain trims the device feed and nothing else.** It is the
/// last arithmetic before the buffer is published, so the strip's own meter --
/// fed from the taps inside `finish_output` -- still reads the mix that was
/// built, and only what leaves for the device is trimmed.
#[test]
fn an_output_gain_trims_the_device_feed_and_not_the_meter() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .build();
    rig.feed(0, &[0.5; 64]);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &[0.5; 64], "untrimmed output");
    let untrimmed = rig.meter(Target::Output(0)).left;
    assert!(untrimmed > 0.0, "output meter read nothing to compare with");

    rig.set_output_gain(Target::Output(0), 0.25);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &[0.125; 64], "output gain not applied");
    let trimmed = rig.meter(Target::Output(0)).left;
    assert!(
        (trimmed - untrimmed).abs() < 1e-4,
        "the output gain moved the strip's own meter: {untrimmed} became {trimmed}"
    );
}

/// **An output delay holds the device feed back and nothing else.** One
/// millisecond at the rig's 48 kHz is 48 samples of silence ahead of the
/// signal, while the strip's own meter goes on reading the mix as it was built.
#[test]
fn an_output_delay_holds_back_the_device_feed_and_not_the_meter() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .build();
    rig.feed(0, &[0.5; 64]);
    settle(&mut rig);

    let undelayed = rig.meter(Target::Output(0)).left;
    assert!(undelayed > 0.0, "output meter read nothing to compare with");

    rig.set_output_delay(0, 1);
    rig.cycle().expect("cycle");

    let published = rig.published(0, 0);
    assert_eq!(&published[..48], &[0.0; 48], "the delay did not hold back");
    assert_eq!(&published[48..], &[0.5; 16], "the signal did not follow");

    rig.cycle().expect("cycle");
    assert_eq!(
        rig.published(0, 0),
        &[0.5; 64],
        "the delayed feed did not settle"
    );

    let delayed = rig.meter(Target::Output(0)).left;
    assert!(
        (delayed - undelayed).abs() < 1e-4,
        "the output delay moved the strip's own meter: {undelayed} became {delayed}"
    );
}

#[test]
fn automatic_output_delay_uses_the_existing_audio_delay_and_leaves_other_outputs_alone() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .direct(0, 1)
        .build();
    rig.feed(0, &[0.5; 64]);
    settle(&mut rig);
    rig.set_automatic_output_delay(0, 1.0);
    rig.cycle().unwrap();
    assert_eq!(&rig.published(0, 0)[..48], &[0.0; 48]);
    assert_eq!(&rig.published(0, 0)[48..], &[0.5; 16]);
    assert_eq!(rig.published(1, 0), &[0.5; 64]);

    rig.set_output_delay(0, 1);
    rig.set_automatic_output_delay(0, 0.5);
    settle(&mut rig);
    rig.feed(0, &[0.0; 64]);
    settle(&mut rig);
    let mut impulse = [0.0; 64];
    impulse[0] = 1.0;
    rig.feed(0, &impulse);
    rig.cycle().unwrap();
    assert_eq!(rig.published(0, 0), &[0.0; 64]);
    assert_eq!(rig.published(1, 0)[0], 1.0);
    rig.feed(0, &[0.0; 64]);
    rig.cycle().unwrap();
    assert_eq!(
        rig.published(0, 0)[8],
        1.0,
        "72 samples = 1 ms manual + 0.5 ms automatic"
    );

    rig.set_automatic_output_delay(0, 0.0);
    settle(&mut rig);
    rig.feed(0, &impulse);
    rig.cycle().unwrap();
    assert_eq!(
        rig.published(0, 0)[48],
        1.0,
        "turning off automatic restores 1 ms manual"
    );
}

/// **The latency pass sees an input wherever it is heard**: straight out of a
/// direct out, through a bus, and nowhere it is not routed.
#[test]
fn an_input_reaches_its_direct_outs_and_the_outputs_of_its_buses() {
    let rig = Rig::builder()
        .input(Kind::Mono)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .route(0, 0)
        .send(0, 1)
        .build();

    let mut through = vec![rig.output_slot(0), rig.output_slot(1)];
    through.sort_unstable();

    assert_eq!(rig.reached_outputs(0), through);
    assert!(
        rig.reached_outputs(1).is_empty(),
        "an unrouted input reached something"
    );
}

#[test]
fn latency_ignores_routes_without_audio_channels() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .direct_map(0, 0, api::ChannelMap::NONE)
        .route_map(0, 0, api::ChannelMap::NONE)
        .send(0, 1)
        .route(0, 1)
        .send_map(1, 2, api::ChannelMap::NONE)
        .build();

    assert!(rig.reached_outputs(0).is_empty());
    rig.set_direct_channels(0, 0, api::ChannelMap::AUTO);
    assert_eq!(rig.reached_outputs(0), [rig.output_slot(0)]);
    rig.set_direct_channels(0, 0, api::ChannelMap::NONE);
    assert!(rig.reached_outputs(0).is_empty());
}

/// **A recycled output slot starts centred.** Deleting a port clears the slot
/// before the next port attaches its controls, so the smoother as well as its
/// shared cell must not retain the departed strip's hard-left balance.
#[test]
fn a_recycled_output_slot_does_not_keep_its_balance() {
    let mut rig = Rig::builder().output(Kind::Stereo).build();
    let slot = rig.output_port(0, 0);

    rig.set_balance(Target::Output(0), -1.0);
    settle(&mut rig);

    let output = &rig.mixer.outputs[slot];
    assert_eq!(output.balance.value.current(), -1.0, "old balance settled");
    assert!(
        output.balance.control.is_some(),
        "old balance cell attached"
    );

    crate::audio::control::remove_port(&mut rig.mixer, slot, Direction::Output);

    let recycled = &rig.mixer.outputs[slot].balance;
    assert_eq!(recycled.value.current(), 0.0, "recycled smoother centred");
    assert_eq!(recycled.value.previous(), 0.0, "recycled ramp centred");
    assert!(
        recycled.value.is_settled(),
        "recycled smoother has no old target"
    );
    assert!(
        recycled.control.is_none(),
        "recycled slot lost its old control"
    );
}

/// **The output gain follows an output's effects.** A compressor makes the
/// ordering observable: it changes a loud input but leaves the same signal
/// after a -12 dB trim below its threshold. Applying the trim before the effect
/// would therefore publish the uncompressed quarter-level signal instead.
#[test]
fn an_output_gain_follows_a_nonlinear_output_effect() {
    use api::{PluginKind, Value};

    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .configured_builtin(
            Target::Output(0),
            Insertion::PostFaderEffects,
            PluginKind::Compressor,
            &[
                ("threshold", Value::f64(-18.0)),
                ("ratio", Value::f64(20.0)),
                ("attack", Value::f64(0.1)),
                ("release", Value::f64(5.0)),
                ("knee", Value::f64(0.0)),
            ],
        )
        .build();
    rig.feed(0, &[0.5; 64]);
    settle(&mut rig);

    let effected = rig.published(0, 0)[0];
    assert!(
        effected < 0.25,
        "the compressor did not make the full-level signal nonlinear: {effected}"
    );

    rig.set_output_gain(Target::Output(0), 0.25);
    settle(&mut rig);

    let trimmed = rig.published(0, 0)[0];
    assert!(
        (trimmed - effected * 0.25).abs() < 1e-4,
        "the output gain was before the compressor: {trimmed} instead of {}",
        effected * 0.25
    );
    assert!(
        trimmed < 0.05,
        "a pre-effect trim would leave the quarter-level signal uncompressed: {trimmed}"
    );
}

/// **A monitor's output gain also trims the listening mix it sends to its
/// device.** The other output is deliberately left as an ordinary destination:
/// changing its gain must not reach the cue on the monitor socket.
#[test]
fn an_output_gain_trims_a_monitor_cue_at_its_destination() {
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
    rig.set_solo(Target::Input(0), 1.0, true);
    rig.set_output_gain(Target::Output(1), 0.5);
    rig.feed(0, &[0.5; 64]);
    settle(&mut rig);

    assert_eq!(
        rig.published(0, 0),
        &[0.5; 64],
        "ordinary destination changed"
    );
    assert_eq!(
        rig.published(1, 0),
        &[0.25; 64],
        "monitor cue missed its gain"
    );

    rig.set_output_gain(Target::Output(0), 0.25);
    settle(&mut rig);

    assert_eq!(
        rig.published(0, 0),
        &[0.125; 64],
        "ordinary destination missed its gain"
    );
    assert_eq!(
        rig.published(1, 0),
        &[0.25; 64],
        "one output's gain reached another output's cue"
    );
}

/// The gain is a trim, not a second fader: a muted output publishes silence
/// however far up the gain is wound.
#[test]
fn a_muted_output_publishes_silence_whatever_its_output_gain() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .build();
    rig.set_output_gain(Target::Output(0), 4.0);
    rig.set_mute(Target::Output(0), 1.0, true);
    rig.feed(0, &[0.5; 64]);
    settle(&mut rig);

    assert_eq!(rig.published(0, 0), &[0.0; 64]);
}

/// A monitor flag on a MIDI-only port has nowhere to send an audio cue, so it
/// has no bearing on any actual audio output.
#[test]
fn a_midi_only_monitor_does_not_affect_audio_outputs() {
    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Mono)
        .output(Kind::Mono)
        .midi_output()
        .direct(0, 0)
        .direct(0, 1)
        .build();
    rig.set_monitor(1, true);
    rig.set_solo(Target::Input(0), 1.0, true);
    rig.feed(0, &[0.25; 64]);
    rig.feed_midi(0, &[(3, &[0x90, 60, 96])]);
    rig.cycle().expect("audio beside a MIDI-only monitor");
    assert_eq!(rig.published(0, 0), &[0.25; 64]);
    assert_eq!(rig.published_midi(1), [(3, vec![0x90, 60, 96])]);
}

#[test]
fn plugin_only_output_and_bus_taps_are_available_to_listening() {
    for bus_tap in [false, true] {
        let mut rig = Rig::builder()
            .duration(64)
            .input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .output(Kind::Mono)
            .send(0, 0)
            .build();
        if bus_tap {
            rig.tap_builtin_into_bus(
                Target::Input(0),
                api::PluginKind::Reverb,
                plugin_settings(&[("mix", 100.0)]),
                dsp::OUTPUT_MAIN as u8,
                [(dsp::OUTPUT_DRY as u8, 0, ChannelMap::AUTO)],
            );
        } else {
            rig.tap_builtin(
                Target::Input(0),
                api::PluginKind::Reverb,
                plugin_settings(&[("mix", 100.0)]),
                dsp::OUTPUT_MAIN as u8,
                [(dsp::OUTPUT_DRY as u8, 0, ChannelMap::AUTO)],
            );
        }
        rig.set_monitor(1, true);
        rig.set_solo(
            if bus_tap {
                Target::Bus(0)
            } else {
                Target::Output(0)
            },
            1.0,
            true,
        );
        rig.feed(0, &[0.375; 64]);
        rig.cycle().expect("same-cycle plugin-only listening");
        assert_eq!(rig.published(1, 0), &[0.375; 64]);
        assert_eq!(rig.normal_output(0, 0), &[0.375; 64]);
        assert_eq!(rig.published(0, 0), &[0.375; 64]);
    }
}

#[test]
fn listening_to_an_external_synth_return_does_not_interrupt_its_midi_supply() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .input(Kind::Mono)
        .output(Kind::Mono)
        .midi_output()
        .output(Kind::Mono)
        .direct(0, 1)
        .direct(1, 0)
        .build();
    rig.set_monitor(2, true);
    rig.set_solo(Target::Input(1), 1.0, true);
    rig.feed(1, &[0.5; 64]);
    for data in [[0x90, 60, 100], [0x80, 60, 0]] {
        rig.feed_midi(0, &[(3, &data)]);
        rig.cycle().expect("external synth supply and return");
        assert_eq!(rig.published_midi(1), [(3, data.to_vec())]);
        assert_eq!(rig.published(2, 0), &[0.5; 64]);
        assert_eq!(rig.published(0, 0), &[0.5; 64]);
    }
}

#[test]
fn listening_to_a_synth_bus_keeps_internal_and_external_midi_running() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .output(Kind::Mono)
        .midi_output()
        .route(0, 0)
        .send(0, 0)
        .direct(0, 2)
        .builtin(
            Target::Bus(0),
            Insertion::PreFaderEffects,
            api::PluginKind::Synth,
        )
        .build();
    rig.set_monitor(1, true);
    rig.set_solo(Target::Bus(0), 1.0, true);
    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("synth strike while listening");
    assert_eq!(rig.published_midi(2), [(0, vec![0x90, 60, 100])]);
    assert!(peak(rig.published(1, 0)) > 0.0);
    assert_eq!(rig.published(1, 0), rig.normal_output(0, 0));
    assert_eq!(rig.published(0, 0), rig.normal_output(0, 0));
    rig.feed_midi(0, &[]);
    rig.set_solo(Target::Output(0), 1.0, true);
    rig.set_solo(Target::Bus(0), 1.0, false);
    rig.cycle()
        .expect("listen downstream without releasing notes");
    assert!(rig.published_midi(2).is_empty());
    assert!(peak(rig.published(1, 0)) > 0.0);
    rig.feed_midi(0, &[(0, &[0x80, 60, 0])]);
    rig.cycle().expect("real note release");
    assert_eq!(rig.published_midi(2), [(0, vec![0x80, 60, 0])]);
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

    rig.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        plugin_settings(&[("mix", 100.0)]),
        dsp::OUTPUT_MAIN as u8,
        [(dsp::OUTPUT_DRY as u8, 1, ChannelMap::AUTO)],
    );

    rig.feed(0, &ramp_block(64));
    settle(&mut rig);

    assert!(
        rig.plugin_meter(dsp::OUTPUT_MAIN as u8).left > 0.0,
        "an effect's main output read nothing while it was processing"
    );

    assert!(
        (rig.plugin_meter(dsp::OUTPUT_DRY as u8).left - 1.0).abs() < 0.01,
        "the dry output read {} rather than the block it was handed",
        rig.plugin_meter(dsp::OUTPUT_DRY as u8).left
    );

    assert_eq!(rig.plugin_meter(dsp::OUTPUT_WET as u8).left, 0.0);
}

/// **A plugin's inputs read too, and only while somebody is looking.** An input
/// is a port like any other and the editor draws a meter beside it — but unlike
/// an output, nothing else ever needs the reading, so taking it is a scan per
/// port per block that a shut window would be paying for nothing.
#[test]
fn an_effects_inputs_read_while_they_are_watched() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.tap_builtin(
        Target::Input(0),
        PluginKind::Reverb,
        plugin_settings(&[("mix", 100.0)]),
        dsp::OUTPUT_MAIN as u8,
        [],
    );

    rig.feed(0, &ramp_block(64));
    settle(&mut rig);

    assert_eq!(
        rig.plugin_port_meter(Direction::Input, dsp::INPUT_AUDIO as u8)
            .left,
        0.0,
        "an input read while nothing was drawing it"
    );

    rig.watch_attached_outputs(true);
    rig.feed(0, &ramp_block(64));
    settle(&mut rig);

    assert!(
        (rig.plugin_port_meter(Direction::Input, dsp::INPUT_AUDIO as u8)
            .left
            - 1.0)
            .abs()
            < 0.01,
        "a watched input read {} rather than the block it was handed",
        rig.plugin_port_meter(Direction::Input, dsp::INPUT_AUDIO as u8)
            .left
    );
}

/// **A plugin's live plot is read only while it is drawn, and never while the
/// plugin is bypassed.** Drawing its ports is not drawing its plot: the routing
/// matrix does the one without the other, and a reading taken for it would be
/// a scan per block that nothing shows.
#[test]
fn a_plugins_levels_are_taken_only_while_its_plot_is_drawn() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.attach_builtin(
        Target::Input(0),
        PluginKind::Limiter,
        plugin_settings(&[("threshold", -6.0), ("lookahead", 0.0)]),
        [].into(),
    );

    let silent = |rig: &Rig| rig.plugin_levels().input <= dsp::SILENCE_DB + 1.0;

    rig.feed(0, &vec![1.0f32; 64]);
    settle(&mut rig);
    assert!(silent(&rig), "a reading was taken with nothing drawing it");

    rig.watch_attached_outputs(true);
    rig.feed(0, &vec![1.0f32; 64]);
    settle(&mut rig);
    assert!(
        silent(&rig),
        "drawing the ports took a reading for the plot"
    );

    rig.watch_attached_outputs(false);
    rig.watch_attached_plot(true);
    rig.feed(0, &vec![1.0f32; 64]);
    settle(&mut rig);

    let levels = rig.plugin_levels();
    assert!(levels.input.abs() < 0.1, "a drawn plot read {levels:?}");
    assert!(
        (levels.reduction + 6.0).abs() < 0.5,
        "the limiter reduced by {} rather than down to its ceiling",
        levels.reduction
    );

    rig.watch_attached_plot(false);
    assert!(silent(&rig), "a closed plot kept its last reading");

    rig.watch_attached_plot(true);
    rig.set_attached_builtin_enabled(false);
    rig.feed(0, &vec![1.0f32; 64]);
    settle(&mut rig);
    assert!(silent(&rig), "a bypassed plugin took a reading");
}

/// **A strip's chain reads both of its ends, and only while somebody is
/// looking.** The routing matrix gives a chain one line and that line stands for
/// two signals — what the strip handed the chain, and what the chain hands on —
/// so a plugin that changes the level has to move the two apart. Gated like a
/// plugin's own ports: a chain nobody is drawing costs a scan per end per block
/// for nothing.
#[test]
fn a_chain_reads_both_its_ends_while_it_is_watched() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    // A compressor that never reduces — the threshold is at the top and the
    // ratio is unity — so all it does is add its makeup, which puts the far end
    // of the chain twice as loud as the near one.
    rig.tap_builtin(
        Target::Input(0),
        PluginKind::Compressor,
        plugin_settings(&[
            ("threshold", 0.0),
            ("ratio", 1.0),
            ("knee", 0.0),
            ("makeup", 6.0206),
        ]),
        dsp::OUTPUT_MAIN as u8,
        [],
    );

    rig.feed(0, &vec![0.5f32; 64]);
    settle(&mut rig);

    assert_eq!(
        rig.chain_meter(Target::Input(0), Direction::Input).left,
        0.0,
        "a chain end read while nothing was drawing it"
    );

    rig.watch_attached_outputs(true);
    rig.feed(0, &vec![0.5f32; 64]);
    settle(&mut rig);

    let entering = rig.chain_meter(Target::Input(0), Direction::Input).left;
    let leaving = rig.chain_meter(Target::Input(0), Direction::Output).left;

    assert!(
        (entering - 0.5).abs() < 0.01,
        "the chain was handed {entering} rather than the block fed into the strip"
    );

    assert!(
        (leaving - 1.0).abs() < 0.02,
        "the chain handed on {leaving} rather than the makeup applied to {entering}"
    );
}

/// **An effect on an input channel feeds a bus the way that channel's own send
/// does, in the same cycle.** That is the whole of this feature and the reason
/// the delivery had to move inside `Bus::mix`: a bus takes its sources there,
/// and `deliver_taps` runs long after. A tap that landed a cycle late would pass
/// a test that only settles, so this one reads the bus's own destination on the
/// very first cycle the block is fed.
#[test]
fn an_input_effect_feeds_a_bus_in_the_same_cycle() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        // The bus reaches an output port, but the input channel does not: what
        // arrives there arrived through the bus.
        .send(0, 0)
        .build();

    // A reverb rendering its dry output, tapped into the bus. The chain carries
    // the main output as usual; the dry is the one being sent.
    rig.tap_builtin_into_bus(
        Target::Input(0),
        PluginKind::Reverb,
        plugin_settings(&[("mix", 100.0)]),
        dsp::OUTPUT_MAIN as u8,
        [(dsp::OUTPUT_DRY as u8, 0, ChannelMap::AUTO)],
    );

    rig.feed(0, &ramp_block(64));
    rig.cycle().expect("a cycle");

    let published = rig.published(0, 0).to_vec();

    assert!(
        published.iter().any(|s| s.abs() > 0.0),
        "the bus published silence, so the tap did not reach it this cycle"
    );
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

    rig.watch_attached_outputs(false);

    let held = rig.plugin_meter(dsp::OUTPUT_DRY as u8).left;
    rig.feed(0, &ramp_block(64));
    settle(&mut rig);

    assert!(
        rig.plugin_meter(dsp::OUTPUT_DRY as u8).left < held * 0.9,
        "an unwatched output went on being rendered"
    );
}

/// **More than one output joined to the chain is the sum of them.** Read against
/// each output carried on its own, so the claim is arithmetic rather than a
/// number somebody wrote down.
#[test]
fn several_outputs_joined_to_the_chain_are_summed() {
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

    let carrying = |outputs: &[u8]| {
        let mut rig = build();
        rig.carry_builtin(
            Target::Input(0),
            PluginKind::Reverb,
            config.clone(),
            outputs.to_vec(),
        );
        rig.feed(0, &programme);
        settle(&mut rig);
        rig.published(0, 0).to_vec()
    };

    let wet = carrying(&[dsp::OUTPUT_MAIN as u8]);
    let dry = carrying(&[dsp::OUTPUT_DRY as u8]);
    let both = carrying(&[dsp::OUTPUT_MAIN as u8, dsp::OUTPUT_DRY as u8]);

    assert_eq!(dry, programme, "the dry output is what arrived");

    for (index, ((both, wet), dry)) in both.iter().zip(&wet).zip(&dry).enumerate() {
        assert!(
            (both - (wet + dry)).abs() < 1e-6,
            "frame {index}: two outputs joined gave {both}, not {wet} + {dry}"
        );
    }
}

/// **An input taken off the chain is not fed by it**, and with nothing routed
/// into it the plugin works silence -- so a slot fed by nothing and carrying its
/// main output leaves the strip silent rather than untouched. Untouched is what
/// taking the *output* off the chain says, and the two must not read alike.
#[test]
fn an_input_off_the_chain_is_fed_nothing() {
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

    let mut rig = build();
    rig.place_builtin(
        Target::Input(0),
        PluginKind::Eq,
        plugin_settings(&[]),
        api::ChainPorts {
            inputs: 0,
            ..api::ChainPorts::DEFAULT
        },
    );
    rig.feed(0, &programme);
    settle(&mut rig);

    assert!(
        rig.published(0, 0).iter().all(|s| s.abs() < 1e-6),
        "a slot fed by nothing carried something onward"
    );

    let mut fed = build();
    fed.place_builtin(
        Target::Input(0),
        PluginKind::Eq,
        plugin_settings(&[]),
        api::ChainPorts::DEFAULT,
    );
    fed.feed(0, &programme);
    settle(&mut fed);

    assert_eq!(fed.published(0, 0), &programme[..]);
}

/// A slot the chain does not carry on with leaves the strip carrying what it was
/// carrying, and still delivers everywhere it is tapped.
#[test]
fn a_slot_out_of_the_chain_leaves_the_strip_alone_and_still_delivers() {
    use api::PluginKind;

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
        [(dsp::OUTPUT_DRY as u8, 1, ChannelMap::AUTO)],
    );
    sent.feed(0, &programme);
    settle(&mut sent);

    assert_eq!(sent.published(0, 0), &programme[..]);

    assert_eq!(sent.published(1, 0), &programme[..]);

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

    rig.set_transport(true, true);
    rig.cycle().expect("cycle");

    let trimmed = block.iter().map(|s| s * 0.5).collect::<Vec<_>>();

    let mut out = vec![0.0f32; 128];
    assert_eq!(taken.drain(&mut out), 128);
    assert_eq!(
        out, trimmed,
        "the take holds the trim it was recorded through"
    );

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

    let live = vec![0.25f32; 128];
    let take = vec![0.5f32; 128];

    rig.feed(0, &live);
    assert!(feed.write(&[&take], 128));
    rig.cycle().expect("cycle");

    let mut out = vec![0.0f32; 128];
    assert_eq!(taken.drain(&mut out), 128);
    assert_eq!(out, live);

    assert_eq!(rig.published(0, 0), &vec![0.75f32; 128][..]);
}

/// **A take played in past the fader is heard downstream, chain or no chain.**
#[test]
fn a_take_played_in_after_the_effects_is_heard_with_no_effects_there() {
    let mut rig = Rig::builder()
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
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
/// strips and carries dim and cue with it.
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

    let take = vec![0.5f32; 128];
    assert!(second.write(&[&take], 128));
    rig.cycle().expect("cycle");

    assert_eq!(rig.published(0, 0), &vec![0.5f32; 128][..]);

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

    for _ in 0..8 {
        rig.cycle().expect("cycle");
    }

    assert_eq!(
        rig.mixer.playbacks.starved(),
        0,
        "an empty lane is silence, not a fault"
    );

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

    let _taken = rig.record(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, true);

    let block = ramp_block(128);

    for _ in 0..(48_000 * (crate::tracks::RING_SECONDS + 2) / 128) {
        rig.feed(0, &block);
        rig.cycle().expect("cycle");
    }

    assert!(
        rig.mixer.window.track_overruns > 0,
        "a full ring should report dropped blocks"
    );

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

    let stale = vec![0.5f32; 128];
    assert!(feed.write(&[&stale], 128));
    assert!(feed.write(&[&stale], 128));

    rig.seek();

    rig.cycle().expect("cycle");
    assert_eq!(rig.published(0, 0), &vec![0.0f32; 128][..]);

    rig.cycle().expect("cycle");
    assert_eq!(rig.published(0, 0), &vec![0.0f32; 128][..]);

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

    rig.set_transport(false, false);
    assert!(feed.write(&[&vec![0.5f32; 128]], 128));
    rig.cycle().expect("cycle");

    rig.seek();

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

    let second = first + 8;
    let slot = rig.mixer.input_channels.get(PortIndex::new(first as u32));
    let (slot, channel) = slot.expect("the rig's own port should be registered");

    rig.mixer
        .input_channels
        .insert(PortIndex::new(second as u32), slot, channel);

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

    rig.transport.feed_events(0, 0, &[]);
    rig.cycle().expect("cycle");
    assert!(rig.transport.published_events(0).is_empty());
}

/// **A MIDI input port's channel buffer is not routed as audio.** The feed
/// picker offers every strip whatever it carries, so an audio lane can be
/// pointed at a MIDI input port, and what it sums lands in the channel's
/// buffer. Every guard downstream of an input port asked the destination's
/// format alone, so a bus and a direct out carried that buffer as if it were
/// samples. A port that carries messages carries nothing else.
#[test]
fn a_midi_input_ports_buffer_is_not_routed_as_audio() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .direct(0, 0)
        .build();

    let mut feed = rig.play(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, false);

    let take = vec![0.5f32; 64];
    assert!(feed.write(&[&take], 64));

    rig.cycle().expect("cycle");

    assert!(
        rig.published(0, 0).iter().all(|&s| s == 0.0),
        "the buffer of a port that carries messages reached the output through its bus send or its direct out"
    );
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

    rig.cycle().expect("cycle");
    assert_eq!(rig.mixer.window.output_events_dropped, 1);
}

/// **A MIDI port with nothing to say hands its buffer straight back**, rather
/// than publishing a sequence carrying no messages.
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

    assert_eq!(rig.mixer.window.output_events_dropped, 0);

    rig.transport.feed_events(0, 0, &[]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x90, 67, 100])],
        "what did not fit leads the next cycle"
    );
}

/// **A message larger than the whole buffer is dropped and counted**, rather
/// than carried for ever with everything behind it.
#[test]
fn a_message_larger_than_the_buffer_is_dropped_rather_than_blocking_the_port() {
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
        "a message that cannot fit an empty buffer still publishes nothing"
    );
    assert_eq!(
        rig.mixer.window.output_events_dropped, 1,
        "but the desk says it gave up on one, which is the whole difference: a \
         message that went in and did not come out is signal lost, and the \
         counter defined as exactly that has to move"
    );

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x90, 60, 100])],
        "the message behind it goes out on the next cycle"
    );

    assert_eq!(rig.mixer.window.output_events_dropped, 1);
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

    rig.mixer.inputs[0].outputs[0].channels = api::ChannelMap::NONE;

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 64, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x80, 60, 0])],
        "the new note went through an unticked route, or the old one was left sounding"
    );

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

    crate::audio::control::remove_port(&mut rig.mixer, 0, api::Direction::Input);

    rig.transport.feed_events(0, 0, &[]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x80, 60, 0]), (0, vec![0x80, 64, 0])],
        "deleting the channel left both notes sounding on the far synth"
    );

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

    rig.cycle().expect("cycle");
    assert_eq!(rig.meter(Target::Input(0)).midi, 0.0);

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.meter(Target::Input(0)).midi,
        101.0 / 128.0,
        "the bar should stand at the velocity the note was played at"
    );

    let levels = rig.meter(Target::Input(0));
    assert_eq!(
        (levels.left, levels.right),
        (0.0, 0.0),
        "a sequence has no samples, so neither channel should have moved"
    );

    assert_eq!(rig.meter(Target::Output(0)).midi, 101.0 / 128.0);

    rig.transport.feed_events(0, 0, &[]);
    rig.cycle().expect("cycle");

    let fallen = rig.meter(Target::Input(0)).midi;
    assert!(
        fallen > 0.0 && fallen < 101.0 / 128.0,
        "the meter should be releasing, got {fallen}"
    );
}

/// **A strip that carries notes reads what was played, not only how hard.** A
/// velocity is enough to drive a bar and cannot name an event, so the message
/// itself rides the same 60fps sample path - packed on the audio thread, read
/// as words in the browser.
#[test]
fn a_midi_meter_carries_the_message_that_moved_it() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.cycle().expect("cycle");

    assert!(
        rig.meter(Target::Input(0)).message.is_empty(),
        "a channel nobody has played said something"
    );

    rig.transport.feed_events(0, 0, &[(0, &[0x92, 60, 96])]);
    rig.cycle().expect("cycle");

    let played = api::MidiMessage::Voice {
        control: api::MidiControl {
            channel: 2,
            kind: api::MidiControlKind::Note,
            number: 60,
        },
        value: 96,
        held: true,
    };

    assert_eq!(rig.meter(Target::Input(0)).message.read(), played);
    assert_eq!(
        rig.meter(Target::Output(0)).message.read(),
        played,
        "the far end of the direct out read a different message"
    );
}

/// **The reading holds where the bar falls.** A level says how loud something
/// is now and decays to nothing; a message says what was last played, and that
/// goes on being true through every cycle that carries nothing - so a hand off
/// the keys leaves the last note named rather than the reading emptying.
#[test]
fn the_message_holds_while_the_bar_falls() {
    let mut rig = Rig::builder().duration(64).midi_input().build();

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 64, 40])]);
    rig.cycle().expect("cycle");

    let struck = rig.meter(Target::Input(0));

    rig.transport.feed_events(0, 0, &[]);
    rig.cycle().expect("cycle");
    rig.cycle().expect("cycle");

    let after = rig.meter(Target::Input(0));

    assert!(after.midi < struck.midi, "the bar should have fallen");
    assert_eq!(
        after.message, struck.message,
        "the reading forgot what was played"
    );
}

/// **A note-off is the last thing that was played and is read as one.** It
/// carries no velocity to mark, so the pass that folds the loudest message of a
/// cycle into the bar skips it entirely - and a strip whose reading stopped at
/// the note-on would go on naming a key nobody is holding.
#[test]
fn a_released_key_is_the_last_thing_the_reading_says() {
    let mut rig = Rig::builder().duration(64).midi_input().build();

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 96])]);
    rig.cycle().expect("cycle");

    rig.transport.feed_events(0, 0, &[(0, &[0x80, 60, 0])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.meter(Target::Input(0)).message.read(),
        api::MidiMessage::Voice {
            control: api::MidiControl {
                channel: 0,
                kind: api::MidiControlKind::Note,
                number: 60,
            },
            value: 0,
            held: false,
        }
    );
}

/// **A clock does not wipe the note that was played.** A desk taking MIDI clock
/// is sent one several times a block and nobody played any of them, so a
/// reading that latched whatever arrived last would stand empty through a
/// performance.
#[test]
fn a_clock_is_not_something_somebody_played() {
    let mut rig = Rig::builder().duration(64).midi_input().build();

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 96])]);
    rig.cycle().expect("cycle");

    let played = rig.meter(Target::Input(0)).message;
    assert!(!played.is_empty());

    rig.transport
        .feed_events(0, 0, &[(0, &[0xf8]), (16, &[0xf8]), (32, &[0xfe])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.meter(Target::Input(0)).message,
        played,
        "a clock took the reading away from the note"
    );
}

/// **A bus reads what crossed it too**, which is what makes the reading a
/// property of a strip rather than of an input port.
#[test]
fn a_midi_bus_reads_the_message_it_merged() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_bus()
        .route(0, 0)
        .build();

    rig.transport.feed_events(0, 0, &[(0, &[0xb3, 7, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.meter(Target::Bus(0)).message.read(),
        api::MidiMessage::Voice {
            control: api::MidiControl {
                channel: 3,
                kind: api::MidiControlKind::Controller,
                number: 7,
            },
            value: 100,
            held: false,
        }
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

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 0])]);
    rig.cycle().expect("cycle");

    let released = rig.meter(Target::Input(0)).midi;
    assert_eq!(released, 1.0 / 128.0, "a release has to be visible");
    assert!(
        released > 0.0,
        "a release must not read as no message at all"
    );

    rig.transport.feed_events(0, 0, &[(0, &[0xb0, 7, 0])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.meter(Target::Input(0)).midi,
        1.0,
        "a Control Change message has no velocity, so it maxes the bar"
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

    for output in [0, 1] {
        assert_eq!(
            rig.transport.published_events(output),
            [(0, vec![0x90, 60, 100]), (32, vec![0x90, 64, 100])],
            "destination {output} did not get the whole merge"
        );
    }
}

/// **Unrouting a bus source mid-chord finishes what it was holding.** The mute
/// and the solo cases were covered and this one was not, and it is the one that
/// could not work: a link is put in `input_slots` by `enabled`, so unticking it
/// takes it out of the list *before* the event pass can walk it and reach the
/// release branch written for it. What was down stayed down on every
/// destination, with no key anywhere to let go of.
///
/// Found while giving a synthesizer a tail, because that is the case where it
/// bites in this process rather than on somebody else's synth: the note-offs
/// were never generated at all, so no tail could have delivered them.
#[test]
fn unrouting_a_bus_source_mid_chord_finishes_what_it_was_holding() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_bus()
        .midi_output()
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.transport
        .feed_events(0, 0, &[(0, &[0x90, 60, 100]), (8, &[0x90, 64, 100])]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.transport.published_events(0).len(), 2);

    rig.unroute(0, 0);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x80, 60, 0]), (0, vec![0x80, 64, 0])],
        "unticking the route left the chord sounding on every destination"
    );

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 67, 100])]);
    rig.cycle().expect("cycle");

    assert!(
        rig.transport.published_events(0).is_empty(),
        "an unrouted source went on playing"
    );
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

/// **And it finishes only what that source started, at every destination.**
/// The release itself is `unrouting_a_bus_source_mid_chord_finishes_what_it_was_holding`;
/// this is the wider shape of the same fix, and what it adds is that the scan
/// is per link rather than per bus: a second source still routed goes on
/// sounding, and the note-offs reach both destinations. The mute at the end
/// reads the destination trackers back - it says only the surviving note,
/// which is how a chord released through the merge is known to have been
/// observed there rather than sent around it.
#[test]
fn disabling_a_bus_link_finishes_the_notes_it_started() {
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

    rig.transport
        .feed_events(0, 0, &[(0, &[0x90, 60, 100]), (8, &[0x90, 64, 100])]);
    rig.transport.feed_events(1, 0, &[(16, &[0x90, 67, 100])]);
    rig.cycle().expect("cycle");

    rig.transport.feed_events(0, 0, &[]);
    rig.transport.feed_events(1, 0, &[]);
    rig.unroute(0, 0);
    rig.cycle().expect("cycle");

    for output in [0, 1] {
        assert_eq!(
            rig.transport.published_events(output),
            [(0, vec![0x80, 60, 0]), (0, vec![0x80, 64, 0])],
            "destination {output} was left holding the unrouted source's chord"
        );
    }

    rig.cycle().expect("cycle");

    for output in [0, 1] {
        assert!(
            rig.transport.published_events(output).is_empty(),
            "destination {output} was finished twice"
        );
    }

    rig.set_mute(Target::Bus(0), 1.0, true);
    rig.cycle().expect("cycle");

    for output in [0, 1] {
        assert_eq!(
            rig.transport.published_events(output),
            [(0, vec![0x80, 67, 0])],
            "destination {output} still believed the unrouted source's chord was sounding"
        );
    }
}

/// **A channel that stops carrying events finishes what it left sounding.**
/// The port is still there and still delivering - it is the messages that
/// stopped - so nothing about the route says the note ended. The merge is the
/// only place that knows, and it is where anything reading the merge, a chain
/// on the bus included, is waiting to be told.
#[test]
fn a_channel_that_stops_carrying_events_finishes_its_notes() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_bus()
        .midi_output()
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.transport
        .feed_events(0, 0, &[(0, &[0x90, 60, 100]), (8, &[0x90, 64, 100])]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.transport.published_events(0).len(), 2);

    rig.stop_carrying_events(0);
    rig.feed(0, &vec![0.0f32; 64]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x80, 60, 0]), (0, vec![0x80, 64, 0])],
        "a channel that stopped carrying events dropped its chord instead of finishing it"
    );

    rig.cycle().expect("cycle");
    assert!(
        rig.transport.published_events(0).is_empty(),
        "the chord was finished twice"
    );
}

/// **A source port that goes away finishes what it left on a bus**, the same as
/// what it left on a direct out. The unrouted-link scan cannot reach this one
/// on its own: `remove_port` resets the link, and a link reset to nothing is
/// indistinguishable from one that never held anything. So the notes are the
/// one part of it that survives being wiped, and the scan finds them next
/// cycle.
#[test]
fn removing_a_bus_source_finishes_the_notes_it_left() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_bus()
        .midi_output()
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.transport
        .feed_events(0, 0, &[(0, &[0x90, 60, 100]), (8, &[0x90, 64, 100])]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.transport.published_events(0).len(), 2);

    crate::audio::control::remove_port(&mut rig.mixer, 0, api::Direction::Input);

    rig.transport.feed_events(0, 0, &[]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x80, 60, 0]), (0, vec![0x80, 64, 0])],
        "deleting the source left its chord sounding through the bus"
    );

    rig.cycle().expect("cycle");
    assert!(rig.transport.published_events(0).is_empty());
}

/// **A destination that is deleted takes what it was holding with it.** The
/// source side of `remove_port` hands its trackers over and the destination
/// side wiped one half and left the other, so a bus went on believing a slot
/// was holding a chord after the strip that was holding it had gone. Slots are
/// recycled the moment they are freed - deleting one strip and adding another
/// reuses the same index - and the next strip inherits that belief: the first
/// thing that closes the path tells a synth to stop notes it never played,
/// and the note it *is* playing is not among them.
///
/// The far synth on the deleted strip cannot be told anything: its channel
/// index and its buffer are gone before `remove_port` runs. What can be got
/// right is that nobody else is told in its place.
#[test]
fn a_deleted_destination_leaves_no_notes_for_the_next_strip() {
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

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    for output in [0, 1] {
        assert_eq!(rig.published_midi(output), [(0, vec![0x90, 60, 100])]);
    }

    rig.feed_midi(0, &[]);

    let slot = rig.output_port(1, 0);
    crate::audio::control::remove_port(&mut rig.mixer, slot, api::Direction::Output);

    rig.reseat_output(1, api::PortId::new(9_001), Some(Format::Midi));
    rig.send_to(0, 1);

    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(1).is_empty(),
        "the new strip was handed the note the deleted one was holding"
    );

    rig.set_mute(Target::Bus(0), 1.0, true);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published_midi(0),
        [(0, vec![0x80, 60, 0])],
        "the destination that is still there was left holding the note"
    );

    assert!(
        rig.published_midi(1).is_empty(),
        "the new strip was told to stop a note it never played"
    );
}

/// **Notes owed to a destination are owed to that destination**, and a slot on
/// its own does not say which one it is. The queue a removed route hands its
/// trackers to is drained a cycle later, and a slot freed in one pass is handed
/// to the next port added in the same pass, so by then the index can name
/// somebody else entirely.
#[test]
fn notes_owed_to_a_destination_are_not_paid_to_its_replacement() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.published_midi(0).len(), 1);

    rig.feed_midi(0, &[]);

    crate::audio::control::remove_port(&mut rig.mixer, 0, api::Direction::Input);
    rig.reseat_output(0, api::PortId::new(9_001), Some(Format::Midi));

    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(0).is_empty(),
        "the strip that took the slot was told to stop somebody else's note"
    );
}

#[test]
fn retired_routes_release_large_chords_through_a_partly_full_output() {
    for retirement in 0..5 {
        let builder = Rig::builder()
            .duration(64)
            .midi_input()
            .midi_input()
            .midi_bus()
            .midi_output()
            .direct(1, 0);
        let mut rig = if retirement == 0 || retirement == 4 {
            builder.direct(0, 0).build()
        } else {
            builder.route(0, 0).send(0, 0).build()
        };
        // Leave one pitch to an independent source, on the same MIDI channel.
        let chord: Vec<_> = (0..16)
            .flat_map(|channel| (0..128).map(move |note| [0x90 | channel, note, 100]))
            .filter(|message| message[0] != 0x9f || message[1] != 127)
            .chain((0..16).map(|channel| [0xb0 | channel, 64, 127]))
            .collect();
        for chunk in chord.chunks(512) {
            let events: Vec<_> = chunk.iter().map(|data| (0, data.as_slice())).collect();
            rig.feed_midi(0, &events);
            rig.cycle().expect("chord admitted");
            assert_eq!(rig.published_midi(0).len(), chunk.len());
        }
        rig.feed_midi(0, &[]);
        rig.feed_midi(1, &[(0, &[0x9f, 127, 100])]);
        rig.cycle().expect("independent source held");

        rig.transport.set_event_capacity(0, 127);
        rig.feed_midi(1, &vec![(0, &[0xf8][..]); 900]);
        rig.cycle().expect("output partly full");
        rig.feed_midi(1, &[]);
        match retirement {
            0 => crate::audio::control::remove_port(&mut rig.mixer, 0, Direction::Input),
            1 => rig.unroute(0, 0),
            2 => rig.set_mute(Target::Bus(0), 1.0, true),
            3 => {
                let id = rig.mixer.buses[0].id;
                crate::audio::control::remove_bus(&mut rig.mixer, id);
            }
            _ => rig.set_mute(Target::Input(0), 1.0, true),
        }
        let mut released = std::collections::BTreeSet::new();
        for _ in 0..30 {
            rig.cycle().expect("release retry");
            for (_, message) in rig.published_midi(0) {
                if message.as_slice() == [0xf8] {
                    continue;
                }
                assert!(
                    released.insert(message.clone()),
                    "retirement {retirement}: repeated release"
                );
            }
        }
        let expected: std::collections::BTreeSet<_> = chord
            .iter()
            .map(|message| {
                if message[0] & 0xf0 == 0x90 {
                    vec![message[0] - 0x10, message[1], 0]
                } else {
                    vec![message[0], 64, 0]
                }
            })
            .collect();
        assert_eq!(released, expected, "retirement {retirement}: lost release");
        assert!(rig.mixer.midi_pending.is_empty());
        assert_eq!(rig.mixer.window.output_events_dropped, 0);
        rig.set_mute(Target::Input(1), 1.0, true);
        rig.cycle().expect("independent note still held");
        assert_eq!(rig.published_midi(0), [(0, vec![0x8f, 127, 0])]);
    }
}

#[test]
fn a_rejected_off_is_retried_before_a_later_cycle_retrigger() {
    for bus in [false, true] {
        let builder = Rig::builder()
            .duration(64)
            .midi_input()
            .midi_input()
            .midi_bus()
            .midi_output()
            .direct(0, 0);
        let mut rig = if bus {
            builder.route(1, 0).send(0, 0).build()
        } else {
            builder.direct(1, 0).build()
        };
        rig.feed_midi(1, &[(0, &[0x90, 60, 100])]);
        rig.cycle().expect("note held");
        rig.feed_midi(1, &[]);
        rig.transport.set_event_capacity(0, 1);
        rig.feed_midi(0, &vec![(0, &[0xf8][..]); 1024]);
        rig.cycle().expect("1023 carried clocks");
        rig.feed_midi(0, &[(0, &[0xf8])]);
        rig.feed_midi(1, &[(0, &[0x80, 60, 0])]);
        rig.cycle().expect("off rejected by full output");
        rig.feed_midi(0, &[]);
        rig.feed_midi(1, &[]);
        rig.transport.set_event_capacity(0, 1024);
        rig.cycle()
            .expect("old off retried without another source event");
        let offs: Vec<_> = rig
            .published_midi(0)
            .iter()
            .filter(|(_, data)| data.len() == 3)
            .cloned()
            .collect();
        assert_eq!(offs, [(0, vec![0x80, 60, 0])]);
        rig.feed_midi(1, &[(4, &[0x90, 60, 100])]);
        rig.cycle().expect("later retrigger");
        assert_eq!(rig.published_midi(0), [(4, vec![0x90, 60, 100])]);
        rig.feed_midi(1, &[]);
        rig.cycle().expect("no stale off");
        assert!(rig.published_midi(0).is_empty());
        assert_eq!(rig.mixer.window.output_events_dropped, 0);
    }
}

#[test]
fn a_silenced_playback_retries_more_than_one_buffer_of_note_releases() {
    for (target, retirement) in [Target::Input(0), Target::Bus(0), Target::Output(0)]
        .into_iter()
        .flat_map(|target| (0..3).map(move |retirement| (target, retirement)))
    {
        let mut rig = Rig::builder()
            .duration(64)
            .midi_input()
            .midi_bus()
            .midi_output()
            .route(0, 0)
            .send(0, 0)
            .build();
        let mut producer = rig.play_events(target, Insertion::PreFader);
        rig.set_transport(true, false);
        for batch in 0..4u8 {
            for channel in batch * 4..batch * 4 + 4 {
                for note in 0..128 {
                    assert!(producer.write(
                        u64::from(batch) * 64,
                        MIDI_1_0,
                        &[0x90 | channel, note, 100]
                    ));
                }
            }
            rig.cycle().expect("playback chord");
            assert_eq!(rig.published_midi(0).len(), 512);
        }
        rig.transport.set_event_capacity(0, 127);
        match retirement {
            0 => rig.drop_lane(0),
            1 => rig.set_transport(false, false),
            _ => rig.lane_state(0, true, false),
        }
        let mut released = std::collections::BTreeSet::new();
        for _ in 0..24 {
            rig.cycle().expect("retired playback release");
            for (_, data) in rig.published_midi(0) {
                assert_eq!(data[0] & 0xf0, 0x80);
                assert!(
                    released.insert(data.clone()),
                    "retired playback repeated an off"
                );
            }
        }
        assert_eq!(
            released.len(),
            2048,
            "retired playback lost its second buffer"
        );
        assert_eq!(rig.mixer.window.output_events_dropped, 0);
    }
}

#[test]
fn a_playback_keeps_due_records_that_do_not_fit_its_cycle_buffer() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();
    let mut producer = rig.play_events(Target::Input(0), Insertion::PreFader);
    assert!(producer.write(0, MIDI_1_0, &[0x90, 60, 100]));
    for _ in 1..1024 {
        assert!(producer.write(0, MIDI_1_0, &[0xf8]));
    }
    assert!(producer.write(0, MIDI_1_0, &[0x80, 60, 0]));
    rig.set_transport(true, false);
    rig.cycle().expect("full playback buffer");
    assert_eq!(rig.published_midi(0).len(), 1024);
    rig.cycle().expect("due off retained in records");
    assert_eq!(rig.published_midi(0), [(0, vec![0x80, 60, 0])]);
    rig.set_transport(false, false);
    rig.cycle().expect("no duplicate stop release");
    assert!(rig.published_midi(0).is_empty());
}

#[test]
fn an_oversized_playback_record_does_not_block_later_notes() {
    let mut rig = Rig::builder().duration(64).midi_output().build();
    let mut producer = rig.play_events(Target::Output(0), Insertion::PreFader);
    let oversized = vec![0xf0; super::events::EVENT_BYTES + 1];
    assert!(producer.write(0, MIDI_1_0, &oversized));
    assert!(producer.write(64, MIDI_1_0, &[0x90, 60, 100]));
    rig.set_transport(true, false);
    rig.cycle().expect("permanent rejection");
    assert!(rig.published_midi(0).is_empty());
    assert_eq!(rig.mixer.window.output_events_dropped, 1);
    rig.cycle().expect("later record progresses");
    assert_eq!(rig.published_midi(0), [(0, vec![0x90, 60, 100])]);
    assert_eq!(rig.mixer.window.output_events_dropped, 1);
}

/// **A destination attached while the desk is running is delivered to**, and
/// the tracker that takes was grown on the control plane rather than inside
/// the cycle. `BusData::deliver_events` reads that list on the audio
/// thread, which never allocates, and the capacity is what says the growth
/// happened where it was meant to: a list that is only ever grown in the cycle
/// is one an audio thread can be made to wait on a lock for.
#[test]
fn a_destination_attached_at_runtime_costs_the_cycle_no_allocation() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_bus()
        .midi_output()
        .midi_output()
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");
    assert!(rig.published_midi(1).is_empty());

    rig.send_to(0, 1);

    let capacity = rig.mixer.buses[0].notes.capacity();

    assert!(
        rig.mixer.buses[0].notes.len() > rig.output_port(1, 0),
        "the destination's tracker was not provisioned when it was attached"
    );

    rig.feed_midi(0, &[(0, &[0x90, 64, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published_midi(1),
        [(0, vec![0x90, 64, 100])],
        "a destination attached while the desk was running got nothing"
    );

    assert_eq!(
        rig.mixer.buses[0].notes.capacity(),
        capacity,
        "the cycle grew the tracker list, which is an allocation on the audio thread"
    );

    rig.set_mute(Target::Bus(0), 1.0, true);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published_midi(1),
        [(0, vec![0x80, 64, 0])],
        "and it was left holding what it was sent"
    );
}

/// **A bus takes a keyboard and a microphone side by side.** `main` is an audio
/// bus and every bus a desk starts with is; being able to carry messages is not
/// something a second bus has to be made for. Each source leaves by the
/// destination that can carry it, and neither is in the other's way.
#[test]
fn a_bus_carries_a_keyboard_and_a_microphone_side_by_side() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .midi_input()
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .midi_output()
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    let block = ramp_block(64);
    rig.feed(0, &block);
    rig.feed_midi(1, &[(0, &[0x90, 60, 100])]);

    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published(0, 0),
        &block[..],
        "the microphone did not reach the speakers"
    );

    assert_eq!(
        rig.published_midi(1),
        [(0, vec![0x90, 60, 100])],
        "the keyboard did not reach the synth"
    );
}

/// **Neither pass reads what the other wrote.** A keyboard summed as samples
/// would be a click on the speakers and a microphone merged as messages would be
/// nonsense at the synth; both destinations are on the same bus here, and each
/// gets one of the two and nothing of the other.
#[test]
fn what_a_bus_merges_is_not_what_it_sums() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .midi_input()
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .midi_output()
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);
    rig.feed_midi(1, &[(0, &[0x90, 60, 100])]);

    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(0).is_empty(),
        "samples were published as messages"
    );

    assert!(
        rig.published(1, 0).iter().all(|&s| s == 0.0),
        "messages were published as samples"
    );
}

/// **A bus hands the traffic window what the event pass merged, and only where
/// somebody is listening.**
///
/// The whole of the tap. What it reads is the buffer `merge_buses` filled, so
/// the audio pass is not involved and the event pass pays nothing for a watch
/// nobody asked for. The third drain is the part worth pinning: the buffer is
/// one cycle's traffic and not a log, so a turn of the control loop that no
/// cycle ran under has to say nothing rather than say the last cycle again.
#[test]
fn a_watched_bus_hands_over_what_it_merged() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .bus(Kind::Mono)
        .route(0, 0)
        .build();

    let bus = rig.mixer.buses[0].id;

    let drain = |rig: &mut Rig| {
        let mut heard = Vec::new();

        rig.mixer
            .drain_bus_traffic(&mut |id, data| heard.push((id, data.to_vec())));

        heard
    };

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    assert!(
        drain(&mut rig).is_empty(),
        "a bus nobody is listening to was still reported"
    );

    rig.mixer.watch_buses(&[bus]);

    rig.feed_midi(0, &[(0, &[0x90, 62, 96])]);
    rig.cycle().expect("cycle");

    assert_eq!(drain(&mut rig), [(bus, vec![0x90, 62, 96])]);

    assert!(
        drain(&mut rig).is_empty(),
        "the same message was handed over twice"
    );
}

/// **What a bus takes part in is a question about what is routed into it**, not
/// about what kind it was made as, and each pass skips a bus with nothing of its
/// own to do. What it was made as still stops one answer: a bus with no audio
/// layout has no channels to sum into, so a microphone routed into it reaches
/// nowhere and the bus says so.
#[test]
fn a_pass_visits_a_bus_only_where_something_of_its_kind_reaches_it() {
    let carries = |rig: &Rig| {
        (
            rig.mixer.buses[0].carries.audio,
            rig.mixer.buses[0].carries.events,
        )
    };

    let both = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .midi_input()
        .bus(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .build();

    assert_eq!(carries(&both), (true, true));

    let keyboard_only = Rig::builder()
        .duration(64)
        .midi_input()
        .bus(Kind::Mono)
        .route(0, 0)
        .build();

    assert_eq!(
        carries(&keyboard_only),
        (false, true),
        "an audio bus nothing audio reaches was still summed"
    );

    let microphone_only = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .midi_bus()
        .route(0, 0)
        .build();

    assert_eq!(
        carries(&microphone_only),
        (false, false),
        "a bus of notes claimed audio it has no channels to sum"
    );

    let idle = Rig::builder().duration(64).bus(Kind::Mono).build();

    assert_eq!(
        carries(&idle),
        (false, false),
        "a bus nothing reaches at all claimed to carry what it was made as"
    );

    let idle_midi = Rig::builder().duration(64).midi_bus().build();

    assert_eq!(carries(&idle_midi), (false, false));
}

/// **A generator makes audio out of nothing, so a bus with one in its chain is
/// live with nothing routed into it.** This is the whole reason what a strip
/// carries cannot be read off its routes alone, and the reason a plugin has to
/// declare it: `dsp::Source` is what says so, and byte-for-byte the generator's
/// declaration was an equalizer's until it did.
#[test]
fn a_generator_in_the_chain_is_a_source_all_by_itself() {
    use api::PluginKind;

    let carries = |rig: &Rig| {
        (
            rig.mixer.buses[0].carries.audio,
            rig.mixer.buses[0].carries.events,
        )
    };

    for insertion in [Insertion::PreFader, Insertion::PostFader] {
        let generated = Rig::builder()
            .duration(64)
            .bus(Kind::Mono)
            .builtin(Target::Bus(0), insertion, PluginKind::Generator)
            .build();

        assert_eq!(
            carries(&generated),
            (true, false),
            "a bus generating its own signal at {insertion:?} was called empty"
        );
    }

    let shaped = Rig::builder()
        .duration(64)
        .bus(Kind::Mono)
        .builtin(Target::Bus(0), Insertion::PreFader, PluginKind::Eq)
        .build();

    assert_eq!(
        carries(&shaped),
        (false, false),
        "a plugin that only shapes what it is given was read as a source"
    );

    let mut bypassed = Rig::builder()
        .duration(64)
        .bus(Kind::Mono)
        .builtin(Target::Bus(0), Insertion::PreFader, PluginKind::Generator)
        .build();

    bypassed.set_builtin_enabled(0, false);
    bypassed.mixer.refresh_feeds();

    assert_eq!(
        carries(&bypassed),
        (false, false),
        "a generator somebody switched off was still counted as a source"
    );

    bypassed.set_builtin_enabled(0, true);
    bypassed.mixer.refresh_feeds();

    assert_eq!(
        carries(&bypassed),
        (true, false),
        "switching the generator back on did not bring the bus back"
    );
}

/// **What a generator is set to is a runtime value and never moves this.** A
/// strip that greyed as its level was turned down would make routing follow a
/// knob, so the level and the mix are both left where they would silence it and
/// the answer has to stay the same.
#[test]
fn what_a_generator_carries_does_not_follow_its_knobs() {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};

    use crate::plugins::ConfigKey;

    let mut settings = BTreeMap::new();

    settings.insert(
        "level".parse::<ConfigKey>().expect("descriptor key"),
        Value::f64(-60.0),
    );

    settings.insert(
        "mix".parse::<ConfigKey>().expect("descriptor key"),
        Value::f64(0.0),
    );

    let mut rig = Rig::builder().duration(64).bus(Kind::Mono).build();

    rig.attach_builtin(Target::Bus(0), PluginKind::Generator, settings, Vec::new());

    rig.mixer.refresh_feeds();

    assert!(
        rig.mixer.buses[0].carries.audio,
        "a generator turned all the way down stopped counting as a source"
    );
}

#[test]
fn an_input_generator_keeps_sounding_after_its_format_is_removed() {
    for at in [Insertion::PreFader, Insertion::PostFader] {
        let make = || {
            Rig::builder()
                .duration(64)
                .input(Kind::Mono)
                .output(Kind::Mono)
                .direct(0, 0)
                .builtin(Target::Input(0), at, api::PluginKind::Generator)
                .build()
        };
        let mut linked = make();
        let mut unnegotiated = make();

        linked.cycle().expect("linked cycle");
        unnegotiated.cycle().expect("initial cycle");

        // Keep transport visits, as PipeWire does after removing the last mix.
        unnegotiated.connected(0, false, false);
        let port = PortIndex::new(unnegotiated.input_port(0, 0) as u32);
        unnegotiated.mixer.set_format(Direction::Input, port, None);

        for cycle in 0..4 {
            linked.cycle().expect("reference cycle");
            unnegotiated.cycle().expect("unnegotiated cycle");

            assert!(!unnegotiated.mixer.inputs[0].channels[0].active);
            assert!(unnegotiated.input_walked(0), "{at:?}, cycle {cycle}");
            assert!(
                unnegotiated.published(0, 0).iter().any(|&v| v != 0.0),
                "{at:?}, cycle {cycle}: generator stopped after format removal"
            );
            assert_eq!(
                unnegotiated.published(0, 0),
                linked.published(0, 0),
                "{at:?}, cycle {cycle}: format removal interrupted the generator"
            );
        }
    }
}

/// A generator needs an audio width; MIDI capability alone supplies no samples.
#[test]
fn a_ports_own_chain_decides_what_it_carries() {
    use api::PluginKind;

    let plain = Rig::builder().duration(64).midi_input().build();

    assert_eq!(
        (
            plain.mixer.inputs[0].carries.audio,
            plain.mixer.inputs[0].carries.events
        ),
        (false, true),
        "a keyboard with nothing on it was read as audio"
    );

    let mut generated = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Mono)
        .output(Kind::Mono)
        .direct(0, 0)
        .builtin(Target::Input(0), Insertion::PreFader, PluginKind::Generator)
        .build();

    assert_eq!(
        (
            generated.mixer.inputs[0].carries.audio,
            generated.mixer.inputs[0].carries.events
        ),
        (true, true),
        "a keyboard whose chain generates audio did not carry it"
    );

    generated.connected(0, false, true);
    generated.unplug(0);
    generated.cycle().expect("generated cycle");
    assert!(
        generated.input_walked(0),
        "the generator must run without delivery"
    );
    assert!(
        generated
            .published(0, 0)
            .iter()
            .any(|&sample| sample != 0.0)
    );

    let output = Rig::builder()
        .duration(64)
        .mixed_output(Kind::Mono)
        .builtin(
            Target::Output(0),
            Insertion::PostFader,
            PluginKind::Generator,
        )
        .build();

    assert_eq!(
        (
            output.mixer.outputs[0].carries.audio,
            output.mixer.outputs[0].carries.events
        ),
        (true, false),
        "an output port's chain was not read the way an input port's is"
    );

    let mut no_audio = Rig::builder()
        .duration(64)
        .midi_input()
        .output(Kind::Mono)
        .direct(0, 0)
        .builtin(Target::Input(0), Insertion::PreFader, PluginKind::Generator)
        .build();
    no_audio.cycle().expect("no audio cycle");
    assert!(!no_audio.mixer.inputs[0].carries.audio);
    assert!(no_audio.published(0, 0).iter().all(|&sample| sample == 0.0));
}

/// **The mixer writes down what moved, because it is the only thing that
/// knows.** A strip offers what reaches it and hides nothing it merely cannot
/// use, so a browser has to be told - and this is the one place where routes,
/// chains and negotiated formats are all in view. Only a departure is written
/// down: a mixer redrawing every strip on every cycle would be worse than one
/// that is a moment late.
#[test]
fn what_a_bus_started_carrying_is_written_down_for_the_mixer() {
    let idle = Rig::builder().duration(64).bus(Kind::Mono).build();

    assert_eq!(
        idle.mixer.carries_changed,
        [(
            idle.mixer.buses[0].id,
            api::Carries {
                audio: false,
                events: false,
            }
        )],
        "a bus that stopped claiming to carry audio did not say so"
    );

    let routed = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .bus(Kind::Mono)
        .route(0, 0)
        .build();

    assert!(
        routed.mixer.carries_changed.is_empty(),
        "a bus that carries exactly what it was made as reported a change"
    );

    let keyboard = Rig::builder()
        .duration(64)
        .midi_input()
        .bus(Kind::Mono)
        .route(0, 0)
        .build();

    assert_eq!(
        keyboard.mixer.carries_changed,
        [(
            keyboard.mixer.buses[0].id,
            api::Carries {
                audio: false,
                events: true,
            }
        )],
        "an audio bus a keyboard reaches did not say so"
    );

    let both = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .midi_input()
        .midi_bus()
        .route(0, 0)
        .route(1, 0)
        .build();

    assert!(
        both.mixer.carries_changed.is_empty(),
        "a bus of notes reported a change it cannot have: a microphone routed \
         into it has no channels to sum into, so it carries what it was made \
         as either way"
    );

    let idle_midi = Rig::builder().duration(64).midi_bus().build();

    assert_eq!(
        idle_midi.mixer.carries_changed,
        [(
            idle_midi.mixer.buses[0].id,
            api::Carries {
                audio: false,
                events: false,
            }
        )],
        "a bus of notes that stopped claiming to carry messages did not say so"
    );
}

/// **A bus of notes is the pair `add_bus` makes for one**: no audio layout, and
/// messages on. It has no channels to sum into, so a microphone routed into it
/// reaches nowhere and departs from nothing the desk has to be told about - and
/// it stays that way while a real cycle runs the merge the bus was made for.
///
/// The rig used to force `Kind::Mono` on such a bus, as `add_bus` once did. A
/// bus configured to carry audio it was never asked for is a channel the picker
/// can no longer ask for, and it claims the microphone's audio at both ends of
/// a route that delivers none.
#[test]
fn a_cycle_leaves_a_bus_of_notes_carrying_its_notes_and_no_audio() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .midi_input()
        .midi_bus()
        .midi_output()
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .build();

    assert_eq!(
        rig.mixer.buses[0].kind,
        Kind::None,
        "a bus of notes was given an audio layout nobody asked for"
    );

    let notes = api::Carries {
        audio: false,
        events: true,
    };

    assert!(
        rig.mixer.carries_changed.is_empty(),
        "a bus of notes a microphone reaches departed from what it was made as"
    );

    rig.feed(0, &[0.5; 64]);
    rig.feed_midi(1, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published_midi(0),
        [(0, vec![0x90, 60, 100])],
        "the merge a bus of notes was made for did not reach its destination"
    );

    assert_eq!(
        rig.mixer.buses[0].carries, notes,
        "a cycle moved what a bus of notes says it carries"
    );

    rig.unroute(0, 0);

    assert!(
        rig.mixer.carries_changed.is_empty(),
        "taking a microphone off a bus of notes was written down, though the \
         bus never claimed its audio"
    );

    assert_eq!(
        rig.mixer.buses[0].carries, notes,
        "a bus of notes lost its messages when the microphone left"
    );
}

/// **A port's answer travels the same way a bus's does.** The mixer view used to
/// fabricate one out of the port's kind, which was right for exactly as long as
/// a port's chain could not make audio; now the desk says. Only a departure is
/// written down, and an empty slot is not a channel and says nothing at all.
///
/// **A bare MIDI channel has no audio width for its chain to render into**, so
/// it stays silent whatever plugin stands on it. The plugin below needs
/// a channel with an audio width beside its MIDI one to have anywhere to put
/// what it makes.
#[test]
fn what_a_port_started_carrying_is_written_down_for_the_mixer() {
    use api::PluginKind;

    let plain = Rig::builder().duration(64).input(Kind::Mono).build();

    assert!(
        plain.mixer.port_carries_changed.is_empty(),
        "a port carrying exactly what it was made as reported a change"
    );

    let keyboard = Rig::builder().duration(64).midi_input().build();

    assert_eq!(
        keyboard.mixer.port_carries_changed,
        [(
            keyboard.mixer.inputs[0].id,
            api::Carries {
                audio: false,
                events: true,
            }
        )],
        "a keyboard did not say it carries notes and no samples"
    );

    let mut generated = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Mono)
        .builtin(Target::Input(0), Insertion::PreFader, PluginKind::Generator)
        .build();

    // The channel's own kind already makes it read as connected; disconnect it
    // so the answer below is honestly the plugin's doing and not the kind's.
    generated.connected(0, false, true);

    assert_eq!(
        generated.mixer.port_carries_changed,
        [(
            generated.mixer.inputs[0].id,
            api::Carries {
                audio: true,
                events: true,
            }
        )],
        "a keyboard whose chain generates audio did not say so"
    );
}

/// **What a controller sends is heard and mixed nowhere.**
#[test]
fn what_a_controller_sends_reaches_the_control_plane() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_output()
        .control_input()
        .build();

    let device = api::PortId::new(1);

    rig.feed_midi(0, &[(0, &[0xb0, 7, 64]), (8, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.heard(),
        [(device, vec![0xb0, 7, 64]), (device, vec![0x90, 60, 100])],
        "the desk did not hear its own controller"
    );

    assert!(rig.heard().is_empty());

    assert!(rig.transport.published_events(0).is_empty());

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

    rig.transport.feed_events(0, 0, &[]);
    rig.set_direct_channels(0, 0, ChannelMap::NONE);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x80, 60, 0]), (0, vec![0x80, 64, 0])],
        "unrouting left the chord sounding on the far synth"
    );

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
            (0, vec![0xb0, 64, 0]),
        ],
        "the chord and the pedal were left sounding by the mute"
    );

    rig.cycle().expect("cycle");
    assert!(rig.transport.published_events(0).is_empty());
}

/// Listening to one keyboard never prevents another synth from receiving notes.
#[test]
fn soloing_a_midi_strip_preserves_all_external_notes() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_input()
        .midi_output()
        .midi_output()
        .direct(0, 0)
        .direct(1, 1)
        .build();

    let played = |rig: &mut Rig| {
        rig.feed_midi(0, &[(0, &[0x90, 60, 100]), (32, &[0x80, 60, 0])]);
        rig.feed_midi(1, &[(0, &[0x90, 64, 100]), (32, &[0x80, 64, 0])]);
        rig.cycle().expect("cycle");
    };

    played(&mut rig);
    assert_eq!(rig.published_midi(0).len(), 2);
    assert_eq!(rig.published_midi(1).len(), 2);

    rig.set_solo(Target::Input(0), 1.0, true);
    played(&mut rig);

    assert_eq!(
        rig.published_midi(0),
        [(0, vec![0x90, 60, 100]), (32, vec![0x80, 60, 0])],
        "the soloed keyboard stopped playing"
    );

    assert_eq!(
        rig.published_midi(1),
        [(0, vec![0x90, 64, 100]), (32, vec![0x80, 64, 0])]
    );
}

/// Existing notes and sustain are independent of listening selection.
#[test]
fn solo_preserves_the_notes_and_pedal_of_unselected_strips() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_input()
        .midi_output()
        .midi_output()
        .direct(0, 0)
        .direct(1, 1)
        .build();

    rig.feed_midi(
        1,
        &[
            (0, &[0x90, 60, 100]),
            (8, &[0x90, 64, 100]),
            (16, &[0xb0, 64, 127]),
        ],
    );

    rig.cycle().expect("cycle");
    assert_eq!(rig.published_midi(1).len(), 3);

    rig.feed_midi(1, &[]);
    rig.set_solo(Target::Input(0), 1.0, true);
    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(1).is_empty(),
        "solo synthesized releases"
    );

    rig.cycle().expect("cycle");
    assert!(rig.published_midi(1).is_empty(), "solo repeated a release");
    rig.feed_midi(
        1,
        &[
            (0, &[0x80, 60, 0]),
            (8, &[0x80, 64, 0]),
            (16, &[0xb0, 64, 0]),
        ],
    );
    rig.cycle().expect("real releases");
    assert_eq!(
        rig.published_midi(1),
        [
            (0, vec![0x80, 60, 0]),
            (8, vec![0x80, 64, 0]),
            (16, vec![0xb0, 64, 0])
        ]
    );
}

/// Changing the listening selection neither repeats nor withholds notes.
#[test]
fn taking_a_solo_off_replays_nothing() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_input()
        .midi_output()
        .midi_output()
        .direct(0, 0)
        .direct(1, 1)
        .build();

    rig.set_solo(Target::Input(0), 1.0, true);
    rig.feed_midi(1, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.published_midi(1), [(0, vec![0x90, 60, 100])]);

    rig.feed_midi(1, &[]);
    rig.set_solo(Target::Input(0), 1.0, false);
    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(1).is_empty(),
        "un-soloing replayed what the strip had played while it was shut"
    );

    rig.feed_midi(1, &[(0, &[0x90, 67, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published_midi(1),
        [(0, vec![0x90, 67, 100])],
        "the strip never came back"
    );
}

/// Changing selected taps never changes MIDI path lifetime.
#[test]
fn removing_one_of_two_solos_preserves_both_midi_paths() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_input()
        .midi_output()
        .midi_output()
        .direct(0, 0)
        .direct(1, 1)
        .build();

    rig.set_solo(Target::Input(0), 1.0, true);
    rig.set_solo(Target::Input(1), 1.0, true);

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.feed_midi(1, &[(0, &[0x90, 64, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published_midi(0), [(0, vec![0x90, 60, 100])]);
    assert_eq!(
        rig.published_midi(1),
        [(0, vec![0x90, 64, 100])],
        "an actually soloed MIDI path was silenced"
    );

    rig.feed_midi(0, &[]);
    rig.feed_midi(1, &[]);
    rig.set_solo(Target::Input(1), 1.0, false);
    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(1).is_empty(),
        "unselecting synthesized a note-off"
    );
    assert!(
        rig.published_midi(0).is_empty(),
        "the remaining solo kept its held note"
    );

    rig.feed_midi(0, &[(0, &[0x90, 67, 100])]);
    rig.feed_midi(1, &[(0, &[0x90, 69, 100])]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.published_midi(0), [(0, vec![0x90, 67, 100])]);
    assert_eq!(rig.published_midi(1), [(0, vec![0x90, 69, 100])]);
}

/// Solo never lifts an ordinary MIDI mute.
#[test]
fn a_solo_never_lifts_a_mute_off_a_midi_strip() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.published_midi(0).len(), 1);

    rig.feed_midi(0, &[]);
    rig.set_state(
        Target::Input(0),
        State {
            gain: 1.0,
            mute: true,
            solo: true,
        },
    );
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published_midi(0),
        [(0, vec![0x80, 60, 0])],
        "muting a soloed strip left its note sounding"
    );

    rig.feed_midi(0, &[(0, &[0x90, 67, 100])]);
    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(0).is_empty(),
        "a solo carried a muted strip's notes out of the desk"
    );
}

/// Listening selection leaves each source's held-note lifecycle alone.
#[test]
fn soloing_one_source_of_a_bus_preserves_every_sources_notes() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_input()
        .midi_bus()
        .midi_output()
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .build();

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.feed_midi(1, &[(8, &[0x90, 64, 100])]);
    rig.cycle().expect("cycle");
    assert_eq!(rig.published_midi(0).len(), 2);

    rig.feed_midi(0, &[]);
    rig.feed_midi(1, &[]);
    rig.set_solo(Target::Input(0), 1.0, true);
    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(0).is_empty(),
        "selection changed the MIDI merge"
    );

    rig.cycle().expect("cycle");
    assert!(rig.published_midi(0).is_empty());

    rig.feed_midi(0, &[(0, &[0x80, 60, 0])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published_midi(0),
        [(0, vec![0x80, 60, 0])],
        "the soloed source lost its own note-off"
    );
}

/// Monitor assignment only chooses audio recipients, including on MIDI strips.
#[test]
fn midi_is_unchanged_with_or_without_a_monitor_assignment() {
    let played = |monitor| {
        let mut rig = Rig::builder()
            .duration(64)
            .midi_input()
            .midi_input()
            .midi_output()
            .midi_output()
            .direct(0, 0)
            .direct(1, 1)
            .build();

        rig.set_monitor(1, monitor);
        rig.set_solo(Target::Input(0), 1.0, true);

        rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
        rig.feed_midi(1, &[(0, &[0x90, 64, 100])]);
        rig.cycle().expect("cycle");

        (
            rig.published_midi(0).to_vec(),
            rig.published_midi(1).to_vec(),
        )
    };

    let cue = played(true);

    assert_eq!(
        cue,
        played(false),
        "the event pass read the cue setting, which says nothing about notes"
    );

    assert_eq!(cue.0, [(0, vec![0x90, 60, 100])]);
    assert_eq!(cue.1, [(0, vec![0x90, 64, 100])]);
}

/// Listening selects audio, while a mixed bus's MIDI merge continues normally.
#[test]
fn a_bus_carrying_both_answers_one_solo_in_two_passes() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .midi_input()
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .midi_output()
        .route(0, 0)
        .route(1, 0)
        .send(0, 0)
        .send(0, 1)
        .build();

    rig.feed(0, &vec![1.0f32; 64]);

    rig.feed_midi(1, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");
    rig.feed_midi(1, &[]);
    settle(&mut rig);

    assert!(rig.published(0, 0).iter().all(|&s| s == 1.0));

    rig.set_send_solo(0, 1, 1.0, true);
    settle(&mut rig);

    assert!(
        rig.published(0, 0).iter().all(|&s| s == 1.0),
        "soloing the keyboard's send silenced an ordinary output with no monitor configured"
    );

    rig.feed_midi(1, &[(0, &[0x90, 64, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published_midi(1),
        [(0, vec![0x90, 64, 100])],
        "soloing the keyboard's send stopped the keyboard"
    );

    rig.feed_midi(1, &[]);
    rig.set_send_solo(0, 1, 1.0, false);
    rig.set_send_solo(0, 0, 1.0, true);
    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(1).is_empty(),
        "soloing an audio send released the keyboard chord"
    );

    settle(&mut rig);

    assert!(
        rig.published(0, 0).iter().all(|&s| s == 1.0),
        "the soloed microphone was dimmed by its own solo"
    );

    assert!(
        rig.published_midi(1).is_empty(),
        "a bus with no open event source went on publishing"
    );
}

/// **A panic says stop whatever the tracker believes.**
fn panic_messages() -> Vec<(u32, Vec<u8>)> {
    (0..16)
        .flat_map(|channel| {
            [64, 121, 123, 120].map(move |controller| (0, vec![0xb0 | channel, controller, 0]))
        })
        .collect()
}

#[test]
fn a_panic_retries_after_full_and_partly_full_carried_output_without_restarting() {
    for occupancy in [super::events::EVENT_COUNT, super::events::EVENT_COUNT - 3] {
        let mut rig = Rig::builder()
            .duration(64)
            .midi_input()
            .midi_output()
            .direct(0, 0)
            .build();
        rig.transport.set_event_capacity(0, 0);
        let clock: &[u8] = &[0xf8];
        rig.feed_midi(0, &vec![(0, clock); occupancy]);
        rig.cycle().expect("fill carried output");
        rig.feed_midi(0, &[]);
        rig.mixer.arm_midi_panic();
        rig.cycle().expect("panic cannot entirely fit");
        assert_eq!(rig.mixer.window.output_events_dropped, 0);
        rig.transport.set_event_capacity(0, 1);
        let mut heard = Vec::new();
        for cycle in 0..occupancy + 80 {
            if cycle < 32 {
                rig.mixer.arm_midi_panic();
            }
            rig.cycle().expect("retry carried panic");
            heard.extend_from_slice(rig.published_midi(0));
        }
        assert_eq!(
            heard.iter().filter(|(_, bytes)| bytes == &[0xf8]).count(),
            occupancy
        );
        let panic = heard
            .into_iter()
            .filter(|(_, bytes)| bytes.len() == 3)
            .collect::<Vec<_>>();
        assert_eq!(
            panic,
            panic_messages(),
            "later MIDI channels starved or duplicated"
        );
        assert_eq!(rig.mixer.window.output_events_dropped, 0);
        rig.cycle().expect("panic complete");
        assert!(rig.published_midi(0).is_empty());
    }
}

#[test]
fn a_panic_waits_for_each_existing_inactive_endpoint_independently() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_output()
        .midi_output()
        .build();
    rig.transport.set_availability(1, Availability::Busy);
    rig.mixer.arm_midi_panic();
    rig.cycle().expect("one endpoint is active");
    assert_eq!(rig.published_midi(0), panic_messages());
    assert!(rig.published_midi(1).is_empty());
    for _ in 0..3 {
        rig.cycle().expect("still inactive");
        assert!(rig.published_midi(0).is_empty());
    }
    rig.transport.set_availability(1, Availability::Ready);
    rig.cycle().expect("same endpoint becomes ready");
    assert_eq!(rig.published_midi(1), panic_messages());
    assert!(rig.published_midi(0).is_empty());
    rig.cycle().expect("paid once");
    assert!(rig.published_midi(1).is_empty());
}

#[test]
fn carried_strikes_precede_panic_and_newly_admitted_strikes_follow_it() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();
    let occupancy = super::events::EVENT_COUNT - 2;
    let old: &[u8] = &[0x90, 60, 100];
    rig.transport.set_event_capacity(0, 0);
    rig.feed_midi(0, &vec![(63, old); occupancy]);
    rig.cycle().expect("late-offset old strikes become carried");
    rig.feed_midi(0, &[]);
    rig.mixer.arm_midi_panic();
    rig.cycle().expect("only first panic messages fit");
    rig.feed_midi(0, &[(0, &[0x90, 126, 80])]);
    rig.cycle().expect("new strike cannot bypass pending panic");
    rig.transport.set_event_capacity(0, 8);
    let mut heard = Vec::new();
    for _ in 0..160 {
        rig.cycle().expect("panic precedes new admission");
        heard.extend_from_slice(rig.published_midi(0));
    }
    rig.feed_midi(0, &[]);
    for _ in 0..160 {
        rig.cycle().expect("drain remaining carry");
        heard.extend_from_slice(rig.published_midi(0));
    }
    assert_eq!(&heard[..occupancy], &vec![(0, old.to_vec()); occupancy]);
    assert_eq!(&heard[occupancy..occupancy + 64], panic_messages());
    let later = &heard[occupancy + 64..];
    assert!(!later.is_empty(), "fresh strikes never resumed");
    assert!(
        later.iter().all(|event| *event == (0, vec![0x90, 126, 80])),
        "a later panic killed a newer admitted strike"
    );
}

#[test]
fn a_replacement_output_does_not_inherit_a_stalled_panic() {
    let mut rig = Rig::builder().duration(64).midi_output().build();
    rig.transport.set_availability(0, Availability::Busy);
    rig.mixer.arm_midi_panic();
    rig.cycle().expect("old endpoint cannot take panic");
    rig.reseat_output(0, api::PortId::new(9000), Some(Format::Midi));
    rig.transport.set_availability(0, Availability::Ready);
    rig.cycle().expect("replacement uses the slot");
    assert!(rig.published_midi(0).is_empty());
    rig.mixer.arm_midi_panic();
    rig.cycle()
        .expect("new explicit request includes replacement");
    assert_eq!(rig.published_midi(0), panic_messages());
}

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

    rig.set_mute(Target::Input(0), 1.0, true);
    rig.cycle().expect("cycle");

    assert!(
        rig.transport.published_events(0).is_empty(),
        "the mute re-finished notes the panic had already stopped"
    );
}

/// **A panic leaves a bus nothing to finish either** - not on the link that
/// merged the note, and not on the destination it was sent to. The panic has
/// already said stop on every channel, so a tracker that goes on believing
/// otherwise makes a later mute or unroute say it a second time.
#[test]
fn a_panic_leaves_a_bus_nothing_to_finish() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_bus()
        .midi_output()
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    rig.transport.feed_events(0, 0, &[]);
    rig.mixer.arm_midi_panic();
    rig.cycle().expect("cycle");

    rig.set_mute(Target::Bus(0), 1.0, true);
    rig.cycle().expect("cycle");

    assert!(
        rig.transport.published_events(0).is_empty(),
        "the destination re-finished a note the panic had already stopped"
    );

    rig.set_mute(Target::Bus(0), 1.0, false);
    rig.unroute(0, 0);
    rig.cycle().expect("cycle");

    assert!(
        rig.transport.published_events(0).is_empty(),
        "the link re-finished a note the panic had already stopped"
    );
}

/// **A sequence matches by existing, and audio still has to agree on a rate.**
#[test]
fn a_sequence_has_no_rate_to_disagree_about() {
    use super::Format;
    use super::processor::format_matches;

    assert!(format_matches(Some(Format::Midi), 48_000));
    assert!(format_matches(Some(Format::Midi), 44_100));
    assert!(format_matches(Some(Format::Midi), 0));

    assert!(format_matches(Some(Format::Audio { rate: 48_000 }), 48_000));
    assert!(!format_matches(
        Some(Format::Audio { rate: 44_100 }),
        48_000
    ));
    assert!(format_matches(Some(Format::Audio { rate: 44_100 }), 0));

    assert!(!format_matches(None, 48_000));
    assert!(!format_matches(None, 0));
}

/// **A lane on a MIDI point records the messages that came through it**, each
/// stamped with the transport frame it fell on rather than an offset into the
/// cycle it happened to arrive in.
#[test]
fn a_lane_on_a_midi_point_records_what_came_through_it() {
    let mut rig = Rig::builder().duration(64).midi_input().build();

    let mut taken = rig.record_events(Target::Input(0), Insertion::PreFader);
    rig.set_transport(true, true);

    rig.transport
        .feed_events(0, 0, &[(0, &[0x90, 60, 100]), (32, &[0xb0, 7, 64])]);

    rig.cycle().expect("cycle");

    rig.transport.feed_events(0, 0, &[(16, &[0x80, 60, 0])]);
    rig.cycle().expect("cycle");

    let mut out = Vec::new();
    taken.drain(&mut out);

    let recorded = crate::tracks::midi::records(&out)
        .map(|m| (m.frame, m.data.to_vec()))
        .collect::<Vec<_>>();

    assert_eq!(
        recorded,
        [
            (0, vec![0x90, 60, 100]),
            (32, vec![0xb0, 7, 64]),
            (80, vec![0x80, 60, 0]),
        ],
        "the second cycle's message is stamped a cycle further down the tape"
    );
}

/// Arming says *what* would be recorded and the transport says *when*, which is
/// the same answer a lane on an audio point gives.
#[test]
fn a_stopped_transport_records_no_messages() {
    let mut rig = Rig::builder().duration(64).midi_input().build();

    let taken = rig.record_events(Target::Input(0), Insertion::PreFader);

    rig.set_transport(true, false);
    rig.transport.feed_events(0, 0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    assert_eq!(taken.available(), 0);
}

/// **A lane that is taken away finishes what it left sounding.** A lane
/// releases inside `Playback::poll_events`, which only runs while the lane is
/// still in the set and still carries notes - so deleting it, or pointing it at
/// something that carries audio, took the release path away with the notes
/// still down. `remove_port` and `remove_bus` were given exactly this hand-off;
/// a lane never had one. What it owes travels with the destination it owes it
/// to, because the slot it sat in means nothing a cycle later.
#[test]
fn a_lane_that_is_taken_away_finishes_what_it_left() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    let mut into = rig.play_events(Target::Input(0), Insertion::PreFader);

    assert!(into.write(0, MIDI_1_0, &[0x90, 60, 100]));

    rig.set_transport(true, false);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x90, 60, 100])],
        "the lane did not play its note in the first place"
    );

    rig.drop_lane(0);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x80, 60, 0])],
        "the lane was taken away holding a note and nothing let go of it - there \
         is no key on screen left to do it with"
    );

    rig.cycle().expect("cycle");

    assert!(
        rig.transport.published_events(0).is_empty(),
        "the note was finished twice"
    );
}

/// **A MIDI take plays back in where the lane feeds**, at the offset in the
/// cycle its stamp falls on, and reaches everything downstream of that point.
#[test]
fn a_lane_plays_its_messages_back_into_the_point_it_feeds() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    let mut into = rig.play_events(Target::Input(0), Insertion::PreFader);

    assert!(into.write(0, MIDI_1_0, &[0x90, 60, 100]));
    assert!(into.write(32, MIDI_1_0, &[0xb0, 7, 64]));
    assert!(into.write(80, MIDI_1_0, &[0x80, 60, 0]));

    rig.set_transport(true, false);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x90, 60, 100]), (32, vec![0xb0, 7, 64])],
        "only what falls in this cycle, at the offset it falls on"
    );

    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(16, vec![0x80, 60, 0])],
        "and the rest leads the cycle it is due in"
    );
}

/// **A take stopped mid-note does not leave it sounding.** Nothing downstream
/// knows the tape stopped, so the note would be held until somebody found the
/// panic button.
#[test]
fn a_take_stopped_mid_note_finishes_it() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    let mut into = rig.play_events(Target::Input(0), Insertion::PreFader);

    assert!(into.write(0, MIDI_1_0, &[0x90, 60, 100]));
    assert!(into.write(32, MIDI_1_0, &[0x93, 48, 100]));

    rig.set_transport(true, false);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x90, 60, 100]), (32, vec![0x93, 48, 100])]
    );

    rig.set_transport(false, false);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0x80, 60, 0]), (0, vec![0x83, 48, 0])],
        "both notes are finished, on the channels they were started on"
    );

    rig.cycle().expect("cycle");

    assert!(
        rig.transport.published_events(0).is_empty(),
        "and it is said once"
    );
}

/// **A lane unmuted mid-take picks the take up where it now is**, rather than
/// emptying everything it missed into the first cycle it is heard in.
///
/// A muted lane is still rolling: the playhead moves, the disk side goes on
/// filling its ring, and nothing about a mute moves the arrangement, so nothing
/// tells the lane to start again from the playhead. What it skipped is therefore
/// still queued in front of what is due, every message of it long past due — and
/// past due is offset zero. Unmuting a lane muted for twenty seconds would land
/// twenty seconds of playing on the synth at once, minus whatever a cycle's
/// worth of messages could not hold.
#[test]
fn a_lane_unmuted_mid_take_does_not_empty_what_it_missed_into_one_cycle() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build();

    let mut into = rig.play_events(Target::Input(0), Insertion::PreFader);

    for cycle in 0..6u32 {
        assert!(into.write(u64::from(cycle) * 64, MIDI_1_0, &[0xb0, 7, cycle as u8 + 1]));
    }

    rig.set_transport(true, false);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0xb0, 7, 1])],
        "the first cycle's message"
    );

    rig.lane_state(0, true, false);

    for _ in 0..4 {
        rig.cycle().expect("cycle");

        assert!(
            rig.transport.published_events(0).is_empty(),
            "a muted lane played something"
        );
    }

    rig.lane_state(0, false, false);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.transport.published_events(0),
        [(0, vec![0xb0, 7, 6])],
        "the four cycles the mute covered arrived at once, all of them at offset zero"
    );

    rig.cycle().expect("cycle");

    assert!(
        rig.transport.published_events(0).is_empty(),
        "and the lane is caught up"
    );
}

/// **A lane's block belongs to the signal it was read for.** `ready` says a
/// lane has something this cycle, and for a MIDI lane that something is
/// messages — but a lane keeps the block it last filled, and a lane re-fed from
/// an audio strip to a MIDI one is the same lane with the same id, so the block
/// survives the change of signal. Every audio accessor asked whether it was
/// ready and nothing asked what it carried, so the last block of the audio it
/// used to play went on being summed in wherever the lane now feeds.
#[test]
fn a_lane_re_fed_at_a_midi_point_does_not_go_on_playing_its_last_audio_block() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .output(Kind::Mono)
        .direct(0, 0)
        .build();

    let mut feed = rig.play(Target::Output(0), Insertion::PostFaderEffects);
    rig.set_transport(true, false);

    let take = vec![0.5f32; 64];

    for _ in 0..SETTLE {
        let _ = feed.write(&[&take], 64);
        rig.cycle().expect("cycle");
    }

    assert_eq!(rig.published(0, 0), &take[..], "the lane is heard as audio");

    let mut into = rig
        .refeed_events(0, Target::Input(0), Insertion::PreFader)
        .expect("the lane");

    assert!(into.write(0, MIDI_1_0, &[0x90, 60, 100]));

    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published(0, 0),
        &vec![0.0f32; 64][..],
        "the block the lane last filled as an audio lane reached the point it now feeds"
    );
}

/// **One lane plays an audio take and a note take at the same position, and
/// each reaches its own output in the same cycle.** The test this whole feature
/// turns on: the two are separate accumulators filled by separate passes, so a
/// lane that carries both is visited by both and neither sees the other's data.
#[test]
fn a_lane_plays_a_take_of_each_kind_in_one_cycle() {
    let mut rig = Rig::builder()
        .duration(64)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .midi_output()
        .send(0, 0)
        .send(0, 1)
        .build();

    let (mut samples, mut messages) = rig.play_both(Target::Bus(0), Insertion::PreFader);

    assert!(samples.write(&[&vec![0.5f32; 64][..]], 64));
    assert!(messages.write(0, MIDI_1_0, &[0x90, 60, 100]));

    rig.set_transport(true, false);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published(0, 0),
        &vec![0.5f32; 64][..],
        "the audio take did not reach the audio output"
    );

    assert_eq!(
        rig.published_midi(1),
        [(0, vec![0x90, 60, 100])],
        "the note take did not reach the MIDI output"
    );
}

/// **A lane's two halves do not read each other.** The same shape as
/// `what_a_bus_merges_is_not_what_it_sums`, one layer up: a lane carrying both
/// must not publish its samples as messages or its messages as samples.
#[test]
fn a_lane_carrying_both_keeps_the_two_apart() {
    let mut rig = Rig::builder()
        .duration(64)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .midi_output()
        .send(0, 0)
        .send(0, 1)
        .build();

    let (mut samples, mut messages) = rig.play_both(Target::Bus(0), Insertion::PreFader);

    assert!(samples.write(&[&vec![1.0f32; 64][..]], 64));

    rig.set_transport(true, false);
    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(1).is_empty(),
        "samples were published as messages"
    );

    assert!(messages.write(0, MIDI_1_0, &[0x90, 60, 100]));
    assert!(samples.write(&[&vec![0.0f32; 64][..]], 64));

    rig.cycle().expect("cycle");

    assert!(
        rig.published(0, 0).iter().all(|&s| s == 0.0),
        "messages were published as samples"
    );
}

/// **One lane armed on a bus that carries both takes a copy of each**, into two
/// rings of its own, in one cycle. Capture reads before injection on both
/// halves, which is the rule that keeps a lane from recording itself.
#[test]
fn a_lane_records_a_take_of_each_kind_in_one_cycle() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Mono)
        .midi_input()
        .bus(Kind::Mono)
        .route(0, 0)
        .route(1, 0)
        .build();

    let (mut samples, mut messages) = rig.record_both(Target::Bus(0), Insertion::PreFader);

    rig.feed(0, &vec![1.0f32; 64]);
    rig.feed_midi(1, &[(0, &[0x90, 60, 100])]);

    rig.set_transport(true, true);
    rig.cycle().expect("cycle");

    let mut block = vec![0.0f32; 64];

    assert!(
        samples.read(&mut block),
        "the sample ring had nothing in it"
    );

    assert!(
        block.iter().all(|&s| s == 1.0),
        "the microphone did not reach the lane's sample ring"
    );

    let mut taken = Vec::new();
    messages.drain(&mut taken);

    assert_eq!(
        crate::tracks::midi::records(&taken)
            .map(|m| (m.frame, m.data.to_vec()))
            .collect::<Vec<_>>(),
        [(0, vec![0x90, 60, 100])],
        "the keyboard did not reach the lane's event ring"
    );
}

/// A desk with the virtual instrument switched on, and its strike queue's
/// reading end, which is what the audio backend is handed.
///
/// The bytes come from `SharedState::virtual_note` rather than being written by
/// hand: what these tests are about is the whole path from a press on the
/// keyboard page to a message leaving the desk, so the half that synthesises
/// MIDI 1.0 has to be the real one too.
fn struck(notes: &[(u8, u8)]) -> (crate::shared::Shared, crate::network::Receiver) {
    let shared = crate::shared::Shared::from_config(
        &crate::config::Config::new(),
        std::sync::Arc::new(crate::storage::Memory::new()),
    )
    .expect("a desk");

    {
        let state = shared.shared();
        state.set_virtual_instrument(true);
        let port = api::PortId::new(1);
        state.add_port_with_id(port, Direction::Input, true);
        state.add_graph_link(port, 0, crate::shared::virtual_instrument::rule());

        for &(note, velocity) in notes {
            state.virtual_note(HAND, 0, note, velocity);
        }
    }

    let rx = shared
        .shared()
        .take_virtual_inject()
        .expect("a strike queue to read");

    (shared, rx)
}

/// A desk with one MIDI channel, feeding one MIDI output straight out.
fn instrument_rig() -> Rig {
    Rig::builder()
        .duration(64)
        .midi_input()
        .midi_output()
        .direct(0, 0)
        .build()
}

/// **A strike reaches a cycle and leaves the desk as MIDI.** The whole of what
/// the virtual instrument is for, and the half nothing proved: the tests beside
/// `SharedState::virtual_note` stop at the sender, and the reading end is
/// drained inside the audio backend where no test could reach it. What is
/// asserted here is a note played on the screen coming out of the port the
/// device was named on, byte for byte, with nothing on the way telling it apart
/// from a keyboard somebody plugged in.
#[test]
fn a_strike_leaves_the_desk_as_midi() {
    let (_shared, rx) = struck(&[(60, 96)]);

    let mut rig = instrument_rig();

    rig.inject(0, rx);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published_midi(0), [(0, vec![0x90, 60, 96])]);
}

#[test]
fn a_mixed_channel_delivers_its_audio_width_and_its_midi_endpoint() {
    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Stereo)
        .mixed_output(Kind::Mono)
        .direct(0, 0)
        .build();

    rig.transport.feed(rig.input_port(0, 0), 0, &[0.25; 64]);
    rig.transport.feed(rig.input_port(0, 1), 0, &[0.75; 64]);
    rig.feed_midi(0, &[(7, &[0x90, 60, 96])]);
    rig.cycle().expect("mixed cycle");

    assert!(
        rig.published(0, 0)
            .iter()
            .all(|&sample| (sample - 1.0).abs() < 1e-6)
    );
    assert_eq!(rig.published_midi(0), [(7, vec![0x90, 60, 96])]);
    // The meter includes the first velocity step: 127 reaches unity.
    assert_eq!(rig.meter(Target::Input(0)).midi, 97.0 / 128.0);
    assert!(rig.meter(Target::Input(0)).left > 0.0);
    assert!(rig.meter(Target::Input(0)).right > 0.0);
    assert!(rig.meter(Target::Output(0)).left > 0.0);
    assert_eq!(rig.meter(Target::Output(0)).midi, 97.0 / 128.0);
}

#[test]
fn a_bus_takes_both_kinds_from_one_mixed_channel() {
    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Stereo)
        .bus(Kind::Mono)
        .mixed_output(Kind::Stereo)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.feed(0, &[0.5; 64]);
    rig.feed_midi(0, &[(3, &[0x90, 64, 80])]);
    rig.cycle().expect("mixed bus cycle");

    for channel in 0..2 {
        assert!(
            rig.published(0, channel)
                .iter()
                .all(|&sample| (sample - 1.0).abs() < 1e-6)
        );
    }
    assert_eq!(rig.published_midi(0), [(3, vec![0x90, 64, 80])]);
    assert_eq!(
        rig.mixer.buses[0].carries,
        api::Carries {
            audio: true,
            events: true
        }
    );
}

#[test]
fn a_mixed_monitor_folds_only_its_audio_channels() {
    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Stereo)
        .mixed_output(Kind::Mono)
        .direct(0, 0)
        .build();
    rig.set_monitor(0, true);
    rig.set_solo(Target::Input(0), 1.0, true);
    rig.transport.feed(rig.input_port(0, 0), 0, &[0.25; 64]);
    rig.transport.feed(rig.input_port(0, 1), 0, &[0.75; 64]);
    rig.feed_midi(0, &[(3, &[0x90, 60, 96])]);
    rig.cycle().expect("mono mixed cue");
    assert_eq!(rig.published(0, 0), &[0.5; 64]);
    assert_eq!(rig.published_midi(0), [(3, vec![0x90, 60, 96])]);
}

#[test]
fn an_instrument_strike_reaches_every_selected_audio_width_once() {
    let (shared, rx) = struck(&[(60, 96)]);
    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Mono)
        .mixed_input(Kind::Stereo)
        .midi_input()
        .midi_output()
        .midi_output()
        .midi_output()
        .direct(0, 0)
        .direct(1, 1)
        .direct(2, 2)
        .build();

    rig.inject_many(&[0, 1, 2], rx);
    rig.cycle().expect("strike cycle");
    for output in 0..3 {
        assert_eq!(rig.published_midi(output), [(0, vec![0x90, 60, 96])]);
        assert_eq!(rig.meter(Target::Input(output)).midi, 97.0 / 128.0);
    }

    rig.cycle().expect("quiet cycle");
    for output in 0..3 {
        assert!(rig.published_midi(output).is_empty());
    }

    shared.shared().virtual_note(HAND, 0, 60, 0);
    rig.cycle().expect("release cycle");
    for output in 0..3 {
        assert_eq!(rig.published_midi(output), [(0, vec![0x80, 60, 0])]);
    }
}

#[test]
fn virtual_and_external_notes_merge_on_the_same_mixed_input() {
    let (_shared, rx) = struck(&[(60, 96)]);
    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Stereo)
        .mixed_output(Kind::Stereo)
        .direct(0, 0)
        .build();
    rig.feed(0, &[0.25; 64]);
    rig.feed_midi(0, &[(3, &[0x90, 64, 80])]);
    rig.inject(0, rx);
    rig.cycle().expect("two sources");

    assert_eq!(
        rig.published_midi(0),
        [(0, vec![0x90, 60, 96]), (3, vec![0x90, 64, 80])]
    );
    for channel in 0..2 {
        assert_eq!(rig.published(0, channel), &[0.25; 64]);
    }
}

#[test]
fn removing_one_instrument_destination_releases_only_that_channel() {
    let (shared, rx) = struck(&[(60, 96)]);
    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Stereo)
        .mixed_input(Kind::Mono)
        .midi_output()
        .midi_output()
        .direct(0, 0)
        .direct(1, 1)
        .build();
    rig.inject_many(&[0, 1], rx);
    rig.cycle().expect("held at both destinations");
    rig.retarget_inject(&[1]);
    rig.connected(0, true, false);
    rig.cycle().expect("first destination removed");
    assert_eq!(rig.published_midi(0), [(0, vec![0x80, 60, 0])]);
    assert!(rig.published_midi(1).is_empty());

    shared.shared().virtual_note(HAND, 0, 60, 0);
    rig.cycle().expect("remaining destination released");
    assert!(rig.published_midi(0).is_empty());
    assert_eq!(rig.published_midi(1), [(0, vec![0x80, 60, 0])]);
}

#[test]
fn removing_the_instrument_keeps_another_keyboard_on_the_same_channel_held() {
    let (_shared, rx) = struck(&[(60, 96)]);
    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Stereo)
        .bus(Kind::Mono)
        .midi_output()
        .midi_output()
        .direct(0, 0)
        .route(0, 0)
        .send(0, 1)
        .build();
    rig.feed_midi(0, &[(3, &[0x90, 64, 80])]);
    rig.inject(0, rx);
    rig.cycle().expect("both keyboards held");
    for output in 0..2 {
        assert_eq!(
            rig.published_midi(output),
            [(0, vec![0x90, 60, 96]), (3, vec![0x90, 64, 80])]
        );
    }

    rig.feed_midi(0, &[]);
    rig.retarget_inject(&[]);
    rig.cycle().expect("virtual source removed");
    for output in 0..2 {
        assert_eq!(rig.published_midi(output), [(0, vec![0x80, 60, 0])]);
    }

    rig.cycle().expect("external keyboard still held");
    for output in 0..2 {
        assert!(rig.published_midi(output).is_empty());
    }
    rig.feed_midi(0, &[(3, &[0x80, 64, 0])]);
    rig.cycle().expect("external keyboard released");
    for output in 0..2 {
        assert_eq!(rig.published_midi(output), [(3, vec![0x80, 64, 0])]);
    }
}

#[test]
fn changing_audio_width_releases_the_old_virtual_endpoint_and_uses_the_new_one() {
    for kind in [Kind::Mono, Kind::None] {
        let (shared, rx) = struck(&[(60, 96)]);
        let mut rig = Rig::builder()
            .duration(64)
            .mixed_input(Kind::Stereo)
            .bus(Kind::Mono)
            .midi_output()
            .midi_output()
            .direct(0, 0)
            .route(0, 0)
            .send(0, 1)
            .build();
        rig.inject(0, rx);
        rig.cycle().expect("old endpoint held");
        rig.resize_audio(0, kind);
        rig.cycle().expect("width changed");
        for output in 0..2 {
            assert_eq!(rig.published_midi(output), [(0, vec![0x80, 60, 0])]);
        }

        shared.shared().virtual_note(HAND, 0, 62, 80);
        rig.cycle().expect("new endpoint played");
        for output in 0..2 {
            assert_eq!(rig.published_midi(output), [(0, vec![0x90, 62, 80])]);
        }
    }
}

#[test]
fn a_mixed_port_records_and_plays_audio_and_notes_without_an_extra_audio_channel() {
    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Stereo)
        .mixed_output(Kind::Stereo)
        .direct(0, 0)
        .build();
    let (mut recorded, mut recorded_notes) = rig.record_both(Target::Input(0), Insertion::PreFader);
    rig.feed(0, &[0.25; 64]);
    rig.feed_midi(0, &[(3, &[0x90, 64, 80])]);
    rig.set_transport(true, true);
    rig.cycle().expect("mixed recording");
    let mut samples = vec![0.0; 128];
    assert!(recorded.read(&mut samples));
    assert_eq!(samples, vec![0.25; 128]);
    let mut bytes = Vec::new();
    recorded_notes.drain(&mut bytes);
    assert_eq!(
        crate::tracks::midi::records(&bytes)
            .map(|e| (e.frame, e.data.to_vec()))
            .collect::<Vec<_>>(),
        [(3, vec![0x90, 64, 80])]
    );

    for target in [Target::Input(0), Target::Output(0)] {
        let mut playback = Rig::builder()
            .duration(64)
            .mixed_input(Kind::Stereo)
            .mixed_output(Kind::Stereo)
            .direct(0, 0)
            .build();
        let (mut samples, mut notes) = playback.play_both(target, Insertion::PreFader);
        assert!(samples.write(&[&[0.25; 64], &[0.75; 64]], 64));
        assert!(notes.write(3, MIDI_1_0, &[0x90, 60, 96]));
        playback.set_transport(true, false);
        playback.cycle().expect("mixed playback");
        assert_eq!(playback.published(0, 0), &[0.25; 64]);
        assert_eq!(playback.published(0, 1), &[0.75; 64]);
        assert_eq!(playback.published_midi(0), [(3, vec![0x90, 60, 96])]);
    }
}

#[test]
fn disabling_midi_releases_direct_and_bus_notes_while_audio_continues() {
    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Stereo)
        .bus(Kind::Mono)
        .mixed_output(Kind::Mono)
        .mixed_output(Kind::Mono)
        .direct(0, 0)
        .route(0, 0)
        .send(0, 1)
        .build();

    rig.feed(0, &[0.5; 64]);
    rig.feed_midi(0, &[(0, &[0x90, 60, 96])]);
    rig.cycle().expect("held cycle");
    for output in 0..2 {
        assert_eq!(rig.published_midi(output), [(0, vec![0x90, 60, 96])]);
    }

    rig.disable_midi(0);
    rig.cycle().expect("disabled cycle");
    for output in 0..2 {
        assert_eq!(rig.published_midi(output), [(0, vec![0x80, 60, 0])]);
        assert!(
            rig.published(output, 0)
                .iter()
                .all(|&sample| (sample - 1.0).abs() < 1e-6)
        );
    }

    rig.cycle().expect("settled cycle");
    for output in 0..2 {
        assert!(rig.published_midi(output).is_empty());
    }
}

#[test]
fn mixed_channel_carries_follows_connections_and_releases_a_disconnected_keyboard() {
    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Stereo)
        .bus(Kind::Mono)
        .mixed_output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    for (audio, events) in [(false, false), (true, false), (false, true), (true, true)] {
        rig.connected(0, audio, events);
        rig.cycle().expect("connection cycle");
        let wanted = api::Carries { audio, events };
        assert_eq!(rig.mixer.inputs[0].carries, wanted);
        assert_eq!(rig.mixer.buses[0].carries, wanted);
        assert_eq!(rig.mixer.outputs[0].carries, wanted);
    }

    rig.feed_midi(0, &[(0, &[0x90, 60, 96])]);
    rig.cycle().expect("held cycle");
    assert_eq!(rig.published_midi(0), [(0, vec![0x90, 60, 96])]);
    rig.feed_midi(0, &[]);
    rig.connected(0, true, false);
    rig.cycle().expect("unwired cycle");
    assert_eq!(rig.published_midi(0), [(0, vec![0x80, 60, 0])]);
}

/// **A release crosses too, and in the order it was played.** A note-off that
/// did not reach the cycle is a note sounding for ever on whatever is
/// downstream, which is the one failure a MIDI path has that no meter shows.
#[test]
fn a_release_crosses_after_the_note_it_ends() {
    let (_shared, rx) = struck(&[(60, 96), (64, 80), (60, 0)]);

    let mut rig = instrument_rig();

    rig.inject(0, rx);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published_midi(0),
        [
            (0, vec![0x90, 60, 96]),
            (0, vec![0x90, 64, 80]),
            (0, vec![0x80, 60, 0]),
        ]
    );
}

/// **The queue is drained, not re-read.** A source offered again next cycle
/// would repeat the chord for as long as the device stood there - a note-on per
/// cycle at the graph's rate, which is a stuck synth rather than a quiet bug.
#[test]
fn a_strike_is_played_once() {
    let (_shared, rx) = struck(&[(60, 96)]);

    let mut rig = instrument_rig();

    rig.inject(0, rx);
    rig.cycle().expect("cycle");
    assert_eq!(rig.published_midi(0).len(), 1);

    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(0).is_empty(),
        "the same strike was played again the next cycle"
    );
}

/// **A strike played after a cycle has run still reaches the next one.** The
/// queue stands between two threads and nothing synchronises them: the person
/// plays while the audio thread is between cycles, and what they play has to be
/// waiting at the next one rather than lost to the gap.
#[test]
fn a_strike_between_cycles_reaches_the_next_one() {
    let (shared, rx) = struck(&[(60, 96)]);

    let mut rig = instrument_rig();

    rig.inject(0, rx);
    rig.cycle().expect("cycle");
    assert_eq!(rig.published_midi(0), [(0, vec![0x90, 60, 96])]);

    shared.shared().virtual_note(HAND, 0, 60, 0);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published_midi(0), [(0, vec![0x80, 60, 0])]);
}

/// **The queue made again once its reader has gone reaches a cycle.** This is
/// what the whole `Sender::has_reader` mechanism exists for, and it was proven
/// only against shared state: a sender whose receiver was dropped goes on
/// accepting every byte written into it, so nothing about a strike says the ring
/// has stopped being drained, and the one reading end there was is already gone.
/// Driven here from the far end - the backend lets the receiver go the way a
/// bridge rebuilt after a daemon restart does, the person plays on, and the note
/// has to come out of the port once the backend comes back for the queue the
/// strike re-minted.
#[test]
fn a_strike_after_the_reader_went_reaches_a_cycle() {
    let (shared, rx) = struck(&[(60, 96)]);

    let mut rig = instrument_rig();

    rig.inject(0, rx);
    rig.cycle().expect("cycle");
    assert_eq!(rig.published_midi(0), [(0, vec![0x90, 60, 96])]);

    rig.drop_inject();

    shared.shared().virtual_note(HAND, 0, 62, 80);

    let again = shared
        .shared()
        .take_virtual_inject()
        .expect("the queue the strike made again");

    rig.inject(0, again);
    rig.cycle().expect("cycle");

    assert_eq!(rig.published_midi(0), [(0, vec![0x90, 62, 80])]);
}

/// Settings for a builtin, holding only what a test moved off the default, and
/// encoded through the descriptor rather than written as a number.
///
/// **That is what `plugin_settings` cannot do**: it stores every value as an
/// `f64`, and a parameter whose range counts rather than measures reads an
/// `f64` back as no answer at all and falls to its default. A voice count set
/// that way would look set and behave unset.
fn encoded_settings(
    kind: api::PluginKind,
    overrides: &[(usize, f32)],
) -> std::collections::BTreeMap<api::ConfigKey, api::Value> {
    let descriptor = dsp::descriptor(kind);
    let mut settings = std::collections::BTreeMap::new();

    for &(index, value) in overrides {
        let param = descriptor.param(index).expect("a descriptor index");

        settings.insert(
            param
                .key
                .parse::<api::ConfigKey>()
                .expect("a descriptor key"),
            param.encode(value),
        );
    }

    settings
}

/// **A desk shaped the one way a synthesizer sounds**: a keyboard on one MIDI
/// channel, routed into a bus, with `kind` standing in that bus's chain and the
/// bus sent to one audio output.
///
/// A bus is the only host that holds a merge of messages and a sum of samples
/// side by side, which is what a plugin converting one into the other needs and
/// what no port has.
fn instrument_bus(kind: api::PluginKind, overrides: &[(usize, f32)]) -> Rig {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.attach_builtin(
        Target::Bus(0),
        kind,
        encoded_settings(kind, overrides),
        Vec::new(),
    );

    rig
}

/// **A note played on a keyboard leaves the desk as sound.** The whole of the
/// item, at the only end that can be measured: real MIDI bytes into a real
/// cycle, samples out of the port the bus was sent to. Nothing on the way is
/// told this is a test.
#[test]
fn a_synthesizer_on_a_bus_turns_a_keyboard_into_audio() {
    let mut rig = instrument_bus(api::PluginKind::Synth, &[]);

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    assert!(
        peak(rig.published(0, 0)) > 0.0,
        "a note reached the bus and nothing came out of it"
    );
}

/// The same desk at a sample rate the test names, which is what a question
/// about Nyquist has to be asked at more than one of.
fn synth_bus(rate: u32, overrides: &[(usize, f32)]) -> Rig {
    let mut rig = Rig::builder()
        .rate(rate)
        .duration(64)
        .midi_input()
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.attach_builtin(
        Target::Bus(0),
        api::PluginKind::Synth,
        encoded_settings(api::PluginKind::Synth, overrides),
        Vec::new(),
    );

    rig
}

/// Strike `notes` together and answer what the desk put out over eight cycles,
/// which is long enough for an attack to finish and for a fold-down to show.
fn synthesized(rig: &mut Rig, notes: &[u8]) -> Vec<f32> {
    let struck: Vec<[u8; 3]> = notes.iter().map(|&note| [0x90, note, 100]).collect();
    let events: Vec<(u32, &[u8])> = struck.iter().map(|data| (0u32, &data[..])).collect();

    rig.feed_midi(0, &events);

    let mut out = Vec::new();

    for _ in 0..8 {
        rig.cycle().expect("cycle");
        out.extend_from_slice(rig.published(0, 0));
    }

    out
}

/// Hold `note` down and answer a long steady stretch of what came off the desk,
/// with the opening cycles thrown away so the attack and the filter have
/// settled and what is left is one pitch held at one level.
fn sustained(rig: &mut Rig, note: u8) -> Vec<f32> {
    rig.feed_midi(0, &[(0, &[0x90, note, 100])]);

    let mut out = Vec::new();

    for cycle in 0..128 {
        rig.cycle().expect("cycle");

        if cycle >= 16 {
            out.extend_from_slice(rig.published(0, 0));
        }
    }

    out
}

/// How much of one frequency a block carries, by transforming that one bin.
///
/// **Hann-windowed, because the thing being looked for is a hundredth of the
/// thing beside it.** A rectangular window's skirts fall off far too slowly to
/// tell a partial at a fiftieth of the fundamental from the fundamental leaking
/// sideways, and every number this is asked for is that kind of number.
fn magnitude(samples: &[f32], hz: f32, rate: f32) -> f32 {
    let len = samples.len() as f64;
    let step = f64::from(hz) * core::f64::consts::TAU / f64::from(rate);

    let (mut re, mut im) = (0.0f64, 0.0f64);

    for (at, &sample) in samples.iter().enumerate() {
        let at = at as f64;
        let window = 0.5 - 0.5 * (core::f64::consts::TAU * at / len).cos();
        let value = f64::from(sample) * window;
        let angle = step * at;

        re += value * angle.cos();
        im += value * angle.sin();
    }

    // Four over the length rather than two, because a Hann window gives back
    // half of what it was handed.
    ((re * re + im * im).sqrt() * 4.0 / len) as f32
}

/// Where a partial that will not fit lands once it has folded. Harmonic `at` of
/// `hz` reflected back off the rate as many times as it takes.
fn folded(hz: f32, at: u32, rate: f32) -> f32 {
    let partial = hz * at as f32;
    let wrapped = partial % rate;

    if wrapped > rate * 0.5 {
        rate - wrapped
    } else {
        wrapped
    }
}

/// Hold one note on one waveform at a steady level, and answer how loud the
/// worst partial that had to fold is next to the fundamental it came from.
///
/// The envelope is flattened out on purpose. A decay under way while this is
/// measured would smear every partial across its neighbours, and what is being
/// looked for here is smaller than that smearing.
fn worst_fold(rate: u32, waveform: usize, note: u8) -> f32 {
    let steady = &[
        (dsp::synth::WAVEFORM, waveform as f32),
        (dsp::synth::ATTACK, 0.0),
        (dsp::synth::DECAY, 0.0),
        (dsp::synth::SUSTAIN, 100.0),
    ];

    let out = sustained(&mut synth_bus(rate, steady), note);

    let hz = dsp::synth::note_hz(f32::from(note));
    let rate = rate as f32;
    let root = magnitude(&out, hz, rate);

    assert!(root > 0.0, "the note did not sound at all");

    let mut worst = 0.0f32;

    // **A saw is every partial; a triangle and a square are the odd ones.**
    // Reading a saw on the odd grid alone skips half of what it folds, and the
    // half it skips is not the quiet half: measured at note 108, an odd-only
    // scan puts the saw 6.0 dB better than it is at 44.1k and 5.0 dB at 48k.
    // Far enough up either way that everything left has folded at least once.
    let step = if waveform == dsp::generator::SAW {
        1
    } else {
        2
    };

    for partial in (3u32..=31).step_by(step) {
        let at = folded(hz, partial, rate);

        // A partial that fits is not a fold, and asking about it would answer
        // with the note itself.
        if (at - hz * partial as f32).abs() < 1.0 {
            continue;
        }

        worst = worst.max(magnitude(&out, at, rate));
    }

    worst / root
}

/// **A triangle no longer folds its corners back into the band.** A triangle is
/// continuous, so it has no jump for `poly_blep` to correct; what it has is a
/// corner, where the slope reverses, and until now nothing corrected that at any
/// pitch. `poly_blamp` is the same correction integrated once, which is what
/// turns a correction for a step into one for a corner.
///
/// Measured off the desk at note 108 - the top of a piano - with the worst
/// partial that had to fold, against the fundamental:
///
/// - 44.1k: -33.8 dB before, **-48.8 dB after**, the fold landing at 14798 hz
/// - 48k: -35.0 dB before, **-47.1 dB after**, the fold landing at 18698 hz
/// - 96k: -52.5 dB before, **-76.0 dB after**
///
/// In every case it is the seventh partial, the first that will not fit, and
/// before the change it measured 0.0204 of the fundamental against the 1/49 that
/// a triangle's partials are supposed to fall to - which is the naive shape
/// exactly, and is what says the harness is reading the right thing.
///
/// **Sine is measured beside it as the control.** It has no partials to fold, so
/// anything the same harness reads at the same frequencies is the harness
/// talking to itself; it comes back at -146 dB, which is nothing.
#[test]
fn a_triangle_no_longer_folds_its_corners_into_the_band() {
    for rate in [44_100u32, 48_000] {
        let triangle = worst_fold(rate, dsp::generator::TRIANGLE, 108);

        assert!(
            triangle < 0.008,
            "at {rate} a triangle folded {triangle:.6} of its fundamental back \
             into the band, where the naive corner put 0.0179 to 0.0204"
        );

        let sine = worst_fold(rate, dsp::generator::SINE, 108);

        assert!(
            sine < 1e-4,
            "at {rate} a sine measured {sine:.8} at frequencies it has no \
             partials for, so the harness is reading itself and not the wave"
        );
    }
}

/// **Only the triangle was touched.** The item was the one waveform with no
/// correction at all, and saw and square were deliberately left as they are: a
/// jump is what `poly_blep` is for and they already have it.
///
/// What pins that here is the gap. At note 108 the triangle now folds back
/// 0.0036 of its fundamental at 44.1k where saw and square still fold back much
/// more, so the answers stand far apart. Were saw and square band-limited
/// further, or the triangle's correction dropped, this closes.
///
/// **The gap is the waveform and not the correction**, which was measured
/// rather than assumed for t_68e51540: at 44.1k the square's `poly_blep` and
/// the triangle's `poly_blamp` remove the same 15.0 dB, and 12.2 dB at 48k and
/// 10.4 dB at 96k -- the same figures to a decimal. What differs is where each
/// starts, a naive square folding back -16.9 dB against a triangle's -33.8 dB.
/// So a saw and a square reading worse here says they are brighter, not that
/// they are corrected worse.
///
/// Confirmed the harder way at the time of the change: the samples off the desk
/// for sine, saw and square are bit-identical before and after it, at 44.1k, 48k
/// and 96k.
#[test]
fn band_limiting_the_triangle_left_saw_and_square_alone() {
    let triangle = worst_fold(44_100, dsp::generator::TRIANGLE, 108);

    for waveform in [dsp::generator::SAW, dsp::generator::SQUARE] {
        let seen = worst_fold(44_100, waveform, 108);

        assert!(
            seen > triangle * 4.0,
            "waveform {waveform} folded back {seen:.6}, next to the triangle's \
             {triangle:.6} - which means one of the two moved"
        );
    }
}

/// **The two corners bend opposite ways, so the correction cancels and a
/// band-limited triangle sits where the naive one sat.** The trough is at the
/// wrap and the peak half a cycle from it: one gets the correction added and the
/// other gets it taken off, in equal measure.
///
/// This is the assertion that catches a sign. Correct both corners the same way
/// and the wave picks up an offset that grows with pitch - inaudible on its own,
/// and a steady pull on everything downstream of it on the bus.
#[test]
fn a_band_limited_triangle_gains_no_offset() {
    let steady = &[
        (dsp::synth::WAVEFORM, dsp::generator::TRIANGLE as f32),
        (dsp::synth::ATTACK, 0.0),
        (dsp::synth::DECAY, 0.0),
        (dsp::synth::SUSTAIN, 100.0),
    ];

    for note in [60u8, 96, 108] {
        let out = sustained(&mut synth_bus(48_000, steady), note);
        let mean = out.iter().map(|&s| f64::from(s)).sum::<f64>() / out.len() as f64;

        assert!(
            mean.abs() < 1e-3,
            "note {note} left a standing offset of {mean:.6} on the bus"
        );
    }
}

/// **A note the sample rate cannot reproduce does not sound at all, and takes
/// nothing from the notes that can.** A whole cycle and not a helper: real MIDI
/// bytes into the desk, samples off the port the bus is sent to.
///
/// Note 127 with the octave up is 25087.7 hz and 44.1k carries 22050 of them.
/// What used to come out was that note folded down to 19012 hz - a pitch nobody
/// played, and one that walks *down* as the key walks up. Clamping it to the
/// top playable note was rejected for mistuning it; folding, for being audibly
/// wrong. So it is silent.
///
/// The third desk is what makes the second assertion worth making: struck
/// alongside a note that does fit, the unplayable one has to leave that note's
/// samples exactly as they were. Anything else - a stolen voice, a changed
/// strike order - would show up here as a difference.
#[test]
fn a_pitch_the_rate_cannot_carry_leaves_the_desk_silent() {
    let octave_up = &[(dsp::synth::OCTAVE, 1.0)];

    let unplayable = synthesized(&mut synth_bus(44_100, octave_up), &[127]);
    let playable = synthesized(&mut synth_bus(44_100, octave_up), &[100]);
    let both = synthesized(&mut synth_bus(44_100, octave_up), &[100, 127]);

    assert_eq!(
        peak(&unplayable),
        0.0,
        "25087.7 hz sounded at 44.1k, where the rate carries 22050"
    );

    assert!(
        peak(&playable) > 0.0,
        "5274 hz did not sound at 44.1k, so the desk proves nothing about the other"
    );

    assert_eq!(both.len(), playable.len(), "two desks of different lengths");

    let drift = both
        .iter()
        .zip(&playable)
        .fold(0.0f32, |worst, (a, b)| worst.max((a - b).abs()));

    assert_eq!(
        drift, 0.0,
        "an unplayable note moved its neighbour's samples by {drift}"
    );
}

/// **Where the limit falls moves with the sample rate.** The same desk, the
/// same note, the same octave: silent at 44.1k and at 48k, sounding at 96k
/// where 25087.7 hz sits well inside the 48000 that rate carries.
///
/// That is the point of the item and not an aside. A test at one rate would
/// show the note silent and say nothing about why, and would pass just as well
/// against a synthesizer that had simply stopped answering note 127.
#[test]
fn where_a_synthesized_pitch_falls_silent_moves_with_the_sample_rate() {
    let octave_up = &[(dsp::synth::OCTAVE, 1.0)];

    let at = |rate| peak(&synthesized(&mut synth_bus(rate, octave_up), &[127]));

    assert_eq!(at(44_100), 0.0, "25087.7 hz sounded at 44.1k");
    assert_eq!(at(48_000), 0.0, "25087.7 hz sounded at 48k");

    let high = at(96_000);

    assert!(
        high > 0.0,
        "25087.7 hz did not sound at 96k, where the rate carries 48000"
    );
}

/// **A synthesizer hears the bus through the endpoint it declares, and through
/// nothing else.** The same desk and the same note twice, with one difference:
/// the notes input joined to the chain, and then taken off it. Joined it sounds;
/// taken off it is silent.
///
/// This is what makes the MIDI endpoint the routing matrix draws a route rather
/// than a decoration. A synthesizer took notes by standing in a bus chain at
/// all, so unmaking the route it offered changed nothing that could be heard -
/// and a route that cannot be unmade is not one somebody made.
#[test]
fn a_synthesizer_hears_notes_only_through_its_routed_endpoint() {
    let notes = dsp::descriptor(api::PluginKind::Synth)
        .notes_input()
        .expect("a synthesizer declares a notes input");

    // The keyboard shares its channel with a silent audio input, so the bus
    // carries audio whatever the synthesizer is doing and is mixed either way.
    // A bus walked only because a synthesizer claims to be a source would go
    // quiet here for the wrong reason, and the assertion would hold without any
    // of the delivery it is meant to be about.
    let struck = |joined: bool| {
        let mut rig = Rig::builder()
            .duration(64)
            .mixed_input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route(0, 0)
            .send(0, 0)
            .build();

        rig.place_builtin(
            Target::Bus(0),
            api::PluginKind::Synth,
            encoded_settings(api::PluginKind::Synth, &[]),
            api::ChainPorts::DEFAULT.join(Direction::Input, notes, joined),
        );

        rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
        rig.mark_bus(0);
        rig.cycle().expect("cycle");

        assert!(
            rig.bus_walked(0),
            "the bus was never mixed, so nothing was asked of the synthesizer at all"
        );

        peak(rig.published(0, 0))
    };

    assert!(
        struck(true) > 0.0,
        "the notes endpoint is joined to the chain and the synthesizer heard nothing"
    );

    assert_eq!(
        struck(false),
        0.0,
        "the notes endpoint is off the chain and the synthesizer sounded anyway"
    );
}

#[test]
fn a_panic_stops_internal_voices_even_when_the_bus_event_buffer_is_full() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .bus(Kind::Mono)
        .mixed_output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();
    rig.attach_builtin(
        Target::Bus(0),
        api::PluginKind::Synth,
        encoded_settings(
            api::PluginKind::Synth,
            &[(dsp::synth::ATTACK, 0.0), (dsp::synth::RELEASE, 5000.0)],
        ),
        Vec::new(),
    );
    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("hold a voice");
    assert!(peak(rig.published(0, 0)) > 0.0);
    let clock: &[u8] = &[0xf8];
    rig.feed_midi(0, &vec![(0, clock); super::events::EVENT_COUNT]);
    rig.cycle()
        .expect("full merge alongside the sustained voice");
    assert_eq!(
        rig.mixer.buses[0].events.iter().count(),
        super::events::EVENT_COUNT
    );
    assert!(rig.mixer.buses[0].inserts.tail() > 0);
    rig.mixer.arm_midi_panic();
    rig.cycle().expect("stop without borrowing event capacity");
    assert_eq!(peak(rig.published(0, 0)), 0.0);
    assert_eq!(rig.mixer.buses[0].inserts.tail(), 0);
    assert_eq!(
        rig.mixer.buses[0].events.iter().count(),
        super::events::EVENT_COUNT
    );
    assert!(
        rig.mixer.buses[0]
            .events
            .iter()
            .all(|event| event.data == clock)
    );
    let external = rig
        .published_midi(0)
        .iter()
        .filter(|(_, bytes)| bytes.len() == 3)
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        external,
        panic_messages(),
        "internal panic duplicated external CCs"
    );
    rig.feed_midi(0, &[(0, &[0x90, 64, 100])]);
    rig.cycle().expect("panic was a momentary command");
    assert!(peak(rig.published(0, 0)) > 0.0);
    assert_eq!(rig.published_midi(0), [(0, vec![0x90, 64, 100])]);
}

#[test]
fn panic_stops_bypassed_voices_without_waiting_for_a_bus_cycle() {
    let mut rig = instrument_bus(api::PluginKind::Synth, &[(dsp::synth::RELEASE, 100.0)]);
    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("held voice");
    assert!(peak(rig.published(0, 0)) > 0.0);
    rig.feed_midi(0, &[]);
    rig.set_attached_builtin_enabled(false);
    for _ in 0..100 {
        rig.cycle().expect("bypass settles while the voice is held");
    }
    rig.connected(0, false, false);
    for _ in 0..4 {
        rig.cycle()
            .expect("source retires while the synth is bypassed");
    }
    assert!(!rig.mixer.buses[0].carries.events);
    assert!(!rig.mixer.buses[0].carries.audio);
    assert_eq!(rig.mixer.buses[0].tail, 0);
    rig.mark_bus(0);
    rig.cycle().expect("idle bus");
    assert!(!rig.bus_walked(0));
    rig.transport.set_triggered(false);
    rig.mixer.arm_midi_panic();
    rig.cycle().expect("no graph cycle is available");
    rig.mixer.arm_midi_panic();
    rig.set_attached_builtin_enabled(true);
    rig.connected(0, false, true);
    rig.transport.set_triggered(true);
    for _ in 0..100 {
        rig.cycle().expect("reenabled synth has no old voices");
        assert_eq!(peak(rig.published(0, 0)), 0.0);
    }
    rig.feed_midi(0, &[(0, &[0x90, 67, 100])]);
    rig.cycle().expect("new voice after reenable");
    assert!(peak(rig.published(0, 0)) > 0.0);
}

#[test]
fn a_strike_in_the_panic_cycle_keeps_its_bus_release_bookkeeping() {
    let mut rig = Rig::builder()
        .duration(64)
        .midi_input()
        .bus(Kind::Mono)
        .mixed_output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();
    rig.attach_builtin(
        Target::Bus(0),
        api::PluginKind::Synth,
        encoded_settings(api::PluginKind::Synth, &[(dsp::synth::RELEASE, 0.0)]),
        Vec::new(),
    );
    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("old voice");
    rig.transport.set_event_capacity(1, 0);
    rig.mixer.arm_midi_panic();
    rig.feed_midi(0, &[(0, &[0x90, 67, 100])]);
    rig.cycle()
        .expect("new strike in the first cycle after panic");
    assert!(peak(rig.published(0, 0)) > 0.0);
    rig.feed_midi(0, &[]);
    rig.unroute(0, 0);
    rig.cycle()
        .expect("new strike is released on source retirement");
    assert_eq!(rig.mixer.buses[0].inserts.tail(), 0);
    for _ in 0..4 {
        rig.cycle().expect("no newly stranded voice");
        assert_eq!(peak(rig.published(0, 0)), 0.0);
    }
    rig.transport.set_event_capacity(1, 1);
    let mut delivered = Vec::new();
    for _ in 0..70 {
        rig.cycle()
            .expect("external panic and subsequent notes drain in order");
        delivered.extend_from_slice(rig.published_midi(0));
    }
    let mut expected = panic_messages();
    expected.extend([(0, vec![0x90, 67, 100]), (0, vec![0x80, 67, 0])]);
    assert_eq!(delivered, expected);
}

#[test]
fn panic_does_not_stop_or_rewind_bus_note_playback() {
    let mut rig = instrument_bus(api::PluginKind::Synth, &[(dsp::synth::RELEASE, 5000.0)]);
    let mut captured = rig.record_events(Target::Bus(0), Insertion::PreFader);
    let mut source = rig.play_events(Target::Bus(0), Insertion::PreFader);
    rig.set_transport(true, true);
    assert!(source.write(0, MIDI_1_0, &[0x90, 60, 100]));
    assert!(source.write(192, MIDI_1_0, &[0x90, 67, 100]));
    rig.cycle().expect("first recorded note");
    assert!(peak(rig.published(0, 0)) > 0.0);
    let generation = rig.mixer.generation;
    rig.mixer.arm_midi_panic();
    for _ in 0..2 {
        rig.cycle().expect("silence between notes after panic");
        assert_eq!(peak(rig.published(0, 0)), 0.0);
        assert!(
            rig.mixer.buses[0].events.is_empty(),
            "synthetic panic reached capture data"
        );
        assert!(rig.mixer.transport.playing);
        assert!(rig.mixer.transport.recording);
        assert_eq!(rig.mixer.generation, generation);
    }
    rig.cycle()
        .expect("later note is still due at its original time");
    assert!(peak(rig.published(0, 0)) > 0.0);
    let mut recorded = Vec::new();
    captured.drain(&mut recorded);
    assert!(
        recorded.is_empty(),
        "panic entered the bus's pre-playback recording"
    );
}

#[test]
fn panic_reaches_synths_at_both_bus_insertions() {
    for insertion in [Insertion::PreFader, Insertion::PostFader] {
        let mut rig = Rig::builder()
            .duration(64)
            .midi_input()
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route(0, 0)
            .send(0, 0)
            .builtin(Target::Bus(0), insertion, api::PluginKind::Synth)
            .build();
        rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
        rig.cycle().expect("held voice");
        assert!(peak(rig.published(0, 0)) > 0.0);
        rig.feed_midi(0, &[]);
        rig.mixer.arm_midi_panic();
        rig.cycle().expect("both insertions receive emergency stop");
        assert_eq!(peak(rig.published(0, 0)), 0.0, "{insertion:?}");
    }
}

#[test]
fn midi_panic_preserves_an_unrelated_audio_effects_tail() {
    fn desk() -> Rig {
        let mut rig = Rig::builder()
            .duration(64)
            .input(Kind::Stereo)
            .bus(Kind::Stereo)
            .output(Kind::Stereo)
            .route(0, 0)
            .send(0, 0)
            .build();
        rig.attach_builtin(
            Target::Bus(0),
            api::PluginKind::Reverb,
            plugin_settings(&[("mix", 100.0), ("predelay", 0.0), ("decay", 100.0)]),
            Vec::new(),
        );
        rig.feed(0, &[1.0; 64]);
        settle(&mut rig);
        rig.unroute(0, 0);
        rig
    }
    let mut panicked = desk();
    let mut ordinary = desk();
    panicked.mixer.arm_midi_panic();
    let mut heard = 0.0f32;
    for _ in 0..80 {
        panicked.cycle().expect("panic left reverb history alone");
        ordinary.cycle().expect("reference tail");
        for channel in 0..2 {
            assert_eq!(
                panicked.published(0, channel),
                ordinary.published(0, channel)
            );
            heard = heard.max(peak(panicked.published(0, channel)));
        }
        assert_eq!(panicked.mixer.buses[0].tail, ordinary.mixer.buses[0].tail);
    }
    assert!(heard > 0.0, "the fixture had no tail to preserve");
}

/// **Silence when no note is held**, which is the other half of the same claim
/// and the one a mixer notices: a synthesizer sitting in a chain playing
/// nothing must cost the bus nothing.
#[test]
fn a_synthesizer_with_nothing_played_leaves_the_bus_silent() {
    let mut rig = instrument_bus(api::PluginKind::Synth, &[]);

    for _ in 0..8 {
        rig.cycle().expect("cycle");

        assert_eq!(
            peak(rig.published(0, 0)),
            0.0,
            "a synthesizer nobody played made a sound"
        );
    }
}

/// **A bus with a synthesizer on it carries audio exactly where notes reach
/// it.** This is `dsp::Source::Notes` at the one place that reads it: get it
/// wrong and a strip with a synthesizer on it greys its own fader, or a bus
/// with nothing at all reaching it claims to be a source.
#[test]
fn a_synthesizer_carries_audio_only_where_notes_reach_it() {
    let rig = instrument_bus(api::PluginKind::Synth, &[]);

    assert!(
        rig.mixer.buses[0].carries.audio,
        "a keyboard routed into a bus with a synthesizer on it is a source"
    );

    let rig = instrument_bus(api::PluginKind::Reverb, &[]);

    assert!(
        !rig.mixer.buses[0].carries.audio,
        "a plugin that shapes what it is given became a source"
    );

    let mut rig = Rig::builder()
        .duration(64)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .send(0, 0)
        .build();

    rig.attach_builtin(
        Target::Bus(0),
        api::PluginKind::Synth,
        Default::default(),
        Vec::new(),
    );

    assert!(
        !rig.mixer.buses[0].carries.audio,
        "a synthesizer with no keyboard anywhere near it claimed to be a source"
    );
}

/// **A chord inside the voice pool is every note of it.** One voice a note,
/// summed - which is what a pool is for, and what a monophonic answer dressed
/// up as a polyphonic one would fail here.
#[test]
fn a_chord_within_the_pool_sounds_louder_than_one_note_of_it() {
    let mut one = instrument_bus(api::PluginKind::Synth, &[]);
    one.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    one.cycle().expect("cycle");

    let mut chord = instrument_bus(api::PluginKind::Synth, &[]);
    chord.feed_midi(
        0,
        &[
            (0, &[0x90, 60, 100]),
            (0, &[0x90, 64, 100]),
            (0, &[0x90, 67, 100]),
        ],
    );
    chord.cycle().expect("cycle");

    assert!(
        peak(chord.published(0, 0)) > peak(one.published(0, 0)),
        "a chord of three was no louder than one note of it"
    );
}

/// **A note arriving after the pool is full is played, and the oldest one makes
/// way for it.** The defined answer rather than the incidental one: refusing
/// the strike would drop the note somebody is listening for, and growing the
/// pool would allocate inside a cycle.
#[test]
fn a_note_past_a_full_voice_pool_is_played_and_takes_the_oldest() {
    let mut rig = instrument_bus(
        api::PluginKind::Synth,
        &[(dsp::synth::VOICES, 1.0), (dsp::synth::ATTACK, 0.0)],
    );

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");

    assert!(
        peak(rig.published(0, 0)) > 0.0,
        "the first note did not sound"
    );

    rig.feed_midi(0, &[(0, &[0x90, 72, 100])]);
    rig.cycle().expect("cycle");

    assert!(
        peak(rig.published(0, 0)) > 0.0,
        "the note past the pool was refused"
    );

    // The voice the second note took is the one the first was using, so letting
    // go of the first key finds nothing to let go of and the second goes on
    // sounding.
    rig.feed_midi(0, &[(0, &[0x80, 60, 0])]);
    rig.cycle().expect("cycle");

    assert!(
        peak(rig.published(0, 0)) > 0.0,
        "letting go of the key that was stolen from stopped the note that took it"
    );
}

/// **A synthesizer rings out when the keyboard that fed it goes.** A tail is
/// what a chain still owes once nothing reaches it, and what a synthesizer owes
/// is not a setting but whatever it is holding: unrouting the keyboard mid-note
/// releases the note, and the release has to be heard rather than cut.
///
/// **The audio pass has to be visited at least once more for that to happen at
/// all.** The releases the falling route generates are pushed into the bus
/// merge by `merge_sources`, and only `mix_buses` hands them to the plugin - so
/// a synthesizer that declared no tail would never see them, and its voices
/// would stay held. Nothing would be heard while the bus was idle, and the
/// chord would come back the moment anything reached the bus again: a stuck
/// note with no key anywhere to let go of.
#[test]
fn a_synthesizer_rings_out_when_the_keyboard_that_fed_it_goes() {
    let mut rig = instrument_bus(api::PluginKind::Synth, &[(dsp::synth::RELEASE, 200.0)]);

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");
    assert!(peak(rig.published(0, 0)) > 0.0, "the note did not sound");

    rig.unroute(0, 0);

    assert!(
        !rig.mixer.buses[0].carries.audio,
        "unrouting the keyboard left the bus carrying audio, so the strip \
         would no longer grey"
    );

    assert!(
        rig.mixer.buses[0].tail > 0,
        "a synthesizer with a note still down owed no tail, so the release \
         would never reach it"
    );

    rig.mark_bus(0);
    rig.cycle().expect("cycle");

    assert!(
        rig.bus_walked(0),
        "the audio pass left the bus the cycle the keyboard went, with a note \
         still down"
    );

    assert!(
        peak(rig.published(0, 0)) > 0.0,
        "the note was cut dead rather than released"
    );

    for _ in 0..200 {
        rig.cycle().expect("cycle");
    }

    assert_eq!(
        rig.mixer.buses[0].tail, 0,
        "the tail outlasted the release it was armed from"
    );

    assert_eq!(
        rig.mixer.buses[0].inserts.tail(),
        0,
        "a voice was left holding a note after the keyboard that played it went"
    );

    rig.mark_bus(0);
    rig.cycle().expect("cycle");

    assert!(
        !rig.bus_walked(0),
        "the bus went on being mixed after the synthesizer had let go"
    );
}

#[test]
fn a_deleted_bus_lane_finishes_deferred_notes_without_a_midi_output() {
    let mut rig = Rig::builder()
        .duration(64)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .send(0, 0)
        .build();
    rig.attach_builtin(
        Target::Bus(0),
        api::PluginKind::Synth,
        encoded_settings(
            api::PluginKind::Synth,
            &[
                (dsp::synth::VOICES, 1.0),
                (dsp::synth::ATTACK, 0.0),
                (dsp::synth::RELEASE, 0.0),
            ],
        ),
        Vec::new(),
    );
    let mut producer = rig.play_events(Target::Bus(0), Insertion::PreFader);
    let chord: Vec<_> = (0..16)
        .flat_map(|channel| (0..64).map(move |note| [0x90 | channel, note, 100]))
        .chain([[0x9f, 100, 100]])
        .collect();
    rig.set_transport(true, false);
    for (batch, chunk) in chord.chunks(512).enumerate() {
        for data in chunk {
            assert!(producer.write(batch as u64 * 64, MIDI_1_0, data));
        }
        rig.cycle()
            .expect("last voice held beyond the first release batch");
    }
    assert!(peak(rig.published(0, 0)) > 0.0);
    rig.drop_lane(0);
    assert!(!rig.mixer.buses[0].carries.events);
    assert!(
        !rig.mixer.buses[0].sounding,
        "there is no MIDI destination tracker"
    );
    rig.cycle().expect("first 1024 releases");
    assert_eq!(rig.mixer.buses[0].events.iter().count(), 1024);
    assert_eq!(
        rig.mixer.buses[0].tail, 0,
        "the one-frame retirement tail expired"
    );
    assert!(
        rig.mixer.buses[0].inserts.tail() > 0,
        "the final pitch is still held"
    );
    rig.cycle()
        .expect("last release reaches the synth despite the expired tail");
    assert_eq!(rig.mixer.buses[0].events.iter().count(), 1);
    assert_eq!(rig.mixer.buses[0].inserts.tail(), 0);
    for _ in 0..8 {
        rig.mark_bus(0);
        rig.cycle().expect("release debt exhausted");
        assert!(rig.mixer.buses[0].events.is_empty());
        assert_eq!(rig.mixer.buses[0].tail, 0);
        assert!(!rig.bus_walked(0), "stale offs kept rearming the bus");
        assert_eq!(peak(rig.published(0, 0)), 0.0);
    }
    // Revisit the audio path without striking a note: a skipped off would
    // resurrect its held voice here, after the bus had appeared silent.
    let _producer = rig.play_events(Target::Bus(0), Insertion::PreFader);
    for _ in 0..8 {
        rig.cycle().expect("empty replacement lane");
        assert_eq!(rig.mixer.buses[0].inserts.tail(), 0);
    }
    assert!(peak(rig.published(0, 0)) < 1e-4, "the old voice revived");
}

/// **A release falls all the way back to silence.** A synthesizer that let a
/// note ring on is the stuck note with no key to let go of, and it is the one
/// failure on this path that no meter shows until somebody hears it.
#[test]
fn a_release_takes_the_bus_back_to_silence() {
    let mut rig = instrument_bus(api::PluginKind::Synth, &[(dsp::synth::RELEASE, 1.0)]);

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");
    assert!(peak(rig.published(0, 0)) > 0.0);

    rig.feed_midi(0, &[(0, &[0x80, 60, 0])]);

    for _ in 0..8 {
        rig.cycle().expect("cycle");
    }

    assert!(
        peak(rig.published(0, 0)) < 1e-6,
        "the note was left sounding after the key was let go of"
    );
}

/// **Muting the keyboard's strip stops what it is playing.** A synthesizer is
/// fed from the bus's merge, so an ordinary mute reaches it and the note it held
/// is finished rather than cut off.
#[test]
fn muting_the_keyboard_stops_what_the_synthesizer_is_playing() {
    let mut rig = instrument_bus(api::PluginKind::Synth, &[(dsp::synth::RELEASE, 1.0)]);

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);
    rig.cycle().expect("cycle");
    assert!(peak(rig.published(0, 0)) > 0.0);

    rig.set_mute(Target::Input(0), 1.0, true);

    for _ in 0..8 {
        rig.cycle().expect("cycle");
    }

    assert!(
        peak(rig.published(0, 0)) < 1e-6,
        "muting the channel the keyboard is on left the synthesizer sounding"
    );
}

/// **A strike takes the strip it lands on with it.** Naming the device on a
/// channel is naming it on a *strip*, so muting that strip stops what the
/// keyboard plays exactly as it stops a keyboard somebody plugged in - and
/// finishes the note it had already started rather than leaving it sounding.
#[test]
fn muting_the_channel_stops_what_the_instrument_plays() {
    let (shared, rx) = struck(&[(60, 96)]);

    let mut rig = instrument_rig();

    rig.inject(0, rx);
    rig.cycle().expect("cycle");
    assert_eq!(rig.published_midi(0), [(0, vec![0x90, 60, 96])]);

    rig.set_mute(Target::Input(0), 1.0, true);
    rig.cycle().expect("cycle");

    assert_eq!(
        rig.published_midi(0),
        [(0, vec![0x80, 60, 0])],
        "the note the mute took away was left sounding"
    );

    shared.shared().virtual_note(HAND, 0, 64, 96);
    rig.cycle().expect("cycle");

    assert!(
        rig.published_midi(0).is_empty(),
        "a strike on a muted channel reached the far end"
    );
}

/// The loudest sample in a block.
fn peak(block: &[f32]) -> f32 {
    block.iter().fold(0.0f32, |peak, s| peak.max(s.abs()))
}

/// **A bus is walked for as long as its chain still has something to put out,
/// which is not the same question as what it carries.** The two were one value
/// until an idle audio bus stopped answering `true`, and the difference is
/// audible: unrouting the last source from a bus with a reverb on it cut the
/// tail dead in the middle of a cycle instead of letting it ring out.
///
/// The greying rule is the thing that must not move here. Nothing reaches the
/// bus any more, so it carries nothing and its strip is right to grey; what
/// changes is only which buses the audio pass visits, and it visits this one
/// for exactly the length of the tail the chain declared.
#[test]
fn a_reverb_tail_outlives_the_route_that_fed_it() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .rate(48_000)
        .duration(64)
        .input(Kind::Stereo)
        .bus(Kind::Stereo)
        .output(Kind::Stereo)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.attach_builtin(
        Target::Bus(0),
        PluginKind::Reverb,
        plugin_settings(&[("mix", 100.0), ("predelay", 0.0), ("decay", 100.0)]),
        Vec::new(),
    );

    rig.feed(0, &[1.0; 64]);
    settle(&mut rig);

    assert!(
        rig.mixer.buses[0].carries.audio,
        "a bus with a source routed into it was read as empty"
    );

    rig.unroute(0, 0);

    // A hundred milliseconds of RT60 at 48 kHz, and no predelay in front of it.
    const TAIL: usize = 4_800;

    assert!(
        !rig.mixer.buses[0].carries.audio,
        "unrouting the last source left the bus carrying audio, so the strip \
         would no longer grey"
    );

    assert_eq!(
        rig.mixer.buses[0].tail, TAIL,
        "the reverb's decay was not what armed the pass"
    );

    rig.mark_bus(0);
    rig.cycle().expect("cycle");

    assert!(
        rig.bus_walked(0),
        "the audio pass left the bus the cycle its last route went"
    );

    let first = peak(rig.published(0, 0));

    assert!(
        first > 0.0,
        "the tail was cut the moment the route went: nothing was published"
    );

    // One cycle is already spent, and the last one with anything left owed is
    // the one that takes the count to zero.
    let cycles = TAIL / 64;

    for cycle in 1..cycles {
        rig.mark_bus(0);
        rig.cycle().expect("cycle");

        assert!(
            rig.bus_walked(0),
            "the pass stopped visiting the bus at cycle {cycle}, with tail left"
        );

        assert!(
            !rig.mixer.buses[0].carries.audio,
            "a bus ringing out started carrying audio again, so its strip \
             would un-grey while nothing reaches it"
        );
    }

    assert_eq!(
        rig.mixer.buses[0].tail, 0,
        "the tail did not run out when the reverb's decay did"
    );

    rig.mark_bus(0);
    rig.cycle().expect("cycle");

    assert!(
        !rig.bus_walked(0),
        "the bus went on being mixed after its tail had decayed"
    );
}

#[test]
fn a_pending_harmonic_pitch_path_keeps_an_unrouted_bus_processing() {
    use dsp::descriptor::pitch;

    for rate in [48_000, 96_000, 192_000] {
        let mut rig = Rig::builder()
            .rate(rate)
            .duration(64)
            .input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route(0, 0)
            .send(0, 0)
            .build();
        rig.attach_builtin(
            Target::Bus(0),
            api::PluginKind::Pitch,
            plugin_settings(&[("mode", pitch::FREQUENCY as f64), ("shift", 110.0)]),
            Vec::new(),
        );
        let mut at = 0;
        let feed = |rig: &mut Rig, at: &mut usize| {
            let samples: Vec<_> = (*at..*at + 64)
                .map(|i| (i as f32 * core::f32::consts::TAU * 220.0 / rate as f32).sin() * 0.5)
                .collect();
            *at += 64;
            rig.feed(0, &samples);
            rig.cycle().expect("cycle");
        };
        for _ in 0..rate / 64 / 10 {
            feed(&mut rig, &mut at);
        }
        let plugin = api::PluginId::new(9_000);
        assert!(rig.mixer.buses[0].inserts.set_setting(
            plugin,
            &"shift".parse().unwrap(),
            &api::value_of(&120.0f32).unwrap(),
        ));
        feed(&mut rig, &mut at);
        assert_eq!(rig.mixer.buses[0].inserts.tail(), 0);

        let mode = "mode".parse().unwrap();
        assert!(rig.mixer.buses[0].inserts.set_setting(
            plugin,
            &mode,
            &api::value_of(&(pitch::HERTZ as i64)).unwrap(),
        ));
        // Run the swap all the way to a committed hertz path before asking
        // for frequency again - a request that arrives before that dip ever
        // reaches hertz is honored immediately instead (see
        // `requests_during_either_half_of_a_pitch_swap_reach_the_requested_sound`),
        // and leaves no delay line behind to keep this bus alive for.
        let settle_feeds = ((rate as f32 * 0.012 / 64.0).ceil() as usize) + 1;
        for _ in 0..settle_feeds {
            feed(&mut rig, &mut at);
        }
        assert!(rig.mixer.buses[0].inserts.set_setting(
            plugin,
            &mode,
            &api::value_of(&(pitch::FREQUENCY as i64)).unwrap(),
        ));
        feed(&mut rig, &mut at);
        let declared = rig.mixer.buses[0].inserts.tail();
        assert!(declared > 0, "the committed harmonic path is still pending");
        rig.unroute(0, 0);
        assert!(!rig.mixer.buses[0].carries.audio);
        assert_eq!(rig.mixer.buses[0].tail, declared);
        rig.mark_bus(0);
        rig.cycle().expect("first unrouted cycle");
        assert!(
            rig.bus_walked(0),
            "the pending transition was cut at {rate} Hz"
        );
        let output = rig.published(0, 0);
        assert!(output.iter().all(|sample| sample.is_finite()));
        assert!(peak(output) > 1e-4, "the fading source must still be heard");
        for _ in 0..declared.div_ceil(64) {
            rig.cycle().expect("tail cycle");
        }
        assert_eq!(rig.mixer.buses[0].tail, 0);
        rig.mark_bus(0);
        rig.cycle().expect("tail finished");
        assert!(!rig.bus_walked(0), "the expired tail kept the bus alive");
    }
}

/// **A chain with nothing to emit stops being walked at once**, which is the
/// half of this the gate exists for. `Chain::is_active` is true for any enabled
/// slot, so gating on that would keep every bus with an equalizer on it mixed
/// for ever; an equalizer handed silence puts out silence, so it declares no
/// tail and the pass leaves the moment the route does.
#[test]
fn a_bus_that_only_shapes_what_it_is_given_is_left_at_once() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .rate(48_000)
        .duration(64)
        .input(Kind::Stereo)
        .bus(Kind::Stereo)
        .output(Kind::Stereo)
        .route(0, 0)
        .send(0, 0)
        .builtin(Target::Bus(0), Insertion::PreFader, PluginKind::Eq)
        .build();

    rig.feed(0, &[1.0; 64]);
    settle(&mut rig);

    rig.unroute(0, 0);

    assert!(
        !rig.mixer.buses[0].carries.audio,
        "unrouting the last source left the bus carrying audio, so the strip \
         would no longer grey"
    );

    assert_eq!(
        rig.mixer.buses[0].tail, 0,
        "an equalizer was given a tail to ring out"
    );

    rig.mark_bus(0);
    rig.cycle().expect("cycle");

    assert!(
        !rig.bus_walked(0),
        "a bus with nothing left to emit was mixed anyway"
    );
}

/// **Which plugins hold audio, and how long for.** A tail is what keeps a bus
/// mixed after it has stopped carrying, so a plugin that claims one it does not
/// have is a bus walked for nothing and a plugin that hides one is a tail cut
/// short. Only the plugins built on delay lines have anything to hand back, and
/// an aligner set to no offset holds nothing, which is why it is asked with one.
///
/// **The shifter answers with its mode and is the only one that does.** A
/// harmonic shift holds a window of audio in its own delay line, so its honest
/// tail is tens of milliseconds. A frequency shift is all-pass chains and holds
/// nothing - but that half is **not pinned here**, because `Pitch` counts either
/// side of a mode swap and a freshly configured shifter is still `playing` the
/// default harmonic mode. Pinning it wants the swap settled first.
///
/// **This asks every plugin at rest, and the synthesizer is the one whose
/// answer moves with what it is doing rather than with how it is set.** What it
/// owes is the release of whatever it is holding, so with nothing played it
/// owes nothing and belongs below with the plugins that shape rather than hold;
/// see `a_synthesizer_rings_out_when_the_keyboard_that_fed_it_goes` for the
/// other half.
#[test]
fn only_a_delay_line_holds_audio_worth_ringing_out() {
    use api::PluginKind;

    for &kind in PluginKind::ALL {
        let (settings, holds) = match kind {
            PluginKind::Reverb => (plugin_settings(&[("decay", 1_000.0)]), true),
            PluginKind::Delay => (plugin_settings(&[("time", 500.0)]), true),
            PluginKind::Chorus => (Default::default(), true),
            PluginKind::Saturation => (Default::default(), true),
            PluginKind::Align => (plugin_settings(&[("delay", 100.0)]), true),
            PluginKind::Pitch => (
                plugin_settings(&[("mode", dsp::descriptor::pitch::TWELVE_TET as f64)]),
                true,
            ),
            PluginKind::Voice => (Default::default(), true),
            PluginKind::Eq
            | PluginKind::Compressor
            | PluginKind::Expander
            | PluginKind::Generator
            | PluginKind::Limiter
            | PluginKind::Phaser
            | PluginKind::StereoWidth
            | PluginKind::Position
            | PluginKind::Transient
            | PluginKind::DeEsser
            | PluginKind::Amplifier
            | PluginKind::Synth => (Default::default(), false),
        };

        let mut rig = Rig::builder()
            .rate(48_000)
            .duration(64)
            .bus(Kind::Stereo)
            .build();

        rig.attach_builtin(Target::Bus(0), kind, settings, Vec::new());
        rig.cycle().expect("cycle");

        assert_eq!(
            rig.mixer.buses[0].inserts.tail() > 0,
            holds,
            "{kind:?} disagrees with what it can still put out"
        );
    }
}

/// **A tail is armed on the fall and nowhere else.** Re-arming it every time
/// `refresh_feeds` runs would keep a bus with a reverb on it mixed for ever,
/// which is the whole cost the gate exists to avoid.
#[test]
fn a_tail_is_not_re_armed_while_it_is_running() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .rate(48_000)
        .duration(64)
        .input(Kind::Stereo)
        .bus(Kind::Stereo)
        .output(Kind::Stereo)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.attach_builtin(
        Target::Bus(0),
        PluginKind::Reverb,
        plugin_settings(&[("mix", 100.0), ("predelay", 0.0), ("decay", 100.0)]),
        Vec::new(),
    );

    rig.feed(0, &[1.0; 64]);
    settle(&mut rig);
    rig.unroute(0, 0);

    for _ in 0..10 {
        rig.cycle().expect("cycle");
    }

    let left = rig.mixer.buses[0].tail;

    assert!(left < 4_800, "the tail did not advance at all");

    rig.mixer.refresh_feeds();

    assert_eq!(
        rig.mixer.buses[0].tail, left,
        "a pass over an idle bus wound its tail back up"
    );
}

/// **A bus with no audio layout carries no audio, whatever is sent to it.**
///
/// A bus can now be made with no audio layout at all - that is what a bus of
/// notes is - and such a bus has no channels to sum into. So a stereo channel
/// routed to it delivers nothing, which is what the output measures, and the
/// answer the desk publishes has to say the same.
///
/// **The claim travelled when it was wrong.** `refresh_feeds` hands a bus's
/// answer on to every port the bus feeds, so an unmasked bus made both ends
/// publish audio that had already been measured as silence - and the surface
/// reads the published answer wherever it asks what actually reaches a strip.
/// An output port has always masked its own answer by what it is set up to
/// carry; this is that mask, one layer up.
#[test]
fn a_bus_with_no_audio_layout_carries_no_audio() {
    let mut rig = Rig::builder()
        .duration(64)
        .input(Kind::Stereo)
        .bus(Kind::None)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .build();

    rig.connected(0, true, false);
    rig.feed(0, &[1.0; 64]);

    for _ in 0..4 {
        rig.cycle().expect("cycle");
    }

    assert!(
        rig.mixer.inputs[0].carries.audio,
        "the channel feeding the bus does not carry audio, so this proves nothing"
    );

    assert_eq!(
        peak(rig.published(0, 0)),
        0.0,
        "a bus with no audio layout passed audio, which is the other bug"
    );

    assert!(
        !rig.mixer.buses[0].carries.audio,
        "a bus with no channels to sum into claimed to carry audio"
    );

    assert!(
        !rig.mixer.outputs[0].carries.audio,
        "the claim travelled to the port the bus feeds"
    );

    // The same bus given a layout carries what reaches it, so what the mask
    // reads is the layout rather than an answer switched off for good.
    rig.mixer.buses[0].kind = Kind::Stereo;
    rig.mixer.refresh_feeds();

    assert!(
        rig.mixer.buses[0].carries.audio,
        "a bus given a layout did not take up the audio already routed to it"
    );
}

/// **A synthesizer makes a MIDI-enabled channel a source of its own.** A
/// channel with an audio width has an audio chain, and its own MIDI endpoint is
/// what hands that chain notes - so a synth standing in it carries audio, and
/// sounds, with nothing routed in. An audio width of `None` is the other case
/// and stays silent: there is no chain there to sound.
#[test]
fn a_synth_carries_an_unrouted_midi_channel() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .builtin(Target::Input(0), Insertion::PreFader, PluginKind::Synth)
        .build();

    rig.connected(0, false, false);
    rig.idle(0);

    assert!(
        rig.mixer.inputs[0].carries.audio,
        "a synth on an unrouted MIDI-enabled channel did not carry audio"
    );

    assert!(
        rig.mixer.buses[0].carries.audio,
        "the bus that channel feeds was not told it carries audio"
    );

    rig.feed_midi(0, &[(0, &[0x90, 60, 100])]);

    for _ in 0..8 {
        rig.cycle().expect("sounding cycle");
    }

    assert_eq!(
        rig.mixer.window.input_inactive, 8,
        "no audio producer delivers"
    );
    let loud = peak(rig.published(0, 0));

    assert!(loud > 0.0, "the channel's own synth put out no samples");

    assert!(
        rig.meter(Target::Input(0)).peak() > 0.0,
        "the channel's meter read silence while its synth was sounding"
    );

    rig.set_gain(Target::Input(0), 0.25);
    settle(&mut rig);
    let faded = peak(rig.published(0, 0));

    assert!(
        faded < loud,
        "the channel's fader did not ride the audio its own chain generated"
    );

    rig.set_gain(Target::Input(0), 1.0);
    settle(&mut rig);

    assert!(
        peak(rig.published(0, 0)) > faded,
        "bringing the fader back up did not bring the synth back"
    );

    let mut none = Rig::builder()
        .duration(64)
        .midi_input()
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .builtin(Target::Input(0), Insertion::PreFader, PluginKind::Synth)
        .build();

    none.connected(0, false, false);

    assert!(
        !none.mixer.inputs[0].carries.audio,
        "a channel with no audio width claimed to carry a synth's audio"
    );

    none.feed_midi(0, &[(0, &[0x90, 60, 100])]);

    for _ in 0..8 {
        none.cycle().expect("width-none cycle");
    }

    assert_eq!(
        peak(none.published(0, 0)),
        0.0,
        "a channel with no audio width sounded a synth anyway"
    );
}

/// **A MIDI lane plays into the synth standing in the channel it feeds**, at
/// the tap the lane selects. Live input reaches that chain through the
/// channel's own MIDI endpoint; a take played back into the same point is the
/// same signal arriving from the disk instead of from a cable, so it has to
/// arrive at the same place.
#[test]
fn a_midi_lane_plays_into_the_synth_on_the_channel_it_feeds() {
    use api::PluginKind;

    let mut rig = Rig::builder()
        .duration(64)
        .mixed_input(Kind::Mono)
        .bus(Kind::Mono)
        .output(Kind::Mono)
        .route(0, 0)
        .send(0, 0)
        .builtin(Target::Input(0), Insertion::PreFader, PluginKind::Synth)
        .build();

    rig.connected(0, false, false);
    rig.unplug(0);

    let (_samples, mut into) = rig.play_both(Target::Input(0), Insertion::PreFader);

    assert!(into.write(0, MIDI_1_0, &[0x90, 60, 100]));

    rig.set_transport(true, false);

    for _ in 0..8 {
        rig.cycle().expect("sounding cycle");
    }

    assert!(
        rig.input_walked(0),
        "playback must keep the input processing"
    );
    assert!(
        peak(rig.published(0, 0)) > 0.0,
        "a MIDI take played into a pre-fader tap did not reach the channel's own synth"
    );

    assert!(
        rig.meter(Target::Input(0)).peak() > 0.0,
        "the channel's meter read silence while a take was playing its synth"
    );
}

fn check_track_feed_fold(from: usize, to: Kind, fold: api::Fold) {
    for target in [Target::Input(0), Target::Bus(0), Target::Output(0)] {
        for insertion in [Insertion::PreFader, Insertion::PostFader] {
            let builder = Rig::builder().duration(64).mixed_input(to).mixed_output(to);
            let mut rig = if matches!(target, Target::Bus(_)) {
                builder.bus(to).route(0, 0).send(0, 0).build()
            } else {
                builder.direct(0, 0).build()
            };
            let (mut samples, mut notes) = rig.play_both_with_format(target, insertion, from, fold);
            let left = [0.25; 64];
            let right = [0.75; 64];
            let channels: Vec<&[f32]> = if from == 1 {
                vec![&left]
            } else {
                vec![&left, &right]
            };
            assert!(samples.write(&channels, 64));
            assert!(notes.write(3, MIDI_1_0, &[0x90, 60, 96]));
            rig.set_transport(true, false);
            rig.cycle().unwrap();
            let width = if to == Kind::Mono { 1 } else { 2 };
            for channel in 0..width {
                let expected = if from != width && fold == api::Fold::Refuse {
                    0.0
                } else if from == 2 && width == 1 {
                    1.0
                } else if channel == 1 && from == 2 {
                    0.75
                } else {
                    0.25
                };
                assert_eq!(
                    rig.published(0, channel),
                    &[expected; 64],
                    "{from} -> {width}, {fold:?}, {target:?}, {insertion:?}"
                );
            }
            assert_eq!(rig.published_midi(0), [(3, vec![0x90, 60, 96])]);
        }
    }
}

#[test]
fn track_feed_refuses_mono_to_stereo_but_keeps_midi() {
    check_track_feed_fold(1, Kind::Stereo, api::Fold::Refuse);
}

#[test]
fn track_feed_spreads_mono_to_stereo_and_keeps_midi() {
    check_track_feed_fold(1, Kind::Stereo, api::Fold::Natural);
}

#[test]
fn track_feed_refuses_stereo_to_mono_but_keeps_midi() {
    check_track_feed_fold(2, Kind::Mono, api::Fold::Refuse);
}

#[test]
fn track_feed_spreads_stereo_to_mono_and_keeps_midi() {
    check_track_feed_fold(2, Kind::Mono, api::Fold::Natural);
}

#[test]
fn track_feed_matching_width_stays_audible_under_either_policy() {
    for fold in [api::Fold::Refuse, api::Fold::Natural] {
        check_track_feed_fold(1, Kind::Mono, fold);
        check_track_feed_fold(2, Kind::Stereo, fold);
    }
}
