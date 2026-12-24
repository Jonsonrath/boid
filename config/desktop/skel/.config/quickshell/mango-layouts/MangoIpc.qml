import QtQuick
import Quickshell.Io

// MangoWC adapter. Owns every mmsg process; the UI only reads these properties and
// calls setLayout(). Nothing here knows about QML visuals, so a standalone Qt
// frontend could reuse it unchanged.
//
//   mmsg get layouts               -> layouts the running compositor supports
//   mmsg watch all-monitors        -> one JSON line per change (event stream, no polling)
//   mmsg dispatch setlayout,<name> -> applies to the focused monitor's current tag
//
// setlayout answers {"success":true} even for unknown names, so success is only
// declared once the watch stream shows the new layout symbol.
QtObject {
    id: ipc

    property var layouts: []           // [{ name, symbol }] in compositor order
    property string monitor: ""        // focused monitor name
    property real monitorAspect: 16 / 9
    property int activeTag: 0
    property string activeSymbol: ""
    readonly property string activeName: nameFor(activeSymbol)
    readonly property bool ready: layouts.length > 0 && monitor !== ""
    property string error: ""
    property string pending: ""        // layout name awaiting confirmation

    signal applied(string name)

    function nameFor(symbol) {
        for (const l of layouts)
            if (l.symbol === symbol)
                return l.name;
        return "";
    }

    function setLayout(name) {
        if (!layouts.some(l => l.name === name) || !/^[a-z_]+$/.test(name)) {
            error = "Unknown layout: " + name;
            return;
        }
        if (name === activeName) {     // nothing will change, so the stream stays quiet
            applied(name);
            return;
        }
        if (dispatchProc.running)
            return;
        error = "";
        pending = name;
        dispatchProc.command = ["mmsg", "dispatch", "setlayout," + name];
        dispatchProc.running = true;
        confirmTimer.restart();
    }

    function fail(msg) {
        error = msg;
        pending = "";
        confirmTimer.stop();
    }

    function parse(text, what) {
        try {
            return JSON.parse(text);
        } catch (e) {
            fail("Mango returned unreadable " + what);
            return null;
        }
    }

    property Process layoutsProc: Process {
        command: ["mmsg", "get", "layouts"]
        running: true
        stdout: StdioCollector {
            onStreamFinished: {
                const j = ipc.parse(text, "layout list");
                if (j && Array.isArray(j.layouts) && j.layouts.length)
                    ipc.layouts = j.layouts.filter(l => typeof l.name === "string" && typeof l.symbol === "string");
                else if (j)
                    ipc.fail("Mango reported no layouts");
            }
        }
        onExited: code => {
            if (code !== 0)
                ipc.fail("mmsg get layouts failed (exit " + code + "). Is Mango running?");
        }
    }

    property Process watchProc: Process {
        command: ["mmsg", "watch", "all-monitors"]
        running: true
        stdout: SplitParser {
            onRead: line => {
                if (!line.trim())
                    return;
                const j = ipc.parse(line, "monitor state");
                const mons = j && Array.isArray(j.monitors) ? j.monitors : [];
                const m = mons.find(m => m.active) || mons[0];
                if (!m)
                    return;
                ipc.monitor = m.name;
                if (m.width > 0 && m.height > 0)
                    ipc.monitorAspect = m.width / m.height;
                ipc.activeTag = (m.active_tags || [0])[0];
                ipc.activeSymbol = m.layout_symbol || "";
                if (ipc.pending && ipc.activeName === ipc.pending) {
                    const name = ipc.pending;
                    ipc.pending = "";
                    confirmTimer.stop();
                    ipc.applied(name);
                }
            }
        }
        onExited: code => ipc.fail("Lost connection to Mango (mmsg watch exited " + code + ")")
    }

    property Process dispatchProc: Process {
        stdout: StdioCollector {
            onStreamFinished: {
                if (ipc.pending && !/"success"\s*:\s*true/.test(text))
                    ipc.fail("Mango rejected setlayout: " + (text.trim() || "no reply"));
            }
        }
        onExited: code => {
            if (code !== 0)
                ipc.fail("mmsg dispatch failed (exit " + code + ")");
        }
    }

    property Timer startupTimer: Timer {
        interval: 2000
        running: true
        onTriggered: if (!ipc.ready && !ipc.error) ipc.fail("Mango IPC did not answer. Is MANGO_INSTANCE_SIGNATURE set?")
    }

    property Timer confirmTimer: Timer {
        interval: 1500
        onTriggered: ipc.fail("Mango did not confirm the layout change")
    }
}
