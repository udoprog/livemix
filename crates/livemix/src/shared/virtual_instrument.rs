//! The virtual instrument: a MIDI device livemix invents, which the browser
//! plays.
//!
//! **It is a device, not a destination.** Hardware does not mint input ports on
//! this desk: it publishes itself on the graph, and a person makes an input
//! channel and names the device on it. So enabling the instrument publishes a
//! node with one MIDI output port, under the reserved identifiers in
//! [`api::VIRTUAL_INSTRUMENT_NODE`] and [`api::VIRTUAL_INSTRUMENT_PORT`], and
//! does nothing else. Nothing sounds until somebody names it on a channel, and
//! that is the point rather than a gap.
//!
//! **Where "is it on" lives is a stored desk setting**, because the published
//! node is not stored anywhere: the graph is what the audio backend and the
//! peers are currently showing, and a daemon restart empties it. The setting is
//! what puts the device back, after a restart and after
//! [`SharedState::clear_graph`].
//!
//! A strike crosses the websocket as a note and a velocity, and the server
//! synthesizes the MIDI 1.0 bytes into a queue the audio backend drains into
//! whichever port the rules say this device feeds. Getting them there is not
//! nothing: the queue has two ends held by two different threads, and the
//! reading end can go without the device going with it. See
//! [`SharedState::virtual_note`].

use std::collections::HashMap;

use api::{ConfigField, ConfigKey, Direction, GraphNode, GraphPort, Props, Value, ValueExt};

use crate::network::{Messages, Receiver, Sender};

use super::{ClientEvent, GraphLink, Port, SharedState};

/// How many struck notes may be waiting for a cycle before one is dropped. A
/// cycle at a normal quantum is long past any chord a hand can play.
const INJECT_BYTES: usize = 1024;

/// Whether the device is offered. Desk-level rather than per-session: a device
/// is on the machine, not in one browser.
pub(crate) const KEY: ConfigKey = ConfigField::Virtual.key();

/// What the device is called where a person reads it - the picker, the graph's
/// description, the strip they name it on. Not localized: a device name, like a
/// controller's ports.
pub(crate) const NAME: &str = "Virtual Instrument";

/// One key held down on the device: the connection it was struck from, the
/// channel it was struck on and the note.
///
/// **A held key belongs to the connection that struck it**, not to the device:
/// two browsers playing the same instrument are two hands on one keyboard, and
/// telling them apart by anything else would let either one's release close the
/// other's note. The channel is carried because a release has to go out on the
/// channel its own strike used, and the keyboard chooses that per strike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Held {
    owner: usize,
    channel: u8,
    note: u8,
}

/// Both ends of the queue between a strike and a cycle. The receiver is handed
/// to the audio backend once, which is why there is one and not a clone per
/// taker - and why a queue whose reading end has gone is one that has to be
/// made again rather than written into.
#[derive(Default)]
pub(crate) struct Inject {
    sender: Option<Sender>,
    receiver: Option<Receiver>,
    generation: u64,
    /// What is down on the current queue and who is holding it; see [`Held`]
    /// and [`Inject::release`]. It follows what the queue was told rather than
    /// what was asked for: a strike or a release the queue had no room for did
    /// not happen as far as anything reading it is concerned. A release a lost
    /// connection cannot ask for again leaves here for [`Inject::owed`] rather
    /// than leaving altogether.
    ///
    /// Emptied with the queue. What was down on a queue that has been retired
    /// or remade is released by the audio pass when it lets that queue go, so
    /// carrying the entries across would send a second note-off into a queue
    /// the first one never went into.
    ///
    /// One entry per distinct key, so this is bounded by the connections that
    /// are open: every note-off takes its entry out, and a connection that goes
    /// takes all of its own.
    held: Vec<Held>,
    /// Note-offs this queue owes: keys whose connection went while the queue
    /// had no room for the release. Kept in the order the keys went down, and
    /// written by [`Inject::flush`], which every later release and strike runs.
    ///
    /// Bounded by [`Inject::held`], which every entry here came out of, and
    /// emptied with the queue for the reason [`Inject::held`] is.
    owed: Vec<Held>,
}

impl Inject {
    fn retire(&mut self) {
        self.sender = None;
        self.receiver = None;
        self.held.clear();
        self.owed.clear();
        self.generation = self.generation.wrapping_add(1);
    }

    /// **Note-offs for every key one connection is holding down**, written into
    /// the queue the strikes went into.
    ///
    /// A browser closed, reloaded or dropped by the network while a key is down
    /// never sends the release, and nothing else here answers that: retiring
    /// the queue answers the device being switched off or unrouted, which a
    /// lost browser does not do. So the note stayed down until the device or
    /// its routing next changed, which on a desk left alone is never.
    ///
    /// A queue nothing is reading is left alone rather than remade. A strike is
    /// what mints a queue, and minting one here to write a release into would
    /// let go of a key on a device that has heard nothing.
    ///
    /// **A note-off the queue had no room for is a debt, not a lost key.**
    /// Nothing asks for this release a second time - the connection it belongs
    /// to is already gone - so an entry dropped on a full queue is the stuck
    /// note this exists to prevent. It moves to [`Inject::owed`] instead, and
    /// the next release or strike on this queue writes it; see
    /// [`Inject::flush`].
    pub(super) fn release(&mut self, owner: usize) {
        if self.sender.as_ref().is_some_and(Sender::has_reader) {
            self.owed
                .extend(self.held.iter().filter(|held| held.owner == owner).copied());
        }

        self.held.retain(|held| held.owner != owner);
        self.flush();
    }

    /// **Write what is owed, oldest first, and answer whether nothing is
    /// left.** A refusal stops the run rather than skipping past it, so the
    /// keys leave in the order they went down once the queue has room again.
    ///
    /// Nothing is owed on a queue nobody is reading. What was down on such a
    /// queue is released by the audio pass as it lets the queue go, so a debt
    /// carried past that point would be a second note-off.
    fn flush(&mut self) -> bool {
        let Some(sender) = self.sender.as_mut().filter(|sender| sender.has_reader()) else {
            self.owed.clear();
            return true;
        };

        let mut written = 0;

        while let Some(held) = self.owed.get(written) {
            if !sender.send(&[0x80 | held.channel, held.note, 0]) {
                break;
            }

            written += 1;
        }

        self.owed.drain(..written);
        self.owed.is_empty()
    }
}

fn has_destination(
    ports: &HashMap<api::PortId, Port>,
    links: &HashMap<api::GraphLinkId, GraphLink>,
) -> bool {
    if ports.is_empty() || links.is_empty() {
        return false;
    }
    let (node, source) = published();
    let matched = source.matched(&node);
    links.values().any(|link| {
        link.enabled
            && link.direction == Direction::Input
            && ports.get(&link.port).is_some_and(|port| {
                port.direction == Direction::Input
                    && port.connected
                    && port.midi_enabled
                    && link.channel() == Some(port.kind.channels() as u32)
            })
            && link.rule.is_match(&matched)
    })
}

/// The node and the port the instrument is published as.
pub(crate) fn published() -> (GraphNode, GraphPort) {
    let mut props = Props::default();
    props.insert(
        "node.name".to_owned(),
        api::VIRTUAL_INSTRUMENT_NAME.to_owned(),
    );
    props.insert("node.description".to_owned(), NAME.to_owned());

    let node = GraphNode {
        id: api::VIRTUAL_INSTRUMENT_NODE,
        props,
    };

    let mut props = Props::default();
    props.insert("port.name".to_owned(), "playback".to_owned());
    props.insert("format.dsp".to_owned(), "8 bit raw midi".to_owned());

    let port = GraphPort {
        id: api::VIRTUAL_INSTRUMENT_PORT,
        node: node.id,
        direction: Direction::Output,
        props,
    };

    (node, port)
}

/// The rule that names this device, which is what a person naming it in the
/// picker writes and what the migration writes for them.
pub(crate) fn rule() -> api::Rule {
    api::Rule::equals("node.name", api::VIRTUAL_INSTRUMENT_NAME)
}

impl SharedState<'_> {
    /// Offer the device, or take it away.
    ///
    /// **Everything here is reported as the desk's own doing**, however asked:
    /// a browser presses a switch and expects a switch to move, and does not
    /// draw a node into its patchbay to meet the answer. See
    /// [`SharedState::as_desk`], and
    /// `a_browser_that_asks_for_the_device_is_told_about_it`.
    pub(crate) fn set_virtual_instrument(&self, enabled: bool) {
        if self.virtual_instrument_enabled() == enabled {
            return;
        }

        let desk = self.as_desk();

        desk.set_config(KEY, Value::from(enabled));

        if enabled {
            desk.publish_virtual_instrument();
            return;
        }

        self.inner_virtual_inject().lock().retire();
        desk.remove_graph_port(api::VIRTUAL_INSTRUMENT_PORT);
        desk.remove_graph_node(api::VIRTUAL_INSTRUMENT_NODE);
    }

    /// Whether the device is offered.
    pub(crate) fn virtual_instrument_enabled(&self) -> bool {
        self.config()
            .lock()
            .get(&KEY)
            .and_then(|value| value.to_bool())
            .unwrap_or(false)
    }

    /// Put the device on the graph, where the setting says it belongs there.
    pub(crate) fn publish_virtual_instrument(&self) {
        if !self.virtual_instrument_enabled() {
            return;
        }

        let (node, port) = published();
        let desk = self.as_desk();

        desk.upsert_graph_node(node);
        desk.upsert_graph_port(port);
    }

    /// **Carry a desk that stored the instrument as a port over to the device.**
    /// Such a desk has an input port flagged `virtual` and, under this shape,
    /// nothing feeding it: the person's routing and their strip are all still
    /// there and all still silent. So the port is kept as an ordinary input,
    /// a rule naming the new device is written on it, and the switch is turned
    /// on to match what the row said.
    ///
    /// One-shot, and what makes it one is the desk setting rather than the old
    /// flag: this writes the setting, the setting is persisted, and a desk that
    /// has one has been here already. **It has to run where a client is
    /// listening** - what it writes reaches the database by being an event
    /// somebody heard, and `Shared::from_config` is built before there is
    /// anybody to hear one.
    pub(crate) fn migrate_virtual_instrument(&self) {
        if self.config().lock().contains_key(&KEY) {
            return;
        }

        let carried = self
            .ports()
            .lock()
            .values()
            .filter(|port| port.virtual_instrument)
            .map(|port| port.id)
            .collect::<Vec<_>>();

        if carried.is_empty() {
            return;
        }

        tracing::info!(
            ports = carried.len(),
            "The virtual instrument is a device now; naming it on the ports it used to be"
        );

        self.set_config(KEY, Value::from(true));
        self.publish_virtual_instrument();

        for port in carried {
            self.add_graph_link(port, 0, rule());

            // The flag is what this desk was recognised by, and it has just
            // stopped being read. Left behind it would be a row saying the port
            // is an instrument on a desk where the instrument is a device.
            self.remove_port_config(port, api::ConfigField::Virtual.key());
        }
    }

    /// One strike, as the keyboard said it: a note on at `velocity`, or a note
    /// off where the velocity is zero, as MIDI 1.0 bytes on `channel`.
    ///
    /// **The channel is the keyboard's to choose and nobody else's**: it is put
    /// in the status byte exactly as it arrives, counted from zero the way the
    /// wire counts it. Nothing here reads it back, and nothing downstream
    /// filters on it yet.
    ///
    /// An unrouted device has nowhere to put a strike, even if no graph cycle
    /// will run to discard it. Availability comes from the authoritative rules,
    /// not the backend's later reconciliation: the first click immediately after
    /// routing is already legitimate. Hold the model before the queue so an
    /// unrouting cannot invalidate it between the decision and the write.
    ///
    /// `owner` is the connection that asked, and it is what a key held down
    /// belongs to: a browser that goes while one is down never sends the
    /// release, so the desk sends it for the connection when the connection
    /// goes. See [`Held`] and [`Inject::release`].
    pub(crate) fn virtual_note(&self, owner: usize, channel: u8, note: u8, velocity: u8) {
        self.virtual_note_with(owner, channel, note, velocity, || {}, || {});
    }

    // Controlled interleavings for the lifecycle guards, without global hooks.
    fn virtual_note_with(
        &self,
        owner: usize,
        channel: u8,
        note: u8,
        velocity: u8,
        admitted: impl FnOnce(),
        queued: impl FnOnce(),
    ) {
        let generation = self.inner_virtual_inject().lock().generation;
        if !self.virtual_instrument_enabled() {
            return;
        }
        admitted();

        let channel = channel & 0x0f;
        let note = note.min(127);
        let velocity = velocity.min(127);

        let bytes = match velocity {
            0 => [0x80 | channel, note, 0],
            _ => [0x90 | channel, note, velocity],
        };

        let created = {
            let ports = self.ports().lock();
            let links = self.graph_links().lock();
            let mut inject = self.inner_virtual_inject().lock();

            // Reusing the graph ID after off/on does not readmit a strike
            // which entered under the previous source lifecycle.
            if inject.generation != generation {
                return;
            }
            if !has_destination(&ports, &links) {
                inject.retire();
                return;
            }

            let created = if inject.sender.as_ref().is_some_and(Sender::has_reader) {
                false
            } else {
                let (sender, receiver) = Messages::with_bytes(INJECT_BYTES);
                inject.sender = Some(sender);
                inject.receiver = Some(receiver);
                // What was down went with the old queue, which the audio pass
                // releases as it lets that queue go, debts and all.
                inject.held.clear();
                inject.owed.clear();
                true
            };

            // Old releases precede new strikes. A key let go of before this one
            // went down is one this queue still owes, and a strike admitted
            // over it would sound under a note-off that has not gone out.
            let sent = inject.flush()
                && inject
                    .sender
                    .as_mut()
                    .is_some_and(|sender| sender.send(&bytes));

            // What is held follows what the queue was actually told, in both
            // directions. A strike the queue had no room for is one nothing
            // will hear and so not a key this owes a release for, and a release
            // it had no room for leaves the key down - to be let go of when the
            // connection goes, which is the whole point of keeping this.
            if sent {
                let held = Held {
                    owner,
                    channel,
                    note,
                };

                if velocity == 0 {
                    inject.held.retain(|other| *other != held);
                } else if !inject.held.contains(&held) {
                    inject.held.push(held);
                }
            }

            created
        };

        queued();
        if created {
            self.as_desk().notify(ClientEvent::VirtualInstrumentReady);
        }
    }

    /// Take the reading end of the strike queue, for the cycle to drain.
    pub(crate) fn take_virtual_inject(&self) -> Option<Receiver> {
        self.inner_virtual_inject().lock().receiver.take()
    }

    /// Unrouting and rerouting can happen before any click or cycle. Finish the
    /// old queue at the mutation boundary, otherwise its parked notes become
    /// the new route's first delivery. Another valid destination keeps it alive.
    pub(crate) fn discard_unrouted_virtual_inject(
        &self,
        ports: &parking_lot::MutexGuard<'_, HashMap<api::PortId, Port>>,
        links: &parking_lot::MutexGuard<'_, HashMap<api::GraphLinkId, GraphLink>>,
    ) {
        if !has_destination(ports, links) {
            self.inner_virtual_inject().lock().retire();
        }
    }
}

#[cfg(test)]
mod tests {
    use musli_web::api::ChannelId;

    use crate::shared::{ClientEvent, Shared, SharedClient};

    /// The connection a strike on the virtual instrument comes from, where a
    /// test is not about whose strike it is. A key held down belongs to the
    /// browser that struck it, and every test here has one browser in it.
    const HAND: usize = 0;

    /// A desk with nothing on it.
    fn desk() -> Shared {
        let config = crate::config::Config::new();
        Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new())).unwrap()
    }

    fn routed_desk() -> Shared {
        let shared = desk();
        let state = shared.shared();
        let port = api::PortId::new(1);
        state.add_port_with_id(port, api::Direction::Input, true);
        state.add_graph_link(port, 0, super::rule());
        shared
    }

    #[test]
    fn a_concurrent_new_route_cannot_hide_the_last_routes_removal() {
        let shared = routed_desk();
        let state = shared.shared();
        state.set_virtual_instrument(true);
        state.virtual_note(HAND, 0, 60, 96);
        let old = state.take_virtual_inject().expect("claimed source");
        let link = *state.graph_links().lock().keys().next().expect("route");
        let (paused_tx, paused_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        let (adding_tx, adding_rx) = std::sync::mpsc::channel();

        std::thread::scope(|scope| {
            let removing = scope.spawn(|| {
                shared.shared().remove_graph_link_with(link, move || {
                    paused_tx.send(()).expect("announce actual removal");
                    resume_rx.recv().expect("resume retirement");
                });
            });
            paused_rx
                .recv()
                .expect("removal reached its mutation boundary");
            let ports_held = state.ports().try_lock().is_none();
            let links_held = state.graph_links().try_lock().is_none();
            let writer_before_retirement = old.has_writer();
            let adding = scope.spawn(|| {
                adding_tx.send(()).expect("announce concurrent add");
                shared
                    .shared()
                    .add_graph_link(api::PortId::new(1), 0, super::rule());
            });
            adding_rx.recv().expect("concurrent add started");
            resume_tx
                .send(())
                .expect("retire before releasing model locks");
            removing.join().expect("removing client");
            adding.join().expect("adding client");
            assert!(
                ports_held && links_held,
                "the empty-route transition was observable"
            );
            assert!(writer_before_retirement);
        });

        assert!(!old.has_writer(), "a new route rescued the retired source");
        assert_eq!(state.graph_links().lock().len(), 1);
        state.virtual_note(HAND, 0, 64, 80);
        let mut fresh = state.take_virtual_inject().expect("new route's source");
        let mut heard = Vec::new();
        fresh.drain(&mut |bytes| heard.push(bytes.to_vec()));
        assert_eq!(heard, [vec![0x90, 64, 80]]);
    }

    #[test]
    fn disabling_between_admission_and_publication_cannot_revive_the_instrument() {
        for after_queue in [false, true] {
            let shared = routed_desk();
            let state = shared.shared();
            state.set_virtual_instrument(true);
            let client = shared.notify_client();
            let (paused_tx, paused_rx) = std::sync::mpsc::channel();
            let (resume_tx, resume_rx) = std::sync::mpsc::channel();

            std::thread::scope(|scope| {
                let playing = scope.spawn(|| {
                    let pause = move || {
                        paused_tx.send(()).expect("pause admitted strike");
                        resume_rx.recv().expect("resume after disabling");
                    };
                    if after_queue {
                        shared
                            .shared()
                            .virtual_note_with(HAND, 0, 60, 96, || {}, pause);
                    } else {
                        shared
                            .shared()
                            .virtual_note_with(HAND, 0, 60, 96, pause, || {});
                    }
                });
                paused_rx.recv().expect("strike reached controlled seam");
                state.set_virtual_instrument(false);
                resume_tx.send(()).expect("release admitted strike");
                playing.join().expect("playing client");
            });

            assert!(!state.virtual_instrument_enabled());
            assert!(state.graph_ports().lock().is_empty());
            assert!(
                state.take_virtual_inject().is_none(),
                "disabled device minted a queue"
            );
            let mut ready = false;
            while let Some((_, event)) = client.next() {
                assert!(
                    !matches!(event, ClientEvent::GraphPortUpdated(_)),
                    "a delayed strike republished a disabled graph port"
                );
                ready |= matches!(event, ClientEvent::VirtualInstrumentReady);
            }
            assert_eq!(ready, after_queue, "only a completed enqueue needs a wake");
        }
    }

    #[test]
    fn restoring_a_retired_source_does_not_readmit_an_earlier_strike() {
        for device in [false, true] {
            let shared = routed_desk();
            let state = shared.shared();
            state.set_virtual_instrument(true);
            let link = *state.graph_links().lock().keys().next().expect("route");
            let client = shared.notify_client();
            let (paused_tx, paused_rx) = std::sync::mpsc::channel();
            let (resume_tx, resume_rx) = std::sync::mpsc::channel();
            std::thread::scope(|scope| {
                let playing = scope.spawn(|| {
                    shared.shared().virtual_note_with(
                        HAND,
                        0,
                        60,
                        96,
                        move || {
                            paused_tx.send(()).expect("admitted old strike");
                            resume_rx.recv().expect("resume into restored source");
                        },
                        || {},
                    );
                });
                paused_rx.recv().expect("old admission");
                if device {
                    state.set_virtual_instrument(false);
                    state.set_virtual_instrument(true);
                } else {
                    state.remove_graph_link(link);
                    state.add_graph_link(api::PortId::new(1), 0, super::rule());
                }
                while client.next().is_some() {}
                resume_tx.send(()).expect("restore complete");
                playing.join().expect("playing client");
            });
            assert!(state.take_virtual_inject().is_none());
            assert!(!told_about_the_device(&client));
            state.virtual_note(HAND, 0, 64, 80);
            let mut fresh = state.take_virtual_inject().expect("fresh source");
            let mut heard = Vec::new();
            fresh.drain(&mut |bytes| heard.push(bytes.to_vec()));
            assert_eq!(heard, [vec![0x90, 64, 80]]);
        }
    }

    /// Whether a client was told to look at the instrument's graph port again,
    /// draining whatever else it was told at the same time.
    fn told_about_the_device(client: &SharedClient) -> bool {
        let mut told = false;

        while let Some((_, event)) = client.next() {
            told |= matches!(event, ClientEvent::VirtualInstrumentReady);
        }

        told
    }

    /// **Enabling publishes a device and nothing else.** The whole of the
    /// decision this shape rests on: hardware does not mint a destination on
    /// this desk, and neither does the instrument. A pass that also minted an
    /// input port would be offering a route nobody asked for, and taking the
    /// device away would take the person's strip with it.
    #[test]
    fn enabling_publishes_a_midi_output_and_no_port() {
        let shared = desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        assert!(state.ports().lock().is_empty());

        let node = shared
            .shared()
            .graph_nodes()
            .lock()
            .get(&api::VIRTUAL_INSTRUMENT_NODE)
            .cloned()
            .expect("the device's node");

        assert_eq!(node.name(), Some(api::VIRTUAL_INSTRUMENT_NAME));
        assert_eq!(node.description(), Some(super::NAME));

        let ports = state.graph_ports().lock();
        let port = ports
            .get(&api::VIRTUAL_INSTRUMENT_PORT)
            .expect("the device's port");

        assert_eq!(port.node, api::VIRTUAL_INSTRUMENT_NODE);
        assert_eq!(port.direction, api::Direction::Output);
        assert!(port.is_midi());
    }

    /// **A browser that asks for the device is told about it.** A client drops
    /// every state event stamped with its own channel, because it has already
    /// drawn whatever it asked for - and a browser pressing this switch draws a
    /// switch, not a node in its patchbay. Attributed to the asker, the answer
    /// went to every browser except the one that wanted it: no keys on the
    /// keyboard page, nothing in the device picker, and a switch that did not
    /// move. The whole of the fix is that the desk says this rather than the
    /// asker.
    #[test]
    fn a_browser_that_asks_for_the_device_is_told_about_it() {
        let shared = desk();
        let client = shared.notify_client();

        let channel = ChannelId::from_u16(7);

        client.shared_from(channel).set_virtual_instrument(true);

        let mut node = false;
        let mut port = false;
        let mut setting = false;

        while let Some((origin, event)) = client.next() {
            let seen = match event {
                ClientEvent::GraphNodeUpdated(n) if n.id == api::VIRTUAL_INSTRUMENT_NODE => {
                    &mut node
                }
                ClientEvent::GraphPortUpdated(p) if p.id == api::VIRTUAL_INSTRUMENT_PORT => {
                    &mut port
                }
                ClientEvent::ConfigChanged(key) if key == super::KEY => &mut setting,
                _ => continue,
            };

            assert_eq!(
                origin,
                ChannelId::NONE,
                "the asking browser would drop this one"
            );

            *seen = true;
        }

        assert!(node && port && setting);
    }

    /// **The rule the picker would write names the device that was
    /// published.** The two are written in different places - the offer is
    /// built from the node's properties in the browser, the rule is stored
    /// against a port - and a device published under a name no rule of ours
    /// matches would be one the picker offers and nothing ever feeds.
    #[test]
    fn the_rule_that_names_the_device_matches_it() {
        let (node, port) = super::published();

        assert!(super::rule().is_match(&port.matched(&node)));
    }

    /// **Disabling takes the device off the graph and drops the queue.**
    #[test]
    fn disabling_retires_the_device_and_the_queue() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);
        state.virtual_note(HAND, 0, 60, 96);
        state.set_virtual_instrument(false);

        assert!(!state.virtual_instrument_enabled());
        assert!(state.graph_nodes().lock().is_empty());
        assert!(state.graph_ports().lock().is_empty());
        assert!(state.take_virtual_inject().is_none());
    }

    /// **A daemon restart empties the patchbay, and the instrument comes
    /// back.** The published node is not stored anywhere - the graph is what is
    /// currently up - so the setting is the only thing that knows the device
    /// should be there, and a `clear_graph` that took it away for good would be
    /// a switch left on with nothing behind it.
    #[test]
    fn clearing_the_graph_puts_the_device_back() {
        let shared = desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);
        state.clear_graph();

        assert!(
            state
                .graph_ports()
                .lock()
                .contains_key(&api::VIRTUAL_INSTRUMENT_PORT)
        );
    }

    /// **The device comes back from its stored setting.** A restart has nothing
    /// but this row to go on, and a desk that came up with the switch on and no
    /// device would offer the keyboard a device that is not there.
    #[test]
    fn the_device_comes_back_from_its_row() {
        let mut config = crate::config::Config::new();
        config.config.insert(super::KEY, api::Value::from(true));

        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        assert!(state.virtual_instrument_enabled());
        assert!(
            state
                .graph_nodes()
                .lock()
                .contains_key(&api::VIRTUAL_INSTRUMENT_NODE)
        );
    }

    /// A desk stored the way the instrument used to be stored: one MIDI input
    /// port carrying the old `virtual` flag.
    fn desk_that_stored_a_port() -> (crate::config::Config, api::PortId) {
        let mut config = crate::config::Config::new();
        let id = api::PortId::new(7);

        config.ports.push(crate::config::Port {
            direction: api::Direction::Input,
            id,
            order: 0,
            channel: api::Channel::default(),
            kind: api::Kind::None,
            midi_enabled: true,
            style: api::Style::default(),
            controllers: Vec::new(),
            controller_managed: false,
            name: String::from(super::NAME),
            gain: 1.0,
            trim: 1.0,
            output_gain: api::DEFAULT_OUTPUT_GAIN,
            output_delay: 0,
            report_latency: None,
            auto_output_delay: false,
            polarity: api::Polarity::FLAT,
            balance: 0.0,
            mute: false,
            solo: false,
            analyze: false,
            meter: api::Insertion::PostFaderEffects,
            monitor: false,
            connected: true,
            disconnectable: false,
            desktop: false,
            device: false,
            app_hold: api::AppHold::Suggest,
            virtual_instrument: true,
            width: api::STRIP_UNITS,
            layout: None,
            outputs: std::collections::BTreeMap::new(),
        });

        (config, id)
    }

    /// **A desk that stored the instrument as a port keeps the port and gains a
    /// rule.** Silence is what this is here to stop: the strip, its routing and
    /// whatever was recorded off it all key on that port's identity, and a
    /// migration that retired the port would take every one of them - while one
    /// that kept it and named nothing on it would leave a channel that draws,
    /// meters and carries exactly nothing.
    #[test]
    fn a_stored_port_is_kept_and_the_device_is_named_on_it() {
        let (config, id) = desk_that_stored_a_port();

        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.migrate_virtual_instrument();

        assert!(state.ports().lock().contains_key(&id));
        assert!(state.virtual_instrument_enabled());

        let (node, port) = super::published();

        let links = state.graph_links().lock();
        let named = links
            .values()
            .filter(|link| link.port == id)
            .collect::<Vec<_>>();

        assert_eq!(
            named.len(),
            1,
            "the port was not named on exactly one device"
        );
        assert_eq!(named[0].direction, api::Direction::Input);
        assert!(named[0].enabled);
        assert!(named[0].rule.is_match(&port.matched(&node)));
    }

    /// **The flag the migration read is taken off the row it read it from.**
    /// What the desk is now is the device and the rule naming it, and a port
    /// still marked `virtual` beside them is a row that means nothing - it
    /// cannot be what makes the pass one-shot, because the setting already is,
    /// and it cannot be read as an instrument any more.
    #[test]
    fn the_flag_the_migration_read_is_cleared() {
        let (config, id) = desk_that_stored_a_port();

        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let client = shared.notify_client();
        let state = shared.shared();

        assert!(
            state.ports().lock()[&id].virtual_instrument,
            "the desk did not load the old flag"
        );

        state.migrate_virtual_instrument();

        assert!(!state.ports().lock()[&id].virtual_instrument);

        let key = api::ConfigField::Virtual.key();
        let mut told = false;

        while let Some((_, event)) = client.next() {
            told |= matches!(
                event,
                ClientEvent::PortConfigRemoved(port, removed) if port == id && removed == key
            );
        }

        assert!(told, "nothing was told to take the row off disk");
    }

    /// **The migration is one-shot, and the setting is what makes it one.** It
    /// runs on every start, and the old flag is still on the row it read it
    /// from - so a second pass would write a second rule onto the same port and
    /// go on doing it once a boot forever.
    #[test]
    fn the_migration_does_not_run_twice() {
        let (config, id) = desk_that_stored_a_port();

        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.migrate_virtual_instrument();
        state.migrate_virtual_instrument();

        assert_eq!(
            state
                .graph_links()
                .lock()
                .values()
                .filter(|link| link.port == id)
                .count(),
            1
        );
    }

    /// A desk that never had the instrument on is left alone: nothing is
    /// published, and the switch is not turned on under somebody.
    #[test]
    fn a_desk_that_never_had_one_is_untouched() {
        let shared = desk();
        let state = shared.shared();

        state.migrate_virtual_instrument();

        assert!(!state.virtual_instrument_enabled());
        assert!(state.graph_nodes().lock().is_empty());
        assert!(state.graph_links().lock().is_empty());
    }

    /// **The strike that makes the queue asks the backend to come back for
    /// it.** The queue is made on the first strike, and the audio backend wires
    /// a device when it first sees one - which is before any strike, so it takes
    /// nothing and would never ask again. This event is the whole of what makes
    /// the lazy queue reach a cycle; without it every strike goes somewhere
    /// nobody reads.
    #[test]
    fn the_strike_that_makes_the_queue_says_so() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        let client = shared.notify_client();

        assert!(
            state.take_virtual_inject().is_none(),
            "a backend wiring the device before a strike found a queue"
        );

        state.virtual_note(HAND, 0, 60, 96);

        assert!(told_about_the_device(&client));

        // Held rather than dropped: a queue is standing only while somebody is
        // reading it, which is what the strike below is about.
        let held = state.take_virtual_inject();
        assert!(held.is_some());

        state.virtual_note(HAND, 0, 60, 0);

        assert!(
            !told_about_the_device(&client),
            "a strike into a standing queue asked for the wiring again"
        );
    }

    /// **A reading end can go without the device going with it, and the queue
    /// has to be made again when it does.** The backend takes the receiver once
    /// and may let it go while the device stands exactly where it was - a bridge
    /// rebuilt after a daemon restart, or a reconcile pass that could not
    /// resolve the port's index that instant. The sender left behind still
    /// accepts every byte written into it, so nothing about a strike says the
    /// ring has stopped being drained, and `take_virtual_inject` had already
    /// handed out the only reading end there was.
    #[test]
    fn a_strike_makes_the_queue_again_once_its_reader_has_gone() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);
        state.virtual_note(HAND, 0, 60, 96);

        drop(state.take_virtual_inject().expect("a queue to read"));

        let client = shared.notify_client();

        state.virtual_note(HAND, 0, 62, 80);

        assert!(
            told_about_the_device(&client),
            "nothing asked the backend back for the queue"
        );

        let mut received = state
            .take_virtual_inject()
            .expect("a queue to read, made again");

        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard, [vec![0x90, 62, 80]]);
    }

    /// **Turning the device off and on again is a new queue.** The reading end
    /// went with the device, so a sender that survived the switch would accept
    /// every strike from then on into a ring nobody holds - and nothing about a
    /// strike would say so.
    #[test]
    fn a_queue_does_not_outlive_the_device() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);
        state.virtual_note(HAND, 0, 60, 96);

        drop(state.take_virtual_inject().expect("a queue to read"));

        state.set_virtual_instrument(false);
        state.set_virtual_instrument(true);

        let client = shared.notify_client();

        state.virtual_note(HAND, 0, 64, 96);

        assert!(told_about_the_device(&client));

        let mut received = state.take_virtual_inject().expect("a queue to read");
        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard, [vec![0x90, 64, 96]]);
    }

    #[test]
    fn a_strike_becomes_midi_1_0_bytes() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);
        state.virtual_note(HAND, 0, 60, 96);
        state.virtual_note(HAND, 0, 60, 0);

        let mut received = state.take_virtual_inject().expect("a queue to read");
        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard, vec![vec![0x90, 60, 96], vec![0x80, 60, 0]]);
    }

    /// **A strike goes out on the channel the keyboard chose**, and its release
    /// follows it there. The channel lives in the low four bits of the status
    /// byte, so a release that took a different one would leave the note
    /// sounding on the channel it was struck on with nothing left to stop it.
    #[test]
    fn a_strike_carries_the_channel_it_was_struck_on() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        state.virtual_note(HAND, 9, 60, 96);
        state.virtual_note(HAND, 9, 60, 0);
        state.virtual_note(HAND, 15, 64, 80);

        let mut received = state.take_virtual_inject().expect("a queue to read");
        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(
            heard,
            vec![vec![0x99, 60, 96], vec![0x89, 60, 0], vec![0x9f, 64, 80]]
        );
    }

    /// **A channel past the sixteen cannot spill into the message type.** The
    /// status byte is four bits of kind and four of channel, so an unmasked
    /// seventeenth channel would turn a note on into a note off.
    #[test]
    fn a_channel_past_the_sixteen_stays_a_note_on() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);
        state.virtual_note(HAND, 16, 60, 96);

        let mut received = state.take_virtual_inject().expect("a queue to read");
        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard, vec![vec![0x90, 60, 96]]);
    }

    #[test]
    fn a_strike_on_a_disabled_instrument_is_nowhere() {
        let shared = desk();
        let state = shared.shared();

        state.virtual_note(HAND, 0, 60, 96);

        assert!(state.take_virtual_inject().is_none());
    }

    /// **A browser that goes while a key is down leaves nothing sounding.**
    ///
    /// This is the half a strike cannot send for itself. Closing the tab,
    /// reloading it or losing the network takes the release with it, and
    /// retiring the queue answers the device being switched off or unrouted
    /// rather than the browser going - so the key stayed down until the device
    /// or its routing next changed, which on a desk left alone is never.
    ///
    /// The connection is dropped rather than a release being asked for, so what
    /// is asserted is the path a lost browser actually takes. Each release goes
    /// out on the channel its own strike used, which is the only channel that
    /// can stop it.
    #[test]
    fn a_lost_browser_releases_the_keys_it_was_holding() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        let client = shared.notify_client();

        state.virtual_note(client.index(), 0, 60, 96);
        state.virtual_note(client.index(), 9, 64, 80);

        let mut received = state.take_virtual_inject().expect("a queue to read");
        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard, [vec![0x90, 60, 96], vec![0x99, 64, 80]]);

        drop(client);

        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(
            heard,
            [vec![0x80, 60, 0], vec![0x89, 64, 0]],
            "a browser that went while its keys were down left them sounding"
        );
    }

    /// **One browser going releases its own keys and nobody else's.** Two
    /// browsers playing the device are two hands on one keyboard: they are told
    /// apart by the connection they arrived on and by nothing else, and the
    /// device they share is not enough to tell them apart by.
    ///
    /// A key the browser let go of itself is not released a second time, which
    /// is the end of this: a note-off for a key nothing is holding would stop
    /// whatever had been struck on that note since.
    #[test]
    fn a_lost_browser_leaves_another_browsers_key_where_it_was() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        let one = shared.notify_client();
        let two = shared.notify_client();

        state.virtual_note(one.index(), 0, 60, 96);
        state.virtual_note(two.index(), 0, 64, 80);

        let mut received = state.take_virtual_inject().expect("a queue to read");
        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard, [vec![0x90, 60, 96], vec![0x90, 64, 80]]);

        drop(one);

        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(
            heard,
            [vec![0x80, 60, 0]],
            "one browser going released the wrong keys"
        );

        state.virtual_note(two.index(), 0, 64, 0);

        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(
            heard,
            [vec![0x80, 64, 0]],
            "the browser that stayed could no longer release its own key"
        );

        drop(two);

        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert!(
            heard.is_empty(),
            "a key the browser had already let go of was released again"
        );
    }

    /// **A key that went with its queue is not released into the next one.**
    /// Switching the device off, or unrouting it, retires the queue, and the
    /// audio pass lets go of what was down on it as it lets that queue go. A
    /// release carried across would arrive in a queue its strike never went
    /// into, and stop whatever had been struck on that note there.
    #[test]
    fn a_key_does_not_outlive_the_queue_it_was_struck_into() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        let client = shared.notify_client();

        state.virtual_note(client.index(), 0, 60, 96);
        drop(state.take_virtual_inject().expect("a queue to read"));

        state.set_virtual_instrument(false);
        state.set_virtual_instrument(true);

        state.virtual_note(client.index(), 0, 64, 80);

        let mut received = state.take_virtual_inject().expect("a queue to read");
        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard, [vec![0x90, 64, 80]]);

        drop(client);

        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(
            heard,
            [vec![0x80, 64, 0]],
            "the key struck into the standing queue was left sounding"
        );
    }

    /// Every key on every channel but the first, struck in order. More than a
    /// 1024-byte ring holds, so a hand that plays all of them fills it.
    fn every_other_key() -> impl Iterator<Item = (u8, u8)> {
        (1..16u8).flat_map(|channel| (0..128u8).map(move |note| (channel, note)))
    }

    /// **A release the full queue refused is written when there is room.** The
    /// connection it belongs to is already gone and will not ask again, so an
    /// entry dropped here is a key held down until the device or its routing
    /// next changes - the very thing the release path exists to prevent.
    ///
    /// It goes out ahead of the strike that found the room, because a note
    /// struck after the key was let go of would otherwise be stopped by a
    /// note-off arriving behind it.
    #[test]
    fn a_release_the_full_queue_refused_goes_out_later() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        let hand = shared.notify_client();
        let other = shared.notify_client();

        state.virtual_note(hand.index(), 0, 60, 96);
        state.virtual_note(hand.index(), 0, 64, 80);

        for (channel, note) in every_other_key() {
            state.virtual_note(other.index(), channel, note, 96);
        }

        let mut received = state.take_virtual_inject().expect("a queue to read");

        drop(hand);

        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard[..2], [vec![0x90, 60, 96], vec![0x90, 64, 80]]);
        assert!(
            heard.iter().all(|data| data[0] & 0xf0 == 0x90),
            "a full queue found room for the release after all"
        );

        state.virtual_note(other.index(), 0, 72, 96);

        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(
            heard,
            [vec![0x80, 60, 0], vec![0x80, 64, 0], vec![0x90, 72, 96]],
            "the keys the full queue refused were left sounding"
        );
    }

    /// **A release the queue never took does not follow the next queue.** The
    /// debt belongs to the queue the strike went into: what was down there is
    /// let go of by the audio pass as it lets that queue go, and a note-off
    /// carried across would stop whatever had been struck on that note since.
    #[test]
    fn a_refused_release_does_not_outlive_its_queue() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        let hand = shared.notify_client();
        let other = shared.notify_client();

        state.virtual_note(hand.index(), 0, 60, 96);

        for (channel, note) in every_other_key() {
            state.virtual_note(other.index(), channel, note, 96);
        }

        let mut retired = state.take_virtual_inject().expect("a queue to read");

        drop(hand);

        state.set_virtual_instrument(false);
        state.set_virtual_instrument(true);

        state.virtual_note(other.index(), 0, 72, 96);

        let mut received = state.take_virtual_inject().expect("a queue to read");
        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard, [vec![0x90, 72, 96]]);

        let mut heard = Vec::new();
        retired.drain(&mut |data| heard.push(data.to_vec()));

        assert!(
            heard.iter().all(|data| data[0] & 0xf0 == 0x90),
            "the retired queue was written into after the device let it go"
        );
    }

    /// **A browser going does not make a queue.** A strike is what mints one,
    /// and one minted to write a release into would be letting go of a key on a
    /// device that has heard nothing.
    #[test]
    fn a_lost_browser_does_not_make_a_queue() {
        let shared = routed_desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        drop(shared.notify_client());

        assert!(state.take_virtual_inject().is_none());
    }
}
