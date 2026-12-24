import QtQuick
import Quickshell
import Quickshell.Io

// MangoWC adapter for the overview. Owns every mmsg process; the UI only reads
// these properties and calls focus().
//
//   mmsg watch all-clients            -> full client list, again on every change
//   mmsg watch all-monitors           -> monitors, which one is focused, active tags
//   mmsg dispatch focusid client,<id> -> mango switches to the window's monitor/tag and focuses it
//   mmsg dispatch killclient client,<id> -> mango asks that window to close
QtObject {
    id: ipc

    property var raw: []               // clients as mango reports them
    property var monitors: []
    // reading order: monitor, tag, then position on screen. The full tag list is a tie-breaker so
    // a window on tags 2+3 never lands between two windows on tag 2 (keeps workspace groups contiguous).
    readonly property var clients: raw.slice().sort((a, b) => (monitorIndex(a.monitor) - monitorIndex(b.monitor))
        || ((a.tags || [0])[0] - (b.tags || [0])[0]) || (a.tags || []).join("+").localeCompare((b.tags || []).join("+"))
        || (a.y - b.y) || (a.x - b.x) || (a.id - b.id))
    readonly property var focusedMonitor: monitors.find(m => m.active) || monitors[0] || null
    property bool gotClients: false
    readonly property bool ready: gotClients && monitors.length > 0
    property string error: ""

    signal focused(int id)

    function monitorIndex(name) {
        return monitors.findIndex(m => m.name === name);
    }

    function activeTags(monitorName) {
        const m = monitors.find(m => m.name === monitorName);
        return m ? m.active_tags || [] : [];
    }

    function focus(id) {
        if (!Number.isInteger(id) || id <= 0 || focusProc.running)
            return;
        error = "";
        focusProc.target = id;
        focusProc.command = ["mmsg", "dispatch", "focusid", "client," + id];
        focusProc.running = true;
    }

    // mango asks the app to close, so an app with unsaved work can still show its own dialog
    function close(id) {
        if (!Number.isInteger(id) || id <= 0)
            return;
        error = "";
        Quickshell.execDetached(["mmsg", "dispatch", "killclient", "client," + id]);
    }

    function parse(line, what) {
        if (!line.trim())
            return null;
        try {
            return JSON.parse(line);
        } catch (e) {
            error = "Mango returned unreadable " + what;
            return null;
        }
    }

    property Process clientsProc: Process {
        command: ["mmsg", "watch", "all-clients"]
        running: true
        stdout: SplitParser {
            onRead: line => {
                const j = ipc.parse(line, "client list");
                if (!j || !Array.isArray(j.clients))
                    return;
                ipc.raw = j.clients.filter(c => Number.isInteger(c.id) && c.id > 0);
                ipc.gotClients = true;
            }
        }
        onExited: code => ipc.error = "Lost connection to Mango (mmsg watch exited " + code + ")"
    }

    property Process monitorsProc: Process {
        command: ["mmsg", "watch", "all-monitors"]
        running: true
        stdout: SplitParser {
            onRead: line => {
                const j = ipc.parse(line, "monitor state");
                if (j && Array.isArray(j.monitors))
                    ipc.monitors = j.monitors;
            }
        }
        onExited: code => ipc.error = "Lost connection to Mango (mmsg watch exited " + code + ")"
    }

    property Process focusProc: Process {
        property int target: 0
        onExited: code => {
            if (code === 0)
                ipc.focused(target);
            else
                ipc.error = "mmsg dispatch focusid failed (exit " + code + ")";
        }
    }

    property Timer startupTimer: Timer {
        interval: 2000
        running: true
        onTriggered: if (!ipc.ready && !ipc.error) ipc.error = "Mango IPC did not answer. Is MANGO_INSTANCE_SIGNATURE set?"
    }
}
