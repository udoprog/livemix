//! Turning what the desk says into what the mixer runs, on Windows.
//!
//! Most of this is not here: attaching a strip's fader, making a bus and wiring a
//! send are all [`crate::audio::control`], shared with the PipeWire backend. What
//! is left is the one thing that is a question about the audio stack — which
//! livemix port is carried by which endpoint channel, and so what transport index
//! each channel of each strip sits at.
//!
//! A link is what binds a strip to a device. `super::publish` puts every WASAPI
//! endpoint into the graph model in the vocabulary the rules are written in, so
//! [`control::matching_ports`](crate::audio::control::matching_ports) is the same
//! matcher on both platforms. What differs is what a match means: on PipeWire it
//! asks the daemon for a link, and here livemix opens the endpoint itself.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use api::{Direction, GlobalId, PortId as ApiPortId};

use crate::SharedClient;
use crate::audio::control;
use crate::mixer::{Format, PortIndex, Processor};
use crate::shared::{AtomicState, ClientEvent};

/// A dense run of slots, per direction.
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

/// Where one livemix port sits in the mixer, and what carries each of its
/// channels.
struct Mapping {
    direction: Direction,
    slot: usize,
    channels: Vec<Vec<PortIndex>>,
}

/// The desk, as this backend has to run it.
#[derive(Default)]
pub(super) struct Control {
    to_port: HashMap<ApiPortId, Mapping>,
    inputs: Slots,
    outputs: Slots,
    dcas: Vec<std::sync::Arc<AtomicState>>,
    tracks: control::TrackScratch,
}

impl Control {
    /// Drain what the client has said and reconcile the mixer against it.
    pub(super) fn update(&mut self, client: &SharedClient, mixer: &mut Processor) -> Result<bool> {
        let mut moved = false;

        // **The arms below are the ones that are this backend's.** Everything
        // that is no question about an audio stack — a bus, a route, a plugin,
        // a DCA — is answered by the shared pass before the event reaches the
        // match, and the tail every pass ends with is its too. See
        // `audio::control::Reconcile`.
        let mut pass = control::Reconcile::begin(mixer, client);

        while let Some((_, event)) = client.next() {
            let Some(event) = pass.event(
                mixer,
                client,
                &mut self.dcas,
                |id| self.to_port.get(&id).map(|m| (m.slot, m.direction)),
                event,
            ) else {
                continue;
            };

            match event {
                ClientEvent::PortUpdated(id) => {
                    let shared = client.shared();
                    let ports = shared.shared_ports();

                    let Some(p) = ports.get(id) else {
                        continue;
                    };

                    let is_new = !self.to_port.contains_key(&id);
                    let direction = p.direction;
                    let wanted = p.kind.channels();

                    let mut mapping = match self.to_port.remove(&id) {
                        Some(mapping) => mapping,
                        None => Mapping {
                            direction,
                            slot: self.slots(direction).alloc(),
                            channels: Vec::new(),
                        },
                    };

                    // Narrowing drops trailing channels and widening adds
                    // unbound ones. The first channel is never removed, so the
                    // slot every route is keyed on survives a layout change.
                    mapping.channels.resize_with(wanted, Vec::new);

                    control::attach_port(
                        mixer,
                        &shared,
                        &mut self.dcas,
                        id,
                        p,
                        mapping.slot,
                        direction,
                        // Nothing: this backend keeps several indices per channel,
                        // which the shared helper has no shape for, so it does
                        // its own registering below.
                        &[],
                        is_new,
                    );

                    register(mixer, &mapping);

                    self.to_port.insert(id, mapping);

                    pass.attach(api::ChainHost::Port { id });

                    // A port that changed width has different channels to bind:
                    // one that widened has a channel a rule was already written
                    // for, and one that narrowed has a channel whose binding has
                    // to come down.
                    moved = true;
                }
                ClientEvent::PortRemoved(id) => {
                    let Some(mapping) = self.to_port.remove(&id) else {
                        continue;
                    };

                    for index in mapping.channels.iter().flatten() {
                        mixer.set_format(mapping.direction, *index, None);

                        match mapping.direction {
                            Direction::Input => mixer.input_channels.remove(*index),
                            Direction::Output => mixer.output_channels.remove(*index),
                        }
                    }

                    control::remove_port(mixer, mapping.slot, mapping.direction);
                    self.slots(mapping.direction).release(mapping.slot);
                    moved = true;
                }
                // A link moving, going, or being asked for again is a rebind:
                // the links themselves are read from shared state when the
                // bindings are worked out, so all any of these has to say is
                // that the answer may have changed.
                ClientEvent::GraphLinkUpdated(..)
                | ClientEvent::GraphLinkReapplied(_)
                | ClientEvent::GraphLinkRemoved(..) => {
                    moved = true;
                }
                // **The block size is a property of the open streams**, so a
                // different one being wanted is answered by opening them again.
                // Reported as a move rather than acted on here: what is open is
                // the caller's, and it already knows how to carry across what has
                // not changed. See `AudioBackend::bind`.
                ClientEvent::ConfigChanged(key) if key == api::GraphConfig::KEY => {
                    moved = true;
                }
                // And the same for one device's own period, which is the same
                // property of the same streams asked about one endpoint rather
                // than about the desk. `bind` reopens only what the answer moved
                // for; a device nobody touched keeps the stream it has.
                ClientEvent::ConfigChanged(key) if key == api::DevicePeriods::KEY => {
                    moved = true;
                }
                // Everything else is either something this backend has no answer
                // for yet, or something that does not change what it runs.
                _ => {}
            }
        }

        let strips = self
            .to_port
            .iter()
            .map(|(&id, m)| (id, (m.slot, m.direction)))
            .collect::<HashMap<_, _>>();

        pass.finish(mixer, client, &mut self.dcas, &mut self.tracks, &strips);

        Ok(moved)
    }

    /// The slot allocator for one direction.
    fn slots(&mut self, direction: Direction) -> &mut Slots {
        match direction {
            Direction::Input => &mut self.inputs,
            Direction::Output => &mut self.outputs,
        }
    }

    /// Which endpoints every enabled link names, and which channel of each.
    pub(super) fn bindings(
        &self,
        client: &SharedClient,
        nodes: &BTreeMap<GlobalId, api::GraphNode>,
        ports: &BTreeMap<GlobalId, api::GraphPort>,
    ) -> Vec<Binding> {
        let mut bindings = Vec::new();

        // Read under their own lock, which is held across the matching below:
        // this is the control plane, and a rule being edited while it is
        // matched is answered by the rebind that edit will ask for.
        let shared = client.shared();
        let links = shared.graph_links().lock();

        // **A desk that will not make a sound is a question about this table.**
        // Left in at `trace`, which nothing turns on by accident, because the two
        // ways it goes wrong look identical from outside — no rules to apply, or
        // rules that apply to nothing — and telling them apart is the whole of
        // the diagnosis. `RUST_LOG=livemix::audio=trace`.
        if tracing::enabled!(tracing::Level::TRACE) {
            tracing::trace!(
                wanted = links.len(),
                nodes = nodes.len(),
                ports = ports.len(),
                "Binding the desk to what has been published"
            );

            for port in ports.values() {
                tracing::trace!(
                    node = ?port.node,
                    endpoint = ?nodes.get(&port.node).and_then(|n| n.name()),
                    direction = ?port.direction,
                    name = ?port.name(),
                    "Published"
                );
            }
        }

        for want in links.values() {
            if !want.enabled {
                tracing::trace!(port = ?want.port, channel = want.channel, "Rule is disabled");
                continue;
            }

            // A rule may name several ports, and every one of them is wired: two
            // microphones both matching "the ones called input" is two sources
            // into one strip, which is a decision the rule made.
            let matched = control::matching_ports(nodes, ports, &want.rule, want.direction);

            tracing::trace!(
                port = ?want.port,
                channel = want.channel,
                direction = ?want.direction,
                matched = matched.len(),
                "Rule applied"
            );

            for (node, port) in matched {
                let Some(node) = nodes.get(&node) else {
                    continue;
                };

                let Some(endpoint) = node.name() else {
                    continue;
                };

                let Some(channel) = ports.get(&port).and_then(channel_of) else {
                    continue;
                };

                bindings.push(Binding {
                    endpoint: endpoint.to_owned(),
                    endpoint_channel: channel,
                    port: want.port,
                    port_channel: want.channel as usize,
                    direction: want.direction,
                });
            }
        }

        // **Stable, because the rules are walked out of a map.** Which order they
        // come in decides which endpoint is opened first and so what transport
        // port each binding lands on. Left to the map that came out differently
        // on every repatch, so patching one strip could move the audio of
        // another, and unpatching could move it back. Sorted, the same desk binds
        // the same way every time.
        bindings.sort_by(|a, b| {
            (&a.endpoint, a.endpoint_channel, a.port, a.port_channel).cmp(&(
                &b.endpoint,
                b.endpoint_channel,
                b.port,
                b.port_channel,
            ))
        });

        bindings
    }

    /// Point each bound channel at the transport index now carrying it, and tell
    /// the mixer where every strip's channels are.
    pub(super) fn rebind(
        &mut self,
        mixer: &mut Processor,
        rate: u32,
        bindings: &[(Binding, PortIndex)],
    ) {
        // **Taken down before they are put up.** The index maps a transport
        // index to a strip and a channel, so a binding that moved would
        // otherwise leave an entry behind delivering somebody else`s audio.
        for mapping in self.to_port.values_mut() {
            for channel in &mut mapping.channels {
                // Every index on the channel, since a channel may be carried by
                // more than one.
                for index in channel.drain(..) {
                    // **Cleared before the index is dropped, not after.** The
                    // format is reached *through* the index — it resolves the
                    // strip and the channel — so clearing it second would find
                    // nothing and leave a stale format behind on a channel
                    // nothing feeds.
                    mixer.set_format(mapping.direction, index, None);

                    match mapping.direction {
                        Direction::Input => mixer.input_channels.remove(index),
                        Direction::Output => mixer.output_channels.remove(index),
                    }
                }
            }
        }

        // Every binding arrives with a transport port of its own, so an endpoint
        // channel two strips are patched to is two ports and each strip gets one.
        // One port per endpoint channel would have the second patch take the
        // first's audio. See `Endpoints::port_for`.
        for (binding, index) in bindings {
            let index = *index;

            let Some(mapping) = self.to_port.get_mut(&binding.port) else {
                continue;
            };

            if mapping.direction != binding.direction {
                continue;
            }

            let Some(carried) = mapping.channels.get_mut(binding.port_channel) else {
                continue;
            };

            // Pushed rather than assigned: a channel patched to a second device
            // gains an index, it does not swap the one it had.
            carried.push(index);
        }

        for mapping in self.to_port.values() {
            register(mixer, mapping);

            for &index in mapping.channels.iter().flatten() {
                // Set, or the channel is skipped: one with no format does not match
                // the graph rate (see `mixer::format_matches`), leaving a strip
                // patched, drawn, metered at zero and silent. After the insert,
                // since the format is reached through the index it just made.
                // Audio, and only audio: WASAPI opens endpoints, and an endpoint
                // is a rendering or capture device. A MIDI port has no endpoint
                // to be opened as one, so this backend never stands one up and
                // a strip carrying `Signal::Midi` is simply not among the
                // mappings here. See `api::Signal`.
                mixer.set_format(mapping.direction, index, Some(Format::Audio { rate }));
            }
        }
    }
}

/// Tell the mixer which strip channel each transport index carries.
fn register(mixer: &mut Processor, mapping: &Mapping) {
    for (channel, carried) in mapping.channels.iter().enumerate() {
        for &index in carried {
            match mapping.direction {
                Direction::Input => mixer.input_channels.insert(index, mapping.slot, channel),
                Direction::Output => mixer.output_channels.insert(index, mapping.slot, channel),
            }
        }
    }
}

/// One channel of one strip, carried by one channel of one endpoint.
pub(super) struct Binding {
    pub(super) endpoint: String,
    pub(super) endpoint_channel: usize,
    pub(super) port: ApiPortId,
    pub(super) port_channel: usize,
    pub(super) direction: Direction,
}

/// Which channel of its endpoint a published port carries.
fn channel_of(port: &api::GraphPort) -> Option<usize> {
    port.props.get(super::publish::CHANNEL)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::Slots;

    /// **A slot is what every route into a strip is keyed on**, so one given back
    /// has to be the next one handed out — otherwise a desk that has had strips
    /// added and removed all day walks a `Processor::inputs` full of holes, once
    /// per cycle, forever.
    #[test]
    fn a_slot_given_back_is_handed_out_again() {
        let mut slots = Slots::default();

        assert_eq!(slots.alloc(), 0);
        assert_eq!(slots.alloc(), 1);
        assert_eq!(slots.alloc(), 2);

        slots.release(1);
        assert_eq!(slots.alloc(), 1, "the freed slot should come back first");

        // And once the free list is empty it goes on counting rather than
        // repeating.
        assert_eq!(slots.alloc(), 3);
    }
}

#[cfg(test)]
pub(super) mod binding_tests {
    use std::collections::BTreeMap;

    use api::{
        AudioBackendKind, Direction, GlobalId, GraphLinkId, GraphNode, GraphPort,
        PortId as ApiPortId, Rule,
    };

    use super::{Control, Format, Mapping};
    use crate::audio::platform::windows::publish::CHANNEL;
    use crate::config::{Config, GraphLink};
    use crate::shared::Shared;

    /// One stored link, as a test states it: which channel of which strip,
    /// facing which way, wired to whatever the rule names, and whether it is
    /// on.
    pub(super) type Link = (GraphLinkId, ApiPortId, u32, Direction, &'static str, bool);

    /// A desk with these persistent links stored on it.
    pub(super) fn desk(links: impl IntoIterator<Item = Link>) -> Shared {
        let mut config = Config::default_desk();

        for (id, port, channel, direction, rule, enabled) in links {
            config.graph_links.push(GraphLink {
                id,
                port,
                channel,
                direction,
                rule: Rule::parse(rule).expect("a rule"),
                enabled,
            });
        }

        Shared::from_config(&config).expect("a desk")
    }

    /// A capture endpoint as `publish` would put it in the patchbay: a source,
    /// with an output port per channel.
    pub(super) fn published() -> (BTreeMap<GlobalId, GraphNode>, BTreeMap<GlobalId, GraphPort>) {
        let node_id = GlobalId::new(1);

        let mut props = api::Props::default();
        props.insert("node.name", "{0.0.1.00000000}.{mic}");
        props.insert("node.description", "Line In");
        props.insert("media.class", "Audio/Source");
        props.insert(api::graph::BACKEND, AudioBackendKind::Wasapi.name());

        let mut nodes = BTreeMap::new();
        nodes.insert(node_id, GraphNode { id: node_id, props });

        let mut ports = BTreeMap::new();

        for (at, channel) in ["FL", "FR"].into_iter().enumerate() {
            let id = GlobalId::new(10 + at as u32);

            let mut props = api::Props::default();
            props.insert("port.name", format!("capture_{channel}"));
            props.insert("audio.channel", channel);
            props.insert(CHANNEL, at.to_string());

            ports.insert(
                id,
                GraphPort {
                    id,
                    node: node_id,
                    // A source's ports are outputs: they are read from.
                    direction: Direction::Output,
                    props,
                },
            );
        }

        (nodes, ports)
    }

    /// **A rule drawn against a WASAPI endpoint has to resolve to a device and a
    /// channel of it.** That is the whole of what makes the patchbay mean the
    /// same thing on Windows as on Linux, and none of it is checked anywhere
    /// else: the matcher is shared, but what a match *means* here is opening a
    /// device, and it is named by `node.name` rather than by any id.
    #[test]
    fn a_rule_binds_a_strip_to_an_endpoint_channel() {
        let (nodes, ports) = published();
        let control = Control::default();

        let port = ApiPortId::new(7);

        // Channel one of the strip, wired to the right-hand side of the endpoint.
        let shared = desk([(
            GraphLinkId::new(1),
            port,
            1,
            Direction::Input,
            "audio.channel = \"FR\"",
            true,
        )]);
        let client = shared.notify_client();

        let bindings = control.bindings(&client, &nodes, &ports);

        assert_eq!(
            bindings.len(),
            1,
            "one rule, one matching port, one binding"
        );

        let binding = &bindings[0];
        assert_eq!(binding.endpoint, "{0.0.1.00000000}.{mic}");
        assert_eq!(binding.endpoint_channel, 1, "FR is channel one");
        assert_eq!(binding.port, port);
        assert_eq!(binding.port_channel, 1);
        assert_eq!(binding.direction, Direction::Input);
    }

    /// A link that is switched off names nothing, which is how a patch is muted
    /// without being forgotten.
    #[test]
    fn a_disabled_link_binds_nothing() {
        let (nodes, ports) = published();
        let control = Control::default();

        let shared = desk([(
            GraphLinkId::new(1),
            ApiPortId::new(7),
            0,
            Direction::Input,
            "audio.channel = \"FL\"",
            false,
        )]);
        let client = shared.notify_client();

        assert!(control.bindings(&client, &nodes, &ports).is_empty());
    }

    /// **The desk`s own direction decides which side is matched.** An input of
    /// the desk is fed by an *output* out there, so a rule on an output strip
    /// must not match the capture ports above — getting this backwards would wire
    /// every microphone to every speaker strip.
    #[test]
    fn an_output_strip_does_not_match_a_source() {
        let (nodes, ports) = published();
        let control = Control::default();

        let shared = desk([(
            GraphLinkId::new(1),
            ApiPortId::new(7),
            0,
            Direction::Output,
            "audio.channel = \"FL\"",
            true,
        )]);
        let client = shared.notify_client();

        assert!(
            control.bindings(&client, &nodes, &ports).is_empty(),
            "an output strip matched a capture endpoint"
        );
    }

    /// **A channel nothing names ends up unbound, and that is how unpatching
    /// works.** `rebind` clears before it sets, so a strip whose link was deleted
    /// stops being fed rather than going on carrying whatever index it had.
    #[test]
    fn rebinding_takes_down_what_is_no_longer_named() {
        use crate::mixer::{PortIndex, Processor};

        use super::Binding;

        let mut control = Control::default();
        let port = ApiPortId::new(7);

        control.to_port.insert(
            port,
            Mapping {
                direction: Direction::Input,
                slot: 0,
                channels: vec![Vec::new(), Vec::new()],
            },
        );

        let mut mixer = Processor::new();

        // The strip has to exist in the mixer for a format to be set on it,
        // which `attach_port` would have done on a real pass.
        {
            let data = crate::mixer::entry(&mut mixer.inputs, 0);
            data.channels.push(crate::mixer::PortChannel::default());
        }

        let bound = [(
            Binding {
                endpoint: "mic".to_owned(),
                endpoint_channel: 0,
                port,
                port_channel: 0,
                direction: Direction::Input,
            },
            PortIndex::new(3),
        )];

        control.rebind(&mut mixer, 48_000, &bound);

        assert_eq!(
            mixer.input_channels.get(PortIndex::new(3)),
            Some((0, 0)),
            "the bound channel should resolve to slot zero, channel zero"
        );

        // **A channel with no format is skipped by the mixer entirely.** Binding
        // it and leaving the format unset is a strip that is patched, drawn, and
        // silent — which is what this asserts against.
        assert_eq!(
            mixer.inputs[0].channels[0].format,
            Some(Format::Audio { rate: 48_000 }),
            "a bound channel was left without a format, which the mixer skips"
        );

        // And with nothing named, the index is empty again.
        control.rebind(&mut mixer, 48_000, &[]);

        assert_eq!(
            mixer.input_channels.get(PortIndex::new(3)),
            None,
            "an unpatched channel went on being fed"
        );
    }
}

#[cfg(test)]
mod initialize_tests {
    use api::{Direction, GraphLinkId, Rule};

    use super::Control;
    use super::binding_tests::published;
    use crate::config::{Config, GraphLink};
    use crate::mixer::Processor;
    use crate::shared::Shared;

    /// **The desk is older than the backend, so the backend has to ask for it.**
    #[test]
    fn a_stored_patch_only_binds_once_the_desk_has_been_asked_for() {
        let (nodes, ports) = published();

        let mut config = Config::default_desk();

        let port = config
            .ports
            .iter()
            .find(|p| p.direction == Direction::Input)
            .expect("the default desk has input channels")
            .id;

        config.graph_links.push(GraphLink {
            id: GraphLinkId::new(1),
            port,
            channel: 0,
            direction: Direction::Input,
            rule: Rule::parse("audio.channel = \"FL\"").expect("a rule"),
            enabled: true,
        });

        let shared = Shared::from_config(&config).expect("a desk");

        // A client that was never asked to restate what is already there.
        let cold = shared.notify_client();
        let mut control = Control::default();
        control
            .update(&cold, &mut Processor::new())
            .expect("draining a fresh client");

        assert!(
            control.bindings(&cold, &nodes, &ports).is_empty(),
            "a client that was not initialized cannot know about a stored patch"
        );

        // And the same client, asked.
        let warm = shared.notify_client();
        warm.initialize();
        let mut control = Control::default();
        control
            .update(&warm, &mut Processor::new())
            .expect("draining an initialized client");

        assert_eq!(
            control.bindings(&warm, &nodes, &ports).len(),
            1,
            "the stored patch should bind once the desk has been restated"
        );
    }
}

#[cfg(test)]
mod dca_tests {
    use std::collections::BTreeSet;

    use api::{DcaId, DcaTarget, Direction, Style};

    use super::Control;
    use crate::config::{Config, Dca};
    use crate::mixer::Processor;
    use crate::shared::Shared;

    /// **A DCA rides strips that already exist, so assigning one has to reach
    /// them.**
    #[test]
    fn a_dca_assigned_while_running_reaches_the_strip() {
        let dca_id = DcaId::new(1);

        let mut config = Config::default_desk();

        let port = config
            .ports
            .iter()
            .find(|p| p.direction == Direction::Input)
            .expect("the default desk has input channels")
            .id;

        config.dcas.insert(
            dca_id,
            Dca {
                id: dca_id,
                name: String::from("group"),
                style: Style::default(),
                order: 0,
                gain: 1.0,
                mute: false,
                solo: false,
                solo_safe: false,
                desktop: false,
                // Riding nothing yet: the assignment is the thing under test.
                targets: BTreeSet::new(),
            },
        );

        let shared = Shared::from_config(&config).expect("a desk");
        let client = shared.notify_client();
        client.initialize();

        let mut control = Control::default();
        let mut mixer = Processor::new();
        control
            .update(&client, &mut mixer)
            .expect("the desk as it stands");

        let slot = control
            .to_port
            .get(&port)
            .expect("the strip should have been attached")
            .slot;

        assert!(
            mixer.inputs[slot].dynamics.dcas.is_empty(),
            "nothing rides the strip before it is assigned"
        );

        client
            .shared()
            .assign_dca(dca_id, DcaTarget::Port { id: port }, true);

        control
            .update(&client, &mut mixer)
            .expect("draining the assignment");

        assert_eq!(
            mixer.inputs[slot].dynamics.dcas.len(),
            1,
            "the strip should be riding the DCA it was just assigned to"
        );
    }
}

#[cfg(test)]
mod unlink_tests {
    use api::{Direction, GraphLinkId, PortId as ApiPortId};

    use super::Control;
    use super::binding_tests::{desk, published};

    /// Taking one channel of a strip off its endpoint must leave the other where
    /// it was: a stereo pair is two links, and unlinking the right is not a
    /// statement about the left.
    #[test]
    fn unlinking_one_channel_leaves_the_other() {
        let (nodes, ports) = published();
        let control = Control::default();

        let port = ApiPortId::new(7);

        let shared = desk([
            (
                GraphLinkId::new(1),
                port,
                0,
                Direction::Input,
                "port.name = \"capture_FL\"",
                true,
            ),
            (
                GraphLinkId::new(2),
                port,
                1,
                Direction::Input,
                "port.name = \"capture_FR\"",
                true,
            ),
        ]);
        let client = shared.notify_client();

        assert_eq!(
            control.bindings(&client, &nodes, &ports).len(),
            2,
            "both channels"
        );

        // The right-hand link goes.
        client
            .shared()
            .graph_links()
            .lock()
            .remove(&GraphLinkId::new(2));

        let left = control.bindings(&client, &nodes, &ports);
        assert_eq!(left.len(), 1, "the left channel should survive");
        assert_eq!(left[0].port_channel, 0);
        assert_eq!(left[0].endpoint_channel, 0);
    }
}

#[cfg(test)]
mod order_tests {
    use api::{Direction, GraphLinkId, PortId as ApiPortId};

    use super::Control;
    use super::binding_tests::{desk, published};

    /// **The same desk has to bind the same way every time.**
    #[test]
    fn binding_order_does_not_depend_on_the_map() {
        let (nodes, ports) = published();

        // Enough rules that a hash map will not hand them back in insertion
        // order, inserted in a different order each time round.
        let order = |ids: [u32; 4]| {
            let control = Control::default();

            // Derived from the id rather than from where it sits, so every
            // ordering below describes the very same desk.
            let links = ids.map(|id| {
                let channel = id % 2;
                let name =
                    ["port.name = \"capture_FL\"", "port.name = \"capture_FR\""][(id % 2) as usize];

                (
                    GraphLinkId::new(u64::from(id)),
                    ApiPortId::new(u64::from(id)),
                    channel,
                    Direction::Input,
                    name,
                    true,
                )
            });

            let shared = desk(links);
            let client = shared.notify_client();

            control
                .bindings(&client, &nodes, &ports)
                .into_iter()
                .map(|b| (b.endpoint, b.endpoint_channel, b.port, b.port_channel))
                .collect::<Vec<_>>()
        };

        let first = order([1, 2, 3, 4]);
        assert_eq!(first.len(), 4, "every rule should bind");

        for ids in [[4, 3, 2, 1], [2, 4, 1, 3], [3, 1, 4, 2]] {
            assert_eq!(
                order(ids),
                first,
                "the same desk bound differently depending on insertion order"
            );
        }
    }
}

#[cfg(test)]
mod direction_tests {

    use api::{Direction, PortId as ApiPortId};

    use super::{Binding, Control, Mapping};
    use crate::mixer::{PortIndex, Processor};

    /// **An input index and an output index are not the same index.**
    #[test]
    fn the_two_directions_do_not_share_an_index_space() {
        let input = ApiPortId::new(1);
        let output = ApiPortId::new(2);

        let mut control = Control::default();

        for (port, direction) in [(input, Direction::Input), (output, Direction::Output)] {
            control.to_port.insert(
                port,
                Mapping {
                    direction,
                    slot: 0,
                    channels: vec![Vec::new()],
                },
            );
        }

        let mut mixer = Processor::new();

        crate::mixer::entry(&mut mixer.inputs, 0)
            .channels
            .push(crate::mixer::PortChannel::default());

        crate::mixer::entry(&mut mixer.outputs, 0)
            .channels
            .push(crate::mixer::PortChannel::default());

        // Both sides land on index zero, which is exactly the case in hand.
        let bindings = [
            (
                Binding {
                    endpoint: "mic".to_owned(),
                    endpoint_channel: 0,
                    port: input,
                    port_channel: 0,
                    direction: Direction::Input,
                },
                PortIndex::new(0),
            ),
            (
                Binding {
                    endpoint: "spk".to_owned(),
                    endpoint_channel: 0,
                    port: output,
                    port_channel: 0,
                    direction: Direction::Output,
                },
                PortIndex::new(0),
            ),
        ];

        control.rebind(&mut mixer, 48_000, &bindings);

        for (port, side) in [(input, "input"), (output, "output")] {
            assert_eq!(
                control.to_port[&port].channels[0],
                [PortIndex::new(0)],
                "the {side} binding should have been kept"
            );
        }
    }
}

#[cfg(test)]
mod fan_out_tests {

    use api::{Direction, PortId as ApiPortId};

    use super::{Binding, Control, Mapping};
    use crate::mixer::{PortIndex, Processor};

    /// **One channel, two devices, both of them fed.**
    #[test]
    fn one_output_channel_reaches_every_device_on_it() {
        let port = ApiPortId::new(1);
        let mut control = Control::default();

        control.to_port.insert(
            port,
            Mapping {
                direction: Direction::Output,
                slot: 0,
                channels: vec![Vec::new()],
            },
        );

        let mut mixer = Processor::new();

        crate::mixer::entry(&mut mixer.outputs, 0)
            .channels
            .push(crate::mixer::PortChannel::default());

        // Two render endpoints, so two transport ports.
        let bindings = ["spk", "line"]
            .into_iter()
            .enumerate()
            .map(|(at, endpoint)| {
                (
                    Binding {
                        endpoint: endpoint.to_owned(),
                        endpoint_channel: 0,
                        port,
                        port_channel: 0,
                        direction: Direction::Output,
                    },
                    PortIndex::new(at as u32),
                )
            })
            .collect::<Vec<_>>();

        control.rebind(&mut mixer, 48_000, &bindings);

        assert_eq!(
            control.to_port[&port].channels[0],
            [PortIndex::new(0), PortIndex::new(1)],
            "the channel should carry both devices"
        );

        // And both transport ports resolve back to the one strip channel, which
        // is what makes the cycle write the same audio into each.
        for index in [PortIndex::new(0), PortIndex::new(1)] {
            assert_eq!(
                mixer.output_channels.get(index),
                Some((0, 0)),
                "{index:?} should be fed by the strip"
            );
        }
    }

    /// The same the other way round: several capture channels landing on one
    /// strip channel are all carried, so the cycle has something to sum.
    #[test]
    fn one_input_channel_takes_every_device_on_it() {
        let port = ApiPortId::new(1);
        let mut control = Control::default();

        control.to_port.insert(
            port,
            Mapping {
                direction: Direction::Input,
                slot: 0,
                channels: vec![Vec::new()],
            },
        );

        let mut mixer = Processor::new();

        crate::mixer::entry(&mut mixer.inputs, 0)
            .channels
            .push(crate::mixer::PortChannel::default());

        let bindings = ["mic", "line"]
            .into_iter()
            .enumerate()
            .map(|(at, endpoint)| {
                (
                    Binding {
                        endpoint: endpoint.to_owned(),
                        endpoint_channel: 0,
                        port,
                        port_channel: 0,
                        direction: Direction::Input,
                    },
                    PortIndex::new(at as u32),
                )
            })
            .collect::<Vec<_>>();

        control.rebind(&mut mixer, 48_000, &bindings);

        assert_eq!(
            control.to_port[&port].channels[0],
            [PortIndex::new(0), PortIndex::new(1)],
            "the channel should take both devices"
        );

        for index in [PortIndex::new(0), PortIndex::new(1)] {
            assert_eq!(mixer.input_channels.get(index), Some((0, 0)));
        }
    }
}
