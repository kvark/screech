#!/usr/bin/env python3
"""Generate original Screech weapon projectiles, arena pickups, and debris glTFs."""
import base64
import json
import math
import struct
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "data"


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

    def emit(self, name, color, glow, p, n, uv, idx, metallic=0.3, roughness=0.55):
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

    def boxes(self, name, color, glow, shapes, metallic=0.3, roughness=0.55):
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

    def prism_z(self, name, color, glow, z0, z1, r0, r1, sides=8, offset=(0.0, 0.0, 0.0), metallic=0.35, roughness=0.5):
        ox, oy, oz = offset
        p, n, uv, idx = [], [], [], []
        for i in range(sides):
            a0 = 2.0 * math.pi * i / sides
            a1 = 2.0 * math.pi * ((i + 1) % sides) / sides
            c0, s0 = math.cos(a0), math.sin(a0)
            c1, s1 = math.cos(a1), math.sin(a1)
            v0 = (ox + r0 * c0, oy + r0 * s0, oz + z0)
            v1 = (ox + r0 * c1, oy + r0 * s1, oz + z0)
            v2 = (ox + r1 * c1, oy + r1 * s1, oz + z1)
            v3 = (ox + r1 * c0, oy + r1 * s0, oz + z1)
            am = 0.5 * (a0 + a1)
            dz = z1 - z0
            dr = r0 - r1
            nl = math.hypot(dz, dr) or 1.0
            nx, ny, nz = math.cos(am) * dz / nl, math.sin(am) * dz / nl, dr / nl
            base = len(p)
            p.extend([v0, v1, v2, v3])
            n.extend([(nx, ny, nz)] * 4)
            uv.extend([(0, 0), (1, 0), (1, 1), (0, 1)])
            idx.extend((base + k,) for k in (0, 2, 1, 0, 3, 2))
        if r0 > 1e-4:
            center_i = len(p)
            p.append((ox, oy, oz + z0))
            n.append((0.0, 0.0, -1.0))
            uv.append((0.5, 0.5))
            ring = []
            for i in range(sides):
                a = 2.0 * math.pi * i / sides
                ring.append(len(p))
                p.append((ox + r0 * math.cos(a), oy + r0 * math.sin(a), oz + z0))
                n.append((0.0, 0.0, -1.0))
                uv.append((0.5 + 0.5 * math.cos(a), 0.5 + 0.5 * math.sin(a)))
            for i in range(sides):
                idx.extend([(center_i,), (ring[i],), (ring[(i + 1) % sides],)])
        if r1 > 1e-4:
            center_i = len(p)
            p.append((ox, oy, oz + z1))
            n.append((0.0, 0.0, 1.0))
            uv.append((0.5, 0.5))
            ring = []
            for i in range(sides):
                a = 2.0 * math.pi * i / sides
                ring.append(len(p))
                p.append((ox + r1 * math.cos(a), oy + r1 * math.sin(a), oz + z1))
                n.append((0.0, 0.0, 1.0))
                uv.append((0.5 + 0.5 * math.cos(a), 0.5 + 0.5 * math.sin(a)))
            for i in range(sides):
                idx.extend([(center_i,), (ring[(i + 1) % sides],), (ring[i],)])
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


def build_rocket():
    g = GltfBuilder("Screech seeker rocket")
    g.prism_z("fuselage", [0.18, 0.20, 0.24], [0, 0, 0], -0.45, 0.28, 0.13, 0.13, sides=8, metallic=0.5, roughness=0.4)
    g.prism_z("band", [0.95, 0.65, 0.10], [0.25, 0.12, 0.0], 0.02, 0.16, 0.138, 0.138, sides=8)
    g.prism_z("warhead", [0.92, 0.18, 0.12], [0.35, 0.05, 0.02], 0.28, 0.62, 0.13, 0.015, sides=8, metallic=0.25, roughness=0.35)
    g.boxes("fins", [0.75, 0.22, 0.14], [0.10, 0.02, 0.0], [
        ((0.20, 0.0, -0.32), (0.18, 0.035, 0.28)),
        ((-0.20, 0.0, -0.32), (0.18, 0.035, 0.28)),
        ((0.0, 0.20, -0.32), (0.035, 0.18, 0.28)),
        ((0.0, -0.20, -0.32), (0.035, 0.18, 0.28)),
    ])
    g.prism_z("thruster", [1.0, 0.72, 0.20], [1.0, 0.55, 0.08], -0.56, -0.44, 0.08, 0.11, sides=8)
    g.write(OUT / "rocket.gltf")


def build_shrapnel():
    g = GltfBuilder("Screech shrapnel slug")
    g.prism_z("core", [0.28, 0.26, 0.24], [0.15, 0.05, 0.0], -0.18, 0.05, 0.09, 0.11, sides=6, metallic=0.7, roughness=0.35)
    g.prism_z("tip", [1.0, 0.52, 0.10], [0.95, 0.35, 0.04], 0.05, 0.28, 0.11, 0.01, sides=6, metallic=0.2, roughness=0.3)
    g.boxes("flanges", [0.95, 0.38, 0.08], [0.5, 0.15, 0.0], [((0, 0, -0.04), (0.24, 0.04, 0.14))])
    g.write(OUT / "shrapnel.gltf")


def build_pickup_seeker():
    g = GltfBuilder("Screech seeker pickup")
    g.boxes("base-ring", [1.0, 0.65, 0.10], [0.85, 0.40, 0.04],
            [((x, 0.06, 0.0), (0.12, 0.10, 1.35)) for x in (-0.62, 0.62)] +
            [((0.0, 0.06, z), (1.12, 0.10, 0.12)) for z in (-0.62, 0.62)])
    g.boxes("crate", [0.20, 0.24, 0.18], [0, 0, 0], [
        ((0.0, 0.36, 0.0), (0.92, 0.54, 0.92)),
        ((0.0, 0.66, 0.0), (0.98, 0.08, 0.98)),
    ], metallic=0.35, roughness=0.6)
    g.boxes("hazard", [0.95, 0.68, 0.08], [0.30, 0.18, 0.01], [
        ((0.0, 0.36, 0.47), (0.76, 0.16, 0.04)),
        ((0.0, 0.36, -0.47), (0.76, 0.16, 0.04)),
        ((0.47, 0.36, 0.0), (0.04, 0.16, 0.76)),
        ((-0.47, 0.36, 0.0), (0.04, 0.16, 0.76)),
    ])
    g.prism_z("mini-body", [0.85, 0.85, 0.88], [0.1, 0.1, 0.1], -0.32, 0.18, 0.11, 0.11, sides=8, offset=(0.0, 0.92, 0.0))
    g.prism_z("mini-nose", [0.95, 0.18, 0.12], [0.55, 0.08, 0.04], 0.18, 0.46, 0.11, 0.015, sides=8, offset=(0.0, 0.92, 0.0))
    g.boxes("mini-fins", [0.95, 0.22, 0.14], [0.25, 0.04, 0.02], [
        ((0.0, 0.92, -0.22), (0.36, 0.04, 0.18)),
        ((0.0, 0.92, -0.22), (0.04, 0.36, 0.18)),
    ])
    g.write(OUT / "pickup-seeker.gltf")


def build_pickup_shrapnel():
    g = GltfBuilder("Screech shrapnel pickup")
    g.boxes("base-ring", [1.0, 0.38, 0.08], [0.90, 0.25, 0.03],
            [((x, 0.06, 0.0), (0.12, 0.10, 1.35)) for x in (-0.62, 0.62)] +
            [((0.0, 0.06, z), (1.12, 0.10, 0.12)) for z in (-0.62, 0.62)])
    g.boxes("drum", [0.22, 0.24, 0.28], [0, 0, 0], [
        ((0.0, 0.42, 0.0), (0.86, 0.66, 0.72)),
        ((0.0, 0.78, 0.0), (0.74, 0.10, 0.60)),
    ], metallic=0.55, roughness=0.45)
    g.boxes("shells", [1.0, 0.48, 0.08], [0.85, 0.32, 0.03], [
        ((-0.24, 0.98, 0.0), (0.12, 0.30, 0.12)),
        ((0.0, 1.04, 0.0), (0.14, 0.38, 0.14)),
        ((0.24, 0.98, 0.0), (0.12, 0.30, 0.12)),
    ])
    g.write(OUT / "pickup-shrapnel.gltf")


def build_pickup_repair():
    g = GltfBuilder("Screech repair pickup")
    g.boxes("base-ring", [0.12, 0.95, 0.38], [0.06, 0.75, 0.22],
            [((x, 0.06, 0.0), (0.12, 0.10, 1.35)) for x in (-0.62, 0.62)] +
            [((0.0, 0.06, z), (1.12, 0.10, 0.12)) for z in (-0.62, 0.62)])
    g.boxes("box", [0.82, 0.86, 0.88], [0.05, 0.08, 0.06], [
        ((0.0, 0.40, 0.0), (0.94, 0.58, 0.74)),
        ((0.0, 0.74, 0.0), (0.36, 0.10, 0.10)),
    ], metallic=0.25, roughness=0.45)
    g.boxes("cross", [0.10, 0.95, 0.32], [0.08, 0.80, 0.20], [
        ((0.0, 0.70, 0.0), (0.50, 0.05, 0.16)),
        ((0.0, 0.70, 0.0), (0.16, 0.05, 0.50)),
        ((0.0, 0.40, 0.38), (0.42, 0.14, 0.04)),
        ((0.0, 0.40, 0.38), (0.14, 0.42, 0.04)),
        ((0.0, 0.40, -0.38), (0.42, 0.14, 0.04)),
        ((0.0, 0.40, -0.38), (0.14, 0.42, 0.04)),
    ])
    g.write(OUT / "pickup-repair.gltf")


def build_debris_panel():
    g = GltfBuilder("Screech debris scrap panel")
    g.boxes("scrap", [0.24, 0.22, 0.20], [0, 0, 0], [
        ((0.0, 0.0, 0.0), (0.42, 0.05, 0.28)),
        ((0.14, 0.04, 0.04), (0.18, 0.05, 0.22)),
    ], metallic=0.65, roughness=0.55)
    g.boxes("ember-edge", [0.95, 0.35, 0.06], [0.75, 0.22, 0.02], [
        ((-0.18, 0.01, 0.0), (0.06, 0.04, 0.24)),
    ])
    g.write(OUT / "debris-panel.gltf")


if __name__ == "__main__":
    build_rocket()
    build_shrapnel()
    build_pickup_seeker()
    build_pickup_shrapnel()
    build_pickup_repair()
    build_debris_panel()
