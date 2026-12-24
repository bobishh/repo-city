use super::*;
use bevy::{
    input::mouse::MouseScrollUnit,
    input_focus::{FocusCause, InputFocus, tab_navigation::TabIndex},
    text::EditableText,
};
use world_set::city_highlight::task_color;

const MUTED: Color = Color::srgb_u8(153, 182, 191);
const ALERT: Color = Color::srgb_u8(254, 166, 112);
const ACTIVE_BG: Color = Color::srgb_u8(23, 79, 87);

#[derive(Component)]
pub(crate) struct Form {
    field: Entity,
    composer: Entity,
    status: Entity,
    controls: Entity,
    body: Entity,
    summary: Entity,
    activity: Entity,
    drawn: Option<(u64, Option<Details>, roles::FeatureRole, &'static str)>,
    activity_drawn: Option<(u64, u64, Option<u64>, bool)>,
    controls_version: Option<u64>,
    controls_tab: i32,
    agents: Vec<(String, String)>,
    next_draw: f64,
    draft_loaded: bool,
}

#[derive(Default)]
pub(super) struct PanelState {
    draft: String,
    composing: bool,
    expanded: Option<Details>,
    selected_role: roles::FeatureRole,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Details {
    Roles,
    Goal,
    Constraints,
    Agents,
    Task(u32, usize),
    Log,
    Status,
}

#[derive(Clone, Copy, Component, PartialEq, Eq)]
pub(crate) enum Action {
    Compose,
    Plan,
    Approve(u32),
    Start,
    Stop,
    Documents,
    Activity,
    PlanningActivity,
    Inspect(u64),
    Details(Details),
    Permission(bool),
    SelectRole(roles::FeatureRole),
    RoleDefault(roles::FeatureRole),
    RoleProvider(roles::FeatureRole, usize),
    RoleRefresh(roles::FeatureRole),
    RoleModelDefault(roles::FeatureRole),
    RoleModel(roles::FeatureRole, usize),
    RoleEffortDefault(roles::FeatureRole),
    RoleEffort(roles::FeatureRole, usize),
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
            let mut field = Entity::PLACEHOLDER;
            let composer = content
                .spawn(composer_node(false))
                .with_children(|content| {
                    field =
                        native_panel::input(content, "Goal or revision request", "", *tab, true);
                })
                .id();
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
            let mut summary = Entity::PLACEHOLDER;
            let mut activity = Entity::PLACEHOLDER;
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
                .with_children(|column| {
                    let section = Node {
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.,
                        row_gap: px(7.),
                        ..default()
                    };
                    summary = column.spawn(section.clone()).id();
                    activity = column.spawn(section).id();
                })
                .id();
            fields = Some((field, composer, status, controls, body, summary, activity));
        })
        .id();
    let (field, composer, status, controls, body, summary, activity) =
        fields.expect("feature form controls");
    parent.commands().entity(view).insert(Form {
        field,
        composer,
        status,
        controls,
        body,
        summary,
        activity,
        drawn: None,
        activity_drawn: None,
        controls_version: None,
        controls_tab: *tab,
        agents: Vec::new(),
        next_draw: 0.,
        draft_loaded: false,
    });
    view
}

fn composer_node(visible: bool) -> Node {
    Node {
        display: if visible {
            Display::Flex
        } else {
            Display::None
        },
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.,
        row_gap: px(4.),
        ..default()
    }
}

fn show_composer(state: &Construction) -> bool {
    !state.feature.phase.active() && (state.feature.goal.is_empty() || state.panel.composing)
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
    (mut focus, wheel, mut bodies, actions): (
        ResMut<InputFocus>,
        Res<AccumulatedMouseScroll>,
        Query<(&mut ScrollPosition, &ComputedNode), With<FeatureBody>>,
        Query<&Action>,
    ),
) {
    let checkout = repo.0.is_worktree().then(|| repo.0.root.clone());
    let checkout_changed = checkout != state.checkout;
    if checkout_changed {
        state.set_checkout(checkout);
        state.action = None;
    }
    state.notifications();
    if state.role_catalogs.sync_from_session(&agent) | state.role_catalogs.poll() {
        state.changed();
    }
    let now = time.elapsed_secs_f64();
    let mut cleared = false;
    if state.checkout.is_some() && now >= state.next_mcp {
        state.next_mcp = now + 0.25;
        if let Some(operation) = mcp::take(&repo.0) {
            let result = if party.chat_room().is_none() {
                match operation {
                    mcp::Operation::Plan { goal } => state.ask_architect(&repo.0, &agent, &goal),
                    mcp::Operation::Clear {
                        expected_goal,
                        expected_revision,
                    } => {
                        let result = settings(&repo.0.root)
                            .ok_or_else(|| "Feature storage is unavailable.".to_owned())
                            .and_then(|path| {
                                state.clear_at(&path, &expected_goal, expected_revision)
                            });
                        cleared = result.is_ok();
                        result
                    }
                }
            } else {
                Err("Leave the review room before changing the feature plan.".into())
            };
            state.error = result.err().unwrap_or_default();
            state.changed();
        }
    }
    let Ok(mut form) = forms.single_mut() else {
        return;
    };
    let field = form.field;
    let available = state.checkout.is_some() && party.chat_room().is_none();
    if let Ok(mut editor) = fields.get_mut(field) {
        if !form.draft_loaded || checkout_changed || cleared {
            editor.editor_mut().set_text(&state.panel.draft);
            form.draft_loaded = true;
        } else if editor.is_changed() {
            state.panel.draft = editor.editor().text().to_string();
        }
    }
    let action = state
        .action
        .take()
        .filter(|_| available && state.storage_error.is_none());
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
        let result = match action {
            Action::Compose => {
                state.panel.composing = !state.panel.composing;
                let target = if state.panel.composing {
                    field
                } else {
                    form.controls
                };
                focus.set(target, FocusCause::Navigated);
                Ok(())
            }
            Action::Plan => {
                let value = state.panel.draft.clone();
                let result = state.ask_architect(&repo.0, &agent, &value);
                if result.is_ok() {
                    if let Ok(mut field) = fields.get_mut(field) {
                        field.editor_mut().set_text("");
                    }
                    state.panel.draft.clear();
                    state.panel.composing = false;
                    focus.set(form.controls, FocusCause::Navigated);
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
            Action::Details(details) => {
                let expanded = &mut state.panel.expanded;
                *expanded = (*expanded != Some(details)).then_some(details);
                if *expanded == Some(Details::Roles)
                    && let Ok(provider) = state
                        .roles
                        .resolved_provider(state.panel.selected_role, &agent)
                {
                    state.role_catalogs.ensure_loaded(provider, &repo.0.root);
                }
                Ok(())
            }
            Action::Documents => {
                state.show_documents = !state.show_documents;
                Ok(())
            }
            Action::SelectRole(role) => {
                state.panel.selected_role = role;
                if let Ok(provider) = state.roles.resolved_provider(role, &agent) {
                    state.role_catalogs.ensure_loaded(provider, &repo.0.root);
                }
                Ok(())
            }
            Action::RoleDefault(role) => apply_role_edit(&mut state, |roles| {
                *roles.get_mut(role) = roles::RoleAssignment::default();
                Ok(())
            })
            .inspect(|()| {
                if let Ok(provider) = state.roles.resolved_provider(role, &agent) {
                    state.role_catalogs.ensure_loaded(provider, &repo.0.root);
                }
            }),
            Action::RoleProvider(role, index) => {
                let provider = agent_engine::providers()
                    .nth(index)
                    .ok_or_else(|| "This agent provider is no longer available.".to_owned());
                provider.and_then(|provider| {
                    provider
                        .require_role(role.access())
                        .map_err(|error| format!("{}: {error}", role.label()))?;
                    apply_role_edit(&mut state, |roles| {
                        *roles.get_mut(role) = roles::RoleAssignment {
                            provider: Some(provider.id.to_owned()),
                            model: None,
                            effort: None,
                        };
                        Ok(())
                    })?;
                    state.role_catalogs.ensure_loaded(provider, &repo.0.root);
                    Ok(())
                })
            }
            Action::RoleRefresh(role) => {
                state.roles.resolved_provider(role, &agent).map(|provider| {
                    state
                        .role_catalogs
                        .request_fetch(provider, repo.0.root.clone());
                })
            }
            Action::RoleModelDefault(role) => apply_role_edit(&mut state, |roles| {
                let assignment = roles.get_mut(role);
                assignment.model = None;
                assignment.effort = None;
                Ok(())
            }),
            Action::RoleModel(role, index) => {
                let provider = state.roles.resolved_provider(role, &agent);
                provider.and_then(|provider| {
                    let catalog = state
                        .role_catalogs
                        .catalog(provider.id)
                        .ok_or_else(|| "Load the provider's model catalog first.".to_owned())?;
                    let model = catalog
                        .choices
                        .get(index)
                        .ok_or_else(|| "This model is no longer available.".to_owned())?
                        .id
                        .clone();
                    let keep_effort = state
                        .roles
                        .get(role)
                        .effort
                        .as_deref()
                        .is_some_and(|effort| catalog.supports_effort_for(Some(&model), effort));
                    apply_role_edit(&mut state, |roles| {
                        let assignment = roles.get_mut(role);
                        assignment.provider = Some(provider.id.to_owned());
                        assignment.model = Some(model);
                        if !keep_effort {
                            assignment.effort = None;
                        }
                        Ok(())
                    })
                })
            }
            Action::RoleEffortDefault(role) => apply_role_edit(&mut state, |roles| {
                roles.get_mut(role).effort = None;
                Ok(())
            }),
            Action::RoleEffort(role, index) => {
                let provider = state.roles.resolved_provider(role, &agent);
                provider.and_then(|provider| {
                    let catalog = state
                        .role_catalogs
                        .catalog(provider.id)
                        .ok_or_else(|| "Load the provider's model catalog first.".to_owned())?;
                    let model_id = state.roles.get(role).model.as_deref();
                    let effort = catalog
                        .available_efforts_for(model_id)
                        .get(index)
                        .ok_or_else(|| "This effort level is no longer available.".to_owned())?
                        .id
                        .clone();
                    apply_role_edit(&mut state, |roles| {
                        let assignment = roles.get_mut(role);
                        assignment.provider = Some(provider.id.to_owned());
                        assignment.effort = Some(effort);
                        Ok(())
                    })
                })
            }
        };
        if !matches!(
            action,
            Action::Compose
                | Action::Details(_)
                | Action::Inspect(_)
                | Action::Activity
                | Action::PlanningActivity
                | Action::Documents
                | Action::SelectRole(_)
        ) {
            state.error = result.err().unwrap_or_default();
        }
        if matches!(action, Action::Plan | Action::Approve(_) | Action::Start) {
            state.save();
        } else if !matches!(action, Action::Details(_) | Action::SelectRole(_)) {
            state.changed();
        }
    }
    draw(
        &mut commands,
        &mut form,
        &state,
        &repo.0,
        &agent,
        available,
        time.elapsed_secs_f64(),
        focus
            .get()
            .and_then(|entity| actions.get(entity).ok().map(|action| (entity, *action))),
    );
}

fn apply_role_edit(
    state: &mut Construction,
    edit: impl FnOnce(&mut roles::Config) -> Result<(), String>,
) -> Result<(), String> {
    if state.feature.phase.active() {
        return Err("Stop active feature work before changing role settings.".into());
    }
    if !state.role_error.is_empty() {
        return Err(state.role_error.clone());
    }
    let mut updated = state.roles.clone();
    edit(&mut updated)?;
    updated.save()?;
    state.roles = updated;
    Ok(())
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

fn styled_button(
    parent: &mut ChildSpawnerCommands,
    title: &str,
    action: Action,
    index: i32,
    active: bool,
    disabled: bool,
) {
    let control = native_panel::button::<_, Construction>(parent, title, native_panel::INK, action);
    let mut commands = parent.commands();
    let mut entity = commands.entity(control);
    entity.insert(TabIndex(index));
    if active {
        entity.insert(BackgroundColor(ACTIVE_BG));
    }
    if disabled {
        entity.insert(bevy::ui::InteractionDisabled);
    }
}

fn draw(
    commands: &mut Commands,
    form: &mut Form,
    state: &Construction,
    repo: &Repository,
    agent: &agent_session::Session,
    available: bool,
    now: f64,
    focused: Option<(Entity, Action)>,
) {
    let controls_version = state
        .version
        .wrapping_mul(2)
        .wrapping_add(u64::from(available));
    let redraw_controls = form.controls_version != Some(controls_version);
    if redraw_controls {
        let feature = &state.feature;
        let tab = form.controls_tab;
        let ready = available && state.storage_error.is_none();
        commands
            .entity(form.composer)
            .insert(composer_node(ready && show_composer(state)));
        let status = if !available {
            "Open a solo live worktree to plan features."
        } else {
            notice(state)
        };
        commands
            .entity(form.status)
            .insert(Text::new(preview(status, 115)));
        commands
            .entity(form.controls)
            .despawn_children()
            .with_children(|controls| {
                if !ready {
                    return;
                }
                if feature.phase.active() {
                    if !state.stopping {
                        button(controls, "Stop work", Action::Stop, tab + 1);
                    }
                } else {
                    if show_composer(state) {
                        let title = match feature.phase {
                            Phase::Draft | Phase::Complete => "Send goal",
                            Phase::Blocked if feature.approval.is_none() => "Retry Architect",
                            _ => "Request revision",
                        };
                        button(controls, title, Action::Plan, tab + 1);
                    }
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
                    if !feature.goal.is_empty() {
                        let title = if state.panel.composing {
                            "Hide editor"
                        } else {
                            match feature.phase {
                                Phase::Complete => "New goal",
                                Phase::Blocked if feature.approval.is_none() => {
                                    "Revise or retry plan"
                                }
                                _ => "Revise plan",
                            }
                        };
                        button(controls, title, Action::Compose, tab + 4);
                    }
                }
                if !feature.goal.is_empty() {
                    let label = if state.show_documents {
                        "Show feature on board"
                    } else {
                        "Show repository documents"
                    };
                    button(controls, label, Action::Documents, tab + 5);
                    let label = if state.show_activity {
                        "Hide harness activity"
                    } else {
                        "Harness activity"
                    };
                    button(controls, label, Action::Activity, tab + 6);
                }
                if !state.approvals.is_empty() {
                    button(controls, "Approve once", Action::Permission(true), tab + 7);
                    button(controls, "Reject", Action::Permission(false), tab + 8);
                }
            });
    }
    let details = state
        .panel
        .expanded
        .filter(|details| *details != Details::Log);
    let stamp = (
        controls_version,
        details,
        state.panel.selected_role,
        agent.provider().id,
    );
    let agents = if available {
        state.roster()
    } else {
        Vec::new()
    };
    let summary_redrawn = form.drawn != Some(stamp) || form.agents != agents;
    if summary_redrawn {
        commands
            .entity(form.summary)
            .despawn_children()
            .with_children(|parent| {
                if available {
                    draw_body(parent, state, agent, &agents, form.controls_tab);
                }
            });
        form.drawn = Some(stamp);
        form.agents = agents;
    }

    let show_activity = available && state.show_activity;
    let activity_version = if show_activity {
        state
            .activity_run()
            .and_then(|run| run.inspect(|state| state.timeline.version))
            .unwrap_or(0)
    } else {
        0
    };
    let activity_stamp = (
        controls_version,
        activity_version,
        state.inspect,
        state.panel.expanded == Some(Details::Log),
    );
    let activity_redrawn = if show_activity {
        form.activity_drawn != Some(activity_stamp)
            && (redraw_controls
                || now >= form.next_draw
                || form.activity_drawn.is_some_and(|stamp| {
                    stamp.2 != activity_stamp.2 || stamp.3 != activity_stamp.3
                }))
    } else {
        form.activity_drawn.is_some()
    };
    if activity_redrawn {
        commands
            .entity(form.activity)
            .despawn_children()
            .with_children(|parent| {
                if show_activity {
                    draw_activity(parent, state, repo, form.controls_tab + 40);
                }
            });
        form.activity_drawn = show_activity.then_some(activity_stamp);
        form.next_draw = now + 0.25;
    }
    if (redraw_controls || summary_redrawn || activity_redrawn)
        && let Some((old, action)) = focused
    {
        let sections = [form.controls, form.summary, form.activity];
        commands.queue(move |world: &mut World| {
            if world.resource::<InputFocus>().get() != Some(old) || world.get_entity(old).is_ok() {
                return;
            }
            if let Some(target) = sections
                .into_iter()
                .find_map(|section| find_action(world, section, action))
            {
                world
                    .resource_mut::<InputFocus>()
                    .set(target, FocusCause::Navigated);
            }
        });
    }
    form.controls_version = Some(controls_version);
}

fn find_action(world: &World, entity: Entity, action: Action) -> Option<Entity> {
    if world.get::<Action>(entity) == Some(&action) {
        return Some(entity);
    }
    world
        .get::<Children>(entity)?
        .iter()
        .find_map(|child| find_action(world, child, action))
}

struct Activity {
    serial: u64,
    owner: String,
    title: String,
    body: String,
    phase: &'static str,
    files: Vec<agent_engine::activity::Location>,
}

fn activity_title(title: &str) -> String {
    preview(title, 92)
}

fn preview(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = text.chars();
    let mut summary: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        summary.push('…');
    }
    summary
}

fn activity_row(parent: &mut ChildSpawnerCommands, event: &Activity, index: i32) {
    let label = format!(
        "{} · {} · {}",
        event.owner,
        event.phase,
        activity_title(&event.title)
    );
    row(
        parent,
        &label,
        plan::worker_task(&event.owner).map_or(native_panel::INK, task_color),
        Action::Inspect(event.serial),
        index,
    );
}

fn row(parent: &mut ChildSpawnerCommands, label: &str, ink: Color, action: Action, index: i32) {
    let control = native_panel::button::<_, Construction>(parent, label, ink, action);
    parent.commands().entity(control).insert((
        TabIndex(index),
        Node {
            width: percent(100.),
            height: px(34.),
            min_height: px(34.),
            max_height: px(34.),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            padding: UiRect::axes(px(10.), px(4.)),
            overflow: Overflow::clip(),
            ..default()
        },
    ));
    parent.commands().queue(move |world: &mut World| {
        let children = world
            .get::<Children>(control)
            .map(|children| children.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for child in children {
            world
                .entity_mut(child)
                .insert(TextLayout::linebreak(bevy::text::LineBreak::NoWrap));
        }
    });
}

fn activity_detail(parent: &mut ChildSpawnerCommands, text: &str) {
    parent.spawn((
        Text::new(text),
        native_panel::panel_font(),
        TextColor(MUTED),
        TextLayout::linebreak(bevy::text::LineBreak::AnyCharacter),
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            ..default()
        },
    ));
}

fn notice(state: &Construction) -> &str {
    if let Some(error) = state.storage_error.as_deref() {
        error
    } else if !state.error.is_empty() {
        &state.error
    } else if state.stopping {
        "Stopping agents…"
    } else {
        &state.feature.status
    }
}

fn disclosure(
    parent: &mut ChildSpawnerCommands,
    state: &Construction,
    details: Details,
    label: &str,
    ink: Color,
    tab: &mut i32,
) -> bool {
    let expanded = state.panel.expanded == Some(details);
    let marker = if expanded { "−" } else { "+" };
    row(
        parent,
        &format!("{marker}  {label}"),
        ink,
        Action::Details(details),
        *tab,
    );
    *tab += 1;
    expanded
}

fn detail(parent: &mut ChildSpawnerCommands, label: &str, value: &str) {
    if !value.is_empty() {
        native_panel::text(parent, label, native_panel::INK);
        activity_detail(parent, value);
    }
}

fn draw_roles(
    parent: &mut ChildSpawnerCommands,
    state: &Construction,
    agent: &agent_session::Session,
    tab: &mut i32,
) {
    let summary = roles::FeatureRole::ALL
        .into_iter()
        .map(|role| {
            format!(
                "{}: {}",
                role.short(),
                state.roles.role_summary(role, agent, &state.role_catalogs)
            )
        })
        .collect::<Vec<_>>()
        .join(" · ");
    let label = format!("Role models · {}", preview(&summary, 86));
    if !disclosure(parent, state, Details::Roles, &label, MUTED, tab) {
        return;
    }
    let locked = state.feature.phase.active();
    let selected = state.panel.selected_role;
    let assignment = state.roles.get(selected);
    let resolved = state.roles.resolved_provider(selected, agent);
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.,
            padding: UiRect::new(px(10.), px(8.), px(4.), px(8.)),
            row_gap: px(6.),
            ..default()
        })
        .with_children(|panel| {
            if !state.role_error.is_empty() {
                activity_detail(panel, &state.role_error);
            } else if locked {
                native_panel::text(panel, "Stop active work to change role assignments.", MUTED);
            }
            panel
                .spawn(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: px(6.),
                    row_gap: px(4.),
                    ..default()
                })
                .with_children(|row| {
                    for role in roles::FeatureRole::ALL {
                        styled_button(
                            row,
                            role.label(),
                            Action::SelectRole(role),
                            *tab,
                            role == selected,
                            false,
                        );
                        *tab += 1;
                    }
                });
            for role in roles::FeatureRole::ALL {
                let line = format!(
                    "{}: {}",
                    role.label(),
                    state.roles.role_summary(role, agent, &state.role_catalogs)
                );
                native_panel::text(
                    panel,
                    &line,
                    if role == selected {
                        native_panel::INK
                    } else {
                        MUTED
                    },
                );
            }
            native_panel::text(panel, "Provider", native_panel::INK);
            panel
                .spawn(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: px(6.),
                    row_gap: px(4.),
                    ..default()
                })
                .with_children(|row| {
                    styled_button(
                        row,
                        "Settings default",
                        Action::RoleDefault(selected),
                        *tab,
                        assignment.is_default(),
                        locked,
                    );
                    *tab += 1;
                    for (index, provider) in agent_engine::providers().enumerate() {
                        let allowed = provider.require_role(selected.access()).is_ok();
                        let label = if allowed {
                            provider.label.to_owned()
                        } else {
                            format!("{} (review only)", provider.label)
                        };
                        styled_button(
                            row,
                            &label,
                            Action::RoleProvider(selected, index),
                            *tab,
                            assignment.provider.as_deref() == Some(provider.id),
                            locked || !allowed,
                        );
                        *tab += 1;
                    }
                });
            match resolved {
                Err(error) => activity_detail(panel, &error),
                Ok(provider) => {
                    let loading = state.role_catalogs.is_loading(provider.id);
                    let catalog = state.role_catalogs.catalog(provider.id);
                    let catalog_error = state.role_catalogs.error(provider.id);
                    native_panel::text(
                        panel,
                        &format!("Model ({})", provider.label),
                        native_panel::INK,
                    );
                    panel
                        .spawn(Node {
                            flex_wrap: FlexWrap::Wrap,
                            column_gap: px(6.),
                            row_gap: px(4.),
                            ..default()
                        })
                        .with_children(|row| {
                            styled_button(
                                row,
                                "Refresh models",
                                Action::RoleRefresh(selected),
                                *tab,
                                false,
                                loading,
                            );
                            *tab += 1;
                            styled_button(
                                row,
                                "Provider default",
                                Action::RoleModelDefault(selected),
                                *tab,
                                assignment.model.is_none(),
                                locked,
                            );
                            *tab += 1;
                        });
                    let status = if loading {
                        "Loading models…"
                    } else if let Some(error) = catalog_error {
                        error
                    } else if catalog.is_some_and(|c| c.choices.is_empty()) {
                        "Provider returned no selectable models."
                    } else if catalog.is_none() {
                        "Select Refresh models to load choices."
                    } else {
                        ""
                    };
                    panel
                        .spawn(Node {
                            min_height: px(22.),
                            flex_shrink: 0.,
                            ..default()
                        })
                        .with_children(|line| {
                            if !status.is_empty() {
                                native_panel::text(line, status, MUTED);
                            }
                        });
                    panel
                        .spawn((
                            tablet_scroll::Area,
                            ScrollPosition::default(),
                            Node {
                                height: px(110.),
                                min_height: px(110.),
                                flex_direction: FlexDirection::Column,
                                overflow: Overflow::scroll_y(),
                                row_gap: px(4.),
                                ..default()
                            },
                        ))
                        .with_children(|list| {
                            if let Some(catalog) = catalog {
                                for (index, choice) in catalog.choices.iter().enumerate() {
                                    styled_button(
                                        list,
                                        &choice.name,
                                        Action::RoleModel(selected, index),
                                        *tab,
                                        assignment.model.as_deref() == Some(choice.id.as_str()),
                                        locked,
                                    );
                                    *tab += 1;
                                }
                            }
                        });
                    if let Some(catalog) = catalog {
                        let efforts = catalog.available_efforts_for(assignment.model.as_deref());
                        if !efforts.is_empty() {
                            native_panel::text(panel, "Effort", native_panel::INK);
                            panel
                                .spawn(Node {
                                    flex_wrap: FlexWrap::Wrap,
                                    column_gap: px(6.),
                                    row_gap: px(4.),
                                    ..default()
                                })
                                .with_children(|row| {
                                    styled_button(
                                        row,
                                        "Model default",
                                        Action::RoleEffortDefault(selected),
                                        *tab,
                                        assignment.effort.is_none(),
                                        locked,
                                    );
                                    *tab += 1;
                                    for (index, effort) in efforts.iter().enumerate() {
                                        styled_button(
                                            row,
                                            &effort.name,
                                            Action::RoleEffort(selected, index),
                                            *tab,
                                            assignment.effort.as_deref()
                                                == Some(effort.id.as_str()),
                                            locked,
                                        );
                                        *tab += 1;
                                    }
                                });
                        }
                    }
                }
            }
        });
}

fn draw_body(
    parent: &mut ChildSpawnerCommands,
    state: &Construction,
    agent: &agent_session::Session,
    agents: &[(String, String)],
    tab: i32,
) {
    let mut tab = tab + 10;
    if let Some(approval) = state.approvals.first() {
        native_panel::text(parent, "Agent approval requested", ALERT);
        activity_detail(parent, &approval.description());
    }
    let notice = notice(state);
    if notice.chars().count() > 115 || notice.contains('\n') {
        if disclosure(
            parent,
            state,
            Details::Status,
            "Status details",
            ALERT,
            &mut tab,
        ) {
            activity_detail(parent, notice);
        }
    }
    draw_roles(parent, state, agent, &mut tab);
    let feature = &state.feature;
    if feature.goal.is_empty() {
        return;
    }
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
    let title = preview(&feature.goal, 110);
    parent.spawn((
        Text::new(&title),
        TextFont {
            font_size: bevy::text::FontSize::Px(20.),
            ..native_panel::panel_font()
        },
        TextColor(native_panel::INK),
        Node {
            flex_shrink: 0.,
            ..default()
        },
    ));
    native_panel::text(parent, &status, MUTED);
    if title != feature.goal
        && disclosure(parent, state, Details::Goal, "Full goal", MUTED, &mut tab)
    {
        activity_detail(parent, &feature.goal);
    }
    if let Some(plan) = &feature.plan {
        let heading = if feature.phase == Phase::Planning {
            "Previous checklist".to_owned()
        } else {
            format!("Tasks · Plan {}", feature.revision)
        };
        native_panel::text(parent, &heading, native_panel::INK);
        let assignments = state.workers();
        for (index, task) in plan.tasks.iter().enumerate() {
            let id = task_id(index);
            let report = feature.reports.get(&id);
            let label = state.task_status(&id, &assignments);
            let owner = if assignments.contains_key(&id) {
                " · Worker"
            } else {
                ""
            };
            let summary = format!("{label}{owner} · {}", preview(&task.title, 90));
            if disclosure(
                parent,
                state,
                Details::Task(feature.revision, index),
                &summary,
                task_color(index),
                &mut tab,
            ) {
                parent
                    .spawn(Node {
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.,
                        padding: UiRect::new(px(14.), px(12.), px(3.), px(12.)),
                        row_gap: px(4.),
                        ..default()
                    })
                    .with_children(|details| {
                        if preview(&task.title, 90) != task.title {
                            activity_detail(details, &task.title);
                        }
                        detail(details, "Scope", &task.scope);
                        detail(details, "Acceptance", &task.acceptance);
                        if !task.prerequisites.is_empty() {
                            native_panel::text(details, "Prerequisites", native_panel::INK);
                            for prerequisite in &task.prerequisites {
                                let title = prerequisite
                                    .strip_prefix("task-")
                                    .and_then(|number| number.parse::<usize>().ok())
                                    .and_then(|number| number.checked_sub(1))
                                    .and_then(|index| plan.tasks.get(index))
                                    .map_or(prerequisite.as_str(), |task| task.title.as_str());
                                activity_detail(details, title);
                            }
                        }
                        if let Some(report) = report {
                            detail(details, "Evidence", &report.evidence);
                        }
                    });
            }
        }
        let label = format!("Constraints ({})", plan.constraints.len());
        if !plan.constraints.is_empty()
            && disclosure(parent, state, Details::Constraints, &label, MUTED, &mut tab)
        {
            for constraint in &plan.constraints {
                activity_detail(parent, constraint);
            }
        }
    }
    let label = format!("Agents ({})", agents.len());
    if !agents.is_empty() && disclosure(parent, state, Details::Agents, &label, MUTED, &mut tab) {
        for (role, status) in agents {
            native_panel::text(
                parent,
                &format!("{role} · {status}"),
                plan::worker_task(role).map_or(MUTED, task_color),
            );
        }
    }
}

fn draw_activity(
    parent: &mut ChildSpawnerCommands,
    state: &Construction,
    repo: &Repository,
    mut tab: i32,
) {
    if state.planning_run.is_some() {
        let label = if state.show_planning_activity {
            "Show construction activity"
        } else {
            "Show Architect activity"
        };
        button(parent, label, Action::PlanningActivity, tab);
        tab += 1;
    }
    let history = if state.show_planning_activity {
        &state.planning_history
    } else {
        &state.history
    };
    if !history.is_empty() {
        if disclosure(parent, state, Details::Log, "Session log", MUTED, &mut tab) {
            activity_detail(parent, history);
        }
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
        activity_row(parent, &event, tab + index as i32);
        if state.inspect == Some(event.serial) {
            if activity_title(&event.title) != event.title {
                activity_detail(parent, &event.title);
            }
            if !event.body.is_empty() {
                activity_detail(parent, &event.body);
            }
            for file in event.files {
                let label = format!("{} · line {}", file.path, file.line);
                agent_navigation::draw_measured_link(parent, repo, &file.path, file.line, &label);
            }
        }
    }
}

#[cfg(test)]
mod activity_tests {
    use super::*;

    #[test]
    fn a_disclosure_retains_keyboard_focus_when_its_content_is_rebuilt() {
        let mut world = World::new();
        world.init_resource::<InputFocus>();
        stateful_form(&mut world);
        let mut state = Construction::default();
        state.feature.goal = "A".repeat(150);
        let repo = repository_picker::empty();
        let form_id = world
            .query_filtered::<Entity, With<Form>>()
            .single(&world)
            .unwrap();
        let mut form = world.entity_mut(form_id).take::<Form>().unwrap();
        let agent = agent_session::Session::default();
        draw(
            &mut world.commands(),
            &mut form,
            &state,
            &repo,
            &agent,
            true,
            0.,
            None,
        );
        world.flush();
        let action = Action::Details(Details::Goal);
        let old = find_action(&world, form.summary, action).unwrap();
        world
            .resource_mut::<InputFocus>()
            .set(old, FocusCause::Navigated);
        state.panel.expanded = Some(Details::Goal);
        draw(
            &mut world.commands(),
            &mut form,
            &state,
            &repo,
            &agent,
            true,
            0.1,
            Some((old, action)),
        );
        world.flush();
        let replacement = find_action(&world, form.summary, action).unwrap();
        assert_ne!(replacement, old);
        assert_eq!(world.resource::<InputFocus>().get(), Some(replacement));
    }

    fn stateful_form(world: &mut World) {
        world
            .commands()
            .spawn(Node::default())
            .with_children(|parent| {
                spawn(parent, &mut 0);
            });
        world.flush();
    }

    #[test]
    fn feature_review_keeps_long_details_out_of_the_default_task_list() {
        let mut state = Construction::default();
        state.feature.goal = "Make the repository easier to review".into();
        state.feature.phase = Phase::Review;
        state.feature.plan = Some(super::super::plan::Plan {
            constraints: vec!["Long constraint details".into()],
            tasks: vec![super::super::plan::Task {
                title: "Index new source files".into(),
                scope: "Long scope details".into(),
                acceptance: "Long acceptance details".into(),
                prerequisites: vec![],
            }],
        });
        let agent = agent_session::Session::default();
        let mut world = World::new();
        world
            .commands()
            .spawn(Node::default())
            .with_children(|parent| {
                draw_body(parent, &state, &agent, &[], 10);
            });
        world.flush();
        let texts = world
            .query::<&Text>()
            .iter(&world)
            .map(|text| text.0.as_str())
            .collect::<Vec<_>>();
        assert!(
            texts
                .iter()
                .any(|text| text.contains("Index new source files"))
        );
        assert!(!texts.iter().any(|text| text.contains("Long ")));

        state.panel.expanded = Some(Details::Task(0, 0));
        let mut world = World::new();
        world
            .commands()
            .spawn(Node::default())
            .with_children(|parent| {
                draw_body(parent, &state, &agent, &[], 10);
            });
        world.flush();
        let texts = world
            .query::<&Text>()
            .iter(&world)
            .map(|text| text.0.as_str())
            .collect::<Vec<_>>();
        assert!(texts.contains(&"Long scope details"));
        assert!(texts.contains(&"Long acceptance details"));
        assert!(!texts.contains(&"Long constraint details"));
    }

    #[test]
    fn command_rows_keep_one_line_and_full_details_out_of_the_summary() {
        let title = format!("/bin/zsh -lc\n{}\nnext command", "λ".repeat(150));
        let summary = activity_title(&title);
        assert!(!summary.contains('\n'));
        assert!(summary.ends_with('…'));
        assert_eq!(summary.chars().count(), 93);
        assert_eq!(activity_title("Read README"), "Read README");
        let mut world = World::new();
        let event = Activity {
            serial: 1,
            owner: "Foreman".into(),
            title,
            body: String::new(),
            phase: "Working",
            files: vec![],
        };
        world
            .commands()
            .spawn(Node::default())
            .with_children(|parent| activity_row(parent, &event, 1));
        world.flush();
        let (row, node) = world
            .query_filtered::<(Entity, &Node), With<Action>>()
            .single(&world)
            .unwrap();
        assert_eq!(node.flex_shrink, 0.);
        assert_eq!(node.overflow, Overflow::clip());
        let text = world.get::<Children>(row).unwrap()[0];
        assert_eq!(
            world.get::<TextLayout>(text).unwrap().linebreak,
            bevy::text::LineBreak::NoWrap
        );
    }

    #[test]
    fn role_models_drawer_shows_roles_providers_models_and_efforts_before_goal() {
        let mut state = Construction::default();
        state.panel.expanded = Some(Details::Roles);
        state.roles.architect = roles::RoleAssignment {
            provider: Some("codex".into()),
            model: Some("gpt-6.3-astra".into()),
            effort: Some("high".into()),
        };
        state.role_catalogs.insert_for_test(
            "codex",
            Ok(agent_engine::models::Catalog {
                choices: vec![agent_engine::models::Model {
                    id: "gpt-6.3-astra".into(),
                    name: "GPT-6.3-Astra".into(),
                    efforts: vec![
                        agent_engine::models::Effort {
                            id: "low".into(),
                            name: "Low".into(),
                        },
                        agent_engine::models::Effort {
                            id: "high".into(),
                            name: "High".into(),
                        },
                    ],
                    default_effort: Some("low".into()),
                }],
                current: Some("gpt-6.3-astra".into()),
                efforts: Vec::new(),
                current_effort: Some("high".into()),
            }),
        );
        let agent = agent_session::Session::default();
        let mut world = World::new();
        world
            .commands()
            .spawn(Node::default())
            .with_children(|parent| {
                draw_body(parent, &state, &agent, &[], 10);
            });
        world.flush();
        let texts = world
            .query::<&Text>()
            .iter(&world)
            .map(|text| text.0.as_str())
            .collect::<Vec<_>>();
        assert!(texts.iter().any(|t| t.contains("Role models")));
        assert!(texts.contains(&"Architect"));
        assert!(texts.contains(&"Foreman"));
        assert!(texts.contains(&"Worker"));
        assert!(texts.contains(&"GPT-6.3-Astra"));
        assert!(texts.contains(&"Effort"));
        assert!(texts.contains(&"High"));
    }
}
