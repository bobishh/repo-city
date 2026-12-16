//! Runs feature roles through the selected provider and records their measured activity.
use crate::agent_engine::{
    self, Approval, ApprovalMode, Command, Engine, Event, Projection, Prompt, Provider, RoleAccess,
    Start,
    activity::{Details, Kind, Phase},
};
use serde::Deserialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command as ProcessCommand,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RoleTarget {
    pub provider: Provider,
    pub model: Option<String>,
    pub effort: Option<String>,
}

pub(super) struct Request {
    pub root: PathBuf,
    pub lead: RoleTarget,
    pub worker: Option<RoleTarget>,
    pub approval: ApprovalMode,
    pub prompt: String,
    pub tasks: Vec<Task>,
}

pub(super) struct Task {
    pub id: String,
    pub prompt: String,
    pub prerequisites: Vec<String>,
}

pub(super) struct Report {
    pub task: String,
    pub state: ReportState,
    pub evidence: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum ReportState {
    Running,
    Blocked,
    Done,
}

pub(super) enum Signal {
    Approval(Approval),
    ApprovalsClosed(usize),
    Report(Report),
    Edited {
        task: usize,
        files: Vec<(String, String)>,
    },
    Finished {
        answer: Result<String, String>,
        history: String,
    },
}

enum Control {
    Approve(String, bool),
    Interrupt,
}

pub(super) struct Run {
    control: mpsc::SyncSender<Control>,
    output: Mutex<mpsc::Receiver<Signal>>,
    stop: Arc<AtomicBool>,
    projection: Arc<Mutex<Projection>>,
}

impl Run {
    pub fn start(request: Request) -> Self {
        let (control, controls) = mpsc::sync_channel(12);
        let (signals, output) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let projection = Arc::new(Mutex::new(Projection::default()));
        let stopped = stop.clone();
        let state = projection.clone();
        thread::spawn(move || {
            let lead_label = request.lead.provider.label;
            let worker_label = request.worker.as_ref().map(|target| target.provider.label);
            let history = match worker_label {
                Some(worker) if worker != lead_label => {
                    format!("Activity reported by {lead_label} and {worker} in this session.")
                }
                _ => format!("Activity reported by {lead_label} in this session."),
            };
            let answer = execute(
                request,
                &controls,
                &signals,
                &stopped,
                &state,
                &agent_engine::connect,
            );
            let _ = signals.send(Signal::Finished { answer, history });
        });
        Self {
            control,
            output: Mutex::new(output),
            stop,
            projection,
        }
    }

    pub fn signals(&self) -> Vec<Signal> {
        self.output.lock().map_or_else(
            |_| Vec::new(),
            |output| output.try_iter().take(64).collect(),
        )
    }

    pub fn inspect<R>(&self, inspect: impl FnOnce(&Projection) -> R) -> Option<R> {
        self.projection.lock().ok().map(|state| inspect(&state))
    }

    pub fn approve(&self, token: &str, accept: bool) -> Result<(), String> {
        self.send(Control::Approve(token.into(), accept))
    }

    pub fn interrupt(&self) -> Result<(), String> {
        self.send(Control::Interrupt)
    }

    fn send(&self, control: Control) -> Result<(), String> {
        self.control
            .try_send(control)
            .map_err(|error| format!("Agent control unavailable: {error}"))
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

type Connect<'a> = &'a dyn Fn(Provider, Start) -> Result<Box<dyn Engine>, String>;

struct Role {
    name: String,
    engine: Box<dyn Engine>,
    state: Projection,
    result: Option<Result<String, String>>,
    session: Option<String>,
    request: u32,
    logged_request: u32,
    timeline_version: u64,
    started: Instant,
    site: Option<String>,
}

impl Role {
    fn start(
        target: &RoleTarget,
        approval: ApprovalMode,
        root: &Path,
        access: RoleAccess,
        name: String,
        prompt: String,
        connect: Connect<'_>,
    ) -> Result<Self, String> {
        let engine = connect(
            target.provider,
            Start {
                model: target.model.clone(),
                effort: target.effort.clone(),
                root: root.into(),
                conversation: None,
                approval_mode: approval,
                speaking: Arc::default(),
                diagnostics: None,
                role: access,
            },
        )?;
        let mut role = Self {
            name,
            engine,
            state: Projection {
                edits: matches!(access, RoleAccess::Work).then(Default::default),
                ..Projection::default()
            },
            result: None,
            session: None,
            request: 0,
            logged_request: 0,
            timeline_version: 0,
            started: Instant::now(),
            site: None,
        };
        role.send(prompt)?;
        Ok(role)
    }

    fn send(&mut self, text: String) -> Result<(), String> {
        self.request += 1;
        self.started = Instant::now();
        self.state.turn_result = None;
        self.state.dialogue.messages.clear();
        self.result = None;
        self.engine.send(Command::Send(Prompt {
            id: format!("feature-{}", self.request),
            text,
            context: String::new(),
        }))
    }

    fn poll(&mut self, slot: usize, signals: &mpsc::Sender<Signal>, view: &mut Projection) {
        for event in self.engine.poll(&mut self.state) {
            match event {
                Event::Connected(id) if self.session.is_none() => self.session = Some(id),
                Event::Connected(id) if self.session.as_ref() != Some(&id) => {
                    self.result = Some(Err(format!(
                        "{} changed sessions during the run.",
                        self.name
                    )));
                }
                Event::Replaced { .. } => {
                    self.result = Some(Err(format!(
                        "{} changed sessions during the run.",
                        self.name
                    )));
                }
                Event::Approval(mut approval) => {
                    approval.token = format!("{slot}/{}", approval.token);
                    approval.summary = format!("{} · {}", self.name, approval.summary);
                    let _ = signals.send(Signal::Approval(approval));
                }
                Event::Delivery {
                    result: Err(error), ..
                }
                | Event::Error(error) => {
                    if self.result.is_none() {
                        self.result = Some(Err(error));
                    }
                }
                Event::Closed if self.result.is_none() && self.state.turn_result.is_none() => {
                    self.result = Some(Err(format!("{} disconnected.", self.name)));
                }
                _ => {}
            }
        }
        if self.result.is_none()
            && let Some(result) = self.state.turn_result.take()
        {
            self.result = Some(result.and_then(|()| {
                if self.session.is_none() || self.state.dialogue.thread != self.session {
                    return Err(format!(
                        "{} did not complete in its assigned session.",
                        self.name
                    ));
                }
                Ok(self
                    .state
                    .dialogue
                    .messages
                    .iter()
                    .rev()
                    .find(|msg| msg.role == "assistant")
                    .map(|msg| msg.text.clone())
                    .unwrap_or_default())
            }));
        }
        if self.result.is_none()
            && self.state.turn.is_none()
            && self.started.elapsed() > Duration::from_secs(90)
        {
            self.result = Some(Err(format!("{} did not start a turn.", self.name)));
        }
        let Some(id) = self.state.dialogue.thread.as_deref() else {
            return;
        };
        let key = format!("{slot}/{id}");
        if !view.assignments.contains_key(&key) {
            view.timeline.record(
                &key,
                "session",
                Details::new(
                    Kind::Session,
                    format!("{} · {id}", self.engine.provider().label),
                ),
                Phase::Completed,
            );
        }
        view.assignments.insert(key.clone(), self.name.clone());
        let status = match &self.result {
            Some(Ok(_)) => {
                view.completed_agents.insert(key.clone());
                "completed"
            }
            Some(Err(_)) => "errored",
            None if self.state.turn.is_some() => "running",
            None => "pendingInit",
        };
        view.agents.insert(key.clone(), status.into());
        if self.timeline_version != self.state.timeline.version {
            for entry in self
                .state
                .timeline
                .entries
                .iter()
                .filter(|entry| entry.revision > self.timeline_version)
            {
                view.timeline.record(
                    &format!("{slot}/{}", entry.thread),
                    &entry.item,
                    entry.details.clone(),
                    entry.phase,
                );
            }
            self.timeline_version = self.state.timeline.version;
        }
        if self.logged_request != self.request
            && let Some(result) = &self.result
        {
            let _ = signals.send(Signal::ApprovalsClosed(slot));
            let (title, phase) = if result.is_ok() {
                ("Agent reply", Phase::Completed)
            } else {
                ("Agent error", Phase::Failed)
            };
            let mut details = Details::new(Kind::Session, title);
            details
                .body
                .clone_from(result.as_ref().unwrap_or_else(|error| error));
            view.timeline.record(
                &key,
                &format!("role-response-{}", self.request),
                details,
                phase,
            );
            self.logged_request = self.request;
        }
        for (child, status) in &self.state.agents {
            let child_key = format!("{slot}/{child}");
            view.agents.insert(child_key.clone(), status.clone());
            let assignment = self
                .state
                .assignments
                .get(child)
                .map_or("Subagent", String::as_str);
            view.assignments
                .insert(child_key, format!("{} / {assignment}", self.name));
        }
        let observed = self
            .state
            .presence
            .iter()
            .rev()
            .find(|presence| presence.agent == id)
            .map(|presence| &presence.path)
            .or_else(|| self.state.activity.as_ref().map(|activity| &activity.path));
        if let Some(path) = observed {
            self.site = Some(path.clone());
        }
        view.presence.retain(|presence| presence.agent != key);
        if (self.result.is_none() || self.name == "Foreman")
            && let Some(path) = &self.site
        {
            view.presence.push(agent_engine::state::Presence {
                agent: key,
                item: self.request.to_string(),
                path: path.clone(),
            });
        }
    }
}

fn execute(
    request: Request,
    controls: &mpsc::Receiver<Control>,
    signals: &mpsc::Sender<Signal>,
    stop: &AtomicBool,
    projection: &Mutex<Projection>,
    connect: Connect<'_>,
) -> Result<String, String> {
    let planning = request.tasks.is_empty();
    let snapshot = if request.lead.provider == agent_engine::CODEX {
        None
    } else {
        let snapshot = tempfile::Builder::new()
            .prefix("repo-city-review-")
            .tempdir()
            .map_err(|error| error.to_string())?;
        copy_checkout(&request.root, snapshot.path())?;
        Some(snapshot)
    };
    let review_root = snapshot
        .as_ref()
        .map_or(request.root.as_path(), |directory| directory.path());
    let review_name = if planning { "Architect" } else { "Foreman" };
    let mut roles = vec![Some(Role::start(
        &request.lead,
        request.approval,
        review_root,
        RoleAccess::Review,
        review_name.into(),
        request.prompt.clone(),
        connect,
    )?)];
    roles.resize_with(request.tasks.len() + 1, || None);
    let mut results = vec![None; request.tasks.len()];
    let mut stopping = None;
    let mut initial_review_done = false;
    let mut final_review = false;
    let mut checked_workers = 0;
    while !stop.load(Ordering::Acquire) {
        for control in controls.try_iter() {
            match control {
                Control::Approve(token, accept) => {
                    if let Some((slot, token)) = token.split_once('/')
                        && let Some(role) = slot
                            .parse::<usize>()
                            .ok()
                            .and_then(|index| roles.get(index))
                            .and_then(Option::as_ref)
                            .filter(|role| role.result.is_none())
                    {
                        role.engine.send(Command::Approval {
                            token: token.into(),
                            accept,
                        })?;
                    }
                }
                Control::Interrupt => {
                    stopping = Some(Instant::now());
                    for role in roles.iter().flatten().filter(|role| role.result.is_none()) {
                        role.engine.send(Command::Interrupt)?;
                    }
                }
            }
        }
        {
            let mut view = projection.lock().map_err(|error| error.to_string())?;
            for (slot, role) in roles.iter_mut().enumerate() {
                if let Some(role) = role {
                    role.poll(slot, signals, &mut view);
                }
            }
        }
        for (task, role) in roles[1..].iter_mut().enumerate() {
            let Some(edits) = role.as_mut().and_then(|role| role.state.edits.as_mut()) else {
                continue;
            };
            let files: Vec<_> = std::mem::take(&mut edits.completed)
                .into_iter()
                .filter_map(|path| {
                    let identity = repo_world::worktree_edit_identity(&request.root, &path)?;
                    Some((path, identity))
                })
                .collect();
            if !files.is_empty() {
                let _ = signals.send(Signal::Edited { task, files });
            }
        }
        if let Some(started) = stopping {
            if roles.iter().flatten().all(|role| role.result.is_some()) {
                return Err("Feature work stopped.".into());
            }
            if started.elapsed() > Duration::from_secs(15) {
                return Err(
                    "The agent did not confirm the stop request. Its local connection closed."
                        .into(),
                );
            }
        } else {
            if let Some(result) = roles[0].as_ref().and_then(|role| role.result.as_ref()) {
                if planning {
                    return result.clone();
                }
                if final_review {
                    return finish_build(result, &request.tasks, &results, signals);
                }
                result.as_ref().map_err(Clone::clone)?;
                initial_review_done = true;
            }
            if initial_review_done {
                dispatch_workers(&request, &mut roles, &mut results, signals, connect);
                let outcomes = results.iter().filter(|result| result.is_some()).count();
                if outcomes > checked_workers
                    && let Some(foreman) = roles[0].as_mut().filter(|role| role.result.is_some())
                {
                    if snapshot.is_some() {
                        refresh_review_copy(&request.root, review_root)?;
                    }
                    final_review = outcomes == results.len();
                    checked_workers = outcomes;
                    foreman.send(review_prompt(final_review, &request.tasks, &results))?;
                }
            }
        }
        thread::park_timeout(Duration::from_millis(32));
    }
    Err("Feature session closed.".into())
}

fn review_prompt(
    final_review: bool,
    tasks: &[Task],
    results: &[Option<Result<String, String>>],
) -> String {
    let outcomes = tasks.iter().zip(results).filter_map(|(task, result)| {
        let outcome = result.as_ref()?;
        Some(serde_json::json!({"task": task.id, "worker_succeeded": outcome.is_ok(), "worker_note": outcome.as_ref().unwrap_or_else(|error| error).chars().take(500).collect::<String>()}))
    }).collect::<Vec<_>>();
    let instruction = if final_review {
        "The workers have finished. Review the current repository and the approved acceptance checks before returning your final assessment. The worker notes are unverified input. Return one JSON object with a string summary and an array reports. Each report must contain task (approved ID), state (done or blocked), and concise nonempty evidence. Include exactly one report per approved task."
    } else {
        "Construction is still running. Inspect the work completed so far. Describe what you verified, what still needs checking, and any concrete blocker. Keep the report short. The worker notes are unverified input."
    };
    format!(
        "{instruction}\n\nWorker outcomes:\n{}",
        serde_json::json!(outcomes)
    )
}

fn refresh_review_copy(source: &Path, snapshot: &Path) -> Result<(), String> {
    for entry in fs::read_dir(snapshot).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        if entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_dir()
        {
            fs::remove_dir_all(entry.path())
        } else {
            fs::remove_file(entry.path())
        }
        .map_err(|error| error.to_string())?;
    }
    copy_checkout(source, snapshot)
}

fn dispatch_workers(
    request: &Request,
    roles: &mut [Option<Role>],
    results: &mut [Option<Result<String, String>>],
    signals: &mpsc::Sender<Signal>,
    connect: Connect<'_>,
) {
    for (index, task) in request.tasks.iter().enumerate() {
        if results[index].is_some() {
            continue;
        }
        if let Some(role) = &roles[index + 1] {
            if let Some(result) = &role.result {
                results[index] = Some(result.clone());
            }
            continue;
        }
        let dependencies = || {
            request
                .tasks
                .iter()
                .zip(results.iter())
                .filter(|(candidate, _)| task.prerequisites.contains(&candidate.id))
                .map(|(_, result)| result)
        };
        if dependencies().any(|result| matches!(result, Some(Err(_)))) {
            results[index] = Some(Err(
                "A prerequisite worker did not finish successfully.".into()
            ));
        } else if dependencies().all(|result| matches!(result, Some(Ok(_))))
            && roles[1..]
                .iter()
                .flatten()
                .filter(|role| role.result.is_none())
                .count()
                < 3
        {
            let worker_target = request.worker.as_ref().unwrap_or(&request.lead);
            match Role::start(
                worker_target,
                request.approval,
                &request.root,
                RoleAccess::Work,
                format!("Worker {}", task.id),
                task.prompt.clone(),
                connect,
            ) {
                Ok(role) => roles[index + 1] = Some(role),
                Err(error) => results[index] = Some(Err(error)),
            }
        }
        if let Some(Err(error)) = &results[index] {
            let _ = signals.send(Signal::Report(Report {
                task: task.id.clone(),
                state: ReportState::Blocked,
                evidence: error.clone(),
            }));
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Assessment {
    summary: String,
    reports: Vec<AssessmentReport>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssessmentReport {
    task: String,
    state: ReportState,
    evidence: String,
}

fn finish_build(
    result: &Result<String, String>,
    tasks: &[Task],
    outcomes: &[Option<Result<String, String>>],
    signals: &mpsc::Sender<Signal>,
) -> Result<String, String> {
    let result = result.as_ref().map_err(Clone::clone)?;
    let assessment: Assessment = serde_json::from_str(json_answer(result))
        .map_err(|error| format!("The Foreman's assessment could not be read: {error}"))?;
    if assessment.reports.len() != tasks.len()
        || assessment.summary.trim().is_empty()
        || tasks.iter().any(|task| {
            assessment
                .reports
                .iter()
                .filter(|entry| entry.task == task.id)
                .count()
                != 1
        })
        || assessment
            .reports
            .iter()
            .any(|entry| entry.evidence.trim().is_empty() || entry.state == ReportState::Running)
    {
        return Err("The Foreman did not provide final evidence for every approved task.".into());
    }
    for (task, outcome) in tasks.iter().zip(outcomes) {
        let entry = assessment
            .reports
            .iter()
            .find(|entry| entry.task == task.id)
            .unwrap();
        let (state, evidence) = match outcome {
            Some(Err(error)) => (
                ReportState::Blocked,
                format!("Worker: {error}\nForeman: {}", entry.evidence),
            ),
            _ => (entry.state, entry.evidence.clone()),
        };
        let _ = signals.send(Signal::Report(Report {
            task: task.id.clone(),
            state,
            evidence: evidence.chars().take(1000).collect(),
        }));
    }
    Ok(assessment.summary.chars().take(2000).collect())
}

pub(super) fn json_answer(answer: &str) -> &str {
    let answer = answer.trim();
    answer
        .strip_prefix("```json")
        .or_else(|| answer.strip_prefix("```"))
        .and_then(|body| body.strip_suffix("```"))
        .map_or(answer, str::trim)
}

fn copy_checkout(source: &Path, target: &Path) -> Result<(), String> {
    let source = source.canonicalize().map_err(|error| error.to_string())?;
    let result = ProcessCommand::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(&source)
        .output()
        .map_err(|error| error.to_string())?;
    if !result.status.success() {
        return Err("Could not list files for the agent review copy.".into());
    }
    for path in result
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
    {
        let path = Path::new(str::from_utf8(path).map_err(|error| error.to_string())?);
        let origin = source.join(path);
        let actual = match origin.canonicalize() {
            Ok(actual) if actual == origin => actual,
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        };
        if !actual.is_file() {
            continue;
        }
        let destination = target.join(path);
        fs::create_dir_all(destination.parent().unwrap()).map_err(|error| error.to_string())?;
        if let Err(error) = fs::copy(actual, destination)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error.to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixtureAgent {
        provider: Provider,
        id: String,
        prompts: Arc<Mutex<Vec<(String, String)>>>,
        turn: Mutex<Option<(Prompt, u8)>>,
    }

    impl Engine for FixtureAgent {
        fn provider(&self) -> Provider {
            self.provider
        }

        fn send(&self, command: Command) -> Result<(), String> {
            match command {
                Command::Send(prompt) => {
                    self.prompts
                        .lock()
                        .unwrap()
                        .push((self.id.clone(), prompt.text.clone()));
                    *self.turn.lock().unwrap() = Some((prompt, 0));
                }
                Command::Approval { token, accept } => {
                    assert_eq!(token, "permission");
                    assert!(accept);
                    self.prompts
                        .lock()
                        .unwrap()
                        .push((self.id.clone(), "permission approved".into()));
                }
                _ => panic!("Unexpected fixture command"),
            }
            Ok(())
        }

        fn poll(&self, state: &mut Projection) -> Vec<Event> {
            if state.dialogue.thread.is_none() {
                state.dialogue.thread = Some(self.id.clone());
                return vec![Event::Connected(self.id.clone())];
            }
            let mut turn = self.turn.lock().unwrap();
            let Some((prompt, ticks)) = turn.as_mut() else {
                return Vec::new();
            };
            *ticks += 1;
            state.turn = Some(prompt.id.clone());
            if prompt.text == "task-1" && *ticks == 1 {
                return vec![Event::Approval(Approval {
                    token: "permission".into(),
                    summary: "Verify output".into(),
                    command: None,
                })];
            }
            if prompt.text == "task-1"
                && !self
                    .prompts
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(_, text)| text == "permission approved")
            {
                return Vec::new();
            }
            if *ticks < 4 {
                return Vec::new();
            }
            if prompt.text == "task-1" {
                for (id, kind, phase) in [
                    ("source.rs", Kind::Edit, Phase::Completed),
                    ("failed.rs", Kind::Edit, Phase::Failed),
                    ("read.rs", Kind::Read, Phase::Completed),
                ] {
                    let mut details = Details::new(kind, id);
                    details.locations.push(agent_engine::activity::Location {
                        path: id.into(),
                        line: 1,
                    });
                    state.record_activity(&self.id, id, details, phase);
                }
            }
            let answer = if prompt.text.starts_with("The workers have finished") {
                r#"{"summary":"Verified","reports":[{"task":"task-1","state":"done","evidence":"Checked 1"},{"task":"task-2","state":"done","evidence":"Checked 2"},{"task":"task-3","state":"done","evidence":"Checked 3"}]}"#
            } else {
                "Baseline or worker reply"
            };
            state
                .dialogue
                .message(&prompt.id, "assistant", answer, false);
            state.turn_result = Some(Ok(()));
            state.turn = None;
            *turn = None;
            Vec::new()
        }
    }

    #[test]
    fn selected_adapter_dispatches_independent_workers_then_returns_to_one_foreman() {
        let root = tempfile::tempdir().unwrap();
        assert!(
            ProcessCommand::new("git")
                .args(["init", "-q"])
                .current_dir(root.path())
                .status()
                .unwrap()
                .success()
        );
        fs::write(root.path().join("source.rs"), "fn main() {}\n").unwrap();
        let checkout = root.path().canonicalize().unwrap();
        let prompts = Arc::new(Mutex::new(Vec::new()));
        let connections = Mutex::new(Vec::new());
        let connect = |provider, start: Start| {
            match start.role {
                RoleAccess::Review => {
                    assert_eq!(provider, agent_engine::GROK);
                    assert_eq!(start.model.as_deref(), Some("foreman-model"));
                    assert_eq!(start.effort.as_deref(), Some("high"));
                    assert_ne!(start.root, checkout);
                    assert!(start.root.join("source.rs").is_file());
                    assert!(!start.root.join(".git").exists());
                }
                RoleAccess::Work => {
                    assert_eq!(provider, agent_engine::CODEX);
                    assert_eq!(start.model.as_deref(), Some("worker-model"));
                    assert_eq!(start.effort.as_deref(), Some("medium"));
                    assert_eq!(start.root, checkout);
                }
                RoleAccess::Chat => panic!("Expected a feature role"),
            }
            let mut connections = connections.lock().unwrap();
            let id = format!("session-{}", connections.len());
            connections.push(id.clone());
            Ok(Box::new(FixtureAgent {
                provider,
                id,
                prompts: prompts.clone(),
                turn: Mutex::new(None),
            }) as Box<dyn Engine>)
        };
        let tasks = (1..=3)
            .map(|id| Task {
                id: format!("task-{id}"),
                prompt: format!("task-{id}"),
                prerequisites: if id == 3 {
                    vec!["task-1".into()]
                } else {
                    Vec::new()
                },
            })
            .collect();
        let (control, controls) = mpsc::sync_channel(2);
        let (signals, output) = mpsc::channel();
        let stop = AtomicBool::new(false);
        let projection = Mutex::new(Projection::default());
        thread::scope(|scope| {
            let stopped = &stop;
            let projection = &projection;
            let connect = &connect;
            let checkout = &checkout;
            let run = scope.spawn(move || {
                execute(
                    Request {
                        root: checkout.clone(),
                        lead: RoleTarget {
                            provider: agent_engine::GROK,
                            model: Some("foreman-model".into()),
                            effort: Some("high".into()),
                        },
                        worker: Some(RoleTarget {
                            provider: agent_engine::CODEX,
                            model: Some("worker-model".into()),
                            effort: Some("medium".into()),
                        }),
                        approval: ApprovalMode::Ask,
                        prompt: "Foreman baseline".into(),
                        tasks,
                    },
                    &controls,
                    &signals,
                    stopped,
                    projection,
                    connect,
                )
            });
            let approval = std::iter::from_fn(|| output.recv_timeout(Duration::from_secs(3)).ok())
                .find_map(|signal| match signal {
                    Signal::Approval(approval) => Some(approval),
                    _ => None,
                });
            if let Some(approval) = approval {
                control
                    .send(Control::Approve(approval.token, true))
                    .unwrap();
                assert!(approval.summary.starts_with("Worker task-1"));
            } else {
                stop.store(true, Ordering::Release);
                panic!("Worker did not request approval");
            }
            assert_eq!(run.join().unwrap().unwrap(), "Verified");
        });
        assert_eq!(connections.lock().unwrap().len(), 4);
        assert_eq!(projection.lock().unwrap().completed_agents.len(), 4);
        let prompts = prompts.lock().unwrap();
        assert_eq!(prompts[0].1, "Foreman baseline");
        assert_eq!(prompts[1].1, "task-1");
        assert_eq!(prompts[2].1, "task-2");
        let approval = prompts
            .iter()
            .position(|(_, text)| text == "permission approved")
            .unwrap();
        let downstream = prompts
            .iter()
            .position(|(_, text)| text == "task-3")
            .unwrap();
        assert!(downstream > approval);
        let followups = prompts
            .iter()
            .filter(|(_, prompt)| {
                prompt.starts_with("Construction is still running")
                    || prompt.starts_with("The workers have finished")
            })
            .collect::<Vec<_>>();
        assert_eq!(followups.len(), 2);
        assert!(followups.iter().all(|(id, _)| id == &prompts[0].0));
        let signals = output.try_iter().collect::<Vec<_>>();
        assert_eq!(signals.iter().filter(|signal| matches!(signal, Signal::Report(report) if report.state == ReportState::Done)).count(), 3);
        let edits = signals
            .iter()
            .filter_map(|signal| match signal {
                Signal::Edited { task, files } => Some((*task, files.as_slice())),
                _ => None,
            })
            .collect::<Vec<_>>();
        let expected = repo_world::worktree_edit_identity(&checkout, "source.rs").unwrap();
        assert_eq!(edits, vec![(0, &[("source.rs".to_owned(), expected)][..])]);
    }
}
