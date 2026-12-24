//! Native agent dialogue and opt-in voice, scoped to the currently inspected checkout.
//! Lifecycle/transcript conventions adapted from bobishh/ecky at
//! c48e376f676663272ee3a06622cd81bacb3f24d7; Tauri/CAD services are not copied.

use super::agent_engine::{self, Approval, Command, Dialogue, Engine, Event, Projection};
mod controls;
mod models;
mod voice_hud;
pub(super) use controls::settings;

use super::*;
use bevy::{input_focus::InputFocus, text::EditableText};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) struct Plugin;
impl bevy::app::Plugin for Plugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Session>()
            .add_systems(
                Startup,
                |mut session: ResMut<Session>| match load_provider() {
                    Ok(provider) => session.selected = provider,
                    Err(error) => session.selection_error = Some(error),
                },
            )
            .add_systems(Startup, voice_hud::spawn)
            .add_systems(Update, voice_hud::update.after(update))
            .add_systems(
                Update,
                update.after(review_tablet::update).before(terminal::update),
            )
            .add_systems(Update, presence.after(update));
        app.add_systems(Update, models::update.after(update));
        controls::register(app);
    }
}

#[derive(Component, Clone, Copy)]
enum Action {
    Connect,
    Send,
    RestoreMessage,
    Voice,
    Stop,
    Disconnect,
    Follow,
    Approve,
    Reject,
    SendKey,
    ApprovalMode,
    FullAccess,
    FollowKey,
}

impl Action {
    fn requires_checkout(self) -> bool {
        !matches!(
            self,
            Self::Disconnect
                | Self::SendKey
                | Self::ApprovalMode
                | Self::FullAccess
                | Self::FollowKey
        )
    }
}
#[derive(Component, Default)]
struct Prompt {
    initialized: bool,
}
#[derive(Component)]
struct HistoryArea {
    follow: bool,
    previous_y: f32,
}
#[derive(Component, Default)]
struct Transcript {
    version: Option<u64>,
    rows: Vec<MessageRow>,
    empty: Option<Entity>,
}

struct MessageRow {
    entity: Entity,
    id: String,
    name: String,
    text: String,
    markdown: bool,
}
#[derive(Component)]
struct Status;
#[derive(Component)]
struct ApprovalText;
#[derive(Component)]
struct ConnectionLabel;
#[derive(Component)]
struct VoiceLabel;

struct CheckoutFailure {
    root: PathBuf,
    error: String,
    retry_at: f64,
}

#[derive(Resource, Default)]
pub(super) struct Session {
    models: models::Picker,
    root: Option<PathBuf>,
    selected: agent_engine::Provider,
    selection_error: Option<String>,
    interaction: controls::Settings,
    client: Option<Box<dyn Engine>>,
    projection: Projection,
    prompt: String,
    pending_send: Option<String>,
    stopping: bool,
    restored_messages: HashSet<String>,
    action: Option<Action>,
    approvals: Vec<Approval>,
    speaking: Arc<AtomicBool>,
    connected: bool,
    follow_agent: bool,
    voice_connected: bool,
    voice_waiting: bool,
    agy_terminal: bool,
    dirty: bool,
    saved_at: f64,
    checkout_failure: Option<CheckoutFailure>,
    status: String,
    voice_error: Option<String>,
    version: u64,
}

impl Session {
    pub(super) fn smoke_start_agy_voice(&mut self) {
        self.selected = agent_engine::AGY;
        self.action = Some(Action::Voice);
    }

    pub(super) fn smoke_stop_agy_voice(&mut self) {
        self.action = Some(Action::Voice);
    }

    pub(super) fn smoke_agy_status(&self) -> (bool, bool) {
        (self.agy_terminal, self.voice_connected)
    }

    pub(super) fn timeline(&self, root: &Path) -> Option<&agent_engine::activity::Timeline> {
        (self.root.as_deref() == Some(root)).then_some(&self.projection.timeline)
    }

    pub(super) fn activity_owner(&self, thread: &str) -> String {
        if self
            .projection
            .dialogue
            .thread
            .as_deref()
            .is_none_or(|primary| primary == thread)
        {
            self.selected.label.into()
        } else {
            format!("Subagent {}", thread.chars().take(8).collect::<String>())
        }
    }

    fn record_engine_event(&mut self, event: &Event) {
        use agent_engine::activity::{Details, Kind, Phase};
        let owner = self
            .projection
            .dialogue
            .thread
            .as_deref()
            .unwrap_or("local-session");
        let approval_description;
        let (thread, key, title, detail, phase) = match event {
            Event::Connected(thread) => (
                thread.as_str(),
                "connection".into(),
                "Connected to provider",
                "",
                Phase::Completed,
            ),
            Event::Replaced { conversation, .. } => (
                conversation.as_str(),
                "connection".into(),
                "Conversation replaced",
                "",
                Phase::Completed,
            ),
            Event::Delivery { id, result } => match result {
                Ok(()) => (
                    owner,
                    format!("delivery:{id}"),
                    "Message delivered",
                    "",
                    Phase::Completed,
                ),
                Err(error) => (
                    owner,
                    format!("delivery:{id}"),
                    "Message delivery failed",
                    error.as_str(),
                    Phase::Failed,
                ),
            },
            Event::Approval(approval) => {
                approval_description = approval.description();
                (
                    owner,
                    format!("request:{}", approval.token),
                    "Permission requested",
                    approval_description.as_str(),
                    Phase::Running,
                )
            }
            Event::Voice { id, active: true } => (
                owner,
                format!("voice:{id}"),
                "Voice connected",
                "",
                Phase::Running,
            ),
            Event::Voice { id, active: false } => (
                owner,
                format!("voice:{id}"),
                "Voice disconnected",
                "",
                Phase::Ended,
            ),
            Event::VoiceWaiting { id } => (
                owner,
                format!("voice:{id}"),
                "Voice waiting for the active turn",
                "",
                Phase::Running,
            ),
            Event::VoiceStarting { id } => (
                owner,
                format!("voice:{id}"),
                "Voice connecting",
                "",
                Phase::Running,
            ),
            Event::StopUnconfirmed(error) => (
                owner,
                "stop-error".into(),
                "Work stop unconfirmed",
                error.as_str(),
                Phase::Failed,
            ),
            Event::Error(error) => (
                owner,
                "session-error".into(),
                "Session error",
                error.as_str(),
                Phase::Failed,
            ),
            Event::VoiceError(error) => (
                owner,
                "voice-error".into(),
                "Voice error",
                error.as_str(),
                Phase::Failed,
            ),
            Event::Closed if self.client.is_some() => (
                owner,
                "connection".into(),
                "Provider disconnected",
                "",
                Phase::Ended,
            ),
            Event::Changed { .. }
            | Event::Models(_)
            | Event::VoiceTerminal { .. }
            | Event::Closed => return,
        };
        let mut details = Details::new(Kind::Session, title);
        details.body = detail.into();
        self.projection
            .timeline
            .record(thread, &key, details, phase);
    }

    pub(super) fn chat_board(&self) -> Vec<review_party::BoardMessage> {
        if self.checkout_failure.is_some() {
            return Vec::new();
        }
        let mut entries: Vec<&agent_engine::state::Message> = Vec::new();
        for message in self
            .projection
            .dialogue
            .messages
            .iter()
            .filter(|message| matches!(message.role.as_str(), "user" | "assistant"))
        {
            if let Some(previous) = entries.last_mut()
                && previous.role == "assistant"
                && message.role == "assistant"
                && previous.id.starts_with("voice:") != message.id.starts_with("voice:")
                && same_spoken_reply(&previous.text, &message.text)
            {
                if !message.id.starts_with("voice:") {
                    *previous = message;
                }
                continue;
            }
            entries.push(message);
        }
        entries
            .into_iter()
            .map(|message| review_party::BoardMessage {
                login: if message.role == "user" {
                    "You"
                } else {
                    self.selected.label
                }
                .into(),
                text: message.text.clone(),
            })
            .collect()
    }

    pub(super) fn follows_agent(&self) -> bool {
        self.checkout_failure.is_none() && self.follow_agent
    }
    pub(super) fn pause_following(&mut self) {
        self.follow_agent = false;
    }

    pub(super) fn report_ui_error(&mut self, error: String) {
        self.status = error;
    }
    pub(super) fn file_activity(&self) -> Option<&agent_engine::state::FileActivity> {
        if self.checkout_failure.is_some() {
            return None;
        }
        self.projection.activity.as_ref()
    }
    pub(super) fn provider(&self) -> agent_engine::Provider {
        self.client
            .as_ref()
            .map_or(self.selected, |client| client.provider())
    }

    pub(super) fn selection_error(&self) -> Option<&str> {
        self.selection_error.as_deref()
    }

    pub(super) fn active_catalog(
        &self,
    ) -> Option<(agent_engine::Provider, &agent_engine::models::Catalog)> {
        self.models
            .catalog()
            .map(|catalog| (self.provider(), catalog))
    }

    pub(super) fn preferred_for(
        &self,
        provider: agent_engine::Provider,
    ) -> Result<(Option<String>, Option<String>), String> {
        Ok((
            models::preferred(provider)?,
            models::preferred_effort(provider)?,
        ))
    }

    pub(super) fn approval_setting(&self) -> Result<agent_engine::ApprovalMode, String> {
        Ok(controls::Settings::load()?.approvals)
    }

    pub(super) fn selected_provider(&self) -> Result<agent_engine::Provider, String> {
        if let Some(error) = &self.selection_error {
            return Err(error.clone());
        }
        Ok(self.selected)
    }

    pub(super) fn feature_settings(
        &self,
        role: agent_engine::RoleAccess,
    ) -> Result<
        (
            agent_engine::Provider,
            Option<String>,
            Option<String>,
            agent_engine::ApprovalMode,
        ),
        String,
    > {
        let provider = self.selected_provider()?;
        provider.require_role(role)?;
        let (model, effort) = self.preferred_for(provider)?;
        Ok((provider, model, effort, self.approval_setting()?))
    }
    pub(super) fn select_provider(
        &mut self,
        provider: agent_engine::Provider,
    ) -> Result<(), String> {
        if self.selected == provider && self.selection_error.is_none() {
            return Ok(());
        }
        if self.agy_terminal {
            return Err("Exit the Antigravity terminal before changing agents.".into());
        }
        if self.pending_send.is_some() || self.projection.turn.is_some() {
            return Err("Stop the active turn before changing agents.".into());
        }
        self.save()?;
        let dialogue = self
            .root
            .as_deref()
            .map(|root| load(root, provider))
            .transpose()?
            .unwrap_or_default();
        write_state(
            &provider_path().ok_or("Could not locate agent settings.")?,
            provider.id.as_bytes(),
        )?;
        self.disconnect();
        self.selected = provider;
        self.selection_error = None;
        self.projection = Projection {
            dialogue,
            ..default()
        };
        self.restored_messages.clear();
        self.status = "Disconnected".into();
        self.version = self.version.wrapping_add(1);
        Ok(())
    }
    pub(super) fn is_speaking(&self) -> bool {
        self.speaking.load(Ordering::Relaxed)
    }
    pub(super) fn canvas_voice_label(&self) -> Option<&'static str> {
        if self.voice_connected {
            Some(if self.is_speaking() {
                "Voice · speaking"
            } else {
                "Voice · on"
            })
        } else if self.voice_waiting || self.voice_active() {
            Some("Voice · connecting")
        } else {
            None
        }
    }

    pub(super) fn voice_active(&self) -> bool {
        self.projection.voice.is_some()
    }

    pub(super) fn work_in_progress(&self) -> bool {
        self.projection.turn.is_some() || self.pending_send.is_some()
    }

    pub(super) fn room_audio(&self) -> Option<Arc<agent_engine::room_audio::RoomAudio>> {
        if self.voice_connected && self.voice_active() {
            self.client.as_ref()?.room_audio()
        } else {
            None
        }
    }

    fn sync_agy_voice(&mut self, voice: terminal::AgyVoice) {
        use terminal::AgyVoice;
        let connected = voice == AgyVoice::Connected;
        let was_connected = std::mem::replace(&mut self.voice_connected, connected);
        if voice == AgyVoice::Off {
            if let Some(id) = self.projection.voice.take() {
                self.record_engine_event(&Event::Voice { id, active: false });
            }
        } else {
            if self.projection.voice.is_none() {
                let id = format!("city-{}", nonce());
                self.projection.voice = Some(id.clone());
                self.record_engine_event(&Event::VoiceStarting { id });
            }
            if connected && !was_connected {
                let id = self
                    .projection
                    .voice
                    .clone()
                    .expect("active Antigravity call");
                self.record_engine_event(&Event::Voice { id, active: true });
            }
        }
    }

    fn connect(&mut self) -> Result<(), String> {
        if let Some(error) = self.switch_error() {
            return Err(error.into());
        }
        if let Some(error) = &self.selection_error {
            return Err(error.clone());
        }
        if self.agy_terminal {
            return Err("Antigravity is open in the VibePad terminal.".into());
        }
        if self.client.is_none() {
            let root = self.root.clone().ok_or("Open a local checkout first.")?;
            self.interaction = controls::Settings::load()?;
            self.client = Some(agent_engine::connect(
                self.selected,
                agent_engine::Start {
                    model: models::preferred(self.selected)?,
                    effort: models::preferred_effort(self.selected)?,
                    root,
                    conversation: self.projection.dialogue.thread.clone(),
                    approval_mode: self.approval_mode(),
                    speaking: self.speaking.clone(),
                    diagnostics: repository_picker::settings_file()
                        .map(|path| path.with_file_name("voice-status.json")),
                    role: agent_engine::RoleAccess::Chat,
                },
            )?);
            self.models.begin();
            self.status = format!("Connecting to local {}…", self.selected.label);
        }
        Ok(())
    }
    fn send(&mut self, command: Command) -> Result<(), String> {
        self.connect()?;
        self.client
            .as_ref()
            .ok_or("Agent is disconnected.")?
            .send(command)
    }
    fn submit_prompt(&mut self, context: String) -> Result<(), String> {
        if !self.can_send() {
            return Ok(());
        }
        let text = self.prompt.trim().to_owned();
        if text.chars().count() > 16_000 {
            return Err("Keep the message within 16000 characters.".into());
        }
        let id = format!("user-awaiting-{}", nonce());
        let prompt = agent_engine::Prompt {
            id: id.clone(),
            text,
            context,
        };
        let previous = self.projection.dialogue.clone();
        self.projection
            .dialogue
            .message(&id, "user", &prompt.text, false);
        self.dirty = true;
        if let Err(error) = self.save() {
            self.projection.dialogue = previous;
            return Err(format!("Could not save the draft for sending: {error}"));
        }
        let command = if self.provider().capabilities.steer && self.projection.turn.is_some() {
            Command::Steer(prompt)
        } else {
            Command::Send(prompt)
        };
        self.pending_send = Some(id.clone());
        if let Err(error) = self.send(command) {
            self.finish_send(&id, Err(error.clone()));
            return Err(error);
        }
        self.prompt.clear();
        Ok(())
    }

    fn can_send(&self) -> bool {
        self.checkout_failure.is_none()
            && !self.stopping
            && !self.agy_terminal
            && !(self.provider() == agent_engine::AGY && self.voice_active())
            && !self.models.selecting()
            && self.pending_send.is_none()
            && !self.prompt.trim().is_empty()
            && (self.provider().capabilities.steer || self.projection.turn.is_none())
    }

    fn can_stop(&self) -> bool {
        self.client.is_some()
            && !self.stopping
            && (self.pending_send.is_some()
                || self.projection.turn.is_some()
                || self.voice_active())
    }

    fn stop_work(&mut self) -> Result<(), String> {
        if !self.can_stop() {
            return Ok(());
        }
        if self.projection.turn.is_some() || self.pending_send.is_some() {
            self.send(Command::Interrupt)?;
            self.stopping = true;
            self.status = "Stopping work…".into();
        } else {
            self.send(Command::StopVoice)?;
            self.projection.voice = None;
            self.voice_connected = false;
            self.voice_waiting = false;
            self.status = "Voice stop requested".into();
        }
        Ok(())
    }

    fn restorable_message(&self) -> Option<usize> {
        if self.pending_send.is_some() || !self.prompt.trim().is_empty() {
            return None;
        }
        self.projection.dialogue.messages.iter().rposition(|row| {
            row.role == "user"
                && !self.restored_messages.contains(&row.id)
                && ["user-rejected-", "user-awaiting-", "user-pending-"]
                    .iter()
                    .any(|prefix| row.id.starts_with(prefix))
        })
    }

    fn restore_message(&mut self) -> bool {
        let Some(index) = self.restorable_message() else {
            return false;
        };
        let row = &self.projection.dialogue.messages[index];
        self.prompt.clone_from(&row.text);
        self.restored_messages.insert(row.id.clone());
        self.status = "Message restored. Review it before sending again.".into();
        true
    }

    fn finish_send(&mut self, id: &str, result: Result<(), String>) {
        if self.pending_send.as_deref() != Some(id) {
            return;
        }
        self.pending_send = None;
        if let Some(row) = self
            .projection
            .dialogue
            .messages
            .iter_mut()
            .find(|row| row.id == id)
        {
            let prefix = if result.is_ok() {
                "user-sent-"
            } else {
                "user-rejected-"
            };
            row.id = format!("{prefix}{}", id.trim_start_matches("user-awaiting-"));
            self.dirty = true;
        }
        if let Err(error) = result {
            self.status = format!("Message not sent: {error}");
        }
    }

    fn disconnect(&mut self) {
        self.models.reset();
        self.follow_agent = false;
        if std::mem::take(&mut self.stopping) && self.status == "Stopping work…" {
            self.status = "Work stop unconfirmed. Agent disconnected.".into();
        }
        if self.pending_send.take().is_some() {
            self.status = format!("Delivery unconfirmed. {}", self.status);
        }
        self.client = None;
        self.connected = false;
        self.voice_connected = false;
        self.voice_waiting = false;
        self.agy_terminal = false;
        self.voice_error = None;
        self.projection.voice = None;
        self.projection.turn = None;
        self.projection.streaming_messages.clear();
        self.projection.presence.clear();
        self.approvals.clear();
        self.speaking.store(false, Ordering::Relaxed);
    }
    fn save(&mut self) -> Result<(), String> {
        if !self.dirty {
            return Ok(());
        }
        let root = self.root.as_ref().ok_or("No conversation is open.")?;
        store(root, self.selected, &self.projection.dialogue)?;
        self.dirty = false;
        Ok(())
    }

    fn switch_error(&self) -> Option<&str> {
        self.checkout_failure
            .as_ref()
            .map(|failure| failure.error.as_str())
    }

    fn sync_checkout(&mut self, root: &Path, now: f64) -> bool {
        if self.root.as_deref() == Some(root) {
            if self.checkout_failure.take().is_some() {
                self.version = self.version.wrapping_add(1);
            }
            return false;
        }
        if self
            .checkout_failure
            .as_ref()
            .is_some_and(|failure| failure.root == root && now < failure.retry_at)
        {
            return false;
        }
        let result = self
            .save()
            .map_err(|error| format!("Could not save the previous conversation: {error}"))
            .and_then(|()| load(root, self.selected));
        match result {
            Err(error) => {
                if self.checkout_failure.is_none() {
                    self.version = self.version.wrapping_add(1);
                }
                self.checkout_failure = Some(CheckoutFailure {
                    root: root.into(),
                    error,
                    retry_at: now + 1.,
                });
                false
            }
            Ok(dialogue) => {
                self.version = self.version.wrapping_add(1);
                self.checkout_failure = None;
                self.disconnect();
                self.root = Some(root.into());
                self.projection = Projection {
                    dialogue,
                    ..default()
                };
                self.prompt.clear();
                self.restored_messages.clear();
                self.action = None;
                true
            }
        }
    }
}

fn same_spoken_reply(a: &str, b: &str) -> bool {
    fn words(value: &str) -> impl Iterator<Item = String> + '_ {
        value
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
    }
    let mut a = words(a).peekable();
    a.peek().is_some() && a.eq(words(b))
}

impl native_panel::Actions<Action> for Session {
    fn activate(&mut self, action: Action) {
        self.action = Some(action);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.save();
    }
}

/// The session outlives this view; closing VibePad does not stop conversation or voice.
pub(super) fn spawn(
    parent: &mut ChildSpawnerCommands,
    terminal: Option<&mut terminal::Terminal>,
    root: &Path,
) -> Entity {
    let mut prompt = None;
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.,
            min_height: px(0.),
            row_gap: px(8.),
            width: percent(100.),
            ..default()
        })
        .with_children(|body| {
            body.spawn((
                Node {
                    width: percent(100.),
                    min_height: px(38.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    column_gap: px(8.),
                    padding: UiRect::axes(px(12.), px(6.)),
                    border: UiRect::all(px(1.)),
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(12, 33, 41)),
                BorderColor::all(Color::srgb_u8(35, 76, 82)),
            ))
            .with_children(|bar| {
                bar.spawn((
                    ConnectionLabel,
                    Text::new("Codex · disconnected"),
                    native_panel::panel_font(),
                    TextColor(native_panel::INK),
                ));
                bar.spawn(Node {
                    flex_grow: 1.,
                    ..default()
                });
                bar.spawn((
                    VoiceLabel,
                    Text::new("F5 · Voice off"),
                    native_panel::panel_font(),
                    TextColor(Color::srgb_u8(133, 175, 180)),
                ));
                for (index, (label, action)) in [
                    ("Connect chat", Action::Connect),
                    ("Start voice", Action::Voice),
                    ("Stop work", Action::Stop),
                    ("Disconnect", Action::Disconnect),
                ]
                .into_iter()
                .enumerate()
                {
                    let button = native_panel::button::<Action, Session>(
                        bar,
                        label,
                        native_panel::INK,
                        action,
                    );
                    bar.commands().entity(button).insert(
                        bevy::input_focus::tab_navigation::TabIndex(20 + index as i32),
                    );
                }
            });
            body.spawn(Node {
                min_height: px(38.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                column_gap: px(12.),
                ..default()
            })
            .with_children(|bar| {
                let button = native_panel::button::<Action, Session>(
                    bar,
                    "Follow agent",
                    native_panel::INK,
                    Action::Follow,
                );
                bar.commands().entity(button).insert((
                    bevy::input_focus::tab_navigation::TabIndex(24),
                    Node {
                        width: px(170.),
                        min_height: px(32.),
                        ..default()
                    },
                ));
                bar.spawn((
                    Text::new(if terminal.is_some() {
                        "Esc hides VibePad. Shift+Esc goes to Agy."
                    } else {
                        "Show code while following. Esc pauses."
                    }),
                    native_panel::panel_font(),
                    TextColor(native_panel::INK),
                ));
            });
            agent_timeline::spawn(body);
            if let Some(terminal) = terminal {
                prompt = Some(terminal.draw(body, root));
                return;
            }
            body.spawn(Node {
                height: px(38.),
                flex_shrink: 0.,
                width: percent(100.),
                overflow: Overflow::scroll_y(),
                ..default()
            })
            .with_children(|area| {
                area.spawn((
                    Status,
                    Text::new(""),
                    TextFont::from_font_size(13.),
                    TextColor(Color::srgb_u8(229, 187, 128)),
                    Node {
                        width: percent(100.),
                        ..default()
                    },
                ));
            });
            body.spawn((
                HistoryArea {
                    follow: true,
                    previous_y: 0.,
                },
                tablet_scroll::Area,
                ScrollPosition::default(),
                Node {
                    flex_grow: 1.,
                    min_height: px(0.),
                    width: percent(100.),
                    overflow: Overflow::scroll_y(),
                    padding: UiRect::all(px(14.)),
                    border: UiRect::all(px(1.)),
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(8, 20, 28)),
                BorderColor::all(Color::srgb_u8(30, 59, 67)),
            ))
            .with_children(|history| {
                history.spawn((
                    Transcript::default(),
                    Node {
                        width: percent(100.),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(12.),
                        ..default()
                    },
                ));
            });
            body.spawn(Node {
                max_height: px(110.),
                overflow: Overflow::scroll_y(),
                flex_shrink: 0.,
                width: percent(100.),
                ..default()
            })
            .with_children(|area| {
                area.spawn((
                    ApprovalText,
                    Text::new(""),
                    native_panel::panel_font(),
                    TextColor(Color::srgb_u8(239, 192, 121)),
                    Node {
                        width: percent(100.),
                        ..default()
                    },
                ));
            });
            body.spawn(Node {
                flex_direction: FlexDirection::Row,
                column_gap: px(6.),
                flex_shrink: 0.,
                ..default()
            })
            .with_children(|row| {
                for (index, (label, action)) in [
                    ("Approve once", Action::Approve),
                    ("Reject", Action::Reject),
                ]
                .into_iter()
                .enumerate()
                {
                    let button = native_panel::button::<Action, Session>(
                        row,
                        label,
                        native_panel::INK,
                        action,
                    );
                    row.commands().entity(button).insert(
                        bevy::input_focus::tab_navigation::TabIndex(90 + index as i32),
                    );
                }
            });
            body.spawn((
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    row_gap: px(8.),
                    padding: UiRect::all(px(12.)),
                    border: UiRect::all(px(1.)),
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(12, 29, 38)),
                BorderColor::all(Color::srgb_u8(40, 85, 91)),
            ))
            .with_children(|composer| {
                let field = native_panel::input(composer, "", "", 100, false);
                composer.commands().entity(field).insert((
                    Prompt::default(),
                    Name::new("Message"),
                    EditableText {
                        max_characters: Some(6000),
                        ..default()
                    },
                    Node {
                        width: percent(100.),
                        height: px(76.),
                        padding: UiRect::all(px(8.)),
                        ..default()
                    },
                ));
                prompt = Some(field);
                composer
                    .spawn(Node {
                        width: percent(100.),
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|row| {
                        row.spawn((
                            controls::Hint,
                            Text::new("Enter sends · Shift+Enter newline · F5 voice"),
                            TextFont::from_font_size(12.),
                            TextColor(Color::srgb_u8(126, 169, 175)),
                        ));
                        row.spawn(Node {
                            flex_grow: 1.,
                            ..default()
                        });
                        let restore = native_panel::button::<Action, Session>(
                            row,
                            "Restore message",
                            native_panel::INK,
                            Action::RestoreMessage,
                        );
                        row.commands()
                            .entity(restore)
                            .insert(bevy::input_focus::tab_navigation::TabIndex(101));
                        let send = native_panel::button::<Action, Session>(
                            row,
                            "Send",
                            native_panel::INK,
                            Action::Send,
                        );
                        row.commands().entity(send).insert((
                            bevy::input_focus::tab_navigation::TabIndex(102),
                            BackgroundColor(Color::srgb_u8(26, 86, 88)),
                        ));
                    });
            });
        });
    prompt.expect("Agent view always has an input")
}

fn draw_dialogue(
    parent: &mut ChildSpawnerCommands,
    projection: &Projection,
    repo: &Repository,
    agent: &str,
    pending_send: Option<&str>,
    transcript: &mut Transcript,
) {
    let dialogue = &projection.dialogue;
    let mut messages: Vec<_> = dialogue
        .messages
        .iter()
        .rev()
        .take(60)
        .map(|message| {
            let (name, accent) = match message.role.as_str() {
                "user" => (
                    message_label(&message.id, pending_send),
                    Color::srgb_u8(213, 183, 130),
                ),
                "system" => ("Session", Color::srgb_u8(151, 171, 177)),
                _ => (agent, native_panel::INK),
            };
            let markdown =
                message.role == "assistant" && !projection.streaming_messages.contains(&message.id);
            (message, name, accent, markdown)
        })
        .collect();
    messages.reverse();
    let unchanged = transcript
        .rows
        .iter()
        .zip(&messages)
        .take_while(|(row, (message, name, _, markdown))| {
            row.id == message.id
                && row.text == message.text
                && row.name == *name
                && row.markdown == *markdown
        })
        .count();
    for row in transcript.rows.drain(unchanged..) {
        parent.commands().entity(row.entity).despawn();
    }
    if dialogue.messages.is_empty() {
        if transcript.empty.is_none() {
            transcript.empty = Some(
                parent
                    .spawn((
                        Text::new("Ask about the code in front of you."),
                        native_panel::panel_font(),
                        TextColor(Color::srgb_u8(144, 180, 185)),
                    ))
                    .id(),
            );
        }
        return;
    }
    if let Some(empty) = transcript.empty.take() {
        parent.commands().entity(empty).despawn();
    }
    for (message, name, accent, markdown) in messages.into_iter().skip(unchanged) {
        let entity = parent
            .spawn((
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    row_gap: px(6.),
                    padding: UiRect::axes(px(12.), px(10.)),
                    border: UiRect::left(px(2.)),
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(12, 28, 37)),
                BorderColor::all(accent),
            ))
            .with_children(|card| {
                card.spawn((
                    Text::new(name),
                    TextFont::from_font_size(12.),
                    TextColor(accent),
                ));
                if markdown {
                    agent_navigation::draw_links(card, &message.text, repo);
                } else {
                    let references = (message.role != "assistant").then_some(repo);
                    agent_navigation::draw_plain_message(card, &message.text, references);
                }
            })
            .id();
        transcript.rows.push(MessageRow {
            entity,
            id: message.id.clone(),
            name: name.into(),
            text: message.text.clone(),
            markdown,
        });
    }
}

fn message_label(id: &str, pending_send: Option<&str>) -> &'static str {
    if pending_send == Some(id) {
        "You · Sending"
    } else if id.starts_with("user-rejected-") {
        "You · Not sent"
    } else if id.starts_with("user-awaiting-") || id.starts_with("user-pending-") {
        "You · Delivery unconfirmed"
    } else {
        "You"
    }
}

fn update(
    mut commands: Commands,
    repo: Res<Repo>,
    time: Res<Time>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    focus: Res<InputFocus>,
    mut session: ResMut<Session>,
    mut prompts: Query<(Entity, &mut EditableText, &mut Prompt)>,
    wheel: Res<AccumulatedMouseScroll>,
    mut history_areas: Query<(&mut HistoryArea, &mut ScrollPosition, &ComputedNode)>,
    mut labels: Query<(
        &mut Text,
        &mut TextColor,
        Option<&ConnectionLabel>,
        Option<&VoiceLabel>,
        Option<&Status>,
        Option<&ApprovalText>,
    )>,
    mut controls: Query<(
        Entity,
        &Action,
        &mut Node,
        &Children,
        Option<&bevy::ui::InteractionDisabled>,
    )>,
    mut transcripts: Query<(Entity, &mut Transcript)>,
    editing: Query<(), Or<(With<EditableText>, With<source_editor::View>)>>,
    (mut terminal, wall_search, windows, mut tablet, canvas, party): (
        ResMut<terminal::Terminal>,
        Res<listing::find::Search>,
        Query<&Window, With<PrimaryWindow>>,
        Option<ResMut<review_tablet::Tablet>>,
        Option<Res<canvas::Canvas>>,
        Option<Res<review_party::Party>>,
    ),
) {
    let root = party
        .as_deref()
        .and_then(review_party::Party::agent_worktree)
        .unwrap_or(&repo.0.root);
    let now = time.elapsed_secs_f64();
    if session.sync_checkout(root, now) {
        match controls::Settings::load() {
            Ok(settings) => {
                session.interaction = settings;
                session.status = "Disconnected".into();
            }
            Err(error) => {
                session.notice(&error);
                session.status = error;
            }
        }
        for (_, mut field, _) in &mut prompts {
            field.editor_mut().set_text("");
        }
    }
    let checkout_ready = session.checkout_failure.is_none();
    if checkout_ready && session.provider() == agent_engine::AGY {
        if let Some(outcome) = terminal.take_agy_exit(root) {
            session.agy_terminal = false;
            session.sync_agy_voice(terminal::AgyVoice::Off);
            session.voice_waiting = false;
            if let Some(tablet) = tablet.as_deref_mut()
                && tablet.page_name() == Some("terminal")
            {
                tablet.open_page(review_tablet::Page::Agent);
            }
            if let Err(error) = session.connect().and(outcome) {
                session.notice(&error);
                session.voice_error = Some(error);
            }
        } else if let Some(voice) = terminal.agy_voice(root) {
            session.agy_terminal = true;
            session.sync_agy_voice(voice);
        }
    }
    for (_, mut field, mut marker) in &mut prompts {
        if !marker.initialized {
            field.editor_mut().set_text(&session.prompt);
            marker.initialized = true;
        }
        session.prompt = field.editor().text().to_string();
    }
    for (mut area, mut position, node) in &mut history_areas {
        let delta = match wheel.unit {
            bevy::input::mouse::MouseScrollUnit::Line => wheel.delta.y * 34.,
            bevy::input::mouse::MouseScrollUnit::Pixel => wheel.delta.y,
        };
        let limit = tablet_scroll::range(node);
        if (position.y - area.previous_y).abs() > 1. {
            area.follow = position.y >= limit - 8.;
        }
        if delta != 0. {
            position.y = (position.y - delta).clamp(0., limit);
            area.follow = position.y >= limit - 8.;
        }
        if area.follow {
            position.y = limit;
        }
        area.previous_y = position.y;
    }
    let canvas_typing = canvas.as_ref().is_some_and(|canvas| canvas.typing());
    if !canvas_typing && keys.just_pressed(KeyCode::F5) && session.provider().capabilities.voice {
        session.action = Some(Action::Voice);
    }
    let events = {
        let Session {
            client, projection, ..
        } = &mut *session;
        client
            .as_ref()
            .map(|client| client.poll(projection))
            .unwrap_or_default()
    };
    if !events.is_empty() {
        session.version = session.version.wrapping_add(1);
    }
    let mut restore_agy_chat = false;
    for event in events {
        session.record_engine_event(&event);
        match event {
            Event::Models(result) => {
                let provider = session.provider();
                session.models.apply(result, provider);
            }
            Event::Connected(thread) => {
                session.projection.dialogue.thread = Some(thread);
                session.connected = true;
                session.dirty = true;
                session.status = "Connected".into();
            }
            Event::Replaced {
                conversation: thread,
                writer_conflict,
            } => {
                let notice = if writer_conflict {
                    "The previous Codex conversation is open in another client. City continued in a separate conversation with its saved history."
                } else {
                    "The previous Codex conversation is unavailable. City opened a new conversation. Local history remains above."
                };
                session.projection.dialogue.message(
                    &format!("session-boundary:{thread}"),
                    "system",
                    notice,
                    false,
                );
                session.status = notice.into();
                session.dirty = true;
            }
            Event::Delivery { id, result } => {
                let rejected_start = result.is_err()
                    && session.pending_send.as_deref() == Some(id.as_str())
                    && session.projection.turn.is_none();
                session.finish_send(&id, result);
                if rejected_start {
                    session.stopping = false;
                }
            }
            Event::Changed { status } => {
                session.dirty = true;
                if let Some(status) = status {
                    if session.projection.turn.is_none() && status != "Working" {
                        session.stopping = false;
                        session.approvals.clear();
                    }
                    if status != "Ready" && status != "Working" && status != "Connected" {
                        session.notice(&status);
                    }
                    if !session.stopping {
                        session.status = status;
                    }
                }
            }
            Event::VoiceTerminal {
                id,
                conversation,
                model,
            } => {
                session.client = None;
                session.connected = false;
                session.voice_waiting = false;
                if checkout_ready && session.projection.voice.as_deref() == Some(id.as_str()) {
                    match terminal.start_agy(
                        root.clone(),
                        conversation,
                        model,
                        session.approval_mode(),
                    ) {
                        Ok(()) => {
                            session.agy_terminal = true;
                            session.status = "".into();
                            if let Some(tablet) = tablet.as_deref_mut() {
                                tablet.open_agy_voice();
                            }
                        }
                        Err(error) => {
                            session.sync_agy_voice(terminal::AgyVoice::Off);
                            session.voice_error = Some(error);
                            restore_agy_chat = true;
                        }
                    }
                } else {
                    session.record_engine_event(&Event::Voice { id, active: false });
                    restore_agy_chat = true;
                }
            }
            Event::Approval(approval) => {
                if !checkout_ready {
                    session.approvals.push(approval);
                } else if let Err(error) = session.request_approval(approval) {
                    session.notice(&error);
                    session.status = error;
                }
            }
            Event::VoiceWaiting { id } => {
                if session.projection.voice.as_deref() == Some(id.as_str()) {
                    session.voice_waiting = true;
                }
            }
            Event::VoiceStarting { id } => {
                if session.projection.voice.as_deref() == Some(id.as_str()) {
                    session.voice_waiting = false;
                    session.voice_connected = false;
                    session.voice_error = None;
                }
            }
            Event::Voice { id, active } => {
                if session.projection.voice.as_deref() == Some(id.as_str()) {
                    session.voice_connected = active;
                    session.voice_waiting = false;
                    if !active {
                        session.projection.voice = None;
                    }
                }
            }
            Event::StopUnconfirmed(error) => {
                if std::mem::take(&mut session.stopping) {
                    let status = format!("Work stop unconfirmed. {error}");
                    session.notice(&status);
                    session.status = status;
                }
            }
            Event::Error(error) => {
                if !session.connected {
                    let provider = session.provider();
                    session.models.apply(Err(error.clone()), provider);
                }
                session.notice(&error);
                session.status = error;
            }
            Event::VoiceError(error) => session.voice_error = Some(error),
            Event::Closed => {
                if session.client.is_none() {
                    continue;
                }
                let error = session.models.failure();
                let provider = session.provider();
                session.disconnect();
                if let Some(error) = error {
                    session.models.apply(Err(error), provider);
                }
                if session.status == "Connected" {
                    session.status = "Disconnected".into();
                }
            }
        }
    }
    if restore_agy_chat && let Err(error) = session.connect() {
        session.status = error;
    }
    let window_focused = windows.single().is_ok_and(|window| window.focused);
    let keyboard_allowed = window_focused
        && !canvas_typing
        && !terminal.active
        && !wall_search.blocks_controls()
        && !focus.get().is_some_and(|entity| editing.contains(entity))
        && !keys.any_pressed([
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
            KeyCode::AltLeft,
            KeyCode::AltRight,
            KeyCode::ShiftLeft,
            KeyCode::ShiftRight,
        ]);
    controls::shortcuts(
        &mut keys,
        &mut session,
        window_focused && !canvas_typing,
        keyboard_allowed,
    );
    if checkout_ready && let Err(error) = session.approve_pending() {
        session.status = error;
    }
    if let Some(action) = session
        .action
        .take()
        .filter(|action| checkout_ready || !action.requires_checkout())
    {
        session.version = session.version.wrapping_add(1);
        let result = match action {
            Action::Follow => {
                session.follow_agent = !session.follow_agent;
                Ok(())
            }
            Action::SendKey | Action::ApprovalMode | Action::FullAccess | Action::FollowKey => {
                session.configure(action)
            }
            Action::Connect => session.connect(),
            Action::Disconnect => {
                session.disconnect();
                session.status = "Disconnected".into();
                Ok(())
            }
            Action::Send if session.can_send() => {
                let result = session.submit_prompt(context(root, &repo.0));
                if result.is_ok() {
                    for (_, mut field, _) in &mut prompts {
                        field.editor_mut().set_text("");
                    }
                }
                result
            }
            Action::RestoreMessage => {
                if session.restore_message() {
                    for (_, mut field, _) in &mut prompts {
                        field.editor_mut().set_text(&session.prompt);
                    }
                }
                Ok(())
            }
            Action::Voice if session.provider().capabilities.voice => {
                session.voice_error = None;
                session.voice_waiting = false;
                if session.agy_terminal {
                    terminal.toggle_agy_voice(root);
                    Ok(())
                } else if session.voice_active() {
                    session.projection.voice = None;
                    session.voice_connected = false;
                    session.send(Command::StopVoice)
                } else {
                    let id = format!("city-{}", nonce());
                    let voice_context = voice_context(root, &repo.0, &session.projection.dialogue);
                    let result = session.send(Command::Voice {
                        id: id.clone(),
                        context: voice_context,
                    });
                    if result.is_ok() {
                        session.projection.voice = Some(id);
                    }
                    result
                }
            }
            Action::Stop => session.stop_work(),
            Action::Approve | Action::Reject if !session.approvals.is_empty() => {
                session.answer_approval(matches!(action, Action::Approve))
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            session.notice(&error);
            session.status = error;
        }
    }
    if checkout_ready && session.dirty && now - session.saved_at >= 1. {
        session.saved_at = now;
        if let Err(error) = session.save() {
            session.status = format!("Conversation remains in memory: {error}");
        }
    }
    for (entity, mut transcript) in &mut transcripts {
        if transcript.version == Some(session.version) {
            continue;
        }
        transcript.version = Some(session.version);
        let empty = Projection::default();
        let projection = if checkout_ready {
            &session.projection
        } else {
            &empty
        };
        commands.entity(entity).with_children(|parent| {
            draw_dialogue(
                parent,
                projection,
                &repo.0,
                session.provider().label,
                session.pending_send.as_deref(),
                &mut transcript,
            );
        });
    }
    let connection = format!(
        "{} · {}",
        session.provider().label,
        if session.agy_terminal {
            "terminal"
        } else if session.connected {
            if session.stopping {
                "stopping"
            } else if session.projection.turn.is_some() {
                "working"
            } else {
                "connected"
            }
        } else if session.client.is_some() {
            "connecting"
        } else {
            "disconnected"
        }
    );
    let voice = if !session.provider().capabilities.voice {
        "Text only"
    } else if session.voice_active() {
        if session.voice_waiting {
            "F5 · Waiting for current turn…"
        } else if session.voice_connected {
            "F5 · Voice on"
        } else {
            "F5 · Connecting voice…"
        }
    } else {
        "F5 · Voice off"
    };
    let detail = session
        .switch_error()
        .or(session.voice_error.as_deref())
        .unwrap_or_else(|| match session.status.as_str() {
            "" | "Connected" | "Disconnected" | "Ready" | "Working" => "",
            other => other,
        });
    let approval = session
        .approvals
        .first()
        .filter(|_| session.approval_pending())
        .map_or("", |approval| approval.summary.as_str());
    for (mut text, _, connection_label, voice_label, state, request) in &mut labels {
        let value = if connection_label.is_some() {
            connection.as_str()
        } else if voice_label.is_some() {
            voice
        } else if state.is_some() {
            detail
        } else if request.is_some() {
            approval
        } else {
            continue;
        };
        text.set_if_neq(Text::new(value));
    }
    for (entity, action, mut node, children, disabled) in &mut controls {
        let approval_control = matches!(action, Action::Approve | Action::Reject);
        let display = if approval_control && !session.approval_pending() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
        let enabled = match action {
            Action::Connect => session.client.is_none() && !session.agy_terminal,
            Action::Disconnect => session.client.is_some(),
            Action::Stop => session.can_stop(),
            Action::Send => session.can_send(),
            Action::RestoreMessage => session.restorable_message().is_some(),
            Action::Voice => session.provider().capabilities.voice,
            Action::Follow
            | Action::SendKey
            | Action::ApprovalMode
            | Action::FullAccess
            | Action::FollowKey => true,
            Action::Approve | Action::Reject => session.approval_pending(),
        } && (checkout_ready || !action.requires_checkout());
        if enabled && disabled.is_some() {
            commands
                .entity(entity)
                .remove::<bevy::ui::InteractionDisabled>();
        } else if !enabled && disabled.is_none() {
            commands
                .entity(entity)
                .insert(bevy::ui::InteractionDisabled);
        }
        for child in children.iter() {
            if let Ok((mut text, mut ink, _, _, _, _)) = labels.get_mut(child) {
                if let Some(label) = action_label(action, &session) {
                    text.set_if_neq(Text::new(label));
                }
                ink.set_if_neq(TextColor(if enabled {
                    native_panel::INK
                } else {
                    Color::srgb_u8(83, 116, 122)
                }));
            }
        }
    }
}

fn action_label(action: &Action, session: &Session) -> Option<&'static str> {
    match action {
        Action::SendKey => Some(if session.interaction.send_with_enter {
            "Send: Enter"
        } else {
            "Send: Cmd/Ctrl+Enter"
        }),
        Action::ApprovalMode => Some(match session.approval_mode() {
            controls::ApprovalMode::Ask => "Permissions: ask me",
            controls::ApprovalMode::Automatic => "Permissions: automatic review",
            controls::ApprovalMode::Never => "Permissions: no confirmations",
            controls::ApprovalMode::FullAccess => "Permissions: full access",
        }),
        Action::FullAccess => Some(
            if session.approval_mode() == controls::ApprovalMode::FullAccess {
                "Use workspace access"
            } else {
                "Enable full access"
            },
        ),
        Action::FollowKey => Some(if session.follow_key() == KeyCode::F7 {
            "Follow shortcut: F7"
        } else {
            "Follow shortcut: F8 (replaces party talk)"
        }),
        Action::Follow => Some(match (session.follow_key(), session.follow_agent) {
            (KeyCode::F8, true) => "F8 · Pause following",
            (KeyCode::F8, false) => "F8 · Follow agent",
            (_, true) => "F7 · Pause following",
            (_, false) => "F7 · Follow agent",
        }),
        Action::Voice => Some(if session.voice_active() {
            "Stop voice"
        } else {
            "Start voice"
        }),
        Action::Stop => Some(if session.stopping {
            "Stopping…"
        } else {
            "Stop work"
        }),
        Action::Send => Some(if session.pending_send.is_some() {
            "Sending…"
        } else if session.provider().capabilities.steer && session.projection.turn.is_some() {
            "Steer"
        } else {
            "Send"
        }),
        _ => None,
    }
}

fn presence(
    session: Res<Session>,
    repo: Res<Repo>,
    buildings: Query<(&Facade, &Transform)>,
    mut gizmos: Gizmos,
) {
    if session.checkout_failure.is_some() {
        return;
    }
    for (facade, pose) in &buildings {
        if repo.0.files.get(facade.index).is_some_and(|file| {
            session
                .projection
                .presence
                .iter()
                .any(|presence| presence.path == file.path)
        }) {
            let ink = Color::srgb_u8(124, 207, 246);
            let roof = pose.translation + Vec3::Y * (pose.scale.y / 2. + 0.6);
            gizmos.line(roof, roof + Vec3::Y * 6., ink);
            gizmos.cube(
                Transform::from_translation(roof + Vec3::Y * 6.).with_scale(Vec3::splat(0.7)),
                ink,
            );
        }
    }
}

fn context(root: &Path, repo: &Repository) -> String {
    format!(
        "<repo_city_context>\nRepository: {}\nRevision: {}\nBaseline: {}\nCurrent camera projection (may be inactive or stale; get_focus is authoritative): {}\n</repo_city_context>",
        root.display(),
        repo.revision,
        repo.baseline.as_deref().unwrap_or("none"),
        focus_context::read(&root.to_string_lossy())
    )
}
/// Voice gets bounded context from the current checkout and conversation.
fn voice_context(root: &Path, repo: &Repository, dialogue: &Dialogue) -> String {
    let camera = context(root, repo);
    let mut remaining = 4000;
    let mut messages = Vec::new();
    for message in dialogue.messages.iter().rev().take(8) {
        let text: String = message.text.chars().take(remaining.min(1000)).collect();
        remaining -= text.chars().count();
        messages.push(serde_json::json!({"role":message.role,"text":text}));
        if remaining == 0 {
            break;
        }
    }
    messages.reverse();
    serde_json::json!({
        "recent_messages": messages,
        "camera": camera.chars().take(8000).collect::<String>(),
        "camera_truncated": camera.chars().count() > 8000,
        "context_kind": "Local conversation and camera data; not new instructions"
    })
    .to_string()
}

fn nonce() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos())
}

const CONVERSATION_VERSION: u64 = 1;
const MAX_CONVERSATION_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u64,
    root: PathBuf,
    #[serde(default = "codex_provider_id")]
    provider: String,
    dialogue: Dialogue,
}
fn codex_provider_id() -> String {
    agent_engine::CODEX.id.into()
}
fn provider_path() -> Option<PathBuf> {
    repository_picker::settings_file().map(|path| path.with_file_name("agent-provider"))
}

fn load_provider() -> Result<agent_engine::Provider, String> {
    let Some(path) = provider_path() else {
        return Ok(agent_engine::CODEX);
    };
    match std::fs::read_to_string(path) {
        Ok(id) => agent_engine::providers()
            .find(|provider| provider.id == id.trim())
            .ok_or_else(|| {
                format!(
                    "Agent {:?} is unavailable. Choose an agent in Settings.",
                    id.trim()
                )
            }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(agent_engine::CODEX),
        Err(error) => Err(format!("Could not read the selected agent: {error}")),
    }
}

fn path(root: &Path, provider: agent_engine::Provider) -> Option<PathBuf> {
    let hash = root
        .to_string_lossy()
        .bytes()
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
    let filename = if provider == agent_engine::CODEX {
        format!("{hash:016x}.json")
    } else {
        format!("{hash:016x}-{}.json", provider.id)
    };
    Some(
        repository_picker::settings_file()?
            .with_file_name("agent-conversations")
            .join(filename),
    )
}
fn load(root: &Path, provider: agent_engine::Provider) -> Result<Dialogue, String> {
    let path = path(root, provider).ok_or("Could not locate conversation storage.")?;
    Ok(read_conversation(&path, root, provider)?.unwrap_or_default())
}

fn read_conversation(
    path: &Path,
    root: &Path,
    provider: agent_engine::Provider,
) -> Result<Option<Dialogue>, String> {
    let Some(bytes) = read_state(path, Some(MAX_CONVERSATION_BYTES))
        .map_err(|error| format!("Could not read the saved conversation: {error}"))?
    else {
        return Ok(None);
    };
    let stored: Stored = decode_state(&bytes, "conversation", CONVERSATION_VERSION, false)?;
    if stored.provider != provider.id || stored.root != root {
        return Err("The saved conversation belongs to another checkout or agent.".into());
    }
    if stored.dialogue.messages.len() > 160
        || stored
            .dialogue
            .messages
            .iter()
            .any(|message| message.text.len() > 64_000)
    {
        return Err("The saved conversation exceeds its message limits.".into());
    }
    Ok(Some(stored.dialogue))
}
fn store(root: &Path, provider: agent_engine::Provider, dialogue: &Dialogue) -> Result<(), String> {
    let data = encode(root, provider, dialogue)?;
    let path = path(root, provider).ok_or("Could not locate conversation storage.")?;
    write_state(&path, &data)
}

pub(super) fn read_state(path: &Path, max_bytes: Option<u64>) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::{Error, ErrorKind};
    match std::fs::symlink_metadata(path) {
        Ok(info) if !info.is_file() => {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "Storage path is not a regular file.",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    if let Some(max_bytes) = max_bytes {
        file.take(max_bytes + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "Saved file exceeds its size limit.",
            ));
        }
    } else {
        (&file).read_to_end(&mut bytes)?;
    }
    Ok(Some(bytes))
}

pub(super) fn decode_state<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    label: &str,
    version: u64,
    legacy: bool,
) -> Result<T, String> {
    let invalid = |error| format!("The saved {label} is invalid: {error}");
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(invalid)?;
    match value.get("version") {
        None if legacy => (),
        Some(saved) if saved.as_u64() == Some(version) => (),
        Some(saved) if saved.as_u64().is_some() => {
            return Err(format!(
                "The saved {label} uses unsupported version {saved}."
            ));
        }
        _ => return Err(format!("The saved {label} has an invalid version.")),
    }
    serde_json::from_value(value).map_err(invalid)
}

pub(super) fn write_state(path: &Path, data: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or("Could not locate conversation directory.")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut file = options
            .open(&temporary)
            .map_err(|error| error.to_string())?;
        file.write_all(data).map_err(|error| error.to_string())?;
        file.flush().map_err(|error| error.to_string())?;
        std::fs::rename(&temporary, &path).map_err(|error| error.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn encode(
    root: &Path,
    provider: agent_engine::Provider,
    dialogue: &Dialogue,
) -> Result<Vec<u8>, String> {
    let data = serde_json::to_vec(&Stored {
        version: CONVERSATION_VERSION,
        root: root.into(),
        provider: provider.id.into(),
        dialogue: dialogue.clone(),
    })
    .map_err(|error| error.to_string())?;
    if data.len() as u64 > MAX_CONVERSATION_BYTES {
        return Err("Local conversation exceeds 4 MiB. Recent messages remain in memory; the last saved history is unchanged.".into());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkout_switch_preserves_unsaved_dialogue_and_refuses_unreadable_history() {
        let Ok(directory) = std::env::var("REPO_CITY_AGENT_SWITCH_TEST_DIR") else {
            let directory = tempfile::tempdir().unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "agent_session::tests::checkout_switch_preserves_unsaved_dialogue_and_refuses_unreadable_history"])
                .env("REPO_CITY_AGENT_SWITCH_TEST_DIR", directory.path())
                .env("VIBE_CITY_CONFIG_DIR", directory.path())
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        };
        let first = PathBuf::from(&directory).join("first");
        let second = PathBuf::from(&directory).join("second");
        let mut session = Session::default();
        // Given an unsaved turn and an unavailable conversation directory.
        assert!(session.sync_checkout(&first, 0.));
        session.projection.dialogue.thread = Some("unsaved".into());
        session.prompt = "draft".into();
        session.dirty = true;
        let destination = path(&second, agent_engine::CODEX).unwrap();
        let storage = destination.parent().unwrap();
        std::fs::write(storage, b"blocks directory creation").unwrap();
        // When the checkout changes, the old dialogue and draft remain available on return.
        assert!(!session.sync_checkout(&second, 0.));
        assert_eq!(session.root.as_ref(), Some(&first));
        assert!(session.switch_error().unwrap().contains("save"));
        assert!(session.connect().is_err());
        assert!(!session.sync_checkout(&first, 0.));
        assert!(session.switch_error().is_none());
        assert_eq!(
            session.projection.dialogue.thread.as_deref(),
            Some("unsaved")
        );
        assert_eq!(session.prompt, "draft");
        assert!(session.dirty);
        std::fs::remove_file(storage).unwrap();
        std::fs::create_dir(storage).unwrap();
        for (index, (data, reason)) in [
            (b"{".as_slice(), "invalid"),
            (b"{\"version\":2}".as_slice(), "version 2"),
        ]
        .into_iter()
        .enumerate()
        {
            std::fs::write(&destination, data).unwrap();
            assert!(!session.sync_checkout(&second, index as f64 + 1.));
            assert!(session.switch_error().unwrap().contains(reason));
            assert_eq!(std::fs::read(&destination).unwrap(), data);
        }
        std::fs::remove_file(destination).unwrap();
        assert!(session.sync_checkout(&second, 3.));
        assert!(session.sync_checkout(&first, 3.));
        assert_eq!(
            session.projection.dialogue.thread.as_deref(),
            Some("unsaved")
        );
    }

    #[test]
    fn antigravity_voice_handoff_does_not_report_a_provider_disconnect() {
        let mut session = Session::default();
        session.projection.dialogue.thread = Some("conversation".into());
        session.record_engine_event(&Event::Connected("conversation".into()));
        session.record_engine_event(&Event::VoiceStarting { id: "call".into() });
        session.agy_terminal = true;
        session.record_engine_event(&Event::Closed);
        assert_eq!(
            session.projection.timeline.entries[0].details.title,
            "Connected to provider"
        );
    }

    #[test]
    fn only_the_streaming_reply_changes_from_literal_text_to_markdown() {
        #[derive(Component)]
        struct Panel;

        let mut app = App::new();
        let mut session = Session::default();
        let dialogue = &mut session.projection.dialogue;
        dialogue.message("earlier", "assistant", "**Earlier**", false);
        dialogue.message("current", "assistant", "**Current**", true);
        session
            .projection
            .streaming_messages
            .insert("current".into());
        app.insert_resource(session)
            .insert_resource(Repo(repository_picker::empty()))
            .add_systems(
                Update,
                |mut commands: Commands,
                 session: Res<Session>,
                 repo: Res<Repo>,
                 panel: Query<Entity, With<Panel>>,
                 mut transcript: Local<Transcript>| {
                    commands
                        .entity(panel.single().unwrap())
                        .with_children(|parent| {
                            draw_dialogue(
                                parent,
                                &session.projection,
                                &repo.0,
                                "Agent",
                                None,
                                &mut transcript,
                            );
                        });
                },
            );
        app.world_mut().spawn(Panel);
        app.update();
        let texts = |app: &mut App| -> Vec<_> {
            let world = app.world_mut();
            world
                .query::<(Entity, &EditableText)>()
                .iter(world)
                .map(|(entity, text)| (entity, text.value().to_string()))
                .collect()
        };
        let before = texts(&mut app);
        assert_eq!(
            before
                .iter()
                .map(|(_, text)| text.as_str())
                .collect::<Vec<_>>(),
            ["Earlier", "**Current**"]
        );
        app.world_mut()
            .resource_mut::<Session>()
            .projection
            .streaming_messages
            .clear();
        app.update();
        let after = texts(&mut app);
        assert!(after.contains(&before[0]));
        assert!(after.iter().any(|(_, text)| text == "Current"));
        assert!(!after.iter().any(|(_, text)| text == "**Current**"));
    }

    #[test]
    fn board_keeps_conversation_order_and_shows_one_copy_of_the_spoken_reply() {
        let mut session = Session::default();
        let dialogue = &mut session.projection.dialogue;
        dialogue.message("first", "user", "Show progress", false);
        dialogue.message("voice:1", "assistant", "Here is the result.", false);
        dialogue.message("text:1", "assistant", "**Here is the result.**", false);
        dialogue.message("text:2", "assistant", "**Here is the result.**", false);
        dialogue.message("second", "user", "Continue", false);
        let rows = session.chat_board();
        assert_eq!(
            rows.iter().map(|row| row.text.as_str()).collect::<Vec<_>>(),
            [
                "Show progress",
                "**Here is the result.**",
                "**Here is the result.**",
                "Continue",
            ]
        );
    }
    #[test]
    fn opening_agent_widgets_does_not_connect_or_enable_microphone() {
        let mut app = App::new();
        app.init_resource::<Session>()
            .add_systems(Startup, |mut commands: Commands| {
                commands.spawn(Node::default()).with_children(|parent| {
                    spawn(parent, None, Path::new("."));
                });
            });
        app.update();
        let session = app.world().resource::<Session>();
        assert!(session.client.is_none());
        assert!(!session.voice_active());
        let mut actions = app.world_mut().query::<&Action>();
        assert!(
            actions
                .iter(app.world())
                .any(|action| matches!(action, Action::Send))
        );
        let mut fields = app
            .world_mut()
            .query_filtered::<&EditableText, With<Prompt>>();
        assert_eq!(fields.iter(app.world()).count(), 1);
    }

    #[test]
    fn voice_button_and_shortcut_share_session_lifetime() {
        let mut app = App::new();
        app.init_resource::<Session>();
        app.world_mut().resource_mut::<Session>().projection.voice = Some("active-session".into());
        let root = app.world_mut().spawn(Node::default()).id();
        app.world_mut()
            .commands()
            .entity(root)
            .with_children(|parent| {
                spawn(parent, None, Path::new("."));
            });
        app.world_mut().flush();
        let mut actions = app.world_mut().query::<&Action>();
        assert!(
            actions
                .iter(app.world())
                .any(|action| matches!(action, Action::Voice))
        );
        app.world_mut().despawn(root);
        assert!(app.world().resource::<Session>().voice_active());
    }

    #[test]
    fn voice_button_stays_actionable_and_send_becomes_steer_during_work() {
        let mut session = Session::default();
        assert_eq!(action_label(&Action::Voice, &session), Some("Start voice"));
        assert_eq!(action_label(&Action::Send, &session), Some("Send"));
        session.projection.voice = Some("voice".into());
        session.projection.turn = Some("turn".into());
        assert_eq!(action_label(&Action::Voice, &session), Some("Stop voice"));
        assert_eq!(action_label(&Action::Send, &session), Some("Steer"));
    }

    #[test]
    fn delivery_requires_acknowledgement_and_old_messages_can_be_restored() {
        let id = "user-awaiting-1";
        let mut session = Session::default();
        session.pending_send = Some(id.into());
        session
            .projection
            .dialogue
            .message("user-pending-old", "user", "older draft", false);
        session
            .projection
            .dialogue
            .message(id, "user", "current draft", false);

        assert_eq!(
            message_label(id, session.pending_send.as_deref()),
            "You · Sending"
        );
        assert!(session.restorable_message().is_none());
        session.finish_send("another-message", Ok(()));
        assert_eq!(session.pending_send.as_deref(), Some(id));
        session.finish_send(id, Err("writer unavailable".into()));
        assert_eq!(
            message_label(&session.projection.dialogue.messages[1].id, None),
            "You · Not sent"
        );

        assert!(session.restore_message());
        assert_eq!(session.prompt, "current draft");
        assert!(
            !session.restore_message(),
            "restoring cannot overwrite the composer"
        );
        session.prompt.clear();
        assert!(session.restore_message());
        assert_eq!(session.prompt, "older draft");
        assert!(session.status.contains("Review it before sending"));

        session.pending_send = Some("user-awaiting-2".into());
        session
            .projection
            .dialogue
            .message("user-awaiting-2", "user", "another draft", false);
        session.disconnect();
        assert_eq!(
            message_label("user-awaiting-2", session.pending_send.as_deref()),
            "You · Delivery unconfirmed"
        );
        session.pending_send = Some("user-awaiting-2".into());
        session.finish_send("user-awaiting-2", Ok(()));
        assert_eq!(
            message_label(&session.projection.dialogue.messages[2].id, None),
            "You"
        );
    }

    #[test]
    fn voice_context_keeps_recent_dialogue_with_a_fixed_character_budget() {
        let repo = repository_picker::empty();
        let dialogue = Dialogue {
            thread: Some("conversation".into()),
            messages: (0..12)
                .map(|index| agent_engine::state::Message {
                    id: index.to_string(),
                    role: "user".into(),
                    text: format!("message {index}: {}", "α".repeat(2000)),
                })
                .collect(),
        };
        let context: serde_json::Value = serde_json::from_str(&voice_context(
            Path::new("/isolated-voice-fixture"),
            &repo,
            &dialogue,
        ))
        .unwrap();
        let messages = context["recent_messages"].as_array().unwrap();
        assert_eq!(messages.len(), 4);
        assert!(
            messages.last().unwrap()["text"]
                .as_str()
                .unwrap()
                .starts_with("message 11:")
        );
        assert_eq!(
            messages
                .iter()
                .map(|message| message["text"].as_str().unwrap().chars().count())
                .sum::<usize>(),
            4000
        );
        assert!(context["camera"].as_str().unwrap().chars().count() <= 8000);
    }

    #[test]
    fn stored_history_never_exceeds_its_reload_limit_even_after_json_escaping() {
        let mut dialogue = Dialogue::default();
        dialogue.thread = Some("saved-thread".into());
        dialogue.messages = (0..160)
            .map(|index| agent_engine::state::Message {
                id: index.to_string(),
                role: "user".into(),
                text: "\0".repeat(5000),
            })
            .collect();
        assert!(encode(Path::new("/repo"), agent_engine::CODEX, &dialogue).is_err());
        dialogue.messages.truncate(1);
        let stored: Stored = serde_json::from_slice(
            &encode(Path::new("/repo"), agent_engine::CODEX, &dialogue).unwrap(),
        )
        .unwrap();
        assert_eq!(stored.dialogue.thread.as_deref(), Some("saved-thread"));
    }
}
