#!/usr/bin/env python3
"""Generate Screech's original combat cars: no imported artwork.

Two chunky body types ("muscle" street brawler and "van" armored hauler), two
team liveries (blue = player, red = opponent) and three damage states each
(clean, dented, wrecked), plus one shared wheel. Everything is built from boxes,
lofted hulls and cylinders with per-material colors, so it renders the same under
Blade's raster path on lavapipe as on a real GPU (no textures to go wrong).

Vehicle frame matches the Blade vehicle rig: X=left, Y=up, Z=forward, origin at
the body-collider center; the wheels sit at y=-0.1 and the ground is y=-0.38.

Usage: python3 scripts/generate-cars.py
"""
from __future__ import annotations

import base64
import json
import math
import random
import struct
from pathlib import Path

DATA = Path(__file__).resolve().parents[1] / "data"
GROUND = -0.38

# ---------------------------------------------------------------------------
# tiny vector / triangle toolkit
# ---------------------------------------------------------------------------

def sub(a, b): return (a[0]-b[0], a[1]-b[1], a[2]-b[2])
def add(a, b): return (a[0]+b[0], a[1]+b[1], a[2]+b[2])
def mul(a, s): return (a[0]*s, a[1]*s, a[2]*s)
def dot(a, b): return a[0]*b[0] + a[1]*b[1] + a[2]*b[2]
def cross(a, b): return (a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0])
def lerp(a, b, t): return a + (b - a) * t
def clamp01(t): return max(0.0, min(1.0, t))
def smooth(a, b, x):
    t = clamp01((x - a) / (b - a))
    return t * t * (3 - 2 * t)

def centroid(tris):
    pts = [p for t in tris for p in t]
    return tuple(sum(p[i] for p in pts) / len(pts) for i in range(3))

def orient(tris, center=None):
    """Wind every triangle counter-clockwise as seen from outside the solid."""
    c = center or centroid(tris)
    out = []
    for a, b, d in tris:
        n = cross(sub(b, a), sub(d, a))
        m = sub(((a[0]+b[0]+d[0])/3, (a[1]+b[1]+d[1])/3, (a[2]+b[2]+d[2])/3), c)
        out.append((a, b, d) if dot(n, m) >= 0 else (a, d, b))
    return out

def orient_dir(tris, direction):
    out = []
    for a, b, d in tris:
        n = cross(sub(b, a), sub(d, a))
        out.append((a, b, d) if dot(n, direction) >= 0 else (a, d, b))
    return out

def quad(a, b, c, d): return [(a, b, c), (a, c, d)]

def grid(fn, us, vs):
    """Triangles of a (len(us)-1) x (len(vs)-1) parametric patch."""
    tris = []
    for i in range(len(us) - 1):
        for j in range(len(vs) - 1):
            tris += quad(fn(us[i], vs[j]), fn(us[i+1], vs[j]), fn(us[i+1], vs[j+1]), fn(us[i], vs[j+1]))
    return tris

def linspace(a, b, n): return [lerp(a, b, i / n) for i in range(n + 1)]

def rot(tris, axis, angle, pivot=(0, 0, 0)):
    """Rotate so that +Z maps toward +Y for axis 'x' (and cyclically for y, z)."""
    c, s = math.cos(angle), math.sin(angle)
    def f(p):
        x, y, z = sub(p, pivot)
        if axis == "x": y, z = y*c + z*s, -y*s + z*c
        elif axis == "y": z, x = z*c + x*s, -z*s + x*c
        else: x, y = x*c + y*s, -x*s + y*c
        return add((x, y, z), pivot)
    return [tuple(f(p) for p in t) for t in tris]

def shift(tris, d): return [tuple(add(p, d) for p in t) for t in tris]
def mirror_x(tris): return [(tuple((-p[0], p[1], p[2]) for p in (t[0], t[2], t[1]))) for t in tris]

def box(cx, cy, cz, sx, sy, sz):
    hx, hy, hz = sx/2, sy/2, sz/2
    pts = [(cx+i*hx, cy+j*hy, cz+k*hz) for i in (-1, 1) for j in (-1, 1) for k in (-1, 1)]
    def idx(i, j, k): return ((i > 0) * 4) + ((j > 0) * 2) + (k > 0)
    faces = []
    for a in range(3):
        for sgn in (-1, 1):
            corners = []
            for u, v in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
                ijk = [0, 0, 0]
                ijk[a] = sgn; ijk[(a+1) % 3] = u; ijk[(a+2) % 3] = v
                corners.append(pts[idx(*ijk)])
            faces += quad(*corners)
    return orient(faces, (cx, cy, cz))

def cyl(axis, center, radius, length, n=14, radius2=None):
    """Cylinder (or cone frustum when radius2 is given) along x, y or z."""
    r2 = radius if radius2 is None else radius2
    def at(t, ang, r):
        a, b = r*math.cos(ang), r*math.sin(ang)
        local = {"x": (t, a, b), "y": (a, t, b), "z": (a, b, t)}[axis]
        return add(center, local)
    tris = []
    for i in range(n):
        a0, a1 = 2*math.pi*i/n, 2*math.pi*(i+1)/n
        p0, p1 = at(-length/2, a0, radius), at(-length/2, a1, radius)
        q0, q1 = at(length/2, a0, r2), at(length/2, a1, r2)
        tris += quad(p0, p1, q1, q0)
        tris += [(at(-length/2, 0, 0), p0, p1), (at(length/2, 0, 0), q0, q1)]
    return orient(tris, center)

def prism_x(profile, x0, x1):
    """Extrude a convex-ish (z, y) profile between two X planes."""
    cz = sum(p[0] for p in profile) / len(profile)
    cy = sum(p[1] for p in profile) / len(profile)
    tris = []
    for x in (x0, x1):
        for i in range(len(profile)):
            a, b = profile[i], profile[(i+1) % len(profile)]
            tris.append(((x, cy, cz), (x, a[1], a[0]), (x, b[1], b[0])))
    for i in range(len(profile)):
        a, b = profile[i], profile[(i+1) % len(profile)]
        tris += quad((x0, a[1], a[0]), (x1, a[1], a[0]), (x1, b[1], b[0]), (x0, b[1], b[0]))
    return orient(tris, ((x0+x1)/2, cy, cz))

def pyramid(base_center, half, height):
    bx, by, bz = base_center
    apex = (bx, by+height, bz)
    c = [(bx-half, by, bz-half), (bx+half, by, bz-half), (bx+half, by, bz+half), (bx-half, by, bz+half)]
    tris = quad(*c) + [(c[i], c[(i+1) % 4], apex) for i in range(4)]
    return orient(tris, (bx, by+height/3, bz))

# ---------------------------------------------------------------------------
# lofted hulls: sections are (z, y_bottom, y_top, half_width_bottom, half_width_top)
# ---------------------------------------------------------------------------

def resample(secs, step):
    out = [secs[0]]
    for a, b in zip(secs, secs[1:]):
        n = max(1, math.ceil((b[0] - a[0]) / step))
        for i in range(1, n + 1):
            t = i / n
            out.append(tuple(lerp(a[k], b[k], t) for k in range(5)))
    return out

def loft(secs, step=0.3, nx=3, ny=2):
    secs = resample(secs, step)
    tris = []
    for a, b in zip(secs, secs[1:]):
        def corner(s, side, top): return (side * (s[4] if top else s[3]), s[2] if top else s[1], s[0])
        tris += grid(lambda u, v: (u, lerp(a[2], b[2], v), lerp(a[0], b[0], v)) if False else
                     (lerp(-lerp(a[4], b[4], v), lerp(a[4], b[4], v), u), lerp(a[2], b[2], v), lerp(a[0], b[0], v)),
                     linspace(0, 1, nx), [0, 1])
        tris += grid(lambda u, v: (lerp(-lerp(a[3], b[3], v), lerp(a[3], b[3], v), u), lerp(a[1], b[1], v), lerp(a[0], b[0], v)),
                     linspace(0, 1, nx), [0, 1])
        for side in (-1, 1):
            tris += grid(lambda u, v: (side * lerp(lerp(a[3], a[4], u), lerp(b[3], b[4], u), v),
                                       lerp(lerp(a[1], a[2], u), lerp(b[1], b[2], u), v), lerp(a[0], b[0], v)),
                         linspace(0, 1, ny), [0, 1])
    for s in (secs[0], secs[-1]):
        tris += grid(lambda u, v: (lerp(-lerp(s[3], s[4], v), lerp(s[3], s[4], v), u), lerp(s[1], s[2], v), s[0]),
                     linspace(0, 1, nx), linspace(0, 1, ny))
    zs = [s[0] for s in secs]
    center = (0, sum(s[1] + s[2] for s in secs) / (2*len(secs)), (zs[0] + zs[-1]) / 2)
    return orient(tris, center)

def hull_at(secs, z, y):
    """Outer half-width of a loft at (z, y)."""
    z = max(secs[0][0], min(secs[-1][0], z))
    for a, b in zip(secs, secs[1:]):
        if z <= b[0] or b is secs[-1]:
            t = clamp01((z - a[0]) / ((b[0] - a[0]) or 1))
            yb, yt = lerp(a[1], b[1], t), lerp(a[2], b[2], t)
            wb, wt = lerp(a[3], b[3], t), lerp(a[4], b[4], t)
            return lerp(wb, wt, clamp01((y - yb) / ((yt - yb) or 1)))
    return secs[-1][3]

def hull_top(secs, z):
    z = max(secs[0][0], min(secs[-1][0], z))
    for a, b in zip(secs, secs[1:]):
        if z <= b[0]:
            return lerp(a[2], b[2], clamp01((z - a[0]) / ((b[0] - a[0]) or 1)))
    return secs[-1][2]

def side_decal(secs, side, z0, z1, y0, y1, off=0.006, step=0.18):
    nz = max(1, math.ceil(abs(z1 - z0) / step))
    ny = max(1, math.ceil(abs(y1 - y0) / step))
    tris = grid(lambda z, y: (side * (hull_at(secs, z, y) + off), y, z), linspace(z0, z1, nz), linspace(y0, y1, ny))
    return orient_dir(tris, (side, 0, 0))

def top_decal(secs, x0, x1, z0, z1, off=0.006, step=0.18):
    nz = max(1, math.ceil(abs(z1 - z0) / step))
    nx = max(1, math.ceil(abs(x1 - x0) / step))
    tris = grid(lambda x, z: (x, hull_top(secs, z) + off, z), linspace(x0, x1, nx), linspace(z0, z1, nz))
    return orient_dir(tris, (0, 1, 0))

# ---------------------------------------------------------------------------
# blocky numerals for the livery (a plain seven-segment layout, our own glyphs)
# ---------------------------------------------------------------------------

SEGMENTS = {
    "0": "abcdef", "1": "bc", "2": "abdeg", "3": "abcdg", "4": "bcfg",
    "5": "acdfg", "6": "acdefg", "7": "abc", "8": "abcdefg", "9": "abcdfg",
}

def number_tris(text, origin, au, av, an, w, h, t, thick):
    """Decal numerals on a plane; origin is the text center on the surface."""
    gap = w * 0.35
    total = len(text) * w + (len(text) - 1) * gap
    tris = []
    for n, ch in enumerate(text):
        u0 = -total / 2 + n * (w + gap)
        segs = {
            "a": (t, w-t, h-t, h), "d": (t, w-t, 0, t), "g": (t, w-t, h/2-t/2, h/2+t/2),
            "f": (0, t, h/2, h), "b": (w-t, w, h/2, h), "e": (0, t, 0, h/2), "c": (w-t, w, 0, h/2),
        }
        for key in SEGMENTS[ch]:
            ua, ub, va, vb = segs[key]
            uc, vc = u0 + (ua + ub) / 2, -h / 2 + (va + vb) / 2
            du, dv = ub - ua, vb - va
            center = add(origin, add(add(mul(au, uc), mul(av, vc)), mul(an, thick / 2)))
            size = tuple(abs(au[i])*du + abs(av[i])*dv + abs(an[i])*thick for i in range(3))
            tris += box(*center, *size)
    return tris

# ---------------------------------------------------------------------------
# palettes
# ---------------------------------------------------------------------------

TEAMS = {
    # name: (paint, accent stripe, trim, numerals, number of the car)
    "blue": dict(paint=(0.02, 0.17, 0.90), accent=(1.0, 0.72, 0.02), trim=(0.85, 0.9, 1.0), number=(1.0, 1.0, 1.0), digits="07"),
    "red": dict(paint=(1.0, 0.05, 0.02), accent=(0.03, 0.03, 0.04), trim=(0.95, 0.9, 0.78), number=(1.0, 0.85, 0.08), digits="13"),
}

def burnt(c, k=0.07):
    return tuple(0.035 + v * k for v in c)

def palette(team, state):
    t = TEAMS[team]
    paint, accent, trim = t["paint"], t["accent"], t["trim"]
    if state == "dented":
        paint = tuple(v * 0.5 for v in paint)
    if state == "wrecked":
        paint, accent, trim = burnt(paint), burnt(accent, 0.05), burnt(trim, 0.06)
    live = state != "wrecked"
    return {
        "paint": dict(color=paint, metal=0.35, rough=0.5),
        "accent": dict(color=accent, metal=0.2, rough=0.55),
        "trim": dict(color=trim, metal=0.2, rough=0.55),
        "number": dict(color=t["number"] if state != "wrecked" else burnt(t["number"], 0.2), metal=0.0, rough=0.7),
        "steel": dict(color=(0.38, 0.40, 0.44) if live else (0.12, 0.12, 0.13), metal=0.8, rough=0.4),
        "dark": dict(color=(0.07, 0.075, 0.09), metal=0.6, rough=0.5),
        "glass": dict(color=(0.12, 0.30, 0.44) if live else (0.02, 0.025, 0.03), metal=0.6, rough=0.12),
        "headlight": dict(color=(1.0, 0.92, 0.55), emissive=(1.0, 0.85, 0.35) if live else (0, 0, 0), metal=0.0, rough=0.2),
        "taillight": dict(color=(0.9, 0.05, 0.03), emissive=(0.8, 0.04, 0.02) if live else (0, 0, 0), metal=0.0, rough=0.3),
        "primer": dict(color=(0.30, 0.29, 0.27), metal=0.1, rough=0.9),
        "scuff": dict(color=(0.045, 0.04, 0.04), metal=0.0, rough=0.9),
        "ember": dict(color=(1.0, 0.35, 0.05), emissive=(1.2, 0.3, 0.02), metal=0.0, rough=0.9),
        "flame": dict(color=(1.0, 0.45, 0.05), emissive=(1.7, 0.4, 0.02), metal=0.0, rough=0.9),
        "soot": dict(color=(0.02, 0.02, 0.022), metal=0.0, rough=1.0),
        "tire": dict(color=(0.025, 0.025, 0.03), metal=0.0, rough=0.9),
        "rim": dict(color=(0.55, 0.57, 0.62), metal=0.9, rough=0.3),
        "hub": dict(color=accent, metal=0.3, rough=0.4),
    }

# ---------------------------------------------------------------------------
# damage deformation (applied to every body vertex after assembly)
# ---------------------------------------------------------------------------

def deform_fn(state, kind):
    if state == "clean":
        return lambda p: p
    k = 3.0 if state == "dented" else 3.6
    side_y = 0.1 if kind == "muscle" else 0.3
    roof_y = 0.5 if kind == "muscle" else 0.7
    def f(p):
        x, y, z = p
        s = smooth(0.35, 1.4, z)
        dz = -0.09 * k * s * (1 + 0.6 * math.sin(6 * x + 1.3))
        dy = -0.03 * k * s * (1 + math.sin(5 * x + 0.5)) - (0.02 * k * s * math.sin(14 * x + 9 * z) if k > 1.5 else 0)
        x *= 1 - 0.05 * k * s
        d1 = math.exp(-(((z + 0.25) / 0.35) ** 2 + ((y - side_y) / 0.28) ** 2))
        d2 = math.exp(-(((z + 0.95) / 0.3) ** 2 + ((y - side_y) / 0.25) ** 2))
        if x > 0.2: x -= 0.05 * k * d1
        if x < -0.2: x += 0.05 * k * d2
        roof = math.exp(-(((z + 0.25) / 0.5) ** 2)) * smooth(roof_y, roof_y + 0.25, y)
        y -= 0.035 * k * roof
        x += 0.012 * k * math.sin(3 * z + 0.4)
        return (x, y + dy, z + dz)
    return f

# ---------------------------------------------------------------------------
# models
# ---------------------------------------------------------------------------

class Model:
    def __init__(self, palette_):
        self.palette = palette_
        self.parts = {}      # material -> triangles (deformed)
        self.deform = lambda p: p

    def body(self, mat, tris):
        self.parts.setdefault(mat, []).extend(tuple(self.deform(p) for p in t) for t in tris)

    def loose(self, mat, tris):
        self.parts.setdefault(mat, []).extend(tris)

def scuffs(m, rng, count, secs, z_range, y_range, side_prob=0.5):
    for _ in range(count):
        side = rng.choice((-1, 1))
        z = rng.uniform(*z_range)
        y = rng.uniform(*y_range)
        dz, dy = rng.uniform(0.15, 0.4), rng.uniform(0.06, 0.16)
        m.body("scuff", side_decal(secs, side, z, z + dz, y, y + dy, off=0.009, step=0.14))

def muscle(m: Model, team: str, state: str, rng):
    t = TEAMS[team]
    wrecked, dented = state == "wrecked", state != "clean"
    tub = [(-1.32, -0.08, 0.26, 0.50, 0.48), (-1.2, -0.16, 0.30, 0.56, 0.54), (-0.4, -0.16, 0.32, 0.58, 0.56), (0.35, -0.16, 0.32, 0.58, 0.56)]
    nose = [(0.35, -0.16, 0.10, 0.58, 0.58), (1.0, -0.16, 0.08, 0.57, 0.56), (1.32, -0.10, 0.04, 0.52, 0.50)]
    hood = [(0.3, 0.10, 0.30, 0.58, 0.52), (0.8, 0.10, 0.27, 0.57, 0.50), (1.28, 0.04, 0.14, 0.52, 0.40)]
    glass = [(-0.85, 0.30, 0.40, 0.54, 0.44), (-0.6, 0.30, 0.66, 0.56, 0.45), (0.0, 0.30, 0.66, 0.56, 0.45), (0.45, 0.30, 0.34, 0.56, 0.50)]
    roof = [(-0.62, 0.655, 0.705, 0.46, 0.44), (0.02, 0.655, 0.705, 0.46, 0.44)]
    m.body("paint", loft(tub))
    m.body("paint", loft(nose))
    m.body("dark", loft([(0.3, 0.02, 0.12, 0.5, 0.5), (1.2, 0.02, 0.12, 0.48, 0.46)]))  # engine bay
    m.body("glass", loft(glass, step=0.25))
    m.body("paint", loft(roof))
    for sx in (-1, 1):  # pillars
        m.body("paint", box(sx * 0.565, 0.48, -0.3, 0.05, 0.38, 0.07))
        m.body("paint", box(sx * 0.565, 0.47, -0.78, 0.05, 0.3, 0.14))
    # hood: flipped open and charred when wrecked
    hood_tris = loft(hood, step=0.25)
    if wrecked:
        hood_tris = rot(hood_tris, "x", math.radians(48), (0, 0.10, 0.30))
        hood_tris = rot(hood_tris, "z", math.radians(7), (0, 0.4, 0.5))
    m.body("paint", hood_tris)
    # fenders over the (outboard) wheels
    for sx in (-1, 1):
        for wz in (0.7, -0.8):
            if wrecked and sx == 1 and wz > 0:
                continue  # torn off
            m.body("paint", box(sx * 0.64, 0.235, wz, 0.30, 0.06, 0.66))
            m.body("paint", box(sx * 0.77, 0.14, wz, 0.05, 0.22, 0.66))
    # bumpers, grille and skid plates
    if state == "dented":
        # bumper sagging on one side, grille gone
        m.body("steel", rot(box(-0.2, -0.1, 1.33, 0.85, 0.20, 0.14), "z", math.radians(-7), (-0.2, -0.1, 1.33)))
    elif not wrecked:
        m.body("steel", box(0, -0.08, 1.33, 1.26, 0.20, 0.14))
        m.body("dark", box(0, 0.0, 1.405, 0.7, 0.07, 0.03))
    else:
        m.loose("steel", rot(shift(box(0, -0.30, 1.9, 1.2, 0.2, 0.14), (0.15, 0, 0)), "y", math.radians(35), (0.15, -0.3, 1.9)))
        m.body("steel", box(-0.4, -0.12, 1.12, 0.4, 0.14, 0.12))
    m.body("steel", box(0, -0.10, -1.35, 1.2, 0.18, 0.12))
    m.body("dark", box(0, -0.22, 0.0, 1.0, 0.04, 2.5))  # under-tray
    # side armor skirts + exhausts
    for sx in (-1, 1):
        if state == "dented" and sx == 1:
            continue  # skirt ripped off
        m.body("steel", box(sx * 0.605, -0.12, -0.05, 0.05, 0.14, 0.95))
        m.body("dark", box(sx * 0.63, -0.04, -0.05, 0.03, 0.05, 0.85))
        m.body("steel", cyl("z", (sx * 0.62, -0.20, -0.1), 0.045, 0.9, 8))
    # lights
    for sx in (-1, 1):
        dead = wrecked or (dented and sx == 1)
        m.body("dark" if dead else "headlight", box(sx * 0.36, 0.09, 1.285, 0.2, 0.08, 0.04))
        m.body("taillight", box(sx * 0.36, 0.14, -1.325, 0.22, 0.1, 0.03))
        m.body("headlight", box(sx * 0.45, -0.1, 1.405, 0.1, 0.05, 0.02)) if not wrecked else None
    # rear wing
    for sx in (-1, 1):
        if not (wrecked and sx == 1):
            m.body("dark", box(sx * 0.4, 0.40, -1.12, 0.05, 0.22, 0.08))
        if not (state == "dented" and sx == -1):
            m.body("accent", box(sx * 0.62, 0.52, -1.15, 0.04, 0.12, 0.34))
    wing = box(0, 0.52, -1.15, 1.2, 0.04, 0.32)
    m.body("trim", rot(wing, "z", math.radians(14), (0.4, 0.52, -1.15)) if wrecked else wing)
    # roof turret: pivot, body and twin barrels
    m.body("dark", box(0, 0.745, -0.3, 0.36, 0.08, 0.36))
    m.body("paint", box(0, 0.84, -0.3, 0.28, 0.12, 0.30))
    for sx in (-1, 1):
        barrel = cyl("z", (sx * 0.09, 0.86, 0.12), 0.045, 0.85, 8)
        if (wrecked or state == "dented") and sx == 1:
            barrel = rot(barrel, "x", math.radians(-25 if wrecked else -12), (sx * 0.09, 0.86, -0.3))
        m.body("dark", barrel)
        if not (state == "dented" and sx == 1):
            m.body("steel", cyl("z", (sx * 0.09, 0.86, 0.56), 0.06, 0.08, 8))
    # livery: twin stripes on hood/roof/trunk, door stripe band and numerals
    m.body("accent", top_decal(tub, 0.20, 0.30, -1.30, -0.64))
    m.body("accent", top_decal(tub, -0.30, -0.20, -1.30, -0.64))
    m.body("accent", top_decal(roof, 0.20, 0.30, -0.62, 0.02, off=0.006))
    m.body("accent", top_decal(roof, -0.30, -0.20, -0.62, 0.02, off=0.006))
    for sx in (-1, 1):
        m.body("accent", top_decal(hood, sx * 0.20, sx * 0.30, 0.34, 1.26))
        m.body("accent", side_decal(tub, sx, -1.05, 0.30, 0.19, 0.26))
        m.body("trim", side_decal(tub, sx, -1.05, 0.30, 0.10, 0.14))
    # door numerals + hood numerals
    nz = number_tris(t["digits"], (0, 0, 0), (0, 0, -1), (0, 1, 0), (1, 0, 0), 0.13, 0.26, 0.04, 0.012)
    m.body("number", shift(nz, (hull_at(tub, -0.35, 0.1) + 0.012, 0.0, -0.35)))
    m.body("number", shift(mirror_x_digits(t["digits"], (0, 0, 1), (0, 1, 0), (-1, 0, 0), 0.13, 0.26, 0.04, 0.012), (-hull_at(tub, -0.35, 0.1) - 0.012, 0.0, -0.35)))
    hz = 0.80
    slope = math.atan2(hull_top(hood, hz + 0.1) - hull_top(hood, hz - 0.1), 0.2)
    hn = number_tris(t["digits"], (0, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 1, 0), 0.12, 0.32, 0.04, 0.01)
    hn = shift(rot(hn, "x", slope), (0, hull_top(hood, hz) + 0.012, hz))
    if wrecked: hn = []
    m.body("number", hn)
    # headlight bar + wreck extras
    if wrecked:
        m.body("ember", box(0, 0.07, 0.8, 0.5, 0.06, 0.6))
        m.body("flame", pyramid((0.0, 0.1, 0.85), 0.16, 0.5))
        m.body("flame", pyramid((0.22, 0.1, 1.05), 0.10, 0.3))
        m.body("flame", pyramid((-0.2, 0.1, 0.65), 0.09, 0.28))
    if dented:
        scuffs(m, rng, 18 if state == "dented" else 28, tub, (-1.1, 0.25), (-0.12, 0.24))
        if state == "dented":
            m.body("scuff", top_decal(hood, -0.1, 0.1, 0.4, 1.0, off=0.014))
            # mismatched grey replacement panels read at play distance
            m.body("primer", top_decal(hood, -0.48, -0.04, 0.45, 1.15, off=0.02))
            m.body("primer", side_decal(tub, 1, -0.75, -0.05, -0.12, 0.26, off=0.016))
            m.body("primer", side_decal(tub, -1, 0.0, 0.34, -0.12, 0.28, off=0.016))
        else:
            for sx in (-1, 1):
                m.body("soot", side_decal(tub, sx, -1.2, 0.3, 0.0, 0.3, off=0.013, step=0.2))
            m.body("soot", top_decal(roof, -0.4, 0.4, -0.6, 0.0, off=0.012))
            m.body("soot", top_decal(nose, -0.55, 0.55, 0.36, 1.25, off=0.012))
            m.body("soot", top_decal(tub, -0.5, 0.5, -0.1, 0.34, off=0.012))
            for sx in (-1, 1):  # blackened arches and fender tops
                for wz in (0.7, -0.8):
                    if not (sx == 1 and wz > 0):
                        m.body("soot", box(sx * 0.64, 0.268, wz, 0.27, 0.012, 0.6))
                m.body("soot", side_decal(nose, sx, 0.4, 1.25, -0.12, 0.08, off=0.012, step=0.2))

def mirror_x_digits(text, au, av, an, w, h, t, thick):
    return number_tris(text, (0, 0, 0), au, av, an, w, h, t, thick)

def van(m: Model, team: str, state: str, rng):
    t = TEAMS[team]
    wrecked, dented = state == "wrecked", state != "clean"
    cargo = [(-1.32, -0.08, 0.76, 0.54, 0.54), (-1.2, -0.16, 0.78, 0.58, 0.58), (0.12, -0.16, 0.78, 0.58, 0.58)]
    cab = [(0.12, -0.16, 0.42, 0.58, 0.58), (0.95, -0.16, 0.40, 0.58, 0.57)]
    glass = [(0.14, 0.42, 0.74, 0.55, 0.5), (0.62, 0.42, 0.74, 0.55, 0.5), (0.95, 0.42, 0.46, 0.55, 0.5)]
    roofc = [(0.14, 0.735, 0.79, 0.5, 0.49), (0.62, 0.735, 0.79, 0.5, 0.49)]
    nose = [(0.95, -0.16, 0.06, 0.58, 0.57), (1.32, -0.12, 0.04, 0.54, 0.52)]
    hood = [(0.92, 0.06, 0.26, 0.58, 0.54), (1.28, 0.04, 0.18, 0.54, 0.46)]
    m.body("paint", loft(cargo))
    m.body("paint", loft(cab))
    m.body("paint", loft(nose))
    m.body("glass", loft(glass, step=0.25))
    m.body("paint", loft(roofc))
    m.body("dark", loft([(0.9, 0.0, 0.1, 0.5, 0.5), (1.25, 0.0, 0.1, 0.48, 0.46)]))
    hood_tris = loft(hood, step=0.2)
    if wrecked:
        hood_tris = rot(hood_tris, "x", math.radians(42), (0, 0.06, 0.92))
        hood_tris = rot(hood_tris, "z", math.radians(-9), (0, 0.4, 1.0))
    m.body("paint", hood_tris)
    m.body("dark", box(0, 0.02, 0.0, 1.0, 0.04, 2.5))
    # fenders
    for sx in (-1, 1):
        for wz in (0.7, -0.8):
            if wrecked and sx == -1 and wz < 0:
                continue
            m.body("paint", box(sx * 0.64, 0.235, wz, 0.30, 0.06, 0.66))
            m.body("paint", box(sx * 0.77, 0.14, wz, 0.05, 0.22, 0.66))
    # armor: cargo side plates, roof plates, cab cage, plow and bumper
    for sx in (-1, 1):
        if not (wrecked and sx == 1):
            m.body("dark", box(sx * 0.605, 0.32, -0.55, 0.05, 0.50, 1.2))
        m.body("steel", box(sx * 0.60, 0.1, 0.55, 0.04, 0.12, 0.7))
        if not (state == "dented" and sx == -1):
            m.body("dark", box(sx * 0.31, 0.805, -0.65, 0.42, 0.04, 1.15))  # roof plates
        m.body("steel", box(sx * 0.595, 0.58, 0.45, 0.03, 0.2, 0.22))  # side window bars
        if not (state == "dented" and sx == 1):
            m.body("steel", cyl("y", (sx * 0.52, 0.5, 0.02), 0.045, 0.95, 8))  # exhaust stacks
        m.body("steel", box(sx * 0.58, 0.60, -0.0, 0.05, 0.08, 0.08))
    if state == "dented":
        m.body("steel", rot(prism_x([(1.30, -0.30), (1.30, 0.08), (1.52, -0.30)], -0.58, 0.2), "z", math.radians(8), (0, -0.1, 1.3)))
    elif not wrecked:
        m.body("steel", prism_x([(1.30, -0.30), (1.30, 0.08), (1.52, -0.30)], -0.58, 0.58))
    if not wrecked and state != "dented":
        for sx in (-1, 0, 1):
            m.body("steel", box(sx * 0.35, 0.0, 1.38, 0.06, 0.18, 0.04))
        m.body("dark", box(0, 0.12, 1.31, 0.9, 0.05, 0.05))
    else:
        m.loose("steel", rot(prism_x([(2.0, -0.30), (2.0, 0.08), (2.22, -0.30)], -0.4, 0.4), "y", math.radians(-28), (0, 0, 2.0)))
        m.body("steel", box(-0.3, -0.1, 1.15, 0.5, 0.2, 0.15))
    m.body("steel", box(0, -0.10, -1.35, 1.2, 0.18, 0.12))
    m.body("dark", box(-0.27, 0.35, -1.325, 0.01, 0.9, 0.03))
    m.body("dark", box(0.0, 0.35, -1.33, 0.02, 0.9, 0.03))
    for sx in (-1, 1):
        dead = wrecked or (dented and sx == -1)
        m.body("dark" if dead else "headlight", box(sx * 0.36, 0.13, 1.285, 0.18, 0.1, 0.04))
        m.body("taillight", box(sx * 0.4, 0.5, -1.325, 0.14, 0.26, 0.03))
    # roof light bar + heavy turret with a long twin cannon
    m.body("dark", box(0, 0.83, 0.5, 0.72, 0.05, 0.12))
    m.body("headlight" if not wrecked else "dark", box(-0.22, 0.87, 0.5, 0.2, 0.04, 0.1))
    m.body("accent", box(0.22, 0.87, 0.5, 0.2, 0.04, 0.1))
    m.body("dark", box(0, 0.86, -0.05, 0.4, 0.08, 0.4))
    m.body("paint", box(0, 0.96, -0.05, 0.32, 0.14, 0.34))
    for sx in (-1, 1):
        barrel = cyl("z", (sx * 0.1, 0.98, 0.62), 0.05, 1.3, 8)
        if wrecked and sx == -1:
            barrel = rot(barrel, "x", math.radians(-22), (sx * 0.1, 0.98, -0.05))
        m.body("dark", barrel)
        m.body("steel", cyl("z", (sx * 0.1, 0.98, 1.29), 0.07, 0.1, 8))
    # livery: hazard chevron band along the cargo, cab stripe, big numerals
    band = [(-1.15 + i * 0.22) for i in range(5)]
    for sx in (-1, 1):
        m.body("accent", side_decal(cargo, sx, -1.2, 0.1, 0.70, 0.76, off=0.008))
        for z0 in band:
            tri = quad((sx * (hull_at(cargo, z0, 0.64) + 0.01), 0.62, z0), (sx * (hull_at(cargo, z0 + 0.12, 0.64) + 0.01), 0.62, z0 + 0.12),
                       (sx * (hull_at(cargo, z0 + 0.22, 0.64) + 0.01), 0.68, z0 + 0.22), (sx * (hull_at(cargo, z0 + 0.1, 0.64) + 0.01), 0.68, z0 + 0.1))
            m.body("accent", orient_dir(tri, (sx, 0, 0)))
        m.body("trim", side_decal(cab, sx, 0.14, 0.9, 0.14, 0.2, off=0.008))
        m.body("accent", side_decal(cab, sx, 0.14, 0.9, 0.24, 0.28, off=0.008))
    big = number_tris(t["digits"], (0, 0, 0), (0, 0, -1), (0, 1, 0), (1, 0, 0), 0.2, 0.36, 0.06, 0.012)
    m.body("number", shift(big, (hull_at(cargo, -0.55, 0.3) + 0.032, 0.32, -0.55)))
    big2 = number_tris(t["digits"], (0, 0, 0), (0, 0, 1), (0, 1, 0), (-1, 0, 0), 0.2, 0.36, 0.06, 0.012)
    m.body("number", shift(big2, (-hull_at(cargo, -0.55, 0.3) - 0.032, 0.32, -0.55)))
    roofn = number_tris(t["digits"], (0, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 1, 0), 0.14, 0.4, 0.045, 0.012)
    if not wrecked:
        m.body("number", shift(roofn, (0.0, 0.826, -0.65)))
    m.body("accent", top_decal(cargo, -0.2, -0.12, -1.3, -0.9, off=0.04))
    m.body("accent", top_decal(cargo, 0.12, 0.2, -1.3, -0.9, off=0.04))
    if wrecked:
        m.body("ember", box(0, 0.05, 1.1, 0.5, 0.06, 0.5))
        m.body("flame", pyramid((0.0, 0.1, 1.1), 0.16, 0.5))
        m.body("flame", pyramid((0.2, 0.1, 0.95), 0.10, 0.3))
        m.body("flame", pyramid((-0.18, 0.1, 1.2), 0.09, 0.26))
    if dented:
        scuffs(m, rng, 18 if state == "dented" else 28, cargo, (-1.1, -0.1), (-0.05, 0.7))
        if state == "dented":
            m.body("primer", side_decal(cargo, 1, -0.9, -0.2, 0.1, 0.7, off=0.07))
            m.body("primer", side_decal(cab, -1, 0.2, 0.8, -0.1, 0.38, off=0.016))
            m.body("primer", top_decal(hood, -0.3, 0.3, 0.95, 1.25, off=0.02))
        if state == "wrecked":
            for sx in (-1, 1):
                m.body("soot", side_decal(cargo, sx, -1.2, 0.1, 0.0, 0.5, off=0.058, step=0.25))
            m.body("soot", top_decal(roofc, -0.4, 0.4, 0.2, 0.6, off=0.012))
            m.body("soot", top_decal(cab, -0.55, 0.55, 0.14, 0.94, off=0.012))
            m.body("soot", top_decal(nose, -0.55, 0.55, 0.96, 1.3, off=0.012))
            for sx in (-1, 1):
                for wz in (0.7, -0.8):
                    if not (sx == -1 and wz < 0):
                        m.body("soot", box(sx * 0.64, 0.268, wz, 0.27, 0.012, 0.6))
                m.body("soot", side_decal(cab, sx, 0.14, 0.94, -0.12, 0.3, off=0.012, step=0.2))

def scatter_debris(m: Model, rng):
    for _ in range(9):
        x, z = rng.uniform(-1.4, 1.4), rng.uniform(-2.0, 2.2)
        s = rng.uniform(0.06, 0.2)
        piece = box(x, GROUND + 0.03, z, s * 1.6, 0.04, s)
        piece = rot(piece, "y", rng.uniform(0, 3), (x, GROUND, z))
        m.loose(rng.choice(("steel", "scuff", "dark")), piece)

def car(kind, team, state):
    m = Model(palette(team, state))
    m.deform = deform_fn(state, kind)
    rng = random.Random(f"{kind}-{team}-{state}")
    {"muscle": muscle, "van": van}[kind](m, team, state, rng)
    if state == "wrecked":
        scatter_debris(m, rng)
    return m

def wheel():
    m = Model(palette("blue", "clean"))
    r, w = 0.28, 0.26
    m.loose("tire", cyl("x", (0, 0, 0), r, w, 18))
    for i in range(18):  # tread lugs
        a = 2 * math.pi * (i + 0.5) / 18
        lug = rot(box(0, r + 0.004, 0, w * 0.92, 0.024, 0.06), "x", a)
        m.loose("tire", lug)
    m.loose("rim", cyl("x", (0, 0, 0), 0.18, w + 0.04, 14))
    m.loose("tire", cyl("x", (0, 0, 0), 0.12, w + 0.05, 14))
    for sgn in (-1, 1):
        m.loose("hub", cyl("x", (sgn * (w / 2 + 0.03), 0, 0), 0.075, 0.03, 10))
        for i in range(4):
            spoke = rot(box(sgn * (w / 2 + 0.025), 0, 0, 0.025, 0.34, 0.05), "x", i * math.pi / 4)
            m.loose("rim", spoke)
    return m

# ---------------------------------------------------------------------------
# glTF writer (indexed; identical position+normal vertices are shared)
# ---------------------------------------------------------------------------

def write(model: Model, dest: Path, name: str):
    data = bytearray()
    doc = dict(asset=dict(version="2.0", generator="Screech cars"), scene=0, scenes=[dict(nodes=[0])],
               nodes=[dict(mesh=0, name=name)], meshes=[dict(name=name, primitives=[])],
               buffers=[], bufferViews=[], accessors=[], materials=[])

    def accessor(values, packing, kind, ctype, bounds=False):
        while len(data) % 4:
            data.append(0)
        start = len(data)
        for value in values:
            data.extend(struct.pack("<" + packing, *value))
        doc["bufferViews"].append(dict(buffer=0, byteOffset=start, byteLength=len(data) - start))
        item = dict(bufferView=len(doc["bufferViews"]) - 1, componentType=ctype, count=len(values), type=kind)
        if bounds:
            item.update(min=[min(c) for c in zip(*values)], max=[max(c) for c in zip(*values)])
        doc["accessors"].append(item)
        return len(doc["accessors"]) - 1

    total = 0
    for matname, tris in model.parts.items():
        spec = model.palette[matname]
        pos, nrm, uvs, idx, seen = [], [], [], [], {}
        for a, b, c in tris:
            n = cross(sub(b, a), sub(c, a))
            ln = math.sqrt(dot(n, n))
            if ln < 1e-9:
                continue
            n = (n[0] / ln, n[1] / ln, n[2] / ln)
            for p in (a, b, c):
                key = (round(p[0], 4), round(p[1], 4), round(p[2], 4), round(n[0], 2), round(n[1], 2), round(n[2], 2))
                if key not in seen:
                    seen[key] = len(pos)
                    pos.append(key[:3])
                    nrm.append((round(n[0], 3), round(n[1], 3), round(n[2], 3)))
                    uvs.append((0.0, 0.0))
                idx.append((seen[key],))
        assert len(pos) < 65535, (name, matname, len(pos))
        total += len(idx) // 3
        doc["materials"].append(dict(name=matname, emissiveFactor=list(spec.get("emissive", (0, 0, 0))),
            pbrMetallicRoughness=dict(baseColorFactor=list(spec["color"]) + [1.0], metallicFactor=spec["metal"], roughnessFactor=spec["rough"])))
        doc["meshes"][0]["primitives"].append(dict(material=len(doc["materials"]) - 1,
            indices=accessor(idx, "H", "SCALAR", 5123),
            attributes=dict(POSITION=accessor(pos, "3f", "VEC3", 5126, True), NORMAL=accessor(nrm, "3f", "VEC3", 5126),
                            TEXCOORD_0=accessor(uvs, "2f", "VEC2", 5126))))
    doc["buffers"].append(dict(byteLength=len(data), uri="data:application/octet-stream;base64," + base64.b64encode(data).decode("ascii")))
    dest.write_text(json.dumps(doc, separators=(",", ":")) + "\n")
    return total

def main():
    total = write(wheel(), DATA / "car-wheel.gltf", "wheel")
    print("car-wheel.gltf", total, "tris")
    for kind in ("muscle", "van"):
        for team in TEAMS:
            for state in ("clean", "dented", "wrecked"):
                name = f"car-{kind}-{team}-{state}"
                tris = write(car(kind, team, state), DATA / f"{name}.gltf", name)
                print(f"{name}.gltf", tris, "tris", (DATA / f"{name}.gltf").stat().st_size // 1024, "KB")

if __name__ == "__main__":
    main()
