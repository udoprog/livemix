//! The desk written out as a [`DeskFile`], and a file brought back in.

use api::{
    ControlAddress, ControlStrip, Controller, ControllerId, DeskBus, DeskBusOutput, DeskBuses,
    DeskChain, DeskController, DeskControllers, DeskDca, DeskDirectOut, DeskFile, DeskImportMode,
    DeskLayouts, DeskLink, DeskMapping, DeskMixers, DeskPlugin, DeskPort, DeskSection, DeskSend,
    DeskSettings, DeskStrips, LAYOUT_VERSION, LinkTarget, MIX_VERSION, MidiBindingId, MidiMapping,
    MixId, RouteAddress, SURFACE_VERSION, StoredLayout, StoredMix, StoredSurface, StripTemplateId,
    SurfaceId, TracksConfig,
};

use super::super::*;

/// The desk-wide settings a file carries. Everything else stored globally is
/// either another section's, or a fact about this machine (where it listens,
/// which peers it joins, which devices it has) that must not travel.
const DESK_SETTINGS: [ConfigField; 6] = [
    ConfigField::Meters,
    ConfigField::Analyzer,
    ConfigField::Solo,
    ConfigField::Graph,
    ConfigField::Periods,
    ConfigField::Tracks,
];

/// The settings a session keeps for itself that a file carries.
const SESSION_SETTINGS: [ConfigField; 2] = [ConfigField::Theme, ConfigField::StatusBar];

fn is_setting(fields: &[ConfigField], key: &ConfigKey) -> bool {
    ConfigField::from_key(key).is_some_and(|field| fields.contains(&field))
}

/// The same name, or the first `name N` nothing in `taken` has.
fn unique_name(name: &str, taken: &HashSet<String>) -> String {
    if !taken.contains(name) {
        return name.to_owned();
    }

    for n in 2.. {
        let candidate = format!("{name} {n}");

        if !taken.contains(&candidate) {
            return candidate;
        }
    }

    name.to_owned()
}

/// A tracks configuration without the folders recordings and their waveforms
/// are kept in, which belong to the machine and not to the desk.
fn without_directory(value: &Value) -> Option<Value> {
    let mut config = TracksConfig::decode(value)?;
    config.directory = None;
    config.peaks_directory = None;
    config.encode()
}

/// Where each imported thing landed. An identifier the file named that is not
/// in here stands for itself, where the desk has it.
#[derive(Default)]
struct Ids {
    ports: HashMap<PortId, PortId>,
    buses: HashMap<BusId, BusId>,
    dcas: HashMap<DcaId, DcaId>,
    plugins: HashMap<PluginId, PluginId>,
    controllers: HashMap<ControllerId, ControllerId>,
    templates: HashMap<StripTemplateId, StripTemplateId>,
}

/// What the desk has, read once an import has made everything, so a route
/// naming something that is not there is dropped rather than written.
struct Present {
    ports: HashMap<PortId, Direction>,
    buses: HashSet<BusId>,
    dcas: HashSet<DcaId>,
    controllers: HashSet<ControllerId>,
    plugins: HashSet<(ChainHost, PluginId)>,
}

impl Ids {
    /// A strip's stored layout, borrowing the template the import made of the
    /// one it named.
    fn layout(&self, layout: &Option<Value>) -> Option<Value> {
        let value = layout.as_ref()?;

        let relinked = value
            .decode::<StoredLayout>()
            .filter(|stored| stored.version == LAYOUT_VERSION)
            .and_then(|mut stored| {
                let id = stored
                    .template
                    .as_deref()?
                    .parse::<StripTemplateId>()
                    .ok()?;
                let id = self.templates.get(&id)?;
                stored.template = Some(id.to_string());
                api::value_of(&stored)
            });

        Some(relinked.unwrap_or_else(|| value.clone()))
    }

    /// A stored surface with each cell moved onto what was imported, and a
    /// cell naming nothing there is now taken off. A surface stored at a
    /// version this build does not know is left as it is.
    fn surface(&self, value: &Value, present: &Present) -> Value {
        let Some(mut stored) = value
            .decode::<StoredSurface>()
            .filter(|stored| stored.version == SURFACE_VERSION)
        else {
            return value.clone();
        };

        stored.cells.retain_mut(|cell| {
            let Ok(address) = cell.address.parse::<ControlAddress>() else {
                return true;
            };

            match self.control(address, present) {
                Some(address) => {
                    cell.address = address.to_string();
                    true
                }
                None => false,
            }
        });

        api::value_of(&stored).unwrap_or_else(|| value.clone())
    }

    /// A stored mixer with the strips it hides and the one its inputs are given
    /// over to moved onto what was imported. A hidden strip that is not there
    /// is no longer hidden; what the inputs are given over to stays as it was
    /// where it cannot be moved, so a mixer opened on routes stays one.
    fn mixer(&self, value: &Value, present: &Present) -> Value {
        let Some(mut stored) = value
            .decode::<StoredMix>()
            .filter(|stored| stored.version == MIX_VERSION)
        else {
            return value.clone();
        };

        stored.hidden = stored
            .hidden
            .iter()
            .filter_map(|token| self.strip_token(token, present))
            .collect();

        if let Some(feeding) = &stored.feeding {
            let (mark, token) = match feeding.split_at_checked(1) {
                Some((mark @ ("<" | ">"), token)) => (mark, token),
                _ => ("", feeding.as_str()),
            };

            if let Some(token) = self.strip_token(token, present) {
                stored.feeding = Some(format!("{mark}{token}"));
            }
        }

        api::value_of(&stored).unwrap_or_else(|| value.clone())
    }

    /// One strip as a stored mixer names it, moved onto what was imported.
    fn strip_token(&self, token: &str, present: &Present) -> Option<String> {
        let (kind, raw) = token.split_once(':')?;
        let raw = raw.parse::<u64>().ok()?;

        let raw = match kind {
            "in" | "out" => self.port(PortId::new(raw), present)?.get(),
            "bus" => self.bus(BusId::new(raw), present)?.get(),
            "dca" => self.dca(DcaId::new(raw), present)?.get(),
            _ => return None,
        };

        Some(format!("{kind}:{raw}"))
    }

    fn port(&self, id: PortId, present: &Present) -> Option<PortId> {
        let id = self.ports.get(&id).copied().unwrap_or(id);
        present.ports.contains_key(&id).then_some(id)
    }

    fn bus(&self, id: BusId, present: &Present) -> Option<BusId> {
        let id = self.buses.get(&id).copied().unwrap_or(id);
        present.buses.contains(&id).then_some(id)
    }

    fn dca(&self, id: DcaId, present: &Present) -> Option<DcaId> {
        let id = self.dcas.get(&id).copied().unwrap_or(id);
        present.dcas.contains(&id).then_some(id)
    }

    fn controller(&self, id: ControllerId, present: &Present) -> Option<ControllerId> {
        let id = self.controllers.get(&id).copied().unwrap_or(id);
        present.controllers.contains(&id).then_some(id)
    }

    fn host(&self, host: ChainHost, present: &Present) -> Option<ChainHost> {
        Some(match host {
            ChainHost::Port { id } => ChainHost::Port {
                id: self.port(id, present)?,
            },
            ChainHost::Bus { id } => ChainHost::Bus {
                id: self.bus(id, present)?,
            },
        })
    }

    fn plugin(&self, host: ChainHost, id: PluginId, present: &Present) -> Option<PluginId> {
        let id = self.plugins.get(&id).copied().unwrap_or(id);
        present.plugins.contains(&(host, id)).then_some(id)
    }

    fn dca_target(&self, target: DcaTarget, present: &Present) -> Option<DcaTarget> {
        Some(match target {
            DcaTarget::Port { id } => DcaTarget::Port {
                id: self.port(id, present)?,
            },
            DcaTarget::Bus { id } => DcaTarget::Bus {
                id: self.bus(id, present)?,
            },
        })
    }

    fn tap(&self, target: TapTarget, present: &Present) -> Option<TapTarget> {
        Some(match target {
            TapTarget::Port { id } => TapTarget::Port {
                id: self.port(id, present)?,
            },
            TapTarget::Bus { id } => TapTarget::Bus {
                id: self.bus(id, present)?,
            },
        })
    }

    /// The control a mapping or a surface cell moves, moved onto what was
    /// imported. Tracks and the desk-wide controls are not in a desk file and
    /// stand as they are.
    fn control(&self, address: ControlAddress, present: &Present) -> Option<ControlAddress> {
        Some(match address {
            ControlAddress::Strip { strip, control } => ControlAddress::Strip {
                strip: match strip {
                    ControlStrip::Port { direction, port } => ControlStrip::Port {
                        direction,
                        port: self.port(port, present)?,
                    },
                    ControlStrip::Send { bus, port } => ControlStrip::Send {
                        bus: self.bus(bus, present)?,
                        port: self.port(port, present)?,
                    },
                    ControlStrip::Bus { bus } => ControlStrip::Bus {
                        bus: self.bus(bus, present)?,
                    },
                    ControlStrip::Dca { dca } => ControlStrip::Dca {
                        dca: self.dca(dca, present)?,
                    },
                },
                control,
            },
            ControlAddress::Param { host, plugin, key } => {
                let host = self.host(host, present)?;

                ControlAddress::Param {
                    host,
                    plugin: self.plugin(host, plugin, present)?,
                    key,
                }
            }
            ControlAddress::Plugin {
                host,
                plugin,
                control,
            } => {
                let host = self.host(host, present)?;

                ControlAddress::Plugin {
                    host,
                    plugin: self.plugin(host, plugin, present)?,
                    control,
                }
            }
            ControlAddress::Route {
                route:
                    RouteAddress::Send {
                        bus,
                        port,
                        from,
                        to,
                    },
            } => ControlAddress::Route {
                route: RouteAddress::Send {
                    bus: self.bus(bus, present)?,
                    port: self.port(port, present)?,
                    from,
                    to,
                },
            },
            ControlAddress::Route {
                route:
                    RouteAddress::Deliver {
                        bus,
                        port,
                        from,
                        to,
                    },
            } => ControlAddress::Route {
                route: RouteAddress::Deliver {
                    bus: self.bus(bus, present)?,
                    port: self.port(port, present)?,
                    from,
                    to,
                },
            },
            ControlAddress::Route {
                route:
                    RouteAddress::Direct {
                        source,
                        port,
                        from,
                        to,
                    },
            } => ControlAddress::Route {
                route: RouteAddress::Direct {
                    source: self.port(source, present)?,
                    port: self.port(port, present)?,
                    from,
                    to,
                },
            },
            ControlAddress::Route {
                route:
                    RouteAddress::Key {
                        host,
                        plugin,
                        input,
                        port,
                        from,
                        to,
                    },
            } => {
                let host = self.host(host, present)?;

                ControlAddress::Route {
                    route: RouteAddress::Key {
                        host,
                        plugin: self.plugin(host, plugin, present)?,
                        input,
                        port: self.port(port, present)?,
                        from,
                        to,
                    },
                }
            }
            ControlAddress::Route {
                route:
                    RouteAddress::Tap {
                        host,
                        plugin,
                        output,
                        target,
                        from,
                        to,
                    },
            } => {
                let host = self.host(host, present)?;

                ControlAddress::Route {
                    route: RouteAddress::Tap {
                        host,
                        plugin: self.plugin(host, plugin, present)?,
                        output,
                        target: self.tap(target, present)?,
                        from,
                        to,
                    },
                }
            }
            ControlAddress::Route {
                route:
                    RouteAddress::Chain {
                        host,
                        plugin,
                        side,
                        index,
                        from,
                        to,
                    },
            } => {
                let host = self.host(host, present)?;

                ControlAddress::Route {
                    route: RouteAddress::Chain {
                        host,
                        plugin: self.plugin(host, plugin, present)?,
                        side,
                        index,
                        from,
                        to,
                    },
                }
            }
            ControlAddress::Route {
                route:
                    RouteAddress::Feed {
                        host,
                        source,
                        output,
                        plugin,
                        input,
                        from,
                        to,
                    },
            } => {
                let host = self.host(host, present)?;

                ControlAddress::Route {
                    route: RouteAddress::Feed {
                        host,
                        source: self.plugin(host, source, present)?,
                        output,
                        plugin: self.plugin(host, plugin, present)?,
                        input,
                        from,
                        to,
                    },
                }
            }
            ControlAddress::Route {
                route: RouteAddress::Link { row, port, channel },
            } => ControlAddress::Route {
                route: RouteAddress::Link {
                    row,
                    port: self.port(port, present)?,
                    channel,
                },
            },
            other => other,
        })
    }
}

fn desk_port(port: &Port) -> DeskPort {
    DeskPort {
        id: port.id,
        direction: port.direction,
        name: port.name.clone(),
        order: port.order,
        channel: port.channel,
        kind: port.kind,
        midi_enabled: port.midi_enabled,
        color: port.style.color,
        text_color: port.style.text_color,
        controllers: port.controllers.clone(),
        gain: port.state.gain,
        trim: port.trim,
        output_gain: port.output_gain,
        output_delay: port.output_delay,
        report_latency: port.report_latency,
        auto_output_delay: port.auto_output_delay,
        polarity: port.polarity,
        balance: port.balance,
        mute: port.state.mute,
        solo: port.state.solo,
        analyze: port.analyze,
        meter: port.meter_taps,
        monitor: port.monitor,
        connected: port.connected,
        disconnectable: port.disconnectable,
        desktop: port.desktop,
        device: port.device,
        app_hold: port.app_hold,
        width: port.width,
        layout: port.layout.clone(),
    }
}

/// Put what the file says about a port onto one, the lock-free mirrors the
/// mixer reads included. Everything the file does not describe (a loaded
/// player, what the mixer last found reaching it) is left as it was.
fn apply_port(port: &mut Port, desk: &DeskPort, name: String, order: u32) {
    let input = port.direction == Direction::Input;
    let output = port.direction == Direction::Output;

    port.name = name;
    port.order = order;
    port.channel = desk.channel;
    port.kind = desk.kind;
    port.midi_enabled = desk.midi_enabled;
    port.style = Style::new(desk.color, desk.text_color);
    port.state = State {
        gain: desk.gain,
        mute: desk.mute,
        solo: desk.solo,
    };
    port.trim = api::clamp_trim(desk.trim);
    port.output_gain = if output {
        api::clamp_output_gain(desk.output_gain)
    } else {
        api::DEFAULT_OUTPUT_GAIN
    };
    port.output_delay = if output {
        api::clamp_output_delay(desk.output_delay)
    } else {
        0
    };
    port.report_latency = desk.report_latency.filter(|_| output);
    port.auto_output_delay = output && desk.auto_output_delay;
    port.polarity = if input { desk.polarity } else { Polarity::FLAT };
    port.balance = api::clamp_balance(desk.balance);
    port.analyze = desk.analyze;
    port.meter_taps = desk.meter;
    port.monitor = desk.monitor && output;
    port.connected = desk.connected;
    port.disconnectable = desk.disconnectable;
    port.desktop = desk.desktop;
    port.device = desk.device;
    port.app_hold = desk.app_hold;
    port.width = api::clamp_strip_units(desk.width);
    port.layout = desk.layout.clone();

    port.control.store(port.state);
    port.trim_control.store(port.trim);
    port.output_gain_control.store(port.output_gain);
    port.polarity_control.store(port.polarity);
    port.balance_control.store(port.balance);
}

fn desk_bus(bus: &Bus) -> DeskBus {
    DeskBus {
        id: bus.id,
        name: bus.name.clone(),
        order: bus.order,
        kind: bus.kind,
        midi_enabled: bus.midi_enabled,
        color: bus.style.color,
        text_color: bus.style.text_color,
        gain: bus.state.gain,
        balance: bus.balance,
        mute: bus.state.mute,
        solo: bus.state.solo,
        analyze: bus.analyze,
        meter: bus.meter_taps,
        desktop: bus.desktop,
        width: bus.width,
        layout: bus.layout.clone(),
    }
}

/// See [`apply_port`].
fn apply_bus(bus: &mut Bus, desk: &DeskBus, name: String, order: u32) {
    bus.name = name;
    bus.order = order;
    bus.kind = desk.kind;
    bus.midi_enabled = desk.midi_enabled;
    bus.style = Style::new(desk.color, desk.text_color);
    bus.state = State {
        gain: desk.gain,
        mute: desk.mute,
        solo: desk.solo,
    };
    bus.balance = api::clamp_balance(desk.balance);
    bus.analyze = desk.analyze;
    bus.meter_taps = desk.meter;
    bus.desktop = desk.desktop;
    bus.width = api::clamp_strip_units(desk.width);
    bus.layout = desk.layout.clone();

    bus.control.store(bus.state);
    bus.balance_control.store(bus.balance);
}

fn desk_dca(dca: &Dca) -> DeskDca {
    DeskDca {
        id: dca.id,
        name: dca.name.clone(),
        order: dca.order,
        color: dca.style.color,
        text_color: dca.style.text_color,
        gain: dca.state.gain,
        mute: dca.state.mute,
        solo: dca.state.solo,
        desktop: dca.desktop,
        width: dca.width,
        layout: dca.layout.clone(),
        targets: dca.targets.iter().copied().collect(),
    }
}

/// See [`apply_port`]. The strips a DCA rides are set once the strips are in.
fn apply_dca(dca: &mut Dca, desk: &DeskDca, name: String, order: u32) {
    dca.name = name;
    dca.order = order;
    dca.style = Style::new(desk.color, desk.text_color);
    dca.state = State {
        gain: desk.gain,
        mute: desk.mute,
        solo: desk.solo,
    };
    dca.desktop = desk.desktop;
    dca.width = api::clamp_strip_units(desk.width);
    dca.layout = desk.layout.clone();

    dca.control.store(dca.state);
}

fn desk_plugin(plugin: &Plugin) -> DeskPlugin {
    DeskPlugin {
        id: plugin.id,
        kind: plugin.kind,
        name: plugin.name.clone(),
        insertion: plugin.insertion,
        order: plugin.order,
        enabled: plugin.enabled,
        width: plugin.width,
        parameters: plugin
            .settings()
            .map(|(&key, value)| (key, value.clone()))
            .collect(),
        keys: plugin.keys.clone(),
        ports: plugin.ports,
        taps: plugin.taps.clone(),
    }
}

/// The order new things take when they are added after `existing` others:
/// after all of them, in the order the file gave them.
fn orders<T>(items: &[T], existing: usize, order: impl Fn(&T) -> u32) -> Vec<u32> {
    let mut sorted = (0..items.len()).collect::<Vec<_>>();
    sorted.sort_by_key(|&index| order(&items[index]));

    let mut out = vec![0; items.len()];

    for (position, index) in sorted.into_iter().enumerate() {
        out[index] = (existing + position) as u32;
    }

    out
}

impl SharedState<'_> {
    /// **The chosen sections of the desk, as a file.** What a session keeps for
    /// itself is read from `session`.
    pub(crate) fn export_desk(
        &self,
        session: Option<SessionId>,
        sections: &[DeskSection],
    ) -> DeskFile {
        self.export_desk_with(session, sections, None)
    }

    /// [`Self::export_desk`] with only the session's `mixers`, where given.
    pub(crate) fn export_desk_with(
        &self,
        session: Option<SessionId>,
        sections: &[DeskSection],
        mixers: Option<&[MixId]>,
    ) -> DeskFile {
        let mut file = DeskFile::default();

        for &section in sections {
            match section {
                DeskSection::Strips => file.strips = Some(self.export_strips()),
                DeskSection::Buses => file.buses = Some(self.export_buses()),
                DeskSection::Plugins => file.plugins = Some(self.export_plugins()),
                DeskSection::Controllers => file.controllers = Some(self.export_controllers()),
                DeskSection::Layouts => file.layouts = Some(self.export_layouts(session)),
                DeskSection::Mixers => file.mixers = Some(self.export_mixers(session, mixers)),
                DeskSection::Settings => file.settings = Some(self.export_settings(session)),
            }
        }

        file
    }

    fn export_strips(&self) -> DeskStrips {
        let mut strips = DeskStrips::default();

        {
            let ports = self.inner.ports.lock();

            for port in ports.values().filter(|port| !port.controller_managed) {
                strips.ports.push(desk_port(port));

                for (&to, output) in &port.outputs {
                    strips.direct_outs.push(DeskDirectOut {
                        from: port.id,
                        to,
                        channels: output.channels,
                        insertion: output.insertion,
                    });
                }
            }
        }

        let exported = strips
            .ports
            .iter()
            .map(|port| port.id)
            .collect::<HashSet<_>>();

        strips.direct_outs.retain(|out| exported.contains(&out.to));

        {
            let buses = self.inner.buses.lock();

            for bus in buses.values() {
                for (&port, input) in &bus.inputs {
                    if !exported.contains(&port) {
                        continue;
                    }

                    strips.sends.push(DeskSend {
                        port,
                        bus: bus.id,
                        enabled: input.enabled,
                        gain: input.state.gain,
                        balance: input.balance,
                        mute: input.state.mute,
                        solo: input.state.solo,
                        analyze: input.analyze,
                        meter: input.meter_insertion,
                        insertion: input.insertion,
                        channels: input.channels,
                    });
                }

                for (&port, output) in &bus.outputs {
                    if !exported.contains(&port) {
                        continue;
                    }

                    strips.bus_outputs.push(DeskBusOutput {
                        bus: bus.id,
                        port,
                        channels: output.channels,
                    });
                }
            }
        }

        for link in self.inner.graph_links.lock().values() {
            if !exported.contains(&link.port) {
                continue;
            }

            strips.links.push(DeskLink {
                port: link.port,
                target: link.target,
                rule: link.rule.clone(),
                enabled: link.enabled,
                exclusive: link.exclusive,
            });
        }

        strips
            .ports
            .sort_by_key(|port| (port.direction, port.order, port.id));
        strips.direct_outs.sort_by_key(|out| (out.from, out.to));
        strips.sends.sort_by_key(|send| (send.port, send.bus));
        strips.bus_outputs.sort_by_key(|out| (out.bus, out.port));
        strips.links.sort_by_cached_key(|a| {
            (
                a.port,
                a.target
                    .channel()
                    .map_or(0, |channel| u64::from(channel) + 1),
                a.rule.to_string(),
            )
        });
        strips
    }

    fn export_buses(&self) -> DeskBuses {
        let mut buses = self
            .inner
            .buses
            .lock()
            .values()
            .map(desk_bus)
            .collect::<Vec<_>>();

        let mut dcas = self
            .inner
            .dcas
            .lock()
            .values()
            .map(desk_dca)
            .collect::<Vec<_>>();

        buses.sort_by_key(|bus| (bus.order, bus.id));
        dcas.sort_by_key(|dca| (dca.order, dca.id));
        DeskBuses { buses, dcas }
    }

    fn export_plugins(&self) -> Vec<DeskChain> {
        let mut chains = self
            .inner
            .plugins
            .lock()
            .iter()
            .filter(|(_, chain)| !chain.is_empty())
            .map(|(&host, chain)| DeskChain {
                host,
                plugins: chain.iter().map(desk_plugin).collect(),
            })
            .collect::<Vec<_>>();

        chains.sort_by_key(|chain| chain.host);
        chains
    }

    fn export_controllers(&self) -> DeskControllers {
        let mut controllers = self
            .controllers()
            .into_iter()
            .map(|(id, held)| DeskController {
                id,
                name: held.name,
                color: held.color,
                text_color: held.text_color,
                order: held.order,
                advertise: held.advertise,
                protocol: held.protocol,
                feedback: held.feedback,
            })
            .collect::<Vec<_>>();

        let mut mappings = self
            .midi_mappings()
            .into_iter()
            .map(|(id, mapping)| DeskMapping {
                id,
                controller: mapping.controller,
                control: mapping.control,
                trigger: mapping.trigger,
                mode: mapping.mode,
                takeover: mapping.takeover,
                range: mapping.range,
                enabled: mapping.enabled,
            })
            .collect::<Vec<_>>();

        controllers.sort_by_key(|controller| (controller.order, controller.id));
        mappings.sort_by_key(|mapping| mapping.id);
        DeskControllers {
            controllers,
            mappings,
        }
    }

    fn export_layouts(&self, session: Option<SessionId>) -> DeskLayouts {
        let mut layouts = DeskLayouts::default();

        for (key, value) in self.inner.config.lock().iter() {
            if let Some(id) = api::strip_template_of(key) {
                layouts.strip_layouts.insert(id, value.clone());
            }
        }

        if let Some(settings) =
            session.and_then(|id| self.inner.session_config.lock().get(&id).cloned())
        {
            for (key, value) in settings {
                if let Some(id) = api::surface_of(&key) {
                    layouts.surfaces.insert(id, value);
                }
            }
        }

        layouts
    }

    fn export_mixers(&self, session: Option<SessionId>, chosen: Option<&[MixId]>) -> DeskMixers {
        let mut mixers = DeskMixers::default();

        let Some(settings) =
            session.and_then(|id| self.inner.session_config.lock().get(&id).cloned())
        else {
            return mixers;
        };

        for (key, value) in settings {
            let Some(id) = api::mix_of(&key) else {
                continue;
            };

            if chosen.is_some_and(|chosen| !chosen.contains(&id)) {
                mixers.partial = true;
                continue;
            }

            mixers.mixers.insert(id, value);
        }

        mixers
    }

    fn export_settings(&self, session: Option<SessionId>) -> DeskSettings {
        let mut settings = DeskSettings::default();

        for (key, value) in self.inner.config.lock().iter() {
            if !is_setting(&DESK_SETTINGS, key) {
                continue;
            }

            let value = if *key == TracksConfig::KEY {
                match without_directory(value) {
                    Some(value) => value,
                    None => continue,
                }
            } else {
                value.clone()
            };

            settings.desk.insert(*key, value);
        }

        if let Some(stored) =
            session.and_then(|id| self.inner.session_config.lock().get(&id).cloned())
        {
            for (key, value) in stored {
                if is_setting(&SESSION_SETTINGS, &key) {
                    settings.session.insert(key, value);
                }
            }
        }

        settings
    }

    /// **Bring the chosen sections of `file` into the desk.** A section the
    /// file does not hold is left alone whatever was chosen.
    ///
    /// Adding makes everything again under fresh identifiers, after what is
    /// there, suffixing a name the desk already uses; replacing makes each
    /// section exactly the file's, keeping what the file and the desk share in
    /// place so nothing outside the section that hangs off it is lost. Either
    /// way a route or reference naming something neither the file nor the desk
    /// has is dropped.
    ///
    /// Replacing from a file of exactly one mixer with `into` given puts that
    /// mixer in place of `into` and leaves the other mixers as they are.
    pub(crate) fn import_desk(
        &self,
        session: Option<SessionId>,
        file: &DeskFile,
        sections: &[DeskSection],
        mode: DeskImportMode,
        into: Option<MixId>,
    ) {
        let desk = self.as_desk();
        let chosen = |section| sections.contains(&section) && file.holds(section);
        let mut ids = Ids::default();

        if chosen(DeskSection::Layouts)
            && let Some(layouts) = &file.layouts
        {
            desk.plan_templates(layouts, mode, &mut ids);
        }

        if chosen(DeskSection::Controllers)
            && let Some(controllers) = &file.controllers
        {
            desk.import_controllers(controllers, mode, &mut ids);
        }

        if chosen(DeskSection::Buses)
            && let Some(buses) = &file.buses
        {
            desk.import_buses(buses, mode, &mut ids);
        }

        if chosen(DeskSection::Strips)
            && let Some(strips) = &file.strips
        {
            desk.import_ports(strips, mode, &mut ids);
            desk.import_routes(strips, mode, &ids);
        }

        if chosen(DeskSection::Buses)
            && let Some(buses) = &file.buses
        {
            desk.import_dca_targets(buses, &ids);
        }

        if chosen(DeskSection::Plugins)
            && let Some(chains) = &file.plugins
        {
            desk.import_plugins(chains, mode, &mut ids);
        }

        if chosen(DeskSection::Controllers)
            && let Some(controllers) = &file.controllers
        {
            desk.import_mappings(controllers, mode, &ids);
        }

        if chosen(DeskSection::Layouts)
            && let Some(layouts) = &file.layouts
        {
            desk.import_layouts(session, layouts, mode, &ids);
        }

        if chosen(DeskSection::Mixers)
            && let Some(mixers) = &file.mixers
        {
            desk.import_mixers(session, mixers, mode, into, &ids);
        }

        if chosen(DeskSection::Settings)
            && let Some(settings) = &file.settings
        {
            desk.import_settings(session, settings, mode);
        }

        if chosen(DeskSection::Controllers) || chosen(DeskSection::Strips) {
            desk.reconcile_controller_ports();
        }
    }

    fn present(&self) -> Present {
        let ports = self
            .inner
            .ports
            .lock()
            .values()
            .map(|port| (port.id, port.direction))
            .collect();
        let buses = self.inner.buses.lock().keys().copied().collect();
        let dcas = self.inner.dcas.lock().keys().copied().collect();
        let plugins = self
            .inner
            .plugins
            .lock()
            .iter()
            .flat_map(|(&host, chain)| chain.iter().map(move |plugin| (host, plugin.id)))
            .collect();
        let controllers = self.controllers().into_iter().map(|(id, _)| id).collect();

        Present {
            ports,
            buses,
            dcas,
            controllers,
            plugins,
        }
    }

    fn import_controllers(&self, file: &DeskControllers, mode: DeskImportMode, ids: &mut Ids) {
        let held = self.controllers();

        if mode == DeskImportMode::Replace {
            let kept = file
                .controllers
                .iter()
                .map(|controller| controller.id)
                .collect::<HashSet<_>>();

            for &(id, _) in &held {
                if !kept.contains(&id) {
                    self.retire_controller_ports(id);
                    self.remove_config(Controller::key(id));
                }
            }

            let kept = file
                .mappings
                .iter()
                .map(|mapping| mapping.id)
                .collect::<HashSet<_>>();

            for (id, _) in self.midi_mappings() {
                if !kept.contains(&id) {
                    self.remove_config(MidiMapping::key(id));
                }
            }
        }

        let mut taken = match mode {
            DeskImportMode::Add => held
                .iter()
                .filter_map(|(_, held)| held.name.clone())
                .collect::<HashSet<_>>(),
            DeskImportMode::Replace => HashSet::new(),
        };

        let existing = match mode {
            DeskImportMode::Add => held.len(),
            DeskImportMode::Replace => 0,
        };

        let orders = orders(&file.controllers, existing, |controller| controller.order);

        for (controller, order) in file.controllers.iter().zip(orders) {
            let (id, order) = match mode {
                DeskImportMode::Add => (ControllerId::random(), order),
                DeskImportMode::Replace => (controller.id, controller.order),
            };

            ids.controllers.insert(controller.id, id);

            let name = controller.name.as_ref().map(|name| {
                let name = unique_name(name, &taken);
                taken.insert(name.clone());
                name
            });

            let held = Controller {
                name,
                color: controller.color,
                text_color: controller.text_color,
                order,
                advertise: controller.advertise,
                protocol: controller.protocol,
                feedback: controller.feedback,
            };

            if let Some(payload) = held.encode() {
                self.set_config(Controller::key(id), payload);
            }
        }
    }

    fn import_mappings(&self, file: &DeskControllers, mode: DeskImportMode, ids: &Ids) {
        let present = self.present();

        for mapping in &file.mappings {
            let Some(controller) = ids.controller(mapping.controller, &present) else {
                continue;
            };

            let Some(control) = ids.control(mapping.control, &present) else {
                continue;
            };

            let id = match mode {
                DeskImportMode::Add => MidiBindingId::random(),
                DeskImportMode::Replace => mapping.id,
            };

            let held = MidiMapping {
                controller,
                control,
                trigger: mapping.trigger,
                mode: mapping.mode,
                takeover: mapping.takeover,
                range: mapping.range,
                enabled: mapping.enabled,
            };

            if let Some(payload) = held.encode() {
                self.set_config(MidiMapping::key(id), payload);
            }
        }
    }

    fn import_buses(&self, file: &DeskBuses, mode: DeskImportMode, ids: &mut Ids) {
        if mode == DeskImportMode::Replace {
            let kept = file.buses.iter().map(|bus| bus.id).collect::<HashSet<_>>();
            let gone = self
                .inner
                .buses
                .lock()
                .keys()
                .filter(|id| !kept.contains(id))
                .copied()
                .collect::<Vec<_>>();

            for id in gone {
                self.remove_bus(id);
            }

            let kept = file.dcas.iter().map(|dca| dca.id).collect::<HashSet<_>>();
            let gone = self
                .inner
                .dcas
                .lock()
                .keys()
                .filter(|id| !kept.contains(id))
                .copied()
                .collect::<Vec<_>>();

            for id in gone {
                self.remove_dca(id);
            }
        }

        let mut touched = Vec::new();

        {
            let mut buses = self.inner.buses.lock();

            let mut taken = match mode {
                DeskImportMode::Add => buses.values().map(|bus| bus.name.clone()).collect(),
                DeskImportMode::Replace => HashSet::new(),
            };

            let orders = orders(&file.buses, buses.len(), |bus| bus.order);

            for (desk, order) in file.buses.iter().zip(orders) {
                let (id, order) = match mode {
                    DeskImportMode::Add => (BusId::random(), order),
                    DeskImportMode::Replace => (desk.id, desk.order),
                };

                ids.buses.insert(desk.id, id);

                let name = unique_name(&desk.name, &taken);
                taken.insert(name.clone());

                let bus = buses.entry(id).or_insert_with(|| {
                    Bus::from_state(
                        id,
                        order,
                        name.clone(),
                        desk.kind,
                        desk.midi_enabled,
                        Style::seeded(id.get()),
                        State::default(),
                        0.0,
                        desk.meter,
                        desk.analyze,
                    )
                });

                apply_bus(bus, desk, name, order);
                bus.layout = ids.layout(&desk.layout);
                touched.push(id);
            }
        }

        for id in touched {
            self.notify_created(ClientEvent::BusUpdated(id));

            for field in ConfigField::BUS {
                self.notify_created(ClientEvent::BusConfigChanged(id, field.key()));
            }
        }

        let mut touched = Vec::new();

        {
            let mut dcas = self.inner.dcas.lock();

            let mut taken = match mode {
                DeskImportMode::Add => dcas.values().map(|dca| dca.name.clone()).collect(),
                DeskImportMode::Replace => HashSet::new(),
            };

            let orders = orders(&file.dcas, dcas.len(), |dca| dca.order);

            for (desk, order) in file.dcas.iter().zip(orders) {
                let (id, order) = match mode {
                    DeskImportMode::Add => (DcaId::random(), order),
                    DeskImportMode::Replace => (desk.id, desk.order),
                };

                ids.dcas.insert(desk.id, id);

                let name = unique_name(&desk.name, &taken);
                taken.insert(name.clone());

                let dca = dcas.entry(id).or_insert_with(|| {
                    Dca::from_state(
                        id,
                        order,
                        name.clone(),
                        Style::seeded(id.get()),
                        State::default(),
                        BTreeSet::new(),
                    )
                });

                apply_dca(dca, desk, name, order);
                dca.layout = ids.layout(&desk.layout);
                touched.push(id);
            }
        }

        for id in touched {
            self.notify_created(ClientEvent::DcaUpdated(id));

            for field in ConfigField::DCA {
                self.notify_created(ClientEvent::DcaConfigChanged(id, field.key()));
            }
        }
    }

    fn import_dca_targets(&self, file: &DeskBuses, ids: &Ids) {
        let present = self.present();
        let mut changes = Vec::new();

        {
            let mut dcas = self.inner.dcas.lock();

            for desk in &file.dcas {
                let Some(dca) = ids.dcas.get(&desk.id).and_then(|id| dcas.get_mut(id)) else {
                    continue;
                };

                let wanted = desk
                    .targets
                    .iter()
                    .filter_map(|&target| ids.dca_target(target, &present))
                    .collect::<BTreeSet<_>>();

                for &target in dca.targets.difference(&wanted) {
                    changes.push((dca.id, target, false));
                }

                for &target in wanted.difference(&dca.targets) {
                    changes.push((dca.id, target, true));
                }

                dca.targets = wanted;
            }
        }

        for (dca, target, assigned) in changes {
            self.notify_created(ClientEvent::DcaAssigned(dca, target, assigned));
        }
    }

    fn import_ports(&self, file: &DeskStrips, mode: DeskImportMode, ids: &mut Ids) {
        if mode == DeskImportMode::Replace {
            let kept = file
                .ports
                .iter()
                .map(|port| port.id)
                .collect::<HashSet<_>>();
            let gone = self
                .inner
                .ports
                .lock()
                .values()
                .filter(|port| !port.controller_managed && !kept.contains(&port.id))
                .map(|port| port.id)
                .collect::<Vec<_>>();

            for id in gone {
                self.remove_port_inner(id, ChannelId::NONE, |_| true);
            }
        }

        let mut touched = Vec::new();

        {
            let mut ports = self.inner.ports.lock();

            let mut taken = HashMap::<Direction, HashSet<String>>::new();

            if mode == DeskImportMode::Add {
                for port in ports.values() {
                    taken
                        .entry(port.direction)
                        .or_default()
                        .insert(port.name.clone());
                }
            }

            let orders = orders(&file.ports, ports.len(), |port| port.order);

            for (desk, order) in file.ports.iter().zip(orders) {
                let (id, order) = match mode {
                    DeskImportMode::Add => (PortId::random(), order),
                    DeskImportMode::Replace => (desk.id, desk.order),
                };

                if ports
                    .get(&id)
                    .is_some_and(|port| port.direction != desk.direction || port.controller_managed)
                {
                    continue;
                }

                ids.ports.insert(desk.id, id);

                let taken = taken.entry(desk.direction).or_default();
                let name = unique_name(&desk.name, taken);
                taken.insert(name.clone());

                let port = ports.entry(id).or_insert_with(|| {
                    Port::from_state(
                        desk.direction,
                        id,
                        order,
                        name.clone(),
                        desk.channel,
                        desk.kind,
                        desk.midi_enabled,
                        Style::seeded(id.get()),
                        State::default(),
                        1.0,
                        api::DEFAULT_OUTPUT_GAIN,
                        Polarity::FLAT,
                        0.0,
                        false,
                        api::MeterTaps::DEFAULT,
                        false,
                    )
                });

                apply_port(port, desk, name, order);
                port.layout = ids.layout(&desk.layout);
                touched.push(id);
            }
        }

        let present = self.present();

        {
            let mut ports = self.inner.ports.lock();

            for desk in &file.ports {
                let Some(port) = ids.ports.get(&desk.id).and_then(|id| ports.get_mut(id)) else {
                    continue;
                };

                port.controllers = desk
                    .controllers
                    .iter()
                    .filter_map(|&id| ids.controller(id, &present))
                    .collect();
            }
        }

        for id in touched {
            self.notify_created(ClientEvent::PortUpdated(id));

            for field in ConfigField::PORT {
                self.notify_created(ClientEvent::PortConfigChanged(id, field.key()));
            }
        }
    }

    /// Every route between the strips the file brought in. Replacing first
    /// silences the routes of those strips the file does not have, since a
    /// route is never taken off a strip that stays, only switched off.
    fn import_routes(&self, file: &DeskStrips, mode: DeskImportMode, ids: &Ids) {
        let present = self.present();
        let imported = ids.ports.values().copied().collect::<HashSet<_>>();

        let mut direct = Vec::new();

        {
            let mut ports = self.inner.ports.lock();

            if mode == DeskImportMode::Replace {
                for port in ports.values_mut() {
                    if !imported.contains(&port.id) {
                        continue;
                    }

                    for (&to, output) in &mut port.outputs {
                        if output.channels != ChannelMap::NONE {
                            output.channels = ChannelMap::NONE;
                            direct.push((port.id, to));
                        }
                    }
                }
            }

            for out in &file.direct_outs {
                let (Some(from), Some(to)) =
                    (ids.port(out.from, &present), ids.port(out.to, &present))
                else {
                    continue;
                };

                if present.ports.get(&from) != Some(&Direction::Input)
                    || present.ports.get(&to) != Some(&Direction::Output)
                {
                    continue;
                }

                let Some(port) = ports.get_mut(&from) else {
                    continue;
                };

                port.outputs.insert(
                    to,
                    PortOutput {
                        channels: out.channels,
                        insertion: out.insertion,
                    },
                );

                direct.push((from, to));
            }
        }

        let mut sends = Vec::new();
        let mut deliveries = Vec::new();

        {
            let mut buses = self.inner.buses.lock();

            if mode == DeskImportMode::Replace {
                for bus in buses.values_mut() {
                    for (&port, input) in &mut bus.inputs {
                        if imported.contains(&port)
                            && (input.enabled || input.channels != ChannelMap::NONE)
                        {
                            input.enabled = false;
                            input.channels = ChannelMap::NONE;
                            sends.push((bus.id, port));
                        }
                    }

                    for (&port, output) in &mut bus.outputs {
                        if imported.contains(&port) && output.channels != ChannelMap::NONE {
                            output.channels = ChannelMap::NONE;
                            deliveries.push((bus.id, port));
                        }
                    }
                }
            }

            for send in &file.sends {
                let (Some(port), Some(bus_id)) =
                    (ids.port(send.port, &present), ids.bus(send.bus, &present))
                else {
                    continue;
                };

                let Some(bus) = buses.get_mut(&bus_id) else {
                    continue;
                };

                let input = bus.inputs.entry(port).or_default();
                input.enabled = send.enabled;
                input.state = State {
                    gain: send.gain,
                    mute: send.mute,
                    solo: send.solo,
                };
                input.balance = api::clamp_balance(send.balance);
                input.analyze = send.analyze;
                input.meter_insertion = send.meter;
                input.insertion = send.insertion;
                input.channels = send.channels;
                input.control.store(input.state);
                input.balance_control.store(input.balance);

                sends.push((bus_id, port));
            }

            for out in &file.bus_outputs {
                let (Some(bus_id), Some(port)) =
                    (ids.bus(out.bus, &present), ids.port(out.port, &present))
                else {
                    continue;
                };

                let Some(bus) = buses.get_mut(&bus_id) else {
                    continue;
                };

                bus.outputs.insert(
                    port,
                    BusOutput {
                        channels: out.channels,
                    },
                );

                deliveries.push((bus_id, port));
            }
        }

        let mut links = Vec::new();

        {
            let ports = self.inner.ports.lock();
            let mut graph_links = self.inner.graph_links.lock();

            if mode == DeskImportMode::Replace {
                let gone = graph_links
                    .iter()
                    .filter(|(_, link)| imported.contains(&link.port))
                    .map(|(&id, link)| (id, link.port))
                    .collect::<Vec<_>>();

                for &(id, port) in &gone {
                    graph_links.remove(&id);
                    links.push((port, id, false));
                }
            }

            for link in &file.links {
                let Some(port) = ids.port(link.port, &present).and_then(|id| ports.get(&id)) else {
                    continue;
                };

                let fits = match link.target {
                    LinkTarget::Port { channel } => {
                        (channel as usize) < port.kind.channels() + usize::from(port.midi_enabled)
                    }
                    LinkTarget::Node { .. } => port.kind.channels() > 0,
                };

                if !fits {
                    continue;
                }

                let id = GraphLinkId::random();

                graph_links.insert(
                    id,
                    GraphLink {
                        port: port.id,
                        target: link.target,
                        direction: port.direction,
                        rule: link.rule.clone(),
                        enabled: link.enabled,
                        exclusive: link.exclusive,
                        failed: false,
                        links_itself: false,
                        also_linked: Vec::new(),
                    },
                );

                links.push((port.id, id, true));
            }

            self.discard_unrouted_virtual_inject(&ports, &graph_links);
        }

        for (from, to) in direct {
            self.notify_created(ClientEvent::PortOutputUpdated(from, to));
        }

        for (bus, port) in sends {
            self.notify_created(ClientEvent::BusInputUpdated(bus, port));
        }

        for (bus, port) in deliveries {
            self.notify_created(ClientEvent::BusOutputUpdated(bus, port));
        }

        for (port, id, present) in links {
            if present {
                self.notify_created(ClientEvent::GraphLinkUpdated(port, id));
            } else {
                self.notify_created(ClientEvent::GraphLinkRemoved(port, id));
            }
        }
    }

    fn import_plugins(&self, file: &[DeskChain], mode: DeskImportMode, ids: &mut Ids) {
        let present = self.present();
        let mut removed = Vec::new();
        let mut added = Vec::new();
        let mut hosts = BTreeSet::new();

        {
            let mut plugins = self.inner.plugins.lock();

            if mode == DeskImportMode::Replace {
                for (&host, chain) in plugins.iter_mut() {
                    for plugin in chain.drain(..) {
                        removed.push((host, plugin.id));
                    }

                    hosts.insert(host);
                }
            }

            for desk in file {
                let Some(host) = ids.host(desk.host, &present) else {
                    continue;
                };

                for plugin in &desk.plugins {
                    let id = match mode {
                        DeskImportMode::Add => PluginId::random(),
                        DeskImportMode::Replace => plugin.id,
                    };

                    ids.plugins.insert(plugin.id, id);
                }

                let chain = plugins.entry(host).or_default();
                let existing = chain.len();
                let orders = orders(&desk.plugins, existing, |plugin| plugin.order);

                for (plugin, order) in desk.plugins.iter().zip(orders) {
                    let id = ids.plugins.get(&plugin.id).copied().unwrap_or(plugin.id);

                    let keys = plugin
                        .keys
                        .iter()
                        .filter_map(|&key| {
                            let mut key = key;

                            if key.plugin.is_empty() {
                                key.port = ids.port(key.port, &present)?;
                            } else {
                                key.plugin = *ids.plugins.get(&key.plugin)?;
                            }

                            Some(key)
                        })
                        .collect();

                    let taps = plugin
                        .taps
                        .iter()
                        .filter_map(|&tap| {
                            let mut tap = tap;
                            tap.to = ids.tap(tap.to, &present)?;
                            Some(tap)
                        })
                        .collect();

                    chain.push(Plugin::from_state(
                        id,
                        plugin.kind,
                        StoredPlugin {
                            name: plugin.name.clone(),
                            insertion: plugin.insertion,
                            order,
                            enabled: plugin.enabled,
                            width: plugin.width,
                            settings: plugin.parameters.clone(),
                            keys,
                            ports: plugin.ports,
                            taps,
                        },
                    ));

                    added.push((host, id));
                }

                chain.sort_by_key(|plugin| plugin.order);
                api::renumber_chain(chain);
                prune_feeds(chain);
                hosts.insert(host);
            }

            plugins.retain(|_, chain| !chain.is_empty());
        }

        for (host, id) in removed {
            self.notify_created(ClientEvent::PluginRemoved(host, id));
        }

        for (host, id) in added {
            self.notify_created(ClientEvent::PluginAdded(host, id));
        }

        for host in hosts {
            self.notify_created(ClientEvent::PluginsChanged(host));
        }
    }

    /// Which templates an import makes under a fresh identifier: on Add, those
    /// whose identifier the desk already uses. Decided before the strips come
    /// in, so a strip borrowing one borrows the copy.
    fn plan_templates(&self, file: &DeskLayouts, mode: DeskImportMode, ids: &mut Ids) {
        if mode != DeskImportMode::Add {
            return;
        }

        let config = self.inner.config.lock();

        for &id in file.strip_layouts.keys() {
            if config.contains_key(&api::strip_template_key(id)) {
                ids.templates.insert(id, StripTemplateId::random());
            }
        }
    }

    fn import_layouts(
        &self,
        session: Option<SessionId>,
        file: &DeskLayouts,
        mode: DeskImportMode,
        ids: &Ids,
    ) {
        if mode == DeskImportMode::Replace {
            let held = self
                .inner
                .config
                .lock()
                .keys()
                .filter_map(api::strip_template_of)
                .collect::<Vec<_>>();

            for id in held {
                if !file.strip_layouts.contains_key(&id) {
                    self.remove_config(api::strip_template_key(id));
                }
            }
        }

        for (&id, value) in &file.strip_layouts {
            let id = ids.templates.get(&id).copied().unwrap_or(id);
            self.set_config(api::strip_template_key(id), value.clone());
        }

        let Some(session) = session else {
            return;
        };

        let held = self
            .inner
            .session_config
            .lock()
            .get(&session)
            .map(|settings| {
                settings
                    .keys()
                    .filter_map(api::surface_of)
                    .collect::<HashSet<_>>()
            })
            .unwrap_or_default();

        if mode == DeskImportMode::Replace {
            for &id in &held {
                if !file.surfaces.contains_key(&id) {
                    self.remove_session_setting(session, api::surface_key(id));
                }
            }
        }

        let present = self.present();

        for (&id, value) in &file.surfaces {
            let id = match mode {
                DeskImportMode::Add if held.contains(&id) => SurfaceId::random(),
                _ => id,
            };

            self.set_session_setting(session, api::surface_key(id), ids.surface(value, &present));
        }
    }

    /// Replacing with a partial set of mixers puts back just those, leaving
    /// the session's others as they are.
    fn import_mixers(
        &self,
        session: Option<SessionId>,
        file: &DeskMixers,
        mode: DeskImportMode,
        into: Option<MixId>,
        ids: &Ids,
    ) {
        let Some(session) = session else {
            return;
        };

        if mode == DeskImportMode::Replace
            && let Some(into) = into
            && file.mixers.len() == 1
            && let Some(value) = file.mixers.values().next()
        {
            let value = ids.mixer(value, &self.present());
            self.set_session_setting(session, api::mix_key(into), value);
            return;
        }

        let held = self
            .inner
            .session_config
            .lock()
            .get(&session)
            .map(|settings| {
                settings
                    .keys()
                    .filter_map(api::mix_of)
                    .collect::<HashSet<_>>()
            })
            .unwrap_or_default();

        if mode == DeskImportMode::Replace && !file.partial {
            for &id in &held {
                if !file.mixers.contains_key(&id) {
                    self.remove_session_setting(session, api::mix_key(id));
                }
            }
        }

        let present = self.present();

        for (&id, value) in &file.mixers {
            let id = match mode {
                DeskImportMode::Add if held.contains(&id) => MixId::random(),
                _ => id,
            };

            self.set_session_setting(session, api::mix_key(id), ids.mixer(value, &present));
        }
    }

    fn import_settings(
        &self,
        session: Option<SessionId>,
        file: &DeskSettings,
        mode: DeskImportMode,
    ) {
        let held = self
            .inner
            .config
            .lock()
            .iter()
            .filter(|(key, _)| is_setting(&DESK_SETTINGS, key))
            .map(|(&key, value)| (key, value.clone()))
            .collect::<BTreeMap<_, _>>();

        if mode == DeskImportMode::Replace {
            for &key in held.keys() {
                if !file.desk.contains_key(&key) && key != TracksConfig::KEY {
                    self.remove_config(key);
                }
            }
        }

        for (&key, value) in &file.desk {
            if !is_setting(&DESK_SETTINGS, &key) {
                continue;
            }

            if key == TracksConfig::KEY {
                let machine = held
                    .get(&key)
                    .and_then(TracksConfig::decode)
                    .unwrap_or_default();

                let Some(mut config) = TracksConfig::decode(value) else {
                    continue;
                };

                config.directory = machine.directory;
                config.peaks_directory = machine.peaks_directory;

                if let Some(value) = config.encode() {
                    self.set_config(key, value);
                }

                continue;
            }

            self.set_config(key, value.clone());
        }

        let Some(session) = session else {
            return;
        };

        if mode == DeskImportMode::Replace {
            let held = self
                .inner
                .session_config
                .lock()
                .get(&session)
                .map(|settings| {
                    settings
                        .keys()
                        .filter(|key| is_setting(&SESSION_SETTINGS, key))
                        .copied()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();

            for key in held {
                if !file.session.contains_key(&key) {
                    self.remove_session_setting(session, key);
                }
            }
        }

        for (&key, value) in &file.session {
            if is_setting(&SESSION_SETTINGS, &key) {
                self.set_session_setting(session, key, value.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use api::{
        ControlAddress, ControlStrip, Controller, ControllerId, DeskFile, DeskImportMode,
        DeskSection, LAYOUT_VERSION, MIX_VERSION, MidiBindingId, MidiMapping, MidiMode, MixId,
        RouteAddress, SURFACE_VERSION, StoredCell, StoredLayout, StoredMix, StoredSurface,
        StripControl, StripTemplateId, SurfaceId, Takeover, Trigger,
    };

    use super::super::super::*;
    use crate::config::Config;

    const SESSION: Option<SessionId> = Some(SessionId::DEFAULT);

    /// The two mixers [`furnished`] has: one hiding Ch 1, and one opened on
    /// where Ch 1 sends.
    const BAND: MixId = MixId::new(0x5a);
    const SENDS: MixId = MixId::new(0x5b);

    fn stored_mixer(name: &str, hidden: Vec<String>, feeding: Option<String>) -> Value {
        api::value_of(&StoredMix {
            version: MIX_VERSION,
            name: String::from(name),
            color: api::Color::default(),
            show_inputs: true,
            show_outputs: true,
            show_buses: true,
            show_dcas: true,
            page_size: 0,
            hidden,
            feeding,
            pages: BTreeMap::new(),
            show_all_routes: true,
            show_config: true,
        })
        .unwrap()
    }

    /// Every mixer the session has, by identifier.
    fn mixers_of(state: &SharedState<'_>) -> BTreeMap<MixId, StoredMix> {
        state
            .inner
            .session_config
            .lock()
            .get(&SessionId::DEFAULT)
            .into_iter()
            .flatten()
            .filter_map(|(key, value)| Some((api::mix_of(key)?, value.decode()?)))
            .collect()
    }

    fn desk(config: &Config) -> Shared {
        Shared::from_config(config, Arc::new(crate::storage::Memory::new())).unwrap()
    }

    fn port_named(state: &SharedState<'_>, name: &str) -> PortId {
        let ports = state.ports().lock();
        let mut named = ports.values().filter(|port| port.name == name);
        let port = named
            .next()
            .unwrap_or_else(|| panic!("no port named {name}"));
        assert!(named.next().is_none(), "more than one port named {name}");
        port.id
    }

    fn bus_named(state: &SharedState<'_>, name: &str) -> BusId {
        let buses = state.buses().lock();
        let mut named = buses.values().filter(|bus| bus.name == name);
        let bus = named
            .next()
            .unwrap_or_else(|| panic!("no bus named {name}"));
        assert!(named.next().is_none(), "more than one bus named {name}");
        bus.id
    }

    /// The shipped desk with one of everything a desk file carries set on it.
    fn furnished() -> Shared {
        let shared = desk(&Config::default_desk());
        let state = shared.shared();

        let ch1 = port_named(&state, "Ch 1");
        let ch2 = port_named(&state, "Ch 2");
        let out = port_named(&state, "main");

        state.set_port_trim(ch1, 0.5);
        state.set_port_output_channels(ch1, out, ChannelMap::AUTO);
        state.add_graph_link(out, 0, Rule::always());

        state.add_dca();
        let dca = *state.dcas().lock().keys().next().unwrap();
        state.assign_dca(dca, DcaTarget::Port { id: ch1 }, true);

        let host = ChainHost::Port { id: ch1 };
        state.add_plugin(host, PluginKind::Compressor, Insertion::PreFader, 0);
        let plugin = state.plugins().lock()[&host][0].id;
        state.set_plugin_key(
            host,
            plugin,
            PluginKey::new(1, ch2, Insertion::PreFader, ChannelMap::AUTO),
        );
        assert_eq!(state.plugins().lock()[&host][0].keys.len(), 1);

        let controller = ControllerId::new(0x1c);
        state.set_config(
            Controller::key(controller),
            Controller {
                name: Some(String::from("Pads")),
                ..Controller::default()
            }
            .encode()
            .unwrap(),
        );
        state.reconcile_controller_ports();

        state.set_config(
            MidiMapping::key(MidiBindingId::new(0x2b)),
            MidiMapping {
                controller,
                control: ControlAddress::Strip {
                    strip: ControlStrip::Port {
                        direction: Direction::Input,
                        port: ch1,
                    },
                    control: StripControl::Gain,
                },
                trigger: Trigger::default(),
                mode: MidiMode::Absolute,
                takeover: Takeover::default(),
                range: None,
                enabled: true,
            }
            .encode()
            .unwrap(),
        );

        state.set_config(
            api::strip_template_key(StripTemplateId::new(0x3a)),
            Value::from(String::from("template")),
        );
        state.set_session_setting(
            SessionId::DEFAULT,
            api::surface_key(SurfaceId::new(0x4a)),
            Value::from(String::from("surface")),
        );
        state.set_config(
            ConfigField::Meters.key(),
            Value::from(String::from("meters")),
        );
        state.set_config(
            ConfigField::Server.key(),
            Value::from(String::from("server")),
        );
        state.set_session_setting(
            SessionId::DEFAULT,
            ConfigField::Theme.key(),
            Value::from(String::from("theme")),
        );
        state.set_session_setting(
            SessionId::DEFAULT,
            api::mix_key(BAND),
            stored_mixer("Band", vec![format!("in:{}", ch1.get())], None),
        );
        state.set_session_setting(
            SessionId::DEFAULT,
            api::mix_key(SENDS),
            stored_mixer("", Vec::new(), Some(format!(">in:{}", ch1.get()))),
        );

        shared
    }

    /// The one section of `file` that `section` names, as text, so two files
    /// are compared a section at a time.
    fn section(file: &DeskFile, section: DeskSection) -> String {
        let mut only = DeskFile::default();

        match section {
            DeskSection::Strips => only.strips = file.strips.clone(),
            DeskSection::Buses => only.buses = file.buses.clone(),
            DeskSection::Plugins => only.plugins = file.plugins.clone(),
            DeskSection::Controllers => only.controllers = file.controllers.clone(),
            DeskSection::Layouts => only.layouts = file.layouts.clone(),
            DeskSection::Mixers => only.mixers = file.mixers.clone(),
            DeskSection::Settings => only.settings = file.settings.clone(),
        }

        only.to_json().unwrap()
    }

    /// **Each section comes back as it went out.** Replacing a bare desk with a
    /// file makes that section of it the file's exactly, identifiers included.
    #[test]
    fn every_section_round_trips_through_a_replace() {
        let source = furnished();
        let file = source.shared().export_desk(SESSION, &DeskSection::ALL);
        let text = file.to_json().unwrap();
        crate::testing::assert_export_json(&text);
        assert!(text.contains("\"input-channels\""), "{text}");
        assert!(text.contains("\"output-channels\""), "{text}");
        assert!(text.contains("\"mute\": false"), "{text}");
        assert!(!text.contains("\"mute\": 0"), "{text}");
        let file = DeskFile::from_json(&text).unwrap();

        for chosen in DeskSection::ALL {
            let target = desk(&Config::new());
            let state = target.shared();

            let sections = [
                DeskSection::Strips,
                DeskSection::Buses,
                DeskSection::Controllers,
                chosen,
            ];

            state.import_desk(SESSION, &file, &sections, DeskImportMode::Replace, None);

            let back = state.export_desk(SESSION, &DeskSection::ALL);

            assert_eq!(
                section(&back, chosen),
                section(&file, chosen),
                "{chosen:?} did not survive a replace"
            );
        }
    }

    #[test]
    fn an_exported_device_rule_imports_as_one() {
        let source = desk(&Config::new());
        let state = source.shared();
        let port = state.add_port(Direction::Input, Kind::Stereo, false);
        let target = api::LinkTarget::Node {
            layout: api::Layout::From { channel: 1 },
        };
        state
            .add_graph_link_target(port, target, api::Rule::equals("node.name", "interface"))
            .unwrap();

        let text = state
            .export_desk(SESSION, &[DeskSection::Strips])
            .to_json()
            .unwrap();
        assert!(
            text.contains(r#""type": "node""#) && text.contains(r#""type": "from""#),
            "{text}"
        );

        let file = DeskFile::from_json(&text).unwrap();
        let target_desk = desk(&Config::new());
        let back = target_desk.shared();
        back.import_desk(
            SESSION,
            &file,
            &[DeskSection::Strips],
            DeskImportMode::Replace,
            None,
        );

        let links = back.graph_links().lock();
        let [link] = links.values().collect::<Vec<_>>()[..] else {
            panic!("one link");
        };
        assert_eq!(link.target, target);
        assert_eq!(link.rule, api::Rule::equals("node.name", "interface"));
    }

    /// **A disconnected strip goes out and comes back disconnected**, and only
    /// a disconnected one says so in the file.
    #[test]
    fn a_disconnected_strip_round_trips() {
        let source = desk(&Config::new());
        let state = source.shared();
        let off = state.add_port(Direction::Input, Kind::Stereo, false);
        let on = state.add_port(Direction::Input, Kind::Stereo, false);
        state.set_port_config(off, ConfigField::Connected.key(), api::Value::from(false));

        let text = state
            .export_desk(SESSION, &[DeskSection::Strips])
            .to_json()
            .unwrap();
        assert_eq!(text.matches("\"connected\": false").count(), 1, "{text}");
        assert!(!text.contains("\"connected\": true"), "{text}");

        let file = DeskFile::from_json(&text).unwrap();
        let target = desk(&Config::new());
        let back = target.shared();
        back.import_desk(
            SESSION,
            &file,
            &[DeskSection::Strips],
            DeskImportMode::Replace,
            None,
        );

        let ports = back.ports().lock();
        assert!(!ports[&off].connected);
        assert!(ports[&on].connected);
    }

    /// **A strip's meter taps go out as their names and come back as the same
    /// set**, on ports and buses alike.
    #[test]
    fn meter_taps_round_trip_through_a_desk_file() {
        let taps = api::MeterTaps::of([api::Insertion::PreFader, api::Insertion::PostFader]);
        let source = desk(&Config::default_desk());
        let state = source.shared();
        let ch1 = port_named(&state, "Ch 1");
        let bus = *state.buses().lock().keys().next().expect("a bus");
        state.set_port_meter_taps(ch1, taps);
        state.set_bus_meter_taps(bus, taps);

        let text = state
            .export_desk(SESSION, &[DeskSection::Strips, DeskSection::Buses])
            .to_json()
            .unwrap();
        let compact: String = text.split_whitespace().collect();
        assert_eq!(
            compact.matches(r#""meter":["pre","post"]"#).count(),
            2,
            "{text}"
        );

        let file = DeskFile::from_json(&text).unwrap();
        let target = desk(&Config::new());
        let back = target.shared();
        back.import_desk(
            SESSION,
            &file,
            &[DeskSection::Strips, DeskSection::Buses],
            DeskImportMode::Replace,
            None,
        );

        assert_eq!(back.ports().lock()[&ch1].meter_taps, taps);
        assert_eq!(back.buses().lock()[&bus].meter_taps, taps);
    }

    /// **A feed off one of a plugin's declared outputs goes out and comes back**:
    /// the file names the output, and an import that mints fresh plugins
    /// points the feed at the fresh source.
    #[test]
    fn a_feed_off_a_plugin_output_round_trips() {
        let shared = desk(&Config::default_desk());
        let state = shared.shared();

        let ch1 = port_named(&state, "Ch 1");
        let host = ChainHost::Port { id: ch1 };

        state.add_plugin(host, PluginKind::Reverb, Insertion::PreFader, 0);
        state.add_plugin(host, PluginKind::Compressor, Insertion::PreFader, 1);

        let ids = |state: &SharedState<'_>| {
            state.plugins().lock()[&host]
                .iter()
                .map(|plugin| (plugin.id, plugin.keys.clone()))
                .collect::<Vec<_>>()
        };

        let [(reverb, _), (compressor, _)] = ids(&state).try_into().unwrap();

        let wet = PluginKey::from_output(
            dsp::INPUT_KEY as u8,
            reverb,
            dsp::OUTPUT_WET as u8,
            ChannelMap::AUTO,
        );

        state.set_plugin_key(host, compressor, wet);

        let file = state.export_desk(SESSION, &[DeskSection::Plugins]);
        let text = file.to_json().unwrap();
        crate::testing::assert_export_json(&text);
        assert!(text.contains("\"output\""), "{text}");

        let file = DeskFile::from_json(&text).unwrap();
        state.import_desk(
            SESSION,
            &file,
            &[DeskSection::Plugins],
            DeskImportMode::Add,
            None,
        );

        let chain = ids(&state);
        assert_eq!(chain.len(), 4);

        let (fresh_reverb, _) = chain[2];
        let (_, fresh_keys) = &chain[3];

        assert_ne!(fresh_reverb, reverb);
        assert_eq!(
            fresh_keys,
            &vec![PluginKey::from_output(
                dsp::INPUT_KEY as u8,
                fresh_reverb,
                dsp::OUTPUT_WET as u8,
                ChannelMap::AUTO,
            )]
        );
    }

    /// **A plugin's own settings travel in a desk file and come back as they
    /// were set.** Each builtin names its non-default values here, so a
    /// parameter whose key the file cannot carry, or one import drops, shows
    /// up as that plugin's failure.
    fn assert_plugin_round_trips(kind: PluginKind, values: &[(&str, f32)]) {
        let descriptor = dsp::descriptor(kind);
        let source = desk(&Config::default_desk());
        let state = source.shared();
        let host = ChainHost::Port {
            id: port_named(&state, "Ch 1"),
        };

        state.add_plugin(host, kind, Insertion::PreFader, 0);
        let plugin = state.plugins().lock()[&host][0].id;

        for &(key, value) in values {
            let index = descriptor
                .index_of(key)
                .unwrap_or_else(|| panic!("{kind} has no {key}"));
            let param = &descriptor.params[index];
            assert_ne!(param.default_f32(), value, "{key} is set to its default");
            state.set_plugin_setting(host, plugin, key, &param.encode(value));
        }

        let text = state
            .export_desk(SESSION, &DeskSection::ALL)
            .to_json()
            .unwrap();
        crate::testing::assert_export_json(&text);
        assert!(text.contains(kind.short()), "{text}");
        let file = DeskFile::from_json(&text).unwrap();

        let target = desk(&Config::new());
        let state = target.shared();
        state.import_desk(
            SESSION,
            &file,
            &[
                DeskSection::Strips,
                DeskSection::Buses,
                DeskSection::Plugins,
            ],
            DeskImportMode::Replace,
            None,
        );

        let plugins = state.plugins().lock();
        let imported = plugins
            .values()
            .flatten()
            .find(|plugin| plugin.kind == kind)
            .unwrap_or_else(|| panic!("no {kind} came back"));

        for &(key, value) in values {
            let index = descriptor.index_of(key).unwrap();
            let stored = imported
                .settings()
                .find(|(stored, _)| stored.matches(key))
                .map(|(_, stored)| descriptor.params[index].decode(stored));

            assert_eq!(stored, Some(value), "{kind} {key} did not come back");
        }
    }

    #[test]
    fn a_chorus_round_trips_through_a_desk_file() {
        assert_plugin_round_trips(
            PluginKind::Chorus,
            &[
                ("effect", 1.0),
                ("rate", 2.5),
                ("depth", 70.0),
                ("delay", 3.0),
                ("feedback", -60.0),
                ("voices", 3.0),
                ("spread", 20.0),
                ("phase", 180.0),
                ("mix", 35.0),
            ],
        );
    }

    #[test]
    fn a_phaser_round_trips_through_a_desk_file() {
        assert_plugin_round_trips(
            PluginKind::Phaser,
            &[
                ("stages", 4.0),
                ("rate", 3.25),
                ("depth", 20.0),
                ("center", 2500.0),
                ("feedback", -70.0),
                ("phase", 45.0),
                ("mix", 80.0),
            ],
        );
    }

    #[test]
    fn a_saturator_round_trips_through_a_desk_file() {
        assert_plugin_round_trips(
            PluginKind::Saturation,
            &[
                ("curve", 2.0),
                ("drive", 18.5),
                ("tone", -4.0),
                ("output.gain", -6.0),
                ("mix", 75.0),
            ],
        );
    }

    #[test]
    fn a_stereo_imager_round_trips_through_a_desk_file() {
        assert_plugin_round_trips(
            PluginKind::StereoWidth,
            &[
                ("width", 150.0),
                ("mid.gain", -2.5),
                ("side.gain", 3.0),
                ("side.low-cut", 180.0),
                ("balance", -25.0),
            ],
        );
    }

    #[test]
    fn a_positioner_round_trips_through_a_desk_file() {
        assert_plugin_round_trips(
            PluginKind::Position,
            &[
                ("placement", 1.0),
                ("forward", 5.0),
                ("left", -2.0),
                ("up", 2.5),
                ("direction", 45.0),
                ("height", -30.0),
                ("distance", 3.5),
            ],
        );
    }

    #[test]
    fn an_amplifier_round_trips_through_a_desk_file() {
        assert_plugin_round_trips(PluginKind::Amplifier, &[("gain", -18.5)]);
    }

    #[test]
    fn a_transient_shaper_round_trips_through_a_desk_file() {
        assert_plugin_round_trips(
            PluginKind::Transient,
            &[
                ("attack.amount", 60.0),
                ("sustain.amount", -40.0),
                ("speed", 45.0),
                ("output.gain", -3.0),
                ("mix", 70.0),
            ],
        );
    }

    #[test]
    fn a_de_esser_round_trips_through_a_desk_file() {
        assert_plugin_round_trips(
            PluginKind::DeEsser,
            &[
                ("freq", 7500.0),
                ("q", 3.0),
                ("threshold", -24.0),
                ("range", 9.0),
                ("band", 1.0),
                ("listen", 1.0),
            ],
        );
    }

    #[test]
    fn an_empty_exported_section_still_clears_that_section_on_replace() {
        let source = desk(&Config::new());
        let file = source
            .shared()
            .export_desk(SESSION, &[DeskSection::Plugins]);
        let json = file.to_json().unwrap();
        crate::testing::assert_export_json(&json);
        let file = DeskFile::from_json(&json).unwrap();
        let target = furnished();
        let state = target.shared();
        let ports = state.ports().lock().len();
        assert!(!state.plugins().lock().is_empty());
        state.import_desk(
            SESSION,
            &file,
            &[DeskSection::Plugins],
            DeskImportMode::Replace,
            None,
        );
        assert!(state.plugins().lock().is_empty());
        assert_eq!(state.ports().lock().len(), ports);
    }

    #[test]
    fn a_section_not_chosen_is_left_alone() {
        let source = furnished();
        let file = source.shared().export_desk(SESSION, &DeskSection::ALL);

        let target = desk(&Config::default_desk());
        let state = target.shared();
        let before = state.export_desk(SESSION, &DeskSection::ALL);

        state.import_desk(
            SESSION,
            &file,
            &[DeskSection::Settings],
            DeskImportMode::Replace,
            None,
        );

        let after = state.export_desk(SESSION, &DeskSection::ALL);

        for untouched in [
            DeskSection::Strips,
            DeskSection::Buses,
            DeskSection::Plugins,
            DeskSection::Controllers,
            DeskSection::Layouts,
            DeskSection::Mixers,
        ] {
            assert_eq!(section(&after, untouched), section(&before, untouched));
        }

        assert_eq!(
            section(&after, DeskSection::Settings),
            section(&file, DeskSection::Settings)
        );
    }

    /// **A file of one mixer holds that mixer and every other section**, says
    /// it is only some of the mixers, and replacing with it puts that mixer
    /// back while the session's others stay.
    #[test]
    fn a_file_of_one_mixer_puts_back_that_mixer_and_keeps_the_others() {
        let shared = furnished();
        let state = shared.shared();

        let file = state.export_desk_with(SESSION, &DeskSection::ALL, Some(&[BAND]));
        let text = file.to_json().unwrap();
        crate::testing::assert_export_json(&text);
        let file = DeskFile::from_json(&text).unwrap();

        assert_eq!(file.sections(), DeskSection::ALL.to_vec());
        let mixers = file.mixers.as_ref().unwrap();
        assert!(mixers.partial, "{text}");
        assert_eq!(
            mixers.mixers.keys().copied().collect::<Vec<_>>(),
            vec![BAND],
            "{text}"
        );

        let later = MixId::new(0x5c);
        state.remove_session_setting(SessionId::DEFAULT, api::mix_key(BAND));
        state.set_session_setting(
            SessionId::DEFAULT,
            api::mix_key(later),
            stored_mixer("Later", Vec::new(), None),
        );

        state.import_desk(
            SESSION,
            &file,
            &DeskSection::ALL,
            DeskImportMode::Replace,
            None,
        );

        let held = mixers_of(&state);
        assert_eq!(
            held.keys().copied().collect::<Vec<_>>(),
            vec![BAND, SENDS, later]
        );
        assert_eq!(held[&BAND].name, "Band");
        let ch1 = port_named(&state, "Ch 1");
        assert_eq!(held[&BAND].hidden, vec![format!("in:{}", ch1.get())]);
    }

    /// **Replacing into a mixer from a file of one mixer** puts the file's
    /// mixer in that one's place, whichever mixer the file was saved from, and
    /// leaves every other mixer as it was.
    #[test]
    fn replacing_into_a_mixer_from_a_file_of_one_takes_only_that_mixer() {
        let shared = furnished();
        let state = shared.shared();

        let file = state.export_desk_with(SESSION, &[DeskSection::Mixers], Some(&[BAND]));
        let file = DeskFile::from_json(&file.to_json().unwrap()).unwrap();
        let sends = |held: &BTreeMap<MixId, StoredMix>| {
            let sends = &held[&SENDS];
            (
                sends.name.clone(),
                sends.hidden.clone(),
                sends.feeding.clone(),
            )
        };
        let before = sends(&mixers_of(&state));

        let later = MixId::new(0x5c);
        state.set_session_setting(
            SessionId::DEFAULT,
            api::mix_key(BAND),
            stored_mixer("Changed", Vec::new(), None),
        );
        state.set_session_setting(
            SessionId::DEFAULT,
            api::mix_key(later),
            stored_mixer("Later", Vec::new(), None),
        );

        state.import_desk(
            SESSION,
            &file,
            &[DeskSection::Mixers],
            DeskImportMode::Replace,
            Some(later),
        );

        let held = mixers_of(&state);
        assert_eq!(
            held.keys().copied().collect::<Vec<_>>(),
            vec![BAND, SENDS, later]
        );
        assert_eq!(held[&later].name, "Band");
        assert_eq!(held[&BAND].name, "Changed");
        assert_eq!(sends(&held), before);

        state.import_desk(
            SESSION,
            &file,
            &[DeskSection::Mixers],
            DeskImportMode::Replace,
            Some(BAND),
        );

        let held = mixers_of(&state);
        assert_eq!(held[&BAND].name, "Band");
        let ch1 = port_named(&state, "Ch 1");
        assert_eq!(held[&BAND].hidden, vec![format!("in:{}", ch1.get())]);
        assert_eq!(sends(&held), before);
        assert_eq!(held[&later].name, "Band");
    }

    /// **A file of every mixer leaves the session exactly those.**
    #[test]
    fn a_file_of_every_mixer_replaces_them_all() {
        let shared = furnished();
        let state = shared.shared();

        let file = state.export_desk(SESSION, &[DeskSection::Mixers]);
        let text = file.to_json().unwrap();
        assert!(!text.contains("partial"), "{text}");
        let file = DeskFile::from_json(&text).unwrap();

        state.set_session_setting(
            SessionId::DEFAULT,
            api::mix_key(MixId::new(0x5c)),
            stored_mixer("Later", Vec::new(), None),
        );

        state.import_desk(
            SESSION,
            &file,
            &[DeskSection::Mixers],
            DeskImportMode::Replace,
            None,
        );

        assert_eq!(
            mixers_of(&state).keys().copied().collect::<Vec<_>>(),
            vec![BAND, SENDS]
        );
    }

    /// **Adding mixers points them at the copies**: a copied mixer hides the
    /// copy of the strip it hid, and one opened on a strip's sends is opened
    /// on the copy's.
    #[test]
    fn adding_points_mixers_at_the_copies() {
        let shared = furnished();
        let state = shared.shared();

        let file = state.export_desk(SESSION, &DeskSection::ALL);
        state.import_desk(SESSION, &file, &DeskSection::ALL, DeskImportMode::Add, None);

        let new_ch1 = port_named(&state, "Ch 1 2");
        let held = mixers_of(&state);
        assert_eq!(held.len(), 4);

        let copies = held
            .iter()
            .filter(|(id, _)| ![BAND, SENDS].contains(id))
            .map(|(_, mixer)| mixer)
            .collect::<Vec<_>>();

        let band = copies.iter().find(|mixer| mixer.name == "Band").unwrap();
        assert_eq!(band.hidden, vec![format!("in:{}", new_ch1.get())]);

        let sends = copies.iter().find(|mixer| mixer.feeding.is_some()).unwrap();
        assert_eq!(
            sends.feeding.as_deref(),
            Some(format!(">in:{}", new_ch1.get()).as_str())
        );
    }

    #[test]
    fn settings_that_belong_to_the_machine_do_not_travel() {
        let source = furnished();
        let file = source
            .shared()
            .export_desk(SESSION, &[DeskSection::Settings]);
        let settings = file.settings.unwrap();

        assert!(settings.desk.contains_key(&ConfigField::Meters.key()));
        assert!(!settings.desk.contains_key(&ConfigField::Server.key()));
        assert!(settings.session.contains_key(&ConfigField::Theme.key()));
    }

    /// **Adding a desk to itself makes a second one beside it**, every strip,
    /// bus, DCA and plugin under a fresh identifier and a name of its own, with
    /// the routes between the copies joining the copies and not the originals.
    #[test]
    fn adding_remaps_ids_and_routes() {
        let shared = furnished();
        let state = shared.shared();
        let file = state.export_desk(
            SESSION,
            &[
                DeskSection::Strips,
                DeskSection::Buses,
                DeskSection::Plugins,
                DeskSection::Controllers,
            ],
        );

        let ports_before = state.ports().lock().keys().copied().collect::<HashSet<_>>();

        state.import_desk(
            SESSION,
            &file,
            &[
                DeskSection::Strips,
                DeskSection::Buses,
                DeskSection::Plugins,
                DeskSection::Controllers,
            ],
            DeskImportMode::Add,
            None,
        );

        let old_ch1 = port_named(&state, "Ch 1");
        let new_ch1 = port_named(&state, "Ch 1 2");
        let new_ch2 = port_named(&state, "Ch 2 2");
        let new_out = port_named(&state, "main 2");
        let old_main = bus_named(&state, "main");
        let new_main = bus_named(&state, "main 2");

        for id in [new_ch1, new_ch2, new_out] {
            assert!(
                !ports_before.contains(&id),
                "{id} was not a fresh identifier"
            );
        }

        {
            let ports = state.ports().lock();
            assert_eq!(ports[&new_ch1].trim, 0.5);
            assert!(
                ports[&new_ch1].outputs.contains_key(&new_out),
                "the direct out joins the copies"
            );
            assert!(
                !ports[&new_ch1]
                    .outputs
                    .contains_key(&port_named_in(&ports, "main"))
            );
        }

        {
            let buses = state.buses().lock();
            let copy = &buses[&new_main];
            assert!(
                copy.inputs.contains_key(&new_ch1),
                "the copy is sent the copies"
            );
            assert!(!copy.inputs.contains_key(&old_ch1));
            assert!(copy.outputs.contains_key(&new_out));
            assert!(!buses[&old_main].inputs.contains_key(&new_ch1));
        }

        {
            let dcas = state.dcas().lock();
            assert_eq!(dcas.len(), 2);
            let copy = dcas.values().find(|dca| dca.name == "dca1 2").unwrap();
            assert_eq!(
                copy.targets,
                BTreeSet::from([DcaTarget::Port { id: new_ch1 }])
            );
        }

        {
            let plugins = state.plugins().lock();
            let chain = &plugins[&ChainHost::Port { id: new_ch1 }];
            assert_eq!(chain.len(), 1);
            assert_eq!(chain[0].keys[0].port, new_ch2, "the key reads the copy");
            assert_ne!(chain[0].id, plugins[&ChainHost::Port { id: old_ch1 }][0].id);
        }

        let links = state.graph_links().lock();
        assert!(links.values().any(|link| link.port == new_out));

        drop(links);

        let controllers = state.controllers();
        assert_eq!(controllers.len(), 2);
        let (copy, _) = controllers
            .iter()
            .find(|(_, held)| held.name.as_deref() == Some("Pads 2"))
            .unwrap();

        let mappings = state.midi_mappings();
        assert_eq!(mappings.len(), 2);
        assert!(mappings.iter().any(|(_, mapping)| {
            mapping.controller == *copy
                && mapping.control
                    == ControlAddress::Strip {
                        strip: ControlStrip::Port {
                            direction: Direction::Input,
                            port: new_ch1,
                        },
                        control: StripControl::Gain,
                    }
        }));
    }

    /// **Adding points what the layouts name at the copies**: a strip borrows
    /// the copy of its template, a surface's cells move the copies and lose a
    /// cell naming nothing, and a mapping onto a plugin key follows the copies
    /// of the plugin and the strip it listens to.
    #[test]
    fn adding_points_layouts_surfaces_and_key_mappings_at_the_copies() {
        let shared = furnished();
        let state = shared.shared();

        let ch1 = port_named(&state, "Ch 1");
        let ch2 = port_named(&state, "Ch 2");
        let template = StripTemplateId::new(0x3a);
        let surface = SurfaceId::new(0x4a);
        let host = ChainHost::Port { id: ch1 };
        let plugin = state.plugins().lock()[&host][0].id;

        let key = |host, plugin, port| ControlAddress::Route {
            route: RouteAddress::Key {
                host,
                plugin,
                input: 1,
                port,
                from: None,
                to: None,
            },
        };

        let gain = |port| ControlAddress::Strip {
            strip: ControlStrip::Port {
                direction: Direction::Input,
                port,
            },
            control: StripControl::Gain,
        };

        let cell = |address: ControlAddress, col| StoredCell {
            address: address.to_string(),
            col,
            row: 0,
            w: 1,
            h: 1,
            widget: None,
        };

        state.ports().lock().get_mut(&ch1).unwrap().layout = api::value_of(&StoredLayout {
            version: LAYOUT_VERSION,
            template: Some(template.to_string()),
            rows: Vec::new(),
        });

        state.set_session_setting(
            SessionId::DEFAULT,
            api::surface_key(surface),
            api::value_of(&StoredSurface {
                version: SURFACE_VERSION,
                name: String::from("Desk"),
                color: api::Color::default(),
                columns: 8,
                rows: 4,
                cells: vec![
                    cell(gain(ch1), 0),
                    cell(key(host, plugin, ch2), 1),
                    cell(gain(PortId::new(0x7777)), 2),
                ],
            })
            .unwrap(),
        );

        state.set_config(
            MidiMapping::key(MidiBindingId::new(0x2c)),
            MidiMapping {
                controller: ControllerId::new(0x1c),
                control: key(host, plugin, ch2),
                trigger: Trigger::default(),
                mode: MidiMode::Absolute,
                takeover: Takeover::default(),
                range: None,
                enabled: true,
            }
            .encode()
            .unwrap(),
        );

        let file = state.export_desk(SESSION, &DeskSection::ALL);
        state.import_desk(SESSION, &file, &DeskSection::ALL, DeskImportMode::Add, None);

        let new_ch1 = port_named(&state, "Ch 1 2");
        let new_ch2 = port_named(&state, "Ch 2 2");
        let new_host = ChainHost::Port { id: new_ch1 };
        let new_plugin = state.plugins().lock()[&new_host][0].id;

        let layouts = state
            .export_desk(SESSION, &[DeskSection::Layouts])
            .layouts
            .unwrap();

        let copy = *layouts
            .strip_layouts
            .keys()
            .find(|&&id| id != template)
            .expect("the template was copied");

        let borrowed = state.ports().lock()[&new_ch1]
            .layout
            .as_ref()
            .and_then(|value| value.decode::<StoredLayout>())
            .and_then(|stored| stored.template);
        assert_eq!(
            borrowed,
            Some(copy.to_string()),
            "the copy borrows the copy"
        );

        let original = state.ports().lock()[&ch1]
            .layout
            .as_ref()
            .and_then(|value| value.decode::<StoredLayout>())
            .and_then(|stored| stored.template);
        assert_eq!(original, Some(template.to_string()));

        let (_, added) = layouts
            .surfaces
            .iter()
            .find(|&(&id, _)| id != surface)
            .expect("the surface was copied");
        let cells = added
            .decode::<StoredSurface>()
            .unwrap()
            .cells
            .into_iter()
            .map(|cell| cell.address)
            .collect::<Vec<_>>();

        assert_eq!(
            cells,
            [
                gain(new_ch1).to_string(),
                key(new_host, new_plugin, new_ch2).to_string(),
            ]
        );

        assert!(
            state
                .midi_mappings()
                .iter()
                .any(|(_, mapping)| mapping.control == key(new_host, new_plugin, new_ch2)),
            "the key mapping follows the copies"
        );
    }

    fn port_named_in(ports: &HashMap<PortId, Port>, name: &str) -> PortId {
        ports.values().find(|port| port.name == name).unwrap().id
    }

    /// **Replacing keeps a bus the file shares where it is**, so what the
    /// strips send it survives replacing the buses alone.
    #[test]
    fn replacing_buses_keeps_the_routes_into_a_bus_the_file_shares() {
        let shared = furnished();
        let state = shared.shared();
        let mut file = state.export_desk(SESSION, &[DeskSection::Buses]);
        let main = bus_named(&state, "main");

        let buses = file.buses.as_mut().unwrap();
        buses.buses[0].name = String::from("mix");
        buses.buses[0].gain = 0.25;

        state.add_bus(Kind::Stereo, false);

        state.import_desk(
            SESSION,
            &file,
            &[DeskSection::Buses],
            DeskImportMode::Replace,
            None,
        );

        let buses = state.buses().lock();
        assert_eq!(buses.len(), 1, "the bus the file does not have is gone");
        let bus = &buses[&main];
        assert_eq!(bus.name, "mix");
        assert_eq!(bus.state.gain, 0.25);
        assert_eq!(bus.inputs.len(), 4, "the sends into it are still there");
    }

    /// **Replacing every section with a copy taken before an import undoes it**,
    /// whether the import added or replaced.
    #[test]
    fn a_copy_taken_before_an_import_puts_the_desk_back() {
        let other = desk(&Config::default_desk())
            .shared()
            .export_desk(SESSION, &DeskSection::ALL);

        for mode in [DeskImportMode::Add, DeskImportMode::Replace] {
            let target = furnished();
            let state = target.shared();
            let file = if mode == DeskImportMode::Add {
                state.export_desk(SESSION, &DeskSection::ALL)
            } else {
                other.clone()
            };

            let before = state.export_desk(SESSION, &DeskSection::ALL);
            state.import_desk(SESSION, &file, &DeskSection::ALL, mode, None);
            let during = state.export_desk(SESSION, &DeskSection::ALL);
            state.import_desk(
                SESSION,
                &before,
                &DeskSection::ALL,
                DeskImportMode::Replace,
                None,
            );
            let after = state.export_desk(SESSION, &DeskSection::ALL);

            assert_ne!(
                section(&during, DeskSection::Strips),
                section(&before, DeskSection::Strips),
                "{mode:?} changed nothing"
            );

            for chosen in DeskSection::ALL {
                assert_eq!(
                    section(&after, chosen),
                    section(&before, chosen),
                    "{chosen:?} did not come back after {mode:?}"
                );
            }
        }
    }

    /// **What an import makes is written down**, parents before the routes that
    /// name them, and a restarted desk reads back the same desk.
    #[tokio::test]
    async fn an_import_survives_a_restart() -> Result<()> {
        let source = furnished();
        let file = source.shared().export_desk(SESSION, &DeskSection::ALL);

        let db = crate::Db::open("file:desk-import-restart?mode=memory&cache=shared")?
            .without_default_desk();
        let config = db.load().await?;
        let shared = desk(&config);
        let client = shared.notify_client();
        let state = client.shared();

        state.import_desk(SESSION, &file, &DeskSection::ALL, DeskImportMode::Add, None);
        let before = state.export_desk(SESSION, &DeskSection::ALL);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let restarted = desk(&db.load().await?);
        let mut after = restarted.shared().export_desk(SESSION, &DeskSection::ALL);

        for chain in after.plugins.iter_mut().flatten() {
            for plugin in &mut chain.plugins {
                let fresh = before
                    .plugins
                    .iter()
                    .flatten()
                    .flat_map(|chain| &chain.plugins)
                    .find(|fresh| fresh.id == plugin.id)
                    .expect("the plugin came back");

                for (key, value) in &mut plugin.parameters {
                    let written = &fresh.parameters[key];

                    if value.as_f64().is_some() && value.as_f64() == written.as_f64() {
                        *value = written.clone();
                    }
                }
            }
        }

        for chosen in DeskSection::ALL {
            assert_eq!(
                section(&after, chosen),
                section(&before, chosen),
                "{chosen:?} did not survive a restart"
            );
        }

        Ok(())
    }
}
