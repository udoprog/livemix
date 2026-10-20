import QtQuick
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.extras as PlasmaExtras
import org.kde.plasma.plasmoid
import org.kde.plasma.workspace.dbus as DBus

PlasmoidItem {
    id: root

    readonly property string service: "se.tedro.Livemix.Tray"
    readonly property string objectPath: "/se/tedro/Livemix/Tray"
    readonly property real scrollStep: 0.05

    readonly property bool bound: watcher.registered
    property bool attached: false
    property int revision: 0

    readonly property string level: {
        const level = value("Level", "unknown");
        return ["unknown", "clear", "tight", "over"].includes(level) ? level : "unknown";
    }
    readonly property string summary: value("Summary", "")
    readonly property string buffer: value("Graph", "")
    readonly property string glitches: value("Glitches", "")
    readonly property var lines: [root.summary, root.buffer, root.glitches].filter(line => line !== "")
    readonly property real load: value("Load", -1)
    readonly property real volumeLimit: Math.max(1, value("VolumeLimit", 1))
    readonly property var controls: rows(value("Controls", []), [["key", String], ["name", String], ["volume", Number], ["mute", Boolean], ["group", String], ["disconnectable", Boolean], ["connected", Boolean]])
    readonly property var groupNames: ({ "input": "Inputs", "output": "Outputs", "bus": "Buses", "dca": "DCAs" })
    readonly property var devices: rows(value("Devices", []), [["key", String], ["name", String], ["active", Boolean]])
    // A choice's options travel as one string, one option per line, since a
    // ListModel turns an array field into a nested model.
    readonly property var widgets: rows(value("Widgets", []), [["key", String], ["name", String], ["kind", String], ["position", Number], ["min", Number], ["max", Number], ["reading", String], ["choices", choices => (Array.isArray(choices) ? choices : []).map(String).join("\n")]]).filter(widget => ["toggle", "range", "choice"].includes(widget.kind))
    readonly property bool logs: value("Logs", false)

    readonly property int historyLength: 60
    property var loadHistory: []

    readonly property int holdTime: 3000
    property var held: ({})

    property var known: ({})

    // The binding hands values over as its own D-Bus types, which only
    // serialize faithfully, and a string or a double among them is
    // `{"value": x}`.
    function plain(value) {
        if (Array.isArray(value)) {
            return value.map(plain);
        }

        if (value !== null && typeof value === "object" && "value" in value) {
            return plain(value.value);
        }

        return value;
    }

    // The binding stores a property in one of three shapes depending on how it
    // arrived: a `Get` reply wraps it in a one-element list, `GetAll` does not,
    // and `PropertiesChanged` stores scalars bare and an array of structs as
    // something that does not serialize at all. Only the element types of this
    // interface tell a wrapped list of rows from a bare one: every row starts
    // with a string, so a list whose items are all lists is a wrapper.
    function decode(raw, fallback) {
        const json = raw === undefined || raw === null ? undefined : JSON.stringify(raw);

        if (json === undefined) {
            return undefined;
        }

        let value = plain(JSON.parse(json));

        if (Array.isArray(fallback)) {
            if (!Array.isArray(value)) {
                return undefined;
            }

            if (value.length === 1 && Array.isArray(value[0]) && value[0].every(Array.isArray)) {
                value = value[0];
            }

            return value.every(Array.isArray) ? value : undefined;
        }

        if (Array.isArray(value) && value.length === 1) {
            value = value[0];
        }

        return typeof value === typeof fallback && !Array.isArray(value) ? value : undefined;
    }

    // A property of the Tray interface: the last readable value it held, so a
    // moment where the binding holds it unreadably changes nothing on screen,
    // or `fallback` before it was ever read. Reading `revision` makes a binding
    // over this re-run when the map changes, including for a property that did
    // not exist yet when it first ran.
    function value(name, fallback) {
        root.revision;
        const value = decode(tray.properties ? tray.properties[name] : undefined, fallback);

        if (value !== undefined) {
            root.known[name] = value;
            return value;
        }

        return name in root.known ? root.known[name] : fallback;
    }

    // A D-Bus array of structs, as an array of arrays, with each field named
    // and typed once here.
    function rows(list, fields) {
        return list.map(row => {
            const out = {};
            fields.forEach(([field, type], index) => out[field] = type(row[index]));
            return out;
        });
    }

    // `signature` is the arguments' as a struct, such as `(sd)`, which is what
    // the binding converts JavaScript values by; without it they are dropped.
    function call(member, signature, args) {
        DBus.SessionBus.asyncCall({
            service: root.service,
            path: root.objectPath,
            iface: root.service,
            member: member,
            signature: signature,
            arguments: args,
        });
    }

    function syncAttached() {
        if (root.bound && !root.attached) {
            root.attached = true;
            call("Attach", "", []);
        } else if (!root.bound) {
            root.attached = false;
            root.known = {};
            root.revision++;
        }
    }

    // A press shows at once and is kept over what the mixer reports until the
    // mixer reports it back, so a refresh taken before the press landed does
    // not flick the control back for a moment.
    function hold(key, field, value) {
        root.held[key + "\n" + field] = { value: value, until: Date.now() + root.holdTime };
    }

    function same(a, b) {
        return typeof a === "number" && typeof b === "number" ? Math.abs(a - b) < 0.002 : a === b;
    }

    function settled(key, field, incoming, current) {
        const id = key + "\n" + field;
        const pending = root.held[id];

        if (pending === undefined) {
            return incoming;
        }

        if (same(pending.value, incoming) || Date.now() > pending.until) {
            delete root.held[id];
            return incoming;
        }

        return current;
    }

    // Brings `model` to `rows` in place: a row keeps its delegate, so a refresh
    // landing during a drag does not replace the slider under it, and only the
    // fields that moved are written. The rows are rebuilt only when the set of
    // keys changes.
    function reconcile(model, rows, fields) {
        const keyed = rows.length === model.count
            && rows.every((row, index) => model.get(index).key === row.key);

        if (!keyed) {
            model.clear();
            rows.forEach(row => model.append(row));
            return;
        }

        rows.forEach((row, index) => {
            const current = model.get(index);

            fields.forEach(field => {
                const value = root.settled(row.key, field, row[field], current[field]);

                if (!root.same(value, current[field])) {
                    model.setProperty(index, field, value);
                }
            });
        });
    }

    function press(model, index, field, value) {
        const key = model.get(index).key;
        model.setProperty(index, field, value);
        hold(key, field, value);
        return key;
    }

    function setVolume(index, volume) {
        call("SetVolume", "(sd)", [press(controlModel, index, "volume", volume), volume]);
    }

    function setMute(index, mute) {
        call("SetMute", "(sb)", [press(controlModel, index, "mute", mute), mute]);
    }

    function setConnected(index, connected) {
        call("SetConnected", "(sb)", [press(controlModel, index, "connected", connected), connected]);
    }

    function setDeviceActive(index, active) {
        call("SetDeviceActive", "(sb)", [press(deviceModel, index, "active", active), active]);
    }

    function setWidget(index, position) {
        call("SetWidget", "(si)", [press(widgetModel, index, "position", position), position]);
    }

    function nudge(notches) {
        if (controlModel.count === 0 || notches === 0) {
            return;
        }

        const current = controlModel.get(0).volume;
        const volume = Math.max(0, Math.min(root.volumeLimit, current + notches * root.scrollStep));

        if (volume !== current) {
            setVolume(0, volume);
        }
    }

    function sample() {
        root.loadHistory = root.loadHistory.concat([root.load]).slice(-root.historyLength);
    }

    function fade(color, alpha) {
        return Qt.rgba(color.r, color.g, color.b, alpha);
    }

    // Each sample is a bar of the share of a cycle the worst one took, scaled
    // to the busiest sample in view; a line marks the deadline once the scale
    // reaches it, and a bar past it is drawn as a warning.
    function paintLoad(ctx, width, height) {
        ctx.reset();

        const samples = root.loadHistory;
        const peak = samples.reduce((a, b) => Math.max(a, b), 0);
        const top = Math.max(0.25, peak * 1.15);
        const step = width / root.historyLength;
        const first = root.historyLength - samples.length;
        const y = share => height - Math.min(share / top, 1) * height;

        ctx.fillStyle = fade(Kirigami.Theme.textColor, 0.06);
        ctx.fillRect(0, 0, width, height);

        samples.forEach((share, index) => {
            if (share < 0) {
                return;
            }

            ctx.fillStyle = share >= 1 ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.highlightColor;
            const bar = Math.min(y(share), height - 1);
            ctx.fillRect((first + index) * step, bar, Math.max(1, step - 1), height - bar);
        });

        if (top >= 1) {
            ctx.strokeStyle = fade(Kirigami.Theme.negativeTextColor, 0.6);
            ctx.lineWidth = 1;
            ctx.beginPath();
            ctx.moveTo(0, Math.round(y(1)) + 0.5);
            ctx.lineTo(width, Math.round(y(1)) + 0.5);
            ctx.stroke();
        }
    }

    onBoundChanged: syncAttached()
    onControlsChanged: reconcile(controlModel, root.controls, ["name", "volume", "mute", "group", "disconnectable", "connected"])
    onDevicesChanged: reconcile(deviceModel, root.devices, ["name", "active"])
    onWidgetsChanged: reconcile(widgetModel, root.widgets, ["name", "kind", "position", "min", "max", "reading", "choices"])
    Component.onCompleted: syncAttached()
    Component.onDestruction: {
        if (root.attached) {
            call("Detach", "", []);
        }
    }

    ListModel {
        id: controlModel
    }

    ListModel {
        id: deviceModel
    }

    ListModel {
        id: widgetModel
    }

    Timer {
        interval: 1000
        repeat: true
        running: root.bound
        onTriggered: root.sample()
    }

    DBus.DBusServiceWatcher {
        id: watcher
        busType: DBus.BusType.Session
        watchedService: root.service
    }

    DBus.Properties {
        id: tray
        busType: DBus.BusType.Session
        service: root.bound ? root.service : ""
        path: root.objectPath
        iface: root.service
        onRefreshed: root.revision++
        onPropertyMapChanged: root.revision++
        onPropertiesChanged: (iface, changed, invalidated) => {
            Object.keys(changed).concat(invalidated).forEach(name => tray.update(name));
            root.revision++;
        }
    }

    Plasmoid.icon: "livemix"
    Plasmoid.title: value("Title", "livemix")
    Plasmoid.status: {
        if (!root.bound) {
            return PlasmaCore.Types.HiddenStatus;
        }

        return root.level === "over" ? PlasmaCore.Types.NeedsAttentionStatus : PlasmaCore.Types.ActiveStatus;
    }

    toolTipMainText: value("Title", "livemix")
    toolTipSubText: root.lines.join("\n")

    Plasmoid.contextualActions: [
        PlasmaCore.Action {
            text: "Open livemix"
            icon.name: "livemix"
            enabled: root.bound
            onTriggered: root.call("Open", "", [])
        },
        PlasmaCore.Action {
            text: "Open log folder"
            icon.name: "folder-open"
            visible: root.logs
            enabled: root.bound
            onTriggered: root.call("OpenLogs", "", [])
        },
        PlasmaCore.Action {
            isSeparator: true
        },
        PlasmaCore.Action {
            text: "Restart"
            icon.name: "view-refresh"
            enabled: root.bound
            onTriggered: root.call("Restart", "", [])
        },
        PlasmaCore.Action {
            text: "Quit"
            icon.name: "application-exit"
            enabled: root.bound
            onTriggered: root.call("Quit", "", [])
        }
    ]

    compactRepresentation: MouseArea {
        acceptedButtons: Qt.LeftButton
        hoverEnabled: true
        onClicked: root.expanded = !root.expanded
        onWheel: wheel => root.nudge(Math.sign(wheel.angleDelta.y))

        Kirigami.Icon {
            anchors.fill: parent
            source: Qt.resolvedUrl("../icons/livemix-" + root.level + ".svg")
            active: parent.containsMouse
        }
    }

    fullRepresentation: PlasmaExtras.Representation {
        Layout.minimumWidth: Kirigami.Units.gridUnit * 18
        Layout.preferredWidth: Kirigami.Units.gridUnit * 22
        Layout.preferredHeight: implicitHeight
        Layout.maximumHeight: Kirigami.Units.gridUnit * 40

        footer: PlasmaExtras.PlasmoidHeading {
            position: PlasmaComponents.ToolBar.Footer

            contentItem: RowLayout {
                Item {
                    Layout.fillWidth: true
                }

                PlasmaComponents.Button {
                    text: "Open livemix"
                    icon.name: "livemix"
                    enabled: root.bound
                    onClicked: {
                        root.call("Open", "", []);
                        root.expanded = false;
                    }
                }
            }
        }

        contentItem: ColumnLayout {
            spacing: Kirigami.Units.smallSpacing

            PlasmaComponents.Label {
                Layout.fillWidth: true
                visible: text !== ""
                text: root.summary
                font.features: { "tnum": 1 }
                elide: Text.ElideRight
            }

            Canvas {
                id: loadGraph

                Layout.fillWidth: true
                Layout.preferredHeight: Kirigami.Units.gridUnit * 2.5
                visible: root.bound
                onPaint: root.paintLoad(getContext("2d"), width, height)
                onWidthChanged: requestPaint()
                onHeightChanged: requestPaint()

                Connections {
                    target: root

                    function onLoadHistoryChanged() {
                        loadGraph.requestPaint();
                    }
                }
            }

            PlasmaComponents.Label {
                Layout.fillWidth: true
                visible: text !== ""
                text: root.buffer
                font.features: { "tnum": 1 }
                opacity: 0.7
                elide: Text.ElideRight
            }

            PlasmaComponents.Label {
                Layout.fillWidth: true
                visible: text !== ""
                text: root.glitches
                font.features: { "tnum": 1 }
                opacity: 0.7
                elide: Text.ElideRight
            }

            Kirigami.Separator {
                Layout.fillWidth: true
                Layout.topMargin: Kirigami.Units.smallSpacing
                Layout.bottomMargin: Kirigami.Units.smallSpacing
            }

            PlasmaComponents.Label {
                Layout.fillWidth: true
                visible: controlModel.count === 0
                text: "No strips are offered here yet. Choose them in livemix."
                wrapMode: Text.WordWrap
                opacity: 0.7
            }

            Repeater {
                model: controlModel

                ColumnLayout {
                    id: strip

                    required property int index
                    required property string name
                    required property real volume
                    required property bool mute
                    required property string group
                    required property bool disconnectable
                    required property bool connected

                    Layout.fillWidth: true
                    spacing: 0

                    PlasmaExtras.ListSectionHeader {
                        Layout.fillWidth: true
                        visible: strip.index === 0 || controlModel.get(strip.index - 1).group !== strip.group
                        text: root.groupNames[strip.group] || strip.group
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Kirigami.Units.smallSpacing
                        opacity: strip.connected ? 1 : 0.5

                        PlasmaComponents.ToolButton {
                            icon.name: strip.mute ? "audio-volume-muted" : "audio-volume-high"
                            display: PlasmaComponents.AbstractButton.IconOnly
                            text: strip.mute ? "Unmute" : "Mute"
                            onClicked: root.setMute(strip.index, !strip.mute)

                            PlasmaComponents.ToolTip.text: text
                            PlasmaComponents.ToolTip.visible: hovered
                            PlasmaComponents.ToolTip.delay: Kirigami.Units.toolTipDelay
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 0

                            PlasmaComponents.Label {
                                Layout.fillWidth: true
                                text: strip.name
                                elide: Text.ElideRight
                            }

                            PlasmaComponents.Slider {
                                Layout.fillWidth: true
                                from: 0
                                to: root.volumeLimit
                                stepSize: 0.01
                                value: strip.volume
                                opacity: strip.mute ? 0.5 : 1
                                onMoved: root.setVolume(strip.index, value)
                            }
                        }

                        PlasmaComponents.Label {
                            Layout.alignment: Qt.AlignBottom
                            Layout.minimumWidth: Kirigami.Units.gridUnit * 2
                            horizontalAlignment: Text.AlignRight
                            text: Math.round(strip.volume * 100) + "%"
                            font.features: { "tnum": 1 }
                            opacity: 0.7
                        }

                        PlasmaComponents.ToolButton {
                            visible: strip.disconnectable
                            icon.name: "insert-link"
                            display: PlasmaComponents.AbstractButton.IconOnly
                            checkable: true
                            checked: strip.connected
                            text: strip.connected ? "Connected" : "Disconnected"
                            onToggled: root.setConnected(strip.index, checked)

                            PlasmaComponents.ToolTip.text: text
                            PlasmaComponents.ToolTip.visible: hovered
                            PlasmaComponents.ToolTip.delay: Kirigami.Units.toolTipDelay
                        }
                    }
                }
            }

            PlasmaExtras.ListSectionHeader {
                Layout.fillWidth: true
                visible: deviceModel.count > 0
                text: "Used devices"
            }

            Repeater {
                model: deviceModel

                PlasmaComponents.CheckBox {
                    required property int index
                    required property string name
                    required property bool active

                    Layout.fillWidth: true
                    text: name
                    checked: active
                    onToggled: root.setDeviceActive(index, checked)
                }
            }

            PlasmaExtras.ListSectionHeader {
                Layout.fillWidth: true
                visible: widgetModel.count > 0
                text: "Pinned controls"
            }

            Repeater {
                model: widgetModel

                ColumnLayout {
                    id: widget

                    required property int index
                    required property string name
                    required property string kind
                    required property real position
                    required property real min
                    required property real max
                    required property string reading
                    required property string choices

                    Layout.fillWidth: true
                    spacing: 0

                    PlasmaComponents.Switch {
                        Layout.fillWidth: true
                        visible: widget.kind === "toggle"
                        text: widget.name
                        checked: widget.position !== 0
                        onToggled: root.setWidget(widget.index, checked ? 1 : 0)
                    }

                    PlasmaComponents.Label {
                        Layout.fillWidth: true
                        visible: widget.kind !== "toggle"
                        text: widget.name
                        elide: Text.ElideRight
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        visible: widget.kind === "range"
                        spacing: Kirigami.Units.smallSpacing

                        PlasmaComponents.Slider {
                            Layout.fillWidth: true
                            from: widget.min
                            to: widget.max
                            stepSize: 1
                            value: widget.position
                            onMoved: root.setWidget(widget.index, Math.round(value))
                        }

                        PlasmaComponents.Label {
                            Layout.minimumWidth: Kirigami.Units.gridUnit * 3
                            horizontalAlignment: Text.AlignRight
                            text: widget.reading
                            font.features: { "tnum": 1 }
                            opacity: 0.7
                        }
                    }

                    PlasmaComponents.ComboBox {
                        Layout.fillWidth: true
                        visible: widget.kind === "choice"
                        model: widget.choices === "" ? [] : widget.choices.split("\n")
                        currentIndex: widget.position
                        onActivated: chosen => root.setWidget(widget.index, chosen)
                    }
                }
            }

            Item {
                Layout.fillHeight: true
            }
        }
    }
}
