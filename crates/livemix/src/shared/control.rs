//! Moving a control the server was only told the *name* of.
//!
//! The server's half of a pair; `web::components::control::write_strip` is the
//! other, against the browser's own model. The two are one decision made against
//! two copies of the mixer and have to agree — a mapping that moved a fader and a
//! press that moved the same fader must end in the same request.
//!
//! There are two because they read different things: the browser holds what it
//! was last broadcast and sends a request, where the server holds the model and
//! writes it. What is not duplicated is the address ([`api::ControlAddress`]) and
//! the units, both going through the shared conversions.
//!
//! The server needs its own because a MIDI mapping is a stored address acted on
//! with no browser necessarily connected.

use api::{ControlAddress, ControlTarget, Direction, GlobalControl, StripControl, TrackTarget};

use super::SharedState;

/// The full travel of a fader, in the integer steps an address is moved in.
pub(crate) const FADER_STEPS: u32 = 1000;

/// Trim runs from -20 dB to +40 dB in tenths of a decibel; see
/// `web::gain::TRIM_MIN`.
const TRIM_MIN: i32 = -200;
const TRIM_MAX: i32 = 400;
const TRIM_PER_DB: f32 = 10.0;

/// Balance runs from hard left to hard right in a hundred steps each way.
const BALANCE_MIN: i32 = -100;
const BALANCE_MAX: i32 = 100;

impl SharedState<'_> {
    /// Where one control is now, and how far it travels.
    pub(crate) fn control_position(&self, address: ControlAddress) -> Option<(i32, (i32, i32))> {
        // A panic is a press rather than a place. Read as off, which is what a
        // button on a controller does with it either way: a momentary one
        // ignores what is reported, and a toggle flips away from it and fires.
        if let ControlAddress::Global {
            control: GlobalControl::MidiPanic,
        } = address
        {
            return Some((0, (0, 1)));
        }

        let ControlAddress::Strip { strip, control } = address else {
            // See `apply_control`: a plugin parameter's range is a fact about
            // its descriptor, and the descriptor tables are the browser's.
            return None;
        };

        let target = strip.target();
        let fader = self.fader_of(target)?;

        Some(match control {
            StripControl::Gain => (position_of(fader.gain), (0, FADER_STEPS as i32)),
            StripControl::Mute => (i32::from(fader.mute), (0, 1)),
            StripControl::Solo => (i32::from(fader.solo), (0, 1)),
            // These five are read, and reading them is the whole of what a toggle
            // is: `midi_binding::apply` computes `if current != 0 { 0 } else { 1 }`,
            // so a `current` pinned at zero makes every press a press to `1`.
            //
            // Where a target genuinely does not carry the switch, this answers
            // `None` rather than a zero: `None` moves nothing, while a zero is
            // a mapping that would look like it worked and only ever switch on.
            // That is the doc's own rule for a control that is not there, and
            // it is the honest answer for a monitor on an input or a take of a
            // DCA.
            StripControl::SoloSafe => (i32::from(fader.solo_safe), (0, 1)),
            StripControl::Analyze => {
                let analyze = match target {
                    ControlTarget::Port { id } => self.ports().lock().get(&id)?.analyze,
                    ControlTarget::Bus { id } => self.buses().lock().get(&id)?.analyze,
                    ControlTarget::BusInput { bus, port } => {
                        self.buses().lock().get(&bus)?.inputs.get(&port)?.analyze
                    }
                    // A DCA carries no signal, so there is nothing to look at.
                    ControlTarget::Dca { .. } => return None,
                };

                (i32::from(analyze), (0, 1))
            }
            StripControl::Monitor => {
                let ControlTarget::Port { id } = target else {
                    return None;
                };

                let ports = self.ports().lock();
                let port = ports.get(&id)?;

                // Only an output is monitored, and `set_port_monitor` refuses
                // anything else -- so an input's monitor is a control that is
                // not there rather than one that is off.
                if port.direction != Direction::Output {
                    return None;
                }

                (i32::from(port.monitor), (0, 1))
            }
            StripControl::Record => {
                let record = match target {
                    ControlTarget::Port { id } => self.ports().lock().get(&id)?.record,
                    ControlTarget::Bus { id } => self.buses().lock().get(&id)?.record,
                    // A send is a route rather than a strip and a DCA carries no
                    // signal: `apply_control` makes a take of neither.
                    ControlTarget::BusInput { .. } | ControlTarget::Dca { .. } => return None,
                };

                (i32::from(record), (0, 1))
            }
            StripControl::Polarity { channel } => {
                let ControlTarget::Port { id } = target else {
                    return None;
                };

                let ports = self.ports().lock();
                let port = ports.get(&id)?;

                // Polarity is an input's, the mirror of monitor being an
                // output's: `set_port_polarity` refuses anything else, so on an
                // output this is a control that is not there rather than one
                // that is not inverted.
                if port.direction != Direction::Input {
                    return None;
                }

                (i32::from(port.polarity.inverted(channel)), (0, 1))
            }
            StripControl::Trim => {
                let ControlTarget::Port { id } = target else {
                    return None;
                };

                let trim = self.ports().lock().get(&id)?.trim;
                (gain_to_trim(trim), (TRIM_MIN, TRIM_MAX))
            }
            StripControl::Balance => {
                let balance = match target {
                    ControlTarget::Port { id } => self.ports().lock().get(&id)?.balance,
                    ControlTarget::Bus { id } => self.buses().lock().get(&id)?.balance,
                    ControlTarget::BusInput { bus, port } => {
                        self.buses().lock().get(&bus)?.inputs.get(&port)?.balance
                    }
                    ControlTarget::Dca { .. } => return None,
                };

                (
                    (balance * BALANCE_MAX as f32) as i32,
                    (BALANCE_MIN, BALANCE_MAX),
                )
            }
            // A point rather than a travel; see `apply_control`.
            StripControl::Tap => return None,
        })
    }

    /// What one target is called, for a surface that has somewhere to write it.
    ///
    /// A bus input is named for the port feeding the bus rather than for the
    /// bus: eight strips all reading the same bus name would say which bus is
    /// being fed and not which of its inputs each strip is.
    pub(crate) fn control_name(&self, target: ControlTarget) -> Option<String> {
        Some(match target {
            ControlTarget::Port { id } => self.ports().lock().get(&id)?.name.clone(),
            ControlTarget::Bus { id } => self.buses().lock().get(&id)?.name.clone(),
            ControlTarget::BusInput { port, .. } => self.ports().lock().get(&port)?.name.clone(),
            ControlTarget::Dca { id } => self.dcas().lock().get(&id)?.name.clone(),
        })
    }

    /// What one target is reading, for a surface with a meter to show it on.
    ///
    /// A DCA has none: it is a level applied to other strips rather than a
    /// signal path of its own, so there is nothing passing through it to read.
    pub(crate) fn control_meter(&self, target: ControlTarget) -> Option<api::MeterLevels> {
        Some(match target {
            ControlTarget::Port { id } => self.ports().lock().get(&id)?.meter.load(),
            ControlTarget::Bus { id } => self.buses().lock().get(&id)?.meter.load(),
            ControlTarget::BusInput { bus, port } => self
                .buses()
                .lock()
                .get(&bus)?
                .inputs
                .get(&port)?
                .meter
                .load(),
            ControlTarget::Dca { .. } => return None,
        })
    }

    /// The fader state one target rides, or `None` where there is no such
    /// target.
    fn fader_of(&self, target: ControlTarget) -> Option<super::State> {
        Some(match target {
            ControlTarget::Port { id } => self.ports().lock().get(&id)?.state,
            ControlTarget::Bus { id } => self.buses().lock().get(&id)?.state,
            ControlTarget::BusInput { bus, port } => {
                self.buses().lock().get(&bus)?.inputs.get(&port)?.state
            }
            ControlTarget::Dca { id } => self.dcas().lock().get(&id)?.state,
        })
    }

    /// Move one control to `position`, whatever and wherever it is.
    pub(crate) fn apply_control(&self, address: ControlAddress, position: i32) {
        // On the way down and not on the way back up. A pad sends a note-on and
        // then a note-off, and a panic fired twice a press would be one of them
        // arriving after whatever the first one was reaching for had been put
        // right.
        if let ControlAddress::Global {
            control: GlobalControl::MidiPanic,
        } = address
        {
            if position != 0 {
                self.midi_panic();
            }

            return;
        }

        let ControlAddress::Strip { strip, control } = address else {
            // A plugin parameter is not resolvable here yet: what a key means is
            // a fact about the plugin's *descriptor*, and the descriptor tables
            // live in the browser. See the module docs.
            return;
        };

        let target = strip.target();

        match control {
            StripControl::Gain => {
                let gain = gain_at(position);
                self.update_state(target, |s| s.gain = gain);
            }
            StripControl::Mute => {
                let mute = position != 0;
                self.update_state(target, |s| s.mute = mute);
            }
            StripControl::Solo => {
                let solo = position != 0;
                self.update_state(target, |s| s.solo = solo);
            }
            StripControl::SoloSafe => self.set_solo_safe(target, position != 0),
            StripControl::Trim => {
                if let ControlTarget::Port { id } = target {
                    let knob = position.clamp(TRIM_MIN, TRIM_MAX);
                    self.set_port_trim(id, trim_to_gain(knob));
                }
            }
            StripControl::Balance => {
                let knob = position.clamp(BALANCE_MIN, BALANCE_MAX);
                let balance = knob as f32 / BALANCE_MAX as f32;

                match target {
                    ControlTarget::Port { id } => self.set_port_balance(id, balance),
                    ControlTarget::Bus { id } => self.set_bus_balance(id, balance),
                    ControlTarget::BusInput { bus, port } => {
                        self.set_bus_input_balance(bus, port, balance)
                    }
                    // A DCA carries no signal, so it has no sides to sit
                    // between.
                    ControlTarget::Dca { .. } => {}
                }
            }
            StripControl::Polarity { channel } => {
                if let ControlTarget::Port { id } = target {
                    // Read out and the lock given up before writing, since the
                    // write applies to the same model: only this channel's bit
                    // moves, and the other channel's is whatever it was.
                    let polarity = {
                        let ports = self.ports().lock();

                        let Some(port) = ports.get(&id) else {
                            return;
                        };

                        port.polarity
                    };

                    // A switch, so the position says which way rather than by
                    // how much: anything non-zero is inverted.
                    self.set_port_polarity(id, polarity.with(channel, position != 0));
                }
            }
            StripControl::Analyze => match target {
                ControlTarget::Port { id } => self.set_port_analyze(id, position != 0),
                ControlTarget::Bus { id } => self.set_bus_analyze(id, position != 0),
                ControlTarget::BusInput { bus, port } => {
                    self.set_bus_input_analyze(bus, port, position != 0)
                }
                ControlTarget::Dca { .. } => {}
            },
            StripControl::Monitor => {
                if let ControlTarget::Port { id } = target {
                    self.set_port_monitor(id, position != 0);
                }
            }
            StripControl::Record => {
                let track = match target {
                    ControlTarget::Port { id } => TrackTarget::Port { id },
                    ControlTarget::Bus { id } => TrackTarget::Bus { id },
                    // A send is a route rather than a strip, and a DCA carries
                    // no signal: neither is something a take can be made of.
                    ControlTarget::BusInput { .. } | ControlTarget::Dca { .. } => return,
                };

                self.set_strip_record(track, position != 0);
            }
            // Where a strip's meter reads is a point rather than a level, and
            // the four of them are not a travel a controller can sweep: a knob
            // turned a third of the way would land between two of them. Left to
            // the controller, which offers them as a choice.
            StripControl::Tap => {}
        }
    }
}

/// A fader position as a linear gain.
fn gain_at(position: i32) -> f32 {
    let t = (position.clamp(0, FADER_STEPS as i32) as f32) / FADER_STEPS as f32;
    t * t
}

/// The inverse of [`gain_at`]: where a linear gain sits on the travel.
fn position_of(gain: f32) -> i32 {
    (gain.max(0.0).sqrt() * FADER_STEPS as f32) as i32
}

/// The inverse of [`trim_to_gain`]: a linear gain as a knob position.
fn gain_to_trim(gain: f32) -> i32 {
    if gain <= 0.0 {
        return TRIM_MIN;
    }

    (20.0 * gain.log10() * TRIM_PER_DB) as i32
}

/// A trim knob position, in tenths of a decibel, as a linear gain.
fn trim_to_gain(knob: i32) -> f32 {
    let db = knob as f32 / TRIM_PER_DB;
    10f32.powf(db / 20.0)
}

#[cfg(test)]
mod tests {
    use api::{ControlAddress, ControlStrip, StripControl};

    use crate::config::Config;
    use crate::shared::Shared;

    /// **An address moves the control it names**, which is the whole of what the
    /// server needs from one: a MIDI mapping is a stored token, and a fader
    /// moved on a desk has to move the mix with no browser connected.
    #[test]
    fn an_address_moves_the_fader_it_names() {
        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();
        let target = ControlStrip::Port {
            direction: api::Direction::Input,
            port,
        };

        // Full travel, which is unity.
        state.apply_control(
            ControlAddress::Strip {
                strip: target,
                control: StripControl::Gain,
            },
            1000,
        );
        assert_eq!(state.ports().lock()[&port].state.gain, 1.0);

        // Half way, which is a quarter of the power: the travel is squared, so a
        // MIDI fader lands where the one on screen does.
        state.apply_control(
            ControlAddress::Strip {
                strip: target,
                control: StripControl::Gain,
            },
            500,
        );
        assert_eq!(state.ports().lock()[&port].state.gain, 0.25);

        // And nothing at all.
        state.apply_control(
            ControlAddress::Strip {
                strip: target,
                control: StripControl::Gain,
            },
            0,
        );
        assert_eq!(state.ports().lock()[&port].state.gain, 0.0);
    }

    /// **Moving one of the three does not disturb the other two.**
    #[test]
    fn a_mute_does_not_put_the_fader_back() {
        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();
        let target = ControlStrip::Port {
            direction: api::Direction::Input,
            port,
        };

        state.apply_control(
            ControlAddress::Strip {
                strip: target,
                control: StripControl::Gain,
            },
            500,
        );
        state.apply_control(
            ControlAddress::Strip {
                strip: target,
                control: StripControl::Mute,
            },
            1,
        );

        let held = state.ports().lock()[&port].state;
        assert_eq!(held.gain, 0.25, "the mute restated a stale gain");
        assert!(held.mute);

        // And unmuting leaves it where it was.
        state.apply_control(
            ControlAddress::Strip {
                strip: target,
                control: StripControl::Mute,
            },
            0,
        );

        let held = state.ports().lock()[&port].state;
        assert_eq!(held.gain, 0.25);
        assert!(!held.mute);
    }

    /// A control its strip does not carry does nothing, rather than doing
    /// something to the wrong strip.
    #[test]
    fn a_control_a_strip_does_not_carry_does_nothing() {
        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_bus(api::Kind::Stereo, api::Signal::Audio);
        let bus = *state.buses().lock().keys().next().unwrap();
        let target = ControlStrip::Bus { bus };

        let before = state.buses().lock()[&bus].state.gain;

        // A bus has no trim and no monitor: both are the head of a *capture*
        // strip, and a bus is a mix.
        state.apply_control(
            ControlAddress::Strip {
                strip: target,
                control: StripControl::Trim,
            },
            200,
        );
        state.apply_control(
            ControlAddress::Strip {
                strip: target,
                control: StripControl::Monitor,
            },
            1,
        );

        assert_eq!(state.buses().lock()[&bus].state.gain, before);
    }

    /// **A toggle that cannot switch off is not a toggle**, and five of them
    /// could not: solo-safe, analyze, monitor, record and polarity all reported
    /// a constant `0` as where they were, so every press computed "switch on".
    /// The user's report was exactly this -- "toggle doesn't toggle a switch
    /// that is already on back".
    #[test]
    fn a_second_toggle_press_returns_a_switch_to_where_it_started() {
        /// Where a switch stands, read from the model the press writes.
        fn reads(
            state: &crate::shared::SharedState<'_>,
            port: api::PortId,
            control: StripControl,
        ) -> bool {
            let ports = state.ports().lock();
            let port = &ports[&port];

            match control {
                StripControl::SoloSafe => port.state.solo_safe,
                StripControl::Analyze => port.analyze,
                StripControl::Monitor => port.monitor,
                StripControl::Record => port.record,
                StripControl::Polarity { channel } => port.polarity.inverted(channel),
                other => unreachable!("{other:?} is not one of the five"),
            }
        }

        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        // **Two ports, because two of the five are only carried by one
        // direction**: a monitor is an output's and a polarity is an input's,
        // and each setter refuses the other. Running all five against one port
        // would be testing four of them and asserting a fifth that could never
        // have moved.
        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let input = *state.ports().lock().keys().next().unwrap();

        state.add_port(api::Direction::Output, api::Kind::Mono, api::Signal::Audio);
        let output = *state
            .ports()
            .lock()
            .keys()
            .find(|&&id| id != input)
            .unwrap();

        // The control port every message below arrives on, which is what a
        // mapping names. A port rather than an identifier picked out of the
        // air: a message is attributed by where it came in.
        let device = crate::shared::midi_testing::deaf_controller(&state, api::MidiProtocol::Raw).0;

        // **Polarity is missing from this list on purpose.** Its read side is
        // fixed with the rest and is covered by the test below, but a polarity
        // mapping cannot be pressed at all: `MidiMapping::encode` writes the
        // control and `MidiMapping::decode` cannot read it back, so
        // `midi_mappings` silently drops the row and the mapping never exists.
        // That is a fault in the stored form rather than in this file, and
        // driving it from here would test the encoding rather than the toggle.
        let switches = [
            (StripControl::SoloSafe, api::Direction::Input, input),
            (StripControl::Analyze, api::Direction::Input, input),
            (StripControl::Record, api::Direction::Input, input),
            (StripControl::Monitor, api::Direction::Output, output),
        ];

        for (index, (control, direction, port)) in switches.into_iter().enumerate() {
            let strip = ControlStrip::Port { direction, port };
            // A note of its own for each, so that five live mappings on one
            // device do not answer each other's presses.
            let note = 60 + index as u8;

            // Learned from a note, which is what makes the mapping a Toggle;
            // see `write_mapping`. The learning message does not also move it.
            state.arm_midi_learn(ControlAddress::Strip { strip, control });
            state.on_controller_message(device, api::MidiProtocol::Raw, &[0x90, note, 96]);

            assert!(
                !reads(&state, port, control),
                "{control:?} did not start off, so nothing below means anything"
            );

            state.on_controller_message(device, api::MidiProtocol::Raw, &[0x90, note, 96]);
            assert!(
                reads(&state, port, control),
                "{control:?} did not switch on"
            );

            // The press the user could not make work. Before the read side told
            // the truth this stayed on, because `current` was pinned at zero and
            // every press computed `Some(1)`.
            state.on_controller_message(device, api::MidiProtocol::Raw, &[0x90, note, 96]);
            assert!(
                !reads(&state, port, control),
                "{control:?} never switched back off"
            );
        }
    }

    /// **Polarity toggles too, and is tested one level down.**
    #[test]
    fn a_polarity_reports_where_the_channel_actually_is() {
        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();
        let strip = ControlStrip::Port {
            direction: api::Direction::Input,
            port,
        };
        let address = ControlAddress::Strip {
            strip,
            control: StripControl::Polarity { channel: 0 },
        };

        assert_eq!(state.control_position(address), Some((0, (0, 1))));

        state.apply_control(address, 1);
        assert_eq!(
            state.control_position(address),
            Some((1, (0, 1))),
            "an inverted channel still reported itself as flat, which is what \
             made every press a press to one"
        );

        state.apply_control(address, 0);
        assert_eq!(state.control_position(address), Some((0, (0, 1))));
    }

    /// **A switch a target does not carry answers nothing, rather than zero.**
    #[test]
    fn a_switch_the_target_does_not_carry_reports_nothing() {
        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();
        let strip = ControlStrip::Port {
            direction: api::Direction::Input,
            port,
        };

        assert!(
            state
                .control_position(ControlAddress::Strip {
                    strip,
                    control: StripControl::Monitor
                })
                .is_none(),
            "an input has no monitor to be off"
        );

        // And one that is carried still answers, so the check above is about
        // the target rather than about the switch having stopped working.
        assert_eq!(
            state.control_position(ControlAddress::Strip {
                strip,
                control: StripControl::SoloSafe
            }),
            Some((0, (0, 1)))
        );
    }
}
