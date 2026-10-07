use std::collections::BTreeMap;

use api::{PluginKind, Value};

use crate::mixer::{Event, Events, MIDI_1_0};

use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Messages, Outs, Plugin, Signal, instantiate};

/// One stage of a [`Dsp`], and whether its detector reads the key signal
/// rather than the block it works.
struct Stage {
    plugin: Box<dyn Plugin>,
    keyed: bool,
    settings: BTreeMap<ConfigKey, Value>,
}

/// **Builtins run in series over blocks of their own, with no mixer around
/// them.** What this prices is the plugins' DSP alone: no routing, metering,
/// bypass crossfade or tap delivery, which the whole-cycle benches already
/// cover. Each [`Dsp::process`] hands the first stage the next stretch of the
/// fed signal, so a plugin that attenuates or rings out is never measured on
/// its own silence, and one that tracks pitch never sees a splice.
pub struct Dsp {
    stages: Vec<Stage>,
    source: Source,
    key: Source,
    audio: Vec<Vec<f32>>,
    keys: Vec<Vec<f32>>,
    notes: Events,
    ctx: Ctx,
}

impl Dsp {
    /// An empty series working `channels` blocks of `frames` at `rate`.
    pub fn new(rate: u32, frames: usize, channels: usize) -> Self {
        Self {
            stages: Vec::new(),
            source: Source::default(),
            key: Source::default(),
            audio: vec![vec![0.0; frames]; channels],
            keys: vec![vec![0.0; frames]; channels],
            notes: Events::default(),
            ctx: Ctx {
                rate: rate as f32,
                frames,
            },
        }
    }

    /// Append a builtin with the named descriptor settings.
    pub fn plugin(self, kind: PluginKind, settings: &[(&str, Value)]) -> Self {
        self.stage(kind, settings, false)
    }

    /// Append a builtin whose detector is keyed off the signal handed to
    /// [`Dsp::key`].
    pub fn keyed(self, kind: PluginKind, settings: &[(&str, Value)]) -> Self {
        self.stage(kind, settings, true)
    }

    fn stage(mut self, kind: PluginKind, settings: &[(&str, Value)], keyed: bool) -> Self {
        let stored = stored(kind, settings);
        let mut plugin = instantiate(kind);
        plugin.reconfigure(&stored, &self.ctx);
        self.stages.push(Stage {
            plugin,
            keyed,
            settings: stored,
        });
        self
    }

    /// Reconfigure every stage from its settings, every descriptor field stored
    /// as a desk stores them: what one setting change costs a slot on the
    /// audio thread.
    pub fn reconfigure(&mut self) {
        for stage in &mut self.stages {
            stage.plugin.reconfigure(&stage.settings, &self.ctx);
        }
    }

    /// The signal fed to every channel, read on from block to block and
    /// looped at its end. Silence until something is fed.
    pub fn feed(&mut self, samples: &[f32]) {
        self.source = Source::new(samples);
    }

    /// The signal a keyed stage's detector reads, on every channel, read on as
    /// [`Dsp::feed`]'s is.
    pub fn key(&mut self, samples: &[f32]) {
        self.key = Source::new(samples);
    }

    /// MIDI 1.0 messages placed in the next block only, as `(offset, bytes)`.
    pub fn notes(&mut self, messages: &[(u32, &[u8])]) {
        self.notes.begin();

        for &(offset, data) in messages {
            self.notes.push(Event {
                offset,
                kind: MIDI_1_0,
                data,
            });
        }
    }

    /// Run one block through every stage.
    pub fn process(&mut self) {
        let Dsp {
            stages,
            source,
            key,
            audio,
            keys,
            notes,
            ctx,
        } = self;

        source.read(audio);
        key.read(keys);

        for stage in stages.iter_mut() {
            let aux = if stage.keyed {
                Aux::keyed(Signal::new(keys.iter().map(Vec::as_slice)))
            } else {
                Aux::default()
            };

            let aux = aux.with_notes(Messages::new(notes));
            let mut blocks = Blocks::new(audio.iter_mut().map(Vec::as_mut_slice));
            let mut outs = Outs::default();
            let mut levels = Levels::default();

            stage
                .plugin
                .process(&mut blocks, &aux, &mut outs, ctx, &mut levels);
        }

        notes.begin();
    }

    /// The last block processed, one channel of it.
    pub fn output(&self, channel: usize) -> &[f32] {
        self.audio.get(channel).map_or(&[], Vec::as_slice)
    }
}

/// Every descriptor field at its default, overridden by `settings`, as a desk
/// stores them.
fn stored(kind: PluginKind, settings: &[(&str, Value)]) -> BTreeMap<ConfigKey, Value> {
    let mut stored: BTreeMap<ConfigKey, Value> = dsp::descriptor(kind)
        .params
        .iter()
        .filter_map(|param| Some((param.key.parse().ok()?, param.encoded_default())))
        .collect();

    stored.extend(crate::mixer::testing::values(settings));
    stored
}

/// **A builtin as a new chain slot leaves it**: instantiated, then configured
/// once, which is what adding a plugin costs the thread that adopts the chain
/// and runs its next cycle. Dropping one is what removing a plugin costs it.
pub struct Instance {
    plugin: Box<dyn Plugin>,
}

impl Instance {
    pub fn new(kind: PluginKind, rate: u32, frames: usize, settings: &[(&str, Value)]) -> Self {
        let ctx = Ctx {
            rate: rate as f32,
            frames,
        };

        let mut plugin = instantiate(kind);
        plugin.reconfigure(&stored(kind, settings), &ctx);
        Self { plugin }
    }

    /// Forget all signal state, as re-enabling a bypassed slot does.
    pub fn reset(&mut self) {
        self.plugin.reset();
    }
}

/// A looped signal and how far into it the next block starts.
#[derive(Default)]
struct Source {
    samples: Vec<f32>,
    at: usize,
}

impl Source {
    fn new(samples: &[f32]) -> Self {
        Self {
            samples: samples.to_vec(),
            at: 0,
        }
    }

    /// Copy the next block into every channel and move on past it.
    fn read(&mut self, channels: &mut [Vec<f32>]) {
        let len = self.samples.len();

        if len == 0 {
            for channel in channels.iter_mut() {
                channel.fill(0.0);
            }

            return;
        }

        let mut frames = 0;

        for channel in channels.iter_mut() {
            let mut at = self.at;
            let mut rest = channel.as_mut_slice();

            while !rest.is_empty() {
                let from = self.samples.get(at..).unwrap_or_default();
                let n = from.len().min(rest.len());
                let (to, tail) = rest.split_at_mut(n);
                to.copy_from_slice(from.get(..n).unwrap_or_default());
                rest = tail;
                at = (at + n) % len;
            }

            frames = channel.len();
        }

        self.at = (self.at + frames) % len;
    }
}
