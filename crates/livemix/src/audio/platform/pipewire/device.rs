//! A livemix port standing in the graph as a node of its own.
//!
//! **The node is an adapter hanging off the livemix node, not a replacement for
//! one of its ports.** It carries the media class a desktop's device list is
//! built from, which is the whole reason it exists, and it is wired to the mixer
//! by an ordinary PipeWire link: the port keeps its place on the livemix node
//! exactly as it always had, and this node gains an *auxiliary* port facing it
//! per channel.
//!
//! **That link is what makes the scheduling somebody else's problem.** A node's
//! activation is only signalled once everything it depends on has finished
//! (`trigger_target_v1`), and a link is how a dependency is stated — so with one
//! here PipeWire runs the mixer and this node in the order the audio travels, and
//! hands the block between them through buffers it owns. Livemix hid that edge
//! behind a scratch buffer once, and every one of the questions that followed —
//! which node to run first, whether a block had already been carried, what to do
//! when the two came a cycle apart — was this one, asked in a place that could
//! only ever guess at the answer.

use std::mem::{self, MaybeUninit};
use std::ptr;
use std::sync::Arc;

use anyhow::{Result, bail};
// `client::PortId` (a pipewire buffer/port index) and the api port identifier
// share the bare `PortId` name, so the api one is aliased here.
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
pub(super) struct Device {
    /// The livemix port this stands for.
    pub(super) port: ApiPortId,
    /// Which side of the graph it is, which is also which media class it
    /// published: a livemix *input* is something the desktop sends to, so it is
    /// an `Audio/Sink`, and an output is an `Audio/Source`.
    pub(super) direction: Direction,
    /// The client node, once the server has answered. `None` between asking for
    /// one and being handed it.
    pub(super) node: Option<ClientNodeId>,
    /// The ports the *desktop* reaches, in channel order: a sink's inputs, a
    /// source's outputs. These are what the media class promises, and they face
    /// the same way the livemix port does.
    pub(super) channels: Vec<PortId>,
    /// The ports facing *livemix*, in channel order, one per entry of
    /// `channels` and on the opposite side of this node.
    ///
    /// A sink takes from the desktop and hands on to the mixer, so its auxiliary
    /// ports are outputs; a source is the same sentence backwards. What crosses
    /// between them is `process_device`, which is now the whole of what a device
    /// does in a cycle.
    pub(super) aux: Vec<PortId>,
    /// The link joining each auxiliary port to the livemix node's own port for
    /// that channel, once there is one.
    ///
    /// `None` for a channel whose link has not been made yet: a link is asked
    /// for by *global* id and a global arrives from the registry some time after
    /// the port does, so this is filled in by `reconcile_device_links` as the
    /// answers come back rather than at the moment the port is built.
    pub(super) links: Vec<Option<GraphLinkObjectId>>,
    /// Whether anything is linked to this node, left here by its own callback
    /// because that is the only side that can see. See `Transport::has_peers`,
    /// which is what it is for.
    pub(super) peers: bool,
    /// The strip's own lock-free control cell, which is what the node's volume
    /// *is*.
    ///
    /// Held rather than looked up, so following a fader is a relaxed load per
    /// wakeup instead of the `ports` mutex; the same cell and the same reason
    /// the mixer holds one. `None` between asking for the node and the pass that
    /// attaches the port to it.
    pub(super) control: Option<Arc<AtomicState>>,
    /// The gain and mute this node last told the graph about.
    ///
    /// **What is published is compared against, not what is read.** A desktop
    /// mixer is a client of the fader like any other, so the node has to restate
    /// itself whenever the fader moves — and a fader moves at knob rate, which
    /// queues no event at all (it writes the cell above and sets a dirty flag),
    /// so there is nothing to be woken by and the only way to notice is to look.
    /// Looking is two loads; *saying* so is a message, and this is what keeps
    /// one from being sent per cycle.
    pub(super) published: Option<State>,
    /// The rate and width this node last described itself as carrying, so that
    /// the description is restated when one of them moves and not otherwise.
    /// See `Bridge::publish_device_format`.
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
///
/// **One list, used to make the node and to restate it.** A port is renamed and
/// re-widened from the same window the switch is on, and a device whose
/// properties were only ever set at creation would go on offering the desktop
/// the name the channel used to have — which is worse than never having been
/// named, since it is a device list saying something that was true once.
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
        // **A nick is a property of a *card*, and a device here has none.**
        // `pipewire-pulse` fills a source's `device.nick` from the device object
        // a node hangs off; livemix's device nodes hang off nothing, so the
        // pulse layer synthesises `device.description` from the line above and
        // leaves the nick unset. Which is fine until something keys on it — and
        // things do, because on a machine of nothing but sound cards it is
        // always there. StreamController's MicMute enumerates microphones by it
        // and by nothing else, so a livemix channel published as a source was a
        // blank row in its device list and could not be picked at all.
        //
        // Same string as the description rather than a shorter one: a nick is
        // meant to be the card's short name where the description is the long
        // one, and a strip has only the name it was given.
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

impl Bridge {
    /// The transport index of a local port on the livemix node, refusing one
    /// that has run into the range the devices use.
    ///
    /// A device by its place in the slab.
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
    ///
    /// Walked rather than indexed: a process callback arrives a few hundred
    /// times a second and there are as many devices as the user has asked for,
    /// which is a handful. A map would be one more thing to keep in step for a
    /// scan that fits in a cache line.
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
    ///
    /// **What a node carries that a port cannot is a media class**, which is the
    /// whole reason this exists: a desktop's device list is built from nodes, so
    /// a channel an application picks by name has to be one. The class follows
    /// the direction and reads backwards until it is said out loud — a livemix
    /// *input* is somewhere audio is sent *to*, so it is an `Audio/Sink`, which
    /// is what the desktop offers as an output device.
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
    ///
    /// Once per wakeup rather than on an event, because there is no event: gain
    /// and mute are knob-rate, so they are written into the lock-free cell and
    /// coalesced behind a dirty flag, and nothing wakes the audio thread for
    /// them. What this costs when nothing has moved is one relaxed load and one
    /// comparison per device.
    pub(super) fn sync_device_props(&mut self, stream: &mut Stream) -> Result<()> {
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

            // **Audio throughout this file, and not a signal passed in.** What is
            // built here is a node the desktop can pick from a list of sinks and
            // sources, which is a thing only an audio strip has to offer — so a
            // MIDI port is refused the `device` flag at the model rather than
            // arriving here to be turned away. See `shared::Port::set_config`.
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
            let (name, audio_channel) =
                channel_props(&p.name, p.channel, p.kind, Signal::Audio, channel);
            let port = node.ports.get_mut(direction, local)?;
            changed |= port.props.insert(prop::PORT_NAME, &name);
            changed |= port.props.insert(prop::PORT_ALIAS, &name);

            // Always `Some` here: only an audio strip is ever a device.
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
pub(super) fn cross_channel(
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

    /// **A device says its name twice, and both have to be there.** A node
    /// hanging off no card gets no `device.nick` from `pipewire-pulse`, which
    /// fills one from the device object and finds none — and a nick is what a
    /// surprising amount of software keys a microphone on, because on a machine
    /// of nothing but sound cards it is never missing. A livemix channel without
    /// one is a blank row rather than an absent one, which is worse: it is
    /// offered and cannot be picked.
    ///
    /// The two agreeing is the point. A nick that lagged the description would
    /// be a device list naming a channel by what it used to be called, and
    /// `device_props` is restated on every rename precisely so that cannot
    /// happen — so a test that pinned one string would not catch the half of it
    /// that matters.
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
}
