//! A local MCP request shares the VibePad planner and is consumed by its City process.
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_REQUEST_BYTES: u64 = 12_288;
const LIFETIME_MS: u64 = 20_000;

#[derive(Deserialize, Serialize)]
struct Request {
    process: u32,
    revision: String,
    created: u64,
    #[serde(flatten)]
    pub operation: Operation,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged)]
pub(super) enum Operation {
    Plan {
        goal: String,
    },
    Clear {
        expected_goal: String,
        expected_revision: u32,
    },
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

fn pending(scope: &str, process: u32) -> Result<PathBuf, String> {
    let directory = focus_context::directory(scope)
        .ok_or("Could not locate local city communication storage.")?;
    Ok(directory.join(format!("architect-{process}.json")))
}

pub(in crate::feature_construction) fn submit(scope: &str, goal: &str) -> Result<Value, String> {
    let goal = goal.trim();
    if goal.is_empty() || goal.chars().count() > 2000 {
        return Err("Supply a feature goal of 1 to 2000 characters.".into());
    }
    queue(scope, Operation::Plan { goal: goal.into() })
}

pub(in crate::feature_construction) fn clear(
    scope: &str,
    expected_goal: &str,
    expected_revision: u32,
) -> Result<Value, String> {
    if expected_goal.trim().is_empty() || expected_goal.chars().count() > 2000 {
        return Err("Supply the exact saved feature goal of 1 to 2000 characters.".into());
    }
    if let Some(feature) = saved_feature(Path::new(scope))? {
        check_identity(&feature, expected_goal, expected_revision)?;
    }
    queue(
        scope,
        Operation::Clear {
            expected_goal: expected_goal.into(),
            expected_revision,
        },
    )
}

pub(super) fn check_identity(feature: &Feature, goal: &str, revision: u32) -> Result<(), String> {
    if feature.phase.active() {
        return Err("Stop the active feature run before clearing its plan.".into());
    }
    if !feature.goal.is_empty() && (feature.goal != goal || feature.revision != revision) {
        return Err("The feature changed. Read get_feature_status before clearing it.".into());
    }
    Ok(())
}

fn queued(request: &Request) -> Value {
    json!({"status":"queued", "request_id":format!("{}-{}", request.process, request.created)})
}

fn queue(scope: &str, operation: Operation) -> Result<Value, String> {
    let focus = focus_context::read(scope);
    let snapshot = &focus["snapshot"];
    let process = snapshot["process"]
        .as_u64()
        .and_then(|id| u32::try_from(id).ok())
        .filter(|id| *id != 0)
        .ok_or("Open this checkout in Repo City first.")?;
    let comparison = &snapshot["comparison"];
    let revision = comparison["revision"]
        .as_str()
        .filter(|_| comparison["worktree"] == true)
        .ok_or("Open a live worktree in Repo City first.")?;
    if saved_feature(Path::new(scope))?.is_some_and(|feature| feature.phase.active()) {
        return Err("Wait for the current agent run or stop it first.".into());
    }
    let packet = pending(scope, process)?;
    let directory = packet
        .parent()
        .ok_or("City communication storage has no parent.")?;
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    let created = now();
    let request = Request {
        process,
        revision: revision.into(),
        created,
        operation,
    };
    serde_json::to_writer(&mut temporary, &request).map_err(|error| error.to_string())?;
    temporary.flush().map_err(|error| error.to_string())?;
    if let Err(error) = temporary.persist_noclobber(&packet) {
        if error.error.kind() == std::io::ErrorKind::AlreadyExists {
            if let Ok(bytes) = std::fs::read(&packet)
                && let Ok(existing) = serde_json::from_slice::<Request>(&bytes)
                && existing.process == request.process
                && existing.revision == request.revision
                && existing.operation == request.operation
                && now()
                    .checked_sub(existing.created)
                    .is_some_and(|age| age <= LIFETIME_MS)
            {
                return Ok(queued(&existing));
            }
            return Err("A feature request is already waiting for this City window.".into());
        }
        return Err(error.error.to_string());
    }
    Ok(queued(&request))
}

pub(in crate::feature_construction) fn status(scope: &str) -> Value {
    let focus = focus_context::read(scope);
    let live = focus["snapshot"]["comparison"]["worktree"] == true;
    let feature = match saved_feature(Path::new(scope)) {
        Ok(feature) => feature,
        Err(error) => return json!({"live":live,"feature":null,"error":error}),
    };
    json!({"live":live,"feature":feature.as_ref().filter(|feature| !feature.goal.is_empty()).map(|feature| {
        json!({"goal":feature.goal, "phase":feature.phase.label(), "revision":feature.revision,
            "status":feature.status, "remaining_approval":feature.phase == Phase::Review})
    })})
}

pub(super) fn take(repo: &Repository) -> Option<Operation> {
    let process = std::process::id();
    let path = pending(repo.root.to_str()?, process).ok()?;
    let mut bytes = Vec::new();
    let file = std::fs::File::open(&path).ok()?;
    file.take(MAX_REQUEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    std::fs::remove_file(path).ok()?;
    if bytes.len() as u64 > MAX_REQUEST_BYTES {
        return None;
    }
    let request: Request = serde_json::from_slice(&bytes).ok()?;
    (request.process == process
        && repo.is_worktree()
        && request.revision == repo.revision
        && now()
            .checked_sub(request.created)
            .is_some_and(|age| age <= LIFETIME_MS))
    .then_some(request.operation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_request_round_trips_through_the_city_and_blocks_stale_or_active_targets() {
        // Given an isolated City window with a reviewed plan, use the public MCP route.
        let Ok(directory) = std::env::var("REPO_CITY_CLEAR_FEATURE_TEST_DIR") else {
            let directory = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "feature_construction::mcp::tests::clear_request_round_trips_through_the_city_and_blocks_stale_or_active_targets", "--nocapture"])
                .env("REPO_CITY_CLEAR_FEATURE_TEST_DIR", directory.path())
                .env("VIBE_CITY_CONFIG_DIR", directory.path().join("config"))
                .output().unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };
        let root = PathBuf::from(directory).join("checkout");
        std::fs::create_dir(&root).unwrap();
        let scope = root.to_str().unwrap();
        let mut repo = repository_picker::empty();
        repo.root = root.clone();
        repo.revision = "worktree:fixture".into();
        let focus = focus_context::directory(scope).unwrap();
        std::fs::create_dir_all(&focus).unwrap();
        std::fs::write(focus.join(format!("{}.json", std::process::id())), json!({
            "version":1,"repository":scope,"observed_millis":now(),"process":std::process::id(),
            "active":true,"comparison":{"revision":repo.revision,"baseline":null,"worktree":true},
            "aimed_path":null,"selected_path":null,"selected_before":false,"wall_face":null,
            "focus":null,"tablet_page":null,"source_page":1,"camera_position":[0.,0.,0.],"camera_forward":[0.,0.,-1.]
        }).to_string()).unwrap();
        let mut state = Construction {
            checkout: Some(root.clone()),
            feature: Feature {
                goal: "Old feature".into(),
                revision: 2,
                phase: Phase::Review,
                ..default()
            },
            ..default()
        };
        state.persist().unwrap();
        let call = |goal: &str, revision: u32| clear(scope, goal, revision);
        assert!(call("Old feature", 1).is_err());
        let first = call("Old feature", 2).unwrap();
        assert_eq!(first["status"], "queued");
        assert_eq!(
            call("Old feature", 2).unwrap()["request_id"],
            first["request_id"]
        );
        assert!(call("Different feature", 2).is_err());
        // When the City consumes the queued clear, no source changes or new plan runs occur.
        let Some(Operation::Clear {
            expected_goal,
            expected_revision,
        }) = take(&repo)
        else {
            panic!("missing clear request")
        };
        state
            .clear_at(&settings(&root).unwrap(), &expected_goal, expected_revision)
            .unwrap();
        assert!(status(scope)["feature"].is_null());
        assert!(state.board(&repo, false).is_none());
        assert!(take(&repo).is_none());
        state.feature = Feature {
            goal: "Active feature".into(),
            phase: Phase::Building,
            ..default()
        };
        state.persist().unwrap();
        assert!(call("Active feature", 0).is_err());
        assert!(take(&repo).is_none());
        // Older goal packets remain compatible with the same queue.
        let legacy: Request = serde_json::from_value(
            json!({"process":1,"revision":"worktree:a","created":0,"goal":"Existing goal"}),
        )
        .unwrap();
        assert_eq!(
            legacy.operation,
            Operation::Plan {
                goal: "Existing goal".into()
            }
        );
    }
}
