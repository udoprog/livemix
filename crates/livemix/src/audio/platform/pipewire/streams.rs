//! livemix's capture and playback streams: one node for each external node a
//! rule records from or plays to.
//!
//! A stream is linked to exactly one external node, so whatever follows links
//! upstream through livemix (WirePlumber's Bluetooth autoswitch, for one) finds
//! one answer per node. It carries one port per strip channel wired to that
//! node, and audio and MIDI go on separate streams, so each one has an honest
//! media class. livemix links them itself: `node.autoconnect` is off, and
//! `node.dont-move` keeps desktop mixers from offering to move them.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::{Result, bail};
use api::{PortId as ApiPortId, Signal};
use client::events::ObjectKind;
use client::{ClientNodeId, Direction, GlobalId, PortId, Stream};
use protocol::{Properties, id, prop};

use super::device::publish_node_format;
use super::format::{add_port_params, channel_props, format_dsp};
use super::{Bridge, Common};

/// Which stream a wire lands on: its direction, the external node at the far
/// end, and whether it carries MIDI rather than audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct StreamKey {
    pub(super) direction: Direction,
    pub(super) ext: GlobalId,
    pub(super) midi: bool,
}

/// One capture or playback stream of livemix's.
pub(super) struct StreamNode {
    pub(super) node: ClientNodeId,
    pub(super) name: String,
    /// Each strip channel this stream carries, and the port it is carried on.
    pub(super) ports: BTreeMap<PortId, PortId>,
    /// The rate and width last said of an audio stream; see
    /// `device::publish_node_format`.
    pub(super) format: Option<(u32, usize)>,
}

/// What a stream is called after: the external node's label, the way a
/// desktop would show it.
fn label(ext: &api::GraphNode) -> String {
    [
        "node.description",
        "node.nick",
        "application.name",
        "node.name",
    ]
    .into_iter()
    .find_map(|key| ext.props.get(key).filter(|value| !value.is_empty()))
    .map_or_else(|| ext.id.to_string(), str::to_owned)
}

/// The `node.name` a stream would like: `livemix.in.<node>` for a capture,
/// `livemix.out.<node>` for a playback, with `.midi` after either for MIDI.
pub(super) fn stream_base_name(key: StreamKey, ext: &api::GraphNode) -> String {
    let side = match key.direction {
        Direction::Input => "in",
        Direction::Output => "out",
    };

    let mut slug = super::device::slug(ext.name().unwrap_or_default());

    if slug.is_empty() {
        slug = ext.id.to_string();
    }

    let mut name = format!("livemix.{side}.{slug}");

    if key.midi {
        name.push_str(".midi");
    }

    name
}

/// Everything a stream's node says about itself.
pub(super) fn stream_props(
    key: StreamKey,
    name: &str,
    ext: &api::GraphNode,
    monitor: bool,
    positions: &[&str],
    common: &Common,
) -> Vec<(&'static str, String)> {
    let label = label(ext);

    let (class, kind) = match (key.direction, key.midi) {
        (Direction::Input, false) => ("Stream/Input/Audio", "Audio"),
        (Direction::Output, false) => ("Stream/Output/Audio", "Audio"),
        (Direction::Input, true) => ("Stream/Input/Midi", "Midi"),
        (Direction::Output, true) => ("Stream/Output/Midi", "Midi"),
    };

    let mut props = vec![
        (prop::NODE_NAME.as_str(), name.to_owned()),
        (prop::NODE_DESCRIPTION.as_str(), label.clone()),
        (prop::NODE_NICK.as_str(), label.clone()),
        (prop::MEDIA_NAME.as_str(), label),
        (prop::MEDIA_CLASS.as_str(), class.to_owned()),
        (prop::MEDIA_TYPE.as_str(), kind.to_owned()),
        (prop::NODE_AUTOCONNECT.as_str(), "false".to_owned()),
        (prop::NODE_DONT_MOVE.as_str(), "true".to_owned()),
        (prop::STATE_RESTORE_PROPS.as_str(), "false".to_owned()),
        (prop::STATE_RESTORE_TARGET.as_str(), "false".to_owned()),
    ];

    match key.direction {
        Direction::Input => {
            props.push((prop::NODE_ALWAYS_PROCESS.as_str(), "true".to_owned()));

            if monitor {
                props.push((prop::STREAM_MONITOR.as_str(), "true".to_owned()));
                props.push((prop::NODE_PASSIVE.as_str(), "true".to_owned()));
            }
        }
        Direction::Output => props.extend(common.output_properties()),
    }

    if !key.midi {
        props.push((prop::AUDIO_CHANNELS.as_str(), positions.len().to_string()));
        props.push((prop::AUDIO_POSITION.as_str(), positions.join(",")));
    }

    props.extend(common.properties());
    props
}

/// One port a stream should have: the strip channel it carries, which strip
/// and which of its channels that is, or `None` for a port kept only while its
/// strip's output retires.
type Wanted = BTreeMap<PortId, Option<(ApiPortId, usize)>>;

impl Bridge {
    /// The stream a wire of `port`'s `channel` lands on, or `None` where it
    /// lands on the strip's virtual device instead.
    pub(super) fn stream_key(
        &self,
        port: ApiPortId,
        channel: usize,
        ext: GlobalId,
    ) -> Option<StreamKey> {
        let mapping = self.to_port.get(&port)?;
        let audio = channel < mapping.audio_channels;

        if audio && mapping.device.is_some() {
            return None;
        }

        Some(StreamKey {
            direction: mapping.direction,
            ext,
            midi: !audio,
        })
    }

    /// Make the streams match what the rules wire to: a stream for every
    /// external node wired, a port on it for every strip channel wired there,
    /// and nothing more. A retiring output keeps its ports until it has
    /// drained.
    pub(super) fn reconcile_streams(&mut self, rate: u32, stream: &mut Stream) -> Result<()> {
        let mut wanted = BTreeMap::<StreamKey, Wanted>::new();

        for (glid, wires) in self.wanted_wires() {
            let Some(desired) = self.graph.desired.get(&glid) else {
                continue;
            };

            let Some(mapping) = self.to_port.get(&desired.port) else {
                continue;
            };

            for wire in wires {
                let channel = wire.channel as usize;

                let Some(key) = self.stream_key(desired.port, channel, wire.node) else {
                    continue;
                };

                let Some(&id) = mapping.channels.get(channel) else {
                    continue;
                };

                wanted
                    .entry(key)
                    .or_default()
                    .insert(id, Some((desired.port, channel)));
            }
        }

        for retirement in &self.retiring {
            for id in &retirement.mapping.channels {
                for (key, node) in &self.streams {
                    if key.direction == Direction::Output && node.ports.contains_key(id) {
                        wanted.entry(*key).or_default().entry(*id).or_insert(None);
                    }
                }
            }
        }

        let gone = self
            .streams
            .keys()
            .filter(|key| !wanted.contains_key(key))
            .copied()
            .collect::<Vec<_>>();

        for key in gone {
            self.close_stream(key, stream)?;
        }

        for (key, ports) in wanted {
            if !self.streams.contains_key(&key) && !self.open_stream(key, stream)? {
                continue;
            }

            self.sync_stream_ports(key, &ports, rate, stream)?;
        }

        Ok(())
    }

    /// Stand a stream up for `key`, answering whether there is one now. There
    /// is not while the external node is not in the graph as last seen.
    fn open_stream(&mut self, key: StreamKey, stream: &mut Stream) -> Result<bool> {
        let Some(ext) = self
            .graph
            .nodes_seen
            .get(&api::GlobalId::new(key.ext.get()))
        else {
            return Ok(false);
        };

        let base = stream_base_name(key, ext);
        let taken = self
            .streams
            .values()
            .map(|node| node.name.as_str())
            .collect::<HashSet<_>>();

        let name = (1..)
            .map(|n| match n {
                1 => base.clone(),
                n => format!("{base}-{n}"),
            })
            .find(|name| !taken.contains(name.as_str()))
            .unwrap_or(base);

        let monitor = self.is_monitor(key);

        let mut properties = Properties::new();

        for (k, value) in stream_props(key, &name, ext, monitor, &[], &self.common) {
            properties.insert(k, &value);
        }

        let ObjectKind::Node(node) = stream.create_object("client-node", &properties)? else {
            bail!("Asked for a client node for {name} and was given something else");
        };

        stream.client_node_set_active(node, true)?;

        tracing::info!(?key, %name, ?node, "Opened a stream");

        self.streams.insert(
            key,
            super::streams::StreamNode {
                node,
                name,
                ports: BTreeMap::new(),
                format: None,
            },
        );

        self.endpoints_dirty = true;
        self.graph.dirty = true;
        Ok(true)
    }

    /// Whether a capture stream records a sink's monitor rather than a source:
    /// every port of the external node it would record from says so.
    fn is_monitor(&self, key: StreamKey) -> bool {
        if key.direction != Direction::Input {
            return false;
        }

        let ext = api::GlobalId::new(key.ext.get());

        let mut ports = self
            .graph
            .ports_seen
            .values()
            .filter(|port| port.node == ext && port.direction == api::Direction::Output)
            .peekable();

        ports.peek().is_some()
            && ports.all(|port| port.props.get(prop::PORT_MONITOR.as_str()) == Some("true"))
    }

    /// Take a stream back out of the graph, and the links on it with it.
    pub(super) fn close_stream(&mut self, key: StreamKey, stream: &mut Stream) -> Result<()> {
        let Some(node) = self.streams.remove(&key) else {
            return Ok(());
        };

        self.schedule.forget(node.node);
        self.endpoints_dirty = true;
        stream.destroy_node(node.node)?;

        tracing::info!(?key, name = %node.name, "Closed a stream");
        Ok(())
    }

    /// Take every port carrying strip channel `id` off the streams, for a strip
    /// channel that has gone: its id is handed out again, and a port left
    /// behind would carry somebody else's channel.
    pub(super) fn drop_channel_ports(
        &mut self,
        direction: Direction,
        id: PortId,
        stream: &mut Stream,
    ) -> Result<()> {
        for (key, node) in &mut self.streams {
            if key.direction != direction {
                continue;
            }

            let Some(local) = node.ports.remove(&id) else {
                continue;
            };

            if let Ok(client_node) = stream.node_mut(node.node) {
                client_node.ports.remove(direction, local);
            }

            stream.node_updated(node.node);
            self.endpoints_dirty = true;
        }

        Ok(())
    }

    /// Build one stream's ports to what is wanted of it, and restate what it
    /// says about itself.
    fn sync_stream_ports(
        &mut self,
        key: StreamKey,
        wanted: &Wanted,
        rate: u32,
        stream: &mut Stream,
    ) -> Result<()> {
        let signal = if key.midi {
            Signal::Midi
        } else {
            Signal::Audio
        };
        let monitor = self.is_monitor(key);
        let ext = self
            .graph
            .nodes_seen
            .get(&api::GlobalId::new(key.ext.get()))
            .cloned();

        let named = wanted
            .iter()
            .filter_map(|(&id, strip)| {
                let (strip, channel) = (*strip)?;
                let label = self.labels.get(&strip)?;
                let (name, audio_channel) =
                    channel_props(&label.name, label.channel, label.kind, signal, channel);
                Some((id, name, audio_channel))
            })
            .collect::<Vec<_>>();

        let Some(node) = self.streams.get_mut(&key) else {
            return Ok(());
        };

        let node_id = node.node;
        let mut changed = false;

        let unwanted = node
            .ports
            .keys()
            .filter(|id| !wanted.contains_key(id))
            .copied()
            .collect::<BTreeSet<_>>();

        for id in unwanted {
            if let Some(local) = node.ports.remove(&id) {
                stream.node_mut(node_id)?.ports.remove(key.direction, local);
                changed = true;
            }
        }

        for &id in wanted.keys() {
            if node.ports.contains_key(&id) {
                continue;
            }

            let port = stream.node_mut(node_id)?.ports.insert(key.direction)?;
            port.props.insert(prop::FORMAT_DSP, format_dsp(signal));
            add_port_params(port, rate, signal)?;
            node.ports.insert(id, port.id);
            changed = true;
        }

        let mut positions = Vec::new();

        for (id, name, audio_channel) in &named {
            let Some(&local) = node.ports.get(id) else {
                continue;
            };

            let port = stream
                .node_mut(node_id)?
                .ports
                .get_mut(key.direction, local)?;
            changed |= port.props.insert(prop::PORT_NAME, name);
            changed |= port.props.insert(prop::PORT_ALIAS, name);

            if let Some(audio_channel) = audio_channel {
                changed |= port.props.insert(prop::AUDIO_CHANNEL, audio_channel);
                positions.push(audio_channel.as_ref());
            }
        }

        if let Some(ext) = &ext {
            let props = stream_props(key, &node.name, ext, monitor, &positions, &self.common);
            let client_node = stream.node_mut(node_id)?;

            for (k, value) in props {
                changed |= client_node.set_prop(k, &value);
            }
        }

        let format = (rate, node.ports.len());

        if !key.midi && node.format != Some(format) {
            node.format = Some(format);
            publish_node_format(stream, node_id, key.direction, rate, format.1)?;
            publish_unity_props(stream, node_id, format.1)?;
        }

        if changed {
            self.endpoints_dirty = true;
            self.graph.dirty = true;
            stream.node_updated(node_id);
        }

        Ok(())
    }
}

/// Say a stream plays at full volume, unmuted, which is what it does: its
/// level is its strips' faders. A stream that says nothing is listed by
/// desktop mixers at no volume at all.
fn publish_unity_props(stream: &mut Stream, node_id: ClientNodeId, channels: usize) -> Result<()> {
    let node = stream.node_mut(node_id)?;
    let mut pod = pod::array();

    node.params.set(
        id::Param::PROPS,
        [pod.clear_mut()
            .embed_object(id::ObjectType::PROPS, id::Param::PROPS, |obj| {
                obj.property(id::Prop::VOLUME).write(1.0f32)?;
                obj.property(id::Prop::MUTE).write(false)?;
                obj.property(id::Prop::CHANNEL_VOLUMES)
                    .write_array(pod::Type::FLOAT, |array| {
                        for _ in 0..channels.max(1) {
                            array.write(1.0f32)?;
                        }

                        Ok(())
                    })?;
                Ok(())
            })?],
    )?;

    stream.node_updated(node_id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ext(name: &str, props: &[(&str, &str)]) -> api::GraphNode {
        api::GraphNode {
            id: api::GlobalId::new(42),
            props: [("node.name", name)]
                .into_iter()
                .chain(props.iter().copied())
                .collect(),
        }
    }

    fn get<'a>(props: &'a [(&'static str, String)], key: &str) -> Option<&'a str> {
        props
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_str())
    }

    const CAPTURE: StreamKey = StreamKey {
        direction: Direction::Input,
        ext: GlobalId::new(42),
        midi: false,
    };

    const PLAYBACK: StreamKey = StreamKey {
        direction: Direction::Output,
        ext: GlobalId::new(42),
        midi: false,
    };

    /// **A stream is named for the node at its far end**, in the direction
    /// it carries, and MIDI apart from audio.
    #[test]
    fn a_stream_is_named_for_the_node_it_carries() {
        let headphones = ext("bluez_input.AC:BF:71:00:00:00", &[]);

        assert_eq!(
            stream_base_name(CAPTURE, &headphones),
            "livemix.in.bluez-input-ac-bf-71-00-00-00"
        );
        assert_eq!(
            stream_base_name(PLAYBACK, &headphones),
            "livemix.out.bluez-input-ac-bf-71-00-00-00"
        );
        assert_eq!(
            stream_base_name(
                StreamKey {
                    midi: true,
                    ..CAPTURE
                },
                &ext("Midi-Bridge", &[])
            ),
            "livemix.in.midi-bridge.midi"
        );
        assert_eq!(stream_base_name(CAPTURE, &ext("***", &[])), "livemix.in.42");
    }

    /// **A capture is a recording stream of livemix's**, which is what
    /// WirePlumber's Bluetooth autoswitch and a desktop's microphone indicator
    /// look for, and a playback a playing one. Neither is linked by the session
    /// manager, moved by a desktop mixer or restored from saved state.
    #[test]
    fn a_stream_says_what_it_is_and_who_links_it() {
        let common = Common::new(Some("livemix".to_owned()));
        let mic = ext(
            "alsa_input.usb-mic",
            &[("node.description", "USB Microphone")],
        );

        let capture = stream_props(
            CAPTURE,
            "livemix.in.alsa-input-usb-mic",
            &mic,
            false,
            &["FL", "FR"],
            &common,
        );

        assert_eq!(get(&capture, "media.class"), Some("Stream/Input/Audio"));
        assert_eq!(get(&capture, "media.name"), Some("USB Microphone"));
        assert_eq!(get(&capture, "node.autoconnect"), Some("false"));
        assert_eq!(get(&capture, "node.dont-move"), Some("true"));
        assert_eq!(get(&capture, "node.always-process"), Some("true"));
        assert_eq!(get(&capture, "state.restore-props"), Some("false"));
        assert_eq!(get(&capture, "state.restore-target"), Some("false"));
        assert_eq!(get(&capture, "audio.channels"), Some("2"));
        assert_eq!(get(&capture, "audio.position"), Some("FL,FR"));
        assert_eq!(get(&capture, "node.trigger"), None);
        assert_eq!(get(&capture, "stream.monitor"), None);
        assert_eq!(get(&capture, "application.name"), Some("livemix"));
        assert_eq!(get(&capture, "application.icon-name"), Some("livemix"));
        assert_eq!(
            get(&capture, "node.link-group"),
            get(&capture, "node.group")
        );

        let playback = stream_props(PLAYBACK, "livemix.out.x", &mic, false, &["MONO"], &common);

        assert_eq!(get(&playback, "media.class"), Some("Stream/Output/Audio"));
        assert_eq!(get(&playback, "node.trigger"), Some("true"));
        assert_eq!(get(&playback, "node.always-process"), None);
        assert_eq!(get(&playback, "node.async"), Some("false"));

        let mut async_common = Common::new(None);
        async_common.async_outputs = true;

        let late = stream_props(
            PLAYBACK,
            "livemix.out.x",
            &mic,
            false,
            &["MONO"],
            &async_common,
        );
        assert_eq!(get(&late, "node.async"), Some("true"));
        assert_eq!(get(&late, "node.trigger"), Some("true"));

        let capture = stream_props(
            CAPTURE,
            "livemix.in.x",
            &mic,
            false,
            &["MONO"],
            &async_common,
        );
        assert_eq!(get(&capture, "node.async"), None, "an input is never async");

        for props in [&capture, &playback] {
            for absent in [
                "node.driver",
                "priority.driver",
                "filter.smart",
                "media.role",
            ] {
                assert_eq!(get(props, absent), None, "{absent}");
            }
        }
    }

    /// **Recording a sink's monitor is not using a microphone**, and does not
    /// keep the sink awake.
    #[test]
    fn a_monitor_capture_says_so() {
        let props = stream_props(
            CAPTURE,
            "livemix.in.speakers",
            &ext("speakers", &[]),
            true,
            &["FL", "FR"],
            &Common::new(None),
        );

        assert_eq!(get(&props, "stream.monitor"), Some("true"));
        assert_eq!(get(&props, "node.passive"), Some("true"));
    }

    /// A MIDI stream claims no audio layout.
    #[test]
    fn a_midi_stream_claims_no_audio() {
        let props = stream_props(
            StreamKey {
                midi: true,
                ..CAPTURE
            },
            "livemix.in.bridge.midi",
            &ext("Midi-Bridge", &[]),
            false,
            &[],
            &Common::new(None),
        );

        assert_eq!(get(&props, "media.class"), Some("Stream/Input/Midi"));
        assert_eq!(get(&props, "audio.channels"), None);
    }
}
