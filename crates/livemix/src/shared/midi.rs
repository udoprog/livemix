//! What the desk does when a controller sends something.
//!
//! While learning is armed, the next message is written down as a mapping onto
//! whatever control was pointed at; otherwise every mapping listening for that
//! message moves its control.
//!
//! Learning is a mode the *server* is in rather than a browser: a mapping is a
//! stored fact about the desk, and two browsers each watching would be two of
//! them writing the same row. It lapses, or a desk left armed binds the next
//! stray message to whatever was last right-clicked; see [`LEARN_TIMEOUT`].

use std::collections::HashSet;
use std::time::{Duration, Instant};

use api::{
    ConfigField, ControlAddress, Controller, ControllerId, Direction, MachineId, McuControl,
    MidiBindingId, MidiMapping, MidiMode, MidiProtocol, PortId, Signal, Subscription, Takeover,
    Trigger,
};

use super::{ClientEvent, SharedState};

/// How long an arming lasts before it lapses.
pub(crate) const LEARN_TIMEOUT: Duration = Duration::from_millis(api::MIDI_LEARN_TIMEOUT_MS);

/// How long the desk listens before deciding what was meant.
pub(crate) const LEARN_WINDOW: Duration = Duration::from_millis(api::MIDI_LEARN_WINDOW_MS);

/// What livemix is waiting to hear, and until when.
#[derive(Debug, Clone)]
pub(crate) struct Learning {
    pub(crate) control: ControlAddress,
    pub(crate) until: Instant,
    /// **Which arming this is**, so a pick can name the one it answers. A pick
    /// arriving for an arming the desk has moved past is dropped rather than
    /// bound; requests are handled a task each in no order anyone promised.
    pub(crate) arming: u64,
    /// **What has arrived that a mapping could be made from.**
    ///
    /// Learning used to bind the first message and disarm, so two controllers
    /// moved together was a coin toss nobody was shown. Everything inside the
    /// window is collected instead, and what is done with it depends on how many
    /// there are: one binds, several ask.
    pub(crate) candidates: Vec<api::MidiLearnCandidate>,
    /// When the window closes, or `None` before anything has arrived. Opened by
    /// the *first* candidate rather than by the arming: a person reaches for a
    /// knob some seconds after choosing the control, and a window measured from
    /// the arming would be shut before they got there.
    pub(crate) closes: Option<Instant>,
}

impl SharedState<'_> {
    /// Wait for the next message from any controller, and map it onto
    /// `control`.
    pub(crate) fn arm_midi_learn(&self, control: ControlAddress) {
        let mut learning = self.inner_midi_learn().lock();

        // Numbered from whatever the last arming was, so a pick can name the one
        // it answers and a late one names a number nobody holds any more.
        let arming = learning.as_ref().map_or(0, |held| held.arming) + 1;

        *learning = Some(Learning {
            control,
            until: Instant::now() + LEARN_TIMEOUT,
            arming,
            candidates: Vec::new(),
            closes: None,
        });

        drop(learning);
        self.notify(super::ClientEvent::MidiLearnChanged);
    }

    /// **What is being asked about**, where the window closed on more than one
    /// thing. Empty otherwise, which is every ordinary learn.
    /// `now` is a parameter for the reason [`SharedState::close_midi_learn_window`]
    /// takes one: so a test need not wait on a real quarter of a second.
    pub(crate) fn midi_learn_candidates(
        &self,
        now: Instant,
    ) -> (Vec<api::MidiLearnCandidate>, u64) {
        let learning = self.inner_midi_learn().lock();

        let Some(held) = learning.as_ref() else {
            return (Vec::new(), 0);
        };

        // Only once the window has shut. What has arrived while it is still open
        // is not an answer yet -- the second hand may still be on its way.
        let asking = held
            .closes
            .is_some_and(|at| now >= at && held.candidates.len() > 1);

        match asking {
            true => (held.candidates.clone(), held.arming),
            false => (Vec::new(), held.arming),
        }
    }

    /// **When the desk next has something to decide**, or `None` where it is
    /// waiting on a hand rather than on a clock.
    ///
    /// The application loop arms a timer on this rather than polling: a desk
    /// nobody is teaching should not wake up to look at an empty window.
    pub(crate) fn midi_learn_deadline(&self) -> Option<Instant> {
        self.inner_midi_learn().lock().as_ref()?.closes
    }

    /// **Decide what the window heard.** One candidate is what somebody meant
    /// and binds without asking; several is a question, and the desk holds them
    /// until it is answered.
    ///
    /// Called when the window closes rather than on a message, because the
    /// second controller has by definition not been heard from yet when the
    /// first one arrives.
    /// `now` is a parameter rather than read here so the decision can be tested
    /// without a test waiting on a real quarter of a second.
    pub(crate) fn close_midi_learn_window(&self, now: Instant) {
        let (control, one) = {
            let mut learning = self.inner_midi_learn().lock();

            let Some(held) = learning.as_mut() else {
                return;
            };

            if !held.closes.is_some_and(|at| now >= at) {
                return;
            }

            match held.candidates.len() {
                // Nothing arrived, which is a window that opened on a message
                // this desk could make no mapping from.
                0 => {
                    held.closes = None;
                    return;
                }
                1 => {
                    let control = held.control;
                    let one = held.candidates.first().cloned();
                    (control, one)
                }
                // More than one, so it is a question. Left standing for the
                // browser to answer; the arming's own timeout is what ends it if
                // nobody does.
                _ => {
                    drop(learning);
                    self.notify(super::ClientEvent::MidiLearnChanged);
                    return;
                }
            }
        };

        if let Some(one) = one {
            self.write_mapping(one.controller, control, one.trigger);
        }

        self.disarm_midi_learn();
    }

    /// **Answer the question**, binding one of what was heard.
    ///
    /// A pick naming an arming the desk has moved past does nothing: requests
    /// are handled a task each in no order anyone promised, so a pick can arrive
    /// after the arming it was about has lapsed and been replaced.
    pub(crate) fn pick_midi_learn(&self, arming: u64, pick: Option<api::MidiLearnCandidate>) {
        let control = {
            let learning = self.inner_midi_learn().lock();

            let Some(held) = learning.as_ref().filter(|held| held.arming == arming) else {
                return;
            };

            held.control
        };

        if let Some(pick) = pick {
            self.write_mapping(pick.controller, control, pick.trigger);
        }

        // Either way the question is over: a dismissal means *not this*, and
        // leaving the desk armed would bind the next stray message to whatever
        // was last right-clicked.
        self.disarm_midi_learn();
    }

    /// Stop waiting.
    pub(crate) fn disarm_midi_learn(&self) {
        if self.inner_midi_learn().lock().take().is_some() {
            self.notify(super::ClientEvent::MidiLearnChanged);
        }
    }

    /// What is being learned, if anything and if it has not lapsed.
    pub(crate) fn midi_learning(&self) -> Option<ControlAddress> {
        let mut learning = self.inner_midi_learn().lock();

        let Some(current) = learning.as_ref() else {
            return None;
        };

        if Instant::now() >= current.until {
            *learning = None;
            return None;
        }

        Some(current.control)
    }

    /// One raw MIDI 1.0 message, and the port it arrived on.
    pub(crate) fn on_midi_message(&self, port: PortId, data: &[u8]) {
        let mut read = false;

        for (controller, protocol) in self.controllers_of(port) {
            // Written down once per controller that read it, here where both halves
            // are in hand: a port joined to two controllers is two lines, each
            // reading it its own way. Before it is acted on, since a message that
            // matched no mapping is the one somebody has the window open to find.
            // See `super::monitor`.
            self.note_midi(api::MidiSubject::Controller { id: controller }, port, data);
            self.on_controller_message(controller, protocol, data);

            read = true;
        }

        // **And a port nobody reads is written down as itself.** An ordinary
        // MIDI channel has no controller and nothing to be read *as*, so it is
        // filed under the port and drawn raw, which is what somebody watching a
        // strip is asking for. Only where a watch opened the ear that got us
        // here: a port with neither is not being listened to at all.
        //
        // Not also done for a port a controller reads, or a watch on a control
        // port would draw every message twice - once in the controller's
        // vocabulary and once as bytes.
        if !read && self.is_watched(port) {
            self.note_midi(api::MidiSubject::Port { id: port }, port, data);
        }
    }

    /// One raw MIDI 1.0 message, and the controller that read it.
    pub(crate) fn on_controller_message(
        &self,
        controller: ControllerId,
        protocol: MidiProtocol,
        data: &[u8],
    ) {
        // Passed on before it is acted on, and passed on whatever this desk
        // makes of it: what a subscriber wants is what the *controller* said, and
        // a message this desk has no mapping for is one the machine over there
        // may well have.
        self.heard(controller, data);

        if self.midi_learning().is_some() {
            // Only something a mapping could act on. A clock tick, an
            // active-sensing byte and a note-off all reach here, and binding a
            // control to one of those is a control that never moves again.
            if let Some(trigger) = learnable(protocol, data) {
                self.note_learn_candidate(controller, trigger);
            }

            // Nothing is applied while learning: the message that made the
            // mapping should not also be the first thing it acts on, or a knob
            // touched to learn it also throws the fader wherever the knob
            // happened to be.
            return;
        }

        self.apply_midi_message(controller, data);
    }

    /// **Take one thing the window heard.**
    ///
    /// Nothing is bound here. The window is opened by the first candidate and
    /// what to do with what it caught is decided when it shuts -- the second
    /// controller has, by definition, not been heard from when the first one
    /// arrives, so binding on arrival is what made two hands a coin toss.
    ///
    /// **Deduped by what it is**, so a knob swept across its travel is one
    /// candidate sent fifty times rather than fifty candidates.
    fn note_learn_candidate(&self, controller: ControllerId, trigger: Trigger) {
        let mut learning = self.inner_midi_learn().lock();

        let Some(held) = learning.as_mut() else {
            return;
        };

        let candidate = api::MidiLearnCandidate {
            controller,
            trigger,
        };

        if held.candidates.contains(&candidate) {
            return;
        }

        held.candidates.push(candidate);

        // Opened by the first thing heard rather than by the arming: a person
        // reaches for a knob some seconds after choosing the control, and a
        // window measured from the arming would be shut before they got there.
        if held.closes.is_none() {
            held.closes = Some(Instant::now() + LEARN_WINDOW);
        }
    }

    /// Move every control listening for this message.
    fn apply_midi_message(&self, controller: ControllerId, data: &[u8]) {
        for (id, mapping) in self.midi_mappings() {
            if mapping.controller != controller {
                continue;
            }

            // Switched off without being forgotten; see `api::MidiMapping`.
            if !mapping.enabled {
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

            // **How much of that travel this mapping is allowed to reach.**
            // Narrowed here rather than inside `apply_wide`, so the arithmetic
            // stays one function of a span and the mapping's own opinion about
            // the span is applied once, where the span is fetched.
            let span = mapping.span_within(span);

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
                .mcu()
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
            // a control with a position, which is what most of a controller is —
            // and the mapping window is where an encoder is corrected, because
            // one message genuinely cannot tell an encoder from a knob.
            mode: if trigger.note {
                MidiMode::Toggle
            } else {
                MidiMode::Absolute
            },
            takeover: Takeover::default(),
            // The whole travel, said by saying nothing. Learning is one message
            // and one message cannot say how far of a fader somebody wants; the
            // range is narrowed afterwards, on the strip beside the mapping.
            range: None,
            // A mapping made by learning is one somebody just made on purpose.
            enabled: true,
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
    pub(crate) fn controllers(&self) -> Vec<(ControllerId, Controller)> {
        self.config()
            .lock()
            .iter()
            .filter_map(|(key, value)| Some((Controller::id_of(key)?, Controller::decode(value)?)))
            .collect()
    }

    /// How one controller reads what reaches it.
    pub(crate) fn controller_protocol(&self, controller: ControllerId) -> MidiProtocol {
        self.config()
            .lock()
            .get(&Controller::key(controller))
            .and_then(Controller::decode)
            .map(|held| held.protocol)
            .unwrap_or_default()
    }

    /// Make every controller the ports it owns, and unmake the one it stopped
    /// asking for.
    pub(crate) fn reconcile_controller_ports(&self) {
        let subscribed = self.subscribed_controllers();

        for (id, held) in self.controllers() {
            let mut moved = held.clone();

            // **A controller another machine is sharing has no ports and wants
            // none**: what feeds it arrives over the link, so a port made for it
            // here is one nothing writes to and nothing reads. Retired rather
            // than merely not made, because a controller can be local first and
            // taken up afterwards.
            if subscribed.contains(&id) {
                for port in held.ports() {
                    self.retire_port(port);
                }

                moved.control = None;
                moved.mouth = None;
            } else {
                if !self.has_midi_port(held.control, Direction::Input) {
                    moved.control =
                        Some(self.add_port(Direction::Input, api::Kind::Mono, Signal::Midi));
                }

                match held.feedback {
                    // Asked for and missing, or asked for and pointing at a port
                    // that is not there any more.
                    true if !self.has_midi_port(held.mouth, Direction::Output) => {
                        moved.mouth =
                            Some(self.add_port(Direction::Output, api::Kind::Mono, Signal::Midi));
                    }
                    // Switched off: the port goes, which is what switching the
                    // motors off *is*. There is no flag anywhere else to keep in
                    // step with this one.
                    false => {
                        if let Some(mouth) = held.mouth {
                            // **Retired rather than removed**, because this is
                            // the desk's own decision rather than the asking
                            // client's: a plain removal is reported to everyone
                            // *but* the client that asked, and that client is
                            // the one holding a strip that has to go. See
                            // `retire_port`.
                            self.retire_port(mouth);
                        }

                        moved.mouth = None;
                    }
                    _ => {}
                }

                self.name_controller_ports(id, &moved);
            }

            // Written back only where something moved, so a pass over a settled
            // desk is a read and not a broadcast to every screen watching.
            // **Restated, not set**, so the browser that pressed hears the
            // answer too: the row it sent had no ports on it, and these
            // identifiers are the desk's reply to it. See `restate_config`.
            if moved != held
                && let Some(payload) = moved.encode()
            {
                self.restate_config(Controller::key(id), payload);
            }
        }
    }

    /// Say on a controller's ports what the controller is called and what colour
    /// it is drawn in.
    fn name_controller_ports(&self, id: ControllerId, held: &Controller) {
        let name = api::Value::from(held.label(id));
        let style = held.style();

        for port in held.ports() {
            self.restate_port_config(port, ConfigField::Name.key(), name.clone());

            for field in [ConfigField::Color, ConfigField::TextColor] {
                let Some(value) = style.config(field) else {
                    continue;
                };

                self.restate_port_config(port, field.key(), api::Value::from(value));
            }
        }
    }

    /// Every port some controller names, whichever side it is on and whether or
    /// not the desk has drawn it yet.
    pub(crate) fn controller_ports(&self) -> HashSet<PortId> {
        self.controllers()
            .into_iter()
            .flat_map(|(_, held)| held.ports().collect::<Vec<_>>())
            .collect()
    }

    /// Every controller of this desk that stands for one another machine is
    /// sharing.
    fn subscribed_controllers(&self) -> HashSet<ControllerId> {
        self.config()
            .lock()
            .iter()
            .filter_map(|(key, value)| {
                Subscription::id_of(key)?;
                Some(Subscription::decode(value)?.local)
            })
            .collect()
    }

    /// Take a controller's ports off the desk, because the controller is going.
    pub(crate) fn retire_controller_ports(&self, controller: ControllerId) {
        let held = self
            .config()
            .lock()
            .get(&Controller::key(controller))
            .and_then(Controller::decode);

        let Some(held) = held else {
            return;
        };

        for port in held.ports() {
            self.retire_port(port);
        }
    }

    /// Write a controller row that came from a client, keeping the ports this
    /// desk drew for it.
    pub(crate) fn set_controller_config(&self, id: ControllerId, value: api::Value) {
        let key = Controller::key(id);

        let held = self.config().lock().get(&key).and_then(Controller::decode);

        let Some((mut incoming, held)) = Controller::decode(&value).zip(held) else {
            // Nothing stored yet, or a row this build cannot read: there are no
            // ports to keep, so it goes down as it arrived.
            self.set_config(key, value);
            return;
        };

        incoming.control = held.control;
        incoming.mouth = held.mouth;

        if let Some(payload) = incoming.encode() {
            self.set_config(key, payload);
        }
    }

    /// Whether this is a MIDI port of the desk, facing the way it should.
    fn has_midi_port(&self, port: Option<PortId>, direction: Direction) -> bool {
        let Some(port) = port else {
            return false;
        };

        self.ports()
            .lock()
            .get(&port)
            .is_some_and(|port| port.direction == direction && port.signal.is_midi())
    }

    /// Every control port on this desk: what a controller is heard on, and what a
    /// message is attributed by.
    pub(crate) fn control_ports(&self) -> Vec<PortId> {
        let mut ports = self.owned_ports(Direction::Input);

        // **And every port a watch names**, which is the other thing that opens
        // an ear. A control port already has one and must not get a second; see
        // `on_midi_message` for the other half of that rule.
        ports.extend(self.watched_ports());
        ports.sort();
        ports.dedup();
        ports
    }

    /// Every port the traffic window has been asked to listen to.
    pub(crate) fn watched_ports(&self) -> Vec<PortId> {
        self.config()
            .lock()
            .iter()
            .filter_map(|(key, value)| {
                let port = api::MidiWatch::port_of(key)?;
                api::MidiWatch::decode(value).map(|_| port)
            })
            .collect()
    }

    /// Whether the traffic window is listening to this port.
    pub(crate) fn is_watched(&self, port: PortId) -> bool {
        self.config()
            .lock()
            .get(&api::MidiWatch::key(port))
            .and_then(api::MidiWatch::decode)
            .is_some()
    }

    /// And every feedback port: what a motorised controller is told on.
    #[cfg(test)]
    pub(crate) fn feedback_ports(&self) -> Vec<PortId> {
        self.owned_ports(Direction::Output)
    }

    /// Every port some controller owns, on one side of the desk.
    fn owned_ports(&self, direction: Direction) -> Vec<PortId> {
        let mut ports = self
            .controllers()
            .into_iter()
            .filter_map(|(_, held)| held.side(direction))
            .collect::<Vec<_>>();

        ports.sort();
        ports.dedup();

        let held = self.ports().lock();
        ports.retain(|id| held.contains_key(id));
        ports
    }

    /// Which controller reads what arrives on one port, and how it reads it.
    pub(crate) fn controllers_of(&self, port: PortId) -> Vec<(ControllerId, MidiProtocol)> {
        self.controllers()
            .into_iter()
            .filter_map(|(id, held)| Some((id, held.protocol_of(port)?)))
            .collect()
    }

    /// The feedback port one controller is told on, where it has one.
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

        // **The port still has to be on the desk**, which is the same check
        // `owned_ports` makes and for the same reason: a controller naming a
        // port that has been removed has nothing to speak on, and a message
        // told to one is a message told to nothing. The reconcile pass gives it
        // another; until it does, this is silence rather than a lie.
        held.side(Direction::Output)
            .filter(|port| self.ports().lock().contains_key(port))
            .map(|port| (port, held.protocol))
            .into_iter()
            .collect()
    }

    /// Every controller a machine on the far end of a link may listen to.
    pub(crate) fn advertised_controllers(&self) -> Vec<ControllerId> {
        self.controllers()
            .into_iter()
            .filter(|(_, held)| held.advertise)
            .map(|(id, _)| id)
            .collect()
    }

    /// Every device this desk has subscribed to on one other machine.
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
    pub(crate) fn driver_of(&self, controller: ControllerId) -> Option<MachineId> {
        self.inner_driving().lock().get(&controller).copied()
    }

    /// Settle what one machine is asking to drive.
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
fn learnable(protocol: MidiProtocol, data: &[u8]) -> Option<Trigger> {
    // Decoded rather than matched where the connection says MCU: the assignment is
    // part of the protocol, so what is stored is the control's name and not the
    // bytes that spell it. A message the vocabulary lacks is not learnable here,
    // and writing the raw form would make an MCU controller half raw.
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
            raw: false,
        }),
        0x90 => Some(Trigger {
            channel,
            controller: *a,
            note: true,
            mcu: None,
            raw: false,
        }),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use api::{Controller, ControllerId, Direction, MidiProtocol, PortId, Signal};

    use crate::shared::SharedState;

    /// Stand up a controller the way a desk actually holds one: a controller with a
    /// port to be heard on and a port to be told on, both its own.
    /// **Shut the learn window now**, whatever the clock says.
    ///
    /// Learning collects for a moment before it decides, so a test that sends a
    /// message and looks for a mapping has to say that the moment is over. The
    /// alternative is every learn test sleeping a real quarter of a second.
    pub(crate) fn settle_learn(state: &SharedState<'_>) {
        state.close_midi_learn_window(std::time::Instant::now() + super::LEARN_WINDOW);
    }

    pub(crate) fn controller(
        state: &SharedState<'_>,
        protocol: MidiProtocol,
    ) -> (ControllerId, PortId, PortId) {
        let ear = state.add_port(Direction::Input, api::Kind::Mono, Signal::Midi);
        let mouth = state.add_port(Direction::Output, api::Kind::Mono, Signal::Midi);
        let id = own(state, protocol, Some(ear), Some(mouth));
        (id, ear, mouth)
    }

    /// A controller with nothing to tell it on: one that is listened to and has no
    /// motors, which is most of them.
    pub(crate) fn deaf_controller(
        state: &SharedState<'_>,
        protocol: MidiProtocol,
    ) -> (ControllerId, PortId) {
        let ear = state.add_port(Direction::Input, api::Kind::Mono, Signal::Midi);
        let id = own(state, protocol, Some(ear), None);
        (id, ear)
    }

    /// Make a controller owning these ports, and answer what it is called.
    pub(crate) fn own(
        state: &SharedState<'_>,
        protocol: MidiProtocol,
        control: Option<PortId>,
        mouth: Option<PortId>,
    ) -> ControllerId {
        let id = ControllerId::random();

        let held = Controller {
            protocol,
            feedback: mouth.is_some(),
            control,
            mouth,
            ..Controller::default()
        };

        if let Some(payload) = held.encode() {
            state.set_config(Controller::key(id), payload);
        }

        id
    }

    /// Say that a controller may be listened to from another machine.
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

    use super::testing::{controller, deaf_controller, share};
    use super::*;

    /// **Learning answers to a gesture and to nothing else.**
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
                raw: false,
            })
        );

        assert_eq!(
            learnable(raw, &[0x90, 36, 100]),
            Some(Trigger {
                channel: 0,
                controller: 36,
                note: true,
                mcu: None,
                raw: false,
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

        // **A key that is on no strip is learned as itself**, which is what the
        // vocabulary being the protocol's whole table buys: the transport row
        // used to be learnable on a raw connection and unlearnable on the one
        // that actually knows what it is.
        assert_eq!(
            learnable(MidiProtocol::Mcu, &[0x90, 0x5e, 0x7f]),
            Some(Trigger {
                mcu: Some(McuControl {
                    kind: api::McuKind::Play,
                    strip: 0,
                }),
                ..Trigger::default()
            })
        );

        // A note the MCU vocabulary has no word for, which a raw connection
        // would have learned happily. `0x71` is the SMPTE lamp: a surface is
        // told it and never sends it, so there is nothing there to bind.
        assert!(learnable(MidiProtocol::Raw, &[0x90, 0x71, 0x7f]).is_some());
        assert_eq!(learnable(MidiProtocol::Mcu, &[0x90, 0x71, 0x7f]), None);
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
        let device = deaf_controller(&state, api::MidiProtocol::Raw).0;

        state.arm_midi_learn(control);
        assert_eq!(state.midi_learning(), Some(control));

        // A clock tick is not a gesture, so it neither binds nor disarms.
        state.on_controller_message(device, MidiProtocol::Raw, &[0xf8]);
        assert_eq!(
            state.midi_learning(),
            Some(control),
            "a clock tick bound it"
        );
        assert!(state.midi_mappings().is_empty());

        // A knob is -- once the window it opened has shut.
        state.on_controller_message(device, MidiProtocol::Raw, &[0xb2, 7, 64]);
        testing::settle_learn(&state);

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

    /// **Two controllers moved at once is a question, not a coin toss.**
    ///
    /// Learning used to bind the first message that arrived and disarm, so a
    /// hand on each of two controllers was decided by which one the wire
    /// delivered first -- and the one you meant lost about half the time, with
    /// nothing on screen to say a choice had been made.
    ///
    /// Everything inside the window is collected instead. One candidate is what
    /// somebody meant and binds without asking; two is held for the browser to
    /// ask about, and the desk binds nothing until it is answered.
    #[test]
    fn two_controllers_moved_at_once_are_asked_about() {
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

        let one = deaf_controller(&state, MidiProtocol::Raw).0;
        let two = deaf_controller(&state, MidiProtocol::Raw).0;

        state.arm_midi_learn(control);

        // A hand on each, inside the window.
        state.on_controller_message(one, MidiProtocol::Raw, &[0xb0, 7, 64]);
        state.on_controller_message(two, MidiProtocol::Raw, &[0xb1, 11, 64]);

        // **A swept knob is one candidate, not fifty.** The same trigger
        // arriving again is the same thing to bind.
        for value in [65, 66, 67] {
            state.on_controller_message(one, MidiProtocol::Raw, &[0xb0, 7, value]);
        }

        testing::settle_learn(&state);

        // Nothing bound: it is a question.
        assert!(
            state.midi_mappings().is_empty(),
            "one of the two was bound without being chosen"
        );

        let (candidates, arming) =
            state.midi_learn_candidates(std::time::Instant::now() + super::LEARN_WINDOW);

        assert_eq!(candidates.len(), 2, "the sweep was counted more than once");
        assert!(state.midi_learning().is_some(), "it stopped waiting");

        // Answered, and the one chosen is the one bound.
        state.pick_midi_learn(arming, candidates.last().cloned());

        let mappings = state.midi_mappings();
        assert_eq!(mappings.len(), 1, "the pick bound nothing");
        assert_eq!(mappings[0].1.controller, two, "it bound the wrong one");
        assert_eq!(state.midi_learning(), None, "it is still waiting");
    }

    /// **A pick naming an arming the desk has moved past does nothing.**
    ///
    /// Requests are handled a task each in no order anyone promised, so a pick
    /// can arrive after the question it answers has lapsed and another has been
    /// asked. Binding it would move a control nobody was pointing at.
    #[test]
    fn a_pick_for_an_arming_that_has_passed_is_dropped() {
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

        let device = deaf_controller(&state, MidiProtocol::Raw).0;

        state.arm_midi_learn(control);
        state.on_controller_message(device, MidiProtocol::Raw, &[0xb0, 7, 64]);
        testing::settle_learn(&state);

        let (candidates, stale) =
            state.midi_learn_candidates(std::time::Instant::now() + super::LEARN_WINDOW);
        assert!(candidates.is_empty(), "one candidate is not a question");

        // A second arming, which is what the late pick below is racing.
        state.arm_midi_learn(control);

        state.pick_midi_learn(
            stale,
            Some(api::MidiLearnCandidate {
                controller: device,
                trigger: Trigger {
                    channel: 0,
                    controller: 7,
                    note: false,
                    mcu: None,
                    raw: false,
                },
            }),
        );

        assert!(
            state.midi_learning().is_some(),
            "a pick for an arming that had passed answered the one standing"
        );
    }

    /// **A fader moved on an MCU controller writes a mapping naming that fader,    /// **A fader moved on an MCU controller writes a mapping naming that fader,
    /// and moves the strip across its whole travel.**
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

        let device = deaf_controller(&state, MidiProtocol::Mcu).0;

        state.arm_midi_learn(control);

        // Strip 3's fader, all the way down: pitch bend on channel 3 with both
        // halves at zero.
        state.on_controller_message(device, MidiProtocol::Mcu, &[0xe3, 0x00, 0x00]);
        testing::settle_learn(&state);

        let mappings = state.midi_mappings();
        assert_eq!(mappings.len(), 1);

        let (_, mapping) = &mappings[0];

        assert_eq!(
            mapping.trigger.mcu(),
            Some(McuControl {
                kind: api::McuKind::Fader,
                strip: 3,
            }),
            "the mapping did not name the control it saw"
        );

        // The fader ships at unity and the message said the bottom, so it
        // follows -- `Takeover` lets a control that disagrees by the whole
        // travel through, which the raw path already asserts.
        state.on_controller_message(device, MidiProtocol::Mcu, &[0xe3, 0x00, 0x00]);
        assert_eq!(state.ports().lock()[&port].state.gain, 0.0);

        // **The top of the throw, said in fourteen bits.** Read as seven this
        // is `0x7f` out of `0x7f` at both ends of the travel, so the assertion
        // below passes either way; what tells them apart is the *middle*.
        //
        // The top of a fader is +10 dB. This asserted unity, which is where a
        // strip's gain used to stop however far the fader was pushed -- the
        // fault this test's own name says it is guarding against.
        state.on_controller_message(device, MidiProtocol::Mcu, &[0xe3, 0x7f, 0x7f]);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            api::fader::to_gain(api::fader::FADER_MAX, api::fader::FADER_STEPS),
            "an MCU fader at the top did not reach the top of the travel"
        );

        // Two messages differing only in the fine half, which is the one pair that
        // can tell the readings apart: a seven-bit reader takes the coarse byte as
        // the value, so to it these are the same message.
        state.on_controller_message(device, MidiProtocol::Mcu, &[0xe3, 0x00, 0x40]);
        let coarse = state.ports().lock()[&port].state.gain;

        state.on_controller_message(device, MidiProtocol::Mcu, &[0xe3, 0x7f, 0x40]);
        let fine = state.ports().lock()[&port].state.gain;

        assert!(
            fine > coarse,
            "the fine half of a fader moved nothing: {coarse} then {fine}, \
             so it is being read as seven bits"
        );
    }

    /// **A controller is made its ports, and gives up the one it stops asking
    /// for.**
    #[test]
    fn a_controller_is_made_the_ports_it_owns() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        // A controller as the browser writes one: a name and nothing else. The
        // ports are not its to draw.
        let id = ControllerId::new(0x33);

        let held = Controller {
            name: Some("Minilab".to_owned()),
            ..Controller::default()
        };

        state.set_config(Controller::key(id), held.encode().unwrap());

        assert!(
            state.control_ports().is_empty(),
            "a controller drew its own port, which is the server's to do"
        );

        state.reconcile_controller_ports();

        let ears = state.control_ports();
        assert_eq!(ears.len(), 1, "the controller was not made an ear");

        // **And it is an ear rather than a channel**, which is the whole claim:
        // a port a controller owns is a control port, and nothing else makes one.
        assert_eq!(state.controllers_of(ears[0]), [(id, MidiProtocol::Raw)]);

        // Nothing to be told on, because it has not asked.
        assert!(state.feedback_ports().is_empty());

        // Settled: a second pass over a desk that has everything it asked for
        // makes nothing, or every pass would be a new port and a broadcast to
        // every screen watching.
        state.reconcile_controller_ports();
        assert_eq!(state.control_ports(), ears);

        // Motors switched on, which is what makes it an output port too.
        let mut held = state
            .controllers()
            .into_iter()
            .find(|&(held, _)| held == id)
            .map(|(_, held)| held)
            .unwrap();

        held.feedback = true;
        state.set_config(Controller::key(id), held.encode().unwrap());
        state.reconcile_controller_ports();

        let mouths = state.feedback_ports();
        assert_eq!(
            mouths.len(),
            1,
            "the motors were switched on and nothing was made"
        );
        assert_eq!(state.control_ports(), ears, "its ear moved under it");

        // And switched off again: the port goes with them. There is no flag
        // anywhere else that could disagree about whether it has motors.
        let mut held = state
            .controllers()
            .into_iter()
            .find(|&(held, _)| held == id)
            .map(|(_, held)| held)
            .unwrap();

        held.feedback = false;
        state.set_config(Controller::key(id), held.encode().unwrap());
        state.reconcile_controller_ports();

        assert!(
            state.feedback_ports().is_empty(),
            "the port outlived the motors being switched off"
        );

        assert!(
            !state.ports().lock().contains_key(&mouths[0]),
            "the port left the controller but stayed on the desk"
        );
    }

    /// **A client cannot say what a controller's ports are.**
    #[test]
    fn a_stale_row_cannot_take_a_controllers_ports_away() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let id = ControllerId::new(0x55);
        state.set_controller_config(id, Controller::default().encode().unwrap());
        state.reconcile_controller_ports();

        let ears = state.control_ports();
        assert_eq!(ears.len(), 1);

        // The row a browser was holding before the desk answered: no ports, and
        // now asking for motors as well.
        let stale = Controller {
            feedback: true,
            ..Controller::default()
        };

        state.set_controller_config(id, stale.encode().unwrap());
        state.reconcile_controller_ports();

        assert_eq!(
            state.control_ports(),
            ears,
            "the ear it already had was thrown away and drawn again"
        );

        assert_eq!(
            state.feedback_ports().len(),
            1,
            "the motors were not given a port"
        );

        // Three would be the bug: the pair it was given, plus the pair the
        // stale row asked for.
        let ports = state.ports().lock().len();
        assert_eq!(
            ports, 2,
            "one controller with feedback left {ports} ports on the desk"
        );
    }

    /// **A controller's ports are named and coloured after it, and follow a
    /// rename.**
    #[test]
    fn a_controllers_ports_are_named_after_it() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let id = ControllerId::new(0x66);

        let held = Controller {
            name: Some("Minilab".to_owned()),
            feedback: true,
            color: api::Color::new(0x11, 0x22, 0x33, 0xff),
            text_color: api::Color::new(0x44, 0x55, 0x66, 0xff),
            ..Controller::default()
        };

        state.set_config(Controller::key(id), held.encode().unwrap());
        state.reconcile_controller_ports();

        let ports = state.control_ports();
        let ports = ports.into_iter().chain(state.feedback_ports());

        for port in ports.clone() {
            let ports = state.ports().lock();
            let port = ports.get(&port).unwrap();

            assert_eq!(
                port.name, "Minilab",
                "a controller's port kept a name of its own"
            );
            assert_eq!(port.style, held.style(), "and a colour of its own");
        }

        // **A rename reaches them**, which is what makes this a restatement
        // rather than a name written once when the port was drawn.
        let mut moved = state
            .controllers()
            .into_iter()
            .find(|&(held, _)| held == id)
            .map(|(_, held)| held)
            .unwrap();

        moved.name = Some("Launchkey".to_owned());
        state.set_config(Controller::key(id), moved.encode().unwrap());
        state.reconcile_controller_ports();

        for port in ports {
            let ports = state.ports().lock();
            assert_eq!(ports.get(&port).unwrap().name, "Launchkey");
        }

        // And a controller nobody named is drawn by its identifier, which is
        // what `Controller::label` answers everywhere else.
        let bare = ControllerId::new(0x67);
        state.set_config(
            Controller::key(bare),
            Controller::default().encode().unwrap(),
        );
        state.reconcile_controller_ports();

        let named = state
            .controllers()
            .into_iter()
            .find(|&(held, _)| held == bare)
            .and_then(|(_, held)| held.control)
            .unwrap();

        assert_eq!(
            state.ports().lock().get(&named).unwrap().name,
            bare.to_string()
        );
    }

    /// **A controller's port is not a client's to remove.**
    #[test]
    fn a_controllers_port_is_not_a_clients_to_remove() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let id = ControllerId::new(0x68);

        let held = Controller {
            feedback: true,
            ..Controller::default()
        };

        state.set_config(Controller::key(id), held.encode().unwrap());
        state.reconcile_controller_ports();

        let [ear] = state.control_ports()[..] else {
            panic!("the controller was not made an ear");
        };

        let [mouth] = state.feedback_ports()[..] else {
            panic!("the motors were not given a port");
        };

        state.remove_port(ear);
        state.remove_port(mouth);

        assert_eq!(
            state.control_ports(),
            [ear],
            "a press took a controller's ear"
        );
        assert_eq!(state.feedback_ports(), [mouth], "a press took its mouth");

        // An ordinary MIDI channel beside them is still a client's to remove:
        // what is refused is ownership, not the signal.
        let plain = state.add_port(Direction::Input, api::Kind::Mono, Signal::Midi);
        state.remove_port(plain);
        assert!(!state.ports().lock().contains_key(&plain));

        // And the desk's own removal still takes them, which is what
        // `retire_controller_ports` is.
        state.retire_controller_ports(id);
        assert!(state.control_ports().is_empty());
        assert!(state.feedback_ports().is_empty());
    }

    /// **A controller another machine is sharing has no ports of this desk.**
    #[test]
    fn a_subscribed_controller_gets_no_local_ports() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        // Local first, so this also covers the harder half: a controller can be
        // taken up after it has already been given ports.
        let id = ControllerId::new(0x69);
        state.set_config(Controller::key(id), Controller::default().encode().unwrap());
        state.reconcile_controller_ports();
        assert_eq!(state.control_ports().len(), 1);

        let machine = MachineId::new(7);

        let subscription = Subscription {
            local: id,
            driving: false,
        };

        state.set_config(
            Subscription::key(machine, ControllerId::new(0x99)),
            subscription.encode().unwrap(),
        );

        state.reconcile_controller_ports();

        assert!(
            state.control_ports().is_empty(),
            "a controller fed over a link was given a port of this desk"
        );

        assert!(
            state.ports().lock().is_empty(),
            "the port it had was left behind when it was taken up"
        );

        // Settled: the pass makes nothing on the next turn either, or every one
        // of them would be a port made and retired.
        state.reconcile_controller_ports();
        assert!(state.ports().lock().is_empty());
    }

    /// **A controller whose ear was removed underneath it is made another.**
    #[test]
    fn a_controller_that_lost_its_ear_is_made_another() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let id = ControllerId::new(0x44);
        state.set_config(Controller::key(id), Controller::default().encode().unwrap());
        state.reconcile_controller_ports();

        let [ear] = state.control_ports()[..] else {
            panic!("the controller was not made an ear");
        };

        state.retire_port(ear);
        assert!(state.control_ports().is_empty());

        state.reconcile_controller_ports();

        let [made] = state.control_ports()[..] else {
            panic!("the controller was left deaf");
        };

        assert_ne!(made, ear, "it was handed back the port that had gone");
    }

    /// **Exactly one machine drives a controller, and it is the one that asked
    /// first.** Two mixers with different mixes both feeding one motorised
    /// controller is the case that makes two subscribers worth having, and the
    /// faders visibly fight — so the second ask is not granted, and every
    /// subscriber is told the same answer rather than each believing it won.
    #[test]
    fn one_machine_drives_a_controller() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let (ear, _, _) = controller(&state, api::MidiProtocol::Raw);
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

    /// **A controller nobody shares cannot be driven**, whoever asks. The claim is
    /// what the sharing end hands out, so one that outlived the flag that made
    /// it possible would be a machine driving hardware its owner had stopped
    /// offering.
    #[test]
    fn a_controller_that_is_not_shared_cannot_be_driven() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        // It has motors — a feedback port answers for it — and it is not
        // shared.
        let (ear, _, _) = controller(&state, api::MidiProtocol::Raw);

        state.set_driving(MachineId::new(1), &[ear]);
        assert_eq!(state.driver_of(ear), None);
    }

    /// And neither can one with nothing to drive: a controller with no feedback
    /// port has nothing to be told, so a claim on it is a press that would do
    /// nothing.
    #[test]
    fn a_controller_with_no_feedback_port_cannot_be_driven() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let (ear, _) = deaf_controller(&state, api::MidiProtocol::Raw);
        share(&state, ear);

        state.set_driving(MachineId::new(1), &[ear]);
        assert_eq!(state.driver_of(ear), None);
    }

    /// **The message that made the mapping does not also act on it.**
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

        state.on_controller_message(
            deaf_controller(&state, api::MidiProtocol::Raw).0,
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
    #[test]
    fn a_learned_mapping_drives_its_control_from_the_first_message() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();
        // The control port the knob arrives on, which is what the mapping is
        // keyed by: a message is attributed by where it came in.
        let device = deaf_controller(&state, api::MidiProtocol::Raw).0;

        state.arm_midi_learn(ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        });

        // The message that made the mapping is not also the first thing it acts
        // on, so the fader is still where it shipped.
        state.on_controller_message(device, MidiProtocol::Raw, &[0xb0, 7, 100]);
        testing::settle_learn(&state);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            1.0,
            "learning moved it"
        );

        // The fader ships at unity and the knob is at the bottom: they disagree
        // by the whole travel, and the fader follows anyway rather than waiting
        // to be crossed.
        state.on_controller_message(device, MidiProtocol::Raw, &[0xb0, 7, 0]);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            0.0,
            "the fader did not follow the knob"
        );

        // And it goes on driving from wherever it is asked to -- all the way to
        // the top of the travel, which is +10 dB rather than unity.
        state.on_controller_message(device, MidiProtocol::Raw, &[0xb0, 7, 127]);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            api::fader::to_gain(api::fader::FADER_MAX, api::fader::FADER_STEPS),
            "a raw controller at full did not reach the top of the travel"
        );
    }
    /// **Only a control port is listened to**, which is the whole of what the
    /// flag is for: a MIDI input without it is a channel of the desk, and what
    /// a channel carries is the mix's business rather than something to bind
    /// controls to.
    #[test]
    fn only_a_control_port_is_something_to_listen_to() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let (_, control) = deaf_controller(&state, api::MidiProtocol::Raw);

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
    /// the two sides of a controller could have been confused: a controller names
    /// both, and which is which is the port's own direction.
    #[test]
    fn a_feedback_port_is_not_listened_to() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let (_, ear, mouth) = controller(&state, api::MidiProtocol::Raw);

        assert_eq!(state.control_ports(), vec![ear], "the ear is heard on");
        assert_eq!(state.feedback_ports(), vec![mouth], "the mouth is told on");
    }

    /// **Removing a control port stops the desk listening on it**, and that is
    /// the whole of what removal means now.
    #[test]
    fn removing_a_control_port_stops_the_listening() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        // Two controllers, each heard on a port of its own.
        let (_, going) = deaf_controller(&state, api::MidiProtocol::Raw);
        let (_, staying) = deaf_controller(&state, api::MidiProtocol::Raw);

        let mut ports = state.control_ports();
        ports.sort();

        let mut both = vec![going, staying];
        both.sort();

        assert_eq!(ports, both, "a joined port was not listened to");

        // **The desk's removal, because a controller's port has no other.** A
        // client's `remove_port` refuses one outright, so this is `retire_port`
        // the way `retire_controller_ports` reaches it; see
        // `a_controllers_port_is_not_a_clients_to_remove`.
        state.retire_port(going);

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

            // The controller the mapping will name, and the port it is heard on.
            let (device, ear) = deaf_controller(&state, api::MidiProtocol::Raw);

            // Learned rather than written: the mapping under test is the one a
            // person actually makes, and `write_mapping` is reached the way
            // `on_midi_message` reaches it.
            state.arm_midi_learn(control);
            state.on_midi_message(ear, &[0xb2, 7, 64]);
            testing::settle_learn(&state);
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
            "the mapping came back naming a different controller"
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
            "the mapping outlived the controller it names"
        );

        assert!(
            state.ports().lock().contains_key(&port),
            "the mapping outlived the port its control names"
        );

        Ok(())
    }
}
