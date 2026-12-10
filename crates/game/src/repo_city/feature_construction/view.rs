use super::*;
use bevy::{
    input_focus::{FocusCause, InputFocus, tab_navigation::TabIndex},
    text::EditableText,
    window::CursorGrabMode,
};

const MUTED: Color = Color::srgb_u8(153, 182, 191);
const ALERT: Color = Color::srgb_u8(254, 166, 112);
const RED: Color = Color::srgb_u8(224, 52, 45);
const YELLOW: Color = Color::srgb_u8(249, 191, 44);

pub(super) struct Form {
    panel: Entity,
    field: Entity,
    status: Entity,
    controls: Entity,
    body: Entity,
    drawn: Option<(u64, u64)>,
    controls_version: Option<u64>,
    next_draw: f64,
}

#[derive(Clone, Copy, Component)]
pub(super) enum Action {
    Plan,
    Approve(u32),
    Start,
    Stop,
    Documents,
    Activity,
    PlanningActivity,
    Inspect(u64),
    Permission(bool),
    Close,
}

impl native_panel::Actions<Action> for Construction {
    fn activate(&mut self, action: Action) {
        self.action = Some(action);
    }
}

fn form(commands: &mut Commands, focus: &mut InputFocus) -> Form {
    let panel = native_panel::panel(commands, "Feature Planning", 680.);
    let mut fields = None;
    commands.entity(panel).with_children(|content| {
        let field = native_panel::input(content, "Goal or revision request", "", 0, true);
        let status = content
            .spawn((
                Text::default(),
                native_panel::panel_font(),
                TextColor(native_panel::INK),
                Node {
                    min_height: px(40.),
                    ..default()
                },
            ))
            .id();
        let controls = content
            .spawn(Node {
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(7.),
                row_gap: px(7.),
                min_height: px(34.),
                ..default()
            })
            .id();
        let body = content
            .spawn((
                ScrollPosition::default(),
                tablet_scroll::Area,
                Node {
                    height: px(320.),
                    min_height: px(0.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(7.),
                    ..default()
                },
            ))
            .id();
        fields = Some((field, status, controls, body));
        focus.set(field, FocusCause::Navigated);
    });
    let (field, status, controls, body) = fields.expect("feature form controls");
    Form {
        panel,
        field,
        status,
        controls,
        body,
        drawn: None,
        controls_version: None,
        next_draw: 0.,
    }
}

pub(crate) fn update(
    mut commands: Commands,
    mut state: ResMut<Construction>,
    repo: Res<Repo>,
    agent: Res<agent_session::Session>,
    party: Res<review_party::Party>,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut fields: Query<&mut EditableText>,
    parents: Query<&ChildOf>,
    mut focus: ResMut<InputFocus>,
    mut pilot: Query<&mut Pilot, PlayerCamera>,
    mut cursor: Query<&mut bevy::window::CursorOptions, With<PrimaryWindow>>,
) {
    let checkout = repo.0.is_worktree().then(|| repo.0.root.clone());
    if checkout != state.checkout {
        close(&mut state, &mut commands, &mut focus, &parents);
        state.set_checkout(checkout);
    }
    state.notifications();
    if party.chat_room().is_some() && state.form.is_some() {
        close(&mut state, &mut commands, &mut focus, &parents);
    }
    if std::mem::take(&mut state.requested)
        && state.checkout.is_some()
        && state.form.is_none()
        && party.chat_room().is_none()
    {
        state.form = Some(form(&mut commands, &mut focus));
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
    let Some(field) = state.form.as_ref().map(|form| form.field) else {
        return;
    };
    let action = state.action.take();
    if keys.just_pressed(KeyCode::Escape) || matches!(action, Some(Action::Close)) {
        close(&mut state, &mut commands, &mut focus, &parents);
        return;
    }
    if let Some(action) = action {
        let value = fields
            .get(field)
            .map(|field| field.editor().text().to_string())
            .unwrap_or_default();
        let result = match action {
            Action::Plan => {
                let result = state.ask_architect(&repo.0, &agent, &value);
                if result.is_ok()
                    && let Ok(mut field) = fields.get_mut(field)
                {
                    field.editor_mut().set_text("");
                }
                result
            }
            Action::Approve(revision) => state.feature.approve(revision),
            Action::Start => state.start(&repo.0, &agent),
            Action::Stop => {
                let result = state
                    .run
                    .as_ref()
                    .ok_or("The harness is unavailable.")
                    .and_then(|run| {
                        run.interrupt()
                            .map_err(|_| "Could not stop the Codex turn.")
                    })
                    .map_err(str::to_owned);
                state.stopping = result.is_ok();
                result
            }
            Action::Permission(accept) => approve(&mut state, accept),
            Action::Activity => {
                state.show_activity = !state.show_activity;
                state.inspect = None;
                Ok(())
            }
            Action::PlanningActivity => {
                state.show_planning_activity = !state.show_planning_activity;
                state.inspect = None;
                Ok(())
            }
            Action::Inspect(serial) => {
                state.inspect = (state.inspect != Some(serial)).then_some(serial);
                Ok(())
            }
            Action::Documents => {
                state.show_documents = !state.show_documents;
                Ok(())
            }
            Action::Close => unreachable!("close is handled above"),
        };
        state.error = result.err().unwrap_or_default();
        if matches!(action, Action::Plan | Action::Approve(_) | Action::Start) {
            state.save();
        } else {
            state.changed();
        }
    }
    draw(
        &mut commands,
        &mut state,
        &repo.0,
        &agent,
        time.elapsed_secs_f64(),
    );
}

fn approve(state: &mut Construction, accept: bool) -> Result<(), String> {
    let approval = state
        .approvals
        .first()
        .ok_or("No pending feature approval.")?;
    state
        .run
        .as_ref()
        .ok_or("The harness is unavailable.")?
        .approve(&approval.token, accept)?;
    state.approvals.remove(0);
    Ok(())
}

fn close(
    state: &mut Construction,
    commands: &mut Commands,
    focus: &mut InputFocus,
    parents: &Query<&ChildOf>,
) {
    if let Some(form) = state.form.take() {
        native_panel::close(commands, form.panel, focus, parents);
    }
    state.action = None;
}

fn button(parent: &mut ChildSpawnerCommands, title: &str, action: Action, index: i32) {
    let control = native_panel::button::<_, Construction>(parent, title, native_panel::INK, action);
    parent.commands().entity(control).insert(TabIndex(index));
}

fn draw(
    commands: &mut Commands,
    state: &mut Construction,
    repo: &Repository,
    agent: &agent_session::Session,
    now: f64,
) {
    let Some(form) = &state.form else { return };
    let controls_version = state
        .version
        .wrapping_mul(2)
        .wrapping_add(u64::from(agent.provider() == agent_engine::CODEX));
    let redraw_controls = form.controls_version != Some(controls_version);
    if redraw_controls {
        let eligible = agent.provider() == agent_engine::CODEX;
        let feature = &state.feature;
        let status = if !state.error.is_empty() {
            state.error.clone()
        } else if !eligible && !feature.phase.active() {
            "Select Codex in VibePad settings to run feature subagents.".into()
        } else if state.stopping {
            "Stopping Codex…".into()
        } else {
            feature.status.clone()
        };
        commands.entity(form.status).insert(Text::new(status));
        commands
            .entity(form.controls)
            .despawn_children()
            .with_children(|controls| {
                if feature.phase.active() {
                    if !state.stopping {
                        button(controls, "Stop work", Action::Stop, 1);
                    }
                } else if eligible {
                    let title = match feature.phase {
                        Phase::Draft | Phase::Complete => "Ask Architect",
                        Phase::Blocked if feature.approval.is_none() => "Retry Architect",
                        _ => "Request revision",
                    };
                    button(controls, title, Action::Plan, 1);
                    if feature.phase == Phase::Review {
                        button(
                            controls,
                            "Approve plan",
                            Action::Approve(feature.revision),
                            2,
                        );
                    }
                    if feature.approval == Some(feature.revision) {
                        match feature.phase {
                            Phase::Approved => {
                                button(controls, "Start construction", Action::Start, 3)
                            }
                            Phase::Blocked => {
                                button(controls, "Restart construction", Action::Start, 3)
                            }
                            _ => {}
                        }
                    }
                }
                if !feature.goal.is_empty() {
                    let label = if state.show_documents {
                        "Show feature on board"
                    } else {
                        "Show repository documents"
                    };
                    button(controls, label, Action::Documents, 4);
                    let label = if state.show_activity {
                        "Hide harness activity"
                    } else {
                        "Harness activity"
                    };
                    button(controls, label, Action::Activity, 5);
                }
                if !state.approvals.is_empty() {
                    button(controls, "Approve once", Action::Permission(true), 6);
                    button(controls, "Reject", Action::Permission(false), 7);
                }
                button(controls, "Close", Action::Close, 8);
            });
    }
    let activity_version = state
        .activity_run()
        .and_then(|run| run.inspect(|state| state.timeline.version))
        .unwrap_or(0);
    let stamp = (controls_version, activity_version);
    let body_redrawn = form.drawn != Some(stamp) && (redraw_controls || now >= form.next_draw);
    if body_redrawn {
        commands
            .entity(form.body)
            .despawn_children()
            .with_children(|parent| {
                draw_body(parent, state, repo);
            });
    }
    if let Some(form) = &mut state.form {
        form.controls_version = Some(controls_version);
        if body_redrawn {
            form.drawn = Some(stamp);
            form.next_draw = now + 0.25;
        }
    }
}

struct Activity {
    serial: u64,
    owner: String,
    title: String,
    body: String,
    phase: &'static str,
    files: Vec<agent_engine::activity::Location>,
}

fn draw_body(parent: &mut ChildSpawnerCommands, state: &Construction, repo: &Repository) {
    if let Some(approval) = state.approvals.first() {
        native_panel::text(parent, &approval.description(), ALERT);
    }
    let feature = &state.feature;
    if !feature.goal.is_empty() {
        native_panel::text(parent, &feature.goal, native_panel::INK);
    }
    if let Some(plan) = &feature.plan {
        let heading = if feature.phase == Phase::Planning {
            "Previous checklist".to_owned()
        } else {
            format!("Plan {} · {}", feature.revision, feature.phase.label())
        };
        native_panel::text(parent, &heading, native_panel::INK);
        for constraint in &plan.constraints {
            native_panel::text(parent, constraint, ALERT);
        }
        let assignments = state.workers();
        for (index, task) in plan.tasks.iter().enumerate() {
            let id = task_id(index);
            let report = feature.reports.get(&id);
            let label = state.task_status(&id, &assignments);
            let ink = if report.is_some_and(|report| report.state == Status::Blocked) {
                ALERT
            } else {
                native_panel::INK
            };
            let owner = if assignments.contains_key(&id) {
                " · Worker"
            } else {
                ""
            };
            native_panel::text(parent, &format!("{} · {label}{owner}", task.title), ink);
            native_panel::text(parent, &task.scope, MUTED);
            native_panel::text(parent, &task.acceptance, MUTED);
            if let Some(report) = report {
                native_panel::text(parent, &format!("Foreman · {}", report.evidence), ink);
            }
        }
    }
    if !state.show_activity {
        return;
    }
    if state.planning_run.is_some() {
        let label = if state.show_planning_activity {
            "Show construction activity"
        } else {
            "Show Architect activity"
        };
        button(parent, label, Action::PlanningActivity, 9);
    }
    let history = if state.show_planning_activity {
        &state.planning_history
    } else {
        &state.history
    };
    if !history.is_empty() {
        native_panel::text(parent, history, MUTED);
    } else if state.feature.phase.active() {
        native_panel::text(
            parent,
            "Live harness events. Child history is checked at the end of the run.",
            MUTED,
        );
    } else {
        native_panel::text(
            parent,
            "Harness events from a closed app session are unavailable here.",
            MUTED,
        );
    }
    let (coverage, entries) = state
        .activity_run()
        .and_then(|run| {
            run.inspect(|projection| {
                let coverage = (projection.child_events.len(), projection.agents.len());
                let entries = projection
                    .timeline
                    .entries
                    .iter()
                    .rev()
                    .take(24)
                    .map(|entry| {
                        let owner = if projection.dialogue.thread.as_deref()
                            == Some(entry.thread.as_str())
                        {
                            "Coordinator"
                        } else {
                            projection
                                .assignments
                                .get(&entry.thread)
                                .map(String::as_str)
                                .unwrap_or("Subagent")
                        };
                        Activity {
                            serial: entry.serial,
                            owner: owner.to_owned(),
                            title: entry.details.title.clone(),
                            body: entry.details.body.clone(),
                            phase: entry.phase.label(),
                            files: entry.details.locations.clone(),
                        }
                    })
                    .collect::<Vec<_>>();
                (coverage, entries)
            })
        })
        .unwrap_or_default();
    if coverage.1 > 0 {
        native_panel::text(
            parent,
            &format!(
                "Events available from {} of {} child threads.",
                coverage.0, coverage.1
            ),
            MUTED,
        );
    }
    for (index, event) in entries.into_iter().enumerate() {
        button(
            parent,
            &format!("{} · {} · {}", event.owner, event.phase, event.title),
            Action::Inspect(event.serial),
            index as i32 + 10,
        );
        if state.inspect == Some(event.serial) {
            if !event.body.is_empty() {
                native_panel::text(parent, &event.body, MUTED);
            }
            for file in event.files {
                let label = format!("{} · line {}", file.path, file.line);
                agent_navigation::draw_measured_link(parent, repo, &file.path, file.line, &label);
            }
        }
    }
}

pub(crate) fn presence(
    state: Res<Construction>,
    repo: Res<Repo>,
    buildings: Query<(&Facade, &Transform)>,
    mut gizmos: Gizmos,
) {
    if state.checkout.as_ref() != Some(&repo.0.root) || state.feature.phase != Phase::Building {
        return;
    }
    let active = state
        .run
        .as_ref()
        .and_then(|run| {
            run.inspect(|projection| {
                projection
                    .presence
                    .iter()
                    .filter_map(|presence| {
                        let role = projection.assignments.get(&presence.agent)?;
                        let ink = if role == "Foreman" {
                            RED
                        } else if role.starts_with("Worker ") {
                            YELLOW
                        } else {
                            return None;
                        };
                        Some((presence.path.clone(), ink))
                    })
                    .collect::<Vec<_>>()
            })
        })
        .unwrap_or_default();
    for (facade, transform) in &buildings {
        let Some(file) = repo.0.files.get(facade.index) else {
            continue;
        };
        let roof = transform.translation + Vec3::Y * (transform.scale.y / 2. + 0.6);
        for (offset, (_, ink)) in active
            .iter()
            .filter(|(path, _)| path == &file.path)
            .take(4)
            .enumerate()
        {
            let base = roof + Vec3::X * (offset as f32 * 2.4);
            let brim = base + Vec3::Y * 4.;
            gizmos.line(base, brim, *ink);
            gizmos.cube(
                Transform::from_translation(brim).with_scale(Vec3::new(1.7, 0.24, 1.42)),
                *ink,
            );
            gizmos.cube(
                Transform::from_translation(brim + Vec3::Y * 0.44)
                    .with_scale(Vec3::new(1.18, 0.72, 1.08)),
                *ink,
            );
        }
    }
}
