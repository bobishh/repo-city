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
const GOAL: &str = "Keep the worktree index current";
const REVISION: &str = "Fixture failure";

#[derive(Resource)]
struct Smoke {
    output: PathBuf,
    step: u8,
    started_step: f32,
    rendered: bool,
    image: Option<Handle<Image>>,
    monitor_site: Vec3,
    gaze: Vec3,
    sky_texture: Option<Vec<u8>>,
    configured: Option<agent_engine::Provider>,
    isolation_unavailable: bool,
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
        sky_texture: None,
        configured: agent_engine::providers().find(|provider| provider.id == "architect-fixture"),
        isolation_unavailable: false,
    })
    .add_systems(
        Update,
        run.after(super::update).after(review_tablet::update),
    );
}

fn mcp_call(root: &Path, name: &str, arguments: serde_json::Value) -> serde_json::Value {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut child = Command::new(std::env::current_exe().expect("smoke executable"))
        .arg("--notes-mcp")
        .arg("--repo")
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start checkout MCP server");
    let request = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":name,"arguments":arguments}});
    writeln!(child.stdin.take().expect("MCP stdin"), "{request}").expect("write MCP request");
    let output = child.wait_with_output().expect("read MCP reply");
    assert!(output.status.success());
    let response: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid MCP response");
    response["result"].clone()
}

fn run(world: &mut World) {
    let step = world.resource::<Smoke>().step;
    let configured = world.resource::<Smoke>().configured;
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
        if let Some(provider) = configured {
            if world.resource::<agent_session::Session>().provider() != provider {
                if world.resource::<review_tablet::Tablet>().page_name() == Some("settings") {
                    let visible = world
                        .query::<&Text>()
                        .iter(world)
                        .any(|text| text.0 == provider.label);
                    if visible && capture(world, "configured-settings.png", true) {
                        assert!(activate(world, provider.label));
                    }
                } else {
                    world
                        .resource_mut::<review_tablet::Tablet>()
                        .open_page(review_tablet::Page::Settings);
                }
                return;
            }
        } else {
            world
                .resource_mut::<agent_session::Session>()
                .select_provider(agent_engine::GROK)
                .expect("select the disposable ACP fixture");
        }
        world
            .resource_mut::<review_tablet::Tablet>()
            .request_close();
    } else if step == 8 {
        if world.resource::<review_tablet::Tablet>().is_open() {
            return;
        }
        let reply = mcp_call(
            &root,
            "plan_feature",
            serde_json::json!({
                "goal":GOAL
            }),
        );
        if reply["isError"] == true {
            let error = reply["content"][0]["text"]
                .as_str()
                .expect("MCP failure text");
            if error == "Open this checkout in Repo City first." {
                return;
            }
            panic!("MCP planning could not start: {error}");
        }
        assert_eq!(reply["structuredContent"]["status"], "queued");
    } else if step == 9 {
        let construction = world.resource::<Construction>();
        if construction.feature.phase == Phase::Draft {
            return;
        }
        let unavailable = configured.is_some()
            && construction.feature.phase == Phase::Blocked
            && construction
                .feature
                .status
                .contains("Read-only agent isolation is unavailable");
        assert!(
            unavailable
                || construction.feature.phase == Phase::Planning
                || configured.is_some() && construction.feature.phase == Phase::Review,
            "{}",
            construction.feature.status
        );
        let data = std::fs::read(settings(&root).expect("feature settings"))
            .expect("goal persisted before reply");
        let saved: Feature = serde_json::from_slice(&data).expect("saved feature");
        assert_eq!(saved.goal, GOAL);
        let reply = mcp_call(&root, "get_feature_status", serde_json::json!({}));
        let status = &reply["structuredContent"];
        assert_eq!(status["feature"]["goal"], saved.goal);
        assert!(status["live"] == true);
        world
            .resource_mut::<review_tablet::Tablet>()
            .open_page(review_tablet::Page::Features);
        if unavailable {
            let mut smoke = world.resource_mut::<Smoke>();
            smoke.isolation_unavailable = true;
            smoke.step = 26;
        }
    } else if step == 10 {
        let feature = &world.resource::<Construction>().feature;
        if feature.phase == Phase::Blocked {
            if configured.is_some()
                && feature
                    .status
                    .contains("Read-only agent isolation is unavailable")
            {
                let mut smoke = world.resource_mut::<Smoke>();
                smoke.isolation_unavailable = true;
                smoke.step = 27;
                return;
            }
            panic!("{}", feature.status);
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
        if configured.is_some() {
            if !construction.error.contains("disabled for construction") {
                return;
            }
            assert!(construction.feature.phase == Phase::Approved);
            assert_eq!(
                construction.feature.approval,
                Some(construction.feature.revision)
            );
            world.resource_mut::<Smoke>().step = 26;
        } else {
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
        }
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
    } else if matches!(step, 20 | 22 | 23 | 24) {
        if world.resource::<review_tablet::Tablet>().is_open() {
            return;
        }
        let expected = match step {
            23 => Vec3::NEG_X,
            24 => Vec3::X,
            _ => Vec3::Z,
        };
        let boards = world
            .query::<(&Name, &Transform)>()
            .iter(world)
            .filter(|(name, pose)| {
                matches!(
                    name.as_str(),
                    "Chat board" | "Document board" | "Chat sky writing" | "Document sky writing"
                ) && pose.local_z().dot(expected) > 0.96
            })
            .map(|(name, pose)| (name.as_str().starts_with("Document"), *pose))
            .collect::<Vec<_>>();
        if boards.len() != 2 {
            return;
        }
        let document = boards.iter().find(|(document, _)| *document).unwrap().1;
        let sky = (boards[0].1.translation + boards[1].1.translation) * 0.5;
        let distance = boards
            .iter()
            .map(|(_, board)| board.scale.x)
            .fold(0., f32::max)
            * 1.77;
        let area = (sky + expected * distance).with_y(2.2);
        let tangent = expected.cross(Vec3::Y);
        let ground = (0_u32..36)
            .map(|step| {
                let distance = step.div_ceil(2) as f32 * 3.2;
                area + tangent * if step % 2 == 0 { distance } else { -distance }
            })
            .find(|point| {
                world.resource::<Repo>().0.files.iter().all(|file| {
                    let size = listing::block_size(file);
                    let offset = (point.xz() - Vec2::from_array(file.position)).abs();
                    point.y > size.y || offset.x > size.x * 0.5 + 2. || offset.y > size.z * 0.5 + 2.
                })
            })
            .expect("a street position outside every file building");
        let mut query = world.query_filtered::<&mut Transform, PlayerCamera>();
        *query.single_mut(world).expect("city camera") =
            Transform::from_translation(ground).looking_at(sky, Vec3::Y);
        let filename = match step {
            20 => "documents.png",
            23 => "sky-east.png",
            24 => "sky-west.png",
            _ => "boards.png",
        };
        if elapsed - world.resource::<Smoke>().started_step < 0.5
            || !capture(world, filename, false)
        {
            return;
        }
        if step == 20 {
            let pixels = document_pixels(world).expect("document board image");
            world.resource_mut::<Smoke>().sky_texture = Some(pixels);
            let mut query = world.query_filtered::<(&mut Transform, &mut Pilot), PlayerCamera>();
            let (mut camera, mut pilot) = query.single_mut(world).expect("city pilot");
            *camera = Transform::from_translation(ground).looking_at(document.translation, Vec3::Y);
            pilot.captured = true;
            let (window, mut state) = world
                .query_filtered::<(Entity, &mut Window), With<PrimaryWindow>>()
                .single_mut(world)
                .expect("smoke window");
            state.focused = true;
            world.write_message(bevy::input::mouse::MouseWheel {
                unit: bevy::input::mouse::MouseScrollUnit::Line,
                x: 0.,
                y: -3.,
                window,
                phase: bevy::input::touch::TouchPhase::Moved,
            });
        }
    } else if step == 21 {
        let pixels = document_pixels(world).expect("document board image");
        if world.resource::<Smoke>().sky_texture.as_ref() == Some(&pixels) {
            return;
        }
        assert_eq!(
            pixels,
            board_pixels(world, "Document map writing").expect("shared map image")
        );
        if !capture(world, "sky-scroll.png", false) {
            return;
        }
        world
            .query_filtered::<&mut Pilot, PlayerCamera>()
            .single_mut(world)
            .expect("city pilot")
            .captured = false;
        world.resource_mut::<Construction>().show_documents = false;
    } else if step == 25 {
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
    } else if step == 26 {
        world
            .resource_mut::<review_tablet::Tablet>()
            .open_page(review_tablet::Page::Features);
    } else if step == 27 {
        if world.resource::<review_tablet::Tablet>().page_name() != Some("features") {
            return;
        }
        let unavailable = world.resource::<Smoke>().isolation_unavailable;
        if activate(
            world,
            if unavailable {
                "Revise or retry plan"
            } else {
                "Revise plan"
            },
        ) {
            return;
        }
        let mut fields = world.query::<(&Name, &mut EditableText)>();
        let Some((_, mut goal)) = fields
            .iter_mut(world)
            .find(|(name, _)| name.as_str() == "Goal or revision request")
        else {
            return;
        };
        goal.editor_mut().set_text(REVISION);
        let action = if unavailable {
            "Retry Architect"
        } else {
            "Request revision"
        };
        if !activate(world, action) {
            return;
        }
    } else if step == 28 {
        let feature = &world.resource::<Construction>().feature;
        let unavailable = world.resource::<Smoke>().isolation_unavailable;
        let expected = if unavailable {
            "Read-only agent isolation is unavailable"
        } else if configured.is_some() {
            "did not return a readable checklist"
        } else {
            "refusal"
        };
        if feature.phase != Phase::Blocked || !feature.status.contains(expected) {
            return;
        }
        if configured.is_some() {
            let saved = load(&root);
            if saved.revision_request.is_empty() {
                return;
            }
            assert_eq!(saved.goal, GOAL);
            assert_eq!(saved.revision_request, REVISION);
            assert_eq!(saved.revision, u32::from(!unavailable));
            assert_eq!(saved.approval, None);
            assert_eq!(
                saved.plan.as_ref().map(|plan| plan.tasks[0].title.as_str()),
                (!unavailable).then_some("Index new source files")
            );
        }
        if !capture(world, "blocked.png", true) {
            return;
        }
    } else {
        let smoke = world.resource::<Smoke>();
        let result = if smoke.isolation_unavailable {
            "Selected a configured ACP agent. MCP and VibePad preserved the checkout draft when isolation was unavailable."
        } else if configured.is_some() {
            "Selected a configured ACP agent. MCP produced a validated plan for explicit approval. Start construction rejected the planning-only agent. A malformed VibePad revision preserved the previous plan and revision request."
        } else {
            "Created a folder, rejected a collision with the path preserved, and applied code to a new file. Submitted a goal through MCP with VibePad closed, received a plan from the selected ACP provider, approved the plan, reopened Features, and captured three observed robots, the boards, the full map and a blocked revision."
        };
        std::fs::write(smoke.output.join("passed.txt"), result).expect("feature smoke result");
        world.write_message(AppExit::Success);
        return;
    }
    let mut smoke = world.resource_mut::<Smoke>();
    smoke.step += 1;
    smoke.started_step = elapsed;
}

fn document_pixels(world: &mut World) -> Option<Vec<u8>> {
    board_pixels(world, "Document board")
}

fn board_pixels(world: &mut World, label: &str) -> Option<Vec<u8>> {
    let material = world
        .query::<(&Name, &MeshMaterial3d<StandardMaterial>)>()
        .iter(world)
        .find_map(|(name, material)| (name.as_str() == label).then(|| material.0.clone()))?;
    let materials = world.resource::<Assets<StandardMaterial>>();
    let texture = materials.get(&material)?.base_color_texture.as_ref()?;
    world.resource::<Assets<Image>>().get(texture)?.data.clone()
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
    let sky = matches!(
        filename,
        "documents.png" | "boards.png" | "sky-east.png" | "sky-west.png" | "sky-scroll.png"
    );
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
                    if sky {
                        let rgb = image.to_rgb8();
                        let ink = rgb
                            .enumerate_pixels()
                            .filter(|(x, y, pixel)| {
                                let [red, green, blue] = pixel.0;
                                *x > 120
                                    && *x + 120 < rgb.width()
                                    && *y > 100
                                    && *y < rgb.height() * 2 / 3
                                    && red > 150
                                    && green as f32 > red as f32 * 0.73
                                    && (blue as f32) < green as f32 * 0.85
                            })
                            .take(70)
                            .count();
                        if ink < 70 {
                            return;
                        }
                    }
                    image.save(&path).expect("feature screenshot");
                    state.rendered = true;
                }
            },
        );
    }
    false
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use serde_json::json;
    use std::{
        fs,
        process::Command,
        thread,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn configured_architect_shares_the_draft_between_mcp_and_vibepad() {
        const CHILD: &str = "REPO_CITY_CONFIGURED_ARCHITECT_TEST";
        const TEST: &str = "feature_construction::smoke::tests::configured_architect_shares_the_draft_between_mcp_and_vibepad";
        let Some(directory) = std::env::var_os(CHILD) else {
            let directory = tempfile::tempdir().unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST, "--nocapture"])
                .env(CHILD, directory.path())
                .env("VIBE_CITY_CONFIG_DIR", directory.path().join("config"))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            return;
        };
        let directory = PathBuf::from(directory).canonicalize().unwrap();
        let root = directory.join("checkout");
        fs::create_dir(&root).unwrap();
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
        fs::write(root.join("README.md"), "# Fixture\n").unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/configured-architect/agent.py")
            .canonicalize()
            .unwrap();
        let config = directory.join("config");
        fs::create_dir(&config).unwrap();
        let python = Command::new("python3")
            .args(["-c", "import sys; print(sys.executable)"])
            .output()
            .unwrap();
        assert!(python.status.success());
        fs::write(
            config.join("agent-providers.json"),
            json!([{
                "id":"architect-fixture","label":"Fixture ACP",
                "executable":String::from_utf8(python.stdout).unwrap().trim(),
                "args":[fixture, "fixture argument; literal"]
            }])
            .to_string(),
        )
        .unwrap();

        let provider = agent_engine::providers()
            .find(|provider| provider.id == "architect-fixture")
            .unwrap();
        let mut agent = agent_session::Session::default();
        agent.select_provider(provider).unwrap();
        let mut repo = repository_picker::empty();
        repo.root = root.clone();
        repo.revision = "worktree:fixture".into();
        let scope = root.to_str().unwrap();
        let focus = focus_context::directory(scope).unwrap();
        fs::create_dir_all(&focus).unwrap();
        let process = std::process::id();
        let observed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();
        fs::write(focus.join(format!("{process}.json")), json!({
            "version":1,"repository":scope,"observed_millis":observed,"process":process,
            "active":true,"comparison":{"revision":repo.revision,"baseline":null,"worktree":true},
            "aimed_path":null,"selected_path":null,"selected_before":false,"wall_face":null,
            "focus":null,"tablet_page":null,"source_page":1,"camera_position":[0.,0.,0.],"camera_forward":[0.,0.,-1.]
        }).to_string()).unwrap();

        let mut app = App::new();
        app.insert_resource(agent)
            .insert_resource(Repo(repo))
            .init_resource::<Construction>()
            .init_resource::<review_party::Party>()
            .init_resource::<InputFocus>()
            .init_resource::<bevy::input::mouse::AccumulatedMouseScroll>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Time>()
            .add_systems(Update, super::super::update);

        assert_eq!(submit_mcp_goal(scope, GOAL).unwrap()["status"], "queued");
        wait_for(&mut app, |state| {
            matches!(state.feature.phase, Phase::Review | Phase::Blocked)
        });
        let first = load(&root);
        assert_eq!(first.goal, GOAL);
        let unavailable = first.phase == Phase::Blocked;
        if unavailable {
            assert!(
                first
                    .status
                    .contains("Read-only agent isolation is unavailable"),
                "{}",
                first.status
            );
        } else {
            assert_eq!(first.revision, 1);
            assert_eq!(
                first.plan.as_ref().unwrap().tasks[0].title,
                "Index new source files"
            );
            assert_eq!(first.approval, None);
        }

        app.world_mut()
            .run_system_once(|mut commands: Commands| {
                commands.spawn_empty().with_children(|parent| {
                    super::super::spawn(parent, &mut 0);
                });
            })
            .unwrap();
        app.update();
        if !unavailable {
            assert!(activate(app.world_mut(), "Approve plan"));
            app.update();
            assert!(activate(app.world_mut(), "Start construction"));
            app.update();
            let state = app.world().resource::<Construction>();
            assert!(state.error.contains("disabled for construction"));
            assert_eq!(state.feature.approval, Some(1));
        }
        let edit = if unavailable {
            "Revise or retry plan"
        } else {
            "Revise plan"
        };
        assert!(activate(app.world_mut(), edit));
        app.update();
        let world = app.world_mut();
        world
            .query::<&mut EditableText>()
            .single_mut(world)
            .unwrap()
            .editor_mut()
            .set_text(REVISION);
        let request = if unavailable {
            "Retry Architect"
        } else {
            "Request revision"
        };
        assert!(activate(world, request));
        wait_for(&mut app, |state| {
            state.feature.phase == Phase::Blocked && state.feature.revision_request == REVISION
        });
        let saved = load(&root);
        assert_eq!(saved.goal, first.goal);
        assert_eq!(saved.revision_request, REVISION);
        assert_eq!(saved.revision, first.revision);
        assert_eq!(
            serde_json::to_value(saved.plan).unwrap(),
            serde_json::to_value(first.plan).unwrap()
        );
        assert!(
            saved.status.contains(if unavailable {
                "Read-only agent isolation is unavailable"
            } else {
                "did not return a readable checklist"
            }),
            "{}",
            saved.status
        );
    }

    fn wait_for(app: &mut App, done: impl Fn(&Construction) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            app.world_mut()
                .resource_mut::<Time>()
                .advance_by(Duration::from_millis(30));
            app.update();
            let state = app.world().resource::<Construction>();
            if done(state) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "Architect fixture timed out: {}",
                state.feature.status
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}
