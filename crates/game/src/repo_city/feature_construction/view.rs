use super::*;
use bevy::{
    input::mouse::MouseScrollUnit,
    input_focus::{InputFocus, tab_navigation::TabIndex},
    text::EditableText,
};

const MUTED: Color = Color::srgb_u8(153, 182, 191);
const ALERT: Color = Color::srgb_u8(254, 166, 112);
const RED: Color = Color::srgb_u8(224, 52, 45);
const YELLOW: Color = Color::srgb_u8(249, 191, 44);

#[derive(Component)]
pub(crate) struct Form {
    field: Entity,
    status: Entity,
    controls: Entity,
    body: Entity,
    drawn: Option<(u64, u64)>,
    controls_version: Option<u64>,
    controls_tab: i32,
    agents: Vec<(String, String)>,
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
}

impl native_panel::Actions<Action> for Construction {
    fn activate(&mut self, action: Action) {
        self.action = Some(action);
    }
}

#[derive(Component)]
pub(crate) struct FeatureBody;

pub(crate) fn spawn(parent: &mut ChildSpawnerCommands, tab: &mut i32) -> Entity {
    let mut fields = None;
    let view = parent
        .spawn(Node {
            flex_grow: 1.,
            min_height: px(0.),
            width: percent(100.),
            flex_direction: FlexDirection::Column,
            row_gap: px(9.),
            ..default()
        })
        .with_children(|content| {
            let field = native_panel::input(content, "Goal or revision request", "", *tab, true);
            *tab += 1;
            let controls = content
                .spawn(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: px(7.),
                    row_gap: px(7.),
                    min_height: px(34.),
                    flex_shrink: 0.,
                    ..default()
                })
                .id();
            let status = content
                .spawn((
                    Text::default(),
                    native_panel::panel_font(),
                    TextColor(native_panel::INK),
                    Node {
                        min_height: px(26.),
                        flex_shrink: 0.,
                        ..default()
                    },
                ))
                .id();
            let body = content
                .spawn((
                    FeatureBody,
                    ScrollPosition::default(),
                    Node {
                        flex_grow: 1.,
                        min_height: px(0.),
                        overflow: Overflow::scroll_y(),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(7.),
                        ..default()
                    },
                ))
                .id();
            fields = Some((field, status, controls, body));
        })
        .id();
    let (field, status, controls, body) = fields.expect("feature form controls");
    parent.commands().entity(view).insert(Form {
        field,
        status,
        controls,
        body,
        drawn: None,
        controls_version: None,
        controls_tab: *tab,
        agents: Vec::new(),
        next_draw: 0.,
    });
    field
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
    mut forms: Query<&mut Form>,
    (focus, wheel, mut bodies): (
        Res<InputFocus>,
        Res<AccumulatedMouseScroll>,
        Query<(&mut ScrollPosition, &ComputedNode), With<FeatureBody>>,
    ),
) {
    let checkout = repo.0.is_worktree().then(|| repo.0.root.clone());
    if checkout != state.checkout {
        state.set_checkout(checkout);
        state.action = None;
    }
    state.notifications();
    let Ok(mut form) = forms.single_mut() else {
        return;
    };
    let field = form.field;
    let available = state.checkout.is_some() && party.chat_room().is_none();
    let action = state.action.take().filter(|_| available);
    if let Ok((mut scroll, node)) = bodies.get_mut(form.body) {
        let scale = if wheel.unit == MouseScrollUnit::Line {
            34.
        } else {
            1.
        };
        let page = if focus.get() == Some(field) {
            0.
        } else {
            let step = i32::from(keys.just_pressed(KeyCode::PageDown))
                - i32::from(keys.just_pressed(KeyCode::PageUp));
            node.size().y * node.inverse_scale_factor() * 0.9 * step as f32
        };
        let range = tablet_scroll::range(node);
        let y = (scroll.y - wheel.delta.y * scale + page).clamp(0., range);
        if scroll.y != y {
            scroll.y = y;
        }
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
                    .and_then(|run| run.interrupt().map_err(|_| "Could not stop the agent."))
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
        &mut form,
        &state,
        &repo.0,
        available,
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

fn button(parent: &mut ChildSpawnerCommands, title: &str, action: Action, index: i32) {
    let control = native_panel::button::<_, Construction>(parent, title, native_panel::INK, action);
    parent.commands().entity(control).insert(TabIndex(index));
}

fn draw(
    commands: &mut Commands,
    form: &mut Form,
    state: &Construction,
    repo: &Repository,
    available: bool,
    now: f64,
) {
    let controls_version = state
        .version
        .wrapping_mul(2)
        .wrapping_add(u64::from(available));
    let redraw_controls = form.controls_version != Some(controls_version);
    if redraw_controls {
        let feature = &state.feature;
        let tab = form.controls_tab;
        let status = if !available {
            "Open a solo live worktree to plan features.".into()
        } else if !state.error.is_empty() {
            state.error.clone()
        } else if state.stopping {
            "Stopping agents…".into()
        } else {
            feature.status.clone()
        };
        commands.entity(form.status).insert(Text::new(status));
        commands
            .entity(form.controls)
            .despawn_children()
            .with_children(|controls| {
                if !available {
                    return;
                }
                if feature.phase.active() {
                    if !state.stopping {
                        button(controls, "Stop work", Action::Stop, tab + 1);
                    }
                } else {
                    let title = match feature.phase {
                        Phase::Draft | Phase::Complete => "Send goal",
                        Phase::Blocked if feature.approval.is_none() => "Retry Architect",
                        _ => "Request revision",
                    };
                    button(controls, title, Action::Plan, tab + 1);
                    if feature.phase == Phase::Review {
                        button(
                            controls,
                            "Approve plan",
                            Action::Approve(feature.revision),
                            tab + 2,
                        );
                    }
                    if feature.approval == Some(feature.revision) {
                        match feature.phase {
                            Phase::Approved => {
                                button(controls, "Start construction", Action::Start, tab + 3)
                            }
                            Phase::Blocked => {
                                button(controls, "Restart construction", Action::Start, tab + 3)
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
                    button(controls, label, Action::Documents, tab + 4);
                    let label = if state.show_activity {
                        "Hide harness activity"
                    } else {
                        "Harness activity"
                    };
                    button(controls, label, Action::Activity, tab + 5);
                }
                if !state.approvals.is_empty() {
                    button(controls, "Approve once", Action::Permission(true), tab + 6);
                    button(controls, "Reject", Action::Permission(false), tab + 7);
                }
            });
    }
    let activity_version = state
        .activity_run()
        .and_then(|run| run.inspect(|state| state.timeline.version))
        .unwrap_or(0);
    let stamp = (controls_version, activity_version);
    let agents = if available {
        state.roster()
    } else {
        Vec::new()
    };
    let body_redrawn = (form.drawn != Some(stamp) || form.agents != agents)
        && (redraw_controls || now >= form.next_draw);
    if body_redrawn {
        commands
            .entity(form.body)
            .despawn_children()
            .with_children(|parent| {
                if available {
                    draw_body(parent, state, repo, &agents, form.controls_tab);
                }
            });
        form.drawn = Some(stamp);
        form.agents = agents;
        form.next_draw = now + 0.25;
    }
    form.controls_version = Some(controls_version);
}

struct Activity {
    serial: u64,
    owner: String,
    title: String,
    body: String,
    phase: &'static str,
    files: Vec<agent_engine::activity::Location>,
}

fn draw_body(
    parent: &mut ChildSpawnerCommands,
    state: &Construction,
    repo: &Repository,
    agents: &[(String, String)],
    tab: i32,
) {
    if let Some(approval) = state.approvals.first() {
        native_panel::text(parent, &approval.description(), ALERT);
    }
    let feature = &state.feature;
    if feature.goal.is_empty() {
        return;
    }
    native_panel::text(parent, &feature.goal, native_panel::INK);
    let status = feature.plan.as_ref().map_or_else(
        || feature.phase.label().to_owned(),
        |plan| {
            let done = feature
                .reports
                .values()
                .filter(|report| report.state == Status::Done)
                .count();
            format!(
                "{} · {done}/{} complete",
                feature.phase.label(),
                plan.tasks.len()
            )
        },
    );
    native_panel::text(parent, &status, native_panel::INK);
    if !agents.is_empty() {
        native_panel::text(parent, "Agents", native_panel::INK);
        for (role, status) in agents {
            native_panel::text(parent, &format!("{role} · {status}"), MUTED);
        }
    }
    if let Some(plan) = &feature.plan {
        let heading = if feature.phase == Phase::Planning {
            "Previous checklist".to_owned()
        } else {
            format!("Plan {}", feature.revision)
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
                native_panel::text(parent, &report.evidence, ink);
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
        button(parent, label, Action::PlanningActivity, tab + 9);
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
            "Waiting for events from the selected provider.",
            MUTED,
        );
    } else {
        native_panel::text(
            parent,
            "Harness events from a closed app session are unavailable here.",
            MUTED,
        );
    }
    let entries = state
        .activity_run()
        .and_then(|run| {
            run.inspect(|projection| {
                projection
                    .timeline
                    .entries
                    .iter()
                    .rev()
                    .take(24)
                    .map(|entry| Activity {
                        serial: entry.serial,
                        owner: projection
                            .assignments
                            .get(&entry.thread)
                            .cloned()
                            .unwrap_or_else(|| "Subagent".into()),
                        title: entry.details.title.clone(),
                        body: entry.details.body.clone(),
                        phase: entry.phase.label(),
                        files: entry.details.locations.clone(),
                    })
                    .collect::<Vec<_>>()
            })
        })
        .unwrap_or_default();
    for (index, event) in entries.into_iter().enumerate() {
        button(
            parent,
            &format!("{} · {} · {}", event.owner, event.phase, event.title),
            Action::Inspect(event.serial),
            tab + 10 + index as i32,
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
