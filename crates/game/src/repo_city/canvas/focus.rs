//! Presented geometry can retarget while moving. The book owns the resting layout.
use super::*;
use bevy::math::{Vec4, Vec4Swizzles};

#[derive(Default)]
pub(super) struct Reading {
    pub tracking: Option<String>,
    pub overview_scale: f32,
    pub fitting: bool,
    camera: Option<Spring>,
    panes: HashMap<String, Spring>,
}

impl Reading {
    pub fn pan(&self, base: Vec2) -> Vec2 {
        self.camera
            .as_ref()
            .map_or(base, |camera| camera.value.xy())
    }

    pub fn move_to(&mut self, base: Vec2, target: Vec2) {
        self.camera
            .get_or_insert_with(|| Spring::new(base.extend(0.).extend(0.)))
            .target = target.extend(0.).extend(0.);
    }

    pub fn stop_camera(&mut self) {
        self.camera = None;
        self.tracking = None;
    }

    pub fn snap_to(&mut self, pan: Vec2) {
        self.camera = Some(Spring::new(pan.extend(0.).extend(0.)));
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
