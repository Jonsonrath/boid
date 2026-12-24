import QtQuick
import QtQuick.Layouts

// One layout: miniature, name, symbol, short description. Emits activated();
// the parent decides what that means.
Rectangle {
    id: card
    required property var theme
    required property string title
    required property string symbol
    required property string description
    required property var rects
    required property var ghosts
    required property real aspect
    property bool active: false
    property bool selected: false
    property bool busy: false

    signal activated()

    readonly property bool lit: active || selected || mouse.containsMouse

    implicitWidth: content.implicitWidth + 2 * theme.s3
    implicitHeight: content.implicitHeight + 2 * theme.s3
    radius: theme.rCard
    color: mouse.containsMouse || selected ? theme.cardHover : theme.card
    border.width: active ? 1.5 : 1
    border.color: active ? Qt.alpha(theme.accent, 0.9) : theme.cardRim
    scale: mouse.pressed ? 0.97 : 1
    opacity: busy ? 0.6 : 1

    Behavior on color { ColorAnimation { duration: card.theme.durFast } }
    Behavior on scale { NumberAnimation { duration: card.theme.durFast; easing.type: card.theme.ease } }

    Accessible.role: Accessible.Button
    Accessible.name: title + (active ? ", active" : "")
    Accessible.description: description

    // keyboard focus ring, drawn just outside the card
    Rectangle {
        anchors.fill: parent
        anchors.margins: -3
        radius: card.radius + 3
        color: "transparent"
        border.width: 1.5
        border.color: card.theme.focusRing
        opacity: card.selected ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: card.theme.durFast } }
    }

    ColumnLayout {
        id: content
        anchors.fill: parent
        anchors.margins: card.theme.s3
        spacing: card.theme.s2

        LayoutPreview {
            theme: card.theme
            rects: card.rects
            ghosts: card.ghosts
            lit: card.lit
            Layout.preferredWidth: card.theme.previewWidth
            Layout.preferredHeight: Math.round(card.theme.previewWidth / card.aspect)
        }

        RowLayout {
            spacing: card.theme.s1
            Layout.preferredWidth: card.theme.previewWidth
            Text {
                text: card.title
                color: card.theme.text
                font.family: card.theme.font
                font.pixelSize: card.theme.fBody
                font.weight: Font.DemiBold
                elide: Text.ElideRight
                Layout.fillWidth: true
            }
            Text {
                visible: card.active
                text: "Active"
                color: card.theme.accent
                font.family: card.theme.font
                font.pixelSize: card.theme.fSmall
                font.weight: Font.DemiBold
            }
            Text {
                visible: !card.active
                text: card.symbol
                color: card.theme.textFaint
                font.family: card.theme.font
                font.pixelSize: card.theme.fSmall
                font.weight: Font.Medium
            }
        }

        Text {
            text: card.description
            color: card.theme.textMuted
            font.family: card.theme.font
            font.pixelSize: card.theme.fSmall
            wrapMode: Text.WordWrap
            maximumLineCount: 2
            elide: Text.ElideRight
            // reserve two lines so every card in a row has the same height
            Layout.preferredHeight: Math.ceil(fontMetrics.lineSpacing * 2) + 1
            Layout.preferredWidth: card.theme.previewWidth
            FontMetrics { id: fontMetrics; font.family: card.theme.font; font.pixelSize: card.theme.fSmall }
        }
    }

    MouseArea {
        id: mouse
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: card.activated()
    }
}
