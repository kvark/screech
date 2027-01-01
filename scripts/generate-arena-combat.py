#!/usr/bin/env python3
"""Generate original Screech combat arena set pieces (overpass, ramps) and destructible props."""
import base64
import json
import math
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "data"
LEVEL_RON = OUT / "level.ron"


class GltfBuilder:
    def __init__(self, generator: str):
        self.data = bytearray()
        self.doc = dict(
            asset=dict(version="2.0", generator=generator),
            scene=0,
            scenes=[dict(nodes=[0])],
            nodes=[dict(mesh=0)],
            meshes=[dict(primitives=[])],
            buffers=[],
            bufferViews=[],
            accessors=[],
            materials=[],
        )

    def _accessor(self, values, packing: str, kind: str, bounds: bool = False) -> int:
        while len(self.data) % 4:
            self.data.append(0)
        start = len(self.data)
        for v in values:
            self.data.extend(struct.pack("<" + packing, *v))
        view = len(self.doc["bufferViews"])
        self.doc["bufferViews"].append(
            dict(buffer=0, byteOffset=start, byteLength=len(self.data) - start)
        )
        item = dict(
            bufferView=view,
            componentType=5123 if packing == "H" else 5126,
            count=len(values),
            type=kind,
        )
        if bounds:
            item.update(
                min=list(map(min, zip(*values))),
                max=list(map(max, zip(*values))),
            )
        self.doc["accessors"].append(item)
        return len(self.doc["accessors"]) - 1

    def emit(self, name, color, glow, p, n, uv, idx, metallic=0.25, roughness=0.65):
        mat = len(self.doc["materials"])
        self.doc["materials"].append(
            dict(
                name=name,
                emissiveFactor=list(glow),
                pbrMetallicRoughness=dict(
                    baseColorFactor=list(color) + [1.0],
                    metallicFactor=metallic,
                    roughnessFactor=roughness,
                ),
            )
        )
        self.doc["meshes"][0]["primitives"].append(
            dict(
                material=mat,
                indices=self._accessor(idx, "H", "SCALAR"),
                attributes=dict(
                    POSITION=self._accessor(p, "3f", "VEC3", True),
                    NORMAL=self._accessor(n, "3f", "VEC3"),
                    TEXCOORD_0=self._accessor(uv, "2f", "VEC2"),
                ),
            )
        )

    def boxes(self, name, color, glow, shapes, metallic=0.25, roughness=0.65):
        p, n, uv, idx = [], [], [], []
        for center, size in shapes:
            for a, b, c in [(0, 1, 2), (1, 2, 0), (2, 0, 1)]:
                for sign in (1, -1):
                    start = len(p)
                    for u, v in [(-1, -1), (1, -1), (1, 1), (-1, 1)]:
                        vtx = list(center)
                        vtx[a] += sign * size[a] / 2.0
                        vtx[b] += u * size[b] / 2.0
                        vtx[c] += v * size[c] / 2.0
                        p.append(tuple(vtx))
                        n.append(tuple(sign if i == a else 0.0 for i in range(3)))
                        uv.append(((u + 1) / 2.0, (v + 1) / 2.0))
                    order = (0, 1, 2, 0, 2, 3) if sign > 0 else (0, 2, 1, 0, 3, 2)
                    idx.extend((start + i,) for i in order)
        self.emit(name, color, glow, p, n, uv, idx, metallic, roughness)

    def ramp_wedge(self, name, color, glow, cx, width, z_low, z_high, height, metallic=0.2, roughness=0.75):
        """Solid triangular ramp prism spanning x in [cx-w/2, cx+w/2], z_low (y=0) to z_high (y=height)."""
        x0, x1 = cx - width / 2.0, cx + width / 2.0
        p, n, uv, idx = [], [], [], []

        def quad(v0, v1, v2, v3, normal):
            b = len(p)
            p.extend([v0, v1, v2, v3])
            n.extend([normal] * 4)
            uv.extend([(0, 0), (1, 0), (1, 1), (0, 1)])
            idx.extend((b + k,) for k in (0, 1, 2, 0, 2, 3))

        def tri(v0, v1, v2, normal):
            b = len(p)
            p.extend([v0, v1, v2])
            n.extend([normal] * 3)
            uv.extend([(0, 0), (1, 0), (1, 1)])
            idx.extend((b + k,) for k in (0, 1, 2))

        dz = z_high - z_low
        # Slope normal pointing upward and toward z_low
        sl = math.hypot(dz, height) or 1.0
        ny = abs(dz) / sl
        nz = -math.copysign(height / sl, dz)
        if dz > 0:
            quad((x0, 0.0, z_low), (x1, 0.0, z_low), (x1, height, z_high), (x0, height, z_high), (0.0, ny, nz))
            quad((x0, 0.0, z_high), (x0, height, z_high), (x1, height, z_high), (x1, 0.0, z_high), (0.0, 0.0, 1.0))
            tri((x0, 0.0, z_low), (x0, height, z_high), (x0, 0.0, z_high), (-1.0, 0.0, 0.0))
            tri((x1, 0.0, z_low), (x1, 0.0, z_high), (x1, height, z_high), (1.0, 0.0, 0.0))
        else:
            quad((x1, 0.0, z_low), (x0, 0.0, z_low), (x0, height, z_high), (x1, height, z_high), (0.0, ny, nz))
            quad((x1, 0.0, z_high), (x1, height, z_high), (x0, height, z_high), (x0, 0.0, z_high), (0.0, 0.0, -1.0))
            tri((x0, 0.0, z_low), (x0, 0.0, z_high), (x0, height, z_high), (-1.0, 0.0, 0.0))
            tri((x1, 0.0, z_low), (x1, height, z_high), (x1, 0.0, z_high), (1.0, 0.0, 0.0))
        self.emit(name, color, glow, p, n, uv, idx, metallic, roughness)

    def write(self, path: Path):
        self.doc["buffers"].append(
            dict(
                byteLength=len(self.data),
                uri="data:application/octet-stream;base64,"
                + base64.b64encode(self.data).decode(),
            )
        )
        path.write_text(json.dumps(self.doc, separators=(",", ":")))
        print(f"wrote {path.name} ({path.stat().st_size} bytes)")


def build_overpass():
    g = GltfBuilder("Screech combat arena overpass and stunt ramps")
    # East overpass deck: x=12.4, width=4.2, z=-2.0..6.0, top y=2.2 (thickness 0.35)
    ex = 12.4
    ew = 4.2
    eh = 2.2
    g.boxes("east-deck", [0.24, 0.25, 0.27], [0, 0, 0], [
        ((ex, eh - 0.175, 2.0), (ew, 0.35, 8.0)),
    ], metallic=0.25, roughness=0.75)
    # Steel support pillars under east deck
    g.boxes("east-pillars", [0.32, 0.24, 0.18], [0, 0, 0], [
        ((ex - 1.7, (eh - 0.35) / 2.0, -1.4), (0.45, eh - 0.35, 0.45)),
        ((ex + 1.7, (eh - 0.35) / 2.0, -1.4), (0.45, eh - 0.35, 0.45)),
        ((ex - 1.7, (eh - 0.35) / 2.0, 5.4), (0.45, eh - 0.35, 0.45)),
        ((ex + 1.7, (eh - 0.35) / 2.0, 5.4), (0.45, eh - 0.35, 0.45)),
    ], metallic=0.55, roughness=0.5)
    # Side hazard curbs & glowing amber beacons on east deck
    g.boxes("east-curbs", [0.92, 0.68, 0.10], [0.25, 0.15, 0.01], [
        ((ex - ew / 2.0 + 0.12, eh + 0.14, 2.0), (0.24, 0.28, 7.8)),
        ((ex + ew / 2.0 - 0.12, eh + 0.14, 2.0), (0.24, 0.28, 7.8)),
    ])
    # South and North ramps onto East overpass
    g.ramp_wedge("east-ramp-south", [0.28, 0.28, 0.30], [0, 0, 0], ex, ew, -8.5, -2.0, eh)
    g.ramp_wedge("east-ramp-north", [0.28, 0.28, 0.30], [0, 0, 0], ex, ew, 12.5, 6.0, eh)
    # Glowing amber launch lips on ramps
    g.boxes("east-ramp-lips", [1.0, 0.62, 0.08], [0.85, 0.42, 0.03], [
        ((ex, eh + 0.02, -2.0), (ew - 0.4, 0.06, 0.28)),
        ((ex, eh + 0.02, 6.0), (ew - 0.4, 0.06, 0.28)),
    ])

    # West Stunt Jump Ramp: x=-12.4, width=4.0, z=-1.5..4.5, height=2.0
    wx = -12.4
    ww = 4.0
    wh = 2.0
    g.ramp_wedge("west-stunt-ramp", [0.26, 0.27, 0.30], [0, 0, 0], wx, ww, -1.5, 4.5, wh)
    g.boxes("west-ramp-stripes", [0.08, 0.85, 0.95], [0.05, 0.65, 0.80], [
        ((wx, wh + 0.02, 4.35), (ww - 0.3, 0.08, 0.32)),
        ((wx - ww / 2.0 + 0.10, wh * 0.52, 4.45), (0.20, wh, 0.20)),
        ((wx + ww / 2.0 - 0.10, wh * 0.52, 4.45), (0.20, wh, 0.20)),
    ])
    g.write(OUT / "arena-overpass.gltf")

    # Compute physics colliders in level.ron world coordinates (plaza top is y=1.02).
    y0 = 1.02
    colliders = []
    # East deck slab
    colliders.append(f"(density: 1.0, friction: 1.0, shape: Cuboid(half: ({ew/2:.3f}, 0.175, 4.000)), pos: ({ex:.3f}, {y0 + eh - 0.175:.3f}, 2.000))")
    # Helper for sloped ramp slab collider
    def add_ramp_collider(cx, width, z_low, z_high, height):
        dz = z_high - z_low
        length = math.hypot(dz, height)
        pitch_deg = math.degrees(math.atan2(height, abs(dz)))
        # Rotate around X so +Z goes up when dz > 0 (negative X rotation lifts +Z)
        rot_x = -pitch_deg if dz > 0 else pitch_deg
        thick = 0.22
        # Center shifted slightly along inward normal so top surface matches visual slope
        nx = 0.0
        ny = abs(dz) / length
        nz = -math.copysign(height / length, dz)
        mid_y = y0 + height * 0.5 - ny * (thick * 0.5)
        mid_z = (z_low + z_high) * 0.5 - nz * (thick * 0.5)
        colliders.append(
            f"(density: 1.0, friction: 1.0, shape: Cuboid(half: ({width/2:.3f}, {thick/2:.3f}, {length/2:.3f})), pos: ({cx:.3f}, {mid_y:.3f}, {mid_z:.3f}), rot: ({rot_x:.3f}, 0.000, 0.000))"
        )
    add_ramp_collider(ex, ew, -8.5, -2.0, eh)
    add_ramp_collider(ex, ew, 12.5, 6.0, eh)
    add_ramp_collider(wx, ww, -1.5, 4.5, wh)
    return colliders


def build_props():
    # 1. Road Barrier (intact)
    g = GltfBuilder("Screech destructible road barrier")
    g.boxes("concrete", [0.62, 0.60, 0.58], [0, 0, 0], [
        ((0.0, 0.16, 0.0), (1.85, 0.32, 0.58)),
        ((0.0, 0.52, 0.0), (1.80, 0.44, 0.36)),
        ((0.0, 0.80, 0.0), (1.76, 0.16, 0.24)),
    ])
    g.boxes("orange-stripes", [0.98, 0.38, 0.06], [0.45, 0.12, 0.01], [
        ((-0.55, 0.62, 0.19), (0.34, 0.22, 0.03)),
        ((0.0, 0.62, 0.19), (0.34, 0.22, 0.03)),
        ((0.55, 0.62, 0.19), (0.34, 0.22, 0.03)),
        ((-0.55, 0.62, -0.19), (0.34, 0.22, 0.03)),
        ((0.0, 0.62, -0.19), (0.34, 0.22, 0.03)),
        ((0.55, 0.62, -0.19), (0.34, 0.22, 0.03)),
    ])
    g.write(OUT / "prop-barrier.gltf")

    # 1b. Road Barrier (broken rubble)
    g = GltfBuilder("Screech broken road barrier")
    g.boxes("rubble", [0.48, 0.46, 0.45], [0, 0, 0], [
        ((-0.52, 0.10, 0.12), (0.58, 0.20, 0.42)),
        ((0.35, 0.08, -0.10), (0.64, 0.16, 0.36)),
        ((0.05, 0.06, 0.24), (0.38, 0.12, 0.28)),
    ])
    g.boxes("broken-stripe", [0.92, 0.34, 0.06], [0.25, 0.06, 0.0], [
        ((-0.48, 0.21, 0.14), (0.32, 0.04, 0.24)),
    ])
    g.write(OUT / "prop-barrier-broken.gltf")

    # 2. Fire Hydrant (intact)
    g = GltfBuilder("Screech destructible fire hydrant")
    g.boxes("hydrant-body", [0.88, 0.14, 0.12], [0.15, 0.02, 0.01], [
        ((0.0, 0.06, 0.0), (0.48, 0.12, 0.48)),
        ((0.0, 0.44, 0.0), (0.34, 0.66, 0.34)),
        ((0.0, 0.82, 0.0), (0.40, 0.12, 0.40)),
        ((0.0, 0.92, 0.0), (0.24, 0.12, 0.24)),
    ], metallic=0.4, roughness=0.45)
    g.boxes("nozzles", [0.88, 0.72, 0.22], [0.12, 0.08, 0.02], [
        ((0.22, 0.56, 0.0), (0.14, 0.14, 0.14)),
        ((-0.22, 0.56, 0.0), (0.14, 0.14, 0.14)),
        ((0.0, 1.00, 0.0), (0.10, 0.08, 0.10)),
    ], metallic=0.75, roughness=0.35)
    g.write(OUT / "prop-hydrant.gltf")

    # 2b. Fire Hydrant (broken)
    g = GltfBuilder("Screech broken fire hydrant")
    g.boxes("flange", [0.35, 0.16, 0.15], [0, 0, 0], [
        ((0.0, 0.06, 0.0), (0.46, 0.12, 0.46)),
        ((0.04, 0.15, -0.02), (0.24, 0.10, 0.24)),
    ])
    g.boxes("puddle", [0.20, 0.68, 0.95], [0.12, 0.42, 0.65], [
        ((0.0, 0.02, 0.0), (1.35, 0.03, 1.35)),
    ], metallic=0.1, roughness=0.15)
    g.write(OUT / "prop-hydrant-broken.gltf")

    # 3. Arena Lamp Post (intact)
    g = GltfBuilder("Screech destructible lamp post")
    g.boxes("pole", [0.20, 0.22, 0.26], [0, 0, 0], [
        ((0.0, 0.18, 0.0), (0.44, 0.36, 0.44)),
        ((0.0, 1.75, 0.0), (0.18, 3.10, 0.18)),
        ((0.42, 3.24, 0.0), (0.96, 0.14, 0.16)),
    ], metallic=0.6, roughness=0.45)
    g.boxes("globe", [1.0, 0.85, 0.42], [0.95, 0.72, 0.25], [
        ((0.76, 3.06, 0.0), (0.34, 0.22, 0.24)),
    ])
    g.write(OUT / "prop-lamp.gltf")

    # 3b. Arena Lamp Post (broken stub)
    g = GltfBuilder("Screech broken lamp post")
    g.boxes("stub", [0.22, 0.24, 0.28], [0, 0, 0], [
        ((0.0, 0.18, 0.0), (0.44, 0.36, 0.44)),
        ((0.05, 0.46, 0.02), (0.18, 0.28, 0.18)),
    ], metallic=0.6, roughness=0.5)
    g.boxes("spark-tip", [1.0, 0.75, 0.25], [0.95, 0.55, 0.10], [
        ((0.06, 0.62, 0.02), (0.10, 0.08, 0.10)),
    ])
    g.write(OUT / "prop-lamp-broken.gltf")


def patch_level_ron(colliders):
    text = LEVEL_RON.read_text()
    visual_entry = """            (
                // East overpass with twin ramps and West stunt jump ramp.
                model: "arena-overpass.gltf",
                pos: (0, 1.02, 0),
            ),"""
    if "arena-overpass.gltf" not in text:
        anchor = '                model: "arena-props.gltf",\n                pos: (0, 1.02, 0),\n            ),'
        assert anchor in text, "arena-props.gltf anchor not found in level.ron"
        text = text.replace(anchor, anchor + "\n" + visual_entry, 1)

    begin = "            // combat-arena-colliders:begin (generated by scripts/generate-arena-combat.py)"
    end = "            // combat-arena-colliders:end"
    block = "\n".join([begin] + ["            " + c + "," for c in colliders] + [end])
    if begin in text and end in text:
        s = text.index(begin)
        e = text.index(end) + len(end)
        text = text[:s] + block + text[e:]
    else:
        end_city = "            // city-colliders:end"
        assert end_city in text, "city-colliders:end not found in level.ron"
        text = text.replace(end_city, end_city + "\n" + block, 1)
    LEVEL_RON.write_text(text)
    print(f"updated {LEVEL_RON.name} with {len(colliders)} combat arena colliders")


if __name__ == "__main__":
    cols = build_overpass()
    build_props()
    patch_level_ron(cols)
