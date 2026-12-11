use super::*;
use repo_world::Blob;

fn repo(revision: &str, paths: &[(&str, Change)]) -> Repository {
    let blob = || Blob {
        id: "blob".into(),
        size: 5,
        mode: "100644".into(),
    };
    Repository {
        root: "/repo-city-test".into(),
        revision: revision.into(),
        baseline: Some("base".into()),
        files: paths
            .iter()
            .map(|(path, change)| File {
                path: (*path).into(),
                before: (*change != Change::Added).then(blob),
                after: (*change != Change::Removed).then(blob),
                change: change.clone(),
                position: [0., 0.],
            })
            .collect(),
        districts: Vec::new(),
    }
}

fn paths(book: &Book) -> Vec<&str> {
    book.active()
        .tiles
        .iter()
        .map(|tile| tile.path.as_str())
        .collect()
}

#[test]
fn default_uses_comparison_paths_and_accepts_extra_paths_once() {
    let repository = repo(
        "head",
        &[
            ("a", Change::Modified),
            ("b", Change::Unchanged),
            ("c", Change::Removed),
        ],
    );
    let mut book = Book::new(Scope("fixture".into()), &repository);
    assert_eq!(paths(&book), ["a", "c"]);
    let removed = book.active().tiles[1].file(&repository).unwrap();
    assert!(removed.after.is_none() && removed.before.is_some());
    assert!(book.add_paths(&repository, ["b", "a", "unknown", "b"]));
    assert_eq!(paths(&book), ["a", "c", "b"]);
    assert!(!book.add_paths(&repository, ["b", "b"]));
}

#[test]
fn live_refresh_preserves_order_and_viewports_and_drops_reverted_auto_tiles() {
    let first = repo(
        "worktree:first",
        &[
            ("a", Change::Modified),
            ("b", Change::Modified),
            ("c", Change::Modified),
        ],
    );
    let next = repo(
        "worktree:next",
        &[
            ("a", Change::Unchanged),
            ("b", Change::Unchanged),
            ("c", Change::Removed),
            ("d", Change::Added),
        ],
    );
    assert_eq!(Scope::for_repository(&first), Scope::for_repository(&next));
    let mut book = Book::new(Scope("fixture".into()), &first);
    assert!(book.add_paths(&first, ["b"]));
    book.active_mut().tiles[2].viewport = Viewport {
        row: 40,
        continuation: 8,
    };
    assert!(book.refresh(&next));
    assert_eq!(paths(&book), ["b", "c", "d"]);
    assert_eq!(
        book.active().tiles[1].viewport,
        Viewport {
            row: 40,
            continuation: 8
        }
    );
    assert!(!book.refresh(&next));
}

#[test]
fn named_canvases_restore_selection_order_and_viewports_with_scope_check() {
    let repository = repo("head", &[("a", Change::Modified), ("b", Change::Unchanged)]);
    let scope = Scope("fixture".into());
    let mut book = Book::new(scope.clone(), &repository);
    book.create(" Related files ").unwrap();
    assert!(book.create("Related files").is_err());
    assert!(book.add_paths(&repository, ["b", "a"]));
    let active = book.active_mut();
    active.zoom = 1.5;
    active.pan = [30., -25.];
    active.tiles[1].viewport.row = 88;
    active.tiles[1].viewport.continuation = 150;
    active.tiles[1].positioned = true;
    active.tiles[1].size = [780., 400.];

    let encoded = book.encode().unwrap();
    let mut reopened = Book::decode(&scope, &encoded).unwrap();
    assert!(Book::decode(&Scope("other".into()), &encoded).is_err());
    assert_eq!(reopened.active().name, "Related files");
    assert_eq!(paths(&reopened), ["b", "a"]);
    assert_eq!(reopened.active().zoom, 1.5);
    assert_eq!(reopened.active().pan, [30., -25.]);
    assert_eq!(reopened.active().tiles[1].viewport.row, 88);
    assert_eq!(reopened.active().tiles[1].viewport.continuation, 150);
    assert_eq!(
        serde_json::from_str::<Viewport>(r#"{"row":88,"column":17}"#).unwrap(),
        Viewport::at(88)
    );
    assert!(reopened.active().tiles[1].positioned);
    assert_eq!(reopened.active().tiles[1].size, [780., 400.]);
    assert!(reopened.select(0));
    assert_eq!(paths(&reopened), ["a"]);
}

#[test]
fn layout_is_saved_and_worktree_refresh_never_moves_surviving_panels() {
    let scope = Scope("layout".into());
    let before = repo(
        "worktree:before",
        &[
            ("a", Change::Modified),
            ("b", Change::Modified),
            ("c", Change::Modified),
        ],
    );
    let after = repo(
        "worktree:after",
        &[
            ("a", Change::Unchanged),
            ("b", Change::Modified),
            ("c", Change::Modified),
            ("d", Change::Added),
        ],
    );
    let mut book = Book::new(scope.clone(), &before);
    assert!(
        book.active_mut()
            .place_tiles(bevy::math::Vec2::new(1280., 800.))
    );
    let rect = book.active().tiles[1].rect().unwrap();
    assert!(book.refresh(&after));
    assert!(
        book.active_mut()
            .place_tiles(bevy::math::Vec2::new(750., 800.))
    );
    assert_eq!(book.active().tiles[0].rect(), Some(rect));
    let reopened = Book::decode(&scope, &book.encode().unwrap()).unwrap();
    assert_eq!(reopened.active().tiles[0].rect(), Some(rect));
    assert!(reopened.active().tiles[2].rect().is_some());
}

#[test]
fn new_panes_leave_room_for_a_hundred_columns_on_desktop() {
    let repo = repo("head", &[("a", Change::Modified), ("b", Change::Modified)]);
    let mut book = Book::new(Scope("wide".into()), &repo);
    let canvas = book.active_mut();
    canvas.place_tiles(bevy::math::Vec2::new(1450., 800.));
    let [first, second] = [0, 1].map(|index| canvas.tiles[index].rect().unwrap());
    assert!(first.size.x >= 850.);
    assert_eq!(first.origin.x, second.origin.x);
    assert!(second.origin.y > first.origin.y);
}

#[test]
fn resizing_shares_only_the_touched_divider_and_respects_minimums() {
    let repo = repo(
        "head",
        &[
            ("a", Change::Modified),
            ("b", Change::Modified),
            ("c", Change::Modified),
        ],
    );
    let mut book = Book::new(Scope("resize".into()), &repo);
    let canvas = book.active_mut();
    assert!(canvas.place_tiles(bevy::math::Vec2::new(1840., 800.)));
    let [a, b, c] = [0, 1, 2].map(|i| canvas.tiles[i].rect().unwrap());
    assert!(canvas.resize("a", Axis::Horizontal, a.size.x + 160.));
    let [left, right, below] = [0, 1, 2].map(|i| canvas.tiles[i].rect().unwrap());
    assert_eq!(left.origin, a.origin);
    assert_eq!(left.size.x, a.size.x + 160.);
    assert_eq!(right.origin.x, b.origin.x + 160.);
    assert_eq!(right.end(), b.end());
    assert_eq!(below, c);
    assert!(canvas.resize("a", Axis::Horizontal, 2400.));
    assert_eq!(canvas.tiles[1].rect().unwrap().size.x, 280.);
    assert_eq!(canvas.tiles[2].rect(), Some(c));
}

#[test]
fn divider_transfers_space_between_panes_with_different_heights() {
    let repo = repo("head", &[("a", Change::Modified), ("b", Change::Modified)]);
    let mut book = Book::new(Scope("uneven".into()), &repo);
    let canvas = book.active_mut();
    canvas.place_tiles(bevy::math::Vec2::new(1840., 800.));
    canvas.tiles[1].size[1] = 240.;
    let a = canvas.tiles[0].rect().unwrap();
    let b = canvas.tiles[1].rect().unwrap();
    assert!(canvas.resize("a", Axis::Horizontal, a.size.x + 100.));
    let left = canvas.tiles[0].rect().unwrap();
    let right = canvas.tiles[1].rect().unwrap();
    assert_eq!(left.size.x, a.size.x + 100.);
    assert_eq!(right.origin.x, b.origin.x + 100.);
    assert_eq!(right.end(), b.end());
}

#[test]
fn focusing_moves_the_camera_at_the_current_scale() {
    use super::super::{focus::Reading, view::Layout};
    use bevy::math::Vec2;
    let repo = repo("head", &[("a", Change::Modified), ("b", Change::Modified)]);
    let mut book = Book::new(Scope("reading".into()), &repo);
    let canvas = book.active_mut();
    canvas.place_tiles(Vec2::new(1280., 800.));
    let rectangles: Vec<_> = canvas
        .tiles
        .iter()
        .map(|tile| tile.rect().unwrap())
        .collect();
    let mut reading = Reading::default();
    let size = Vec2::new(900., 530.);
    let original = Layout::new(size, canvas, &reading);
    let target = original.pan_to(rectangles[1]);
    reading.move_to(original.pan, target);
    while reading.moving() {
        reading.advance(1. / 60.);
    }
    let fitted = Layout::new(size, canvas, &reading);
    assert_ne!(fitted.pan, original.pan);
    assert_eq!(fitted.pan, target);
    assert_eq!(fitted.zoom, original.zoom);
    for (index, rect) in rectangles.iter().enumerate() {
        let (point, size) = fitted.rect(&canvas.tiles, index);
        assert!((point + fitted.pan).abs_diff_eq(rect.origin * fitted.zoom, 0.01));
        assert!(size.abs_diff_eq(rect.size * fitted.zoom, 0.01));
    }
}

#[test]
fn opening_reading_recovers_a_saved_zoom_that_hides_the_code() {
    use bevy::math::Vec2;
    let repo = repo("head", &[("a", Change::Modified), ("b", Change::Modified)]);
    let mut book = Book::new(Scope("reading-recovery".into()), &repo);
    book.active_mut().place_tiles(Vec2::new(1280., 800.));
    book.active_mut().zoom = 0.025;
    let mut canvas = super::super::Canvas {
        book: Some(book),
        ..Default::default()
    };
    canvas.prepare_reading(Vec2::new(1280., 800.));
    assert_eq!(canvas.model().zoom, 1.);
    let layout = canvas.layout(Vec2::new(1280., 800.));
    let (_, extent) = layout.rect(&canvas.model().tiles, 0);
    assert!(extent.cmpge(Vec2::new(280., 240.)).all());
}
