import QtQuick

// Miniature screen showing how a layout arranges windows.
Rectangle {
    id: root
    required property var theme
    required property var rects
    required property var ghosts
    property bool lit: false   // hovered/selected/active: master window takes the accent

    property int gap: 3
    property int pad: 5

    radius: theme.rScreen
    color: theme.screen
    border.width: 1
    border.color: theme.cardRim
    clip: true

    component Win: Rectangle {
        required property var r
        x: root.pad + r[0] * (root.width - 2 * root.pad) + root.gap / 2
        y: root.pad + r[1] * (root.height - 2 * root.pad) + root.gap / 2
        width: Math.max(0, r[2] * (root.width - 2 * root.pad) - root.gap)
        height: Math.max(0, r[3] * (root.height - 2 * root.pad) - root.gap)
        radius: root.theme.rWindow
        border.width: 1
        border.color: root.theme.windowRim
        color: root.theme.window
    }

    Repeater {
        model: root.ghosts
        Win {
            required property var modelData
            r: modelData
            opacity: 0.45
        }
    }
    Repeater {
        model: root.rects
        Win {
            required property var modelData
            required property int index
            r: modelData
            color: index === 0 && root.lit ? Qt.alpha(root.theme.accent, 0.62) : root.theme.window
            border.color: index === 0 && root.lit ? Qt.lighter(root.theme.accent, 1.3) : root.theme.windowRim
            Behavior on color { ColorAnimation { duration: root.theme.durMed } }

            // title-bar hairline, so the boxes read as windows
            Rectangle {
                x: 3; y: 3
                width: Math.max(0, Math.min(parent.width - 6, 18))
                height: 2
                radius: 1
                color: Qt.rgba(1, 1, 1, 0.35)
                visible: parent.height > 12 && parent.width > 10
            }
        }
    }
}
