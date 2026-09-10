//! Everything the desk's devices have said, kept so somebody can look at it.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use api::{MidiControl, MidiMessage, MidiSubject, PortId, ValueExt};

use super::SharedState;

/// How many messages are kept per history, so bus bursts cannot evict devices.
const KEEP_EVENTS: usize = 2_000;

/// What has been heard, and what is being heard.
#[derive(Default)]
pub(crate) struct Monitor {
    events: VecDeque<api::MidiEvent>,
    bus_events: VecDeque<api::MidiEvent>,
    next: u64,
    evicted: u64,
    sources: HashMap<MidiSubject, Source>,
}

impl Monitor {
    /// A monitor for a desk that has just started, counting from one like the
    /// log's own ring.
    pub(super) fn new() -> Self {
        Self {
            next: 1,
            ..Self::default()
        }
    }
}

/// One source, folded.
#[derive(Default)]
struct Source {
    count: u64,
    at: u64,
    state: BTreeMap<MidiControl, Held>,
}

impl Source {
    /// Whether any control of this controller came in on one port, which is what
    /// says a removed port has anything of this controller's to take with it.
    fn saw(&self, port: PortId) -> bool {
        self.state.values().any(|held| held.port == port)
    }
}

/// Where one control is.
#[derive(Clone, Copy)]
struct Held {
    port: PortId,
    value: i32,
    held: bool,
    at: u64,
}

impl Monitor {
    fn note(&mut self, subject: MidiSubject, port: PortId, data: &[u8]) {
        let at = now_ms();
        let seq = self.next;
        self.next = seq.wrapping_add(1);
        let events = match subject {
            MidiSubject::Bus { .. } => &mut self.bus_events,
            _ => &mut self.events,
        };

        while events.len() >= KEEP_EVENTS {
            let Some(dropped) = events.pop_front() else {
                break;
            };
            self.evicted = self.evicted.max(dropped.seq);
        }

        events.push_back(api::MidiEvent {
            seq,
            at,
            subject,
            port,
            data: data
                .iter()
                .take(api::MIDI_EVENT_BYTES)
                .copied()
                .collect::<Vec<_>>(),
            len: data.len() as u32,
        });

        let source = self.sources.entry(subject).or_default();
        source.count = source.count.saturating_add(1);
        source.at = at;

        if let MidiMessage::Voice {
            control,
            value,
            held,
        } = MidiMessage::read(data)
        {
            source.state.insert(
                control,
                Held {
                    port,
                    value,
                    held,
                    at,
                },
            );
        }
    }
}

impl SharedState<'_> {
    /// Write down one message on its way past.
    pub(crate) fn note_midi(&self, subject: MidiSubject, port: PortId, data: &[u8]) {
        if !self.midi_logging() {
            return;
        }

        if let MidiSubject::Bus { id } = subject {
            // Removal uses this same order. A late backend drain cannot put a
            // deleted bus back into the history after its subject was retired.
            let buses = self.buses().lock();
            if !buses.contains_key(&id) {
                return;
            }
            self.inner_monitor().lock().note(subject, port, data);
        } else {
            self.inner_monitor().lock().note(subject, port, data);
        }
    }

    /// **Write down one message a watched bus carried.** A bus has no ear, so
    /// the line has no port: what a bus merges came in over links from however
    /// many sources, and naming one of them would be picking. The traffic
    /// window already draws a line with no port as one that came over a link.
    pub(crate) fn note_bus_midi(&self, bus: api::BusId, data: &[u8]) {
        self.note_midi(MidiSubject::Bus { id: bus }, PortId::EMPTY, data);
    }

    /// **Whether the desk is writing down what crosses its control ports.**
    pub(crate) fn midi_logging(&self) -> bool {
        self.config()
            .lock()
            .get(&api::ConfigKey::field(api::ConfigField::MidiLog))
            .and_then(|value| value.as_bool())
            .unwrap_or(true)
    }

    /// Forget everything one control port ever said.
    pub(crate) fn forget_midi_source(&self, port: PortId) {
        let mut monitor = self.inner_monitor().lock();

        let before = monitor.events.len();
        monitor.events.retain(|event| event.port != port);

        if monitor.events.len() == before && !monitor.sources.values().any(|s| s.saw(port)) {
            return;
        }

        for (subject, source) in &mut monitor.sources {
            if !matches!(subject, MidiSubject::Bus { .. }) {
                source.state.retain(|_, held| held.port != port);
            }
        }

        let heard = monitor
            .events
            .iter()
            .chain(&monitor.bus_events)
            .map(|event| event.subject)
            .collect::<std::collections::HashSet<_>>();

        monitor
            .sources
            .retain(|subject, source| !source.state.is_empty() || heard.contains(subject));
    }

    pub(crate) fn forget_midi_subject(&self, subject: MidiSubject) {
        let mut monitor = self.inner_monitor().lock();
        monitor.events.retain(|event| event.subject != subject);
        monitor.bus_events.retain(|event| event.subject != subject);
        monitor.sources.remove(&subject);
    }

    /// Forget where one source's controls are, and nothing else.
    pub(crate) fn clear_controller_state(&self, subject: MidiSubject) {
        let mut monitor = self.inner_monitor().lock();

        monitor.sources.remove(&subject);
    }

    /// Throw away the log, and only the log.
    pub(crate) fn clear_midi_monitor(&self) -> u64 {
        let mut monitor = self.inner_monitor().lock();

        monitor.events.clear();
        monitor.bus_events.clear();
        monitor.evicted = 0;

        monitor.next
    }

    /// Everything kept after `after`, and what every source is doing.
    pub(crate) fn midi_monitor(&self, after: u64) -> api::MidiMonitorResponse {
        let named = self
            .controllers()
            .into_iter()
            .map(|(id, held)| (id, held.label(id)))
            .collect::<HashMap<_, _>>();

        let monitor = self.inner_monitor().lock();

        let mut sources = monitor
            .sources
            .iter()
            .map(|(&subject, source)| {
                let label = match subject {
                    MidiSubject::Controller { id } => {
                        named.get(&id).cloned().unwrap_or_else(|| id.to_string())
                    }
                    MidiSubject::Port { id } => id.to_string(),
                    MidiSubject::Bus { id } => id.to_string(),
                };

                api::MidiSource {
                    subject,
                    label,
                    count: source.count,
                    at: source.at,
                    state: source
                        .state
                        .iter()
                        .map(|(&control, held)| api::MidiState {
                            control,
                            port: held.port,
                            value: held.value,
                            held: held.held,
                            at: held.at,
                        })
                        .collect(),
                }
            })
            .collect::<Vec<_>>();

        sources.sort_by(|a, b| {
            a.label
                .cmp(&b.label)
                .then_with(|| a.subject.cmp(&b.subject))
        });

        let mut events = monitor
            .events
            .iter()
            .chain(&monitor.bus_events)
            .filter(|event| event.seq > after)
            .cloned()
            .collect::<Vec<_>>();
        events.sort_by_key(|event| event.seq);

        api::MidiMonitorResponse {
            events,
            sources,
            // Separate bounded tails can leave holes before a retained older
            // event. A high-water mark answers whether a gap exists without
            // pretending that every sequence before it was evicted.
            missed: monitor.evicted > after,
            next: monitor.next,
            now: now_ms(),
        }
    }
}

/// Now, in milliseconds since the Unix epoch.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use api::{ControllerId, MidiControlKind, MidiSubject, PortId};

    use crate::shared::Shared;

    /// Put a control port on the desk, so that removing it again is a removal
    /// rather than the absence a source that never had a port already has.
    fn control_port(state: &crate::shared::SharedState<'_>) -> (ControllerId, PortId) {
        crate::shared::midi_testing::deaf_controller(state, api::MidiProtocol::Raw)
    }

    /// A controller joined to one port that need not be on the desk.
    fn heard_on(state: &crate::shared::SharedState<'_>, port: PortId) -> ControllerId {
        crate::shared::midi_testing::own(state, api::MidiProtocol::Raw, Some(port), None)
    }

    /// Ask the traffic window to listen to one channel, which is what a press
    /// on a strip writes.
    fn watch(state: &crate::shared::SharedState<'_>, target: api::MidiWatchTarget) {
        if let Some(payload) = api::MidiWatch.encode() {
            state.set_config(api::MidiWatch::key(target), payload);
        }
    }

    /// A desk with nothing on it, since everything here is about what arrives
    /// rather than about what is configured.
    fn desk() -> Shared {
        let config = crate::config::Config::new();
        Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new())).unwrap()
    }

    fn bus(state: &crate::shared::SharedState<'_>) -> api::BusId {
        let before = state
            .buses()
            .lock()
            .keys()
            .copied()
            .collect::<std::collections::HashSet<_>>();
        state.add_bus(api::Kind::None, true);
        *state
            .buses()
            .lock()
            .keys()
            .find(|id| !before.contains(id))
            .expect("new bus")
    }

    /// **What has been done and what is being done are one fold of one
    /// stream.** Every message is in the log in the order it arrived, and the
    /// live table holds only the last of them per control — a knob turned
    /// thirty times is thirty lines and one row.
    #[test]
    fn a_run_of_messages_is_a_log_and_one_row() {
        let shared = desk();
        let state = shared.shared();
        let device = PortId::new(7);
        let controller = heard_on(&state, device);

        for value in [10, 40, 100] {
            state.on_midi_message(device, &[0xb0, 7, value]);
        }

        let answer = state.midi_monitor(0);

        assert_eq!(answer.events.len(), 3);
        assert_eq!(answer.next, 4);
        assert!(!answer.missed);

        let values = answer
            .events
            .iter()
            .map(|event| event.data[2])
            .collect::<Vec<_>>();

        assert_eq!(values, [10, 40, 100]);

        let [source] = &answer.sources[..] else {
            panic!("expected one source, got {}", answer.sources.len());
        };

        assert_eq!(source.subject, MidiSubject::Controller { id: controller });
        assert_eq!(source.count, 3);

        let [state] = &source.state[..] else {
            panic!("expected one control, got {}", source.state.len());
        };

        assert_eq!(state.control.kind, MidiControlKind::Controller);
        assert_eq!(state.control.number, 7);
        assert_eq!(state.value, 100, "the table is where the knob is now");
    }

    /// **A bus is a source of its own, and its lines name no port.** What a bus
    /// merged came in over links from however many sources, so there is no one
    /// ear to name and the window draws a line without one as having come over
    /// a link.
    #[test]
    fn a_bus_is_a_source_of_its_own() {
        let shared = desk();
        let state = shared.shared();
        let bus = bus(&state);

        state.note_bus_midi(bus, &[0x90, 60, 100]);

        let answer = state.midi_monitor(0);

        let [source] = &answer.sources[..] else {
            panic!("expected one source, got {}", answer.sources.len());
        };

        assert_eq!(source.subject, MidiSubject::Bus { id: bus });

        let [event] = &answer.events[..] else {
            panic!("expected one line, got {}", answer.events.len());
        };

        assert_eq!(event.subject, MidiSubject::Bus { id: bus });
        assert!(event.port.is_empty(), "a bus line named an ear");
    }

    /// A bus watch is stored beside a port watch and neither is read for the
    /// other, so a desk listening to a bus opens no ear.
    #[test]
    fn a_bus_watch_opens_no_ear() {
        let shared = desk();
        let state = shared.shared();
        let bus = api::BusId::new(4);
        let watching = api::MidiWatchTarget::Bus { id: bus };

        watch(&state, watching);

        assert!(state.is_watched(watching));
        assert_eq!(state.watched_buses(), [bus]);
        assert!(state.watched_ports().is_empty());
        assert!(state.control_ports().is_empty());
    }

    /// **A watched port is heard, and is heard as itself.**
    #[test]
    fn a_watched_port_is_a_source_of_its_own() {
        let shared = desk();
        let state = shared.shared();
        let port = PortId::new(9);

        state.on_midi_message(port, &[0xb0, 7, 64]);
        assert!(state.midi_monitor(0).sources.is_empty());
        let watching = api::MidiWatchTarget::Port { id: port };

        assert!(!state.is_watched(watching));

        watch(&state, watching);

        assert!(state.is_watched(watching));
        assert_eq!(state.control_ports(), [port], "the watch opens the ear");

        state.on_midi_message(port, &[0xb0, 7, 100]);

        let answer = state.midi_monitor(0);

        let [source] = &answer.sources[..] else {
            panic!("expected one source, got {}", answer.sources.len());
        };

        assert_eq!(source.subject, MidiSubject::Port { id: port });
        assert_eq!(source.count, 1, "and only what arrived after it");
    }

    /// **A control port is not written down twice.** A watch on a port a
    /// controller already reads would file every message once in the
    /// controller's vocabulary and once as bytes, which is one message drawn as
    /// two and a count that says the desk heard twice what it heard.
    #[test]
    fn a_watch_on_a_control_port_does_not_double_it() {
        let shared = desk();
        let state = shared.shared();
        let port = PortId::new(3);
        let controller = heard_on(&state, port);

        watch(&state, api::MidiWatchTarget::Port { id: port });
        state.on_midi_message(port, &[0xb0, 7, 64]);

        let answer = state.midi_monitor(0);

        assert_eq!(answer.events.len(), 1, "one message, one line");

        let [source] = &answer.sources[..] else {
            panic!("expected one source, got {}", answer.sources.len());
        };

        assert_eq!(
            source.subject,
            MidiSubject::Controller { id: controller },
            "the controller reads it, so it is filed as read"
        );

        assert_eq!(state.control_ports(), [port]);
    }

    /// **Grouped by source**, which is the whole of what a monitor is for on a
    /// desk with two controllers on it: the same message from two devices is two
    /// rows, and a mapping that answers one of them is answering the one that
    /// says so here.
    #[test]
    fn two_devices_are_two_sources() {
        let shared = desk();
        let state = shared.shared();

        let one = heard_on(&state, PortId::new(1));
        let two = heard_on(&state, PortId::new(2));

        state.on_midi_message(PortId::new(1), &[0xb0, 7, 64]);
        state.on_midi_message(PortId::new(2), &[0xb0, 7, 64]);
        state.on_midi_message(PortId::new(2), &[0x90, 60, 96]);

        let answer = state.midi_monitor(0);

        assert_eq!(answer.sources.len(), 2);

        let mut counts = answer
            .sources
            .iter()
            .map(|source| (source.subject, source.count, source.state.len()))
            .collect::<Vec<_>>();

        counts.sort();

        let mut wanted = vec![
            (MidiSubject::Controller { id: one }, 1, 1),
            (MidiSubject::Controller { id: two }, 2, 2),
        ];
        wanted.sort();

        assert_eq!(counts, wanted);
    }

    /// **One port, two controllers, two rows.** A port may be joined to as many
    /// controllers as somebody gives it and each reads what crosses it its own
    /// way, so a message is written down once for each — and a line written
    /// against the *port* could not have said which of them read it.
    #[test]
    fn a_port_two_controllers_read_is_written_down_twice() {
        let shared = desk();
        let state = shared.shared();

        let port = PortId::new(3);
        let one = heard_on(&state, port);
        let two = heard_on(&state, port);

        state.on_midi_message(port, &[0xb0, 7, 64]);

        let answer = state.midi_monitor(0);

        assert_eq!(
            answer.events.len(),
            2,
            "one message, two readers, two lines"
        );

        let mut read = answer
            .events
            .iter()
            .map(|event| event.subject)
            .collect::<Vec<_>>();

        read.sort();

        let mut wanted = vec![
            MidiSubject::Controller { id: one },
            MidiSubject::Controller { id: two },
        ];

        wanted.sort();

        assert_eq!(read, wanted);

        assert!(answer.events.iter().all(|event| event.port == port));
    }

    /// **Clearing the log leaves the controls where they are**, and clearing a
    /// controller's state leaves its messages in the log. They are two questions
    /// and one press used to answer both.
    #[test]
    fn the_log_and_the_state_are_cleared_apart() {
        let shared = desk();
        let state = shared.shared();

        let port = PortId::new(4);
        let controller = heard_on(&state, port);

        state.on_midi_message(port, &[0xb0, 7, 64]);

        let next = state.clear_midi_monitor();

        let answer = state.midi_monitor(next - 1);

        assert!(answer.events.is_empty(), "the log was not cleared");
        assert_eq!(answer.sources.len(), 1, "the controls went with the log");
        assert_eq!(answer.sources[0].state[0].value, 64);
        assert!(!answer.missed);

        state.on_midi_message(port, &[0xb0, 7, 100]);

        state.clear_controller_state(MidiSubject::Controller { id: controller });

        let answer = state.midi_monitor(next - 1);

        assert!(
            answer.sources.is_empty(),
            "the controller's controls were not forgotten"
        );

        assert_eq!(
            answer.events.len(),
            1,
            "its messages went with its controls"
        );
        assert!(!answer.missed, "forgetting a fold is not losing a message");
    }

    /// A key that is down says so, and stops saying so when it is let go — the
    /// one thing the log cannot answer without somebody reading it backwards.
    #[test]
    fn a_key_that_is_down_says_so_until_it_is_let_go() {
        let shared = desk();
        let state = shared.shared();
        let device = PortId::new(7);
        let _ = heard_on(&state, device);

        let held = |at: u64| {
            let answer = state.midi_monitor(at);
            answer.sources[0].state[0].held
        };

        state.on_midi_message(device, &[0x90, 60, 96]);
        assert!(held(0), "the key is down and the table does not say so");

        state.on_midi_message(device, &[0x80, 60, 0]);
        assert!(!held(0), "the key was let go and the table still holds it");
    }

    /// **A client asks for what it does not have**, and is told what it will
    /// never get: the ring is a tail, and a window that quietly began
    /// mid-sentence would be one nobody could trust about the beginning.
    #[test]
    fn what_has_rolled_out_of_the_ring_is_reported() {
        let shared = desk();
        let state = shared.shared();
        let device = PortId::new(7);
        let _ = heard_on(&state, device);

        for _ in 0..super::KEEP_EVENTS + 10 {
            state.on_midi_message(device, &[0xb0, 7, 64]);
        }

        let answer = state.midi_monitor(0);

        assert_eq!(answer.events.len(), super::KEEP_EVENTS);
        assert!(answer.missed);

        let next = state.midi_monitor(answer.next - 1);
        assert!(next.events.is_empty());
        assert!(!next.missed);
    }

    /// What cannot be read is still written down. A clock tick names no
    /// control, so it is a line and not a row — and the count says the desk
    /// heard it, which is what tells a controller sending nothing from one sending
    /// something nobody expected.
    #[test]
    fn a_message_that_names_no_control_is_a_line_and_not_a_row() {
        let shared = desk();
        let state = shared.shared();
        let device = PortId::new(7);
        let _ = heard_on(&state, device);

        state.on_midi_message(device, &[0xf8]);

        let answer = state.midi_monitor(0);

        assert_eq!(answer.events.len(), 1);
        assert_eq!(answer.sources[0].count, 1);
        assert!(answer.sources[0].state.is_empty());
    }

    /// A sysex dump is kept by its head and says how long it was, rather than
    /// being kept whole — a monitor is a tail, and a ring holding kilobytes per
    /// message is one that holds a few seconds.
    #[test]
    fn a_long_message_is_kept_by_its_head_and_says_so() {
        let shared = desk();
        let state = shared.shared();

        let _ = heard_on(&state, PortId::new(7));

        let mut dump = vec![0xf0, 0x43];
        dump.resize(200, 0x7f);
        dump.push(0xf7);

        state.on_midi_message(PortId::new(7), &dump);

        let answer = state.midi_monitor(0);
        let event = &answer.events[0];

        assert_eq!(event.data.len(), api::MIDI_EVENT_BYTES);
        assert_eq!(event.len as usize, dump.len());
        assert_eq!(event.data[0], 0xf0);
    }

    /// **A device that was deleted takes what it said with it, in both
    /// halves.** The row is what the user sees as a ghost; the lines under it
    /// are the other half of the same disagreement, and the monitor's whole
    /// argument is that the two cannot say different things.
    #[test]
    fn a_removed_device_is_forgotten_in_both_halves() {
        let shared = desk();
        let state = shared.shared();

        let (_, going) = control_port(&state);
        let (staying_controller, staying) = control_port(&state);

        state.on_midi_message(going, &[0xb0, 7, 10]);
        state.on_midi_message(staying, &[0xb0, 7, 20]);
        state.on_midi_message(going, &[0xb0, 7, 30]);

        assert_eq!(state.midi_monitor(0).sources.len(), 2);

        crate::shared::midi_testing::unjoin_and_remove(&state, going);

        let answer = state.midi_monitor(0);

        let devices = answer
            .sources
            .iter()
            .map(|source| source.subject)
            .collect::<Vec<_>>();

        assert_eq!(
            devices,
            [MidiSubject::Controller {
                id: staying_controller
            }],
            "the deleted device's row is gone"
        );

        let said = answer
            .events
            .iter()
            .map(|event| event.port)
            .collect::<Vec<_>>();

        assert_eq!(said, [staying], "and so are its lines");
    }

    /// **Never named is not the same as removed, and this is the case the
    /// obvious implementation breaks.** A device sending into a desk that holds
    /// no configuration for it is the one state this window exists to make
    /// visible — so removing *somebody else's* row must leave it exactly where
    /// it is, however identical the two look from the configuration.
    #[test]
    fn a_device_that_was_never_named_is_left_alone() {
        let shared = desk();
        let state = shared.shared();

        let (_, named) = control_port(&state);

        let unknown = PortId::new(9);
        let unknown_controller = heard_on(&state, unknown);

        state.on_midi_message(named, &[0xb0, 7, 10]);
        state.on_midi_message(unknown, &[0xb0, 7, 20]);

        crate::shared::midi_testing::unjoin_and_remove(&state, named);

        let answer = state.midi_monitor(0);

        let devices = answer
            .sources
            .iter()
            .map(|source| source.subject)
            .collect::<Vec<_>>();

        assert_eq!(
            devices,
            [MidiSubject::Controller {
                id: unknown_controller
            }],
            "a device nobody configured is still sending and still says so"
        );
    }

    /// **A hole is not a roll.** Dropping a removed device's lines out of the
    /// middle of the ring leaves it discontiguous, and a window reading what it
    /// already holds must not be told it fell behind — `missed` counts what the
    /// desk could no longer keep, and this is not that.
    #[test]
    fn forgetting_a_device_does_not_read_as_missed_messages() {
        let shared = desk();
        let state = shared.shared();

        let (_, going) = control_port(&state);
        let staying = PortId::new(9);
        let _ = heard_on(&state, staying);

        state.on_midi_message(going, &[0xb0, 7, 10]);
        state.on_midi_message(staying, &[0xb0, 7, 20]);

        crate::shared::midi_testing::unjoin_and_remove(&state, going);

        let answer = state.midi_monitor(0);

        assert!(!answer.missed, "nothing rolled out of the ring");
        assert_eq!(answer.events.len(), 1);
    }

    #[test]
    fn independent_histories_keep_older_device_lines_and_report_real_gaps() {
        let shared = desk();
        let state = shared.shared();
        let device = PortId::new(7);
        let _ = heard_on(&state, device);
        let bus = bus(&state);
        state.on_midi_message(device, &[0xb0, 7, 64]);
        state.note_bus_midi(bus, &[0x90, 60, 100]);
        let initial = state.midi_monitor(0);
        assert_eq!(
            initial.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [1, 2]
        );
        for _ in 0..super::KEEP_EVENTS {
            state.note_bus_midi(bus, &[0xf8]);
        }
        let answer = state.midi_monitor(0);
        assert_eq!(answer.events.len(), super::KEEP_EVENTS + 1);
        assert_eq!(answer.events[0].port, device);
        assert_eq!(answer.events[0].seq, 1);
        assert_eq!(answer.events[1].seq, 3);
        assert!(answer.missed, "seq2 was evicted despite retained seq1");
        assert!(state.midi_monitor(1).missed);
        assert!(
            !state.midi_monitor(2).missed,
            "that client already saw seq2"
        );
        assert!(state.midi_monitor(answer.next - 1).events.is_empty());
        let after = answer.next - 1;
        state.on_midi_message(device, &[0x90, 64, 100]);
        state.note_bus_midi(bus, &[0x80, 60, 0]);
        state.on_midi_message(device, &[0x80, 64, 0]);
        let incremental = state.midi_monitor(after);
        assert_eq!(
            incremental.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [after + 1, after + 2, after + 3]
        );
        assert!(!incremental.missed);
        // Device overflow cannot spend the bus's independent retention budget.
        for _ in 0..super::KEEP_EVENTS {
            state.on_midi_message(device, &[0xf8]);
        }
        let full = state.midi_monitor(0);
        assert_eq!(full.events.len(), super::KEEP_EVENTS * 2);
        assert_eq!(
            full.events
                .iter()
                .filter(|e| matches!(e.subject, MidiSubject::Bus { .. }))
                .count(),
            super::KEEP_EVENTS
        );
    }

    #[test]
    fn removed_bus_subjects_cannot_return_in_a_late_publication() {
        let shared = desk();
        let state = shared.shared();
        let going = bus(&state);
        let staying = bus(&state);
        let (_, device) = control_port(&state);
        state.note_bus_midi(going, &[0x90, 60, 100]);
        state.on_midi_message(device, &[0xf8]);
        state.note_bus_midi(staying, &[0x90, 64, 100]);
        state.remove_bus(going);
        state.note_bus_midi(going, &[0x90, 67, 100]);
        let answer = state.midi_monitor(0);
        assert_eq!(
            answer.next, 4,
            "late publication allocated another sequence"
        );
        assert_eq!(
            answer.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [2, 3]
        );
        assert!(!answer.missed, "intentional retirement is not overflow");
        assert!(
            answer
                .sources
                .iter()
                .all(|s| s.subject != MidiSubject::Bus { id: going })
        );
        crate::shared::midi_testing::unjoin_and_remove(&state, device);
        let after_port = state.midi_monitor(0);
        assert_eq!(after_port.events.len(), 1);
        assert_eq!(
            after_port.events[0].subject,
            MidiSubject::Bus { id: staying }
        );
        assert_eq!(after_port.sources.len(), 1);
        assert!(!after_port.missed);
    }

    #[test]
    fn clearing_and_disabling_logging_cover_both_histories() {
        let shared = desk();
        let state = shared.shared();
        let bus = bus(&state);
        let device = PortId::new(7);
        let _ = heard_on(&state, device);
        state.on_midi_message(device, &[0x90, 60, 100]);
        for _ in 0..super::KEEP_EVENTS + 1 {
            state.note_bus_midi(bus, &[0x90, 64, 100]);
        }
        assert!(state.midi_monitor(0).missed);
        let next = state.clear_midi_monitor();
        let cleared = state.midi_monitor(0);
        assert!(cleared.events.is_empty());
        assert!(!cleared.missed);
        assert_eq!(
            cleared.sources.len(),
            2,
            "clear log does not clear controls"
        );
        state.set_config(
            api::ConfigKey::field(api::ConfigField::MidiLog),
            api::value_of(&false).unwrap(),
        );
        state.on_midi_message(device, &[0x80, 60, 0]);
        state.note_bus_midi(bus, &[0x80, 64, 0]);
        let disabled = state.midi_monitor(next - 1);
        assert_eq!(disabled.next, next);
        assert!(disabled.events.is_empty());
        assert_eq!(disabled.sources, cleared.sources);
        state.set_config(
            api::ConfigKey::field(api::ConfigField::MidiLog),
            api::value_of(&true).unwrap(),
        );
        state.on_midi_message(device, &[0x80, 60, 0]);
        state.note_bus_midi(bus, &[0x80, 64, 0]);
        let resumed = state.midi_monitor(next - 1);
        assert_eq!(
            resumed.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [next, next + 1]
        );
        assert!(!resumed.missed);
    }
}
