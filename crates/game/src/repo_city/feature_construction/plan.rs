use super::run::{Report, ReportState, Task as RunTask, json_answer};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Phase {
    #[default]
    Draft,
    Planning,
    Review,
    Approved,
    Building,
    Complete,
    Blocked,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Draft => "Set a goal",
            Self::Planning => "Architect reviewing",
            Self::Review => "Ready for review",
            Self::Approved => "Approved",
            Self::Building => "Under construction",
            Self::Complete => "Complete",
            Self::Blocked => "Blocked",
        }
    }

    pub fn active(self) -> bool {
        matches!(self, Self::Planning | Self::Building)
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Feature {
    pub goal: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub revision_request: String,
    pub phase: Phase,
    pub plan: Option<Plan>,
    pub revision: u32,
    pub approval: Option<u32>,
    pub checkout_revision: String,
    pub reports: BTreeMap<String, TaskReport>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub file_edits: BTreeMap<String, TaskEdit>,
    pub status: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct TaskEdit {
    pub task: usize,
    pub identity: String,
}

impl TaskEdit {
    pub fn matches(&self, file: &repo_world::File) -> bool {
        file.after
            .as_ref()
            .and_then(repo_world::Blob::edit_identity)
            .as_deref()
            == Some(self.identity.as_str())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    pub constraints: Vec<String>,
    pub tasks: Vec<Task>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Task {
    pub title: String,
    pub scope: String,
    pub acceptance: String,
    pub prerequisites: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct TaskReport {
    pub state: Status,
    pub evidence: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Status {
    Running,
    Blocked,
    Done,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Working",
            Self::Blocked => "Blocked",
            Self::Done => "Done",
        }
    }
}

pub(super) fn task_id(index: usize) -> String {
    format!("task-{}", index + 1)
}

pub(super) fn worker_task(role: &str) -> Option<usize> {
    let task = role.strip_prefix("Worker task-")?;
    let ordinal = task.split(" / ").next()?.parse::<usize>().ok()?;
    ordinal.checked_sub(1)
}

impl Feature {
    pub fn record_plan(&mut self, answer: &str) -> Result<(), String> {
        let plan = Plan::read(answer)?;
        self.plan = Some(plan);
        self.file_edits.clear();
        self.revision_request.clear();
        self.revision = self.revision.saturating_add(1);
        self.phase = Phase::Review;
        Ok(())
    }

    pub fn approve(&mut self, revision: u32) -> Result<(), String> {
        if self.phase != Phase::Review || self.plan.is_none() || revision != self.revision {
            return Err("Review the current plan revision before approving it.".into());
        }
        self.approval = Some(revision);
        self.phase = Phase::Approved;
        self.status = "Ready to start construction.".into();
        Ok(())
    }

    pub fn start(&mut self, revision: &str) -> Result<(), String> {
        if !matches!(self.phase, Phase::Approved | Phase::Blocked)
            || self.approval != Some(self.revision)
            || self.plan.is_none()
        {
            return Err("Approve the current plan before starting construction.".into());
        }
        if self.checkout_revision != revision {
            return Err("The checkout revision changed. Request a new review.".into());
        }
        self.phase = Phase::Building;
        self.status = "Waiting for Foreman and Workers.".into();
        Ok(())
    }

    pub fn apply_report(&mut self, report: Report) {
        if self.phase != Phase::Building {
            return;
        }
        let state = match report.state {
            ReportState::Running => Status::Running,
            ReportState::Blocked => Status::Blocked,
            ReportState::Done => Status::Done,
        };
        self.reports.insert(
            report.task,
            TaskReport {
                state,
                evidence: report.evidence,
            },
        );
    }
}

impl Plan {
    pub fn read(answer: &str) -> Result<Self, String> {
        let plan: Self = serde_json::from_str(json_answer(answer)).map_err(|error| {
            format!("The Architect did not return a readable checklist: {error}")
        })?;
        if plan.tasks.is_empty() || plan.tasks.len() > 12 || plan.constraints.len() > 12 {
            return Err(
                "The checklist needs one to twelve tasks and at most twelve constraints.".into(),
            );
        }
        let mut previous = HashSet::new();
        for (index, task) in plan.tasks.iter().enumerate() {
            if task.title.trim().is_empty()
                || task.title.chars().count() > 140
                || task.scope.trim().is_empty()
                || task.scope.chars().count() > 600
                || task.acceptance.trim().is_empty()
                || task.acceptance.chars().count() > 500
                || !task.prerequisites.iter().all(|id| previous.contains(id))
            {
                return Err(format!(
                    "{} needs a short title, scope, acceptance check and earlier prerequisites.",
                    task_id(index)
                ));
            }
            previous.insert(task_id(index));
        }
        if plan
            .constraints
            .iter()
            .any(|constraint| constraint.chars().count() > 500)
        {
            return Err("A planning constraint is too long to review.".into());
        }
        Ok(plan)
    }

    pub fn ids(&self) -> Vec<String> {
        (0..self.tasks.len()).map(task_id).collect()
    }
}

pub(super) fn planning_prompt(feature: &Feature, revision_request: &str) -> String {
    let context = json!({
        "goal": feature.goal, "previous_plan": feature.plan, "revision_request": revision_request,
    });
    format!(
        "You are the Architect for this Repo City feature. Inspect the checkout and relevant work already in progress. Identify affected areas, scope conflicts and repository constraints. Return only a JSON object with a constraints array of strings and a tasks array. Each task has title, scope, acceptance and prerequisites (an array of task IDs). Use one to twelve tasks ordered by dependency. Task IDs are task-1, task-2 and so on. A prerequisite can only refer to an earlier task. Independent tasks may run concurrently, so keep their write scopes disjoint. Write in the goal’s language. This is a read-only planning run. Do not edit files.\n\nFeature data:\n{context}"
    )
}

pub(super) fn construction_request(feature: &Feature) -> (String, Vec<RunTask>) {
    let plan = feature.plan.as_ref().expect("approved plan");
    let context =
        json!({ "goal": feature.goal, "approved_revision": feature.approval, "plan": plan });
    let foreman = format!(
        "You are the Foreman for this Repo City feature. Read the approved plan, inspect relevant source and identify the existing conditions and verification checks. This is a read-only role. Do not edit files. Return a short baseline. After implementation, you will receive the Workers' outcomes and verify their work.\n\nApproved feature:\n{context}"
    );
    let workers = plan.tasks.iter().enumerate().map(|(index, task)| {
        let id = task_id(index);
        let scope = json!({ "goal": feature.goal, "constraints": plan.constraints, "task_id": id, "task": task });
        RunTask {
            id,
            prompt: format!("Implement the assigned Repo City task and verify its acceptance checks. Stay inside its approved write scope. Preserve existing changes and changes from other Workers. Do not commit, push or deploy. Report what you changed and what you checked.\n\nApproved task:\n{scope}"),
            prerequisites: task.prerequisites.clone(),
        }
    }).collect();
    (foreman, workers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_color_requires_the_recorded_content_and_preserves_old_plans() {
        let mut feature = Feature {
            goal: "Keep the checklist".into(),
            ..Default::default()
        };
        let mut saved = serde_json::to_value(&feature).unwrap();
        saved["edited_files"] = serde_json::json!({"source.rs": 0});
        feature = serde_json::from_value(saved).unwrap();
        assert_eq!(feature.goal, "Keep the checklist");
        assert!(feature.file_edits.is_empty());

        let mut file = repo_world::File {
            path: "source.rs".into(),
            before: None,
            after: Some(repo_world::Blob {
                id: format!("worktree:{}", "a".repeat(64)),
                size: 12,
                mode: "100644".into(),
            }),
            change: repo_world::Change::Modified,
            position: [0., 0.],
        };
        let recorded = file.after.as_ref().unwrap().edit_identity().unwrap();
        let edit = TaskEdit {
            task: 0,
            identity: recorded,
        };
        assert!(edit.matches(&file));
        file.after.as_mut().unwrap().id = format!("worktree:{}", "b".repeat(64));
        assert!(!edit.matches(&file));
    }

    #[test]
    fn only_the_current_approved_plan_can_start_in_its_checkout_revision() {
        let plan = Plan::read(r#"{"constraints":[],"tasks":[{"title":"Index files","scope":"src/index.rs","acceptance":"New files appear","prerequisites":[]},{"title":"Save preferences","scope":"src/prefs.rs","acceptance":"Restart restores the setting","prerequisites":[]}]}"#).unwrap();
        let mut feature = Feature {
            goal: "Keep the index current".into(),
            plan: Some(plan),
            checkout_revision: "worktree:old".into(),
            phase: Phase::Review,
            revision: 2,
            ..Feature::default()
        };
        assert!(feature.start("worktree:old").is_err());
        assert!(feature.approve(1).is_err());
        feature.approve(2).unwrap();
        assert!(feature.start("worktree:other").is_err());
        feature.start("worktree:old").unwrap();
        assert_eq!(feature.plan.as_ref().unwrap().ids(), ["task-1", "task-2"]);
        let (foreman, workers) = construction_request(&feature);
        assert!(foreman.contains("You are the Foreman"));
        assert_eq!(workers.len(), 2);
        assert!(workers.iter().all(|worker| worker.prerequisites.is_empty()));
        feature.apply_report(Report {
            task: "task-1".into(),
            state: ReportState::Blocked,
            evidence: "Index test failed".into(),
        });
        assert_eq!(feature.reports["task-1"].state.label(), "Blocked");
        assert_eq!(feature.reports["task-1"].evidence, "Index test failed");
    }

    #[test]
    fn malformed_revision_preserves_a_saved_draft_and_success_requires_new_approval() {
        let valid = r#"{"constraints":[],"tasks":[{"title":"Index files","scope":"src/index.rs","acceptance":"New files appear","prerequisites":[]}]}"#;
        let mut feature = Feature {
            goal: "Keep the worktree index current".into(),
            phase: Phase::Planning,
            revision_request: "Cover file deletions too".into(),
            plan: Some(Plan::read(valid).unwrap()),
            revision: 1,
            ..Feature::default()
        };
        assert!(feature.record_plan("{").is_err());
        let saved = serde_json::to_vec(&feature).unwrap();
        let mut feature: Feature = serde_json::from_slice(&saved).unwrap();
        assert_eq!(feature.revision, 1);
        assert_eq!(feature.revision_request, "Cover file deletions too");
        assert_eq!(feature.plan.as_ref().unwrap().tasks[0].title, "Index files");
        feature.record_plan(valid).unwrap();
        assert_eq!(feature.revision, 2);
        assert!(feature.revision_request.is_empty());
        assert!(feature.approve(1).is_err());
        assert!(feature.start("").is_err());
        assert!(feature.approve(2).is_ok());
    }
}
