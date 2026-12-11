//! Normalize Canvas gestures before applying them to screen or code coordinates.
use super::*;

pub(super) fn wheel_pixels(delta: Vec2, unit: MouseScrollUnit) -> Vec2 {
    let scale = match unit {
        MouseScrollUnit::Line => 34.,
        MouseScrollUnit::Pixel => 1.,
    };
    (delta * scale).clamp(Vec2::splat(-240.), Vec2::splat(240.))
}

#[derive(Default)]
pub(super) struct CodeScroll {
    path: Option<String>,
    rows: f32,
}
impl CodeScroll {
    pub fn take(&mut self, path: &str, pixels: f32, row_height: f32) -> isize {
        if self.path.as_deref() != Some(path) {
            self.path = Some(path.into());
            self.rows = 0.;
        }
        self.rows += pixels / row_height.max(1.);
        let whole = self.rows.trunc();
        self.rows -= whole;
        whole as isize
    }
}

pub(super) fn leave_pressed(keys: &ButtonInput<KeyCode>, typing: bool) -> bool {
    !typing
        && keys.just_pressed(KeyCode::Tab)
        && !keys.any_pressed([
            KeyCode::ShiftLeft,
            KeyCode::ShiftRight,
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::AltLeft,
            KeyCode::AltRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trackpad_pixels_stay_pixels_and_wheel_notches_are_bounded() {
        assert_eq!(
            wheel_pixels(Vec2::new(4., -12.), MouseScrollUnit::Pixel),
            Vec2::new(4., -12.)
        );
        assert_eq!(wheel_pixels(Vec2::Y, MouseScrollUnit::Line), Vec2::Y * 34.);
        assert_eq!(
            wheel_pixels(Vec2::Y * 80., MouseScrollUnit::Pixel),
            Vec2::Y * 80.
        );
        assert_eq!(
            wheel_pixels(Vec2::Y * 80., MouseScrollUnit::Line),
            Vec2::Y * 240.
        );
        let mut code = CodeScroll::default();
        assert_eq!(code.take("one.rs", 4., 17.), 0);
        assert_eq!(code.take("one.rs", 4., 17.), 0);
        assert_eq!(code.take("one.rs", 10., 17.), 1);
        assert_eq!(code.take("two.rs", 16., 17.), 0);
        assert_eq!(code.take("two.rs", -34., 17.), -1);
    }

    #[test]
    fn plain_tab_leaves_canvas_but_editor_and_modified_tab_keep_their_keys() {
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::Tab);
        assert!(leave_pressed(&keys, false));
        assert!(!leave_pressed(&keys, true));
        for modifier in [
            KeyCode::ShiftLeft,
            KeyCode::ControlLeft,
            KeyCode::SuperLeft,
            KeyCode::AltLeft,
        ] {
            keys.press(modifier);
            assert!(!leave_pressed(&keys, false));
            keys.release(modifier);
        }
    }
}
