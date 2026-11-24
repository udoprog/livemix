//! A livemix port standing in the graph as a node of its own: a virtual sink
//! apps play into, or a virtual source they record from. The mix reads and
//! writes its ports directly; nothing links it to another livemix node.

use std::sync::Arc;

use anyhow::{Result, bail};
use api::{Kind, PortId as ApiPortId, Signal};
use client::events::ObjectKind;
use std::mem::MaybeUninit;

use client::{ClientNode, ClientNodeId, Direction, PortId, Stream};
use pod::{ChoiceType, Type};
use protocol::ffi;
use protocol::flags::ChunkFlags;
use protocol::{Properties, id, prop};

use crate::shared::{AtomicState, SharedState, State};

use super::format::{
    LIVEMIX_PORT, PortRole, WANTED_DEFAULT_RATE, add_port_params, format_dsp, port_names,
    write_audio_format,
};
use super::{Bridge, Common};

/// One livemix port standing in the graph as a node of its own.
pub(super) struct Device {
    pub(super) port: ApiPortId,
    pub(super) direction: Direction,
    pub(super) node: Option<ClientNodeId>,
    pub(super) channels: Vec<PortId>,
    /// A sink's monitor ports, one per channel, carrying what plays into the
    /// matching channel as a real sink's monitor does. A source has none.
    pub(super) monitors: Vec<PortId>,
    pub(super) control: Option<Arc<AtomicState>>,
    pub(super) published: Option<State>,
    pub(super) format: Option<(u32, usize)>,
}

/// Fold a name to what a node name is spelled with: lower case, with every run
/// of anything else as one dash. Empty where nothing is left.
pub(super) fn slug(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());

    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.extend(c.to_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }

    slug.trim_matches('-').to_owned()
}

/// The identifier a device is known by in the graph: `livemix.<port name>`.
pub(super) fn device_node_name(port: ApiPortId, port_name: &str) -> String {
    let slug = slug(port_name);

    if slug.is_empty() {
        return format!("livemix.{port}");
    }

    format!("livemix.{slug}")
}

/// Everything a device's node says about itself.
///
/// A sink is where data enters livemix, so it runs every cycle whether or not
/// anything plays into it, and the mix waits for it. A source is where data
/// leaves, so it waits for the mix to trigger it.
pub(super) fn device_props(
    port: ApiPortId,
    direction: Direction,
    port_name: &str,
    kind: Kind,
    common: &Common,
) -> Vec<(&'static str, String)> {
    let description = if port_name.is_empty() {
        format!("{port}")
    } else {
        port_name.to_string()
    };

    let mut props = vec![
        (prop::NODE_NAME.as_str(), device_node_name(port, port_name)),
        (prop::NODE_DESCRIPTION.as_str(), description.clone()),
        (prop::NODE_NICK.as_str(), description.clone()),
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
        (prop::STATE_RESTORE_PROPS.as_str(), "false".to_owned()),
        (prop::STATE_RESTORE_TARGET.as_str(), "false".to_owned()),
        (LIVEMIX_PORT, port.to_string()),
    ];

    match direction {
        Direction::Input => props.push((prop::NODE_ALWAYS_PROCESS.as_str(), "true".to_owned())),
        Direction::Output => props.extend(common.output_properties()),
    }

    props.extend(common.properties());

    if let Some(icon) = common.icon() {
        props.push((prop::DEVICE_ICON_NAME.as_str(), icon.to_owned()));
    }

    props
}

impl Bridge {
    /// One device, by its place in the slab.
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

        for (key, value) in device_props(port, direction, &p.name, p.kind, &self.common) {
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
            monitors: Vec::new(),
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
        let monitor = device.direction == Direction::Input;
        publish_node_format(stream, node_id, device.direction, monitor, rate, channels)
    }

    /// Answer a session manager that has just configured one of livemix's
    /// nodes: a device, or one of its audio streams.
    pub(super) fn apply_device_config(
        &mut self,
        node_id: ClientNodeId,
        stream: &mut Stream,
    ) -> Result<()> {
        if let Some((key, node)) = self.streams.iter_mut().find(|(_, s)| s.node == node_id) {
            if key.midi || node.ports.is_empty() {
                return Ok(());
            }

            let rate = node.format.map_or(WANTED_DEFAULT_RATE, |(rate, _)| rate);
            let locals = node.ports.values().copied().collect::<Vec<_>>();
            let rebuilt = rebuild_ports(stream, node_id, key.direction, &locals, rate)?;

            for (local, rebuilt) in node.ports.values_mut().zip(rebuilt) {
                *local = rebuilt;
            }

            self.endpoints_dirty = true;
            self.graph.dirty = true;
            return Ok(());
        }

        let Some(index) = self.device_for_node(node_id) else {
            return Ok(());
        };

        let Some(device) = self.devices.get(index).and_then(Option::as_ref) else {
            return Ok(());
        };

        let direction = device.direction;
        let channels = device.channels.clone();
        let monitors = device.monitors.clone();
        let rate = device.format.map_or(WANTED_DEFAULT_RATE, |(rate, _)| rate);

        if channels.is_empty() {
            return Ok(());
        }

        tracing::debug!(
            target: "livemix::device",
            index, ?node_id, ?channels, rate,
            "Re-emitting a device's ports for a session manager that configured it"
        );

        let rebuilt = rebuild_ports(stream, node_id, direction, &channels, rate)?;
        let monitors = rebuild_ports(stream, node_id, Direction::Output, &monitors, rate)?;

        if let Some(device) = self.devices.get_mut(index).and_then(Option::as_mut) {
            device.channels = rebuilt;
            device.monitors = monitors;
        }

        self.endpoints_dirty = true;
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
        if self.apply_stream_props(node_id, shared, stream)? {
            return Ok(());
        }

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
        self.endpoints_dirty = true;

        if let Some(node) = device.node {
            self.schedule.forget(node);
            stream.destroy_node(node)?;
        }

        tracing::info!(port = ?device.port, "Closed a strip's device node");
        Ok(())
    }

    /// Build a device node's ports to the strip's width, and restate what the
    /// node says about itself.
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
        let mut changed = false;

        while let Some(device) = self.device_mut(index)
            && device.channels.len() > wanted
        {
            let Some(local) = device.channels.pop() else {
                break;
            };

            changed |= stream.node_mut(node_id)?.ports.remove(direction, local);
            self.endpoints_dirty = true;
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

            let Some(device) = self.device_mut(index) else {
                break;
            };

            device.channels.push(local);
            changed = true;

            tracing::debug!(?id, ?local, "Built a device channel");

            self.endpoints_dirty = true;
            self.graph.dirty = true;
        }

        let monitored = match direction {
            Direction::Input => wanted,
            Direction::Output => 0,
        };

        changed |= self.sync_monitor_ports(index, node_id, rate, monitored, stream)?;

        let node = stream.node_mut(node_id)?;

        for (key, value) in device_props(id, direction, &p.name, p.kind, &self.common) {
            changed |= node.set_prop(key, &value);
        }

        let Some(device) = self.devices.get(index).and_then(Option::as_ref) else {
            return Ok(());
        };

        let channels = device.channels.clone();
        let monitors = device.monitors.clone();
        let node = stream.node_mut(node_id)?;

        let role = match direction {
            Direction::Input => PortRole::Sink,
            Direction::Output => PortRole::Source,
        };

        let named = channels
            .iter()
            .map(|&local| (role, direction, local))
            .enumerate()
            .chain(
                monitors
                    .iter()
                    .map(|&local| (PortRole::Monitor, Direction::Output, local))
                    .enumerate(),
            );

        for (channel, (role, direction, local)) in named {
            let names = port_names(role, &p.name, p.channel, p.kind, Signal::Audio, channel);
            let port = node.ports.get_mut(direction, local)?;
            changed |= port.props.insert(prop::PORT_NAME, &names.name);
            changed |= port.props.insert(prop::PORT_ALIAS, &names.alias);
            changed |= port.props.insert(prop::PORT_GROUP, names.group);

            if role == PortRole::Monitor {
                changed |= port.props.insert(prop::PORT_MONITOR, "true");
            }

            if let Some(audio_channel) = names.channel {
                changed |= port.props.insert(prop::AUDIO_CHANNEL, audio_channel);
            }
        }

        if changed {
            stream.node_updated(node_id);
        }

        Ok(())
    }
}

impl Bridge {
    /// Build a sink's monitor ports to `wanted`, answering whether any came or
    /// went. They are output ports on the sink's own node, so a recorder links
    /// to them as it would to any sink's monitor.
    fn sync_monitor_ports(
        &mut self,
        index: usize,
        node_id: ClientNodeId,
        rate: u32,
        wanted: usize,
        stream: &mut Stream,
    ) -> Result<bool> {
        let mut changed = false;

        while let Some(device) = self.device_mut(index)
            && device.monitors.len() > wanted
        {
            let Some(local) = device.monitors.pop() else {
                break;
            };

            changed |= stream
                .node_mut(node_id)?
                .ports
                .remove(Direction::Output, local);
        }

        while self
            .device(index)
            .is_some_and(|device| device.monitors.len() < wanted)
        {
            let port = stream.node_mut(node_id)?.ports.insert(Direction::Output)?;
            port.props
                .insert(prop::FORMAT_DSP, format_dsp(Signal::Audio));
            add_port_params(port, rate, Signal::Audio)?;
            let local = port.id;

            let Some(device) = self.device_mut(index) else {
                break;
            };

            device.monitors.push(local);
            changed = true;
        }

        Ok(changed)
    }

    /// **Copy what plays into a virtual sink onto its monitor ports**, inside
    /// the sink's own cycle so that a recorder linked to them, which runs once
    /// the sink has finished, reads this cycle's block. Each monitor carries
    /// the sum of everything playing into its channel, before the strip's
    /// fader, mute or effects, as a real sink's monitor does.
    ///
    /// The input buffers are only read here: the mix takes them later in the
    /// same cycle and hands them back to their producers, which cannot write
    /// them again before it does.
    pub(super) fn write_monitors(&self, node: &ClientNode, node_id: ClientNodeId) {
        let Some(device) = self
            .devices
            .iter()
            .flatten()
            .find(|device| device.node == Some(node_id))
        else {
            return;
        };

        if device.monitors.is_empty() {
            return;
        }

        let Some(clock) = node.clock() else {
            return;
        };

        let cycle = clock.cycle;
        let duration = usize::try_from(clock.duration).unwrap_or(usize::MAX);
        let mut recycled = false;

        for (&input, &monitor) in device.channels.iter().zip(&device.monitors) {
            let Ok(out) = node.ports.get(Direction::Output, monitor) else {
                continue;
            };

            if out.mixes().next().is_none() {
                continue;
            }

            if !std::mem::replace(&mut recycled, true) {
                node.recycle_buffers();
            }

            let Ok(ob) = out.next_output(cycle) else {
                continue;
            };

            let Some(data) = ob.buffer().datas.first() else {
                continue;
            };

            let Ok(region) = data.uninit_region().cast_array::<MaybeUninit<f32>>() else {
                continue;
            };

            let len = region.len().min(duration);

            // SAFETY: the buffer is this port's free output buffer, which no
            // peer reads until `have_data` below hands it over, and `len` is
            // within the region.
            let block =
                unsafe { std::slice::from_raw_parts_mut(region.as_mut_ptr().cast::<f32>(), len) };
            block.fill(0.0);

            if let Ok(port) = node.ports.get(Direction::Input, input) {
                for mix in port.mixes() {
                    if !mix.is_negotiated() || !mix.have_data(cycle) {
                        continue;
                    }

                    let Ok(ib) = mix.next_input(cycle) else {
                        continue;
                    };

                    let Some(data) = ib.buffer().datas.first() else {
                        continue;
                    };

                    // SAFETY: the producer handed this buffer over for this
                    // cycle and gets it back only through the mix's
                    // `need_data`, which comes after this.
                    let Some(region) = (unsafe { data.valid_region() }) else {
                        continue;
                    };

                    let Ok(region) = region.cast_array::<f32>() else {
                        continue;
                    };

                    // SAFETY: as above, the samples stay put while read.
                    let samples = unsafe { region.as_slice() };

                    for (to, from) in block.iter_mut().zip(samples) {
                        *to += *from;
                    }
                }
            }

            data.write_chunk(ffi::Chunk {
                size: u32::try_from(len.saturating_mul(std::mem::size_of::<f32>()))
                    .unwrap_or(u32::MAX),
                offset: 0,
                stride: std::mem::size_of::<f32>() as i32,
                flags: ChunkFlags::NONE,
            });

            ob.have_data();
        }
    }
}

/// Say what a node's audio is, in the three params a session manager reads
/// before it configures the node: the format it offers, and the DSP port
/// layout it has and may be asked for, with `monitor` where a sink has monitor
/// ports.
pub(super) fn publish_node_format(
    stream: &mut Stream,
    node_id: ClientNodeId,
    direction: Direction,
    monitor: bool,
    rate: u32,
    channels: usize,
) -> Result<()> {
    let node = stream.node_mut(node_id)?;
    let mut pod = pod::array();

    node.params.set(
        id::Param::ENUM_FORMAT,
        [pod.clear_mut()
            .embed_object(id::ObjectType::FORMAT, id::Param::ENUM_FORMAT, |obj| {
                write_audio_format(obj, id::AudioFormat::F32, rate, channels)
            })?],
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
                obj.property(id::ParamPortConfig::MONITOR).write(monitor)?;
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
                obj.property(id::ParamPortConfig::MONITOR).write(monitor)?;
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

/// Emit a node's audio ports afresh, with what they said about themselves,
/// for a session manager that has configured the node and waits to see its
/// ports again. Answers the new ports, in the same order.
fn rebuild_ports(
    stream: &mut Stream,
    node_id: ClientNodeId,
    direction: Direction,
    locals: &[PortId],
    rate: u32,
) -> Result<Vec<PortId>> {
    let node = stream.node_mut(node_id)?;
    let mut rebuilt = Vec::with_capacity(locals.len());

    for &local in locals {
        let carried = match node.ports.get(direction, local) {
            Ok(port) => port
                .props
                .iter()
                .map(|(key, value)| (key.as_str().to_owned(), value.to_owned()))
                .collect::<Vec<_>>(),
            Err(_) => Vec::new(),
        };

        let port = node.ports.insert(direction)?;

        for (key, value) in carried {
            port.props.insert(key, &value);
        }

        add_port_params(port, rate, Signal::Audio)?;
        rebuilt.push(port.id);
    }

    for &local in locals {
        node.ports.remove(direction, local);
    }

    stream.node_updated(node_id);
    Ok(rebuilt)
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
            device_props(
                ApiPortId::new(1),
                direction,
                "mic",
                Kind::Mono,
                &Common::new(None),
            )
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
                &Common::new(None),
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
            &Common::new(None),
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
        let props = |name| {
            device_props(
                ApiPortId::new(9),
                Direction::Output,
                name,
                Kind::Mono,
                &Common::new(None),
            )
        };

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
                &Common::new(None),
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
        let icon = |installed: Option<&str>| {
            device_props(
                ApiPortId::new(1),
                Direction::Output,
                "mic",
                Kind::Mono,
                &Common::new(installed.map(str::to_owned)),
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
            &Common::new(None),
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

    /// **Livemix owns its virtual devices' fader and mute**: WirePlumber must
    /// not save or restore `Props` or link targets across restarts. Because
    /// every node shares `application.id = livemix`, WirePlumber would
    /// otherwise store one `Audio/Source:application.id:livemix` entry for
    /// every output device (and one `Audio/Sink:...` for every input) and
    /// restore one strip's mute and volume onto all of them on restart.
    #[test]
    fn a_device_opts_out_of_session_manager_state_restore() {
        for direction in [Direction::Input, Direction::Output] {
            let props = device_props(
                ApiPortId::new(1),
                direction,
                "main",
                Kind::Stereo,
                &Common::new(None),
            );

            let get = |name: &str| {
                props
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.as_str())
            };

            assert_eq!(get("state.restore-props"), Some("false"));
            assert_eq!(get("state.restore-target"), Some("false"));
        }
    }

    /// **Every livemix node shares one scheduling and one policy group**, so
    /// they run under one driver and WirePlumber sees one filter.
    #[test]
    fn a_device_joins_the_desks_groups() {
        let common = Common::new(None);
        let props = device_props(
            ApiPortId::new(3),
            Direction::Input,
            "call",
            Kind::Mono,
            &common,
        );

        let get = |name: &str| {
            props
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.as_str())
        };

        let group = format!("livemix-{}", std::process::id());
        assert_eq!(get("node.group"), Some(group.as_str()));
        assert_eq!(get("node.link-group"), Some(group.as_str()));
        assert_eq!(get("filter.smart"), None);
        assert_eq!(get("media.role"), None);
        assert_eq!(get("node.driver"), None);
    }

    /// **A sink is waited for and a source waits.** Data enters livemix at a
    /// sink, so it runs every cycle and the mix starts once it has; it leaves
    /// at a source, which runs once the mix has triggered it. Only a source is
    /// ever async, and only when the desk is set to be.
    #[test]
    fn a_device_takes_its_side_of_the_mix() {
        let props = |direction| {
            device_props(
                ApiPortId::new(3),
                direction,
                "monitors",
                Kind::Stereo,
                &Common::new(None),
            )
        };

        let has = |props: &[(&'static str, String)], key: &str| {
            props.iter().any(|(k, v)| *k == key && v == "true")
        };

        let sink = props(Direction::Input);
        assert!(has(&sink, prop::NODE_ALWAYS_PROCESS.as_str()));
        assert!(!has(&sink, prop::NODE_TRIGGER.as_str()));

        let source = props(Direction::Output);
        assert!(has(&source, prop::NODE_TRIGGER.as_str()));
        assert!(!has(&source, prop::NODE_ALWAYS_PROCESS.as_str()));

        assert!(
            !sink
                .iter()
                .any(|(key, _)| *key == prop::NODE_ASYNC.as_str()),
            "an input is never async"
        );
        assert!(!has(&source, prop::NODE_ASYNC.as_str()));

        let mut common = Common::new(None);
        common.async_outputs = true;

        let source = device_props(
            ApiPortId::new(3),
            Direction::Output,
            "monitors",
            Kind::Stereo,
            &common,
        );
        assert!(has(&source, prop::NODE_ASYNC.as_str()));
        assert!(has(&source, prop::NODE_TRIGGER.as_str()));

        let sink = device_props(
            ApiPortId::new(3),
            Direction::Input,
            "monitors",
            Kind::Stereo,
            &common,
        );
        assert!(!has(&sink, prop::NODE_ASYNC.as_str()));
    }
}
