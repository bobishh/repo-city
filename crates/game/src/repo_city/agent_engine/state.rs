//! Public provider events projected into local dialogue and measured file activity.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Dialogue {
    pub thread: Option<String>,
    pub messages: Vec<Message>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Message {
    pub id: String,
    pub role: String,
    pub text: String,
}

#[derive(Clone)]
pub(crate) struct Presence {
    pub agent: String,
    pub item: String,
    pub path: String,
}

#[derive(Clone)]
pub(crate) struct FileActivity {
    pub serial: u64,
    pub path: String,
    pub line: usize,
}

#[derive(Default)]
pub(crate) struct Projection {
    pub dialogue: Dialogue,
    pub streaming_messages: HashSet<String>,
    pub turn: Option<String>,
    pub turn_result: Option<Result<(), String>>,
    pub presence: Vec<Presence>,
    pub activity: Option<FileActivity>,
    pub agents: HashMap<String, String>,
    pub assignments: HashMap<String, String>,
    pub child_input: HashSet<String>,
    pub child_events: HashSet<String>,
    pub completed_agents: HashSet<String>,
    pub agent_results: HashMap<String, String>,
    pub approvals: HashMap<String, String>,
    pub voice: Option<String>,
    pub status: String,
    pub timeline: super::activity::Timeline,
    pub edits: Option<EditEvents>,
}

/// Keep full provider edit events separate from the bounded activity display.
#[derive(Default)]
pub(crate) struct EditEvents {
    pending: HashMap<(String, String), BTreeSet<String>>,
    pub completed: BTreeSet<String>,
}

impl Projection {
    pub(crate) fn record_activity(
        &mut self,
        thread: &str,
        item: &str,
        details: super::activity::Details,
        phase: super::activity::Phase,
    ) {
        use super::activity::{Kind, Phase};
        if let Some(edits) = &mut self.edits {
            let key = (thread.to_owned(), item.to_owned());
            if details.kind == Kind::Edit || edits.pending.contains_key(&key) {
                let paths = edits.pending.entry(key.clone()).or_default();
                paths.extend(
                    details
                        .locations
                        .iter()
                        .map(|location| location.path.clone()),
                );
                if phase != Phase::Running {
                    if let Some(paths) = edits.pending.remove(&key)
                        && phase == Phase::Completed
                        && !details.failed
                    {
                        edits.completed.extend(paths);
                    }
                }
            }
        }
        self.timeline.record(thread, item, details, phase);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_engine::activity::{Details, Kind, Location, Phase};

    #[test]
    fn sparse_edit_completion_keeps_paths_beyond_the_activity_display_limit() {
        let mut projection = Projection {
            edits: Some(EditEvents::default()),
            ..Default::default()
        };
        let mut editing = Details::new(Kind::Edit, "Edit files");
        editing.locations = (0..24)
            .map(|index| Location {
                path: format!("{index}.rs"),
                line: 1,
            })
            .collect();
        projection.record_activity("worker", "edit", editing, Phase::Running);
        projection.record_activity(
            "worker",
            "edit",
            Details::new(Kind::Tool, "Edit complete"),
            Phase::Completed,
        );
        assert_eq!(projection.timeline.entries[0].details.locations.len(), 16);
        assert_eq!(projection.edits.as_ref().unwrap().completed.len(), 24);
    }
}

impl Dialogue {
    pub fn message(&mut self, id: &str, role: &str, text: &str, append: bool) {
        if text.is_empty() || (!append && text.trim().is_empty()) {
            return;
        }
        let position = self
            .messages
            .iter()
            .position(|message| message.id == id)
            .or_else(|| {
                if role != "user" || id.starts_with("user-awaiting-") {
                    return None;
                }
                self.messages.iter().rposition(|message| {
                    (message.id.starts_with("user-awaiting-")
                        || message.id.starts_with("user-sent-"))
                        && message.text == text
                })
            });
        if let Some(value) = position.map(|position| &mut self.messages[position]) {
            value.id = id.into();
            if append {
                // Bound a streamed item as well as the complete persisted conversation.
                let available = 64_000_usize.saturating_sub(value.text.len());
                value.text.extend(text.chars().take(available / 4));
            } else {
                value.text = text.chars().take(16_000).collect();
            }
        } else {
            self.messages.push(Message {
                id: id.into(),
                role: role.into(),
                text: text.chars().take(16_000).collect(),
            });
        }
        if self.messages.len() > 160 {
            self.messages.remove(0);
        }
    }
}
