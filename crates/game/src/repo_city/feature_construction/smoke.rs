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
}

pub(crate) fn register(app: &mut App, output: PathBuf) {
    std::fs::create_dir_all(&output).expect("feature smoke output directory");
    app.insert_resource(Smoke {
        output,
        step: 0,
        started_step: 0.,
        rendered: false,
        image: None,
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
            .resource_mut::<review_tablet::Tablet>()
            .request_close();
        let mut construction = world.resource_mut::<Construction>();
        construction.feature.goal = "Keep the worktree index current".into();
        construction.feature.revision = 1;
        construction.feature.phase = Phase::Review;
        construction.feature.status = "Review the plan before approving it.".into();
        construction.feature.plan = Some(Plan::read(r#"{"constraints":[],"tasks":[{"title":"Index new source files","scope":"src/index.rs","acceptance":"New files appear in the city","prerequisites":[]},{"title":"Save display settings","scope":"src/settings.rs","acceptance":"Restart restores the setting","prerequisites":[]}]}"#).unwrap());
        construction.open();
    } else if step == 8 {
        if !world.resource::<Construction>().blocks_controls() {
            return;
        }
        if !capture(world, "planning.png") {
            return;
        }
        assert!(activate(world, "Approve plan"));
    } else if step == 9 {
        if world.resource::<Construction>().feature.phase != Phase::Approved {
            return;
        }
        assert!(activate(world, "Close"));
        let mut construction = world.resource_mut::<Construction>();
        construction.feature.phase = Phase::Blocked;
        construction.show_documents = true;
        construction.feature.status = "One verification check failed".into();
        construction.feature.reports.insert(
            "task-1".into(),
            plan::TaskReport {
                state: Status::Blocked,
                evidence: "Index test failed on a new file".into(),
            },
        );
        construction.feature.reports.insert(
            "task-2".into(),
            plan::TaskReport {
                state: Status::Done,
                evidence: "Restart restored the setting".into(),
            },
        );
    } else if matches!(step, 10 | 11) {
        if world.resource::<Construction>().blocks_controls() {
            return;
        }
        let boards = world
            .query::<(&Name, &Transform)>()
            .iter(world)
            .filter(|(name, _)| matches!(name.as_str(), "Chat board" | "Document board"))
            .map(|(_, board)| board.translation)
            .collect::<Vec<_>>();
        if boards.len() != 2 {
            return;
        }
        let midpoint = (boards[0] + boards[1]) / 2.;
        let mut query = world.query_filtered::<&mut Transform, PlayerCamera>();
        let mut camera = query.single_mut(world).expect("city camera");
        *camera = Transform::from_translation(midpoint + Vec3::new(0., -5., 74.))
            .looking_at(midpoint, Vec3::Y);
        let filename = if step == 10 {
            "documents.png"
        } else {
            "boards.png"
        };
        if elapsed - world.resource::<Smoke>().started_step < 0.6 || !capture(world, filename) {
            return;
        }
        world.resource_mut::<Construction>().show_documents = false;
    } else {
        std::fs::write(
            world.resource::<Smoke>().output.join("passed.txt"),
            "Created a folder, rejected a collision with the path preserved, and applied code to a new file. Approved the plan and rendered the planning, README, and blocked board views.",
        ).expect("feature smoke result");
        world.write_message(AppExit::Success);
        return;
    }
    let mut smoke = world.resource_mut::<Smoke>();
    smoke.step += 1;
    smoke.started_step = elapsed;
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

fn capture(world: &mut World, filename: &str) -> bool {
    let mut state = world.resource_mut::<Smoke>();
    if std::mem::take(&mut state.rendered) {
        return true;
    }
    let step = state.step;
    let path = state.output.join(filename);
    let target = if let Some(target) = state.image.clone() {
        target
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
        world.spawn(Screenshot::image(target)).observe(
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
