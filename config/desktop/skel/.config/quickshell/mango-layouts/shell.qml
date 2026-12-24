import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Wayland
import "Layouts.js" as L

// Frosted-glass layout picker for MangoWC. One-shot: `qs -c mango-layouts` opens it on
// the focused monitor, it quits after a confirmed switch, Escape or a click outside.
ShellRoot {
    id: app

    Theme { id: th }
    MangoIpc {
        id: ipc
        onApplied: app.close()
    }

    readonly property var items: L.sorted(ipc.layouts).map(l => Object.assign({ name: l.name, symbol: l.symbol }, L.info(l.name, l.symbol)))
    readonly property int activeIndex: items.findIndex(i => i.name === ipc.activeName)
    property int selected: -1
    property bool closing: false

    onActiveIndexChanged: if (selected < 0 && activeIndex >= 0) selected = activeIndex

    function close() {
        if (closing)
            return;
        closing = true;
        quitTimer.start();
    }
    function activate(i) {
        if (i >= 0 && i < items.length && !ipc.pending && !closing) {
            selected = i;
            ipc.setLayout(items[i].name);
        }
    }

    Timer {
        id: quitTimer
        interval: th.durFast + 20
        onTriggered: Qt.quit()
    }

    PanelWindow {
        id: win
        readonly property bool ready: ipc.ready || ipc.error !== ""
        visible: ready
        screen: Quickshell.screens.find(s => s.name === ipc.monitor) || Quickshell.screens[0]
        color: "transparent"   // fully clear: mango's blur mask follows alpha, so only the panel is frosted
        anchors { top: true; bottom: true; left: true; right: true }
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.namespace: "mango-layouts"
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive

        readonly property real aspect: Math.min(2.4, Math.max(1.2, ipc.monitorAspect))
        readonly property int cardWidth: th.previewWidth + 2 * th.s3
        readonly property int columns: Math.max(1, Math.min(th.columnsMax, app.items.length,
            Math.floor((width - 4 * th.s5) / (cardWidth + th.s3))))

        // click outside the panel closes
        MouseArea {
            anchors.fill: parent
            onClicked: app.close()
        }

        // dark outer hairline instead of a drop shadow: mango blurs wherever alpha > 0,
        // so a soft shadow would turn into a frosted halo around the panel
        Rectangle {
            anchors.fill: panel
            anchors.margins: -1
            radius: panel.radius + 1
            color: "transparent"
            border.width: 1
            border.color: th.shadow
            opacity: panel.opacity
            scale: panel.scale
        }

        Rectangle {
            id: panel
            anchors.centerIn: parent
            implicitWidth: body.implicitWidth + 2 * th.s5
            implicitHeight: body.implicitHeight + 2 * th.s5
            radius: th.rPanel
            color: th.glassTint
            border.width: 1
            border.color: th.rim
            focus: true

            opacity: win.ready && !app.closing ? 1 : 0
            scale: win.ready && !app.closing ? 1 : 0.97
            Behavior on opacity { NumberAnimation { duration: app.closing ? th.durFast : th.durMed; easing.type: th.ease } }
            Behavior on scale { NumberAnimation { duration: app.closing ? th.durFast : th.durMed; easing.type: th.ease } }

            // frosted sheen: brighter at the top, as if lit from above
            Rectangle {
                anchors.fill: parent
                radius: parent.radius
                gradient: Gradient {
                    GradientStop { position: 0; color: th.sheenTop }
                    GradientStop { position: 0.45; color: th.sheenBottom }
                    GradientStop { position: 1; color: "transparent" }
                }
            }
            // specular edge along the top rim
            Rectangle {
                anchors { top: parent.top; left: parent.left; right: parent.right; topMargin: 1; leftMargin: th.rPanel; rightMargin: th.rPanel }
                height: 1
                gradient: Gradient {
                    orientation: Gradient.Horizontal
                    GradientStop { position: 0; color: "transparent" }
                    GradientStop { position: 0.5; color: th.rimHighlight }
                    GradientStop { position: 1; color: "transparent" }
                }
            }

            MouseArea { anchors.fill: parent }   // swallow clicks so they don't reach the close area

            Keys.onPressed: e => {
                const n = app.items.length, c = win.columns, s = Math.max(0, app.selected);
                if (e.key === Qt.Key_Escape) app.close();
                else if (e.key === Qt.Key_Return || e.key === Qt.Key_Enter || e.key === Qt.Key_Space) app.activate(s);
                else if (!n) return;
                else if (e.key === Qt.Key_Right || e.key === Qt.Key_L) app.selected = (s + 1) % n;
                else if (e.key === Qt.Key_Left || e.key === Qt.Key_H) app.selected = (s - 1 + n) % n;
                else if (e.key === Qt.Key_Down || e.key === Qt.Key_J) app.selected = s + c < n ? s + c : s % c;
                else if (e.key === Qt.Key_Up || e.key === Qt.Key_K) app.selected = s - c >= 0 ? s - c : Math.min(n - 1, s % c + c * Math.floor((n - 1 - s % c) / c));
                else return;
                e.accepted = true;
            }

            ColumnLayout {
                id: body
                anchors.centerIn: parent
                spacing: th.s4

                // header: title, monitor/tag, current layout
                RowLayout {
                    spacing: th.s3
                    Layout.fillWidth: true
                    Rectangle {
                        implicitWidth: 34; implicitHeight: 34
                        radius: 10
                        color: Qt.alpha(th.accent, 0.22)
                        border.width: 1
                        border.color: Qt.alpha(th.accent, 0.5)
                        LayoutPreview {
                            anchors.centerIn: parent
                            width: 22; height: 16
                            pad: 0; gap: 2; lit: true
                            theme: th
                            rects: [[0, 0, .55, 1], [.55, 0, .45, .5], [.55, .5, .45, .5]]
                            ghosts: []
                            color: "transparent"; border.width: 0
                        }
                    }
                    ColumnLayout {
                        spacing: 0
                        Text {
                            text: "Layouts"
                            color: th.text
                            font.family: th.font
                            font.pixelSize: th.fTitle
                            font.weight: Font.Bold
                        }
                        Text {
                            text: ipc.monitor ? ipc.monitor + "  ·  Tag " + ipc.activeTag : "Not connected"
                            color: th.textMuted
                            font.family: th.font
                            font.pixelSize: th.fSmall
                        }
                    }
                    Item { Layout.fillWidth: true }
                    Rectangle {
                        visible: app.activeIndex >= 0
                        implicitHeight: 28
                        implicitWidth: pill.implicitWidth + 2 * th.s3
                        radius: 14
                        color: th.card
                        border.width: 1
                        border.color: th.cardRim
                        RowLayout {
                            id: pill
                            anchors.centerIn: parent
                            spacing: th.s2
                            Rectangle { implicitWidth: 7; implicitHeight: 7; radius: 3.5; color: th.accent }
                            Text {
                                text: app.activeIndex >= 0 ? app.items[app.activeIndex].title : ""
                                color: th.text
                                font.family: th.font
                                font.pixelSize: th.fSmall
                                font.weight: Font.DemiBold
                            }
                        }
                    }
                }

                GridLayout {
                    columns: win.columns
                    rowSpacing: th.s3
                    columnSpacing: th.s3
                    Repeater {
                        model: app.items
                        LayoutCard {
                            required property var modelData
                            required property int index
                            theme: th
                            title: modelData.title
                            symbol: modelData.symbol
                            description: modelData.description
                            rects: modelData.rects
                            ghosts: modelData.ghosts
                            aspect: win.aspect
                            active: index === app.activeIndex
                            selected: index === app.selected
                            busy: ipc.pending !== "" && ipc.pending !== modelData.name
                            onActivated: app.activate(index)
                        }
                    }
                }

                // footer: key hints, status
                RowLayout {
                    spacing: th.s4
                    Layout.fillWidth: true
                    Repeater {
                        model: [["←↑↓→", "Navigate"], ["Enter", "Apply"], ["Esc", "Close"]]
                        RowLayout {
                            required property var modelData
                            spacing: th.s2
                            Rectangle {
                                implicitHeight: 20
                                implicitWidth: cap.implicitWidth + 12
                                radius: 6
                                color: th.card
                                border.width: 1
                                border.color: th.cardRim
                                Text {
                                    id: cap
                                    anchors.centerIn: parent
                                    text: modelData[0]
                                    color: th.textMuted
                                    font.family: th.font
                                    font.pixelSize: th.fSmall
                                    font.weight: Font.Medium
                                }
                            }
                            Text {
                                text: modelData[1]
                                color: th.textFaint
                                font.family: th.font
                                font.pixelSize: th.fSmall
                            }
                        }
                    }
                    Item { Layout.fillWidth: true }
                    Text {
                        text: ipc.error || (ipc.pending ? "Applying…" : "")
                        color: ipc.error ? th.danger : th.textMuted
                        font.family: th.font
                        font.pixelSize: th.fSmall
                        elide: Text.ElideLeft
                        Layout.maximumWidth: 420
                    }
                }
            }
        }
    }
}
