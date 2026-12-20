//! Native render policy for the City and its repository picker.
use std::time::Duration;

use bevy::winit::{UpdateMode, WinitSettings};

use super::*;

const IDLE_INTERVAL: Duration = Duration::from_millis(85);
const BACKGROUND_INTERVAL: Duration = Duration::from_millis(200);
const SETTLE: f64 = 0.4;

pub(super) fn install(app: &mut App) {
    app.insert_resource(WinitSettings {
        focused_mode: UpdateMode::reactive(IDLE_INTERVAL),
        unfocused_mode: UpdateMode::reactive_low_power(BACKGROUND_INTERVAL),
    })
    .add_systems(Startup, |mut commands: Commands| {
        commands.spawn((
            Camera2d,
            Camera {
                is_active: false,
                ..default()
            },
            Msaa::Off,
            PickerCamera,
        ));
    })
    .add_systems(PostUpdate, shadows)
    .add_systems(Last, pace);
}

fn shadows(
    camera: Query<&Camera, PlayerCamera>,
    navigation: Res<city_navigation::Navigation>,
    mut sun: Query<&mut DirectionalLight, With<CitySun>>,
) {
    let enabled = camera.single().is_ok_and(|camera| camera.is_active)
        && navigation.overview_level() != Some(city_navigation::Overview::Project);
    if let Ok(mut light) = sun.single_mut()
        && light.shadow_maps_enabled != enabled
    {
        light.shadow_maps_enabled = enabled;
    }
}

#[derive(Default)]
struct Activity {
    eye: Option<Transform>,
    tablet: Option<Transform>,
    active_until: f64,
}

impl Activity {
    fn focused_mode(&mut self, now: f64, has_city: bool, active: bool) -> UpdateMode {
        if active {
            self.active_until = now + SETTLE;
        }
        if has_city && now < self.active_until {
            UpdateMode::Continuous
        } else {
            UpdateMode::reactive(IDLE_INTERVAL)
        }
    }
}

fn pace(
    mut settings: ResMut<WinitSettings>,
    mut activity: Local<Activity>,
    time: Res<Time<Real>>,
    repo: Res<Repo>,
    input: (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    motion: Res<AccumulatedMouseMotion>,
    eye: Query<&Transform, PlayerCamera>,
    tablet: Query<(&Transform, &Visibility), With<android::ViewTablet>>,
    canvas: Res<canvas::Canvas>,
    listing: Res<listing::Listing>,
    filter: Res<file_facade::ChangesOnly>,
    debris: Query<(), With<physics::Lifetime>>,
) {
    let eye = eye.single().ok().copied();
    let tablet = tablet
        .single()
        .ok()
        .filter(|(_, visible)| **visible != Visibility::Hidden)
        .map(|(pose, _)| *pose);
    let moved = std::mem::replace(&mut activity.eye, eye) != eye;
    let tablet_moved = std::mem::replace(&mut activity.tablet, tablet) != tablet;
    // The City update chain is paused while Canvas owns the scene.
    let animating = if canvas.is_open() {
        canvas.animating()
    } else {
        moved
            || listing.water_on()
            || filter.animation_progress() != f32::from(filter.enabled)
            || !debris.is_empty()
    };
    let active = animating
        || tablet_moved
        || input.0.get_pressed().next().is_some()
        || input.1.get_pressed().next().is_some()
        || motion.delta != Vec2::ZERO
        || repo.is_changed();
    let mode = activity.focused_mode(time.elapsed_secs_f64(), !repo.0.files.is_empty(), active);
    if settings.focused_mode != mode {
        settings.focused_mode = mode;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_wakes_the_city_and_idle_activity_expires() {
        let mut activity = Activity::default();
        let idle = UpdateMode::reactive(IDLE_INTERVAL);
        assert_eq!(activity.focused_mode(0., false, true), idle);
        assert_eq!(activity.focused_mode(1., true, false), idle);
        assert_eq!(
            activity.focused_mode(2., true, true),
            UpdateMode::Continuous
        );
        assert_eq!(
            activity.focused_mode(2.2, true, false),
            UpdateMode::Continuous
        );
        assert_eq!(activity.focused_mode(2.5, true, false), idle);
    }
}
