//! What this machine hands to whoever is on a link, and what it takes back.
//!
//! # Sharing is not wiring, and the difference is what arrives
//!
//! Wiring a MIDI port to a peer (`peer::offering`) is a push to one named
//! destination, and what arrives is a *signal*: the events, and nothing about
//! where they came from. Sharing a device says instead that whoever wants it may
//! have it, and what arrives is a *device* — the events with the identity still
//! on them, which is the only form a mapping can be learned against.
//!
//! It is also one-to-many where a wire is one-to-one. Two mixers listening to
//! one control surface is the monitor engineer's desk, and a wire would have to
//! be drawn twice to say it.
//!
//! # Who stores what
//!
//! The sharing end stores a flag on the device and **keeps no list of who took
//! it up**. A machine that kept one would have to notice subscribers going away,
//! keep the list across restarts on both sides, and answer what a subscription
//! means while its holder is unreachable — none of which has a good answer, and
//! none of which has to be asked. What is stored on the other side is
//! [`api::Subscription`], and what is on the wire is the two ends restating both
//! for as long as the link is up.
//!
//! # Driving is a separate claim
//!
//! Hearing a surface and moving its faders are different things to want, and
//! only one machine may have the second: two mixers with different mixes feeding
//! one motorised surface is the case that makes two subscribers worth having,
//! and the faders visibly fight. So the claim is held by the *sharing* end and
//! restated to everybody, which is what makes every subscriber draw the same
//! answer rather than each believing it won.

use std::collections::HashMap;

use api::{ControllerId, MachineId};

use crate::network::{Arriving, Sending};
use crate::shared::SharedState;

/// One device this end is sharing, as it holds it.
///
/// Owned for the reason [`super::offering::Made`] is: the wire's own
/// [`peer::Advert`] borrows its name from the message it is written into, and
/// what has to be restated outlives every one of those.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Made {
    pub(super) device: ControllerId,
    pub(super) name: String,
    pub(super) feedback: bool,
    pub(super) driven_by: Option<MachineId>,
}

/// What one link is being told and has been told, in both directions.
pub(super) struct Sharing {
    /// The machine at the far end, or `None` for one that has no name.
    ///
    /// **Everything here needs it.** What is shared is published against it and
    /// what is subscribed is stored against it, so a link to a machine that has
    /// none carries signal and shares nothing — which is the honest answer for a
    /// build that predates the identity, rather than a name invented at the link
    /// that would change on the next reconnection.
    machine: Option<MachineId>,
    /// What was last shared and last asked for, so a pass that changes nothing
    /// sends nothing. The two ends restate on the same clock the runs go out on,
    /// and a message per tick for a desk nobody is touching would be the whole
    /// point of coalescing thrown away.
    ///
    /// `None` is *nothing said yet*, which is a different thing from having said
    /// "nothing": a machine sharing no devices has to send an empty list once,
    /// or the far end never learns that it asked and was answered.
    shared: Option<Vec<Made>>,
    wanted: Option<Wanted>,
    /// What the far end asked for, which is what this end carries.
    ///
    /// **Nothing is carried for a device nobody has asked for**, which is what
    /// makes sharing free on a machine whose devices nobody uses — and it is why
    /// the ask is held rather than only acted on when it arrives.
    asked: Wanted,
    /// What this desk drives on the far end, by the name it knows each one by;
    /// see [`Sharing::rebuild_driven`].
    driven: HashMap<ControllerId, ControllerId>,
    /// How many runs have gone out for each device, and what has arrived for
    /// each, counted exactly as a stream's are: what a gap says is *that*
    /// something was lost.
    ///
    /// **Four maps rather than two, because they are four numberings**, and the
    /// split is the same argument each time. Two directions: what this end
    /// *shares* is named by its own device identifiers, and what it *drives* is
    /// named by the far end's. Two machines number theirs separately, so a map
    /// holding both would be two namespaces in one, and a number that appeared
    /// in each would count one device's runs against another's.
    ///
    /// Then two ends of each: what goes out and what comes back. Every one of
    /// the four is the other side of exactly one of the far end's.
    sending: HashMap<ControllerId, Sending>,
    telling: HashMap<ControllerId, Sending>,
    /// What has arrived about devices the *far end* shares, by its names for
    /// them — the other side of its [`Sharing::sending`].
    said: HashMap<ControllerId, Arriving>,
    /// What has arrived driving devices *this end* shares, by this desk's names
    /// for them — the other side of its [`Sharing::telling`].
    ///
    /// **Split from `said` for the reason the two above are split**, which is
    /// the same reason written twice because it was only applied once: these
    /// are two numberings in two namespaces, and one map holding both would
    /// count one device's runs against another's the moment a number appeared
    /// in each. Random identifiers make that unlikely rather than impossible,
    /// and "unlikely" is not what the sending side settled for.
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
        // A link to a machine with no name shares nothing: there is nothing at
        // the far end for a subscription to be keyed by, so anything sent would
        // be something nobody could ask for twice.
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

        // The other half: what this desk has taken up and asked to drive.
        // Written before it is rebuilt, because rebuilding borrows all of this.
        self.wanted = Some(wanted);
        self.rebuild_driven(shared);

        self.wanted.as_ref()
    }

    /// Take what the far end says it is sharing, and put it where the settings
    /// page looks.
    ///
    /// A link whose far end has no name is one nothing can be stored against, so
    /// what it shares is dropped rather than published: a row that could not be
    /// subscribed to is a row offering a press that does nothing.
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

        // What the far end said includes who drives what, which is half of what
        // decides this.
        self.rebuild_driven(shared);
    }

    /// Take what the far end wants of what this one shares.
    ///
    /// **The claims are settled here and nowhere else.** Which machine drives a
    /// device is the sharing end's to say, so it is decided the moment the ask
    /// arrives and restated to everybody in the next [`peer::Advertised`] — one
    /// answer, read the same way by every subscriber.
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
    ///
    /// Answered rather than sent, because which of a socket's two shapes it
    /// leaves in is the socket's business; see `peer::Carry`.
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
    ///
    /// **`false` for a run older than one already acted on**, which is the
    /// answer a stream's runs have always had and which this path used to
    /// compute and throw away: a fader message that arrives after a later one
    /// moves the fader backwards, and a note-off before the note it stops is a
    /// note that never stops.
    ///
    /// A guard rather than a mechanism today. Both shapes this counts travel
    /// over the control socket, which hands its bytes over in order or not at
    /// all, so the answer here is always `true` — the sequence is carried so
    /// that a gap can be *counted*, and the ordering it also settles costs
    /// nothing to honour. What it is for is the day these move to datagrams,
    /// where out of order is the ordinary weather and this being right by
    /// accident would stop being enough. See `network::stream::Arriving`.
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
    ///
    /// `None` for a device nobody here subscribed to, which is ordinary rather
    /// than an error: two builds either side of a link do not agree about what
    /// is shared at the same instant, and a subscription dropped in flight past
    /// a run is weather.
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

        // Counted for the reason a stream's runs are: what a gap says is that
        // something was lost, which is a note nobody will hear the end of — and
        // refused where it is older than one already acted on, for the reason
        // the stream path refuses one. See `Sharing::arriving`.
        if !Self::arriving(&mut self.said, device, seq) {
            return None;
        }

        Some(local)
    }

    /// Rebuild what this desk is driving, by what it knows each one by.
    ///
    /// **Worked out when it changes rather than per message.** What decides it
    /// is a walk of the stored subscriptions and a look at what the far end
    /// said, and doing that for every message sent to a motorised fader would be
    /// a config read per message on a path that exists to be prompt. The two
    /// things that move it are an advert arriving and a subscription being
    /// edited, and both are rare.
    fn rebuild_driven(&mut self, shared: &SharedState<'_>) {
        self.driven = self.driving(shared).into_iter().collect::<HashMap<_, _>>();
    }

    /// Which of the far end's devices this desk is driving, by what it knows
    /// each one by.
    ///
    /// **What the far end said, not what this end asked for.** A claim is the
    /// sharing machine's to grant, so a desk that sent what it was not holding
    /// would be two mixers fighting over one set of faders — which is exactly
    /// what the claim exists to stop.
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
    ///
    /// `None` for one this desk does not hold the claim on, which is what stops
    /// a mixer telling a surface where its faders are while another mixer is
    /// doing the same thing.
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
    ///
    /// A link going takes what the far end was sharing with it — it is live, and
    /// what is stored is the subscription over here — and releases whatever it
    /// was driving, which is what makes a claim something a machine can lose by
    /// going away rather than something it holds until somebody notices.
    pub(super) fn gone(&self, shared: &SharedState<'_>) {
        let Some(machine) = self.machine else {
            return;
        };

        shared.set_shared_devices(machine, Vec::new());
        shared.set_driving(machine, &[]);
    }
}

/// This desk's shared devices, as adverts.
///
/// In the order the rows come back sorted by identifier, so two restatements of
/// an unmoved desk are the same list rather than two shuffles of one.
fn made(shared: &SharedState<'_>) -> Vec<Made> {
    // **A surface, not a port.** One heard on two ports is shared once, and
    // what a subscriber takes up is the thing with a name on it. An instrument
    // crossing a link is what wiring is for, and one shared this way would
    // arrive with an identity and nowhere to be. See `api::Subscription`.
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
            // What this desk calls it, which is what somebody named it: sending
            // nothing would be a row with no label on the far end.
            name: names.get(&id).cloned().unwrap_or_else(|| id.to_string()),
            // Nothing to drive is nothing to claim, and a surface with no
            // feedback port must not offer a press that would do nothing.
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
///
/// **The seam sharing exists for.** What arrives is a device, so what it drives
/// is decided exactly where a local device's messages are decided — one call,
/// and everything phase 2 built works with no further word about links. If this
/// ever needs more than the name, the seam is in the wrong place.
///
/// One function for both ends of the link, because which of a websocket's two
/// shapes it arrived in is a fact about websockets and not about a device.
pub(super) fn said(shared: &SharedState<'_>, sharing: &mut Sharing, says: &peer::Says<'_>) {
    let device = ControllerId::new(says.device.get());

    let Some(local) = sharing.said(shared, device, says.seq) else {
        return;
    };

    // **How the surface over there is read, as best this end can say.** The
    // advertisement carries a name, whether it has feedback and who is driving
    // it, and not a protocol -- so a surface fed over a link and joined to no
    // port of this desk reads what arrives as it arrives; see
    // `Controller::protocol`.
    let protocol = shared.controller_protocol(local);

    for message in crate::network::messages(says.messages) {
        shared.on_surface_message(local, protocol, message);
    }
}

/// Deliver one run a machine driving a device sent it; [`said`] the other way.
///
/// Refused unless that machine actually holds the claim, which is the whole of
/// what a claim is worth: two mixers telling one surface where its faders are is
/// the thing the claim exists to stop, and a check only on the asking side would
/// be a check the asking side could be wrong about.
pub(super) fn told(shared: &SharedState<'_>, sharing: &mut Sharing, tells: &peer::Tells<'_>) {
    let device = ControllerId::new(tells.device.get());

    let Some(machine) = sharing.machine() else {
        return;
    };

    if shared.driver_of(device) != Some(machine) {
        return;
    }

    // Refused where it is older than one already acted on, exactly as the other
    // direction refuses one; see `Sharing::arriving`.
    if !sharing.telling_arrived(device, tells.seq) {
        return;
    }

    for message in crate::network::messages(tells.messages) {
        shared.tell_device(device, message);
    }
}

/// Frame one message as a run of one.
///
/// A run is what crosses a link — length-prefixed messages back to back, the
/// same framing the handover ring uses — and a device says one message at a
/// time. Written into a buffer the caller reuses, so a busy surface does not
/// cost an allocation per press.
pub(crate) fn frame(out: &mut Vec<u8>, message: &[u8]) {
    out.clear();
    out.extend_from_slice(&(message.len() as u16).to_le_bytes());
    out.extend_from_slice(message);
}

#[cfg(test)]
mod tests {
    use api::{ControllerId, MachineId, Subscription};

    use crate::shared::midi_testing::{deaf_surface, name, share, surface};

    use super::{Made, Sharing, Wanted, frame, said, told};

    /// One machine, and a link to it that has been greeted.
    fn linked() -> (crate::shared::Shared, MachineId) {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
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

        // Taken up here, which is what gives it a name this desk can use.
        let local = ControllerId::new(0x2c);
        let there = ControllerId::new(7);

        let payload = Subscription {
            local,
            driving: false,
        }
        .encode()
        .unwrap();

        state.set_config(Subscription::key(machine, there), payload);

        // Something to learn onto.
        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();

        state.arm_midi_learn(api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        });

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

        // **Under the name this desk knows it by**, not the sharing machine's:
        // two machines number their devices separately, so a mapping keyed by
        // the far one would answer to whichever collided first.
        assert_eq!(mappings[0].1.controller, local);
    }

    /// **The whole arc, with both machines held at once.** A surface plugged
    /// into one desk, shared; taken up on another; learned onto a control there;
    /// and the control moves when somebody turns the knob. That is what the
    /// first five phases are for, and it is asserted here rather than in the
    /// browser suite because that one runs its servers without audio — no cycle
    /// runs, so there is no device to plug in and nothing to press.
    ///
    /// What is left out is the socket, which the browser suite does assert: two
    /// real livemixes exchanging what they share. Between the two, every part of
    /// the path is held by something.
    #[test]
    fn a_control_moves_from_a_surface_on_another_machine() {
        let config = crate::config::Config::new();

        // The machine with the hardware on it.
        let there = crate::shared::Shared::from_config(&config).unwrap();
        let there = there.shared();
        let theirs = MachineId::new(0x1f);

        let (device, _) = deaf_surface(&there, api::MidiProtocol::Raw);
        name(&there, device, "Keys");
        share(&there, device);

        // And the desk that wants it.
        let here = crate::shared::Shared::from_config(&config).unwrap();
        let here = here.shared();

        let mut mine = Sharing::new(Some(theirs));

        // What that machine says it is sharing, read by this one exactly as it
        // arrives off the socket.
        let mut theirs_sharing = Sharing::new(Some(MachineId::new(0x2c)));
        let made = theirs_sharing.restate_shared(&there).expect("an advert");
        mine.heard(&here, &super::shared_wire(made));

        let shown = here.shared_devices().lock().clone();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].name, "Keys");

        // Taken up, which is what gives it a name this desk can use.
        let local = ControllerId::new(0x33);

        let payload = Subscription {
            local,
            driving: false,
        }
        .encode()
        .unwrap();

        here.set_config(Subscription::key(theirs, device), payload);

        // What this desk then asks for, read by the machine with the hardware.
        let wanted = mine.restate_wanted(&here).expect("an ask");
        theirs_sharing.asked(&there, &super::wanted_wire(wanted));

        // A control to learn onto, and a knob to learn it with.
        here.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *here.ports().lock().keys().next().unwrap();

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        here.arm_midi_learn(control);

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

        // The press that makes the mapping, which deliberately does not also act
        // on it.
        turn(64);
        assert_eq!(here.midi_mappings().len(), 1, "nothing was learned");

        // Put the fader somewhere that is not where it ships, so what is
        // asserted below is a move and not the default.
        here.apply_control(control, 500);
        assert_eq!(here.ports().lock()[&port].state.gain, 0.25);

        // **The first message drives.** A learned mapping takes over at once
        // (`Takeover::Now`), so a knob in another room moves this fader from the
        // message it arrives on. This asserted the opposite while the default
        // was `Takeover::Pickup`; see the note in `audio::control`'s own version
        // of this test.
        turn(127);
        assert_eq!(
            here.ports().lock()[&port].state.gain,
            1.0,
            "the fader did not follow the knob"
        );

        // And turning it down crosses the fader, from which point a knob in
        // another room is driving a fader here.
        turn(0);
        assert_eq!(here.ports().lock()[&port].state.gain, 0.0);
    }

    /// **A pass that changes nothing says nothing, on both of the things this
    /// restates.** The other half of what keeps a link from chattering: what is
    /// shared and what is wanted are each restated whole on a clock, and each
    /// has its own comparison holding it back.
    ///
    /// The first pass is not nothing, even when there is nothing: a machine
    /// sharing no devices has to say so once, or the far end never learns that
    /// it asked and was answered.
    #[test]
    fn a_pass_that_changes_nothing_says_nothing() {
        let (shared, machine) = linked();
        let state = shared.shared();

        let mut sharing = Sharing::new(Some(machine));

        // Said once, though both are empty.
        assert_eq!(
            sharing.restate_shared(&state).map(<[Made]>::to_vec),
            Some(Vec::new())
        );
        assert_eq!(
            sharing.restate_wanted(&state).cloned(),
            Some(Wanted::default())
        );

        // And then not again.
        assert!(sharing.restate_shared(&state).is_none());
        assert!(sharing.restate_wanted(&state).is_none());

        // A surface to share moves one of them and not the other.
        let (device, _, _) = surface(&state, api::MidiProtocol::Raw);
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

        // And taking one up moves the other and not the first.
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

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();

        state.arm_midi_learn(api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        });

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
    ///
    /// What it costs to get wrong is a fader that moves backwards and a note
    /// that never stops. A guard rather than a mechanism today — both shapes
    /// travel over the control socket, which cannot reorder — but the sequence
    /// is already carried and honouring what it settles costs nothing. See
    /// `Sharing::arriving`.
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

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        state.arm_midi_learn(control);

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

        // Learned, and then turned up.
        turn(&mut sharing, 1, 0, &mut run);
        turn(&mut sharing, 2, 127, &mut run);

        let up = state.ports().lock()[&port].state.gain;

        // And the run that took the long way round, carrying where the knob was
        // two moves ago. Acting on it now is the fader moving backwards on its
        // own, which is the whole of what being in order is worth.
        turn(&mut sharing, 1, 0, &mut run);

        assert_eq!(
            state.ports().lock()[&port].state.gain,
            up,
            "a run older than one already acted on moved the control anyway"
        );

        // And the stream carries on from where it had got to, so one late run
        // does not wedge the device.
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
    ///
    /// What a shared map costs is a device's runs counted against another's the
    /// moment one number appears in each. Identifiers are random, so that is
    /// unlikely rather than impossible — and "unlikely" is not what the sending
    /// side settled for. Asserted with the numbers deliberately equal, which is
    /// the case a shared map cannot tell apart — and through `said` and `told`
    /// rather than the fields, because a test that reached into the two maps to
    /// prove there are two would pass whether or not there are.
    #[test]
    fn the_two_directions_are_two_numberings() {
        let (shared, machine) = linked();
        let state = shared.shared();

        // One number standing for two devices: the far end shares one under it,
        // and this desk shares one of its own under the same. Nothing stops
        // that — two machines number theirs separately.
        let same = ControllerId::new(7);
        let local = ControllerId::new(0x2c);

        // The far end's, taken up here under a name of this desk's own.
        let payload = Subscription {
            local,
            driving: false,
        }
        .encode()
        .unwrap();

        state.set_config(Subscription::key(machine, same), payload);

        // And this desk's, which that machine holds the claim on. Made under
        // the identifier the subscription above named, since the whole point of
        // this test is the two colliding.
        let ear = state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Midi);
        let mouth = state.add_port(api::Direction::Output, api::Kind::Mono, api::Signal::Midi);

        let held = api::Controller {
            advertise: true,
            connections: vec![
                api::Connection {
                    port: ear,
                    protocol: api::MidiProtocol::Raw,
                },
                api::Connection {
                    port: mouth,
                    protocol: api::MidiProtocol::Raw,
                },
            ],
            ..api::Controller::default()
        };

        if let Some(payload) = held.encode() {
            state.set_config(api::Controller::key(same), payload);
        }

        state.set_driving(machine, &[same]);

        let mut sharing = Sharing::new(Some(machine));
        let mut run = Vec::new();
        frame(&mut run, &[0xb0, 7, 64]);

        // Four runs about what the far end shares, so that numbering is well
        // past where the other direction's begins.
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

        // And the *first* run driving this desk's own device of that number,
        // which is a different numbering starting where every numbering starts.
        // One map reads this as a run three behind and refuses it.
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
    /// surface where its faders are is exactly what the claim exists to stop.
    #[test]
    fn a_machine_without_the_claim_cannot_drive() {
        let (shared, machine) = linked();
        let state = shared.shared();

        let (device, _, _) = surface(&state, api::MidiProtocol::Raw);
        share(&state, device);

        let mut sharing = Sharing::new(Some(machine));
        let mut run = Vec::new();
        frame(&mut run, &[0xb0, 7, 64]);

        let tells = peer::Tells {
            device: peer::DeviceId::new(device.get()),
            seq: 1,
            messages: &run[..],
        };

        // Nobody holds it, so nothing is passed on.
        told(&state, &mut sharing, &tells);

        let mut waiting = Vec::new();
        state.take_told(&mut waiting);
        assert!(waiting.is_empty(), "a machine drove what it does not hold");

        // And once it does, the same run goes through.
        state.set_driving(machine, &[device]);
        told(&state, &mut sharing, &tells);

        state.take_told(&mut waiting);
        assert_eq!(waiting, [(device, Vec::from([0xb0, 7, 64]))]);
    }
}
