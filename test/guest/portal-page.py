#!/usr/bin/env python3
# A local page for Firefox, so that no video service is needed, and the server that takes its reports.
#   portal-page.py LOGFILE      serves http://127.0.0.1:8123/ and appends every report to LOGFILE, one line each
# Keys on the page: s shares a screen or window and reports what is in the picture, o opens a file and reports its content.
# The last shared picture is kept in LOGFILE.png.
import base64, http.server, sys

PAGE = b"""<!doctype html><meta charset="utf-8"><title>boid portal test</title>
<body style="background:#ff00ff;font-size:40px">s: share a screen &nbsp; o: open a file
<input type="file" id="f" hidden><video id="v" muted></video><canvas id="c" hidden></canvas>
<script>
const report = t => fetch("/report", { method: "POST", body: t });
async function share() {
  try {
    const s = await navigator.mediaDevices.getDisplayMedia({ video: true });
    v.srcObject = s; await v.play(); await new Promise(r => setTimeout(r, 2000));
    c.width = v.videoWidth; c.height = v.videoHeight;
    const x = c.getContext("2d"); x.drawImage(v, 0, 0);
    const d = x.getImageData(0, 0, c.width, c.height).data, seen = new Set();
    for (let i = 0; i < d.length; i += 4 * 101) seen.add((d[i] << 16) | (d[i + 1] << 8) | d[i + 2]);
    await fetch("/frame", { method: "POST", body: c.toDataURL().split(",")[1] });
    report(`SHARE ok ${c.width}x${c.height} colours ${seen.size}`);
    s.getTracks().forEach(t => t.stop()); v.srcObject = null;
  } catch (e) { report(`SHARE fail ${e.name}: ${e.message}`); }
}
f.onchange = async () => report(`OPEN ok ${f.files[0].name} ${(await f.files[0].text()).trim()}`);
onkeydown = e => { if (e.ctrlKey || e.altKey || e.metaKey) return; if (e.key == "s") share(); if (e.key == "o") f.click(); };
report("PAGE ready");
</script>"""


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(PAGE)

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        if self.path == "/frame":
            with open(sys.argv[1] + ".png", "wb") as png:
                png.write(base64.b64decode(body))
        else:
            with open(sys.argv[1], "a") as log:
                log.write(body.decode(errors="replace").replace("\n", " ") + "\n")
        self.send_response(204)
        self.end_headers()

    def log_message(self, *args):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", 8123), Handler).serve_forever()
