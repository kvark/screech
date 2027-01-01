//! Original Screech weapons, homing guidance, scatter spread, and arena pickups.

use crate::combat::PROJECTILE_DAMAGE;

/// Player weapon types. Cannon has infinite ammo; Seeker and Shrapnel use ammo
/// that can be replenished from arena pickup crates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeaponKind {
    #[default]
    Cannon,
    Seeker,
    Shrapnel,
}

pub const SEEKER_DAMAGE: f32 = 40.0;
pub const SEEKER_SPEED: f32 = 34.0;
pub const SEEKER_LIFETIME: f32 = 4.2;
pub const SEEKER_TURN_RATE: f32 = 3.4; // rad/s
pub const SEEKER_START_AMMO: u32 = 3;
pub const SEEKER_MAX_AMMO: u32 = 8;

pub const SHRAPNEL_PELLET_DAMAGE: f32 = 12.0;
pub const SHRAPNEL_PELLETS: usize = 5;
pub const SHRAPNEL_SPEED: f32 = 52.0;
pub const SHRAPNEL_LIFETIME: f32 = 0.75;
pub const SHRAPNEL_HALF_SPREAD_RAD: f32 = 0.175; // ~10 degrees each side
pub const SHRAPNEL_START_AMMO: u32 = 4;
pub const SHRAPNEL_MAX_AMMO: u32 = 12;

pub const PICKUP_COLLECT_RADIUS: f32 = 1.85;
pub const PICKUP_RESPAWN_SECS: f32 = 15.0;

impl WeaponKind {
    pub const ALL: [Self; 3] = [Self::Cannon, Self::Seeker, Self::Shrapnel];

    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "cannon" => Some(Self::Cannon),
            "seeker" | "rocket" => Some(Self::Seeker),
            "shrapnel" | "scatter" => Some(Self::Shrapnel),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cannon => "CANNON",
            Self::Seeker => "SEEKER",
            Self::Shrapnel => "SHRAPNEL",
        }
    }

    pub fn base_damage(self) -> f32 {
        match self {
            Self::Cannon => PROJECTILE_DAMAGE,
            Self::Seeker => SEEKER_DAMAGE,
            Self::Shrapnel => SHRAPNEL_PELLET_DAMAGE,
        }
    }

    /// Displayed per-trigger damage (all pellets combined for Shrapnel).
    pub fn display_damage(self) -> i32 {
        match self {
            Self::Cannon => PROJECTILE_DAMAGE as i32,
            Self::Seeker => SEEKER_DAMAGE as i32,
            Self::Shrapnel => (SHRAPNEL_PELLET_DAMAGE * SHRAPNEL_PELLETS as f32) as i32,
        }
    }

    pub fn model_name(self) -> &'static str {
        match self {
            Self::Cannon => "projectile.gltf",
            Self::Seeker => "rocket.gltf",
            Self::Shrapnel => "shrapnel.gltf",
        }
    }
}

/// Player weapon inventory and active selection.
#[derive(Clone, Debug)]
pub struct Arsenal {
    pub selected: WeaponKind,
    pub seeker_ammo: u32,
    pub shrapnel_ammo: u32,
}

impl Default for Arsenal {
    fn default() -> Self {
        Self {
            selected: WeaponKind::Cannon,
            seeker_ammo: SEEKER_START_AMMO,
            shrapnel_ammo: SHRAPNEL_START_AMMO,
        }
    }
}

impl Arsenal {
    pub fn ammo(&self, kind: WeaponKind) -> Option<u32> {
        match kind {
            WeaponKind::Cannon => None,
            WeaponKind::Seeker => Some(self.seeker_ammo),
            WeaponKind::Shrapnel => Some(self.shrapnel_ammo),
        }
    }

    pub fn select(&mut self, kind: WeaponKind) {
        self.selected = kind;
    }

    pub fn cycle(&mut self, delta: isize) {
        let idx = WeaponKind::ALL
            .iter()
            .position(|&k| k == self.selected)
            .unwrap_or(0) as isize;
        let len = WeaponKind::ALL.len() as isize;
        let next = (idx + delta).rem_euclid(len) as usize;
        self.selected = WeaponKind::ALL[next];
    }

    /// Consume one shot of the selected weapon if ammo is available; otherwise
    /// automatically fall back to Cannon so the player is never stuck clicking empty.
    pub fn consume_for_fire(&mut self) -> WeaponKind {
        match self.selected {
            WeaponKind::Cannon => WeaponKind::Cannon,
            WeaponKind::Seeker => {
                if self.seeker_ammo > 0 {
                    self.seeker_ammo -= 1;
                    if self.seeker_ammo == 0 {
                        self.selected = WeaponKind::Cannon;
                    }
                    WeaponKind::Seeker
                } else {
                    self.selected = WeaponKind::Cannon;
                    WeaponKind::Cannon
                }
            }
            WeaponKind::Shrapnel => {
                if self.shrapnel_ammo > 0 {
                    self.shrapnel_ammo -= 1;
                    if self.shrapnel_ammo == 0 {
                        self.selected = WeaponKind::Cannon;
                    }
                    WeaponKind::Shrapnel
                } else {
                    self.selected = WeaponKind::Cannon;
                    WeaponKind::Cannon
                }
            }
        }
    }

    pub fn add_ammo(&mut self, kind: WeaponKind, amount: u32) -> u32 {
        match kind {
            WeaponKind::Cannon => 0,
            WeaponKind::Seeker => {
                let before = self.seeker_ammo;
                self.seeker_ammo = (self.seeker_ammo + amount).min(SEEKER_MAX_AMMO);
                self.seeker_ammo - before
            }
            WeaponKind::Shrapnel => {
                let before = self.shrapnel_ammo;
                self.shrapnel_ammo = (self.shrapnel_ammo + amount).min(SHRAPNEL_MAX_AMMO);
                self.shrapnel_ammo - before
            }
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PickupKind {
    SeekerAmmo(u32),
    ShrapnelAmmo(u32),
    Repair(f32),
}

impl PickupKind {
    pub fn model_name(self) -> &'static str {
        match self {
            Self::SeekerAmmo(_) => "pickup-seeker.gltf",
            Self::ShrapnelAmmo(_) => "pickup-shrapnel.gltf",
            Self::Repair(_) => "pickup-repair.gltf",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ArenaPickup {
    pub position: [f32; 3],
    pub kind: PickupKind,
    pub cooldown: f32,
}

impl ArenaPickup {
    pub fn new(position: [f32; 3], kind: PickupKind) -> Self {
        Self {
            position,
            kind,
            cooldown: 0.0,
        }
    }

    pub fn available(&self) -> bool {
        self.cooldown <= 0.0
    }

    pub fn try_collect(&mut self, car_pos: glam::Vec3) -> bool {
        if !self.available() {
            return false;
        }
        let p = glam::Vec3::from(self.position);
        let dx = car_pos.x - p.x;
        let dz = car_pos.z - p.z;
        let dy = car_pos.y - p.y;
        if (-0.6..=2.4).contains(&dy)
            && dx * dx + dz * dz <= PICKUP_COLLECT_RADIUS * PICKUP_COLLECT_RADIUS
        {
            self.cooldown = PICKUP_RESPAWN_SECS;
            true
        } else {
            false
        }
    }

    /// Collect this pickup only if it benefits a living car.
    pub fn collect_for(
        &mut self,
        car_pos: glam::Vec3,
        arsenal: &mut Arsenal,
        health: &mut crate::combat::Combat,
    ) -> bool {
        if !health.can_control() {
            return false;
        }
        let useful = match self.kind {
            PickupKind::SeekerAmmo(n) => n > 0 && arsenal.seeker_ammo < SEEKER_MAX_AMMO,
            PickupKind::ShrapnelAmmo(n) => n > 0 && arsenal.shrapnel_ammo < SHRAPNEL_MAX_AMMO,
            PickupKind::Repair(hp) => {
                hp.is_finite() && hp > 0.0 && health.hp < crate::combat::MAX_HP
            }
        };
        useful && self.try_collect(car_pos)
    }

    /// Advance respawn cooldown. Returns true on the exact tick it becomes available again.
    pub fn tick(&mut self, dt: f32) -> bool {
        if self.cooldown > 0.0 && dt.is_finite() && dt > 0.0 {
            self.cooldown = (self.cooldown - dt).max(0.0);
            return self.cooldown == 0.0;
        }
        false
    }

    pub fn reset(&mut self) {
        self.cooldown = 0.0;
    }
}

/// Default arena pickups placed off the center spawn-to-opponent fire lane.
pub fn default_arena_pickups() -> Vec<ArenaPickup> {
    vec![
        ArenaPickup::new([7.5, 1.02, 3.0], PickupKind::SeekerAmmo(3)),
        ArenaPickup::new([-8.5, 1.02, -6.5], PickupKind::SeekerAmmo(3)),
        ArenaPickup::new([-7.5, 1.02, 8.5], PickupKind::ShrapnelAmmo(4)),
        ArenaPickup::new([8.5, 1.02, -6.5], PickupKind::ShrapnelAmmo(4)),
        ArenaPickup::new([10.0, 1.02, 10.5], PickupKind::Repair(35.0)),
        // Bonus rooftop Seeker crate on top of the East Overpass deck.
        ArenaPickup::new([12.4, 3.24, 2.0], PickupKind::SeekerAmmo(3)),
    ]
}

/// Steer a homing rocket velocity smoothly toward to_target at capped angular rate.
pub fn steer_homing(
    current_vel: glam::Vec3,
    to_target: glam::Vec3,
    speed: f32,
    max_turn_rate: f32,
    dt: f32,
) -> glam::Vec3 {
    let cur_dir = current_vel.normalize_or_zero();
    let dst_dir = to_target.normalize_or_zero();
    if cur_dir == glam::Vec3::ZERO || dst_dir == glam::Vec3::ZERO || dt <= 0.0 {
        return if cur_dir == glam::Vec3::ZERO {
            dst_dir * speed
        } else {
            cur_dir * speed
        };
    }
    let dot = cur_dir.dot(dst_dir).clamp(-1.0, 1.0);
    let angle = dot.acos();
    let max_step = max_turn_rate * dt;
    if angle <= max_step || angle < 1e-4 {
        dst_dir * speed
    } else {
        let axis = cur_dir.cross(dst_dir).normalize_or_zero();
        if axis == glam::Vec3::ZERO {
            let fallback = cur_dir.cross(glam::Vec3::Y).normalize_or(glam::Vec3::X);
            (glam::Quat::from_axis_angle(fallback, max_step) * cur_dir).normalize() * speed
        } else {
            (glam::Quat::from_axis_angle(axis, max_step) * cur_dir).normalize() * speed
        }
    }
}

/// Generate a horizontal fan of unit directions for the Shrapnel scatter weapon.
pub fn shrapnel_spread_dirs(
    forward: glam::Vec3,
    up: glam::Vec3,
    count: usize,
    half_angle_rad: f32,
) -> Vec<glam::Vec3> {
    let fwd = forward.normalize_or(glam::Vec3::Z);
    let axis = up.normalize_or(glam::Vec3::Y);
    if count <= 1 {
        return vec![fwd];
    }
    (0..count)
        .map(|i| {
            let t = i as f32 / (count - 1) as f32;
            let yaw = -half_angle_rad + t * 2.0 * half_angle_rad;
            (glam::Quat::from_axis_angle(axis, yaw) * fwd).normalize()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pickups_are_consumed_only_when_they_help() {
        let at = glam::Vec3::new(5.0, 1.0, 5.0);
        let mut arsenal = Arsenal {
            selected: WeaponKind::Cannon,
            seeker_ammo: SEEKER_MAX_AMMO,
            shrapnel_ammo: SHRAPNEL_MAX_AMMO,
        };
        let mut health = crate::combat::Combat::default();
        let mut seeker = ArenaPickup::new(at.into(), PickupKind::SeekerAmmo(3));
        let mut shrapnel = ArenaPickup::new(at.into(), PickupKind::ShrapnelAmmo(4));
        let mut repair = ArenaPickup::new(at.into(), PickupKind::Repair(35.0));

        for p in [&mut seeker, &mut shrapnel, &mut repair] {
            assert!(!p.collect_for(at, &mut arsenal, &mut health));
            assert!(p.available());
        }

        arsenal.seeker_ammo -= 2;
        assert!(seeker.collect_for(at, &mut arsenal, &mut health));
        assert!(!seeker.available());
        assert!(!shrapnel.collect_for(at, &mut arsenal, &mut health));
        assert!(!repair.collect_for(at, &mut arsenal, &mut health));

        arsenal.shrapnel_ammo -= 1;
        assert!(shrapnel.collect_for(at, &mut arsenal, &mut health));
        assert!(!shrapnel.available());
        assert!(!repair.collect_for(at, &mut arsenal, &mut health));

        health.damage(10.0);
        assert!(repair.collect_for(at, &mut arsenal, &mut health));
        assert!(!repair.available());
    }

    #[test]
    fn arsenal_consumes_ammo_and_falls_back_to_cannon() {
        let mut arsenal = Arsenal::default();
        arsenal.select(WeaponKind::Seeker);
        for _ in 0..SEEKER_START_AMMO {
            assert_eq!(arsenal.consume_for_fire(), WeaponKind::Seeker);
        }
        assert_eq!(arsenal.ammo(WeaponKind::Seeker), Some(0));
        assert_eq!(arsenal.selected, WeaponKind::Cannon);
        assert_eq!(arsenal.consume_for_fire(), WeaponKind::Cannon);
    }

    #[test]
    fn arsenal_cycles_and_caps_ammo() {
        let mut arsenal = Arsenal::default();
        arsenal.cycle(1);
        assert_eq!(arsenal.selected, WeaponKind::Seeker);
        arsenal.cycle(1);
        assert_eq!(arsenal.selected, WeaponKind::Shrapnel);
        arsenal.cycle(1);
        assert_eq!(arsenal.selected, WeaponKind::Cannon);
        arsenal.cycle(-1);
        assert_eq!(arsenal.selected, WeaponKind::Shrapnel);

        let added = arsenal.add_ammo(WeaponKind::Seeker, 99);
        assert_eq!(added, SEEKER_MAX_AMMO - SEEKER_START_AMMO);
        assert_eq!(arsenal.seeker_ammo, SEEKER_MAX_AMMO);
    }

    #[test]
    fn pickup_collects_and_respawns_after_cooldown() {
        let mut p = ArenaPickup::new([5.0, 1.0, 5.0], PickupKind::SeekerAmmo(3));
        assert!(p.available());
        assert!(!p.try_collect(glam::Vec3::new(0.0, 1.5, 0.0)));
        assert!(p.try_collect(glam::Vec3::new(5.5, 1.5, 5.5)));
        assert!(!p.available());
        assert!(!p.try_collect(glam::Vec3::new(5.0, 1.5, 5.0)));

        assert!(!p.tick(PICKUP_RESPAWN_SECS * 0.5));
        assert!(!p.available());
        assert!(p.tick(PICKUP_RESPAWN_SECS * 0.6));
        assert!(p.available());
    }

    #[test]
    fn homing_steers_toward_target_at_capped_rate() {
        let v0 = glam::Vec3::new(0.0, 0.0, SEEKER_SPEED);
        let to_target = glam::Vec3::new(10.0, 0.0, 0.0);
        let v1 = steer_homing(v0, to_target, SEEKER_SPEED, 2.0, 0.1);
        assert!((v1.length() - SEEKER_SPEED).abs() < 1e-3);
        let angle = v0.normalize().dot(v1.normalize()).clamp(-1.0, 1.0).acos();
        assert!((angle - 0.2).abs() < 1e-3);
        assert!(v1.x > 0.0);
    }

    #[test]
    fn shrapnel_spread_is_symmetric_around_forward() {
        let dirs = shrapnel_spread_dirs(
            glam::Vec3::Z,
            glam::Vec3::Y,
            SHRAPNEL_PELLETS,
            SHRAPNEL_HALF_SPREAD_RAD,
        );
        assert_eq!(dirs.len(), SHRAPNEL_PELLETS);
        assert!((dirs[2] - glam::Vec3::Z).length() < 1e-5);
        assert!((dirs[0].x + dirs[4].x).abs() < 1e-5);
        assert!(dirs[0].z > 0.9);
    }
}
