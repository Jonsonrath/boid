#!/usr/bin/env python3
"""Pull-through caching proxy for the official Void package mirror (test accelerator, stdlib only).
  test/mirror.py [--port 8099] [--dir vm/mirror] [--upstream https://repo-default.voidlinux.org] [--ttl 900]
Guests (QEMU user-mode network) reach it as http://10.0.2.2:8099/current (installer answer REPO_OFFICIAL=...).
Package files (*.xbps, *.sig2) are immutable (version in the name): cached forever. *-repodata / *-stagedata are re-fetched after --ttl
seconds (stale copy served if upstream is down): Void deletes the old file when a package is updated, so an old list names files that are gone. Binds 127.0.0.1 only. Self-check: test/mirror.py --selftest"""
import argparse, os, sys, threading, time, urllib.request, urllib.error, http.server, socketserver, tempfile

ap = argparse.ArgumentParser()
ap.add_argument("--port", type=int, default=8099); ap.add_argument("--dir", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "vm", "mirror"))
ap.add_argument("--upstream", default="https://repo-default.voidlinux.org"); ap.add_argument("--ttl", type=int, default=900)
ap.add_argument("--selftest", action="store_true")
ap.add_argument("--control", help="file with 'BYTES_PER_SECOND DELAY_SECONDS', read for every piece sent: a slow mirror for tests")
A = ap.parse_args(); ROOT = os.path.realpath(A.dir); os.makedirs(ROOT, exist_ok=True)
LOCKS = {}; LG = threading.Lock()

def control():   # (rate, delay); 0 = none
    if not A.control: return 0, 0
    try: rate, delay = open(A.control).read().split(); return int(rate), float(delay)
    except (OSError, ValueError): return 0, 0   # being written

def fetch(rel, path):
    with LG: lk = LOCKS.setdefault(rel, threading.Lock())
    with lk:
        stale = os.path.exists(path) and rel.endswith(("-repodata", "-stagedata")) and time.time() - os.path.getmtime(path) > A.ttl
        if os.path.exists(path) and not stale: return True
        for wait in (2, 10, 0):   # a short failure of the server must not end an installation of many minutes
            tmp = None
            try:
                req = urllib.request.Request(A.upstream + "/" + rel, headers={"User-Agent": "void-iso-test-mirror"})
                os.makedirs(os.path.dirname(path), exist_ok=True)
                fd, tmp = tempfile.mkstemp(dir=os.path.dirname(path), suffix=".part")
                with os.fdopen(fd, "wb") as o, urllib.request.urlopen(req, timeout=60) as r:
                    size = r.headers.get("Content-Length")
                    while chunk := r.read(1 << 20): o.write(chunk)
                    if size and o.tell() != int(size): raise OSError(f"{o.tell()} of {size} bytes")
                os.replace(tmp, path); return True
            except Exception as e:
                sys.stderr.write(f"upstream {rel}: {e}\n"); sys.stderr.flush()
                if tmp:
                    try: os.unlink(tmp)
                    except OSError: pass
                if isinstance(e, urllib.error.HTTPError) and e.code < 500: break   # not there: asking again does not help
                time.sleep(wait)
        return os.path.exists(path)   # stale repodata is better than none

class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def do_HEAD(self): self.serve(False)
    def do_GET(self): self.serve(True)
    def serve(self, body):
        rel = os.path.normpath(self.path.split("?")[0]).lstrip("/")
        path = os.path.realpath(os.path.join(ROOT, rel))
        if rel.startswith("..") or not path.startswith(ROOT + os.sep) or not rel.startswith("current/") or not fetch(rel, path):
            self.send_response(404); self.send_header("Content-Length", "0"); self.end_headers(); return
        time.sleep(control()[1])
        size = os.path.getsize(path); start, end, code = 0, size - 1, 200
        rg = self.headers.get("Range", "")
        if rg.startswith("bytes=") and body:
            a, _, b = rg[6:].partition("-")
            if a: start = int(a); end = int(b) if b else size - 1; code = 206
        self.send_response(code); self.send_header("Content-Length", str(max(0, end - start + 1))); self.send_header("Accept-Ranges", "bytes")
        if code == 206: self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
        self.end_headers()
        if body:
            with open(path, "rb") as f:
                f.seek(start); left = end - start + 1
                while left > 0:
                    rate = control()[0]; d = f.read(min(rate // 2 or 1 << 20, 1 << 20, left))   # limited: two pieces a second
                    if not d: break
                    self.wfile.write(d); left -= len(d)
                    if rate: self.wfile.flush(); time.sleep(len(d) / rate)

class S(socketserver.ThreadingMixIn, http.server.HTTPServer): daemon_threads = True; allow_reuse_address = True

if A.selftest:   # fake upstream directory served by a second instance: cache fill, second hit offline, 404, traversal
    import subprocess, hashlib
    up = tempfile.mkdtemp(); os.makedirs(up + "/current"); open(up + "/current/x.xbps", "wb").write(os.urandom(3 << 20))
    us = socketserver.TCPServer(("127.0.0.1", 0), lambda *a: http.server.SimpleHTTPRequestHandler(*a, directory=up)); threading.Thread(target=us.serve_forever, daemon=True).start()
    A.upstream = f"http://127.0.0.1:{us.server_address[1]}"; ROOT = tempfile.mkdtemp()
    ms = S(("127.0.0.1", 0), H); threading.Thread(target=ms.serve_forever, daemon=True).start(); u = f"http://127.0.0.1:{ms.server_address[1]}/current/x.xbps"
    a = urllib.request.urlopen(u).read(); us.shutdown(); us.server_close(); b = urllib.request.urlopen(u).read()
    assert a == b == open(up + "/current/x.xbps", "rb").read(), "cache fill / offline hit"
    r = urllib.request.Request(u, headers={"Range": "bytes=100-199"}); r = urllib.request.urlopen(r); assert r.status == 206 and r.read() == a[100:200], "range"
    for bad in ("/current/none.xbps", "/../etc/passwd", "/other/x"):
        try: urllib.request.urlopen(f"http://127.0.0.1:{ms.server_address[1]}{bad}"); raise SystemExit("expected 404 " + bad)
        except urllib.error.HTTPError as e: assert e.code == 404
    print("mirror selftest ok"); sys.exit(0)
print(f"mirror: http://127.0.0.1:{A.port}/current -> {A.upstream}/current, cache {ROOT}", flush=True)
S(("127.0.0.1", A.port), H).serve_forever()
