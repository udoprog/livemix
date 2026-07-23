//! Persistence for the mixer configuration.
//!
//! The configuration lives in a small SQLite database accessed through a
//! [`sqll::Pool`]. State is written incrementally as change events arrive from
//! the shared client (see [`Db::apply`]) rather than rewriting the whole file,
//! and read back once at startup (see [`Db::load`]).

use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;

use anyhow::{Context, Result};
use api::{
    BusId, Channel, Color, ControlGroupId, ControlTarget, Direction, GraphLinkId, Link, PortId,
};
use sqll::{OpenOptions, Pool, PoolBuilder, Statements, TypedStatement};
use tokio::task::spawn_blocking;

use crate::SharedClient;
use crate::config::{Bus, BusLink, Config, ControlGroup, GraphLink, Port};
use crate::shared::ClientEvent;

/// Schema for the configuration database. Applied once on open before the pool
/// prepares its statements; `IF NOT EXISTS` keeps it idempotent.
const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS ports (
    id INTEGER PRIMARY KEY,
    direction TEXT NOT NULL,
    ord INTEGER NOT NULL DEFAULT 0,
    channel TEXT NOT NULL DEFAULT 'UNKNOWN',
    color TEXT NOT NULL DEFAULT '#000000',
    name TEXT NOT NULL DEFAULT '',
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    analyze INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS buses (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL DEFAULT '',
    ord INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    analyze INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS bus_links (
    bus_id INTEGER NOT NULL,
    from_port INTEGER NOT NULL,
    to_port INTEGER NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 0,
    gain REAL NOT NULL DEFAULT 1.0,
    mute INTEGER NOT NULL DEFAULT 0,
    solo INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (bus_id, from_port, to_port)
);

CREATE TABLE IF NOT EXISTS control_groups (
    id INTEGER PRIMARY KEY
);

CREATE TABLE IF NOT EXISTS control_targets (
    group_id INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    port_id INTEGER,
    bus_id INTEGER,
    from_port INTEGER,
    to_port INTEGER
);

CREATE TABLE IF NOT EXISTS graph_links (
    id INTEGER PRIMARY KEY,
    port_id INTEGER NOT NULL,
    direction TEXT NOT NULL,
    node_name TEXT NOT NULL,
    port_name TEXT NOT NULL,
    object_path TEXT,
    enabled INTEGER NOT NULL DEFAULT 1
);

CREATE INDEX IF NOT EXISTS graph_links_port ON graph_links (port_id);
"#;

/// Additive column migrations applied on open, each ignored if it fails because
/// the column already exists. New columns must also appear in [`SCHEMA`] so
/// freshly created databases have them.
const MIGRATIONS: &[&str] = &[
    "ALTER TABLE ports ADD COLUMN analyze INTEGER NOT NULL DEFAULT 0",
    "ALTER TABLE buses ADD COLUMN analyze INTEGER NOT NULL DEFAULT 0",
];

/// Kind discriminant for a [`ControlTarget`] stored in `control_targets.kind`.
const TARGET_PORT: i64 = 0;
const TARGET_BUS_LINK: i64 = 1;

/// Read-only prepared statements.
#[derive(Statements)]
#[sql(read_only)]
struct Read {
    #[sql = "SELECT id, direction, ord, channel, color, name, gain, mute, solo, analyze FROM ports"]
    select_ports: TypedStatement<
        (),
        (
            PortId,
            String,
            i64,
            String,
            String,
            String,
            f64,
            i64,
            i64,
            i64,
        ),
    >,
    #[sql = "SELECT id, name, ord, gain, analyze FROM buses"]
    select_buses: TypedStatement<(), (BusId, String, i64, f64, i64)>,
    #[sql = "SELECT bus_id, from_port, to_port, enabled, gain, mute, solo FROM bus_links"]
    select_bus_links: TypedStatement<(), (BusId, PortId, PortId, i64, f64, i64, i64)>,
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
    #[sql = "SELECT id, port_id, direction, node_name, port_name, object_path, enabled FROM graph_links"]
    select_graph_links: TypedStatement<
        (),
        (
            GraphLinkId,
            PortId,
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
    #[sql = "INSERT INTO ports (id, direction, ord, channel, color, name, gain, mute, solo, analyze)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET"]
    #[sql = "direction = excluded.direction, ord = excluded.ord, channel = excluded.channel,"]
    #[sql = "color = excluded.color, name = excluded.name, gain = excluded.gain,"]
    #[sql = "mute = excluded.mute, solo = excluded.solo, analyze = excluded.analyze"]
    upsert_port: TypedStatement<
        (
            PortId,
            String,
            i64,
            String,
            String,
            String,
            f64,
            bool,
            bool,
            bool,
        ),
        (),
    >,
    #[sql = "DELETE FROM ports WHERE id = ?"]
    delete_port: TypedStatement<(PortId,), ()>,
    #[sql = "UPDATE ports SET ord = ? WHERE id = ?"]
    update_port_order: TypedStatement<(i64, PortId), ()>,

    #[sql = "INSERT INTO buses (id, name, ord, gain, analyze) VALUES (?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET name = excluded.name, ord = excluded.ord,"]
    #[sql = "gain = excluded.gain, analyze = excluded.analyze"]
    upsert_bus: TypedStatement<(BusId, String, i64, f64, bool), ()>,
    #[sql = "DELETE FROM buses WHERE id = ?"]
    delete_bus: TypedStatement<(BusId,), ()>,
    #[sql = "DELETE FROM bus_links WHERE bus_id = ?"]
    delete_bus_links_for_bus: TypedStatement<(BusId,), ()>,
    #[sql = "UPDATE buses SET ord = ? WHERE id = ?"]
    update_bus_order: TypedStatement<(i64, BusId), ()>,

    #[sql = "INSERT INTO bus_links (bus_id, from_port, to_port, enabled, gain, mute, solo)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(bus_id, from_port, to_port) DO UPDATE SET"]
    #[sql = "enabled = excluded.enabled, gain = excluded.gain, mute = excluded.mute, solo = excluded.solo"]
    upsert_bus_link: TypedStatement<(BusId, PortId, PortId, bool, f64, bool, bool), ()>,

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

    #[sql = "INSERT INTO graph_links (id, port_id, direction, node_name, port_name, object_path, enabled)"]
    #[sql = "VALUES (?, ?, ?, ?, ?, ?, ?)"]
    #[sql = "ON CONFLICT(id) DO UPDATE SET"]
    #[sql = "port_id = excluded.port_id, direction = excluded.direction,"]
    #[sql = "node_name = excluded.node_name, port_name = excluded.port_name,"]
    #[sql = "object_path = excluded.object_path, enabled = excluded.enabled"]
    upsert_graph_link: TypedStatement<
        (
            GraphLinkId,
            PortId,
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
        color: String,
        name: String,
        gain: f64,
        mute: bool,
        solo: bool,
        analyze: bool,
    },
    RemovePort(PortId),
    SetPortOrder(PortId, i64),
    UpsertBus {
        id: BusId,
        name: String,
        ord: i64,
        gain: f64,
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
    },
    AssignTarget(ControlGroupId, ControlTarget),
    UnassignTarget(ControlGroupId, ControlTarget),
    RemoveTargetEverywhere(ControlTarget),
    UpsertGraphLink {
        id: GraphLinkId,
        port: PortId,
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

        // Ensure the schema exists before the pool prepares its statements
        // against it.
        {
            let c = OpenOptions::new()
                .read_write()
                .create()
                .no_mutex()
                .open(path)
                .with_context(|| format!("Opening configuration database at {}", path.display()))?;

            c.execute(SCHEMA).context("Applying configuration schema")?;

            // Additive migrations for databases created before a column
            // existed. SQLite has no `ADD COLUMN IF NOT EXISTS`, so each is run
            // independently and a failure (the column already exists) is
            // ignored.
            for migration in MIGRATIONS {
                let _ = c.execute(migration);
            }
        }

        let mut options = OpenOptions::new();
        options.no_mutex();

        let pool: Pool<Read, Write> = PoolBuilder::new(options, 4)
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
        let buses: Vec<(BusId, String, i64, f64, bool)> = config
            .buses
            .values()
            .map(|b| {
                (
                    b.id,
                    b.name.clone(),
                    b.order as i64,
                    b.gain as f64,
                    b.analyze,
                )
            })
            .collect();

        let mut w = self.pool.clone().exclusive().await?;

        spawn_blocking(move || {
            for (id, name, ord, gain, analyze) in buses {
                w.upsert_bus.execute((id, name, ord, gain, analyze))?;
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
                            color: p.color.to_string(),
                            name: p.name.clone(),
                            gain: p.state.gain as f64,
                            mute: p.state.mute,
                            solo: p.state.solo,
                            analyze: p.analyze,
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
                            gain: b.gain as f64,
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
                    color: p.color.to_string(),
                    name: p.name.clone(),
                    gain: p.state.gain as f64,
                    mute: p.state.mute,
                    solo: p.state.solo,
                    analyze: p.analyze,
                });
            }

            drop(ports);

            let buses = state.shared_buses();

            for b in buses.values() {
                for (link, bl) in b.links.iter() {
                    ops.push(Op::UpsertLink {
                        bus_id: b.id,
                        from: link.from,
                        to: link.to,
                        enabled: bl.enabled,
                        gain: bl.state.gain as f64,
                        mute: bl.state.mute,
                        solo: bl.state.solo,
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

/// Apply a batch of ops to the write connection.
fn apply_ops(w: &mut Write, ops: Vec<Op>) -> Result<()> {
    for op in ops {
        match op {
            Op::UpsertPort {
                id,
                direction,
                ord,
                channel,
                color,
                name,
                gain,
                mute,
                solo,
                analyze,
            } => {
                w.upsert_port.execute((
                    id, direction, ord, channel, color, name, gain, mute, solo, analyze,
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
                gain,
                analyze,
            } => {
                w.upsert_bus.execute((id, name, ord, gain, analyze))?;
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
            } => {
                w.upsert_bus_link
                    .execute((bus_id, from, to, enabled, gain, mute, solo))?;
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
                direction,
                node_name,
                port_name,
                object_path,
                enabled,
            } => {
                w.upsert_graph_link.execute((
                    id,
                    port,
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

    while let Some((id, direction, ord, channel, color, name, gain, mute, solo, analyze)) =
        q.next()?
    {
        ports.push(Port {
            direction: Direction::from_str(&direction).unwrap_or(Direction::Input),
            id,
            order: ord as u32,
            channel: Channel::from_str(&channel).unwrap_or_default(),
            color: Color::from_str(&color).unwrap_or_default(),
            name,
            gain: gain as f32,
            mute: mute != 0,
            solo: solo != 0,
            analyze: analyze != 0,
        });
    }

    let mut buses = std::collections::BTreeMap::new();
    let mut q = r.select_buses.query()?;

    while let Some((id, name, ord, gain, analyze)) = q.next()? {
        buses.insert(
            id,
            Bus {
                id,
                name,
                order: ord as u32,
                gain: gain as f32,
                analyze: analyze != 0,
                links: std::collections::BTreeMap::new(),
            },
        );
    }

    let mut q = r.select_bus_links.query()?;

    while let Some((bus_id, from, to, enabled, gain, mute, solo)) = q.next()? {
        if let Some(bus) = buses.get_mut(&bus_id) {
            bus.links.insert(
                Link::new(from, to),
                BusLink {
                    enabled: enabled != 0,
                    gain: gain as f32,
                    mute: mute != 0,
                    solo: solo != 0,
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

    while let Some((id, port, direction, node_name, port_name, object_path, enabled)) = q.next()? {
        graph_links.push(GraphLink {
            id,
            port,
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
                    color: "#aabbcc".to_owned(),
                    name: "Test".to_owned(),
                    gain: 0.5,
                    mute: true,
                    solo: false,
                    analyze: true,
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
        assert_eq!(p.order, 3);
        assert!(p.mute);
        assert!(!p.solo);
        assert!(p.analyze);
        assert!((p.gain - 0.5).abs() < f32::EPSILON);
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
}
