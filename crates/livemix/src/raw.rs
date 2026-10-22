//! What one keyed table's row actually holds.

use api::{
    ConfigField, ConfigKey, ControlTarget, Controller, Insertion, Polarity, RawEntry, RawRemoval,
    RawTarget, SessionId, Value,
};

use crate::db;
use crate::shared::SharedState;

/// Everything stored against `target`, in key order, or `None` where the thing
/// being asked about is not there at all.
pub(crate) fn entries(
    state: &SharedState<'_>,
    session: Option<SessionId>,
    target: RawTarget,
) -> Option<Vec<RawEntry>> {
    let mut out = Vec::new();

    match target {
        RawTarget::Global => {
            for (&key, value) in state.config().lock().iter() {
                push(&mut out, key, value.clone());
            }
        }
        RawTarget::Session => {
            let session_id = session?;

            let sessions = state.sessions().lock();
            let s = sessions.get(&session_id)?;

            for field in ConfigField::SESSION {
                if let Some(value) = s.config(field) {
                    push(&mut out, field.key(), value);
                }
            }

            drop(sessions);

            if let Some(settings) = state.session_config().lock().get(&session_id) {
                for (&key, value) in settings {
                    push(&mut out, key, value.clone());
                }
            }
        }
        RawTarget::Port { id } => {
            let ports = state.ports().lock();
            let port = ports.get(&id)?;

            for field in ConfigField::PORT_ROW {
                if let Some(value) = db::port_value(port, field) {
                    push(&mut out, field.key(), value);
                }
            }

            drop(ports);

            for (&link_id, link) in state.graph_links().lock().iter() {
                if link.port != id {
                    continue;
                }

                if let Some(value) = (api::GraphLinkConfig {
                    target: link.target,
                    direction: link.direction,
                    rule: link.rule.clone(),
                    enabled: link.enabled,
                    exclusive: link.exclusive,
                })
                .encode()
                {
                    push(&mut out, api::graph_link_key(link_id), value);
                }
            }
        }
        RawTarget::Bus { id } => {
            let buses = state.buses().lock();
            let bus = buses.get(&id)?;

            for field in ConfigField::BUS_ROW {
                if let Some(value) = db::bus_value(bus, field) {
                    push(&mut out, field.key(), value);
                }
            }
        }
        RawTarget::Dca { id } => {
            let dcas = state.dcas().lock();
            let dca = dcas.get(&id)?;

            for field in ConfigField::DCA_ROW {
                if let Some(value) = db::dca_value(dca, field) {
                    push(&mut out, field.key(), value);
                }
            }
        }
        RawTarget::Controller { id } => {
            let key = Controller::key(id);
            let config = state.config().lock();
            let value = config.get(&key)?;
            push(&mut out, key, value.clone());
        }
        RawTarget::Send { bus, port } => {
            let buses = state.buses().lock();
            let input = buses.get(&bus)?.inputs.get(&port)?;

            for field in ConfigField::SEND_ROW {
                if let Some(value) = db::send_value(input, field) {
                    push(&mut out, field.key(), value);
                }
            }
        }
        RawTarget::BusOutput { bus, port } => {
            let buses = state.buses().lock();
            let output = buses.get(&bus)?.outputs.get(&port)?;

            push(
                &mut out,
                ConfigField::Channels.key(),
                Value::i64(i64::from(output.channels.to_bits())),
            );
        }
        RawTarget::DirectOut { from, to } => {
            let ports = state.ports().lock();
            let output = *ports.get(&from)?.outputs.get(&to)?;

            push(
                &mut out,
                ConfigField::Channels.key(),
                Value::i64(i64::from(output.channels.to_bits())),
            );

            push(
                &mut out,
                ConfigField::Insertion.key(),
                Value::i64(output.insertion.to_stored()),
            );
        }
        RawTarget::Plugin { host, id } => {
            let plugins = state.plugins().lock();
            let plugin = plugins.get(&host)?.iter().find(|p| p.id == id)?;

            for field in ConfigField::PLUGIN_ROW {
                if let Some(value) = db::plugin_value(plugin, field) {
                    push(&mut out, field.key(), value);
                }
            }

            for (&key, value) in plugin.settings() {
                push(&mut out, key, value.clone());
            }
        }
        RawTarget::Track { id } => {
            let tracks = state.tracks().lock();
            let track = tracks.get(&id)?;

            for field in ConfigField::TRACK_ROW {
                if let Some(value) = db::track_value(track, field) {
                    push(&mut out, field.key(), value);
                }
            }
        }
        RawTarget::Snippet { id } => {
            let tracks = state.tracks().lock();
            let snippet = tracks.values().find_map(|t| t.snippets.get(&id))?;

            for field in ConfigField::SNIPPET_ROW {
                if let Some(value) = db::snippet_value(snippet, field) {
                    push(&mut out, field.key(), value);
                }
            }
        }
        RawTarget::Recording { id } => {
            let recordings = state.recordings().lock();
            let recording = recordings.get(&id)?;

            for field in ConfigField::RECORDING_ROW {
                if let Some(value) = db::recording_value(recording, field) {
                    push(&mut out, field.key(), value);
                }
            }
        }
    }

    out.sort_by_key(|entry| entry.key);
    Some(out)
}

/// **Delete one row of a raw view**, reporting whether `key` may be deleted
/// there at all. An optional setting is forgotten and its row taken off disk;
/// one that always has a value is put back to its default through the same
/// setter a browser changes it with, so every browser hears of it. The two
/// application-level scopes and a controller are not handled here: their rows
/// are removed by [`api::RemoveConfigRequest`], which orders them against the
/// writes of the browser that sent them.
///
/// Every change is made as the desk's: the browser that asked drew nothing
/// ahead of time, so it has to hear the outcome like everybody else.
pub(crate) fn remove(state: &SharedState<'_>, target: RawTarget, key: ConfigKey) -> bool {
    use ConfigField as F;

    let state = &state.as_desk();

    let Some(removal) = target.removal(&key) else {
        return false;
    };

    let field = ConfigField::from_key(&key);

    match target {
        RawTarget::Global | RawTarget::Session | RawTarget::Controller { .. } => false,
        RawTarget::Port { id } => {
            if let Some(link) = api::graph_link_of(&key) {
                if !state
                    .graph_links()
                    .lock()
                    .get(&link)
                    .is_some_and(|l| l.port == id)
                {
                    return false;
                }

                state.remove_graph_link(link);
                return true;
            }

            let Some(direction) = state.ports().lock().get(&id).map(|p| p.direction) else {
                return false;
            };

            if target.port_removal(&key, direction).is_none() {
                return false;
            }

            let Some(field) = field else {
                return false;
            };

            match (removal, field) {
                (RawRemoval::Remove, F::ReportLatency) => state.set_port_report_latency(id, None),
                (RawRemoval::Remove, _) => state.remove_port_config(id, key),
                (_, F::Name) => state.set_port_config(id, key, Value::from(String::new())),
                (_, F::Desktop | F::MidiEnabled | F::AutoOutputDelay) => {
                    state.set_port_config(id, key, Value::from(false))
                }
                (_, F::Connected) => state.set_port_config(id, key, Value::from(true)),
                (_, F::Disconnectable) => state.set_port_config(id, key, Value::from(false)),
                (_, F::Width) => {
                    state.set_port_config(id, key, Value::i64(i64::from(api::STRIP_UNITS)))
                }
                (_, F::Trim) => state.set_port_trim(id, 1.0),
                (_, F::OutputGain) => state.set_port_output_gain(id, api::DEFAULT_OUTPUT_GAIN),
                (_, F::Polarity) => state.set_port_polarity(id, Polarity::FLAT),
                (_, F::Balance) => state.set_port_balance(id, 0.0),
                (_, F::Analyze) => state.set_port_analyze(id, false),
                (_, F::Meter) => state.set_port_meter_insertion(id, Insertion::PostFaderEffects),
                (_, F::Monitor) => state.set_port_monitor(id, false),
                (_, F::OutputDelay) => state.set_port_output_delay(id, 0),
                (_, field) => return reset_fader(state, ControlTarget::Port { id }, field),
            }

            true
        }
        RawTarget::Bus { id } => {
            if !state.buses().lock().contains_key(&id) {
                return false;
            }

            let Some(field) = field else {
                return false;
            };

            match (removal, field) {
                (RawRemoval::Remove, _) => state.remove_bus_config(id, key),
                (_, F::Name) => state.set_bus_config(id, key, Value::from(String::new())),
                (_, F::Desktop | F::MidiEnabled) => {
                    state.set_bus_config(id, key, Value::from(false))
                }
                (_, F::Width) => {
                    state.set_bus_config(id, key, Value::i64(i64::from(api::STRIP_UNITS)))
                }
                (_, F::Balance) => state.set_bus_balance(id, 0.0),
                (_, F::Analyze) => state.set_bus_analyze(id, false),
                (_, F::Meter) => state.set_bus_meter_insertion(id, Insertion::PostFaderEffects),
                (_, field) => return reset_fader(state, ControlTarget::Bus { id }, field),
            }

            true
        }
        RawTarget::Dca { id } => {
            if !state.dcas().lock().contains_key(&id) {
                return false;
            }

            let Some(field) = field else {
                return false;
            };

            match (removal, field) {
                (RawRemoval::Remove, _) => state.remove_dca_config(id, key),
                (_, F::Name) => state.set_dca_config(id, key, Value::from(String::new())),
                (_, F::Desktop) => state.set_dca_config(id, key, Value::from(false)),
                (_, F::Width) => {
                    state.set_dca_config(id, key, Value::i64(i64::from(api::STRIP_UNITS)))
                }
                (_, field) => return reset_fader(state, ControlTarget::Dca { id }, field),
            }

            true
        }
        RawTarget::Send { bus, port } => {
            if !state
                .buses()
                .lock()
                .get(&bus)
                .is_some_and(|b| b.inputs.contains_key(&port))
            {
                return false;
            }

            match field {
                Some(F::Balance) => state.set_bus_input_balance(bus, port, 0.0),
                Some(F::Analyze) => state.set_bus_input_analyze(bus, port, false),
                Some(F::Meter) => {
                    state.set_bus_input_meter_insertion(bus, port, Insertion::PostFaderEffects)
                }
                Some(field) => {
                    return reset_fader(state, ControlTarget::BusInput { bus, port }, field);
                }
                None => return false,
            }

            true
        }
        RawTarget::Plugin { host, id } => {
            let parameter = {
                let plugins = state.plugins().lock();

                let Some(plugin) = plugins
                    .get(&host)
                    .and_then(|c| c.iter().find(|p| p.id == id))
                else {
                    return false;
                };

                dsp::descriptor(plugin.kind)
                    .params
                    .iter()
                    .find(|param| key.matches(param.key))
                    .map(|param| (param.key, param.encoded_default()))
            };

            match field.filter(|f| ConfigField::PLUGIN_ROW.contains(f)) {
                Some(F::Name) => state.set_plugin_name(host, id, ""),
                Some(F::Enabled) => state.set_plugin_enabled(host, id, true),
                Some(_) => return false,
                None => {
                    let Some((name, value)) = parameter else {
                        return false;
                    };

                    state.set_plugin_setting(host, id, name, &value);
                }
            }

            true
        }
        RawTarget::Track { id } => {
            let Some((gain, muted, soloed)) = state
                .tracks()
                .lock()
                .get(&id)
                .map(|t| (t.state.gain, t.state.muted, t.state.soloed))
            else {
                return false;
            };

            let Some(field) = field else {
                return false;
            };

            match (removal, field) {
                (RawRemoval::Remove, _) => state.remove_track_config(id, key),
                (_, F::Name) => state.set_track_config(id, key, Value::from(String::new())),
                (_, F::Height) => state.set_track_config(id, key, Value::i64(0)),
                (_, F::Fold) => state.set_track_fold(id, api::Fold::default()),
                (_, F::Capture) => state.set_track_capture(id, api::TrackCapture::Both),
                (_, F::Armed) => state.set_track_arm(id, false),
                (_, F::Gain) => state.set_track_state(id, 1.0, muted, soloed),
                (_, F::Mute) => state.set_track_state(id, gain, false, soloed),
                (_, F::Solo) => state.set_track_state(id, gain, muted, false),
                _ => return false,
            }

            true
        }
        RawTarget::Snippet { id } => {
            if !state
                .tracks()
                .lock()
                .values()
                .any(|t| t.snippets.contains_key(&id))
            {
                return false;
            }

            match field {
                Some(F::Name) => state.set_snippet_name(id, ""),
                Some(F::Mute) => state.set_snippet_mute(id, false),
                _ => return false,
            }

            true
        }
        RawTarget::BusOutput { .. } | RawTarget::DirectOut { .. } | RawTarget::Recording { .. } => {
            false
        }
    }
}

/// Put one of a fader's three values back where a fresh strip has it: unity
/// gain, unmuted, not soloed.
fn reset_fader(state: &SharedState<'_>, target: ControlTarget, field: ConfigField) -> bool {
    match field {
        ConfigField::Gain => state.update_state(target, |s| s.gain = 1.0),
        ConfigField::Mute => state.update_state(target, |s| s.mute = false),
        ConfigField::Solo => state.update_state(target, |s| s.solo = false),
        _ => return false,
    }

    true
}

/// List one row, unless it is an empty string: that is never stored (see
/// [`db::blank`]), so it reads as unset and has nothing to delete or reset.
fn push(out: &mut Vec<RawEntry>, key: ConfigKey, value: Value) {
    if db::blank(&value) {
        return;
    }

    out.push(RawEntry { key, value });
}
