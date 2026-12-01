//! A confirmed building demolition removes its file from the active worktree.
use super::*;
use bevy::input_focus::{FocusCause, InputFocus};

const WARNING: Color = Color::srgb_u8(255, 164, 119);

#[derive(Resource, Default)]
pub(super) struct Demolition {
    root: Option<PathBuf>,
    hint: Option<Entity>,
    prompt: Option<Prompt>,
    action: Option<Action>,
    deleting: Option<native_github::Job<()>>,
    impact: Option<Impact>,
}

struct Prompt {
    path: String,
    blob: repo_world::Blob,
    panel: Entity,
    feedback: Entity,
    height: f32,
}

struct Impact {
    path: String,
    root: PathBuf,
    position: Vec3,
    size: Vec3,
}

#[derive(Component, Clone, Copy)]
enum Action {
    Cancel,
    Delete,
}

impl native_panel::Actions<Action> for Demolition {
    fn activate(&mut self, action: Action) {
        self.action = Some(action);
    }
}

impl Demolition {
    pub(super) fn toggle(&mut self, repo: &Repository) {
        if self.root.take().is_none() && repo.is_worktree() {
            self.root = Some(repo.root.clone());
        }
    }

    pub(super) fn blocks_controls(&self) -> bool {
        self.prompt.is_some()
    }

    fn close_prompt(
        &mut self,
        commands: &mut Commands,
        focus: &mut InputFocus,
        parents: &Query<&ChildOf>,
    ) {
        if let Some(prompt) = self.prompt.take() {
            native_panel::close(commands, prompt.panel, focus, parents);
        }
        self.action = None;
    }

    fn show_hint(&mut self, commands: &mut Commands, visible: bool) {
        if visible && self.hint.is_none() {
            self.hint = Some(
                commands
                    .spawn((
                        GlobalZIndex(16),
                        Text::new("Demolition · Aim and fire · Esc to exit"),
                        native_panel::panel_font(),
                        TextColor(WARNING),
                        BackgroundColor(Color::srgba(0.13, 0.06, 0.04, 0.95)),
                        Node {
                            position_type: PositionType::Absolute,
                            bottom: px(56.),
                            left: px(24.),
                            padding: UiRect::axes(px(10.), px(6.)),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .id(),
            );
        } else if !visible && let Some(hint) = self.hint.take() {
            commands.entity(hint).despawn();
        }
    }
}

fn confirm(
    commands: &mut Commands,
    file: &repo_world::File,
    blob: &repo_world::Blob,
    height: f32,
    focus: &mut InputFocus,
) -> Prompt {
    use native_panel::{INK, button, panel, text};
    let panel = panel(commands, "Delete local file", 520.);
    let mut feedback = None;
    commands.entity(panel).with_children(|content| {
        text(content, &file.path, WARNING);
        text(
            content,
            "This removes the file from your working folder.",
            INK,
        );
        feedback = Some(
            content
                .spawn((
                    Text::new(""),
                    native_panel::panel_font(),
                    TextColor(WARNING),
                    Node {
                        min_height: px(25.),
                        ..default()
                    },
                ))
                .id(),
        );
        content
            .spawn(Node {
                column_gap: px(8.),
                ..default()
            })
            .with_children(|row| {
                let cancel = button::<_, Demolition>(row, "Cancel", INK, Action::Cancel);
                row.commands()
                    .entity(cancel)
                    .insert(bevy::input_focus::tab_navigation::TabIndex(0));
                focus.set(cancel, FocusCause::Navigated);
                let delete = button::<_, Demolition>(row, "Delete file", WARNING, Action::Delete);
                row.commands()
                    .entity(delete)
                    .insert(bevy::input_focus::tab_navigation::TabIndex(1));
            });
    });
    Prompt {
        panel,
        path: file.path.clone(),
        blob: blob.clone(),
        feedback: feedback.expect("demolition feedback"),
        height,
    }
}

pub(super) fn update(
    mut commands: Commands,
    mut mode: ResMut<Demolition>,
    repo: Res<Repo>,
    mut review: ResMut<review_notes::Review>,
    nearest: Res<Nearest>,
    explorer: Res<Explorer>,
    navigation: Res<city_navigation::Navigation>,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut pilot: Query<&mut Pilot, PlayerCamera>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
    mut meshes: ResMut<Assets<Mesh>>,
    palette: Res<Palette>,
) {
    if mode.deleting.is_none()
        && let Some(impact) = &mode.impact
    {
        if impact.root != repo.0.root {
            mode.impact = None;
        } else if repo
            .0
            .files
            .iter()
            .all(|file| file.path != impact.path || file.after.is_none())
        {
            let impact = mode.impact.take().expect("pending demolition");
            physics::demolish(
                &mut commands,
                &mut meshes,
                &palette,
                impact.position,
                impact.size,
            );
        }
    }
    if let Some(result) = mode.deleting.as_ref().and_then(native_github::Job::take) {
        mode.deleting = None;
        match result {
            Ok(()) => {
                if let Some(prompt) = &mode.prompt {
                    review.feedback =
                        Some((time.elapsed_secs() + 4., format!("Deleted {}", prompt.path)));
                }
                mode.close_prompt(&mut commands, &mut focus, &parents);
            }
            Err(error) => {
                mode.impact = None;
                if let Some(prompt) = &mode.prompt {
                    commands.entity(prompt.feedback).insert(Text::new(error));
                }
            }
        }
    }

    let escape = keys.just_pressed(KeyCode::Escape);
    let current = mode.root.as_ref() == Some(&repo.0.root) && repo.0.is_worktree();
    if !current || (escape && mode.prompt.is_none()) {
        mode.root = None;
        if mode.deleting.is_none() {
            mode.close_prompt(&mut commands, &mut focus, &parents);
        }
    }
    let armed = mode.root.is_some();
    let show_hint = armed && mode.prompt.is_none() && !review.blocked;
    mode.show_hint(&mut commands, show_hint);
    if !armed {
        return;
    }
    let shot = pilot.single_mut().is_ok_and(|mut pilot| {
        pilot.firing = false;
        std::mem::take(&mut pilot.shot)
    });

    if let Some(prompt) = &mode.prompt {
        let panel = prompt.feedback;
        let path = prompt.path.clone();
        let expected = prompt.blob.clone();
        let height = prompt.height;
        let action = mode.action.take();
        if mode.deleting.is_some() {
            return;
        }
        if escape || matches!(action, Some(Action::Cancel)) {
            mode.close_prompt(&mut commands, &mut focus, &parents);
        } else if matches!(action, Some(Action::Delete)) {
            let Some(file) = repo
                .0
                .files
                .iter()
                .find(|file| file.path == path && file.after.as_ref() == Some(&expected))
            else {
                commands
                    .entity(panel)
                    .insert(Text::new("The file changed. Cancel and aim at it again."));
                return;
            };
            let [x, z] = file.position;
            let size = listing::block_size(file);
            let snapshot = repo.0.clone();
            mode.impact = Some(Impact {
                path: path.clone(),
                root: snapshot.root.clone(),
                position: Vec3::new(x, height * size.y, z),
                size,
            });
            mode.deleting = Some(native_github::Job::spawn(move || {
                snapshot.delete_worktree_file(&path, &expected)
            }));
            commands.entity(panel).insert(Text::new("Deleting…"));
        }
        return;
    }

    if shot && !review.blocked && !navigation.guides_camera() && !navigation.overview() {
        let aimed = nearest.file.map(|aim| aim.index).or_else(|| {
            (nearest.function.is_some() || nearest.hunk.is_some()).then_some(explorer.selected)
        });
        if let Some(file) = aimed.and_then(|index| repo.0.files.get(index))
            && let Some(blob) = file
                .after
                .as_ref()
                .filter(|blob| matches!(blob.mode.as_str(), "100644" | "100755"))
        {
            if let Ok(mut pilot) = pilot.single_mut() {
                pilot.captured = false;
                pilot.fire_ready = false;
            }
            let height = nearest
                .file
                .and_then(|aim| aim.surface)
                .map_or(0.15, |surface| surface.height.clamp(0., 1.));
            mode.prompt = Some(confirm(&mut commands, file, blob, height, &mut focus));
            review.blocked = true;
        }
    }
}
