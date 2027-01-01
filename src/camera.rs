//! Critically damped spring chase camera with speed pullback and impact shake.

const SPRING_STIFFNESS: f32 = 64.0;
const SPRING_DAMPING: f32 = 16.0;
const SHAKE_DECAY: f32 = 7.5;
const MAX_PULLBACK_DIST: f32 = 1.8;
const MAX_EXTRA_FOV: f32 = 0.12;

#[derive(Clone, Debug, Default)]
pub struct SpringCamera {
    pos: glam::Vec3,
    vel: glam::Vec3,
    initialized: bool,
    shake: f32,
    shake_time: f32,
}

impl SpringCamera {
    pub fn snap(&mut self, target: glam::Vec3) {
        self.pos = target;
        self.vel = glam::Vec3::ZERO;
        self.initialized = true;
        self.shake = 0.0;
    }

    pub fn add_shake(&mut self, amount: f32) {
        if amount.is_finite() && amount > 0.0 {
            self.shake = (self.shake + amount).min(0.65);
        }
    }

    /// Advance the spring toward target and return the smoothed camera anchor + shake offset.
    pub fn step(&mut self, target: glam::Vec3, dt: f32) -> glam::Vec3 {
        if !self.initialized || !dt.is_finite() || dt <= 0.0 {
            self.snap(target);
            return target;
        }
        let step_dt = dt.min(0.05);
        let disp = target - self.pos;
        let accel = disp * SPRING_STIFFNESS - self.vel * SPRING_DAMPING;
        self.vel += accel * step_dt;
        self.pos += self.vel * step_dt;

        self.shake_time += step_dt;
        let shake_offset = if self.shake > 1e-4 {
            let s = self.shake;
            self.shake *= (-SHAKE_DECAY * step_dt).exp();
            glam::Vec3::new(
                (self.shake_time * 47.0).sin() * s * 0.45,
                (self.shake_time * 61.0).cos() * s * 0.35,
                0.0,
            )
        } else {
            self.shake = 0.0;
            glam::Vec3::ZERO
        };
        self.pos + shake_offset
    }
}

/// Compute subtle chase-camera pullback and FOV boost from vehicle speed.
pub fn speed_pullback(speed: f32) -> (f32, f32) {
    if !speed.is_finite() || speed <= 2.0 {
        return (0.0, 0.0);
    }
    let t = ((speed - 2.0) / 18.0).clamp(0.0, 1.0);
    (t * MAX_PULLBACK_DIST, t * MAX_EXTRA_FOV)
}

/// Lateral body-roll impulse magnitude for arcade cornering lean.
pub fn corner_roll_impulse(steer: f32, forward_speed: f32, dt: f32) -> f32 {
    if !steer.is_finite() || !forward_speed.is_finite() || dt <= 0.0 || forward_speed.abs() < 2.5 {
        return 0.0;
    }
    let factor = (forward_speed / 16.0).clamp(-1.0, 1.0);
    steer.clamp(-1.0, 1.0) * factor * 18.0 * dt.min(0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_camera_converges_smoothly_to_target() {
        let mut cam = SpringCamera::default();
        cam.snap(glam::Vec3::ZERO);
        let target = glam::Vec3::new(0.0, 2.0, 10.0);
        let mut pos = glam::Vec3::ZERO;
        for _ in 0..120 {
            pos = cam.step(target, 1.0 / 60.0);
        }
        assert!((pos - target).length() < 0.05, "did not converge: {pos:?}");
    }

    #[test]
    fn camera_shake_decays_toward_zero() {
        let mut cam = SpringCamera::default();
        cam.snap(glam::Vec3::ZERO);
        cam.add_shake(0.5);
        let mut last_off = 0.0;
        for _ in 0..90 {
            last_off = cam.step(glam::Vec3::ZERO, 1.0 / 60.0).length();
        }
        assert!(last_off < 0.01, "shake did not decay: {last_off}");
    }

    #[test]
    fn speed_pullback_is_zero_at_rest_and_clamped_at_top_speed() {
        assert_eq!(speed_pullback(0.0), (0.0, 0.0));
        let (d, f) = speed_pullback(100.0);
        assert!((d - MAX_PULLBACK_DIST).abs() < 1e-5);
        assert!((f - MAX_EXTRA_FOV).abs() < 1e-5);
    }
}
