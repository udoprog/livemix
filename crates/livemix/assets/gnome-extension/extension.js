/*
 * livemix's panel indicator.
 *
 * Stock GNOME Shell hosts no StatusNotifierItem, so livemix serves a second,
 * much smaller interface for this extension to bind; see
 * `crates/systray/src/platform/unix.rs`. Everything shown here is a property of
 * that interface, already rendered on the other side: the strings are livemix's
 * words for its own state, not this file's opinion of them, which is what keeps
 * the panel and the tray menu from quoting the same mixer differently.
 *
 * The icons are the same drawing as the tray's and the favicon's, written per
 * level by `cargo run -p tools -- icons`.
 */

import Gio from 'gi://Gio';
import St from 'gi://St';
import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import * as Slider from 'resource:///org/gnome/shell/ui/slider.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

/* The tray's own name, one below livemix's. `se.tedro.Livemix` is the
 * application: it is D-Bus activatable, so watching *that* would make this
 * extension able to start a mixer nobody asked for, and it exists whether or not
 * there is a tray to draw. This name is published only while there is one. */
const NAME = 'se.tedro.Livemix.Tray';
const PATH = '/se/tedro/Livemix/Tray';

/* Any host implementing this is already drawing livemix's SNI item. */
const HOST = 'org.kde.StatusNotifierWatcher';

const IFACE = `
<node>
  <interface name="se.tedro.Livemix.Tray">
    <property name="Title" type="s" access="read"/>
    <property name="Url" type="s" access="read"/>
    <property name="Level" type="s" access="read"/>
    <property name="Summary" type="s" access="read"/>
    <property name="Graph" type="s" access="read"/>
    <property name="Glitches" type="s" access="read"/>
    <property name="Load" type="d" access="read"/>
    <property name="Controls" type="a(ssdbsbb)" access="read"/>
    <property name="VolumeLimit" type="d" access="read"/>
    <property name="Devices" type="a(ssb)" access="read"/>
    <property name="Widgets" type="a(sssiiisas)" access="read"/>
    <property name="Logs" type="b" access="read"/>
    <method name="Open"/>
    <method name="OpenLogs"/>
    <method name="Restart"/>
    <method name="Quit"/>
    <method name="SetVolume">
      <arg name="id" type="s" direction="in"/>
      <arg name="volume" type="d" direction="in"/>
    </method>
    <method name="SetMute">
      <arg name="id" type="s" direction="in"/>
      <arg name="mute" type="b" direction="in"/>
    </method>
    <method name="SetConnected">
      <arg name="id" type="s" direction="in"/>
      <arg name="connected" type="b" direction="in"/>
    </method>
    <method name="SetDeviceActive">
      <arg name="id" type="s" direction="in"/>
      <arg name="active" type="b" direction="in"/>
    </method>
    <method name="SetWidget">
      <arg name="id" type="s" direction="in"/>
      <arg name="position" type="i" direction="in"/>
    </method>
    <method name="Attach"/>
    <method name="Detach"/>
  </interface>
</node>`;

const LivemixProxy = Gio.DBusProxy.makeProxyWrapper(IFACE);

/* The levels there are an icon for. Anything else is drawn as `unknown`, since a
 * newer livemix naming a band this extension has never heard of is still a
 * livemix worth showing. */
const LEVELS = ['unknown', 'clear', 'tight', 'over'];

/* One strip livemix has offered the desktop: a slider, and the mute switch a
 * volume widget has always had beside one.
 *
 * The shell's own `Slider` rather than a bar drawn here, so it is dragged, keyed
 * and scrolled exactly as the system volume is — a livemix channel in this menu
 * should not be a different kind of control from the one directly above it.
 * It asks for little more than its knob, and the menu is only as wide as its
 * widest row, so `livemix-control-slider` gives it a minimum width.
 *
 * **What the slider carries is a fader position, not a gain**: `1` is unity and
 * the slider runs on past it to `VolumeLimit`, marked as overdrive the way the
 * system volume marks amplification. The taper is livemix's own (`api::fader`),
 * so the conversion is livemix's too;
 * this file has no opinion about decibels and must not acquire one, or the panel
 * and the mixing surface would put the same channel in two places.
 *
 * Mute is an icon button on the same row rather than a menu item of its own:
 * it is a switch *belonging to* this slider, drawn as the speaker every volume
 * widget on this desktop draws. */
const ControlItem = GObject.registerClass(
class ControlItem extends PopupMenu.PopupBaseMenuItem {
    _init(control, handlers) {
        /* Not activatable: the row holds its own controls, and a press meant for one
         * of them must not also be a press on the row that would close the
         * menu. */
        super._init({activate: false, reactive: true});

        this._id = control.id;
        this._handlers = handlers;
        /* Set while the slider is being written *to*, so the change it emits in
         * response is not sent straight back as a press. Without it every
         * refresh from the mixer bounces one back and the two chase each other
         * for as long as anything is moving. */
        this._writing = false;

        this._label = new St.Label({
            text: control.name,
            yAlign: Clutter.ActorAlign.CENTER,
        });
        this._label.add_style_class_name('livemix-control-name');
        this.add_child(this._label);

        this._slider = new Slider.Slider(0);
        this._slider.add_style_class_name('livemix-control-slider');
        this._slider.x_expand = true;
        this._slider.connect('notify::value', () => {
            if (this._writing) {
                return;
            }

            this._handlers.onVolume(this._id, this._slider.value);
        });
        this.add_child(this._slider);

        this._muteIcon = new St.Icon({styleClass: 'popup-menu-icon'});
        this._mute = new St.Button({
            child: this._muteIcon,
            styleClass: 'livemix-control-toggle',
            yAlign: Clutter.ActorAlign.CENTER,
            canFocus: true,
            accessibleName: 'Mute',
        });
        this._mute.connect('clicked', () => this._handlers.onMute(this._id, !this._muted));
        this.add_child(this._mute);

        /* A strip that offers to be disconnected from its devices gets the
         * switch its Connected setting has in the mixer; most do not. */
        this._connect = new St.Button({
            child: new St.Icon({
                iconName: 'insert-link-symbolic',
                styleClass: 'popup-menu-icon',
            }),
            styleClass: 'livemix-control-toggle',
            yAlign: Clutter.ActorAlign.CENTER,
            canFocus: true,
            accessibleName: 'Connected',
        });
        this._connect.connect('clicked', () =>
            this._handlers.onConnected(this._id, !this._connected));
        this.add_child(this._connect);

        this.setControl(control);
    }

    /* The strip as the mixer now holds it. Called on every refresh, so it must
     * be cheap and must not answer back; see `_writing`. */
    setControl(control) {
        this._label.text = control.name;

        this._writing = true;
        this._slider.maximum_value = Math.max(1, control.limit);
        this._slider.overdrive_start = 1;
        this._slider.value = control.volume;
        this._writing = false;

        this._muted = control.mute;
        this._muteIcon.iconName = control.mute
            ? 'audio-volume-muted-symbolic'
            : 'audio-volume-high-symbolic';
        this._lit(this._mute, control.mute);

        this._connected = control.connected;
        this._connect.visible = control.disconnectable;
        this._lit(this._connect, control.connected);
        this.opacity = control.connected ? 255 : 140;
    }

    _lit(button, on) {
        if (on) {
            button.add_style_pseudo_class('active');
        } else {
            button.remove_style_pseudo_class('active');
        }
    }
});

/* One enabled latency device: a switch saying whether it counts toward
 * compensation, the same state Settings > Latency and the tray menu show.
 *
 * `_writing` guards the same bounce as `ControlItem`'s: on newer shells
 * `setToggleState` emits `toggled` too, and a refresh from the mixer must not be
 * sent straight back as a press. */
const DeviceItem = GObject.registerClass(
class DeviceItem extends PopupMenu.PopupSwitchMenuItem {
    _init(device, onActive) {
        super._init(device.name, device.active);

        this._id = device.id;
        this._writing = false;

        this.connect('toggled', (_item, state) => {
            if (this._writing) {
                return;
            }

            onActive(this._id, state);
        });
    }

    setDevice(device) {
        this.label.text = device.name;

        this._writing = true;
        this.setToggleState(device.active);
        this._writing = false;
    }
});

/* A pinned toggle: a switch, guarded against echoing a refresh back as a press
 * the same way `DeviceItem` is. */
const ToggleWidgetItem = GObject.registerClass(
class ToggleWidgetItem extends PopupMenu.PopupSwitchMenuItem {
    _init(widget, onSet) {
        super._init(widget.name, widget.position !== 0);

        this._id = widget.id;
        this._writing = false;

        this.connect('toggled', (_item, state) => {
            if (this._writing) {
                return;
            }

            onSet(this._id, state ? 1 : 0);
        });
    }

    setWidget(widget) {
        this.label.text = widget.name;

        this._writing = true;
        this.setToggleState(widget.position !== 0);
        this._writing = false;
    }
});

/* A pinned range: its name, the shell's own slider over the control's travel,
 * and the reading livemix renders for where it stands.
 *
 * The slider runs from 0 to 1 and the position is a whole step between `min`
 * and `max`, so a drag is rounded to a step before it is sent, and only sent
 * when that step changed. */
const RangeWidgetItem = GObject.registerClass(
class RangeWidgetItem extends PopupMenu.PopupBaseMenuItem {
    _init(widget, onSet) {
        super._init({activate: false, reactive: true});

        this._id = widget.id;
        this._onSet = onSet;
        this._writing = false;

        this._label = new St.Label({yAlign: Clutter.ActorAlign.CENTER});
        this._label.add_style_class_name('livemix-control-name');
        this.add_child(this._label);

        this._slider = new Slider.Slider(0);
        this._slider.add_style_class_name('livemix-control-slider');
        this._slider.x_expand = true;
        this._slider.connect('notify::value', () => {
            if (this._writing) {
                return;
            }

            const span = this._max - this._min;
            const position = this._min + Math.round(this._slider.value * span);

            if (position !== this._position) {
                this._position = position;
                this._onSet(this._id, position);
            }
        });
        this.add_child(this._slider);

        this._reading = new St.Label({yAlign: Clutter.ActorAlign.CENTER});
        this._reading.add_style_class_name('livemix-widget-reading');
        this.add_child(this._reading);

        this.setWidget(widget);
    }

    setWidget(widget) {
        this._label.text = widget.name;
        this._reading.text = widget.reading;
        this._min = widget.min;
        this._max = widget.max;
        this._position = widget.position;

        const span = widget.max - widget.min;

        this._writing = true;
        this._slider.value = span > 0 ? (widget.position - widget.min) / span : 0;
        this._writing = false;
    }
});

/* A pinned choice: a submenu named for the control and what it is set to,
 * holding one item per option with the chosen one marked. */
const ChoiceWidgetItem = GObject.registerClass(
class ChoiceWidgetItem extends PopupMenu.PopupSubMenuMenuItem {
    _init(widget, onSet) {
        super._init(widget.name);

        this._id = widget.id;
        this._options = widget.choices.map((choice, index) => {
            const option = new PopupMenu.PopupMenuItem(choice);
            option.connect('activate', () => {
                if (index !== this._position) {
                    onSet(this._id, index);
                }
            });
            this.menu.addMenuItem(option);
            return option;
        });

        this.setWidget(widget);
    }

    setWidget(widget) {
        this._position = widget.position;

        const chosen = widget.choices[widget.position];
        this.label.text = chosen === undefined ? widget.name : `${widget.name}: ${chosen}`;

        const mark = PopupMenu.Ornament.CHECK ?? PopupMenu.Ornament.DOT;

        this._options.forEach((option, index) => {
            option.setOrnament(index === widget.position ? mark : PopupMenu.Ornament.NONE);
        });
    }
});

/* Which item draws a pinned control. A choice's options are part of what its
 * item is built from, so new options make a new item. */
const WIDGET_ITEMS = {
    toggle: ToggleWidgetItem,
    range: RangeWidgetItem,
    choice: ChoiceWidgetItem,
};

function widgetKey(widget) {
    return [widget.id, widget.kind, ...widget.choices].join('\n');
}

const Indicator = GObject.registerClass(
class Indicator extends PanelMenu.Button {
    _init(iconDir) {
        super._init(0.5, 'livemix');

        this._iconDir = iconDir;

        this._icon = new St.Icon({styleClass: 'system-status-icon'});
        this.add_child(this._icon);

        /* Summary, Graph, Glitches, the three lines the tray menu carries, in
         * the order it carries them: the load is what is being reported and the
         * buffer is the setting it was measured against. Inert, because they are
         * a readout and not a choice. */
        this._lines = [0, 1, 2].map(() => {
            const item = new PopupMenu.PopupMenuItem('', {reactive: false});
            item.add_style_class_name('livemix-readout');
            this.menu.addMenuItem(item);
            return item;
        });

        /* The sliders, in a section of their own so the run can be rebuilt
         * without disturbing the readouts above it or the actions below. It is
         * *above* the readouts' separator and below the readouts themselves:
         * what somebody opens this menu for is the volume, and what is above it
         * is the reading the volume is set against. */
        this._controlsSeparator = new PopupMenu.PopupSeparatorMenuItem();
        this.menu.addMenuItem(this._controlsSeparator);

        this._controls = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._controls);

        /* Keyed by the mixer's own identifier, so a refresh moves the sliders
         * that are already there rather than rebuilding the run: a slider torn
         * down and remade under a pointer is a drag that stops halfway. */
        this._items = new Map();

        /* The latency devices, below the sliders as the tray menu has them, under
         * a heading that is also their separator. */
        this._devicesSeparator = new PopupMenu.PopupSeparatorMenuItem(
            'Devices used for compensation');
        this.menu.addMenuItem(this._devicesSeparator);

        this._devices = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._devices);

        this._deviceItems = new Map();

        /* The controls pinned under Settings > System tray, after the devices,
         * in livemix's order. */
        this._widgetsSeparator = new PopupMenu.PopupSeparatorMenuItem();
        this.menu.addMenuItem(this._widgetsSeparator);

        this._widgets = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._widgets);

        this._widgetItems = new Map();

        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());

        /* Untranslated, like the tray's own menu: the readouts above them are
         * livemix's words and are not translated either, so a menu half in the
         * user's language would be the odder of the two. */
        this._open = new PopupMenu.PopupMenuItem('Open livemix');
        this.menu.addMenuItem(this._open);

        /* Beside quit rather than in a group of its own: they are the two ways to
         * end this run, and which one is wanted is read by comparing them. */
        this._restart = new PopupMenu.PopupMenuItem('Restart');
        this.menu.addMenuItem(this._restart);

        this._quit = new PopupMenu.PopupMenuItem('Quit');
        this.menu.addMenuItem(this._quit);

        this.setLevel('unknown');
    }

    setLevel(level) {
        const name = LEVELS.includes(level) ? level : 'unknown';
        this._icon.gicon = Gio.icon_new_for_string(`${this._iconDir}/livemix-${name}.svg`);
    }

    setLines(summary, graph, glitches) {
        const text = [summary, graph, glitches];

        this._lines.forEach((item, i) => {
            item.label.text = text[i] ?? '';
        });
    }

    /* The strips livemix is offering, in its own order.
     *
     * Reconciled rather than rebuilt: an item already showing a strip is handed
     * the new reading, one that is new is made, and one whose strip is gone is
     * destroyed. That is what keeps a slider being dragged from being replaced
     * underneath the pointer — the mixer publishes these once a second, and a
     * drag lasts longer than that. */
    setControls(controls, handlers) {
        const seen = new Set();

        for (const control of controls) {
            seen.add(control.id);

            const existing = this._items.get(control.id);

            if (existing) {
                existing.setControl(control);
                continue;
            }

            const item = new ControlItem(control, handlers);
            this._items.set(control.id, item);
            this._controls.addMenuItem(item);
        }

        for (const [id, item] of this._items) {
            if (!seen.has(id)) {
                item.destroy();
                this._items.delete(id);
            }
        }

        /* Nothing offered is nothing to separate: a mixer nobody has arranged
         * shows the readouts and the actions, with no gap between them where a
         * missing section used to be. */
        this._controlsSeparator.visible = this._items.size > 0;
    }

    /* The enabled latency devices, reconciled by identifier like the controls,
     * and kept in livemix's order. */
    setDevices(devices, onActive) {
        const seen = new Set(devices.map(device => device.id));

        for (const [id, item] of this._deviceItems) {
            if (!seen.has(id)) {
                item.destroy();
                this._deviceItems.delete(id);
            }
        }

        devices.forEach((device, index) => {
            let item = this._deviceItems.get(device.id);

            if (item) {
                item.setDevice(device);
            } else {
                item = new DeviceItem(device, onActive);
                this._deviceItems.set(device.id, item);
                this._devices.addMenuItem(item);
            }

            this._devices.moveMenuItem(item, index);
        });

        this._devicesSeparator.visible = this._deviceItems.size > 0;
    }

    /* The pinned controls, reconciled like the controls so a slider being
     * dragged is not replaced under the pointer. A kind this file does not
     * draw is left out. */
    setWidgets(widgets, onSet) {
        const drawn = widgets.filter(widget => widget.kind in WIDGET_ITEMS);
        const seen = new Set(drawn.map(widgetKey));

        for (const [key, item] of this._widgetItems) {
            if (!seen.has(key)) {
                item.destroy();
                this._widgetItems.delete(key);
            }
        }

        drawn.forEach((widget, index) => {
            const key = widgetKey(widget);
            let item = this._widgetItems.get(key);

            if (item) {
                item.setWidget(widget);
            } else {
                item = new WIDGET_ITEMS[widget.kind](widget, onSet);
                this._widgetItems.set(key, item);
                this._widgets.addMenuItem(item);
            }

            this._widgets.moveMenuItem(item, index);
        });

        this._widgetsSeparator.visible = this._widgetItems.size > 0;
    }

    connectActions(onOpen, onRestart, onQuit) {
        this._open.connect('activate', onOpen);
        this._restart.connect('activate', onRestart);
        this._quit.connect('activate', onQuit);
    }
});

/* A method call which fails is livemix having gone away between the press and
 * the call, which the watch is about to notice on its own. */
function report(returned, error) {
    if (error) {
        logError(error, 'livemix: call failed');
    }
}

export default class LivemixExtension extends Extension {
    enable() {
        this._iconDir = this.dir.get_child('icons').get_path();
        this._indicator = null;
        this._proxy = null;
        this._changed = 0;
        this._hostPresent = false;

        /* Nothing is drawn for a mixer that is not running, and the indicator
         * comes back on its own when one is started; the panel is not somewhere
         * a stale reading may sit. */
        this._livemixWatch = Gio.bus_watch_name(
            Gio.BusType.SESSION,
            NAME,
            Gio.BusNameWatcherFlags.NONE,
            () => this._connect(),
            () => this._disconnect());

        /* One icon, and the host that already exists wins. If AppIndicator (or
         * any other StatusNotifierItem host) is running it is already drawing
         * livemix's item, and a second icon would be livemix showing itself
         * twice. */
        this._hostWatch = Gio.bus_watch_name(
            Gio.BusType.SESSION,
            HOST,
            Gio.BusNameWatcherFlags.NONE,
            () => {
                this._hostPresent = true;
                this._sync();
            },
            () => {
                this._hostPresent = false;
                this._sync();
            });
    }

    disable() {
        if (this._livemixWatch) {
            Gio.bus_unwatch_name(this._livemixWatch);
            this._livemixWatch = 0;
        }

        if (this._hostWatch) {
            Gio.bus_unwatch_name(this._hostWatch);
            this._hostWatch = 0;
        }

        this._disconnect();
        this._iconDir = null;
    }

    _connect() {
        new LivemixProxy(Gio.DBus.session, NAME, PATH, (proxy, error) => {
            /* The name appeared, so this is a livemix which cannot answer for
             * itself rather than one which is not there. Nothing to draw either
             * way, and the watch will call back again if it restarts. */
            if (error) {
                logError(error, 'livemix: could not bind ' + NAME);
                return;
            }

            /* `disable()` may have run while the proxy was being built. */
            if (!this._livemixWatch) {
                return;
            }

            this._proxy = proxy;
            this._changed = proxy.connect('g-properties-changed', () => this._draw());
            this._sync();
        });
    }

    _disconnect() {
        if (this._proxy && this._changed) {
            this._proxy.disconnect(this._changed);
        }

        this._changed = 0;
        this._proxy = null;
        this._sync();
    }

    /* Whether there is an indicator at all, which is the one question both
     * watches and the proxy all answer a part of. */
    _sync() {
        const wanted = this._proxy !== null && !this._hostPresent;

        if (wanted && !this._indicator) {
            this._indicator = new Indicator(this._iconDir);
            this._indicator.connectActions(
                () => this._proxy?.OpenRemote(report),
                () => this._proxy?.RestartRemote(report),
                () => this._proxy?.QuitRemote(report));
            Main.panel.addToStatusArea(this.uuid, this._indicator);
            this._draw();
        } else if (!wanted && this._indicator) {
            this._indicator.destroy();
            this._indicator = null;
        }
    }

    _draw() {
        if (!this._indicator || !this._proxy) {
            return;
        }

        this._indicator.setLevel(this._proxy.Level ?? 'unknown');
        this._indicator.setLines(
            this._proxy.Summary ?? '',
            this._proxy.Graph ?? '',
            this._proxy.Glitches ?? '');

        /* `a(ssdbsbb)` arrives as an array of arrays, positionally. Named here
         * once so nothing below is reading `control[2]` and hoping. */
        const limit = this._proxy.VolumeLimit ?? 1;
        const controls = (this._proxy.Controls ?? []).map(
            ([id, name, volume, mute, group, disconnectable, connected]) =>
                ({id, name, volume, mute, group, disconnectable, connected, limit}));

        this._indicator.setControls(controls, {
            onVolume: (id, volume) => this._proxy?.SetVolumeRemote(id, volume, report),
            onMute: (id, mute) => this._proxy?.SetMuteRemote(id, mute, report),
            onConnected: (id, connected) =>
                this._proxy?.SetConnectedRemote(id, connected, report),
        });

        const devices = (this._proxy.Devices ?? []).map(
            ([id, name, active]) => ({id, name, active}));

        this._indicator.setDevices(devices,
            (id, active) => this._proxy?.SetDeviceActiveRemote(id, active, report));

        const widgets = (this._proxy.Widgets ?? []).map(
            ([id, name, kind, position, min, max, reading, choices]) =>
                ({id, name, kind, position, min, max, reading, choices}));

        this._indicator.setWidgets(widgets,
            (id, position) => this._proxy?.SetWidgetRemote(id, position, report));
    }
}
