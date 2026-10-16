//! A livemix port standing in the graph as a node of its own.

use std::mem::{self, MaybeUninit};
use std::ptr;
use std::sync::Arc;

use anyhow::{Result, bail};
use api::{Kind, PortId as ApiPortId, Signal};
use client::events::ObjectKind;
use client::{ClientNode, ClientNodeId, Direction, GlobalId, GraphLinkObjectId, PortId, Stream};
use pod::{ChoiceType, Type};
use protocol::ffi;
use protocol::flags::ChunkFlags;
use protocol::{Properties, id, prop};

use crate::shared::{AtomicState, Health, SharedState, State};

use super::Bridge;
use super::format::{
    LIVEMIX_PORT, WANTED_DEFAULT_RATE, add_port_params, channel_props, format_dsp,
    write_audio_format,
};
use super::graph::Endpoint;

#[inline]
fn input_chunk_is_mismatch(samples: usize, duration: usize) -> bool {
    samples != duration
}

/// One livemix port standing in the graph as a node of its own.
pub(super) struct Device {
    pub(super) port: ApiPortId,
    pub(super) direction: Direction,
    pub(super) node: Option<ClientNodeId>,
    pub(super) channels: Vec<PortId>,
    pub(super) aux: Vec<PortId>,
    pub(super) links: Vec<Option<GraphLinkObjectId>>,
    pub(super) peers: bool,
    pub(super) control: Option<Arc<AtomicState>>,
    pub(super) published: Option<State>,
    pub(super) format: Option<(u32, usize)>,
}

impl Device {
    /// Which way this node's *auxiliary* ports face, which is the opposite of
    /// the livemix port it stands for: a sink hands on what it was given, and a
    /// source is handed what it passes out.
    #[inline]
    pub(super) fn aux_direction(&self) -> Direction {
        match self.direction {
            Direction::Input => Direction::Output,
            Direction::Output => Direction::Input,
        }
    }
}

/// The identifier a device is known by in the graph: `livemix.<port name>`.
pub(super) fn device_node_name(port: ApiPortId, port_name: &str) -> String {
    let mut slug = String::with_capacity(port_name.len());

    for c in port_name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.extend(c.to_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }

    let slug = slug.trim_matches('-');

    if slug.is_empty() {
        return format!("livemix.{port}");
    }

    format!("livemix.{slug}")
}

/// Everything a device's node says about itself.
pub(super) fn device_props(
    port: ApiPortId,
    direction: Direction,
    port_name: &str,
    kind: Kind,
    icon: Option<&str>,
) -> Vec<(&'static str, String)> {
    let description = if port_name.is_empty() {
        format!("{port}")
    } else {
        port_name.to_string()
    };

    let mut props = vec![
        (prop::NODE_NAME.as_str(), device_node_name(port, port_name)),
        (prop::NODE_DESCRIPTION.as_str(), description.clone()),
        (prop::DEVICE_NICK.as_str(), description),
        (
            prop::MEDIA_CLASS.as_str(),
            match direction {
                Direction::Input => "Audio/Sink",
                Direction::Output => "Audio/Source",
            }
            .to_owned(),
        ),
        (prop::MEDIA_TYPE.as_str(), "Audio".to_owned()),
        (prop::AUDIO_CHANNELS.as_str(), kind.channels().to_string()),
        (
            prop::AUDIO_POSITION.as_str(),
            match kind {
                Kind::Stereo => "FL,FR",
                _ => "MONO",
            }
            .to_owned(),
        ),
        (prop::NODE_VIRTUAL.as_str(), "true".to_owned()),
        (LIVEMIX_PORT, port.to_string()),
    ];

    props.extend(super::application_properties(icon));

    if let Some(icon) = icon {
        props.push((prop::DEVICE_ICON_NAME.as_str(), icon.to_owned()));
    }

    props
}

impl Bridge {
    /// The transport index of a local port on the livemix node, refusing one
    /// that has run into the range the devices use.
    #[inline]
    pub(super) fn device(&self, index: usize) -> Option<&Device> {
        self.devices.get(index)?.as_ref()
    }

    /// The same, to write into.
    #[inline]
    pub(super) fn device_mut(&mut self, index: usize) -> Option<&mut Device> {
        self.devices.get_mut(index)?.as_mut()
    }

    /// The device a client node belongs to, if it is one.
    pub(super) fn device_for_node(&self, node: ClientNodeId) -> Option<usize> {
        self.devices
            .iter()
            .position(|d| d.as_ref().is_some_and(|d| d.node == Some(node)))
    }

    /// Take a free place in the slab, or make one.
    pub(super) fn claim_device(&mut self) -> usize {
        match self.devices.iter().position(Option::is_none) {
            Some(index) => index,
            None => {
                self.devices.push(None);
                self.devices.len() - 1
            }
        }
    }

    /// Stand a port in the graph as a node of its own, answering its place in
    /// the slab.
    pub(super) fn open_device(
        &mut self,
        port: ApiPortId,
        direction: Direction,
        p: &crate::shared::Port,
        stream: &mut Stream,
    ) -> Result<usize> {
        let index = self.claim_device();

        let mut properties = Properties::new();

        for (key, value) in device_props(port, direction, &p.name, p.kind, self.icon.as_deref()) {
            properties.insert(key, &value);
        }

        let ObjectKind::Node(node) = stream.create_object("client-node", &properties)? else {
            bail!("Asked for a client node for {port} and was given something else");
        };

        stream.client_node_set_active(node, true)?;

        let device = Device {
            port,
            direction,
            node: Some(node),
            channels: Vec::new(),
            aux: Vec::new(),
            links: Vec::new(),
            peers: false,
            control: Some(p.control.clone()),
            published: None,
            format: None,
        };

        self.devices[index] = Some(device);
        self.to_device.insert(port, index);

        tracing::info!(?port, ?direction, ?node, "Opened a device node for a strip");

        self.graph.dirty = true;
        Ok(index)
    }

    /// Say what a device's audio *is*, which is what a desktop mixer needs
    /// before it will list the node at all.
    pub(super) fn publish_device_format(
        &mut self,
        index: usize,
        stream: &mut Stream,
        rate: u32,
        channels: usize,
    ) -> Result<()> {
        let Some(device) = self.devices.get_mut(index).and_then(Option::as_mut) else {
            return Ok(());
        };

        let Some(node_id) = device.node else {
            tracing::debug!(target: "livemix::device", index, "publish_device_format: no node");
            return Ok(());
        };

        if device.format == Some((rate, channels)) {
            tracing::debug!(
                target: "livemix::device",
                index, ?node_id, rate, channels,
                "publish_device_format: unchanged, not restated"
            );
            return Ok(());
        }

        tracing::debug!(
            target: "livemix::device",
            index, ?node_id, rate, channels, was = ?device.format,
            "publish_device_format: stating format"
        );

        device.format = Some((rate, channels));

        let direction = device.direction;
        let node = stream.node_mut(node_id)?;
        let mut pod = pod::array();

        node.params.set(
            id::Param::ENUM_FORMAT,
            [pod.clear_mut().embed_object(
                id::ObjectType::FORMAT,
                id::Param::ENUM_FORMAT,
                |obj| write_audio_format(obj, id::AudioFormat::F32, rate, channels),
            )?],
        )?;

        node.params.set(
            id::Param::ENUM_PORT_CONFIG,
            [pod.clear_mut().embed_object(
                id::ObjectType::PARAM_PORT_CONFIG,
                id::Param::ENUM_PORT_CONFIG,
                |obj| {
                    obj.property(id::ParamPortConfig::DIRECTION)
                        .write(match direction {
                            Direction::Input => id::Direction::INPUT,
                            Direction::Output => id::Direction::OUTPUT,
                        })?;
                    obj.property(id::ParamPortConfig::MODE).write_choice(
                        ChoiceType::ENUM,
                        Type::ID,
                        |choice| choice.write((id::PortConfigMode::DSP, id::PortConfigMode::DSP)),
                    )?;
                    obj.property(id::ParamPortConfig::MONITOR).write(false)?;
                    obj.property(id::ParamPortConfig::CONTROL).write(false)?;
                    Ok(())
                },
            )?],
        )?;

        node.params.set(
            id::Param::PORT_CONFIG,
            [pod.clear_mut().embed_object(
                id::ObjectType::PARAM_PORT_CONFIG,
                id::Param::PORT_CONFIG,
                |obj| {
                    obj.property(id::ParamPortConfig::DIRECTION)
                        .write(match direction {
                            Direction::Input => id::Direction::INPUT,
                            Direction::Output => id::Direction::OUTPUT,
                        })?;
                    obj.property(id::ParamPortConfig::MODE)
                        .write(id::PortConfigMode::DSP)?;
                    obj.property(id::ParamPortConfig::MONITOR).write(false)?;
                    obj.property(id::ParamPortConfig::CONTROL).write(false)?;
                    obj.property(id::ParamPortConfig::FORMAT).write_object(
                        id::ObjectType::FORMAT,
                        id::Param::FORMAT,
                        |obj| write_audio_format(obj, id::AudioFormat::F32P, rate, channels),
                    )?;
                    Ok(())
                },
            )?],
        )?;

        stream.node_updated(node_id);
        Ok(())
    }

    /// Answer a session manager that has just configured this device.
    pub(super) fn apply_device_config(
        &mut self,
        node_id: ClientNodeId,
        stream: &mut Stream,
    ) -> Result<()> {
        let Some(index) = self.device_for_node(node_id) else {
            return Ok(());
        };

        let Some(device) = self.devices.get(index).and_then(Option::as_ref) else {
            return Ok(());
        };

        let direction = device.direction;
        let channels = device.channels.clone();
        let rate = device.format.map_or(WANTED_DEFAULT_RATE, |(rate, _)| rate);

        if channels.is_empty() {
            return Ok(());
        }

        tracing::debug!(
            target: "livemix::device",
            index, ?node_id, ?channels, rate,
            "Re-emitting a device's ports for a session manager that configured it"
        );

        let node = stream.node_mut(node_id)?;
        let mut rebuilt = Vec::with_capacity(channels.len());

        for &local in &channels {
            let carried: Vec<(String, String)> = {
                let mut carried = Vec::new();

                if let Ok(port) = node.ports.get(direction, local) {
                    for (key, value) in port.props.iter() {
                        carried.push((key.as_str().to_owned(), value.to_owned()));
                    }
                }

                carried
            };

            let port = node.ports.insert(direction)?;

            for (key, value) in carried {
                port.props.insert(key, &value);
            }

            add_port_params(port, rate, Signal::Audio)?;
            rebuilt.push(port.id);
        }

        for &local in &channels {
            node.ports.remove(direction, local);
        }

        if let Some(device) = self.devices.get_mut(index).and_then(Option::as_mut) {
            device.channels = rebuilt;
        }

        stream.node_updated(node_id);
        Ok(())
    }

    /// Say where this device's fader is, in the words the desktop's own volume
    /// control reads.
    pub(super) fn publish_device_props(
        &mut self,
        index: usize,
        stream: &mut Stream,
        state: State,
    ) -> Result<()> {
        let Some(device) = self.devices.get_mut(index).and_then(Option::as_mut) else {
            return Ok(());
        };

        let Some(node_id) = device.node else {
            return Ok(());
        };

        let channels = device.channels.len().max(1);
        device.published = Some(state);

        let node = stream.node_mut(node_id)?;
        let mut pod = pod::array();

        node.params.set(
            id::Param::PROPS,
            [pod.clear_mut()
                .embed_object(id::ObjectType::PROPS, id::Param::PROPS, |obj| {
                    obj.property(id::Prop::VOLUME).write(state.gain)?;
                    obj.property(id::Prop::MUTE).write(state.mute)?;
                    obj.property(id::Prop::CHANNEL_VOLUMES)
                        .write_array(Type::FLOAT, |array| {
                            for _ in 0..channels {
                                array.write(state.gain)?;
                            }

                            Ok(())
                        })?;
                    Ok(())
                })?],
        )?;

        node.params.set_writable(id::Param::PROPS);
        stream.node_updated(node_id);
        Ok(())
    }

    /// Follow every device's fader, saying so only when one has moved.
    pub(super) fn sync_device_props(&mut self, stream: &mut Stream) -> Result<()> {
        for index in 0..self.devices.len() {
            let Some(device) = self.devices.get(index).and_then(Option::as_ref) else {
                continue;
            };

            let Some(control) = &device.control else {
                continue;
            };

            let state = control.load();

            if device
                .published
                .is_some_and(|p| p.gain == state.gain && p.mute == state.mute)
            {
                continue;
            }

            self.publish_device_props(index, stream, state)?;
        }

        Ok(())
    }

    /// Take a volume set from outside and put it through the strip's own fader.
    pub(super) fn apply_device_props(
        &mut self,
        node_id: ClientNodeId,
        shared: &SharedState,
        stream: &mut Stream,
    ) -> Result<()> {
        let Some(index) = self.device_for_node(node_id) else {
            return Ok(());
        };

        let Some(device) = self.devices.get(index).and_then(Option::as_ref) else {
            return Ok(());
        };

        let port = device.port;
        let control = device.control.clone();
        let Some(state) = device.published else {
            return Ok(());
        };

        let node = stream.node(node_id)?;
        let mut gain = None;
        let mut mute = None;

        for param in node.params.get(id::Param::PROPS) {
            let mut obj = param.value.as_ref();

            while !obj.is_empty() {
                let property = obj.property()?;

                match property.key::<id::Prop>() {
                    id::Prop::VOLUME => {
                        let value = property.value().read_sized::<f32>()?;
                        gain.get_or_insert(value);
                    }
                    id::Prop::CHANNEL_VOLUMES => {
                        let mut array = property.value().read_array()?;
                        let mut loudest = None::<f32>;

                        while let Some(value) = array.next()? {
                            let value = value.read_sized::<f32>()?;
                            loudest = Some(loudest.map_or(value, |l: f32| l.max(value)));
                        }

                        if let Some(loudest) = loudest {
                            gain = Some(loudest);
                        }
                    }
                    id::Prop::MUTE => {
                        mute = Some(property.value().read_sized::<bool>()?);
                    }
                    _ => {}
                }
            }
        }

        let gain = gain.unwrap_or(state.gain);
        let mute = mute.unwrap_or(state.mute);

        if gain == state.gain && mute == state.mute {
            return Ok(());
        }

        shared.update_state(api::ControlTarget::Port { id: port }, |update| {
            update.gain = gain;
            update.mute = mute;
        });

        let state = control.map_or(
            State {
                gain,
                mute,
                ..state
            },
            |control| control.load(),
        );

        self.publish_device_props(index, stream, state)
    }

    /// Take a device's node back out of the graph.
    pub(super) fn drop_device(&mut self, index: usize, stream: &mut Stream) -> Result<()> {
        let Some(device) = self.devices.get_mut(index).and_then(Option::take) else {
            return Ok(());
        };

        self.to_device.remove(&device.port);

        for link in device.links.into_iter().flatten() {
            stream.destroy_graph_link(link)?;
        }

        if let Some(node) = device.node {
            stream.destroy_node(node)?;
        }

        tracing::info!(port = ?device.port, "Closed a strip's device node");
        Ok(())
    }

    /// Build a device node's two sets of ports to the strip's width, and restate
    /// what the node says about itself.
    pub(super) fn sync_device_ports(
        &mut self,
        index: usize,
        p: &crate::shared::Port,
        rate: u32,
        wanted: usize,
        stream: &mut Stream,
    ) -> Result<()> {
        let Some(device) = self.devices.get(index).and_then(Option::as_ref) else {
            return Ok(());
        };

        let Some(node_id) = device.node else {
            return Ok(());
        };

        let id = device.port;
        let direction = device.direction;
        let aux_direction = device.aux_direction();
        let mut changed = false;

        while self
            .device(index)
            .is_some_and(|device| device.channels.len() > wanted)
        {
            let Some(device) = self.device_mut(index) else {
                break;
            };

            if let Some(Some(link)) = device.links.pop() {
                stream.destroy_graph_link(link)?;
            }

            let ports = (device.channels.pop(), device.aux.pop());
            let node = stream.node_mut(node_id)?;

            if let Some(local) = ports.0 {
                changed |= node.ports.remove(direction, local);
            }

            if let Some(local) = ports.1 {
                changed |= node.ports.remove(aux_direction, local);
            }
        }

        while self
            .device(index)
            .is_some_and(|device| device.channels.len() < wanted)
        {
            let node = stream.node_mut(node_id)?;

            let port = node.ports.insert(direction)?;
            port.props
                .insert(prop::FORMAT_DSP, format_dsp(Signal::Audio));
            add_port_params(port, rate, Signal::Audio)?;
            let local = port.id;

            let aux = node.ports.insert(aux_direction)?;
            aux.props
                .insert(prop::FORMAT_DSP, format_dsp(Signal::Audio));
            add_port_params(aux, rate, Signal::Audio)?;
            let aux_local = aux.id;

            let Some(device) = self.device_mut(index) else {
                break;
            };

            device.channels.push(local);
            device.aux.push(aux_local);
            device.links.push(None);
            changed = true;

            tracing::debug!(?id, ?local, ?aux_local, "Built a device channel");

            self.graph.dirty = true;
        }

        let node = stream.node_mut(node_id)?;

        for (key, value) in device_props(id, direction, &p.name, p.kind, self.icon.as_deref()) {
            changed |= node.set_prop(key, &value);
        }

        let Some(device) = self.devices.get(index).and_then(Option::as_ref) else {
            return Ok(());
        };

        let channels = device.channels.clone();
        let aux = device.aux.clone();
        let node = stream.node_mut(node_id)?;

        for (channel, &local) in channels.iter().enumerate() {
            let (name, audio_channel) =
                channel_props(&p.name, p.channel, p.kind, Signal::Audio, channel);
            let port = node.ports.get_mut(direction, local)?;
            changed |= port.props.insert(prop::PORT_NAME, &name);
            changed |= port.props.insert(prop::PORT_ALIAS, &name);

            if let Some(audio_channel) = audio_channel {
                changed |= port.props.insert(prop::AUDIO_CHANNEL, audio_channel);
            }
        }

        for (channel, &local) in aux.iter().enumerate() {
            let name = format!("{}_mix_{channel}", p.name);
            let port = node.ports.get_mut(aux_direction, local)?;
            changed |= port.props.insert(prop::PORT_NAME, &name);
            changed |= port.props.insert(prop::PORT_ALIAS, &name);
        }

        if changed {
            stream.node_updated(node_id);
        }

        Ok(())
    }

    /// Where the rest of the graph should reach one channel of a strip: its
    /// device node when it has one, and the livemix node otherwise.
    pub(super) fn strip_endpoint(
        &self,
        port: ApiPortId,
        channel: usize,
        node_id: ClientNodeId,
        stream: &Stream,
    ) -> Endpoint {
        let Some(mapping) = self.to_port.get(&port) else {
            return Endpoint::Pending;
        };

        let (node, local) = match mapping
            .device
            .filter(|_| channel < mapping.audio_channels)
            .and_then(|index| self.device(index))
        {
            Some(device) => {
                let Some(node) = device.node else {
                    return Endpoint::Pending;
                };

                match device.channels.get(channel) {
                    Some(&local) => (node, local),
                    None => return Endpoint::Absent,
                }
            }
            None => match mapping.channels.get(channel) {
                Some(&local) => (node_id, local),
                None => return Endpoint::Absent,
            },
        };

        let resolved =
            stream
                .node_global(node)
                .zip(stream.own_port_global(node, mapping.direction, local));

        match resolved {
            Some((node, port)) => Endpoint::At(node, port),
            None => Endpoint::Pending,
        }
    }

    /// Make the link each of a device's auxiliary ports wants to the livemix
    /// port it stands beside, for every one that does not have it yet.
    pub(super) fn reconcile_device_links(
        &mut self,
        node_id: ClientNodeId,
        stream: &mut Stream,
    ) -> Result<()> {
        let Some(main_node) = stream.node_global(node_id) else {
            return Ok(());
        };

        for index in 0..self.devices.len() {
            let Some(device) = self.devices.get(index).and_then(Option::as_ref) else {
                continue;
            };

            let Some(device_node_id) = device.node else {
                continue;
            };

            let Some(device_node) = stream.node_global(device_node_id) else {
                continue;
            };

            let direction = device.direction;
            let aux_direction = device.aux_direction();
            let port = device.port;

            let mut wanted = [(0usize, GlobalId::new(0), GlobalId::new(0)); api::MAX_CHANNELS];
            let mut len = 0;

            for channel in 0..device.aux.len() {
                if device.links.get(channel).copied().flatten().is_some() {
                    continue;
                }

                let Some(&aux) = device.aux.get(channel) else {
                    continue;
                };

                let Some(&main) = self
                    .to_port
                    .get(&port)
                    .and_then(|mapping| mapping.channels.get(channel))
                else {
                    continue;
                };

                let (Some(aux_global), Some(main_global)) = (
                    stream.own_port_global(device_node_id, aux_direction, aux),
                    stream.own_port_global(node_id, direction, main),
                ) else {
                    continue;
                };

                let Some(slot) = wanted.get_mut(len) else {
                    break;
                };

                *slot = (channel, aux_global, main_global);
                len += 1;
            }

            for &(channel, aux_global, main_global) in &wanted[..len] {
                let link = match direction {
                    Direction::Input => {
                        stream.create_graph_link(device_node, aux_global, main_node, main_global)?
                    }
                    Direction::Output => {
                        stream.create_graph_link(main_node, main_global, device_node, aux_global)?
                    }
                };

                tracing::debug!(?port, channel, ?link, "Linked a device to its strip");

                if let Some(device) = self.device_mut(index)
                    && let Some(slot) = device.links.get_mut(channel)
                {
                    *slot = Some(link);
                }
            }
        }

        Ok(())
    }
}

/// Carry one channel of a device across, from the input port it arrives on to
/// the output port it leaves by, answering whether anything is linked to the
/// input side.
pub(super) fn cross_channel(
    node: &ClientNode,
    source: PortId,
    sink: PortId,
    cycle: u32,
    duration: usize,
    health: &mut Health,
) -> bool {
    let mut taken = None;

    if let Ok(out) = node.ports.get(Direction::Output, sink) {
        let listening = out.mixes().next().is_some();

        match out.next_output(cycle) {
            Ok(ob) => match ob.buffer().datas.first() {
                Some(data) => match data.uninit_region().cast_array::<MaybeUninit<f32>>() {
                    Ok(region) => {
                        if region.len() < duration {
                            health.output_size_mismatch += 1;
                        }

                        let len = region.len().min(duration);

                        let block = unsafe {
                            ptr::write_bytes(region.as_mut_ptr().cast::<f32>(), 0, len);
                            std::slice::from_raw_parts_mut(region.as_mut_ptr().cast::<f32>(), len)
                        };

                        taken = Some((ob, block, len));
                    }
                    Err(_) if listening => health.output_inactive += 1,
                    Err(_) => {}
                },
                None if listening => health.output_inactive += 1,
                None => {}
            },
            Err(e) if e.no_free_buffer() => {
                if listening {
                    health.output_xruns += 1;
                }
            }
            Err(_) => {
                if listening {
                    health.output_inactive += 1;
                }
            }
        }
    }

    let mut peers = false;

    if let Ok(input) = node.ports.get(Direction::Input, source) {
        for mix in input.mixes() {
            peers = true;

            if !mix.is_negotiated() {
                health.input_inactive += 1;
                continue;
            }

            if !mix.have_data(cycle) {
                if mix.has_delivered() {
                    health.input_xruns += 1;
                } else {
                    health.input_inactive += 1;
                }

                continue;
            }

            let Ok(ib) = mix.next_input(cycle) else {
                health.input_xruns += 1;
                continue;
            };

            if let Some((_, block, len)) = taken.as_mut()
                && let Some(data) = ib.buffer().datas.first()
                && let Some(region) = (unsafe { data.valid_region() })
                && let Ok(region) = region.cast_array::<f32>()
            {
                // SAFETY: ib holds the input buffer through this mix, preventing
                // recycling while its initialized samples are read.
                let samples = unsafe { region.as_slice() };
                let n = (*len).min(samples.len());

                if samples.is_empty() {
                    health.input_inactive += 1;
                } else if input_chunk_is_mismatch(samples.len(), duration) {
                    health.input_size_mismatch += 1;
                }

                for (out, &s) in block[..n].iter_mut().zip(&samples[..n]) {
                    *out += s;
                }
            }

            unsafe {
                ib.need_data();
            }
        }
    }

    if let Some((ob, _, len)) = taken {
        if let Some(data) = ob.buffer().datas.first() {
            data.write_chunk(ffi::Chunk {
                size: u32::try_from(len.saturating_mul(mem::size_of::<f32>())).unwrap_or(u32::MAX),
                offset: 0,
                stride: mem::size_of::<f32>() as i32,
                flags: ChunkFlags::NONE,
            });
        }

        ob.have_data();
    }

    peers
}

#[cfg(test)]
mod size_tests {
    /// The input side is negotiated against the graph quantum, not against
    /// the output buffer capacity. A device buffer may be shorter while the
    /// input still delivered exactly one graph cycle; that is an output-size
    /// fault, not a second input-size fault.
    #[test]
    fn input_size_is_compared_with_graph_duration() {
        let duration = 64;
        let output_capacity = 32;
        let input_samples = 64;

        assert!(!super::input_chunk_is_mismatch(input_samples, duration));
        assert!(super::input_chunk_is_mismatch(output_capacity, duration));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The media class is the whole reason a device exists**, and it reads
    /// backwards: a livemix *input* is somewhere audio is sent to, so it is a
    /// sink, which is what a desktop lists as an output device. Getting the pair
    /// the wrong way round publishes every channel on the wrong side of the
    /// system's device list, which nothing else here would catch.
    #[test]
    fn a_device_publishes_the_class_its_direction_implies() {
        let class = |direction| {
            device_props(ApiPortId::new(1), direction, "mic", Kind::Mono, None)
                .into_iter()
                .find(|(key, _)| *key == prop::MEDIA_CLASS.as_str())
                .map(|(_, value)| value)
        };

        assert_eq!(class(Direction::Input).as_deref(), Some("Audio/Sink"));
        assert_eq!(class(Direction::Output).as_deref(), Some("Audio/Source"));
    }

    /// A device is found in a list by its name, so a channel nobody has named
    /// still needs one: an empty `node.description` is a row with nothing in it.
    #[test]
    fn a_device_is_named_after_its_port_and_never_after_nothing() {
        let named = |name| {
            let props = device_props(
                ApiPortId::new(9),
                Direction::Output,
                name,
                Kind::Stereo,
                None,
            );

            props
                .into_iter()
                .find(|(key, _)| *key == prop::NODE_DESCRIPTION.as_str())
                .map(|(_, value)| value)
                .expect("a device says what it is called")
        };

        assert!(
            named("Talkback").contains("Talkback"),
            "a device is found in a list by the name its strip was given"
        );

        assert!(
            !named("").trim().is_empty(),
            "a channel nobody has named still needs one in a device list"
        );

        let props = device_props(
            ApiPortId::new(9),
            Direction::Output,
            "x",
            Kind::Stereo,
            None,
        );

        assert!(props.contains(&(prop::AUDIO_CHANNELS.as_str(), "2".to_owned())));
        assert!(props.contains(&(prop::AUDIO_POSITION.as_str(), "FL,FR".to_owned())));
    }

    /// A device says its name twice and both have to be there: a node hanging off no
    /// card gets no `device.nick` from `pipewire-pulse`, and a nick is what a lot of
    /// software keys a microphone on. Without one a livemix channel is a blank row
    /// that is offered and cannot be picked.
    #[test]
    fn a_device_carries_a_nick_a_card_would_have_given_it() {
        let props =
            |name| device_props(ApiPortId::new(9), Direction::Output, name, Kind::Mono, None);

        let value = |props: &[(&'static str, String)], key: &str| {
            props
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
                .expect("a device says what it is called")
        };

        for name in ["to discord", ""] {
            let props = props(name);

            assert_eq!(
                value(&props, prop::DEVICE_NICK.as_str()),
                value(&props, prop::NODE_DESCRIPTION.as_str()),
                "a nick is the name the strip was given, and the same one the \
                 description carries"
            );
        }
    }

    /// **The identifier is the mixer's name and the strip's**, folded to what a
    /// device name is spelled with everywhere else on the machine.
    #[test]
    fn a_device_is_identified_as_livemixs() {
        let name = |port, given| {
            device_props(
                ApiPortId::new(port),
                Direction::Output,
                given,
                Kind::Mono,
                None,
            )
            .into_iter()
            .find(|(key, _)| *key == prop::NODE_NAME.as_str())
            .map(|(_, value)| value)
            .expect("a device has a name")
        };

        assert_eq!(name(1, "to discord"), "livemix.to-discord");
        assert_eq!(name(1, "AG06  /  main"), "livemix.ag06-main");

        assert_ne!(name(1, "***"), name(2, "***"));
        assert_ne!(name(1, ""), name(2, ""));
    }

    /// An icon is *named* rather than carried, so a name nothing resolves is a
    /// broken picture where saying nothing would have left the desktop's own.
    /// See `install::installed_icon`, which is what decides.
    #[test]
    fn a_device_names_an_icon_only_when_there_is_one() {
        let icon = |installed| {
            device_props(
                ApiPortId::new(1),
                Direction::Output,
                "mic",
                Kind::Mono,
                installed,
            )
            .into_iter()
            .filter(|(key, _)| {
                *key == prop::DEVICE_ICON_NAME.as_str()
                    || *key == prop::APPLICATION_ICON_NAME.as_str()
            })
            .map(|(_, value)| value)
            .collect::<Vec<_>>()
        };

        assert_eq!(icon(Some("livemix")), ["livemix", "livemix"]);
        assert!(icon(None).is_empty());
    }

    /// Every node livemix creates says it is livemix's, beside its own name.
    #[test]
    fn a_device_names_its_owning_application() {
        let props = device_props(
            ApiPortId::new(1),
            Direction::Input,
            "desktop",
            Kind::Stereo,
            None,
        );

        let get = |name: &str| {
            props
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.as_str())
        };

        assert_eq!(get("application.name"), Some("livemix"));
        assert_eq!(get("application.id"), Some("livemix"));
    }

    /// **A device says nothing about who schedules it.**
    #[test]
    fn a_device_asks_for_no_scheduling_group() {
        let props = device_props(
            ApiPortId::new(3),
            Direction::Input,
            "call",
            Kind::Mono,
            None,
        );

        assert!(
            !props
                .iter()
                .any(|(key, _)| *key == prop::NODE_GROUP.as_str())
        );
    }

    /// **A device is held to the cycle, where the mixer is excused from it.**
    #[test]
    fn a_device_is_held_to_the_cycle() {
        let props = device_props(
            ApiPortId::new(3),
            Direction::Output,
            "monitors",
            Kind::Stereo,
            None,
        );

        assert!(
            !props
                .iter()
                .any(|(key, _)| *key == prop::NODE_ASYNC.as_str())
        );
    }
}
