//! Street-lamp lights. The city generator writes the lamp-head positions to
//! `data/city-lamps.ron`; the raster renderer only shades the first
//! [`blade_render::MAX_LOCAL_LIGHTS`] registered lights, so the ones nearest
//! to the player's car take those slots and the rest stay emissive-only.

use std::{fs, path::Path};

const WARM: [f32; 3] = [1.0, 0.82, 0.5];
const INTENSITY: f32 = 160.0;
const RANGE: f32 = 13.0;

pub struct Lamps {
    positions: Vec<glam::Vec3>,
    handles: Vec<blade_engine::LightHandle>,
}

impl Lamps {
    pub fn load(engine: &mut blade_engine::Engine, data_path: &Path) -> Self {
        let positions: Vec<[f32; 3]> = match fs::read(data_path.join("city-lamps.ron")) {
            Ok(bytes) => ron::de::from_bytes(&bytes).unwrap_or_else(|err| {
                log::warn!("Unable to parse city-lamps.ron: {err}");
                Vec::new()
            }),
            Err(err) => {
                log::warn!("No city-lamps.ron, lamps stay emissive-only: {err}");
                Vec::new()
            }
        };
        let positions: Vec<glam::Vec3> = positions.into_iter().map(glam::Vec3::from).collect();
        let handles = positions
            .iter()
            .take(blade_render::MAX_LOCAL_LIGHTS)
            .map(|&position| engine.add_light(Self::light(position)))
            .collect();
        Self { positions, handles }
    }

    fn light(position: glam::Vec3) -> blade_render::LocalLight {
        blade_render::LocalLight {
            position: position.into(),
            color: WARM.into(),
            intensity: INTENSITY,
            range: RANGE,
            angular: blade_render::LightAngularProfile::Spot {
                direction: [0.0, -1.0, 0.0].into(),
                inner_angle: 0.5,
                outer_angle: 1.2,
                falloff: 1.0,
            },
        }
    }

    /// Hand the light slots to the lamps closest to `focus`.
    pub fn update(&self, engine: &mut blade_engine::Engine, focus: glam::Vec3) {
        for (&handle, &index) in
            self.handles
                .iter()
                .zip(&nearest(&self.positions, focus, self.handles.len()))
        {
            engine.set_light(handle, Self::light(self.positions[index]));
        }
    }

    pub fn count(&self) -> usize {
        self.positions.len()
    }
}

/// Indices of the `count` positions closest to `focus`, nearest first.
fn nearest(positions: &[glam::Vec3], focus: glam::Vec3, count: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..positions.len()).collect();
    order.sort_by(|&a, &b| {
        positions[a]
            .distance_squared(focus)
            .total_cmp(&positions[b].distance_squared(focus))
    });
    order.truncate(count);
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_lamps_are_sorted_and_capped() {
        let lamps = [
            glam::Vec3::new(10.0, 0.0, 0.0),
            glam::Vec3::new(1.0, 0.0, 0.0),
            glam::Vec3::new(-4.0, 0.0, 0.0),
        ];
        assert_eq!(nearest(&lamps, glam::Vec3::ZERO, 2), vec![1, 2]);
        assert_eq!(nearest(&lamps, glam::Vec3::ZERO, 8).len(), 3);
    }

    #[test]
    fn shipped_lamp_file_parses_and_has_lamps() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/city-lamps.ron");
        let lamps: Vec<[f32; 3]> = ron::de::from_bytes(&fs::read(path).unwrap()).unwrap();
        assert!(lamps.len() >= blade_render::MAX_LOCAL_LIGHTS);
    }
}
