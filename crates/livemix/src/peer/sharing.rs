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

use api::{MachineId, MidiDeviceId};

use crate::shared::SharedState;

/// One device this end is sharing, as it holds it.
///
/// Owned for the reason [`super::offering::Made`] is: the wire's own
/// [`peer::Advert`] borrows its name from the message it is written into, and
/// what has to be restated outlives every one of those.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Made {
    pub(super) device: MidiDeviceId,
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
}

/// What this end wants of what the far end shares.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Wanted {
    pub(super) devices: Vec<MidiDeviceId>,
    pub(super) driving: Vec<MidiDeviceId>,
}

impl Sharing {
    pub(super) fn new(machine: Option<MachineId>) -> Self {
        Self {
            machine,
            shared: None,
            wanted: None,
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

        Some(self.wanted.insert(wanted))
    }

    /// Take what the far end says it is sharing, and put it where the settings
    /// page looks.
    ///
    /// A link whose far end has no name is one nothing can be stored against, so
    /// what it shares is dropped rather than published: a row that could not be
    /// subscribed to is a row offering a press that does nothing.
    pub(super) fn heard(&self, shared: &SharedState<'_>, advertised: &peer::Advertised<'_>) {
        let Some(machine) = self.machine else {
            return;
        };

        let devices = advertised
            .devices
            .iter()
            .map(|advert| api::SharedDevice {
                machine,
                device: MidiDeviceId::new(advert.device.get()),
                name: advert.name.to_owned(),
                feedback: advert.feedback,
                driven_by: advert.driven_by.map(super::machine_of),
            })
            .collect();

        shared.set_shared_devices(machine, devices);
    }

    /// Take what the far end wants of what this one shares.
    ///
    /// **The claims are settled here and nowhere else.** Which machine drives a
    /// device is the sharing end's to say, so it is decided the moment the ask
    /// arrives and restated to everybody in the next [`peer::Advertised`] — one
    /// answer, read the same way by every subscriber.
    pub(super) fn asked(&self, shared: &SharedState<'_>, subscribed: &peer::Subscribed) {
        let Some(machine) = self.machine else {
            return;
        };

        let driving = subscribed
            .driving
            .iter()
            .map(|device| MidiDeviceId::new(device.get()))
            .collect::<Vec<_>>();

        shared.set_driving(machine, &driving);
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
    let mut made = shared
        .midi_devices()
        .into_iter()
        // **Only a surface.** An instrument crossing a link is what wiring is
        // for, and one shared this way would arrive with an identity and
        // nowhere to be. See `api::Subscription`.
        .filter(|(_, device)| device.advertise && device.role == api::MidiRole::Surface)
        .map(|(id, device)| Made {
            device: id,
            // What this desk calls it, falling back to what names it: a device
            // nobody renamed is drawn by its rule here too, and sending nothing
            // would be a row with no label on the far end.
            name: device
                .name
                .clone()
                .unwrap_or_else(|| device.rule.to_string()),
            // Nothing to drive is nothing to claim, and a device with no motors
            // must not offer a press that would do nothing.
            feedback: device.feedback,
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
