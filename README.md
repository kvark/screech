# Rusted-Metal (Screech)

Twisted Metal 2 remake on [Blade](https://github.com/kvark/blade).

Current playable slice: **one driveable car in a walled arena**, a parked opponent mecho with HP, and a simple physics projectile. Adapted from Blade's `examples/vehicle`. The arena uses a TM2-inspired look: a saturated blue sky with clouds, flat cheerful lighting, tall colored walls, and a low-poly monument past the parked target.

## Requirements

- Rust 1.92+ (tested with 1.98)
- Vulkan-capable GPU (or lavapipe for headless CPU Vulkan)

## Run

From the crate root:

```bash
cargo run --release
```

### Headless / lavapipe (CI / Cloud Agents)

Lavapipe has **no ray-query**, so Screech defaults to `RenderBackend::Rasterizer`. Optional ray tracing:

```bash
SCREECH_RT=1 cargo run --release   # requires a ray-query capable device
```

CPU Vulkan + virtual display:

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  xvfb-run -a cargo run --release
```

### Smoke mode (CI-friendly)

Initializes the engine, loads assets (including a parked opponent), ticks physics,
renders a few frames (including one projectile fired toward the opponent), then
**exits 0**. Prefer this over wrapping the infinite game loop in `timeout` (exit 124).

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  xvfb-run -a cargo run --release -- --smoke
# or: SCREECH_SMOKE=1 ...
```

### Screenshot (native)

Renders a fixed number of settle frames at 1280x720 with decorations off, then exits. Combat is not exercised. Capture the X11/Xvfb framebuffer on the last frames (for example with `ffmpeg -f x11grab`):

`--screenshot` uses a pulled-back camera so the full landmark fits; `--screenshot-play` uses the play chase camera. `scripts/capture-screenshot.sh` wraps either (pass `--play` for the latter).

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  xvfb-run -a -s '-screen 0 1280x720x24' ./target/release/screech --screenshot docs/screenshots/after.png
```

## Controls

| Key | Action |
|-----|--------|
| W / S or ↑ / ↓ | Drive forward / reverse |
| A / D or ← / → | Steer |
| Space | Jump impulse |
| `F` | Fire projectile |
| `,` / `.` | Roll left / right |
| R | Restart arena (restore target, clear shots, reset car) |
| P | Debug: cycle the player car through clean / dented / wrecked hulls (`--player-hp N` starts in a given state) |
| Esc | Quit |

On-arena HUD (Twisted Metal 2-inspired): a green radar (player, target, charge pad, landmark), a high-contrast **SCREECH** title, an **Enemies: N** banner with target HP, large **weapon** damage (25, or 50 when overcharge is armed), and a **TURBO — unavailable** label — turbo is not implemented, so the HUD does not invent a number. Charge-pad prompts and restart hints use the same style. The right-side debug panel still has objective text, **Restart arena**, and camera/dynamics tweaks. Respawn only resets the car; Restart restores the entire encounter.

## Arena / combat

- Flat ground plus four wall cuboids (`data/level.ron` colliders; short curb meshes in `ground.gltf`, tall colored walls in `arena-walls.gltf`).
- A visual-only monument tower (`landmark-tower.gltf`) past the parked opponent, under a Radiance HDR arcade sky (`tm2-sky.hdr`). Lighting is data-driven via `level.ron` (`light_dir`, `light_color`, `ambient_color`) applied through `Engine::set_raster_config`.
- Parked opponent mecho ahead of spawn (+Z), red tint, **100 HP**.
- `F` spawns a small dynamic ball (`data/projectile.gltf`) ahead of the car with forward velocity + CCD.
- Projectile contact with the opponent deals **25 damage** and despawns the shot; at 0 HP the opponent is marked destroyed (dark tint, no further hits).
- The cyan overcharge pad left of the target is optional. Drive over it to arm one 50-damage shot; standard shots still deal 25. Firing spends the charge even if you miss. Restart restores the pad.
- Destroying the target clears the current arena slice. Use **Restart arena** or `R` to replay without relaunching.
- Projectiles also despawn on lifetime (~3s) or contact with ground/walls/other bodies (short grace so the shot clears the chassis).

## CI

Workflow definition lives at `.github/workflows/ci.yml`. On PR/push to `main` it:

1. Installs mesa lavapipe, vulkan-tools, Xvfb, and windowing libs on `ubuntu-latest`
2. Checks formatting and runs `cargo test --release --locked`
3. Runs `cargo build --release --locked`
4. Runs `./target/release/screech --smoke` under `VK_ICD_FILENAMES=…/lvp_icd.json` + `xvfb-run -a`

## Layout

- `src/cars.rs` - car body types, team liveries, HP damage states (meshes from `scripts/generate-cars.py`)
- `src/lamps.rs` - street-lamp lights; the eight lamps nearest the car get the renderer's local-light slots (positions from `data/city-lamps.ron`)
- `src/main.rs`, `src/config.rs` — game loop and RON config types (from Blade vehicle example)
- `data/` — level + vehicle assets (`level.ron`, `raceFuture.ron`, glTF/GLB, ground, projectile)

Data path is resolved via `CARGO_MANIFEST_DIR`. Shader path comes from `blade_render::shader_dir()` (WGSL shipped in the `blade-render` crate).

## Arena art and design

The baseline is an open, flat test arena with kit parts and a parked target. The
original graphite/cyan charge pad adds a readable pickup and a reason to steer
rather than just fire from spawn. Its flat, non-colliding mesh is generated by
`python3 scripts/generate-charge-pad.py`. Sky, tall walls, and the monument tower
are generated by `python3 scripts/generate-tm2-look.py`. No external artwork is imported.

### City blocks

`python3 scripts/generate-city.py` builds the original city that lines the arena:
modular shopfront buildings (awnings, windows, balconies, rooftop tanks and
signs with made-up shop names), a second skyline row behind them, sidewalks with
curbs, lit street lamps and prop clutter (hydrants, bins, benches, barriers,
crates, cones, bollards). Buildings and the +z low shop row are visual only; the
lamps and larger props carry simple cuboid colliders that the script writes
between the `city-colliders` markers in `data/level.ron`. Lamp heads are
emissive and, because the raster renderer shades at most eight local lights, the
eight lamps closest to the car also cast light. Re-run the script after editing
it and commit the regenerated `data/city-*` and `level.ron`.

[Twisted Metal 2](https://store.playstation.com/en-us/concept/10008368/) is the
closest design reference: special pickups give reasons to route through the
arena. The [original Twisted Metal manual](https://secure.cdn.us.playstation.com/manuals/classic/games/twisted-metal-manual-en.pdf)
is a useful reference for keeping arenas open-ended rather than turning them
into races. This slice retains a straightforward target encounter without
imitating specific characters, weapons, or levels.

## Credits

- Engine: [Blade](https://github.com/kvark/blade) (MIT) — `blade-engine` / `blade-render` from git (main)
- Vehicle example + assets (`raceFuture.ron`, `ground.*`, `orange_light_grid.png`) from Blade's `examples/vehicle` (MIT)
- Render shaders via `blade_render::shader_dir()` (MIT, packaged in `blade-render`)

## Status

Combat arena slice: driveable car, parked opponent with HP, solid/visible walls, simple projectile, CI smoke.
