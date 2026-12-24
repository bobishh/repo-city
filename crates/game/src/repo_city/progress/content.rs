//! Saved read credit belongs to exact bytes, not a worktree's stable revision label.
use super::*;
use std::{borrow::Cow, collections::HashMap, ops::Range};

#[derive(Serialize, Deserialize)]
pub(super) struct StoredMark {
    #[serde(flatten)]
    pub(super) mark: Mark,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<ReadSource>,
}

#[derive(Serialize, Deserialize)]
struct ReadSource {
    blob: String,
    // Only the read interval is stored. No unobserved file contents are persisted.
    lines: Vec<String>,
}

impl Mark {
    fn interval(&self) -> Option<(&str, bool, Range<usize>, usize)> {
        match self {
            Self::Reveal {
                path,
                before,
                start,
                end,
                rows,
                ..
            } => Some((path, *before, *start..*end, *rows)),
            Self::ReadDocument(document) => Some((
                &document.path,
                document.before,
                0..document.rows,
                document.rows,
            )),
            _ => None,
        }
    }

    fn read_blob(&self) -> Option<&str> {
        match self {
            Self::Reveal { blob, .. } => blob.as_deref(),
            Self::ReadDocument(document) => Some(&document.blob),
            _ => None,
        }
    }
}

pub(super) fn blob(file: &repo_world::File, before: bool) -> Option<&repo_world::Blob> {
    if before {
        file.before.as_ref()
    } else {
        file.after.as_ref()
    }
}

pub(super) fn loaded_source<'a>(
    explorer: &'a Explorer,
    file: &repo_world::File,
    before: bool,
) -> Option<&'a str> {
    let (path, side, id) = explorer.source_blob.as_ref()?;
    (path == &file.path && *side == before && id == &blob(file, before)?.id)
        .then_some(&explorer.original)
}

type SourceLines<'a> = HashMap<(usize, bool), Option<Vec<Cow<'a, str>>>>;

pub(super) enum Reveal {
    Exact(Range<usize>, usize),
    Changed(Vec<String>),
}

impl StoredMark {
    fn bind<'a>(
        mark: Mark,
        repo: &Repository,
        explorer: Option<&'a Explorer>,
        sources: &mut SourceLines<'a>,
    ) -> Self {
        let source = mark.interval().and_then(|(path, before, range, rows)| {
            let (index, file) = explorer
                .and_then(|view| Some((view.selected, repo.files.get(view.selected)?)))
                .filter(|(_, file)| file.path == path)
                .or_else(|| {
                    repo.files
                        .iter()
                        .enumerate()
                        .find(|(_, file)| file.path == path)
                })?;
            let blob = blob(file, before)?;
            if mark.read_blob()? != blob.id {
                return None;
            }
            let lines = sources
                .entry((index, before))
                .or_insert_with(|| {
                    if let Some(source) =
                        explorer.and_then(|view| loaded_source(view, file, before))
                    {
                        return Some(source.lines().map(Cow::Borrowed).collect());
                    }
                    repo.source(index, before).ok().map(|source| {
                        source
                            .lines()
                            .map(|line| Cow::Owned(line.to_owned()))
                            .collect()
                    })
                })
                .as_ref()?;
            if range.is_empty() || rows != lines.len() {
                return None;
            }
            Some(ReadSource {
                blob: blob.id.clone(),
                lines: lines
                    .get(range)?
                    .iter()
                    .map(|line| line.to_string())
                    .collect(),
            })
        });
        Self { mark, source }
    }

    pub(super) fn reveal(self, file: &repo_world::File, worktree: bool) -> Option<Reveal> {
        let (path, before, range, rows) = self.mark.interval()?;
        let blob = blob(file, before)?;
        if file.path != path || range.is_empty() || range.end > rows || rows > 1024 * 1024 {
            return None;
        }
        let Some(source) = self.source else {
            // Old immutable comparisons remain safe. A live label cannot prove old bytes.
            return (!worktree && self.mark.read_blob().is_none_or(|id| id == blob.id))
                .then_some(Reveal::Exact(range, rows));
        };
        if source.lines.len() != range.len()
            || self.mark.read_blob().is_some_and(|id| id != source.blob)
        {
            return None;
        }
        if source.blob == blob.id {
            return Some(Reveal::Exact(range, rows));
        }
        Some(Reveal::Changed(source.lines))
    }
}

pub(super) fn remap<'a, 'b>(
    previous: impl Iterator<Item = &'a str>,
    current: impl Iterator<Item = &'b str>,
) -> Vec<(Range<usize>, usize)> {
    let mut positions = HashMap::new();
    let mut rows = 0;
    for line in current {
        positions
            .entry(line)
            .and_modify(|position| *position = None)
            .or_insert(Some(rows));
        rows += 1;
    }
    let mut matches = previous
        .filter_map(|line| positions.get(line).copied().flatten())
        .collect::<Vec<_>>();
    matches.sort_unstable();
    matches.dedup();
    matches
        .into_iter()
        .map(|row| (row..row + 1, rows))
        .collect()
}

pub(super) fn bind_changes(
    repo: &Repository,
    explorer: Option<&Explorer>,
    changes: Vec<(String, bool)>,
) -> Vec<(String, bool)> {
    let mut sources = SourceLines::default();
    changes
        .into_iter()
        .filter_map(|(json, checked)| {
            let mark = serde_json::from_str(&json).ok()?;
            if let Mark::ReadDocument(document) = &mark
                && repo.files.iter().any(|file| {
                    document.matches(file)
                        && blob(file, document.before)
                            .is_some_and(|blob| blob.size > markdown_preview::PAGE_BYTES)
                })
            {
                // The immutable blob identifies a fully read document. Avoid storing a copy of it.
                return Some((
                    serde_json::to_string(&StoredMark { mark, source: None }).ok()?,
                    checked,
                ));
            }
            let stored = StoredMark::bind(mark, repo, explorer, &mut sources);
            // Queued credit cannot move to bytes that were not present when it was earned.
            if stored.mark.interval().is_some() && stored.source.is_none() {
                return None;
            }
            Some((serde_json::to_string(&stored).ok()?, checked))
        })
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn can_carry(json: &str) -> bool {
    let Ok(saved) = serde_json::from_str::<StoredMark>(json) else {
        return false;
    };
    if let Mark::ReadDocument(document) = &saved.mark
        && saved.source.is_none()
    {
        return !document.blob.is_empty() && document.rows > 0;
    }
    let Some((_, _, range, rows)) = saved.mark.interval() else {
        return false;
    };
    let Some(source) = saved.source else {
        return false;
    };
    !source.blob.is_empty()
        && !range.is_empty()
        && range.end <= rows
        && rows <= 1024 * 1024
        && source.lines.len() == range.len()
        && source.lines.iter().map(String::len).sum::<usize>() <= 1024 * 1024
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reveals(saved: StoredMark, repo: &Repository, source: &str) -> Vec<(Range<usize>, usize)> {
        match saved.reveal(&repo.files[0], repo.is_worktree()) {
            Some(Reveal::Exact(range, rows)) => vec![(range, rows)],
            Some(Reveal::Changed(lines)) => remap(lines.iter().map(String::as_str), source.lines()),
            None => Vec::new(),
        }
    }

    #[test]
    fn a_queued_document_cannot_certify_a_newer_blob_with_the_same_line_count() {
        let repo = Repository {
            root: "/unused".into(),
            revision: "worktree:head".into(),
            baseline: Some("head".into()),
            files: vec![repo_world::File {
                path: "guide.md".into(),
                before: None,
                after: Some(repo_world::Blob {
                    id: "new".into(),
                    size: 4,
                    mode: "100644".into(),
                }),
                change: Change::Modified,
                position: [0., 0.],
            }],
            districts: Vec::new(),
        };
        let mut sources = SourceLines::default();
        let mut explorer = Explorer::new(0);
        explorer.source_blob = Some(("guide.md".into(), false, "new".into()));
        explorer.original = "new".into();
        let queued = Mark::ReadDocument(markdown_preview::ReadDocument {
            path: "guide.md".into(),
            blob: "already-read-old-blob".into(),
            before: false,
            rows: 1,
        });
        assert!(
            StoredMark::bind(queued, &repo, Some(&explorer), &mut sources)
                .source
                .is_none()
        );
        for blob in [Some("already-read-old-blob".into()), None] {
            let queued = Mark::Reveal {
                path: "guide.md".into(),
                before: false,
                blob,
                start: 0,
                end: 1,
                rows: 1,
            };
            assert!(
                StoredMark::bind(queued, &repo, Some(&explorer), &mut sources)
                    .source
                    .is_none()
            );
        }
        let current = Mark::Reveal {
            path: "guide.md".into(),
            before: false,
            blob: Some("new".into()),
            start: 0,
            end: 1,
            rows: 1,
        };
        let stored = StoredMark::bind(current, &repo, Some(&explorer), &mut sources);
        assert_eq!(stored.source.unwrap().lines, ["new"]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn saved_worktree_credit_preserves_only_read_unchanged_bytes_after_an_edit() {
        use sha2::{Digest, Sha256};
        let root =
            std::env::temp_dir().join(format!("repo-city-read-content-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let original = "fn read_before() {}\nfn rewritten() {}\nfn unread() {}\n";
        let updated = "// inserted\nfn read_before() {}\nfn changed() {}\nfn unread() {}\n";
        let blob = |source: &str| repo_world::Blob {
            id: format!("worktree:{:x}", Sha256::digest(source.as_bytes())),
            size: source.len(),
            mode: "100644".into(),
        };
        std::fs::write(root.join("code.rs"), original).unwrap();
        let mut repo = Repository {
            root: root.clone(),
            revision: "worktree:head".into(),
            baseline: Some("head".into()),
            files: vec![repo_world::File {
                path: "code.rs".into(),
                before: None,
                after: Some(blob(original)),
                change: Change::Modified,
                position: [0., 0.],
            }],
            districts: Vec::new(),
        };
        let mark = Mark::Reveal {
            path: "code.rs".into(),
            before: false,
            blob: repo.files[0].after.as_ref().map(|blob| blob.id.clone()),
            start: 0,
            end: 2,
            rows: 3,
        };
        let changes = bind_changes(
            &repo,
            None,
            vec![(serde_json::to_string(&mark).unwrap(), true)],
        );
        let saved = || serde_json::from_str::<StoredMark>(&changes[0].0).unwrap();
        assert_eq!(
            saved().source.as_ref().unwrap().lines,
            ["fn read_before() {}", "fn rewritten() {}"]
        );
        assert_eq!(reveals(saved(), &repo, ""), [(0..2, 3)]);
        std::fs::write(root.join("code.rs"), updated).unwrap();
        repo.files[0].after = Some(blob(updated));
        assert_eq!(
            reveals(saved(), &repo, &repo.source(0, false).unwrap()),
            [(1..2, 4)]
        );
        std::fs::remove_file(root.join("code.rs")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn unchanged_unique_lines_survive_insertions_but_rewrites_and_duplicates_do_not() {
        assert_eq!(
            remap(
                ["fn original() {", "    do_work();", "}"].into_iter(),
                [
                    "// inserted",
                    "fn original() {",
                    "    changed_work();",
                    "}",
                    "}"
                ]
                .into_iter(),
            ),
            [(1..2, 5)]
        );
    }

    #[test]
    fn carried_intervals_share_an_index_and_merge_only_unique_unchanged_rows() {
        let current = [
            "inserted",
            "read A",
            "duplicate",
            "rewritten",
            "read B",
            "duplicate",
            "read C",
        ];
        let intervals = [
            vec!["read A".into(), "duplicate".into(), "old middle".into()],
            vec!["read B".into(), "read A".into(), "read C".into()],
        ];
        assert_eq!(
            remap(
                intervals.iter().flatten().map(String::as_str),
                current.into_iter()
            ),
            [(1..2, 7), (4..5, 7), (6..7, 7)]
        );
    }

    #[test]
    fn saved_envelope_round_trips_and_legacy_marks_remain_parseable() {
        let saved = r#"{"reveal":{"path":"code.rs","before":false,"start":0,"end":1,"rows":1},"source":{"blob":"blob","lines":["fn code() {}"]}}"#;
        let stored: StoredMark = serde_json::from_str(saved).unwrap();
        assert_eq!(stored.source.as_ref().unwrap().blob, "blob");
        let restored: StoredMark =
            serde_json::from_str(&serde_json::to_string(&stored).unwrap()).unwrap();
        assert_eq!(restored.source.unwrap().lines, ["fn code() {}"]);
        let legacy: StoredMark = serde_json::from_str(r#"{"reviewed":"code.rs"}"#).unwrap();
        assert!(matches!(legacy.mark, Mark::Reviewed(path) if path == "code.rs"));
    }

    #[test]
    fn stored_reveal_restores_only_its_side_and_exact_blob_without_loading_source() {
        let file = repo_world::File {
            path: "code.rs".into(),
            before: Some(repo_world::Blob {
                id: "old".into(),
                size: 4,
                mode: "100644".into(),
            }),
            after: Some(repo_world::Blob {
                id: "new".into(),
                size: 4,
                mode: "100644".into(),
            }),
            change: Change::Modified,
            position: [0., 0.],
        };
        let repo = Repository {
            root: "/unused".into(),
            revision: "worktree:head".into(),
            baseline: Some("head".into()),
            files: vec![file],
            districts: Vec::new(),
        };
        let mut stored = StoredMark {
            mark: Mark::Reveal {
                path: "code.rs".into(),
                before: false,
                blob: None,
                start: 0,
                end: 1,
                rows: 1,
            },
            source: Some(ReadSource {
                blob: "new".into(),
                lines: vec!["new".into()],
            }),
        };
        let copy = |stored: &StoredMark| {
            serde_json::from_str(&serde_json::to_string(stored).unwrap()).unwrap()
        };
        assert_eq!(reveals(copy(&stored), &repo, ""), [(0..1, 1)]);
        stored.source.as_mut().unwrap().blob = "previous".into();
        assert!(reveals(copy(&stored), &repo, "rewritten").is_empty());
        assert_eq!(reveals(copy(&stored), &repo, "inserted\nnew"), [(1..2, 2)]);
        stored.mark = Mark::ReadDocument(markdown_preview::ReadDocument {
            path: "code.rs".into(),
            blob: "previous".into(),
            before: false,
            rows: 1,
        });
        assert_eq!(reveals(copy(&stored), &repo, "inserted\nnew"), [(1..2, 2)]);
        stored.source.as_mut().unwrap().lines.clear();
        assert!(reveals(stored, &repo, "inserted\nnew").is_empty());
    }
}
