//! What the desk does when a controller sends something.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use api::{
    ConfigField, ControlAddress, Controller, ControllerId, Direction, MachineId, McuControl,
    MidiBindingId, MidiMapping, MidiMode, MidiProtocol, PortId, Subscription, Takeover, Trigger,
};

use super::{ClientEvent, SharedState};

/// How long an arming lasts before it lapses.
pub(crate) const LEARN_TIMEOUT: Duration = Duration::from_millis(api::MIDI_LEARN_TIMEOUT_MS);

/// What livemix is waiting to hear, and until when.
#[derive(Debug, Clone)]
pub(crate) struct Learning {
    pub(crate) control: ControlAddress,
    pub(crate) until: Instant,
    pub(crate) binding: Option<MidiBindingId>,
}

impl SharedState<'_> {
    /// Wait for the next message from any controller, and map it onto
    /// `control`.
    pub(crate) fn arm_midi_learn(&self, control: ControlAddress, binding: Option<MidiBindingId>) {
        let mut learning = self.inner_midi_learn().lock();

        *learning = Some(Learning {
            control,
            until: Instant::now() + LEARN_TIMEOUT,
            binding,
        });

        drop(learning);
        self.notify(super::ClientEvent::MidiLearnChanged);
    }

    /// Stop waiting.
    pub(crate) fn disarm_midi_learn(&self) {
        if self.inner_midi_learn().lock().take().is_some() {
            self.notify(super::ClientEvent::MidiLearnChanged);
        }
    }

    /// What is being learned, if anything and if it has not lapsed.
    pub(crate) fn midi_learning(&self) -> Option<ControlAddress> {
        self.midi_learning_target().map(|(control, _)| control)
    }

    /// What is being learned, and which mapping it is being written into.
    fn midi_learning_target(&self) -> Option<(ControlAddress, Option<MidiBindingId>)> {
        let mut learning = self.inner_midi_learn().lock();

        let current = learning.as_ref()?;

        if Instant::now() >= current.until {
            *learning = None;
            return None;
        }

        Some((current.control, current.binding))
    }

    /// One raw MIDI 1.0 message, and the port it arrived on.
    pub(crate) fn on_midi_message(&self, port: PortId, data: &[u8]) {
        let mut read = false;

        for (controller, protocol) in self.controllers_of(port) {
            self.note_midi(api::MidiSubject::Controller { id: controller }, port, data);
            self.on_controller_message(controller, protocol, data);

            read = true;
        }

        if !read && self.is_watched(api::MidiWatchTarget::Port { id: port }) {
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
        self.heard(controller, data);

        if let Some((control, binding)) = self.midi_learning_target() {
            if let Some(trigger) = learnable(protocol, data) {
                self.write_mapping(binding, controller, control, trigger);
                self.disarm_midi_learn();
            }

            return;
        }

        self.apply_midi_message(controller, data);
    }

    /// Move every control listening for this message.
    fn apply_midi_message(&self, controller: ControllerId, data: &[u8]) {
        for (id, mapping) in self.midi_mappings() {
            if mapping.controller != controller {
                continue;
            }

            if !mapping.enabled {
                continue;
            }

            let Some(value) = mapping.trigger.matches(data) else {
                continue;
            };

            let Some((current, span)) = self.control_position(mapping.control) else {
                continue;
            };

            let span = mapping.span_within(span);

            let grip = self
                .inner_midi_grips()
                .lock()
                .get(&id)
                .copied()
                .unwrap_or_default();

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

            self.inner_midi_grips().lock().insert(id, outcome.grip);

            if let Some(position) = outcome.position {
                self.apply_control(mapping.control, position);
            }
        }
    }

    /// Write down a mapping, and tell everybody.
    fn write_mapping(
        &self,
        binding: Option<MidiBindingId>,
        controller: ControllerId,
        control: ControlAddress,
        trigger: Trigger,
    ) {
        let held = binding.and_then(|id| {
            self.config()
                .lock()
                .get(&MidiMapping::key(id))
                .and_then(MidiMapping::decode)
        });

        let mapping = match held {
            Some(held) => MidiMapping {
                controller,
                trigger,
                ..held
            },
            None => MidiMapping {
                controller,
                control,
                trigger,
                mode: if trigger.note {
                    MidiMode::Toggle
                } else {
                    MidiMode::Absolute
                },
                takeover: Takeover::default(),
                range: None,
                enabled: true,
            },
        };

        if let Some(payload) = mapping.encode() {
            self.set_config(
                MidiMapping::key(binding.unwrap_or_else(MidiBindingId::random)),
                payload,
            );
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

    /// Supply missing controller ports and retire only automatically managed
    /// joins. Explicit port rows take precedence over subscription and feedback.
    pub(crate) fn reconcile_controller_ports(&self) {
        self.name_unnamed_controllers();

        let subscribed = self.subscribed_controllers();

        for (id, held) in self.controllers() {
            let ears = self.ports_of(id, Direction::Input);
            let mouths = self.ports_of(id, Direction::Output);

            if subscribed.contains(&id) {
                for port in ears.into_iter().chain(mouths) {
                    self.retire_managed_controller_port(port);
                }

                continue;
            }

            if ears.is_empty() {
                self.add_managed_controller_port(Direction::Input, id);
            }

            match held.feedback {
                true if mouths.is_empty() => {
                    self.add_managed_controller_port(Direction::Output, id);
                }
                false => {
                    for mouth in mouths {
                        self.retire_managed_controller_port(mouth);
                    }
                }
                _ => {}
            }

            self.name_controller_ports(id, &held);
        }
    }

    /// Give every controller without a name the one a new controller takes, in
    /// the user's order, so none is ever shown by its identifier.
    fn name_unnamed_controllers(&self) {
        let mut held = self.controllers();

        if held.iter().all(|(_, held)| held.name.is_some()) {
            return;
        }

        held.sort_by_key(|&(id, ref held)| (held.order, id));

        let mut taken = held
            .iter()
            .filter_map(|(_, held)| held.name.clone())
            .collect::<Vec<_>>();

        for (id, mut held) in held {
            if held.name.is_some() {
                continue;
            }

            let name = Controller::next_name(taken.iter().map(String::as_str));
            taken.push(name.clone());
            held.name = Some(name);

            if let Some(payload) = held.encode() {
                self.as_desk().set_config(Controller::key(id), payload);
            }
        }
    }

    fn add_managed_controller_port(&self, direction: Direction, controller: ControllerId) {
        let id = self.add_port(direction, api::Kind::None, true);
        {
            let mut ports = self.ports().lock();
            let Some(port) = ports.get_mut(&id) else {
                return;
            };
            port.controllers.push(controller);
            port.controller_managed = true;
        }
        for field in [ConfigField::Controller, ConfigField::ControllerManaged] {
            self.as_desk()
                .notify(ClientEvent::PortConfigChanged(id, field.key()));
        }
    }

    /// Say that this port is one of a controller's, which is the whole of what
    /// makes it one.
    #[cfg(test)]
    pub(crate) fn join_port_to(&self, port: PortId, controller: ControllerId) {
        let mut controllers = self
            .ports()
            .lock()
            .get(&port)
            .map(|port| port.controllers.clone())
            .unwrap_or_default();

        if controllers.contains(&controller) {
            return;
        }

        controllers.push(controller);
        controllers.sort();

        let ids = controllers
            .iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>();

        let Some(value) = api::value_of(&ids) else {
            return;
        };

        self.restate_port_config(port, ConfigField::Controller.key(), value);
    }

    /// The ports one controller is reached through on one side of the desk.
    pub(crate) fn ports_of(&self, controller: ControllerId, direction: Direction) -> Vec<PortId> {
        let mut ports = self
            .ports()
            .lock()
            .values()
            .filter(|port| port.direction == direction && port.controllers.contains(&controller))
            .map(|port| port.id)
            .collect::<Vec<_>>();

        ports.sort();
        ports
    }

    /// Say on a controller's ports what the controller is called and what colour
    /// it is drawn in. A side is named after what it carries, and that name is
    /// what the graph publishes the port under.
    fn name_controller_ports(&self, id: ControllerId, held: &Controller) {
        let label = held.label(id);
        let style = held.style();

        let sides = [
            (Direction::Input, format!("{label} Control")),
            (Direction::Output, format!("{label} Feedback")),
        ];

        for (direction, name) in sides {
            let name = api::Value::from(name);

            for port in self.ports_of(id, direction) {
                if !self
                    .ports()
                    .lock()
                    .get(&port)
                    .is_some_and(|port| port.controller_managed)
                {
                    continue;
                }
                self.restate_port_config(port, ConfigField::Name.key(), name.clone());

                for field in [ConfigField::Color, ConfigField::TextColor] {
                    let Some(value) = style.config(field) else {
                        continue;
                    };

                    self.restate_port_config(port, field.key(), api::Value::from(value));
                }
            }
        }
    }

    /// Every port some controller is read through, whichever side it is on.
    pub(crate) fn controller_ports(&self) -> HashSet<PortId> {
        self.ports()
            .lock()
            .values()
            .filter(|port| !port.controllers.is_empty())
            .map(|port| port.id)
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

    /// Retire the controller's automatic ports. Explicit joins remain available
    /// if the same controller is added again.
    pub(crate) fn retire_controller_ports(&self, controller: ControllerId) {
        let ports = self
            .ports_of(controller, Direction::Input)
            .into_iter()
            .chain(self.ports_of(controller, Direction::Output));

        for port in ports {
            self.retire_managed_controller_port(port);
        }
    }

    /// Every control port on this desk: what a controller is heard on, and what a
    /// message is attributed by.
    pub(crate) fn control_ports(&self) -> Vec<PortId> {
        let mut ports = self.owned_ports(Direction::Input);

        ports.extend(self.watched_ports());
        ports.sort();
        ports.dedup();
        ports
    }

    /// Every channel the traffic window has been asked to listen to.
    pub(crate) fn watched(&self) -> Vec<api::MidiWatchTarget> {
        self.config()
            .lock()
            .iter()
            .filter_map(|(key, value)| {
                let target = api::MidiWatch::target_of(key)?;
                api::MidiWatch::decode(value).map(|_| target)
            })
            .collect()
    }

    /// Every port the traffic window has been asked to listen to. Only a port
    /// opens an ear: a bus is not something the graph delivers to, it is
    /// something the desk merges, and what it carries is read off the event
    /// pass rather than off a wire.
    pub(crate) fn watched_ports(&self) -> Vec<PortId> {
        self.watched()
            .into_iter()
            .filter_map(|target| match target {
                api::MidiWatchTarget::Port { id } => Some(id),
                api::MidiWatchTarget::Bus { .. } => None,
            })
            .collect()
    }

    /// And every bus.
    pub(crate) fn watched_buses(&self) -> Vec<api::BusId> {
        self.watched()
            .into_iter()
            .filter_map(|target| match target {
                api::MidiWatchTarget::Bus { id } => Some(id),
                api::MidiWatchTarget::Port { .. } => None,
            })
            .collect()
    }

    /// Whether the traffic window is listening to this channel.
    pub(crate) fn is_watched(&self, target: api::MidiWatchTarget) -> bool {
        self.config()
            .lock()
            .get(&api::MidiWatch::key(target))
            .and_then(api::MidiWatch::decode)
            .is_some()
    }

    /// And every feedback port: what a motorised controller is told on.
    #[cfg(test)]
    pub(crate) fn feedback_ports(&self) -> Vec<PortId> {
        self.owned_ports(Direction::Output)
    }

    /// Every port some controller is read through, on one side of the desk.
    fn owned_ports(&self, direction: Direction) -> Vec<PortId> {
        let mut ports = self
            .ports()
            .lock()
            .values()
            .filter(|port| port.direction == direction && !port.controllers.is_empty())
            .map(|port| port.id)
            .collect::<Vec<_>>();

        ports.sort();
        ports
    }

    /// Which controllers read what arrives on one port, and how each reads it.
    /// **A field read on the port**, where it used to be a scan over every
    /// controller asking each whether the port was one of its own.
    pub(crate) fn controllers_of(&self, port: PortId) -> Vec<(ControllerId, MidiProtocol)> {
        let Some(controllers) = self
            .ports()
            .lock()
            .get(&port)
            .map(|port| port.controllers.clone())
        else {
            return Vec::new();
        };

        self.controllers()
            .into_iter()
            .filter(|(id, _)| controllers.contains(id))
            .map(|(id, held)| (id, held.protocol))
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

        self.ports_of(controller, Direction::Output)
            .into_iter()
            .map(|port| (port, held.protocol))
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

            driving.retain(|id, held| *held != machine || wanted.contains(id));

            for &id in wanted {
                if shared.contains(&id) {
                    driving.entry(id).or_insert(machine);
                }
            }

            if *driving == before {
                return;
            }
        }

        self.notify(ClientEvent::SharedDevicesChanged);
    }
}

/// The message this is, if it is one a control could be bound to.
fn learnable(protocol: MidiProtocol, data: &[u8]) -> Option<Trigger> {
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
    use api::{Controller, ControllerId, Direction, MidiProtocol, PortId};

    use crate::shared::SharedState;

    /// Stand up a controller the way a desk actually holds one: a controller with a
    /// port to be heard on and a port to be told on, both its own.
    pub(crate) fn controller(
        state: &SharedState<'_>,
        protocol: MidiProtocol,
    ) -> (ControllerId, PortId, PortId) {
        let ear = state.add_port(Direction::Input, api::Kind::None, true);
        let mouth = state.add_port(Direction::Output, api::Kind::None, true);
        let id = own(state, protocol, Some(ear), Some(mouth));
        (id, ear, mouth)
    }

    /// A controller with nothing to tell it on: one that is listened to and has no
    /// motors, which is most of them.
    pub(crate) fn deaf_controller(
        state: &SharedState<'_>,
        protocol: MidiProtocol,
    ) -> (ControllerId, PortId) {
        let ear = state.add_port(Direction::Input, api::Kind::None, true);
        let id = own(state, protocol, Some(ear), None);
        (id, ear)
    }

    /// Make a controller read through these ports, and answer what it is called.
    /// A port that is not on the desk is put there: the join lives on the port
    /// now, so there has to be one to carry it.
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
            ..Controller::default()
        };

        if let Some(payload) = held.encode() {
            state.set_config(Controller::key(id), payload);
        }

        for (port, direction) in control
            .map(|port| (port, Direction::Input))
            .into_iter()
            .chain(mouth.map(|port| (port, Direction::Output)))
        {
            if state.ports().lock().contains_key(&port) {
                state.join_port_to(port, id);
            } else {
                state.add_controller_port(port, direction, id);
            }
        }

        id
    }

    /// Take a port off the join that made it a client's to keep, then remove
    /// it -- the two requests a client sends to delete a device row it has
    /// already unlinked, and the only route removal reaches an explicitly
    /// joined port through.
    pub(crate) fn unjoin_and_remove(state: &SharedState<'_>, port: PortId) {
        if let Some(value) = api::value_of(&Vec::<String>::new()) {
            state.set_port_config(port, api::ConfigField::Controller.key(), value);
        }
        state.remove_port(port);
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

    use super::testing::{controller, deaf_controller, share, unjoin_and_remove};
    use super::*;

    /// **Learning answers to a gesture and to nothing else.**
    #[test]
    fn only_a_gesture_can_be_learned() {
        let raw = MidiProtocol::Raw;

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
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();

        let control = ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        let device = deaf_controller(&state, api::MidiProtocol::Raw).0;

        state.arm_midi_learn(control, None);
        assert_eq!(state.midi_learning(), Some(control));

        state.on_controller_message(device, MidiProtocol::Raw, &[0xf8]);
        assert_eq!(
            state.midi_learning(),
            Some(control),
            "a clock tick bound it"
        );
        assert!(state.midi_mappings().is_empty());

        state.on_controller_message(device, MidiProtocol::Raw, &[0xb2, 7, 64]);

        assert_eq!(state.midi_learning(), None, "it stayed armed");

        let mappings = state.midi_mappings();
        assert_eq!(mappings.len(), 1, "the knob did not bind");

        let (_, mapping) = &mappings[0];
        assert_eq!(mapping.control, control);
        assert_eq!(mapping.controller, device);
        assert_eq!(mapping.trigger.channel, 2);
        assert_eq!(mapping.trigger.controller, 7);
        assert_eq!(mapping.mode, api::MidiMode::Absolute);
    }

    /// **Relearning replaces what a mapping listens for, and nothing else.**
    #[test]
    fn relearning_a_mapping_keeps_everything_but_the_trigger() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();

        let control = ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        let device = deaf_controller(&state, MidiProtocol::Raw).0;

        state.arm_midi_learn(control, None);
        state.on_controller_message(device, MidiProtocol::Raw, &[0xb0, 7, 64]);

        let (id, _) = state
            .midi_mappings()
            .into_iter()
            .next()
            .expect("no mapping");

        let mut held = state
            .midi_mappings()
            .into_iter()
            .find(|(held, _)| *held == id)
            .map(|(_, m)| m)
            .expect("the mapping went");

        held.mode = MidiMode::RelativeTwos;
        held.takeover = Takeover::Pickup;
        held.range = Some(api::MidiRange {
            low: 100,
            high: 900,
        });
        held.enabled = false;

        state.set_config(MidiMapping::key(id), held.encode().expect("unencodable"));

        state.arm_midi_learn(control, Some(id));
        state.on_controller_message(device, MidiProtocol::Raw, &[0xb3, 42, 100]);

        let mappings = state.midi_mappings();

        assert_eq!(mappings.len(), 1, "relearning made a second mapping");

        let (kept, mapping) = &mappings[0];
        assert_eq!(*kept, id, "the mapping was replaced rather than rewritten");

        assert_eq!(mapping.trigger.channel, 3);
        assert_eq!(mapping.trigger.controller, 42);

        assert_eq!(mapping.control, control);
        assert_eq!(mapping.mode, MidiMode::RelativeTwos);
        assert_eq!(mapping.takeover, Takeover::Pickup);
        assert_eq!(
            mapping.range,
            Some(api::MidiRange {
                low: 100,
                high: 900
            })
        );
        assert!(!mapping.enabled, "relearning switched it back on");
    }

    /// **A fader moved on an MCU controller writes a mapping naming that fader,
    /// and moves the strip across its whole travel.**
    #[test]
    fn an_mcu_fader_learns_as_a_fader_and_moves_the_whole_way() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();

        let control = ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        let device = deaf_controller(&state, MidiProtocol::Mcu).0;

        state.arm_midi_learn(control, None);

        state.on_controller_message(device, MidiProtocol::Mcu, &[0xe3, 0x00, 0x00]);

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

        state.on_controller_message(device, MidiProtocol::Mcu, &[0xe3, 0x00, 0x00]);
        assert_eq!(state.ports().lock()[&port].state.gain, 0.0);

        state.on_controller_message(device, MidiProtocol::Mcu, &[0xe3, 0x7f, 0x7f]);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            api::fader::to_gain(api::fader::FADER_MAX, api::fader::FADER_STEPS),
            "an MCU fader at the top did not reach the top of the travel"
        );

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
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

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

        assert_eq!(state.controllers_of(ears[0]), [(id, MidiProtocol::Raw)]);

        assert!(state.feedback_ports().is_empty());

        state.reconcile_controller_ports();
        assert_eq!(state.control_ports(), ears);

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

    /// **A restored controller keeps the port the database gave it.** A port is a
    /// stored row of its own and says which controllers read it, so a restart
    /// hands the join back with the port. What this guards is that reconcile
    /// then leaves it alone rather than minting a second ear - see A6.
    #[test]
    fn a_stored_controller_port_survives_a_restart() {
        let mut config = crate::config::Config::default_desk();

        let port = PortId::random();
        let was = config.ports.len();

        let mut stored = config.ports[0].clone();
        stored.id = port;
        stored.direction = Direction::Input;
        stored.kind = api::Kind::None;
        stored.midi_enabled = true;
        stored.order = 17;
        stored.name = String::from("Ear");

        let id = ControllerId::new(0x55);
        stored.controllers = vec![id];
        config.ports.push(stored);

        config
            .config
            .insert(Controller::key(id), Controller::default().encode().unwrap());

        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        state.reconcile_controller_ports();

        assert_eq!(
            state.control_ports(),
            [port],
            "the controller was given a different ear than the one it was stored with"
        );

        let ports = state.ports().lock();

        assert_eq!(
            ports.len(),
            was + 1,
            "reconcile left a port behind that the database had already restored"
        );

        assert_eq!(
            ports.get(&port).map(|p| p.order),
            Some(17),
            "the port came back somewhere else in the order"
        );
    }

    /// **A client cannot say what a controller's ports are** - and now it could
    /// not if it tried, the row having nothing about ports left in it. The guard
    /// stays because the pass that follows a client's write is still free to get
    /// it wrong: writing the row and reconciling used to make a second pair and
    /// orphan the first.
    #[test]
    fn a_stale_row_cannot_take_a_controllers_ports_away() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let id = ControllerId::new(0x55);
        state.set_config(Controller::key(id), Controller::default().encode().unwrap());
        state.reconcile_controller_ports();

        let ears = state.control_ports();
        assert_eq!(ears.len(), 1);

        let stale = Controller {
            feedback: true,
            ..Controller::default()
        };

        state.set_config(Controller::key(id), stale.encode().unwrap());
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
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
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

        let named = |after: &str| {
            let sides = [
                (Direction::Input, format!("{after} Control")),
                (Direction::Output, format!("{after} Feedback")),
            ];

            for (direction, want) in sides {
                for port in state.ports_of(id, direction) {
                    let ports = state.ports().lock();
                    let port = ports.get(&port).unwrap();

                    assert_eq!(port.name, want, "a side is named after what it carries");
                    assert_eq!(
                        port.style,
                        held.style(),
                        "and coloured after its controller"
                    );
                }
            }
        };

        named("Minilab");

        let mut moved = state
            .controllers()
            .into_iter()
            .find(|&(held, _)| held == id)
            .map(|(_, held)| held)
            .unwrap();

        moved.name = Some("Launchkey".to_owned());
        state.set_config(Controller::key(id), moved.encode().unwrap());
        state.reconcile_controller_ports();

        named("Launchkey");

        let bare = ControllerId::new(0x67);
        state.set_config(
            Controller::key(bare),
            Controller::default().encode().unwrap(),
        );
        state.reconcile_controller_ports();

        let named = state
            .ports_of(bare, Direction::Input)
            .first()
            .copied()
            .unwrap();

        assert_eq!(
            state.ports().lock().get(&named).unwrap().name,
            "Controller 1 Control"
        );
    }

    /// **A controller nobody named is given the name a new one takes**, in the
    /// user's order and around names already taken, and the name is stored.
    #[test]
    fn an_unnamed_controller_is_given_a_name() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let rows = [
            (0x71, None, 2),
            (0x72, Some("Controller 1"), 0),
            (0x73, None, 1),
            (0x74, Some("Minilab"), 3),
        ];

        for (id, name, order) in rows {
            let held = Controller {
                name: name.map(str::to_owned),
                order,
                ..Controller::default()
            };

            state.set_config(
                Controller::key(ControllerId::new(id)),
                held.encode().unwrap(),
            );
        }

        state.reconcile_controller_ports();

        let name_of = |id: u64| {
            state
                .controllers()
                .into_iter()
                .find(|&(held, _)| held == ControllerId::new(id))
                .and_then(|(_, held)| held.name)
        };

        assert_eq!(name_of(0x73).as_deref(), Some("Controller 2"));
        assert_eq!(name_of(0x71).as_deref(), Some("Controller 3"));
        assert_eq!(name_of(0x72).as_deref(), Some("Controller 1"));
        assert_eq!(name_of(0x74).as_deref(), Some("Minilab"));
    }

    /// **A controller's port is not a client's to remove.**
    #[test]
    fn a_controllers_port_is_not_a_clients_to_remove() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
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

        let plain = state.add_port(Direction::Input, api::Kind::None, true);
        state.remove_port(plain);
        assert!(!state.ports().lock().contains_key(&plain));

        state.retire_controller_ports(id);
        assert!(state.control_ports().is_empty());
        assert!(state.feedback_ports().is_empty());
    }

    /// **A controller another machine is sharing has no ports of this desk.**
    #[test]
    fn a_subscribed_controller_gets_no_local_ports() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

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

        state.reconcile_controller_ports();
        assert!(state.ports().lock().is_empty());
    }

    #[test]
    fn a_raw_controller_join_survives_reconcile() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let id = ControllerId::new(0x70);
        let held = Controller {
            feedback: true,
            ..Controller::default()
        };
        state.set_config(Controller::key(id), held.encode().unwrap());
        state.reconcile_controller_ports();
        let ear = state.ports_of(id, Direction::Input)[0];
        let mouth = state.ports_of(id, Direction::Output)[0];

        // The raw window dispatches this row through set_port_config. Even
        // writing the same list claims the join from the automatic lifecycle.
        state.set_port_config(
            mouth,
            ConfigField::Controller.key(),
            api::value_of(&vec![id.to_string()]).unwrap(),
        );
        state.set_config(Controller::key(id), Controller::default().encode().unwrap());
        state.reconcile_controller_ports();
        assert_eq!(
            state.ports_of(id, Direction::Output),
            [mouth],
            "feedback-off retired a hand-written join"
        );

        let key = Subscription::key(MachineId::new(7), ControllerId::new(0x99));
        state.set_config(
            key,
            Subscription {
                local: id,
                driving: false,
            }
            .encode()
            .unwrap(),
        );
        state.reconcile_controller_ports();
        assert!(
            !state.ports().lock().contains_key(&ear),
            "reconcile must still retire its own port"
        );
        assert_eq!(state.ports_of(id, Direction::Output), [mouth]);
        state.retire_controller_ports(id);
        assert_eq!(state.ports_of(id, Direction::Output), [mouth]);
        state.remove_config(key);
        state.reconcile_controller_ports();
        assert_eq!(state.ports_of(id, Direction::Input).len(), 1);
        assert_eq!(state.ports_of(id, Direction::Output), [mouth]);
    }

    /// **A controller whose ear was removed underneath it is made another.**
    #[test]
    fn a_controller_that_lost_its_ear_is_made_another() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let id = ControllerId::new(0x44);
        state.set_config(Controller::key(id), Controller::default().encode().unwrap());
        state.reconcile_controller_ports();

        let [ear] = state.control_ports()[..] else {
            panic!("the controller was not made an ear");
        };

        state.retire_managed_controller_port(ear);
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
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let (ear, _, _) = controller(&state, api::MidiProtocol::Raw);
        share(&state, ear);

        let one = MachineId::new(1);
        let two = MachineId::new(2);

        state.set_driving(one, &[ear]);
        assert_eq!(state.driver_of(ear), Some(one));

        state.set_driving(two, &[ear]);
        assert_eq!(state.driver_of(ear), Some(one), "the second ask won");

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
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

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
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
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
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();

        let before = state.ports().lock()[&port].state.gain;

        state.arm_midi_learn(
            ControlAddress::Strip {
                strip: api::ControlStrip::Port {
                    direction: api::Direction::Input,
                    port,
                },
                control: api::StripControl::Gain,
            },
            None,
        );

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
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();
        let device = deaf_controller(&state, api::MidiProtocol::Raw).0;

        state.arm_midi_learn(
            ControlAddress::Strip {
                strip: api::ControlStrip::Port {
                    direction: api::Direction::Input,
                    port,
                },
                control: api::StripControl::Gain,
            },
            None,
        );

        state.on_controller_message(device, MidiProtocol::Raw, &[0xb0, 7, 100]);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            1.0,
            "learning moved it"
        );

        state.on_controller_message(device, MidiProtocol::Raw, &[0xb0, 7, 0]);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            0.0,
            "the fader did not follow the knob"
        );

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
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let (_, control) = deaf_controller(&state, api::MidiProtocol::Raw);

        let channel = state.add_port(Direction::Input, api::Kind::None, true);
        state.add_port(Direction::Input, api::Kind::Mono, false);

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
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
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
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let (_, going) = deaf_controller(&state, api::MidiProtocol::Raw);
        let (_, staying) = deaf_controller(&state, api::MidiProtocol::Raw);

        let mut ports = state.control_ports();
        ports.sort();

        let mut both = vec![going, staying];
        both.sort();

        assert_eq!(ports, both, "a joined port was not listened to");

        unjoin_and_remove(&state, going);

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

    #[tokio::test]
    async fn raw_controller_joins_keep_their_authorship_after_restart() -> Result<()> {
        let db = crate::Db::open(memory_db())?.without_default_desk();
        let id = ControllerId::new(0x71);
        let other = ControllerId::new(0x72);
        let config = db.load().await?;
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = shared.notify_client();
        let state = client.shared();
        let held = Controller {
            feedback: true,
            ..Controller::default()
        };
        for controller in [id, other] {
            state.set_config(Controller::key(controller), held.encode().unwrap());
        }
        state.reconcile_controller_ports();
        let explicit = state.ports_of(id, Direction::Output)[0];
        let cleared = state.ports_of(id, Direction::Input)[0];
        let automatic = state.ports_of(other, Direction::Output)[0];
        assert!(db.drain(&client));
        db.flush(&client).await?;

        // Replace a previously persisted automatic join with a multi-controller
        // row, and clear another. Neither edit may be undone by loading the DB.
        state.set_port_config(
            explicit,
            ConfigField::Controller.key(),
            api::value_of(&vec![id.to_string(), other.to_string()]).unwrap(),
        );
        state.set_port_config(
            explicit,
            ConfigField::Name.key(),
            api::Value::from(String::from("Hand named")),
        );
        state.set_port_config(
            cleared,
            ConfigField::Controller.key(),
            api::value_of(&Vec::<String>::new()).unwrap(),
        );
        // The ownership marker is internal and cannot be claimed through raw.
        state.set_port_config(
            explicit,
            ConfigField::ControllerManaged.key(),
            api::Value::from(true),
        );
        assert!(db.drain(&client));
        db.flush(&client).await?;

        let config = db.load().await?;
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let state = shared.shared();
        for controller in [id, other] {
            state.set_config(
                Controller::key(controller),
                Controller::default().encode().unwrap(),
            );
        }
        state.reconcile_controller_ports();
        assert_eq!(state.ports_of(id, Direction::Output), [explicit]);
        assert_eq!(state.ports_of(other, Direction::Output), [explicit]);
        assert!(!state.ports().lock().contains_key(&automatic));
        assert!(
            state
                .ports()
                .lock()
                .get(&cleared)
                .unwrap()
                .controllers
                .is_empty()
        );
        assert_eq!(
            state.ports().lock().get(&explicit).unwrap().name,
            "Hand named"
        );
        state.retire_controller_ports(id);
        state.remove_config(Controller::key(id));
        state.reconcile_controller_ports();
        assert_eq!(state.ports_of(other, Direction::Output), [explicit]);
        state.set_config(Controller::key(id), held.encode().unwrap());
        state.reconcile_controller_ports();
        assert_eq!(state.ports_of(id, Direction::Output), [explicit]);
        Ok(())
    }

    /// **A learned mapping still names its controller after a restart.**
    #[tokio::test]
    async fn a_mapping_survives_a_restart() -> Result<()> {
        let db = crate::Db::open(memory_db())?.without_default_desk();

        let (device, control, port) = {
            let config = db.load().await?;
            let shared = crate::shared::Shared::from_config(
                &config,
                std::sync::Arc::new(crate::storage::Memory::new()),
            )?;
            let client = shared.notify_client();
            let state = client.shared();

            let port = state.add_port(api::Direction::Input, api::Kind::Mono, false);

            let control = ControlAddress::Strip {
                strip: api::ControlStrip::Port {
                    direction: api::Direction::Input,
                    port,
                },
                control: api::StripControl::Gain,
            };

            let (device, ear) = deaf_controller(&state, api::MidiProtocol::Raw);

            state.arm_midi_learn(control, None);
            state.on_midi_message(ear, &[0xb2, 7, 64]);
            assert_eq!(state.midi_learning(), None, "the knob did not bind");

            let mappings = state.midi_mappings();
            assert_eq!(mappings.len(), 1, "nothing was learned to begin with");
            assert_eq!(mappings[0].1.controller, device);

            assert!(db.drain(&client), "the batch owed nothing");
            db.flush(&client).await?;

            (device, control, port)
        };

        let reloaded = db.load().await?;
        let shared = crate::shared::Shared::from_config(
            &reloaded,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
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
