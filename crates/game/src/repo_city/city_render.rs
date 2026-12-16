//! Native render policy for the City and its repository picker.
use std::time::Duration;

use bevy::{
    ui::{IsDefaultUiCamera, UiSystems},
    winit::{UpdateMode, WinitSettings},
};

use super::*;

const IDLE_INTERVAL: Duration = Duration::from_millis(85);
const BACKGROUND_INTERVAL: Duration = Duration::from_millis(200);
const SETTLE: f64 = 0.4;

#[derive(Component)]
struct PickerCamera;

pub(super) fn install(app: &mut App) {
    app.insert_resource(WinitSettings {
        focused_mode: UpdateMode::reactive(IDLE_INTERVAL),
        unfocused_mode: UpdateMode::reactive_low_power(BACKGROUND_INTERVAL),
    })
    .add_systems(Startup, |mut commands: Commands| {
        commands.spawn((Camera2d, Camera::default(), Msaa::Off, PickerCamera));
    })
    .add_systems(PostUpdate, select_camera.before(UiSystems::Prepare))
    .add_systems(Last, pace);
}

fn select_camera(
    mut commands: Commands,
    repo: Res<Repo>,
    navigation: Res<city_navigation::Navigation>,
    mut cameras: ParamSet<(
        Query<(Entity, &mut Camera, Has<IsDefaultUiCamera>), PlayerCamera>,
        Query<(Entity, &mut Camera, Has<IsDefaultUiCamera>), With<PickerCamera>>,
    )>,
    mut sun: Query<&mut DirectionalLight, With<CitySun>>,
) {
    let has_city = !repo.0.files.is_empty();
    if let Ok((entity, mut camera, ui)) = cameras.p0().single_mut() {
        set_camera(&mut commands, entity, &mut camera, ui, has_city);
    }
    if let Ok((entity, mut camera, ui)) = cameras.p1().single_mut() {
        set_camera(&mut commands, entity, &mut camera, ui, !has_city);
    }
    let shadows = has_city && !city_stream::project_map(&navigation);
    if let Ok(mut light) = sun.single_mut()
        && light.shadow_maps_enabled != shadows
    {
        light.shadow_maps_enabled = shadows;
    }
}

fn set_camera(
    commands: &mut Commands,
    entity: Entity,
    camera: &mut Mut<Camera>,
    ui: bool,
    active: bool,
) {
    if camera.is_active != active {
        camera.is_active = active;
    }
    if ui != active {
        if active {
            commands.entity(entity).insert(IsDefaultUiCamera);
        } else {
            commands.entity(entity).remove::<IsDefaultUiCamera>();
        }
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
    let active = moved
        || tablet_moved
        || input.0.get_pressed().next().is_some()
        || input.1.get_pressed().next().is_some()
        || motion.delta != Vec2::ZERO
        || listing.water_on()
        || filter.animation_progress() != f32::from(filter.enabled)
        || !debris.is_empty()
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
    fn picker_uses_2d_and_switches_to_the_city_without_two_default_ui_cameras() {
        let mut app = App::new();
        app.insert_resource(Repo(repository_picker::empty()))
            .init_resource::<city_navigation::Navigation>()
            .add_systems(Update, select_camera);
        let city = app
            .world_mut()
            .spawn((Camera3d::default(), IsDefaultUiCamera))
            .id();
        let picker = app.world_mut().spawn((Camera2d, PickerCamera)).id();
        let camera_active =
            |app: &App, entity| app.world().get::<Camera>(entity).unwrap().is_active;
        app.update();
        assert!(camera_active(&app, picker));
        assert!(!camera_active(&app, city));
        assert!(app.world().get::<IsDefaultUiCamera>(picker).is_some());
        assert!(app.world().get::<IsDefaultUiCamera>(city).is_none());

        app.world_mut()
            .resource_mut::<Repo>()
            .0
            .files
            .push(repo_world::File {
                path: "README.md".into(),
                before: None,
                after: None,
                change: Change::Added,
                position: [0., 0.],
            });
        app.update();
        assert!(!camera_active(&app, picker));
        assert!(camera_active(&app, city));
        assert!(app.world().get::<IsDefaultUiCamera>(picker).is_none());
        assert!(app.world().get::<IsDefaultUiCamera>(city).is_some());
    }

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
