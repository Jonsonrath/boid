#!/usr/bin/env python3
"""doas and unusual sudo settings: each case must end in a message that says what happened.

Runs as root inside a disposable container with sudo, doas, runit and python3 installed; needs the
terminal UI at /usr/local/bin/runkit (or in RUNKIT_BIN). Started by container.sh."""

import os
import re
import sys

from pty_tui import PASSWORD, SERVICE, USER, Tui, check, failed, service_pid, setup

# Debian and Void word the sudo prompt differently
PROMPT = r"password for %s|doas \(%s@.*\) password:|(?:^|\n)Password:" % (USER, USER)
END = "Press Enter to return"

SUDOERS = "/etc/sudoers.d/rkpw"
ALLOWED = f"{USER} ALL=(root) ALL\n"


def configure(sudoers="", doas=""):
    for path, text, mode in ((SUDOERS, sudoers, 0o440), ("/etc/doas.conf", doas, 0o400)):
        if os.path.exists(path):
            os.remove(path)
        with open(path, "w") as f:
            f.write(text)
        os.chmod(path, mode)


def restart(tui, passwords):
    """Restarts the service; returns the report and how often a password was asked for."""
    check(tui.restart_dialog(), "the dialog opens", tui.text())
    for row in tui.screen.main:  # the report of an earlier run is still on the normal screen
        row[:] = [" "] * len(row)
    tui.confirm()
    asked = 0
    for password in passwords:
        if not tui.wait(f"(?:{PROMPT}|{END})", 15) or END in tui.text():
            break
        asked += 1
        prompts = len(re.findall(PROMPT, tui.text()))
        tui.send(password + "\r", settle=0.2)
        # a wrong password takes a while: wait for the next prompt or the end
        for _ in range(150):
            if END in tui.text() or len(re.findall(PROMPT, tui.text())) > prompts:
                break
            tui.pump(0.1)
    check(tui.wait(END, 20), "the run ends", tui.text())
    report = tui.text()[tui.text().find("runkit: running"):]
    report = report[: report.find(END)]
    print("\n".join("     | " + line for line in report.splitlines() if line.strip()))
    return report, asked


def back(tui):
    """Returns to the UI; its status line repeats the outcome."""
    tui.send("\r", settle=1)
    check(tui.wait(SERVICE), "the screen is drawn again", tui.text())
    tui.send("\x1b")  # clear the search, the next restart types it again


def case(name, tool, sudoers="", doas="", passwords=(PASSWORD,), runs=True, says="",
         again=None):
    """`says` must be in the report and in the status line. `again` is how often a second
    restart in the same session asks for the password."""
    print(f"--- {name}", flush=True)
    configure(sudoers, doas)
    tui = Tui("--escalate", tool)
    before = service_pid()
    report, asked = restart(tui, passwords)
    check(asked == len(passwords), f"the password was asked for {asked} time(s)", tui.text())
    changed = service_pid() != before
    check(changed == runs, f"the service was {'' if changed else 'not '}restarted")
    wanted = "privileged steps finished" if runs else "nothing was run"
    check(wanted in report, f"the report says: {wanted}", tui.text())
    check(re.search(says, report), f"the report matches {says!r}", report)
    back(tui)
    status = next((x for x in tui.text().splitlines()
                   if "nothing was run" in x or "privileged steps" in x), "")
    print(f"     status line: {status.strip()}")
    check(wanted in status and re.search(says, status), "the status line says it too",
          tui.text())
    if again is not None:
        report, asked = restart(tui, (PASSWORD,))
        check(asked == again, f"the second restart asked {asked} time(s)", tui.text())
        check("privileged steps finished" in report, "the second restart ran", report)
        back(tui)
    result = tui.quit()
    check(result == "@EXIT 0 terminal same", f"the terminal is left as it was: {result}")


def main():
    setup()
    wrong = ("wrong-1", "wrong-2", "wrong-3")
    case("sudo requiretty", "sudo", sudoers=ALLOWED + "Defaults requiretty\n")
    case("sudo log_output", "sudo", sudoers=ALLOWED + "Defaults log_output, use_pty\n")
    case("sudo timestamp_type=global", "sudo",
         sudoers=ALLOWED + "Defaults timestamp_type=global\n", again=0)
    case("sudo, wrong password three times", "sudo",
         sudoers=ALLOWED + "Defaults timestamp_timeout=0, passwd_tries=3\n",
         passwords=wrong, runs=False, says="3 incorrect password attempts")
    case("sudo, user not in sudoers", "sudo", runs=False, says="not in the sudoers|not allowed")
    case("sudo, user may not run a shell", "sudo",
         sudoers=f"{USER} ALL=(root) /usr/bin/true\nDefaults timestamp_timeout=0\n",
         runs=False, says="not allowed")
    case("doas without persist", "doas", doas=f"permit {USER} as root\n", again=1)
    case("doas with persist", "doas", doas=f"permit persist {USER} as root\n", again=0)
    case("doas, wrong password", "doas", doas=f"permit {USER} as root\n",
         passwords=("wrong-1",), runs=False, says="[Aa]uthentication|incorrect")
    case("doas, user without a rule", "doas", passwords=(), runs=False,
         says="not permitted|not enabled")
    sys.exit(f"{len(failed)} checks failed: {failed}" if failed else 0)


if __name__ == "__main__":
    main()
