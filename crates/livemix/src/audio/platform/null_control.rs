//! Attaching the real desk to internal endpoints, without publishing devices.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use api::{Direction, PortId};

use crate::SharedClient;
use crate::audio::{control, instrument};
use crate::mixer::{Format, Injection, PortIndex, Processor};
use crate::shared::{AtomicState, ClientEvent};

struct Mapping {
    slot: usize,
    direction: Direction,
    channels: Vec<Option<PortIndex>>,
    audio_channels: usize,
}

#[derive(Default)]
pub(super) struct Control {
    ports: HashMap<PortId, Mapping>,
    dcas: Vec<Arc<AtomicState>>,
    tracks: control::TrackScratch,
    pub(super) feedback: control::Feedback,
}

impl Control {
    pub(super) fn inputs(&self, out: &mut Vec<PortIndex>) {
        out.clear();
        out.extend(
            self.ports
                .values()
                .filter(|p| p.direction == Direction::Input)
                .flat_map(|p| p.channels.iter().flatten().copied()),
        );
    }

    pub(super) fn update(
        &mut self,
        client: &SharedClient,
        mixer: &mut Processor,
        inject: &mut Option<Injection>,
    ) -> Result<()> {
        let mut pass = control::Reconcile::begin(mixer, client);
        while let Some((_, event)) = client.next() {
            let Some(event) = pass.event(
                mixer,
                client,
                &mut self.dcas,
                |id| self.ports.get(&id).map(|p| (p.slot, p.direction)),
                event,
            ) else {
                continue;
            };

            match event {
                ClientEvent::PortUpdated(id) => {
                    let shared = client.shared();
                    let ports = shared.shared_ports();
                    let Some(port) = ports.get(id) else {
                        continue;
                    };
                    let old = self.ports.remove(&id);
                    let is_new = old.is_none();
                    let slot = old.as_ref().map_or_else(
                        || match port.direction {
                            Direction::Input => mixer
                                .inputs
                                .iter()
                                .position(|p| p.id == PortId::EMPTY)
                                .unwrap_or(mixer.inputs.len()),
                            Direction::Output => mixer
                                .outputs
                                .iter()
                                .position(|p| p.id == PortId::EMPTY)
                                .unwrap_or(mixer.outputs.len()),
                        },
                        |old| old.slot,
                    );
                    let wanted = port.kind.channels() + usize::from(port.midi_enabled);
                    if let Some(old) = old {
                        let changed = old.audio_channels != port.kind.channels()
                            || old.channels.len() != wanted;
                        for index in old.channels.iter().flatten().copied() {
                            if changed && port.direction == Direction::Input {
                                instrument::release(inject, index, mixer);
                            }
                            unindex(mixer, old.direction, index);
                        }
                    }

                    // A strip has at most stereo audio plus one MIDI endpoint.
                    // Separate directions may use the same transport index.
                    let base = slot
                        .checked_mul(3)
                        .ok_or_else(|| anyhow!("too many internal ports"))?;
                    let mut channels = Vec::with_capacity(wanted);
                    for channel in 0..wanted {
                        let index = base
                            .checked_add(channel)
                            .and_then(|index| u32::try_from(index).ok())
                            .ok_or_else(|| anyhow!("too many internal channels"))?;
                        channels.push(Some(PortIndex::new(index)));
                    }
                    control::attach_port(
                        mixer,
                        &shared,
                        &mut self.dcas,
                        id,
                        port,
                        slot,
                        port.direction,
                        &channels,
                        is_new,
                    );
                    for (channel, index) in channels.iter().enumerate() {
                        if let Some(index) = index {
                            let format = if channel < port.kind.channels() {
                                Format::Audio {
                                    rate: super::null::RATE,
                                }
                            } else {
                                Format::Midi
                            };
                            mixer.set_format(port.direction, *index, Some(format));
                        }
                    }
                    self.ports.insert(
                        id,
                        Mapping {
                            slot,
                            direction: port.direction,
                            channels,
                            audio_channels: port.kind.channels(),
                        },
                    );
                    pass.attach(api::ChainHost::Port { id });
                }
                ClientEvent::PortRemoved(id) => {
                    if let Some(old) = self.ports.remove(&id) {
                        for index in old.channels.into_iter().flatten() {
                            if old.direction == Direction::Input {
                                instrument::release(inject, index, mixer);
                            }
                            unindex(mixer, old.direction, index);
                        }
                        control::remove_port(mixer, old.slot, old.direction);
                    }
                }
                ClientEvent::MidiPanic => mixer.arm_midi_panic(),
                ClientEvent::GraphNodeRemoved(id) | ClientEvent::GraphPortRemoved(id)
                    if id == api::VIRTUAL_INSTRUMENT_NODE || id == api::VIRTUAL_INSTRUMENT_PORT =>
                {
                    instrument::disconnect(inject, mixer);
                }
                _ => {}
            }
        }

        let strips = self
            .ports
            .iter()
            .map(|(&id, p)| (id, (p.slot, p.direction)))
            .collect();
        pass.finish(mixer, client, &mut self.dcas, &mut self.tracks, &strips);
        let shared = client.shared();
        mixer.set_ears(&shared.control_ports());
        mixer.watch_buses(&shared.watched_buses());

        let struck = {
            let links = shared
                .graph_links()
                .lock()
                .values()
                .cloned()
                .collect::<Vec<_>>();
            let links = links
                .into_iter()
                .filter(|link| shared.port_connected(link.port))
                .collect::<Vec<_>>();
            let nodes = shared.graph_nodes().lock();
            let ports = shared.graph_ports().lock();
            let mut struck = Vec::new();
            for link in links {
                let Some(mapping) = self.ports.get(&link.port) else {
                    continue;
                };
                let Some(channel) = link.channel() else {
                    continue;
                };
                if !link.enabled
                    || link.direction != Direction::Input
                    || mapping.direction != Direction::Input
                    || channel as usize != mapping.audio_channels
                {
                    continue;
                }
                let Some(Some(index)) = mapping.channels.get(channel as usize) else {
                    continue;
                };
                if control::matching_ports(&nodes, &ports, &link.rule, link.direction)
                    .iter()
                    .any(|&(_, id)| id == api::VIRTUAL_INSTRUMENT_PORT)
                {
                    struck.push(*index);
                }
            }
            struck.sort_unstable();
            struck.dedup();
            struck
        };

        for mapping in self
            .ports
            .values()
            .filter(|p| p.direction == Direction::Input)
        {
            if let Some(input) = mixer.inputs.get_mut(mapping.slot) {
                input.connected = api::Carries {
                    audio: false,
                    events: mapping
                        .channels
                        .iter()
                        .flatten()
                        .any(|index| struck.contains(index)),
                };
            }
        }
        instrument::reconcile(inject, struck, client, mixer);
        mixer.refresh_feeds();
        control::publish_carries(mixer, client);
        Ok(())
    }
}

fn unindex(mixer: &mut Processor, direction: Direction, index: PortIndex) {
    match direction {
        Direction::Input => mixer.input_channels.remove(index),
        Direction::Output => mixer.output_channels.remove(index),
    }
}
