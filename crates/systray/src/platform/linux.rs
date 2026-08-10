//! The StatusNotifierItem backend, which is what a tray icon is on a modern
//! Linux desktop.
//!
//! An item is not drawn by the application: it is published on the session bus
//! and a *host* renders it, so everything here is answering questions about what
//! the icon looks like rather than drawing it. The menu is a second interface
//! again, `com.canonical.dbusmenu`, served from its own object.
//!
//! # Desktop support
//!
//! KDE Plasma implements a host natively. GNOME Shell implements none at all and
//! has not since it dropped the XEmbed tray, so without something like the
//! "AppIndicator and KStatusNotifierItem Support" extension there is nobody to
//! register with — which is reported and then left alone, in case one appears
//! later.
//!
//! Which is why this backend serves a *second*, much smaller interface beside
//! the item: `se.tedro.Livemix.Tray`, which livemix's own GNOME Shell extension
//! binds (`gnome-extension/`). It is not a second tray protocol. An SNI host has
//! to be told what kind of thing it is drawing before it can draw it, and our
//! own extension already knows; what is left is the status and the two things a
//! user does with it, published as properties on one connection alongside
//! everything above.

use std::collections::HashMap;
use std::mem;

use anyhow::Result as AnyResult;
use tokio::sync::watch;
use tokio_dbus::org_freedesktop_dbus::{self, NameFlag};
use tokio_dbus::{ObjectPath, Signature};
use tokio_dbus_runtime::{Connection, Error, Incoming, NameOwnerChanged, Result, Value};

use crate::status::{Level, Status};
use crate::{Pixmap, Tray};

/// The generated bindings, in a module of their own so that the one thing they
/// warn about can be scoped to them.
///
/// `org.kde.StatusNotifierItem` declares `NewTitle`, `NewIcon`, `NewStatus` and
/// the rest, so the generated `Signal` enum has a common prefix — which is the
/// interface's naming, not something a consumer can rename.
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

/// The name the GNOME extension looks livemix up by.
///
/// Named after the interface it serves rather than after livemix, because
/// `se.tedro.Livemix` is not this: that one is the *application*, claimed by the
/// `instance` crate before anything else starts, and what is served on it is the
/// activation interface every desktop already knows. A tray is one thing livemix
/// happens to publish, so it is one name below.
///
/// The two are separate names on separate connections, which is what lets the
/// tray come and go with `--no-systray` while the mixer stays reachable — and
/// what keeps the extension from being able to *start* livemix by looking for
/// it, since only the application's name is activatable.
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

pub(crate) async fn run(tray: &Tray, status: &mut watch::Receiver<Status>) -> AnyResult<()> {
    let mut conn = Connection::session_bus().await?;
    tracing::debug!("Systray connected as {}", conn.unique_name());

    let mut item = Item::new(tray, *status.borrow_and_update());

    // Hosts which predate registration by object path look the item up by this
    // name, so the shape of it matters.
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    conn.acquire_name(&name, NameFlag::DO_NOT_QUEUE).await?;

    // The extension's name is well-known rather than per-process, since an
    // extension has no process to name. So a second livemix does not get it, and
    // is told rather than queued: a tray which appears the moment the mixer
    // being looked at exits is a panel reporting on something nobody asked
    // about. Not fatal, because everything above still works without it — and
    // a second livemix is now stopped long before this by the claim on the
    // application's own name, which makes this the belt to that one's braces.
    let tray_name = match conn.acquire_name(TRAY_NAME, NameFlag::DO_NOT_QUEUE).await {
        Ok(()) => true,
        Err(error) => {
            tracing::debug!("Not serving {TRAY_NAME} ({error})");
            false
        }
    };

    // So that the item can be registered again if the watcher restarts, which
    // is what happens every time the shell is reloaded.
    conn.watch_name(WATCHER_NAME).await?;

    let watcher = StatusNotifierWatcher::new(WATCHER_NAME, WATCHER_PATH);
    register(&watcher, &mut conn, &name).await;

    while item.running {
        // Whichever arm loses the race is resumed rather than restarted: what a
        // partly read message has consumed lives in the connection's buffers
        // and not in the future, so dropping the future costs nothing.
        //
        // The wake-up is carried out of the `select!` before it is acted on,
        // because both arms hold a borrow for as long as the macro's futures
        // are alive and handling either one needs the connection back.
        let wake = tokio::select! {
            incoming = conn.next() => Wake::Incoming(incoming?),
            result = status.changed() => {
                // Every sender is gone, so there is nothing left to report.
                if result.is_err() {
                    break;
                }

                Wake::Status
            }
        };

        match wake {
            Wake::Incoming(Incoming::Call(call)) => {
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
                    // Nothing recognised the call, so the caller is told rather
                    // than left waiting for a reply which never comes.
                    conn.reply_unknown_method(&call)?;
                }
            }
            // The watcher appeared, so the item is registered again. Only the
            // one name is watched, so anything decoding here is about it —
            // asked all the same, since a signal this does not recognise must
            // not be read as the watcher coming back.
            Wake::Incoming(Incoming::Signal(message)) => {
                if let Some(changed) = NameOwnerChanged::decode(&message)?
                    && changed.name == WATCHER_NAME
                    && changed.new_owner.is_some()
                {
                    register(&watcher, &mut conn, &name).await;
                }
            }
            // `Incoming` is `#[non_exhaustive]`, so a message this build has no
            // name for is one to ignore rather than one to stop over.
            Wake::Incoming(_) => {}
            Wake::Status => item.set_status(*status.borrow_and_update()),
        }

        item.flush(&mut conn).await?;
    }

    if tray_name {
        conn.release_name(TRAY_NAME).await?;
    }

    conn.release_name(&name).await?;
    conn.flush().await?;
    Ok(())
}

/// Why the loop woke, decided inside the `select!` and acted on outside it.
///
/// One of these exists at a time, for one turn of the loop, so the message it
/// carries is moved rather than boxed: an allocation per received message on a
/// connection that already copies the message out of its receive buffer would be
/// paying twice to make a local variable smaller.
#[allow(clippy::large_enum_variant)]
enum Wake {
    Incoming(Incoming),
    Status,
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
///
/// So answering copies. The alternative is decoding the PNG on the spot instead,
/// which is strictly more work for the same copy, and a host asks for an icon
/// when one changes rather than per frame.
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
    pending: Vec<Emit>,
    running: bool,
}

/// A signal owed to the host, emitted once the call being handled has been
/// replied to.
enum Emit {
    NewIcon,
    NewToolTip,
    NewStatus,
    /// The menu entries whose labels now read differently.
    Updated(Vec<i32>),
    /// The properties of `se.tedro.Livemix.Tray` which now read differently.
    Properties(Vec<tray::Property>),
}

/// One line of the status, which is a line of the menu *and* a property of the
/// livemix interface at once.
///
/// The two are named together because they are announced together off the same
/// comparison: a line which moved in one and not the other is a panel and a tray
/// menu quoting the same mixer differently.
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
    fn new(tray: &'a Tray, status: Status) -> Self {
        Self {
            tray,
            status,
            pending: Vec::new(),
            running: true,
        }
    }

    /// Take a new status, and work out what the host has to be told about.
    ///
    /// Only differences are announced, and differences in what is *rendered*
    /// rather than in the numbers behind it: the load moves every second, while
    /// the line reporting it changes far more rarely than that.
    fn set_status(&mut self, status: Status) {
        let previous = mem::replace(&mut self.status, status);

        let mut properties = Vec::new();

        if previous.level() != self.status.level() {
            // The icon is tinted by the level and the host's own notion of an
            // item needing attention is driven off it, so the two are always
            // restated together.
            self.pending.push(Emit::NewIcon);
            self.pending.push(Emit::NewStatus);
            properties.push(tray::Property::Level);
        }

        let mut updated = Vec::new();

        for line in &LINES {
            if (line.read)(&previous) != (line.read)(&self.status) {
                updated.push(line.id);
                properties.push(line.property);
            }
        }

        // The tooltip is those same lines, so it is out of date for exactly as
        // long as one of them is.
        if !updated.is_empty() {
            self.pending.push(Emit::NewToolTip);
            self.pending.push(Emit::Updated(updated));
        }

        // One signal per status rather than one per part of it: a proxy applies
        // the lot before it redraws either way, and a panel is cheaper to leave
        // alone than to tell twice.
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
                // `PropertiesChanged` is the signal a `Gio.DBusProxy` already
                // listens for, which is most of why the extension is as small as
                // it is. Codegen reads each value back through the server trait
                // below, so what is announced and what a `Get` would answer are
                // the same call and cannot come to disagree.
                //
                // `properties_invalidated` is deliberately never used: every
                // property here is a string this process is already holding, so
                // there is never a reason to make a reader come back and ask.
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

    /// The menu, rebuilt from the status rather than kept as a tree and patched.
    /// It is one level deep and eight lines long, and three of those lines are
    /// nothing but a rendering of the status, so a tree would be a copy of the
    /// status that could disagree with it.
    fn entries(&self) -> Vec<Entry> {
        vec![
            Entry::new(OPEN, format!("Open {}", self.tray.config.title)),
            Entry::separator(2),
            Entry::readout(LOAD, self.status.summary()),
            // Under the load rather than above it: the load is what is being
            // reported and the buffer is the setting it was measured against,
            // which is also the order in which one is acted on after the other.
            Entry::readout(BUFFER, self.status.graph_text()),
            Entry::readout(GLITCHES, self.status.glitches_text()),
            Entry::separator(6),
            // Beside quit rather than in a group of its own: they are the two
            // ways to end this run, and which one is wanted is read by comparing
            // them against each other.
            Entry::new(RESTART, String::from("Restart")),
            Entry::new(QUIT, String::from("Quit")),
        ]
    }

    fn entry(&self, id: i32) -> Option<Entry> {
        self.entries().into_iter().find(|entry| entry.id == id)
    }

    fn clicked(&mut self, id: i32) {
        match id {
            OPEN => self.tray.open(),
            // Both end the loop, which is what releases the bus names on the way
            // out. A restart wants that even more than a quit does: the process
            // replacing this one asks for the same two names.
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

    async fn scroll(&mut self, _delta: i32, _orientation: String) -> Result<()> {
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
///
/// It used to matter that it was: `PropertiesChanged` was encoded by hand, so
/// the announced value and the `Get` value were two pieces of code that could
/// drift, and a string-keyed funnel held them together. Codegen now reads every
/// announced value back through this trait (see `Emit::Properties`), so the two
/// are one call and there is nothing left to keep in step.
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

    /// The same arms the menu's own entries reach, rather than a second copy of
    /// what opening, restarting and quitting mean.
    async fn open(&mut self) -> Result<()> {
        self.clicked(OPEN);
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
}

impl DbusmenuServer for Item<'_> {
    async fn get_layout(
        &mut self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> Result<(u32, (i32, HashMap<String, Value>, Vec<Value>))> {
        let layout = if parent_id == ROOT {
            // A `recursionDepth` of `-1` means "the whole subtree", which is why
            // the depth is compared against zero rather than counted down to it.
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

        Ok((REVISION, layout))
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
        // Only meaningful for a handful of event types, none of which this menu
        // uses.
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

/// The revision a host uses to tell whether the *shape* of the menu has changed
/// under it. This menu has one shape and only ever relabels itself, so the
/// revision is fixed and `LayoutUpdated` is never emitted.
const REVISION: u32 = 1;

/// One line of the menu.
struct Entry {
    id: i32,
    label: String,
    kind: Kind,
}

enum Kind {
    Standard,
    Separator,
    /// A line which only reports something, greyed and inert.
    Readout,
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

    fn separator(id: i32) -> Self {
        Self {
            id,
            label: String::new(),
            kind: Kind::Separator,
        }
    }

    /// The properties a host reads to render this line.
    ///
    /// Only properties which differ from their default have to be sent, which is
    /// why `enabled` appears on a readout and nowhere else. An empty filter
    /// means the caller wants all of them.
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

        if let Kind::Readout = self.kind {
            insert("enabled", Value::Bool(false));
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
///
/// Each child is a `Value` encoded as a variant holding the node, which is what
/// makes the recursive `(ia{sv}av)` expressible with owned Rust values.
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
