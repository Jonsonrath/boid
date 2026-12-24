#!/usr/bin/env python3
"""Render boid.gif from boid.svg: the beak launches, orbits the bird and docks again.

Usage: animate.py FRAME_DIR   (needs rsvg-convert and ImageMagick)
The PNG frames stay in FRAME_DIR.
"""
import re, subprocess, sys
from math import cos, exp, pi, radians, sin
from pathlib import Path

HERE = Path(__file__).resolve().parent
N, DELAY = 120, 3               # frames, centiseconds per frame: 3.6 s loop
SIZE, BG = 512, "#0c110e"
CX, CY = 241, 293               # shared centre of ring and eye
BEAK_X, ORBIT = 372, 222        # beak pivot at rest, flight radius
LAUNCH, DOCK = 0.80, 2.45       # seconds

src = (HERE / "boid.svg").read_text()
D = {i: re.search(rf'id="{i}"[^>]*? d="([^"]+)"', src)[1] for i in ("ring", "tail", "beak")}
GREEN, AMBER = re.search(r'id="bird" fill="([^"]+)"', src)[1], re.search(r'id="beak" fill="([^"]+)"', src)[1]
EYE_R = float(re.search(r'id="eye"[^>]* r="([^"]+)"', src)[1])


def ease(t, a, b):
    """Smootherstep from 0 at a to 1 at b."""
    x = min(1, max(0, (t - a) / (b - a)))
    return x * x * x * (x * (6 * x - 15) + 10)


def bump(t, a, b):
    """0 -> 1 -> 0 between a and b."""
    return sin(pi * ease(t, a, b)) if a < t < b else 0


def ring_down(t, at, freq, decay):
    """Damped wobble starting at `at`, forced to exactly 0 before the loop point."""
    return 0 if t < at else exp(-decay * (t - at)) * sin(2 * pi * freq * (t - at)) * (1 - ease(t, 3.1, 3.5))


def frame(t):
    out = ease(t, LAUNCH, LAUNCH + .42) * (1 - ease(t, DOCK - .36, DOCK))
    orbit = 360 * ease(t, LAUNCH + .10, DOCK - .20)
    # Turn only once the beak is clear of the mouth, so it never clips the ring.
    turn = ease(t, LAUNCH + .16, LAUNCH + .52) * (1 - ease(t, DOCK - .46, DOCK - .14))
    windup = bump(t, LAUNCH - .35, LAUNCH + .12)
    dist = BEAK_X - CX + (ORBIT - BEAK_X + CX) * out - 13 * windup - 12 * ring_down(t, DOCK, 3, 7)
    a = radians(orbit)
    bx, by = CX + dist * cos(a), CY - dist * sin(a)
    heading, size = orbit + 90 * turn, 1 - .22 * out

    look = 27 * out
    ex, ey = CX + look * cos(a) - 6 * windup, CY - look * sin(a)
    lid = 1 - .92 * max(bump(t, .12, .34), bump(t, DOCK - .06, DOCK + .22))

    kick = 9 * bump(t, LAUNCH, LAUNCH + .4) + 13 * ring_down(t, DOCK, 2.2, 6)
    squash = .035 * windup + .05 * ring_down(t, DOCK, 2.2, 6)
    wag = -7 * windup + 6 * bump(t, LAUNCH + .1, LAUNCH + .6) + 11 * ring_down(t, DOCK, 2.6, 4.5)
    foot = CY + 152
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="-49 -7 590 590">
<rect x="-49" y="-7" width="590" height="590" fill="{BG}"/>
<path fill="{AMBER}" d="{D['beak']}" transform="translate({bx:.3f} {by:.3f}) rotate({-heading:.3f}) scale({size:.4f}) translate({-BEAK_X} {-CY})"/>
<g fill="{GREEN}" transform="translate({CX - kick:.3f} {foot}) scale({1 + squash:.4f} {1 - squash:.4f}) translate({-CX} {-foot})">
<path d="{D['ring']}"/>
<path d="{D['tail']}" transform="rotate({wag:.3f} {CX} {CY})"/>
<ellipse cx="{ex:.3f}" cy="{ey:.3f}" rx="{EYE_R}" ry="{EYE_R * lid:.3f}"/>
</g></svg>'''


def main():
    frames = Path(sys.argv[1])
    frames.mkdir(parents=True, exist_ok=True)
    period = N * DELAY / 100
    # A full orbit is 360 degrees, so compare the two ends with rotation taken modulo 360.
    ends = [frame(t).replace("rotate(-360.000)", "rotate(0.000)").replace("-0.000", "0.000") for t in (0, period)]
    assert ends[0] == ends[1], "first and last pose differ: the loop would jump"
    pngs = []
    for i in range(N):
        png = frames / f"{i:03d}.png"
        subprocess.run(["rsvg-convert", "-w", str(SIZE), "-o", png], input=frame(i * DELAY / 100).encode(), check=True)
        pngs.append(png)
    subprocess.run(["magick", "-delay", str(DELAY), "-loop", "0", *pngs, "+dither", "-colors", "48",
                    "-layers", "optimize", HERE / "boid.gif"], check=True)


if __name__ == "__main__":
    main()
