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

            if self.phase.is_multiple_of(400) {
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

/// **A desk with one stereo input, the audio side of it, and one surface
/// watching**, reconciled the way a backend does: what a backend keeps between
/// passes is made here, and [`Desk::reconcile`] is the pass alone.
struct Desk {
    shared: crate::shared::Shared,
    client: crate::SharedClient,
    observer: crate::SharedClient,
    mixer: crate::mixer::Processor,
    dcas: Vec<std::sync::Arc<crate::shared::AtomicState>>,
    tracks: crate::audio::control::TrackScratch,
    strips: std::collections::HashMap<api::PortId, (usize, api::Direction)>,
    host: api::ChainHost,
}

impl Desk {
    fn new() -> Self {
        use crate::mixer::{Format, PortIndex};
        use api::{Direction, Kind};

        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .expect("desk");

        let state = shared.shared();
        state.set_graph_rate(CTX.rate as u32);
        state.set_graph_quantum(CTX.frames as u32);
        let id = state.add_port(Direction::Input, Kind::Stereo, false);

        let wake = std::sync::Arc::new(crate::Wake::new().expect("wake"));
        let client = shared.wake_client(wake);
        client.initialize(false);
        let observer = shared.notify_client();
        observer.initialize(false);

        let mut mixer = crate::mixer::Processor::new();
        mixer.graph_rate = CTX.rate as u32;
        let mut dcas = Vec::new();

        {
            let ports = state.ports().lock();
            let port = ports.get(&id).expect("input");
            crate::audio::control::attach_port(
                &mut mixer,
                &state,
                &mut dcas,
                id,
                port,
                0,
                Direction::Input,
                &[Some(PortIndex::new(0)), Some(PortIndex::new(1))],
                true,
            );
        }

        for channel in 0..2 {
            let rate = CTX.rate as u32;
            let format = Some(Format::Audio { rate });
            mixer.set_format(Direction::Input, PortIndex::new(channel), format);
        }

        let mut desk = Self {
            shared,
            client,
            observer,
            mixer,
            dcas,
            tracks: Default::default(),
            strips: [(id, (0, Direction::Input))].into_iter().collect(),
            host: api::ChainHost::Port { id },
        };

        desk.reconcile();
        desk.observe();
        desk
    }

    /// What the surface does with everything it has been told.
    fn observe(&self) {
        while self.observer.next().is_some() {}
    }

    /// **One whose input already has a post-fader compressor keyed off another
    /// input and tapped into an output**, so that a pass adopting its chain
    /// has keys and taps to restate.
    fn keyed_and_tapped() -> Self {
        use api::{ChannelMap, Direction, Kind, PluginKey, TapTarget};

        let mut desk = Self::new();
        let state = desk.shared.shared();
        let side = state.add_port(Direction::Input, Kind::Mono, false);
        let out = state.add_port(Direction::Output, Kind::Stereo, false);

        let compressor = desk.add_at(PluginKind::Compressor, Insertion::PostFader);
        let state = desk.shared.shared();
        let key = PluginKey::new(1, side, Insertion::PreFader, ChannelMap::AUTO);
        state.set_plugin_key(desk.host, compressor, key);
        let to = TapTarget::Port { id: out };
        state.set_plugin_tap(desk.host, compressor, 0, to, ChannelMap::AUTO);

        desk.observe();
        desk.reconcile();
        cycle(desk.inserts());

        assert!(!desk.mixer.keys.is_empty(), "nothing keyed");
        assert!(!desk.mixer.taps.is_empty(), "nothing tapped");
        desk
    }

    /// Every desk a pass is measured on.
    fn each() -> [Self; 2] {
        [Self::new(), Self::keyed_and_tapped()]
    }

    fn add(&mut self, kind: PluginKind) -> PluginId {
        self.add_at(kind, Insertion::PreFader)
    }

    fn add_at(&mut self, kind: PluginKind, insertion: Insertion) -> PluginId {
        let state = self.shared.shared();
        let ids = |state: &crate::shared::SharedState<'_>| {
            let plugins = state.plugins().lock();
            let chain = plugins
                .get(&self.host)
                .map(Vec::as_slice)
                .unwrap_or_default();
            chain.iter().map(|plugin| plugin.id).collect::<Vec<_>>()
        };

        let before = ids(&state);
        state.add_plugin(self.host, kind, insertion, 0);
        let id = ids(&state).into_iter().find(|id| !before.contains(id));

        self.observe();
        id.expect("an added plugin")
    }

    fn remove(&mut self, plugin: PluginId) {
        self.shared.shared().remove_plugin(self.host, plugin);
        self.observe();
    }

    fn enable(&mut self, plugin: PluginId, enabled: bool) {
        let state = self.shared.shared();
        state.set_plugin_enabled(self.host, plugin, enabled);
        self.observe();
    }

    /// One pass over everything the backend has been told.
    fn reconcile(&mut self) {
        let Self {
            client,
            mixer,
            dcas,
            tracks,
            strips,
            ..
        } = self;

        let mut pass = crate::audio::control::Reconcile::begin(mixer, client);

        while let Some((_, event)) = client.next() {
            let unanswered = pass.event(mixer, client, dcas, |id| strips.get(&id).copied(), event);
            drop(unanswered);
        }

        pass.finish(mixer, client, dcas, tracks, strips);
    }

    fn inserts(&mut self) -> &mut Inserts {
        &mut self.mixer.inputs[0].inserts
    }
}

#[test]
fn a_reconcile_pass_adding_a_plugin_allocates_nothing() {
    start_retiring();

    for &kind in PluginKind::ALL {
        for (n, mut desk) in Desk::each().into_iter().enumerate() {
            desk.add(kind);

            let ((), count) = allocations(|| {
                desk.reconcile();
                cycle(desk.inserts());
            });

            assert_eq!(
                count, 0,
                "a pass adding {kind:?} on desk {n} allocated or freed"
            );
        }
    }
}

#[test]
fn a_reconcile_pass_removing_a_plugin_frees_nothing() {
    start_retiring();

    for &kind in PluginKind::ALL {
        for (n, mut desk) in Desk::each().into_iter().enumerate() {
            let plugin = desk.add(kind);
            desk.reconcile();
            cycle(desk.inserts());

            desk.remove(plugin);

            let ((), count) = allocations(|| desk.reconcile());

            assert_eq!(
                count, 0,
                "a pass removing {kind:?} on desk {n} allocated or freed"
            );
        }
    }
}

#[test]
fn a_reconcile_pass_re_enabling_a_plugin_allocates_nothing() {
    start_retiring();

    for &kind in PluginKind::ALL {
        for (n, mut desk) in Desk::each().into_iter().enumerate() {
            let plugin = desk.add(kind);
            desk.reconcile();
            cycle(desk.inserts());

            desk.enable(plugin, false);
            desk.reconcile();
            ramp_out(desk.inserts());

            desk.enable(plugin, true);

            let ((), count) = allocations(|| {
                desk.reconcile();
                cycle(desk.inserts());
            });

            assert_eq!(
                count, 0,
                "a pass re-enabling {kind:?} on desk {n} allocated or freed"
            );
        }
    }
}
