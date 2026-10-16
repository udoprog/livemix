//! livemix's capture and playback streams: one node for each strip, standing
//! for as long as the strip does, whether or not any rule links it.
//!
//! An input strip is a capture stream and an output strip a playback stream,
//! labelled with the strip's name and named after its id, so a rename moves
//! the label and never the node. Audio and MIDI go on separate streams, so
//! each one has an honest media class. A strip with a separate device carries
//! its audio there instead, and has a stream only for its MIDI. livemix links
//! them itself: `node.autoconnect` is off, and `node.dont-move` keeps desktop
//! mixers from offering to move them.
//!
//! A strip recording from several nodes gives its stream several upstream
//! peers, so whatever follows links upstream through livemix (WirePlumber's
//! Bluetooth autoswitch, for one) finds only one of them.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail};
use api::{PortId as ApiPortId, Signal};
use client::events::ObjectKind;
use client::{ClientNodeId, Direction, PortId, Stream};
use protocol::{Properties, prop};

use super::device::publish_node_format;
use super::format::{LIVEMIX_PORT, PortRole, add_port_params, format_dsp, port_names};
use super::{Bridge, Common};

/// Which stream a strip channel is carried on: the strip's, in its direction,
/// and its MIDI apart from its audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct StreamKey {
    pub(super) direction: Direction,
    pub(super) strip: ApiPortId,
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
    /// The strip each port's channel belongs to; none for a port kept only
    /// while its output retires.
    pub(super) strips: BTreeMap<PortId, ApiPortId>,
    /// The volume last said of the stream; see `stream_volume`.
    pub(super) published: Option<super::stream_volume::Levels>,
}

/// The `node.name` of a strip's stream: `livemix.in.<strip>` for a capture,
/// `livemix.out.<strip>` for a playback, with `.midi` after either for MIDI.
/// Made from the strip's id, which survives renames and restarts.
pub(super) fn stream_node_name(key: StreamKey) -> String {
    let side = match key.direction {
        Direction::Input => "in",
        Direction::Output => "out",
    };

    let mut name = format!("livemix.{side}.{}", key.strip);

    if key.midi {
        name.push_str(".midi");
    }

    name
}

/// Everything a stream's node says about itself. `label` is the strip's
/// name; `monitor` says every node it records from is a sink's monitor.
pub(super) fn stream_props(
    key: StreamKey,
    name: &str,
    label: &str,
    monitor: bool,
    positions: &[&str],
    common: &Common,
) -> Vec<(&'static str, String)> {
    let label = if label.is_empty() {
        key.strip.to_string()
    } else {
        label.to_owned()
    };

    let (class, kind) = match (key.direction, key.midi) {
        (Direction::Input, false) => ("Stream/Input/Audio", "Audio"),
        (Direction::Output, false) => ("Stream/Output/Audio", "Audio"),
        (Direction::Input, true) => ("Stream/Input/Midi", "Midi"),
        (Direction::Output, true) => ("Stream/Output/Midi", "Midi"),
    };

    let mut props = vec![
        (prop::NODE_NAME.as_str(), name.to_owned()),
        // No media.name: a patchbay shows it after the description, so the
        // strip's name would read twice, where livemix's devices carry none.
        (prop::NODE_DESCRIPTION.as_str(), label.clone()),
        (prop::NODE_NICK.as_str(), label),
        (prop::MEDIA_CLASS.as_str(), class.to_owned()),
        (prop::MEDIA_TYPE.as_str(), kind.to_owned()),
        (prop::NODE_AUTOCONNECT.as_str(), "false".to_owned()),
        (prop::NODE_DONT_MOVE.as_str(), "true".to_owned()),
        (prop::STATE_RESTORE_PROPS.as_str(), "false".to_owned()),
        (prop::STATE_RESTORE_TARGET.as_str(), "false".to_owned()),
        (LIVEMIX_PORT, key.strip.to_string()),
    ];

    match key.direction {
        Direction::Input => {
            props.push((prop::NODE_ALWAYS_PROCESS.as_str(), "true".to_owned()));

            let monitor = if monitor { "true" } else { "false" };
            props.push((prop::STREAM_MONITOR.as_str(), monitor.to_owned()));
            props.push((prop::NODE_PASSIVE.as_str(), monitor.to_owned()));
        }
        Direction::Output => props.extend(common.output_properties()),
    }

    if !key.midi {
        props.push((prop::AUDIO_CHANNELS.as_str(), positions.len().to_string()));
        props.push((prop::AUDIO_POSITION.as_str(), positions.join(",")));
    }

    match key.direction {
        Direction::Input => props.extend(common.capture_properties()),
        Direction::Output => props.extend(common.properties()),
    }

    props
}

/// **Whether a capture stream says it is recording.** Desktop microphone
/// indicators list the recording streams pipewire-pulse reports, and
/// KDE's (plasma-pa) leaves out a "virtual" stream, one reported with no
/// client, which pipewire-pulse does for a node with `node.virtual` set. So
/// a strip's capture stream is virtual, and says it is corked, while nothing
/// is linked to it, and stops being so once something is. The node itself
/// stays as it is and keeps running, so the mix's input side does not
/// change. A playback stream says nothing either way.
pub(super) fn recording_props(key: StreamKey, linked: bool) -> Vec<(&'static str, String)> {
    if key.direction != Direction::Input {
        return Vec::new();
    }

    let idle = if linked { "false" } else { "true" };

    vec![
        (prop::NODE_VIRTUAL.as_str(), idle.to_owned()),
        (PULSE_CORKED, idle.to_owned()),
    ]
}

/// What pipewire-pulse reports as a stream's corked flag, when set.
const PULSE_CORKED: &str = "pulse.corked";

/// One port a stream should have: the strip channel it carries, which strip
/// and which of its channels that is, or `None` for a port kept only while its
/// strip's output retires.
type Wanted = BTreeMap<PortId, Option<(ApiPortId, usize)>>;

impl Bridge {
    /// The stream `port`'s `channel` is carried on, or `None` where it is
    /// carried by the strip's virtual device instead.
    pub(super) fn stream_key(&self, port: ApiPortId, channel: usize) -> Option<StreamKey> {
        let mapping = self.to_port.get(&port)?;
        let audio = channel < mapping.audio_channels;

        if audio && mapping.device.is_some() {
            return None;
        }

        Some(StreamKey {
            direction: mapping.direction,
            strip: port,
            midi: !audio,
        })
    }

    /// **Every stream there should be, and its ports**: one per strip and
    /// signal, carrying every channel of that signal, whatever the rules
    /// wire. A retiring output keeps the ports it has until it has drained.
    pub(super) fn wanted_streams(&self) -> BTreeMap<StreamKey, Wanted> {
        let mut wanted = BTreeMap::<StreamKey, Wanted>::new();

        for (&strip, mapping) in &self.to_port {
            for (channel, &id) in mapping.channels.iter().enumerate() {
                let Some(key) = self.stream_key(strip, channel) else {
                    continue;
                };

                wanted
                    .entry(key)
                    .or_default()
                    .insert(id, Some((strip, channel)));
            }
        }

        for retirement in &self.retiring {
            for (key, node) in &self.streams {
                if key.strip != retirement.id || key.direction != Direction::Output {
                    continue;
                }

                for id in node.ports.keys() {
                    if retirement.mapping.channels.contains(id) {
                        wanted.entry(*key).or_default().entry(*id).or_insert(None);
                    }
                }
            }
        }

        wanted
    }

    /// The capture streams recording only from sinks' monitors: every port
    /// the rules wire them to is a monitor port.
    pub(super) fn monitor_streams(&self) -> BTreeSet<StreamKey> {
        let mut monitor = BTreeMap::<StreamKey, bool>::new();

        for (glid, wires) in self.wanted_wires() {
            let Some(desired) = self.graph.desired.get(&glid) else {
                continue;
            };

            for wire in wires {
                let Some(key) = self.stream_key(desired.port, wire.channel as usize) else {
                    continue;
                };

                if key.direction != Direction::Input {
                    continue;
                }

                let is = self
                    .graph
                    .ports_seen
                    .get(&api::GlobalId::new(wire.port.get()))
                    .is_some_and(|port| {
                        port.props.get(prop::PORT_MONITOR.as_str()) == Some("true")
                    });

                *monitor.entry(key).or_insert(true) &= is;
            }
        }

        monitor
            .into_iter()
            .filter_map(|(key, all)| all.then_some(key))
            .collect()
    }

    /// Make the streams match the strips: open one for every strip that has
    /// none, close those whose strip has gone, and build each one's ports.
    pub(super) fn reconcile_streams(&mut self, rate: u32, stream: &mut Stream) -> Result<()> {
        let wanted = self.wanted_streams();
        let monitor = self.monitor_streams();
        let linked = self.linked_streams(stream);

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
            let monitor = monitor.contains(&key);
            let linked = linked.contains(&key);

            if !self.streams.contains_key(&key) {
                self.open_stream(key, monitor, stream)?;
            }

            self.sync_stream_ports(key, &ports, monitor, linked, rate, stream)?;
        }

        Ok(())
    }

    /// The streams with a link on any of their ports, whoever made it.
    fn linked_streams(&self, stream: &Stream) -> BTreeSet<StreamKey> {
        let mut linked = BTreeSet::new();

        for (key, node) in &self.streams {
            let ports = node
                .ports
                .values()
                .filter_map(|&local| stream.own_port_global(node.node, key.direction, local))
                .collect::<Vec<_>>();

            if stream
                .graph_connections()
                .any(|link| ports.contains(&link.output_port) || ports.contains(&link.input_port))
            {
                linked.insert(*key);
            }
        }

        linked
    }

    /// Stand a stream up for `key`.
    fn open_stream(&mut self, key: StreamKey, monitor: bool, stream: &mut Stream) -> Result<()> {
        let name = stream_node_name(key);
        let label = self
            .labels
            .get(&key.strip)
            .map_or("", |label| label.name.as_str());

        let mut properties = Properties::new();

        let props = stream_props(key, &name, label, monitor, &[], &self.common);

        for (k, value) in props.into_iter().chain(recording_props(key, false)) {
            properties.insert(k, &value);
        }

        let ObjectKind::Node(node) = stream.create_object("client-node", &properties)? else {
            bail!("Asked for a client node for {name} and was given something else");
        };

        stream.client_node_set_active(node, true)?;

        tracing::info!(?key, %name, ?node, "Opened a stream");

        self.streams.insert(
            key,
            StreamNode {
                node,
                name,
                ports: BTreeMap::new(),
                format: None,
                strips: BTreeMap::new(),
                published: None,
            },
        );

        self.endpoints_dirty = true;
        self.graph.dirty = true;
        Ok(())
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
            self.graph.dirty = true;
        }

        Ok(())
    }

    /// Build one stream's ports to what is wanted of it, and restate what it
    /// says about itself.
    fn sync_stream_ports(
        &mut self,
        key: StreamKey,
        wanted: &Wanted,
        monitor: bool,
        linked: bool,
        rate: u32,
        stream: &mut Stream,
    ) -> Result<()> {
        let signal = if key.midi {
            Signal::Midi
        } else {
            Signal::Audio
        };
        let label = self.labels.get(&key.strip).map(|label| label.name.clone());

        let role = match key.direction {
            Direction::Input => PortRole::StreamInput,
            Direction::Output => PortRole::StreamOutput,
        };

        let named = wanted
            .iter()
            .filter_map(|(&id, strip)| {
                let (strip, channel) = (*strip)?;
                let label = self.labels.get(&strip)?;
                let names = port_names(
                    role,
                    &label.name,
                    label.channel,
                    label.kind,
                    signal,
                    channel,
                );
                Some((id, names))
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

        for (id, names) in &named {
            let Some(&local) = node.ports.get(id) else {
                continue;
            };

            let port = stream
                .node_mut(node_id)?
                .ports
                .get_mut(key.direction, local)?;
            changed |= port.props.insert(prop::PORT_NAME, &names.name);
            changed |= port.props.insert(prop::PORT_ALIAS, &names.alias);
            changed |= port.props.insert(prop::PORT_GROUP, names.group);

            if let Some(audio_channel) = &names.channel {
                changed |= port.props.insert(prop::AUDIO_CHANNEL, audio_channel);
                positions.push(audio_channel.as_ref());
            }
        }

        {
            let client_node = stream.node_mut(node_id)?;

            if let Some(label) = &label {
                let props = stream_props(key, &node.name, label, monitor, &positions, &self.common);

                for (k, value) in props {
                    changed |= client_node.set_prop(k, &value);
                }
            }

            for (k, value) in recording_props(key, linked) {
                changed |= client_node.set_prop(k, &value);
            }
        }

        let strips = wanted
            .iter()
            .filter_map(|(&id, strip)| Some((id, (*strip)?.0)))
            .collect::<BTreeMap<_, _>>();

        if node.strips != strips {
            node.strips = strips;
            node.published = None;
        }

        let format = (rate, node.ports.len());

        if !key.midi && node.format != Some(format) {
            node.format = Some(format);
            node.published = None;
            publish_node_format(stream, node_id, key.direction, false, rate, format.1)?;
        }

        if changed {
            self.endpoints_dirty = true;
            self.graph.dirty = true;
            stream.node_updated(node_id);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::bridge::{Label, PortMapping};
    use super::*;

    fn get<'a>(props: &'a [(&'static str, String)], key: &str) -> Option<&'a str> {
        props
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_str())
    }

    const STRIP: ApiPortId = ApiPortId::new(0x1234);

    const CAPTURE: StreamKey = StreamKey {
        direction: Direction::Input,
        strip: STRIP,
        midi: false,
    };

    const PLAYBACK: StreamKey = StreamKey {
        direction: Direction::Output,
        strip: STRIP,
        midi: false,
    };

    /// **A stream is named after its strip's id**, so renaming the strip
    /// moves only its label, and MIDI goes apart from audio.
    #[test]
    fn a_stream_is_named_for_its_strip() {
        assert_eq!(stream_node_name(CAPTURE), format!("livemix.in.{STRIP}"));
        assert_eq!(stream_node_name(PLAYBACK), format!("livemix.out.{STRIP}"));
        assert_eq!(
            stream_node_name(StreamKey {
                midi: true,
                ..CAPTURE
            }),
            format!("livemix.in.{STRIP}.midi")
        );

        let common = Common::new(None);
        let name = stream_node_name(CAPTURE);
        let before = stream_props(CAPTURE, &name, "Guitar", false, &["MONO"], &common);
        let after = stream_props(CAPTURE, &name, "Bass", false, &["MONO"], &common);

        assert_eq!(get(&before, "node.name"), get(&after, "node.name"));
        assert_eq!(get(&before, "node.description"), Some("Guitar"));
        assert_eq!(get(&after, "node.description"), Some("Bass"));
        assert_eq!(get(&after, "media.name"), None);

        let unnamed = stream_props(CAPTURE, &name, "", false, &["MONO"], &common);
        assert_eq!(
            get(&unnamed, "node.description"),
            Some(STRIP.to_string().as_str())
        );
    }

    /// **A capture is a recording stream of livemix's**, which is what
    /// WirePlumber's Bluetooth autoswitch and a desktop's microphone indicator
    /// look for, and a playback a playing one. Neither is linked by the session
    /// manager, moved by a desktop mixer or restored from saved state.
    #[test]
    fn a_stream_says_what_it_is_and_who_links_it() {
        let common = Common::new(Some("livemix".to_owned()));

        let capture = stream_props(
            CAPTURE,
            "livemix.in.x",
            "Microphone",
            false,
            &["FL", "FR"],
            &common,
        );

        assert_eq!(get(&capture, "media.class"), Some("Stream/Input/Audio"));
        assert_eq!(get(&capture, "node.description"), Some("Microphone"));
        assert_eq!(get(&capture, "media.name"), None);
        assert_eq!(get(&capture, "node.autoconnect"), Some("false"));
        assert_eq!(get(&capture, "node.dont-move"), Some("true"));
        assert_eq!(get(&capture, "node.always-process"), Some("true"));
        assert_eq!(get(&capture, "state.restore-props"), Some("false"));
        assert_eq!(get(&capture, "state.restore-target"), Some("false"));
        assert_eq!(get(&capture, "audio.channels"), Some("2"));
        assert_eq!(get(&capture, "audio.position"), Some("FL,FR"));
        assert_eq!(get(&capture, "node.trigger"), None);
        assert_eq!(get(&capture, "stream.monitor"), Some("false"));
        assert_eq!(get(&capture, "application.name"), Some("livemix"));
        assert_eq!(get(&capture, "application.icon-name"), Some("livemix"));
        assert!(get(&capture, "node.group").is_some());
        assert_eq!(get(&capture, "node.link-group"), None);

        let playback = stream_props(PLAYBACK, "livemix.out.x", "Mic", false, &["MONO"], &common);

        assert_eq!(get(&playback, "media.class"), Some("Stream/Output/Audio"));
        assert_eq!(get(&playback, "node.trigger"), Some("true"));
        assert_eq!(get(&playback, "node.always-process"), None);
        assert_eq!(get(&playback, "node.async"), Some("false"));

        let mut async_common = Common::new(None);
        async_common.async_outputs = true;

        let late = stream_props(
            PLAYBACK,
            "livemix.out.x",
            "Mic",
            false,
            &["MONO"],
            &async_common,
        );
        assert_eq!(get(&late, "node.async"), Some("true"));
        assert_eq!(get(&late, "node.trigger"), Some("true"));

        let capture = stream_props(
            CAPTURE,
            "livemix.in.x",
            "Mic",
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
            "Speakers",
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
            "livemix.in.x.midi",
            "Keys",
            false,
            &[],
            &Common::new(None),
        );

        assert_eq!(get(&props, "media.class"), Some("Stream/Input/Midi"));
        assert_eq!(get(&props, "audio.channels"), None);
    }

    fn strip(bridge: &mut Bridge, id: ApiPortId, direction: Direction, audio: u32, midi: bool) {
        let first = bridge.to_port.len() as u32 * 10;

        bridge.to_port.insert(
            id,
            PortMapping {
                direction,
                channels: (first..first + audio + u32::from(midi))
                    .map(PortId::new)
                    .collect(),
                audio_channels: audio as usize,
                device: None,
                slot: 0,
            },
        );

        bridge.labels.insert(
            id,
            Label {
                name: "strip".to_owned(),
                channel: api::Channel::default(),
                kind: api::Kind::Stereo,
                control: crate::shared::AtomicState::shared(crate::shared::State::default()),
                hold: api::AppHold::Suggest,
            },
        );
    }

    /// **Every strip has its stream whether or not a rule links it**, with a
    /// port for each of its channels; a strip with MIDI has a MIDI stream
    /// beside it, and a separate device carries the audio instead.
    #[test]
    fn every_strip_has_a_stream_without_any_rule() {
        let mut bridge = Bridge::new(std::sync::Arc::default(), None);

        let (mic, out, keys) = (ApiPortId::new(1), ApiPortId::new(2), ApiPortId::new(3));
        strip(&mut bridge, mic, Direction::Input, 2, false);
        strip(&mut bridge, out, Direction::Output, 1, false);
        strip(&mut bridge, keys, Direction::Input, 2, true);

        assert!(bridge.graph.desired.is_empty());

        let wanted = bridge.wanted_streams();
        let keys_of = |strip| {
            wanted
                .iter()
                .filter(|(key, _)| key.strip == strip)
                .map(|(key, ports)| (key.direction, key.midi, ports.len()))
                .collect::<Vec<_>>()
        };

        assert_eq!(keys_of(mic), [(Direction::Input, false, 2)]);
        assert_eq!(keys_of(out), [(Direction::Output, false, 1)]);
        assert_eq!(
            keys_of(keys),
            [(Direction::Input, false, 2), (Direction::Input, true, 1)]
        );

        if let Some(mapping) = bridge.to_port.get_mut(&mic) {
            mapping.device = Some(0);
        }

        assert!(
            bridge.wanted_streams().keys().all(|key| key.strip != mic),
            "a separate device is the strip's node"
        );
    }

    /// **A capture stream counts as recording only while it is linked.**
    /// Unlinked, it is reported with no client (`node.virtual`), which KDE's
    /// microphone indicator leaves out, and as corked; a playback stream is
    /// left alone.
    #[test]
    fn a_capture_records_only_while_linked() {
        let idle = recording_props(CAPTURE, false);
        assert_eq!(get(&idle, "node.virtual"), Some("true"));
        assert_eq!(get(&idle, "pulse.corked"), Some("true"));

        let live = recording_props(CAPTURE, true);
        assert_eq!(get(&live, "node.virtual"), Some("false"));
        assert_eq!(get(&live, "pulse.corked"), Some("false"));

        assert!(recording_props(PLAYBACK, false).is_empty());

        let common = Common::new(None);
        let props = stream_props(CAPTURE, "livemix.in.x", "Mic", false, &["MONO"], &common);
        assert_eq!(
            get(&props, "node.always-process"),
            Some("true"),
            "an unlinked capture still runs every cycle"
        );
    }
}
