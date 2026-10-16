//! Where each strip channel meets the graph.
//!
//! A strip channel is a [`PortIndex`] of livemix's own and no port of any node.
//! It is carried by every port that stands for it: the matching channel of its
//! strip's virtual device, and one port on the capture or playback stream of
//! each external node a rule wires it to. The mix reads the sum of an input's
//! ports and writes the same block to every port of an output.

use std::collections::{BTreeMap, HashMap};

use client::{ClientNodeId, Direction, GlobalId, PortId, Stream};

use crate::mixer::{Format, PortIndex, Processor};

use super::Bridge;
use super::format::negotiated;

/// One port carrying a strip channel: the node it is on, and its local id.
pub(super) type Endpoint = (ClientNodeId, PortId);

/// Every strip channel and the ports carrying it, per direction.
#[derive(Default)]
pub(super) struct Endpoints {
    pub(super) inputs: Vec<(PortIndex, Vec<Endpoint>)>,
    pub(super) outputs: Vec<(PortIndex, Vec<Endpoint>)>,
    by_port: HashMap<(ClientNodeId, Direction, PortId), PortIndex>,
}

impl Endpoints {
    /// Every strip channel of one direction, with its ports.
    #[inline]
    pub(super) fn of_direction(&self, direction: Direction) -> &[(PortIndex, Vec<Endpoint>)] {
        match direction {
            Direction::Input => &self.inputs,
            Direction::Output => &self.outputs,
        }
    }

    /// The ports carrying one strip channel.
    pub(super) fn of(&self, direction: Direction, index: PortIndex) -> &[Endpoint] {
        let channels = self.of_direction(direction);

        match channels.binary_search_by_key(&index, |(index, _)| *index) {
            Ok(at) => &channels[at].1,
            Err(_) => &[],
        }
    }

    /// The strip channel one of livemix's ports carries.
    pub(super) fn index(
        &self,
        node: ClientNodeId,
        direction: Direction,
        port: PortId,
    ) -> Option<PortIndex> {
        self.by_port.get(&(node, direction, port)).copied()
    }

    /// The global ids of every port carrying one strip channel that the
    /// registry has echoed back so far.
    pub(super) fn globals<'a>(
        &'a self,
        direction: Direction,
        index: PortIndex,
        stream: &'a Stream,
    ) -> impl Iterator<Item = GlobalId> + 'a {
        self.of(direction, index)
            .iter()
            .filter_map(move |&(node, port)| stream.own_port_global(node, direction, port))
    }
}

impl Bridge {
    /// Work out afresh which ports carry which strip channel, once something
    /// has moved: a strip, a device's ports or a stream's.
    pub(super) fn rebuild_endpoints(&mut self) -> bool {
        if !std::mem::take(&mut self.endpoints_dirty) {
            return false;
        }

        let mut channels = BTreeMap::<(bool, PortIndex), Vec<Endpoint>>::new();

        let mappings = self
            .to_port
            .values()
            .chain(self.retiring.iter().map(|retirement| &retirement.mapping));

        for mapping in mappings {
            let output = mapping.direction == Direction::Output;
            let device = mapping.device.and_then(|index| self.device(index));

            for (channel, id) in mapping.channels.iter().enumerate() {
                let index = PortIndex::new(id.index() as u32);
                let list = channels.entry((output, index)).or_default();

                if channel < mapping.audio_channels
                    && let Some(device) = device
                    && let Some(node) = device.node
                    && let Some(&local) = device.channels.get(channel)
                {
                    list.push((node, local));
                }
            }
        }

        for (key, node) in &self.streams {
            let output = key.direction == Direction::Output;

            for (id, &local) in &node.ports {
                let index = PortIndex::new(id.index() as u32);

                if let Some(list) = channels.get_mut(&(output, index)) {
                    list.push((node.node, local));
                }
            }
        }

        let mut endpoints = Endpoints::default();

        for ((output, index), list) in channels {
            let direction = if output {
                Direction::Output
            } else {
                Direction::Input
            };

            for &(node, port) in &list {
                endpoints.by_port.insert((node, direction, port), index);
            }

            match direction {
                Direction::Input => endpoints.inputs.push((index, list)),
                Direction::Output => endpoints.outputs.push((index, list)),
            }
        }

        self.endpoints = endpoints;
        true
    }

    /// Tell the mixer what each strip channel carries, as the ports carrying
    /// it have negotiated: the first negotiated port's format, or none while
    /// no port has one.
    pub(super) fn sync_formats(&self, mixer: &mut Processor, stream: &Stream) {
        for direction in [Direction::Input, Direction::Output] {
            for (index, _) in self.endpoints.of_direction(direction) {
                self.sync_format(mixer, direction, *index, stream);
            }
        }
    }

    /// The same, for one strip channel.
    pub(super) fn sync_format(
        &self,
        mixer: &mut Processor,
        direction: Direction,
        index: PortIndex,
        stream: &Stream,
    ) {
        let format = self
            .endpoints
            .of(direction, index)
            .iter()
            .find_map(|&(node, port)| {
                let port = stream.node(node).ok()?.ports.get(direction, port).ok()?;
                negotiated(port)
            });

        let current = match direction {
            Direction::Input => mixer
                .input_channels
                .get(index)
                .and_then(|(slot, channel)| mixer.inputs.get(slot)?.channels.get(channel))
                .map(|channel| channel.format),
            Direction::Output => mixer
                .output_channels
                .get(index)
                .and_then(|(slot, channel)| mixer.outputs.get(slot)?.channels.get(channel))
                .map(|channel| channel.format),
        };

        let Some(current) = current else {
            return;
        };

        if format == current || (format.is_none() && current == Some(Format::Midi)) {
            return;
        }

        mixer.set_format(super::graph::client_direction(direction), index, format);
    }
}
