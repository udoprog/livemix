/*
 * livemix's panel indicator.
 *
 * Stock GNOME Shell hosts no StatusNotifierItem, so livemix serves a second,
 * much smaller interface for this extension to bind — see
 * `crates/systray/src/platform/linux.rs`. Everything shown here is a property of
 * that interface, already rendered on the other side: the strings are livemix's
 * words for its own state, not this file's opinion of them, which is what keeps
 * the panel and the tray menu from quoting the same mixer differently.
 *
 * The icons are the same drawing as the tray's and the favicon's, written per
 * level by `cargo run -p tools -- icons`.
 */

import Gio from 'gi://Gio';
import St from 'gi://St';
import GObject from 'gi://GObject';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

/* The tray's own name, one below livemix's. `se.tedro.Livemix` is the
 * application — it is D-Bus activatable, so watching *that* would make this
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
    <method name="Open"/>
    <method name="Restart"/>
    <method name="Quit"/>
  </interface>
</node>`;

const LivemixProxy = Gio.DBusProxy.makeProxyWrapper(IFACE);

/* The levels there are an icon for. Anything else is drawn as `unknown`, since a
 * newer livemix naming a band this extension has never heard of is still a
 * livemix worth showing. */
const LEVELS = ['unknown', 'clear', 'tight', 'over'];

const Indicator = GObject.registerClass(
class Indicator extends PanelMenu.Button {
    _init(iconDir) {
        super._init(0.5, 'livemix');

        this._iconDir = iconDir;

        this._icon = new St.Icon({styleClass: 'system-status-icon'});
        this.add_child(this._icon);

        /* Summary, Graph, Glitches — the three lines the tray menu carries, in
         * the order it carries them: the load is what is being reported and the
         * buffer is the setting it was measured against. Inert, because they are
         * a readout and not a choice. */
        this._lines = [0, 1, 2].map(() => {
            const item = new PopupMenu.PopupMenuItem('', {reactive: false});
            item.add_style_class_name('livemix-readout');
            this.menu.addMenuItem(item);
            return item;
        });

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
         * comes back on its own when one is started — the panel is not somewhere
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
    }
}
