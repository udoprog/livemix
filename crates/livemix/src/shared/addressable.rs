//! Every addressable parameter, listed and worked by its address or by the
//! names of the things it stands on. What `livemixctl` and the HTTP API both
//! speak; the moving itself is [`SharedState::apply_control`]'s, so a
//! parameter set here lands exactly where a mapped controller would put it.

use core::fmt;

use api::{
    ChainHost, ControlAddress, ControlStrip, ControlTarget, Direction, Entity, EntityKind,
    GlobalControl, Param, ParamChange, ParamKind, PluginControl, RouteAddress, StripControl,
    TrackControl,
};
use dsp::{ParamDesc, Range, Unit};

use super::SharedState;
use super::control::param_of;

/// The top of a fader's travel, in decibels: where `api::fader::FADER_STEPS`
/// ends.
const FADER_TOP_DB: f32 = 12.0;

/// Why a parameter could not be read or written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ParamError {
    /// Nothing on the desk answers to what was named.
    NotFound(String),
    /// Something answers, but what was asked of it makes no sense.
    Invalid(String),
}

impl fmt::Display for ParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParamError::NotFound(message) | ParamError::Invalid(message) => f.write_str(message),
        }
    }
}

/// How one parameter's value is measured, which decides how it is read, written
/// and printed.
#[derive(Clone, Copy)]
enum Measure {
    Switch,
    Trigger,
    /// A fader, in decibels down to silence.
    Fader,
    /// A trim or output gain, in decibels.
    Trim,
    Balance,
    Effect(&'static ParamDesc),
}

/// A port as copied out from under its lock.
struct PortCopy {
    id: api::PortId,
    direction: Direction,
    order: u32,
    name: String,
    channels: usize,
}

/// A bus as copied out from under its lock, with the ports it takes from.
struct BusCopy {
    id: api::BusId,
    order: u32,
    name: String,
    inputs: Vec<api::PortId>,
}

/// One entity before its parameters are described, gathered under the locks
/// and described after they are let go.
struct Skeleton {
    id: String,
    kind: EntityKind,
    name: String,
    parent: Option<String>,
    addresses: Vec<(ControlAddress, String)>,
}

impl SharedState<'_> {
    /// Every entity on the desk with its parameters, in the order the desk
    /// draws them.
    pub(crate) fn entities(&self) -> Vec<Entity> {
        self.skeletons()
            .into_iter()
            .map(|skeleton| Entity {
                params: skeleton
                    .addresses
                    .iter()
                    .filter_map(|(address, label)| {
                        let mut param = self.describe(*address)?;
                        param.label.clone_from(label);
                        Some(param)
                    })
                    .collect(),
                id: skeleton.id,
                kind: skeleton.kind,
                name: skeleton.name,
                parent: skeleton.parent,
            })
            .collect()
    }

    /// The entities a request selects: everything, one kind, or one entity and
    /// whatever stands on it.
    pub(crate) fn select_entities(
        &self,
        entity: Option<&str>,
        kind: Option<EntityKind>,
    ) -> Result<Vec<Entity>, ParamError> {
        let mut entities = self.entities();

        if let Some(path) = entity {
            let at = find_entity(&entities, path)?;
            let mut keep = vec![entities[at].id.clone()];
            let mut index = 0;

            while index < keep.len() {
                let parent = keep[index].clone();

                for entity in &entities {
                    if entity.parent.as_deref() == Some(parent.as_str())
                        && !keep.contains(&entity.id)
                    {
                        keep.push(entity.id.clone());
                    }
                }

                index += 1;
            }

            entities.retain(|entity| keep.contains(&entity.id));
        }

        if let Some(kind) = kind {
            entities.retain(|entity| entity.kind == kind);
        }

        Ok(entities)
    }

    /// One parameter, named by its address or by the names of what it stands
    /// on.
    pub(crate) fn read_param(&self, written: &str) -> Result<Param, ParamError> {
        let address = self.resolve(written)?;

        self.describe(address)
            .ok_or_else(|| ParamError::NotFound(format!("Nothing answers at {written}")))
    }

    /// Change one parameter, answering where it stands afterwards.
    pub(crate) fn write_param(
        &self,
        written: &str,
        change: &ParamChange,
    ) -> Result<Param, ParamError> {
        let address = self.resolve(written)?;

        let Some(measure) = self.measure(address) else {
            return Err(ParamError::NotFound(format!(
                "Nothing answers at {written}"
            )));
        };

        let Some((position, _)) = self.control_position(address) else {
            return Err(ParamError::NotFound(format!(
                "Nothing answers at {written}"
            )));
        };

        match change {
            ParamChange::Toggle => match measure {
                Measure::Switch => self.apply_switch(address, position == 0),
                Measure::Trigger => self.apply_control(address, 1),
                Measure::Effect(param) if matches!(param.range, Range::Bool { .. }) => {
                    self.apply_control(address, i32::from(position == 0))
                }
                _ => {
                    return Err(ParamError::Invalid(format!(
                        "{written} is not a switch, so it cannot be toggled"
                    )));
                }
            },
            ParamChange::Set { value } => self.set(address, measure, value)?,
        }

        self.describe(address)
            .ok_or_else(|| ParamError::NotFound(format!("Nothing answers at {written}")))
    }

    /// Set one parameter from text.
    fn set(&self, address: ControlAddress, measure: Measure, text: &str) -> Result<(), ParamError> {
        match measure {
            Measure::Switch => self.apply_switch(address, parse_switch(text)?),
            Measure::Trigger => {
                if parse_switch(text)? {
                    self.apply_control(address, 1);
                }
            }
            Measure::Fader => {
                let db = parse_number(text, "dB", dsp::SILENCE_DB, FADER_TOP_DB)?;
                let gain = dsp::from_db(db);

                match address {
                    ControlAddress::Strip { strip, .. } => {
                        self.update_state(strip.target(), |state| state.gain = gain)
                    }
                    ControlAddress::Track { track, .. } => {
                        let Some(state) = self.tracks().lock().get(&track).map(|t| t.state) else {
                            return Ok(());
                        };

                        self.set_track_state(track, gain, state.muted, state.soloed);
                    }
                    _ => {}
                }
            }
            Measure::Trim => {
                let db = parse_number(text, "dB", api::MIN_TRIM_DB, api::MAX_TRIM_DB)?;

                if let ControlAddress::Strip { strip, control } = address
                    && let ControlTarget::Port { id } = strip.target()
                {
                    match control {
                        StripControl::OutputGain => self.set_port_output_gain(id, dsp::from_db(db)),
                        _ => self.set_port_trim(id, dsp::from_db(db)),
                    }
                }
            }
            Measure::Balance => {
                let balance = parse_number(text, "", api::MIN_BALANCE, api::MAX_BALANCE)?;

                if let ControlAddress::Strip { strip, .. } = address {
                    match strip.target() {
                        ControlTarget::Port { id } => self.set_port_balance(id, balance),
                        ControlTarget::Bus { id } => self.set_bus_balance(id, balance),
                        ControlTarget::BusInput { bus, port } => {
                            self.set_bus_input_balance(bus, port, balance)
                        }
                        ControlTarget::Dca { .. } => {}
                    }
                }
            }
            Measure::Effect(param) => {
                let ControlAddress::Param { host, plugin, .. } = address else {
                    return Ok(());
                };

                let value = match (param.range, param.unit) {
                    (Range::Bool { .. }, _) => param.encode_bool(parse_switch(text)?),
                    (_, Unit::Choice(choices)) => {
                        param.encode_i64(parse_choice(text, choices)? as i64)
                    }
                    (range, unit) => param.encode(parse_number(
                        text,
                        unit_word(unit),
                        range.min_f32(),
                        range.max_f32(),
                    )?),
                };

                self.set_plugin_setting(host, plugin, param.key, &value);
            }
        }

        Ok(())
    }

    /// Put a switch on or off. Play and stop are each other's off, since a
    /// press of either only ever turns itself on.
    fn apply_switch(&self, address: ControlAddress, on: bool) {
        let address = match address {
            ControlAddress::Global {
                control: GlobalControl::Play,
            } if !on => ControlAddress::Global {
                control: GlobalControl::Stop,
            },
            ControlAddress::Global {
                control: GlobalControl::Stop,
            } if !on => ControlAddress::Global {
                control: GlobalControl::Play,
            },
            address => return self.apply_control(address, i32::from(on)),
        };

        self.apply_control(address, 1);
    }

    /// What one written address names: the canonical form first, and failing
    /// that an entity path and a parameter name.
    fn resolve(&self, written: &str) -> Result<ControlAddress, ParamError> {
        let written = written.trim();

        if let Ok(address) = written.parse::<ControlAddress>() {
            return Ok(address);
        }

        let Some((path, name)) = written.rsplit_once('/') else {
            return Err(ParamError::Invalid(format!(
                "{written} is not an address: name a parameter after a /, as in Ch 1/gain"
            )));
        };

        let entities = self.entities();
        let entity = &entities[find_entity(&entities, path)?];

        let param = entity
            .params
            .iter()
            .find(|param| param.name == name)
            .or_else(|| {
                entity
                    .params
                    .iter()
                    .find(|param| !param.label.is_empty() && param.label.eq_ignore_ascii_case(name))
            })
            .ok_or_else(|| {
                ParamError::NotFound(format!("{} has no parameter called {name}", entity.name))
            })?;

        param.address.parse().map_err(|_| {
            ParamError::NotFound(format!("{} has no parameter called {name}", entity.name))
        })
    }

    /// One parameter as it stands, or `None` where nothing is there.
    fn describe(&self, address: ControlAddress) -> Option<Param> {
        let measure = self.measure(address)?;
        let (position, _) = self.control_position(address)?;

        let text = address.to_string();
        let name = text
            .split_once('/')
            .map(|(_, tail)| tail.to_owned())
            .unwrap_or_default();

        let switch = |kind| {
            let on = position != 0 && kind == ParamKind::Switch;

            Param {
                address: text.clone(),
                name: name.clone(),
                label: String::new(),
                kind,
                value: if on { 1.0 } else { 0.0 },
                min: 0.0,
                max: 1.0,
                unit: String::new(),
                text: String::from(if on { "on" } else { "off" }),
                choices: Vec::new(),
            }
        };

        let number = |value: f32, min: f32, max: f32, unit: &str| Param {
            address: text.clone(),
            name: name.clone(),
            label: String::new(),
            kind: ParamKind::Number,
            value,
            min,
            max,
            unit: unit.to_owned(),
            text: format_number(value, unit),
            choices: Vec::new(),
        };

        Some(match measure {
            Measure::Switch => switch(ParamKind::Switch),
            Measure::Trigger => {
                let mut param = switch(ParamKind::Trigger);
                param.text = String::new();
                param
            }
            Measure::Fader => {
                let gain = match address {
                    ControlAddress::Strip { strip, .. } => self.fader_of(strip.target())?.gain,
                    ControlAddress::Track { track, .. } => {
                        self.tracks().lock().get(&track)?.state.gain
                    }
                    _ => return None,
                };

                number(level(gain), dsp::SILENCE_DB, FADER_TOP_DB, "dB")
            }
            Measure::Trim => {
                let ControlAddress::Strip { strip, control } = address else {
                    return None;
                };

                let ControlTarget::Port { id } = strip.target() else {
                    return None;
                };

                let gain = {
                    let ports = self.ports().lock();
                    let port = ports.get(&id)?;

                    match control {
                        StripControl::OutputGain => port.output_gain,
                        _ => port.trim,
                    }
                };

                number(level(gain), api::MIN_TRIM_DB, api::MAX_TRIM_DB, "dB")
            }
            Measure::Balance => {
                let ControlAddress::Strip { strip, .. } = address else {
                    return None;
                };

                let balance = match strip.target() {
                    ControlTarget::Port { id } => self.ports().lock().get(&id)?.balance,
                    ControlTarget::Bus { id } => self.buses().lock().get(&id)?.balance,
                    ControlTarget::BusInput { bus, port } => {
                        self.buses().lock().get(&bus)?.inputs.get(&port)?.balance
                    }
                    ControlTarget::Dca { .. } => return None,
                };

                number(balance, api::MIN_BALANCE, api::MAX_BALANCE, "")
            }
            Measure::Effect(param) => {
                let ControlAddress::Param { host, plugin, key } = address else {
                    return None;
                };

                let value = {
                    let plugins = self.plugins().lock();
                    let plugin = plugins.get(&host)?.iter().find(|p| p.id == plugin)?;

                    plugin
                        .setting(&key)
                        .map_or(param.default_f32(), |value| param.decode(value))
                };

                match (param.range, param.unit) {
                    (Range::Bool { .. }, _) => {
                        let mut out = switch(ParamKind::Switch);
                        let on = value != 0.0;
                        out.value = if on { 1.0 } else { 0.0 };
                        out.text = String::from(if on { "on" } else { "off" });
                        out
                    }
                    (_, Unit::Choice(choices)) => {
                        let index = value.round().max(0.0) as usize;

                        Param {
                            address: text.clone(),
                            name: name.clone(),
                            label: String::new(),
                            kind: ParamKind::Choice,
                            value: index as f32,
                            min: 0.0,
                            max: choices.len().saturating_sub(1) as f32,
                            unit: String::new(),
                            text: choices.get(index).copied().unwrap_or_default().to_owned(),
                            choices: choices.iter().map(|c| (*c).to_owned()).collect(),
                        }
                    }
                    (range, unit) => {
                        number(value, range.min_f32(), range.max_f32(), unit_word(unit))
                    }
                }
            }
        })
    }

    /// How the parameter at `address` is measured, or `None` where the address
    /// names nothing that is measured at all.
    fn measure(&self, address: ControlAddress) -> Option<Measure> {
        Some(match address {
            ControlAddress::Strip { control, .. } => match control {
                StripControl::Gain => Measure::Fader,
                StripControl::Trim | StripControl::OutputGain => Measure::Trim,
                StripControl::Balance => Measure::Balance,
                StripControl::Tap => return None,
                StripControl::Mute
                | StripControl::Solo
                | StripControl::Polarity { .. }
                | StripControl::Analyze
                | StripControl::Monitor
                | StripControl::Record => Measure::Switch,
            },
            ControlAddress::Track { control, .. } => match control {
                TrackControl::Gain => Measure::Fader,
                TrackControl::Arm | TrackControl::Mute | TrackControl::Solo => Measure::Switch,
            },
            ControlAddress::Plugin { .. } | ControlAddress::Route { .. } => Measure::Switch,
            ControlAddress::Global { control } => match control {
                GlobalControl::MidiPanic | GlobalControl::Rewind => Measure::Trigger,
                GlobalControl::Play
                | GlobalControl::Stop
                | GlobalControl::Record
                | GlobalControl::ReturnOnStop => Measure::Switch,
            },
            ControlAddress::Param { host, plugin, key } => {
                let plugins = self.plugins().lock();
                let plugin = plugins.get(&host)?.iter().find(|p| p.id == plugin)?;
                Measure::Effect(param_of(plugin.kind, key)?)
            }
        })
    }

    /// Every entity and the addresses it could carry, with a person's label
    /// for the ones whose address says nothing to a person. Which of them it
    /// does carry is for [`Self::describe`] to say. Each map is copied out
    /// under its own lock, so this never holds two at once.
    fn skeletons(&self) -> Vec<Skeleton> {
        let mut ports = self
            .ports()
            .lock()
            .values()
            .map(|port| PortCopy {
                id: port.id,
                direction: port.direction,
                order: port.order,
                name: port.name.clone(),
                channels: port.kind.channels(),
            })
            .collect::<Vec<_>>();

        ports.sort_by_key(|port| (port.direction == Direction::Output, port.order));

        let mut buses = self
            .buses()
            .lock()
            .values()
            .map(|bus| BusCopy {
                id: bus.id,
                order: bus.order,
                name: bus.name.clone(),
                inputs: bus
                    .inputs
                    .iter()
                    .filter(|(_, input)| input.enabled)
                    .map(|(port, _)| *port)
                    .collect(),
            })
            .collect::<Vec<_>>();

        buses.sort_by_key(|bus| bus.order);

        let mut dcas = self
            .dcas()
            .lock()
            .values()
            .map(|dca| (dca.order, dca.id, dca.name.clone()))
            .collect::<Vec<_>>();

        dcas.sort_by_key(|(order, ..)| *order);

        let chains = self
            .plugins()
            .lock()
            .iter()
            .map(|(host, chain)| {
                let mut chain = chain
                    .iter()
                    .map(|plugin| (plugin.order, plugin.id, plugin.kind, plugin.name.clone()))
                    .collect::<Vec<_>>();

                chain.sort_by_key(|(order, ..)| *order);
                (*host, chain)
            })
            .collect::<std::collections::HashMap<_, _>>();

        let mut tracks = self
            .tracks()
            .lock()
            .values()
            .map(|track| (track.order, track.id, track.name.clone()))
            .collect::<Vec<_>>();

        tracks.sort_by_key(|(order, ..)| *order);

        let mut out = Vec::new();

        let strip_controls = |strip: ControlStrip, channels: usize| {
            let mut addresses = StripControl::ALL
                .into_iter()
                .map(|control| (ControlAddress::Strip { strip, control }, String::new()))
                .collect::<Vec<_>>();

            for channel in 0..channels {
                addresses.push((
                    ControlAddress::Strip {
                        strip,
                        control: StripControl::Polarity { channel },
                    },
                    String::new(),
                ));
            }

            addresses
        };

        let effects = |out: &mut Vec<Skeleton>, host: ChainHost, parent: &str| {
            let Some(chain) = chains.get(&host) else {
                return;
            };

            for (_, plugin, kind, name) in chain {
                let mut addresses = vec![(
                    ControlAddress::Plugin {
                        host,
                        plugin: *plugin,
                        control: PluginControl::Enabled,
                    },
                    String::new(),
                )];

                for param in dsp::descriptor(*kind).params {
                    let Ok(key) = param.key.parse() else {
                        continue;
                    };

                    addresses.push((
                        ControlAddress::Param {
                            host,
                            plugin: *plugin,
                            key,
                        },
                        String::new(),
                    ));
                }

                let name = if name.is_empty() {
                    let short = kind.short();
                    short.strip_prefix("builtin:").unwrap_or(short).to_owned()
                } else {
                    name.clone()
                };

                out.push(Skeleton {
                    id: ControlAddress::effect_head(host, *plugin),
                    kind: EntityKind::Effect,
                    name,
                    parent: Some(parent.to_owned()),
                    addresses,
                });
            }
        };

        for port in &ports {
            let strip = ControlStrip::Port {
                direction: port.direction,
                port: port.id,
            };

            let id = strip.to_string();

            let (kind, channels) = match port.direction {
                Direction::Input => (EntityKind::Input, port.channels),
                Direction::Output => (EntityKind::Output, 0),
            };

            out.push(Skeleton {
                id: id.clone(),
                kind,
                name: port.name.clone(),
                parent: None,
                addresses: strip_controls(strip, channels),
            });

            effects(&mut out, ChainHost::Port { id: port.id }, &id);
        }

        for bus in &buses {
            let bus_id = bus.id;
            let strip = ControlStrip::Bus { bus: bus_id };
            let id = strip.to_string();

            out.push(Skeleton {
                id: id.clone(),
                kind: EntityKind::Bus,
                name: bus.name.clone(),
                parent: None,
                addresses: strip_controls(strip, 0),
            });

            effects(&mut out, ChainHost::Bus { id: bus_id }, &id);

            for port in ports.iter().filter(|port| bus.inputs.contains(&port.id)) {
                let send = ControlStrip::Send {
                    bus: bus_id,
                    port: port.id,
                };

                out.push(Skeleton {
                    id: send.to_string(),
                    kind: EntityKind::Send,
                    name: format!("{} to {}", port.name, bus.name),
                    parent: Some(id.clone()),
                    addresses: strip_controls(send, 0),
                });
            }
        }

        for (_, dca, name) in dcas {
            let strip = ControlStrip::Dca { dca };

            out.push(Skeleton {
                id: strip.to_string(),
                kind: EntityKind::Dca,
                name,
                parent: None,
                addresses: strip_controls(strip, 0),
            });
        }

        for (_, track, name) in tracks {
            out.push(Skeleton {
                id: format!("track:{track}"),
                kind: EntityKind::Track,
                name,
                parent: None,
                addresses: TrackControl::ALL
                    .into_iter()
                    .map(|control| (ControlAddress::Track { track, control }, String::new()))
                    .collect(),
            });
        }

        let mut routes = Vec::new();

        for bus in &buses {
            let bus_id = bus.id;

            for port in &ports {
                let (route, label) = match port.direction {
                    Direction::Input => (
                        RouteAddress::Send {
                            bus: bus_id,
                            port: port.id,
                            from: None,
                            to: None,
                        },
                        format!("{} to {}", port.name, bus.name),
                    ),
                    Direction::Output => (
                        RouteAddress::Deliver {
                            bus: bus_id,
                            port: port.id,
                            from: None,
                            to: None,
                        },
                        format!("{} to {}", bus.name, port.name),
                    ),
                };

                routes.push((ControlAddress::Route { route }, label));
            }
        }

        let inputs = ports
            .iter()
            .filter(|port| port.direction == Direction::Input);

        for source in inputs {
            for port in ports
                .iter()
                .filter(|port| port.direction == Direction::Output)
            {
                routes.push((
                    ControlAddress::Route {
                        route: RouteAddress::Direct {
                            source: source.id,
                            port: port.id,
                            from: None,
                            to: None,
                        },
                    },
                    format!("{} to {}", source.name, port.name),
                ));
            }
        }

        out.push(Skeleton {
            id: String::from("route"),
            kind: EntityKind::Routing,
            name: String::from("Routing"),
            parent: None,
            addresses: routes,
        });

        out.push(Skeleton {
            id: String::from("global"),
            kind: EntityKind::Desk,
            name: String::from("Desk"),
            parent: None,
            addresses: GlobalControl::ALL
                .into_iter()
                .map(|control| (ControlAddress::Global { control }, String::new()))
                .collect(),
        });

        out
    }
}

/// The entity a path names: an id or a name, optionally with a kind in front
/// (`bus:main`), and then the names of what stands on it, separated by `/`
/// (`Ch 1/eq`).
fn find_entity(entities: &[Entity], path: &str) -> Result<usize, ParamError> {
    let path = path.trim();

    if let Some(at) = entities.iter().position(|entity| entity.id == path) {
        return Ok(at);
    }

    let mut parent: Option<&str> = None;
    let mut found = None;

    for step in path.split('/') {
        let candidates = entities
            .iter()
            .enumerate()
            .filter(|(_, entity)| match parent {
                Some(parent) => entity.parent.as_deref() == Some(parent),
                None => true,
            })
            .filter(|(_, entity)| names(entity, step))
            .map(|(at, _)| at)
            .collect::<Vec<_>>();

        let at = match candidates.as_slice() {
            [] => return Err(ParamError::NotFound(format!("Nothing is called {path}"))),
            [at] => *at,
            many => {
                let names = many
                    .iter()
                    .map(|at| {
                        let entity = &entities[*at];
                        format!("{}:{} ({})", entity.kind.as_str(), entity.name, entity.id)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");

                return Err(ParamError::Invalid(format!(
                    "{step} names more than one thing: {names}"
                )));
            }
        };

        parent = Some(entities[at].id.as_str());
        found = Some(at);
    }

    found.ok_or_else(|| ParamError::NotFound(format!("Nothing is called {path}")))
}

/// Whether `step` names `entity`.
fn names(entity: &Entity, step: &str) -> bool {
    let step = step.trim();

    if entity.id == step {
        return true;
    }

    if let Some((kind, name)) = step.split_once(':')
        && let Some(kind) = EntityKind::parse(kind)
    {
        return kind == entity.kind && entity.name.eq_ignore_ascii_case(name.trim());
    }

    entity.name.eq_ignore_ascii_case(step)
}

/// A gain in decibels to a hundredth, which is finer than any control moves
/// and hides the float noise of a level that has been through `from_db`.
fn level(gain: f32) -> f32 {
    (dsp::to_db(gain) * 100.0).round() / 100.0
}

/// A switch, as typed.
fn parse_switch(text: &str) -> Result<bool, ParamError> {
    match text.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => Ok(true),
        "off" | "false" | "no" | "0" => Ok(false),
        _ => Err(ParamError::Invalid(format!("{text} is not on or off"))),
    }
}

/// One of `choices`, by name or by position.
fn parse_choice(text: &str, choices: &[&str]) -> Result<usize, ParamError> {
    let text = text.trim();

    if let Some(at) = choices
        .iter()
        .position(|choice| choice.eq_ignore_ascii_case(text))
    {
        return Ok(at);
    }

    if let Ok(at) = text.parse::<usize>()
        && at < choices.len()
    {
        return Ok(at);
    }

    Err(ParamError::Invalid(format!(
        "{text} is not one of {}",
        choices.join(", ")
    )))
}

/// A number, as typed, with or without `unit` after it, between `min` and
/// `max`. In decibels `-inf` is the bottom of the range.
fn parse_number(text: &str, unit: &str, min: f32, max: f32) -> Result<f32, ParamError> {
    let trimmed = text.trim();

    let bare = if unit.is_empty() {
        trimmed
    } else {
        let lower = trimmed.to_ascii_lowercase();
        let unit = unit.to_ascii_lowercase();

        match lower.strip_suffix(unit.as_str()) {
            Some(rest) => trimmed[..rest.len()].trim_end(),
            None => trimmed,
        }
    };

    if unit == "dB" && bare.eq_ignore_ascii_case("-inf") {
        return Ok(min);
    }

    let value = bare
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| ParamError::Invalid(format!("{text} is not a number")))?;

    if value < min || value > max {
        return Err(ParamError::Invalid(format!(
            "{text} is outside {} to {}",
            format_number(min, unit),
            format_number(max, unit)
        )));
    }

    Ok(value)
}

/// A number as it reads, unit and all.
fn format_number(value: f32, unit: &str) -> String {
    if unit == "dB" {
        if value <= dsp::SILENCE_DB {
            return String::from("-inf dB");
        }

        return format!("{value:+.1} dB");
    }

    let mut text = format!("{value:.2}");

    while text.contains('.') && (text.ends_with('0') || text.ends_with('.')) {
        text.pop();
    }

    if text == "-0" {
        text = String::from("0");
    }

    match unit {
        "" => text,
        "%" => format!("{text}%"),
        unit => format!("{text} {unit}"),
    }
}

/// The word a unit is written with after a number.
fn unit_word(unit: Unit) -> &'static str {
    match unit {
        Unit::Db => "dB",
        Unit::Hz => "Hz",
        Unit::Ratio => "ratio",
        Unit::Ms => "ms",
        Unit::Percent => "%",
        Unit::Cents => "cents",
        Unit::Semitones => "st",
        Unit::Degrees => "deg",
        Unit::Q | Unit::Bool | Unit::Choice(..) | Unit::Count => "",
    }
}

#[cfg(test)]
mod tests {
    use api::{EntityKind, ParamChange, ParamKind};

    use super::{FADER_TOP_DB, ParamError, format_number, parse_number, parse_switch};
    use crate::config::Config;
    use crate::shared::Shared;

    fn desk() -> Shared {
        Shared::from_config(
            &Config::default_desk(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .expect("shared state")
    }

    fn set(value: &str) -> ParamChange {
        ParamChange::Set {
            value: value.to_owned(),
        }
    }

    #[test]
    fn the_fader_top_is_where_its_travel_ends() {
        let top = api::fader::to_gain(api::fader::FADER_MAX, api::fader::FADER_STEPS);
        assert!((dsp::to_db(top) - FADER_TOP_DB).abs() < 1e-3);
    }

    #[test]
    fn a_value_is_read_as_it_is_typed() {
        assert_eq!(parse_number("-6", "dB", -144.0, 12.0), Ok(-6.0));
        assert_eq!(parse_number("-6 dB", "dB", -144.0, 12.0), Ok(-6.0));
        assert_eq!(parse_number("-6db", "dB", -144.0, 12.0), Ok(-6.0));
        assert_eq!(parse_number("-inf", "dB", -144.0, 12.0), Ok(-144.0));
        assert_eq!(parse_number("440 Hz", "Hz", 20.0, 20000.0), Ok(440.0));
        assert!(matches!(
            parse_number("13", "dB", -144.0, 12.0),
            Err(ParamError::Invalid(_))
        ));
        assert!(matches!(
            parse_number("loud", "dB", -144.0, 12.0),
            Err(ParamError::Invalid(_))
        ));
        assert!(matches!(
            parse_number("nan", "", -1.0, 1.0),
            Err(ParamError::Invalid(_))
        ));

        assert_eq!(parse_switch("On"), Ok(true));
        assert_eq!(parse_switch("0"), Ok(false));
        assert!(parse_switch("maybe").is_err());

        assert_eq!(format_number(-6.0, "dB"), "-6.0 dB");
        assert_eq!(format_number(-144.0, "dB"), "-inf dB");
        assert_eq!(format_number(0.5, ""), "0.5");
        assert_eq!(format_number(1000.0, "Hz"), "1000 Hz");
    }

    /// **The shipped desk lists every strip with its controls**, and nothing a
    /// strip does not carry.
    #[test]
    fn the_desk_is_enumerated() {
        let shared = desk();
        let entities = shared.shared().entities();

        let names = entities
            .iter()
            .map(|entity| (entity.kind, entity.name.as_str()))
            .collect::<Vec<_>>();

        for expected in [
            (EntityKind::Input, "Ch 1"),
            (EntityKind::Input, "Ch 4"),
            (EntityKind::Output, "main"),
            (EntityKind::Bus, "main"),
            (EntityKind::Routing, "Routing"),
            (EntityKind::Desk, "Desk"),
        ] {
            assert!(
                names.contains(&expected),
                "{expected:?} missing in {names:?}"
            );
        }

        let ch1 = entities
            .iter()
            .find(|entity| entity.name == "Ch 1")
            .unwrap();

        let params = ch1
            .params
            .iter()
            .map(|param| param.name.as_str())
            .collect::<Vec<_>>();

        for expected in ["gain", "mute", "solo", "trim", "balance"] {
            assert!(
                params.contains(&expected),
                "{expected} missing in {params:?}"
            );
        }

        assert!(!params.contains(&"tap"), "{params:?}");
        assert!(
            !params.contains(&"monitor"),
            "an input has no monitor: {params:?}"
        );

        let gain = ch1
            .params
            .iter()
            .find(|param| param.name == "gain")
            .unwrap();
        assert_eq!(gain.kind, ParamKind::Number);
        assert_eq!(gain.text, "+0.0 dB");
        assert_eq!(gain.address, format!("{}/gain", ch1.id));

        let sends = entities
            .iter()
            .filter(|entity| entity.kind == EntityKind::Send)
            .collect::<Vec<_>>();

        assert!(
            sends.iter().any(|send| send.name == "Ch 1 to main"),
            "{sends:?}"
        );
    }

    #[test]
    fn a_selection_keeps_what_stands_on_it() {
        let shared = desk();
        let state = shared.shared();

        let bus = state.select_entities(Some("bus:main"), None).unwrap();
        assert_eq!(bus[0].kind, EntityKind::Bus);
        assert!(bus.iter().any(|entity| entity.kind == EntityKind::Send));
        assert!(bus.iter().all(|entity| matches!(
            entity.kind,
            EntityKind::Bus | EntityKind::Send | EntityKind::Effect
        )));

        let inputs = state
            .select_entities(None, Some(EntityKind::Input))
            .unwrap();
        assert_eq!(inputs.len(), 4);

        assert!(matches!(
            state.select_entities(Some("main"), None),
            Err(ParamError::Invalid(_))
        ));

        assert!(matches!(
            state.select_entities(Some("Ch 9"), None),
            Err(ParamError::NotFound(_))
        ));
    }

    /// **A parameter is set by name or by address, and reads back where it
    /// was put.**
    #[test]
    fn a_parameter_is_set_and_read_back() {
        let shared = desk();
        let state = shared.shared();

        let param = state.write_param("Ch 2/gain", &set("-6 dB")).unwrap();
        assert_eq!(param.text, "-6.0 dB");

        let read = state.read_param(&param.address).unwrap();
        assert!((read.value + 6.0).abs() < 1e-3, "{read:?}");

        let param = state.write_param("in:Ch 3/gain", &set("-3.7")).unwrap();
        assert!((param.value + 3.7).abs() < 1e-3, "{param:?}");

        let param = state.write_param("Ch 2/balance", &set("-0.5")).unwrap();
        assert_eq!(param.value, -0.5);

        let param = state.write_param("Ch 2/trim", &set("6")).unwrap();
        assert!((param.value - 6.0).abs() < 1e-3, "{param:?}");

        assert!(matches!(
            state.write_param("Ch 2/gain", &set("20")),
            Err(ParamError::Invalid(_))
        ));

        assert!(matches!(
            state.write_param("Ch 2/nonesuch", &set("1")),
            Err(ParamError::NotFound(_))
        ));

        assert!(matches!(
            state.write_param("Ch 2", &set("1")),
            Err(ParamError::Invalid(_))
        ));

        let ch1 = state.read_param("Ch 1/gain").unwrap();
        assert_eq!(ch1.text, "+0.0 dB", "another strip moved");
    }

    #[test]
    fn a_switch_toggles_and_a_level_does_not() {
        let shared = desk();
        let state = shared.shared();

        let on = state
            .write_param("Ch 1/mute", &ParamChange::Toggle)
            .unwrap();
        assert_eq!((on.value, on.text.as_str()), (1.0, "on"));

        let off = state
            .write_param("Ch 1/mute", &ParamChange::Toggle)
            .unwrap();
        assert_eq!(off.value, 0.0);

        let set_on = state.write_param("Ch 1/solo", &set("on")).unwrap();
        assert_eq!(set_on.value, 1.0);

        assert!(matches!(
            state.write_param("Ch 1/gain", &ParamChange::Toggle),
            Err(ParamError::Invalid(_))
        ));
    }

    /// **Play toggles back off**, which a press of play alone never does.
    #[test]
    fn the_transport_toggles_both_ways() {
        let shared = desk();
        let state = shared.shared();

        let playing = state
            .write_param("global/play", &ParamChange::Toggle)
            .unwrap();
        assert_eq!(playing.value, 1.0);

        let stopped = state
            .write_param("global/play", &ParamChange::Toggle)
            .unwrap();
        assert_eq!(stopped.value, 0.0);
        assert_eq!(state.read_param("global/stop").unwrap().value, 1.0);

        let playing = state.write_param("global/stop", &set("off")).unwrap();
        assert_eq!(playing.value, 0.0);
        assert_eq!(state.read_param("global/play").unwrap().value, 1.0);

        let panic = state
            .write_param("Desk/midi-panic", &ParamChange::Toggle)
            .unwrap();
        assert_eq!(panic.kind, ParamKind::Trigger);
    }

    #[test]
    fn a_route_is_made_and_broken_by_its_label() {
        let shared = desk();
        let state = shared.shared();

        let route = state.read_param("route/Ch 1 to main").unwrap();
        assert_eq!(route.kind, ParamKind::Switch);

        let flipped = state
            .write_param("route/Ch 1 to main", &ParamChange::Toggle)
            .unwrap();
        assert_ne!(flipped.value, route.value);
        assert_eq!(flipped.address, route.address);
    }

    #[test]
    fn an_effect_parameter_is_listed_and_set() {
        let shared = desk();
        let state = shared.shared();

        let port = state
            .ports()
            .lock()
            .values()
            .find(|port| port.name == "Ch 1")
            .map(|port| port.id)
            .unwrap();

        state.add_plugin(
            api::ChainHost::Port { id: port },
            api::PluginKind::Compressor,
            api::Insertion::PreFader,
            0,
        );

        let entities = state.select_entities(Some("Ch 1"), None).unwrap();

        let effect = entities
            .iter()
            .find(|entity| entity.kind == EntityKind::Effect)
            .expect("the compressor is listed");

        assert_eq!(effect.name, "compressor");
        assert_eq!(effect.parent.as_deref(), Some(entities[0].id.as_str()));
        assert!(effect.params.iter().any(|param| param.name == "enabled"));

        let threshold = state
            .write_param("Ch 1/compressor/threshold", &set("-20 dB"))
            .unwrap();
        assert!((threshold.value + 20.0).abs() < 1e-3, "{threshold:?}");
        assert_eq!(threshold.unit, "dB");

        let enabled = state
            .write_param("Ch 1/compressor/enabled", &ParamChange::Toggle)
            .unwrap();
        assert_eq!(enabled.kind, ParamKind::Switch);
    }
}
