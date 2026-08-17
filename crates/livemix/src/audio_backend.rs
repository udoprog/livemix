use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem::{self, MaybeUninit};
use std::os::fd::AsRawFd;
use std::ptr;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail, ensure};
// `client::PortId` (a pipewire buffer/port index) and the api port identifier
// share the bare `Id` name, so the api one is aliased here.
use api::{
    ChainHost, ChannelMap, ConfigValue, GraphLinkId, Insertion, Kind, PluginId,
    PortId as ApiPortId, TrackId, TrackTarget,
};
use client::events::{
    ObjectKind, RemovePortParamEvent, SetNodeParamEvent, SetPortParamEvent, StreamEvent,
};
use client::memory::Region;
use client::{
    ClientNode, ClientNodeId, Direction, GlobalId, GraphLinkObjectId, Mixes, Port, PortId,
    PortInputBuffer, PortOutputBuffer, Stats, Stream,
};
use pod::{ChoiceType, Id, Type};
use protocol::Connection;
use protocol::ffi;
use protocol::flags::ChunkFlags;
use protocol::object;
use protocol::param;
use protocol::prop;
use protocol::{Properties, id};
use system::{EventFd, Interest, Poll, PollEvent, RecvBuf, Token};

use crate::SharedClient;
use crate::mixer::{
    Acquire, Acquired, Analysis, Balance, BusData, BusId, BusInputMix, BusOutputMix, Clock,
    Deliveries, Delivery, DirectOutMix, Dynamics, Format, PROCESS_ARENA_BYTES, PortChannel,
    PortIndex, Processor, Scratch, Transport, entry,
};
use crate::plugins::{ConfigKey, Inserts};
use std::sync::atomic::AtomicU64;

use crate::shared::{
    AtomicState, AtomicTrack, ClientEvent, Health, RuntimeLink, SharedState, State, Timings,
};

const WANTED_BUFFER_SAMPLES: u32 = 128;
const WANTED_DEFAULT_RATE: u32 = 48000;
/// The largest quantum livemix is prepared to run, matching PipeWire's default
/// `clock.quantum-limit`. Buffer sizes are advertised against this so a
/// negotiated buffer always holds a whole cycle.
const QUANTUM_LIMIT: u32 = crate::MAX_BLOCK_FRAMES as u32;
/// The processing latency livemix adds, in quanta.
///
/// The node is async, so a block read in one cycle is handed to consumers in
/// the next: exactly one quantum, independent of rate or buffer size.
const PROCESS_LATENCY_QUANTUM: f32 = 1.0;

/// The PipeWire-side state of the backend.
///
/// Everything here is about the graph rather than the mix: how livemix ports
/// map onto local node ports, which persistent links are being reconciled, and
/// the per-cycle handover bookkeeping. Kept apart from [`Processor`] so the
/// mixer core stays free of PipeWire entirely, see [`crate::mixer`].
/// The buffers one restatement of the recording tracks reuses.
///
/// A struct rather than four fields on [`Bridge`] because they are one thing:
/// they are filled, handed to the mixer, and emptied, all within
/// [`Bridge::refresh_tracks`], and nothing else ever looks at them.
/// What one track contributes to a pass, read out from under the tracks lock.
///
/// A named tuple rather than seven positional fields, because it is read back
/// apart in `refresh_tracks` and a `.4` there says nothing about which handle it
/// is.
///
/// The tap is an `Option` and the feed is not, which is the two halves of a lane
/// said exactly: a lane may have nothing to record from, and one with nothing to
/// play into is not a track here at all. See `shared::Track::feeds`.
type TrackHandles = (
    TrackId,
    Option<TrackTarget>,
    Insertion,
    ChannelMap,
    (TrackTarget, Insertion),
    Arc<AtomicTrack>,
    Arc<AtomicU64>,
);

#[derive(Default)]
struct TrackScratch {
    /// What was read out from under the tracks lock, so that the handles below
    /// can be asked for without holding it. See `refresh_tracks`.
    read: Vec<TrackHandles>,
    captures: Vec<crate::mixer::WantedCapture>,
    playbacks: Vec<crate::mixer::WantedPlayback>,
    /// Which tracks still exist, so the exchange can forget the rest.
    live: HashSet<TrackId>,
}

struct Bridge {
    to_port: HashMap<ApiPortId, PortMapping>,
    /// Reconciles persistent graph links against the live PipeWire graph.
    graph: GraphLinkReconciler,
    stats: Stats,
    /// Scratch for the DCA handles riding one strip, reused across every strip
    /// this pass reconciles so a reconcile is one allocation rather than one per
    /// strip. Control plane only.
    dcas: Vec<Arc<AtomicState>>,
    /// Scratch for restating the recording tracks, reused for the same reason.
    ///
    /// This pass runs on every reconcile rather than only when a track moved —
    /// a track's rings are sized against the graph rate, which is not known
    /// until the first cycle has run, and against the width of the strip it
    /// taps, which moves without any track event to say so. Running it always
    /// and comparing is the cheaper half of that trade only if it is not
    /// allocating four vectors each time.
    tracks: TrackScratch,
    /// Every port standing in the graph as a node of its own.
    ///
    /// A slab rather than a map: a device's place in it *is* its transport
    /// index (see [`device_slot`]), so an entry is left standing empty when a
    /// device goes rather than shuffling every index after it. Bounded by the
    /// desk like everything else here.
    devices: Vec<Option<Device>>,
    /// Which of those a livemix port is, so an event naming a port can find it
    /// without walking the slab.
    to_device: HashMap<ApiPortId, usize>,
    /// Where each side's ports sit in the mixer's own tables.
    input_slots: Slots,
    output_slots: Slots,
    /// The icon a device names itself by, when livemix has actually installed
    /// one. Resolved once, off this thread; see `device_props`.
    icon: Option<String>,
}

impl Bridge {
    /// The transport index of a local port on the livemix node, refusing one
    /// that has run into the range the devices use.
    ///
    /// See [`DEVICE_BASE`]: this is the check that makes that range a fact
    /// rather than a hope.
    fn main_slot(local: PortId) -> Result<usize> {
        let index = local.index();

        ensure!(
            index < DEVICE_BASE,
            "The livemix node has run out of port indices at {index}: \
             everything from {DEVICE_BASE} stands for a port that is its own node"
        );

        Ok(index)
    }

    /// A device by its place in the slab.
    #[inline]
    fn device(&self, index: usize) -> Option<&Device> {
        self.devices.get(index)?.as_ref()
    }

    /// What the mixer knows one of our own PipeWire ports as.
    ///
    /// **A local port id only means anything against the node that handed it
    /// out**, which is why this is asked with both. A format arriving for a
    /// device's port and resolved as though it were the livemix node's would
    /// set the format of whichever unrelated channel happened to share the
    /// number — a strip that stops being processed because another one
    /// negotiated.
    /// `None` for a device's port this pass has not finished attaching, which is
    /// a channel the mixer has never been told about and has nothing to set.
    fn transport_index(&self, node: ClientNodeId, local: PortId) -> Option<PortIndex> {
        let index = match self.device_for_node(node) {
            // Which *channel* it is, rather than its id: `Ports` recycles, so a
            // port narrowed and widened again gets its ids back in whatever
            // order they were given up, and the scratch is in channel order.
            Some(device) => {
                let channel = self
                    .device(device)?
                    .channels
                    .iter()
                    .position(|&p| p == local)?;

                device_slot(device, channel)
            }
            None => local.index(),
        };

        Some(PortIndex::new(index as u32))
    }

    /// The slots for one side of the graph.
    #[inline]
    fn slots(&mut self, direction: Direction) -> &mut Slots {
        match direction {
            Direction::Input => &mut self.input_slots,
            Direction::Output => &mut self.output_slots,
        }
    }

    /// Which node a port's channels are ports of.
    ///
    /// `None` only for a device whose node has gone, which is a mapping about to
    /// be torn down; every other answer is a node that exists.
    fn host_node(&self, mapping: &PortMapping, main: ClientNodeId) -> Option<ClientNodeId> {
        match mapping.device {
            Some(device) => self.device(device)?.node,
            None => Some(main),
        }
    }

    /// The same, to write into.
    #[inline]
    fn device_mut(&mut self, index: usize) -> Option<&mut Device> {
        self.devices.get_mut(index)?.as_mut()
    }

    /// The device a client node belongs to, if it is one.
    ///
    /// Walked rather than indexed: a process callback arrives a few hundred
    /// times a second and there are as many devices as the user has asked for,
    /// which is a handful. A map would be one more thing to keep in step for a
    /// scan that fits in a cache line.
    fn device_for_node(&self, node: ClientNodeId) -> Option<usize> {
        self.devices
            .iter()
            .position(|d| d.as_ref().is_some_and(|d| d.node == Some(node)))
    }

    /// Take a free place in the slab, or make one.
    fn claim_device(&mut self) -> usize {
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
    ///
    /// **What a node carries that a port cannot is a media class**, which is the
    /// whole reason this exists: a desktop's device list is built from nodes, so
    /// a channel an application picks by name has to be one. The class follows
    /// the direction and reads backwards until it is said out loud — a livemix
    /// *input* is somewhere audio is sent *to*, so it is an `Audio/Sink`, which
    /// is what the desktop offers as an output device.
    fn open_device(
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

        let mut device = Device {
            port,
            direction,
            node: Some(node),
            channels: Vec::new(),
            scratch: Handoff::default(),
            peers: false,
            control: Some(p.control.clone()),
            published: None,
            format: None,
        };

        device.resize(p.kind.channels());

        self.devices[index] = Some(device);
        self.to_device.insert(port, index);
        Ok(index)
    }

    /// Say what a device's audio *is*, which is what a desktop mixer needs
    /// before it will list the node at all.
    ///
    /// **A node with no `EnumFormat` is not a device as far as the desktop is
    /// concerned.** `pipewire-pulse` builds every sink and source it offers from
    /// the graph's nodes, and it refuses one whose sample spec, channel map or
    /// volume it cannot read — `validate_device_info` in `pulse-server.c`, which
    /// logs "source not ready" and moves on. Everything that draws a device list
    /// is a pulse client: `pactl`, `pavucontrol`, Plasma's applet, and the
    /// microphone picker in every application there is. So a device node
    /// published as an `Audio/Source` with a volume and no format was in the
    /// graph, patchable by hand, and absent from every one of them.
    ///
    /// It is a **description rather than a negotiation**. What a link actually
    /// agrees is the *port* format (`add_port_params`: one mono float plane per
    /// port, at the graph rate), which is how anything reaches these ports at
    /// all; this says what those planes add up to, so `F32` is the honest word
    /// for it — the interleaving a reader infers is not a claim about our
    /// buffers, which nothing here hands out.
    ///
    /// Stated only when it moves, since it is `set` and `set` bumps the serial:
    /// a width that changed, a graph clock that moved, or a node just made.
    fn publish_device_format(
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
            return Ok(());
        };

        if device.format == Some((rate, channels)) {
            return Ok(());
        }

        device.format = Some((rate, channels));

        let direction = device.direction;
        let node = stream.node_mut(node_id)?;
        let mut pod = pod::array();

        // What the node carries, said the way a reader outside the graph asks
        // it. See `audio_format` below for why the two formats differ.
        node.params.set(
            id::Param::ENUM_FORMAT,
            [pod.clear_mut().embed_object(
                id::ObjectType::FORMAT,
                id::Param::ENUM_FORMAT,
                |obj| write_audio_format(obj, id::AudioFormat::F32, rate, channels),
            )?],
        )?;

        // **And the shape its ports are already in.** A session manager adapts
        // any node published as a sink or a source before anything is allowed to
        // link to it, and adapting means reading `EnumPortConfig` and writing
        // `PortConfig`. A node that reports neither is one it cannot configure
        // and therefore never offers: the device sat in the graph, patchable by
        // hand, and no application's microphone list had it.
        //
        // `dsp` is the only mode offered because it is the only one true: a
        // strip *is* one mono plane per channel, and a node that claimed it
        // could convert would be claiming a resampler and a channel mixer it has
        // not got. The mode is reported as already in force, so what a manager
        // asks for is what is already the case — see `apply_device_config`,
        // which is the other half of saying so.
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
                        // Planar here and interleaved above, which is the one
                        // place the two readings of the same audio part company:
                        // this describes the *ports*, and a port is one channel's
                        // plane, which is what every link into this node
                        // negotiates (`add_port_params`).
                        |obj| write_audio_format(obj, id::AudioFormat::F32P, rate, channels),
                    )?;
                    Ok(())
                },
            )?],
        )?;

        stream.node_updated(node_id);
        Ok(())
    }

    /// Say where this device's fader is, in the words the desktop's own volume
    /// control reads.
    ///
    /// **A device node stands for exactly one strip, so its volume is that
    /// strip's fader** — which is what makes this expressible at all. The livemix
    /// node stands for the whole desk and has no such answer, so it publishes
    /// none; a slider on it would have to mean one of thirty channels.
    ///
    /// `Props` is writable as well as readable, and that is the point: a
    /// desktop mixer is one more client of the fader, exactly as the tray's
    /// slider is. What crosses is a **gain** rather than a slider position,
    /// which is the opposite of the tray (`api::fader`) and right for the same
    /// reason: `SPA_PROP_channelVolumes` is defined as a linear gain, and every
    /// reader of it draws that on a taper of its own. A position would be
    /// livemix's taper applied twice.
    ///
    /// `volume` is stated beside `channelVolumes` because the two are read by
    /// different consumers and a reader that finds one and not the other reports
    /// silence; `mute` is the strip's own, since a desktop mute and a strip mute
    /// are one question.
    fn publish_device_props(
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

        let channels = device.scratch.channels().max(1);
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
    ///
    /// Once per wakeup rather than on an event, because there is no event: gain
    /// and mute are knob-rate, so they are written into the lock-free cell and
    /// coalesced behind a dirty flag, and nothing wakes the audio thread for
    /// them. What this costs when nothing has moved is one relaxed load and one
    /// comparison per device.
    fn sync_device_props(&mut self, stream: &mut Stream) -> Result<()> {
        for index in 0..self.devices.len() {
            let Some(device) = self.devices.get(index).and_then(Option::as_ref) else {
                continue;
            };

            let Some(control) = &device.control else {
                continue;
            };

            let state = control.load();

            // Only the two a volume is: a solo is not something the desktop has
            // a word for, and restating the node for one would be a message per
            // press of a button nothing out there draws.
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
    ///
    /// The same door the tray's slider goes through, and for the same reason: a
    /// desktop mixer is one more client of the mix rather than a second path
    /// into it, so what it moves is the fader everything else already reads.
    ///
    /// `channelVolumes` wins where both are given, because that is what actually
    /// carries a per-channel setting and what every desktop mixer writes; the
    /// loudest channel is taken, since livemix has one fader per strip and a
    /// balance beside it that this must not silently overwrite.
    fn apply_device_props(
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

        // **And say what was done with it**, which is the half without which the
        // slider does not move. What a client node reports is what it last
        // *announced*: the request itself changes nothing on the server's copy,
        // so a node that applied a volume and said nothing was one every desktop
        // mixer went on drawing at the old value — including the one whose hand
        // was on it, which is a slider that springs back.
        //
        // Read out of the strip rather than echoed, so what is reported is what
        // the fader actually took. This is also what keeps the pass that follows
        // the fader from announcing it a second time.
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
    ///
    /// The scratch goes with it. Anything still holding its transport index is
    /// stale by construction: the only thing that reads one is the mixer, and
    /// the caller has already given the slot up.
    fn drop_device(&mut self, index: usize, stream: &mut Stream) -> Result<()> {
        let Some(device) = self.devices.get_mut(index).and_then(Option::take) else {
            return Ok(());
        };

        self.to_device.remove(&device.port);

        if let Some(node) = device.node {
            stream.destroy_node(node)?;
        }

        Ok(())
    }
}

/// The property that says a node in the graph is one of livemix's, and which
/// port it stands for.
///
/// Not a `prop::` constant, because it is livemix's own name rather than one
/// PipeWire defines: everything in `protocol::prop` is a key somebody else also
/// writes.
const LIVEMIX_PORT: &str = "livemix.port";

/// How many descriptors one wakeup takes at a time.
///
/// A cycle signals every node livemix runs — the mixer and one per port standing
/// as a node of its own — so a batch that is smaller than the desk splits a
/// cycle's wakeups across two of them, and a device on the wrong side of that
/// split is read a block late however carefully the run is ordered. Sized for a
/// desk with room to spare rather than for the one node this used to be; it is
/// an array on the stack of the audio thread, so the whole of what it costs is
/// its own size.
const POLL_EVENTS: usize = 16;

/// How many times a wakeup will sweep for more before giving up and processing
/// what it has. See `AudioBackend::run`.
const POLL_SWEEPS: usize = 4;

/// The scheduling group every node of livemix's own is in.
///
/// **This is what makes the scratch handoff a question of latency rather than of
/// drift**, and it is the half of the arrangement that is easiest to miss. A
/// driver group is otherwise formed by *links*, and a device is deliberately not
/// linked to the mixer — so left alone it elects a driver of its own, most
/// likely the dummy one on the system clock, while the mixer runs on whatever
/// drives the graph it is patched into.
///
/// Two clocks at nominally the same rate are still two clocks. The scratch would
/// be written once per one cycle and read once per the other, and the slip
/// between them shows up as a block occasionally written twice before it is
/// read, or read twice before it is written: periodic clicks, which is a far
/// worse failure than the fixed block of delay the ordering costs.
///
/// `node.group` asks for exactly one thing — schedule these together — without a
/// link between them, and one node in a group of its own is what livemix already
/// was, so this changes nothing until a device exists.
const LIVEMIX_GROUP: &str = "livemix";

/// Everything a device's node says about itself.
///
/// **One list, used to make the node and to restate it.** A port is renamed and
/// re-widened from the same window the switch is on, and a device whose
/// properties were only ever set at creation would go on offering the desktop
/// the name the channel used to have — which is worse than never having been
/// named, since it is a device list saying something that was true once.
/// One layout of audio, written into whichever object asked for it.
///
/// Shared by the node's `EnumFormat` and the format inside its `PortConfig`,
/// which differ only in the one thing a caller passes: what the samples are laid
/// out as. Written once because everything else about them — the rate, the
/// width, and where each channel sits — is the same fact said to two readers,
/// and two copies of it is how a device comes to describe itself as mono in one
/// breath and stereo in the next.
fn write_audio_format<W, P>(
    obj: &mut pod::builder::ObjectBuilder<W, P>,
    format: id::AudioFormat,
    rate: u32,
    channels: usize,
) -> Result<(), pod::Error>
where
    W: pod::Writer,
    P: pod::BuildPod,
{
    obj.property(id::Format::MEDIA_TYPE)
        .write(id::MediaType::AUDIO)?;
    obj.property(id::Format::MEDIA_SUB_TYPE)
        .write(id::MediaSubType::RAW)?;
    obj.property(id::Format::AUDIO_FORMAT).write(format)?;
    obj.property(id::Format::AUDIO_RATE).write(rate as i32)?;
    obj.property(id::Format::AUDIO_CHANNELS)
        .write(channels as i32)?;

    // A map holding a channel nobody can name is refused whole
    // (`channel_map_valid` in pipewire-pulse), which takes the device off every
    // list rather than merely mislabelling a channel — so a layout livemix has
    // no word for is described as the mono it behaves like.
    obj.property(id::Format::AUDIO_POSITION)
        .write_array(Type::ID, |array| {
            for channel in 0..channels {
                array.write(Id(match (channels, channel) {
                    (1, _) => id::AudioChannel::MONO,
                    (_, 0) => id::AudioChannel::FL,
                    (_, 1) => id::AudioChannel::FR,
                    _ => id::AudioChannel::NA,
                }))?;
            }

            Ok(())
        })?;

    Ok(())
}

/// The identifier a device is known by in the graph: `livemix.<port name>`.
///
/// **Both halves earn their place.** The prefix is what tells a patchbay row, a
/// `pactl` listing and a stored default apart from whatever else on the machine
/// happens to be called *microphone*; the port's own name is what the hand that
/// made it recognises. A name is not a description, so it is folded to the
/// alphanumerics and the hyphens every other device on the system spells itself
/// with (`alsa_input.usb-…`) rather than carrying the spaces and punctuation a
/// strip may be called by.
///
/// A channel nobody has named, or one named entirely in punctuation, falls back
/// to its identifier: a device that ends up called `livemix.` is one nothing can
/// be aimed at, and two of them are the same device twice.
fn device_node_name(port: ApiPortId, port_name: &str) -> String {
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

fn device_props(
    port: ApiPortId,
    direction: Direction,
    port_name: &str,
    kind: Kind,
    icon: Option<&str>,
) -> Vec<(&'static str, String)> {
    // A channel nobody has named still has to be findable in a device list, and
    // an empty name there is a row with nothing in it.
    let name = if port_name.is_empty() {
        format!("livemix-{port}")
    } else {
        port_name.to_owned()
    };

    let mut props = vec![
        (prop::NODE_NAME.as_str(), device_node_name(port, port_name)),
        // **What a device list actually shows, and it says whose it is.** The
        // strip's own name comes first because that is what the hand that made
        // it is looking for; the mixer's name follows, because a row called
        // *to discord* among a machine's sound cards says nothing about where it
        // came from or what turns it off.
        (prop::NODE_DESCRIPTION.as_str(), format!("{name} (livemix)")),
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
        // Nothing here is a sound card, and a session manager told so will not
        // go looking for one to restore a volume from.
        (prop::NODE_VIRTUAL.as_str(), "true".to_owned()),
        // On the mixer's clock rather than a driver of its own, which is what
        // makes the scratch a handoff between two cycles of the same graph
        // instead of between two graphs. See `LIVEMIX_GROUP`.
        (prop::NODE_GROUP.as_str(), LIVEMIX_GROUP.to_owned()),
        // **Scheduled the way the mixer is, because the two hand blocks to each
        // other.** `node.async` sets `PW_NODE_ACTIVATION_FLAG_ASYNC`, and the
        // driver leaves such a node out of the `pending` count it waits on
        // (`impl-node.c`). The mixer's node has carried it from the start, so a
        // device without it was the one half of the pair the driver held to a
        // per-cycle deadline while the other floated — two nodes meeting in
        // `Device::scratch` with no fixed phase between them. That is a block
        // carried away before the mixer had filled it, or the same block carried
        // twice, which is what the crackle on a device output was.
        //
        // Both async, both triggered every cycle and neither waited for, their
        // wakeups arrive together and the order `run_stream` puts them in is the
        // whole of what decides which runs first.
        (prop::NODE_ASYNC.as_str(), "true".to_owned()),
        // What says the node is livemix's, beyond a name a user chose and could
        // choose again elsewhere. The port identifier rather than a bare flag,
        // so a node in the graph can be traced back to the strip it stands for.
        (LIVEMIX_PORT, port.to_string()),
    ];

    // **Named only when it is actually installed**, which is the rule
    // `Autostart::with_icon` follows and for the same reason: an icon *name* is
    // a theme lookup, and a desktop handed one it cannot resolve draws the
    // broken-image placeholder rather than falling back to the generic device
    // icon it would have drawn for a device that named none. See
    // `install::installed_icon`, which is asked once at startup — this runs on
    // the audio thread, where a question for the file system does not belong.
    if let Some(icon) = icon {
        props.push((prop::DEVICE_ICON_NAME.as_str(), icon.to_owned()));
    }

    props
}

/// The local PipeWire ports backing one livemix port.
#[derive(Clone)]
struct PortMapping {
    /// The direction of the livemix port.
    direction: Direction,
    /// The local port of each channel, in channel order.
    channels: Vec<PortId>,
    /// Which device this port's channels are on, if it stands as a node of its
    /// own. `None` is the ordinary case — its channels are ports on the one
    /// livemix node. See [`Device`].
    device: Option<usize>,
    /// Where this port's data model and routing live, which is what everything
    /// downstream of [`ChannelIndex`] is keyed on.
    ///
    /// **Allocated here rather than being the first channel's local port id**,
    /// which is what it used to be. A local id belongs to the node that handed
    /// it out, so two nodes hand out the same one — and this has to be dense and
    /// small whatever node a port is on, because `Processor::inputs` is a `Vec`
    /// indexed by it *and walked every cycle*. The transport index below is what
    /// carries the disjointness instead; it is only ever looked up.
    ///
    /// Its being the port's own also means it survives a port moving between the
    /// two, so the routes into and out of a channel are still there when it is
    /// made a device and when it is folded back.
    slot: usize,
}

impl PortMapping {
    /// The transport index of one of this port's channels: what
    /// [`Transport`] hands the mixer and what [`ChannelIndex`] resolves.
    #[inline]
    fn index(&self, channel: usize) -> Option<PortIndex> {
        let index = match self.device {
            Some(device) => device_slot(device, channel),
            None => self.channels.get(channel)?.index(),
        };

        Some(PortIndex::new(index as u32))
    }
}

/// A dense run of slots, per direction.
///
/// Reused as soon as they are given back, so `Processor::inputs` stays as short
/// as the desk is wide — it is walked once per cycle, and a hole in it is a port
/// that is looked at and skipped for as long as livemix runs.
#[derive(Default)]
struct Slots {
    next: usize,
    free: Vec<usize>,
}

impl Slots {
    fn alloc(&mut self) -> usize {
        match self.free.pop() {
            Some(slot) => slot,
            None => {
                let slot = self.next;
                self.next += 1;
                slot
            }
        }
    }

    fn release(&mut self, slot: usize) {
        self.free.push(slot);
    }
}

/// The first transport index a port standing as its own node uses.
///
/// **A node numbers its own ports from zero, per direction.** So a device's
/// first channel and the livemix node's first port are both local port `0`, and
/// a transport index that was simply the local id would have the two at one
/// slot. They are given a disjoint range above anything the livemix node will
/// hand out rather than a numbering of their own, so that everything downstream
/// — [`ChannelIndex`], the routing matrices, `Processor::inputs` — goes on being
/// keyed by one dense index and needs to know nothing about where a port lives.
///
/// The gap costs a [`ChannelIndex`] its length in `Option<(usize, usize)>` and
/// nothing else — 64 KB of control-plane memory, grown once, against a lookup
/// that is the same index it always was. It is emphatically **not** what the
/// mixer's own tables are keyed on: those are indexed by `PortMapping::slot`,
/// which is dense, because they are walked every cycle.
///
/// **It is enforced rather than assumed.** [`Bridge::main_slot`] refuses a local
/// id that has reached it, so a livemix node that grew past this fails a
/// reconcile instead of quietly aliasing a device. Reaching it means four
/// thousand ports on one side of one node, which is two thousand stereo channels.
const DEVICE_BASE: usize = 4096;

/// How many indices one device reserves.
///
/// A stride rather than a dense run, so that a channel's index and the device it
/// belongs to convert both ways by arithmetic. A port is mono or stereo, so this
/// is the whole of what one can want.
const DEVICE_STRIDE: usize = api::MAX_CHANNELS;

/// The transport index of one channel of a device.
#[inline]
const fn device_slot(device: usize, channel: usize) -> usize {
    DEVICE_BASE + device * DEVICE_STRIDE + channel
}

/// Which device an index belongs to, and which of its channels, or `None` for an
/// index that names a port on the livemix node.
#[inline]
const fn device_of(index: usize) -> Option<(usize, usize)> {
    if index < DEVICE_BASE {
        return None;
    }

    let offset = index - DEVICE_BASE;
    Some((offset / DEVICE_STRIDE, offset % DEVICE_STRIDE))
}

/// How many blocks the handoff between a device's cycle and the mixer's holds.
///
/// **Two, because two is the most either side can be holding.** They run once
/// each per graph cycle, so what a ring has to absorb here is not a burst but
/// the two of them being a cycle out of phase: the producer running twice before
/// the consumer has run once, and never a third time. One slot cannot absorb
/// even that — the second write has nowhere to go, and a block that is dropped
/// or written over is a click in the middle of a stream. Neither side is ever
/// asked to wait, so this is the whole of what keeps the audio intact.
const HANDOFF_DEPTH: usize = 2;

/// The handoff between one device's cycle and the mixer's: whole blocks, in
/// order, held until the far side takes them.
///
/// **A ring rather than a buffer, and a ring is not an optimisation here.** The
/// two nodes are not linked to each other, so the graph gives them no order and
/// neither waits for the other; what that costs is that either can run twice
/// between two runs of the far side when their wakeups slip a cycle apart. With
/// one block of scratch the second of those writes has to overwrite the first or
/// be thrown away, and the same fault on the reading side hands the same block
/// out twice. A repeated or missing block is exactly the crackle a device output
/// had. With [`HANDOFF_DEPTH`] the slip is simply absorbed and what crosses is
/// every block, once, in order.
///
/// Both ends are on livemix's own audio thread — one poll loop, one token per
/// node — so there is one writer, one reader, and nothing to synchronise: plain
/// indices, no atomics. Every block is provisioned on the control plane
/// (`Device::resize`), so a cycle only ever writes into capacity it already has.
///
/// A cycle *claims* a slot rather than writing into one directly, because a
/// block is a whole strip's width: the channels are written one at a time and
/// they all belong to the same block. `begin_write`/`begin_read` take the slot,
/// the channels are filled in against it, and `commit` moves the ring on once
/// the cycle is done with it.
#[derive(Default)]
struct Handoff {
    /// [`HANDOFF_DEPTH`] blocks per channel, slot-major: `slot * channels +
    /// channel`.
    blocks: Vec<Vec<f32>>,
    /// How many frames of each slot the writer filled, which is what says how
    /// much of a block is this cycle's.
    frames: [usize; HANDOFF_DEPTH],
    channels: usize,
    /// The oldest slot written and not yet read.
    read: usize,
    /// The next slot to write.
    write: usize,
    /// How many slots are written and not yet read.
    held: usize,
    /// The slot the writing cycle has claimed, until it commits.
    writing: Option<usize>,
    /// Whether anything was actually written into the claimed slot.
    ///
    /// A cycle claims a block for every device before it runs, and then writes
    /// only the ones the mix actually reached. Committing one nothing wrote
    /// would hand the far side whatever was in that slot last time round, which
    /// is a repeated block — the very fault the ring is here to end.
    wrote: bool,
    /// The slot the reading cycle has claimed, until it commits.
    reading: Option<usize>,
}

impl Handoff {
    /// Provision `channels` channels of [`HANDOFF_DEPTH`] blocks, each able to
    /// hold the longest cycle the graph can ask for.
    ///
    /// Narrowing throws the ring away rather than trying to keep what is in it:
    /// a strip that has just changed width has no blocks worth carrying across,
    /// and a half-kept ring is one whose slots disagree about how wide they are.
    fn resize(&mut self, channels: usize) {
        if channels != self.channels {
            self.blocks.clear();
            self.channels = channels;
            self.read = 0;
            self.write = 0;
            self.held = 0;
            self.writing = None;
            self.reading = None;
            self.frames = [0; HANDOFF_DEPTH];
        }

        let wanted = channels.saturating_mul(HANDOFF_DEPTH);

        while self.blocks.len() > wanted {
            self.blocks.pop();
        }

        while self.blocks.len() < wanted {
            self.blocks.push(vec![0.0; crate::MAX_BLOCK_FRAMES]);
        }

        for block in &mut self.blocks {
            if block.len() < crate::MAX_BLOCK_FRAMES {
                block.resize(crate::MAX_BLOCK_FRAMES, 0.0);
            }
        }
    }

    #[inline]
    fn channels(&self) -> usize {
        self.channels
    }

    /// How long a block this holds, which is the same for every slot.
    #[inline]
    fn capacity(&self) -> usize {
        self.blocks.first().map_or(0, Vec::len)
    }

    /// Claim a slot to write this cycle's block into, answering whether the ring
    /// had room for it.
    ///
    /// A ring with no room drops its **oldest** block to make one. That block is
    /// the one that has been waiting longest, so dropping it is the choice that
    /// keeps the delay from growing; keeping it and refusing the new one would
    /// trade a click for a click and a cycle of latency on top. It cannot happen
    /// while the two sides run once each per cycle, which is why it is reported
    /// rather than merely handled.
    fn begin_write(&mut self) -> bool {
        if self.channels == 0 {
            return true;
        }

        let room = self.held < HANDOFF_DEPTH;

        if !room {
            self.read = (self.read + 1) % HANDOFF_DEPTH;
            self.held -= 1;
        }

        self.wrote = false;
        self.writing = Some(self.write);
        room
    }

    /// Claim the oldest block to read this cycle, answering whether there was
    /// one. Nothing to read is a cycle the far side has not produced for, and
    /// the caller carries silence.
    fn begin_read(&mut self) -> bool {
        if self.held == 0 {
            self.reading = None;
            return false;
        }

        self.reading = Some(self.read);
        true
    }

    /// One channel of the claimed block, to write into.
    #[inline]
    fn write_block(&mut self, channel: usize) -> Option<&mut [f32]> {
        let slot = self.writing?;
        let block = self.blocks.get_mut(slot * self.channels + channel)?;
        self.wrote = true;
        Some(block)
    }

    /// One channel of the claimed block, and how much of it is this cycle's.
    /// Empty where no block was claimed, which is a cycle that carries silence.
    #[inline]
    fn read_block(&self, channel: usize) -> &[f32] {
        let Some(slot) = self.reading else {
            return &[];
        };

        let Some(block) = self.blocks.get(slot * self.channels + channel) else {
            return &[];
        };

        &block[..self.frames[slot].min(block.len())]
    }

    /// Say how much of the claimed block this cycle filled. Stated once for the
    /// block rather than per channel: the channels of one block are one width.
    #[inline]
    fn set_frames(&mut self, frames: usize) {
        if let Some(slot) = self.writing {
            self.frames[slot] = frames;
        }
    }

    /// Move the ring on past whatever this cycle claimed.
    ///
    /// Both sides in one call, and each is a no-op for the side that claimed
    /// nothing: a device's own cycle only ever claims one of them and the
    /// mixer's the other, so neither has to know which it was.
    fn commit(&mut self) {
        // A slot nothing wrote into is given back rather than handed on; see
        // `wrote`.
        if self.writing.take().is_some() && self.wrote {
            self.write = (self.write + 1) % HANDOFF_DEPTH;
            self.held += 1;
        }

        if self.reading.take().is_some() {
            self.read = (self.read + 1) % HANDOFF_DEPTH;
            self.held -= 1;
        }
    }
}

/// One livemix port standing in the graph as a node of its own.
///
/// The audio crosses between the two nodes through [`Handoff`]; see it for why
/// the crossing is a ring and what the two nodes having no order between them
/// costs.
struct Device {
    /// The livemix port this stands for.
    port: ApiPortId,
    /// Which side of the graph it is, which is also which media class it
    /// published: a livemix *input* is something the desktop sends to, so it is
    /// an `Audio/Sink`, and an output is an `Audio/Source`.
    direction: Direction,
    /// The client node, once the server has answered. `None` between asking for
    /// one and being handed it.
    node: Option<ClientNodeId>,
    /// The local ports on that node, in channel order.
    channels: Vec<PortId>,
    /// The blocks in flight between this device's cycle and the mixer's.
    scratch: Handoff,
    /// Whether anything is linked to this node, left here by its own callback
    /// because that is the only side that can see. See `Transport::has_peers`,
    /// which is what it is for.
    peers: bool,
    /// The strip's own lock-free control cell, which is what the node's volume
    /// *is*.
    ///
    /// Held rather than looked up, so following a fader is a relaxed load per
    /// wakeup instead of the `ports` mutex; the same cell and the same reason
    /// the mixer holds one. `None` between asking for the node and the pass that
    /// attaches the port to it.
    control: Option<Arc<AtomicState>>,
    /// The gain and mute this node last told the graph about.
    ///
    /// **What is published is compared against, not what is read.** A desktop
    /// mixer is a client of the fader like any other, so the node has to restate
    /// itself whenever the fader moves — and a fader moves at knob rate, which
    /// queues no event at all (it writes the cell above and sets a dirty flag),
    /// so there is nothing to be woken by and the only way to notice is to look.
    /// Looking is two loads; *saying* so is a message, and this is what keeps
    /// one from being sent per cycle.
    published: Option<State>,
    /// The rate and width this node last described itself as carrying, so that
    /// the description is restated when one of them moves and not otherwise.
    /// See `Bridge::publish_device_format`.
    format: Option<(u32, usize)>,
}

impl Device {
    /// Provision the handoff for `channels` channels.
    ///
    /// On the control plane, like every other buffer the audio thread touches:
    /// the scratch keeps its capacity so a cycle only ever resizes within it.
    #[inline]
    fn resize(&mut self, channels: usize) {
        self.scratch.resize(channels);
    }
}

/// The name a negotiated sample format is reported under, or `None` for one
/// livemix would not have accepted anyway.
///
/// Named rather than formatted so the value can be published without
/// allocating. Only the two the mixer accepts are spelled out; see
/// [`audio_format`].
fn format_name(format: id::AudioFormat) -> Option<&'static str> {
    match format {
        id::AudioFormat::F32P => Some("F32P"),
        id::AudioFormat::F32 => Some("F32"),
        _ => None,
    }
}

/// Publish what the daemon says about the graph clock, and whether it can be
/// told otherwise.
///
/// Logged as well as published: what the graph is running is the first thing
/// wanted when latency is in question, and it should not take a browser to see
/// it. Only called when something actually changed, so this stays a handful of
/// lines per session.
fn publish_graph_clock(client: &SharedClient, stream: &Stream) {
    let settings = *stream.graph_settings();
    let writable = stream.can_force_graph_quantum();

    tracing::debug!(?settings, writable, "Graph clock settings");

    client.shared().update_graph_clock(|clock| {
        clock.settings = settings;
        clock.writable = writable;
    });
}

/// Bring the graph to the quantum livemix wants, if it is set to insist on it.
///
/// Wanting no particular quantum is an opinion too: what it asks for is a graph
/// that is not forced at all, so enforcing it releases a force somebody else
/// has put on rather than leaving it standing.
///
/// The comparison is against what the daemon holds rather than against what was
/// written last, because the case worth handling is precisely the one where
/// something else has changed it since.
fn enforce_quantum(client: &SharedClient, stream: &mut Stream) -> Result<()> {
    let config = client.shared().graph_config();

    if !config.enforce {
        return Ok(());
    }

    if stream.graph_settings().forced_quantum() == config.quantum {
        return Ok(());
    }

    if !stream.force_graph_quantum(config.quantum)? {
        // Nothing to write to yet. The settings object arrives shortly after
        // connecting and brings its own event, which comes back through here.
        tracing::debug!(
            wanted = ?config.quantum,
            "Graph settings not available to enforce a quantum"
        );
    }

    Ok(())
}

/// Narrow a negotiated PipeWire format down to what the mixer needs, or `None`
/// if it is not something we can process.
///
/// The mixer only ever sees formats that got past here, which is what lets its
/// per-cycle check be a single rate comparison.
fn audio_format(f: &object::AudioFormat) -> Option<Format> {
    if f.channels != 1
        || !matches!(f.format, id::AudioFormat::F32P | id::AudioFormat::F32)
        || f.rate == 0
    {
        return None;
    }

    Some(Format { rate: f.rate })
}

/// The mixer as the audio thread runs it.
///
/// Blocking throughout, and it owns its thread for as long as livemix is up: a
/// cycle has a deadline, so the loop below waits in `poll` and is woken by the
/// graph rather than sharing a thread with anything that could be mid-await when
/// a block arrives. See `Application::run`, which is what gives it that thread
/// and what asks for it to be scheduled accordingly.
pub struct AudioBackend<'a> {
    inner: Processor,
    bridge: Bridge,
    shutdown_token: Token,
    notify_token: Token,
    shutdown: &'a EventFd,
    notify: &'a EventFd,
    client: &'a SharedClient,
    current_node: Option<ClientNodeId>,
    events: [PollEvent; POLL_EVENTS],
    recv: RecvBuf,
    stream: Stream,
    poll: Poll,
    n: usize,
}

// SAFETY: Sending the audio backend across threads is not an issue.
unsafe impl Send for AudioBackend<'_> {}

impl<'a> AudioBackend<'a> {
    /// Construct a new audio backend.
    /// The `icon` is the theme name a device publishes, or `None` where livemix
    /// has not installed one. Resolved by the caller because the answer is a
    /// question for the file system and this is the thread that must not ask
    /// one; see `device_props`.
    pub(crate) fn new(
        shutdown: &'a EventFd,
        notify: &'a EventFd,
        client: &'a SharedClient,
        icon: Option<String>,
    ) -> Result<Self> {
        let poll = Poll::new()?;

        let c = Connection::open()?;
        c.set_nonblocking(true)?;

        let mut properties = Properties::new();
        properties.insert(prop::APPLICATION_NAME, "livemix");

        let mut stream = Stream::new(c, properties)?;

        let shutdown_token = stream.token()?;
        poll.add(shutdown.as_raw_fd(), shutdown_token, Interest::READ)?;

        let notify_token = stream.token()?;
        poll.add(notify.as_raw_fd(), notify_token, Interest::READ)?;

        let events = [PollEvent::EMPTY; POLL_EVENTS];
        let recv = RecvBuf::new();

        Ok(AudioBackend {
            bridge: Bridge {
                to_port: HashMap::new(),
                graph: GraphLinkReconciler::default(),
                // Counts only: livemix reports health through its own window
                // counters and never calls `Stats::report`, so identifying each
                // peer would hash on the audio thread for nobody to read.
                stats: Stats::counters_only(),
                dcas: Vec::new(),
                tracks: TrackScratch::default(),
                devices: Vec::new(),
                to_device: HashMap::new(),
                input_slots: Slots::default(),
                output_slots: Slots::default(),
                icon,
            },
            inner: Processor::new(),
            shutdown_token,
            notify_token,
            shutdown,
            notify,
            client,
            current_node: None,
            events,
            recv,
            stream,
            poll,
            n: 0,
        })
    }

    /// Run the audio backend, returning when it is asked to shut down.
    pub(crate) fn run(&mut self) -> Result<()> {
        // Provision the arena before PipeWire can invoke the process callback,
        // so its normal cycle-local handle list never grows the system heap.
        let mut alloc = bumpalo::Bump::with_capacity(PROCESS_ARENA_BYTES);

        loop {
            self.run_stream(&mut alloc)?;

            // Say where every device's fader is, if it has moved. Here rather
            // than on an event because there is no event to hang it on: gain and
            // mute are knob-rate, so the surface writes the lock-free cell and
            // coalesces behind a dirty flag, and nothing wakes this thread for
            // them. See `Bridge::sync_device_props`, which is two loads per
            // device when nothing has moved.
            self.bridge.sync_device_props(&mut self.stream)?;

            self.n = self.poll.poll(&mut self.events, -1)?;

            if self.stream_drive()? {
                return Ok(());
            }

            // **Notice everything a cycle has already signalled before any of it
            // is processed**, so the run of nodes handed to `run_stream` is the
            // whole of what is ready rather than however much of it fitted in
            // one `epoll_wait`. The order within that run is then ours to pick,
            // which is what puts an input device ahead of the mixer; a device
            // whose wakeup arrived in the *next* batch would have missed the
            // reordering entirely and been read a block late.
            //
            // **Sweeping is not waiting, and the difference is the whole of why
            // this is safe.** Each pass takes what is readable *now* and returns
            // at once when there is nothing, so the thread never blocks on a
            // node that has not been signalled. It must not: an input device is
            // signalled when the application feeding it has produced, and an
            // application that is late is exactly the case livemix's own node is
            // asynchronous in order to survive. Waiting for one would trade a
            // block of delay on a single channel for the mixer missing its own
            // deadline — every channel, and an xrun rather than a lag.
            //
            // Bounded because it is on the audio thread. `handle_read` drains
            // the eventfd it was woken for, so a sweep converges on its own;
            // the bound is there so that a descriptor which somehow stayed
            // readable would cost a few syscalls rather than the cycle.
            //
            // The interests each pass changed are applied before the next one,
            // which is what makes that convergence true of the connection as
            // well: its write interest is level-triggered and is dropped by the
            // very flush that emptied the buffer, so a sweep that polled before
            // applying it would be told the socket is writable for as long as
            // the bound allowed.
            for _ in 0..POLL_SWEEPS {
                self.stream.sync_interest(&self.poll)?;
                self.n = self.poll.poll(&mut self.events, 0)?;

                if self.n == 0 {
                    break;
                }

                if self.stream_drive()? {
                    return Ok(());
                }
            }
        }
    }

    /// Take one node's cycle, whether it is the one this wakeup was delivered
    /// for or merely one that is ready beside it.
    ///
    /// The node that woke us has already been taken out of the ready set by the
    /// event that carried it, so asking the set for it would answer no and its
    /// cycle would go unrun. Held here instead and claimed as its turn comes,
    /// which is what lets the three passes below be written as one order rather
    /// than as an order with a hole in it wherever the woken node happens to sit.
    #[inline]
    fn claim(&mut self, node: ClientNodeId, signalled: &mut Option<ClientNodeId>) -> bool {
        if *signalled == Some(node) {
            *signalled = None;
            return true;
        }

        self.stream.take_process(node)
    }

    /// Every device facing one way that has a cycle waiting, run in slab order.
    ///
    /// Slab order within a direction and not between them: two inputs do not
    /// feed each other, so the only order that means anything is the one the
    /// caller puts these passes in.
    fn process_devices(
        &mut self,
        direction: Direction,
        signalled: &mut Option<ClientNodeId>,
    ) -> Result<()> {
        for index in 0..self.bridge.devices.len() {
            let Some(device) = self.bridge.device(index) else {
                continue;
            };

            if device.direction != direction {
                continue;
            }

            let Some(id) = device.node else {
                continue;
            };

            if self.claim(id, signalled) {
                self.process_device(id)?;
            }
        }

        Ok(())
    }

    /// One cycle of the mixer itself: the whole of `read_inputs` through
    /// `write_outputs`, and what it reports about how long that took.
    fn process_main(&mut self, node: ClientNodeId, alloc: &mut bumpalo::Bump) -> Result<()> {
        let node = self.stream.node(node)?;
        alloc.reset();

        let mut transport = PipeWire::new(
            node,
            &mut self.bridge.stats,
            &mut self.bridge.devices,
            alloc,
            &mut self.inner.window,
        );

        let processed = self.inner.process(alloc, &mut transport);

        // Dropped before the commit below rather than at the end of the scope:
        // the transport is what holds the devices for the length of the cycle.
        drop(transport);
        processed.context("Processing node")?;

        // The blocks this cycle claimed are let go of together, once the whole
        // mix has been written: a device the mix never reached still had one
        // taken for it, and a claim left standing is a ring that never moves.
        for device in self.bridge.devices.iter_mut().flatten() {
            device.scratch.commit();
        }

        // Publish the negotiated sample rate so the web layer can label spectrum
        // frequencies, and the quantum beside it so it can report the latency the
        // graph is actually running at. Cheap relaxed stores per cycle.
        self.client.shared().set_graph_rate(self.inner.graph_rate);
        self.client
            .shared()
            .set_graph_quantum(self.inner.duration as u32);

        if self.inner.publish_timings && !self.inner.timings.is_empty() {
            self.inner.publish_timings = false;
            let timings = &self.inner.timings;
            let mut update = Timings {
                sum: 0,
                sum_squares: 0,
                count: timings.len() as u64,
                min: u64::MAX,
                max: u64::MIN,
                health: self.inner.health,
            };

            for &s in timings {
                update.sum = update.sum.saturating_add(s);
                // Squared in the same pass, which is what lets a deviation be
                // worked out without keeping the window around to walk a second
                // time. A cycle is bounded by the graph's own period, so the
                // square of one is far inside `u64` and a window of them is too;
                // the saturation is there for the same reason `sum`'s is, which
                // is that a pathological reading must not panic the audio thread.
                update.sum_squares = update.sum_squares.saturating_add(s.saturating_mul(s));
                update.min = update.min.min(s);
                update.max = update.max.max(s);
            }

            self.client.shared().update_timings(update);
        }

        // Meter levels are computed inline in `process` and published to
        // per-target atomics; nothing is shipped from here.
        Ok(())
    }

    /// One cycle of a port standing as a node of its own.
    ///
    /// **This is the whole of what a device does**: one pass copying a block
    /// between its own buffers and the scratch the mixer meets it in. No fader,
    /// no meter, no chain — everything a strip *is* happens on the mixer's own
    /// cycle, where it always did, against exactly the same slot.
    ///
    /// Which way the copy goes is the direction, and it reads backwards until it
    /// is said out loud: a livemix **input** is an `Audio/Sink`, so its node has
    /// input ports and this fills the scratch from them; an **output** is an
    /// `Audio/Source`, and this empties the scratch into its output ports.
    ///
    /// A device that has nothing linked to it still runs, and still clears its
    /// scratch on the input side — a block left standing would be repeated for
    /// as long as nothing was connected, which is the last thing anybody said
    /// looping quietly under the mix.
    fn process_device(&mut self, node_id: ClientNodeId) -> Result<()> {
        let Some(index) = self.bridge.device_for_node(node_id) else {
            // A node whose device has gone. Its own removal is on the way.
            return Ok(());
        };

        let node = self.stream.node(node_id)?;

        if !node.start_process(&mut self.bridge.stats)? {
            return Ok(());
        }

        let cycle = node.clock().map_or(0, |clock| clock.cycle);
        let duration = node.clock().map_or(0, |clock| clock.duration as usize);

        let Some(device) = self.bridge.devices[index].as_mut() else {
            return Ok(());
        };

        // What the ring had to say about this cycle, reported once it has been
        // let go of below.
        let mut dropped = false;
        let mut starved = false;

        match device.direction {
            Direction::Input => {
                let mut peers = false;

                // A block of its own to fill, kept until the mixer takes it.
                // Refused only where the mixer has not run for two cycles, which
                // is the far side being too slow rather than anything this one
                // can do about it; the oldest block goes and this one lands.
                if !device.scratch.begin_write() {
                    dropped = true;
                }

                let frames = duration.min(device.scratch.capacity());
                device.scratch.set_frames(frames);

                for (channel, &local) in device.channels.iter().enumerate() {
                    let Some(block) = device.scratch.write_block(channel) else {
                        continue;
                    };

                    block[..frames].fill(0.0);

                    let Ok(port) = node.ports.get(Direction::Input, local) else {
                        continue;
                    };

                    // Summed rather than taken, for the reason the mixer sums an
                    // input port: a sink is something several applications may
                    // be playing to at once, and each is a mix of its own.
                    for mix in port.mixes() {
                        peers = true;

                        if !mix.have_data(cycle) {
                            continue;
                        }

                        let Ok(ib) = mix.next_input(cycle) else {
                            continue;
                        };

                        if let Some(data) = ib.buffer().datas.first()
                            // SAFETY: An input buffer the producer has handed
                            // over, so its region is initialized.
                            && let Some(region) = (unsafe { data.valid_region() })
                            && let Ok(region) = region.cast_array::<f32>()
                        {
                            let samples = region.as_slice();
                            let len = frames.min(samples.len());

                            for (out, &s) in block[..len].iter_mut().zip(&samples[..len]) {
                                *out += s;
                            }
                        }

                        // SAFETY: The block above has been summed and nothing
                        // holds a borrow of it any more.
                        unsafe {
                            ib.need_data();
                        }
                    }
                }

                device.peers = peers;
            }
            Direction::Output => {
                let mut peers = false;

                // The oldest block the mixer has left, if it has left one. A
                // cycle that finds none is one this node was woken for ahead of
                // the mixer twice over, and it carries silence rather than
                // handing the same block out again.
                if !device.scratch.begin_read() {
                    starved = true;
                }

                for (channel, &local) in device.channels.iter().enumerate() {
                    let Ok(port) = node.ports.get(Direction::Output, local) else {
                        continue;
                    };

                    peers |= port.mixes().next().is_some();

                    let Ok(ob) = port.next_output(cycle) else {
                        continue;
                    };

                    let Some(data) = ob.buffer().datas.first() else {
                        continue;
                    };

                    let Ok(region) = data.uninit_region().cast_array::<MaybeUninit<f32>>() else {
                        continue;
                    };

                    // Empty where this cycle claimed nothing, which is what
                    // makes a starved cycle carry a block of silence: the copy
                    // below still runs, over a length taken from the region and
                    // the duration rather than from the block.
                    let block = device.scratch.read_block(channel);
                    let len = region.len().min(duration);
                    let copied = len.min(block.len());

                    // SAFETY: The region is at least `len` samples long, the
                    // scratch it is copied out of is distinct memory, and
                    // between them the copy and the fill write every one of
                    // those samples, which is what initializes them.
                    unsafe {
                        let out = region.as_mut_ptr().cast::<f32>();
                        ptr::copy_nonoverlapping(block.as_ptr(), out, copied);
                        ptr::write_bytes(out.add(copied), 0, len - copied);
                    }

                    data.write_chunk(ffi::Chunk {
                        size: u32::try_from(len.saturating_mul(mem::size_of::<f32>()))
                            .unwrap_or(u32::MAX),
                        offset: 0,
                        stride: mem::size_of::<f32>() as i32,
                        flags: ChunkFlags::NONE,
                    });

                    ob.have_data();
                }

                device.peers = peers;
            }
        }

        // Once, after the whole width has crossed: a stereo device is one block,
        // not two.
        device.scratch.commit();

        // Reported through the two counters that already mean this, seen from
        // whichever end noticed. Neither can happen while the mixer and this
        // node each run once a cycle, which is why they are worth counting: they
        // say the two have come more than a cycle apart.
        if dropped {
            self.inner.window.output_stalled += 1;
        }

        if starved {
            self.inner.window.input_xruns += 1;
        }

        node.end_process(&mut self.bridge.stats)?;
        Ok(())
    }

    fn run_stream(&mut self, alloc: &mut bumpalo::Bump) -> Result<()> {
        while let Some(ev) = self.stream.run(&self.poll, &mut self.recv)? {
            tracing::trace!(?ev, "Processing stream event");

            match ev {
                StreamEvent::Started => {
                    let mut properties = Properties::new();

                    properties.insert(prop::NODE_NAME, "livemix");
                    properties.insert(prop::NODE_DESCRIPTION, "Livemix");
                    properties.insert(prop::MEDIA_CLASS, "Audio/Duplex");
                    properties.insert(prop::MEDIA_TYPE, "Audio");
                    properties.insert(prop::MEDIA_CATEGORY, "Duplex");
                    properties.insert(prop::MEDIA_ROLE, "DSP");
                    // Run as an async node so PipeWire hands input buffers over
                    // a cycle boundary (via the async buffer areas advertised
                    // on input ports), decoupling livemix from producers that
                    // don't complete within its cycle.
                    properties.insert(prop::NODE_ASYNC, "true");
                    // So that a port standing as a node of its own is scheduled
                    // on this node's clock rather than electing one of its own;
                    // see `LIVEMIX_GROUP`. Set here rather than only on the
                    // devices, because a group needs both ends to name it.
                    properties.insert(prop::NODE_GROUP, LIVEMIX_GROUP);

                    // The same icon the devices name, and for the same reason:
                    // this node is what a patchbay draws the whole mixer as, and
                    // it is the one row there that is livemix itself rather than
                    // one of its channels. Named only when it is installed; see
                    // `device_props`.
                    if let Some(icon) = &self.bridge.icon {
                        properties.insert(prop::DEVICE_ICON_NAME, icon);
                    }

                    self.stream.create_object("client-node", &properties)?;
                }
                StreamEvent::ObjectCreated(kind) => match kind {
                    ObjectKind::Node(node_id) => {
                        let node = self.stream.node_mut(node_id)?;
                        node.params.set_writable(id::Param::PROPS);
                        self.stream.client_node_set_active(node_id, true)?;

                        // **Only the mixer's own node is `current_node`.**
                        // `Stream::create_object` reports every client node
                        // through this event, and a port standing as a node of
                        // its own is one — so a device's creation claimed the
                        // name the whole pass below is addressed against, and
                        // the next `update_from_client` looked every livemix
                        // port's local ids up in the *device's* port table.
                        // That is `Port N not found in <direction> ports`, and
                        // it took the audio thread with it a moment after the
                        // switch was pressed.
                        //
                        // A device's node needs nothing here anyway:
                        // `Bridge::open_device` is called from that same pass
                        // and the ports, the properties and the scratch are all
                        // built before it returns.
                        if self.bridge.device_for_node(node_id).is_some() {
                            continue;
                        }

                        self.current_node = Some(node_id);
                        self.client.initialize();
                        self.bridge.update_from_client(
                            &mut self.inner,
                            self.client,
                            self.current_node,
                            &mut self.stream,
                        )?;
                    }
                    _ => {
                        bail!("Unsupported object kind {kind:?}");
                    }
                },
                // **The order within a cycle is ours, and it is stated here
                // rather than inherited.**
                //
                // Ready nodes are otherwise handed out lowest identifier first,
                // which is the order they were *made* in and says nothing about
                // how audio travels between them. It happened to put the mixer
                // ahead of every device, which is right for an output — the
                // mixer fills the scratch and the device carries it away in the
                // same wakeup — and exactly wrong for an input, whose block the
                // mixer would read one cycle before it was written, every cycle,
                // for as long as it ran.
                //
                // Both callbacks are on this thread, so the order is ours to
                // choose rather than the graph's to decide, and one wakeup is
                // made to carry `inputs -> mix -> outputs` whichever of the three
                // was woken for. Stated as the three passes below rather than
                // left to the identifiers, because the identifiers are a slab's
                // and the invariant is the signal's: a device that came to hold a
                // lower one than the mixer would have carried a stale block away
                // before the mixer had filled it, which is the very thing this
                // order exists to stop.
                //
                // A device not ready in this wakeup is simply not here to take,
                // and is a block late — the trade an unlinked node makes and is
                // unchanged.
                StreamEvent::Process(signalled) => {
                    // The node whose wakeup brought us here is already out of the
                    // ready set, so it is claimed from here as its turn comes
                    // rather than taken from the set a second time.
                    let mut signalled = Some(signalled);

                    self.process_devices(Direction::Input, &mut signalled)?;

                    if let Some(main) = self.current_node
                        && self.claim(main, &mut signalled)
                    {
                        self.process_main(main, alloc)?;
                    }

                    self.process_devices(Direction::Output, &mut signalled)?;

                    // Neither the mixer nor a device this bridge still has: a
                    // node whose slab entry went while its wakeup was in flight.
                    // Answered rather than dropped, since a node that never
                    // completes is one the graph waits on.
                    if let Some(node) = signalled {
                        self.process_device(node)?;
                    }
                }
                StreamEvent::SetPortParam(SetPortParamEvent {
                    node_id,
                    direction,
                    port_id,
                    param: id::Param::FORMAT,
                    ..
                }) => {
                    let node = self.stream.node(node_id)?;
                    let port = node.ports.get(direction, port_id)?;

                    if let [param] = port.params.get(id::Param::FORMAT) {
                        let format = param.value.as_ref().read::<object::Format>()?;

                        match format.media_type {
                            id::MediaType::AUDIO => {
                                let negotiated =
                                    param.value.as_ref().read::<object::AudioFormat>()?;

                                // Every port negotiates the same thing, so this
                                // is the graph's format as much as this port's.
                                let name = format_name(negotiated.format);

                                self.client
                                    .shared()
                                    .update_graph_clock(|clock| clock.format = name);

                                if let Some(index) = self.bridge.transport_index(node_id, port_id) {
                                    self.inner.set_format(
                                        client_direction(direction),
                                        index,
                                        audio_format(&negotiated),
                                    );
                                }
                            }
                            other => {
                                tracing::error!(?other, "Unsupported media type on port");
                            }
                        }
                    }
                }
                StreamEvent::RemovePortParam(RemovePortParamEvent {
                    node_id,
                    direction,
                    port_id,
                    param: id::Param::FORMAT,
                    ..
                }) => {
                    tracing::trace!("Removed format parameter from port {direction}/{port_id}");

                    if let Some(index) = self.bridge.transport_index(node_id, port_id) {
                        self.inner
                            .set_format(client_direction(direction), index, None);
                    }
                }
                // **The desktop's own volume control, arriving.** A port
                // standing as a node of its own is a sink or a source as far as
                // the desktop is concerned, so it is drawn with a slider in
                // KDE's audio applet, in `wpctl`, in `pavucontrol` — and a
                // slider that moves nothing is worse than none. See
                // `Bridge::apply_device_props` for which way the values go.
                StreamEvent::SetNodeParam(SetNodeParamEvent {
                    node_id,
                    param: id::Param::PROPS,
                    ..
                }) => {
                    self.bridge.apply_device_props(
                        node_id,
                        &self.client.shared(),
                        &mut self.stream,
                    )?;
                }
                StreamEvent::GraphNodeAdded(_)
                | StreamEvent::GraphNodeRemoved(_)
                | StreamEvent::GraphPortAdded(_)
                | StreamEvent::GraphPortRemoved(_) => {
                    // The graph changed; re-run reconciliation once, after the
                    // event drain, rather than doing per-event work.
                    self.bridge.graph.dirty = true;
                }
                StreamEvent::GraphLinkCreated { object, id } => {
                    self.bridge.note_graph_link_created(object, id);
                }
                StreamEvent::GraphLinkRemoved { object } => {
                    self.bridge.note_graph_link_removed(object);
                }
                StreamEvent::GraphSettingsChanged => {
                    publish_graph_clock(self.client, &self.stream);

                    // The settings changing is how a graph moved off the wanted
                    // quantum becomes known, whether it was the daemon, another
                    // client, or this one that moved it. Enforcement is
                    // therefore driven from here rather than on a timer: it
                    // re-applies exactly when there is something to re-apply.
                    enforce_quantum(self.client, &mut self.stream)?;
                }
                _ => {
                    // Other events, ignore.
                }
            }
        }

        if let Some(node_id) = self.current_node {
            self.bridge
                .reconcile_graph(self.client, node_id, &mut self.stream)?;
        }

        Ok(())
    }

    fn stream_drive(&mut self) -> Result<bool> {
        for &e in &self.events[..self.n] {
            if e.interest.is_error() || e.interest.is_hup() {
                bail!(
                    "File descriptor with token {:?} and interest {:?} unexpectedly errored or huped",
                    e.token,
                    e.interest
                );
            }

            if e.token == self.shutdown_token {
                let n = self.shutdown.read()?;

                if n > 0 {
                    tracing::info!("Received shutdown signal, shutting down");
                    return Ok(true);
                }
            }

            if e.token == self.notify_token {
                let n = self.notify.read()?;

                if n > 0 {
                    self.bridge.update_from_client(
                        &mut self.inner,
                        self.client,
                        self.current_node,
                        &mut self.stream,
                    )?;
                    continue;
                }
            }

            self.stream.drive(&mut self.recv, e)?;
        }

        Ok(false)
    }
}

/// Desired persistent graph link, mirrored from client events.
#[derive(Clone)]
struct DesiredLink {
    /// The livemix port to link.
    port: ApiPortId,
    /// Which channel of that port to link; `0` for a mono port.
    channel: u32,
    /// The direction of the livemix port (determines link orientation).
    direction: api::Direction,
    /// What the far end is, as a rule over what a graph port and its node say
    /// about themselves.
    rule: api::Rule,
    /// Whether the link should be active.
    enabled: bool,
}

/// A graph link this backend has created (or is waiting to bind).
struct LiveLink {
    /// The local handle returned by the stream.
    object: GraphLinkObjectId,
    /// The global id, once the link has bound.
    global: Option<GlobalId>,
}

/// Reconciles the set of desired persistent graph links against the live
/// PipeWire graph, creating links when both endpoints are present and
/// recreating them when an endpoint disappears and later returns.
#[derive(Default)]
pub(crate) struct GraphLinkReconciler {
    /// Desired links, mirrored from `ClientEvents`.
    desired: HashMap<GraphLinkId, DesiredLink>,
    /// Live PipeWire links we have created. Because `node.name` is not unique,
    /// a single desired link may fan out to several external ports, so each is
    /// tracked per external-port global id.
    created: HashMap<GraphLinkId, HashMap<GlobalId, LiveLink>>,
    /// Reverse index from a created link's local handle to (desired link,
    /// external port global) so bind/removal events can be applied.
    by_object: HashMap<GraphLinkObjectId, (GraphLinkId, GlobalId)>,
    /// Last graph snapshot pushed to shared state, which is what a reconcile
    /// pass diffs against so an unmoved graph produces no events at all.
    nodes_seen: BTreeMap<api::GlobalId, api::GraphNode>,
    ports_seen: BTreeMap<api::GlobalId, api::GraphPort>,
    /// Last live-link snapshot pushed to shared state (for the UI detail view).
    runtime_seen: Vec<RuntimeLink>,
    /// Set when the desired set or the graph model changed; drives a coalesced
    /// reconcile pass.
    dirty: bool,
}

/// The PipeWire `port.name` and `audio.channel` for one channel of a livemix
/// port.
///
/// A mono port keeps its own name and channel mapping. A stereo port is two
/// PipeWire ports, so each side is suffixed and pinned to front left/right,
/// the convention peers use to recognize a stereo pair, regardless of the
/// channel configured on the port itself.
fn channel_props(
    name: &str,
    channel: api::Channel,
    kind: Kind,
    index: usize,
) -> (String, Cow<'static, str>) {
    if !kind.is_stereo() {
        return (name.to_owned(), channel.as_prop_value());
    }

    match index {
        0 => (format!("{name}_FL"), Cow::Borrowed("FL")),
        _ => (format!("{name}_FR"), Cow::Borrowed("FR")),
    }
}

/// The control-plane half of the processor.
///
/// Everything here runs between cycles, on the notify eventfd rather than the
/// process callback, where allocating and locking are already the norm. The
/// realtime half, the four phases of a cycle, lives in [`crate::mixer`].
impl Bridge {
    /// Adopt a host's plugin chain as the control plane currently describes it.
    ///
    /// A bus gets one copy of the chain per destination it feeds: the only
    /// signal a bus of crosspoints has is what it delivers to a particular
    /// destination, so that is what its plugins act on. Parameters are shared
    /// between the copies; their state, filter memory, envelopes, is not.
    ///
    /// Runs on the control plane between cycles, where allocating and locking
    /// are already the norm.
    fn attach_plugins(
        &mut self,
        mixer: &mut Processor,
        host: ChainHost,
        chain: &[crate::shared::Plugin],
    ) {
        match host {
            ChainHost::Port { id } => {
                let Some(mapping) = self.to_port.get(&id) else {
                    return;
                };

                let slot = mapping.slot;

                let inserts = match mapping.direction {
                    Direction::Input => mixer.inputs.get_mut(slot).map(|d| &mut d.inserts),
                    Direction::Output => mixer.outputs.get_mut(slot).map(|d| &mut d.inserts),
                };

                if let Some(inserts) = inserts {
                    inserts.attach(chain);
                }
            }
            ChainHost::Bus { id } => {
                let Some(bus_id) = mixer.to_bus.get(&id) else {
                    return;
                };

                let Some(bus) = mixer.buses.get_mut(bus_id.index()) else {
                    return;
                };

                bus.inserts.attach(chain);
            }
        }

        mixer.refresh_sidechains();
        mixer.refresh_taps();
    }

    /// Restate every recording track: where it taps, and which rings it uses.
    ///
    /// Control plane only, and the one place a ring is ever made. The width and
    /// the rate a track's rings are built for come from the strip it taps and
    /// from the graph, so this is also what notices that a port went stereo
    /// under a track and rebuilds accordingly — which throws away whatever was
    /// in flight, because audio captured at another width is not audio this
    /// track can carry.
    fn refresh_tracks(&mut self, mixer: &mut Processor, client: &SharedClient) {
        let shared = client.shared();

        // Whatever the graph is running. A track cannot be provisioned before
        // the first cycle has established it, which is why this is asked every
        // pass rather than once.
        let rate = mixer.graph_rate;

        if rate == 0 {
            return;
        }

        let exchange = shared.exchange().clone();

        // Read out whole and the lock let go before anything else is asked for.
        // The strip handles below are behind the *ports* and *buses* mutexes,
        // and taking one of those while holding this would be the only place in
        // the mixer where two of them are held at once — which is how a lock
        // order comes to exist and then to be inverted somewhere else.
        let TrackScratch {
            read,
            captures,
            playbacks,
            live,
        } = &mut self.tracks;

        read.clear();
        captures.clear();
        playbacks.clear();
        live.clear();

        // Read out whole and the lock let go before anything else is asked for.
        // The strip handles below are behind the *ports* and *buses* mutexes,
        // and taking one of those while holding this would be the only place in
        // the mixer where two of them are held at once — which is how a lock
        // order comes to exist and then to be inverted somewhere else.
        {
            let tracks = shared.tracks().lock();

            // **A lane with no tap is not a track here at all.** It has nowhere
            // to read from and nowhere to play into, so the mixer is never told
            // about it — which also means the audio thread never learns that
            // being detached is a state, and every walk goes on comparing a
            // strip against a target that is definitely there.
            // **A lane with no tap *and* no feed is not a track here at all.** It
            // has nowhere to read from and nowhere to play into, so the mixer is
            // never told about it — which also means the audio thread never
            // learns that being detached is a state, and every walk goes on
            // comparing a strip against a target that is definitely there.
            //
            // A lane with a feed and no tap is still a track: it records nothing
            // and plays into the strip it was pointed at, which is a perfectly
            // ordinary thing to want of a lane holding takes recorded elsewhere.
            read.extend(tracks.values().filter_map(|t| {
                let feeds = t.feeds()?;

                Some((
                    t.id,
                    t.target,
                    t.insertion,
                    t.channels,
                    feeds,
                    t.control.clone(),
                    t.arrangement.clone(),
                ))
            }));
        }

        for &(id, target, insertion, channels_map, feeds, ref control, ref arrangement) in
            read.iter()
        {
            // **A track that exists keeps its rings, whatever the graph is doing
            // this pass.** Said before the width is asked for, and that ordering
            // is the whole point: `live` is what `Exchange::retain` keeps, and
            // it has to mean "this track is still a track" rather than "this
            // track has a width right now".
            //
            // It meant the second thing, and the cost was a take that was
            // created and never written to. A strip is momentarily absent from
            // the graph on any reconfigure — a port being remapped, a bus not
            // yet reached — so a single such pass dropped that track's ends;
            // the pass after it provisioned a *fresh* pair and handed the audio
            // thread the new producer, while the disk side went on holding the
            // consumer of the old one, because it only claims when its own end
            // is missing. Two ends of two different rings, no audio between
            // them, and nothing anywhere to say so.
            live.insert(id);

            // How wide the strip is, which is how wide the take is.
            //
            // A strip that is not in this cycle's graph is restated at **the
            // width it was last provisioned at** rather than dropped, for the
            // same reason `live` is set above: `Captures::want` rebuilds its
            // whole list from what it is handed, so a track missing from one
            // pass loses its `Capture` — and the producer inside it — and the
            // pass after that cannot get another, because a ring end is handed
            // out once. Keeping it restated costs a comparison and a clone; it
            // captures nothing while its strip is away, because nothing walks a
            // strip the graph does not have.
            //
            // A track that has never been provisioned has no width to fall back
            // to, and is genuinely nothing yet.
            let (feed_target, feed_insertion) = feeds;
            let held = exchange.formats(id);

            // **Two widths, because the two ends of a lane need not be the same
            // strip**: it captures at its tap and plays into its feed, and a feed
            // pointed elsewhere has a layout of its own. A lane with no tap has
            // no capture width and takes the feed's, which costs a ring nothing
            // ever writes to and keeps the pair one shape.
            let capture = match target.and_then(|t| track_width(&self.to_port, mixer, t)) {
                Some(channels) => channels,
                None => match held {
                    Some(formats) => formats.capture.channels,
                    None => 0,
                },
            };

            let playback = match track_width(&self.to_port, mixer, feed_target) {
                Some(channels) => channels,
                None => match held {
                    Some(formats) => formats.playback.channels,
                    None => continue,
                },
            };

            let formats = crate::tracks::Formats {
                capture: crate::tracks::Format {
                    rate,
                    channels: if capture == 0 { playback } else { capture },
                },
                playback: crate::tracks::Format {
                    rate,
                    channels: playback,
                },
            };

            if held != Some(formats) {
                exchange.provision(id, formats);
            }

            let (capture_ring, playback_ring) = exchange.claim_audio(id);

            // A lane with no tap captures nothing, and is simply not offered to
            // the capture side; a ring with no writer is what it already was.
            if let Some(target) = target {
                captures.push(crate::mixer::WantedCapture {
                    id,
                    target,
                    insertion,
                    channels: channels_map,
                    control: control.clone(),
                    ring: capture_ring,
                });
            }

            playbacks.push(crate::mixer::WantedPlayback {
                id,
                target: feed_target,
                insertion: feed_insertion,
                channels: channels_map,
                control: control.clone(),
                arrangement: arrangement.clone(),
                width: usize::from(formats.playback.channels),
                ring: playback_ring,
            });
        }

        // Anything not restated above has gone, or has no strip to tap. Only the
        // *unclaimed* ends go with it: an end already handed to the audio thread
        // is owned by it and stays alive until `want` drops it below, which is
        // what stops a track removed mid-cycle from pulling a buffer out from
        // under a block being written.
        exchange.retain(live);

        // Drained rather than moved, so both vectors keep their storage for the
        // next pass.
        mixer.captures.want(captures.drain(..));
        mixer.playbacks.want(playbacks.drain(..));
    }

    /// Apply one plugin setting without rebuilding the host's chains.
    ///
    /// A port and a bus each own exactly one runtime chain, which keeps its DSP
    /// history and is reconfigured before the next block is processed.
    fn set_plugin_setting(
        &mut self,
        mixer: &mut Processor,
        host: ChainHost,
        plugin_id: PluginId,
        key: &ConfigKey,
        value: &ConfigValue,
    ) {
        match host {
            ChainHost::Port { id } => {
                let Some(mapping) = self.to_port.get(&id) else {
                    return;
                };

                let slot = mapping.slot;

                let inserts = match mapping.direction {
                    Direction::Input => mixer.inputs.get_mut(slot).map(|data| &mut data.inserts),
                    Direction::Output => mixer.outputs.get_mut(slot).map(|data| &mut data.inserts),
                };

                if let Some(inserts) = inserts {
                    inserts.set_setting(plugin_id, key, value);
                }
            }
            ChainHost::Bus { id } => {
                let Some(bus_id) = mixer.to_bus.get(&id) else {
                    return;
                };

                let Some(bus) = mixer.buses.get_mut(bus_id.index()) else {
                    return;
                };

                bus.inserts.set_setting(plugin_id, key, value);
            }
        }
    }

    fn update_from_client(
        &mut self,
        mixer: &mut Processor,
        client: &SharedClient,
        current_node: Option<ClientNodeId>,
        stream: &mut Stream,
    ) -> Result<()> {
        fn api_direction(direction: api::Direction) -> Direction {
            match direction {
                api::Direction::Input => Direction::Input,
                api::Direction::Output => Direction::Output,
            }
        }

        let Some(node_id) = current_node else {
            return Ok(());
        };

        let mut node_changed = false;

        // Chains are adopted after the event loop rather than inside it:
        // several events imply the same host, the shared `plugins` map has to
        // be locked to read one, and a host that has only just come into
        // existence has no slot to attach to until its own event has been
        // handled.
        let mut attach: Vec<ChainHost> = Vec::new();

        // A DCA appearing, going, or picking up a strip changes what every strip
        // it rides is heading for. Rebuilt once after the loop rather than per
        // event: several events imply the same membership, and the answer is a
        // read of shared state either way.
        let mut dcas_dirty = false;

        // Adopted once, here rather than in `new`, for the reason every other
        // lock-free cell is adopted on this pass: this is the control plane, and
        // it is the only place the process callback's state is allowed to be
        // reached from anything holding a lock.
        if mixer.tape.is_none() {
            mixer.tape = Some(client.shared().transport().clone());
        }

        // Where a change came from is only of interest to the sockets, which use
        // it to recognise their own work. The backend applies everything.
        while let Some((_, ev)) = client.next() {
            tracing::trace!(?ev, "Processing client event");

            // **A keyed value the *graph* reads is a port update.** Most of them
            // are how a strip is drawn — its colour, its order, whether the
            // desktop is offered it — and the graph never sees one; that is why
            // the arm below says it is not interested. Three are not like that.
            // `Device` decides whether the port stands in the graph as a node of
            // its own *at all*, and `Name` and `Channel` are what that node and
            // its ports are called. Left with the rest, pressing the switch did
            // nothing until the next launch, and renaming a device left the old
            // name in every desktop's device list.
            //
            // Translated rather than given an arm of its own, because what has
            // to happen is exactly what a port update does: the pass below is
            // the one thing that builds a port into the graph, and the switch is
            // the one edit in it that is not incremental.
            let ev = match ev {
                ClientEvent::PortConfigChanged(id, key)
                    if matches!(
                        api::ConfigField::from_key(&key),
                        Some(
                            api::ConfigField::Device
                                | api::ConfigField::Name
                                | api::ConfigField::Channel
                        )
                    ) =>
                {
                    ClientEvent::PortUpdated(id)
                }
                ev => ev,
            };

            match ev {
                ClientEvent::PortUpdated(id) => {
                    let shared = client.shared();
                    let ports = shared.shared_ports();

                    let Some(p) = ports.get(id) else {
                        // Port has already been removed.
                        continue;
                    };

                    // Pin the advertised format to the current graph clock rate
                    // so sources at other rates are resampled to it, rather
                    // than linked through and starving livemix. Falls back to
                    // the default until the first cycle establishes the real
                    // rate.
                    let rate = if mixer.graph_rate != 0 {
                        mixer.graph_rate
                    } else {
                        WANTED_DEFAULT_RATE
                    };

                    // A freshly seen port should adopt its gain immediately; an
                    // update to an existing port should ramp to it.
                    let is_new = !self.to_port.contains_key(&id);

                    let direction = api_direction(p.direction);
                    let wanted = p.kind.channels();

                    let mut mapping = match self.to_port.remove(&id) {
                        Some(mapping) => mapping,
                        None => PortMapping {
                            direction,
                            channels: Vec::new(),
                            device: None,
                            slot: self.slots(direction).alloc(),
                        },
                    };

                    // **A port that has changed how it stands in the graph is
                    // built again from nothing.** A local port id belongs to the
                    // node that handed it out and the transport index the whole
                    // mixer is keyed on follows from it, so there is no moving a
                    // channel between the two: the old slot is given up, the old
                    // ports come down, and what is left is a port this pass has
                    // never seen. It is the one edit here that is not
                    // incremental, and it is rare — a hand pressing a switch.
                    if mapping.device.is_some() != p.device {
                        for channel in 0..mapping.channels.len() {
                            let Some(index) = mapping.index(channel) else {
                                continue;
                            };

                            match direction {
                                Direction::Input => mixer.input_channels.remove(index),
                                Direction::Output => mixer.output_channels.remove(index),
                            }
                        }

                        if let Some(host) = self.host_node(&mapping, node_id) {
                            let node = stream.node_mut(host)?;

                            for &local in &mapping.channels {
                                if node.ports.remove(direction, local) {
                                    node_changed |= host == node_id;
                                }
                            }

                            if host != node_id {
                                stream.node_updated(host);
                            }
                        }

                        mapping.channels.clear();

                        if let Some(device) = mapping.device.take() {
                            self.drop_device(device, stream)?;
                        }

                        if p.device {
                            mapping.device = Some(self.open_device(id, direction, p, stream)?);
                        }
                    }

                    // Everything below is the same walk whichever node the port
                    // is on, which is the point of resolving the host once.
                    let Some(host) = self.host_node(&mapping, node_id) else {
                        self.to_port.insert(id, mapping);
                        continue;
                    };

                    let mut host_changed = false;
                    let node = stream.node_mut(host)?;

                    // Narrowing (stereo -> mono) drops trailing channels. The
                    // first channel is never removed, so the slot the routing
                    // matrices are keyed on survives a layout change.
                    while mapping.channels.len() > wanted {
                        let channel = mapping.channels.len() - 1;

                        let index = mapping.index(channel);

                        let Some(local) = mapping.channels.pop() else {
                            break;
                        };

                        if node.ports.remove(direction, local) {
                            host_changed = true;
                        }

                        if let Some(index) = index {
                            match direction {
                                Direction::Input => mixer.input_channels.remove(index),
                                Direction::Output => mixer.output_channels.remove(index),
                            }
                        }
                    }

                    // Widening (mono -> stereo), or a brand new port, adds the
                    // PipeWire ports the layout is missing.
                    while mapping.channels.len() < wanted {
                        host_changed = true;

                        let port = node.ports.insert(direction)?;
                        port.props
                            .insert(prop::FORMAT_DSP, "32 bit float mono audio");
                        add_port_params(port, rate)?;

                        let local = port.id;

                        // Checked where it is handed out rather than where it is
                        // read, so the range the devices live in is a fact about
                        // this node rather than a hope; see `DEVICE_BASE`. Only
                        // the livemix node can run into it — a device's own
                        // ports are addressed by its place in the slab.
                        if mapping.device.is_none() {
                            Bridge::main_slot(local)?;
                        }

                        mapping.channels.push(local);
                    }

                    // Name and channel-map every backing port. A stereo port
                    // presents itself to the graph as a front left/right pair
                    // so peers auto-connect it as one stereo device.
                    for (channel, &local) in mapping.channels.iter().enumerate() {
                        let (name, audio_channel) =
                            channel_props(&p.name, p.channel, p.kind, channel);
                        let port = node.ports.get_mut(direction, local)?;

                        if port.props.insert(prop::PORT_NAME, &name) {
                            host_changed = true;
                        }

                        if port.props.insert(prop::PORT_ALIAS, &name) {
                            host_changed = true;
                        }

                        if port.props.insert(prop::AUDIO_CHANNEL, audio_channel) {
                            host_changed = true;
                        }
                    }

                    // What a device's node says about itself is restated here
                    // rather than only at creation: the name, the width and the
                    // channel positions are all edited from the same window the
                    // switch is on. Nothing is sent when they agree, which is
                    // every pass but the one that moved something.
                    if host != node_id {
                        let node = stream.node_mut(host)?;

                        for (key, value) in
                            device_props(id, direction, &p.name, p.kind, self.icon.as_deref())
                        {
                            host_changed |= node.set_prop(key, &value);
                        }
                    }

                    // A device's node is stated as it changes; the livemix node
                    // is stated once at the end of the pass, since every event
                    // in this loop can touch it.
                    if host == node_id {
                        node_changed |= host_changed;
                    } else if host_changed {
                        stream.node_updated(host);
                    }

                    // The scratch the two process callbacks meet in is sized on
                    // the control plane, here, so a cycle only ever writes into
                    // capacity it already has.
                    if let Some(index) = mapping.device {
                        if let Some(device) = self.device_mut(index) {
                            device.channels.clone_from(&mapping.channels);
                            device.resize(wanted);
                            device.control = Some(p.control.clone());
                        }

                        // Both stated here as well as when the node is made,
                        // because a width that changed is a different
                        // `channelVolumes` and a different layout, and a strip
                        // made a device while its fader was down is one the
                        // desktop would otherwise draw at unity. The format goes
                        // first: without it there is no device for a volume to
                        // be on.
                        self.publish_device_format(index, stream, rate, wanted)?;
                        self.publish_device_props(index, stream, p.state)?;
                    }

                    let slot = mapping.slot;

                    // Attach the lock-free control handle; gain/mute/solo are
                    // then polled from it each process cycle rather than
                    // carried on this event. A freshly seen port snaps to its
                    // stored gain, an existing one ramps. The meter and
                    // spectrum cells are where the levels computed each cycle
                    // are published.
                    // Read before the strip is touched, so `attach` below folds
                    // them in and a strip seen for the first time snaps to where
                    // its DCAs actually leave it rather than sliding there a
                    // cycle later. A live assignment takes the other route; see
                    // `ClientEvent::DcaAssigned`.
                    shared.dcas_riding(api::DcaTarget::Port { id }, &mut self.dcas);

                    let (data_channels, dynamics, analysis, balance, head) = match p.direction {
                        api::Direction::Input => {
                            let data = entry(&mut mixer.inputs, slot);
                            data.id = p.id;
                            data.dry.reserve_limit();
                            data.post.reserve_limit();
                            (
                                &mut data.channels,
                                &mut data.dynamics,
                                &mut data.analysis,
                                &mut data.balance,
                                Some((&mut data.trim, &mut data.polarity)),
                            )
                        }
                        api::Direction::Output => {
                            let data = entry(&mut mixer.outputs, slot);
                            data.id = p.id;
                            // Only an output port can be a monitor, and this is
                            // the one flag that changes what a *different*
                            // strip's routing does: while anything is soloed
                            // this port carries the cue instead of its mix. It
                            // also decides what `SoloMode::Auto` resolves to, so
                            // gaining or losing one changes what solo does
                            // everywhere; see the end of this method.
                            data.monitor = p.monitor;
                            (
                                &mut data.channels,
                                &mut data.dynamics,
                                &mut data.analysis,
                                &mut data.balance,
                                None,
                            )
                        }
                    };

                    dynamics.set_dcas(&self.dcas);
                    dynamics.attach(&p.control, p.state, is_new);
                    analysis.attach(&p.meter, &p.spectra, p.meter_insertion, p.analyze);
                    balance.attach(&p.balance_control, p.balance, is_new);

                    // Only an input port has a trim and a polarity; both are the
                    // head of a capture channel strip, and there is nothing
                    // ahead of an output.
                    if let Some((trim, polarity)) = head {
                        trim.attach(&p.trim_control, p.trim, is_new);
                        polarity.attach(&p.polarity_control, p.polarity, is_new);
                    }

                    // Mirror the layout into the data model and the reverse
                    // index the process path resolves ports through.
                    data_channels.resize_with(wanted, PortChannel::default);

                    for channel in 0..mapping.channels.len() {
                        let Some(index) = mapping.index(channel) else {
                            continue;
                        };

                        match direction {
                            Direction::Input => mixer.input_channels.insert(index, slot, channel),
                            Direction::Output => mixer.output_channels.insert(index, slot, channel),
                        }
                    }

                    self.to_port.insert(id, mapping);

                    // **A port that has changed width has different channels to
                    // link.** A rule names a port *and a channel*, so widening
                    // one from mono back to stereo brings a channel back that
                    // rules were already written for — and nothing else would
                    // ever ask them again. The rules were kept, which is what
                    // makes changing a topology and changing it back
                    // non-destructive; this is what makes it take effect.
                    //
                    // Narrowing needs it just as much, from the other end: the
                    // links for a channel that has gone have to come down, and
                    // the reconcile is what takes them down.
                    //
                    // Set unconditionally rather than only on a change of width.
                    // The reconcile is a comparison against what is already
                    // there, so a pass that finds nothing to do costs a walk of
                    // the desired links and touches nothing.
                    self.graph.dirty = true;

                    // A port that has only just appeared has a chain waiting
                    // for it in shared state with no event of its own, so every
                    // port update re-adopts one. Rebuilding reuses slots by
                    // identifier, so doing so repeatedly costs nothing and
                    // resets no filter.
                    attach.push(ChainHost::Port { id });
                }
                ClientEvent::PortRemoved(port_id) => {
                    let Some(mapping) = self.to_port.remove(&port_id) else {
                        continue;
                    };

                    let direction = mapping.direction;

                    for channel in 0..mapping.channels.len() {
                        let Some(index) = mapping.index(channel) else {
                            continue;
                        };

                        match direction {
                            Direction::Input => mixer.input_channels.remove(index),
                            Direction::Output => mixer.output_channels.remove(index),
                        }
                    }

                    // A device's ports go with the node it stands as, so they
                    // are only taken down one at a time on the livemix node.
                    if let Some(host) = self.host_node(&mapping, node_id)
                        && host == node_id
                    {
                        let node = stream.node_mut(host)?;

                        for &local in &mapping.channels {
                            if node.ports.remove(direction, local) {
                                node_changed = true;
                            }
                        }
                    }

                    if let Some(device) = mapping.device {
                        self.drop_device(device, stream)?;
                    }

                    let slot = mapping.slot;
                    self.slots(direction).release(slot);

                    match direction {
                        Direction::Input => {
                            if let Some(d) = mixer.inputs.get_mut(slot) {
                                d.clear();
                            }
                        }
                        Direction::Output => {
                            if let Some(d) = mixer.outputs.get_mut(slot) {
                                d.clear();
                            }
                        }
                    }

                    // An output port that is gone is no longer a destination for
                    // anything delivered to it directly. The other direction
                    // needs nothing: a direct out is held on its *source*, so
                    // `InputPort::clear` above has already taken those.
                    if direction == Direction::Output {
                        for input in &mut mixer.inputs {
                            if let Some(direct) = input.outputs.get_mut(slot) {
                                *direct = DirectOutMix::default();
                                input.rebuild_direct();
                            }
                        }
                    }

                    // A port that is gone routes nothing, on whichever side of
                    // the bus it sat. The slot itself is kept: a later port can
                    // reuse it, and its own event is what enables it again.
                    for bus in &mut mixer.buses {
                        match direction {
                            Direction::Input => {
                                if let Some(link) = bus.inputs.get_mut(slot) {
                                    *link = BusInputMix::default();
                                }
                            }
                            Direction::Output => {
                                if let Some(dest) = bus.outputs.get_mut(slot) {
                                    *dest = BusOutputMix::default();
                                }
                            }
                        }

                        bus.rebuild_routes();
                    }
                }
                ClientEvent::BusUpdated(bus_id) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    let analyze = bus.analyze;

                    shared.dcas_riding(api::DcaTarget::Bus { id: bus_id }, &mut self.dcas);

                    let index = match mixer.to_bus.get(&bus_id) {
                        Some(id) => id.index(),
                        None => {
                            let at = mixer.buses.len();

                            mixer.buses.push(BusData {
                                id: bus_id,
                                inputs: Vec::new(),
                                input_slots: Vec::new(),
                                outputs: Vec::new(),
                                output_slots: Vec::new(),
                                scratch: Scratch::preallocated(),
                                inserts: Inserts::default(),
                                dynamics: Dynamics::default(),
                                balance: Balance::default(),
                                analysis: Analysis::default(),
                                kind: bus.kind,
                            });

                            mixer.to_bus.insert(bus_id, BusId(at));
                            at
                        }
                    };

                    let Some(d) = mixer.buses.get_mut(index) else {
                        continue;
                    };

                    // A bus is a fader like any other: attached to its
                    // lock-free cell once, then polled and ramped every cycle.
                    // A freshly seen bus snaps to its gain, an existing one
                    // ramps. The DCAs riding it go on first, for the same reason
                    // a port's do.
                    let is_new = d.dynamics.control.is_none();
                    d.dynamics.set_dcas(&self.dcas);
                    d.dynamics.attach(&bus.control, bus.state, is_new);

                    d.balance.attach(&bus.balance_control, bus.balance, is_new);

                    d.analysis
                        .attach(&bus.meter, &bus.spectra, bus.meter_insertion, analyze);

                    // The channel layout is the one setting that is still
                    // bus-wide: the bus's analyzer toggle is the bus's alone,
                    // and each route into the bus carries its own.
                    d.kind = bus.kind;

                    attach.push(ChainHost::Bus { id: bus_id });
                }
                ClientEvent::BusRemoved(bus_id) => {
                    let Some(bus_id) = mixer.to_bus.remove(&bus_id) else {
                        continue;
                    };

                    if bus_id.index() >= mixer.buses.len() {
                        continue;
                    }

                    // Remove the bus efficiently.
                    mixer.buses.swap_remove(bus_id.index());

                    // Map the moved bus to the correct id.
                    if let Some(bus) = mixer.buses.get_mut(bus_id.index()) {
                        mixer.to_bus.insert(bus.id, bus_id);
                    }
                }
                ClientEvent::BusInputUpdated(bus_id, port) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    // A route is keyed on the slot of its port, which is the
                    // local port of the first channel and stays put across
                    // layout changes.
                    let Some(slot) = self
                        .to_port
                        .get(&port)
                        .filter(|m| m.direction == Direction::Input)
                        .map(|m| m.slot)
                    else {
                        continue;
                    };

                    let Some(bus_local_id) = mixer.to_bus.get(&bus_id) else {
                        continue;
                    };

                    let Some(bi) = buses.get(&bus_id).and_then(|b| b.inputs.get(&port)) else {
                        continue;
                    };

                    let Some(bus_data) = mixer.buses.get_mut(bus_local_id.index()) else {
                        continue;
                    };

                    let data = entry(&mut bus_data.inputs, slot);

                    data.port = port;
                    data.enabled = bi.enabled;
                    data.insertion = bi.insertion;
                    data.channels = bi.channels;

                    // Attach the lock-free control handle; gain/mute/solo are
                    // polled from it each process cycle. Snap on first attach,
                    // ramp on subsequent updates.
                    // A send carries no DCA: it is a route into a bus rather
                    // than a strip, which is exactly what `DcaTarget` leaves no
                    // room to say.
                    let is_new = data.dynamics.control.is_none();

                    data.dynamics.attach(&bi.control, bi.state, is_new);

                    data.balance.attach(&bi.balance_control, bi.balance, is_new);

                    // Each route carries its own analyzer toggle, so one source
                    // through a bus can be examined on its own.
                    data.analysis
                        .attach(&bi.meter, &bi.spectra, bi.meter_insertion, bi.analyze);

                    // The enabled slots are what the mix walks, so they are
                    // recomputed here rather than derived every cycle.
                    bus_data.rebuild_routes();
                }
                ClientEvent::BusOutputUpdated(bus_id, port) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    let Some(slot) = self
                        .to_port
                        .get(&port)
                        .filter(|m| m.direction == Direction::Output)
                        .map(|m| m.slot)
                    else {
                        continue;
                    };

                    let Some(bus_local_id) = mixer.to_bus.get(&bus_id) else {
                        continue;
                    };

                    let Some(bo) = buses.get(&bus_id).and_then(|b| b.outputs.get(&port)) else {
                        continue;
                    };

                    let channels = bo.channels;

                    let Some(bus_data) = mixer.buses.get_mut(bus_local_id.index()) else {
                        continue;
                    };

                    let data = entry(&mut bus_data.outputs, slot);
                    data.port = port;
                    // A destination is "routed" as soon as it has a row.
                    // Whether that row delivers anything is its map against the
                    // widths in play, which the mix resolves per cycle,
                    // precomputing it here would go stale the moment either
                    // width changed.
                    data.routed = true;
                    data.channels = channels;

                    bus_data.rebuild_routes();
                }
                ClientEvent::PortOutputUpdated(from_port, to_port) => {
                    // Keyed on the slot of each port, which is the local port of
                    // its first channel and stays put across layout changes —
                    // the same indexing both sides of a bus use.
                    let Some(from_slot) = self
                        .to_port
                        .get(&from_port)
                        .filter(|m| m.direction == Direction::Input)
                        .map(|m| m.slot)
                    else {
                        continue;
                    };

                    let Some(to_slot) = self
                        .to_port
                        .get(&to_port)
                        .filter(|m| m.direction == Direction::Output)
                        .map(|m| m.slot)
                    else {
                        continue;
                    };

                    let shared = client.shared();
                    let ports = shared.ports().lock();

                    let Some(&output) = ports.get(&from_port).and_then(|p| p.outputs.get(&to_port))
                    else {
                        continue;
                    };

                    drop(ports);

                    let Some(input) = mixer.inputs.get_mut(from_slot) else {
                        continue;
                    };

                    let data = entry(&mut input.outputs, to_slot);
                    data.port = to_port;
                    // Routed as soon as there is a row. Whether it delivers
                    // anything is its map against the two widths in play, which
                    // the cycle resolves; precomputing it here would go stale
                    // the moment either width changed.
                    data.routed = true;
                    data.channels = output.channels;
                    // Resolved here rather than in the cycle, so the never-written
                    // sentinel is a fact about the row and not a branch the audio
                    // thread takes for every direct out on every block.
                    data.insertion = output.insertion.direct_out();

                    input.rebuild_direct();
                }
                ClientEvent::PluginsChanged(host) | ClientEvent::PluginAdded(host, _) => {
                    attach.push(host)
                }
                ClientEvent::PluginSettingChanged {
                    host,
                    plugin_id,
                    key,
                    value,
                } => self.set_plugin_setting(mixer, host, plugin_id, &key, &value),
                ClientEvent::AnalyzerSettingChanged {
                    client_id,
                    view_id,
                    target,
                    insertion,
                    key,
                    value,
                } => mixer
                    .spectrum
                    .set_setting(client_id, view_id, target, insertion, key, value),
                ClientEvent::AnalyzerViewRemoved { client_id, view_id } => {
                    mixer.spectrum.remove_view(client_id, view_id);
                }
                ClientEvent::PluginRemoved(..) => {
                    // Always followed by a `PluginsChanged` for the same host,
                    // which is what adopts the chain the removal left behind.
                }
                // A DCA moving its fader needs no event at all: every strip
                // under it polls the same lock-free cell. What these carry is
                // the *membership* changing, which is a change to the strips.
                ClientEvent::DcaUpdated(_)
                | ClientEvent::DcaRemoved(_)
                | ClientEvent::DcaAssigned(..) => {
                    dcas_dirty = true;
                }
                // The wanted quantum is the one application setting the graph
                // cares about. Enforcement is re-evaluated rather than applied:
                // the setting may just as well have been switched off.
                ClientEvent::ConfigChanged(key) if key == api::GraphConfig::KEY => {
                    enforce_quantum(client, stream)?;
                }
                // Where a soloed strip is tapped, what happens to everything
                // else, and how loud the cue is. Read on the control plane so
                // the process path finds it already decided, exactly as it finds
                // every fader already polled.
                ClientEvent::ConfigChanged(key) if key == api::SoloConfig::KEY => {
                    // Acted on after the loop, with everything else this pass
                    // brought in; see the end of this method.
                }
                ClientEvent::ConfigChanged(_)
                | ClientEvent::ConfigRemoved(_)
                | ClientEvent::SessionSettingRemoved(..) => { /* not interested */ }
                ClientEvent::ForceQuantum(quantum) => {
                    if !stream.force_graph_quantum(quantum)? {
                        tracing::warn!(
                            ?quantum,
                            "Cannot write the graph quantum: no graph settings bound"
                        );
                    }
                }
                // A name and a colour are how a port or a bus is drawn, not how
                // it is mixed. The one keyed value the graph does care about is
                // a port's channel, which reaches it through `PortUpdated`.
                ClientEvent::PortConfigChanged(..) => { /* not interested */ }
                ClientEvent::BusConfigChanged(..) => { /* not interested */ }
                ClientEvent::DcaConfigChanged(..) => { /* not interested */ }
                ClientEvent::DcasReordered => { /* not interested */ }
                // A session is a way of looking at the mixer. Nothing about one
                // reaches the graph.
                ClientEvent::SessionUpdated(..)
                | ClientEvent::SessionConfigChanged(..)
                | ClientEvent::SessionRemoved(..)
                | ClientEvent::SessionSettingChanged(..)
                | ClientEvent::SessionPresenceChanged
                | ClientEvent::JoinSession(..) => { /* not interested */ }
                ClientEvent::PortsReordered => { /* not interested */ }
                ClientEvent::BusesReordered => { /* not interested */ }
                ClientEvent::GraphLinkUpdated(id) => {
                    let shared = client.shared();
                    let graph_links = shared.graph_links().lock();

                    if let Some(gl) = graph_links.get(&id) {
                        self.graph.desired.insert(
                            id,
                            DesiredLink {
                                port: gl.port,
                                channel: gl.channel,
                                direction: gl.direction,
                                rule: gl.rule.clone(),
                                enabled: gl.enabled,
                            },
                        );
                    }

                    self.graph.dirty = true;
                }
                ClientEvent::GraphLinkRemoved(id) => {
                    self.graph.desired.remove(&id);

                    // Tear down every fanned-out link for this desired link.
                    if let Some(links) = self.graph.created.remove(&id) {
                        for live in links.into_values() {
                            self.graph.by_object.remove(&live.object);
                            stream.destroy_graph_link(live.object)?;
                        }
                    }

                    self.graph.dirty = true;
                }
                ClientEvent::GraphNodeUpdated(_)
                | ClientEvent::GraphNodeRemoved(_)
                | ClientEvent::GraphPortUpdated(_)
                | ClientEvent::GraphPortRemoved(_)
                | ClientEvent::RuntimeLinksChanged => {
                    // Produced by this backend from the graph model; ignore the
                    // echo.
                }
                // Which strip a track taps, and where on it, is what decides
                // which points this cycle captures from and injects into — but
                // no flag is set for it. The set is restated after the loop on
                // every pass regardless, because the things that move it are not
                // all track events; see `refresh_tracks`.
                ClientEvent::TrackUpdated(_) | ClientEvent::TrackRemoved(_) => {
                    /* restated below */
                }
                // A take is a file on disk and a place on the timeline. Neither
                // is something the graph knows about: what the audio thread
                // reads and writes are the ring buffers `crate::tracks` fills
                // and drains, and which takes those are made of is settled
                // there. A lane's order is a fact about the window.
                ClientEvent::SnippetUpdated(_)
                | ClientEvent::SnippetRemoved(..)
                | ClientEvent::HistoryChanged
                | ClientEvent::RecordingUpdated(_)
                | ClientEvent::RecordingRemoved(_)
                | ClientEvent::TrackConfigChanged(..)
                | ClientEvent::TracksReordered => { /* not interested */ }
                // Whether the tape is rolling is polled from its own lock-free
                // cell every cycle, exactly as every fader is, so the event is
                // only how the *other* clients hear about it.
                ClientEvent::TransportChanged => { /* not interested */ }
            }
        }

        if dcas_dirty {
            let shared = client.shared();

            // Every strip a DCA can ride, restated. The smoother is deliberately
            // left where it is: putting a strip under a DCA that is pulled down,
            // or taking one back out, is a fader move and ramps like one.
            for (&id, mapping) in self.to_port.iter() {
                let slot = mapping.slot;

                let dynamics = match mapping.direction {
                    Direction::Input => mixer.inputs.get_mut(slot).map(|d| &mut d.dynamics),
                    Direction::Output => mixer.outputs.get_mut(slot).map(|d| &mut d.dynamics),
                };

                let Some(dynamics) = dynamics else {
                    continue;
                };

                shared.dcas_riding(api::DcaTarget::Port { id }, &mut self.dcas);
                dynamics.set_dcas(&self.dcas);
            }

            for bus in mixer.buses.iter_mut() {
                shared.dcas_riding(api::DcaTarget::Bus { id: bus.id }, &mut self.dcas);
                bus.dynamics.set_dcas(&self.dcas);
            }
        }

        // Restated on every pass rather than behind a dirty flag, and that is
        // deliberate: a track's rings are sized against the graph rate, which is
        // not known until the first cycle has run, and against the width of the
        // strip it taps, which moves on a `PortUpdated` that says nothing about
        // tracks. A flag would have to be set at every point either of those can
        // change, including the ones nobody thinks of as touching a track.
        //
        // It compares rather than rebuilds — a ring is only remade when its
        // format actually moved — and it reuses its buffers, so a pass over a
        // mixer whose tracks have not changed is a walk and no allocation. A
        // track that has *gone* needs no flag either: it is simply not in what
        // the walk reads, so its rings are dropped by the same comparison.
        self.refresh_tracks(mixer, client);

        // How soloing listens, restated once per pass rather than tracked by a
        // dirty flag. Two entirely separate things move it (the `solo` config
        // row and whether any output is flagged a monitor), and a flag would
        // have to be set at every point either of them can change, including
        // the port that quietly stopped being a monitor by being removed. It
        // costs one lock on a path that already takes several.
        {
            let config = client.shared().solo_config();

            mixer.solo.insertion = config.insertion;
            mixer.solo.ignores_mute = config.ignores_mute;
            // Decibels are the setting; the audio path only ever wants the
            // linear gain, so the conversion happens here rather than per
            // cycle. `from_db` is exactly zero at the bottom of the range,
            // which is what makes the default a memset rather than a multiply
            // by something very small.
            mixer.solo.dim = dsp::from_db(config.dim_db);
            mixer.solo.level = dsp::from_db(config.level_db);
            // Resolved here and not in the cycle: whether anything is a monitor
            // is a question about the control plane's own list, and a process
            // callback that had to walk it before it knew what a fader meant
            // would be asking it at the worst possible moment.
            mixer.solo.routing = config.mode.resolve(mixer.outputs.iter().any(|d| d.monitor));
        }

        if !attach.is_empty() {
            attach.sort_unstable();
            attach.dedup();

            let shared = client.shared();
            let plugins = shared.plugins().lock();

            for host in attach {
                let chain = plugins.get(&host).map(Vec::as_slice).unwrap_or_default();
                self.attach_plugins(mixer, host, chain);
            }
        }

        // After the chains have been attached above, since a plugin tap is one
        // of the three things that can reach an output port.
        mixer.refresh_feeds();

        // This also covers ports, buses, or links attached after the analyzer
        // view that requested them.
        mixer.sync_analyzer_requests();

        // Analyzer settings arrive on this control-plane pass. Rebuild their
        // shared coefficient bank here whenever the graph rate is already
        // known, leaving only an actual graph-rate transition to be handled by
        // the process callback.
        if mixer.graph_rate != 0 {
            drop(mixer.spectrum.config(mixer.graph_rate));
        }

        if node_changed {
            stream.node_updated(node_id);
        }

        self.reconcile_graph(client, node_id, stream)?;

        Ok(())
    }

    /// Record that a link we created has bound to a global id.
    fn note_graph_link_created(&mut self, object: GraphLinkObjectId, id: GlobalId) {
        if let Some(&(glid, ext_port)) = self.graph.by_object.get(&object)
            && let Some(live) = self
                .graph
                .created
                .get_mut(&glid)
                .and_then(|m| m.get_mut(&ext_port))
        {
            live.global = Some(id);
            // The link's active status changed; re-run so the UI snapshot is
            // republished with `active = true`.
            self.graph.dirty = true;
        }
    }

    /// Record that a link we created has been removed by the server (e.g. an
    /// endpoint disappeared), so it is recreated when the endpoint returns.
    fn note_graph_link_removed(&mut self, object: GraphLinkObjectId) {
        if let Some((glid, ext_port)) = self.graph.by_object.remove(&object) {
            if let Some(m) = self.graph.created.get_mut(&glid) {
                m.remove(&ext_port);
            }

            self.graph.dirty = true;
        }
    }

    /// Reconcile desired graph links and the external-port mirror against the
    /// live graph. Coalesced: only runs when the graph or desired set changed.
    fn reconcile_graph(
        &mut self,
        client: &SharedClient,
        node_id: ClientNodeId,
        stream: &mut Stream,
    ) -> Result<()> {
        if !self.graph.dirty {
            return Ok(());
        }

        self.graph.dirty = false;

        let Some(our_node_global) = stream.node_global(node_id) else {
            // Our node isn't bound yet; retry on the next graph change.
            self.graph.dirty = true;
            return Ok(());
        };

        // Before the links are reconciled, because that is what they are
        // matched against: a rule is answered with exactly the ports the
        // browser was told about.
        self.publish_graph(client, our_node_global, stream);
        self.reconcile_graph_links(node_id, stream)?;
        self.publish_runtime_links(client, stream);
        Ok(())
    }

    /// Every graph port a rule currently matches, as `(node, port)` globals.
    ///
    /// Answered from the snapshot rather than from the live graph, so what a
    /// link connects and what the rules window lists as matching are the same
    /// set by construction, including both filters, since a rule that named a
    /// MIDI port would otherwise link one that no browser ever showed.
    ///
    /// `direction` is the *livemix* port's, and what is looked for is the other
    /// way round. Not something the rule is left to say: a rule broad enough to
    /// name a whole node names both sides of it, and a link from an input to an
    /// input is not a link at all.
    fn matching_ports(
        &self,
        rule: &api::Rule,
        direction: api::Direction,
    ) -> Vec<(GlobalId, GlobalId)> {
        let mut matches = Vec::new();
        let wanted = direction.opposite();

        for port in self.graph.ports_seen.values() {
            if port.direction != wanted {
                continue;
            }

            let Some(node) = self.graph.nodes_seen.get(&port.node) else {
                continue;
            };

            if !rule.is_match(&port.matched(node)) {
                continue;
            }

            matches.push((GlobalId::new(node.id.get()), GlobalId::new(port.id.get())));
        }

        matches
    }

    /// Publish the current set of live links into shared state so the UI can
    /// show, per node group, exactly what has been connected.
    fn publish_runtime_links(&mut self, client: &SharedClient, stream: &Stream) {
        let mut links = Vec::new();

        for (&graph_link, per_port) in &self.graph.created {
            for (&ext_port_global, live) in per_port {
                // Resolve the port and the node behind it, for a friendly label
                // and for the two ids; skip if it has already vanished.
                let Some(port) = stream.graph_port(ext_port_global) else {
                    continue;
                };

                let node = stream.graph_node(port.node);

                links.push(RuntimeLink {
                    graph_link,
                    node: api::GlobalId::new(port.node.get()),
                    node_label: node.and_then(|n| n.description().map(str::to_owned)),
                    port: api::GlobalId::new(port.id.get()),
                    port_name: port.name().map(str::to_owned),
                    active: live.global.is_some(),
                });
            }
        }

        // Stable order so change detection and the UI stay steady.
        links.sort_by_key(|l| (l.graph_link.get(), l.node.get(), l.port.get()));

        if links != self.graph.runtime_seen {
            self.graph.runtime_seen = links.clone();
            client.shared().set_runtime_links(links);
        }
    }

    /// Create/destroy PipeWire links so the graph matches the desired set.
    ///
    /// A link names a rule rather than one endpoint, so it fans out to *every*
    /// port currently matching it, which is what makes one link able to say
    /// "both capture channels of that interface", and what always had to happen
    /// anyway, since `node.name` is not unique and two identical devices share
    /// one.
    ///
    /// Matched against the snapshot `publish_graph` just took rather than
    /// against the live graph, which is what makes the ports this connects
    /// exactly the ports the browser listed as matching: one filter, one
    /// conversion, one answer.
    fn reconcile_graph_links(&mut self, node_id: ClientNodeId, stream: &mut Stream) -> Result<()> {
        // Snapshot desired links so `created`/`by_object` can be mutated
        // freely.
        let wants = self
            .graph
            .desired
            .iter()
            .map(|(&id, want)| (id, want.clone()))
            .collect::<Vec<_>>();

        for (glid, want) in wants {
            // Our own end of the link, if it is enabled and the channel it
            // attaches to has been echoed by the registry yet.
            //
            // **The node is resolved with the port rather than taken from the
            // outside**, because a port standing as a node of its own is on
            // that node: a link naming the livemix node beside a device's port
            // joins two things that are not on the same object, and PipeWire
            // refuses it. `our_node_global` is still the right answer for every
            // port on the livemix node, which is most of them.
            let own = want
                .enabled
                .then(|| self.to_port.get(&want.port))
                .flatten()
                .and_then(|m| {
                    let local = *m.channels.get(want.channel as usize)?;
                    let host = self.host_node(m, node_id)?;

                    Some((
                        stream.node_global(host)?,
                        stream.own_port_global(host, m.direction, local)?,
                    ))
                });

            let own_port_global = own.map(|(_, port)| port);

            // Every external port this link should currently connect to. Empty
            // when disabled or our own port isn't ready.
            let matches = if own_port_global.is_some() {
                self.matching_ports(&want.rule, want.direction)
            } else {
                Vec::new()
            };

            // Tear down any links whose external port is no longer wanted.
            let existing = self
                .graph
                .created
                .get(&glid)
                .map(|m| m.keys().copied().collect::<Vec<_>>())
                .unwrap_or_default();

            for ext_port in existing {
                if matches.iter().any(|(_, port)| *port == ext_port) {
                    continue;
                }

                if let Some(m) = self.graph.created.get_mut(&glid)
                    && let Some(live) = m.remove(&ext_port)
                {
                    self.graph.by_object.remove(&live.object);
                    stream.destroy_graph_link(live.object)?;
                }
            }

            // Create a link for each newly matching external port.
            if let Some((our_node_global, own_port_global)) = own {
                for (ext_node_global, ext_port_global) in matches {
                    let already = self
                        .graph
                        .created
                        .get(&glid)
                        .is_some_and(|m| m.contains_key(&ext_port_global));

                    if already {
                        continue;
                    }

                    // Orient: a livemix output feeds an external input; a
                    // livemix input captures from an external output.
                    let (out_node, out_port, in_node, in_port) = match want.direction {
                        api::Direction::Output => (
                            our_node_global,
                            own_port_global,
                            ext_node_global,
                            ext_port_global,
                        ),
                        api::Direction::Input => (
                            ext_node_global,
                            ext_port_global,
                            our_node_global,
                            own_port_global,
                        ),
                    };

                    let object = stream.create_graph_link(out_node, out_port, in_node, in_port)?;
                    self.graph.created.entry(glid).or_default().insert(
                        ext_port_global,
                        LiveLink {
                            object,
                            global: None,
                        },
                    );
                    self.graph.by_object.insert(object, (glid, ext_port_global));
                }
            }

            // Drop the (now empty) map so a disabled/removed link leaves no
            // trace.
            if self.graph.created.get(&glid).is_some_and(HashMap::is_empty) {
                self.graph.created.remove(&glid);
            }
        }

        Ok(())
    }

    /// Push what livemix can see of the graph into shared state, so that every
    /// browser has the same model of it. Diffs against the last snapshot so a
    /// graph that has not moved produces nothing.
    ///
    /// Two filters, and they are the only two. Our own node is left out (its
    /// ports are livemix's own strips, and offering them here would be offering
    /// to link livemix to itself), and so is anything that is not audio, since
    /// a MIDI port shown in a patchbay is one that can be named in a rule and
    /// then never linked. Everything that survives both is reported *whole*:
    /// which properties matter is the rule's business, not this pass's.
    fn publish_graph(&mut self, client: &SharedClient, our_node_global: GlobalId, stream: &Stream) {
        let mut seen: HashMap<GlobalId, &client::GraphNode> = HashMap::new();

        for node in stream.graph_nodes() {
            seen.insert(node.id, node);
        }

        let mut nodes: BTreeMap<api::GlobalId, api::GraphNode> = BTreeMap::new();
        let mut ports: BTreeMap<api::GlobalId, api::GraphPort> = BTreeMap::new();

        // Every node of livemix's own, so the patchbay lists what is *out there*
        // rather than offering to wire livemix to itself. A port standing as a
        // node of its own is still livemix's, however much the graph now agrees
        // that it is a device — and the surface that already draws it as a strip
        // would be drawing it a second time, as somewhere to patch it to.
        let ours = self
            .devices
            .iter()
            .flatten()
            .filter_map(|d| stream.node_global(d.node?))
            .chain([our_node_global])
            .collect::<HashSet<_>>();

        for port in stream.graph_ports() {
            if ours.contains(&port.node) || !port.is_audio() {
                continue;
            }

            // A port whose node has not been announced yet is one nothing can
            // be said about: it is named as a channel of a device, and half of
            // that is missing. The next graph change brings it back.
            let Some(node) = seen.get(&port.node) else {
                continue;
            };

            let node_id = api::GlobalId::new(node.id.get());

            nodes.entry(node_id).or_insert_with(|| api::GraphNode {
                id: node_id,
                props: props(&node.props),
            });

            let id = api::GlobalId::new(port.id.get());

            ports.insert(
                id,
                api::GraphPort {
                    id,
                    node: node_id,
                    direction: client_direction(port.direction),
                    props: props(&port.props),
                },
            );
        }

        let shared = client.shared();

        // Nodes arrive before the ports that belong to them, and leave after
        // them, so nothing downstream ever holds a port whose node it has not
        // been told about.
        for (id, node) in &nodes {
            if self.graph.nodes_seen.get(id) != Some(node) {
                shared.upsert_graph_node(node.clone());
            }
        }

        for (id, port) in &ports {
            if self.graph.ports_seen.get(id) != Some(port) {
                shared.upsert_graph_port(port.clone());
            }
        }

        for &id in self.graph.ports_seen.keys() {
            if !ports.contains_key(&id) {
                shared.remove_graph_port(id);
            }
        }

        for &id in self.graph.nodes_seen.keys() {
            if !nodes.contains_key(&id) {
                shared.remove_graph_node(id);
            }
        }

        self.graph.nodes_seen = nodes;
        self.graph.ports_seen = ports;
    }
}

/// Copy what an object announced itself with onto the wire.
fn props(props: &Properties) -> api::Props {
    props
        .iter()
        .map(|(key, value)| (key.as_str(), value))
        .collect()
}

/// Convert a client-library direction into the api direction.
fn client_direction(direction: Direction) -> api::Direction {
    match direction {
        Direction::Input => api::Direction::Input,
        Direction::Output => api::Direction::Output,
    }
}

/// [`Transport`] over a PipeWire client node, for the span of one cycle.
///
/// Built fresh each cycle in the arena the mixer is already using, so it costs
/// nothing beyond the borrows it holds.
struct PipeWire<'a, 'arena> {
    node: &'a ClientNode,
    stats: &'a mut Stats,
    /// The ports standing as nodes of their own, whose audio the mixer reaches
    /// through the scratch rather than through `node`. See [`Device`].
    devices: &'a mut [Option<Device>],
    /// Buffers taken this cycle, indexed by [`Acquired`].
    ///
    /// Held here rather than by the mixer so `PortOutputBuffer`'s own recycling
    /// keeps working untouched: `bumpalo::collections::Vec` runs its elements'
    /// destructors, so one that is never published still returns its
    /// reservation through `Drop` exactly as before. (`Bump::alloc` would
    /// *not*, that distinction is load-bearing here.)
    acquired: bumpalo::collections::Vec<'arena, Option<Taken<'a>>>,
}

/// Somewhere one finished output channel is going.
enum Taken<'a> {
    /// A buffer on the livemix node, still owned by the transport.
    Node(PortOutputBuffer<'a>),
    /// A channel of a device's scratch, which its own node will hand on. Named
    /// rather than borrowed, because the borrow would be of the very slice
    /// `publish` writes into.
    Device { device: usize, channel: usize },
}

impl<'a, 'arena> PipeWire<'a, 'arena> {
    /// The mixer's end of the cycle, and the block it will meet each device in.
    ///
    /// **A cycle claims its blocks before any of it runs**, one per device,
    /// rather than as each channel is reached: a block is a whole strip's width
    /// and the channels of one are written and read one at a time. Claiming here
    /// is also what makes the claim *once*, whatever the mix does or does not do
    /// with a given device.
    ///
    /// Which way round it goes is the device's direction, read backwards as
    /// always: livemix's *input* device produces into the ring for the mixer to
    /// read, and its *output* device consumes what the mixer writes.
    ///
    /// A dropped or missing block is counted where it is noticed, in
    /// `Processor::window`, which the mixer's own cycle owns.
    fn new(
        node: &'a ClientNode,
        stats: &'a mut Stats,
        devices: &'a mut [Option<Device>],
        alloc: &'arena bumpalo::Bump,
        health: &mut Health,
    ) -> Self {
        for device in devices.iter_mut().flatten() {
            match device.direction {
                Direction::Input => {
                    if !device.scratch.begin_read() {
                        health.input_xruns += 1;
                    }
                }
                Direction::Output => {
                    if !device.scratch.begin_write() {
                        health.output_stalled += 1;
                    }
                }
            }
        }

        Self {
            node,
            stats,
            devices,
            acquired: bumpalo::collections::Vec::new_in(alloc),
        }
    }

    /// The device an index names, if it names one and that device is still here.
    fn device(&self, index: PortIndex) -> Option<(usize, usize)> {
        let (device, channel) = device_of(index.index())?;
        let d = self.devices.get(device)?.as_ref()?;
        (channel < d.scratch.channels()).then_some((device, channel))
    }
}

/// One block of scratch offered to the mixer as an input port's whole delivery.
///
/// A device has exactly one source — its own node — so this yields once and is
/// then done, where a port on the livemix node walks however many peers are
/// linked to it.
struct ScratchDeliveries<'a> {
    block: Option<&'a [f32]>,
}

impl Deliveries for ScratchDeliveries<'_> {
    fn next(&mut self) -> Option<Delivery<'_>> {
        Some(Delivery::Block(self.block.take()?))
    }
}

impl Transport for PipeWire<'_, '_> {
    fn clock(&self) -> Option<Clock> {
        let clock = self.node.clock()?;

        Some(Clock {
            // In PipeWire the clock rate is a fraction of seconds per sample,
            // so its denominator is the rate in Hz.
            rate: clock.rate.denom,
            duration: clock.duration as usize,
            cycle: clock.cycle,
            nanos: clock.nanos(),
        })
    }

    fn start_cycle(&mut self) -> Result<bool> {
        let started = self.node.start_process(self.stats)?;

        #[cfg(feature = "timings")]
        if started
            && let Some(a) = &self.node.activation
            && let Some(at) = self.node.processing_started().map(|t| t.get())
        {
            let signal_time = unsafe { client::ptr::volatile!(a, signal_time).read() };
            let diff = at.wrapping_sub(signal_time);
            tracing::info!(target: "timings", ?diff, ?signal_time, started = ?at);
        }

        Ok(started)
    }

    fn end_cycle(&mut self) -> Result<Option<u64>> {
        self.node.end_process(self.stats)
    }

    fn inputs(
        &mut self,
        cycle: u32,
        visit: &mut dyn FnMut(PortIndex, &mut dyn Deliveries),
    ) -> Result<()> {
        for port in self.node.ports.input_ports() {
            let mut deliveries = PipeWireDeliveries {
                mixes: port.mixes(),
                cycle,
                current: None,
                error: None,
            };

            visit(PortIndex::new(port.id.index() as u32), &mut deliveries);

            // Release whatever the visitor was last handed, plus anything it
            // did not bother to walk to.
            deliveries.release();

            if let Some(e) = deliveries.error {
                return Err(e);
            }
        }

        // And the ports standing as nodes of their own, whose block is already
        // in the scratch their own callback filled. Whether that happened this
        // cycle or the one before is not knowable from here and does not need to
        // be: two nodes that are not linked have no order, so what is read is
        // the most recent block either way. See [`Device`].
        for index in 0..self.devices.len() {
            let Some(device) = self.devices[index].as_ref() else {
                continue;
            };

            if device.direction != Direction::Input {
                continue;
            }

            // The block this cycle claimed, which `PipeWire::new` took before
            // any of the mix ran. Empty where the device has not produced since
            // the mixer last read one, and an empty delivery is silence.
            for channel in 0..device.scratch.channels() {
                let mut deliveries = ScratchDeliveries {
                    block: Some(device.scratch.read_block(channel)),
                };

                visit(
                    PortIndex::new(device_slot(index, channel) as u32),
                    &mut deliveries,
                );
            }
        }

        Ok(())
    }

    fn output_ports(&self, visit: &mut dyn FnMut(PortIndex)) {
        for port in self.node.ports.output_ports() {
            visit(PortIndex::new(port.id.index() as u32));
        }

        for (index, device) in self.devices.iter().enumerate() {
            let Some(device) = device.as_ref() else {
                continue;
            };

            if device.direction != Direction::Output {
                continue;
            }

            for channel in 0..device.scratch.channels() {
                visit(PortIndex::new(device_slot(index, channel) as u32));
            }
        }
    }

    fn has_peers(&self, port: PortIndex) -> bool {
        // A device's peers are its *own* node's, which this side of the cycle
        // cannot see — so its callback leaves the answer behind. Without it a
        // device nothing is listening to would count an xrun per cycle, which is
        // exactly the noise this question exists to keep out.
        if let Some((device, _)) = self.device(port) {
            return self.devices[device].as_ref().is_some_and(|d| d.peers);
        }

        let Ok(port) = self
            .node
            .ports
            .get(Direction::Output, PortId::new(port.index() as u32))
        else {
            return false;
        };

        port.mixes().next().is_some()
    }

    fn acquire(&mut self, port: PortIndex, cycle: u32) -> Result<(Acquired, usize), Acquire> {
        // A device is always ready to be written to: the scratch is provisioned
        // on the control plane, so there is no buffer to be short of and nothing
        // to negotiate. Whether anything reads it is its node's business.
        if let Some((device, channel)) = self.device(port) {
            let capacity = self.devices[device]
                .as_ref()
                .map_or(0, |d| d.scratch.capacity());

            let handle = Acquired::new(self.acquired.len() as u32);
            self.acquired.push(Some(Taken::Device { device, channel }));
            return Ok((handle, capacity));
        }

        let local = PortId::new(port.index() as u32);

        let Ok(port) = self.node.ports.get(Direction::Output, local) else {
            return Err(Acquire::Unnegotiated);
        };

        let ob = match port.next_output(cycle) {
            Ok(ob) => ob,
            Err(e) if e.no_free_buffer() => return Err(Acquire::Busy),
            Err(_) => return Err(Acquire::Unnegotiated),
        };

        // **The first block, asked for rather than indexed.** livemix advertises
        // one block per buffer, but how many a buffer actually has is read off
        // the wire in `use_buffers` and is the daemon's to decide — so a peer
        // announcing none is a `[0]` that panics the audio thread. A port with
        // no block is one that has not finished negotiating, which is a state
        // this already has an answer for.
        //
        // The region is a capacity rather than a length, so it may well be
        // larger than the quantum; the mixer decides what a short one means.
        let Some(data) = ob.buffer().datas.first() else {
            return Err(Acquire::Unnegotiated);
        };

        let Ok(region) = data.uninit_region().cast_array::<MaybeUninit<f32>>() else {
            return Err(Acquire::Unnegotiated);
        };

        let capacity = region.len();
        let handle = Acquired::new(self.acquired.len() as u32);
        self.acquired.push(Some(Taken::Node(ob)));
        Ok((handle, capacity))
    }

    fn publish(&mut self, acquired: Acquired, samples: &[f32]) -> u32 {
        let Some(slot) = self.acquired.get_mut(acquired.index()) else {
            return 0;
        };

        let ob = match slot.take() {
            Some(Taken::Node(ob)) => ob,
            // Into the scratch, and how much of it this cycle filled. Nobody is
            // held up by it, so nothing is stalled and the answer is zero — the
            // device's own node reports what its peers are doing.
            Some(Taken::Device { device, channel }) => {
                let Some(device) = self.devices[device].as_mut() else {
                    return 0;
                };

                // Into the block this cycle claimed, which `PipeWire::new` took
                // before any of the mix ran. Nothing to write into is a device
                // whose ring the far side has not emptied, and that is reported
                // where the claim was made rather than here.
                let Some(block) = device.scratch.write_block(channel) else {
                    return 0;
                };

                let len = block.len().min(samples.len());
                block[..len].copy_from_slice(&samples[..len]);
                block[len..].fill(0.0);
                device.scratch.set_frames(len);
                return 0;
            }
            None => return 0,
        };

        // Asked for rather than indexed; see `acquire`. Nothing written is
        // nothing published, which is what a zero already means here.
        let Some(data) = ob.buffer().datas.first() else {
            return 0;
        };

        let Ok(region) = data.uninit_region().cast_array::<MaybeUninit<f32>>() else {
            return 0;
        };

        let len = region.len().min(samples.len());

        // SAFETY: The region is at least `len` samples long, and it is distinct
        // memory from the mixer's accumulator being copied out of.
        unsafe {
            ptr::copy_nonoverlapping(samples.as_ptr(), region.as_mut_ptr().cast::<f32>(), len);
        }

        data.write_chunk(ffi::Chunk {
            size: u32::try_from(len.saturating_mul(mem::size_of::<f32>())).unwrap_or(u32::MAX),
            offset: 0,
            stride: mem::size_of::<f32>() as i32,
            flags: ChunkFlags::NONE,
        });

        ob.have_data().stalled
    }
}

/// The sources feeding one PipeWire input port.
///
/// A buffer stays outstanding until the reader has moved on to the next one, so
/// the block the mixer is summing is never marked for refill underneath it.
struct PipeWireDeliveries<'a> {
    mixes: Mixes<'a>,
    cycle: u32,
    /// The buffer currently lent to the reader, and the region descriptor the
    /// lent slice points through.
    ///
    /// The descriptor has to be held rather than dropped after taking a slice
    /// from it: it owns nothing and frees nothing, but the slice borrows *it*
    /// rather than the mapping, so it has to outlive what the reader is given.
    current: Option<(PortInputBuffer<'a>, Region<[f32]>)>,
    error: Option<anyhow::Error>,
}

impl PipeWireDeliveries<'_> {
    /// Hand back the buffer currently lent out, if any.
    fn release(&mut self) {
        if let Some((ib, _)) = self.current.take() {
            // SAFETY: The reader is done with this block, it has either asked
            // for the next one or finished the port.
            unsafe {
                ib.need_data();
            }
        }
    }
}

impl Deliveries for PipeWireDeliveries<'_> {
    fn next(&mut self) -> Option<Delivery<'_>> {
        self.release();

        if self.error.is_some() {
            return None;
        }

        let mix = self.mixes.next()?;

        // A source that has not handed over its buffer by the time this
        // cycle runs cannot be waited for: the block is due now.
        if !mix.have_data(self.cycle) {
            return Some(Delivery::Missed);
        }

        let ib = match mix.next_input(self.cycle) {
            Ok(ib) => ib,
            Err(e) => {
                self.error = Some(e.into());
                return None;
            }
        };

        // Asked for rather than indexed; see `PipeWire::acquire`. A buffer with
        // no block is a peer that announced none, which is the error funnel this
        // path already has rather than a panicked audio thread.
        let Some(data) = ib.buffer().datas.first() else {
            self.error = Some(anyhow!("An input buffer with no data block"));
            return None;
        };

        // SAFETY: This is an input buffer the producer has handed over, so
        // its region is initialized.
        let Some(region) = (unsafe { data.valid_region() }) else {
            self.error = Some(anyhow!("No valid memory region"));
            return None;
        };

        let region = match region.cast_array::<f32>() {
            Ok(region) => region,
            Err(e) => {
                self.error = Some(e);
                return None;
            }
        };

        // Stored before the slice is taken, so what the reader gets borrows
        // from `self` and lives until the next call to `release`.
        let (_, region) = self.current.insert((ib, region));
        Some(Delivery::Block(region.as_slice()))
    }
}

fn add_port_params(port: &mut Port, rate: u32) -> Result<()> {
    port.params.clear();

    let mut pod = pod::array();

    port.params.push(pod.clear_mut().embed_object(
        id::ObjectType::FORMAT,
        id::Param::ENUM_FORMAT,
        |obj| {
            obj.property(id::Format::MEDIA_TYPE)
                .write(id::MediaType::AUDIO)?;
            obj.property(id::Format::MEDIA_SUB_TYPE)
                .write(id::MediaSubType::DSP)?;
            obj.property(id::Format::AUDIO_FORMAT).write_choice(
                ChoiceType::ENUM,
                Type::ID,
                |choice| {
                    choice.write((
                        id::AudioFormat::F32,
                        id::AudioFormat::F32,
                        id::AudioFormat::F32P,
                    ))
                },
            )?;
            obj.property(id::Format::AUDIO_CHANNELS).write(1)?;
            // Advertise a *single* rate, the graph clock rate, not a range.
            // livemix has no inline resampler and always processes at the
            // driver clock, so it must only accept that one rate. Advertising a
            // range that includes a source's native rate (e.g. 44100) lets
            // PipeWire link the source without a resampler; livemix then
            // consumes that slower-rate stream at the graph clock and starves
            // by exactly the rate ratio (44100/48000, about 8%). Pinning the rate
            // forces PipeWire to insert the resampler on the source side
            // instead.
            obj.property(id::Format::AUDIO_RATE).write(rate as i32)?;
            Ok(())
        },
    )?)?;

    port.params.push(pod.clear_mut().embed(param::Meta {
        ty: id::Meta::HEADER,
        size: mem::size_of::<ffi::MetaHeader>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::BUFFERS,
        size: mem::size_of::<ffi::IoBuffers>(),
    })?)?;

    // Every port offers an async (double-slot) buffer area alongside the plain
    // one, so PipeWire can hand buffers over a cycle boundary in both
    // directions: livemix reads what a producer completed last cycle, and a
    // consumer reads what livemix completed last cycle.
    //
    // This must not be restricted to input ports. PipeWire only sets
    // `PW_IMPL_PORT_FLAG_ASYNC` on a port that enumerates `SPA_IO_AsyncBuffers`
    // here (`check_param_io` in pipewire's `impl-port.c`), and a link is async
    // only when *both* of its ports carry that flag (`impl-link.c`).
    // Advertising it on inputs alone therefore leaves every livemix->sink link
    // synchronous no matter what `node.async` says, which forces the sink to
    // consume within the same cycle livemix produced. PipeWire's own comment on
    // that path spells out that same-cycle handover is only safe when the peer
    // has *reliable* scheduling; a bluetooth sink does not, and crackles.
    // `pipewire-jack` advertises both areas on every port with no direction
    // check.
    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::ASYNC_BUFFERS,
        size: mem::size_of::<ffi::IoAsyncBuffers>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::CLOCK,
        size: mem::size_of::<ffi::IoClock>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::POSITION,
        size: mem::size_of::<ffi::IoPosition>(),
    })?)?;

    port.params.push(pod.clear_mut().embed_object(
        id::ObjectType::PARAM_BUFFERS,
        id::Param::BUFFERS,
        |obj| {
            obj.property(id::ParamBuffers::BUFFERS).write_choice(
                ChoiceType::RANGE,
                Type::INT,
                |choice| choice.write((1, 1, 32)),
            )?;

            obj.property(id::ParamBuffers::BLOCKS).write(1i32)?;

            // A SPA range choice is written (default, min, max) and the default
            // has to lie inside the range -- this previously advertised a
            // default of 512 against a minimum of 8192, which is not a range
            // any peer can intersect meaningfully.
            //
            // The default is the value that actually decides the outcome:
            // PipeWire parses this property as a plain Int (so it reads the
            // choice's default, not its bounds) and then takes the largest
            // default across both ends of the link, in `pw_buffers_negotiate`.
            // It therefore has to cover the largest quantum livemix could be
            // asked to run, exactly as PipeWire's own ports size theirs against
            // `clock.quantum-limit`. The minimum stays at the smallest block
            // livemix would accept.
            obj.property(id::ParamBuffers::SIZE).write_choice(
                ChoiceType::RANGE,
                Type::INT,
                |choice| {
                    choice.write((
                        QUANTUM_LIMIT * mem::size_of::<f32>() as u32,
                        WANTED_BUFFER_SAMPLES * mem::size_of::<f32>() as u32,
                        i32::MAX,
                    ))
                },
            )?;

            obj.property(id::ParamBuffers::STRIDE)
                .write(mem::size_of::<f32>())?;
            Ok(())
        },
    )?)?;

    // Report the latency this port contributes so PipeWire can accumulate it
    // along the graph. Without this the node is a hole in that accumulation:
    // livemix is async, so it really does delay audio by a full cycle, and
    // every consumer downstream was being told nothing about it. The delay is
    // exactly one quantum whatever the rate or buffer size, so it is expressed
    // in quanta and the rate/nanosecond fields are left at zero.
    port.params.push(pod.clear_mut().embed(param::Latency {
        direction: Id(match port.direction {
            Direction::Input => 0,
            Direction::Output => 1,
        }),
        min_quantum: PROCESS_LATENCY_QUANTUM,
        max_quantum: PROCESS_LATENCY_QUANTUM,
        min_rate: 0,
        max_rate: 0,
        min_ns: 0,
        max_ns: 0,
    })?)?;

    port.params.set_writable(id::Param::FORMAT);
    Ok(())
}

/// How many channels the strip a track taps carries.
///
/// `None` for a strip this cycle's graph does not have, which is a track whose
/// port has been unplugged: it captures nothing and plays nothing until the port
/// comes back, rather than recording silence at a width guessed from the last
/// time it was there.
///
/// A free function rather than a method, so that the port table and the reusable
/// buffers beside it can be borrowed apart while the tracks are restated.
fn track_width(
    to_port: &HashMap<ApiPortId, PortMapping>,
    mixer: &Processor,
    target: TrackTarget,
) -> Option<u8> {
    let count = match target {
        TrackTarget::Port { id } => {
            let mapping = to_port.get(&id)?;
            let slot = mapping.slot;

            match mapping.direction {
                Direction::Input => mixer.inputs.get(slot)?.channels.len(),
                Direction::Output => mixer.outputs.get(slot)?.channels.len(),
            }
        }
        TrackTarget::Bus { id } => {
            let bus_id = mixer.to_bus.get(&id)?;
            mixer.buses.get(bus_id.index())?.kind.channels()
        }
    };

    // A strip with no channels this cycle is one that is not being fed at all;
    // a ring of zero width would be a take with no frames in it.
    u8::try_from(count.clamp(0, api::MAX_CHANNELS))
        .ok()
        .filter(|&c| c > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The two indices that used to be one number.**
    ///
    /// A device's transport index has to be somewhere the livemix node's local
    /// port ids can never reach, because a node numbers its own ports from zero
    /// per direction — so an index that aliased would hand one channel's audio
    /// to another strip entirely, silently and only once somebody made a device.
    #[test]
    fn a_devices_index_is_out_of_the_livemix_nodes_reach() {
        for device in [0, 1, 7, 512] {
            for channel in 0..api::MAX_CHANNELS {
                let index = device_slot(device, channel);

                assert!(
                    index >= DEVICE_BASE,
                    "device {device} channel {channel} landed at {index}, \
                     which a livemix port could hold"
                );

                assert_eq!(device_of(index), Some((device, channel)));
            }
        }

        // And the other way: everything the livemix node can hand out reads as
        // no device at all, which is what `main_slot` is enforcing at the point
        // the ids are allocated.
        assert_eq!(device_of(0), None);
        assert_eq!(device_of(DEVICE_BASE - 1), None);
        assert!(Bridge::main_slot(PortId::new(0)).is_ok());
        assert!(Bridge::main_slot(PortId::new(DEVICE_BASE as u32 - 1)).is_ok());
        assert!(Bridge::main_slot(PortId::new(DEVICE_BASE as u32)).is_err());
    }

    /// A slot is what `Processor::inputs` is indexed by *and walked over* every
    /// cycle, so a run of them that grew instead of reusing would be a hole
    /// looked at and skipped for as long as livemix ran.
    #[test]
    fn slots_are_handed_back_out_rather_than_grown_past() {
        let mut slots = Slots::default();

        assert_eq!(slots.alloc(), 0);
        assert_eq!(slots.alloc(), 1);
        assert_eq!(slots.alloc(), 2);

        slots.release(1);
        assert_eq!(slots.alloc(), 1, "a freed slot is the next one out");

        assert_eq!(slots.alloc(), 3);
    }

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
    ///
    /// **And what it is called says whose it is.** A row called *Talkback* among
    /// a machine's sound cards says nothing about where it came from or what
    /// turns it off, so the mixer's name follows the strip's — the strip's
    /// first, because that is what the hand that made it is looking for.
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

        assert_eq!(named("Talkback"), "Talkback (livemix)");
        assert!(
            !named("").starts_with(" ("),
            "a channel nobody has named still needs one in a device list"
        );

        // And the width it publishes is the strip's, which is what makes a
        // stereo channel arrive as one device rather than two.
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

    /// **The identifier is the mixer's name and the strip's**, folded to what a
    /// device name is spelled with everywhere else on the machine.
    ///
    /// It is what a patchbay row, a `pactl` listing and a stored default are all
    /// keyed on, so it has to say livemix — and it has to stay a name rather
    /// than becoming a description, which is why the spaces and punctuation a
    /// strip may be called by do not survive it.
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

        // A name that is nothing but punctuation folds away to nothing, and a
        // device called `livemix.` is one nothing can be aimed at — two of them
        // are the same device twice.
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
            .find(|(key, _)| *key == prop::DEVICE_ICON_NAME.as_str())
            .map(|(_, value)| value)
        };

        assert_eq!(icon(Some("livemix")).as_deref(), Some("livemix"));
        assert_eq!(icon(None), None);
    }

    /// **A device is on the mixer's clock, and one constant is what says so.**
    ///
    /// Only half of this is reachable from a test: the livemix node's own
    /// properties are built where it is created. What makes the two agree is
    /// that neither spells the group out — both name `LIVEMIX_GROUP` — so what
    /// is worth standing over is that a device names it at all. A device that
    /// quietly dropped this would elect a driver of its own, and the failure is
    /// not a broken build or a silent port, it is a click every few minutes.
    #[test]
    fn a_device_is_scheduled_with_the_mixer() {
        let props = device_props(
            ApiPortId::new(3),
            Direction::Input,
            "call",
            Kind::Mono,
            None,
        );

        assert!(props.contains(&(prop::NODE_GROUP.as_str(), LIVEMIX_GROUP.to_owned())));
    }

    /// **A device is scheduled the way the mixer is**, and for a sharper reason
    /// than the group: the two hand blocks to each other through
    /// `Device::scratch`.
    ///
    /// The same half of it is reachable as above — the mixer's own properties
    /// are built where it is created — so what is stood over here is that a
    /// device asks for async scheduling at all. Dropped, the driver holds the
    /// device to a per-cycle deadline and lets the mixer float, the two meet in
    /// the scratch with no fixed phase, and the failure is again not a broken
    /// build but a crackle on whatever is listening.
    #[test]
    fn a_device_is_scheduled_the_way_the_mixer_is() {
        let props = device_props(
            ApiPortId::new(3),
            Direction::Output,
            "monitors",
            Kind::Stereo,
            None,
        );

        assert!(props.contains(&(prop::NODE_ASYNC.as_str(), "true".to_owned())));
    }

    /// The scratch is provisioned on the control plane, so a cycle only ever
    /// writes into capacity it already has — the rule the whole audio thread
    /// hangs off, applied to the one buffer this feature adds.
    #[test]
    fn a_devices_scratch_is_provisioned_for_the_longest_cycle() {
        let mut handoff = Handoff::default();

        handoff.resize(2);

        assert_eq!(handoff.channels(), 2);
        assert_eq!(handoff.capacity(), crate::MAX_BLOCK_FRAMES);
        assert_eq!(handoff.blocks.len(), 2 * HANDOFF_DEPTH);

        for block in &handoff.blocks {
            assert_eq!(block.len(), crate::MAX_BLOCK_FRAMES);
        }

        // Narrowing drops a channel; widening again finds the blocks it left
        // behind already the right length rather than growing one in a cycle.
        handoff.resize(1);
        assert_eq!(handoff.channels(), 1);
        assert_eq!(handoff.blocks.len(), HANDOFF_DEPTH);

        handoff.resize(2);
        assert_eq!(handoff.channels(), 2);
        assert_eq!(handoff.blocks.len(), 2 * HANDOFF_DEPTH);

        for block in &handoff.blocks {
            assert_eq!(block.len(), crate::MAX_BLOCK_FRAMES);
        }
    }

    /// Write one block, read one block: the shape both sides keep when the two
    /// nodes are woken in step, which is every cycle that goes right.
    #[test]
    fn a_block_crosses_the_handoff_whole() {
        let mut handoff = Handoff::default();
        handoff.resize(1);

        for round in 0..4u8 {
            assert!(handoff.begin_write());
            handoff.set_frames(3);
            handoff.write_block(0).unwrap()[..3].copy_from_slice(&[f32::from(round); 3]);
            handoff.commit();

            assert!(handoff.begin_read());
            assert_eq!(handoff.read_block(0), &[f32::from(round); 3]);
            handoff.commit();
        }
    }

    /// **The whole reason this is a ring.** The two nodes are not linked, so
    /// either can run twice before the other runs once when their wakeups slip a
    /// cycle apart. Both blocks are held, and both come out, in order — where one
    /// slot would have had to drop or repeat one, which is a click.
    #[test]
    fn two_writes_before_a_read_both_survive() {
        let mut handoff = Handoff::default();
        handoff.resize(1);

        for value in [1.0, 2.0] {
            assert!(handoff.begin_write());
            handoff.set_frames(2);
            handoff.write_block(0).unwrap()[..2].copy_from_slice(&[value; 2]);
            handoff.commit();
        }

        for value in [1.0, 2.0] {
            assert!(handoff.begin_read());
            assert_eq!(handoff.read_block(0), &[value; 2]);
            handoff.commit();
        }
    }

    /// Past the depth there is nowhere left to put a block, and the *oldest*
    /// goes: it is the one that has been waiting, so dropping it is what keeps
    /// the delay from growing. Said out loud by `begin_write` rather than done
    /// quietly, because it is an xrun and is counted as one.
    #[test]
    fn a_third_write_drops_the_oldest_and_says_so() {
        let mut handoff = Handoff::default();
        handoff.resize(1);

        for value in [1.0, 2.0] {
            assert!(handoff.begin_write());
            handoff.set_frames(1);
            handoff.write_block(0).unwrap()[0] = value;
            handoff.commit();
        }

        assert!(!handoff.begin_write());
        handoff.set_frames(1);
        handoff.write_block(0).unwrap()[0] = 3.0;
        handoff.commit();

        // The oldest went; the two most recent are here, still in order.
        assert!(handoff.begin_read());
        assert_eq!(handoff.read_block(0), &[2.0]);
        handoff.commit();

        assert!(handoff.begin_read());
        assert_eq!(handoff.read_block(0), &[3.0]);
        handoff.commit();
    }

    /// A read with nothing to read is a cycle the far side has not produced for.
    /// It answers no and yields an empty block, so the caller carries silence
    /// rather than handing out the last one a second time.
    #[test]
    fn a_read_with_nothing_behind_it_is_silence_and_says_so() {
        let mut handoff = Handoff::default();
        handoff.resize(1);

        assert!(!handoff.begin_read());
        assert!(handoff.read_block(0).is_empty());
        handoff.commit();

        assert!(handoff.begin_write());
        handoff.set_frames(1);
        handoff.write_block(0).unwrap()[0] = 7.0;
        handoff.commit();

        assert!(handoff.begin_read());
        assert_eq!(handoff.read_block(0), &[7.0]);
        handoff.commit();

        // And it is gone rather than held: a block crosses once.
        assert!(!handoff.begin_read());
        assert!(handoff.read_block(0).is_empty());
    }

    /// A cycle claims a block for every device before it knows which ones the
    /// mix will reach. One nothing wrote into is given back rather than handed
    /// on: committing it would hand the far side whatever that slot held last
    /// time, which is the repeated block the ring exists to end.
    #[test]
    fn a_claim_nothing_wrote_is_given_back() {
        let mut handoff = Handoff::default();
        handoff.resize(1);

        assert!(handoff.begin_write());
        handoff.set_frames(1);
        handoff.write_block(0).unwrap()[0] = 5.0;
        handoff.commit();

        // Claimed and let go without a single channel being written.
        assert!(handoff.begin_write());
        handoff.commit();

        assert!(handoff.begin_read());
        assert_eq!(handoff.read_block(0), &[5.0]);
        handoff.commit();

        // And nothing behind it: the empty claim added no block.
        assert!(!handoff.begin_read());
    }

    /// Every channel of one block is claimed and let go together, since a
    /// stereo device is one block and not two.
    #[test]
    fn a_blocks_channels_cross_together() {
        let mut handoff = Handoff::default();
        handoff.resize(2);

        assert!(handoff.begin_write());
        handoff.set_frames(1);
        handoff.write_block(0).unwrap()[0] = -1.0;
        handoff.write_block(1).unwrap()[0] = 1.0;
        handoff.commit();

        assert!(handoff.begin_read());
        assert_eq!(handoff.read_block(0), &[-1.0]);
        assert_eq!(handoff.read_block(1), &[1.0]);
        handoff.commit();

        assert!(!handoff.begin_read());
    }
}
