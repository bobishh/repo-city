//! Presented geometry can retarget while moving. The book owns the resting layout.
use super::*;
use bevy::math::{Vec4, Vec4Swizzles};

const DOUBLE_CLICK: f64 = 0.32;
const CLICK_SLOP: f32 = 18.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    pub pan: Vec2,
    pub zoom: f32,
}

impl Pose {
    pub(super) fn stored(canvas: &model::Canvas) -> Self {
        Self {
            pan: canvas.pan.into(),
            zoom: canvas.zoom,
        }
    }

    fn vector(self) -> Vec4 {
        self.pan.extend(self.zoom.ln() * 1000.).extend(0.)
    }

    fn from_vector(vector: Vec4) -> Self {
        Self {
            pan: vector.xy(),
            zoom: (vector.z / 1000.).exp(),
        }
    }
}

#[derive(Default)]
pub(super) struct Reading {
    pub expanded: Option<String>,
    pub tracking: Option<String>,
    pub home: Option<Pose>,
    pub fitting: bool,
    pub text_scale: Option<f32>,
    pub focus_zoom: f32,
    click: Option<(String, Vec2, f64)>,
    camera: Option<Spring>,
    panes: HashMap<String, Spring>,
}

impl Reading {
    pub fn repeated_at(&self, point: Vec2, now: f64) -> Option<&str> {
        self.click.as_ref().and_then(|(path, origin, time)| {
            (now - *time <= DOUBLE_CLICK && point.distance_squared(*origin) <= CLICK_SLOP.powi(2))
                .then_some(path.as_str())
        })
    }

    pub fn click(&mut self, path: &str, point: Vec2, now: f64, can_expand: bool) {
        let double = self.repeated_at(point, now) == Some(path);
        if double {
            self.click = None;
            self.expanded =
                (can_expand && self.expanded.as_deref() != Some(path)).then(|| path.to_owned());
        } else {
            self.click = Some((path.to_owned(), point, now));
            if self.expanded.as_deref() != Some(path) {
                self.expanded = None;
            }
        }
        self.tracking = Some(path.to_owned());
    }

    pub fn pose(&self, base: Pose) -> Pose {
        self.camera
            .as_ref()
            .map_or(base, |camera| Pose::from_vector(camera.value))
    }

    pub fn target_pose(&self, base: Pose) -> Pose {
        self.camera
            .as_ref()
            .map_or(base, |camera| Pose::from_vector(camera.target))
    }

    pub fn move_to(&mut self, base: Pose, target: Pose) {
        self.camera
            .get_or_insert_with(|| Spring::new(base.vector()))
            .target = target.vector();
    }

    pub fn stop_camera(&mut self) {
        self.camera = None;
        self.stop_tracking();
    }

    pub fn snap_to(&mut self, pose: Pose) {
        self.camera = Some(Spring::new(pose.vector()));
    }

    pub fn stop_tracking(&mut self) {
        self.click = None;
        self.tracking = None;
    }

    pub fn rectangle(&self, tile: &model::Tile) -> model::Rect {
        self.panes.get(&tile.path).map_or_else(
            || tile.rect().unwrap(),
            |pane| model::Rect::from_vector(pane.value),
        )
    }

    pub fn retarget(&mut self, tiles: &[model::Tile], targets: &[model::Rect]) {
        let base: HashMap<_, _> = tiles
            .iter()
            .map(|tile| (tile.path.as_str(), tile.rect().unwrap().vector()))
            .collect();
        self.panes.retain(|path, pane| {
            base.get(path.as_str())
                .is_some_and(|base| pane.moving() || pane.value != *base)
        });
        for (tile, target) in tiles.iter().zip(targets) {
            let base = tile.rect().unwrap();
            if let Some(pane) = self.panes.get_mut(&tile.path) {
                pane.target = target.vector();
            } else if base != *target {
                let mut pane = Spring::new(base.vector());
                pane.target = target.vector();
                self.panes.insert(tile.path.clone(), pane);
            }
        }
    }

    pub fn advance(&mut self, dt: f32) -> bool {
        let mut changed = self
            .camera
            .as_mut()
            .is_some_and(|camera| camera.advance(dt));
        for pane in self.panes.values_mut() {
            changed |= pane.advance(dt);
        }
        changed
    }

    pub fn moving(&self) -> bool {
        self.camera.as_ref().is_some_and(Spring::moving) || self.panes.values().any(Spring::moving)
    }

    pub fn discard_base(&mut self, tiles: &[model::Tile]) {
        for tile in tiles {
            if self
                .panes
                .get(&tile.path)
                .is_some_and(|pane| pane.value == tile.rect().unwrap().vector())
            {
                self.panes.remove(&tile.path);
            }
        }
    }
}

struct Spring {
    value: Vec4,
    velocity: Vec4,
    target: Vec4,
}

impl Spring {
    fn new(value: Vec4) -> Self {
        Self {
            value,
            velocity: Vec4::ZERO,
            target: value,
        }
    }

    fn moving(&self) -> bool {
        self.value != self.target || self.velocity != Vec4::ZERO
    }

    fn advance(&mut self, dt: f32) -> bool {
        if !self.moving() || dt <= 0. {
            return false;
        }

        // Exact critically damped step. Keep velocity when a new target arrives.
        let rate = 16.;
        let dt = dt.min(0.05);
        let offset = self.value - self.target;
        let step = (self.velocity + offset * rate) * dt;
        let decay = (-rate * dt).exp();
        self.value = self.target + (offset + step) * decay;
        self.velocity = (self.velocity - step * rate) * decay;
        if (self.value - self.target).abs().max_element() < 0.2
            && self.velocity.abs().max_element() < 4.
        {
            self.value = self.target;
            self.velocity = Vec4::ZERO;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retargeting_keeps_the_displayed_position_and_velocity() {
        let mut spring = Spring::new(Vec4::ZERO);
        spring.target = Vec4::splat(600.);
        assert!(spring.advance(1. / 60.));
        let first = spring.value;
        assert!(first.x > 0. && first.x < 30.);
        let velocity = spring.velocity;
        spring.target = Vec4::splat(1200.);
        assert_eq!(spring.value, first);
        assert_eq!(spring.velocity, velocity);
        assert!(spring.advance(1. / 60.));
        assert!(spring.value.x > first.x && spring.value.x < 90.);
    }
}
