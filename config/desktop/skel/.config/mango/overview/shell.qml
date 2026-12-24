import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

// Window overview for MangoWC (Super+Tab). One-shot like the layout picker: it opens on
// the focused monitor, lists every window on every tag and monitor, and quits after
// focusing one, on Escape, or on a click outside.
ShellRoot {
    id: app

    Theme { id: th }
    MangoClients {
        id: ipc
        onFocused: app.close()
    }

    // ids only: ScriptModel keeps a card (and its snapshot) alive while mango re-sends the list
    readonly property var ids: ipc.clients.map(c => c.id)
    readonly property var byId: ipc.clients.reduce((o, c) => (o[c.id] = c, o), ({}))
    property int selectedId: -1
    readonly property int selected: ids.indexOf(selectedId)
    readonly property bool multiMonitor: ipc.monitors.length > 1
    readonly property string snapshotDir: (Quickshell.env("XDG_RUNTIME_DIR") || "/tmp") + "/mango-overview"
    property bool closing: false
    property var snapshotCache: ({})   // id -> url, so cards rebuilt by a view switch don't re-run grim

    // G or the header switch: one flat grid, or one box per workspace. Remembered between runs.
    property bool grouped: false
    function setGrouped(on) {
        grouped = on;
        modeFile.setText(on ? "grouped\n" : "all\n");
    }
    FileView {
        id: modeFile
        path: Quickshell.statePath("view")
        printErrors: false   // missing on first run: stay on the flat view
        onLoaded: app.grouped = text().trim() === "grouped"
    }

    // workspaces in reading order; ipc.clients is sorted so each one's windows are contiguous
    readonly property var groups: {
        const out = [];
        for (const c of ipc.clients) {
            const key = c.monitor + ":" + (c.tags || []).join("+");
            if (!out.length || out[out.length - 1].key !== key)
                out.push({ key: key, monitor: c.monitor, tags: c.tags || [], ids: [] });
            out[out.length - 1].ids.push(c.id);
        }
        return out;
    }

    // start on the focused window
    onIdsChanged: if (selected < 0 && ids.length) selectedId = (ipc.clients.find(c => c.is_focused) || ipc.clients[0]).id

    function close() {
        if (closing)
            return;
        closing = true;
        Quickshell.execDetached(["rm", "-rf", snapshotDir]);
        quitTimer.start();
    }
    function activate(i) {
        if (i >= 0 && i < ids.length && !closing) {
            selectedId = ids[i];
            ipc.focus(ids[i]);
        }
    }
    // close a window and keep the selection where it was (on the next card)
    function closeWindow(i) {
        if (i < 0 || i >= ids.length || closing)
            return;
        selectedId = ids[i + 1] !== undefined ? ids[i + 1] : (i > 0 ? ids[i - 1] : -1);
        ipc.close(ids[i]);
    }
    function workspaceLabel(c) {
        const tags = (c.tags || []).join("+");
        return multiMonitor ? c.monitor + " · " + tags : tags;
    }
    function isActiveTag(monitor, tags) {
        return (tags || []).some(t => ipc.activeTags(monitor).includes(t));
    }

    Timer {
        id: quitTimer
        interval: th.durFast + 20
        onTriggered: Qt.quit()
    }

    readonly property var targetScreen: Quickshell.screens.find(s => ipc.focusedMonitor && s.name === ipc.focusedMonitor.name) || Quickshell.screens[0]
    readonly property bool ready: ipc.ready || ipc.error !== ""

    // dimmer behind the panel. Its own layer so it can stay unblurred (layer_rule in rules.conf):
    // the wallpaper and windows stay sharp, just a little darker.
    PanelWindow {
        visible: app.ready
        screen: app.targetScreen
        anchors { top: true; bottom: true; left: true; right: true }
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.namespace: "mango-overview-dim"
        mask: Region {}   // empty input region: pointer events always go to the panel layer, whichever mango stacks on top
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
        color: "transparent"
        Rectangle {
            anchors.fill: parent
            color: th.shadow
            opacity: app.ready && !app.closing ? 0.6 : 0
            Behavior on opacity { NumberAnimation { duration: app.closing ? th.durFast : th.durMed; easing.type: th.ease } }
        }
    }

    PanelWindow {
        id: win
        visible: app.ready
        screen: app.targetScreen
        color: "transparent"   // fully clear: mango's blur mask follows alpha, so only the panel is frosted
        anchors { top: true; bottom: true; left: true; right: true }
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.namespace: "mango-overview"
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive

        // Grid: pick the column count that gives the biggest previews in ~85% of the screen.
        // Preview boxes share the monitor's aspect; each snapshot is fitted inside its box.
        readonly property real aspect: {
            const m = ipc.focusedMonitor;
            return m && m.width > 0 && m.height > 0 ? Math.min(2.4, Math.max(1.2, m.width / m.height)) : 16 / 10;
        }
        readonly property int labelHeight: 44     // name row + title row + spacing
        readonly property var grid: {
            const n = Math.max(1, app.ids.length), g = th.s3, pad = 2 * th.s3;
            const W = width * 0.86 - 2 * th.s5, H = height * 0.80 - 2 * th.s5 - 110;   // 110: header + footer
            let best = { columns: 1, box: 0 };
            for (let c = 1; c <= n; c++) {
                const r = Math.ceil(n / c);
                const byW = (W - (c - 1) * g) / c - pad;
                const byH = ((H - (r - 1) * g) / r - pad - labelHeight) * aspect;
                const box = Math.min(byW, byH);
                if (box > best.box)
                    best = { columns: c, box: box };
            }
            best.box = Math.floor(Math.max(120, Math.min(380, best.box)));
            return best;
        }

        // Grouped: workspace boxes flow left to right and wrap. Try card sizes from large to small
        // and keep the first whose packed layout fits; each box gets as many columns as fit the row.
        readonly property int groupPad: th.s3
        readonly property int groupHeader: 28
        readonly property var packed: {
            const W = width * 0.86 - 2 * th.s5, H = height * 0.80 - 2 * th.s5 - 110;
            const g = th.s3, gp = groupPad;
            const pack = box => {
                const cw = box + 2 * th.s3, ch = Math.round(box / aspect) + 2 * th.s3 + labelHeight;
                const cols = app.groups.map(gr => Math.min(gr.ids.length, Math.max(1, Math.floor((W - 2 * gp + g) / (cw + g)))));
                let rowW = 0, rowH = 0, width = 0, height = 0;
                app.groups.forEach((gr, i) => {
                    const r = Math.ceil(gr.ids.length / cols[i]);
                    const gw = cols[i] * cw + (cols[i] - 1) * g + 2 * gp;
                    const gh = groupHeader + r * ch + (r - 1) * g + 2 * gp;
                    if (rowW > 0 && rowW + g + gw > W) {
                        height += rowH + g;
                        rowW = 0;
                        rowH = 0;
                    }
                    rowW += (rowW > 0 ? g : 0) + gw;
                    rowH = Math.max(rowH, gh);
                    width = Math.max(width, rowW);
                });
                return { box: box, cols: cols, width: width, height: height + rowH };
            };
            for (let box = 380; box > 120; box -= 4) {
                const p = pack(box);
                if (p.height <= H && p.width <= W)
                    return p;
            }
            return pack(120);
        }

        MouseArea {
            anchors.fill: parent
            onClicked: app.close()
        }

        // dark outer hairline instead of a drop shadow (a shadow would be frosted too)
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
            implicitWidth: Math.max(body.implicitWidth, 420) + 2 * th.s5
            implicitHeight: body.implicitHeight + 2 * th.s5
            radius: th.rPanel
            color: th.glassTint
            border.width: 1
            border.color: th.rim
            focus: true

            opacity: app.ready && !app.closing ? 1 : 0
            scale: app.ready && !app.closing ? 1 : 0.97
            Behavior on opacity { NumberAnimation { duration: app.closing ? th.durFast : th.durMed; easing.type: th.ease } }
            Behavior on scale { NumberAnimation { duration: app.closing ? th.durFast : th.durMed; easing.type: th.ease } }
            Behavior on implicitWidth { NumberAnimation { duration: th.durMed; easing.type: th.ease } }
            Behavior on implicitHeight { NumberAnimation { duration: th.durMed; easing.type: th.ease } }

            // frosted sheen and specular top rim, same as the layout picker
            Rectangle {
                anchors.fill: parent
                radius: parent.radius
                gradient: Gradient {
                    GradientStop { position: 0; color: th.sheenTop }
                    GradientStop { position: 0.45; color: th.sheenBottom }
                    GradientStop { position: 1; color: "transparent" }
                }
            }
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

            // swallows clicks so they don't reach the close area; the wheel steps through the windows
            MouseArea {
                anchors.fill: parent
                onWheel: e => {
                    const n = app.ids.length;
                    if (n && e.angleDelta.y !== 0)
                        app.selectedId = app.ids[(Math.max(0, app.selected) + (e.angleDelta.y < 0 ? 1 : n - 1)) % n];
                }
            }

            // grouped view: up/down move through a box's rows, then on to the box above or below
            function groupStep(down) {
                const gs = app.groups, cols = win.packed.cols;
                let gi = gs.findIndex(gr => gr.ids.includes(app.selectedId));
                if (gi < 0)
                    return;
                let p = gs[gi].ids.indexOf(app.selectedId), c = cols[gi], col = p % c;
                if (down ? p + c < gs[gi].ids.length : p - c >= 0) {
                    app.selectedId = gs[gi].ids[p + (down ? c : -c)];
                    return;
                }
                gi = (gi + (down ? 1 : gs.length - 1)) % gs.length;
                const k = gs[gi].ids.length;
                c = cols[gi];
                // same column, first row going down, last row going up
                p = down ? Math.min(col, k - 1) : Math.min(k - 1, Math.floor((k - 1) / c) * c + col);
                app.selectedId = gs[gi].ids[p];
            }

            Keys.onPressed: e => {
                const n = app.ids.length, c = win.grid.columns, s = Math.max(0, app.selected);
                const go = i => app.selectedId = app.ids[i];
                if (e.key === Qt.Key_Escape) app.close();
                else if (e.key === Qt.Key_G) app.setGrouped(!app.grouped);
                else if (!n) return;
                else if (app.grouped && (e.key === Qt.Key_Down || e.key === Qt.Key_J)) groupStep(true);
                else if (app.grouped && (e.key === Qt.Key_Up || e.key === Qt.Key_K)) groupStep(false);
                else if (e.key === Qt.Key_Return || e.key === Qt.Key_Enter || e.key === Qt.Key_Space) app.activate(s);
                else if (e.key === Qt.Key_Delete || e.key === Qt.Key_X) app.closeWindow(s);
                else if (e.key === Qt.Key_Right || e.key === Qt.Key_L) go((s + 1) % n);
                else if (e.key === Qt.Key_Left || e.key === Qt.Key_H) go((s - 1 + n) % n);
                else if (e.key === Qt.Key_Down || e.key === Qt.Key_J) go(s + c < n ? s + c : s % c);
                else if (e.key === Qt.Key_Up || e.key === Qt.Key_K) go(s - c >= 0 ? s - c : Math.min(n - 1, s % c + c * Math.floor((n - 1 - s % c) / c)));
                else return;
                e.accepted = true;
            }

            ColumnLayout {
                id: body
                anchors.centerIn: parent
                spacing: th.s4

                // header: title, counts, current workspace
                RowLayout {
                    spacing: th.s3
                    Layout.fillWidth: true
                    Rectangle {
                        implicitWidth: 34; implicitHeight: 34
                        radius: 10
                        color: Qt.alpha(th.accent, 0.22)
                        border.width: 1
                        border.color: Qt.alpha(th.accent, 0.5)
                        Grid {
                            anchors.centerIn: parent
                            columns: 2; spacing: 2
                            Repeater {
                                model: 4
                                Rectangle { width: 9; height: 6; radius: 1.5; color: index === 0 ? th.accent : Qt.alpha(th.text, 0.75) }
                            }
                        }
                    }
                    ColumnLayout {
                        spacing: 0
                        Text {
                            text: "Windows"
                            color: th.text
                            font.family: th.font
                            font.pixelSize: th.fTitle
                            font.weight: Font.Bold
                        }
                        Text {
                            readonly property int workspaces: new Set(ipc.clients.map(c => c.monitor + ":" + (c.tags || []).join("+"))).size
                            text: !ipc.ready ? "Not connected"
                                : app.ids.length + (app.ids.length === 1 ? " window" : " windows") + "  ·  "
                                  + workspaces + (workspaces === 1 ? " workspace" : " workspaces")
                            color: th.textMuted
                            font.family: th.font
                            font.pixelSize: th.fSmall
                        }
                    }
                    Item { Layout.fillWidth: true }
                    // view switch: All | Workspaces (same as G)
                    Rectangle {
                        implicitHeight: 28
                        implicitWidth: seg.implicitWidth + 6
                        radius: 14
                        color: th.card
                        border.width: 1
                        border.color: th.cardRim
                        RowLayout {
                            id: seg
                            anchors.centerIn: parent
                            spacing: 2
                            Repeater {
                                model: [["All", false], ["Workspaces", true]]
                                Rectangle {
                                    required property var modelData
                                    readonly property bool on: app.grouped === modelData[1]
                                    implicitHeight: 22
                                    implicitWidth: segText.implicitWidth + 2 * th.s3
                                    radius: 11
                                    color: on ? Qt.alpha(th.accent, 0.22) : segMouse.containsMouse ? th.cardHover : "transparent"
                                    border.width: on ? 1 : 0
                                    border.color: Qt.alpha(th.accent, 0.5)
                                    Behavior on color { ColorAnimation { duration: th.durFast } }
                                    Accessible.role: Accessible.Button
                                    Accessible.name: modelData[0] + (on ? ", selected" : "")
                                    Text {
                                        id: segText
                                        anchors.centerIn: parent
                                        text: modelData[0]
                                        color: parent.on ? th.text : th.textMuted
                                        font.family: th.font
                                        font.pixelSize: th.fSmall
                                        font.weight: Font.DemiBold
                                    }
                                    MouseArea {
                                        id: segMouse
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: app.setGrouped(modelData[1])
                                    }
                                }
                            }
                        }
                    }
                    Rectangle {
                        visible: ipc.focusedMonitor !== null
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
                                text: ipc.focusedMonitor ? (app.multiMonitor ? ipc.focusedMonitor.name + "  ·  " : "")
                                    + "Workspace " + (ipc.focusedMonitor.active_tags || []).join("+") : ""
                                color: th.text
                                font.family: th.font
                                font.pixelSize: th.fSmall
                                font.weight: Font.DemiBold
                            }
                        }
                    }
                }

                // one card per window id; both views build their cards from this
                Component {
                    id: cardDelegate
                    WindowCard {
                        required property int modelData
                        readonly property int globalIndex: app.ids.indexOf(modelData)
                        readonly property real box: app.grouped ? win.packed.box : win.grid.box
                        theme: th
                        client: app.byId[modelData] || ({ id: modelData })
                        boxWidth: box
                        boxHeight: Math.round(box / win.aspect)
                        snapshotDir: app.snapshotDir
                        cache: app.snapshotCache
                        workspace: app.grouped ? "" : app.workspaceLabel(client)
                        onActiveTag: app.isActiveTag(client.monitor, client.tags)
                        selected: modelData === app.selectedId
                        onActivated: app.activate(globalIndex)
                        onHovered: app.selectedId = modelData
                        onCloseRequested: app.closeWindow(globalIndex)
                    }
                }

                Loader {
                    id: viewLoader
                    visible: app.ids.length > 0
                    Layout.alignment: Qt.AlignHCenter
                    sourceComponent: app.grouped ? groupedView : flatView
                    // fade the new view in after a switch
                    onLoaded: { item.opacity = 0; fadeIn.restart(); }
                    NumberAnimation { id: fadeIn; target: viewLoader.item; property: "opacity"; to: 1; duration: th.durMed; easing.type: th.ease }
                }

                Component {
                    id: flatView
                    GridLayout {
                        columns: win.grid.columns
                        rowSpacing: th.s3
                        columnSpacing: th.s3
                        Repeater {
                            model: ScriptModel { values: app.ids }
                            delegate: cardDelegate
                        }
                    }
                }

                Component {
                    id: groupedView
                    Flow {
                        width: win.packed.width
                        spacing: th.s3
                        Repeater {
                            model: ScriptModel { values: app.groups.map(g => g.key) }
                            // one workspace: header and its windows, in a slightly lighter box
                            Rectangle {
                                id: group
                                required property string modelData
                                required property int index
                                readonly property var info: app.groups.find(g => g.key === modelData) || { monitor: "", tags: [], ids: [] }
                                readonly property bool active: app.isActiveTag(info.monitor, info.tags)
                                implicitWidth: groupBody.implicitWidth + 2 * win.groupPad
                                implicitHeight: groupBody.implicitHeight + 2 * win.groupPad
                                width: implicitWidth
                                height: implicitHeight
                                radius: th.rCard + win.groupPad / 2
                                color: Qt.rgba(1, 1, 1, 0.03)
                                border.width: 1
                                border.color: active ? Qt.alpha(th.accent, 0.4) : th.cardRim

                                ColumnLayout {
                                    id: groupBody
                                    anchors.centerIn: parent
                                    spacing: 0
                                    RowLayout {
                                        spacing: th.s2
                                        Layout.preferredHeight: win.groupHeader
                                        Layout.alignment: Qt.AlignTop
                                        Rectangle {
                                            implicitWidth: 7; implicitHeight: 7; radius: 3.5
                                            color: group.active ? th.accent : th.textFaint
                                        }
                                        Text {
                                            text: (app.multiMonitor ? group.info.monitor + "  ·  " : "") + "Workspace " + group.info.tags.join("+")
                                            color: group.active ? th.text : th.textMuted
                                            font.family: th.font
                                            font.pixelSize: th.fBody
                                            font.weight: Font.DemiBold
                                        }
                                        Text {
                                            text: group.info.ids.length
                                            color: th.textFaint
                                            font.family: th.font
                                            font.pixelSize: th.fSmall
                                        }
                                        Item { Layout.fillWidth: true }
                                    }
                                    GridLayout {
                                        columns: win.packed.cols[group.index] || 1
                                        rowSpacing: th.s3
                                        columnSpacing: th.s3
                                        Repeater {
                                            model: ScriptModel { values: group.info.ids }
                                            delegate: cardDelegate
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                Text {
                    visible: ipc.ready && app.ids.length === 0
                    text: "No open windows"
                    color: th.textMuted
                    font.family: th.font
                    font.pixelSize: th.fBody
                    Layout.alignment: Qt.AlignHCenter
                    Layout.topMargin: th.s5
                    Layout.bottomMargin: th.s5
                }

                // footer: key hints, status
                RowLayout {
                    spacing: th.s4
                    Layout.fillWidth: true
                    Repeater {
                        model: [["←↑↓→", "Navigate"], ["Enter", "Focus"], ["G", app.grouped ? "Ungroup" : "Group"], ["Del", "Close window"], ["Esc", "Close"]]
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
                        text: ipc.error
                        color: th.danger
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
