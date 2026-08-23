use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem::{self, MaybeUninit};
use std::os::fd::AsRawFd;
use std::ptr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
// `client::PortId` (a pipewire buffer/port index) and the api port identifier
// share the bare `Id` name, so the api one is aliased here.
use api::{
    ChainHost, ChannelMap, GraphLinkId, Insertion, Kind, PluginId, PortId as ApiPortId, TrackId,
    TrackTarget, Value,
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
    AtomicState, AtomicTrack, ClientEvent, Health, SharedState, State, Timings,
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
    /// `None` for a port of a device's own node: those carry a block between
    /// that node's two sides and are no part of the mix, where the port the
    /// strip is actually mixed through has stayed on the livemix node all along.
    fn transport_index(&self, node: ClientNodeId, local: PortId) -> Option<PortIndex> {
        if self.device_for_node(node).is_some() {
            return None;
        }

        Some(PortIndex::new(local.index() as u32))
    }

    /// The slots for one side of the graph.
    #[inline]
    fn slots(&mut self, direction: Direction) -> &mut Slots {
        match direction {
            Direction::Input => &mut self.input_slots,
            Direction::Output => &mut self.output_slots,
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

        // Its ports are built by the pass that called this, and the links to
        // them once the registry has answered with their globals; see
        // `Bridge::reconcile_device_links`.
        self.graph.dirty = true;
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

    /// Answer a session manager that has just configured this device.
    ///
    /// **This is the other half of advertising `EnumPortConfig`.** Saying a node
    /// *can* be configured is a promise that it will say so when it has been:
    /// WirePlumber's `si-audio-adapter` reads `EnumFormat`, picks a layout,
    /// writes `PortConfig` — and then waits for the node to restate what is now
    /// in force before it will build a session item for it. livemix advertised
    /// the first half and dropped the write on the floor (`SetNodeParam` was
    /// matched for `Props` alone), so the item was never configured, nothing was
    /// ever linked to the device, and the failed configure took WirePlumber's
    /// whole routing pass with it — every application on the machine, not just
    /// this strip, stopped being able to start or resume playback.
    ///
    /// Nothing is *applied*, and that is not a shortcut: a strip's width and
    /// rate are livemix's own, `dsp` is the only mode offered, and the ports are
    /// already standing in exactly that shape. What was asked for is what is
    /// already the case, so the answer is to restate it — through
    /// [`Bridge::publish_device_format`], which is the one writer of these three
    /// params and whose `set` bumps `SPA_PARAM_INFO_SERIAL`. Without that serial
    /// the restatement is a message nobody is told to read.
    ///
    /// **The answer it waits for is new ports, not a new param.** Restating
    /// `PortConfig` is not enough and neither is any acknowledgement livemix
    /// could invent: `si_audio_adapter_set_ports_format` stores its transition,
    /// writes the param, and its own comment says *"the task finishes with new
    /// ports being emitted -> on_node_ports_changed"*. The skip-without-waiting
    /// path compares the request against WirePlumber's **own** cached mode and
    /// format, which are empty on a freshly made item, so a first configure
    /// always waits. A node whose ports never move never finishes it.
    ///
    /// So the ports are torn down and built again. That is not a trick to
    /// produce a signal — it is what an adapter genuinely does when it is
    /// reconfigured, and it is safe here because the manager suspends the node
    /// before writing the param. Only the **desktop-facing** side is rebuilt:
    /// the auxiliaries are livemix's own wiring to the mixer, no session manager
    /// has an opinion about them, and taking them down would drop the internal
    /// links for nothing.
    ///
    /// Each port keeps the name and channel it had, so what the desktop draws
    /// does not flicker; only the identity the graph knows it by is new, which
    /// is precisely the part that has to change to be noticed.
    fn apply_device_config(&mut self, node_id: ClientNodeId, stream: &mut Stream) -> Result<()> {
        let Some(index) = self.device_for_node(node_id) else {
            return Ok(());
        };

        let Some(device) = self.devices.get(index).and_then(Option::as_ref) else {
            return Ok(());
        };

        let direction = device.direction;
        let channels = device.channels.clone();
        let rate = device.format.map_or(WANTED_DEFAULT_RATE, |(rate, _)| rate);

        // A device whose ports are not built yet has nothing to re-emit; the
        // pass that builds them is itself the change the manager is waiting for.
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

        // **The new ports are made before the old ones are taken away**, and the
        // order is the whole of whether this works. `Ports::remove` queues an id
        // for destruction *and* hands it straight back to `Ports::insert` to be
        // used again — so removing first gave the replacement the very id that
        // was about to be destroyed, and the destroy won: the node was left a
        // sink with no input ports at all, which is what WirePlumber then
        // reported as "Failed to create links because of wrong ports". Building
        // first leaves the recycler empty, so each replacement is a genuinely new
        // port — which is also exactly the change the manager is waiting to see.
        for &local in &channels {
            // Carried off the old port before it goes, so the new one is the
            // same channel of the same strip by every name a peer reads.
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

            add_port_params(port, rate)?;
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
    /// **The links go first, by name rather than by implication.** Destroying
    /// the node takes its ports with it and the server drops the links that
    /// named them, but the handles on this side would be left behind pointing at
    /// objects that no longer exist — and a handle nothing can destroy is one
    /// this bridge would go on believing in.
    ///
    /// The livemix node's own port is untouched: it never moved, and the strip
    /// goes back to being an ordinary port with nothing hanging off it.
    fn drop_device(&mut self, index: usize, stream: &mut Stream) -> Result<()> {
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
    ///
    /// **Two ports per channel, facing opposite ways.** The desktop-facing one
    /// is what the media class promises — a sink's input, a source's output —
    /// and the auxiliary one is what the link to the livemix node is made
    /// against. They are built and dropped together, so a channel is never half
    /// a crossing.
    ///
    /// Names go on the desktop-facing side alone: those are the rows a patchbay
    /// draws under the device, where an auxiliary port is livemix's own wiring
    /// and is named after the port it carries rather than dressed up as a
    /// channel somebody might connect to.
    fn sync_device_ports(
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

        // Narrowing takes the link down first: it names a port that is about to
        // stop existing, and a link outliving its port is a handle pointing at
        // nothing.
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
                .insert(prop::FORMAT_DSP, "32 bit float mono audio");
            add_port_params(port, rate)?;
            let local = port.id;

            let aux = node.ports.insert(aux_direction)?;
            aux.props
                .insert(prop::FORMAT_DSP, "32 bit float mono audio");
            add_port_params(aux, rate)?;
            let aux_local = aux.id;

            let Some(device) = self.device_mut(index) else {
                break;
            };

            device.channels.push(local);
            device.aux.push(aux_local);
            device.links.push(None);
            changed = true;

            tracing::debug!(?id, ?local, ?aux_local, "Built a device channel");

            // A port that has just appeared has no global yet, so the link it
            // wants is asked for by the reconcile pass rather than here.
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
            let (name, audio_channel) = channel_props(&p.name, p.channel, p.kind, channel);
            let port = node.ports.get_mut(direction, local)?;
            changed |= port.props.insert(prop::PORT_NAME, &name);
            changed |= port.props.insert(prop::PORT_ALIAS, &name);
            changed |= port.props.insert(prop::AUDIO_CHANNEL, audio_channel);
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
    ///
    /// **A device node is the strip's public face, and an external link belongs
    /// on it.** The port on the livemix node is livemix's own wiring once a
    /// device stands beside it — it is what the auxiliary port is linked to, and
    /// nothing else should be attaching there. Wiring both would be the same
    /// audio arriving twice on the way in, and on the way out a peer taking the
    /// mix straight from the mixer while the device it was told to use carried
    /// the same block a second time.
    ///
    /// The direction never changes: a device's desktop-facing ports face the
    /// same way the strip does, which is what its media class promises.
    ///
    /// **Three answers, not two.** A channel a rule names that the port does not
    /// have is [`Endpoint::Absent`] — a real answer, and the one that lets a
    /// narrowed port take its links down while keeping the rules that put them
    /// up. An end that is merely *not resolved yet* is [`Endpoint::Pending`],
    /// and the two must not be confused: reading a pending end as an absent one
    /// tears the links down and answers the question, so nothing ever asks
    /// again. That is a rule that applies or does not depending on what the
    /// registry had answered by the time the first pass ran.
    fn strip_endpoint(
        &self,
        port: ApiPortId,
        channel: usize,
        node_id: ClientNodeId,
        stream: &Stream,
    ) -> Endpoint {
        let Some(mapping) = self.to_port.get(&port) else {
            return Endpoint::Pending;
        };

        let (node, local) = match mapping.device.and_then(|index| self.device(index)) {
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

    /// Every strip channel that has a port out in the graph, by the global id of
    /// that port.
    ///
    /// [`Bridge::strip_endpoint`] read backwards, and built by calling it rather
    /// than by walking the mappings a second way: a rule's own end and the end a
    /// foreign link is found to land on are then the same answer by
    /// construction, device nodes and all. A channel still waiting on the
    /// registry simply is not in here, which is the same "nothing to say yet"
    /// its forward answer is.
    fn strip_endpoints(
        &self,
        node_id: ClientNodeId,
        stream: &Stream,
    ) -> HashMap<GlobalId, (ApiPortId, u32)> {
        let mut by_global = HashMap::new();

        for (&port, mapping) in &self.to_port {
            let channels = match mapping.device.and_then(|index| self.device(index)) {
                Some(device) => device.channels.len(),
                None => mapping.channels.len(),
            };

            for channel in 0..channels {
                if let Endpoint::At(_, own) = self.strip_endpoint(port, channel, node_id, stream) {
                    by_global.insert(own, (port, channel as u32));
                }
            }
        }

        by_global
    }

    /// Tell shared state which links onto livemix's ports are somebody else's.
    ///
    /// **A link is foreign when livemix did not ask for it.** Its own — a rule's
    /// links and a device's internal wiring alike — are known by their globals
    /// (`Stream::is_own_graph_link`), and reporting one here would draw a cell
    /// livemix had already ticked as something unadopted standing beside it.
    ///
    /// A link with a livemix port at *both* ends is livemix's own wiring by
    /// definition and is skipped whoever made it: the far end has to be a port
    /// the patchbay actually draws a row for, which is what `ports_seen`
    /// answers, so a link to a node this build filtered out of the graph cannot
    /// produce a tick with nowhere to sit.
    fn publish_foreign_links(
        &mut self,
        client: &SharedClient,
        node_id: ClientNodeId,
        stream: &Stream,
    ) {
        let endpoints = self.strip_endpoints(node_id, stream);
        let mut links = Vec::new();

        for connection in stream.graph_connections() {
            if stream.is_own_graph_link(connection.id) {
                continue;
            }

            for (own, peer) in [
                (connection.output_port, connection.input_port),
                (connection.input_port, connection.output_port),
            ] {
                let Some(&(port, channel)) = endpoints.get(&own) else {
                    continue;
                };

                let peer = api::GlobalId::new(peer.get());

                if !self.graph.ports_seen.contains_key(&peer) {
                    continue;
                }

                links.push(api::ForeignLink {
                    id: api::GlobalId::new(connection.id.get()),
                    port,
                    channel,
                    peer,
                });
            }
        }

        // Stable order, so an unmoved graph produces one comparison and no
        // event.
        links.sort_by_key(|l| (l.port, l.channel, l.peer, l.id));
        client.shared().set_foreign_links(links);
    }

    /// The foreign links joining one strip channel to one graph port, by the
    /// global id each of them is taken down by.
    ///
    /// Answered from the stream rather than from what was last published,
    /// because the two are asked at different moments: this runs inside the
    /// reconcile pass, before anything has been published for it.
    fn foreign_links_joining(
        &self,
        stream: &Stream,
        own: GlobalId,
        peer: GlobalId,
    ) -> Vec<GlobalId> {
        stream
            .graph_connections()
            .filter(|c| !stream.is_own_graph_link(c.id) && c.joins(own, peer))
            .map(|c| c.id)
            .collect()
    }

    /// Make the link each of a device's auxiliary ports wants to the livemix
    /// port it stands beside, for every one that does not have it yet.
    ///
    /// **Asked again whenever the graph moves rather than once when the port is
    /// built**, because a link names its ends by *global* id and a global is
    /// something the registry answers with a moment later. Until both ends have
    /// one there is nothing to ask for, and the pass simply comes back.
    ///
    /// Which way the link points is the livemix port's direction, read the way
    /// the audio travels: into livemix from a sink's auxiliary output, out of
    /// livemix into a source's auxiliary input.
    fn reconcile_device_links(&mut self, node_id: ClientNodeId, stream: &mut Stream) -> Result<()> {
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

            // What is still missing, resolved to globals before anything is
            // created: the loop below hands the stream a mutable borrow, and
            // the device it was read from cannot be held across one.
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

                // Either end may still be waiting for the registry to name it,
                // and there is nothing to ask for until both have been.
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
                    // Into livemix: the device hands on what the desktop played
                    // into it.
                    Direction::Input => {
                        stream.create_graph_link(device_node, aux_global, main_node, main_global)?
                    }
                    // Out of livemix: the mixer hands the device what the
                    // desktop is about to capture.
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

/// How often the scheduling diagnostic says where every node stands, once it
/// has been switched on. See `AudioBackend::run`.
const SCHEDULE_REPORT: Duration = Duration::from_secs(1);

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
    let description = if port_name.is_empty() {
        format!("{port}")
    } else {
        port_name.to_string()
    };

    let mut props = vec![
        (prop::NODE_NAME.as_str(), device_node_name(port, port_name)),
        (prop::NODE_DESCRIPTION.as_str(), description),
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
        // **Not `node.async`, deliberately.** Async sets
        // `PW_NODE_ACTIVATION_FLAG_ASYNC`, which takes a node out of the
        // `pending` count the driver waits on (`impl-node.c`) — it is an
        // exemption from the cycle's deadline, and the price of it is that
        // nothing guarantees the node runs *once* per cycle. The mixer earns
        // that exemption: it runs a whole desk of plugins and must be allowed to
        // be late rather than take the graph down with it. A device node does
        // one memcpy per channel and can always make its deadline, so the
        // exemption buys it nothing and costs it the only thing that matters
        // here — the buffer a link hands over alternates by cycle parity, so a
        // node that slips a cycle reads the slot it read last time or skips one,
        // which is a repeated or missing block in the middle of a stream.
        //
        // **No `node.group`.** It said "schedule this with the mixer", which was
        // the only way to say so while the two were joined by nothing PipeWire
        // could see. They are joined by a link now, and a link is what puts two
        // nodes on one driver — properly, and only the two of them. The group
        // did it by main force: everything naming it was pulled onto one driver,
        // *including whatever a device happened to be linked to*, so a bluetooth
        // sink livemix fed ended up clocked by whichever card the mixer had its
        // inputs on.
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
    ///
    /// The livemix node's own local port id, whether or not the strip also
    /// stands as a device: the port never moves, which is the whole of what
    /// makes the switch an ordinary edit.
    #[inline]
    fn index(&self, channel: usize) -> Option<PortIndex> {
        Some(PortIndex::new(self.channels.get(channel)?.index() as u32))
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

/// One livemix port standing in the graph as a node of its own.
///
/// **The node is an adapter hanging off the livemix node, not a replacement for
/// one of its ports.** It carries the media class a desktop's device list is
/// built from, which is the whole reason it exists, and it is wired to the
/// mixer by an ordinary PipeWire link: the port keeps its place on the livemix
/// node exactly as it always had, and this node gains an *auxiliary* port
/// facing it per channel.
///
/// **That link is what makes the scheduling somebody else's problem.** A node's
/// activation is only signalled once everything it depends on has finished
/// (`trigger_target_v1`), and a link is how a dependency is stated — so with one
/// here PipeWire runs the mixer and this node in the order the audio travels,
/// and hands the block between them through buffers it owns. Livemix hid that
/// edge behind a scratch buffer once, and every one of the questions that
/// followed — which node to run first, whether a block had already been carried,
/// what to do when the two came a cycle apart — was this one, asked in a place
/// that could only ever guess at the answer.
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
    /// The ports the *desktop* reaches, in channel order: a sink's inputs, a
    /// source's outputs. These are what the media class promises, and they face
    /// the same way the livemix port does.
    channels: Vec<PortId>,
    /// The ports facing *livemix*, in channel order, one per entry of
    /// `channels` and on the opposite side of this node.
    ///
    /// A sink takes from the desktop and hands on to the mixer, so its auxiliary
    /// ports are outputs; a source is the same sentence backwards. What crosses
    /// between them is `process_device`, which is now the whole of what a device
    /// does in a cycle.
    aux: Vec<PortId>,
    /// The link joining each auxiliary port to the livemix node's own port for
    /// that channel, once there is one.
    ///
    /// `None` for a channel whose link has not been made yet: a link is asked
    /// for by *global* id and a global arrives from the registry some time after
    /// the port does, so this is filled in by `reconcile_device_links` as the
    /// answers come back rather than at the moment the port is built.
    links: Vec<Option<GraphLinkObjectId>>,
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
    /// Which way this node's *auxiliary* ports face, which is the opposite of
    /// the livemix port it stands for: a sink hands on what it was given, and a
    /// source is handed what it passes out.
    #[inline]
    fn aux_direction(&self) -> Direction {
        match self.direction {
            Direction::Input => Direction::Output,
            Direction::Output => Direction::Input,
        }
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
                // counters, so identifying each peer would hash on the audio
                // thread for nobody to read — unless the scheduling diagnostic
                // is on, which is the one case where *which* peer refused a
                // wakeup is the whole answer. See `AudioBackend::run`.
                stats: if tracing::enabled!(target: "livemix::schedule", tracing::Level::DEBUG) {
                    Stats::with_capacity(POLL_EVENTS)
                } else {
                    Stats::counters_only()
                },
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

        // **A stalled graph is silent, and a diagnostic that waits for a wakeup
        // would stall with it.** So switching this on is also what bounds the
        // wait below: run with `RUST_LOG=livemix::schedule=debug` and every node
        // livemix owns says once a second where it stands — its status, what it
        // is still waiting for, and the same for every peer it is expected to
        // wake. A graph that has stopped is a set of numbers that have stopped
        // with it, and the node whose `pending` never reaches zero is the one
        // holding the cycle.
        //
        // Asked once: a filter is a fact about how the process was started.
        let diagnose = tracing::enabled!(target: "livemix::schedule", tracing::Level::DEBUG);
        let mut report_at = Instant::now();

        loop {
            self.run_stream(&mut alloc)?;

            // Say where every device's fader is, if it has moved. Here rather
            // than on an event because there is no event to hang it on: gain and
            // mute are knob-rate, so the surface writes the lock-free cell and
            // coalesces behind a dirty flag, and nothing wakes this thread for
            // them. See `Bridge::sync_device_props`, which is two loads per
            // device when nothing has moved.
            self.bridge.sync_device_props(&mut self.stream)?;

            // Bounded only while the diagnostic is on, and by exactly its
            // period, so an idle desk still reports and a busy one is not woken
            // for it.
            self.n = self.poll.poll(
                &mut self.events,
                if diagnose {
                    SCHEDULE_REPORT.as_millis() as i32
                } else {
                    -1
                },
            )?;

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

            // After the sweep, so what is reported is the state the cycle
            // actually ended in rather than whatever it was mid-drain.
            if diagnose {
                let now = Instant::now();

                if now >= report_at {
                    report_at = now + SCHEDULE_REPORT;
                    self.stream.report_scheduling();
                    self.bridge.stats.report();
                }
            }
        }
    }

    /// One cycle of the mixer itself: the whole of `read_inputs` through
    /// `write_outputs`, and what it reports about how long that took.
    fn process_main(&mut self, node: ClientNodeId, alloc: &mut bumpalo::Bump) -> Result<()> {
        let node = self.stream.node(node)?;
        alloc.reset();

        let mut transport = PipeWire::new(node, &mut self.bridge.stats, alloc);

        self.inner
            .process(alloc, &mut transport)
            .context("Processing node")?;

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
    /// **This is the whole of what a device does**: one pass carrying each
    /// channel from the side the desktop reaches to the side livemix is linked
    /// to, or back. No fader, no meter, no chain — everything a strip *is*
    /// happens on the mixer's own cycle, where it always did, against exactly
    /// the same slot.
    ///
    /// Which way the copy goes is the direction, and it reads backwards until it
    /// is said out loud: a livemix **input** is an `Audio/Sink`, so applications
    /// play into its input ports and this hands what arrived on to the auxiliary
    /// outputs the mixer is linked to; an **output** is an `Audio/Source`, and
    /// this carries what the mixer left on the auxiliary inputs out to the ports
    /// the desktop captures from.
    ///
    /// **A cycle that was claimed is settled whatever happens in it, and that is
    /// not a nicety.** A device node is *not* async, so the driver counts it in
    /// the `pending` it waits on and everything linked to it counts it in
    /// `required` — a claimed cycle that returns without `end_process` is a
    /// counter that never reaches zero and a graph that never completes. So
    /// every early return below is after the claim and goes through it.
    ///
    /// The mirror rule is that a cycle we were *not* triggered for is not ours
    /// to end either; see [`ClientNode::end_process`], which is where both
    /// halves are written down.
    fn process_device(&mut self, node_id: ClientNodeId) -> Result<()> {
        // **A wakeup that outlived its node is spent, not fatal.** The wakeup is
        // noticed on one pass and processed on the next, so a device switched
        // off in between leaves one behind naming nothing — and refusing it here
        // ended the audio thread, which is the whole desk rather than the one
        // channel that was turned off. Same reasoning as `Op::NodeUpdate`.
        let Ok(node) = self.stream.node(node_id) else {
            tracing::trace!(?node_id, "Cycle for a node that has gone");
            return Ok(());
        };

        // **A cycle we were not triggered for is not ours to run, or to end.**
        // The previous cycle's output buffers have not been recycled, and the
        // status belongs to whoever *is* running this cycle — writing to it here
        // is how a wakeup gets eaten. Word for word the head of `process_node`
        // in `impl-node.c`, which returns without touching anything; see
        // `ClientNode::end_process` for what happens to a sync node that does.
        if !node.start_process(&mut self.bridge.stats)? {
            return Ok(());
        }

        // A node whose device has gone. Its own removal is on the way, but until
        // it lands the graph is still triggering this node and still waiting on
        // it — so the cycle is claimed above and settled here with nothing in
        // it, rather than dropped. This is a device node's version of what
        // PipeWire does for a node scheduled after it stopped being active: run
        // nothing, signal the peers anyway.
        let Some(index) = self.bridge.device_for_node(node_id) else {
            node.end_process(&mut self.bridge.stats)?;
            return Ok(());
        };

        let cycle = node.clock().map_or(0, |clock| clock.cycle);
        let duration = node.clock().map_or(0, |clock| clock.duration as usize);

        // **A device's cycle is counted like the mixer's.** Everything below can
        // fail the way a cycle of the mix can — no free buffer to write into,
        // nothing ready to read, a block that is not a whole cycle long — and
        // every one of those is heard rather than seen. Left uncounted (which
        // they were) a device could drop or repeat a block on every cycle while
        // the DSP panel, the status badge and the tray all read clean, because
        // all three are fed from `Processor::window` and nothing outside the
        // mixer's own callback was writing to it.
        //
        // The counters are the mixer's, deliberately: what happens here *is* an
        // output xrun and an input xrun, and giving a device its own vocabulary
        // for the same faults would be two names for one thing.
        let mut health = Health::default();
        let mut peers = false;
        let mut device_port = None;

        if let Some(device) = self.bridge.devices[index].as_ref() {
            // **A node reads its input ports and writes its output ports**,
            // whichever way round the device is; what the direction decides is
            // which of its two sets is which. A sink is handed audio by the
            // desktop and passes it to the mixer, so it reads the desktop-facing
            // ports; a source is the same sentence backwards and reads the
            // auxiliaries the mixer feeds.
            let (sources, sinks) = match device.direction {
                Direction::Input => (&device.channels, &device.aux),
                Direction::Output => (&device.aux, &device.channels),
            };

            device_port = Some(device.port);

            for (&source, &sink) in sources.iter().zip(sinks) {
                peers |= cross_channel(node, source, sink, cycle, duration, &mut health);
            }
        }

        if let Some(device) = self.bridge.devices[index].as_mut() {
            device.peers = peers;
        }

        node.end_process(&mut self.bridge.stats)?;

        // **Named in the log as well as counted**, because the window they are
        // folded into is the whole desk's: a climbing `input_xruns` says
        // *something* is starving without saying whether it was a strip or one
        // of these. Only written when something actually went wrong, so a desk
        // running clean says nothing at all.
        if !health.is_clean() {
            tracing::debug!(port = ?device_port, ?health, "Device cycle faulted");
        }

        // Folded into the same window the mixer reports through, so a device
        // that is glitching shows up in the DSP panel, the status badge and the
        // tray exactly as a glitching mix does.
        self.inner.window.merge(&health);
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
                        // **`Props` is a device's claim, not every node's.** It
                        // is marked writable by `publish_device_props`, which is
                        // the one place that also *answers* a write. Claiming it
                        // here marked the mixer's own node writable too — an
                        // `Audio/Duplex` telling the desktop it would take a
                        // volume and then dropping it, since `apply_device_props`
                        // has nothing to aim a strip's fader at for a node that
                        // stands for the whole desk.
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
                // **A device's node has a cycle of its own**, and it is not
                // the mixer's: all it does is carry a block between its own two
                // sides. Which of them runs first is the graph's business now
                // that a link states the dependency, so there is nothing to
                // order here.
                StreamEvent::Process(node) if Some(node) != self.current_node => {
                    self.process_device(node)?;
                }
                StreamEvent::Process(node) => {
                    self.process_main(node, alloc)?;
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
                // **A session manager configuring the device**, and `PortConfig`
                // alone is the write that asks for an answer. `Format` arrives
                // just before it and is a statement about the node rather than a
                // question about its ports — answering that one too rebuilt the
                // ports twice per configure, and the second rebuild pulled the
                // ports out from under the adapter that had just resolved them
                // ("Failed to create links because of wrong ports"). See
                // `Bridge::apply_device_config`.
                StreamEvent::SetNodeParam(SetNodeParamEvent {
                    node_id,
                    param: id::Param::PORT_CONFIG,
                    ..
                }) => {
                    self.bridge.apply_device_config(node_id, &mut self.stream)?;
                }
                // Anything else the server writes is stored by the stream and
                // needs no answer; logged so the next one that does need an
                // answer is not silent for as long as `PortConfig` was.
                StreamEvent::SetNodeParam(SetNodeParamEvent { node_id, param, .. }) => {
                    tracing::debug!(target: "livemix::device", ?node_id, ?param, "Unhandled node param");
                }
                StreamEvent::GraphNodeAdded(_)
                | StreamEvent::GraphNodeRemoved(_)
                | StreamEvent::GraphPortAdded(_)
                | StreamEvent::GraphPortRemoved(_)
                // A link appearing or going is what the patchbay's third state
                // is read off, and what a rule already in force has to be
                // applied over — so it dirties the pass like any other move of
                // the graph.
                | StreamEvent::GraphConnectionAdded(_)
                | StreamEvent::GraphConnectionRemoved(_) => {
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
                StreamEvent::GraphLinkFailed { object, error } => {
                    self.bridge.note_graph_link_failed(object, &error);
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
                // **Nothing the server says is dropped without saying so.** This
                // arm is where `PortConfig` sat for as long as a device node has
                // existed: the write arrived, was stored, and answered nobody,
                // and the only way to find it was to read WirePlumber's source
                // against a live graph. A silent catch-all is what made that
                // cost hours; a named one makes the next gap a `grep`.
                ev => {
                    tracing::debug!(?ev, "Unhandled stream event");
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

/// Where one end of a rule's link attaches, or why it does not.
///
/// **Not there and not yet are different answers**, and the whole of why this
/// is three variants rather than an `Option`: a channel a rule names that the
/// port no longer has is a settled answer and its links come down, where an id
/// the registry has not yet handed over is no answer at all and the links must
/// be left exactly as they are until it has. Read as one, a rule reconciled a
/// moment too early takes its own links down and never puts them back.
enum Endpoint {
    /// Both globals resolved: the node, and the port on it.
    At(GlobalId, GlobalId),
    /// The channel this names is not on the port. See
    /// `Bridge::strip_endpoint`.
    Absent,
    /// The graph has not answered with the ids yet.
    Pending,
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
        value: &Value,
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

                    // **Standing in the graph as a device is something added
                    // beside a port, never something done to it.** The livemix
                    // node's own ports are built below whether or not this strip
                    // is also a device, so the transport index the whole mixer is
                    // keyed on never moves and the switch is an ordinary,
                    // incremental edit like every other in this pass.
                    if mapping.device.is_some() != p.device {
                        if let Some(device) = mapping.device.take() {
                            self.drop_device(device, stream)?;
                        }

                        if p.device {
                            mapping.device = Some(self.open_device(id, direction, p, stream)?);
                        }
                    }

                    let mut host_changed = false;
                    let node = stream.node_mut(node_id)?;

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

                        mapping.channels.push(port.id);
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

                    // The livemix node is stated once at the end of the pass,
                    // since every event in this loop can touch it.
                    node_changed |= host_changed;

                    // **And the rules are asked again.**
                    //
                    // A rule's own end is resolved through `strip_endpoint`,
                    // which answers for a *channel of this port* — so a port
                    // that just widened has an end that did not exist a moment
                    // ago, and one that narrowed has lost one. Neither is a
                    // graph event and neither touches the desired set, so
                    // nothing else here dirties the reconciler: a stereo port
                    // taken to mono and back came up with its second channel
                    // unwired, holding a rule that named exactly what it should
                    // have been wired to. Whether it *is* wired is the
                    // reconciler's answer, and this is what asks for it.
                    //
                    // Coalesced like every other reason to reconcile, so an edit
                    // that touches a dozen ports still costs one pass.
                    self.graph.dirty = true;

                    // And the device beside it, which is a node of its own with
                    // its own two sets of ports to keep in step.
                    if let Some(index) = mapping.device {
                        if let Some(device) = self.device_mut(index) {
                            device.control = Some(p.control.clone());
                        }

                        self.sync_device_ports(index, p, rate, wanted, stream)?;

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

                    // The livemix node's own ports, which is where a strip's
                    // channels live whether or not it also stands as a device.
                    // A device's own ports go with the node itself, below.
                    {
                        let node = stream.node_mut(node_id)?;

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
                ClientEvent::PluginOutViewChanged {
                    client_id,
                    view_id,
                    host,
                    plugin_id,
                } => {
                    mixer.set_plugin_out_view(client_id, view_id, host, plugin_id);
                }
                ClientEvent::PluginOutViewRemoved { client_id, view_id } => {
                    mixer.remove_plugin_out_view(client_id, view_id);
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
                ClientEvent::GraphLinkUpdated(_, id) => {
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
                ClientEvent::GraphLinkRemoved(_, id) => {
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
                // **The same tear-down without the removal**, which is the whole
                // of what asking for a rule again means: the desired link stays
                // exactly as it is, and what goes is this backend's belief about
                // what it already wired for it. The next pass then asks the
                // daemon for every one of them afresh.
                //
                // This is what deleting a rule and writing it out again used to
                // be the only way to do, and why that was the workaround for a
                // link the daemon had refused: nothing else clears `created`.
                ClientEvent::GraphLinkReapplied(id) => {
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
                | ClientEvent::ForeignLinksChanged => {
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

    /// Record that a link we created has gone, so it is made again as soon as
    /// both of its ends are there to name.
    ///
    /// **A link livemix made is livemix's to keep.** The server tears one down
    /// when an endpoint disappears, and `pw-link -d` or a patchbay tears one
    /// down because somebody asked it to — and neither of those is a change to
    /// what livemix was told to wire, which is the rule (or the device switch)
    /// that asked for the link in the first place. Forgetting the handle here is
    /// the whole of the repair: the next reconciliation finds the slot empty and
    /// asks for the link again.
    fn note_graph_link_removed(&mut self, object: GraphLinkObjectId) {
        if let Some((glid, ext_port)) = self.graph.by_object.remove(&object) {
            if let Some(m) = self.graph.created.get_mut(&glid) {
                m.remove(&ext_port);
            }

            self.graph.dirty = true;
            return;
        }

        // A device's internal wiring is kept on the device rather than in
        // `by_object`, so it is searched for here. There is one slot per channel
        // of each device node, which is a handful of entries at most.
        for device in self.devices.iter_mut().flatten() {
            let found = device.links.iter().position(|&link| link == Some(object));

            let Some(slot) = found.and_then(|channel| device.links.get_mut(channel)) else {
                continue;
            };

            *slot = None;
            self.graph.dirty = true;

            tracing::debug!(
                port = ?device.port,
                ?object,
                "A device's link was removed from under it; relinking"
            );

            return;
        }
    }

    /// Record that a link we asked for was refused, so the next pass asks for
    /// it again rather than believing it already made one.
    ///
    /// **A refused link is a link that never was**, and nothing else will ever
    /// say so: `GraphLinkRemoved` reaches this bridge through the registry, and
    /// a link that never bound has no global for the registry to lose. So the
    /// slot stayed occupied for the life of the process, every later pass saw a
    /// link it believed it had already made, and the rule behind it stayed
    /// unapplied until somebody deleted and remade it — which is the one gesture
    /// that clears `created` (see `ClientEvent::GraphLinkRemoved`). That is
    /// exactly the shape of "the rule does nothing, even after a restart".
    ///
    /// **The reconciler is deliberately *not* dirtied.** The pass that asks
    /// again is scheduled by the world moving — a node appearing, a port
    /// changing width, a rule being edited, or the reapply button — because a
    /// link the daemon will refuse whatever happens would otherwise be asked
    /// for, refused, forgotten and asked for again as fast as the loop turns.
    fn note_graph_link_failed(&mut self, object: GraphLinkObjectId, error: &str) {
        let Some((glid, ext_port)) = self.graph.by_object.remove(&object) else {
            return;
        };

        if let Some(m) = self.graph.created.get_mut(&glid) {
            m.remove(&ext_port);
        }

        if self.graph.created.get(&glid).is_some_and(HashMap::is_empty) {
            self.graph.created.remove(&glid);
        }

        tracing::warn!(
            ?glid,
            ?ext_port,
            error,
            "The daemon refused a link a rule asked for; it will be asked for \
             again when the graph next moves"
        );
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

        // Livemix's own wiring, and it belongs here for the reason the rules'
        // links do: a link is asked for by global id, and this pass is what runs
        // again each time the registry answers with one.
        self.reconcile_device_links(node_id, stream)?;

        // Last, so what is published is the wiring left over once every rule has
        // taken the pairings it names: a link a rule has just been asked to
        // replace is not offered for adopting on the way out.
        self.publish_foreign_links(client, node_id, stream);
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
        // Every rule's own end is a port of the livemix node, so this is
        // Snapshot desired links so `created`/`by_object` can be mutated
        // freely.
        let wants = self
            .graph
            .desired
            .iter()
            .map(|(&id, want)| (id, want.clone()))
            .collect::<Vec<_>>();

        // Whether anything here is waiting on ids the registry has not answered
        // with yet, so the pass can ask to be run again. Coalesced into one flag
        // rather than a re-dirty per link: the pass is the whole desired set
        // either way.
        let mut pending = false;

        for (glid, want) in wants {
            // Our own end of the link, if it is enabled and the channel it
            // attaches to has been echoed by the registry yet.
            let own = match want.enabled {
                true => self.strip_endpoint(want.port, want.channel as usize, node_id, stream),
                false => Endpoint::Absent,
            };

            // **A link whose own end is not resolved yet is left exactly as it
            // is.** Tearing it down would be answering "where does this attach"
            // with "nowhere" on the strength of not having been told yet, and
            // the answer would stand: this pass runs only when something dirties
            // it, and an id arriving from the registry is not always something
            // that does.
            if let Endpoint::Pending = own {
                pending = true;
                continue;
            }

            // Every external port this link should currently connect to. Empty
            // when disabled, or when the channel it names is not on the port —
            // which is how a narrowed port takes its links down while keeping
            // the rules that put them up.
            let own = match own {
                Endpoint::At(node, port) => Some((node, port)),
                _ => None,
            };

            let matches = if own.is_some() {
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
                    // **A rule takes over the pairing it names.** Whatever
                    // somebody wired here by hand says the same thing the rule
                    // says, and two links carrying one signal into one port is
                    // that signal at twice the level — so the rule's link
                    // replaces it rather than standing beside it.
                    //
                    // Asked on every pass rather than only where a link is about
                    // to be made: a rule already in force is exactly the case
                    // where somebody wires the same pair again afterwards, and
                    // that link has to go the same way as the one that was there
                    // before the rule.
                    for id in self.foreign_links_joining(stream, own_port_global, ext_port_global) {
                        tracing::debug!(
                            ?glid,
                            ?id,
                            "Taking down a foreign link a rule now covers"
                        );

                        stream.destroy_graph_connection(id)?;
                    }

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

        // Something is still waiting on the registry, so this pass is owed
        // another. Set after the loop rather than inside it, so a whole pass is
        // asked for once however many links are waiting.
        if pending {
            self.graph.dirty = true;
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
    /// Buffers taken this cycle, indexed by [`Acquired`].
    ///
    /// Held here rather than by the mixer so `PortOutputBuffer`'s own recycling
    /// keeps working untouched: `bumpalo::collections::Vec` runs its elements'
    /// destructors, so one that is never published still returns its
    /// reservation through `Drop` exactly as before. (`Bump::alloc` would
    /// *not*, that distinction is load-bearing here.)
    acquired: bumpalo::collections::Vec<'arena, Option<Taken<'a>>>,
}

/// Somewhere one finished output channel is going: a buffer on the livemix
/// node, still owned by the transport.
///
/// One variant, where there were two: a port standing as a device of its own is
/// written through its ordinary port now, and its node takes it from there.
enum Taken<'a> {
    Node(PortOutputBuffer<'a>),
}

impl<'a, 'arena> PipeWire<'a, 'arena> {
    fn new(node: &'a ClientNode, stats: &'a mut Stats, alloc: &'arena bumpalo::Bump) -> Self {
        Self {
            node,
            stats,
            acquired: bumpalo::collections::Vec::new_in(alloc),
        }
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

        // A port standing as a device of its own needs nothing here. Its node
        // is linked to this one like any other peer, so whatever it handed over
        // arrived through the port above with everything else.
        Ok(())
    }

    fn output_ports(&self, visit: &mut dyn FnMut(PortIndex)) {
        for port in self.node.ports.output_ports() {
            visit(PortIndex::new(port.id.index() as u32));
        }
    }

    fn has_peers(&self, port: PortIndex) -> bool {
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

        // A mix whose buffers have not arrived yet has nothing behind it, and
        // asking it for a block is the one call that answers `NoBufferForMix` --
        // an error, which on this path ends the audio thread for the life of the
        // process over a link that had simply not finished being set up.
        if !mix.is_negotiated() {
            return Some(Delivery::Inactive);
        }

        // A source that has not handed over its buffer by the time this
        // cycle runs cannot be waited for: the block is due now. Whether that is
        // a fault depends on whether it has ever delivered one -- see
        // `PortMixInner::delivered`.
        if !mix.have_data(self.cycle) {
            return Some(if mix.has_delivered() {
                Delivery::Missed
            } else {
                Delivery::Inactive
            });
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
        // from `self` and lives until the next call to `release`. An empty chunk
        // is handed on as the block it is rather than filtered here: what a
        // block of no samples *means* is the mixer's rule, and it has to be the
        // same one whichever transport delivered it.
        let (_, region) = self.current.insert((ib, region));
        Some(Delivery::Block(region.as_slice()))
    }
}

/// Carry one channel of a device across, from the input port it arrives on to
/// the output port it leaves by, answering whether anything is linked to the
/// input side.
///
/// **The input side is drained whether or not there is anywhere to put it**, and
/// that is the second half of settling a cycle. Every buffer a peer hands over
/// has to be given back with `need_data`, or the peer never gets it round again:
/// walk away from a full input because the output was busy and the *producer*
/// runs out of buffers a cycle or two later and stops producing. When the
/// producer is livemix's own mixer, that is the whole desk going quiet over one
/// device's blocked output.
fn cross_channel(
    node: &ClientNode,
    source: PortId,
    sink: PortId,
    cycle: u32,
    duration: usize,
    health: &mut Health,
) -> bool {
    // What this cycle has to write into, if anything. Resolved first, so that
    // the input walk below can sum straight into it.
    let mut taken = None;

    if let Ok(out) = node.ports.get(Direction::Output, sink) {
        // Whether anything is listening on this side, which is what makes a
        // silent cycle a fault rather than an idle port; see the same rule in
        // `Processor::write_outputs`.
        let listening = out.mixes().next().is_some();

        match out.next_output(cycle) {
            Ok(ob) => match ob.buffer().datas.first() {
                Some(data) => match data.uninit_region().cast_array::<MaybeUninit<f32>>() {
                    Ok(region) => {
                        // A region too small to hold a whole cycle silently
                        // truncates the tail of the block.
                        if region.len() < duration {
                            health.output_size_mismatch += 1;
                        }

                        let len = region.len().min(duration);

                        // SAFETY: The region is at least `len` samples long, and
                        // this is what initializes it: the sum below only ever
                        // adds to what is written here.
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
            // The far side has not taken the last block, so there is nowhere to
            // put this one and it is gone.
            Err(e) if e.no_free_buffer() => {
                if listening {
                    health.output_xruns += 1;
                }
            }
            // Not negotiated yet, or no buffers: a setup state rather than a
            // missed cycle.
            Err(_) => {
                if listening {
                    health.output_inactive += 1;
                }
            }
        }
    }

    let mut peers = false;

    if let Ok(input) = node.ports.get(Direction::Input, source) {
        // Summed rather than taken, for the reason the mixer sums an input port:
        // a sink is something several applications may be playing to at once,
        // and each is a mix of its own.
        for mix in input.mixes() {
            peers = true;

            // A mix with no buffers yet is a link still being set up, and asking
            // it for a block is the call that answers an error. Same rule as
            // `PipeWireDeliveries::next`.
            if !mix.is_negotiated() {
                health.input_inactive += 1;
                continue;
            }

            // **Nothing ready from a peer that is linked**, so this cycle
            // carries silence where that peer's block should have been. On the
            // auxiliary side of an output device that peer is the mixer itself,
            // which makes this the counter to watch when a device crackles: it
            // says the two ends of livemix's own link are not meeting cycle for
            // cycle -- but only once it has met at all, since a peer that has
            // never delivered has dropped nothing.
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
                // SAFETY: An input buffer the producer has handed over, so its
                // region is initialized.
                && let Some(region) = (unsafe { data.valid_region() })
                && let Ok(region) = region.cast_array::<f32>()
            {
                let samples = region.as_slice();
                let n = (*len).min(samples.len());

                // A block that is not a whole cycle long is one that has been
                // truncated or is about to be padded with silence. An empty one
                // is neither: it is a peer with nothing to say this cycle, which
                // belongs with the rest of the not-yet.
                if samples.is_empty() {
                    health.input_inactive += 1;
                } else if samples.len() != *len {
                    health.input_size_mismatch += 1;
                }

                for (out, &s) in block[..n].iter_mut().zip(&samples[..n]) {
                    *out += s;
                }
            }

            // SAFETY: Anything summed above is done with, and nothing holds a
            // borrow of the buffer any more. Given back on every path, including
            // the one where there was nothing to sum it into.
            unsafe {
                ib.need_data();
            }
        }
    }

    // A cycle always produces a block, even a silent one: a consumer handed
    // nothing re-reads whatever it had, which is a repeat rather than a gap.
    if let Some((ob, _, len)) = taken {
        // Asked for again rather than held across the walk above: the descriptor
        // borrows the buffer, and the buffer is what has to be given back.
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

    /// **A device is beside a strip's port, never instead of it.**
    ///
    /// The transport index the whole mixer is keyed on is the livemix node's own
    /// local port id, and it stays that whether or not the strip also stands in
    /// the graph as a device of its own. It used to move: a device's channels
    /// were addressed in a range of their own, which is why making one rebuilt
    /// the port from nothing and why there were two answers to "which node is
    /// this port on". Now there is one.
    #[test]
    fn a_ports_index_is_the_same_whether_or_not_it_is_a_device() {
        let mut mapping = PortMapping {
            direction: Direction::Input,
            channels: vec![PortId::new(3), PortId::new(9)],
            device: None,
            slot: 0,
        };

        let plain = [mapping.index(0), mapping.index(1)];

        assert_eq!(plain[0], Some(PortIndex::new(3)));
        assert_eq!(plain[1], Some(PortIndex::new(9)));
        assert_eq!(mapping.index(2), None);

        // The switch names a device beside the port; it does not move it.
        mapping.device = Some(0);

        assert_eq!([mapping.index(0), mapping.index(1)], plain);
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
    /// **The strip's own name is what a hand looks for**, so it is what the row
    /// is built from; `node.name` already carries `livemix.` for anything asking
    /// whose the device is. How the row is decorated beyond that is taste, and
    /// this asserts the part that is not.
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

        // What is asserted is the invariant the test is named for rather than
        // the exact wording: how a device list row is decorated is a matter of
        // taste that has been settled more than once, and a test that pins the
        // decoration fails on the next change of mind while saying nothing about
        // whether the row is still findable.
        assert!(
            named("Talkback").contains("Talkback"),
            "a device is found in a list by the name its strip was given"
        );

        // And a strip nobody has named still has to be one of the rows, so the
        // identifier stands in rather than leaving it blank.
        assert!(
            !named("").trim().is_empty(),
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

    /// **A device says nothing about who schedules it.**
    ///
    /// It used to name `node.group`, which is PipeWire's blunt instrument for
    /// "put these on one driver" and the only way to say it while the mixer and
    /// the device were joined by nothing the graph could see. They are joined by
    /// a link now, so the driver follows from the topology — and the group is
    /// worth standing against rather than merely dropping, because what it did
    /// was drag *whatever a device was linked to* onto livemix's driver with it.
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
    ///
    /// `node.async` is that excuse, and it is the mixer's alone: it runs a desk
    /// of plugins and must be allowed to be late rather than take the graph with
    /// it. A device does one memcpy per channel, so the exemption buys it
    /// nothing — and costs it the guarantee of running exactly once per cycle,
    /// which is what the alternating buffer of a link is keyed on. A device that
    /// asked for async again would not fail a build or fall silent; it would
    /// repeat or skip a block, which is heard as distortion.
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

    /// A bridge with nothing in it, for the passes that only read their own
    /// bookkeeping.
    fn bridge() -> Bridge {
        Bridge {
            to_port: HashMap::new(),
            graph: GraphLinkReconciler::default(),
            stats: Stats::counters_only(),
            dcas: Vec::new(),
            tracks: TrackScratch::default(),
            devices: Vec::new(),
            to_device: HashMap::new(),
            input_slots: Slots::default(),
            output_slots: Slots::default(),
            icon: None,
        }
    }

    /// **A link livemix made is livemix's to keep.**
    ///
    /// `pw-link -d`, a patchbay, or the server tearing a link down because an
    /// endpoint blinked are all the same event from here, and none of them is a
    /// change to what livemix was *asked* to wire. The repair is to forget the
    /// handle and let the next reconciliation ask for the link again — which
    /// only happens if the removal is recognised, and a device's links are kept
    /// on the device rather than in `by_object`, so they were not.
    #[test]
    fn a_link_removed_from_under_us_is_made_again() {
        let mut bridge = bridge();

        let rule = GraphLinkId::new(7);
        let ext = GlobalId::new(31);
        let object = GraphLinkObjectId::new(1);

        bridge.graph.created.entry(rule).or_default().insert(
            ext,
            LiveLink {
                object,
                global: Some(GlobalId::new(64)),
            },
        );

        bridge.graph.by_object.insert(object, (rule, ext));

        bridge.note_graph_link_removed(object);

        assert!(
            !bridge.graph.created.contains_key(&rule)
                || !bridge.graph.created[&rule].contains_key(&ext),
            "a rule's link is forgotten so it can be asked for again"
        );

        assert!(bridge.graph.dirty, "and the pass that asks is scheduled");
    }

    /// The same rule, for the wiring that joins a device node to the strip it
    /// stands for. Nothing outside livemix has any business removing this one,
    /// which is exactly why the strip falls silent when something does.
    #[test]
    fn a_devices_own_link_is_made_again_too() {
        let mut bridge = bridge();

        let left = GraphLinkObjectId::new(1);
        let right = GraphLinkObjectId::new(2);

        bridge.devices.push(Some(Device {
            port: ApiPortId::new(4),
            direction: Direction::Input,
            node: None,
            channels: Vec::new(),
            aux: Vec::new(),
            links: vec![Some(left), Some(right)],
            peers: false,
            control: None,
            published: None,
            format: None,
        }));

        bridge.note_graph_link_removed(right);

        let links = &bridge.devices[0].as_ref().expect("the device").links;

        assert_eq!(
            links,
            &[Some(left), None],
            "only the channel whose link went is relinked"
        );

        assert!(bridge.graph.dirty);
    }

    /// **A link the daemon refused is a link that never was**, and nothing else
    /// will ever say so: `GraphLinkRemoved` reaches this bridge through the
    /// registry losing a global, and a link that never bound has no global to
    /// lose. So the handle stood for a link that did not exist, every later pass
    /// saw one it believed it had already made, and the rule behind it stayed
    /// unapplied for the life of the process — through restarts, since the rule
    /// is stored and the belief is rebuilt the same way each time. Deleting the
    /// rule and writing it out again was the only gesture that cleared it.
    ///
    /// The pass is deliberately **not** scheduled by this: a link that will be
    /// refused whatever happens would otherwise be asked for, refused, forgotten
    /// and asked for again as fast as the loop turns. What asks again is the
    /// world moving, or the reapply button.
    #[test]
    fn a_refused_link_is_not_remembered_as_one_that_was_made() {
        let mut bridge = bridge();

        let rule = GraphLinkId::new(7);
        let ext = GlobalId::new(31);
        let object = GraphLinkObjectId::new(1);

        bridge.graph.created.entry(rule).or_default().insert(
            ext,
            LiveLink {
                object,
                // Never bound, which is exactly what a refusal leaves behind.
                global: None,
            },
        );

        bridge.graph.by_object.insert(object, (rule, ext));

        bridge.note_graph_link_failed(object, "unknown resource");

        assert!(
            !bridge.graph.created.contains_key(&rule),
            "the rule holds no link it did not get"
        );

        assert!(
            !bridge.graph.by_object.contains_key(&object),
            "and the handle is not answered for either"
        );

        assert!(
            !bridge.graph.dirty,
            "asking again is what the next graph change is for, not a loop"
        );
    }
}
