//! Persistence for the mixer configuration.
//!
//! The configuration lives in a small SQLite database accessed through a
//! [`sqll::Pool`]. State is written incrementally as change events arrive from
//! the shared client (see [`Db::apply`]) rather than rewriting the whole file,
//! and read back once at startup (see [`Db::load`]).

use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use api::{
    BusId, Channel, ChannelMap, Color, ControlGroupId, ControlTarget, Direction, GraphLinkId,
    Insertion, Kind, Link, PortId,
};
use rust_embed::RustEmbed;
use sqll::{OpenOptions, Pool, PoolBuilder, Statements, TypedStatement};
use tokio::task::spawn_blocking;

use crate::SharedClient;
use crate::config::{Bus, BusLink, Config, ControlGroup, GraphLink, Port};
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
const TARGET_BUS_LINK: i64 = 1;

/// Read-only prepared statements.
#[derive(Statements)]
#[sql(read_only)]
struct Read {
    #[sql = "SELECT id, direction, ord, channel, kind, color, name, gain, trim, balance, mute, solo, analyze, meter FROM ports"]
    select_ports: TypedStatement<
        (),
        (
            PortId,
            String,
            i64,
            String,
            Kind,
            String,
            String,
            f64,
            f64,
            f64,
            i64,
            i64,
            i64,
            Insertion,
        ),
    >,
    #[sql = "SELECT id, name, ord, kind, gain, balance, analyze FROM buses"]
    select_buses: TypedStatement<(), (BusId, String, i64, Kind, f64, f64, i64)>,
    #[sql = "SELECT bus_id, from_port, to_port, enabled, gain, mute, solo, meter, insertion, channels FROM bus_links"]
    select_bus_links: TypedStatement<
        (),
        (
            BusId,
            PortId,
            PortId,
            i64,
            f64,
            i64,
            i64,
            Insertion,
            Insertion,
            ChannelMap,
        ),
    >,
    #[sql = "SELECT id FROM control_groups"]
    select_groups: TypedStatement<(), (ControlGroupId,)>,
    #[sql = "SELECT group_id, kind, port_id, bus_id, from_port, to_port FROM control_targets"]
    select_targets: TypedStatement<
        (),
        (
            ControlGroupId,
            i64,
            Option<PortId>,
            Option<BusId>,
            Option<PortId>,
            Option<PortId>,
        ),
    >,
    #[sql = "SELECT id, port_id, channel, direction, node_name, port_name, object_path, enabled FROM graph_links"]
    select_graph_links: TypedStatement<
        (),
        (
            GraphLinkId,
            PortId,
            i64,
            String,
            String,
            String,
            Option<String>,
            i64,
        ),
    >,
}

/// Read/write prepared statements. Embeds the read statements so a write guard
/// can also read.
#[derive(Statements)]
struct Write {
    #[sql = "INSERT INTO ports (id, direction, ord, channel, kind, color, name, gain, trim, balance, mute, solo, analyze, meter)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET"]
    #[sql = "direction = excluded.direction, ord = excluded.ord, channel = excluded.channel,"]
    #[sql = "kind = excluded.kind, color = excluded.color, name = excluded.name,"]
    #[sql = "gain = excluded.gain, trim = excluded.trim, balance = excluded.balance,"]
    #[sql = "mute = excluded.mute, solo = excluded.solo, analyze = excluded.analyze,"]
    #[sql = "meter = excluded.meter"]
    upsert_port: TypedStatement<
        (
            PortId,
            String,
            i64,
            String,
            Kind,
            String,
            String,
            f64,
            f64,
            f64,
            bool,
            bool,
            bool,
            Insertion,
        ),
        (),
    >,
    #[sql = "DELETE FROM ports WHERE id = ?"]
    delete_port: TypedStatement<(PortId,), ()>,
    #[sql = "UPDATE ports SET ord = ? WHERE id = ?"]
    update_port_order: TypedStatement<(i64, PortId), ()>,

    #[sql = "INSERT INTO buses (id, name, ord, kind, gain, balance, analyze) VALUES (?, ?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET name = excluded.name, ord = excluded.ord,"]
    #[sql = "kind = excluded.kind, gain = excluded.gain, balance = excluded.balance,"]
    #[sql = "analyze = excluded.analyze"]
    upsert_bus: TypedStatement<(BusId, String, i64, Kind, f64, f64, bool), ()>,
    #[sql = "DELETE FROM buses WHERE id = ?"]
    delete_bus: TypedStatement<(BusId,), ()>,
    #[sql = "DELETE FROM bus_links WHERE bus_id = ?"]
    delete_bus_links_for_bus: TypedStatement<(BusId,), ()>,
    #[sql = "UPDATE buses SET ord = ? WHERE id = ?"]
    update_bus_order: TypedStatement<(i64, BusId), ()>,

    #[sql = "INSERT INTO bus_links (bus_id, from_port, to_port, enabled, gain, mute, solo, meter, insertion, channels)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(bus_id, from_port, to_port) DO UPDATE SET"]
    #[sql = "enabled = excluded.enabled, gain = excluded.gain, mute = excluded.mute,"]
    #[sql = "solo = excluded.solo, meter = excluded.meter, insertion = excluded.insertion,"]
    #[sql = "channels = excluded.channels"]
    upsert_bus_link: TypedStatement<
        (
            BusId,
            PortId,
            PortId,
            bool,
            f64,
            bool,
            bool,
            Insertion,
            Insertion,
            ChannelMap,
        ),
        (),
    >,

    #[sql = "INSERT INTO control_groups (id) VALUES (?) ON CONFLICT(id) DO NOTHING"]
    insert_control_group: TypedStatement<(ControlGroupId,), ()>,
    #[sql = "INSERT INTO control_targets (group_id, kind, port_id, bus_id, from_port, to_port)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?)"]
    insert_control_target: TypedStatement<
        (
            ControlGroupId,
            i64,
            Option<PortId>,
            Option<BusId>,
            Option<PortId>,
            Option<PortId>,
        ),
        (),
    >,
    #[sql = "DELETE FROM control_targets WHERE group_id = ? AND kind = 0 AND port_id = ?"]
    delete_port_target: TypedStatement<(ControlGroupId, PortId), ()>,
    #[sql = "DELETE FROM control_targets"]
    #[sql = "WHERE group_id = ? AND kind = 1 AND bus_id = ? AND from_port = ? AND to_port = ?"]
    delete_bus_link_target: TypedStatement<(ControlGroupId, BusId, PortId, PortId), ()>,
    #[sql = "DELETE FROM control_targets WHERE kind = 0 AND port_id = ?"]
    delete_port_target_all: TypedStatement<(PortId,), ()>,
    #[sql = "DELETE FROM control_targets WHERE kind = 1 AND bus_id = ? AND from_port = ? AND to_port = ?"]
    delete_bus_link_target_all: TypedStatement<(BusId, PortId, PortId), ()>,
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
            String,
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
}

/// A single persisted change, produced by draining client events and applied to
/// the write connection in one batch.
enum Op {
    UpsertPort {
        id: PortId,
        direction: String,
        ord: i64,
        channel: String,
        kind: Kind,
        color: String,
        name: String,
        gain: f64,
        trim: f64,
        balance: f64,
        mute: bool,
        solo: bool,
        analyze: bool,
        meter: Insertion,
    },
    RemovePort(PortId),
    SetPortOrder(PortId, i64),
    UpsertBus {
        id: BusId,
        name: String,
        ord: i64,
        kind: Kind,
        gain: f64,
        balance: f64,
        analyze: bool,
    },
    RemoveBus(BusId),
    SetBusOrder(BusId, i64),
    UpsertLink {
        bus_id: BusId,
        from: PortId,
        to: PortId,
        enabled: bool,
        gain: f64,
        mute: bool,
        solo: bool,
        meter: Insertion,
        insertion: Insertion,
        channels: ChannelMap,
    },
    AssignTarget(ControlGroupId, ControlTarget),
    UnassignTarget(ControlGroupId, ControlTarget),
    RemoveTargetEverywhere(ControlTarget),
    UpsertGraphLink {
        id: GraphLinkId,
        port: PortId,
        channel: i64,
        direction: String,
        node_name: String,
        port_name: String,
        object_path: Option<String>,
        enabled: bool,
    },
    RemoveGraphLink(GraphLinkId),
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
        let config = spawn_blocking(move || load_all(&mut r)).await??;

        if config.ports.is_empty() && config.buses.is_empty() && config.control_groups.is_empty() {
            let config = Config::new();
            self.persist_initial(&config).await?;
            return Ok(config);
        }

        Ok(config)
    }

    /// Persist the buses of a freshly created default configuration.
    async fn persist_initial(&self, config: &Config) -> Result<()> {
        let buses: Vec<(BusId, String, i64, Kind, f64, f64, bool)> = config
            .buses
            .values()
            .map(|b| {
                (
                    b.id,
                    b.name.clone(),
                    b.order as i64,
                    b.kind,
                    b.gain as f64,
                    b.balance as f64,
                    b.analyze,
                )
            })
            .collect();

        let mut w = self.pool.clone().exclusive().await?;

        spawn_blocking(move || {
            for (id, name, ord, kind, gain, balance, analyze) in buses {
                w.upsert_bus
                    .execute((id, name, ord, kind, gain, balance, analyze))?;
            }
            Ok::<_, anyhow::Error>(())
        })
        .await??;

        Ok(())
    }

    /// Drain pending change events from the client and persist them.
    pub(crate) async fn apply(&self, client: &SharedClient) -> Result<()> {
        let state = client.shared();
        let mut ops = Vec::new();

        while let Some(ev) = client.next() {
            match ev {
                ClientEvent::PortUpdated(id) => {
                    let ports = state.shared_ports();

                    if let Some(p) = ports.get(id) {
                        ops.push(Op::UpsertPort {
                            id,
                            direction: p.direction.short().to_owned(),
                            ord: p.order as i64,
                            channel: p.channel.as_prop_value().into_owned(),
                            kind: p.kind,
                            color: p.color.to_string(),
                            name: p.name.clone(),
                            gain: p.state.gain as f64,
                            trim: p.trim as f64,
                            balance: p.balance as f64,
                            mute: p.state.mute,
                            solo: p.state.solo,
                            analyze: p.analyze,
                            meter: p.meter_insertion,
                        });
                    }
                }
                ClientEvent::PortRemoved(id) => ops.push(Op::RemovePort(id)),
                ClientEvent::BusUpdated(id) => {
                    let buses = state.shared_buses();

                    if let Some(b) = buses.get(&id) {
                        ops.push(Op::UpsertBus {
                            id,
                            name: b.name.clone(),
                            ord: b.order as i64,
                            kind: b.kind,
                            gain: b.gain as f64,
                            balance: b.balance as f64,
                            analyze: b.analyze,
                        });
                    }
                }
                ClientEvent::BusRemoved(id) => ops.push(Op::RemoveBus(id)),
                ClientEvent::LinkUpdated(bus_id, link) => {
                    let buses = state.shared_buses();

                    if let Some(bl) = buses.get(&bus_id).and_then(|b| b.links.get(&link)) {
                        ops.push(Op::UpsertLink {
                            bus_id,
                            from: link.from,
                            to: link.to,
                            enabled: bl.enabled,
                            gain: bl.state.gain as f64,
                            mute: bl.state.mute,
                            solo: bl.state.solo,
                            meter: bl.meter_insertion,
                            insertion: bl.insertion,
                            channels: bl.channels,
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
                            direction: gl.direction.short().to_owned(),
                            node_name: gl.node_name.clone(),
                            port_name: gl.port_name.clone(),
                            object_path: gl.object_path.clone(),
                            enabled: gl.enabled,
                        });
                    }
                }
                ClientEvent::GraphLinkRemoved(id) => ops.push(Op::RemoveGraphLink(id)),
                ClientEvent::ExternalPortDiscovered(_)
                | ClientEvent::ExternalPortRemoved(_)
                | ClientEvent::RuntimeLinksChanged => {
                    // Live-only graph state; never persisted.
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
                    direction: p.direction.short().to_owned(),
                    ord: p.order as i64,
                    channel: p.channel.as_prop_value().into_owned(),
                    kind: p.kind,
                    color: p.color.to_string(),
                    name: p.name.clone(),
                    gain: p.state.gain as f64,
                    trim: p.trim as f64,
                    balance: p.balance as f64,
                    mute: p.state.mute,
                    solo: p.state.solo,
                    analyze: p.analyze,
                    meter: p.meter_insertion,
                });
            }

            drop(ports);

            let buses = state.shared_buses();

            for b in buses.values() {
                ops.push(Op::UpsertBus {
                    id: b.id,
                    name: b.name.clone(),
                    ord: b.order as i64,
                    kind: b.kind,
                    gain: b.gain as f64,
                    balance: b.balance as f64,
                    analyze: b.analyze,
                });

                for (link, bl) in b.links.iter() {
                    ops.push(Op::UpsertLink {
                        bus_id: b.id,
                        from: link.from,
                        to: link.to,
                        enabled: bl.enabled,
                        gain: bl.state.gain as f64,
                        mute: bl.state.mute,
                        solo: bl.state.solo,
                        meter: bl.meter_insertion,
                        insertion: bl.insertion,
                        channels: bl.channels,
                    });
                }
            }
        }

        if ops.is_empty() {
            return Ok(());
        }

        let mut w = self.pool.clone().exclusive().await?;
        spawn_blocking(move || apply_ops(&mut w, ops)).await??;
        Ok(())
    }
}

/// Apply every embedded migration that has not run yet, in filename order,
/// recording each in the `migrations` table so it runs exactly once across the
/// lifetime of a database.
fn do_migrations(c: &sqll::Connection) -> Result<()> {
    c.execute(MIGRATIONS_INIT)
        .context("Creating migrations table")?;

    let mut select = c.prepare("SELECT 1 FROM migrations WHERE id = ?")?;
    let mut insert = c.prepare("INSERT INTO migrations (id, applied_at) VALUES (?, ?)")?;

    // Filenames sort chronologically thanks to the date-prefixed naming, which
    // is the order the migrations must apply in.
    let mut ids: Vec<_> = Migrations::iter().collect();
    ids.sort();

    for file in ids {
        let id = file.as_ref();

        let result: Result<()> = (|| {
            select.reset()?;
            select.bind(id)?;

            if select.next::<i64>()?.is_some() {
                tracing::debug!(id, "Migration already applied");
                return Ok(());
            }

            let asset =
                Migrations::get(id).with_context(|| format!("Migration file not found: {id}"))?;

            let sql = std::str::from_utf8(asset.data.as_ref())
                .with_context(|| format!("Migration {id} is not valid UTF-8"))?;

            c.execute(sql)
                .with_context(|| format!("Executing migration {id}"))?;

            let applied_at = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;

            insert.reset()?;
            insert
                .execute((id, applied_at))
                .with_context(|| format!("Recording migration {id}"))?;

            tracing::info!(id, "Migration applied");
            Ok(())
        })();

        result.with_context(|| format!("Migration {id}"))?;
    }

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
            Op::UpsertPort {
                id,
                direction,
                ord,
                channel,
                kind,
                color,
                name,
                gain,
                trim,
                balance,
                mute,
                solo,
                analyze,
                meter,
            } => {
                w.upsert_port.execute((
                    id, direction, ord, channel, kind, color, name, gain, trim, balance, mute,
                    solo, analyze, meter,
                ))?;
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
                name,
                ord,
                kind,
                gain,
                balance,
                analyze,
            } => {
                w.upsert_bus
                    .execute((id, name, ord, kind, gain, balance, analyze))?;
            }
            Op::RemoveBus(id) => {
                w.delete_bus.execute((id,))?;
                w.delete_bus_links_for_bus.execute((id,))?;
            }
            Op::SetBusOrder(id, ord) => {
                w.update_bus_order.execute((ord, id))?;
            }
            Op::UpsertLink {
                bus_id,
                from,
                to,
                enabled,
                gain,
                mute,
                solo,
                meter,
                insertion,
                channels,
            } => {
                w.upsert_bus_link.execute((
                    bus_id, from, to, enabled, gain, mute, solo, meter, insertion, channels,
                ))?;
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
                        ))?;
                    }
                    ControlTarget::BusLink { id, link } => {
                        w.insert_control_target.execute((
                            group_id,
                            TARGET_BUS_LINK,
                            None::<PortId>,
                            Some(id),
                            Some(link.from),
                            Some(link.to),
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
                    ControlTarget::BusLink { id, link } => {
                        w.delete_bus_link_target_all
                            .execute((id, link.from, link.to))?;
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
        }
    }

    Ok(())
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
        ControlTarget::BusLink { id, link } => {
            w.delete_bus_link_target
                .execute((group_id, id, link.from, link.to))?;
        }
    }

    Ok(())
}

/// Load the full configuration from the read connection.
fn load_all(r: &mut Read) -> Result<Config> {
    let mut ports = Vec::new();
    let mut q = r.select_ports.query()?;

    while let Some((
        id,
        direction,
        ord,
        channel,
        kind,
        color,
        name,
        gain,
        trim,
        balance,
        mute,
        solo,
        analyze,
        meter,
    )) = q.next()?
    {
        ports.push(Port {
            direction: Direction::from_str(&direction).unwrap_or(Direction::Input),
            id,
            order: ord as u32,
            channel: Channel::from_str(&channel).unwrap_or_default(),
            kind,
            color: Color::from_str(&color).unwrap_or_default(),
            name,
            gain: gain as f32,
            trim: api::clamp_trim(trim as f32),
            balance: api::clamp_balance(balance as f32),
            mute: mute != 0,
            solo: solo != 0,
            analyze: analyze != 0,
            meter,
        });
    }

    let mut buses = std::collections::BTreeMap::new();
    let mut q = r.select_buses.query()?;

    while let Some((id, name, ord, kind, gain, balance, analyze)) = q.next()? {
        buses.insert(
            id,
            Bus {
                id,
                name,
                order: ord as u32,
                kind,
                gain: gain as f32,
                balance: api::clamp_balance(balance as f32),
                analyze: analyze != 0,
                links: std::collections::BTreeMap::new(),
            },
        );
    }

    let mut q = r.select_bus_links.query()?;

    while let Some((bus_id, from, to, enabled, gain, mute, solo, meter, insertion, channels)) =
        q.next()?
    {
        if let Some(bus) = buses.get_mut(&bus_id) {
            bus.links.insert(
                Link::new(from, to),
                BusLink {
                    enabled: enabled != 0,
                    gain: gain as f32,
                    mute: mute != 0,
                    solo: solo != 0,
                    meter,
                    insertion,
                    channels,
                },
            );
        }
    }

    let mut groups = std::collections::BTreeMap::new();
    let mut q = r.select_groups.query()?;

    while let Some((id,)) = q.next()? {
        groups.insert(
            id,
            ControlGroup {
                id,
                targets: std::collections::BTreeSet::new(),
            },
        );
    }

    let mut q = r.select_targets.query()?;

    while let Some((group_id, kind, port_id, bus_id, from, to)) = q.next()? {
        let target = match kind {
            TARGET_PORT => {
                let Some(id) = port_id else {
                    continue;
                };
                ControlTarget::Port { id }
            }
            TARGET_BUS_LINK => {
                let (Some(id), Some(from), Some(to)) = (bus_id, from, to) else {
                    continue;
                };
                ControlTarget::BusLink {
                    id,
                    link: Link::new(from, to),
                }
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
            direction: Direction::from_str(&direction).unwrap_or(Direction::Input),
            node_name,
            port_name,
            object_path,
            enabled: enabled != 0,
        });
    }

    Ok(Config {
        ports,
        buses,
        control_groups,
        graph_links,
    })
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

    #[tokio::test]
    async fn layout_and_insertion_columns_default() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("config.db");

        let db = Db::open(&path)?;

        // Insert rows without mentioning the insertion columns, so the schema's
        // column DEFAULT is what ends up stored.
        {
            let c = OpenOptions::new().read_write().no_mutex().open(&path)?;
            c.execute("INSERT INTO ports (id, direction) VALUES (1, 'in')")?;
            c.execute("INSERT INTO ports (id, direction) VALUES (2, 'out')")?;
            c.execute("INSERT INTO buses (id) VALUES (1)")?;
            c.execute("INSERT INTO bus_links (bus_id, from_port, to_port) VALUES (1, 1, 2)")?;
        }

        let config = db.load().await?;

        let p = config
            .ports
            .iter()
            .find(|p| p.id == PortId::new(1))
            .expect("port persisted");
        assert_eq!(p.meter, Insertion::PostFader);
        assert_eq!(p.kind, Kind::Mono);
        assert_eq!(p.trim, 1.0);
        assert_eq!(p.balance, 0.0);
        assert_eq!(config.buses[&BusId::new(1)].balance, 0.0);

        assert_eq!(config.buses[&BusId::new(1)].kind, Kind::Mono);

        let bl = config.buses[&BusId::new(1)]
            .links
            .values()
            .next()
            .expect("link persisted");
        assert_eq!(bl.meter, Insertion::PostFader);
        assert_eq!(bl.insertion, Insertion::PostFader);
        assert_eq!(bl.channels, ChannelMap::AUTO);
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
                vec![Op::UpsertPort {
                    id: PortId::new(42),
                    direction: "in".to_owned(),
                    ord: 3,
                    channel: "FL".to_owned(),
                    kind: Kind::Stereo,
                    color: "#aabbcc".to_owned(),
                    name: "Test".to_owned(),
                    gain: 0.5,
                    trim: 2.0,
                    balance: -0.5,
                    mute: true,
                    solo: false,
                    analyze: true,
                    meter: Insertion::PreFader,
                }],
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
            // The target references a port, so it must exist first — foreign
            // keys now enforce this.
            apply_ops(
                &mut w,
                vec![Op::UpsertPort {
                    id: PortId::new(99),
                    direction: "in".to_owned(),
                    ord: 0,
                    channel: "FL".to_owned(),
                    kind: Kind::Mono,
                    color: "#000000".to_owned(),
                    name: String::new(),
                    gain: 1.0,
                    trim: 1.0,
                    balance: 0.0,
                    mute: false,
                    solo: false,
                    analyze: false,
                    meter: Insertion::PostFader,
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

    #[tokio::test]
    async fn deleting_a_port_cascades_to_dependents() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Db::open(dir.path().join("config.db"))?;

        let port = |id: u64| Op::UpsertPort {
            id: PortId::new(id),
            direction: "in".to_owned(),
            ord: 0,
            channel: "FL".to_owned(),
            kind: Kind::Mono,
            color: "#000000".to_owned(),
            name: String::new(),
            gain: 1.0,
            trim: 1.0,
            balance: 0.0,
            mute: false,
            solo: false,
            analyze: false,
            meter: Insertion::PostFader,
        };

        {
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(
                &mut w,
                vec![
                    Op::UpsertBus {
                        id: BusId::new(1),
                        name: String::new(),
                        ord: 0,
                        kind: Kind::Stereo,
                        gain: 1.0,
                        balance: 0.0,
                        analyze: false,
                    },
                    port(10),
                    port(20),
                    Op::UpsertLink {
                        bus_id: BusId::new(1),
                        from: PortId::new(10),
                        to: PortId::new(20),
                        enabled: true,
                        gain: 1.0,
                        mute: false,
                        solo: false,
                        meter: Insertion::PostFader,
                        insertion: Insertion::PostFader,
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
                        direction: "in".to_owned(),
                        node_name: "node".to_owned(),
                        port_name: "port".to_owned(),
                        object_path: None,
                        enabled: true,
                    },
                ],
            )?;
        }

        let config = db.load().await?;
        assert_eq!(config.buses[&BusId::new(1)].links.len(), 1);
        assert_eq!(config.control_groups.len(), 1);
        assert_eq!(config.graph_links.len(), 1);

        // Removing port 10 cascades through the foreign keys to the bus link,
        // control target and graph link that reference it. The bus link and
        // control target have no manual cleanup on `RemovePort`, so their
        // removal is the cascade at work.
        {
            let mut w = db.pool.clone().exclusive().await?;
            apply_ops(&mut w, vec![Op::RemovePort(PortId::new(10))])?;
        }

        let config = db.load().await?;
        assert!(
            config.buses[&BusId::new(1)].links.is_empty(),
            "bus link cascaded"
        );
        assert!(config.control_groups.is_empty(), "control target cascaded");
        assert!(config.graph_links.is_empty(), "graph link cascaded");
        assert_eq!(config.ports.len(), 1, "the unrelated port remains");
        assert_eq!(config.buses.len(), 1, "the bus remains");

        Ok(())
    }
}
