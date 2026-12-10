//! Explicit creation in the current worktree with a handoff to VibePad.
use super::*;
use bevy::{
    input_focus::{FocusCause, InputFocus, tab_navigation::TabIndex},
    text::EditableText,
    window::CursorGrabMode,
};
use repo_world::PathKind;

#[derive(Resource, Default)]
pub(super) struct CreatePath {
    requested: bool,
    form: Option<Form>,
    action: Option<Action>,
    creating: Option<(String, native_github::Job<()>)>,
    editor: Option<EditorHandoff>,
}

struct Form {
    root: PathBuf,
    panel: Entity,
    path: Entity,
    status: Entity,
}

struct EditorHandoff {
    root: PathBuf,
    path: String,
    deadline: f64,
}

#[derive(Component, Clone, Copy)]
enum Action {
    Create(PathKind),
    Cancel,
}

impl native_panel::Actions<Action> for CreatePath {
    fn activate(&mut self, action: Action) {
        self.action = Some(action);
    }
}

impl CreatePath {
    pub(super) fn open(&mut self) {
        self.requested = true;
    }

    pub(super) fn blocks_controls(&self) -> bool {
        self.form.is_some()
    }

    fn close(
        &mut self,
        commands: &mut Commands,
        focus: &mut InputFocus,
        parents: &Query<&ChildOf>,
    ) {
        if let Some(form) = self.form.take() {
            native_panel::close(commands, form.panel, focus, parents);
        }
        self.action = None;
    }
}

fn open_form(commands: &mut Commands, root: PathBuf, focus: &mut InputFocus) -> Form {
    use native_panel::{INK, button, input, panel};
    let panel = panel(commands, "Create path", 520.);
    let mut fields = None;
    commands.entity(panel).with_children(|content| {
        let path = input(content, "Path relative to the worktree", "", 0, false);
        let status = content
            .spawn((
                Text::new("Use an existing parent folder."),
                native_panel::panel_font(),
                TextColor(INK),
                Node {
                    min_height: px(25.),
                    ..default()
                },
            ))
            .id();
        content
            .spawn(Node {
                column_gap: px(8.),
                flex_wrap: FlexWrap::Wrap,
                ..default()
            })
            .with_children(|row| {
                for (index, label, action) in [
                    (1, "Create file", Action::Create(PathKind::File)),
                    (2, "Create folder", Action::Create(PathKind::Folder)),
                    (3, "Cancel", Action::Cancel),
                ] {
                    let entity = button::<_, CreatePath>(row, label, INK, action);
                    row.commands().entity(entity).insert(TabIndex(index));
                }
            });
        focus.set(path, FocusCause::Navigated);
        fields = Some((path, status));
    });
    let (path, status) = fields.expect("create path controls");
    Form {
        root,
        panel,
        path,
        status,
    }
}

pub(super) fn update(
    mut commands: Commands,
    mut state: ResMut<CreatePath>,
    repo: Res<Repo>,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    fields: Query<&EditableText>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
    mut pilot: Query<&mut Pilot, PlayerCamera>,
    mut cursor: Query<&mut bevy::window::CursorOptions, With<PrimaryWindow>>,
    mut review: ResMut<review_notes::Review>,
    mut preview: ResMut<markdown_preview::Request>,
) {
    if std::mem::take(&mut state.requested) && state.form.is_none() && repo.0.is_worktree() {
        state.form = Some(open_form(&mut commands, repo.0.root.clone(), &mut focus));
        if let Ok(mut pilot) = pilot.single_mut() {
            pilot.captured = false;
            pilot.firing = false;
            pilot.fire_ready = false;
            pilot.shot = false;
        }
        if let Ok(mut cursor) = cursor.single_mut() {
            cursor.grab_mode = CursorGrabMode::None;
            cursor.visible = true;
        }
    }

    if let Some(handoff) = &state.editor
        && state.creating.is_none()
    {
        if !repo.0.is_worktree() || handoff.root != repo.0.root {
            state.editor = None;
        } else if let Some(index) = repo.0.files.iter().position(|file| {
            file.path == handoff.path && file.after.as_ref().is_some_and(|blob| blob.size == 0)
        }) {
            if !review.blocked {
                preview.0 = Some((index, false, 0..0, true));
                state.editor = None;
            }
        } else if time.elapsed_secs_f64() >= handoff.deadline {
            review.feedback = Some((
                time.elapsed_secs() + 6.,
                format!(
                    "Created {}. Its empty file is outside the current City index.",
                    handoff.path
                ),
            ));
            state.editor = None;
        }
    }

    let Some(form) = &state.form else { return };
    let (status, field, root) = (form.status, form.path, form.root.clone());
    let current = repo.0.is_worktree() && root == repo.0.root;
    if let Some(result) = state.creating.as_ref().and_then(|(_, job)| job.take()) {
        let (path, _) = state.creating.take().expect("completed creation");
        match result {
            Ok(()) => {
                if current {
                    review.feedback = Some((time.elapsed_secs() + 5., format!("Created {path}")));
                }
                if let Some(handoff) = &mut state.editor {
                    handoff.deadline = time.elapsed_secs_f64() + 8.;
                }
                state.close(&mut commands, &mut focus, &parents);
            }
            Err(error) => {
                state.editor = None;
                commands.entity(status).insert(Text::new(error));
                focus.set(field, FocusCause::Navigated);
            }
        }
        return;
    }
    let action = state.action.take();
    if state.creating.is_some() {
        return;
    }
    if !current || keys.just_pressed(KeyCode::Escape) || matches!(action, Some(Action::Cancel)) {
        state.close(&mut commands, &mut focus, &parents);
    } else if let Some(Action::Create(kind)) = action
        && let Ok(field_value) = fields.get(field)
    {
        let path = field_value.editor().text().to_string();
        if kind == PathKind::File {
            state.editor = Some(EditorHandoff {
                root,
                path: path.clone(),
                deadline: 0.,
            });
        }
        let worktree = Repository {
            root: repo.0.root.clone(),
            revision: repo.0.revision.clone(),
            baseline: repo.0.baseline.clone(),
            files: Vec::new(),
            districts: Vec::new(),
        };
        state.creating = Some((
            path.clone(),
            native_github::Job::spawn(move || worktree.create_worktree_path(&path, kind)),
        ));
        commands.entity(status).insert(Text::new("Creating…"));
    }
}
