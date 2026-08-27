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
    ControlAddress, MachineId, MidiBindingId, MidiDevice, MidiDeviceId, MidiMapping, MidiMode,
    MidiRole, Subscription, Takeover, Trigger,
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

    /// One raw MIDI 1.0 message from a named device.
    ///
    /// Everything a surface sends comes through here, which on a busy desk is a
    /// great many messages that no mapping wants — so the cheap questions are
    /// asked first: is anything learning, and does any mapping listen for this.
    pub(crate) fn on_midi_message(&self, device: MidiDeviceId, data: &[u8]) {
        // Written down before it is acted on, for the reason it is passed on
        // before it is acted on: what the monitor is asked is what *arrived*,
        // and a message that matched no mapping — or that arrived while the
        // desk was learning, and was deliberately not applied — is exactly the
        // one somebody has the window open to find. See `super::monitor`.
        self.note_midi(device, data);

        // Passed on before it is acted on, and passed on whatever this desk
        // makes of it: what a subscriber wants is what the *device* said, and a
        // message this desk has no mapping for is one the machine over there
        // may well have.
        self.heard(device, data);

        if let Some(control) = self.midi_learning() {
            // Only something a mapping could act on. A clock tick, an
            // active-sensing byte and a note-off all reach here, and binding a
            // control to one of those is a control that never moves again.
            if let Some(trigger) = learnable(data) {
                self.write_mapping(device, control, trigger);
                self.disarm_midi_learn();
            }

            // Nothing is applied while learning: the message that made the
            // mapping should not also be the first thing it acts on, or a knob
            // touched to learn it also throws the fader wherever the knob
            // happened to be.
            return;
        }

        self.apply_midi_message(device, data);
    }

    /// Move every control listening for this message.
    ///
    /// **Every** one, rather than the first: two mappings onto one knob is a
    /// thing somebody may well want — a fader riding two channels — and picking
    /// one of them would make which is a fact about iteration order.
    fn apply_midi_message(&self, device: MidiDeviceId, data: &[u8]) {
        for (id, mapping) in self.midi_mappings() {
            if mapping.device != device {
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

            let outcome = api::midi_binding::apply(
                mapping.mode,
                mapping.takeover,
                grip,
                value,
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
    fn write_mapping(&self, device: MidiDeviceId, control: ControlAddress, trigger: Trigger) {
        let mapping = MidiMapping {
            device,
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

    /// Every device this desk has been told about, with the role it was given.
    pub(crate) fn midi_devices(&self) -> Vec<(MidiDeviceId, MidiDevice)> {
        self.config()
            .lock()
            .iter()
            .filter_map(|(key, value)| Some((MidiDevice::id_of(key)?, MidiDevice::decode(value)?)))
            .collect()
    }

    /// Every device that drives mappings.
    pub(crate) fn midi_surfaces(&self) -> Vec<(MidiDeviceId, MidiDevice)> {
        let mut devices = self.midi_devices();

        // **Retired devices are not listened to**, which is what keeps *remove*
        // meaning something now that it no longer deletes the row. This is the
        // enforcement point rather than the settings page: an ear is made for
        // every surface this answers with, so a row left in the table would go
        // on holding a port and a link in the graph for hardware somebody
        // retired. See `api::MidiDevice::gone`.
        //
        // **Only `gone`, deliberately.** A device whose rule matches nothing is
        // *unplugged*, and it keeps its ear: the rule is what finds it, and a
        // surface that comes back down the same cable should not need setting
        // up again. That is the distinction the module note in `midi_device`
        // draws, and this is the one place it has teeth.
        devices.retain(|(_, d)| d.role == MidiRole::Surface && !d.gone);
        devices
    }

    /// Every device this desk has subscribed to on one other machine.
    ///
    /// Decoded on the way out for the reason the devices above are: the list
    /// moves when a person edits it, which is rarely.
    pub(crate) fn subscriptions(&self, machine: MachineId) -> Vec<(MidiDeviceId, Subscription)> {
        self.config()
            .lock()
            .iter()
            .filter_map(|(key, value)| {
                let (held, device) = Subscription::id_of(key)?;
                (held == machine).then_some((device, Subscription::decode(value)?))
            })
            .collect()
    }

    /// Which devices this desk answers to are on another machine and driven by
    /// this one.
    ///
    /// By the name *this* desk knows each one as, which is what everything
    /// downstream names a device by; see [`Subscription::local`]. What decides it
    /// is what the sharing end said, not what this one asked for — a claim is the
    /// sharing machine's to grant.
    pub(crate) fn driven_here(&self) -> Vec<MidiDeviceId> {
        let Some(mine) = self.peer_config().machine else {
            return Vec::new();
        };

        let held = self.shared_devices().lock();
        let mut driven = Vec::new();

        for shared in held.iter() {
            if shared.driven_by != Some(mine) {
                continue;
            }

            let key = Subscription::key(shared.machine, shared.device);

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

    /// Which machine currently drives one of *this* desk's devices, if any.
    ///
    /// **The sharing end's answer, and the only one.** Every subscriber is told
    /// it in what this machine shares, so all of them draw the same thing rather
    /// than each believing it won the claim.
    pub(crate) fn driver_of(&self, device: MidiDeviceId) -> Option<MachineId> {
        self.inner_driving().lock().get(&device).copied()
    }

    /// Settle what one machine is asking to drive.
    ///
    /// **First come, and it is held rather than granted forever**: a device
    /// somebody else already drives is not taken, and every device this machine
    /// held and no longer asks for is let go — so a subscriber that stops asking
    /// releases it without anybody pressing anything, and so does one whose link
    /// went away (`peer::sharing::Sharing::gone` asks for nothing).
    ///
    /// Only devices this desk actually shares can be claimed, which is what
    /// stops a claim outliving the flag that made it possible.
    pub(crate) fn set_driving(&self, machine: MachineId, wanted: &[MidiDeviceId]) {
        let shared = self
            .midi_devices()
            .into_iter()
            .filter(|(_, device)| {
                device.advertise && device.feedback && device.role == MidiRole::Surface
            })
            .map(|(id, _)| id)
            .collect::<Vec<_>>();

        {
            let mut driving = self.inner_driving().lock();
            let before = driving.clone();

            // What this machine holds and no longer wants.
            driving.retain(|device, held| *held != machine || wanted.contains(device));

            // And what it wants and nobody else holds.
            for &device in wanted {
                if shared.contains(&device) {
                    driving.entry(device).or_insert(machine);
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
fn learnable(data: &[u8]) -> Option<Trigger> {
    let [status, a, ..] = data else {
        return None;
    };

    let channel = status & 0x0f;

    match status & 0xf0 {
        0xb0 => Some(Trigger {
            channel,
            controller: *a,
            note: false,
        }),
        0x90 => Some(Trigger {
            channel,
            controller: *a,
            note: true,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use anyhow::Result;

    use super::*;

    /// **Learning answers to a gesture and to nothing else.**
    ///
    /// A clock tick is twenty-four messages a beat, and a control bound to one
    /// is a fader that moves in time with the music. Active sensing arrives
    /// every 300 ms from a device that thinks it might be unplugged. Neither is
    /// somebody pressing something.
    #[test]
    fn only_a_gesture_can_be_learned() {
        // A controller and a note: the two things a person pressed.
        assert_eq!(
            learnable(&[0xb2, 7, 64]),
            Some(Trigger {
                channel: 2,
                controller: 7,
                note: false
            })
        );

        assert_eq!(
            learnable(&[0x90, 36, 100]),
            Some(Trigger {
                channel: 0,
                controller: 36,
                note: true
            })
        );

        // And everything else that comes down the same cable.
        assert_eq!(learnable(&[0xf8]), None, "a clock tick");
        assert_eq!(learnable(&[0xfe]), None, "active sensing");
        assert_eq!(learnable(&[0xe0, 0, 64]), None, "a pitch bend");
        assert_eq!(learnable(&[0xc0, 5]), None, "a program change");
        assert_eq!(learnable(&[0x80, 36, 0]), None, "a note-off");
        assert_eq!(learnable(&[]), None);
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

        let device = MidiDeviceId::new(7);

        state.arm_midi_learn(control);
        assert_eq!(state.midi_learning(), Some(control));

        // A clock tick is not a gesture, so it neither binds nor disarms.
        state.on_midi_message(device, &[0xf8]);
        assert_eq!(
            state.midi_learning(),
            Some(control),
            "a clock tick bound it"
        );
        assert!(state.midi_mappings().is_empty());

        // A knob is.
        state.on_midi_message(device, &[0xb2, 7, 64]);

        assert_eq!(state.midi_learning(), None, "it stayed armed");

        let mappings = state.midi_mappings();
        assert_eq!(mappings.len(), 1);

        let (_, mapping) = &mappings[0];
        assert_eq!(mapping.control, control);
        assert_eq!(mapping.device, device);
        assert_eq!(mapping.trigger.channel, 2);
        assert_eq!(mapping.trigger.controller, 7);
        assert_eq!(mapping.mode, api::MidiMode::Absolute);
    }

    /// **Exactly one machine drives a device, and it is the one that asked
    /// first.** Two mixers with different mixes both feeding one motorised
    /// surface is the case that makes two subscribers worth having, and the
    /// faders visibly fight — so the second ask is not granted, and every
    /// subscriber is told the same answer rather than each believing it won.
    #[test]
    fn one_machine_drives_a_device() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let device = MidiDeviceId::new(7);
        let one = MachineId::new(1);
        let two = MachineId::new(2);

        let payload = api::MidiDevice {
            rule: api::Rule::parse("node.name = \"keys\"").unwrap(),
            name: None,
            role: MidiRole::Surface,
            feedback: true,
            advertise: true,
            gone: false,
        }
        .encode()
        .unwrap();

        state.set_config(api::MidiDevice::key(device), payload);

        state.set_driving(one, &[device]);
        assert_eq!(state.driver_of(device), Some(one));

        state.set_driving(two, &[device]);
        assert_eq!(state.driver_of(device), Some(one), "the second ask won");

        // And it is *held*, not granted: a machine that stops asking lets it go,
        // which is also what a link going away does — that end asks for nothing.
        state.set_driving(one, &[]);
        state.set_driving(two, &[device]);
        assert_eq!(state.driver_of(device), Some(two));
    }

    /// **A device nobody shares cannot be driven**, whoever asks. The claim is
    /// what the sharing end hands out, so one that outlived the flag that made
    /// it possible would be a machine driving hardware its owner had stopped
    /// offering.
    #[test]
    fn a_device_that_is_not_shared_cannot_be_driven() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let device = MidiDeviceId::new(7);

        let payload = api::MidiDevice {
            rule: api::Rule::parse("node.name = \"keys\"").unwrap(),
            name: None,
            role: MidiRole::Surface,
            // It has motors, and it is not shared.
            feedback: true,
            advertise: false,
            gone: false,
        }
        .encode()
        .unwrap();

        state.set_config(api::MidiDevice::key(device), payload);

        state.set_driving(MachineId::new(1), &[device]);
        assert_eq!(state.driver_of(device), None);
    }

    /// And neither can one with nothing to drive: a device with no motors has
    /// nothing to be told, so a claim on it is a press that would do nothing.
    #[test]
    fn a_device_with_no_motors_cannot_be_driven() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let device = MidiDeviceId::new(7);

        let payload = api::MidiDevice {
            rule: api::Rule::parse("node.name = \"keys\"").unwrap(),
            name: None,
            role: MidiRole::Surface,
            feedback: false,
            advertise: true,
            gone: false,
        }
        .encode()
        .unwrap();

        state.set_config(api::MidiDevice::key(device), payload);

        state.set_driving(MachineId::new(1), &[device]);
        assert_eq!(state.driver_of(device), None);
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

        state.on_midi_message(MidiDeviceId::new(7), &[0xb0, 7, 0]);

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
        let device = MidiDeviceId::new(7);

        state.arm_midi_learn(ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        });

        // The message that made the mapping is not also the first thing it acts
        // on, so the fader is still where it shipped.
        state.on_midi_message(device, &[0xb0, 7, 100]);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            1.0,
            "learning moved it"
        );

        // The fader ships at unity and the knob is at the bottom: they disagree
        // by the whole travel, and the fader follows anyway rather than waiting
        // to be crossed.
        state.on_midi_message(device, &[0xb0, 7, 0]);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            0.0,
            "the fader did not follow the knob"
        );

        // And it goes on driving from wherever it is asked to.
        state.on_midi_message(device, &[0xb0, 7, 127]);
        assert_eq!(state.ports().lock()[&port].state.gain, 1.0);
    }
    /// **Only a surface is listened to**, which is the whole of what a role is
    /// for: a device in the `Port` role is a channel of the desk, and what a
    /// channel carries is the mix's business rather than something to bind
    /// controls to. Both lists come from the same rows, so a role that stopped
    /// being read would show up here as the two answering the same.
    #[test]
    fn only_a_surface_is_something_to_listen_to() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let write = |id: u64, role| {
            let device = api::MidiDevice {
                rule: api::Rule::parse("node.name = \"keys\"").unwrap(),
                name: None,
                role,
                feedback: false,
                advertise: false,
                gone: false,
            };

            let payload = device.encode().unwrap();
            state.set_config(api::MidiDevice::key(MidiDeviceId::new(id)), payload);
        };

        write(1, api::MidiRole::Surface);
        write(2, api::MidiRole::Port);

        assert_eq!(state.midi_devices().len(), 2);

        let surfaces = state.midi_surfaces();
        assert_eq!(surfaces.len(), 1, "a port was listened to");
        assert_eq!(surfaces[0].0, MidiDeviceId::new(1));
    }

    /// **A retired device is remembered and not listened to.**
    ///
    /// Removing a device marks its row rather than dropping it, because a
    /// mapping names its device by the identifier that row is keyed by — so
    /// deleting the row is what orphaned every mapping against an id nothing
    /// would ever match again. Keeping it means the identity survives and a
    /// restore brings the mappings back.
    ///
    /// **What keeping it must not mean is that the desk goes on listening.** An
    /// ear is made for every surface `midi_surfaces` answers with, so a row left
    /// in the table would hold a port and a link in the graph for hardware
    /// somebody retired. This is the one place that has teeth.
    ///
    /// **And only for `gone`.** A device whose rule matches nothing is
    /// *unplugged*, which is a fact about the graph this second rather than a
    /// choice, and it keeps its ear so that a surface coming back down the same
    /// cable needs no setting up. The two absences are not the same and this
    /// asserts the difference rather than trusting it.
    #[test]
    fn a_retired_device_is_kept_and_not_listened_to() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let write = |id: u64, gone: bool| {
            let device = api::MidiDevice {
                rule: api::Rule::parse("node.name = \"keys\"").unwrap(),
                name: None,
                role: api::MidiRole::Surface,
                feedback: false,
                advertise: false,
                gone,
            };

            state.set_config(
                api::MidiDevice::key(MidiDeviceId::new(id)),
                device.encode().unwrap(),
            );
        };

        write(1, false);
        write(2, true);

        // **Both rows are still there.** That is the whole point: the retired
        // one keeps its identifier, so the mappings naming it still resolve and
        // restoring it costs nothing.
        assert_eq!(
            state.midi_devices().len(),
            2,
            "a retired device was dropped, which is what orphaned the mappings"
        );

        let surfaces = state.midi_surfaces();

        assert_eq!(surfaces.len(), 1, "a retired device was listened to");
        assert_eq!(surfaces[0].0, MidiDeviceId::new(1));
    }

    /// A database that lives only as long as the test holding it.
    fn memory_db() -> String {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        format!("file:midi-restart-{id}?mode=memory&cache=shared")
    }

    /// **A learned mapping still names its device after a restart.**
    ///
    /// Written to settle a report — *"MIDI mappings disappear when livemix is
    /// restarted"* — guessed to be "an issue with which identifier is assigned
    /// to a device". Reading the code found no mechanism for it: a device is
    /// keyed `midi-device[<MidiDeviceId>]`, so the identifier is *part of the
    /// stored key* and comes back exactly as it went in; the `random_u64()` that
    /// mints one runs when a device is **added** and never when one is read; and
    /// both rows are `ConfigScope::Global`, so neither is a session's to lose.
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
    /// reach: a stored device reads as *absent* at startup — the settings page
    /// has a `midi-device-absent` state — because the config loads before the
    /// graph has published its nodes. Pressing add again then mints a fresh id
    /// and orphans every mapping, which is the identity bug arrived at by
    /// another road.
    #[tokio::test]
    async fn a_mapping_survives_a_restart() -> Result<()> {
        let db = crate::Db::open(memory_db())?.without_default_desk();

        let device = MidiDeviceId::new(0x5150);

        // What is asserted after the restart, captured before it: an identity
        // read back out of the *reloaded* state and compared against itself
        // would pass no matter what either run did.
        let (control, port) = {
            let config = db.load().await?;
            let shared = crate::shared::Shared::from_config(&config)?;
            let client = shared.notify_client();
            let state = client.shared();

            state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);

            let port = *state.ports().lock().keys().next().unwrap();

            let control = ControlAddress::Strip {
                strip: api::ControlStrip::Port {
                    direction: api::Direction::Input,
                    port,
                },
                control: api::StripControl::Gain,
            };

            // Stored the way the settings page stores one — unnamed, because
            // that page draws what the graph calls it.
            let payload = api::MidiDevice {
                rule: api::Rule::parse("node.name = \"Launchkey\"").unwrap(),
                name: None,
                role: api::MidiRole::Surface,
                feedback: false,
                advertise: false,
                gone: false,
            }
            .encode()
            .expect("a device with a rule encodes");

            state.set_config(api::MidiDevice::key(device), payload);

            // Learned rather than written: the mapping under test is the one a
            // person actually makes, and `write_mapping` is reached the way
            // `on_midi_message` reaches it.
            state.arm_midi_learn(control);
            state.on_midi_message(device, &[0xb2, 7, 64]);
            assert_eq!(state.midi_learning(), None, "the knob did not bind");

            let mappings = state.midi_mappings();
            assert_eq!(mappings.len(), 1, "nothing was learned to begin with");
            assert_eq!(mappings[0].1.device, device);

            assert!(db.drain(&client), "the batch owed nothing");
            db.flush(&client).await?;

            (control, port)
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
            mapping.device, device,
            "the mapping came back naming a different device"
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
            state.midi_devices().iter().any(|(id, _)| *id == device),
            "the mapping outlived the device it names"
        );

        assert!(
            state.ports().lock().contains_key(&port),
            "the mapping outlived the port its control names"
        );

        Ok(())
    }
}
