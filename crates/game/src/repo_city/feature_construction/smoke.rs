//! Native acceptance smoke on a disposable checkout, with screenshots from the live renderer.
use super::*;
use bevy::{
    camera::RenderTarget,
    input_focus::{FocusCause, InputFocus},
    render::render_resource::TextureFormat,
    text::EditableText,
    ui_widgets::Activate,
    window::Ime,
};

const CODE: &str = "pub fn created_in_city() -> bool { true }";

#[derive(Resource)]
struct Smoke {
    output: PathBuf,
    step: u8,
    started_step: f32,
    rendered: bool,
    image: Option<Handle<Image>>,
    monitor_site: Vec3,
    gaze: Vec3,
}

pub(crate) fn register(app: &mut App, output: PathBuf) {
    std::fs::create_dir_all(&output).expect("feature smoke output directory");
    app.insert_resource(Smoke {
        output,
        step: 0,
        started_step: 0.,
        rendered: false,
        image: None,
        monitor_site: Vec3::ZERO,
        gaze: Vec3::ZERO,
    })
    .add_systems(
        Update,
        run.after(super::update).after(review_tablet::update),
    );
}

fn run(world: &mut World) {
    let step = world.resource::<Smoke>().step;
    let elapsed = world.resource::<Time>().elapsed_secs();
    assert!(elapsed < 45., "City feature smoke timed out at step {step}");
    let repo = &world.resource::<Repo>().0;
    if !repo.is_worktree() || repo.files.is_empty() || elapsed < 1. {
        return;
    }
    let root = repo.root.clone();
    if step == 0 {
        assert!(
            root.join("city-smoke-sentinel").is_file(),
            "feature smoke needs its dedicated checkout"
        );
        world.resource_mut::<create_path::CreatePath>().open();
    } else if step == 1 {
        if !activate(world, "Create folder") {
            return;
        }
        input(world, "README.md");
    } else if step == 2 {
        let collision = world.query::<&Text>().iter(world).any(|text| {
            let text = text.0.to_lowercase();
            text.contains("create readme.md") && text.contains("exists")
        });
        if !collision {
            return;
        }
        let current = world
            .query::<(&Name, &EditableText)>()
            .iter(world)
            .find(|(name, _)| name.as_str() == "Path relative to the worktree")
            .expect("preserved Create Path field")
            .1
            .value()
            .to_string();
        assert_eq!(current, "README.md");
        input(world, "city-smoke-src");
        assert!(activate(world, "Create folder"));
    } else if step == 3 {
        if !root.join("city-smoke-src").is_dir()
            || world
                .resource::<create_path::CreatePath>()
                .blocks_controls()
        {
            return;
        }
        world.resource_mut::<create_path::CreatePath>().open();
    } else if step == 4 {
        if !activate(world, "Create file") {
            return;
        }
        input(world, "city-smoke-src/new.rs");
    } else if step == 5 {
        let Ok(editor) = world
            .query_filtered::<Entity, With<source_editor::View>>()
            .single(world)
        else {
            return;
        };
        assert_eq!(
            std::fs::read(root.join("city-smoke-src/new.rs")).unwrap(),
            b""
        );
        world
            .resource_mut::<InputFocus>()
            .set(editor, FocusCause::Navigated);
        let window = world
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(world)
            .expect("smoke window");
        world.write_message(Ime::Commit {
            window,
            value: CODE.into(),
        });
    } else if step == 6 {
        let Ok(editor) = world.query::<&source_editor::View>().single(world) else {
            return;
        };
        if editor.value() != CODE {
            return;
        }
        assert!(activate(world, "Apply to file"));
    } else if step == 7 {
        if std::fs::read_to_string(root.join("city-smoke-src/new.rs"))
            .as_deref()
            .ok()
            != Some(CODE)
        {
            return;
        }
        world
            .resource_mut::<agent_session::Session>()
            .select_provider(agent_engine::GROK)
            .expect("select the disposable ACP fixture");
        assert!(activate(world, "Features"));
    } else if step == 8 {
        if world.resource::<review_tablet::Tablet>().page_name() != Some("features") {
            return;
        }
        let mut fields = world.query::<(&Name, &mut EditableText)>();
        let Some((_, mut goal)) = fields
            .iter_mut(world)
            .find(|(name, _)| name.as_str() == "Goal or revision request")
        else {
            return;
        };
        goal.editor_mut()
            .set_text("Keep the worktree index current");
        if !activate(world, "Send goal") {
            return;
        }
    } else if step == 9 {
        let construction = world.resource::<Construction>();
        if construction.feature.phase == Phase::Draft {
            return;
        }
        assert!(
            construction.feature.phase == Phase::Planning,
            "ACP must leave time for a pending view"
        );
        let data = std::fs::read(settings(&root).expect("feature settings"))
            .expect("goal persisted before reply");
        let saved: Feature = serde_json::from_slice(&data).expect("saved feature");
        assert_eq!(saved.goal, "Keep the worktree index current");
    } else if step == 10 {
        if world.resource::<Construction>().feature.phase == Phase::Blocked {
            panic!("{}", world.resource::<Construction>().feature.status);
        }
        let visible = world
            .query::<&Text>()
            .iter(world)
            .any(|text| text.0.contains("Index new source files"));
        if !visible {
            return;
        }
        if !world.resource::<Construction>().show_activity {
            assert!(activate(world, "Harness activity"));
            return;
        }
        let activity = world
            .query::<&Text>()
            .iter(world)
            .any(|text| text.0.contains("Architect") && text.0.contains("Read README"));
        if !activity || !capture(world, "planning.png", true) {
            return;
        }
        assert!(activate(world, "Approve plan"));
    } else if step == 11 {
        if world.resource::<Construction>().feature.phase != Phase::Approved {
            return;
        }
        world
            .resource_mut::<review_tablet::Tablet>()
            .request_close();
    } else if step == 12 {
        if world.resource::<review_tablet::Tablet>().is_open() {
            return;
        }
        world
            .resource_mut::<review_tablet::Tablet>()
            .open_page(review_tablet::Page::Features);
    } else if step == 13 {
        if world.resource::<review_tablet::Tablet>().page_name() != Some("features") {
            return;
        }
        let visible = world
            .query::<&Text>()
            .iter(world)
            .any(|text| text.0 == "Start construction");
        if !visible {
            return;
        }
        assert!(activate(world, "Start construction"));
    } else if step == 14 {
        let construction = world.resource::<Construction>();
        if construction.feature.phase == Phase::Approved {
            return;
        }
        assert!(
            construction.feature.phase == Phase::Building,
            "{}",
            construction.feature.status
        );
        world
            .resource_mut::<review_tablet::Tablet>()
            .request_close();
    } else if step == 15 {
        if world.resource::<review_tablet::Tablet>().is_open() {
            return;
        }
        let crew = world
            .query::<(&Name, &Transform)>()
            .iter(world)
            .filter(|(name, _)| {
                matches!(
                    name.as_str(),
                    "Foreman robot" | "Monitor robot" | "Painter robot"
                )
            })
            .map(|(_, transform)| transform.translation)
            .collect::<Vec<_>>();
        if crew.len() != 3 {
            return;
        }
        let visible = world
            .query::<(&Name, &Visibility)>()
            .iter(world)
            .filter(|(_, visibility)| **visibility != Visibility::Hidden)
            .map(|(name, _)| name.as_str())
            .collect::<HashSet<_>>();
        for equipment in ["Foreman checklist", "Source scanner", "Facade editor"] {
            if !visible.contains(equipment) {
                return;
            }
        }
        let center = crew.iter().copied().sum::<Vec3>() / crew.len() as f32 + Vec3::Y * 1.8;
        let mut camera = world.query_filtered::<&mut Transform, PlayerCamera>();
        *camera.single_mut(world).expect("city camera") =
            Transform::from_translation(center + Vec3::new(6.0, 3.2, 13.0))
                .looking_at(center, Vec3::Y);
        if !capture(world, "crew.png", false) {
            return;
        }
        let gaze = crew_position(world, "Monitor pupil").expect("monitor pupil");
        world.resource_mut::<Smoke>().gaze = gaze;
    } else if step == 16 {
        if !has_active_gear(world, "Worker terminal") || !capture(world, "crew-command.png", false)
        {
            return;
        }
        let gaze = crew_position(world, "Monitor pupil").expect("monitor pupil");
        assert_ne!(world.resource::<Smoke>().gaze, gaze);
    } else if step == 17 {
        if ![
            "Facade crutch",
            "Facade bicycle",
            "Worker hammer",
            "Facade editor",
            "Welder power unit",
        ]
        .into_iter()
        .all(|name| has_active_gear(world, name))
            || !capture(world, "crew-tools.png", false)
        {
            return;
        }
        let monitor = crew_position(world, "Monitor robot").expect("monitor position at README");
        world.resource_mut::<Smoke>().monitor_site = monitor;
    } else if step == 18 {
        let Some(monitor) = crew_position(world, "Monitor robot") else {
            return;
        };
        if monitor.distance(world.resource::<Smoke>().monitor_site) < 14. {
            return;
        }
        let center = monitor + Vec3::Y * 1.7;
        let mut camera = world.query_filtered::<&mut Transform, PlayerCamera>();
        *camera.single_mut(world).expect("city camera") =
            Transform::from_translation(center + Vec3::new(6., 3., 11.))
                .looking_at(center, Vec3::Y);
        if !capture(world, "crew-teleport.png", false) {
            return;
        }
    } else if step == 19 {
        let construction = world.resource::<Construction>();
        if construction.feature.phase == Phase::Building {
            return;
        }
        assert!(
            construction.feature.phase == Phase::Blocked,
            "{}",
            construction.feature.status
        );
        let crew = world.query::<&Name>().iter(world).any(|name| {
            matches!(
                name.as_str(),
                "Foreman robot" | "Monitor robot" | "Painter robot"
            )
        });
        if crew {
            return;
        }
        world.resource_mut::<Construction>().show_documents = true;
    } else if matches!(step, 20 | 21) {
        if world.resource::<review_tablet::Tablet>().is_open() {
            return;
        }
        let boards = world
            .query::<(&Name, &Transform)>()
            .iter(world)
            .filter(|(name, _)| matches!(name.as_str(), "Chat board" | "Document board"))
            .map(|(_, board)| *board)
            .collect::<Vec<_>>();
        if boards.len() != 2 {
            return;
        }
        let midpoint = (boards[0].translation + boards[1].translation) / 2.;
        let distance = boards.iter().map(|board| board.scale.x).fold(0., f32::max) * 1.60;
        let mut query = world.query_filtered::<&mut Transform, PlayerCamera>();
        let mut camera = query.single_mut(world).expect("city camera");
        *camera = Transform::from_xyz(midpoint.x, 3.2, midpoint.z + distance)
            .looking_at(midpoint, Vec3::Y);
        let filename = if step == 20 {
            "documents.png"
        } else {
            "boards.png"
        };
        if elapsed - world.resource::<Smoke>().started_step < 0.6
            || !capture(world, filename, false)
        {
            return;
        }
        world.resource_mut::<Construction>().show_documents = false;
    } else if step == 22 {
        let origin = Transform::IDENTITY;
        let repo = world.resource::<Repo>().0.clone();
        let pose = world
            .resource_mut::<city_navigation::Navigation>()
            .open_project_map(origin, &repo, 1440. / 900., false, true);
        let mut camera = world.query_filtered::<&mut Transform, PlayerCamera>();
        *camera.single_mut(world).expect("city camera") = pose;
        assert!(
            repo.files.len() >= 3_000,
            "provide at least 3,000 visible files in the smoke checkout"
        );
        if elapsed - world.resource::<Smoke>().started_step < 0.6
            || !capture(world, "map.png", false)
        {
            return;
        }
    } else if step == 23 {
        world
            .resource_mut::<review_tablet::Tablet>()
            .open_page(review_tablet::Page::Features);
    } else if step == 24 {
        if world.resource::<review_tablet::Tablet>().page_name() != Some("features") {
            return;
        }
        let mut fields = world.query::<(&Name, &mut EditableText)>();
        let Some((_, mut goal)) = fields
            .iter_mut(world)
            .find(|(name, _)| name.as_str() == "Goal or revision request")
        else {
            return;
        };
        goal.editor_mut().set_text("Fixture failure");
        if !activate(world, "Request revision") {
            return;
        }
    } else if step == 25 {
        let feature = &world.resource::<Construction>().feature;
        if feature.phase != Phase::Blocked || !feature.status.contains("refusal") {
            return;
        }
        if !capture(world, "blocked.png", true) {
            return;
        }
    } else {
        std::fs::write(
            world.resource::<Smoke>().output.join("passed.txt"),
            "Created a folder, rejected a collision with the path preserved, and applied code to a new file. Submitted a goal through ACP, approved the plan, reopened Features, and captured three observed robots, the boards, the full map and a blocked revision.",
        ).expect("feature smoke result");
        world.write_message(AppExit::Success);
        return;
    }
    let mut smoke = world.resource_mut::<Smoke>();
    smoke.step += 1;
    smoke.started_step = elapsed;
}

fn crew_position(world: &mut World, label: &str) -> Option<Vec3> {
    world
        .query::<(&Name, &Transform)>()
        .iter(world)
        .find_map(|(name, transform)| (name.as_str() == label).then_some(transform.translation))
}

fn has_active_gear(world: &mut World, label: &str) -> bool {
    world
        .query::<(&Name, &Visibility)>()
        .iter(world)
        .any(|(name, visibility)| name.as_str() == label && *visibility != Visibility::Hidden)
}

fn input(world: &mut World, text: &str) {
    let mut query = world.query::<(&Name, &mut EditableText)>();
    let (_, mut field) = query
        .iter_mut(world)
        .find(|(name, _)| name.as_str() == "Path relative to the worktree")
        .expect("Create Path field");
    field.editor_mut().set_text(text);
}

fn activate(world: &mut World, label: &str) -> bool {
    let target = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()));
    if let Some(entity) = target {
        world.trigger(Activate { entity });
    }
    target.is_some()
}

fn capture(world: &mut World, filename: &str, tablet: bool) -> bool {
    let mut state = world.resource_mut::<Smoke>();
    if std::mem::take(&mut state.rendered) {
        return true;
    }
    let step = state.step;
    let path = state.output.join(filename);
    let target = if tablet {
        world
            .resource::<tablet_display::Display>()
            .smoke_screenshot()
    } else if let Some(target) = state.image.clone() {
        Screenshot::image(target)
    } else {
        let target = world
            .resource_mut::<Assets<Image>>()
            .add(Image::new_target_texture(
                1440,
                900,
                TextureFormat::Bgra8UnormSrgb,
                None,
            ));
        let camera = world
            .query_filtered::<Entity, PlayerCamera>()
            .single(world)
            .expect("city camera");
        world
            .entity_mut(camera)
            .insert(RenderTarget::Image(target.clone().into()));
        world.resource_mut::<Smoke>().image = Some(target);
        return false;
    };
    if world.query::<&Screenshot>().iter(world).next().is_none() {
        world.spawn(target).observe(
            move |event: On<ScreenshotCaptured>, mut state: ResMut<Smoke>| {
                if state.step == step {
                    let image = event
                        .image
                        .clone()
                        .try_into_dynamic()
                        .expect("native screenshot");
                    if !image
                        .to_rgb8()
                        .pixels()
                        .step_by(101)
                        .any(|pixel| pixel.0.into_iter().any(|channel| channel > 22))
                    {
                        return;
                    }
                    image.save(&path).expect("feature screenshot");
                    state.rendered = true;
                }
            },
        );
    }
    false
}
