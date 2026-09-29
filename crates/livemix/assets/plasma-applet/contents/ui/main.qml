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
    readonly property var lines: [value("Summary", ""), value("Graph", ""), value("Glitches", "")].filter(line => line !== "")
    readonly property var controls: rows(value("Controls", []), [["key", String], ["name", String], ["volume", Number], ["mute", Boolean]])
    readonly property var devices: rows(value("Devices", []), [["key", String], ["name", String], ["active", Boolean]])
    readonly property bool logs: value("Logs", false)

    // The binding hands values over as its own D-Bus types, which only
    // serialize faithfully: as JSON a property is the one-element list of its
    // variant, and a string or a double inside it is `{"value": x}`.
    function plain(value) {
        if (Array.isArray(value)) {
            return value.map(plain);
        }

        if (value !== null && typeof value === "object" && "value" in value) {
            return plain(value.value);
        }

        return value;
    }

    // A property of the Tray interface, or `fallback` before it has been read
    // or while it holds something other than what `fallback` is. Reading
    // `revision` makes a binding over this re-run when the map changes,
    // including for a property that did not exist yet when it first ran.
    function value(name, fallback) {
        root.revision;
        const raw = tray.properties ? tray.properties[name] : undefined;
        const json = raw === undefined || raw === null ? undefined : JSON.stringify(raw);

        if (json === undefined) {
            return fallback;
        }

        const variant = JSON.parse(json);
        const value = Array.isArray(variant) && variant.length === 1 ? plain(variant[0]) : undefined;
        return typeof value === typeof fallback && Array.isArray(value) === Array.isArray(fallback) ? value : fallback;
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
        }
    }

    // Moves the sliders already showing a strip rather than rebuilding them, so
    // a refresh landing during a drag does not replace the slider under it.
    function syncControls() {
        const same = root.controls.length === controlModel.count
            && root.controls.every((control, index) => controlModel.get(index).key === control.key);

        if (!same) {
            controlModel.clear();
            root.controls.forEach(control => controlModel.append(control));
            return;
        }

        root.controls.forEach((control, index) => controlModel.set(index, control));
    }

    function nudge(notches) {
        if (controlModel.count === 0 || notches === 0) {
            return;
        }

        const control = controlModel.get(0);
        const volume = Math.max(0, Math.min(1, control.volume + notches * root.scrollStep));

        if (volume !== control.volume) {
            call("SetVolume", "(sd)", [control.key, volume]);
        }
    }

    onBoundChanged: syncAttached()
    onControlsChanged: syncControls()
    Component.onCompleted: syncAttached()
    Component.onDestruction: {
        if (root.attached) {
            call("Detach", "", []);
        }
    }

    ListModel {
        id: controlModel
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

            Repeater {
                model: root.lines

                PlasmaComponents.Label {
                    required property string modelData

                    Layout.fillWidth: true
                    text: modelData
                    font.features: { "tnum": 1 }
                    opacity: 0.7
                    elide: Text.ElideRight
                }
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

                RowLayout {
                    id: strip

                    required property string key
                    required property string name
                    required property real volume
                    required property bool mute

                    Layout.fillWidth: true
                    spacing: Kirigami.Units.smallSpacing

                    PlasmaComponents.ToolButton {
                        icon.name: strip.mute ? "audio-volume-muted" : "audio-volume-high"
                        display: PlasmaComponents.AbstractButton.IconOnly
                        text: strip.mute ? "Unmute" : "Mute"
                        onClicked: root.call("SetMute", "(sb)", [strip.key, !strip.mute])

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
                            to: 1
                            stepSize: 0.01
                            value: strip.volume
                            opacity: strip.mute ? 0.5 : 1
                            onMoved: root.call("SetVolume", "(sd)", [strip.key, value])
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
                }
            }

            PlasmaExtras.ListSectionHeader {
                Layout.fillWidth: true
                visible: root.devices.length > 0
                text: "Used devices"
            }

            Repeater {
                model: root.devices

                PlasmaComponents.CheckBox {
                    required property var modelData

                    Layout.fillWidth: true
                    text: modelData.name
                    checked: modelData.active
                    onToggled: root.call("SetDeviceActive", "(sb)", [modelData.key, checked])
                }
            }

            Item {
                Layout.fillHeight: true
            }
        }
    }
}
