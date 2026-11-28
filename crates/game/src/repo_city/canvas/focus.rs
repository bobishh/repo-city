//! Camera motion and temporary reading space, independent of stored tile geometry.
use super::*;

pub(super) const DOUBLE_CLICK: f32 = 0.32;

#[derive(Default)]
pub(super) struct Reading {
    pub(super) expanded: Option<String>,
    pub(super) text_zoom: Option<f32>,
    last_click: Option<(String, f64)>,
    flight: Option<Flight>,
}

struct Flight {
    from: Vec2,
    to: Vec2,
    elapsed: f32,
}

impl Reading {
    pub(super) fn click(&mut self, path: &str, now: f64) -> bool {
        let double = self
            .last_click
            .take()
            .is_some_and(|(last, time)| last == path && now - time <= f64::from(DOUBLE_CLICK));
        if double {
            self.expanded = (self.expanded.as_deref() != Some(path)).then(|| path.to_owned());
            if self.expanded.is_none() {
                self.text_zoom = None;
            }
        } else {
            self.last_click = Some((path.to_owned(), now));
            if self.expanded.as_deref() != Some(path) {
                self.expanded = None;
                self.text_zoom = None;
            }
        }
        double
    }

    pub(super) fn travel(&mut self, from: Vec2, to: Vec2, delay: f32) {
        self.flight = Some(Flight {
            from,
            to,
            elapsed: -delay,
        });
    }

    pub(super) fn interrupt(&mut self) {
        self.flight = None;
        self.last_click = None;
    }

    pub(super) fn advance(&mut self, dt: f32) -> Option<(Vec2, bool)> {
        let flight = self.flight.as_mut()?;
        flight.elapsed += dt;
        if flight.elapsed <= 0. {
            return None;
        }
        let t = (flight.elapsed / 0.28).min(1.);
        let pan = flight.from.lerp(flight.to, t * t * (3. - 2. * t));
        if t == 1. {
            self.flight = None;
        }
        Some((pan, t == 1.))
    }
}
