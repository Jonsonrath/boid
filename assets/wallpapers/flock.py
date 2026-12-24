#!/usr/bin/env python3
"""Draw boid-flock.png, the default wallpaper: the logo's bird as a flock, flown by a boids simulation.

Usage: flock.py [OUT.png]   (needs rsvg-convert; default: boid-flock.png next to this script)
Fixed seed and ordered dithering: the same script always gives the same picture.
"""
import base64, random, re, struct, subprocess, sys, zlib
from math import atan2, cos, degrees, hypot, pi, sin
from pathlib import Path

HERE = Path(__file__).resolve().parent
W, H, SEED = 3840, 2400, 7

BG_TOP, BG_BOTTOM = (8, 12, 11), (13, 21, 17)
GLOW, GLOW_AT, GLOW_RADIUS = (10, 30, 20), (3050, 620), 1900   # added light, off centre
FAR, ACCENT, BEAK = (26, 52, 39), (79, 201, 133), (255, 179, 62)   # the last two are the logo's

# The flock follows this cubic Bezier: in at the lower left, under the centre, out to the upper right.
PATH = ((-200, 1350), (900, 3150), (2250, 450), (4000, 800))
BIRDS, SPAWN_EVERY, STEPS = 320, 2, 700
SPEED, MAX_TURN_FORCE = 9.0, 0.45
SEE, TOO_CLOSE = 260, 120                      # neighbour radii, px
SEPARATION, ALIGNMENT, COHESION = 1.5, 0.06, 0.0025
FOLLOW, RETURN = 0.075, 0.0011                  # pull along the path and back towards it


def bezier(t):
    u = 1 - t
    return tuple(u**3 * a + 3 * u * u * t * b + 3 * u * t * t * c + t**3 * d for a, b, c, d in zip(*PATH))


GUIDE = [bezier(i / 200) for i in range(201)]


def guide(x, y):
    """Nearest point on the path and the unit direction of the path there."""
    i = min(range(len(GUIDE)), key=lambda k: (GUIDE[k][0] - x) ** 2 + (GUIDE[k][1] - y) ** 2)
    a, b = GUIDE[max(i - 1, 0)], GUIDE[min(i + 1, len(GUIDE) - 1)]
    d = hypot(b[0] - a[0], b[1] - a[1])
    return GUIDE[i], ((b[0] - a[0]) / d, (b[1] - a[1]) / d)


def limit(x, y, top):
    d = hypot(x, y)
    return (x, y) if d <= top else (x * top / d, y * top / d)


def simulate(rng):
    """Release birds one by one at the start of the path; return [x, y, vx, vy, depth, pace] each."""
    flock = []
    for step in range(STEPS):
        if step % SPAWN_EVERY == 0 and len(flock) < BIRDS:
            x, y = PATH[0]
            flock.append([x + rng.uniform(-120, 120), y + rng.uniform(-330, 330), SPEED * .8,
                          SPEED * rng.uniform(0, .6), rng.random(), rng.uniform(.72, 1.18)])
        moved = []
        for b in flock:
            x, y, vx, vy, depth, pace = b
            sx = sy = avx = avy = cx = cy = n = 0
            for o in flock:
                dx, dy = o[0] - x, o[1] - y
                d = hypot(dx, dy)
                if o is b or d > SEE:
                    continue
                n += 1
                avx, avy, cx, cy = avx + o[2], avy + o[3], cx + dx, cy + dy
                if d < TOO_CLOSE:
                    push = (TOO_CLOSE - d) / TOO_CLOSE / max(d, 1)
                    sx, sy = sx - dx * push, sy - dy * push
            (px, py), (tx, ty) = guide(x, y)
            ax = SEPARATION * sx + FOLLOW * (tx * SPEED - vx) + RETURN * (px - x)
            ay = SEPARATION * sy + FOLLOW * (ty * SPEED - vy) + RETURN * (py - y)
            if n:
                ax += ALIGNMENT * (avx / n - vx) + COHESION * cx / n
                ay += ALIGNMENT * (avy / n - vy) + COHESION * cy / n
            ax, ay = limit(ax + rng.uniform(-.12, .12), ay + rng.uniform(-.12, .12), MAX_TURN_FORCE)
            vx, vy = limit(vx + ax, vy + ay, SPEED * pace)
            moved.append([x + vx, y + vy, vx, vy, depth, pace])
        flock = moved
    return flock


def mix(a, b, t):
    return "#" + "".join(f"{round(p + (q - p) * t):02x}" for p, q in zip(a, b))


def background():
    """Gradient plus glow as PNG bytes. 8x8 ordered dithering hides banding and still compresses well."""
    bayer = [[0]]
    for _ in range(3):   # 2x2 -> 4x4 -> 8x8 Bayer matrix
        bayer = [[4 * v + a for v in r] + [4 * v + b for v in r] for a, b in ((0, 2), (3, 1)) for r in bayer]
    thr = [[(v + .5) / 64 for v in row] for row in bayer]
    gx, gy = GLOW_AT
    dx2 = [(x - gx) ** 2 / GLOW_RADIUS**2 for x in range(W)]
    raw = bytearray()
    for y in range(H):
        base = [a + (b - a) * y / (H - 1) for a, b in zip(BG_TOP, BG_BOTTOM)]
        dy2, t = (y - gy) ** 2 / GLOW_RADIUS**2, thr[y % 8]
        row = bytearray(3 * W)
        light = [max(0.0, 1 - d - dy2) ** 2 for d in dx2]
        for c in range(3):
            b, g = base[c], GLOW[c]
            row[c::3] = bytes(int(b + g * l + t[x & 7]) for x, l in enumerate(light))
        raw += b"\0" + row
    chunk = lambda k, d: struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b""))


def svg(flock):
    logo = (HERE.parent / "logo" / "boid.svg").read_text()
    d = {i: re.search(rf'id="{i}"[^>]*? d="([^"]+)"', logo)[1] for i in ("ring", "tail", "beak")}
    eye = re.search(r'<circle id="eye"[^>]*/>', logo)[0].replace(' id="eye"', "")
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}">',
           f'<image width="{W}" height="{H}" href="data:image/png;base64,{base64.b64encode(background()).decode()}"/>']
    for x, y, vx, vy, depth, _ in sorted(flock, key=lambda b: b[4]):   # far birds first
        size = 20 + 100 * depth**3                                     # width in px; few big, many small
        near = .85 * depth**2.2
        angle = degrees(atan2(vy, vx))
        flip = -1 if abs(angle) > 90 else 1                            # never fly upside down
        body = mix(FAR, ACCENT, near)
        beak = mix(FAR, BEAK, near)
        out.append(f'<g transform="translate({x:.1f} {y:.1f}) rotate({angle:.1f}) scale({size / 401:.4f} '
                   f'{flip * size / 401:.4f}) translate(-256 -245)"><g fill="{body}"><path d="{d["ring"]}"/>'
                   f'<path d="{d["tail"]}"/>{eye}</g><path fill="{beak}" d="{d["beak"]}"/></g>')
    return "\n".join(out + ["</svg>"])


def main():
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else HERE / "boid-flock.png"
    flock = simulate(random.Random(SEED))
    subprocess.run(["rsvg-convert", "-o", out], input=svg(flock).encode(), check=True)


if __name__ == "__main__":
    main()
