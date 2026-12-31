//! Combat visual effects: blade-particle sparks, smoke, fire, spray, and flying debris.

use crate::cars;
use blade_engine::blade_particle::{
    ColorConfig, Emitter, EmitterShape, ParticleConfig, ParticleEffect,
};

const MAX_DEBRIS: usize = 24;
const DEBRIS_LIFETIME: f32 = 5.0;
const RAM_MIN_SPEED: f32 = 5.0;
const RAM_MAX_DAMAGE: f32 = 30.0;

struct DebrisPiece {
    handle: blade_engine::ObjectHandle,
    age: f32,
}

/// GPU particle handles and live dynamic scrap panels.
pub struct Vfx {
    sparks: usize,
    smoke: usize,
    fire: usize,
    spray: usize,
    debris: Vec<DebrisPiece>,
    emit_accum: f32,
    rng_state: u32,
}

impl Vfx {
    pub fn new(engine: &mut blade_engine::Engine) -> Self {
        let sparks = engine.create_particle_system(
            "screech/sparks",
            &ParticleEffect {
                capacity: 512,
                emitter: Emitter {
                    rate: 0.0,
                    burst_count: 24,
                    shape: EmitterShape::Sphere { radius: 0.25 },
                    cone_angle: std::f32::consts::PI,
                },
                particle: ParticleConfig {
                    life: [0.18, 0.48],
                    speed: [4.5, 13.5],
                    scale: [0.07, 0.16],
                    color: ColorConfig::Palette(vec![
                        [255, 250, 180, 255],
                        [255, 200, 60, 255],
                        [255, 115, 25, 255],
                    ]),
                },
            },
        );
        let smoke = engine.create_particle_system(
            "screech/smoke",
            &ParticleEffect {
                capacity: 640,
                emitter: Emitter {
                    rate: 0.0,
                    burst_count: 6,
                    shape: EmitterShape::Sphere { radius: 0.35 },
                    cone_angle: 0.55,
                },
                particle: ParticleConfig {
                    life: [0.65, 1.45],
                    speed: [1.4, 3.6],
                    scale: [0.24, 0.56],
                    color: ColorConfig::Palette(vec![
                        [55, 55, 60, 215],
                        [85, 82, 78, 195],
                        [125, 118, 110, 175],
                    ]),
                },
            },
        );
        if let Some(sys) = engine.particle_system_mut(smoke) {
            sys.axis = [0.0, 1.0, 0.0];
        }
        let fire = engine.create_particle_system(
            "screech/fire",
            &ParticleEffect {
                capacity: 512,
                emitter: Emitter {
                    rate: 0.0,
                    burst_count: 10,
                    shape: EmitterShape::Sphere { radius: 0.40 },
                    cone_angle: 0.70,
                },
                particle: ParticleConfig {
                    life: [0.25, 0.65],
                    speed: [1.8, 5.2],
                    scale: [0.22, 0.48],
                    color: ColorConfig::Palette(vec![
                        [255, 240, 110, 255],
                        [255, 150, 25, 250],
                        [235, 60, 15, 240],
                    ]),
                },
            },
        );
        if let Some(sys) = engine.particle_system_mut(fire) {
            sys.axis = [0.0, 1.0, 0.0];
        }
        let spray = engine.create_particle_system(
            "screech/spray",
            &ParticleEffect {
                capacity: 320,
                emitter: Emitter {
                    rate: 0.0,
                    burst_count: 28,
                    shape: EmitterShape::Sphere { radius: 0.25 },
                    cone_angle: 0.45,
                },
                particle: ParticleConfig {
                    life: [0.45, 1.05],
                    speed: [4.0, 9.5],
                    scale: [0.16, 0.34],
                    color: ColorConfig::Palette(vec![
                        [190, 240, 255, 230],
                        [110, 205, 255, 210],
                        [235, 250, 255, 200],
                    ]),
                },
            },
        );
        if let Some(sys) = engine.particle_system_mut(spray) {
            sys.axis = [0.0, 1.0, 0.0];
        }
        Self {
            sparks,
            smoke,
            fire,
            spray,
            debris: Vec::new(),
            emit_accum: 0.0,
            rng_state: 0x5C8E_EC41,
        }
    }

    fn next_unit(&mut self) -> f32 {
        // Fast deterministic xorshift32 in [0, 1).
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = x;
        (x & 0x00FF_FFFF) as f32 / 16_777_216.0
    }

    pub fn hit_sparks(&mut self, engine: &mut blade_engine::Engine, pos: glam::Vec3, count: u32) {
        engine.particle_burst(self.sparks, count, pos.into());
    }

    pub fn rocket_trail(&mut self, engine: &mut blade_engine::Engine, pos: glam::Vec3) {
        engine.particle_burst(self.smoke, 4, pos.into());
        engine.particle_burst(self.fire, 2, pos.into());
    }

    pub fn explosion(&mut self, engine: &mut blade_engine::Engine, pos: glam::Vec3) {
        engine.particle_burst(self.fire, 42, pos.into());
        engine.particle_burst(self.sparks, 48, pos.into());
        engine.particle_burst(self.smoke, 28, (pos + glam::Vec3::Y * 0.4).into());
    }

    #[allow(dead_code)]
    pub fn water_burst(&mut self, engine: &mut blade_engine::Engine, pos: glam::Vec3) {
        engine.particle_burst(self.spray, 44, (pos + glam::Vec3::Y * 0.4).into());
    }

    /// Spawn dynamic flying metal panels that bounce across the plaza.
    pub fn spawn_debris(
        &mut self,
        engine: &mut blade_engine::Engine,
        origin: glam::Vec3,
        count: usize,
    ) {
        let config = debris_object_config();
        for i in 0..count {
            while self.debris.len() >= MAX_DEBRIS {
                let oldest = self.debris.remove(0);
                engine.remove_object(oldest.handle);
            }
            let angle =
                (i as f32 / count.max(1) as f32) * std::f32::consts::TAU + self.next_unit() * 0.7;
            let speed = 4.0 + self.next_unit() * 6.5;
            let lift = 4.5 + self.next_unit() * 5.0;
            let vel = debris_velocity(angle, speed, lift);
            let ang_vel = glam::Vec3::new(
                (self.next_unit() - 0.5) * 14.0,
                (self.next_unit() - 0.5) * 14.0,
                (self.next_unit() - 0.5) * 14.0,
            );
            let offset = glam::Vec3::new(
                angle.cos() * 0.6,
                0.7 + self.next_unit() * 0.4,
                angle.sin() * 0.6,
            );
            let handle = engine.add_object(
                &config,
                blade_engine::Transform {
                    position: (origin + offset).into(),
                    ..Default::default()
                },
                blade_engine::DynamicInput::Full,
            );
            engine.set_velocity(handle, vel.into(), ang_vel.into());
            self.debris.push(DebrisPiece { handle, age: 0.0 });
        }
    }

    /// Emit continuous smoke (dented) or fire + smoke (wrecked) from damaged vehicles
    /// and age out old flying debris.
    pub fn update(
        &mut self,
        engine: &mut blade_engine::Engine,
        dt: f32,
        vehicles: &[(glam::Vec3, cars::Damage)],
    ) {
        if dt.is_finite() && dt > 0.0 {
            self.emit_accum += dt;
            let step = 0.05;
            while self.emit_accum >= step {
                self.emit_accum -= step;
                for &(pos, damage) in vehicles {
                    let (smoke_n, fire_n) = damage_emit_counts(damage);
                    let hood = pos + glam::Vec3::Y * 0.65;
                    if smoke_n > 0 {
                        engine.particle_burst(
                            self.smoke,
                            smoke_n,
                            (hood + glam::Vec3::Y * 0.25).into(),
                        );
                    }
                    if fire_n > 0 {
                        engine.particle_burst(self.fire, fire_n, hood.into());
                    }
                }
            }

            let mut i = 0;
            while i < self.debris.len() {
                self.debris[i].age += dt;
                if self.debris[i].age >= DEBRIS_LIFETIME {
                    let removed = self.debris.swap_remove(i);
                    engine.remove_object(removed.handle);
                } else {
                    i += 1;
                }
            }
        }
    }

    pub fn clear_debris(&mut self, engine: &mut blade_engine::Engine) {
        for piece in self.debris.drain(..) {
            engine.remove_object(piece.handle);
        }
    }
}

fn debris_object_config() -> blade_engine::config::Object {
    blade_engine::config::Object {
        name: "vfx/debris".to_string(),
        visuals: vec![blade_engine::config::Visual {
            model: "debris-panel.gltf".to_string(),
            ..Default::default()
        }],
        colliders: vec![blade_engine::config::Collider {
            density: 18.0,
            shape: blade_engine::config::Shape::Cuboid {
                half: [0.22, 0.05, 0.16].into(),
            },
            friction: 0.65,
            restitution: 0.25,
            pos: [0.0; 3].into(),
            rot: [0.0; 3].into(),
        }],
        additional_mass: None,
    }
}

/// Per-tick (20 Hz) particle counts for (smoke, fire) given a car damage state.
pub fn damage_emit_counts(damage: cars::Damage) -> (u32, u32) {
    match damage {
        cars::Damage::Clean => (0, 0),
        cars::Damage::Dented => (3, 0),
        cars::Damage::Wrecked => (5, 7),
    }
}

pub fn debris_velocity(angle: f32, horizontal_speed: f32, vertical_speed: f32) -> glam::Vec3 {
    glam::Vec3::new(
        angle.cos() * horizontal_speed,
        vertical_speed,
        angle.sin() * horizontal_speed,
    )
}

/// Crash damage from a high-speed car-to-car ram.
pub fn ram_damage(relative_speed: f32) -> f32 {
    if !relative_speed.is_finite() || relative_speed < RAM_MIN_SPEED {
        return 0.0;
    }
    ((relative_speed - RAM_MIN_SPEED) * 2.2).min(RAM_MAX_DAMAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_fx_scales_from_clean_to_dented_to_wrecked() {
        assert_eq!(damage_emit_counts(cars::Damage::Clean), (0, 0));
        let (dented_smoke, dented_fire) = damage_emit_counts(cars::Damage::Dented);
        assert!(dented_smoke > 0 && dented_fire == 0);
        let (wreck_smoke, wreck_fire) = damage_emit_counts(cars::Damage::Wrecked);
        assert!(wreck_smoke >= dented_smoke && wreck_fire > 0);
    }

    #[test]
    fn ram_damage_ignores_gentle_nudges_and_caps_heavy_crashes() {
        assert_eq!(ram_damage(0.0), 0.0);
        assert_eq!(ram_damage(4.9), 0.0);
        assert_eq!(ram_damage(f32::NAN), 0.0);
        assert!(ram_damage(10.0) > 0.0 && ram_damage(10.0) < RAM_MAX_DAMAGE);
        assert_eq!(ram_damage(80.0), RAM_MAX_DAMAGE);
    }
}
