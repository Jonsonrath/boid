#!/usr/bin/env python3
"""Compare the licences in the package data of an unpacked ISO with a list of allowed ones (called by test/iso-licences.sh).
  test/iso-licences.py DIR ALLOWED
DIR/xbps      var/db/xbps of the live system      DIR/repo/<file>/{props,files}.plist   one folder per .xbps of the ISO's repo
DIR/firmware  copy of usr/lib/firmware
Exit 1 if a licence is missing or not in the list, or a firmware file belongs to no package."""
import os, plistlib, re, sys

FIRMWARE = ("/usr/lib/firmware/", "/lib/firmware/")


def plist(path):
    with open(path, "rb") as f:
        return plistlib.load(f)


def allowed(expr, names):
    """"A, B" and "A AND B" need both, "A OR B" needs one, "A WITH x" is judged as A (an exception only adds permission)."""
    tok = [t.strip() for t in re.split(r"(\(|\)|,|\bAND\b|\bOR\b)", expr) if t.strip()]

    def factor():
        t = tok.pop(0)
        if t != "(":
            return t.split(" WITH ")[0] in names
        value = either()
        tok.pop(0)
        return value

    def every():
        value = factor()
        while tok and tok[0] in (",", "AND"):
            tok.pop(0)
            value = factor() and value
        return value

    def either():
        value = every()
        while tok and tok[0] == "OR":
            tok.pop(0)
            value = every() or value
        return value

    try:
        return either() and not tok
    except IndexError:  # a broken expression is not an allowed one
        return False


def file_list(path):
    if not os.path.exists(path):
        return []
    data = plist(path)
    return [e["file"] for key in ("files", "conf_files", "links") for e in data.get(key, [])]


def packages(root):
    """(where, pkgver, licence, files) of the live system and of the local repo."""
    db = plist(os.path.join(root, "xbps", "pkgdb-0.38.plist"))
    for name, props in sorted(db.items()):
        if "pkgver" in props:  # the database also has entries that are no packages
            yield "live", props["pkgver"], props.get("license", ""), file_list(os.path.join(root, "xbps", f".{name}-files.plist"))
    repo = os.path.join(root, "repo")
    for entry in sorted(os.listdir(repo)):
        props = plist(os.path.join(repo, entry, "props.plist"))
        yield "repo", props["pkgver"], props.get("license", ""), file_list(os.path.join(repo, entry, "files.plist"))


def main(root, allowed_file):
    with open(allowed_file, encoding="utf-8") as f:
        names = {line.strip() for line in f if line.strip() and not line.startswith("#")}
    rows, owned = [], set()
    for where, pkg, licence, files in packages(root):
        firmware = [p for p in files if p.startswith(FIRMWARE)]
        owned.update(p.split("/firmware/", 1)[1] for p in firmware)
        verdict = "missing" if not licence.strip() else "ok" if allowed(licence, names) else "NOT-IN-LIST"
        rows.append(("firmware" if firmware else "program", where, pkg, licence or "-", verdict))
    if not any(r[1] == "live" for r in rows):
        sys.exit("no packages found in the package database of the live system")

    top = os.path.join(root, "firmware")
    found = []
    for folder, dirs, files in os.walk(top):
        links = [d for d in dirs if os.path.islink(os.path.join(folder, d))]
        found += [os.path.relpath(os.path.join(folder, n), top) for n in files + links]
    unowned = [p for p in found if p not in owned]

    for group, title in (("program", "Packages"), ("firmware", "Firmware packages")):
        mine = [r for r in rows if r[0] == group]
        print(f"\n== {title}: {len(mine)} (where, package, licence, result)")
        for r in mine:
            print("\t".join(r[1:]))
    bad = [r for r in rows if r[4] != "ok"]
    print(f"\n== To look at: {len(bad)} of {len(rows)} packages")
    for group, where, pkg, licence, verdict in bad:
        print("\t".join((verdict, group, where, pkg, licence)))
    print(f"\n== Firmware files that belong to no package: {len(unowned)} of {len(found)}")
    for p in sorted(unowned):
        print(p)
    return 1 if bad or unowned else 0


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    sys.exit(main(*sys.argv[1:]))
