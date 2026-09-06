//! The virtual instrument: a fake input device the browser plays.
//!
//! **The device is the port, and the port is a stored row.** Enabling mints an
//! ordinary MIDI input port named for the instrument and marked with
//! `ConfigField::Virtual`; disabling retires it. So the row exists exactly
//! while the device is enabled - disabled means it is offered nowhere, and a
//! desk that comes back up with the row still there comes back up with the
//! instrument still on. The row, rather than a separate stored switch, is the
//! point: routing, recording and the traffic window all key off the port's
//! identity, so the identity has to survive a restart, which a setting plus a
//! freshly minted id every boot would not.
//!
//! A strike crosses the websocket as a note and a velocity, and the server
//! synthesizes the MIDI 1.0 bytes into the same queue a cycle reads the way it
//! reads a peer's feed. Once the bytes are in the input channel's events they
//! are indistinguishable from hardware's, but *getting* them there is not
//! nothing: the queue has two ends held by two different threads, and the
//! reading end can go without the port going with it. See
//! [`SharedState::virtual_note`].

use crate::network::{Messages, Receiver, Sender};

use api::PortId;

use super::{ClientEvent, SharedState};

/// How many struck notes may be waiting for a cycle before one is dropped. A
/// cycle at a normal quantum is long past any chord a hand can play.
const INJECT_BYTES: usize = 1024;

/// What the port the instrument plays through is called, on the desk and on
/// the graph. Not localized: a device name, like a controller's ports.
pub(crate) const NAME: &str = "Virtual Instrument";

/// Both ends of the queue between a strike and a cycle, and the port they were
/// made for. The receiver is handed to the audio backend once, which is why
/// there is one and not a clone per taker - and why the port is here: a queue
/// whose port or whose reading end has gone is a queue that has to be made
/// again rather than written into.
#[derive(Default)]
pub(crate) struct Inject {
    port: Option<PortId>,
    sender: Option<Sender>,
    receiver: Option<Receiver>,
}

impl SharedState<'_> {
    /// Turn the fake input device on or off.
    pub(crate) fn set_virtual_instrument(&self, enabled: bool) {
        let port = self.virtual_instrument_port();

        match (enabled, port) {
            (false, Some(port)) => {
                // Dropped before the port is retired, so the two locks are
                // never held together.
                *self.inner_virtual_inject().lock() = Inject::default();

                self.retire_port(port);
            }
            (true, None) => {
                let port = self.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Midi);

                self.restate_port_config(
                    port,
                    api::ConfigField::Virtual.key(),
                    api::Value::from(true),
                );
                self.restate_port_config(
                    port,
                    api::ConfigField::Name.key(),
                    api::Value::from(String::from(NAME)),
                );
            }
            _ => {}
        }
    }

    /// The port the instrument plays through, while it is enabled.
    pub(crate) fn virtual_instrument_port(&self) -> Option<PortId> {
        self.ports()
            .lock()
            .values()
            .find(|port| port.virtual_instrument)
            .map(|port| port.id)
    }

    /// One strike, as the keyboard said it: a note on at `velocity`, or a note
    /// off where the velocity is zero, as MIDI 1.0 bytes.
    ///
    /// The queue is made here rather than with the port, and made again
    /// whenever the standing one cannot be reached - a different port, or a
    /// reading end the backend has taken and since dropped. Either way the
    /// event that follows is what asks the backend to come back for it, so a
    /// queue is never written into with nobody holding the other end.
    pub(crate) fn virtual_note(&self, note: u8, velocity: u8) {
        let Some(port) = self.virtual_instrument_port() else {
            return;
        };

        let note = note.min(127);
        let velocity = velocity.min(127);

        let bytes = match velocity {
            0 => [0x80, note, 0],
            _ => [0x90, note, velocity],
        };

        let created = {
            let mut inject = self.inner_virtual_inject().lock();

            let reachable = inject.sender.as_ref().is_some_and(Sender::has_reader);

            if !reachable || inject.port != Some(port) {
                let (sender, receiver) = Messages::with_bytes(INJECT_BYTES);
                inject.port = Some(port);
                inject.sender = Some(sender);
                inject.receiver = Some(receiver);
                true
            } else {
                false
            }
        };

        if let Some(sender) = self.inner_virtual_inject().lock().sender.as_mut() {
            sender.send(&bytes);
        }

        if created {
            // The audio backend wires the queue when it sees the port again.
            self.notify(ClientEvent::PortUpdated(port));
        }
    }

    /// Take the reading end of the strike queue, for the cycle to drain.
    pub(crate) fn take_virtual_inject(&self) -> Option<Receiver> {
        self.inner_virtual_inject().lock().receiver.take()
    }
}

#[cfg(test)]
mod tests {
    use crate::shared::{ClientEvent, Shared, SharedClient};

    use api::PortId;

    /// A desk with nothing on it.
    fn desk() -> Shared {
        let config = crate::config::Config::new();
        Shared::from_config(&config).unwrap()
    }

    /// Whether a client was told to look at one port again, draining whatever
    /// else it was told at the same time.
    fn told_about(client: &SharedClient, port: PortId) -> bool {
        let mut told = false;

        while let Some((_, event)) = client.next() {
            told |= matches!(event, ClientEvent::PortUpdated(id) if id == port);
        }

        told
    }

    /// **The strike that makes the queue asks the backend to come back for
    /// it.** The queue is made on the first strike, and the audio backend wires
    /// a port when it first sees one - which is before any strike, so it takes
    /// nothing and would never ask again. This event is the whole of what makes
    /// the lazy queue reach a cycle; without it every strike goes somewhere
    /// nobody reads.
    #[test]
    fn the_strike_that_makes_the_queue_says_so() {
        let shared = desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        let port = state.virtual_instrument_port().expect("the port");
        let client = shared.notify_client();

        assert!(
            state.take_virtual_inject().is_none(),
            "a backend wiring the port before a strike found a queue"
        );

        state.virtual_note(60, 96);

        assert!(told_about(&client, port));

        // Held rather than dropped: a queue is standing only while somebody is
        // reading it, which is what the strike below is about.
        let held = state.take_virtual_inject();
        assert!(held.is_some());

        state.virtual_note(60, 0);

        assert!(
            !told_about(&client, port),
            "a strike into a standing queue asked for the wiring again"
        );
    }

    /// **A queue belongs to the port it was made for.** The device can go away
    /// without the switch being touched - the strip is an ordinary port and the
    /// mixer will delete one - so the queue left behind has a reading end the
    /// backend has already taken and dropped. Minting the device again then
    /// finds a sender that still works and a queue that is not new, so nothing
    /// asks the backend to come back for it and every strike from then on goes
    /// into a ring nobody is holding.
    #[test]
    fn a_queue_does_not_outlive_its_port() {
        let shared = desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        let first = state.virtual_instrument_port().expect("the port");

        state.virtual_note(60, 96);

        drop(state.take_virtual_inject().expect("a queue to read"));

        state.remove_port(first);
        state.set_virtual_instrument(true);

        let second = state.virtual_instrument_port().expect("the port again");
        assert_ne!(first, second);

        let client = shared.notify_client();

        state.virtual_note(60, 96);

        assert!(told_about(&client, second));

        let mut received = state.take_virtual_inject().expect("a queue to read");
        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard, [vec![0x90, 60, 96]]);
    }

    /// **A reading end can go without the port going with it, and the queue has
    /// to be made again when it does.** The backend takes the receiver once and
    /// may let it go while the port stands exactly where it was - a bridge
    /// rebuilt after a daemon restart, or a reconcile pass that could not
    /// resolve the port's index that instant. The sender left behind still
    /// accepts every byte written into it, so nothing about a strike says the
    /// ring has stopped being drained, and `take_virtual_inject` had already
    /// handed out the only reading end there was.
    #[test]
    fn a_strike_makes_the_queue_again_once_its_reader_has_gone() {
        let shared = desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        let port = state.virtual_instrument_port().expect("the port");

        state.virtual_note(60, 96);

        drop(state.take_virtual_inject().expect("a queue to read"));

        let client = shared.notify_client();

        state.virtual_note(62, 80);

        assert!(
            told_about(&client, port),
            "nothing asked the backend back for the queue"
        );

        let mut received = state
            .take_virtual_inject()
            .expect("a queue to read, made again");

        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard, [vec![0x90, 62, 80]]);
    }

    #[test]
    fn enabling_mints_one_named_midi_input_port() {
        let shared = desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);

        let port = state.virtual_instrument_port().expect("the port");

        let ports = state.ports().lock();
        let port = ports.get(&port).expect("the port on the desk");

        assert_eq!(port.direction, api::Direction::Input);
        assert!(port.signal.is_midi());
        assert_eq!(port.name, super::NAME);
    }

    #[test]
    fn disabling_retires_the_port_and_the_queue() {
        let shared = desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);
        state.set_virtual_instrument(false);

        assert!(state.virtual_instrument_port().is_none());
        assert!(state.take_virtual_inject().is_none());
    }

    #[test]
    fn a_strike_becomes_midi_1_0_bytes() {
        let shared = desk();
        let state = shared.shared();

        state.set_virtual_instrument(true);
        state.virtual_note(60, 96);
        state.virtual_note(60, 0);

        let mut received = state.take_virtual_inject().expect("a queue to read");
        let mut heard = Vec::new();
        received.drain(&mut |data| heard.push(data.to_vec()));

        assert_eq!(heard, vec![vec![0x90, 60, 96], vec![0x80, 60, 0]]);
    }

    #[test]
    fn a_strike_on_a_disabled_instrument_is_nowhere() {
        let shared = desk();
        let state = shared.shared();

        state.virtual_note(60, 96);

        assert!(state.take_virtual_inject().is_none());
    }

    #[test]
    fn the_port_comes_back_from_its_row() {
        let mut config = crate::config::Config::new();

        config.ports.push(crate::config::Port {
            direction: api::Direction::Input,
            id: api::PortId::new(7),
            order: 0,
            channel: api::Channel::default(),
            kind: api::Kind::Mono,
            signal: api::Signal::Midi,
            style: api::Style::default(),
            controllers: Vec::new(),
            name: String::new(),
            gain: 1.0,
            trim: 1.0,
            polarity: api::Polarity::FLAT,
            balance: 0.0,
            mute: false,
            solo: false,
            solo_safe: false,
            analyze: false,
            meter: api::Insertion::PostFaderEffects,
            monitor: false,
            desktop: false,
            device: false,
            virtual_instrument: true,
            midi: api::MidiMeter::Auto,
            width: api::STRIP_UNITS,
            layout: None,
            outputs: std::collections::BTreeMap::new(),
        });

        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        assert!(state.virtual_instrument_port().is_some());
    }
}
