#!/usr/bin/env python3
"""Generate Screech's original city blocks, street furniture and lamp list.

Writes data/city-buildings.glb (modular buildings that line the arena edge),
data/city-street.gltf (sidewalks, curbs, lamps, props), data/city-lamps.ron
(lamp-head positions, used for the runtime lamp lights) and refreshes the
generated prop colliders between the city-colliders markers in data/level.ron.

Everything is built from boxes and prisms with our own layouts, palettes, shop
names and a 3x5 block font. No imported artwork, no real brands, and nothing
modelled on any game's buildings. Geometry is authored per street side in a
local frame (u along the street, y up, v away from the arena, facade plane at
v=0) and rotated to the four sides. Local y=0 is the plaza surface.
"""
from __future__ import annotations

import base64
import json
import math
import random
import re
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / "data"
ARENA = 20.0  # half extent of the drivable plaza; facades sit on this line
GROUND_Y = 1.02  # world height of the plaza surface (level.ron visual offset)
ROW_DEPTH = 7.5
FLOOR0 = 3.4  # shopfront storey
FASCIA = 1.2  # sign band above the shopfront
FLOOR = 2.7  # upper storeys


def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def sub(a, b):
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def unit(a):
    n = math.sqrt(dot(a, a)) or 1.0
    return (a[0] / n, a[1] / n, a[2] / n)


class Frame:
    """Local (u, y, v) to world. v points away from the arena; it is a proper rotation."""

    def __init__(self, name, e_v):
        self.name = name
        self.e_v = e_v
        self.e_u = cross((0, 1, 0), e_v)
        self.o = (e_v[0] * ARENA, 0.0, e_v[2] * ARENA)

    def p(self, u, y, v):
        return (
            self.o[0] + u * self.e_u[0] + v * self.e_v[0],
            y,
            self.o[2] + u * self.e_u[2] + v * self.e_v[2],
        )

    def d(self, u, y, v):
        return (u * self.e_u[0] + v * self.e_v[0], y, u * self.e_u[2] + v * self.e_v[2])


FRAMES = {
    "-z": Frame("-z", (0, 0, -1)),
    "+z": Frame("+z", (0, 0, 1)),
    "+x": Frame("+x", (1, 0, 0)),
    "-x": Frame("-x", (-1, 0, 0)),
}

# 3x5 block font: our own glyphs, three columns, five rows, '1' is lit.
FONT = {
    "A": "010101111101101", "B": "110101110101110", "C": "011100100100011",
    "D": "110101101101110", "E": "111100110100111", "F": "111100110100100",
    "G": "011100101101011", "H": "101101111101101", "I": "111010010010111",
    "J": "001001001101010", "K": "101101110101101", "L": "100100100100111",
    "M": "101111111101101", "N": "110101101101101", "O": "010101101101010",
    "P": "110101110100100", "Q": "010101101011001", "R": "110101110101101",
    "S": "011100010001110", "T": "111010010010010", "U": "101101101101111",
    "V": "101101101101010", "W": "101101101111101", "X": "101101010101101",
    "Y": "101101010010010", "Z": "111001010100111", "2": "110001010100111",
    "4": "101101111001001",
}


class Scene:
    """Per-material mesh accumulator with flat-shaded boxes and prisms."""

    def __init__(self, generator):
        self.generator = generator
        self.skip_bottom_faces = False
        self.mats = {}
        self.frame = None
        self.colliders = []  # world cuboids (cx, cy, cz, hx, hy, hz) in plaza-local y
        self.lamps = []

    def mat(self, name, color, glow=(0, 0, 0), metallic=0.1, rough=0.8):
        if name not in self.mats:
            self.mats[name] = dict(color=list(color), glow=list(glow), metallic=metallic, rough=rough, chunks=[])
        return name

    def _chunk(self, name):
        chunks = self.mats[name]["chunks"]
        if not chunks or len(chunks[-1][0]) > 60000:
            chunks.append(([], [], []))
        return chunks[-1]

    def poly(self, mat, pts, n):
        f = self.frame
        wp = [f.p(*q) for q in pts]
        wn = unit(f.d(*n))
        if dot(cross(sub(wp[1], wp[0]), sub(wp[2], wp[0])), wn) < 0:
            wp.reverse()
        pos, nrm, idx = self._chunk(mat)
        base = len(pos)
        pos.extend(wp)
        nrm.extend([wn] * len(wp))
        for i in range(1, len(wp) - 1):
            idx.append((base, base + i, base + i + 1))

    def box(self, mat, c, s, yaw=0.0, pitch=0.0):
        h = (s[0] / 2, s[1] / 2, s[2] / 2)

        def rot(x, y, z):
            if pitch:
                y, z = y * math.cos(pitch) - z * math.sin(pitch), y * math.sin(pitch) + z * math.cos(pitch)
            if yaw:
                x, z = x * math.cos(yaw) + z * math.sin(yaw), -x * math.sin(yaw) + z * math.cos(yaw)
            return (x, y, z)

        for a in range(3):
            b, cc = (a + 1) % 3, (a + 2) % 3
            for sign in (1, -1):
                if self.skip_bottom_faces and a == 1 and sign == -1:
                    # Downward faces rest on the ground or are hidden below other geometry.
                    continue
                pts = []
                for sb, sc in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
                    o = [0.0, 0.0, 0.0]
                    o[a], o[b], o[cc] = sign * h[a], sb * h[b], sc * h[cc]
                    r = rot(*o)
                    pts.append((c[0] + r[0], c[1] + r[1], c[2] + r[2]))
                nl = [0.0, 0.0, 0.0]
                nl[a] = float(sign)
                self.poly(mat, pts, rot(*nl))

    def prism(self, mat, c, r0, r1, h, n=8, yaw=0.0, cap=True):
        """Vertical prism / frustum with its base centre at c."""
        ring0 = [(c[0] + r0 * math.cos(yaw + 2 * math.pi * k / n), c[1], c[2] + r0 * math.sin(yaw + 2 * math.pi * k / n)) for k in range(n)]
        ring1 = [(c[0] + r1 * math.cos(yaw + 2 * math.pi * k / n), c[1] + h, c[2] + r1 * math.sin(yaw + 2 * math.pi * k / n)) for k in range(n)]
        for k in range(n):
            k2 = (k + 1) % n
            mid = yaw + 2 * math.pi * (k + 0.5) / n
            slope = (r0 - r1) / h if h else 0.0
            self.poly(mat, [ring0[k], ring0[k2], ring1[k2], ring1[k]], (math.cos(mid), slope, math.sin(mid)))
        if cap and r1 > 0.02:
            self.poly(mat, ring1, (0, 1, 0))

    def text(self, mat, msg, uc, yc, v, px, depth=0.1):
        # The viewer standing in the arena reads left to right along -u.
        x0 = -(4 * len(msg) - 1) * px / 2
        for i, ch in enumerate(msg):
            bits = FONT.get(ch)
            if not bits:
                continue
            for r in range(5):
                row = bits[r * 3 : r * 3 + 3]
                c = 0
                while c < 3:
                    if row[c] != "1":
                        c += 1
                        continue
                    c1 = c
                    while c1 + 1 < 3 and row[c1 + 1] == "1":
                        c1 += 1
                    xr = x0 + (i * 4 + (c + c1 + 1) / 2) * px
                    self.box(mat, (uc - xr, yc + (2 - r) * px, v), ((c1 - c + 1) * px, px, depth))
                    c = c1 + 1

    def solid(self, u, v, su, sv, h, y0=0.0):
        """Register a world-axis cuboid collider for a prop centred at local (u, v)."""
        f = self.frame
        cx, _, cz = f.p(u, 0, v)
        wu, wv = abs(f.e_u[0]) * su + abs(f.e_v[0]) * sv, abs(f.e_u[2]) * su + abs(f.e_v[2]) * sv
        self.colliders.append((cx, y0 + h / 2, cz, wu / 2, h / 2, wv / 2))

    def write(self, dest):
        doc = dict(
            asset=dict(version="2.0", generator=self.generator),
            scene=0, scenes=[dict(nodes=[0])], nodes=[dict(mesh=0)],
            meshes=[dict(primitives=[])], buffers=[], bufferViews=[], accessors=[], materials=[],
        )
        blob = bytearray()

        def accessor(values, packing, kind, bounds=False):
            while len(blob) % 4:
                blob.append(0)
            start = len(blob)
            for value in values:
                blob.extend(struct.pack("<" + packing, *value))
            doc["bufferViews"].append(dict(buffer=0, byteOffset=start, byteLength=len(blob) - start))
            item = dict(bufferView=len(doc["bufferViews"]) - 1, componentType=5123 if packing == "H" else 5126, count=len(values), type=kind)
            if bounds:
                item.update(min=list(map(min, zip(*values))), max=list(map(max, zip(*values))))
            doc["accessors"].append(item)
            return len(doc["accessors"]) - 1

        tris = 0
        for name, m in self.mats.items():
            if not m["chunks"]:
                continue
            mi = len(doc["materials"])
            doc["materials"].append(dict(
                name=name, emissiveFactor=m["glow"],
                pbrMetallicRoughness=dict(baseColorFactor=m["color"] + [1], metallicFactor=m["metallic"], roughnessFactor=m["rough"]),
            ))
            for pos, nrm, idx in m["chunks"]:
                tris += len(idx)
                doc["meshes"][0]["primitives"].append(dict(
                    material=mi,
                    indices=accessor([(i,) for t in idx for i in t], "H", "SCALAR"),
                    attributes=dict(
                        POSITION=accessor(pos, "3f", "VEC3", True),
                        NORMAL=accessor(nrm, "3f", "VEC3"),
                        TEXCOORD_0=accessor([(0.0, 0.0)] * len(pos), "2f", "VEC2"),
                    ),
                ))
        if dest.suffix == ".glb":
            binary = bytearray(blob)
            while len(binary) % 4:
                binary.append(0)
            doc["buffers"].append(dict(byteLength=len(binary)))
            encoded = bytearray(json.dumps(doc, separators=(",", ":")).encode("utf-8"))
            while len(encoded) % 4:
                encoded.extend(b" ")
            total = 12 + 8 + len(encoded) + 8 + len(binary)
            out = bytearray(struct.pack("<4sII", b"glTF", 2, total))
            out += struct.pack("<I4s", len(encoded), b"JSON") + encoded
            out += struct.pack("<I4s", len(binary), b"BIN\x00") + binary
            dest.write_bytes(out)
        else:
            doc["buffers"].append(dict(byteLength=len(blob), uri="data:application/octet-stream;base64," + base64.b64encode(blob).decode("ascii")))
            dest.write_text(json.dumps(doc, separators=(",", ":")) + "\n")
        print("wrote", dest, f"{tris} tris, {dest.stat().st_size // 1024} KB")


# ---------------------------------------------------------------------------
# Palettes and shop names (all made up for Screech)
# ---------------------------------------------------------------------------

PALETTES = [
    # name, wall, trim, accent, awning A, awning B, neon
    ("teal", (0.10, 0.52, 0.60), (0.94, 0.86, 0.68), (0.95, 0.62, 0.12), (0.86, 0.18, 0.16), (0.96, 0.92, 0.84), (1.0, 0.82, 0.25)),
    ("plum", (0.58, 0.17, 0.52), (0.92, 0.84, 0.74), (0.12, 0.80, 0.78), (0.95, 0.72, 0.14), (0.20, 0.12, 0.30), (0.30, 1.0, 0.95)),
    ("amber", (0.93, 0.64, 0.12), (0.97, 0.92, 0.78), (0.12, 0.34, 0.80), (0.12, 0.34, 0.80), (0.97, 0.92, 0.78), (1.0, 0.35, 0.25)),
    ("brick", (0.78, 0.28, 0.17), (0.93, 0.80, 0.60), (0.10, 0.60, 0.66), (0.10, 0.60, 0.66), (0.96, 0.90, 0.78), (1.0, 0.90, 0.40)),
    ("cobalt", (0.14, 0.26, 0.74), (0.88, 0.90, 0.96), (0.96, 0.72, 0.10), (0.96, 0.72, 0.10), (0.14, 0.14, 0.30), (1.0, 0.55, 0.15)),
    ("lime", (0.42, 0.70, 0.16), (0.96, 0.92, 0.74), (0.84, 0.20, 0.50), (0.84, 0.20, 0.50), (0.96, 0.92, 0.74), (1.0, 0.45, 0.80)),
    ("cream", (0.90, 0.80, 0.60), (0.60, 0.34, 0.20), (0.15, 0.40, 0.78), (0.15, 0.40, 0.78), (0.96, 0.94, 0.88), (0.35, 0.75, 1.0)),
    ("rose", (0.90, 0.38, 0.42), (0.96, 0.88, 0.80), (0.12, 0.42, 0.50), (0.12, 0.42, 0.50), (0.96, 0.88, 0.80), (0.60, 1.0, 0.60)),
]

NAMES = [
    "NOODLES", "ZAP MART", "OTTO AUTO", "CAFE KIWI", "QUARK", "BLIMP BAR", "MOXIE", "PLUM PAWN",
    "HOTEL ORBIT", "ARCADE", "GRIMBO", "SPARK", "JELLY JAR", "TACO TOWN", "WRENCH CO", "LUCKY LAMP",
    "DONUT DEPOT", "ROXY ROLLS", "BOLT BAKERY", "NIMBUS", "TIKI TIRE", "PIXEL PUB",
]


def setup_materials(S):
    S.mat("plinth", (0.16, 0.14, 0.15), metallic=0.1, rough=0.8)
    S.mat("glass", (0.07, 0.17, 0.27), metallic=0.5, rough=0.2)
    S.mat("lit warm", (0.50, 0.40, 0.20), (0.85, 0.58, 0.22), 0.1, 0.5)
    S.mat("lit cool", (0.30, 0.45, 0.50), (0.35, 0.70, 0.85), 0.1, 0.5)
    S.mat("lit pink", (0.50, 0.30, 0.40), (0.85, 0.35, 0.60), 0.1, 0.5)
    S.mat("sign board", (0.07, 0.07, 0.12), metallic=0.2, rough=0.6)
    S.mat("dark metal", (0.14, 0.15, 0.17), metallic=0.6, rough=0.45)
    S.mat("steel", (0.55, 0.58, 0.62), metallic=0.7, rough=0.4)
    S.mat("roof", (0.26, 0.24, 0.24), metallic=0.1, rough=0.9)
    S.mat("wood", (0.46, 0.30, 0.17), metallic=0.0, rough=0.9)
    S.mat("hazard yellow", (0.96, 0.78, 0.10), metallic=0.1, rough=0.6)
    S.mat("hazard black", (0.08, 0.08, 0.09), metallic=0.1, rough=0.7)
    S.mat("rubber", (0.06, 0.06, 0.07), metallic=0.0, rough=0.95)
    S.mat("beacon red", (0.80, 0.08, 0.08), (0.9, 0.05, 0.05), 0.1, 0.4)
    for name, wall, trim, accent, a, b, neon in PALETTES:
        S.mat(f"wall {name}", wall, metallic=0.05, rough=0.85)
        S.mat(f"trim {name}", trim, metallic=0.05, rough=0.8)
        S.mat(f"accent {name}", accent, [c * 0.10 for c in accent], 0.1, 0.6)
        S.mat(f"awning a {name}", a, metallic=0.0, rough=0.9)
        S.mat(f"awning b {name}", b, metallic=0.0, rough=0.9)
        S.mat(f"neon {name}", [c * 0.6 for c in neon], neon, 0.1, 0.5)
        S.mat(f"dim {name}", [c * 0.55 for c in wall], metallic=0.05, rough=0.9)


# ---------------------------------------------------------------------------
# Building modules
# ---------------------------------------------------------------------------

def windows_row(S, rng, pal, u0, w, y0, v=0.0, lit_chance=0.35):
    n = max(2, round((w - 1.0) / 2.4))
    for i in range(n):
        uc = u0 + (i + 0.5) * w / n
        S.box(f"trim {pal}", (uc, y0 + 1.45, v - 0.06), (1.35, 1.55, 0.12))
        roll = rng.random()
        glass = "glass"
        if roll < lit_chance:
            glass = rng.choice(["lit warm", "lit warm", "lit cool", "lit pink"])
        S.box(glass, (uc, y0 + 1.45, v - 0.12), (1.05, 1.25, 0.08))
        S.box(f"trim {pal}", (uc, y0 + 1.45, v - 0.15), (0.07, 1.25, 0.06))  # mullion
        S.box(f"trim {pal}", (uc, y0 + 0.62, v - 0.19), (1.55, 0.13, 0.30))  # sill
        extra = rng.random()
        if extra < 0.25:
            for s in (-1, 1):
                S.box(f"accent {pal}", (uc + s * 0.82, y0 + 1.45, v - 0.1), (0.3, 1.45, 0.08))  # shutters
        elif extra < 0.4:
            S.box("steel", (uc, y0 + 0.28, v - 0.4), (0.75, 0.5, 0.5))  # window air-con
            S.prism("dark metal", (uc, y0 + 0.2, v - 0.67), 0.0, 0.0, 0.0) if False else None


def roof_kit(S, rng, pal, u0, w, top, d, v0=0.0, name=None):
    S.box(f"trim {pal}", (u0 + w / 2, top + 0.02, v0 - 0.12), (w + 0.12, 0.34, 0.54))  # cornice
    S.box(f"wall {pal}", (u0 + w / 2, top + 0.45, v0 + 0.12), (w, 0.6, 0.24))  # parapet
    S.box("roof", (u0 + w / 2, top + 0.02, v0 + d / 2), (w - 0.1, 0.06, d - 0.1))
    picks = rng.sample(["tank", "ac", "stair", "mast", "sign"], k=rng.choice([2, 2, 3]))
    for item in picks:
        uc = rng.uniform(u0 + 1.3, u0 + w - 1.3)
        vc = rng.uniform(v0 + 1.6, v0 + min(d - 1.2, 3.6))
        if item == "tank":
            for sx in (-1, 1):
                for sz in (-1, 1):
                    S.box("wood", (uc + sx * 0.55, top + 0.6, vc + sz * 0.55), (0.12, 1.2, 0.12))
            S.prism("wood", (uc, top + 1.2, vc), 0.9, 0.9, 1.5, n=10)
            S.prism("wood", (uc, top + 2.7, vc), 0.98, 0.06, 0.6, n=10)
            for hy in (1.5, 2.2):
                S.prism("dark metal", (uc, top + hy, vc), 0.94, 0.94, 0.1, n=10, cap=False)
        elif item == "ac":
            for k in range(2):
                S.box("steel", (uc + (k - 0.5) * 1.3, top + 0.4, vc), (1.1, 0.8, 0.9))
                S.prism("dark metal", (uc + (k - 0.5) * 1.3, top + 0.8, vc), 0.32, 0.32, 0.05, n=8)
        elif item == "stair":
            S.box(f"dim {pal}", (uc, top + 0.8, vc), (1.7, 1.6, 1.6))
            S.box("dark metal", (uc, top + 0.55, vc - 0.82), (0.7, 1.1, 0.05))
        elif item == "mast":
            S.box("dark metal", (uc, top + 1.8, vc), (0.08, 3.6, 0.08))
            for k, wd in ((1.8, 1.2), (2.5, 0.8)):
                S.box("dark metal", (uc, top + k + 0.6, vc), (wd, 0.05, 0.05))
            S.box("beacon red", (uc, top + 3.7, vc), (0.18, 0.18, 0.18))
        elif item == "sign" and name:
            px = min(0.2, (w - 1.5) / (4 * len(name) - 1))
            for su in (-1, 1):
                S.box("dark metal", (u0 + w / 2 + su * (w / 2 - 1.0), top + 1.2, v0 + 0.9), (0.14, 2.4, 0.14))
            bw = (4 * len(name) - 1) * px + 0.6
            S.box("sign board", (u0 + w / 2, top + 2.2, v0 + 0.82), (bw, 5 * px + 0.5, 0.14))
            S.text(f"neon {pal}", name, u0 + w / 2, top + 2.2 - 2 * px, v0 + 0.72, px, 0.1)


def ground_floor(S, rng, pal, kind, u0, w, name):
    uc = u0 + w / 2
    S.box("plinth", (uc, 0.3, -0.06), (w, 0.6, 0.12))
    for su in (-1, 1):
        S.box(f"trim {pal}", (uc + su * (w / 2 - 0.2), (FLOOR0 + FASCIA) / 2, -0.07), (0.4, FLOOR0 + FASCIA, 0.14))
    if kind in ("shop", "cafe"):
        door_w = 1.25
        side = rng.choice([-1, 1])
        win_u0 = u0 + 0.6 + (door_w + 0.4 if side < 0 else 0.0)
        win_w = w - 1.2 - door_w - 0.4
        wc = win_u0 + win_w / 2
        glass = "lit warm" if kind == "shop" else rng.choice(["lit warm", "lit pink"])
        S.box(glass, (wc, 1.65, -0.1), (win_w, 1.9, 0.08))
        for yy in (0.65, 2.65):
            S.box(f"trim {pal}", (wc, yy, -0.12), (win_w + 0.2, 0.14, 0.14))
        for k in range(max(1, int(win_w // 1.5)) + 1):
            S.box(f"trim {pal}", (win_u0 + k * win_w / max(1, int(win_w // 1.5)), 1.65, -0.12), (0.1, 1.9, 0.12))
        # shelves / counter seen through the glass
        S.box(f"dim {pal}", (wc, 1.0, 0.25), (win_w - 0.3, 0.12, 0.35))
        dc = (u0 + 0.6 + door_w / 2) if side < 0 else (u0 + w - 0.6 - door_w / 2)
        S.box(f"accent {pal}", (dc, 1.25, -0.1), (door_w + 0.2, 2.5, 0.12))
        S.box("glass", (dc, 1.15, -0.17), (door_w - 0.3, 2.1, 0.06))
        S.box("steel", (dc + 0.3 * side * -1, 1.1, -0.23), (0.05, 0.4, 0.06))
        aw = w - 0.7
        n = max(4, int(aw / 0.5))
        for k in range(n):
            col = f"awning {'a' if k % 2 == 0 else 'b'} {pal}"
            S.box(col, (u0 + 0.35 + (k + 0.5) * aw / n, 3.0, -0.62), (aw / n, 0.08, 1.3), pitch=-0.38)
        S.box(f"awning a {pal}", (uc, 2.78, -1.19), (aw, 0.24, 0.06))
    elif kind == "garage":
        dw = w - 1.8
        S.box(f"accent {pal}", (uc, 1.45, -0.1), (dw + 0.4, 2.9, 0.12))
        for k in range(9):
            shade = "steel" if k % 2 == 0 else "dark metal"
            S.box(shade, (uc, 0.2 + k * 0.28 + (0.0 if k < 6 else 0.0), -0.17), (dw, 0.25, 0.06))
        S.box("beacon red", (uc, 3.1, -0.2), (0.3, 0.16, 0.16))
        for k in range(int(w / 0.5)):
            col = "hazard yellow" if k % 2 == 0 else "hazard black"
            S.box(col, (u0 + 0.25 + k * 0.5, 0.28, -0.14), (0.5, 0.56, 0.06))
    else:  # arcade
        for su in (-1, 1):
            S.box(f"accent {pal}", (uc + su * (w / 2 - 1.3), 1.5, -0.14), (0.55, 3.0, 0.2))
        S.box(f"accent {pal}", (uc, 3.05, -0.14), (w - 1.6, 0.5, 0.2))
        n = max(3, int((w - 3.0) / 0.9))
        cols = [f"neon {pal}", "lit pink", "lit cool", "lit warm"]
        for k in range(n):
            S.box(cols[k % 4], (uc - (n - 1) * 0.45 + k * 0.9, 1.4, -0.1), (0.8, 2.2, 0.08))
        S.box("glass", (uc, 0.35, -0.12), (w - 2.4, 0.3, 0.06))
    # sign fascia
    px = min(0.2, (w - 1.4) / (4 * len(name) - 1))
    S.box("sign board", (uc, FLOOR0 + FASCIA / 2, -0.1), (w - 0.5, FASCIA, 0.2))
    for yy in (FLOOR0 + 0.04, FLOOR0 + FASCIA - 0.04):
        S.box(f"trim {pal}", (uc, yy, -0.14), (w - 0.4, 0.08, 0.2))
    S.text(f"neon {pal}", name, uc, FLOOR0 + FASCIA / 2 - 2 * px, -0.23, px, 0.1)


def building(S, rng, pal, u0, w, floors, kind, name, d=ROW_DEPTH, hotel=False):
    uc = u0 + w / 2
    top = FLOOR0 + FASCIA + floors * FLOOR
    S.box(f"wall {pal}", (uc, top / 2, d / 2), (w - 0.02, top, d))
    ground_floor(S, rng, pal, kind, u0, w, name)
    y = FLOOR0 + FASCIA
    for f in range(floors):
        S.box(f"trim {pal}", (uc, y + 0.04, -0.07), (w - 0.02, 0.16, 0.14))
        windows_row(S, rng, pal, u0, w, y)
        if hotel and f % 2 == 0:
            S.box(f"trim {pal}", (uc, y + 0.1, -0.55), (w * 0.7, 0.12, 0.95))
            S.box("glass", (uc, y + 0.55, -1.0), (w * 0.7, 0.8, 0.05))
            for su in (-1, 1):
                S.box("dark metal", (uc + su * w * 0.35, y + 0.5, -0.55), (0.06, 0.9, 0.95))
        y += FLOOR
    # vertical neon blade sign
    if floors >= 2 and rng.random() < 0.5:
        bu = u0 + rng.choice([0.45, w - 0.45])
        by = FLOOR0 + FASCIA + 0.3
        S.box("dark metal", (bu, by + 1.3, -0.6), (0.08, 0.08, 1.2))
        S.box("sign board", (bu, by + 1.3, -1.25), (0.26, 2.7, 0.9))
        for k in range(4):
            S.box(f"neon {pal}" if k % 2 == 0 else "lit pink", (bu, by + 0.35 + k * 0.62, -1.25), (0.3, 0.4, 0.62))
    roof_kit(S, rng, pal, u0, w, top, d, name=name if floors >= 2 and rng.random() < 0.5 else None)
    return top


def alley(S, rng, pal, u0, w, d=ROW_DEPTH):
    uc = u0 + w / 2
    S.box(f"dim {pal}", (uc, 5.5, d), (w, 11.0, 0.3))
    S.box("lit warm", (uc + rng.uniform(-0.6, 0.6), 3.4, d - 0.18), (0.9, 1.1, 0.06))
    for k in range(3):  # fire-escape landings
        S.box("dark metal", (uc, 3.4 + k * 2.6, d - 0.9), (w - 0.8, 0.08, 1.5))
        S.box("dark metal", (uc, 3.9 + k * 2.6, d - 1.6), (w - 0.8, 0.9, 0.04))
    S.box("steel", (u0 + 0.3, 4.0, d - 0.3), (0.2, 8.0, 0.2))
    S.box("hazard black", (uc, 0.05, d / 2), (w, 0.04, d))


def tower(S, rng, pal, u0, w, top, v0=ROW_DEPTH, depth=6.5, name=None):
    uc = u0 + w / 2
    S.box(f"wall {pal}", (uc, top / 2, v0 + depth / 2), (w - 0.02, top, depth))
    y = 9.4
    while y + FLOOR < top - 0.6:
        S.box(f"trim {pal}", (uc, y + 0.04, v0 - 0.07), (w - 0.02, 0.16, 0.14))
        windows_row(S, rng, pal, u0, w, y, v=v0, lit_chance=0.3)
        y += FLOOR
    roof_kit(S, rng, pal, u0, w, top, depth, v0=v0, name=name)


# ---------------------------------------------------------------------------
# Street: sidewalks, curbs and props
# ---------------------------------------------------------------------------

def sidewalk(S, u_lo, u_hi):
    S.mat("sidewalk", (0.74, 0.70, 0.62), metallic=0.0, rough=0.9)
    S.mat("sidewalk joint", (0.52, 0.49, 0.44), metallic=0.0, rough=0.9)
    S.mat("curb", (0.90, 0.88, 0.82), metallic=0.0, rough=0.8)
    S.mat("grate", (0.07, 0.07, 0.08), metallic=0.3, rough=0.7)
    w = 1.6
    n = u_hi - u_lo
    S.box("sidewalk", ((u_lo + u_hi) / 2, 0.06, -w / 2), (n, 0.12, w))
    S.box("curb", ((u_lo + u_hi) / 2, 0.075, -w - 0.07), (n, 0.15, 0.14))
    k = u_lo + 1.6
    while k < u_hi - 0.5:
        S.box("sidewalk joint", (k, 0.122, -w / 2), (0.04, 0.012, w))
        k += 1.6
    for g in range(int(n // 9)):
        S.box("grate", (u_lo + 4.5 + g * 9.0, 0.01, -w - 0.5), (0.75, 0.014, 0.3))


def lamp(S, u, v=-1.25):
    S.mat("lamp pole", (0.12, 0.17, 0.20), metallic=0.6, rough=0.45)
    S.mat("lamp glow", (0.9, 0.8, 0.5), (1.0, 0.86, 0.5), 0.0, 0.3)
    S.box("lamp pole", (u, 0.15, v), (0.42, 0.3, 0.42))
    S.prism("lamp pole", (u, 0.3, v), 0.1, 0.07, 4.4, n=8)
    S.box("lamp pole", (u, 4.6, v - 0.45), (0.09, 0.09, 1.0))
    S.box("lamp pole", (u, 4.75, v - 0.95), (0.4, 0.1, 0.62))
    S.box("lamp glow", (u, 4.64, v - 0.95), (0.34, 0.08, 0.54))
    S.solid(u, v, 0.3, 0.3, 2.5)
    S.lamps.append(S.frame.p(u, 4.6, v - 0.95))


def hydrant(S, u, v):
    S.mat("hydrant", (0.82, 0.10, 0.10), metallic=0.2, rough=0.5)
    S.prism("hydrant", (u, 0.12, v), 0.16, 0.14, 0.5, n=8)
    S.prism("hydrant", (u, 0.62, v), 0.19, 0.19, 0.08, n=8)
    S.prism("hydrant", (u, 0.7, v), 0.14, 0.03, 0.14, n=8)
    S.box("hydrant", (u, 0.42, v), (0.5, 0.12, 0.12))
    S.box("steel", (u, 0.42, v - 0.2), (0.12, 0.14, 0.05))
    S.solid(u, v, 0.4, 0.4, 0.8)


def bin_(S, u, v, pal=None):
    S.mat("bin", (0.12, 0.45, 0.30), metallic=0.1, rough=0.6)
    S.prism("bin", (u, 0.12, v), 0.27, 0.3, 0.8, n=8)
    S.prism("dark metal", (u, 0.92, v), 0.32, 0.32, 0.07, n=8)
    S.box("dark metal", (u, 0.97, v - 0.18), (0.25, 0.04, 0.12))
    S.solid(u, v, 0.6, 0.6, 1.0)


def bench(S, u, v):
    S.box("wood", (u, 0.55, v), (1.7, 0.08, 0.46))
    S.box("wood", (u, 0.88, v + 0.22), (1.7, 0.46, 0.07))
    for s in (-1, 1):
        S.box("dark metal", (u + s * 0.75, 0.3, v), (0.08, 0.6, 0.42))
        S.box("dark metal", (u + s * 0.75, 0.62, v + 0.1), (0.08, 0.04, 0.6))
    S.solid(u, v, 1.8, 0.6, 1.0)


def stripe_barrier(S, u, v):
    S.mat("barrier red", (0.88, 0.14, 0.12), metallic=0.0, rough=0.7)
    S.mat("barrier white", (0.95, 0.94, 0.90), metallic=0.0, rough=0.7)
    for s in (-1, 1):
        S.box("dark metal", (u + s * 0.7, 0.45, v), (0.08, 0.9, 0.5))
    for yy in (0.85, 0.55):
        for k in range(8):
            S.box("barrier red" if k % 2 == 0 else "barrier white", (u - 0.84 + k * 0.24, yy, v), (0.24, 0.2, 0.06))
    S.box("beacon red", (u + 0.7, 1.0, v), (0.16, 0.14, 0.16))
    S.solid(u, v, 1.7, 0.5, 1.0)


def jersey(S, u, v):
    S.mat("concrete", (0.72, 0.72, 0.70), metallic=0.0, rough=0.9)
    S.mat("hazard orange", (0.95, 0.45, 0.08), metallic=0.0, rough=0.7)
    S.box("concrete", (u, 0.16, v), (2.0, 0.32, 0.62))
    S.box("concrete", (u, 0.5, v), (2.0, 0.36, 0.42))
    S.box("concrete", (u, 0.78, v), (2.0, 0.22, 0.24))
    for k in range(4):
        S.box("hazard orange", (u - 0.75 + k * 0.5, 0.5, v - 0.215), (0.24, 0.3, 0.02))
    S.solid(u, v, 2.0, 0.6, 0.9)


def crates(S, rng, u, v, stack=True):
    S.mat("strap", (0.22, 0.14, 0.08), metallic=0.0, rough=0.9)
    s = 0.9
    S.box("wood", (u, s / 2, v), (s, s, s), yaw=rng.uniform(-0.2, 0.2))
    for yy in (0.18, 0.72):
        S.box("strap", (u, yy, v), (s + 0.04, 0.1, s + 0.04))
    h = 0.9
    if stack:
        S.box("wood", (u + 0.05, s + 0.35, v), (0.7, 0.7, 0.7), yaw=rng.uniform(0.2, 0.8))
        h = 1.5
    S.box("wood", (u + 1.05, 0.3, v + 0.1), (0.6, 0.6, 0.6), yaw=0.3)
    S.solid(u + 0.5, v, 2.1, 1.0, h)


def cones(S, u, v):
    S.mat("cone", (0.96, 0.42, 0.06), metallic=0.0, rough=0.6)
    for k in range(3):
        cu = u + (k - 1) * 0.5
        S.box("rubber", (cu, 0.03, v), (0.34, 0.06, 0.34))
        S.prism("cone", (cu, 0.06, v), 0.14, 0.04, 0.55, n=8)
        S.prism("barrier white", (cu, 0.3, v), 0.1, 0.08, 0.1, n=8, cap=False)


def bollards(S, u, v):
    for k in range(4):
        S.prism("hazard yellow", (u + k * 0.7, 0.12, v), 0.09, 0.09, 0.7, n=6)
    S.solid(u + 1.05, v, 2.4, 0.3, 0.8)


def street_props(S, rng, side_name, u_lo, u_hi, avoid):
    lamp_us = [-14.0, -4.7, 4.7, 14.0]
    for u in lamp_us:
        if not any(a <= u <= b for a, b in avoid):
            lamp(S, u)
    u = u_lo + 2.0
    while u < u_hi - 1.5:
        near_lamp = any(abs(u - lu) < 1.6 for lu in lamp_us)
        blocked = any(a - 1.5 <= u <= b + 1.5 for a, b in avoid)
        if not near_lamp and not blocked and rng.random() < 0.55:
            kind = rng.choice(["crates", "crates", "bin", "bench", "bench", "hydrant", "barrier", "jersey", "cones", "bollards"])
            if kind == "crates":
                crates(S, rng, u, -0.7, stack=rng.random() < 0.6)
            elif kind == "bin":
                bin_(S, u, -0.6)
            elif kind == "bench":
                bench(S, u, -0.55)
            elif kind == "hydrant":
                hydrant(S, u, -1.2)
            elif kind == "barrier":
                stripe_barrier(S, u, -1.15)
            elif kind == "jersey":
                jersey(S, u, -1.1)
            elif kind == "cones":
                cones(S, u, -1.1)
            else:
                bollards(S, u, -1.3)
            u += 2.8
        else:
            u += 1.4


# ---------------------------------------------------------------------------
# Layout
# ---------------------------------------------------------------------------

def build_row(S, rng, side, u_lo, u_hi, low, names, gap=None):
    """Fill [u_lo, u_hi] with modules. gap=(a,b) leaves a clear stretch (monument)."""
    u = u_lo
    did_alley = False
    towers = []
    while u < u_hi - 0.5:
        if gap and gap[0] <= u + 3.0 and u < gap[1]:
            u = gap[1]
            continue
        w = rng.choice([5.6, 6.4, 7.2, 8.0, 8.8])
        if u_hi - u - w < 4.5:
            w = u_hi - u
        if gap and u < gap[0] < u + w:
            w = max(4.5, gap[0] - u)
        pal = rng.choice(PALETTES)[0]
        if not low and not did_alley and u > u_lo + 6 and u + w < u_hi - 6 and rng.random() < 0.18:
            alley(S, rng, pal, u, 3.2)
            did_alley = True
            u += 3.2
            continue
        kind = rng.choice(["shop", "shop", "cafe", "garage", "arcade"])
        floors = 0 if low else rng.choice([1, 2, 2, 3, 3])
        name = names.pop() if names else rng.choice(NAMES)
        building(S, rng, pal, u, w, floors, kind, name, hotel=(kind == "cafe" and floors >= 2))
        if not low:
            towers.append((u, w))
        u += w
    return towers


def build():
    rng = random.Random(1966)
    B = Scene("Screech city buildings")
    B.skip_bottom_faces = True
    setup_materials(B)
    names = list(NAMES)
    rng.shuffle(names)
    for side in ("-z", "+x", "-x", "+z"):
        B.frame = FRAMES[side]
        low = side == "+z"
        # Rows run along u in [-20, 20]; the +z row leaves the monument clear.
        towers = build_row(B, rng, side, -ARENA, ARENA, low, names, gap=(-5.5, 5.5) if low else None)
        # Corner fillers fill the outside corners so no building ends show.
        h = 12.0 if not low else 5.2
        for lo, hi in ((ARENA, ARENA + ROW_DEPTH + 0.5), (-ARENA - ROW_DEPTH - 0.5, -ARENA)):
            pal = rng.choice(PALETTES)[0]
            B.box(f"wall {pal}", ((lo + hi) / 2, h / 2, ROW_DEPTH / 2), (hi - lo, h, ROW_DEPTH))
            B.box(f"trim {pal}", ((lo + hi) / 2, h + 0.1, ROW_DEPTH / 2), (hi - lo + 0.2, 0.3, ROW_DEPTH + 0.2))
        if not low:
            # A second, taller skyline row behind the shopfronts.
            for u, w in rng.sample(towers, k=min(3, len(towers))):
                pal = rng.choice(PALETTES)[0]
                tower(B, rng, pal, u, max(6.0, w), rng.uniform(17.0, 25.0), name=rng.choice(NAMES))
    B.write(DATA / "city-buildings.glb")
    (DATA / "city-buildings.gltf").unlink(missing_ok=True)

    T = Scene("Screech city street")
    setup_materials(T)
    for side in ("-z", "+x", "-x", "+z"):
        T.frame = FRAMES[side]
        # +x/-x strips stop short of the +-z strips so corners do not overlap.
        span = (-ARENA, ARENA) if side.endswith("z") else (-ARENA + 1.7, ARENA - 1.7)
        sidewalk(T, *span)
        avoid = [(-5.0, 5.0)] if side.endswith("z") else []
        street_props(T, rng, side, span[0] + 0.5, span[1] - 0.5, avoid)
    # Manhole covers in the plaza, off the spawn, pad and target lanes.
    T.frame = FRAMES["-z"]
    T.mat("manhole", (0.10, 0.10, 0.11), metallic=0.5, rough=0.5)
    for x, z in ((2.2, -9.0), (-2.6, -14.5), (-8.0, 7.0), (8.0, -3.0), (6.0, 14.0)):
        T.prism("manhole", (x, 0.0, z), 0.5, 0.5, 0.02, n=10)
    T.frame = Frame("world", (0, 0, 1))
    T.write(DATA / "city-street.gltf")

    lamps = ", ".join(f"({x:.2f}, {y + GROUND_Y:.2f}, {z:.2f})" for x, y, z in T.lamps)
    (DATA / "city-lamps.ron").write_text(f"// Lamp head positions, generated by scripts/generate-city.py\n[{lamps}]\n")
    print("lamps:", len(T.lamps), "colliders:", len(T.colliders))

    lines = []
    for cx, cy, cz, hx, hy, hz in T.colliders:
        lines.append(
            f"            (density: 1.0, friction: 1.0, shape: Cuboid(half: ({hx:.3f}, {hy:.3f}, {hz:.3f})), "
            f"pos: ({cx:.3f}, {cy + GROUND_Y:.3f}, {cz:.3f})),"
        )
    level = DATA / "level.ron"
    text = level.read_text()
    block = "            // city-colliders:begin (generated by scripts/generate-city.py)\n" + "\n".join(lines) + "\n            // city-colliders:end"
    new, n = re.subn(r"            // city-colliders:begin.*?// city-colliders:end", lambda m: block, text, flags=re.S)
    if n != 1:
        raise SystemExit("data/level.ron is missing the city-colliders markers")
    level.write_text(new)
    print("updated", level)


if __name__ == "__main__":
    DATA.mkdir(exist_ok=True)
    build()
