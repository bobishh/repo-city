//! Desktop controls for MetaMesh rooms and WebRTC audio.
use super::super::agent_engine::room_audio::RoomAudio;
use super::*;
use bevy::{clipboard::Clipboard, input_focus::InputFocus, text::EditableText};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

type MeshRoom = Arc<Mutex<Option<native_mesh::Client>>>;

#[derive(Default)]
pub(super) struct State {
    room: Option<Value>,
    members: Vec<Value>,
    mesh: Option<MeshRoom>,
    member_id: String,
    cursor: u64,
    pose_seq: u64,
    next: f64,
    renew: f64,
    pending: Option<(Task, native_github::Job<Value>)>,
    panel: Option<Entity>,
    roster: Option<Entity>,
    status_label: Option<Entity>,
    fields: Vec<Entity>,
    action: Option<Action>,
    status: String,
    invite: String,
    show_qr: bool,
    invite_qr: Option<Handle<Image>>,
    focus_enabled: bool,
    last_focus: Option<Focus>,
    cues: Vec<Value>,
    opening: bool,
    ice: Vec<Value>,
    media: Option<media::Client>,
    media_ready: bool,
    talking: bool,
    room_microphone_muted: bool,
    agent_audio: Option<Arc<RoomAudio>>,
    agent_output: bool,
    agent_input: bool,
    share_with_agents: bool,
    agent_volume: std::collections::HashMap<String, u8>,
    worktree: collaboration::Worktree,
    worktree_job: Option<native_github::Job<WorktreeResult>>,
    worktree_notice: Option<(String, Entity)>,
    worktree_check: f64,
    outgoing: std::collections::VecDeque<Value>,
    muted: HashSet<String>,
    poses: std::collections::HashMap<String, Value>,
    pub(super) chat: chat::Chat,
}
impl State {
    pub(super) fn agent_worktree(&self) -> Option<&std::path::PathBuf> {
        self.connected()
            .then(|| {
                self.worktree
                    .assignment
                    .as_ref()
                    .map(|assignment| &assignment.checkout)
            })
            .flatten()
    }
    fn publish_voice(&mut self) {
        self.outgoing.push_back(json!({
            "type": "voice",
            "enabled": self.media_ready,
            "speaking": self.talking && self.media_ready,
            "agent_input": self.agent_input && self.media_ready,
            "share_with_agents": self.share_with_agents && self.media_ready,
            "agent_output": self.agent_output && self.media_ready,
        }));
    }

    fn sync_agent_audio(&mut self, audio: Option<Arc<RoomAudio>>) -> bool {
        let audio = audio.filter(|_| self.media_ready && self.connected());
        if self
            .agent_audio
            .as_ref()
            .zip(audio.as_ref())
            .is_some_and(|(old, new)| Arc::ptr_eq(old, new))
            || self.agent_audio.is_none() && audio.is_none()
        {
            return false;
        }
        if let Some(old) = &self.agent_audio {
            old.set_routes(false, false);
            old.set_room_playback(None);
        }
        self.agent_output = false;
        self.agent_input = false;
        self.agent_audio = audio;
        if let Some(media) = &self.media {
            media.command(media::Command::Agent(self.agent_audio.clone()));
        }
        self.publish_voice();
        true
    }

    pub(super) fn connected(&self) -> bool {
        self.room.is_some() && !self.opening
    }
    pub(super) fn chat_room(&self) -> Option<&str> {
        self.room.as_ref().filter(|_| !self.opening)?["id"].as_str()
    }
    pub(super) fn hosts_room(&self) -> bool {
        self.connected()
            && self.room.as_ref().and_then(|room| room["host_id"].as_str())
                == Some(self.member_id.as_str())
    }
    pub(super) fn post_event(&self, body: Value) -> Result<native_github::Job<Value>, String> {
        let mesh = self
            .mesh
            .as_ref()
            .filter(|_| self.connected())
            .ok_or("Connect to the room to share.")?;
        Ok(mesh_job(mesh.clone(), move |client| client.send(body)))
    }
    fn receive_pose(&mut self, from: &str, pose: Value) {
        if !self.members.iter().any(|member| {
            member["id"] == from
                && from != self.member_id
                && member["generation"] == pose["generation"]
        }) {
            return;
        }
        let newer = self
            .poses
            .get(from)
            .is_none_or(|prior| pose_sequence(&pose) > pose_sequence(prior));
        if newer {
            self.poses.insert(from.into(), pose);
        }
    }

    pub(super) fn peers(&self) -> Vec<Value> {
        self.members
            .iter()
            .filter(|member| member["id"].as_str() != Some(self.member_id.as_str()))
            .map(|member| {
                let mut member = member.clone();
                if let Some(pose) = member["id"]
                    .as_str()
                    .and_then(|id| self.poses.get(id))
                    .filter(|pose| pose_sequence(pose) > pose_sequence(&member["pose"]))
                    .cloned()
                {
                    member["pose"] = pose;
                }
                member
            })
            .collect()
    }
}
fn pose_sequence(pose: &Value) -> Option<u64> {
    pose["pose_seq"].as_u64().or_else(|| pose["seq"].as_u64())
}

#[derive(Clone, Copy)]
enum Task {
    Create,
    Join,
    Invite,
    RevokeInvite,
    Poll,
    Renew,
    Leave,
    Close,
    Remove,
}
#[derive(Component, Clone, Copy)]
enum Action {
    OpenControls,
    Create,
    CreateReview,
    ShowQr,
    Join,
    Invite,
    RevokeInvite,
    Leave,
    Close,
    Dismiss,
    Copy,
    Focus,
    Voice,
    ToggleRoomMicrophone,
    ShareAgentOutput,
    ForwardToAgent,
    ShareWithAgents,
    AgentVolume(usize),
    AssignWorktree,
    PublishWorktree,
    AcceptUpdate,
    AlwaysAcceptUpdates,
    ToggleAutoAccept,
    DeferUpdate,
    OpenPublishedDiff(usize),
    Mute(usize),
    ShareCue,
    Fly(usize),
    Cue(usize),
    Remove(usize),
}

enum WorktreeResult {
    Assigned(collaboration::Assignment, String),
    Published,
    Integrated(Result<(), String>),
    Updated(String, collaboration::Update),
}
impl native_panel::Actions<Action> for Party {
    fn activate(&mut self, action: Action) {
        self.native.action = Some(action);
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        update
            .after(repository_picker::open_repository)
            .before(project),
    );
}

pub(in super::super) fn room_controls_button(parent: &mut ChildSpawnerCommands) -> Entity {
    native_panel::button::<_, Party>(
        parent,
        "Room controls",
        native_panel::INK,
        Action::OpenControls,
    )
}

fn enter_room(
    state: &mut State,
    task: Task,
    connect: impl FnOnce() -> Result<(Value, native_mesh::Client), String> + Send + 'static,
) {
    if state.pending.is_some() {
        return;
    }
    let mesh: MeshRoom = Arc::default();
    state.mesh = Some(mesh.clone());
    state.status = "Connecting through MetaMesh…".into();
    state.pending = Some((
        task,
        native_github::Job::spawn(move || {
            let (response, client) = connect()?;
            *mesh.lock().map_err(|_| "Room connection is unavailable.")? = Some(client);
            Ok(response)
        }),
    ));
}

fn mesh_job(
    mesh: MeshRoom,
    run: impl FnOnce(&mut native_mesh::Client) -> Result<Value, String> + Send + 'static,
) -> native_github::Job<Value> {
    native_github::Job::spawn(move || {
        let mut mesh = mesh.lock().map_err(|_| "Room connection is unavailable.")?;
        run(mesh.as_mut().ok_or("Room connection is unavailable.")?)
    })
}

fn mesh_action(state: &mut State, task: Task, event: Value) {
    if state.pending.is_none()
        && let Some(mesh) = &state.mesh
    {
        state.pending = Some((
            task,
            mesh_job(mesh.clone(), move |client| client.send(event)),
        ));
    }
}

fn send_room_change(mesh: &MeshRoom, event: Value) -> Result<(), String> {
    mesh.lock()
        .map_err(|_| "Room connection is unavailable.")?
        .as_mut()
        .ok_or("Room connection is unavailable.")?
        .send(event)?;
    Ok(())
}

fn assign_room_worktree(
    state: &mut State,
    path: String,
    branch: String,
    checks: String,
) -> Result<(), String> {
    if state.worktree_job.is_some() || state.worktree.assignment.is_some() {
        return Ok(());
    }
    let room = state.room.as_ref().ok_or("Join a room first.")?;
    let id = room["id"]
        .as_str()
        .ok_or("Room ID is unavailable.")?
        .to_owned();
    let account = state.member_id.clone();
    let create = state.worktree.state.is_none() && room["host_id"] == account;
    let comparison = &room["comparison"];
    let repository = format!(
        "{}/{}",
        comparison["owner"].as_str().ok_or("No repository owner.")?,
        comparison["repo"].as_str().ok_or("No repository name.")?
    );
    let (branch, base) = if create {
        (
            branch,
            comparison["head_sha"]
                .as_str()
                .ok_or("No pinned room revision.")?
                .to_owned(),
        )
    } else {
        let current = state
            .worktree
            .state
            .as_ref()
            .ok_or("Wait for the host to start branch collaboration.")?;
        (current.branch.clone(), current.accepted.clone())
    };
    let mesh = state
        .mesh
        .clone()
        .ok_or("Room connection is unavailable.")?;
    if path.trim().is_empty() || branch.trim().is_empty() {
        return Err("Enter a local checkout and shared branch.".into());
    }
    state.worktree.status = "Preparing the assigned room worktree…".into();
    state.worktree_job = Some(native_github::Job::spawn(move || {
        let assignment = collaboration::assign(
            &id,
            &account,
            std::path::Path::new(path.trim()),
            &repository,
            branch.trim(),
            &base,
            checks.split_whitespace().map(str::to_owned).collect(),
            create,
        )?;
        if create {
            send_room_change(
                &mesh,
                json!({"type":"start_collaboration","branch":branch.trim(),"base":base}),
            )?;
        }
        Ok(WorktreeResult::Assigned(assignment, base))
    }));
    Ok(())
}

fn tick_worktree(state: &mut State, now: f64, agent_active: bool) -> bool {
    let mut redraw = false;
    if let Some(result) = state
        .worktree_job
        .as_ref()
        .and_then(native_github::Job::take)
    {
        state.worktree_job = None;
        if state.connected() {
            let worktree = &mut state.worktree;
            let status = match result {
                Ok(WorktreeResult::Assigned(assignment, base)) => {
                    worktree.assignment = Some(assignment);
                    worktree.last_applied = Some(base);
                    "Room worktree ready.".into()
                }
                Ok(WorktreeResult::Published) => {
                    "Published the committed changes to the room.".into()
                }
                Ok(WorktreeResult::Integrated(result)) => {
                    worktree.integration_finished(now);
                    match result {
                        Ok(()) => {
                            "Checks passed. Sent the shared branch revision to the room.".into()
                        }
                        Err(error) => error,
                    }
                }
                Ok(WorktreeResult::Updated(
                    commit,
                    collaboration::Update::Applied | collaboration::Update::Current,
                )) => {
                    worktree.last_applied = Some(commit);
                    worktree.accepting = false;
                    "Room worktree is up to date.".into()
                }
                Ok(WorktreeResult::Updated(_, collaboration::Update::Pending)) => {
                    "Update pending. Finish local edits or resolve the conflicting change.".into()
                }
                Err(error) => error,
            };
            redraw = worktree.status != status;
            worktree.status = status;
            worktree.save_status();
        }
    }
    if !state.connected() || state.worktree_job.is_some() || now < state.worktree_check {
        return redraw;
    }
    state.worktree_check = now + 2.;
    let (Some(assignment), Some(collaborating), Some(mesh)) = (
        state.worktree.assignment.clone(),
        state.worktree.state.clone(),
        state.mesh.clone(),
    ) else {
        return redraw;
    };
    if assignment.intent() == Some(collaboration::Intent::Publish) {
        let _ = assignment.clear_intent();
        state.worktree_job = Some(native_github::Job::spawn(move || {
            send_room_change(
                &mesh,
                collaboration::publish(&assignment, &collaborating.accepted)?,
            )?;
            Ok(WorktreeResult::Published)
        }));
        return true;
    }
    if assignment.intent() == Some(collaboration::Intent::Accept) {
        let _ = assignment.clear_intent();
        state.worktree.deferred = None;
        state.worktree.accepting = true;
    }
    if !collaborating.changes.is_empty()
        && state.hosts_room()
        && state.worktree.begin_integration(now, &collaborating)
    {
        state.worktree.status = "Verifying the combined room changes…".into();
        state.worktree_job = Some(native_github::Job::spawn(move || {
            Ok(WorktreeResult::Integrated(
                collaboration::integrate_remote(&assignment, &collaborating)
                    .and_then(|event| send_room_change(&mesh, event)),
            ))
        }));
        return true;
    }
    if let Some(commit) = state.worktree.next_update(agent_active).map(str::to_owned) {
        state.worktree_job = Some(native_github::Job::spawn(move || {
            let outcome = collaboration::apply_remote(&assignment, &commit)?;
            Ok(WorktreeResult::Updated(commit, outcome))
        }));
    }
    redraw
}

fn draw_update_notice(commands: &mut Commands, state: &mut State) {
    let commit = state
        .worktree
        .available()
        .filter(|_| {
            state.connected()
                && !state.worktree.accepting
                && state
                    .worktree
                    .assignment
                    .as_ref()
                    .is_some_and(|assignment| !assignment.auto_accept)
        })
        .map(str::to_owned);
    if state.worktree_notice.as_ref().map(|(commit, _)| commit) == commit.as_ref() {
        return;
    }
    if let Some((_, entity)) = state.worktree_notice.take() {
        commands.entity(entity).despawn();
    }
    if let Some(commit) = commit {
        let panel = commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    right: px(20.),
                    top: px(90.),
                    padding: UiRect::all(px(12.)),
                    row_gap: px(6.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                BackgroundColor(Color::srgb(0.06, 0.1, 0.13)),
                GlobalZIndex(22),
            ))
            .with_children(|panel| {
                panel.spawn((
                    Text::new(format!("Room update · {}", &commit[..8])),
                    native_panel::panel_font(),
                    TextColor(native_panel::INK),
                ));
                panel
                    .spawn(Node {
                        column_gap: px(6.),
                        ..default()
                    })
                    .with_children(|row| {
                        native_panel::button::<_, Party>(
                            row,
                            "Accept",
                            native_panel::INK,
                            Action::AcceptUpdate,
                        );
                        native_panel::button::<_, Party>(
                            row,
                            "Defer",
                            native_panel::INK,
                            Action::DeferUpdate,
                        );
                        native_panel::button::<_, Party>(
                            row,
                            "Always accept",
                            native_panel::INK,
                            Action::AlwaysAcceptUpdates,
                        );
                    });
            })
            .id();
        state.worktree_notice = Some((commit, panel));
    }
}
fn comparison(repo: &Repository, target: &native_github::Target) -> Result<Value, String> {
    if repo.is_worktree() {
        return Err(
            "Open a pinned GitHub revision before creating a room. Worktree source stays local."
                .into(),
        );
    }
    let (owner, name, pull) = target.parts();
    let sha = |value: &str| {
        matches!(value.len(), 40 | 64) && value.bytes().all(|c| c.is_ascii_hexdigit())
    };
    if !sha(&repo.revision) || repo.baseline.as_deref().is_none_or(|base| !sha(base)) {
        return Err(
            "Choose a GitHub revision with a comparison base before creating a room.".into(),
        );
    }
    Ok(
        json!({"owner":owner,"repo":name,"head_sha":repo.revision,"base_sha":repo.baseline,"layout_version":2,
        "pr_number":pull}),
    )
}

fn pinned_pull(comparison: &Value) -> Option<Option<u64>> {
    let Some(value) = comparison
        .as_object()?
        .get("pr_number")
        .filter(|value| !value.is_null())
    else {
        return Some(None);
    };
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|number| *number > 0)
        .map(Some)
}

fn pinned(repo: &Repository, target: Option<&native_github::Target>, room: &Value) -> bool {
    let comparison = &room["comparison"];
    if comparison.is_null() {
        return true;
    }
    if repo.is_worktree()
        || comparison["head_sha"].as_str() != Some(repo.revision.as_str())
        || comparison["base_sha"].as_str() != repo.baseline.as_deref()
    {
        return false;
    }
    let (Some(target), Some(owner), Some(name), Some(pull)) = (
        target,
        comparison["owner"].as_str(),
        comparison["repo"].as_str(),
        pinned_pull(comparison),
    ) else {
        return false;
    };
    let (active_owner, active_name, active_pull) = target.parts();
    active_owner.eq_ignore_ascii_case(owner)
        && active_name.eq_ignore_ascii_case(name)
        && active_pull == pull
}

fn read_focus(value: &Value) -> Option<Focus> {
    let mut value = value.clone();
    let object = value.as_object_mut()?;
    let before = object.remove("side").as_ref().and_then(Value::as_str) == Some("before");
    object.insert("before".into(), Value::Bool(before));
    serde_json::from_value(value).ok()
}

fn write_focus(focus: &Option<Focus>) -> Value {
    let Some(focus) = focus else {
        return Value::Null;
    };
    json!({"path":focus.path,"side":if focus.before {"before"}else{"after"},"face":focus.face,"line":focus.line,"end_line":focus.end_line})
}

pub(super) fn update(
    mut commands: Commands,
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    repo: Res<Repo>,
    mut party: ResMut<Party>,
    mut picker: ResMut<repository_picker::RepositoryPicker>,
    mut review: ResMut<review_notes::Review>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
    fields: Query<&EditableText>,
    mut camera: Query<&mut Pilot, PlayerCamera>,
    mut clipboard: ResMut<Clipboard>,
    windows: Query<&Window, With<PrimaryWindow>>,
    (mut labels, mut images): (Query<&mut Text>, ResMut<Assets<Image>>),
    (agent, canvas, terminal): (
        Res<agent_session::Session>,
        Option<Res<canvas::Canvas>>,
        Option<Res<terminal::Terminal>>,
    ),
    mut last_follow_key: Local<Option<KeyCode>>,
) {
    let now = time.elapsed_secs_f64();
    let talk_key = if agent.follow_key() == KeyCode::F8 {
        KeyCode::F7
    } else {
        KeyCode::F8
    };
    let talk_label = if talk_key == KeyCode::F7 { "F7" } else { "F8" };
    let follow_key_changed = *last_follow_key != Some(agent.follow_key());
    *last_follow_key = Some(agent.follow_key());
    let toggle = keys.just_pressed(KeyCode::F3);
    let mut open_controls = false;
    let result = party
        .native
        .pending
        .as_ref()
        .and_then(|(task, job)| job.take().map(|result| (*task, result)));
    let polled = result
        .as_ref()
        .is_some_and(|(task, _)| matches!(task, Task::Poll | Task::Renew));
    let mut redraw = toggle
        || result
            .as_ref()
            .is_some_and(|(task, _)| !matches!(task, Task::Poll | Task::Renew));
    if let Some((task, result)) = result {
        party.native.pending = None;
        match result {
            Err(error) => {
                redraw = true;
                if matches!(
                    task,
                    Task::Create
                        | Task::Join
                        | Task::Poll
                        | Task::Renew
                        | Task::Leave
                        | Task::Close
                ) {
                    party.native.room = None;
                    party.native.mesh = None;
                    party.native.worktree.disconnect();
                    party.native.worktree_job = None;
                    party.native.members.clear();
                    party.native.media = None;
                    party.native.media_ready = false;
                }
                party.native.status = error;
            }
            Ok(value) => {
                if matches!(task, Task::Create | Task::Join) {
                    party.native.chat = default();
                    party.native.invite.clear();
                    party.native.invite_qr = None;
                    party.native.show_qr = false;
                    party.native.cues.clear();
                    party.native.poses.clear();
                    party.native.muted.clear();
                    party.native.room_microphone_muted = false;
                    party.native.share_with_agents = false;
                    party.native.agent_volume.clear();
                    party.native.outgoing.clear();
                }
                if matches!(task, Task::Create | Task::Join) {
                    party.native.ice = configured_ice();
                }
                if matches!(task, Task::Create | Task::Join | Task::Renew) {
                    if let Some(id) = value["member"]["id"].as_str() {
                        party.native.member_id = id.into();
                    }
                    party.native.renew = now + 240.;
                }
                if value["reconnected"] == true {
                    party.native.media = None;
                    party.native.media_ready = false;
                    party.native.talking = false;
                    party.native.last_focus = None;
                    party.native.status = "Room reconnected. Enable voice to resume.".into();
                    redraw = true;
                }
                if let Some(error) = value["send_error"].as_str() {
                    party.native.status = error.into();
                }
                if let Some(room) = value.get("room") {
                    if room["closed"] == true {
                        party.native.room = None;
                        party.native.members.clear();
                        party.native.media = None;
                        party.native.media_ready = false;
                        party.native.status = "Room closed. Solo mode.".into();
                    } else {
                        party.native.room = Some(room.clone());
                    }
                }
                if let Some(members) = value["members"].as_array() {
                    party.native.members = members.clone();
                    party.native.poses.retain(|id, pose| {
                        members.iter().any(|member| {
                            member["id"] == id.as_str()
                                && member["generation"] == pose["generation"]
                        })
                    });
                    if let Some(media) = &party.native.media {
                        media.command(media::Command::Members(members.clone()));
                    }
                }
                if let Some(cursor) = value["cursor"].as_u64() {
                    party.native.cursor = cursor;
                }
                if let Some(value) = value.get("collaboration") {
                    let updated = serde_json::from_value(value.clone()).ok().flatten();
                    if updated != party.native.worktree.state {
                        party.native.worktree.state = updated;
                        party.native.worktree.save_status();
                        redraw = true;
                    }
                }
                for event in value["events"].as_array().into_iter().flatten() {
                    if event["type"] == "chat" || event["type"] == "sketch" {
                        party.native.chat.receive(event);
                    }
                    if event["type"] == "pose" {
                        if let Some(from) = event["from"].as_str() {
                            party.native.receive_pose(from, event.clone());
                        }
                    }
                    if event["type"] == "signal" {
                        if let (Some(media), Some(from)) =
                            (&party.native.media, event["from"].as_str())
                        {
                            media.command(media::Command::Signal {
                                from: from.into(),
                                signal: event["signal"].clone(),
                            });
                        }
                    }
                    if event["type"] == "cue" {
                        if party.native.cues.len() >= 32 {
                            party.native.cues.remove(0);
                        }
                        party.native.cues.push(event.clone());
                    }
                }
                match task {
                    Task::Create | Task::Join => {
                        if let Some(id) = party
                            .native
                            .room
                            .as_ref()
                            .and_then(|room| room["id"].as_str())
                        {
                            party.native.worktree.assignment =
                                collaboration::Assignment::load(id, &party.native.member_id);
                            party.native.worktree.save_status();
                        }
                        review.auto_publish = false;
                        party.native.focus_enabled = false;
                        party.native.status =
                            "Connected. Focus sharing and microphone are off.".into();
                        if let Some(room) = party
                            .native
                            .room
                            .as_ref()
                            .filter(|room| !pinned(&repo.0, picker.github.as_ref(), room))
                        {
                            let mut comparison = room["comparison"].clone();
                            let opened = if let Some(pull) = pinned_pull(&comparison) {
                                // Browser invitations may encode the pull request number as a string.
                                comparison["pr_number"] = json!(pull);
                                picker.open_party(&comparison)
                            } else {
                                Err("Invalid room pull request.".into())
                            };
                            party.native.opening = opened.is_ok();
                            party.native.status = match opened {
                                Ok(()) => "Loading the room's pinned comparison…".into(),
                                Err(error) => error,
                            };
                        }
                    }
                    Task::Invite => {
                        party.native.invite = value["invite_url"].as_str().unwrap_or("").into();
                        party.native.invite_qr = None;
                        party.native.status =
                            "Anyone with this unused invitation can join once.".into();
                        if party.native.show_qr {
                            party.native.invite_qr =
                                invitation_image(&party.native.invite, &mut images);
                        }
                    }
                    Task::RevokeInvite => {
                        party.native.invite.clear();
                        party.native.invite_qr = None;
                        party.native.show_qr = false;
                        party.native.status = "Invitation revoked.".into();
                    }
                    Task::Leave | Task::Close => {
                        party.native.opening = false;
                        party.native.room = None;
                        party.native.mesh = None;
                        party.native.worktree.disconnect();
                        party.native.worktree_job = None;
                        party.native.members.clear();
                        party.native.cues.clear();
                        party.native.media = None;
                        party.native.media_ready = false;
                        party.native.status =
                            "Solo mode. Private drafts remain on this device.".into();
                    }
                    _ => {}
                }
            }
        }
    }
    if party.native.opening && party.native.pending.is_none() {
        if party
            .native
            .room
            .as_ref()
            .is_some_and(|room| pinned(&repo.0, picker.github.as_ref(), room))
        {
            party.native.opening = false;
            party.native.status = "Connected to the pinned comparison.".into();
            redraw = true;
        } else if !picker.party_loading() {
            party.native.opening = false;
            party.native.status = "Could not load the room's pinned comparison. Room voice and chat remain available.".into();
            redraw = true;
        }
    }
    let common_scene = party
        .native
        .room
        .as_ref()
        .is_some_and(|room| pinned(&repo.0, picker.github.as_ref(), room));
    let review_ready = common_scene
        && party
            .native
            .room
            .as_ref()
            .is_some_and(|room| room["comparison"].is_object());
    let value = |index: usize| {
        party
            .native
            .fields
            .get(index)
            .and_then(|entity| fields.get(*entity).ok())
            .map(|field| field.editor().text().to_string())
            .unwrap_or_default()
    };
    let invite_input = if party.native.room.is_none() {
        value(0)
    } else {
        String::new()
    };
    let (checkout_input, branch_input, checks_input) = if party.native.room.is_some() {
        (value(0), value(1), value(2))
    } else {
        (String::new(), String::new(), String::new())
    };
    let editing = focus.get().is_some_and(|entity| fields.contains(entity))
        || canvas.as_deref().is_some_and(canvas::Canvas::typing)
        || terminal.as_deref().is_some_and(|terminal| terminal.active);
    if party.native.connected() && !editing && keys.just_pressed(KeyCode::F9) {
        party.native.action = Some(Action::ToggleRoomMicrophone);
    }
    if let Some(action) = party.native.action.take() {
        redraw = true;
        match action {
            Action::OpenControls => open_controls = true,
            Action::Dismiss => {
                if let Some(panel) = party.native.panel.take() {
                    native_panel::close(&mut commands, panel, &mut focus, &parents);
                }
                redraw = false;
            }
            Action::Copy => {
                let _ = clipboard.set_text(party.native.invite.clone());
                redraw = false;
            }
            Action::Focus => party.native.focus_enabled = !party.native.focus_enabled,
            Action::ToggleRoomMicrophone => {
                party.native.room_microphone_muted = !party.native.room_microphone_muted;
            }
            Action::AssignWorktree => {
                let result = if agent.work_in_progress() {
                    Err("Finish the active agent turn before assigning a room worktree.".into())
                } else {
                    assign_room_worktree(
                        &mut party.native,
                        checkout_input.clone(),
                        branch_input.clone(),
                        checks_input.clone(),
                    )
                };
                if let Err(error) = result {
                    party.native.worktree.status = error;
                }
            }
            Action::PublishWorktree => {
                if let Some(assignment) = &party.native.worktree.assignment
                    && let Some(path) = assignment.checkout.to_str()
                    && let Err(error) =
                        collaboration::mcp_request(path, collaboration::Intent::Publish)
                {
                    party.native.worktree.status = error;
                }
            }
            Action::AcceptUpdate => {
                party.native.worktree.deferred = None;
                party.native.worktree.accepting = true;
            }
            Action::DeferUpdate => {
                party.native.worktree.deferred =
                    party.native.worktree.available().map(str::to_owned);
                party.native.worktree.accepting = false;
            }
            Action::OpenPublishedDiff(index) => {
                if let Some(change) = party
                    .native
                    .worktree
                    .state
                    .as_ref()
                    .and_then(|state| state.changes.get(index))
                    && let Some(comparison) = party
                        .native
                        .room
                        .as_ref()
                        .and_then(|room| room.get("comparison"))
                    && let (Some(owner), Some(repository)) =
                        (comparison["owner"].as_str(), comparison["repo"].as_str())
                {
                    let url = format!(
                        "https://github.com/{owner}/{repository}/compare/{}...{}",
                        change.base, change.tip
                    );
                    if let Err(error) = native_github::open_browser_url(&url) {
                        party.native.worktree.status = error;
                    }
                }
            }
            Action::AlwaysAcceptUpdates | Action::ToggleAutoAccept => {
                let enable = matches!(action, Action::AlwaysAcceptUpdates)
                    || party
                        .native
                        .worktree
                        .assignment
                        .as_ref()
                        .is_some_and(|assignment| !assignment.auto_accept);
                if let Err(error) = party.native.worktree.set_auto_accept(enable) {
                    party.native.worktree.status = error;
                }
                party.native.worktree.save_status();
            }
            Action::ShareAgentOutput | Action::ForwardToAgent => {
                if let Some(audio) = party.native.agent_audio.clone() {
                    if matches!(action, Action::ShareAgentOutput) {
                        party.native.agent_output = !party.native.agent_output;
                    } else {
                        party.native.agent_input = !party.native.agent_input;
                    }
                    audio.set_routes(party.native.agent_output, party.native.agent_input);
                    party.native.publish_voice();
                }
            }
            Action::ShareWithAgents => {
                party.native.share_with_agents = !party.native.share_with_agents;
                party.native.publish_voice();
            }
            Action::AgentVolume(index) => {
                if let Some(id) = party
                    .native
                    .members
                    .get(index)
                    .and_then(|member| member["id"].as_str())
                    .map(str::to_owned)
                {
                    let volume = party.native.agent_volume.entry(id.clone()).or_insert(100);
                    *volume = match *volume {
                        100 => 50,
                        50 => 0,
                        _ => 100,
                    };
                    let percent = *volume;
                    if let Some(media) = &party.native.media {
                        media.command(media::Command::AgentVolume { peer: id, percent });
                    }
                }
            }
            Action::Voice => {
                if party.native.media.is_some() {
                    party.native.media = None;
                    party.native.media_ready = false;
                    party.native.talking = false;
                    party.native.publish_voice();
                    party.native.status = "Microphone disabled.".into();
                } else if party.native.connected() {
                    match media::Client::start() {
                        Ok(media) => {
                            media.command(media::Command::Enable {
                                id: party.native.member_id.clone(),
                                ice: party.native.ice.clone(),
                            });
                            party.native.media = Some(media);
                            party.native.status = "Opening microphone and speakers…".into();
                        }
                        Err(error) => party.native.status = error,
                    }
                }
            }
            Action::Mute(index) => {
                if let Some(id) = party
                    .native
                    .members
                    .get(index)
                    .and_then(|member| member["id"].as_str())
                    .map(str::to_owned)
                {
                    let muted = if party.native.muted.contains(&id) {
                        party.native.muted.remove(&id);
                        false
                    } else {
                        party.native.muted.insert(id.clone());
                        true
                    };
                    if let Some(media) = &party.native.media {
                        media.command(media::Command::Mute { peer: id, muted });
                    }
                }
            }
            Action::ShareCue => {
                if !review_ready {
                    party.native.status =
                        "Open the pinned comparison to share a code location.".into();
                } else if let Some(focus) = party
                    .projection
                    .as_ref()
                    .and_then(|projection| projection.focus.clone())
                {
                    party
                        .native
                        .outgoing
                        .push_back(json!({"type":"cue","cue":write_focus(&Some(focus))}));
                } else {
                    party.native.status = "Approach a code wall, then share its location.".into();
                }
            }
            Action::Fly(index) => {
                party.destination = party
                    .native
                    .members
                    .get(index)
                    .and_then(|member| read_focus(&member["focus"]));
                if let Some(panel) = party.native.panel.take() {
                    native_panel::close(&mut commands, panel, &mut focus, &parents);
                }
                redraw = false;
            }
            Action::Cue(index) => {
                party.destination = party
                    .native
                    .cues
                    .get(index)
                    .and_then(|cue| read_focus(&cue["cue"]));
                if let Some(panel) = party.native.panel.take() {
                    native_panel::close(&mut commands, panel, &mut focus, &parents);
                }
                redraw = false;
            }
            Action::Create => enter_room(&mut party.native, Task::Create, || {
                native_mesh::host(Value::Null)
            }),
            Action::CreateReview => {
                match picker
                    .party_credentials()
                    .ok_or("Open a GitHub comparison first.".into())
                    .and_then(|(target, _)| comparison(&repo.0, &target))
                {
                    Ok(comparison) => enter_room(&mut party.native, Task::Create, move || {
                        native_mesh::host(comparison)
                    }),
                    Err(error) => party.native.status = error,
                }
            }
            Action::Join => {
                let link = invite_input.clone();
                enter_room(&mut party.native, Task::Join, move || {
                    native_mesh::join(&link)
                });
            }
            Action::Invite | Action::ShowQr | Action::RevokeInvite => {
                let state = &mut party.native;
                if matches!(action, Action::ShowQr) {
                    state.show_qr = !state.show_qr;
                    if !state.invite.is_empty() {
                        if state.show_qr && state.invite_qr.is_none() {
                            state.invite_qr = invitation_image(&state.invite, &mut images);
                        }
                    }
                }
                if state.pending.is_none()
                    && state.hosts_room()
                    && let Some(mesh) = state.mesh.clone()
                {
                    if matches!(action, Action::RevokeInvite) {
                        let invite = state.invite.clone();
                        state.pending = Some((
                            Task::RevokeInvite,
                            mesh_job(mesh, move |client| client.revoke(&invite)),
                        ));
                    } else if matches!(action, Action::Invite)
                        || state.show_qr && state.invite.is_empty()
                    {
                        state.pending =
                            Some((Task::Invite, mesh_job(mesh, |client| client.invite())));
                    }
                }
            }
            Action::Leave | Action::Close => {
                let (task, kind) = if matches!(action, Action::Close) {
                    (Task::Close, "close")
                } else {
                    (Task::Leave, "leave")
                };
                party.native.media = None;
                party.native.media_ready = false;
                mesh_action(&mut party.native, task, json!({"type":kind}));
            }
            Action::Remove(index) => {
                let member_id = party
                    .native
                    .members
                    .get(index)
                    .and_then(|member| member["id"].as_str())
                    .map(str::to_owned);
                mesh_action(
                    &mut party.native,
                    Task::Remove,
                    json!({"type":"remove","member_id":member_id}),
                );
            }
        }
    }
    let media_events = party
        .native
        .media
        .as_ref()
        .map(media::Client::events)
        .unwrap_or_default();
    for event in media_events {
        match event {
            media::Event::Send(value) => {
                if party.native.outgoing.len() < 128 {
                    party.native.outgoing.push_back(value);
                }
            }
            media::Event::Ready => {
                party.native.media_ready = true;
                party.native.publish_voice();
                if let Some(media) = &party.native.media {
                    media.command(media::Command::Members(party.native.members.clone()));
                    for (peer, percent) in &party.native.agent_volume {
                        media.command(media::Command::AgentVolume {
                            peer: peer.clone(),
                            percent: *percent,
                        });
                    }
                }
                party.native.status = format!("Voice enabled. Hold {talk_label} to speak.");
                redraw = true;
            }
            media::Event::Error(error) => {
                party.native.media = None;
                party.native.media_ready = false;
                party.native.publish_voice();
                party.native.status = error;
                redraw = true;
            }
        }
    }
    if party.native.media_ready && windows.single().is_ok_and(|window| !window.focused) {
        party.native.media = None;
        party.native.media_ready = false;
        party.native.talking = false;
        party.native.publish_voice();
        party.native.status =
            "Voice stopped when the window lost focus. Enable it again to resume.".into();
        redraw = true;
    }
    redraw |= party.native.sync_agent_audio(agent.room_audio());
    redraw |= tick_worktree(&mut party.native, now, agent.work_in_progress());
    draw_update_notice(&mut commands, &mut party.native);
    let talking = party.native.media_ready
        && party.native.connected()
        && !party.native.room_microphone_muted
        && (keys.just_pressed(talk_key) || party.native.talking && keys.pressed(talk_key))
        && windows.single().is_ok_and(|window| window.focused);
    if talking != party.native.talking {
        party.native.talking = talking;
        if let Some(media) = &party.native.media {
            media.command(media::Command::Talk(talking));
        }
        party.native.publish_voice();
    }
    if party.native.room.is_some()
        && party.native.pending.is_none()
        && now >= party.native.next
        && let Some(mesh) = party.native.mesh.clone()
    {
        party.native.next = now + 0.1;
        if now >= party.native.renew {
            party.native.pending = Some((Task::Renew, mesh_job(mesh, native_mesh::Client::renew)));
        } else {
            let after = party.native.cursor;
            let projection = party
                .projection
                .clone()
                .filter(|_| party.native.connected() && common_scene);
            let previous = party.native.last_focus.clone();
            party.native.last_focus = projection.as_ref().and_then(|value| {
                party
                    .native
                    .focus_enabled
                    .then(|| value.focus.clone())
                    .flatten()
            });
            let focus_changed = previous != party.native.last_focus;
            let shared_focus = party.native.last_focus.clone();
            party.native.pose_seq += 1;
            let pose_seq = party.native.pose_seq;
            let outgoing = party.native.outgoing.drain(..).collect::<Vec<_>>();
            party.native.pending = Some((
                Task::Poll,
                mesh_job(mesh, move |client| {
                    let mut result = client.poll(after)?;
                    if result["reconnected"] == true {
                        return Ok(result);
                    }
                    for message in outgoing {
                        if let Err(error) = client.send(message) {
                            result["send_error"] = json!(error);
                        }
                    }
                    if let Some(projection) = projection {
                        if let Some(pose) = projection.pose {
                            client.send(json!({"type":"pose","seq":pose_seq,"position":pose.position,"forward":pose.forward}))?;
                        }
                        if focus_changed {
                            client
                                .send(json!({"type":"focus","focus":write_focus(&shared_focus)}))?;
                        }
                    }
                    Ok(result)
                }),
            ));
        }
    }
    if toggle && party.native.panel.is_some() {
        if let Some(panel) = party.native.panel.take() {
            native_panel::close(&mut commands, panel, &mut focus, &parents);
        }
    } else if (redraw || follow_key_changed)
        && (toggle || open_controls || party.native.panel.is_some())
    {
        let panel = if let Some(panel) = party.native.panel {
            native_panel::refresh_tablet(&mut commands, panel, "Review party · F3");
            panel
        } else {
            native_panel::panel(&mut commands, "Review party · F3", 580.)
        };
        party.native.panel = Some(panel);
        party.native.fields.clear();
        let state = &mut party.native;
        commands.entity(panel).with_children(|parent| {
            state.status_label = Some(parent.spawn((Text::new(if state.status.is_empty() { "Create a room or open an invitation." } else { &state.status }), native_panel::panel_font(), TextColor(native_panel::INK), Node { min_height: px(46.), ..default() })).id());
            if state.room.is_none() {
                native_panel::button::<_, Party>(parent, "Create room", native_panel::INK, Action::Create);
                native_panel::button::<_, Party>(parent, "Create room for this comparison", native_panel::INK, Action::CreateReview);
                state.fields.push(native_panel::input(parent, "Invitation link", &invite_input, 0, false));
                native_panel::button::<_, Party>(parent, "Join invitation", native_panel::INK, Action::Join);
            } else {
                if state.hosts_room() {
                    native_panel::button::<_, Party>(parent, "Create invitation", native_panel::INK, Action::Invite);
                    native_panel::button::<_, Party>(parent, if state.show_qr { "Hide QR" } else { "Show QR" }, native_panel::INK, Action::ShowQr);
                    if !state.invite.is_empty() {
                        native_panel::button::<_, Party>(parent, "Copy invitation link", native_panel::INK, Action::Copy);
                        native_panel::button::<_, Party>(parent, "Revoke invitation", native_panel::INK, Action::RevokeInvite);
                    }
                    if state.show_qr && let Some(image) = &state.invite_qr {
                        parent.spawn((ImageNode::new(image.clone()), Node { width: px(280.), height: px(280.), ..default() }));
                    }
                }
                if review_ready {
                    native_panel::button::<_, Party>(parent, if state.focus_enabled { "Share reading focus: on" } else { "Share reading focus: off" }, native_panel::INK, Action::Focus);
                    native_panel::button::<_, Party>(parent, "Share current code location", native_panel::INK, Action::ShareCue);
                }
                native_panel::button::<_, Party>(parent, &if state.media.is_some() { format!("Disable voice · hold {talk_label} to talk") } else { "Enable voice · microphone permission".into() }, native_panel::INK, Action::Voice);
                native_panel::button::<_, Party>(parent, if state.room_microphone_muted { "Unmute room microphone · F9" } else { "Mute room microphone · F9" }, native_panel::INK, Action::ToggleRoomMicrophone);
                native_panel::button::<_, Party>(parent, if state.share_with_agents { "Allow my voice to reach party agents: on" } else { "Allow my voice to reach party agents: off" }, native_panel::INK, Action::ShareWithAgents);
                if state.agent_audio.is_some() {
                    native_panel::button::<_, Party>(parent, if state.agent_output { "Agent voice: everyone in the room" } else { "Agent voice: only you" }, native_panel::INK, Action::ShareAgentOutput);
                    native_panel::button::<_, Party>(parent, if state.agent_input { "Send consenting participants to my agent: on" } else { "Send consenting participants to my agent: off" }, native_panel::INK, Action::ForwardToAgent);
                } else {
                    parent.spawn((Text::new("Room routing requires room voice and a connected agent with audio support."), native_panel::panel_font(), TextColor(native_panel::INK)));
                }
                if review_ready {
                parent.spawn((Text::new("Collaboration settings"), native_panel::panel_font(), TextColor(native_panel::INK)));
                if let Some(assignment) = &state.worktree.assignment {
                    native_panel::button::<_, Party>(parent, if assignment.auto_accept { "[x] Automatically accept room updates" } else { "[ ] Automatically accept room updates" }, native_panel::INK, Action::ToggleAutoAccept);
                    native_panel::button::<_, Party>(parent, "Publish committed changes", native_panel::INK, Action::PublishWorktree);
                    if state.worktree.state.as_ref().is_some_and(|shared| state.worktree.last_applied.as_deref() != Some(shared.accepted.as_str())) {
                        native_panel::button::<_, Party>(parent, "Accept available room update", native_panel::INK, Action::AcceptUpdate);
                    }
                } else if state.hosts_room() || state.worktree.state.is_some() {
                    state.fields.push(native_panel::input(parent, "Local Git checkout path", &checkout_input, 0, false));
                    if state.worktree.state.is_none() {
                        state.fields.push(native_panel::input(parent, "Shared branch", &branch_input, 1, false));
                        state.fields.push(native_panel::input(parent, "Verification command", &checks_input, 2, false));
                    }
                    native_panel::button::<_, Party>(parent, "Create assigned room worktree", native_panel::INK, Action::AssignWorktree);
                }
                if let Some(shared) = &state.worktree.state {
                    parent.spawn((Text::new(format!("{} · accepted {} · {} published changes pending", shared.branch, &shared.accepted[..8], shared.changes.len())), native_panel::panel_font(), TextColor(native_panel::INK)));
                    for (index, change) in shared.changes.iter().enumerate() {
                        native_panel::button::<_, Party>(parent, &format!("View {} · {}", change.branch, &change.tip[..8]), native_panel::INK, Action::OpenPublishedDiff(index));
                    }
                }
                parent.spawn((Text::new(&state.worktree.status), native_panel::panel_font(), TextColor(native_panel::INK), Node { min_height: px(25.), ..default() }));
                }
                let roster = parent.spawn(Node { flex_direction: FlexDirection::Column, min_height: px(100.), max_height: px(220.), overflow: Overflow::scroll_y(), ..default() }).with_children(|parent| draw_roster(parent, state)).id();
                state.roster = Some(roster);
                native_panel::button::<_, Party>(parent, "Leave room", native_panel::INK, Action::Leave);
                let host = state.room.as_ref().and_then(|room| room["host_id"].as_str()) == Some(state.member_id.as_str());
                if host {
                    native_panel::button::<_, Party>(parent, "Close room", native_panel::INK, Action::Close);
                }
            }
            native_panel::button::<_, Party>(parent, "Close controls", native_panel::INK, Action::Dismiss);
        });
        if let Ok(mut pilot) = camera.single_mut() {
            pilot.captured = false;
        }
    } else if polled && party.native.panel.is_some() {
        if let Some(roster) = party.native.roster {
            commands
                .entity(roster)
                .despawn_children()
                .with_children(|parent| draw_roster(parent, &party.native));
        }
        if let Some(label) = party.native.status_label
            && let Ok(mut text) = labels.get_mut(label)
        {
            **text = party.native.status.clone();
        }
    }
}

fn draw_roster(parent: &mut ChildSpawnerCommands, state: &State) {
    let host = state
        .room
        .as_ref()
        .and_then(|room| room["host_id"].as_str())
        == Some(state.member_id.as_str());
    for (index, member) in state.members.iter().enumerate() {
        let login = member["login"].as_str().unwrap_or("Reviewer");
        let speaking = if member["voice"]["speaking"] == true {
            " · speaking"
        } else {
            ""
        };
        let label = member["focus"]["path"].as_str().map_or_else(
            || format!("@{login} · flying{speaking}"),
            |path| format!("@{login} · {path}{speaking}"),
        );
        native_panel::button::<_, Party>(parent, &label, native_panel::INK, Action::Fly(index));
        if member["id"].as_str() != Some(state.member_id.as_str()) {
            native_panel::button::<_, Party>(
                parent,
                if state.muted.contains(member["id"].as_str().unwrap_or("")) {
                    "Unmute reviewer"
                } else {
                    "Mute reviewer"
                },
                native_panel::INK,
                Action::Mute(index),
            );
            if member["voice"]["agent_output"] == true {
                let volume = state
                    .agent_volume
                    .get(member["id"].as_str().unwrap_or(""))
                    .copied()
                    .unwrap_or(100);
                native_panel::button::<_, Party>(
                    parent,
                    &format!("@{login} agent voice · {volume}%"),
                    native_panel::INK,
                    Action::AgentVolume(index),
                );
            }
            if host {
                native_panel::button::<_, Party>(
                    parent,
                    &format!("Remove @{login}"),
                    native_panel::INK,
                    Action::Remove(index),
                );
            }
        }
    }
    for (index, cue) in state.cues.iter().enumerate() {
        native_panel::button::<_, Party>(
            parent,
            cue["cue"]["path"].as_str().unwrap_or("Shared location"),
            native_panel::INK,
            Action::Cue(index),
        );
    }
}

fn configured_ice() -> Vec<Value> {
    std::env::var("REVIEW_PARTY_ICE_SERVERS")
        .ok()
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_else(|| vec![json!({"urls": "stun:stun.l.google.com:19302"})])
}

fn invitation_image(link: &str, images: &mut Assets<Image>) -> Option<Handle<Image>> {
    use bevy::image::ImageSampler;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let (width, cells) = room_invite::qr_cells(link).ok()?;
    let mut image = Image::new(
        Extent3d {
            width: width as u32,
            height: width as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        cells
            .into_iter()
            .flat_map(|cell| {
                if cell == 0 {
                    [16, 36, 44, 255]
                } else {
                    [222, 249, 239, 255]
                }
            })
            .collect(),
        TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::nearest();
    Some(images.add(image))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_room_requires_the_same_github_repository_pull_request_and_revisions() {
        let mut repo = repository_picker::empty();
        repo.revision = "a".repeat(40);
        repo.baseline = Some("b".repeat(40));
        let mut room = json!({"comparison": {
            "owner": "Owner", "repo": "City", "pr_number": 7,
            "head_sha": repo.revision, "base_sha": repo.baseline
        }});
        let matches = |input: &str, room: &Value| {
            let target = native_github::Target::parse(input).unwrap();
            pinned(&repo, Some(&target), room)
        };
        assert!(matches("owner/city/pull/7", &room));
        assert!(!matches("fork/city/pull/7", &room));
        assert!(!matches("owner/city/pull/8", &room));
        assert!(!matches("owner/city", &room));
        assert!(!pinned(&repo, None, &room));

        room["comparison"]["pr_number"] = json!("7");
        assert!(matches("owner/city/pull/7", &room));
        assert_eq!(pinned_pull(&room["comparison"]), Some(Some(7)));
        room["comparison"]["base_sha"] = json!("c".repeat(40));
        assert!(!matches("owner/city/pull/7", &room));
        assert!(pinned(&repo, None, &json!({})));
    }
}
