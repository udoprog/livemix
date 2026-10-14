//! What one keyed table's row actually holds.

use api::{ConfigField, ConfigKey, Controller, RawEntry, RawTarget, SessionId, Value};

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

fn push(out: &mut Vec<RawEntry>, key: ConfigKey, value: Value) {
    out.push(RawEntry { key, value });
}
