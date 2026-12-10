use crate::agent_engine::feature::{Report, ReportState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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
    pub phase: Phase,
    pub plan: Option<Plan>,
    pub revision: u32,
    pub approval: Option<u32>,
    pub checkout_revision: String,
    pub reports: BTreeMap<String, TaskReport>,
    pub status: String,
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

impl Feature {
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
        let plan: Self = serde_json::from_str(answer).map_err(|error| {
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

pub(super) fn schema(planning: bool) -> Value {
    if !planning {
        return json!({"type":"object", "additionalProperties":false,
            "required":["summary"], "properties":{"summary":{"type":"string"}}});
    }
    json!({
        "type":"object","additionalProperties":false,"required":["tasks","constraints"],
        "properties":{
            "constraints":{"type":"array","items":{"type":"string"}},
            "tasks":{"type":"array","items":{
                "type":"object","additionalProperties":false,
                "required":["title","scope","acceptance","prerequisites"],
                "properties":{
                    "title":{"type":"string"},
                    "scope":{"type":"string"},
                    "acceptance":{"type":"string"},
                    "prerequisites":{"type":"array","items":{"type":"string"}}
                }
            }}
        }
    })
}

pub(super) fn planning_prompt(feature: &Feature, revision_request: &str) -> String {
    let context = json!({
        "goal":feature.goal, "previous_plan":feature.plan, "revision_request":revision_request,
    });
    format!(
        "Coordinate the requested Repo City plan. Spawn exactly one dedicated Architect subagent. Its spawn message MUST start on the first line with \"Repo City assignment: Architect\". Include the goal and revision request. Require the Architect to begin its first visible update and its final answer with that same exact first line so the City can attribute the verified child. Ask it to inspect the checkout and relevant work already in progress, identify affected areas, scope conflicts, architecture and repository constraints, and give concrete acceptance criteria for a proposed plan. Wait for its completion and base your final JSON on its findings. Use 1 to 12 items ordered by dependency. Item IDs are task-1, task-2, etc. A prerequisite can only refer to an earlier item. Independent items should have disjoint write scopes and empty or satisfied prerequisites. Report unresolved constraints plainly. Write the checklist in the goal’s language. This is a read-only planning run.\n\nFeature data:\n{context}"
    )
}

pub(super) fn construction_prompt(feature: &Feature) -> String {
    let context = json!({
        "goal":feature.goal, "approved_revision":feature.approval, "plan":feature.plan,
        "previous_reports":feature.reports,
    });
    format!(
        "Coordinate only this approved Repo City feature in the current worktree. Respect repository instructions and preserve pre-existing changes. Do not commit, push or deploy. Spawn exactly one Foreman before starting Workers. Start the Foreman spawn message with the exact first line \"Repo City assignment: Foreman\". Tell every subagent to begin its first visible update and its final answer with its assignment line, so the City can attribute the verified child as soon as its output arrives. Give the Foreman the approved plan and ask it to monitor changes, inspect verification evidence, and report a status and evidence against each numbered task. The Foreman may read and test. Give each task a dedicated Worker; the exact first line of its spawn message is \"Repo City assignment: Worker task-1\", substituting its real task ID. Dispatch independent, non-overlapping tasks concurrently when prerequisites allow. Provide each Worker its own approved scope and acceptance check. Task IDs follow checklist order. Use the existing approval rules. Ask the Foreman for short plain-text evidence lines. Relay each evidence line verbatim as the evidence argument to report_feature_task, with the actual Foreman thread ID. Relay blockers as soon as known. When the Foreman returns before the Workers finish, follow up with the same Foreman instead of creating another. Send the final report for each approved task while the Foreman result is current. Get a final Foreman assessment with evidence across every task before your final JSON summary. Do not mark anything done when the evidence is missing or the applicable checks fail.\n\nApproved feature data:\n{context}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let prompt = construction_prompt(&feature);
        assert!(prompt.contains("concurrently"));
        assert!(prompt.contains("exactly one Foreman"));
        feature.apply_report(Report {
            task: "task-1".into(),
            state: ReportState::Blocked,
            evidence: "Index test failed".into(),
            foreman: "foreman".into(),
        });
        assert_eq!(feature.reports["task-1"].state.label(), "Blocked");
        assert_eq!(feature.reports["task-1"].evidence, "Index test failed");
    }
}
