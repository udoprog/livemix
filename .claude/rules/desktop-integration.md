---
description: How livemix reaches the desktop — the tray, installation, single-instance activation, D-Bus and autostart.
paths:
  - "crates/systray/**"
  - "crates/instance/**"
  - "crates/autostart/**"
  - "crates/browser/**"
  - "crates/livemix/src/install.rs"
  - "crates/livemix/assets/**"
  - "crates/tools/src/icon.rs"
---

# Desktop integration

The tray, installing into the desktop, one instance per session, the D-Bus
bindings all three share, and starting with the session.

## System tray

`crates/systray`. The icon stands for the **DSP**: it renders `Status` — a
`Graph`, a `Load`, and a glitch count — and a left click opens the web UI. It
bands a load as `components/dsp.rs` does; the threshold is restated in
`status.rs`, so the two must change together. `Application::with_systray` pushes
a status once a second from its own select arm, because the tray is what watches
when no websocket is connected.

**Health is the same reading everywhere and nothing clears it.**
`SharedState::get_timings` answers `recent_health` — glitches over the last
`api::HEALTH_WINDOW` published windows (one minute) — for the tray, the status
badge and the DSP window alike. This works because `api::TimingSample::health` is
a delta, not a total.

**The desktop as a volume control.** A strip carrying `desktop`
(`api::ConfigField::Desktop`) is published on the same one-second tick:
`SharedState::desktop_controls` → `systray::Control` → the `Controls` property of
`se.tedro.Livemix.Tray`. Presses come back as `systray::Command` and go through
`update_state`, the same door a fader uses.

- **What crosses is a slider position, not a gain** — the taper lives in
  `api::fader` (`gain_to_slider` / `slider_to_gain`), re-exported by the
  frontend, so it is applied once.
- `api::DesktopTarget` is `ControlTarget` minus the send. Its text form is the
  kind plus the identifier's base64 token (`port:dulpNuZCppU`). Off by default,
  except the main bus.
- **A dbusmenu has no slider.** The GNOME extension draws the shell's `Slider`
  with a speaker-icon mute, reconciled by identifier rather than rebuilt; the
  Plasma widget does the same with a `ListModel`. An SNI host gets a readout
  plus a Mute checkmark, and the wheel over the icon
  (`StatusNotifierItem::Scroll`).
- **Solo is not offered to the desktop** anywhere: it stays in the mixer.

**Latency devices** follow the same path: the enabled ones go out as
`systray::Device` on the same tick, as dbusmenu checkmarks and as the `Devices`
property; `SetDeviceActive` comes back as `Command::SetDeviceActive`. The
extension draws them as switches under a "Devices used for compensation"
heading.

`platform.rs` picks one backend per target: a module exposing `run`, taking the
`&Tray` and a `&mut watch::Receiver` each for the `Status`, the controls, the
devices and closing. The Linux backend serves `org.kde.StatusNotifierItem` and
`com.canonical.dbusmenu` over tokio-dbus. Tray text is not localized.

**Stock GNOME hosts no StatusNotifierItem**, so the Linux backend also serves
`se.tedro.Livemix.Tray` at `/se/tedro/Livemix/Tray`, which livemix's **own GNOME
Shell extension** (`crates/livemix/assets/gnome-extension`, `livemix@tedro.se`)
binds as a `Gio.DBusProxy`. No icon crosses that bus — the extension ships one
drawing per level and picks by `Level::name`. It **hides itself while
`org.kde.StatusNotifierWatcher` has an owner**. The tray's bus name sits one
below `se.tedro.Livemix`, which `instance` claims: two names, because only the
application's is activatable.

**On Plasma, a dbusmenu cannot hold a slider**, so livemix ships a **Plasma 6
widget** too (`crates/livemix/assets/plasma-applet`, id `se.tedro.livemix`),
binding the same interface through `org.kde.plasma.workspace.dbus`. The system
tray loads it while `se.tedro.Livemix.Tray` has an owner
(`X-Plasma-DBusActivationService`); a left click opens its popup, the right
click carries Open, the log folder, Restart and Quit. It calls `Attach` when
bound and `Detach` when it goes, and **while any caller is attached the SNI
item releases its bus name**, which is how a watcher drops it, so the tray
shows livemix once. A caller leaving the bus counts as detaching. Its calls are
held to the interface by `the_plasma_applet_binds_the_interface_served_here`,
since it has no proxy built from the XML.

`Item::set_status` computes what moved once, as a `LINES` table naming each
line's menu id and its `tray::Property` together. `tray::properties_changed`
reads announced values back through `TrayServer`, so announcement and `Get` are
one piece of code.

**The crate draws nothing** — `Systray::with_icons` takes a `Pixmap` set per
`Level`; `Pixmap::from_png` rotates RGBA8 to ARGB32. The drawing is
`crates/tools/src/icon.rs`, rendered three ways from one `rects()`: tray PNGs at
22/44 (`crates/livemix/assets/tray/`, embedded via generated `tray_icons.rs`),
`crates/web/assets/favicon.svg` (drawn at `Level::Clear`), and one SVG per level
for the extension. All committed, all rewritten by `cargo run -p tools -- icons`.
Adding a `Level` means `Level::ALL`, `index`, `name` and `icon::rgb`.

A tray is a nicety: a backend that cannot start is logged and livemix carries on.

## Installing into the desktop

`livemix --install` writes five things under `$XDG_DATA_HOME`: a desktop entry in
`applications/`, `icons/hicolor/scalable/apps/livemix.svg`, a D-Bus service file
in `dbus-1/services/`, the GNOME extension, and the Plasma widget in
`plasma/plasmoids/`. `--uninstall` removes all five, and removing nothing is a
success. Per-user.

The entry is `se.tedro.Livemix.desktop`: the spec says a `DBusActivatable`
application's bus name **is** its desktop file name, so the entry, the service
file and the name `instance` claims are one `install::APP_ID`. The old
`livemix.desktop` is removed by an install too.

**A service file the bus has not read is not a service** — `--install` ends by
calling `org.freedesktop.DBus.ReloadConfig` (`instance::reload_services`),
because the bus has no watch on a directory that did not exist at its startup.
`--uninstall` calls it too.

`Exec` differs between the two files: the entry's carries `--open` (the fallback
for a desktop that does not activate), the service file's does not (whatever
started livemix is about to call `Activate`). Quoting differs too, hence
`install::service_exec` beside `autostart::desktop::exec`. `Exec` is whatever
`current_exe` resolves to.

The extension is **enabled** through `gnome-extensions`, because whether an
extension is on is the shell's answer. `Enabling` has three answers (refused /
not GNOME / agreed), none of them an error; `install`/`uninstall` answer a
`Report` whose `notes` are what is left to do.

**This is not autostart** — that entry goes in `autostart/`. Same file *format*,
so the escaping for both is `autostart::desktop` (`escape`, `quote`, `exec`),
unconditional. The autostart entry names the icon only via
`install::installed_icon`, taken as a *function* so it is asked when the entry is
written. The icon, extension and widget are embedded (`include_str!`) and live
under `crates/livemix/assets`; their files are **listed** in `EXTENSION` and
`APPLET`, not walked. The widget reuses the extension's level SVGs.

## One instance, and how anything reaches it

`crates/instance`, a `platform.rs` per target. A launch acquires
`se.tedro.Livemix` on the session bus **before opening the database or binding
anything**: whoever gets the name is the mixer, and whoever does not asks it to
show itself and exits *successfully*.

**It is activation, not only exclusion.** `org.freedesktop.Application` is the
spec's interface, so the bus starts livemix on demand and calls `Activate`.
What that means is decided once in `instance::activated` — `browser::open`, the
same call the tray click makes.

The claim is two halves: `acquire` before anything is bound, `Primary::spawn(url)`
once there is a port. Three deliberate non-errors: no session bus is `Primary`; a
name taken but unanswering is retried once (that is what a restart looks like
from the inside); a name held by something alive is `Secondary`.
`--no-single-instance` gives the whole thing up.

## Talking D-Bus

`systray`, `instance` and `realtime` all use `tokio-dbus` 0.2.0 with bindings
generated from `interfaces/*.xml` by each crate's `build.rs`.

- **A call has a deadline** — `Connection::DEFAULT_TIMEOUT` is 25s; `instance`
  sets five. Nothing needs `tokio::time`.
- **`Error::is_timeout()` / `is_name_taken()`** classify a failure, which is what
  lets `instance::acquire` tell a gone owner from a silent one.
- **`Connection::watch_name` + `NameOwnerChanged::decode`** follows a name.
- **`conn.reply_unknown_method(&call)`** closes the dispatch chain — a generated
  `dispatch` answers `false`, and an unanswered call is a caller waiting.
- For a server with properties, use the generated `Property` enum and
  `properties_changed` rather than encoding the signal.


## Autostart

`crates/autostart`. Starting with the session is the one setting livemix does not
own — the truth is a desktop entry the session's own settings can change — so it
is not a `config` key. `SetAutostartRequest` asks and
`StateEvent::AutostartUpdated` reports what the platform has, polled on the 1s
tick in `web.rs`. Nothing is cached or written to the database.

`platform.rs` picks a backend exposing `status` and `set`. `status` answers
*supported* separately from *enabled*, and `supported: false` hides the toggle.
The XDG backend writes `$XDG_CONFIG_HOME/autostart/livemix.desktop`, honouring
`Hidden=true` and `X-GNOME-Autostart-enabled=false` as off.
`org.freedesktop.portal.Background` can only *ask*, so it can sit beside this
backend but never replace it. `main.rs` decides which arguments the entry repeats
(`--bind`, an explicit `--db`, `--no-systray`); no `with_autostart` reports
`supported: false`, which is what e2e runs as.

