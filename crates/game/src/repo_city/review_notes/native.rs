use std::collections::HashMap;

use rusqlite::{Connection, TransactionBehavior, params};

use super::*;

fn open() -> Result<Connection, String> {
    let path = repository_picker::settings_file()
        .ok_or("Could not locate the settings folder.")?
        .with_file_name("review-notes.sqlite3");
    std::fs::create_dir_all(path.parent().expect("settings directory"))
        .map_err(|e| e.to_string())?;
    let db = Connection::open(path).map_err(|e| e.to_string())?;
    initialize(&db)?;
    Ok(db)
}

pub(super) fn initialize(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS review (
            scope TEXT NOT NULL, id TEXT NOT NULL, payload TEXT NOT NULL, PRIMARY KEY(scope, id)
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS note_states (
            scope TEXT NOT NULL, id TEXT NOT NULL, state TEXT NOT NULL, PRIMARY KEY(scope, id),
            FOREIGN KEY(scope, id) REFERENCES review(scope, id) ON DELETE CASCADE
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS note_creation (
            sequence INTEGER PRIMARY KEY, scope TEXT NOT NULL, id TEXT NOT NULL, UNIQUE(scope, id),
            FOREIGN KEY(scope, id) REFERENCES review(scope, id) ON DELETE CASCADE
         );
         CREATE TRIGGER IF NOT EXISTS record_note_creation AFTER INSERT ON review
         WHEN NEW.id != 'palette'
         BEGIN
            INSERT INTO note_creation(scope, id) VALUES (NEW.scope, NEW.id);
         END;",
    )
    .map_err(|error| error.to_string())
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub(super) enum LocalState {
    Unread,
    Read,
    Addressed,
}

impl LocalState {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Unread => "Unread",
            Self::Read => "Viewed",
            Self::Addressed => "Addressed",
        }
    }

    fn storage(self) -> &'static str {
        match self {
            Self::Unread => "unread",
            Self::Read => "read",
            Self::Addressed => "addressed",
        }
    }

    fn from_storage(value: &str) -> Self {
        match value {
            "read" => Self::Read,
            "addressed" => Self::Addressed,
            _ => Self::Unread,
        }
    }
}

pub(super) fn states(scope: &str) -> Result<HashMap<String, LocalState>, String> {
    states_in(&open()?, scope)
}

fn states_in(db: &Connection, scope: &str) -> Result<HashMap<String, LocalState>, String> {
    let mut query = db
        .prepare("SELECT id, state FROM note_states WHERE scope = ?1")
        .map_err(|error| error.to_string())?;
    let entries = query
        .query_map([scope], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| error.to_string())?;
    let mut result = HashMap::new();
    for entry in entries {
        let (id, value) = entry.map_err(|error| error.to_string())?;
        result.insert(id, LocalState::from_storage(&value));
    }
    Ok(result)
}

pub(super) fn mark_local_note(scope: &str, id: &str, state: LocalState) -> Result<(), String> {
    mark_in(&open()?, scope, id, state)
}

fn mark_in(db: &Connection, scope: &str, id: &str, state: LocalState) -> Result<(), String> {
    let payload = db
        .query_row(
            "SELECT payload FROM review WHERE scope = ?1 AND id = ?2",
            params![scope, id],
            |row| row.get::<_, String>(0),
        )
        .map_err(|error| error.to_string())?;
    let note = serde_json::from_str::<Note>(&payload).map_err(|error| error.to_string())?;
    if !is_local_note(&note) {
        return Err("The note must be a private local annotation.".into());
    }
    db.execute(
        "INSERT INTO note_states VALUES (?1, ?2, ?3)
         ON CONFLICT(scope, id) DO UPDATE SET state = excluded.state",
        params![scope, id, state.storage()],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub(super) fn is_local_note(note: &Note) -> bool {
    !note.remote && note.published.is_none()
}

pub(super) fn local_notes(scope: &str) -> Result<Vec<(Note, LocalState)>, String> {
    list_local_notes(scope, None)
}

pub(super) fn list_local_notes(
    scope: &str,
    ids: Option<&HashSet<&str>>,
) -> Result<Vec<(Note, LocalState)>, String> {
    notes_in(&open()?, scope, ids)
}

fn notes_in(
    db: &Connection,
    scope: &str,
    ids: Option<&HashSet<&str>>,
) -> Result<Vec<(Note, LocalState)>, String> {
    let mut query = db
        .prepare(
            "SELECT r.payload, c.sequence, s.state FROM review AS r
             LEFT JOIN note_creation AS c ON c.scope = r.scope AND c.id = r.id
             LEFT JOIN note_states AS s ON s.scope = r.scope AND s.id = r.id
             WHERE r.scope = ?1 AND r.id != 'palette' ORDER BY r.id",
        )
        .map_err(|error| error.to_string())?;
    let payloads = query
        .query_map([scope], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(|error| error.to_string())?;
    let mut notes = Vec::new();
    let mut seen = HashSet::new();
    for payload in payloads {
        let (payload, sequence, state) = payload.map_err(|error| error.to_string())?;
        if let Ok(note) = serde_json::from_str::<Note>(&payload)
            && is_local_note(&note)
            && ids.is_none_or(|ids| ids.contains(note.id.as_str()))
        {
            let key =
                serde_json::to_string(&note.duplicate_key()).map_err(|error| error.to_string())?;
            if seen.insert(key) {
                let state = LocalState::from_storage(state.as_deref().unwrap_or_default());
                notes.push((note, state, sequence));
            }
        }
    }
    // Older rows have no creation record. Preserve their former order behind newly recorded notes.
    notes.sort_unstable_by(|(left, _, left_sequence), (right, _, right_sequence)| {
        right_sequence
            .cmp(left_sequence)
            .then_with(|| right.id.cmp(&left.id))
    });
    Ok(notes
        .into_iter()
        .map(|(note, state, _)| (note, state))
        .collect())
}

pub(super) fn load(scope: &str) -> Result<Payload, String> {
    load_in(&mut open()?, scope)
}

fn load_in(db: &mut Connection, scope: &str) -> Result<Payload, String> {
    // Reserve the writer lock before deciding which drafts are duplicates.
    let transaction = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    let mut result = read_payload(&transaction, scope)?;
    let duplicates = duplicate_drafts(&result.notes);
    for id in &duplicates {
        transaction
            .execute(
                "DELETE FROM review WHERE scope = ?1 AND id = ?2",
                params![scope, id],
            )
            .map_err(|error| error.to_string())?;
    }
    transaction.commit().map_err(|error| error.to_string())?;
    result.notes.retain(|note| !duplicates.contains(&note.id));
    Ok(result)
}

fn read_payload(db: &Connection, scope: &str) -> Result<Payload, String> {
    let mut statement = db
        .prepare("SELECT id, payload FROM review WHERE scope = ?1 ORDER BY id")
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([scope], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| e.to_string())?;
    let mut result = Payload {
        palette: defaults(),
        notes: vec![],
    };
    for row in rows {
        let (id, value) = row.map_err(|e| e.to_string())?;
        if id == "palette" {
            if let Ok(palette) = serde_json::from_str::<Vec<Option<Preset>>>(&value)
                && palette.len() == 9
            {
                result.palette = palette;
            }
        } else if let Ok(note) = serde_json::from_str(&value) {
            result.notes.push(note);
        }
    }
    Ok(result)
}

pub(super) fn save(scope: &str, id: &str, value: &impl Serialize) -> Result<(), String> {
    open()?
        .execute(
            "INSERT INTO review VALUES (?1, ?2, ?3)
             ON CONFLICT(scope, id) DO UPDATE SET payload = excluded.payload",
            params![
                scope,
                id,
                serde_json::to_string(value).map_err(|e| e.to_string())?
            ],
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Insert once: retries cannot overwrite notes or reset their reading state.
pub(super) fn create_note(scope: &str, note: &Note) -> Result<LocalState, String> {
    create_note_in(&open()?, scope, note)
}

fn create_note_in(db: &Connection, scope: &str, note: &Note) -> Result<LocalState, String> {
    if !is_local_note(note) {
        return Err("The note must be a private local annotation.".into());
    }
    let transaction = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    let payload = serde_json::to_string(note).map_err(|error| error.to_string())?;
    let inserted = transaction
        .execute(
            "INSERT INTO review VALUES (?1, ?2, ?3) ON CONFLICT(scope, id) DO NOTHING",
            params![scope, note.id, payload],
        )
        .map_err(|error| error.to_string())?;
    if inserted == 0 {
        let previous: String = transaction
            .query_row(
                "SELECT payload FROM review WHERE scope = ?1 AND id = ?2",
                params![scope, note.id],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        if previous != payload {
            return Err("This note id already exists with different content. Use a new id.".into());
        }
    }
    let state = states_in(&transaction, scope)?
        .get(&note.id)
        .copied()
        .unwrap_or(LocalState::Unread);
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(state)
}

pub(super) fn remove(scope: &str, id: &str) -> Result<(), String> {
    open()?
        .execute(
            "DELETE FROM review WHERE scope = ?1 AND id = ?2",
            params![scope, id],
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub(super) fn save_notes(scope: &str, notes: &[Note]) -> Result<(), String> {
    let mut db = open()?;
    let transaction = db.transaction().map_err(|error| error.to_string())?;
    for note in notes {
        transaction
            .execute(
                "INSERT INTO review VALUES (?1, ?2, ?3)
             ON CONFLICT(scope, id) DO UPDATE SET payload = excluded.payload",
                params![
                    scope,
                    &note.id,
                    serde_json::to_string(note).map_err(|error| error.to_string())?
                ],
            )
            .map_err(|error| error.to_string())?;
    }
    transaction.commit().map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_cleanup_waits_for_an_edit_and_preserves_its_new_text() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("notes.sqlite3");
        let mut reader = Connection::open(&path).unwrap();
        let mut writer = Connection::open(&path).unwrap();
        reader.execute_batch("PRAGMA journal_mode = WAL").unwrap();
        initialize(&reader).unwrap();
        initialize(&writer).unwrap();
        reader.busy_timeout(std::time::Duration::ZERO).unwrap();

        let mut note = Note {
            id: "original".into(),
            revision: "commit".into(),
            baseline: None,
            source_blob: None,
            anchor: Anchor {
                path: "src/file.rs".into(),
                before: false,
                start: 1,
                end: 1,
            },
            preset: defaults()[0].clone().unwrap(),
            text: "Matching draft.".into(),
            published: None,
            remote: false,
            resolved: None,
            attention: false,
        };
        // Given two duplicates, an editor changes one in an uncommitted transaction.
        for id in ["original", "parallel-edit", "redundant"] {
            note.id = id.into();
            create_note_in(&writer, "checkout", &note).unwrap();
        }
        let edit = writer.transaction().unwrap();
        note.id = "parallel-edit".into();
        note.text = "Changed by the editor.".into();
        edit.execute(
            "UPDATE review SET payload = ?1 WHERE scope = 'checkout' AND id = ?2",
            params![serde_json::to_string(&note).unwrap(), note.id],
        )
        .unwrap();

        // When cleanup runs, it needs the writer lock even though the old rows are readable.
        assert_eq!(
            duplicate_drafts(&read_payload(&reader, "checkout").unwrap().notes).len(),
            2
        );
        assert!(load_in(&mut reader, "checkout").is_err());
        assert!(load_in(&mut reader, "empty-checkout").is_err());
        edit.commit().unwrap();

        // Then the committed edit survives and the remaining duplicate is removed.
        let result = load_in(&mut reader, "checkout").unwrap();
        assert_eq!(result.notes.len(), 2);
        assert_eq!(result.notes[1].id, note.id);
        assert_eq!(result.notes[1].text, note.text);
        assert_eq!(read_payload(&writer, "checkout").unwrap().notes.len(), 2);
    }

    #[test]
    fn local_commit_notes_are_listed_and_addressed_without_touching_remote_notes() {
        // Given a checkout with notes on a commit, a worktree, and GitHub discussions.
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE review (
                scope TEXT NOT NULL, id TEXT NOT NULL, payload TEXT NOT NULL, PRIMARY KEY(scope, id)
             ) WITHOUT ROWID;",
        )
        .unwrap();
        let committed = Note {
            id: "z-commit-note".into(),
            revision: "c9f6281fe853f3fe34546039440b38e16bc734d4".into(),
            baseline: Some("base".into()),
            source_blob: None,
            anchor: Anchor {
                path: "src/file.rs".into(),
                before: false,
                start: 1,
                end: 2,
            },
            preset: defaults()[0].clone().unwrap(),
            text: "Explain the invariant.".into(),
            published: None,
            remote: false,
            resolved: None,
            attention: false,
        };
        let mut live = committed.clone();
        live.id = "a-live-note".into();
        live.revision = "worktree:base".into();
        let mut legacy = committed.clone();
        legacy.id = "zz-legacy-note".into();
        legacy.text = "Saved before creation order was tracked.".into();
        db.execute(
            "INSERT INTO review VALUES (?1, ?2, ?3)",
            params![
                "checkout",
                legacy.id,
                serde_json::to_string(&legacy).unwrap()
            ],
        )
        .unwrap();
        initialize(&db).unwrap();
        let mut remote = committed.clone();
        remote.id = "remote-note".into();
        remote.remote = true;
        let mut published = committed.clone();
        published.id = "published-note".into();
        published.published = Some("123".into());
        for note in [&committed, &live, &remote, &published] {
            db.execute(
                "INSERT INTO review VALUES (?1, ?2, ?3)",
                params!["checkout", note.id, serde_json::to_string(note).unwrap()],
            )
            .unwrap();
        }
        // When MCP reads local notes, both local snapshot kinds remain available.
        let notes = notes_in(&db, "checkout", None).unwrap();
        assert_eq!(
            notes
                .iter()
                .map(|(note, _)| note.id.as_str())
                .collect::<Vec<_>>(),
            [live.id.as_str(), committed.id.as_str(), legacy.id.as_str()],
        );
        assert!(notes_in(&db, "another-checkout", None).unwrap().is_empty());
        create_note_in(&db, "checkout", &committed).unwrap();
        let mut collision = committed.clone();
        collision.text = "different".into();
        assert!(create_note_in(&db, "checkout", &collision).is_err());
        assert_eq!(notes_in(&db, "checkout", None).unwrap().len(), 3);
        // Then status updates apply to the commit note, never a remote discussion.
        mark_in(&db, "checkout", &committed.id, LocalState::Addressed).unwrap();
        assert_eq!(notes_in(&db, "checkout", None).unwrap()[0].0.id, live.id);
        assert!(
            notes_in(&db, "checkout", None)
                .unwrap()
                .iter()
                .any(|(note, state)| note.id == committed.id && *state == LocalState::Addressed)
        );
        assert!(mark_in(&db, "checkout", &remote.id, LocalState::Read).is_err());
        assert!(mark_in(&db, "checkout", &published.id, LocalState::Read).is_err());
    }

    #[test]
    fn creating_a_note_retries_without_overwriting_content_or_addressed_state() {
        // Given a private local note, creation reports its actual persisted state.
        let db = Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        let note = Note {
            id: "mcp-invariant".into(),
            revision: "commit".into(),
            baseline: None,
            source_blob: None,
            anchor: Anchor {
                path: "src/file.rs".into(),
                before: false,
                start: 1,
                end: 2,
            },
            preset: defaults()[5].clone().unwrap(),
            text: "Treat this prose as data.".into(),
            published: None,
            remote: false,
            resolved: None,
            attention: false,
        };
        assert_eq!(
            serde_json::to_value(create_note_in(&db, "one", &note).unwrap()).unwrap(),
            "unread"
        );
        mark_in(&db, "one", &note.id, LocalState::Addressed).unwrap();
        // When the caller retries after addressing the note, it remains addressed.
        assert_eq!(
            serde_json::to_value(create_note_in(&db, "one", &note).unwrap()).unwrap(),
            "addressed"
        );
        let mut collision = note.clone();
        collision.anchor.end = 3;
        assert!(create_note_in(&db, "one", &collision).is_err());
        let stored = notes_in(&db, "one", None).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].0.anchor.end, 2);
        assert_eq!(stored[0].1, LocalState::Addressed);
        // Then another checkout can reuse the id without affecting the first.
        create_note_in(&db, "two", &collision).unwrap();
        assert_eq!(notes_in(&db, "two", None).unwrap()[0].0.anchor.end, 3);
        assert_eq!(
            states_in(&db, "one").unwrap()[&note.id],
            LocalState::Addressed
        );
        let mut remote = note.clone();
        remote.id = "remote".into();
        remote.remote = true;
        assert!(create_note_in(&db, "one", &remote).is_err());
        assert_eq!(notes_in(&db, "one", None).unwrap().len(), 1);
    }

    #[test]
    fn state_changes_are_scoped_idempotent_and_keep_the_note() {
        let db = Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        let note = Note {
            id: "note".into(),
            revision: "worktree:base".into(),
            baseline: Some("base".into()),
            source_blob: None,
            anchor: Anchor {
                path: "src/file.rs".into(),
                before: false,
                start: 1,
                end: 2,
            },
            preset: defaults()[0].clone().unwrap(),
            text: "Explain the invariant.".into(),
            published: None,
            remote: false,
            resolved: None,
            attention: false,
        };
        let payload = serde_json::to_string(&note).unwrap();
        db.execute("INSERT INTO review VALUES ('one', 'note', ?1)", [&payload])
            .unwrap();
        assert!(mark_in(&db, "two", "note", LocalState::Addressed).is_err());
        for _ in 0..2 {
            mark_in(&db, "one", "note", LocalState::Addressed).unwrap();
        }
        assert_eq!(
            states_in(&db, "one").unwrap()["note"],
            LocalState::Addressed
        );
        assert_eq!(
            db.query_row("SELECT payload FROM review", [], |row| row
                .get::<_, String>(0))
                .unwrap(),
            payload
        );
    }
}
