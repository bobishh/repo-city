//! Checkout-scoped feature planning and construction.
use super::*;
use plan::{Feature, Phase, Status, task_id};
use run::{Run, Signal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::Path};

mod mcp;
mod plan;
mod roles;
mod run;
mod smoke;
mod view;

#[derive(Default, Resource)]
pub(super) struct Construction {
    checkout: Option<PathBuf>,
    feature: Feature,
    roles: roles::Config,
    role_catalogs: roles::CatalogCache,
    role_error: String,
    run: Option<Run>,
    planning_run: Option<Run>,
    action: Option<view::Action>,
    panel: view::PanelState,
    approvals: Vec<agent_engine::Approval>,
    show_documents: bool,
    inspect: Option<u64>,
    show_activity: bool,
    show_planning_activity: bool,
    history: String,
    planning_history: String,
    storage_error: Option<String>,
    error: String,
    version: u64,
    file_version: u64,
    stopping: bool,
    next_mcp: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Board {
    pub goal: String,
    pub status: String,
    pub blocker: Option<String>,
    pub tasks: Vec<(String, &'static str)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SiteRole {
    Foreman,
    Worker(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum SiteAction {
    Idle,
    Review,
    Scan,
    Edit,
    Command,
}

fn site_action(role: SiteRole, latest: Option<agent_engine::activity::Kind>) -> SiteAction {
    use agent_engine::activity::Kind;
    if role == SiteRole::Foreman {
        return SiteAction::Review;
    }
    match latest {
        Some(Kind::Read | Kind::Search) => SiteAction::Scan,
        Some(Kind::Edit) => SiteAction::Edit,
        Some(Kind::Command) => SiteAction::Command,
        _ => SiteAction::Idle,
    }
}

pub(super) struct SiteActivity {
    pub id: String,
    pub path: String,
    pub role: SiteRole,
    pub action: SiteAction,
}

impl Construction {
    pub(super) fn running(&self) -> bool {
        self.run.is_some() || self.planning_run.is_some()
    }

    pub(super) fn file_tasks(
        &self,
        repo: &Repository,
    ) -> Option<(
        (u64, u64),
        &std::collections::BTreeMap<String, plan::TaskEdit>,
    )> {
        (repo.is_worktree() && self.checkout.as_ref() == Some(&repo.root))
            .then_some(((self.version, self.file_version), &self.feature.file_edits))
    }

    fn clear_at(&mut self, path: &Path, goal: &str, revision: u32) -> Result<(), String> {
        self.require_storage()?;
        mcp::check_identity(&self.feature, goal, revision)?;
        if let Some(saved) = read_feature(path)? {
            mcp::check_identity(&saved, goal, revision)?;
        }
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("Could not remove the saved feature: {error}")),
        }
        let roles = std::mem::take(&mut self.roles);
        let role_catalogs = std::mem::take(&mut self.role_catalogs);
        let role_error = std::mem::take(&mut self.role_error);
        *self = Self {
            checkout: self.checkout.clone(),
            roles,
            role_catalogs,
            role_error,
            version: self.version.wrapping_add(1),
            ..default()
        };
        Ok(())
    }

    pub(super) fn site_activity(&self, repo: &Repository) -> Vec<SiteActivity> {
        if self.checkout.as_ref() != Some(&repo.root) || self.feature.phase != Phase::Building {
            return Vec::new();
        }
        self.run
            .as_ref()
            .and_then(|run| {
                run.inspect(|state| {
                    let mut observed = std::collections::BTreeMap::new();
                    for presence in &state.presence {
                        let Some(assignment) = state.assignments.get(&presence.agent) else {
                            continue;
                        };
                        let role = if assignment == "Foreman" {
                            SiteRole::Foreman
                        } else if let Some(task) = assignment
                            .strip_prefix("Worker task-")
                            .and_then(|number| number.parse().ok())
                        {
                            SiteRole::Worker(task)
                        } else {
                            continue;
                        };
                        let latest = state
                            .timeline
                            .entries
                            .iter()
                            .filter(|entry| {
                                entry.thread == presence.agent
                                    && entry.phase == agent_engine::activity::Phase::Running
                                    && (entry.details.locations.is_empty()
                                        && entry.details.kind
                                            == agent_engine::activity::Kind::Command
                                        || entry
                                            .details
                                            .locations
                                            .iter()
                                            .any(|location| location.path == presence.path))
                            })
                            .max_by_key(|entry| entry.revision)
                            .map(|entry| entry.details.kind);
                        observed.insert(
                            presence.agent.clone(),
                            SiteActivity {
                                id: presence.agent.clone(),
                                path: presence.path.clone(),
                                role,
                                action: site_action(role, latest),
                            },
                        );
                    }
                    observed.into_values().collect()
                })
            })
            .unwrap_or_default()
    }

    pub(super) fn board(&self, repo: &Repository, room_document: bool) -> Option<Board> {
        if room_document
            || self.show_documents
            || self.checkout.as_ref() != Some(&repo.root)
            || !repo.is_worktree()
            || self.feature.goal.is_empty()
        {
            return None;
        }
        let feature = &self.feature;
        let workers = self.workers();
        let tasks = feature.plan.as_ref().map_or_else(Vec::new, |plan| {
            plan.tasks
                .iter()
                .enumerate()
                .map(|(index, task)| {
                    let id = task_id(index);
                    (task.title.clone(), self.task_status(&id, &workers))
                })
                .collect()
        });
        let blocker = feature
            .reports
            .values()
            .find(|report| report.state == Status::Blocked)
            .map(|report| report.evidence.clone())
            .or_else(|| {
                (!self.approvals.is_empty())
                    .then(|| "Waiting for permission in VibePad Features.".into())
            })
            .or_else(|| (feature.phase == Phase::Blocked).then(|| feature.status.clone()));
        let status = if feature.revision == 0 || feature.phase == Phase::Planning {
            feature.phase.label().to_owned()
        } else {
            format!("Plan {} · {}", feature.revision, feature.phase.label())
        };
        Some(Board {
            goal: feature.goal.clone(),
            status,
            blocker,
            tasks,
        })
    }

    fn workers(&self) -> HashMap<String, String> {
        self.run
            .as_ref()
            .and_then(|run| {
                run.inspect(|projection| {
                    projection
                        .assignments
                        .iter()
                        .filter_map(|(id, role)| {
                            let task = role.strip_prefix("Worker ")?;
                            Some((task.to_owned(), projection.agents.get(id)?.clone()))
                        })
                        .collect()
                })
            })
            .unwrap_or_default()
    }

    fn roster(&self) -> Vec<(String, String)> {
        let mut agents = Vec::new();
        for run in [&self.planning_run, &self.run].into_iter().flatten() {
            run.inspect(|projection| {
                let mut children = projection
                    .agents
                    .iter()
                    .map(|(id, status)| {
                        let role = projection.assignments.get(id).cloned().unwrap_or_else(|| {
                            format!("Subagent {}", id.chars().take(6).collect::<String>())
                        });
                        let status = match status.as_str() {
                            "pendingInit" => "Starting",
                            "running" => "Working",
                            "completed" => "Done",
                            "errored" => "Failed",
                            "shutdown" => "Stopped",
                            _ => "Status unavailable",
                        };
                        (role, status.into())
                    })
                    .collect::<Vec<_>>();
                children.sort();
                agents.extend(children);
            });
        }
        agents
    }

    fn task_status(&self, id: &str, workers: &HashMap<String, String>) -> &'static str {
        self.feature.reports.get(id).map_or_else(
            || match workers.get(id).map(String::as_str) {
                Some("running") => "Working",
                Some("completed") => "Awaiting Foreman",
                Some("errored" | "shutdown") => "Needs review",
                Some(_) => "Worker assigned",
                None => "Queued",
            },
            |report| report.state.label(),
        )
    }

    fn set_checkout(&mut self, root: Option<PathBuf>) {
        self.run = None;
        self.planning_run = None;
        self.approvals.clear();
        self.stopping = false;
        self.checkout = root;
        match self.checkout.as_deref().map(load).transpose() {
            Ok(feature) => {
                self.feature = feature.unwrap_or_default();
                self.storage_error = None;
            }
            Err(error) => {
                self.feature = Feature::default();
                self.storage_error = Some(error);
            }
        }
        match roles::Config::load() {
            Ok(config) => {
                self.roles = config;
                self.role_error.clear();
            }
            Err(error) => {
                self.roles = roles::Config::default();
                self.role_error = error;
            }
        }
        self.history.clear();
        self.planning_history.clear();
        self.error.clear();
        self.show_documents = false;
        self.show_activity = false;
        self.show_planning_activity = false;
        self.inspect = None;
        self.panel = view::PanelState::default();
        self.changed();
    }

    fn changed(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    fn save(&mut self) {
        if let Err(error) = self.persist() {
            self.error = format!("Could not save this feature: {error}");
        }
        self.changed();
    }

    fn persist(&self) -> Result<(), String> {
        self.require_storage()?;
        let path = self
            .checkout
            .as_deref()
            .and_then(settings)
            .ok_or("Feature storage is unavailable.")?;
        let bytes = serde_json::to_vec(&self.feature).map_err(|error| error.to_string())?;
        agent_session::write_state(&path, &bytes)
    }

    fn require_storage(&self) -> Result<(), String> {
        match &self.storage_error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    fn ask_architect(
        &mut self,
        repo: &Repository,
        agent: &agent_session::Session,
        input: &str,
    ) -> Result<(), String> {
        self.require_storage()?;
        if self.feature.phase.active() {
            return Err("Wait for the current agent run or stop it first.".into());
        }
        if input.chars().count() > 2000 {
            return Err("Keep the goal or revision request within 2000 characters.".into());
        }
        let feature = &mut self.feature;
        let new = feature.goal.is_empty() || feature.phase == Phase::Complete;
        if new {
            if input.trim().is_empty() {
                return Err("Enter a feature goal.".into());
            }
            *feature = Feature {
                goal: input.trim().into(),
                ..Feature::default()
            };
        }
        if !new && !input.trim().is_empty() {
            feature.revision_request = input.trim().into();
        }
        let prompt = plan::planning_prompt(feature, &feature.revision_request);
        feature.checkout_revision.clone_from(&repo.revision);
        feature.phase = Phase::Planning;
        feature.approval = None;
        feature.reports.clear();
        feature.status = "Waiting for the Architect to connect.".into();
        let (architect, approval) = self
            .persist()
            .and_then(|()| {
                if !self.role_error.is_empty() {
                    return Err(self.role_error.clone());
                }
                Ok((
                    self.roles.resolve(roles::FeatureRole::Architect, agent)?,
                    agent.approval_setting()?,
                ))
            })
            .map_err(|error| {
                self.feature.phase = Phase::Blocked;
                self.feature.status.clone_from(&error);
                self.save();
                error
            })?;
        self.run = Some(Run::start(run::Request {
            root: repo.root.clone(),
            lead: architect,
            worker: None,
            approval,
            prompt,
            tasks: Vec::new(),
        }));
        self.planning_run = None;
        self.approvals.clear();
        self.history.clear();
        self.show_documents = false;
        self.show_planning_activity = false;
        self.inspect = None;
        Ok(())
    }

    fn start(&mut self, repo: &Repository, agent: &agent_session::Session) -> Result<(), String> {
        self.require_storage()?;
        if !self.role_error.is_empty() {
            return Err(self.role_error.clone());
        }
        let foreman = self.roles.resolve(roles::FeatureRole::Foreman, agent)?;
        let worker = self.roles.resolve(roles::FeatureRole::Worker, agent)?;
        let approval = agent.approval_setting()?;
        self.feature.start(&repo.revision)?;
        let (prompt, tasks) = plan::construction_request(&self.feature);
        self.feature.reports.clear();
        if let Err(error) = self.persist() {
            self.feature.phase = Phase::Blocked;
            self.feature.status.clone_from(&error);
            return Err(error);
        }
        if self.run.as_ref().is_some_and(|run| {
            run.inspect(|state| state.assignments.values().any(|role| role == "Architect"))
                .unwrap_or(false)
        }) {
            self.planning_run = self.run.take();
            self.planning_history.clone_from(&self.history);
        }
        self.run = Some(Run::start(run::Request {
            root: repo.root.clone(),
            lead: foreman,
            worker: Some(worker),
            approval,
            prompt,
            tasks,
        }));
        self.approvals.clear();
        self.history.clear();
        self.show_documents = false;
        self.show_planning_activity = false;
        self.inspect = None;
        Ok(())
    }

    fn finish(&mut self, answer: Result<String, String>, history: String) {
        self.history = history;
        self.approvals.clear();
        let answer = match (std::mem::take(&mut self.stopping), answer) {
            (true, Ok(_)) => Err("Feature work stopped.".into()),
            (_, answer) => answer,
        };
        let feature = &mut self.feature;
        let result = answer.and_then(|answer| {
            let run = self.run.as_ref().ok_or("The feature harness is unavailable.")?;
            if feature.phase == Phase::Planning {
                let reviewed = run.inspect(|state| {
                    let mut architects = state.assignments.iter().filter(|(_, role)| *role == "Architect");
                    let done = architects.next().is_some_and(|(id, _)| {
                        state.completed_agents.contains(id)
                    });
                    done && architects.next().is_none()
                }).unwrap_or(false);
                if !reviewed {
                    return Err("The harness did not confirm a completed Architect review. Retry planning.".into());
                }
                feature.record_plan(&answer)?;
                return Ok("Review the plan before approving it.".to_owned());
            }
            let verified_workers = run.inspect(|state| {
                feature.plan.as_ref().is_some_and(|plan| plan.ids().iter().all(|task| {
                    let role = format!("Worker {task}");
                    state.assignments.iter().any(|(id, assignment)| {
                        assignment == &role && state.completed_agents.contains(id)
                    })
                }))
            }).unwrap_or(false);
            let all_tasks_done = feature.plan.as_ref().is_some_and(|plan| plan.ids().iter().all(|task| {
                feature.reports.get(task).is_some_and(|report| report.state == Status::Done)
            }));
            if !verified_workers || !all_tasks_done {
                return Err("Construction ended with unresolved tasks. Inspect the Foreman's evidence and harness activity.".into());
            }
            feature.phase = Phase::Complete;
            Ok(answer)
        });
        match result {
            Ok(status) => feature.status = status,
            Err(error) => {
                feature.phase = Phase::Blocked;
                feature.status = error;
            }
        }
        self.save();
    }

    fn notifications(&mut self) {
        let signals = self.run.as_ref().map_or_else(Vec::new, Run::signals);
        let mut edited = false;
        for signal in signals {
            match signal {
                Signal::Report(report) => {
                    self.feature.apply_report(report);
                    self.save();
                }
                Signal::Edited { task, files } => {
                    for (path, identity) in files {
                        if self
                            .feature
                            .file_edits
                            .get(&path)
                            .is_none_or(|edit| edit.task != task || edit.identity != identity)
                        {
                            self.feature
                                .file_edits
                                .insert(path, plan::TaskEdit { task, identity });
                            edited = true;
                        }
                    }
                }
                Signal::Approval(approval) => {
                    self.approvals.push(approval);
                    self.changed();
                }
                Signal::ApprovalsClosed(slot) => {
                    let prefix = format!("{slot}/");
                    let previous = self.approvals.len();
                    self.approvals
                        .retain(|approval| !approval.token.starts_with(&prefix));
                    if self.approvals.len() != previous {
                        self.changed();
                    }
                }
                Signal::Finished { answer, history } => self.finish(answer, history),
            }
        }
        if edited {
            self.file_version = self.file_version.wrapping_add(1);
            if let Err(error) = self.persist() {
                self.error = format!("Could not save this feature: {error}");
                self.changed();
            }
        }
        if self.feature.phase == Phase::Planning
            && self.run.as_ref().and_then(|run| {
                run.inspect(|state| {
                    state.assignments.iter().any(|(id, role)| {
                        role == "Architect"
                            && state
                                .agents
                                .get(id)
                                .is_some_and(|status| status == "running")
                    })
                })
            }) == Some(true)
            && self.feature.status != "The Architect is reviewing the worktree."
        {
            self.feature.status = "The Architect is reviewing the worktree.".into();
            self.changed();
        }
    }

    fn activity_run(&self) -> Option<&Run> {
        if self.show_planning_activity {
            self.planning_run.as_ref()
        } else {
            self.run.as_ref()
        }
    }
}

fn settings(root: &Path) -> Option<PathBuf> {
    let identity = Sha256::digest(root.as_os_str().as_encoded_bytes());
    Some(
        repository_picker::settings_file()?
            .with_file_name("feature-construction")
            .join(format!("{identity:x}.json")),
    )
}

const FEATURE_VERSION: u64 = 1;

fn read_feature(path: &Path) -> Result<Option<Feature>, String> {
    agent_session::read_state(path, None)
        .map_err(|error| format!("Could not read the saved feature: {error}"))?
        .map(|bytes| agent_session::decode_state(&bytes, "feature", FEATURE_VERSION, true))
        .transpose()
}

fn saved_feature(root: &Path) -> Result<Option<Feature>, String> {
    let path = settings(root).ok_or("Feature storage is unavailable.")?;
    read_feature(&path)
}

fn load(root: &Path) -> Result<Feature, String> {
    let mut feature = saved_feature(root)?.unwrap_or_default();
    if feature.phase.active() {
        feature.phase = Phase::Blocked;
        feature.status =
            "The previous local session closed. Review its saved checklist and restart when ready."
                .into();
    }
    Ok(feature)
}

pub(super) use smoke::register as register_smoke;

pub(super) fn submit_mcp_goal(scope: &str, goal: &str) -> Result<serde_json::Value, String> {
    mcp::submit(scope, goal)
}

pub(super) fn clear_mcp_feature(
    scope: &str,
    goal: &str,
    revision: u32,
) -> Result<serde_json::Value, String> {
    mcp::clear(scope, goal, revision)
}

pub(super) fn mcp_status(scope: &str) -> serde_json::Value {
    mcp::status(scope)
}
pub(super) use view::{spawn, update};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_storage_distinguishes_missing_invalid_and_unsupported_state() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("feature.json");
        // Given an absent feature file, opening the checkout can start with a blank plan.
        assert!(read_feature(&path).unwrap().is_none());
        // A directory or invalid file at the same path must never be treated as empty.
        std::fs::create_dir(&path).unwrap();
        assert!(
            read_feature(&path)
                .err()
                .unwrap()
                .contains("Could not read")
        );
        std::fs::remove_dir(&path).unwrap();
        for (data, reason) in [("{", "invalid"), ("{\"version\":2}", "version 2")] {
            std::fs::write(&path, data).unwrap();
            let error = read_feature(&path).err().unwrap();
            assert!(error.contains(reason), "{error}");
            let state = Construction {
                storage_error: Some(error.clone()),
                ..default()
            };
            assert_eq!(state.persist().unwrap_err(), error);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), data);
        }
        let feature = Feature {
            goal: "Saved feature goal".into(),
            ..default()
        };
        std::fs::write(&path, serde_json::to_vec(&feature).unwrap()).unwrap();
        assert_eq!(read_feature(&path).unwrap().unwrap().goal, feature.goal);
    }

    #[test]
    fn clearing_a_reviewed_feature_removes_storage_and_the_visible_board() {
        // Given a reviewed plan saved for this checkout, with a stale client revision.
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("feature.json");
        let mut state = Construction {
            checkout: Some(folder.path().into()),
            feature: Feature {
                goal: "Obsolete feature".into(),
                phase: Phase::Review,
                revision: 3,
                ..default()
            },
            ..default()
        };
        std::fs::write(&path, serde_json::to_vec(&state.feature).unwrap()).unwrap();
        // Then a stale request cannot clear it, and active work cannot be cancelled by deletion.
        assert!(state.clear_at(&path, "Obsolete feature", 2).is_err());
        state.feature.phase = Phase::Building;
        assert!(state.clear_at(&path, "Obsolete feature", 3).is_err());
        assert!(path.exists());
        state.feature.phase = Phase::Review;
        let mut replacement: Feature =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        replacement.goal = "Replacement".into();
        std::fs::write(&path, serde_json::to_vec(&replacement).unwrap()).unwrap();
        assert!(state.clear_at(&path, "Obsolete feature", 3).is_err());
        std::fs::write(&path, serde_json::to_vec(&state.feature).unwrap()).unwrap();
        // When the matching inactive plan is cleared, both persisted and visible state disappear.
        state.clear_at(&path, "Obsolete feature", 3).unwrap();
        assert!(!path.exists());
        assert!(state.feature.goal.is_empty());
        assert!(state.action.is_none());
        let mut repo = repository_picker::empty();
        repo.root = folder.path().into();
        repo.revision = "worktree:fixture".into();
        assert!(state.board(&repo, false).is_none());
        state.clear_at(&path, "Obsolete feature", 3).unwrap();
        state.feature.goal = "New feature".into();
        assert!(state.clear_at(&path, "Obsolete feature", 3).is_err());
    }

    #[test]
    fn a_blocked_feature_is_visible_only_in_its_solo_live_checkout() {
        let mut repo = repository_picker::empty();
        repo.root = PathBuf::from("first");
        repo.revision = "worktree:fixture".into();
        let mut construction = Construction {
            checkout: Some(repo.root.clone()),
            feature: Feature {
                goal: "Build a fixture".into(),
                phase: Phase::Blocked,
                status: "The agent is unavailable.".into(),
                ..default()
            },
            ..default()
        };
        assert_eq!(
            construction.board(&repo, false).unwrap().blocker.as_deref(),
            Some("The agent is unavailable."),
        );
        assert!(construction.board(&repo, true).is_none());
        construction.show_documents = true;
        assert!(construction.board(&repo, false).is_none());
        construction.show_documents = false;
        repo.root = PathBuf::from("second");
        assert!(construction.board(&repo, false).is_none());
    }
}
