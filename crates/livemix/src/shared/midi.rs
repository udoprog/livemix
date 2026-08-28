//! What the desk does when a controller sends something.
//!
//! Two things, and which one depends on whether anybody is learning:
//!
//! - **Armed**, the next message a controller sends is written down as a mapping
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
//! right-clicked, and a controller with a clock on it is never quiet for
//! long. So arming is a thing that lapses; see [`LEARN_TIMEOUT`].

use std::collections::HashSet;
use std::time::{Duration, Instant};

use api::{
    ConfigField, ControlAddress, Controller, ControllerId, Direction, MachineId, McuControl,
    MidiBindingId, MidiMapping, MidiMode, MidiProtocol, PortId, Signal, Subscription, Takeover,
    Trigger,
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
    /// Wait for the next message from any controller, and map it onto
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
    /// **What arrives on a port is read by every controller joined to it**, each
    /// in its own protocol — so this is the port half of the path and
    /// [`SharedState::on_controller_message`] is the controller half. A port joined
    /// to two controllers hands the message to both, which is the arrangement
    /// the protocol living on the connection is for.
    ///
    /// The monitor is written here rather than there, because this is the half
    /// that has the port in hand: a controller fed over a link has none, and what
    /// a line says it came in on is the whole of what answers *why is nothing
    /// arriving* on a controller heard on two.
    pub(crate) fn on_midi_message(&self, port: PortId, data: &[u8]) {
        for (controller, protocol) in self.controllers_of(port) {
            // **Written down once per controller that read it**, here where both
            // halves are in hand. A port joined to two controllers is two lines,
            // because two things read it and each read it its own way — and a
            // line written once against the port could not say which.
            //
            // Written down before it is acted on: a message that matched no
            // mapping — or that arrived while the desk was learning, and was
            // deliberately not applied — is exactly the one somebody has the
            // window open to find. See `super::monitor`.
            self.note_midi(controller, port, data);
            self.on_controller_message(controller, protocol, data);
        }
    }

    /// One raw MIDI 1.0 message, and the controller that read it.
    ///
    /// **The entry point a message reaches whether it came off a port or off a
    /// link.** A controller shared from another machine has no local port at all,
    /// so a path that could only be entered with one had nowhere to put it;
    /// what everything below names is the controller.
    ///
    /// On a busy desk this is a great many messages that no mapping wants, so
    /// the cheap questions are asked first: is anything learning, and does any
    /// mapping listen for this.
    /// `protocol` is how *this* controller reads the port, which is what makes an
    /// MCU fader a fader rather than a pitch bend on channel 3. A port joined
    /// to two controllers reaches this twice and may be read differently each
    /// time, which is the whole reason the protocol sits on the connection.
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
            // a control with a position, which is what most of a controller is —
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

    /// How one controller reads what reaches it.
    ///
    /// A controller that is not there at all reads raw, which is what every
    /// controller is until somebody says otherwise.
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
    ///
    /// **A controller *is* an input port, and an output one too when it asks for
    /// feedback**, so the ports are the desk's to arrange rather than something
    /// somebody makes and joins by hand. What a person does is name a controller
    /// and say whether it has motors; what follows from that is this.
    ///
    /// **Here rather than in the browser, because a port's identifier is the
    /// server's to draw.** A browser cannot make a port and name it in the same
    /// breath: it would have to write the row, wait for the port to come back,
    /// and write the row again — and between those two writes there is a
    /// controller pointing at nothing that every other screen can see.
    ///
    /// Restated rather than driven by an event, for the reason
    /// `Bridge::reconcile_ears` is: it is a comparison of two short lists, the
    /// things that move it are not all one kind of event, and a flag that missed
    /// one would be a controller that is deaf until somebody touches a setting.
    ///
    /// **It only ever makes.** A controller that has gone takes its ports with it
    /// at the moment it goes, because that is the only moment anything knows
    /// which ports were its: ownership is written on the controller, so a sweep
    /// afterwards would be looking for a fact that left with the row.
    ///
    /// **And it names them, which is the whole of what "a controller *is* a
    /// port" means to everything that draws one.** The identifiers were the
    /// desk's from the start and the name was nobody's, so a controller stood on
    /// the matrix and in a settings dialog as "Input 3" in a colour it had never
    /// been given. Restated here rather than substituted where it is drawn: the
    /// patchbay already looks its column's owner up, and asking every other
    /// reader of `port.name` to learn the word "controller" is the same decision
    /// made again once per window and once more for the CLI.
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
    ///
    /// [`SharedState::restate_port_config`] is a no-op where nothing moved, so a
    /// pass over a settled desk writes nothing here either -- which is what lets
    /// this sit in a restatement rather than hanging off a rename event. It is
    /// the *restating* half for the reason the row itself is: the browser that
    /// renamed the controller must not be the one place the name does not land.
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
    ///
    /// **Off the controllers alone, so it can be asked before the ports are
    /// locked.** [`SharedState::owned_ports`] answers about one side and checks
    /// the port is really there, which costs it the ports lock; a caller that is
    /// about to take that lock itself needs the question answered first.
    pub(crate) fn controller_ports(&self) -> HashSet<PortId> {
        self.controllers()
            .into_iter()
            .flat_map(|(_, held)| held.ports().collect::<Vec<_>>())
            .collect()
    }

    /// Every controller of this desk that stands for one another machine is
    /// sharing.
    ///
    /// Read off the subscriptions rather than off a flag on the controller, for
    /// the reason the browser's `controllers::is_subscribed` gives: a controller
    /// is remote *because* a subscription points at it, and a second place
    /// saying so could only disagree with the first. Folded across every machine
    /// where [`SharedState::subscriptions`] answers about one, since what this
    /// asks is whether anybody at all feeds it.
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
    ///
    /// **The last moment anything knows which ports were its.** Ownership is
    /// written on the row, so a sweep afterwards would be looking for a fact
    /// that left with it — and a port left behind is one nobody made, nobody
    /// names and nothing can reach.
    ///
    /// Here rather than in the browser for the reason
    /// [`SharedState::set_controller_config`] gives: the row a client is
    /// holding is whatever it had when the press was made, and the ports on it
    /// are the desk's answer, which may not have arrived yet.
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
    ///
    /// **A client must not be able to say what a controller's ports are**, and
    /// it does not have to be malicious to try: it writes the row it is holding,
    /// and the row it is holding is whatever it had when the press was made. Two
    /// presses in quick succession — make it, then switch its motors on — and
    /// the second carries a copy from before the desk had answered the first.
    ///
    /// Taken literally that row says *I have no ports*, so the pass below makes
    /// another pair and the first pair is left on the desk owned by nobody. That
    /// is exactly what happened: three ports for one controller with feedback.
    ///
    /// So the identifiers are the desk's on the way in as well as on the way
    /// out. Everything else on the row is the client's to set.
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
    ///
    /// A controller holding the identifier of a port that has gone is a controller
    /// with no ear, and the pass above makes it another — so this is the
    /// question that makes "missing" and "removed underneath it" the same case.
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
    ///
    /// **A port is one because a controller owns it.** There is no flag and no
    /// list of joins to read: a controller *is* an input port, and a port no
    /// controller owns is an ordinary MIDI channel.
    pub(crate) fn control_ports(&self) -> Vec<PortId> {
        self.owned_ports(Direction::Input)
    }

    /// And every feedback port: what a motorised controller is told on.
    ///
    /// **Only the tests ask on this side.** What the server does with a feedback
    /// port it reaches through the controller that owns it
    /// ([`SharedState::controller_mouths`]), because a message is encoded in
    /// that controller's protocol; a flat list of ports has nowhere to carry
    /// that. The browser asks the same question of its own model, for the
    /// Outputs page.
    #[cfg(test)]
    pub(crate) fn feedback_ports(&self) -> Vec<PortId> {
        self.owned_ports(Direction::Output)
    }

    /// Every port some controller owns, on one side of the desk.
    ///
    /// **The side is the controller's own now**, where it used to be the port's
    /// direction looked up against the desk: a controller named ports somebody
    /// else had made, and owns its two now, so there is no second answer to
    /// disagree with the first.
    ///
    /// **The port still has to be there, and that check is not a leftover.**
    /// What this feeds is `Bridge::reconcile_ears`, which is what the cycle
    /// copies: a controller holding the identifier of a port that has been removed
    /// would go on being listened to on it until the next reconcile pass hands
    /// it another. Removed and not-yet-made are the same absence here, and the
    /// pass that fixes it is the one that reads this.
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
    ///
    /// **At most one**, since a controller owns its ports: a list, because the
    /// callers walk it and because a port nobody owns is an ordinary MIDI
    /// channel that this answers about with nothing.
    pub(crate) fn controllers_of(&self, port: PortId) -> Vec<(ControllerId, MidiProtocol)> {
        self.controllers()
            .into_iter()
            .filter_map(|(id, held)| Some((id, held.protocol_of(port)?)))
            .collect()
    }

    /// The feedback port one controller is told on, where it has one.
    ///
    /// **Said outright rather than inferred.** This used to pair an ear to a
    /// mouth when their rules happened to match, which was an inference where
    /// ownership is a statement.
    ///
    /// **The protocol comes with the port**, because it is what decides how a
    /// message is *encoded* on the way out: a controller told in MCU is moved by
    /// fourteen bits of pitch bend, and the same controller told rawly is moved by
    /// a controller message. A bare port would leave that to be looked up
    /// again, once per message, from the row this already has open.
    ///
    /// A list of at most one, because the callers walk it and because a controller
    /// that asked for no feedback has nothing here.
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
    ///
    /// **A controller, not a port**: one heard on two ports is shared once, and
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
    /// downstream names a controller by; see [`Subscription::local`]. What decides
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
    /// **First come, and it is held rather than granted forever**: a controller
    /// somebody else already drives is not taken, and every one this machine
    /// held and no longer asks for is let go — so a subscriber that stops asking
    /// releases it without anybody pressing anything, and so does one whose link
    /// went away (`peer::sharing::Sharing::gone` asks for nothing).
    ///
    /// Only a controller this desk actually shares **and has a feedback port for**
    /// can be claimed. The first stops a claim outliving the flag that made it
    /// possible; the second is what used to be a device's `feedback` flag and
    /// is a better answer than a flag — driving a controller means writing to its
    /// feedback port, so one without any is a controller there is nothing to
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
/// **Not everything a controller sends is a gesture.** A clock tick, an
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
    // for, and writing the raw form instead would quietly make an MCU controller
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
    use api::{Controller, ControllerId, Direction, MidiProtocol, PortId, Signal};

    use crate::shared::SharedState;

    /// Stand up a controller the way a desk actually holds one: a controller with a
    /// port to be heard on and a port to be told on, both its own.
    ///
    /// **Owning them is what makes it a controller.** There is no flag on either
    /// port and no list of joins: a controller *is* an input port, and an output
    /// one too when it asks for feedback.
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
    ///
    /// **The ports are given rather than made**, because the reconcile pass is
    /// what makes them on a running desk and a test standing one up by hand is
    /// standing in for that pass. A test that wants a controller heard on a port
    /// the desk does not have hands one it invented, which is what makes the
    /// "sending into a desk that has no such port" case reachable at all.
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

    use super::testing::{deaf_controller, share, controller};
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
    /// instead.** Falling back would make an MCU controller half raw at whichever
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

        // A knob is.
        state.on_controller_message(device, MidiProtocol::Raw, &[0xb2, 7, 64]);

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

    /// **A fader moved on an MCU controller writes a mapping naming that fader,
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

        let device = deaf_controller(&state, MidiProtocol::Mcu).0;

        state.arm_midi_learn(control);

        // Strip 3's fader, all the way down: pitch bend on channel 3 with both
        // halves at zero.
        state.on_controller_message(device, MidiProtocol::Mcu, &[0xe3, 0x00, 0x00]);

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
        state.on_controller_message(device, MidiProtocol::Mcu, &[0xe3, 0x00, 0x00]);
        assert_eq!(state.ports().lock()[&port].state.gain, 0.0);

        // **The top of the throw, said in fourteen bits.** Read as seven this
        // is `0x7f` out of `0x7f` at both ends of the travel, so the assertion
        // below passes either way; what tells them apart is the *middle*.
        state.on_controller_message(device, MidiProtocol::Mcu, &[0xe3, 0x7f, 0x7f]);
        assert_eq!(state.ports().lock()[&port].state.gain, 1.0);

        // **Two messages that differ only in the fine half**, which is the one
        // pair that can tell the readings apart. A seven-bit reader takes the
        // coarse byte and calls it the value, so to it these are the same
        // message and the fader does not move at all; gross position cannot
        // separate them, because the coarse half *is* the position to within
        // one step of 128.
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
    ///
    /// The whole of what "a controller owns its ports" means on a running desk:
    /// somebody names a controller and says whether it has motors, and the ports
    /// follow. Nobody makes one and joins it by hand, so there is no state in
    /// which a controller points at a port that is somebody else's.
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
        assert_eq!(mouths.len(), 1, "the motors were switched on and nothing was made");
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
    ///
    /// It does not have to be trying: it writes the row it is holding, and two
    /// presses in quick succession — make it, then switch its motors on — means
    /// the second carries a copy from before the desk answered the first. Taken
    /// literally that row says *I have no ports*, so the reconcile pass makes
    /// another pair and the first pair is left on the desk owned by nobody.
    ///
    /// Which is what happened, on a browser, and cost three ports for one
    /// controller with feedback.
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

        assert_eq!(state.feedback_ports().len(), 1, "the motors were not given a port");

        // Three would be the bug: the pair it was given, plus the pair the
        // stale row asked for.
        let ports = state.ports().lock().len();
        assert_eq!(ports, 2, "one controller with feedback left {ports} ports on the desk");
    }

    /// **A controller's ports are named and coloured after it, and follow a
    /// rename.**
    ///
    /// The identifiers were always the desk's; the *name* was nobody's, so a
    /// controller stood on the matrix and in a settings dialog as "Input 1" in a
    /// colour it had never been given. Said on the port rather than substituted
    /// where it is drawn, so one answer reaches every window and the CLI.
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

            assert_eq!(port.name, "Minilab", "a controller's port kept a name of its own");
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
        state.set_config(Controller::key(bare), Controller::default().encode().unwrap());
        state.reconcile_controller_ports();

        let named = state
            .controllers()
            .into_iter()
            .find(|&(held, _)| held == bare)
            .and_then(|(_, held)| held.control)
            .unwrap();

        assert_eq!(state.ports().lock().get(&named).unwrap().name, bare.to_string());
    }

    /// **A controller's port is not a client's to remove.**
    ///
    /// It was never made by hand and nothing names it but the controller, so a
    /// removal is not a port going away: the next reconcile pass draws another
    /// under a fresh identifier, and what the press did was renumber something
    /// invisible. The desk's own removal has to go on working, since that is how
    /// a controller takes its ports with it.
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

        assert_eq!(state.control_ports(), [ear], "a press took a controller's ear");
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
    ///
    /// What feeds it arrives over the link, so a port made for it here is one
    /// nothing writes to and nothing reads — and it turned up in the mixer as a
    /// channel of the desk. Its own docs said it had none; the pass had never
    /// been told.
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
    ///
    /// A port can go without the controller going — a database from a build that
    /// numbered them differently, or a removal that reached the ports table and
    /// not the row. What must not happen is a controller sitting deaf for ever
    /// holding the identifier of something that is not there, so "missing" and
    /// "removed underneath it" are deliberately the same case.
    ///
    /// **Retired rather than removed**, because `remove_port` is the *client's*
    /// press and refuses a controller's port outright; what this stands for is
    /// the desk losing one, which is the other call. See
    /// `a_controllers_port_is_not_a_clients_to_remove`.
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
    ///
    /// **Which is the flag that went.** A device row said whether it had motors
    /// and somebody had to set it; a controller has them when somebody made the
    /// port that reaches them, which is the same answer arrived at by making
    /// the thing rather than by describing it.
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

        // And it goes on driving from wherever it is asked to.
        state.on_controller_message(device, MidiProtocol::Raw, &[0xb0, 7, 127]);
        assert_eq!(state.ports().lock()[&port].state.gain, 1.0);
    }
    /// **Only a control port is listened to**, which is the whole of what the
    /// flag is for: a MIDI input without it is a channel of the desk, and what
    /// a channel carries is the mix's business rather than something to bind
    /// controls to.
    ///
    /// This replaces a test about the Controller *role*, and the replacement is
    /// the item: a role said what a device was for on a row beside the desk,
    /// where the flag says what a port on the desk *is*.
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
    /// nothing is a controller that is not there this second, which is a fact
    /// about the graph rather than a choice, and it goes on being listened to
    /// so that a controller coming back down the same cable needs no setting up.
    /// That distinction survived the change and this asserts it rather than
    /// trusting it.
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

            // The controller the mapping will name, and the port it is heard on.
            let (device, ear) = deaf_controller(&state, api::MidiProtocol::Raw);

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
