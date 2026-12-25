#!/usr/bin/env python3
# Starts Firefox headless with a new home, as at the first start, and asks it over Marionette what it made of
# /usr/lib/firefox/distribution/policies.json and /usr/lib/firefox/browser/defaults/preferences/boid.js.
#   firefox-settings.py [policies.json boid.js]     (other files: the ones to compare against)
#   firefox-settings.py --known policies.json boid.js   only: has Firefox itself a default for each name? To be run
#                                                       while boid.js is NOT installed, or every name has one
# One line per setting: CHK|<name>|PASS|FAIL|<detail>. Exit 1 if a line says FAIL. Needs the network for the extensions.
import json, os, re, shutil, socket, subprocess, sys, tempfile, time

KNOWN_ONLY = sys.argv[1:2] == ["--known"]
ARGS = sys.argv[1 + KNOWN_ONLY:]
POLICIES = ARGS[0] if ARGS else "/usr/lib/firefox/distribution/policies.json"
PREFFILE = ARGS[1] if len(ARGS) > 1 else "/usr/lib/firefox/browser/defaults/preferences/boid.js"
# toolbar buttons Firefox has, but shows only under a condition (region, permanent private mode, a preference)
CONDITIONAL = {"ipprotection-button", "fire-button", "reset-pbm-toolbar-button"}
# what a policy does, visible as a preference. A policy without a line here fails: add one.
EFFECT = {"DisableTelemetry": ("datareporting.healthreport.uploadEnabled", False),
          "DontCheckDefaultBrowser": ("browser.shell.checkDefaultBrowser", False),
          "OverrideFirstRunPage": ("startup.homepage_welcome_url", ""),
          "OverridePostUpdatePage": ("startup.homepage_override_url", "")}
failed = 0


def res(name, ok, detail):
    global failed
    failed += not ok
    print(f"CHK|{name}|{'PASS' if ok else 'FAIL'}|{detail}"[:300], flush=True)


class Marionette:
    def __init__(self, port=2828):
        for _ in range(60):
            try:
                self.sock = socket.create_connection(("127.0.0.1", port), timeout=300)
                self.buf = b""
                self.read()  # the greeting
                return
            except OSError:
                time.sleep(1)
        sys.exit("CHK|marionette|FAIL|Firefox did not open port 2828")

    def read(self):
        while b":" not in self.buf:
            self.more()
        n, self.buf = self.buf.split(b":", 1)
        while len(self.buf) < int(n):
            self.more()
        msg, self.buf = self.buf[:int(n)], self.buf[int(n):]
        return json.loads(msg)

    def more(self):
        data = self.sock.recv(65536)
        if not data:
            raise OSError("Marionette closed the connection")
        self.buf += data

    def call(self, command, params):
        msg = json.dumps([0, 1, command, params]).encode()
        self.sock.sendall(b"%d:%s" % (len(msg), msg))
        _, _, error, result = self.read()
        if error:
            sys.exit(f"CHK|marionette|FAIL|{command}: {error.get('message')}")
        return result

    def js(self, script, *args):
        return self.call("WebDriver:ExecuteAsyncScript", {"script": script, "args": list(args), "scriptTimeout": 200000})["value"]


# value, whether Firefox has a default of its own for it, locked
PREFS = """const [names, done] = arguments, P = Services.prefs, out = {};
for (const n of names) {
  const get = b => ({ [P.PREF_STRING]: () => b.getStringPref(n), [P.PREF_INT]: () => b.getIntPref(n),
                      [P.PREF_BOOL]: () => b.getBoolPref(n) }[b.getPrefType(n)] || (() => null))();
  out[n] = { value: get(P.getBranch("")), known: P.getDefaultBranch("").getPrefType(n) != 0, locked: P.prefIsLocked(n) };
}
done(out);"""
ADDONS = """const [ids, done] = arguments;
const { AddonManager } = ChromeUtils.importESModule("resource://gre/modules/AddonManager.sys.mjs");
(async () => { let found = [];
  for (let i = 0; i < 90; i++) {
    found = (await AddonManager.getAddonsByIDs(ids)).filter(a => a && a.isActive);
    if (found.length == ids.length) break;
    await new Promise(r => setTimeout(r, 2000));
  }
  done(Object.fromEntries(found.map(a => [a.id, a.version])));
})();"""


def main():
    policies = json.load(open(POLICIES))["policies"]
    wanted = {name: json.loads(value) for name, value in
              re.findall(r'^pref\("([^"]+)",\s*(.*)\);\s*$', open(PREFFILE).read(), re.M)}
    home = tempfile.mkdtemp(prefix="fx.")
    log = open(os.path.join(home, "firefox.log"), "wb")
    firefox = subprocess.Popen(["firefox", "--headless", "--marionette", "--remote-allow-system-access", "about:blank"],
                               env={**os.environ, "MOZ_REMOTE_ALLOW_SYSTEM_ACCESS": "1", "HOME": home, "XDG_CONFIG_HOME": home + "/.config"}, stdout=log, stderr=log)
    try:
        m = Marionette()
        m.call("WebDriver:NewSession", {})
        m.call("Marionette:SetContext", {"value": "chrome"})
        print("CHK_INFO|firefox|" + m.js("arguments[0](Services.appinfo.version);"), flush=True)
        if KNOWN_ONLY:
            for name, got in m.js(PREFS, list(wanted)).items():
                res("known " + name, got["known"], "Firefox has a default for it" if got["known"] else "no default: removed from Firefox?")
            m.call("Marionette:Quit", {})
            return

        ids = list(policies.get("ExtensionSettings", {}))
        found = m.js(ADDONS, ids)
        for i in ids:
            res("extension " + i, i in found, "active " + found[i] if i in found else "not installed")

        active = m.js("arguments[0](Services.policies.getActivePolicies() || {});")
        errors = m.js("""arguments[0](Services.console.getMessageArray().map(x => x.message || "")
                         .filter(t => /(Policies|Enterprise ?polic)/i.test(t)));""")
        res("policy-errors", not errors, "; ".join(errors) or "none")
        for name in policies:
            res("policy " + name, name in active, "active" if name in active else "not in about:policies")
            if name == "ExtensionSettings":
                continue
            if name == "DisableFirefoxStudies":  # no preference: the policy switches the feature off
                off = not m.js('arguments[0](Services.policies.isAllowed("Shield"));')
                res("policy-effect " + name, off, "studies (Shield) not allowed" if off else "studies are allowed")
                continue
            if name not in EFFECT:
                res("policy-effect " + name, False, "no expected effect listed in this check")
                continue
            pref, value = EFFECT[name]
            got = m.js(PREFS, [pref])[pref]
            res("policy-effect " + name, got["value"] == value, f"{pref} = {got['value']!r}, locked {got['locked']}")

        prefs = m.js(PREFS, list(wanted))
        for name, value in wanted.items():
            got = prefs[name]
            if name == "browser.uiCustomization.state":  # Firefox rewrites it: look at where the buttons ended up
                for area, widgets in json.loads(value)["placements"].items():
                    for w in widgets:
                        if w.startswith("customizableui-special"):
                            continue
                        at = m.js("""const [w, done] = arguments;
const C = ChromeUtils.importESModule("moz-src:///browser/components/customizableui/CustomizableUI.sys.mjs").CustomizableUI;
done([(C.getPlacementOfWidget(w) || {}).area || null, !!C.getWidget(w)?.forWindow(Services.wm.getMostRecentWindow("navigator:browser"))?.node]);""", w)
                        if w in CONDITIONAL and not at[1]:
                            print(f"CHK_INFO|button {w}|not shown by this Firefox", flush=True)
                            continue
                        res("button " + w, at[0] == area and at[1], f"wanted in {area}: placed in {at[0]}, exists {at[1]}")
            elif name == "sidebar.main.tools":  # Firefox adds and reorders nothing it was not told: each wanted tool must stay
                missing = [t for t in value.split(",") if t not in str(got["value"]).split(",")]
                res("pref " + name, not missing, f"{got['value']!r}" + (f" lacks {missing}" if missing else ""))
            else:
                res("pref " + name, got["value"] == value, f"{got['value']!r}, wanted {value!r}")
        m.call("Marionette:Quit", {})
    finally:
        try:
            firefox.wait(20)
        except subprocess.TimeoutExpired:
            firefox.kill()
        shutil.rmtree(home, ignore_errors=True)


main()
sys.exit(1 if failed else 0)
