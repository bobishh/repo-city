//! Source and revision choices for the native repository selector.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::native_github::{self, Job, Target};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Choice {
    pub value: String,
    pub label: String,
}

impl Choice {
    fn new(value: &str, label: &str) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }

    fn pull(target: Target) -> Self {
        Self {
            value: target.url(),
            label: target.label(),
        }
    }
}

#[derive(Default)]
enum Load {
    #[default]
    Idle,
    Pending(Job<Vec<Choice>>),
    Ready(Vec<Choice>),
    Failed(String),
}

impl Load {
    fn advance(&mut self) {
        if let Self::Pending(job) = self
            && let Some(result) = job.take()
        {
            *self = match result {
                Ok(items) => Self::Ready(items),
                Err(error) => Self::Failed(error),
            };
        }
    }

    fn results(&self, input: &str, empty: &str) -> (Vec<Choice>, String) {
        match self {
            Self::Idle => (vec![], String::new()),
            Self::Pending(_) => (vec![], "Loading choices…".into()),
            Self::Failed(error) => (vec![], error.clone()),
            Self::Ready(items) => {
                let matches = matching(items, input);
                let message = if matches.is_empty() {
                    empty.into()
                } else {
                    String::new()
                };
                (matches, message)
            }
        }
    }
}

fn matching(items: &[Choice], input: &str) -> Vec<Choice> {
    let input = input.to_lowercase();
    items
        .iter()
        .filter(|item| {
            let label = item.label.to_lowercase();
            let value = item.value.to_lowercase();
            input
                .split_whitespace()
                .all(|term| label.contains(term) || value.contains(term))
        })
        .take(30)
        .cloned()
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Local(PathBuf),
    GitHub(Target),
}

impl Source {
    pub fn label(&self) -> String {
        match self {
            Self::Local(path) => path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into(),
            Self::GitHub(target) => target.label(),
        }
    }

    fn default_choice(&self) -> Choice {
        match self {
            Self::Local(_) => Choice::new("WORKTREE", "Live worktree"),
            Self::GitHub(_) => Choice::new("", "Default branch"),
        }
    }
}

#[derive(Default)]
pub(super) struct Picker {
    pub source: Option<Source>,
    pub base: Choice,
    pub editing_base: bool,
    pub selected: Choice,
    pub rows: Vec<Choice>,
    pub active: Option<usize>,
    input: String,
    library: Load,
    pull_requests: Load,
    revisions: Load,
    history: Load,
    input_since: Option<Instant>,
    origin: Option<Job<Option<Target>>>,
    pull_target: Option<Target>,
}

impl Picker {
    pub fn sample_library(&mut self) {
        self.library = Load::Ready(vec![
            Choice::new("example/repo-city", "example/repo-city"),
            Choice::new("example/demo", "example/demo | Star | Привет, Ёж!"),
        ]);
    }

    pub fn set_source(
        &mut self,
        source: Option<Source>,
        current: Option<&str>,
        base: Option<&str>,
        token: Option<String>,
    ) {
        self.editing_base = false;
        let (source, selected) = match source {
            Some(Source::GitHub(target)) if target.is_pull() => (
                Some(Source::GitHub(target.repository())),
                Choice::pull(target),
            ),
            Some(source) => {
                let default = source.default_choice();
                let selected = match current {
                    Some(value) if value != default.value => Self::reference(value),
                    _ => default,
                };
                (Some(source), selected)
            }
            None => (None, Choice::default()),
        };
        self.selected = selected;
        self.source = source;
        self.base = base
            .filter(|_| self.can_compare())
            .map_or_else(Choice::default, Self::reference);
        self.revisions = Load::Idle;
        self.pull_requests = Load::Idle;
        self.pull_target = None;
        self.origin = None;
        self.reset_rows();
        match &self.source {
            Some(Source::Local(path)) => {
                self.origin = Some(native_github::checkout_origin(path.clone()));
                let path = path.clone();
                self.revisions = Load::Pending(Job::spawn(move || {
                    repo_world::local_revisions(&path).map(|refs| {
                        refs.into_iter()
                            .map(|(value, label)| Choice { value, label })
                            .collect()
                    })
                }));
            }
            Some(Source::GitHub(target)) => {
                self.pull_target = Some(target.clone());
            }
            None => (),
        }
        self.load_remote_choices(token);
    }

    pub fn reset_rows(&mut self) {
        self.rows.clear();
        self.active = None;
        self.input.clear();
        self.input_since = None;
        self.history = Load::Idle;
    }

    pub fn load_library(&mut self, login: &str, token: String) {
        if matches!(self.library, Load::Idle | Load::Failed(_)) {
            self.library = Load::Pending(native_github::library(login.to_owned(), token));
        }
    }

    pub fn load_remote_choices(&mut self, token: Option<String>) {
        if let Some(Source::GitHub(target)) = &self.source
            && matches!(self.revisions, Load::Idle | Load::Failed(_))
        {
            self.revisions = Load::Pending(native_github::revisions(target.clone(), token.clone()));
        }
        if let Some(target) = &self.pull_target
            && matches!(self.pull_requests, Load::Idle | Load::Failed(_))
        {
            self.pull_requests = Load::Pending(native_github::pull_requests(target.clone(), token));
        }
    }

    pub fn pull(&self) -> Option<Target> {
        Target::parse(&self.selected.value)
            .ok()
            .filter(Target::is_pull)
    }

    pub fn can_compare(&self) -> bool {
        self.source.is_some() && self.selected.value != "WORKTREE" && self.pull().is_none()
    }

    pub fn can_sign_in(&self) -> bool {
        !matches!(self.source, Some(Source::Local(_))) || self.pull_target.is_some()
    }

    pub fn select(&mut self, choice: Choice) {
        if self.editing_base {
            self.base = choice;
            self.editing_base = false;
        } else {
            self.selected = choice;
            if !self.can_compare() {
                self.base = Choice::default();
            }
        }
        self.reset_rows();
    }

    fn reference(value: &str) -> Choice {
        let label = if value.len() >= 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            &value[..7]
        } else if value == "HEAD" {
            "Current checkout (HEAD)"
        } else {
            value
                .trim_start_matches("refs/heads/")
                .trim_start_matches("refs/tags/")
        };
        Choice::new(value, label)
    }

    pub fn typed_choice(&self, input: &str) -> Option<Choice> {
        let input = input.trim();
        if input.is_empty() {
            return None;
        }
        if let Some(choice) = self
            .rows
            .iter()
            .find(|row| row.value.eq_ignore_ascii_case(input))
        {
            return Some(choice.clone());
        }
        if !self.editing_base {
            if let Some(target) = Target::parse(input).ok().filter(Target::is_pull) {
                return Some(Choice::pull(target));
            }
            if let Some(number) = input.strip_prefix('#') {
                let number = number.parse::<u64>().ok().filter(|number| *number > 0)?;
                return self
                    .pull_target
                    .as_ref()
                    .map(|target| Choice::pull(target.with_pull(number)));
            }
        }
        if input.starts_with('#') || input.contains("://") {
            return None;
        }
        Some(Self::reference(input))
    }

    pub fn results(
        &mut self,
        input: &str,
        token: impl Fn() -> Option<String>,
    ) -> (Vec<Choice>, String) {
        if let Some(result) = self.origin.as_ref().and_then(Job::take) {
            self.origin = None;
            self.pull_target = result.ok().flatten();
            self.load_remote_choices(token());
        }
        self.library.advance();
        self.pull_requests.advance();
        self.revisions.advance();
        if self.input != input {
            self.input = input.to_owned();
            self.input_since = Some(Instant::now());
            self.history = Load::Idle;
            self.active = None;
        }

        let Some(source) = &self.source else {
            if input.trim_start().starts_with("https://") {
                return (vec![], String::new());
            }
            return self
                .library
                .results(input, "No matching GitHub repositories.");
        };
        let empty = input.trim().is_empty();
        let mut rows = Vec::new();
        if empty {
            rows.push(if self.editing_base {
                Choice::new("", "Previous commit")
            } else {
                source.default_choice()
            });
        }
        let (mut revisions, revision_status) = self.revisions.results(input, "");
        let (mut pulls, pull_status) = if self.editing_base {
            (vec![], String::new())
        } else {
            self.pull_requests.results(input, "")
        };
        if empty {
            pulls.truncate(6);
        }
        if matches!(source, Source::Local(_)) {
            for pull in &mut pulls {
                pull.label.push_str(" · GitHub");
            }
        }
        if empty {
            rows.extend(revisions.drain(..revisions.len().min(3)));
            rows.append(&mut pulls);
            rows.extend(revisions.into_iter().take(3));
        } else {
            rows.append(&mut revisions);
            rows.append(&mut pulls);
        }

        if let Source::GitHub(target) = source
            && input.trim().len() >= 3
            && !input.starts_with(['#', '/'])
            && !input.starts_with("refs/")
            && !input.contains("://")
            && rows.len() < 12
            && !matches!(self.revisions, Load::Pending(_))
        {
            if matches!(self.history, Load::Idle)
                && self
                    .input_since
                    .is_some_and(|since| since.elapsed() >= Duration::from_millis(360))
            {
                self.history = Load::Pending(native_github::search_commits(
                    target.clone(),
                    input.into(),
                    token(),
                ));
            }
            self.history.advance();
            if let Load::Ready(history) = &self.history {
                for item in history {
                    if !rows.iter().any(|row| row.value == item.value) {
                        rows.push(item.clone());
                    }
                }
            }
        }
        let status = if !revision_status.is_empty() {
            revision_status
        } else if !pull_status.is_empty() {
            pull_status
        } else if rows.is_empty() && matches!(self.history, Load::Pending(_)) {
            "Searching commits…".into()
        } else if rows.is_empty() {
            "No matching revisions.".into()
        } else {
            String::new()
        };
        (rows, status)
    }

    pub fn step(&mut self, down: bool) {
        let count = self.rows.len();
        if count == 0 {
            return;
        }
        self.active = Some(match (self.active, down) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(i), true) => (i + 1) % count,
            (Some(i), false) => (i + count - 1) % count,
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_matches_each_typed_word_without_leaking_stale_selection() {
        let mut picker = Picker {
            library: Load::Ready(vec![
                Choice {
                    value: "owner/city".into(),
                    label: "owner/city | Private".into(),
                },
                Choice {
                    value: "other/city".into(),
                    label: "other/city | Star".into(),
                },
            ]),
            ..Default::default()
        };
        let (rows, message) = picker.results("", || None);
        assert_eq!(rows.len(), 2);
        assert!(message.is_empty());
        picker.rows = rows;
        picker.step(true);
        assert_eq!(picker.active, Some(0));
        let (rows, _) = picker.results("CITY star", || None);
        assert_eq!(rows[0].value, "other/city");
        assert_eq!(rows.len(), 1);
        assert_eq!(picker.active, None);
        assert!(
            picker
                .results("https://github.com/owner/city/pull/3/files", || None)
                .0
                .is_empty()
        );
    }

    #[test]
    fn pending_and_unavailable_results_have_distinct_feedback() {
        let pending = Load::Pending(Job::spawn(|| Ok(vec![])));
        assert_eq!(pending.results("", "No matches").1, "Loading choices…");
        assert_eq!(
            Load::Failed("GitHub is unavailable.".into())
                .results("", "No matches")
                .1,
            "GitHub is unavailable."
        );
    }
}
