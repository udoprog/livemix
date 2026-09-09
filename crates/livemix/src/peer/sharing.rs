//! What this machine hands to whoever is on a link, and what it takes back.

use std::collections::HashMap;

use api::{ControllerId, MachineId};

use crate::network::{Arriving, Sending};
use crate::shared::SharedState;

/// One device this end is sharing, as it holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Made {
    pub(super) device: ControllerId,
    pub(super) name: String,
    pub(super) feedback: bool,
    pub(super) driven_by: Option<MachineId>,
}

/// What one link is being told and has been told, in both directions.
pub(super) struct Sharing {
    machine: Option<MachineId>,
    shared: Option<Vec<Made>>,
    wanted: Option<Wanted>,
    asked: Wanted,
    driven: HashMap<ControllerId, ControllerId>,
    sending: HashMap<ControllerId, Sending>,
    telling: HashMap<ControllerId, Sending>,
    said: HashMap<ControllerId, Arriving>,
    told: HashMap<ControllerId, Arriving>,
}

/// What this end wants of what the far end shares.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Wanted {
    pub(super) devices: Vec<ControllerId>,
    pub(super) driving: Vec<ControllerId>,
}

impl Sharing {
    pub(super) fn new(machine: Option<MachineId>) -> Self {
        Self {
            machine,
            shared: None,
            wanted: None,
            asked: Wanted::default(),
            driven: HashMap::new(),
            sending: HashMap::new(),
            telling: HashMap::new(),
            said: HashMap::new(),
            told: HashMap::new(),
        }
    }

    /// What to share now, or `None` where it is what was shared last.
    pub(super) fn restate_shared(&mut self, shared: &SharedState<'_>) -> Option<&[Made]> {
        self.machine?;

        let made = made(shared);

        if self.shared.as_deref() == Some(&made[..]) {
            return None;
        }

        Some(self.shared.insert(made))
    }

    /// What to ask for now, or `None` where it is what was asked for last.
    pub(super) fn restate_wanted(&mut self, shared: &SharedState<'_>) -> Option<&Wanted> {
        let machine = self.machine?;
        let wanted = wanted(shared, machine);

        if self.wanted.as_ref() == Some(&wanted) {
            return None;
        }

        self.wanted = Some(wanted);
        self.rebuild_driven(shared);

        self.wanted.as_ref()
    }

    /// Take what the far end says it is sharing, and put it where the settings
    /// page looks.
    pub(super) fn heard(&mut self, shared: &SharedState<'_>, advertised: &peer::Advertised<'_>) {
        let Some(machine) = self.machine else {
            return;
        };

        let devices = advertised
            .devices
            .iter()
            .map(|advert| api::SharedDevice {
                machine,
                controller: ControllerId::new(advert.device.get()),
                name: advert.name.to_owned(),
                feedback: advert.feedback,
                driven_by: advert.driven_by.map(super::machine_of),
            })
            .collect();

        shared.set_shared_devices(machine, devices);

        self.rebuild_driven(shared);
    }

    /// Take what the far end wants of what this one shares.
    pub(super) fn asked(&mut self, shared: &SharedState<'_>, subscribed: &peer::Subscribed) {
        let Some(machine) = self.machine else {
            return;
        };

        self.asked = Wanted {
            devices: subscribed
                .devices
                .iter()
                .map(|device| ControllerId::new(device.get()))
                .collect(),
            driving: subscribed
                .driving
                .iter()
                .map(|device| ControllerId::new(device.get()))
                .collect(),
        };

        shared.set_driving(machine, &self.asked.driving);
    }

    /// One run for a device the far end asked for, or nothing where it did not.
    pub(super) fn says(&mut self, device: ControllerId) -> Option<u64> {
        if !self.asked.devices.contains(&device) {
            return None;
        }

        Some(self.sending.entry(device).or_default().next())
    }

    /// The machine at the far end, if it has a name.
    #[inline]
    pub(super) fn machine(&self) -> Option<MachineId> {
        self.machine
    }

    /// Count one run driving a device this desk shares, and answer whether it
    /// is one to act on; see [`Sharing::arriving`].
    #[inline]
    pub(super) fn telling_arrived(&mut self, device: ControllerId, seq: u64) -> bool {
        Self::arriving(&mut self.told, device, seq)
    }

    /// Count one run that arrived for a device, and answer whether to act on it.
    #[inline]
    fn arriving(
        held: &mut HashMap<ControllerId, Arriving>,
        device: ControllerId,
        seq: u64,
    ) -> bool {
        held.entry(device).or_default().take(seq)
    }

    /// Take one run that arrived for a device this end has subscribed to, and
    /// answer what this desk knows it by.
    pub(super) fn said(
        &mut self,
        shared: &SharedState<'_>,
        device: ControllerId,
        seq: u64,
    ) -> Option<ControllerId> {
        let machine = self.machine?;

        let local = shared
            .subscriptions(machine)
            .into_iter()
            .find(|&(id, _)| id == device)?
            .1
            .local;

        if !Self::arriving(&mut self.said, device, seq) {
            return None;
        }

        Some(local)
    }

    /// Rebuild what this desk is driving, by what it knows each one by.
    fn rebuild_driven(&mut self, shared: &SharedState<'_>) {
        self.driven = self.driving(shared).into_iter().collect::<HashMap<_, _>>();
    }

    /// Which of the far end's devices this desk is driving, by what it knows
    /// each one by.
    pub(super) fn driving(&self, shared: &SharedState<'_>) -> Vec<(ControllerId, ControllerId)> {
        let Some(machine) = self.machine else {
            return Vec::new();
        };

        let Some(mine) = shared.peer_config().machine else {
            return Vec::new();
        };

        let held = shared.shared_devices().lock();

        shared
            .subscriptions(machine)
            .into_iter()
            .filter(|(device, _)| {
                held.iter().any(|shared| {
                    shared.machine == machine
                        && shared.controller == *device
                        && shared.driven_by == Some(mine)
                })
            })
            .map(|(device, subscription)| (subscription.local, device))
            .collect()
    }

    /// What the far end calls a device this desk drives, and the next run
    /// number for it.
    pub(super) fn tells(
        &mut self,
        shared: &SharedState<'_>,
        local: ControllerId,
    ) -> Option<(ControllerId, u64)> {
        let remote = *self.driven.get(&local)?;
        let _ = shared;

        Some((remote, self.telling.entry(remote).or_default().next()))
    }

    /// Forget everything this link was carrying about devices.
    pub(super) fn gone(&self, shared: &SharedState<'_>) {
        let Some(machine) = self.machine else {
            return;
        };

        shared.set_shared_devices(machine, Vec::new());
        shared.set_driving(machine, &[]);
    }
}

/// This desk's shared devices, as adverts.
fn made(shared: &SharedState<'_>) -> Vec<Made> {
    let names = shared
        .controllers()
        .into_iter()
        .map(|(id, held)| (id, held.name.unwrap_or_else(|| id.to_string())))
        .collect::<HashMap<_, _>>();

    let mut made = shared
        .advertised_controllers()
        .into_iter()
        .map(|id| Made {
            device: id,
            name: names.get(&id).cloned().unwrap_or_else(|| id.to_string()),
            feedback: !shared.controller_mouths(id).is_empty(),
            driven_by: shared.driver_of(id),
        })
        .collect::<Vec<_>>();

    made.sort_by_key(|made| made.device);
    made
}

/// What this desk wants of one machine, from the rows it has stored against it.
fn wanted(shared: &SharedState<'_>, machine: MachineId) -> Wanted {
    let mut wanted = Wanted::default();

    for (device, subscription) in shared.subscriptions(machine) {
        wanted.devices.push(device);

        if subscription.driving {
            wanted.driving.push(device);
        }
    }

    wanted.devices.sort();
    wanted.driving.sort();
    wanted
}

/// One restatement of what is shared, as it goes on the wire.
pub(super) fn shared_wire(made: &[Made]) -> peer::Advertised<'_> {
    peer::Advertised {
        devices: made
            .iter()
            .map(|made| peer::Advert {
                device: peer::DeviceId::new(made.device.get()),
                name: &made.name,
                feedback: made.feedback,
                driven_by: made.driven_by.map(super::machine),
            })
            .collect(),
    }
}

/// And one of what is wanted.
pub(super) fn wanted_wire(wanted: &Wanted) -> peer::Subscribed {
    peer::Subscribed {
        devices: wanted
            .devices
            .iter()
            .map(|device| peer::DeviceId::new(device.get()))
            .collect(),
        driving: wanted
            .driving
            .iter()
            .map(|device| peer::DeviceId::new(device.get()))
            .collect(),
    }
}

/// Deliver one run a shared device sent, on whichever end heard it.
pub(super) fn said(shared: &SharedState<'_>, sharing: &mut Sharing, says: &peer::Says<'_>) {
    let device = ControllerId::new(says.device.get());

    let Some(local) = sharing.said(shared, device, says.seq) else {
        return;
    };

    let protocol = shared.controller_protocol(local);

    for message in crate::network::messages(says.messages) {
        shared.on_controller_message(local, protocol, message);
    }
}

/// Deliver one run a machine driving a device sent it; [`said`] the other way.
pub(super) fn told(shared: &SharedState<'_>, sharing: &mut Sharing, tells: &peer::Tells<'_>) {
    let device = ControllerId::new(tells.device.get());

    let Some(machine) = sharing.machine() else {
        return;
    };

    if shared.driver_of(device) != Some(machine) {
        return;
    }

    if !sharing.telling_arrived(device, tells.seq) {
        return;
    }

    for message in crate::network::messages(tells.messages) {
        shared.tell_device(device, message);
    }
}

/// Frame one message as a run of one.
pub(crate) fn frame(out: &mut Vec<u8>, message: &[u8]) {
    out.clear();
    out.extend_from_slice(&(message.len() as u16).to_le_bytes());
    out.extend_from_slice(message);
}

#[cfg(test)]
mod tests {
    use api::{ControllerId, MachineId, Subscription};

    use crate::shared::midi_testing::{controller, deaf_controller, name, share};

    use super::{Made, Sharing, Wanted, frame, said, told};

    /// One machine, and a link to it that has been greeted.
    fn linked() -> (crate::shared::Shared, MachineId) {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        (shared, MachineId::new(0x1f))
    }

    /// **A shared device's message drives a mapping exactly as a local one
    /// does.** The whole of what sharing is for, and the reason it is almost
    /// nothing to write: what arrives keeps its identity, is given the name this
    /// desk knows it by, and goes into the one place a device's messages go.
    /// Nothing below that learns the word "peer".
    #[test]
    fn a_shared_devices_message_learns_a_mapping() {
        let (shared, machine) = linked();
        let state = shared.shared();

        let local = ControllerId::new(0x2c);
        let there = ControllerId::new(7);

        let payload = Subscription {
            local,
            driving: false,
        }
        .encode()
        .unwrap();

        state.set_config(Subscription::key(machine, there), payload);

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();

        state.arm_midi_learn(
            api::ControlAddress::Strip {
                strip: api::ControlStrip::Port {
                    direction: api::Direction::Input,
                    port,
                },
                control: api::StripControl::Gain,
            },
            None,
        );

        let mut sharing = Sharing::new(Some(machine));
        let mut run = Vec::new();
        frame(&mut run, &[0xb0, 7, 64]);

        said(
            &state,
            &mut sharing,
            &peer::Says {
                device: peer::DeviceId::new(there.get()),
                seq: 1,
                messages: &run[..],
            },
        );

        let mappings = state.midi_mappings();
        assert_eq!(mappings.len(), 1, "the shared device learned nothing");

        assert_eq!(mappings[0].1.controller, local);
    }

    /// **The whole arc, with both machines held at once.** A controller plugged
    /// into one desk, shared; taken up on another; learned onto a control there;
    /// and the control moves when somebody turns the knob. That is what the
    /// first five phases are for, and it is asserted here rather than in the
    /// browser suite because that one runs its servers without audio — no cycle
    /// runs, so there is no device to plug in and nothing to press.
    #[test]
    fn a_control_moves_from_a_controller_on_another_machine() {
        let config = crate::config::Config::new();

        let there = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let there = there.shared();
        let theirs = MachineId::new(0x1f);

        let (device, _) = deaf_controller(&there, api::MidiProtocol::Raw);
        name(&there, device, "Keys");
        share(&there, device);

        let here = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let here = here.shared();

        let mut mine = Sharing::new(Some(theirs));

        let mut theirs_sharing = Sharing::new(Some(MachineId::new(0x2c)));
        let made = theirs_sharing.restate_shared(&there).expect("an advert");
        mine.heard(&here, &super::shared_wire(made));

        let shown = here.shared_devices().lock().clone();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].name, "Keys");

        let local = ControllerId::new(0x33);

        let payload = Subscription {
            local,
            driving: false,
        }
        .encode()
        .unwrap();

        here.set_config(Subscription::key(theirs, device), payload);

        let wanted = mine.restate_wanted(&here).expect("an ask");
        theirs_sharing.asked(&there, &super::wanted_wire(wanted));

        here.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *here.ports().lock().keys().next().unwrap();

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        here.arm_midi_learn(control, None);

        let mut run = Vec::new();

        let mut turn = |value: u8| {
            let seq = theirs_sharing
                .says(device)
                .expect("the far end asked for this device");

            frame(&mut run, &[0xb0, 7, value]);

            said(
                &here,
                &mut mine,
                &peer::Says {
                    device: peer::DeviceId::new(device.get()),
                    seq,
                    messages: &run[..],
                },
            );
        };

        turn(64);
        assert_eq!(here.midi_mappings().len(), 1, "nothing was learned");

        here.apply_control(control, 500);
        assert_eq!(
            here.ports().lock()[&port].state.gain,
            api::fader::to_gain(500, api::fader::FADER_STEPS)
        );

        turn(127);
        assert_eq!(
            here.ports().lock()[&port].state.gain,
            api::fader::to_gain(api::fader::FADER_MAX, api::fader::FADER_STEPS),
            "the fader did not follow the knob"
        );

        turn(0);
        assert_eq!(here.ports().lock()[&port].state.gain, 0.0);
    }

    /// **A pass that changes nothing says nothing, on both of the things this
    /// restates.** The other half of what keeps a link from chattering: what is
    /// shared and what is wanted are each restated whole on a clock, and each
    /// has its own comparison holding it back.
    #[test]
    fn a_pass_that_changes_nothing_says_nothing() {
        let (shared, machine) = linked();
        let state = shared.shared();

        let mut sharing = Sharing::new(Some(machine));

        assert_eq!(
            sharing.restate_shared(&state).map(<[Made]>::to_vec),
            Some(Vec::new())
        );
        assert_eq!(
            sharing.restate_wanted(&state).cloned(),
            Some(Wanted::default())
        );

        assert!(sharing.restate_shared(&state).is_none());
        assert!(sharing.restate_wanted(&state).is_none());

        let (device, _, _) = controller(&state, api::MidiProtocol::Raw);
        name(&state, device, "Keys");
        share(&state, device);

        assert_eq!(
            sharing
                .restate_shared(&state)
                .expect("a device appeared and nothing was said")
                .len(),
            1
        );

        assert!(
            sharing.restate_wanted(&state).is_none(),
            "the ask moved too"
        );
        assert!(sharing.restate_shared(&state).is_none());

        let payload = Subscription {
            local: ControllerId::new(0x2c),
            driving: false,
        }
        .encode()
        .unwrap();

        state.set_config(Subscription::key(machine, ControllerId::new(9)), payload);

        assert_eq!(
            sharing
                .restate_wanted(&state)
                .expect("a subscription appeared and nothing was said")
                .devices
                .len(),
            1
        );

        assert!(
            sharing.restate_shared(&state).is_none(),
            "the share moved too"
        );
        assert!(sharing.restate_wanted(&state).is_none());
    }

    /// A run for a device nobody here has taken up is dropped, which is ordinary
    /// rather than an error: two builds either side of a link do not agree about
    /// what is shared at the same instant.
    #[test]
    fn a_run_for_a_device_nobody_took_up_is_dropped() {
        let (shared, machine) = linked();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();

        state.arm_midi_learn(
            api::ControlAddress::Strip {
                strip: api::ControlStrip::Port {
                    direction: api::Direction::Input,
                    port,
                },
                control: api::StripControl::Gain,
            },
            None,
        );

        let mut sharing = Sharing::new(Some(machine));
        let mut run = Vec::new();
        frame(&mut run, &[0xb0, 7, 64]);

        said(
            &state,
            &mut sharing,
            &peer::Says {
                device: peer::DeviceId::new(7),
                seq: 1,
                messages: &run[..],
            },
        );

        assert!(state.midi_mappings().is_empty());
    }

    /// **A run older than one already acted on is refused**, which is the
    /// answer a stream's runs have always had and which this path used to work
    /// out and throw away.
    #[test]
    fn a_run_older_than_one_already_acted_on_is_refused() {
        let (shared, machine) = linked();
        let state = shared.shared();

        let local = ControllerId::new(0x2c);
        let there = ControllerId::new(7);

        let payload = Subscription {
            local,
            driving: false,
        }
        .encode()
        .unwrap();

        state.set_config(Subscription::key(machine, there), payload);

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        state.arm_midi_learn(control, None);

        let mut sharing = Sharing::new(Some(machine));
        let mut run = Vec::new();

        let turn = |sharing: &mut Sharing, seq: u64, value: u8, run: &mut Vec<u8>| {
            frame(run, &[0xb0, 7, value]);

            said(
                &state,
                sharing,
                &peer::Says {
                    device: peer::DeviceId::new(there.get()),
                    seq,
                    messages: &run[..],
                },
            );
        };

        turn(&mut sharing, 1, 0, &mut run);

        turn(&mut sharing, 2, 127, &mut run);

        let up = state.ports().lock()[&port].state.gain;

        turn(&mut sharing, 1, 0, &mut run);

        assert_eq!(
            state.ports().lock()[&port].state.gain,
            up,
            "a run older than one already acted on moved the control anyway"
        );

        turn(&mut sharing, 3, 0, &mut run);

        assert_ne!(
            state.ports().lock()[&port].state.gain,
            up,
            "a late run stopped the ones after it from being acted on"
        );
    }

    /// **The two directions count in two namespaces**, which is the argument the
    /// sending side already makes in `Sharing::sending` and `telling` — written
    /// there and applied only there, so the receiving side held both in one map.
    #[test]
    fn the_two_directions_are_two_numberings() {
        let (shared, machine) = linked();
        let state = shared.shared();

        let same = ControllerId::new(7);
        let local = ControllerId::new(0x2c);

        let payload = Subscription {
            local,
            driving: false,
        }
        .encode()
        .unwrap();

        state.set_config(Subscription::key(machine, same), payload);

        let ear = state.add_port(api::Direction::Input, api::Kind::None, true);
        let mouth = state.add_port(api::Direction::Output, api::Kind::None, true);

        let held = api::Controller {
            advertise: true,
            feedback: true,
            ..api::Controller::default()
        };

        if let Some(payload) = held.encode() {
            state.set_config(api::Controller::key(same), payload);
        }

        state.join_port_to(ear, same);
        state.join_port_to(mouth, same);

        state.set_driving(machine, &[same]);

        let mut sharing = Sharing::new(Some(machine));
        let mut run = Vec::new();
        frame(&mut run, &[0xb0, 7, 64]);

        for seq in 1..=4 {
            said(
                &state,
                &mut sharing,
                &peer::Says {
                    device: peer::DeviceId::new(same.get()),
                    seq,
                    messages: &run[..],
                },
            );
        }

        told(
            &state,
            &mut sharing,
            &peer::Tells {
                device: peer::DeviceId::new(same.get()),
                seq: 1,
                messages: &run[..],
            },
        );

        let mut waiting = Vec::new();
        state.take_told(&mut waiting);

        assert_eq!(
            waiting,
            [(same, Vec::from([0xb0, 7, 64]))],
            "one direction's numbering was counted against the other's"
        );
    }

    /// **A machine that does not hold the claim cannot drive a device**, and the
    /// check is on the *sharing* side. One only on the asking side would be a
    /// check the asking side could be wrong about — and two mixers telling one
    /// controller where its faders are is exactly what the claim exists to stop.
    #[test]
    fn a_machine_without_the_claim_cannot_drive() {
        let (shared, machine) = linked();
        let state = shared.shared();

        let (device, _, _) = controller(&state, api::MidiProtocol::Raw);
        share(&state, device);

        let mut sharing = Sharing::new(Some(machine));
        let mut run = Vec::new();
        frame(&mut run, &[0xb0, 7, 64]);

        let tells = peer::Tells {
            device: peer::DeviceId::new(device.get()),
            seq: 1,
            messages: &run[..],
        };

        told(&state, &mut sharing, &tells);

        let mut waiting = Vec::new();
        state.take_told(&mut waiting);
        assert!(waiting.is_empty(), "a machine drove what it does not hold");

        state.set_driving(machine, &[device]);
        told(&state, &mut sharing, &tells);

        state.take_told(&mut waiting);
        assert_eq!(waiting, [(device, Vec::from([0xb0, 7, 64]))]);
    }
}
