//! What the desk does when a control surface sends something.
//!
//! Two things, and which one depends on whether anybody is learning:
//!
//! - **Armed**, the next message a surface sends is written down as a mapping
//!   onto whatever control was pointed at, and the arming is over.
//! - **Otherwise**, every mapping listening for that message moves its control.
//!
//! # Why learning is a mode the *server* is in
//!
//! It could have been the browser's: watch the messages, and when one arrives
//! while a control is selected, write the row. But a mapping is a stored fact
//! about the desk rather than about a tab, and two browsers each watching would
//! be two of them writing the same row from the same message. One place decides,
//! and everything else finds out the way it finds out about any other stored
//! setting — which is also what makes a second browser see the mapping appear.
//!
//! # Why it times out
//!
//! A desk left armed binds the next stray message to whatever was last
//! right-clicked, and a control surface with a clock on it is never quiet for
//! long. So arming is a thing that lapses; see [`LEARN_TIMEOUT`].

use std::time::{Duration, Instant};

use api::{
    ControlAddress, Controller, ControllerId, Direction, MachineId, McuControl, MidiBindingId,
    MidiMapping, MidiMode, MidiProtocol, PortId, Subscription, Takeover, Trigger,
};

use super::{ClientEvent, SharedState};

/// How long an arming lasts before it lapses.
///
/// [`api::MIDI_LEARN_TIMEOUT_MS`]'s, because the browser runs the same clock
/// over its own copy and two timeouts for one arming is one of them being wrong.
/// Why it is a timeout at all is stated there.
pub(crate) const LEARN_TIMEOUT: Duration = Duration::from_millis(api::MIDI_LEARN_TIMEOUT_MS);

/// What livemix is waiting to hear, and until when.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Learning {
    pub(crate) control: ControlAddress,
    pub(crate) until: Instant,
}

impl SharedState<'_> {
    /// Wait for the next message from any control surface, and map it onto
    /// `control`.
    ///
    /// Arming again re-aims rather than queueing: a person who right-clicks a
    /// second control has changed their mind, and two things waiting for one
    /// message is one of them getting it for reasons nobody could predict.
    pub(crate) fn arm_midi_learn(&self, control: ControlAddress) {
        *self.inner_midi_learn().lock() = Some(Learning {
            control,
            until: Instant::now() + LEARN_TIMEOUT,
        });

        self.notify(super::ClientEvent::MidiLearnChanged);
    }

    /// Stop waiting.
    pub(crate) fn disarm_midi_learn(&self) {
        if self.inner_midi_learn().lock().take().is_some() {
            self.notify(super::ClientEvent::MidiLearnChanged);
        }
    }

    /// What is being learned, if anything and if it has not lapsed.
    ///
    /// Checked on the way out rather than swept on a timer: there is no clock
    /// here to hang one on, and an arming nobody asks about has harmed nothing.
    pub(crate) fn midi_learning(&self) -> Option<ControlAddress> {
        let mut learning = self.inner_midi_learn().lock();

        let Some(current) = *learning else {
            return None;
        };

        if Instant::now() >= current.until {
            *learning = None;
            return None;
        }

        Some(current.control)
    }

    /// One raw MIDI 1.0 message, and the control port it arrived on.
    ///
    /// **What arrives on a port is read by every surface joined to it**, each
    /// in its own protocol — so this is the port half of the path and
    /// [`SharedState::on_surface_message`] is the surface half. A port joined
    /// to two controllers hands the message to both, which is the arrangement
    /// the protocol living on the connection is for.
    ///
    /// The monitor is written here rather than there, because this is the half
    /// that has the port in hand: a surface fed over a link has none, and what
    /// a line says it came in on is the whole of what answers *why is nothing
    /// arriving* on a surface heard on two.
    pub(crate) fn on_midi_message(&self, port: PortId, data: &[u8]) {
        for (controller, protocol) in self.controllers_of(port) {
            // **Written down once per surface that read it**, here where both
            // halves are in hand. A port joined to two surfaces is two lines,
            // because two things read it and each read it its own way — and a
            // line written once against the port could not say which.
            //
            // Written down before it is acted on: a message that matched no
            // mapping — or that arrived while the desk was learning, and was
            // deliberately not applied — is exactly the one somebody has the
            // window open to find. See `super::monitor`.
            self.note_midi(controller, port, data);
            self.on_surface_message(controller, protocol, data);
        }
    }

    /// One raw MIDI 1.0 message, and the surface that read it.
    ///
    /// **The entry point a message reaches whether it came off a port or off a
    /// link.** A surface shared from another machine has no local port at all,
    /// so a path that could only be entered with one had nowhere to put it;
    /// what everything below names is the controller.
    ///
    /// On a busy desk this is a great many messages that no mapping wants, so
    /// the cheap questions are asked first: is anything learning, and does any
    /// mapping listen for this.
    /// `protocol` is how *this* surface reads the port, which is what makes an
    /// MCU fader a fader rather than a pitch bend on channel 3. A port joined
    /// to two surfaces reaches this twice and may be read differently each
    /// time, which is the whole reason the protocol sits on the connection.
    pub(crate) fn on_surface_message(
        &self,
        controller: ControllerId,
        protocol: MidiProtocol,
        data: &[u8],
    ) {
        // Passed on before it is acted on, and passed on whatever this desk
        // makes of it: what a subscriber wants is what the *surface* said, and
        // a message this desk has no mapping for is one the machine over there
        // may well have.
        self.heard(controller, data);

        if let Some(control) = self.midi_learning() {
            // Only something a mapping could act on. A clock tick, an
            // active-sensing byte and a note-off all reach here, and binding a
            // control to one of those is a control that never moves again.
            if let Some(trigger) = learnable(protocol, data) {
                self.write_mapping(controller, control, trigger);
                self.disarm_midi_learn();
            }

            // Nothing is applied while learning: the message that made the
            // mapping should not also be the first thing it acts on, or a knob
            // touched to learn it also throws the fader wherever the knob
            // happened to be.
            return;
        }

        self.apply_midi_message(controller, data);
    }

    /// Move every control listening for this message.
    ///
    /// **Every** one, rather than the first: two mappings onto one knob is a
    /// thing somebody may well want — a fader riding two channels — and picking
    /// one of them would make which is a fact about iteration order.
    fn apply_midi_message(&self, controller: ControllerId, data: &[u8]) {
        for (id, mapping) in self.midi_mappings() {
            if mapping.controller != controller {
                continue;
            }

            let Some(value) = mapping.trigger.matches(data) else {
                continue;
            };

            // Where the control is *now*, which is what an absolute mode is
            // measured against and what a relative one steps from. A control
            // that is not there — a strip removed since the mapping was made —
            // simply does not move.
            let Some((current, span)) = self.control_position(mapping.control) else {
                continue;
            };

            let grip = self
                .inner_midi_grips()
                .lock()
                .get(&id)
                .copied()
                .unwrap_or_default();

            // **How wide the message is**, which is the fader's alone: an MCU
            // fader is fourteen bits of pitch bend, and read against a
            // controller's 127 it would reach the top of its travel in the
            // first hundredth of an inch.
            let full = mapping
                .trigger
                .mcu
                .map(|mcu| mcu.span())
                .unwrap_or(api::midi_binding::MIDI_MAX);

            let outcome = api::midi_binding::apply_wide(
                mapping.mode,
                mapping.takeover,
                grip,
                value,
                full,
                current,
                span,
            );

            // Stored back whether or not anything moved: a control that has not
            // caught up still has to remember where it is, or the crossing that
            // would catch it can never be seen.
            self.inner_midi_grips().lock().insert(id, outcome.grip);

            if let Some(position) = outcome.position {
                self.apply_control(mapping.control, position);
            }
        }
    }

    /// Write down a mapping, and tell everybody.
    fn write_mapping(&self, controller: ControllerId, control: ControlAddress, trigger: Trigger) {
        let mapping = MidiMapping {
            controller,
            control,
            trigger,
            // **What was learned decides the mode**, as far as one message can:
            // a note is a button, so it toggles. Everything else is assumed to be
            // a control with a position, which is what most of a surface is —
            // and the mapping window is where an encoder is corrected, because
            // one message genuinely cannot tell an encoder from a knob.
            mode: if trigger.note {
                MidiMode::Toggle
            } else {
                MidiMode::Absolute
            },
            takeover: Takeover::default(),
        };

        if let Some(payload) = mapping.encode() {
            self.set_config(MidiMapping::key(MidiBindingId::random()), payload);
        }
    }

    /// Every mapping this desk holds.
    pub(crate) fn midi_mappings(&self) -> Vec<(MidiBindingId, MidiMapping)> {
        self.config()
            .lock()
            .iter()
            .filter_map(|(key, value)| {
                Some((MidiMapping::id_of(key)?, MidiMapping::decode(value)?))
            })
            .collect()
    }

    /// Every controller this desk holds.
    ///
    /// Decoded on the way out rather than kept: the list moves when a person
    /// edits it, which is rarely, and everything below is a reading of it.
    pub(crate) fn controllers(&self) -> Vec<(ControllerId, Controller)> {
        self.config()
            .lock()
            .iter()
            .filter_map(|(key, value)| Some((Controller::id_of(key)?, Controller::decode(value)?)))
            .collect()
    }

    /// How one surface is read where nothing names a port; see
    /// [`Controller::protocol`].
    ///
    /// A surface that is not there at all reads raw, which is the same answer
    /// one joined to nothing gets: there is nothing to decode against.
    pub(crate) fn controller_protocol(&self, controller: ControllerId) -> MidiProtocol {
        self.config()
            .lock()
            .get(&Controller::key(controller))
            .and_then(Controller::decode)
            .map(|held| held.protocol())
            .unwrap_or_default()
    }

    /// Every control port on this desk: what a surface is heard on, and what a
    /// message is attributed by.
    ///
    /// **A port is one because a connection says so.** There is no flag: the
    /// ports table is asked only for the *direction*, which is what decides
    /// which side of a surface a connection is on. A port no controller names
    /// is an ordinary MIDI channel.
    pub(crate) fn control_ports(&self) -> Vec<PortId> {
        self.connected_ports(Direction::Input)
    }

    /// And every feedback port: what a motorised surface is told on.
    pub(crate) fn feedback_ports(&self) -> Vec<PortId> {
        self.connected_ports(Direction::Output)
    }

    /// Every port some controller is joined to, on one side of the desk.
    ///
    /// The two locks are taken one after the other rather than together: the
    /// connections come out of the configuration and the directions out of the
    /// ports, and holding both at once would be an order nothing else here
    /// uses — which is the only thing a deadlock needs.
    fn connected_ports(&self, direction: Direction) -> Vec<PortId> {
        let mut ports = self
            .controllers()
            .into_iter()
            .flat_map(|(_, held)| held.connections)
            .map(|c| c.port)
            .collect::<Vec<_>>();

        ports.sort();
        ports.dedup();

        let held = self.ports().lock();

        ports.retain(|id| {
            held.get(id)
                .is_some_and(|port| port.direction == direction && port.signal.is_midi())
        });

        ports
    }

    /// Which controllers read what arrives on one port, and how each reads it.
    ///
    /// **Every one of them, because a port may be joined to several and each
    /// reads it its own way.** One movement can satisfy a mapping on each,
    /// which is the arrangement the protocol living on the connection is for.
    pub(crate) fn controllers_of(&self, port: PortId) -> Vec<(ControllerId, MidiProtocol)> {
        self.controllers()
            .into_iter()
            .filter_map(|(id, held)| Some((id, held.protocol_of(port)?)))
            .collect()
    }

    /// The feedback ports one controller is told on.
    ///
    /// **Said outright rather than inferred.** This used to pair an ear to a
    /// mouth when their rules happened to match, which could not express a
    /// surface heard on two ports and told on one — and was an inference where
    /// a connection is a statement.
    /// **The protocol comes with the port**, because it is what decides how a
    /// message is *encoded* on the way out: a surface told through an MCU
    /// connection is moved by fourteen bits of pitch bend, and the same surface
    /// told through a raw one is moved by a controller message. A list of bare
    /// ports would leave that to be looked up again, once per message, from the
    /// row this already has open.
    pub(crate) fn controller_mouths(
        &self,
        controller: ControllerId,
    ) -> Vec<(PortId, MidiProtocol)> {
        let Some((_, held)) = self
            .controllers()
            .into_iter()
            .find(|&(id, _)| id == controller)
        else {
            return Vec::new();
        };

        let outputs = self.feedback_ports();

        held.connections
            .iter()
            .map(|c| (c.port, c.protocol))
            .filter(|(port, _)| outputs.contains(port))
            .collect()
    }

    /// Every controller a machine on the far end of a link may listen to.
    ///
    /// **A surface, not a port**: one heard on two ports is shared once, and
    /// what a subscriber takes up is the thing with a name on it.
    pub(crate) fn advertised_controllers(&self) -> Vec<ControllerId> {
        self.controllers()
            .into_iter()
            .filter(|(_, held)| held.advertise)
            .map(|(id, _)| id)
            .collect()
    }

    /// Every device this desk has subscribed to on one other machine.
    ///
    /// Decoded on the way out for the reason the devices above are: the list
    /// moves when a person edits it, which is rarely.
    pub(crate) fn subscriptions(&self, machine: MachineId) -> Vec<(ControllerId, Subscription)> {
        self.config()
            .lock()
            .iter()
            .filter_map(|(key, value)| {
                let (held, controller) = Subscription::id_of(key)?;
                (held == machine).then_some((controller, Subscription::decode(value)?))
            })
            .collect()
    }

    /// Which devices this desk answers to are on another machine and driven by
    /// this one.
    ///
    /// By the name *this* desk knows each one as, which is what everything
    /// downstream names a surface by; see [`Subscription::local`]. What decides
    /// it is what the sharing end said, not what this one asked for — a claim is
    /// the sharing machine's to grant.
    pub(crate) fn driven_here(&self) -> Vec<ControllerId> {
        let Some(mine) = self.peer_config().machine else {
            return Vec::new();
        };

        let held = self.shared_devices().lock();
        let mut driven = Vec::new();

        for shared in held.iter() {
            if shared.driven_by != Some(mine) {
                continue;
            }

            let key = Subscription::key(shared.machine, shared.controller);

            if let Some(subscription) = self
                .config()
                .lock()
                .get(&key)
                .and_then(Subscription::decode)
            {
                driven.push(subscription.local);
            }
        }

        driven
    }

    /// Which machine currently drives one of *this* desk's control ports, if
    /// any.
    ///
    /// **The sharing end's answer, and the only one.** Every subscriber is told
    /// it in what this machine shares, so all of them draw the same thing rather
    /// than each believing it won the claim.
    pub(crate) fn driver_of(&self, controller: ControllerId) -> Option<MachineId> {
        self.inner_driving().lock().get(&controller).copied()
    }

    /// Settle what one machine is asking to drive.
    ///
    /// **First come, and it is held rather than granted forever**: a surface
    /// somebody else already drives is not taken, and every one this machine
    /// held and no longer asks for is let go — so a subscriber that stops asking
    /// releases it without anybody pressing anything, and so does one whose link
    /// went away (`peer::sharing::Sharing::gone` asks for nothing).
    ///
    /// Only a surface this desk actually shares **and has a feedback port for**
    /// can be claimed. The first stops a claim outliving the flag that made it
    /// possible; the second is what used to be a device's `feedback` flag and
    /// is a better answer than a flag — driving a surface means writing to its
    /// feedback port, so one without any is a surface there is nothing to
    /// grant.
    pub(crate) fn set_driving(&self, machine: MachineId, wanted: &[ControllerId]) {
        let shared = self
            .advertised_controllers()
            .into_iter()
            .filter(|&id| !self.controller_mouths(id).is_empty())
            .collect::<Vec<_>>();

        {
            let mut driving = self.inner_driving().lock();
            let before = driving.clone();

            // What this machine holds and no longer wants.
            driving.retain(|id, held| *held != machine || wanted.contains(id));

            // And what it wants and nobody else holds.
            for &id in wanted {
                if shared.contains(&id) {
                    driving.entry(id).or_insert(machine);
                }
            }

            if *driving == before {
                return;
            }
        }

        // What a claim moving changes is what every subscriber is told, which is
        // the shared list — so this is the event that makes the next restatement
        // differ and go out.
        self.notify(ClientEvent::SharedDevicesChanged);
    }
}

/// The message this is, if it is one a control could be bound to.
///
/// **Not everything a surface sends is a gesture.** A clock tick, an
/// active-sensing byte, a pitch bend and a program change all arrive down the
/// same cable, and a mapping learned onto one of those is a control that never
/// moves again — or one that moves in time with the music. So learning answers
/// only to the two things a person actually pressed: a controller, and a note.
///
/// A note-*off* is deliberately not learnable even though it matches. Learning
/// happens on the press, and taking the release would bind the pad to the moment
/// somebody let go of it.
fn learnable(protocol: MidiProtocol, data: &[u8]) -> Option<Trigger> {
    // **Decoded rather than matched, where the connection says MCU.** The
    // assignment is part of the protocol -- strip 3's fader *is* pitch bend on
    // channel 3 -- so what is stored is the control's name and not the bytes
    // that happen to spell it. A message the vocabulary does not have is not
    // learnable at all here: it is a clock, or a button this desk has no word
    // for, and writing the raw form instead would quietly make an MCU surface
    // half raw.
    if protocol == MidiProtocol::Mcu {
        let (mcu, _) = McuControl::decode(data)?;

        return Some(Trigger {
            mcu: Some(mcu),
            ..Trigger::default()
        });
    }

    let [status, a, ..] = data else {
        return None;
    };

    let channel = status & 0x0f;

    match status & 0xf0 {
        0xb0 => Some(Trigger {
            channel,
            controller: *a,
            note: false,
            mcu: None,
        }),
        0x90 => Some(Trigger {
            channel,
            controller: *a,
            note: true,
            mcu: None,
        }),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use api::{Connection, Controller, ControllerId, Direction, MidiProtocol, PortId, Signal};

    use crate::shared::SharedState;

    /// Stand up a surface the way a desk actually holds one: a controller, a
    /// MIDI input joined to it to be heard on, and a MIDI output joined to it
    /// to be told on.
    ///
    /// **The connections are what make it a surface.** There is no flag on
    /// either port: a port is a control port because a controller names it, and
    /// which side it is on is its own direction.
    pub(crate) fn surface(
        state: &SharedState<'_>,
        protocol: MidiProtocol,
    ) -> (ControllerId, PortId, PortId) {
        let ear = state.add_port(Direction::Input, api::Kind::Mono, Signal::Midi);
        let mouth = state.add_port(Direction::Output, api::Kind::Mono, Signal::Midi);
        let id = join(state, &[(ear, protocol), (mouth, protocol)]);
        (id, ear, mouth)
    }

    /// A surface with nothing to tell it on: one that is listened to and has no
    /// motors, which is most of them.
    pub(crate) fn deaf_surface(
        state: &SharedState<'_>,
        protocol: MidiProtocol,
    ) -> (ControllerId, PortId) {
        let ear = state.add_port(Direction::Input, api::Kind::Mono, Signal::Midi);
        let id = join(state, &[(ear, protocol)]);
        (id, ear)
    }

    /// Make a controller joined to these ports, and answer what it is called.
    pub(crate) fn join(state: &SharedState<'_>, ports: &[(PortId, MidiProtocol)]) -> ControllerId {
        let id = ControllerId::random();

        let held = Controller {
            connections: ports
                .iter()
                .map(|&(port, protocol)| Connection { port, protocol })
                .collect(),
            ..Controller::default()
        };

        if let Some(payload) = held.encode() {
            state.set_config(Controller::key(id), payload);
        }

        id
    }

    /// Say that a surface may be listened to from another machine.
    pub(crate) fn share(state: &SharedState<'_>, id: ControllerId) {
        let mut held = state
            .controllers()
            .into_iter()
            .find(|&(held, _)| held == id)
            .map(|(_, held)| held)
            .unwrap_or_default();

        held.advertise = true;

        if let Some(payload) = held.encode() {
            state.set_config(Controller::key(id), payload);
        }
    }

    /// And what it is called, for a test that reads a name back.
    pub(crate) fn name(state: &SharedState<'_>, id: ControllerId, name: &str) {
        let mut held = state
            .controllers()
            .into_iter()
            .find(|&(held, _)| held == id)
            .map(|(_, held)| held)
            .unwrap_or_default();

        held.name = Some(name.to_owned());

        if let Some(payload) = held.encode() {
            state.set_config(Controller::key(id), payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use anyhow::Result;

    use super::testing::{deaf_surface, share, surface};
    use super::*;

    /// **Learning answers to a gesture and to nothing else.**
    ///
    /// A clock tick is twenty-four messages a beat, and a control bound to one
    /// is a fader that moves in time with the music. Active sensing arrives
    /// every 300 ms from a device that thinks it might be unplugged. Neither is
    /// somebody pressing something.
    #[test]
    fn only_a_gesture_can_be_learned() {
        let raw = MidiProtocol::Raw;

        // A controller and a note: the two things a person pressed.
        assert_eq!(
            learnable(raw, &[0xb2, 7, 64]),
            Some(Trigger {
                channel: 2,
                controller: 7,
                note: false,
                mcu: None,
            })
        );

        assert_eq!(
            learnable(raw, &[0x90, 36, 100]),
            Some(Trigger {
                channel: 0,
                controller: 36,
                note: true,
                mcu: None,
            })
        );

        // And everything else that comes down the same cable.
        assert_eq!(learnable(raw, &[0xf8]), None, "a clock tick");
        assert_eq!(learnable(raw, &[0xfe]), None, "active sensing");
        assert_eq!(learnable(raw, &[0xe0, 0, 64]), None, "a pitch bend");
        assert_eq!(learnable(raw, &[0xc0, 5]), None, "a program change");
        assert_eq!(learnable(raw, &[0x80, 36, 0]), None, "a note-off");
        assert_eq!(learnable(raw, &[]), None);
    }

    /// **The same bytes, read as the control they name.**
    ///
    /// A pitch bend is not learnable at all on a raw connection — it is the
    /// wheel, and there is nothing in a [`Trigger`] to say which wheel — and on
    /// an MCU one it is strip 3's fader, which is the difference the protocol
    /// on the connection is for. The two assertions are the same message.
    ///
    /// **And a message the vocabulary does not have is not learned rawly
    /// instead.** Falling back would make an MCU surface half raw at whichever
    /// button the table happens not to cover, which is a mapping that works
    /// until somebody presses the wrong thing.
    #[test]
    fn an_mcu_connection_learns_the_control_and_not_the_bytes() {
        let bend = [0xe3, 0x40, 0x51];

        assert_eq!(learnable(MidiProtocol::Raw, &bend), None);

        assert_eq!(
            learnable(MidiProtocol::Mcu, &bend),
            Some(Trigger {
                mcu: Some(McuControl {
                    kind: api::McuKind::Fader,
                    strip: 3,
                }),
                ..Trigger::default()
            })
        );

        // A note the MCU vocabulary has no word for, which a raw connection
        // would have learned happily.
        assert!(learnable(MidiProtocol::Raw, &[0x90, 0x40, 0x7f]).is_some());
        assert_eq!(learnable(MidiProtocol::Mcu, &[0x90, 0x40, 0x7f]), None);
    }

    /// **Arming, moving a knob, and finding a mapping.** The whole gesture, and
    /// the point at which every piece of this feature meets: an address the
    /// server can resolve, a device it has been told about, a message it can
    /// read, and a row it writes down.
    #[test]
    fn a_message_arriving_while_armed_becomes_a_mapping() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();

        let control = ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        // The control port the knob arrives on, which is what the mapping is
        // keyed by: a message is attributed by where it came in.
        let device = deaf_surface(&state, api::MidiProtocol::Raw).0;

        state.arm_midi_learn(control);
        assert_eq!(state.midi_learning(), Some(control));

        // A clock tick is not a gesture, so it neither binds nor disarms.
        state.on_surface_message(device, MidiProtocol::Raw, &[0xf8]);
        assert_eq!(
            state.midi_learning(),
            Some(control),
            "a clock tick bound it"
        );
        assert!(state.midi_mappings().is_empty());

        // A knob is.
        state.on_surface_message(device, MidiProtocol::Raw, &[0xb2, 7, 64]);

        assert_eq!(state.midi_learning(), None, "it stayed armed");

        let mappings = state.midi_mappings();
        assert_eq!(mappings.len(), 1);

        let (_, mapping) = &mappings[0];
        assert_eq!(mapping.control, control);
        assert_eq!(mapping.controller, device);
        assert_eq!(mapping.trigger.channel, 2);
        assert_eq!(mapping.trigger.controller, 7);
        assert_eq!(mapping.mode, api::MidiMode::Absolute);
    }

    /// **A fader moved on an MCU surface writes a mapping naming that fader,
    /// and moves the strip across its whole travel.**
    ///
    /// The done-criterion of the item, end to end. Two things are being
    /// asserted and the second is the one that would rot quietly: the mapping
    /// says *strip 3's fader* rather than a channel and a number, **and** the
    /// value is read as the fourteen bits it actually carries. Read against a
    /// controller's 127 a fader reaches the top of the mix in the first
    /// hundredth of an inch of its throw, which is a mapping that looks
    /// perfectly correct on the row and is unusable in the hand.
    #[test]
    fn an_mcu_fader_learns_as_a_fader_and_moves_the_whole_way() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();

        let control = ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        let device = deaf_surface(&state, MidiProtocol::Mcu).0;

        state.arm_midi_learn(control);

        // Strip 3's fader, all the way down: pitch bend on channel 3 with both
        // halves at zero.
        state.on_surface_message(device, MidiProtocol::Mcu, &[0xe3, 0x00, 0x00]);

        let mappings = state.midi_mappings();
        assert_eq!(mappings.len(), 1);

        let (_, mapping) = &mappings[0];

        assert_eq!(
            mapping.trigger.mcu,
            Some(McuControl {
                kind: api::McuKind::Fader,
                strip: 3,
            }),
            "the mapping did not name the control it saw"
        );

        // The fader ships at unity and the message said the bottom, so it
        // follows -- `Takeover` lets a control that disagrees by the whole
        // travel through, which the raw path already asserts.
        state.on_surface_message(device, MidiProtocol::Mcu, &[0xe3, 0x00, 0x00]);
        assert_eq!(state.ports().lock()[&port].state.gain, 0.0);

        // **The top of the throw, said in fourteen bits.** Read as seven this
        // is `0x7f` out of `0x7f` at both ends of the travel, so the assertion
        // below passes either way; what tells them apart is the *middle*.
        state.on_surface_message(device, MidiProtocol::Mcu, &[0xe3, 0x7f, 0x7f]);
        assert_eq!(state.ports().lock()[&port].state.gain, 1.0);

        // **Two messages that differ only in the fine half**, which is the one
        // pair that can tell the readings apart. A seven-bit reader takes the
        // coarse byte and calls it the value, so to it these are the same
        // message and the fader does not move at all; gross position cannot
        // separate them, because the coarse half *is* the position to within
        // one step of 128.
        state.on_surface_message(device, MidiProtocol::Mcu, &[0xe3, 0x00, 0x40]);
        let coarse = state.ports().lock()[&port].state.gain;

        state.on_surface_message(device, MidiProtocol::Mcu, &[0xe3, 0x7f, 0x40]);
        let fine = state.ports().lock()[&port].state.gain;

        assert!(
            fine > coarse,
            "the fine half of a fader moved nothing: {coarse} then {fine}, \
             so it is being read as seven bits"
        );
    }

    /// **Exactly one machine drives a surface, and it is the one that asked
    /// first.** Two mixers with different mixes both feeding one motorised
    /// surface is the case that makes two subscribers worth having, and the
    /// faders visibly fight — so the second ask is not granted, and every
    /// subscriber is told the same answer rather than each believing it won.
    #[test]
    fn one_machine_drives_a_surface() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let (ear, _, _) = surface(&state, api::MidiProtocol::Raw);
        share(&state, ear);

        let one = MachineId::new(1);
        let two = MachineId::new(2);

        state.set_driving(one, &[ear]);
        assert_eq!(state.driver_of(ear), Some(one));

        state.set_driving(two, &[ear]);
        assert_eq!(state.driver_of(ear), Some(one), "the second ask won");

        // And it is *held*, not granted: a machine that stops asking lets it go,
        // which is also what a link going away does — that end asks for nothing.
        state.set_driving(one, &[]);
        state.set_driving(two, &[ear]);
        assert_eq!(state.driver_of(ear), Some(two));
    }

    /// **A surface nobody shares cannot be driven**, whoever asks. The claim is
    /// what the sharing end hands out, so one that outlived the flag that made
    /// it possible would be a machine driving hardware its owner had stopped
    /// offering.
    #[test]
    fn a_surface_that_is_not_shared_cannot_be_driven() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        // It has motors — a feedback port answers for it — and it is not
        // shared.
        let (ear, _, _) = surface(&state, api::MidiProtocol::Raw);

        state.set_driving(MachineId::new(1), &[ear]);
        assert_eq!(state.driver_of(ear), None);
    }

    /// And neither can one with nothing to drive: a surface with no feedback
    /// port has nothing to be told, so a claim on it is a press that would do
    /// nothing.
    ///
    /// **Which is the flag that went.** A device row said whether it had motors
    /// and somebody had to set it; a surface has them when somebody made the
    /// port that reaches them, which is the same answer arrived at by making
    /// the thing rather than by describing it.
    #[test]
    fn a_surface_with_no_feedback_port_cannot_be_driven() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let (ear, _) = deaf_surface(&state, api::MidiProtocol::Raw);
        share(&state, ear);

        state.set_driving(MachineId::new(1), &[ear]);
        assert_eq!(state.driver_of(ear), None);
    }

    /// **The message that made the mapping does not also act on it.**
    ///
    /// Otherwise the knob somebody touched to learn a fader also throws that
    /// fader to wherever the knob happened to be sitting — which is the jump the
    /// take-over rule exists to prevent, arriving one message earlier.
    #[test]
    fn learning_a_control_does_not_also_move_it() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();

        let before = state.ports().lock()[&port].state.gain;

        state.arm_midi_learn(ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        });

        state.on_surface_message(
            deaf_surface(&state, api::MidiProtocol::Raw).0,
            MidiProtocol::Raw,
            &[0xb0, 7, 0],
        );

        assert_eq!(
            state.ports().lock()[&port].state.gain,
            before,
            "learning threw the fader"
        );
    }

    /// A learned mapping then moves what it names, from the first message it
    /// hears.
    ///
    /// **It used to have to catch up first**, and this test used to say so:
    /// `write_mapping` stamps `Takeover::default()`, which was `Pickup`, under
    /// which a fader is dead until it crosses the mix. That is what a player
    /// reported as MIDI lag, and the default is now `Takeover::Now`. Pickup is
    /// still there to be chosen and its behaviour is still covered, by its own
    /// unit tests in `api::midi_binding`.
    #[test]
    fn a_learned_mapping_drives_its_control_from_the_first_message() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();
        // The control port the knob arrives on, which is what the mapping is
        // keyed by: a message is attributed by where it came in.
        let device = deaf_surface(&state, api::MidiProtocol::Raw).0;

        state.arm_midi_learn(ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        });

        // The message that made the mapping is not also the first thing it acts
        // on, so the fader is still where it shipped.
        state.on_surface_message(device, MidiProtocol::Raw, &[0xb0, 7, 100]);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            1.0,
            "learning moved it"
        );

        // The fader ships at unity and the knob is at the bottom: they disagree
        // by the whole travel, and the fader follows anyway rather than waiting
        // to be crossed.
        state.on_surface_message(device, MidiProtocol::Raw, &[0xb0, 7, 0]);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            0.0,
            "the fader did not follow the knob"
        );

        // And it goes on driving from wherever it is asked to.
        state.on_surface_message(device, MidiProtocol::Raw, &[0xb0, 7, 127]);
        assert_eq!(state.ports().lock()[&port].state.gain, 1.0);
    }
    /// **Only a control port is listened to**, which is the whole of what the
    /// flag is for: a MIDI input without it is a channel of the desk, and what
    /// a channel carries is the mix's business rather than something to bind
    /// controls to.
    ///
    /// This replaces a test about the Surface *role*, and the replacement is
    /// the item: a role said what a device was for on a row beside the desk,
    /// where the flag says what a port on the desk *is*.
    #[test]
    fn only_a_control_port_is_something_to_listen_to() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let (_, control) = deaf_surface(&state, api::MidiProtocol::Raw);

        // A MIDI channel beside it, and an audio port: neither is listened to,
        // and they are different reasons. One carries messages that are the
        // mix's; the other has no messages at all.
        let channel = state.add_port(Direction::Input, api::Kind::Mono, api::Signal::Midi);
        state.add_port(Direction::Input, api::Kind::Mono, api::Signal::Audio);

        let ports = state.control_ports();
        assert_eq!(ports, vec![control]);
        assert!(!ports.contains(&channel));
    }

    /// **A feedback port is not something to listen to**, which is the one way
    /// the two sides of a surface could have been confused: a controller names
    /// both, and which is which is the port's own direction.
    #[test]
    fn a_feedback_port_is_not_listened_to() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let (_, ear, mouth) = surface(&state, api::MidiProtocol::Raw);

        assert_eq!(state.control_ports(), vec![ear], "the ear is heard on");
        assert_eq!(state.feedback_ports(), vec![mouth], "the mouth is told on");
    }

    /// **Removing a control port stops the desk listening on it**, and that is
    /// the whole of what removal means now.
    ///
    /// This replaces a test about *retiring a device*, and the replacement is
    /// the item. A device row was marked gone rather than deleted, because a
    /// mapping named its device by the identifier that row was keyed by and
    /// dropping it orphaned every mapping against an id nothing would ever
    /// match again. A control port is a port of the desk: removing one removes
    /// it, and a mapping left naming it is an orphan the mapping window offers
    /// to re-attach — which is a repair somebody can actually make, where a
    /// dead identifier was not.
    ///
    /// **Unplugged is still not removed.** A control port whose rule matches
    /// nothing is a surface that is not there this second, which is a fact
    /// about the graph rather than a choice, and it goes on being listened to
    /// so that a surface coming back down the same cable needs no setting up.
    /// That distinction survived the change and this asserts it rather than
    /// trusting it.
    #[test]
    fn removing_a_control_port_stops_the_listening() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        // Two surfaces, each heard on a port of its own.
        let (_, going) = deaf_surface(&state, api::MidiProtocol::Raw);
        let (_, staying) = deaf_surface(&state, api::MidiProtocol::Raw);

        let mut ports = state.control_ports();
        ports.sort();

        let mut both = vec![going, staying];
        both.sort();

        assert_eq!(ports, both, "a joined port was not listened to");

        state.remove_port(going);

        assert_eq!(
            state.control_ports(),
            vec![staying],
            "a removed port was still listened to"
        );
    }

    /// A database that lives only as long as the test holding it.
    fn memory_db() -> String {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        format!("file:midi-restart-{id}?mode=memory&cache=shared")
    }

    /// **A learned mapping still names its controller after a restart.**
    ///
    /// Written to settle a report — *"MIDI mappings disappear when livemix is
    /// restarted"* — guessed to be "an issue with which identifier is assigned
    /// to a device". Reading the code found no mechanism for it: a controller is
    /// keyed `controller[<ControllerId>]`, so the identifier is *part of the
    /// stored key* and comes back exactly as it went in; the `random_u64()` that
    /// mints one runs when a controller is **added** and never when one is read;
    /// and both rows are `ConfigScope::Global`, so neither is a session's to
    /// lose.
    ///
    /// So this is the check that the reading was right, and it is deliberately
    /// end-to-end rather than a unit test of any one of those claims: the
    /// mapping is *learned* through the same gesture a person makes, written
    /// through the real batch, flushed to a real database, and read back into a
    /// state built from nothing — which is what a restart is. A test that
    /// asserted the id round-trips would have proved the half that was never in
    /// doubt.
    ///
    /// **What it means if this ever goes red**: there is a second mechanism
    /// behind that report, distinct from the remove-and-re-add identity bug, and
    /// it is here rather than in the identity work.
    ///
    /// The likelier explanation for what the user saw, and one no test here can
    /// reach: a stored device read as *absent* at startup, because the config
    /// loads before the graph has published its nodes. Pressing add again then
    /// minted a fresh id and orphaned every mapping, which is the identity bug
    /// arrived at by another road. There is no such row to press twice now: a
    /// controller is joined to a port, and a port is patched by a rule.
    #[tokio::test]
    async fn a_mapping_survives_a_restart() -> Result<()> {
        let db = crate::Db::open(memory_db())?.without_default_desk();

        // What is asserted after the restart, captured before it: an identity
        // read back out of the *reloaded* state and compared against itself
        // would pass no matter what either run did.
        let (device, control, port) = {
            let config = db.load().await?;
            let shared = crate::shared::Shared::from_config(&config)?;
            let client = shared.notify_client();
            let state = client.shared();

            let port = state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);

            let control = ControlAddress::Strip {
                strip: api::ControlStrip::Port {
                    direction: api::Direction::Input,
                    port,
                },
                control: api::StripControl::Gain,
            };

            // The surface the mapping will name, and the port it is heard on.
            let (device, ear) = deaf_surface(&state, api::MidiProtocol::Raw);

            // Learned rather than written: the mapping under test is the one a
            // person actually makes, and `write_mapping` is reached the way
            // `on_midi_message` reaches it.
            state.arm_midi_learn(control);
            state.on_midi_message(ear, &[0xb2, 7, 64]);
            assert_eq!(state.midi_learning(), None, "the knob did not bind");

            let mappings = state.midi_mappings();
            assert_eq!(mappings.len(), 1, "nothing was learned to begin with");
            assert_eq!(mappings[0].1.controller, device);

            assert!(db.drain(&client), "the batch owed nothing");
            db.flush(&client).await?;

            (device, control, port)
        };

        // The restart. Everything above is dropped at the end of that block, so
        // what follows shares nothing with it but the database — which is the
        // whole of what survives a restart in earnest.
        let reloaded = db.load().await?;
        let shared = crate::shared::Shared::from_config(&reloaded)?;
        let state = shared.shared();

        let mappings = state.midi_mappings();
        assert_eq!(mappings.len(), 1, "the mapping did not come back at all");

        let mapping = &mappings[0].1;

        assert_eq!(
            mapping.controller, device,
            "the mapping came back naming a different surface"
        );

        assert_eq!(
            mapping.control, control,
            "the mapping came back pointing at a different control"
        );

        // **Both ends, not just the mapping's own row.** A mapping that survived
        // while the thing it names did not is still a mapping that does nothing,
        // and it is indistinguishable from this side unless both are checked —
        // which is exactly the shape the orphaned-mapping bug takes.
        assert!(
            state.controllers().iter().any(|&(id, _)| id == device),
            "the mapping outlived the surface it names"
        );

        assert!(
            state.ports().lock().contains_key(&port),
            "the mapping outlived the port its control names"
        );

        Ok(())
    }
}
