//! Resolve each driving axis from its most recently pressed physical key.

use winit::keyboard::KeyCode;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Throttle,
    Steering,
}

impl Axis {
    pub fn for_key(key: KeyCode) -> Option<Self> {
        use KeyCode::*;
        match key {
            KeyW | ArrowUp | KeyS | ArrowDown => Some(Self::Throttle),
            KeyA | ArrowLeft | KeyD | ArrowRight => Some(Self::Steering),
            _ => None,
        }
    }

    fn value(self, key: KeyCode) -> Option<f32> {
        use KeyCode::*;
        match (self, key) {
            (Self::Throttle, KeyW | ArrowUp) => Some(100.0),
            (Self::Throttle, KeyS | ArrowDown) => Some(-20.0),
            (Self::Steering, KeyA | ArrowLeft) => Some(1.0),
            (Self::Steering, KeyD | ArrowRight) => Some(-1.0),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct DriveInput {
    // At most eight physical keys. Order, including aliases, matters on release.
    held: Vec<KeyCode>,
}

impl DriveInput {
    fn value(&self, axis: Axis) -> f32 {
        self.held
            .iter()
            .rev()
            .find_map(|&key| axis.value(key))
            .unwrap_or(0.0)
    }

    pub fn update(&mut self, key: KeyCode, axis: Axis, pressed: bool) -> Option<f32> {
        debug_assert!(Axis::for_key(key) == Some(axis));
        let before = self.value(axis);
        if let Some(i) = self.held.iter().position(|&held| held == key) {
            if !pressed {
                self.held.remove(i);
            }
        } else if pressed {
            self.held.push(key);
        }
        let after = self.value(axis);
        (after != before).then_some(after)
    }

    pub fn clear(&mut self) {
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::{Axis, DriveInput};
    use winit::keyboard::KeyCode::*;

    #[test]
    fn throttle_resumes_the_still_held_direction_in_press_order() {
        let mut input = DriveInput::default();
        let axis = Axis::Throttle;
        assert_eq!(input.update(KeyW, axis, true), Some(100.0));
        assert_eq!(input.update(KeyS, axis, true), Some(-20.0));
        assert_eq!(input.update(KeyW, axis, true), None); // duplicate press
        assert_eq!(input.update(ArrowUp, axis, true), Some(100.0));
        assert_eq!(input.update(ArrowUp, axis, false), Some(-20.0));
        assert_eq!(input.update(KeyS, axis, false), Some(100.0));
        assert_eq!(input.update(KeyW, axis, false), Some(0.0));
    }

    #[test]
    fn a_released_alias_does_not_stop_the_other_or_affect_steering() {
        let mut input = DriveInput::default();
        let (throttle, steering) = (Axis::Throttle, Axis::Steering);
        assert_eq!(input.update(ArrowUp, throttle, true), Some(100.0));
        assert_eq!(input.update(KeyW, throttle, true), None);
        assert_eq!(input.update(KeyA, steering, true), Some(1.0));
        assert_eq!(input.update(KeyD, steering, true), Some(-1.0));
        assert_eq!(input.update(KeyW, throttle, false), None);
        assert_eq!(input.value(throttle), 100.0);
        assert_eq!(input.update(KeyD, steering, false), Some(1.0));
        assert_eq!(input.update(KeyA, steering, false), Some(0.0));
        assert_eq!(input.update(ArrowUp, throttle, false), Some(0.0));
    }

    #[test]
    fn clearing_both_axes_discards_stale_releases() {
        let mut input = DriveInput::default();
        input.update(KeyW, Axis::Throttle, true);
        input.update(KeyA, Axis::Steering, true);
        input.clear();
        assert_eq!(input.value(Axis::Throttle), 0.0);
        assert_eq!(input.value(Axis::Steering), 0.0);
        assert_eq!(input.update(KeyW, Axis::Throttle, false), None);
        assert_eq!(input.update(KeyA, Axis::Steering, false), None);
        assert_eq!(input.update(KeyS, Axis::Throttle, true), Some(-20.0));
    }
}
