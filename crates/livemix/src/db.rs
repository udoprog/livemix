//! Persistence for the mixer configuration.
//!
//! The configuration lives in a small SQLite database accessed through a
//! [`sqll::Pool`]. State is written incrementally as change events arrive from
//! the shared client rather than rewriting the whole file, and read back once at
//! startup (see [`Db::load`]).
//!
//! Writing is two steps and not one. [`Db::drain`] takes what the client has to
//! say into [`Pending`] as *identities*, on every wake and without touching the
//! database; [`Db::flush`] resolves those identities against shared state and
//! writes the lot as one transaction, at most once a second. That is what makes
//! a drag a row rather than a row per pointer event: a key dirtied sixty times
//! is one entry, and what it is worth writing is read at the deadline rather
//! than carried from each move on the way there.

// **The lint is `sqll`'s, and the fix it offers is the text already there.**
// The derive builds `Read` and `Write` from their own fields and hands back the
// declaration's span, so every statement in them reads as a redundant field
// name — eighty-seven across the two. A derive's output is a sibling item, so
// an `allow` on the struct does not reach it and this has to be the module's.
//
// Not noise that can be lived beside: eight real warnings sat in `web`
// unnoticed until somebody looked past these. The cost is that a genuine one
// written by hand in here would be missed too, which is the smaller loss.
#![allow(clippy::redundant_field_names)]
// A `TypedStatement<Params, Row>` names the parameters and the columns of the
// query it sits above, so what clippy reads as a complex type is the row shape
// stated where the SQL that produces it is. Aliasing each one would move the
// shape away from the query and leave two things to keep in step.
#![allow(clippy::type_complexity)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::mem;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api::{
    BusId, ChainHost, Channel, ChannelMap, ConfigField, ConfigKey, DcaId, DcaTarget, Direction,
    GraphLinkId, Insertion, Kind, MidiMeter, PluginId, PluginKind, PluginTap, Polarity, PortId,
    RecordingId, SessionId, Sidechain, Signal, SnippetId, Style, TrackId, TrackTarget, Value,
    ValueExt,
};
use parking_lot::Mutex;
use rust_embed::RustEmbed;
use sqll::{OpenOptions, Pool, PoolBuilder, Statements, TypedStatement};

use crate::SharedClient;
use crate::config::{
    Bus, BusInput, BusOutput, Config, Dca, GraphLink, Plugin, Port, Session, Snippet, Track,
};
use crate::shared::{ClientEvent, PortOutput, SharedState};

/// Bootstraps the bookkeeping table that records which migrations have run. Run
/// first, before any migration; `IF NOT EXISTS` keeps it idempotent.
const MIGRATIONS_INIT: &str = r#"
CREATE TABLE IF NOT EXISTS migrations (
    id         TEXT PRIMARY KEY,
    applied_at INTEGER NOT NULL
);
"#;

/// The migration files embedded from `crates/livemix/migrations`, each a plain
/// `.sql` script. They are applied in ascending filename order, so new
/// migrations must sort after every existing one (the `YYYY-MM-DD-NN-` prefix
/// convention takes care of this).
#[derive(RustEmbed)]
#[folder = "migrations"]
struct Migrations;

/// Kind discriminant for which strip a row names, stored in `dca_targets.kind`
/// and in `tracks.kind`.
///
/// The numbering is wider than the two values written today because it outlived
/// the `control_targets` table it was shared with. It is left alone rather than
/// closed up: the values are on disk, and renumbering them would silently point
/// every stored row at the wrong kind.
///
/// Shared by both tables rather than numbered again for tracks, because both are
/// answering the same question — which strip — and two numberings would be two
/// things to keep in step for no gain.
const TARGET_PORT: i64 = 0;
/// A bus. Uses the `bus_id` column, with the port column left null.
const TARGET_BUS: i64 = 2;

/// One strip a row names, as the discriminant and the two nullable keys.
///
/// **Which is not simply the discriminant**, because `TARGET_PORT` is zero: a
/// row naming nothing and a row naming a port carry the same kind, and what
/// tells them apart is that both keys are null. Written once because a track now
/// names two strips — where it taps and where it feeds — and two copies of that
/// subtlety is one of them eventually reading a lane with no feed as a lane
/// feeding port zero.
fn track_target(target: Option<TrackTarget>) -> (i64, Option<PortId>, Option<BusId>) {
    match target {
        Some(TrackTarget::Port { id }) => (TARGET_PORT, Some(id), None),
        Some(TrackTarget::Bus { id }) => (TARGET_BUS, None, Some(id)),
        None => (0, None, None),
    }
}

/// The other way round, and the same subtlety: the key decides, not the kind.
///
/// A kind this build has no variant for reads as naming nothing rather than
/// failing the load, which is the forgiveness every other sentinel here is given.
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
    // One application-level setting, for the one caller that wants a single row
    // rather than the lot: see [`server_config`].
    #[sql = "SELECT value FROM config WHERE key = ?1"]
    select_config_payload: TypedStatement<(ConfigKey,), (String,)>,
    // Keyed like every other keyed table here, so a row whose key this build has
    // no `ConfigField` for does not parse and is skipped rather than loaded as
    // something nothing can read.
    #[sql = "SELECT key, value FROM cache"]
    select_cache: TypedStatement<(), (ConfigKey, Vec<u8>)>,
    #[sql = "SELECT id FROM sessions"]
    select_sessions: TypedStatement<(), (SessionId,)>,
    // **What a session is and what it is showing, in one table.** Which of the
    // two a row is, is decided by its key and by nothing else: `name`, `color`
    // and `text-color` (`ConfigField::SESSION`) are what a session *is*, and
    // everything else — `layout`, `window[0x1f]`, `dock.left` — is what it
    // shows. Read as text, because a payload is a JSON document this side never
    // looks inside and a keyed value is JSON too; see `session_value`.
    #[sql = "SELECT session_id, key, value FROM session_config"]
    select_session_config: TypedStatement<(), (SessionId, ConfigKey, String)>,
    // Everything one session holds, in the order it reads best.
    //
    // Since the workspace became a row per window and a row per dock there are
    // as many rows as there are things on screen, against keys like
    // `window[0x1f]` that only mean something beside each other — which is what
    // made answering "what is this session set to" worth a statement of its
    // own.
    #[sql = "SELECT key, value FROM session_config WHERE session_id = ?1 ORDER BY 1"]
    select_session_settings: TypedStatement<(SessionId,), (ConfigKey, String)>,
    // **A port is an identifier, a side of the graph, and what it carries.**
    // Everything else it is comes out of `port_config` below, keyed; see the
    // schema for why those three are not.
    #[sql = "SELECT id, direction, signal FROM ports"]
    select_ports: TypedStatement<(), (PortId, Direction, Signal)>,
    #[sql = "SELECT port_id, key, value FROM port_config"]
    select_port_config: TypedStatement<(), (PortId, ConfigKey, String)>,
    #[sql = "SELECT id, signal FROM buses"]
    select_buses: TypedStatement<(), (BusId, Signal)>,
    #[sql = "SELECT bus_id, key, value FROM bus_config"]
    select_bus_config: TypedStatement<(), (BusId, ConfigKey, String)>,
    // **A link is the two things it joins**; everything else it is comes out of
    // the keyed table beside it, in a pass of its own. See the schema.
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

    // Plugins live in one pair of tables per host kind. The two pairs are
    // deliberately identical in shape and kept adjacent, so that anything true
    // of one is visibly true of the other.
    //
    // `kind` is read as text and parsed by the loader rather than by a column
    // decoder: a plugin whose kind we do not recognize has to be skipped, and a
    // decoder can only fail the whole query.
    // **A plugin row is its chain and its kind.** Where it stands in that chain
    // comes out of the settings table below, keyed; see the schema.
    #[sql = "SELECT id, port_id, kind FROM port_plugins"]
    select_port_plugins: TypedStatement<(), (PluginId, PortId, String)>,
    #[sql = "SELECT plugin_id, source_port, insertion, channels FROM port_plugin_sidechains"]
    select_port_plugin_sidechains: TypedStatement<(), (PluginId, PortId, Insertion, ChannelMap)>,
    #[sql = "SELECT plugin_id, output, to_port, channels FROM port_plugin_taps"]
    select_port_plugin_taps: TypedStatement<(), (PluginId, i64, PortId, ChannelMap)>,
    #[sql = "SELECT plugin_id, key, value FROM port_plugin_config"]
    select_port_plugin_config: TypedStatement<(), (PluginId, String, String)>,

    #[sql = "SELECT id, bus_id, kind FROM bus_plugins"]
    select_bus_plugins: TypedStatement<(), (PluginId, BusId, String)>,
    #[sql = "SELECT plugin_id, source_port, insertion, channels FROM bus_plugin_sidechains"]
    select_bus_plugin_sidechains: TypedStatement<(), (PluginId, PortId, Insertion, ChannelMap)>,
    #[sql = "SELECT plugin_id, output, to_port, channels FROM bus_plugin_taps"]
    select_bus_plugin_taps: TypedStatement<(), (PluginId, i64, PortId, ChannelMap)>,
    #[sql = "SELECT plugin_id, key, value FROM bus_plugin_config"]
    select_bus_plugin_config: TypedStatement<(), (PluginId, String, String)>,

    // Recording tracks. `kind` with two nullable columns is how a strip is named
    // here, exactly as `dca_targets` names one, so it is read the same way: as
    // the discriminant and both columns, resolved by the loader rather than by a
    // column decoder, since a row naming neither is a row to skip and a decoder
    // could only fail the whole query.
    // The feed's three columns are read exactly the same way and for the same
    // reason: a lane whose feed names neither table has no feed, which is the
    // ordinary state and not an error.
    // **A lane's row is its two targets.** Everything else it is comes out of
    // `track_config` below, keyed; see the schema for why the targets are the
    // exception.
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
    select_snippet_config: TypedStatement<(), (SnippetId, ConfigKey, String)>,
    #[sql = "SELECT id FROM recordings"]
    select_recordings: TypedStatement<(), (RecordingId,)>,
    #[sql = "SELECT recording_id, key, value FROM recording_config"]
    select_recording_config: TypedStatement<(), (RecordingId, ConfigKey, String)>,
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
    // A batch is one transaction, so a second's worth of coalesced changes is
    // either all there on the next start or none of it is. Prepared like every
    // other statement here rather than run as text: this pair runs on every
    // write, and it is also the only way to reach the connection from a batch —
    // an `ExclusiveGuard` hands out these statements and nothing else.
    #[sql = "BEGIN"]
    begin: TypedStatement<(), ()>,
    #[sql = "COMMIT"]
    commit: TypedStatement<(), ()>,
    #[sql = "ROLLBACK"]
    rollback: TypedStatement<(), ()>,

    #[sql = "INSERT INTO config (key, value) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(key) DO UPDATE SET value = excluded.value"]
    upsert_config: TypedStatement<(ConfigKey, String), ()>,

    #[sql = "INSERT INTO cache (key, value) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(key) DO UPDATE SET value = excluded.value"]
    upsert_cache: TypedStatement<(ConfigKey, Vec<u8>), ()>,

    // A session row is nothing but its identifier, so an insert has nothing to
    // update: it either already exists or it does not.
    #[sql = "INSERT INTO sessions (id) VALUES (?) ON CONFLICT(id) DO NOTHING"]
    upsert_session: TypedStatement<(SessionId,), ()>,
    #[sql = "DELETE FROM sessions WHERE id = ?"]
    delete_session: TypedStatement<(SessionId,), ()>,
    // **One statement for both halves of the table**, because both write JSON
    // into one column: what a session *is* arrives as a `Value` and is
    // rendered on the way in, and what it is *showing* is already a document
    // and goes in verbatim. Two statements over the same row would be two
    // spellings of one write.
    #[sql = "INSERT INTO session_config (session_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(session_id, key) DO UPDATE SET value = excluded.value"]
    upsert_session_config: TypedStatement<(SessionId, ConfigKey, String), ()>,
    #[sql = "DELETE FROM config WHERE key = ?"]
    delete_config: TypedStatement<(ConfigKey,), ()>,
    #[sql = "DELETE FROM session_config WHERE session_id = ? AND key = ?"]
    delete_session_setting: TypedStatement<(SessionId, ConfigKey), ()>,

    #[sql = "INSERT INTO ports (id, direction, signal) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET direction = excluded.direction,"]
    #[sql = "signal = excluded.signal"]
    upsert_port: TypedStatement<(PortId, Direction, Signal), ()>,
    #[sql = "DELETE FROM ports WHERE id = ?"]
    delete_port: TypedStatement<(PortId,), ()>,

    #[sql = "INSERT INTO port_config (port_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(port_id, key) DO UPDATE SET value = excluded.value"]
    upsert_port_config: TypedStatement<(PortId, ConfigKey, String), ()>,

    // A bus's row is its identifier. `DO NOTHING` rather than an update, because
    // there is nothing left in the row to update: what a bus *is* is every one
    // of the keyed rows beside it.
    #[sql = "INSERT INTO buses (id, signal) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET signal = excluded.signal"]
    upsert_bus: TypedStatement<(BusId, Signal), ()>,

    #[sql = "INSERT INTO bus_config (bus_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(bus_id, key) DO UPDATE SET value = excluded.value"]
    upsert_bus_config: TypedStatement<(BusId, ConfigKey, String), ()>,
    #[sql = "DELETE FROM buses WHERE id = ?"]
    delete_bus: TypedStatement<(BusId,), ()>,
    #[sql = "DELETE FROM bus_input_links WHERE bus_id = ?"]
    delete_bus_input_links_for_bus: TypedStatement<(BusId,), ()>,
    #[sql = "DELETE FROM bus_output_links WHERE bus_id = ?"]
    delete_bus_output_links_for_bus: TypedStatement<(BusId,), ()>,

    // The link itself is the pair, so an insert has nothing to update: what a
    // link *is* is every keyed row beside it.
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

    // A direct out: the bus output link above with the bus taken out, which is
    // the whole of what one is. Unlike a bus's own destination it carries a tap,
    // because it is taken off a strip rather than off a finished mix; see
    // `api::DIRECT_OUT_INSERTION`.
    #[sql = "INSERT INTO port_output_links (from_port, to_port) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(from_port, to_port) DO NOTHING"]
    upsert_port_output_link: TypedStatement<(PortId, PortId), ()>,
    #[sql = "INSERT INTO port_output_link_config (from_port, to_port, key, value) VALUES (?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(from_port, to_port, key) DO UPDATE SET value = excluded.value"]
    upsert_port_output_link_config: TypedStatement<(PortId, PortId, ConfigKey, String), ()>,

    // A DCA carries no signal, so its row is nothing but a fader: no kind, no
    // meter, no analyzer.
    #[sql = "INSERT INTO dcas (id) VALUES (?) ON CONFLICT(id) DO NOTHING"]
    upsert_dca: TypedStatement<(DcaId,), ()>,
    #[sql = "INSERT INTO dca_config (dca_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(dca_id, key) DO UPDATE SET value = excluded.value"]
    upsert_dca_config: TypedStatement<(DcaId, ConfigKey, String), ()>,
    #[sql = "DELETE FROM dcas WHERE id = ?"]
    delete_dca: TypedStatement<(DcaId,), ()>,

    // `kind` carries the discriminants above. An assignment is stated rather
    // than toggled, so the write is a delete followed by an insert when it is
    // on, which is also what makes assigning something already assigned cost
    // nothing.
    #[sql = "INSERT INTO dca_targets (dca_id, kind, port_id, bus_id) VALUES (?, ?, ?, ?)"]
    insert_dca_target: TypedStatement<(DcaId, i64, Option<PortId>, Option<BusId>), ()>,
    #[sql = "DELETE FROM dca_targets WHERE dca_id = ? AND kind = 0 AND port_id = ?"]
    delete_dca_port_target: TypedStatement<(DcaId, PortId), ()>,
    #[sql = "DELETE FROM dca_targets WHERE dca_id = ? AND kind = 2 AND bus_id = ?"]
    delete_dca_bus_target: TypedStatement<(DcaId, BusId), ()>,

    // One keyed row of a port's, which is the only kind that is ever removed
    // on its own: a graph link is a row somebody made and can take back, where
    // every other key a port has is a setting that is written rather than
    // deleted.
    #[sql = "DELETE FROM port_config WHERE port_id = ? AND key = ?"]
    delete_port_config: TypedStatement<(PortId, ConfigKey), ()>,

    // See the read statements: one pair of tables per host kind, identical in
    // shape. A plugin's settings go with it through the foreign key's cascade,
    // so there is no statement that deletes them on their own.
    #[sql = "INSERT INTO port_plugins (id, port_id, kind) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET port_id = excluded.port_id, kind = excluded.kind"]
    upsert_port_plugin: TypedStatement<(PluginId, PortId, PluginKind), ()>,
    #[sql = "DELETE FROM port_plugins WHERE id = ?"]
    delete_port_plugin: TypedStatement<(PluginId,), ()>,
    // A plugin's taps are written as a set: the drain restates the whole plugin,
    // and diffing a handful of rows against what is already there would be more
    // bookkeeping than rewriting them costs.
    #[sql = "INSERT INTO port_plugin_taps (plugin_id, output, to_port, channels)"]
    #[sql = "VALUES (?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, output, to_port) DO UPDATE SET channels = excluded.channels"]
    upsert_port_plugin_tap: TypedStatement<(PluginId, i64, PortId, ChannelMap), ()>,
    #[sql = "DELETE FROM port_plugin_taps WHERE plugin_id = ?"]
    delete_port_plugin_taps: TypedStatement<(PluginId,), ()>,
    // A link is made and broken rather than written to, so unkeying is a delete
    // and not a row saying "none".
    #[sql = "INSERT INTO port_plugin_sidechains (plugin_id, source_port, insertion, channels)"]
    #[sql = "VALUES (?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id) DO UPDATE SET source_port = excluded.source_port,"]
    #[sql = "insertion = excluded.insertion, channels = excluded.channels"]
    upsert_port_plugin_sidechain: TypedStatement<(PluginId, PortId, Insertion, ChannelMap), ()>,
    #[sql = "DELETE FROM port_plugin_sidechains WHERE plugin_id = ?"]
    delete_port_plugin_sidechain: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO port_plugin_config (plugin_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, key) DO UPDATE SET value = excluded.value"]
    upsert_port_plugin_setting: TypedStatement<(PluginId, String, String), ()>,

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
    #[sql = "INSERT INTO bus_plugin_sidechains (plugin_id, source_port, insertion, channels)"]
    #[sql = "VALUES (?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id) DO UPDATE SET source_port = excluded.source_port,"]
    #[sql = "insertion = excluded.insertion, channels = excluded.channels"]
    upsert_bus_plugin_sidechain: TypedStatement<(PluginId, PortId, Insertion, ChannelMap), ()>,
    #[sql = "DELETE FROM bus_plugin_sidechains WHERE plugin_id = ?"]
    delete_bus_plugin_sidechain: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO bus_plugin_config (plugin_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, key) DO UPDATE SET value = excluded.value"]
    upsert_bus_plugin_setting: TypedStatement<(PluginId, String, String), ()>,

    // Recording tracks. `kind` carries the same discriminants `dca_targets`
    // does, for the same reason and read the same way.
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
    // The snippets go with it through the schema's cascade, so there is no
    // statement that deletes them on their own. Their *files* do not, and are
    // reaped separately; see `crate::tracks`.
    #[sql = "DELETE FROM tracks WHERE id = ?"]
    delete_track: TypedStatement<(TrackId,), ()>,

    // The two rows a take names, and nothing else: where it sits and what it
    // plays are keyed rows beside it.
    //
    // Both *are* updated, unlike the file a recording names: a take may be moved
    // between lanes, and a copy names the same recording as its original, so
    // which lane and which recording are part of what an edit writes.
    #[sql = "INSERT INTO snippets (id, track_id, recording_id) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET track_id = excluded.track_id,"]
    #[sql = "recording_id = excluded.recording_id"]
    upsert_snippet: TypedStatement<(SnippetId, TrackId, RecordingId), ()>,
    #[sql = "INSERT INTO snippet_config (snippet_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(snippet_id, key) DO UPDATE SET value = excluded.value"]
    upsert_snippet_config: TypedStatement<(SnippetId, ConfigKey, String), ()>,
    // The keyed rows go with it through the schema's cascade.
    #[sql = "DELETE FROM snippets WHERE id = ?"]
    delete_snippet: TypedStatement<(SnippetId,), ()>,
    // An identifier and nothing else: the file and what it holds are keyed rows
    // beside it. There is nothing to update, so the conflict clause is a
    // no-op — the row is stated by the same pass that states its keys, and a
    // recording is named a moment after it is created because the name is built
    // from the identifier this row hands out.
    #[sql = "INSERT INTO recordings (id) VALUES (?) ON CONFLICT(id) DO NOTHING"]
    upsert_recording: TypedStatement<(RecordingId,), ()>,
    #[sql = "INSERT INTO recording_config (recording_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(recording_id, key) DO UPDATE SET value = excluded.value"]
    upsert_recording_config: TypedStatement<(RecordingId, ConfigKey, String), ()>,
    // The keyed rows go with it through the schema's cascade.
    #[sql = "DELETE FROM recordings WHERE id = ?"]
    delete_recording: TypedStatement<(RecordingId,), ()>,
}

/// A single persisted change, produced by draining client events and applied to
/// the write connection in one batch.
enum Op {
    UpsertConfig {
        key: ConfigKey,
        value: Value,
    },
    /// One row of the `cache` table: something worked out that is worth not
    /// working out again. What the value *is* depends on the key; see
    /// [`api::ConfigField::CACHE`].
    UpsertCache {
        key: ConfigKey,
        value: Vec<u8>,
    },
    UpsertSession(SessionId),
    /// One of a session's configuration values: its name or a colour. Keyed
    /// exactly as a port's or a bus's is.
    UpsertSessionConfig {
        id: SessionId,
        key: ConfigKey,
        value: Value,
    },
    /// One of a session's application-level JSON settings.
    /// A setting that is gone rather than changed: a window nothing can open
    /// again, whose row would otherwise be read back on the next join.
    RemoveConfig {
        key: ConfigKey,
    },
    RemoveSessionSetting {
        id: SessionId,
        key: ConfigKey,
    },
    RemoveSession(SessionId),
    /// A port's row: its identifier, the side of the graph it is on, and what
    /// it carries. What it *is* rides `UpsertPortConfig` beside it, one op per
    /// key; see [`api::ConfigField::PORT_ROW`].
    UpsertPort {
        id: PortId,
        direction: Direction,
        signal: Signal,
    },
    /// One of a port's configuration values. Keyed rather than columned, so
    /// adding a setting adds no variant here.
    UpsertPortConfig {
        id: PortId,
        key: ConfigKey,
        value: Value,
    },
    RemovePort(PortId),
    /// A bus's row: its identifier and what it carries; see [`Op::UpsertPort`].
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
    /// A DCA's row, which is nothing but its identifier.
    UpsertDca {
        id: DcaId,
    },
    UpsertDcaConfig {
        id: DcaId,
        key: ConfigKey,
        value: Value,
    },
    RemoveDca(DcaId),
    /// Membership stated rather than toggled, so applying it twice writes the
    /// same row twice and leaves the same one row behind.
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
    /// One keyed row of a port's, taken back.
    ///
    /// The only key that is ever removed on its own: a graph link is a row
    /// somebody made and can unmake, where every other key a port has is a
    /// setting that is written rather than deleted.
    RemovePortConfig {
        id: PortId,
        key: ConfigKey,
    },
    /// The host decides which table the row goes in; the statement it is
    /// executed against is chosen in [`apply_ops`], so no SQL is polymorphic.
    UpsertPlugin {
        host: ChainHost,
        id: PluginId,
        kind: PluginKind,
    },
    /// Make or break the one link a plugin's detector can have. `None` is the
    /// break, which is a deleted row rather than a stored "none".
    SetPluginSidechain {
        host: ChainHost,
        id: PluginId,
        sidechain: Option<Sidechain>,
    },
    /// Everywhere a plugin's outputs are delivered, as a whole set.
    ///
    /// A set rather than a link at a time, because that is what the state
    /// carries and what the event restates: the rows for the plugin are cleared
    /// and rewritten, so a tap that is gone from the state is gone from the
    /// table without anything having to have noticed which one it was.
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
    /// A recording track. `target` decides which of the two nullable columns is
    /// filled, and the discriminant beside them; the split happens in
    /// [`apply_ops`], so no SQL is polymorphic.
    UpsertTrack {
        id: TrackId,
        /// `None` is a lane with no tap, written as kind 0 with both keys null.
        target: Option<TrackTarget>,
        /// `None` is a lane heard where it is recorded, written the same way.
        /// Only the *target* of the feed is written here; its insertion is a
        /// keyed row like everything else a lane carries.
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
}

/// The last word on one identity: that it is there and should be written down as
/// it now stands, or that it is gone.
///
/// This is the whole of what a drained event carries that cannot be read back
/// out of shared state. Every value, name and colour is left where it is and
/// read at the deadline, which is what makes a fader held for a second one row
/// rather than one row per pointer event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tense {
    Present,
    Removed,
}

/// One thing that has changed, named rather than described.
///
/// The declaration order is the schema's, and a [`BTreeMap`] keyed by this hands
/// the batch back with every parent ahead of anything that references it. That
/// is the whole of the ordering discipline, and it is deliberate that arrival
/// order is not kept: once changes are coalesced, the order they happened in
/// carries no information, so what a write needs is a topological order and not
/// a chronological one.
///
/// Moving a variant is therefore a correctness change and not a tidy-up. A row
/// written before the row it references fails the foreign key, which is what
/// `a_port_created_and_routed_in_one_batch_writes` is there to catch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Config(ConfigKey),
    Session(SessionId),
    SessionConfig(SessionId, ConfigKey),
    SessionSetting(SessionId, ConfigKey),
    Port(PortId),
    PortConfig(PortId, ConfigKey),
    /// Every port's `ord`, restated together: a reorder moves most of them, and
    /// which ones is not worth working out.
    PortOrder,
    Bus(BusId),
    BusConfig(BusId, ConfigKey),
    BusOrder,
    Dca(DcaId),
    DcaConfig(DcaId, ConfigKey),
    DcaOrder,
    /// Rows naming two things, so they come after both of them.
    BusInput(BusId, PortId),
    BusOutput(BusId, PortId),
    /// A direct out, which names two ports. After [`Key::Port`] for the reason
    /// the two above are after [`Key::Bus`]: both ends have to be down before a
    /// row referencing them can be.
    PortOutput(PortId, PortId),
    /// Membership, whose tense is the assignment itself: [`Tense::Removed`] is a
    /// strip taken back out from under a DCA, not a DCA that has gone.
    DcaTarget(DcaId, DcaTarget),
    /// A graph link, which is a keyed row on the port it belongs to.
    ///
    /// The port is carried here rather than looked up, because a removal has to
    /// name the row and by then the link is gone from shared state — the same
    /// reason [`Key::DcaTarget`] carries what it names.
    GraphLink(PortId, GraphLinkId),
    /// A whole chain restated, which is what a structural change to one means.
    /// Ahead of anything keyed against a plugin, because this is what puts a
    /// newly added plugin's own row down.
    Chain(ChainHost),
    Plugin(ChainHost, PluginId),
    PluginSetting(ChainHost, PluginId, ConfigKey),
    /// After [`Key::Port`] and [`Key::Bus`], because a track names one of them.
    /// A take recorded onto a channel that was created in the same batch — which
    /// is every take on a newly added port — is written after the port it taps.
    Track(TrackId),
    TrackConfig(TrackId, ConfigKey),
    TrackOrder,
    /// Before [`Key::Snippet`], because a take names the recording it plays.
    ///
    /// This is the batch the first press of record actually exercises: a track
    /// created, a recording opened and a take started inside one flush interval,
    /// which is three foreign keys resolved by this order and by nothing else.
    Recording(RecordingId),
    /// After [`Key::Track`] and [`Key::Recording`], because a take names both.
    Snippet(SnippetId),
    /// The history of take edits, written whole.
    ///
    /// Last, and it does not matter: it is one cache row holding an encoded run
    /// of steps, and it references nothing. Whole rather than per step because
    /// what moves is as often the *cursor* as the list, and a history stored as
    /// rows plus a separate cursor is two things that can be written apart.
    History,
}

/// Everything owed to the database, coalesced.
///
/// One entry per identity however many times it moved, which is what turns a
/// drag into a row. Nothing here carries a value: see [`Tense`].
#[derive(Default)]
struct Pending {
    keys: BTreeMap<Key, Tense>,
    /// Whether the knob-rate flag has been seen since the last write. Not a key,
    /// because it names nothing: it says the mix may have moved anywhere.
    state_dirty: bool,
}

impl Pending {
    /// Whether there is nothing to write.
    fn is_empty(&self) -> bool {
        self.keys.is_empty() && !self.state_dirty
    }

    /// Take everything the client has to say, without touching the database and
    /// without locking any of the state the events name.
    ///
    /// Persistence writes down every change whoever made it, so the channel it
    /// came from says nothing it needs.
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
                ClientEvent::PortsReordered => (Key::PortOrder, Tense::Present),
                ClientEvent::BusUpdated(id) => (Key::Bus(id), Tense::Present),
                ClientEvent::BusRemoved(id) => (Key::Bus(id), Tense::Removed),
                ClientEvent::BusConfigChanged(id, key) => (Key::BusConfig(id, key), Tense::Present),
                ClientEvent::BusesReordered => (Key::BusOrder, Tense::Present),
                ClientEvent::DcaUpdated(id) => (Key::Dca(id), Tense::Present),
                ClientEvent::DcaRemoved(id) => (Key::Dca(id), Tense::Removed),
                ClientEvent::DcaConfigChanged(id, key) => (Key::DcaConfig(id, key), Tense::Present),
                ClientEvent::DcasReordered => (Key::DcaOrder, Tense::Present),
                // The one event whose tense is not about existing: an assignment
                // stated rather than toggled, exactly as the row is.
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
                } => {
                    // The value goes no further. What the setting is at the
                    // deadline is the whole of what was asked for, however many
                    // times the slider moved on the way there.
                    (Key::PluginSetting(host, plugin_id, key), Tense::Present)
                }
                ClientEvent::TrackUpdated(id) => (Key::Track(id), Tense::Present),
                ClientEvent::TrackRemoved(id) => (Key::Track(id), Tense::Removed),
                ClientEvent::TrackConfigChanged(id, key) => {
                    (Key::TrackConfig(id, key), Tense::Present)
                }
                ClientEvent::TracksReordered => (Key::TrackOrder, Tense::Present),
                // A take started, grown, moved and cut inside one interval is one
                // row: what it *is* at the deadline is the whole of what happened
                // to it, which is the same reason a fader is one row.
                ClientEvent::SnippetUpdated(id) => (Key::Snippet(id), Tense::Present),
                ClientEvent::SnippetRemoved(_, id) => (Key::Snippet(id), Tense::Removed),
                // Coalesced by key like everything else, so a burst of edits is
                // one write of the whole history rather than one per step.
                ClientEvent::HistoryChanged => (Key::History, Tense::Present),
                // A recording opened, named and grown inside one interval is
                // likewise one row.
                ClientEvent::RecordingUpdated(id) => (Key::Recording(id), Tense::Present),
                ClientEvent::RecordingRemoved(id) => (Key::Recording(id), Tense::Removed),
                ClientEvent::GraphNodeUpdated(_)
                | ClientEvent::GraphNodeRemoved(_)
                | ClientEvent::GraphPortUpdated(_)
                | ClientEvent::GraphPortRemoved(_)
                // Asking for a rule's links again changes nothing about the
                // rule, so there is nothing here to write: the row already says
                // what it says.
                | ClientEvent::GraphLinkReapplied(_)
                | ClientEvent::ForeignLinksChanged
                // Live rather than stored, which is the whole of what tells it
                // apart from the `shared[…]` rows: what another machine is
                // sharing is that machine's to say, and it says it again the
                // moment a link comes back.
                | ClientEvent::SharedDevicesChanged
                | ClientEvent::AnalyzerSettingChanged { .. }
                | ClientEvent::AnalyzerViewRemoved { .. }
                | ClientEvent::PluginOutViewChanged { .. }
                | ClientEvent::PluginOutViewRemoved { .. }
                | ClientEvent::SessionPresenceChanged
                | ClientEvent::JoinSession(_)
                | ClientEvent::TransportChanged
                // A panic is an act rather than a setting: there is no state
                // left behind to write down, and a stored one would be a desk
                // that shouts stop at every synth it can reach the next time it
                // starts.
                | ClientEvent::MidiPanic
                // Waiting to learn a mapping is a moment, not a setting. The
                // *mapping* is stored, as an ordinary config row, and that is
                // what comes back after a restart; a stored arming would be a
                // desk that starts up listening for one.
                | ClientEvent::MidiLearnChanged
                | ClientEvent::PeersChanged
                | ClientEvent::ForceQuantum { .. } => {
                    // Live-only graph state, who is looking at what, where the
                    // playhead is, and the command that writes the graph's
                    // quantum. What livemix *wants* of the clock is persisted as
                    // a config row like any other setting; the act of imposing
                    // it is not a thing to store, and neither is who is watching
                    // or whether the tape is rolling.
                    continue;
                }
            };

            self.keys.insert(key, tense);
        }

        // Control state (gain/mute/solo) arrives via a coalescing dirty flag
        // rather than per-change events. Taken on every drain rather than at the
        // deadline, because the flag is the client's and leaving it set would
        // mean no further wake-up until something else moved.
        self.state_dirty |= client.take_state_dirty().is_some();
    }

    /// Everything owed, as the ops that state it, leaving nothing behind.
    fn resolve(&mut self, state: &SharedState<'_>) -> Vec<Op> {
        let state_dirty = mem::take(&mut self.state_dirty);
        let keys = mem::take(&mut self.keys);

        let mut ops = Vec::new();
        // Held back rather than written where they were found. Everything that
        // references a row is written while the row is still there, and the
        // schema takes the children with it when it finally goes: every foreign
        // key in it cascades, so nothing here has to know which ones did.
        let mut removed = Vec::new();

        for (key, tense) in keys {
            match tense {
                Tense::Present => present_ops(state, key, &mut ops),
                Tense::Removed => removed.push(key),
            }
        }

        if state_dirty {
            restate_mixer(state, &mut ops);
        }

        // Children before parents, which costs nothing and leaves the cascade a
        // safety net rather than something relied on twice.
        for key in removed.into_iter().rev() {
            removed_ops(key, &mut ops);
        }

        ops
    }
}

/// Handle to the configuration database.
///
/// Public, but only just: [`Db::open`] and [`Db::session_settings`] are the two
/// things outside this crate can reach, and they are what asks a *running*
/// livemix what it has actually written down. Everything else here is the
/// crate's own. There was a free function that opened a database, read those
/// rows and closed it again — which is a handle with the holding taken out, and
/// a caller polling for a write to land reopened the whole thing every time it
/// looked.
#[derive(Clone)]
pub struct Db {
    pool: Arc<Pool<Read, Write>>,
    /// What is owed but not yet written. Held here rather than in the loop that
    /// drives it so that [`Op`], the schema order and [`apply_ops`] stay one
    /// unit of knowledge; see [`Db::flush`].
    pending: Arc<Mutex<Pending>>,
    /// Whether a database with nothing in it is given the desk livemix ships;
    /// see [`Db::without_default_desk`].
    desk: bool,
    /// Whether such a database still has the introduction to read; see
    /// [`Db::without_tutorial`].
    tutorial: bool,
}

impl Db {
    /// Open (creating if necessary) the configuration database at `path`.
    ///
    /// `path` may also be a SQLite **URI**, which is how a database that lives
    /// only in memory is asked for: `file:name?mode=memory&cache=shared`. That
    /// is what the browser tests use, so a run neither reads nor writes the
    /// developer's own configuration, and each test starts from nothing.
    ///
    /// A shared-cache memory database exists for exactly as long as one
    /// connection to it is open, which is why the migration connection below is
    /// held until the pool has been built. Dropping it first would take the
    /// freshly migrated schema with it and leave the pool opening an empty
    /// database — a file would simply have been reopened.
    pub fn open(path: impl AsRef<Path>) -> Result<Db> {
        let path = path.as_ref();
        let uri = is_uri(path);

        if let Some(dir) = path.parent()
            && !uri
        {
            fs::create_dir_all(dir)
                .with_context(|| format!("Creating configuration directory {}", dir.display()))?;
        }

        let mut first = OpenOptions::new();
        first.read_write().create().no_mutex();

        if uri {
            first.uri();
        }

        // Bring the schema up to date before the pool prepares its statements
        // against it.
        let migrated = first
            .open(path)
            .with_context(|| format!("Opening configuration database at {}", path.display()))?;

        do_migrations(&migrated).context("Running migrations")?;

        let mut options = OpenOptions::new();
        options.no_mutex();

        if uri {
            options.uri();
        }

        // Every pooled connection enforces foreign keys and uses WAL; see
        // [`configure_connection`].
        let pool: Pool<Read, Write> = PoolBuilder::new(options, 4)
            .with_write_setup(configure_connection)
            .with_read_setup(configure_connection)
            .open(path)
            .with_context(|| format!("Building connection pool for {}", path.display()))?;

        // The pool is holding the database up now, so the connection that
        // migrated it has nothing left to do.
        drop(migrated);

        Ok(Db {
            pool: Arc::new(pool),
            pending: Arc::new(Mutex::new(Pending::default())),
            desk: true,
            tutorial: true,
        })
    }

    /// Initialise an empty database with the bare default — the one session and
    /// the `main` bus — instead of the desk livemix ships.
    ///
    /// **The opt-out is the browser suite's.** A test asks what livemix is
    /// holding, so it has to be holding nothing beyond what the test itself put
    /// there; four channels and their routing would be four strips every
    /// selector had to be written around. The shipped desk is what everything
    /// else gets, so forgetting to ask for it is not a way of losing it.
    pub fn without_default_desk(mut self) -> Self {
        self.desk = false;
        self
    }

    /// Initialise an empty database with livemix's introduction already read.
    ///
    /// The browser suite's too, and for the same reason said the other way: the
    /// introduction is drawn *over* the workspace until it is answered, so
    /// nothing underneath it can be pressed. What is written is
    /// [`api::TutorialConfig::READ_EVERYTHING`] rather than the highest version
    /// there happens to be, because which sections a build ships is the
    /// frontend's to know and this is the server.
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

            // Nothing is seeded here for an ordinary start: an absent row is
            // somebody who has never been told anything, which is exactly what
            // a database that has just been made is.
            if !self.tutorial
                && let Some(value) = api::TutorialConfig::READ_EVERYTHING.encode()
            {
                config.config.insert(api::TutorialConfig::KEY, value);
            }

            self.persist_initial(&config).await?;
            return Ok(config);
        }

        // The one session that is always there. A database that never had it,
        // having been patched by hand, gets it back: everything a session owns
        // is keyed against its row, so there is nowhere to store a layout until
        // the row exists.
        if !config.sessions.contains_key(&SessionId::DEFAULT) {
            let session = Session::default_session();
            let mut ops = vec![Op::UpsertSession(session.id)];
            ops.extend(session_config_ops(&session));
            config.sessions.insert(session.id, session);

            let mut w = self.pool.clone().exclusive().await?;
            blocking::spawn("db-apply", move || apply_ops(&mut w, ops)).await??;
        }

        Ok(config)
    }

    /// Read one cached value back, or `None` if nothing was stored under that
    /// key.
    ///
    /// Kept apart from [`Db::load`] rather than folded into `Config`, because a
    /// cache is not configuration: the model must load whether or not any of
    /// this is there, and a caller that wants a cached value asks for it and
    /// copes with not getting one.
    pub(crate) async fn load_cache(&self, field: api::ConfigField) -> Result<Option<Vec<u8>>> {
        let mut r = self.pool.clone().shared().await?;

        let found = blocking::spawn("db-load-cache", move || {
            let mut q = r.select_cache.query()?;

            while let Some((key, value)) = q.next()? {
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
    ///
    /// Read rather than loaded: this is not part of building the model (the
    /// model is assembled once at startup by [`Db::load`] and kept in shared
    /// state from then on), but for looking at what a session is actually set
    /// to, which is otherwise as many rows as the session has things on screen.
    ///
    /// **The JSON, not a `Value`.** Half of these rows are documents that
    /// have no reading as one — a `layout` is an object — and printing what is
    /// in the column is the honest answer for something whose whole job is to
    /// say what the database holds. See `select_session_settings`.
    pub async fn session_settings(
        &self,
        session_id: SessionId,
    ) -> Result<Vec<(ConfigKey, String)>> {
        let mut r = self.pool.clone().shared().await?;

        let rows = blocking::spawn("db-session-settings", move || {
            let mut q = r.select_session_settings.bind((session_id,))?;
            let mut rows = Vec::new();

            while let Some(row) = q.next()? {
                rows.push(row);
            }

            Ok::<_, anyhow::Error>(rows)
        })
        .await??;

        Ok(rows)
    }

    /// The stored address to listen on, if there is one this build can read.
    ///
    /// Three answers collapsed into two on purpose: a row that is not there and
    /// a row this build cannot decode both come back as `None`, because both
    /// mean the same thing to the caller: nothing overrules how the process was
    /// started. A stored setting that cannot be read must not be a server that
    /// refuses to listen anywhere.
    ///
    /// **The one setting that has to be known before the server exists**, which
    /// is why it is asked here rather than read out of the configuration
    /// [`Db::load`] builds: the address decides what socket to bind, and the
    /// application is handed one already bound. `main` opens the database, asks
    /// this, and hands the same handle on.
    pub async fn server_config(&self) -> Result<Option<api::ServerConfig>> {
        let mut r = self.pool.clone().shared().await?;

        let payload = blocking::spawn("db-server-config", move || {
            let mut q = r.select_config_payload.bind((api::ServerConfig::KEY,))?;
            Ok::<_, anyhow::Error>(q.next()?.map(|(payload,)| payload))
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
    ///
    /// **Public for the browser suite**, which is the only caller outside this
    /// crate: joining two mixers means reading one's key and typing it into the
    /// other, and a test driving both ends has to be able to do the reading.
    /// Inside livemix the same row is read through shared state, which is where
    /// every other setting is read from once the server is up.
    pub async fn peer_config(&self) -> Result<Option<api::PeerConfig>> {
        let mut r = self.pool.clone().shared().await?;

        let payload = blocking::spawn("db-peer-config", move || {
            let mut q = r.select_config_payload.bind((api::PeerConfig::KEY,))?;
            Ok::<_, anyhow::Error>(q.next()?.map(|(payload,)| payload))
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
    ///
    /// **Public for the browser suite**, which is the only caller outside this
    /// crate and seeds a timing history with it. That is the one thing the DSP
    /// panel cannot be driven to any other way: the windows it charts come from
    /// the audio thread, and the suite runs livemix `without_audio` — so a
    /// history put in through the very door the last run's history comes in
    /// through is both the honest fixture and a test of the restore itself.
    pub async fn store_cache(&self, field: api::ConfigField, value: Vec<u8>) -> Result<()> {
        let ops = vec![Op::UpsertCache {
            key: field.key(),
            value,
        }];

        let mut w = self.pool.clone().exclusive().await?;
        blocking::spawn("db-store-cache", move || apply_ops(&mut w, ops)).await??;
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

        // Sessions before anything keyed against them: both of the tables that
        // hold what a session is, and what it is showing, reference the row.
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

        // Written through the running model rather than off the stored one, so
        // that "what a strip is worth writing down" is decided in exactly one
        // place; see [`port_ops`]. The same trick `track_op` already plays, and
        // it costs a fresh database one conversion per strip.
        for b in config.buses.values() {
            bus_ops(&b.to_shared(), &mut ops);
        }

        // Ports the same way, and after the buses only because that is the order
        // `Key` puts them in; neither references the other.
        for p in &config.ports {
            port_ops(&p.to_shared(), &mut ops);
        }

        // Routing after both of its ends: a link names a bus and a port, and a
        // row naming either before it is down fails the foreign key. This is
        // what makes the desk livemix ships a desk rather than a handful of
        // strips that happen to be there.
        for b in config.buses.values() {
            for (&from, i) in &b.inputs {
                bus_input_ops(b.id, from, &i.to_shared(), &mut ops);
            }

            for (&to, o) in &b.outputs {
                bus_output_ops(b.id, to, &o.to_shared(), &mut ops);
            }
        }

        // And a direct out, which is the same delivery with the bus taken out.
        // A default configuration has none, but this is the only place that
        // writes a configuration whole.
        for p in &config.ports {
            for (&to, &output) in &p.outputs {
                port_output_ops(p.id, to, output, &mut ops);
            }
        }

        // Assignments last: a DCA target references both the DCA and the strip,
        // so both rows have to be down before it can be.
        for d in config.dcas.values() {
            dca_ops(&d.to_shared(), &mut ops);

            ops.extend(d.targets.iter().map(|&target| Op::AssignDcaTarget {
                dca_id: d.id,
                target,
                assigned: true,
            }));
        }

        // Tracks after the strips they tap, and each track's takes after it, for
        // the reason `Key`'s variant order exists: a row naming another cannot go
        // down first. A default configuration has none of these, but this is the
        // only place that writes a whole configuration, so it states them anyway.
        for t in config.tracks.values() {
            track_ops(&t.to_shared(), &mut ops);

            for s in t.snippets.values() {
                snippet_ops(t.id, &s.to_shared(), &mut ops);
            }
        }

        let mut w = self.pool.clone().exclusive().await?;
        blocking::spawn("db-apply", move || apply_ops(&mut w, ops)).await??;
        Ok(())
    }

    /// Take everything the client has to say into the batch owed, answering
    /// whether anything is now owed. Writes nothing.
    ///
    /// Called on every wake rather than at the deadline, for two reasons: the
    /// client's queue would otherwise grow for a whole second under a drag, and
    /// what the caller does after this reads what the drain took out.
    pub(crate) fn drain(&self, client: &SharedClient) -> bool {
        let mut pending = self.pending.lock();
        pending.drain(client);
        !pending.is_empty()
    }

    /// Write everything owed, as one transaction, leaving nothing behind.
    pub(crate) async fn flush(&self, client: &SharedClient) -> Result<()> {
        let ops = {
            // Resolved and emptied under the lock, and the guard dropped before
            // the await below. Nothing here forces this future to be `Send`, so
            // a guard held across it is a deadlock the compiler will not catch:
            // the next drain would wait on a lock this task is not running to
            // release. Anything landing while the write is in flight belongs to
            // the next batch, which has already been decided by the time the
            // block ends.
            let mut pending = self.pending.lock();
            pending.resolve(&client.shared())
        };

        if ops.is_empty() {
            return Ok(());
        }

        let mut w = self.pool.clone().exclusive().await?;
        blocking::spawn("db-apply", move || apply_ops(&mut w, ops)).await??;
        Ok(())
    }
}

/// The ops that state one identity as it now stands.
///
/// The other half of [`Pending`]: a key says what moved and this reads what it
/// now is. An identity whose entity has since gone answers nothing, which is
/// what makes resolving late safe — a port removed after it was touched is not
/// written back before the removal that follows it in the batch.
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
            // A session has no columns, so this is the whole row. Its name and
            // colours follow as their own keys.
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
            let buses = state.shared_buses();

            if let Some(bi) = buses.get(&bus_id).and_then(|b| b.inputs.get(&port)) {
                bus_input_ops(bus_id, port, bi, ops);
            }
        }
        Key::BusOutput(bus_id, port) => {
            let buses = state.shared_buses();

            if let Some(bo) = buses.get(&bus_id).and_then(|b| b.outputs.get(&port)) {
                bus_output_ops(bus_id, port, bo, ops);
            }
        }
        Key::PortOutput(from, to) => {
            let ports = state.ports().lock();

            // Read back against both ends, which is the point of resolving at
            // the deadline rather than at drain time: removing either port drops
            // the direct out from shared state without an event of its own, and
            // an insert naming a port this batch has just deleted is a foreign
            // key failure that takes the whole transaction with it.
            if !ports.contains_key(&to) {
                return;
            }

            if let Some(&output) = ports.get(&from).and_then(|p| p.outputs.get(&to)) {
                port_output_ops(from, to, output, ops);
            }
        }
        Key::DcaTarget(dca_id, target) => {
            // Read back like everything else here, and it matters more than it
            // looks: removing a DCA drops its assignments in shared state
            // without saying so event by event, so an assignment whose DCA has
            // gone would otherwise be an insert against a row this batch never
            // wrote — a foreign key failure taking the whole batch with it.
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

            // Read back against the port as well, which is the point of
            // resolving at the deadline: removing a port drops its links from
            // shared state without an event each, and a keyed row naming a port
            // this batch has just deleted is a foreign key failure that takes
            // the whole transaction with it.
            if !state.ports().lock().contains_key(&port) {
                return;
            }

            if let Some(value) = graph_links.get(&id).and_then(|gl| {
                api::value_of(&api::GraphLinkConfig {
                    channel: gl.channel,
                    direction: gl.direction,
                    rule: gl.rule.clone(),
                    enabled: gl.enabled,
                })
            }) {
                ops.push(Op::UpsertPortConfig {
                    id: port,
                    key: api::graph_link_key(id),
                    value,
                });
            }
        }
        Key::Chain(host) => {
            // A structural change re-states the whole chain rather than a
            // delta: a chain is a handful of rows, and re-stating it is what
            // keeps `ord` consistent after a reorder without having to work out
            // which slots actually moved.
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
        Key::History => {
            // Encoded here rather than carried on the event, which is the rule
            // every key follows: the value is read back at the deadline, so a
            // burst of edits costs one encoding rather than one per step.
            //
            // A history that will not encode is dropped with a line in the log,
            // exactly as the timings cache is: it is a convenience, and a
            // convenience that fails must not take a flush down with it.
            match state.history_blob() {
                Ok(bytes) => ops.push(Op::UpsertCache {
                    key: api::ConfigField::History.key(),
                    value: bytes,
                }),
                Err(error) => tracing::error!("Failed to encode the edit history: {error}"),
            }
        }
        Key::Snippet(id) => {
            // Read back through the tracks, which is also what keeps a take
            // whose lane has gone from being written: removing a track drops its
            // snippets in shared state without saying so one by one, so an
            // insert here would name a row this batch just deleted. The same
            // hazard `Key::DcaTarget` guards against, from the other end.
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
    }
}

/// The op that states one identity is gone.
///
/// Nothing is read back: a removal is a fact, and it is the whole of what the
/// tense carries. The schema's cascades take the children, so only the row
/// itself is named here.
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
        // The history is never *removed*, only restated: it is one row that
        // exists from the first edit onward, and an empty one is still the
        // answer to "what can be undone".
        Key::History => {}
        Key::Plugin(host, id) => {
            // The settings go with it through the foreign key's cascade.
            ops.push(Op::RemovePlugin { host, id });
        }
        Key::Track(id) => {
            // The snippets go with it through the foreign key's cascade. Their
            // *files* do not: nothing deletes recorded audio as a side effect of
            // a row going, which is why reaping is a pass of its own.
            ops.push(Op::RemoveTrack(id));
        }
        Key::Snippet(id) => ops.push(Op::RemoveSnippet(id)),
        Key::Recording(id) => ops.push(Op::RemoveRecording(id)),
        // Nothing removes one of these. A session's name and colours go with the
        // session, a port's and a bus's with the strip, a track's with the track,
        // an order is restated rather than dropped, and a chain is a restate and
        // never a deletion.
        Key::SessionConfig(..)
        | Key::PortConfig(..)
        | Key::PortOrder
        | Key::BusConfig(..)
        | Key::BusOrder
        | Key::DcaConfig(..)
        | Key::DcaOrder
        | Key::BusInput(..)
        | Key::BusOutput(..)
        | Key::PortOutput(..)
        | Key::Chain(..)
        | Key::TrackConfig(..)
        | Key::TrackOrder
        | Key::PluginSetting(..) => {}
    }
}

/// State every knob in the mix, which is the only thing the knob-rate flag can
/// ask for.
///
/// A knob-rate change names nothing — the flag is a bool and an origin, written
/// by every fader, mute, solo, trim and balance alike — so there is nothing to
/// look up and every one of them is restated.
///
/// **What it restates is [`ConfigField::KNOB_ROW`] and not the whole strip.**
/// Now that a strip's name, colours, width and tap point are keyed rows like its
/// gain, "the whole strip" would put every one of them through the transaction a
/// fader drag causes — which is the write amplification moving them into keyed
/// rows was meant to remove rather than invent. A key the flag cannot have moved
/// is a key this pass has no business writing.
///
/// Plugin parameters are deliberately *not* in here either, and for the same
/// reason: a plugin knob queues an event of its own, which coalesces by key like
/// everything else.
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

    // A DCA is nothing but a fader, so every knob-rate change it can have is
    // exactly the kind this flag exists to batch.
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

        // A send carries its own fader, so it is knob-rate too — and it is still
        // one row, since a bus input link is a link rather than a strip and has
        // stayed columned.
        for (&port, bi) in b.inputs.iter() {
            bus_input_ops(b.id, port, bi, ops);
        }
    }

    drop(buses);

    // A track's playback fader and mute are knob-rate like any other fader's, so
    // they arrive by this flag rather than as an event each. Its takes are not:
    // a snippet coalesces by key, exactly as a plugin's parameters do, and
    // restating every take in the mixer because a fader moved would be the write
    // amplification this pass is otherwise careful to avoid.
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

/// Whether this database has never held a schema.
///
/// Asked before the bookkeeping table is created, so the question is simply
/// whether *anything* is there: a database that has been migrated has the tables
/// those migrations built, and one that has not has nothing at all. Reading
/// `migrations` instead would be circular, and would answer wrongly for a
/// database patched by hand.
fn is_empty(c: &sqll::Connection) -> Result<bool> {
    let mut q = c.prepare(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' LIMIT 1",
    )?;
    Ok(q.next::<i64>()?.is_none())
}

/// Bring the schema up to date, by whichever of the two routes applies.
///
/// The base schema is *complete*: it spells out the whole of the current schema
/// rather than the schema as it was when the project started, so an empty
/// database is built by it alone and every later migration is recorded without
/// being run. That is what lets `0000-00-00-00-initial.sql` be edited in place
/// and still be read as the definition of what livemix stores: a migration
/// adding a column that the base schema now declares would fail against a fresh
/// database, and rightly so, since it has nothing to do.
///
/// A database that already holds a schema takes the other route: every embedded
/// migration that has not run yet, in filename order, recorded so it runs
/// exactly once across the lifetime of that database.
fn do_migrations(c: &sqll::Connection) -> Result<()> {
    let empty = is_empty(c).context("Checking whether the database is empty")?;

    c.execute(MIGRATIONS_INIT)
        .context("Creating migrations table")?;

    // Filenames sort chronologically thanks to the date-prefixed naming, which
    // is the order the migrations must apply in, and which also puts the base
    // schema, prefixed with zeroes, first.
    let mut ids: Vec<_> = Migrations::iter().collect();
    ids.sort();

    let Some((base, rest)) = ids.split_first() else {
        return Ok(());
    };

    if empty {
        apply(c, base.as_ref()).with_context(|| format!("Migration {base}"))?;

        for id in rest {
            record(c, id.as_ref()).with_context(|| format!("Recording migration {id}"))?;
        }

        return Ok(());
    }

    let mut select = c.prepare("SELECT 1 FROM migrations WHERE id = ?")?;

    for file in &ids {
        let id = file.as_ref();

        let result: Result<()> = (|| {
            select.reset()?;
            select.bind(id)?;

            if select.next::<i64>()?.is_some() {
                tracing::debug!(id, "Migration already applied");
                return Ok(());
            }

            apply(c, id)
        })();

        result.with_context(|| format!("Migration {id}"))?;
    }

    Ok(())
}

/// Run one migration and record it.
fn apply(c: &sqll::Connection, id: &str) -> Result<()> {
    let asset = Migrations::get(id).with_context(|| format!("Migration file not found: {id}"))?;

    let sql = std::str::from_utf8(asset.data.as_ref())
        .with_context(|| format!("Migration {id} is not valid UTF-8"))?;

    c.execute(sql)
        .with_context(|| format!("Executing migration {id}"))?;

    record(c, id)?;

    tracing::info!(id, "Migration applied");
    Ok(())
}

/// Record a migration as applied without running it.
fn record(c: &sqll::Connection, id: &str) -> Result<()> {
    let applied_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;

    let mut insert = c.prepare("INSERT INTO migrations (id, applied_at) VALUES (?, ?)")?;

    insert
        .execute((id, applied_at))
        .with_context(|| format!("Recording migration {id}"))?;

    Ok(())
}

/// Per-connection PRAGMA setup, run on every pooled connection.
///
/// `foreign_keys` is off by default in SQLite and is per-connection, so it must
/// be turned on everywhere for the schema's `ON DELETE CASCADE` rules to fire.
/// The remaining PRAGMAs put the database in WAL mode with the companion
/// `synchronous = NORMAL` setting: `journal_mode` persists in the database
/// header (so it only actually changes on the first connection to set it),
/// while `synchronous` and `busy_timeout` are per-connection and reset to their
/// defaults on every open, so they are set unconditionally.
/// Whether this is a SQLite URI rather than a path to a file.
///
/// URIs are what asks for a database that is not a file at all — the browser
/// tests ask for one in memory — and they have to be opened with the flag that
/// says so, or the whole URI is taken as a filename and a file appears with a
/// `?` in its name.
fn is_uri(path: &Path) -> bool {
    path.to_str().is_some_and(|path| path.starts_with("file:"))
}

fn configure_connection(c: &mut sqll::Connection) -> Result<(), sqll::Error> {
    c.execute("PRAGMA foreign_keys = ON;")?;
    // Left to answer whatever it can: an in-memory database has no file to
    // journal beside and stays on its own journal mode, which is not an error
    // and not something a caller has any use for being told about.
    c.execute("PRAGMA journal_mode = WAL;")?;
    c.execute("PRAGMA synchronous = NORMAL;")?;
    c.execute("PRAGMA busy_timeout = 5000;")?;
    Ok(())
}

/// Apply a batch of ops to the write connection, as one transaction.
///
/// The wrapping is here rather than in [`Db::flush`] so that every caller has
/// it: [`Db::load`]'s default-session insert writes a session row and the config
/// rows referencing it, and [`Db::persist_initial`] seeding half a default
/// configuration is the worst state a fresh database can be left in.
fn apply_ops(w: &mut Write, ops: Vec<Op>) -> Result<()> {
    w.begin.execute(())?;

    match apply_batch(w, ops) {
        Ok(()) => {
            w.commit.execute(())?;
            Ok(())
        }
        Err(error) => {
            // A batch that failed halfway is worse than one that never ran: it
            // is a snapshot of the mixer, so half of it is a state the mixer was
            // never in. Rolling back leaves the last good one, and a rollback
            // that fails in its turn is reported beside the failure that caused
            // it rather than instead of it.
            if let Err(error) = w.rollback.execute(()) {
                tracing::error!("Failed to roll back a failed batch: {error}");
            }

            Err(error)
        }
    }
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
            Op::UpsertConfig { key, value } => {
                w.upsert_config.execute((key, json_value(&value)))?;
            }
            Op::UpsertCache { key, value } => {
                w.upsert_cache.execute((key, value))?;
            }
            Op::UpsertSession(id) => {
                w.upsert_session.execute((id,))?;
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
                // Both of a session's tables reference it, so the schema's
                // cascade takes its configuration and its settings with it.
                w.delete_session.execute((id,))?;
            }
            Op::UpsertPort {
                id,
                direction,
                signal,
            } => {
                w.upsert_port.execute((id, direction, signal))?;
            }
            Op::UpsertPortConfig { id, key, value } => {
                w.upsert_port_config
                    .execute((id, key, json_value(&value)))?;
            }
            Op::UpsertBusConfig { id, key, value } => {
                w.upsert_bus_config.execute((id, key, json_value(&value)))?;
            }
            Op::RemovePort(id) => {
                // Its keyed rows, graph links among them, go with it through
                // the schema's cascade.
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
            Op::UpsertDcaConfig { id, key, value } => {
                w.upsert_dca_config.execute((id, key, json_value(&value)))?;
            }
            Op::RemoveDca(id) => {
                // Its configuration and what it was riding go with it through
                // the schema's cascade.
                w.delete_dca.execute((id,))?;
            }
            Op::AssignDcaTarget {
                dca_id,
                target,
                assigned,
            } => {
                // The delete runs either way, which is what makes assigning
                // something already assigned leave one row rather than two.
                match target {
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
                }
            }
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

                    for tap in taps {
                        w.upsert_port_plugin_tap.execute((
                            id,
                            i64::from(tap.output),
                            tap.port,
                            tap.channels,
                        ))?;
                    }
                }
                ChainHost::Bus { .. } => {
                    w.delete_bus_plugin_taps.execute((id,))?;

                    for tap in taps {
                        w.upsert_bus_plugin_tap.execute((
                            id,
                            i64::from(tap.output),
                            tap.port,
                            tap.channels,
                        ))?;
                    }
                }
            },
            Op::SetPluginSidechain {
                host,
                id,
                sidechain,
            } => match (host, sidechain) {
                (ChainHost::Port { .. }, Some(s)) => {
                    w.upsert_port_plugin_sidechain.execute((
                        id,
                        s.port,
                        s.insertion,
                        s.channels,
                    ))?;
                }
                (ChainHost::Port { .. }, None) => {
                    w.delete_port_plugin_sidechain.execute((id,))?;
                }
                (ChainHost::Bus { .. }, Some(s)) => {
                    w.upsert_bus_plugin_sidechain
                        .execute((id, s.port, s.insertion, s.channels))?;
                }
                (ChainHost::Bus { .. }, None) => {
                    w.delete_bus_plugin_sidechain.execute((id,))?;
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
                // The discriminant and the two nullable columns, split here so
                // that no SQL is polymorphic over what a track taps. The same
                // shape `AssignDcaTarget` takes, and the same constants.
                // Kind 0 with both keys null is a lane with no tap, which is
                // the same sentinel every other integer here reserves.
                let (kind, port_id, bus_id) = track_target(target);

                // And the feed, written exactly the same way: kind 0 with both
                // keys null is a lane heard where it is recorded.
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
            Op::UpsertTrackConfig { id, key, value } => {
                w.upsert_track_config
                    .execute((id, key, json_value(&value)))?;
            }
            Op::RemoveTrack(id) => {
                // Its configuration and its takes go with it through the
                // schema's cascade. The recorded files do not: nothing deletes
                // audio as a side effect of a row going.
                w.delete_track.execute((id,))?;
            }
            Op::UpsertSnippet {
                id,
                track_id,
                recording_id,
            } => {
                w.upsert_snippet.execute((id, track_id, recording_id))?;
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
            Op::UpsertRecordingConfig { id, key, value } => {
                w.upsert_recording_config
                    .execute((id, key, json_value(&value)))?;
            }
            Op::RemoveRecording(id) => {
                w.delete_recording.execute((id,))?;
            }
        }
    }

    Ok(())
}

/// Which op a failure was applying.
///
/// The variant's name and nothing more: an op carries values that are somebody's
/// mixer, and a log line is not the place for them. What a failed write needs
/// said is which statement it was — the rest is in the error.
fn op_name(op: &Op) -> &'static str {
    match op {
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
        Op::SetPluginSidechain { .. } => "SetPluginSidechain",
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
    }
}

/// A value as the JSON one row of a `*_config` table holds.
///
/// A value with no JSON of its own is written as `null`, which `json_valid`
/// accepts and reads back as nothing — and therefore as the key's default. It is
/// not reachable from anything keyed; what it is, is the answer to a question
/// the column has to have one for.
fn json_value(value: &Value) -> String {
    value.to_json().unwrap_or_else(|| String::from("null"))
}

/// One value of a strip, as it is stored.
///
/// **Read off the struct rather than through a `set_config`/`config` pair on the
/// shared model**, and deliberately. A settable key is a key a client can write
/// through `SetPortConfig`, and gain, mute and solo must not be: they carry the
/// exclusive-solo rule and the lock-free mirror the audio thread reads, so a
/// second door into them would be one that skips both. Persistence reads; only
/// `update_state` writes.
pub(crate) fn port_value(p: &crate::shared::Port, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::Ord => Value::i64(i64::from(p.order)),
        ConfigField::Kind => Value::i64(p.kind.to_stored()),
        ConfigField::Trim => Value::f64(f64::from(p.trim)),
        ConfigField::Polarity => Value::i64(i64::from(p.polarity.to_bits())),
        ConfigField::Gain => Value::f64(f64::from(p.state.gain)),
        ConfigField::Mute => Value::i64(i64::from(p.state.mute)),
        ConfigField::Solo => Value::i64(i64::from(p.state.solo)),
        ConfigField::SoloSafe => Value::i64(i64::from(p.state.solo_safe)),
        ConfigField::Balance => Value::f64(f64::from(p.balance)),
        ConfigField::Analyze => Value::i64(i64::from(p.analyze)),
        ConfigField::Meter => Value::i64(p.meter_insertion.to_stored()),
        ConfigField::Monitor => Value::i64(i64::from(p.monitor)),
        // The name, the channel, the colours and `desktop`, which the shared
        // model does answer for because a client does set them.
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
        ConfigField::Mute => Value::i64(i64::from(b.state.mute)),
        ConfigField::Solo => Value::i64(i64::from(b.state.solo)),
        ConfigField::SoloSafe => Value::i64(i64::from(b.state.solo_safe)),
        ConfigField::Balance => Value::f64(f64::from(b.balance)),
        ConfigField::Analyze => Value::i64(i64::from(b.analyze)),
        ConfigField::Meter => Value::i64(b.meter_insertion.to_stored()),
        field => b.config(field)?,
    })
}

/// And for a DCA, which carries no signal at all: a fader, a name and colours.
pub(crate) fn dca_value(d: &crate::shared::Dca, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::Ord => Value::i64(i64::from(d.order)),
        ConfigField::Gain => Value::f64(f64::from(d.state.gain)),
        ConfigField::Mute => Value::i64(i64::from(d.state.mute)),
        ConfigField::Solo => Value::i64(i64::from(d.state.solo)),
        ConfigField::SoloSafe => Value::i64(i64::from(d.state.solo_safe)),
        field => d.config(field)?,
    })
}

/// Everything a port is, as the rows that hold it: the `ports` row, and one
/// keyed row per field of [`ConfigField::PORT_ROW`].
fn port_ops(p: &crate::shared::Port, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertPort {
        id: p.id,
        direction: p.direction,
        signal: p.signal,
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
fn bus_ops(b: &crate::shared::Bus, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertBus {
        id: b.id,
        signal: b.signal,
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
        ConfigField::Insertion => Value::i64(t.insertion.to_stored()),
        ConfigField::Channels => Value::i64(i64::from(t.channels.to_bits())),
        // Nothing is written where there is no feed, which is a lane heard where
        // it is recorded — the row would be an insertion belonging to nothing.
        ConfigField::FeedInsertion => Value::i64(t.feed?.insertion.to_stored()),
        ConfigField::Fold => Value::i64(t.fold.to_stored()),
        ConfigField::Armed => Value::i64(i64::from(t.state.armed)),
        ConfigField::Gain => Value::f64(f64::from(t.state.gain)),
        // The lane's own, read off the struct like the two above: a client
        // cannot set them through `config()`, and they carry the lock-free
        // mirror the audio thread reads.
        ConfigField::Mute => Value::i64(i64::from(t.state.muted)),
        ConfigField::Solo => Value::i64(i64::from(t.state.soloed)),
        // The name, the colours and the height, which the shared model answers
        // for because a client does set them.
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
///
/// `len` is whatever has been written so far, which for a take still recording
/// is a snapshot rather than a total. That is the right thing to store: a mixer
/// killed mid-take comes back holding as much of it as reached the disk, and
/// `hound`'s own flush leaves the file readable to the same point.
pub(crate) fn snippet_value(s: &crate::shared::Snippet, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::At => Value::i64(s.at as i64),
        ConfigField::Offset => Value::i64(s.offset as i64),
        ConfigField::Len => Value::i64(s.len as i64),
        ConfigField::Ord => Value::i64(i64::from(s.ord)),
        ConfigField::Mute => Value::i64(i64::from(s.muted)),
        _ => return None,
    })
}

/// Everything one take is, as the rows that hold it: the `snippets` row — which
/// is the lane it is on and the recording it plays — and one keyed row per field
/// of [`ConfigField::SNIPPET_ROW`].
fn snippet_ops(track_id: TrackId, s: &crate::shared::Snippet, ops: &mut Vec<Op>) {
    ops.push(Op::UpsertSnippet {
        id: s.id,
        track_id,
        recording_id: s.recording_id,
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

/// One value of a recording, as it is stored.
///
/// `frames` is whatever has been written so far, which for a recording still
/// being made is a snapshot rather than a total — the same choice a take's `len`
/// makes, and for the same reason: a mixer killed mid-take comes back holding as
/// much of it as reached the disk.
pub(crate) fn recording_value(r: &crate::shared::Recording, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::File => Value::from(r.file.clone()),
        ConfigField::Rate => Value::i64(i64::from(r.rate)),
        ConfigField::Channels => Value::i64(i64::from(r.channels)),
        ConfigField::Format => Value::i64(r.format.to_stored()),
        ConfigField::Frames => Value::i64(r.frames as i64),
        ConfigField::Started => Value::i64(r.started as i64),
        _ => return None,
    })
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
}

/// One value of a send, as it is stored. See [`port_value`] for why persistence
/// reads the struct rather than a settable pair — a send carries a fader, and a
/// fader is not a client-settable configuration value.
pub(crate) fn send_value(bi: &crate::shared::BusInput, field: ConfigField) -> Option<Value> {
    Some(match field {
        ConfigField::Enabled => Value::i64(i64::from(bi.enabled)),
        ConfigField::Gain => Value::f64(f64::from(bi.state.gain)),
        ConfigField::Mute => Value::i64(i64::from(bi.state.mute)),
        ConfigField::Solo => Value::i64(i64::from(bi.state.solo)),
        ConfigField::SoloSafe => Value::i64(i64::from(bi.state.solo_safe)),
        ConfigField::Balance => Value::f64(f64::from(bi.balance)),
        ConfigField::Analyze => Value::i64(i64::from(bi.analyze)),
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
        ConfigField::Enabled => Value::i64(i64::from(p.enabled)),
        ConfigField::Output => Value::i64(i64::from(p.output)),
        ConfigField::InChain => Value::i64(i64::from(p.in_chain)),
        _ => return None,
    })
}

/// Queue the row for a plugin, where it stands in its chain, and a row for each
/// of its settings.
///
/// The structure and the parameters share one table and are told apart by
/// [`ConfigField::PLUGIN_ROW`]; see the schema for why they cannot collide.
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

    ops.push(Op::SetPluginSidechain {
        host,
        id: p.id,
        sidechain: p.sidechain.is_keyed().then_some(p.sidechain),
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

    while let Some((key, payload)) = q.next()? {
        // A row this build cannot read is skipped rather than carried around as
        // a setting nothing can use — the same forgiveness a keyed value gets.
        let Some(value) = api::value_from_json(&payload) else {
            tracing::warn!(%key, "Skipping unreadable setting");
            continue;
        };

        app_config.insert(key, value);
    }

    let mut sessions = BTreeMap::new();
    let mut q = r.select_sessions.query()?;

    while let Some((id,)) = q.next()? {
        sessions.insert(
            id,
            Session {
                id,
                // Keyed rather than columned, and filled in below.
                name: String::new(),
                style: Style::default(),
            },
        );
    }

    // **One table, two halves, told apart by the key.** `ConfigField::SESSION`
    // is what a session *is* — its name and its colours — and every other key is
    // a setting it is *showing*, which this side never looks inside. Both are
    // values; only what reads them differs.
    let mut session_config: BTreeMap<SessionId, BTreeMap<ConfigKey, Value>> = BTreeMap::new();
    let mut q = r.select_session_config.query()?;

    while let Some((id, key, payload)) = q.next()? {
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

    // **A port row is its identifier, its side of the graph, and what it
    // carries.** Everything else starts at its default here and is filled in
    // from `port_config` below, which means a strip nobody has touched is a row
    // and nothing else — and a missing key is the default rather than a failed
    // load.
    while let Some((id, direction, signal)) = q.next()? {
        ports.push(Port {
            direction,
            id,
            signal,
            order: 0,
            channel: Channel::default(),
            kind: Kind::Unknown,
            style: Style::default(),
            name: String::new(),
            gain: 1.0,
            trim: 1.0,
            polarity: Polarity::FLAT,
            balance: 0.0,
            mute: false,
            solo: false,
            solo_safe: false,
            analyze: false,
            // The never-written sentinel rather than `Insertion::default()`:
            // what a missing key reads as has to be what the column's `DEFAULT
            // 0` read as, or a strip nobody has touched moves its own tap point
            // on the upgrade.
            meter: Insertion::Unknown,
            monitor: false,
            desktop: false,
            device: false,
            midi: MidiMeter::Auto,
            control_port: false,
            advertise: false,
            // Filled in from `port_output_links` below, which is a table of its
            // own rather than a keyed row: a direct out names two ports, and a
            // row that names two things is a row.
            outputs: BTreeMap::new(),
        });
    }

    // A key this build has no field for is skipped rather than failing the load:
    // a database written by a newer build stays readable by an older one.
    // Graph links come out of this pass too: a link is a keyed row on its port
    // (`graph-link[0x1f]`) rather than a table of its own, so the one query that
    // reads what a port holds reads them as well.
    let mut graph_links = Vec::new();
    let mut q = r.select_port_config.query()?;

    while let Some((id, key, value)) = q.next()? {
        // A value this build cannot read leaves the default standing, exactly
        // as a key it has no field for does.
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        if !ports.iter().any(|p| p.id == id) {
            continue;
        }

        if let Some(link) = api::graph_link_of(&key) {
            // A link this build cannot read is dropped rather than kept as one
            // that connects nothing, which is what an unreadable row has always
            // been given here.
            let Some(config) = value.decode::<api::GraphLinkConfig>() else {
                tracing::warn!(?id, ?link, "Skipping unreadable graph link");
                continue;
            };

            graph_links.push(GraphLink {
                id: link,
                port: id,
                channel: config.channel,
                direction: config.direction,
                rule: config.rule,
                enabled: config.enabled,
            });

            continue;
        }

        let Some(port) = ports.iter_mut().find(|p| p.id == id) else {
            continue;
        };

        port.set_config(key, &value);
    }

    // A direct out is held on its source, so a row whose source is gone has
    // nowhere to land and is dropped — the same forgiveness every other orphaned
    // reference gets here. The destination is not checked: an output port that
    // is missing is a route the mixer simply never resolves, and forgetting the
    // row would throw away a wiring decision over a port that may come back.
    let mut q = r.select_port_output_links.query()?;

    while let Some((from, to)) = q.next()? {
        let Some(port) = ports.iter_mut().find(|p| p.id == from) else {
            continue;
        };

        // At its defaults here and filled in from `port_output_link_config`
        // below: an unset map, taken from wherever a direct out is taken.
        port.outputs.insert(
            to,
            PortOutput {
                channels: ChannelMap::AUTO,
                insertion: Insertion::Unknown,
            },
        );
    }

    let mut q = r.select_port_output_link_config.query()?;

    while let Some((from, to, key, value)) = q.next()? {
        let Some(output) = ports
            .iter_mut()
            .find(|p| p.id == from)
            .and_then(|p| p.outputs.get_mut(&to))
        else {
            continue;
        };

        let Some(value) = api::value_from_json(&value).and_then(|v| v.as_i64()) else {
            continue;
        };

        match ConfigField::from_key(&key) {
            Some(ConfigField::Channels) => {
                output.channels = ChannelMap::from_bits(u16::try_from(value).unwrap_or(0));
            }
            // The one thing a direct out has that a bus's delivery does not:
            // where on the source strip it is taken from.
            Some(ConfigField::Insertion) => {
                output.insertion = Insertion::from_stored(value);
            }
            _ => {}
        }
    }

    let mut buses = BTreeMap::new();
    let mut q = r.select_buses.query()?;

    while let Some((id, signal)) = q.next()? {
        buses.insert(
            id,
            Bus {
                id,
                signal,
                name: String::new(),
                style: Style::default(),
                order: 0,
                kind: Kind::Unknown,
                gain: 1.0,
                balance: 0.0,
                mute: false,
                solo: false,
                solo_safe: false,
                // The never-written sentinel rather than `Insertion::default()`:
                // what a missing key reads as has to be what the column's `DEFAULT
                // 0` read as, or a strip nobody has touched moves its own tap point
                // on the upgrade.
                meter: Insertion::Unknown,
                analyze: false,
                desktop: false,
                midi: MidiMeter::Auto,
                inputs: BTreeMap::new(),
                outputs: BTreeMap::new(),
            },
        );
    }

    let mut q = r.select_bus_config.query()?;

    while let Some((id, key, value)) = q.next()? {
        // A value this build cannot read leaves the default standing, exactly
        // as a key it has no field for does.
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(bus) = buses.get_mut(&id) else {
            continue;
        };

        bus.set_config(key, &value);
    }

    // Every link at its defaults, and then a pass per keyed table: a send with
    // no rows beside it is one that exists and carries nothing, which is what an
    // unticked cell in the matrix is.
    let mut q = r.select_bus_input_links.query()?;

    while let Some((bus_id, from)) = q.next()? {
        if let Some(bus) = buses.get_mut(&bus_id) {
            bus.inputs.insert(from, BusInput::default());
        }
    }

    let mut q = r.select_bus_input_link_config.query()?;

    while let Some((bus_id, from, key, value)) = q.next()? {
        let Some(link) = buses.get_mut(&bus_id).and_then(|b| b.inputs.get_mut(&from)) else {
            continue;
        };

        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        link.set_config(key, &value);
    }

    let mut q = r.select_bus_output_links.query()?;

    while let Some((bus_id, to)) = q.next()? {
        if let Some(bus) = buses.get_mut(&bus_id) {
            bus.outputs.insert(to, BusOutput::default());
        }
    }

    let mut q = r.select_bus_output_link_config.query()?;

    while let Some((bus_id, to, key, value)) = q.next()? {
        let Some(link) = buses.get_mut(&bus_id).and_then(|b| b.outputs.get_mut(&to)) else {
            continue;
        };

        // One key, and nothing else a bus's destination has to say.
        if ConfigField::from_key(&key) != Some(ConfigField::Channels) {
            continue;
        }

        if let Some(bits) = api::value_from_json(&value).and_then(|v| v.as_i64()) {
            link.channels = ChannelMap::from_bits(u16::try_from(bits).unwrap_or(0));
        }
    }

    let mut dcas = BTreeMap::new();
    let mut q = r.select_dcas.query()?;

    while let Some((id,)) = q.next()? {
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
                solo_safe: false,
                desktop: false,
                targets: BTreeSet::new(),
            },
        );
    }

    let mut q = r.select_dca_config.query()?;

    while let Some((id, key, value)) = q.next()? {
        // A value this build cannot read leaves the default standing, exactly
        // as a key it has no field for does.
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(dca) = dcas.get_mut(&id) else {
            continue;
        };

        dca.set_config(key, &value);
    }

    let mut q = r.select_dca_targets.query()?;

    while let Some((dca_id, kind, port_id, bus_id)) = q.next()? {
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

    // Settings are read in one pass per table and joined onto their plugins in
    // memory, rather than a query per plugin.
    let mut port_settings = load_settings(r.select_port_plugin_config.query()?)?;
    let mut port_sidechains = load_sidechains(r.select_port_plugin_sidechains.query()?)?;
    let mut port_taps = load_taps(r.select_port_plugin_taps.query()?)?;
    let mut plugins: BTreeMap<ChainHost, Vec<Plugin>> = BTreeMap::new();
    let mut q = r.select_port_plugins.query()?;

    while let Some((id, port_id, kind)) = q.next()? {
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
                port_sidechains.remove(&id).unwrap_or(Sidechain::NONE),
                port_taps.remove(&id).unwrap_or_default(),
            ));
    }

    let mut bus_settings = load_settings(r.select_bus_plugin_config.query()?)?;
    let mut bus_sidechains = load_sidechains(r.select_bus_plugin_sidechains.query()?)?;
    let mut bus_taps = load_taps(r.select_bus_plugin_taps.query()?)?;
    let mut q = r.select_bus_plugins.query()?;

    while let Some((id, bus_id, kind)) = q.next()? {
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
                bus_sidechains.remove(&id).unwrap_or(Sidechain::NONE),
                bus_taps.remove(&id).unwrap_or_default(),
            ));
    }

    // Chain order is what the audio path processes in, so it is established
    // here rather than being assumed of the rows.
    for chain in plugins.values_mut() {
        chain.sort_by_key(|p| (p.order, p.id));
    }

    let mut tracks = BTreeMap::new();
    let mut q = r.select_tracks.query()?;

    while let Some((id, kind, port_id, bus_id, feed_kind, feed_port_id, feed_bus_id)) = q.next()? {
        // The same discriminant `dca_targets` carries, read the same way —
        // except that here a row naming nothing is **kept**. A lane with no tap
        // is a real state rather than a broken row: it outlives the strip it was
        // recording, holding takes that cannot be made again, and waits to be
        // pointed at something else. A kind this build has no variant for reads
        // as one of those rather than failing the load, which is the same
        // forgiveness every other sentinel here is given.
        let target = read_target(kind, port_id, bus_id);

        // And the feed, which has one more way of being absent and is none the
        // worse for it: a lane with no feed is heard where it is recorded, and so
        // is one whose feed named a strip that has since gone. Its insertion is
        // a keyed row and arrives below, which is why it starts at the sentinel.
        let feed = read_target(feed_kind, feed_port_id, feed_bus_id).map(|target| api::TrackFeed {
            target,
            insertion: Insertion::Unknown,
        });

        // Everything but the two targets starts at its default here and is
        // filled in from `track_config` below; see the `tracks` table.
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
                channels: ChannelMap::AUTO,
                feed,
                fold: api::Fold::Refuse,
                armed: false,
                gain: 1.0,
                muted: false,
                soloed: false,
                snippets: BTreeMap::new(),
            },
        );
    }

    let mut q = r.select_track_config.query()?;

    while let Some((id, key, value)) = q.next()? {
        // A value this build cannot read leaves the default standing, exactly
        // as a key it has no field for does.
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(track) = tracks.get_mut(&id) else {
            continue;
        };

        track.set_config(key, &value);
    }

    // The recordings before the takes, because a take names one and a take whose
    // recording this load has skipped is a take that can never be played.
    let mut recordings = BTreeMap::new();
    let mut q = r.select_recordings.query()?;

    while let Some((id,)) = q.next()? {
        // Everything starts at its default here and is filled in from
        // `recording_config` below; see the `recordings` table.
        recordings.insert(
            id,
            crate::config::Recording {
                id,
                file: String::new(),
                rate: 0,
                channels: 0,
                format: api::SampleFormat::default(),
                frames: 0,
                started: 0,
            },
        );
    }

    let mut q = r.select_recording_config.query()?;

    while let Some((id, key, value)) = q.next()? {
        // A value this build cannot read leaves the default standing, exactly
        // as a key it has no field for does.
        let Some(value) = api::value_from_json(&value) else {
            continue;
        };

        let Some(recording) = recordings.get_mut(&id) else {
            continue;
        };

        recording.set_config(key, &value);
    }

    // A recording with no name has no file, so it is audio nothing can play.
    // Dropped rather than carried around as a lane full of nothing, which is
    // what an unreadable row has always been given — asked here rather than as
    // each row arrives, because what a row *is* is now the keys that follow it.
    recordings.retain(|id, r| {
        if r.file.is_empty() {
            tracing::warn!(?id, "Skipping unreadable recording");
            return false;
        }

        true
    });

    let mut q = r.select_snippets.query()?;

    // Which lane each take is on, kept for the keyed pass below: a take is held
    // inside its lane rather than in a list of its own, so a row naming one has
    // to be able to find it again.
    let mut snippet_lanes = BTreeMap::new();

    while let Some((id, track_id, recording_id)) = q.next()? {
        // A take whose lane is gone is skipped, exactly as an orphan row is
        // everywhere else here. The schema's cascade means there should not be
        // one; the load does not depend on that being true.
        let Some(track) = tracks.get_mut(&track_id) else {
            continue;
        };

        // The same for a take whose recording is not there — which the foreign
        // key says cannot happen, and which the load does not depend on.
        if !recordings.contains_key(&recording_id) {
            tracing::warn!(?id, ?recording_id, "Skipping unreadable snippet");
            continue;
        }

        // Everything but the two references starts at its default here and is
        // filled in from `snippet_config` below; see the `snippets` table.
        track.snippets.insert(
            id,
            Snippet {
                id,
                recording_id,
                at: 0,
                offset: 0,
                len: 0,
                ord: 0,
                muted: false,
            },
        );

        snippet_lanes.insert(id, track_id);
    }

    let mut q = r.select_snippet_config.query()?;

    while let Some((id, key, value)) = q.next()? {
        // A value this build cannot read leaves the default standing, exactly
        // as a key it has no field for does.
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

    Ok(Config {
        recordings,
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
///
/// The two are told apart by [`ConfigField::PLUGIN_ROW`] and nothing else, which
/// is what makes the split one rule rather than one per field. A key that is a
/// *parameter* stays in the map, since that is what the DSP is handed; a key
/// this build has no name for stays there too, which is the same forgiveness
/// every keyed table here gives a database written by a newer build.
fn plugin_from(
    id: PluginId,
    kind: PluginKind,
    mut settings: BTreeMap<ConfigKey, Value>,
    sidechain: Sidechain,
    taps: Vec<api::PluginTap>,
) -> Plugin {
    let mut plugin = Plugin {
        id,
        kind,
        insertion: Insertion::Unknown,
        order: 0,
        // A plugin nobody has bypassed is running, and one nobody has taken out
        // of its chain is in it: the two defaults here that are not the zero,
        // because the row worth writing in each case says it is *not*.
        enabled: true,
        settings: BTreeMap::new(),
        sidechain,
        output: 0,
        in_chain: true,
        taps,
    };

    for field in ConfigField::PLUGIN_ROW {
        let Some(value) = settings.remove(&field.key()) else {
            continue;
        };

        let Some(value) = value.as_i64() else {
            continue;
        };

        match field {
            ConfigField::Insertion => plugin.insertion = Insertion::from_stored(value),
            ConfigField::Ord => plugin.order = value as u32,
            ConfigField::Enabled => plugin.enabled = value != 0,
            ConfigField::Output => plugin.output = value.try_into().unwrap_or(0),
            ConfigField::InChain => plugin.in_chain = value != 0,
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

    while let Some((plugin_id, key, value)) = q.next()? {
        let Ok(key) = key.parse::<ConfigKey>() else {
            tracing::warn!(?plugin_id, key, "Skipping invalid plugin setting key");
            continue;
        };

        // A value this build cannot read leaves the parameter at its
        // descriptor's default, exactly as an absent row does.
        let Some(value) = api::value_from_json(&value) else {
            tracing::warn!(?plugin_id, %key, "Skipping unreadable plugin setting");
            continue;
        };

        settings.entry(plugin_id).or_default().insert(key, value);
    }

    Ok(settings)
}

/// Collect a sidechain table into a link per plugin.
///
/// A plugin with no row here is not keyed; there is no stored form of "none" to
/// decode, which is the point of the link being a row rather than a column.
fn load_sidechains(
    mut q: sqll::BoundStatement<'_, (), (PluginId, PortId, Insertion, ChannelMap)>,
) -> Result<BTreeMap<PluginId, Sidechain>> {
    let mut links = BTreeMap::new();

    while let Some((plugin_id, port, insertion, channels)) = q.next()? {
        links.insert(plugin_id, Sidechain::new(port, insertion, channels));
    }

    Ok(links)
}

/// Collect a tap table into the set of links each plugin has.
///
/// A set rather than a link, unlike [`load_sidechains`]: an output may be
/// delivered to as many ports as it is pointed at. An output index too large for
/// this build's descriptor is kept here and dropped when the plugin is built
/// from it, which is the one place that knows what the plugin declares.
fn load_taps(
    mut q: sqll::BoundStatement<'_, (), (PluginId, i64, PortId, ChannelMap)>,
) -> Result<BTreeMap<PluginId, Vec<PluginTap>>> {
    let mut links: BTreeMap<_, Vec<_>> = BTreeMap::new();

    while let Some((plugin_id, output, port, channels)) = q.next()? {
        let Ok(output) = u8::try_from(output) else {
            tracing::warn!(?plugin_id, output, "Skipping plugin tap of unknown output");
            continue;
        };

        links
            .entry(plugin_id)
            .or_default()
            .push(PluginTap::new(output, port, channels));
    }

    Ok(links)
}

#[cfg(test)]
mod tests {
    use super::*;
    // A rule is a value the tests build; the loader reads one out of a keyed
    // value rather than a column of its own now.
    use api::Rule;

    /// A stored application-level setting, as the column holds it: a JSON
    /// document the component that owns the key decodes.
    fn stored(json: &str) -> Value {
        api::value_from_json(json).expect("a payload is JSON")
    }

    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::shared::Shared;

    /// A database of this test's own, living only in memory.
    ///
    /// Shared-cache, because [`Db::open`] builds a pool of four connections and
    /// a plain `:memory:` would hand each of them a private, empty database —
    /// the same spelling, for the same reason, as the browser tests use. Named
    /// from a counter so tests running side by side in this binary cannot see
    /// each other's rows.
    ///
    /// **A test that closes a database and opens it again cannot use one.** Such
    /// a database exists for exactly as long as one connection to it is open, so
    /// dropping the last one is not a close, it is a deletion — which is the
    /// opposite of what a test asking what survived a close is asking. Those
    /// three (`load_initializes_and_persists_default`,
    /// `migrations_are_recorded_and_idempotent`,
    /// `an_empty_database_takes_only_the_base_schema`) keep a `tempdir`, and are
    /// the only ones here that write a file.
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
    ///
    /// The headline property, and the whole reason the accumulator holds
    /// identities: twenty moves of one control are one entry, and what is worth
    /// writing is read once at the end rather than carried from each move on the
    /// way there.
    #[test]
    fn a_burst_of_writes_to_one_key_is_one_row() {
        let shared = Shared::from_config(&Config::new()).unwrap();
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
            let shared = Shared::from_config(&Config::new()).unwrap();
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
            let shared = Shared::from_config(&Config::new()).unwrap();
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
        let shared = Shared::from_config(&config).unwrap();
        let client = shared.notify_client();

        client.shared().add_dca();
        let dca_id = *client.shared().dcas().lock().keys().next().unwrap();
        let target = DcaTarget::Bus { id: bus_id };

        // The DCA itself was created above, so drop that from the batch first:
        // what is being counted here is the assignment.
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

    /// A DCA ridden and then removed inside one batch leaves nothing behind.
    ///
    /// Removing a DCA drops its assignments in shared state without saying so
    /// assignment by assignment, so this is the one identity whose stated tense
    /// can outlive what it names. Resolving it against live state is what keeps
    /// the batch from inserting a row referencing a DCA it never wrote — which,
    /// with foreign keys on and one transaction per batch, would take everything
    /// beside it down as well.
    #[tokio::test]
    async fn an_assignment_whose_dca_went_away_is_not_written() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config)?;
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

    /// Resolving late means reading live state, so something that went away
    /// after it was touched is not written back before the removal that follows
    /// it.
    #[test]
    fn something_that_went_away_is_not_written_back() {
        let shared = Shared::from_config(&Config::new()).unwrap();
        let client = shared.notify_client();

        client
            .shared()
            .add_port(Direction::Input, Kind::Mono, Signal::Audio);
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
    ///
    /// The guard on the block that used to restate every parameter of every
    /// plugin whenever any fader moved. Without it that comes back the next time
    /// somebody sets out to "fix" plugin persistence.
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
                insertion: Insertion::PreFader,
                order: 0,
                enabled: true,
                settings: BTreeMap::from([(ConfigField::Mix.key(), Value::f64(0.3))]),
                sidechain: Sidechain::NONE,
                output: 0,
                in_chain: true,
                taps: Vec::new(),
            }],
        );

        let shared = Shared::from_config(&config).unwrap();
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
                insertion: Insertion::PreFader,
                order: 0,
                enabled: true,
                settings: BTreeMap::new(),
                sidechain: Sidechain::NONE,
                output: 0,
                in_chain: true,
                taps: Vec::new(),
            }],
        );

        let shared = Shared::from_config(&config).unwrap();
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
        let shared = Shared::from_config(&config)?;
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
    ///
    /// Foreign keys are on, so moving `Key::BusInput` above `Key::Port` fails
    /// this outright rather than quietly.
    #[tokio::test]
    async fn a_port_created_and_routed_in_one_batch_writes() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config)?;
        let client = shared.notify_client();

        client
            .shared()
            .add_port(Direction::Input, Kind::Mono, Signal::Audio);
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
    ///
    /// They share a shape and nearly share a name, which is exactly why this is
    /// worth pinning: `TARGET_PORT` is zero, so a lane with no feed and a lane
    /// feeding port zero are the same discriminant, and what tells them apart is
    /// that the keys are null. Read wrongly, every lane ever made comes back
    /// pointed at whichever port happens to be first.
    #[tokio::test]
    async fn a_lane_stores_its_tap_and_its_feed_apart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config)?;
        let client = shared.notify_client();
        let state = client.shared();

        state.add_port(Direction::Input, Kind::Mono, Signal::Audio);
        let port_id = *state.ports().lock().keys().next().unwrap();

        // Tapping a port and heard through a bus, which is the whole point of a
        // feed: a lane summed into an aux rather than back into the channel it
        // came off.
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

        // And back to being heard where it is recorded, which has to be
        // distinguishable from feeding whatever names discriminant zero.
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

    /// **What a port carries survives a restart, and is not a keyed row.**
    ///
    /// The two halves of that are one test because the second is what makes the
    /// first true. A signal is a column on `ports`, so it is written by the row
    /// op and by nothing else — and a port whose signal came back wrong would be
    /// a MIDI channel negotiating an audio format on the next start, taking
    /// every route through it down with it.
    ///
    /// A MIDI port is mono whatever was asked for, which is asserted here rather
    /// than where it is decided: a sequence has no channel layout, and a stereo
    /// MIDI port would be two graph ports where the format writer stands one up.
    #[tokio::test]
    async fn a_port_keeps_what_it_carries_across_a_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let shared = Shared::from_config(&config)?;
        let client = shared.notify_client();
        let state = client.shared();

        state.add_port(Direction::Input, Kind::Mono, Signal::Audio);
        // Stereo asked for and not granted; see the doc comment.
        state.add_port(Direction::Input, Kind::Stereo, Signal::Midi);

        let (audio_id, midi_id) = {
            let ports = state.ports().lock();
            let mut by_signal = ports.values().map(|p| (p.signal, p.id)).collect::<Vec<_>>();
            by_signal.sort();
            (by_signal[0].1, by_signal[1].1)
        };

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let loaded = db.load().await?;
        let port = |id| loaded.ports.iter().find(|p| p.id == id).unwrap();

        assert_eq!(port(audio_id).signal, Signal::Audio);
        assert_eq!(port(audio_id).kind, Kind::Mono);

        assert_eq!(
            port(midi_id).signal,
            Signal::Midi,
            "a MIDI port comes back carrying MIDI"
        );
        assert_eq!(
            port(midi_id).kind,
            Kind::Mono,
            "and mono, whatever layout was asked for"
        );

        Ok(())
    }

    /// **The history survives a restart, cursor and all.**
    ///
    /// Stored as one cache row rather than a table, which is what makes the
    /// *forward* half persist: a run of steps and one number is one thing, where
    /// rows plus a cursor kept elsewhere would be two that can be written apart.
    #[tokio::test]
    async fn the_edit_history_and_its_cursor_survive_a_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config)?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state.begin_recording(track_id, 0, 48_000, 2, 0).unwrap();
        state.name_recording(recording_id, "take.wav".to_string());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        // Two edits, then one step back — so there is something in both
        // directions to come back to.
        state.move_snippet(snippet_id, 1_000, None);
        state.move_snippet(snippet_id, 2_000, None);
        assert!(state.undo());

        assert!(db.drain(&client));
        db.flush(&client).await?;

        // A fresh mixer over the same database, as a restart is.
        let reloaded = db.load().await?;
        let restarted = Shared::from_config(&reloaded)?;
        let state = restarted.shared();

        let blob = db
            .load_cache(api::ConfigField::History)
            .await?
            .expect("a stored history");

        let history = musli::storage::from_slice(&blob)?;
        state.restore_history(history);

        let at = || {
            state
                .tracks()
                .lock()
                .values()
                .find_map(|t| t.snippets.get(&snippet_id).map(|s| s.at))
        };

        assert_eq!(at(), Some(1_000), "where the cursor had left it");

        // Forward, which is the half a two-stack history could not have stored.
        assert!(state.redo(), "the step ahead came back too");
        assert_eq!(at(), Some(2_000));

        assert!(state.undo());
        assert!(state.undo());
        assert_eq!(at(), Some(0), "and all the way back");

        Ok(())
    }

    /// **A detached lane survives a restart, still detached and still holding
    /// its takes.**
    ///
    /// Kind 0 with both keys null is a lane with no tap — a real state, not a
    /// broken row — so the load has to keep it. Skipped as malformed, a port
    /// unplugged would quietly take its recordings with it on the next start.
    #[tokio::test]
    async fn a_detached_lane_and_its_takes_survive_a_restart() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config)?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state.begin_recording(track_id, 0, 48_000, 2, 0).unwrap();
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
    ///
    /// The whole round trip in one: a take recorded, written down, read back
    /// into a fresh shared state, and then met by the reaper that runs at
    /// startup — which deletes every file no take names. So a load that dropped
    /// the recording (an unreadable row, a key the two halves of the schema
    /// spell differently) would not merely lose a row: the audio would be gone
    /// from the disk by the time anybody noticed, and this is the only test that
    /// puts those two together.
    #[tokio::test]
    async fn a_take_survives_a_restart() -> Result<()> {
        /// Somewhere to write that is not a filesystem; see `tracks::store`'s
        /// own rig for why these tests do not make a directory.
        const DIRECTORY: &str = "/takes";

        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config)?;
        let client = shared.notify_client();
        let state = client.shared();

        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        state.set_storage(storage.clone());
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state.begin_recording(track_id, 0, 48_000, 2, 0).unwrap();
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

        // The restart: a new shared state built from the same database, the
        // same storage under it, and the reaper that runs at startup.
        let reloaded = db.load().await?;

        let restarted = Shared::from_config(&reloaded)?;
        let state = restarted.shared();
        state.set_storage(storage.clone());
        state.set_tracks_directory(std::path::PathBuf::from(DIRECTORY));

        assert!(
            state.recordings().lock().contains_key(&recording_id),
            "the recording came back with its file, or the load dropped it"
        );

        crate::tracks::Store::new(restarted.clone()).reap().await?;

        let left = state
            .track_files()
            .storage()
            .list(std::path::Path::new(DIRECTORY))?;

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

    /// **A restack is written down, and the disk side is told.**
    ///
    /// Which take is on top is an edit like any other, and it used to be
    /// announced as `TrackUpdated`: an event carrying no takes, keyed by the
    /// drain as the lane's own row, and invisible to the funnel that restates
    /// what a lane plays. So no other browser saw the new order, nothing was
    /// stored, and the disk side went on playing the stack it had already read
    /// ahead — for the rest of the read-ahead, and then for ever, since the hash
    /// it compares against had not been recomputed either.
    #[tokio::test]
    async fn a_restacked_take_is_stored_and_the_lane_restated() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config)?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        // Two takes on one lane, each finished: a take still being written is
        // deliberately no part of what a lane plays.
        let mut takes = Vec::new();

        for at in [0, 4_800] {
            let (recording_id, snippet_id) = state
                .begin_recording(track_id, at, 48_000, 2, 0)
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

        // The one underneath, raised over the one on top.
        state.reorder_snippet(takes[0], 1);

        // **What the audio thread and the disk side read.** Left alone, every
        // ring already filled goes on being played from the old stack.
        assert_ne!(arrangement(&state), was, "the lane says what it now plays");

        assert!(db.drain(&client));
        db.flush(&client).await?;

        let reloaded = db.load().await?;
        assert_eq!(ord(&reloaded, takes[0]), 1);
        assert_eq!(ord(&reloaded, takes[1]), 0);

        Ok(())
    }

    /// **What a recording's file holds is stored.**
    ///
    /// Everything livemix records is 32-bit float at the graph's rate, so
    /// nothing it wrote itself exercises the format column — which is exactly
    /// why it is worth a test: the one thing that reads a non-default back is a
    /// file livemix did not write, and the round trip is what stands between an
    /// imported take and being played.
    #[tokio::test]
    async fn a_recording_says_what_its_file_holds() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config)?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state.begin_recording(track_id, 0, 48_000, 2, 0).unwrap();
        state.name_recording(recording_id, "take.wav".to_string());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        assert!(db.drain(&client));
        db.flush(&client).await?;

        // What livemix wrote, which is the sentinel and the safe answer at once.
        let reloaded = db.load().await?;
        let recording = &reloaded.recordings[&recording_id];

        assert_eq!(recording.rate, 48_000);
        assert_eq!(recording.channels, 2);
        assert_eq!(recording.format, api::SampleFormat::Float32);

        // And a file livemix did *not* write, which is the case the column
        // exists for: whatever the header said is what is stored against it, and
        // it has to survive a restart or an imported take comes back unreadable.
        let imported = crate::tracks::import::Imported {
            rate: 44_100,
            channels: 1,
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
        assert_eq!(recording.channels, 1);
        assert_eq!(recording.format, api::SampleFormat::Int24);

        Ok(())
    }

    /// **A take dragged to another lane stays there across a restart.**
    ///
    /// The lane is not a column on the take's row from this side's point of
    /// view — it is which track's map the take is in — so the write has to
    /// resolve it at flush time rather than remembering it from the event. This
    /// is the assertion that the two agree.
    #[tokio::test]
    async fn a_take_moved_between_lanes_is_written_to_the_new_one() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        let config = db.load().await?;
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config)?;
        let client = shared.notify_client();
        let state = client.shared();

        let target = api::TrackTarget::Bus { id: bus_id };
        let from = state.add_track(Some(target), Insertion::PostFader).unwrap();
        let to = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state.begin_recording(from, 0, 48_000, 2, 0).unwrap();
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

    /// A batch is all of it or none of it.
    ///
    /// Half a batch is a snapshot of a mixer that never existed, so a failing op
    /// takes the rest of its batch with it rather than leaving the good half
    /// behind.
    #[tokio::test]
    async fn a_failed_batch_leaves_nothing_behind() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;

        let key = ConfigField::Meters.key();

        {
            let mut w = db.pool.clone().exclusive().await?;

            let result = apply_ops(
                &mut w,
                vec![
                    Op::UpsertConfig {
                        key,
                        value: stored(r#"{"version":1}"#),
                    },
                    // No such port, so `port_config.port_id` has nothing to
                    // reference and the statement fails inside the transaction.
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
        // A file, because this closes the database and opens it again — see
        // `memory_db`, which the rest of these use.
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        let db = Db::open(&path)?;
        let config = db.load().await?;
        assert_eq!(config.buses.len(), 1, "default config has a single bus");
        let first_id = *config.buses.keys().next().unwrap();
        check_default_desk(&config);
        drop(db);

        // Re-opening must read back the persisted default rather than
        // generating a new one — every part of it, since a strip written
        // without the routing that reaches it is a desk that is silent until
        // somebody wires it by hand.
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
    async fn json_config_roundtrips_by_key() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();
        db.load().await?;

        let payload =
            r#"{"version":1,"windows":[{"kind":"rta","floating":true,"minimized":false}]}"#;

        {
            let mut w = db.pool.clone().exclusive().await?;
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
        // A file: the whole question is what a *second* open finds, so the
        // database has to outlive the first one closing. See `memory_db`.
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        let applied = || -> Result<Vec<String>> {
            let c = OpenOptions::new().read_write().no_mutex().open(&path)?;
            let mut q = c.prepare("SELECT id FROM migrations ORDER BY id")?;
            let mut ids = Vec::new();
            while let Some(id) = q.next::<String>()? {
                ids.push(id);
            }
            Ok(ids)
        };

        // A fresh open applies and records every embedded migration.
        let db = Db::open(&path)?;
        drop(db);

        let mut embedded: Vec<String> = Migrations::iter().map(|id| id.to_string()).collect();
        embedded.sort();
        assert!(!embedded.is_empty(), "there is at least one migration");
        assert_eq!(applied()?, embedded);

        // Re-opening neither re-runs nor duplicates them.
        let db = Db::open(&path)?;
        drop(db);
        assert_eq!(applied()?, embedded);

        Ok(())
    }

    /// An empty database is built by the base schema alone.
    ///
    /// That the open *succeeded* is most of the assertion. The rest is the
    /// things the schema grew one at a time, each of which arrived as a dated
    /// migration and had to be written into the base schema as well: those
    /// migrations have since been removed, having run everywhere they were
    /// going to, so this is now the only thing standing over what they added.
    #[tokio::test]
    async fn an_empty_database_takes_only_the_base_schema() -> Result<()> {
        // A file: the schema is read back after the database that built it has
        // been closed. See `memory_db`.
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        let db = Db::open(&path)?;
        drop(db);

        let c = OpenOptions::new().read_write().no_mutex().open(&path)?;

        // **A strip is a row and a keyed table, and the row is its identifier.**
        // Asked as a count of *every* column rather than for the absence of one
        // of them, because that is the property the two routes have to agree on:
        // a fresh database is built by the base schema and an existing one is
        // carried by `2026-08-17-02-strips-are-keyed.sql`, and a column the
        // first still declared would be one nothing ever reads and everything
        // that writes the strip leaves at its default.
        for (table, columns) in [
            // Three, and the third is the exception that says what the rule is.
            // A port's `signal` is not a *setting* — it cannot be changed once
            // the port exists, so there is no write for the keyed table to
            // coalesce, and it decides the format the port negotiates before
            // anything keyed has been read. See `api::Signal`, and
            // `2026-08-26-00-port-signal.sql`, which is the other route to it.
            ("ports", 3),
            // Two, and the second is the port's `signal` said about a bus: not a
            // setting, since it cannot change once the bus exists, and read
            // before anything keyed is. See `2026-08-26-01-bus-signal.sql`.
            ("buses", 2),
            ("dcas", 1),
            // A plugin's chain, and what it is. Where it stands in that chain is
            // keyed in the settings table beside it.
            ("port_plugins", 3),
            ("bus_plugins", 3),
            // A link is the two things it joins; everything else it is, is
            // keyed beside it — even a send, which carries a strip's worth.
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

        // And a send's fader is in the keyed table beside it, which is the one
        // of the three worth naming: a send carries a strip's worth of settings
        // where the other two carry a map.
        let mut q = c.prepare(
            "SELECT count(*) FROM pragma_table_info('bus_input_link_config') WHERE name = ?",
        )?;
        q.bind("value")?;
        assert_eq!(
            q.next::<i64>()?,
            Some(1),
            "the base schema declares bus_input_link_config.value"
        );

        // And a graph link has no table at all: it is a keyed row on the port
        // it belongs to. A fresh database that still declared one would be a
        // second home for something that already has one, and the migration
        // that moved them would have nothing to prove.
        let mut q = c.prepare(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'graph_links'",
        )?;
        assert_eq!(
            q.next::<i64>()?,
            Some(0),
            "the base schema declares no graph_links table"
        );

        // A lane's row is its two targets and nothing else, counted whole for the
        // reason a strip's is above: a column the base schema still declared
        // would be one nothing reads and every write leaves at its default. Both
        // triples asked for by name as well, because a base schema missing one
        // opens perfectly well and then fails the first time a lane is written,
        // which is every lane.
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

    /// The two routes have to agree, and this is the one change where nothing
    /// else would notice if they did not: a fresh database is built by the base
    /// schema and never runs the dated migration, so a migration that copied the
    /// wrong column — or spelled a key differently from the way
    /// [`ConfigField`] does — would leave every *existing* mixer with a strip at
    /// its defaults and every test passing.
    ///
    /// So the old shape is put back by hand and the migration is then reached
    /// the way an existing database reaches it: unrecorded, so the second
    /// `Db::open` takes the ordinary route and runs it.
    ///
    /// A file, because the database has to survive the connection that built it
    /// being closed. See `memory_db`.
    #[tokio::test]
    async fn a_database_that_already_had_columns_is_carried_into_the_keyed_tables() -> Result<()> {
        const IDS: [&str; 8] = [
            "2026-08-17-01-strips-are-keyed.sql",
            "2026-08-17-02-lanes-are-keyed.sql",
            "2026-08-17-03-plugins-are-keyed.sql",
            "2026-08-19-01-takes-are-keyed.sql",
            "2026-08-19-02-recordings-are-keyed.sql",
            "2026-08-19-03-config-is-json.sql",
            "2026-08-19-04-links-are-keyed.sql",
            "2026-08-19-05-graph-links-are-keyed.sql",
        ];

        /// The keyed tables under the names and the column type they had before
        /// `2026-08-19-03`, so that the migrations above them have somewhere to
        /// write. Each is put back empty: the rows are made by the very
        /// migrations under test.
        const KEYED: [(&str, &str, &str); 8] = [
            ("port_config", "ports_config", "port_id"),
            ("bus_config", "buses_config", "bus_id"),
            ("dca_config", "dcas_config", "dca_id"),
            ("track_config", "tracks_config", "track_id"),
            ("snippet_config", "snippets_config", "snippet_id"),
            ("recording_config", "recordings_config", "recording_id"),
            ("port_plugin_config", "port_plugin_settings", "plugin_id"),
            ("bus_plugin_config", "bus_plugin_settings", "plugin_id"),
        ];

        /// The links' keyed tables, which `2026-08-19-04` builds. Dropped rather
        /// than renamed: unlike the tables above, these have no earlier name to
        /// be restored to — the values were columns on the link itself.
        const LINK_CONFIG: [&str; 3] = [
            "bus_input_link_config",
            "bus_output_link_config",
            "port_output_link_config",
        ];

        /// And the columns those values were, before that migration moved them.
        const LINK_COLUMNS: [(&str, &str, &str); 13] = [
            ("bus_input_links", "enabled", "INTEGER NOT NULL DEFAULT 0"),
            ("bus_input_links", "gain", "REAL NOT NULL DEFAULT 1.0"),
            ("bus_input_links", "mute", "INTEGER NOT NULL DEFAULT 0"),
            ("bus_input_links", "solo", "INTEGER NOT NULL DEFAULT 0"),
            ("bus_input_links", "solo_safe", "INTEGER NOT NULL DEFAULT 0"),
            ("bus_input_links", "balance", "REAL NOT NULL DEFAULT 0.0"),
            ("bus_input_links", "analyze", "INTEGER NOT NULL DEFAULT 0"),
            ("bus_input_links", "meter", "INTEGER NOT NULL DEFAULT 0"),
            ("bus_input_links", "insertion", "INTEGER NOT NULL DEFAULT 0"),
            ("bus_input_links", "channels", "INTEGER NOT NULL DEFAULT 0"),
            ("bus_output_links", "channels", "INTEGER NOT NULL DEFAULT 0"),
            (
                "port_output_links",
                "channels",
                "INTEGER NOT NULL DEFAULT 0",
            ),
            (
                "port_output_links",
                "insertion",
                "INTEGER NOT NULL DEFAULT 0",
            ),
        ];

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        drop(Db::open(&path)?);

        {
            let c = OpenOptions::new().read_write().no_mutex().open(&path)?;

            // Forget that the migrations ran, which is what makes the reopen
            // below take the route an existing database takes.
            for id in IDS {
                let mut q = c.prepare("DELETE FROM migrations WHERE id = ?")?;
                q.bind(id)?;
                q.next::<()>()?;
            }

            // **The keyed tables put back under their old names**, holding an
            // `ANY` value, because the migrations above this one write into
            // them by name — and because the last of them is what turns them
            // into the singular, JSON-holding tables the base schema declares.
            for (new, old, id) in KEYED {
                c.execute(format!("DROP TABLE {new}"))
                    .with_context(|| format!("Dropping {new}"))?;

                c.execute(format!(
                    "CREATE TABLE {old} ({id} INTEGER NOT NULL, key TEXT NOT NULL,
                     value ANY NOT NULL, PRIMARY KEY ({id}, key)) STRICT"
                ))
                .with_context(|| format!("Restoring {old}"))?;
            }

            // And the two session tables, which that migration merged, and the
            // global one, whose column it renamed.
            c.execute(
                "CREATE TABLE sessions_config (session_id INTEGER NOT NULL, key TEXT NOT NULL,
                 value ANY NOT NULL, PRIMARY KEY (session_id, key)) STRICT",
            )
            .context("Restoring sessions_config")?;

            c.execute("INSERT INTO sessions_config (session_id, key, value) VALUES (0, 'name', 'default')")
                .context("Seeding the session name")?;

            c.execute("DROP TABLE session_config")?;
            c.execute(
                "CREATE TABLE session_config (session_id INTEGER NOT NULL, key TEXT NOT NULL,
                 payload TEXT NOT NULL, PRIMARY KEY (session_id, key)) STRICT",
            )
            .context("Restoring session_config")?;

            c.execute("ALTER TABLE config RENAME COLUMN value TO payload")
                .context("Restoring config.payload")?;

            // And the graph links, which had a table rather than a keyed row on
            // the port they belong to.
            c.execute(
                "CREATE TABLE graph_links (
                     id INTEGER PRIMARY KEY,
                     port_id INTEGER NOT NULL,
                     direction INTEGER NOT NULL,
                     rules TEXT NOT NULL,
                     enabled INTEGER NOT NULL DEFAULT 1,
                     channel INTEGER NOT NULL DEFAULT 0
                 ) STRICT",
            )
            .context("Restoring graph_links")?;

            // And the links, whose values were columns rather than a table with
            // an earlier name.
            for table in LINK_CONFIG {
                c.execute(format!("DROP TABLE {table}"))
                    .with_context(|| format!("Dropping {table}"))?;
            }

            for (table, column, decl) in LINK_COLUMNS {
                c.execute(format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"))
                    .with_context(|| format!("Restoring {table}.{column}"))?;
            }

            // The columns as they stood before this migration, and a port whose
            // every one of them is away from its default — a column copied from
            // the wrong place reads as a default, so a default here would be
            // indistinguishable from the copy having worked.
            for (table, column, decl) in [
                ("ports", "ord", "INTEGER NOT NULL DEFAULT 0"),
                ("ports", "kind", "INTEGER NOT NULL DEFAULT 0"),
                ("ports", "gain", "REAL NOT NULL DEFAULT 1.0"),
                ("ports", "trim", "REAL NOT NULL DEFAULT 1.0"),
                ("ports", "polarity", "INTEGER NOT NULL DEFAULT 0"),
                ("ports", "balance", "REAL NOT NULL DEFAULT 0.0"),
                ("ports", "mute", "INTEGER NOT NULL DEFAULT 0"),
                ("ports", "solo", "INTEGER NOT NULL DEFAULT 0"),
                ("ports", "solo_safe", "INTEGER NOT NULL DEFAULT 0"),
                ("ports", "analyze", "INTEGER NOT NULL DEFAULT 0"),
                ("ports", "meter", "INTEGER NOT NULL DEFAULT 0"),
                ("ports", "monitor", "INTEGER NOT NULL DEFAULT 0"),
                ("buses", "ord", "INTEGER NOT NULL DEFAULT 0"),
                ("buses", "kind", "INTEGER NOT NULL DEFAULT 0"),
                ("buses", "gain", "REAL NOT NULL DEFAULT 1.0"),
                ("buses", "mute", "INTEGER NOT NULL DEFAULT 0"),
                ("buses", "solo", "INTEGER NOT NULL DEFAULT 0"),
                ("buses", "solo_safe", "INTEGER NOT NULL DEFAULT 0"),
                ("buses", "balance", "REAL NOT NULL DEFAULT 0.0"),
                ("buses", "analyze", "INTEGER NOT NULL DEFAULT 0"),
                ("buses", "meter", "INTEGER NOT NULL DEFAULT 0"),
                ("dcas", "ord", "INTEGER NOT NULL DEFAULT 0"),
                ("dcas", "gain", "REAL NOT NULL DEFAULT 1.0"),
                ("dcas", "mute", "INTEGER NOT NULL DEFAULT 0"),
                ("dcas", "solo", "INTEGER NOT NULL DEFAULT 0"),
                ("dcas", "solo_safe", "INTEGER NOT NULL DEFAULT 0"),
                ("tracks", "ord", "INTEGER NOT NULL DEFAULT 0"),
                ("tracks", "insertion", "INTEGER NOT NULL DEFAULT 0"),
                ("tracks", "channels", "INTEGER NOT NULL DEFAULT 0"),
                ("tracks", "feed_insertion", "INTEGER NOT NULL DEFAULT 0"),
                ("tracks", "fold", "INTEGER NOT NULL DEFAULT 0"),
                ("tracks", "armed", "INTEGER NOT NULL DEFAULT 0"),
                ("tracks", "gain", "REAL NOT NULL DEFAULT 1.0"),
                ("port_plugins", "insertion", "INTEGER NOT NULL DEFAULT 0"),
                ("port_plugins", "ord", "INTEGER NOT NULL DEFAULT 0"),
                ("port_plugins", "enabled", "INTEGER NOT NULL DEFAULT 1"),
                ("port_plugins", "output", "INTEGER NOT NULL DEFAULT 0"),
                ("bus_plugins", "insertion", "INTEGER NOT NULL DEFAULT 0"),
                ("bus_plugins", "ord", "INTEGER NOT NULL DEFAULT 0"),
                ("bus_plugins", "enabled", "INTEGER NOT NULL DEFAULT 1"),
                ("bus_plugins", "output", "INTEGER NOT NULL DEFAULT 0"),
                ("snippets", "at", "INTEGER NOT NULL DEFAULT 0"),
                ("snippets", "offset", "INTEGER NOT NULL DEFAULT 0"),
                ("snippets", "len", "INTEGER NOT NULL DEFAULT 0"),
                ("snippets", "ord", "INTEGER NOT NULL DEFAULT 0"),
                ("snippets", "muted", "INTEGER NOT NULL DEFAULT 0"),
                ("recordings", "file", "TEXT NOT NULL DEFAULT ''"),
                ("recordings", "rate", "INTEGER NOT NULL DEFAULT 0"),
                ("recordings", "channels", "INTEGER NOT NULL DEFAULT 0"),
                ("recordings", "format", "INTEGER NOT NULL DEFAULT 0"),
                ("recordings", "frames", "INTEGER NOT NULL DEFAULT 0"),
                ("recordings", "started", "INTEGER NOT NULL DEFAULT 0"),
            ] {
                c.execute(format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"))
                    .with_context(|| format!("Restoring {table}.{column}"))?;
            }

            c.execute(
                "INSERT INTO ports (id, direction, ord, kind, gain, trim, polarity, balance, mute, solo, solo_safe, analyze, meter, monitor)
                 VALUES (7, 2, 3, 2, 0.25, 2.0, 2, -0.5, 1, 1, 1, 1, 1, 1)",
            )
            .context("Seeding the port")?;
            c.execute(
                "INSERT INTO buses (id, ord, kind, gain, mute, solo, solo_safe, balance, analyze, meter)
                 VALUES (9, 4, 2, 0.5, 1, 1, 1, 0.5, 1, 3)",
            )
            .context("Seeding the bus")?;
            c.execute(
                "INSERT INTO dcas (id, ord, gain, mute, solo, solo_safe) VALUES (11, 5, 0.75, 1, 1, 1)",
            )
            .context("Seeding the DCA")?;

            // A lane tapping the port and feeding the bus, so both halves of a
            // target survive the carry along with everything keyed off it.
            c.execute(
                "INSERT INTO tracks (id, ord, kind, port_id, insertion, channels,
                     feed_kind, feed_bus_id, feed_insertion, fold, armed, gain)
                 VALUES (13, 6, 0, 7, 1, 3, 2, 9, 3, 1, 1, 0.5)",
            )
            .context("Seeding the lane")?;

            // A take on that lane, with every one of its numbers away from its
            // default for the reason the port's are — including the mute, which
            // is the one of them a migration wrote a day earlier and this one
            // moves again.
            c.execute(
                "INSERT INTO recordings (id, file, rate, channels, format, frames, started)
                 VALUES (19, 'take.wav', 48000, 1, 2, 4800, 1755000000000)",
            )
            .context("Seeding the recording")?;
            c.execute(
                "INSERT INTO snippets (id, track_id, recording_id, at, offset, len, ord, muted)
                 VALUES (23, 13, 19, 480, 96, 960, 4, 1)",
            )
            .context("Seeding the take")?;

            // A send whose every value is away from its default, and the two
            // deliveries beside it: a column copied from the wrong place reads
            // as a default, so a default here would be indistinguishable from
            // the copy having worked.
            c.execute(
                "INSERT INTO bus_input_links (bus_id, from_port, enabled, gain, mute, solo,
                     solo_safe, balance, analyze, meter, insertion, channels)
                 VALUES (9, 7, 1, 0.25, 1, 1, 1, -0.5, 1, 1, 3, 3)",
            )
            .context("Seeding the send")?;
            c.execute("INSERT INTO bus_output_links (bus_id, to_port, channels) VALUES (9, 7, 3)")
                .context("Seeding the delivery")?;
            c.execute(
                "INSERT INTO port_output_links (from_port, to_port, channels, insertion)
                 VALUES (7, 7, 3, 2)",
            )
            .context("Seeding the direct out")?;

            // A link on the port's second channel, disabled, whose rule is a
            // tree rather than a leaf: what has to survive is the tree, and a
            // migration that stored it as a *string* holding JSON would read
            // back as a rule nothing matches.
            c.execute(
                "INSERT INTO graph_links (id, port_id, direction, rules, enabled, channel)
                 VALUES (29, 7, 1, '{\"type\":\"eq\",\"property\":\"node.name\",\"value\":\"scarlett\"}', 0, 1)",
            )
            .context("Seeding the graph link")?;

            // A bypassed plugin, so `enabled` is carried across by the one
            // clause in that migration that is not comparing against zero.
            c.execute(
                "INSERT INTO port_plugins (id, port_id, kind, insertion, ord, enabled, output)
                 VALUES (17, 7, 'builtin:reverb', 1, 2, 0, 3)",
            )
            .context("Seeding the plugin")?;
        }

        // The ordinary route: a database that already holds a schema runs every
        // embedded migration it has no record of.
        let db = Db::open(&path)?;
        let config = db.load().await?;

        let p = config
            .ports
            .iter()
            .find(|p| p.id == PortId::new(7))
            .expect("the port survived");

        assert_eq!(p.order, 3);
        assert_eq!(p.kind, Kind::Stereo);
        assert!((p.gain - 0.25).abs() < f32::EPSILON);
        assert!((p.trim - 2.0).abs() < f32::EPSILON);
        assert!((p.balance + 0.5).abs() < f32::EPSILON);
        assert!(p.mute && p.solo && p.solo_safe && p.analyze);
        assert_eq!(p.meter, Insertion::PreFader);
        // An output port, so both of the one-sided readings hold: the monitor
        // flag is kept and the polarity is dropped.
        assert!(p.monitor);
        assert_eq!(p.polarity, Polarity::FLAT);

        let b = &config.buses[&BusId::new(9)];
        assert_eq!(b.order, 4);
        assert_eq!(b.kind, Kind::Stereo);
        assert!((b.gain - 0.5).abs() < f32::EPSILON);
        assert!((b.balance - 0.5).abs() < f32::EPSILON);
        assert!(b.mute && b.solo && b.solo_safe && b.analyze);
        assert_eq!(b.meter, Insertion::PostFader);

        let d = &config.dcas[&DcaId::new(11)];
        assert_eq!(d.order, 5);
        assert!((d.gain - 0.75).abs() < f32::EPSILON);
        assert!(d.mute && d.solo && d.solo_safe);

        let t = &config.tracks[&TrackId::new(13)];
        assert_eq!(t.order, 6);
        assert_eq!(t.target, Some(TrackTarget::Port { id: PortId::new(7) }));
        assert_eq!(t.insertion, Insertion::PreFader);
        assert_eq!(t.channels, ChannelMap::from_bits(3));
        assert_eq!(t.fold, api::Fold::Natural);
        assert!(t.armed);
        assert!((t.gain - 0.5).abs() < f32::EPSILON);
        // The feed's target came off a column and its insertion off a keyed row,
        // which is the one place this migration takes one value apart.
        let feed = t.feed.expect("the feed survived");
        assert_eq!(feed.target, TrackTarget::Bus { id: BusId::new(9) });
        assert_eq!(feed.insertion, Insertion::PostFader);

        // The recording, whose row is now an identifier alone: everything
        // asserted here came out of a keyed row.
        let r = &config.recordings[&RecordingId::new(19)];
        assert_eq!(r.file, "take.wav");
        assert_eq!(r.rate, 48_000);
        assert_eq!(r.channels, 1);
        assert_eq!(r.format, api::SampleFormat::Int24);
        assert_eq!(r.frames, 4800);
        assert_eq!(r.started, 1_755_000_000_000);

        // The take, which is held inside its lane rather than in a list of its
        // own — so finding it here is also the load having put the keyed rows
        // back on the right one.
        let s = &t.snippets[&SnippetId::new(23)];
        assert_eq!(s.recording_id, RecordingId::new(19));
        assert_eq!(s.at, 480);
        assert_eq!(s.offset, 96);
        assert_eq!(s.len, 960);
        assert_eq!(s.ord, 4);
        assert!(s.muted);

        // The send, whose fader and switches are now keyed rows beside a link
        // that is nothing but the pair it joins.
        let send = &config.buses[&BusId::new(9)].inputs[&PortId::new(7)];
        assert!(send.enabled);
        assert!((send.gain - 0.25).abs() < f32::EPSILON);
        assert!(send.mute && send.solo && send.solo_safe && send.analyze);
        assert!((send.balance + 0.5).abs() < f32::EPSILON);
        assert_eq!(send.meter, Insertion::PreFader);
        assert_eq!(send.insertion, Insertion::PostFader);
        assert_eq!(send.channels, ChannelMap::from_bits(3));

        let delivery = &config.buses[&BusId::new(9)].outputs[&PortId::new(7)];
        assert_eq!(delivery.channels, ChannelMap::from_bits(3));

        let direct = &config
            .ports
            .iter()
            .find(|p| p.id == PortId::new(7))
            .expect("the port survived")
            .outputs[&PortId::new(7)];
        assert_eq!(direct.channels, ChannelMap::from_bits(3));
        assert_eq!(direct.insertion, Insertion::PreFaderEffects);

        // The graph link, now a keyed row on the port it belongs to.
        let link = config
            .graph_links
            .iter()
            .find(|gl| gl.id == GraphLinkId::new(29))
            .expect("the link survived");

        assert_eq!(link.port, PortId::new(7));
        assert_eq!(link.channel, 1);
        assert_eq!(link.direction, Direction::Output);
        assert!(!link.enabled);
        assert_eq!(link.rule, Rule::equals("node.name", "scarlett"));

        let chain = &config.plugins[&ChainHost::Port { id: PortId::new(7) }];
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].kind, PluginKind::Reverb);
        assert_eq!(chain[0].insertion, Insertion::PreFader);
        assert_eq!(chain[0].order, 2);
        assert!(!chain[0].enabled);
        assert_eq!(chain[0].output, 3);
        assert!(
            chain[0].settings.is_empty(),
            "where a plugin stands is not one of its parameters"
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
            let mut w = db.pool.clone().exclusive().await?;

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
                        value: stored(r#"{"version":3}"#),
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

        // Both halves, in one keyspace and in key order. Which half a row is in
        // is not said, because the key says it: the two take disjoint parts of
        // one closed set of fields.
        //
        // **Every value is the JSON in its column**, which is what makes the two
        // halves one table: a name is a JSON string, a dock share is a JSON
        // number, and a layout is the document it always was.
        assert_eq!(
            rows,
            vec![
                ("color".to_owned(), "\"#ff0000\"".to_owned()),
                // **`30`, not `30.0`.** A dock share is a number, and JSON has
                // one kind of those: a whole real is written back whole. What
                // survives a round trip is the reading, which is why nothing
                // reads a setting by comparing its text.
                ("dock.left".to_owned(), "30".to_owned()),
                ("layout".to_owned(), r#"{"version":6}"#.to_owned()),
                ("mix[0x2]".to_owned(), r#"{"version":3}"#.to_owned()),
                ("name".to_owned(), r#""default""#.to_owned()),
                ("text-color".to_owned(), "\"#00000000\"".to_owned()),
                ("window[0x1f]".to_owned(), r#"{"version":1}"#.to_owned()),
            ]
        );

        // An integer is stored as a JSON number rather than as a quoted string,
        // so what a value *is* survives the round trip: a reader working out
        // what to send back can still tell a count from a name.
        {
            let mut w = db.pool.clone().exclusive().await?;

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

        // Read rather than compared: musli-json picks a number kind of its own
        // when it parses `7`, so two `Value`s that are the same number are not
        // the same `Value`. What has to survive is the reading.
        assert!(
            rows.iter().any(|(key, value)| key.matches("level")
                && api::value_from_json(value).and_then(|v| v.as_i64()) == Some(7)),
            "a stored integer came back as something else: {rows:?}"
        );

        // A session that holds nothing answers nothing rather than failing.
        assert!(db.session_settings(SessionId::new(9)).await?.is_empty());

        Ok(())
    }

    /// Which route a database takes is decided by whether it holds anything at
    /// all, asked before the bookkeeping table exists so the question is not
    /// circular.
    #[test]
    fn emptiness_is_decided_by_what_is_actually_there() -> Result<()> {
        // One connection and nothing pooled, so a plain `:memory:` says what it
        // means here and there is no cache to share.
        let c = OpenOptions::new()
            .read_write()
            .create()
            .no_mutex()
            .open(":memory:")?;

        assert!(is_empty(&c)?, "a database with nothing in it is empty");

        c.execute("CREATE TABLE anything (id INTEGER PRIMARY KEY)")?;
        assert!(!is_empty(&c)?, "one table is enough to hold a schema");

        Ok(())
    }

    /// A strip is a row and nothing else until something is keyed beside it, so
    /// what a bare row loads as is the whole of what a mixer nobody has touched
    /// holds. The links still carry columns, and theirs default in the schema.
    #[tokio::test]
    async fn a_bare_strip_loads_at_its_defaults() -> Result<()> {
        let path = memory_db();
        let db = Db::open(&path)?;

        // A connection of its own rather than the pool's, and `uri()` because
        // the name is one — the pool is what holds this database up while this
        // reaches the same one by name.
        {
            let c = OpenOptions::new()
                .read_write()
                .no_mutex()
                .uri()
                .open(&path)?;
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

        assert_eq!(p.meter, Insertion::Unknown);
        assert_eq!(p.kind, Kind::Unknown);
        assert_eq!(p.trim, 1.0);
        assert_eq!(p.balance, 0.0);
        assert_eq!(p.gain, 1.0);
        assert_eq!(p.order, 0);
        assert!(!p.mute && !p.solo && !p.solo_safe && !p.analyze && !p.monitor);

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

        // A direct out folds by the same unset map a bus destination does, and
        // reads where a route reads until somebody moves it: the two are the
        // same row with the bus taken out and a tap put back.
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
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertPort {
                        id: PortId::new(42),
                        direction: Direction::Input,
                        signal: Signal::Audio,
                    },
                    // Everything a port *is* beyond its identifier and its side
                    // of the graph is a keyed row, so this is the whole of it.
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
                    // The right channel only: a set that survives the round trip
                    // whole is one that cannot be read as a single flag for the
                    // port.
                    port_config(
                        42,
                        ConfigField::Polarity,
                        Value::i64(i64::from(Polarity::FLAT.with(1, true).to_bits())),
                    ),
                    port_config(42, ConfigField::Balance, Value::f64(-0.5)),
                    port_config(42, ConfigField::Mute, Value::i64(1)),
                    port_config(42, ConfigField::SoloSafe, Value::i64(1)),
                    port_config(42, ConfigField::Analyze, Value::i64(1)),
                    port_config(
                        42,
                        ConfigField::Meter,
                        Value::i64(Insertion::PreFader.to_stored()),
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
        assert!(p.solo_safe);
        assert!(p.analyze);
        assert_eq!(p.meter, Insertion::PreFader);
        assert!((p.gain - 0.5).abs() < f32::EPSILON);
        assert!((p.trim - 2.0).abs() < f32::EPSILON);
        assert!((p.balance + 0.5).abs() < f32::EPSILON);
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
            signal: Signal::Audio,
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
            let mut w = db.pool.clone().exclusive().await?;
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
                    // A parameter whose *last* segment is one of the structural
                    // keys, which is the near miss the split has to survive:
                    // `highpass.enabled` is a filter's own switch and `enabled`
                    // is whether the plugin runs at all.
                    plugin_setting(port_host, 100, "highpass.freq", Value::f64(120.0)),
                    plugin_setting(port_host, 100, "highpass.enabled", Value::i64(1)),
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
                    plugin_setting(bus_host, 200, "enabled", Value::i64(0)),
                ],
            )?;
        }

        let config = db.load().await?;

        let port_chain = &config.plugins[&port_host];
        assert_eq!(port_chain.len(), 1);
        assert_eq!(port_chain[0].kind, PluginKind::Eq);
        assert_eq!(port_chain[0].insertion, Insertion::PreFader);
        assert!(port_chain[0].enabled);

        // **A number comes back as a number, and is read as whatever the
        // parameter is.** JSON cannot tell `120` from `120.0` — a whole real is
        // written without its fraction — so what survives is the *reading*
        // rather than the storage class it was written with, and the descriptor
        // is what says which reading a key wants. Asserted through the accessors
        // for that reason: a frequency read as a real and a toggle read as an
        // integer are what the DSP is handed.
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

        // And the structural keys are *not* left in the parameter map, which is
        // what the DSP is handed.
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

    /// Which output a chain carries on with, and everywhere its outputs are
    /// delivered, survive a round trip, and a tap that has been taken away goes
    /// with it rather than being left behind by an op that only ever writes.
    #[tokio::test]
    async fn plugin_outputs_and_taps_roundtrip() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        let host = ChainHost::Port {
            id: PortId::new(10),
        };

        let plugin = |output: i64, taps: Vec<PluginTap>| {
            vec![
                Op::UpsertPlugin {
                    host,
                    id: PluginId::new(100),
                    kind: PluginKind::Reverb,
                },
                // Written every time, `0` included: the main output is both the
                // default and the sentinel, and a row that vanished when a chain
                // went back to it would leave the stored `2` standing.
                plugin_setting(host, 100, "output", Value::i64(output)),
                Op::ReplacePluginTaps {
                    host,
                    id: PluginId::new(100),
                    taps,
                },
            ]
        };

        let dry = PluginTap::new(1, PortId::new(20), ChannelMap::AUTO);
        let wet = PluginTap::new(2, PortId::new(21), ChannelMap::from_bits(0b11));

        {
            let mut w = db.pool.clone().exclusive().await?;
            let mut ops = vec![test_port(10), test_port(20), test_port(21)];
            ops.extend(plugin(2, vec![dry, wet]));
            apply_ops(&mut w, ops)?;
        }

        let config = db.load().await?;
        let stored = &config.plugins[&host][0];

        assert_eq!(stored.output, 2);

        let mut taps = stored.taps.clone();
        taps.sort_by_key(|tap| tap.output);
        assert_eq!(taps, vec![dry, wet]);

        // The set is written as a set: one that has shrunk leaves nothing behind.
        {
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(&mut w, plugin(0, vec![wet]))?;
        }

        let config = db.load().await?;
        let stored = &config.plugins[&host][0];

        assert_eq!(stored.output, 0);
        assert_eq!(stored.taps, vec![wet]);

        Ok(())
    }

    #[tokio::test]
    async fn removing_a_plugin_takes_its_settings_with_it() -> Result<()> {
        let path = memory_db();
        let db = Db::open(&path)?;

        let host = ChainHost::Port {
            id: PortId::new(10),
        };

        // A connection of its own, reaching the same database by name; see
        // `layout_and_insertion_columns_default`.
        let settings = || -> Result<i64> {
            let c = OpenOptions::new()
                .read_write()
                .no_mutex()
                .uri()
                .open(&path)?;
            let mut q = c.prepare("SELECT COUNT(*) FROM port_plugin_config")?;
            Ok(q.next::<i64>()?.unwrap_or(0))
        };

        {
            let mut w = db.pool.clone().exclusive().await?;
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

        // The settings have no removal op of their own; they go with the plugin
        // through the foreign key's cascade.
        {
            let mut w = db.pool.clone().exclusive().await?;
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

        // ...and so does removing the host itself.
        {
            let mut w = db.pool.clone().exclusive().await?;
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
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(&mut w, vec![test_port(10)])?;
        }

        // A connection of its own, reaching the same database by name; see
        // `layout_and_insertion_columns_default`.
        {
            let c = OpenOptions::new()
                .read_write()
                .no_mutex()
                .uri()
                .open(&path)?;
            c.execute(
                "INSERT INTO port_plugins (id, port_id, kind) VALUES (7, 10, 'builtin:chorus')",
            )?;
        }

        // The rest of the configuration still loads; only the row we cannot
        // instantiate is dropped.
        let config = db.load().await?;
        assert_eq!(config.ports.len(), 1);
        assert!(config.plugins.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn bus_state_roundtrips() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        {
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(
                &mut w,
                vec![
                    test_bus(1),
                    bus_config(1, ConfigField::Gain, Value::f64(0.25)),
                    bus_config(1, ConfigField::Mute, Value::i64(1)),
                    bus_config(1, ConfigField::SoloSafe, Value::i64(1)),
                    bus_config(
                        1,
                        ConfigField::Meter,
                        Value::i64(Insertion::PreFader.to_stored()),
                    ),
                    bus_config(1, ConfigField::Analyze, Value::i64(1)),
                ],
            )?;
        }

        let config = db.load().await?;
        let bus = &config.buses[&BusId::new(1)];

        assert!((bus.gain - 0.25).abs() < f32::EPSILON);
        assert!(bus.mute);
        assert!(!bus.solo);
        assert!(bus.solo_safe);
        assert_eq!(bus.meter, Insertion::PreFader);
        assert!(bus.analyze);
        Ok(())
    }

    #[tokio::test]
    async fn deleting_a_port_cascades_to_dependents() -> Result<()> {
        let db = Db::open(memory_db())?.without_default_desk();

        {
            let mut w = db.pool.clone().exclusive().await?;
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
                    // A graph link, which is a keyed row on the port about to
                    // go: what takes it is `port_config`'s own cascade.
                    Op::UpsertPortConfig {
                        id: PortId::new(10),
                        key: api::graph_link_key(GraphLinkId::new(1)),
                        value: api::value_of(&api::GraphLinkConfig {
                            channel: 0,
                            direction: Direction::Input,
                            rule: Rule::equals("node.name", "node"),
                            enabled: true,
                        })
                        .expect("a link encodes"),
                    },
                    // A direct out from the port about to go, which names it at
                    // *both* ends here: the same row is the one thing in this
                    // schema whose source and destination are the same kind of
                    // thing, so one cascade has to reach it twice over.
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

        // Removing port 10 cascades through the foreign keys to the bus input
        // link, the DCA assignment and the graph link that reference it. None of
        // those has any manual cleanup on `RemovePort`, so their removal is the
        // cascade at work.
        {
            let mut w = db.pool.clone().exclusive().await?;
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
