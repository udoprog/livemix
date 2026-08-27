//! Everything the desk's devices have said, kept so somebody can look at it.
//!
//! **A control surface that does nothing is the hardest fault on a desk**,
//! because there are four places it can be wrong and none of them says which:
//! the device may not be named, the cable may carry nothing, the surface may
//! send a message nobody expected, or the mapping may listen for a different
//! one. Every one of those looks the same from a fader that will not move — and
//! livemix could answer none of them, because nothing kept what arrived.
//!
//! So every message a device sends is written down here on its way past, and the
//! monitor window reads it.
//!
//! # Two readings of one stream
//!
//! What *has* happened is a log: a message, when it arrived, and which device
//! sent it, oldest first — the same shape (and the same `after`/`missed`/`next`
//! arithmetic) as [`crate::logging`]'s ring, for the same reason. It is a tail
//! rather than the whole run, and it says so.
//!
//! What *is* happening is a fold of the same stream: per source, where every
//! control it has touched is now. A log alone cannot answer "is this knob
//! sending anything" without somebody reading timestamps, and a fold alone
//! cannot answer "what did it send when I pressed that" — so both are kept, out
//! of one pass, and answered together ([`api::MidiMonitorResponse`]) so that the
//! two can never disagree.
//!
//! # Kept whether or not anybody is looking
//!
//! Unlike the meters, and deliberately: what somebody opening this window wants
//! first is the message they *just* sent, and a ring that started filling when
//! the window opened would be empty exactly then. The cost is bounded and small
//! — a surface running a clock is some forty messages a second, against a ring
//! of [`KEEP_EVENTS`] — and it is paid on the control plane, beside the
//! broadcast that already copies every message for the links.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use api::{MidiControl, MidiDeviceId, MidiMessage};

use super::SharedState;

/// How many messages are kept.
///
/// A fader sweep is a hundred and twenty of them and a chord is a dozen, so this
/// is a few minutes of somebody working a surface — long enough that a window
/// opened *after* the thing that went wrong still has it, and short enough that
/// a desk left running with a clock ticking into it never grows.
const KEEP_EVENTS: usize = 2_000;

/// What has been heard, and what is being heard.
#[derive(Default)]
pub(crate) struct Monitor {
    /// The tail, oldest first.
    events: VecDeque<api::MidiEvent>,
    /// The sequence the next message will take, counting from one — so `0` is a
    /// sequence no message has, which is what "everything you have" is asked
    /// with.
    next: u64,
    /// Every source that has said anything this run.
    ///
    /// Never pruned. A surface that has gone quiet is precisely what somebody
    /// opens the window to find out about, and a row that vanished when the
    /// cable was pulled would take the evidence with it.
    sources: HashMap<MidiDeviceId, Source>,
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
    /// Where each control it has touched is now.
    ///
    /// Ordered by the control rather than by when it moved, because that is the
    /// order it is *read* in: a table that reshuffled itself as somebody played
    /// would be one nobody can take a value off. Bounded by what a channel can
    /// name — sixteen channels of a hundred and twenty-eight — so a surface
    /// sweeping every controller it has is a table and not a leak.
    state: BTreeMap<MidiControl, Held>,
}

/// Where one control is.
#[derive(Clone, Copy)]
struct Held {
    value: i32,
    held: bool,
    at: u64,
}

impl SharedState<'_> {
    /// Write down one message on its way past.
    ///
    /// Called from [`SharedState::on_midi_message`] before anything is done
    /// with it, so what the monitor shows is what *arrived* rather than what
    /// livemix made of it: a message that matched no mapping, or that arrived
    /// while the desk was learning and was deliberately not applied, is exactly
    /// the message somebody is looking for.
    pub(crate) fn note_midi(&self, device: MidiDeviceId, data: &[u8]) {
        let at = now_ms();
        let mut monitor = self.inner_monitor().lock();

        let seq = monitor.next;
        monitor.next = seq.wrapping_add(1);

        // Before the push rather than after, so the deque never holds more than
        // it is allowed to; `crate::logging`'s ring is the same three lines.
        while monitor.events.len() >= KEEP_EVENTS {
            monitor.events.pop_front();
        }

        monitor.events.push_back(api::MidiEvent {
            seq,
            at,
            device,
            data: data
                .iter()
                .take(api::MIDI_EVENT_BYTES)
                .copied()
                .collect::<Vec<_>>(),
            len: data.len() as u32,
        });

        let source = monitor.sources.entry(device).or_default();
        source.count = source.count.saturating_add(1);
        source.at = at;

        // Only what names a control. A clock tick is a message the log has, and
        // a row in the live table saying where the clock *is* would be a row
        // that means nothing.
        if let MidiMessage::Voice {
            control,
            value,
            held,
        } = MidiMessage::read(data)
        {
            source.state.insert(control, Held { value, held, at });
        }
    }

    /// Everything kept after `after`, and what every source is doing.
    ///
    /// `after` is a sequence rather than a time, for the reason
    /// [`api::MidiEvent::seq`] gives.
    pub(crate) fn midi_monitor(&self, after: u64) -> api::MidiMonitorResponse {
        // What each device is called, read here rather than written down beside
        // each message: a device that is renamed is renamed everywhere at once,
        // and the alternative is a log that goes on calling it what it was.
        let named = self
            .midi_devices()
            .into_iter()
            .map(|(id, device)| (id, device.label(id)))
            .collect::<HashMap<_, _>>();

        let monitor = self.inner_monitor().lock();

        // The oldest message still kept. `next` counts from one and `events` is
        // a contiguous run ending just before it, so this is arithmetic rather
        // than a look.
        let oldest = monitor.next.saturating_sub(monitor.events.len() as u64);

        let mut sources = monitor
            .sources
            .iter()
            .map(|(&device, source)| api::MidiSource {
                device,
                // A source whose device has been deleted is still a source, and
                // what it can be called then is what it is keyed by. The row is
                // what says *something is sending and this desk no longer knows
                // what it is*, which is worth more than hiding it.
                label: named
                    .get(&device)
                    .cloned()
                    .unwrap_or_else(|| device.to_string()),
                count: source.count,
                at: source.at,
                state: source
                    .state
                    .iter()
                    .map(|(&control, held)| api::MidiState {
                        control,
                        value: held.value,
                        held: held.held,
                        at: held.at,
                    })
                    .collect(),
            })
            .collect::<Vec<_>>();

        // By name, because that is what the window draws them under and a map's
        // own order is a hash's. Ties broken by the identifier, so two devices
        // called the same thing keep a stable order between polls.
        sources.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.device.cmp(&b.device)));

        api::MidiMonitorResponse {
            events: monitor
                .events
                .iter()
                .filter(|event| event.seq > after)
                .cloned()
                .collect(),
            sources,
            missed: oldest.saturating_sub(after.saturating_add(1)),
            next: monitor.next,
        }
    }
}

/// Now, in milliseconds since the Unix epoch.
///
/// A clock that reports itself as before the epoch answers zero rather than
/// dropping the message, exactly as `logging::now_ms` does: the message is the
/// point and the stamp is what is beside it.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use api::{MidiControlKind, MidiDeviceId};

    use crate::shared::Shared;

    /// A desk with nothing on it, since everything here is about what arrives
    /// rather than about what is configured.
    fn desk() -> Shared {
        let config = crate::config::Config::new();
        Shared::from_config(&config).unwrap()
    }

    /// **What has been done and what is being done are one fold of one
    /// stream.** Every message is in the log in the order it arrived, and the
    /// live table holds only the last of them per control — a knob turned
    /// thirty times is thirty lines and one row.
    #[test]
    fn a_run_of_messages_is_a_log_and_one_row() {
        let shared = desk();
        let state = shared.shared();
        let device = MidiDeviceId::new(7);

        for value in [10, 40, 100] {
            state.on_midi_message(device, &[0xb0, 7, value]);
        }

        let answer = state.midi_monitor(0);

        assert_eq!(answer.events.len(), 3);
        assert_eq!(answer.next, 4);
        assert_eq!(answer.missed, 0);

        // Every message, in order, with the bytes it arrived as.
        let values = answer
            .events
            .iter()
            .map(|event| event.data[2])
            .collect::<Vec<_>>();

        assert_eq!(values, [10, 40, 100]);

        let [source] = &answer.sources[..] else {
            panic!("expected one source, got {}", answer.sources.len());
        };

        assert_eq!(source.device, device);
        assert_eq!(source.count, 3);

        let [state] = &source.state[..] else {
            panic!("expected one control, got {}", source.state.len());
        };

        assert_eq!(state.control.kind, MidiControlKind::Controller);
        assert_eq!(state.control.number, 7);
        assert_eq!(state.value, 100, "the table is where the knob is now");
    }

    /// **Grouped by source**, which is the whole of what a monitor is for on a
    /// desk with two surfaces on it: the same message from two devices is two
    /// rows, and a mapping that answers one of them is answering the one that
    /// says so here.
    #[test]
    fn two_devices_are_two_sources() {
        let shared = desk();
        let state = shared.shared();

        state.on_midi_message(MidiDeviceId::new(1), &[0xb0, 7, 64]);
        state.on_midi_message(MidiDeviceId::new(2), &[0xb0, 7, 64]);
        state.on_midi_message(MidiDeviceId::new(2), &[0x90, 60, 96]);

        let answer = state.midi_monitor(0);

        assert_eq!(answer.sources.len(), 2);

        let counts = answer
            .sources
            .iter()
            .map(|source| (source.device, source.count, source.state.len()))
            .collect::<Vec<_>>();

        assert_eq!(
            counts,
            [
                (MidiDeviceId::new(1), 1, 1),
                (MidiDeviceId::new(2), 2, 2),
            ]
        );
    }

    /// A key that is down says so, and stops saying so when it is let go — the
    /// one thing the log cannot answer without somebody reading it backwards.
    #[test]
    fn a_key_that_is_down_says_so_until_it_is_let_go() {
        let shared = desk();
        let state = shared.shared();
        let device = MidiDeviceId::new(7);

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
    fn what_has_rolled_out_of_the_ring_is_counted() {
        let shared = desk();
        let state = shared.shared();
        let device = MidiDeviceId::new(7);

        for _ in 0..super::KEEP_EVENTS + 10 {
            state.on_midi_message(device, &[0xb0, 7, 64]);
        }

        let answer = state.midi_monitor(0);

        assert_eq!(answer.events.len(), super::KEEP_EVENTS);
        assert_eq!(answer.missed, 10);

        // And asking again with what it now holds brings nothing, which is what
        // an idle window costs.
        let next = state.midi_monitor(answer.next - 1);
        assert!(next.events.is_empty());
        assert_eq!(next.missed, 0);
    }

    /// What cannot be read is still written down. A clock tick names no
    /// control, so it is a line and not a row — and the count says the desk
    /// heard it, which is what tells a surface sending nothing from one sending
    /// something nobody expected.
    #[test]
    fn a_message_that_names_no_control_is_a_line_and_not_a_row() {
        let shared = desk();
        let state = shared.shared();
        let device = MidiDeviceId::new(7);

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

        let mut dump = vec![0xf0, 0x43];
        dump.resize(200, 0x7f);
        dump.push(0xf7);

        state.on_midi_message(MidiDeviceId::new(7), &dump);

        let answer = state.midi_monitor(0);
        let event = &answer.events[0];

        assert_eq!(event.data.len(), api::MIDI_EVENT_BYTES);
        assert_eq!(event.len as usize, dump.len());
        assert_eq!(event.data[0], 0xf0);
    }
}
