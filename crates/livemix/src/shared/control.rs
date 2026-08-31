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

use api::{
    ChainHost, ChannelMap, ControlAddress, ControlTarget, Direction, GlobalControl, PluginControl,
    PortId, RouteAddress, Sidechain, StripControl, TrackControl, TrackTarget, crossing,
};

use super::SharedState;

// **There is no `FADER_STEPS` here any more, and that is the point.** A local
// constant of 1000 sat beside `api::fader::FADER_STEPS` -- which is a *table of
// curve points*, not a count -- and the collision is most of how a strip's gain
// came to be read on a scale of its own whose top was unity rather than the top
// of the travel; see `gain_at`. `api::fader::FADER_MAX` is the top of a fader,
// and it is the only name for it.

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
        let (strip, control) = match address {
            ControlAddress::Global { control } => return self.global_position(control),
            ControlAddress::Track { track, control } => {
                let tracks = self.tracks().lock();
                let state = tracks.get(&track)?.state;

                return Some(match control {
                    TrackControl::Arm => (i32::from(state.armed), (0, 1)),
                    TrackControl::Mute => (i32::from(state.muted), (0, 1)),
                    TrackControl::Solo => (i32::from(state.soloed), (0, 1)),
                    // A lane's own trim, on the travel the knob beside it is
                    // drawn on -- the decibel table in `api::fader`, which a
                    // strip's fader now rides too.
                    TrackControl::Gain => (
                        api::fader::from_gain(state.gain, api::fader::FADER_STEPS) as i32,
                        (0, api::fader::FADER_MAX as i32),
                    ),
                });
            }
            ControlAddress::Plugin {
                host,
                plugin,
                control: PluginControl::Enabled,
            } => {
                let plugins = self.plugins().lock();
                let chain = plugins.get(&host)?;
                let plugin = chain.iter().find(|p| p.id == plugin)?;

                return Some((i32::from(plugin.enabled), (0, 1)));
            }
            // A crossing is on or it is not, whichever of the six kinds it is.
            ControlAddress::Route { route } => {
                return Some((i32::from(self.route_on(route)?), (0, 1)));
            }
            ControlAddress::Strip { strip, control } => (strip, control),
            // See `apply_control`: a plugin parameter's range is a fact about
            // its descriptor, and the descriptor tables are the browser's.
            ControlAddress::Param { .. } => return None,
        };

        let target = strip.target();
        let fader = self.fader_of(target)?;

        Some(match control {
            StripControl::Gain => (position_of(fader.gain), (0, api::fader::FADER_MAX as i32)),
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

    /// Where a control of the desk itself is, and how far it travels.
    ///
    /// **The transport reads its lit state and acts on the way down.** Reading
    /// it is what makes a `Toggle` mapping behave: play pressed while stopped
    /// sees a zero and asks for a one, and pressed while already rolling sees a
    /// one, asks for a zero and is ignored - which is exactly what the desk
    /// already does with play while rolling. Record is the exception and says
    /// why at [`Self::apply_global`].
    fn global_position(&self, control: GlobalControl) -> Option<(i32, (i32, i32))> {
        let transport = self.transport().load();

        Some(match control {
            // A panic is a press rather than a place, and so is a rewind. Read
            // as off, which is what a button on a controller does with it
            // either way: a momentary one ignores what is reported, and a
            // toggle flips away from it and fires.
            GlobalControl::MidiPanic | GlobalControl::Rewind => (0, (0, 1)),
            GlobalControl::Play => (i32::from(transport.playing), (0, 1)),
            GlobalControl::Stop => (i32::from(!transport.playing), (0, 1)),
            GlobalControl::Record => (i32::from(transport.armed), (0, 1)),
            GlobalControl::ReturnOnStop => (i32::from(self.tracks_config().return_on_stop), (0, 1)),
        })
    }

    /// Work a control of the desk itself.
    fn apply_global(&self, control: GlobalControl, position: i32) {
        let on = position != 0;

        match control {
            // On the way down and not on the way back up. A pad sends a note-on
            // and then a note-off, and a panic fired twice a press would be one
            // of them arriving after whatever the first one was reaching for had
            // been put right.
            GlobalControl::MidiPanic => {
                if on {
                    self.midi_panic();
                }
            }
            GlobalControl::Play => {
                if on {
                    self.set_transport(api::TransportCommand::Play);
                }
            }
            GlobalControl::Stop => {
                if on {
                    self.set_transport(api::TransportCommand::Stop);
                }
            }
            GlobalControl::Rewind => {
                if on {
                    self.set_transport(api::TransportCommand::Seek { position: 0 });
                }
            }
            // **Asked for a state, not a press**, because the command is itself
            // a flip: firing it only on the way down would arm from a toggle
            // and then never disarm, the toggle having asked for a zero and
            // been ignored. So it is issued exactly when the arm disagrees with
            // what was asked for, which is right for a toggle, a momentary
            // button and a fader alike.
            GlobalControl::Record => {
                if self.transport().load().armed != on {
                    self.set_transport(api::TransportCommand::Record);
                }
            }
            GlobalControl::ReturnOnStop => {
                let mut config = self.tracks_config();

                if config.return_on_stop == on {
                    return;
                }

                config.return_on_stop = on;

                if let Some(payload) = config.encode() {
                    self.set_config(api::TracksConfig::KEY, payload);
                }
            }
        }
    }

    /// Whether one crossing of the routing matrix is carrying anything.
    fn route_on(&self, route: RouteAddress) -> Option<bool> {
        if let RouteAddress::Link { row, port, channel } = route {
            return Some(self.crossing(row, port, channel)?.is_on());
        }

        let (map, widths) = self.route_delivery(route)?;
        let (from, to) = route.channels();

        Some(map.covers(from, to, widths))
    }

    /// Work one crossing of the routing matrix, on or off.
    ///
    /// The five assignment crossings write the same map a press writes, through
    /// `ChannelMap`'s own arithmetic. A crossing with the machine is a rule
    /// rather than an assignment, so it goes the way a press on it goes; see
    /// [`api::crossing`].
    fn apply_route(&self, route: RouteAddress, on: bool) {
        if let RouteAddress::Link { row, port, channel } = route {
            // Nothing to do where it already says what was asked for. A press
            // is a flip and a mapping is a state, so the flip is issued only on
            // the disagreement -- the same rule the record arm above follows.
            let Some(held) = self.crossing(row, port, channel) else {
                return;
            };

            if held.is_on() == on {
                return;
            }

            self.flip_crossing(row, port, channel);
            return;
        }

        let Some((map, widths)) = self.route_delivery(route) else {
            return;
        };

        let (from, to) = route.channels();

        if map.covers(from, to, widths) == on {
            return;
        }

        let channels = map.toggled(from, to, widths);

        match route {
            RouteAddress::Send { bus, port, .. } => {
                self.set_bus_input_channels(bus, port, channels)
            }
            RouteAddress::Deliver { bus, port, .. } => {
                self.set_bus_output_channels(bus, port, channels)
            }
            RouteAddress::Direct { source, port, .. } => {
                self.set_port_output_channels(source, port, channels)
            }
            RouteAddress::Key {
                host, plugin, port, ..
            } => {
                let insertion = self
                    .plugins()
                    .lock()
                    .get(&host)
                    .and_then(|c| c.iter().find(|p| p.id == plugin))
                    .map(|p| p.sidechain.insertion);

                let Some(insertion) = insertion else {
                    return;
                };

                // Unticking the last cell is how a key is broken, exactly as it
                // is for every other route here. Asked of the *resolved* map:
                // `AUTO` has no bits set and is the natural fold, so an
                // unresolved one reads as silence and would break the key the
                // press had just made.
                let sidechain = if channels
                    .resolve(widths.0, widths.1)
                    .is_empty(widths.0, widths.1)
                {
                    Sidechain::NONE
                } else {
                    Sidechain::new(port, insertion, channels)
                };

                self.set_plugin_sidechain(host, plugin, sidechain)
            }
            RouteAddress::Tap {
                host,
                plugin,
                output,
                port,
                ..
            } => self.set_plugin_tap(host, plugin, output, port, channels),
            RouteAddress::Link { .. } => {}
        }
    }

    /// What one assignment crossing is delivering now, and the two widths its
    /// map runs between.
    fn route_delivery(&self, route: RouteAddress) -> Option<(ChannelMap, (usize, usize))> {
        match route {
            RouteAddress::Send { bus, port, .. } => {
                let ports = self.ports().lock();
                let buses = self.buses().lock();

                let (port, bus) = (ports.get(&port)?, buses.get(&bus)?);
                let widths = (port.kind.channels(), bus.kind.channels());

                let map = match bus.inputs.get(&port.id) {
                    Some(input) if input.enabled => input.channels.resolve(widths.0, widths.1),
                    _ => ChannelMap::NONE,
                };

                Some((map, widths))
            }
            RouteAddress::Deliver { bus, port, .. } => {
                let ports = self.ports().lock();
                let buses = self.buses().lock();

                let (bus, port) = (buses.get(&bus)?, ports.get(&port)?);
                let widths = (bus.kind.channels(), port.kind.channels());

                let map = match bus.outputs.get(&port.id) {
                    Some(output) => output.channels.resolve(widths.0, widths.1),
                    None => ChannelMap::NONE,
                };

                Some((map, widths))
            }
            RouteAddress::Direct { source, port, .. } => {
                let ports = self.ports().lock();

                let (source, port) = (ports.get(&source)?, ports.get(&port)?);
                let widths = (source.kind.channels(), port.kind.channels());

                let map = match source.outputs.get(&port.id) {
                    Some(output) => output.channels.resolve(widths.0, widths.1),
                    None => ChannelMap::NONE,
                };

                Some((map, widths))
            }
            RouteAddress::Key {
                host, plugin, port, ..
            } => {
                let width = self.chain_width(host)?;
                let source = self.ports().lock().get(&port)?.kind.channels();
                let widths = (source, width);

                let plugins = self.plugins().lock();
                let plugin = plugins.get(&host)?.iter().find(|p| p.id == plugin)?;

                // A detector reads one port, so a crossing on any other port is
                // simply off rather than a map with nothing set.
                let map = if plugin.sidechain.port == port {
                    plugin.sidechain.channels.resolve(widths.0, widths.1)
                } else {
                    ChannelMap::NONE
                };

                Some((map, widths))
            }
            RouteAddress::Tap {
                host,
                plugin,
                output,
                port,
                ..
            } => {
                let width = self.chain_width(host)?;
                let destination = self.ports().lock().get(&port)?.kind.channels();
                let widths = (width, destination);

                let plugins = self.plugins().lock();
                let plugin = plugins.get(&host)?.iter().find(|p| p.id == plugin)?;

                let map = match plugin
                    .taps
                    .iter()
                    .find(|tap| tap.output == output && tap.port == port)
                {
                    Some(tap) => tap.channels.resolve(widths.0, widths.1),
                    None => ChannelMap::NONE,
                };

                Some((map, widths))
            }
            // Answered before this is reached; see `route_on`.
            RouteAddress::Link { .. } => None,
        }
    }

    /// How wide the signal running through one chain is, which is the width of
    /// the strip hosting it.
    fn chain_width(&self, host: ChainHost) -> Option<usize> {
        Some(match host {
            ChainHost::Port { id } => self.ports().lock().get(&id)?.kind.channels(),
            ChainHost::Bus { id } => self.buses().lock().get(&id)?.kind.channels(),
        })
    }

    /// What one crossing with the machine is holding.
    fn crossing(
        &self,
        row: api::Endpoints,
        port: PortId,
        channel: Option<u32>,
    ) -> Option<crossing::Linked> {
        let direction = self.ports().lock().get(&port)?.direction;
        let channels = self.ports().lock().get(&port)?.kind.channels();

        let graph_ports = self.graph_ports().lock();
        let graph_nodes = self.graph_nodes().lock();
        let endpoints = crossing::endpoints(&graph_ports, &graph_nodes, row, direction);

        if endpoints.is_empty() {
            return None;
        }

        let links = self.graph_links().lock();
        let links = ordered_links(&links);
        let foreign = self.foreign_links().lock();

        Some(crossing::cell_over(
            &links,
            &|port, channel, id| {
                foreign
                    .iter()
                    .any(|f| f.port == port && f.channel == channel && f.peer == id)
            },
            &endpoints,
            port,
            channel,
            channels,
        ))
    }

    /// Press one crossing with the machine, whichever of the three things that
    /// turns out to mean.
    fn flip_crossing(&self, row: api::Endpoints, port: PortId, channel: Option<u32>) {
        let Some(direction) = self.ports().lock().get(&port).map(|p| p.direction) else {
            return;
        };

        let channels = self
            .ports()
            .lock()
            .get(&port)
            .map_or(1, |p| p.kind.channels());

        let acted = {
            let graph_ports = self.graph_ports().lock();
            let graph_nodes = self.graph_nodes().lock();
            let endpoints = crossing::endpoints(&graph_ports, &graph_nodes, row, direction);

            let links = self.graph_links().lock();
            let links = ordered_links(&links);
            let foreign = self.foreign_links().lock();

            crossing::action(
                &endpoints,
                &links,
                &|port, channel, id| {
                    foreign
                        .iter()
                        .any(|f| f.port == port && f.channel == channel && f.peer == id)
                },
                port,
                channel,
                channels,
            )
        };

        match acted {
            Some(crossing::Action::Remove(ids)) => {
                for id in ids {
                    self.remove_graph_link(id);
                }
            }
            Some(crossing::Action::Add(writes)) => {
                for (rule, channel) in writes {
                    self.add_graph_link(port, channel, rule);
                }
            }
            // The rule that made this connection names other ports too, so it is
            // not undone by unticking one of them. There is no window to open
            // from here, so a mapping aimed at one simply does nothing - which
            // is what the matrix does too, short of the window it opens.
            Some(crossing::Action::Show(_)) | None => {}
        }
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
        let (strip, control) = match address {
            ControlAddress::Global { control } => return self.apply_global(control, position),
            ControlAddress::Track { track, control } => {
                let Some(state) = self.tracks().lock().get(&track).map(|t| t.state) else {
                    return;
                };

                let on = position != 0;

                return match control {
                    TrackControl::Arm => self.set_track_arm(track, on),
                    // The three ride together in one setter, so each of them is
                    // "the other two as they are, and this one moved".
                    TrackControl::Mute => self.set_track_state(track, state.gain, on, state.soloed),
                    TrackControl::Solo => self.set_track_state(track, state.gain, state.muted, on),
                    TrackControl::Gain => {
                        let knob = position.clamp(0, api::fader::FADER_MAX as i32) as u32;
                        let gain = api::fader::to_gain(knob, api::fader::FADER_STEPS);
                        self.set_track_state(track, gain, state.muted, state.soloed)
                    }
                };
            }
            ControlAddress::Plugin {
                host,
                plugin,
                control: PluginControl::Enabled,
            } => return self.set_plugin_enabled(host, plugin, position != 0),
            ControlAddress::Route { route } => return self.apply_route(route, position != 0),
            ControlAddress::Strip { strip, control } => (strip, control),
            // A plugin parameter is not resolvable here yet: what a key means is
            // a fact about the plugin's *descriptor*, and the descriptor tables
            // live in the browser. See the module docs.
            ControlAddress::Param { .. } => return,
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

/// The links, in the order `api::crossing` requires: by identifier, so that the
/// server and the browser resolve a crossing to the same link.
fn ordered_links(
    links: &std::collections::HashMap<api::GraphLinkId, super::GraphLink>,
) -> Vec<crossing::Link<'_>> {
    let mut out = links
        .iter()
        .map(|(&id, gl)| crossing::Link {
            id,
            port: gl.port,
            channel: gl.channel,
            rule: &gl.rule,
        })
        .collect::<Vec<_>>();

    out.sort_by_key(|link| link.id);
    out
}

/// The decibels a linear gain is, for tests that care where a fader ended up.
#[cfg(test)]
fn db_of(gain: f32) -> f32 {
    20.0 * gain.log10()
}

/// A fader position as a linear gain.
///
/// **The desk's own fader law, which is the one the fader is drawn with.** This
/// was `(position / 1000)²` and its inverse, a curve of its own whose top --
/// position 1000 -- is a gain of exactly 1.0, or 0 dBFS. A strip's fader travels
/// to +10 dB, so on that curve there was no position meaning the top of it and a
/// mapping could not ask for one however wide its range: a fader that visibly
/// went further than anything could drive it, topping out a truncation under
/// unity at -0.1 dB.
///
/// A track's gain a few lines up never had this, because it was already asking
/// `api::fader`. Both ask it now.
fn gain_at(position: i32) -> f32 {
    let knob = position.clamp(0, api::fader::FADER_MAX as i32) as u32;
    api::fader::to_gain(knob, api::fader::FADER_STEPS)
}

/// The inverse of [`gain_at`]: where a linear gain sits on the travel.
fn position_of(gain: f32) -> i32 {
    api::fader::from_gain(gain, api::fader::FADER_STEPS) as i32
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
    use api::{ControlAddress, ControlStrip, GlobalControl, StripControl, TrackControl};

    use crate::config::Config;
    use crate::shared::Shared;

    /// **A mapping reaches the whole of a strip fader's travel**, which is to
    /// say the top of it is +10 dB and not unity.
    ///
    /// Reported as "you can't map the full range of the fader in MCU mode -- it
    /// tops out at -0.1dBFS". It was not MCU's: a strip's gain was read on a
    /// curve of its own, `(position / 1000)²`, whose top is a gain of exactly
    /// 1.0. There was no position on it meaning +10 dB, so no mapping of any
    /// width could ask for one, and truncation just under unity is where the
    /// -0.1 came from.
    ///
    /// **Both widths, because the report blamed the wide one.** A 7-bit
    /// controller and a 14-bit MCU fader must land in the same place at the same
    /// fraction of their travel; running only one of them would leave the
    /// accusation untested.
    #[test]
    fn a_mapping_reaches_the_top_of_a_strip_fader() {
        use api::midi_binding::apply_wide;
        use api::{Grip, MidiMode, Takeover};

        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();

        let gain = ControlAddress::Strip {
            strip: ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: StripControl::Gain,
        };

        let (_, span) = state.control_position(gain).expect("the fader is there");

        // 127 for a raw controller, 16383 for an MCU fader.
        for full in [127, 16383] {
            let top = apply_wide(
                MidiMode::Absolute,
                Takeover::Now,
                Grip::Held,
                full,
                full,
                0,
                span,
            )
            .position
            .expect("a fader pushed to the top moves");

            state.apply_control(gain, top);
            let held = super::db_of(state.fader_of(gain.target().unwrap()).unwrap().gain);

            assert!(
                held > 9.0,
                "a {full}-step mapping at full reached {held:.2} dB, not the top of the travel"
            );

            // And the other end is silence, so this is a travel and not an
            // offset.
            let bottom = apply_wide(
                MidiMode::Absolute,
                Takeover::Now,
                Grip::Held,
                0,
                full,
                top,
                span,
            )
            .position
            .expect("a fader pulled down moves");

            state.apply_control(gain, bottom);
            let held = state.fader_of(gain.target().unwrap()).unwrap().gain;
            assert_eq!(
                held, 0.0,
                "a {full}-step mapping at zero did not reach silence"
            );
        }
    }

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

        // **Full travel, which is +10 dB and not unity.** This asserted 1.0
        // while a strip's gain rode a curve of its own topping out at exactly
        // unity -- which is the fault that made a mapping unable to reach the
        // top of a fader at all; see `gain_at`.
        state.apply_control(
            ControlAddress::Strip {
                strip: target,
                control: StripControl::Gain,
            },
            api::fader::FADER_MAX as i32,
        );
        assert!(
            (super::db_of(state.ports().lock()[&port].state.gain) - 10.0).abs() < 0.05,
            "the top of the travel is +10 dB"
        );

        // And unity is where the fader law says it is, part way up rather than
        // at the end.
        state.apply_control(
            ControlAddress::Strip {
                strip: target,
                control: StripControl::Gain,
            },
            api::fader::FADER_UNITY as i32,
        );
        assert!(
            (state.ports().lock()[&port].state.gain - 1.0).abs() < 0.01,
            "unity sits at FADER_UNITY"
        );

        // Half way up. **What the gain is there is the fader law's business and
        // not this test's** -- the curve is a table in `api::fader` and may be
        // retuned -- so this asks only that a MIDI fader lands exactly where the
        // one on screen would, which is the property that matters.
        state.apply_control(
            ControlAddress::Strip {
                strip: target,
                control: StripControl::Gain,
            },
            500,
        );
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            api::fader::to_gain(500, api::fader::FADER_STEPS),
            "a MIDI fader half way up is not where the screen's is"
        );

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
        assert_eq!(
            held.gain,
            api::fader::to_gain(500, api::fader::FADER_STEPS),
            "the mute restated a stale gain"
        );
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
        assert_eq!(held.gain, api::fader::to_gain(500, api::fader::FADER_STEPS));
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
            crate::shared::midi_testing::settle_learn(&state);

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

    /// **The transport answers to an address**, which is the whole point of it
    /// being one: play, stop and the arm are what somebody reaches for without
    /// looking.
    #[test]
    fn the_transport_answers_to_an_address() {
        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let at = |control| ControlAddress::Global { control };

        // Stopped: play is dark and stop is lit, which is what a controller
        // with lamps on both is told.
        assert_eq!(
            state.control_position(at(GlobalControl::Play)),
            Some((0, (0, 1)))
        );
        assert_eq!(
            state.control_position(at(GlobalControl::Stop)),
            Some((1, (0, 1)))
        );

        state.apply_control(at(GlobalControl::Play), 1);
        assert!(state.transport().load().playing);
        assert_eq!(
            state.control_position(at(GlobalControl::Play)),
            Some((1, (0, 1)))
        );

        // A release is not a second press, so it does not stop what the press
        // started.
        state.apply_control(at(GlobalControl::Play), 0);
        assert!(state.transport().load().playing);

        state.apply_control(at(GlobalControl::Stop), 1);
        assert!(!state.transport().load().playing);
    }

    /// **The arm is asked for a state rather than pressed**, or a toggle mapping
    /// could arm the desk and never disarm it: the command is itself a flip, so
    /// a toggle asking for a zero and being ignored would be a record button
    /// that only works once.
    #[test]
    fn the_arm_can_be_switched_both_ways() {
        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let record = ControlAddress::Global {
            control: GlobalControl::Record,
        };

        state.apply_control(record, 1);
        assert!(state.transport().load().armed);
        assert_eq!(state.control_position(record), Some((1, (0, 1))));

        state.apply_control(record, 0);
        assert!(
            !state.transport().load().armed,
            "the arm would not come off"
        );
    }

    /// **A lane of the track editor answers to an address**, one control at a
    /// time: the three that ride in one setter must not put the other two back.
    #[test]
    fn a_lane_moves_one_control_without_disturbing_the_others() {
        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();

        let track = state
            .add_track(
                Some(api::TrackTarget::Port { id: port }),
                api::Insertion::PostFader,
            )
            .unwrap();

        let at = |control| ControlAddress::Track { track, control };

        state.apply_control(at(TrackControl::Gain), 500);
        state.apply_control(at(TrackControl::Mute), 1);
        state.apply_control(at(TrackControl::Arm), 1);

        let held = state.tracks().lock()[&track].state;
        assert!(held.muted);
        assert!(held.armed);
        assert!(!held.soloed);
        assert_eq!(
            api::fader::from_gain(held.gain, api::fader::FADER_STEPS),
            500,
            "the mute restated a stale gain"
        );

        assert_eq!(
            state.control_position(at(TrackControl::Mute)),
            Some((1, (0, 1)))
        );
        assert_eq!(
            state.control_position(at(TrackControl::Gain)),
            Some((500, (0, api::fader::FADER_MAX as i32)))
        );
    }

    /// **An effect is bypassed by address**, which is what makes the power
    /// button on a chain slot learnable.
    #[test]
    fn an_effect_is_engaged_and_bypassed_by_address() {
        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();
        let host = api::ChainHost::Port { id: port };

        state.add_plugin(host, api::PluginKind::Eq, api::Insertion::PostFader, 0);
        let plugin = state.plugins().lock()[&host][0].id;

        let at = ControlAddress::Plugin {
            host,
            plugin,
            control: api::PluginControl::Enabled,
        };

        // A fresh effect is engaged, so the first press is the bypass.
        assert_eq!(state.control_position(at), Some((1, (0, 1))));

        state.apply_control(at, 0);
        assert_eq!(state.control_position(at), Some((0, (0, 1))));

        state.apply_control(at, 1);
        assert_eq!(state.control_position(at), Some((1, (0, 1))));
    }

    /// **A crossing of the routing matrix answers to an address**, and reads
    /// back as on afterwards -- which is the pair that makes a `Toggle` mapping
    /// work, since a toggle asks what the control is before it decides.
    #[test]
    fn a_crossing_is_made_and_broken_by_address() {
        let config = Config::new();
        let shared = Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Stereo, api::Signal::Audio);
        let port = *state.ports().lock().keys().next().unwrap();

        state.add_bus(api::Kind::Stereo, api::Signal::Audio);
        let bus = *state.buses().lock().keys().next().unwrap();

        // The whole of the strip against the whole of the bus, which is the
        // crossing somebody presses before opening either end out.
        let at = ControlAddress::Route {
            route: api::RouteAddress::Send {
                bus,
                port,
                from: None,
                to: None,
            },
        };

        state.apply_control(at, 1);
        assert_eq!(state.control_position(at), Some((1, (0, 1))));

        state.apply_control(at, 0);
        assert_eq!(state.control_position(at), Some((0, (0, 1))));
    }

    /// **A mapping narrowed to part of a control's travel reaches only that
    /// part.** The whole of the point of a range: a fader given the top of the
    /// travel puts full scale at the top of the hardware rather than at unity.
    #[test]
    fn a_range_narrows_what_a_message_can_reach() {
        use api::{MidiRange, Takeover, midi_binding};

        let span = (0, 1000);
        let range = MidiRange {
            low: 250,
            high: 750,
        };

        let at = |value| {
            midi_binding::apply(
                api::MidiMode::Absolute,
                Takeover::Now,
                api::Grip::default(),
                value,
                0,
                range.within(span),
            )
            .position
        };

        assert_eq!(
            at(0),
            Some(250),
            "the bottom of the hardware is the low end"
        );
        assert_eq!(
            at(127),
            Some(750),
            "the top of the hardware is the high end"
        );

        // And a mapping with no range still reaches everything.
        assert_eq!(MidiRange::whole(span).within(span), span);
        assert!(!MidiRange::whole(span).narrows(span));
        assert!(range.narrows(span));
    }
}
