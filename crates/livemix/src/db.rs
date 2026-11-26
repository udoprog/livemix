//! Persistence for the mixer configuration.

#![allow(clippy::type_complexity)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use api::{
    BusId, ChainHost, ChainPorts, Channel, ChannelMap, ConfigField, ConfigKey, DcaId, DcaTarget,
    Direction, GraphLinkId, Insertion, Kind, PluginId, PluginKey, PluginKind, PluginTap, Polarity,
    PortId, ProjectId, RecordingId, SessionId, Signal, SnippetId, Style, TrackId, TrackTarget,
    Value, ValueExt,
};
use parking_lot::Mutex;
use rust_embed::RustEmbed;
use sqll::{
    ExclusiveGuard, JournalMode, OpenOptions, Pool, PoolBuilder, Statements, Synchronous,
    TransactionBehavior, TypedStatement,
};

use crate::SharedClient;
use crate::config::{
    Bus, BusInput, BusOutput, Config, Dca, GraphLink, Plugin, Port, Session, Snippet, Track,
};
use crate::shared::{ClientEvent, PortOutput, SharedState};

/// The migration files embedded from `crates/livemix/migrations`, each a plain
/// `.sql` script. They are applied in ascending filename order, so new
/// migrations must sort after every existing one (the `YYYY-MM-DD-NN-` prefix
/// convention takes care of this).
#[derive(RustEmbed)]
#[folder = "migrations"]
struct MigrationFiles;

/// Kind discriminant for which strip a row names, stored in `dca_targets.kind`
/// and in `tracks.kind`.
const TARGET_PORT: i64 = 0;
/// A bus. Uses the `bus_id` column, with the port column left null.
const TARGET_BUS: i64 = 2;

/// One strip a row names, as the discriminant and the two nullable keys.
fn track_target(target: Option<TrackTarget>) -> (i64, Option<PortId>, Option<BusId>) {
    match target {
        Some(TrackTarget::Port { id }) => (TARGET_PORT, Some(id), None),
        Some(TrackTarget::Bus { id }) => (TARGET_BUS, None, Some(id)),
        None => (0, None, None),
    }
}

/// The other way round, and the same subtlety: the key decides, not the kind.
fn read_target(kind: i64, port_id: Option<PortId>, bus_id: Option<BusId>) -> Option<TrackTarget> {
    match kind {
        TARGET_PORT => port_id.map(|id| TrackTarget::Port { id }),
        TARGET_BUS => bus_id.map(|id| TrackTarget::Bus { id }),
        _ => None,
    }
}

/// Read-only prepared statements.
#[derive(Statements)]
#[sql(read_only)]
struct Read {
    #[sql = "SELECT key, value FROM config"]
    select_config: TypedStatement<(), (ConfigKey, String)>,
    #[sql = "SELECT value FROM config WHERE key = ?1"]
    select_config_payload: TypedStatement<(ConfigKey,), (String,)>,
    #[sql = "SELECT key, value FROM cache"]
    select_cache: TypedStatement<(), (ConfigKey, Vec<u8>)>,
    #[sql = "SELECT id FROM sessions"]
    select_sessions: TypedStatement<(), (SessionId,)>,
    #[sql = "SELECT id FROM sessions WHERE id = ?1"]
    select_session: TypedStatement<(SessionId,), (SessionId,)>,
    #[sql = "SELECT session_id, key, value FROM session_config"]
    select_session_config: TypedStatement<(), (SessionId, ConfigKey, String)>,
    #[sql = "SELECT key, value FROM session_config WHERE session_id = ?1 ORDER BY 1"]
    select_session_settings: TypedStatement<(SessionId,), (ConfigKey, String)>,
    #[sql = "SELECT id, direction FROM ports"]
    select_ports: TypedStatement<(), (PortId, Direction)>,
    #[sql = "SELECT port_id, key, value FROM port_config"]
    select_port_config: TypedStatement<(), (PortId, ConfigKey, String)>,
    #[sql = "SELECT id, signal FROM buses"]
    select_buses: TypedStatement<(), (BusId, Signal)>,
    #[sql = "SELECT bus_id, key, value FROM bus_config"]
    select_bus_config: TypedStatement<(), (BusId, ConfigKey, String)>,
    #[sql = "SELECT bus_id, from_port FROM bus_input_links"]
    select_bus_input_links: TypedStatement<(), (BusId, PortId)>,
    #[sql = "SELECT bus_id, from_port, key, value FROM bus_input_link_config"]
    select_bus_input_link_config: TypedStatement<(), (BusId, PortId, ConfigKey, String)>,
    #[sql = "SELECT bus_id, to_port FROM bus_output_links"]
    select_bus_output_links: TypedStatement<(), (BusId, PortId)>,
    #[sql = "SELECT bus_id, to_port, key, value FROM bus_output_link_config"]
    select_bus_output_link_config: TypedStatement<(), (BusId, PortId, ConfigKey, String)>,
    #[sql = "SELECT from_port, to_port FROM port_output_links"]
    select_port_output_links: TypedStatement<(), (PortId, PortId)>,
    #[sql = "SELECT from_port, to_port, key, value FROM port_output_link_config"]
    select_port_output_link_config: TypedStatement<(), (PortId, PortId, ConfigKey, String)>,
    #[sql = "SELECT id FROM dcas"]
    select_dcas: TypedStatement<(), (DcaId,)>,
    #[sql = "SELECT dca_id, key, value FROM dca_config"]
    select_dca_config: TypedStatement<(), (DcaId, ConfigKey, String)>,
    #[sql = "SELECT dca_id, kind, port_id, bus_id FROM dca_targets"]
    select_dca_targets: TypedStatement<(), (DcaId, i64, Option<PortId>, Option<BusId>)>,

    #[sql = "SELECT id, port_id, kind FROM port_plugins"]
    select_port_plugins: TypedStatement<(), (PluginId, PortId, String)>,
    #[sql = "SELECT plugin_id, input, source_port, insertion, channels FROM port_plugin_keys"]
    select_port_plugin_keys: TypedStatement<(), (PluginId, i64, PortId, Insertion, ChannelMap)>,
    #[sql = "SELECT plugin_id, input, source_plugin, channels, source_output"]
    #[sql = "FROM port_plugin_chain_keys"]
    select_port_plugin_chain_keys:
        TypedStatement<(), (PluginId, i64, PluginId, ChannelMap, Option<i64>)>,
    #[sql = "SELECT plugin_id, output, to_port, channels FROM port_plugin_taps"]
    select_port_plugin_taps: TypedStatement<(), (PluginId, i64, PortId, ChannelMap)>,
    #[sql = "SELECT plugin_id, output, to_bus, channels FROM port_plugin_bus_taps"]
    select_port_plugin_bus_taps: TypedStatement<(), (PluginId, i64, BusId, ChannelMap)>,
    #[sql = "SELECT plugin_id, key, value FROM port_plugin_config"]
    select_port_plugin_config: TypedStatement<(), (PluginId, String, String)>,

    #[sql = "SELECT id, bus_id, kind FROM bus_plugins"]
    select_bus_plugins: TypedStatement<(), (PluginId, BusId, String)>,
    #[sql = "SELECT plugin_id, input, source_port, insertion, channels FROM bus_plugin_keys"]
    select_bus_plugin_keys: TypedStatement<(), (PluginId, i64, PortId, Insertion, ChannelMap)>,
    #[sql = "SELECT plugin_id, input, source_plugin, channels, source_output"]
    #[sql = "FROM bus_plugin_chain_keys"]
    select_bus_plugin_chain_keys:
        TypedStatement<(), (PluginId, i64, PluginId, ChannelMap, Option<i64>)>,
    #[sql = "SELECT plugin_id, output, to_port, channels FROM bus_plugin_taps"]
    select_bus_plugin_taps: TypedStatement<(), (PluginId, i64, PortId, ChannelMap)>,
    #[sql = "SELECT plugin_id, key, value FROM bus_plugin_config"]
    select_bus_plugin_config: TypedStatement<(), (PluginId, String, String)>,

    #[sql = "SELECT id, kind, port_id, bus_id, feed_kind, feed_port_id, feed_bus_id FROM tracks"]
    select_tracks: TypedStatement<
        (),
        (
            TrackId,
            i64,
            Option<PortId>,
            Option<BusId>,
            i64,
            Option<PortId>,
            Option<BusId>,
        ),
    >,
    #[sql = "SELECT track_id, key, value FROM track_config"]
    select_track_config: TypedStatement<(), (TrackId, ConfigKey, String)>,
    #[sql = "SELECT id, track_id, recording_id FROM snippets"]
    select_snippets: TypedStatement<(), (SnippetId, TrackId, RecordingId)>,
    #[sql = "SELECT snippet_id, key, value FROM snippet_config"]
    select_snippet_config: TypedStatement<(), (SnippetId, String, String)>,
    #[sql = "SELECT id FROM recordings"]
    select_recordings: TypedStatement<(), (RecordingId,)>,
    #[sql = "SELECT recording_id, key, value FROM recording_config"]
    select_recording_config: TypedStatement<(), (RecordingId, ConfigKey, String)>,
    #[sql = "SELECT recording_id, at, action, outcome, detail FROM recording_history ORDER BY at DESC, id ASC"]
    select_recording_history:
        TypedStatement<(), (RecordingId, i64, String, String, Option<String>)>,
    #[sql = "SELECT id FROM projects"]
    select_projects: TypedStatement<(), (ProjectId,)>,
    #[sql = "SELECT project_id, key, value FROM project_config"]
    select_project_config: TypedStatement<(), (ProjectId, ConfigKey, String)>,
    #[sql = "SELECT name FROM project_folders"]
    select_project_folders: TypedStatement<(), (String,)>,
    #[sql = "SELECT project_id, name FROM library_folders"]
    select_library_folders: TypedStatement<(), (i64, String)>,
    #[sql = "SELECT project_id, id, kind, port_id, bus_id, feed_kind, feed_port_id, feed_bus_id FROM project_tracks"]
    select_project_tracks: TypedStatement<
        (),
        (
            ProjectId,
            TrackId,
            i64,
            Option<PortId>,
            Option<BusId>,
            i64,
            Option<PortId>,
            Option<BusId>,
        ),
    >,
    #[sql = "SELECT project_id, track_id, key, value FROM project_track_config"]
    select_project_track_config: TypedStatement<(), (ProjectId, TrackId, ConfigKey, String)>,
    #[sql = "SELECT project_id, id, track_id, recording_id FROM project_snippets"]
    select_project_snippets: TypedStatement<(), (ProjectId, SnippetId, TrackId, RecordingId)>,
    #[sql = "SELECT project_id, snippet_id, key, value FROM project_snippet_config"]
    select_project_snippet_config: TypedStatement<(), (ProjectId, SnippetId, String, String)>,

    #[sql = "SELECT file, pass, at FROM retired_takes"]
    select_retired_takes: TypedStatement<(), (String, String, i64)>,

    #[sql = "SELECT name FROM done"]
    select_done: TypedStatement<(), (String,)>,
}

/// Every configuration row a session carries. A session is a view rather than
/// anything in the graph, so it is a name and a pair of colours and no more.
fn session_config_ops(s: &Session) -> impl Iterator<Item = Op> + '_ {
    [
        (ConfigField::Name, Value::from(s.name.clone())),
        (ConfigField::Color, Value::from(s.style.color.to_string())),
        (
            ConfigField::TextColor,
            Value::from(s.style.text_color.to_string()),
        ),
    ]
    .into_iter()
    .map(|(field, value)| Op::UpsertSessionConfig {
        id: s.id,
        key: field.key(),
        value,
    })
}

/// Read/write prepared statements. Embeds the read statements so a write guard
/// can also read.
#[derive(Statements)]
struct Write {
    #[sql = "INSERT INTO config (key, value) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(key) DO UPDATE SET value = excluded.value"]
    upsert_config: TypedStatement<(ConfigKey, String), ()>,

    #[sql = "INSERT INTO cache (key, value) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(key) DO UPDATE SET value = excluded.value"]
    upsert_cache: TypedStatement<(ConfigKey, Vec<u8>), ()>,

    #[sql = "INSERT INTO sessions (id) VALUES (?) ON CONFLICT(id) DO NOTHING"]
    upsert_session: TypedStatement<(SessionId,), ()>,
    #[sql = "DELETE FROM sessions WHERE id = ?"]
    delete_session: TypedStatement<(SessionId,), ()>,
    #[sql = "INSERT INTO session_config (session_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(session_id, key) DO UPDATE SET value = excluded.value"]
    upsert_session_config: TypedStatement<(SessionId, ConfigKey, String), ()>,
    #[sql = "DELETE FROM config WHERE key = ?"]
    delete_config: TypedStatement<(ConfigKey,), ()>,
    #[sql = "DELETE FROM session_config WHERE session_id = ? AND key = ?"]
    delete_session_setting: TypedStatement<(SessionId, ConfigKey), ()>,

    #[sql = "INSERT INTO ports (id, direction) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET direction = excluded.direction"]
    upsert_port: TypedStatement<(PortId, Direction), ()>,
    #[sql = "DELETE FROM ports WHERE id = ?"]
    delete_port: TypedStatement<(PortId,), ()>,

    #[sql = "INSERT INTO port_config (port_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(port_id, key) DO UPDATE SET value = excluded.value"]
    upsert_port_config: TypedStatement<(PortId, ConfigKey, String), ()>,

    #[sql = "INSERT INTO buses (id, signal) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET signal = excluded.signal"]
    upsert_bus: TypedStatement<(BusId, Signal), ()>,

    #[sql = "INSERT INTO bus_config (bus_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(bus_id, key) DO UPDATE SET value = excluded.value"]
    upsert_bus_config: TypedStatement<(BusId, ConfigKey, String), ()>,

    #[sql = "DELETE FROM bus_config WHERE bus_id = ? AND key = ?"]
    delete_bus_config: TypedStatement<(BusId, ConfigKey), ()>,
    #[sql = "DELETE FROM buses WHERE id = ?"]
    delete_bus: TypedStatement<(BusId,), ()>,
    #[sql = "DELETE FROM bus_input_links WHERE bus_id = ?"]
    delete_bus_input_links_for_bus: TypedStatement<(BusId,), ()>,
    #[sql = "DELETE FROM bus_output_links WHERE bus_id = ?"]
    delete_bus_output_links_for_bus: TypedStatement<(BusId,), ()>,

    #[sql = "INSERT INTO bus_input_links (bus_id, from_port) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(bus_id, from_port) DO NOTHING"]
    upsert_bus_input_link: TypedStatement<(BusId, PortId), ()>,
    #[sql = "INSERT INTO bus_input_link_config (bus_id, from_port, key, value) VALUES (?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(bus_id, from_port, key) DO UPDATE SET value = excluded.value"]
    upsert_bus_input_link_config: TypedStatement<(BusId, PortId, ConfigKey, String), ()>,

    #[sql = "INSERT INTO bus_output_links (bus_id, to_port) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(bus_id, to_port) DO NOTHING"]
    upsert_bus_output_link: TypedStatement<(BusId, PortId), ()>,
    #[sql = "INSERT INTO bus_output_link_config (bus_id, to_port, key, value) VALUES (?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(bus_id, to_port, key) DO UPDATE SET value = excluded.value"]
    upsert_bus_output_link_config: TypedStatement<(BusId, PortId, ConfigKey, String), ()>,

    #[sql = "INSERT INTO port_output_links (from_port, to_port) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(from_port, to_port) DO NOTHING"]
    upsert_port_output_link: TypedStatement<(PortId, PortId), ()>,
    #[sql = "INSERT INTO port_output_link_config (from_port, to_port, key, value) VALUES (?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(from_port, to_port, key) DO UPDATE SET value = excluded.value"]
    upsert_port_output_link_config: TypedStatement<(PortId, PortId, ConfigKey, String), ()>,

    #[sql = "INSERT INTO dcas (id) VALUES (?) ON CONFLICT(id) DO NOTHING"]
    upsert_dca: TypedStatement<(DcaId,), ()>,
    #[sql = "INSERT INTO dca_config (dca_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(dca_id, key) DO UPDATE SET value = excluded.value"]
    upsert_dca_config: TypedStatement<(DcaId, ConfigKey, String), ()>,

    #[sql = "DELETE FROM dca_config WHERE dca_id = ? AND key = ?"]
    delete_dca_config: TypedStatement<(DcaId, ConfigKey), ()>,
    #[sql = "DELETE FROM dcas WHERE id = ?"]
    delete_dca: TypedStatement<(DcaId,), ()>,

    #[sql = "INSERT INTO dca_targets (dca_id, kind, port_id, bus_id) VALUES (?, ?, ?, ?)"]
    insert_dca_target: TypedStatement<(DcaId, i64, Option<PortId>, Option<BusId>), ()>,
    #[sql = "DELETE FROM dca_targets WHERE dca_id = ? AND kind = 0 AND port_id = ?"]
    delete_dca_port_target: TypedStatement<(DcaId, PortId), ()>,
    #[sql = "DELETE FROM dca_targets WHERE dca_id = ? AND kind = 2 AND bus_id = ?"]
    delete_dca_bus_target: TypedStatement<(DcaId, BusId), ()>,

    #[sql = "DELETE FROM port_config WHERE port_id = ? AND key = ?"]
    delete_port_config: TypedStatement<(PortId, ConfigKey), ()>,

    #[sql = "INSERT INTO port_plugins (id, port_id, kind) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET port_id = excluded.port_id, kind = excluded.kind"]
    upsert_port_plugin: TypedStatement<(PluginId, PortId, PluginKind), ()>,
    #[sql = "DELETE FROM port_plugins WHERE id = ?"]
    delete_port_plugin: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO port_plugin_taps (plugin_id, output, to_port, channels)"]
    #[sql = "VALUES (?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, output, to_port) DO UPDATE SET channels = excluded.channels"]
    upsert_port_plugin_tap: TypedStatement<(PluginId, i64, PortId, ChannelMap), ()>,
    #[sql = "DELETE FROM port_plugin_taps WHERE plugin_id = ?"]
    delete_port_plugin_taps: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO port_plugin_bus_taps (plugin_id, output, to_bus, channels)"]
    #[sql = "VALUES (?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, output, to_bus) DO UPDATE SET channels = excluded.channels"]
    upsert_port_plugin_bus_tap: TypedStatement<(PluginId, i64, BusId, ChannelMap), ()>,
    #[sql = "DELETE FROM port_plugin_bus_taps WHERE plugin_id = ?"]
    delete_port_plugin_bus_taps: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO port_plugin_keys (plugin_id, input, source_port, insertion, channels)"]
    #[sql = "VALUES (?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, input) DO UPDATE SET source_port = excluded.source_port,"]
    #[sql = "insertion = excluded.insertion, channels = excluded.channels"]
    upsert_port_plugin_key: TypedStatement<(PluginId, i64, PortId, Insertion, ChannelMap), ()>,
    #[sql = "DELETE FROM port_plugin_keys WHERE plugin_id = ?"]
    delete_port_plugin_keys: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO port_plugin_chain_keys"]
    #[sql = "(plugin_id, input, source_plugin, channels, source_output)"]
    #[sql = "VALUES (?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, input) DO UPDATE SET source_plugin = excluded.source_plugin,"]
    #[sql = "channels = excluded.channels, source_output = excluded.source_output"]
    upsert_port_plugin_chain_key:
        TypedStatement<(PluginId, i64, PluginId, ChannelMap, Option<i64>), ()>,
    #[sql = "DELETE FROM port_plugin_chain_keys WHERE plugin_id = ?"]
    delete_port_plugin_chain_keys: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO port_plugin_config (plugin_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, key) DO UPDATE SET value = excluded.value"]
    upsert_port_plugin_setting: TypedStatement<(PluginId, String, String), ()>,
    #[sql = "DELETE FROM port_plugin_config WHERE plugin_id = ? AND key = ?"]
    delete_port_plugin_setting: TypedStatement<(PluginId, String), ()>,

    #[sql = "INSERT INTO bus_plugins (id, bus_id, kind) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET bus_id = excluded.bus_id, kind = excluded.kind"]
    upsert_bus_plugin: TypedStatement<(PluginId, BusId, PluginKind), ()>,
    #[sql = "DELETE FROM bus_plugins WHERE id = ?"]
    delete_bus_plugin: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO bus_plugin_taps (plugin_id, output, to_port, channels)"]
    #[sql = "VALUES (?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, output, to_port) DO UPDATE SET channels = excluded.channels"]
    upsert_bus_plugin_tap: TypedStatement<(PluginId, i64, PortId, ChannelMap), ()>,
    #[sql = "DELETE FROM bus_plugin_taps WHERE plugin_id = ?"]
    delete_bus_plugin_taps: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO bus_plugin_keys (plugin_id, input, source_port, insertion, channels)"]
    #[sql = "VALUES (?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, input) DO UPDATE SET source_port = excluded.source_port,"]
    #[sql = "insertion = excluded.insertion, channels = excluded.channels"]
    upsert_bus_plugin_key: TypedStatement<(PluginId, i64, PortId, Insertion, ChannelMap), ()>,
    #[sql = "DELETE FROM bus_plugin_keys WHERE plugin_id = ?"]
    delete_bus_plugin_keys: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO bus_plugin_chain_keys"]
    #[sql = "(plugin_id, input, source_plugin, channels, source_output)"]
    #[sql = "VALUES (?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, input) DO UPDATE SET source_plugin = excluded.source_plugin,"]
    #[sql = "channels = excluded.channels, source_output = excluded.source_output"]
    upsert_bus_plugin_chain_key:
        TypedStatement<(PluginId, i64, PluginId, ChannelMap, Option<i64>), ()>,
    #[sql = "DELETE FROM bus_plugin_chain_keys WHERE plugin_id = ?"]
    delete_bus_plugin_chain_keys: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO bus_plugin_config (plugin_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, key) DO UPDATE SET value = excluded.value"]
    upsert_bus_plugin_setting: TypedStatement<(PluginId, String, String), ()>,
    #[sql = "DELETE FROM bus_plugin_config WHERE plugin_id = ? AND key = ?"]
    delete_bus_plugin_setting: TypedStatement<(PluginId, String), ()>,

    #[sql = "INSERT INTO tracks (id, kind, port_id, bus_id, feed_kind, feed_port_id, feed_bus_id)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET kind = excluded.kind,"]
    #[sql = "port_id = excluded.port_id, bus_id = excluded.bus_id,"]
    #[sql = "feed_kind = excluded.feed_kind, feed_port_id = excluded.feed_port_id,"]
    #[sql = "feed_bus_id = excluded.feed_bus_id"]
    upsert_track: TypedStatement<
        (
            TrackId,
            i64,
            Option<PortId>,
            Option<BusId>,
            i64,
            Option<PortId>,
            Option<BusId>,
        ),
        (),
    >,
    #[sql = "INSERT INTO track_config (track_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(track_id, key) DO UPDATE SET value = excluded.value"]
    upsert_track_config: TypedStatement<(TrackId, ConfigKey, String), ()>,

    #[sql = "DELETE FROM track_config WHERE track_id = ? AND key = ?"]
    delete_track_config: TypedStatement<(TrackId, ConfigKey), ()>,
    #[sql = "DELETE FROM tracks WHERE id = ?"]
    delete_track: TypedStatement<(TrackId,), ()>,

    #[sql = "INSERT INTO snippets (id, track_id, recording_id) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET track_id = excluded.track_id,"]
    #[sql = "recording_id = excluded.recording_id"]
    upsert_snippet: TypedStatement<(SnippetId, TrackId, RecordingId), ()>,
    #[sql = "INSERT INTO snippet_config (snippet_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(snippet_id, key) DO UPDATE SET value = excluded.value"]
    upsert_snippet_config: TypedStatement<(SnippetId, ConfigKey, String), ()>,
    #[sql = "DELETE FROM snippet_config WHERE snippet_id = ? AND key = ?"]
    delete_snippet_config: TypedStatement<(SnippetId, ConfigKey), ()>,
    #[sql = "DELETE FROM snippets WHERE id = ?"]
    delete_snippet: TypedStatement<(SnippetId,), ()>,
    #[sql = "INSERT INTO recordings (id) VALUES (?) ON CONFLICT(id) DO NOTHING"]
    upsert_recording: TypedStatement<(RecordingId,), ()>,
    #[sql = "INSERT INTO recording_config (recording_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(recording_id, key) DO UPDATE SET value = excluded.value"]
    upsert_recording_config: TypedStatement<(RecordingId, ConfigKey, String), ()>,
    #[sql = "DELETE FROM recording_config WHERE recording_id = ? AND key = ?"]
    delete_recording_config: TypedStatement<(RecordingId, ConfigKey), ()>,
    #[sql = "DELETE FROM recordings WHERE id = ?"]
    delete_recording: TypedStatement<(RecordingId,), ()>,
    #[sql = "DELETE FROM recording_history WHERE recording_id = ?"]
    delete_recording_history: TypedStatement<(RecordingId,), ()>,
    #[sql = "INSERT INTO recording_history (recording_id, at, action, outcome, detail) VALUES (?, ?, ?, ?, ?)"]
    insert_recording_history:
        TypedStatement<(RecordingId, i64, String, String, Option<String>), ()>,

    #[sql = "INSERT INTO projects (id) VALUES (?) ON CONFLICT(id) DO NOTHING"]
    upsert_project: TypedStatement<(ProjectId,), ()>,
    #[sql = "INSERT INTO project_config (project_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(project_id, key) DO UPDATE SET value = excluded.value"]
    upsert_project_config: TypedStatement<(ProjectId, ConfigKey, String), ()>,
    #[sql = "DELETE FROM project_config WHERE project_id = ? AND key = ?"]
    delete_project_config: TypedStatement<(ProjectId, ConfigKey), ()>,
    #[sql = "DELETE FROM projects WHERE id = ?"]
    delete_project: TypedStatement<(ProjectId,), ()>,
    #[sql = "INSERT INTO project_folders (name) VALUES (?) ON CONFLICT(name) DO NOTHING"]
    insert_project_folder: TypedStatement<(String,), ()>,
    #[sql = "DELETE FROM project_folders"]
    delete_project_folders: TypedStatement<(), ()>,
    #[sql = "INSERT INTO library_folders (project_id, name) VALUES (?, ?) ON CONFLICT DO NOTHING"]
    insert_library_folder: TypedStatement<(i64, String), ()>,
    #[sql = "DELETE FROM library_folders"]
    delete_library_folders: TypedStatement<(), ()>,
    #[sql = "DELETE FROM project_tracks WHERE project_id = ?"]
    delete_project_tracks: TypedStatement<(ProjectId,), ()>,
    #[sql = "DELETE FROM project_track_config WHERE project_id = ?"]
    delete_project_track_config: TypedStatement<(ProjectId,), ()>,
    #[sql = "DELETE FROM project_snippets WHERE project_id = ?"]
    delete_project_snippets: TypedStatement<(ProjectId,), ()>,
    #[sql = "DELETE FROM project_snippet_config WHERE project_id = ?"]
    delete_project_snippet_config: TypedStatement<(ProjectId,), ()>,
    #[sql = "INSERT INTO project_tracks (project_id, id, kind, port_id, bus_id, feed_kind, feed_port_id, feed_bus_id)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?, ?)"]
    insert_project_track: TypedStatement<
        (
            ProjectId,
            TrackId,
            i64,
            Option<PortId>,
            Option<BusId>,
            i64,
            Option<PortId>,
            Option<BusId>,
        ),
        (),
    >,
    #[sql = "INSERT INTO project_track_config (project_id, track_id, key, value) VALUES (?, ?, ?, ?)"]
    insert_project_track_config: TypedStatement<(ProjectId, TrackId, ConfigKey, String), ()>,
    #[sql = "INSERT INTO project_snippets (project_id, id, track_id, recording_id) VALUES (?, ?, ?, ?)"]
    insert_project_snippet: TypedStatement<(ProjectId, SnippetId, TrackId, RecordingId), ()>,
    #[sql = "INSERT INTO project_snippet_config (project_id, snippet_id, key, value) VALUES (?, ?, ?, ?)"]
    insert_project_snippet_config: TypedStatement<(ProjectId, SnippetId, ConfigKey, String), ()>,

    #[sql = "INSERT INTO retired_takes (file, pass, at) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(file) DO UPDATE SET pass = excluded.pass, at = excluded.at"]
    upsert_retired_take: TypedStatement<(String, String, i64), ()>,
    #[sql = "DELETE FROM retired_takes WHERE file = ?"]
    delete_retired_take: TypedStatement<(String,), ()>,

    #[sql = "INSERT OR IGNORE INTO done (name) VALUES (?)"]
    insert_done: TypedStatement<(String,), ()>,

    #[sql = "UPDATE retired_takes SET file = ? WHERE file = ?"]
    rename_retired_take: TypedStatement<(String, String), ()>,
}

/// One saved take, as the rows that hold it: the `project_snippets` row and one
/// keyed row per field of [`ConfigField::SNIPPET_ROW`], the versioned parts
/// envelope among them.
struct ProjectSnippetRow {
    id: SnippetId,
    recording_id: RecordingId,
    config: Vec<(ConfigKey, Value)>,
}

/// One saved lane, as the rows that hold it, and the takes on it.
struct ProjectTrackRow {
    id: TrackId,
    target: Option<TrackTarget>,
    feed: Option<TrackTarget>,
    config: Vec<(ConfigKey, Value)>,
    snippets: Vec<ProjectSnippetRow>,
}

/// A single persisted change, produced by draining client events and applied to
/// the write connection in one batch.
enum Op {
    UpsertConfig {
        key: ConfigKey,
        value: Value,
    },
    UpsertCache {
        key: ConfigKey,
        value: Vec<u8>,
    },
    UpsertSession(SessionId),
    UpsertSessionConfig {
        id: SessionId,
        key: ConfigKey,
        value: Value,
    },
    RemoveConfig {
        key: ConfigKey,
    },
    RemoveSessionSetting {
        id: SessionId,
        key: ConfigKey,
    },
    RemoveSession(SessionId),
    UpsertPort {
        id: PortId,
        direction: Direction,
    },
    UpsertPortConfig {
        id: PortId,
        key: ConfigKey,
        value: Value,
    },
    RemovePort(PortId),
    UpsertBus {
        id: BusId,
        signal: Signal,
    },
    UpsertBusConfig {
        id: BusId,
        key: ConfigKey,
        value: Value,
    },
    RemoveBus(BusId),
    UpsertDca {
        id: DcaId,
    },
    UpsertDcaConfig {
        id: DcaId,
        key: ConfigKey,
        value: Value,
    },
    RemoveDca(DcaId),
    AssignDcaTarget {
        dca_id: DcaId,
        target: DcaTarget,
        assigned: bool,
    },
    UpsertBusInput {
        bus_id: BusId,
        from: PortId,
    },
    UpsertBusInputConfig {
        bus_id: BusId,
        from: PortId,
        key: ConfigKey,
        value: Value,
    },
    UpsertBusOutput {
        bus_id: BusId,
        to: PortId,
    },
    UpsertBusOutputConfig {
        bus_id: BusId,
        to: PortId,
        key: ConfigKey,
        value: Value,
    },
    UpsertPortOutput {
        from: PortId,
        to: PortId,
    },
    UpsertPortOutputConfig {
        from: PortId,
        to: PortId,
        key: ConfigKey,
        value: Value,
    },
    RemovePortConfig {
        id: PortId,
        key: ConfigKey,
    },
    RemoveBusConfig {
        id: BusId,
        key: ConfigKey,
    },
    RemoveDcaConfig {
        id: DcaId,
        key: ConfigKey,
    },
    RemoveTrackConfig {
        id: TrackId,
        key: ConfigKey,
    },
    UpsertPlugin {
        host: ChainHost,
        id: PluginId,
        kind: PluginKind,
    },
    ReplacePluginKeys {
        host: ChainHost,
        id: PluginId,
        keys: Vec<PluginKey>,
    },
    ReplacePluginTaps {
        host: ChainHost,
        id: PluginId,
        taps: Vec<PluginTap>,
    },
    RemovePlugin {
        host: ChainHost,
        id: PluginId,
    },
    UpsertPluginSetting {
        host: ChainHost,
        id: PluginId,
        key: String,
        value: Value,
    },
    UpsertTrack {
        id: TrackId,
        target: Option<TrackTarget>,
        feed: Option<TrackTarget>,
    },
    UpsertTrackConfig {
        id: TrackId,
        key: ConfigKey,
        value: Value,
    },
    RemoveTrack(TrackId),
    UpsertSnippet {
        id: SnippetId,
        track_id: TrackId,
        recording_id: RecordingId,
    },
    UpsertSnippetConfig {
        id: SnippetId,
        key: ConfigKey,
        value: Value,
    },
    RemoveSnippet(SnippetId),
    UpsertRecording {
        id: RecordingId,
    },
    UpsertRecordingConfig {
        id: RecordingId,
        key: ConfigKey,
        value: Value,
    },
    RemoveRecording(RecordingId),
    UpsertProject {
        id: ProjectId,
    },
    UpsertProjectConfig {
        id: ProjectId,
        key: ConfigKey,
        value: Value,
    },
    /// **Everything a project holds, written whole.** A project is only ever
    /// saved entire, so the arrangement is replaced rather than reconciled:
    /// there is no edit to a saved lane, only a newer save of the timeline.
    ReplaceProjectTracks {
        id: ProjectId,
        tracks: Vec<ProjectTrackRow>,
    },
    RemoveProject(ProjectId),
    /// **Every project folder, written whole.** The set is a handful of names
    /// with nothing else about them, so a change to it is cheaper to write
    /// out than to reconcile row by row.
    ReplaceProjectFolders {
        folders: Vec<String>,
    },
    /// Every Library folder the desk keeps, written whole for the same reason
    /// as [`Op::ReplaceProjectFolders`].
    ReplaceLibraryFolders {
        folders: Vec<(Option<ProjectId>, String)>,
    },
    ReplaceRecordingHistory {
        id: RecordingId,
        entries: Vec<api::RecordingHistoryEntry>,
    },
}

/// The last word on one identity: that it is there and should be written down as
/// it now stands, or that it is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tense {
    Present,
    Removed,
}

/// One thing that has changed, named rather than described.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Config(ConfigKey),
    Session(SessionId),
    SessionConfig(SessionId, ConfigKey),
    SessionSetting(SessionId, ConfigKey),
    Port(PortId),
    PortConfig(PortId, ConfigKey),
    PortOrder,
    Bus(BusId),
    BusConfig(BusId, ConfigKey),
    BusOrder,
    Dca(DcaId),
    DcaConfig(DcaId, ConfigKey),
    DcaOrder,
    BusInput(BusId, PortId),
    BusOutput(BusId, PortId),
    PortOutput(PortId, PortId),
    DcaTarget(DcaId, DcaTarget),
    GraphLink(PortId, GraphLinkId),
    Chain(ChainHost),
    Plugin(ChainHost, PluginId),
    PluginSetting(ChainHost, PluginId, ConfigKey),
    Track(TrackId),
    TrackConfig(TrackId, ConfigKey),
    TrackOrder,
    Recording(RecordingId),
    Snippet(SnippetId),
    Project(ProjectId),
    ProjectFolders,
    LibraryFolders,
    History,
}

/// Everything owed to the database, coalesced.
#[derive(Default)]
struct Pending {
    keys: BTreeMap<Key, Tense>,
    state_dirty: bool,
}

impl Pending {
    /// Whether there is nothing to write.
    fn is_empty(&self) -> bool {
        self.keys.is_empty() && !self.state_dirty
    }

    /// Take everything the client has to say, without touching the database and
    /// without locking any of the state the events name.
    fn drain(&mut self, client: &SharedClient) {
        while let Some((_, ev)) = client.next() {
            let (key, tense) = match ev {
                ClientEvent::ConfigChanged(key) => (Key::Config(key), Tense::Present),
                ClientEvent::ConfigRemoved(key) => (Key::Config(key), Tense::Removed),
                ClientEvent::SessionUpdated(id) => (Key::Session(id), Tense::Present),
                ClientEvent::SessionRemoved(id) => (Key::Session(id), Tense::Removed),
                ClientEvent::SessionConfigChanged(id, key) => {
                    (Key::SessionConfig(id, key), Tense::Present)
                }
                ClientEvent::SessionSettingChanged(id, key) => {
                    (Key::SessionSetting(id, key), Tense::Present)
                }
                ClientEvent::SessionSettingRemoved(id, key) => {
                    (Key::SessionSetting(id, key), Tense::Removed)
                }
                ClientEvent::PortUpdated(id) => (Key::Port(id), Tense::Present),
                ClientEvent::PortRemoved(id) => (Key::Port(id), Tense::Removed),
                ClientEvent::PortConfigChanged(id, key) => {
                    (Key::PortConfig(id, key), Tense::Present)
                }
                ClientEvent::PortConfigRemoved(id, key) => {
                    (Key::PortConfig(id, key), Tense::Removed)
                }
                ClientEvent::PortsReordered => (Key::PortOrder, Tense::Present),
                ClientEvent::BusUpdated(id) => (Key::Bus(id), Tense::Present),
                ClientEvent::BusRemoved(id) => (Key::Bus(id), Tense::Removed),
                ClientEvent::BusConfigChanged(id, key) => (Key::BusConfig(id, key), Tense::Present),
                ClientEvent::BusConfigRemoved(id, key) => (Key::BusConfig(id, key), Tense::Removed),
                ClientEvent::BusesReordered => (Key::BusOrder, Tense::Present),
                ClientEvent::DcaUpdated(id) => (Key::Dca(id), Tense::Present),
                ClientEvent::DcaRemoved(id) => (Key::Dca(id), Tense::Removed),
                ClientEvent::DcaConfigChanged(id, key) => (Key::DcaConfig(id, key), Tense::Present),
                ClientEvent::DcaConfigRemoved(id, key) => (Key::DcaConfig(id, key), Tense::Removed),
                ClientEvent::DcasReordered => (Key::DcaOrder, Tense::Present),
                ClientEvent::DcaAssigned(dca_id, target, assigned) => (
                    Key::DcaTarget(dca_id, target),
                    if assigned {
                        Tense::Present
                    } else {
                        Tense::Removed
                    },
                ),
                ClientEvent::BusInputUpdated(bus_id, port) => {
                    (Key::BusInput(bus_id, port), Tense::Present)
                }
                ClientEvent::BusOutputUpdated(bus_id, port) => {
                    (Key::BusOutput(bus_id, port), Tense::Present)
                }
                ClientEvent::PortOutputUpdated(from, to) => {
                    (Key::PortOutput(from, to), Tense::Present)
                }
                ClientEvent::GraphLinkUpdated(port, id) => {
                    (Key::GraphLink(port, id), Tense::Present)
                }
                ClientEvent::GraphLinkRemoved(port, id) => {
                    (Key::GraphLink(port, id), Tense::Removed)
                }
                ClientEvent::PluginsChanged(host) | ClientEvent::PluginAdded(host, _) => {
                    (Key::Chain(host), Tense::Present)
                }
                ClientEvent::PluginRemoved(host, id) => (Key::Plugin(host, id), Tense::Removed),
                ClientEvent::PluginSettingChanged {
                    host,
                    plugin_id,
                    key,
                    ..
                } => (Key::PluginSetting(host, plugin_id, key), Tense::Present),
                ClientEvent::TrackUpdated(id) => (Key::Track(id), Tense::Present),
                ClientEvent::TrackRemoved(id) => (Key::Track(id), Tense::Removed),
                ClientEvent::TrackConfigChanged(id, key) => {
                    (Key::TrackConfig(id, key), Tense::Present)
                }
                ClientEvent::TrackConfigRemoved(id, key) => {
                    (Key::TrackConfig(id, key), Tense::Removed)
                }
                ClientEvent::TracksReordered => (Key::TrackOrder, Tense::Present),
                ClientEvent::SnippetUpdated(id) => (Key::Snippet(id), Tense::Present),
                ClientEvent::SnippetRemoved(_, id) => (Key::Snippet(id), Tense::Removed),
                ClientEvent::HistoryChanged => (Key::History, Tense::Present),
                ClientEvent::RecordingUpdated(id) => (Key::Recording(id), Tense::Present),
                ClientEvent::RecordingRemoved(id) => (Key::Recording(id), Tense::Removed),
                ClientEvent::ProjectFoldersChanged => (Key::ProjectFolders, Tense::Present),
                ClientEvent::LibraryFoldersChanged => (Key::LibraryFolders, Tense::Present),
                ClientEvent::ProjectUpdated(id) => (Key::Project(id), Tense::Present),
                ClientEvent::ProjectRemoved(id) => (Key::Project(id), Tense::Removed),
                ClientEvent::CurrentProjectChanged
                | ClientEvent::PortCarriesChanged(_)
                | ClientEvent::PortPlayerChanged(_)
                | ClientEvent::BusPlayerChanged(_)
                | ClientEvent::BusCarriesChanged(_)
                | ClientEvent::GraphNodeUpdated(_)
                | ClientEvent::GraphNodeRemoved(_)
                | ClientEvent::GraphPortUpdated(_)
                | ClientEvent::GraphPortRemoved(_)
                | ClientEvent::VirtualInstrumentReady
                | ClientEvent::AuditionReady
                | ClientEvent::GraphLinkReapplied(_)
                | ClientEvent::ForeignLinksChanged
                | ClientEvent::SharedDevicesChanged
                | ClientEvent::AnalyzerSettingChanged { .. }
                | ClientEvent::AnalyzerViewRemoved { .. }
                | ClientEvent::PluginOutViewChanged { .. }
                | ClientEvent::PluginOutViewRemoved { .. }
                | ClientEvent::SessionPresenceChanged
                | ClientEvent::JoinSession(_)
                | ClientEvent::TransportChanged
                | ClientEvent::MidiPanic
                | ClientEvent::MidiLearnChanged
                | ClientEvent::PeersChanged
                | ClientEvent::ForceQuantum { .. } => {
                    continue;
                }
            };

            self.keys.insert(key, tense);
        }

        self.state_dirty |= client.take_state_dirty().is_some();
    }

    /// Everything owed, as the ops that state it. Leaves `keys` and
    /// `state_dirty` exactly as they were -- call [`clear`](Self::clear) once
    /// the ops this returned are durably written. Left alone, a batch a
    /// failed write couldn't land is retried whole by the next call, and
    /// anything the client adds before then coalesces into the same keys and
    /// is written with its current value rather than the one seen here.
    fn resolve(&self, state: &SharedState<'_>) -> Vec<Op> {
        let mut ops = Vec::new();
        let mut removed = Vec::new();

        for (&key, &tense) in &self.keys {
            match tense {
                Tense::Present => present_ops(state, key, &mut ops),
                Tense::Removed => removed.push(key),
            }
        }

        if self.state_dirty {
            restate_mixer(state, &mut ops);
        }

        for key in removed.into_iter().rev() {
            removed_ops(key, &mut ops);
        }

        ops
    }

    /// Drop everything owed. Call only once [`resolve`](Self::resolve)'s ops
    /// have actually been written -- this is what lets a failed flush retry
    /// rather than lose the batch.
    fn clear(&mut self) {
        self.keys.clear();
        self.state_dirty = false;
    }
}

/// Whether opening the database may bring one into being, or must find one
/// already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Create {
    Yes,
    No,
}

impl Create {
    fn is_yes(self) -> bool {
        matches!(self, Create::Yes)
    }
}

/// Handle to the configuration database.
#[derive(Clone)]
pub struct Db {
    pool: Arc<Pool<Read, Write>>,
    pending: Arc<Mutex<Pending>>,
    desk: bool,
    tutorial: bool,
    /// Make the next [`Db::move_files`] fail at its commit, for a test of
    /// what a move does when the database will not take it.
    #[cfg(test)]
    fail_commit: Arc<std::sync::atomic::AtomicBool>,
}

/// Where one recording's file now is, as its row records it: the file under
/// the takes folder, and the folder and name that are that file's own.
pub(crate) struct FileMove {
    pub(crate) id: RecordingId,
    pub(crate) file: String,
    pub(crate) folder: String,
    pub(crate) name: String,
}

/// How a move of files written with [`Db::move_files`] went wrong.
#[derive(Debug)]
pub(crate) enum MoveFailure {
    /// The database would not take the rows, so nothing was moved.
    Database(anyhow::Error),
    /// The disk refused the move, so the rows were rolled back.
    Moving(std::io::Error),
    /// The disk moved the files but the rows would not commit: the caller
    /// puts the files back.
    Commit(anyhow::Error),
}

impl Db {
    /// Open (creating if necessary) the configuration database at `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Db> {
        Db::open_at(path.as_ref(), Create::Yes)
    }

    /// Open an existing configuration without creating directories, a database or
    /// migrations as [`Self::open`] would. Return `None` for a missing file and an
    /// error for an existing file that cannot be opened.
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Option<Db>> {
        let path = path.as_ref();

        if !is_uri(path) && !path.exists() {
            return Ok(None);
        }

        Db::open_at(path, Create::No).map(Some)
    }

    /// Open at `path`, either making what is missing on the way or refusing to.
    ///
    /// Three steps here create. The configuration directory and the
    /// `SQLITE_OPEN_CREATE` flag are skipped under [`Create::No`]; the pool is
    /// not, because it opens for writing without that flag and so only ever
    /// reaches a file this function has already opened.
    fn open_at(path: &Path, create: Create) -> Result<Db> {
        let uri = is_uri(path);

        if let Some(dir) = path.parent()
            && create.is_yes()
            && !uri
        {
            fs::create_dir_all(dir)
                .with_context(|| format!("Creating configuration directory {}", dir.display()))?;
        }

        let mut first = OpenOptions::new();
        first.read_write();

        if create.is_yes() {
            first.create();
        }

        if uri {
            first.uri();
        }

        let migrated = first
            .open(path)
            .with_context(|| format!("Opening configuration database at {}", path.display()))?;

        do_migrations(&migrated).context("Running migrations")?;

        let mut options = OpenOptions::new();
        options
            .busy_timeout(Duration::from_secs(5))
            .foreign_keys(true)
            .journal_mode(JournalMode::Wal)
            .synchronous(Synchronous::Normal);

        if uri {
            options.uri();
        }

        let pool: Pool<Read, Write> = PoolBuilder::new(options, 4)
            .open(path)
            .with_context(|| format!("Building connection pool for {}", path.display()))?;

        drop(migrated);

        Ok(Db {
            pool: Arc::new(pool),
            pending: Arc::new(Mutex::new(Pending::default())),
            desk: true,
            tutorial: true,
            #[cfg(test)]
            fail_commit: Arc::default(),
        })
    }

    /// Initialise an empty database with the bare default — the one session and
    /// the `main` bus — instead of the desk livemix ships.
    pub fn without_default_desk(mut self) -> Self {
        self.desk = false;
        self
    }

    /// Initialise an empty database with livemix's introduction already read.
    pub fn without_tutorial(mut self) -> Self {
        self.tutorial = false;
        self
    }

    /// Load the full configuration. A completely empty database is initialised
    /// with a default configuration, which is also persisted.
    pub(crate) async fn load(&self) -> Result<Config> {
        let mut r = self.pool.clone().shared().await?;
        let mut config = blocking::spawn("db-load", move || load_all(&mut r)).await??;

        if config.ports.is_empty() && config.buses.is_empty() && config.dcas.is_empty() {
            let mut config = if self.desk {
                Config::default_desk()
            } else {
                Config::new()
            };

            if !self.tutorial
                && let Some(value) = api::TutorialConfig::READ_EVERYTHING.encode()
            {
                config.config.insert(api::TutorialConfig::KEY, value);
            }

            self.persist_initial(&config).await?;
            return Ok(config);
        }

        if !config.sessions.contains_key(&SessionId::DEFAULT) {
            let session = Session::default_session();
            let mut ops = vec![Op::UpsertSession(session.id)];
            ops.extend(session_config_ops(&session));
            config.sessions.insert(session.id, session);

            let mut w = self.pool.clone().exclusive_all().await?;
            blocking::spawn("db-apply", move || apply_ops(&mut w, ops)).await??;
        }

        Ok(config)
    }

    /// Read one cached value back, or `None` if nothing was stored under that
    /// key.
    pub(crate) async fn load_cache(&self, field: api::ConfigField) -> Result<Option<Vec<u8>>> {
        let mut r = self.pool.clone().shared().await?;

        let found = blocking::spawn("db-load-cache", move || {
            let mut q = r.select_cache.query()?;

            while let Some((key, value)) = q.next().transpose()? {
                if api::ConfigField::from_key(&key) == Some(field) {
                    return Ok::<_, anyhow::Error>(Some(value));
                }
            }

            Ok(None)
        })
        .await??;

        Ok(found)
    }

    /// Everything one session holds, in key order, each value as the JSON it is
    /// stored as.
    pub async fn session_settings(
        &self,
        session_id: SessionId,
    ) -> Result<Vec<(ConfigKey, String)>> {
        let mut r = self.pool.clone().shared().await?;

        let rows = blocking::spawn("db-session-settings", move || {
            let mut q = r.select_session_settings.bind((session_id,))?;
            let mut rows = Vec::new();

            while let Some(row) = q.next().transpose()? {
                rows.push(row);
            }

            Ok::<_, anyhow::Error>(rows)
        })
        .await??;

        Ok(rows)
    }

    /// Check the session row, not its settings: [`Self::session_settings`] returns
    /// no settings for both a missing session and an existing empty one. The initial
    /// migration seeds the default session, which cannot be removed.
    pub async fn session_exists(&self, session_id: SessionId) -> Result<bool> {
        let mut r = self.pool.clone().shared().await?;

        let found = blocking::spawn("db-session-exists", move || {
            let mut q = r.select_session.bind((session_id,))?;
            Ok::<_, anyhow::Error>(q.next().transpose()?.is_some())
        })
        .await??;

        Ok(found)
    }

    /// The stored address to listen on, if there is one this build can read.
    pub async fn server_config(&self) -> Result<Option<api::ServerConfig>> {
        let mut r = self.pool.clone().shared().await?;

        let payload = blocking::spawn("db-server-config", move || {
            let mut q = r.select_config_payload.bind((api::ServerConfig::KEY,))?;
            Ok::<_, anyhow::Error>(q.next().transpose()?.map(|(payload,)| payload))
        })
        .await??;

        let Some(payload) = payload else {
            return Ok(None);
        };

        let config = api::value_from_json(&payload)
            .as_ref()
            .and_then(api::ServerConfig::decode);

        if config.is_none() {
            tracing::warn!("Ignoring an unreadable {} setting", api::ServerConfig::KEY);
        }

        Ok(config)
    }

    /// What this machine calls itself to another livemix, and who it lets in.
    pub async fn peer_config(&self) -> Result<Option<api::PeerConfig>> {
        let mut r = self.pool.clone().shared().await?;

        let payload = blocking::spawn("db-peer-config", move || {
            let mut q = r.select_config_payload.bind((api::PeerConfig::KEY,))?;
            Ok::<_, anyhow::Error>(q.next().transpose()?.map(|(payload,)| payload))
        })
        .await??;

        let Some(payload) = payload else {
            return Ok(None);
        };

        Ok(api::value_from_json(&payload)
            .as_ref()
            .and_then(api::PeerConfig::decode))
    }

    /// Write one cached value.
    pub async fn store_cache(&self, field: api::ConfigField, value: Vec<u8>) -> Result<()> {
        let ops = vec![Op::UpsertCache {
            key: field.key(),
            value,
        }];

        let mut w = self.pool.clone().exclusive_all().await?;
        blocking::spawn("db-store-cache", move || apply_ops(&mut w, ops)).await??;
        Ok(())
    }

    /// Every retired take's deletion record, by file name. See
    /// [`crate::tracks::retired`], which this replaces the sidecar note for.
    pub(crate) async fn retired_takes(&self) -> Result<HashMap<String, (api::RetiredPass, u64)>> {
        let mut r = self.pool.clone().shared().await?;

        blocking::spawn("db-retired-takes", move || {
            let mut q = r.select_retired_takes.query()?;
            let mut out = HashMap::new();

            while let Some((file, pass, at)) = q.next().transpose()? {
                out.insert(file, (retired_pass_from_key(&pass), at as u64));
            }

            Ok::<_, anyhow::Error>(out)
        })
        .await?
    }

    /// Record that `file` was set aside by `pass`, at `at`.
    pub(crate) async fn retire_take(
        &self,
        file: String,
        pass: api::RetiredPass,
        at: u64,
    ) -> Result<()> {
        let mut w = self.pool.clone().exclusive_all().await?;

        blocking::spawn("db-retire-take", move || {
            w.upsert_retired_take
                .execute((file, retired_pass_key(pass).to_owned(), at as i64))
        })
        .await??;

        Ok(())
    }

    /// Forget one retirement record: the take it named is no longer deleted,
    /// having been taken back onto a lane of its own.
    pub(crate) async fn forget_retired_take(&self, file: &str) -> Result<()> {
        let file = file.to_owned();
        let mut w = self.pool.clone().exclusive_all().await?;

        blocking::spawn("db-forget-retired-take", move || {
            w.delete_retired_take.execute((file,))
        })
        .await??;

        Ok(())
    }

    /// Write destination rows, run `moving`, then commit in one transaction.
    /// Disk failure rolls rows back; [`MoveFailure::Commit`] tells the caller to
    /// restore files after commit failure. Re-key `retired` marks atomically.
    ///
    /// Blocking callers hold the database permit across `moving`. Library requests
    /// acquire admission asynchronously before submitting blocking work, so waiting
    /// file requests cannot starve permit holders of blocking threads.
    pub(crate) fn move_files(
        &self,
        moves: &[FileMove],
        retired: &[(String, String)],
        moving: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<(), MoveFailure> {
        let mut w = tokio::runtime::Handle::current()
            .block_on(self.pool.clone().exclusive_all())
            .map_err(|error| MoveFailure::Database(error.into()))?;

        let (w, c) = w.split();

        let tx = c
            .begin(TransactionBehavior::Immediate)
            .map_err(|error| MoveFailure::Database(error.into()))?;

        let staged = (|| -> Result<()> {
            for step in moves {
                w.upsert_recording.execute((step.id,))?;

                for (field, value) in [
                    (ConfigField::File, &step.file),
                    (ConfigField::Folder, &step.folder),
                    (ConfigField::Name, &step.name),
                ] {
                    w.upsert_recording_config.execute((
                        step.id,
                        field.key(),
                        json_value(&Value::from(value.clone())),
                    ))?;
                }
            }

            for (from, to) in retired {
                w.rename_retired_take.execute((to.clone(), from.clone()))?;
            }

            Ok(())
        })();

        let roll_back = |tx: sqll::Transaction<'_>| {
            if let Err(error) = tx.rollback() {
                tracing::error!("Failed to roll back a move of files: {error}");
            }
        };

        if let Err(error) = staged {
            roll_back(tx);
            return Err(MoveFailure::Database(error));
        }

        if let Err(error) = moving() {
            roll_back(tx);
            return Err(MoveFailure::Moving(error));
        }

        #[cfg(test)]
        if self
            .fail_commit
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            roll_back(tx);
            return Err(MoveFailure::Commit(anyhow::anyhow!(
                "the test refused the commit"
            )));
        }

        tx.commit()
            .map_err(|error| MoveFailure::Commit(error.into()))?;

        Ok(())
    }

    /// Make the next [`Self::move_files`] fail at its commit.
    #[cfg(test)]
    pub(crate) fn fail_next_commit(&self) {
        self.fail_commit
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Whether the one-off job `name` has been done on this desk.
    pub(crate) async fn is_done(&self, name: &'static str) -> Result<bool> {
        let mut r = self.pool.clone().shared().await?;

        blocking::spawn("db-is-done", move || {
            let mut q = r.select_done.query()?;

            while let Some((done,)) = q.next().transpose()? {
                if done == name {
                    return Ok::<_, anyhow::Error>(true);
                }
            }

            Ok(false)
        })
        .await?
    }

    /// Write down that the one-off job `name` has been done on this desk.
    pub(crate) async fn set_done(&self, name: &'static str) -> Result<()> {
        let mut w = self.pool.clone().exclusive_all().await?;

        blocking::spawn("db-set-done", move || {
            w.insert_done.execute((name.to_owned(),))
        })
        .await??;

        Ok(())
    }

    /// Persist a freshly created default configuration.
    async fn persist_initial(&self, config: &Config) -> Result<()> {
        let mut ops: Vec<Op> = config
            .config
            .iter()
            .map(|(key, value)| Op::UpsertConfig {
                key: *key,
                value: value.clone(),
            })
            .collect();

        ops.extend(
            config.sessions.values().flat_map(|s| {
                std::iter::once(Op::UpsertSession(s.id)).chain(session_config_ops(s))
            }),
        );

        ops.extend(config.session_config.iter().flat_map(|(&id, settings)| {
            settings
                .iter()
                .map(move |(key, value)| Op::UpsertSessionConfig {
                    id,
                    key: *key,
                    value: value.clone(),
                })
        }));

        for b in config.buses.values() {
            bus_ops(&b.to_shared(), &mut ops);
        }

        for p in &config.ports {
            port_ops(&p.to_shared(), &mut ops);
        }

        for b in config.buses.values() {
            for (&from, i) in &b.inputs {
                bus_input_ops(b.id, from, &i.to_shared(), &mut ops);
            }

            for (&to, o) in &b.outputs {
                bus_output_ops(b.id, to, &o.to_shared(), &mut ops);
            }
        }

        for p in &config.ports {
            for (&to, &output) in &p.outputs {
                port_output_ops(p.id, to, output, &mut ops);
            }
        }

        for d in config.dcas.values() {
            dca_ops(&d.to_shared(), &mut ops);

            ops.extend(d.targets.iter().map(|&target| Op::AssignDcaTarget {
                dca_id: d.id,
                target,
                assigned: true,
            }));
        }

        for t in config.tracks.values() {
            track_ops(&t.to_shared(), &mut ops);

            for s in t.snippets.values() {
                snippet_ops(t.id, &s.to_shared(), &mut ops);
            }
        }

        let mut w = self.pool.clone().exclusive_all().await?;
        blocking::spawn("db-apply", move || apply_ops(&mut w, ops)).await??;
        Ok(())
    }

    /// Take everything the client has to say into the batch owed, answering
    /// whether anything is now owed. Writes nothing.
    pub(crate) fn drain(&self, client: &SharedClient) -> bool {
        let mut pending = self.pending.lock();
        pending.drain(client);
        !pending.is_empty()
    }

    /// Write everything owed, as one transaction. A failed write leaves
    /// everything owed exactly as it was, so a caller that retries later
    /// (see [`classify_persist_error`]) writes the same batch rather than
    /// losing it -- coalesced with whatever the client adds in the meantime.
    pub(crate) async fn flush(&self, client: &SharedClient) -> Result<()> {
        let ops = {
            let pending = self.pending.lock();

            if pending.is_empty() {
                return Ok(());
            }

            pending.resolve(&client.shared())
        };

        if ops.is_empty() {
            self.pending.lock().clear();
            return Ok(());
        }

        let mut w = self.pool.clone().exclusive_all().await?;
        blocking::spawn("db-apply", move || apply_ops(&mut w, ops)).await??;

        self.pending.lock().clear();

        Ok(())
    }
}

/// Read a failed write's underlying [`sqll::Error`], if it has one, and say
/// which of the plain-language cases a person can be told about it falls
/// into. Whatever does not fit a named case -- including a failure with no
/// [`sqll::Error`] in its chain at all, such as the pool itself refusing a
/// connection -- is [`api::PersistProblem::Other`].
pub(crate) fn classify_persist_error(error: &anyhow::Error) -> api::PersistProblem {
    for cause in error.chain() {
        if let Some(error) = cause.downcast_ref::<sqll::Error>() {
            return if error.is_busy() {
                api::PersistProblem::Locked
            } else if error.is_full() {
                api::PersistProblem::Full
            } else {
                api::PersistProblem::Other
            };
        }
    }

    api::PersistProblem::Other
}

/// The ops that state one identity as it now stands.
fn present_ops(state: &SharedState<'_>, key: Key, ops: &mut Vec<Op>) {
    match key {
        Key::Config(key) => {
            let config = state.config().lock();

            if let Some(value) = config.get(&key) {
                ops.push(Op::UpsertConfig {
                    key,
                    value: value.clone(),
                });
            }
        }
        Key::Session(id) => {
            if state.sessions().lock().contains_key(&id) {
                ops.push(Op::UpsertSession(id));
            }
        }
        Key::SessionConfig(id, key) => {
            let sessions = state.sessions().lock();

            if let Some(value) = sessions
                .get(&id)
                .and_then(|s| ConfigField::from_key(&key).and_then(|f| s.config(f)))
            {
                ops.push(Op::UpsertSessionConfig { id, key, value });
            }
        }
        Key::SessionSetting(id, key) => {
            let config = state.session_config().lock();

            if let Some(value) = config.get(&id).and_then(|settings| settings.get(&key)) {
                ops.push(Op::UpsertSessionConfig {
                    id,
                    key,
                    value: value.clone(),
                });
            }
        }
        Key::Port(id) => {
            let ports = state.shared_ports();

            if let Some(p) = ports.get(id) {
                port_ops(p, ops);
            }
        }
        Key::PortConfig(id, key) => {
            let ports = state.shared_ports();

            if let Some(value) = ports
                .get(id)
                .and_then(|p| ConfigField::from_key(&key).and_then(|f| port_value(p, f)))
            {
                ops.push(Op::UpsertPortConfig { id, key, value });
            }
        }
        Key::PortOrder => {
            let ports = state.ports().lock();

            for p in ports.values() {
                ops.push(Op::UpsertPortConfig {
                    id: p.id,
                    key: ConfigField::Ord.key(),
                    value: Value::i64(i64::from(p.order)),
                });
            }
        }
        Key::Bus(id) => {
            let buses = state.shared_buses();

            if let Some(b) = buses.get(&id) {
                bus_ops(b, ops);
            }
        }
        Key::BusConfig(id, key) => {
            let buses = state.shared_buses();

            if let Some(value) = buses
                .get(&id)
                .and_then(|b| ConfigField::from_key(&key).and_then(|f| bus_value(b, f)))
            {
                ops.push(Op::UpsertBusConfig { id, key, value });
            }
        }
        Key::BusOrder => {
            let buses = state.shared_buses();

            for b in buses.values() {
                ops.push(Op::UpsertBusConfig {
                    id: b.id,
                    key: ConfigField::Ord.key(),
                    value: Value::i64(i64::from(b.order)),
                });
            }
        }
        Key::Dca(id) => {
            let dcas = state.dcas().lock();

            if let Some(d) = dcas.get(&id) {
                dca_ops(d, ops);
            }
        }
        Key::DcaConfig(id, key) => {
            let dcas = state.dcas().lock();

            if let Some(value) = dcas
                .get(&id)
                .and_then(|d| ConfigField::from_key(&key).and_then(|f| dca_value(d, f)))
            {
                ops.push(Op::UpsertDcaConfig { id, key, value });
            }
        }
        Key::DcaOrder => {
            let dcas = state.dcas().lock();

            for d in dcas.values() {
                ops.push(Op::UpsertDcaConfig {
                    id: d.id,
                    key: ConfigField::Ord.key(),
                    value: Value::i64(i64::from(d.order)),
                });
            }
        }
        Key::BusInput(bus_id, port) => {
            if !state.ports().lock().contains_key(&port) {
                return;
            }

            let buses = state.shared_buses();

            if let Some(bi) = buses.get(&bus_id).and_then(|b| b.inputs.get(&port)) {
                bus_input_ops(bus_id, port, bi, ops);
            }
        }
        Key::BusOutput(bus_id, port) => {
            if !state.ports().lock().contains_key(&port) {
                return;
            }

            let buses = state.shared_buses();

            if let Some(bo) = buses.get(&bus_id).and_then(|b| b.outputs.get(&port)) {
                bus_output_ops(bus_id, port, bo, ops);
            }
        }
        Key::PortOutput(from, to) => {
            let ports = state.ports().lock();

            if !ports.contains_key(&to) {
                return;
            }

            if let Some(&output) = ports.get(&from).and_then(|p| p.outputs.get(&to)) {
                port_output_ops(from, to, output, ops);
            }
        }
        Key::DcaTarget(dca_id, target) => {
            let dcas = state.dcas().lock();

            if dcas
                .get(&dca_id)
                .is_some_and(|d| d.targets.contains(&target))
            {
                ops.push(Op::AssignDcaTarget {
                    dca_id,
                    target,
                    assigned: true,
                });
            }
        }
        Key::GraphLink(port, id) => {
            let graph_links = state.graph_links().lock();

            if !state.ports().lock().contains_key(&port) {
                return;
            }

            if let Some(value) = graph_links.get(&id).and_then(|gl| {
                api::GraphLinkConfig {
                    target: gl.target,
                    direction: gl.direction,
                    rule: gl.rule.clone(),
                    enabled: gl.enabled,
                    exclusive: gl.exclusive,
                }
                .encode()
            }) {
                ops.push(Op::UpsertPortConfig {
                    id: port,
                    key: api::graph_link_key(id),
                    value,
                });
            }
        }
        Key::Chain(host) => {
            let plugins = state.plugins().lock();

            if let Some(chain) = plugins.get(&host) {
                for p in chain {
                    push_plugin_ops(ops, host, p);
                }
            }
        }
        Key::Plugin(host, id) => {
            let plugins = state.plugins().lock();

            if let Some(p) = plugins
                .get(&host)
                .and_then(|chain| chain.iter().find(|p| p.id == id))
            {
                push_plugin_ops(ops, host, p);
            }
        }
        Key::PluginSetting(host, id, key) => {
            let plugins = state.plugins().lock();

            if let Some(value) = plugins
                .get(&host)
                .and_then(|chain| chain.iter().find(|p| p.id == id))
                .and_then(|p| p.setting(&key))
            {
                ops.push(Op::UpsertPluginSetting {
                    host,
                    id,
                    key: key.to_string(),
                    value: value.clone(),
                });
            }
        }
        Key::Track(id) => {
            let tracks = state.tracks().lock();

            if let Some(t) = tracks.get(&id) {
                track_ops(t, ops);
            }
        }
        Key::TrackConfig(id, key) => {
            let tracks = state.tracks().lock();

            if let Some(value) = tracks
                .get(&id)
                .and_then(|t| ConfigField::from_key(&key).and_then(|f| track_value(t, f)))
            {
                ops.push(Op::UpsertTrackConfig { id, key, value });
            }
        }
        Key::TrackOrder => {
            let tracks = state.tracks().lock();

            for t in tracks.values() {
                ops.push(Op::UpsertTrackConfig {
                    id: t.id,
                    key: ConfigField::Ord.key(),
                    value: Value::i64(i64::from(t.order)),
                });
            }
        }
        Key::History => match state.history_blob() {
            Ok(bytes) => ops.push(Op::UpsertCache {
                key: api::ConfigField::History.key(),
                value: bytes,
            }),
            Err(error) => tracing::error!("Failed to encode the edit history: {error}"),
        },
        Key::Snippet(id) => {
            let tracks = state.tracks().lock();

            if let Some((track, snippet)) = tracks
                .values()
                .find_map(|t| t.snippets.get(&id).map(|s| (t, s)))
            {
                snippet_ops(track.id, snippet, ops);
            }
        }
        Key::Recording(id) => {
            if let Some(recording) = state.recordings().lock().get(&id) {
                recording_ops(recording, ops);
            }
        }
        Key::Project(id) => {
            if let Some(project) = state.projects().lock().get(&id) {
                project_ops(project, ops);
            }
        }
        Key::ProjectFolders => ops.push(Op::ReplaceProjectFolders {
            folders: state.listed_project_folders(),
        }),
        Key::LibraryFolders => ops.push(Op::ReplaceLibraryFolders {
            folders: state.kept_library_folders(),
        }),
    }
}

/// The op that states one identity is gone.
fn removed_ops(key: Key, ops: &mut Vec<Op>) {
    match key {
        Key::Config(key) => ops.push(Op::RemoveConfig { key }),
        Key::Session(id) => ops.push(Op::RemoveSession(id)),
        Key::SessionSetting(id, key) => ops.push(Op::RemoveSessionSetting { id, key }),
        Key::Port(id) => ops.push(Op::RemovePort(id)),
        Key::Bus(id) => ops.push(Op::RemoveBus(id)),
        Key::Dca(id) => ops.push(Op::RemoveDca(id)),
        Key::DcaTarget(dca_id, target) => ops.push(Op::AssignDcaTarget {
            dca_id,
            target,
            assigned: false,
        }),
        Key::GraphLink(port, id) => ops.push(Op::RemovePortConfig {
            id: port,
            key: api::graph_link_key(id),
        }),
        Key::History => {}
        Key::Plugin(host, id) => {
            ops.push(Op::RemovePlugin { host, id });
        }
        Key::Track(id) => {
            ops.push(Op::RemoveTrack(id));
        }
        Key::Snippet(id) => ops.push(Op::RemoveSnippet(id)),
        Key::Recording(id) => ops.push(Op::RemoveRecording(id)),
        Key::Project(id) => ops.push(Op::RemoveProject(id)),
        Key::PortConfig(id, key) => ops.push(Op::RemovePortConfig { id, key }),
        Key::BusConfig(id, key) => ops.push(Op::RemoveBusConfig { id, key }),
        Key::DcaConfig(id, key) => ops.push(Op::RemoveDcaConfig { id, key }),
        Key::TrackConfig(id, key) => ops.push(Op::RemoveTrackConfig { id, key }),
        Key::SessionConfig(..)
        | Key::ProjectFolders
        | Key::LibraryFolders
        | Key::PortOrder
        | Key::BusOrder
        | Key::DcaOrder
        | Key::BusInput(..)
        | Key::BusOutput(..)
        | Key::PortOutput(..)
        | Key::Chain(..)
        | Key::TrackOrder
        | Key::PluginSetting(..) => {}
    }
}

/// State every knob in the mix, which is the only thing the knob-rate flag can
/// ask for.
fn restate_mixer(state: &SharedState<'_>, ops: &mut Vec<Op>) {
    let ports = state.ports().lock();

    for p in ports.values() {
        for field in ConfigField::KNOB_ROW {
            if let Some(value) = port_value(p, field) {
                ops.push(Op::UpsertPortConfig {
                    id: p.id,
                    key: field.key(),
                    value,
                });
            }
        }
    }

    drop(ports);

    let dcas = state.dcas().lock();

    for d in dcas.values() {
        for field in ConfigField::KNOB_ROW {
            if let Some(value) = dca_value(d, field) {
                ops.push(Op::UpsertDcaConfig {
                    id: d.id,
                    key: field.key(),
                    value,
                });
            }
        }
    }

    drop(dcas);

    let buses = state.shared_buses();

    for b in buses.values() {
        for field in ConfigField::KNOB_ROW {
            if let Some(value) = bus_value(b, field) {
                ops.push(Op::UpsertBusConfig {
                    id: b.id,
                    key: field.key(),
                    value,
                });
            }
        }

        for (&port, bi) in b.inputs.iter() {
            bus_input_ops(b.id, port, bi, ops);
        }
    }

    drop(buses);

    let tracks = state.tracks().lock();

    for t in tracks.values() {
        for field in [
            ConfigField::Gain,
            ConfigField::Armed,
            ConfigField::Mute,
            ConfigField::Solo,
        ] {
            if let Some(value) = track_value(t, field) {
                ops.push(Op::UpsertTrackConfig {
                    id: t.id,
                    key: field.key(),
                    value,
                });
            }
        }
    }
}

/// Bring the schema up to date. A fresh database is given the base migration
/// and has the rest recorded as applied, since the base is the whole current
/// schema; any other runs each migration it has not recorded, in filename order.
fn do_migrations(c: &sqll::Connection) -> Result<()> {
    let mut ids: Vec<_> = MigrationFiles::iter().collect();
    ids.sort();

    let mut migrations = Vec::with_capacity(ids.len());

    for id in &ids {
        let asset =
            MigrationFiles::get(id).with_context(|| format!("Migration file not found: {id}"))?;

        let sql = String::from_utf8(asset.data.into_owned())
            .with_context(|| format!("Migration {id} is not valid UTF-8"))?;

        migrations.push((id.as_ref(), sql));
    }

    let Some((_, base)) = migrations.first() else {
        return Ok(());
    };

    let applied = sqll::Migrations::new()
        .fresh_schema(base)
        .run(c, migrations.iter().map(|(id, sql)| (*id, sql.as_str())))?;

    if applied > 0 {
        tracing::info!(applied, "Migrations applied");
    }

    Ok(())
}

fn is_uri(path: &Path) -> bool {
    path.to_str().is_some_and(|path| path.starts_with("file:"))
}

/// Apply a batch of ops to the write connection, as one transaction.
fn apply_ops(w: &mut ExclusiveGuard<Read, Write>, ops: Vec<Op>) -> Result<()> {
    w.transaction(|w, _| apply_batch(w, ops))
}

/// Run each op in turn. Always called inside the transaction [`apply_ops`]
/// opens, which is what makes a failure part-way through recoverable.
fn apply_batch(w: &mut Write, ops: Vec<Op>) -> Result<()> {
    for op in ops {
        let name = op_name(&op);
        apply_one(w, op).with_context(|| format!("Applying {name}"))?;
    }

    Ok(())
}

fn apply_one(w: &mut Write, op: Op) -> Result<()> {
    {
        match op {
            Op::UpsertConfig { key, value } if blank(&value) => {
                w.delete_config.execute((key,))?;
            }
            Op::UpsertConfig { key, value } => {
                w.upsert_config.execute((key, json_value(&value)))?;
            }
            Op::UpsertCache { key, value } => {
                w.upsert_cache.execute((key, value))?;
            }
            Op::UpsertSession(id) => {
                w.upsert_session.execute((id,))?;
            }
            Op::UpsertSessionConfig { id, key, value } if blank(&value) => {
                w.delete_session_setting.execute((id, key))?;
            }
            Op::UpsertSessionConfig { id, key, value } => {
                w.upsert_session_config
                    .execute((id, key, value.to_json()))?;
            }
            Op::RemoveConfig { key } => {
                w.delete_config.execute((key,))?;
            }
            Op::RemoveSessionSetting { id, key } => {
                w.delete_session_setting.execute((id, key))?;
            }
            Op::RemoveSession(id) => {
                w.delete_session.execute((id,))?;
            }
            Op::UpsertPort { id, direction } => {
                w.upsert_port.execute((id, direction))?;
            }
            Op::UpsertPortConfig { id, key, value } if blank(&value) => {
                w.delete_port_config.execute((id, key))?;
            }
            Op::UpsertPortConfig { id, key, value } => {
                w.upsert_port_config
                    .execute((id, key, json_value(&value)))?;
            }
            Op::UpsertBusConfig { id, key, value } if blank(&value) => {
                w.delete_bus_config.execute((id, key))?;
            }
            Op::UpsertBusConfig { id, key, value } => {
                w.upsert_bus_config.execute((id, key, json_value(&value)))?;
            }
            Op::RemovePort(id) => {
                w.delete_port.execute((id,))?;
            }
            Op::UpsertBus { id, signal } => {
                w.upsert_bus.execute((id, signal))?;
            }
            Op::RemoveBus(id) => {
                w.delete_bus.execute((id,))?;
                w.delete_bus_input_links_for_bus.execute((id,))?;
                w.delete_bus_output_links_for_bus.execute((id,))?;
            }
            Op::UpsertDca { id } => {
                w.upsert_dca.execute((id,))?;
            }
            Op::UpsertDcaConfig { id, key, value } if blank(&value) => {
                w.delete_dca_config.execute((id, key))?;
            }
            Op::UpsertDcaConfig { id, key, value } => {
                w.upsert_dca_config.execute((id, key, json_value(&value)))?;
            }
            Op::RemoveDca(id) => {
                w.delete_dca.execute((id,))?;
            }
            Op::AssignDcaTarget {
                dca_id,
                target,
                assigned,
            } => match target {
                DcaTarget::Port { id } => {
                    w.delete_dca_port_target.execute((dca_id, id))?;

                    if assigned {
                        w.insert_dca_target.execute((
                            dca_id,
                            TARGET_PORT,
                            Some(id),
                            None::<BusId>,
                        ))?;
                    }
                }
                DcaTarget::Bus { id } => {
                    w.delete_dca_bus_target.execute((dca_id, id))?;

                    if assigned {
                        w.insert_dca_target.execute((
                            dca_id,
                            TARGET_BUS,
                            None::<PortId>,
                            Some(id),
                        ))?;
                    }
                }
            },
            Op::UpsertBusInput { bus_id, from } => {
                w.upsert_bus_input_link.execute((bus_id, from))?;
            }
            Op::UpsertBusInputConfig {
                bus_id,
                from,
                key,
                value,
            } => {
                w.upsert_bus_input_link_config
                    .execute((bus_id, from, key, json_value(&value)))?;
            }
            Op::UpsertBusOutput { bus_id, to } => {
                w.upsert_bus_output_link.execute((bus_id, to))?;
            }
            Op::UpsertBusOutputConfig {
                bus_id,
                to,
                key,
                value,
            } => {
                w.upsert_bus_output_link_config
                    .execute((bus_id, to, key, json_value(&value)))?;
            }
            Op::UpsertPortOutput { from, to } => {
                w.upsert_port_output_link.execute((from, to))?;
            }
            Op::UpsertPortOutputConfig {
                from,
                to,
                key,
                value,
            } => {
                w.upsert_port_output_link_config
                    .execute((from, to, key, json_value(&value)))?;
            }
            Op::RemovePortConfig { id, key } => {
                w.delete_port_config.execute((id, key))?;
            }
            Op::RemoveBusConfig { id, key } => {
                w.delete_bus_config.execute((id, key))?;
            }
            Op::RemoveDcaConfig { id, key } => {
                w.delete_dca_config.execute((id, key))?;
            }
            Op::RemoveTrackConfig { id, key } => {
                w.delete_track_config.execute((id, key))?;
            }
            Op::UpsertPlugin { host, id, kind } => match host {
                ChainHost::Port { id: port_id } => {
                    w.upsert_port_plugin.execute((id, port_id, kind))?;
                }
                ChainHost::Bus { id: bus_id } => {
                    w.upsert_bus_plugin.execute((id, bus_id, kind))?;
                }
            },
            Op::ReplacePluginTaps { host, id, taps } => match host {
                ChainHost::Port { .. } => {
                    w.delete_port_plugin_taps.execute((id,))?;
                    w.delete_port_plugin_bus_taps.execute((id,))?;

                    for tap in taps {
                        // A destination of each kind has a table of its own, so
                        // that every foreign key stays real.
                        match tap.to {
                            api::TapTarget::Port { id: to } => {
                                w.upsert_port_plugin_tap.execute((
                                    id,
                                    i64::from(tap.output),
                                    to,
                                    tap.channels,
                                ))?;
                            }
                            api::TapTarget::Bus { id: to } => {
                                w.upsert_port_plugin_bus_tap.execute((
                                    id,
                                    i64::from(tap.output),
                                    to,
                                    tap.channels,
                                ))?;
                            }
                        }
                    }
                }
                ChainHost::Bus { .. } => {
                    w.delete_bus_plugin_taps.execute((id,))?;

                    for tap in taps {
                        // A bus chain reaches output ports alone; see
                        // `shared::tappable`.
                        let Some(to) = tap.to.port() else {
                            continue;
                        };

                        w.upsert_bus_plugin_tap.execute((
                            id,
                            i64::from(tap.output),
                            to,
                            tap.channels,
                        ))?;
                    }
                }
            },
            Op::ReplacePluginKeys { host, id, keys } => match host {
                ChainHost::Port { .. } => {
                    w.delete_port_plugin_keys.execute((id,))?;
                    w.delete_port_plugin_chain_keys.execute((id,))?;

                    for key in keys {
                        if let Some(source) = key.source_plugin() {
                            w.upsert_port_plugin_chain_key.execute((
                                id,
                                i64::from(key.input),
                                source,
                                key.channels,
                                key.output.map(i64::from),
                            ))?;
                            continue;
                        }

                        w.upsert_port_plugin_key.execute((
                            id,
                            i64::from(key.input),
                            key.port,
                            key.insertion,
                            key.channels,
                        ))?;
                    }
                }
                ChainHost::Bus { .. } => {
                    w.delete_bus_plugin_keys.execute((id,))?;
                    w.delete_bus_plugin_chain_keys.execute((id,))?;

                    for key in keys {
                        if let Some(source) = key.source_plugin() {
                            w.upsert_bus_plugin_chain_key.execute((
                                id,
                                i64::from(key.input),
                                source,
                                key.channels,
                                key.output.map(i64::from),
                            ))?;
                            continue;
                        }

                        w.upsert_bus_plugin_key.execute((
                            id,
                            i64::from(key.input),
                            key.port,
                            key.insertion,
                            key.channels,
                        ))?;
                    }
                }
            },
            Op::RemovePlugin { host, id } => match host {
                ChainHost::Port { .. } => {
                    w.delete_port_plugin.execute((id,))?;
                }
                ChainHost::Bus { .. } => {
                    w.delete_bus_plugin.execute((id,))?;
                }
            },
            Op::UpsertPluginSetting {
                host,
                id,
                key,
                value,
            } if blank(&value) => match host {
                ChainHost::Port { .. } => {
                    w.delete_port_plugin_setting.execute((id, key))?;
                }
                ChainHost::Bus { .. } => {
                    w.delete_bus_plugin_setting.execute((id, key))?;
                }
            },
            Op::UpsertPluginSetting {
                host,
                id,
                key,
                value,
            } => match host {
                ChainHost::Port { .. } => {
                    w.upsert_port_plugin_setting
                        .execute((id, key, json_value(&value)))?;
                }
                ChainHost::Bus { .. } => {
                    w.upsert_bus_plugin_setting
                        .execute((id, key, json_value(&value)))?;
                }
            },
            Op::UpsertTrack { id, target, feed } => {
                let (kind, port_id, bus_id) = track_target(target);

                let (feed_kind, feed_port_id, feed_bus_id) = track_target(feed);

                w.upsert_track.execute((
                    id,
                    kind,
                    port_id,
                    bus_id,
                    feed_kind,
                    feed_port_id,
                    feed_bus_id,
                ))?;
            }
            Op::UpsertTrackConfig { id, key, value } if blank(&value) => {
                w.delete_track_config.execute((id, key))?;
            }
            Op::UpsertTrackConfig { id, key, value } => {
                w.upsert_track_config
                    .execute((id, key, json_value(&value)))?;
            }
            Op::RemoveTrack(id) => {
                w.delete_track.execute((id,))?;
            }
            Op::UpsertSnippet {
                id,
                track_id,
                recording_id,
            } => {
                w.upsert_snippet.execute((id, track_id, recording_id))?;
            }
            Op::UpsertSnippetConfig { id, key, value } if blank(&value) => {
                w.delete_snippet_config.execute((id, key))?;
            }
            Op::UpsertSnippetConfig { id, key, value } => {
                w.upsert_snippet_config
                    .execute((id, key, json_value(&value)))?;
            }
            Op::RemoveSnippet(id) => {
                w.delete_snippet.execute((id,))?;
            }
            Op::UpsertRecording { id } => {
                w.upsert_recording.execute((id,))?;
            }
            Op::UpsertRecordingConfig { id, key, value } if blank(&value) => {
                w.delete_recording_config.execute((id, key))?;
            }
            Op::UpsertRecordingConfig { id, key, value } => {
                w.upsert_recording_config
                    .execute((id, key, json_value(&value)))?;
            }
            Op::RemoveRecording(id) => {
                w.delete_recording.execute((id,))?;
            }
            Op::UpsertProject { id } => {
                w.upsert_project.execute((id,))?;
            }
            Op::UpsertProjectConfig { id, key, value } if blank(&value) => {
                w.delete_project_config.execute((id, key))?;
            }
            Op::UpsertProjectConfig { id, key, value } => {
                w.upsert_project_config
                    .execute((id, key, json_value(&value)))?;
            }
            Op::ReplaceProjectFolders { folders } => {
                w.delete_project_folders.execute(())?;

                for folder in folders {
                    w.insert_project_folder.execute((folder,))?;
                }
            }
            Op::ReplaceLibraryFolders { folders } => {
                w.delete_library_folders.execute(())?;

                for (owner, folder) in folders {
                    w.insert_library_folder
                        .execute((library_folder_owner(owner), folder))?;
                }
            }
            Op::ReplaceProjectTracks { id, tracks } => {
                w.delete_project_snippet_config.execute((id,))?;
                w.delete_project_snippets.execute((id,))?;
                w.delete_project_track_config.execute((id,))?;
                w.delete_project_tracks.execute((id,))?;

                for track in tracks {
                    let (kind, port_id, bus_id) = track_target(track.target);
                    let (feed_kind, feed_port_id, feed_bus_id) = track_target(track.feed);

                    w.insert_project_track.execute((
                        id,
                        track.id,
                        kind,
                        port_id,
                        bus_id,
                        feed_kind,
                        feed_port_id,
                        feed_bus_id,
                    ))?;

                    for (key, value) in track.config {
                        w.insert_project_track_config.execute((
                            id,
                            track.id,
                            key,
                            json_value(&value),
                        ))?;
                    }

                    for snippet in track.snippets {
                        w.insert_project_snippet.execute((
                            id,
                            snippet.id,
                            track.id,
                            snippet.recording_id,
                        ))?;

                        for (key, value) in snippet.config {
                            w.insert_project_snippet_config.execute((
                                id,
                                snippet.id,
                                key,
                                json_value(&value),
                            ))?;
                        }
                    }
                }
            }
            Op::RemoveProject(id) => {
                w.delete_project.execute((id,))?;
            }
            Op::ReplaceRecordingHistory { id, entries } => {
                w.delete_recording_history.execute((id,))?;
                for entry in entries {
                    w.insert_recording_history.execute((
                        id,
                        entry.at as i64,
                        musli::json::to_string(&entry.action)?,
                        musli::json::to_string(&entry.outcome)?,
                        entry
                            .detail
                            .map(|detail| musli::json::to_string(&detail))
                            .transpose()?,
                    ))?;
                }
            }
        }
    }

    Ok(())
}

/// Which op a failure was applying.
fn op_name(op: &Op) -> &'static str {
    match op {
        Op::UpsertProject { .. } => "UpsertProject",
        Op::UpsertProjectConfig { .. } => "UpsertProjectConfig",
        Op::ReplaceProjectTracks { .. } => "ReplaceProjectTracks",
        Op::ReplaceProjectFolders { .. } => "ReplaceProjectFolders",
        Op::ReplaceLibraryFolders { .. } => "ReplaceLibraryFolders",
        Op::RemoveProject(..) => "RemoveProject",
        Op::UpsertConfig { .. } => "UpsertConfig",
        Op::UpsertCache { .. } => "UpsertCache",
        Op::UpsertSession(..) => "UpsertSession",
        Op::UpsertSessionConfig { .. } => "UpsertSessionConfig",
        Op::RemoveSessionSetting { .. } => "RemoveSessionSetting",
        Op::RemoveSession(..) => "RemoveSession",
        Op::RemoveConfig { .. } => "RemoveConfig",
        Op::UpsertPort { .. } => "UpsertPort",
        Op::UpsertPortConfig { .. } => "UpsertPortConfig",
        Op::RemovePort(..) => "RemovePort",
        Op::UpsertBus { .. } => "UpsertBus",
        Op::UpsertBusConfig { .. } => "UpsertBusConfig",
        Op::RemoveBus(..) => "RemoveBus",
        Op::UpsertBusInput { .. } => "UpsertBusInput",
        Op::UpsertBusInputConfig { .. } => "UpsertBusInputConfig",
        Op::UpsertBusOutput { .. } => "UpsertBusOutput",
        Op::UpsertBusOutputConfig { .. } => "UpsertBusOutputConfig",
        Op::UpsertPortOutput { .. } => "UpsertPortOutput",
        Op::UpsertPortOutputConfig { .. } => "UpsertPortOutputConfig",
        Op::UpsertDca { .. } => "UpsertDca",
        Op::UpsertDcaConfig { .. } => "UpsertDcaConfig",
        Op::RemoveDca(..) => "RemoveDca",
        Op::AssignDcaTarget { .. } => "AssignDcaTarget",
        Op::RemovePortConfig { .. } => "RemovePortConfig",
        Op::RemoveBusConfig { .. } => "RemoveBusConfig",
        Op::RemoveDcaConfig { .. } => "RemoveDcaConfig",
        Op::RemoveTrackConfig { .. } => "RemoveTrackConfig",
        Op::ReplacePluginKeys { .. } => "ReplacePluginKeys",
        Op::ReplacePluginTaps { .. } => "ReplacePluginTaps",
        Op::UpsertPlugin { .. } => "UpsertPlugin",
        Op::UpsertPluginSetting { .. } => "UpsertPluginSetting",
        Op::RemovePlugin { .. } => "RemovePlugin",
        Op::UpsertTrack { .. } => "UpsertTrack",
        Op::UpsertTrackConfig { .. } => "UpsertTrackConfig",
        Op::RemoveTrack(..) => "RemoveTrack",
        Op::UpsertSnippet { .. } => "UpsertSnippet",
        Op::UpsertSnippetConfig { .. } => "UpsertSnippetConfig",
        Op::RemoveSnippet(..) => "RemoveSnippet",
        Op::UpsertRecording { .. } => "UpsertRecording",
        Op::UpsertRecordingConfig { .. } => "UpsertRecordingConfig",
        Op::RemoveRecording(..) => "RemoveRecording",
        Op::ReplaceRecordingHistory { .. } => "ReplaceRecordingHistory",
    }
}

/// **Whether a value is an empty string, which is never stored.** Every
/// string setting reads an absent row as empty, so writing one deletes the row
/// instead, and the setting reads back as unset rather than as something
/// stored that could be reset.
pub(crate) fn blank(value: &Value) -> bool {
    value.as_str().is_some_and(|text| text.is_empty())
}

/// A value as the JSON one row of a `*_config` table holds.
fn json_value(value: &Value) -> String {
    value.to_json().unwrap_or_else(|| String::from("null"))
}

/// One value of a strip, as it is stored.
pub(crate) fn port_value(p: &crate::shared::Port, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::Ord => Value::i64(i64::from(p.order)),
        ConfigField::ControllerManaged => Value::from(p.controller_managed),
        ConfigField::Kind => Value::i64(p.kind.to_stored()),
        ConfigField::Trim => Value::f64(f64::from(p.trim)),
        ConfigField::OutputGain => Value::f64(f64::from(p.output_gain)),
        ConfigField::Polarity => Value::i64(i64::from(p.polarity.to_bits())),
        ConfigField::Gain => Value::f64(f64::from(p.state.gain)),
        ConfigField::Mute => Value::from(p.state.mute),
        ConfigField::Solo => Value::from(p.state.solo),
        ConfigField::Balance => Value::f64(f64::from(p.balance)),
        ConfigField::Analyze => Value::from(p.analyze),
        ConfigField::Meter => p.meter_taps.to_value()?,
        ConfigField::Monitor => Value::from(p.monitor),
        ConfigField::OutputDelay => Value::i64(i64::from(p.output_delay)),
        ConfigField::ReportLatency => Value::from(p.report_latency?),
        field => p.config(field)?,
    })
}

/// The same for a bus, which has no channel, no trim, no polarity and no
/// monitor: it is a mix rather than a place in the graph.
pub(crate) fn bus_value(b: &crate::shared::Bus, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::Ord => Value::i64(i64::from(b.order)),
        ConfigField::Kind => Value::i64(b.kind.to_stored()),
        ConfigField::Gain => Value::f64(f64::from(b.state.gain)),
        ConfigField::Mute => Value::from(b.state.mute),
        ConfigField::Solo => Value::from(b.state.solo),
        ConfigField::Balance => Value::f64(f64::from(b.balance)),
        ConfigField::Analyze => Value::from(b.analyze),
        ConfigField::Meter => b.meter_taps.to_value()?,
        field => b.config(field)?,
    })
}

/// And for a DCA, which carries no signal at all: a fader, a name and colours.
pub(crate) fn dca_value(d: &crate::shared::Dca, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::Ord => Value::i64(i64::from(d.order)),
        ConfigField::Gain => Value::f64(f64::from(d.state.gain)),
        ConfigField::Mute => Value::from(d.state.mute),
        ConfigField::Solo => Value::from(d.state.solo),
        field => d.config(field)?,
    })
}

/// Everything a port is, as the rows that hold it: the `ports` row, and one
/// keyed row per field of [`ConfigField::PORT_ROW`].
fn port_ops(p: &crate::shared::Port, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertPort {
        id: p.id,
        direction: p.direction,
    });

    for field in ConfigField::PORT_ROW {
        if let Some(value) = port_value(p, field) {
            ops.push(Op::UpsertPortConfig {
                id: p.id,
                key: field.key(),
                value,
            });
        }
    }
}

/// The same for a bus. See [`port_ops`].
///
/// **The `signal` column is still written, and is no longer what the bus is.**
/// A bus keeps a layout and a MIDI flag in its keyed rows now; this column is
/// the one-of-two an older livemix would read, so it is written as the nearest
/// answer to the pair rather than left to drift.
fn bus_ops(b: &crate::shared::Bus, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertBus {
        id: b.id,
        signal: if b.midi_enabled && b.kind.channels() == 0 {
            Signal::Midi
        } else {
            Signal::Audio
        },
    });

    for field in ConfigField::BUS_ROW {
        if let Some(value) = bus_value(b, field) {
            ops.push(Op::UpsertBusConfig {
                id: b.id,
                key: field.key(),
                value,
            });
        }
    }
}

/// And for a DCA. See [`port_ops`].
fn dca_ops(d: &crate::shared::Dca, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertDca { id: d.id });

    for field in ConfigField::DCA_ROW {
        if let Some(value) = dca_value(d, field) {
            ops.push(Op::UpsertDcaConfig {
                id: d.id,
                key: field.key(),
                value,
            });
        }
    }
}

/// One value of a lane, as it is stored. See [`port_value`] for why persistence
/// reads the struct rather than a settable `config()` pair.
pub(crate) fn track_value(t: &crate::shared::Track, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::Ord => Value::i64(i64::from(t.order)),
        ConfigField::AudioLayout => Value::i64(t.audio_layout.to_stored()),
        ConfigField::Insertion => Value::i64(t.insertion.to_stored()),
        ConfigField::Channels => Value::i64(i64::from(t.channels.to_bits())),
        ConfigField::FeedInsertion => Value::i64(t.feed?.insertion.to_stored()),
        ConfigField::Fold => Value::i64(t.fold.to_stored()),
        ConfigField::Capture => Value::i64(t.capture.to_stored()),
        ConfigField::Armed => Value::from(t.state.armed),
        ConfigField::Gain => Value::f64(f64::from(t.state.gain)),
        ConfigField::Mute => Value::from(t.state.muted),
        ConfigField::Solo => Value::from(t.state.soloed),
        field => t.config(field)?,
    })
}

/// Everything a recording track is, as the rows that hold it: the `tracks` row —
/// which is its two targets — and one keyed row per field of
/// [`ConfigField::TRACK_ROW`].
fn track_ops(t: &crate::shared::Track, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertTrack {
        id: t.id,
        target: t.target,
        feed: t.feed.map(|f| f.target),
    });

    for field in ConfigField::TRACK_ROW {
        if let Some(value) = track_value(t, field) {
            ops.push(Op::UpsertTrackConfig {
                id: t.id,
                key: field.key(),
                value,
            });
        }
    }
}

/// One value of a take, as it is stored. See [`port_value`] for why persistence
/// reads the struct rather than a settable `config()` pair — here there is no
/// other choice, since nothing about a take is a client-settable configuration
/// value at all.
pub(crate) fn snippet_value(s: &crate::shared::Snippet, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::At => Value::i64(s.at as i64),
        ConfigField::Parts => api::parts::encode(&s.parts)?,
        ConfigField::Ord => Value::i64(i64::from(s.ord)),
        ConfigField::Mute => Value::from(s.muted),
        ConfigField::Name => Value::from(s.name.clone()),
        _ => return None,
    })
}

/// Write the lane and first recording, then the scalar settings and complete
/// parts envelope listed in [`ConfigField::SNIPPET_ROW`].
fn snippet_ops(track_id: TrackId, s: &crate::shared::Snippet, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertSnippet {
        id: s.id,
        track_id,
        recording_id: s.recording_id(),
    });

    for field in ConfigField::SNIPPET_ROW {
        if let Some(value) = snippet_value(s, field) {
            ops.push(Op::UpsertSnippetConfig {
                id: s.id,
                key: field.key(),
                value,
            });
        }
    }
}

/// Everything a project is, as the rows that hold it: its identity, the name,
/// save time and folder of [`ConfigField::PROJECT_ROW`], and its whole
/// arrangement.
///
/// The arrangement is read through the same [`track_value`] and
/// [`snippet_value`] the live tables are written with, so a field that joins
/// `TRACK_ROW` or `SNIPPET_ROW` later is saved into projects without anybody
/// remembering to come back here.
fn project_ops(project: &crate::shared::Project, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertProject { id: project.id });

    for field in ConfigField::PROJECT_ROW {
        let value = match field {
            ConfigField::Name => Value::from(project.name.clone()),
            ConfigField::Saved => Value::i64(project.saved as i64),
            ConfigField::Folder => Value::from(project.folder.clone()),
            _ => continue,
        };

        ops.push(Op::UpsertProjectConfig {
            id: project.id,
            key: field.key(),
            value,
        });
    }

    let mut tracks = Vec::new();

    for stored in &project.tracks {
        let track = stored.to_track();

        let mut snippets = Vec::new();

        for snippet in track.snippets.values() {
            snippets.push(ProjectSnippetRow {
                id: snippet.id,
                recording_id: snippet.recording_id(),
                config: ConfigField::SNIPPET_ROW
                    .into_iter()
                    .filter_map(|field| Some((field.key(), snippet_value(snippet, field)?)))
                    .collect(),
            });
        }

        tracks.push(ProjectTrackRow {
            id: track.id,
            target: track.target,
            feed: track.feed.map(|f| f.target),
            config: ConfigField::TRACK_ROW
                .into_iter()
                .filter_map(|field| Some((field.key(), track_value(&track, field)?)))
                .collect(),
            snippets,
        });
    }

    ops.push(Op::ReplaceProjectTracks {
        id: project.id,
        tracks,
    });
}

/// One value of a recording, as it is stored.
pub(crate) fn recording_value(r: &crate::shared::Recording, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::File => Value::from(r.file.clone()),
        ConfigField::Rate => Value::i64(i64::from(r.rate)),
        ConfigField::Signal => Value::i64(r.signal.to_stored()),
        ConfigField::Channels => Value::i64(i64::from(r.channels)),
        ConfigField::Format => Value::i64(r.format.to_stored()),
        ConfigField::Frames => Value::i64(r.frames as i64),
        ConfigField::Started => Value::i64(r.started as i64),
        ConfigField::Name => Value::from(r.name.clone()),
        ConfigField::Folder => Value::from(r.folder.clone()),
        ConfigField::Removed => Value::from(r.removed),
        ConfigField::Project => match r.project {
            Some(project) => Value::from(project.to_string()),
            None => Value::from(String::new()),
        },
        ConfigField::NotesEdited if r.notes_edited != 0 => Value::i64(r.notes_edited as i64),
        ConfigField::Unfinished if r.unfinished => Value::from(true),
        ConfigField::Unfinished => Value::from(String::new()),
        _ => return None,
    })
}

/// The `library_folders.project_id` of the unowned recordings' folders.
const UNOWNED_FOLDER: i64 = 0;

fn library_folder_owner(owner: Option<ProjectId>) -> i64 {
    owner.map_or(UNOWNED_FOLDER, |project| project.get().cast_signed())
}

/// The column text for one retirement pass, matching [`api::RetiredPass`]'s own
/// kebab-case spelling.
fn retired_pass_key(pass: api::RetiredPass) -> &'static str {
    match pass {
        api::RetiredPass::Startup => "startup",
        api::RetiredPass::AfterRecording => "after-recording",
        api::RetiredPass::Forgotten => "forgotten",
        api::RetiredPass::LibraryRemoved => "library-removed",
        api::RetiredPass::Converted => "converted",
    }
}

/// The other way round. An unrecognized value reads as [`api::RetiredPass`]'s
/// own default rather than failing the whole row.
fn retired_pass_from_key(key: &str) -> api::RetiredPass {
    match key {
        "after-recording" => api::RetiredPass::AfterRecording,
        "forgotten" => api::RetiredPass::Forgotten,
        "library-removed" => api::RetiredPass::LibraryRemoved,
        "converted" => api::RetiredPass::Converted,
        _ => api::RetiredPass::Startup,
    }
}

/// Everything one recording is, as the rows that hold it: the `recordings` row —
/// which is an identifier and no more — and one keyed row per field of
/// [`ConfigField::RECORDING_ROW`].
fn recording_ops(r: &crate::shared::Recording, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertRecording { id: r.id });

    for field in ConfigField::RECORDING_ROW {
        if let Some(value) = recording_value(r, field) {
            ops.push(Op::UpsertRecordingConfig {
                id: r.id,
                key: field.key(),
                value,
            });
        }
    }

    ops.push(Op::ReplaceRecordingHistory {
        id: r.id,
        entries: r.history.clone(),
    });
}

/// One value of a send, as it is stored. See [`port_value`] for why persistence
/// reads the struct rather than a settable pair — a send carries a fader, and a
/// fader is not a client-settable configuration value.
pub(crate) fn send_value(bi: &crate::shared::BusInput, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::Enabled => Value::from(bi.enabled),
        ConfigField::Gain => Value::f64(f64::from(bi.state.gain)),
        ConfigField::Mute => Value::from(bi.state.mute),
        ConfigField::Solo => Value::from(bi.state.solo),
        ConfigField::Balance => Value::f64(f64::from(bi.balance)),
        ConfigField::Analyze => Value::from(bi.analyze),
        ConfigField::Meter => Value::i64(bi.meter_insertion.to_stored()),
        ConfigField::Insertion => Value::i64(bi.insertion.to_stored()),
        ConfigField::Channels => Value::i64(i64::from(bi.channels.to_bits())),
        _ => return None,
    })
}

/// Everything one send is, as the rows that hold it: the `bus_input_links` row —
/// which is the two strips it joins — and one keyed row per field of
/// [`ConfigField::SEND_ROW`].
fn bus_input_ops(bus_id: BusId, from: PortId, bi: &crate::shared::BusInput, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertBusInput { bus_id, from });

    for field in ConfigField::SEND_ROW {
        if let Some(value) = send_value(bi, field) {
            ops.push(Op::UpsertBusInputConfig {
                bus_id,
                from,
                key: field.key(),
                value,
            });
        }
    }
}

/// Everything one bus destination is: the pair, and the map it folds through.
fn bus_output_ops(bus_id: BusId, to: PortId, bo: &crate::shared::BusOutput, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertBusOutput { bus_id, to });

    ops.push(Op::UpsertBusOutputConfig {
        bus_id,
        to,
        key: ConfigField::Channels.key(),
        value: Value::i64(i64::from(bo.channels.to_bits())),
    });
}

/// Everything one direct out is: the pair, the map, and the point on the source
/// strip it is taken from.
fn port_output_ops(from: PortId, to: PortId, output: PortOutput, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertPortOutput { from, to });

    ops.push(Op::UpsertPortOutputConfig {
        from,
        to,
        key: ConfigField::Channels.key(),
        value: Value::i64(i64::from(output.channels.to_bits())),
    });

    ops.push(Op::UpsertPortOutputConfig {
        from,
        to,
        key: ConfigField::Insertion.key(),
        value: Value::i64(output.insertion.to_stored()),
    });
}

/// Where a plugin stands in its chain, as it is stored. See [`port_value`] for
/// why persistence reads the struct.
pub(crate) fn plugin_value(p: &crate::shared::Plugin, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::Insertion => Value::i64(p.insertion.to_stored()),
        ConfigField::Ord => Value::i64(i64::from(p.order)),
        ConfigField::Enabled => Value::from(p.enabled),
        ConfigField::Name => Value::from(p.name.clone()),
        ConfigField::PluginWidth => Value::i64(p.width.to_stored()),
        ConfigField::ChainIn => Value::i64(i64::from(p.ports.inputs)),
        ConfigField::ChainOut => Value::i64(i64::from(p.ports.outputs)),
        ConfigField::ChainInChannels => Value::i64(p.ports.channel_bits(Direction::Input)),
        ConfigField::ChainOutChannels => Value::i64(p.ports.channel_bits(Direction::Output)),
        _ => return None,
    })
}

/// Queue the row for a plugin, where it stands in its chain, and a row for each
/// of its settings.
fn push_plugin_ops(ops: &mut Vec<Op>, host: ChainHost, p: &crate::shared::Plugin) {
    ops.push(Op::UpsertPlugin {
        host,
        id: p.id,
        kind: p.kind,
    });

    for field in ConfigField::PLUGIN_ROW {
        if let Some(value) = plugin_value(p, field) {
            ops.push(Op::UpsertPluginSetting {
                host,
                id: p.id,
                key: field.as_str().to_owned(),
                value,
            });
        }
    }

    ops.push(Op::ReplacePluginKeys {
        host,
        id: p.id,
        keys: p.keys.clone(),
    });

    ops.push(Op::ReplacePluginTaps {
        host,
        id: p.id,
        taps: p.taps.clone(),
    });

    for (key, value) in p.settings() {
        ops.push(Op::UpsertPluginSetting {
            host,
            id: p.id,
            key: key.to_string(),
            value: value.clone(),
        });
    }
}

/// Load the full configuration from the read connection.
fn load_all(r: &mut Read) -> Result<Config> {
    let mut app_config = BTreeMap::new();
    let mut q = r.select_config.query()?;

    while let Some((key, payload)) = q.next().transpose()? {
        let Some(value) = api::value_from_json(&payload) else {
            tracing::warn!(%key, "Skipping unreadable setting");
            continue;
        };

        if key == api::SoloConfig::KEY && api::SoloConfig::decode(&value).is_none() {
            tracing::warn!(%key, "Skipping unsupported solo configuration; listening defaults restored");
            continue;
        }

        app_config.insert(key, value);
    }

    let mut sessions = BTreeMap::new();
    let mut q = r.select_sessions.query()?;

    while let Some((id,)) = q.next().transpose()? {
        sessions.insert(
            id,
            Session {
                id,
                name: String::new(),
                style: Style::default(),
            },
        );
    }

    let mut session_config: BTreeMap<SessionId, BTreeMap<ConfigKey, Value>> = BTreeMap::new();
    let mut q = r.select_session_config.query()?;

    while let Some((id, key, payload)) = q.next().transpose()? {
        let Some(value) = api::value_from_json(&payload) else {
            tracing::warn!(%key, "Skipping unreadable session setting");
            continue;
        };

        let own = ConfigField::from_key(&key).is_some_and(|f| ConfigField::SESSION.contains(&f));

        if !own {
            session_config.entry(id).or_default().insert(key, value);
            continue;
        }

        let Some(session) = sessions.get_mut(&id) else {
            continue;
        };

        session.set_config(key, &value);
    }

    let mut ports = Vec::new();
    let mut q = r.select_ports.query()?;

    while let Some((id, direction)) = q.next().transpose()? {
        ports.push(Port {
            direction,
            id,
            midi_enabled: false,
            order: 0,
            channel: Channel::default(),
            kind: Kind::Unknown,
            style: Style::default(),
            controllers: Vec::new(),
            controller_managed: false,
            name: String::new(),
            gain: 1.0,
            trim: 1.0,
            output_gain: api::DEFAULT_OUTPUT_GAIN,
            output_delay: 0,
            report_latency: None,
            auto_output_delay: false,
            virtual_instrument: false,
            polarity: Polarity::FLAT,
            balance: 0.0,
            mute: false,
            solo: false,
            analyze: false,
            meter: api::MeterTaps::DEFAULT,
            monitor: false,
            connected: true,
            disconnectable: false,
            desktop: false,
            device: true,
            app_hold: api::AppHold::Suggest,
            width: api::STRIP_UNITS,
            layout: None,
            outputs: BTreeMap::new(),
        });
    }

    let mut graph_links = Vec::new();
    let mut q = r.select_port_config.query()?;

    while let Some((id, key, value)) = q.next().transpose()? {
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        if !ports.iter().any(|p| p.id == id) {
            continue;
        }

        if let Some(link) = api::graph_link_of(&key) {
            let Some(config) = api::GraphLinkConfig::decode(&value) else {
                tracing::warn!(?id, ?link, "Skipping unreadable graph link");
                continue;
            };

            graph_links.push(GraphLink {
                id: link,
                port: id,
                target: config.target,
                direction: config.direction,
                rule: config.rule,
                enabled: config.enabled,
                exclusive: config.exclusive,
            });

            continue;
        }

        let Some(port) = ports.iter_mut().find(|p| p.id == id) else {
            continue;
        };

        port.set_config(key, &value);
    }

    let mut q = r.select_port_output_links.query()?;

    while let Some((from, to)) = q.next().transpose()? {
        let Some(port) = ports.iter_mut().find(|p| p.id == from) else {
            continue;
        };

        port.outputs.insert(
            to,
            PortOutput {
                channels: ChannelMap::AUTO,
                insertion: Insertion::Unknown,
            },
        );
    }

    let mut q = r.select_port_output_link_config.query()?;

    while let Some((from, to, key, value)) = q.next().transpose()? {
        let Some(output) = ports
            .iter_mut()
            .find(|p| p.id == from)
            .and_then(|p| p.outputs.get_mut(&to))
        else {
            continue;
        };

        let Some(value) = api::value_from_json(&value).and_then(|v| v.to_i64()) else {
            continue;
        };

        match ConfigField::from_key(&key) {
            Some(ConfigField::Channels) => {
                output.channels = ChannelMap::from_bits(u16::try_from(value).unwrap_or(0));
            }
            Some(ConfigField::Insertion) => {
                output.insertion = Insertion::from_stored(value);
            }
            _ => {}
        }
    }

    let mut buses = BTreeMap::new();
    let mut q = r.select_buses.query()?;

    while let Some((id, signal)) = q.next().transpose()? {
        buses.insert(
            id,
            Bus {
                id,
                signal,
                midi_enabled: None,
                name: String::new(),
                style: Style::default(),
                order: 0,
                kind: Kind::Unknown,
                gain: 1.0,
                balance: 0.0,
                mute: false,
                solo: false,
                meter: api::MeterTaps::DEFAULT,
                analyze: false,
                desktop: false,
                width: api::STRIP_UNITS,
                layout: None,
                inputs: BTreeMap::new(),
                outputs: BTreeMap::new(),
            },
        );
    }

    let mut q = r.select_bus_config.query()?;

    while let Some((id, key, value)) = q.next().transpose()? {
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(bus) = buses.get_mut(&id) else {
            continue;
        };

        bus.set_config(key, &value);
    }

    let mut q = r.select_bus_input_links.query()?;

    while let Some((bus_id, from)) = q.next().transpose()? {
        if let Some(bus) = buses.get_mut(&bus_id) {
            bus.inputs.insert(from, BusInput::default());
        }
    }

    let mut q = r.select_bus_input_link_config.query()?;

    while let Some((bus_id, from, key, value)) = q.next().transpose()? {
        let Some(link) = buses.get_mut(&bus_id).and_then(|b| b.inputs.get_mut(&from)) else {
            continue;
        };

        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        link.set_config(key, &value);
    }

    let mut q = r.select_bus_output_links.query()?;

    while let Some((bus_id, to)) = q.next().transpose()? {
        if let Some(bus) = buses.get_mut(&bus_id) {
            bus.outputs.insert(to, BusOutput::default());
        }
    }

    let mut q = r.select_bus_output_link_config.query()?;

    while let Some((bus_id, to, key, value)) = q.next().transpose()? {
        let Some(link) = buses.get_mut(&bus_id).and_then(|b| b.outputs.get_mut(&to)) else {
            continue;
        };

        if ConfigField::from_key(&key) != Some(ConfigField::Channels) {
            continue;
        }

        if let Some(bits) = api::value_from_json(&value).and_then(|v| v.to_i64()) {
            link.channels = ChannelMap::from_bits(u16::try_from(bits).unwrap_or(0));
        }
    }

    let mut dcas = BTreeMap::new();
    let mut q = r.select_dcas.query()?;

    while let Some((id,)) = q.next().transpose()? {
        dcas.insert(
            id,
            Dca {
                id,
                name: String::new(),
                style: Style::default(),
                order: 0,
                gain: 1.0,
                mute: false,
                solo: false,
                desktop: false,
                width: api::STRIP_UNITS,
                layout: None,
                targets: BTreeSet::new(),
            },
        );
    }

    let mut q = r.select_dca_config.query()?;

    while let Some((id, key, value)) = q.next().transpose()? {
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(dca) = dcas.get_mut(&id) else {
            continue;
        };

        dca.set_config(key, &value);
    }

    let mut q = r.select_dca_targets.query()?;

    while let Some((dca_id, kind, port_id, bus_id)) = q.next().transpose()? {
        let target = match kind {
            TARGET_PORT => {
                let Some(id) = port_id else {
                    continue;
                };
                DcaTarget::Port { id }
            }
            TARGET_BUS => {
                let Some(id) = bus_id else {
                    continue;
                };
                DcaTarget::Bus { id }
            }
            _ => continue,
        };

        if let Some(dca) = dcas.get_mut(&dca_id) {
            dca.targets.insert(target);
        }
    }

    let mut port_settings = load_settings(r.select_port_plugin_config.query()?)?;
    let mut port_keys = load_keys(r.select_port_plugin_keys.query()?)?;
    load_chain_keys(r.select_port_plugin_chain_keys.query()?, &mut port_keys)?;
    let mut port_taps = load_taps(r.select_port_plugin_taps.query()?)?;
    load_bus_taps(r.select_port_plugin_bus_taps.query()?, &mut port_taps)?;
    let mut plugins: BTreeMap<ChainHost, Vec<Plugin>> = BTreeMap::new();
    let mut q = r.select_port_plugins.query()?;

    while let Some((id, port_id, kind)) = q.next().transpose()? {
        let Ok(kind) = PluginKind::from_str(&kind) else {
            tracing::warn!(?id, kind, "Skipping port plugin of unknown kind");
            continue;
        };

        plugins
            .entry(ChainHost::Port { id: port_id })
            .or_default()
            .push(plugin_from(
                id,
                kind,
                port_settings.remove(&id).unwrap_or_default(),
                port_keys.remove(&id).unwrap_or_default(),
                port_taps.remove(&id).unwrap_or_default(),
            ));
    }

    let mut bus_settings = load_settings(r.select_bus_plugin_config.query()?)?;
    let mut bus_keys = load_keys(r.select_bus_plugin_keys.query()?)?;
    load_chain_keys(r.select_bus_plugin_chain_keys.query()?, &mut bus_keys)?;
    let mut bus_taps = load_taps(r.select_bus_plugin_taps.query()?)?;
    let mut q = r.select_bus_plugins.query()?;

    while let Some((id, bus_id, kind)) = q.next().transpose()? {
        let Ok(kind) = PluginKind::from_str(&kind) else {
            tracing::warn!(?id, kind, "Skipping bus plugin of unknown kind");
            continue;
        };

        plugins
            .entry(ChainHost::Bus { id: bus_id })
            .or_default()
            .push(plugin_from(
                id,
                kind,
                bus_settings.remove(&id).unwrap_or_default(),
                bus_keys.remove(&id).unwrap_or_default(),
                bus_taps.remove(&id).unwrap_or_default(),
            ));
    }

    for chain in plugins.values_mut() {
        chain.sort_by_key(|p| (p.order, p.id));
    }

    for (host, chain) in &mut plugins {
        prune_chain_keys(*host, chain);
    }

    let mut tracks = BTreeMap::new();
    let mut q = r.select_tracks.query()?;

    while let Some((id, kind, port_id, bus_id, feed_kind, feed_port_id, feed_bus_id)) =
        q.next().transpose()?
    {
        let target = read_target(kind, port_id, bus_id);

        let feed = read_target(feed_kind, feed_port_id, feed_bus_id).map(|target| api::TrackFeed {
            target,
            insertion: Insertion::Unknown,
        });

        tracks.insert(
            id,
            Track {
                id,
                name: String::new(),
                style: Style::default(),
                height: 0,
                order: 0,
                target,
                insertion: Insertion::Unknown,
                playback_insertion: Insertion::Unknown,
                audio_layout: api::TrackAudioLayout::MISSING,
                channels: ChannelMap::AUTO,
                feed,
                fold: api::Fold::default(),
                capture: api::TrackCapture::Both,
                armed: false,
                gain: 1.0,
                muted: false,
                soloed: false,
                snippets: BTreeMap::new(),
            },
        );
    }

    let mut q = r.select_track_config.query()?;

    while let Some((id, key, value)) = q.next().transpose()? {
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(track) = tracks.get_mut(&id) else {
            continue;
        };

        track.set_config(key, &value);
    }

    // A desk stored before playback-insertion existed has no row for it at
    // all; the migration that backfills one for every existing track is the
    // normal path, but this is the defensive fallback if that row is still
    // somehow missing. Falling back to the record tap rather than a fixed
    // default is what keeps a track's takes playing back through the
    // processing they were recorded through.
    for track in tracks.values_mut() {
        if track.playback_insertion == Insertion::Unknown {
            track.playback_insertion = track.insertion;
        }
    }

    let mut recordings = BTreeMap::new();
    let mut q = r.select_recordings.query()?;

    while let Some((id,)) = q.next().transpose()? {
        recordings.insert(
            id,
            crate::config::Recording {
                id,
                file: String::new(),
                rate: 0,
                signal: api::Signal::default(),
                channels: 0,
                format: api::SampleFormat::default(),
                frames: 0,
                started: 0,
                name: String::new(),
                folder: String::new(),
                project: None,
                removed: false,
                notes_edited: 0,
                unfinished: false,
                history: Vec::new(),
            },
        );
    }

    let mut q = r.select_recording_config.query()?;

    while let Some((id, key, value)) = q.next().transpose()? {
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(recording) = recordings.get_mut(&id) else {
            continue;
        };

        recording.set_config(key, &value);
    }

    let mut q = r.select_recording_history.query()?;
    while let Some((id, at, action, outcome, detail_json)) = q.next().transpose()? {
        let Some(recording) = recordings.get_mut(&id) else {
            continue;
        };
        let Ok(action) = musli::json::from_str(&action) else {
            tracing::warn!(?id, "Skipping recording history row with unreadable action");
            continue;
        };
        let Ok(outcome) = musli::json::from_str(&outcome) else {
            tracing::warn!(
                ?id,
                "Skipping recording history row with unreadable outcome"
            );
            continue;
        };
        let detail = match detail_json {
            None => None,
            Some(detail) => match musli::json::from_str(&detail) {
                Ok(detail) => Some(detail),
                Err(error) => {
                    tracing::warn!(?id, ?error, "Skipping unreadable recording history detail");
                    continue;
                }
            },
        };
        recording.history.push(api::RecordingHistoryEntry {
            at: at.max(0) as u64,
            action,
            outcome,
            detail,
        });
    }

    recordings.retain(|id, r| {
        if r.file.is_empty() {
            tracing::error!(
                ?id,
                "A recording row has no file, so it names no audio. Every take \
                 that played it is dropped with it, and its audio -- if any is \
                 on disk -- is set aside by the startup pass rather than deleted."
            );

            return false;
        }

        true
    });

    let mut q = r.select_snippets.query()?;

    let mut snippet_lanes = BTreeMap::new();

    while let Some((id, track_id, recording_id)) = q.next().transpose()? {
        let Some(track) = tracks.get_mut(&track_id) else {
            continue;
        };

        if !recordings.contains_key(&recording_id) {
            tracing::warn!(?id, ?recording_id, "Skipping unreadable snippet");
            continue;
        }

        track.snippets.insert(
            id,
            Snippet {
                id,
                at: 0,
                ord: 0,
                muted: false,
                name: String::new(),
                parts: None,
            },
        );

        snippet_lanes.insert(id, track_id);
    }

    let mut q = r.select_snippet_config.query()?;

    while let Some((id, key, value)) = q.next().transpose()? {
        // Obsolete indexed-part keys are not in ConfigField. Ignore them here;
        // the missing supported envelope rejects their snippet below.
        let Ok(key) = key.parse() else {
            continue;
        };

        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(snippet) = snippet_lanes
            .get(&id)
            .and_then(|track_id| tracks.get_mut(track_id))
            .and_then(|track| track.snippets.get_mut(&id))
        else {
            continue;
        };

        snippet.set_config(key, &value);
    }

    for track in tracks.values_mut() {
        track.snippets.retain(|id, snippet| {
            let Some(parts) = &snippet.parts else {
                tracing::warn!(?id, "Skipping snippet with missing, invalid or unsupported parts envelope");
                return false;
            };

            if let Some(part) = parts.iter().find(|part| !recordings.contains_key(&part.recording_id)) {
                tracing::warn!(?id, recording_id = ?part.recording_id, "Skipping snippet with unreadable part recording");
                return false;
            }

            true
        });
    }

    let mut projects = BTreeMap::new();
    let mut q = r.select_projects.query()?;

    while let Some((id,)) = q.next().transpose()? {
        projects.insert(
            id,
            crate::config::Project {
                id,
                name: String::new(),
                saved: 0,
                folder: String::new(),
                tracks: BTreeMap::new(),
            },
        );
    }

    let mut q = r.select_project_config.query()?;

    while let Some((id, key, value)) = q.next().transpose()? {
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(project) = projects.get_mut(&id) else {
            continue;
        };

        project.set_config(key, &value);
    }

    let mut q = r.select_project_tracks.query()?;

    while let Some((project_id, id, kind, port_id, bus_id, feed_kind, feed_port_id, feed_bus_id)) =
        q.next().transpose()?
    {
        let Some(project) = projects.get_mut(&project_id) else {
            continue;
        };

        let target = read_target(kind, port_id, bus_id);

        let feed = read_target(feed_kind, feed_port_id, feed_bus_id).map(|target| api::TrackFeed {
            target,
            insertion: Insertion::Unknown,
        });

        project.tracks.insert(
            id,
            Track {
                id,
                name: String::new(),
                style: Style::default(),
                height: 0,
                order: 0,
                target,
                insertion: Insertion::Unknown,
                playback_insertion: Insertion::Unknown,
                audio_layout: api::TrackAudioLayout::MISSING,
                channels: ChannelMap::AUTO,
                feed,
                fold: api::Fold::default(),
                capture: api::TrackCapture::Both,
                armed: false,
                gain: 1.0,
                muted: false,
                soloed: false,
                snippets: BTreeMap::new(),
            },
        );
    }

    let mut q = r.select_project_track_config.query()?;

    while let Some((project_id, id, key, value)) = q.next().transpose()? {
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(track) = projects
            .get_mut(&project_id)
            .and_then(|p| p.tracks.get_mut(&id))
        else {
            continue;
        };

        track.set_config(key, &value);
    }

    // A project saved before the record and playback taps were separate has no
    // playback row, exactly as a live lane may not; fall back to the record tap
    // for the same reason.
    for project in projects.values_mut() {
        for track in project.tracks.values_mut() {
            if track.playback_insertion == Insertion::Unknown {
                track.playback_insertion = track.insertion;
            }
        }
    }

    let mut project_snippet_lanes = BTreeMap::new();
    let mut q = r.select_project_snippets.query()?;

    while let Some((project_id, id, track_id, recording_id)) = q.next().transpose()? {
        let Some(track) = projects
            .get_mut(&project_id)
            .and_then(|p| p.tracks.get_mut(&track_id))
        else {
            continue;
        };

        if !recordings.contains_key(&recording_id) {
            tracing::warn!(
                ?project_id,
                ?id,
                ?recording_id,
                "Skipping a saved take whose recording is no longer here"
            );
            continue;
        }

        track.snippets.insert(
            id,
            Snippet {
                id,
                at: 0,
                ord: 0,
                muted: false,
                name: String::new(),
                parts: None,
            },
        );

        project_snippet_lanes.insert((project_id, id), track_id);
    }

    let mut q = r.select_project_snippet_config.query()?;

    while let Some((project_id, id, key, value)) = q.next().transpose()? {
        let Ok(key) = key.parse() else {
            continue;
        };

        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(snippet) = project_snippet_lanes
            .get(&(project_id, id))
            .and_then(|track_id| projects.get_mut(&project_id)?.tracks.get_mut(track_id))
            .and_then(|track| track.snippets.get_mut(&id))
        else {
            continue;
        };

        snippet.set_config(key, &value);
    }

    for (project_id, project) in &mut projects {
        for track in project.tracks.values_mut() {
            track.snippets.retain(|id, snippet| {
                let Some(parts) = &snippet.parts else {
                    tracing::warn!(?project_id, ?id, "Skipping a saved take with a missing, invalid or unsupported parts envelope");
                    return false;
                };

                if let Some(part) = parts.iter().find(|part| !recordings.contains_key(&part.recording_id)) {
                    tracing::warn!(?project_id, ?id, recording_id = ?part.recording_id, "Skipping a saved take whose part recording is no longer here");
                    return false;
                }

                true
            });
        }
    }

    let mut project_folders = BTreeSet::new();
    let mut q = r.select_project_folders.query()?;

    while let Some((name,)) = q.next().transpose()? {
        project_folders.insert(name);
    }

    let mut library_folders = BTreeSet::new();
    let mut q = r.select_library_folders.query()?;

    while let Some((owner, name)) = q.next().transpose()? {
        let owner = (owner != UNOWNED_FOLDER).then(|| ProjectId::new(owner.cast_unsigned()));
        library_folders.insert((owner, name));
    }

    Ok(Config {
        recordings,
        projects,
        project_folders,
        library_folders,
        config: app_config,
        sessions,
        session_config,
        ports,
        buses,
        dcas,
        graph_links,
        plugins,
        tracks,
    })
}

/// One plugin, with its structure taken back out of the settings it shares a
/// table with.
fn plugin_from(
    id: PluginId,
    kind: PluginKind,
    mut settings: BTreeMap<ConfigKey, Value>,
    keys: Vec<PluginKey>,
    taps: Vec<api::PluginTap>,
) -> Plugin {
    let mut plugin = Plugin {
        id,
        kind,
        name: String::new(),
        insertion: Insertion::Unknown,
        order: 0,
        enabled: true,
        width: api::PluginWidth::FOLLOW,
        settings: BTreeMap::new(),
        keys,
        ports: ChainPorts::DEFAULT,
        taps,
    };

    for field in ConfigField::PLUGIN_ROW {
        let Some(value) = settings.remove(&field.key()) else {
            continue;
        };

        if field == ConfigField::Name {
            plugin.name = value.decode::<String>().unwrap_or_default();
            continue;
        }

        if field == ConfigField::Enabled {
            if let Some(enabled) = value.as_bool() {
                plugin.enabled = enabled;
            }

            continue;
        }

        let Some(value) = value.to_i64() else {
            continue;
        };

        match field {
            ConfigField::Insertion => plugin.insertion = Insertion::from_stored(value),
            ConfigField::Ord => plugin.order = value as u32,
            ConfigField::PluginWidth => plugin.width = api::PluginWidth::from_stored(value),
            ConfigField::ChainIn => plugin.ports.inputs = value.try_into().unwrap_or(0),
            ConfigField::ChainOut => plugin.ports.outputs = value.try_into().unwrap_or(0),
            ConfigField::ChainInChannels => {
                plugin.ports = plugin.ports.from_channel_bits(Direction::Input, value);
            }
            ConfigField::ChainOutChannels => {
                plugin.ports = plugin.ports.from_channel_bits(Direction::Output, value);
            }
            _ => {}
        }
    }

    plugin.settings = settings;
    plugin
}

/// Collect a settings table into a map per plugin.
fn load_settings(
    mut q: sqll::BoundStatement<'_, (), (PluginId, String, String)>,
) -> Result<BTreeMap<PluginId, BTreeMap<ConfigKey, Value>>> {
    let mut settings: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();

    while let Some((plugin_id, key, value)) = q.next().transpose()? {
        let Ok(key) = key.parse::<ConfigKey>() else {
            tracing::warn!(?plugin_id, key, "Skipping invalid plugin setting key");
            continue;
        };

        let Some(value) = api::value_from_json(&value) else {
            tracing::warn!(?plugin_id, %key, "Skipping unreadable plugin setting");
            continue;
        };

        settings.entry(plugin_id).or_default().insert(key, value);
    }

    Ok(settings)
}

/// Collect a key table into the keys standing on each plugin.
fn load_keys(
    mut q: sqll::BoundStatement<'_, (), (PluginId, i64, PortId, Insertion, ChannelMap)>,
) -> Result<BTreeMap<PluginId, Vec<PluginKey>>> {
    let mut links: BTreeMap<_, Vec<_>> = BTreeMap::new();

    while let Some((plugin_id, input, port, insertion, channels)) = q.next().transpose()? {
        let Ok(input) = u8::try_from(input) else {
            tracing::warn!(?plugin_id, input, "Skipping key on an impossible input");
            continue;
        };

        links
            .entry(plugin_id)
            .or_default()
            .push(PluginKey::new(input, port, insertion, channels));
    }

    Ok(links)
}

/// Add a chain-key table to the keys standing on each plugin. A strip key on
/// the same input wins, which only a hand-edited database can have.
fn load_chain_keys(
    mut q: sqll::BoundStatement<'_, (), (PluginId, i64, PluginId, ChannelMap, Option<i64>)>,
    links: &mut BTreeMap<PluginId, Vec<PluginKey>>,
) -> Result<()> {
    while let Some((plugin_id, input, source, channels, output)) = q.next().transpose()? {
        let Ok(input) = u8::try_from(input) else {
            tracing::warn!(?plugin_id, input, "Skipping key on an impossible input");
            continue;
        };

        let output = match output.map(u8::try_from) {
            None => None,
            Some(Ok(output)) => Some(output),
            Some(Err(..)) => {
                tracing::warn!(?plugin_id, input, "Skipping key off an impossible output");
                continue;
            }
        };

        let keys = links.entry(plugin_id).or_default();

        if keys.iter().any(|key| key.input == input) {
            tracing::warn!(?plugin_id, input, "Skipping a second key on one input");
            continue;
        }

        keys.push(match output {
            Some(output) => PluginKey::from_output(input, source, output, channels),
            None => PluginKey::from_plugin(input, source, channels),
        });
    }

    Ok(())
}

/// **Drop the keys off another plugin that would hear nothing**: a source
/// gone, no longer before the plugin listening, or lacking the output named.
/// The desk refuses and drops such keys as they arise, so one found here is
/// worth a line in the log; the input goes back to the chain.
fn prune_chain_keys(host: ChainHost, chain: &mut [Plugin]) {
    let outputs = |plugin: &Plugin| dsp::descriptor(plugin.kind).outputs.len();

    let stale = chain
        .iter()
        .flat_map(|plugin| {
            plugin
                .keys
                .iter()
                .filter(|key| !api::feed_holds(chain, plugin.id, key.source(), outputs))
                .map(move |key| (plugin.id, *key))
        })
        .collect::<Vec<_>>();

    for (id, key) in stale {
        tracing::warn!(
            ?host,
            plugin = ?id,
            source = ?key.plugin,
            output = ?key.output,
            "Dropping a plugin key off a plugin that does not run before it"
        );

        let Some(plugin) = chain.iter_mut().find(|plugin| plugin.id == id) else {
            continue;
        };

        plugin.keys.retain(|k| k.input != key.input);
        plugin.ports = plugin
            .ports
            .join(Direction::Input, usize::from(key.input), true);
    }
}

/// Collect a tap table into the set of links each plugin has.
fn load_taps(
    mut q: sqll::BoundStatement<'_, (), (PluginId, i64, PortId, ChannelMap)>,
) -> Result<BTreeMap<PluginId, Vec<PluginTap>>> {
    let mut links: BTreeMap<_, Vec<_>> = BTreeMap::new();

    while let Some((plugin_id, output, port, channels)) = q.next().transpose()? {
        let Ok(output) = u8::try_from(output) else {
            tracing::warn!(?plugin_id, output, "Skipping plugin tap of unknown output");
            continue;
        };

        links
            .entry(plugin_id)
            .or_default()
            .push(PluginTap::to_port(output, port, channels));
    }

    Ok(links)
}

/// The same, for the taps that deliver into a bus rather than an output port —
/// which only an input port's chain has. Folded into the same map, since a tap
/// is a tap once it is read.
fn load_bus_taps(
    mut q: sqll::BoundStatement<'_, (), (PluginId, i64, BusId, ChannelMap)>,
    into: &mut BTreeMap<PluginId, Vec<PluginTap>>,
) -> Result<()> {
    while let Some((plugin_id, output, bus, channels)) = q.next().transpose()? {
        let Ok(output) = u8::try_from(output) else {
            tracing::warn!(?plugin_id, output, "Skipping plugin tap of unknown output");
            continue;
        };

        into.entry(plugin_id).or_default().push(PluginTap::new(
            output,
            api::TapTarget::Bus { id: bus },
            channels,
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::future::poll_fn;
    use std::task::Poll;

    use super::*;
    use api::Rule;
    use tokio::runtime::Builder;
    use tokio::sync::oneshot;
    use tokio::time::timeout;

    /// A stored application-level setting, as the column holds it: a JSON
    /// document the component that owns the key decodes.
    fn stored(json: &str) -> Value {
        api::value_from_json(json).expect("a payload is JSON")
    }

    /// Library admission waits asynchronously, so database statements holding
    /// pool permits can still get a blocking thread and release them.
    #[test]
    fn library_admission_does_not_starve_queued_database_work() -> Result<()> {
        Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(2)
            .enable_time()
            .build()?
            .block_on(async {
                let db = Db::open(memory_db())?.without_default_desk();
                let mut permits = Vec::new();

                for _ in 0..4 {
                    permits.push(Arc::new(parking_lot::Mutex::new(Some(
                        db.pool.clone().shared().await?,
                    ))));
                }

                let library_work = crate::tracks::library_files::Work::default();
                let (started_send, started) = oneshot::channel();
                let moving = db.clone();
                let first = tokio::spawn(library_work.run("test-library-move", move || {
                    let _ = started_send.send(());
                    moving.move_files(&[], &[], || Ok(()))
                }));

                timeout(Duration::from_secs(1), started)
                    .await
                    .map_err(|_| anyhow::anyhow!("library move did not reach the pool"))
                    .and_then(|result| result.map_err(Into::into))?;

                let second = library_work.run("test-library-waiter", || {});
                tokio::pin!(second);
                poll_fn(|context| {
                    assert!(second.as_mut().poll(context).is_pending());
                    Poll::Ready(())
                })
                .await;

                let (statement_send, statement_started) = oneshot::channel();
                let first_permit = permits[0].clone();
                let first_statement = blocking::spawn("test-db-permit", move || {
                    drop(first_permit.lock().take());
                    let _ = statement_send.send(());
                });
                let mut statements = vec![first_statement];
                statements.extend(permits.iter().skip(1).map(|permit| {
                    let permit = permit.clone();
                    blocking::spawn("test-db-permit", move || drop(permit.lock().take()))
                }));

                let starved = timeout(Duration::from_millis(50), statement_started)
                    .await
                    .is_err();
                if starved {
                    for permit in &permits {
                        drop(permit.lock().take());
                    }
                }
                for statement in statements {
                    timeout(Duration::from_secs(1), statement)
                        .await
                        .map_err(|_| {
                            anyhow::anyhow!("a queued database statement was starved")
                        })??;
                }

                let first = timeout(Duration::from_secs(1), first)
                    .await
                    .map_err(|_| anyhow::anyhow!("library move did not finish"))?
                    .map_err(|error| anyhow::anyhow!("library task failed: {error}"))?
                    .map_err(|error| anyhow::anyhow!("library admission failed: {error}"))?;
                first.expect("the database move succeeds");

                timeout(
                    Duration::from_secs(1),
                    poll_fn(|context| second.as_mut().poll(context)),
                )
                .await
                .map_err(|_| anyhow::anyhow!("next library operation did not finish"))?
                .map_err(|error| anyhow::anyhow!("next library admission failed: {error}"))?;
                assert!(
                    !starved,
                    "a waiting library request starved queued database work"
                );

                Ok(())
            })
    }

    /// A blocking waiter consumes the last blocking thread, leaving statements
    /// that already hold pool permits unable to run. The release channel is a
    /// test-only escape hatch so this reproduction never leaves a runtime
    /// waiting for deliberately parked work at shutdown.
    #[test]
    fn a_blocking_library_waiter_starves_queued_database_work() -> Result<()> {
        Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(2)
            .enable_time()
            .build()?
            .block_on(async {
                let db = Db::open(memory_db())?.without_default_desk();
                let mut permits = Vec::new();

                for _ in 0..4 {
                    permits.push(db.pool.clone().shared().await?);
                }

                let (move_send, move_started) = oneshot::channel();
                let moving = db.clone();
                let move_files = blocking::spawn("test-library-move", move || {
                    let _ = move_send.send(());
                    moving.move_files(&[], &[], || Ok(()))
                });
                timeout(Duration::from_secs(1), move_started)
                    .await
                    .map_err(|_| anyhow::anyhow!("library move did not reach the pool"))
                    .and_then(|result| result.map_err(Into::into))?;

                let (wait_send, waiter_started) = oneshot::channel();
                let (release, waiting) = oneshot::channel();
                let waiter = blocking::spawn("test-library-waiter", move || {
                    let _ = wait_send.send(());
                    let _ = waiting.blocking_recv();
                });
                timeout(Duration::from_secs(1), waiter_started)
                    .await
                    .map_err(|_| anyhow::anyhow!("library waiter did not reach the pool"))
                    .and_then(|result| result.map_err(Into::into))?;

                let mut statements = permits
                    .into_iter()
                    .map(|permit| blocking::spawn("test-db-permit", move || drop(permit)))
                    .collect::<Vec<_>>();
                let first = statements.first_mut().expect("a queued statement");
                assert!(
                    timeout(Duration::from_millis(50), first).await.is_err(),
                    "the queued statement ran while both blocking threads were occupied"
                );

                let _ = release.send(());
                timeout(Duration::from_secs(1), waiter)
                    .await
                    .map_err(|_| anyhow::anyhow!("library waiter did not release"))??;
                for statement in statements {
                    timeout(Duration::from_secs(1), statement)
                        .await
                        .map_err(|_| {
                            anyhow::anyhow!("a queued database statement did not run")
                        })??;
                }
                timeout(Duration::from_secs(1), move_files)
                    .await
                    .map_err(|_| anyhow::anyhow!("library move did not finish"))??
                    .expect("the database move succeeds");

                Ok(())
            })
    }

    /// Cancelling the request that submitted a file operation does not release
    /// its admission before the blocking operation itself returns.
    #[test]
    fn cancelled_library_request_keeps_file_admission_until_its_work_finishes() -> Result<()> {
        Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(2)
            .enable_time()
            .build()?
            .block_on(async {
                let library_work = crate::tracks::library_files::Work::default();
                let (started_send, started) = oneshot::channel();
                let (release, waiting) = oneshot::channel();
                let first = tokio::spawn(library_work.run("test-library-cancelled", move || {
                    let _ = started_send.send(());
                    let _ = waiting.blocking_recv();
                }));
                timeout(Duration::from_secs(1), started)
                    .await
                    .map_err(|_| anyhow::anyhow!("first library operation did not start"))
                    .and_then(|result| result.map_err(Into::into))?;

                first.abort();
                assert!(
                    first
                        .await
                        .expect_err("the request is cancelled")
                        .is_cancelled()
                );

                let (next_send, next_started) = oneshot::channel();
                let next = tokio::spawn(library_work.run("test-library-after-cancel", move || {
                    let _ = next_send.send(());
                }));
                let started_early = timeout(Duration::from_millis(50), next_started).await;

                let _ = release.send(());
                timeout(Duration::from_secs(1), next)
                    .await
                    .map_err(|_| anyhow::anyhow!("next library operation did not finish"))?
                    .map_err(|error| anyhow::anyhow!("next library task failed: {error}"))?
                    .map_err(|error| anyhow::anyhow!("next library admission failed: {error}"))?;
                assert!(
                    started_early.is_err(),
                    "cancelling the request released its file admission"
                );

                Ok(())
            })
    }

    #[tokio::test]
    async fn recording_history_round_trips_with_its_recording() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;
        let recording_id = RecordingId::new(42);
        let entries = vec![
            api::RecordingHistoryEntry {
                at: 100,
                action: api::RecordingHistoryAction::Repaired,
                outcome: api::RecordingHistoryOutcome::Refused(api::ActionRefusal::Missing),
                detail: Some(api::RecordingHistoryDetail::Repair {
                    file: api::FileOutcome::Refused(api::ActionRefusal::Missing),
                    waveform: api::WaveformOutcome::Unchanged,
                    accepted_loss_bytes: None,
                }),
            },
            api::RecordingHistoryEntry {
                at: 100,
                action: api::RecordingHistoryAction::Checked,
                outcome: api::RecordingHistoryOutcome::Succeeded,
                detail: None,
            },
        ];

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertRecording { id: recording_id },
                    Op::UpsertRecordingConfig {
                        id: recording_id,
                        key: ConfigField::File.key(),
                        value: stored(r#""takes/example.wav""#),
                    },
                    Op::ReplaceRecordingHistory {
                        id: recording_id,
                        entries: entries.clone(),
                    },
                ],
            )?;
        }

        let loaded = db.load().await?;
        assert_eq!(loaded.recordings[&recording_id].history, entries);
        assert_eq!(loaded.recordings[&recording_id].file, "takes/example.wav");
        Ok(())
    }

    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::shared::Shared;

    /// A database of this test's own, living only in memory.
    fn memory_db() -> String {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        format!("file:db-test-{id}?mode=memory&cache=shared")
    }

    /// Everything a batch would write, resolved as the deadline would resolve
    /// it.
    fn batch(client: &SharedClient) -> Vec<Op> {
        let mut pending = Pending::default();
        pending.drain(client);
        pending.resolve(&client.shared())
    }

    /// A drag is a row.
    #[test]
    fn a_burst_of_writes_to_one_key_is_one_row() {
        let shared = Shared::from_config(
            &Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let client = shared.notify_client();
        let key = ConfigField::Meters.key();

        for n in 0..20 {
            client
                .shared()
                .set_config(key, stored(&format!(r#"{{"version":{n}}}"#)));
        }

        let ops = batch(&client);

        assert_eq!(ops.len(), 1, "twenty writes to one key are one row");
        assert!(matches!(
            &ops[0],
            Op::UpsertConfig { key: k, value } if *k == key && value.to_json().as_deref() == Some(r#"{"version":19}"#)
        ));
    }

    /// The tense is the last word and not a latch: whichever of the two came
    /// last is what the batch says.
    #[test]
    fn the_last_tense_wins_whichever_way_round_it_came() {
        let key = ConfigField::Layout.key();

        let removal_last = {
            let shared = Shared::from_config(
                &Config::new(),
                std::sync::Arc::new(crate::storage::Memory::new()),
            )
            .unwrap();
            let client = shared.notify_client();
            let state = client.shared();

            state.set_session_setting(SessionId::DEFAULT, key, stored(r#"{"version":6}"#));
            state.remove_session_setting(SessionId::DEFAULT, key);
            batch(&client)
        };

        assert_eq!(removal_last.len(), 1);
        assert!(matches!(
            &removal_last[0],
            Op::RemoveSessionSetting { id, key: k } if *id == SessionId::DEFAULT && *k == key
        ));

        let write_last = {
            let shared = Shared::from_config(
                &Config::new(),
                std::sync::Arc::new(crate::storage::Memory::new()),
            )
            .unwrap();
            let client = shared.notify_client();
            let state = client.shared();

            state.set_session_setting(SessionId::DEFAULT, key, stored(r#"{"version":6}"#));
            state.remove_session_setting(SessionId::DEFAULT, key);
            state.set_session_setting(SessionId::DEFAULT, key, stored(r#"{"version":6}"#));
            batch(&client)
        };

        assert_eq!(write_last.len(), 1);
        assert!(matches!(
            &write_last[0],
            Op::UpsertSessionConfig { id, key: k, .. } if *id == SessionId::DEFAULT && *k == key
        ));
    }

    /// Membership is stated rather than toggled, so a strip put under a DCA and
    /// taken back out and put under it again is one row saying where it ended
    /// up.
    #[test]
    fn an_assignment_toggled_twice_is_stated_once() {
        let config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let client = shared.notify_client();

        client.shared().add_dca();
        let dca_id = *client.shared().dcas().lock().keys().next().unwrap();
        let target = DcaTarget::Bus { id: bus_id };

        let _ = batch(&client);

        for assigned in [true, false, true] {
            client.shared().assign_dca(dca_id, target, assigned);
        }

        let ops = batch(&client);

        assert_eq!(ops.len(), 1);
        assert!(matches!(
            &ops[0],
            Op::AssignDcaTarget { dca_id: d, target: t, assigned: true }
                if *d == dca_id && *t == target
        ));
    }

    #[test]
    fn a_new_dca_uses_a_seeded_default_colour() {
        let shared = Shared::from_config(
            &Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let client = shared.notify_client();
        let shared = client.shared();

        shared.add_dca();

        let dcas = shared.dcas();
        let dcas = dcas.lock();
        let dca = dcas.values().next().unwrap();
        assert_ne!(dca.style.color, api::Color::EMPTY);
    }

    /// A DCA ridden and then removed inside one batch leaves nothing behind.
    #[tokio::test]
    async fn an_assignment_whose_dca_went_away_is_not_written() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();

        client.shared().add_dca();
        let dca_id = *client.shared().dcas().lock().keys().next().unwrap();
        client
            .shared()
            .assign_dca(dca_id, DcaTarget::Bus { id: bus_id }, true);
        client.shared().remove_dca(dca_id);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        assert!(
            reloaded.dcas.is_empty(),
            "the DCA is gone, and so is its row"
        );

        Ok(())
    }

    /// A batch a write couldn't land is not thrown away: it is still owed
    /// after the failure, so the very next flush -- with nothing touched
    /// again in between -- writes it through.
    #[tokio::test]
    async fn a_failed_flush_keeps_the_batch_for_the_next_one() -> Result<()> {
        let path = memory_db();
        let db = Db::open(&path)?.without_default_desk();
        let config = db.load().await?;
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();

        let key = ConfigField::Meters.key();
        let value = stored(r#"{"version":1}"#);
        client.shared().set_config(key, value.clone());

        assert!(db.drain(&client));

        // Hold the write lock from a second connection so the pooled write
        // connection's own attempt has to give up, the same way a held lock
        // or a busy database would in the field. Left alone, this is real
        // contention rather than a schema change, so the prepared statements
        // `flush` retries with are never invalidated.
        let blocker = OpenOptions::new().read_write().uri().open(&path)?;
        blocker.execute("BEGIN EXCLUSIVE")?;

        db.flush(&client)
            .await
            .expect_err("a write against a lock nobody released must fail");

        blocker.execute("COMMIT")?;

        db.flush(&client).await?;

        let reloaded = db.load().await?;
        assert_eq!(
            reloaded.config.get(&key),
            Some(&value),
            "what the failed flush owed must still land, having never been \
             re-sent by the client"
        );

        Ok(())
    }

    /// The state a `PersistUpdated` event is built from -- `Shared`'s own
    /// `persist_problem`, the same cell `web.rs` reads to decide whether to
    /// broadcast -- carries the classified problem for as long as a flush
    /// keeps failing, and goes back to `None` the moment one lands. This is
    /// the whole of what a client is told: `web.rs` only turns whatever this
    /// holds into `api::PersistEvent { problem: shared.persist_problem() }`,
    /// so proving this is proving that.
    #[tokio::test]
    async fn shared_state_carries_the_problem_until_a_flush_recovers() -> Result<()> {
        let path = memory_db();
        let db = Db::open(&path)?.without_default_desk();
        let config = db.load().await?;
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();

        assert_eq!(
            client.shared().persist_problem(),
            None,
            "nothing has gone wrong yet"
        );

        client
            .shared()
            .set_config(ConfigField::Meters.key(), stored(r#"{"version":1}"#));
        assert!(db.drain(&client));

        let blocker = OpenOptions::new().read_write().uri().open(&path)?;
        blocker.execute("BEGIN EXCLUSIVE")?;

        let error = db
            .flush(&client)
            .await
            .expect_err("a write against a lock nobody released must fail");
        let problem = classify_persist_error(&error);
        let previous = client.shared().set_persist_problem(Some(problem));

        assert_eq!(previous, None, "the first failure replaces no problem");
        assert_eq!(
            client.shared().persist_problem(),
            Some(problem),
            "a client asking now must be told a save is failing"
        );
        assert_eq!(
            api::PersistEvent {
                problem: client.shared().persist_problem()
            },
            api::PersistEvent {
                problem: Some(problem)
            },
            "which is exactly the event web.rs would broadcast"
        );

        blocker.execute("COMMIT")?;
        db.flush(&client).await?;

        let previous = client.shared().set_persist_problem(None);
        assert_eq!(
            previous,
            Some(problem),
            "recovering replaces the problem that was there"
        );
        assert_eq!(
            client.shared().persist_problem(),
            None,
            "a client asking now must be told saving is fine again"
        );
        assert_eq!(
            api::PersistEvent {
                problem: client.shared().persist_problem()
            },
            api::PersistEvent::default(),
            "which is exactly the event web.rs would broadcast to clear it"
        );

        Ok(())
    }

    /// Bind each variant and check the integer the column holds, then read
    /// every integer from `-2` to `6` back and check it against `read`, which
    /// is what the keyed `*_config` path decodes the same integer to.
    fn assert_stored<T>(written: &[(T, i64)], read: impl Fn(i64) -> T) -> Result<()>
    where
        T: Copy + PartialEq + std::fmt::Debug + sqll::Bind + for<'stmt> sqll::FromColumn<'stmt>,
    {
        let c = sqll::Connection::open_in_memory()?;
        let mut stmt = c.prepare("SELECT ?")?;

        for &(variant, value) in written {
            stmt.reset()?;
            stmt.bind(variant)?;
            assert_eq!(
                stmt.next::<i64>()?,
                Some(value),
                "{variant:?} is stored as {value}"
            );
        }

        for value in -2..=6 {
            stmt.reset()?;
            stmt.bind(value)?;
            assert_eq!(stmt.next::<T>()?, Some(read(value)), "{value} reads back");
        }

        Ok(())
    }

    #[test]
    fn insertion_stored_integers_do_not_move() -> Result<()> {
        use api::Insertion::*;
        let written = [
            (Unknown, 0),
            (PreFader, 1),
            (PreFaderEffects, 2),
            (PostFader, 3),
            (PostFaderEffects, 4),
        ];
        assert!(written.iter().all(|&(v, n)| v.to_stored() == n));
        assert_stored(&written, api::Insertion::from_stored)
    }

    #[test]
    fn fold_stored_integers_do_not_move() -> Result<()> {
        use api::Fold::*;
        let written = [(Refuse, 0), (Natural, 1)];
        assert!(written.iter().all(|&(v, n)| v.to_stored() == n));
        assert_stored(&written, api::Fold::from_stored)
    }

    #[test]
    fn sample_format_stored_integers_do_not_move() -> Result<()> {
        use api::SampleFormat::*;
        let written = [(Float32, 0), (Int16, 1), (Int24, 2), (Int32, 3)];
        assert!(written.iter().all(|&(v, n)| v.to_stored() == n));
        assert_stored(&written, api::SampleFormat::from_stored)
    }

    #[test]
    fn track_capture_stored_integers_do_not_move() -> Result<()> {
        use api::TrackCapture::*;
        let written = [(Both, 0), (Audio, 1), (Notes, 2)];
        assert!(written.iter().all(|&(v, n)| v.to_stored() == n));
        assert_stored(&written, api::TrackCapture::from_stored)
    }

    #[test]
    fn kind_stored_integers_do_not_move() -> Result<()> {
        let written = [
            (Kind::Unknown, 0),
            (Kind::Mono, 1),
            (Kind::Stereo, 2),
            (Kind::None, 3),
        ];
        assert!(written.iter().all(|&(v, n)| v.to_stored() == n));
        assert_stored(&written, Kind::from_stored)
    }

    #[test]
    fn signal_stored_integers_do_not_move() -> Result<()> {
        use api::Signal::*;
        let written = [(Audio, 0), (Midi, 1)];
        assert!(written.iter().all(|&(v, n)| v.to_stored() == n));
        assert_stored(&written, api::Signal::from_stored)
    }

    #[test]
    fn direction_stored_integers_do_not_move() -> Result<()> {
        use api::Direction::*;
        assert_stored(&[(Input, 1), (Output, 2)], |value| match value {
            2 => Output,
            _ => Input,
        })
    }

    /// What a person can be told about a failed write is read off the real
    /// [`sqll::Error`] in its chain, not guessed from the outermost message.
    #[test]
    fn a_persist_error_is_classified_from_its_sqll_cause() {
        let busy = anyhow::Error::new(sqll::Error::new(sqll::Code::BUSY, "database is locked"))
            .context("Applying UpsertConfig");
        assert_eq!(classify_persist_error(&busy), api::PersistProblem::Locked);

        let locked = anyhow::Error::new(sqll::Error::new(sqll::Code::LOCKED, "table is locked"))
            .context("Applying UpsertConfig");
        assert_eq!(classify_persist_error(&locked), api::PersistProblem::Locked);

        let full = anyhow::Error::new(sqll::Error::new(
            sqll::Code::FULL,
            "database or disk is full",
        ))
        .context("Applying UpsertConfig");
        assert_eq!(classify_persist_error(&full), api::PersistProblem::Full);

        let other =
            anyhow::Error::new(sqll::Error::new(sqll::Code::ERROR, "no such table: config"))
                .context("Applying UpsertConfig");
        assert_eq!(classify_persist_error(&other), api::PersistProblem::Other);

        let unrelated = anyhow::anyhow!("the pool refused a connection");
        assert_eq!(
            classify_persist_error(&unrelated),
            api::PersistProblem::Other
        );
    }

    /// **A recording removed straight from the library while a take still
    /// plays it persists, reloads, and un-persists the same way** --
    /// `set_recording_removed` never deletes the row `snippets.recording_id`
    /// depends on and never clears `file`, so the take's own row keeps
    /// finding a recording to reference on every write and every reload,
    /// right up until it is genuinely deleted or restored (`web.rs`'s
    /// `remove_recording` and `restore_retired_take`, apart from the file
    /// work either side of them).
    #[tokio::test]
    async fn a_recording_removed_while_still_named_survives_a_reload() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        // Loaded once before anything is written, exactly as a real desk's
        // startup would -- an empty database is otherwise reinitialized with
        // a fresh default configuration on its *first* load, which would
        // overwrite everything this test is about to flush to it.
        let config = db.load().await?;
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 1,
            signal: Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };

        let recording_id = RecordingId::random();
        let snippet_id = state
            .import_recording(recording_id, track_id, 0, &imported, 0)
            .expect("a take on the lane");

        // Removed from the library before either the import above or this
        // removal has ever reached the database, in the same unflushed
        // batch -- the take's own row is not spared for having been written
        // first.
        state.set_recording_removed(recording_id, true);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        assert!(
            reloaded.tracks[&track_id]
                .snippets
                .contains_key(&snippet_id),
            "the take did not survive the same batch that removed its recording"
        );
        assert!(
            !reloaded.recordings[&recording_id].file.is_empty(),
            "the recording's own file name is not kept once it is removed \
             from the library, which is what would make a restore able to \
             find it again"
        );

        // Restored: the same take resolves the same recording again.
        state.set_recording_removed(recording_id, false);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        assert!(
            reloaded.tracks[&track_id]
                .snippets
                .contains_key(&snippet_id)
        );

        Ok(())
    }

    /// Resolving late means reading live state, so something that went away
    /// after it was touched is not written back before the removal that follows
    /// it.
    #[test]
    fn something_that_went_away_is_not_written_back() {
        let shared = Shared::from_config(
            &Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let client = shared.notify_client();

        client
            .shared()
            .add_port(Direction::Input, Kind::Mono, false);
        let port_id = *client.shared().ports().lock().keys().next().unwrap();
        client.shared().set_port_config(
            port_id,
            ConfigField::Name.key(),
            Value::from("moved".to_owned()),
        );
        client.shared().remove_port(port_id);

        let ops = batch(&client);

        assert!(
            !ops.iter().any(|op| matches!(op, Op::UpsertPort { .. })),
            "a port removed in the same batch is never inserted"
        );
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::RemovePort(id) if *id == port_id)),
            "the removal is what is left"
        );
    }

    /// A knob-rate change states the mix whole, and the mix is not the plugins.
    #[test]
    fn a_fader_move_does_not_restate_every_plugin() {
        let mut config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let host = ChainHost::Bus { id: bus_id };

        config.plugins.insert(
            host,
            vec![Plugin {
                id: PluginId::random(),
                kind: PluginKind::Reverb,
                name: String::new(),
                insertion: Insertion::PreFader,
                order: 0,
                enabled: true,
                width: api::PluginWidth::FOLLOW,
                settings: BTreeMap::from([(ConfigField::Mix.key(), Value::f64(0.3))]),
                keys: Vec::new(),
                ports: ChainPorts::DEFAULT,
                taps: Vec::new(),
            }],
        );

        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let client = shared.notify_client();

        client.shared().set_bus_balance(bus_id, 0.25);

        let ops = batch(&client);

        assert!(
            ops.iter().any(|op| matches!(
                op,
                Op::UpsertBusConfig { id, key, .. }
                    if *id == bus_id && *key == ConfigField::Balance.key()
            )),
            "the knob that moved is restated"
        );
        assert!(
            !ops.iter().any(|op| matches!(
                op,
                Op::UpsertBusConfig { key, .. } if *key == ConfigField::Name.key()
            )),
            "a fader is not a reason to rewrite what a strip is called"
        );
        assert!(
            !ops.iter()
                .any(|op| matches!(op, Op::UpsertPluginSetting { .. })),
            "a fader is not a reason to rewrite every parameter in the mixer"
        );
    }

    /// A plugin slider is coalesced by key like anything else, which is what the
    /// knob-rate flag was wrongly credited with doing.
    #[test]
    fn a_plugin_slider_drag_is_one_row_per_parameter() {
        let mut config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let host = ChainHost::Bus { id: bus_id };
        let plugin_id = PluginId::random();

        config.plugins.insert(
            host,
            vec![Plugin {
                id: plugin_id,
                kind: PluginKind::Reverb,
                name: String::new(),
                insertion: Insertion::PreFader,
                order: 0,
                enabled: true,
                width: api::PluginWidth::FOLLOW,
                settings: BTreeMap::new(),
                keys: Vec::new(),
                ports: ChainPorts::DEFAULT,
                taps: Vec::new(),
            }],
        );

        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let client = shared.notify_client();

        for n in 1..=20 {
            client
                .shared()
                .set_plugin_setting(host, plugin_id, "mix", &Value::f64(f64::from(n)));
        }

        let ops = batch(&client);

        assert_eq!(ops.len(), 1, "twenty moves of one parameter are one row");
        assert!(matches!(
            &ops[0],
            Op::UpsertPluginSetting { host: h, id, key, .. }
                if *h == host && *id == plugin_id && key == "mix"
        ));
    }

    /// Nothing owed writes nothing, so a deadline that fired over an empty batch
    /// does not take the write connection to say so.
    #[tokio::test]
    async fn a_flush_with_nothing_pending_writes_nothing() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();

        assert!(!db.drain(&client), "a quiet client owes nothing");
        db.flush(&client).await?;
        assert!(db.pending.lock().is_empty());

        Ok(())
    }

    /// The ordering property, and the reason [`Key`]'s variant order is a
    /// correctness invariant: a port and the bus input naming it are written in
    /// one batch, having never been written before, so the row has to go down
    /// before the row referencing it.
    #[tokio::test]
    async fn a_port_created_and_routed_in_one_batch_writes() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();

        client
            .shared()
            .add_port(Direction::Input, Kind::Mono, false);
        let port_id = *client.shared().ports().lock().keys().next().unwrap();
        client
            .shared()
            .update_bus_input(bus_id, port_id, |bi| bi.enabled = true);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;

        assert!(
            reloaded.ports.iter().any(|p| p.id == port_id),
            "the port was written"
        );
        assert!(
            reloaded.buses[&bus_id].inputs.contains_key(&port_id),
            "and so was the row naming it"
        );

        Ok(())
    }

    /// **Where a lane taps and where it feeds are two answers, and both are
    /// written down.**
    #[tokio::test]
    async fn a_lane_stores_its_tap_and_its_feed_apart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        state.add_port(Direction::Input, Kind::Mono, false);
        let port_id = *state.ports().lock().keys().next().unwrap();

        let tap = api::TrackTarget::Port { id: port_id };
        let track_id = state.add_track(Some(tap), Insertion::PreFader).unwrap();

        state.set_track_feed(
            track_id,
            Some(api::TrackFeed {
                target: api::TrackTarget::Bus { id: bus_id },
                insertion: Insertion::PostFaderEffects,
            }),
        );

        state.set_track_fold(track_id, api::Fold::Natural);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let track = &db.load().await?.tracks[&track_id];

        assert_eq!(track.target, Some(tap), "the tap is where it was");
        assert_eq!(track.insertion, Insertion::PreFader);
        assert_eq!(
            track.feed,
            Some(api::TrackFeed {
                target: api::TrackTarget::Bus { id: bus_id },
                insertion: Insertion::PostFaderEffects,
            }),
        );
        assert_eq!(track.fold, api::Fold::Natural);

        state.set_track_feed(track_id, None);
        assert!(db.drain(&client));
        db.flush(&client).await?;

        let track = &db.load().await?.tracks[&track_id];

        assert_eq!(track.target, Some(tap), "the tap is still where it was");
        assert_eq!(
            track.feed, None,
            "and the feed is gone rather than port zero"
        );

        Ok(())
    }

    /// **A lane that never said what it captures comes back capturing both**,
    /// which on a port is the one kind the port carries and so is what every
    /// lane stored before the setting existed already did.
    #[tokio::test]
    async fn a_lane_with_nothing_stored_captures_both() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        let tap = api::TrackTarget::Bus { id: bus_id };
        let left = state.add_track(Some(tap), Insertion::PreFader).unwrap();
        let right = state.add_track(Some(tap), Insertion::PreFader).unwrap();

        state.set_track_capture(right, api::TrackCapture::Notes);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let loaded = db.load().await?;

        assert_eq!(
            loaded.tracks[&left].capture,
            api::TrackCapture::Both,
            "an unwritten choice is both"
        );
        assert_eq!(
            loaded.tracks[&right].capture,
            api::TrackCapture::Notes,
            "and one that was written is what was written"
        );

        Ok(())
    }

    #[tokio::test]
    async fn retired_solo_settings_are_dropped_at_load_but_listening_settings_survive() -> Result<()>
    {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;
        let expected = api::SoloConfig {
            insertion: Insertion::PreFader,
            exclusive: true,
            level_db: -6.0,
            sum: true,
            duck_db: -6.0,
        };
        for (payload, retained) in [
            (
                stored(r#"{"version":1,"mode":"in-place","dim-db":-20}"#),
                false,
            ),
            (expected.encode().expect("listening configuration"), true),
        ] {
            {
                let mut w = db.pool.clone().exclusive_all().await?;
                apply_ops(
                    &mut w,
                    vec![Op::UpsertConfig {
                        key: api::SoloConfig::KEY,
                        value: payload,
                    }],
                )?;
            }
            let config = db.load().await?;
            assert_eq!(config.config.contains_key(&api::SoloConfig::KEY), retained);
            let shared =
                Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
            assert_eq!(
                shared.shared().solo_config(),
                if retained {
                    expected
                } else {
                    api::SoloConfig::default()
                }
            );
        }
        Ok(())
    }

    /// `sum` and `duck-db` were added without moving `SoloConfig`'s version, so
    /// a payload stored before they existed has to keep loading its other
    /// settings rather than being dropped like the version-1 payload above --
    /// dropping it here would silently wipe an existing insertion, exclusive
    /// and level back to their defaults for no reason tied to this card.
    #[tokio::test]
    async fn a_solo_payload_from_before_summing_and_ducking_keeps_loading() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;
        let payload = stored(r#"{"version":2,"insertion":"pre","exclusive":true,"level-db":-6.0}"#);

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![Op::UpsertConfig {
                    key: api::SoloConfig::KEY,
                    value: payload,
                }],
            )?;
        }

        let config = db.load().await?;
        assert!(config.config.contains_key(&api::SoloConfig::KEY));
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        assert_eq!(
            shared.shared().solo_config(),
            api::SoloConfig {
                insertion: Insertion::PreFader,
                exclusive: true,
                level_db: -6.0,
                sum: false,
                duck_db: 0.0,
            }
        );
        Ok(())
    }

    #[tokio::test]
    async fn retiring_a_channel_removes_only_its_stored_midi_watch() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let shared = Shared::from_config(
            &db.load().await?,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = shared.notify_client();
        let state = client.shared();
        let port = state.add_port(Direction::Input, Kind::None, true);
        let kept = state.add_port(Direction::Input, Kind::None, true);
        let bus = *state.buses().lock().keys().next().unwrap();
        let port_watch = api::MidiWatch::key(api::MidiWatchTarget::Port { id: port });
        let bus_watch = api::MidiWatch::key(api::MidiWatchTarget::Bus { id: bus });
        let kept_watch = api::MidiWatch::key(api::MidiWatchTarget::Port { id: kept });

        for key in [port_watch, bus_watch, kept_watch] {
            state.set_config(key, api::MidiWatch.encode().unwrap());
        }
        assert!(db.drain(&client));
        db.flush(&client).await?;
        let loaded = db.load().await?;
        for key in [port_watch, bus_watch, kept_watch] {
            assert!(loaded.config.contains_key(&key));
        }

        let observer = shared.notify_client();
        let retiring = observer.shared();
        retiring.remove_port(port);
        retiring.remove_bus(bus);
        let removed = std::iter::from_fn(|| observer.next())
            .filter_map(|(origin, event)| match event {
                ClientEvent::ConfigRemoved(key) => Some((origin, key)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(removed.len(), 2);
        for key in [port_watch, bus_watch] {
            assert!(
                removed.iter().any(
                    |&(origin, removed)| origin == musli_web::api::ChannelId::NONE
                        && removed == key
                ),
                "the requesting browser must see the derived watch removal"
            );
        }

        assert!(db.drain(&client));
        db.flush(&client).await?;
        let loaded = db.load().await?;
        assert!(!loaded.config.contains_key(&port_watch));
        assert!(!loaded.config.contains_key(&bus_watch));
        assert!(loaded.config.contains_key(&kept_watch));
        assert_eq!(
            Shared::from_config(&loaded, std::sync::Arc::new(crate::storage::Memory::new()))?
                .shared()
                .watched(),
            [api::MidiWatchTarget::Port { id: kept }]
        );
        Ok(())
    }

    /// **Going back to the desk's latency compensation takes the override off
    /// disk**, rather than leaving a stored answer that reads as one.
    #[tokio::test]
    async fn following_the_desk_again_deletes_a_latency_override() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;
        let id = PortId::new(10);
        let key = ConfigField::ReportLatency.key();
        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertPort {
                        id,
                        direction: Direction::Output,
                    },
                    port_config(10, ConfigField::Kind, Value::i64(Kind::Stereo.to_stored())),
                    port_config(10, ConfigField::ReportLatency, Value::from(false)),
                ],
            )?;
        }

        let shared = Shared::from_config(
            &db.load().await?,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = shared.notify_client();
        let state = client.shared();
        assert_eq!(state.ports().lock()[&id].report_latency, Some(false));

        state.set_port_report_latency(id, None);
        assert_eq!(state.ports().lock()[&id].report_latency, None);
        assert!(db.drain(&client), "the override was not written back");
        db.flush(&client).await?;

        let mut r = db.pool.clone().shared().await?;
        let mut rows = r.select_port_config.query()?;
        while let Some((port, field, _)) = rows.next().transpose()? {
            assert!(port != id || field != key, "the override survived");
        }

        Ok(())
    }

    /// **Clearing a name takes its row off disk** rather than storing an
    /// empty string, so the stored settings list it as unset, with nothing to
    /// delete or reset.
    #[tokio::test]
    async fn an_empty_name_is_not_stored() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;
        let id = PortId::new(10);
        let key = ConfigField::Name.key();
        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertPort {
                        id,
                        direction: Direction::Input,
                    },
                    port_config(10, ConfigField::Name, Value::from("Kick".to_owned())),
                ],
            )?;
        }

        let shared = Shared::from_config(
            &db.load().await?,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = shared.notify_client();
        let state = client.shared();
        assert_eq!(state.ports().lock()[&id].name, "Kick");

        state.set_port_config(id, key, Value::from(String::new()));
        assert!(db.drain(&client), "the cleared name was not written back");
        db.flush(&client).await?;

        let mut r = db.pool.clone().shared().await?;
        let mut rows = r.select_port_config.query()?;
        while let Some((port, field, _)) = rows.next().transpose()? {
            assert!(port != id || field != key, "an empty name was stored");
        }

        let listed = crate::raw::entries(&state, None, api::RawTarget::Port { id })
            .expect("the port is listed");
        assert!(
            listed.iter().all(|entry| entry.key != key),
            "an empty name is listed as stored"
        );

        Ok(())
    }

    #[tokio::test]
    async fn removing_a_retired_port_setting_deletes_even_a_false_row() -> Result<()> {
        for enabled in [false, true] {
            let db = Db::open(memory_db())?.without_default_desk();
            db.load().await?;
            let id = PortId::new(10);
            let key = ConfigField::Virtual.key();
            {
                let mut w = db.pool.clone().exclusive_all().await?;
                apply_ops(
                    &mut w,
                    vec![
                        test_port(10),
                        Op::UpsertPortConfig {
                            id,
                            key,
                            value: Value::from(enabled),
                        },
                    ],
                )?;
            }

            let shared = Shared::from_config(
                &db.load().await?,
                std::sync::Arc::new(crate::storage::Memory::new()),
            )?;
            let client = shared.notify_client();
            let observer = shared.notify_client();
            let state = client.shared();
            assert_eq!(state.ports().lock()[&id].virtual_instrument, enabled);
            state.remove_port_config(id, key);
            assert!(!state.ports().lock()[&id].virtual_instrument);
            assert!(std::iter::from_fn(|| observer.next()).any(|(_, event)|
                matches!(event, ClientEvent::PortConfigRemoved(port, removed) if port == id && removed == key)));
            assert!(db.drain(&client), "false is a stored value too");
            db.flush(&client).await?;

            let mut r = db.pool.clone().shared().await?;
            let mut rows = r.select_port_config.query()?;
            while let Some((port, field, _)) = rows.next().transpose()? {
                assert!(
                    port != id || field != key,
                    "the retired row survived deletion"
                );
            }
        }
        Ok(())
    }

    /// The keys a raw view lists for `target`, as JSON so they compare by
    /// meaning.
    fn raw_rows(state: &SharedState<'_>, target: api::RawTarget) -> Vec<(ConfigKey, String)> {
        crate::raw::entries(state, None, target)
            .unwrap_or_default()
            .into_iter()
            .map(|entry| {
                (
                    entry.key,
                    api::ValueExt::to_json(&entry.value).unwrap_or_default(),
                )
            })
            .collect()
    }

    /// What one raw row holds, if it is listed.
    fn raw_row(
        state: &SharedState<'_>,
        target: api::RawTarget,
        field: ConfigField,
    ) -> Option<String> {
        raw_rows(state, target)
            .into_iter()
            .find(|(key, _)| *key == field.key())
            .map(|(_, value)| value)
    }

    #[tokio::test]
    async fn deleting_an_optional_raw_row_forgets_it_across_a_reload() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let shared = Shared::from_config(
            &db.load().await?,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = shared.notify_client();
        let state = client.shared();
        let port = state.add_port(Direction::Input, Kind::Stereo, false);
        state.set_port_config(
            port,
            ConfigField::StripLayout.key(),
            api::value_from_json("{\"note\":1}").unwrap(),
        );
        state.add_bus(Kind::Stereo, false);
        let bus = *state.buses().lock().keys().next().unwrap();
        state.add_dca();
        let dca = *state.dcas().lock().keys().next().unwrap();
        let track = state.add_track(None, api::Insertion::Unknown).unwrap();
        state.set_track_config(
            track,
            ConfigField::Color.key(),
            Value::from(api::Style::seeded(3).color.to_string()),
        );

        let rows = [
            (api::RawTarget::Port { id: port }, ConfigField::Color),
            (api::RawTarget::Port { id: port }, ConfigField::StripLayout),
            (api::RawTarget::Bus { id: bus }, ConfigField::TextColor),
            (api::RawTarget::Dca { id: dca }, ConfigField::Color),
            (api::RawTarget::Track { id: track }, ConfigField::Color),
        ];

        assert!(db.drain(&client));
        db.flush(&client).await?;

        for (target, field) in rows {
            assert!(
                raw_row(&state, target, field).is_some(),
                "{target:?} has no {field:?} to delete"
            );
            assert_eq!(target.removal(&field.key()), Some(api::RawRemoval::Remove));
            assert!(crate::raw::remove(&state, target, field.key()));
            assert_eq!(raw_row(&state, target, field), None, "{target:?} {field:?}");
        }

        assert_eq!(state.ports().lock()[&port].style.color, api::Color::EMPTY);
        assert!(db.drain(&client), "the deletes were not owed to disk");
        db.flush(&client).await?;

        let reloaded = Shared::from_config(
            &db.load().await?,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = reloaded.notify_client();
        let state = client.shared();

        for (target, field) in rows {
            assert_eq!(
                raw_row(&state, target, field),
                None,
                "{target:?} {field:?} came back after a reload"
            );
        }

        assert_eq!(state.ports().lock()[&port].style.color, api::Color::EMPTY);
        Ok(())
    }

    #[tokio::test]
    async fn deleting_an_always_valued_raw_row_resets_it_across_a_reload() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let shared = Shared::from_config(
            &db.load().await?,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = shared.notify_client();
        let observer = shared.notify_client();
        let state = client.shared();
        let port = state.add_port(Direction::Input, Kind::Stereo, false);
        state.add_bus(Kind::Stereo, false);
        let bus = *state.buses().lock().keys().next().unwrap();
        let track = state.add_track(None, api::Insertion::Unknown).unwrap();

        let control = api::ControlTarget::Port { id: port };
        state.update_state(control, |s| {
            s.gain = 0.25;
            s.mute = true;
        });
        state.set_port_trim(port, 0.5);
        state.set_bus_balance(bus, 0.5);
        state.set_track_arm(track, true);
        while observer.next().is_some() {}
        observer.take_state_dirty();

        let port_target = api::RawTarget::Port { id: port };
        let bus_target = api::RawTarget::Bus { id: bus };
        let track_target = api::RawTarget::Track { id: track };

        for (target, field) in [
            (port_target, ConfigField::Gain),
            (port_target, ConfigField::Trim),
            (bus_target, ConfigField::Balance),
            (track_target, ConfigField::Armed),
        ] {
            assert_eq!(target.removal(&field.key()), Some(api::RawRemoval::Reset));
            assert!(crate::raw::remove(&state, target, field.key()));
        }

        {
            let ports = state.ports().lock();
            assert_eq!(ports[&port].state.gain, 1.0);
            assert!(ports[&port].state.mute, "only the deleted value goes back");
            assert_eq!(ports[&port].trim, 1.0);
        }
        assert_eq!(state.buses().lock()[&bus].balance, 0.0);
        assert!(!state.tracks().lock()[&track].state.armed);
        assert!(
            observer.take_state_dirty().is_some(),
            "nobody else heard the knobs go back"
        );
        assert!(
            std::iter::from_fn(|| observer.next()).any(|(_, event)| matches!(
                event,
                ClientEvent::TrackUpdated(id) if id == track
            )),
            "nobody else heard the lane disarm"
        );

        db.drain(&client);
        db.flush(&client).await?;

        let reloaded = Shared::from_config(
            &db.load().await?,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = reloaded.notify_client();
        let state = client.shared();

        assert_eq!(
            raw_row(&state, port_target, ConfigField::Gain).as_deref(),
            Some("1.0")
        );
        assert_eq!(
            raw_row(&state, port_target, ConfigField::Mute).as_deref(),
            Some("true")
        );
        assert_eq!(
            raw_row(&state, port_target, ConfigField::Trim).as_deref(),
            Some("1.0")
        );
        assert_eq!(
            raw_row(&state, bus_target, ConfigField::Balance).as_deref(),
            Some("0.0")
        );
        assert_eq!(
            raw_row(&state, track_target, ConfigField::Armed).as_deref(),
            Some("false")
        );
        Ok(())
    }

    #[tokio::test]
    async fn deleting_a_raw_row_that_says_what_a_thing_is_is_refused() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let shared = Shared::from_config(
            &db.load().await?,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = shared.notify_client();
        let state = client.shared();
        let port = state.add_port(Direction::Input, Kind::Stereo, false);
        state.add_bus(Kind::Stereo, false);
        let bus = *state.buses().lock().keys().next().unwrap();
        state.add_dca();
        let dca = *state.dcas().lock().keys().next().unwrap();
        let track = state.add_track(None, api::Insertion::Unknown).unwrap();
        let host = ChainHost::Port { id: port };
        state.add_plugin(host, PluginKind::Eq, api::Insertion::PreFader, 0);
        let plugin = state.plugins().lock()[&host][0].id;

        let port_target = api::RawTarget::Port { id: port };
        let refused = [
            (port_target, ConfigField::Kind),
            (port_target, ConfigField::Ord),
            (port_target, ConfigField::Channel),
            (port_target, ConfigField::Device),
            (port_target, ConfigField::Controller),
            (api::RawTarget::Bus { id: bus }, ConfigField::Kind),
            (api::RawTarget::Bus { id: bus }, ConfigField::Ord),
            (api::RawTarget::Dca { id: dca }, ConfigField::Ord),
            (api::RawTarget::Track { id: track }, ConfigField::Ord),
            (
                api::RawTarget::Track { id: track },
                ConfigField::AudioLayout,
            ),
            (
                api::RawTarget::Plugin { host, id: plugin },
                ConfigField::Insertion,
            ),
            (
                api::RawTarget::Plugin { host, id: plugin },
                ConfigField::PluginWidth,
            ),
        ];

        for (target, field) in refused {
            let before = raw_rows(&state, target);
            assert_eq!(target.removal(&field.key()), None, "{target:?} {field:?}");
            assert!(
                !crate::raw::remove(&state, target, field.key()),
                "{target:?} {field:?} was deleted"
            );
            assert_eq!(raw_rows(&state, target), before, "{target:?} {field:?}");
        }

        let output = state.add_port(Direction::Output, Kind::Stereo, false);
        let output_target = api::RawTarget::Port { id: output };
        state.set_port_output_gain(output, 0.5);
        state.set_port_trim(port, 0.5);

        let other_side = [
            (port_target, Direction::Input, ConfigField::OutputGain),
            (port_target, Direction::Input, ConfigField::OutputDelay),
            (port_target, Direction::Input, ConfigField::AutoOutputDelay),
            (port_target, Direction::Input, ConfigField::ReportLatency),
            (port_target, Direction::Input, ConfigField::Monitor),
            (output_target, Direction::Output, ConfigField::Trim),
            (output_target, Direction::Output, ConfigField::Polarity),
        ];

        for (target, direction, field) in other_side {
            let before = raw_rows(&state, target);
            assert_eq!(
                target.port_removal(&field.key(), direction),
                None,
                "{direction:?} {field:?}"
            );
            assert!(
                !crate::raw::remove(&state, target, field.key()),
                "{direction:?} {field:?} offered a delete that changes nothing"
            );
            assert_eq!(raw_rows(&state, target), before, "{direction:?} {field:?}");
        }

        for (target, id, field) in [
            (output_target, output, ConfigField::OutputGain),
            (port_target, port, ConfigField::Trim),
        ] {
            assert!(crate::raw::remove(&state, target, field.key()), "{field:?}");
            let ports = state.ports().lock();
            let value = match field {
                ConfigField::OutputGain => ports[&id].output_gain,
                _ => ports[&id].trim,
            };
            assert_ne!(value, 0.5, "{field:?} on its own side did not reset");
        }

        Ok(())
    }

    #[tokio::test]
    async fn deleting_a_plugin_parameter_puts_back_its_descriptor_default() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let shared = Shared::from_config(
            &db.load().await?,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = shared.notify_client();
        let state = client.shared();
        let port = state.add_port(Direction::Input, Kind::Stereo, false);
        let host = ChainHost::Port { id: port };
        state.add_plugin(host, PluginKind::Eq, api::Insertion::PreFader, 0);
        let plugin = state.plugins().lock()[&host][0].id;

        let param = &dsp::descriptor(PluginKind::Eq).params[0];
        let default = api::ValueExt::to_json(&param.encoded_default());
        let moved = [-1.0e6f32, 1.0e6]
            .into_iter()
            .map(|v| param.encode(v))
            .find(|v| api::ValueExt::to_json(v) != default)
            .expect("a parameter with somewhere to move to");
        state.set_plugin_setting(host, plugin, param.key, &moved);

        let key = param.key.parse::<ConfigKey>()?;
        let stored = |state: &SharedState<'_>| {
            state.plugins().lock()[&host][0]
                .setting(&key)
                .and_then(api::ValueExt::to_json)
        };
        assert_ne!(stored(&state), default);

        let target = api::RawTarget::Plugin { host, id: plugin };
        assert_eq!(target.removal(&key), Some(api::RawRemoval::Reset));
        assert!(crate::raw::remove(&state, target, key));
        assert_eq!(stored(&state), default);

        db.drain(&client);
        db.flush(&client).await?;

        let reloaded = Shared::from_config(
            &db.load().await?,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = reloaded.notify_client();
        assert_eq!(stored(&client.shared()), default);
        Ok(())
    }

    #[tokio::test]
    async fn carries_updates_reach_observers_without_owing_database_writes() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let shared = Shared::from_config(
            &db.load().await?,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let client = shared.notify_client();
        let state = client.shared();
        let port = state.add_port(Direction::Input, Kind::Stereo, true);
        let bus = *state.buses().lock().keys().next().unwrap();
        state
            .add_track(
                Some(api::TrackTarget::Bus { id: bus }),
                api::Insertion::PostFader,
            )
            .expect("lane on the existing bus");
        assert!(db.drain(&client));
        db.flush(&client).await?;
        let observer = shared.notify_client();

        for carries in [
            api::Carries {
                audio: false,
                events: false,
            },
            api::Carries {
                audio: false,
                events: true,
            },
            api::Carries {
                audio: true,
                events: true,
            },
        ] {
            state.set_port_carries(&[(port, carries)]);
            state.set_bus_carries(&[(bus, carries)]);
            let mut port_told = false;
            let mut bus_told = false;
            while let Some((_, event)) = observer.next() {
                match event {
                    ClientEvent::PortCarriesChanged(id) => {
                        assert_eq!(id, port);
                        port_told = true;
                    }
                    ClientEvent::BusCarriesChanged(id) => {
                        assert_eq!(id, bus);
                        bus_told = true;
                    }
                    other => panic!("a transient finding emitted {other:?}"),
                }
            }
            assert!(
                port_told && bus_told,
                "both websocket snapshots must be refreshed"
            );
            assert_eq!(state.ports().lock()[&port].carries, carries);
            assert_eq!(state.buses().lock()[&bus].carries, carries);
            assert!(
                !db.drain(&client),
                "a transient finding armed the database flush"
            );
            db.flush(&client).await?;
            assert!(db.pending.lock().is_empty());
        }

        state.set_port_kind(port, Kind::Mono);
        assert!(
            db.drain(&client),
            "a real configuration edit must still persist"
        );
        db.flush(&client).await?;
        let loaded = db.load().await?;
        assert_eq!(
            loaded.ports.iter().find(|p| p.id == port).unwrap().kind,
            Kind::Mono
        );
        Ok(())
    }

    /// Audio layout and MIDI support are independent persisted choices.
    #[tokio::test]
    async fn a_port_keeps_what_it_carries_across_a_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        let audio_id = state.add_port(Direction::Input, Kind::Mono, false);
        let midi_id = state.add_port(Direction::Input, Kind::None, true);
        let both_id = state.add_port(Direction::Input, Kind::Stereo, true);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let loaded = db.load().await?;
        let port = |id| loaded.ports.iter().find(|p| p.id == id).unwrap();

        assert!(!port(audio_id).midi_enabled);
        assert_eq!(port(audio_id).kind, Kind::Mono);
        assert!(port(midi_id).midi_enabled);
        assert_eq!(port(midi_id).kind, Kind::None);
        assert!(port(both_id).midi_enabled);
        assert_eq!(port(both_id).kind, Kind::Stereo);

        state.set_port_config(both_id, ConfigField::MidiEnabled.key(), Value::from(false));
        state.set_port_kind(midi_id, Kind::Stereo);
        state.add_graph_link(midi_id, 2, crate::shared::virtual_instrument::rule());
        state.set_port_kind(midi_id, Kind::None);
        assert!(db.drain(&client));
        db.flush(&client).await?;
        let loaded = db.load().await?;
        assert!(
            !loaded
                .ports
                .iter()
                .find(|p| p.id == both_id)
                .unwrap()
                .midi_enabled
        );
        let link = loaded
            .graph_links
            .iter()
            .find(|link| link.port == midi_id)
            .unwrap();
        assert_eq!(
            link.target.channel(),
            Some(0),
            "the moved MIDI endpoint survives a restart"
        );

        Ok(())
    }

    /// **The history survives a restart, cursor and all.**
    #[tokio::test]
    async fn the_edit_history_and_its_cursor_survive_a_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.name_recording(recording_id, "take.wav".to_string());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        state.move_snippet(snippet_id, 1_000, None);
        state.move_snippet(snippet_id, 2_000, None);
        assert!(state.undo().await);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let restarted = Shared::from_config(
            &reloaded,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        let state = restarted.shared();

        let blob = db
            .load_cache(api::ConfigField::History)
            .await?
            .expect("a stored history");

        state.restore_history_blob(&blob)?;

        let at = || {
            state
                .tracks()
                .lock()
                .values()
                .find_map(|t| t.snippets.get(&snippet_id).map(|s| s.at))
        };

        assert_eq!(at(), Some(1_000), "where the cursor had left it");

        assert!(state.redo().await, "the step ahead came back too");
        assert_eq!(at(), Some(2_000));

        assert!(state.undo().await);
        assert!(state.undo().await);
        assert_eq!(at(), Some(0), "and all the way back");

        Ok(())
    }

    /// **A detached lane survives a restart, still detached and still holding
    /// its takes.**
    #[tokio::test]
    async fn a_detached_lane_and_its_takes_survive_a_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.name_recording(recording_id, "take.wav".to_string());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        state.set_track_tap(track_id, None, Insertion::PostFader, api::ChannelMap::AUTO);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let track = &reloaded.tracks[&track_id];

        assert_eq!(track.target, None, "still with nothing to tap");
        assert!(track.snippets.contains_key(&snippet_id), "and its take");

        Ok(())
    }

    /// **A take survives a restart, files and all.**
    #[tokio::test]
    async fn a_take_survives_a_restart() -> Result<()> {
        /// Somewhere to write that is not a filesystem; see `tracks::store`'s
        /// own rig for why these tests do not make a directory.
        const DIRECTORY: &str = "/takes";

        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        let stem = crate::tracks::file::stem(0, recording_id);
        let name = crate::tracks::file::wav_name(&stem);
        state.name_recording(recording_id, name.clone());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let files = state.track_files();
        drop(crate::tracks::file::create(
            files.storage(),
            &crate::tracks::file::wav_path(files.directory(), &stem),
            48_000,
            2,
        )?);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;

        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let state = restarted.shared();
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        assert!(
            state.recordings().lock().contains_key(&recording_id),
            "the recording came back with its file, or the load dropped it"
        );

        let left = crate::tracks::tree::files(
            state.track_files().storage(),
            std::path::Path::new(DIRECTORY),
        );

        assert_eq!(left.len(), 1, "the take's audio is still there: {left:?}");

        assert!(
            state
                .tracks()
                .lock()
                .get(&track_id)
                .is_some_and(|t| t.snippets.contains_key(&snippet_id)),
            "and the take that names it"
        );

        Ok(())
    }

    #[tokio::test]
    async fn saved_project_reopens_tracks_in_saved_order_after_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();
        let expected = [
            (30, "First", api::TrackAudioLayout::Mono),
            (10, "Second", api::TrackAudioLayout::None),
            (20, "Third", api::TrackAudioLayout::Stereo),
        ];
        for (order, &(id, name, layout)) in expected.iter().enumerate() {
            let id = api::TrackId::new(id);
            let mut track = crate::shared::Track::new(
                id,
                order as u32,
                name.to_owned(),
                None,
                Insertion::PostFader,
            );
            track.audio_layout = layout;
            state.tracks().lock().insert(id, track);
        }
        let project = state.save_project("Ordered lanes", 123).unwrap();
        assert!(db.drain(&client));
        db.flush(&client).await?;
        let loaded = db.load().await?;
        for (order, &(id, _, layout)) in expected.iter().enumerate() {
            let saved = &loaded.projects[&project].tracks[&api::TrackId::new(id)];
            assert_eq!(saved.order, order as u32);
            assert_eq!(saved.audio_layout, layout);
        }
        let restarted = Shared::from_config(&loaded, storage)?;
        let state = restarted.shared();
        state.open_project(project).unwrap();
        let tracks = state.tracks().lock();
        let mut ordered = tracks.values().collect::<Vec<_>>();
        ordered.sort_by_key(|track| (track.order, track.id));
        assert_eq!(
            ordered
                .iter()
                .map(|track| (track.name.as_str(), track.audio_layout))
                .collect::<Vec<_>>(),
            expected
                .iter()
                .map(|&(_, name, layout)| (name, layout))
                .collect::<Vec<_>>()
        );
        Ok(())
    }

    #[tokio::test]
    async fn track_audio_layout_round_trips_live_and_project_rows() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();
        let mut expected = Vec::new();
        for layout in [
            api::TrackAudioLayout::None,
            api::TrackAudioLayout::Mono,
            api::TrackAudioLayout::Stereo,
        ] {
            let id = state.add_track(None, Insertion::PostFader).unwrap();
            state.set_track_config(
                id,
                ConfigField::AudioLayout.key(),
                Value::i64(layout.to_stored()),
            );
            state.set_track_config(
                id,
                ConfigField::Name.key(),
                Value::from(layout.to_stored().to_string()),
            );
            expected.push((id, layout));
        }
        let project_id = state.save_project("Layouts", 123).unwrap();
        assert!(db.drain(&client));
        db.flush(&client).await?;
        let loaded = db.load().await?;
        for (id, layout) in &expected {
            assert_eq!(loaded.tracks[id].audio_layout, *layout);
            assert_eq!(
                loaded.projects[&project_id].tracks[id].audio_layout,
                *layout
            );
        }
        let restarted = Shared::from_config(&loaded, storage)?;
        let state = restarted.shared();
        state.open_project(project_id).unwrap();
        let tracks = state.tracks().lock();
        assert_eq!(tracks.len(), expected.len());
        for track in tracks.values() {
            assert_eq!(track.audio_layout.to_stored().to_string(), track.name);
            assert_eq!(track.capture, api::TrackCapture::Both);
        }
        Ok(())
    }

    #[tokio::test]
    async fn track_audio_layout_missing_rows_default_to_stereo_but_zero_stays_off() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");
        let db = Db::open(&path)?.without_default_desk();
        db.load().await?;
        drop(db);
        {
            let c = OpenOptions::new().read_write().open(&path)?;
            for sql in [
                "INSERT INTO tracks (id) VALUES (10), (11)",
                "INSERT INTO track_config (track_id, key, value) VALUES (11, 'audio-layout', '0')",
                "INSERT INTO projects (id) VALUES (20)",
                "INSERT INTO project_tracks (project_id, id) VALUES (20, 10), (20, 11)",
                "INSERT INTO project_track_config (project_id, track_id, key, value) VALUES (20, 11, 'audio-layout', '0')",
            ] {
                c.execute(sql)?;
            }
        }
        let db = Db::open(&path)?.without_default_desk();
        let loaded = db.load().await?;
        for tracks in [
            &loaded.tracks,
            &loaded.projects[&api::ProjectId::new(20)].tracks,
        ] {
            assert_eq!(
                tracks[&api::TrackId::new(10)].audio_layout,
                api::TrackAudioLayout::Stereo
            );
            assert_eq!(
                tracks[&api::TrackId::new(11)].audio_layout,
                api::TrackAudioLayout::None
            );
        }
        Ok(())
    }

    #[test]
    fn track_audio_layout_writer_reads_authoritative_state() {
        let mut track = crate::shared::Track::new(
            api::TrackId::new(1),
            0,
            String::new(),
            None,
            Insertion::PostFader,
        );
        for layout in [
            api::TrackAudioLayout::None,
            api::TrackAudioLayout::Mono,
            api::TrackAudioLayout::Stereo,
        ] {
            track.audio_layout = layout;
            let mut ops = Vec::new();
            track_ops(&track, &mut ops);
            let written = ops.iter().find_map(|op| match op {
                Op::UpsertTrackConfig { key, value, .. }
                    if *key == ConfigField::AudioLayout.key() =>
                {
                    value.to_i64()
                }
                _ => None,
            });
            assert_eq!(written, Some(layout.to_stored()));
        }
    }

    /// **A project comes back as what was saved**, down to the lane's name and
    /// the take's position: the mirror tables are read through the same
    /// `set_config` the live tables are.
    #[tokio::test]
    async fn a_project_survives_a_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();
        state.set_track_config(
            track_id,
            ConfigField::Name.key(),
            Value::from("Horns".to_owned()),
        );

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 4_800, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.name_recording(recording_id, "take.wav".to_owned());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let project_id = state.save_project("Second set", 1_234).expect("a project");

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let state = restarted.shared();

        let projects = state.projects().lock();
        let project = projects.get(&project_id).expect("the project came back");

        assert_eq!(project.name, "Second set");
        assert_eq!(project.saved, 1_234);
        assert_eq!(project.tracks.len(), 1);
        assert_eq!(project.takes(), 1);

        let lane = project.tracks[0].to_track();
        assert_eq!(lane.name, "Horns");
        assert_eq!(lane.target, Some(target));

        let take = lane.snippets.values().next().expect("the saved take");
        assert_eq!(take.at, 4_800);
        assert_eq!(take.recording_id(), recording_id);

        Ok(())
    }

    /// A desk with one bus lane, and a recording on it named `take.wav`.
    fn record_one(state: &crate::shared::SharedState<'_>, bus_id: BusId) -> api::RecordingId {
        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.name_recording(recording_id, "take.wav".to_owned());
        state.finish_recording(recording_id, snippet_id, 4_800);
        recording_id
    }

    /// **What is recorded with a project open is that project's**, and its
    /// Library folders are its own: both survive a restart, apart from the
    /// unowned Library's.
    #[tokio::test]
    async fn a_recording_and_its_folders_belong_to_the_open_project() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let song = state.save_project("Song", 1).expect("a project");
        let recording_id = record_one(&state, bus_id);
        assert_eq!(state.recording(recording_id).unwrap().project, Some(song));

        use crate::tracks::library_files::{create_folder, rename_folder};
        assert_eq!(create_folder(&state, Some(song), "Drums"), Ok(()));
        assert_eq!(create_folder(&state, None, "Drums"), Ok(()));
        assert_eq!(create_folder(&state, None, "Loose"), Ok(()));
        assert_eq!(rename_folder(&state, None, "Drums", "Kit"), Ok(()));

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let state = restarted.shared();

        assert_eq!(state.recording(recording_id).unwrap().project, Some(song));
        assert_eq!(state.listed_library_folders(Some(song)), ["Drums"]);
        assert_eq!(state.listed_library_folders(None), ["Kit", "Loose"]);
        Ok(())
    }

    /// **Removing a project leaves what it owned unowned**: its recordings and
    /// its Library folders, which then share the unowned Library's.
    #[tokio::test]
    async fn removing_a_project_leaves_its_recordings_and_folders_unowned() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let song = state.save_project("Song", 1).expect("a project");
        let recording_id = record_one(&state, bus_id);
        state.keep_library_folder(Some(song), "Drums");
        state.keep_library_folder(None, "Loose");

        assert!(db.drain(&client));
        db.flush(&client).await?;

        state.remove_project(song).expect("the project is removed");
        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let state = restarted.shared();

        assert_eq!(state.recording(recording_id).unwrap().project, None);
        assert_eq!(
            state.kept_library_folders(),
            [(None, "Drums".to_owned()), (None, "Loose".to_owned())]
        );
        Ok(())
    }

    /// **Saving a timeline recorded on no project gives that project the
    /// unowned recordings it plays**, and only those.
    #[tokio::test]
    async fn saving_a_timeline_gives_the_project_its_unowned_recordings() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let state = shared.shared();
        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let played = record_one(&state, bus_id);
        state.new_project(false).expect("a new project");
        let other = state.save_project("Other", 1).expect("a project");
        let owned = record_one(&state, bus_id);
        state.new_project(false).expect("a new project");
        let loose = record_one(&state, bus_id);
        state.new_project(false).expect("a new project");

        assert_eq!(state.recording(played).unwrap().project, None);
        assert_eq!(state.recording(owned).unwrap().project, Some(other));

        let track_id = state.add_track(None, Insertion::PostFader).unwrap();

        for recording_id in [played, owned] {
            state
                .place_library_recording(recording_id, track_id, 0)
                .expect("placed");
        }

        let song = state.save_project("Song", 2).expect("a project");

        assert_eq!(state.recording(played).unwrap().project, Some(song));
        assert_eq!(state.recording(owned).unwrap().project, Some(other));
        assert_eq!(state.recording(loose).unwrap().project, None);
        Ok(())
    }

    /// **A project file read in is a new project, and the same project.** It
    /// never writes over the one it was exported from, even under the same
    /// name; it leaves the timeline and the open project alone; and once
    /// written down, read back and opened, it exports as the same lanes and
    /// takes it was read from.
    #[tokio::test]
    async fn an_imported_project_is_a_new_copy_that_survives_a_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        state.set_tracks_directory(std::path::PathBuf::from("/takes"));

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();
        state.set_track_config(
            track_id,
            ConfigField::Name.key(),
            Value::from("Horns".to_owned()),
        );

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 4_800, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.name_recording(recording_id, "take.wav".to_owned());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let original = state.save_project("Second set", 1_234).expect("a project");
        let exported = state.export_project();
        assert_eq!(exported.name, "Second set");

        let json = exported.to_json()?;
        let file = crate::shared::ProjectFile::from_json(&json).expect("reads back");
        let imported = state.import_project(&file, "ignored", 2_345);
        let again = state.import_project(&file, "ignored", 3_456);

        assert_ne!(imported, original);
        assert_eq!(
            state.current_project().map(|p| p.project_id),
            Some(original)
        );

        {
            let projects = state.projects().lock();
            assert_eq!(projects.len(), 3);
            assert_eq!(projects[&original].name, "Second set");
            assert_eq!(projects[&imported].name, "Second set (2)");
            assert_eq!(projects[&again].name, "Second set (3)");
            assert_eq!(projects[&imported].folder, "");
        }

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let state = restarted.shared();

        state.open_project(imported).expect("opens");
        let reexported = state.export_project();

        assert_eq!(reexported.name, "Second set (2)");

        let copy = reexported.lanes[0].takes[0].parts[0].recording;
        assert_ne!(
            copy, recording_id,
            "the imported project plays its own copy"
        );
        let copied = state.recording(copy).expect("the copy survives a restart");
        assert_eq!(copied.project, Some(imported));
        assert_eq!(copied.file, "take.wav");
        assert_eq!(
            state.recording(recording_id).unwrap().project,
            Some(original)
        );

        let mut lanes = exported.lanes.clone();
        lanes[0].takes[0].parts[0].recording = copy;
        assert_eq!(reexported.lanes, lanes);

        Ok(())
    }

    /// **A restarted desk still says which project it is on.** Saving under a
    /// name is what puts the desk on a project, and the name the bar above the
    /// timeline shows has to be the same one after a restart as before it --
    /// plainly, with nothing added to say it was remembered rather than opened.
    ///
    /// The timeline is deliberately not part of this: nothing reopens the
    /// project at startup, so whatever is on the timeline is whatever was left
    /// there.
    #[tokio::test]
    async fn the_open_project_is_still_named_after_a_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        let project_id = state.save_project("Second set", 1_234).expect("a project");

        assert_eq!(
            state.current_project().map(|p| p.project_id),
            Some(project_id)
        );

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;

        assert!(
            reloaded
                .config
                .contains_key(&api::CurrentProjectConfig::KEY),
            "the open project was written down"
        );

        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let current = restarted
            .shared()
            .current_project()
            .expect("the desk is still on a project");

        assert_eq!(current.project_id, project_id);
        assert_eq!(current.name, "Second set");

        Ok(())
    }

    /// **What is remembered is the project, not what it was called.** A project
    /// renamed after it was opened is the same project, so a restart names it
    /// by what it is called now -- which is what storing the identifier buys
    /// over storing the name.
    #[tokio::test]
    async fn a_remembered_project_comes_back_under_its_current_name() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        let project_id = state.save_project("Second set", 1_234).expect("a project");
        state
            .rename_project(project_id, "Late set")
            .expect("renamed");

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let current = restarted
            .shared()
            .current_project()
            .expect("the desk is still on a project");

        assert_eq!(current.project_id, project_id);
        assert_eq!(current.name, "Late set");

        Ok(())
    }

    /// **The folder a project is filed in survives a restart**, and saving
    /// over the project again keeps it there rather than unfiling it.
    #[tokio::test]
    async fn a_filed_project_stays_in_its_folder_across_a_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        let project_id = state.save_project("Second set", 1_234).expect("a project");
        state.file_project(project_id, " Gigs ").expect("filed");
        state
            .save_project("Second set", 2_345)
            .expect("saved again");

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let listed = restarted.shared().listed_projects();

        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].project_id, project_id);
        assert_eq!(listed[0].folder, "Gigs");

        restarted
            .shared()
            .file_project(project_id, "")
            .expect("unfiled");
        assert_eq!(restarted.shared().listed_projects()[0].folder, "");

        Ok(())
    }

    /// **An empty project folder is the desk's and survives a restart**, and
    /// so does one whose last project has been filed somewhere else. Those
    /// two are the whole reason folders are kept rather than read back off
    /// the projects filed in them.
    #[tokio::test]
    async fn an_empty_project_folder_survives_a_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        state.create_project_folder(" Gigs ").expect("made");
        let project_id = state.save_project("Second set", 1_234).expect("a project");
        state.file_project(project_id, "Rehearsals").expect("filed");
        state.file_project(project_id, "").expect("unfiled");

        assert_eq!(
            state.listed_project_folders(),
            ["Gigs", "Rehearsals"].map(String::from)
        );

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let state = restarted.shared();

        assert_eq!(
            state.listed_project_folders(),
            ["Gigs", "Rehearsals"].map(String::from)
        );

        assert_eq!(
            state.create_project_folder("Gigs"),
            Err(api::ProjectFolderRefusal::Exists)
        );
        assert_eq!(
            state.remove_project_folder("Encores"),
            Err(api::ProjectFolderRefusal::Missing)
        );

        state
            .rename_project_folder("Gigs", "Shows")
            .expect("renamed");
        state.remove_project_folder("Rehearsals").expect("removed");

        assert_eq!(state.listed_project_folders(), ["Shows".to_owned()]);

        Ok(())
    }

    /// **A folder something is still filed in is not removed**, and renaming
    /// one takes what is filed in it along.
    #[tokio::test]
    async fn a_project_folder_holding_projects_is_not_removed() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let state = shared.shared();

        let project_id = state.save_project("Second set", 1_234).expect("a project");
        state.file_project(project_id, "Gigs").expect("filed");

        assert_eq!(
            state.remove_project_folder("Gigs"),
            Err(api::ProjectFolderRefusal::NotEmpty)
        );

        state.create_project_folder("Gigs/Winter").expect("made");

        state
            .rename_project_folder("Gigs", "Shows")
            .expect("renamed");

        assert_eq!(state.listed_projects()[0].folder, "Shows");
        assert_eq!(
            state.listed_project_folders(),
            ["Shows", "Shows/Winter"].map(String::from)
        );

        assert_eq!(
            state.remove_project_folder("Shows"),
            Err(api::ProjectFolderRefusal::NotEmpty)
        );

        Ok(())
    }

    /// **A new project clears the timeline and leaves the desk on nothing**,
    /// while the project that was open stays saved as it was.
    #[tokio::test]
    async fn a_new_project_clears_the_timeline_and_names_no_project() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");
        let project_id = state.save_project("Second set", 1_234).expect("a project");
        assert_eq!(state.tracks().lock().len(), 1);

        state.new_project(false).expect("a new project");

        assert!(state.tracks().lock().is_empty());
        assert_eq!(state.current_project(), None);

        let listed = state.listed_projects();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].project_id, project_id);
        assert_eq!(listed[0].tracks, 1);

        Ok(())
    }

    /// **A new project can keep the track layout**: every lane stays, in its
    /// order and with its name, but no take is left on any of them, and the
    /// desk is on no project, as with a cleared timeline.
    #[tokio::test]
    async fn a_new_project_can_keep_the_lanes_without_their_takes() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        let bass = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");
        let drums = state
            .add_track(None, api::Insertion::PreFader)
            .expect("a lane");
        state.set_track_config(
            bass,
            api::ConfigField::Name.key(),
            api::Value::from(String::from("Bass")),
        );
        state.set_track_config(
            drums,
            api::ConfigField::Name.key(),
            api::Value::from(String::from("Drums")),
        );

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 1000,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };
        state
            .import_recording(api::RecordingId::random(), bass, 0, &imported, 0)
            .expect("a take on the lane");
        state.save_project("First set", 1_234).expect("a project");

        let lanes = |state: &crate::shared::SharedState<'_>| {
            let tracks = state.tracks().lock();
            let mut lanes = tracks
                .values()
                .map(|t| (t.order, t.name.clone(), t.insertion, t.snippets.len()))
                .collect::<Vec<_>>();
            lanes.sort_by_key(|lane| lane.0);
            lanes
        };

        state.new_project(true).expect("a new project");

        assert_eq!(
            lanes(&state),
            [
                (0, String::from("Bass"), api::Insertion::PostFader, 0),
                (1, String::from("Drums"), api::Insertion::PreFader, 0),
            ],
            "the lanes stay in order, named and set up as they were, with no take"
        );
        assert_eq!(state.current_project(), None);

        Ok(())
    }

    /// **Being on nothing is remembered too.** Removing the open project says
    /// the desk is on nothing, and a restart after that has to agree rather
    /// than going back to the last project it was written down as being on.
    #[tokio::test]
    async fn removing_the_open_project_leaves_a_restart_on_nothing() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        let project_id = state.save_project("Second set", 1_234).expect("a project");

        assert!(db.drain(&client));
        db.flush(&client).await?;

        state.remove_project(project_id).expect("removed");

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;

        assert!(
            !reloaded
                .config
                .contains_key(&api::CurrentProjectConfig::KEY),
            "the setting was taken out rather than left naming a project that has gone"
        );

        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        assert_eq!(restarted.shared().current_project(), None);

        Ok(())
    }

    /// **A remembered project that is no longer there is named by nothing.**
    ///
    /// The settings row outliving its project is what a database edited
    /// elsewhere, or a removal that never reached the disk, leaves behind. The
    /// indicator reads the identifier through the projects the desk holds, so
    /// the answer is the same 'No project' a desk that has opened nothing
    /// shows -- there is no second wording for it, and nothing names a project
    /// that cannot be opened.
    #[tokio::test]
    async fn a_remembered_project_that_is_gone_is_named_by_nothing() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;

        let value = api::CurrentProjectConfig {
            project: ProjectId::new(9_999),
        }
        .encode()
        .expect("a payload");

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![Op::UpsertConfig {
                    key: api::CurrentProjectConfig::KEY,
                    value,
                }],
            )?;
        }

        let reloaded = db.load().await?;
        assert!(reloaded.projects.is_empty());

        let restarted = Shared::from_config(
            &reloaded,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )?;
        assert_eq!(restarted.shared().current_project(), None);

        Ok(())
    }

    /// **A database written before the desk remembered anything still loads.**
    /// There is no row under the new key in one, and the desk it opens is a
    /// desk on nothing rather than a load that fails or a project invented to
    /// fill the gap.
    #[tokio::test]
    async fn a_database_from_before_the_open_project_was_remembered_still_loads() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;

        assert!(
            !config.config.contains_key(&api::CurrentProjectConfig::KEY),
            "nothing wrote the key yet"
        );

        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;

        assert_eq!(shared.shared().current_project(), None);

        Ok(())
    }

    /// An unreadable payload is the same as none: a desk on nothing, and a
    /// load that does not fail over it.
    #[tokio::test]
    async fn an_unreadable_open_project_is_a_desk_on_nothing() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;

        for payload in [
            stored("null"),
            stored("{}"),
            stored(r#"{"version":99,"project":"ASNFZ4mrze8"}"#),
            stored(r#"{"version":1,"project":"not an identifier"}"#),
        ] {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![Op::UpsertConfig {
                    key: api::CurrentProjectConfig::KEY,
                    value: payload,
                }],
            )?;
            drop(w);

            let reloaded = db.load().await?;
            let restarted = Shared::from_config(
                &reloaded,
                std::sync::Arc::new(crate::storage::Memory::new()),
            )?;

            assert_eq!(restarted.shared().current_project(), None);
        }

        Ok(())
    }

    /// **A recording imported into the Library alone survives a restart**,
    /// row and file: no take, undo step or project names it, and that is not
    /// a reason for the desk to set it aside.
    #[tokio::test]
    async fn a_library_import_survives_a_restart() -> Result<()> {
        use crate::Storage;

        const DIRECTORY: &str = "/takes";

        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let recording_id = api::RecordingId::random();
        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 2,
            format: api::SampleFormat::Float32,
            frames: 4_800,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };
        state.add_library_recording(recording_id, &imported, 1);

        let stem = crate::tracks::file::stem(1, recording_id);
        let path = crate::tracks::file::wav_path(std::path::Path::new(DIRECTORY), &stem);
        drop(crate::tracks::file::create(&*storage, &path, 48_000, 2)?);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let state = restarted.shared();
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        assert!(
            state.recording(recording_id).is_some(),
            "the Library still lists the import after a restart"
        );

        assert!(
            storage.open(&path).is_ok(),
            "and its audio is still in the takes folder"
        );

        assert!(
            crate::tracks::retired::list(
                &*storage,
                std::path::Path::new(DIRECTORY),
                &crate::tracks::retired::Known::new()
            )?
            .is_empty(),
            "nothing was set aside"
        );

        Ok(())
    }

    /// **Deleting set-aside audio for good forgets the recording it was**,
    /// through a restart -- unless the takes folder still has a file of that
    /// name, or a take, an undo step or a saved project still names it.
    #[tokio::test]
    async fn deleting_set_aside_audio_for_good_forgets_only_what_nothing_names() -> Result<()> {
        use std::path::Path;

        const DIRECTORY: &str = "/takes";

        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 2,
            format: api::SampleFormat::Float32,
            frames: 4_800,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };

        // `keep_copy` is a take an earlier desk moved aside, whose name the
        // takes folder has a file of again.
        let set_aside = |recording_id: api::RecordingId, keep_copy: bool| -> Result<()> {
            let file = state.recording(recording_id).expect("the row").file;
            let path = Path::new(DIRECTORY).join(&file);
            drop(crate::tracks::file::create(&*storage, &path, 48_000, 2)?);
            if keep_copy {
                let moved = crate::tracks::retired::directory(Path::new(DIRECTORY))
                    .join(crate::tracks::tree::file_name_of(&file));
                drop(crate::tracks::file::create(&*storage, &moved, 48_000, 2)?);
            } else {
                crate::tracks::retired::retire(
                    &*storage,
                    Path::new(DIRECTORY),
                    &path,
                    api::RetiredPass::LibraryRemoved,
                    crate::tracks::retired::Recorded::No,
                )?;
            }
            state.set_recording_removed(recording_id, true);
            Ok(())
        };

        let empty = state.save_project("Empty", 1).expect("a project");

        let in_project = api::RecordingId::random();
        let track_id = state.add_track(None, Insertion::PostFader).unwrap();
        state
            .import_recording(in_project, track_id, 0, &imported, 1)
            .expect("a take");
        state.save_project("Kept", 2).expect("a project");
        state.open_project(empty).expect("the project opens");
        set_aside(in_project, false)?;

        let alone = api::RecordingId::random();
        state.add_library_recording(alone, &imported, 1);
        set_aside(alone, false)?;

        let copied = api::RecordingId::random();
        state.add_library_recording(copied, &imported, 1);
        set_aside(copied, true)?;

        let on_lane = api::RecordingId::random();
        let track_id = state.add_track(None, Insertion::PostFader).unwrap();
        state
            .import_recording(on_lane, track_id, 0, &imported, 1)
            .expect("a take");
        set_aside(on_lane, false)?;

        let in_history = api::RecordingId::random();
        let track_id = state.add_track(None, Insertion::PostFader).unwrap();
        state
            .import_recording(in_history, track_id, 0, &imported, 1)
            .expect("a take");
        state.remove_track(track_id);
        set_aside(in_history, false)?;

        assert_eq!(
            crate::tracks::retired::list(
                &*storage,
                Path::new(DIRECTORY),
                &crate::tracks::retired::Known::new()
            )?
            .len(),
            5
        );

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let forgotten = crate::tracks::retired::remove_for_good(&state, None).await?;
        assert_eq!(forgotten, [alone], "only the row nothing names goes");

        assert!(
            crate::tracks::retired::list(
                &*storage,
                Path::new(DIRECTORY),
                &crate::tracks::retired::Known::new()
            )?
            .is_empty(),
            "every set-aside file was deleted"
        );

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let state = restarted.shared();

        assert!(
            state.recording(alone).is_none(),
            "the forgotten row is gone from the database"
        );

        for (kept, why) in [
            (copied, "its file is still in the takes folder"),
            (on_lane, "a take names it"),
            (in_history, "an undo step names it"),
            (in_project, "a saved project names it"),
        ] {
            assert!(state.recording(kept).is_some(), "kept, since {why}");
        }

        Ok(())
    }

    /// **Opening a project keeps the recordings of the unsaved timeline it
    /// replaces**, through a restart: the takes and their undo steps go with
    /// the old timeline, and the audio stays in the Library.
    #[tokio::test]
    async fn opening_a_project_keeps_an_unsaved_timelines_recordings() -> Result<()> {
        use crate::Storage;

        const DIRECTORY: &str = "/takes";

        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        let shared = Shared::from_config(&config, storage.clone())?;
        let client = shared.notify_client();
        let state = client.shared();

        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let empty = state.save_project("Empty", 1).expect("a project");

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        let stem = crate::tracks::file::stem(0, recording_id);
        state.name_recording(recording_id, crate::tracks::file::wav_name(&stem));
        state.finish_recording(recording_id, snippet_id, 4_800);

        let path = crate::tracks::file::wav_path(std::path::Path::new(DIRECTORY), &stem);
        drop(crate::tracks::file::create(&*storage, &path, 48_000, 2)?);

        state.open_project(empty).expect("the project opens");

        assert!(
            state.tracks().lock().is_empty(),
            "the unsaved timeline was replaced"
        );

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let restarted = Shared::from_config(&reloaded, storage.clone())?;
        let state = restarted.shared();
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        assert!(
            state.recording(recording_id).is_some(),
            "the Library still lists the old timeline's recording"
        );

        assert!(
            storage.open(&path).is_ok(),
            "and its audio is still in the takes folder"
        );

        assert!(
            crate::tracks::retired::list(
                &*storage,
                std::path::Path::new(DIRECTORY),
                &crate::tracks::retired::Known::new()
            )?
            .is_empty(),
            "nothing was set aside"
        );

        Ok(())
    }

    /// **A restack is written down, and the disk side is told.**
    #[tokio::test]
    async fn a_restacked_take_is_stored_and_the_lane_restated() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let mut takes = Vec::new();

        for at in [0, 4_800] {
            let (recording_id, snippet_id) = state
                .begin_recording(track_id, at, 48_000, api::Signal::Audio, 2, 0)
                .expect("a take");

            state.name_recording(recording_id, format!("take-{at}.wav"));
            state.extend_take(recording_id, snippet_id, 4_800, false);
            takes.push(snippet_id);
        }

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let arrangement = |state: &crate::shared::SharedState<'_>| {
            state
                .tracks()
                .lock()
                .get(&track_id)
                .map(|t| t.arrangement.load(std::sync::atomic::Ordering::Relaxed))
                .expect("the lane")
        };

        let ord = |config: &Config, id| config.tracks[&track_id].snippets[&id].ord;

        let reloaded = db.load().await?;
        assert_eq!(ord(&reloaded, takes[0]), 0);
        assert_eq!(ord(&reloaded, takes[1]), 1);

        let was = arrangement(&state);

        state.reorder_snippet(takes[0], 1);

        assert_ne!(arrangement(&state), was, "the lane says what it now plays");

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        assert_eq!(ord(&reloaded, takes[0]), 1);
        assert_eq!(ord(&reloaded, takes[1]), 0);

        Ok(())
    }

    /// **What a recording's file holds is stored.**
    #[tokio::test]
    async fn a_recording_says_what_its_file_holds() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.name_recording(recording_id, "take.wav".to_string());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let recording = &reloaded.recordings[&recording_id];

        assert_eq!(recording.rate, 48_000);
        assert_eq!(recording.signal, api::Signal::Audio);
        assert_eq!(recording.channels, 2);
        assert_eq!(recording.format, api::SampleFormat::Float32);

        let imported = crate::tracks::import::Imported {
            rate: 44_100,
            channels: 1,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
            format: api::SampleFormat::Int24,
            frames: 44_100,
        };

        let recording_id = api::RecordingId::random();

        state
            .import_recording(recording_id, track_id, 0, &imported, 0)
            .expect("a lane to import onto");

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let recording = &reloaded.recordings[&recording_id];

        assert_eq!(recording.rate, 44_100);
        assert_eq!(recording.signal, api::Signal::Audio);
        assert_eq!(recording.channels, 1);
        assert_eq!(recording.format, api::SampleFormat::Int24);

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Midi, 1, 0)
            .unwrap();

        state.name_recording(recording_id, "take.lmid".to_string());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let recording = &reloaded.recordings[&recording_id];

        assert_eq!(recording.signal, api::Signal::Midi);
        assert_eq!(recording.file, "take.lmid");

        Ok(())
    }

    /// **A recording's library name and folder survive a restart**, the same
    /// way its file and format already do: both are rows in the same
    /// `recording_config` table, keyed by the same [`ConfigField`]s.
    #[tokio::test]
    async fn a_recordings_library_name_and_folder_persist() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.name_recording(recording_id, "take.wav".to_string());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        state.set_recording_config(
            recording_id,
            api::ConfigField::Name.key(),
            api::Value::from("Guitar take".to_string()),
        );
        state.set_recording_config(
            recording_id,
            api::ConfigField::Folder.key(),
            api::Value::from("Session one".to_string()),
        );

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        let recording = &reloaded.recordings[&recording_id];

        assert_eq!(recording.name, "Guitar take");
        assert_eq!(recording.folder, "Session one");

        Ok(())
    }

    /// **A FLAC take still being written stays marked unfinished across a
    /// restart**, and once its writer finishes the mark is gone from the
    /// database, not just set false.
    #[tokio::test]
    async fn a_recordings_unfinished_mark_persists_until_cleared() -> Result<()> {
        let path = memory_db();
        let db = Db::open(&path)?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();
        let (recording_id, _) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.name_recording(recording_id, "take.flac".to_string());
        state.set_recording_unfinished(recording_id, true);

        assert!(db.drain(&client));
        db.flush(&client).await?;
        assert!(db.load().await?.recordings[&recording_id].unfinished);

        let count = || -> Result<Option<i64>> {
            let c = OpenOptions::new().read_write().uri().open(&path)?;
            let mut q =
                c.prepare("SELECT COUNT(*) FROM recording_config WHERE key = 'unfinished'")?;
            Ok(q.next::<i64>()?)
        };
        assert_eq!(count()?, Some(1));

        state.set_recording_unfinished(recording_id, false);
        assert!(db.drain(&client));
        db.flush(&client).await?;
        assert!(!db.load().await?.recordings[&recording_id].unfinished);
        assert_eq!(count()?, Some(0));

        Ok(())
    }

    /// **When a recording's notes were last edited survives a restart**, and
    /// a recording whose notes were never edited stores no row for it.
    #[tokio::test]
    async fn a_recordings_notes_edited_time_persists() -> Result<()> {
        let path = memory_db();
        let db = Db::open(&path)?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let mut taken = Vec::new();
        for file in ["edited.lmid", "untouched.lmid"] {
            let (recording_id, snippet_id) = state
                .begin_recording(track_id, 0, 48_000, api::Signal::Midi, 0, 0)
                .unwrap();
            state.name_recording(recording_id, file.to_string());
            state.extend_take(recording_id, snippet_id, 4_800, false);
            taken.push(recording_id);
        }
        let [edited, untouched] = taken[..] else {
            unreachable!()
        };

        state
            .recordings()
            .lock()
            .get_mut(&edited)
            .unwrap()
            .notes_edited = 42_000_000;
        state.name_recording(edited, "edited.lmid".to_string());

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        assert_eq!(reloaded.recordings[&edited].notes_edited, 42_000_000);
        assert_eq!(reloaded.recordings[&untouched].notes_edited, 0);
        assert!(reloaded.recordings[&edited].to_shared().modified() >= 42_000_000);

        let c = OpenOptions::new().read_write().uri().open(&path)?;
        let mut q =
            c.prepare("SELECT COUNT(*) FROM recording_config WHERE key = 'notes-edited'")?;
        assert_eq!(q.next::<i64>()?, Some(1));

        Ok(())
    }

    /// **A take dragged to another lane stays there across a restart.**
    #[tokio::test]
    async fn a_take_moved_between_lanes_is_written_to_the_new_one() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let from = state.add_track(Some(target), Insertion::PostFader).unwrap();
        let to = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(from, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.name_recording(recording_id, "take.wav".to_string());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        state.move_snippet(snippet_id, 1_000, Some(to));

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;

        assert!(
            !reloaded.tracks[&from].snippets.contains_key(&snippet_id),
            "it left the lane it was recorded on"
        );

        let moved = reloaded.tracks[&to]
            .snippets
            .get(&snippet_id)
            .expect("and arrived on the other one");

        assert_eq!(moved.at, 1_000, "carrying where it was dropped");

        Ok(())
    }

    #[tokio::test]
    async fn shrinking_snippet_parts_survive_split_undo_redo_and_restart() -> Result<()> {
        for separate in [false, true] {
            let db = Db::open(memory_db())?.without_default_desk();
            let config = db.load().await?;
            let bus_id = *config.buses.keys().next().unwrap();
            let shared =
                Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
            let client = shared.notify_client();
            let state = client.shared();
            let track_id = state
                .add_track(
                    Some(api::TrackTarget::Bus { id: bus_id }),
                    Insertion::PostFader,
                )
                .unwrap();

            let (first, head) = state
                .begin_recording(track_id, 1000, 48_000, api::Signal::Audio, 2, 0)
                .unwrap();
            state.name_recording(first, "first.wav".into());
            state.extend_take(first, head, 4000, false);
            let (second, other) = state
                .begin_recording(track_id, 4000, 48_000, api::Signal::Audio, 2, 0)
                .unwrap();
            state.name_recording(second, "second.wav".into());
            state.extend_take(second, other, 5000, false);
            assert_ne!(first, second);
            assert_eq!(
                state.join_snippets(other, head, api::FadeShape::Linear),
                Some(head)
            );

            let a = api::parts::whole(first, 0, 4000);
            let mut b = api::parts::whole(second, 0, 5000);
            b.start = 3000;
            b.shape = api::FadeShape::Linear;
            let joined = BTreeMap::from([(head, (1000, vec![a.clone(), b.clone()]))]);
            let read = |config: &Config| {
                config.tracks[&track_id]
                    .snippets
                    .iter()
                    .map(|(&id, s)| {
                        let s = s.to_shared();
                        (id, (s.at, s.parts))
                    })
                    .collect::<BTreeMap<_, _>>()
            };

            // The longer collection must already be on disk before it shrinks.
            assert!(db.drain(&client));
            db.flush(&client).await?;
            assert_eq!(read(&db.load().await?), joined);

            let split = if separate {
                let ids = state.part_snippet(head).unwrap();
                assert_eq!(ids.len(), 2);
                b.start = 0;
                BTreeMap::from([(head, (1000, vec![a])), (ids[1], (4000, vec![b]))])
            } else {
                let tail = state.cut_snippet(head, 3000).unwrap();
                b.start = 1000;
                BTreeMap::from([
                    (head, (1000, vec![api::parts::whole(first, 0, 2000)])),
                    (tail, (3000, vec![api::parts::whole(first, 2000, 2000), b])),
                ])
            };

            assert!(db.drain(&client));
            db.flush(&client).await?;
            let config = db.load().await?;
            assert_eq!(read(&config), split, "split reload, separate={separate}");

            let restarted =
                Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
            let client = restarted.notify_client();
            let state = client.shared();
            let history = db.load_cache(ConfigField::History).await?.unwrap();
            state.restore_history_blob(&history)?;

            assert!(state.undo().await);
            assert!(db.drain(&client));
            db.flush(&client).await?;
            assert_eq!(
                read(&db.load().await?),
                joined,
                "undo reload, separate={separate}"
            );

            assert!(state.redo().await);
            assert!(db.drain(&client));
            db.flush(&client).await?;
            let config = db.load().await?;
            assert_eq!(read(&config), split, "redo reload, separate={separate}");
            assert!(config.recordings.contains_key(&first));
            assert!(config.recordings.contains_key(&second));
        }
        Ok(())
    }

    #[tokio::test]
    async fn joined_takes_undo_redo_and_restart_with_every_original_part() -> Result<()> {
        async fn restart(
            db: &Db,
            client: &SharedClient,
            track_id: TrackId,
            expected: &BTreeMap<SnippetId, crate::shared::Snippet>,
        ) -> Result<Shared> {
            assert_eq!(
                &client.shared().tracks().lock()[&track_id].snippets,
                expected
            );
            assert!(db.drain(client));
            db.flush(client).await?;
            let config = db.load().await?;
            let actual = config.tracks[&track_id]
                .snippets
                .iter()
                .map(|(&id, s)| (id, s.to_shared()))
                .collect::<BTreeMap<_, _>>();
            assert_eq!(&actual, expected);
            for snippet in expected.values() {
                for part in &snippet.parts {
                    assert!(config.recordings.contains_key(&part.recording_id));
                }
            }
            let shared =
                Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
            let history = db.load_cache(ConfigField::History).await?.unwrap();
            shared.shared().restore_history_blob(&history)?;
            Ok(shared)
        }

        for signal in [api::Signal::Audio, api::Signal::Midi] {
            for count in [2, 3] {
                for reverse in [false, true] {
                    let db = Db::open(memory_db())?.without_default_desk();
                    let config = db.load().await?;
                    let mut shared = Shared::from_config(
                        &config,
                        std::sync::Arc::new(crate::storage::Memory::new()),
                    )?;
                    let client = shared.notify_client();
                    let state = client.shared();
                    let track_id = state.add_track(None, Insertion::PostFader).unwrap();
                    let mut ids = Vec::new();
                    for index in 0..count {
                        let (recording, snippet) = state
                            .begin_recording(track_id, 1000 + index * 3000, 48_000, signal, 1, 0)
                            .unwrap();
                        state.name_recording(
                            recording,
                            format!(
                                "take-{index}.{}",
                                if signal == api::Signal::Audio {
                                    "wav"
                                } else {
                                    "lmid"
                                }
                            ),
                        );
                        state.finish_recording(recording, snippet, 5000);
                        state.fade_snippet(snippet, 0, false, 100 + index);
                        state.fade_snippet(snippet, 0, true, 200 + index);
                        state.shape_snippet(snippet, 0, api::FadeShape::SCurve, true);
                        state.set_snippet_mute(snippet, index != 0);
                        ids.push(snippet);
                    }

                    // Isolate join history so exhausted undo also detects a
                    // retained failed placement inverse for a deleted input.
                    state.restore_history(Default::default());
                    let original = state.tracks().lock()[&track_id].snippets.clone();
                    let recordings = original
                        .values()
                        .flat_map(|s| s.parts.iter().map(|p| p.recording_id))
                        .collect::<std::collections::HashSet<_>>();
                    assert_eq!(recordings.len(), count as usize);
                    let mut stages = vec![original.clone()];
                    for &id in &ids[1..] {
                        let mut next = stages.last().unwrap().clone();
                        let taken = next.remove(&id).unwrap();
                        let kept = next.get_mut(&ids[0]).unwrap();
                        let mut part = taken.parts[0].clone();
                        part.start = taken.at - kept.at;
                        part.fade_in = 0;
                        part.shape = api::FadeShape::Linear;
                        kept.parts.push(part);
                        stages.push(next);
                    }
                    shared = restart(&db, &client, track_id, &original).await?;

                    let client = shared.notify_client();
                    let state = client.shared();
                    if count == 2 {
                        let (from, onto) = if reverse {
                            (ids[0], ids[1])
                        } else {
                            (ids[1], ids[0])
                        };
                        assert_eq!(
                            state.join_snippets(from, onto, api::FadeShape::Linear),
                            Some(ids[0])
                        );
                    } else {
                        let mut selection = ids.clone();
                        if reverse {
                            selection.reverse();
                        }
                        state.join_run(&selection, api::FadeShape::Linear);
                    }
                    shared = restart(&db, &client, track_id, stages.last().unwrap()).await?;

                    // Repeat the complete cycle to check the inverses generated
                    // by undo and redo, including each pair of a multi-input join.
                    for _ in 0..2 {
                        for expected in stages[..stages.len() - 1].iter().rev() {
                            let client = shared.notify_client();
                            assert!(client.shared().undo().await);
                            shared = restart(&db, &client, track_id, expected).await?;
                        }
                        assert!(!shared.shared().undo().await);
                        for expected in &stages[1..] {
                            let client = shared.notify_client();
                            assert!(client.shared().redo().await);
                            shared = restart(&db, &client, track_id, expected).await?;
                        }
                        assert!(!shared.shared().redo().await);
                    }
                }
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn unsupported_snippet_parts_are_dropped_as_a_whole_at_load() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("parts.db");
        let db = Db::open(&path)?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        let client = shared.notify_client();
        let state = client.shared();
        let track_id = state
            .add_track(
                Some(api::TrackTarget::Bus { id: bus_id }),
                Insertion::PostFader,
            )
            .unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.name_recording(recording_id, "take.wav".into());
        state.extend_take(recording_id, snippet_id, 4800, false);
        assert!(db.drain(&client));
        db.flush(&client).await?;

        // The obsolete format must not be reconstructed from either scalar
        // placement fields or indexed part rows when the envelope is absent.
        {
            let c = OpenOptions::new().read_write().open(&path)?;
            c.execute("DELETE FROM snippet_config WHERE key = 'parts'")?;
            c.execute("INSERT INTO snippet_config SELECT id, 'offset', '64' FROM snippets")?;
            c.execute("INSERT INTO snippet_config SELECT id, 'len', '4800' FROM snippets")?;
            c.execute(format!("INSERT INTO snippet_config SELECT id, 'part[0].recording', '\"{recording_id}\"' FROM snippets"))?;
            c.execute("INSERT INTO snippet_config SELECT id, 'part[0].len', '4800' FROM snippets")?;
        }
        assert!(db.load().await?.tracks[&track_id].snippets.is_empty());

        let parts = vec![api::parts::whole(recording_id, 64, 4800)];
        let mut unreadable = parts.clone();
        unreadable.push(api::parts::whole(api::RecordingId::random(), 0, 100));
        for (value, expected) in [
            (stored(r#"{"version":2,"parts":[]}"#), None),
            (stored(r#"{"parts":[]}"#), None),
            (api::parts::encode(&unreadable).unwrap(), None),
            (api::parts::encode(&parts).unwrap(), Some(parts)),
            (api::parts::encode(&[]).unwrap(), Some(vec![])),
        ] {
            {
                let mut w = db.pool.clone().exclusive_all().await?;
                apply_ops(
                    &mut w,
                    vec![Op::UpsertSnippetConfig {
                        id: snippet_id,
                        key: ConfigField::Parts.key(),
                        value,
                    }],
                )?;
            }
            let config = db.load().await?;
            let actual = config.tracks[&track_id]
                .snippets
                .get(&snippet_id)
                .map(|s| s.to_shared().parts);
            assert_eq!(actual, expected);
            assert!(config.recordings.contains_key(&recording_id));
        }
        Ok(())
    }

    /// A batch is all of it or none of it.
    #[tokio::test]
    async fn a_failed_batch_leaves_nothing_behind() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;

        let key = ConfigField::Meters.key();

        {
            let mut w = db.pool.clone().exclusive_all().await?;

            let result = apply_ops(
                &mut w,
                vec![
                    Op::UpsertConfig {
                        key,
                        value: stored(r#"{"version":1}"#),
                    },
                    Op::UpsertPortConfig {
                        id: PortId::new(0xdead),
                        key: ConfigField::Name.key(),
                        value: Value::from("nowhere".to_owned()),
                    },
                ],
            );

            assert!(result.is_err(), "the batch failed");
        }

        let config = db.load().await?;

        assert!(
            !config.config.contains_key(&key),
            "the op before the failure was rolled back with it"
        );

        Ok(())
    }

    #[tokio::test]
    async fn load_initializes_and_persists_default() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        let db = Db::open(&path)?;
        let config = db.load().await?;
        assert_eq!(config.buses.len(), 1, "default config has a single bus");
        let first_id = *config.buses.keys().next().unwrap();
        check_default_desk(&config);
        drop(db);

        let db = Db::open(&path)?;
        let reloaded = db.load().await?;
        assert_eq!(reloaded.buses.len(), 1);
        assert_eq!(*reloaded.buses.keys().next().unwrap(), first_id);
        check_default_desk(&reloaded);

        let before = desk(&config);
        assert_eq!(
            before,
            desk(&reloaded),
            "the desk came back as it went down"
        );
        Ok(())
    }

    /// The shipped desk as the two halves of this test compare it: every strip
    /// by direction and name, and what the bus is wired to on either side.
    fn desk(config: &Config) -> (Vec<(Direction, String)>, Vec<PortId>, Vec<PortId>) {
        let mut ports = config
            .ports
            .iter()
            .map(|p| (p.direction, p.name.clone()))
            .collect::<Vec<_>>();

        ports.sort();

        let bus = config.buses.values().next().expect("a main bus");

        (
            ports,
            bus.inputs.keys().copied().collect(),
            bus.outputs.keys().copied().collect(),
        )
    }

    fn check_default_desk(config: &Config) {
        let mut inputs = config
            .ports
            .iter()
            .filter(|p| p.direction == Direction::Input)
            .collect::<Vec<_>>();

        inputs.sort_by_key(|p| p.order);

        assert_eq!(
            inputs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["Ch 1", "Ch 2", "Ch 3", "Ch 4"]
        );

        let styles = inputs.iter().map(|p| p.style).collect::<BTreeSet<_>>();
        assert_eq!(styles.len(), 4, "each channel is drawn in its own colour");

        let outputs = config
            .ports
            .iter()
            .filter(|p| p.direction == Direction::Output)
            .collect::<Vec<_>>();

        assert_eq!(outputs.len(), 1);
        assert_eq!(outputs[0].name, "main");

        let bus = config.buses.values().next().expect("a main bus");

        assert!(
            inputs
                .iter()
                .all(|p| bus.inputs.get(&p.id).is_some_and(|i| i.enabled)),
            "every channel is summed into the main bus"
        );

        assert!(
            bus.outputs.contains_key(&outputs[0].id),
            "the main bus is delivered to the main output"
        );
    }

    #[tokio::test]
    async fn latency_device_selection_survives_database_reload() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;
        let mut wanted = api::LatencyConfig::default();
        wanted.set_active("usb-speakers", false);
        wanted.set_enabled("hdmi-output", false);
        wanted.highest = true;
        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![Op::UpsertConfig {
                    key: api::LatencyConfig::KEY,
                    value: wanted.encode().unwrap(),
                }],
            )?;
        }
        let loaded = db.load().await?;
        let shared =
            Shared::from_config(&loaded, std::sync::Arc::new(crate::storage::Memory::new()))?;
        assert_eq!(shared.shared().latency_config(), wanted);
        shared.shared().remove_config(api::LatencyConfig::KEY);
        assert_eq!(
            shared.shared().latency_config(),
            api::LatencyConfig::default()
        );
        Ok(())
    }

    #[tokio::test]
    async fn json_config_roundtrips_by_key() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;

        let payload =
            r#"{"version":1,"windows":[{"kind":"rta","floating":true,"minimized":false}]}"#;

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![Op::UpsertConfig {
                    key: api::ConfigField::Layout.key(),
                    value: stored(payload),
                }],
            )?;
        }

        let config = db.load().await?;
        assert_eq!(
            config
                .config
                .get(&api::ConfigField::Layout.key())
                .and_then(|v| v.to_json()),
            Some(payload.to_owned())
        );
        Ok(())
    }

    #[tokio::test]
    async fn migrations_are_recorded_and_idempotent() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        let applied = || -> Result<Vec<String>> {
            let c = OpenOptions::new().read_write().open(&path)?;
            let mut q = c.prepare("SELECT id FROM migrations ORDER BY id")?;
            let mut ids = Vec::new();
            while let Some(id) = q.next::<String>()? {
                ids.push(id);
            }
            Ok(ids)
        };

        let db = Db::open(&path)?;
        drop(db);

        let mut embedded: Vec<String> = MigrationFiles::iter().map(|id| id.to_string()).collect();
        embedded.sort();
        assert!(!embedded.is_empty(), "there is at least one migration");
        assert_eq!(applied()?, embedded);

        let db = Db::open(&path)?;
        drop(db);
        assert_eq!(applied()?, embedded);

        Ok(())
    }

    /// The base migration as it stood at 730fc7b6e, the parent of 8ab2b1636 which
    /// added `2026-09-05-00-plugin-keys.sql`: the oldest schema a deployed desk
    /// can have, since the base is edited in place.
    const OLDEST_BASE: &str = include_str!("../tests-data/initial-before-plugin-keys.sql");

    /// SQL with comments dropped, whitespace collapsed to one space and removed
    /// around punctuation, leaving quoted text alone.
    fn normalize_sql(sql: &str) -> String {
        let mut out = String::new();
        let mut chars = sql.chars().peekable();
        let mut space = false;

        while let Some(c) = chars.next() {
            match c {
                '-' if chars.peek() == Some(&'-') => {
                    for c in chars.by_ref() {
                        if c == '\n' {
                            break;
                        }
                    }
                    space = true;
                }
                '/' if chars.peek() == Some(&'*') => {
                    chars.next();
                    let mut last = ' ';
                    for c in chars.by_ref() {
                        if last == '*' && c == '/' {
                            break;
                        }
                        last = c;
                    }
                    space = true;
                }
                c if c.is_whitespace() => space = true,
                c => {
                    let punct = matches!(c, '(' | ')' | ',' | ';');
                    let after_punct = out.ends_with(['(', ')', ',', ';']);

                    if space && !out.is_empty() && !punct && !after_punct {
                        out.push(' ');
                    }

                    space = false;
                    out.push(c);

                    if matches!(c, '\'' | '"' | '`') {
                        for q in chars.by_ref() {
                            out.push(q);
                            if q == c {
                                break;
                            }
                        }
                    }
                }
            }
        }

        out
    }

    /// Every schema object outside the migrations table, keyed by `(type, name)`
    /// with its `tbl_name` and normalized SQL.
    fn schema_of(c: &sqll::Connection) -> Result<BTreeMap<(String, String), (String, String)>> {
        let mut q = c.prepare(
            "SELECT type, name, tbl_name, coalesce(sql, '') FROM sqlite_master
             WHERE tbl_name != 'migrations'",
        )?;
        let mut out = BTreeMap::new();

        while let Some((ty, name, table, sql)) = q.next::<(String, String, String, String)>()? {
            out.insert((ty, name), (table, normalize_sql(&sql)));
        }

        Ok(out)
    }

    /// Every row of every table outside the migrations table, each as a JSON
    /// object of quoted values keyed by column name, so column order does not
    /// matter.
    fn rows_of(c: &sqll::Connection) -> Result<BTreeMap<String, Vec<String>>> {
        let mut tables = Vec::new();
        let mut q = c.prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table'
             AND name != 'migrations' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\'",
        )?;

        while let Some(name) = q.next::<String>()? {
            tables.push(name);
        }

        let mut out = BTreeMap::new();

        for table in tables {
            let mut q = c.prepare(format!(
                "SELECT name FROM pragma_table_info('{table}') ORDER BY name"
            ))?;
            let mut fields = Vec::new();

            while let Some(column) = q.next::<String>()? {
                fields.push(format!("'{column}', quote(\"{column}\")"));
            }

            let mut q = c.prepare(format!(
                "SELECT json_object({}) FROM \"{table}\"",
                fields.join(", ")
            ))?;
            let mut rows = Vec::new();

            while let Some(row) = q.next::<String>()? {
                rows.push(row);
            }

            rows.sort();
            out.insert(table, rows);
        }

        Ok(out)
    }

    /// **The base is the whole schema.** A fresh desk gets the base alone; an
    /// upgraded desk starts from the oldest deployed base and runs every dated
    /// migration. Both must end with the same schema and the same seeded rows.
    ///
    /// The schema text is compared normalized because `sqlite_master` keeps the
    /// text an ALTER leaves behind: `ALTER TABLE ports DROP COLUMN signal`
    /// rewrites `ports` as `NOT NULL)` where the base has `NOT NULL\n)`, and
    /// `ADD COLUMN` splices its text in. Column order is still compared.
    #[test]
    fn fresh_and_upgraded_databases_agree() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let open = |name: &str| -> Result<sqll::Connection> {
            Ok(OpenOptions::new()
                .read_write()
                .create()
                .open(dir.path().join(name))?)
        };

        let fresh = open("fresh.db")?;
        do_migrations(&fresh)?;

        let upgraded = open("upgraded.db")?;
        sqll::Migrations::new().run(&upgraded, [("0000-00-00-00-initial.sql", OLDEST_BASE)])?;
        do_migrations(&upgraded)?;

        let fresh_schema = schema_of(&fresh)?;
        let upgraded_schema = schema_of(&upgraded)?;
        let keys: BTreeSet<_> = fresh_schema.keys().chain(upgraded_schema.keys()).collect();
        let mut drift = Vec::new();

        for key in keys {
            let (f, u) = (fresh_schema.get(key), upgraded_schema.get(key));

            if f != u {
                drift.push(format!("{key:?}\n  fresh:    {f:?}\n  upgraded: {u:?}"));
            }
        }

        assert!(drift.is_empty(), "schema drift:\n{}", drift.join("\n"));
        assert_eq!(rows_of(&fresh)?, rows_of(&upgraded)?);
        Ok(())
    }

    /// **The Library folders an existing desk kept arrive unowned**, for the
    /// one-off assignment at startup to give to their projects.
    #[test]
    fn existing_library_folders_arrive_unowned() -> Result<()> {
        const BY_PROJECT: &str = "2026-11-17-00-library-folders-by-project.sql";

        let dir = tempfile::tempdir()?;
        let c = OpenOptions::new()
            .read_write()
            .create()
            .open(dir.path().join("upgraded.db"))?;

        let mut earlier = Vec::new();

        for id in MigrationFiles::iter().filter(|id| id.as_ref() < BY_PROJECT) {
            let asset = MigrationFiles::get(&id).context("a migration")?;
            earlier.push((id.to_string(), String::from_utf8(asset.data.into_owned())?));
        }

        earlier.sort();
        earlier[0].1 = OLDEST_BASE.to_owned();
        sqll::Migrations::new().run(
            &c,
            earlier.iter().map(|(id, sql)| (id.as_str(), sql.as_str())),
        )?;
        c.execute("INSERT INTO library_folders (name) VALUES ('Drums'), ('Drums/Kit')")?;

        do_migrations(&c)?;

        let mut q = c.prepare("SELECT project_id, name FROM library_folders ORDER BY name")?;
        let mut rows = Vec::new();

        while let Some(row) = q.next::<(i64, String)>()? {
            rows.push(row);
        }

        assert_eq!(rows, [(0, "Drums".to_owned()), (0, "Drums/Kit".to_owned())]);
        Ok(())
    }

    /// **An existing desk's single tap comes back as both.** A track stored
    /// before playback and record taps were separate has only an `insertion`
    /// row; the migration backfills a `playback-insertion` row with the same
    /// value so nobody's arrangement changes meaning on upgrade.
    #[tokio::test]
    async fn playback_insertion_backfills_from_the_record_tap() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");
        drop(Db::open(&path)?);

        {
            let c = OpenOptions::new().read_write().open(&path)?;
            c.execute(
                r#"
                DELETE FROM migrations WHERE id = '2026-09-10-01-track-playback-insertion.sql';
                INSERT INTO ports (id, direction) VALUES (1, 0);
                INSERT INTO tracks (id, kind, port_id) VALUES (10, 0, 1);
                INSERT INTO track_config (track_id, key, value) VALUES (10, 'insertion', '1');
            "#,
            )?;
        }

        drop(Db::open(&path)?);
        let c = OpenOptions::new().read_write().open(&path)?;

        let mut q = c.prepare(
            "SELECT value FROM track_config WHERE track_id = 10 AND key = 'playback-insertion'",
        )?;
        assert_eq!(
            q.next::<String>()?.as_deref(),
            Some("1"),
            "the playback tap reads what the record tap already held"
        );

        Ok(())
    }

    /// **A lane stored as refusing a channel mismatch fits it after the
    /// upgrade, once.** Refusing was only ever the default, never a choice, so
    /// every lane and every saved project's lane moves; a refusal chosen after
    /// the migration ran is left alone.
    #[tokio::test]
    async fn stored_refusals_fit_once() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");
        drop(Db::open(&path)?);

        {
            let c = OpenOptions::new().read_write().open(&path)?;
            c.execute(
                r#"
                DELETE FROM migrations WHERE id = '2026-09-28-01-fit-by-default.sql';
                INSERT INTO ports (id, direction) VALUES (1, 0);
                INSERT INTO tracks (id, kind, port_id) VALUES (10, 0, 1), (11, 0, 1), (12, 0, 1);
                INSERT INTO track_config (track_id, key, value) VALUES
                    (10, 'fold', '0'), (11, 'fold', '1'), (12, 'capture', '0');
                INSERT INTO projects (id) VALUES (5);
                INSERT INTO project_track_config (project_id, track_id, key, value) VALUES
                    (5, 10, 'fold', '0'), (5, 12, 'capture', '0');
            "#,
            )?;
        }

        drop(Db::open(&path)?);
        let c = OpenOptions::new().read_write().open(&path)?;

        let rows = |sql: &str| -> Result<Vec<(i64, String, String)>> {
            let mut q = c.prepare(sql)?;
            let mut rows = Vec::new();
            while let Some(row) = q.next::<(i64, String, String)>()? {
                rows.push(row);
            }
            Ok(rows)
        };

        let tracks = "SELECT track_id, key, value FROM track_config ORDER BY 1, 2";
        let projects = "SELECT track_id, key, value FROM project_track_config ORDER BY 1, 2";
        let row = |id: i64, key: &str, value: &str| (id, key.to_owned(), value.to_owned());

        assert_eq!(
            rows(tracks)?,
            [
                row(10, "fold", "1"),
                row(11, "fold", "1"),
                row(12, "capture", "0")
            ]
        );
        assert_eq!(
            rows(projects)?,
            [row(10, "fold", "1"), row(12, "capture", "0")]
        );

        c.execute("UPDATE track_config SET value = '0' WHERE track_id = 10 AND key = 'fold'")?;
        do_migrations(&c)?;
        assert_eq!(
            rows(tracks)?[0],
            row(10, "fold", "0"),
            "a refusal chosen after the upgrade stays"
        );

        Ok(())
    }

    /// **Switches stored as numbers load the same after the upgrade, and are
    /// rewritten as booleans.** A number is no longer read as a switch, so a
    /// row the migration missed would load as its default instead.
    #[tokio::test]
    async fn numeric_switches_become_booleans() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");
        drop(Db::open(&path)?);

        {
            let c = OpenOptions::new().read_write().open(&path)?;
            c.execute(
                r#"
                DELETE FROM migrations WHERE id = '2026-10-14-00-boolean-switches.sql';
                INSERT INTO ports (id, direction) VALUES (1, 0);
                INSERT INTO port_config (port_id, key, value) VALUES
                    (1, 'midi-enabled', '1'), (1, 'mute', '1'), (1, 'solo', '0'),
                    (1, 'analyze', '1.0'), (1, 'gain', '1');
                INSERT INTO buses (id) VALUES (2);
                INSERT INTO bus_config (bus_id, key, value) VALUES
                    (2, 'desktop', '1'), (2, 'mute', '0'), (2, 'solo', 'true');
                INSERT INTO dcas (id) VALUES (3);
                INSERT INTO dca_config (dca_id, key, value) VALUES (3, 'mute', '1');
                INSERT INTO port_plugins (id, port_id, kind) VALUES (7, 1, 'builtin:eq');
                INSERT INTO port_plugin_config (plugin_id, key, value) VALUES
                    (7, 'enabled', '0'), (7, 'highpass.enabled', '1'),
                    (7, 'band[1].enabled', '1'), (7, 'ord', '1');
                INSERT INTO config (key, value) VALUES ('midi-log', '0');
            "#,
            )?;
        }

        let db = Db::open(&path)?.without_default_desk();
        let config = db.load().await?;

        let port = config
            .ports
            .iter()
            .find(|p| p.id == PortId::new(1))
            .unwrap();
        assert!(port.midi_enabled && port.mute && !port.solo && port.analyze);

        let bus = &config.buses[&BusId::new(2)];
        assert!(bus.desktop && !bus.mute && bus.solo);
        assert!(config.dcas[&DcaId::new(3)].mute);

        let plugin = &config.plugins[&ChainHost::Port { id: PortId::new(1) }][0];
        assert!(!plugin.enabled);
        for key in ["highpass.enabled", "band[1].enabled"] {
            let value = &plugin.settings[&key.parse::<ConfigKey>()?];
            assert_eq!(value.as_bool(), Some(true), "{key}");
        }

        drop(db);
        let c = OpenOptions::new().read_write().open(&path)?;

        let rows = |sql: &str| -> Result<Vec<(String, String)>> {
            let mut q = c.prepare(sql)?;
            let mut rows = Vec::new();
            while let Some(row) = q.next::<(String, String)>()? {
                rows.push(row);
            }
            Ok(rows)
        };
        let row = |key: &str, value: &str| (key.to_owned(), value.to_owned());

        assert_eq!(
            rows("SELECT key, value FROM port_config WHERE port_id = 1 ORDER BY key")?,
            [
                row("analyze", "true"),
                row("gain", "1"),
                row("midi-enabled", "true"),
                row("mute", "true"),
                row("solo", "false"),
            ]
        );
        assert_eq!(
            rows("SELECT key, value FROM bus_config WHERE bus_id = 2 ORDER BY key")?,
            [
                row("desktop", "true"),
                row("mute", "false"),
                row("solo", "true")
            ]
        );
        assert_eq!(
            rows("SELECT key, value FROM dca_config WHERE dca_id = 3")?,
            [row("mute", "true")]
        );
        assert_eq!(
            rows("SELECT key, value FROM port_plugin_config WHERE plugin_id = 7 ORDER BY key")?,
            [
                row("band[1].enabled", "true"),
                row("enabled", "false"),
                row("highpass.enabled", "true"),
                row("ord", "1"),
            ]
        );
        assert_eq!(
            rows("SELECT key, value FROM config WHERE key = 'midi-log'")?,
            [row("midi-log", "false")]
        );

        Ok(())
    }

    /// **A first-version graph link loads after the upgrade as one that is
    /// not exclusive**, rather than being refused with the old version.
    #[tokio::test]
    async fn first_version_graph_links_are_carried_forward() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");
        drop(Db::open(&path)?);

        {
            let c = OpenOptions::new().read_write().open(&path)?;
            c.execute(
                r#"
                DELETE FROM migrations WHERE id = '2026-10-22-01-graph-link-exclusive.sql';
                INSERT INTO ports (id, direction) VALUES (1, 0);
                INSERT INTO port_config (port_id, key, value) VALUES
                    (1, 'graph-link[0x1f]', '{"version":1,"direction":"in","enabled":true,"rule":{"type":"eq","property":"node.name","value":"spotify"},"target":{"type":"node","layout":{"type":"auto"}}}');
            "#,
            )?;
        }

        let db = Db::open(&path)?.without_default_desk();
        let config = db.load().await?;

        let [link] = &config.graph_links[..] else {
            panic!("one graph link, got {:?}", config.graph_links);
        };

        assert!(link.enabled);
        assert!(!link.exclusive);
        assert_eq!(link.rule, Rule::equals("node.name", "spotify"));
        Ok(())
    }

    #[tokio::test]
    async fn removing_solo_safe_drops_obsolete_settings_and_control_setups() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");
        drop(Db::open(&path)?);

        {
            let c = OpenOptions::new().read_write().open(&path)?;
            c.execute(
                r#"
                DELETE FROM migrations WHERE id = '2026-09-06-01-remove-solo-safe.sql';
                INSERT INTO ports (id, direction) VALUES (1, 0);
                INSERT INTO buses (id) VALUES (2);
                INSERT INTO dcas (id) VALUES (3);
                INSERT INTO bus_input_links (bus_id, from_port) VALUES (2, 1);
                INSERT INTO port_config VALUES (1, 'solo-safe', '1'), (1, 'solo', '1');
                INSERT INTO bus_config VALUES (2, 'solo-safe', '1'), (2, 'solo', '1');
                INSERT INTO dca_config VALUES (3, 'solo-safe', '1'), (3, 'solo', '1');
                INSERT INTO bus_input_link_config VALUES
                    (2, 1, 'solo-safe', '1'), (2, 1, 'solo', '1');
                INSERT INTO config VALUES
                    ('solo', '{"version":2}'),
                    ('midi-binding[0x1]', '{"version":4}'),
                    ('midi-binding[0x2]', '{"version":5}'),
                    ('midi-binding[0x3]', '{}');
                INSERT INTO session_config VALUES
                    (0, 'surface[0x1]', '{"version":1}'),
                    (0, 'surface[0x2]', '{"version":2}'),
                    (0, 'surface[0x3]', '{}');
            "#,
            )?;
        }

        drop(Db::open(&path)?);
        let c = OpenOptions::new().read_write().open(&path)?;
        for table in [
            "port_config",
            "bus_config",
            "dca_config",
            "bus_input_link_config",
        ] {
            let mut q = c.prepare(format!("SELECT key FROM {table} ORDER BY key"))?;
            assert_eq!(q.next::<String>()?.as_deref(), Some("solo"), "{table}");
            assert_eq!(q.next::<String>()?, None, "{table}");
        }

        for (table, prefix) in [("config", "midi-binding"), ("session_config", "surface")] {
            let mut q = c.prepare(format!(
                "SELECT key FROM {table} WHERE key LIKE '{prefix}[%' ORDER BY key"
            ))?;
            assert_eq!(q.next::<String>()?, Some(format!("{prefix}[0x2]")));
            assert_eq!(q.next::<String>()?, None);
        }

        let mut q = c.prepare("SELECT value FROM config WHERE key = 'solo'")?;
        assert_eq!(q.next::<String>()?.as_deref(), Some(r#"{"version":2}"#));
        drop(q);
        do_migrations(&c)?;
        Ok(())
    }

    /// **A freshly migrated database names no setting at all.** Both rows that
    /// used to be seeded here, solo and graph, were a bare version and nothing
    /// else, so each said what a missing row says while still carrying a
    /// version that could fall behind the build. Solo's fell behind and warned
    /// at every start; graph's would have gone dead in silence, since nothing
    /// warns for graph. The whole table is asserted rather than those two keys,
    /// so a third seed of the same shape has to answer this test.
    #[tokio::test]
    async fn a_freshly_migrated_database_names_no_setting() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");
        drop(Db::open(&path)?);

        let c = OpenOptions::new().read_write().open(&path)?;

        let mut q = c.prepare("SELECT key FROM config")?;
        assert_eq!(q.next::<String>()?, None);
        Ok(())
    }

    /// A desk migrated before the seed was dropped still carries it, and it is
    /// as unreadable there as it was here. Taken away rather than left to be
    /// refused at every start, since the load discards it either way.
    #[tokio::test]
    async fn a_solo_row_this_build_cannot_read_is_taken_away() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");
        drop(Db::open(&path)?);

        {
            let c = OpenOptions::new().read_write().open(&path)?;
            c.execute(
                r#"
                DELETE FROM migrations WHERE id = '2026-09-17-01-drop-unreadable-solo.sql';
                INSERT INTO config VALUES ('solo', '{"version":1}');
            "#,
            )?;
        }

        drop(Db::open(&path)?);

        let c = OpenOptions::new().read_write().open(&path)?;
        let mut q = c.prepare("SELECT value FROM config WHERE key = 'solo'")?;
        assert_eq!(q.next::<String>()?, None);
        Ok(())
    }

    /// The setting somebody actually made is not what the cleanup is about, so
    /// a readable row survives the same migration.
    #[tokio::test]
    async fn a_solo_setting_this_build_can_read_survives() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        {
            let db = Db::open(&path)?.without_default_desk();
            db.load().await?;
        }

        let kept = api::SoloConfig {
            insertion: Insertion::PreFader,
            exclusive: true,
            level_db: -6.0,
            sum: true,
            duck_db: -6.0,
        };

        let payload = json_value(&kept.encode().expect("listening configuration"));

        {
            let c = OpenOptions::new().read_write().open(&path)?;
            c.execute(format!(
                r#"
                DELETE FROM migrations WHERE id = '2026-09-17-01-drop-unreadable-solo.sql';
                INSERT INTO config VALUES ('solo', '{payload}');
            "#
            ))?;
        }

        drop(Db::open(&path)?);

        let db = Db::open(&path)?.without_default_desk();
        let config = db.load().await?;
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        assert_eq!(shared.shared().solo_config(), kept);
        Ok(())
    }

    /// A desk migrated while the graph seed was still written still carries it,
    /// and it is the same row saying nothing there. Taken away now rather than
    /// left to go dead the day the envelope moves, which for graph would happen
    /// without a warning of any kind.
    #[tokio::test]
    async fn a_graph_row_that_names_no_setting_is_taken_away() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");
        drop(Db::open(&path)?);

        {
            let c = OpenOptions::new().read_write().open(&path)?;
            c.execute(
                r#"
                DELETE FROM migrations WHERE id = '2026-09-17-02-drop-empty-graph.sql';
                INSERT INTO config VALUES ('graph', '{"version":1}');
            "#,
            )?;
        }

        drop(Db::open(&path)?);

        let c = OpenOptions::new().read_write().open(&path)?;
        let mut q = c.prepare("SELECT value FROM config WHERE key = 'graph'")?;
        assert_eq!(q.next::<String>()?, None);
        Ok(())
    }

    /// What is deleted is a row naming nothing, not a row at the wrong version:
    /// the graph envelope is still at version 1, so the version cannot tell the
    /// seed from a setting somebody made, and the setting survives.
    #[tokio::test]
    async fn a_graph_setting_survives_the_seed_being_dropped() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        {
            let db = Db::open(&path)?.without_default_desk();
            db.load().await?;
        }

        let kept = api::GraphConfig {
            quantum: Some(256),
            rate: Some(96_000),
            enforce: true,
            realtime: Some(true),
            backend: None,
            latency_compensation: None,
            async_outputs: true,
        };

        let payload = json_value(&kept.encode().expect("graph configuration"));

        {
            let c = OpenOptions::new().read_write().open(&path)?;
            c.execute(format!(
                r#"
                DELETE FROM migrations WHERE id = '2026-09-17-02-drop-empty-graph.sql';
                INSERT INTO config VALUES ('graph', '{payload}');
            "#
            ))?;
        }

        drop(Db::open(&path)?);

        let db = Db::open(&path)?.without_default_desk();
        let config = db.load().await?;
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))?;
        assert_eq!(shared.shared().graph_config(), kept);
        Ok(())
    }

    /// An empty database is built by the base schema alone.
    #[tokio::test]
    async fn an_empty_database_takes_only_the_base_schema() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        let db = Db::open(&path)?;
        drop(db);

        let c = OpenOptions::new().read_write().open(&path)?;

        for (table, columns) in [
            ("ports", 2),
            ("buses", 2),
            ("dcas", 1),
            ("port_plugins", 3),
            ("bus_plugins", 3),
            ("bus_input_links", 2),
            ("bus_output_links", 2),
            ("port_output_links", 2),
        ] {
            let mut q = c.prepare(format!("SELECT count(*) FROM pragma_table_info('{table}')"))?;
            assert_eq!(
                q.next::<i64>()?,
                Some(columns),
                "{table} is its identifier and nothing else"
            );
        }

        let mut q = c.prepare(
            "SELECT count(*) FROM pragma_table_info('bus_input_link_config') WHERE name = ?",
        )?;
        q.bind("value")?;
        assert_eq!(
            q.next::<i64>()?,
            Some(1),
            "the base schema declares bus_input_link_config.value"
        );

        let mut q = c.prepare(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'graph_links'",
        )?;
        assert_eq!(
            q.next::<i64>()?,
            Some(0),
            "the base schema declares no graph_links table"
        );

        let mut q = c.prepare("SELECT count(*) FROM pragma_table_info('tracks')")?;
        assert_eq!(
            q.next::<i64>()?,
            Some(7),
            "a lane is its tap and its feed, and no more"
        );

        for column in [
            "kind",
            "port_id",
            "bus_id",
            "feed_kind",
            "feed_port_id",
            "feed_bus_id",
        ] {
            let mut q =
                c.prepare("SELECT count(*) FROM pragma_table_info('tracks') WHERE name = ?")?;
            q.bind(column)?;
            assert_eq!(
                q.next::<i64>()?,
                Some(1),
                "the base schema declares tracks.{column}"
            );
        }

        let mut q =
            c.prepare("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?")?;
        q.bind("dcas")?;
        assert_eq!(q.next::<i64>()?, Some(1), "the base schema declares dcas");

        Ok(())
    }

    /// **A session that holds nothing is still a session.** Whether one exists
    /// is a row in `sessions`, and what it holds is rows in `session_config`, so
    /// the settings cannot answer the first question: a session that was never
    /// created reads back exactly as one that has had nothing stored for it.
    #[tokio::test]
    async fn a_session_that_holds_nothing_still_exists() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;

        let empty = SessionId::new(7);

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(&mut w, vec![Op::UpsertSession(empty)])?;
        }

        assert!(
            db.session_settings(empty).await?.is_empty(),
            "nothing was stored for it, so it holds nothing"
        );

        assert!(
            db.session_exists(empty).await?,
            "a session with no settings is still there"
        );

        assert!(
            !db.session_exists(SessionId::new(9)).await?,
            "a session nobody made is not there, and reads back the same way"
        );

        assert!(
            db.session_exists(SessionId::DEFAULT).await?,
            "the session the first migration seeds is always there"
        );

        Ok(())
    }

    /// Everything one session holds — what it *is* and what it is *showing* —
    /// in one keyspace and in a readable order.
    #[tokio::test]
    async fn session_settings_lists_both_halves_of_a_sessions_configuration() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;

        {
            let mut w = db.pool.clone().exclusive_all().await?;

            apply_ops(
                &mut w,
                vec![
                    Op::UpsertSessionConfig {
                        id: SessionId::DEFAULT,
                        key: api::ConfigField::Color.key(),
                        value: Value::from("#ff0000".to_owned()),
                    },
                    Op::UpsertSessionConfig {
                        id: SessionId::DEFAULT,
                        key: api::ConfigField::Layout.key(),
                        value: stored(r#"{"version":6}"#),
                    },
                    Op::UpsertSessionConfig {
                        id: SessionId::DEFAULT,
                        key: api::window_key(api::WindowId::new(0x1f)),
                        value: stored(r#"{"version":1}"#),
                    },
                    Op::UpsertSessionConfig {
                        id: SessionId::DEFAULT,
                        key: api::dock_key(api::ConfigField::Left),
                        value: stored("30.0"),
                    },
                    Op::UpsertSessionConfig {
                        id: SessionId::DEFAULT,
                        key: api::mix_key(api::MixId::new(2)),
                        value: stored(r#"{"version":4}"#),
                    },
                ],
            )?;
        }

        let rows = db
            .session_settings(SessionId::DEFAULT)
            .await?
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect::<Vec<_>>();

        assert_eq!(
            rows,
            vec![
                ("color".to_owned(), "\"#ff0000\"".to_owned()),
                ("dock.left".to_owned(), "30.0".to_owned()),
                ("layout".to_owned(), r#"{"version":6}"#.to_owned()),
                ("mix[0x2]".to_owned(), r#"{"version":4}"#.to_owned()),
                ("name".to_owned(), r#""default""#.to_owned()),
                ("text-color".to_owned(), "\"#00000000\"".to_owned()),
                ("window[0x1f]".to_owned(), r#"{"version":1}"#.to_owned()),
            ]
        );

        {
            let mut w = db.pool.clone().exclusive_all().await?;

            apply_ops(
                &mut w,
                vec![Op::UpsertSessionConfig {
                    id: SessionId::DEFAULT,
                    key: api::ConfigField::Level.key(),
                    value: Value::i64(7),
                }],
            )?;
        }

        let rows = db.session_settings(SessionId::DEFAULT).await?;

        assert!(
            rows.iter().any(|(key, value)| key.matches("level")
                && api::value_from_json(value).and_then(|v| v.to_i64()) == Some(7)),
            "a stored integer came back as something else: {rows:?}"
        );

        assert!(db.session_settings(SessionId::new(9)).await?.is_empty());

        Ok(())
    }

    /// A strip is a row and nothing else until something is keyed beside it, so
    /// what a bare row loads as is the whole of what a mixer nobody has touched
    /// holds. The links still carry columns, and theirs default in the schema.
    #[tokio::test]
    async fn a_bare_strip_loads_at_its_defaults() -> Result<()> {
        let path = memory_db();
        let db = Db::open(&path)?;

        {
            let c = OpenOptions::new().read_write().uri().open(&path)?;
            c.execute("INSERT INTO ports (id, direction) VALUES (1, 1)")?;
            c.execute("INSERT INTO ports (id, direction) VALUES (2, 2)")?;
            c.execute("INSERT INTO buses (id) VALUES (1)")?;
            c.execute("INSERT INTO bus_input_links (bus_id, from_port) VALUES (1, 1)")?;
            c.execute("INSERT INTO bus_output_links (bus_id, to_port) VALUES (1, 2)")?;
            c.execute("INSERT INTO port_output_links (from_port, to_port) VALUES (1, 2)")?;
        }

        let config = db.load().await?;

        let p = config
            .ports
            .iter()
            .find(|p| p.id == PortId::new(1))
            .expect("port persisted");

        assert_eq!(p.meter, api::MeterTaps::DEFAULT);
        assert_eq!(p.kind, Kind::Unknown);
        assert_eq!(p.trim, 1.0);
        assert_eq!(p.output_gain, api::DEFAULT_OUTPUT_GAIN);
        assert_eq!(p.balance, 0.0);
        assert_eq!(p.gain, 1.0);
        assert_eq!(p.order, 0);
        assert!(!p.mute && !p.solo && !p.analyze && !p.monitor);

        assert_eq!(config.buses[&BusId::new(1)].kind, Kind::Unknown);
        assert_eq!(config.buses[&BusId::new(1)].gain, 1.0);

        let bi = config.buses[&BusId::new(1)]
            .inputs
            .values()
            .next()
            .expect("input link persisted");

        assert_eq!(bi.meter, Insertion::Unknown);
        assert_eq!(bi.insertion, Insertion::Unknown);
        assert_eq!(bi.channels, ChannelMap::AUTO);
        assert_eq!(bi.balance, 0.0);
        assert!(!bi.analyze);

        let bo = config.buses[&BusId::new(1)]
            .outputs
            .values()
            .next()
            .expect("output link persisted");

        assert_eq!(bo.channels, ChannelMap::AUTO);

        assert_eq!(p.outputs[&PortId::new(2)].channels, ChannelMap::AUTO);
        assert_eq!(
            p.outputs[&PortId::new(2)].insertion.direct_out(),
            api::DIRECT_OUT_INSERTION
        );
        Ok(())
    }

    #[tokio::test]
    async fn port_roundtrips_through_sql() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertPort {
                        id: PortId::new(42),
                        direction: Direction::Input,
                    },
                    port_config(42, ConfigField::Name, Value::from("Test".to_owned())),
                    port_config(42, ConfigField::Channel, Value::from("FL".to_owned())),
                    port_config(
                        42,
                        ConfigField::TextColor,
                        Value::from("#aabbcc".to_owned()),
                    ),
                    port_config(42, ConfigField::Ord, Value::i64(3)),
                    port_config(42, ConfigField::Kind, Value::i64(Kind::Stereo.to_stored())),
                    port_config(42, ConfigField::Gain, Value::f64(0.5)),
                    port_config(42, ConfigField::Trim, Value::f64(2.0)),
                    port_config(
                        42,
                        ConfigField::Polarity,
                        Value::i64(i64::from(Polarity::FLAT.with(1, true).to_bits())),
                    ),
                    port_config(42, ConfigField::Balance, Value::f64(-0.5)),
                    port_config(42, ConfigField::Mute, Value::from(true)),
                    port_config(42, ConfigField::Analyze, Value::from(true)),
                    port_config(
                        42,
                        ConfigField::Meter,
                        api::MeterTaps::of([Insertion::PreFader, Insertion::PostFader])
                            .to_value()
                            .expect("meter taps are a value"),
                    ),
                ],
            )?;
        }

        let config = db.load().await?;
        let p = config
            .ports
            .iter()
            .find(|p| p.id == PortId::new(42))
            .expect("port persisted");

        assert_eq!(p.name, "Test");
        assert_eq!(p.direction, Direction::Input);
        assert_eq!(p.channel, Channel::FrontLeft);
        assert_eq!(p.style.text_color, "#aabbcc".parse().unwrap());
        assert_eq!(p.kind, Kind::Stereo);
        assert_eq!(p.order, 3);
        assert!(!p.polarity.inverted(0));
        assert!(p.polarity.inverted(1));
        assert!(p.mute);
        assert!(!p.solo);
        assert!(p.analyze);
        assert_eq!(
            p.meter,
            api::MeterTaps::of([Insertion::PreFader, Insertion::PostFader])
        );
        assert!((p.gain - 0.5).abs() < f32::EPSILON);
        assert!((p.trim - 2.0).abs() < f32::EPSILON);
        assert!((p.balance + 0.5).abs() < f32::EPSILON);
        Ok(())
    }

    /// **An output port's gain is a keyed row like any other**, and a port
    /// with no such row is at unity rather than at Rust's default for the
    /// type, which would be silence.
    #[tokio::test]
    async fn output_gain_roundtrips_and_a_missing_row_is_unity() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertPort {
                        id: PortId::new(7),
                        direction: Direction::Output,
                    },
                    port_config(7, ConfigField::Kind, Value::i64(Kind::Stereo.to_stored())),
                    port_config(7, ConfigField::OutputGain, Value::f64(0.5)),
                    Op::UpsertPort {
                        id: PortId::new(8),
                        direction: Direction::Output,
                    },
                    port_config(8, ConfigField::Kind, Value::i64(Kind::Stereo.to_stored())),
                ],
            )?;
        }

        let config = db.load().await?;

        let trimmed = config
            .ports
            .iter()
            .find(|p| p.id == PortId::new(7))
            .expect("trimmed output persisted");
        assert!((trimmed.output_gain - 0.5).abs() < f32::EPSILON);

        let untouched = config
            .ports
            .iter()
            .find(|p| p.id == PortId::new(8))
            .expect("untrimmed output persisted");
        assert_eq!(untouched.output_gain, api::DEFAULT_OUTPUT_GAIN);

        Ok(())
    }

    /// **An output's delay and its latency override are keyed rows**, and the
    /// override has three answers: a port with no row follows the desk, which
    /// is not the same as one that was told never to hand its latency back.
    #[tokio::test]
    async fn output_delay_and_latency_override_roundtrip() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertPort {
                        id: PortId::new(7),
                        direction: Direction::Output,
                    },
                    port_config(7, ConfigField::Kind, Value::i64(Kind::Stereo.to_stored())),
                    port_config(7, ConfigField::OutputDelay, Value::i64(180)),
                    port_config(7, ConfigField::AutoOutputDelay, Value::from(true)),
                    port_config(7, ConfigField::ReportLatency, Value::from(false)),
                    Op::UpsertPort {
                        id: PortId::new(8),
                        direction: Direction::Output,
                    },
                    port_config(8, ConfigField::Kind, Value::i64(Kind::Stereo.to_stored())),
                    port_config(8, ConfigField::OutputDelay, Value::i64(1_000_000)),
                ],
            )?;
        }

        let config = db.load().await?;
        let port = |id| {
            config
                .ports
                .iter()
                .find(|p| p.id == PortId::new(id))
                .expect("output persisted")
        };

        assert_eq!(port(7).output_delay, 180);
        assert!(port(7).auto_output_delay);
        assert!(port(7).to_shared().auto_output_delay);
        assert!(!port(8).auto_output_delay);
        assert_eq!(
            port_value(&port(7).to_shared(), ConfigField::AutoOutputDelay)
                .and_then(|v| v.as_bool()),
            Some(true)
        );
        assert_eq!(port(7).report_latency, Some(false));
        assert_eq!(port(8).output_delay, api::MAX_OUTPUT_DELAY_MS);
        assert_eq!(port(8).report_latency, None);

        let stored = |id| port_value(&port(id).to_shared(), ConfigField::ReportLatency);
        assert_eq!(stored(7).and_then(|v| v.as_bool()), Some(false));
        assert!(stored(8).is_none(), "following the desk wrote a row");

        Ok(())
    }

    /// **A disconnected strip comes back disconnected**, written the way any
    /// strip is written, and a strip with no row at all is connected.
    #[tokio::test]
    async fn a_strips_connected_switch_roundtrips() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertPort {
                        id: PortId::new(7),
                        direction: Direction::Input,
                    },
                    Op::UpsertPort {
                        id: PortId::new(8),
                        direction: Direction::Input,
                    },
                ],
            )?;
        }

        let config = db.load().await?;
        let mut ops = Vec::new();

        for port in &config.ports {
            assert!(port.connected, "a missing row is connected");
            let mut shared = port.to_shared();
            shared.connected = port.id != PortId::new(7);
            port_ops(&shared, &mut ops);
        }

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(&mut w, ops)?;
        }

        let config = db.load().await?;
        let port = |id| {
            config
                .ports
                .iter()
                .find(|p| p.id == PortId::new(id))
                .expect("strip persisted")
        };

        assert!(!port(7).connected);
        assert!(!port(7).to_shared().connected);
        assert!(port(8).connected);
        assert_eq!(
            port_value(&port(7).to_shared(), ConfigField::Connected).and_then(|v| v.as_bool()),
            Some(false)
        );

        Ok(())
    }

    /// **A strip's meter taps are written as the list of taps and read back as
    /// the same set**, for ports and buses alike.
    #[tokio::test]
    async fn meter_taps_roundtrip_through_the_writer() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(&mut w, vec![test_port(7), test_bus(8)])?;
        }

        let taps = api::MeterTaps::of([Insertion::PreFaderEffects, Insertion::PostFaderEffects]);
        let config = db.load().await?;
        let mut ops = Vec::new();

        for port in &config.ports {
            assert_eq!(port.meter, api::MeterTaps::DEFAULT, "a missing row");
            let mut shared = port.to_shared();
            shared.meter_taps = taps;
            port_ops(&shared, &mut ops);
        }

        for bus in config.buses.values() {
            let mut shared = bus.to_shared();
            shared.meter_taps = taps;
            bus_ops(&shared, &mut ops);
        }

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(&mut w, ops)?;
        }

        let config = db.load().await?;
        let port = config
            .ports
            .iter()
            .find(|p| p.id == PortId::new(7))
            .expect("strip persisted");
        assert_eq!(port.meter, taps);
        assert_eq!(port.to_shared().meter_taps, taps);
        assert_eq!(
            port_value(&port.to_shared(), ConfigField::Meter).and_then(|v| v.to_json()),
            Some(String::from(r#"["pre-fx","post-fx"]"#))
        );

        let bus = &config.buses[&BusId::new(8)];
        assert_eq!(bus.meter, taps);
        assert_eq!(bus.to_shared().meter_taps, taps);
        Ok(())
    }

    /// One keyed row against a port, which is how every fact about a strip is
    /// written now that the columns are gone.
    fn port_config(id: u64, field: ConfigField, value: Value) -> Op {
        Op::UpsertPortConfig {
            id: PortId::new(id),
            key: field.key(),
            value,
        }
    }

    /// The same against a bus.
    fn bus_config(id: u64, field: ConfigField, value: Value) -> Op {
        Op::UpsertBusConfig {
            id: BusId::new(id),
            key: field.key(),
            value,
        }
    }

    /// A minimal port row, for tests that only need a host to hang things off.
    /// A row *is* minimal now — everything else a strip has is keyed beside it.
    fn test_port(id: u64) -> Op {
        Op::UpsertPort {
            id: PortId::new(id),
            direction: Direction::Input,
        }
    }

    fn test_bus(id: u64) -> Op {
        Op::UpsertBus {
            id: BusId::new(id),
            signal: Signal::Audio,
        }
    }

    /// One row of a plugin's settings table, which holds both its parameters and
    /// where it stands in its chain.
    fn plugin_setting(host: ChainHost, id: u64, key: &str, value: Value) -> Op {
        Op::UpsertPluginSetting {
            host,
            id: PluginId::new(id),
            key: key.to_owned(),
            value,
        }
    }

    #[tokio::test]
    async fn plugins_roundtrip_on_both_kinds_of_host() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        let port_host = ChainHost::Port {
            id: PortId::new(10),
        };
        let bus_host = ChainHost::Bus { id: BusId::new(1) };

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    test_port(10),
                    test_bus(1),
                    Op::UpsertPlugin {
                        host: port_host,
                        id: PluginId::new(100),
                        kind: PluginKind::Eq,
                    },
                    plugin_setting(
                        port_host,
                        100,
                        "insertion",
                        Value::i64(Insertion::PreFader.to_stored()),
                    ),
                    plugin_setting(port_host, 100, "highpass.freq", Value::f64(120.0)),
                    plugin_setting(port_host, 100, "highpass.enabled", Value::from(true)),
                    Op::UpsertPlugin {
                        host: bus_host,
                        id: PluginId::new(200),
                        kind: PluginKind::Compressor,
                    },
                    plugin_setting(
                        bus_host,
                        200,
                        "insertion",
                        Value::i64(Insertion::PostFader.to_stored()),
                    ),
                    plugin_setting(bus_host, 200, "ord", Value::i64(3)),
                    plugin_setting(bus_host, 200, "enabled", Value::from(false)),
                ],
            )?;
        }

        let config = db.load().await?;

        let port_chain = &config.plugins[&port_host];
        assert_eq!(port_chain.len(), 1);
        assert_eq!(port_chain[0].kind, PluginKind::Eq);
        assert_eq!(port_chain[0].insertion, Insertion::PreFader);
        assert!(port_chain[0].enabled);

        let highpass_freq = "highpass.freq".parse::<ConfigKey>().unwrap();
        let highpass_enabled = "highpass.enabled".parse::<ConfigKey>().unwrap();
        assert_eq!(
            port_chain[0]
                .settings
                .get(&highpass_freq)
                .and_then(|v| v.as_f64()),
            Some(120.0)
        );
        assert_eq!(
            port_chain[0]
                .settings
                .get(&highpass_enabled)
                .and_then(|v| v.as_bool()),
            Some(true)
        );

        assert_eq!(port_chain[0].settings.len(), 2);

        let bus_chain = &config.plugins[&bus_host];
        assert_eq!(bus_chain.len(), 1);
        assert_eq!(bus_chain[0].kind, PluginKind::Compressor);
        assert_eq!(bus_chain[0].insertion, Insertion::PostFader);
        assert_eq!(bus_chain[0].order, 3);
        assert!(!bus_chain[0].enabled);
        assert!(bus_chain[0].settings.is_empty());

        Ok(())
    }

    /// **A key off an earlier plugin survives a round trip on both kinds of
    /// host**, what leaves it and one of its declared outputs alike, next to a
    /// strip key on another plugin, and moving a key back onto a strip takes
    /// the plugin one away rather than leaving both. A key whose source is gone
    /// or lacks the output named is dropped as the desk loads.
    #[tokio::test]
    async fn plugin_chain_keys_roundtrip() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        let port_host = ChainHost::Port {
            id: PortId::new(10),
        };
        let bus_host = ChainHost::Bus { id: BusId::new(5) };

        let plugin = |host: ChainHost, id: u64, order: i64, keys: Vec<PluginKey>| {
            vec![
                Op::UpsertPlugin {
                    host,
                    id: PluginId::new(id),
                    kind: PluginKind::Compressor,
                },
                plugin_setting(host, id, "ord", Value::i64(order)),
                Op::ReplacePluginKeys {
                    host,
                    id: PluginId::new(id),
                    keys,
                },
            ]
        };

        let heard = PluginKey::from_plugin(1, PluginId::new(100), ChannelMap::from_bits(0b1));
        let strip = PluginKey::new(1, PortId::new(20), Insertion::PreFader, ChannelMap::AUTO);
        let gone = PluginKey::from_plugin(1, PluginId::new(999), ChannelMap::AUTO);
        let bus_heard = PluginKey::from_plugin(1, PluginId::new(300), ChannelMap::AUTO);
        let fed = PluginKey::from_output(1, PluginId::new(100), 0, ChannelMap::from_bits(0b1));
        let lacking = PluginKey::from_output(1, PluginId::new(100), 2, ChannelMap::AUTO);

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            let mut ops = vec![test_port(10), test_port(20), test_bus(5)];
            ops.extend(plugin(port_host, 100, 0, Vec::new()));
            ops.extend(plugin(port_host, 101, 1, vec![heard]));
            ops.extend(plugin(port_host, 102, 2, vec![strip]));
            ops.extend(plugin(port_host, 103, 3, vec![gone]));
            ops.extend(plugin(port_host, 104, 4, vec![fed]));
            ops.extend(plugin(port_host, 105, 5, vec![lacking]));
            ops.extend(plugin(bus_host, 300, 0, Vec::new()));
            ops.extend(plugin(bus_host, 301, 1, vec![bus_heard]));
            apply_ops(&mut w, ops)?;
        }

        let config = db.load().await?;
        let chain = &config.plugins[&port_host];

        assert_eq!(chain[1].keys, vec![heard]);
        assert_eq!(chain[2].keys, vec![strip]);
        assert!(
            chain[3].keys.is_empty(),
            "a key off a removed plugin is dropped"
        );
        assert_eq!(chain[4].keys, vec![fed]);
        assert!(
            chain[5].keys.is_empty(),
            "a key off a missing output is dropped"
        );
        assert_eq!(config.plugins[&bus_host][1].keys, vec![bus_heard]);

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(&mut w, plugin(port_host, 101, 1, vec![strip]))?;
        }

        let config = db.load().await?;
        assert_eq!(config.plugins[&port_host][1].keys, vec![strip]);

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(&mut w, plugin(port_host, 101, 1, vec![heard]))?;
        }

        let config = db.load().await?;
        assert_eq!(config.plugins[&port_host][1].keys, vec![heard]);

        Ok(())
    }

    /// Which of a plugin's ports the chain runs through, everywhere its outputs
    /// are delivered, and everywhere its inputs read, survive a round trip --
    /// and a tap or a key that has been taken away goes with it rather than
    /// being left behind by an op that only ever writes.
    #[tokio::test]
    async fn plugin_ports_taps_and_keys_roundtrip() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        let host = ChainHost::Port {
            id: PortId::new(10),
        };

        let plugin = |outputs: i64, taps: Vec<PluginTap>, keys: Vec<PluginKey>| {
            vec![
                Op::UpsertPlugin {
                    host,
                    id: PluginId::new(100),
                    kind: PluginKind::Reverb,
                },
                plugin_setting(host, 100, "chain-out", Value::i64(outputs)),
                Op::ReplacePluginTaps {
                    host,
                    id: PluginId::new(100),
                    taps,
                },
                Op::ReplacePluginKeys {
                    host,
                    id: PluginId::new(100),
                    keys,
                },
            ]
        };

        let dry = PluginTap::to_port(1, PortId::new(20), ChannelMap::AUTO);
        let wet = PluginTap::to_port(2, PortId::new(21), ChannelMap::from_bits(0b11));
        let key = PluginKey::new(0, PortId::new(20), Insertion::PreFader, ChannelMap::AUTO);

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            let mut ops = vec![test_port(10), test_port(20), test_port(21)];
            ops.extend(plugin(0b101, vec![dry, wet], vec![key]));
            apply_ops(&mut w, ops)?;
        }

        let config = db.load().await?;
        let stored = &config.plugins[&host][0];

        assert_eq!(stored.ports.outputs, 0b101);

        let mut taps = stored.taps.clone();
        taps.sort_by_key(|tap| tap.output);
        assert_eq!(taps, vec![dry, wet]);
        assert_eq!(stored.keys, vec![key]);

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(&mut w, plugin(0b1, vec![wet], Vec::new()))?;
        }

        let config = db.load().await?;
        let stored = &config.plugins[&host][0];

        assert_eq!(stored.ports.outputs, 0b1);
        assert_eq!(stored.taps, vec![wet]);
        assert!(stored.keys.is_empty());

        Ok(())
    }

    #[tokio::test]
    async fn removing_a_plugin_takes_its_settings_with_it() -> Result<()> {
        let path = memory_db();
        let db = Db::open(&path)?;

        let host = ChainHost::Port {
            id: PortId::new(10),
        };

        let settings = || -> Result<i64> {
            let c = OpenOptions::new().read_write().uri().open(&path)?;
            let mut q = c.prepare("SELECT COUNT(*) FROM port_plugin_config")?;
            Ok(q.next::<i64>()?.unwrap_or(0))
        };

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    test_port(10),
                    Op::UpsertPlugin {
                        host,
                        id: PluginId::new(100),
                        kind: PluginKind::Expander,
                    },
                    Op::UpsertPluginSetting {
                        host,
                        id: PluginId::new(100),
                        key: "threshold".to_owned(),
                        value: Value::f64(-30.0),
                    },
                ],
            )?;
        }

        assert_eq!(settings()?, 1);

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![Op::RemovePlugin {
                    host,
                    id: PluginId::new(100),
                }],
            )?;
        }

        assert_eq!(settings()?, 0);
        assert!(db.load().await?.plugins.is_empty());

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertPlugin {
                        host,
                        id: PluginId::new(101),
                        kind: PluginKind::Eq,
                    },
                    Op::UpsertPluginSetting {
                        host,
                        id: PluginId::new(101),
                        key: "output.gain".to_owned(),
                        value: Value::f64(3.0),
                    },
                    Op::RemovePort(PortId::new(10)),
                ],
            )?;
        }

        assert_eq!(settings()?, 0);
        assert!(db.load().await?.plugins.is_empty());

        Ok(())
    }

    #[tokio::test]
    async fn a_plugin_of_an_unknown_kind_is_skipped_rather_than_failing_the_load() -> Result<()> {
        let path = memory_db();
        let db = Db::open(&path)?;

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(&mut w, vec![test_port(10)])?;
        }

        {
            let c = OpenOptions::new().read_write().uri().open(&path)?;
            c.execute(
                "INSERT INTO port_plugins (id, port_id, kind) VALUES (7, 10, 'builtin:no-such-plugin')",
            )?;
        }

        let config = db.load().await?;
        assert_eq!(config.ports.len(), 1);
        assert!(config.plugins.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn bus_state_roundtrips() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    test_bus(1),
                    bus_config(1, ConfigField::Gain, Value::f64(0.25)),
                    bus_config(1, ConfigField::Mute, Value::from(true)),
                    bus_config(
                        1,
                        ConfigField::Meter,
                        api::MeterTaps::single(Insertion::PreFader)
                            .to_value()
                            .expect("meter taps are a value"),
                    ),
                    bus_config(1, ConfigField::Analyze, Value::from(true)),
                    test_bus(2),
                    bus_config(
                        2,
                        ConfigField::Meter,
                        Value::i64(Insertion::PreFader.to_stored()),
                    ),
                ],
            )?;
        }

        let config = db.load().await?;
        let bus = &config.buses[&BusId::new(1)];

        assert!((bus.gain - 0.25).abs() < f32::EPSILON);
        assert!(bus.mute);
        assert!(!bus.solo);
        assert_eq!(bus.meter, api::MeterTaps::single(Insertion::PreFader));
        assert!(bus.analyze);

        let older = &config.buses[&BusId::new(2)];
        assert_eq!(
            older.meter,
            api::MeterTaps::DEFAULT,
            "the single integer tap an earlier desk stored is dropped"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_graph_link_row_round_trips() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = api::GraphLinkConfig {
            target: api::LinkTarget::Node {
                layout: api::Layout::From { channel: 2 },
            },
            direction: Direction::Input,
            rule: Rule::equals("node.name", "interface"),
            enabled: false,
            exclusive: true,
        };

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    test_port(10),
                    Op::UpsertPortConfig {
                        id: PortId::new(10),
                        key: api::graph_link_key(GraphLinkId::new(1)),
                        value: config.encode().expect("a link encodes"),
                    },
                ],
            )?;
        }

        let loaded = db.load().await?;
        let [link] = loaded.graph_links.as_slice() else {
            panic!("one link: {:?}", loaded.graph_links);
        };
        assert_eq!(link.target, config.target);
        assert_eq!(link.rule, config.rule);
        assert!(!link.enabled);
        assert!(link.exclusive);
        Ok(())
    }

    #[tokio::test]
    async fn deleting_a_port_cascades_to_dependents() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(
                &mut w,
                vec![
                    test_bus(1),
                    test_port(10),
                    test_port(20),
                    Op::UpsertBusInput {
                        bus_id: BusId::new(1),
                        from: PortId::new(10),
                    },
                    Op::UpsertBusOutput {
                        bus_id: BusId::new(1),
                        to: PortId::new(20),
                    },
                    Op::UpsertDca { id: DcaId::new(5) },
                    Op::AssignDcaTarget {
                        dca_id: DcaId::new(5),
                        target: DcaTarget::Port {
                            id: PortId::new(10),
                        },
                        assigned: true,
                    },
                    Op::UpsertPortConfig {
                        id: PortId::new(10),
                        key: api::graph_link_key(GraphLinkId::new(1)),
                        value: api::GraphLinkConfig {
                            target: api::LinkTarget::Port { channel: 0 },
                            direction: Direction::Input,
                            rule: Rule::equals("node.name", "node"),
                            enabled: true,
                            exclusive: false,
                        }
                        .encode()
                        .expect("a link encodes"),
                    },
                    Op::UpsertPortOutput {
                        from: PortId::new(10),
                        to: PortId::new(20),
                    },
                ],
            )?;
        }

        let config = db.load().await?;
        assert_eq!(config.buses[&BusId::new(1)].inputs.len(), 1);
        assert_eq!(config.buses[&BusId::new(1)].outputs.len(), 1);
        assert_eq!(config.dcas[&DcaId::new(5)].targets.len(), 1);
        assert_eq!(config.graph_links.len(), 1);

        fn direct(config: &Config) -> usize {
            config.ports.iter().map(|p| p.outputs.len()).sum()
        }

        assert_eq!(direct(&config), 1);

        {
            let mut w = db.pool.clone().exclusive_all().await?;
            apply_ops(&mut w, vec![Op::RemovePort(PortId::new(10))])?;
        }

        let config = db.load().await?;
        assert!(
            config.buses[&BusId::new(1)].inputs.is_empty(),
            "bus input link cascaded"
        );
        assert_eq!(
            config.buses[&BusId::new(1)].outputs.len(),
            1,
            "the unrelated destination remains"
        );
        assert!(
            config.dcas[&DcaId::new(5)].targets.is_empty(),
            "dca assignment cascaded"
        );
        assert!(config.graph_links.is_empty(), "graph link cascaded");
        assert_eq!(direct(&config), 0, "direct out cascaded");
        assert_eq!(config.ports.len(), 1, "the unrelated port remains");
        assert_eq!(config.buses.len(), 1, "the bus remains");

        Ok(())
    }
}
