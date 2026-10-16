//! The StatusNotifierItem backend, which is what a tray icon is on a modern
//! Linux desktop.

use std::collections::HashMap;
use std::mem;

use anyhow::Result as AnyResult;
use tokio::sync::watch;
use tokio_dbus::org_freedesktop_dbus::{self, NameFlag};
use tokio_dbus::{ObjectPath, Signature};
use tokio_dbus_runtime::{Connection, Error, Incoming, NameOwnerChanged, Result, Value};

use crate::status::{Level, Status};
use crate::{Command, Control, Device, Pixmap, Tray};

/// The generated bindings, in a module of their own so that the one thing they
/// warn about can be scoped to them.
mod generated {
    #![allow(clippy::enum_variant_names)]

    include!(concat!(env!("OUT_DIR"), "/systray.rs"));
}

use self::generated::{dbusmenu, status_notifier_item, status_notifier_watcher, tray};

use self::dbusmenu::DbusmenuServer;
use self::status_notifier_item::StatusNotifierItemServer;
use self::status_notifier_watcher::StatusNotifierWatcher;
use self::tray::TrayServer;

/// The object serving `org.kde.StatusNotifierItem`.
const ITEM_PATH: &ObjectPath = ObjectPath::new_const(b"/StatusNotifierItem");
/// The object serving `com.canonical.dbusmenu`.
const MENU_PATH: &ObjectPath = ObjectPath::new_const(b"/MenuBar");
/// The object serving `se.tedro.Livemix.Tray`.
const TRAY_PATH: &ObjectPath = ObjectPath::new_const(b"/se/tedro/Livemix/Tray");

/// The name livemix's own panel indicators look it up by.
const TRAY_NAME: &str = "se.tedro.Livemix.Tray";

const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &ObjectPath = ObjectPath::new_const(b"/StatusNotifierWatcher");

/// Menu item identifiers. The root of a dbusmenu is required to be `0`.
const ROOT: i32 = 0;
const OPEN: i32 = 1;
const LOAD: i32 = 3;
const BUFFER: i32 = 4;
const GLITCHES: i32 = 5;
const RESTART: i32 = 7;
const QUIT: i32 = 8;
const LOGS: i32 = 9;
const DEVICE_HEAD: i32 = 10;
const DEVICE_TITLE: i32 = 11;

/// Where the per-control entries begin, and how many each takes.
const CONTROL_BASE: i32 = 100;
const CONTROL_STRIDE: i32 = 3;

/// Where the latency device entries begin, one each, far past any control.
const DEVICE_BASE: i32 = 1 << 24;

/// How far one notch of the scroll wheel moves a fader, as a fraction of its
/// travel.
const SCROLL_STEP: f64 = 0.05;

pub(crate) async fn run(
    tray: &Tray,
    status: &mut watch::Receiver<Status>,
    controls: &mut watch::Receiver<Vec<Control>>,
    devices: &mut watch::Receiver<Vec<Device>>,
    closing: &mut watch::Receiver<bool>,
) -> AnyResult<()> {
    let mut conn = Connection::session_bus().await?;
    tracing::debug!("Systray connected as {}", conn.unique_name());

    let mut item = Item::new(
        tray,
        *status.borrow_and_update(),
        controls.borrow_and_update().clone(),
        devices.borrow_and_update().clone(),
    );

    let mut sni = Sni {
        name: format!("org.kde.StatusNotifierItem-{}-1", std::process::id()),
        published: false,
    };

    let tray_name = match conn.acquire_name(TRAY_NAME, NameFlag::DO_NOT_QUEUE).await {
        Ok(()) => true,
        Err(error) => {
            tracing::debug!("Not serving {TRAY_NAME} ({error})");
            false
        }
    };

    conn.watch_name(WATCHER_NAME).await?;

    let watcher = StatusNotifierWatcher::new(WATCHER_NAME, WATCHER_PATH);
    sni.sync(&mut conn, &watcher, true).await?;

    while item.running {
        let wake = tokio::select! {
            incoming = conn.next() => Wake::Incoming(incoming?),
            result = status.changed() => {
                if result.is_err() {
                    break;
                }

                Wake::Status
            }
            result = controls.changed() => {
                if result.is_err() {
                    break;
                }

                Wake::Controls
            }
            result = devices.changed() => {
                if result.is_err() {
                    break;
                }

                Wake::Devices
            }
            _ = closing.changed() => break,
        };

        match wake {
            Wake::Incoming(Incoming::Call(call)) => {
                if call.path() == TRAY_PATH
                    && let Some(sender) = call.sender()
                {
                    let sender = sender.to_owned();

                    match call.member() {
                        "Attach" => attach(&mut item, &mut conn, &sender).await?,
                        "Detach" => {
                            if item.detach(&sender) {
                                conn.unwatch_name(&sender).await?;
                            }
                        }
                        _ => {}
                    }
                }

                let handled = if call.path() == ITEM_PATH {
                    status_notifier_item::dispatch(&mut item, &mut conn, &call).await?
                } else if call.path() == MENU_PATH {
                    dbusmenu::dispatch(&mut item, &mut conn, &call).await?
                } else if call.path() == TRAY_PATH {
                    tray::dispatch(&mut item, &mut conn, &call).await?
                } else {
                    false
                };

                if !handled {
                    conn.reply_unknown_method(&call)?;
                }
            }
            Wake::Incoming(Incoming::Signal(message)) => {
                if let Some(changed) = NameOwnerChanged::decode(&message)? {
                    if changed.name == WATCHER_NAME {
                        if changed.new_owner.is_some() && sni.published {
                            register(&watcher, &mut conn, &sni.name).await;
                        }
                    } else if changed.new_owner.is_none() && item.gone(&changed.name) {
                        conn.unwatch_name(&changed.name).await?;
                    }
                }
            }
            Wake::Incoming(_) => {}
            Wake::Status => item.set_status(*status.borrow_and_update()),
            Wake::Controls => item.set_controls(controls.borrow_and_update().clone()),
            Wake::Devices => item.set_devices(devices.borrow_and_update().clone()),
        }

        item.flush(&mut conn).await?;
        sni.sync(&mut conn, &watcher, item.panels.is_empty())
            .await?;
    }

    if tray_name {
        conn.release_name(TRAY_NAME).await?;
    }

    sni.sync(&mut conn, &watcher, false).await?;
    conn.flush().await?;
    Ok(())
}

/// Why the loop woke, decided inside the `select!` and acted on outside it.
#[allow(clippy::large_enum_variant)]
enum Wake {
    Incoming(Incoming),
    Status,
    Controls,
    Devices,
}

/// The StatusNotifierItem's own bus name, held only while no panel is attached:
/// a watcher drops an item whose name goes away, which is how it steps aside.
struct Sni {
    name: String,
    published: bool,
}

impl Sni {
    async fn sync(
        &mut self,
        conn: &mut Connection,
        watcher: &StatusNotifierWatcher,
        wanted: bool,
    ) -> Result<()> {
        if wanted == self.published {
            return Ok(());
        }

        if wanted {
            conn.acquire_name(&self.name, NameFlag::DO_NOT_QUEUE)
                .await?;
            register(watcher, conn, &self.name).await;
        } else {
            conn.release_name(&self.name).await?;
        }

        self.published = wanted;
        Ok(())
    }
}

/// Count an attachment from `sender`, watching for it to leave the bus. The
/// watch only reports changes, so a caller already gone by the time it is in
/// place is asked after once.
async fn attach(item: &mut Item<'_>, conn: &mut Connection, sender: &str) -> Result<()> {
    if !item.attach(sender) {
        return Ok(());
    }

    conn.watch_name(sender).await?;

    if conn.name_owner(sender).await?.is_none() && item.gone(sender) {
        conn.unwatch_name(sender).await?;
    }

    Ok(())
}

/// Ask the watcher to start tracking this item, reporting rather than failing
/// when no host is running: one may well be started later, and the match rule
/// above is what catches it when it is.
async fn register(watcher: &StatusNotifierWatcher, conn: &mut Connection, name: &str) {
    match watcher.register_status_notifier_item(conn, name).await {
        Ok(()) => tracing::debug!("Systray registered with {WATCHER_NAME}"),
        Err(error) => tracing::debug!("Waiting for {WATCHER_NAME} ({error})"),
    }
}

/// Pixmaps in the shape `org.kde.StatusNotifierItem` states them: width, height
/// and the bytes, owned, because a reply owns what it sends.
fn wire(pixmaps: &[Pixmap]) -> Vec<(i32, i32, Vec<u8>)> {
    pixmaps
        .iter()
        .map(|p| (p.width, p.height, p.data.clone()))
        .collect()
}

/// The published item: the status it last heard about, and the signals it owes
/// the host as a result.
struct Item<'a> {
    tray: &'a Tray,
    status: Status,
    controls: Vec<Control>,
    devices: Vec<Device>,
    revision: u32,
    pending: Vec<Emit>,
    running: bool,
    /// Attached panels by unique name, counting each `Attach` not yet matched
    /// by a `Detach`, since one process may host several.
    panels: HashMap<String, usize>,
}

/// A signal owed to the host, emitted once the call being handled has been
/// replied to.
enum Emit {
    NewIcon,
    NewToolTip,
    NewStatus,
    Updated(Vec<i32>),
    Layout,
    Properties(Vec<tray::Property>),
}

/// One line of the status, which is a line of the menu *and* a property of the
/// livemix interface at once.
struct Line {
    id: i32,
    property: tray::Property,
    read: fn(&Status) -> String,
}

static LINES: [Line; 3] = [
    Line {
        id: LOAD,
        property: tray::Property::Summary,
        read: Status::summary,
    },
    Line {
        id: BUFFER,
        property: tray::Property::Graph,
        read: Status::graph_text,
    },
    Line {
        id: GLITCHES,
        property: tray::Property::Glitches,
        read: Status::glitches_text,
    },
];

impl<'a> Item<'a> {
    fn new(tray: &'a Tray, status: Status, controls: Vec<Control>, devices: Vec<Device>) -> Self {
        Self {
            tray,
            status,
            controls,
            devices,
            revision: 1,
            pending: Vec::new(),
            running: true,
            panels: HashMap::new(),
        }
    }

    /// Count one `Attach` from `sender`, answering whether it is its first.
    fn attach(&mut self, sender: &str) -> bool {
        let count = self.panels.entry(sender.to_owned()).or_default();
        *count += 1;
        *count == 1
    }

    /// Count one `Detach` from `sender`, answering whether it was its last.
    fn detach(&mut self, sender: &str) -> bool {
        match self.panels.get_mut(sender) {
            Some(count) if *count > 1 => {
                *count -= 1;
                false
            }
            Some(_) => {
                self.panels.remove(sender);
                true
            }
            None => false,
        }
    }

    /// `name` left the bus, answering whether it was an attached panel.
    fn gone(&mut self, name: &str) -> bool {
        self.panels.remove(name).is_some()
    }

    /// Take a new set of controls, and work out what the host has to be told.
    fn set_controls(&mut self, controls: Vec<Control>) {
        let previous = mem::replace(&mut self.controls, controls);

        let reshaped = previous.len() != self.controls.len()
            || previous
                .iter()
                .zip(&self.controls)
                .any(|(a, b)| a.id != b.id);

        if reshaped {
            self.revision = self.revision.wrapping_add(1);
            self.pending.push(Emit::Layout);
        } else {
            let updated = self
                .controls
                .iter()
                .zip(&previous)
                .enumerate()
                .filter(|(_, (now, before))| now != before)
                .flat_map(|(index, _)| control_ids(index))
                .collect::<Vec<_>>();

            if !updated.is_empty() {
                self.pending.push(Emit::Updated(updated));
            }
        }

        if previous != self.controls {
            self.pending
                .push(Emit::Properties(vec![tray::Property::Controls]));
        }
    }

    /// Take a new set of latency devices: a device coming or going reshapes
    /// the menu, and one switched or renamed in place updates its own line.
    fn set_devices(&mut self, devices: Vec<Device>) {
        let previous = mem::replace(&mut self.devices, devices);

        let reshaped = previous.len() != self.devices.len()
            || previous
                .iter()
                .zip(&self.devices)
                .any(|(a, b)| a.id != b.id);

        if reshaped {
            self.revision = self.revision.wrapping_add(1);
            self.pending.push(Emit::Layout);
        } else {
            let updated = self
                .devices
                .iter()
                .zip(&previous)
                .enumerate()
                .filter(|(_, (now, before))| now != before)
                .map(|(index, _)| device_id(index))
                .collect::<Vec<_>>();

            if !updated.is_empty() {
                self.pending.push(Emit::Updated(updated));
            }
        }

        if previous != self.devices {
            self.pending
                .push(Emit::Properties(vec![tray::Property::Devices]));
        }
    }

    /// The latency device one menu identifier belongs to.
    fn device_at(&self, id: i32) -> Option<&Device> {
        let offset = id.checked_sub(DEVICE_BASE).filter(|o| *o >= 0)?;
        self.devices.get(offset as usize)
    }

    /// The control one menu identifier belongs to, and which of its lines it is.
    fn control_at(&self, id: i32) -> Option<(&Control, i32)> {
        let offset = id.checked_sub(CONTROL_BASE).filter(|o| *o >= 0)?;
        let control = self.controls.get((offset / CONTROL_STRIDE) as usize)?;
        Some((control, offset % CONTROL_STRIDE))
    }

    /// Move a control by `delta` notches of a scroll wheel.
    fn nudge(&self, delta: i32) {
        let Some(control) = self.controls.first() else {
            return;
        };

        let limit = self.tray.config.volume_limit;
        let volume = (control.volume + f64::from(delta) * SCROLL_STEP).clamp(0.0, limit);

        if volume != control.volume {
            self.tray.command(Command::SetVolume {
                id: control.id.clone(),
                volume,
            });
        }
    }

    /// Take a new status, and work out what the host has to be told about.
    fn set_status(&mut self, status: Status) {
        let previous = mem::replace(&mut self.status, status);

        let mut properties = Vec::new();

        if previous.level() != self.status.level() {
            self.pending.push(Emit::NewIcon);
            self.pending.push(Emit::NewStatus);
            properties.push(tray::Property::Level);
        }

        if previous.load_share() != self.status.load_share() {
            properties.push(tray::Property::Load);
        }

        let mut updated = Vec::new();

        for line in &LINES {
            if (line.read)(&previous) != (line.read)(&self.status) {
                updated.push(line.id);
                properties.push(line.property);
            }
        }

        if !updated.is_empty() {
            self.pending.push(Emit::NewToolTip);
            self.pending.push(Emit::Updated(updated));
        }

        if !properties.is_empty() {
            self.pending.push(Emit::Properties(properties));
        }
    }

    async fn flush(&mut self, conn: &mut Connection) -> Result<()> {
        for emit in mem::take(&mut self.pending) {
            match emit {
                Emit::NewIcon => {
                    status_notifier_item::Signal::NewIcon.emit(conn, ITEM_PATH)?;
                }
                Emit::NewToolTip => {
                    status_notifier_item::Signal::NewToolTip.emit(conn, ITEM_PATH)?;
                }
                Emit::NewStatus => {
                    status_notifier_item::Signal::NewStatus {
                        status: self.attention().to_owned(),
                    }
                    .emit(conn, ITEM_PATH)?;
                }
                Emit::Updated(ids) => {
                    let updated_props = self
                        .entries()
                        .into_iter()
                        .filter(|entry| ids.contains(&entry.id))
                        .map(|entry| (entry.id, entry.properties(&[])))
                        .collect();

                    dbusmenu::Signal::ItemsPropertiesUpdated {
                        updated_props,
                        removed_props: Vec::new(),
                    }
                    .emit(conn, MENU_PATH)?;
                }
                Emit::Layout => {
                    dbusmenu::Signal::LayoutUpdated {
                        revision: self.revision,
                        parent: ROOT,
                    }
                    .emit(conn, MENU_PATH)?;
                }
                Emit::Properties(properties) => {
                    tray::properties_changed(self, conn, TRAY_PATH, &properties).await?;
                }
            }
        }

        Ok(())
    }

    /// `NeedsAttention` is how a host is asked to make an icon impossible to
    /// miss. An overrun has earned that; being merely close to the deadline has
    /// not, and says so through the colour instead.
    fn attention(&self) -> &'static str {
        match self.status.level() {
            Level::Over => "NeedsAttention",
            _ => "Active",
        }
    }

    /// The menu, rebuilt from the status, the controls and the devices rather
    /// than kept as a tree and patched. It is one level deep, and three of its
    /// lines are nothing but a rendering of the status, so a tree would be a
    /// copy of the status that could disagree with it.
    fn entries(&self) -> Vec<Entry> {
        let mut entries = vec![
            Entry::new(OPEN, format!("Open {}", self.tray.config.title)),
            Entry::separator(2),
            Entry::readout(LOAD, self.status.summary()),
            Entry::readout(BUFFER, self.status.graph_text()),
            Entry::readout(GLITCHES, self.status.glitches_text()),
        ];

        for (index, control) in self.controls.iter().enumerate() {
            let [head, level, mute] = control_ids(index);

            entries.push(Entry::separator(head));
            entries.push(Entry::readout(level, control.reading()));
            entries.push(Entry::check(mute, String::from("Mute"), control.mute));
        }

        if !self.devices.is_empty() {
            entries.push(Entry::separator(DEVICE_HEAD));
            entries.push(Entry::readout(DEVICE_TITLE, String::from("Used devices")));

            for (index, device) in self.devices.iter().enumerate() {
                entries.push(Entry::check(
                    device_id(index),
                    device.name.clone(),
                    device.active,
                ));
            }
        }

        entries.push(Entry::separator(6));

        if self.tray.config.logs.is_some() {
            entries.push(Entry::new(LOGS, String::from("Open log folder")));
        }

        entries.push(Entry::new(RESTART, String::from("Restart")));
        entries.push(Entry::new(QUIT, String::from("Quit")));
        entries
    }

    fn entry(&self, id: i32) -> Option<Entry> {
        self.entries().into_iter().find(|entry| entry.id == id)
    }

    fn clicked(&mut self, id: i32) {
        if let Some(device) = self.device_at(id) {
            self.tray.command(Command::SetDeviceActive {
                id: device.id.clone(),
                active: !device.active,
            });
            return;
        }

        if let Some((control, line)) = self.control_at(id) {
            if line == CONTROL_MUTE {
                self.tray.command(Command::SetMute {
                    id: control.id.clone(),
                    mute: !control.mute,
                });
            }

            return;
        }

        match id {
            OPEN => self.tray.open(),
            LOGS => self.tray.open_logs(),
            RESTART => {
                self.tray.restart();
                self.running = false;
            }
            QUIT => {
                self.tray.quit();
                self.running = false;
            }
            _ => {}
        }
    }
}

impl StatusNotifierItemServer for Item<'_> {
    /// Only reached on a host with no dbusmenu support, which cannot be given a
    /// menu and so is given the thing the menu is mostly for.
    async fn context_menu(&mut self, _x: i32, _y: i32) -> Result<()> {
        self.tray.open();
        Ok(())
    }

    async fn activate(&mut self, _x: i32, _y: i32) -> Result<()> {
        self.tray.open();
        Ok(())
    }

    async fn secondary_activate(&mut self, _x: i32, _y: i32) -> Result<()> {
        Ok(())
    }

    /// **The wheel over the icon is the volume**, which is what every other tray
    /// on this desktop that stands for a sound does.
    async fn scroll(&mut self, delta: i32, _orientation: String) -> Result<()> {
        self.nudge(delta.signum());
        Ok(())
    }

    async fn category(&mut self) -> Result<String> {
        Ok(String::from("ApplicationStatus"))
    }

    async fn id(&mut self) -> Result<String> {
        Ok(self.tray.config.id.clone())
    }

    async fn title(&mut self) -> Result<String> {
        Ok(self.tray.config.title.clone())
    }

    async fn status(&mut self) -> Result<String> {
        Ok(String::from(self.attention()))
    }

    /// Only meaningful for items which are backed by an X11 window.
    async fn window_id(&mut self) -> Result<i32> {
        Ok(0)
    }

    /// Empty so that the pixmaps are used: no icon theme has a livemix fader
    /// tinted by how the DSP is doing.
    async fn icon_name(&mut self) -> Result<String> {
        Ok(String::new())
    }

    async fn icon_pixmap(&mut self) -> Result<Vec<(i32, i32, Vec<u8>)>> {
        Ok(wire(self.tray.pixmaps(self.status.level())))
    }

    async fn overlay_icon_name(&mut self) -> Result<String> {
        Ok(String::new())
    }

    async fn overlay_icon_pixmap(&mut self) -> Result<Vec<(i32, i32, Vec<u8>)>> {
        Ok(Vec::new())
    }

    async fn attention_icon_name(&mut self) -> Result<String> {
        Ok(String::new())
    }

    /// A host which has been told the item needs attention draws *this* icon
    /// rather than the ordinary one, so leaving it empty would blank the tray at
    /// exactly the moment it matters most. Attention only ever means an overrun,
    /// so the overrun icon is what it is.
    async fn attention_icon_pixmap(&mut self) -> Result<Vec<(i32, i32, Vec<u8>)>> {
        Ok(wire(self.tray.pixmaps(Level::Over)))
    }

    async fn attention_movie_name(&mut self) -> Result<String> {
        Ok(String::new())
    }

    /// Icon name, icon data, title and description.
    async fn tool_tip(&mut self) -> Result<(String, Vec<(i32, i32, Vec<u8>)>, String, String)> {
        Ok((
            String::new(),
            Vec::new(),
            self.tray.config.title.clone(),
            format!(
                "{}\n{}\n{}",
                self.status.summary(),
                self.status.graph_text(),
                self.status.glitches_text()
            ),
        ))
    }

    /// False, so that a left click reaches [`activate`][Self::activate] instead
    /// of opening the menu. Opening the UI is what a click on this icon is for;
    /// the menu is the right button's job.
    async fn item_is_menu(&mut self) -> Result<bool> {
        Ok(false)
    }

    async fn menu(&mut self) -> Result<tokio_dbus::ObjectPathBuf> {
        Ok(MENU_PATH.to_owned())
    }
}

/// The one place each of these properties is answered.
impl TrayServer for Item<'_> {
    async fn title(&mut self) -> Result<String> {
        Ok(self.tray.config.title.clone())
    }

    async fn url(&mut self) -> Result<String> {
        Ok(self.tray.config.url.clone())
    }

    async fn level(&mut self) -> Result<String> {
        Ok(self.status.level().name().to_owned())
    }

    async fn summary(&mut self) -> Result<String> {
        Ok(self.status.summary())
    }

    async fn graph(&mut self) -> Result<String> {
        Ok(self.status.graph_text())
    }

    async fn glitches(&mut self) -> Result<String> {
        Ok(self.status.glitches_text())
    }

    async fn load(&mut self) -> Result<f64> {
        Ok(self.status.load_share().unwrap_or(-1.0))
    }

    async fn volume_limit(&mut self) -> Result<f64> {
        Ok(self.tray.config.volume_limit)
    }

    async fn controls(&mut self) -> Result<Vec<(String, String, f64, bool, String, bool, bool)>> {
        Ok(self
            .controls
            .iter()
            .map(|c| {
                (
                    c.id.clone(),
                    c.name.clone(),
                    c.volume,
                    c.mute,
                    c.group.name().to_owned(),
                    c.disconnectable,
                    c.connected,
                )
            })
            .collect())
    }

    async fn logs(&mut self) -> Result<bool> {
        Ok(self.tray.config.logs.is_some())
    }

    async fn devices(&mut self) -> Result<Vec<(String, String, bool)>> {
        Ok(self
            .devices
            .iter()
            .map(|d| (d.id.clone(), d.name.clone(), d.active))
            .collect())
    }

    /// The setters below take an identifier the panel was handed rather
    /// than an index, so a press that arrives just after the set changed names a
    /// strip or device rather than whatever now stands in its place. A name the mixer no
    /// longer knows is dropped there rather than answered with an error: it is
    /// not a caller doing something wrong, it is a menu being a moment behind.
    async fn set_volume(&mut self, id: String, volume: f64) -> Result<()> {
        self.tray.command(Command::SetVolume {
            id,
            volume: volume.clamp(0.0, self.tray.config.volume_limit),
        });

        Ok(())
    }

    async fn set_mute(&mut self, id: String, mute: bool) -> Result<()> {
        self.tray.command(Command::SetMute { id, mute });
        Ok(())
    }

    async fn set_connected(&mut self, id: String, connected: bool) -> Result<()> {
        self.tray.command(Command::SetConnected { id, connected });
        Ok(())
    }

    async fn set_device_active(&mut self, id: String, active: bool) -> Result<()> {
        self.tray.command(Command::SetDeviceActive { id, active });
        Ok(())
    }

    /// The same arms the menu's own entries reach, rather than a second copy of
    /// what opening, restarting and quitting mean.
    async fn open(&mut self) -> Result<()> {
        self.clicked(OPEN);
        Ok(())
    }

    async fn open_logs(&mut self) -> Result<()> {
        self.clicked(LOGS);
        Ok(())
    }

    async fn restart(&mut self) -> Result<()> {
        self.clicked(RESTART);
        Ok(())
    }

    async fn quit(&mut self) -> Result<()> {
        self.clicked(QUIT);
        Ok(())
    }

    /// Counted in `run`, which has the caller's name; see [`Item::attach`].
    async fn attach(&mut self) -> Result<()> {
        Ok(())
    }

    async fn detach(&mut self) -> Result<()> {
        Ok(())
    }
}

impl DbusmenuServer for Item<'_> {
    async fn get_layout(
        &mut self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> Result<(u32, (i32, HashMap<String, Value>, Vec<Value>))> {
        let layout = if parent_id == ROOT {
            let children = if recursion_depth == 0 {
                Vec::new()
            } else {
                self.entries()
                    .into_iter()
                    .map(|entry| node(entry.id, entry.properties(&property_names)))
                    .collect()
            };

            (ROOT, root_properties(&property_names), children)
        } else {
            let Some(entry) = self.entry(parent_id) else {
                return Err(Error::remote(
                    org_freedesktop_dbus::INVALID_ARGS_ERROR,
                    format_args!("No such menu item: {parent_id}"),
                ));
            };

            (entry.id, entry.properties(&property_names), Vec::new())
        };

        Ok((self.revision, layout))
    }

    async fn get_group_properties(
        &mut self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> Result<Vec<(i32, HashMap<String, Value>)>> {
        Ok(self
            .entries()
            .into_iter()
            .filter(|entry| ids.contains(&entry.id))
            .map(|entry| (entry.id, entry.properties(&property_names)))
            .collect())
    }

    async fn get_property(&mut self, id: i32, name: String) -> Result<Value> {
        let Some(value) = self
            .entry(id)
            .and_then(|entry| entry.properties(&[]).remove(&name))
        else {
            return Err(Error::remote(
                org_freedesktop_dbus::UNKNOWN_PROPERTY_ERROR,
                format_args!("No such property on {id}: {name}"),
            ));
        };

        Ok(value)
    }

    async fn event(
        &mut self,
        id: i32,
        event_id: String,
        _data: Value,
        _timestamp: u32,
    ) -> Result<()> {
        if event_id == "clicked" {
            self.clicked(id);
        }

        Ok(())
    }

    async fn event_group(&mut self, events: Vec<(i32, String, Value, u32)>) -> Result<Vec<i32>> {
        for (id, event_id, _, _) in events {
            if event_id == "clicked" {
                self.clicked(id);
            }
        }

        Ok(Vec::new())
    }

    /// The labels are already kept current by `ItemsPropertiesUpdated`, so a
    /// menu about to be shown is a menu which is already right.
    async fn about_to_show(&mut self, _id: i32) -> Result<bool> {
        Ok(false)
    }

    async fn about_to_show_group(&mut self, _ids: Vec<i32>) -> Result<(Vec<i32>, Vec<i32>)> {
        Ok((Vec::new(), Vec::new()))
    }

    /// 3 is the version which introduced `EventGroup` and `AboutToShowGroup`,
    /// both of which are implemented above.
    async fn version(&mut self) -> Result<u32> {
        Ok(3)
    }

    async fn text_direction(&mut self) -> Result<String> {
        Ok(String::from("ltr"))
    }

    async fn status(&mut self) -> Result<String> {
        Ok(String::from("normal"))
    }

    async fn icon_theme_path(&mut self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
}

/// Which line of a control's block an identifier is, as an offset from its base.
const CONTROL_HEAD: i32 = 0;
const CONTROL_LEVEL: i32 = 1;
const CONTROL_MUTE: i32 = 2;

/// The three menu identifiers belonging to the control at `index`.
fn control_ids(index: usize) -> [i32; CONTROL_STRIDE as usize] {
    let base = CONTROL_BASE + index as i32 * CONTROL_STRIDE;
    [
        base + CONTROL_HEAD,
        base + CONTROL_LEVEL,
        base + CONTROL_MUTE,
    ]
}

/// The menu identifier of the latency device at `index`.
fn device_id(index: usize) -> i32 {
    DEVICE_BASE + index as i32
}

impl Control {
    /// What this strip reads as on one line of a menu: its name, and where its
    /// fader is as a percentage of its travel.
    fn reading(&self) -> String {
        format!("{}  {}%", self.name, (self.volume * 100.0).round() as i64)
    }
}

/// One line of the menu.
struct Entry {
    id: i32,
    label: String,
    kind: Kind,
}

enum Kind {
    Standard,
    Separator,
    Readout,
    Check(bool),
}

impl Entry {
    fn new(id: i32, label: String) -> Self {
        Self {
            id,
            label,
            kind: Kind::Standard,
        }
    }

    fn readout(id: i32, label: String) -> Self {
        Self {
            id,
            label,
            kind: Kind::Readout,
        }
    }

    fn check(id: i32, label: String, checked: bool) -> Self {
        Self {
            id,
            label,
            kind: Kind::Check(checked),
        }
    }

    fn separator(id: i32) -> Self {
        Self {
            id,
            label: String::new(),
            kind: Kind::Separator,
        }
    }

    /// The properties a host reads to render this line.
    fn properties(&self, filter: &[String]) -> HashMap<String, Value> {
        let mut out = HashMap::new();

        let mut insert = |name: &str, value: Value| {
            if filter.is_empty() || filter.iter().any(|f| f == name) {
                out.insert(name.to_owned(), value);
            }
        };

        if let Kind::Separator = self.kind {
            insert("type", Value::String("separator".into()));
            return out;
        }

        insert("label", Value::String(self.label.clone()));

        match self.kind {
            Kind::Readout => insert("enabled", Value::Bool(false)),
            Kind::Check(checked) => {
                insert("toggle-type", Value::String(String::from("checkmark")));
                insert("toggle-state", Value::I32(i32::from(checked)));
            }
            Kind::Standard | Kind::Separator => {}
        }

        out
    }
}

fn root_properties(filter: &[String]) -> HashMap<String, Value> {
    let mut out = HashMap::new();

    if filter.is_empty() || filter.iter().any(|f| f == "children-display") {
        out.insert(
            String::from("children-display"),
            Value::String(String::from("submenu")),
        );
    }

    out
}

/// One node of the menu layout.
fn node(id: i32, properties: HashMap<String, Value>) -> Value {
    Value::Struct(vec![
        Value::I32(id),
        Value::Dict {
            key: Signature::STRING.to_owned(),
            value: Signature::VARIANT.to_owned(),
            entries: properties
                .into_iter()
                .map(|(k, v)| (Value::String(k), Value::Variant(Box::new(v))))
                .collect(),
        },
        Value::Array {
            element: Signature::VARIANT.to_owned(),
            values: Vec::new(),
        },
    ])
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::sync::{mpsc, watch};

    use super::*;
    use crate::{Config, Icons};

    fn tray() -> (Tray, mpsc::Receiver<Command>) {
        let (commands, commands_rx) = mpsc::channel(crate::COMMAND_QUEUE);

        let tray = Tray {
            config: Config {
                id: String::from("livemix"),
                title: String::from("livemix"),
                url: String::from("http://localhost:8140"),
                icons: Icons::new(),
                logs: None,
                volume_limit: 1.2,
            },
            shutdown: Arc::new(watch::Sender::new(None)),
            commands,
        };

        (tray, commands_rx)
    }

    fn device(id: &str, name: &str, active: bool) -> Device {
        Device {
            id: id.to_owned(),
            name: name.to_owned(),
            active,
        }
    }

    /// The device lines: label, whether each is a checkmark, and its state.
    fn device_lines(item: &Item<'_>) -> Vec<(String, Option<bool>)> {
        let entries = item.entries();
        let Some(title) = entries.iter().position(|entry| entry.id == DEVICE_TITLE) else {
            return Vec::new();
        };

        entries[title..]
            .iter()
            .take_while(|entry| !matches!(entry.kind, Kind::Separator))
            .map(|entry| {
                let checked = match entry.kind {
                    Kind::Check(checked) => Some(checked),
                    _ => None,
                };
                (entry.label.clone(), checked)
            })
            .collect()
    }

    #[test]
    fn each_device_is_a_checkmark_under_its_heading() {
        let (tray, _) = tray();
        let mut item = Item::new(&tray, Status::default(), Vec::new(), Vec::new());

        assert!(device_lines(&item).is_empty());
        assert!(item.entries().iter().all(|entry| entry.id != DEVICE_HEAD));

        item.set_devices(vec![
            device("hdmi", "HDMI speakers", true),
            device("headset", "Headset", false),
        ]);

        assert_eq!(
            device_lines(&item),
            [
                (String::from("Used devices"), None),
                (String::from("HDMI speakers"), Some(true)),
                (String::from("Headset"), Some(false)),
            ]
        );
    }

    #[test]
    fn checking_a_device_asks_for_the_opposite_of_its_state() {
        let (tray, mut commands) = tray();
        let mut item = Item::new(
            &tray,
            Status::default(),
            Vec::new(),
            vec![
                device("hdmi", "HDMI speakers", true),
                device("headset", "Headset", false),
            ],
        );

        item.clicked(device_id(0));
        item.clicked(device_id(1));
        item.clicked(device_id(2));

        assert_eq!(
            commands.try_recv().ok(),
            Some(Command::SetDeviceActive {
                id: String::from("hdmi"),
                active: false,
            })
        );
        assert_eq!(
            commands.try_recv().ok(),
            Some(Command::SetDeviceActive {
                id: String::from("headset"),
                active: true,
            })
        );
        assert!(commands.try_recv().is_err());
        assert!(item.running);
    }

    #[test]
    fn a_switched_device_updates_its_line_and_a_new_one_reshapes_the_menu() {
        let (tray, _) = tray();
        let hdmi = device("hdmi", "HDMI speakers", true);
        let headset = device("headset", "Headset", true);
        let mut item = Item::new(
            &tray,
            Status::default(),
            Vec::new(),
            vec![hdmi.clone(), headset.clone()],
        );
        let revision = item.revision;

        item.set_devices(vec![hdmi.clone(), device("headset", "Headset", false)]);
        let pending = mem::take(&mut item.pending);
        assert!(
            matches!(
                &pending[..],
                [Emit::Updated(ids), Emit::Properties(properties)]
                    if *ids == [device_id(1)] && *properties == [tray::Property::Devices]
            ),
            "a switched device did not update only its own line and the Devices property"
        );
        assert_eq!(item.revision, revision);

        item.set_devices(vec![hdmi.clone()]);
        let pending = mem::take(&mut item.pending);
        assert!(matches!(
            &pending[..],
            [Emit::Layout, Emit::Properties(properties)] if *properties == [tray::Property::Devices]
        ));
        assert_ne!(item.revision, revision);

        item.set_devices(vec![hdmi]);
        assert!(item.pending.is_empty());
    }

    #[tokio::test]
    async fn the_extension_reads_the_devices_and_switches_one_by_its_id() {
        let (tray, mut commands) = tray();
        let mut item = Item::new(
            &tray,
            Status::default(),
            Vec::new(),
            vec![
                device("hdmi", "HDMI speakers", true),
                device("headset", "Headset", false),
            ],
        );

        assert_eq!(
            TrayServer::devices(&mut item).await.ok(),
            Some(vec![
                (String::from("hdmi"), String::from("HDMI speakers"), true),
                (String::from("headset"), String::from("Headset"), false),
            ])
        );

        TrayServer::set_device_active(&mut item, String::from("headset"), true)
            .await
            .ok();
        TrayServer::set_device_active(&mut item, String::from("gone"), false)
            .await
            .ok();

        assert_eq!(
            commands.try_recv().ok(),
            Some(Command::SetDeviceActive {
                id: String::from("headset"),
                active: true,
            })
        );
        assert_eq!(
            commands.try_recv().ok(),
            Some(Command::SetDeviceActive {
                id: String::from("gone"),
                active: false,
            })
        );
        assert!(commands.try_recv().is_err());
    }

    /// The tags of the `se.tedro.Livemix.Tray` interface in `source`, with
    /// comments dropped and whitespace inside each tag collapsed.
    fn interface_tags(source: &str) -> Vec<String> {
        let start = source
            .find("<interface name=\"se.tedro.Livemix.Tray\">")
            .expect("interface start");
        let end = start + source[start..].find("</interface>").expect("interface end");
        let mut rest = &source[start..end];
        let mut tags = Vec::new();

        while let Some(open) = rest.find('<') {
            rest = &rest[open..];

            if let Some(comment) = rest.strip_prefix("<!--") {
                let close = comment.find("-->").expect("comment end");
                rest = &comment[close + 3..];
                continue;
            }

            let close = rest.find('>').expect("tag end");
            tags.push(
                rest[..=close]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            rest = &rest[close + 1..];
        }

        tags
    }

    /// The GNOME extension carries its own copy of the interface; it has to
    /// bind what this backend serves.
    #[test]
    fn the_gnome_extension_binds_the_interface_served_here() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let xml = std::fs::read_to_string(root.join("interfaces/se.tedro.Livemix.Tray.xml"))
            .expect("interface xml");
        let extension =
            std::fs::read_to_string(root.join("../livemix/assets/gnome-extension/extension.js"))
                .expect("extension.js");

        let served = interface_tags(&xml);
        assert!(served.iter().any(|tag| tag.contains("\"Devices\"")));
        assert_eq!(interface_tags(&extension), served);
    }

    /// The methods of the served interface with the types of the arguments
    /// each takes, and its properties.
    fn served() -> (HashMap<String, Vec<String>>, Vec<String>) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let xml = std::fs::read_to_string(root.join("interfaces/se.tedro.Livemix.Tray.xml"))
            .expect("interface xml");

        let mut methods = HashMap::new();
        let mut properties = Vec::new();
        let mut method = None;

        let attribute = |tag: &str, name: &str| {
            tag.split(&format!("{name}=\""))
                .nth(1)
                .and_then(|rest| rest.split('"').next())
                .map(str::to_owned)
        };

        for tag in interface_tags(&xml) {
            if tag.starts_with("<property ") {
                properties.extend(attribute(&tag, "name"));
            } else if tag.starts_with("<method ") {
                let name = attribute(&tag, "name").expect("method name");
                methods.insert(name.clone(), Vec::new());

                if !tag.ends_with("/>") {
                    method = Some(name);
                }
            } else if tag.starts_with("<arg ") && tag.contains("direction=\"in\"") {
                methods
                    .get_mut(method.as_deref().expect("arg outside a method"))
                    .expect("method")
                    .push(attribute(&tag, "type").expect("arg type"));
            } else if tag == "</method>" {
                method = None;
            }
        }

        (methods, properties)
    }

    /// One `call("Member", "(sd)", [a, b])` in the applet.
    #[derive(Debug)]
    struct AppletCall {
        member: String,
        signature: String,
        arguments: usize,
    }

    /// The string literal `rest` starts with, and what follows it.
    fn literal(rest: &str) -> (&str, &str) {
        let rest = rest.trim_start().strip_prefix('"').expect("string literal");
        let end = rest.find('"').expect("string end");
        (&rest[..end], &rest[end + 1..])
    }

    fn applet_calls(qml: &str) -> Vec<AppletCall> {
        let mut out = Vec::new();

        for (at, prefix) in qml.match_indices("call(\"") {
            let (member, rest) = literal(&qml[at + prefix.len() - 1..]);
            let rest = rest.trim_start().strip_prefix(',').expect("signature");
            let (signature, rest) = literal(rest);
            let list = rest
                .trim_start()
                .strip_prefix(',')
                .and_then(|rest| rest.trim_start().strip_prefix('['))
                .expect("argument list");

            let mut depth = 0;
            let mut commas = 0;
            let mut empty = true;

            for c in list.chars() {
                match c {
                    '[' | '(' => depth += 1,
                    ']' | ')' if depth == 0 => break,
                    ']' | ')' => depth -= 1,
                    ',' if depth == 0 => commas += 1,
                    c if !c.is_whitespace() => empty = false,
                    _ => {}
                }
            }

            out.push(AppletCall {
                member: member.to_owned(),
                signature: signature.to_owned(),
                arguments: if empty { 0 } else { commas + 1 },
            });
        }

        out
    }

    /// The Plasma widget calls the interface by hand rather than through a
    /// proxy built from it, so every method it calls has to be served, with the
    /// arguments it passes and the signature the binding converts them by, and
    /// every property it reads has to be served.
    #[test]
    fn the_plasma_applet_binds_the_interface_served_here() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let applet = root.join("../livemix/assets/plasma-applet");
        let qml = std::fs::read_to_string(applet.join("contents/ui/main.qml")).expect("main.qml");
        let metadata =
            std::fs::read_to_string(applet.join("metadata.json")).expect("metadata.json");

        let (methods, properties) = served();
        let calls = applet_calls(&qml);

        for call in &calls {
            let Some(types) = methods.get(&call.member) else {
                panic!("the applet calls {}, which is not served", call.member);
            };

            let signature = if types.is_empty() {
                String::new()
            } else {
                format!("({})", types.concat())
            };

            assert_eq!(call.signature, signature, "{call:?}");
            assert_eq!(call.arguments, types.len(), "{call:?}");
        }

        let reads = qml
            .match_indices("value(\"")
            .map(|(at, prefix)| literal(&qml[at + prefix.len() - 1..]).0)
            .collect::<Vec<_>>();

        for name in &reads {
            assert!(
                properties.iter().any(|p| p == name),
                "the applet reads {name}"
            );
        }

        for name in ["Attach", "Detach", "Open", "SetVolume", "SetMute"] {
            assert!(
                calls.iter().any(|call| call.member == name),
                "the applet never calls {name}"
            );
        }

        assert!(reads.contains(&"Controls"));

        assert!(qml.contains(&format!("\"{TRAY_NAME}\"")));
        assert!(qml.contains(&format!("\"{TRAY_PATH}\"")));
        assert!(metadata.contains(&format!(
            "\"X-Plasma-DBusActivationService\": \"{TRAY_NAME}\""
        )));
    }

    /// A panel's attachments are counted per caller, and one leaving the bus
    /// takes all of its own with it.
    #[test]
    fn the_item_steps_aside_while_any_panel_is_attached() {
        let (tray, _) = tray();
        let mut item = Item::new(&tray, Status::default(), Vec::new(), Vec::new());

        assert!(item.panels.is_empty());

        assert!(item.attach(":1.10"));
        assert!(!item.attach(":1.10"));
        assert!(item.attach(":1.11"));

        assert!(!item.detach(":1.10"));
        assert!(item.detach(":1.10"));
        assert!(!item.detach(":1.10"));
        assert!(!item.panels.is_empty());

        assert!(!item.gone(":1.12"));
        assert!(item.gone(":1.11"));
        assert!(item.panels.is_empty());
    }

    /// **A control reaches past unity**, up to the limit it was configured
    /// with and no further, whether moved by a panel or the wheel.
    #[tokio::test]
    async fn a_control_goes_past_unity_up_to_the_limit() {
        let (tray, mut commands) = tray();
        let mut item = Item::new(
            &tray,
            Status::default(),
            vec![Control {
                id: String::from("bus:1"),
                name: String::from("Music"),
                volume: 1.18,
                mute: false,
                group: crate::Group::Bus,
                disconnectable: false,
                connected: true,
            }],
            Vec::new(),
        );

        assert_eq!(TrayServer::volume_limit(&mut item).await.ok(), Some(1.2));

        item.nudge(1);
        TrayServer::set_volume(&mut item, String::from("bus:1"), 1.1)
            .await
            .ok();
        TrayServer::set_volume(&mut item, String::from("bus:1"), 5.0)
            .await
            .ok();

        let volumes = std::iter::from_fn(|| commands.try_recv().ok())
            .map(|command| match command {
                Command::SetVolume { volume, .. } => volume,
                other => panic!("{other:?}"),
            })
            .collect::<Vec<_>>();

        assert_eq!(volumes, [1.2, 1.1, 1.2]);
    }

    /// The load a panel plots is announced whenever it moves, and reads as
    /// negative before anything was measured.
    #[tokio::test]
    async fn the_load_is_served_as_a_share_of_a_cycle() {
        let (tray, _) = tray();
        let mut item = Item::new(&tray, Status::default(), Vec::new(), Vec::new());

        assert_eq!(TrayServer::load(&mut item).await.ok(), Some(-1.0));

        let graph = crate::Graph::new(480, 48000);
        item.set_status(Status {
            graph,
            load: graph.and_then(|graph| crate::Load::new(graph, 100, 5_000_000)),
            glitches: 0,
        });

        assert!(item.pending.iter().any(|emit| matches!(
            emit,
            Emit::Properties(properties) if properties.contains(&tray::Property::Load)
        )));
        assert_eq!(TrayServer::load(&mut item).await.ok(), Some(0.5));
    }

    /// Each control is a reading and a mute check, and checking it asks for
    /// the opposite of what it showed.
    #[test]
    fn a_control_is_a_reading_and_a_mute_switch() {
        let (tray, mut commands) = tray();
        let item = Item::new(
            &tray,
            Status::default(),
            vec![Control {
                id: String::from("bus:1"),
                name: String::from("Music"),
                volume: 0.5,
                mute: true,
                group: crate::Group::Bus,
                disconnectable: false,
                connected: true,
            }],
            Vec::new(),
        );

        let [head, level, mute] = control_ids(0);
        let entries = item.entries();
        let block = entries
            .iter()
            .skip_while(|entry| entry.id != head)
            .take(4)
            .map(|entry| entry.id)
            .collect::<Vec<_>>();

        assert_eq!(block[..3], [head, level, mute]);
        assert!(block.get(3).is_none_or(|id| *id < CONTROL_BASE));

        let mut item = item;
        item.clicked(level);
        item.clicked(mute);

        assert_eq!(
            commands.try_recv().ok(),
            Some(Command::SetMute {
                id: String::from("bus:1"),
                mute: false,
            })
        );
        assert!(commands.try_recv().is_err());
    }
}
