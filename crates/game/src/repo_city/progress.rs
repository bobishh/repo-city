//! Persists content-bound reveal ranges and comparison review marks.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::*;

mod content;
mod view;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mark {
    Reveal {
        path: String,
        before: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        blob: Option<String>,
        start: usize,
        end: usize,
        rows: usize,
    },
    Reviewed(String),
    Visited {
        path: String,
        diff: bool,
    },
    ReadDocument(markdown_preview::ReadDocument),
}

#[derive(Resource, Default)]
pub(super) struct Progress {
    scope: String,
    changes: Vec<(String, bool)>,
    visited: HashSet<usize>,
    visited_diffs: HashSet<usize>,
    file_cursor: Option<String>,
    total_diffs: usize,
    camera: view::Checkpoint,
    camera_world: Option<String>,
    #[cfg(target_arch = "wasm32")]
    carried_reveals: HashMap<(usize, bool), CarriedReveals>,
    #[cfg(not(target_arch = "wasm32"))]
    store: Option<std::sync::Mutex<sqlite::Store>>,
}

struct CarriedReveals {
    blob: String,
    lines: Vec<String>,
}

impl CarriedReveals {
    fn apply(
        self,
        file: &repo_world::File,
        index: usize,
        before: bool,
        source: &str,
        listing: &mut listing::Listing,
    ) -> bool {
        if content::blob(file, before).is_none_or(|blob| blob.id != self.blob) {
            return false;
        }
        let ranges = content::remap(self.lines.iter().map(String::as_str), source.lines());
        let matched = !ranges.is_empty();
        for (range, rows) in ranges {
            listing.reveal(index, before, file, range, rows);
        }
        matched
    }
}

impl Progress {
    pub(super) fn visited_counts(&self) -> (usize, usize, usize) {
        (
            self.visited.len(),
            self.visited_diffs.len(),
            self.total_diffs,
        )
    }

    pub(super) fn has_visited(&self, index: usize) -> bool {
        self.visited.contains(&index)
    }

    pub(super) fn has_visited_view(&self, index: usize, diff: bool) -> bool {
        if diff {
            self.visited_diffs.contains(&index)
        } else {
            self.has_visited(index)
        }
    }

    pub(super) fn file_cursor(&self) -> Option<&str> {
        self.file_cursor.as_deref()
    }

    pub(super) fn visit(&mut self, index: usize, file: &repo_world::File, diff: bool) {
        let new_file = self.visited.insert(index);
        let new_diff = diff && file.change != Change::Unchanged && self.visited_diffs.insert(index);
        if new_diff || new_file {
            self.mark(
                Mark::Visited {
                    path: file.path.clone(),
                    diff: new_diff,
                },
                true,
            );
        }
    }

    pub(super) fn exploration_label(&self, files: usize) -> String {
        let percentage = |count: usize, total: usize| count * 100 / total.max(1);
        let city = percentage(self.visited.len(), files);
        if self.total_diffs == 0 {
            format!("City explored {city}%")
        } else {
            let diff = percentage(self.visited_diffs.len(), self.total_diffs);
            format!("City explored {city}% · Diff explored {diff}%")
        }
    }
    pub(super) fn mark(&mut self, mark: Mark, checked: bool) {
        if let Ok(mark) = serde_json::to_string(&mark) {
            self.changes.push((mark, checked));
        }
    }

    fn load(&mut self, repo: &Repository) -> Vec<String> {
        let scope = comparison_scope(repo);
        if self.scope != scope {
            self.restore_file_cursor(&scope);
            self.scope = scope;
            self.camera = view::Checkpoint::default();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.read_native(&format!("{:?}", repo.root))
                .unwrap_or_else(|error| {
                    warn!("Could not load review progress: {error}");
                    vec![]
                })
        }
        #[cfg(target_arch = "wasm32")]
        {
            serde_json::from_str(&browser_marks()).unwrap_or_default()
        }
    }

    fn write(&mut self, changes: &[(String, bool)]) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let scope = self.scope.clone();
            self.native_store()?.write(&scope, changes)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let json = serde_json::to_string(changes).map_err(|error| error.to_string())?;
            browser_write(&self.scope, &json);
            Ok(())
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn read_native(&mut self, checkout: &str) -> Result<Vec<String>, String> {
        let scope = self.scope.clone();
        self.native_store()?.load(&scope, checkout)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn native_store(&mut self) -> Result<&mut sqlite::Store, String> {
        if self.store.is_none() {
            let path = repository_picker::settings_file()
                .ok_or("Could not locate the settings folder.")?
                .with_file_name("progress.sqlite3");
            std::fs::create_dir_all(path.parent().expect("settings directory"))
                .map_err(|error| error.to_string())?;
            self.store = Some(std::sync::Mutex::new(sqlite::Store::open(&path)?));
        }
        self.store
            .as_mut()
            .expect("progress store opened")
            .get_mut()
            .map_err(|error| error.to_string())
    }
}

pub(super) fn comparison_scope(repo: &Repository) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    return serde_json::to_string(&(format!("{:?}", repo.root), &repo.revision, &repo.baseline))
        .expect("comparison key contains only strings");
    #[cfg(target_arch = "wasm32")]
    {
        let _ = repo;
        browser_scope()
    }
}

pub(super) fn restore(
    repo: Res<Repo>,
    mut progress: ResMut<Progress>,
    mut explorer: ResMut<Explorer>,
    mut listing: ResMut<listing::Listing>,
) {
    if !repo.is_changed() {
        return;
    }
    #[cfg(target_arch = "wasm32")]
    progress.carried_reveals.clear();
    if repo.0.files.is_empty() {
        return;
    }
    progress.changes.clear();
    progress.visited.clear();
    progress.visited_diffs.clear();
    progress.total_diffs = repo
        .0
        .files
        .iter()
        .filter(|file| file.change != Change::Unchanged)
        .count();
    let paths: HashMap<_, _> = repo
        .0
        .files
        .iter()
        .enumerate()
        .map(|(index, file)| (file.path.as_str(), index))
        .collect();
    let mut carried = HashMap::<(usize, bool), CarriedReveals>::new();
    for entry in progress.load(&repo.0) {
        let Ok(entry) = serde_json::from_str::<content::StoredMark>(&entry) else {
            continue;
        };
        let (path, before) = match &entry.mark {
            Mark::Reveal { path, before, .. } => (path, *before),
            Mark::Reviewed(path) => {
                if let Some(&index) = paths.get(path.as_str()) {
                    explorer.reviewed.insert(index);
                    progress.visited.insert(index);
                }
                continue;
            }
            Mark::ReadDocument(document) => {
                if let Some(&index) = paths.get(document.path.as_str()) {
                    let file = &repo.0.files[index];
                    if document.matches(file) {
                        listing.reveal_document(index, document.before, document.rows);
                        progress.visited.insert(index);
                        continue;
                    }
                }
                (&document.path, document.before)
            }
            Mark::Visited { path, diff } => {
                if let Some(&index) = paths.get(path.as_str()) {
                    progress.visited.insert(index);
                    if *diff && repo.0.files[index].change != Change::Unchanged {
                        progress.visited_diffs.insert(index);
                    }
                }
                continue;
            }
        };
        let Some(&index) = paths.get(path.as_str()) else {
            continue;
        };
        let file = &repo.0.files[index];
        match entry.reveal(file, repo.0.is_worktree()) {
            Some(content::Reveal::Exact(range, rows)) => {
                listing.reveal(index, before, file, range, rows);
                progress.visited.insert(index);
            }
            Some(content::Reveal::Changed(lines)) => {
                let Some(blob) = content::blob(file, before) else {
                    continue;
                };
                carried
                    .entry((index, before))
                    .or_insert_with(|| CarriedReveals {
                        blob: blob.id.clone(),
                        lines: Vec::new(),
                    })
                    .lines
                    .extend(lines);
            }
            None => {}
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        progress.carried_reveals = carried;
    }
    #[cfg(not(target_arch = "wasm32"))]
    for ((index, before), reveals) in carried {
        let file = &repo.0.files[index];
        let source = content::loaded_source(&explorer, file, before)
            .map(std::borrow::Cow::Borrowed)
            .or_else(|| {
                repo.0
                    .source(index, before)
                    .ok()
                    .map(std::borrow::Cow::Owned)
            });
        if let Some(source) = source
            && reveals.apply(file, index, before, &source, &mut listing)
        {
            progress.visited.insert(index);
        }
    }
}

pub(super) fn sync(
    time: Res<Time>,
    mut progress: ResMut<Progress>,
    mut explorer: ResMut<Explorer>,
    mut listing: ResMut<listing::Listing>,
    repo: Res<Repo>,
    navigation: Res<city_navigation::Navigation>,
    review: Res<review_notes::Review>,
    camera: Query<(&Transform, &Pilot), PlayerCamera>,
    set: Res<WorldSet>,
    nearest: Res<Nearest>,
    #[cfg(not(target_arch = "wasm32"))] mut document: Option<ResMut<markdown_preview::ReadQueue>>,
) {
    #[cfg(target_arch = "wasm32")]
    if let Some(file) = repo.0.files.get(explorer.selected)
        && progress
            .carried_reveals
            .contains_key(&(explorer.selected, explorer.before))
        && progress.scope == browser_scope()
        && let Some(source) = content::loaded_source(&explorer, file, explorer.before)
        && let Some(reveals) = progress
            .carried_reveals
            .remove(&(explorer.selected, explorer.before))
        && reveals.apply(
            file,
            explorer.selected,
            explorer.before,
            source,
            &mut listing,
        )
    {
        progress.visited.insert(explorer.selected);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let read = document.as_deref_mut().and_then(|queue| queue.0.take());
    #[cfg(target_arch = "wasm32")]
    let read = markdown_preview::take_browser_read();
    if let Some(document) = read
        && let Some((index, file)) = repo
            .0
            .files
            .iter()
            .enumerate()
            .find(|(_, file)| document.matches(file))
        && listing.reveal_document(index, document.before, document.rows)
    {
        progress.visit(index, file, false);
        progress.mark(Mark::ReadDocument(document), true);
    }
    if !review.blocked
        && listing::Listing::visible(&explorer, &navigation)
        && !navigation.overview()
        && !listing.turning()
        && let Ok((eye, pilot)) = camera.single()
        && if set.is_abyss() {
            nearest.lamp_file == Some(explorer.selected) && !review.tablet_open
        } else {
            pilot.captured
        }
        && let Some(file) = repo.0.files.get(explorer.selected)
    {
        let size = listing::block_size(file);
        if let Some(face) =
            listing::Face::at_camera(file, size, eye, listing.frame.tool_range(size.x) * 1.4)
        {
            progress.visit(explorer.selected, file, face == listing::Face::Diff);
            progress.record_view(file, explorer.before, eye, time.elapsed_secs_f64());
        }
    }
    if !progress.changes.is_empty() {
        let changes = content::bind_changes(
            &repo.0,
            Some(&explorer),
            std::mem::take(&mut progress.changes),
        );
        if let Err(error) = progress.write(&changes) {
            // Report disk failure without retrying I/O every frame.
            warn!("Could not save review progress: {error}");
            explorer.notice = "Review progress could not be saved.".into();
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = repoCity, js_name = progressScope)]
    fn browser_scope() -> String;
    #[wasm_bindgen(js_namespace = repoCity, js_name = progressMarks)]
    fn browser_marks() -> String;
    #[wasm_bindgen(js_namespace = repoCity, js_name = writeProgress)]
    fn browser_write(scope: &str, json: &str);
}

#[cfg(not(target_arch = "wasm32"))]
mod sqlite;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn committing_new_code_keeps_read_unchanged_lines_without_thawing_new_code() {
        struct Checkout(std::path::PathBuf);
        impl Drop for Checkout {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let checkout = Checkout(std::env::temp_dir().join(format!(
            "repo-city-progress-commit-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        )));
        std::fs::create_dir_all(&checkout.0).unwrap();
        let git = |args: &[&str]| {
            let result = std::process::Command::new("git")
                .current_dir(&checkout.0)
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.test",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        git(&["init", "--quiet"]);
        let old = "fn already_read() {}\nfn old_body() {}\nfn never_read() {}\n";
        std::fs::write(checkout.0.join("code.rs"), old).unwrap();
        git(&["add", "code.rs"]);
        git(&["commit", "--quiet", "-m", "original"]);
        let previous = Repository::open_worktree(&checkout.0).unwrap();
        let mut progress = Progress {
            store: Some(std::sync::Mutex::new(
                sqlite::Store::open(std::path::Path::new(":memory:")).unwrap(),
            )),
            ..default()
        };
        assert!(progress.load(&previous).is_empty());
        let saved = content::bind_changes(
            &previous,
            None,
            vec![(
                serde_json::to_string(&Mark::Reveal {
                    path: "code.rs".into(),
                    before: false,
                    blob: previous.files[0].after.as_ref().map(|blob| blob.id.clone()),
                    start: 0,
                    end: 2,
                    rows: 3,
                })
                .unwrap(),
                true,
            )],
        );
        progress.write(&saved).unwrap();
        let new = "// new code\nfn already_read() {}\nfn changed_body() {}\nfn never_read() {}\n";
        std::fs::write(checkout.0.join("code.rs"), new).unwrap();
        git(&["add", "code.rs"]);
        git(&["commit", "--quiet", "-m", "new code"]);
        let current = Repository::open_worktree(&checkout.0).unwrap();
        assert_ne!(current.revision, previous.revision);
        let mut explorer = Explorer::new(0);
        explorer.set_highlighted(syntax::highlight("code.rs", new));
        let mut app = App::new();
        app.insert_resource(Repo(current))
            .insert_resource(progress)
            .insert_resource(explorer)
            .init_resource::<listing::Listing>()
            .add_systems(Update, restore);
        app.update();
        let listing = app.world().resource::<listing::Listing>();
        let explorer = app.world().resource::<Explorer>();
        assert_eq!(listing.counts(explorer), (1, 4));
        assert!(listing.source_row_is_readable(explorer, 1));
        for unread in [0, 2, 3] {
            assert!(!listing.source_row_is_readable(explorer, unread));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn live_worktree_does_not_restore_legacy_reveals_without_content_identity() {
        let file = repo_world::File {
            path: "changed.rs".into(),
            before: None,
            after: Some(repo_world::Blob {
                id: "worktree:new-content".into(),
                size: 8,
                mode: "100644".into(),
            }),
            change: Change::Modified,
            position: [0., 0.],
        };
        let repo = Repository {
            root: "/example".into(),
            revision: "worktree:head".into(),
            baseline: Some("head".into()),
            files: vec![file],
            districts: Vec::new(),
        };
        let mut progress = Progress::default();
        let scope =
            serde_json::to_string(&(format!("{:?}", repo.root), &repo.revision, &repo.baseline))
                .unwrap();
        let mut store = sqlite::Store::open(std::path::Path::new(":memory:")).unwrap();
        let mark = serde_json::to_string(&Mark::Reveal {
            path: "changed.rs".into(),
            before: false,
            blob: None,
            start: 0,
            end: 1,
            rows: 1,
        })
        .unwrap();
        store.write(&scope, &[(mark, true)]).unwrap();
        progress.store = Some(std::sync::Mutex::new(store));
        let mut explorer = Explorer::new(0);
        explorer.set_highlighted(syntax::highlight("changed.rs", "new code"));
        let mut app = App::new();
        app.insert_resource(Repo(repo))
            .insert_resource(progress)
            .insert_resource(explorer)
            .init_resource::<listing::Listing>()
            .add_systems(Update, restore);
        app.update();
        assert_eq!(
            app.world()
                .resource::<listing::Listing>()
                .counts(app.world().resource::<Explorer>()),
            (0, 1),
            "an old reveal cannot certify rewritten worktree bytes"
        );
    }

    #[test]
    fn exploration_counts_unique_files_and_only_changed_diffs() {
        let file = |path: &str, change| repo_world::File {
            path: path.into(),
            before: None,
            after: None,
            change,
            position: [0., 0.],
        };
        let mut progress = Progress {
            total_diffs: 2,
            ..default()
        };
        let changed = file("changed.rs", Change::Modified);
        let unchanged = file("same.rs", Change::Unchanged);
        progress.visit(0, &changed, false);
        progress.visit(0, &changed, true);
        progress.visit(0, &changed, true);
        progress.visit(1, &unchanged, true);
        assert_eq!(
            progress.exploration_label(4),
            "City explored 50% · Diff explored 50%"
        );
        assert_eq!(progress.changes.len(), 3);
    }
}
