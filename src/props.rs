//! Destructible arena props (barriers, fire hydrants, freestanding lamp posts).

use crate::vfx::Vfx;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Barrier,
    Hydrant,
    LampPost,
}

impl PropKind {
    pub fn intact_model(self) -> &'static str {
        match self {
            Self::Barrier => "prop-barrier.gltf",
            Self::Hydrant => "prop-hydrant.gltf",
            Self::LampPost => "prop-lamp.gltf",
        }
    }

    pub fn broken_model(self) -> &'static str {
        match self {
            Self::Barrier => "prop-barrier-broken.gltf",
            Self::Hydrant => "prop-hydrant-broken.gltf",
            Self::LampPost => "prop-lamp-broken.gltf",
        }
    }

    pub fn collider_half(self) -> [f32; 3] {
        match self {
            Self::Barrier => [0.92, 0.45, 0.30],
            Self::Hydrant => [0.28, 0.50, 0.28],
            Self::LampPost => [0.25, 1.65, 0.25],
        }
    }

    pub fn collider_y_offset(self) -> f32 {
        self.collider_half()[1]
    }
}

pub struct DestructibleProp {
    pub position: [f32; 3],
    pub yaw_deg: f32,
    pub kind: PropKind,
    pub intact: bool,
    pub handle: Option<blade_engine::ObjectHandle>,
    pub rubble_handle: Option<blade_engine::ObjectHandle>,
}

impl DestructibleProp {
    pub fn new(position: [f32; 3], yaw_deg: f32, kind: PropKind) -> Self {
        Self {
            position,
            yaw_deg,
            kind,
            intact: true,
            handle: None,
            rubble_handle: None,
        }
    }

    fn transform(&self) -> blade_engine::Transform {
        blade_engine::Transform {
            position: self.position.into(),
            orientation: glam::Quat::from_rotation_y(self.yaw_deg.to_radians()).into(),
        }
    }

    pub fn spawn_intact(&mut self, engine: &mut blade_engine::Engine) {
        let half = self.kind.collider_half();
        let config = blade_engine::config::Object {
            name: format!("prop/{:?}", self.kind),
            visuals: vec![blade_engine::config::Visual {
                model: self.kind.intact_model().to_string(),
                ..Default::default()
            }],
            colliders: vec![blade_engine::config::Collider {
                density: 40.0,
                shape: blade_engine::config::Shape::Cuboid { half: half.into() },
                friction: 0.8,
                restitution: 0.0,
                pos: [0.0, self.kind.collider_y_offset(), 0.0].into(),
                rot: [0.0; 3].into(),
            }],
            additional_mass: None,
        };
        self.handle =
            Some(engine.add_object(&config, self.transform(), blade_engine::DynamicInput::Empty));
        self.intact = true;
    }

    /// Break the prop, replacing it with non-blocking rubble and spawning VFX + debris.
    pub fn smash(&mut self, engine: &mut blade_engine::Engine, vfx: &mut Vfx) -> bool {
        if !self.intact {
            return false;
        }
        self.intact = false;
        if let Some(h) = self.handle.take() {
            engine.remove_object(h);
        }
        let rubble_cfg = blade_engine::config::Object {
            name: format!("prop/{:?}/broken", self.kind),
            visuals: vec![blade_engine::config::Visual {
                model: self.kind.broken_model().to_string(),
                ..Default::default()
            }],
            colliders: Vec::new(),
            additional_mass: None,
        };
        self.rubble_handle = Some(engine.add_object(
            &rubble_cfg,
            self.transform(),
            blade_engine::DynamicInput::Empty,
        ));
        let pos = glam::Vec3::from(self.position) + glam::Vec3::Y * 0.45;
        match self.kind {
            PropKind::Barrier => {
                vfx.hit_sparks(engine, pos, 30);
                vfx.spawn_debris(engine, pos, 4);
            }
            PropKind::Hydrant => {
                vfx.water_burst(engine, pos);
                vfx.hit_sparks(engine, pos, 18);
                vfx.spawn_debris(engine, pos, 2);
            }
            PropKind::LampPost => {
                vfx.hit_sparks(engine, pos + glam::Vec3::Y * 1.2, 40);
                vfx.spawn_debris(engine, pos + glam::Vec3::Y * 0.8, 3);
            }
        }
        log::info!("Smashed {:?} at {:?}", self.kind, self.position);
        true
    }

    pub fn reset(&mut self, engine: &mut blade_engine::Engine) {
        if let Some(h) = self.rubble_handle.take() {
            engine.remove_object(h);
        }
        if self.handle.is_none() {
            self.spawn_intact(engine);
        }
    }
}

/// Curated arena destructible props — all placed clear of the center fire lane and ramps.
pub fn default_arena_props() -> Vec<DestructibleProp> {
    vec![
        DestructibleProp::new([-4.8, 1.02, 7.5], 15.0, PropKind::Barrier),
        DestructibleProp::new([5.2, 1.02, 7.5], -15.0, PropKind::Barrier),
        DestructibleProp::new([-5.5, 1.02, -5.0], -10.0, PropKind::Barrier),
        DestructibleProp::new([5.5, 1.02, -5.0], 10.0, PropKind::Barrier),
        DestructibleProp::new([-8.6, 1.02, 3.2], 0.0, PropKind::Hydrant),
        DestructibleProp::new([7.6, 1.02, 9.2], 0.0, PropKind::Hydrant),
        DestructibleProp::new([-8.8, 1.02, -10.5], 0.0, PropKind::Hydrant),
        DestructibleProp::new([-6.8, 1.02, 12.2], 90.0, PropKind::LampPost),
        DestructibleProp::new([6.8, 1.02, 12.2], -90.0, PropKind::LampPost),
        DestructibleProp::new([7.0, 1.02, -10.8], -90.0, PropKind::LampPost),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn every_prop_model_exists_on_disk() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        for kind in [PropKind::Barrier, PropKind::Hydrant, PropKind::LampPost] {
            assert!(data.join(kind.intact_model()).exists());
            assert!(data.join(kind.broken_model()).exists());
        }
        assert!(data.join("arena-overpass.gltf").exists());
    }

    #[test]
    fn city_buildings_level_reference_is_a_binary_gltf() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let level = std::fs::read_to_string(root.join("data/level.ron")).unwrap();
        assert!(level.contains("\"city-buildings.glb\""));
        assert!(!level.contains("\"city-buildings.gltf\""));
        let data = std::fs::read(root.join("data/city-buildings.glb")).unwrap();
        assert_eq!(&data[..4], b"glTF");
        assert_eq!(u32::from_le_bytes(data[4..8].try_into().unwrap()), 2);
        assert_eq!(
            u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize,
            data.len()
        );
    }

    #[test]
    fn default_props_keep_center_fire_lane_clear() {
        for p in default_arena_props() {
            let in_center_lane =
                p.position[0].abs() < 2.5 && (-2.0..=10.0).contains(&p.position[2]);
            assert!(!in_center_lane, "prop {:?} blocks center lane", p.position);
        }
    }
}
