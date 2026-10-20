//! Moving a control the server was only told the *name* of.

use api::{
    ChainHost, ChannelMap, ConfigKey, ControlAddress, ControlTarget, Direction, GlobalControl,
    Insertion, PluginControl, PluginKey, PluginKind, PortId, RouteAddress, StripControl, TapTarget,
    TrackControl, TrackTarget, crossing,
};

use super::SharedState;

/// Trim runs over the api's supported range, in tenths of a decibel.
const TRIM_PER_DB: f32 = 10.0;
const TRIM_MIN: i32 = (api::MIN_TRIM_DB * TRIM_PER_DB) as i32;
const TRIM_MAX: i32 = (api::MAX_TRIM_DB * TRIM_PER_DB) as i32;

/// An output gain runs the same travel the api gives a trim, in the same
/// tenths of a decibel, so one knob serves both ends of the desk.
const OUTPUT_GAIN_MIN: i32 = (api::MIN_TRIM_DB * TRIM_PER_DB) as i32;
const OUTPUT_GAIN_MAX: i32 = (api::MAX_TRIM_DB * TRIM_PER_DB) as i32;

/// Balance runs from hard left to hard right in a hundred steps each way.
const BALANCE_MIN: i32 = -100;
const BALANCE_MAX: i32 = 100;

/// The parameter a key names on one kind of effect.
pub(super) fn param_of(kind: PluginKind, key: ConfigKey) -> Option<&'static dsp::ParamDesc> {
    dsp::descriptor(kind)
        .params
        .iter()
        .find(|param| key.matches(param.key))
}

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
            ControlAddress::Route { route } => {
                return Some((i32::from(self.route_on(route)?), (0, 1)));
            }
            ControlAddress::Strip { strip, control } => (strip, control),
            ControlAddress::Param { host, plugin, key } => {
                let plugins = self.plugins().lock();
                let plugin = plugins.get(&host)?.iter().find(|p| p.id == plugin)?;
                let param = param_of(plugin.kind, key)?;
                let value = plugin
                    .setting(&key)
                    .map_or(param.default_f32(), |value| param.decode(value));

                return Some((
                    dsp::travel::position_of(param, value),
                    (0, dsp::travel::steps(param)),
                ));
            }
        };

        let target = strip.target();
        let fader = self.fader_of(target)?;

        Some(match control {
            StripControl::Gain => (position_of(fader.gain), (0, api::fader::FADER_MAX as i32)),
            StripControl::Mute => (i32::from(fader.mute), (0, 1)),
            StripControl::Solo => (i32::from(fader.solo), (0, 1)),
            StripControl::Analyze => {
                let analyze = match target {
                    ControlTarget::Port { id } => self.ports().lock().get(&id)?.analyze,
                    ControlTarget::Bus { id } => self.buses().lock().get(&id)?.analyze,
                    ControlTarget::BusInput { bus, port } => {
                        self.buses().lock().get(&bus)?.inputs.get(&port)?.analyze
                    }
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

                if port.direction != Direction::Output {
                    return None;
                }

                (i32::from(port.monitor), (0, 1))
            }
            StripControl::Record => {
                let record = match target {
                    ControlTarget::Port { id } => self.ports().lock().get(&id)?.record,
                    ControlTarget::Bus { id } => self.buses().lock().get(&id)?.record,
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
            StripControl::OutputGain => {
                let ControlTarget::Port { id } = target else {
                    return None;
                };

                let ports = self.ports().lock();
                let port = ports.get(&id)?;

                if port.direction != Direction::Output {
                    return None;
                }

                (
                    gain_to_trim(port.output_gain),
                    (OUTPUT_GAIN_MIN, OUTPUT_GAIN_MAX),
                )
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
            StripControl::Tap => return None,
        })
    }

    /// Where a control of the desk itself is, and how far it travels.
    fn global_position(&self, control: GlobalControl) -> Option<(i32, (i32, i32))> {
        let transport = self.transport().load();

        Some(match control {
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

    /// Why the routing matrix never offers this crossing, if it does not:
    /// [`RouteAddress::void`] asked of what this desk holds.
    pub(crate) fn route_void(&self, route: RouteAddress) -> Option<api::RouteVoid> {
        route.void(&Facts(self))
    }

    /// Whether one crossing of the routing matrix is carrying anything. A
    /// crossing the matrix voids has no position, so nothing reads or maps it.
    fn route_on(&self, route: RouteAddress) -> Option<bool> {
        if self.route_void(route).is_some() {
            return None;
        }

        if let RouteAddress::Link { row, port, channel } = route {
            return Some(self.crossing(row, port, channel)?.is_on());
        }

        let (map, widths) = self.route_delivery(route)?;
        let (from, to) = route.channels();

        Some(map.covers(from, to, widths))
    }

    /// Work one crossing of the routing matrix, on or off. One the matrix
    /// voids is refused, however its address arrived.
    fn apply_route(&self, route: RouteAddress, on: bool) {
        if let Some(void) = self.route_void(route) {
            tracing::debug!(%route, %void, "Refused a crossing the matrix voids");
            return;
        }

        if let RouteAddress::Link { row, port, channel } = route {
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

        let channels = if from.is_none() && to.is_none() {
            if on {
                ChannelMap::AUTO
            } else {
                ChannelMap::NONE
            }
        } else {
            map.toggled(from, to, widths)
        };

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
                host,
                plugin,
                input,
                port,
                ..
            } => {
                let insertion = self
                    .plugins()
                    .lock()
                    .get(&host)
                    .and_then(|c| c.iter().find(|p| p.id == plugin))
                    .map(|p| {
                        p.keys
                            .iter()
                            .find(|key| key.input == input)
                            .map_or(Insertion::PostFader, |key| key.insertion)
                    });

                let Some(insertion) = insertion else {
                    return;
                };

                let key = if channels
                    .resolve(widths.0, widths.1)
                    .is_empty(widths.0, widths.1)
                {
                    PluginKey::new(input, PortId::EMPTY, insertion, channels)
                } else {
                    PluginKey::new(input, port, insertion, channels)
                };

                self.set_plugin_key(host, plugin, key)
            }
            RouteAddress::Tap {
                host,
                plugin,
                output,
                target,
                ..
            } => self.set_plugin_tap(host, plugin, output, target, channels),
            RouteAddress::Chain {
                host,
                plugin,
                side,
                index,
                ..
            } => {
                let joined = !channels
                    .resolve(widths.0, widths.1)
                    .is_empty(widths.0, widths.1);

                self.set_plugin_chain_crossing(host, plugin, side, index, joined, channels)
            }
            RouteAddress::Feed {
                host,
                source,
                output,
                plugin,
                input,
                ..
            } => {
                let key = if channels
                    .resolve(widths.0, widths.1)
                    .is_empty(widths.0, widths.1)
                {
                    PluginKey::new(input, PortId::EMPTY, Insertion::PostFader, channels)
                } else {
                    PluginKey::from_output(input, source, output, channels)
                };

                self.set_plugin_key(host, plugin, key)
            }
            RouteAddress::Link { .. } => {}
        }
    }

    /// What one assignment crossing is delivering now, and the two widths its
    /// map runs between.
    pub(super) fn route_delivery(
        &self,
        route: RouteAddress,
    ) -> Option<(ChannelMap, (usize, usize))> {
        match route {
            RouteAddress::Send { bus, port, .. } => {
                let ports = self.ports().lock();
                let buses = self.buses().lock();

                let (port, bus) = (ports.get(&port)?, buses.get(&bus)?);
                let widths = (port.kind.channels().max(1), bus.kind.channels().max(1));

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
                let widths = (bus.kind.channels().max(1), port.kind.channels().max(1));

                let map = match bus.outputs.get(&port.id) {
                    Some(output) => output.channels.resolve(widths.0, widths.1),
                    None => ChannelMap::NONE,
                };

                Some((map, widths))
            }
            RouteAddress::Direct { source, port, .. } => {
                let ports = self.ports().lock();

                let (source, port) = (ports.get(&source)?, ports.get(&port)?);
                let widths = (source.kind.channels().max(1), port.kind.channels().max(1));

                let map = match source.outputs.get(&port.id) {
                    Some(output) => output.channels.resolve(widths.0, widths.1),
                    None => ChannelMap::NONE,
                };

                Some((map, widths))
            }
            RouteAddress::Key {
                host,
                plugin,
                input,
                port,
                ..
            } => {
                let width = self.plugin_width(host, plugin)?;
                let source = self.ports().lock().get(&port)?.kind.channels();
                let widths = (source, width);

                let plugins = self.plugins().lock();
                let plugin = plugins.get(&host)?.iter().find(|p| p.id == plugin)?;

                let map = match plugin
                    .keys
                    .iter()
                    .find(|key| key.input == input && key.port == port)
                {
                    Some(key) => key.channels.resolve(widths.0, widths.1),
                    None => ChannelMap::NONE,
                };

                Some((map, widths))
            }
            RouteAddress::Feed {
                host,
                source,
                output,
                plugin,
                input,
                ..
            } => {
                let widths = (
                    self.plugin_width(host, source)?,
                    self.plugin_width(host, plugin)?,
                );

                let plugins = self.plugins().lock();
                let plugin = plugins.get(&host)?.iter().find(|p| p.id == plugin)?;

                let map = match plugin.keys.iter().find(|key| {
                    key.input == input && key.plugin == source && key.output == Some(output)
                }) {
                    Some(key) => key.channels.resolve(widths.0, widths.1),
                    None => ChannelMap::NONE,
                };

                Some((map, widths))
            }
            RouteAddress::Tap {
                host,
                plugin,
                output,
                target,
                ..
            } => {
                let width = self.plugin_width(host, plugin)?;

                let destination = match target {
                    TapTarget::Port { id } => self.ports().lock().get(&id)?.kind.channels(),
                    TapTarget::Bus { id } => self.buses().lock().get(&id)?.kind.channels(),
                };

                let widths = (width, destination);

                let plugins = self.plugins().lock();
                let plugin = plugins.get(&host)?.iter().find(|p| p.id == plugin)?;

                let map = match plugin
                    .taps
                    .iter()
                    .find(|tap| tap.output == output && tap.to == target)
                {
                    Some(tap) => tap.channels.resolve(widths.0, widths.1),
                    None => ChannelMap::NONE,
                };

                Some((map, widths))
            }
            RouteAddress::Chain {
                host,
                plugin,
                side,
                index,
                ..
            } => {
                let chain = self.chain_width(host)?;
                let width = self.plugin_width(host, plugin)?;

                // The chain stands on the axis the port does not: it is the
                // source of an input and the destination of an output.
                let widths = match side {
                    Direction::Input => (chain, width),
                    Direction::Output => (width, chain),
                };

                let plugins = self.plugins().lock();
                let plugin = plugins.get(&host)?.iter().find(|p| p.id == plugin)?;

                let map = match plugin.ports.joined(side, usize::from(index)) {
                    true => plugin
                        .ports
                        .channels(side, usize::from(index))
                        .resolve(widths.0, widths.1),
                    false => ChannelMap::NONE,
                };

                Some((map, widths))
            }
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

    /// How wide one plugin runs, which is its own width where it has been given
    /// one and the strip's otherwise.
    fn plugin_width(&self, host: ChainHost, plugin: api::PluginId) -> Option<usize> {
        let chain = self.chain_width(host)?;

        let plugins = self.plugins().lock();
        let plugin = plugins.get(&host)?.iter().find(|p| p.id == plugin)?;

        Some(plugin.width.resolve(chain))
    }

    /// What one crossing with the machine is holding.
    fn crossing(
        &self,
        row: api::Endpoints,
        port: PortId,
        channel: Option<u32>,
    ) -> Option<crossing::Linked> {
        let (direction, kind, midi_enabled) = {
            let ports = self.ports().lock();
            let port = ports.get(&port)?;
            (port.direction, port.kind, port.midi_enabled)
        };

        let graph_ports = self.graph_ports().lock();
        let graph_nodes = self.graph_nodes().lock();
        let mut endpoints = crossing::endpoints(&graph_ports, &graph_nodes, row, direction);
        let (channel, channels) = crossing::scope(&mut endpoints, kind, midi_enabled, channel)?;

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
            &graph_ports,
            &endpoints,
            port,
            channel,
            channels,
        ))
    }

    /// Press one crossing with the machine, whichever of the three things that
    /// turns out to mean.
    fn flip_crossing(&self, row: api::Endpoints, port: PortId, channel: Option<u32>) {
        let (direction, kind, midi_enabled) = {
            let ports = self.ports().lock();
            let Some(port) = ports.get(&port) else {
                return;
            };
            (port.direction, port.kind, port.midi_enabled)
        };

        let acted = {
            let graph_ports = self.graph_ports().lock();
            let graph_nodes = self.graph_nodes().lock();
            let mut endpoints = crossing::endpoints(&graph_ports, &graph_nodes, row, direction);
            let Some((channel, channels)) =
                crossing::scope(&mut endpoints, kind, midi_enabled, channel)
            else {
                return;
            };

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
                &graph_ports,
                port,
                channel,
                channels,
                matches!(row, api::Endpoints::Node { .. }),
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
            Some(crossing::Action::AddNode(rule)) => {
                self.add_graph_link_target(
                    port,
                    api::LinkTarget::Node {
                        layout: api::Layout::Auto,
                    },
                    rule,
                );
            }
            Some(crossing::Action::Remap { link, node, toggle }) => {
                self.remap_graph_link(link, node, &toggle);
            }
            Some(crossing::Action::Show(_)) | None => {}
        }
    }

    /// What one target is called, for a controller that has somewhere to write it.
    pub(crate) fn control_name(&self, target: ControlTarget) -> Option<String> {
        Some(match target {
            ControlTarget::Port { id } => self.ports().lock().get(&id)?.name.clone(),
            ControlTarget::Bus { id } => self.buses().lock().get(&id)?.name.clone(),
            ControlTarget::BusInput { port, .. } => self.ports().lock().get(&port)?.name.clone(),
            ControlTarget::Dca { id } => self.dcas().lock().get(&id)?.name.clone(),
        })
    }

    /// What one target is reading, for a controller with a meter to show it on.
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
    pub(super) fn fader_of(&self, target: ControlTarget) -> Option<super::State> {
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
            ControlAddress::Param { host, plugin, key } => {
                let param = {
                    let plugins = self.plugins().lock();

                    let Some(held) = plugins
                        .get(&host)
                        .and_then(|chain| chain.iter().find(|p| p.id == plugin))
                    else {
                        return;
                    };

                    let Some(param) = param_of(held.kind, key) else {
                        return;
                    };

                    param
                };

                let position = position.clamp(0, dsp::travel::steps(param));
                let value = param.encode_setting(dsp::travel::setting_at(param, position));
                return self.set_plugin_setting(host, plugin, param.key, &value);
            }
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
            StripControl::Trim => {
                if let ControlTarget::Port { id } = target {
                    let knob = position.clamp(TRIM_MIN, TRIM_MAX);
                    self.set_port_trim(id, trim_to_gain(knob));
                }
            }
            StripControl::OutputGain => {
                if let ControlTarget::Port { id } = target {
                    let knob = position.clamp(OUTPUT_GAIN_MIN, OUTPUT_GAIN_MAX);
                    self.set_port_output_gain(id, trim_to_gain(knob));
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
                    ControlTarget::Dca { .. } => {}
                }
            }
            StripControl::Polarity { channel } => {
                if let ControlTarget::Port { id } = target {
                    let polarity = {
                        let ports = self.ports().lock();

                        let Some(port) = ports.get(&id) else {
                            return;
                        };

                        port.polarity
                    };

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
                    ControlTarget::BusInput { .. } | ControlTarget::Dca { .. } => return,
                };

                self.set_strip_record(track, position != 0);
            }
            StripControl::Tap => {}
        }
    }
}

/// What [`RouteAddress::void`] asks of the desk, each answer under its own
/// lock.
struct Facts<'a, 'b>(&'a SharedState<'b>);

impl api::RouteFacts for Facts<'_, '_> {
    fn direction(&self, port: PortId) -> Option<Direction> {
        Some(self.0.ports().lock().get(&port)?.direction)
    }

    fn feed_holds(
        &self,
        host: ChainHost,
        source: api::PluginId,
        output: u8,
        plugin: api::PluginId,
    ) -> bool {
        let plugins = self.0.plugins().lock();

        let Some(chain) = plugins.get(&host) else {
            return false;
        };

        api::feed_holds(
            chain,
            plugin,
            api::KeySource::from_output(source, output, ChannelMap::AUTO),
            |p| dsp::descriptor(p.kind).outputs.len(),
        )
    }

    fn notes_input(&self, host: ChainHost, plugin: api::PluginId, input: u8) -> bool {
        let kind = {
            let plugins = self.0.plugins().lock();

            let Some(plugin) = plugins
                .get(&host)
                .and_then(|chain| chain.iter().find(|p| p.id == plugin))
            else {
                return false;
            };

            plugin.kind
        };

        dsp::descriptor(kind)
            .role(usize::from(input))
            .is_some_and(|role| role.is_midi())
    }
}

/// The links, in the order `api::crossing` requires: by identifier, so that the
/// server and the browser resolve a crossing to the same link.
fn ordered_links(
    links: &std::collections::HashMap<api::GraphLinkId, super::GraphLink>,
) -> Vec<crossing::Link<'_>> {
    let mut out = links
        .iter()
        .map(|(&id, gl)| gl.crossing(id))
        .collect::<Vec<_>>();

    out.sort_by_key(|link| link.id);
    out
}

impl SharedState<'_> {
    /// What one control is called where nothing around it says, such as a
    /// line of the tray menu. Plain English: tray text is not localized.
    pub(crate) fn control_label(&self, address: ControlAddress) -> Option<String> {
        Some(match address {
            ControlAddress::Global { control } => String::from(match control {
                GlobalControl::MidiPanic => "MIDI panic",
                GlobalControl::Play => "Play",
                GlobalControl::Stop => "Stop",
                GlobalControl::Record => "Record",
                GlobalControl::Rewind => "Rewind",
                GlobalControl::ReturnOnStop => "Return on stop",
            }),
            ControlAddress::Track { track, control } => {
                let name = self.tracks().lock().get(&track)?.name.clone();

                let word = match control {
                    TrackControl::Arm => "arm",
                    TrackControl::Mute => "mute",
                    TrackControl::Solo => "solo",
                    TrackControl::Gain => "gain",
                };

                format!("{name} {word}")
            }
            ControlAddress::Strip { strip, control } => {
                let name = self.control_name(strip.target())?;

                let word = match control {
                    StripControl::Gain => String::from("fader"),
                    StripControl::Mute => String::from("mute"),
                    StripControl::Solo => String::from("solo"),
                    StripControl::Trim => String::from("trim"),
                    StripControl::OutputGain => String::from("output gain"),
                    StripControl::Balance => String::from("balance"),
                    StripControl::Polarity { channel } => format!("polarity {}", channel + 1),
                    StripControl::Analyze => String::from("analyzer"),
                    StripControl::Tap => String::from("meter tap"),
                    StripControl::Monitor => String::from("monitor"),
                    StripControl::Record => String::from("record arm"),
                };

                format!("{name} {word}")
            }
            ControlAddress::Plugin { host, plugin, .. } => {
                let kind = self.plugin_kind(host, plugin)?;
                format!("{} {}", self.host_name(host)?, words(&kind.to_string()))
            }
            ControlAddress::Param { host, plugin, key } => {
                let kind = self.plugin_kind(host, plugin)?;
                let param = param_of(kind, key)?;

                format!(
                    "{} {} {}",
                    self.host_name(host)?,
                    words(&kind.to_string()),
                    words(param.key).to_lowercase()
                )
            }
            ControlAddress::Route { route } => format!("Route {route}"),
        })
    }

    /// The names of a control's stops, where it is a choice between named
    /// things rather than a travel.
    pub(crate) fn control_choices(&self, address: ControlAddress) -> Option<Vec<String>> {
        let ControlAddress::Param { host, plugin, key } = address else {
            return None;
        };

        let dsp::Unit::Choice(names) = param_of(self.plugin_kind(host, plugin)?, key)?.unit else {
            return None;
        };

        Some(names.iter().map(|name| words(name)).collect())
    }

    /// What a control at `position` reads as, in the units it is set in.
    pub(crate) fn control_reading(&self, address: ControlAddress, position: i32) -> String {
        let decibels = |db: f32| {
            if db <= api::fader::FADER_SILENCE_DB {
                String::from("-inf dB")
            } else {
                format!("{db:.1} dB")
            }
        };

        match address {
            ControlAddress::Strip {
                control: StripControl::Gain,
                ..
            }
            | ControlAddress::Track {
                control: TrackControl::Gain,
                ..
            } => decibels(20.0 * gain_at(position).log10()),
            ControlAddress::Strip {
                control: StripControl::Trim | StripControl::OutputGain,
                ..
            } => decibels(position as f32 / TRIM_PER_DB),
            ControlAddress::Strip {
                control: StripControl::Balance,
                ..
            } => match position {
                0 => String::from("C"),
                p if p < 0 => format!("L{}", -p),
                p => format!("R{p}"),
            },
            ControlAddress::Param { host, plugin, key } => {
                let Some(param) = self
                    .plugin_kind(host, plugin)
                    .and_then(|kind| param_of(kind, key))
                else {
                    return position.to_string();
                };

                let value = dsp::travel::value_at(param, position);

                if param.unit.is_discrete() {
                    format!("{value:.0}{}", param.unit.suffix())
                } else if value.abs() >= 100.0 {
                    format!("{value:.0}{}", param.unit.suffix())
                } else {
                    format!("{value:.1}{}", param.unit.suffix())
                }
            }
            _ => position.to_string(),
        }
    }

    fn plugin_kind(&self, host: ChainHost, plugin: api::PluginId) -> Option<PluginKind> {
        let plugins = self.plugins().lock();
        Some(plugins.get(&host)?.iter().find(|p| p.id == plugin)?.kind)
    }

    fn host_name(&self, host: ChainHost) -> Option<String> {
        match host {
            ChainHost::Port { id } => self.control_name(ControlTarget::Port { id }),
            ChainHost::Bus { id } => self.control_name(ControlTarget::Bus { id }),
        }
    }
}

/// A token as words: `builtin:low-shelf` reads `Low shelf`.
fn words(token: &str) -> String {
    let token = token
        .rsplit(':')
        .next()
        .unwrap_or(token)
        .replace(['-', '_'], " ");
    let mut chars = token.chars();

    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The decibels a linear gain is, for tests that care where a fader ended up.
#[cfg(test)]
fn db_of(gain: f32) -> f32 {
    20.0 * gain.log10()
}

/// A fader position as a linear gain.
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
    #[test]
    fn a_mapping_reaches_the_top_of_a_strip_fader() {
        use api::midi_binding::apply_wide;
        use api::{Grip, MidiMode, Takeover};

        let config = Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();

        let gain = ControlAddress::Strip {
            strip: ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: StripControl::Gain,
        };

        let (_, span) = state.control_position(gain).expect("the fader is there");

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

    /// **A mapped trim reaches the quietest supported trim**, so hardware zero
    /// has the same meaning as turning the on-screen knob all the way down.
    #[test]
    fn a_mapped_trim_reaches_its_lower_endpoint() {
        use api::midi_binding::apply_wide;
        use api::{Grip, MidiMode, Takeover};

        let config = Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();
        let trim = ControlAddress::Strip {
            strip: ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: StripControl::Trim,
        };
        let (_, span) = state.control_position(trim).expect("the trim is there");

        for full in [127, 16_383] {
            let bottom = apply_wide(
                MidiMode::Absolute,
                Takeover::Now,
                Grip::Held,
                0,
                full,
                0,
                span,
            )
            .position
            .expect("a trim turned down moves");

            assert_eq!(
                bottom,
                (api::MIN_TRIM_DB * super::TRIM_PER_DB) as i32,
                "a {full}-step mapping at zero did not map to the trim's lower endpoint"
            );
            state.apply_control(trim, bottom);
            assert!(
                (super::db_of(state.ports().lock()[&port].trim) - api::MIN_TRIM_DB).abs() < 0.05,
                "a {full}-step mapping at zero set the trim away from its lower endpoint"
            );
        }
    }

    /// **A mapped trim reaches the loudest supported trim**, leaving no dead
    /// controller travel above the on-screen knob's endpoint.
    #[test]
    fn a_mapped_trim_reaches_its_upper_endpoint() {
        use api::midi_binding::apply_wide;
        use api::{Grip, MidiMode, Takeover};

        let config = Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();
        let trim = ControlAddress::Strip {
            strip: ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: StripControl::Trim,
        };
        let (_, span) = state.control_position(trim).expect("the trim is there");

        for full in [127, 16_383] {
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
            .expect("a trim turned up moves");

            assert_eq!(
                top,
                (api::MAX_TRIM_DB * super::TRIM_PER_DB) as i32,
                "a {full}-step mapping at full did not map to the trim's upper endpoint"
            );
            state.apply_control(trim, top);
            assert!(
                (super::db_of(state.ports().lock()[&port].trim) - api::MAX_TRIM_DB).abs() < 0.05,
                "a {full}-step mapping at full set the trim away from its upper endpoint"
            );
        }
    }

    /// **An address moves the control it names**, which is the whole of what the
    /// server needs from one: a MIDI mapping is a stored token, and a fader
    /// moved on a desk has to move the mix with no browser connected.
    #[test]
    fn an_address_moves_the_fader_it_names() {
        let config = Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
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
            api::fader::FADER_MAX as i32,
        );
        assert!(
            (super::db_of(state.ports().lock()[&port].state.gain) - 12.0).abs() < 0.05,
            "the top of the travel is +12 dB"
        );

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
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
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
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_bus(api::Kind::Stereo, false);
        let bus = *state.buses().lock().keys().next().unwrap();
        let target = ControlStrip::Bus { bus };

        let before = state.buses().lock()[&bus].state.gain;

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

    /// **A toggle that cannot switch off is not a toggle**, and four of them
    /// could not: analyze, monitor, record and polarity all reported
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
                StripControl::Analyze => port.analyze,
                StripControl::Monitor => port.monitor,
                StripControl::Record => port.record,
                StripControl::Polarity { channel } => port.polarity.inverted(channel),
                other => unreachable!("{other:?} is not one of the four"),
            }
        }

        let config = Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let input = *state.ports().lock().keys().next().unwrap();

        state.add_port(api::Direction::Output, api::Kind::Mono, false);
        let output = *state
            .ports()
            .lock()
            .keys()
            .find(|&&id| id != input)
            .unwrap();

        let device = crate::shared::midi_testing::deaf_controller(&state, api::MidiProtocol::Raw).0;

        let switches = [
            (StripControl::Analyze, api::Direction::Input, input),
            (StripControl::Record, api::Direction::Input, input),
            (StripControl::Monitor, api::Direction::Output, output),
        ];

        for (index, (control, direction, port)) in switches.into_iter().enumerate() {
            let strip = ControlStrip::Port { direction, port };
            let note = 60 + index as u8;

            state.arm_midi_learn(ControlAddress::Strip { strip, control }, None);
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
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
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
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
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

        assert_eq!(
            state.control_position(ControlAddress::Strip {
                strip,
                control: StripControl::Solo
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
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let at = |control| ControlAddress::Global { control };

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
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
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
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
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
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();
        let host = api::ChainHost::Port { id: port };

        state.add_plugin(host, api::PluginKind::Eq, api::Insertion::PostFader, 0);
        let plugin = state.plugins().lock()[&host][0].id;

        let at = ControlAddress::Plugin {
            host,
            plugin,
            control: api::PluginControl::Enabled,
        };

        assert_eq!(state.control_position(at), Some((1, (0, 1))));

        state.apply_control(at, 0);
        assert_eq!(state.control_position(at), Some((0, (0, 1))));

        state.apply_control(at, 1);
        assert_eq!(state.control_position(at), Some((1, (0, 1))));
    }

    /// **A mapped effect parameter rides its whole declared range**, both ends
    /// of a sweep and a switch, and reads back where it was put.
    #[test]
    fn a_mapped_effect_parameter_moves_through_its_range() {
        use api::midi_binding::apply_wide;
        use api::{Grip, MidiMode, Takeover};

        let config = Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port = *state.ports().lock().keys().next().unwrap();
        let host = api::ChainHost::Port { id: port };

        state.add_plugin(host, api::PluginKind::Eq, api::Insertion::PostFader, 0);
        let plugin = state.plugins().lock()[&host][0].id;

        let params = dsp::descriptor(api::PluginKind::Eq).params;
        let freq = &params[dsp::eq::HIGHPASS_FREQ];
        let enabled = &params[dsp::eq::HIGHPASS_ENABLED];

        let at = |param: &dsp::ParamDesc| ControlAddress::Param {
            host,
            plugin,
            key: param.key.parse().unwrap(),
        };

        let value = |param: &dsp::ParamDesc| {
            let plugins = state.plugins().lock();
            let held = &plugins[&host][0];
            held.setting(&param.key.parse().unwrap())
                .map_or(param.default_f32(), |v| param.decode(v))
        };

        let (_, span) = state
            .control_position(at(freq))
            .expect("a parameter has a position");
        assert_eq!(span, (0, dsp::travel::steps(freq)));

        let move_to = |raw: i32, from: i32| {
            apply_wide(
                MidiMode::Absolute,
                Takeover::Now,
                Grip::Held,
                raw,
                127,
                from,
                span,
            )
            .position
            .expect("an absolute mapping moves")
        };

        let top = move_to(127, 0);
        state.apply_control(at(freq), top);
        assert_eq!(value(freq), freq.max_f32(), "the top of the knob");
        assert_eq!(state.control_position(at(freq)), Some((top, span)));

        let bottom = move_to(0, top);
        state.apply_control(at(freq), bottom);
        assert_eq!(value(freq), freq.min_f32(), "the bottom of the knob");

        state.apply_control(at(freq), i32::MAX);
        assert_eq!(value(freq), freq.max_f32(), "past the top stays at the top");

        let before = value(enabled) >= 0.5;
        state.apply_control(at(enabled), i32::from(!before));
        assert_eq!(value(enabled) >= 0.5, !before);
        assert_eq!(
            state.control_position(at(enabled)),
            Some((i32::from(!before), (0, 1)))
        );
    }

    /// **A crossing of the routing matrix answers to an address**, and reads
    /// back as on afterwards -- which is the pair that makes a `Toggle` mapping
    /// work, since a toggle asks what the control is before it decides.
    #[test]
    fn a_crossing_is_made_and_broken_by_address() {
        let config = Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Stereo, false);
        let port = *state.ports().lock().keys().next().unwrap();

        state.add_bus(api::Kind::Stereo, false);
        let bus = *state.buses().lock().keys().next().unwrap();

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

    #[test]
    fn mapped_midi_routes_survive_audio_layout_changes() {
        let config = Config::new();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();
        let input = state.add_port(api::Direction::Input, api::Kind::None, true);
        let output = state.add_port(api::Direction::Output, api::Kind::None, true);
        let bus = *state.buses().lock().keys().next().unwrap();

        for route in [
            api::RouteAddress::Send {
                bus,
                port: input,
                from: None,
                to: None,
            },
            api::RouteAddress::Deliver {
                bus,
                port: output,
                from: None,
                to: None,
            },
            api::RouteAddress::Direct {
                source: input,
                port: output,
                from: None,
                to: None,
            },
        ] {
            let at = ControlAddress::Route { route };
            state.apply_control(at, 1);
            assert_eq!(state.control_position(at), Some((1, (0, 1))));

            let map = match route {
                api::RouteAddress::Send { .. } => {
                    state.buses().lock()[&bus].inputs[&input].channels
                }
                api::RouteAddress::Deliver { .. } => {
                    state.buses().lock()[&bus].outputs[&output].channels
                }
                _ => state.ports().lock()[&input].outputs[&output].channels,
            };
            assert_eq!(map, api::ChannelMap::AUTO);

            for kind in [api::Kind::Stereo, api::Kind::Mono, api::Kind::None] {
                state.set_port_kind(input, kind);
                state.set_port_kind(output, kind);
                assert_eq!(state.control_position(at), Some((1, (0, 1))));
            }

            state.apply_control(at, 0);
            assert_eq!(state.control_position(at), Some((0, (0, 1))));
        }
    }

    #[test]
    fn a_grouped_instrument_address_reaches_the_midi_suffix_only() {
        for kind in [api::Kind::None, api::Kind::Mono, api::Kind::Stereo] {
            let shared = Shared::from_config(
                &Config::new(),
                std::sync::Arc::new(crate::storage::Memory::new()),
            )
            .unwrap();
            let state = shared.shared();
            state.set_virtual_instrument(true);
            let port = state.add_port(api::Direction::Input, kind, true);
            let at = ControlAddress::Route {
                route: api::RouteAddress::Link {
                    row: api::Endpoints::Port {
                        id: api::VIRTUAL_INSTRUMENT_PORT,
                    },
                    port,
                    channel: None,
                },
            };

            state.apply_control(at, 1);
            assert_eq!(state.control_position(at), Some((1, (0, 1))));
            let links = state.graph_links().lock();
            assert_eq!(links.len(), 1);
            assert_eq!(
                links.values().next().unwrap().channel(),
                Some(kind.channels() as u32)
            );
            drop(links);

            state.apply_control(at, 0);
            assert_eq!(state.control_position(at), Some((0, (0, 1))));
            assert!(state.graph_links().lock().is_empty());

            state.set_port_config(
                port,
                api::ConfigField::MidiEnabled.key(),
                api::Value::from(false),
            );
            state.apply_control(at, 1);
            assert!(state.graph_links().lock().is_empty());
            assert_eq!(state.control_position(at), None);
        }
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

        assert_eq!(MidiRange::whole(span).within(span), span);
        assert!(!MidiRange::whole(span).narrows(span));
        assert!(range.narrows(span));
    }
}
