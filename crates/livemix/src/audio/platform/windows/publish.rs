//! WASAPI endpoints, published as nodes and ports in the graph model.
//!
//! **The point is that nothing above this has to know.** livemix already has a
//! patchbay, a persistent link store, and a rule language that matches a node or
//! a port by what it says about itself — all of it written against a PipeWire
//! graph, none of it actually specific to one. So the Windows backend does not
//! invent a device picker: it says what it has in the same vocabulary, and the
//! linking logic that already works goes on working.
//!
//! # The vocabulary, and why these keys
//!
//! An endpoint becomes one node with one port per channel, keyed the way PipeWire
//! keys the same thing:
//!
//! - `node.name` is the endpoint's Windows identifier, not its friendly name.
//!   That is what a link is written against, so it has to be the thing that
//!   survives the user renaming the device in the sound control panel.
//! - `node.description` is the friendly name, which is what a person reads.
//! - `media.class` is `Audio/Sink` or `Audio/Source`, so anything already
//!   filtering on it keeps working.
//! - `port.name` follows the `playback_FL` / `capture_FL` convention, and
//!   `audio.channel` carries the position on its own for anything matching that
//!   instead.
//! - [`api::graph::BACKEND`] is the one key livemix owns rather than observes.
//!
//! # A render endpoint is a sink, and a sink's ports face inwards
//!
//! A *render* endpoint is one audio is played into, so it is published as a
//! [`api::Role::Sink`]; a *capture* endpoint is a [`api::Role::Source`]. Which
//! way each one's ports face follows from that and is answered in one place,
//! [`api::Role::faces`], which is what makes a link drawn in the patchbay mean
//! the same thing on both platforms.

use std::collections::BTreeMap;

use api::AudioBackendKind;
use windows_sys::Win32::Media::KernelStreaming::{
    SPEAKER_BACK_CENTER, SPEAKER_BACK_LEFT, SPEAKER_BACK_RIGHT, SPEAKER_FRONT_CENTER,
    SPEAKER_FRONT_LEFT, SPEAKER_FRONT_LEFT_OF_CENTER, SPEAKER_FRONT_RIGHT,
    SPEAKER_FRONT_RIGHT_OF_CENTER, SPEAKER_LOW_FREQUENCY, SPEAKER_SIDE_LEFT, SPEAKER_SIDE_RIGHT,
};

use crate::SharedClient;

use super::device::Flow;
use super::stream::{Described, Granted};

/// What a loopback node's name has appended to the endpoint's own.
///
/// **A render endpoint is published twice**: once as the sink audio is played
/// into, and once as a source carrying what *was* played into it. They are one
/// device and two things to patch, so they need two names — a link is written
/// against `node.name`, and one name would be a rule that matched both ends of
/// the same device.
///
/// `#` because no Windows endpoint identifier contains one: they are of the form
/// `{0.0.0.00000000}.{guid}`, so nothing real can collide with a decorated name
/// and the decoration can be taken off again without ambiguity. See
/// [`loopback_of`].
///
/// **A loopback carries livemix's own output too.** It is everything played
/// to the device, and where the desk is one of the things playing to it, a
/// strip fed by the loopback feeds the desk its own output a cycle later,
/// for ever. The binding pass refuses that pairing (see `AudioBackend::bind`)
/// rather than opening it. What would lift the refusal is subtracting what
/// the desk wrote from what it reads — the render FIFO knows exactly what it
/// handed the device — or per-application capture, which the module doc
/// lists as the next answer.
pub(super) const LOOPBACK_SUFFIX: &str = "#loopback";

/// The endpoint a loopback node's name is decorating, or `None` where it is not
/// one.
///
/// The inverse of the decoration above, and the reason it is a suffix rather
/// than a property: what arrives back from the control plane is a `node.name`
/// out of a stored rule, and it has to name the device again.
pub(super) fn loopback_of(name: &str) -> Option<&str> {
    name.strip_suffix(LOOPBACK_SUFFIX)
}

/// Every speaker position WASAPI can name, in the order a channel mask assigns
/// them, paired with what PipeWire calls the same position.
///
/// Order is the whole contract: a mask says *which* positions are present, and
/// the channels of the stream fill them from the lowest bit up. Walking this
/// table in order and taking the set bits is what turns "channel 3 of 6" into
/// `FC`.
/// Which channel of its endpoint a port carries, as an index into the stream.
///
/// livemix`s own key, like [`api::graph::BACKEND`]: no audio server publishes
/// it, and it is here because the position in `audio.channel` is what a rule
/// matches on while the *index* is what a transport is keyed on.
pub(super) const CHANNEL: &str = "livemix.channel";

const POSITIONS: &[(u32, &str)] = &[
    (SPEAKER_FRONT_LEFT, "FL"),
    (SPEAKER_FRONT_RIGHT, "FR"),
    (SPEAKER_FRONT_CENTER, "FC"),
    (SPEAKER_LOW_FREQUENCY, "LFE"),
    (SPEAKER_BACK_LEFT, "RL"),
    (SPEAKER_BACK_RIGHT, "RR"),
    (SPEAKER_FRONT_LEFT_OF_CENTER, "FLC"),
    (SPEAKER_FRONT_RIGHT_OF_CENTER, "FRC"),
    (SPEAKER_BACK_CENTER, "RC"),
    (SPEAKER_SIDE_LEFT, "SL"),
    (SPEAKER_SIDE_RIGHT, "SR"),
];

/// What to call each channel of a stream with `channels` channels and this mask.
///
/// The mask is authoritative where it is present and agrees with the count.
/// Where it is absent, or names a different number of positions than there are
/// channels, the count decides instead: one channel is `MONO`, two are `FL`/`FR`,
/// and anything else falls back to `AUX0`, `AUX1`, … rather than guessing at a
/// layout. A wrong position is worse than an unnamed one — it is what silently
/// swaps somebody's surround channels.
pub(super) fn channels(channels: u16, mask: u32) -> Vec<String> {
    let channels = usize::from(channels);

    let named = POSITIONS
        .iter()
        .filter(|&&(bit, _)| mask & bit != 0)
        .map(|&(_, name)| name.to_owned())
        .collect::<Vec<_>>();

    if named.len() == channels {
        return named;
    }

    match channels {
        1 => vec!["MONO".to_owned()],
        2 => vec!["FL".to_owned(), "FR".to_owned()],
        n => (0..n).map(|at| format!("AUX{at}")).collect(),
    }
}

/// Publish one endpoint as a node and its ports, and answer what was published.
///
/// The identifiers are livemix's own rather than anything Windows hands out:
/// WASAPI has no graph and so no global ids to borrow, and what a link is
/// actually written against is `node.name`, which is the endpoint's stable
/// Windows identifier. See [`Ids`].
fn describe(
    endpoint: &Described,
    loopback: bool,
    ids: &mut Ids,
) -> (api::GraphNode, Vec<api::GraphPort>) {
    let layout = endpoint.layout;

    // A render endpoint is a sink, something audio is sent to — except when it
    // is being read, which is the whole of what a loopback is: the same
    // device, offered as somewhere audio comes *from*.
    let role = match (endpoint.flow, loopback) {
        (Flow::Render, false) => api::Role::Sink,
        (Flow::Capture, _) | (Flow::Render, true) => api::Role::Source,
    };

    // The ports face the way the role says — a sink's are sent to, a source's
    // are read — which is the one place that inversion is written down.
    let direction = role.faces();

    let (class, prefix) = match role {
        api::Role::Sink => ("Audio/Sink", "playback"),
        api::Role::Source => ("Audio/Source", "capture"),
    };

    // Two names for one device where it is published twice, so a rule can name
    // either without naming both. See `LOOPBACK_SUFFIX`.
    let name = match loopback {
        true => format!("{}{LOOPBACK_SUFFIX}", endpoint.id),
        false => endpoint.id.clone(),
    };

    let node_id = ids.get(name.clone());

    let mut props = api::Props::default();
    props.insert("node.name", name.as_str());
    // What a person reads, and it has to say which of the two this is: a device
    // list showing the same friendly name twice is one somebody has to guess at.
    props.insert(
        "node.description",
        match loopback {
            true => format!("{} loopback", endpoint.name),
            false => endpoint.name.clone(),
        },
    );
    props.insert("node.nick", endpoint.name.as_str());
    props.insert("media.class", class);
    props.insert("object.path", format!("wasapi:{name}"));
    props.insert("audio.rate", layout.rate.to_string());
    props.insert("audio.channels", layout.channels.to_string());
    props.insert(api::graph::BACKEND, AudioBackendKind::Wasapi.name());

    // **What this device will run at, so a menu about it can offer sizes it
    // takes.** All four or none: three of them are not a set anything can be
    // worked out from, since a range with no unit is an interval that may hold
    // no reachable size at all. See `api::graph::period`.
    //
    // On the node rather than in a message of its own, because it is a property
    // of the device in exactly the sense `audio.rate` beside it is, and the
    // inspector then shows it without being taught anything.
    if let Some(periods) = endpoint.periods {
        let periods = periods.published();

        props.insert(api::graph::period::DEFAULT, periods.default.to_string());
        props.insert(
            api::graph::period::FUNDAMENTAL,
            periods.fundamental.to_string(),
        );
        props.insert(api::graph::period::MIN, periods.min.to_string());
        props.insert(api::graph::period::MAX, periods.max.to_string());
    }

    let node = api::GraphNode { id: node_id, props };

    let ports = channels(layout.channels, layout.mask)
        .into_iter()
        .enumerate()
        .map(|(at, channel)| {
            // Keyed on the endpoint *and* the channel: two endpoints both
            // carrying an `FL` are two different ports.
            let id = ids.get(format!("{name}/{channel}"));

            let mut props = api::Props::default();
            props.insert("port.name", format!("{prefix}_{channel}"));
            props.insert("audio.channel", channel);
            props.insert("format.dsp", "32 bit float mono audio");
            // **Which channel of the stream this is, said rather than inferred.**
            // A position cannot be turned back into an index by name: a mask
            // that names four positions out of eleven fills channels 0..4, so
            // `RL` is channel two on a quadraphonic endpoint and channel four on
            // a 7.1 one. Only the endpoint knows, so the endpoint says.
            props.insert(CHANNEL, at.to_string());
            props.insert(
                "port.direction",
                match direction {
                    api::Direction::Input => "in",
                    api::Direction::Output => "out",
                },
            );

            api::GraphPort {
                id,
                node: node_id,
                direction,
                props,
            }
        })
        .collect();

    (node, ports)
}

/// A source of graph identifiers, and a memory of which object got which.
///
/// **These are livemix's, not Windows'.** PipeWire hands every object in its
/// graph a number and the patchbay borrows it; WASAPI has no such thing, so one
/// is made up here.
///
/// **They have to be stable across a republish, which is the whole reason this
/// is a map and not a counter.** Endpoints are published again whenever the set
/// of them changes, and a counter would hand the same speakers a different
/// number each time — so every node in the patchbay would be removed and
/// re-added on every device event, taking whatever was selected or scrolled to
/// with it. Keyed on the endpoint's own Windows identifier instead, a device that
/// did not change keeps the id it had.
#[derive(Default)]
pub(super) struct Ids {
    next: u32,
    assigned: BTreeMap<String, api::GlobalId>,
}

impl Ids {
    /// The id for `key`, assigning one if this is the first time it has been
    /// seen.
    fn get(&mut self, key: String) -> api::GlobalId {
        if let Some(&id) = self.assigned.get(&key) {
            return id;
        }

        // From one rather than zero, so a zero id anywhere downstream reads as
        // "unset" rather than as the first endpoint enumerated.
        self.next = self.next.saturating_add(1);
        let id = api::GlobalId::new(self.next);
        self.assigned.insert(key, id);
        id
    }
}

/// What has been put into shared state, so the next pass can take back what is
/// no longer there.
///
/// Held across passes rather than rebuilt: withdrawing is a diff against what was
/// published last time, and there is nothing else that knows which nodes in the
/// patchbay came from WASAPI rather than from anywhere else.
#[derive(Default)]
pub(super) struct Publisher {
    ids: Ids,
    /// Kept whole rather than as identifiers, because the binding pass matches
    /// wiring rules against exactly these — see `super::control`.
    nodes: BTreeMap<api::GlobalId, api::GraphNode>,
    ports: BTreeMap<api::GlobalId, api::GraphPort>,
}

impl Publisher {
    /// What is in the patchbay, for a rule to be matched against.
    pub(super) fn graph(
        &self,
    ) -> (
        &BTreeMap<api::GlobalId, api::GraphNode>,
        &BTreeMap<api::GlobalId, api::GraphPort>,
    ) {
        (&self.nodes, &self.ports)
    }

    /// Say what each endpoint livemix has open was actually granted, and take
    /// the reading off every endpoint it has not.
    ///
    /// **A device's own row is where this belongs**, beside the four numbers
    /// saying what it *will* take. The settings page reads both off the node it
    /// is drawing, which is what lets it answer "what is this device doing"
    /// about any device rather than only about the one the cycle is paced by.
    ///
    /// Called from the binding pass rather than from [`Publisher::publish`],
    /// because it is the only moment the answer exists: `publish` walks the
    /// machine and asks every endpoint what it would do, while this is what
    /// happened when some of them were opened.
    ///
    /// Absent means nothing is open on it, which is why the ones not named here
    /// have the property removed rather than left standing: a period held over
    /// from the last binding is a page saying a device is running when it was
    /// closed.
    pub(super) fn set_running<'a>(
        &mut self,
        client: &SharedClient,
        running: impl IntoIterator<Item = (&'a str, Granted)>,
    ) {
        let running: BTreeMap<&str, Granted> = running.into_iter().collect();
        let shared = client.shared();

        for node in self.nodes.values_mut() {
            let granted = node.name().and_then(|name| running.get(name)).copied();

            // Upserting is not free — it takes a lock and notifies every client
            // watching the patchbay — and a binding pass that reopened nothing
            // leaves every one of these exactly where it was.
            if !stamp_running(node, granted) {
                continue;
            }

            shared.upsert_graph_node(node.clone());
        }
    }
}

/// Put what a stream was granted on `node`, or take the readings off it,
/// answering whether that changed anything.
///
/// **Both numbers or neither.** They are one stream's answer and they come and
/// go with it, so a device left holding a buffer size after its period had been
/// taken off would be a page reporting half of a stream that is not there.
///
/// Split out so the rule can be checked without a desk, which is the only way it
/// *can* be checked: everything around it wants a live audio thread and a machine
/// with endpoints on it.
fn stamp_running(node: &mut api::GraphNode, granted: Option<Granted>) -> bool {
    let was = (node.running_period(), node.buffer_frames());
    let now = (granted.map(|g| g.period), granted.map(|g| g.buffer));

    if was == now {
        return false;
    }

    match granted {
        Some(Granted { period, buffer }) => {
            node.props
                .insert(api::graph::period::RUNNING, period.to_string());
            node.props
                .insert(api::graph::period::BUFFER, buffer.to_string());
        }
        None => {
            node.props.remove(api::graph::period::RUNNING);
            node.props.remove(api::graph::period::BUFFER);
        }
    }

    true
}

/// Publish every active endpoint into shared state, so the patchbay can see them.
///
/// Endpoints that will not answer are skipped with a warning rather than failing
/// the pass: one device in a bad state should cost its own row in the patchbay
/// and nothing else.
impl Publisher {
    /// Publish every active endpoint, and withdraw whatever is no longer there.
    ///
    /// Idempotent, and meant to be called again on every device event: an
    /// endpoint that did not change is upserted to the same id with the same
    /// properties, which shared state compares before notifying, so a republish
    /// that changed nothing is silent.
    ///
    /// Takes what the endpoints said rather than the enumerator, because asking
    /// them is a round of activations and RPCs per endpoint and is done off the
    /// audio thread; see `Stream::describe_all` and `opener`. Publishing is the
    /// half that touches shared state, and stays here.
    ///
    /// Answers whether anything in the patchbay is different for it.
    pub(super) fn publish(&mut self, client: &SharedClient, endpoints: &[Described]) -> bool {
        let shared = client.shared();

        let mut nodes = BTreeMap::new();
        let mut ports = BTreeMap::new();

        for endpoint in endpoints {
            tracing::debug!(
                endpoint = %endpoint.name,
                rate = endpoint.layout.rate,
                channels = endpoint.layout.channels,
                periods = ?endpoint.periods,
                "Publishing an endpoint"
            );

            // A render endpoint is published twice: as the sink audio is played
            // into, and as a source carrying what was played into it. That
            // second one is the only way anything on this machine can send
            // audio to livemix without a driver — see `super`'s note on the
            // open question, of which this is the first answer.
            //
            // A capture endpoint is published once. There is nothing being
            // played to it to read back.
            let published = match endpoint.flow {
                Flow::Render => [false, true].as_slice(),
                Flow::Capture => [false].as_slice(),
            };

            for &loopback in published {
                let (mut node, described) = describe(endpoint, loopback, &mut self.ids);

                // **What the device is running carries across a republish.**
                // It was put on the node by the binding pass, and a device
                // event does not close the stream it is about — so a node
                // rebuilt without it would take the reading off the page until
                // the next repatch, and would count as a change on every
                // republish whether or not the machine had moved.
                if let Some(was) = self.nodes.get(&node.id) {
                    for key in [api::graph::period::RUNNING, api::graph::period::BUFFER] {
                        if let Some(value) = was.props.get(key) {
                            node.props.insert(key, value);
                        }
                    }
                }

                nodes.insert(node.id, node.clone());

                // Nodes before the ports that belong to them, the same order
                // the PipeWire registry announces them in, so nothing
                // downstream ever holds a port whose node it has not been told
                // about.
                shared.upsert_graph_node(node);

                for port in described {
                    ports.insert(port.id, port.clone());
                    shared.upsert_graph_port(port);
                }
            }
        }

        // **Ports before the nodes that own them, which is the way in reversed.**
        // A node withdrawn first would leave its ports behind for as long as this
        // loop takes, and a port whose node has gone is exactly what everything
        // downstream is written to assume cannot happen.
        for id in self.ports.keys().filter(|id| !ports.contains_key(id)) {
            shared.remove_graph_port(*id);
        }

        for id in self.nodes.keys().filter(|id| !nodes.contains_key(id)) {
            shared.remove_graph_node(*id);
        }

        // Whether the patchbay is any different for the walk, which is what
        // decides whether the desk has to be patched again: a device event
        // that changed nothing a rule could see — a property somebody's driver
        // rewrites on a timer — is not a reason to rebuild the set.
        let moved = nodes != self.nodes || ports != self.ports;

        self.nodes = nodes;
        self.ports = ports;

        moved
    }
}

#[cfg(test)]
mod tests {
    use api::AudioBackendKind;

    use super::{Granted, LOOPBACK_SUFFIX, channels, loopback_of, stamp_running};

    /// What a stream was granted, as the transport reports it: a period, and the
    /// buffer that period is served out of.
    fn granted(period: u32, buffer: u32) -> Option<Granted> {
        Some(Granted { period, buffer })
    }

    /// **What a device is running goes on and comes off with the stream.** The
    /// four periods beside it are what the endpoint says it *will* take, asked of
    /// every endpoint on the machine; these are what a stream was granted, so an
    /// endpoint nothing is open on must not keep the numbers from the last time
    /// something was — a page reading those would say a closed device is running.
    #[test]
    fn what_a_device_is_running_goes_when_the_stream_does() {
        let mut node = api::GraphNode {
            id: api::GlobalId::new(1),
            props: [("node.name", "{0.0.0.00000000}.{abcd}")]
                .into_iter()
                .collect(),
        };

        assert!(stamp_running(&mut node, granted(480, 1440)));
        assert_eq!(node.running_period(), Some(480));

        // **And the buffer with it, which is not the same number.** The period is
        // how often the device wakes livemix; the buffer is what audio is
        // actually captured out of or rendered into, and the engine ordinarily
        // allocates several periods' worth of it.
        assert_eq!(node.buffer_frames(), Some(1440));

        assert!(stamp_running(&mut node, None));
        assert_eq!(node.running_period(), None);
        assert_eq!(node.buffer_frames(), None);
    }

    /// **A pass that changed nothing says so**, because saying otherwise costs a
    /// lock and a notification to every client watching the patchbay — and a
    /// rebind that reopened none of the endpoints is the ordinary case.
    #[test]
    fn a_period_that_did_not_move_is_not_a_change() {
        let mut node = api::GraphNode {
            id: api::GlobalId::new(1),
            props: [("node.name", "{0.0.0.00000000}.{abcd}")]
                .into_iter()
                .collect(),
        };

        assert!(stamp_running(&mut node, granted(480, 1440)));
        assert!(!stamp_running(&mut node, granted(480, 1440)));
        assert!(stamp_running(&mut node, granted(960, 2880)));

        // Either number moving is a move: an endpoint reopened at the same
        // period with a different buffer is a different answer on the page.
        assert!(stamp_running(&mut node, granted(960, 1920)));

        // And an endpoint nothing was ever open on stays untouched rather than
        // being written with an absence it already has.
        let mut idle = api::GraphNode {
            id: api::GlobalId::new(2),
            props: [("node.name", "{0.0.1.00000000}.{ef01}")]
                .into_iter()
                .collect(),
        };

        assert!(!stamp_running(&mut idle, None));
    }

    /// **The decoration has to come off again exactly.** What arrives back from
    /// the control plane is a `node.name` out of a stored rule, and it has to
    /// name a device this machine can be asked for — so a name that decorates and
    /// a name that is undecorated must not be confusable either way round.
    #[test]
    fn a_loopback_name_says_which_device_it_is() {
        // The shape a Windows endpoint identifier actually has.
        let id = "{0.0.0.00000000}.{a1b2c3d4-0000-0000-0000-000000000000}";

        let decorated = format!("{id}{LOOPBACK_SUFFIX}");

        assert_eq!(loopback_of(&decorated), Some(id));

        // And the device's own name is not one: the sink and the source are two
        // things to patch, and reading one as the other would open the wrong half
        // of the device.
        assert_eq!(loopback_of(id), None);

        // Nothing real can collide, because no endpoint identifier holds a `#`.
        assert!(!id.contains('#'), "the decoration would be ambiguous");
    }
    use windows_sys::Win32::Media::KernelStreaming::{
        SPEAKER_BACK_LEFT, SPEAKER_BACK_RIGHT, SPEAKER_FRONT_CENTER, SPEAKER_FRONT_LEFT,
        SPEAKER_FRONT_RIGHT, SPEAKER_LOW_FREQUENCY,
    };

    /// A stereo mask names its two channels in the order the stream carries them.
    #[test]
    fn a_stereo_mask_is_front_left_then_right() {
        let mask = SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT;
        assert_eq!(channels(2, mask), ["FL", "FR"]);
    }

    /// **The order is the mask's bit order, not the order the positions are
    /// spoken in.** A 5.1 stream carries centre and LFE third and fourth, which
    /// is exactly what gets this wrong when it is written from memory.
    #[test]
    fn a_surround_mask_is_named_in_bit_order() {
        let mask = SPEAKER_FRONT_LEFT
            | SPEAKER_FRONT_RIGHT
            | SPEAKER_FRONT_CENTER
            | SPEAKER_LOW_FREQUENCY
            | SPEAKER_BACK_LEFT
            | SPEAKER_BACK_RIGHT;

        assert_eq!(channels(6, mask), ["FL", "FR", "FC", "LFE", "RL", "RR"]);
    }

    /// A header too plain to carry a mask still names its channels, from the
    /// count alone.
    #[test]
    fn no_mask_falls_back_to_the_count() {
        assert_eq!(channels(1, 0), ["MONO"]);
        assert_eq!(channels(2, 0), ["FL", "FR"]);
    }

    /// **A mask that disagrees with the count is not trusted.** Naming six
    /// channels from a mask that lists two would put somebody's surround audio on
    /// the wrong speaker, so the count wins and the positions go unnamed.
    #[test]
    fn a_mask_that_disagrees_with_the_count_is_refused() {
        let stereo = SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT;

        assert_eq!(channels(4, stereo), ["AUX0", "AUX1", "AUX2", "AUX3"]);

        // And the other way round: more positions than there are channels.
        let surround = stereo | SPEAKER_FRONT_CENTER | SPEAKER_LOW_FREQUENCY;
        assert_eq!(channels(2, surround), ["FL", "FR"]);
    }

    /// **The same object asked for twice gets the same id, and two objects never
    /// share one.**
    ///
    /// This is the whole reason [`Ids`] is a map rather than a counter. Endpoints
    /// are published again on every device event; if a republish renumbered them,
    /// every node in the patchbay would be withdrawn and re-added each time a
    /// headset was plugged in, taking whatever the user had selected with it.
    #[test]
    fn an_object_keeps_its_id_across_a_republish() {
        use super::Ids;

        let mut ids = Ids::default();

        let speakers = ids.get("{0.0.0}.{aaa}".to_owned());
        let left = ids.get("{0.0.0}.{aaa}/FL".to_owned());
        let microphone = ids.get("{0.0.1}.{bbb}".to_owned());

        // Three distinct objects, three distinct ids.
        assert_ne!(speakers, left);
        assert_ne!(speakers, microphone);
        assert_ne!(left, microphone);

        // And a second pass in a different order still answers the same.
        assert_eq!(ids.get("{0.0.1}.{bbb}".to_owned()), microphone);
        assert_eq!(ids.get("{0.0.0}.{aaa}".to_owned()), speakers);
        assert_eq!(ids.get("{0.0.0}.{aaa}/FL".to_owned()), left);

        // A channel of one endpoint is not a channel of another, even where both
        // carry the same position.
        assert_ne!(ids.get("{0.0.1}.{bbb}/FL".to_owned()), left);
    }

    /// **Every endpoint on this machine, described the way the patchbay will read
    /// it.**
    ///
    /// What this is really guarding is the inversion: a render endpoint has to
    /// come out as a sink with *input* ports, because that is what "somewhere to
    /// send audio" means in the graph model, and getting it backwards would draw
    /// every speaker in the patchbay as something to record from.
    ///
    /// Skipped rather than failed on a machine with no endpoints at all.
    #[test]
    fn every_endpoint_is_described_the_way_a_link_expects() {
        use super::super::com::{Apartment, Threading};
        use super::super::device::Devices;
        use super::super::stream::Stream;
        use super::{Flow, Ids, describe};

        let _apartment = Apartment::enter(Threading::Multi).expect("a multithreaded apartment");
        let devices = Devices::new().expect("a device enumerator");
        let mut ids = Ids::default();

        for endpoint in Stream::describe_all(&devices).expect("every endpoint described") {
            let (node, ports) = describe(&endpoint, false, &mut ids);

            // A link is written against `node.name`, so it must be the stable
            // identifier and never the renameable friendly name.
            assert_eq!(node.name(), Some(endpoint.id.as_str()));
            assert_eq!(node.description(), Some(endpoint.name.as_str()));
            assert_eq!(node.backend_kind(), Some(AudioBackendKind::Wasapi));

            // **All four or none**, which is what makes a menu able to trust
            // them: a range with no unit is an interval that may hold no
            // reachable size at all. This is the assertion that says the four
            // keys travel together, on whatever devices this machine has.
            assert_eq!(
                node.periods().is_some(),
                endpoint.periods.is_some(),
                "{} published a partial period report",
                endpoint.name
            );

            if let (Some(published), Some(read)) = (endpoint.periods, node.periods()) {
                assert_eq!(published.published(), read);
            }

            let (class, direction) = match endpoint.flow {
                Flow::Render => ("Audio/Sink", api::Direction::Input),
                Flow::Capture => ("Audio/Source", api::Direction::Output),
            };

            assert_eq!(node.props.get("media.class"), Some(class));

            assert_eq!(
                ports.len(),
                usize::from(endpoint.layout.channels),
                "{} published {} ports for {} channels",
                endpoint.name,
                ports.len(),
                endpoint.layout.channels
            );

            for port in &ports {
                assert_eq!(port.node, node.id, "a port escaped its node");
                assert_eq!(port.direction, direction);
                assert!(port.name().is_some_and(|name| !name.is_empty()));
                assert!(port.audio_channel().is_some());
            }

            // Two ports of one node sharing a name would make a rule that
            // names one of them ambiguous.
            let mut names = ports.iter().filter_map(|p| p.name()).collect::<Vec<_>>();
            names.sort_unstable();
            let total = names.len();
            names.dedup();

            assert_eq!(names.len(), total, "{} has two ports alike", endpoint.name);
        }
    }
}
