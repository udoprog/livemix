//! What one keyed table's row actually holds.
//!
//! Everything livemix stores keyed is stored the same way — a `<thing>_config`
//! table of key against JSON payload — so one answer serves all of them, and
//! [`api::RawTarget`] is which row is being asked about.
//!
//! **Read off the same functions persistence reads off.** `db::port_value` and
//! the rest resolve one field of one strip against shared state, and what they
//! answer *is* what the next flush writes down; asking anything else here would
//! be a second opinion about what is stored, which is the one thing this surface
//! must not have. That is also why this is a question rather than a broadcast:
//! every one of these rows is already on the wire as the typed events that carry
//! the model, and nothing needs the stored form of them until somebody looks.

use api::{ConfigField, ConfigKey, RawEntry, RawTarget, SessionId, Value};

use crate::db;
use crate::shared::SharedState;

/// Everything stored against `target`, in key order, or `None` where the thing
/// being asked about is not there at all.
///
/// `session` is the session the asking client has joined, which is the only one
/// it may read: a client names no session for the same reason a write does not.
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

            // The session's own name and colours, which live on the session
            // rather than in the settings map beside them and land in the same
            // table; see `db::session_config_ops`.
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

            // A port's rules are `port_config` rows too — `graph-link[0x1f]`,
            // one whole `api::GraphLinkConfig` each — so they belong in the same
            // list rather than in a view of their own. This is the one place a
            // keyed value is a tree, which is what a JSON payload buys.
            for (&link_id, link) in state.graph_links().lock().iter() {
                if link.port != id {
                    continue;
                }

                if let Some(value) = api::value_of(&api::GraphLinkConfig {
                    channel: link.channel,
                    direction: link.direction,
                    rule: link.rule.clone(),
                    enabled: link.enabled,
                }) {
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

            // Where it stands in its chain, and then every parameter it has
            // stored. The two share one table and are told apart by being in
            // `PLUGIN_ROW`; see the schema for why they cannot collide.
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

    // In key order, which is the order the rows are read down. Sorted here
    // rather than by each arm: half of these come out of a `HashMap` and the
    // rest out of a fixed list, and a table whose rows move about between two
    // answers is one nobody can read.
    out.sort_by_key(|entry| entry.key);
    Some(out)
}

fn push(out: &mut Vec<RawEntry>, key: ConfigKey, value: Value) {
    out.push(RawEntry { key, value });
}
