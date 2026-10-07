//! What adding, removing and re-enabling a plugin costs the thread that adopts
//! the chain, once the control plane has built ahead of it.

use api::{Insertion, PluginId, PluginKind};

use crate::alloc_guard::allocations;
use crate::mixer::{Event, Events, MIDI_1_0};
use crate::shared::Plugin as Described;

use super::super::{Aux, Blocks, Ctx, Levels, Messages, Outs, Plugin, instantiate};
use super::{Inserts, Prepared, start_retiring};

const CTX: Ctx = Ctx {
    rate: 48_000.0,
    frames: 64,
};

const CYCLE_NANOS: u64 = 1_333_333;

fn described(kind: PluginKind) -> Described {
    Described::new(PluginId::random(), kind, Insertion::PreFader, 0)
}

/// What staging the chain does for one plugin on the control plane.
fn stage(plugin: &Described) {
    plugin.staged.put(Prepared::new(
        plugin.kind,
        plugin.settings_map().clone(),
        plugin.keys.clone(),
        plugin.taps.clone(),
        &CTX,
    ));
}

fn cycle(inserts: &mut Inserts) {
    inserts.advance(&CTX, CYCLE_NANOS, 1.0);
}

/// Ramp a bypassed plugin all the way out, as cycles do.
fn ramp_out(inserts: &mut Inserts) {
    for _ in 0..10_000 {
        cycle(inserts);

        if !inserts.pre.is_active() {
            return;
        }
    }

    panic!("the plugin never ramped out");
}

#[test]
fn adding_a_staged_plugin_allocates_nothing() {
    start_retiring();

    for &kind in PluginKind::ALL {
        let mut inserts = Inserts::default();
        inserts.attach(&[]);

        let chain = [described(kind)];
        stage(&chain[0]);

        let ((), count) = allocations(|| {
            inserts.attach(&chain);
            cycle(&mut inserts);
        });

        assert_eq!(count, 0, "adding {kind:?} allocated or freed");
    }
}

#[test]
fn removing_a_plugin_frees_nothing_on_the_adopting_thread() {
    start_retiring();

    for &kind in PluginKind::ALL {
        let mut inserts = Inserts::default();
        let chain = [described(kind)];
        stage(&chain[0]);
        inserts.attach(&chain);
        cycle(&mut inserts);

        let ((), count) = allocations(|| inserts.attach(&[]));

        assert_eq!(count, 0, "removing {kind:?} allocated or freed");
    }
}

#[test]
fn re_enabling_a_staged_plugin_allocates_nothing() {
    start_retiring();

    for &kind in PluginKind::ALL {
        let mut inserts = Inserts::default();
        let mut chain = [described(kind)];
        stage(&chain[0]);
        inserts.attach(&chain);
        cycle(&mut inserts);

        chain[0].enabled = false;
        inserts.attach(&chain);
        ramp_out(&mut inserts);

        chain[0].enabled = true;
        stage(&chain[0]);

        let ((), count) = allocations(|| {
            inserts.attach(&chain);
            cycle(&mut inserts);
        });

        assert_eq!(count, 0, "re-enabling {kind:?} allocated or freed");
        assert!(
            chain[0].staged.take().is_none(),
            "re-enabling {kind:?} left what was staged for it"
        );
    }
}

/// **A signal every builtin does something with**: a chord's notes for the
/// instruments, and a decaying tone with noise under it for the rest.
struct Rig {
    audio: Vec<Vec<f32>>,
    notes: Events,
    phase: u32,
}

impl Rig {
    fn new() -> Self {
        Self {
            audio: vec![vec![0.0; CTX.frames]; 2],
            notes: Events::default(),
            phase: 0,
        }
    }

    /// Run `plugin` over the next `blocks` blocks of the signal, answering what
    /// it put out.
    fn run(&mut self, plugin: &mut dyn Plugin, blocks: usize) -> Vec<f32> {
        let mut out = Vec::new();

        for _ in 0..blocks {
            self.notes.begin();

            if self.phase % 400 == 0 {
                for note in [60u8, 64, 67] {
                    self.notes.push(Event {
                        offset: 0,
                        kind: MIDI_1_0,
                        data: &[0x90, note, 100],
                    });
                }
            }

            for (channel, samples) in self.audio.iter_mut().enumerate() {
                for (frame, sample) in samples.iter_mut().enumerate() {
                    let n = self.phase as usize * CTX.frames + frame;
                    let noise = ((n.wrapping_mul(2_654_435_761) >> 7) % 1000) as f32 / 1000.0;
                    let tone = (n as f32 * (0.03 + channel as f32 * 0.01)).sin();
                    *sample = 0.5 * tone * (-((n % 24_000) as f32) / 6_000.0).exp() + 0.05 * noise;
                }
            }

            let aux = Aux::default().with_notes(Messages::new(&self.notes));
            let mut blocks = Blocks::new(self.audio.iter_mut().map(Vec::as_mut_slice));
            plugin.process(
                &mut blocks,
                &aux,
                &mut Outs::default(),
                &CTX,
                &mut Levels::default(),
            );

            for samples in &self.audio {
                out.extend_from_slice(samples);
            }

            self.phase += 1;
        }

        out
    }
}

fn prepared(kind: PluginKind) -> Box<dyn Plugin> {
    let plugin = described(kind);
    Prepared::new(
        kind,
        plugin.settings_map().clone(),
        Vec::new(),
        Vec::new(),
        &CTX,
    )
    .plugin
}

fn built_in_place(kind: PluginKind) -> Box<dyn Plugin> {
    let mut plugin = instantiate(kind);
    plugin.reconfigure(described(kind).settings_map(), &CTX);
    plugin
}

#[test]
fn a_staged_plugin_sounds_as_one_built_in_place() {
    for &kind in PluginKind::ALL {
        let staged = Rig::new().run(&mut *prepared(kind), 1_000);
        let in_place = Rig::new().run(&mut *built_in_place(kind), 1_000);

        assert!(
            staged
                .iter()
                .map(|s| s.to_bits())
                .eq(in_place.iter().map(|s| s.to_bits())),
            "{kind:?} sounds different staged"
        );
    }
}

#[test]
fn resetting_from_a_fresh_plugin_sounds_as_resetting_in_place() {
    for &kind in PluginKind::ALL {
        let mut swapped = built_in_place(kind);
        let mut cleared = built_in_place(kind);
        let mut a = Rig::new();
        let mut b = Rig::new();

        // Long enough to lap the shortest lines and fill some of the rest.
        a.run(&mut *swapped, 2_000);
        b.run(&mut *cleared, 2_000);

        let mut fresh = prepared(kind);
        swapped.reset_from(&mut *fresh);
        cleared.reset();

        let swapped = a.run(&mut *swapped, 2_000);
        let cleared = b.run(&mut *cleared, 2_000);

        assert!(
            swapped
                .iter()
                .map(|s| s.to_bits())
                .eq(cleared.iter().map(|s| s.to_bits())),
            "{kind:?} sounds different reset from a fresh instance"
        );
    }
}
