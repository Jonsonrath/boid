import QtQuick
import Quickshell
import Quickshell.Io

// Design tokens. Everything visual reads from here.
QtObject {
    id: t

    // MANGO_LAYOUTS_SOLID=1 when blur is off or too costly; the glass stays readable either way.
    readonly property bool solid: Quickshell.env("MANGO_LAYOUTS_SOLID") === "1"
    readonly property bool reducedMotion: Quickshell.env("MANGO_LAYOUTS_REDUCED_MOTION") === "1"

    // accent follows the wallpaper through mango's matugen colors.conf (focus_color=0xRRGGBBAA)
    property color accent: "#0a84ff"
    property FileView colorsFile: FileView {
        path: Quickshell.env("HOME") + "/.config/mango/colors.conf"
        onLoaded: {
            const m = /^focus_color=0x([0-9a-fA-F]{6})/m.exec(text());
            if (m)
                t.accent = "#" + m[1];
        }
    }

    // surfaces: a dark tint under a soft white sheen, like frosted acrylic
    readonly property color glassTint: Qt.rgba(0.07, 0.07, 0.10, solid ? 0.94 : 0.50)
    readonly property color sheenTop: Qt.rgba(1, 1, 1, 0.10)
    readonly property color sheenBottom: Qt.rgba(1, 1, 1, 0.02)
    readonly property color rim: Qt.rgba(1, 1, 1, 0.14)
    readonly property color rimHighlight: Qt.rgba(1, 1, 1, 0.32)
    readonly property color card: Qt.rgba(1, 1, 1, 0.06)
    readonly property color cardHover: Qt.rgba(1, 1, 1, 0.11)
    readonly property color cardRim: Qt.rgba(1, 1, 1, 0.08)
    readonly property color screen: Qt.rgba(0, 0, 0, 0.28)
    readonly property color window: Qt.rgba(1, 1, 1, 0.16)
    readonly property color windowRim: Qt.rgba(1, 1, 1, 0.22)
    readonly property color focusRing: Qt.rgba(1, 1, 1, 0.85)
    readonly property color shadow: Qt.rgba(0, 0, 0, 0.45)

    readonly property color text: "#f5f5f7"
    readonly property color textMuted: Qt.rgba(0.96, 0.96, 0.97, 0.62)
    readonly property color textFaint: Qt.rgba(0.96, 0.96, 0.97, 0.42)
    readonly property color danger: "#ff6b6b"

    readonly property string font: "Inter"
    readonly property int fTitle: 17
    readonly property int fBody: 13
    readonly property int fSmall: 11

    readonly property int s1: 4
    readonly property int s2: 8
    readonly property int s3: 12
    readonly property int s4: 16
    readonly property int s5: 24

    readonly property int rPanel: 24
    readonly property int rCard: 16
    readonly property int rScreen: 8
    readonly property int rWindow: 3

    readonly property int previewWidth: 144
    readonly property int columnsMax: 7

    readonly property int durFast: reducedMotion ? 0 : 120
    readonly property int durMed: reducedMotion ? 0 : 200
    readonly property int ease: Easing.OutCubic
}
