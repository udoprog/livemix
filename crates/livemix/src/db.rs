//! Persistence for the mixer configuration.
//!
//! The configuration lives in a small SQLite database accessed through a
//! [`sqll::Pool`]. State is written incrementally as change events arrive from
//! the shared client (see [`Db::apply`]) rather than rewriting the whole file,
//! and read back once at startup (see [`Db::load`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api::{
    BusId, ChainHost, Channel, ChannelMap, ConfigField, ConfigKey, ConfigValue, ControlGroupId,
    ControlTarget, DcaId, DcaTarget, Direction, GraphLinkId, Insertion, Kind, PluginId, PluginKind,
    PortId, SessionId, Style,
};
use rust_embed::RustEmbed;
use sqll::{OpenOptions, Pool, PoolBuilder, Statements, TypedStatement};

use crate::SharedClient;
use crate::config::{
    Bus, BusInput, BusOutput, Config, ControlGroup, Dca, GraphLink, Plugin, Port, Session,
};
use crate::shared::ClientEvent;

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

/// Kind discriminant for a [`ControlTarget`] stored in `control_targets.kind`.
const TARGET_PORT: i64 = 0;
/// One source feeding a bus. Uses `bus_id` and `from_port`; `to_port` is left
/// null, as an input link names no destination.
const TARGET_BUS_INPUT: i64 = 1;
/// A bus. Uses the same `bus_id` column as a bus input, with both port
/// columns left null: the row is the bus itself, not a route into it.
const TARGET_BUS: i64 = 2;
/// A DCA. Only ever appears in `control_targets`: `dca_targets` names what a DCA
/// rides, and a DCA riding itself is not a thing.
const TARGET_DCA: i64 = 3;

/// Read-only prepared statements.
#[derive(Statements)]
#[sql(read_only)]
struct Read {
    #[sql = "SELECT key, payload FROM config"]
    select_config: TypedStatement<(), (String, String)>,
    #[sql = "SELECT id FROM sessions"]
    select_sessions: TypedStatement<(), (SessionId,)>,
    #[sql = "SELECT session_id, key, value FROM sessions_config"]
    select_sessions_config: TypedStatement<(), (SessionId, ConfigKey, ConfigValue)>,
    #[sql = "SELECT session_id, key, payload FROM session_config"]
    select_session_config: TypedStatement<(), (SessionId, String, String)>,
    #[sql = "SELECT id, direction, ord, kind, gain, trim, balance, mute, solo, analyze, meter, monitor FROM ports"]
    select_ports: TypedStatement<
        (),
        (
            PortId,
            Direction,
            i64,
            Kind,
            f64,
            f64,
            f64,
            i64,
            i64,
            i64,
            Insertion,
            i64,
        ),
    >,
    #[sql = "SELECT port_id, key, value FROM ports_config"]
    select_ports_config: TypedStatement<(), (PortId, ConfigKey, ConfigValue)>,
    #[sql = "SELECT id, ord, kind, gain, balance, mute, solo, meter, analyze FROM buses"]
    select_buses: TypedStatement<(), (BusId, i64, Kind, f64, f64, i64, i64, Insertion, i64)>,
    #[sql = "SELECT bus_id, key, value FROM buses_config"]
    select_buses_config: TypedStatement<(), (BusId, ConfigKey, ConfigValue)>,
    #[sql = "SELECT bus_id, from_port, enabled, gain, balance, mute, solo, analyze, meter, insertion, channels FROM bus_input_links"]
    select_bus_input_links: TypedStatement<
        (),
        (
            BusId,
            PortId,
            i64,
            f64,
            f64,
            i64,
            i64,
            i64,
            Insertion,
            Insertion,
            ChannelMap,
        ),
    >,
    #[sql = "SELECT bus_id, to_port, channels FROM bus_output_links"]
    select_bus_output_links: TypedStatement<(), (BusId, PortId, ChannelMap)>,
    #[sql = "SELECT id, ord, gain, mute, solo FROM dcas"]
    select_dcas: TypedStatement<(), (DcaId, i64, f64, i64, i64)>,
    #[sql = "SELECT dca_id, key, value FROM dcas_config"]
    select_dcas_config: TypedStatement<(), (DcaId, ConfigKey, ConfigValue)>,
    #[sql = "SELECT dca_id, kind, port_id, bus_id FROM dca_targets"]
    select_dca_targets: TypedStatement<(), (DcaId, i64, Option<PortId>, Option<BusId>)>,
    #[sql = "SELECT id FROM control_groups"]
    select_groups: TypedStatement<(), (ControlGroupId,)>,
    #[sql = "SELECT group_id, kind, port_id, bus_id, from_port, to_port, dca_id FROM control_targets"]
    select_targets: TypedStatement<
        (),
        (
            ControlGroupId,
            i64,
            Option<PortId>,
            Option<BusId>,
            Option<PortId>,
            Option<PortId>,
            Option<DcaId>,
        ),
    >,
    #[sql = "SELECT id, port_id, channel, direction, node_name, port_name, object_path, enabled FROM graph_links"]
    select_graph_links: TypedStatement<
        (),
        (
            GraphLinkId,
            PortId,
            i64,
            Direction,
            String,
            String,
            Option<String>,
            i64,
        ),
    >,

    // Plugins live in one pair of tables per host kind. The two pairs are
    // deliberately identical in shape and kept adjacent, so that anything true
    // of one is visibly true of the other.
    //
    // `kind` is read as text and parsed by the loader rather than by a column
    // decoder: a plugin whose kind we do not recognize has to be skipped, and a
    // decoder can only fail the whole query.
    #[sql = "SELECT id, port_id, kind, insertion, ord, enabled FROM port_plugins"]
    select_port_plugins: TypedStatement<(), (PluginId, PortId, String, Insertion, i64, i64)>,
    #[sql = "SELECT plugin_id, key, value FROM port_plugin_settings"]
    select_port_plugin_settings: TypedStatement<(), (PluginId, String, ConfigValue)>,

    #[sql = "SELECT id, bus_id, kind, insertion, ord, enabled FROM bus_plugins"]
    select_bus_plugins: TypedStatement<(), (PluginId, BusId, String, Insertion, i64, i64)>,
    #[sql = "SELECT plugin_id, key, value FROM bus_plugin_settings"]
    select_bus_plugin_settings: TypedStatement<(), (PluginId, String, ConfigValue)>,
}

/// Read/write prepared statements. Embeds the read statements so a write guard
/// can also read.
/// Every configuration row a port carries, as ops.
///
/// Written whole rather than a key at a time wherever there is nothing to diff
/// against: the initial persist, and a port that has just been created.
fn port_config_ops(p: &Port) -> impl Iterator<Item = Op> + '_ {
    [
        (ConfigField::Name, ConfigValue::Text(p.name.clone())),
        (
            ConfigField::Channel,
            ConfigValue::Text(p.channel.as_prop_value().into_owned()),
        ),
        (
            ConfigField::Color,
            ConfigValue::Text(p.style.color.to_string()),
        ),
        (
            ConfigField::TextColor,
            ConfigValue::Text(p.style.text_color.to_string()),
        ),
    ]
    .into_iter()
    .map(|(field, value)| Op::UpsertPortConfig {
        id: p.id,
        key: field.key(),
        value,
    })
}

/// Every configuration row a bus carries. A bus is a mix rather than a place in
/// the graph, so it has no channel.
fn bus_config_ops(b: &Bus) -> impl Iterator<Item = Op> + '_ {
    [
        (ConfigField::Name, ConfigValue::Text(b.name.clone())),
        (
            ConfigField::Color,
            ConfigValue::Text(b.style.color.to_string()),
        ),
        (
            ConfigField::TextColor,
            ConfigValue::Text(b.style.text_color.to_string()),
        ),
    ]
    .into_iter()
    .map(|(field, value)| Op::UpsertBusConfig {
        id: b.id,
        key: field.key(),
        value,
    })
}

/// Every configuration row a DCA carries. A DCA carries no signal at all, so
/// like a bus it has no channel, and like a session it is a name and a pair of
/// colours and no more.
fn dca_config_ops(d: &Dca) -> impl Iterator<Item = Op> + '_ {
    [
        (ConfigField::Name, ConfigValue::Text(d.name.clone())),
        (
            ConfigField::Color,
            ConfigValue::Text(d.style.color.to_string()),
        ),
        (
            ConfigField::TextColor,
            ConfigValue::Text(d.style.text_color.to_string()),
        ),
    ]
    .into_iter()
    .map(|(field, value)| Op::UpsertDcaConfig {
        id: d.id,
        key: field.key(),
        value,
    })
}

/// Every configuration row a session carries. A session is a view rather than
/// anything in the graph, so it is a name and a pair of colours and no more.
fn session_config_ops(s: &Session) -> impl Iterator<Item = Op> + '_ {
    [
        (ConfigField::Name, ConfigValue::Text(s.name.clone())),
        (
            ConfigField::Color,
            ConfigValue::Text(s.style.color.to_string()),
        ),
        (
            ConfigField::TextColor,
            ConfigValue::Text(s.style.text_color.to_string()),
        ),
    ]
    .into_iter()
    .map(|(field, value)| Op::UpsertSessionConfig {
        id: s.id,
        key: field.key(),
        value,
    })
}

#[derive(Statements)]
struct Write {
    #[sql = "INSERT INTO config (key, payload) VALUES (?, ?)"]
    #[sql = "ON CONFLICT(key) DO UPDATE SET payload = excluded.payload"]
    upsert_config: TypedStatement<(String, String), ()>,

    // A session row is nothing but its identifier, so an insert has nothing to
    // update: it either already exists or it does not.
    #[sql = "INSERT INTO sessions (id) VALUES (?) ON CONFLICT(id) DO NOTHING"]
    upsert_session: TypedStatement<(SessionId,), ()>,
    #[sql = "DELETE FROM sessions WHERE id = ?"]
    delete_session: TypedStatement<(SessionId,), ()>,
    #[sql = "INSERT INTO sessions_config (session_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(session_id, key) DO UPDATE SET value = excluded.value"]
    upsert_session_config: TypedStatement<(SessionId, ConfigKey, ConfigValue), ()>,
    #[sql = "INSERT INTO session_config (session_id, key, payload) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(session_id, key) DO UPDATE SET payload = excluded.payload"]
    upsert_session_setting: TypedStatement<(SessionId, String, String), ()>,

    #[sql = "INSERT INTO ports (id, direction, ord, kind, gain, trim, balance, mute, solo, analyze, meter, monitor)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET"]
    #[sql = "direction = excluded.direction, ord = excluded.ord,"]
    #[sql = "kind = excluded.kind,"]
    #[sql = "gain = excluded.gain, trim = excluded.trim, balance = excluded.balance,"]
    #[sql = "mute = excluded.mute, solo = excluded.solo, analyze = excluded.analyze,"]
    #[sql = "meter = excluded.meter, monitor = excluded.monitor"]
    upsert_port: TypedStatement<
        (
            PortId,
            Direction,
            i64,
            Kind,
            f64,
            f64,
            f64,
            bool,
            bool,
            bool,
            Insertion,
            bool,
        ),
        (),
    >,
    #[sql = "DELETE FROM ports WHERE id = ?"]
    delete_port: TypedStatement<(PortId,), ()>,
    #[sql = "UPDATE ports SET ord = ? WHERE id = ?"]
    update_port_order: TypedStatement<(i64, PortId), ()>,

    #[sql = "INSERT INTO ports_config (port_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(port_id, key) DO UPDATE SET value = excluded.value"]
    upsert_port_config: TypedStatement<(PortId, ConfigKey, ConfigValue), ()>,

    #[sql = "INSERT INTO buses (id, ord, kind, gain, balance, mute, solo, meter, analyze)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET ord = excluded.ord,"]
    #[sql = "kind = excluded.kind, gain = excluded.gain, balance = excluded.balance,"]
    #[sql = "mute = excluded.mute, solo = excluded.solo, meter = excluded.meter,"]
    #[sql = "analyze = excluded.analyze"]
    upsert_bus: TypedStatement<(BusId, i64, Kind, f64, f64, bool, bool, Insertion, bool), ()>,

    #[sql = "INSERT INTO buses_config (bus_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(bus_id, key) DO UPDATE SET value = excluded.value"]
    upsert_bus_config: TypedStatement<(BusId, ConfigKey, ConfigValue), ()>,
    #[sql = "DELETE FROM buses WHERE id = ?"]
    delete_bus: TypedStatement<(BusId,), ()>,
    #[sql = "DELETE FROM bus_input_links WHERE bus_id = ?"]
    delete_bus_input_links_for_bus: TypedStatement<(BusId,), ()>,
    #[sql = "DELETE FROM bus_output_links WHERE bus_id = ?"]
    delete_bus_output_links_for_bus: TypedStatement<(BusId,), ()>,
    #[sql = "UPDATE buses SET ord = ? WHERE id = ?"]
    update_bus_order: TypedStatement<(i64, BusId), ()>,

    #[sql = "INSERT INTO bus_input_links (bus_id, from_port, enabled, gain, balance, mute, solo, analyze, meter, insertion, channels)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(bus_id, from_port) DO UPDATE SET"]
    #[sql = "enabled = excluded.enabled, gain = excluded.gain, balance = excluded.balance,"]
    #[sql = "mute = excluded.mute, solo = excluded.solo, analyze = excluded.analyze,"]
    #[sql = "meter = excluded.meter, insertion = excluded.insertion,"]
    #[sql = "channels = excluded.channels"]
    upsert_bus_input_link: TypedStatement<
        (
            BusId,
            PortId,
            bool,
            f64,
            f64,
            bool,
            bool,
            bool,
            Insertion,
            Insertion,
            ChannelMap,
        ),
        (),
    >,

    #[sql = "INSERT INTO bus_output_links (bus_id, to_port, channels) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(bus_id, to_port) DO UPDATE SET channels = excluded.channels"]
    upsert_bus_output_link: TypedStatement<(BusId, PortId, ChannelMap), ()>,

    // A DCA carries no signal, so its row is nothing but a fader: no kind, no
    // meter, no analyzer.
    #[sql = "INSERT INTO dcas (id, ord, gain, mute, solo) VALUES (?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET ord = excluded.ord, gain = excluded.gain,"]
    #[sql = "mute = excluded.mute, solo = excluded.solo"]
    upsert_dca: TypedStatement<(DcaId, i64, f64, bool, bool), ()>,
    #[sql = "INSERT INTO dcas_config (dca_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(dca_id, key) DO UPDATE SET value = excluded.value"]
    upsert_dca_config: TypedStatement<(DcaId, ConfigKey, ConfigValue), ()>,
    #[sql = "DELETE FROM dcas WHERE id = ?"]
    delete_dca: TypedStatement<(DcaId,), ()>,
    #[sql = "UPDATE dcas SET ord = ? WHERE id = ?"]
    update_dca_order: TypedStatement<(i64, DcaId), ()>,

    // `kind` carries the same discriminants `control_targets` uses; see the
    // schema. An assignment is stated rather than toggled, so the write is a
    // delete followed by an insert when it is on, which is also what makes
    // assigning something already assigned cost nothing.
    #[sql = "INSERT INTO dca_targets (dca_id, kind, port_id, bus_id) VALUES (?, ?, ?, ?)"]
    insert_dca_target: TypedStatement<(DcaId, i64, Option<PortId>, Option<BusId>), ()>,
    #[sql = "DELETE FROM dca_targets WHERE dca_id = ? AND kind = 0 AND port_id = ?"]
    delete_dca_port_target: TypedStatement<(DcaId, PortId), ()>,
    #[sql = "DELETE FROM dca_targets WHERE dca_id = ? AND kind = 2 AND bus_id = ?"]
    delete_dca_bus_target: TypedStatement<(DcaId, BusId), ()>,

    #[sql = "INSERT INTO control_groups (id) VALUES (?) ON CONFLICT(id) DO NOTHING"]
    insert_control_group: TypedStatement<(ControlGroupId,), ()>,
    #[sql = "INSERT INTO control_targets (group_id, kind, port_id, bus_id, from_port, to_port, dca_id)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?)"]
    insert_control_target: TypedStatement<
        (
            ControlGroupId,
            i64,
            Option<PortId>,
            Option<BusId>,
            Option<PortId>,
            Option<PortId>,
            Option<DcaId>,
        ),
        (),
    >,
    #[sql = "DELETE FROM control_targets WHERE group_id = ? AND kind = 0 AND port_id = ?"]
    delete_port_target: TypedStatement<(ControlGroupId, PortId), ()>,
    #[sql = "DELETE FROM control_targets"]
    #[sql = "WHERE group_id = ? AND kind = 1 AND bus_id = ? AND from_port = ?"]
    delete_bus_input_target: TypedStatement<(ControlGroupId, BusId, PortId), ()>,
    #[sql = "DELETE FROM control_targets WHERE kind = 0 AND port_id = ?"]
    delete_port_target_all: TypedStatement<(PortId,), ()>,
    #[sql = "DELETE FROM control_targets WHERE kind = 1 AND bus_id = ? AND from_port = ?"]
    delete_bus_input_target_all: TypedStatement<(BusId, PortId), ()>,
    #[sql = "DELETE FROM control_targets WHERE group_id = ? AND kind = 2 AND bus_id = ?"]
    delete_bus_target: TypedStatement<(ControlGroupId, BusId), ()>,
    #[sql = "DELETE FROM control_targets WHERE kind = 2 AND bus_id = ?"]
    delete_bus_target_all: TypedStatement<(BusId,), ()>,
    #[sql = "DELETE FROM control_targets WHERE group_id = ? AND kind = 3 AND dca_id = ?"]
    delete_dca_target: TypedStatement<(ControlGroupId, DcaId), ()>,
    #[sql = "DELETE FROM control_targets WHERE kind = 3 AND dca_id = ?"]
    delete_dca_target_all: TypedStatement<(DcaId,), ()>,
    #[sql = "DELETE FROM control_groups WHERE id NOT IN (SELECT DISTINCT group_id FROM control_targets)"]
    delete_empty_groups: TypedStatement<(), ()>,

    #[sql = "INSERT INTO graph_links (id, port_id, channel, direction, node_name, port_name, object_path, enabled)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET"]
    #[sql = "port_id = excluded.port_id, channel = excluded.channel,"]
    #[sql = "direction = excluded.direction,"]
    #[sql = "node_name = excluded.node_name, port_name = excluded.port_name,"]
    #[sql = "object_path = excluded.object_path, enabled = excluded.enabled"]
    upsert_graph_link: TypedStatement<
        (
            GraphLinkId,
            PortId,
            i64,
            Direction,
            String,
            String,
            Option<String>,
            bool,
        ),
        (),
    >,
    #[sql = "DELETE FROM graph_links WHERE id = ?"]
    delete_graph_link: TypedStatement<(GraphLinkId,), ()>,
    #[sql = "DELETE FROM graph_links WHERE port_id = ?"]
    delete_graph_links_for_port: TypedStatement<(PortId,), ()>,

    // See the read statements: one pair of tables per host kind, identical in
    // shape. A plugin's settings go with it through the foreign key's cascade,
    // so there is no statement that deletes them on their own.
    #[sql = "INSERT INTO port_plugins (id, port_id, kind, insertion, ord, enabled)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET port_id = excluded.port_id, kind = excluded.kind,"]
    #[sql = "insertion = excluded.insertion, ord = excluded.ord, enabled = excluded.enabled"]
    upsert_port_plugin: TypedStatement<(PluginId, PortId, PluginKind, Insertion, i64, bool), ()>,
    #[sql = "DELETE FROM port_plugins WHERE id = ?"]
    delete_port_plugin: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO port_plugin_settings (plugin_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, key) DO UPDATE SET value = excluded.value"]
    upsert_port_plugin_setting: TypedStatement<(PluginId, String, ConfigValue), ()>,

    #[sql = "INSERT INTO bus_plugins (id, bus_id, kind, insertion, ord, enabled)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET bus_id = excluded.bus_id, kind = excluded.kind,"]
    #[sql = "insertion = excluded.insertion, ord = excluded.ord, enabled = excluded.enabled"]
    upsert_bus_plugin: TypedStatement<(PluginId, BusId, PluginKind, Insertion, i64, bool), ()>,
    #[sql = "DELETE FROM bus_plugins WHERE id = ?"]
    delete_bus_plugin: TypedStatement<(PluginId,), ()>,
    #[sql = "INSERT INTO bus_plugin_settings (plugin_id, key, value) VALUES (?, ?, ?)"]
    #[sql = "ON CONFLICT(plugin_id, key) DO UPDATE SET value = excluded.value"]
    upsert_bus_plugin_setting: TypedStatement<(PluginId, String, ConfigValue), ()>,
}

/// A single persisted change, produced by draining client events and applied to
/// the write connection in one batch.
enum Op {
    UpsertConfig {
        key: String,
        payload: String,
    },
    UpsertSession(SessionId),
    /// One of a session's configuration values: its name or a colour. Keyed
    /// exactly as a port's or a bus's is.
    UpsertSessionConfig {
        id: SessionId,
        key: ConfigKey,
        value: ConfigValue,
    },
    /// One of a session's application-level JSON settings.
    UpsertSessionSetting {
        id: SessionId,
        key: String,
        payload: String,
    },
    RemoveSession(SessionId),
    UpsertPort {
        id: PortId,
        direction: Direction,
        ord: i64,
        kind: Kind,
        gain: f64,
        trim: f64,
        balance: f64,
        mute: bool,
        solo: bool,
        analyze: bool,
        meter: Insertion,
        monitor: bool,
    },
    /// One of a port's configuration values. Keyed rather than columned, so
    /// adding a setting adds no variant here.
    UpsertPortConfig {
        id: PortId,
        key: ConfigKey,
        value: ConfigValue,
    },
    RemovePort(PortId),
    SetPortOrder(PortId, i64),
    UpsertBus {
        id: BusId,
        ord: i64,
        kind: Kind,
        gain: f64,
        balance: f64,
        mute: bool,
        solo: bool,
        meter: Insertion,
        analyze: bool,
    },
    UpsertBusConfig {
        id: BusId,
        key: ConfigKey,
        value: ConfigValue,
    },
    RemoveBus(BusId),
    SetBusOrder(BusId, i64),
    UpsertDca {
        id: DcaId,
        ord: i64,
        gain: f64,
        mute: bool,
        solo: bool,
    },
    UpsertDcaConfig {
        id: DcaId,
        key: ConfigKey,
        value: ConfigValue,
    },
    RemoveDca(DcaId),
    SetDcaOrder(DcaId, i64),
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
        enabled: bool,
        gain: f64,
        balance: f64,
        mute: bool,
        solo: bool,
        analyze: bool,
        meter: Insertion,
        insertion: Insertion,
        channels: ChannelMap,
    },
    UpsertBusOutput {
        bus_id: BusId,
        to: PortId,
        channels: ChannelMap,
    },
    AssignTarget(ControlGroupId, ControlTarget),
    UnassignTarget(ControlGroupId, ControlTarget),
    RemoveTargetEverywhere(ControlTarget),
    UpsertGraphLink {
        id: GraphLinkId,
        port: PortId,
        channel: i64,
        direction: Direction,
        node_name: String,
        port_name: String,
        object_path: Option<String>,
        enabled: bool,
    },
    RemoveGraphLink(GraphLinkId),
    /// The host decides which table the row goes in; the statement it is
    /// executed against is chosen in [`apply_ops`], so no SQL is polymorphic.
    UpsertPlugin {
        host: ChainHost,
        id: PluginId,
        kind: PluginKind,
        insertion: Insertion,
        ord: i64,
        enabled: bool,
    },
    RemovePlugin {
        host: ChainHost,
        id: PluginId,
    },
    UpsertPluginSetting {
        host: ChainHost,
        id: PluginId,
        key: String,
        value: ConfigValue,
    },
}

/// Handle to the configuration database.
#[derive(Clone)]
pub(crate) struct Db {
    pool: Arc<Pool<Read, Write>>,
}

impl Db {
    /// Open (creating if necessary) the configuration database at `path`.
    pub(crate) fn open(path: impl AsRef<Path>) -> Result<Db> {
        let path = path.as_ref();

        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)
                .with_context(|| format!("Creating configuration directory {}", dir.display()))?;
        }

        // Bring the schema up to date before the pool prepares its statements
        // against it.
        {
            let c = OpenOptions::new()
                .read_write()
                .create()
                .no_mutex()
                .open(path)
                .with_context(|| format!("Opening configuration database at {}", path.display()))?;

            do_migrations(&c).context("Running migrations")?;
        }

        let mut options = OpenOptions::new();
        options.no_mutex();

        // Every pooled connection enforces foreign keys and uses WAL; see
        // [`configure_connection`].
        let pool: Pool<Read, Write> = PoolBuilder::new(options, 4)
            .with_write_setup(configure_connection)
            .with_read_setup(configure_connection)
            .open(path)
            .with_context(|| format!("Building connection pool for {}", path.display()))?;

        Ok(Db {
            pool: Arc::new(pool),
        })
    }

    /// Load the full configuration. A completely empty database is initialised
    /// with a default configuration, which is also persisted.
    pub(crate) async fn load(&self) -> Result<Config> {
        let mut r = self.pool.clone().shared().await?;
        let mut config = blocking::spawn("db-load", move || load_all(&mut r)).await??;

        if config.ports.is_empty() && config.buses.is_empty() && config.control_groups.is_empty() {
            let config = Config::new();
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

    /// Persist a freshly created default configuration.
    async fn persist_initial(&self, config: &Config) -> Result<()> {
        let mut ops: Vec<Op> = config
            .config
            .iter()
            .map(|(key, payload)| Op::UpsertConfig {
                key: key.clone(),
                payload: payload.clone(),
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
                .map(move |(key, payload)| Op::UpsertSessionSetting {
                    id,
                    key: key.clone(),
                    payload: payload.clone(),
                })
        }));

        ops.extend(config.buses.values().flat_map(|b| {
            let bus = Op::UpsertBus {
                id: b.id,
                ord: b.order as i64,
                kind: b.kind,
                gain: b.gain as f64,
                balance: b.balance as f64,
                mute: b.mute,
                solo: b.solo,
                meter: b.meter,
                analyze: b.analyze,
            };

            std::iter::once(bus).chain(bus_config_ops(b))
        }));

        // A default configuration has no ports, but this is also the only place
        // that writes one whole, so it states them the same way it states buses.
        ops.extend(config.ports.iter().flat_map(|p| {
            let port = Op::UpsertPort {
                id: p.id,
                direction: p.direction,
                ord: p.order as i64,
                kind: p.kind,
                gain: p.gain as f64,
                trim: p.trim as f64,
                balance: p.balance as f64,
                mute: p.mute,
                solo: p.solo,
                analyze: p.analyze,
                meter: p.meter,
                monitor: p.monitor,
            };

            std::iter::once(port).chain(port_config_ops(p))
        }));

        // Assignments last: a DCA target references both the DCA and the strip,
        // so both rows have to be down before it can be.
        ops.extend(config.dcas.values().flat_map(|d| {
            let dca = Op::UpsertDca {
                id: d.id,
                ord: d.order as i64,
                gain: d.gain as f64,
                mute: d.mute,
                solo: d.solo,
            };

            std::iter::once(dca)
                .chain(dca_config_ops(d))
                .chain(d.targets.iter().map(|&target| Op::AssignDcaTarget {
                    dca_id: d.id,
                    target,
                    assigned: true,
                }))
        }));

        let mut w = self.pool.clone().exclusive().await?;
        blocking::spawn("db-apply", move || apply_ops(&mut w, ops)).await??;
        Ok(())
    }

    /// Drain pending change events from the client and persist them.
    pub(crate) async fn apply(&self, client: &SharedClient) -> Result<()> {
        let state = client.shared();
        let mut ops = Vec::new();

        // Persistence writes down every change whoever made it, so the channel
        // it came from says nothing it needs.
        while let Some((_, ev)) = client.next() {
            match ev {
                ClientEvent::PortUpdated(id) => {
                    let ports = state.shared_ports();

                    if let Some(p) = ports.get(id) {
                        ops.push(Op::UpsertPort {
                            id,
                            direction: p.direction,
                            ord: p.order as i64,
                            kind: p.kind,
                            gain: p.state.gain as f64,
                            trim: p.trim as f64,
                            balance: p.balance as f64,
                            mute: p.state.mute,
                            solo: p.state.solo,
                            analyze: p.analyze,
                            meter: p.meter_insertion,
                            monitor: p.monitor,
                        });
                    }
                }
                ClientEvent::PortConfigChanged(id, key) => {
                    let ports = state.shared_ports();

                    if let Some(value) = ports
                        .get(id)
                        .and_then(|p| ConfigField::from_key(&key).and_then(|f| p.config(f)))
                    {
                        ops.push(Op::UpsertPortConfig { id, key, value });
                    }
                }
                ClientEvent::BusConfigChanged(id, key) => {
                    let buses = state.shared_buses();

                    if let Some(value) = buses
                        .get(&id)
                        .and_then(|b| ConfigField::from_key(&key).and_then(|f| b.config(f)))
                    {
                        ops.push(Op::UpsertBusConfig { id, key, value });
                    }
                }
                ClientEvent::PortRemoved(id) => ops.push(Op::RemovePort(id)),
                ClientEvent::BusUpdated(id) => {
                    let buses = state.shared_buses();

                    if let Some(b) = buses.get(&id) {
                        ops.push(bus_op(b));
                    }
                }
                ClientEvent::BusRemoved(id) => ops.push(Op::RemoveBus(id)),
                ClientEvent::BusInputUpdated(bus_id, port) => {
                    let buses = state.shared_buses();

                    if let Some(bi) = buses.get(&bus_id).and_then(|b| b.inputs.get(&port)) {
                        ops.push(bus_input_op(bus_id, port, bi));
                    }
                }
                ClientEvent::BusOutputUpdated(bus_id, port) => {
                    let buses = state.shared_buses();

                    if let Some(bo) = buses.get(&bus_id).and_then(|b| b.outputs.get(&port)) {
                        ops.push(Op::UpsertBusOutput {
                            bus_id,
                            to: port,
                            channels: bo.channels,
                        });
                    }
                }
                ClientEvent::PortsReordered => {
                    let ports = state.ports().lock();

                    for p in ports.values() {
                        ops.push(Op::SetPortOrder(p.id, p.order as i64));
                    }
                }
                ClientEvent::BusesReordered => {
                    let buses = state.shared_buses();

                    for b in buses.values() {
                        ops.push(Op::SetBusOrder(b.id, b.order as i64));
                    }
                }
                ClientEvent::DcaUpdated(id) => {
                    let dcas = state.dcas().lock();

                    if let Some(d) = dcas.get(&id) {
                        ops.push(dca_op(d));
                    }
                }
                ClientEvent::DcaConfigChanged(id, key) => {
                    let dcas = state.dcas().lock();

                    if let Some(value) = dcas
                        .get(&id)
                        .and_then(|d| ConfigField::from_key(&key).and_then(|f| d.config(f)))
                    {
                        ops.push(Op::UpsertDcaConfig { id, key, value });
                    }
                }
                ClientEvent::DcaRemoved(id) => ops.push(Op::RemoveDca(id)),
                ClientEvent::DcasReordered => {
                    let dcas = state.dcas().lock();

                    for d in dcas.values() {
                        ops.push(Op::SetDcaOrder(d.id, d.order as i64));
                    }
                }
                ClientEvent::DcaAssigned(dca_id, target, assigned) => {
                    ops.push(Op::AssignDcaTarget {
                        dca_id,
                        target,
                        assigned,
                    });
                }
                ClientEvent::ControlTargetAssigned(group_id, target) => {
                    ops.push(Op::AssignTarget(group_id, target));
                }
                ClientEvent::ControlTargetUnassigned(group_id, target) => {
                    ops.push(Op::UnassignTarget(group_id, target));
                }
                ClientEvent::ControlTargetRemoved(target) => {
                    ops.push(Op::RemoveTargetEverywhere(target));
                }
                ClientEvent::GraphLinkUpdated(id) => {
                    let graph_links = state.graph_links().lock();

                    if let Some(gl) = graph_links.get(&id) {
                        ops.push(Op::UpsertGraphLink {
                            id,
                            port: gl.port,
                            channel: i64::from(gl.channel),
                            direction: gl.direction,
                            node_name: gl.node_name.clone(),
                            port_name: gl.port_name.clone(),
                            object_path: gl.object_path.clone(),
                            enabled: gl.enabled,
                        });
                    }
                }
                ClientEvent::GraphLinkRemoved(id) => ops.push(Op::RemoveGraphLink(id)),
                ClientEvent::ConfigChanged(key) => {
                    let config = state.config().lock();

                    if let Some(payload) = config.get(&key) {
                        ops.push(Op::UpsertConfig {
                            key,
                            payload: payload.clone(),
                        });
                    }
                }
                ClientEvent::SessionUpdated(id) => {
                    // A session has no columns, so this is the whole row. Its
                    // name and colours follow as their own events.
                    if state.sessions().lock().contains_key(&id) {
                        ops.push(Op::UpsertSession(id));
                    }
                }
                ClientEvent::SessionConfigChanged(id, key) => {
                    let sessions = state.sessions().lock();

                    if let Some(value) = sessions
                        .get(&id)
                        .and_then(|s| ConfigField::from_key(&key).and_then(|f| s.config(f)))
                    {
                        ops.push(Op::UpsertSessionConfig { id, key, value });
                    }
                }
                ClientEvent::SessionSettingChanged(id, key) => {
                    let config = state.session_config().lock();

                    if let Some(payload) = config.get(&id).and_then(|settings| settings.get(&key)) {
                        ops.push(Op::UpsertSessionSetting {
                            id,
                            key,
                            payload: payload.clone(),
                        });
                    }
                }
                ClientEvent::SessionRemoved(id) => ops.push(Op::RemoveSession(id)),
                ClientEvent::PluginsChanged(host) | ClientEvent::PluginAdded(host, _) => {
                    // A structural change re-states the whole chain rather than
                    // a delta: a chain is a handful of rows, and re-stating it
                    // is what keeps `ord` consistent after a reorder without
                    // having to work out which slots actually moved.
                    let plugins = state.plugins().lock();

                    if let Some(chain) = plugins.get(&host) {
                        for p in chain {
                            push_plugin_ops(&mut ops, host, p);
                        }
                    }
                }
                ClientEvent::PluginSettingChanged {
                    host,
                    plugin_id,
                    key,
                    value,
                } => {
                    ops.push(Op::UpsertPluginSetting {
                        host,
                        id: plugin_id,
                        key: key.to_string(),
                        value,
                    });
                }
                ClientEvent::PluginRemoved(host, id) => {
                    // The settings go with it through the foreign key's cascade.
                    ops.push(Op::RemovePlugin { host, id });
                }
                ClientEvent::ExternalPortDiscovered(_)
                | ClientEvent::ExternalPortRemoved(_)
                | ClientEvent::RuntimeLinksChanged
                | ClientEvent::AnalyzerSettingChanged { .. }
                | ClientEvent::AnalyzerViewRemoved { .. }
                | ClientEvent::SessionPresenceChanged
                | ClientEvent::JoinSession(_)
                | ClientEvent::ForceQuantum(_) => {
                    // Live-only graph state, who is looking at what, and the
                    // command that writes the graph's quantum. What livemix
                    // *wants* of the clock is persisted as a config row like
                    // any other setting; the act of imposing it is not a thing
                    // to store, and neither is who is watching.
                }
            }
        }

        // Control state (gain/mute/solo) arrives via a coalescing dirty flag
        // rather than per-change events, so a knob drag is persisted as one
        // batched write per burst instead of one exclusive write per update.
        if client.take_state_dirty() {
            let ports = state.ports().lock();

            for p in ports.values() {
                ops.push(Op::UpsertPort {
                    id: p.id,
                    direction: p.direction,
                    ord: p.order as i64,
                    kind: p.kind,
                    gain: p.state.gain as f64,
                    trim: p.trim as f64,
                    balance: p.balance as f64,
                    mute: p.state.mute,
                    solo: p.state.solo,
                    analyze: p.analyze,
                    meter: p.meter_insertion,
                    monitor: p.monitor,
                });
            }

            drop(ports);

            // A DCA is nothing but a fader, so every knob-rate change it can
            // have is exactly the kind this flag exists to batch.
            let dcas = state.dcas().lock();

            for d in dcas.values() {
                ops.push(dca_op(d));
            }

            drop(dcas);

            let buses = state.shared_buses();

            for b in buses.values() {
                ops.push(bus_op(b));

                for (&port, bi) in b.inputs.iter() {
                    ops.push(bus_input_op(b.id, port, bi));
                }

                // A destination carries no state that a knob drag can move, but
                // it is re-stated with the rest of the bus so one pass writes
                // everything the bus is.
                for (&port, bo) in b.outputs.iter() {
                    ops.push(Op::UpsertBusOutput {
                        bus_id: b.id,
                        to: port,
                        channels: bo.channels,
                    });
                }
            }

            drop(buses);

            // Turning a plugin's knob is the same kind of change as turning a
            // fader, so it rides the same coalescing flag: a drag becomes one
            // batched write per burst rather than one per pixel.
            let plugins = state.plugins().lock();

            for (&host, chain) in plugins.iter() {
                for p in chain {
                    for (key, value) in p.settings() {
                        ops.push(Op::UpsertPluginSetting {
                            host,
                            id: p.id,
                            key: key.to_string(),
                            value: value.clone(),
                        });
                    }
                }
            }
        }

        if ops.is_empty() {
            return Ok(());
        }

        let mut w = self.pool.clone().exclusive().await?;
        blocking::spawn("db-apply", move || apply_ops(&mut w, ops)).await??;
        Ok(())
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
/// and still be read as the definition of what livemix stores — a migration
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
    // is the order the migrations must apply in — and which also puts the base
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
fn configure_connection(c: &mut sqll::Connection) -> Result<(), sqll::Error> {
    c.execute("PRAGMA foreign_keys = ON;")?;
    c.execute("PRAGMA journal_mode = WAL;")?;
    c.execute("PRAGMA synchronous = NORMAL;")?;
    c.execute("PRAGMA busy_timeout = 5000;")?;
    Ok(())
}

/// Apply a batch of ops to the write connection.
fn apply_ops(w: &mut Write, ops: Vec<Op>) -> Result<()> {
    for op in ops {
        match op {
            Op::UpsertConfig { key, payload } => {
                w.upsert_config.execute((key, payload))?;
            }
            Op::UpsertSession(id) => {
                w.upsert_session.execute((id,))?;
            }
            Op::UpsertSessionConfig { id, key, value } => {
                w.upsert_session_config.execute((id, key, value))?;
            }
            Op::UpsertSessionSetting { id, key, payload } => {
                w.upsert_session_setting.execute((id, key, payload))?;
            }
            Op::RemoveSession(id) => {
                // Both of a session's tables reference it, so the schema's
                // cascade takes its configuration and its settings with it.
                w.delete_session.execute((id,))?;
            }
            Op::UpsertPort {
                id,
                direction,
                ord,
                kind,
                gain,
                trim,
                balance,
                mute,
                solo,
                analyze,
                meter,
                monitor,
            } => {
                w.upsert_port.execute((
                    id, direction, ord, kind, gain, trim, balance, mute, solo, analyze, meter,
                    monitor,
                ))?;
            }
            Op::UpsertPortConfig { id, key, value } => {
                w.upsert_port_config.execute((id, key, value))?;
            }
            Op::UpsertBusConfig { id, key, value } => {
                w.upsert_bus_config.execute((id, key, value))?;
            }
            Op::RemovePort(id) => {
                w.delete_port.execute((id,))?;
                // Cascade: drop any graph links that referenced this port.
                w.delete_graph_links_for_port.execute((id,))?;
            }
            Op::SetPortOrder(id, ord) => {
                w.update_port_order.execute((ord, id))?;
            }
            Op::UpsertBus {
                id,
                ord,
                kind,
                gain,
                balance,
                mute,
                solo,
                meter,
                analyze,
            } => {
                w.upsert_bus
                    .execute((id, ord, kind, gain, balance, mute, solo, meter, analyze))?;
            }
            Op::RemoveBus(id) => {
                w.delete_bus.execute((id,))?;
                w.delete_bus_input_links_for_bus.execute((id,))?;
                w.delete_bus_output_links_for_bus.execute((id,))?;
            }
            Op::SetBusOrder(id, ord) => {
                w.update_bus_order.execute((ord, id))?;
            }
            Op::UpsertDca {
                id,
                ord,
                gain,
                mute,
                solo,
            } => {
                w.upsert_dca.execute((id, ord, gain, mute, solo))?;
            }
            Op::UpsertDcaConfig { id, key, value } => {
                w.upsert_dca_config.execute((id, key, value))?;
            }
            Op::RemoveDca(id) => {
                // Its configuration and its assignments go with it through the
                // schema's cascade; the control groups it sat in do not, so the
                // rows naming it are dropped and any group left with nothing in
                // it goes too.
                w.delete_dca.execute((id,))?;
                w.delete_dca_target_all.execute((id,))?;
                w.delete_empty_groups.execute(())?;
            }
            Op::SetDcaOrder(id, ord) => {
                w.update_dca_order.execute((ord, id))?;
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
            Op::UpsertBusInput {
                bus_id,
                from,
                enabled,
                gain,
                balance,
                mute,
                solo,
                analyze,
                meter,
                insertion,
                channels,
            } => {
                w.upsert_bus_input_link.execute((
                    bus_id, from, enabled, gain, balance, mute, solo, analyze, meter, insertion,
                    channels,
                ))?;
            }
            Op::UpsertBusOutput {
                bus_id,
                to,
                channels,
            } => {
                w.upsert_bus_output_link.execute((bus_id, to, channels))?;
            }
            Op::AssignTarget(group_id, target) => {
                w.insert_control_group.execute((group_id,))?;
                // Remove any existing identical target first to keep the
                // assignment idempotent, then insert.
                delete_target_in_group(w, group_id, target)?;

                match target {
                    ControlTarget::Port { id } => {
                        w.insert_control_target.execute((
                            group_id,
                            TARGET_PORT,
                            Some(id),
                            None::<BusId>,
                            None::<PortId>,
                            None::<PortId>,
                            None::<DcaId>,
                        ))?;
                    }
                    ControlTarget::BusInput { bus, port } => {
                        w.insert_control_target.execute((
                            group_id,
                            TARGET_BUS_INPUT,
                            None::<PortId>,
                            Some(bus),
                            Some(port),
                            None::<PortId>,
                            None::<DcaId>,
                        ))?;
                    }
                    ControlTarget::Bus { id } => {
                        w.insert_control_target.execute((
                            group_id,
                            TARGET_BUS,
                            None::<PortId>,
                            Some(id),
                            None::<PortId>,
                            None::<PortId>,
                            None::<DcaId>,
                        ))?;
                    }
                    ControlTarget::Dca { id } => {
                        w.insert_control_target.execute((
                            group_id,
                            TARGET_DCA,
                            None::<PortId>,
                            None::<BusId>,
                            None::<PortId>,
                            None::<PortId>,
                            Some(id),
                        ))?;
                    }
                }
            }
            Op::UnassignTarget(group_id, target) => {
                delete_target_in_group(w, group_id, target)?;
                w.delete_empty_groups.execute(())?;
            }
            Op::RemoveTargetEverywhere(target) => {
                match target {
                    ControlTarget::Port { id } => {
                        w.delete_port_target_all.execute((id,))?;
                    }
                    ControlTarget::BusInput { bus, port } => {
                        w.delete_bus_input_target_all.execute((bus, port))?;
                    }
                    ControlTarget::Bus { id } => {
                        w.delete_bus_target_all.execute((id,))?;
                    }
                    ControlTarget::Dca { id } => {
                        w.delete_dca_target_all.execute((id,))?;
                    }
                }
                w.delete_empty_groups.execute(())?;
            }
            Op::UpsertGraphLink {
                id,
                port,
                channel,
                direction,
                node_name,
                port_name,
                object_path,
                enabled,
            } => {
                w.upsert_graph_link.execute((
                    id,
                    port,
                    channel,
                    direction,
                    node_name,
                    port_name,
                    object_path,
                    enabled,
                ))?;
            }
            Op::RemoveGraphLink(id) => {
                w.delete_graph_link.execute((id,))?;
            }
            Op::UpsertPlugin {
                host,
                id,
                kind,
                insertion,
                ord,
                enabled,
            } => match host {
                ChainHost::Port { id: port_id } => {
                    w.upsert_port_plugin
                        .execute((id, port_id, kind, insertion, ord, enabled))?;
                }
                ChainHost::Bus { id: bus_id } => {
                    w.upsert_bus_plugin
                        .execute((id, bus_id, kind, insertion, ord, enabled))?;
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
                    w.upsert_port_plugin_setting.execute((id, key, value))?;
                }
                ChainHost::Bus { .. } => {
                    w.upsert_bus_plugin_setting.execute((id, key, value))?;
                }
            },
        }
    }

    Ok(())
}

/// The row for a bus, as both the event path and the bulk re-sync write it.
fn bus_op(b: &crate::shared::Bus) -> Op {
    Op::UpsertBus {
        id: b.id,
        ord: b.order as i64,
        kind: b.kind,
        gain: b.state.gain as f64,
        balance: b.balance as f64,
        mute: b.state.mute,
        solo: b.state.solo,
        meter: b.meter_insertion,
        analyze: b.analyze,
    }
}

/// The row for a DCA, as both the event path and the bulk re-sync write it.
fn dca_op(d: &crate::shared::Dca) -> Op {
    Op::UpsertDca {
        id: d.id,
        ord: d.order as i64,
        gain: d.state.gain as f64,
        mute: d.state.mute,
        solo: d.state.solo,
    }
}

/// The row for one source feeding a bus, as both the event path and the bulk
/// re-sync write it.
fn bus_input_op(bus_id: BusId, from: PortId, bi: &crate::shared::BusInput) -> Op {
    Op::UpsertBusInput {
        bus_id,
        from,
        enabled: bi.enabled,
        gain: bi.state.gain as f64,
        balance: bi.balance as f64,
        mute: bi.state.mute,
        solo: bi.state.solo,
        analyze: bi.analyze,
        meter: bi.meter_insertion,
        insertion: bi.insertion,
        channels: bi.channels,
    }
}

/// Queue the row for a plugin and a row for each of its settings.
fn push_plugin_ops(ops: &mut Vec<Op>, host: ChainHost, p: &crate::shared::Plugin) {
    ops.push(Op::UpsertPlugin {
        host,
        id: p.id,
        kind: p.kind,
        insertion: p.insertion,
        ord: p.order as i64,
        enabled: p.enabled,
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

/// Delete a single target from a specific control group.
fn delete_target_in_group(
    w: &mut Write,
    group_id: ControlGroupId,
    target: ControlTarget,
) -> Result<()> {
    match target {
        ControlTarget::Port { id } => {
            w.delete_port_target.execute((group_id, id))?;
        }
        ControlTarget::BusInput { bus, port } => {
            w.delete_bus_input_target.execute((group_id, bus, port))?;
        }
        ControlTarget::Bus { id } => {
            w.delete_bus_target.execute((group_id, id))?;
        }
        ControlTarget::Dca { id } => {
            w.delete_dca_target.execute((group_id, id))?;
        }
    }

    Ok(())
}

/// Load the full configuration from the read connection.
fn load_all(r: &mut Read) -> Result<Config> {
    let mut app_config = BTreeMap::new();
    let mut q = r.select_config.query()?;

    while let Some((key, payload)) = q.next()? {
        app_config.insert(key, payload);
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

    let mut q = r.select_sessions_config.query()?;

    while let Some((id, key, value)) = q.next()? {
        let Some(session) = sessions.get_mut(&id) else {
            continue;
        };

        session.set_config(key, &value);
    }

    let mut session_config: BTreeMap<SessionId, BTreeMap<String, String>> = BTreeMap::new();
    let mut q = r.select_session_config.query()?;

    while let Some((id, key, payload)) = q.next()? {
        session_config.entry(id).or_default().insert(key, payload);
    }

    let mut ports = Vec::new();
    let mut q = r.select_ports.query()?;

    while let Some((
        id,
        direction,
        ord,
        kind,
        gain,
        trim,
        balance,
        mute,
        solo,
        analyze,
        meter,
        monitor,
    )) = q.next()?
    {
        ports.push(Port {
            direction,
            id,
            order: ord as u32,
            // Everything keyed rather than columned starts at its default and is
            // filled in from the configuration table below.
            channel: Channel::default(),
            kind,
            style: Style::default(),
            name: String::new(),
            gain: gain as f32,
            trim: api::clamp_trim(trim as f32),
            balance: api::clamp_balance(balance as f32),
            mute: mute != 0,
            solo: solo != 0,
            analyze: analyze != 0,
            meter,
            // A monitor is somewhere a signal leaves for, so the flag means
            // nothing on an input port; a row that carries one anyway (hand
            // patched, or a port that changed direction) is read as off rather
            // than becoming a monitor nothing can hear.
            monitor: monitor != 0 && direction == Direction::Output,
        });
    }

    // A key this build has no field for is skipped rather than failing the load:
    // a database written by a newer build stays readable by an older one.
    let mut q = r.select_ports_config.query()?;

    while let Some((id, key, value)) = q.next()? {
        let Some(port) = ports.iter_mut().find(|p| p.id == id) else {
            continue;
        };

        port.set_config(key, &value);
    }

    let mut buses = BTreeMap::new();
    let mut q = r.select_buses.query()?;

    while let Some((id, ord, kind, gain, balance, mute, solo, meter, analyze)) = q.next()? {
        buses.insert(
            id,
            Bus {
                id,
                name: String::new(),
                style: Style::default(),
                order: ord as u32,
                kind,
                gain: gain as f32,
                balance: api::clamp_balance(balance as f32),
                mute: mute != 0,
                solo: solo != 0,
                meter,
                analyze: analyze != 0,
                inputs: BTreeMap::new(),
                outputs: BTreeMap::new(),
            },
        );
    }

    let mut q = r.select_buses_config.query()?;

    while let Some((id, key, value)) = q.next()? {
        let Some(bus) = buses.get_mut(&id) else {
            continue;
        };

        bus.set_config(key, &value);
    }

    let mut q = r.select_bus_input_links.query()?;

    while let Some((
        bus_id,
        from,
        enabled,
        gain,
        balance,
        mute,
        solo,
        analyze,
        meter,
        insertion,
        channels,
    )) = q.next()?
    {
        if let Some(bus) = buses.get_mut(&bus_id) {
            bus.inputs.insert(
                from,
                BusInput {
                    enabled: enabled != 0,
                    gain: gain as f32,
                    balance: api::clamp_balance(balance as f32),
                    mute: mute != 0,
                    solo: solo != 0,
                    analyze: analyze != 0,
                    meter,
                    insertion,
                    channels,
                },
            );
        }
    }

    let mut q = r.select_bus_output_links.query()?;

    while let Some((bus_id, to, channels)) = q.next()? {
        if let Some(bus) = buses.get_mut(&bus_id) {
            bus.outputs.insert(to, BusOutput { channels });
        }
    }

    let mut dcas = BTreeMap::new();
    let mut q = r.select_dcas.query()?;

    while let Some((id, ord, gain, mute, solo)) = q.next()? {
        dcas.insert(
            id,
            Dca {
                id,
                name: String::new(),
                style: Style::default(),
                order: ord as u32,
                gain: gain as f32,
                mute: mute != 0,
                solo: solo != 0,
                targets: BTreeSet::new(),
            },
        );
    }

    let mut q = r.select_dcas_config.query()?;

    while let Some((id, key, value)) = q.next()? {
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

    let mut groups = BTreeMap::new();
    let mut q = r.select_groups.query()?;

    while let Some((id,)) = q.next()? {
        groups.insert(
            id,
            ControlGroup {
                id,
                targets: BTreeSet::new(),
            },
        );
    }

    let mut q = r.select_targets.query()?;

    // `to_port` is only ever written by a target kind that names a destination;
    // none does today, so it is read past.
    while let Some((group_id, kind, port_id, bus_id, from, _, dca_id)) = q.next()? {
        let target = match kind {
            TARGET_PORT => {
                let Some(id) = port_id else {
                    continue;
                };
                ControlTarget::Port { id }
            }
            TARGET_BUS_INPUT => {
                let (Some(bus), Some(port)) = (bus_id, from) else {
                    continue;
                };
                ControlTarget::BusInput { bus, port }
            }
            TARGET_BUS => {
                let Some(id) = bus_id else {
                    continue;
                };
                ControlTarget::Bus { id }
            }
            TARGET_DCA => {
                let Some(id) = dca_id else {
                    continue;
                };
                ControlTarget::Dca { id }
            }
            _ => continue,
        };

        if let Some(group) = groups.get_mut(&group_id) {
            group.targets.insert(target);
        }
    }

    let control_groups = groups
        .into_values()
        .filter(|g| !g.targets.is_empty())
        .collect();

    let mut graph_links = Vec::new();
    let mut q = r.select_graph_links.query()?;

    while let Some((id, port, channel, direction, node_name, port_name, object_path, enabled)) =
        q.next()?
    {
        graph_links.push(GraphLink {
            id,
            port,
            channel: channel.try_into().unwrap_or(0),
            direction,
            node_name,
            port_name,
            object_path,
            enabled: enabled != 0,
        });
    }

    // Settings are read in one pass per table and joined onto their plugins in
    // memory, rather than a query per plugin.
    let mut port_settings = load_settings(r.select_port_plugin_settings.query()?)?;
    let mut plugins: BTreeMap<ChainHost, Vec<Plugin>> = BTreeMap::new();
    let mut q = r.select_port_plugins.query()?;

    while let Some((id, port_id, kind, insertion, ord, enabled)) = q.next()? {
        let Ok(kind) = PluginKind::from_str(&kind) else {
            tracing::warn!(?id, kind, "Skipping port plugin of unknown kind");
            continue;
        };

        plugins
            .entry(ChainHost::Port { id: port_id })
            .or_default()
            .push(Plugin {
                id,
                kind,
                insertion,
                order: ord as u32,
                enabled: enabled != 0,
                settings: port_settings.remove(&id).unwrap_or_default(),
            });
    }

    let mut bus_settings = load_settings(r.select_bus_plugin_settings.query()?)?;
    let mut q = r.select_bus_plugins.query()?;

    while let Some((id, bus_id, kind, insertion, ord, enabled)) = q.next()? {
        let Ok(kind) = PluginKind::from_str(&kind) else {
            tracing::warn!(?id, kind, "Skipping bus plugin of unknown kind");
            continue;
        };

        plugins
            .entry(ChainHost::Bus { id: bus_id })
            .or_default()
            .push(Plugin {
                id,
                kind,
                insertion,
                order: ord as u32,
                enabled: enabled != 0,
                settings: bus_settings.remove(&id).unwrap_or_default(),
            });
    }

    // Chain order is what the audio path processes in, so it is established
    // here rather than being assumed of the rows.
    for chain in plugins.values_mut() {
        chain.sort_by_key(|p| (p.order, p.id));
    }

    Ok(Config {
        config: app_config,
        sessions,
        session_config,
        ports,
        buses,
        dcas,
        control_groups,
        graph_links,
        plugins,
    })
}

/// Collect a settings table into a map per plugin.
fn load_settings(
    mut q: sqll::BoundStatement<'_, (), (PluginId, String, ConfigValue)>,
) -> Result<BTreeMap<PluginId, BTreeMap<ConfigKey, ConfigValue>>> {
    let mut settings: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();

    while let Some((plugin_id, key, value)) = q.next()? {
        let Ok(key) = key.parse::<ConfigKey>() else {
            tracing::warn!(?plugin_id, key, "Skipping invalid plugin setting key");
            continue;
        };

        settings.entry(plugin_id).or_default().insert(key, value);
    }

    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn load_initializes_and_persists_default() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        let db = Db::open(&path)?;
        let config = db.load().await?;
        assert_eq!(config.buses.len(), 1, "default config has a single bus");
        let first_id = *config.buses.keys().next().unwrap();
        drop(db);

        // Re-opening must read back the persisted default bus rather than
        // generating a new one.
        let db = Db::open(&path)?;
        let reloaded = db.load().await?;
        assert_eq!(reloaded.buses.len(), 1);
        assert_eq!(*reloaded.buses.keys().next().unwrap(), first_id);
        Ok(())
    }

    #[tokio::test]
    async fn json_config_roundtrips_by_key() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Db::open(dir.path().join("config.db"))?;
        db.load().await?;

        let payload =
            r#"{"version":1,"windows":[{"kind":"rta","floating":true,"minimized":false}]}"#;

        {
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(
                &mut w,
                vec![Op::UpsertConfig {
                    key: "layout".to_owned(),
                    payload: payload.to_owned(),
                }],
            )?;
        }

        let config = db.load().await?;
        assert_eq!(
            config.config.get("layout").map(String::as_str),
            Some(payload)
        );
        Ok(())
    }

    #[tokio::test]
    async fn migrations_are_recorded_and_idempotent() -> Result<()> {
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

    /// An empty database is built by the base schema alone, and every later
    /// migration is recorded without being run.
    ///
    /// That the open *succeeded* is most of the assertion: the base schema is
    /// complete, so every migration after it adds something the base already
    /// declares, and running one against a fresh database would fail on a
    /// duplicate column or an existing table. The rest checks the schema is
    /// actually there rather than merely claimed.
    #[tokio::test]
    async fn an_empty_database_takes_only_the_base_schema() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        let db = Db::open(&path)?;
        drop(db);

        let c = OpenOptions::new().read_write().no_mutex().open(&path)?;

        let mut q = c.prepare("SELECT count(*) FROM pragma_table_info('ports') WHERE name = ?")?;
        q.bind("monitor")?;
        assert_eq!(
            q.next::<i64>()?,
            Some(1),
            "the base schema declares monitor"
        );

        let mut q =
            c.prepare("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?")?;
        q.bind("dcas")?;
        assert_eq!(q.next::<i64>()?, Some(1), "the base schema declares dcas");

        // And there is more than one migration, or none of the above says
        // anything about the two routes being different.
        assert!(Migrations::iter().count() > 1);
        Ok(())
    }

    /// Which route a database takes is decided by whether it holds anything at
    /// all, asked before the bookkeeping table exists so the question is not
    /// circular.
    #[test]
    fn emptiness_is_decided_by_what_is_actually_there() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        let c = OpenOptions::new()
            .read_write()
            .create()
            .no_mutex()
            .open(&path)?;

        assert!(is_empty(&c)?, "a database with nothing in it is empty");

        c.execute("CREATE TABLE anything (id INTEGER PRIMARY KEY)")?;
        assert!(!is_empty(&c)?, "one table is enough to hold a schema");

        Ok(())
    }

    #[tokio::test]
    async fn layout_and_insertion_columns_default() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        let db = Db::open(&path)?;

        // Insert rows without mentioning the insertion columns, so the schema's
        // column DEFAULT is what ends up stored.
        {
            let c = OpenOptions::new().read_write().no_mutex().open(&path)?;
            c.execute("INSERT INTO ports (id, direction) VALUES (1, 1)")?;
            c.execute("INSERT INTO ports (id, direction) VALUES (2, 2)")?;
            c.execute("INSERT INTO buses (id) VALUES (1)")?;
            c.execute("INSERT INTO bus_input_links (bus_id, from_port) VALUES (1, 1)")?;
            c.execute("INSERT INTO bus_output_links (bus_id, to_port) VALUES (1, 2)")?;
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

        assert_eq!(config.buses[&BusId::new(1)].kind, Kind::Unknown);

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
        Ok(())
    }

    #[tokio::test]
    async fn port_roundtrips_through_sql() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Db::open(dir.path().join("config.db"))?;

        {
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertPort {
                        id: PortId::new(42),
                        direction: Direction::Input,
                        ord: 3,
                        kind: Kind::Stereo,
                        gain: 0.5,
                        trim: 2.0,
                        balance: -0.5,
                        mute: true,
                        solo: false,
                        analyze: true,
                        meter: Insertion::PreFader,
                        monitor: false,
                    },
                    // Name, channel and the colours are keyed rather than
                    // columned, so they are written as their own rows.
                    Op::UpsertPortConfig {
                        id: PortId::new(42),
                        key: ConfigField::Name.key(),
                        value: ConfigValue::Text("Test".to_owned()),
                    },
                    Op::UpsertPortConfig {
                        id: PortId::new(42),
                        key: ConfigField::Channel.key(),
                        value: ConfigValue::Text("FL".to_owned()),
                    },
                    Op::UpsertPortConfig {
                        id: PortId::new(42),
                        key: ConfigField::TextColor.key(),
                        value: ConfigValue::Text("#aabbcc".to_owned()),
                    },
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
        assert!(p.mute);
        assert!(!p.solo);
        assert!(p.analyze);
        assert_eq!(p.meter, Insertion::PreFader);
        assert!((p.gain - 0.5).abs() < f32::EPSILON);
        assert!((p.trim - 2.0).abs() < f32::EPSILON);
        assert!((p.balance + 0.5).abs() < f32::EPSILON);
        Ok(())
    }

    #[tokio::test]
    async fn control_target_roundtrips() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Db::open(dir.path().join("config.db"))?;

        let group = ControlGroupId::new(7);
        let target = ControlTarget::Port {
            id: PortId::new(99),
        };

        {
            let mut w = db.pool.clone().exclusive().await?;
            // The target references a port, so it must exist first; foreign
            // keys now enforce this.
            apply_ops(
                &mut w,
                vec![Op::UpsertPort {
                    id: PortId::new(99),
                    direction: Direction::Input,
                    ord: 0,
                    kind: Kind::Mono,
                    gain: 1.0,
                    trim: 1.0,
                    balance: 0.0,
                    mute: false,
                    solo: false,
                    analyze: false,
                    meter: Insertion::PostFader,
                    monitor: false,
                }],
            )?;
            apply_ops(&mut w, vec![Op::AssignTarget(group, target)])?;
            // Assigning the same target twice must not duplicate it.
            apply_ops(&mut w, vec![Op::AssignTarget(group, target)])?;
        }

        let config = db.load().await?;
        let g = config
            .control_groups
            .iter()
            .find(|g| g.id == group)
            .expect("group persisted");
        assert_eq!(g.targets.len(), 1);
        assert!(g.targets.contains(&target));

        // Unassigning removes the target and the now-empty group.
        {
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(&mut w, vec![Op::UnassignTarget(group, target)])?;
        }

        let config = db.load().await?;
        assert!(config.control_groups.iter().all(|g| g.id != group));
        Ok(())
    }

    /// A minimal port row, for tests that only need a host to hang things off.
    fn test_port(id: u64) -> Op {
        Op::UpsertPort {
            id: PortId::new(id),
            direction: Direction::Input,
            ord: 0,
            kind: Kind::Mono,
            gain: 1.0,
            trim: 1.0,
            balance: 0.0,
            mute: false,
            solo: false,
            analyze: false,
            meter: Insertion::PostFader,
            monitor: false,
        }
    }

    fn test_bus(id: u64) -> Op {
        Op::UpsertBus {
            id: BusId::new(id),
            ord: 0,
            kind: Kind::Mono,
            gain: 1.0,
            balance: 0.0,
            mute: false,
            solo: false,
            meter: Insertion::PostFader,
            analyze: false,
        }
    }

    #[tokio::test]
    async fn plugins_roundtrip_on_both_kinds_of_host() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Db::open(dir.path().join("config.db"))?;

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
                        insertion: Insertion::PreFader,
                        ord: 0,
                        enabled: true,
                    },
                    Op::UpsertPluginSetting {
                        host: port_host,
                        id: PluginId::new(100),
                        key: "highpass.freq".to_owned(),
                        value: ConfigValue::Float(120.0),
                    },
                    Op::UpsertPluginSetting {
                        host: port_host,
                        id: PluginId::new(100),
                        key: "highpass.enabled".to_owned(),
                        value: ConfigValue::Int(1),
                    },
                    Op::UpsertPlugin {
                        host: bus_host,
                        id: PluginId::new(200),
                        kind: PluginKind::Compressor,
                        insertion: Insertion::PostFader,
                        ord: 3,
                        enabled: false,
                    },
                ],
            )?;
        }

        let config = db.load().await?;

        let port_chain = &config.plugins[&port_host];
        assert_eq!(port_chain.len(), 1);
        assert_eq!(port_chain[0].kind, PluginKind::Eq);
        assert_eq!(port_chain[0].insertion, Insertion::PreFader);
        assert!(port_chain[0].enabled);

        // An `ANY` column keeps what it was given: a discrete parameter must not
        // come back as a real, or it stops being discrete.
        let highpass_freq = "highpass.freq".parse::<ConfigKey>().unwrap();
        let highpass_enabled = "highpass.enabled".parse::<ConfigKey>().unwrap();
        assert_eq!(
            port_chain[0].settings.get(&highpass_freq),
            Some(&ConfigValue::Float(120.0))
        );
        assert_eq!(
            port_chain[0].settings.get(&highpass_enabled),
            Some(&ConfigValue::Int(1))
        );

        let bus_chain = &config.plugins[&bus_host];
        assert_eq!(bus_chain.len(), 1);
        assert_eq!(bus_chain[0].kind, PluginKind::Compressor);
        assert_eq!(bus_chain[0].order, 3);
        assert!(!bus_chain[0].enabled);
        assert!(bus_chain[0].settings.is_empty());

        Ok(())
    }

    #[tokio::test]
    async fn removing_a_plugin_takes_its_settings_with_it() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Db::open(dir.path().join("config.db"))?;

        let host = ChainHost::Port {
            id: PortId::new(10),
        };

        let settings = || -> Result<i64> {
            let c = OpenOptions::new()
                .read_write()
                .no_mutex()
                .open(dir.path().join("config.db"))?;
            let mut q = c.prepare("SELECT COUNT(*) FROM port_plugin_settings")?;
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
                        insertion: Insertion::PreFader,
                        ord: 0,
                        enabled: true,
                    },
                    Op::UpsertPluginSetting {
                        host,
                        id: PluginId::new(100),
                        key: "threshold".to_owned(),
                        value: ConfigValue::Float(-30.0),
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
                        insertion: Insertion::PreFader,
                        ord: 0,
                        enabled: true,
                    },
                    Op::UpsertPluginSetting {
                        host,
                        id: PluginId::new(101),
                        key: "output.gain".to_owned(),
                        value: ConfigValue::Float(3.0),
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
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");
        let db = Db::open(&path)?;

        {
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(&mut w, vec![test_port(10)])?;
        }

        {
            let c = OpenOptions::new().read_write().no_mutex().open(&path)?;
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
        let dir = tempfile::tempdir()?;
        let db = Db::open(dir.path().join("config.db"))?;

        {
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(
                &mut w,
                vec![Op::UpsertBus {
                    id: BusId::new(1),
                    ord: 0,
                    kind: Kind::Stereo,
                    gain: 0.25,
                    balance: 0.0,
                    mute: true,
                    solo: false,
                    meter: Insertion::PreFader,
                    analyze: true,
                }],
            )?;
        }

        let config = db.load().await?;
        let bus = &config.buses[&BusId::new(1)];

        assert!((bus.gain - 0.25).abs() < f32::EPSILON);
        assert!(bus.mute);
        assert!(!bus.solo);
        assert_eq!(bus.meter, Insertion::PreFader);
        assert!(bus.analyze);
        Ok(())
    }

    #[tokio::test]
    async fn deleting_a_port_cascades_to_dependents() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Db::open(dir.path().join("config.db"))?;

        let port = |id: u64| Op::UpsertPort {
            id: PortId::new(id),
            direction: Direction::Input,
            ord: 0,
            kind: Kind::Mono,
            gain: 1.0,
            trim: 1.0,
            balance: 0.0,
            mute: false,
            solo: false,
            analyze: false,
            meter: Insertion::PostFader,
            monitor: false,
        };

        {
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertBus {
                        id: BusId::new(1),
                        ord: 0,
                        kind: Kind::Stereo,
                        gain: 1.0,
                        balance: 0.0,
                        mute: false,
                        solo: false,
                        meter: Insertion::PostFader,
                        analyze: false,
                    },
                    port(10),
                    port(20),
                    Op::UpsertBusInput {
                        bus_id: BusId::new(1),
                        from: PortId::new(10),
                        enabled: true,
                        gain: 1.0,
                        balance: 0.0,
                        mute: false,
                        solo: false,
                        analyze: false,
                        meter: Insertion::PostFader,
                        insertion: Insertion::PostFader,
                        channels: ChannelMap::AUTO,
                    },
                    Op::UpsertBusOutput {
                        bus_id: BusId::new(1),
                        to: PortId::new(20),
                        channels: ChannelMap::AUTO,
                    },
                    Op::AssignTarget(
                        ControlGroupId::new(5),
                        ControlTarget::Port {
                            id: PortId::new(10),
                        },
                    ),
                    Op::UpsertGraphLink {
                        id: GraphLinkId::new(1),
                        port: PortId::new(10),
                        channel: 0,
                        direction: Direction::Input,
                        node_name: "node".to_owned(),
                        port_name: "port".to_owned(),
                        object_path: None,
                        enabled: true,
                    },
                ],
            )?;
        }

        let config = db.load().await?;
        assert_eq!(config.buses[&BusId::new(1)].inputs.len(), 1);
        assert_eq!(config.buses[&BusId::new(1)].outputs.len(), 1);
        assert_eq!(config.control_groups.len(), 1);
        assert_eq!(config.graph_links.len(), 1);

        // Removing port 10 cascades through the foreign keys to the bus input
        // link, control target and graph link that reference it. The bus link
        // and control target have no manual cleanup on `RemovePort`, so their
        // removal is the cascade at work.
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
        assert!(config.control_groups.is_empty(), "control target cascaded");
        assert!(config.graph_links.is_empty(), "graph link cascaded");
        assert_eq!(config.ports.len(), 1, "the unrelated port remains");
        assert_eq!(config.buses.len(), 1, "the bus remains");

        Ok(())
    }
}
