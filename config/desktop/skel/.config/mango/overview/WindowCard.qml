import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Widgets

// One window: snapshot, app icon and name, title, workspace badge. Emits activated(),
// hovered() and closeRequested(); the parent decides what they mean.
Rectangle {
    id: card
    required property var theme
    required property var client          // one entry of `mmsg get all-clients`
    required property real boxWidth       // preview area; the snapshot is fitted inside, never stretched
    required property real boxHeight
    required property string snapshotDir
    property string workspace: ""         // badge text; empty hides the badge (the grouped view has headers instead)
    property var cache: null              // id -> snapshot url, shared so a card recreated by a view switch skips grim
    property bool onActiveTag: false
    property bool selected: false

    signal activated()
    signal hovered()
    signal closeRequested()

    readonly property var entry: DesktopEntries.heuristicLookup(client.appid || "")
    readonly property string appName: entry && entry.name ? entry.name : (client.appid || "Window")
    readonly property string iconSource: entry && entry.icon ? Quickshell.iconPath(entry.icon, true) : ""
    readonly property bool focused: client.is_focused === true
    readonly property real winAspect: client.width > 0 && client.height > 0 ? client.width / client.height : 16 / 10

    implicitWidth: boxWidth + 2 * theme.s3
    implicitHeight: content.implicitHeight + 2 * theme.s3
    radius: theme.rCard
    color: mouse.containsMouse || selected ? theme.cardHover : theme.card
    border.width: focused ? 1.5 : 1
    border.color: focused ? Qt.alpha(theme.accent, 0.9) : theme.cardRim
    scale: mouse.pressed ? 0.97 : 1

    Behavior on color { ColorAnimation { duration: card.theme.durFast } }
    Behavior on scale { NumberAnimation { duration: card.theme.durFast; easing.type: card.theme.ease } }

    Accessible.role: Accessible.Button
    Accessible.name: appName + ": " + (client.title || "") + ", workspace " + workspace

    // snapshot through ext-image-copy-capture: works for windows on hidden tags too.
    // Taken once per card; positional args keep the toplevel id out of the shell string.
    property string snapshot: ""
    readonly property string snapshotPath: snapshotDir + "/" + client.id + ".jpg"
    // the client object can arrive after the card is created, so start once its toplevel id is known
    readonly property string toplevelId: /^[0-9a-f]+$/.test(client.foreign_toplevel_id || "") ? client.foreign_toplevel_id : ""
    onToplevelIdChanged: startCapture()
    Component.onCompleted: startCapture()
    function startCapture() {
        if (!toplevelId || capture.running || snapshot)
            return;
        if (cache && cache[client.id]) {
            snapshot = cache[client.id];
            return;
        }
        // set here, not as a binding: the binding may not have caught up when this handler runs.
        // About 760 px wide (2x the largest card); grim scales from logical pixels.
        capture.command = ["sh", "-c", 'mkdir -p "$(dirname "$1")" && grim -s "$2" -t jpeg -q 85 -T "$3" "$1"', "sh",
            snapshotPath, Math.min(1, 760 / Math.max(1, client.width)).toFixed(3), toplevelId];
        capture.running = true;
    }
    Process {
        id: capture
        onExited: code => {
            if (code === 0) {
                card.snapshot = "file://" + card.snapshotPath;
                if (card.cache)
                    card.cache[card.client.id] = card.snapshot;
            }
        }
    }

    // selection ring, drawn just outside the card
    Rectangle {
        anchors.fill: parent
        anchors.margins: -3
        radius: card.radius + 3
        color: "transparent"
        border.width: 2
        border.color: card.theme.accent
        opacity: card.selected ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: card.theme.durFast } }
    }

    ColumnLayout {
        id: content
        anchors.fill: parent
        anchors.margins: card.theme.s3
        spacing: card.theme.s2

        Item {
            Layout.preferredWidth: card.boxWidth
            Layout.preferredHeight: card.boxHeight

            ClippingRectangle {
                anchors.centerIn: parent
                width: Math.min(card.boxWidth, card.boxHeight * card.winAspect)
                height: width / card.winAspect
                radius: card.theme.rScreen
                color: card.theme.screen
                border.width: 1
                border.color: card.theme.cardRim
                scale: mouse.containsMouse ? 1.025 : 1
                Behavior on scale { NumberAnimation { duration: card.theme.durMed; easing.type: card.theme.ease } }

                // shown until the snapshot is in, or if it can't be taken
                IconImage {
                    anchors.centerIn: parent
                    implicitSize: Math.min(56, parent.height * 0.4)
                    source: card.iconSource
                    visible: shot.status !== Image.Ready && card.iconSource !== ""
                }
                Image {
                    id: shot
                    anchors.fill: parent
                    source: card.snapshot
                    fillMode: Image.PreserveAspectCrop
                    asynchronous: true
                    cache: false
                    smooth: true
                    mipmap: true
                    opacity: status === Image.Ready ? 1 : 0
                    Behavior on opacity { NumberAnimation { duration: card.theme.durMed; easing.type: card.theme.ease } }
                }
            }
        }

        RowLayout {
            spacing: card.theme.s2
            Layout.preferredWidth: card.boxWidth
            IconImage {
                implicitSize: 16
                source: card.iconSource
                visible: card.iconSource !== ""
            }
            Text {
                text: card.appName
                color: card.theme.text
                font.family: card.theme.font
                font.pixelSize: card.theme.fBody
                font.weight: Font.DemiBold
                elide: Text.ElideRight
                Layout.fillWidth: true
            }
            // workspace badge: green when it's a tag you are looking at right now
            Rectangle {
                visible: card.workspace !== ""
                implicitHeight: 18
                implicitWidth: Math.max(18, badge.implicitWidth + 10)
                radius: 9
                color: card.onActiveTag ? Qt.alpha(card.theme.accent, 0.22) : card.theme.card
                border.width: 1
                border.color: card.onActiveTag ? Qt.alpha(card.theme.accent, 0.55) : card.theme.cardRim
                Text {
                    id: badge
                    anchors.centerIn: parent
                    text: card.workspace
                    color: card.onActiveTag ? card.theme.accent : card.theme.textMuted
                    font.family: card.theme.font
                    font.pixelSize: card.theme.fSmall
                    font.weight: Font.DemiBold
                }
            }
        }

        Text {
            text: card.client.title || " "
            color: card.theme.textMuted
            font.family: card.theme.font
            font.pixelSize: card.theme.fSmall
            elide: Text.ElideRight
            Layout.preferredWidth: card.boxWidth
        }
    }

    // left click: go to the window; middle click: close it (like a browser tab).
    // Selection follows the pointer only when it moves, so a resting cursor doesn't steal it from the keyboard.
    MouseArea {
        id: mouse
        anchors.fill: parent
        hoverEnabled: true
        acceptedButtons: Qt.LeftButton | Qt.MiddleButton
        cursorShape: Qt.PointingHandCursor
        // the first event after entering may be the surface appearing under a resting cursor, so it only records
        property point last: Qt.point(-1, -1)
        onExited: last = Qt.point(-1, -1)
        onPositionChanged: e => {
            if (last.x >= 0 && (e.x !== last.x || e.y !== last.y))
                card.hovered();
            last = Qt.point(e.x, e.y);
        }
        onClicked: e => e.button === Qt.MiddleButton ? card.closeRequested() : card.activated()
    }

    // close button, shown while the card is hovered or selected
    Rectangle {
        anchors { top: parent.top; right: parent.right; topMargin: -7; rightMargin: -7 }
        width: 24; height: 24; radius: 12
        color: closeMouse.containsMouse ? card.theme.danger : Qt.rgba(0.10, 0.10, 0.13, 0.92)
        border.width: 1
        border.color: closeMouse.containsMouse ? Qt.alpha(card.theme.danger, 0.9) : card.theme.rim
        visible: opacity > 0
        opacity: mouse.containsMouse || closeMouse.containsMouse || card.selected ? 1 : 0
        scale: closeMouse.pressed ? 0.9 : 1
        Behavior on opacity { NumberAnimation { duration: card.theme.durFast } }
        Behavior on color { ColorAnimation { duration: card.theme.durFast } }
        Behavior on scale { NumberAnimation { duration: card.theme.durFast; easing.type: card.theme.ease } }

        Accessible.role: Accessible.Button
        Accessible.name: "Close " + card.appName

        // drawn × so it doesn't depend on a font having the glyph
        Repeater {
            model: [45, -45]
            Rectangle {
                required property int modelData
                anchors.centerIn: parent
                width: 10; height: 1.6; radius: 0.8
                rotation: modelData
                color: card.theme.text
            }
        }
        MouseArea {
            id: closeMouse
            anchors.fill: parent
            anchors.margins: -4   // a slightly larger hit area than the circle
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: card.closeRequested()
        }
    }
}
