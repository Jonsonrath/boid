#!/usr/bin/env python3
"""Ctrl-C, Ctrl-Z and Ctrl-\\ at a real password prompt of sudo and doas (SECURITY.md).

Runs as root inside a disposable container with sudo, doas, runit and python3 installed; needs the
terminal UI at /usr/local/bin/runkit (or in RUNKIT_BIN). Started by container.sh."""

import os
import sys

from pty_tui import PASSWORD, SERVICE, USER, Tui, check, failed, service_pid, setup

# Debian and Void word the sudo prompt differently
PROMPT = r"(?m)password for %s|doas \(%s@.*\) password:|^Password:" % (USER, USER)


def case(tool, name, key):
    print(f"--- {tool}: {name}", flush=True)
    tui = Tui("--escalate", tool)
    before = service_pid()
    check(tui.restart_dialog(), "the dialog opens", tui.text())
    tui.confirm()
    check(tui.wait(PROMPT), "the password is asked for", tui.text())
    if key:
        tui.send("abc")
        tui.send(key, settle=1.5)
    check(not tui.stopped(), f"nothing is stopped: {tui.stopped()}", tui.text())

    if "Press Enter" not in tui.text():
        # the key did not end the prompt: it must still take the password
        check(key != "\x03", "Ctrl-C ends the prompt", tui.text())
        if key:
            tui.send("\x15")  # Ctrl-U: drop what was typed
        tui.send(PASSWORD + "\r")
        check(tui.wait("Press Enter"), "the run ends", tui.text())
        check("finished" in tui.text(), "the right password still works", tui.text())
        check(service_pid() != before, "the service was restarted")
    else:
        check("nothing was run" in tui.text(), "it says that nothing was run", tui.text())
        check(service_pid() == before, "the service was not touched")
    for line in tui.text().splitlines():
        if "runkit" in line or "nothing" in line or "finished" in line:
            print("     | " + line)

    check(PASSWORD.encode() not in tui.raw and "abc" not in tui.text(),
          "what was typed is not echoed", tui.text())
    tui.send("\r", settle=1)
    check(tui.wait(SERVICE) and "Press Enter" not in tui.text(), "the screen is drawn again",
          tui.text())
    check(not tui.screen.cursor_visible, "the cursor is hidden again in the UI")
    tui.send("\x1b")
    tui.send("?")
    check(tui.wait("[Hh]elp"), "runkit still reacts to keys", tui.text())
    result = tui.quit()
    check(result == "@EXIT 0 terminal same", f"the terminal is left as it was: {result}")
    check(tui.screen.cursor_visible, "the cursor is back")
    check(tui.screen.cells is tui.screen.main, "the normal screen is back")


def main():
    setup()
    with open("/etc/sudoers.d/rkpw", "w") as f:
        # ask every time: a remembered password would skip the prompt under test
        f.write(f"{USER} ALL=(root) ALL\nDefaults:{USER} timestamp_timeout=0\n")
    os.chmod("/etc/sudoers.d/rkpw", 0o440)
    with open("/etc/doas.conf", "w") as f:
        f.write(f"permit {USER} as root\n")
    os.chmod("/etc/doas.conf", 0o400)
    for tool in os.environ.get("RUNKIT_PROMPT_TOOLS", "sudo doas").split():
        for name, key in (("password", ""), ("Ctrl-C", "\x03"), ("Ctrl-Z", "\x1a"),
                          ("Ctrl-\\", "\x1c")):
            case(tool, name, key)
    sys.exit(f"{len(failed)} checks failed: {failed}" if failed else 0)


if __name__ == "__main__":
    main()
