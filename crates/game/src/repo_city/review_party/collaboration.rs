//! Git transactions for explicitly assigned room worktrees.
use super::room_state::Collaboration;
use crate::{private_storage, repository_picker};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const STORAGE: &str = "room-worktree-settings";
const ACTIONS: &str = "room-worktree-actions";
const STATUS: &str = "room-worktree-status";
const INTEGRATION: &str = "room-worktree-integration";

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Assignment {
    pub room: String,
    pub account: String,
    pub root: PathBuf,
    pub checkout: PathBuf,
    pub shared: String,
    pub branch: String,
    pub checks: Vec<String>,
    pub auto_accept: bool,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
pub(super) enum Intent {
    Publish,
    Accept,
}

fn read<T: for<'a> Deserialize<'a>>(directory: &str, key: &str) -> Option<T> {
    serde_json::from_str(&private_storage::read(directory, key).ok()??).ok()
}

fn save<T: Serialize>(directory: &str, key: &str, value: &T) -> Result<(), String> {
    private_storage::write(
        directory,
        key,
        &serde_json::to_string(value).map_err(|error| error.to_string())?,
    )
}

fn key(room: &str, account: &str) -> String {
    format!("{room}/{account}")
}

impl Assignment {
    pub fn load(room: &str, account: &str) -> Option<Self> {
        read(STORAGE, &key(room, account))
    }

    pub fn persist(&self) -> Result<(), String> {
        let scope = self
            .checkout
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let scope = scope.to_str().ok_or("The worktree path is not UTF-8.")?;
        save(STORAGE, &key(&self.room, &self.account), self)?;
        save(STORAGE, scope, self)
    }

    pub fn status(&self, value: Value) -> Result<(), String> {
        save(STATUS, &key(&self.room, &self.account), &value)
    }

    pub fn intent(&self) -> Option<Intent> {
        read::<Option<Intent>>(ACTIONS, &key(&self.room, &self.account)).flatten()
    }

    pub fn clear_intent(&self) -> Result<(), String> {
        save(
            ACTIONS,
            &key(&self.room, &self.account),
            &Option::<Intent>::None,
        )
    }
}

pub(in crate::review_party) fn mcp_status(scope: &str) -> Result<Value, String> {
    let assignment: Assignment =
        read(STORAGE, scope).ok_or("This agent is outside an assigned room worktree.")?;
    let status: Value = read(STATUS, &key(&assignment.room, &assignment.account))
        .ok_or("Open the matching room in Repo City first.")?;
    if status["active"] != true {
        return Err("The assigned room is disconnected.".into());
    }
    Ok(status)
}

pub(in crate::review_party) fn mcp_request(scope: &str, intent: Intent) -> Result<Value, String> {
    let status = mcp_status(scope)?;
    let assignment: Assignment =
        read(STORAGE, scope).ok_or("This agent is outside an assigned room worktree.")?;
    if assignment.checkout.canonicalize().ok().as_deref() != Some(Path::new(scope)) {
        return Err("The action is scoped to the assigned room worktree.".into());
    }
    save(
        ACTIONS,
        &key(&assignment.room, &assignment.account),
        &Some(intent),
    )?;
    Ok(json!({"room":assignment.room,"queued":true,"status":status}))
}

pub(super) fn assign(
    room: &str,
    account: &str,
    local: &Path,
    repository: &str,
    branch: &str,
    accepted: &str,
    checks: Vec<String>,
    host: bool,
) -> Result<Assignment, String> {
    let root = local.canonicalize().map_err(|error| error.to_string())?;
    validate_remote(&root, repository)?;
    branch_ref(&root, branch)?;
    if !oid(accepted)
        || !super::room_protocol::identifier(room)
        || !super::room_protocol::account_id(account)
    {
        return Err("The room or accepted base is invalid.".into());
    }
    let assigned_branch = format!("{branch}-{account}");
    let checkout = repository_picker::settings_file()
        .ok_or("Could not find app storage.")?
        .with_file_name("room-worktrees")
        .join(room)
        .join(account);
    if let Some(old) = Assignment::load(room, account) {
        if old.root == root && old.shared == branch && old.checkout == checkout {
            return Ok(old);
        }
        return Err("This room already has an assigned worktree.".into());
    }
    let shared = branch_ref(&root, branch)?;
    if host {
        if checks.is_empty() {
            return Err("Enter a verification command to start collaboration.".into());
        }
        revision(&root, accepted)?;
        push(&root, &shared, accepted, "")?;
    } else {
        fetch(&root, &shared, accepted)?;
    }
    std::fs::create_dir_all(checkout.parent().ok_or("Invalid worktree path.")?)
        .map_err(|error| error.to_string())?;
    create_worktree(&root, &checkout, &assigned_branch, accepted)?;
    let assignment = Assignment {
        room: room.into(),
        account: account.into(),
        root,
        checkout,
        shared: branch.into(),
        branch: assigned_branch,
        checks,
        auto_accept: false,
    };
    assignment.persist()?;
    Ok(assignment)
}

fn validate_remote(root: &Path, repository: &str) -> Result<(), String> {
    let remote = git(root, ["remote", "get-url", "--push", "origin"])?;
    let fetch_remote = git(root, ["remote", "get-url", "origin"])?;
    let matches = |remote: &str| {
        let remote = remote.trim_end_matches(['\n', '\r', '/']);
        let name = remote
            .strip_prefix("https://github.com/")
            .or_else(|| remote.strip_prefix("git@github.com:"))
            .or_else(|| remote.strip_prefix("ssh://git@github.com/"));
        name.is_some_and(|name| {
            name.strip_suffix(".git")
                .unwrap_or(name)
                .eq_ignore_ascii_case(repository)
        })
    };
    if matches(&remote) && matches(&fetch_remote) {
        Ok(())
    } else {
        Err("The local checkout's origin must match the room's GitHub repository.".into())
    }
}

fn push(root: &Path, reference: &str, commit: &str, expected: &str) -> Result<(), String> {
    if !oid(commit)
        || (!expected.is_empty()
            && (!oid(expected)
                || git(root, ["merge-base", "--is-ancestor", expected, commit]).is_err()))
    {
        return Err("A room branch update must advance its currently accepted Git history.".into());
    }
    git(
        root,
        [
            "push",
            "--porcelain",
            &format!("--force-with-lease={reference}:{expected}"),
            "origin",
            &format!("{commit}:{reference}"),
        ],
    )?;
    Ok(())
}

fn remote_tip(root: &Path, reference: &str) -> Result<Option<String>, String> {
    let output = git(root, ["ls-remote", "--refs", "origin", reference])?;
    Ok(output.lines().find_map(|line| {
        let (revision, name) = line.split_once('\t')?;
        (name == reference && oid(revision)).then(|| revision.to_owned())
    }))
}

fn fetch(root: &Path, reference: &str, expected: &str) -> Result<(), String> {
    git(
        root,
        [
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "origin",
            reference,
        ],
    )?;
    revision(root, expected)?;
    if remote_tip(root, reference)?.as_deref() == Some(expected) {
        Ok(())
    } else {
        Err("The published Git branch moved. Waiting for the room's latest revision.".into())
    }
}

pub(super) fn publish(assignment: &Assignment, base: &str) -> Result<Value, String> {
    let reference = branch_ref(&assignment.checkout, &assignment.branch)?;
    if git(&assignment.checkout, ["symbolic-ref", "-q", "HEAD"])?.trim() != reference {
        return Err(
            "Commit the selected changes on the assigned room branch before publishing.".into(),
        );
    }
    let tip = revision(&assignment.checkout, "HEAD")?;
    git(
        &assignment.checkout,
        ["merge-base", "--is-ancestor", base, &tip],
    )?;
    if tip == base {
        return Err("The room branch has no new commits.".into());
    }
    let previous = remote_tip(&assignment.checkout, &reference)?.unwrap_or_default();
    if !previous.is_empty() && previous != tip {
        git(
            &assignment.checkout,
            [
                "fetch",
                "--no-tags",
                "--no-write-fetch-head",
                "origin",
                &reference,
            ],
        )?;
    }
    push(&assignment.checkout, &reference, &tip, &previous)?;
    Ok(json!({"type":"publish_change","branch":assignment.branch,"base":base,"tip":tip}))
}

pub(super) fn integrate_remote(
    assignment: &Assignment,
    state: &Collaboration,
) -> Result<Value, String> {
    let shared = branch_ref(&assignment.root, &assignment.shared)?;
    let remote =
        remote_tip(&assignment.root, &shared)?.ok_or("The shared room branch is unavailable.")?;
    fetch(&assignment.root, &shared, &remote)?;
    if git(
        &assignment.root,
        ["merge-base", "--is-ancestor", &state.accepted, &remote],
    )
    .is_err()
    {
        return Err("The shared Git branch no longer includes the accepted room revision.".into());
    }
    let receipt_key = key(&assignment.room, &assignment.account);
    if let Some(receipt) = read::<IntegrationReceipt>(INTEGRATION, &receipt_key)
        && receipt.batch == *state
        && receipt.can_resume(&assignment.root, &remote)
    {
        return receipt.publish(&assignment.root, &shared, &remote);
    }
    let mut tips = Vec::new();
    for change in &state.changes {
        let reference = branch_ref(&assignment.root, &change.branch)?;
        fetch(&assignment.root, &reference, &change.tip)?;
        tips.push(change.tip.clone());
    }
    let tested = tested_candidate(&assignment.root, &remote, &tips, &assignment.checks)?;
    let receipt = IntegrationReceipt {
        batch: state.clone(),
        remote: remote.clone(),
        tested,
    };
    save(INTEGRATION, &receipt_key, &receipt)?;
    receipt.publish(&assignment.root, &shared, &remote)
}

#[derive(Deserialize, Serialize)]
struct IntegrationReceipt {
    batch: Collaboration,
    remote: String,
    tested: String,
}

impl IntegrationReceipt {
    fn can_resume(&self, root: &Path, remote: &str) -> bool {
        remote == self.tested || remote == self.remote && revision(root, &self.tested).is_ok()
    }

    fn publish(&self, root: &Path, reference: &str, remote: &str) -> Result<Value, String> {
        if self.tested != remote {
            push(root, reference, &self.tested, remote)?;
        }
        let included: Vec<_> = self
            .batch
            .changes
            .iter()
            .map(|change| &change.tip)
            .collect();
        Ok(
            json!({"type":"accept_changes","base":self.batch.accepted,"tip":self.tested,"included":included}),
        )
    }
}

#[derive(Default)]
struct IntegrationRetry {
    batch: Option<Collaboration>,
    attempts: u32,
    ready_at: f64,
}

impl IntegrationRetry {
    fn begin(&mut self, now: f64, batch: &Collaboration) -> bool {
        if self.batch.as_ref() != Some(batch) {
            self.batch = Some(batch.clone());
            self.attempts = 0;
            self.ready_at = 0.;
        }
        now >= self.ready_at
    }

    fn finished(&mut self, now: f64) {
        self.ready_at = now + f64::from(2 << self.attempts.min(5));
        self.attempts = self.attempts.saturating_add(1);
    }
}

#[derive(Default)]
pub(super) struct Worktree {
    pub assignment: Option<Assignment>,
    pub state: Option<Collaboration>,
    pub status: String,
    pub deferred: Option<String>,
    pub accepting: bool,
    pub(crate) last_applied: Option<String>,
    integration: IntegrationRetry,
}

impl Worktree {
    pub fn begin_integration(&mut self, now: f64, batch: &Collaboration) -> bool {
        self.integration.begin(now, batch)
    }

    pub fn integration_finished(&mut self, now: f64) {
        self.integration.finished(now);
    }

    pub fn available(&self) -> Option<&str> {
        self.assignment.as_ref()?;
        let accepted = self.state.as_ref()?.accepted.as_str();
        (self.last_applied.as_deref() != Some(accepted)
            && self.deferred.as_deref() != Some(accepted))
        .then_some(accepted)
    }

    pub fn set_auto_accept(&mut self, value: bool) -> Result<(), String> {
        let assignment = self
            .assignment
            .as_mut()
            .ok_or("Assign this room's worktree first.")?;
        let prior = std::mem::replace(&mut assignment.auto_accept, value);
        if let Err(error) = assignment.persist() {
            assignment.auto_accept = prior;
            return Err(error);
        }
        if value {
            self.deferred = None;
        }
        Ok(())
    }

    pub fn disconnect(&mut self) {
        if let Some(assignment) = &self.assignment {
            let _ = assignment.status(json!({"active":false}));
        }
        *self = Self::default();
    }

    pub fn save_status(&self) {
        if let Some(assignment) = &self.assignment {
            let _ = assignment.status(json!({"active":true,"room":assignment.room,"branch":assignment.branch,
                "shared_branch":assignment.shared,"collaboration":self.state,"pending_update":self.available(),
                "automatic_acceptance":assignment.auto_accept,"message":self.status}));
        }
    }

    pub fn next_update(&self, agent_active: bool) -> Option<&str> {
        let assignment = self.assignment.as_ref()?;
        if agent_active || !(assignment.auto_accept || self.accepting) {
            return None;
        }
        self.available()
    }
}

pub(super) fn apply_remote(assignment: &Assignment, commit: &str) -> Result<Update, String> {
    let reference = branch_ref(&assignment.root, &assignment.shared)?;
    if revision(&assignment.checkout, commit).is_err() {
        fetch(&assignment.checkout, &reference, commit)?;
    }
    apply_update(&assignment.checkout, &assignment.branch, commit)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Update {
    Applied,
    Current,
    Pending,
}

fn git(root: &Path, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<String, String> {
    let result = Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if result.status.success() {
        String::from_utf8(result.stdout).map_err(|error| error.to_string())
    } else {
        let detail = String::from_utf8_lossy(&result.stderr)
            .trim()
            .chars()
            .take(500)
            .collect::<String>();
        Err(if detail.is_empty() {
            "Git rejected the room update.".into()
        } else {
            detail
        })
    }
}

pub(super) fn revision(root: &Path, name: &str) -> Result<String, String> {
    git(
        root,
        [
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{name}^{{commit}}"),
        ],
    )
    .map(|value| value.trim().into())
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

fn branch_ref(root: &Path, name: &str) -> Result<String, String> {
    if name.starts_with('-') || name.len() > 200 {
        return Err("The room branch name is invalid.".into());
    }
    let reference = format!("refs/heads/{name}");
    git(root, ["check-ref-format", &reference])?;
    Ok(reference)
}

pub(super) fn create_worktree(
    root: &Path,
    checkout: &Path,
    branch: &str,
    base: &str,
) -> Result<(), String> {
    branch_ref(root, branch)?;
    if !oid(base) || checkout.exists() {
        return Err("Choose an unused room worktree and a pinned base commit.".into());
    }
    git(
        root,
        [
            OsStr::new("worktree"),
            OsStr::new("add"),
            OsStr::new("-b"),
            OsStr::new(branch),
            OsStr::new("--"),
            checkout.as_os_str(),
            OsStr::new(base),
        ],
    )?;
    Ok(())
}

struct Candidate<'a> {
    root: &'a Path,
    directory: tempfile::TempDir,
    checkout: PathBuf,
}

impl<'a> Candidate<'a> {
    fn new(root: &'a Path, base: &str) -> Result<Self, String> {
        let directory = tempfile::Builder::new()
            .prefix("repo-city-candidate-")
            .tempdir()
            .map_err(|error| error.to_string())?;
        let checkout = directory.path().join("checkout");
        git(
            root,
            [
                OsStr::new("worktree"),
                OsStr::new("add"),
                OsStr::new("--detach"),
                OsStr::new("--"),
                checkout.as_os_str(),
                OsStr::new(base),
            ],
        )?;
        Ok(Self {
            root,
            directory,
            checkout,
        })
    }
}

impl Drop for Candidate<'_> {
    fn drop(&mut self) {
        if self.checkout.parent() == Some(self.directory.path()) {
            let _ = git(
                self.root,
                [
                    OsStr::new("worktree"),
                    OsStr::new("remove"),
                    OsStr::new("--force"),
                    OsStr::new("--"),
                    self.checkout.as_os_str(),
                ],
            );
        }
    }
}

pub(super) fn integrate(
    root: &Path,
    shared: &str,
    expected: &str,
    changes: &[String],
    checks: &[String],
) -> Result<String, String> {
    let branch = branch_ref(root, shared)?;
    // The shared ref is never checked out. Advancing it must not change files in an inspected worktree.
    let worktrees = git(root, ["worktree", "list", "--porcelain"])?;
    if worktrees
        .lines()
        .any(|line| line.strip_prefix("branch ") == Some(branch.as_str()))
    {
        return Err(
            "The shared room branch is checked out. Use an assigned working branch.".into(),
        );
    }
    if revision(root, &branch)? != expected {
        return Err("The shared branch moved. Rebuild the integration candidate.".into());
    }
    let tested = tested_candidate(root, expected, changes, checks)?;
    git(root, ["update-ref", &branch, &tested, expected]).map_err(|_| {
        "The shared branch moved. Rebuild and recheck the integration candidate.".to_owned()
    })?;
    Ok(tested)
}

fn tested_candidate(
    root: &Path,
    expected: &str,
    changes: &[String],
    checks: &[String],
) -> Result<String, String> {
    if !oid(expected) || changes.is_empty() || changes.iter().any(|change| !oid(change)) {
        return Err("A room integration needs a pinned base and published commits.".into());
    }
    let (executable, arguments) = checks
        .split_first()
        .ok_or("Configure the room's verification command first.")?;
    let candidate = Candidate::new(root, expected)?;
    for tip in changes {
        git(&candidate.checkout, ["merge", "--no-edit", "--", tip])?;
    }
    let tested = revision(&candidate.checkout, "HEAD")?;
    super::check_runner::check(&candidate.checkout, executable, arguments)?;
    if revision(&candidate.checkout, "HEAD")? != tested
        || !git(
            &candidate.checkout,
            ["diff-index", "--name-only", "HEAD", "--"],
        )?
        .is_empty()
    {
        return Err("The integration candidate did not pass its configured checks.".into());
    }
    Ok(tested)
}

fn clean(root: &Path) -> Result<bool, String> {
    git(
        root,
        ["status", "--porcelain=v1", "--untracked-files=normal"],
    )
    .map(|output| output.is_empty())
}

pub(super) fn apply_update(
    root: &Path,
    own_branch: &str,
    accepted: &str,
) -> Result<Update, String> {
    let branch = branch_ref(root, own_branch)?;
    if !oid(accepted) {
        return Err("Invalid accepted room revision.".into());
    }
    if git(root, ["symbolic-ref", "-q", "HEAD"])?.trim() != branch {
        return Err("Open this room's assigned working branch before applying the update.".into());
    }
    let head = revision(root, "HEAD")?;
    if git(root, ["merge-base", "--is-ancestor", accepted, &head]).is_ok() {
        return Ok(Update::Current);
    }
    if !clean(root)? {
        return Ok(Update::Pending);
    }
    let candidate = Candidate::new(root, &head)?;
    if git(&candidate.checkout, ["merge", "--no-edit", "--", accepted]).is_err() {
        return Ok(Update::Pending);
    }
    let combined = revision(&candidate.checkout, "HEAD")?;
    if revision(root, "HEAD")? != head
        || git(root, ["symbolic-ref", "-q", "HEAD"])?.trim() != branch
        || !clean(root)?
    {
        return Ok(Update::Pending);
    }
    git(root, ["merge", "--ff-only", "--", &combined])?;
    Ok(Update::Applied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_integration_reply_retries_the_same_batch_and_a_new_batch_starts_immediately() {
        let mut retry = IntegrationRetry::default();
        let mut batch = Collaboration {
            branch: "shared".into(),
            accepted: "a".repeat(40),
            changes: Vec::new(),
        };
        assert!(retry.begin(0., &batch));
        retry.finished(5.);
        assert!(!retry.begin(6., &batch));
        assert!(retry.begin(7., &batch));
        retry.finished(8.);
        assert!(!retry.begin(11., &batch));
        batch.accepted = "b".repeat(40);
        assert!(retry.begin(11., &batch));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn verified_candidate_advances_shared_ref_and_worktree_waits_until_clean() {
        let fixture = tempfile::tempdir().unwrap();
        let origin = fixture.path().join("repository");
        std::fs::create_dir(&origin).unwrap();
        git(&origin, ["init", "-q"]).unwrap();
        git(&origin, ["config", "user.name", "Repo City Test"]).unwrap();
        git(&origin, ["config", "user.email", "test@example.invalid"]).unwrap();
        std::fs::write(origin.join("baseline"), "base").unwrap();
        git(&origin, ["add", "baseline"]).unwrap();
        git(&origin, ["commit", "-qm", "Initial"]).unwrap();
        let base = revision(&origin, "HEAD").unwrap();
        git(&origin, ["branch", "shared", base.as_str()]).unwrap();
        let alice = fixture.path().join("alice");
        let bob = fixture.path().join("bob");
        create_worktree(&origin, &alice, "alice", &base).unwrap();
        create_worktree(&origin, &bob, "bob", &base).unwrap();
        std::fs::write(alice.join("feature"), "change").unwrap();
        git(&alice, ["add", "feature"]).unwrap();
        git(&alice, ["commit", "-qm", "Agent change"]).unwrap();
        let tip = revision(&alice, "HEAD").unwrap();

        let failed = integrate(&origin, "shared", &base, &[tip.clone()], &["false".into()]);
        assert!(failed.is_err());
        assert_eq!(revision(&origin, "refs/heads/shared").unwrap(), base);
        #[cfg(target_os = "macos")]
        {
            let private = fixture.path().join("outside-candidate");
            std::fs::write(&private, "private fixture").unwrap();
            let checks = ["test".into(), "-r".into(), private.to_str().unwrap().into()];
            assert!(integrate(&origin, "shared", &base, &[tip.clone()], &checks).is_err());
            assert_eq!(revision(&origin, "refs/heads/shared").unwrap(), base);
        }
        let accepted = integrate(
            &origin,
            "shared",
            &base,
            &[tip],
            &["test".into(), "-f".into(), "feature".into()],
        )
        .unwrap();
        assert_eq!(revision(&origin, "refs/heads/shared").unwrap(), accepted);
        assert_eq!(revision(&origin, "HEAD").unwrap(), base);

        std::fs::write(bob.join("local"), "unsaved").unwrap();
        assert_eq!(
            apply_update(&bob, "bob", &accepted).unwrap(),
            Update::Pending
        );
        assert_eq!(
            std::fs::read_to_string(bob.join("local")).unwrap(),
            "unsaved"
        );
        std::fs::remove_file(bob.join("local")).unwrap();
        assert_eq!(
            apply_update(&bob, "bob", &accepted).unwrap(),
            Update::Applied
        );
        assert_eq!(
            std::fs::read_to_string(bob.join("feature")).unwrap(),
            "change"
        );
    }
}
